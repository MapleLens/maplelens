//! Equipment by its stats: the stat lines of a listing's tooltip against the item's average roll (the game data's
//! base stats: maplestory.io's MCW item data, `config::ITEM_API`), and what the difference is worth.
//!
//! A roll is scored in points: each stat's difference from the average, weighted by how players price it (below).
//! What a point is worth is learnt from the listings seen, this computer's and the relay's, as a share of the item's
//! price; until there are enough, a rule of thumb stands in. A scrolled item (upgrade slots used) cannot be told
//! apart from its scrolls, so it is judged on its base roll: at the item's price.

use std::collections::BTreeMap;

use serde_json::Value;

/// Stat name (the game's short form, `KEYS`) -> value.
pub type Stats = BTreeMap<String, i64>;

/// The stats a roll is scored on, and the game data's field for each one's base value.
pub const KEYS: [(&str, &str); 15] = [
    ("STR", "incSTR"),
    ("DEX", "incDEX"),
    ("INT", "incINT"),
    ("LUK", "incLUK"),
    ("HP", "incMHP"),
    ("MP", "incMMP"),
    ("WATK", "incPAD"),
    ("MATK", "incMAD"),
    ("WDEF", "incPDD"),
    ("MDEF", "incMDD"),
    ("ACC", "incACC"),
    ("AVOID", "incEVA"),
    ("SPEED", "incSpeed"),
    ("JUMP", "incJump"),
    ("SLOTS", "tuc"),
];

/// How a point of each stat counts against a point of a main stat. The rule of thumb players price by: attack is
/// what sells a weapon or a glove (two main stats a point), HP, MP and defence matter little.
fn weight(key: &str) -> f64 {
    match key {
        "STR" | "DEX" | "INT" | "LUK" => 1.0,
        "WATK" | "MATK" => 2.0,
        "ACC" | "AVOID" | "SPEED" | "JUMP" => 0.5,
        "HP" | "MP" | "WDEF" | "MDEF" => 0.1,
        _ => 0.0,
    }
}

/// Before the listings seen say otherwise: each point above the average roll adds this share of the item's price
/// (a +3 clean roll at 1.3x), each point under takes it off.
pub const RULE_OF_THUMB_SHARE: f64 = 0.10;
/// A roll is never judged worth less than this share of the price (a bad roll still sells, as a scroll base).
const WORST_SHARE: f64 = 0.25;
/// Listings with stats needed before what a point is worth is learnt from them, and how many different scores.
const MIN_LEARNT: usize = 8;
const MIN_SCORES: usize = 3;

/// A tooltip's stat lines ("STR : +3", "Weapon Attack: +45", "Number of upgrades available : 7"). Lines that are
/// no stat (the title, requirements, the description) are left out.
pub fn parse_stat_lines<S: AsRef<str>>(lines: &[S]) -> Stats {
    let mut stats = Stats::new();
    for line in lines {
        let Some((label, value)) = line.as_ref().split_once(':') else { continue };
        let label: String = label.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_lowercase();
        let key = match label.as_str() {
            "str" => "STR",
            "dex" => "DEX",
            "int" => "INT",
            "luk" => "LUK",
            "maxhp" | "hp" => "HP",
            "maxmp" | "mp" => "MP",
            "weaponattack" | "attack" => "WATK",
            "magicattack" => "MATK",
            "weapondefense" | "weapondef" | "defense" => "WDEF",
            "magicdefense" | "magicdef" => "MDEF",
            "accuracy" => "ACC",
            "avoidability" | "avoid" => "AVOID",
            "speed" => "SPEED",
            "jump" => "JUMP",
            "numberofupgradesavailable" | "upgradesavailable" => "SLOTS",
            _ => continue,
        };
        let digits: String =
            value.trim().chars().take_while(|c| c.is_ascii_digit() || matches!(c, '+' | '-')).collect();
        if let Ok(v) = digits.trim_start_matches('+').parse::<i64>() {
            stats.insert(key.into(), v);
        }
    }
    stats
}

/// The item's average roll from maplestory.io's item JSON (`metaInfo`'s `incSTR`, `incPAD`, `tuc`, ...).
pub fn base_roll(item_json: &Value) -> Option<Stats> {
    let meta = item_json.get("metaInfo")?.as_object()?;
    let stats: Stats =
        KEYS.iter().filter_map(|(key, field)| Some((key.to_string(), meta.get(*field)?.as_i64()?))).collect();
    (!stats.is_empty()).then_some(stats)
}

/// Upgrade slots used: the stats then hold the scrolls' too.
pub fn scrolled(stats: &Stats, base: &Stats) -> bool {
    matches!((stats.get("SLOTS"), base.get("SLOTS")), (Some(left), Some(all)) if left < all)
}

/// The roll's score: weighted points above (or under) the average. Stats the item has no base for count from 0.
pub fn points(stats: &Stats, base: &Stats) -> f64 {
    stats.iter().map(|(key, &v)| (v - base.get(key).copied().unwrap_or(0)) as f64 * weight(key)).sum()
}

