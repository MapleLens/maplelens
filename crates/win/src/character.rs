//! The character helper's reader on its own thread: the game window's frames into the player's own windows
//! (Character Stat, Equipment, Inventory, Storage), kept in character.json, and the Stat window's advice out to the
//! UI, which draws it beside the window (`app/character.rs`).
//!
//! Which windows it can find is data (`vision::char_window::WindowSpec`): `windows\windows.json` and the titles' PNGs
//! in the data folder, measured on native captures. Until there are some, the thread looks for the file every half
//! minute and reads nothing.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use maplelens_core::character::advice::{Advice, GameData, advise};
use maplelens_core::character::book::Book;
use maplelens_core::character::gear::{Worn, parse_tooltip};
use maplelens_core::character::inventory::{Page, Slot, Tab};
use maplelens_core::character::{CharacterStats, stat_text};
use maplelens_core::config;
use maplelens_core::geometry::{Point, Rect, UiScale, scaled};
use maplelens_core::image::{RgbImage, encode_png};
use maplelens_core::market::catalog::Catalog;
use maplelens_core::pipeline::FrameScreen;
use maplelens_core::pipeline::hover::{Hover, HoverDetector};
use maplelens_core::vision::Mask;
use maplelens_core::vision::char_window::{
    FoundWindow, WindowFinder, WindowKind, area_in, open_tab, read_grid, read_lines, read_slot,
};
use maplelens_core::vision::item_icon::IconSet;
use maplelens_core::vision::map_tooltip::LineOcr;
use maplelens_core::vision::pixel_font::{PixelFont, shop_small_font};
use maplelens_core::vision::reader::{ImageOcr, title_atlas};

use crate::shop::{Source, grab};
use crate::{game, gamedata, ocr, paths, wgc};

const POLL: Duration = Duration::from_secs(1);
const NO_SPECS_RETRY: Duration = Duration::from_secs(30);
/// The book is written this often while it changes.
const SAVE_EVERY: Duration = Duration::from_secs(10);
/// A found window's picture is saved (with --debug) at most this often per kind.
const DEBUG_SAVE_EVERY: Duration = Duration::from_secs(30);
/// Tooltip stat lines are light grey and white on the dark fill (the title is brighter: `TEXT_THRESHOLD`).
const TOOLTIP_TEXT_MIN: u8 = 150;
/// The inventory's tabs in the game's order.
const TABS: [Tab; 5] = [Tab::Equip, Tab::Use, Tab::Setup, Tab::Etc, Tab::Cash];

/// What the UI shows beside the Stat window: the window in screen pixels, the client around it, the UI scale.
#[derive(Clone, Debug, PartialEq)]
pub struct CharacterUpdate {
    pub hwnd: isize,
    pub window: Rect,
    pub bounds: Rect,
    pub scale: f32,
    pub stats: CharacterStats,
    pub advice: Advice,
}

pub fn file() -> PathBuf {
    paths::data_dir().join("character.json")
}

fn specs_dir() -> PathBuf {
    paths::data_dir().join("windows")
}

/// A spec's title file, only a plain name inside the specs folder.
fn title_png(dir: &Path, name: &str) -> Option<Vec<u8>> {
    let plain = !name.is_empty() && !name.contains(['/', '\\', ':']) && !name.contains("..");
    plain.then(|| std::fs::read(dir.join(name)).ok()).flatten()
}

fn load_finder() -> WindowFinder {
    let dir = specs_dir();
    let json = std::fs::read_to_string(dir.join("windows.json")).unwrap_or_default();
    WindowFinder::from_json(&json, |name| title_png(&dir, name))
}

pub fn spawn(
    ui: Arc<UiScale>,
    catalog: Arc<Catalog>,
    enabled: Arc<AtomicBool>,
    debug: bool,
) -> Receiver<Option<CharacterUpdate>> {
    let (tx, rx) = mpsc::channel();
    let started = std::thread::Builder::new().name("character".into()).spawn(move || {
        Reader::new(ui, catalog, debug).run(&tx, &enabled);
    });
    if let Err(error) = started {
        crate::warn!("could not start the character reader: {error}");
    }
    rx
}

struct Reader {
    ui: Arc<UiScale>,
    book: Book,
    changed: bool,
    finder: WindowFinder,
    font: PixelFont,
    ocr: Box<dyn ImageOcr + Send>,
    lines: ocr::CachedLines,
    hover: HoverDetector,
    icons: IconSet,
    icon_feed: Receiver<gamedata::ItemIcon>,
    data: Arc<Mutex<GameData>>,
    start_data: Option<Sender<()>>,
    /// Reads waiting for a second alike before they count (the pointer is drawn into the frame).
    pending_stats: Option<CharacterStats>,
    pending_pages: Vec<(WindowKind, Option<Tab>, Page)>,
    last_cursor: Option<Point>,
    debug_dir: Option<PathBuf>,
    debug_saved: Vec<(WindowKind, Instant)>,
}

