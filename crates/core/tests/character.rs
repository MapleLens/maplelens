//! The character helper end to end on hand-written inputs (there are no captures of these windows yet): Stat
//! window lines into stats, advice from game data and prices, and the panel drawn.

mod common;

use maplelens_core::character::advice::{GameData, advise};
use maplelens_core::character::gear::{ItemInfo, ItemStats, Slot, Worn, parse_tooltip};
use maplelens_core::character::{Branch, Stat, stat_text};
use maplelens_core::render::advice_card::{CARD_WIDTH, lines, render_advice_card};

fn text(lines: &[&str]) -> Vec<String> {
    lines.iter().map(|s| s.to_string()).collect()
}

#[test]
fn a_stat_window_and_a_hovered_piece_become_advice_and_a_panel() {
    let stats = stat_text::parse(&text(&[
        "NAME ShopOwner",
        "JOB Hunter",
        "LEVEL 35",
        "HP 900 / 900",
        "MP 300 / 300",
        "STR 30",
        "DEX 140 (130+10)",
        "INT 4",
        "LUK 4",
        "AP 5",
        "ACCURACY 120",
    ]))
    .expect("a whole window");
    assert_eq!((stats.branch, stats.level, stats.ap_left), (Branch::Bowman, 35, Some(5)));

    // The bow the player rests on: its tooltip read, one slot used.
    let (bow_stats, left) = parse_tooltip(&text(&[
        "Hunter's Bow",
        "REQ DEX : 60",
        "Weapon Attack : +50",
        "Number of upgrades available : 6",
    ]))
    .expect("stat lines");
    let worn =
        [Worn { id: 1452000, name: "Hunter's Bow".into(), stats: Some(bow_stats), slots_left: left, enhanced: None }];

    let mut data = GameData::default();
    let bow = ItemInfo {
        id: 1452000,
        name: "Hunter's Bow".into(),
        req_level: 30,
        req: [30, 60, 0, 0],
        slots: 7,
        stats: ItemStats { attack: 50, ..ItemStats::default() },
        ..ItemInfo::default()
    };
    data.add(bow, Some(200_000.0));
    let mut cap = ItemInfo {
        id: 1002000,
        name: "Bowman Hat".into(),
        req_level: 35,
        req: [35, 0, 0, 0],
        stats: ItemStats { weapon_def: 20, dex: 1, ..ItemStats::default() },
        ..ItemInfo::default()
    };
    cap.req_job = 4;
    data.add(cap, Some(80_000.0));
    data.add(
        ItemInfo {
            id: 2044501,
            name: "Bow Attack Scroll: Intermediate".into(),
            success: Some(60),
            stats: ItemStats { attack: 2, ..ItemStats::default() },
            ..ItemInfo::default()
        },
        Some(150_000.0),
    );

    let advice = advise(&stats, &worn, &data);
    let ap = advice.ap.as_ref().unwrap();
    // The hat asks STR 35 and the player has 30: five points there, before any DEX.
    assert_eq!(ap.spend, vec![(Stat::Str, 5)]);
    let hat = advice.gear.iter().find(|n| n.slot == Slot::Hat).unwrap();
    assert_eq!(hat.better[0].name, "Bowman Hat");
    assert_eq!(advice.scrolls[0].scroll, "Bow Attack Scroll: Intermediate");

    let sections = lines(&stats, &advice);
    assert!(sections.iter().any(|(h, rows)| *h == "SCROLLS" && rows[0] == "Hunter's Bow (6 slots)"));
    let card = render_advice_card(common::fonts(), &stats, &advice, 1.0);
    assert_eq!(card.width, CARD_WIDTH as usize);
    assert!(card.height > 150);
    let doubled = render_advice_card(common::fonts(), &stats, &advice, 2.0);
    assert_eq!(doubled.width, 2 * CARD_WIDTH as usize);
}
