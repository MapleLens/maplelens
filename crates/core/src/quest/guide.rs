//! What the panel says about a quest: each monster with its best maps, and each item with the monsters that drop
//! it (and where to hunt them), what the market asks, and whether an NPC sells it or a craft makes it.
//!
//! Pure: every lookup is passed in, and a part not looked up yet is `None` (the panel says so) rather than empty.

use std::collections::HashMap;

use super::drops::{Drop, kills_for};
use super::spawns::{SpawnIndex, Spot};
use super::window::Count;
use super::{MobName, Quest};
use crate::config::{FUZZY_MARGIN, QUEST_SPOTS};
use crate::market::catalog::{Catalog, key, similarity};
use crate::market::models::Item;

/// Droppers listed per item.
const MAX_SOURCES: usize = 3;
/// With a route known, the nearest of this many best maps are shown (a map two portals away with nearly as many
/// spawns beats the best one across the island).
const ROUTE_CANDIDATES: usize = 8;
/// A count's name ("Stumpy") names a hunt or an item when it scores this against it (OCR misreads a letter or two).
const COUNT_MATCH_SCORE: f64 = 85.0;

/// How far a map is from where the player is: the maps session's `route::to(map)` answers it once it lands; until
/// then the guide ranks maps by spawns alone.
pub trait Route {
    /// Portals from the player's map to `map` (the quest data's id), None when no way is known.
    fn hops(&self, map: u32) -> Option<u32>;
}

#[derive(Clone, Debug, PartialEq)]
pub struct Guide {
    pub quest: u32,
    pub name: String,
    pub area: String,
    pub level: Option<u32>,
    /// Who it is handed in to.
    pub npc: Option<String>,
    pub exp: Option<u64>,
    pub mesos: Option<u64>,
    pub hunts: Vec<Hunt>,
    pub items: Vec<Gather>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Hunt {
    pub mob: u32,
    pub name: String,
    pub level: Option<u32>,
    pub count: u32,
    /// How many the window's count says are done.
    pub have: Option<u32>,
    /// Best maps first; None until the spawns are loaded.
    pub spots: Option<Vec<Spot>>,
    /// The player is on one of its maps.
    pub here: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Gather {
    pub item: u32,
    pub name: String,
    pub count: u32,
    /// How many the window's count says are held.
    pub have: Option<u32>,
    /// Monsters that drop it, surest first; None until NiaDB's lists are in.
    pub sources: Option<Vec<Source>>,
    pub market: Option<Market>,
    /// What an NPC charges for it, and the shop.
    pub npc_price: Option<(f64, Option<String>)>,
    /// The crafting discipline that makes it.
    pub craft: Option<String>,
    /// Shops selling it now, cheapest first: empty until a source of listings is allowed.
    pub sellers: Vec<Seller>,
}

/// A monster that drops an item.
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    pub mob: u32,
    pub name: String,
    /// The quest asks to hunt it anyway: its maps are listed there.
    pub hunted: bool,
    /// Where to hunt it, when not hunted anyway (None until the spawns are loaded).
    pub spots: Option<Vec<Spot>>,
    /// OSMLib's reference rate a kill (GMS data, via NiaDB), when known.
    pub rate: Option<f64>,
    /// About how many kills the rest take at that rate.
    pub kills: Option<u32>,
    /// The player is on one of its maps.
    pub here: bool,
}

/// The price list's view of an item.
#[derive(Clone, Debug, PartialEq)]
pub struct Market {
    /// Typical price of one; the asking median when it never sold.
    pub price: Option<f64>,
    pub asks: i64,
    pub shops: i64,
}

/// One shop selling the item (MesoWatch's listings, once permitted).
#[derive(Clone, Debug, PartialEq)]
pub struct Seller {
    pub name: String,
    pub map: String,
    pub channel: u32,
    pub price: f64,
}

/// Everything a guide is built from.
pub struct Lookups<'a> {
    pub mobs: &'a HashMap<u32, MobName>,
    /// Item names by game id (the price list names tradable items too).
    pub items: &'a HashMap<u32, String>,
    pub npc: Option<&'a str>,
    /// None until the spawns are loaded.
    pub spawns: Option<&'a SpawnIndex>,
    pub catalog: Option<&'a Catalog>,
    /// An item's droppers, None until looked up.
    pub drops: &'a dyn Fn(u32) -> Option<Vec<Drop>>,
    /// The window's counts for this quest ("Stumpy 0/1").
    pub counts: &'a [Count],
    /// The map the player is on (as the minimap names it).
    pub here: Option<&'a str>,
    pub route: Option<&'a dyn Route>,
}

