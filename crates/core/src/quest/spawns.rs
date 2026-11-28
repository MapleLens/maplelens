//! Where to hunt a monster: every map's spawn points, ranked per monster.
//!
//! More spawn points of a monster means more of it on screen at once, so the best map is the one with the most;
//! between equals, the one where it is a larger share of the spawns (fewer others in the way).

use std::collections::HashMap;

/// One map's spawn points.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MapSpawns {
    pub id: u32,
    pub name: String,
    pub street: String,
    pub is_town: bool,
    /// (monster id, spawn points), in map order.
    pub mobs: Vec<(u32, u32)>,
}

/// Kerning City's party quest stages: entered as a party for the quest's own goals, never a place to hunt.
/// (Jump quests such as The Forest of Patience are marked as towns, which are left out anyway.)
const NOT_FOR_HUNTING: [&str; 1] = ["Accompaniment"];

/// A map to hunt one monster on.
#[derive(Clone, Debug, PartialEq)]
pub struct Spot {
    pub map: u32,
    pub name: String,
    pub street: String,
    /// Spawn points of this monster there.
    pub count: u32,
    /// Its share of the map's spawn points, 0..1.
    pub share: f32,
}

#[derive(Clone, Debug, Default)]
pub struct SpawnIndex {
    by_mob: HashMap<u32, Vec<Spot>>,
}

impl SpawnIndex {
    pub fn new(maps: &[MapSpawns]) -> Self {
        let mut by_mob: HashMap<u32, Vec<Spot>> = HashMap::new();
        for map in maps.iter().filter(|m| !m.is_town && !NOT_FOR_HUNTING.iter().any(|w| m.name.contains(w))) {
            let total: u32 = map.mobs.iter().map(|&(_, count)| count).sum();
            for &(mob, count) in &map.mobs {
                by_mob.entry(mob).or_default().push(Spot {
                    map: map.id,
                    name: map.name.clone(),
                    street: map.street.clone(),
                    count,
                    share: count as f32 / total as f32,
                });
            }
        }
        for spots in by_mob.values_mut() {
            spots.sort_by(|a, b| b.count.cmp(&a.count).then(b.share.total_cmp(&a.share)).then(a.map.cmp(&b.map)));
        }
        Self { by_mob }
    }

    pub fn is_empty(&self) -> bool {
        self.by_mob.is_empty()
    }

    /// The best `n` maps for `mob`, best first (none when it spawns nowhere: a boss, or a quest's own map).
    pub fn best(&self, mob: u32, n: usize) -> &[Spot] {
        self.by_mob.get(&mob).map_or(&[], |spots| &spots[..n.min(spots.len())])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(id: u32, name: &str, is_town: bool, mobs: &[(u32, u32)]) -> MapSpawns {
        MapSpawns { id, name: name.into(), street: "Hidden Street".into(), is_town, mobs: mobs.to_vec() }
    }

    #[test]
    fn the_most_spawns_win_and_a_larger_share_breaks_ties() {
        let index = SpawnIndex::new(&[
            map(1, "The Road to the Dungeon", false, &[(16, 11), (19, 34)]),
            map(2, "The Blue Mushroom Forest", false, &[(16, 16), (17, 16)]),
            map(3, "The Breathing Rock", false, &[(16, 12), (18, 12)]),
            map(4, "The Entrance of Golem's Temple", false, &[(16, 12), (5, 4)]),
        ]);
        let names: Vec<&str> = index.best(16, 3).iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["The Blue Mushroom Forest", "The Entrance of Golem's Temple", "The Breathing Rock"]);
        assert_eq!(index.best(16, 9).len(), 4);
        let best = &index.best(16, 1)[0];
        assert_eq!((best.count, best.share), (16, 0.5));
        assert!(index.best(99, 2).is_empty());
    }

    #[test]
    fn towns_and_party_quest_stages_are_not_hunting_maps() {
        let index = SpawnIndex::new(&[
            map(1, "1st Accompaniment <Bonus>", false, &[(19, 24)]),
            map(2, "The Forest of Patience <Step 4>", true, &[(19, 18)]),
            map(3, "Ant Tunnel IV", false, &[(19, 20)]),
        ]);
        let names: Vec<&str> = index.best(19, 3).iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["Ant Tunnel IV"]);
    }
}
