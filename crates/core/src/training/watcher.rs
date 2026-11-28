//! Training from frames: the EXP bar and the quickslots' potions about once a second, the minimap's map name every
//! few seconds, into the session tracker and the party quest tracker. The platform calls `step` from its capture
//! loop, and hands over the potions' icons (`add_potion_icon`) as it loads them.

use std::sync::Arc;

use super::buffs::{self, BuffEnded, BuffWatcher};
use super::hud_reads::{self, NameVote};
use super::kpq::{QuestTracker, Run};
use super::levels::LevelTime;
use super::loot::{self, settle_name};
use super::map_name::{MapName, same_place};
use super::pickups::{Message, PickupLog};
use super::potions::{LowPotion, LowPotions, PotionWatcher, Potions};
use super::session::{Session, Tracker, TrainingView};
use crate::config;
use crate::geometry::{Rect, scaled, ui_scale};
use crate::image::RgbImage;
use crate::mapinfo::Location;
use crate::market::catalog::Catalog;
use crate::pipeline::Screen;
use crate::vision::gauge::read_exp;
use crate::vision::hud::find_bar;
use crate::vision::item_icon::IconSet;
use crate::vision::minimap::find_title;
use crate::vision::quickslot;
use crate::vision::reader::{ImageOcr, OcrAnswer};

/// EXP arrives a monster at a time; once a second is plenty and costs a few milliseconds.
const EXP_POLL_S: f64 = 1.0;
/// The map changes rarely, and each look may ask OCR for two lines.
const MAP_POLL_S: f64 = 2.0;
/// The minimap's corner of the client, at UI scale 1: the window grows with the map's name.
const MINIMAP_AREA: (i32, i32) = (900, 100);
/// A map name not read again for this long (the minimap closed or moved) is no longer trusted.
const MAP_KEEP_S: f64 = 120.0;
/// The bar counts as in view while it was read this recently.
const LIVE_S: f64 = 10.0;
/// Room around the quickslots for their icons to be searched in, at 1x.
const QUICKSLOT_REACH: f32 = 6.0;
/// The gain messages are looked at this often: a busy stack moves several lines a second, and each line must be
/// seen twice where the stack's moves put it.
const NOTICE_POLL_S: f64 = 0.5;
/// The character's name is read this often (it changes only on a switch).
const NAME_POLL_S: f64 = 10.0;

/// Everything the cards and the page show about training.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Training {
    pub exp: TrainingView,
    pub quest: Option<Run>,
    /// The minimap window's right edge from the client's left, while it is on screen: a card in the top-left corner
    /// goes beside it.
    pub minimap_right: Option<i32>,
    /// The session's potions from the quickslots.
    pub potions: Potions,
    /// The map being played, as the minimap names it (its street from a reading of the settled name): what the map
    /// drops panel looks up.
    pub location: Option<Location>,
    /// When the bar, its EXP and the minimap's title were last found: what the status pill tells the player to fix.
    pub seen: HudSeen,
    /// Sessions before this one, oldest first (the report pages through them).
    pub history: Arc<Vec<Session>>,
    /// Finished levels, oldest first, and the one going on (play time, where it was first seen).
    pub levels: Arc<Vec<LevelTime>>,
    pub level_running: Option<(f64, f64)>,
    /// The last quickslot potion to fall under the player's number.
    pub low_potion: Option<LowPotion>,
    /// The last picked buff to end.
    pub buff_ended: Option<BuffEnded>,
}

/// When parts of the HUD were last found (Unix seconds; None: not since the watcher started).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HudSeen {
    /// The watcher's first look: how long a part has been missing when it was never found.
    pub since: Option<f64>,
    /// The status bar's outline.
    pub bar: Option<f64>,
    /// The EXP read off it.
    pub exp: Option<f64>,
    /// The minimap's title.
    pub minimap: Option<f64>,
}

