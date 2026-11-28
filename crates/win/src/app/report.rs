//! The session report on the UI thread, and the buff chime.
//!
//! The report opens from the EXP strip's chart button (like the drops panel from its bag, and in the same place: one
//! of the two at a time) and shows the session going on, its ◀ ▶ paging through the ones before. A session ends a
//! minute after the last EXP, and the strip goes with it, so its button cannot offer the session just ended: that
//! one's report shows by itself, once, for `SHOW_S` (longer while the pointer is over it), and only after a session
//! worth one (`MIN_REPORT_S` of play). It is click-through like every card (rule 3; `pointer` reads the presses) and
//! only over the game (rule 5).

use std::sync::Arc;

use maplelens_core::geometry::{Point, Rect};
use maplelens_core::placement::{nearest_corner, place_in_corner, place_off_card};
use maplelens_core::render::training_report::{Report, ReportHit, hit, levels_in, render_report};
use maplelens_core::render::{RgbaImage, theme};
use maplelens_core::training::session::Session;
use windows::Win32::Foundation::HWND;

use super::App;
use super::training::MARGIN;
use crate::game;
use crate::layered::LayeredWindow;

/// A session shorter than this has no report of its own at its end.
const MIN_REPORT_S: f64 = 300.0;
/// The report of a session just ended shows this long (the pointer over it holds it).
const SHOW_S: f64 = 20.0;
/// Between the strip and the report, at the cards' scale 1.
const GAP: f32 = 6.0;

/// Which session the report shows.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Page {
    /// The one going on.
    Live,
    /// One of the history (its index, oldest first).
    Past(usize),
}

/// What the report was drawn from: the session, its page, the button under the pointer, the scale's bits.
type ReportKey = (Session, (usize, usize), bool, Option<ReportHit>, u32);

pub struct ReportUi {
    window: LayeredWindow,
    /// Open, on this page; until when, when it opened by itself.
    open: Option<(Page, Option<f64>)>,
    drawn: Option<(ReportKey, Arc<RgbaImage>)>,
    /// The start of the last session filed, to see the next one filed.
    filed: Option<f64>,
    /// The last buff end chimed for.
    chimed: u64,
    /// The scale the report was drawn at, for hit tests.
    scale: f32,
}

impl ReportUi {
    pub fn new() -> windows::core::Result<Self> {
        Ok(Self { window: LayeredWindow::new()?, open: None, drawn: None, filed: None, chimed: 0, scale: 1.0 })
    }

    pub fn hide(&mut self) {
        self.window.hide();
    }

    pub fn rect(&self) -> Option<Rect> {
        self.window.rect().filter(|_| self.window.visible())
    }

    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// The strip's button: open the report of the session going on, or close it.
    pub fn toggle(&mut self) {
        self.open = if self.open.is_some() { None } else { Some((Page::Live, None)) };
    }

    pub fn close(&mut self) {
        self.open = None;
    }

    /// The button under `cursor`, on the report as last drawn.
    pub fn hit_at(&self, cursor: Point) -> Option<ReportHit> {
        let rect = self.rect().filter(|r| r.contains(cursor))?;
        let factor = theme::CARD_SCALE * self.scale;
        hit((cursor.x - rect.x) as f32 / factor, (cursor.y - rect.y) as f32 / factor)
    }

    /// A press on `hit`: page, or close. `sessions` is how many the history holds.
    pub fn press(&mut self, hit: ReportHit, sessions: usize) {
        let Some((page, _)) = self.open else { return };
        // Paged by hand: it stays until closed.
        let page = match (hit, page) {
            (ReportHit::Close, _) => return self.close(),
            (ReportHit::Older, Page::Live) if sessions > 0 => Page::Past(sessions - 1),
            (ReportHit::Older, Page::Past(i)) if i > 0 => Page::Past(i - 1),
            (ReportHit::Newer, Page::Past(i)) if i + 1 < sessions => Page::Past(i + 1),
            (ReportHit::Newer, Page::Past(_)) => Page::Live,
            _ => page,
        };
        self.open = Some((page, None));
    }
}

/// The player's time zone, seconds ahead of UTC (daylight saving included).
fn utc_offset_s() -> f64 {
    use windows::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};
    let mut zone = TIME_ZONE_INFORMATION::default();
    // SAFETY: fills our own struct.
    let id = unsafe { GetTimeZoneInformation(&mut zone) };
    // 2 = TIME_ZONE_ID_DAYLIGHT; the bias is minutes behind UTC.
    let daylight = if id == 2 { zone.DaylightBias } else { zone.StandardBias };
    -f64::from(zone.Bias + daylight) * 60.0
}

