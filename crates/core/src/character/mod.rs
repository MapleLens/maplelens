//! The player's own character: stats read off the Character Stat window, the gear worn, the inventory, and advice
//! on getting stronger (pure).
//!
//! `CharacterStats` is what other features use (the maps helper's monster difficulty, crafting): it is the last
//! read of the Stat window, or `CharacterStats::typical` for the job and level when none was read.
//!
//! Game knowledge here is from public sources, written in our own words: job branches and their main stats, the
//! 5 AP a level, the first job advancement's stat requirements and the accuracy and avoidability formulas are the
//! pre-Big Bang (GMS v62-era) rules documented on community wikis (BasilMarket's and Hidden Street's guides,
//! strategywiki.org "MapleStory/Classes" and "MapleStory/Formulas"). MapleStory Classic World follows that era;
//! where it may differ the code says so.

pub mod advice;
pub mod book;
pub mod gear;
pub mod inventory;
pub mod stat_text;

use serde::{Deserialize, Serialize};

/// AP a level up gives (every branch, pre-Big Bang).
pub const AP_PER_LEVEL: u32 = 5;
/// A new character's stats before any AP: 4 in each (the dice roll's extra went into these before 2009; the
/// typical build below starts from 4 each and counts every point as AP).
pub const BASE_STAT: u32 = 4;
/// AP a new character has to place at level 1 (the 25 the old dice spread), counted as AP for the typical build.
pub const STARTING_AP: u32 = 25;

/// The four job branches, plus beginners. MapleStory Classic World has no pirates (its price list's classes are
/// these four).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Branch {
    #[default]
    Beginner,
    Warrior,
    Magician,
    Bowman,
    Thief,
}

/// One of the four primary stats.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Stat {
    Str,
    Dex,
    Int,
    Luk,
}

impl Stat {
    pub const ALL: [Stat; 4] = [Stat::Str, Stat::Dex, Stat::Int, Stat::Luk];

    pub fn label(self) -> &'static str {
        match self {
            Stat::Str => "STR",
            Stat::Dex => "DEX",
            Stat::Int => "INT",
            Stat::Luk => "LUK",
        }
    }
}

impl Branch {
    /// The stat a branch's damage grows with.
    pub fn main_stat(self) -> Option<Stat> {
        match self {
            Branch::Beginner => None,
            Branch::Warrior => Some(Stat::Str),
            Branch::Magician => Some(Stat::Int),
            Branch::Bowman => Some(Stat::Dex),
            Branch::Thief => Some(Stat::Luk),
        }
    }

    /// The stat it needs only as far as its gear asks (and that adds a little damage on the side).
    pub fn secondary_stat(self) -> Option<Stat> {
        match self {
            Branch::Beginner => None,
            Branch::Warrior => Some(Stat::Dex),
            Branch::Magician => Some(Stat::Luk),
            Branch::Bowman => Some(Stat::Str),
            Branch::Thief => Some(Stat::Dex),
        }
    }

    /// Whether its attacks are magic (the Stat window's MAGIC, and magic attack on gear, count instead of ATT).
    pub fn is_magic(self) -> bool {
        self == Branch::Magician
    }

    /// The bit the game data's `reqJob` uses for this branch (0 there: every job).
    pub fn job_bit(self) -> i64 {
        match self {
            Branch::Beginner => 0,
            Branch::Warrior => 1,
            Branch::Magician => 2,
            Branch::Bowman => 4,
            Branch::Thief => 8,
        }
    }

    /// The price list's class name.
    pub fn class_name(self) -> &'static str {
        match self {
            Branch::Beginner => "Beginner",
            Branch::Warrior => "Warrior",
            Branch::Magician => "Magician",
            Branch::Bowman => "Bowman",
            Branch::Thief => "Thief",
        }
    }

    /// The first advancement's requirement: (level, stat, value). Pre-Big Bang: a warrior needs STR 35 at 10, a
    /// magician INT 20 at 8, a bowman and a thief DEX 25 at 10.
    pub fn first_job_requirement(self) -> Option<(u32, Stat, u32)> {
        match self {
            Branch::Beginner => None,
            Branch::Warrior => Some((10, Stat::Str, 35)),
            Branch::Magician => Some((8, Stat::Int, 20)),
            Branch::Bowman => Some((10, Stat::Dex, 25)),
            Branch::Thief => Some((10, Stat::Dex, 25)),
        }
    }
}

