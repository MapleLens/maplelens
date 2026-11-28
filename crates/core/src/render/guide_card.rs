//! The map guide: a sibling of the map drops panel, opened by the EXP strip's compass button and closed by its X,
//! placed like the drops panel (over the strip in a bottom corner, under it in a top one; beside the drops panel when
//! both are open). It rates the map being played for the character, offers three better ones (pressed, the route to
//! it starts), follows the route portal by portal, and on a boss map keeps the boss's timer per channel. Every button
//! has a fixed place, so `hit` needs no fonts.

use super::RgbaImage;
use super::canvas::{Anchor, Canvas, Ink};
use super::font::Fonts;
use super::glance::PAD;
use super::map_card::fit_text;
use super::theme::{self, Rgba};

/// Design width (1x): a little wider than the drops panel, for the maps' names.
pub const CARD_WIDTH: f32 = 248.0;
const HEADER_H: f32 = 44.0;
const ROW_H: f32 = 18.0;
const LABEL_H: f32 = 14.0;
const PICK_H: f32 = 20.0;
const TIMER_H: f32 = 15.0;
const CREDIT_H: f32 = 15.0;
const SECTION_GAP: f32 = 8.0;
const BUTTON_H: f32 = 16.0;
const SMALL_W: f32 = 18.0;
const JOB_W: f32 = 58.0;
const STOP_W: f32 = 40.0;
const KILLED_W: f32 = 66.0;
/// Boss timers listed at most (the player's channel first).
pub const TIMERS: usize = 3;
/// The X, top right, where the drops panel has its.
pub const CLOSE: (f32, f32, f32, f32) = (CARD_WIDTH - 8.0 - 16.0, 8.0, 16.0, 16.0);
const LIT: Rgba = [255, 255, 255, 22];

/// A rated map on the card.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct MapLine {
    pub name: String,
    /// "18k/h": EXP an hour.
    pub exp: String,
    /// The player's own rate, not an estimate.
    pub measured: bool,
    /// "drops 40k/h".
    pub drops: Option<String>,
    /// Maps on the way there.
    pub steps: Option<usize>,
}

/// The route being followed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct RouteLine {
    pub to: String,
    /// "Right portal → Henesys Hunting Ground II", "You have arrived", "No way from here in the map data".
    pub next: String,
    /// Maps left, the next one counted.
    pub left: Option<usize>,
    pub arrived: bool,
}

/// A boss map's section.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct BossLine {
    pub name: String,
    pub channel: u8,
    /// (channel, "killed 12m ago", "due in 33m" / "up within 15m" / "surely up", its colour).
    pub timers: Vec<(u8, String, String, Tone)>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Tone {
    #[default]
    Plain,
    /// In its window.
    Soon,
    /// Past its window.
    Up,
}

/// What the card shows.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct GuideView {
    pub map: String,
    /// "Lv 32 · typical build": the level and where the stats come from.
    pub character: String,
    /// The job, named on its button.
    pub job: String,
    /// The level and job are set on the card (no Character Info reading): its buttons show.
    pub editable: bool,
    pub here: Option<MapLine>,
    pub better: Vec<MapLine>,
    /// What stands where the better maps go when there are none ("Rating the maps…").
    pub better_note: String,
    pub route: Option<RouteLine>,
    pub boss: Option<BossLine>,
    pub credit: String,
}

/// What a point of the card is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Hit {
    Close,
    LevelDown,
    LevelUp,
    Job,
    /// A better map: its route starts.
    Better(usize),
    StopRoute,
    ChannelDown,
    ChannelUp,
    Killed,
}

type Area = (f32, f32, f32, f32);

/// Where everything goes, from the view alone.
struct Layout {
    height: f32,
    character_y: f32,
    here_y: f32,
    better_y: f32,
    route_y: Option<f32>,
    boss_y: Option<f32>,
    buttons: Vec<(Hit, Area)>,
}

