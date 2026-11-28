//! maplestory.io's Classic World responses (`quest`, `quest/{id}`, `mob`, `map/{id}`, `item/{id}/name`) as plain
//! data, and the compact files the spawns and names are kept in on disk.

use std::collections::HashMap;

use serde_json::{Value, json};

use super::spawns::MapSpawns;
use super::{MobName, Need, Quest, QuestName};

/// Bump when the spawns file changes shape: older files are then ignored and fetched again.
const STORE_VERSION: u64 = 1;

fn parse(bytes: &[u8]) -> Result<Value, String> {
    serde_json::from_slice(bytes).map_err(|e| format!("bad JSON: {e}"))
}

fn text(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(Value::as_str).map(|s| s.trim().to_string())
}

fn number(value: &Value, key: &str) -> Option<u64> {
    value.get(key).and_then(Value::as_u64)
}

fn id(value: &Value) -> Option<u32> {
    number(value, "id").and_then(|id| u32::try_from(id).ok())
}

fn list<'a>(value: Option<&'a Value>, key: &str) -> &'a [Value] {
    value.and_then(|v| v.get(key)).and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

/// `quest?count=...`: every quest's id and name.
pub fn parse_quest_list(bytes: &[u8]) -> Result<Vec<QuestName>, String> {
    let raw = parse(bytes)?;
    let entries = raw.as_array().ok_or("quest list is not a list")?;
    Ok(entries
        .iter()
        .filter_map(|q| {
            let level = number(q, "minLevel").map(|l| l as u32);
            Some(QuestName { id: id(q)?, name: text(q, "name").filter(|n| !n.is_empty())?, level })
        })
        .collect())
}

/// `quest/{id}`: what handing it in takes. An item listed without a count is one (Roger's Apple: eat the apple).
pub fn parse_quest(bytes: &[u8]) -> Result<Quest, String> {
    let raw = parse(bytes)?;
    let (start, done, reward) =
        (raw.get("requirementToStart"), raw.get("requirementToComplete"), raw.get("rewardOnComplete"));
    let needs = |key: &str| -> Vec<Need> {
        list(done, key)
            .iter()
            .filter_map(|n| Some(Need { id: id(n)?, count: number(n, "count").unwrap_or(1).max(1) as u32 }))
            .collect()
    };
    let npc = done.or(start).and_then(|r| number(r, "npcId")).map(|n| n as u32);
    Ok(Quest {
        id: id(&raw).ok_or("quest without id")?,
        name: text(&raw, "name").ok_or("quest without name")?,
        area: text(&raw, "areaName").unwrap_or_default(),
        level: start.and_then(|s| number(s, "levelMinimum")).map(|l| l as u32),
        npc,
        mobs: needs("mobs"),
        items: needs("items"),
        exp: reward.and_then(|r| number(r, "exp")),
        mesos: reward.and_then(|r| number(r, "meso")),
    })
}

/// `mob?count=...`: every monster's id, name and level.
pub fn parse_mob_list(bytes: &[u8]) -> Result<Vec<MobName>, String> {
    let raw = parse(bytes)?;
    let entries = raw.as_array().ok_or("monster list is not a list")?;
    Ok(entries
        .iter()
        .filter_map(|m| {
            Some(MobName { id: id(m)?, name: text(m, "name")?, level: number(m, "level").map(|l| l as u32) })
        })
        .collect())
}

/// `map/{id}`: its name and how many spawn points each monster has. Hidden spawns are left out: they appear on a
/// trigger (a quest, a boss), not for hunting.
pub fn parse_spawns(bytes: &[u8]) -> Result<MapSpawns, String> {
    let raw = parse(bytes)?;
    let mut mobs: Vec<(u32, u32)> = Vec::new();
    let shown = list(Some(&raw), "mobs").iter().filter(|m| !m.get("hidden").and_then(Value::as_bool).unwrap_or(false));
    for mob in shown.filter_map(id) {
        match mobs.iter_mut().find(|(m, _)| *m == mob) {
            Some((_, count)) => *count += 1,
            None => mobs.push((mob, 1)),
        }
    }
    Ok(MapSpawns {
        id: id(&raw).ok_or("map without id")?,
        name: text(&raw, "name").ok_or("map without name")?,
        street: text(&raw, "streetName").unwrap_or_default(),
        is_town: raw.get("isTown").and_then(Value::as_bool).unwrap_or(false),
        mobs,
    })
}

/// `item/{id}/name`.
pub fn parse_item_name(bytes: &[u8]) -> Option<String> {
    text(&parse(bytes).ok()?, "name").filter(|n| !n.is_empty())
}

pub fn spawns_to_json(maps: &[MapSpawns]) -> String {
    let maps: Vec<Value> = maps
        .iter()
        .map(|m| json!({"id": m.id, "name": m.name, "street": m.street, "town": m.is_town, "mobs": m.mobs}))
        .collect();
    json!({"version": STORE_VERSION, "maps": maps}).to_string()
}

