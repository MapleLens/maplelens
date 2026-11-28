//! The crafting card beside the Crafting Journal, in the game's window style like the quest card (pure): the plan for
//! the recipe the Journal shows, what can be crafted now, what a part or two short, and the most profitable recipes.

use super::RgbaImage;
use super::canvas::{Anchor, Canvas, Ink};
use super::font::Fonts;
use super::gamewin::{self, INK_DIM};
use super::quest_card::{Line, Style, boxed, line, section_wide};
use crate::crafting::view::CraftView;
use crate::crafting::{Plan, Source};
use crate::market::format::{format_mesos, group_thousands};

/// Native pixels like the quest card: it sits next to a game window.
pub const CARD_WIDTH: f32 = 280.0;
const MAX_HEIGHT: f32 = 1400.0;
const SECTION_W: f32 = 112.0;
const CREDIT: &str = "Recipes and prices: meso.watch";
/// Where the typed counts live (the data folder; the app says so).
pub const TYPED_HINT: &str = "Your counts: inventory.json in MapleLens's folder";

fn signed(amount: f64) -> String {
    if amount < 0.0 { format!("-{}", format_mesos(Some(-amount))) } else { format!("+{}", format_mesos(Some(amount))) }
}

/// "~12.4k", "?" when a price is missing.
fn about(amount: Option<f64>) -> String {
    amount.map_or("no price".into(), |a| format!("~{}", format_mesos(Some(a))))
}

/// The plan's lines: each step, each part to buy, then the totals.
pub(crate) fn plan_lines(plan: &Plan) -> Vec<Line> {
    let mut lines = Vec::new();
    for step in &plan.steps {
        let level = step.level.map_or(String::new(), |l| format!(" {l}"));
        let left = format!("Craft {} ×{} · {}{level}", step.item, step.crafts, step.discipline);
        let fee = if step.fee > 0.0 { format!("fee {}", format_mesos(Some(step.fee))) } else { String::new() };
        lines.push(line(Style::Text, left, fee));
        if step.held > 0 {
            lines.push(line(Style::Dim, format!("  you hold {}", group_thousands(step.held as i64)), ""));
        }
        if let (Some(each), Some(buy)) = (step.each, step.buy_each)
            && step.item != plan.item
        {
            let note = format!("  crafting {} each, buying {}", format_mesos(Some(each)), format_mesos(Some(buy)));
            lines.push(line(Style::Dim, note, ""));
        }
    }
    for buy in plan.buys.iter().filter(|b| b.count > 0 || b.held > 0) {
        let from = if buy.source == Some(Source::Npc) { " (NPC)" } else { "" };
        let right = if buy.count == 0 { "held".to_string() } else { about(buy.total()) };
        lines.push(line(Style::Text, format!("Buy {} ×{}{from}", buy.item, group_thousands(buy.count as i64)), right));
        if let (Some(craft), Some(each)) = (buy.craft_each, buy.each) {
            let note = format!("  buy it: {} each, crafting {}", format_mesos(Some(each)), format_mesos(Some(craft)));
            lines.push(line(Style::Dim, note, ""));
        }
        if buy.held > 0 && buy.count > 0 {
            lines.push(line(Style::Dim, format!("  after the {} you hold", group_thousands(buy.held as i64)), ""));
        }
    }
    lines.push(line(Style::Title, "Cost", about(plan.cost())));
    let sells = format!("Sells for (after the 3% fee), ×{}", group_thousands(plan.made as i64));
    lines.push(line(Style::Text, sells, about(plan.sale())));
    if let Some(profit) = plan.profit() {
        lines.push(line(Style::Title, "Profit", signed(profit)));
    }
    if !plan.sale_solid && plan.sale_each.is_some() {
        lines.push(line(Style::Dim, "Few sales: the price may be off", ""));
    }
    lines
}

fn levels_line(view: &CraftView) -> String {
    let levels: Vec<String> = view.levels.iter().map(|(d, l)| format!("{d} {l}")).collect();
    if levels.is_empty() { "Levels not read: every recipe counted".into() } else { levels.join(" · ") }
}

