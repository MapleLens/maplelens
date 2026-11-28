//! What the player holds, by item name: what the crafting planner asks of an inventory. The inventory reader
//! implements `Inventory` for what it reads off the game's window; until it does, the platform fills `Counts` from the
//! counts the player types (`inventory.json`).

use std::collections::BTreeMap;

use serde_json::{Map, Value};

use crate::market::catalog::key;

/// How many of an item the player holds. Names are the game's (and the price list's) spelling; case, spaces and
/// punctuation do not matter.
pub trait Inventory {
    fn count(&self, item: &str) -> u64;
}

/// Counts by name. An item set to 0 is forgotten.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// By key, with the name as first written (for showing and saving).
    held: BTreeMap<String, (String, u64)>,
}

impl Counts {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set(&mut self, item: &str, count: u64) {
        let k = key(item);
        if k.is_empty() {
            return;
        }
        if count == 0 {
            self.held.remove(&k);
        } else {
            self.held.entry(k).and_modify(|(_, n)| *n = count).or_insert_with(|| (item.trim().to_string(), count));
        }
    }

    pub fn add(&mut self, item: &str, count: u64) {
        let now = self.count(item);
        self.set(item, now.saturating_add(count));
    }

    pub fn is_empty(&self) -> bool {
        self.held.is_empty()
    }

    /// (name, count), by key.
    pub fn iter(&self) -> impl Iterator<Item = (&str, u64)> {
        self.held.values().map(|(name, n)| (name.as_str(), *n))
    }

    /// `{"Iron Ore": 25, "Screw": 40}`: what the player types, and what is saved.
    pub fn from_json(text: &str) -> Result<Self, String> {
        let raw: Value = serde_json::from_str(text).map_err(|e| format!("bad JSON: {e}"))?;
        let Value::Object(entries) = raw else { return Err("not an object of item counts".into()) };
        let mut counts = Self::new();
        for (name, n) in entries {
            let n = n.as_u64().ok_or_else(|| format!("the count of {name} is not a whole number"))?;
            counts.add(&name, n);
        }
        Ok(counts)
    }

    pub fn to_json(&self) -> String {
        let entries: Map<String, Value> = self.iter().map(|(name, n)| (name.to_string(), Value::from(n))).collect();
        serde_json::to_string_pretty(&Value::Object(entries)).unwrap_or_default()
    }
}

impl Inventory for Counts {
    fn count(&self, item: &str) -> u64 {
        self.held.get(&key(item)).map_or(0, |(_, n)| *n)
    }
}

/// Nothing held.
pub struct Empty;

impl Inventory for Empty {
    fn count(&self, _: &str) -> u64 {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_ignore_case_and_punctuation() {
        let mut counts = Counts::new();
        counts.set("Iron Hog's Metal Hoof", 12);
        counts.add("iron hogs metal hoof", 3);
        assert_eq!(counts.count("Iron Hog's Metal Hoof"), 15);
        assert_eq!(counts.count("Screw"), 0);
        counts.set("IRON HOG'S METAL HOOF", 0);
        assert!(counts.is_empty());
        assert_eq!(Empty.count("Screw"), 0);
    }

    #[test]
    fn typed_counts_survive_the_file() {
        let counts = Counts::from_json(r#"{"Iron Ore": 25, "Screw": 40, "Garnet": 0}"#).unwrap();
        assert_eq!((counts.count("iron ore"), counts.count("Screw"), counts.count("Garnet")), (25, 40, 0));
        assert_eq!(Counts::from_json(&counts.to_json()).unwrap(), counts);
        assert!(Counts::from_json(r#"{"Iron Ore": -1}"#).is_err());
        assert!(Counts::from_json("[1]").is_err());
    }
}
