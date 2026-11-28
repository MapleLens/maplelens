//! Boss timers: on a map the data places a boss on (MapleStory Classic World marks its bosses: Mano, Stumpy,
//! Mushmom, ...), the time since the kill the player saw on each channel, and the respawn window, earliest to latest.
//! The data has no respawn times, so a window is the player's (edited in settings.json) or learnt from the kills seen:
//! two kills on one channel make a gap, and the window is the shortest to the longest gap seen. Local only.
//!
//! A kill is the boss's EXP arriving at once (`kill_from_gain`), or the card's "Killed now".

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::mapinfo::Mob;

/// The game's channels.
pub const CHANNELS: u8 = 20;
/// Gaps longer than this are not one respawn (the channel was left alone; the boss sat unkilled).
const MAX_GAP_S: f64 = 6.0 * 3600.0;
/// Gaps kept per boss: the window follows the latest.
const GAPS_KEPT: usize = 8;
/// A kill seen again within this long is the same kill (EXP and a press).
const SAME_KILL_S: f64 = 60.0;
/// A party shares the boss's EXP: a kill gives at least this share of it to the player...
const BOSS_SHARE: f64 = 0.5;
/// ...and more than this many of the map's other monsters at once could not.
const OTHERS_AT_ONCE: f64 = 3.0;
/// A kill is forgotten after a day: the next is surely spawned by then.
const FORGET_S: f64 = 24.0 * 3600.0;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BossBook {
    /// The channel the player says they are on.
    pub channel: u8,
    /// The last kill per boss and channel (Unix seconds).
    kills: BTreeMap<String, BTreeMap<u8, f64>>,
    /// Gaps between two kills on one channel, per boss, newest last.
    gaps: BTreeMap<String, Vec<f64>>,
}

/// Where a channel's boss stands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Due {
    /// No window known: only the time since the kill.
    Unknown,
    /// Not before `in_s` seconds from now.
    Waiting { in_s: f64 },
    /// Between its earliest and latest: up to `left_s` more.
    Window { left_s: f64 },
    /// Past the latest: surely up (or killed by someone else).
    Up,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Timer {
    pub channel: u8,
    pub since_s: f64,
    pub due: Due,
}

impl Default for BossBook {
    fn default() -> Self {
        Self { channel: 1, kills: BTreeMap::new(), gaps: BTreeMap::new() }
    }
}

impl BossBook {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn from_json(text: &str) -> Self {
        serde_json::from_str::<Self>(text).ok().filter(|b| (1..=CHANNELS).contains(&b.channel)).unwrap_or_default()
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// The channel button: one up or down, round the ends.
    pub fn step_channel(&mut self, up: bool) {
        let at = self.channel.clamp(1, CHANNELS);
        self.channel = if up { at % CHANNELS + 1 } else { (at + CHANNELS - 2) % CHANNELS + 1 };
    }

    /// `boss` killed on the player's channel at `now`; false when that kill was counted already.
    pub fn killed(&mut self, boss: &str, now: f64) -> bool {
        let channel = self.channel;
        let kills = self.kills.entry(boss.to_string()).or_default();
        if let Some(&last) = kills.get(&channel) {
            let gap = now - last;
            if gap < SAME_KILL_S {
                return false;
            }
            if gap <= MAX_GAP_S {
                let gaps = self.gaps.entry(boss.to_string()).or_default();
                gaps.push(gap);
                let over = gaps.len().saturating_sub(GAPS_KEPT);
                gaps.drain(..over);
            }
        }
        kills.insert(channel, now);
        true
    }

    /// The respawn window learnt from the gaps seen (two at least): shortest to longest, in seconds.
    pub fn learnt(&self, boss: &str) -> Option<(f64, f64)> {
        let gaps = self.gaps.get(boss).filter(|g| g.len() >= 2)?;
        let low = gaps.iter().copied().fold(f64::INFINITY, f64::min);
        Some((low, gaps.iter().copied().fold(0.0, f64::max)))
    }

