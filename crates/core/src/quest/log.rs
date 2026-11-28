//! The player's quest log as MapleLens has seen it in the Quest window: the quests in progress with their latest
//! counts, and those seen available or completed. Kept between runs (`to_json`); a quest the quest data lacks is kept
//! by name.
//!
//! A reading counts once two looks agree (the pointer, a tooltip or a chat line over the window changes what OCR
//! sees). The counts on screen are the selected quest's: they go to the quest in progress whose requirements they
//! name, or to the only quest listed when none does.

use serde_json::{Value, json};

use super::window::{Count, Listed, Tab, WindowRead};
use crate::market::catalog::key;

/// Readings that must agree before one counts.
const AGREE: u32 = 2;
/// Bump when the saved shape changes.
const STORE_VERSION: u64 = 1;

#[derive(Clone, Debug, PartialEq)]
pub struct Tracked {
    pub name: String,
    pub id: Option<u32>,
    /// The window's counts for it, as last read.
    pub counts: Vec<Count>,
    /// When it was last seen in progress (Unix seconds).
    pub seen: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct QuestLog {
    pub in_progress: Vec<Tracked>,
    pub available: Vec<Listed>,
    pub completed: Vec<Listed>,
    pending: Option<(Option<Tab>, Vec<Listed>, Vec<Count>)>,
    agreed: u32,
}

fn same(a: &Listed, b: &Listed) -> bool {
    match (a.id, b.id) {
        (Some(x), Some(y)) => x == y,
        _ => key(&a.name) == key(&b.name),
    }
}

impl QuestLog {
    /// A reading of the window. `tab` is the open tab when the pixels told it; without, counts on screen mean In
    /// Progress (only that tab shows them), and a list without counts files nowhere. `names_of` gives a quest's
    /// requirements' names (monsters and items) from the quest data. Returns whether the log changed.
    pub fn observe(&mut self, read: &WindowRead, now: f64, names_of: &dyn Fn(u32) -> Vec<String>) -> bool {
        let tab = read.tab.or_else(|| (!read.counts.is_empty()).then_some(Tab::InProgress));
        let reading = (tab, read.quests.clone(), read.counts.clone());
        if self.pending.as_ref() == Some(&reading) {
            self.agreed += 1;
        } else {
            (self.pending, self.agreed) = (Some(reading), 1);
        }
        if self.agreed != AGREE {
            return false;
        }
        match tab {
            Some(Tab::InProgress) => self.in_progress_read(&read.quests, &read.counts, now, names_of),
            Some(Tab::Available) => merge(&mut self.available, &read.quests),
            Some(Tab::Completed) => {
                let changed = merge(&mut self.completed, &read.quests);
                let before = self.in_progress.len();
                let done = &self.completed;
                self.in_progress.retain(|t| !done.iter().any(|c| same(c, &Listed { name: t.name.clone(), id: t.id })));
                changed || self.in_progress.len() != before
            }
            None => false,
        }
    }

    fn in_progress_read(
        &mut self,
        quests: &[Listed],
        counts: &[Count],
        now: f64,
        names_of: &dyn Fn(u32) -> Vec<String>,
    ) -> bool {
        let mut changed = false;
        for quest in quests {
            match self.in_progress.iter_mut().find(|t| same(&Listed { name: t.name.clone(), id: t.id }, quest)) {
                Some(tracked) => tracked.seen = now,
                None => {
                    self.in_progress.push(Tracked {
                        name: quest.name.clone(),
                        id: quest.id,
                        counts: Vec::new(),
                        seen: now,
                    });
                    changed = true;
                }
            }
        }
        // Seen in progress again: not done after all (a log reset, or the data filed it wrongly).
        let before = self.completed.len();
        self.completed.retain(|c| !quests.iter().any(|q| same(c, q)));
        changed |= self.completed.len() != before;
        if counts.is_empty() {
            return changed;
        }
        let named = |t: &Tracked| {
            let names: Vec<String> = t.id.map(names_of).unwrap_or_default().iter().map(|n| key(n)).collect();
            counts.iter().filter(|c| names.contains(&key(&c.what))).count()
        };
        let best = self.in_progress.iter().enumerate().map(|(i, t)| (named(t), i)).max();
        let owner = match best {
            Some((n, i)) if n > 0 => Some(i),
            // None names them: the quest listed alone (one in progress, or one the data lacks) is the selected one.
            _ if quests.len() == 1 => {
                self.in_progress.iter().position(|t| same(&Listed { name: t.name.clone(), id: t.id }, &quests[0]))
            }
            _ => None,
        };
        if let Some(i) = owner
            && self.in_progress[i].counts != counts
        {
            self.in_progress[i].counts = counts.to_vec();
            self.in_progress[i].seen = now;
            changed = true;
        }
        changed
    }

