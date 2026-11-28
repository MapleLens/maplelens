//! What the map guide shows, put together from the world (every cached map and the portal graph), the character
//! (read, or set on the card), the training sessions (the player's own EXP an hour on a map) and the drop book (what
//! the drops are worth). The ranking is worked out again only when one of those changes, and at most once a minute
//! for the session being played.

use std::collections::HashMap;
use std::sync::Arc;

use maplelens_core::drops;
use maplelens_core::guide::boss::{Due, minutes_text};
use maplelens_core::guide::rating::{Rating, measured, short};
use maplelens_core::guide::stats::CharacterStats;
use maplelens_core::guide::{Rated, better, rank};
use maplelens_core::mapinfo::Location;
use maplelens_core::render::guide_card::{BossLine, GuideView, MapLine, RouteLine, Tone};
use maplelens_core::route::{self, Guidance};
use maplelens_core::training::session::{Session, Tracker};
use maplelens_core::training::watcher::Training;

use super::App;
use crate::maps::world::World;
use crate::paths;

/// The saved sessions are read again this often (the training thread writes them each minute).
const HISTORY_EVERY_S: f64 = 60.0;
/// Data credit at the card's foot: maplestory.io's map data, and that the rates are estimates.
const CREDIT: &str = "Maps: maplestory.io \u{00b7} EXP/h estimated until you train there";

/// What the ranking was worked out from: the world's build, the character, the drop book, the catalog, the minute.
type RankKey = (u64, u32, u8, Option<u32>, Option<(u32, u32)>, u64, usize, u64);

#[derive(Default)]
pub struct Cache {
    key: Option<RankKey>,
    ranked: Arc<Vec<Rated>>,
    /// The saved sessions, newest first, and when they were read.
    history: (f64, Vec<Session>),
    prices: (usize, HashMap<u32, f64>),
    /// Where the card's better maps lead (its presses).
    pub better: Vec<Location>,
    /// The boss of the map being played (the Killed button's).
    pub boss: Option<String>,
}

fn line(name: &str, rating: &Rating, steps: Option<usize>) -> MapLine {
    MapLine {
        name: name.to_string(),
        exp: format!("{}/h", short(rating.exp_per_hour)),
        measured: rating.measured,
        drops: rating.drops_per_hour.filter(|v| *v >= 1.0).map(|v| format!("drops {}/h", short(v))),
        steps,
    }
}

impl App {
    pub(super) fn guide_view(
        &mut self,
        world: Option<&World>,
        location: Option<&Location>,
        training: &Training,
        now: f64,
    ) -> GuideView {
        let prefs = &self.guide.prefs;
        let stats = CharacterStats::from_reading(&self.guide.reading, prefs.level, prefs.job);
        let read = self.guide.reading.level.is_some();
        let source = match (read, prefs.level_set) {
            (true, _) => "your stats",
            (false, true) => "typical build",
            (false, false) => "set your level",
        };
        let mut view = GuideView {
            map: location.map(|l| l.name.clone()).unwrap_or_default(),
            character: format!("Lv {} \u{00b7} {source}", stats.level),
            job: stats.job.name().to_string(),
            editable: !read,
            better_note: "Loading the maps\u{2026}".into(),
            credit: CREDIT.into(),
            ..GuideView::default()
        };
        let Some(world) = world else { return view };
        let graph = &world.graph;
        let place = location.and_then(|l| graph.find(l));
        if let Some(at) = place {
            view.map = graph.places[at].name.clone();
        }
        let ranked = self.ranked(world, &stats, training, now);
        let here = place.and_then(|p| ranked.iter().find(|r| r.place == p));
        view.here = here.map(|r| line(&view.map, &r.rating, None));
        let offered = better(graph, &ranked, place);
        self.guide.cache.better = offered.iter().map(|r| graph.places[r.place].location()).collect();
        view.better = offered
            .iter()
            .map(|r| {
                let steps = place.and_then(|from| route::between(graph, from, r.place)).map(|route| route.steps.len());
                line(&graph.places[r.place].name, &r.rating, steps)
            })
            .collect();
        view.better_note = if ranked.is_empty() { "No map rated yet" } else { "None better within reach" }.into();
        view.route = self.route_line(world, location, now);
        view.boss = self.boss_line(world, place, now);
        view
    }