/// Each requirement's count, by name: the same letters first, then, for those left, the count clearly closest
/// (`COUNT_MATCH_SCORE`, ahead of the next by `FUZZY_MARGIN`) among the counts left. A count names one requirement
/// at most ("Horny Mushroom" must not be read as "Horny Mushroom Cap").
pub fn assign_counts(names: &[Option<String>], counts: &[Count]) -> Vec<Option<u32>> {
    let mut taken = vec![false; counts.len()];
    let mut found: Vec<Option<u32>> = vec![None; names.len()];
    for (i, name) in names.iter().enumerate() {
        let Some(k) = name.as_deref().map(key) else { continue };
        if let Some(at) = (0..counts.len()).find(|&c| !taken[c] && key(&counts[c].what) == k) {
            (taken[at], found[i]) = (true, Some(counts[at].have));
        }
    }
    for (i, name) in names.iter().enumerate() {
        let (None, Some(k)) = (found[i], name.as_deref().map(key)) else { continue };
        let mut scored: Vec<(f64, usize)> = (0..counts.len())
            .filter(|&c| !taken[c])
            .filter_map(|c| Some((similarity(key(&counts[c].what).as_bytes(), k.as_bytes(), COUNT_MATCH_SCORE)?, c)))
            .collect();
        scored.sort_by(|a, b| b.0.total_cmp(&a.0));
        let clear = scored.get(1).is_none_or(|next| scored[0].0 - next.0 >= FUZZY_MARGIN);
        if let Some(&(_, at)) = scored.first().filter(|_| clear) {
            (taken[at], found[i]) = (true, Some(counts[at].have));
        }
    }
    found
}

/// Whether the map the minimap names is this spot.
fn is_here(spot: &Spot, here: Option<&str>) -> bool {
    here.is_some_and(|h| key(h) == key(&spot.name))
}

