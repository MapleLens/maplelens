//! maplestory.io responses and the on-disk map cache, as plain data. The cache files keep the 0.1.x layout, so
//! maps the Python version already looked up are reused.

use std::collections::HashMap;

use serde_json::{Value, json};

use super::resolve::Candidate;
use super::{MapInfo, Mob, Npc, Portal};

/// Bump when MapInfo changes shape: older files are then fetched again (`is_current`).
/// 3: portals, the map's span (the route's graph) and the monsters' avoid, defences and boss flag (the guide).
const STORE_VERSION: u64 = 3;
/// Files of version 2 (the Python version's too) still answer a hover, without what 3 added; the prefetch
/// downloads them again.
const OLDEST_READ: u64 = 2;
/// What the data puts in a portal's `toMap` when it leads nowhere (spawn points, scripted exits).
const NOWHERE: u64 = 999_999_999;
/// The data's portal type drawn on the map; the others are hidden, scripted or touched.
const VISIBLE_PORTAL: u64 = 2;
/// The data set carries old seasonal events; their NPCs go last.
const SEASONAL: [&str; 9] =
    ["event", "thanksgiving", "easter", "christmas", "halloween", "valentine", "holiday", "santa", "pie advocate"];

fn parse(bytes: &[u8]) -> Result<Value, String> {
    serde_json::from_slice(bytes).map_err(|e| format!("bad JSON: {e}"))
}

fn text(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(Value::as_str).map(|s| s.trim().to_string())
}

fn number(value: &Value, key: &str) -> Option<u64> {
    value.get(key).and_then(Value::as_u64)
}

/// `map?searchFor=...` results.
pub fn parse_search(bytes: &[u8]) -> Result<Vec<Candidate>, String> {
    let raw = parse(bytes)?;
    let list = raw.as_array().ok_or("search result is not a list")?;
    Ok(list
        .iter()
        .filter_map(|c| {
            Some(Candidate {
                id: number(c, "id")? as u32,
                name: text(c, "name")?,
                street: text(c, "streetName").unwrap_or_default(),
            })
        })
        .collect())
}

/// `map/{id}` before its monsters and NPCs are looked up one by one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MapOutline {
    pub name: String,
    pub street: String,
    pub is_town: bool,
    /// (monster id, spawn points), most spawns first (ties in map order).
    pub mobs: Vec<(u32, u32)>,
    /// NPC ids in map order, each once.
    pub npcs: Vec<u32>,
    /// Ways out, in the data's ids (each target once per spot).
    pub portals: Vec<Portal>,
    pub span: Option<(i32, i32)>,
}

fn int(value: &Value, key: &str) -> Option<i64> {
    value.get(key).and_then(Value::as_i64)
}

/// The portals that lead somewhere; the same target from the same spot (the data lists some twice) once.
fn portals(raw: &Value) -> Vec<Portal> {
    let mut out: Vec<Portal> = Vec::new();
    let list = raw.get("portals").and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
    for p in list.iter().filter(|p| p.is_object()) {
        let Some(to) = number(p, "toMap").filter(|&t| t != NOWHERE && t <= u64::from(u32::MAX)) else { continue };
        let portal = Portal {
            to: to as u32,
            x: int(p, "x").unwrap_or(0) as i32,
            y: int(p, "y").unwrap_or(0) as i32,
            visible: number(p, "type") == Some(VISIBLE_PORTAL),
        };
        if !out.iter().any(|o| o.to == portal.to && (o.x - portal.x).abs() < 50) {
            out.push(portal);
        }
    }
    out
}

/// Left and right edges: the view bounds when the data has them, else the minimap's (centred on `centerX`).
fn span(raw: &Value) -> Option<(i32, i32)> {
    let bounds = raw.get("vrBounds").filter(|b| b.get("isEmpty").and_then(Value::as_bool) == Some(false));
    if let Some(b) = bounds
        && let (Some(left), Some(right)) = (int(b, "left"), int(b, "right"))
        && right > left
    {
        return Some((left as i32, right as i32));
    }
    let mini = raw.get("miniMap").filter(|m| m.is_object())?;
    let (centre, width) = (int(mini, "centerX")?, int(mini, "width")?);
    (width > 0).then(|| (-centre as i32, (width - centre) as i32))
}