/// "Hidden  Street " -> "Hidden Street"; OCR's stray marks at either end are dropped.
fn clean(text: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    let words = words.into_iter().skip_while(|w| !w.chars().any(char::is_alphanumeric));
    let mut words: Vec<&str> = words.collect();
    while words.last().is_some_and(|w| !w.chars().any(|c| c.is_alphanumeric() || c == '>')) {
        words.pop();
    }
    words.join(" ")
}

pub struct TrainingWatcher {
    tracker: Tracker,
    quest: QuestTracker,
    ocr: Box<dyn ImageOcr + Send>,
    place: MapName,
    map: Option<(String, f64)>,
    /// The street read with the settled map name ("" until one was).
    street: String,
    minimap_right: Option<i32>,
    scale: Option<f32>,
    next_exp: f64,
    next_map: f64,
    icons: IconSet,
    potions: PotionWatcher,
    seen: HudSeen,
    pickups: PickupLog,
    next_notice: f64,
    /// The status bar's top on the frame, and the UI scale it gave, from the last look at it.
    bar_top: Option<i32>,
    names: NameVote,
    next_name: f64,
    catalog: Option<Arc<Catalog>>,
    /// The drops of the map's monsters, when known: a cut item name is matched to these first.
    drops: Vec<String>,
    low: LowPotions,
    buffs: BuffWatcher,
    history: Arc<Vec<Session>>,
    levels: Arc<Vec<LevelTime>>,
    /// The message and buff corners as last grabbed, kept for `--debug` when asked.
    keep_areas: bool,
    areas: (Option<RgbImage>, Option<RgbImage>),
}

impl TrainingWatcher {
    pub fn new(ocr: Box<dyn ImageOcr + Send>, tracker: Tracker) -> Self {
        Self {
            tracker,
            quest: QuestTracker::default(),
            ocr,
            place: MapName::default(),
            map: None,
            street: String::new(),
            minimap_right: None,
            scale: None,
            next_exp: f64::NEG_INFINITY,
            next_map: f64::NEG_INFINITY,
            icons: IconSet::default(),
            potions: PotionWatcher::default(),
            seen: HudSeen::default(),
            pickups: PickupLog::default(),
            next_notice: f64::NEG_INFINITY,
            bar_top: None,
            names: NameVote::default(),
            next_name: f64::NEG_INFINITY,
            catalog: None,
            drops: Vec::new(),
            low: LowPotions::default(),
            buffs: BuffWatcher::default(),
            history: Arc::default(),
            levels: Arc::default(),
            keep_areas: false,
            areas: (None, None),
        }
    }

    /// The price list: loot is valued by it, potions used by its NPC prices, and cut item names matched to it.
    pub fn set_catalog(&mut self, catalog: Arc<Catalog>) {
        self.catalog = Some(catalog);
    }

    /// The drops of the map's monsters (names), when known.
    pub fn set_drop_names(&mut self, names: Vec<String>) {
        self.drops = names;
    }

    /// Tell when a quickslot potion falls under this many (0: never).
    pub fn set_potion_low(&mut self, threshold: u32) {
        self.low.set_threshold(threshold);
    }

    /// The items whose buffs ending should be told (names as the item list spells them).
    pub fn set_buff_chime(&mut self, names: &[String]) {
        self.buffs.set_watched(names);
    }

    /// Keep the message and buff corners as grabbed, for `take_areas` (`--debug` saves them).
    pub fn keep_areas(&mut self, keep: bool) {
        self.keep_areas = keep;
    }

    /// The message corner (when it held a line) and the buff corner since the last call.
    pub fn take_areas(&mut self) -> (Option<RgbImage>, Option<RgbImage>) {
        std::mem::take(&mut self.areas)
    }

    /// A healing or buff item's icon (PNG from maplestory.io), so the quickslots can tell it. False when unreadable.
    pub fn add_potion_icon(&mut self, id: u32, name: &str, png: &[u8]) -> bool {
        self.icons.add_png(id, name, png)
    }

    pub fn potion_icons(&self) -> usize {
        self.icons.len()
    }

    pub fn tracker(&self) -> &Tracker {
        &self.tracker
    }

    pub fn tracker_mut(&mut self) -> &mut Tracker {
        &mut self.tracker
    }

