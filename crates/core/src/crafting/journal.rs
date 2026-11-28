//! The player's crafting levels, as the Crafting Journal shows them: each discipline's name with its level beside it.
//!
//! Read from the window's OCR'd lines. No capture of the Journal exists yet, so the layout assumed here (a
//! discipline's name and "Lv. 5" on one line, or the level on the line under it) is a guess to check on the first
//! capture; until a level is read, every recipe counts as within reach.

use std::collections::BTreeMap;

use super::Recipe;
use crate::geometry::Rect;
use crate::market::catalog::key;
use crate::vision::map_tooltip::TextLine;

/// The Journal's text reaches this many line heights beside its disciplines' names (recipes, parts, fees).
const SIDE_MARGIN_ROWS: i32 = 20;
/// A gap wider than this many line heights ends the window's text.
const MAX_GAP_ROWS: i32 = 6;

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

/// A line that is a discipline's name, with its level or not ("Smithing", "Smithing Lv. 4"); not a chat line that
/// mentions one.
fn is_discipline_line(line: &str) -> bool {
    let k = key(line);
    DISCIPLINES.iter().any(|d| {
        k.strip_prefix(&key(d)).is_some_and(|rest| {
            let rest = rest.strip_prefix("lv").or_else(|| rest.strip_prefix("level")).unwrap_or(rest);
            rest.chars().all(|c| c.is_ascii_digit())
        })
    })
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

fn union(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    Rect::new(x, y, a.right().max(b.right()) - x, a.bottom().max(b.bottom()) - y)
}

/// The Crafting Journal in a frame's OCR'd lines: where its text is, and its lines top to bottom. Its anchors are its
/// title and the disciplines' names (`is_journal`); the text around them, up to a wide gap, is the window's. A guess
/// at the layout, to check on the first capture.
pub fn locate(lines: &[TextLine]) -> Option<(Rect, Vec<String>)> {
    let anchors: Vec<&TextLine> =
        lines.iter().filter(|l| key(&l.text) == "craftingjournal" || is_discipline_line(&l.text)).collect();
    if !is_journal(&anchors.iter().map(|l| l.text.as_str()).collect::<Vec<_>>()) {
        return None;
    }
    let mut area = anchors.iter().map(|l| Rect::new(l.x, l.y, l.w, l.h)).reduce(union)?;
    let row = anchors.iter().map(|l| l.h).max().unwrap_or(10).max(4);
    let (left, right) = (area.x - row * SIDE_MARGIN_ROWS, area.right() + row * SIDE_MARGIN_ROWS);
    let mut beside: Vec<&TextLine> = lines.iter().filter(|l| l.x + l.w >= left && l.x <= right).collect();
    beside.sort_by_key(|l| (l.y, l.x));
    // Grow up and down from the anchors while the gaps stay narrow.
    let mut grew = true;
    while grew {
        grew = false;
        for line in &beside {
            let r = Rect::new(line.x, line.y, line.w, line.h);
            let inside = r.y >= area.y && r.bottom() <= area.bottom() && r.x >= area.x && r.right() <= area.right();
            let near = r.bottom() >= area.y - row * MAX_GAP_ROWS && r.y <= area.bottom() + row * MAX_GAP_ROWS;
            if !inside && near {
                area = union(area, r);
                grew = true;
            }
        }
    }
    let text = beside.iter().filter(|l| l.y >= area.y && l.y + l.h <= area.bottom()).map(|l| l.text.clone()).collect();
    Some((area, text))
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
    fn the_journal_is_its_disciplines_and_the_text_around_them() {
        let at = |text: &str, x: i32, y: i32| TextLine::new(text, x, y, (text.len() * 6) as i32, 11);
        let lines = [
            at("Crafting Journal", 300, 100),
            at("Smithing Lv. 4", 300, 130),
            at("Weaponcrafting Lv. 2", 300, 150),
            at("Tailoring", 300, 170),
            at("Leatherworking", 300, 190),
            at("Steel Claw", 470, 130),
            at("Fee 5,000", 470, 210),
            at("Someone: smithing is fun", 20, 900),
        ];
        let (area, text) = locate(&lines).unwrap();
        assert!(area.x <= 300 && area.right() >= 530 && area.bottom() < 300, "{area:?}");
        assert_eq!(text.len(), 7, "the chat line far below is not the Journal's");
        assert!(locate(&lines[5..]).is_none());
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
