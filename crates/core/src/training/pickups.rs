//! The gain messages over the status bar into events, each message counted once (pure).
//!
//! The game words them (read on 1,475 captures at Ideal Ratio): "You received EXP (+21)" (white for the player's own
//! kill, yellow for a party member's), "Bonus EXP for PARTY (+2)" (yellow), "You have gained mesos (+24)" and "Tree
//! Branch x1 earned. (Etc)". A message stays a few seconds, pushed up a line by each newer one, and fades.
//!
//! Never dedupe by content: a monster killed twice gives the same line twice, seconds apart. A look's lines are lined
//! up with the last look's by how far the stack moved (`shift`): the lines under it are new, the rest the old ones a
//! few lines higher. A shift is judged by what it would mean: an old line read differently, a line appearing where
//! none was, a line brighter than before (lines only fade), a strong line gone, and each new line all cost; the
//! cheapest wins, ties to the smaller shift. A new line counts once the next look still has it, read alike (the
//! pointer or a monster's name over a line in one frame must not make a message). Lines with letters the font does
//! not know are there but say nothing.

use crate::vision::notices::{Ink, Line, MAX_LINES};

/// What one message says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Message {
    /// EXP for a kill: the player's own (white), or a party member's shared (yellow).
    Exp {
        amount: u64,
        party: bool,
    },
    /// The party's bonus on top of a kill.
    PartyBonus(u64),
    Mesos(u64),
    /// An item picked up: its name as read (cut: the area cut its first letters off), how many, its inventory tab.
    Item {
        name: String,
        count: u32,
        tab: String,
        cut: bool,
    },
}

/// "(+1 )" -> "(+1)": the narrow '1' leaves a word-sized gap before ')'.
fn tidy(text: &str) -> String {
    let words: Vec<&str> = text.split(' ').filter(|w| !w.is_empty()).collect();
    // Specks of the field beside a line read as '?' words ahead of it.
    let words = words.into_iter().skip_while(|w| w.chars().all(|c| c == '?'));
    words.collect::<Vec<_>>().join(" ").replace(" )", ")").replace("( ", "(")
}

/// "12", "1,234" -> the number; anything else (an unknown letter) is None.
fn number(text: &str) -> Option<u64> {
    let digits: String = text.chars().filter(|&c| c != ',').collect();
    (!digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit())).then(|| digits.parse().ok()).flatten()
}

/// Letters two texts differ by (an unread letter, '?', half a letter).
fn differ(a: &str, b: &str) -> f32 {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut row: Vec<f32> = (0..=b.len()).map(|j| j as f32).collect();
    for (i, &ca) in a.iter().enumerate() {
        let mut diagonal = row[0];
        row[0] = (i + 1) as f32;
        for (j, &cb) in b.iter().enumerate() {
            let swap = match (ca, cb) {
                _ if ca == cb => 0.0,
                ('?', _) | (_, '?') => 0.5,
                _ => 1.0,
            };
            let next = (diagonal + swap).min(row[j] + 1.0).min(row[j + 1] + 1.0);
            diagonal = row[j + 1];
            row[j + 1] = next;
        }
    }
    row[b.len()]
}

/// A phrase may be misread by a letter in this many.
const PHRASE_SLACK: f32 = 7.0;

/// Do the words read as `phrase`, a letter or two misread at most?
fn reads_as(words: &str, phrase: &str) -> bool {
    differ(words, phrase) <= (phrase.chars().count() as f32 / PHRASE_SLACK).max(1.0)
}

/// "<words> (+N)": the words before the amount and the amount; the opening bracket may be unread, the digits and the
/// closing one may not.
fn amount(text: &str) -> Option<(&str, u64)> {
    let (words, rest) = text.rsplit_once('+')?;
    let words = words.trim_end_matches(['(', '?', ' ']);
    // The closing bracket must be read: "(+2?" may be "(+2)" or "(+25" with the rest lost.
    let digits = rest.trim_end().strip_suffix(')')?.trim_end();
    Some((words, number(digits)?))
}

/// The inventory's tabs, as an item's message names them.
const TABS: [&str; 5] = ["Equip", "Use", "Setup", "Etc", "Cash"];

