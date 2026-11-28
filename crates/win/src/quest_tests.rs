//! The quest helper's Windows side: its disk cache, and (live) the whole lookup against maplestory.io and meowdb.com.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use maplelens_core::quest::spawns::MapSpawns;

use crate::quests::service::QuestService;
use crate::quests::store::Store;

fn temp_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("maplelens-quest-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

#[test]
fn the_cache_keeps_what_was_looked_up() {
    let dir = temp_dir("store");
    let store = Store::new(dir.clone());
    assert!(store.read("quests.json").is_none() && store.spawns().is_none());
    store.write("quests.json", b"[]");
    assert_eq!(store.read("quests.json"), Some((b"[]".to_vec(), true)), "just written: fresh");
    let map = MapSpawns {
        id: 1,
        name: "Ant Tunnel IV".into(),
        street: "Dungeon".into(),
        is_town: false,
        mobs: vec![(19, 41)],
    };
    store.save_spawns(std::slice::from_ref(&map));
    assert_eq!(store.spawns(), Some((vec![map], true)));
    let items = HashMap::from([(4_000_019, "Horny Mushroom Cap".to_string())]);
    let npcs = HashMap::from([(103, "Jane".to_string())]);
    store.save_names(&items, &npcs);
    assert_eq!((store.item_names(), store.npc_names()), (items, npcs));
    let _ = std::fs::remove_dir_all(dir);
}

/// The whole lookup, live (`cargo test -p maplelens live_quest -- --ignored --nocapture`): the lists and every map's
/// spawns, into a fresh cache.
#[test]
#[ignore = "needs the network"]
fn live_quest_guide() {
    let dir = temp_dir("live");
    let service = QuestService::new(Store::new(dir.clone()));
    service.start();
    let started = Instant::now();
    while !service.is_ready() {
        assert!(started.elapsed() < Duration::from_secs(60), "the quest list");
        std::thread::sleep(Duration::from_millis(200));
    }
    let jane = service.lookup("Jane and the Mushroom").expect("the quest");
    assert_eq!(jane.id, 10002);
    service.want(jane.id);
    let guide = loop {
        let none = |_: u32, _: &HashMap<u32, maplelens_core::quest::MobName>| None;
        let with =
            crate::quests::service::GuideInputs { catalog: None, drops: &none, counts: &[], here: None, route: None };
        match service.guide(jane.id, &with) {
            Some(guide) if guide.hunts.iter().all(|h| h.spots.is_some()) => break guide,
            _ => assert!(started.elapsed() < Duration::from_secs(300), "the guide"),
        }
        std::thread::sleep(Duration::from_millis(250));
    };
    println!("{guide:#?}");
    let blue = &guide.hunts[0];
    assert_eq!((blue.name.as_str(), blue.count), ("Blue Mushroom", 30));
    assert_eq!(blue.spots.as_ref().unwrap()[0].name, "The Blue Mushroom Forest");
    let cap = &guide.items[0];
    assert_eq!(cap.name, "Blue Mushroom Cap");
    let _ = std::fs::remove_dir_all(dir);
}
