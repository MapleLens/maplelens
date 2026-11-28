//! A shop row's text, as read, made into a `Listing`: the price and quantity parsed, the item snapped to the
//! catalog (by its icon when that was told, else by name).

use super::Listing;
use crate::geometry::Rect;
use crate::market::catalog::Catalog;

/// What one look read off one row. Text is the shop fonts' reading (`shop::text`): '?' where a letter was not known.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RowRead {
    /// The item's name.
    pub name: String,
    /// The bundle's price ("1,250,000").
    pub price: String,
    /// The quantity column: bundles, or bundles and their size ("5", "x5", "5 x 100", "100 per bundle x 5").
    pub quantity: String,
    /// The row is drawn greyed out (sold out).
    pub greyed: bool,
    /// The item, when its icon was told (`vision::item_icon`).
    pub icon: Option<u64>,
    /// Where the row is, in client pixels.
    pub area: Rect,
}

/// A price as the game prints it: digits grouped by commas (or dots, or spaces), maybe with "mesos" after. A '?' in
/// a digit, a group that is not three digits, or nothing at all is no price: a wrong price is worse than none.
pub fn mesos(text: &str) -> Option<u64> {
    let text = text.trim();
    let text = text.strip_suffix("mesos").or_else(|| text.strip_suffix("meso")).unwrap_or(text).trim();
    if text.is_empty() || !text.chars().all(|c| c.is_ascii_digit() || matches!(c, ',' | '.' | ' ')) {
        return None;
    }
    let groups: Vec<&str> = text.split([',', '.', ' ']).collect();
    let grouped = groups.len() > 1;
    let (first, rest) = groups.split_first()?;
    let well_grouped = !first.is_empty() && first.len() <= 3 && rest.iter().all(|g| g.len() == 3);
    if grouped && !well_grouped {
        return None;
    }
    groups.concat().parse().ok().filter(|&m: &u64| m > 0)
}

/// A count ("5", "x5", "×5", "5 ea").
fn count(text: &str) -> Option<u64> {
    let text = text.trim().trim_start_matches(['x', 'X', '×']).trim();
    let text = text.strip_suffix("ea").unwrap_or(text).trim();
    mesos(text)
}

/// (bundles, items a bundle) off the quantity column: "5" is five bundles of one; "5 x 100" and "100 per bundle x 5"
/// say both (the bundle's size is the side with "per bundle", else the second number).
pub fn quantity(text: &str) -> Option<(u64, u64)> {
    let lower = text.to_lowercase();
    if let Some((size, bundles)) = lower.split_once("per bundle") {
        return Some((count(bundles)?, count(size)?));
    }
    match lower.split_once(['x', '×']) {
        Some((left, right)) if !left.trim().is_empty() => Some((count(left)?, count(right)?)),
        _ => Some((count(&lower)?, 1)),
    }
}

/// The listing a row's read makes, `row` its place on the page; None when its price or quantity cannot be read.
/// The item is named by its icon first (exact), else by the name read when the catalog knows it, else as read.
pub fn listing(read: &RowRead, row: usize, catalog: Option<&Catalog>) -> Option<Listing> {
    let price = mesos(&read.price)?;
    let (bundles, per_bundle) = quantity(&read.quantity)?;
    let known = catalog.and_then(|c| read.icon.and_then(|id| c.by_id(id)).or_else(|| c.lookup(&read.name)));
    let name = known.as_ref().map_or_else(|| read.name.trim().to_string(), |item| item.name.clone());
    if name.is_empty() {
        return None;
    }
    Some(Listing {
        row,
        name,
        item_id: known.and_then(|item| item.game_id()).or(read.icon),
        price,
        per_bundle,
        bundles,
        sold: read.greyed,
        stats: None,
        area: read.area,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::market::models::Item;

    #[test]
    fn prices_read_as_printed() {
        assert_eq!(mesos("1,250,000"), Some(1_250_000));
        assert_eq!(mesos("999"), Some(999));
        assert_eq!(mesos("12.000.000 mesos"), Some(12_000_000));
        assert_eq!(mesos(" 45 000 "), Some(45_000));
        assert_eq!(mesos("1250000"), Some(1_250_000));
    }

    #[test]
    fn a_doubtful_price_is_no_price() {
        for bad in ["", "1,2?0,000", "12,50,000", "1,2500", ",250", "0", "free", "1,250,000,"] {
            assert_eq!(mesos(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn quantities_say_bundles_and_their_size() {
        assert_eq!(quantity("5"), Some((5, 1)));
        assert_eq!(quantity("x5"), Some((5, 1)));
        assert_eq!(quantity("5 x 100"), Some((5, 100)));
        assert_eq!(quantity("100 per bundle x 5"), Some((5, 100)));
        assert_eq!(quantity("1,000"), Some((1000, 1)));
        assert_eq!(quantity("?"), None);
    }

    fn catalog() -> Catalog {
        let item = |name: &str, id: &str| Item { item_id: id.into(), ..Item::named(name) };
        Catalog::new([item("Red Potion", "basil:02000000"), item("Steely Throwing-Knives", "basil:02070005")], None)
    }

    #[test]
    fn rows_snap_to_the_catalog_by_icon_then_name() {
        let read =
            RowRead { name: "Red Pot?on".into(), price: "50".into(), quantity: "x 200".into(), ..RowRead::default() };
        let got = listing(&read, 2, Some(&catalog())).unwrap();
        assert_eq!(
            (got.name.as_str(), got.item_id, got.price, got.bundles, got.row),
            ("Red Potion", Some(2_000_000), 50, 200, 2)
        );
        // The icon wins over a name that reads like something else.
        let by_icon = RowRead { icon: Some(2_070_005), name: "Red Potion".into(), ..read.clone() };
        assert_eq!(listing(&by_icon, 0, Some(&catalog())).unwrap().name, "Steely Throwing-Knives");
        // Unknown names stay as read, without an id.
        let unknown = RowRead { name: " Mystery ".into(), ..read.clone() };
        assert_eq!(listing(&unknown, 0, Some(&catalog())).map(|l| (l.name, l.item_id)), Some(("Mystery".into(), None)));
        assert_eq!(listing(&RowRead { price: "5?".into(), ..read }, 0, None), None);
    }
}
