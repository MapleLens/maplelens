//! Every map on disk (what the prefetch and the map helper cached) as one world: the maps, and the portal graph the
//! route is found in. A thread builds it once the map guide is first opened and again whenever the cache has grown or
//! changed (the prefetch keeps adding maps for a while after the first start), never on the UI thread.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use maplelens_core::mapinfo::MapInfo;
use maplelens_core::mapinfo::data::map_from_json;
use maplelens_core::route::Graph;

/// How often the cache is looked at for new maps.
const LOOK_EVERY: Duration = Duration::from_secs(30);

pub struct World {
    pub maps: Vec<MapInfo>,
    pub graph: Graph,
    by_id: HashMap<u32, usize>,
    /// Counts the builds: a new one makes the guide rate and route again.
    pub generation: u64,
}

impl World {
    pub fn new(maps: Vec<MapInfo>, generation: u64) -> Self {
        let graph = Graph::new(&maps);
        let by_id = maps.iter().enumerate().map(|(i, m)| (m.id, i)).collect();
        Self { maps, graph, by_id, generation }
    }

    pub fn map(&self, id: u32) -> Option<&MapInfo> {
        self.by_id.get(&id).map(|&i| &self.maps[i])
    }

    /// Every copy of a place's maps (maps sharing its street and name).
    pub fn maps_of(&self, place: usize) -> impl Iterator<Item = &MapInfo> {
        self.graph.places.get(place).into_iter().flat_map(|p| p.ids.iter().filter_map(|&id| self.map(id)))
    }
}

/// The world as last built (None until the first build is done), shared with the UI.
pub type Shared = Arc<Mutex<Option<Arc<World>>>>;

/// The map files in `folder`: how many and the newest change, which say whether to build again.
fn stamp(folder: &Path) -> (usize, Option<SystemTime>) {
    let Ok(entries) = std::fs::read_dir(folder) else { return (0, None) };
    let files: Vec<_> = entries
        .flatten()
        .filter(|e| {
            e.file_name().to_str().is_some_and(|n| n.ends_with(".json") && n.starts_with(|c: char| c.is_ascii_digit()))
        })
        .collect();
    let newest = files.iter().filter_map(|e| e.metadata().ok()?.modified().ok()).max();
    (files.len(), newest)
}

fn load(folder: &Path) -> Vec<MapInfo> {
    let Ok(entries) = std::fs::read_dir(folder) else { return Vec::new() };
    let mut maps: Vec<MapInfo> = entries
        .flatten()
        .filter(|e| {
            e.file_name().to_str().is_some_and(|n| n.ends_with(".json") && n.starts_with(|c: char| c.is_ascii_digit()))
        })
        .filter_map(|e| map_from_json(&std::fs::read_to_string(e.path()).ok()?))
        .collect();
    maps.sort_by_key(|m| m.id);
    maps
}

/// Start building the world from `folder` (the map cache) in the background.
pub fn spawn(folder: PathBuf) -> Shared {
    let shared: Shared = Arc::new(Mutex::new(None));
    let out = shared.clone();
    let started = std::thread::Builder::new().name("map-world".into()).spawn(move || {
        let (mut last, mut generation) = ((0, None), 0);
        loop {
            let now = stamp(&folder);
            if now != last {
                last = now;
                generation += 1;
                let world = World::new(load(&folder), generation);
                crate::info!(
                    "map guide: {} maps, {} places, {} exits",
                    world.maps.len(),
                    world.graph.places.len(),
                    world.graph.places.iter().map(|p| p.exits.len()).sum::<usize>()
                );
                *out.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(world));
            }
            std::thread::sleep(LOOK_EVERY);
        }
    });
    if let Err(error) = started {
        crate::warn!("could not start the map guide's loader: {error}");
    }
    shared
}
