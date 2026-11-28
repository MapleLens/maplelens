//! A listing against what the item goes for: the word on its badge and how far from the price it is.
//!
//! The price is MesoWatch's (`Item::price`, the primary source); the shared listings' median stands in where it has
//! none, and an equipment roll's worth (`equip`) where the stats were read. NPC prices come with MesoWatch's item
//! (`Item::npc`): a listing under what an NPC pays is money for nothing, an "NPC flip".

use super::Listing;
use super::shared::SharedPrice;
use crate::market::models::Item;

/// 30% or more under the price: a great deal.
pub const GREAT_UNDER: f64 = 0.30;
/// 12% under: a good deal. Prices within a few percent of the median are what the market is; MesoWatch's quartiles
/// sit about 10-20% either side of it on items that trade daily.
pub const GOOD_UNDER: f64 = 0.12;
/// Up to 15% over: still fair.
pub const FAIR_OVER: f64 = 0.15;
/// More than 50% over: overpriced.
pub const OVERPRICED_OVER: f64 = 0.50;
/// Shared figures from fewer listings than this are a hint, not a price: no "great" or "overpriced" on them.
const SHARED_TRUSTED_LISTED: u64 = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Verdict {
    GreatDeal,
    GoodDeal,
    Fair,
    AboveMarket,
    Overpriced,
    /// The row is greyed out.
    Sold,
    /// Equipment: its worth depends on its roll, which its tooltip shows.
    CheckStats,
    /// Cheaper than an NPC pays for it.
    NpcFlip,
    /// Nothing to compare with.
    NoPrice,
    // The player's own store.
    PricedLow,
    PricedFair,
    PricedHigh,
}

impl Verdict {
    /// The badge's word.
    pub fn word(self) -> &'static str {
        match self {
            Self::GreatDeal => "Great deal",
            Self::GoodDeal => "Good deal",
            Self::Fair => "Fair",
            Self::AboveMarket => "Above market",
            Self::Overpriced => "Overpriced",
            Self::Sold => "Sold",
            Self::CheckStats => "Check stats",
            Self::NpcFlip => "NPC flip",
            Self::NoPrice => "No price",
            Self::PricedLow => "Priced low",
            Self::PricedFair => "Priced fair",
            Self::PricedHigh => "Priced high",
        }
    }

    /// Worth keeping in the deals log (and a pop-up).
    pub fn is_deal(self) -> bool {
        matches!(self, Self::GreatDeal | Self::GoodDeal | Self::NpcFlip)
    }
}

/// What a listing is judged against.
#[derive(Clone, Copy, Debug, Default)]
pub struct Market<'a> {
    /// MesoWatch's item.
    pub item: Option<&'a Item>,
    /// The shared listings' figures for it.
    pub shared: Option<&'a SharedPrice>,
    /// An equipment roll's worth, each, once its stats were read (`equip::worth`).
    pub roll_worth: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Judgement {
    pub verdict: Verdict,
    /// How far the listing is from the price (-0.25 = 25% under), when there is one.
    pub off: Option<f64>,
    /// The price compared with, each (a set's price for items MesoWatch prices by the set).
    pub reference: Option<f64>,
    /// Mesos to be made buying the whole listing and selling it at the price (or to an NPC, for a flip).
    pub profit: Option<f64>,
}

/// The price a listing is compared with, each, and whether it is trusted enough for the strong words.
fn reference(market: &Market<'_>) -> Option<(f64, bool)> {
    if let Some(worth) = market.roll_worth.filter(|&w| w > 0.0) {
        return Some((worth, true));
    }
    if let Some(item) = market.item
        && let Some(price) = item.price.filter(|&p| p > 0.0)
    {
        return Some((price, !item.low_data));
    }
    let shared = market.shared?;
    (shared.median > 0.0).then_some((shared.median, shared.listed >= SHARED_TRUSTED_LISTED))
}

/// MesoWatch prices some items by the whole set (`unit_basis` "set"): their rows compare by the bundle.
fn by_set(market: &Market<'_>) -> bool {
    market.item.is_some_and(|i| i.unit_basis == "set")
}

/// The badge for `listing`. `own`: the player's own store, which is told whether it is priced low, fair or high.
pub fn judge(listing: &Listing, market: &Market<'_>, own: bool) -> Judgement {
    let set = by_set(market);
    let (asked, count) =
        if set { (listing.price as f64, listing.bundles as f64) } else { (listing.each(), listing.quantity() as f64) };
    let found = reference(market);
    let off = found.map(|(price, _)| asked / price - 1.0);
    let profit = found.map(|(price, _)| (price - asked) * count);
    let judgement = |verdict| Judgement { verdict, off, reference: found.map(|(p, _)| p), profit };
    let equip = market.item.is_some_and(Item::is_equip) || listing.stats.is_some();
    if listing.sold {
        return judgement(Verdict::Sold);
    }
    if equip && market.roll_worth.is_none() && !own {
        return Judgement { verdict: Verdict::CheckStats, off: None, reference: None, profit: None };
    }
    let npc = market.item.and_then(|i| i.npc.as_ref()).and_then(|n| n.sell).filter(|&s| s > 0.0);
    // Under what an NPC pays is sure money, whatever the market says; the profit is the NPC's, not a hoped-for sale.
    if !own
        && !set
        && let Some(sell) = npc.filter(|&sell| asked < sell)
    {
        let flip = (sell - asked) * count;
        return Judgement { verdict: Verdict::NpcFlip, off, reference: found.map(|(p, _)| p), profit: Some(flip) };
    }
    let Some((off, trusted)) = off.zip(found.map(|(_, t)| t)) else {
        return judgement(Verdict::NoPrice);
    };
    let verdict = if own {
        if off <= -GOOD_UNDER {
            Verdict::PricedLow
        } else if off > FAIR_OVER {
            Verdict::PricedHigh
        } else {
            Verdict::PricedFair
        }
    } else if off <= -GREAT_UNDER && trusted {
        Verdict::GreatDeal
    } else if off <= -GOOD_UNDER {
        Verdict::GoodDeal
    } else if off <= FAIR_OVER {
        Verdict::Fair
    } else if off <= OVERPRICED_OVER || !trusted {
        Verdict::AboveMarket
    } else {
        Verdict::Overpriced
    };
    judgement(verdict)
}

