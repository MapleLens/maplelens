//! The portal graph: a place per map name (maps sharing a street and name are one place, whichever data set or copy
//! they come from, so every one of them is tried), an exit per portal that leads to a known map, and the rides the
//! data shows the stands of.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};

use crate::mapinfo::resolve::{Candidate, key, pick};
use crate::mapinfo::{Location, MapInfo, Portal};

/// How an exit is taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum How {
    Portal {
        side: Side,
        visible: bool,
    },
    /// A Regular Cab between the towns that have one.
    Cab,
    /// Shanks's boat off Maple Island.
    Boat,
}

/// Where on the map a portal stands, in thirds of its width.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Side {
    Left,
    Middle,
    Right,
    /// The map's width is not in the data.
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Exit {
    pub to: usize,
    pub how: How,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub name: String,
    pub street: String,
    /// Our ids of every map with this street and name.
    pub ids: Vec<u32>,
    pub exits: Vec<Exit>,
    pub is_town: bool,
    /// The monsters living here (name, spawn points), most first.
    pub mobs: Vec<(String, u32)>,
}

impl Place {
    pub fn location(&self) -> Location {
        Location::new(&self.street, &self.name)
    }
}

/// The NPCs whose stands make rides (MapleStory Classic World's data has a Regular Cab in Henesys, Ellinia, Kerning
/// City, Perion and Sleepywood, and Shanks in Southperry). Where they go is the game's, written here: a Regular Cab
/// goes to the other towns with one; Shanks sails one way, to Lith Harbor.
const CAB: &str = "Regular Cab";
const BOAT: &str = "Shanks";
const BOAT_TO: &str = "Lith Harbor";

/// What a step costs the search: walking a portal is cheapest; a ride costs mesos and a talk, so it wins only over a
/// few maps of walking.
const PORTAL_COST: u32 = 1;
const RIDE_COST: u32 = 4;

#[derive(Clone, Debug, Default)]
pub struct Graph {
    pub places: Vec<Place>,
    by_id: HashMap<u32, usize>,
    by_key: HashMap<String, usize>,
}

/// A portal's third of the map, from its x within the map's span.
pub fn side(portal: &Portal, span: Option<(i32, i32)>) -> Side {
    let Some((left, right)) = span.filter(|(l, r)| r > l) else { return Side::Unknown };
    let at = f64::from(portal.x - left) / f64::from(right - left);
    if at < 1.0 / 3.0 {
        Side::Left
    } else if at > 2.0 / 3.0 {
        Side::Right
    } else {
        Side::Middle
    }
}

impl Graph {
    pub fn new(maps: &[MapInfo]) -> Self {
        let mut graph = Graph::default();
        for map in maps {
            let k = key(&Location::new(&map.street, &map.name));
            let at = match graph.by_key.get(&k) {
                Some(&at) => at,
                None => {
                    graph.places.push(Place {
                        name: map.name.clone(),
                        street: map.street.clone(),
                        ids: Vec::new(),
                        exits: Vec::new(),
                        is_town: map.is_town,
                        mobs: Vec::new(),
                    });
                    graph.by_key.insert(k, graph.places.len() - 1);
                    graph.places.len() - 1
                }
            };
            let place = &mut graph.places[at];
            place.ids.push(map.id);
            place.is_town |= map.is_town;
            for mob in &map.mobs {
                match place.mobs.iter_mut().find(|(name, _)| *name == mob.name) {
                    Some((_, count)) => *count = (*count).max(mob.count),
                    None => place.mobs.push((mob.name.clone(), mob.count)),
                }
            }
            place.mobs.sort_by_key(|(_, count)| Reverse(*count));
            graph.by_id.insert(map.id, at);
        }
        for map in maps {
            let from = graph.by_id[&map.id];
            for portal in &map.portals {
                let Some(&to) = graph.by_id.get(&portal.to) else { continue };
                let how = How::Portal { side: side(portal, map.span), visible: portal.visible };
                graph.add(from, to, how);
            }
        }
        graph.add_rides(maps);
        graph
    }

    fn add(&mut self, from: usize, to: usize, how: How) {
        let exits = &mut self.places[from].exits;
        // One exit per place it leads to: the visible portal over a hidden one.
        match exits.iter_mut().find(|e| e.to == to) {
            Some(exit) if cost(exit.how) > cost(how) || (!visible(exit.how) && visible(how)) => exit.how = how,
            Some(_) => {}
            None if from != to => exits.push(Exit { to, how }),
            None => {}
        }
    }

