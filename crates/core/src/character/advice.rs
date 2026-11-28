//! How to get stronger: where AP should go, the gear holding the player back and what to wear instead, and the
//! most useful scroll for each piece's slots left (pure).
//!
//! The rules, in our own words, from the pre-Big Bang community guides (BasilMarket's job guides, strategywiki.org
//! "MapleStory/Classes"): every branch puts its points in one main stat; the secondary stat only as high as the gear
//! worn, or the next piece, asks (its requirement is checked against the total, gear included); a point anywhere
//! else adds next to nothing and takes an AP Reset Scroll to move. Gear tiers come every 10 levels, so a piece two
//! tiers behind is worth replacing when something better is for sale.

use std::collections::HashMap;

use super::gear::{Category, ItemInfo, LOW_ROLL, Roll, Slot, Worn, roll};
use super::{Branch, CharacterStats, Stat};

/// A worn piece this many levels under the player is two gear tiers behind.
pub const FAR_BELOW_LEVELS: u32 = 20;
/// Secondary points this far above what the gear asks are worth an AP Reset Scroll (fewer are the next piece's).
pub const EXCESS_SECONDARY: u32 = 10;
/// Better pieces shown for a slot.
const BETTER_SHOWN: usize = 2;
/// The price list's name of the scroll that moves one AP.
pub const AP_RESET: &str = "AP Reset Scroll";

/// What the game data knows of the items involved, and the market's prices.
#[derive(Clone, Debug, Default)]
pub struct GameData {
    pub items: HashMap<u32, ItemInfo>,
    /// Typical price by item id (the market's median).
    pub prices: HashMap<u32, f64>,
    /// The AP Reset Scroll's price, when the market has one.
    pub ap_reset_price: Option<f64>,
}