fn layout(view: &GuideView) -> Layout {
    let right = CARD_WIDTH - PAD;
    let mut buttons = vec![(Hit::Close, CLOSE)];
    let character_y = HEADER_H;
    if view.editable {
        let job = (right - JOB_W, character_y + 1.0, JOB_W, BUTTON_H);
        let up = (job.0 - 4.0 - SMALL_W, job.1, SMALL_W, BUTTON_H);
        let down = (up.0 - 4.0 - SMALL_W, job.1, SMALL_W, BUTTON_H);
        buttons.extend([(Hit::LevelDown, down), (Hit::LevelUp, up), (Hit::Job, job)]);
    }
    let here_y = character_y + ROW_H + SECTION_GAP + LABEL_H;
    let better_y = here_y + ROW_H + SECTION_GAP + LABEL_H;
    for i in 0..view.better.len() {
        buttons.push((Hit::Better(i), (PAD - 4.0, better_y + i as f32 * PICK_H, CARD_WIDTH - 2.0 * PAD + 8.0, PICK_H)));
    }
    let mut y = better_y + view.better.len().max(1) as f32 * PICK_H + SECTION_GAP;
    let route_y = view.route.as_ref().map(|_| {
        let top = y;
        buttons.push((Hit::StopRoute, (right - STOP_W, top + LABEL_H + ROW_H, STOP_W, BUTTON_H)));
        y += LABEL_H + 2.0 * ROW_H + SECTION_GAP;
        top
    });
    let boss_y = view.boss.as_ref().map(|boss| {
        let top = y;
        let killed = (right - KILLED_W, top, KILLED_W, BUTTON_H);
        let up = (killed.0 - 8.0 - SMALL_W, top, SMALL_W, BUTTON_H);
        let down = (up.0 - 34.0 - SMALL_W, top, SMALL_W, BUTTON_H);
        buttons.extend([(Hit::ChannelDown, down), (Hit::ChannelUp, up), (Hit::Killed, killed)]);
        y += ROW_H + boss.timers.len().clamp(1, TIMERS) as f32 * TIMER_H + SECTION_GAP;
        top
    });
    let height = y + if view.credit.is_empty() { 0.0 } else { CREDIT_H };
    Layout { height, character_y, here_y, better_y, route_y, boss_y, buttons }
}

/// What is at (x, y) in the card's design units (pixels from its corner / CARD_SCALE / UI scale).
pub fn hit(view: &GuideView, x: f32, y: f32) -> Option<Hit> {
    let inside = |&(bx, by, bw, bh): &Area| (bx..bx + bw).contains(&x) && (by..by + bh).contains(&y);
    layout(view).buttons.iter().find(|(_, area)| inside(area)).map(|(hit, _)| *hit)
}

