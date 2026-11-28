//! The crafting planner: MapleStory Classic World's recipes (the Crafting Journal's disciplines) as the price list
//! carries them (`Item.craft`: the parts, the result's count, the step's NPC fee, the level), priced at the market.
//!
//! Every item has a unit cost: what buying one costs (the market's typical price, or an NPC's when lower), or, when it
//! has a recipe and that comes out cheaper, what crafting one costs (its parts at their own unit cost, plus the fee,
//! over the result's count). A plan for N crafts follows that choice down the chain: what to craft, how many times,
//! and what to buy, after what the player holds (`Inventory`).

pub mod journal;
pub mod lists;
pub mod sample;
pub mod view;

use std::collections::{HashMap, HashSet};

use crate::inventory::Inventory;
use crate::market::catalog::{Catalog, key};
use crate::market::models::Item;

/// The Store Permit's cut of every sale: what selling the result brings is its price less this.
pub const SHOP_FEE: f64 = 0.03;
/// Deeper than any real chain (the longest is four steps: ore, ingot, part, weapon): a loop in bad data stops here.
const MAX_DEPTH: usize = 12;

#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub name: String,
    pub count: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Recipe {
    pub name: String,
    pub id: Option<u64>,
    pub discipline: String,
    /// The discipline's level it needs.
    pub level: Option<u32>,
    /// Items one craft makes (500 arrows).
    pub qty: u64,
    /// The NPC's fee for one craft.
    pub fee: f64,
    /// Crafting EXP one craft gives.
    pub exp: Option<u64>,
    pub parts: Vec<Part>,
}

/// Where a bought item comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Market,
    Npc,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum How {
    Buy(Source),
    Craft,
}

/// What the market says of one item.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Price {
    /// Typical price of one (the asking median when it never sold).
    market: Option<f64>,
    /// What an NPC charges.
    npc: Option<f64>,
    /// What one made fresh sells for: the typical price, but for equipment the lower quartile (a craft's stats are
    /// rolled, and the typical sale is not a fresh craft's: the October list's top crafted weapons sold at 1-3.6m
    /// typical, half that at the quartile).
    sale: Option<f64>,
    /// Too few sales for the price to be trusted.
    low_data: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Book {
    recipes: HashMap<String, Recipe>,
    prices: HashMap<String, Price>,
    /// Each known item's unit cost and how it is best come by.
    costs: HashMap<String, (f64, How)>,
}

impl Book {
    pub fn from_catalog(catalog: &Catalog) -> Self {
        Self::new(catalog.items().map(|item| item.as_ref()))
    }

