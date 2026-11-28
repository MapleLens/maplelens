//! The character the estimates are made for, and the classic hit-chance and damage formulas, written from their public
//! descriptions (fan wikis and guides of the pre-Big Bang game, in our own words). They are estimates: the maps are
//! ranked by them until the player's own EXP an hour on a map replaces its number.
//!
//! The character session's reader fills a `CharacterReading` (level, job, accuracy, damage range) as far as it can
//! read the Character Info window; `CharacterStats::from_reading` fills the rest from a typical build of that job and
//! level (`typical`).

use serde::{Deserialize, Serialize};

/// The five classes of the classic game.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Job {
    #[default]
    Beginner,
    Warrior,
    Magician,
    Bowman,
    Thief,
}

impl Job {
    pub const ALL: [Job; 5] = [Job::Beginner, Job::Warrior, Job::Magician, Job::Bowman, Job::Thief];

    pub fn name(self) -> &'static str {
        match self {
            Job::Beginner => "Beginner",
            Job::Warrior => "Warrior",
            Job::Magician => "Magician",
            Job::Bowman => "Bowman",
            Job::Thief => "Thief",
        }
    }

    /// The job a Character Info reading names ("Spearman", "Cleric", ...): its class.
    pub fn of(name: &str) -> Option<Job> {
        let name = name.trim().to_lowercase();
        let classes: [(Job, &[&str]); 5] = [
            (Job::Beginner, &["beginner"]),
            (Job::Warrior, &["warrior", "fighter", "page", "spearman", "crusader", "white knight", "dragon knight"]),
            (Job::Magician, &["magician", "wizard", "cleric", "mage", "priest"]),
            (Job::Bowman, &["bowman", "hunter", "crossbow", "archer", "ranger", "sniper"]),
            (Job::Thief, &["thief", "assassin", "bandit", "hermit", "chief bandit"]),
        ];
        classes.iter().find(|(_, names)| names.iter().any(|n| name.contains(n))).map(|(job, _)| *job)
    }

    /// The next one, for the guide card's job button.
    pub fn next(self) -> Job {
        let at = Job::ALL.iter().position(|j| *j == self).unwrap_or(0);
        Job::ALL[(at + 1) % Job::ALL.len()]
    }

    fn magic(self) -> bool {
        self == Job::Magician
    }
}

/// What the Character Info window gave (the character session's reader); None where it could not read a value.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CharacterReading {
    pub level: Option<u32>,
    pub job: Option<Job>,
    /// The window's ACC (physical accuracy).
    pub accuracy: Option<u32>,
    /// The window's attack range, min to max ("ATT 120 ~ 180").
    pub damage: Option<(u32, u32)>,
}

/// The character an estimate is made for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CharacterStats {
    pub level: u32,
    pub job: Job,
    /// Physical accuracy; for a magician, the accuracy of its spells (`magic_accuracy`).
    pub accuracy: f64,
    /// One plain hit's damage range on a monster without defence, min to max.
    pub damage: (f64, f64),
    /// The usual attack's damage as a multiple of one plain hit (a skill's percent, several lines summed).
    pub skill: f64,
    /// Monsters one attack reaches on average.
    pub targets: f64,
    /// Seconds an attack takes.
    pub attack_s: f64,
}

/// The highest level the estimates are made for (the guide's level button stops there).
pub const MAX_LEVEL: u32 = 200;
/// Every character starts with 25 points over the four stats and gets 5 a level (public descriptions of the game).
const START_POINTS: f64 = 25.0;
const POINTS_A_LEVEL: f64 = 5.0;
/// A stat nobody raises stays at its least.
const LEAST: f64 = 4.0;
/// A typical weapon's attack (or a wand's magic) at a level: about 17 at 10, 40 at 30, 55 at 50 on the lists of
/// classic weapons by their level requirement, gloves and scrolls left out.
const WEAPON_BASE: f64 = 17.0;
const WEAPON_A_LEVEL: f64 = 0.75;
/// Mastery: 10% without a mastery skill; 60% once it is maxed, which typical builds reach between levels 30 and 50.
const MASTERY_FROM: (u32, f64) = (30, 0.1);
const MASTERY_TO: (u32, f64) = (50, 0.6);
/// Accuracy from stats (public formula): DEX 0.8 a point, LUK 0.5; equipment adds about half the level.
const ACC_DEX: f64 = 0.8;
const ACC_LUK: f64 = 0.5;
const ACC_GEAR_A_LEVEL: f64 = 0.5;
/// An attack's animation with a typical weapon (a "normal" speed), in seconds.
const ATTACK_S: f64 = 0.75;

