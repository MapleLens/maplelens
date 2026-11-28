//! The player's own windows (Character Stat, Equipment, Inventory, Storage): found by their title, like the
//! Character Info window (`info_window`), and read: the Stat window's text lines, the slots' icons and counts (pure).
//!
//! What each window looks like is data, not code: a `WindowSpec` per window and UI scale holds its title (a crop of
//! a native capture), where the title sits in the window, the window's size, and where its text, slots and tabs are,
//! all measured on that capture. No window has been measured yet (there are no captures of them): until specs exist
//! nothing is found, so nothing is read, rather than reading at guessed offsets.

mod slots;

use serde::{Deserialize, Serialize};

use crate::character::gear::Slot as EquipSlot;
use crate::geometry::Rect;
use crate::image::{GrayImage, RgbImage, decode_png, luma};
use crate::vision::gaps::fill_gaps;
use crate::vision::ncc::{Template, matches};
use crate::vision::pixel_font::{PixelFont, line_mask};
use crate::vision::reader::{ImageOcr, OcrAnswer};

pub use slots::{icon_key, open_tab, read_grid, read_slot};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WindowKind {
    Stat,
    Equipment,
    Inventory,
    Storage,
}

/// (x, y, w, h) in the spec's capture pixels, from the window's top-left.
pub type Area = (i32, i32, i32, i32);

/// A grid of item slots.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Grid {
    /// The first slot's inside, top-left.
    pub origin: (i32, i32),
    pub cell: (i32, i32),
    /// From one slot to the next.
    pub pitch: (i32, i32),
    pub cols: usize,
    pub rows: usize,
}

/// One window at one UI scale, measured on a native capture.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WindowSpec {
    pub kind: WindowKind,
    /// The UI scale of the capture (`geometry::ui_scale`).
    pub at: f32,
    /// The title's PNG, a file next to the specs.
    pub title: String,
    pub title_at: (i32, i32),
    pub size: (i32, i32),
    /// Where the Stat window's text lines are.
    #[serde(default)]
    pub text: Option<Area>,
    #[serde(default)]
    pub grid: Option<Grid>,
    /// The inventory's tabs, in the game's order (Equip, Use, Set-up, Etc, Cash).
    #[serde(default)]
    pub tabs: Vec<Area>,
    /// The Equipment window's slots.
    #[serde(default)]
    pub slots: Vec<(EquipSlot, Area)>,
}

/// The title is dark on light like the Character Info window's: the same bar for a match (see `info_window`).
const MATCH_MIN: f32 = 0.85;
const SEARCH_HITS: usize = 4;
const SEARCH_COARSEST: (usize, usize) = (24, 4);

struct Loaded {
    spec: WindowSpec,
    title: GrayImage,
}

/// A window found: which, its rectangle in the frame, and its scale against the spec's capture.
#[derive(Clone, Debug, PartialEq)]
pub struct FoundWindow {
    pub kind: WindowKind,
    pub rect: Rect,
    pub factor: f32,
    spec: usize,
}

#[derive(Default)]
pub struct WindowFinder {
    loaded: Vec<Loaded>,
}

impl WindowFinder {
    /// From the specs' JSON (a list of `WindowSpec`) and a way to load each title PNG. Specs whose title cannot be
    /// read are left out.
    pub fn from_json(json: &str, title_png: impl Fn(&str) -> Option<Vec<u8>>) -> Self {
        let specs: Vec<WindowSpec> = serde_json::from_str(json).unwrap_or_default();
        let loaded = specs
            .into_iter()
            .filter_map(|spec| {
                let png = title_png(&spec.title)?;
                let title = decode_png(&png).ok()?.to_gray();
                Some(Loaded { spec, title })
            })
            .collect();
        Self { loaded }
    }

    pub fn is_empty(&self) -> bool {
        self.loaded.is_empty()
    }

    pub fn kinds(&self) -> Vec<WindowKind> {
        let mut kinds: Vec<WindowKind> = self.loaded.iter().map(|l| l.spec.kind).collect();
        kinds.dedup();
        kinds
    }

    pub fn spec(&self, found: &FoundWindow) -> &WindowSpec {
        &self.loaded[found.spec].spec
    }

