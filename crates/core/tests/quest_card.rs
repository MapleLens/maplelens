//! The quest panel: its size follows its lines and the UI scale.

mod common;

use common::fonts;
use maplelens_core::quest::sample::{sample_guide, sample_loading};
use maplelens_core::render::quest_card::{CARD_WIDTH, render_quest_card};

#[test]
fn the_panel_grows_with_its_lines_and_scales_with_the_ui() {
    let loading = render_quest_card(fonts(), &sample_loading(), 1.0);
    let loaded = render_quest_card(fonts(), &sample_guide(), 1.0);
    assert_eq!(loaded.width, CARD_WIDTH as usize);
    assert!(loaded.height > loading.height, "a second map per monster once the spawns are in");
    let small = render_quest_card(fonts(), &sample_guide(), 0.64);
    assert_eq!(small.width, (CARD_WIDTH * 0.64).round() as usize);
    let mut empty = sample_guide();
    (empty.hunts, empty.items) = (Vec::new(), Vec::new());
    assert!(render_quest_card(fonts(), &empty, 1.0).height < loading.height);
}

#[test]
fn the_panel_is_opaque_like_the_game_window_beside_it() {
    let card = render_quest_card(fonts(), &sample_guide(), 1.0);
    let (w, h) = (card.width, card.height);
    for (x, y) in [(w / 2, h / 2), (10, h / 3), (w - 10, 2 * h / 3)] {
        assert_eq!(card.pixel(x, y)[3], 255, "({x}, {y})");
    }
}
