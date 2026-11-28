//! How long each level took (pure): play time from one level up to the next, per character. Only time the session
//! clock counts (the bar in view, EXP coming, not paused) goes in, so a break mid-level does not lengthen it. A level
//! first seen part-way (MapleLens started, or another character logged in, at 40%) is marked partial, with an
//! estimate of the whole: its time scaled by the share it covered.

use serde::{Deserialize, Serialize};

/// A finished level.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LevelTime {
    /// The character, as the status bar names it ("" when it was not read).
    pub character: String,
    /// The level's size in EXP (what tells levels apart without reading the level's number).
    pub needed: u64,
    /// When it was finished (Unix seconds).
    pub ended: f64,
    /// Play time it took (from where it was first seen, when partial).
    pub play_s: f64,
    /// Where the level was first seen, in percent (0: from its start).
    pub from_share: f64,
}

/// A level first seen past this share is partial (a level up is seen within a read or two of its start).
const PARTIAL_SHARE: f64 = 1.0;
/// Under this share covered, an estimate of the whole would be a guess.
const MIN_COVERED: f64 = 20.0;
/// Finished levels kept.
const KEPT: usize = 200;

impl LevelTime {
    pub fn partial(&self) -> bool {
        self.from_share > PARTIAL_SHARE
    }

    /// The whole level's time: as timed, or for a partial one scaled from the share it covered.
    pub fn estimate_s(&self) -> Option<f64> {
        let covered = 100.0 - self.from_share;
        if !self.partial() {
            return Some(self.play_s);
        }
        (covered >= MIN_COVERED).then(|| self.play_s * 100.0 / covered)
    }
}

/// The level being played.
#[derive(Clone, Debug, Default, PartialEq)]
struct Running {
    character: String,
    from_share: f64,
    play_s: f64,
}

/// Times levels as the tracker sees them.
#[derive(Clone, Debug, Default)]
pub struct LevelClock {
    running: Option<Running>,
    character: String,
    pub done: Vec<LevelTime>,
}

impl LevelClock {
    pub fn new(done: Vec<LevelTime>) -> Self {
        Self { done, ..Self::default() }
    }

    /// The character playing, when read: another one starts its level afresh (partial).
    pub fn set_character(&mut self, name: &str) {
        if name != self.character {
            self.character = name.to_string();
            self.running = None;
        }
    }

    /// The bar is followed from `share` percent into a level (the first read, or another character).
    pub fn seen_at(&mut self, share: f64) {
        self.running = Some(Running { character: self.character.clone(), from_share: share, play_s: 0.0 });
    }

    /// Play time that counted.
    pub fn play(&mut self, seconds: f64) {
        if let Some(running) = &mut self.running {
            running.play_s += seconds;
        }
    }

    /// The level of `needed` EXP is done at `now`: timed, and the next starts from 0.
    pub fn level_up(&mut self, needed: u64, now: f64) {
        if let Some(running) = self.running.take() {
            self.done.push(LevelTime {
                character: running.character,
                needed,
                ended: now,
                play_s: running.play_s,
                from_share: running.from_share,
            });
            let over = self.done.len().saturating_sub(KEPT);
            self.done.drain(..over);
        }
        self.seen_at(0.0);
    }

    /// The level going on: (play time so far, where it was first seen).
    pub fn current(&self) -> Option<(f64, f64)> {
        self.running.as_ref().map(|r| (r.play_s, r.from_share))
    }

    /// Whether the level going on is timed at all (the bar has been read since start).
    pub fn is_running(&self) -> bool {
        self.running.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_are_timed_from_level_up_to_level_up() {
        let mut clock = LevelClock::default();
        clock.set_character("Hero");
        clock.seen_at(60.0);
        clock.play(600.0);
        clock.level_up(1_000, 10.0);
        clock.play(900.0);
        clock.level_up(1_400, 20.0);
        let [first, second] = clock.done.as_slice() else { panic!("two levels") };
        assert!(first.partial());
        assert_eq!(first.estimate_s(), Some(1_500.0), "600 s over the last 40%");
        assert!(!second.partial());
        assert_eq!((second.estimate_s(), second.character.as_str(), second.needed), (Some(900.0), "Hero", 1_400));
    }

    #[test]
    fn another_character_stops_the_clock_until_its_bar_is_read() {
        let mut clock = LevelClock::default();
        clock.set_character("Hero");
        clock.seen_at(10.0);
        clock.play(100.0);
        clock.set_character("Mule");
        assert!(!clock.is_running());
        clock.seen_at(97.0);
        clock.play(30.0);
        clock.level_up(500, 1.0);
        assert_eq!(clock.done[0].character, "Mule");
        assert_eq!(clock.done[0].estimate_s(), None, "3% seen: no estimate");
    }
}