pub fn parse_map(bytes: &[u8]) -> Result<MapOutline, String> {
    let raw = parse(bytes)?;
    // MapleStory Classic World's maps list some entries (and some whole lists) as null: they are skipped.
    let ids = |key: &str| -> Result<Vec<u32>, String> {
        let list = raw.get(key).ok_or(format!("map without {key}"))?.as_array().map_or(&[][..], Vec::as_slice);
        Ok(list.iter().filter(|e| e.is_object()).filter_map(|e| number(e, "id").map(|id| id as u32)).collect())
    };
    let mut mobs: Vec<(u32, u32)> = Vec::new();
    for id in ids("mobs")? {
        match mobs.iter_mut().find(|(m, _)| *m == id) {
            Some((_, count)) => *count += 1,
            None => mobs.push((id, 1)),
        }
    }
    mobs.sort_by_key(|&(_, count)| std::cmp::Reverse(count)); // stable: ties keep map order
    let mut npcs: Vec<u32> = Vec::new();
    for id in ids("npcs")? {
        if !npcs.contains(&id) {
            npcs.push(id);
        }
    }
    Ok(MapOutline {
        name: text(&raw, "name").ok_or("map without name")?,
        street: text(&raw, "streetName").unwrap_or_default(),
        is_town: raw.get("isTown").and_then(Value::as_bool).unwrap_or(false),
        mobs,
        npcs,
        portals: portals(&raw),
        span: span(&raw),
    })
}

/// `mob/{id}`; None for entries without stats (event-only ids exist in some data sets).
pub fn parse_mob(bytes: &[u8], id: u32, count: u32) -> Option<Mob> {
    let raw = parse(bytes).ok()?;
    let meta = raw.get("meta")?;
    Some(Mob {
        id,
        name: text(&raw, "name")?,
        level: number(meta, "level")? as u32,
        exp: number(meta, "exp")?,
        hp: number(meta, "maxHP")?,
        count,
        avoid: number(meta, "evasion").unwrap_or(0) as u32,
        defence: number(meta, "physicalDefense").unwrap_or(0) as u32,
        magic_defence: number(meta, "magicDefense").unwrap_or(0) as u32,
        boss: meta.get("isBoss").and_then(Value::as_bool).unwrap_or(false),
    })
}

/// `npc/{id}`; None for nameless ones.
pub fn parse_npc(bytes: &[u8], id: u32) -> Option<Npc> {
    let raw = parse(bytes).ok()?;
    let name = text(&raw, "name").filter(|n| !n.is_empty())?;
    Some(Npc { id, name, role: text(&raw, "function").unwrap_or_default() })
}

/// Useful NPCs first: ones with a role, seasonal-event ones last.
fn npc_rank(npc: &Npc) -> (bool, bool) {
    let role = npc.role.to_lowercase();
    (SEASONAL.iter().any(|w| role.contains(w)), npc.role.is_empty())
}

/// Monster IDs the game keeps for event-only monsters. The classic-era data still places some on ordinary maps (a
/// level 20 "King Slime", 9500168, on Henesys Hunting Ground I) where they do not spawn: the map helper's card listed
/// it, and the drops panel, matching by name, showed the real King Slime's drops for it.
const EVENT_MOBS: std::ops::RangeInclusive<u32> = 9_500_000..=9_599_999;

pub fn is_event_mob(id: u32) -> bool {
    EVENT_MOBS.contains(&id)
}

pub fn assemble(id: u32, outline: MapOutline, mut mobs: Vec<Mob>, mut npcs: Vec<Npc>) -> MapInfo {
    mobs.retain(|m| !is_event_mob(m.id));
    npcs.sort_by_key(npc_rank);
    MapInfo {
        id,
        name: outline.name,
        street: outline.street,
        is_town: outline.is_town,
        mobs,
        npcs,
        portals: outline.portals,
        span: outline.span,
    }
}

