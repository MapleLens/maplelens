//! The listings relay (`listings.maple.observer`, a Cloudflare Worker): the listings players' copies read are
//! uploaded, and what all of them saw comes back as figures MesoWatch lacks (the cheapest listed now, sales counts,
//! equipment by roll). MesoWatch's prices stay the primary source.
//!
//! What leaves the computer is only what a listing row shows: the item's id, the price each, the quantity, sold or
//! not, channel and room when known, when it was seen, an equip's stats, and the shop as a 16-digit hash of its title
//! and owner (`ShopPage::key`). Never a name, the title itself, or anything about the player; the install is a random
//! id made once. Behind the `share_listings` setting (on by default); the platform sends the requests.

use std::collections::{HashMap, HashSet};

use serde_json::{Value, json};

use super::ShopPage;
use super::equip::Stats;

pub const RELAY_URL: &str = "https://listings.maple.observer";
/// The relay takes this many listings a request at most...
pub const MAX_PER_REQUEST: usize = 200;
/// ...and one request a minute per install.
pub const UPLOAD_GAP_S: f64 = 60.0;
/// It caches `/v1/prices` for 10 minutes: asking more often brings nothing new.
pub const PRICES_EVERY_S: f64 = 600.0;
/// An equipment item's price points change slowly; once an hour an item is plenty.
pub const EQUIP_EVERY_S: f64 = 3600.0;
/// What the relay accepts (`relay/listings`): anything outside drops the listing there, so it is not sent.
const ITEM_IDS: std::ops::RangeInclusive<u64> = 1_000_000..=5_999_999;
const EQUIP_IDS: std::ops::RangeInclusive<u64> = 1_000_000..=1_999_999;
const PRICES: std::ops::RangeInclusive<u64> = 1..=2_147_483_647;
const QUANTITIES: std::ops::RangeInclusive<u64> = 1..=32_767;
const CHANNELS: std::ops::RangeInclusive<u32> = 1..=40;
const ROOMS: std::ops::RangeInclusive<u32> = 1..=99;
const STAT_VALUES: std::ops::RangeInclusive<i64> = -999..=9999;
const STAT_KEYS: [&str; 16] = [
    "STR", "DEX", "INT", "LUK", "HP", "MP", "WATK", "MATK", "WDEF", "MDEF", "ACC", "AVOID", "SPEED", "JUMP", "SLOTS",
    "HANDS",
];
/// The relay takes listings seen in the last 24 hours: older ones still queued are dropped (a margin for the send).
const MAX_AGE_S: f64 = 23.0 * 3600.0;
/// Offers kept as already sent, so a shop looked at for an hour is uploaded once (oldest forgotten first).
const SENT_KEPT: usize = 20_000;

/// The shared figures for one item, each.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SharedPrice {
    pub median: f64,
    pub p25: f64,
    pub p75: f64,
    /// Listings seen.
    pub listed: u64,
    /// Seen sold in the last 7 days.
    pub sold7d: u64,
    pub cheapest: Option<Cheapest>,
}

/// The cheapest listing seen now, and where.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cheapest {
    pub price: f64,
    pub channel: Option<u32>,
    pub room: Option<u32>,
    pub seen: f64,
}

/// `GET /v1/prices`: the figures by item id, and when the relay made them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SharedPrices {
    pub updated: f64,
    pub items: HashMap<u64, SharedPrice>,
}

/// A 32-digit lowercase hex install id, or None.
pub fn valid_install(id: &str) -> Option<&str> {
    let id = id.trim();
    (id.len() == 32 && id.chars().all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))).then_some(id)
}