impl Reader {
    fn new(ui: Arc<UiScale>, catalog: Arc<Catalog>, debug: bool) -> Self {
        let data = Arc::new(Mutex::new(GameData::default()));
        let (start_tx, start_rx) = mpsc::channel();
        let icon_feed = gamedata::spawn(catalog.clone(), start_rx, data.clone());
        let book = Book::from_json(&std::fs::read_to_string(file()).unwrap_or_default());
        // The game data's icons arrive as they load; icons learnt from tooltips are the book's.
        let icons = IconSet::default();
        Self {
            hover: HoverDetector::new(catalog, crate::workers::reader(title_atlas(), "title", false))
                .with_ui_scale(ui.clone()),
            ui,
            book,
            changed: false,
            finder: load_finder(),
            font: shop_small_font(),
            ocr: crate::training::reader(),
            lines: ocr::CachedLines::new(),
            icons,
            icon_feed,
            data,
            start_data: Some(start_tx),
            pending_stats: None,
            pending_pages: Vec::new(),
            last_cursor: None,
            debug_dir: debug.then(|| PathBuf::from("debug").join("windows")),
            debug_saved: Vec::new(),
        }
    }

    fn save(&mut self) {
        if std::mem::take(&mut self.changed)
            && let Err(error) = paths::write_atomic(&file(), self.book.to_json().as_bytes())
        {
            crate::error!("could not save character.json: {error}");
        }
    }

    fn run(mut self, tx: &Sender<Option<CharacterUpdate>>, enabled: &AtomicBool) {
        let mut source: Option<Source> = None;
        let mut shown = false;
        let mut saved_at = Instant::now();
        let mut no_specs_logged = false;
        loop {
            for (id, name, png) in self.icon_feed.try_iter() {
                self.icons.add_png(id, &name, &png);
            }
            if self.finder.is_empty() {
                if !no_specs_logged {
                    crate::info!("no window specs in {}: the character windows are not read", specs_dir().display());
                    no_specs_logged = true;
                }
                std::thread::sleep(NO_SPECS_RETRY);
                self.finder = load_finder();
                continue;
            }
            let update = if enabled.load(Ordering::Relaxed) { self.look(&mut source) } else { None };
            if (update.is_some() || shown) && tx.send(update.clone()).is_err() {
                return self.save();
            }
            shown = update.is_some();
            if saved_at.elapsed() >= SAVE_EVERY {
                saved_at = Instant::now();
                self.save();
            }
            std::thread::sleep(POLL);
        }
    }

    /// One look at the game: every known window read; the Stat window's advice when it is open.
    fn look(&mut self, source: &mut Option<Source>) -> Option<CharacterUpdate> {
        let hwnd = game::find_game_window()?;
        if source.as_ref().is_none_or(|s| s.hwnd != hwnd) {
            *source = Some(Source { hwnd, capture: wgc::WindowCapture::new(hwnd).ok() });
        }
        let frame = source.as_mut().and_then(grab)?;
        let client = game::client_rect(hwnd)?;
        if (frame.width as i32, frame.height as i32) != (client.w, client.h) {
            return None;
        }
        let scale = self.ui.of(client);
        let found = self.finder.find(&frame.to_gray(), scale);
        let cursor =
            game::cursor().filter(|c| client.contains(*c)).map(|c| Point { x: c.x - client.x, y: c.y - client.y });
        let resting = cursor.is_some() && cursor == self.last_cursor;
        self.last_cursor = cursor;
        let mut update = None;
        for window in &found {
            self.save_debug(&frame, window);
            match window.kind {
                WindowKind::Stat => {
                    if let Some(stats) = self.read_stats(&frame, window, scale) {
                        let advice = advise(&stats, self.worn(), &self.data.lock().unwrap_or_else(|e| e.into_inner()));
                        let r = window.rect;
                        update = Some(CharacterUpdate {
                            hwnd: hwnd.0 as isize,
                            window: Rect::new(client.x + r.x, client.y + r.y, r.w, r.h),
                            bounds: client,
                            scale,
                            stats,
                            advice,
                        });
                    }
                }
                WindowKind::Equipment => self.read_equipment(&frame, window, scale),
                WindowKind::Inventory | WindowKind::Storage => self.read_tab(&frame, window, scale),
            }
            if resting && let Some(at) = cursor.filter(|c| window.rect.contains(*c)) {
                self.learn_hovered(&frame, client, window, at, scale);
            }
        }
        update
    }

