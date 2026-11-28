//! The quest helper's data: what a quest asks for (maplestory.io's MapleStory Classic World data), where its
//! monsters live (every map's spawns, same data), and how to get its items (the price list, meowdb.com's drop
//! tables). Network and disk live in the platform crates; parsing, matching, ranking and the guide are here.

pub mod book;
pub mod data;
pub mod drops;
pub mod guide;
pub mod log;
pub mod sample;
pub mod spawns;
pub mod window;

/// One requirement: a monster to defeat or an item to bring, `count` times.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Need {
    pub id: u32,
    pub count: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Quest {
    /// The game's quest id, which meowdb.com's quest pages use too.
    pub id: u32,
    pub name: String,
    /// Where the game files it ("Lith Harbor").
    pub area: String,
    pub level: Option<u32>,
    /// Who the quest is handed in to.
    pub npc: Option<u32>,
    pub mobs: Vec<Need>,
    pub items: Vec<Need>,
    pub exp: Option<u64>,
    pub mesos: Option<u64>,
}

/// A quest in the list: enough to match a read title.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuestName {
    pub id: u32,
    pub name: String,
    pub level: Option<u32>,
}

/// A monster in the list (the Classic data has about 120).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MobName {
    pub id: u32,
    pub name: String,
    pub level: Option<u32>,
}
