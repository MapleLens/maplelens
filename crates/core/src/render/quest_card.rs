//! The quest panel shown beside the game's quest window, styled like the game's own windows (pure): the monsters to
//! hunt with their best maps, and the items to bring with where they drop and what they cost.

use super::RgbaImage;
use super::canvas::{Anchor, Canvas, Ink};
use super::font::Fonts;
use super::gamewin::{self, INK, INK_DIM};
use super::map_card::fit_text;
use crate::market::format::{format_mesos, group_thousands};
use crate::quest::guide::{Gather, Guide, Hunt, Source};

/// Native pixels: it sits next to a game window, so no CARD_SCALE.
pub const CARD_WIDTH: f32 = 280.0;
/// More than any quest needs (the most demanding ask for four monsters or five items).
const MAX_HEIGHT: f32 = 1400.0;
const LINE_H: f32 = 14.0;
const BOX_PAD: f32 = 4.0;
const SECTION_H: f32 = 16.0;
const SECTION_W: f32 = 64.0;
const CREDIT: &str = "maplestory.io · meowdb.com · meso.watch";

#[derive(Clone, Copy)]
enum Style {
    Title,
    Text,
    Dim,
}

/// One line of a box: text on the left, an optional figure on the right.
struct Line {
    left: String,
    right: String,
    style: Style,
}

fn line(style: Style, left: impl Into<String>, right: impl Into<String>) -> Line {
    Line { left: left.into(), right: right.into(), style }
}

/// The panel for `guide`, in whatever state its lookups are in.
pub fn render_quest_card(fonts: &Fonts, guide: &Guide, ui_scale: f32) -> RgbaImage {
    let mut body = Canvas::new(fonts, CARD_WIDTH, MAX_HEIGHT, ui_scale);
    let mut y = header(&mut body, gamewin::PANEL_TOP + gamewin::PAD_V, guide);
    if !guide.hunts.is_empty() {
        y = section(&mut body, y, "HUNT");
        for hunt in &guide.hunts {
            y = boxed(&mut body, y, &hunt_lines(hunt));
        }
    }
    if !guide.items.is_empty() {
        y = section(&mut body, y, "BRING");
        for item in &guide.items {
            y = boxed(&mut body, y, &gather_lines(item));
        }
    }
    if guide.hunts.is_empty() && guide.items.is_empty() {
        y = boxed(
            &mut body,
            y,
            &[line(Style::Text, "Nothing to hunt or bring", ""), line(Style::Dim, "Talk to the NPC", "")],
        );
    }
    let panel_bottom = y + gamewin::PAD_V - gamewin::ROW_GAP;
    let height = panel_bottom + 1.0 + gamewin::STRIP_H;
    let mut card = Canvas::new(fonts, CARD_WIDTH, height, ui_scale);
    gamewin::window(&mut card, height, "QUEST HELPER");
    // Only the panel's content comes from the body; the frame above it is the card's own.
    card.composite_below(&body, gamewin::PANEL_TOP);
    let credit_y = panel_bottom + 1.0 + gamewin::STRIP_H / 2.0 - 2.0;
    gamewin::centred(&mut card, CARD_WIDTH / 2.0, credit_y, CREDIT, 10.0, INK_DIM);
    RgbaImage::from_canvas(&card)
}

/// Name, who and where, rewards; returns the y below.
fn header(cv: &mut Canvas<'_>, y: f32, guide: &Guide) -> f32 {
    let room = CARD_WIDTH - 2.0 * gamewin::PAD;
    let name = fit_text(cv, &guide.name, 12.0, true, room);
    cv.text(gamewin::PAD, y + 7.0, &name, Ink::new(12.0, INK).bold(), Anchor::LM);
    let mut about: Vec<String> = Vec::new();
    about.extend(guide.level.map(|l| format!("Lv {l}+")));
    about.extend(guide.npc.clone());
    about.extend(Some(guide.area.clone()).filter(|a| !a.is_empty()));
    let mut y = y + 16.0;
    for text in [about.join(" · "), rewards(guide)].into_iter().filter(|t| !t.is_empty()) {
        let text = fit_text(cv, &text, 10.0, false, room);
        cv.text(gamewin::PAD, y + 6.0, &text, Ink::new(10.0, INK_DIM), Anchor::LM);
        y += 13.0;
    }
    y + gamewin::ROW_GAP
}

fn rewards(guide: &Guide) -> String {
    let mut parts: Vec<String> = Vec::new();
    parts.extend(guide.exp.filter(|&e| e > 0).map(|e| format!("{} EXP", group_thousands(e as i64))));
    parts.extend(guide.mesos.filter(|&m| m > 0).map(|m| format!("{} mesos", group_thousands(m as i64))));
    parts.join(" · ")
}

/// A pink label like the game's LEVEL / JOB pills; returns the y below it.
fn section(cv: &mut Canvas<'_>, y: f32, label: &str) -> f32 {
    gamewin::pill(cv, (gamewin::PAD, y, SECTION_W, SECTION_H), label, 10.0);
    y + SECTION_H + gamewin::ROW_GAP
}