    /// Every window of the known kinds in `gray` (a capture of the game client) at UI scale `scale`.
    pub fn find(&self, gray: &GrayImage, scale: f32) -> Vec<FoundWindow> {
        let mut out = Vec::new();
        let mut kinds: Vec<WindowKind> = self.loaded.iter().map(|l| l.spec.kind).collect();
        kinds.sort_by_key(|k| *k as u8);
        kinds.dedup();
        for kind in kinds {
            // The spec captured nearest this scale: another scale's lettering matches badly (see `info_window`).
            let nearest = |l: &&Loaded| (scale / l.spec.at).ln().abs();
            let Some((index, loaded)) = self
                .loaded
                .iter()
                .enumerate()
                .filter(|(_, l)| l.spec.kind == kind)
                .min_by(|a, b| nearest(&a.1).total_cmp(&nearest(&b.1)))
            else {
                continue;
            };
            let factor = scale / loaded.spec.at;
            let title = if (factor - 1.0).abs() > 0.01 { loaded.title.resized(factor) } else { loaded.title.clone() };
            let template = Template::new(&title);
            let hit = matches(gray, &title, MATCH_MIN, SEARCH_HITS, SEARCH_COARSEST)
                .into_iter()
                .find(|&(_, x, y)| template.score_at(gray, x, y) >= MATCH_MIN);
            if let Some((_, x, y)) = hit {
                let s = |v: i32| (v as f32 * factor).round() as i32;
                let (tx, ty) = loaded.spec.title_at;
                let (w, h) = loaded.spec.size;
                out.push(FoundWindow {
                    kind,
                    rect: Rect::new(x as i32 - s(tx), y as i32 - s(ty), s(w), s(h)),
                    factor,
                    spec: index,
                });
            }
        }
        out
    }
}

/// An area of a found window in frame pixels.
pub fn area_in(found: &FoundWindow, (x, y, w, h): Area) -> Rect {
    let s = |v: i32| (v as f32 * found.factor).round() as i32;
    Rect::new(found.rect.x + s(x), found.rect.y + s(y), s(w), s(h))
}

pub(crate) fn crop(frame: &RgbImage, r: Rect) -> Option<RgbImage> {
    let (x0, y0) = (r.x.max(0) as usize, r.y.max(0) as usize);
    let (x1, y1) = ((r.right().max(0) as usize).min(frame.width), (r.bottom().max(0) as usize).min(frame.height));
    (x1 > x0 && y1 > y0).then(|| frame.crop(x0, y0, x1, y1))
}

/// Ink darker than the panel by this much is text.
const INK_CONTRAST: i32 = 70;
/// A row inked across more than this share is a rule or a box edge, not text.
const RULE_SHARE: f32 = 0.7;
/// Text bands under this many pixels (at the spec's scale, times the factor) are specks.
const MIN_BAND: f32 = 5.0;

/// The rows of dark text in `area` (dark letters on the window's light panel): each band's top and bottom row.
pub fn text_bands(area: &RgbImage, factor: f32) -> Vec<(usize, usize)> {
    let lum: Vec<i32> = area.data.as_chunks::<3>().0.iter().map(|p| i32::from(luma(p[0], p[1], p[2]))).collect();
    let mut sorted = lum.clone();
    sorted.sort_unstable();
    let Some(&paper) = sorted.get(sorted.len() / 2) else { return Vec::new() };
    let inked: Vec<bool> = (0..area.height)
        .map(|y| {
            let n = (0..area.width).filter(|&x| lum[y * area.width + x] < paper - INK_CONTRAST).count();
            n > 0 && (n as f32) < RULE_SHARE * area.width as f32
        })
        .collect();
    let mut bands = Vec::new();
    let mut start = None;
    for (y, &on) in inked.iter().chain([&false]).enumerate() {
        match (on, start) {
            (true, None) => start = Some(y),
            (false, Some(s)) => {
                if (y - s) as f32 >= MIN_BAND * factor {
                    bands.push((s, y - 1));
                }
                start = None;
            }
            _ => {}
        }
    }
    bands
}

/// The UI scale Ideal Ratio draws at, where the small UI's bitmap font is used 1:1 (2:1 at its 1440p double).
const PIXEL_FONT_SCALE: f32 = 0.641;
const PIXEL_FONT_SLACK: f32 = 0.02;
/// Bands are cut with this much room above and below (descenders, accents).
const BAND_ROOM: usize = 2;

