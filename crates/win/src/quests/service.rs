//! Quest lookups for the panel. The quest and monster lists and every map's spawns load in the background (from
//! disk while fresh); the quest the player opens is filled in by a second thread: the quest itself, its NPC's and
//! items' names, then meowdb.com's drops. Nothing here waits on the network while a lock is held, and `guide`
//! builds from whatever is known so far.

use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

use maplelens_core::config;
use maplelens_core::market::catalog::Catalog;
use maplelens_core::quest::book::QuestBook;
use maplelens_core::quest::data::{parse_mob_list, parse_quest, parse_quest_list};
use maplelens_core::quest::drops::{Drop, page_for};
use maplelens_core::quest::guide::{Guide, Lookups};
use maplelens_core::quest::spawns::SpawnIndex;
use maplelens_core::quest::{MobName, Quest, QuestName};

use super::client;
use super::store::{MOBS, QUESTS, Store};
use crate::net::NetError;
use crate::paths;

#[derive(Default)]
struct State {
    book: QuestBook,
    mobs: HashMap<u32, MobName>,
    spawns: Option<SpawnIndex>,
    quests: HashMap<u32, Quest>,
    items: HashMap<u32, String>,
    npcs: HashMap<u32, String>,
    /// By the game's item id, with when meowdb.com was asked (unix seconds).
    drops: HashMap<u32, (f64, Vec<Drop>)>,
}

pub struct QuestService {
    state: Mutex<State>,
    wanted: Mutex<Option<u32>>,
    wake: Condvar,
    store: Store,
}

impl QuestService {
    pub fn new(store: Store) -> Arc<Self> {
        let state =
            State { items: store.item_names(), npcs: store.npc_names(), drops: store.drops(), ..State::default() };
        Arc::new(Self { state: Mutex::new(state), wanted: Mutex::new(None), wake: Condvar::new(), store })
    }

