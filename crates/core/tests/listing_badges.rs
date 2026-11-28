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

/// A shop window read twice alike, through everything the app does with it: badges, a deal, an alert, an upload.
#[test]
fn a_shop_page_flows_to_badges_deals_alerts_and_the_relay() {
    use maplelens_core::market::catalog::Catalog;
    use maplelens_core::market::listings::alerts::Alerts;
    use maplelens_core::market::listings::deals::DealsLog;
    use maplelens_core::market::listings::follow::{ListingFollower, PageRead};
    use maplelens_core::market::listings::parse::RowRead;
    use maplelens_core::market::listings::settings::MarketSettings;
    use maplelens_core::market::listings::shared::Uploads;
    use maplelens_core::market::listings::verdict::{Market, judge};
    use maplelens_core::market::models::Item;

    let item = |name: &str, id: &str, price: f64| Item { item_id: id.into(), price: Some(price), ..Item::named(name) };
    let catalog = Catalog::new(
        [item("Power Elixir", "basil:02000005", 6000.0), item("Work Gloves", "basil:01082002", 30_000.0)],
        None,
    );
    let row = |name: &str, price: &str, quantity: &str, y: i32| RowRead {
        name: name.into(),
        price: price.into(),
        quantity: quantity.into(),
        area: Rect::new(300, y, 280, 32),
        ..RowRead::default()
    };
    let read = PageRead {
        title: "Elixirs cheap".into(),
        owner: Some("ShopOwner".into()),
        rows: vec![row("Power Elixir", "4,000", "5 x 10", 200), row("Work Gloves", "25,000", "1", 234)],
        complete: true,
        ..PageRead::default()
    };
    let mut follower = ListingFollower::default();
    assert!(follower.update(Some(read.clone()), Some(&catalog)).is_none());
    let page = follower.update(Some(read), Some(&catalog)).cloned().expect("two looks agree");
    let judged: Vec<_> = page
        .listings
        .iter()
        .map(|l| {
            let found = l.item_id.and_then(|id| catalog.by_id(id));
            (l.clone(), judge(l, &Market { item: found.as_deref(), ..Market::default() }, page.own))
        })
        .collect();
    let words: Vec<_> = judged.iter().map(|(_, j)| j.verdict).collect();
    assert_eq!(words, [Verdict::GreatDeal, Verdict::CheckStats]);

    let settings = MarketSettings::default();
    let deals = DealsLog::default().record(&page, &judged, &settings.rules(), 1000.0);
    assert_eq!(deals.len(), 1);
    assert_eq!((deals[0].quantity, deals[0].profit), (50, 50.0 * (6000.0 - 400.0)));

    let mut alerts = Alerts::default();
    alerts.star(2_000_005, "Power Elixir", 500);
    assert_eq!(alerts.check_page(&page).len(), 1);

    let mut uploads = Uploads::default();
    uploads.add(&page, 1000.0);
    let body = uploads.due("0123456789abcdef0123456789abcdef", 1000.0).unwrap();
    assert!(!body.contains("ShopOwner") && !body.contains("Elixirs cheap"), "no names, no title: {body}");
    assert!(body.contains(r#""price":400"#), "each, not the bundle: {body}");
}
