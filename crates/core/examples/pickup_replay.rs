//! Replay a folder of message area captures through the reader and the pickup log, in order, and add up what they
//! say. `--debug` saves the area as `debug\notices\<unix ms>.png`; a `gains.jsonl` beside them (one `{"n", "t",
//! "exp", "hundredths"}` per capture, from an earlier capture tool) gives each capture's time and the EXP bar, so the
//! EXP the messages add up to can be checked against the bar's own gain.
//!
//! `cargo run --release -p maplelens-core --example pickup_replay -- DIR [SCALE]`

use std::collections::HashMap;

use maplelens_core::image::decode_png;
use maplelens_core::shop::text::bitmap_block;
use maplelens_core::training::loot::Loot;
use maplelens_core::training::pickups::PickupLog;
use maplelens_core::vision::notices::lines;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let dir = std::path::PathBuf::from(args.first().expect("a folder of captures"));
    let scale: f32 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(0.64);
    let mut times: HashMap<u64, (f64, Option<u64>, Option<u64>)> = HashMap::new();
    if let Ok(text) = std::fs::read_to_string(dir.join("gains.jsonl")) {
        for line in text.lines() {
            let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else { continue };
            let (Some(n), Some(t)) = (v["n"].as_u64(), v["t"].as_f64()) else { continue };
            times.insert(n, (t, v["exp"].as_u64(), v["hundredths"].as_u64()));
        }
    }
    let mut paths: Vec<_> = std::fs::read_dir(&dir).expect("folder").flatten().map(|e| e.path()).collect();
    paths.retain(|p| {
        p.extension().is_some_and(|e| e == "png")
            && !p.to_string_lossy().contains("frame")
            && !p.to_string_lossy().contains("meso")
    });
    paths.sort();
    let mut log = PickupLog::default();
    let mut tally = Loot::default();
    let (mut first_exp, mut last_exp) = (None, None);
    let mut level_ups = 0;
    let started = std::time::Instant::now();
    for (i, path) in paths.iter().enumerate() {
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
        let n: u64 = stem.split('_').next().and_then(|s| s.parse().ok()).unwrap_or(i as u64);
        let (now, exp, share) = times.get(&n).copied().unwrap_or((i as f64, None, None));
        let Ok(image) = decode_png(&std::fs::read(path).expect("read")) else { continue };
        let found = lines(&image, scale, bitmap_block(scale));
        if std::env::var("REPLAY_LINES").is_ok() {
            let shown: Vec<String> = found
                .iter()
                .map(|l| format!("{}:{:.2}:{}", l.slot, l.alpha, l.text.as_deref().unwrap_or("-")))
                .collect();
            println!("{now:.1} {stem} | {}", shown.join(" | "));
        }
        for message in log.look(&found, now) {
            println!("{now:.1} {stem}: {message:?}");
            tally.add(&message, |_| None);
        }
        if let (Some(exp), Some(share)) = (exp, share) {
            if last_exp.is_some_and(|(e, s)| exp < e && share + 2000 < s) {
                level_ups += 1;
            }
            first_exp.get_or_insert(exp);
            last_exp = Some((exp, share));
        }
    }
    let ms = started.elapsed().as_secs_f64() * 1000.0 / paths.len().max(1) as f64;
    println!("{} looks, {ms:.1} ms each", paths.len());
    println!(
        "mesos {} · kills {} own + {} party · EXP {} own + {} party + {} bonus = {}",
        tally.mesos,
        tally.kills,
        tally.party_kills,
        tally.own_exp,
        tally.party_exp,
        tally.bonus_exp,
        tally.own_exp + tally.party_exp + tally.bonus_exp
    );
    let mut items = tally.items.clone();
    items.sort_by(|a, b| a.name.cmp(&b.name));
    for item in items {
        println!("  {:4} x {} ({})", item.count, item.name, item.tab);
    }
    if let (Some(first), Some((last, _))) = (first_exp, last_exp) {
        println!("the bar: {first} -> {last} ({} level ups: compare by hand)", level_ups);
    }
}
