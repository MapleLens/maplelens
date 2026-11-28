//! What is known of each of the player's characters, kept between runs (`character.json`; the platform does the
//! I/O) (pure).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::CharacterStats;
use super::gear::Worn;
use super::inventory::{Tab, TabView};

/// One character: its last Stat window read, what it wears, its tabs, each with when it was read (Unix seconds).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Character {
    #[serde(default)]
    pub stats: Option<CharacterStats>,
    #[serde(default)]
    pub stats_at: f64,
    #[serde(default)]
    pub worn: Vec<Worn>,
    #[serde(default)]
    pub worn_at: f64,
    #[serde(default)]
    pub tabs: BTreeMap<Tab, TabView>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Book {
    /// By character name.
    #[serde(default)]
    pub characters: BTreeMap<String, Character>,
    /// The character last seen, which windows without a name (inventory, equipment) belong to.
    #[serde(default)]
    pub current: Option<String>,
    /// Icons learnt from tooltips: fingerprint -> item id. Shared by every character.
    #[serde(default)]
    pub icons: BTreeMap<u64, u32>,
}

impl Book {
    pub fn from_json(text: &str) -> Self {
        serde_json::from_str(text).unwrap_or_default()
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    /// A Stat window read: that character is the current one now.
    pub fn record_stats(&mut self, stats: CharacterStats, now: f64) {
        let name = stats.name.clone();
        let entry = self.characters.entry(name.clone()).or_default();
        entry.stats = Some(stats);
        entry.stats_at = now;
        self.current = Some(name);
    }

    pub fn current_mut(&mut self) -> Option<&mut Character> {
        let name = self.current.clone()?;
        self.characters.get_mut(&name)
    }

    pub fn current(&self) -> Option<&Character> {
        self.characters.get(self.current.as_ref()?)
    }

    /// The current character's stats, or the typical build when none was read (what other features use).
    pub fn stats_or_typical(&self) -> CharacterStats {
        self.current().and_then(|c| c.stats.clone()).unwrap_or_default()
    }

    /// The player rested on an unknown icon and its tooltip named the item.
    pub fn learn_icon(&mut self, key: u64, id: u32) {
        self.icons.insert(key, id);
        for character in self.characters.values_mut() {
            for tab in character.tabs.values_mut() {
                tab.learn(key, id);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::Branch;
    use super::super::inventory::Slot;
    use super::*;

    #[test]
    fn the_book_round_trips_and_follows_the_current_character() {
        let mut book = Book::default();
        assert!(book.stats_or_typical().assumed);
        let mut stats = CharacterStats::typical(Branch::Thief, 40);
        stats.name = "ShopOwner".into();
        stats.assumed = false;
        book.record_stats(stats, 100.0);
        let tab = book.current_mut().unwrap().tabs.entry(Tab::Use).or_default();
        tab.place(vec![vec![Slot::Unknown { key: 9, count: Some(2) }]], 101.0);
        book.learn_icon(9, 2000001);
        let back = Book::from_json(&book.to_json());
        assert_eq!(back, book);
        assert_eq!(back.stats_or_typical().branch, Branch::Thief);
        assert_eq!(back.current().unwrap().tabs[&Tab::Use].totals()[&2000001], 2);
        assert_eq!(Book::from_json("not json"), Book::default());
    }
}
