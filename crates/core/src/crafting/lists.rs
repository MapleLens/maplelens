//! The crafting card's lists: the most profitable recipes, what the player can craft now with what they hold, and
//! what one or two parts short.

use super::journal::Levels;
use super::{Book, Plan, Recipe};
use crate::inventory::{Empty, Inventory};

/// A recipe and its plan for one craft, bought from scratch.
#[derive(Clone, Debug, PartialEq)]
pub struct Ranked {
    pub plan: Plan,
    /// Profit over cost.
    pub margin: f64,
}

/// The recipes that earn most for one craft from scratch (parts bought or crafted, whichever is cheaper), best first.
/// Only results whose price rests on enough sales count: a wrong price is worse than none.
pub fn most_profitable(book: &Book, levels: &Levels, n: usize) -> Vec<Ranked> {
    let mut ranked: Vec<Ranked> = book
        .recipes()
        .filter(|r| levels.allows(r))
        .filter_map(|r| {
            let plan = book.plan(&r.name, 1, &Empty)?;
            let (profit, cost) = (plan.profit()?, plan.cost()?);
            (plan.sale_solid && profit > 0.0 && cost > 0.0).then(|| Ranked { margin: profit / cost, plan })
        })
        .collect();
    ranked.sort_by(|a, b| {
        let profit = |r: &Ranked| r.plan.profit().unwrap_or(0.0);
        profit(b).total_cmp(&profit(a)).then_with(|| a.plan.item.cmp(&b.plan.item))
    });
    ranked.truncate(n);
    ranked
}

/// How many times a recipe can be crafted from the parts held, its own parts only (what the Journal lets the player
/// craft now; fees aside).
pub fn crafts_held(recipe: &Recipe, held: &dyn Inventory) -> u64 {
    recipe.parts.iter().map(|p| held.count(&p.name) / p.count).min().unwrap_or(0)
}

/// Recipes the player can craft now, with how many times, the most first.
pub fn craftable_now<'a>(book: &'a Book, levels: &Levels, held: &dyn Inventory) -> Vec<(&'a Recipe, u64)> {
    let mut now: Vec<(&Recipe, u64)> = book
        .recipes()
        .filter(|r| levels.allows(r))
        .map(|r| (r, crafts_held(r, held)))
        .filter(|(_, times)| *times > 0)
        .collect();
    now.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.name.cmp(&b.0.name)));
    now
}

/// A recipe the player is a part or two short of.
#[derive(Clone, Debug, PartialEq)]
pub struct Short<'a> {
    pub recipe: &'a Recipe,
    /// (part, how many more are needed) for one craft.
    pub missing: Vec<(String, u64)>,
    /// Buying what is missing, at the cheaper of buying or crafting each; None when one has no price.
    pub to_finish: Option<f64>,
}

/// Recipes the player holds some parts of and is at most `max_missing` kinds of part short of, for one craft;
/// the cheapest to finish first.
pub fn short_of<'a>(book: &'a Book, levels: &Levels, held: &dyn Inventory, max_missing: usize) -> Vec<Short<'a>> {
    let mut short: Vec<Short<'_>> = book
        .recipes()
        .filter(|r| levels.allows(r) && crafts_held(r, held) == 0)
        .filter(|r| r.parts.iter().any(|p| held.count(&p.name) > 0))
        .filter_map(|recipe| {
            let missing: Vec<(String, u64)> = recipe
                .parts
                .iter()
                .filter_map(|p| {
                    p.count.checked_sub(held.count(&p.name)).filter(|m| *m > 0).map(|m| (p.name.clone(), m))
                })
                .collect();
            if missing.is_empty() || missing.len() > max_missing {
                return None;
            }
            let to_finish =
                missing.iter().map(|(name, n)| book.unit_cost(name).map(|(each, _)| each * *n as f64)).sum();
            Some(Short { recipe, missing, to_finish })
        })
        .collect();
    short.sort_by(|a, b| {
        let cost = |s: &Short<'_>| s.to_finish.unwrap_or(f64::INFINITY);
        cost(a).total_cmp(&cost(b)).then_with(|| a.recipe.name.cmp(&b.recipe.name))
    });
    short
}

#[cfg(test)]
mod tests {
    use super::super::sample::sample_recipes;
    use super::*;
    use crate::inventory::Counts;

    #[test]
    fn the_most_profitable_from_scratch() {
        let book = Book::new(&sample_recipes());
        let best = most_profitable(&book, &Levels::default(), 10);
        let names: Vec<&str> = best.iter().map(|r| r.plan.item.as_str()).collect();
        // Claw: 29,100 after the fee, for 6,300 + 2,700 + 1,500 + 500 + 5,000 = 16,000 (ingots crafted at 2,100).
        // The ingot: 2,425 after the 3% for 2,100. Arrows: 582 for 400. Screws and leather lose.
        assert_eq!(names, ["Steel Claw", "Iron Ingot", "Arrows for Bows"]);
        assert!((best[0].plan.profit().unwrap() - (29_100.0 - 16_000.0)).abs() < 1e-6);
        let mut levels = Levels::default();
        levels.set("Weaponcrafting", 9);
        let names: Vec<String> = most_profitable(&book, &levels, 1).into_iter().map(|r| r.plan.item).collect();
        assert_eq!(names, ["Iron Ingot"], "the claw needs Weaponcrafting 10");
    }

    #[test]
    fn what_can_be_crafted_now_and_what_is_short() {
        let book = Book::new(&sample_recipes());
        let mut held = Counts::new();
        held.set("Iron Ore", 12);
        held.set("Iron Ingot", 3);
        held.set("Screw", 15);
        held.set("Processed Leather", 1);
        held.set("Processed Wood", 4);
        let now: Vec<(&str, u64)> =
            craftable_now(&book, &Levels::default(), &held).into_iter().map(|(r, n)| (r.name.as_str(), n)).collect();
        assert_eq!(now, [("Iron Ingot", 2)]);
        let short = short_of(&book, &Levels::default(), &held, 2);
        let names: Vec<(&str, &[(String, u64)])> =
            short.iter().map(|s| (s.recipe.name.as_str(), s.missing.as_slice())).collect();
        assert_eq!(
            names,
            [
                ("Arrows for Bows", &[("Stiff Feather".to_string(), 1)][..]),
                ("Steel Claw", &[("Processed Leather".to_string(), 1), ("Garnet".to_string(), 1)][..]),
            ]
        );
        assert_eq!(short[1].to_finish, Some(1250.0));
        assert_eq!(short_of(&book, &Levels::default(), &held, 1).len(), 1);
    }
}