/// What the roll is worth, each, given the item's price and what a point adds (as a share of the price).
pub fn worth(price: f64, stats: &Stats, base: &Stats, share: f64) -> f64 {
    if scrolled(stats, base) {
        return price;
    }
    price * (1.0 + share * points(stats, base)).max(WORST_SHARE)
}

/// What a point is worth for one item, learnt from listings with stats: the slope of price over score, as a share of
/// the price at the average roll (a least-squares line). The rule of thumb until enough are known, or when the line
/// does not rise.
#[derive(Clone, Debug, Default)]
pub struct PointValue {
    seen: Vec<(f64, f64)>,
}

impl PointValue {
    /// A listing's roll and price each (scrolled ones say nothing about the roll and are left out).
    pub fn add(&mut self, stats: &Stats, base: &Stats, price: f64) {
        if !scrolled(stats, base) && price > 0.0 {
            self.seen.push((points(stats, base), price));
        }
    }

    pub fn len(&self) -> usize {
        self.seen.len()
    }

    pub fn is_empty(&self) -> bool {
        self.seen.is_empty()
    }

    /// The share a point adds, and whether it was learnt (false: the rule of thumb).
    pub fn share(&self) -> (f64, bool) {
        let mut scores: Vec<i64> = self.seen.iter().map(|(p, _)| (p * 10.0).round() as i64).collect();
        scores.sort_unstable();
        scores.dedup();
        if self.seen.len() < MIN_LEARNT || scores.len() < MIN_SCORES {
            return (RULE_OF_THUMB_SHARE, false);
        }
        let n = self.seen.len() as f64;
        let (mx, my) = self.seen.iter().fold((0.0, 0.0), |(sx, sy), (x, y)| (sx + x / n, sy + y / n));
        let (sxy, sxx) =
            self.seen.iter().fold((0.0, 0.0), |(a, b), (x, y)| (a + (x - mx) * (y - my), b + (x - mx) * (x - mx)));
        let slope = sxy / sxx;
        let at_average = my - slope * mx;
        if slope > 0.0 && at_average > 0.0 { (slope / at_average, true) } else { (RULE_OF_THUMB_SHARE, false) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn stats(pairs: &[(&str, i64)]) -> Stats {
        pairs.iter().map(|(k, v)| (k.to_string(), *v)).collect()
    }

    #[test]
    fn tooltip_lines_become_stats() {
        let lines = [
            "Work Gloves",
            "REQ LEV : 10",
            "Category : Glove",
            "STR : +2",
            "Weapon Attack : +1",
            "Weapon Defense: +5",
            "Avoidability : +1",
            "Number of upgrades available : 5",
        ];
        let got = parse_stat_lines(&lines);
        assert_eq!(got, stats(&[("STR", 2), ("WATK", 1), ("WDEF", 5), ("AVOID", 1), ("SLOTS", 5)]));
    }

    #[test]
    fn the_average_roll_comes_from_the_item_data() {
        let data = json!({"id": 1082002, "metaInfo": {"incPDD": 4, "tuc": 5, "reqLevel": 10, "incSTR": 0}});
        assert_eq!(base_roll(&data), Some(stats(&[("WDEF", 4), ("SLOTS", 5), ("STR", 0)])));
        assert_eq!(base_roll(&json!({"metaInfo": {"reqLevel": 1}})), None);
    }

    #[test]
    fn a_roll_is_scored_and_priced_by_the_rule_of_thumb() {
        let base = stats(&[("STR", 0), ("WATK", 0), ("WDEF", 4), ("SLOTS", 5)]);
        let good = stats(&[("STR", 2), ("WATK", 1), ("WDEF", 5), ("SLOTS", 5)]);
        assert!((points(&good, &base) - 4.1).abs() < 1e-9);
        assert!((worth(100_000.0, &good, &base, RULE_OF_THUMB_SHARE) - 141_000.0).abs() < 1e-6);
        let bad = stats(&[("STR", 0), ("WDEF", -30), ("SLOTS", 5)]);
        assert_eq!(worth(100_000.0, &bad, &base, 0.5), 25_000.0, "never under a quarter of the price");
        let scrolled_one = stats(&[("STR", 9), ("WATK", 7), ("SLOTS", 2)]);
        assert_eq!(worth(100_000.0, &scrolled_one, &base, RULE_OF_THUMB_SHARE), 100_000.0, "judged on its base");
    }

    #[test]
    fn what_a_point_is_worth_is_learnt_from_listings() {
        let base = stats(&[("STR", 0), ("SLOTS", 7)]);
        let mut value = PointValue::default();
        assert_eq!(value.share(), (RULE_OF_THUMB_SHARE, false));
        // Priced at 1,000,000 + 200,000 a point: a point is 20% of the average roll's price.
        for (str_, copies) in [(-2, 2), (0, 3), (2, 2), (4, 1)] {
            for _ in 0..copies {
                value.add(&stats(&[("STR", str_), ("SLOTS", 7)]), &base, 1_000_000.0 + 200_000.0 * str_ as f64);
            }
        }
        value.add(&stats(&[("STR", 30), ("SLOTS", 0)]), &base, 9e9);
        assert_eq!(value.len(), 8, "the scrolled one is left out");
        let (share, learnt) = value.share();
        assert!(learnt && (share - 0.2).abs() < 1e-9, "{share}");
    }
}