/// Lines in a beige value box; returns the y below it.
fn boxed(cv: &mut Canvas<'_>, y: f32, lines: &[Line]) -> f32 {
    let (x, width) = (gamewin::PAD, CARD_WIDTH - 2.0 * gamewin::PAD);
    let height = 2.0 * BOX_PAD + lines.len() as f32 * LINE_H;
    gamewin::value_box(cv, (x, y, width, height));
    let (left, right) = (x + 6.0, x + width - 6.0);
    for (i, line) in lines.iter().enumerate() {
        let (size, bold, colour) = match line.style {
            Style::Title => (11.0, true, INK),
            Style::Text => (10.0, false, INK),
            Style::Dim => (10.0, false, INK_DIM),
        };
        let ink = if bold { Ink::new(size, colour).bold() } else { Ink::new(size, colour) };
        let cy = y + BOX_PAD + i as f32 * LINE_H + LINE_H / 2.0;
        let right_w = if line.right.is_empty() { 0.0 } else { cv.text(right, cy, &line.right, ink, Anchor::RM) + 8.0 };
        let text = fit_text(cv, &line.left, size, bold, right - left - right_w);
        cv.text(left, cy, &text, ink, Anchor::LM);
    }
    y + height + gamewin::ROW_GAP
}

fn hunt_lines(hunt: &Hunt) -> Vec<Line> {
    let title = match hunt.level {
        Some(level) => format!("{} (Lv {level})", hunt.name),
        None => hunt.name.clone(),
    };
    let mut lines = vec![line(Style::Title, title, format!("×{}", hunt.count))];
    match hunt.spots.as_deref() {
        None => lines.push(line(Style::Dim, "Finding the best maps…", "")),
        Some([]) => lines.push(line(Style::Dim, "Not on any hunting map", "")),
        Some(spots) => {
            for (i, spot) in spots.iter().enumerate() {
                let style = if i == 0 { Style::Text } else { Style::Dim };
                lines.push(line(style, spot.name.as_str(), spawns(spot.count)));
            }
        }
    }
    lines
}

fn spawns(count: u32) -> String {
    format!("{count} spawn{}", if count == 1 { "" } else { "s" })
}

fn gather_lines(item: &Gather) -> Vec<Line> {
    let mut lines = vec![line(Style::Title, item.name.as_str(), format!("×{}", item.count))];
    match item.sources.as_deref() {
        None => lines.push(line(Style::Dim, "Drops: asking meowdb.com…", "")),
        Some([]) => {}
        Some(sources) => sources.iter().for_each(|source| source_lines(&mut lines, source)),
    }
    if let Some(market) = &item.market
        && let Some(price) = market.price
    {
        let total = format!("~{} for {}", format_mesos(Some(price * f64::from(item.count))), item.count);
        lines.push(line(Style::Text, format!("Market ~{} each", format_mesos(Some(price))), total));
        if market.asks > 0 {
            let listed = format!("{} listed in {} shops", group_thousands(market.asks), group_thousands(market.shops));
            lines.push(line(Style::Dim, listed, ""));
        }
    }
    for seller in &item.sellers {
        let place = format!("{} · {} · ch {}", seller.name, seller.map, seller.channel);
        lines.push(line(Style::Dim, place, format_mesos(Some(seller.price))));
    }
    if let Some((price, shop)) = &item.npc_price {
        let shop = shop.clone().unwrap_or_default();
        lines.push(line(Style::Text, format!("NPC sells it for {}", format_mesos(Some(*price))), shop));
    }
    if let Some(discipline) = &item.craft {
        lines.push(line(Style::Dim, format!("Made with {discipline}"), ""));
    }
    if lines.len() == 1 {
        lines.push(line(Style::Dim, "No drop or shop known", ""));
    }
    lines
}

fn source_lines(lines: &mut Vec<Line>, source: &Source) {
    if source.hunted {
        lines.push(line(Style::Text, format!("Drops from {}", source.name), "hunted above"));
        return;
    }
    lines.push(line(Style::Text, format!("Drops from {}", source.name), ""));
    match source.spots.as_deref() {
        None => lines.push(line(Style::Dim, "  finding its maps…", "")),
        Some([]) => {}
        Some([best, ..]) => lines.push(line(Style::Dim, format!("  {}", best.name), spawns(best.count))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quest::sample::{sample_guide, sample_loading};

    #[test]
    fn lines_say_what_is_still_being_looked_up() {
        let waiting = gather_lines(&sample_loading().items[0]);
        assert_eq!(waiting[1].left, "Drops: asking meowdb.com…");
        let done = gather_lines(&sample_guide().items[0]);
        assert_eq!((done[1].left.as_str(), done[1].right.as_str()), ("Drops from Blue Mushroom", "hunted above"));
        assert_eq!((done[2].left.as_str(), done[2].right.as_str()), ("Market ~40 each", "~600 for 15"));
        assert_eq!(done[3].left, "988 listed in 199 shops");
        let hunt = hunt_lines(&sample_guide().hunts[0]);
        assert_eq!((hunt[0].left.as_str(), hunt[0].right.as_str()), ("Blue Mushroom (Lv 19)", "×30"));
        assert_eq!((hunt[1].left.as_str(), hunt[1].right.as_str()), ("The Blue Mushroom Forest", "16 spawns"));
        assert_eq!(hunt_lines(&sample_loading().hunts[0])[1].left, "Finding the best maps…");
    }

    #[test]
    fn a_seller_is_a_line_of_its_own() {
        let horn = gather_lines(&sample_guide().items[1]);
        let seller = horn.iter().find(|l| l.left.starts_with("ShopOwner")).expect("the seller's line");
        assert_eq!((seller.left.as_str(), seller.right.as_str()), ("ShopOwner · FM 7 · ch 3", "18"));
    }
}
