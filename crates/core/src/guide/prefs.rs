//! What the map guide keeps between runs (the platform saves it: guide.json beside settings.json): the level and job
//! set on the card until the Character Info window is read, where the card was dragged, the boss respawn windows the
//! player set, and the boss timers. Its own file, so the guide never touches the settings' shape; a broken file is a
//! fresh start.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::boss::BossBook;
use super::stats::{Job, MAX_LEVEL};

/// The level the estimates start from before the player sets theirs.
pub const START_LEVEL: u32 = 10;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GuidePrefs {
    pub level: u32,
    pub job: Job,
    /// The player set the level (else `START_LEVEL` stands, and the card says so).
    pub level_set: bool,
    /// Where the card was dragged: its top-left as fractions of the game window.
    pub at: Option<(f32, f32)>,
    /// Respawn windows the player set, in minutes (earliest, latest), by boss name. The data has none.
    pub boss_windows: BTreeMap<String, (f64, f64)>,
    pub bosses: BossBook,
}

impl Default for GuidePrefs {
    fn default() -> Self {
        Self {
            level: START_LEVEL,
            job: Job::Beginner,
            level_set: false,
            at: None,
            boss_windows: BTreeMap::new(),
            bosses: BossBook::new(),
        }
    }
}

impl GuidePrefs {
    pub fn from_json(text: &str) -> Self {
        let mut prefs = serde_json::from_str::<Self>(text).unwrap_or_default();
        prefs.level = prefs.level.clamp(1, MAX_LEVEL);
        prefs.at = prefs.at.filter(|(x, y)| (0.0..=1.0).contains(x) && (0.0..=1.0).contains(y));
        prefs.boss_windows.retain(|_, (low, high)| *low >= 0.0 && high >= low);
        prefs.bosses = BossBook::from_json(&prefs.bosses.to_json());
        prefs
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    /// The level buttons: one down or up, within the game's levels.
    pub fn step_level(&mut self, up: bool) {
        self.level = if up { (self.level + 1).min(MAX_LEVEL) } else { self.level.saturating_sub(1).max(1) };
        self.level_set = true;
    }

    /// `boss`'s window in seconds, as the player set it.
    pub fn window(&self, boss: &str) -> Option<(f64, f64)> {
        self.boss_windows.get(boss).map(|(low, high)| (low * 60.0, high * 60.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefs_survive_a_round_trip_and_bad_values_fall_back() {
        let mut prefs = GuidePrefs { level: 42, job: Job::Thief, level_set: true, ..GuidePrefs::default() };
        prefs.boss_windows.insert("Mano".into(), (45.0, 60.0));
        prefs.bosses.killed("Mano", 100.0);
        assert_eq!(GuidePrefs::from_json(&prefs.to_json()), prefs);
        assert_eq!(prefs.window("Mano"), Some((2700.0, 3600.0)));
        let odd = GuidePrefs::from_json(r#"{"level": 999, "at": [2, 0.5], "boss_windows": {"Mano": [60, 45]}}"#);
        assert_eq!((odd.level, odd.at, odd.boss_windows.len()), (MAX_LEVEL, None, 0));
        assert_eq!(GuidePrefs::from_json("{broken"), GuidePrefs::default());
    }

    #[test]
    fn the_level_buttons_stay_within_the_game() {
        let mut prefs = GuidePrefs { level: 1, ..GuidePrefs::default() };
        prefs.step_level(false);
        assert_eq!((prefs.level, prefs.level_set), (1, true));
        prefs.level = MAX_LEVEL;
        prefs.step_level(true);
        assert_eq!(prefs.level, MAX_LEVEL);
    }
}
