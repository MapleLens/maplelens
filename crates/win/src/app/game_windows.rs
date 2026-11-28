//! The quest and crafting cards on the UI thread, each beside the game window it is about (like the rank panel beside
//! Character Info): the quest card beside the Quest window, the crafting card beside the Crafting Journal. The windows
//! are found by the scanner thread (`crate::game_windows`); the quest log it reads is kept in `questlog.json`, and the
//! crafting planner's item counts are the player's own, typed into `inventory.json` (until an inventory reader).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::time::SystemTime;

use maplelens_core::config;
use maplelens_core::crafting::Book;
use maplelens_core::crafting::view::craft_view;
use maplelens_core::geometry::{Rect, UiScale, scaled};
use maplelens_core::inventory::Counts;
use maplelens_core::market::catalog::Catalog;
use maplelens_core::placement::place_beside_window;
use maplelens_core::quest::MobName;
use maplelens_core::quest::drops::{Drop, droppers};
use maplelens_core::quest::guide::Guide;
use maplelens_core::quest::log::{QuestLog, Tracked};
use maplelens_core::render::RgbaImage;
use maplelens_core::render::craft_card::render_craft_card;
use maplelens_core::render::font::Fonts;
use maplelens_core::render::quest_card::render_quest_log_card;
use windows::Win32::Foundation::HWND;

use crate::drops::DropBook;
use crate::game_windows::{self, Seen};
use crate::quests::service::{GuideInputs, QuestService};
use crate::{game, paths};

fn questlog_file() -> PathBuf {
    paths::data_dir().join("questlog.json")
}

/// The player's typed item counts: `{"Iron Ore": 25}`.
pub fn inventory_file() -> PathBuf {
    paths::data_dir().join("inventory.json")
}

pub struct GameWindowsUi {
    events: Receiver<Option<Seen>>,
    /// Tells the scanner to look (the overlay and the cards' setting both on).
    on: Arc<AtomicBool>,
    quests: Arc<QuestService>,
    log: QuestLog,
    seen: Option<(Seen, f64)>,
    /// A new reading came in: the cards are built again.
    fresh: bool,
    quest_window: crate::layered::LayeredWindow,
    quest_card: Option<(String, Arc<RgbaImage>)>,
    /// The card each window shows now: redrawn only when it changed, moved otherwise.
    quest_shown: Option<String>,
    craft_window: crate::layered::LayeredWindow,
    craft_card: Option<(String, Arc<RgbaImage>)>,
    craft_shown: Option<String>,
    /// The recipes, built again when the catalog is replaced (an hourly refresh).
    book: Option<(usize, Book)>,
    /// The typed counts and the file's time.
    held: (Option<SystemTime>, Counts),
    /// The drop book's generation when the quest card was last built.
    drops_seen: u64,
}

impl GameWindowsUi {
    pub fn new(ui: Arc<UiScale>, debug: bool) -> windows::core::Result<Self> {
        let quests = crate::quests::service();
        let on = Arc::new(AtomicBool::new(false));
        let (tx, events) = mpsc::channel();
        game_windows::spawn(tx, quests.clone(), on.clone(), ui, debug);
        let log = QuestLog::from_json(&std::fs::read_to_string(questlog_file()).unwrap_or_default());
        for quest in log.in_progress.iter().filter_map(|t| t.id) {
            quests.want(quest);
        }
        Ok(Self {
            events,
            on,
            quests,
            log,
            seen: None,
            fresh: false,
            quest_window: crate::layered::LayeredWindow::new()?,
            quest_card: None,
            quest_shown: None,
            craft_window: crate::layered::LayeredWindow::new()?,
            craft_card: None,
            craft_shown: None,
            book: None,
            held: (None, Counts::new()),
            drops_seen: 0,
        })
    }

    /// Off (the overlay or the setting): no scanning, no cards.
    pub fn hide(&mut self) {
        self.on.store(false, Ordering::Relaxed);
        self.seen = None;
        self.quest_window.hide();
        self.craft_window.hide();
    }

