//! Equipment: what a piece is (from game data), what a worn copy rolled (from its tooltip), how that compares with
//! the item's average, and what a scroll does (pure).
//!
//! Game data is maplestory.io's MapleStory Classic World set (`config::ITEM_API`, region MCW), the same the item
//! pictures use: per item `metaInfo` holds the requirements (`reqLevel`, `reqSTR`..., `reqJob` as a bit set), the
//! upgrade slots (`tuc`) and the stats (`incSTR`, `incPAD`...); a scroll's holds its `success` rate and what it
//! adds. A dropped piece's stats vary around those listed ones (the game rolls each stat a few points either way:
//! "clean" items at the listed stats are the average, as the community's item guides put it), so the listed
//! stats are the average roll.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{Branch, Stat};

/// Stats a piece of gear or a scroll adds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemStats {
    pub str: i32,
    pub dex: i32,
    pub int: i32,
    pub luk: i32,
    pub hp: i32,
    pub mp: i32,
    pub attack: i32,
    pub magic: i32,
    pub weapon_def: i32,
    pub magic_def: i32,
    pub accuracy: i32,
    pub avoid: i32,
    pub speed: i32,
    pub jump: i32,
}

impl ItemStats {
    pub fn primary(&self, stat: Stat) -> i32 {
        match stat {
            Stat::Str => self.str,
            Stat::Dex => self.dex,
            Stat::Int => self.int,
            Stat::Luk => self.luk,
        }
    }

    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// How much these stats help a branch, in "main stat points": one attack (or magic, for a magician) is worth
    /// about as much as three of the main stat, the secondary half of one, accuracy a quarter, defence and HP/MP
    /// little. Pre-Big Bang damage is (main x weapon multiplier + secondary) x attack / 100, so at a typical build
    /// one attack adds as much as ~3 main stat points; this is a rule of thumb for ranking, never shown as damage.
    pub fn worth(&self, branch: Branch) -> f32 {
        let att = if branch.is_magic() { self.magic } else { self.attack } as f32;
        let main = branch.main_stat().map_or(0, |s| self.primary(s)) as f32;
        let secondary = branch.secondary_stat().map_or(0, |s| self.primary(s)) as f32;
        att * ATTACK_WORTH
            + main
            + secondary * SECONDARY_WORTH
            + self.accuracy as f32 * ACCURACY_WORTH
            + (self.weapon_def + self.magic_def) as f32 * DEFENCE_WORTH
            + (self.hp + self.mp) as f32 * HP_WORTH
            + (self.speed + self.jump) as f32 * MOVE_WORTH
    }

    fn add(&mut self, key: &str, value: i32) -> bool {
        let slot = match key {
            "str" => &mut self.str,
            "dex" => &mut self.dex,
            "int" => &mut self.int,
            "luk" => &mut self.luk,
            "hp" | "maxhp" => &mut self.hp,
            "mp" | "maxmp" => &mut self.mp,
            "attack" | "weaponattack" | "att" => &mut self.attack,
            "magic" | "magicattack" | "matt" => &mut self.magic,
            "weapondef" | "weapondefense" | "wdef" | "def" => &mut self.weapon_def,
            "magicdef" | "magicdefense" | "mdef" => &mut self.magic_def,
            "accuracy" | "acc" => &mut self.accuracy,
            "avoidability" | "avoid" | "evasion" => &mut self.avoid,
            "speed" => &mut self.speed,
            "jump" => &mut self.jump,
            _ => return false,
        };
        *slot += value;
        true
    }
}

const ATTACK_WORTH: f32 = 3.0;
const SECONDARY_WORTH: f32 = 0.5;
const ACCURACY_WORTH: f32 = 0.25;
const DEFENCE_WORTH: f32 = 0.05;
const HP_WORTH: f32 = 0.02;
const MOVE_WORTH: f32 = 0.1;

/// Where a piece is worn: the game's equipment category, the item id's first four digits (`id / 10000`: 100 hats,
/// 104 tops, 108 gloves, 130 one-handed swords, 145 bows...). Weapons keep their weapon type, which is what a
/// weapon scroll and a better weapon must match.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Category(pub u32);

impl Category {
    pub fn of_item(id: u32) -> Option<Category> {
        let c = id / 10_000;
        (100..=170).contains(&c).then_some(Category(c))
    }

    pub fn is_weapon(self) -> bool {
        (130..=170).contains(&self.0)
    }