    /// Every field rated for `stats`, worked out again when something it comes from changed.
    fn ranked(&mut self, world: &World, stats: &CharacterStats, training: &Training, now: f64) -> Arc<Vec<Rated>> {
        let catalog = Arc::as_ptr(&self.catalog) as usize;
        let cache = &mut self.guide.cache;
        if cache.prices.0 != catalog {
            let items = drops::items_by_id(self.catalog.items());
            cache.prices = (catalog, items.into_iter().filter_map(|(id, item)| Some((id, item.price?))).collect());
        }
        if now - cache.history.0 >= HISTORY_EVERY_S {
            let tracker = std::fs::read_to_string(paths::training_file()).map(|t| Tracker::from_json(&t));
            let mut history = tracker.map(|t| t.history().to_vec()).unwrap_or_default();
            history.reverse();
            cache.history = (now, history);
        }
        let key = (
            world.generation,
            stats.level,
            stats.job as u8,
            self.guide.reading.accuracy,
            self.guide.reading.damage,
            self.drops.book_generation(),
            catalog,
            (now / HISTORY_EVERY_S) as u64,
        );
        if cache.key != Some(key) {
            let sessions: Vec<&Session> =
                std::iter::once(&training.exp.session).chain(cache.history.1.iter()).collect();
            let own = |map: &str| measured(sessions.iter().copied(), map);
            let prices = &cache.prices.1;
            let value = |mob: &maplelens_core::mapinfo::Mob| self.drops.drop_value(mob, prices);
            cache.ranked = Arc::new(rank(&world.graph, &world.maps, stats, own, value));
            cache.key = Some(key);
        }
        cache.ranked.clone()
    }

    /// The route being followed: the next portal from here, or the arrival (the journey ends 10 s after it).
    fn route_line(&mut self, world: &World, location: Option<&Location>, now: f64) -> Option<RouteLine> {
        let journey = self.guide.journey.as_mut()?;
        let (guidance, over) = journey.update(&world.graph, location, now);
        let to = journey.to.name.clone();
        if over {
            self.guide.journey = None;
        }
        let (next, left, arrived) = match guidance {
            Guidance::Next { step, left } => (route::step_text(&world.graph, &step), Some(left), false),
            Guidance::Arrived => ("You have arrived".to_string(), None, true),
            Guidance::Unknown => ("Waiting for the minimap's map name".to_string(), None, false),
            Guidance::NoWay => ("No way from here in the map data".to_string(), None, false),
        };
        Some(RouteLine { to, next, left, arrived })
    }

    /// On a map the data puts a boss on: its timers, the player's channel first.
    fn boss_line(&mut self, world: &World, place: Option<usize>, now: f64) -> Option<BossLine> {
        let boss =
            place.and_then(|p| world.maps_of(p).flat_map(|m| m.mobs.iter()).find(|m| m.boss).map(|m| m.name.clone()));
        self.guide.cache.boss = boss.clone();
        let boss = boss?;
        let prefs = &self.guide.prefs;
        let timers = prefs
            .bosses
            .timers(&boss, prefs.window(&boss), now)
            .into_iter()
            .map(|t| {
                let since = format!("killed {} ago", minutes_text(t.since_s));
                let (due, tone) = match t.due {
                    Due::Unknown => ("window not known".to_string(), Tone::Plain),
                    Due::Waiting { in_s } => (format!("due in {}", minutes_text(in_s)), Tone::Plain),
                    Due::Window { left_s } => (format!("up within {}", minutes_text(left_s)), Tone::Soon),
                    Due::Up => ("surely up".to_string(), Tone::Up),
                };
                (t.channel, since, due, tone)
            })
            .collect();
        Some(BossLine { name: boss, channel: prefs.bosses.channel, timers })
    }
}
