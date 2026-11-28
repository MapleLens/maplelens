//! The way to a map, portal by portal, from the map being played (read off the minimap), and following the player
//! along it as the maps change. The graph is the map data's portals (`mapinfo::Portal`) and the rides whose stands
//! the data shows (`graph`). Other cards choose a destination through `to` (a `Location`, as the map helper and the
//! drops panel name maps); the platform keeps the `Journey`.

pub mod graph;

pub use graph::{Graph, How, Side};

use crate::mapinfo::Location;

/// One map to the next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    pub from: usize,
    pub to: usize,
    pub how: How,
}

/// The way from one place to another (no steps: already there).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Route {
    pub steps: Vec<Step>,
}

/// The way from `from` to `to` in `graph`, both as the minimap or a card names them; None when either is unknown or
/// no way is in the data.
pub fn to(graph: &Graph, from: &Location, to: &Location) -> Option<Route> {
    let (from, to) = (graph.find(from)?, graph.find(to)?);
    between(graph, from, to)
}

/// The way between two places of `graph`.
pub fn between(graph: &Graph, from: usize, to: usize) -> Option<Route> {
    route_of(graph, &graph.search(from, |at| at == to)?)
}

/// The way to the nearest place `goal` accepts.
pub fn nearest(graph: &Graph, from: usize, goal: impl Fn(usize) -> bool) -> Option<Route> {
    route_of(graph, &graph.search(from, goal)?)
}

fn route_of(graph: &Graph, path: &[usize]) -> Option<Route> {
    let steps = path
        .windows(2)
        .map(|pair| Some(Step { from: pair[0], to: pair[1], how: graph.exit(pair[0], pair[1])? }))
        .collect::<Option<Vec<_>>>()?;
    Some(Route { steps })
}

/// "Right portal", "Hidden portal, left", "Regular Cab".
pub fn how_text(how: How) -> String {
    match how {
        How::Portal { side, visible } => {
            let place = match side {
                Side::Left => "left",
                Side::Middle => "middle",
                Side::Right => "right",
                Side::Unknown => "",
            };
            match (visible, place.is_empty()) {
                (true, true) => "Portal".into(),
                (true, false) => format!("{}{} portal", place[..1].to_uppercase(), &place[1..]),
                (false, true) => "Hidden portal".into(),
                (false, false) => format!("Hidden portal, {place}"),
            }
        }
        How::Cab => "Regular Cab".into(),
        How::Boat => "Shanks's boat".into(),
    }
}

/// "Right portal → Henesys Hunting Ground II".
pub fn step_text(graph: &Graph, step: &Step) -> String {
    let to = graph.places.get(step.to).map_or("", |p| p.name.as_str());
    format!("{} \u{2192} {to}", how_text(step.how))
}

/// The arrival stays on the card this long, then the journey is over.
pub const ARRIVED_SHOW_S: f64 = 10.0;

/// What the card says about the journey now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Guidance {
    /// The next step from where the player is, and how many are left with it.
    Next {
        step: Step,
        left: usize,
    },
    Arrived,
    /// The map being played is not in the graph (not read yet, or not in the data).
    Unknown,
    /// No way from here in the data.
    NoWay,
}

/// A destination being followed: the route is worked out again from each map the player reaches (a wrong portal
/// taken, a map skipped), so it never goes stale.
#[derive(Clone, Debug, PartialEq)]
pub struct Journey {
    pub to: Location,
    target: Option<usize>,
    from: Option<usize>,
    route: Option<Route>,
    arrived: Option<f64>,
}

impl Journey {
    pub fn new(to: Location) -> Self {
        Self { to, target: None, from: None, route: None, arrived: None }
    }

    /// Where the player is now (`at`, as the minimap names it) and what to do; `now` in seconds. `over` is true once
    /// the arrival has been shown long enough.
    pub fn update(&mut self, graph: &Graph, at: Option<&Location>, now: f64) -> (Guidance, bool) {
        let target = self.target.or_else(|| graph.find(&self.to));
        self.target = target;
        let Some(target) = target else { return (Guidance::NoWay, false) };
        let Some(here) = at.and_then(|at| graph.find(at)) else { return (Guidance::Unknown, false) };
        if here == target {
            let since = *self.arrived.get_or_insert(now);
            return (Guidance::Arrived, now - since >= ARRIVED_SHOW_S);
        }
        self.arrived = None;
        if self.from != Some(here) {
            self.from = Some(here);
            self.route = between(graph, here, target);
        }
        match self.route.as_ref().and_then(|r| r.steps.first().cloned().map(|s| (s, r.steps.len()))) {
            Some((step, left)) => (Guidance::Next { step, left }, false),
            None => (Guidance::NoWay, false),
        }
    }

    /// The graph changed (more maps downloaded): the route is worked out again.
    pub fn forget(&mut self) {
        self.target = None;
        self.from = None;
        self.route = None;
    }
}

#[cfg(test)]
mod tests;
