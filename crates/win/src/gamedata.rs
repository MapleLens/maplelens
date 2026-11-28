//! Game data for the character helper's advice: each priced piece of equipment's and scroll's requirements, slots
//! and stats, and its icon (to tell worn pieces and inventory items apart), from maplestory.io's MapleStory Classic
//! World set (`config::ITEM_API`, the source of the sold items' pictures and the potions' icons).
//!
//! Kept in %LOCALAPPDATA%\MapleLens\cache\items as read (`<id>.json`: our own `ItemInfo`, never the page; `<id>.png`:
//! the icon, downloaded at run time like every icon, never committed). Nothing is fetched before the Character Stat
//! window was first found (a new install must not gather the whole list unasked), then one request every
//! `REQUEST_GAP` in the background: items in the price list only (what advice can name with a price), and once each.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use maplelens_core::character::advice::{AP_RESET, GameData};
use maplelens_core::character::gear::{Category, ItemInfo};
use maplelens_core::config;
use maplelens_core::market::catalog::Catalog;

use crate::paths;
use crate::potions::fetch;

/// One request at a time, this far apart: about half an hour for the price list's ~900 pieces and scrolls, once.
const REQUEST_GAP: Duration = Duration::from_secs(2);
/// After a failure (the site down, offline), wait this long before the next request.
const FAILURE_WAIT: Duration = Duration::from_secs(300);

/// An item's icon for the readers: (id, name, PNG).
pub type ItemIcon = (u32, String, Vec<u8>);

fn dir() -> PathBuf {
    paths::data_dir().join("cache").join("items")
}

/// What to gather: (id, name) of each piece and scroll, the prices by id, the AP Reset Scroll's price.
type Wanted = (Vec<(u32, String)>, HashMap<u32, f64>, Option<f64>);

/// The price list's equipment and scrolls, with their prices by id, and the AP Reset Scroll's price.
fn wanted(catalog: &Catalog) -> Wanted {
    let (mut ids, mut prices, mut reset) = (Vec::new(), HashMap::new(), None);
    for item in catalog.items() {
        if item.name == AP_RESET {
            reset = item.price;
        }
        let Some(id) = item.game_id().and_then(|id| u32::try_from(id).ok()) else { continue };
        if Category::of_item(id).is_some() || Category::of_scroll(id).is_some() {
            ids.push((id, item.name.clone()));
            if let Some(price) = item.price {
                prices.insert(id, price);
            }
        }
    }
    (ids, prices, reset)
}

/// Start gathering once `start` is first sent (the Stat window seen). The data fills `data` as it comes; icons go
/// out on the returned channel.
pub fn spawn(catalog: Arc<Catalog>, start: Receiver<()>, data: Arc<Mutex<GameData>>) -> Receiver<ItemIcon> {
    let (tx, rx) = mpsc::channel();
    let started = std::thread::Builder::new().name("game-data".into()).spawn(move || {
        if start.recv().is_err() {
            return;
        }
        gather(&catalog, &data, &tx);
    });
    if let Err(error) = started {
        crate::warn!("could not start the game data download: {error}");
    }
    rx
}

fn gather(catalog: &Catalog, data: &Mutex<GameData>, icons: &Sender<ItemIcon>) {
    let (ids, prices, reset) = wanted(catalog);
    let dir = dir();
    let mut missing = Vec::new();
    {
        let mut data = data.lock().unwrap_or_else(|e| e.into_inner());
        data.prices = prices;
        data.ap_reset_price = reset;
        for (id, name) in &ids {
            match std::fs::read_to_string(dir.join(format!("{id}.json")))
                .ok()
                .and_then(|t| serde_json::from_str(&t).ok())
            {
                Some(info) => {
                    data.items.insert(*id, info);
                    if let Ok(png) = std::fs::read(dir.join(format!("{id}.png"))) {
                        let _ = icons.send((*id, name.clone(), png));
                    }
                }
                None => missing.push((*id, name.clone())),
            }
        }
    }
    crate::info!("game data: {} items on disk, {} to download", ids.len() - missing.len(), missing.len());
    for (id, name) in missing {
        let url = format!("{}/item/{id}", config::ITEM_API);
        let answer = fetch(&url);
        // Some listed items are not in the set (404): skip those at once.
        if answer.as_ref().is_err_and(|e| e.0.contains("404")) {
            std::thread::sleep(REQUEST_GAP);
            continue;
        }
        match answer.ok().and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok()) {
            Some(json) => {
                let Some(info) = ItemInfo::from_mcw(&json) else { continue };
                if let Ok(text) = serde_json::to_string(&info) {
                    let _ = paths::write_atomic(&dir.join(format!("{id}.json")), text.as_bytes());
                }
                // The icon is in the answer already (base64): no second request.
                let png =
                    json.pointer("/metaInfo/iconRaw").and_then(|v| v.as_str()).and_then(|b| STANDARD.decode(b).ok());
                if let Some(png) = png {
                    let _ = paths::write_atomic(&dir.join(format!("{id}.png")), &png);
                    if icons.send((id, name, png)).is_err() {
                        return; // the reader has stopped
                    }
                }
                data.lock().unwrap_or_else(|e| e.into_inner()).items.insert(id, info);
                std::thread::sleep(REQUEST_GAP);
            }
            None => {
                crate::debug!("game data for {id} unavailable; waiting");
                std::thread::sleep(FAILURE_WAIT);
            }
        }
    }
}
