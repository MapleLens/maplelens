//! A shop window's listing rows (another player's store, or ours), read into a `PageRead` for the market badges
//! (`market::listings`).
//!
//! Not measured yet: no capture of another player's open store exists, so where its rows, prices, quantities and
//! title sit relative to the ENTER anchor is unknown, and AGENTS.md rule 4 forbids guessing offsets. Until a capture
//! is measured this reads nothing, and everything downstream (two-look pages, badges, deals, alerts, the relay) waits
//! on it. `maplelens --debug` saves each new shop window seen (`debug\shops\`) for measuring; the rows' text will be
//! read by the game's own fonts like the Sold Items list (`shop::text`), the item also by its icon
//! (`vision::item_icon`), and a greyed row is a sold one.

use super::buttons::StoreState;
use super::layout::{Point, View};
use crate::market::listings::follow::PageRead;

/// The rows of the shop window at `enter` (its ENTER anchor), in `state`; None while they cannot be read.
pub fn read_page(_view: &View<'_>, _enter: Point, _state: StoreState) -> Option<PageRead> {
    None
}