    pub fn new<'a>(items: impl IntoIterator<Item = &'a Item>) -> Self {
        let mut book = Self::default();
        for item in items {
            let positive = |p: Option<f64>| p.filter(|p| *p > 0.0);
            let price = Price {
                market: positive(item.price).or(positive(item.ask_median)),
                npc: item.npc.as_ref().and_then(|n| positive(n.buy)),
                low_data: item.low_data || item.price.is_none(),
                sale: if item.is_equip() { positive(item.p25).or(positive(item.price)) } else { positive(item.price) },
            };
            book.prices.insert(key(&item.name), price);
            let Some(craft) = &item.craft else { continue };
            let parts: Vec<Part> = craft
                .parts
                .iter()
                .map(|p| Part { name: p.name.clone(), count: p.count.max(1) as u64 })
                .filter(|p| !key(&p.name).is_empty())
                .collect();
            if parts.is_empty() {
                continue;
            }
            book.recipes.insert(
                key(&item.name),
                Recipe {
                    name: item.name.clone(),
                    id: item.game_id(),
                    discipline: craft.discipline.clone(),
                    level: craft.level.filter(|l| *l > 0).map(|l| l as u32),
                    qty: craft.qty.max(1) as u64,
                    fee: craft.fee.unwrap_or(0.0).max(0.0),
                    exp: craft.exp.filter(|e| *e > 0).map(|e| e as u64),
                    parts,
                },
            );
        }
        let names: Vec<String> = book.prices.keys().chain(book.recipes.keys()).cloned().collect();
        for name in names {
            book.cost_of(&name, &mut HashSet::new());
        }
        book
    }

    pub fn len(&self) -> usize {
        self.recipes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.recipes.is_empty()
    }

    pub fn recipe(&self, name: &str) -> Option<&Recipe> {
        self.recipes.get(&key(name))
    }

    /// Every recipe, by name.
    pub fn recipes(&self) -> impl Iterator<Item = &Recipe> {
        let mut all: Vec<&Recipe> = self.recipes.values().collect();
        all.sort_by(|a, b| a.name.cmp(&b.name));
        all.into_iter()
    }

    /// What buying one costs, and where: the market's price, or an NPC's when lower.
    pub fn buy_price(&self, name: &str) -> Option<(f64, Source)> {
        let price = self.prices.get(&key(name))?;
        match (price.market, price.npc) {
            (Some(m), Some(n)) if n < m => Some((n, Source::Npc)),
            (Some(m), _) => Some((m, Source::Market)),
            (None, Some(n)) => Some((n, Source::Npc)),
            (None, None) => None,
        }
    }

    /// What one made fresh sells for at the market, and whether that price rests on enough sales.
    pub fn sale_price(&self, name: &str) -> Option<(f64, bool)> {
        let price = self.prices.get(&key(name))?;
        Some((price.sale?, !price.low_data))
    }

    /// The cheaper of buying one and crafting one, and which it is.
    pub fn unit_cost(&self, name: &str) -> Option<(f64, How)> {
        self.costs.get(&key(name)).copied()
    }

    /// What crafting one costs, each part at its own unit cost; None when a part has no price.
    pub fn craft_cost(&self, name: &str) -> Option<f64> {
        let recipe = self.recipe(name)?;
        let parts: Option<f64> =
            recipe.parts.iter().map(|p| self.unit_cost(&p.name).map(|(each, _)| each * p.count as f64)).sum();
        Some((parts? + recipe.fee) / recipe.qty as f64)
    }

    fn cost_of(&mut self, k: &str, visiting: &mut HashSet<String>) -> Option<(f64, How)> {
        if let Some(known) = self.costs.get(k) {
            return Some(*known);
        }
        let bought = self.buy_price(k).map(|(each, source)| (each, How::Buy(source)));
        let crafted = match self.recipes.get(k).cloned() {
            Some(recipe) if visiting.len() < MAX_DEPTH && visiting.insert(k.to_string()) => {
                let mut total = Some(recipe.fee);
                for part in &recipe.parts {
                    let each = self.cost_of(&key(&part.name), visiting).map(|(each, _)| each);
                    total = total.zip(each).map(|(t, e)| t + e * part.count as f64);
                }
                visiting.remove(k);
                total.map(|t| (t / recipe.qty as f64, How::Craft))
            }
            _ => None,
        };
        let best = match (bought, crafted) {
            (Some(b), Some(c)) => Some(if c.0 < b.0 { c } else { b }),
            (b, c) => b.or(c),
        }?;
        self.costs.insert(k.to_string(), best);
        Some(best)
    }

    /// The whole chain for `crafts` crafts of `name`, the player's `held` items used first. None without a recipe.
    pub fn plan(&self, name: &str, crafts: u64, held: &dyn Inventory) -> Option<Plan> {
        let target = self.recipe(name)?;
        let crafts = crafts.max(1);
        // Crafted items, children before the items made of them.
        let (mut order, mut seen) = (Vec::new(), Vec::new());
        self.walk(&key(name), true, &mut Vec::new(), &mut order, &mut seen);
        let target_key = key(name);
        let crafted: HashSet<&String> = order.iter().collect();
        let mut demand: HashMap<String, u64> = HashMap::new();
        let mut steps = Vec::new();
        let mut used: HashMap<String, u64> = HashMap::new();
        for k in order.iter().rev() {
            let recipe = &self.recipes[k];
            let times = if *k == target_key {
                crafts
            } else {
                let wanted = demand.get(k).copied().unwrap_or(0);
                let have = held.count(&recipe.name).min(wanted);
                used.insert(k.clone(), have);
                (wanted - have).div_ceil(recipe.qty)
            };
            if times == 0 {
                continue;
            }
            for part in &recipe.parts {
                *demand.entry(key(&part.name)).or_default() += part.count * times;
            }
            steps.push(Step {
                item: recipe.name.clone(),
                discipline: recipe.discipline.clone(),
                level: recipe.level,
                crafts: times,
                made: times * recipe.qty,
                fee: recipe.fee * times as f64,
                held: used.get(k).copied().unwrap_or(0),
                each: self.craft_cost(&recipe.name),
                buy_each: self.buy_price(&recipe.name).map(|(each, _)| each),
            });
        }
        steps.reverse();
        let buys = seen
            .iter()
            .filter(|k| !crafted.contains(k) && demand.contains_key(*k))
            .filter_map(|k| {
                let name = self.recipes.get(k).map(|r| r.name.clone()).or_else(|| self.part_name(k))?;
                let wanted = demand.get(k).copied().unwrap_or(0);
                let have = held.count(&name).min(wanted);
                let bought = self.buy_price(&name);
                Some(Buy {
                    count: wanted - have,
                    held: have,
                    each: bought.map(|(each, _)| each),
                    source: bought.map(|(_, source)| source),
                    craft_each: self.craft_cost(&name),
                    item: name,
                })
            })
            .collect();
        let (sale, solid) = self.sale_price(&target.name).map_or((None, false), |(p, s)| (Some(p), s));
        Some(Plan {
            item: target.name.clone(),
            crafts,
            made: crafts * target.qty,
            steps,
            buys,
            sale_each: sale,
            sale_solid: solid,
        })
    }

    /// Post-order of the items crafted on the way to `k` (the target always is; any other when crafting it is the
    /// cheaper way), and every part in the order met, depth first (the shopping list's order). A part that loops back
    /// is bought.
    fn walk(&self, k: &str, target: bool, path: &mut Vec<String>, order: &mut Vec<String>, seen: &mut Vec<String>) {
        let Some(recipe) = self.recipes.get(k) else { return };
        let crafted = target || matches!(self.costs.get(k), Some((_, How::Craft)));
        // Met before: its first place already comes before everything made of it.
        if !crafted || order.iter().any(|o| o == k) || path.iter().any(|p| p == k) || path.len() >= MAX_DEPTH {
            return;
        }
        path.push(k.to_string());
        for part in &recipe.parts {
            let pk = key(&part.name);
            if !seen.contains(&pk) {
                seen.push(pk.clone());
            }
            self.walk(&pk, false, path, order, seen);
        }
        path.pop();
        order.push(k.to_string());
    }

    /// The spelling of an item known only as a part (no price, no recipe): as the first recipe writes it.
    fn part_name(&self, k: &str) -> Option<String> {
        self.recipes.values().flat_map(|r| &r.parts).find(|p| key(&p.name) == k).map(|p| p.name.clone())
    }
}

