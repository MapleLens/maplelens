//! Other players' shops: what each listing row offers, judged against the price list (pure).
//!
//! The shop watcher hands a look at a shop window over as a `PageRead` (each row's text as read, its place on
//! screen); `follow::ListingFollower` believes a page once two looks agree (the game draws its pointer into the
//! frame) and turns its rows into `Listing`s. Everything after that works on believed pages only:
//! - `verdict`: a listing against the price list (great deal .. overpriced, sold, check stats, NPC flip), or, in the
//!   player's own shop, priced low / fair / high;
//! - `deals`: the good deals kept in `deals.json`, and whether a later look saw them sold or gone;
//! - `alerts`: the player's starred items and the price that sets them off;
//! - `equip`: equipment judged by its stats against the item's average roll;
//! - `shared`: the listings relay (`listings.maple.observer`): what is uploaded, and the shared figures read back.

pub mod alerts;
pub mod deals;
pub mod equip;
pub mod follow;
pub mod parse;
pub mod settings;
pub mod shared;
pub mod verdict;

use crate::geometry::Rect;

/// One row of a shop window, once two looks agreed on it.
#[derive(Clone, Debug, PartialEq)]
pub struct Listing {
    /// Its place on the page as shown, 0 the top row.
    pub row: usize,
    /// As the catalog names it, else as read.
    pub name: String,
    /// The game's item id, when the catalog knows the item (by name or by icon).
    pub item_id: Option<u64>,
    /// What one bundle costs, as the row shows it.
    pub price: u64,
    /// Items in one bundle (1 for most rows).
    pub per_bundle: u64,
    /// Bundles still for sale (a sold-out row keeps what it had).
    pub bundles: u64,
    /// Greyed out: sold.
    pub sold: bool,
    /// The row's stat lines, once its tooltip was read (equipment only).
    pub stats: Option<equip::Stats>,
    /// Where the row is drawn, in client pixels (where its badge goes).
    pub area: Rect,
}

impl Listing {
    /// Mesos for one item.
    pub fn each(&self) -> f64 {
        self.price as f64 / self.per_bundle.max(1) as f64
    }

    /// Items listed in all.
    pub fn quantity(&self) -> u64 {
        self.bundles * self.per_bundle.max(1)
    }

    /// The same offer as `other`, wherever on the page (a scroll moves rows; their offers stay).
    pub fn same_offer(&self, other: &Self) -> bool {
        self.name == other.name
            && self.price == other.price
            && self.per_bundle == other.per_bundle
            && self.bundles == other.bundles
            && self.sold == other.sold
    }
}

/// A shop window as believed: whose it is and what it shows.
#[derive(Clone, Debug, PartialEq)]
pub struct ShopPage {
    /// The shop's title as read (the sign over the window).
    pub title: String,
    /// The owner as read, when it was.
    pub owner: Option<String>,
    /// The player's own store (badges then say priced low / fair / high, and nothing is logged).
    pub own: bool,
    /// Channel and Free Market room, when known.
    pub channel: Option<u32>,
    pub room: Option<u32>,
    /// The rows shown, top first.
    pub listings: Vec<Listing>,
    /// Every row of the shop is on the page (no scroll bar, or it spans the track): what is missing is gone.
    pub complete: bool,
}

impl ShopPage {
    /// The shop's key: the first 16 hex digits of SHA-256 over its title and owner as read. The relay gets only this,
    /// never the title or a name, and the deals log tells shops apart by it.
    pub fn key(&self) -> String {
        shop_key(&self.title, self.owner.as_deref())
    }
}

/// Prefixed to what the shop key hashes: a hash of a guessable title and name alone could be looked up in a table
/// made for it; this one would need a table made for MapleLens.
const SHOP_KEY_SALT: &str = "maplelens-shop-key-v1";

/// `ShopPage::key` of a title and owner.
pub fn shop_key(title: &str, owner: Option<&str>) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(format!("{SHOP_KEY_SALT}\n{title}\n{}", owner.unwrap_or_default()).as_bytes());
    digest.iter().take(8).map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A listing as a test writes it: one item a bundle, row 0.
    pub fn listing(name: &str, item_id: Option<u64>, price: u64, bundles: u64) -> Listing {
        Listing {
            row: 0,
            name: name.into(),
            item_id,
            price,
            per_bundle: 1,
            bundles,
            sold: false,
            stats: None,
            area: Rect::new(100, 100, 300, 30),
        }
    }

    #[test]
    fn each_and_quantity_count_bundles() {
        let arrows = Listing { per_bundle: 1000, price: 20_000, bundles: 3, ..listing("Arrow for Bow", None, 0, 0) };
        assert_eq!((arrows.each(), arrows.quantity()), (20.0, 3000));
    }

    #[test]
    fn shop_keys_are_short_hashes_of_title_and_owner() {
        let key = shop_key("Cheap pots", Some("ShopOwner"));
        assert_eq!(key.len(), 16);
        assert!(key.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
        assert_ne!(key, shop_key("Cheap pots", None));
        assert_ne!(key, shop_key("Cheap pots!", Some("ShopOwner")));
    }
}
