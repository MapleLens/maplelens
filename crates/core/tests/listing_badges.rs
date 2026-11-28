//! The badges beside other players' shop rows and the deal pop-up, drawn.

mod common;

use maplelens_core::geometry::Rect;
use maplelens_core::market::listings::deals::{Deal, Outcome};
use maplelens_core::market::listings::verdict::{Judgement, Verdict};
use maplelens_core::render::listing_badge::{place_badge, render_badge, render_deal};

#[test]
fn badges_are_drawn_beside_their_row_inside_the_game() {
    let judged = Judgement { verdict: Verdict::GreatDeal, off: Some(-0.4), reference: Some(1000.0), profit: None };
    let badge = render_badge(common::fonts(), &judged, 1.0);
    assert_eq!(badge.height, 18);
    assert!(badge.alpha_bbox().is_some());
    let big = render_badge(common::fonts(), &judged, 1.5);
    assert_eq!(big.height, 27, "drawn at the UI's scale, not resampled");
    let client = Rect::new(0, 0, 1920, 1200);
    let row = Rect::new(500, 300, 400, 30);
    assert_eq!(place_badge(row, (100, 18), 1.0, client), Some((906, 306)));
    assert_eq!(place_badge(Rect::new(1700, 300, 200, 30), (100, 18), 1.0, client), None, "it would leave the game");
}

#[test]
fn a_deal_card_draws() {
    let deal = Deal {
        item: "Ilbi Throwing-Stars".into(),
        item_id: Some(2_070_006),
        price: 2_400_000,
        each: 2_400_000.0,
        quantity: 1,
        reference: Some(3_500_000.0),
        under: Some(0.31),
        profit: 1_100_000.0,
        npc_flip: false,
        shop: "Stars and more stars".into(),
        shop_key: "0".repeat(16),
        channel: None,
        room: None,
        seen: 0.0,
        last_seen: 0.0,
        outcome: Outcome::Listed,
        outcome_at: None,
    };
    let card = render_deal(common::fonts(), &deal, 1.5);
    assert_eq!((card.width, card.height), (330, 111));
    assert!(card.alpha_bbox().is_some());
}
