//! The game windows the quest and crafting cards sit beside: the Quest window and the Crafting Journal, found by
//! Windows OCR of the whole client (their tab labels and discipline names) every few seconds while the game is in
//! front, and read while they are up. Screen pixels only, like everything else (rule 1).
//!
//! **Not checked on a real capture yet**: no capture of either window existed when this was written. With `--debug`,
//! the client is saved to `debug\windows\` whenever one is found or something like one is seen, to be checked and
//! turned into fixtures (never committed: they show players' names).

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use maplelens_core::config;
use maplelens_core::crafting::journal;
use maplelens_core::geometry::{Rect, UiScale};
use maplelens_core::image::{RgbImage, encode_png};
use maplelens_core::pipeline::Screen;
use maplelens_core::quest::window::{Tab, WindowRead, selected_tab};
use maplelens_core::vision::map_tooltip::TextLine;

use crate::capture::GdiScreen;
use crate::ocr::WindowsOcr;
use crate::quests::service::QuestService;
use crate::workers::GameWatch;
use crate::{game, paths};

/// A debug save of the same kind no more often than this.
const SAVE_GAP: Duration = Duration::from_secs(20);

/// The Crafting Journal as read: where its text is (screen pixels) and its lines.
#[derive(Clone, Debug, PartialEq)]
pub struct JournalRead {
    pub rect: Rect,
    pub lines: Vec<String>,
}

/// What one look found.
#[derive(Clone, Debug, PartialEq)]
pub struct Seen {
    /// The game's window.
    pub hwnd: isize,
    /// The client, in screen pixels.
    pub bounds: Rect,
    pub scale: f32,
    /// Its `rect` in screen pixels.
    pub quest: Option<WindowRead>,
    pub journal: Option<JournalRead>,
}

fn to_screen(rect: Rect, bounds: Rect) -> Rect {
    Rect::new(rect.x + bounds.x, rect.y + bounds.y, rect.w, rect.h)
}

/// Words that suggest a window MapleLens should have found: a save of such a frame shows what was missed.
fn looks_like_one(lines: &[TextLine]) -> bool {
    let words = ["In Progress", "Completed", "Crafting Journal", "Weaponcrafting", "Leatherworking"];
    lines.iter().any(|l| words.iter().any(|w| l.text.contains(w)))
}

struct Saves {
    debug: bool,
    last: Vec<(&'static str, Instant)>,
}

impl Saves {
    fn save(&mut self, kind: &'static str, frame: &RgbImage) {
        if !self.debug || self.last.iter().any(|(k, at)| *k == kind && at.elapsed() < SAVE_GAP) {
            return;
        }
        self.last.retain(|(k, _)| *k != kind);
        self.last.push((kind, Instant::now()));
        let dir = Path::new("debug").join("windows");
        if std::fs::create_dir_all(&dir).is_ok() {
            let file = dir.join(format!("{kind}_{}.png", (paths::now_unix() * 1000.0) as u64));
            match std::fs::write(&file, encode_png(frame)) {
                Ok(()) => crate::debug!("game windows: saved {}", file.display()),
                Err(error) => crate::warn!("game windows: could not save {}: {error}", file.display()),
            }
        }
    }
}

/// The scanner thread: `Some(Seen)` while a window is up, `None` otherwise, on `events`. `on` is the overlay switch
/// and the cards' own setting together.
pub fn spawn(
    events: Sender<Option<Seen>>,
    quests: Arc<QuestService>,
    on: Arc<AtomicBool>,
    ui: Arc<UiScale>,
    debug: bool,
) {
    let spawned = std::thread::Builder::new().name("game-windows".into()).spawn(move || {
        let Some(ocr) = WindowsOcr::new(false) else {
            crate::warn!("game windows: no OCR language installed; the quest and crafting cards stay off");
            return;
        };
        let (mut screen, mut watch) = (GdiScreen::new(), GameWatch::default());
        let mut saves = Saves { debug, last: Vec::new() };
        let mut was_up = (false, false);
        loop {
            let wait = if on.load(Ordering::Relaxed) { watch.front() } else { Err(config::POLL_BACKGROUND_S) };
            let (seen, delay) = match wait.map(|hwnd| (hwnd, game::client_rect(hwnd))) {
                Err(delay) => (None, delay),
                Ok((_, None)) => (None, config::GAME_WINDOWS_SEARCH_S),
                Ok((hwnd, Some(bounds))) => {
                    let started = Instant::now();
                    let frame = screen.grab(bounds);
                    let lines = ocr.frame_lines(&frame.to_gray()).unwrap_or_else(|error| {
                        crate::debug!("game windows: OCR failed: {error}");
                        Vec::new()
                    });
                    let quest = quests.read_window(&lines).map(|mut read| {
                        read.tab = selected_tab(&frame, &read.tabs);
                        read.rect = to_screen(read.rect, bounds);
                        read
                    });
                    let journal = journal::locate(&lines)
                        .map(|(rect, lines)| JournalRead { rect: to_screen(rect, bounds), lines });
                    let up = (quest.is_some(), journal.is_some());
                    if up != was_up {
                        crate::debug!(
                            "game windows: quest {:?} ({} quests, {} counts), journal {} ({} lines; {} ms)",
                            quest.as_ref().map(|q| q.tab.map(Tab::label)),
                            quest.as_ref().map_or(0, |q| q.quests.len()),
                            quest.as_ref().map_or(0, |q| q.counts.len()),
                            up.1,
                            journal.as_ref().map_or(0, |j| j.lines.len()),
                            started.elapsed().as_millis(),
                        );
                    }
                    if up.0 && !was_up.0 {
                        saves.save("quest", &frame);
                    }
                    if up.1 && !was_up.1 {
                        saves.save("journal", &frame);
                    }
                    if !up.0 && !up.1 && looks_like_one(&lines) {
                        saves.save("missed", &frame);
                    }
                    was_up = up;
                    let scale = ui.of(bounds);
                    match (quest, journal) {
                        (None, None) => (None, config::GAME_WINDOWS_SEARCH_S),
                        (quest, journal) => {
                            let hwnd = hwnd.0 as isize;
                            (Some(Seen { hwnd, bounds, scale, quest, journal }), config::GAME_WINDOWS_POLL_S)
                        }
                    }
                }
            };
            if events.send(seen).is_err() {
                return;
            }
            std::thread::sleep(Duration::from_secs_f64(delay));
        }
    });
    if let Err(error) = spawned {
        crate::warn!("could not start the game windows thread: {error}");
    }
}
