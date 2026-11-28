//! The good deals seen in other players' shops, kept on this computer (`deals.json` in the data folder): what, for
//! how much, the profit, where, when, and whether a later look at that shop saw it sold or gone.

use serde::{Deserialize, Serialize};

use super::verdict::{Judgement, Verdict};
use super::{Listing, ShopPage};

/// The log keeps this many deals, newest kept.
const MAX_DEALS: usize = 500;

/// When a listing counts as a deal (settings).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DealRules {
    /// Mesos to be made on the whole listing, at least.
    pub min_profit: f64,
    /// Under the price by at least this share (0.15 = 15%). NPC flips need only the profit.
    pub min_under: f64,
}

impl Default for DealRules {
    fn default() -> Self {
        Self { min_profit: 10_000.0, min_under: 0.15 }
    }
}

impl DealRules {
    pub fn passes(&self, judged: &Judgement) -> bool {
        let profit = judged.profit.unwrap_or(0.0);
        let under = -judged.off.unwrap_or(0.0);
        judged.verdict.is_deal()
            && profit >= self.min_profit
            && (judged.verdict == Verdict::NpcFlip || under >= self.min_under)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    /// Still listed when last seen.
    #[default]
    Listed,
    /// A later look saw its row greyed out.
    Sold,
    /// A later look at the whole shop did not find it.
    Gone,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Deal {
    pub item: String,
    pub item_id: Option<u64>,
    /// Mesos a bundle, as listed, and each.
    pub price: u64,
    pub each: f64,
    pub quantity: u64,
    /// The price compared with, each, and how far under it the listing was (0.2 = 20% under).
    pub reference: Option<f64>,
    pub under: Option<f64>,
    pub profit: f64,
    pub npc_flip: bool,
    /// The shop's title as read, and its key (`ShopPage::key`).
    pub shop: String,
    pub shop_key: String,
    pub channel: Option<u32>,
    pub room: Option<u32>,
    /// Unix seconds.
    pub seen: f64,
    pub last_seen: f64,
    #[serde(default)]
    pub outcome: Outcome,
    /// When the outcome was seen.
    #[serde(default)]
    pub outcome_at: Option<f64>,
}

impl Deal {
    fn is(&self, shop_key: &str, listing: &Listing) -> bool {
        self.shop_key == shop_key && self.item == listing.name && self.price == listing.price
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DealsLog {
    deals: Vec<Deal>,
}

impl DealsLog {
    /// An unreadable file is an empty log (it is rewritten on the next deal).
    pub fn from_json(text: &str) -> Self {
        Self { deals: serde_json::from_str(text).unwrap_or_default() }
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(&self.deals).unwrap_or_else(|_| "[]".into())
    }

    /// Oldest first.
    pub fn deals(&self) -> &[Deal] {
        &self.deals
    }

    /// A believed page with each listing's judgement: the new deals (to pop up), after noting what became of the
    /// deals seen in this shop before. The player's own store is never logged.
    pub fn record(
        &mut self,
        page: &ShopPage,
        judged: &[(Listing, Judgement)],
        rules: &DealRules,
        now: f64,
    ) -> Vec<Deal> {
        if page.own {
            return Vec::new();
        }
        let key = page.key();
        self.note_outcomes(&key, page, now);
        let mut new = Vec::new();
        for (listing, judgement) in judged {
            if listing.sold || !rules.passes(judgement) {
                continue;
            }
            if let Some(known) = self.deals.iter_mut().find(|d| d.is(&key, listing) && d.outcome == Outcome::Listed) {
                known.last_seen = now;
                known.quantity = listing.quantity();
                continue;
            }
            let deal = Deal {
                item: listing.name.clone(),
                item_id: listing.item_id,
                price: listing.price,
                each: listing.each(),
                quantity: listing.quantity(),
                reference: judgement.reference,
                under: judgement.off.map(|o| -o),
                profit: judgement.profit.unwrap_or(0.0),
                npc_flip: judgement.verdict == Verdict::NpcFlip,
                shop: page.title.clone(),
                shop_key: key.clone(),
                channel: page.channel,
                room: page.room,
                seen: now,
                last_seen: now,
                outcome: Outcome::Listed,
                outcome_at: None,
            };
            self.deals.push(deal.clone());
            new.push(deal);
        }
        if self.deals.len() > MAX_DEALS {
            let extra = self.deals.len() - MAX_DEALS;
            self.deals.drain(..extra);
        }
        new
    }

    /// Deals of this shop still listed: greyed now is sold; missing from a page that shows the whole shop is gone.
    fn note_outcomes(&mut self, key: &str, page: &ShopPage, now: f64) {
        for deal in self.deals.iter_mut().filter(|d| d.shop_key == key && d.outcome == Outcome::Listed) {
            let row = page.listings.iter().find(|l| deal.is(key, l));
            let outcome = match row {
                Some(listing) if listing.sold => Outcome::Sold,
                Some(_) => continue,
                None if page.complete => Outcome::Gone,
                None => continue,
            };
            deal.outcome = outcome;
            deal.outcome_at = Some(now);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::listing;
    use super::super::verdict::{Market, judge};
    use super::*;
    use crate::market::models::Item;

    fn page(listings: Vec<Listing>, complete: bool) -> ShopPage {
        ShopPage { title: "Pots".into(), owner: None, own: false, channel: None, room: None, listings, complete }
    }

    fn judged(page: &ShopPage, item: &Item) -> Vec<(Listing, Judgement)> {
        let market = Market { item: Some(item), ..Market::default() };
        page.listings.iter().map(|l| (l.clone(), judge(l, &market, page.own))).collect()
    }

    #[test]
    fn deals_are_logged_once_and_followed_to_sold_or_gone() {
        let item = Item { price: Some(1000.0), ..Item::named("Elixir") };
        let rules = DealRules::default();
        let mut log = DealsLog::default();
        let cheap = listing("Elixir", None, 700, 50);
        let shop = page(vec![cheap.clone(), listing("Elixir", None, 990, 5)], false);
        let new = log.record(&shop, &judged(&shop, &item), &rules, 100.0);
        assert_eq!(new.len(), 1, "the fair one is no deal");
        assert_eq!((new[0].profit, new[0].under), (15_000.0, Some(0.30000000000000004)));
        assert!(log.record(&shop, &judged(&shop, &item), &rules, 160.0).is_empty(), "seen again: not new");
        assert_eq!(log.deals()[0].last_seen, 160.0);

        let partial = page(vec![listing("Elixir", None, 990, 5)], false);
        log.record(&partial, &judged(&partial, &item), &rules, 200.0);
        assert_eq!(log.deals()[0].outcome, Outcome::Listed, "a scrolled page proves nothing");
        let whole = page(vec![listing("Elixir", None, 990, 5)], true);
        log.record(&whole, &judged(&whole, &item), &rules, 300.0);
        assert_eq!((log.deals()[0].outcome, log.deals()[0].outcome_at), (Outcome::Gone, Some(300.0)));

        let mut log = DealsLog::default();
        log.record(&shop, &judged(&shop, &item), &rules, 100.0);
        let sold = page(vec![Listing { sold: true, ..cheap }], false);
        log.record(&sold, &judged(&sold, &item), &rules, 400.0);
        assert_eq!(log.deals()[0].outcome, Outcome::Sold);
        let back = DealsLog::from_json(&log.to_json());
        assert_eq!(back, log);
    }

    #[test]
    fn small_profits_and_the_own_store_are_not_logged() {
        let item = Item { price: Some(100.0), ..Item::named("Red Potion") };
        let mut log = DealsLog::default();
        let shop = page(vec![listing("Red Potion", None, 50, 10)], true);
        assert!(log.record(&shop, &judged(&shop, &item), &DealRules::default(), 0.0).is_empty(), "500 mesos profit");
        let lenient = DealRules { min_profit: 100.0, min_under: 0.6 };
        assert!(log.record(&shop, &judged(&shop, &item), &lenient, 0.0).is_empty(), "50% under, 60% asked");
        let own = ShopPage { own: true, ..page(vec![listing("Red Potion", None, 1, 1000)], true) };
        assert!(log.record(&own, &judged(&own, &item), &DealRules::default(), 0.0).is_empty());
        assert_eq!(DealsLog::from_json("not json"), DealsLog::default());
    }
}