/// "-23%" / "+8%" / "at price": how far from the price, for the badge.
pub fn off_text(off: f64) -> String {
    let percent = (off * 100.0).round() as i64;
    if percent == 0 { "at price".into() } else { format!("{percent:+}%") }
}

#[cfg(test)]
mod tests {
    use super::super::tests::listing;
    use super::*;
    use crate::market::models::NpcShop;

    fn priced(price: f64) -> Item {
        Item { price: Some(price), item_id: "basil:04000000".into(), ..Item::named("Snail Shell") }
    }

    fn verdict(each: u64, item: &Item) -> Verdict {
        judge(&listing("Snail Shell", None, each, 10), &Market { item: Some(item), ..Market::default() }, false).verdict
    }

    #[test]
    fn words_follow_the_distance_from_the_price() {
        let item = priced(1000.0);
        assert_eq!(verdict(600, &item), Verdict::GreatDeal);
        assert_eq!(verdict(700, &item), Verdict::GreatDeal);
        assert_eq!(verdict(850, &item), Verdict::GoodDeal);
        assert_eq!(verdict(950, &item), Verdict::Fair);
        assert_eq!(verdict(1150, &item), Verdict::Fair);
        assert_eq!(verdict(1400, &item), Verdict::AboveMarket);
        assert_eq!(verdict(2000, &item), Verdict::Overpriced);
        let judged = judge(&listing("x", None, 750, 4), &Market { item: Some(&item), ..Market::default() }, false);
        assert_eq!(judged.profit, Some(1000.0));
        assert_eq!(off_text(judged.off.unwrap()), "-25%");
    }

    #[test]
    fn a_price_on_few_sales_never_says_great_or_overpriced() {
        let item = Item { low_data: true, ..priced(1000.0) };
        assert_eq!(verdict(500, &item), Verdict::GoodDeal);
        assert_eq!(verdict(3000, &item), Verdict::AboveMarket);
    }

    #[test]
    fn the_shared_median_stands_in_for_an_unpriced_item() {
        let shared = SharedPrice { median: 2000.0, listed: 3, ..SharedPrice::default() };
        let market = Market { shared: Some(&shared), ..Market::default() };
        let judged = judge(&listing("x", None, 1000, 1), &market, false);
        assert_eq!(judged.verdict, Verdict::GoodDeal, "3 listings: a hint, not a great deal");
        let many = SharedPrice { listed: 40, ..shared };
        let market = Market { shared: Some(&many), ..Market::default() };
        assert_eq!(judge(&listing("x", None, 1000, 1), &market, false).verdict, Verdict::GreatDeal);
        assert_eq!(judge(&listing("x", None, 1000, 1), &Market::default(), false).verdict, Verdict::NoPrice);
    }

    #[test]
    fn sold_rows_and_equipment_without_stats_say_so() {
        let item = priced(1000.0);
        let sold = Listing { sold: true, ..listing("x", None, 10, 1) };
        assert_eq!(judge(&sold, &Market { item: Some(&item), ..Market::default() }, false).verdict, Verdict::Sold);
        let hat = Item { item_id: "basil:01002000".into(), ..priced(50_000.0) };
        let market = Market { item: Some(&hat), ..Market::default() };
        assert_eq!(judge(&listing("hat", None, 10, 1), &market, false).verdict, Verdict::CheckStats);
        let read = Market { roll_worth: Some(80_000.0), ..market };
        assert_eq!(judge(&listing("hat", None, 50_000, 1), &read, false).verdict, Verdict::GreatDeal);
    }

    #[test]
    fn under_what_an_npc_pays_is_a_flip() {
        let npc = NpcShop { buy: None, sell: Some(500.0), shop: None, sellers: 0 };
        let item = Item { npc: Some(npc), ..priced(520.0) };
        let judged = judge(&listing("x", None, 300, 10), &Market { item: Some(&item), ..Market::default() }, false);
        assert_eq!(judged.verdict, Verdict::NpcFlip);
        assert_eq!(judged.profit, Some(2000.0));
        // Above the NPC's price it is judged on the market.
        assert_eq!(verdict(510, &item), Verdict::Fair);
    }

    #[test]
    fn the_own_store_is_told_low_fair_or_high() {
        let item = priced(1000.0);
        let own = |each| judge(&listing("x", None, each, 1), &Market { item: Some(&item), ..Market::default() }, true);
        assert_eq!(own(500).verdict, Verdict::PricedLow);
        assert_eq!(own(1000).verdict, Verdict::PricedFair);
        assert_eq!(own(1300).verdict, Verdict::PricedHigh);
        assert!(!own(500).verdict.is_deal());
    }

    #[test]
    fn set_priced_items_compare_by_the_bundle() {
        let item = Item { unit_basis: "set".into(), ..priced(10_000.0) };
        let bundle = Listing { per_bundle: 100, ..listing("x", None, 8_000, 2) };
        let judged = judge(&bundle, &Market { item: Some(&item), ..Market::default() }, false);
        assert_eq!((judged.verdict, judged.profit), (Verdict::GoodDeal, Some(4_000.0)));
    }
}
