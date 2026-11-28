//! The game windows' OCR path: a drawn stand-in for the Quest window and the Crafting Journal (no capture of either
//! exists yet), read by Windows OCR and then by the core readers. This checks the plumbing (tiles, coordinates, the
//! readers on OCR's real output), not the game's own layout.

use std::time::Instant;

use maplelens_core::crafting::journal;
use maplelens_core::image::RgbImage;
use maplelens_core::quest::QuestName;
use maplelens_core::quest::book::QuestBook;
use maplelens_core::quest::window::read_window;
use maplelens_core::render::RgbaImage;
use maplelens_core::render::canvas::{Anchor, Canvas, Ink};

use crate::ocr::{self, WindowsOcr};

/// A 1280x720 dark frame with a light window of dark text at (`x`, `y`).
fn frame_with(lines: &[(&str, f32, f32)], x: f32, y: f32) -> RgbImage {
    let fonts = crate::app::system_fonts().expect("a system font");
    let mut cv = Canvas::new(&fonts, 1280.0, 720.0, 1.0);
    cv.rect(0.0, 0.0, 1280.0, 720.0, [30, 40, 60, 255]);
    cv.rect(x, y, 420.0, 300.0, [235, 235, 238, 255]);
    for (text, dx, dy) in lines {
        cv.text(x + dx, y + dy, text, Ink::new(13.0, [30, 30, 30, 255]), Anchor::LM);
    }
    let rgba = RgbaImage::from_canvas(&cv);
    let mut frame = RgbImage::new(rgba.width, rgba.height);
    for (i, px) in rgba.data.as_chunks::<4>().0.iter().enumerate() {
        frame.data[i * 3..i * 3 + 3].copy_from_slice(&px[..3]);
    }
    frame
}

#[test]
fn a_drawn_quest_window_is_found_and_read_through_windows_ocr() {
    if !ocr::available() {
        return;
    }
    let lines = [
        ("In Progress", 20.0, 30.0),
        ("Available", 130.0, 30.0),
        ("Completed", 230.0, 30.0),
        ("Jane and the Mushroom", 24.0, 70.0),
        ("A Letter from Home", 24.0, 95.0),
        ("Blue Mushroom 12/30", 40.0, 160.0),
    ];
    let frame = frame_with(&lines, 600.0, 200.0);
    let engine = WindowsOcr::new(false).expect("OCR");
    let read = engine.frame_lines(&frame.to_gray()).expect("OCR lines");
    let book = QuestBook::new([QuestName { id: 10002, name: "Jane and the Mushroom".into(), level: Some(20) }]);
    let window = read_window(&read, &book).unwrap_or_else(|| panic!("no window in {read:?}"));
    let names: Vec<(&str, Option<u32>)> = window.quests.iter().map(|q| (q.name.as_str(), q.id)).collect();
    assert_eq!(names, [("Jane and the Mushroom", Some(10002)), ("A Letter from Home", None)], "{read:?}");
    assert_eq!(window.counts.len(), 1, "{read:?}");
    assert_eq!((window.counts[0].have, window.counts[0].need), (12, 30));
    assert!(window.rect.x >= 590 && window.rect.x <= 630 && window.rect.y >= 210, "{:?}", window.rect);
}

#[test]
fn a_drawn_journal_is_found_through_windows_ocr() {
    if !ocr::available() {
        return;
    }
    let lines = [
        ("Crafting Journal", 20.0, 20.0),
        ("Smithing Lv. 4", 20.0, 60.0),
        ("Weaponcrafting Lv. 2", 20.0, 85.0),
        ("Tailoring Lv. 1", 20.0, 110.0),
        ("Leatherworking Lv. 3", 20.0, 135.0),
        ("Steel Claw", 230.0, 60.0),
    ];
    let frame = frame_with(&lines, 100.0, 300.0);
    let read = WindowsOcr::new(false).expect("OCR").frame_lines(&frame.to_gray()).expect("OCR lines");
    let (rect, text) = journal::locate(&read).unwrap_or_else(|| panic!("no journal in {read:?}"));
    assert!(rect.x >= 100 && rect.y >= 300, "{rect:?}");
    let text: Vec<&str> = text.iter().map(String::as_str).collect();
    let levels = journal::levels_from_lines(&text);
    assert_eq!((levels.get("Smithing"), levels.get("Leatherworking")), (Some(4), Some(3)), "{text:?}");
}

/// What a whole-client OCR costs on a real frame (`MAPLELENS_FRAME=<a 1080p/1200p client PNG> cargo test --release
/// -p maplelens game_windows_ocr_cost -- --ignored --nocapture`).
#[test]
#[ignore = "needs a saved client frame"]
fn game_windows_ocr_cost() {
    let path = std::env::var("MAPLELENS_FRAME").expect("MAPLELENS_FRAME");
    let frame = maplelens_core::image::decode_png(&std::fs::read(path).expect("the frame")).expect("a PNG");
    let engine = WindowsOcr::new(false).expect("OCR");
    let gray = frame.to_gray();
    for _ in 0..3 {
        let started = Instant::now();
        let lines = engine.frame_lines(&gray).expect("OCR lines");
        println!("{}x{}: {} lines in {} ms", frame.width, frame.height, lines.len(), started.elapsed().as_millis());
    }
}