    /// The window's slot: rings share one, weapons another.
    pub fn slot(self) -> Slot {
        match self.0 {
            100 => Slot::Hat,
            101 => Slot::Face,
            102 => Slot::Eye,
            103 => Slot::Earring,
            104 => Slot::Top,
            105 => Slot::Overall,
            106 => Slot::Bottom,
            107 => Slot::Shoes,
            108 => Slot::Gloves,
            109 => Slot::Shield,
            110 => Slot::Cape,
            111 => Slot::Ring,
            112 => Slot::Pendant,
            c if (130..=170).contains(&c) => Slot::Weapon,
            _ => Slot::Other,
        }
    }

    /// What a scroll with this id improves: armour scrolls are 2040000 + 100 x (category - 100) (2040800 gloves,
    /// 2041000 capes), weapon scrolls 2043000 + 100 x (type - 130) and 2044000 + 100 x (type - 140) (2043000
    /// one-handed swords, 2044500 bows). The game's numbering, the same in every version.
    pub fn of_scroll(id: u32) -> Option<Category> {
        let block = id / 1000;
        let sub = (id / 100) % 10;
        match block {
            2040 | 2041 => Some(Category(100 + (id / 100) % 100)),
            2043 => Some(Category(130 + sub)),
            2044 => Some(Category(140 + sub)),
            _ => None,
        }
    }
}

/// The Equipment window's slots.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Slot {
    Hat,
    Face,
    Eye,
    Earring,
    Top,
    Overall,
    Bottom,
    Shoes,
    Gloves,
    Cape,
    Shield,
    Weapon,
    Ring,
    Pendant,
    Other,
}

impl Slot {
    /// Slots every build should fill (an empty one is free stats left on the table). The overall covers top and
    /// bottom; a shield only some weapons allow; rings and pendants come late.
    pub const EXPECTED: [Slot; 7] =
        [Slot::Hat, Slot::Top, Slot::Bottom, Slot::Shoes, Slot::Gloves, Slot::Cape, Slot::Weapon];

    pub fn label(self) -> &'static str {
        match self {
            Slot::Hat => "Hat",
            Slot::Face => "Face",
            Slot::Eye => "Eye",
            Slot::Earring => "Earring",
            Slot::Top => "Top",
            Slot::Overall => "Overall",
            Slot::Bottom => "Bottom",
            Slot::Shoes => "Shoes",
            Slot::Gloves => "Gloves",
            Slot::Cape => "Cape",
            Slot::Shield => "Shield",
            Slot::Weapon => "Weapon",
            Slot::Ring => "Ring",
            Slot::Pendant => "Pendant",
            Slot::Other => "Other",
        }
    }
}

/// An item as the game data describes it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ItemInfo {
    pub id: u32,
    pub name: String,
    pub req_level: u32,
    /// `reqJob`: 0 every job, else bits (1 warrior, 2 magician, 4 bowman, 8 thief); -1 beginners only.
    pub req_job: i64,
    pub req: [u32; 4],
    /// Upgrade slots a clean copy has (`tuc`).
    pub slots: u32,
    /// The listed stats: the average roll.
    pub stats: ItemStats,
    /// A scroll's success rate, percent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub success: Option<u32>,
    #[serde(default)]
    pub cash: bool,
}

/// `metaInfo` keys and the stat each adds to. maplestory.io names attack `incPAD` in some sets and `incWAT`
/// (and magic `incMAD`/`incMAT`) in others, so both are read.
const META_STATS: &[(&str, &str)] = &[
    ("incSTR", "str"),
    ("incDEX", "dex"),
    ("incINT", "int"),
    ("incLUK", "luk"),
    ("incMHP", "hp"),
    ("incMMP", "mp"),
    ("incPAD", "attack"),
    ("incWAT", "attack"),
    ("incMAD", "magic"),
    ("incMAT", "magic"),
    ("incPDD", "wdef"),
    ("incWDD", "wdef"),
    ("incMDD", "mdef"),
    ("incACC", "acc"),
    ("incEVA", "avoid"),
    ("incSpeed", "speed"),
    ("incJump", "jump"),
];