/// 16 random bytes as the install id.
pub fn install_from_bytes(bytes: [u8; 16]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn small(v: &Value) -> Option<u32> {
    v.as_u64().and_then(|n| u32::try_from(n).ok())
}

/// Reads `GET /v1/prices`; items it cannot read are left out, an answer that is not the format is None.
pub fn parse_prices(text: &str) -> Option<SharedPrices> {
    let raw: Value = serde_json::from_str(text).ok()?;
    let items = raw.get("items")?.as_object()?;
    let num = |v: &Value, key: &str| v.get(key).and_then(Value::as_f64);
    let parsed = items
        .iter()
        .filter_map(|(id, v)| {
            let cheapest = v.get("cheapest").filter(|c| c.is_object()).and_then(|c| {
                Some(Cheapest {
                    price: num(c, "price")?,
                    channel: c.get("channel").and_then(small),
                    room: c.get("room").and_then(small),
                    seen: num(c, "seen").unwrap_or(0.0),
                })
            });
            let price = SharedPrice {
                median: num(v, "median")?,
                p25: num(v, "p25").unwrap_or(0.0),
                p75: num(v, "p75").unwrap_or(0.0),
                listed: num(v, "listed").unwrap_or(0.0) as u64,
                sold7d: num(v, "sold7d").unwrap_or(0.0) as u64,
                cheapest,
            };
            Some((id.parse().ok()?, price))
        })
        .collect();
    Some(SharedPrices { updated: num(&raw, "updated").unwrap_or(0.0), items: parsed })
}

/// One equipment listing seen by someone: its stats and price each.
#[derive(Clone, Debug, PartialEq)]
pub struct EquipPoint {
    pub stats: Stats,
    pub price: f64,
    pub seen: f64,
}

/// Reads `GET /v1/equip/<id>`.
pub fn parse_equip(text: &str) -> Option<Vec<EquipPoint>> {
    let raw: Value = serde_json::from_str(text).ok()?;
    let points = raw.get("points")?.as_array()?;
    Some(
        points
            .iter()
            .filter_map(|p| {
                let stats = p.get("stats")?.as_object()?;
                Some(EquipPoint {
                    stats: stats.iter().filter_map(|(k, v)| Some((k.clone(), v.as_i64()?))).collect(),
                    price: p.get("price")?.as_f64()?,
                    seen: p.get("seen").and_then(Value::as_f64).unwrap_or(0.0),
                })
            })
            .collect(),
    )
}

pub fn equip_url(item_id: u64) -> String {
    format!("{RELAY_URL}/v1/equip/{item_id}")
}

pub fn prices_url() -> String {
    format!("{RELAY_URL}/v1/prices")
}

pub fn upload_url() -> String {
    format!("{RELAY_URL}/v1/listings")
}

/// What is waiting to be uploaded, sent at most one request a minute.
#[derive(Debug, Default)]
pub struct Uploads {
    pending: Vec<Value>,
    sent: HashSet<String>,
    sent_order: Vec<String>,
    last_sent: Option<f64>,
    /// The relay said to wait until then (429 with Retry-After).
    hold_until: Option<f64>,
}

/// Stats the relay takes: equipment only, known keys, values in range; none left is null.
fn sendable_stats(item: u64, stats: Option<&Stats>) -> Option<Stats> {
    let kept: Stats = stats?
        .iter()
        .filter(|(k, v)| STAT_KEYS.contains(&k.as_str()) && STAT_VALUES.contains(v))
        .map(|(k, v)| (k.clone(), *v))
        .collect();
    (EQUIP_IDS.contains(&item) && !kept.is_empty()).then_some(kept)
}

impl Uploads {
    /// The page's listings, once each: an offer already sent (same shop, item, price, quantity and sold) is not sent
    /// again. Only rows whose item is known go: the relay keys by the game's id. The player's own store is not sent.
    pub fn add(&mut self, page: &ShopPage, now: f64) {
        if page.own {
            return;
        }
        let shop = page.key();
        for listing in &page.listings {
            let Some(item) = listing.item_id.filter(|id| ITEM_IDS.contains(id)) else { continue };
            let (price, quantity) = (listing.each().round() as u64, listing.quantity());
            if !PRICES.contains(&price) || !QUANTITIES.contains(&quantity) {
                continue;
            }
            let stats = sendable_stats(item, listing.stats.as_ref());
            let key = format!("{shop}:{item}:{price}:{quantity}:{}:{stats:?}", listing.sold);
            if !self.sent.insert(key.clone()) {
                continue;
            }
            self.sent_order.push(key);
            if self.sent_order.len() > SENT_KEPT {
                let old = self.sent_order.remove(0);
                self.sent.remove(&old);
            }
            self.pending.push(json!({
                "item": item,
                "price": price,
                "qty": quantity,
                "sold": listing.sold,
                "channel": page.channel.filter(|c| CHANNELS.contains(c)),
                "room": page.room.filter(|r| ROOMS.contains(r)),
                "shop": shop,
                "seen": now.floor() as u64,
                "stats": stats,
            }));
        }
    }

    /// The body of the request to send now, if one is due (taken out of the queue: a failed request is not retried,
    /// the listings are seen again on the next look at the shop).
    pub fn due(&mut self, install: &str, now: f64) -> Option<String> {
        let waiting =
            self.last_sent.is_some_and(|t| now - t < UPLOAD_GAP_S) || self.hold_until.is_some_and(|t| now < t);
        self.pending.retain(|l| l["seen"].as_f64().is_some_and(|seen| now - seen <= MAX_AGE_S));
        if self.pending.is_empty() || waiting {
            return None;
        }
        let install = valid_install(install)?;
        let take = self.pending.len().min(MAX_PER_REQUEST);
        let listings: Vec<Value> = self.pending.drain(..take).collect();
        self.last_sent = Some(now);
        Some(json!({ "v": 1, "install": install, "listings": listings }).to_string())
    }

    /// The relay answered 429: nothing more until `retry_after` seconds from now.
    pub fn hold(&mut self, retry_after: f64, now: f64) {
        self.hold_until = Some(now + retry_after.clamp(0.0, 3600.0));
    }

    pub fn pending(&self) -> usize {
        self.pending.len()
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::listing;
    use super::*;

    const INSTALL: &str = "0123456789abcdef0123456789abcdef";

    fn page(own: bool) -> ShopPage {
        let mut arrows = listing("Arrow for Bow", Some(2_060_000), 20_000, 3);
        arrows.per_bundle = 1000;
        ShopPage {
            title: "ShopOwner's arrows".into(),
            owner: Some("ShopOwner".into()),
            own,
            channel: Some(3),
            room: None,
            listings: vec![arrows, listing("Unknown thing", None, 5, 1)],
            complete: true,
        }
    }

    #[test]
    fn uploads_carry_no_names_and_are_paced() {
        let mut uploads = Uploads::default();
        uploads.add(&page(false), 1000.5);
        uploads.add(&page(false), 1001.0);
        assert_eq!(uploads.pending(), 1, "an offer goes once; an unknown item not at all");
        let body = uploads.due(INSTALL, 1002.0).unwrap();
        assert!(!body.contains("ShopOwner"), "{body}");
        let sent: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(sent["v"], 1);
        assert_eq!(sent["install"], INSTALL);
        let first = &sent["listings"][0];
        assert_eq!(
            (first["item"].as_u64(), first["price"].as_u64(), first["qty"].as_u64()),
            (Some(2_060_000), Some(20), Some(3000))
        );
        assert_eq!(first["shop"], page(false).key());
        assert_eq!(
            (first["channel"].as_u64(), first["room"].is_null(), first["seen"].as_u64()),
            (Some(3), true, Some(1000))
        );
        assert!(first["stats"].is_null());
        let mut sold = page(false);
        sold.listings[0].sold = true;
        uploads.add(&sold, 1010.0);
        assert_eq!(uploads.due(INSTALL, 1030.0), None, "a minute between requests");
        assert!(uploads.due(INSTALL, 1062.0).is_some());
    }

    #[test]
    fn only_what_the_relay_accepts_is_sent() {
        let mut uploads = Uploads::default();
        let mut shop = page(false);
        let mut gloves = listing("Work Gloves", Some(1_082_002), 30_000, 1);
        gloves.stats = Some([("STR".to_string(), 2), ("SHINY".to_string(), 1)].into());
        let mut pot = listing("Red Potion", Some(2_000_000), 50, 1);
        pot.stats = Some([("STR".to_string(), 2)].into());
        let mut bare = listing("Blue Hat", Some(1_002_000), 100, 1);
        bare.stats = Some(Stats::new());
        let huge = listing("x", Some(4_000_000), 10, 40_000);
        let not_an_item = listing("y", Some(9_000_000), 10, 1);
        shop.listings = vec![gloves, pot, bare, huge, not_an_item];
        shop.channel = Some(77);
        uploads.add(&shop, 1000.0);
        let sent: Value = serde_json::from_str(&uploads.due(INSTALL, 1000.0).unwrap()).unwrap();
        let listings = sent["listings"].as_array().unwrap();
        assert_eq!(listings.len(), 3, "too many items and an id out of range are left out");
        assert_eq!(listings[0]["stats"], json!({"STR": 2}), "unknown keys dropped");
        assert!(listings[1]["stats"].is_null(), "stats only on equipment");
        assert!(listings[2]["stats"].is_null(), "no stats is null");
        assert!(listings[0]["channel"].is_null(), "a channel out of range is unknown");
    }

    #[test]
    fn a_429_holds_and_stale_listings_are_dropped() {
        let mut uploads = Uploads::default();
        uploads.add(&page(false), 0.0);
        uploads.hold(120.0, 0.0);
        assert_eq!(uploads.due(INSTALL, 60.0), None);
        assert!(uploads.due(INSTALL, 121.0).is_some());
        let mut uploads = Uploads::default();
        uploads.add(&page(false), 0.0);
        assert_eq!(uploads.due(INSTALL, 24.0 * 3600.0), None, "a day old: the relay would drop it");
        assert_eq!(uploads.pending(), 0);
    }

    #[test]
    fn the_own_store_and_a_bad_install_send_nothing() {
        let mut uploads = Uploads::default();
        uploads.add(&page(true), 0.0);
        assert_eq!(uploads.pending(), 0);
        uploads.add(&page(false), 0.0);
        assert_eq!(uploads.due("not-an-id", 100.0), None);
    }

    #[test]
    fn a_request_holds_two_hundred_listings_at_most() {
        let mut uploads = Uploads::default();
        let mut big = page(false);
        big.listings = (0..250).map(|i| listing("x", Some(4_000_000 + i), 10, 1)).collect();
        uploads.add(&big, 0.0);
        let body: Value = serde_json::from_str(&uploads.due(INSTALL, 0.0).unwrap()).unwrap();
        assert_eq!(body["listings"].as_array().unwrap().len(), MAX_PER_REQUEST);
        assert_eq!(uploads.pending(), 50);
    }

    #[test]
    fn prices_and_equip_points_are_read() {
        let text = r#"{"updated":1764300000,"items":{
            "2000000":{"median":48,"p25":40,"p75":55,"listed":120,"sold7d":900,"cheapest":{"price":30,"channel":4,"room":null,"seen":1764299000}},
            "4000000":{"median":10,"listed":2,"cheapest":null},
            "nope":{"median":1}, "4000001":{"p25":3}}}"#;
        let prices = parse_prices(text).unwrap();
        assert_eq!(prices.updated, 1_764_300_000.0);
        assert_eq!(prices.items.len(), 2);
        let red = &prices.items[&2_000_000];
        assert_eq!((red.median, red.listed, red.sold7d), (48.0, 120, 900));
        assert_eq!(red.cheapest.as_ref().map(|c| (c.price, c.channel, c.room)), Some((30.0, Some(4), None)));
        assert_eq!(prices.items[&4_000_000].cheapest, None);
        assert_eq!(parse_prices("[]"), None);

        let equip = parse_equip(r#"{"points":[{"stats":{"STR":5,"WATK":45},"price":1200000,"seen":1},{"bad":1}]}"#);
        let equip = equip.unwrap();
        assert_eq!(equip.len(), 1);
        assert_eq!((equip[0].stats["WATK"], equip[0].price), (45, 1_200_000.0));
    }

    #[test]
    fn install_ids_are_32_hex_digits() {
        assert_eq!(install_from_bytes([0xab; 16]).len(), 32);
        assert!(valid_install(&install_from_bytes([7; 16])).is_some());
        assert!(valid_install("0123456789ABCDEF0123456789ABCDEF").is_none());
        assert!(valid_install("123").is_none());
    }
}
