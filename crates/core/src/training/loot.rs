//! What a session picked up, and what it was worth (pure): mesos, items with their value when counted, kills and the
//! EXP the messages named, kept apart by whose it was. Net mesos are the mesos and the loot's value less what the
//! potions used cost at an NPC shop.
//!
//! An item's value is its market price (the price list's typical price), else what an NPC pays for it; each item
//! keeps the value it had when picked up, so a session's worth does not move with later prices. A name the area cut
//! (or a letter the font did not know) is matched to the map's monsters' drops first, then to the price list.

use serde::{Deserialize, Serialize};

use super::pickups::Message;
use crate::market::catalog::Catalog;

/// One item picked up in a session.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LootItem {
    pub name: String,
    pub count: u32,
    /// The inventory tab the message named (Etc, Use, Equip, Setup).
    pub tab: String,
    /// Mesos one is worth (None: no price known).
    pub each: Option<f64>,
    /// The worth is what an NPC pays (no market price).
    #[serde(default)]
    pub npc: bool,
}

/// A session's pickups.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Loot {
    pub mesos: u64,
    /// The player's own kills (white EXP messages), and a party member's (yellow).
    pub kills: u32,
    pub party_kills: u32,
    pub own_exp: u64,
    pub party_exp: u64,
    pub bonus_exp: u64,
    pub items: Vec<LootItem>,
}

/// What an item is worth: (mesos each, from an NPC).
pub type Worth = Option<(f64, bool)>;

impl Loot {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Add a counted message; `worth` values an item by its name.
    pub fn add(&mut self, message: &Message, worth: impl Fn(&str) -> Worth) {
        match message {
            Message::Exp { amount, party: false } => {
                self.kills += 1;
                self.own_exp += amount;
            }
            Message::Exp { amount, party: true } => {
                self.party_kills += 1;
                self.party_exp += amount;
            }
            Message::PartyBonus(amount) => self.bonus_exp += amount,
            Message::Mesos(amount) => self.mesos += amount,
            Message::Item { name, count, tab, .. } => match self.items.iter_mut().find(|i| i.name == *name) {
                Some(item) => item.count += count,
                None => {
                    let found = worth(name);
                    self.items.push(LootItem {
                        name: name.clone(),
                        count: *count,
                        tab: tab.clone(),
                        each: found.map(|(each, _)| each),
                        npc: found.is_some_and(|(_, npc)| npc),
                    });
                }
            },
        }
    }

    /// Another stretch's pickups added to these (a trip to another map and back).
    pub fn absorb(&mut self, other: Loot) {
        self.mesos += other.mesos;
        self.kills += other.kills;
        self.party_kills += other.party_kills;
        self.own_exp += other.own_exp;
        self.party_exp += other.party_exp;
        self.bonus_exp += other.bonus_exp;
        for item in other.items {
            match self.items.iter_mut().find(|i| i.name == item.name) {
                Some(mine) => mine.count += item.count,
                None => self.items.push(item),
            }
        }
    }

    pub fn item_count(&self) -> u32 {
        self.items.iter().map(|i| i.count).sum()
    }

    /// The items' worth (those with a price).
    pub fn items_value(&self) -> f64 {
        self.items.iter().filter_map(|i| i.each.map(|each| each * f64::from(i.count))).sum()
    }
}

/// An item's worth by the price list: its market price, else what an NPC pays.
pub fn worth(catalog: &Catalog, name: &str) -> Worth {
    let item = catalog.lookup(name)?;
    let market = item.price.filter(|p| *p > 0.0).map(|p| (p, false));
    market.or_else(|| item.npc.as_ref()?.sell.filter(|p| *p > 0.0).map(|p| (p, true)))
}

/// What an NPC shop charges for an item (potions used are valued at this), and the shop.
pub fn shop_price(catalog: &Catalog, name: &str) -> Option<(f64, Option<String>)> {
    let npc = catalog.lookup(name)?.npc.clone()?;
    Some((npc.buy.filter(|p| *p > 0.0)?, npc.shop))
}