pub fn render_craft_card(fonts: &Fonts, view: &CraftView, ui_scale: f32) -> RgbaImage {
    let mut body = Canvas::new(fonts, CARD_WIDTH, MAX_HEIGHT, ui_scale);
    let mut y = gamewin::PANEL_TOP + gamewin::PAD_V;
    body.text(gamewin::PAD, y + 6.0, &levels_line(view), Ink::new(10.0, INK_DIM), Anchor::LM);
    y += 13.0 + gamewin::ROW_GAP;
    if let Some(plan) = &view.plan {
        y = section_wide(
            &mut body,
            y,
            &format!("{} ×{}", plan.item, plan.crafts).to_uppercase(),
            CARD_WIDTH - 2.0 * gamewin::PAD,
        );
        y = boxed(&mut body, y, &plan_lines(plan));
    }
    y = section_wide(&mut body, y, "CRAFT NOW", SECTION_W);
    let mut now: Vec<Line> = view
        .now
        .iter()
        .map(|n| line(Style::Text, format!("{} ×{}", n.name, n.crafts), n.sale.map_or(String::new(), signed)))
        .collect();
    if now.is_empty() {
        let why = if view.nothing_held { "No item counts yet" } else { "Nothing with what you hold" };
        now.push(line(Style::Dim, why, ""));
    }
    if view.typed {
        now.push(line(Style::Dim, TYPED_HINT, ""));
    }
    y = boxed(&mut body, y, &now);
    if !view.short.is_empty() {
        y = section_wide(&mut body, y, "A PART OR TWO SHORT", SECTION_W + 30.0);
        let mut short = Vec::new();
        for s in &view.short {
            short.push(line(Style::Text, s.name.as_str(), about(s.to_finish)));
            let missing: Vec<String> = s.missing.iter().map(|(name, n)| format!("{n} {name}")).collect();
            short.push(line(Style::Dim, format!("  needs {}", missing.join(", ")), ""));
        }
        y = boxed(&mut body, y, &short);
    }
    if !view.best.is_empty() {
        y = section_wide(&mut body, y, "MOST PROFITABLE", SECTION_W);
        let mut best = Vec::new();
        for b in &view.best {
            best.push(line(Style::Text, b.name.as_str(), signed(b.profit)));
            best.push(line(Style::Dim, format!("  {} · costs {}", b.discipline, format_mesos(Some(b.cost))), ""));
        }
        y = boxed(&mut body, y, &best);
    }
    let panel_bottom = y + gamewin::PAD_V - gamewin::ROW_GAP;
    let height = panel_bottom + 1.0 + gamewin::STRIP_H;
    let mut card = Canvas::new(fonts, CARD_WIDTH, height, ui_scale);
    gamewin::window(&mut card, height, "CRAFTING PLANNER");
    card.composite_below(&body, gamewin::PANEL_TOP);
    let credit_y = panel_bottom + 1.0 + gamewin::STRIP_H / 2.0 - 2.0;
    gamewin::centred(&mut card, CARD_WIDTH / 2.0, credit_y, CREDIT, 10.0, INK_DIM);
    RgbaImage::from_canvas(&card)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crafting::Book;
    use crate::crafting::sample::sample_recipes;
    use crate::inventory::{Counts, Empty};

    #[test]
    fn a_plan_reads_as_steps_buys_and_totals() {
        let book = Book::new(&sample_recipes());
        let lines = plan_lines(&book.plan("Steel Claw", 1, &Empty).unwrap());
        let text: Vec<(&str, &str)> = lines.iter().map(|l| (l.left.as_str(), l.right.as_str())).collect();
        assert_eq!(text[0], ("Craft Iron Ingot ×3 · Smithing 1", "fee 300"));
        assert_eq!(text[1], ("  crafting 2.1k each, buying 2.5k", ""));
        assert_eq!(text[2], ("Craft Steel Claw ×1 · Weaponcrafting 10", "fee 5k"));
        assert!(text.contains(&("Buy Garnet ×1 (NPC)", "~500")));
        assert!(text.contains(&("  buy it: 180 each, crafting 233", "")), "{text:?}");
        assert_eq!(text[text.len() - 1], ("Profit", "+13.1k"));
        let mut held = Counts::new();
        held.set("Garnet", 1);
        let lines = plan_lines(&book.plan("Steel Claw", 1, &held).unwrap());
        assert!(lines.iter().any(|l| l.left == "Buy Garnet ×0 (NPC)" && l.right == "held"));
    }
}