    fn add_rides(&mut self, maps: &[MapInfo]) {
        let by_id = self.by_id.clone();
        let with = |npc: &str| -> Vec<usize> {
            let mut at: Vec<usize> =
                maps.iter().filter(|m| m.npcs.iter().any(|n| n.name == npc)).map(|m| by_id[&m.id]).collect();
            at.sort_unstable();
            at.dedup();
            at
        };
        let cabs = with(CAB);
        for &from in &cabs {
            for &to in &cabs {
                self.add(from, to, How::Cab);
            }
        }
        let harbour = self.places.iter().position(|p| p.name == BOAT_TO && p.is_town);
        if let Some(to) = harbour {
            for from in with(BOAT) {
                self.add(from, to, How::Boat);
            }
        }
    }

    /// The place a reading names: its own name, else the closest (`resolve::pick`, a tie names none).
    pub fn find(&self, location: &Location) -> Option<usize> {
        if let Some(&at) = self.by_key.get(&key(location)) {
            return Some(at);
        }
        let candidates: Vec<Candidate> = self
            .places
            .iter()
            .enumerate()
            .map(|(i, p)| Candidate { id: i as u32, name: p.name.clone(), street: p.street.clone() })
            .collect();
        pick(location, &candidates).map(|i| i as usize)
    }

    pub fn of_id(&self, id: u32) -> Option<usize> {
        self.by_id.get(&id).copied()
    }

    /// The cheapest way from `from` to the first place `goal` accepts: the places passed, `from` first.
    pub fn search(&self, from: usize, goal: impl Fn(usize) -> bool) -> Option<Vec<usize>> {
        let mut best = vec![u32::MAX; self.places.len()];
        let mut back = vec![usize::MAX; self.places.len()];
        let mut queue = BinaryHeap::new();
        *best.get_mut(from)? = 0;
        queue.push(Reverse((0, from)));
        while let Some(Reverse((spent, at))) = queue.pop() {
            if spent > best[at] {
                continue;
            }
            if goal(at) {
                let mut path = vec![at];
                while let Some(&previous) = back.get(*path.last()?).filter(|&&p| p != usize::MAX) {
                    path.push(previous);
                }
                path.reverse();
                return Some(path);
            }
            for exit in &self.places[at].exits {
                let next = spent + cost(exit.how);
                if next < best[exit.to] {
                    best[exit.to] = next;
                    back[exit.to] = at;
                    queue.push(Reverse((next, exit.to)));
                }
            }
        }
        None
    }

    /// What reaching each place from `from` costs (None: out of reach).
    pub fn costs(&self, from: usize) -> Vec<Option<u32>> {
        let mut best = vec![u32::MAX; self.places.len()];
        let mut queue = BinaryHeap::new();
        if let Some(start) = best.get_mut(from) {
            *start = 0;
            queue.push(Reverse((0, from)));
        }
        while let Some(Reverse((spent, at))) = queue.pop() {
            if spent > best[at] {
                continue;
            }
            for exit in &self.places[at].exits {
                let next = spent + cost(exit.how);
                if next < best[exit.to] {
                    best[exit.to] = next;
                    queue.push(Reverse((next, exit.to)));
                }
            }
        }
        best.into_iter().map(|c| (c != u32::MAX).then_some(c)).collect()
    }

    /// Which places can be reached from `from`.
    pub fn reachable(&self, from: usize) -> Vec<bool> {
        let mut seen = vec![false; self.places.len()];
        let mut stack = vec![from];
        while let Some(at) = stack.pop() {
            if at < seen.len() && !std::mem::replace(&mut seen[at], true) {
                stack.extend(self.places[at].exits.iter().map(|e| e.to));
            }
        }
        seen
    }

    /// How `from` leads to `to` (an exit of `from`).
    pub fn exit(&self, from: usize, to: usize) -> Option<How> {
        self.places.get(from)?.exits.iter().find(|e| e.to == to).map(|e| e.how)
    }
}

fn cost(how: How) -> u32 {
    match how {
        How::Portal { .. } => PORTAL_COST,
        How::Cab | How::Boat => RIDE_COST,
    }
}

fn visible(how: How) -> bool {
    matches!(how, How::Portal { visible: true, .. })
}
