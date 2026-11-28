//! Name -> Item lookup that tolerates misreads ('Emerald 0re', stray punctuation, case, unknown glyphs '?').

use std::collections::HashMap;
use std::sync::Arc;

use super::models::Item;
use crate::config::{FUZZY_MARGIN, MIN_MATCH_SCORE, VARIANT_MIN_SCORE};

/// Read text without trailing one- or two-character junk ('Kitty Camping Hat ii' -> 'Kitty Camping Hat').
pub fn clean_title(text: &str) -> String {
    let trimmed = text.trim();
    let mut end = trimmed;
    // Drop " xy" tails (1-2 of [A-Za-z0-9|!] after whitespace) while there are any.
    while let Some(space) = end.rfind(char::is_whitespace) {
        let tail = &end[space..].trim_start();
        let junk = (1..=2).contains(&tail.chars().count())
            && tail.chars().all(|c| c.is_ascii_alphanumeric() || c == '|' || c == '!');
        if !junk {
            break;
        }
        end = end[..space].trim_end();
    }
    if end.is_empty() { trimmed.to_string() } else { end.to_string() }
}

/// `text` without a trailing gender mark ('Undershirt (M)'), however the parentheses were read ('lM?', 'IF)'): the
/// catalog names the item without it.
pub fn without_gender(text: &str) -> String {
    let trimmed = text.trim_end();
    let Some(space) = trimmed.rfind(char::is_whitespace) else { return trimmed.to_string() };
    let tail = &trimmed[space..].trim_start();
    let gender = tail.chars().filter(|c| matches!(c, 'M' | 'F')).count() == 1
        && (1..=4).contains(&tail.chars().count())
        && tail.chars().all(|c| matches!(c, 'M' | 'F') || GENDER_BRACKETS.contains(c));
    if gender { trimmed[..space].trim_end().to_string() } else { trimmed.to_string() }
}

/// `text` without a trailing enhancement mark ('Steel Pow (+3)'), however it was read ('1+3)', '(+3'): the catalog
/// names the unenhanced item.
pub fn without_enhancement(text: &str) -> String {
    let trimmed = text.trim_end();
    let Some(space) = trimmed.rfind(char::is_whitespace) else { return trimmed.to_string() };
    let tail = trimmed[space..].trim_start();
    let mark = tail.contains('+')
        && tail.chars().count() <= 6
        && tail.chars().all(|c| c.is_ascii_digit() || c == '+' || ENHANCEMENT_BRACKETS.contains(c));
    if mark { trimmed[..space].trim_end().to_string() } else { trimmed.to_string() }
}

/// What the parentheses around an enhancement read as.
const ENHANCEMENT_BRACKETS: &str = "()[]{}|lI!?K";

/// What the parentheses around a gender mark read as.
const GENDER_BRACKETS: &str = "()[]{}|lI1!?K";

/// An item name with this many digits has a number that identifies it (coupons by their value).
const NUMBER_DIGITS: usize = 3;

fn has_number(name: &str) -> bool {
    name.chars().filter(char::is_ascii_digit).count() >= NUMBER_DIGITS
}

/// The numbers written in `text` ('(10,000)' -> ["10,000"]).
fn numbers(text: &str) -> Vec<String> {
    text.split(|c: char| !(c.is_ascii_digit() || c == ','))
        .map(|run| run.trim_matches(',').to_string())
        .filter(|run| run.chars().any(|c| c.is_ascii_digit()))
        .collect()
}

/// Do the numbers of a read name and an item's name agree? Exactly, or digit for digit when the read lost its
/// commas (OCR drops them; it does not move them).
fn same_numbers(read: &str, name: &str) -> bool {
    let (read, name) = (numbers(read), numbers(name));
    read == name
        || (read.iter().all(|n| !n.contains(','))
            && read.iter().map(|n| n.replace(',', "")).eq(name.iter().map(|n| n.replace(',', ""))))
}

/// Lowercase letters and digits only: what two spellings of one name have in common.
fn key(name: &str) -> String {
    name.chars().filter(|c| c.is_ascii_alphanumeric()).map(|c| c.to_ascii_lowercase()).collect()
}