impl ItemInfo {
    /// From maplestory.io's item JSON (`/api/MCW/1/item/<id>`). None without an id.
    pub fn from_mcw(json: &Value) -> Option<Self> {
        let id = u32::try_from(json.get("id")?.as_u64()?).ok()?;
        let meta = json.get("metaInfo").cloned().unwrap_or(Value::Null);
        let int = |key: &str| meta.get(key).and_then(Value::as_i64).unwrap_or(0);
        let uint = |key: &str| u32::try_from(int(key).max(0)).unwrap_or(0);
        let name = json
            .pointer("/description/name")
            .or_else(|| json.get("name"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let mut stats = ItemStats::default();
        for (key, stat) in META_STATS {
            stats.add(stat, i32::try_from(int(key)).unwrap_or(0));
        }
        Some(Self {
            id,
            name,
            req_level: uint("reqLevel"),
            req_job: int("reqJob"),
            req: [uint("reqSTR"), uint("reqDEX"), uint("reqINT"), uint("reqLUK")],
            slots: uint("tuc"),
            stats,
            success: meta.get("success").and_then(Value::as_u64).and_then(|v| u32::try_from(v).ok()),
            cash: meta.get("cash").and_then(Value::as_bool).unwrap_or(false),
        })
    }

    pub fn category(&self) -> Option<Category> {
        Category::of_item(self.id)
    }

    /// Can this branch wear it?
    pub fn fits(&self, branch: Branch) -> bool {
        match self.req_job {
            0 => true,
            -1 => branch == Branch::Beginner,
            bits => bits & branch.job_bit() != 0,
        }
    }

    pub fn requirement(&self, stat: Stat) -> u32 {
        self.req[Stat::ALL.iter().position(|&s| s == stat).unwrap_or(0)]
    }
}

/// A worn piece as the player's own copy: its stats as the tooltip shows them and the upgrade slots it has left.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Worn {
    pub id: u32,
    pub name: String,
    /// None until the player rests on it and its tooltip is read.
    #[serde(default)]
    pub stats: Option<ItemStats>,
    #[serde(default)]
    pub slots_left: Option<u32>,
    /// Successful scrolls ("(+3)" in the title).
    #[serde(default)]
    pub enhanced: Option<u32>,
}

/// A tooltip's lines into the piece's stats and its upgrade slots left. Lines look like "STR : +3", "Weapon
/// Attack: 17", "Number of upgrades available : 7"; lines that are not stats (requirements, the category, the
/// description) are skipped. None when no stat line was read.
pub fn parse_tooltip(lines: &[String]) -> Option<(ItemStats, Option<u32>)> {
    let mut stats = ItemStats::default();
    let (mut any, mut slots) = (false, None);
    for line in lines {
        let Some((label, value)) = line.rsplit_once(':').or_else(|| line.rsplit_once(' ')) else { continue };
        let key: String = label.chars().filter(char::is_ascii_alphabetic).collect::<String>().to_ascii_lowercase();
        // Requirements ("REQ STR : 35") are not what the piece gives.
        if key.starts_with("req") {
            continue;
        }
        let digits: String = value.trim().chars().filter(|c| c.is_ascii_digit() || *c == '-').collect();
        let Ok(number) = digits.parse::<i32>() else { continue };
        if key.contains("upgrade") || key.contains("slot") {
            slots = u32::try_from(number).ok();
        } else if stats.add(&key, number) {
            any = true;
        }
    }
    any.then_some((stats, slots))
}

/// How a worn copy compares with the item's average roll, judged on what matters to the branch. Only for a copy
/// no scroll has touched (slots left as many as a clean one has): scrolled, its stats are the roll plus the
/// scrolls, which cannot be told apart.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Roll {
    /// Worth above (positive) or below the average, in main stat points (`ItemStats::worth`).
    Clean(f32),
    Scrolled,
    Unknown,
}

pub fn roll(worn: &Worn, info: &ItemInfo, branch: Branch) -> Roll {
    let (Some(stats), Some(left)) = (worn.stats, worn.slots_left) else { return Roll::Unknown };
    if left < info.slots || worn.enhanced.is_some_and(|e| e > 0) {
        return Roll::Scrolled;
    }
    Roll::Clean(stats.worth(branch) - info.stats.worth(branch))
}

/// A roll this far under the average (in main stat points) is low: about two attack, or six of the main stat;
/// smaller differences are the ordinary spread of drops.
pub const LOW_ROLL: f32 = 6.0;