impl Guide {
    pub fn build(quest: &Quest, with: &Lookups<'_>) -> Self {
        let spots = |mob: u32| with.spawns.map(|index| nearest(index, mob, with));
        let here_in = |spots: &Option<Vec<Spot>>| spots.iter().flatten().any(|s| is_here(s, with.here));
        let mob_name = |mob: u32| with.mobs.get(&mob).map_or_else(|| format!("Monster #{mob}"), |m| m.name.clone());
        let listed = |item: u32| with.catalog.and_then(|c| c.items().find(|i| i.game_id() == Some(u64::from(item))));
        let item_name = |item: u32| with.items.get(&item).cloned().or_else(|| listed(item).map(|i| i.name.clone()));
        let names: Vec<Option<String>> = (quest.mobs.iter().map(|n| with.mobs.get(&n.id).map(|m| m.name.clone())))
            .chain(quest.items.iter().map(|n| item_name(n.id)))
            .collect();
        let haves = assign_counts(&names, with.counts);
        let (mob_haves, item_haves) = haves.split_at(quest.mobs.len());
        let hunts = quest
            .mobs
            .iter()
            .zip(mob_haves)
            .map(|(need, &have)| {
                let name = mob_name(need.id);
                let spots = spots(need.id);
                Hunt {
                    mob: need.id,
                    have,
                    here: here_in(&spots),
                    name,
                    level: with.mobs.get(&need.id).and_then(|m| m.level),
                    count: need.count,
                    spots,
                }
            })
            .collect();
        let items = quest
            .items
            .iter()
            .zip(item_haves)
            .map(|(need, &have)| {
                let listed = listed(need.id);
                let name = item_name(need.id);
                let left = need.count.saturating_sub(have.unwrap_or(0));
                let sources = (with.drops)(need.id).map(|drops| {
                    drops
                        .iter()
                        .take(MAX_SOURCES)
                        .map(|drop| {
                            let hunted = quest.mobs.iter().any(|m| m.id == drop.mob);
                            let spots = spots(drop.mob);
                            Source {
                                mob: drop.mob,
                                name: mob_name(drop.mob),
                                hunted,
                                here: here_in(&spots),
                                spots: if hunted { Some(Vec::new()) } else { spots },
                                rate: drop.rate,
                                kills: drop.rate.and_then(|r| kills_for(left, r)),
                            }
                        })
                        .collect()
                });
                Gather {
                    item: need.id,
                    name: name.unwrap_or_else(|| format!("Item #{}", need.id)),
                    count: need.count,
                    have,
                    sources,
                    market: listed.map(|i| market(i)),
                    npc_price: listed.and_then(|i| i.npc.as_ref()).and_then(|n| Some((n.buy?, n.shop.clone()))),
                    craft: listed.and_then(|i| i.craft.as_ref()).map(|c| c.discipline.clone()),
                    sellers: Vec::new(),
                }
            })
            .collect();
        Self {
            quest: quest.id,
            name: quest.name.clone(),
            area: quest.area.clone(),
            level: quest.level,
            npc: with.npc.map(str::to_string),
            exp: quest.exp,
            mesos: quest.mesos,
            hunts,
            items,
        }
    }

    /// Whether it can be done on the player's map: a monster to hunt, or one dropping an item still wanted, is here.
    pub fn is_here(&self) -> bool {
        self.hunts.iter().any(|h| h.here && !h.is_done())
            || self.items.iter().any(|g| !g.is_done() && g.sources.iter().flatten().any(|s| s.here))
    }

    /// Every count done (as far as the window said).
    pub fn is_done(&self) -> bool {
        self.hunts.iter().all(Hunt::is_done) && self.items.iter().all(Gather::is_done)
    }

    /// Whether every part has been looked up (the panel stops saying "looking up").
    pub fn is_complete(&self) -> bool {
        self.hunts.iter().all(|h| h.spots.is_some())
            && self.items.iter().all(|g| g.sources.as_ref().is_some_and(|s| s.iter().all(|s| s.spots.is_some())))
    }
}

impl Hunt {
    pub fn is_done(&self) -> bool {
        self.have.is_some_and(|h| h >= self.count)
    }
}

impl Gather {
    pub fn is_done(&self) -> bool {
        self.have.is_some_and(|h| h >= self.count)
    }
}

/// The best maps for `mob`: by spawns (the player's own map first when it is among the best), or with a route known,
/// the nearest of the best (spawns over one plus the portals there).
fn nearest(index: &SpawnIndex, mob: u32, with: &Lookups<'_>) -> Vec<Spot> {
    let candidates = index.best(mob, ROUTE_CANDIDATES);
    let Some(route) = with.route else {
        let mut best: Vec<Spot> = candidates.iter().filter(|s| is_here(s, with.here)).cloned().collect();
        best.extend(candidates.iter().filter(|s| !is_here(s, with.here)).cloned());
        best.truncate(QUEST_SPOTS);
        return best;
    };
    let mut scored: Vec<(f32, Spot)> = candidates
        .iter()
        .map(|s| {
            let hops = if is_here(s, with.here) { Some(0) } else { route.hops(s.map) };
            (hops.map_or(0.0, |h| s.count as f32 / (1.0 + h as f32)), s.clone())
        })
        .collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0));
    scored.into_iter().take(QUEST_SPOTS).map(|(_, s)| s).collect()
}