    /// Every channel's timer for `boss` (the player's channel first), with `window` (seconds, earliest to latest)
    /// when the player set one, else the learnt one.
    pub fn timers(&self, boss: &str, window: Option<(f64, f64)>, now: f64) -> Vec<Timer> {
        let window = window.or_else(|| self.learnt(boss));
        let Some(kills) = self.kills.get(boss) else { return Vec::new() };
        let mut timers: Vec<Timer> = kills
            .iter()
            .filter(|&(_, &at)| now - at < FORGET_S && now >= at)
            .map(|(&channel, &at)| {
                let since_s = now - at;
                let due = match window {
                    None => Due::Unknown,
                    Some((earliest, _)) if since_s < earliest => Due::Waiting { in_s: earliest - since_s },
                    Some((_, latest)) if since_s <= latest => Due::Window { left_s: latest - since_s },
                    Some(_) => Due::Up,
                };
                Timer { channel, since_s, due }
            })
            .collect();
        timers.sort_by_key(|t| (t.channel != self.channel, t.channel));
        timers
    }
}

/// The boss whose kill an EXP gain of `gain` at once is, on a map with `mobs`: at least half the boss's EXP (a party
/// shares it) and more than a few of the map's other monsters could give together.
pub fn kill_from_gain(mobs: &[Mob], gain: u64) -> Option<&Mob> {
    let others = mobs.iter().filter(|m| !m.boss).map(|m| m.exp).max().unwrap_or(0) as f64;
    let gain = gain as f64;
    mobs.iter()
        .filter(|m| m.boss && m.exp > 0)
        .filter(|m| gain >= BOSS_SHARE * m.exp as f64 && gain > OTHERS_AT_ONCE * others)
        .max_by_key(|m| m.exp)
}

/// "52m", "1h 05m": a timer's figure.
pub fn minutes_text(seconds: f64) -> String {
    let minutes = (seconds.max(0.0) / 60.0).round() as u64;
    if minutes >= 60 { format!("{}h {:02}m", minutes / 60, minutes % 60) } else { format!("{minutes}m") }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: f64 = 60.0;

    #[test]
    fn a_kill_starts_its_channels_timer() {
        let mut book = BossBook::new();
        book.channel = 3;
        assert!(book.killed("Mano", 1000.0));
        assert!(!book.killed("Mano", 1030.0), "the EXP and a press: one kill");
        let timers = book.timers("Mano", Some((45.0 * MIN, 60.0 * MIN)), 1000.0 + 10.0 * MIN);
        assert_eq!(timers, [Timer { channel: 3, since_s: 10.0 * MIN, due: Due::Waiting { in_s: 35.0 * MIN } }]);
        let later = book.timers("Mano", Some((45.0 * MIN, 60.0 * MIN)), 1000.0 + 50.0 * MIN);
        assert_eq!(later[0].due, Due::Window { left_s: 10.0 * MIN });
        assert_eq!(book.timers("Mano", Some((45.0 * MIN, 60.0 * MIN)), 1000.0 + 61.0 * MIN)[0].due, Due::Up);
        assert_eq!(book.timers("Mano", None, 1000.0 + 61.0 * MIN)[0].due, Due::Unknown);
        assert!(book.timers("Mano", None, 1000.0 + 25.0 * 3600.0).is_empty(), "a day later it is forgotten");
    }

    #[test]
    fn the_window_is_learnt_from_the_gaps_seen() {
        let mut book = BossBook::new();
        book.killed("Stumpy", 0.0);
        book.killed("Stumpy", 50.0 * MIN);
        assert_eq!(book.learnt("Stumpy"), None, "one gap is no window");
        book.killed("Stumpy", 50.0 * MIN + 58.0 * MIN);
        assert_eq!(book.learnt("Stumpy"), Some((50.0 * MIN, 58.0 * MIN)));
        // A gap of a whole night is not a respawn.
        book.killed("Stumpy", 20.0 * 3600.0);
        assert_eq!(book.learnt("Stumpy"), Some((50.0 * MIN, 58.0 * MIN)));
        // The player's window wins over the learnt one.
        let now = 20.0 * 3600.0 + 30.0 * MIN;
        assert_eq!(
            book.timers("Stumpy", Some((20.0 * MIN, 40.0 * MIN)), now)[0].due,
            Due::Window { left_s: 10.0 * MIN }
        );
    }

    #[test]
    fn channels_have_their_own_timers_and_the_players_comes_first() {
        let mut book = BossBook::new();
        book.channel = 5;
        book.killed("Mushmom", 0.0);
        book.step_channel(true);
        assert_eq!(book.channel, 6);
        book.killed("Mushmom", 100.0);
        let order: Vec<u8> = book.timers("Mushmom", None, 200.0).iter().map(|t| t.channel).collect();
        assert_eq!(order, [6, 5]);
        book.channel = CHANNELS;
        book.step_channel(true);
        assert_eq!(book.channel, 1);
        book.step_channel(false);
        assert_eq!(book.channel, CHANNELS);
    }

    #[test]
    fn the_book_is_kept_as_json() {
        let mut book = BossBook::new();
        book.killed("Mano", 10.0);
        assert_eq!(BossBook::from_json(&book.to_json()), book);
        assert_eq!(BossBook::from_json("{broken"), BossBook::new());
    }

    #[test]
    fn a_boss_kill_is_its_exp_at_once() {
        let mob = |name: &str, exp, boss| Mob { name: name.into(), exp, boss, count: 1, ..Mob::default() };
        let mobs = [mob("Snail", 3, false), mob("Slime", 10, false), mob("Mano", 148, true)];
        assert_eq!(kill_from_gain(&mobs, 148).map(|m| m.name.as_str()), Some("Mano"));
        assert_eq!(kill_from_gain(&mobs, 80).map(|m| m.name.as_str()), Some("Mano"), "shared with a party");
        assert_eq!(kill_from_gain(&mobs, 30), None, "three slimes at once");
        assert_eq!(kill_from_gain(&mobs[..2], 500), None, "no boss here");
    }

    #[test]
    fn timer_figures_read_as_minutes() {
        assert_eq!(minutes_text(52.0 * MIN), "52m");
        assert_eq!(minutes_text(65.0 * MIN), "1h 05m");
    }
}