impl CharacterStats {
    /// A typical build of `job` at `level`: every point into the main stat but what the secondary one needs (the
    /// usual "pure" build), a weapon of the level, and the job's usual attacking skill.
    pub fn typical(job: Job, level: u32) -> Self {
        let level = level.clamp(1, MAX_LEVEL);
        let l = f64::from(level);
        let points = START_POINTS + POINTS_A_LEVEL * (l - 1.0);
        // The secondary stat: what the job's weapons ask for, growing with the level.
        let secondary = match job {
            Job::Beginner | Job::Warrior | Job::Magician => LEAST + l / 2.0,
            Job::Bowman => LEAST + l / 3.0,
            Job::Thief => 25.0 + l / 4.0,
        };
        let main = points - secondary - 2.0 * LEAST;
        let weapon = WEAPON_BASE + WEAPON_A_LEVEL * l;
        let mastery = mastery(level);
        // (main stat's multiplier, which of the two feeds accuracy as DEX, as LUK)
        let (damage, accuracy) = match job {
            Job::Magician => {
                // Spells: (MATK^2 / 1000 + MATK) / 30 + INT / 200 at most, MATK being INT plus the wand's magic.
                let matk = main + weapon;
                let max = (matk * matk / 1000.0 + matk) / 30.0 + main / 200.0;
                let min = (matk * matk / 1000.0 + matk * mastery * 0.9) / 30.0 + main / 200.0;
                ((min, max), magic_accuracy(main, secondary))
            }
            _ => {
                let (multiplier, dex, luk) = match job {
                    Job::Bowman => (3.4, main, LEAST),
                    Job::Thief => (3.6, secondary, main),
                    _ => (4.0, secondary, LEAST),
                };
                // Thieves' claws add STR and DEX; the others the secondary stat.
                let extra = if job == Job::Thief { secondary + LEAST } else { secondary };
                let max = (main * multiplier + extra) * weapon / 100.0;
                let min = (main * multiplier * 0.9 * mastery + extra) * weapon / 100.0;
                ((min, max), dex * ACC_DEX + luk * ACC_LUK + ACC_GEAR_A_LEVEL * l)
            }
        };
        let (skill, targets) = usual_attack(job, level);
        Self { level, job, accuracy, damage, skill, targets, attack_s: ATTACK_S }
    }

    /// What was read, the rest from the typical build of the job and level read (else `level` and `job`).
    pub fn from_reading(reading: &CharacterReading, level: u32, job: Job) -> Self {
        let mut stats = Self::typical(reading.job.unwrap_or(job), reading.level.unwrap_or(level));
        if let Some(accuracy) = reading.accuracy {
            stats.accuracy = f64::from(accuracy);
        }
        // The window's range is the weapon's: a magician's spells are worked out from INT, not from it.
        let weapon = stats.job != Job::Magician;
        if let Some((min, max)) = reading.damage.filter(|(min, max)| weapon && max >= min && *max > 0) {
            stats.damage = (f64::from(min), f64::from(max));
        }
        stats
    }
}

fn mastery(level: u32) -> f64 {
    let (from, low) = MASTERY_FROM;
    let (to, high) = MASTERY_TO;
    let t = (f64::from(level.saturating_sub(from)) / f64::from(to - from)).min(1.0);
    low + (high - low) * t
}

/// Magicians' spells aim with INT and LUK (public formula: a tenth of each).
fn magic_accuracy(int: f64, luk: f64) -> f64 {
    int / 10.0 + luk / 10.0
}

