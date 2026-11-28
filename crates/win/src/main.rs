//! MapleLens for Windows: `maplelens [--snapshot PATH] [--debug] [--version]`.
#![cfg_attr(not(test), windows_subsystem = "windows")]

#[cfg(not(windows))]
fn main() {
    eprintln!("MapleLens for Windows only runs on Windows; the web version runs anywhere.");
}

#[cfg(windows)]
mod app;
#[cfg(windows)]
mod capture;
#[cfg(windows)]
mod clipboard;
#[cfg(windows)]
mod drops;
#[cfg(windows)]
mod elevate;
#[cfg(windows)]
mod game;
#[cfg(windows)]
mod game_windows;
#[cfg(all(test, windows))]
mod game_windows_tests;
#[cfg(windows)]
mod icon;
#[cfg(windows)]
mod installer;
#[cfg(windows)]
mod instance;
#[cfg(windows)]
mod layered;
#[cfg(windows)]
#[macro_use]
mod log;
#[cfg(all(windows, test))]
mod map_tests;
#[cfg(windows)]
mod maps;
#[cfg(windows)]
mod net;
#[cfg(windows)]
mod notify;
#[cfg(windows)]
mod ocr;
#[cfg(windows)]
mod paths;
#[cfg(windows)]
mod phone;
#[cfg(windows)]
mod potions;
#[cfg(all(windows, test))]
mod quest_tests;
#[cfg(windows)]
mod quests;
#[cfg(all(windows, test))]
mod reading_bench;
#[cfg(windows)]
mod refresh;
#[cfg(windows)]
mod screenshot;
#[cfg(windows)]
mod seal;
#[cfg(windows)]
mod settings_window;
#[cfg(windows)]
mod shop;
#[cfg(all(windows, test))]
mod shop_bench;
#[cfg(all(windows, test))]
mod shop_poc;
#[cfg(all(windows, test))]
mod shop_poc_atlas;
#[cfg(all(windows, test))]
mod shop_tests;
#[cfg(windows)]
mod startup;
#[cfg(all(windows, test))]
mod stream_bench;
#[cfg(all(windows, test))]
mod tests;
#[cfg(windows)]
mod training;
#[cfg(all(windows, test))]
mod training_tests;
#[cfg(windows)]
mod tray;
#[cfg(windows)]
mod update;
#[cfg(windows)]
mod wgc;
#[cfg(windows)]
mod winclass;
#[cfg(windows)]
mod workers;

#[cfg(windows)]
const HELP: &str = "MapleLens: screen-reading overlays for MapleStory Classic.

Usage: maplelens [--snapshot PATH] [--debug] [--version]
       maplelens --screenshot OUT.png [--wait SECONDS] [--blur X,Y,W,H]...
       maplelens --shop
       maplelens --quest NAME OUT.png

  --snapshot PATH     use a local price snapshot instead of automatic hourly updates
  --debug             also log detection details to maplelens.log, save each new tooltip to debug\\ and
                      print your Store Permit's events (also kept in debug\\shop_events.log)
  --shop              only watch your Store Permit (sales, visitors, chat, closing) and print its events
  --quest NAME FILE   draw the quest helper's panel for the quest NAME to FILE, and print what it says
  --version           print the version
  --screenshot FILE   save a picture of the game with MapleLens's cards drawn in (for docs and bug reports)
  --wait SECONDS      time to bring the game to the front before the screenshot (default 5)
  --blur X,Y,W,H      pixelate a rectangle of the screenshot (client coordinates), e.g. other players' names";

#[cfg(windows)]
struct Args {
    snapshot: Option<std::path::PathBuf>,
    debug: bool,
    shop: bool,
    screenshot: Option<std::path::PathBuf>,
    /// Set by the self-updater when it starts the new version.
    updated_from: Option<String>,
    wait_s: f64,
    blur: Vec<(usize, usize, usize, usize)>,
    /// `--quest NAME OUT.png`.
    quest: Option<(String, std::path::PathBuf)>,
}

#[cfg(windows)]
fn rectangle(text: &str) -> Result<(usize, usize, usize, usize), String> {
    let parts: Vec<usize> = text
        .split(',')
        .map(|v| v.trim().parse())
        .collect::<Result<_, _>>()
        .map_err(|_| format!("bad rectangle {text}"))?;
    match parts[..] {
        [x, y, w, h] => Ok((x, y, w, h)),
        _ => Err(format!("--blur takes X,Y,W,H, got {text}")),
    }
}

#[cfg(windows)]
fn parse(args: impl Iterator<Item = String>) -> Result<Args, String> {
    let mut parsed = Args {
        snapshot: None,
        debug: false,
        shop: false,
        screenshot: None,
        updated_from: None,
        wait_s: 5.0,
        blur: Vec::new(),
        quest: None,
    };
    let mut args = args.skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--snapshot" => parsed.snapshot = Some(args.next().ok_or("--snapshot needs a path")?.into()),
            "--debug" => parsed.debug = true,
            "--shop" => parsed.shop = true,
            "--updated-from" => parsed.updated_from = Some(args.next().ok_or("--updated-from needs a version")?),
            "--screenshot" => parsed.screenshot = Some(args.next().ok_or("--screenshot needs a file name")?.into()),
            "--wait" => {
                parsed.wait_s = args.next().and_then(|v| v.parse().ok()).ok_or("--wait needs a number of seconds")?;
            }
            "--blur" => parsed.blur.push(rectangle(&args.next().ok_or("--blur needs X,Y,W,H")?)?),
            "--quest" => {
                let name = args.next().ok_or("--quest needs a quest name")?;
                parsed.quest = Some((name, args.next().ok_or("--quest needs a file name after the quest")?.into()));
            }
            "--version" | "-V" => return Err(format!("maplelens {}", env!("CARGO_PKG_VERSION"))),
            "--help" | "-h" => return Err(HELP.to_string()),
            other => return Err(format!("unknown option {other}\n\n{HELP}")),
        }
    }
    Ok(parsed)
}

