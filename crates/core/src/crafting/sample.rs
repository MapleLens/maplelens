//! A small hand-written recipe chain in the price list's shape (never MesoWatch's data): ore to ingot to a claw, screws
//! from hooves, leather bought or crafted, and arrows made 500 at a time.

use crate::market::models::{Craft, CraftPart, Item, NpcShop};

fn part(name: &str, count: i64) -> CraftPart {
    CraftPart { name: name.into(), count, each: None, id: None }
}

fn priced(name: &str, price: f64) -> Item {
    Item { price: Some(price), price_sales: 20, ..Item::named(name) }
}

fn crafted(
    name: &str,
    price: Option<f64>,
    discipline: &str,
    level: i64,
    qty: i64,
    fee: f64,
    parts: Vec<CraftPart>,
) -> Item {
    Item {
        price,
        price_sales: 20,
        craft: Some(Craft {
            discipline: discipline.into(),
            level: Some(level),
            qty,
            cost: None,
            per_item: None,
            parts,
            fee: Some(fee),
            exp: Some(10),
        }),
        ..Item::named(name)
    }
}

/// Iron Ore 400 -> Iron Ingot (5 ore + 100 fee = 2,100 to craft; the market asks 2,500): crafted.
/// Iron Hog's Metal Hoof 70 -> Screw x3 (10 hooves = 700, 233 each; the market asks 180): bought.
/// Leather 50 -> Processed Leather (10 leather + 400 = 900; the market asks 750): bought.
/// Steel Claw: 3 Iron Ingot, 15 Screw, 2 Processed Leather, Garnet (an NPC sells it for 500, the market asks 700),
/// fee 5,000; sells for 30,000.
pub fn sample_recipes() -> Vec<Item> {
    vec![
        priced("Iron Ore", 400.0),
        crafted("Iron Ingot", Some(2500.0), "Smithing", 1, 1, 100.0, vec![part("Iron Ore", 5)]),
        priced("Iron Hog's Metal Hoof", 70.0),
        crafted("Screw", Some(180.0), "Weaponcrafting", 5, 3, 0.0, vec![part("Iron Hog's Metal Hoof", 10)]),
        priced("Leather", 50.0),
        crafted("Processed Leather", Some(750.0), "Leatherworking", 1, 1, 400.0, vec![part("Leather", 10)]),
        Item {
            npc: Some(NpcShop { buy: Some(500.0), sell: Some(10.0), shop: Some("Mr. Thunder".into()), sellers: 1 }),
            ..priced("Garnet", 700.0)
        },
        crafted(
            "Steel Claw",
            Some(30_000.0),
            "Weaponcrafting",
            10,
            1,
            5000.0,
            vec![part("Iron Ingot", 3), part("Screw", 15), part("Processed Leather", 2), part("Garnet", 1)],
        ),
        priced("Processed Wood", 300.0),
        priced("Stiff Feather", 100.0),
        crafted(
            "Arrows for Bows",
            Some(1.2),
            "Woodcrafting",
            1,
            500,
            0.0,
            vec![part("Processed Wood", 1), part("Stiff Feather", 1)],
        ),
        // Never sold: no profit can be told.
        crafted("Bronze Ingot", None, "Smithing", 1, 1, 100.0, vec![part("Bronze Ore", 5)]),
    ]
}
