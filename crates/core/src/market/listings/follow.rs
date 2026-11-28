//! Looks at a shop window in, a believed page out. A page counts once two looks in a row read it alike: the game
//! draws its pointer into the frame, and a row under it reads wrong for that look. While the page changes (the player
//! scrolls, a row sells) nothing is believed, so the badges hide and come back for the new rows.

use super::parse::{RowRead, listing};
use super::{Listing, ShopPage};
use crate::market::catalog::Catalog;

/// A row's place may move by this between two looks of the same page (the window is not dragged: the same pixels,
/// read at a fractional scale).
const ROW_JITTER: i32 = 2;

/// One look at a shop window: whose it is and every row read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PageRead {
    pub title: String,
    pub owner: Option<String>,
    /// The player's own store.
    pub own: bool,
    pub rows: Vec<RowRead>,
    /// Every row of the shop is on the page.
    pub complete: bool,
}

impl PageRead {
    /// The same page as `other`: same shop, every row read alike and where it was.
    fn agrees(&self, other: &Self) -> bool {
        let row_alike = |a: &RowRead, b: &RowRead| {
            a.name == b.name
                && a.price == b.price
                && a.quantity == b.quantity
                && a.greyed == b.greyed
                && a.icon == b.icon
                && (a.area.y - b.area.y).abs() <= ROW_JITTER
                && (a.area.x - b.area.x).abs() <= ROW_JITTER
        };
        self.title == other.title
            && self.own == other.own
            && self.complete == other.complete
            && self.rows.len() == other.rows.len()
            && self.rows.iter().zip(&other.rows).all(|(a, b)| row_alike(a, b))
    }
}

/// Follows one shop window at a time.
#[derive(Debug, Default)]
pub struct ListingFollower {
    last: Option<PageRead>,
    page: Option<ShopPage>,
    /// The page was believed on the last update and differs from the one before.
    changed: bool,
}

impl ListingFollower {
    /// Call with each look (None: no other player's shop on screen). Returns the page believed now, if any.
    pub fn update(&mut self, read: Option<PageRead>, catalog: Option<&Catalog>) -> Option<&ShopPage> {
        self.changed = false;
        let Some(read) = read else {
            self.last = None;
            self.page = None;
            return None;
        };
        if self.last.as_ref().is_some_and(|last| last.agrees(&read)) {
            let page = believe(&read, catalog);
            self.changed = self.page.as_ref() != Some(&page);
            self.page = Some(page);
        } else {
            // Changing: what was believed is not on screen as it was.
            self.page = None;
        }
        self.last = Some(read);
        self.page.as_ref()
    }

    /// The page believed now.
    pub fn page(&self) -> Option<&ShopPage> {
        self.page.as_ref()
    }

    /// The last update believed a page other than the one before (what consumers log, upload or judge anew).
    pub fn changed(&self) -> bool {
        self.changed
    }
}

fn believe(read: &PageRead, catalog: Option<&Catalog>) -> ShopPage {
    let listings: Vec<Listing> = read.rows.iter().enumerate().filter_map(|(row, r)| listing(r, row, catalog)).collect();
    ShopPage {
        title: read.title.clone(),
        owner: read.owner.clone(),
        own: read.own,
        channel: None,
        room: None,
        // A row that could not be read leaves the page short: what is missing from it may not be gone.
        complete: read.complete && listings.len() == read.rows.len(),
        listings,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::Rect;

    fn row(name: &str, price: &str, y: i32) -> RowRead {
        RowRead {
            name: name.into(),
            price: price.into(),
            quantity: "1".into(),
            area: Rect::new(400, y, 300, 30),
            ..RowRead::default()
        }
    }

    fn page(rows: Vec<RowRead>) -> PageRead {
        PageRead { title: "Cheap stuff".into(), rows, complete: true, ..PageRead::default() }
    }

    #[test]
    fn a_page_counts_once_two_looks_agree() {
        let mut follow = ListingFollower::default();
        let shop = page(vec![row("Red Potion", "50", 200), row("Blue Potion", "200", 232)]);
        assert!(follow.update(Some(shop.clone()), None).is_none(), "one look is not enough");
        let believed = follow.update(Some(shop.clone()), None).unwrap();
        assert_eq!(believed.listings.len(), 2);
        assert!(follow.changed());
        follow.update(Some(shop), None);
        assert!(!follow.changed(), "the same page again is no news");
    }

    #[test]
    fn the_pointer_over_a_row_or_a_scroll_hides_the_page() {
        let mut follow = ListingFollower::default();
        let shop = page(vec![row("Red Potion", "50", 200), row("Blue Potion", "200", 232)]);
        follow.update(Some(shop.clone()), None);
        follow.update(Some(shop.clone()), None);
        let mut pointed = shop.clone();
        pointed.rows[1].price = "2?0".into();
        assert!(follow.update(Some(pointed), None).is_none());
        assert!(follow.update(Some(shop.clone()), None).is_none(), "back as it was: one look again first");
        assert!(follow.update(Some(shop.clone()), None).is_some());
        let scrolled = page(vec![row("Blue Potion", "200", 200), row("Elixir", "3,000", 232)]);
        assert!(follow.update(Some(scrolled.clone()), None).is_none());
        let believed = follow.update(Some(scrolled), None).unwrap();
        assert_eq!(believed.listings[0].name, "Blue Potion");
        assert!(follow.update(None, None).is_none(), "the window closed");
    }

    #[test]
    fn a_row_moved_by_a_pixel_is_the_same_page_but_a_dragged_window_is_not() {
        let mut follow = ListingFollower::default();
        let shop = page(vec![row("Red Potion", "50", 200)]);
        follow.update(Some(shop.clone()), None);
        let mut jitter = shop.clone();
        jitter.rows[0].area.y += 1;
        assert!(follow.update(Some(jitter), None).is_some());
        let mut dragged = shop;
        dragged.rows[0].area.y += 40;
        assert!(follow.update(Some(dragged), None).is_none());
    }

    #[test]
    fn an_unreadable_row_leaves_the_page_incomplete() {
        let mut follow = ListingFollower::default();
        let shop = page(vec![row("Red Potion", "50", 200), row("Blue Potion", "?", 232)]);
        follow.update(Some(shop.clone()), None);
        let believed = follow.update(Some(shop), None).unwrap();
        assert_eq!(believed.listings.len(), 1);
        assert!(!believed.complete);
    }
}