    /// `here`: the map the player is on, as the minimap names it.
    pub fn tick(&mut self, fonts: &Fonts, catalog: &Arc<Catalog>, drops: &DropBook, here: Option<&str>, now: f64) {
        self.on.store(true, Ordering::Relaxed);
        while let Ok(event) = self.events.try_recv() {
            match event {
                Some(seen) => {
                    self.seen = Some((seen, now));
                    self.fresh = true;
                }
                None if self.seen.as_ref().is_some_and(|(_, at)| now - at > config::GAME_WINDOWS_HIDE_S) => {
                    self.seen = None;
                }
                None => {}
            }
        }
        let Some((seen, _)) = self.seen.clone() else {
            self.quest_window.hide();
            self.craft_window.hide();
            return;
        };
        let hwnd = HWND(seen.hwnd as *mut _);
        if !(game::is_alive(hwnd) && game::is_foreground(hwnd)) {
            self.quest_window.hide();
            self.craft_window.hide();
            return;
        }
        let refresh = std::mem::take(&mut self.fresh) || drops.generation() != self.drops_seen;
        match &seen.quest {
            Some(read) => {
                if refresh {
                    self.read_quests(read, drops);
                    self.drops_seen = drops.generation();
                    self.quest_card = self.draw_quest(fonts, read, drops, catalog, here, &seen);
                }
                show(&mut self.quest_window, &mut self.quest_shown, self.quest_card.as_ref(), read.rect, &seen);
            }
            None => self.quest_window.hide(),
        }
        match &seen.journal {
            Some(journal) => {
                if refresh {
                    self.craft_card = self.draw_craft(fonts, catalog, &journal.lines, &seen);
                }
                show(&mut self.craft_window, &mut self.craft_shown, self.craft_card.as_ref(), journal.rect, &seen);
            }
            None => self.craft_window.hide(),
        }
    }

    /// The window's reading into the log (saved when it changed), and the quests in progress filled in.
    fn read_quests(&mut self, read: &maplelens_core::quest::window::WindowRead, drops: &DropBook) {
        drops.wake();
        let quests = self.quests.clone();
        let names_of = |id: u32| quests.requirement_names(id);
        if self.log.observe(read, paths::now_unix(), &names_of) {
            if let Err(error) = paths::write_atomic(&questlog_file(), self.log.to_json().as_bytes()) {
                crate::warn!("could not save the quest log: {error}");
            }
            crate::debug!("quest log: {} in progress", self.log.in_progress.len());
        }
        for quest in self.log.in_progress.iter().filter_map(|t| t.id) {
            self.quests.want(quest);
        }
    }

    fn guide(
        &self,
        tracked: &Tracked,
        drops: &dyn Fn(u32, &HashMap<u32, MobName>) -> Option<Vec<Drop>>,
        catalog: &Catalog,
        here: Option<&str>,
    ) -> Guide {
        // The maps session's `route::to(map)` plugs in here (`quest::guide::Route`); without it, maps rank by spawns.
        let with = GuideInputs { catalog: Some(catalog), drops, counts: &tracked.counts, here, route: None };
        tracked.id.and_then(|id| self.quests.guide(id, &with)).unwrap_or_else(|| by_name(tracked))
    }

