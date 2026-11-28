//! The quest helper's requests: maplestory.io's Classic World data (public, no key), and meowdb.com's quest pages and
//! drop lists, one request at a time `MEOWDB_GAP_S` apart and only for the quest the player has open.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use maplelens_core::config;
use maplelens_core::mapinfo::data::{parse_npc, parse_search};
use maplelens_core::quest::data::{parse_item_name, parse_spawns};
use maplelens_core::quest::drops::{Drop, drops_url, item_pages, parse_drops, quest_url};
use maplelens_core::quest::spawns::MapSpawns;

use crate::maps::client::{get_from, in_parallel};
use crate::net::{NetError, agent};

/// More than the data set has of each (about 350 quests, 120 monsters, 350 maps): every one in one request.
const LIST_COUNT: u32 = 3000;
/// A meowdb.com page is about 300 KB.
const MAX_PAGE_BYTES: u64 = 4 * 1024 * 1024;
/// Some listed maps are not there (event maps answer 404); more failures than this share means the server is
/// struggling, and the spawns are fetched again later rather than kept with holes.
const MAX_MISSING_MAPS: f64 = 0.1;

fn get(path: &str) -> Result<Vec<u8>, NetError> {
    get_from(config::QUEST_API, path)
}

/// Every quest's id and name (`quest::data::parse_quest_list` reads it).
pub fn fetch_quest_list() -> Result<Vec<u8>, NetError> {
    get(&format!("quest?count={LIST_COUNT}"))
}

pub fn fetch_quest(id: u32) -> Result<Vec<u8>, NetError> {
    get(&format!("quest/{id}"))
}

/// Every monster's id, name and level (`quest::data::parse_mob_list` reads it).
pub fn fetch_mob_list() -> Result<Vec<u8>, NetError> {
    get(&format!("mob?count={LIST_COUNT}"))
}

pub fn fetch_item_name(id: u32) -> Result<Option<String>, NetError> {
    match get(&format!("item/{id}/name")) {
        Ok(bytes) => Ok(parse_item_name(&bytes)),
        Err(error) if error.is_not_found() => Ok(None),
        Err(error) => Err(error),
    }
}

pub fn fetch_npc_name(id: u32) -> Result<Option<String>, NetError> {
    match get(&format!("npc/{id}")) {
        Ok(bytes) => Ok(parse_npc(&bytes, id).map(|npc| npc.name)),
        Err(error) if error.is_not_found() => Ok(None),
        Err(error) => Err(error),
    }
}

/// Every map's spawn points: the map list, then each map (a few at a time; about 30 MB in all, once a week).
pub fn fetch_spawns() -> Result<Vec<MapSpawns>, NetError> {
    let maps = parse_search(&get(&format!("map?count={LIST_COUNT}"))?).map_err(NetError)?;
    let answers = in_parallel(&maps, |map| get(&format!("map/{}", map.id)));
    let mut spawns = Vec::with_capacity(maps.len());
    let mut missing = 0;
    for (map, answer) in maps.iter().zip(answers) {
        match answer.and_then(|bytes| parse_spawns(&bytes).map_err(NetError)) {
            Ok(found) => spawns.push(found),
            Err(error) => {
                missing += 1;
                crate::debug!("no spawns for map {} ({}): {error}", map.id, map.name);
            }
        }
    }
    if missing as f64 > MAX_MISSING_MAPS * maps.len() as f64 {
        return Err(NetError(format!("{missing} of {} maps could not be read", maps.len())));
    }
    Ok(spawns)
}

/// One meowdb.com request, never sooner than `MEOWDB_GAP_S` after the last one.
fn meowdb(url: &str) -> Result<Vec<u8>, NetError> {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(at) = *last {
        let gap = Duration::from_secs_f64(config::MEOWDB_GAP_S);
        std::thread::sleep(gap.saturating_sub(at.elapsed()));
    }
    *last = Some(Instant::now());
    let mut response =
        agent(config::MAP_REQUEST_TIMEOUT_S).get(url).call().map_err(|e| NetError(format!("{e} for {url}")))?;
    match response.status().as_u16() {
        200 => response
            .body_mut()
            .with_config()
            .limit(MAX_PAGE_BYTES)
            .read_to_vec()
            .map_err(|e| NetError(format!("{e} for {url}"))),
        status => Err(NetError(format!("HTTP {status} for {url}"))),
    }
}

/// The meowdb.com item pages the quest's page links, by item name.
pub fn fetch_item_pages(quest: u32) -> Result<HashMap<String, u32>, NetError> {
    let page = meowdb(&quest_url(quest))?;
    Ok(item_pages(&String::from_utf8_lossy(&page)))
}

pub fn fetch_drops(item_page: u32) -> Result<Vec<Drop>, NetError> {
    parse_drops(&meowdb(&drops_url(item_page))?).map_err(NetError)
}