/// What a line says, if it is a gain message; `ink` tells a party member's EXP from the player's own. The fixed words
/// may be a letter or two misread (the grammar and two looks agreeing keep that safe); amounts and counts must be
/// read whole.
pub fn parse(text: &str, ink: Ink, cut: bool) -> Option<Message> {
    let text = tidy(text);
    if let Some((words, amount)) = amount(&text) {
        if reads_as(words, "You received EXP") {
            return Some(Message::Exp { amount, party: ink == Ink::Yellow });
        }
        if reads_as(words, "Bonus EXP for PARTY") {
            return Some(Message::PartyBonus(amount));
        }
        if reads_as(words, "You have gained mesos") {
            return Some(Message::Mesos(amount));
        }
    }
    // "<name> x<count> earned. (<tab>)"
    let (head, tail) = text.rsplit_once(" x")?;
    let (count, rest) = tail.split_once(' ')?;
    let count = u32::try_from(number(count)?).ok().filter(|&n| n > 0)?;
    let (earned, tab) = rest.split_once(' ')?;
    let tab = tab.trim_start_matches(['(', '?']).trim_end_matches([')', '?']);
    // The tabs are few and far apart: the closest one within two letters.
    let tab = TABS.iter().map(|t| (differ(tab, t), t)).filter(|(d, _)| *d <= 2.0).min_by(|a, b| a.0.total_cmp(&b.0))?.1;
    let name = head.trim();
    (reads_as(earned, "earned.") && !name.is_empty()).then(|| Message::Item {
        name: name.to_string(),
        count,
        tab: (*tab).to_string(),
        cut,
    })
}

/// A line as the log follows it.
#[derive(Clone, Debug)]
struct Seen {
    slot: usize,
    /// What this look reads it as, when it reads as a message.
    key: Option<Message>,
    alpha: f32,
    /// What it says, as any look read it whole.
    message: Option<Message>,
    /// Looks it was there in, at the place the stack's moves put it.
    looks: u32,
    /// Two looks read it as different messages: neither is trusted.
    disputed: bool,
    counted: bool,
}

/// A strong line (the stack fades out over a second or so, all its lines at once).
const STRONG: f32 = 0.6;
/// A line this much brighter than before is not that line.
const BRIGHTER: f32 = 0.2;
/// What each thing a shift would mean costs.
const READ_OTHERWISE: u32 = 6;
const FROM_NOTHING: u32 = 2;
const BRIGHTENED: u32 = 2;
const STRONG_GONE: u32 = 1;
const NEW_LINE: u32 = 1;
/// Lines older than this are gone from the screen: a look after this long starts afresh.
const FORGET_S: f64 = 10.0;

/// Follows the stack of messages from look to look.
#[derive(Clone, Debug, Default)]
pub struct PickupLog {
    last: Vec<Seen>,
    /// When the last look was.
    at: Option<f64>,
    looks: u64,
}

impl PickupLog {
    /// Line up `lines` (a look at `now`) with the last look and return the messages that count now: a line counts
    /// once two looks had it where the stack's moves put it and one of them read it whole (both, alike, when both
    /// did). The first look is history: what it shows came before the watcher.
    pub fn look(&mut self, lines: &[Line], now: f64) -> Vec<Message> {
        let seen: Vec<Seen> = lines
            .iter()
            .map(|line| {
                let key = line.text.as_deref().and_then(|t| parse(t, line.ink, line.cut));
                let message = key.clone();
                Seen { slot: line.slot, key, alpha: line.alpha, message, looks: 1, disputed: false, counted: false }
            })
            .collect();
        self.looks += 1;
        let first = self.at.is_none();
        let stale = self.at.is_some_and(|at| now - at > FORGET_S);
        self.at = Some(now);
        if first {
            // What is on screen already came before.
            self.last = seen.into_iter().map(|s| Seen { counted: true, ..s }).collect();
            return Vec::new();
        }
        if stale {
            self.last.clear();
        }
        let shift = self.shift(&seen);
        let mut counted = Vec::new();
        let mut next = seen;
        for line in &mut next {
            let old = line.slot.checked_sub(shift).and_then(|j| self.last.iter().find(|o| o.slot == j));
            if let Some(old) = old {
                line.looks = old.looks + 1;
                line.counted = old.counted;
                line.disputed = old.disputed;
                match (&line.key, &old.message) {
                    (Some(now), Some(was)) if now != was => line.disputed = true,
                    (_, Some(was)) => line.message = Some(was.clone()),
                    _ => {}
                }
            }
            if !line.counted
                && !line.disputed
                && line.looks >= 2
                && let Some(message) = &line.message
            {
                counted.push(message.clone());
                line.counted = true;
            }
        }
        self.last = next;
        counted
    }

    /// How many lines the stack moved up since the last look.
    fn shift(&self, seen: &[Seen]) -> usize {
        let top = seen.iter().chain(&self.last).map(|s| s.slot + 1).max().unwrap_or(0);
        (0..=top).min_by_key(|&k| (self.cost(seen, k), k)).unwrap_or(0)
    }

