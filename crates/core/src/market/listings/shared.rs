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
            let Some(item) = listing.item_id else { continue };
            let key = format!("{shop}:{item}:{}:{}:{}", listing.price, listing.quantity(), listing.sold);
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
                "price": listing.each().round() as u64,
                "qty": listing.quantity(),
                "sold": listing.sold,
                "channel": page.channel,
                "room": page.room,
                "shop": shop,
                "seen": now.floor() as u64,
                "stats": listing.stats,
            }));
        }
    }

    /// The body of the request to send now, if one is due (taken out of the queue: a failed request is not retried,
    /// the listings are seen again on the next look at the shop).
    pub fn due(&mut self, install: &str, now: f64) -> Option<String> {
        if self.pending.is_empty() || self.last_sent.is_some_and(|t| now - t < UPLOAD_GAP_S) {
            return None;
        }
        let install = valid_install(install)?;
        let take = self.pending.len().min(MAX_PER_REQUEST);
        let listings: Vec<Value> = self.pending.drain(..take).collect();
        self.last_sent = Some(now);
        Some(json!({ "v": 1, "install": install, "listings": listings }).to_string())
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
