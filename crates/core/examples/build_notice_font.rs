//! Learn the message font's shapes the bitmap tables lack ('(', '+', ')') from captures of the messages' area at
//! Ideal Ratio (`--debug` saves them as `debug\notices\*.png`), and print every line as read.
//!
//! `cargo run --release -p maplelens-core --example build_notice_font -- DIR [--write]`: lines like
//! "You received EXP ??21?" teach their last word's shapes; `--write` saves them to assets/glyphs/notice_small.json.

use std::collections::BTreeMap;

use maplelens_core::image::decode_png;
use maplelens_core::vision::Mask;
use maplelens_core::vision::notice_font::font;
use maplelens_core::vision::notices::lines;
use maplelens_core::vision::pixel_font::PixelFont;

/// The phrases whose last word is "(+N)".
const PHRASES: [&str; 3] = ["You received EXP ", "Bonus EXP for PARTY ", "You have gained mesos "];

/// Lines fading out lose pixels: only lines near full strength teach.
const STRONG: f32 = 0.85;

/// The columns of `mask` from `from` on.
fn tail(mask: &Mask, from: usize) -> Mask {
    let mut out = Mask::new(mask.width - from, mask.height);
    for y in 0..mask.height {
        for x in from..mask.width {
            out.set(x - from, y, mask.get(x, y));
        }
    }
    out
}

/// Where the last word starts: after the last run of 3+ blank columns.
fn last_word(mask: &Mask) -> Option<usize> {
    let blank = |x: usize| (0..mask.height).all(|y| !mask.get(x, y));
    let mut x = mask.width;
    while x > 0 && blank(x - 1) {
        x -= 1;
    }
    let mut gap = 0;
    while x > 0 {
        x -= 1;
        if blank(x) {
            gap += 1;
            if gap >= 3 {
                return Some(x + gap);
            }
        } else {
            gap = 0;
        }
    }
    None
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let dir = args.first().expect("a folder of message area captures");
    let write = args.iter().any(|a| a == "--write");
    let base = font().clone();
    let mut learnt = base.clone();
    let mut texts: BTreeMap<String, usize> = BTreeMap::new();
    let mut paths: Vec<_> = std::fs::read_dir(dir).expect("folder").flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths.iter().filter(|p| p.extension().is_some_and(|e| e == "png")) {
        let Ok(image) = decode_png(&std::fs::read(path).expect("read")) else { continue };
        for line in lines(&image, 0.64, Some(1)) {
            let (Some(text), Some(mask)) = (line.text.clone(), line.mask.clone()) else { continue };
            if line.alpha < STRONG {
                continue;
            }
            if std::env::var("NOTICE_DUMP").is_ok_and(|d| text.contains(&d)) && line.alpha >= STRONG {
                println!("{} {:.2}", path.display(), line.alpha);
                for y in 0..mask.height {
                    let from = std::env::var("NOTICE_FROM")
                        .ok()
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(mask.width.saturating_sub(40));
                    println!(
                        "{}",
                        (from..mask.width).map(|x| if mask.get(x, y) { '#' } else { '.' }).collect::<String>()
                    );
                }
            }
            if line.alpha >= STRONG {
                *texts.entry(text.clone()).or_default() += 1;
            }
            let Some(phrase) = PHRASES.iter().find(|p| text.starts_with(*p)) else { continue };
            let word = &text[phrase.len()..];
            let digits: String = word.chars().filter(char::is_ascii_digit).collect();
            if digits.is_empty() || word.chars().any(|c| c.is_ascii_alphabetic()) {
                continue;
            }
            if let Some(from) = last_word(&mask) {
                learnt.learn(&tail(&mask, from), &format!("(+{digits})"));
            }
        }
    }
    for (text, n) in &texts {
        println!("{n:5}  {text}");
    }
    let added: PixelFont = learnt.added_since(&base).singles();
    println!("{} new shapes", added.len());
    if write {
        let mut all = PixelFont::default();
        all.merge(&added);
        std::fs::write("crates/core/assets/glyphs/notice_small.json", all.to_json()).expect("write");
    }
}
