//! The market badges' work, on the shop thread: a shop window's listing pages are followed (`ListingFollower`),
//! judged against the price list, good deals kept in deals.json and popped up, starred items' alerts sent through the
//! notifier, and the listings queued for the relay. The relay's requests go on a thread of their own (`relay`), and
//! the badges are drawn by the app (`app::market`).

use std::collections::HashMap;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use maplelens_core::geometry::Rect;
use maplelens_core::market::catalog::Catalog;
use maplelens_core::market::listings::alerts::Alerts;
use maplelens_core::market::listings::deals::{Deal, DealsLog};
use maplelens_core::market::listings::follow::{ListingFollower, PageRead};
use maplelens_core::market::listings::settings::MarketSettings;
use maplelens_core::market::listings::shared::{self, SharedPrices, Uploads};
use maplelens_core::market::listings::verdict::{Judgement, Market, judge};
use maplelens_core::notify::Notification;

use crate::notify::Notifier;
use crate::{net, paths};

/// The relay thread wakes this often to send what is due.
const RELAY_TICK: Duration = Duration::from_secs(5);
const TIMEOUT_S: u64 = 10;

/// What the app draws: the badges of the page believed now (rows in client pixels), or a deal to pop up.
#[derive(Clone, Debug, PartialEq)]
pub enum MarketUpdate {
    Page { hwnd: isize, rows: Vec<(Rect, Judgement)> },
    NoPage,
    Deal(Deal),
}

/// The market settings, written by the app when the player changes them and read by the shop and relay threads.
pub type SharedSettings = Arc<Mutex<MarketSettings>>;

fn lock<T>(shared: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

fn deals_file() -> std::path::PathBuf {
    paths::data_dir().join("deals.json")
}

fn alerts_file() -> std::path::PathBuf {
    paths::data_dir().join("alerts.json")
}

/// What the shop and relay threads share about the relay.
#[derive(Default)]
struct Relay {
    uploads: Uploads,
    prices: SharedPrices,
    /// A shop's listings were seen this run: before that nothing is asked of the relay (a player who never visits a
    /// shop never makes a request).
    wanted: bool,
}

pub struct MarketWatch {
    follower: ListingFollower,
    catalog: Arc<Catalog>,
    settings: SharedSettings,
    deals: DealsLog,
    alerts: Arc<Mutex<Alerts>>,
    relay: Arc<Mutex<Relay>>,
    ui: Option<Sender<MarketUpdate>>,
    notifier: Option<Notifier>,
    /// A page's badges are on screen (the app was told).
    showing: bool,
}

impl MarketWatch {
    pub fn new(
        catalog: Arc<Catalog>,
        settings: SharedSettings,
        ui: Option<Sender<MarketUpdate>>,
        notifier: Option<Notifier>,
    ) -> Self {
        let deals = DealsLog::from_json(&std::fs::read_to_string(deals_file()).unwrap_or_default());
        let alerts = Alerts::from_json(&std::fs::read_to_string(alerts_file()).unwrap_or_default());
        let watch = Self {
            follower: ListingFollower::default(),
            catalog,
            settings,
            deals,
            alerts: Arc::new(Mutex::new(alerts)),
            relay: Arc::default(),
            ui,
            notifier,
            showing: false,
        };
        let (relay, settings, alerts, notifier) =
            (watch.relay.clone(), watch.settings.clone(), watch.alerts.clone(), watch.notifier.clone());
        let spawned = std::thread::Builder::new()
            .name("listings-relay".into())
            .spawn(move || run_relay(relay, settings, alerts, notifier));
        if let Err(error) = spawned {
            crate::warn!("listings relay unavailable: {error}");
        }
        watch
    }

    /// One look's page read (None: no shop window, or its rows unreadable), from the game window `hwnd`.
    pub fn look(&mut self, read: Option<PageRead>, hwnd: isize) {
        let changed = {
            let catalog = Some(self.catalog.as_ref());
            self.follower.update(read, catalog);
            self.follower.changed()
        };
        let Some(page) = self.follower.page().cloned() else {
            if std::mem::take(&mut self.showing) {
                self.tell(MarketUpdate::NoPage);
            }
            return;
        };
        if !changed {
            return;
        }
        let settings = *lock(&self.settings);
        let now = paths::now_unix();
        let prices = {
            let mut relay = lock(&self.relay);
            relay.wanted = true;
            if settings.share_listings {
                relay.uploads.add(&page, now);
            }
            relay.prices.items.clone()
        };
        let judged: Vec<_> = page
            .listings
            .iter()
            .map(|listing| {
                let item = listing
                    .item_id
                    .and_then(|id| self.catalog.by_id(id))
                    .or_else(|| self.catalog.lookup(&listing.name));
                let shared = listing.item_id.and_then(|id| prices.get(&id));
                let market = Market { item: item.as_deref(), shared, roll_worth: None };
                (listing.clone(), judge(listing, &market, page.own))
            })
            .collect();
        if settings.badges {
            self.showing = true;
            self.tell(MarketUpdate::Page { hwnd, rows: judged.iter().map(|(l, j)| (l.area, *j)).collect() });
        }
        if page.own {
            return; // the player's own store: badges only, nothing logged or told
        }
        let new = self.deals.record(&page, &judged, &settings.rules(), now);
        if let Err(error) = paths::write_atomic(&deals_file(), self.deals.to_json().as_bytes()) {
            crate::warn!("deals.json not saved: {error}");
        }
        for deal in new {
            crate::info!(
                "market: a deal ({:.0}% under, {:.0} mesos profit)",
                deal.under.unwrap_or(0.0) * 100.0,
                deal.profit
            );
            if settings.deal_popups {
                self.tell(MarketUpdate::Deal(deal));
            }
        }
        let hits = lock(&self.alerts).check_page(&page);
        if let Some(notifier) = &self.notifier {
            notifier.send(hits.into_iter().map(Notification::PriceAlert).collect());
        }
    }

    fn tell(&self, update: MarketUpdate) {
        if let Some(ui) = &self.ui {
            let _ = ui.send(update);
        }
    }
}

/// This install's random id for the relay, made once.
fn install_id() -> Option<String> {
    let path = paths::data_dir().join("install_id");
    if let Ok(text) = std::fs::read_to_string(&path)
        && let Some(id) = shared::valid_install(&text)
    {
        return Some(id.to_string());
    }
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).ok()?;
    let id = shared::install_from_bytes(bytes);
    paths::write_atomic(&path, id.as_bytes()).ok()?;
    Some(id)
}

