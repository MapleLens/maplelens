//! The quest helper's data on disk, so a quest opened again is answered at once (and offline):
//! %LOCALAPPDATA%\MapleLens\cache\quests: the quest and monster lists and each quest as maplestory.io answered,
//! the spawns, item and NPC names, and meowdb.com's drops (each with when it was asked).

use std::collections::HashMap;
use std::path::PathBuf;

use maplelens_core::config;
use maplelens_core::quest::data::{names_from_json, names_to_json, spawns_from_json, spawns_to_json};
use maplelens_core::quest::drops::{Drop, drops_from_json, drops_to_json};
use maplelens_core::quest::spawns::MapSpawns;

use crate::maps::cache::cache_dir;
use crate::paths;

pub const QUESTS: &str = "quests.json";
pub const MOBS: &str = "mobs.json";
const SPAWNS: &str = "spawns.json";
const ITEMS: &str = "items.json";
const NPCS: &str = "npcs.json";
const DROPS: &str = "drops.json";

pub struct Store {
    folder: PathBuf,
}

impl Store {
    pub fn new(folder: PathBuf) -> Self {
        Self { folder }
    }

    pub fn standard() -> Self {
        Self::new(cache_dir().join("quests"))
    }

    /// A saved file and whether it is still fresh (younger than `QUEST_DATA_MAX_AGE_S`).
    pub fn read(&self, name: &str) -> Option<(Vec<u8>, bool)> {
        let path = self.folder.join(name);
        let age = std::fs::metadata(&path).ok()?.modified().ok()?.elapsed().map_or(0.0, |a| a.as_secs_f64());
        Some((std::fs::read(path).ok()?, age < config::QUEST_DATA_MAX_AGE_S))
    }

    pub fn write(&self, name: &str, bytes: &[u8]) {
        if let Err(error) = paths::write_atomic(&self.folder.join(name), bytes) {
            crate::warn!("could not write the quest cache {name}: {error}");
        }
    }

    pub fn quest_file(id: u32) -> String {
        format!("quest-{id}.json")
    }

    pub fn spawns(&self) -> Option<(Vec<MapSpawns>, bool)> {
        let (bytes, fresh) = self.read(SPAWNS)?;
        Some((spawns_from_json(&String::from_utf8_lossy(&bytes))?, fresh))
    }

    pub fn save_spawns(&self, spawns: &[MapSpawns]) {
        self.write(SPAWNS, spawns_to_json(spawns).as_bytes());
    }

    fn names(&self, file: &str) -> HashMap<u32, String> {
        self.read(file).map(|(bytes, _)| names_from_json(&String::from_utf8_lossy(&bytes))).unwrap_or_default()
    }

    /// Item and NPC names (they never change, so never stale).
    pub fn item_names(&self) -> HashMap<u32, String> {
        self.names(ITEMS)
    }

    pub fn npc_names(&self) -> HashMap<u32, String> {
        self.names(NPCS)
    }

    pub fn save_names(&self, items: &HashMap<u32, String>, npcs: &HashMap<u32, String>) {
        self.write(ITEMS, names_to_json(items).as_bytes());
        self.write(NPCS, names_to_json(npcs).as_bytes());
    }

    pub fn drops(&self) -> HashMap<u32, (f64, Vec<Drop>)> {
        self.read(DROPS).map(|(bytes, _)| drops_from_json(&String::from_utf8_lossy(&bytes))).unwrap_or_default()
    }

    pub fn save_drops(&self, drops: &HashMap<u32, (f64, Vec<Drop>)>) {
        self.write(DROPS, drops_to_json(drops).as_bytes());
    }
}
