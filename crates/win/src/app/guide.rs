//! The map guide on the UI thread: opened by the EXP strip's compass button and closed by its X (never by itself),
//! placed like the drops panel (off the strip, or off the drops panel when that is open, or where it was dragged),
//! only over the game (rule 5) and click-through (rule 3: presses are read by `pointer`). What it shows is put
//! together in `guide_view`; this keeps its state (the route being followed, the boss timers, the level and job set
//! on the card, saved to guide.json) and watches the EXP for a boss kill whether the card is open or not.

use std::path::PathBuf;
use std::sync::Arc;

use maplelens_core::geometry::{Point, Rect};
use maplelens_core::guide::boss::kill_from_gain;
use maplelens_core::guide::prefs::GuidePrefs;
use maplelens_core::guide::stats::CharacterReading;
use maplelens_core::mapinfo::{Location, Mob};
use maplelens_core::placement::{fraction_of, nearest_corner, place_at, place_in_corner, place_off_card};
use maplelens_core::render::guide_card::{GuideView, Hit, hit, render_guide_card};
use maplelens_core::render::{RgbaImage, theme};
use maplelens_core::route::Journey;
use windows::Win32::Foundation::HWND;

use super::App;
use super::pointer::Card;
use crate::game;
use crate::layered::LayeredWindow;
use crate::maps::cache::cache_dir;
use crate::maps::world::{self, World};
use crate::paths;

/// Between the card and what it sits off, at the cards' scale 1 (the drops panel's gap).
const GAP: f32 = 6.0;
/// Two EXP readings further apart than this are not one moment: their difference is no single kill.
const KILL_GAP_S: f64 = 5.0;
/// With --debug, the game window on a boss map is saved this often (debug\guide\): the channel is set by hand until
/// the Change Channel window can be read, and there is no capture of it yet.
const DEBUG_SAVE_EVERY_S: f64 = 60.0;

pub struct GuideUi {
    window: LayeredWindow,
    open: bool,
    pub(super) prefs: GuidePrefs,
    /// Every cached map and the portal graph, built on its own thread once the game is being played.
    world: Option<world::Shared>,
    pub(super) journey: Option<Journey>,
    /// What the character session's reader read off the Character Info window (nothing yet: the card's level and
    /// job stand in).
    pub(super) reading: CharacterReading,
    /// The view as last drawn (for hit tests between ticks) and its picture.
    drawn: Option<(GuideView, Option<Hit>, u32, Arc<RgbaImage>)>,
    pub(super) cache: super::guide_view::Cache,
    /// The session's EXP at the last update, and when (Unix seconds): a jump is a kill.
    gained: Option<(u64, f64)>,
    /// --debug: when the game window on a boss map was last saved.
    debug: Option<f64>,
}

fn prefs_file() -> PathBuf {
    paths::data_dir().join("guide.json")
}

impl GuideUi {
    pub fn new(debug: bool) -> windows::core::Result<Self> {
        let prefs = std::fs::read_to_string(prefs_file()).map(|t| GuidePrefs::from_json(&t)).unwrap_or_default();
        Ok(Self {
            window: LayeredWindow::new()?,
            open: false,
            prefs,
            world: None,
            journey: None,
            reading: CharacterReading::default(),
            drawn: None,
            cache: Default::default(),
            gained: None,
            debug: debug.then_some(0.0),
        })
    }

    pub fn hide(&mut self) {
        self.window.hide();
    }