/// Pairs of letters OCR engines swap in the game font ('Stiff' -> 'Stitt', 'Ore' -> '0re', 'Iron' -> 'Iran'). Swapping
/// one costs a quarter of a wrong letter in `similarity`, so one confusion costs little and a name with several still
/// fits, while the cutoff stays as high as for real typos.
const CONFUSABLE: [(u8, u8); 15] = [
    (b'o', b'0'),
    (b'o', b'q'),
    (b'o', b'a'),
    (b'o', b'c'),
    (b'l', b'i'),
    (b'l', b'1'),
    (b'i', b'1'),
    (b'e', b'c'),
    (b'f', b't'),
    (b's', b'5'),
    (b'u', b'v'),
    (b'n', b'h'),
    (b'n', b'r'),
    (b'g', b'q'),
    (b'g', b'9'),
];
/// A wrong letter costs 2 (one letter lost and one gained, as in `ratio`); a confusable one this much.
const CONFUSABLE_COST: f32 = 0.5;

fn confusable(a: u8, b: u8) -> bool {
    CONFUSABLE.iter().any(|&(x, y)| (a == x && b == y) || (a == y && b == x))
}

/// Similarity 0..100 of two keys: `ratio`'s measure (insertions and deletions cost 1, a wrong letter 2) except that a
/// confusable letter costs `CONFUSABLE_COST`. None when it is under `cutoff`, which lets the scan give up on a candidate
/// as soon as even its best row cannot get the total cost under the budget (nearly all names are far from a read).
fn similarity(a: &[u8], b: &[u8], cutoff: f64) -> Option<f64> {
    let total = (a.len() + b.len()) as f64;
    if total == 0.0 {
        return Some(100.0);
    }
    let budget = ((1.0 - cutoff / 100.0) * total) as f32;
    if (a.len() as f32 - b.len() as f32).abs() > budget {
        return None;
    }
    let mut previous: Vec<f32> = (0..=b.len()).map(|j| j as f32).collect();
    let mut row = vec![0.0f32; b.len() + 1];
    for (i, &ca) in a.iter().enumerate() {
        row[0] = (i + 1) as f32;
        let mut cheapest = row[0];
        for (j, &cb) in b.iter().enumerate() {
            let swap = if ca == cb {
                0.0
            } else if confusable(ca, cb) {
                CONFUSABLE_COST
            } else {
                2.0
            };
            let cost = (previous[j] + swap).min(previous[j + 1] + 1.0).min(row[j] + 1.0);
            row[j + 1] = cost;
            cheapest = cheapest.min(cost);
        }
        // Costs only grow along a path, and every path crosses this row.
        if cheapest > budget {
            return None;
        }
        std::mem::swap(&mut previous, &mut row);
    }
    let score = 100.0 * (1.0 - f64::from(previous[b.len()]) / total);
    (score >= cutoff).then_some(score)
}

/// How much of `name` (in bytes) is whole words `other` begins with too: "Mithril Wand" and "Mithril War Axe" share
/// "Mithril ", not "Mithril Wa".
fn shared_words(name: &str, other: &str) -> usize {
    let common = name.bytes().zip(other.bytes()).take_while(|(x, y)| x == y).count();
    let word_ends = |s: &str, at: usize| at == s.len() || !s.as_bytes()[at].is_ascii_alphanumeric();
    if word_ends(name, common) && word_ends(other, common) {
        return common;
    }
    name[..common].rfind(|c: char| !c.is_ascii_alphanumeric()).map_or(0, |space| space + 1)
}

/// Where the read's part matching `prefix` ends: the end of the cheapest alignment of a start of `read` to all of
/// `prefix`, with `similarity`'s costs (misread letters in the shared part move it by a letter or two). Of equally
/// cheap ends the last: a letter doubled at the join ("Bronzze Ore") must not move the end before it.
fn prefix_end(read: &[u8], prefix: &[u8]) -> usize {
    let mut previous: Vec<f32> = (0..=prefix.len()).map(|j| j as f32).collect();
    let mut row = vec![0.0f32; prefix.len() + 1];
    let mut best = (previous[prefix.len()], 0);
    for (i, &ca) in read.iter().enumerate() {
        row[0] = (i + 1) as f32;
        for (j, &cb) in prefix.iter().enumerate() {
            let swap = if ca == cb {
                0.0
            } else if confusable(ca, cb) {
                CONFUSABLE_COST
            } else {
                2.0
            };
            row[j + 1] = (previous[j] + swap).min(previous[j + 1] + 1.0).min(row[j] + 1.0);
        }
        if row[prefix.len()] <= best.0 {
            best = (row[prefix.len()], i + 1);
        }
        std::mem::swap(&mut previous, &mut row);
    }
    best.1
}