/// The job's usual attack at a level: (multiple of a plain hit, monsters reached). First-job skills from level 10
/// (Power Strike, Magic Claw's two lines, Double Shot, Lucky Seven's two stars), and from 30 the second job's
/// attacks that reach a few monsters at once.
fn usual_attack(job: Job, level: u32) -> (f64, f64) {
    if level < 10 || job == Job::Beginner {
        return (1.0, 1.0);
    }
    let second = level >= 30;
    match job {
        Job::Warrior if second => (2.0, 2.5), // Slash Blast-like sweeps between Power Strikes
        Job::Warrior => (2.6, 1.0),
        Job::Magician if second => (60.0, 2.0), // a spell's basic attack, several monsters
        Job::Magician => (2.0 * 40.0, 1.0),     // Magic Claw: two lines of a 40 basic attack
        Job::Bowman if second => (2.6, 1.5),
        Job::Bowman => (2.0 * 1.3, 1.0),
        Job::Thief if second => (3.0, 1.2),
        _ => (2.0 * 1.5, 1.0),
    }
}

/// A monster as the formulas need it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Target {
    pub level: u32,
    pub hp: u64,
    pub avoid: u32,
    pub defence: u32,
    pub magic_defence: u32,
}

/// Below this share of what a sure hit needs, nothing hits (the public description's lower bound).
const HIT_FLOOR: f64 = 0.41;
/// Monster defence takes off between 50% and 60% of itself from each hit (public description): the middle.
const DEFENCE_SHARE: f64 = 0.55;
/// Each level the monster is above the character takes 1% off the damage.
const LEVEL_PENALTY: f64 = 0.01;
/// A magician misses a monster above its level this much more a level (spells rarely miss otherwise).
const MAGIC_MISS_A_LEVEL: f64 = 0.02;

/// The chance one attack hits `target`.
pub fn hit_chance(stats: &CharacterStats, target: &Target) -> f64 {
    let above = f64::from(target.level.saturating_sub(stats.level));
    if stats.job.magic() {
        return (1.0 - MAGIC_MISS_A_LEVEL * above).clamp(0.0, 1.0);
    }
    // Accuracy for a sure hit (public formula): (55 + 2 x levels above) x avoid / 15.
    let needed = (55.0 + 2.0 * above) * f64::from(target.avoid) / 15.0;
    if needed <= 0.0 || stats.accuracy >= needed {
        return 1.0;
    }
    ((stats.accuracy - HIT_FLOOR * needed) / ((1.0 - HIT_FLOOR) * needed)).clamp(0.0, 1.0)
}

/// The mean damage one attack that hits does to `target` (at least 1 a hit).
pub fn damage_per_hit(stats: &CharacterStats, target: &Target) -> f64 {
    let defence = f64::from(if stats.job.magic() { target.magic_defence } else { target.defence });
    let above = f64::from(target.level.saturating_sub(stats.level));
    let mean = (stats.damage.0 + stats.damage.1) / 2.0 * stats.skill;
    ((mean - defence * DEFENCE_SHARE) * (1.0 - LEVEL_PENALTY * above).max(0.0)).max(1.0)
}