/// The card, `hover` lit.
pub fn render_guide_card(fonts: &Fonts, view: &GuideView, hover: Option<Hit>, ui_scale: f32) -> RgbaImage {
    let at = layout(view);
    let mut cv = Canvas::new(fonts, CARD_WIDTH, at.height, theme::CARD_SCALE * ui_scale);
    cv.frame(at.height);
    let area = |hit: Hit| at.buttons.iter().find(|(h, _)| *h == hit).map(|(_, a)| *a);
    // The header: as the drops panel's.
    cv.circle(PAD + 3.5, 15.5, 3.5, theme::GOLD, None);
    cv.text(PAD + 13.0, 10.0, "MAP GUIDE", Ink::new(11.0, theme::TEXT_DIM).bold(), Anchor::LA);
    let map = if view.map.is_empty() { "Map not read yet" } else { &view.map };
    let name = fit_text(&cv, map, 12.0, true, CLOSE.0 - PAD - 4.0);
    cv.text(PAD, 27.0, &name, Ink::new(12.0, theme::TEXT).bold(), Anchor::LA);
    close(&mut cv, hover == Some(Hit::Close));

    let left_of = |hit: Hit| area(hit).map_or(CARD_WIDTH - PAD, |a| a.0 - 6.0);
    let character = fit_text(&cv, &view.character, 10.0, false, left_of(Hit::LevelDown) - PAD);
    cv.text(PAD, at.character_y + ROW_H / 2.0, &character, Ink::new(10.0, theme::TEXT_DIM), Anchor::LM);
    for (hit, label) in [(Hit::LevelDown, "\u{2212}"), (Hit::LevelUp, "+"), (Hit::Job, view.job.as_str())] {
        if let Some(a) = area(hit) {
            button(&mut cv, a, label, hover == Some(hit));
        }
    }

    label(&mut cv, at.here_y - LABEL_H, "THIS MAP \u{00b7} EXP AN HOUR");
    match &view.here {
        Some(line) => here_line(&mut cv, at.here_y, line),
        None => faint(&mut cv, at.here_y, "Nothing to train on here"),
    }

    label(&mut cv, at.better_y - LABEL_H, "BETTER MAPS \u{00b7} CLICK ONE FOR THE WAY");
    if view.better.is_empty() {
        faint(&mut cv, at.better_y + 1.0, &view.better_note);
    }
    for (i, line) in view.better.iter().enumerate() {
        let lit = hover == Some(Hit::Better(i));
        if lit && let Some(a) = area(Hit::Better(i)) {
            cv.rounded(a, 4.0, Some(LIT), None);
        }
        map_line(&mut cv, at.better_y + i as f32 * PICK_H + 1.0, line, lit);
    }

    if let (Some(route), Some(y)) = (&view.route, at.route_y) {
        cv.divider(y - SECTION_GAP / 2.0, PAD);
        let title = fit_text(&cv, &format!("ROUTE TO {}", route.to.to_uppercase()), 9.0, true, CARD_WIDTH - 2.0 * PAD);
        label(&mut cv, y + 2.0, &title);
        let ink = if route.arrived { Ink::new(11.0, theme::UP).bold() } else { Ink::new(11.0, theme::GOLD).bold() };
        let next = fit_text(&cv, &route.next, 11.0, true, CARD_WIDTH - 2.0 * PAD);
        cv.text(PAD, y + LABEL_H + ROW_H / 2.0, &next, ink, Anchor::LM);
        let left = match route.left {
            Some(1) => "Next map is the last".to_string(),
            Some(n) => format!("{n} maps to go"),
            None => String::new(),
        };
        cv.text(PAD, y + LABEL_H + ROW_H * 1.5, &left, Ink::new(10.0, theme::TEXT_FAINT), Anchor::LM);
        if let Some(a) = area(Hit::StopRoute) {
            button(&mut cv, a, if route.arrived { "Done" } else { "Stop" }, hover == Some(Hit::StopRoute));
        }
    }

    if let (Some(boss), Some(y)) = (&view.boss, at.boss_y) {
        cv.divider(y - SECTION_GAP / 2.0, PAD);
        let down = area(Hit::ChannelDown).unwrap_or_default();
        let name = fit_text(&cv, &boss.name.to_uppercase(), 10.0, true, down.0 - PAD - 4.0);
        cv.text(PAD, y + BUTTON_H / 2.0, &name, Ink::new(10.0, theme::ORANGE).bold(), Anchor::LM);
        button(&mut cv, down, "<", hover == Some(Hit::ChannelDown));
        let channel = format!("Ch {}", boss.channel);
        let mid = down.0 + SMALL_W + 17.0 - cv.measure(&channel, 10.0, true) / 2.0;
        cv.text(mid, y + BUTTON_H / 2.0, &channel, Ink::new(10.0, theme::TEXT).bold(), Anchor::LM);
        for (hit, text) in [(Hit::ChannelUp, ">"), (Hit::Killed, "Killed now")] {
            if let Some(a) = area(hit) {
                button(&mut cv, a, text, hover == Some(hit));
            }
        }
        if boss.timers.is_empty() {
            faint(&mut cv, y + ROW_H, "No kill seen on any channel yet");
        }
        for (i, (channel, since, due, tone)) in boss.timers.iter().take(TIMERS).enumerate() {
            let row = y + ROW_H + i as f32 * TIMER_H + TIMER_H / 2.0;
            let mine = *channel == boss.channel;
            let ink = Ink::new(10.0, if mine { theme::TEXT } else { theme::TEXT_DIM });
            let width = cv.text(PAD, row, &format!("Ch {channel}"), if mine { ink.bold() } else { ink }, Anchor::LM);
            cv.text(PAD + width.max(32.0) + 4.0, row, since, Ink::new(10.0, theme::TEXT_FAINT), Anchor::LM);
            let colour = match tone {
                Tone::Plain => theme::TEXT_DIM,
                Tone::Soon => theme::GOLD,
                Tone::Up => theme::UP,
            };
            cv.text(CARD_WIDTH - PAD, row, due, Ink::new(10.0, colour).bold(), Anchor::RM);
        }
    }

    if !view.credit.is_empty() {
        let line = fit_text(&cv, &view.credit, 9.0, false, CARD_WIDTH - 2.0 * PAD);
        cv.text(PAD, at.height - CREDIT_H + 1.0, &line, Ink::new(9.0, theme::TEXT_FAINT), Anchor::LA);
    }
    RgbaImage::from_canvas(&cv)
}

