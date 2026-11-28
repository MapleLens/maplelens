//! The quest helper: beside the game's Quest window, what the quests in progress ask for, where to hunt their monsters
//! and how to get their items (maplestory.io's Classic World data, NiaDB's drops, the price list).
//! `maplelens --quest NAME OUT.png` draws the panel for a named quest.

pub mod client;
pub mod service;
pub mod store;

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use maplelens_core::image::encode_png_rgba;
use maplelens_core::market::catalog::Catalog;
use maplelens_core::quest::guide::Guide;
use maplelens_core::render::quest_card::render_quest_card;

use service::QuestService;
use store::Store;

/// The quest list is one small request.
const LIST_WAIT: Duration = Duration::from_secs(60);
/// The first run downloads every map's spawns (about 30 MB).
const GUIDE_WAIT: Duration = Duration::from_secs(300);
const POLL: Duration = Duration::from_millis(250);

/// The real service: maplestory.io behind the disk cache.
pub fn service() -> Arc<QuestService> {
    let service = QuestService::new(Store::standard());
    service.start();
    service
}

/// `--quest NAME OUT.png`: the panel for the quest named `name`, drawn with live data; returns what it says.
pub fn preview(name: &str, out: &Path, catalog: &Catalog) -> Result<String, String> {
    let service = service();
    let started = Instant::now();
    while !service.is_ready() {
        if started.elapsed() > LIST_WAIT {
            return Err("the quest list could not be loaded (see maplelens.log)".into());
        }
        std::thread::sleep(POLL);
    }
    let quest = service.lookup(name).ok_or_else(|| format!("no single quest is named {name:?}"))?;
    service.want(quest.id);
    let started = Instant::now();
    let guide = loop {
        let none = |_: u32, _: &std::collections::HashMap<u32, maplelens_core::quest::MobName>| None;
        let with = service::GuideInputs { catalog: Some(catalog), drops: &none, counts: &[], here: None, route: None };
        let guide = service.guide(quest.id, &with);
        match guide {
            Some(guide) if guide.is_complete() => break guide,
            // Whatever is known by then: the panel says what is still being looked up.
            Some(guide) if started.elapsed() > GUIDE_WAIT => break guide,
            None if started.elapsed() > GUIDE_WAIT => return Err(format!("quest {} could not be loaded", quest.id)),
            _ => std::thread::sleep(POLL),
        }
    };
    let fonts = crate::app::system_fonts().ok_or("no Tahoma, Segoe UI or Arial to draw with")?;
    let card = render_quest_card(&fonts, &guide, 1.0);
    std::fs::write(out, encode_png_rgba(card.width, card.height, &card.data)).map_err(|e| e.to_string())?;
    Ok(summary(&guide))
}

/// The guide as text, for the console.
fn summary(guide: &Guide) -> String {
    let mut lines = vec![format!("{} (quest {}, {})", guide.name, guide.quest, guide.area)];
    for hunt in &guide.hunts {
        let maps: Vec<String> =
            hunt.spots.iter().flatten().map(|s| format!("{} ({} spawns)", s.name, s.count)).collect();
        lines.push(format!("  hunt {} x{}: {}", hunt.name, hunt.count, maps.join(", ")));
    }
    for item in &guide.items {
        let sources: Vec<String> = item.sources.iter().flatten().map(|s| s.name.clone()).collect();
        let price =
            item.market.as_ref().and_then(|m| m.price).map_or("no market price".into(), |p| format!("~{p} each"));
        lines.push(format!("  bring {} x{}: drops from [{}], {price}", item.name, item.count, sources.join(", ")));
    }
    lines.join("\n")
}
