//! A session's report card: how long, what EXP and levels it gave, what it picked up and what that was worth, what
//! the potions cost, the net mesos an hour, the EXP a minute over the whole session (the strip's graph), and how long
//! its levels took. ◀ and ▶ page through the sessions before it (training.json keeps a hundred); X closes it.

use super::RgbaImage;
use super::canvas::{Anchor, Canvas, Ink};
use super::font::Fonts;
use super::glance::PAD;
use super::theme;
use super::training_card::graph::plot;
use super::training_card::{clock, eta};
use crate::market::format::format_mesos;
use crate::training::levels::LevelTime;
use crate::training::session::Session;

/// Design width.
pub const REPORT_WIDTH: f32 = 250.0;
const MAX_HEIGHT: f32 = 900.0;
const GRAPH_H: f32 = 54.0;
const ROW: f32 = 14.0;
/// Items listed at most, the most valuable first.
const ITEMS: usize = 5;
/// Levels listed at most, the latest first.
const LEVELS: usize = 4;
const BUTTON: (f32, f32) = (18.0, 16.0);
const HEADER_Y: f32 = 13.0;

/// What a press on the report does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReportHit {
    /// An older session.
    Older,
    /// A newer one.
    Newer,
    Close,
}

/// What the report shows.
pub struct Report<'a> {
    pub session: &'a Session,
    /// Which session of how many (1: the oldest), and whether it is the one going on.
    pub page: (usize, usize),
    pub live: bool,
    /// Levels finished in it.
    pub levels: Vec<&'a LevelTime>,
    /// The button under the pointer.
    pub hover: Option<ReportHit>,
    /// The player's time zone, seconds ahead of UTC (core has no clock of its own).
    pub utc_offset_s: f64,
}

/// The buttons along the header, right to left: X, ▶, ◀.
fn button(hit: ReportHit) -> (f32, f32, f32, f32) {
    let index = match hit {
        ReportHit::Close => 0.0,
        ReportHit::Newer => 1.0,
        ReportHit::Older => 2.0,
    };
    let x = REPORT_WIDTH - 8.0 - BUTTON.0 - index * (BUTTON.0 + 3.0);
    (x, HEADER_Y - BUTTON.1 / 2.0, BUTTON.0, BUTTON.1)
}

/// The button at (x, y) in design units from the report's corner.
pub fn hit(x: f32, y: f32) -> Option<ReportHit> {
    [ReportHit::Close, ReportHit::Newer, ReportHit::Older].into_iter().find(|&h| {
        let (bx, by, bw, bh) = button(h);
        (bx..bx + bw).contains(&x) && (by..by + bh).contains(&y)
    })
}

pub fn render_report(fonts: &Fonts, report: &Report<'_>, factor: f32) -> RgbaImage {
    let mut body = Canvas::new(fonts, REPORT_WIDTH, MAX_HEIGHT, factor);
    let height = draw(&mut body, report);
    let mut card = Canvas::new(fonts, REPORT_WIDTH, height, factor);
    card.frame(height);
    card.composite(&body, 0.0, 0.0);
    RgbaImage::from_canvas(&card)
}

fn draw(cv: &mut Canvas<'_>, report: &Report<'_>) -> f32 {
    let session = report.session;
    header(cv, report);
    let mut y = HEADER_Y + 14.0;
    let title = if report.live {
        "This session".to_string()
    } else {
        crate::market::time::short_date_time(session.started + report.utc_offset_s)
    };
    let maps: Vec<&str> = session.maps.iter().map(|m| m.map.as_str()).collect();
    let line = if maps.is_empty() { title } else { format!("{title} · {}", maps.join(", ")) };
    cv.text(PAD, y, &fit(cv, &line, 10.0, cv.width - 2.0 * PAD), Ink::new(10.0, theme::TEXT_DIM), Anchor::LA);
    y += 18.0;
    // The big numbers: time, EXP, levels.
    let width = cv.text(PAD, y, &format!("+{}", format_mesos(Some(session.gained as f64))), big(), Anchor::LA);
    let rate = (session.active_s >= 60.0).then(|| session.gained as f64 * 60.0 / session.active_s);
    let mut tail = format!("EXP in {}", clock(session.active_s));
    if let Some(rate) = rate {
        tail.push_str(&format!(" · {}/min", format_mesos(Some(rate))));
    }
    cv.text(PAD + width + 5.0, y + 7.0, &tail, Ink::new(9.0, theme::TEXT_DIM), Anchor::LA);
    y += 24.0;
    if session.levels > 0 || session.lost > 0 {
        let mut parts = Vec::new();
        if session.levels > 0 {
            parts.push(format!("{} level{} up", session.levels, if session.levels == 1 { "" } else { "s" }));
        }
        if session.lost > 0 {
            parts.push(format!("{} lost to deaths", format_mesos(Some(session.lost as f64))));
        }
        cv.text(PAD, y, &parts.join(" · "), Ink::new(10.0, theme::TEXT), Anchor::LA);
        y += ROW;
    }
    y = chart(cv, y + 2.0, session);
    y = mesos(cv, y, session);
    y = levels(cv, y, &report.levels);
    y + 6.0
}

