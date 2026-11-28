//! The training watcher's lesser reads off the HUD (pure): the gain messages over the status bar, and the
//! character's name under its job (level times are kept per character).

use crate::geometry::{Rect, scaled};
use crate::image::{GrayImage, RgbImage};
use crate::pipeline::Screen;
use crate::shop::text::bitmap_block;
use crate::vision::hud::Bar;
use crate::vision::notices::{self, Line};
use crate::vision::pixel_font::{line_mask, shop_small_font};
use crate::vision::reader::{ImageOcr, OcrAnswer};

/// The status bar's name, from its outline's top-left at UI scale 1: (dx, dy, width, height). As the shop's owner is
/// read (`shop::watcher`), measured on a 1920x1200 capture.
const NAME: (i32, i32, i32, i32) = (128, 78, 190, 20);
/// A name is two letters at least.
const MIN_NAME: usize = 2;

/// The message lines over the status bar, read: at the bitmap font's scales exactly, elsewhere by OCR (None while it
/// is still reading). Also the area as grabbed, for `--debug`.
pub fn notices(
    screen: &mut dyn Screen,
    bounds: Rect,
    bar_top: i32,
    scale: f32,
    ocr: &mut dyn ImageOcr,
) -> (Vec<Line>, RgbImage) {
    let area = notices::area(bounds, bar_top, scale);
    let image = screen.grab(area);
    let block = bitmap_block(scale);
    let mut lines = notices::lines(&image, scale, block);
    if block.is_none() {
        for line in &mut lines {
            line.text = match ocr.recognize_image(&padded(&line.image)) {
                OcrAnswer::Text(text) => Some(text.trim().to_string()),
                _ => None,
            };
        }
    }
    (lines, image)
}

/// A line's ink on paper with room around it (OCR reads nothing tight to the letters).
fn padded(image: &GrayImage) -> GrayImage {
    const PAD: usize = 4;
    let (w, h) = (image.width + 2 * PAD, image.height + 2 * PAD);
    let mut out = GrayImage { width: w, height: h, data: vec![255; w * h] };
    for y in 0..image.height {
        out.data[(y + PAD) * w + PAD..][..image.width].copy_from_slice(&image.data[y * image.width..][..image.width]);
    }
    out
}

/// The character's name off the status bar `bar` (found in the strip grabbed at `strip_at`), at UI scale `scale`.
pub fn name(
    screen: &mut dyn Screen,
    bar: Bar,
    strip_at: (i32, i32),
    scale: f32,
    ocr: &mut dyn ImageOcr,
) -> Option<String> {
    let (x, y) = (strip_at.0 + bar.x as i32, strip_at.1 + bar.top as i32);
    let at = |v: i32| scaled(v, scale);
    let area = Rect::new(x + at(NAME.0), y + at(NAME.1), at(NAME.2), at(NAME.3));
    let pixels = screen.grab(area);
    let text = match bitmap_block(scale) {
        Some(block) => {
            let (text, unknown) = shop_small_font().read_line(&line_mask(&pixels, block, true)?);
            (unknown == 0).then_some(text)?
        }
        None => {
            let gray = GrayImage { width: pixels.width, height: pixels.height, data: dark_on_light(&pixels) };
            match ocr.recognize_image(&padded(&gray)) {
                OcrAnswer::Text(text) => text,
                _ => return None,
            }
        }
    };
    let name: String = text.chars().filter(char::is_ascii_alphanumeric).collect();
    (name.len() >= MIN_NAME && text.trim() == name).then_some(name)
}

/// The name's light letters as dark on light.
fn dark_on_light(pixels: &RgbImage) -> Vec<u8> {
    pixels.data.as_chunks::<3>().0.iter().map(|p| 255 - crate::image::luma(p[0], p[1], p[2])).collect()
}

/// Settles the name over several reads: one odd read keeps the name settled before.
#[derive(Clone, Debug, Default)]
pub struct NameVote {
    reads: Vec<String>,
    settled: Option<String>,
}

/// Reads kept, and how many must agree.
const READS: usize = 5;
const AGREE: usize = 3;

impl NameVote {
    pub fn read(&mut self, name: Option<String>) -> Option<&str> {
        if let Some(name) = name {
            self.reads.push(name);
            let over = self.reads.len().saturating_sub(READS);
            self.reads.drain(..over);
            let best = self.reads.iter().max_by_key(|r| self.reads.iter().filter(|o| o == r).count());
            if let Some(best) = best.filter(|b| self.reads.iter().filter(|o| o == b).count() >= AGREE) {
                self.settled = Some(best.clone());
            }
        }
        self.settled.as_deref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_settles_on_three_alike_reads() {
        let mut vote = NameVote::default();
        assert_eq!(vote.read(Some("Hero".into())), None);
        vote.read(Some("Herc".into()));
        vote.read(Some("Hero".into()));
        assert_eq!(vote.read(Some("Hero".into())), Some("Hero"));
        assert_eq!(vote.read(Some("Herc".into())), Some("Hero"));
        assert_eq!(vote.read(None), Some("Hero"));
    }
}
