//! A hand-written guide for tests and sample pictures: Jane and the Mushroom as maplestory.io, meowdb.com and the price
//! list described it in October 2026, 12 Blue Mushrooms in. The seller is a placeholder, never a real player.

use super::guide::{Gather, Guide, Hunt, Market, Seller, Source};
use super::spawns::Spot;

fn spot(map: u32, name: &str, street: &str, count: u32, share: f32) -> Spot {
    Spot { map, name: name.into(), street: street.into(), count, share }
}

pub fn sample_guide() -> Guide {
    Guide {
        quest: 10002,
        name: "Jane and the Mushroom".into(),
        area: "Lith Harbor".into(),
        level: Some(20),
        npc: Some("Jane".into()),
        exp: Some(1610),
        mesos: Some(658),
        hunts: vec![
            Hunt {
                mob: 16,
                name: "Blue Mushroom".into(),
                level: Some(19),
                count: 30,
                have: Some(12),
                here: false,
                spots: Some(vec![
                    spot(10_000_302, "The Blue Mushroom Forest", "Hidden Street", 16, 0.5),
                    spot(10_000_105, "The Entrance of Golem's Temple", "Victoria Road", 12, 0.5),
                ]),
            },
            Hunt {
                mob: 19,
                name: "Horny Mushroom".into(),
                level: Some(22),
                count: 30,
                have: None,
                here: false,
                spots: Some(vec![
                    spot(10_000_404, "Ant Tunnel IV", "Dungeon", 41, 0.64),
                    spot(10_000_403, "Ant Tunnel III", "Dungeon", 38, 0.38),
                ]),
            },
        ],
        items: vec![
            Gather {
                item: 4_000_016,
                name: "Blue Mushroom Cap".into(),
                count: 15,
                have: None,
                sources: Some(vec![Source {
                    mob: 16,
                    name: "Blue Mushroom".into(),
                    hunted: true,
                    spots: Some(Vec::new()),
                    rate: Some(0.6),
                    kills: Some(25),
                    here: false,
                }]),
                market: Some(Market { price: Some(40.0), asks: 988, shops: 199 }),
                npc_price: None,
                craft: None,
                sellers: Vec::new(),
            },
            Gather {
                item: 4_000_019,
                name: "Horny Mushroom Cap".into(),
                count: 15,
                have: None,
                sources: Some(vec![Source {
                    mob: 19,
                    name: "Horny Mushroom".into(),
                    hunted: true,
                    spots: Some(Vec::new()),
                    rate: Some(0.6),
                    kills: Some(25),
                    here: false,
                }]),
                market: Some(Market { price: Some(20.0), asks: 3121, shops: 743 }),
                npc_price: None,
                craft: None,
                sellers: vec![Seller { name: "ShopOwner".into(), map: "FM 7".into(), channel: 3, price: 18.0 }],
            },
        ],
    }
}

/// The same guide before anything but the quest itself is known.
pub fn sample_loading() -> Guide {
    let mut guide = sample_guide();
    guide.hunts.iter_mut().for_each(|h| (h.spots, h.have) = (None, None));
    guide.items.iter_mut().for_each(|g| g.sources = None);
    guide
}