    pub fn rect(&self) -> Option<Rect> {
        self.window.rect().filter(|_| self.window.visible())
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn toggle(&mut self) {
        self.open = !self.open;
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    /// The character the estimates are for, as the Character Info window was read (the character session's reader
    /// calls this); a reading without a level leaves the card's.
    #[allow(dead_code)]
    pub fn set_character(&mut self, reading: CharacterReading) {
        self.reading = reading;
    }

    /// What is under `cursor` on the card as last drawn at `scale`.
    pub fn hit_at(&self, cursor: Point, scale: f32) -> Option<Hit> {
        let card = self.rect().filter(|r| r.contains(cursor))?;
        let (view, ..) = self.drawn.as_ref()?;
        let factor = theme::CARD_SCALE * scale;
        hit(view, (cursor.x - card.x) as f32 / factor, (cursor.y - card.y) as f32 / factor)
    }

    pub(super) fn save(&self) {
        if let Err(error) = paths::write_atomic(&prefs_file(), self.prefs.to_json().as_bytes()) {
            crate::warn!("could not save the map guide: {error}");
        }
    }

    /// The world, the loader started on the first ask.
    pub(super) fn world(&mut self) -> Option<Arc<World>> {
        let shared = self.world.get_or_insert_with(|| world::spawn(cache_dir().join("maps")));
        shared.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Follow `to` from where the player is (a better map pressed, a monster's map; other cards may call this).
    pub fn route_to(&mut self, to: Location) {
        crate::info!("map guide: route to {} : {}", to.street, to.name);
        self.journey = Some(Journey::new(to));
        self.open = true;
    }
}

impl App {
    pub(super) fn follow_guide(&mut self) {
        let Some((hwnd, training)) = self.training.clone() else { return self.guide.hide() };
        let world = training.location.as_ref().and_then(|_| self.guide.world());
        if let Some(world) = &world {
            self.watch_boss_kills(world, training.location.as_ref(), training.exp.session.gained);
        }
        let hwnd = HWND(hwnd as *mut _);
        if let Some(world) = &world {
            self.save_boss_frame(world, training.location.as_ref(), hwnd);
        }
        let shown =
            self.settings.overlay_enabled && self.guide.open && game::is_alive(hwnd) && game::is_foreground(hwnd);
        let client = shown.then(|| game::client_rect(hwnd)).flatten();
        let Some(client) = client else { return self.guide.hide() };
        let scale = self.card_scale(client);
        let now = paths::now_unix();
        let view = self.guide_view(world.as_deref(), training.location.as_ref(), &training, now);
        let hover = game::cursor().and_then(|c| {
            let card = self.guide.rect().filter(|r| r.contains(c))?;
            let factor = theme::CARD_SCALE * scale;
            hit(&view, (c.x - card.x) as f32 / factor, (c.y - card.y) as f32 / factor)
        });
        let stale =
            self.guide.drawn.as_ref().is_none_or(|(v, h, s, _)| *v != view || *h != hover || *s != scale.to_bits());
        if stale {
            let image = Arc::new(render_guide_card(&self.fonts, &view, hover, scale));
            self.guide.drawn = Some((view, hover, scale.to_bits(), image));
        }
        let Some((.., image)) = self.guide.drawn.clone() else { return };
        let size = (image.width as i32, image.height as i32);
        let Some((x, y)) = self.guide_spot(client, size, scale, training.minimap_right) else {
            return self.guide.hide();
        };
        if stale || !self.guide.window.visible() {
            self.guide.window.set_image(&image, x, y);
        } else {
            self.guide.window.move_to(x, y);
        }
    }

    /// Where the card goes: where it is being dragged or was let go, else off the drops panel when that is open
    /// (the panel sits off the strip), else off the EXP strip as the panel does, else (the strip gone between
    /// sessions, on the way somewhere) in the strip's corner.
    fn guide_spot(&self, client: Rect, size: (i32, i32), scale: f32, minimap: Option<i32>) -> Option<(i32, i32)> {
        let dragged = self.pointer.dragged(Card::Guide).map(|at| fraction_of(client, at));
        if let Some(fraction) = dragged.or(self.guide.prefs.at) {
            return place_at(client, size, fraction);
        }
        let gap = (GAP * scale).round() as i32;
        let Some(strip) = self.training_window.rect().filter(|_| self.training_window.visible()) else {
            let margin = (super::training::MARGIN * scale).round() as i32;
            return place_in_corner(client, size, self.settings.training_corner, margin, None, minimap);
        };
        let corner = nearest_corner(strip, client);
        if let Some(panel) = self.drops.panel_rect() {
            // Beside the panel, on the side away from the client's edge.
            let x = if corner.is_left() { panel.right() + gap } else { panel.x - gap - size.0 };
            let y = if corner.is_top() { panel.y } else { panel.bottom() - size.1 };
            let fits = x >= client.x && x + size.0 <= client.right() && y >= client.y && y + size.1 <= client.bottom();
            if fits {
                return Some((x, y));
            }
        }
        place_off_card(strip, size, corner, gap, client)
    }

    /// The drops panel's "Where to hunt": the route to the nearby map with most of the monster whose page is open.
    pub(super) fn hunt_page_monster(&mut self) {
        let Some(monster) = self.drops.page_monster() else { return };
        let here = self.training.as_ref().and_then(|(_, t)| t.location.clone());
        let Some(world) = self.guide.world() else { return };
        let Some(from) = here.as_ref().and_then(|l| world.graph.find(l)) else { return };
        match maplelens_core::guide::monster_map(&world.graph, from, &monster) {
            Some(place) => self.guide.route_to(world.graph.places[place].location()),
            None => crate::info!("map guide: no map with {monster} in reach"),
        }
    }

    /// A press let go on the card.
    pub(super) fn press_guide(&mut self, hit: Hit) {
        let now = paths::now_unix();
        match hit {
            Hit::Close => self.guide.close(),
            Hit::LevelDown | Hit::LevelUp => self.guide.prefs.step_level(hit == Hit::LevelUp),
            Hit::Job => self.guide.prefs.job = self.guide.prefs.job.next(),
            Hit::Better(i) => {
                if let Some(to) = self.guide.cache.better.get(i).cloned() {
                    self.guide.route_to(to);
                }
            }
            Hit::StopRoute => self.guide.journey = None,
            Hit::ChannelDown | Hit::ChannelUp => self.guide.prefs.bosses.step_channel(hit == Hit::ChannelUp),
            Hit::Killed => {
                if let Some(boss) = self.guide.cache.boss.clone() {
                    self.guide.prefs.bosses.killed(&boss, now);
                }
            }
        }
        self.guide.save();
    }

    /// --debug, on a boss map with the game in front: the game window once a minute, as candidate fixtures for
    /// reading the channel off the Change Channel window (none exist yet) and for the guide's placement.
    fn save_boss_frame(&mut self, world: &World, location: Option<&Location>, hwnd: HWND) {
        let now = paths::now_unix();
        if self.guide.debug.is_none_or(|at| now - at < DEBUG_SAVE_EVERY_S) {
            return;
        }
        let Some(place) = location.and_then(|l| world.graph.find(l)) else { return };
        if !world.maps_of(place).any(|m| m.mobs.iter().any(|b| b.boss)) || !game::is_foreground(hwnd) {
            return;
        }
        let Some(client) = game::client_rect(hwnd) else { return };
        self.guide.debug = Some(now);
        let frame = maplelens_core::pipeline::Screen::grab(&mut crate::capture::GdiScreen::new(), client);
        let path = std::path::Path::new("debug").join("guide").join(format!("boss_{}.png", now as u64));
        let saved = std::fs::create_dir_all(path.parent().unwrap_or(&path))
            .and_then(|()| std::fs::write(&path, maplelens_core::image::encode_png(&frame)));
        match saved {
            Ok(()) => crate::debug!("map guide: saved {}", path.display()),
            Err(error) => crate::warn!("could not save {}: {error}", path.display()),
        }
    }

    /// The boss's EXP arriving at once on its map is its kill, on the channel the player set.
    fn watch_boss_kills(&mut self, world: &World, location: Option<&Location>, gained: u64) {
        let now = paths::now_unix();
        let last = self.guide.gained.replace((gained, now));
        let Some((before, _)) = last.filter(|&(before, at)| gained > before && now - at <= KILL_GAP_S) else { return };
        let Some(place) = location.and_then(|l| world.graph.find(l)) else { return };
        let mobs: Vec<Mob> = world.maps_of(place).flat_map(|m| m.mobs.iter().cloned()).collect();
        if let Some(boss) = kill_from_gain(&mobs, gained - before).map(|m| m.name.clone())
            && self.guide.prefs.bosses.killed(&boss, now)
        {
            crate::info!("map guide: {boss} killed on channel {}", self.guide.prefs.bosses.channel);
            self.guide.save();
        }
    }
}
