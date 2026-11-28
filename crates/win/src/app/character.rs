//! The "how to get stronger" panel beside the Character Stat window, as the rank panel is beside Character Info:
//! only over the game (rule 5), hidden when it would not fit inside the client, never taking focus.

use std::sync::Arc;
use std::sync::mpsc::Receiver;

use maplelens_core::config;
use maplelens_core::geometry::{card_scale, scaled};
use maplelens_core::placement::place_beside_window;
use maplelens_core::render::RgbaImage;
use maplelens_core::render::advice_card::render_advice_card;
use maplelens_core::render::font::Fonts;
use windows::Win32::Foundation::HWND;

use crate::character::CharacterUpdate;
use crate::game;
use crate::layered::LayeredWindow;

pub(super) struct CharacterUi {
    events: Receiver<Option<CharacterUpdate>>,
    last: Option<CharacterUpdate>,
    window: LayeredWindow,
    card: Option<(CharacterUpdate, Arc<RgbaImage>)>,
}

impl CharacterUi {
    pub(super) fn new(events: Receiver<Option<CharacterUpdate>>) -> windows::core::Result<Self> {
        Ok(Self { events, last: None, window: LayeredWindow::new()?, card: None })
    }

    pub(super) fn tick(&mut self, fonts: &Fonts) {
        while let Ok(update) = self.events.try_recv() {
            self.last = update;
        }
        let Some(update) = self.last.clone() else { return self.window.hide() };
        let hwnd = HWND(update.hwnd as *mut _);
        if !(game::is_alive(hwnd) && game::is_foreground(hwnd)) {
            return self.window.hide();
        }
        let scale = card_scale(update.bounds, update.scale);
        // Redrawn only when what it says changes; the window moving only moves it.
        let same =
            |a: &CharacterUpdate| a.stats == update.stats && a.advice == update.advice && a.scale == update.scale;
        let unchanged = self.card.as_ref().is_some_and(|(k, _)| same(k));
        if !unchanged {
            let card = Arc::new(render_advice_card(fonts, &update.stats, &update.advice, scale));
            self.card = Some((update.clone(), card));
        }
        let Some((_, card)) = &self.card else { return };
        let card = card.clone();
        let size = (card.width as i32, card.height as i32);
        match place_beside_window(update.window, size, scaled(config::INFO_CARD_GAP_PX, update.scale), update.bounds) {
            None => self.window.hide(),
            Some((x, y)) if unchanged && self.window.visible() => self.window.move_to(x, y),
            Some((x, y)) => self.window.set_image(&card, x, y),
        }
    }
}