    /// A quest the player dropped or handed in without MapleLens seeing the Completed tab.
    pub fn forget(&mut self, name: &str) {
        self.in_progress.retain(|t| key(&t.name) != key(name));
    }

    pub fn to_json(&self) -> String {
        let listed = |l: &[Listed]| -> Vec<Value> { l.iter().map(|q| json!({"name": q.name, "id": q.id})).collect() };
        let tracked: Vec<Value> = self
            .in_progress
            .iter()
            .map(|t| {
                let counts: Vec<Value> = t.counts.iter().map(|c| json!([c.what, c.have, c.need])).collect();
                json!({"name": t.name, "id": t.id, "counts": counts, "seen": t.seen})
            })
            .collect();
        json!({
            "version": STORE_VERSION,
            "inProgress": tracked,
            "available": listed(&self.available),
            "completed": listed(&self.completed),
        })
        .to_string()
    }

    /// The saved log; an empty one for another version or a damaged file.
    pub fn from_json(text: &str) -> Self {
        let Ok(raw) = serde_json::from_str::<Value>(text) else { return Self::default() };
        if raw.get("version").and_then(Value::as_u64) != Some(STORE_VERSION) {
            return Self::default();
        }
        let id = |v: &Value| v.get("id").and_then(Value::as_u64).and_then(|i| u32::try_from(i).ok());
        let name = |v: &Value| v.get("name").and_then(Value::as_str).map(str::to_string);
        let listed = |k: &str| -> Vec<Listed> {
            raw.get(k)
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(|q| Some(Listed { name: name(q)?, id: id(q) })).collect())
                .unwrap_or_default()
        };
        let count = |c: &Value| -> Option<Count> {
            let c = c.as_array()?;
            Some(Count {
                what: c.first()?.as_str()?.to_string(),
                have: c.get(1)?.as_u64()? as u32,
                need: c.get(2)?.as_u64()? as u32,
            })
        };
        let in_progress = raw
            .get("inProgress")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|t| {
                        Some(Tracked {
                            name: name(t)?,
                            id: id(t),
                            counts: t.get("counts")?.as_array()?.iter().filter_map(count).collect(),
                            seen: t.get("seen").and_then(Value::as_f64).unwrap_or(0.0),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        Self { in_progress, available: listed("available"), completed: listed("completed"), ..Self::default() }
    }
}

/// Adds the quests not listed yet; whether any was.
fn merge(list: &mut Vec<Listed>, quests: &[Listed]) -> bool {
    let before = list.len();
    for quest in quests {
        if !list.iter().any(|q| same(q, quest)) {
            list.push(quest.clone());
        }
    }
    list.len() != before
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::Rect;

    fn read(tab: Option<Tab>, quests: &[(&str, Option<u32>)], counts: &[(&str, u32, u32)]) -> WindowRead {
        WindowRead {
            tab,
            quests: quests.iter().map(|(n, id)| Listed { name: n.to_string(), id: *id }).collect(),
            counts: counts.iter().map(|(w, h, n)| Count { what: w.to_string(), have: *h, need: *n }).collect(),
            rect: Rect::new(0, 0, 10, 10),
            tabs: [None; 3],
        }
    }

    fn names(quest: u32) -> Vec<String> {
        match quest {
            10002 => vec!["Blue Mushroom".into(), "Horny Mushroom".into(), "Blue Mushroom Cap".into()],
            2000 => vec!["Stumpy".into()],
            _ => Vec::new(),
        }
    }

    fn twice(log: &mut QuestLog, read: &WindowRead, now: f64) -> bool {
        assert!(!log.observe(read, now, &names), "one look is not enough");
        log.observe(read, now + 1.0, &names)
    }

    #[test]
    fn counts_go_to_the_quest_they_name() {
        let mut log = QuestLog::default();
        let list = [("Jane and the Mushroom", Some(10002)), ("The Stumpy Problem", Some(2000)), ("A Letter", None)];
        assert!(twice(&mut log, &read(None, &list, &[("Stumpy", 0, 1)]), 100.0), "counts on screen: In Progress");
        assert_eq!(log.in_progress.len(), 3);
        assert_eq!(log.in_progress[1].counts, [Count { what: "Stumpy".into(), have: 0, need: 1 }]);
        assert!(log.in_progress[0].counts.is_empty());
        let later = read(Some(Tab::InProgress), &list, &[("Blue Mushroom", 12, 30), ("Blue Mushroom Cap", 3, 15)]);
        assert!(twice(&mut log, &later, 200.0));
        assert_eq!(log.in_progress[0].counts.len(), 2);
        assert_eq!(log.in_progress[1].counts.len(), 1, "the stump's count stays");
        assert!(!log.observe(&later, 300.0, &names), "the same reading again changes nothing");
    }

    #[test]
    fn a_quest_without_data_takes_the_counts_when_listed_alone() {
        let mut log = QuestLog::default();
        let alone = read(Some(Tab::InProgress), &[("A Letter from Home", None)], &[("Mail", 1, 1)]);
        twice(&mut log, &alone, 10.0);
        assert_eq!(log.in_progress[0].counts.len(), 1);
        let two = read(Some(Tab::InProgress), &[("A Letter from Home", None), ("Other", None)], &[("Mail", 0, 2)]);
        twice(&mut log, &two, 20.0);
        assert_eq!(log.in_progress[0].counts[0].have, 1, "two listed: whose counts they are cannot be told");
    }

    #[test]
    fn completed_quests_leave_the_progress_list_and_the_log_survives_the_disk() {
        let mut log = QuestLog::default();
        twice(&mut log, &read(Some(Tab::InProgress), &[("The Stumpy Problem", Some(2000))], &[("Stumpy", 1, 1)]), 1.0);
        twice(&mut log, &read(Some(Tab::Available), &[("Jane and the Mushroom", Some(10002))], &[]), 2.0);
        assert!(twice(&mut log, &read(Some(Tab::Completed), &[("The Stumpy Problem", Some(2000))], &[]), 3.0));
        assert!(log.in_progress.is_empty());
        assert_eq!((log.available.len(), log.completed.len()), (1, 1));
        assert!(!twice(&mut log, &read(None, &[("Mystery", None)], &[]), 4.0), "no tab, no counts: filed nowhere");
        twice(&mut log, &read(Some(Tab::InProgress), &[("A Letter", None)], &[("Mail", 0, 1)]), 5.0);
        let saved = QuestLog::from_json(&log.to_json());
        assert_eq!(
            (saved.in_progress, saved.available, saved.completed),
            (log.in_progress.clone(), log.available.clone(), log.completed.clone())
        );
        assert_eq!(QuestLog::from_json("{}"), QuestLog::default());
        log.forget("a letter");
        assert!(log.in_progress.is_empty());
    }
}