fn big() -> Ink {
    Ink::new(18.0, theme::GOLD).bold()
}

fn header(cv: &mut Canvas<'_>, report: &Report<'_>) {
    cv.circle(PAD + 3.5, HEADER_Y, 3.5, theme::BULLET, None);
    let label = Ink::new(10.0, theme::TEXT_DIM).bold();
    let x = PAD + 12.0 + cv.text(PAD + 12.0, HEADER_Y, "SESSION REPORT", label, Anchor::LM) + 6.0;
    let (page, of) = report.page;
    cv.text(x, HEADER_Y, &format!("{page}/{of}"), Ink::new(9.0, theme::TEXT_FAINT), Anchor::LM);
    for (hit, enabled) in [(ReportHit::Older, page > 1), (ReportHit::Newer, page < of), (ReportHit::Close, true)] {
        let (bx, by, bw, bh) = button(hit);
        let lit = report.hover == Some(hit) && enabled;
        let ink = if !enabled {
            theme::TEXT_FAINT
        } else if lit {
            theme::TEXT
        } else {
            theme::TEXT_DIM
        };
        let fill = if lit { theme::with_alpha(theme::TEXT, 34) } else { theme::CHIP_FILL };
        cv.rounded((bx, by, bw, bh), 4.0, Some(fill), Some(theme::CHIP_EDGE));
        let (cx, cy) = (bx + bw / 2.0, by + bh / 2.0);
        match hit {
            ReportHit::Older => cv.polygon(&[(cx + 2.5, cy - 4.0), (cx + 2.5, cy + 4.0), (cx - 3.0, cy)], ink),
            ReportHit::Newer => cv.polygon(&[(cx - 2.5, cy - 4.0), (cx - 2.5, cy + 4.0), (cx + 3.0, cy)], ink),
            ReportHit::Close => {
                cv.polygon(
                    &[(cx - 4.0, cy - 3.0), (cx - 3.0, cy - 4.0), (cx + 4.0, cy + 3.0), (cx + 3.0, cy + 4.0)],
                    ink,
                );
                cv.polygon(
                    &[(cx + 3.0, cy - 4.0), (cx + 4.0, cy - 3.0), (cx - 3.0, cy + 4.0), (cx - 4.0, cy + 3.0)],
                    ink,
                );
            }
        }
    }
}

/// EXP a minute over the whole session, level ups marked.
fn chart(cv: &mut Canvas<'_>, y: f32, session: &Session) -> f32 {
    let minutes = &session.per_minute;
    if minutes.len() < 3 {
        return y;
    }
    let area = (PAD, y, cv.width - 2.0 * PAD, GRAPH_H);
    cv.rounded(area, 3.0, Some(theme::with_alpha(theme::TRACK, 120)), None);
    let last = (minutes.len() - 1) as f32;
    let points: Vec<(f32, f64)> = minutes.iter().enumerate().map(|(i, &g)| (i as f32 / last, g as f64)).collect();
    let span = minutes.len() as f64 * 60.0;
    let level_ups: Vec<f32> = session.level_ups.iter().map(|&at| (at / span) as f32).collect();
    let average = (session.active_s >= 60.0).then(|| session.gained as f64 * 60.0 / session.active_s);
    plot(cv, area, &points, &level_ups, average);
    cv.text(PAD + 3.0, y + 2.0, "EXP a minute", Ink::new(8.0, theme::TEXT_FAINT), Anchor::LA);
    y + GRAPH_H + 8.0
}

