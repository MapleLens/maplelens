use super::*;
use crate::mapinfo::{MapInfo, Npc, Portal};

fn portal(to: u32, x: i32, visible: bool) -> Portal {
    Portal { to, x, y: 0, visible }
}

fn map(id: u32, name: &str, portals: Vec<Portal>) -> MapInfo {
    MapInfo {
        id,
        name: name.into(),
        street: "Victoria Road".into(),
        portals,
        span: Some((-1000, 1000)),
        ..MapInfo::default()
    }
}

fn town(id: u32, name: &str, npc: &str, portals: Vec<Portal>) -> MapInfo {
    let npcs = vec![Npc { id: id + 1, name: npc.into(), role: String::new() }];
    MapInfo { is_town: true, npcs, ..map(id, name, portals) }
}

/// Henesys - HHG I - HHG II in a row; a second copy of HHG I (another data set) leads on to a hidden map.
fn world() -> Vec<MapInfo> {
    vec![
        town(1, "Henesys", "Regular Cab", vec![portal(2, 900, true)]),
        map(2, "Henesys Hunting Ground I", vec![portal(1, -900, true), portal(3, 950, true)]),
        map(3, "Henesys Hunting Ground II", vec![portal(2, -950, true)]),
        map(2_000_000_002, "Henesys Hunting Ground I", vec![portal(2_000_000_004, 0, false)]),
        map(2_000_000_004, "Secret Garden", vec![]),
        town(5, "Perion", "Regular Cab", vec![]),
        town(6, "Southperry", "Shanks", vec![]),
        town(7, "Lith Harbor", "", vec![portal(1, 0, true)]),
    ]
}

fn place(graph: &Graph, name: &str) -> usize {
    graph.find(&Location::new("Victoria Road", name)).unwrap()
}

#[test]
fn a_route_is_the_portals_in_a_row() {
    let graph = Graph::new(&world());
    let route = to(&graph, &Location::new("Victoria Road", "Henesys"), &Location::new("", "Henesys Hunting Ground II"));
    let steps: Vec<String> = route.unwrap().steps.iter().map(|s| step_text(&graph, s)).collect();
    assert_eq!(
        steps,
        ["Right portal \u{2192} Henesys Hunting Ground I", "Right portal \u{2192} Henesys Hunting Ground II"]
    );
}

#[test]
fn maps_sharing_a_name_are_one_place_and_every_copy_is_tried() {
    let graph = Graph::new(&world());
    let hhg = place(&graph, "Henesys Hunting Ground I");
    assert_eq!(graph.places[hhg].ids, [2, 2_000_000_002]);
    let route = between(&graph, place(&graph, "Henesys"), place(&graph, "Secret Garden")).unwrap();
    assert_eq!(route.steps.len(), 2);
    assert_eq!(how_text(route.steps[1].how), "Hidden portal, middle");
}

#[test]
fn rides_join_the_stands_the_data_shows() {
    let graph = Graph::new(&world());
    let route = between(&graph, place(&graph, "Henesys"), place(&graph, "Perion")).unwrap();
    assert_eq!(route.steps.len(), 1);
    assert_eq!(how_text(route.steps[0].how), "Regular Cab");
    // Shanks sails one way only.
    let boat = between(&graph, place(&graph, "Southperry"), place(&graph, "Henesys")).unwrap();
    let walk = graph.exit(place(&graph, "Lith Harbor"), place(&graph, "Henesys")).unwrap();
    assert_eq!(boat.steps.iter().map(|s| s.how).collect::<Vec<_>>(), [How::Boat, walk]);
    assert!(between(&graph, place(&graph, "Lith Harbor"), place(&graph, "Southperry")).is_none());
}

#[test]
fn walking_beats_a_ride_over_a_short_way() {
    let mut maps = world();
    // A cab stand on HHG II: one portal from Henesys's neighbour, still walked.
    maps[2].npcs.push(Npc { id: 99, name: "Regular Cab".into(), role: String::new() });
    let graph = Graph::new(&maps);
    let route = between(&graph, place(&graph, "Henesys"), place(&graph, "Henesys Hunting Ground II")).unwrap();
    assert!(route.steps.iter().all(|s| matches!(s.how, How::Portal { .. })), "{route:?}");
}

#[test]
fn a_portal_is_told_by_its_third_of_the_map() {
    let p = |x| portal(0, x, true);
    assert_eq!(graph::side(&p(-900), Some((-1000, 1000))), Side::Left);
    assert_eq!(graph::side(&p(100), Some((-1000, 1000))), Side::Middle);
    assert_eq!(graph::side(&p(900), Some((-1000, 1000))), Side::Right);
    assert_eq!(graph::side(&p(900), None), Side::Unknown);
    assert_eq!(how_text(How::Portal { side: Side::Unknown, visible: true }), "Portal");
}

#[test]
fn a_misread_map_name_still_finds_its_place() {
    let graph = Graph::new(&world());
    let read = Location::new("Victoria Road", "Henesys Hunting Ground ll");
    assert_eq!(graph.find(&read), Some(place(&graph, "Henesys Hunting Ground II")));
    assert_eq!(graph.find(&Location::new("", "Nowhere At All Whatsoever")), None);
}

#[test]
fn a_journey_follows_the_player_and_says_when_they_arrive() {
    let graph = Graph::new(&world());
    let mut journey = Journey::new(Location::new("Victoria Road", "Henesys Hunting Ground II"));
    let at = |name: &str| Location::new("Victoria Road", name);
    let (guidance, _) = journey.update(&graph, Some(&at("Henesys")), 0.0);
    let Guidance::Next { step, left } = guidance else { panic!("{guidance:?}") };
    assert_eq!((step.to, left), (place(&graph, "Henesys Hunting Ground I"), 2));
    assert_eq!(journey.update(&graph, None, 1.0).0, Guidance::Unknown, "the minimap not read");
    let (guidance, _) = journey.update(&graph, Some(&at("Henesys Hunting Ground I")), 2.0);
    assert!(matches!(guidance, Guidance::Next { left: 1, .. }));
    assert_eq!(journey.update(&graph, Some(&at("Henesys Hunting Ground II")), 3.0), (Guidance::Arrived, false));
    assert_eq!(journey.update(&graph, Some(&at("Henesys Hunting Ground II")), 13.0), (Guidance::Arrived, true));
    // A wrong portal: worked out again from there.
    let mut back = Journey::new(at("Henesys Hunting Ground II"));
    back.update(&graph, Some(&at("Henesys Hunting Ground I")), 0.0);
    let (guidance, _) = back.update(&graph, Some(&at("Henesys")), 1.0);
    assert!(matches!(guidance, Guidance::Next { left: 2, .. }));
    let mut nowhere = Journey::new(at("Perion"));
    assert_eq!(nowhere.update(&graph, Some(&at("Secret Garden")), 0.0).0, Guidance::NoWay);
}

#[test]
fn the_nearest_place_with_a_monster_is_found() {
    let mut maps = world();
    maps[2].mobs.push(crate::mapinfo::Mob { name: "Orange Mushroom".into(), count: 12, ..Default::default() });
    let graph = Graph::new(&maps);
    let wanted = |at: usize| graph.places[at].mobs.iter().any(|(n, _)| n == "Orange Mushroom");
    let route = nearest(&graph, place(&graph, "Henesys"), wanted).unwrap();
    assert_eq!(route.steps.last().unwrap().to, place(&graph, "Henesys Hunting Ground II"));
}