    fn worn(&self) -> &[Worn] {
        self.book.current().map_or(&[], |c| c.worn.as_slice())
    }

    fn read_stats(&mut self, frame: &RgbImage, window: &FoundWindow, scale: f32) -> Option<CharacterStats> {
        let text = self.finder.spec(window).text?;
        let lines = read_lines(frame, area_in(window, text), scale, window.factor, &self.font, self.ocr.as_mut())?;
        let stats = stat_text::parse(&lines)?;
        // The first sight of the window starts the game data's download (nothing is fetched before).
        if let Some(start) = self.start_data.take() {
            let _ = start.send(());
        }
        let last = self.book.current().and_then(|c| c.stats.clone());
        if self.pending_stats.as_ref() != Some(&stats) {
            // A read counts once the next look agrees; meanwhile the panel keeps the character's last one.
            let same_character = last.as_ref().is_some_and(|l| l.name == stats.name);
            self.pending_stats = Some(stats);
            return last.filter(|_| same_character);
        }
        if last.as_ref() != Some(&stats) {
            self.book.record_stats(stats.clone(), paths::now_unix());
            self.changed = true;
        }
        Some(stats)
    }

    /// A page counts once two looks agree on it.
    fn agreed(&mut self, kind: WindowKind, tab: Option<Tab>, page: Page) -> Option<Page> {
        let same = self.pending_pages.iter().any(|(k, t, p)| *k == kind && *t == tab && *p == page);
        self.pending_pages.retain(|(k, t, _)| !(*k == kind && *t == tab));
        if same {
            return Some(page);
        }
        self.pending_pages.push((kind, tab, page));
        None
    }

    fn read_equipment(&mut self, frame: &RgbImage, window: &FoundWindow, scale: f32) {
        let slots = self.finder.spec(window).slots.clone();
        let learnt = self.book.icons.clone();
        let row: Vec<Slot> = slots
            .iter()
            .map(|&(_, area)| {
                read_slot(frame, area_in(window, area), scale, &mut self.icons, &|k| learnt.get(&k).copied())
            })
            .collect();
        let Some(page) = self.agreed(WindowKind::Equipment, None, vec![row]) else { return };
        let Some(character) = self.book.current_mut() else { return };
        let ids: Vec<u32> =
            page[0].iter().filter_map(|s| if let Slot::Item { id, .. } = s { Some(*id) } else { None }).collect();
        if character.worn.iter().map(|w| w.id).collect::<Vec<_>>() == ids {
            return;
        }
        // Pieces still worn keep what their tooltips said.
        let old = std::mem::take(&mut character.worn);
        character.worn = ids
            .into_iter()
            .map(|id| old.iter().find(|w| w.id == id).cloned().unwrap_or(Worn { id, ..Worn::default() }))
            .collect();
        character.worn_at = paths::now_unix();
        self.changed = true;
    }

    fn read_tab(&mut self, frame: &RgbImage, window: &FoundWindow, scale: f32) {
        let spec = self.finder.spec(window).clone();
        let Some(grid) = &spec.grid else { return };
        let tab = match window.kind {
            WindowKind::Storage => Tab::Storage,
            _ => match open_tab(frame, window, &spec.tabs).and_then(|i| TABS.get(i)) {
                Some(tab) => *tab,
                None => return,
            },
        };
        let learnt = self.book.icons.clone();
        let page = read_grid(frame, window, grid, scale, &mut self.icons, &|k| learnt.get(&k).copied());
        let Some(page) = self.agreed(window.kind, Some(tab), page) else { return };
        let Some(character) = self.book.current_mut() else { return };
        let view = character.tabs.entry(tab).or_default();
        let before = view.rows.clone();
        view.place(page, paths::now_unix());
        self.changed |= view.rows != before;
    }