/// Does `read` (a name as read: '?' for a letter not read, and when `cut` its first letters missing) fit `name`?
fn fits(read: &str, name: &str, cut: bool) -> bool {
    let (read, name): (Vec<char>, Vec<char>) = (read.chars().collect(), name.chars().collect());
    let alike = |a: &[char], b: &[char]| a.len() == b.len() && a.iter().zip(b).all(|(x, y)| *x == '?' || x == y);
    if !cut {
        return alike(&read, &name);
    }
    // The area cut through the first letter seen: it may be anything.
    let tail = &read[1.min(read.len())..];
    name.len() > tail.len() && alike(tail, &name[name.len() - tail.len()..])
}

/// The one name of `names` that `read` fits, if only one does.
fn only_fit<'a>(read: &str, cut: bool, names: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let mut fits_it = names.filter(|n| fits(read, n, cut));
    let first = fits_it.next()?;
    fits_it.all(|n| n == first).then_some(first)
}

/// A name as read, settled: unchanged when read whole and not cut; else the one drop of the map's monsters it fits,
/// else the one item of the price list; else as read ("…" before a cut one).
pub fn settle_name(read: &str, cut: bool, drops: &[String], catalog: Option<&Catalog>) -> String {
    if !cut && !read.contains('?') {
        return read.to_string();
    }
    let found = only_fit(read, cut, drops.iter().map(String::as_str)).map(str::to_string).or_else(|| {
        let names: Vec<String> = catalog?.items().map(|i| i.name.clone()).collect();
        only_fit(read, cut, names.iter().map(String::as_str)).map(str::to_string)
    });
    found.unwrap_or_else(|| if cut { format!("…{}", read.chars().skip(1).collect::<String>()) } else { read.into() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::market::sample::sample_items;

    #[test]
    fn a_session_adds_up_kills_exp_and_items() {
        let mut loot = Loot::default();
        let worth = |name: &str| (name == "Leaf").then_some((12.0, true));
        for message in [
            Message::Exp { amount: 21, party: false },
            Message::Exp { amount: 8, party: true },
            Message::PartyBonus(2),
            Message::Mesos(24),
            Message::Item { name: "Leaf".into(), count: 1, tab: "Etc".into(), cut: false },
            Message::Item { name: "Leaf".into(), count: 2, tab: "Etc".into(), cut: false },
            Message::Item { name: "Odd Rock".into(), count: 1, tab: "Etc".into(), cut: false },
        ] {
            loot.add(&message, worth);
        }
        assert_eq!((loot.kills, loot.party_kills, loot.own_exp, loot.party_exp, loot.bonus_exp), (1, 1, 21, 8, 2));
        assert_eq!((loot.mesos, loot.item_count(), loot.items_value()), (24, 4, 36.0));
        assert!(loot.items[0].npc);
        let mut more = Loot::default();
        more.add(&Message::Mesos(6), worth);
        loot.absorb(more);
        assert_eq!(loot.mesos, 30);
    }

    #[test]
    fn a_cut_name_is_settled_by_the_maps_drops_first() {
        let drops = vec!["Tree Branch".to_string(), "Firewood".to_string(), "Squishy Liquid".to_string()];
        assert_eq!(settle_name("ree Branch", true, &drops, None), "Tree Branch");
        assert_eq!(settle_name("?ee Branch", true, &drops, None), "Tree Branch");
        assert_eq!(settle_name("Fire?ood", false, &drops, None), "Firewood");
        assert_eq!(settle_name("Firewood", false, &[], None), "Firewood", "read whole: kept");
        assert_eq!(settle_name("xyz Ore", true, &drops, None), "…yz Ore", "nothing fits");
        let catalog = Catalog::new(sample_items(), None);
        let name = catalog.items().next().map(|i| i.name.clone()).unwrap_or_default();
        let read: String = name.chars().skip(2).collect();
        assert_eq!(settle_name(&format!("x{read}"), true, &[], Some(&catalog)), name);
    }
}