    /// Look at the game when due. `bounds` is the client area on `screen`; `now` is seconds since the epoch.
    /// Returns whether anything was read.
    pub fn step(&mut self, screen: &mut dyn Screen, bounds: Rect, now: f64) -> bool {
        let mut looked = false;
        self.seen.since.get_or_insert(now);
        if now >= self.next_exp {
            self.next_exp = now + EXP_POLL_S;
            looked = true;
            let height = bounds.h.min(scaled(config::STATUS_BAR_STRIP_HEIGHT, ui_scale(bounds)));
            let strip_at = (bounds.x, bounds.bottom() - height);
            let strip = screen.grab(Rect::new(strip_at.0, strip_at.1, bounds.w, height));
            let bar = find_bar(&strip);
            let reading = bar.and_then(|bar| {
                self.scale = Some(bar.width as f32 / config::STATUS_BAR_WIDTH as f32);
                read_exp(&strip, bar)
            });
            if let Some(bar) = bar {
                self.seen.bar = Some(now);
                self.bar_top = Some(strip_at.1 + bar.top as i32);
            }
            if reading.is_some() {
                self.seen.exp = Some(now);
            }
            self.tracker.observe(now, reading);
            if let Some(bar) = bar.filter(|_| !self.icons.is_empty()) {
                self.look_at_quickslots(screen, bar, strip_at, now);
            }
            if let Some(bar) = bar.filter(|_| now >= self.next_name) {
                self.next_name = now + NAME_POLL_S;
                let scale = self.scale.unwrap_or_else(|| ui_scale(bounds));
                let read = hud_reads::name(screen, bar, strip_at, scale, self.ocr.as_mut());
                if let Some(name) = self.names.read(read) {
                    self.tracker.set_character(name);
                }
            }
            if let Some(bar) = bar.filter(|_| self.buffs.due(now) && !self.icons.is_empty()) {
                let scale = self.scale.unwrap_or_else(|| ui_scale(bounds));
                let image = screen.grab(buffs::area(bounds, scale));
                self.buffs.look(&image, &mut self.icons, quickslot::scale_of(bar), now);
                if self.keep_areas {
                    self.areas.1 = Some(image);
                }
            }
        }
        if now >= self.next_notice
            && let Some(bar_top) = self.bar_top
        {
            self.next_notice = now + NOTICE_POLL_S;
            looked = true;
            self.look_at_notices(screen, bounds, bar_top, now);
        }
        if now >= self.next_map {
            self.next_map = now + MAP_POLL_S;
            looked = true;
            self.look_at_minimap(screen, bounds, now);
        }
        looked
    }

    /// The quickslots sit over the bar's right end, above the strip the bar was found in: grabbed on their own.
    fn look_at_quickslots(
        &mut self,
        screen: &mut dyn Screen,
        bar: crate::vision::hud::Bar,
        strip_at: (i32, i32),
        now: f64,
    ) {
        let reach = (QUICKSLOT_REACH * quickslot::scale_of(bar)).ceil() as i32;
        let slots = quickslot::area(bar, strip_at);
        let area = Rect::new(slots.x - reach, slots.y - reach, slots.w + 2 * reach, slots.h + 2 * reach);
        let image = screen.grab(area);
        let origin = (strip_at.0 - area.x, strip_at.1 - area.y);
        let totals = self.potions.look(&image, bar, origin, &mut self.icons, now).clone();
        let icons = &self.icons;
        let name = |id: u32| icons.icon(id).map(|i| i.name.clone()).unwrap_or_default();
        if let Some(catalog) = &self.catalog {
            for &id in totals.keys() {
                if let Some((price, _)) = loot::shop_price(catalog, &name(id)) {
                    self.tracker.set_potion_cost(id, price);
                }
            }
        }
        self.low.check(&totals, name, now);
        self.tracker.observe_potions(now, &totals, name);
    }