    fn draw_quest(
        &self,
        fonts: &Fonts,
        read: &maplelens_core::quest::window::WindowRead,
        book: &DropBook,
        catalog: &Catalog,
        here: Option<&str>,
        seen: &Seen,
    ) -> Option<(String, Arc<RgbaImage>)> {
        let known = book.all_drops();
        let complete = book.is_complete();
        let pairs: Vec<_> = known.iter().map(|(m, d)| (m, d.clone())).collect();
        let drops = |item: u32, mobs: &HashMap<u32, MobName>| {
            let found = droppers(item, &pairs, mobs);
            // Still gathering and none found yet: "reading NiaDB", not "no drop known".
            (complete || !found.is_empty()).then_some(found)
        };
        // The quest whose counts are on screen, in full; the others a line each, those doable here first.
        let focus = self.log.in_progress.iter().find(|t| !read.counts.is_empty() && t.counts == read.counts);
        let guide = focus.map(|t| self.guide(t, &drops, catalog, here));
        let mut others: Vec<Guide> = self
            .log
            .in_progress
            .iter()
            .filter(|t| focus.is_none_or(|f| f.name != t.name))
            .map(|t| self.guide(t, &drops, catalog, here))
            .collect();
        others.sort_by_key(|g| !g.is_here());
        let scale = maplelens_core::geometry::card_scale(seen.bounds, seen.scale);
        let key = format!("{guide:?}{others:?}{scale}");
        if self.quest_card.as_ref().is_some_and(|(k, _)| *k == key) {
            return self.quest_card.clone();
        }
        Some((key, Arc::new(render_quest_log_card(fonts, guide.as_ref(), &others, scale))))
    }

    fn draw_craft(
        &mut self,
        fonts: &Fonts,
        catalog: &Arc<Catalog>,
        lines: &[String],
        seen: &Seen,
    ) -> Option<(String, Arc<RgbaImage>)> {
        let id = Arc::as_ptr(catalog) as usize;
        if self.book.as_ref().is_none_or(|(at, _)| *at != id) {
            self.book = Some((id, Book::from_catalog(catalog)));
        }
        self.reload_held();
        let (_, book) = self.book.as_ref()?;
        let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
        let held = &self.held.1;
        let view = craft_view(book, &lines, held, 1, true, held.is_empty());
        let scale = maplelens_core::geometry::card_scale(seen.bounds, seen.scale);
        let key = format!("{view:?}{scale}");
        if self.craft_card.as_ref().is_some_and(|(k, _)| *k == key) {
            return self.craft_card.clone();
        }
        Some((key, Arc::new(render_craft_card(fonts, &view, scale))))
    }

    /// The typed counts, read again when the file changed (the player edits it while playing).
    fn reload_held(&mut self) {
        let path = inventory_file();
        let modified = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        if modified == self.held.0 {
            return;
        }
        self.held = match std::fs::read_to_string(&path).map(|t| Counts::from_json(&t)) {
            Ok(Ok(counts)) => (modified, counts),
            Ok(Err(error)) => {
                crate::warn!("{} is not item counts: {error}", path.display());
                (modified, Counts::new())
            }
            Err(_) => (modified, Counts::new()),
        };
    }
}

/// A quest the quest data lacks: listed by name with what its counts say.
fn by_name(tracked: &Tracked) -> Guide {
    Guide {
        quest: 0,
        name: tracked.name.clone(),
        area: "not in the quest data".into(),
        level: None,
        npc: None,
        exp: None,
        mesos: None,
        hunts: tracked
            .counts
            .iter()
            .map(|c| maplelens_core::quest::guide::Hunt {
                mob: 0,
                name: c.what.clone(),
                level: None,
                count: c.need,
                have: Some(c.have),
                spots: Some(Vec::new()),
                here: false,
            })
            .collect(),
        items: Vec::new(),
    }
}

/// The card beside `window`, inside the client; hidden when it does not fit (rule 5).
fn show(
    layered: &mut crate::layered::LayeredWindow,
    shown: &mut Option<String>,
    card: Option<&(String, Arc<RgbaImage>)>,
    window: Rect,
    seen: &Seen,
) {
    let Some((key, card)) = card else { return layered.hide() };
    let size = (card.width as i32, card.height as i32);
    match place_beside_window(window, size, scaled(config::INFO_CARD_GAP_PX, seen.scale), seen.bounds) {
        None => layered.hide(),
        Some((x, y)) if shown.as_ref() == Some(key) && layered.visible() => layered.move_to(x, y),
        Some((x, y)) => {
            layered.set_image(card, x, y);
            *shown = Some(key.clone());
        }
    }
}