/// Similarity 0..100 like rapidfuzz's `fuzz.ratio`: 2 * longest common subsequence / total length.
pub fn ratio(a: &str, b: &str) -> f64 {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    if a.is_empty() && b.is_empty() {
        return 100.0;
    }
    let mut row = vec![0usize; b.len() + 1];
    for &ca in &a {
        let mut diagonal = 0;
        for (j, &cb) in b.iter().enumerate() {
            let up = row[j + 1];
            row[j + 1] = if ca == cb { diagonal + 1 } else { up.max(row[j]) };
            diagonal = up;
        }
    }
    200.0 * row[b.len()] as f64 / (a.len() + b.len()) as f64
}

/// Does `key` fit `pattern`, where each `?` (an unknown glyph run) stands for 1 to 3 characters?
fn fits(pattern: &[char], key: &[char]) -> bool {
    match pattern.split_first() {
        None => key.is_empty(),
        Some(('?', rest)) => (1..=3.min(key.len())).any(|n| fits(rest, &key[n..])),
        Some((c, rest)) => key.first() == Some(c) && fits(rest, &key[1..]),
    }
}

#[derive(Clone, Debug, Default)]
pub struct Catalog {
    /// When MesoWatch exported the data (shown as data age).
    pub generated_at: Option<String>,
    by_key: HashMap<String, Arc<Item>>,
    keys: Vec<String>,
    /// The game's item id of every item kept (a shop row's icon names its item by id).
    by_id: HashMap<u64, Arc<Item>>,
}

impl Catalog {
    pub fn new(items: impl IntoIterator<Item = Item>, generated_at: Option<String>) -> Self {
        let mut by_key: HashMap<String, Arc<Item>> = HashMap::new();
        let mut keys = Vec::new();
        for item in items {
            let k = key(&item.name);
            match by_key.get(&k) {
                // Names can collide (variants of one item); keep the one with the most sales evidence.
                Some(known) if item.sold <= known.sold => {}
                Some(_) => {
                    by_key.insert(k, Arc::new(item));
                }
                None => {
                    keys.push(k.clone());
                    by_key.insert(k, Arc::new(item));
                }
            }
        }
        let by_id = by_key.values().filter_map(|item| Some((item.game_id()?, Arc::clone(item)))).collect();
        Self { generated_at, by_key, keys, by_id }
    }

    /// The item with the game's item id `id`.
    pub fn by_id(&self, id: u64) -> Option<Arc<Item>> {
        self.by_id.get(&id).cloned()
    }

    pub fn len(&self) -> usize {
        self.by_key.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_key.is_empty()
    }

    pub fn items(&self) -> impl Iterator<Item = &Arc<Item>> {
        self.keys.iter().filter_map(|k| self.by_key.get(k))
    }

    /// The item a read title names, if any.
    pub fn lookup(&self, text: &str) -> Option<Arc<Item>> {
        // As read first: some names carry the mark themselves ('Natalie's Fashion Box (M)' and '(F)' are two items).
        let item = self.lookup_read(text).or_else(|| {
            let bare = without_gender(&clean_title(&without_enhancement(text)));
            (bare != text.trim()).then(|| self.lookup_read(&bare)).flatten()
        })?;
        (!self.lost_gender_mark(text, &item)).then_some(item)
    }

    /// A read with brackets but no gender letter ('Red Cloth Pants ()') for an item that exists with and without
    /// one: the letter was lost, and which of the two it was cannot be told. (An enhancement mark has brackets too.)
    fn lost_gender_mark(&self, text: &str, item: &Item) -> bool {
        let brackets = text.contains("()") || text.trim_end().ends_with('(') || text.trim_end().ends_with(')');
        let key = key(&item.name);
        brackets
            && !text.contains('+')
            && !item.name.contains('(')
            && ['f', 'm'].iter().any(|g| self.by_key.contains_key(&format!("{key}{g}")))
    }

