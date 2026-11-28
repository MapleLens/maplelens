//! The badges beside another player's shop rows (a verdict and how far from the price), and the card a new deal pops
//! up as (pure).

use super::RgbaImage;
use super::canvas::{Anchor, Canvas, Ink};
use super::font::Fonts;
use super::theme::{self, Rgba};
use crate::geometry::Rect;
use crate::market::format::format_mesos;
use crate::market::listings::deals::Deal;
use crate::market::listings::verdict::{GREAT_UNDER, Judgement, Verdict, off_text};

const HEIGHT: f32 = 18.0;
const PAD: f32 = 7.0;
const DOT: f32 = 3.0;
const SIZE: f32 = 10.5;
const GREY: Rgba = [170, 176, 205, 255];
const GREAT: Rgba = [96, 240, 150, 255];
const CHECK: Rgba = [140, 200, 255, 255];
/// Room between a row's right edge and its badge, at UI scale 1.
pub const BADGE_GAP: f32 = 6.0;

/// A verdict's colour: green for deals (brighter the better), gold for an NPC flip, amber to red over the price.
pub fn colour(verdict: Verdict) -> Rgba {
    match verdict {
        Verdict::GreatDeal => GREAT,
        Verdict::GoodDeal | Verdict::PricedFair => theme::UP,
        Verdict::NpcFlip => theme::GOLD,
        Verdict::Fair => theme::TEXT_DIM,
        Verdict::AboveMarket | Verdict::PricedLow | Verdict::PricedHigh => theme::WARN,
        Verdict::Overpriced => theme::DOWN,
        Verdict::CheckStats => CHECK,
        Verdict::Sold | Verdict::NoPrice => GREY,
    }
}

/// "Good deal -18%", "Sold", "NPC flip +12k".
pub fn badge_text(judged: &Judgement) -> String {
    let word = judged.verdict.word();
    match judged.verdict {
        Verdict::NpcFlip => match judged.profit.filter(|&p| p > 0.0) {
            Some(profit) => format!("{word} +{}", format_mesos(Some(profit))),
            None => word.into(),
        },
        Verdict::Sold | Verdict::CheckStats | Verdict::NoPrice => word.into(),
        // At the price, the word says it all ("Fair", not "Fair at price").
        _ => match judged.off.filter(|off| (off * 100.0).round() != 0.0) {
            Some(off) => format!("{word} {}", off_text(off)),
            None => word.into(),
        },
    }
}

/// One row's badge, drawn at `ui_scale` (it sits against the game's window, like the rank panel).
pub fn render_badge(fonts: &Fonts, judged: &Judgement, ui_scale: f32) -> RgbaImage {
    let text = badge_text(judged);
    let colour = colour(judged.verdict);
    let probe = Canvas::new(fonts, 1.0, 1.0, 1.0);
    let width = PAD + 2.0 * DOT + 5.0 + probe.measure(&text, SIZE, true) + PAD;
    let mut cv = Canvas::new(fonts, width, HEIGHT, ui_scale);
    cv.rounded(
        (0.5, 0.5, width - 1.0, HEIGHT - 1.0),
        HEIGHT / 2.0,
        Some(theme::PANEL_FILL),
        Some(theme::with_alpha(colour, 170)),
    );
    cv.circle(PAD + DOT, HEIGHT / 2.0, DOT, colour, None);
    cv.text(PAD + 2.0 * DOT + 5.0, HEIGHT / 2.0, &text, Ink::new(SIZE, colour).bold(), Anchor::LM);
    RgbaImage::from_canvas(&cv)
}

/// Top-left of a row's badge: just right of the row, centred on it; None when it would leave the client (rule 5:
/// nothing is drawn outside the game).
pub fn place_badge(row: Rect, badge: (i32, i32), ui_scale: f32, client: Rect) -> Option<(i32, i32)> {
    let x = row.right() + (BADGE_GAP * ui_scale).round() as i32;
    let y = row.y + (row.h - badge.1) / 2;
    crate::placement::fits_inside(x, y, badge, client).then_some((x, y))
}

const CARD_W: f32 = 220.0;
const CARD_H: f32 = 74.0;

/// A new deal, as the card that pops up: the item, what it costs against its price, the profit, and where.
pub fn render_deal(fonts: &Fonts, deal: &Deal, ui_scale: f32) -> RgbaImage {
    let mut cv = Canvas::new(fonts, CARD_W, CARD_H, ui_scale);
    cv.frame(CARD_H);
    let verdict = if deal.npc_flip {
        Verdict::NpcFlip
    } else if deal.under.is_some_and(|u| u >= GREAT_UNDER) {
        Verdict::GreatDeal
    } else {
        Verdict::GoodDeal
    };
    let colour = colour(verdict);
    cv.text(10.0, 9.0, verdict.word().to_uppercase().as_str(), Ink::new(9.5, colour).bold(), Anchor::LA);
    let item = fit(&cv, &deal.item, 13.0, CARD_W - 20.0);
    cv.text(10.0, 22.0, &item, Ink::new(13.0, theme::TEXT).bold(), Anchor::LA);
    let price = match (deal.reference, deal.under) {
        (Some(reference), Some(under)) if !deal.npc_flip => format!(
            "{} each · price {} ({})",
            format_mesos(Some(deal.each)),
            format_mesos(Some(reference)),
            off_text(-under)
        ),
        _ => format!("{} each", format_mesos(Some(deal.each))),
    };
    cv.text(10.0, 40.0, &fit(&cv, &price, 10.5, CARD_W - 20.0), Ink::new(10.5, theme::TEXT_DIM), Anchor::LA);
    let profit = format!("+{} profit", format_mesos(Some(deal.profit)));
    let width = cv.text(10.0, 55.0, &profit, Ink::new(11.0, theme::GOLD).bold(), Anchor::LA);
    let shop = fit(&cv, &deal.shop, 10.0, CARD_W - 30.0 - width);
    cv.text(CARD_W - 10.0, 56.0, &shop, Ink::new(10.0, theme::TEXT_FAINT), Anchor::RA);
    RgbaImage::from_canvas(&cv)
}

/// `text` cut with an ellipsis to fit `room`.
fn fit(cv: &Canvas<'_>, text: &str, size: f32, room: f32) -> String {
    if cv.measure(text, size, true) <= room {
        return text.to_string();
    }
    let mut chars: Vec<char> = text.chars().collect();
    while !chars.is_empty() {
        chars.pop();
        let cut: String = chars.iter().collect::<String>() + "…";
        if cv.measure(&cut, size, true) <= room {
            return cut;
        }
    }
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn judged(verdict: Verdict, off: Option<f64>, profit: Option<f64>) -> Judgement {
        Judgement { verdict, off, reference: Some(1000.0), profit }
    }

    #[test]
    fn badges_say_the_verdict_and_the_distance() {
        assert_eq!(badge_text(&judged(Verdict::GoodDeal, Some(-0.183), None)), "Good deal -18%");
        assert_eq!(badge_text(&judged(Verdict::Overpriced, Some(0.9), None)), "Overpriced +90%");
        assert_eq!(badge_text(&judged(Verdict::Fair, Some(0.001), None)), "Fair");
        assert_eq!(badge_text(&judged(Verdict::Sold, Some(-0.5), None)), "Sold");
        assert_eq!(badge_text(&judged(Verdict::NpcFlip, Some(-0.1), Some(12_000.0))), "NPC flip +12k");
        assert_eq!(badge_text(&judged(Verdict::PricedHigh, Some(0.3), None)), "Priced high +30%");
    }
}
