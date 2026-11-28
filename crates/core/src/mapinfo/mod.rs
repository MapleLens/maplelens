//! The map helper's data: what a world-map tooltip names, and the monsters and NPCs of that map (maplestory.io,
//! classic-era data). Network and disk live in the platform crates; parsing, matching and voting are here.

pub mod data;
pub mod resolve;
pub mod vote;

/// MapleStory Classic World's own data (maplestory.io region MCW) has the maps the classic-era data lacks ("The Murky
/// Swamp I"), but numbers maps, monsters and NPCs its own way over the same range (its largest map id is 900,000,003).
/// Its ids are kept this far up, so both share the disk caches and sprite folders.
pub const CLASSIC_ID_BASE: u32 = 2_000_000_000;

/// Our id for MCW's `id`.
pub fn classic_id(id: u32) -> u32 {
    CLASSIC_ID_BASE + id
}

/// MCW's own id when `id` is one of its (`classic_id`), else None (the classic-era data's).
pub fn mcw_id(id: u32) -> Option<u32> {
    id.checked_sub(CLASSIC_ID_BASE)
}

/// A world-map tooltip title, "Victoria Road : Henesys" (street "" when OCR lost the colon).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Location {
    pub street: String,
    pub name: String,
}

impl Location {
    pub fn new(street: &str, name: &str) -> Self {
        Self { street: street.into(), name: name.into() }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Mob {
    pub id: u32,
    pub name: String,
    pub level: u32,
    pub exp: u64,
    pub hp: u64,
    /// Spawn points of this monster on the map.
    pub count: u32,
    /// Avoidability, weapon and magic defence: what the guide's hit chance and damage need (0 where unknown).
    pub avoid: u32,
    pub defence: u32,
    pub magic_defence: u32,
    /// The data marks it a boss (MapleStory Classic World's list does).
    pub boss: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Npc {
    pub id: u32,
    pub name: String,
    /// "Bowman Instructor", "" when it only talks.
    pub role: String,
}

/// A portal out of a map: where it leads and where it stands (map coordinates, x growing to the right).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Portal {
    /// Our id of the map it leads to (`classic_id` for MapleStory Classic World's).
    pub to: u32,
    pub x: i32,
    pub y: i32,
    /// Drawn on the map (the data's type 2); else hidden, scripted or touched on the way.
    pub visible: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MapInfo {
    pub id: u32,
    pub name: String,
    pub street: String,
    pub is_town: bool,
    /// Most spawns first.
    pub mobs: Vec<Mob>,
    pub npcs: Vec<Npc>,
    /// The ways out (the route's graph), each target once per spot.
    pub portals: Vec<Portal>,
    /// The map's left and right edges, in the portals' coordinates: where a portal is "left" or "right".
    pub span: Option<(i32, i32)>,
}

impl MapInfo {
    pub fn spawns(&self) -> u32 {
        self.mobs.iter().map(|m| m.count).sum()
    }

    pub fn levels(&self) -> Option<(u32, u32)> {
        let low = self.mobs.iter().map(|m| m.level).min()?;
        Some((low, self.mobs.iter().map(|m| m.level).max()?))
    }
}