fn label(cv: &mut Canvas<'_>, y: f32, text: &str) {
    cv.text(PAD, y, text, Ink::new(9.0, theme::TEXT_FAINT).bold(), Anchor::LA);
}

fn faint(cv: &mut Canvas<'_>, y: f32, text: &str) {
    let text = fit_text(cv, text, 10.0, false, CARD_WIDTH - 2.0 * PAD);
    cv.text(PAD, y + ROW_H / 2.0, &text, Ink::new(10.0, theme::TEXT_FAINT), Anchor::LM);
}

/// "≈6.1k/h" (estimated) or "6.1k/h yours" in gold.
fn exp_text(line: &MapLine) -> (String, Rgba) {
    if line.measured {
        (format!("{} yours", line.exp), theme::GOLD)
    } else {
        (format!("\u{2248}{}", line.exp), theme::TEXT)
    }
}

/// The map being played: its EXP an hour big on the left (the header names it), the drops' value on the right.
fn here_line(cv: &mut Canvas<'_>, y: f32, line: &MapLine) {
    let (exp, colour) = exp_text(line);
    cv.text(PAD, y + ROW_H / 2.0, &exp, Ink::new(12.0, colour).bold(), Anchor::LM);
    if let Some(drops) = &line.drops {
        cv.text(CARD_WIDTH - PAD, y + ROW_H / 2.0, drops, Ink::new(10.0, theme::TEXT_DIM), Anchor::RM);
    }
}

/// A better map's name on the left, its EXP an hour (gold when it is the player's own) on the right, and under it
/// how far it is and the drops' value.
fn map_line(cv: &mut Canvas<'_>, y: f32, line: &MapLine, lit: bool) {
    let mid = y + ROW_H / 2.0;
    let right = CARD_WIDTH - PAD;
    let (exp, colour) = exp_text(line);
    let exp_w = cv.text(right, mid - 3.0, &exp, Ink::new(10.0, colour).bold(), Anchor::RM);
    let mut note = line.drops.clone().unwrap_or_default();
    if let Some(steps) = line.steps {
        let way = if steps == 1 { "next map".to_string() } else { format!("{steps} maps away") };
        note = if note.is_empty() { way } else { format!("{way} \u{00b7} {note}") };
    }
    if !note.is_empty() {
        let note = fit_text(cv, &note, 8.5, false, right - PAD);
        cv.text(right, mid + 6.0, &note, Ink::new(8.5, theme::TEXT_FAINT), Anchor::RM);
    }
    let ink = Ink::new(10.5, if lit { theme::TEXT } else { theme::TEXT_DIM }).bold();
    let name = fit_text(cv, &line.name, 10.5, true, right - exp_w - 8.0 - PAD);
    cv.text(PAD, mid - 3.0, &name, ink, Anchor::LM);
}