/// The saved spawns; None for another version or a damaged file (they are then fetched again).
pub fn spawns_from_json(file: &str) -> Option<Vec<MapSpawns>> {
    let raw: Value = serde_json::from_str(file).ok()?;
    if number(&raw, "version")? != STORE_VERSION {
        return None;
    }
    raw.get("maps")?
        .as_array()?
        .iter()
        .map(|m| {
            let mobs = m.get("mobs")?.as_array()?.iter().map(|pair| {
                let pair = pair.as_array()?;
                Some((pair.first()?.as_u64()? as u32, pair.get(1)?.as_u64()? as u32))
            });
            Some(MapSpawns {
                id: id(m)?,
                name: text(m, "name")?,
                street: text(m, "street")?,
                is_town: m.get("town")?.as_bool()?,
                mobs: mobs.collect::<Option<_>>()?,
            })
        })
        .collect()
}

/// Item and NPC names by id, as kept on disk.
pub fn names_to_json(names: &HashMap<u32, String>) -> String {
    serde_json::to_string(names).unwrap_or_default()
}

pub fn names_from_json(file: &str) -> HashMap<u32, String> {
    let Ok(Value::Object(raw)) = serde_json::from_str::<Value>(file) else { return HashMap::new() };
    raw.into_iter().filter_map(|(k, v)| Some((k.parse().ok()?, v.as_str()?.to_string()))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shape of maplestory.io's answer for Jane and the Mushroom (trimmed).
    const JANE: &str = r#"{"id": 10002, "name": "Jane and the Mushroom", "area": 10, "areaName": "Lith Harbor",
        "requirementToStart": {"id": 10002, "levelMinimum": 20, "npcId": 103, "state": 0},
        "requirementToComplete": {"id": 10002, "mobs": [{"count": 30, "id": 16}, {"count": 30, "id": 19}],
            "items": [{"count": 15, "id": 4000016}, {"count": 15, "id": 4000019}], "npcId": 103, "state": 1},
        "rewardOnComplete": {"id": 10002, "exp": 1610, "meso": 658, "items": [{"id": 4000016, "count": -15}]}}"#;

    #[test]
    fn a_quest_reads_its_requirements_and_rewards() {
        let quest = parse_quest(JANE.as_bytes()).unwrap();
        assert_eq!(
            (quest.id, quest.name.as_str(), quest.area.as_str()),
            (10002, "Jane and the Mushroom", "Lith Harbor")
        );
        assert_eq!((quest.level, quest.npc, quest.exp, quest.mesos), (Some(20), Some(103), Some(1610), Some(658)));
        assert_eq!(quest.mobs, [Need { id: 16, count: 30 }, Need { id: 19, count: 30 }]);
        assert_eq!(quest.items, [Need { id: 4_000_016, count: 15 }, Need { id: 4_000_019, count: 15 }]);
    }

    #[test]
    fn an_item_without_a_count_is_one() {
        let quest = parse_quest(
            br#"{"id": 1002, "name": "Roger's Apple", "requirementToComplete": {"items": [{"id": 2010000}], "npcId": 3}}"#,
        )
        .unwrap();
        assert_eq!(quest.items, [Need { id: 2_010_000, count: 1 }]);
        assert_eq!((quest.npc, quest.level, quest.mobs.len()), (Some(3), None, 0));
    }

    #[test]
    fn lists_skip_entries_without_a_name() {
        let quests =
            parse_quest_list(br#"[{"id": 1000, "name": "Borrowing Sera's Mirror", "minLevel": 1}, {"id": 2}]"#);
        assert_eq!(quests.unwrap(), [QuestName { id: 1000, name: "Borrowing Sera's Mirror".into(), level: Some(1) }]);
        let mobs = parse_mob_list(br#"[{"id": 2, "name": "Snail", "level": 1}, {"name": "?"}]"#).unwrap();
        assert_eq!(mobs, [MobName { id: 2, name: "Snail".into(), level: Some(1) }]);
        assert!(parse_quest_list(b"{}").is_err());
    }

    #[test]
    fn a_map_counts_its_shown_spawns() {
        let map = parse_spawns(
            br#"{"id": 10001010, "name": "Henesys Hunting Ground I", "streetName": "Victoria Road", "isTown": false,
                 "mobs": [{"id": 3}, {"id": 5}, {"id": 3}, {"id": 9, "hidden": true}]}"#,
        )
        .unwrap();
        assert_eq!(map.mobs, [(3, 2), (5, 1)]);
        assert_eq!((map.street.as_str(), map.is_town), ("Victoria Road", false));
        let saved = spawns_from_json(&spawns_to_json(std::slice::from_ref(&map))).unwrap();
        assert_eq!(saved, [map]);
        assert!(spawns_from_json(r#"{"version": 0, "maps": []}"#).is_none());
    }

    #[test]
    fn names_survive_the_disk() {
        let names = HashMap::from([(4_000_016, "Blue Mushroom Cap".to_string())]);
        assert_eq!(names_from_json(&names_to_json(&names)), names);
        assert!(names_from_json("not json").is_empty());
        assert_eq!(
            parse_item_name(br#"{"id": 4000016, "name": "Blue Mushroom Cap"}"#).as_deref(),
            Some("Blue Mushroom Cap")
        );
    }
}
