//! The inventory's and storage's contents, a visible page at a time (pure).
//!
//! A window shows a few rows of its tab; the player scrolls to see the rest. Each page read is placed against what
//! the tab already holds by the rows they share (the same items in the same order), as the shop watcher places chat
//! pages: a page that shares no row with what is known, or that two placements fit equally, replaces the tab's view
//! instead of being added to it, so nothing is ever counted twice. Rows are compared by what is in each slot, never
//! by counts (a potion used between two reads changes the count, not the row); counts come from the newest read.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// The inventory's tabs, and storage (one list).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Tab {
    Equip,
    Use,
    Setup,
    Etc,
    Cash,
    Storage,
}

/// What one slot holds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Slot {
    Empty,
    /// An item told by its icon (game id), and its count when one is drawn (equipment has none).
    Item {
        id: u32,
        count: Option<u32>,
    },
    /// An icon not in the known set yet: its fingerprint (`vision::char_window::icon_key`), learnt when the player
    /// rests on it and the tooltip names it.
    Unknown {
        key: u64,
        count: Option<u32>,
    },
}

impl Slot {
    /// What the slot is, without its count: rows are matched on this.
    fn identity(&self) -> (u8, u64) {
        match self {
            Slot::Empty => (0, 0),
            Slot::Item { id, .. } => (1, u64::from(*id)),
            Slot::Unknown { key, .. } => (2, *key),
        }
    }

    pub fn count(&self) -> Option<u32> {
        match self {
            Slot::Item { count, .. } | Slot::Unknown { count, .. } => *count,
            Slot::Empty => None,
        }
    }
}

pub type Row = Vec<Slot>;

/// A page as read: its rows from the top of the view.
pub type Page = Vec<Row>;

/// One tab's rows as far as they are known, and when it was last read.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TabView {
    pub rows: Vec<Row>,
    /// Where the last page read starts in `rows`.
    pub at: usize,
    /// Unix seconds.
    pub read_at: f64,
}

/// How a page was taken in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placed {
    /// At this row of the tab (rows the page adds were appended or prepended).
    At(usize),
    /// Shared nothing (or fit two ways): the tab is this page alone now.
    Replaced,
}

fn same_row(a: &Row, b: &Row) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.identity() == y.identity())
}

fn is_blank(row: &Row) -> bool {
    row.iter().all(|s| *s == Slot::Empty)
}

impl TabView {
    /// Take in a page read at `now`.
    pub fn place(&mut self, page: Page, now: f64) -> Placed {
        self.read_at = now;
        if page.is_empty() {
            return Placed::Replaced;
        }
        let (n, r) = (self.rows.len() as isize, page.len() as isize);
        // Offsets of the page's first row relative to the tab's: every overlap of at least one row.
        let fits: Vec<isize> = (1 - r..n)
            .filter(|&offset| {
                let shared: Vec<(usize, usize)> = (0..r)
                    .filter_map(|i| {
                        let j = offset + i;
                        (0..n).contains(&j).then_some((i as usize, j as usize))
                    })
                    .collect();
                // A placement must rest on a row with something in it: blank rows match anywhere.
                !shared.is_empty()
                    && shared.iter().any(|&(i, _)| !is_blank(&page[i]))
                    && shared.iter().all(|&(i, j)| same_row(&page[i], &self.rows[j]))
            })
            .collect();
        // Several fit (repeated rows): the one with the most rows shared, then the one nearest the last page (a
        // scroll moves a row or two at a time); a tie on both is ambiguous.
        let overlap = |o: isize| (o + r).min(n) - o.max(0);
        let last = self.at as isize;
        let best = fits.iter().copied().max_by_key(|&o| (overlap(o), -(o - last).abs()));
        let ambiguous = best.is_some_and(|b| {
            fits.iter().filter(|&&o| o != b).any(|&o| overlap(o) == overlap(b) && (o - last).abs() == (b - last).abs())
        });
        match best {
            Some(offset) if !ambiguous => {
                let mut rows = Vec::with_capacity((n.max(offset + r) - offset.min(0)) as usize);
                let start = offset.min(0);
                for k in start..n.max(offset + r) {
                    let i = k - offset;
                    // The page wins where it reaches (its counts are the newest).
                    if (0..r).contains(&i) {
                        rows.push(page[i as usize].clone());
                    } else {
                        rows.push(self.rows[k as usize].clone());
                    }
                }
                self.rows = rows;
                self.at = (offset - start) as usize;
                Placed::At(self.at)
            }
            _ => {
                self.rows = page;
                self.at = 0;
                Placed::Replaced
            }
        }
    }

