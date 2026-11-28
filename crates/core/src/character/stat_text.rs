//! The Character Stat window's lines, as read, into `CharacterStats` (pure).
//!
//! Each line is a label and its value ("HP 1520 / 1520", "STR 120 (97+23)", "ATT 210 ~ 380"). Lines are matched by
//! their label, never by where they sit, so the same parser serves every UI size and both halves of the window
//! (the DETAIL half holds the attack and defence lines). A value that does not parse is left unread, never guessed:
//! advice built on a wrong number is worse than none.

use super::{Branch, CharacterStats, Primary, branch_of};

/// What a line is about, by its label as the window prints it (upper or lower case; OCR's look-alikes of letters
/// in labels are folded by `label_key`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Field {
    Name,
    Job,
    Level,
    Hp,
    Mp,
    Str,
    Dex,
    Int,
    Luk,
    Ap,
    Attack,
    WeaponDef,
    Magic,
    MagicDef,
    Accuracy,
    Avoidability,
    Speed,
    Jump,
}

/// Labels, folded (letters only, lower case), and their field. Longer labels first: "magicdef" before "magic".
const LABELS: &[(&str, Field)] = &[
    ("charactername", Field::Name),
    ("name", Field::Name),
    ("job", Field::Job),
    ("level", Field::Level),
    ("lv", Field::Level),
    ("hp", Field::Hp),
    ("mp", Field::Mp),
    ("str", Field::Str),
    ("dex", Field::Dex),
    ("int", Field::Int),
    ("luk", Field::Luk),
    ("abilitypoint", Field::Ap),
    ("ap", Field::Ap),
    ("weaponattack", Field::Attack),
    ("attack", Field::Attack),
    ("att", Field::Attack),
    ("weapondefense", Field::WeaponDef),
    ("weapondef", Field::WeaponDef),
    ("wdef", Field::WeaponDef),
    ("magicdefense", Field::MagicDef),
    ("magicdef", Field::MagicDef),
    ("mdef", Field::MagicDef),
    ("magicattack", Field::Magic),
    ("magic", Field::Magic),
    ("accuracy", Field::Accuracy),
    ("acc", Field::Accuracy),
    ("avoidability", Field::Avoidability),
    ("avoid", Field::Avoidability),
    ("speed", Field::Speed),
    ("jump", Field::Jump),
];

/// Letters of a label, lower case, with OCR's usual look-alikes in labels folded (0 -> o, 1/| -> l, 5 -> s).
fn label_key(label: &str) -> String {
    label
        .chars()
        .filter_map(|c| match c {
            '0' => Some('o'),
            '1' | '|' => Some('l'),
            '5' => Some('s'),
            c if c.is_ascii_alphabetic() => Some(c.to_ascii_lowercase()),
            _ => None,
        })
        .collect()
}

/// Words a label can have at most ("Weapon Attack", "Character Name").
const MAX_LABEL_WORDS: usize = 2;

/// A line's field and its value: the longest run of leading words (each with a letter in it) that is a known
/// label, the rest the value.
fn split(line: &str) -> Option<(Field, String)> {
    let words: Vec<&str> = line.split_whitespace().collect();
    (1..=MAX_LABEL_WORDS.min(words.len())).rev().find_map(|k| {
        let label = &words[..k];
        if !label.iter().all(|w| w.chars().any(|c| c.is_ascii_alphabetic())) {
            return None;
        }
        let key = label_key(&label.join(" "));
        let field = LABELS.iter().find(|(l, _)| *l == key).map(|(_, f)| *f)?;
        Some((field, words[k..].join(" ")))
    })
}

/// The whole numbers in a value, in order ("1,520 / 1,600" -> [1520, 1600]; thousands separators kept together).
fn numbers(value: &str) -> Vec<u32> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut chars = value.chars().peekable();
    while let Some(c) = chars.next() {
        if c.is_ascii_digit() {
            current.push(c);
        } else if c == ',' && !current.is_empty() && chars.peek().is_some_and(char::is_ascii_digit) {
            // A thousands separator: the number goes on.
        } else if !current.is_empty() {
            out.extend(current.parse::<u32>().ok());
            current.clear();
        }
    }
    if !current.is_empty() {
        out.extend(current.parse::<u32>().ok());
    }
    out
}

/// A primary stat's value: "120", "120 (97+23)" (total, AP + gear) or "97 (+23)" (AP, then gear's share).
fn primary(value: &str) -> Option<Primary> {
    let n = numbers(value);
    let explicit_plus = value.contains("(+");
    match n.as_slice() {
        [total] => Some(Primary::plain(*total)),
        [total, base, bonus] if base + bonus == *total => Some(Primary { total: *total, base: Some(*base) }),
        [base, bonus] if explicit_plus => Some(Primary { total: base + bonus, base: Some(*base) }),
        _ => None,
    }
}

/// "a / b" (HP and MP): both, and the current never above the most.
fn pair(value: &str) -> Option<(u32, u32)> {
    match numbers(value).as_slice() {
        [now, most] if now <= most => Some((*now, *most)),
        _ => None,
    }
}

fn single(value: &str) -> Option<u32> {
    match numbers(value).as_slice() {
        [v] => Some(*v),
        _ => None,
    }
}

