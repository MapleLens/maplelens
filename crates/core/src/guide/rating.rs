//! EXP an hour on a map for a character: estimated from the map's monsters (level, HP, EXP, avoid, defence, spawn
//! points) with the formulas of `stats`, until the player's own play there (5 minutes or more, newest sessions first)
//! replaces the estimate.

use crate::mapinfo::{MapInfo, Mob, data::is_event_mob};
use crate::training::session::Session;

use super::stats::{CharacterStats, Target, seconds_to_kill};

/// The player's own rate counts from this much play on a map.
pub const MEASURED_MIN_S: f64 = 300.0;
/// Walking to the next monster, turning, picking up: seconds a kill, on a map of `DENSE_SPAWNS` spawn points; a map
/// with fewer is walked more, in proportion, up to `MOVE_MAX_S`.
const MOVE_S: f64 = 1.2;
const DENSE_SPAWNS: f64 = 30.0;
const MOVE_MAX_S: f64 = 4.0;
/// The game's EXP rate in MapleStory Classic as far as we know (the data's EXP is what a kill gives).
const EXP_RATE: f64 = 1.0;
/// A monster this many levels above the character is left out: it hits back too hard to be trained on.
const TOO_STRONG: u32 = 15;

/// What a map gives a character in an hour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rating {
    pub exp_per_hour: f64,
    /// Estimated, or the player's own (`measured`).
    pub measured: bool,
    pub kills_per_hour: Option<f64>,
    /// The market value of the drops an hour, where every monster's drops and rates are known.
    pub drops_per_hour: Option<f64>,
}

fn target(mob: &Mob) -> Target {
    Target { level: mob.level, hp: mob.hp, avoid: mob.avoid, defence: mob.defence, magic_defence: mob.magic_defence }
}

/// The estimate for `stats` on `map`: its monsters killed in proportion to their spawn points (bosses, event
/// monsters and those far above the character left out). `drop_value` is a monster's drops' value a kill (None:
/// unknown). None when nothing on the map can be trained on.
pub fn estimate(map: &MapInfo, stats: &CharacterStats, drop_value: impl Fn(&Mob) -> Option<f64>) -> Option<Rating> {
    let mobs: Vec<(&Mob, f64)> = map
        .mobs
        .iter()
        .filter(|m| !m.boss && !is_event_mob(m.id) && m.count > 0 && m.level <= stats.level + TOO_STRONG)
        .filter_map(|m| Some((m, seconds_to_kill(stats, &target(m))?)))
        .collect();
    let spawns: f64 = mobs.iter().map(|(m, _)| f64::from(m.count)).sum();
    if spawns == 0.0 {
        return None;
    }
    let moving = (MOVE_S * DENSE_SPAWNS / spawns).clamp(MOVE_S, MOVE_MAX_S);
    let weight = |m: &Mob| f64::from(m.count) / spawns;
    // An attack that reaches several monsters shares its time between them.
    let seconds: f64 = mobs.iter().map(|(m, s)| weight(m) * (s / stats.targets.max(1.0) + moving)).sum();
    let exp: f64 = mobs.iter().map(|(m, _)| weight(m) * m.exp as f64 * EXP_RATE).sum();
    let kills = 3600.0 / seconds;
    let value: Option<f64> = mobs.iter().map(|(m, _)| Some(weight(m) * drop_value(m)?)).sum();
    Some(Rating {
        exp_per_hour: exp * kills,
        measured: false,
        kills_per_hour: Some(kills),
        drops_per_hour: value.map(|v| v * kills),
    })
}

/// Two names of one map: letters and digits alike (as the training sessions keep them).
pub fn same_map(a: &str, b: &str) -> bool {
    let key =
        |s: &str| s.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect::<String>();
    key(a) == key(b)
}

/// The player's own EXP an hour on `map`: the newest sessions first (the current one leading), until they add up to
/// `MEASURED_MIN_S` of play there; None with less.
pub fn measured<'a>(sessions: impl IntoIterator<Item = &'a Session>, map: &str) -> Option<f64> {
    let (mut active, mut gained) = (0.0, 0u64);
    for session in sessions {
        for stat in session.maps.iter().filter(|m| same_map(&m.map, map)) {
            active += stat.active_s;
            gained += stat.gained;
        }
        if active >= MEASURED_MIN_S {
            return Some(gained as f64 * 3600.0 / active);
        }
    }
    None
}

/// The rating of `map`: the player's own where there is enough of it, else the estimate (drops from the estimate's
/// kill rate, scaled to the measured EXP).
pub fn rate(
    map: &MapInfo,
    stats: &CharacterStats,
    own: Option<f64>,
    drop_value: impl Fn(&Mob) -> Option<f64>,
) -> Option<Rating> {
    let estimate = estimate(map, stats, drop_value);
    match own {
        Some(exp) => {
            let scale = estimate.map(|e| exp / e.exp_per_hour.max(1.0));
            Some(Rating {
                exp_per_hour: exp,
                measured: true,
                kills_per_hour: estimate.and_then(|e| Some(e.kills_per_hour? * scale?)),
                drops_per_hour: estimate.and_then(|e| Some(e.drops_per_hour? * scale?)),
            })
        }
        None => estimate,
    }
}