/// One crafting step of a plan.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub item: String,
    pub discipline: String,
    pub level: Option<u32>,
    /// Times it is crafted.
    pub crafts: u64,
    /// Items those crafts make (some may be left over: a craft makes `qty` at once).
    pub made: u64,
    /// The NPC's fees for all those crafts.
    pub fee: f64,
    /// Of this item the player already had, used instead of crafting.
    pub held: u64,
    /// Crafting one, and buying one: the step is here because crafting is cheaper (or it cannot be bought).
    pub each: Option<f64>,
    pub buy_each: Option<f64>,
}

/// One item to buy for a plan.
#[derive(Clone, Debug, PartialEq)]
pub struct Buy {
    pub item: String,
    /// To buy, after what the player holds.
    pub count: u64,
    pub held: u64,
    pub each: Option<f64>,
    pub source: Option<Source>,
    /// When it has a recipe: what crafting one would cost (more than buying it, or it would be a step).
    pub craft_each: Option<f64>,
}

impl Buy {
    pub fn total(&self) -> Option<f64> {
        if self.count == 0 { Some(0.0) } else { self.each.map(|e| e * self.count as f64) }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub item: String,
    pub crafts: u64,
    pub made: u64,
    /// Deepest first: the order to craft in. The last is the item itself.
    pub steps: Vec<Step>,
    pub buys: Vec<Buy>,
    /// The result's typical market price.
    pub sale_each: Option<f64>,
    /// That price rests on enough sales.
    pub sale_solid: bool,
}

impl Plan {
    pub fn fees(&self) -> f64 {
        self.steps.iter().map(|s| s.fee).sum()
    }

    /// Mesos to spend on parts; None when one has no price.
    pub fn buying(&self) -> Option<f64> {
        self.buys.iter().map(Buy::total).sum()
    }

    /// Everything spent: parts bought and fees.
    pub fn cost(&self) -> Option<f64> {
        Some(self.buying()? + self.fees())
    }

    /// What selling everything made brings, after the shop's cut.
    pub fn sale(&self) -> Option<f64> {
        Some(self.sale_each? * self.made as f64 * (1.0 - SHOP_FEE))
    }

    pub fn profit(&self) -> Option<f64> {
        Some(self.sale()? - self.cost()?)
    }

    /// Nothing left to buy: the player can craft it all with what they hold (fees aside).
    pub fn has_everything(&self) -> bool {
        self.buys.iter().all(|b| b.count == 0)
    }
}

#[cfg(test)]
mod tests;