/// Every job title the Stat window can show, with its branch. Pre-Big Bang names; a read is matched against these
/// loosely (`branch_of`), so a Classic spelling one letter apart still finds its branch.
pub const JOBS: &[(&str, Branch)] = &[
    ("Beginner", Branch::Beginner),
    ("Swordman", Branch::Warrior),
    ("Swordsman", Branch::Warrior),
    ("Warrior", Branch::Warrior),
    ("Fighter", Branch::Warrior),
    ("Page", Branch::Warrior),
    ("Spearman", Branch::Warrior),
    ("Crusader", Branch::Warrior),
    ("White Knight", Branch::Warrior),
    ("Dragon Knight", Branch::Warrior),
    ("Hero", Branch::Warrior),
    ("Paladin", Branch::Warrior),
    ("Dark Knight", Branch::Warrior),
    ("Magician", Branch::Magician),
    ("Wizard (Fire,Poison)", Branch::Magician),
    ("Wizard (Ice,Lightning)", Branch::Magician),
    ("Wizard", Branch::Magician),
    ("Cleric", Branch::Magician),
    ("Mage (Fire,Poison)", Branch::Magician),
    ("Mage (Ice,Lightning)", Branch::Magician),
    ("Mage", Branch::Magician),
    ("Priest", Branch::Magician),
    ("Arch Mage", Branch::Magician),
    ("Bishop", Branch::Magician),
    ("Archer", Branch::Bowman),
    ("Bowman", Branch::Bowman),
    ("Hunter", Branch::Bowman),
    ("Crossbowman", Branch::Bowman),
    ("Ranger", Branch::Bowman),
    ("Sniper", Branch::Bowman),
    ("Bowmaster", Branch::Bowman),
    ("Marksman", Branch::Bowman),
    ("Rogue", Branch::Thief),
    ("Thief", Branch::Thief),
    ("Assassin", Branch::Thief),
    ("Bandit", Branch::Thief),
    ("Hermit", Branch::Thief),
    ("Chief Bandit", Branch::Thief),
    ("Night Lord", Branch::Thief),
    ("Shadower", Branch::Thief),
];

/// Below this `ratio` score a read job title names no branch (a wrong branch would turn every piece of advice).
const JOB_MIN_SCORE: f64 = 80.0;

/// The branch of a job title as read, or None when it is not close to any.
pub fn branch_of(job: &str) -> Option<Branch> {
    let key = |s: &str| s.chars().filter(|c| c.is_ascii_alphabetic()).collect::<String>().to_ascii_lowercase();
    let read = key(job);
    if read.is_empty() {
        return None;
    }
    let mut scored: Vec<(f64, Branch)> =
        JOBS.iter().map(|(name, branch)| (crate::market::catalog::ratio(&read, &key(name)), *branch)).collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0));
    let (best, branch) = scored[0];
    // Two branches scoring alike name neither.
    let rival = scored.iter().find(|(_, b)| *b != branch).map_or(0.0, |r| r.0);
    (best >= JOB_MIN_SCORE && best - rival >= 5.0).then_some(branch)
}

/// The four primary stats: what the window shows in total, and the part from AP (the rest is gear).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Primary {
    pub total: u32,
    /// None when the window showed no breakdown (no gear adding to it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<u32>,
}

impl Primary {
    pub fn plain(value: u32) -> Self {
        Self { total: value, base: Some(value) }
    }

    /// Points put in with AP.
    pub fn from_ap(&self) -> u32 {
        self.base.unwrap_or(self.total)
    }
}

/// What the Character Stat window (with DETAIL open) says about a character. Every number the window shows is an
/// Option: None is "not read", never zero.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CharacterStats {
    pub name: String,
    /// The job title as read ("Fighter").
    pub job: String,
    pub branch: Branch,
    pub level: u32,
    #[serde(default)]
    pub hp: Option<(u32, u32)>,
    #[serde(default)]
    pub mp: Option<(u32, u32)>,
    pub str: Primary,
    pub dex: Primary,
    pub int: Primary,
    pub luk: Primary,
    #[serde(default)]
    pub ap_left: Option<u32>,
    /// ATT as the window shows it: min ~ max damage.
    #[serde(default)]
    pub attack: Option<(u32, u32)>,
    #[serde(default)]
    pub weapon_def: Option<u32>,
    #[serde(default)]
    pub magic: Option<u32>,
    #[serde(default)]
    pub magic_def: Option<u32>,
    #[serde(default)]
    pub accuracy: Option<u32>,
    #[serde(default)]
    pub avoidability: Option<u32>,
    #[serde(default)]
    pub speed: Option<u32>,
    #[serde(default)]
    pub jump: Option<u32>,
    /// True for a build made up by `typical`, never read.
    #[serde(default)]
    pub assumed: bool,
}

impl Default for CharacterStats {
    /// A level 30 warrior with a typical build: what features use before any Stat window was read.
    fn default() -> Self {
        Self::typical(Branch::Warrior, 30)
    }
}