/// The stat a scroll adds, from its description when the data has no `inc` field ("Success rate: 60%, Weapon
/// Attack +2"). Returns the success rate and what it adds.
pub fn scroll_from_description(text: &str) -> Option<(u32, ItemStats)> {
    let lower = text.to_ascii_lowercase();
    let rate_at = lower.find("success rate")?;
    let rate: String =
        lower[rate_at..].chars().skip_while(|c| !c.is_ascii_digit()).take_while(char::is_ascii_digit).collect();
    let rate: u32 = rate.parse().ok()?;
    let mut stats = ItemStats::default();
    // Effects follow the rate, comma separated: "Weapon Attack +2", "DEX +1".
    for part in lower[rate_at..].split([',', '\n']).skip(1) {
        let Some((label, value)) = part.rsplit_once('+') else { continue };
        let key: String = label.chars().filter(char::is_ascii_alphabetic).collect();
        if let Ok(v) = value.trim().chars().take_while(char::is_ascii_digit).collect::<String>().parse::<i32>() {
            stats.add(&key, v);
        }
    }
    Some((rate, stats))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_data_reads_into_an_item() {
        let json: Value = serde_json::from_str(
            r#"{"id":1302000,"description":{"name":"Sword"},"metaInfo":{"reqLevel":0,"reqJob":0,"tuc":7,
                "incWAT":17,"reqSTR":0,"cash":false},"typeInfo":{"category":"One-Handed Weapon"}}"#,
        )
        .unwrap();
        let item = ItemInfo::from_mcw(&json).unwrap();
        assert_eq!((item.id, item.name.as_str(), item.slots, item.stats.attack), (1302000, "Sword", 7, 17));
        assert_eq!(item.category(), Some(Category(130)));
        assert!(item.category().unwrap().is_weapon());
        assert!(item.fits(Branch::Thief));
        let scroll: Value = serde_json::from_str(
            r#"{"id":2040801,"description":{"name":"Gloves Attack Scroll: Intermediate"},
                "metaInfo":{"success":60,"incWAT":2}}"#,
        )
        .unwrap();
        let scroll = ItemInfo::from_mcw(&scroll).unwrap();
        assert_eq!((scroll.success, scroll.stats.attack), (Some(60), 2));
    }

    #[test]
    fn scroll_ids_name_what_they_improve() {
        assert_eq!(Category::of_scroll(2040801), Some(Category(108)));
        assert_eq!(Category::of_scroll(2041001), Some(Category(110)));
        assert_eq!(Category::of_scroll(2043001), Some(Category(130)));
        assert_eq!(Category::of_scroll(2044501), Some(Category(145)));
        assert_eq!(Category::of_scroll(2044701), Some(Category(147)));
        assert_eq!(Category::of_scroll(2000000), None);
        assert_eq!(Category(108).slot(), Slot::Gloves);
    }

    #[test]
    fn job_bits_say_who_wears_it() {
        let mut item = ItemInfo { req_job: 2 | 8, ..ItemInfo::default() };
        assert!(item.fits(Branch::Magician) && item.fits(Branch::Thief) && !item.fits(Branch::Warrior));
        item.req_job = -1;
        assert!(item.fits(Branch::Beginner) && !item.fits(Branch::Bowman));
    }

    #[test]
    fn a_tooltip_reads_into_stats_and_slots() {
        let lines: Vec<String> = [
            "Bronze Gloves",
            "REQ LEV : 20",
            "REQ DEX : 30",
            "Category : Gloves",
            "DEX : +2",
            "Weapon DEF. : +14",
            "Number of upgrades available : 5",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let (stats, slots) = parse_tooltip(&lines).unwrap();
        assert_eq!((stats.dex, stats.weapon_def, slots), (2, 14, Some(5)));
        assert!(parse_tooltip(&["Category : Gloves".to_string()]).is_none());
    }

    #[test]
    fn a_roll_is_judged_only_on_an_unscrolled_copy() {
        let info =
            ItemInfo { slots: 7, stats: ItemStats { attack: 17, ..ItemStats::default() }, ..ItemInfo::default() };
        let mut worn = Worn {
            stats: Some(ItemStats { attack: 14, ..ItemStats::default() }),
            slots_left: Some(7),
            ..Worn::default()
        };
        assert_eq!(roll(&worn, &info, Branch::Warrior), Roll::Clean(-9.0));
        worn.slots_left = Some(6);
        assert_eq!(roll(&worn, &info, Branch::Warrior), Roll::Scrolled);
        worn.stats = None;
        assert_eq!(roll(&worn, &info, Branch::Warrior), Roll::Unknown);
    }

    #[test]
    fn a_scroll_description_gives_its_rate_and_effect() {
        let (rate, stats) =
            scroll_from_description("Improves Weapon Attack on gloves.\\nSuccess rate: 60%, Weapon Attack +2").unwrap();
        assert_eq!((rate, stats.attack), (60, 2));
        let (rate, stats) = scroll_from_description("Success rate: 10%, DEX +3, Accuracy +3").unwrap();
        assert_eq!((rate, stats.dex, stats.accuracy), (10, 3, 3));
        assert!(scroll_from_description("Improves things").is_none());
    }
}