/// Mesos picked up, the loot and its worth, the potions' cost, net and an hour; the most valuable items.
fn mesos(cv: &mut Canvas<'_>, mut y: f32, session: &Session) -> f32 {
    let loot = &session.loot;
    let row = |cv: &mut Canvas<'_>, y: f32, label: &str, value: String, colour: theme::Rgba| {
        cv.text(PAD, y, label, Ink::new(10.0, theme::TEXT_DIM), Anchor::LA);
        cv.text(cv.width - PAD, y, &value, Ink::new(10.0, colour).bold(), Anchor::RA);
    };
    if loot.kills + loot.party_kills > 0 {
        let mut kills = format!("{}", loot.kills);
        if loot.party_kills > 0 {
            kills.push_str(&format!(" + {} party", loot.party_kills));
        }
        row(cv, y, "Kills", kills, theme::TEXT);
        y += ROW;
        if loot.party_exp + loot.bonus_exp > 0 {
            let exp = format!(
                "{} own · {} party · {} bonus",
                format_mesos(Some(loot.own_exp as f64)),
                format_mesos(Some(loot.party_exp as f64)),
                format_mesos(Some(loot.bonus_exp as f64))
            );
            row(cv, y, "EXP", exp, theme::TEXT);
            y += ROW;
        }
    }
    if !session.has_mesos() {
        return y + 2.0;
    }
    cv.divider(y + 1.0, PAD);
    y += 6.0;
    row(cv, y, "Mesos picked up", format_mesos(Some(loot.mesos as f64)), theme::TEXT);
    y += ROW;
    if !loot.items.is_empty() {
        let label = format!("Loot ({} items)", loot.item_count());
        row(cv, y, &label, format_mesos(Some(loot.items_value())), theme::TEXT);
        y += ROW;
        let mut items: Vec<_> = loot.items.iter().collect();
        items.sort_by(|a, b| {
            let worth = |i: &&crate::training::loot::LootItem| i.each.unwrap_or(0.0) * f64::from(i.count);
            worth(b).total_cmp(&worth(a)).then_with(|| b.count.cmp(&a.count))
        });
        for item in items.into_iter().take(ITEMS) {
            let name = fit(cv, &format!("{} × {}", item.count, item.name), 9.0, cv.width - 2.0 * PAD - 60.0);
            cv.text(PAD + 8.0, y, &name, Ink::new(9.0, theme::TEXT_FAINT), Anchor::LA);
            let value = match item.each {
                Some(each) => format!(
                    "{}{}",
                    format_mesos(Some(each * f64::from(item.count))),
                    if item.npc { " npc" } else { "" }
                ),
                None => "—".into(),
            };
            cv.text(cv.width - PAD, y, &value, Ink::new(9.0, theme::TEXT_FAINT), Anchor::RA);
            y += ROW - 2.0;
        }
    }
    let cost = session.potion_cost();
    if cost > 0.0 {
        let used: u32 = session.potions.iter().map(|p| p.used).sum();
        row(cv, y, &format!("Potions ({used} used)"), format!("−{}", format_mesos(Some(cost))), theme::DOWN);
        y += ROW;
    }
    let net = session.net();
    let colour = if net >= 0.0 { theme::GOLD } else { theme::DOWN };
    let sign = if net < 0.0 { "−" } else { "+" };
    let mut value = format!("{sign}{}", format_mesos(Some(net.abs())));
    if let Some(hour) = session.net_per_hour() {
        let sign = if hour < 0.0 { "−" } else { "+" };
        value.push_str(&format!(" · {sign}{}/h", format_mesos(Some(hour.abs()))));
    }
    row(cv, y, "Net", value, colour);
    y + ROW + 2.0
}

/// How long the session's levels took (an estimate for a level first seen part-way).
fn levels(cv: &mut Canvas<'_>, mut y: f32, levels: &[&LevelTime]) -> f32 {
    if levels.is_empty() {
        return y;
    }
    cv.divider(y + 1.0, PAD);
    y += 6.0;
    cv.text(PAD, y, "TIME PER LEVEL", Ink::new(9.0, theme::TEXT_FAINT).bold(), Anchor::LA);
    y += ROW;
    for level in levels.iter().rev().take(LEVELS) {
        let who = if level.character.is_empty() { String::new() } else { format!("{} · ", level.character) };
        let size = format!("{who}{} EXP level", format_mesos(Some(level.needed as f64)));
        cv.text(PAD, y, &fit(cv, &size, 9.0, cv.width - 2.0 * PAD - 70.0), Ink::new(9.0, theme::TEXT_DIM), Anchor::LA);
        let time = match (level.partial(), level.estimate_s()) {
            (false, _) => clock(level.play_s),
            (true, Some(estimate)) => format!("{} (from {:.0}%)", eta(estimate), level.from_share),
            (true, None) => format!("{} (from {:.0}%)", clock(level.play_s), level.from_share),
        };
        let colour = if level.partial() { theme::TEXT_FAINT } else { theme::TEXT };
        cv.text(cv.width - PAD, y, &time, Ink::new(9.0, colour).bold(), Anchor::RA);
        y += ROW - 1.0;
    }
    y + 2.0
}

fn fit(cv: &Canvas<'_>, text: &str, size: f32, width: f32) -> String {
    if cv.measure(text, size, false) <= width {
        return text.to_string();
    }
    let mut chars: Vec<char> = text.chars().collect();
    while !chars.is_empty() && cv.measure(&format!("{}…", chars.iter().collect::<String>()), size, false) > width {
        chars.pop();
    }
    format!("{}…", chars.iter().collect::<String>().trim_end())
}

/// The levels of `all` finished within `session`.
pub fn levels_in<'a>(all: &'a [LevelTime], session: &Session) -> Vec<&'a LevelTime> {
    all.iter().filter(|l| l.ended >= session.started && l.ended <= session.ended + 1.0).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_header_buttons_are_found() {
        let (x, y, w, h) = button(ReportHit::Older);
        assert_eq!(hit(x + w / 2.0, y + h / 2.0), Some(ReportHit::Older));
        let (x, y, ..) = button(ReportHit::Close);
        assert_eq!(hit(x + 1.0, y + 1.0), Some(ReportHit::Close));
        assert_eq!(hit(5.0, 40.0), None);
    }
}