    /// Items and their totals over the tab (equipment counts one a slot).
    pub fn totals(&self) -> BTreeMap<u32, u32> {
        let mut out = BTreeMap::new();
        for slot in self.rows.iter().flatten() {
            if let Slot::Item { id, count } = slot {
                *out.entry(*id).or_insert(0) += count.unwrap_or(1);
            }
        }
        out
    }

    /// A slot's icon was learnt: every slot with that fingerprint is the item now.
    pub fn learn(&mut self, key: u64, id: u32) {
        for slot in self.rows.iter_mut().flatten() {
            if let Slot::Unknown { key: k, count } = slot
                && *k == key
            {
                *slot = Slot::Item { id, count: *count };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: u32, count: u32) -> Slot {
        Slot::Item { id, count: Some(count) }
    }

    /// Rows of one item each (4 wide, the rest empty), by id; 0 is a blank row.
    fn rows(ids: &[u32]) -> Page {
        ids.iter()
            .map(|&id| {
                let mut row = vec![Slot::Empty; 4];
                if id > 0 {
                    row[0] = item(id, 10);
                }
                row
            })
            .collect()
    }

    #[test]
    fn scrolled_pages_join_on_the_rows_they_share() {
        let mut tab = TabView::default();
        assert_eq!(tab.place(rows(&[1, 2, 3, 4]), 0.0), Placed::Replaced);
        // Scrolled down two rows.
        assert_eq!(tab.place(rows(&[3, 4, 5, 6]), 1.0), Placed::At(2));
        assert_eq!(tab.rows.len(), 6);
        // Back up to the top: nothing added.
        assert_eq!(tab.place(rows(&[1, 2, 3, 4]), 2.0), Placed::At(0));
        assert_eq!(tab.rows.len(), 6);
        assert_eq!(tab.totals().values().sum::<u32>(), 60);
        assert_eq!(tab.read_at, 2.0);
    }

    #[test]
    fn a_count_that_moved_keeps_the_row_and_takes_the_new_count() {
        let mut tab = TabView::default();
        tab.place(rows(&[1, 2, 3]), 0.0);
        let mut page = rows(&[2, 3, 7]);
        page[0][0] = item(2, 4);
        assert_eq!(tab.place(page, 1.0), Placed::At(1));
        assert_eq!(tab.totals()[&2], 4);
    }

    #[test]
    fn a_page_that_shares_nothing_replaces_rather_than_adds() {
        let mut tab = TabView::default();
        tab.place(rows(&[1, 2, 3]), 0.0);
        assert_eq!(tab.place(rows(&[8, 9]), 1.0), Placed::Replaced);
        assert_eq!(tab.totals().len(), 2);
        // Blank rows alone place nothing.
        assert_eq!(tab.place(rows(&[0, 0]), 2.0), Placed::Replaced);
    }

    #[test]
    fn repeated_rows_never_double_count() {
        // The same row three times (three stacks of one potion): a page of two of them fits two ways.
        let mut tab = TabView::default();
        tab.place(rows(&[5, 5, 5]), 0.0);
        let placed = tab.place(rows(&[5, 5]), 1.0);
        assert_eq!(placed, Placed::At(0), "nearest the last page");
        assert_eq!(tab.rows.len(), 3);
        // Ambiguous both ways around the last page: replaced, never added.
        let mut tab = TabView { rows: rows(&[5, 5, 0, 0, 5, 5]), at: 2, read_at: 0.0 };
        assert_eq!(tab.place(rows(&[5, 5]), 1.0), Placed::Replaced);
        assert_eq!(tab.rows.len(), 2);
    }

    #[test]
    fn an_unknown_icon_learnt_becomes_its_item() {
        let mut tab = TabView::default();
        tab.place(vec![vec![Slot::Unknown { key: 77, count: Some(3) }, Slot::Empty]], 0.0);
        assert!(tab.totals().is_empty());
        tab.learn(77, 2000000);
        assert_eq!(tab.totals()[&2000000], 3);
    }
}