    fn cost(&self, seen: &[Seen], shift: usize) -> u32 {
        let mut cost = 0;
        for line in seen {
            let Some(j) = line.slot.checked_sub(shift) else {
                cost += NEW_LINE;
                continue;
            };
            match self.last.iter().find(|o| o.slot == j) {
                None => cost += FROM_NOTHING,
                Some(old) => {
                    if let (Some(a), Some(b)) = (&line.key, &old.key)
                        && a != b
                    {
                        cost += READ_OTHERWISE;
                    }
                    if line.alpha > old.alpha + BRIGHTER {
                        cost += BRIGHTENED;
                    }
                }
            }
        }
        // A strong line that would still be on screen and is not (pushed past the sixth line, it is gone).
        for old in self.last.iter().filter(|o| o.alpha >= STRONG) {
            let now_at = old.slot + shift;
            if now_at < MAX_LINES && !seen.iter().any(|s| s.slot == now_at) {
                cost += STRONG_GONE;
            }
        }
        cost
    }

    pub fn looks(&self) -> u64 {
        self.looks
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::GrayImage;
    use crate::training::loot::Loot;

    fn line(slot: usize, text: &str, alpha: f32) -> Line {
        let ink = if text.starts_with("Bonus") || text.ends_with('*') { Ink::Yellow } else { Ink::White };
        let text = text.trim_end_matches('*').to_string();
        Line { slot, ink, alpha, cut: false, text: Some(text), mask: None, image: GrayImage::new(0, 0) }
    }

    /// Lines from the bottom: (text, alpha).
    fn stack(lines: &[(&str, f32)]) -> Vec<Line> {
        lines.iter().enumerate().map(|(slot, (text, alpha))| line(slot, text, *alpha)).collect()
    }

    const EXP: &str = "You received EXP (+21)";
    const MESOS: &str = "You have gained mesos (+24)";
    const BRANCH: &str = "Tree Branch x1 earned. (Etc)";

    #[test]
    fn the_games_wordings_are_understood() {
        assert_eq!(parse(EXP, Ink::White, false), Some(Message::Exp { amount: 21, party: false }));
        assert_eq!(parse("You received EXP (+8)", Ink::Yellow, false), Some(Message::Exp { amount: 8, party: true }));
        assert_eq!(parse("Bonus EXP for PARTY (+1 )", Ink::Yellow, false), Some(Message::PartyBonus(1)));
        assert_eq!(parse("? ? You have gained mesos (+1,024)", Ink::White, false), Some(Message::Mesos(1_024)));
        assert_eq!(
            parse(BRANCH, Ink::White, false),
            Some(Message::Item { name: "Tree Branch".into(), count: 1, tab: "Etc".into(), cut: false })
        );
        assert_eq!(parse("You can? get anymore items.", Ink::White, false), None);
        assert_eq!(parse("You received EXP (+2?)", Ink::White, false), None, "a digit unread: no amount");
        assert_eq!(parse("?ou rec?ived EXP ?+25)", Ink::White, false), Some(Message::Exp { amount: 25, party: false }));
        assert_eq!(parse("Bonus E? for PARTY (+3)", Ink::Yellow, false), Some(Message::PartyBonus(3)));
        assert_eq!(parse("Bonus EXP for PARTY (+3", Ink::Yellow, false), None, "(+3 may be (+35");
        assert_eq!(parse("Your party gained mesos (+17)", Ink::White, false), None, "other words");
        assert_eq!(
            parse("Fire?oo? x1 earned. (El:c)", Ink::White, false),
            Some(Message::Item { name: "Fire?oo?".into(), count: 1, tab: "Etc".into(), cut: false })
        );
    }

    #[test]
    fn a_message_counts_once_the_next_look_still_has_it() {
        let mut log = PickupLog::default();
        assert!(log.look(&[], 0.0).is_empty(), "the first look is history");
        assert!(log.look(&stack(&[(EXP, 1.0)]), 1.0).is_empty(), "seen once: waiting");
        assert_eq!(log.look(&stack(&[(EXP, 1.0)]), 2.0), [Message::Exp { amount: 21, party: false }]);
        assert!(log.look(&stack(&[(EXP, 0.7)]), 3.0).is_empty(), "the same line fading");
        assert!(log.look(&[], 4.0).is_empty());
    }

    #[test]
    fn identical_messages_seconds_apart_are_two() {
        let mut log = PickupLog::default();
        log.look(&[], 0.0);
        log.look(&stack(&[(EXP, 1.0)]), 1.0);
        let a = log.look(&stack(&[(EXP, 1.0), (EXP, 1.0)]), 2.0);
        let b = log.look(&stack(&[(EXP, 1.0), (EXP, 0.9), (EXP, 0.8)]), 3.0);
        let c = log.look(&stack(&[(EXP, 0.9), (EXP, 0.8), (EXP, 0.6)]), 4.0);
        assert_eq!(a.len() + b.len() + c.len(), 3, "{a:?} {b:?} {c:?}");
    }

    #[test]
    fn a_fresh_line_under_a_fading_twin_is_new() {
        let mut log = PickupLog::default();
        log.look(&[], 0.0);
        log.look(&stack(&[(MESOS, 1.0)]), 1.0);
        assert_eq!(log.look(&stack(&[(MESOS, 0.8)]), 2.0).len(), 1);
        // The same words at full strength at the bottom, the old one a line up: a second pickup.
        log.look(&stack(&[(MESOS, 1.0), (MESOS, 0.6)]), 3.0);
        assert_eq!(log.look(&stack(&[(MESOS, 0.95), (MESOS, 0.4)]), 4.0), [Message::Mesos(24)]);
    }

    #[test]
    fn a_burst_lines_up_by_its_old_lines() {
        let mut log = PickupLog::default();
        log.look(&[], 0.0);
        log.look(&stack(&[(BRANCH, 1.0), (MESOS, 1.0)]), 1.0);
        let mut counted = log.look(&stack(&[(BRANCH, 1.0), (MESOS, 1.0)]), 2.0);
        // Three more, the old two pushed up three lines.
        let burst = [(EXP, 1.0), ("Bonus EXP for PARTY (+2)", 1.0), (EXP, 1.0), (BRANCH, 0.9), (MESOS, 0.9)];
        counted.extend(log.look(&stack(&burst), 3.0));
        counted.extend(log.look(&stack(&burst), 4.0));
        let mut loot = Loot::default();
        counted.iter().for_each(|m| loot.add(m, |_| None));
        assert_eq!((loot.mesos, loot.kills, loot.bonus_exp, loot.item_count()), (24, 2, 2, 1));
    }

    #[test]
    fn a_line_read_as_two_messages_is_neither() {
        let mut log = PickupLog::default();
        log.look(&[], 0.0);
        log.look(&stack(&[(EXP, 1.0)]), 1.0);
        // The next look reads other words there (a name over it in that frame): not counted.
        assert!(log.look(&stack(&[("You received EXP (+27)", 1.0)]), 2.0).is_empty());
        assert!(log.look(&stack(&[(EXP, 0.9)]), 3.0).is_empty());
    }

    #[test]
    fn a_line_read_whole_once_counts_when_the_next_look_still_has_it() {
        let mut log = PickupLog::default();
        log.look(&[], 0.0);
        log.look(&stack(&[(MESOS, 1.0)]), 1.0);
        let mut faded = stack(&[(MESOS, 0.6)]);
        faded[0].text = Some("You have ?ai?ed ??sos (+2?".into());
        assert_eq!(log.look(&faded, 2.0), [Message::Mesos(24)], "there, unread: the first reading counts");
        assert!(log.look(&stack(&[(MESOS, 0.5)]), 3.0).is_empty(), "once");
    }

    #[test]
    fn a_line_unread_at_first_counts_once_read() {
        let mut log = PickupLog::default();
        log.look(&[], 0.0);
        let mut covered = stack(&[(MESOS, 1.0)]);
        covered[0].text = Some("You have ?ai?ed ??sos (+2?".into());
        assert!(log.look(&covered, 1.0).is_empty());
        assert_eq!(log.look(&stack(&[(MESOS, 1.0)]), 2.0), [Message::Mesos(24)]);
    }

    #[test]
    fn the_stack_holds_six_lines() {
        let mut log = PickupLog::default();
        log.look(&[], 0.0);
        let six: Vec<(&str, f32)> = vec![(EXP, 1.0); 6];
        log.look(&stack(&six), 1.0);
        assert_eq!(log.look(&stack(&six), 2.0).len(), 6);
        // Two more: the oldest two are pushed off the top, not faded or lost.
        let mut moved = stack(&six);
        moved[0].text = Some(MESOS.into());
        moved[1].text = Some(BRANCH.into());
        assert!(log.look(&moved, 3.0).is_empty());
        assert_eq!(log.look(&moved, 4.0).len(), 2);
    }

    #[test]
    fn after_a_long_gap_lines_are_new() {
        let mut log = PickupLog::default();
        log.look(&stack(&[(EXP, 1.0)]), 0.0);
        log.look(&stack(&[(EXP, 1.0)]), 30.0);
        assert_eq!(log.look(&stack(&[(EXP, 1.0)]), 31.0).len(), 1);
    }
}
