//! What the crafting card shows beside the Crafting Journal (pure): the player's levels when read, the plan for the
//! recipe the window shows, what can be crafted now and what a part or two short, and the most profitable recipes.

use super::journal::{Levels, levels_from_lines};
use super::lists::{craftable_now, most_profitable, short_of};
use super::{Book, Plan, Recipe};
use crate::config::{FUZZY_MARGIN, MIN_MATCH_SCORE};
use crate::inventory::Inventory;
use crate::market::catalog::{key, similarity};

/// Lines per list: the card sits beside a window and must fit the client.
const LIST_LINES: usize = 5;
/// "A part or two short".
const MAX_MISSING: usize = 2;

#[derive(Clone, Debug, PartialEq)]
pub struct NowLine {
    pub name: String,
    pub crafts: u64,
    /// Selling one craft's results after the shop's cut, less the fee (the parts are held).
    pub sale: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ShortLine {
    pub name: String,
    pub missing: Vec<(String, u64)>,
    pub to_finish: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BestLine {
    pub name: String,
    pub discipline: String,
    pub profit: f64,
    pub cost: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CraftView {
    pub levels: Levels,
    /// The recipe the window shows, for `crafts` crafts, what the player holds used first.
    pub plan: Option<Plan>,
    pub now: Vec<NowLine>,
    pub short: Vec<ShortLine>,
    pub best: Vec<BestLine>,
    /// The counts are the ones the player typed (no inventory reader yet): the card says where to type them.
    pub typed: bool,
    /// Nothing held is known: the "now" and "short" lists cannot be made.
    pub nothing_held: bool,
}

impl Book {
    /// The recipe a read line names: the same letters, else the clearly closest name (as item titles are matched).
    pub fn find(&self, read: &str) -> Option<&Recipe> {
        let k = key(read);
        if k.len() < 4 {
            return None;
        }
        if let Some(recipe) = self.recipes.get(&k) {
            return Some(recipe);
        }
        let mut scored: Vec<(f64, &Recipe)> = self
            .recipes
            .iter()
            .filter_map(|(rk, r)| Some((similarity(k.as_bytes(), rk.as_bytes(), MIN_MATCH_SCORE)?, r)))
            .collect();
        scored.sort_by(|a, b| b.0.total_cmp(&a.0));
        let clear = scored.get(1).is_none_or(|next| scored[0].0 - next.0 >= FUZZY_MARGIN);
        scored.first().filter(|_| clear).map(|(_, r)| *r)
    }
}

/// The recipe the Journal shows: of the recipe names read, the one written twice (in the list and over its details),
/// else the only one. **A guess at the layout**, to check on the first capture.
pub fn shown_recipe<'a>(book: &'a Book, lines: &[&str]) -> Option<&'a Recipe> {
    let found: Vec<&Recipe> = lines.iter().filter_map(|l| book.find(l)).collect();
    let twice = found.iter().find(|r| found.iter().filter(|o| o.name == r.name).count() >= 2);
    twice.copied().or_else(|| (found.len() == 1).then(|| found[0]))
}

/// Everything the card says. `lines` are the Journal's OCR'd lines; `typed` that `held` is the player's own counts.
pub fn craft_view(
    book: &Book,
    lines: &[&str],
    held: &dyn Inventory,
    crafts: u64,
    typed: bool,
    nothing_held: bool,
) -> CraftView {
    let levels = levels_from_lines(lines);
    let plan = shown_recipe(book, lines).and_then(|r| book.plan(&r.name, crafts, held));
    let now = craftable_now(book, &levels, held)
        .into_iter()
        .take(LIST_LINES)
        .map(|(recipe, crafts)| NowLine {
            name: recipe.name.clone(),
            crafts,
            sale: book
                .sale_price(&recipe.name)
                .map(|(each, _)| each * recipe.qty as f64 * (1.0 - super::SHOP_FEE) - recipe.fee),
        })
        .collect();
    let short = short_of(book, &levels, held, MAX_MISSING)
        .into_iter()
        .take(LIST_LINES)
        .map(|s| ShortLine { name: s.recipe.name.clone(), missing: s.missing, to_finish: s.to_finish })
        .collect();
    let best = most_profitable(book, &levels, LIST_LINES)
        .into_iter()
        .filter_map(|r| {
            let discipline = book.recipe(&r.plan.item)?.discipline.clone();
            Some(BestLine { name: r.plan.item.clone(), discipline, profit: r.plan.profit()?, cost: r.plan.cost()? })
        })
        .collect();
    CraftView { levels, plan, now, short, best, typed, nothing_held }
}

#[cfg(test)]
mod tests {
    use super::super::sample::sample_recipes;
    use super::*;
    use crate::inventory::{Counts, Empty};

    #[test]
    fn the_journal_names_its_recipe_and_the_card_fills_in() {
        let book = Book::new(&sample_recipes());
        assert_eq!(book.find("Steel C1aw").map(|r| r.name.as_str()), Some("Steel Claw"), "an OCR slip");
        assert!(book.find("Steel").is_none());
        let lines = ["Crafting Journal", "Weaponcrafting Lv. 12", "Screw", "Steel Claw", "Steel Claw", "Fee 5,000"];
        assert_eq!(shown_recipe(&book, &lines).map(|r| r.name.as_str()), Some("Steel Claw"));
        assert!(shown_recipe(&book, &["Screw", "Steel Claw"]).is_none(), "two listed: which is open cannot be told");
        let mut held = Counts::new();
        held.set("Iron Ore", 10);
        let view = craft_view(&book, &lines, &held, 1, true, false);
        assert_eq!(view.levels.get("Weaponcrafting"), Some(12));
        assert_eq!(view.plan.as_ref().map(|p| p.item.as_str()), Some("Steel Claw"));
        assert_eq!(view.now, [NowLine { name: "Iron Ingot".into(), crafts: 2, sale: Some(2500.0 * 0.97 - 100.0) }]);
        assert_eq!(view.best.first().map(|b| b.name.as_str()), Some("Steel Claw"));
        assert!(view.short.is_empty(), "ore is all an ingot needs");
        let blank = craft_view(&book, &[], &Empty, 1, true, true);
        assert!(blank.plan.is_none() && blank.now.is_empty() && !blank.best.is_empty());
    }
}