impl CharacterStats {
    /// The build most players of the branch have at `level`: the secondary stat about as high as the level's gear
    /// asks (roughly the level plus a few), everything else in the main stat. Not read: `assumed`.
    pub fn typical(branch: Branch, level: u32) -> Self {
        let level = level.max(1);
        let ap = STARTING_AP + AP_PER_LEVEL * (level - 1);
        let mut stats = [BASE_STAT; 4];
        let index = |s: Stat| Stat::ALL.iter().position(|&x| x == s).unwrap_or(0);
        match (branch.main_stat(), branch.secondary_stat()) {
            (Some(main), Some(secondary)) => {
                let second = typical_secondary(branch, level).min(ap);
                stats[index(secondary)] += second;
                stats[index(main)] += ap - second;
            }
            _ => {
                // A beginner: split evenly between STR and DEX, the usual "undecided" spread.
                stats[0] += ap / 2;
                stats[1] += ap - ap / 2;
            }
        }
        let p = |i: usize| Primary::plain(stats[i]);
        let mut out = Self {
            name: String::new(),
            job: branch.class_name().into(),
            branch,
            level,
            hp: None,
            mp: None,
            str: p(0),
            dex: p(1),
            int: p(2),
            luk: p(3),
            ap_left: Some(0),
            attack: None,
            weapon_def: None,
            magic: None,
            magic_def: None,
            accuracy: None,
            avoidability: None,
            speed: Some(100),
            jump: Some(100),
            assumed: true,
        };
        out.accuracy = Some(out.estimated_accuracy());
        out.avoidability = Some(out.estimated_avoidability());
        out
    }

    pub fn stat(&self, stat: Stat) -> Primary {
        match stat {
            Stat::Str => self.str,
            Stat::Dex => self.dex,
            Stat::Int => self.int,
            Stat::Luk => self.luk,
        }
    }

    /// Accuracy from the stats alone (no skills, no gear): DEX x 0.8 + LUK x 0.5 for every branch but magicians,
    /// whose accuracy is INT x 0.5 + LUK x 0.5 (pre-Big Bang formulas).
    pub fn estimated_accuracy(&self) -> u32 {
        let (dex, int, luk) = (self.dex.total as f32, self.int.total as f32, self.luk.total as f32);
        let value = if self.branch.is_magic() { int * 0.5 + luk * 0.5 } else { dex * 0.8 + luk * 0.5 };
        value.floor() as u32
    }

    /// Avoidability from the stats alone: DEX x 0.25 + LUK x 0.5.
    pub fn estimated_avoidability(&self) -> u32 {
        (self.dex.total as f32 * 0.25 + self.luk.total as f32 * 0.5).floor() as u32
    }

    /// Accuracy as read, else estimated.
    pub fn accuracy_or_estimate(&self) -> u32 {
        self.accuracy.unwrap_or_else(|| self.estimated_accuracy())
    }
}

/// The secondary stat a typical player of the branch has at `level`: what the level's gear asks. Pre-Big Bang
/// gear asks its secondary stat at about its level (a level 30 warrior helmet ~DEX 30, a level 35 claw ~DEX 35),
/// never below the first job's requirement.
fn typical_secondary(branch: Branch, level: u32) -> u32 {
    let gear = level.saturating_sub(BASE_STAT);
    match branch {
        // A thief's DEX is also its first job's requirement.
        Branch::Thief | Branch::Bowman => gear.max(25 - BASE_STAT),
        _ => gear,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_typical_build_spends_every_point_of_ap() {
        for branch in [Branch::Warrior, Branch::Magician, Branch::Bowman, Branch::Thief, Branch::Beginner] {
            for level in [1, 10, 30, 70, 120] {
                let s = CharacterStats::typical(branch, level);
                let total: u32 = Stat::ALL.iter().map(|&x| s.stat(x).total).sum();
                assert_eq!(total, 4 * BASE_STAT + STARTING_AP + AP_PER_LEVEL * (level - 1), "{branch:?} {level}");
                assert!(s.assumed);
            }
        }
        let w = CharacterStats::default();
        assert_eq!((w.branch, w.level), (Branch::Warrior, 30));
        assert!(w.str.total > w.dex.total && w.dex.total >= 26);
    }

    #[test]
    fn job_titles_find_their_branch_and_misreads_do_not_guess() {
        assert_eq!(branch_of("Fighter"), Some(Branch::Warrior));
        assert_eq!(branch_of("Crossbowrnan"), Some(Branch::Bowman));
        assert_eq!(branch_of("Wizard (Ice,Lightning)"), Some(Branch::Magician));
        assert_eq!(branch_of("Assasin"), Some(Branch::Thief));
        assert_eq!(branch_of(""), None);
        assert_eq!(branch_of("Xyzzy"), None);
    }

    #[test]
    fn accuracy_follows_the_branch_formula() {
        let mut s = CharacterStats::typical(Branch::Bowman, 30);
        s.dex = Primary::plain(100);
        s.luk = Primary::plain(4);
        assert_eq!(s.estimated_accuracy(), 82);
        s.branch = Branch::Magician;
        s.int = Primary::plain(150);
        assert_eq!(s.estimated_accuracy(), 77);
    }
}