    /// The gain messages: each counted once into the session, item names settled and valued.
    fn look_at_notices(&mut self, screen: &mut dyn Screen, bounds: Rect, bar_top: i32, now: f64) {
        let scale = self.scale.unwrap_or_else(|| ui_scale(bounds));
        let (lines, image) = hud_reads::notices(screen, bounds, bar_top, scale, self.ocr.as_mut());
        if self.keep_areas && !lines.is_empty() {
            self.areas.0 = Some(image);
        }
        let catalog = self.catalog.clone();
        let messages: Vec<Message> = self
            .pickups
            .look(&lines, now)
            .into_iter()
            .map(|message| match message {
                Message::Item { name, count, tab, cut } => {
                    let name = settle_name(&name, cut, &self.drops, catalog.as_deref());
                    Message::Item { name, count, tab, cut: false }
                }
                other => other,
            })
            .collect();
        if !messages.is_empty() {
            self.tracker.observe_pickups(now, &messages, |name| catalog.as_deref().and_then(|c| loot::worth(c, name)));
        }
    }

    fn look_at_minimap(&mut self, screen: &mut dyn Screen, bounds: Rect, now: f64) {
        let scale = self.scale.unwrap_or_else(|| ui_scale(bounds));
        let (w, h) = MINIMAP_AREA;
        let area = Rect::new(bounds.x, bounds.y, scaled(w, scale).min(bounds.w), scaled(h, scale).min(bounds.h));
        let title = find_title(&screen.grab(area), scale);
        self.minimap_right = title.as_ref().map(|t| t.right as i32);
        if title.is_some() {
            self.seen.minimap = Some(now);
        }
        // The pointer over the title changes what OCR reads; two looks with it held still would be a new map.
        let pointed = screen
            .cursor()
            .zip(self.minimap_right)
            .is_some_and(|(p, right)| p.x >= area.x && p.x < area.x + right && p.y >= area.y && p.y < area.bottom());
        let read = title.filter(|_| !pointed).and_then(|title| {
            match (self.ocr.recognize_image(&title.street), self.ocr.recognize_image(&title.map)) {
                (OcrAnswer::Text(street), OcrAnswer::Text(map)) => Some((clean(&street), clean(&map))),
                _ => None,
            }
        });
        if let Some((street, map)) = read.filter(|(_, map)| !map.is_empty()) {
            if let Some(settled) = self.place.read(&map) {
                // A street read with another map's name (one odd read while the settled one holds) is not its own.
                if same_place(&map, settled) {
                    self.street = street;
                }
                self.map = Some((settled.to_string(), now));
            }
        } else if pointed && let Some((_, seen)) = &mut self.map {
            *seen = now;
        }
        if self.map.as_ref().is_some_and(|(_, seen)| now - seen > MAP_KEEP_S) {
            self.map = None;
            self.street.clear();
            self.place.clear();
        }
        let map = self.map.as_ref().map(|(m, _)| m.clone());
        self.quest.update(map.as_deref(), now);
        self.tracker.set_map(map, now);
    }

    pub fn training(&mut self, now: f64) -> Training {
        let exp = self.tracker.view(now, LIVE_S);
        let potions = Potions::new(&exp.session.potions, &self.icons);
        let location = self.map.as_ref().map(|(map, _)| Location::new(&self.street, map));
        let (quest, minimap_right, seen) = (self.quest.current(now), self.minimap_right, self.seen);
        // Shared, not copied, while they stay the same (the UI compares every update).
        if self.history.as_slice() != self.tracker.history() {
            self.history = Arc::new(self.tracker.history().to_vec());
        }
        if self.levels.as_slice() != self.tracker.level_times() {
            self.levels = Arc::new(self.tracker.level_times().to_vec());
        }
        Training {
            exp,
            quest,
            minimap_right,
            potions,
            location,
            seen,
            history: self.history.clone(),
            levels: self.levels.clone(),
            level_running: self.tracker.level_running(),
            low_potion: self.low.last().cloned(),
            buff_ended: self.buffs.ended().cloned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::clean;

    #[test]
    fn ocr_debris_is_dropped() {
        assert_eq!(clean(" Hidden  Street "), "Hidden Street");
        assert_eq!(clean("' Free Market <3> ."), "Free Market <3>");
    }
}
