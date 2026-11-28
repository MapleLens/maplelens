//! The player's crafting levels, as the Crafting Journal shows them: each discipline's name with its level beside it.
//!
//! Read from the window's OCR'd lines. No capture of the Journal exists yet, so the layout assumed here (a
//! discipline's name and "Lv. 5" on one line, or the level on the line under it) is a guess to check on the first
//! capture; until a level is read, every recipe counts as within reach.

use std::collections::BTreeMap;

use super::Recipe;
use crate::market::catalog::key;

/// The Journal's disciplines, as the price list names them.
pub const DISCIPLINES: [&str; 6] =
    ["Smithing", "Weaponcrafting", "Tailoring", "Leatherworking", "Woodcrafting", "Arcforge"];

/// Levels by discipline; a discipline not read is not known (not level 0).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Levels {
    by_key: BTreeMap<String, u32>,
}

impl Levels {
    pub fn set(&mut self, discipline: &str, level: u32) {
        self.by_key.insert(key(discipline), level);
    }

    pub fn get(&self, discipline: &str) -> Option<u32> {
        self.by_key.get(&key(discipline)).copied()
    }

    pub fn is_empty(&self) -> bool {
        self.by_key.is_empty()
    }

    /// The recipe's level is reached, or the discipline's level is not known.
    pub fn allows(&self, recipe: &Recipe) -> bool {
        match (self.get(&recipe.discipline), recipe.level) {
            (Some(have), Some(needs)) => have >= needs,
            _ => true,
        }
    }

    /// (discipline, level) in the Journal's order.
    pub fn iter(&self) -> impl Iterator<Item = (&'static str, u32)> + '_ {
        DISCIPLINES.iter().filter_map(|d| Some((*d, self.get(d)?)))
    }
}

/// The level in a line: "Lv. 12", "Lv.12", "LV 12", "Level 12" (OCR may drop the dot or space).
fn level_in(line: &str) -> Option<u32> {
    let lower = line.to_ascii_lowercase();
    let at = lower.find("level").map(|i| i + 5).or_else(|| lower.find("lv").map(|i| i + 2))?;
    let digits: String =
        lower[at..].trim_start_matches(['.', ':', ' ']).chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok().filter(|l| (1..=200).contains(l))
}

/// The disciplines' levels in the Journal's lines, top to bottom.
pub fn levels_from_lines(lines: &[&str]) -> Levels {
    let mut levels = Levels::default();
    for (i, line) in lines.iter().enumerate() {
        let k = key(line);
        let Some(discipline) = DISCIPLINES.iter().find(|d| k.contains(&key(d))) else { continue };
        let next = lines.get(i + 1).filter(|n| !DISCIPLINES.iter().any(|d| key(n).contains(&key(d))));
        if let Some(level) = level_in(line).or_else(|| next.and_then(|n| level_in(n))) {
            levels.set(discipline, level);
        }
    }
    levels
}

/// Whether OCR'd lines look like the Crafting Journal: its title, or most of its disciplines.
pub fn is_journal(lines: &[&str]) -> bool {
    let keys: Vec<String> = lines.iter().map(|l| key(l)).collect();
    keys.iter().any(|k| k.contains("craftingjournal"))
        || DISCIPLINES.iter().filter(|d| keys.iter().any(|k| k.contains(&key(d)))).count() >= 4
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_beside_or_under_their_discipline() {
        let lines = ["Crafting Journal", "Smithing Lv. 12", "Weaponcrafting", "LV 3", "Tailoring", "Arcforge Lv.1"];
        let levels = levels_from_lines(&lines);
        assert_eq!(levels.get("Smithing"), Some(12));
        assert_eq!(levels.get("weaponcrafting"), Some(3));
        assert_eq!(levels.get("Tailoring"), None, "the next line is another discipline");
        assert_eq!(levels.get("Arcforge"), Some(1));
        assert_eq!(levels.iter().map(|(d, _)| d).collect::<Vec<_>>(), ["Smithing", "Weaponcrafting", "Arcforge"]);
        assert!(is_journal(&lines));
        assert!(!is_journal(&["Smithing", "Inventory"]));
    }

    #[test]
    fn a_recipe_out_of_reach() {
        let mut levels = Levels::default();
        let recipe = |discipline: &str, level| Recipe {
            name: "Steel Claw".into(),
            id: None,
            discipline: discipline.into(),
            level,
            qty: 1,
            fee: 0.0,
            exp: None,
            parts: Vec::new(),
        };
        assert!(levels.allows(&recipe("Weaponcrafting", Some(10))), "unknown level: within reach");
        levels.set("Weaponcrafting", 9);
        assert!(!levels.allows(&recipe("Weaponcrafting", Some(10))));
        assert!(levels.allows(&recipe("Weaponcrafting", Some(9))));
        assert!(levels.allows(&recipe("Smithing", Some(50))));
        assert_eq!(level_in("Level: 7"), Some(7));
        assert_eq!(level_in("Smithing"), None);
    }
}
