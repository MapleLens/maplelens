//! Quest lookups for the panel. The quest and monster lists and every map's spawns load in the background (from
//! disk while fresh); the quests the player has in progress are filled in by a second thread: the quest itself, its
//! NPC's and items' names. Who drops the items comes from the drop book (NiaDB), passed in. Nothing here waits on the network while a lock is held, and `guide`
//! builds from whatever is known so far.

use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

use maplelens_core::config;
use maplelens_core::market::catalog::Catalog;
use maplelens_core::quest::book::QuestBook;
use maplelens_core::quest::data::{parse_mob_list, parse_quest, parse_quest_list};
use maplelens_core::quest::drops::Drop;
use maplelens_core::quest::guide::{Guide, Lookups, Route};
use maplelens_core::quest::spawns::SpawnIndex;
use maplelens_core::quest::window::{Count, WindowRead, read_window};
use maplelens_core::quest::{MobName, Quest, QuestName};
use maplelens_core::vision::map_tooltip::TextLine;

use super::client;
use super::store::{MOBS, QUESTS, Store};
use crate::net::NetError;

#[derive(Default)]
struct State {
    book: QuestBook,
    mobs: HashMap<u32, MobName>,
    spawns: Option<SpawnIndex>,
    quests: HashMap<u32, Quest>,
    items: HashMap<u32, String>,
    npcs: HashMap<u32, String>,
}

/// What a guide is built from besides the quest data.
pub struct GuideInputs<'a> {
    pub catalog: Option<&'a Catalog>,
    /// An item's droppers, given the quest data's monsters; None while NiaDB's lists are coming in.
    pub drops: &'a dyn Fn(u32, &HashMap<u32, MobName>) -> Option<Vec<Drop>>,
    pub counts: &'a [Count],
    pub here: Option<&'a str>,
    pub route: Option<&'a dyn Route>,
}

pub struct QuestService {
    state: Mutex<State>,
    /// Quests to fill in, the most wanted first.
    wanted: Mutex<Vec<u32>>,
    wake: Condvar,
    store: Store,
}

impl QuestService {
    pub fn new(store: Store) -> Arc<Self> {
        let state = State { items: store.item_names(), npcs: store.npc_names(), ..State::default() };
        Arc::new(Self { state: Mutex::new(state), wanted: Mutex::new(Vec::new()), wake: Condvar::new(), store })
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

    /// The Quest window in a frame's OCR'd lines, its titles matched against the quest list (none matched before it
    /// is in).
    pub fn read_window(&self, lines: &[TextLine]) -> Option<WindowRead> {
        read_window(lines, &self.state().book)
    }

    /// The quest a read title names.
    pub fn lookup(&self, read: &str) -> Option<QuestName> {
        self.state().book.lookup(read).cloned()
    }

    /// Fill in `quest` (a quest the player has in progress); the latest asked goes first.
    pub fn want(&self, quest: u32) {
        if self.state().quests.contains_key(&quest) {
            return;
        }
        let mut wanted = self.wanted.lock().unwrap_or_else(|e| e.into_inner());
        wanted.retain(|q| *q != quest);
        wanted.insert(0, quest);
        self.wake.notify_one();
    }

    /// The guide as far as it is known; None until the quest itself is. `drops` turns NiaDB's lists around (`None`
    /// while they are still coming in).
    pub fn guide(&self, quest: u32, with: &GuideInputs<'_>) -> Option<Guide> {
        let state = self.state();
        let found = state.quests.get(&quest)?;
        let lookups = Lookups {
            mobs: &state.mobs,
            items: &state.items,
            npc: found.npc.and_then(|npc| state.npcs.get(&npc)).map(String::as_str),
            spawns: state.spawns.as_ref(),
            catalog: with.catalog,
            drops: &|item| (with.drops)(item, &state.mobs),
            counts: with.counts,
            here: with.here,
            route: with.route,
        };
        Some(Guide::build(found, &lookups))
    }

    /// The names of a known quest's monsters and items (what its counts are called).
    pub fn requirement_names(&self, quest: u32) -> Vec<String> {
        let state = self.state();
        let Some(found) = state.quests.get(&quest) else { return Vec::new() };
        let mobs = found.mobs.iter().filter_map(|n| state.mobs.get(&n.id).map(|m| m.name.clone()));
        mobs.chain(found.items.iter().filter_map(|n| state.items.get(&n.id).cloned())).collect()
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
                while wanted.is_empty() {
                    wanted = self.wake.wait(wanted).unwrap_or_else(|e| e.into_inner());
                }
                wanted[0]
            };
            let complete = self.fill(quest);
            let mut wanted = self.wanted.lock().unwrap_or_else(|e| e.into_inner());
            wanted.retain(|q| *q != quest);
            if !complete {
                // Something failed: last in line, tried again after a pause.
                wanted.push(quest);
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
        self.fill_names(&found)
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
}