/// A GUI app has no console; when started from one, print there (help, version, startup notes).
#[cfg(windows)]
fn attach_console() {
    use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
    // SAFETY: attaching to the parent's console, if any; failing is fine (started from Explorer).
    unsafe {
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    elevate::restrict_dll_search();
    attach_console();
    let maintainer = matches!(std::env::args().nth(1).as_deref(), Some("--sign-release" | "--make-update-key"));
    let args = match parse(std::env::args().take(if maintainer { 1 } else { usize::MAX })) {
        Ok(args) => args,
        Err(message) => {
            println!("{message}");
            return std::process::ExitCode::SUCCESS;
        }
    };
    game::make_dpi_aware();
    if let Some(out) = &args.screenshot {
        let path = args.snapshot.clone().unwrap_or_else(paths::snapshot_file);
        return match screenshot::take(out, args.wait_s, &args.blur, app::build_catalog(&path)) {
            Ok(()) => std::process::ExitCode::SUCCESS,
            Err(error) => {
                println!("screenshot failed: {error}");
                std::process::ExitCode::FAILURE
            }
        };
    }
    if let Some((name, out)) = &args.quest {
        log::init(args.debug);
        let path = args.snapshot.clone().unwrap_or_else(paths::snapshot_file);
        return match quests::preview(name, out, &app::build_catalog(&path)) {
            Ok(summary) => {
                println!(
                    "{summary}
Saved {}",
                    out.display()
                );
                std::process::ExitCode::SUCCESS
            }
            Err(error) => {
                println!("quest helper: {error}");
                std::process::ExitCode::FAILURE
            }
        };
    }
    // Maintainer tools for releases (see update::release), not shown in --help.
    let tool = match std::env::args().nth(1).as_deref() {
        Some("--sign-release") => std::env::args().nth(2).map(|zip| update::release::sign_release(zip.as_ref())),
        Some("--make-update-key") => std::env::args()
            .nth(2)
            .map(|out| update::release::make_update_key(out.as_ref(), !std::env::args().any(|a| a == "--no-secret"))),
        _ => None,
    };
    if let Some(result) = tool {
        return match result {
            Ok(message) => {
                println!("{message}");
                std::process::ExitCode::SUCCESS
            }
            Err(error) => {
                println!("{error}");
                std::process::ExitCode::FAILURE
            }
        };
    }
    // `--shop` is a read-only diagnostic (no tray, hotkey or windows): it may run beside the app, for comparing.
    // An update's new version starts while the old one is leaving, so only it waits for the old one's mutex.
    if !args.shop && args.updated_from.is_none() && instance::another_is_running() {
        return already_running();
    }
    // Presses on the cards need administrator while the game runs as one (see `elevate`): asked once, here.
    if !args.shop && elevate::relaunch_elevated() {
        return std::process::ExitCode::SUCCESS;
    }
    let handover = if args.updated_from.is_some() { instance::UPDATE_HANDOVER } else { std::time::Duration::ZERO };
    if !args.shop && !instance::claim(handover) {
        return already_running();
    }
    // Nothing of ours on this computer yet: the first start, which says where MapleLens went (the tray).
    let first_start = !paths::data_dir().exists();
    let log_path = log::init(args.debug);
    if let Some(path) = &log_path {
        println!("Logging to {}", path.display());
    }
    if args.shop {
        shop::console();
        return std::process::ExitCode::SUCCESS;
    }
    if let Some(old) = &args.updated_from {
        info!("updated from {old} to {}", env!("CARGO_PKG_VERSION"));
    }
    // The previous version's file stays locked until that process has fully exited.
    let exe = update::install::current_exe();
    std::thread::spawn(move || update::install::cleanup_leftovers(&exe, 20, std::time::Duration::from_millis(500)));
    if let Some(dir) = paths::exe_dir()
        && installer::sync_version(installer::ENTRY, &dir, env!("CARGO_PKG_VERSION"))
    {
        info!("installed apps entry set to {}", env!("CARGO_PKG_VERSION"));
    }
    let path = args.snapshot.clone().unwrap_or_else(paths::snapshot_file);
    let catalog = app::build_catalog(&path);
    match app::App::new(catalog, args.snapshot.is_none(), args.debug, first_start) {
        Ok(mut app) => {
            info!("running");
            let relaunch = app.run();
            drop(app); // the tray icon, hotkey and windows go first, so the new instance finds them free
            info!("exit");
            if let Some(exe) = relaunch {
                update::install::relaunch(&exe, env!("CARGO_PKG_VERSION"));
            }
            std::process::ExitCode::SUCCESS
        }
        Err(error) => {
            error!("could not start: {error}");
            let log =
                log_path.map(|p| format!("\n\nPlease send {} with your report.", p.display())).unwrap_or_default();
            let text = format!("MapleLens could not start: {error}{log}");
            println!("{text}");
            instance::message(&text, true);
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(windows)]
fn already_running() -> std::process::ExitCode {
    println!("MapleLens is already running (see the tray icon).");
    instance::message(instance::ALREADY_RUNNING, false);
    std::process::ExitCode::SUCCESS
}