    /// The pointer rests on a slot: its tooltip names the item (an unknown icon is learnt) and, for a worn piece,
    /// gives its stats and upgrade slots left.
    fn learn_hovered(&mut self, frame: &RgbImage, client: Rect, window: &FoundWindow, at: Point, scale: f32) {
        let mut screen = FrameScreen {
            frame,
            origin: Point { x: client.x, y: client.y },
            cursor: Some(Point { x: client.x + at.x, y: client.y + at.y }),
        };
        let Some(hover) = self.hover.step_at_scale(&mut screen, client, scale, paths::uptime()) else { return };
        let Some(id) = hover.item.as_ref().and_then(|i| i.game_id()).and_then(|id| u32::try_from(id).ok()) else {
            return;
        };
        let spec = self.finder.spec(window).clone();
        let learnt = self.book.icons.clone();
        if let Some(grid) = &spec.grid {
            for row in 0..grid.rows {
                for col in 0..grid.cols {
                    let cell = (
                        grid.origin.0 + col as i32 * grid.pitch.0,
                        grid.origin.1 + row as i32 * grid.pitch.1,
                        grid.cell.0,
                        grid.cell.1,
                    );
                    let r = area_in(window, cell);
                    if r.contains(at)
                        && let Slot::Unknown { key, .. } =
                            read_slot(frame, r, scale, &mut self.icons, &|k| learnt.get(&k).copied())
                    {
                        self.book.learn_icon(key, id);
                        self.changed = true;
                    }
                }
            }
        }
        if window.kind == WindowKind::Equipment {
            let lines = self.tooltip_lines(frame, &hover, at, scale);
            let read = parse_tooltip(&lines);
            let enhanced = lines.iter().find_map(|l| enhancement(l));
            let name = hover.item.as_ref().map(|i| i.name.clone()).unwrap_or_default();
            if let Some(character) = self.book.current_mut()
                && let Some(piece) = character.worn.iter_mut().find(|w| w.id == id)
            {
                piece.name = name;
                if let Some((stats, left)) = read {
                    piece.stats = Some(stats);
                    piece.slots_left = left;
                }
                piece.enhanced = enhanced.or(piece.enhanced);
                self.changed = true;
            }
        }
    }

    /// The hovered tooltip's lines, top to bottom (Windows OCR of its light text).
    fn tooltip_lines(&mut self, frame: &RgbImage, hover: &Hover, at: Point, scale: f32) -> Vec<String> {
        let (w, h) = hover.tooltip_size;
        let (dx, dy) = config::TOOLTIP_OFFSET;
        let x = at.x + scaled(dx, scale);
        let y = match hover.pushed_up_height {
            Some(height) => frame.height as i32 - height,
            None => at.y + scaled(dy, scale),
        };
        let (x0, y0) = (x.max(0) as usize, y.max(0) as usize);
        let (x1, y1) = (((x + w).max(0) as usize).min(frame.width), ((y + h).max(0) as usize).min(frame.height));
        if x1 <= x0 || y1 <= y0 {
            return Vec::new();
        }
        let mask = Mask::threshold(&frame.crop(x0, y0, x1, y1).to_gray(), TOOLTIP_TEXT_MIN);
        let mut lines = self.lines.read_lines(&mask);
        lines.sort_by_key(|l| l.y);
        lines.into_iter().map(|l| l.text).collect()
    }

    fn save_debug(&mut self, frame: &RgbImage, window: &FoundWindow) {
        let Some(dir) = &self.debug_dir else { return };
        if self.debug_saved.iter().any(|(k, at)| *k == window.kind && at.elapsed() < DEBUG_SAVE_EVERY) {
            return;
        }
        self.debug_saved.retain(|(k, _)| *k != window.kind);
        self.debug_saved.push((window.kind, Instant::now()));
        let r = window.rect;
        let (x0, y0) = (r.x.max(0) as usize, r.y.max(0) as usize);
        let (x1, y1) = ((r.right().max(0) as usize).min(frame.width), (r.bottom().max(0) as usize).min(frame.height));
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let path = dir.join(format!("{:?}-{}.png", window.kind, paths::now_unix() as u64).to_lowercase());
        let _ = std::fs::create_dir_all(dir);
        if let Err(error) = std::fs::write(&path, encode_png(&frame.crop(x0, y0, x1, y1))) {
            crate::debug!("could not save {}: {error}", path.display());
        }
    }
}

/// A title's "(+N)": that many scrolls succeeded on the piece.
fn enhancement(line: &str) -> Option<u32> {
    let start = line.find("(+")? + 2;
    line[start..].chars().take_while(char::is_ascii_digit).collect::<String>().parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_files_stay_inside_the_specs_folder() {
        let dir = std::env::temp_dir();
        assert!(title_png(&dir, "../secret.png").is_none());
        assert!(title_png(&dir, "C:\\x.png").is_none());
        assert!(title_png(&dir, "a/b.png").is_none());
        assert!(title_png(&dir, "").is_none());
    }

    #[test]
    fn an_enhanced_title_gives_its_count() {
        assert_eq!(enhancement("Work Gloves (+3)"), Some(3));
        assert_eq!(enhancement("Work Gloves"), None);
    }
}
