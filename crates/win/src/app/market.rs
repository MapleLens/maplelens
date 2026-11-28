//! The market badges beside a shop window's rows, and a new deal's pop-up (with a short sound), drawn from what the
//! shop thread's `MarketWatch` believed. Click-through like every card (rule 3), only while the game is in front and
//! inside its client (rule 5).

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::mpsc::Receiver;

use maplelens_core::geometry::Rect;
use maplelens_core::market::listings::deals::Deal;
use maplelens_core::market::listings::verdict::Judgement;
use maplelens_core::render::RgbaImage;
use maplelens_core::render::font::Fonts;
use maplelens_core::render::listing_badge::{place_badge, render_badge, render_deal};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Diagnostics::Debug::MessageBeep;
use windows::Win32::UI::WindowsAndMessaging::MB_ICONASTERISK;

use super::App;
use crate::game;
use crate::layered::LayeredWindow;
use crate::market::{MarketUpdate, SharedSettings};

/// A deal's card stays this long, then the next one waiting takes its place.
const DEAL_SHOWN_S: f64 = 6.0;
/// The deal card's margin from the client's top-right corner, at UI scale 1.
const DEAL_MARGIN: f32 = 12.0;

/// The badges drawn last: for which rows, at which scale, in which client, and the picture with its place.
type Drawn = (Vec<(Rect, Judgement)>, u32, Rect, Option<(Arc<RgbaImage>, (i32, i32))>);

pub(super) struct MarketUi {
    events: Receiver<MarketUpdate>,
    settings: SharedSettings,
    page: Option<(isize, Vec<(Rect, Judgement)>)>,
    badges: LayeredWindow,
    drawn: Option<Drawn>,
    deal_window: LayeredWindow,
    deals: VecDeque<Deal>,
    /// The deal on screen, its card, and until when.
    showing: Option<(Arc<RgbaImage>, f64)>,
}

impl MarketUi {
    pub(super) fn new(events: Receiver<MarketUpdate>, settings: SharedSettings) -> windows::core::Result<Self> {
        Ok(Self {
            events,
            settings,
            page: None,
            badges: LayeredWindow::new()?,
            drawn: None,
            deal_window: LayeredWindow::new()?,
            deals: VecDeque::new(),
            showing: None,
        })
    }

    /// The player changed the settings: the shop and relay threads read them from here.
    pub(super) fn configure(&self, settings: &maplelens_core::market::listings::settings::MarketSettings) {
        *self.settings.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = settings.clone();
    }

    fn hide(&mut self) {
        self.badges.hide();
        self.deal_window.hide();
        self.showing = None;
    }
}

/// Every row's badge in one picture spanning the rows (one window, not one a row), and where it goes; None when no
/// badge fits inside the client.
fn compose(fonts: &Fonts, rows: &[(Rect, Judgement)], scale: f32, client: Rect) -> Option<(RgbaImage, (i32, i32))> {
    let placed: Vec<(RgbaImage, (i32, i32))> = rows
        .iter()
        .filter_map(|(row, judged)| {
            let badge = render_badge(fonts, judged, scale);
            let row = Rect::new(client.x + row.x, client.y + row.y, row.w, row.h);
            let at = place_badge(row, (badge.width as i32, badge.height as i32), scale, client)?;
            Some((badge, at))
        })
        .collect();
    let x0 = placed.iter().map(|(_, (x, _))| *x).min()?;
    let y0 = placed.iter().map(|(_, (_, y))| *y).min()?;
    let x1 = placed.iter().map(|(b, (x, _))| x + b.width as i32).max()?;
    let y1 = placed.iter().map(|(b, (_, y))| y + b.height as i32).max()?;
    let (width, height) = ((x1 - x0) as usize, (y1 - y0) as usize);
    let mut image = RgbaImage { width, height, data: vec![0; width * height * 4] };
    for (badge, (x, y)) in &placed {
        let (dx, dy) = ((x - x0) as usize, (y - y0) as usize);
        for row in 0..badge.height {
            let from = row * badge.width * 4;
            let to = ((dy + row) * width + dx) * 4;
            image.data[to..to + badge.width * 4].copy_from_slice(&badge.data[from..from + badge.width * 4]);
        }
    }
    Some((image, (x0, y0)))
}

