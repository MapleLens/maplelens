//! The "how to get stronger" panel shown beside the Character Stat window, styled like the game's windows, as the
//! rank panel is beside Character Info (pure).

use super::RgbaImage;
use super::canvas::{Anchor, Canvas, Ink};
use super::font::Fonts;
use super::gamewin;
use crate::character::CharacterStats;
use crate::character::advice::{Advice, Problem};
use crate::market::format::format_mesos;

/// Native pixels beside a game window, like the rank panel.
pub const CARD_WIDTH: f32 = 240.0;
const MAX_HEIGHT: f32 = 900.0;
const HEAD: f32 = 11.0;
const BODY: f32 = 10.0;
const LINE_H: f32 = 13.0;
const SECTION_GAP: f32 = 6.0;
const CREDIT: &str = "game data: maplestory.io";

/// The panel's lines, grouped under their headings; pure text so it is tested without drawing.
pub fn lines(stats: &CharacterStats, advice: &Advice) -> Vec<(&'static str, Vec<String>)> {
    let mut out = Vec::new();
    if let Some(ap) = &advice.ap {
        let mut ap_lines = Vec::new();
        if ap.beginner {
            ap_lines.push("Warrior: STR 35 by level 10. Magician: INT 20 by 8.".into());
            ap_lines.push("Bowman or Thief: DEX 25 by level 10.".into());
        }
        if !ap.spend.is_empty() {
            let spend: Vec<String> = ap.spend.iter().map(|(s, n)| format!("{} +{n}", s.label())).collect();
            ap_lines.push(format!("Put {} AP: {}", stats.ap_left.unwrap_or(0), spend.join(", ")));
        }
        if let Some((stat, n)) = ap.secondary_needed {
            ap_lines.push(format!("Gear asks {} {n}; the rest is {}", stat.label(), main_label(stats)));
        }
        if let Some((stat, n, to)) = ap.misplaced {
            ap_lines.push(format!("{n} {} add little; AP Reset moves them to {}", stat.label(), to.label()));
        }
        if !ap_lines.is_empty() {
            out.push(("ABILITY POINTS", ap_lines));
        }
    }
    let mut gear = Vec::new();
    for note in &advice.gear {
        let what = match (&note.problem, &note.worn) {
            (Problem::Empty, _) => format!("{}: empty", note.slot.label()),
            (Problem::FarBelow { levels }, Some(w)) => format!("{w}: {levels} levels behind"),
            (Problem::LowRoll { by }, Some(w)) => format!("{w}: rolled {:.0} under average", -by),
            (_, None) => note.slot.label().to_string(),
        };
        gear.push(what);
        for pick in &note.better {
            gear.push(format!("  {} (Lv {}) {}", pick.name, pick.level, format_mesos(Some(pick.price))));
        }
    }
    if !gear.is_empty() {
        out.push(("GEAR", gear));
    }
    let scrolls: Vec<String> = advice
        .scrolls
        .iter()
        .flat_map(|s| {
            [
                format!("{} ({} slots)", s.piece, s.slots_left),
                format!("  {} {}% {}", s.scroll, s.success, format_mesos(Some(s.price))),
            ]
        })
        .collect();
    if !scrolls.is_empty() {
        out.push(("SCROLLS", scrolls));
    }
    out
}

fn main_label(stats: &CharacterStats) -> &'static str {
    stats.branch.main_stat().map_or("main stat", |s| s.label())
}

pub fn render_advice_card(fonts: &Fonts, stats: &CharacterStats, advice: &Advice, ui_scale: f32) -> RgbaImage {
    let sections = lines(stats, advice);
    let mut body = Canvas::new(fonts, CARD_WIDTH, MAX_HEIGHT, ui_scale);
    let width = CARD_WIDTH - 2.0 * gamewin::PAD;
    let mut y = gamewin::PANEL_TOP + gamewin::PAD_V;
    let who = format!("{} · {} · Lv {}", stats.name, stats.job, stats.level);
    body.text(gamewin::PAD, y + HEAD, &who, Ink::new(HEAD, gamewin::INK).bold(), Anchor::LS);
    y += LINE_H + SECTION_GAP;
    if sections.is_empty() {
        body.text(gamewin::PAD, y + BODY, "Nothing to change right now.", Ink::new(BODY, gamewin::INK_DIM), Anchor::LS);
        y += LINE_H;
    }
    for (heading, rows) in &sections {
        body.text(gamewin::PAD, y + BODY, heading, Ink::new(BODY, gamewin::PINK).bold(), Anchor::LS);
        y += LINE_H;
        for row in rows {
            let indent = if row.starts_with("  ") { 8.0 } else { 0.0 };
            let ink = Ink::new(BODY, if indent > 0.0 { gamewin::INK_DIM } else { gamewin::INK });
            for line in body.wrap(row.trim(), BODY, width - indent, false) {
                body.text(gamewin::PAD + indent, y + BODY, &line, ink, Anchor::LS);
                y += LINE_H;
            }
        }
        y += SECTION_GAP;
    }
    let panel_bottom = (y + gamewin::PAD_V).min(MAX_HEIGHT - gamewin::STRIP_H - 1.0);
    let height = panel_bottom + 1.0 + gamewin::STRIP_H;
    let mut card = Canvas::new(fonts, CARD_WIDTH, height, ui_scale);
    gamewin::window(&mut card, height, "GET STRONGER");
    card.composite_below(&body, gamewin::PANEL_TOP);
    gamewin::centred(
        &mut card,
        CARD_WIDTH / 2.0,
        panel_bottom + 1.0 + gamewin::STRIP_H / 2.0 - 2.0,
        CREDIT,
        10.0,
        gamewin::INK_DIM,
    );
    RgbaImage::from_canvas(&card)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::character::advice::{ApAdvice, GearNote, Pick, ScrollPick};
    use crate::character::gear::Slot;
    use crate::character::{Branch, Stat};

    pub(crate) fn sample() -> (CharacterStats, Advice) {
        let mut stats = CharacterStats::typical(Branch::Warrior, 42);
        stats.name = "ShopOwner".into();
        stats.ap_left = Some(5);
        let advice = Advice {
            ap: Some(ApAdvice {
                spend: vec![(Stat::Str, 3), (Stat::Dex, 2)],
                secondary_needed: Some((Stat::Dex, 60)),
                misplaced: None,
                beginner: false,
            }),
            gear: vec![GearNote {
                slot: Slot::Gloves,
                worn: None,
                problem: Problem::Empty,
                better: vec![Pick { id: 1082000, name: "Work Gloves".into(), level: 10, price: 500.0 }],
            }],
            scrolls: vec![ScrollPick {
                piece: "Sword".into(),
                slots_left: 7,
                scroll: "One-Handed Sword Attack Scroll: Intermediate".into(),
                success: 60,
                price: 120_000.0,
            }],
        };
        (stats, advice)
    }

    #[test]
    fn the_panel_says_where_ap_goes_what_to_wear_and_which_scroll() {
        let (stats, advice) = sample();
        let sections = lines(&stats, &advice);
        let headings: Vec<&str> = sections.iter().map(|(h, _)| *h).collect();
        assert_eq!(headings, ["ABILITY POINTS", "GEAR", "SCROLLS"]);
        assert_eq!(sections[0].1[0], "Put 5 AP: STR +3, DEX +2");
        assert_eq!(sections[1].1, ["Gloves: empty", "  Work Gloves (Lv 10) 500"]);
        assert!(sections[2].1[1].contains("60%"));
    }
}