    /// Start the two threads: the lists and spawns, and the quest the player opens.
    pub fn start(self: &Arc<Self>) {
        let service = self.clone();
        std::thread::Builder::new()
            .name("quest-data".into())
            .spawn(move || service.load_lists())
            .expect("spawning the quest data thread");
        let service = self.clone();
        std::thread::Builder::new()
            .name("quest-lookup".into())
            .spawn(move || service.serve())
            .expect("spawning the quest lookup thread");
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Whether the quest list is in, so titles can be matched.
    pub fn is_ready(&self) -> bool {
        !self.state().book.is_empty()
    }

    /// The quest a read title names.
    pub fn lookup(&self, read: &str) -> Option<QuestName> {
        self.state().book.lookup(read).cloned()
    }

    /// Fill in `quest` next (the one the player has open).
    pub fn want(&self, quest: u32) {
        *self.wanted.lock().unwrap_or_else(|e| e.into_inner()) = Some(quest);
        self.wake.notify_one();
    }

    /// The guide as far as it is known; None until the quest itself is.
    pub fn guide(&self, quest: u32, catalog: Option<&Catalog>) -> Option<Guide> {
        let state = self.state();
        let found = state.quests.get(&quest)?;
        let drops = |item: u32| state.drops.get(&item).map(|(_, drops)| drops.clone());
        let lookups = Lookups {
            mobs: &state.mobs,
            items: &state.items,
            npc: found.npc.and_then(|npc| state.npcs.get(&npc)).map(String::as_str),
            spawns: state.spawns.as_ref(),
            catalog,
            drops: &drops,
        };
        Some(Guide::build(found, &lookups))
    }

    /// A saved answer while fresh, else asked again (a stale copy still serves when that fails).
    fn fresh_or_fetch(&self, file: &str, fetch: impl Fn() -> Result<Vec<u8>, NetError>) -> Option<Vec<u8>> {
        let saved = self.store.read(file);
        if let Some((bytes, true)) = saved {
            return Some(bytes);
        }
        match fetch() {
            Ok(bytes) => {
                self.store.write(file, &bytes);
                Some(bytes)
            }
            Err(error) => {
                crate::warn!("could not fetch {file}: {error}");
                saved.map(|(bytes, _)| bytes)
            }
        }
    }

    /// Ask until it is in: without the lists there is nothing to show.
    fn until_loaded<T>(&self, what: &str, load: impl Fn() -> Option<T>) -> T {
        loop {
            match load() {
                Some(value) => return value,
                None => {
                    crate::warn!("no {what} yet; trying again");
                    std::thread::sleep(Duration::from_secs_f64(config::MAP_RETRY_S));
                }
            }
        }
    }

    fn load_lists(&self) {
        let quests = self.until_loaded("quest list", || {
            parse_quest_list(&self.fresh_or_fetch(QUESTS, client::fetch_quest_list)?).ok()
        });
        crate::info!("{} quests listed", quests.len());
        self.state().book = QuestBook::new(quests);
        let mobs = self
            .until_loaded("monster list", || parse_mob_list(&self.fresh_or_fetch(MOBS, client::fetch_mob_list)?).ok());
        self.state().mobs = mobs.into_iter().map(|m| (m.id, m)).collect();
        let spawns = self.until_loaded("spawns", || {
            let saved = self.store.spawns();
            if let Some((spawns, true)) = saved {
                return Some(spawns);
            }
            match client::fetch_spawns() {
                Ok(spawns) => {
                    self.store.save_spawns(&spawns);
                    Some(spawns)
                }
                Err(error) => {
                    crate::warn!("could not fetch the spawns: {error}");
                    saved.map(|(spawns, _)| spawns)
                }
            }
        });
        crate::info!("spawns of {} maps loaded", spawns.len());
        self.state().spawns = Some(SpawnIndex::new(&spawns));
    }

    fn serve(&self) {
        loop {
            let quest = {
                let mut wanted = self.wanted.lock().unwrap_or_else(|e| e.into_inner());
                while wanted.is_none() {
                    wanted = self.wake.wait(wanted).unwrap_or_else(|e| e.into_inner());
                }
                wanted.expect("woken with a quest")
            };
            let complete = self.fill(quest);
            let mut wanted = self.wanted.lock().unwrap_or_else(|e| e.into_inner());
            if complete && *wanted == Some(quest) {
                *wanted = None;
            } else if !complete {
                // Something failed: try again later, unless another quest is asked for meanwhile.
                let pause = Duration::from_secs_f64(config::MAP_RETRY_S);
                let _ = self.wake.wait_timeout(wanted, pause);
            }
        }
    }

    /// Everything the guide needs about `quest`; false when a request failed (it is asked again later).
    fn fill(&self, quest: u32) -> bool {
        if !self.state().quests.contains_key(&quest) {
            let Some(bytes) = self.fresh_or_fetch(&Store::quest_file(quest), || client::fetch_quest(quest)) else {
                return false;
            };
            match parse_quest(&bytes) {
                Ok(found) => self.state().quests.insert(quest, found),
                Err(error) => {
                    crate::warn!("quest {quest} unreadable: {error}");
                    return false;
                }
            };
        }
        let found = self.state().quests[&quest].clone();
        self.fill_names(&found) && self.fill_drops(&found)
    }

    fn fill_names(&self, quest: &Quest) -> bool {
        let mut complete = true;
        let mut changed = false;
        if let Some(npc) = quest.npc.filter(|npc| !self.state().npcs.contains_key(npc)) {
            match client::fetch_npc_name(npc) {
                Ok(name) => {
                    self.state().npcs.insert(npc, name.unwrap_or_default());
                    changed = true;
                }
                Err(error) => {
                    crate::warn!("could not name NPC {npc}: {error}");
                    complete = false;
                }
            }
        }
        for need in &quest.items {
            if self.state().items.contains_key(&need.id) {
                continue;
            }
            match client::fetch_item_name(need.id) {
                Ok(Some(name)) => {
                    self.state().items.insert(need.id, name);
                    changed = true;
                }
                Ok(None) => {}
                Err(error) => {
                    crate::warn!("could not name item {}: {error}", need.id);
                    complete = false;
                }
            }
        }
        if changed {
            let state = self.state();
            self.store.save_names(&state.items, &state.npcs);
        }
        complete
    }

    /// meowdb.com's drops for the quest's items not asked about this week: its page once, then each item's list.
    fn fill_drops(&self, quest: &Quest) -> bool {
        let now = paths::now_unix();
        let missing: Vec<(u32, Option<String>)> = {
            let state = self.state();
            let stale =
                |item: &u32| state.drops.get(item).is_none_or(|(at, _)| now - at > config::QUEST_DATA_MAX_AGE_S);
            quest.items.iter().filter(|n| stale(&n.id)).map(|n| (n.id, state.items.get(&n.id).cloned())).collect()
        };
        if missing.is_empty() {
            return true;
        }
        let pages = match client::fetch_item_pages(quest.id) {
            Ok(pages) => pages,
            Err(error) => {
                crate::warn!("meowdb.com: no page for quest {}: {error}", quest.id);
                return false;
            }
        };
        let mut complete = true;
        for (item, name) in missing {
            // An item meowdb.com does not link drops from nothing it knows: remembered as such, not asked again.
            let drops = match name.and_then(|name| page_for(&pages, &name)) {
                None => Ok(Vec::new()),
                Some(page) => client::fetch_drops(page),
            };
            match drops {
                Ok(drops) => {
                    self.state().drops.insert(item, (now, drops));
                }
                Err(error) => {
                    crate::warn!("meowdb.com: no drops for item {item}: {error}");
                    complete = false;
                }
            }
        }
        let state = self.state();
        self.store.save_drops(&state.drops);
        complete
    }
}