/// Seconds of attacking one kill of `target` takes, misses included (None: it is never hit).
pub fn seconds_to_kill(stats: &CharacterStats, target: &Target) -> Option<f64> {
    let chance = hit_chance(stats, target);
    (chance > 0.0).then(|| {
        let hits = (target.hp as f64 / damage_per_hit(stats, target)).ceil().max(1.0);
        hits / chance * stats.attack_s
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snail() -> Target {
        Target { level: 1, hp: 8, avoid: 0, defence: 0, magic_defence: 0 }
    }

    #[test]
    fn a_monster_without_avoid_is_always_hit() {
        let stats = CharacterStats::typical(Job::Warrior, 10);
        assert_eq!(hit_chance(&stats, &snail()), 1.0);
    }

    #[test]
    fn the_hit_chance_follows_the_accuracy_formula() {
        let stats = CharacterStats { accuracy: 50.0, ..CharacterStats::typical(Job::Warrior, 20) };
        // Level 20 against avoid 15 at the same level: 55 accuracy for a sure hit.
        let target = Target { level: 20, hp: 500, avoid: 15, defence: 0, magic_defence: 0 };
        let chance = hit_chance(&stats, &target);
        assert!((chance - (50.0 - 0.41 * 55.0) / (0.59 * 55.0)).abs() < 1e-9, "{chance}");
        assert_eq!(hit_chance(&CharacterStats { accuracy: 55.0, ..stats }, &target), 1.0);
        assert_eq!(hit_chance(&CharacterStats { accuracy: 20.0, ..stats }, &target), 0.0, "under 41% of it");
        // Five levels above: 65 is needed.
        let higher = Target { level: 25, ..target };
        assert!(hit_chance(&CharacterStats { accuracy: 55.0, ..stats }, &higher) < 1.0);
    }

    #[test]
    fn defence_and_levels_above_cut_the_damage() {
        let stats = CharacterStats { damage: (100.0, 200.0), skill: 1.0, ..CharacterStats::typical(Job::Warrior, 20) };
        let plain = Target { level: 20, hp: 1000, avoid: 0, defence: 0, magic_defence: 0 };
        assert_eq!(damage_per_hit(&stats, &plain), 150.0);
        assert_eq!(damage_per_hit(&stats, &Target { defence: 100, ..plain }), 150.0 - 55.0);
        assert!((damage_per_hit(&stats, &Target { level: 30, ..plain }) - 135.0).abs() < 1e-9);
        assert_eq!(damage_per_hit(&stats, &Target { defence: 10_000, ..plain }), 1.0, "at least 1");
        // Magic defence counts for a magician, weapon defence does not.
        let mage = CharacterStats { job: Job::Magician, ..stats };
        assert_eq!(damage_per_hit(&mage, &Target { defence: 100, ..plain }), 150.0);
        assert_eq!(damage_per_hit(&mage, &Target { magic_defence: 100, ..plain }), 95.0);
    }

    #[test]
    fn kills_take_whole_hits_and_misses_slow_them() {
        let stats = CharacterStats {
            damage: (100.0, 100.0),
            skill: 1.0,
            attack_s: 1.0,
            ..CharacterStats::typical(Job::Thief, 20)
        };
        let target = Target { level: 1, hp: 250, avoid: 0, defence: 0, magic_defence: 0 };
        assert_eq!(seconds_to_kill(&stats, &target), Some(3.0));
        let never = Target { avoid: 1000, ..target };
        assert_eq!(seconds_to_kill(&CharacterStats { accuracy: 1.0, ..stats }, &never), None);
    }

    #[test]
    fn typical_builds_grow_with_the_level() {
        for job in Job::ALL {
            let (low, high) = (CharacterStats::typical(job, 15), CharacterStats::typical(job, 60));
            assert!(high.damage.1 > low.damage.1, "{job:?}");
            assert!(high.damage.0 <= high.damage.1 && low.damage.0 <= low.damage.1, "{job:?}");
            assert!(high.accuracy >= low.accuracy, "{job:?}");
        }
        // A level 30 warrior hits a plain monster for a few hundred with Power Strike's or a sweep's multiple.
        let warrior = CharacterStats::typical(Job::Warrior, 30);
        assert!((80.0..400.0).contains(&warrior.damage.1), "{:?}", warrior.damage);
    }

    #[test]
    fn what_was_read_replaces_the_typical_build() {
        let reading = CharacterReading { level: Some(42), accuracy: Some(120), damage: Some((300, 500)), job: None };
        let stats = CharacterStats::from_reading(&reading, 10, Job::Bowman);
        assert_eq!((stats.level, stats.job, stats.accuracy, stats.damage), (42, Job::Bowman, 120.0, (300.0, 500.0)));
        let typical = CharacterStats::from_reading(&CharacterReading::default(), 10, Job::Bowman);
        assert_eq!(typical, CharacterStats::typical(Job::Bowman, 10));
    }

    #[test]
    fn jobs_are_told_by_their_advancements() {
        assert_eq!(Job::of("Spearman"), Some(Job::Warrior));
        assert_eq!(Job::of("Cleric"), Some(Job::Magician));
        assert_eq!(Job::of("Crossbowman"), Some(Job::Bowman));
        assert_eq!(Job::of("Bandit"), Some(Job::Thief));
        assert_eq!(Job::of("Pirate"), None);
        assert_eq!(Job::Thief.next(), Job::Beginner);
    }
}