    fn lookup_read(&self, text: &str) -> Option<Arc<Item>> {
        if text.contains('?') {
            return self.lookup_pattern(text);
        }
        for candidate in [text.to_string(), clean_title(text)] {
            let k = key(&candidate);
            if k.is_empty() {
                return None;
            }
            // Names are keyed without punctuation, so '(10,00)' and '(1,000)' are one key: the numbers must also agree.
            if let Some(item) = self.by_key.get(&k)
                && (!has_number(&item.name) || same_numbers(&candidate, &item.name))
            {
                return Some(item.clone());
            }
            if let Some(item) = self.fuzzy(&candidate, &k) {
                return Some(item);
            }
        }
        None
    }

    /// The item whose name is closest to the read, when it is clearly the closest: two names about as close ('Hat
    /// P Scroll' for HP or MP, 'Dark Cala' for Calaf or Calas) leave no basis for a pick, and a wrong price is
    /// worse than no card.
    fn fuzzy(&self, read: &str, key: &str) -> Option<Arc<Item>> {
        let (mut best, mut runner_up): (Option<(f64, usize)>, f64) = (None, f64::MIN);
        for (i, candidate) in self.keys.iter().enumerate() {
            let Some(score) = similarity(key.as_bytes(), candidate.as_bytes(), MIN_MATCH_SCORE) else { continue };
            // Numbers are never fuzzy: 'Leaf Points (1,000) Exchange Coupon' is not the (10,000) one with a zero lost.
            let name = &self.by_key[&self.keys[i]].name;
            if has_number(name) && !same_numbers(read, name) {
                continue;
            }
            match best {
                Some((s, _)) if score <= s => runner_up = runner_up.max(score),
                _ => {
                    runner_up = best.map_or(runner_up, |(s, _)| runner_up.max(s));
                    best = Some((score, i));
                }
            }
        }
        let (score, i) = best?;
        let item = self.by_key.get(&self.keys[i])?;
        (score - runner_up >= FUZZY_MARGIN && self.variant_read(key, &item.name)).then(|| item.clone())
    }

    /// Was the part of `name` that tells it from its variants read? Variants share their first words and differ in
    /// the last ('...Scroll: Greater', '...Scroll: Intermediate'); the score over the whole name favours the shorter
    /// one when the read is cut short, so those last words must fit on their own.
    fn variant_read(&self, read: &str, name: &str) -> bool {
        let lower = name.to_ascii_lowercase();
        let shared = self
            .items()
            .filter(|other| other.name != name)
            .map(|other| shared_words(&lower, &other.name.to_ascii_lowercase()))
            .max()
            .filter(|&n| 2 * n >= lower.len());
        let Some(shared) = shared else { return true };
        let rest = &read.as_bytes()[prefix_end(read.as_bytes(), key(&lower[..shared]).as_bytes())..];
        similarity(rest, key(&lower[shared..]).as_bytes(), VARIANT_MIN_SCORE).is_some()
    }

    /// A read with unknown glyphs: the one item whose name fits the known letters around the gaps; nothing when
    /// several do; the closest name with the gaps left out when none does. Needs most of the name read: `?????` fits
    /// too much.
    fn lookup_pattern(&self, text: &str) -> Option<Arc<Item>> {
        let pattern: Vec<char> =
            text.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '?').map(|c| c.to_ascii_lowercase()).collect();
        let unknown = pattern.iter().filter(|&&c| c == '?').count();
        if pattern.len() < 3 || unknown * 3 > pattern.len() {
            return None;
        }
        let mut fitting = self.keys.iter().filter(|k| fits(&pattern, &k.chars().collect::<Vec<_>>()));
        match (fitting.next(), fitting.next()) {
            (Some(only), None) => self.by_key.get(only).cloned(),
            // Several names fit ('?P Reset Scroll': AP or SP): any pick would be a guess.
            (Some(_), Some(_)) => None,
            // None fits: a letter was misread as well; the closest name to the letters that were read.
            (None, _) => {
                let known: String = pattern.iter().filter(|&&c| c != '?').collect();
                self.fuzzy(text, &known)
            }
        }
    }
}
