//! What the panel says about a quest: each monster with its best maps, and each item with the monsters that drop
//! it (and where to hunt them), what the market asks, and whether an NPC sells it or a craft makes it.
//!
//! Pure: every lookup is passed in, and a part not looked up yet is `None` (the panel says so) rather than empty.

use std::collections::HashMap;

use super::drops::Drop;
use super::spawns::{SpawnIndex, Spot};
use super::{MobName, Quest};
use crate::config::QUEST_SPOTS;
use crate::market::catalog::Catalog;
use crate::market::models::Item;

/// Droppers listed per item.
const MAX_SOURCES: usize = 3;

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
    /// Best maps first; None until the spawns are loaded.
    pub spots: Option<Vec<Spot>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Gather {
    pub item: u32,
    pub name: String,
    pub count: u32,
    /// Monsters that drop it, best voted first; None until meowdb.com has been asked.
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
}

impl Guide {
    pub fn build(quest: &Quest, with: &Lookups<'_>) -> Self {
        let spots = |mob: u32| with.spawns.map(|index| index.best(mob, QUEST_SPOTS).to_vec());
        let mob_name = |mob: u32| with.mobs.get(&mob).map_or_else(|| format!("Monster #{mob}"), |m| m.name.clone());
        let hunts = quest
            .mobs
            .iter()
            .map(|need| Hunt {
                mob: need.id,
                name: mob_name(need.id),
                level: with.mobs.get(&need.id).and_then(|m| m.level),
                count: need.count,
                spots: spots(need.id),
            })
            .collect();
        let items = quest
            .items
            .iter()
            .map(|need| {
                let listed = with.catalog.and_then(|c| c.items().find(|i| i.game_id() == Some(u64::from(need.id))));
                let sources = (with.drops)(need.id).map(|drops| {
                    drops
                        .iter()
                        .take(MAX_SOURCES)
                        .map(|drop| {
                            let hunted = quest.mobs.iter().any(|m| m.id == drop.mob);
                            Source {
                                mob: drop.mob,
                                name: mob_name(drop.mob),
                                hunted,
                                spots: if hunted { Some(Vec::new()) } else { spots(drop.mob) },
                            }
                        })
                        .collect()
                });
                let name = with.items.get(&need.id).cloned().or_else(|| listed.map(|i| i.name.clone()));
                Gather {
                    item: need.id,
                    name: name.unwrap_or_else(|| format!("Item #{}", need.id)),
                    count: need.count,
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

    /// Whether every part has been looked up (the panel stops saying "looking up").
    pub fn is_complete(&self) -> bool {
        self.hunts.iter().all(|h| h.spots.is_some())
            && self.items.iter().all(|g| g.sources.as_ref().is_some_and(|s| s.iter().all(|s| s.spots.is_some())))
    }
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
            4_000_016 => Some(vec![Drop { mob: 16, score: 42.0 }]),
            4_000_019 => Some(vec![Drop { mob: 20, score: 5.0 }, Drop { mob: 19, score: 3.0 }]),
            _ => None,
        };
        let with = Lookups {
            mobs: &mobs,
            items: &items,
            npc: Some("Jane"),
            spawns: Some(&spawns),
            catalog: Some(&catalog),
            drops: &drops,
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
        };
        let guide = Guide::build(&jane(), &with);
        assert!(guide.hunts.iter().all(|h| h.spots.is_none()));
        assert!(!guide.is_complete());
        assert!(guide.items.iter().all(|g| g.sources == Some(Vec::new()) && g.market.is_none()));
    }
}