/// "18.4k", "950", "1.2M": an hourly figure for a card.
pub fn short(value: f64) -> String {
    let value = value.max(0.0);
    if value >= 999_500.0 {
        format!("{:.1}M", value / 1e6)
    } else if value >= 9_995.0 {
        format!("{:.0}k", value / 1e3)
    } else if value >= 999.5 {
        format!("{:.1}k", value / 1e3)
    } else {
        format!("{value:.0}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::guide::stats::Job;
    use crate::training::session::MapStat;

    fn mob(name: &str, level: u32, hp: u64, exp: u64, count: u32) -> Mob {
        Mob { id: level, name: name.into(), level, hp, exp, count, ..Mob::default() }
    }

    fn field(mobs: Vec<Mob>) -> MapInfo {
        MapInfo { name: "Field".into(), mobs, ..MapInfo::default() }
    }

    #[test]
    fn more_exp_for_the_same_work_rates_higher() {
        let stats = CharacterStats::typical(Job::Warrior, 20);
        let poor = estimate(&field(vec![mob("Stump", 10, 200, 10, 20)]), &stats, |_| None).unwrap();
        let rich = estimate(&field(vec![mob("Stump", 10, 200, 20, 20)]), &stats, |_| None).unwrap();
        assert!((rich.exp_per_hour - 2.0 * poor.exp_per_hour).abs() < 1e-6);
        assert!(!rich.measured && rich.drops_per_hour.is_none());
    }

    #[test]
    fn the_estimate_follows_the_formulas() {
        let stats = CharacterStats {
            damage: (100.0, 100.0),
            skill: 1.0,
            targets: 1.0,
            attack_s: 1.0,
            ..CharacterStats::typical(Job::Warrior, 20)
        };
        // 30 spawns of a monster two hits kill: 2 s attacking + 1.2 s walking a kill.
        let map = field(vec![mob("Slime", 10, 150, 16, 30)]);
        let rating = estimate(&map, &stats, |_| Some(5.0)).unwrap();
        let kills = 3600.0 / 3.2;
        assert!((rating.kills_per_hour.unwrap() - kills).abs() < 1e-6);
        assert!((rating.exp_per_hour - 16.0 * kills).abs() < 1e-6);
        assert!((rating.drops_per_hour.unwrap() - 5.0 * kills).abs() < 1e-6);
        // A sparse map is walked more.
        let sparse = estimate(&field(vec![mob("Slime", 10, 150, 16, 10)]), &stats, |_| None).unwrap();
        assert!(sparse.exp_per_hour < rating.exp_per_hour);
    }

    #[test]
    fn bosses_and_monsters_far_above_count_for_nothing() {
        let stats = CharacterStats::typical(Job::Thief, 20);
        let boss = Mob { boss: true, ..mob("Mano", 20, 7420, 148, 1) };
        assert_eq!(estimate(&field(vec![boss.clone()]), &stats, |_| None), None);
        assert_eq!(estimate(&field(vec![mob("Drake", 40, 5000, 300, 10)]), &stats, |_| None), None);
        let with_boss = estimate(&field(vec![boss, mob("Snail", 1, 8, 3, 10)]), &stats, |_| None).unwrap();
        let without = estimate(&field(vec![mob("Snail", 1, 8, 3, 10)]), &stats, |_| None).unwrap();
        assert_eq!(with_boss, without);
    }

    #[test]
    fn the_players_own_rate_replaces_the_estimate_after_five_minutes() {
        let session = |map: &str, active_s, gained| Session {
            maps: vec![MapStat { map: map.into(), active_s, gained }],
            ..Session::default()
        };
        let now = session("Ant Tunnel I", 200.0, 1000);
        let before = [session("Ant Tunnel I", 200.0, 3000), session("Ant Tunnel I", 600.0, 99_999)];
        // 400 s with the newest two: 4,000 EXP in 400 s; the oldest is not needed.
        let all: Vec<&Session> = std::iter::once(&now).chain(before.iter()).collect();
        assert_eq!(measured(all.iter().copied(), "Ant Tunnel I"), Some(36_000.0));
        assert_eq!(measured([&now], "Ant Tunnel I"), None, "under five minutes");
        let stats = CharacterStats::typical(Job::Bowman, 30);
        let map = field(vec![mob("Zombie Mushroom", 24, 1000, 42, 20)]);
        let rating = rate(&map, &stats, Some(36_000.0), |_| Some(10.0)).unwrap();
        assert!(rating.measured && rating.exp_per_hour == 36_000.0);
        let estimated = estimate(&map, &stats, |_| Some(10.0)).unwrap();
        let ratio = rating.drops_per_hour.unwrap() / estimated.drops_per_hour.unwrap();
        assert!((ratio - 36_000.0 / estimated.exp_per_hour).abs() < 1e-9, "drops scaled to the measured EXP");
    }

    #[test]
    fn hourly_figures_are_short() {
        assert_eq!(short(950.0), "950");
        assert_eq!(short(1234.0), "1.2k");
        assert_eq!(short(18_400.0), "18k");
        assert_eq!(short(1_260_000.0), "1.3M");
    }
}