/// The lines of one read of the window into stats. None unless the job and the level were read (without them no
/// advice is right).
pub fn parse(lines: &[String]) -> Option<CharacterStats> {
    let mut stats = CharacterStats::typical(Branch::Beginner, 1);
    stats.assumed = false;
    stats.ap_left = None;
    stats.accuracy = None;
    stats.avoidability = None;
    stats.speed = None;
    stats.jump = None;
    let (mut job, mut level, mut primaries) = (None, None, 0);
    for line in lines {
        let Some((field, value)) = split(line) else { continue };
        let value = value.as_str();
        match field {
            Field::Name => {
                let name: String = value.chars().filter(|c| !c.is_whitespace()).collect();
                if crate::vision::info_window::clean_name(&name).is_some() {
                    stats.name = name;
                }
            }
            Field::Job => {
                if let Some(branch) = branch_of(value) {
                    job = Some((value.trim().to_string(), branch));
                }
            }
            Field::Level => level = single(value).filter(|l| (1..=200).contains(l)),
            Field::Hp => stats.hp = pair(value),
            Field::Mp => stats.mp = pair(value),
            Field::Str | Field::Dex | Field::Int | Field::Luk => {
                if let Some(p) = primary(value) {
                    primaries += 1;
                    match field {
                        Field::Str => stats.str = p,
                        Field::Dex => stats.dex = p,
                        Field::Int => stats.int = p,
                        _ => stats.luk = p,
                    }
                }
            }
            Field::Ap => stats.ap_left = single(value),
            Field::Attack => {
                stats.attack = match numbers(value).as_slice() {
                    [lo, hi] if lo <= hi => Some((*lo, *hi)),
                    _ => None,
                }
            }
            Field::WeaponDef => stats.weapon_def = single(value),
            Field::Magic => stats.magic = single(value),
            Field::MagicDef => stats.magic_def = single(value),
            Field::Accuracy => stats.accuracy = single(value),
            Field::Avoidability => stats.avoidability = single(value),
            Field::Speed => stats.speed = single(value.trim_end_matches('%')),
            Field::Jump => stats.jump = single(value.trim_end_matches('%')),
        }
    }
    let ((job, branch), level) = (job?, level?);
    // All four primaries or none trusted: one missing would read as a stat of 4.
    if primaries < 4 {
        return None;
    }
    stats.job = job;
    stats.branch = branch;
    stats.level = level;
    Some(stats)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(text: &str) -> Vec<String> {
        text.lines().map(str::to_string).filter(|l| !l.trim().is_empty()).collect()
    }

    #[test]
    fn a_whole_window_reads_into_stats() {
        let s = parse(&lines(
            "NAME ShopOwner
             JOB Fighter
             LEVEL 42
             HP 1,520 / 1,600
             MP 210 / 230
             STR 152 (130+22)
             DEX 64 (60+4)
             INT 4
             LUK 4
             AP 5
             ATT 180 ~ 342
             W.DEF 410
             MAGIC 12
             M.DEF 120
             ACCURACY 88
             AVOIDABILITY 20
             SPEED 100%
             JUMP 100%",
        ))
        .expect("parses");
        assert_eq!((s.name.as_str(), s.branch, s.level), ("ShopOwner", Branch::Warrior, 42));
        assert_eq!(s.hp, Some((1520, 1600)));
        assert_eq!(s.str, Primary { total: 152, base: Some(130) });
        assert_eq!(s.int, Primary::plain(4));
        assert_eq!((s.ap_left, s.attack, s.weapon_def), (Some(5), Some((180, 342)), Some(410)));
        assert_eq!((s.magic, s.magic_def, s.accuracy, s.avoidability), (Some(12), Some(120), Some(88), Some(20)));
        assert_eq!((s.speed, s.jump), (Some(100), Some(100)));
        assert!(!s.assumed);
    }

    #[test]
    fn a_gear_share_written_alone_adds_to_the_base() {
        assert_eq!(primary("97 (+23)"), Some(Primary { total: 120, base: Some(97) }));
        // Parts that do not add up are a misread: nothing.
        assert_eq!(primary("152 (130+20)"), None);
    }

    #[test]
    fn without_job_level_or_all_four_stats_nothing_is_read() {
        let base = "JOB Hunter\nLEVEL 35\nSTR 40\nDEX 140\nINT 4\nLUK 4";
        assert!(parse(&lines(base)).is_some());
        assert!(parse(&lines(&base.replace("JOB Hunter\n", ""))).is_none());
        assert!(parse(&lines(&base.replace("LEVEL 35\n", ""))).is_none());
        assert!(parse(&lines(&base.replace("LUK 4", "LUK"))).is_none());
        // HP above its most is a misread, left unread.
        let s = parse(&lines(&format!("{base}\nHP 900 / 800"))).unwrap();
        assert_eq!(s.hp, None);
    }

    #[test]
    fn ocr_look_alikes_in_labels_are_folded() {
        let s = parse(&lines("J0B Rogue\nLEVEL 12\n5TR 4\nDEX 30\nINT 4\nLUK 40\nACCURACY: 44")).unwrap();
        assert_eq!((s.branch, s.str.total, s.accuracy), (Branch::Thief, 4, Some(44)));
    }
}
