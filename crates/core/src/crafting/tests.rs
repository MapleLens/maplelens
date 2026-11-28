use super::sample::sample_recipes;
use super::*;
use crate::inventory::{Counts, Empty};

fn book() -> Book {
    Book::new(&sample_recipes())
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

#[test]
fn an_item_is_crafted_only_when_that_is_cheaper() {
    let book = book();
    assert_eq!(book.unit_cost("Iron Ingot"), Some((2100.0, How::Craft)));
    assert_eq!(book.unit_cost("Screw"), Some((180.0, How::Buy(Source::Market))), "crafting one is 233");
    assert!(close(book.craft_cost("Screw").unwrap(), 700.0 / 3.0));
    assert_eq!(book.unit_cost("Processed Leather"), Some((750.0, How::Buy(Source::Market))));
    assert_eq!(book.unit_cost("Garnet"), Some((500.0, How::Buy(Source::Npc))), "the NPC is cheaper");
    assert_eq!(book.unit_cost("Bronze Ore"), None);
    assert_eq!(book.unit_cost("Bronze Ingot"), None, "a part without a price leaves the craft unpriced");
    assert_eq!(book.len(), 6);
}

#[test]
fn a_plan_follows_the_chain_down_to_what_is_bought() {
    let plan = book().plan("Steel Claw", 2, &Empty).unwrap();
    let steps: Vec<(&str, u64, u64)> = plan.steps.iter().map(|s| (s.item.as_str(), s.crafts, s.made)).collect();
    assert_eq!(steps, [("Iron Ingot", 6, 6), ("Steel Claw", 2, 2)], "deepest first");
    let buys: Vec<(&str, u64)> = plan.buys.iter().map(|b| (b.item.as_str(), b.count)).collect();
    assert_eq!(buys, [("Iron Ore", 30), ("Screw", 30), ("Processed Leather", 4), ("Garnet", 2)]);
    let screw = &plan.buys[1];
    assert_eq!(screw.source, Some(Source::Market));
    assert!(close(screw.craft_each.unwrap(), 700.0 / 3.0), "says what crafting it would cost");
    assert!(close(plan.fees(), 6.0 * 100.0 + 2.0 * 5000.0));
    let buying = 30.0 * 400.0 + 30.0 * 180.0 + 4.0 * 750.0 + 2.0 * 500.0;
    assert!(close(plan.buying().unwrap(), buying));
    assert!(close(plan.cost().unwrap(), buying + 10_600.0));
    assert!(close(plan.sale().unwrap(), 2.0 * 30_000.0 * 0.97), "after the shop's 3%");
    assert!(close(plan.profit().unwrap(), 58_200.0 - (buying + 10_600.0)));
}

#[test]
fn what_the_player_holds_is_used_first_at_every_step() {
    let mut held = Counts::new();
    held.set("Iron Ingot", 4);
    held.set("Iron Ore", 7);
    held.set("Screw", 100);
    let plan = book().plan("Steel Claw", 2, &held).unwrap();
    let ingots = &plan.steps[0];
    assert_eq!((ingots.item.as_str(), ingots.held, ingots.crafts), ("Iron Ingot", 4, 2));
    let ore = &plan.buys[0];
    assert_eq!((ore.item.as_str(), ore.held, ore.count), ("Iron Ore", 7, 3));
    assert_eq!((plan.buys[1].held, plan.buys[1].count), (30, 0));
    assert!(!plan.has_everything());
}

#[test]
fn a_craft_making_many_rounds_up_and_a_shared_part_is_counted_once() {
    let plan = book().plan("Arrows for Bows", 3, &Empty).unwrap();
    assert_eq!((plan.crafts, plan.made), (3, 1500));
    assert!(close(plan.sale().unwrap(), 1500.0 * 1.2 * 0.97));
    // Two claws need 30 screws; bought, so no step rounds them to threes.
    let plan = book().plan("Steel Claw", 1, &Empty).unwrap();
    assert_eq!(plan.buys.iter().find(|b| b.item == "Screw").unwrap().count, 15);
}

#[test]
fn a_loop_in_the_data_ends() {
    let mut items = sample_recipes();
    let loops = |name: &str, part: &str| Item {
        price: None,
        craft: Some(crate::market::models::Craft {
            discipline: "Smithing".into(),
            level: None,
            qty: 1,
            cost: None,
            per_item: None,
            parts: vec![crate::market::models::CraftPart { name: part.into(), count: 1, each: None, id: None }],
            fee: None,
            exp: None,
        }),
        ..Item::named(name)
    };
    items.push(loops("Ouroboros A", "Ouroboros B"));
    items.push(loops("Ouroboros B", "Ouroboros A"));
    let book = Book::new(&items);
    assert_eq!(book.unit_cost("Ouroboros A"), None);
    let plan = book.plan("Ouroboros A", 1, &Empty).unwrap();
    assert!(plan.cost().is_none() && plan.steps.len() <= 2);
}

#[test]
fn an_unpriced_result_has_no_profit() {
    let plan = book().plan("Bronze Ingot", 1, &Empty).unwrap();
    assert_eq!((plan.sale(), plan.profit()), (None, None));
    assert!(book().plan("Iron Ore", 1, &Empty).is_none(), "no recipe");
}

#[test]
fn fresh_equipment_sells_at_the_lower_quartile() {
    let mut items = sample_recipes();
    let claw = items.iter_mut().find(|i| i.name == "Steel Claw").unwrap();
    claw.item_id = "basil:01472000".into();
    claw.p25 = Some(20_000.0);
    let book = Book::new(&items);
    assert_eq!(book.sale_price("Steel Claw"), Some((20_000.0, true)));
    assert_eq!(book.sale_price("Iron Ingot"), Some((2500.0, true)), "not equipment: the typical price");
}