/// Read the Stat window's lines: the bitmap font where the game draws one (Ideal Ratio), OCR filling only its
/// unknown letters (`gaps::fill_gaps`); elsewhere OCR alone, until the default-ratio font is learnt from captures.
/// None while OCR has not answered yet (the browser's engine).
pub fn read_lines(
    frame: &RgbImage,
    text: Rect,
    scale: f32,
    factor: f32,
    font: &PixelFont,
    ocr: &mut dyn ImageOcr,
) -> Option<Vec<String>> {
    let area = crop(frame, text)?;
    let block = (scale / PIXEL_FONT_SCALE).round().max(1.0);
    let bitmap = (scale - block * PIXEL_FONT_SCALE).abs() <= PIXEL_FONT_SLACK * block;
    let mut lines = Vec::new();
    for (top, bottom) in text_bands(&area, factor) {
        let (y0, y1) = (top.saturating_sub(BAND_ROOM), (bottom + 1 + BAND_ROOM).min(area.height));
        let band = area.crop(0, y0, area.width, y1);
        let exact = bitmap.then(|| line_mask(&band, block as usize, false)).flatten().map(|mask| font.read_line(&mask));
        if let Some((text, 0)) = &exact {
            lines.push(text.clone());
            continue;
        }
        match ocr.recognize_image(&band.to_gray()) {
            OcrAnswer::Text(read) => {
                lines.push(exact.map_or(read.clone(), |(exact, _)| fill_gaps(&exact, &read)));
            }
            OcrAnswer::Pending => return None,
            OcrAnswer::Unavailable => {
                if let Some((text, _)) = exact {
                    lines.push(text);
                }
            }
        }
    }
    Some(lines)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::encode_png;

    fn panel(width: usize, height: usize) -> RgbImage {
        RgbImage { width, height, data: vec![235; width * height * 3] }
    }

    fn paint(image: &mut RgbImage, (x, y, w, h): (usize, usize, usize, usize), rgb: [u8; 3]) {
        for yy in y..y + h {
            for xx in x..x + w {
                let i = (yy * image.width + xx) * 3;
                image.data[i..i + 3].copy_from_slice(&rgb);
            }
        }
    }

    /// A made-up title: dark strokes on white, distinctive enough to be found once.
    fn title() -> RgbImage {
        let mut t = RgbImage { width: 40, height: 10, data: vec![255; 40 * 10 * 3] };
        for (i, x) in [2usize, 5, 9, 14, 16, 21, 27, 30, 35].iter().enumerate() {
            paint(&mut t, (*x, 1 + i % 3, 2, 7 - i % 3), [20, 20, 20]);
        }
        t
    }

    #[test]
    fn a_window_is_found_by_its_title_and_placed_by_its_spec() {
        let png = encode_png(&title());
        let json = r#"[{"kind":"stat","at":1.0,"title":"stat.png","title_at":[10,4],"size":[200,300]}]"#;
        let finder = WindowFinder::from_json(json, |name| (name == "stat.png").then(|| png.clone()));
        assert_eq!(finder.kinds(), [WindowKind::Stat]);
        let mut frame = RgbImage { width: 400, height: 400, data: vec![90; 400 * 400 * 3] };
        let t = title();
        for y in 0..t.height {
            for x in 0..t.width {
                let i = ((y + 54) * frame.width + x + 110) * 3;
                frame.data[i..i + 3].copy_from_slice(&t.pixel(x, y));
            }
        }
        let found = finder.find(&frame.to_gray(), 1.0);
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].kind, found[0].rect), (WindowKind::Stat, Rect::new(100, 50, 200, 300)));
        assert!(WindowFinder::from_json("[]", |_| None).is_empty());
        let blank = RgbImage { width: 400, height: 400, data: vec![90; 400 * 400 * 3] };
        assert!(finder.find(&blank.to_gray(), 1.0).is_empty());
    }

    #[test]
    fn text_bands_skip_rules_and_specks() {
        let mut area = panel(100, 60);
        paint(&mut area, (5, 5, 30, 8), [30, 30, 30]); // a line of text
        paint(&mut area, (0, 20, 100, 1), [30, 30, 30]); // a rule
        paint(&mut area, (5, 30, 2, 2), [30, 30, 30]); // a speck
        paint(&mut area, (5, 40, 50, 9), [30, 30, 30]); // another line
        assert_eq!(text_bands(&area, 1.0), [(5, 12), (40, 48)]);
    }
}