/// A short system sound: a picked buff ended.
fn chime() {
    use windows::Win32::System::Diagnostics::Debug::MessageBeep;
    use windows::Win32::UI::WindowsAndMessaging::MB_ICONASTERISK;
    // SAFETY: plays a system sound; nothing is passed.
    if let Err(error) = unsafe { MessageBeep(MB_ICONASTERISK) } {
        crate::debug!("no chime: {error}");
    }
}

impl App {
    /// Runs after the strip is placed: the report beside it, and the chime.
    pub(super) fn follow_report(&mut self) {
        let Some((hwnd, training)) = self.training.clone() else { return self.report.hide() };
        if let Some(ended) = training.buff_ended.as_ref().filter(|e| e.seq > self.report.chimed) {
            self.report.chimed = ended.seq;
            crate::info!("buff ended: {}", ended.name);
            chime();
        }
        let now = crate::paths::now_unix();
        // A session filed: its report shows by itself, when it was worth one.
        let last = training.history.last();
        let filed = last.map(|s| s.started);
        if self.report.filed.is_some()
            && filed != self.report.filed
            && let Some(last) = last.filter(|s| s.active_s >= MIN_REPORT_S)
            && self.settings.training_card
        {
            crate::debug!("session filed ({:.0} s of play): its report shows", last.active_s);
            self.report.open = Some((Page::Past(training.history.len() - 1), Some(now + SHOW_S)));
            self.drops.close();
        }
        self.report.filed = filed;
        let hwnd = HWND(hwnd as *mut _);
        let client = (self.settings.overlay_enabled && game::is_alive(hwnd) && game::is_foreground(hwnd))
            .then(|| game::client_rect(hwnd))
            .flatten();
        let Some(client) = client else { return self.report.hide() };
        let pointed = game::cursor().zip(self.report.rect()).is_some_and(|(c, r)| r.contains(c));
        if let Some((_, Some(until))) = &mut self.report.open
            && pointed
        {
            *until = now + SHOW_S;
        }
        if self.report.open.is_some_and(|(_, until)| until.is_some_and(|until| now > until)) {
            self.report.open = None;
        }
        let strip = self.training_window.rect().filter(|_| self.training_window.visible());
        // Opened from the strip, it goes with the strip.
        if matches!(self.report.open, Some((Page::Live, _))) && strip.is_none() {
            self.report.open = None;
        }
        let Some((page, _)) = self.report.open else { return self.report.hide() };
        let sessions = training.history.len();
        let (session, number) = match page {
            Page::Live => (training.exp.session.clone(), sessions + 1),
            Page::Past(i) => match training.history.get(i) {
                Some(s) => (s.clone(), i + 1),
                None => return self.report.close(),
            },
        };
        let of = sessions + usize::from(strip.is_some());
        let scale = self.card_scale(client);
        self.report.scale = scale;
        let hover = game::cursor().and_then(|c| self.report.hit_at(c));
        let key: ReportKey = (session, (number, of.max(number)), page == Page::Live, hover, scale.to_bits());
        if self.report.drawn.as_ref().is_none_or(|(k, _)| *k != key) {
            let report = Report {
                session: &key.0,
                page: key.1,
                live: key.2,
                levels: levels_in(&training.levels, &key.0),
                hover,
                utc_offset_s: utc_offset_s(),
            };
            let image = render_report(&self.fonts, &report, theme::CARD_SCALE * scale);
            self.report.drawn = Some((key, Arc::new(image)));
            self.report.window.hide(); // shown below with the new picture
        }
        let Some((_, card)) = self.report.drawn.clone() else { return };
        let size = (card.width as i32, card.height as i32);
        let gap = (GAP * scale).round() as i32;
        let spot = match strip {
            Some(strip) => place_off_card(strip, size, nearest_corner(strip, client), gap, client),
            None => {
                let margin = (MARGIN * scale).round() as i32;
                place_in_corner(client, size, self.settings.training_corner, margin, None, training.minimap_right)
            }
        };
        let Some((x, y)) = spot else { return self.report.hide() };
        if self.report.window.visible() {
            self.report.window.move_to(x, y);
        } else {
            self.report.window.set_image(&card, x, y);
        }
    }
}