pub fn map_to_json(info: &MapInfo) -> String {
    let mobs: Vec<Value> = info
        .mobs
        .iter()
        .map(|m| {
            json!({"id": m.id, "name": m.name, "level": m.level, "exp": m.exp, "hp": m.hp, "count": m.count,
                   "avoid": m.avoid, "defence": m.defence, "magic_defence": m.magic_defence, "boss": m.boss})
        })
        .collect();
    let npcs: Vec<Value> = info.npcs.iter().map(|n| json!({"id": n.id, "name": n.name, "role": n.role})).collect();
    let portals: Vec<Value> =
        info.portals.iter().map(|p| json!({"to": p.to, "x": p.x, "y": p.y, "visible": p.visible})).collect();
    json!({"version": STORE_VERSION, "id": info.id, "name": info.name, "street": info.street,
           "is_town": info.is_town, "mobs": mobs, "npcs": npcs, "portals": portals, "span": info.span})
    .to_string()
}

/// A cached map; None for another version or a damaged file (it is then fetched again).
pub fn map_from_json(file: &str) -> Option<MapInfo> {
    let raw: Value = serde_json::from_str(file).ok()?;
    if !(OLDEST_READ..=STORE_VERSION).contains(&number(&raw, "version")?) {
        return None;
    }
    let mobs = raw.get("mobs")?.as_array()?.iter().map(|m| {
        Some(Mob {
            id: number(m, "id")? as u32,
            name: text(m, "name")?,
            level: number(m, "level")? as u32,
            exp: number(m, "exp")?,
            hp: number(m, "hp")?,
            count: number(m, "count")? as u32,
            avoid: number(m, "avoid").unwrap_or(0) as u32,
            defence: number(m, "defence").unwrap_or(0) as u32,
            magic_defence: number(m, "magic_defence").unwrap_or(0) as u32,
            boss: m.get("boss").and_then(Value::as_bool).unwrap_or(false),
        })
    });
    let npcs = raw
        .get("npcs")?
        .as_array()?
        .iter()
        .map(|n| Some(Npc { id: number(n, "id")? as u32, name: text(n, "name")?, role: text(n, "role")? }));
    let none = Vec::new();
    let portals = raw.get("portals").and_then(Value::as_array).unwrap_or(&none).iter().map(|p| {
        Some(Portal {
            to: number(p, "to")? as u32,
            x: int(p, "x")? as i32,
            y: int(p, "y")? as i32,
            visible: p.get("visible")?.as_bool()?,
        })
    });
    let span = raw
        .get("span")
        .and_then(Value::as_array)
        .and_then(|s| Some((s.first()?.as_i64()? as i32, s.get(1)?.as_i64()? as i32)));
    Some(MapInfo {
        id: number(&raw, "id")? as u32,
        name: text(&raw, "name")?,
        street: text(&raw, "street")?,
        is_town: raw.get("is_town")?.as_bool()?,
        // Maps cached before event monsters were left out lose them here.
        mobs: mobs.collect::<Option<Vec<Mob>>>()?.into_iter().filter(|m| !is_event_mob(m.id)).collect(),
        npcs: npcs.collect::<Option<_>>()?,
        portals: portals.collect::<Option<_>>()?,
        span,
    })
}

/// Whether a cached map file has everything this version keeps (else the prefetch fetches it again).
pub fn is_current(file: &str) -> bool {
    serde_json::from_str::<Value>(file).ok().and_then(|raw| number(&raw, "version")) == Some(STORE_VERSION)
}

/// `index.json`: title reading key -> map id.
pub fn index_from_json(file: &str) -> HashMap<String, u32> {
    let Ok(Value::Object(raw)) = serde_json::from_str::<Value>(file) else { return HashMap::new() };
    raw.into_iter().filter_map(|(k, v)| Some((k, v.as_u64()? as u32))).collect()
}

pub fn index_to_json(index: &HashMap<String, u32>) -> String {
    serde_json::to_string(index).unwrap_or_default()
}

/// `catalog.json`: every map's id, name and street, as `parse_search` reads them.
pub fn catalog_to_json(catalog: &[Candidate]) -> String {
    let list: Vec<Value> =
        catalog.iter().map(|c| json!({"id": c.id, "name": c.name, "streetName": c.street})).collect();
    Value::Array(list).to_string()
}

pub fn catalog_from_json(file: &str) -> Vec<Candidate> {
    parse_search(file.as_bytes()).unwrap_or_default()
}