fn market(item: &Item) -> Market {
    Market { price: item.price.or(item.ask_median), asks: item.asks, shops: item.listing_shops }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::market::models::NpcShop;
    use crate::quest::Need;
    use crate::quest::spawns::MapSpawns;

    fn jane() -> Quest {
        Quest {
            id: 10002,
            name: "Jane and the Mushroom".into(),
            area: "Lith Harbor".into(),
            level: Some(20),
            npc: Some(103),
            mobs: vec![Need { id: 16, count: 30 }, Need { id: 19, count: 30 }],
            items: vec![
                Need { id: 4_000_016, count: 15 },
                Need { id: 4_000_019, count: 15 },
                Need { id: 4_031_000, count: 1 },
            ],
            exp: Some(1610),
            mesos: Some(658),
        }
    }

    fn mobs() -> HashMap<u32, MobName> {
        [(16, "Blue Mushroom", 19), (19, "Horny Mushroom", 22), (20, "Zombie Mushroom", 24)]
            .map(|(id, name, level)| (id, MobName { id, name: name.into(), level: Some(level) }))
            .into()
    }

    fn catalog() -> Catalog {
        let cap = Item {
            item_id: "basil:04000016".into(),
            price: Some(40.0),
            asks: 988,
            listing_shops: 199,
            npc: Some(NpcShop { buy: Some(500.0), sell: Some(5.0), shop: Some("Lith Harbor Shop".into()), sellers: 1 }),
            ..Item::named("Blue Mushroom Cap")
        };
        let horn = Item {
            item_id: "basil:04000019".into(),
            price: None,
            ask_median: Some(35.0),
            ..Item::named("Horny Mushroom Cap")
        };
        Catalog::new([cap, horn], None)
    }

    fn spawns() -> SpawnIndex {
        let map = |id: u32, name: &str, mobs: &[(u32, u32)]| MapSpawns {
            id,
            name: name.into(),
            street: "Hidden Street".into(),
            is_town: false,
            mobs: mobs.to_vec(),
        };
        SpawnIndex::new(&[
            map(1, "The Blue Mushroom Forest", &[(16, 16), (17, 16)]),
            map(2, "Ant Tunnel IV", &[(19, 41), (20, 23)]),
            map(3, "Dungeon of Doom", &[(20, 30)]),
        ])
    }

    #[test]
    fn a_guide_lists_maps_drops_and_the_market() {
        let (mobs, catalog, spawns) = (mobs(), catalog(), spawns());
        let items = HashMap::from([(4_000_019, "Horny Mushroom Cap".to_string())]);
        let drops = |item: u32| match item {
            4_000_016 => Some(vec![Drop { mob: 16, rate: None }]),
            4_000_019 => Some(vec![Drop { mob: 20, rate: Some(0.5) }, Drop { mob: 19, rate: Some(0.25) }]),
            _ => None,
        };
        let with = Lookups {
            mobs: &mobs,
            items: &items,
            npc: Some("Jane"),
            spawns: Some(&spawns),
            catalog: Some(&catalog),
            drops: &drops,
            counts: &[],
            here: None,
            route: None,
        };
        let guide = Guide::build(&jane(), &with);
        assert_eq!(guide.npc.as_deref(), Some("Jane"));
        let blue = &guide.hunts[0];
        assert_eq!((blue.name.as_str(), blue.level, blue.count), ("Blue Mushroom", Some(19), 30));
        assert_eq!(blue.spots.as_ref().unwrap()[0].name, "The Blue Mushroom Forest");

        let cap = &guide.items[0];
        assert_eq!(cap.name, "Blue Mushroom Cap", "named by the price list when not by maplestory.io");
        let source = &cap.sources.as_ref().unwrap()[0];
        assert!(source.hunted && source.spots.as_ref().unwrap().is_empty(), "its maps are the hunt's");
        assert_eq!(cap.market, Some(Market { price: Some(40.0), asks: 988, shops: 199 }));
        assert_eq!(cap.npc_price, Some((500.0, Some("Lith Harbor Shop".into()))));

        let horn = &guide.items[1];
        assert_eq!(horn.market.as_ref().unwrap().price, Some(35.0), "the asking median for an item never sold");
        let zombie = &horn.sources.as_ref().unwrap()[0];
        assert_eq!((zombie.name.as_str(), zombie.hunted), ("Zombie Mushroom", false));
        let zombie_maps: Vec<&str> = zombie.spots.as_ref().unwrap().iter().map(|s| s.name.as_str()).collect();
        assert_eq!(zombie_maps, ["Dungeon of Doom", "Ant Tunnel IV"]);
        assert_eq!((zombie.rate, zombie.kills), (Some(0.5), Some(30)), "15 caps at 1 in 2");

        let unknown = &guide.items[2];
        assert_eq!((unknown.name.as_str(), unknown.market.is_none()), ("Item #4031000", true));
        assert!(unknown.sources.is_none() && !guide.is_complete(), "still being looked up");
    }

    #[test]
    fn without_spawns_or_drops_the_guide_waits() {
        let (mobs, items) = (mobs(), HashMap::new());
        let with = Lookups {
            mobs: &mobs,
            items: &items,
            npc: None,
            spawns: None,
            catalog: None,
            drops: &|_| Some(Vec::new()),
            counts: &[],
            here: None,
            route: None,
        };
        let guide = Guide::build(&jane(), &with);
        assert!(guide.hunts.iter().all(|h| h.spots.is_none()));
        assert!(!guide.is_complete());
        assert!(guide.items.iter().all(|g| g.sources == Some(Vec::new()) && g.market.is_none()));
    }

    struct Portals;

    impl Route for Portals {
        fn hops(&self, map: u32) -> Option<u32> {
            match map {
                2 => Some(6),
                3 => Some(0),
                _ => None,
            }
        }
    }

    #[test]
    fn counts_the_players_map_and_a_route_shape_the_guide() {
        let (mobs, catalog, spawns) = (mobs(), catalog(), spawns());
        let items = HashMap::from([(4_000_019, "Horny Mushroom Cap".to_string())]);
        let drops = |item: u32| (item == 4_000_019).then(|| vec![Drop { mob: 20, rate: Some(0.5) }]);
        let counts = [
            Count { what: "Horny Mushroorn".into(), have: 30, need: 30 },
            Count { what: "Blue Mushroom".into(), have: 12, need: 30 },
            Count { what: "Horny Mushroom Cap".into(), have: 9, need: 15 },
        ];
        let mut with = Lookups {
            mobs: &mobs,
            items: &items,
            npc: None,
            spawns: Some(&spawns),
            catalog: Some(&catalog),
            drops: &drops,
            counts: &counts,
            here: Some("Ant Tunnel IV"),
            route: None,
        };
        let guide = Guide::build(&jane(), &with);
        let (blue, horny) = (&guide.hunts[0], &guide.hunts[1]);
        assert_eq!((blue.have, horny.have), (Some(12), Some(30)), "an OCR slip still names its count");
        assert!(horny.is_done() && !blue.is_done() && horny.here);
        let horn = &guide.items[1];
        assert_eq!(horn.have, Some(9));
        let zombie = &horn.sources.as_ref().unwrap()[0];
        assert_eq!(zombie.kills, Some(12), "6 caps left at 1 in 2");
        let maps: Vec<&str> = zombie.spots.as_ref().unwrap().iter().map(|s| s.name.as_str()).collect();
        assert_eq!(maps, ["Ant Tunnel IV", "Dungeon of Doom"], "the player's map first");
        assert!(guide.is_here(), "zombies drop a cap still wanted here");

        with.route = Some(&Portals);
        with.here = None;
        let guide = Guide::build(&jane(), &with);
        let zombie = &guide.items[1].sources.as_ref().unwrap()[0];
        let maps: Vec<&str> = zombie.spots.as_ref().unwrap().iter().map(|s| s.name.as_str()).collect();
        assert_eq!(maps, ["Dungeon of Doom", "Ant Tunnel IV"], "30 spawns next door beat 23 six portals away");
        assert!(!guide.is_here());
    }
}