fn button(cv: &mut Canvas<'_>, (x, y, w, h): Area, text: &str, lit: bool) {
    let (fill, edge, ink) =
        if lit { (LIT, theme::TEXT, theme::TEXT) } else { (theme::CHIP_FILL, theme::CHIP_EDGE, theme::TEXT_DIM) };
    cv.rounded((x, y, w, h), 4.0, Some(fill), Some(edge));
    let left = x + (w - cv.measure(text, 9.5, true)) / 2.0;
    cv.text(left, y + h / 2.0, text, Ink::new(9.5, ink).bold(), Anchor::LM);
}

fn close(cv: &mut Canvas<'_>, lit: bool) {
    let (x, y, w, h) = CLOSE;
    let (fill, edge) = if lit { (LIT, theme::TEXT) } else { (theme::CHIP_FILL, theme::CHIP_EDGE) };
    cv.rounded((x, y, w, h), 4.0, Some(fill), Some(edge));
    let (cx, cy, arm) = (x + w / 2.0, y + h / 2.0, 3.5);
    let ink = if lit { theme::TEXT } else { theme::TEXT_DIM };
    cv.polyline(&[(cx - arm, cy - arm), (cx + arm, cy + arm)], ink, 1.5);
    cv.polyline(&[(cx - arm, cy + arm), (cx + arm, cy - arm)], ink, 1.5);
}

/// A sample view: the README's picture and `render_cards`.
pub fn sample() -> GuideView {
    let line = |name: &str, exp: &str, measured, drops: Option<&str>, steps| MapLine {
        name: name.into(),
        exp: exp.into(),
        measured,
        drops: drops.map(String::from),
        steps,
    };
    GuideView {
        map: "Henesys Hunting Ground I".into(),
        character: "Lv 18 \u{00b7} typical build".into(),
        job: "Bowman".into(),
        editable: true,
        here: Some(line("Henesys Hunting Ground I", "6.1k/h", true, Some("drops 12k/h"), None)),
        better: vec![
            line("Henesys Hunting Ground II", "9.8k/h", false, Some("drops 20k/h"), Some(1)),
            line("The Field East of Henesys", "8.7k/h", false, None, Some(2)),
            line("Mushroom Garden", "7.2k/h", false, None, Some(4)),
        ],
        better_note: String::new(),
        route: Some(RouteLine {
            to: "Henesys Hunting Ground II".into(),
            next: "Right portal \u{2192} Henesys Hunting Ground II".into(),
            left: Some(1),
            arrived: false,
        }),
        boss: None,
        credit: "Maps: maplestory.io \u{00b7} rates estimated".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn centre((x, y, w, h): Area) -> (f32, f32) {
        (x + w / 2.0, y + h / 2.0)
    }

    #[test]
    fn every_button_is_found_where_it_is_drawn() {
        let mut view = sample();
        view.boss = Some(BossLine { name: "Mano".into(), channel: 3, timers: Vec::new() });
        let at = layout(&view);
        for (wanted, area) in &at.buttons {
            let (x, y) = centre(*area);
            assert_eq!(hit(&view, x, y), Some(*wanted), "{wanted:?}");
        }
        let names: Vec<Hit> = at.buttons.iter().map(|(h, _)| *h).collect();
        for wanted in [Hit::Close, Hit::LevelUp, Hit::Job, Hit::Better(2), Hit::StopRoute, Hit::Killed, Hit::ChannelUp]
        {
            assert!(names.contains(&wanted), "{wanted:?}");
        }
        assert_eq!(hit(&view, 1.0, at.height - 1.0), None);
    }

    #[test]
    fn sections_come_and_go_with_the_view() {
        let mut view = sample();
        let full = layout(&view).height;
        view.route = None;
        view.editable = false;
        let at = layout(&view);
        assert!(at.height < full);
        assert!(!at.buttons.iter().any(|(h, _)| matches!(h, Hit::StopRoute | Hit::LevelUp)));
    }
}
