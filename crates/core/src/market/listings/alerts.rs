//! Price alerts: the player stars an item and sets a price; a listing at or under it, in a shop the player looks at
//! or in the relay's cheapest, is told through the notification connectors (`notify`), once per offer.
//! Kept in `alerts.json` in the data folder.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use super::ShopPage;
use super::shared::SharedPrices;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Alert {
    /// The game's item id.
    pub item_id: u64,
    /// As the catalog names it (for the message).
    pub name: String,
    /// Mesos each, at most.
    pub at_most: u64,
}

/// A listing that sets an alert off.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AlertHit {
    pub item: String,
    pub item_id: u64,
    pub each: u64,
    pub at_most: u64,
    /// Items listed (unknown for the relay's cheapest).
    pub quantity: Option<u64>,
    /// The shop's title as read, when the player saw it.
    pub shop: Option<String>,
    pub channel: Option<u32>,
    pub room: Option<u32>,
    /// Seen by another player's copy (the relay's cheapest listed now).
    pub shared: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Alerts {
    list: Vec<Alert>,
    /// Offers already told.
    told: HashSet<String>,
}

impl Alerts {
    /// An unreadable file is no alerts.
    pub fn from_json(text: &str) -> Self {
        Self { list: serde_json::from_str(text).unwrap_or_default(), told: HashSet::new() }
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(&self.list).unwrap_or_else(|_| "[]".into())
    }

    pub fn list(&self) -> &[Alert] {
        &self.list
    }

    /// Star an item at a price (again: the new price).
    pub fn star(&mut self, item_id: u64, name: &str, at_most: u64) {
        self.list.retain(|a| a.item_id != item_id);
        self.list.push(Alert { item_id, name: name.into(), at_most });
    }

    pub fn unstar(&mut self, item_id: u64) {
        self.list.retain(|a| a.item_id != item_id);
    }

    fn alert(&self, item_id: u64) -> Option<&Alert> {
        self.list.iter().find(|a| a.item_id == item_id)
    }

    /// Listings on a believed page at or under their alert's price; each offer once.
    pub fn check_page(&mut self, page: &ShopPage) -> Vec<AlertHit> {
        if page.own {
            return Vec::new();
        }
        let shop = page.key();
        let mut hits = Vec::new();
        for listing in page.listings.iter().filter(|l| !l.sold) {
            let Some(id) = listing.item_id else { continue };
            let Some(alert) = self.alert(id).cloned() else { continue };
            let each = listing.each().round() as u64;
            if each > alert.at_most || !self.told.insert(format!("{shop}:{id}:{}", listing.price)) {
                continue;
            }
            hits.push(AlertHit {
                item: alert.name.clone(),
                item_id: id,
                each,
                at_most: alert.at_most,
                quantity: Some(listing.quantity()),
                shop: Some(page.title.clone()),
                channel: page.channel,
                room: page.room,
                shared: false,
            });
        }
        hits
    }

    /// The relay's cheapest listings at or under an alert's price; each once.
    pub fn check_shared(&mut self, prices: &SharedPrices) -> Vec<AlertHit> {
        let mut hits = Vec::new();
        for alert in &self.list {
            let Some(cheapest) = prices.items.get(&alert.item_id).and_then(|p| p.cheapest.as_ref()) else { continue };
            let each = cheapest.price.round() as u64;
            if each > alert.at_most || !self.told.insert(format!("relay:{}:{each}:{}", alert.item_id, cheapest.seen)) {
                continue;
            }
            hits.push(AlertHit {
                item: alert.name.clone(),
                item_id: alert.item_id,
                each,
                at_most: alert.at_most,
                quantity: None,
                shop: None,
                channel: cheapest.channel,
                room: cheapest.room,
                shared: true,
            });
        }
        hits
    }
}

#[cfg(test)]
mod tests {
    use super::super::shared::{Cheapest, SharedPrice};
    use super::super::tests::listing;
    use super::*;

    fn page(own: bool) -> ShopPage {
        let mut sold = listing("Ilbi Throwing-Stars", Some(2_070_006), 1_000_000, 1);
        sold.sold = true;
        ShopPage {
            title: "Stars".into(),
            owner: None,
            own,
            channel: Some(5),
            room: Some(12),
            listings: vec![listing("Ilbi Throwing-Stars", Some(2_070_006), 3_000_000, 1), sold],
            complete: true,
        }
    }

    #[test]
    fn a_listing_under_the_starred_price_is_told_once() {
        let mut alerts = Alerts::default();
        alerts.star(2_070_006, "Ilbi Throwing-Stars", 2_000_000);
        assert!(alerts.check_page(&page(false)).is_empty(), "3,000,000 is over; the sold one does not count");
        alerts.star(2_070_006, "Ilbi Throwing-Stars", 3_000_000);
        assert_eq!(alerts.list().len(), 1);
        let hits = alerts.check_page(&page(false));
        assert_eq!(hits.len(), 1);
        assert_eq!(
            (hits[0].each, hits[0].channel, hits[0].room, hits[0].shared),
            (3_000_000, Some(5), Some(12), false)
        );
        assert!(alerts.check_page(&page(false)).is_empty(), "told once");
        assert!(Alerts::from_json(&alerts.to_json()).check_page(&page(true)).is_empty(), "the own store is not told");
        alerts.unstar(2_070_006);
        assert!(alerts.list().is_empty());
    }

    #[test]
    fn the_relays_cheapest_sets_alerts_off_too() {
        let mut alerts = Alerts::from_json(r#"[{"item_id":2000005,"name":"Power Elixir","at_most":5000}]"#);
        let mut prices = SharedPrices::default();
        let cheapest = Cheapest { price: 4500.0, channel: Some(2), room: None, seen: 10.0 };
        prices
            .items
            .insert(2_000_005, SharedPrice { median: 6000.0, cheapest: Some(cheapest), ..SharedPrice::default() });
        let hits = alerts.check_shared(&prices);
        assert_eq!(hits.len(), 1);
        assert!(hits[0].shared && hits[0].shop.is_none());
        assert!(alerts.check_shared(&prices).is_empty());
    }
}
