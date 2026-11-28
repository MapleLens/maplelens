//! A read quest title -> the quest: the same tolerant matching as item names (`market::catalog`), over the quest
//! list. Several quests share a name (one per job, a donation per amount): such a name names none of them, as two
//! items about as close name neither.

use std::collections::HashMap;

use super::QuestName;
use crate::config::{FUZZY_MARGIN, MIN_MATCH_SCORE};
use crate::market::catalog::{key, similarity};

#[derive(Clone, Debug, Default)]
pub struct QuestBook {
    /// Every quest of a name, by its key.
    by_key: HashMap<String, Vec<QuestName>>,
    keys: Vec<String>,
}

/// "[Deep Forest of Patience] John's Present" -> "John's Present": which of the two the quest window shows is not
/// known yet, so both name the quest.
fn without_place(name: &str) -> Option<&str> {
    let rest = name.strip_prefix('[')?;
    Some(rest[rest.find(']')? + 1..].trim()).filter(|r| !r.is_empty())
}

impl QuestBook {
    pub fn new(quests: impl IntoIterator<Item = QuestName>) -> Self {
        let mut book = Self::default();
        for quest in quests {
            let alias = without_place(&quest.name).map(key);
            for k in std::iter::once(key(&quest.name)).chain(alias) {
                let named = book.by_key.entry(k.clone()).or_default();
                if named.is_empty() {
                    book.keys.push(k);
                }
                if !named.iter().any(|q| q.id == quest.id) {
                    named.push(quest.clone());
                }
            }
        }
        book
    }

    pub fn len(&self) -> usize {
        self.keys.len()
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    /// The one quest a read title names, if any.
    pub fn lookup(&self, read: &str) -> Option<&QuestName> {
        let k = key(read);
        if k.len() < 3 {
            return None;
        }
        let named = match self.by_key.get(&k) {
            Some(named) => named,
            None => self.by_key.get(self.fuzzy(&k)?)?,
        };
        match named.as_slice() {
            [only] => Some(only),
            _ => None,
        }
    }

    /// The key closest to the read, when it is clearly the closest.
    fn fuzzy(&self, read: &str) -> Option<&String> {
        let (mut best, mut runner_up): (Option<(f64, &String)>, f64) = (None, f64::MIN);
        for candidate in &self.keys {
            let Some(score) = similarity(read.as_bytes(), candidate.as_bytes(), MIN_MATCH_SCORE) else { continue };
            match best {
                Some((s, _)) if score <= s => runner_up = runner_up.max(score),
                _ => {
                    runner_up = best.map_or(runner_up, |(s, _)| runner_up.max(s));
                    best = Some((score, candidate));
                }
            }
        }
        let (score, k) = best?;
        (score - runner_up >= FUZZY_MARGIN).then_some(k)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book() -> QuestBook {
        let quests = [
            (10002, "Jane and the Mushroom"),
            (10010, "Teo's Weird Hobby"),
            (10011, "Teo's Even Weirder Hobby"),
            (2050, "[Deep Forest of Patience] John's Present"),
            (3001, "Finding the Instructor"),
            (3002, "Finding the Instructor"),
        ];
        QuestBook::new(quests.map(|(id, name)| QuestName { id, name: name.into(), level: None }))
    }

    fn found(book: &QuestBook, read: &str) -> Option<u32> {
        book.lookup(read).map(|q| q.id)
    }

    #[test]
    fn a_title_names_its_quest_through_misreads() {
        let book = book();
        assert_eq!(found(&book, "Jane and the Mushroom"), Some(10002));
        assert_eq!(found(&book, "Jane and the Mushr0om"), Some(10002));
        assert_eq!(found(&book, "jane and the mushroom."), Some(10002));
        assert_eq!(found(&book, "Teo's Even Weirder Hobby"), Some(10011));
        assert_eq!(found(&book, "Teo's Weird Hobby"), Some(10010));
    }

    #[test]
    fn a_bracketed_place_may_be_left_out() {
        let book = book();
        assert_eq!(found(&book, "[Deep Forest of Patience] John's Present"), Some(2050));
        assert_eq!(found(&book, "John's Present"), Some(2050));
    }

    #[test]
    fn a_shared_name_or_a_stranger_names_nothing() {
        let book = book();
        assert_eq!(found(&book, "Finding the Instructor"), None, "one per job: which one cannot be told");
        assert_eq!(found(&book, "Maple Island"), None);
        assert_eq!(found(&book, "Ja"), None);
        assert_eq!(book.len(), 6, "five names and one alias");
    }
}