impl App {
    pub(super) fn follow_market(&mut self) {
        let market = &mut self.market;
        while let Ok(update) = market.events.try_recv() {
            match update {
                MarketUpdate::Page { hwnd, rows } => market.page = Some((hwnd, rows)),
                MarketUpdate::NoPage => market.page = None,
                MarketUpdate::Deal(deal) => market.deals.push_back(deal),
            }
        }
        let settings = self.settings.market.clone();
        let Some((hwnd, rows)) = market.page.clone().filter(|_| self.settings.overlay_enabled) else {
            market.badges.hide();
            market.drawn = None;
            return self.follow_deals(None);
        };
        let window = HWND(hwnd as *mut _);
        let client =
            (game::is_alive(window) && game::is_foreground(window)).then(|| game::client_rect(window)).flatten();
        let Some(client) = client else {
            market.hide();
            return;
        };
        let scale = (self.ui.of(client) * 100.0).round() / 100.0;
        if !settings.badges {
            market.badges.hide();
        } else {
            let stale = market
                .drawn
                .as_ref()
                .is_none_or(|(drawn, bits, at, _)| *drawn != rows || *bits != scale.to_bits() || *at != client);
            if stale {
                let picture = compose(&self.fonts, &rows, scale, client).map(|(image, at)| (Arc::new(image), at));
                market.badges.hide();
                market.drawn = Some((rows, scale.to_bits(), client, picture));
            }
            match market.drawn.as_ref().and_then(|(_, _, _, picture)| picture.clone()) {
                Some((image, (x, y))) if !market.badges.visible() => market.badges.set_image(&image, x, y),
                Some(_) => {}
                None => market.badges.hide(),
            }
        }
        self.follow_deals(Some(client));
    }

    /// The deal pop-up at the client's top-right, one at a time, with a short sound when the player wants it.
    fn follow_deals(&mut self, client: Option<Rect>) {
        let now = self.now();
        let client = client.or_else(|| {
            let hwnd = HWND(self.shop.hwnd as *mut _);
            (!hwnd.0.is_null() && game::is_alive(hwnd) && game::is_foreground(hwnd))
                .then(|| game::client_rect(hwnd))
                .flatten()
        });
        let market = &mut self.market;
        if market.showing.as_ref().is_some_and(|(_, until)| now >= *until) {
            market.showing = None;
            market.deal_window.hide();
        }
        let Some(client) = client.filter(|_| self.settings.overlay_enabled) else {
            market.deal_window.hide();
            return;
        };
        if market.showing.is_none()
            && let Some(deal) = market.deals.pop_front()
        {
            let scale = (maplelens_core::geometry::card_scale(client, self.ui.of(client)) * 100.0).round() / 100.0;
            let card = Arc::new(render_deal(&self.fonts, &deal, scale));
            market.showing = Some((card, now + DEAL_SHOWN_S));
            if self.settings.market.deal_sound {
                // SAFETY: plays the system's "asterisk" sound; no pointers are involved.
                let _ = unsafe { MessageBeep(MB_ICONASTERISK) };
            }
            market.deal_window.hide();
        }
        let Some((card, _)) = market.showing.clone() else { return };
        let margin = (DEAL_MARGIN * self.ui.of(client)).round() as i32;
        let (w, h) = (card.width as i32, card.height as i32);
        let (x, y) = (client.right() - w - margin, client.y + margin);
        if !maplelens_core::placement::fits_inside(x, y, (w, h), client) {
            return market.deal_window.hide();
        }
        if !market.deal_window.visible() {
            market.deal_window.set_image(&card, x, y);
        }
    }
}
