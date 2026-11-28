//! Map guidance: which fields pay best for the character (`rating`, from `stats`' formulas or the player's own EXP
//! an hour), the way there (`crate::route`), and the boss timers of boss maps (`boss`). The platform supplies the maps
//! (maplestory.io's, as the map helper caches them), the training history, and the drops' value; this ranks them.

pub mod boss;
pub mod prefs;
pub mod rating;
pub mod stats;

use crate::mapinfo::{MapInfo, Mob};
use crate::route::Graph;
use crate::training::towns;

use rating::Rating;
use stats::CharacterStats;

/// A better map must beat the current one by this much to be offered (estimates are rough).
const BETTER_BY: f64 = 1.1;
/// Better maps offered.
pub const OFFERED: usize = 3;

/// A rated place of the graph.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rated {
    pub place: usize,
    pub rating: Rating,
}

/// Is a place somewhere to train: not a town (the data's flag or the towns list), with monsters.
fn is_field(graph: &Graph, place: usize) -> bool {
    let p = &graph.places[place];
    !p.is_town && !towns::is_town(&p.name) && !p.mobs.is_empty()
}

/// Every field's rating, best first: each place's best copy (maps sharing a name), `own` the player's EXP an hour
/// there (`rating::measured`), `drop_value` a monster's drops' value a kill.
pub fn rank(
    graph: &Graph,
    maps: &[MapInfo],
    stats: &CharacterStats,
    own: impl Fn(&str) -> Option<f64>,
    drop_value: impl Fn(&Mob) -> Option<f64>,
) -> Vec<Rated> {
    let mut best: Vec<Option<Rating>> = vec![None; graph.places.len()];
    for map in maps {
        let Some(place) = graph.of_id(map.id).filter(|&p| is_field(graph, p)) else { continue };
        let Some(rating) = rating::rate(map, stats, own(&map.name), &drop_value) else { continue };
        let slot = &mut best[place];
        if slot.is_none_or(|b| rating.exp_per_hour > b.exp_per_hour) {
            *slot = Some(rating);
        }
    }
    let mut rated: Vec<Rated> =
        best.into_iter().enumerate().filter_map(|(place, r)| Some(Rated { place, rating: r? })).collect();
    rated.sort_by(|a, b| b.rating.exp_per_hour.total_cmp(&a.rating.exp_per_hour).then(a.place.cmp(&b.place)));
    rated
}

/// The `OFFERED` best maps that beat `current` (by `BETTER_BY`) and can be reached from it, from `ranked` (`rank`).
pub fn better(graph: &Graph, ranked: &[Rated], current: Option<usize>) -> Vec<Rated> {
    let floor =
        current.and_then(|c| ranked.iter().find(|r| r.place == c)).map_or(0.0, |r| r.rating.exp_per_hour * BETTER_BY);
    let reachable = current.map(|c| graph.reachable(c));
    ranked
        .iter()
        .filter(|r| Some(r.place) != current && r.rating.exp_per_hour > floor)
        .filter(|r| reachable.as_ref().is_none_or(|ok| ok[r.place]))
        .take(OFFERED)
        .copied()
        .collect()
}

/// How much further than the nearest map with a monster a map with more of it may be.
const HUNT_DETOUR: u32 = 3;

/// The place to hunt `monster` from `from`: of the maps with it no more than `HUNT_DETOUR` further than the nearest,
/// the one with most spawn points of it (the nearer on a tie); `from` itself counts.
pub fn monster_map(graph: &Graph, from: usize, monster: &str) -> Option<usize> {
    let costs = graph.costs(from);
    let spawns = |at: usize| graph.places[at].mobs.iter().find(|(n, _)| n == monster).map(|(_, c)| *c);
    let with: Vec<(usize, u32, u32)> =
        (0..graph.places.len()).filter_map(|at| Some((at, costs[at]?, spawns(at)?))).collect();
    let nearest = with.iter().map(|&(_, cost, _)| cost).min()?;
    with.into_iter()
        .filter(|&(_, cost, _)| cost <= nearest + HUNT_DETOUR)
        .max_by_key(|&(at, cost, count)| (count, std::cmp::Reverse(cost), std::cmp::Reverse(at)))
        .map(|(at, ..)| at)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mapinfo::{Mob, Portal};
    use stats::Job;

    fn field(id: u32, name: &str, exp: u64, to: &[u32]) -> MapInfo {
        let mob = Mob { id, name: format!("Mob {id}"), level: 10, hp: 100, exp, count: 20, ..Mob::default() };
        let portals = to.iter().map(|&to| Portal { to, x: 0, y: 0, visible: true }).collect();
        MapInfo { id, name: name.into(), street: "Road".into(), mobs: vec![mob], portals, ..MapInfo::default() }
    }

    fn maps() -> Vec<MapInfo> {
        vec![
            field(1, "Plain Field", 10, &[2, 3]),
            field(2, "Good Field", 20, &[1]),
            field(3, "Better Field", 30, &[1]),
            field(4, "Island Field", 90, &[]),
            field(5, "Slightly Better Field", 10, &[1]),
            MapInfo { id: 6, name: "Henesys".into(), street: "Victoria Road".into(), ..field(6, "", 500, &[1]) },
        ]
    }

    #[test]
    fn better_maps_beat_this_one_and_can_be_reached() {
        let (maps, stats) = (maps(), CharacterStats::typical(Job::Warrior, 20));
        let graph = Graph::new(&maps);
        let ranked = rank(&graph, &maps, &stats, |_| None, |_| None);
        let names = |list: &[Rated]| list.iter().map(|r| graph.places[r.place].name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&ranked)[0], "Island Field");
        assert!(!names(&ranked).contains(&"Henesys".to_string()), "towns are not rated");
        let here = graph.of_id(1);
        assert_eq!(names(&better(&graph, &ranked, here)), ["Better Field", "Good Field"]);
        assert_eq!(names(&better(&graph, &ranked, None)), ["Island Field", "Better Field", "Good Field"]);
    }

    #[test]
    fn the_players_own_rate_ranks_a_map() {
        let (maps, stats) = (maps(), CharacterStats::typical(Job::Warrior, 20));
        let graph = Graph::new(&maps);
        let own = |name: &str| (name == "Slightly Better Field").then_some(1e9);
        let ranked = rank(&graph, &maps, &stats, own, |_| None);
        assert_eq!(graph.places[ranked[0].place].name, "Slightly Better Field");
        assert!(ranked[0].rating.measured);
    }

    #[test]
    fn a_monster_is_hunted_on_the_nearest_map_with_it() {
        let maps = maps();
        let graph = Graph::new(&maps);
        let from = graph.of_id(2).unwrap();
        assert_eq!(monster_map(&graph, from, "Mob 3"), graph.of_id(3));
        assert_eq!(monster_map(&graph, from, "Mob 4"), None, "not reachable");
        assert_eq!(monster_map(&graph, from, "Mob 2"), Some(from), "here");
        // More of it two maps on beats a few next door.
        let mut maps = self::maps();
        maps[0].mobs[0] = Mob { name: "Mob 3".into(), count: 5, ..maps[0].mobs[0].clone() };
        maps[2].mobs[0].count = 30;
        let graph = Graph::new(&maps);
        assert_eq!(monster_map(&graph, graph.of_id(2).unwrap(), "Mob 3"), graph.of_id(3));
    }
}