impl GameData {
    pub fn add(&mut self, info: ItemInfo, price: Option<f64>) {
        if let Some(price) = price {
            self.prices.insert(info.id, price);
        }
        self.items.insert(info.id, info);
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ApAdvice {
    /// Points to put in each stat, main first.
    pub spend: Vec<(Stat, u32)>,
    /// What the secondary stat must reach for the gear, when gear asks anything.
    pub secondary_needed: Option<(Stat, u32)>,
    /// Points that do nothing for the branch (an off stat, or secondary far past what gear asks), and where they
    /// would go with AP Reset Scrolls.
    pub misplaced: Option<(Stat, u32, Stat)>,
    /// A beginner's first job requirements, when the branch is not chosen yet.
    pub beginner: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Problem {
    Empty,
    FarBelow { levels: u32 },
    LowRoll { by: f32 },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pick {
    pub id: u32,
    pub name: String,
    pub level: u32,
    pub price: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GearNote {
    pub slot: Slot,
    /// The worn piece's name, None for an empty slot.
    pub worn: Option<String>,
    pub problem: Problem,
    pub better: Vec<Pick>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ScrollPick {
    pub piece: String,
    pub slots_left: u32,
    pub scroll: String,
    pub success: u32,
    pub price: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Advice {
    pub ap: Option<ApAdvice>,
    pub gear: Vec<GearNote>,
    pub scrolls: Vec<ScrollPick>,
}

impl Advice {
    pub fn is_empty(&self) -> bool {
        self.ap.as_ref().is_none_or(|a| a.spend.is_empty() && a.misplaced.is_none() && !a.beginner)
            && self.gear.is_empty()
            && self.scrolls.is_empty()
    }
}

pub fn advise(stats: &CharacterStats, worn: &[Worn], data: &GameData) -> Advice {
    let gear = gear_notes(stats, worn, data);
    let ap = ap_advice(stats, worn, &gear, data);
    Advice { ap, gear, scrolls: scroll_picks(stats, worn, data) }
}

/// Can the character wear `item` now, or with the AP it has left put where the item asks?
fn can_wear(stats: &CharacterStats, item: &ItemInfo) -> bool {
    if !item.fits(stats.branch) || item.cash || item.req_level > stats.level {
        return false;
    }
    let short: u32 = Stat::ALL.iter().map(|&s| item.requirement(s).saturating_sub(stats.stat(s).total)).sum();
    short <= stats.ap_left.unwrap_or(0)
}

fn gear_notes(stats: &CharacterStats, worn: &[Worn], data: &GameData) -> Vec<GearNote> {
    let mut notes = Vec::new();
    let in_slot = |slot: Slot| worn.iter().find(|w| Category::of_item(w.id).map(Category::slot) == Some(slot));
    let has_overall = in_slot(Slot::Overall).is_some();
    // The weapon worn sets which weapons are better (a claw for a claw).
    for slot in Slot::EXPECTED {
        if has_overall && matches!(slot, Slot::Top | Slot::Bottom) {
            continue;
        }
        match in_slot(slot) {
            None => {
                let category = default_category(slot, stats.branch);
                let better = category.map(|c| better_than(stats, c, None, data)).unwrap_or_default();
                notes.push(GearNote { slot, worn: None, problem: Problem::Empty, better });
            }
            Some(piece) => {
                let Some(info) = data.items.get(&piece.id) else { continue };
                let Some(category) = info.category() else { continue };
                let problem = match roll(piece, info, stats.branch) {
                    Roll::Clean(by) if by <= -LOW_ROLL => Some(Problem::LowRoll { by }),
                    _ if stats.level >= info.req_level + FAR_BELOW_LEVELS => {
                        Some(Problem::FarBelow { levels: stats.level - info.req_level })
                    }
                    _ => None,
                };
                let Some(problem) = problem else { continue };
                let better = better_than(stats, category, Some(info), data);
                // Old gear with nothing better for sale is no news.
                if matches!(problem, Problem::FarBelow { .. }) && better.is_empty() {
                    continue;
                }
                notes.push(GearNote { slot, worn: Some(piece.name.clone()), problem, better });
            }
        }
    }
    notes
}

/// For an empty slot, the category to look in: armour has one per slot; a missing weapon is the branch's usual
/// first weapon kind (one-handed sword, wand, bow, claw).
fn default_category(slot: Slot, branch: Branch) -> Option<Category> {
    Some(Category(match slot {
        Slot::Hat => 100,
        Slot::Top => 104,
        Slot::Bottom => 106,
        Slot::Shoes => 107,
        Slot::Gloves => 108,
        Slot::Cape => 110,
        Slot::Weapon => match branch {
            Branch::Warrior | Branch::Beginner => 130,
            Branch::Magician => 137,
            Branch::Bowman => 145,
            Branch::Thief => 147,
        },
        _ => return None,
    }))
}

fn better_than(stats: &CharacterStats, category: Category, worn: Option<&ItemInfo>, data: &GameData) -> Vec<Pick> {
    let floor = worn.map_or(0.0, |w| w.stats.worth(stats.branch));
    let mut picks: Vec<(&ItemInfo, f64)> = data
        .items
        .values()
        .filter(|i| i.category() == Some(category) && can_wear(stats, i))
        .filter(|i| worn.is_none_or(|w| i.req_level > w.req_level && i.id != w.id))
        .filter(|i| i.stats.worth(stats.branch) > floor)
        .filter_map(|i| Some((i, *data.prices.get(&i.id)?)))
        .collect();
    // Highest level first (what the player is ready for), then the stronger, then the cheaper.
    picks.sort_by(|(a, pa), (b, pb)| {
        b.req_level
            .cmp(&a.req_level)
            .then(b.stats.worth(stats.branch).total_cmp(&a.stats.worth(stats.branch)))
            .then(pa.total_cmp(pb))
    });
    picks
        .into_iter()
        .take(BETTER_SHOWN)
        .map(|(i, price)| Pick { id: i.id, name: i.name.clone(), level: i.req_level, price })
        .collect()
}

fn ap_advice(stats: &CharacterStats, worn: &[Worn], gear: &[GearNote], data: &GameData) -> Option<ApAdvice> {
    let ap = stats.ap_left.unwrap_or(0);
    let (Some(main), Some(secondary)) = (stats.branch.main_stat(), stats.branch.secondary_stat()) else {
        return Some(ApAdvice { spend: Vec::new(), secondary_needed: None, misplaced: None, beginner: true });
    };
    // What the gear worn asks, and the next piece suggested for each slot.
    let worn_needs = worn.iter().filter_map(|w| data.items.get(&w.id)).map(|i| i.requirement(secondary));
    let next_needs = gear.iter().filter_map(|n| n.better.first()).filter_map(|p| data.items.get(&p.id));
    let needed = worn_needs.chain(next_needs.map(|i| i.requirement(secondary))).max();
    let have = stats.stat(secondary).total;
    let to_secondary = needed.map_or(0, |n| n.saturating_sub(have)).min(ap);
    let mut spend = Vec::new();
    if ap > to_secondary {
        spend.push((main, ap - to_secondary));
    }
    if to_secondary > 0 {
        spend.push((secondary, to_secondary));
    }
    // Points the branch has no use for: the off stats' AP above the starting 4, else secondary far past the gear.
    let off = Stat::ALL
        .iter()
        .filter(|&&s| s != main && s != secondary)
        .map(|&s| (s, stats.stat(s).from_ap().saturating_sub(super::BASE_STAT)))
        .max_by_key(|&(_, n)| n)
        .filter(|&(_, n)| n > 0);
    let excess = needed
        .map(|n| stats.stat(secondary).from_ap().saturating_sub(n))
        .filter(|&n| n >= EXCESS_SECONDARY)
        .map(|n| (secondary, n));
    let misplaced = off.or(excess).map(|(s, n)| (s, n, main));
    Some(ApAdvice {
        spend,
        secondary_needed: needed.filter(|&n| n > 0).map(|n| (secondary, n)),
        misplaced,
        beginner: false,
    })
}

fn scroll_picks(stats: &CharacterStats, worn: &[Worn], data: &GameData) -> Vec<ScrollPick> {
    let mut out = Vec::new();
    for piece in worn {
        let Some(left) = piece.slots_left.filter(|&l| l > 0) else { continue };
        let Some(category) = Category::of_item(piece.id) else { continue };
        let best = data
            .items
            .values()
            .filter(|s| Category::of_scroll(s.id) == Some(category))
            // A chaos scroll's outcome is random: no expected gain to rank it by.
            .filter(|s| !s.name.contains("Chaos"))
            .filter_map(|s| {
                let success = s.success?;
                let price = *data.prices.get(&s.id)?;
                let gain = s.stats.worth(stats.branch) * success as f32 / 100.0;
                (gain > 0.0).then_some((s, success, price, gain))
            })
            .max_by(|a, b| a.3.total_cmp(&b.3).then(b.2.total_cmp(&a.2)));
        if let Some((scroll, success, price, _)) = best {
            out.push(ScrollPick {
                piece: piece.name.clone(),
                slots_left: left,
                scroll: scroll.name.clone(),
                success,
                price,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::Primary;
    use super::super::gear::ItemStats;
    use super::*;

    fn item(id: u32, name: &str, level: u32, stats: ItemStats) -> ItemInfo {
        ItemInfo { id, name: name.into(), req_level: level, slots: 7, stats, ..ItemInfo::default() }
    }

    fn att(attack: i32) -> ItemStats {
        ItemStats { attack, ..ItemStats::default() }
    }

    fn warrior(level: u32, ap: u32) -> CharacterStats {
        let mut s = CharacterStats::typical(Branch::Warrior, level);
        s.ap_left = Some(ap);
        s.assumed = false;
        s
    }

    fn worn(id: u32, name: &str) -> Worn {
        Worn { id, name: name.into(), ..Worn::default() }
    }

    #[test]
    fn ap_goes_to_the_main_stat_once_the_gear_is_met() {
        let mut s = warrior(30, 5);
        s.dex = Primary::plain(28);
        let mut data = GameData::default();
        let mut helmet = item(1002000, "Helmet", 30, ItemStats::default());
        helmet.req = [0, 30, 0, 0];
        data.add(helmet, None);
        let advice = advise(&s, &[worn(1002000, "Helmet")], &data);
        let ap = advice.ap.unwrap();
        assert_eq!(ap.spend, vec![(Stat::Str, 3), (Stat::Dex, 2)]);
        assert_eq!(ap.secondary_needed, Some((Stat::Dex, 30)));
        s.dex = Primary::plain(30);
        assert_eq!(advise(&s, &[worn(1002000, "Helmet")], &data).ap.unwrap().spend, vec![(Stat::Str, 5)]);
    }

    #[test]
    fn points_in_an_off_stat_are_called_misplaced() {
        let mut s = warrior(30, 0);
        s.int = Primary::plain(24);
        let ap = advise(&s, &[], &GameData::default()).ap.unwrap();
        assert_eq!(ap.misplaced, Some((Stat::Int, 20, Stat::Str)));
        let beginner = advise(&CharacterStats::typical(Branch::Beginner, 5), &[], &GameData::default());
        assert!(beginner.ap.unwrap().beginner);
    }

    #[test]
    fn old_gear_is_flagged_only_with_something_better_for_sale() {
        let s = warrior(50, 0);
        let mut data = GameData::default();
        data.add(item(1302000, "Sword", 10, att(17)), Some(100.0));
        let on = [worn(1302000, "Sword")];
        assert!(advise(&s, &on, &data).gear.iter().all(|n| n.slot != Slot::Weapon), "nothing better known");
        data.add(item(1302008, "Better Sword", 45, att(55)), Some(250_000.0));
        data.add(item(1302009, "Too High Sword", 60, att(70)), Some(900_000.0));
        // A two-handed sword is another weapon kind.
        data.add(item(1402001, "Big Sword", 45, att(60)), Some(10.0));
        let note = advise(&s, &on, &data).gear.into_iter().find(|n| n.slot == Slot::Weapon).unwrap();
        assert_eq!(note.problem, Problem::FarBelow { levels: 40 });
        assert_eq!(note.better.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Better Sword"]);
    }

    #[test]
    fn empty_slots_are_named_with_something_to_wear() {
        let s = warrior(20, 0);
        let mut data = GameData::default();
        data.add(item(1082000, "Work Gloves", 10, ItemStats { weapon_def: 2, ..ItemStats::default() }), Some(500.0));
        let advice = advise(&s, &[worn(1050000, "Overall")], &data);
        let gloves = advice.gear.iter().find(|n| n.slot == Slot::Gloves).unwrap();
        assert_eq!((gloves.problem.clone(), gloves.better[0].name.as_str()), (Problem::Empty, "Work Gloves"));
        // An overall covers top and bottom.
        assert!(advice.gear.iter().all(|n| !matches!(n.slot, Slot::Top | Slot::Bottom)));
    }

    #[test]
    fn a_low_roll_is_named() {
        let s = warrior(30, 0);
        let mut data = GameData::default();
        data.add(item(1302004, "Sword", 30, att(40)), None);
        let mut piece = worn(1302004, "Sword");
        piece.stats = Some(att(37));
        piece.slots_left = Some(7);
        let note = advise(&s, &[piece], &data).gear.into_iter().find(|n| n.slot == Slot::Weapon).unwrap();
        assert_eq!(note.problem, Problem::LowRoll { by: -9.0 });
    }

    #[test]
    fn the_scroll_with_the_most_expected_gain_is_picked() {
        let s = warrior(30, 0);
        let mut data = GameData::default();
        let scroll = |id, name: &str, success, stats| ItemInfo {
            id,
            name: name.into(),
            success: Some(success),
            stats,
            ..ItemInfo::default()
        };
        data.add(scroll(2040800, "Gloves Attack Scroll: Lesser", 100, att(1)), Some(40_000.0));
        data.add(scroll(2040801, "Gloves Attack Scroll: Intermediate", 60, att(2)), Some(90_000.0));
        data.add(scroll(2040802, "Gloves Attack Scroll: Greater", 10, att(3)), Some(500_000.0));
        data.add(scroll(2040803, "Gloves Attack Scroll: Chaos", 70, att(5)), Some(10.0));
        data.add(scroll(2043001, "One-Handed Sword Attack Scroll", 60, att(2)), Some(10.0));
        let mut gloves = worn(1082000, "Work Gloves");
        gloves.slots_left = Some(5);
        let picks = advise(&s, &[gloves], &data).scrolls;
        assert_eq!(picks.len(), 1);
        assert_eq!((picks[0].scroll.as_str(), picks[0].success), ("Gloves Attack Scroll: Intermediate", 60));
        // No slots left: no scroll.
        let mut used = worn(1082000, "Work Gloves");
        used.slots_left = Some(0);
        assert!(advise(&s, &[used], &data).scrolls.is_empty());
    }
}