fn run_relay(
    relay: Arc<Mutex<Relay>>,
    settings: SharedSettings,
    alerts: Arc<Mutex<Alerts>>,
    notifier: Option<Notifier>,
) {
    let mut install: Option<String> = None;
    let mut prices_at: Option<f64> = None;
    let mut failures: HashMap<&'static str, u32> = HashMap::new();
    loop {
        std::thread::sleep(RELAY_TICK);
        let now = paths::now_unix();
        if !lock(&settings).share_listings {
            continue;
        }
        if !lock(&relay).wanted {
            continue;
        }
        if install.is_none() {
            install = install_id();
        }
        let Some(id) = install.as_deref() else { continue };
        let body = lock(&relay).uploads.due(id, now);
        if let Some(body) = body {
            // No Origin header: the relay's CORS is the site's; the app is not a page.
            let answer = net::agent(TIMEOUT_S)
                .post(&shared::upload_url())
                .header("Content-Type", "application/json")
                .send(body.as_str());
            if let Ok(response) = &answer
                && response.status() == 429
            {
                let wait = response
                    .headers()
                    .get("Retry-After")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| v.trim().parse::<f64>().ok())
                    .unwrap_or(shared::UPLOAD_GAP_S);
                lock(&relay).uploads.hold(wait, now);
            }
            report(&mut failures, "upload", answer.map(|r| r.status().as_u16()));
        }
        if prices_at.is_none_or(|at| now - at >= shared::PRICES_EVERY_S) {
            prices_at = Some(now);
            match net::agent(TIMEOUT_S).get(&shared::prices_url()).call() {
                Ok(mut response) if response.status() == 200 => {
                    let text = response.body_mut().read_to_string().unwrap_or_default();
                    if let Some(prices) = shared::parse_prices(&text) {
                        let hits = lock(&alerts).check_shared(&prices);
                        if let Some(notifier) = &notifier {
                            notifier.send(hits.into_iter().map(Notification::PriceAlert).collect());
                        }
                        lock(&relay).prices = prices;
                    }
                    report(&mut failures, "prices", Ok(200));
                }
                answer => report(&mut failures, "prices", answer.map(|r| r.status().as_u16())),
            }
        }
    }
}

/// Logs a request's failure once per run of failures (the relay may not be up: one line, not one a minute).
fn report(failures: &mut HashMap<&'static str, u32>, what: &'static str, answer: Result<u16, ureq::Error>) {
    let count = failures.entry(what).or_default();
    match answer {
        Ok(200..=299) => *count = 0,
        Ok(status) => {
            if *count == 0 {
                crate::info!("listings relay: {what} answered HTTP {status}");
            }
            *count += 1;
        }
        Err(error) => {
            if *count == 0 {
                crate::info!("listings relay: {what} failed ({error})");
            }
            *count += 1;
        }
    }
}
