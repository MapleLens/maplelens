//! The game's gain messages at the bottom right, over the status bar ("You received EXP (+21)", "You have gained mesos
//! (+24)", "Tree Branch x1 earned. (Etc)", "Bonus EXP for PARTY (+2)"): each line found, its colour, how faded it is,
//! and its letters (pure).
//!
//! The messages are drawn straight over the field, in white or yellow with a black shadow one font pixel down and
//! right, newest at the bottom; each new one pushes the stack up a line, and every line fades out on its own a few
//! seconds later. Lines sit on a fixed grid counted from the bottom (measured on 1,475 captures at Ideal Ratio
//! 1200p: every line's top was 94 px over the status bar, or a whole number of 14 px lines above that).
//!
//! Ink is told by its shadow, not by its colour alone (clouds are as white as the text): a pixel lighter in red and
//! green than the one down and right of it by `SEED_LIFT` is ink over its own shadow. Strokes running down and right
//! cover their own shadow, so a pixel of the line's colour whose down-right neighbour is ink is ink too. At Ideal
//! Ratio (and its 1440p double) the text is the UI's bitmap font, read exactly by `pixel_font`; at the other UI sizes
//! the line goes to OCR as a clean black-on-white image.

use super::Mask;
use super::notice_font::{BASELINE_ROW, CAP_ROWS, read};
use crate::geometry::Rect;
use crate::image::{GrayImage, RgbImage};

/// The messages' corner at UI scale 1 (the status bar 1250 px wide): this wide from the client's right edge, this
/// tall above the bar (486 x 243 at Ideal Ratio held every line seen).
pub const AREA: (f32, f32) = (760.0, 380.0);
/// The game shows this many messages at most: a seventh pushes the oldest off the top (never more than six lines on
/// 1,475 captures, six on 110 of them).
pub const MAX_LINES: usize = 6;
/// The bottom line's top above the status bar, and the line pitch, at UI scale 1 (94 and 14 px at Ideal Ratio's 0.64).
const BOTTOM_GAP: f32 = 146.9;
const PITCH: f32 = 21.875;
/// The bitmap font's measures in its own pixels (the UI at Ideal Ratio).
const BITMAP_GAP: usize = 94;
const BITMAP_PITCH: usize = 14;
/// Ink over its shadow is at least this much lighter (red and green): full text measured 160-240, the last faded
/// lines still readable 70-100.
const SEED_LIFT: i32 = 60;
/// Lift of a line drawn at full strength (its shadow pure black over a light field reaches ~240).
const FULL_LIFT: f32 = 200.0;
/// Both white and yellow have red and green alike; anything far from that is scenery.
const MAX_RED_GREEN: i32 = 45;
/// A line of the grid with fewer seeds than this (font pixels) holds no message: the shortest has ~150.
const MIN_LINE_SEEDS: usize = 40;
/// Ink this close to the area's left edge (in font pixels) is a line the area cut: its first letters are missing.
const CUT_MARGIN: usize = 2;
/// A pixel following ink down and right is ink within this many levels of its colour: a line at full strength is one
/// colour to the level (240 in the captures, clouds beside it 226-235); a fading one takes on its field, up to
/// `FADED_DIAGONAL_DIFF` more.
const MIN_DIAGONAL_DIFF: i32 = 3;
const FADED_DIAGONAL_DIFF: f32 = 12.0;
/// The ink's colour drifts along a line (251 to 244 in red within one capital): the last row's pixels, judged against
/// the line's median, get this many levels more.
const LAST_ROW_DIFF: i32 = 12;
/// Gaps between words are 3-4 font pixels; a wider one parts the message from what stands beside it.
const WORD_GAP: usize = 7;
/// The shortest message ("Leaf x1 earned. (Etc)") is far wider than this; specks are narrower.
const MIN_WORD: usize = 30;
/// Blue lift over red-green lift under this is yellow ink (its blue is the field's under it, as in its shadow).
const YELLOW_BLUE: f32 = 0.45;

/// The colour a line is drawn in: yellow for what a party gives (a party member's kill, the party bonus).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Ink {
    White,
    Yellow,
}

/// One message line.
#[derive(Clone, Debug)]
pub struct Line {
    /// Grid line counted from the bottom one (0).
    pub slot: usize,
    pub ink: Ink,
    /// 1 at full strength, falling as the line fades.
    pub alpha: f32,
    /// The area's left edge cuts the line: its first letters are missing.
    pub cut: bool,
    /// Its letters at the bitmap scales ('?' for a shape the font does not know); None elsewhere (read `image`).
    pub text: Option<String>,
    /// The ink in font pixels, the table's rows (the bitmap scales only): what `examples/build_notice_font` learns from.
    pub mask: Option<Mask>,
    /// The ink as black on white, for OCR (at the bitmap scales too, for letters the font does not know).
    pub image: GrayImage,
}

/// The messages' area for a client `bounds` whose status bar's top is at `bar_top`, at UI scale `scale`.
pub fn area(bounds: Rect, bar_top: i32, scale: f32) -> Rect {
    let (w, h) = ((AREA.0 * scale).round() as i32, (AREA.1 * scale).round() as i32);
    let (w, h) = (w.min(bounds.w), h.min(bar_top - bounds.y).max(0));
    Rect::new(bounds.right() - w, bar_top - h, w, h)
}

fn red_green(p: [u8; 3]) -> i32 {
    i32::from(p[0].min(p[1]))
}

/// What the pixels of the area say: the lift of each pixel over the one `step` down and right.
struct Lifts<'a> {
    image: &'a RgbImage,
    step: usize,
}

impl Lifts<'_> {
    fn at(&self, x: usize, y: usize) -> Option<(i32, i32)> {
        let (sx, sy) = (x + self.step, y + self.step);
        if sx >= self.image.width || sy >= self.image.height {
            return None;
        }
        let (p, s) = (self.image.pixel(x, y), self.image.pixel(sx, sy));
        Some((red_green(p) - red_green(s), i32::from(p[2]) - i32::from(s[2])))
    }

    fn seed(&self, x: usize, y: usize) -> bool {
        let p = self.image.pixel(x, y);
        (i32::from(p[0]) - i32::from(p[1])).abs() <= MAX_RED_GREEN
            && self.at(x, y).is_some_and(|(lift, _)| lift >= SEED_LIFT)
    }
}

/// Every message line in `image` (the `area` as captured) at UI scale `scale`; `block` is frame pixels per font pixel
/// when the UI is drawn in the bitmap font (1 at Ideal Ratio, 2 at its 1440p double), else None. Lines off the grid
/// (the stack moving) are left out.
pub fn lines(image: &RgbImage, scale: f32, block: Option<usize>) -> Vec<Line> {
    let step = block.unwrap_or(1);
    let lifts = Lifts { image, step };
    let (w, h) = (image.width, image.height);
    let mut seeds = vec![false; w * h];
    for y in 0..h {
        for x in 0..w {
            seeds[y * w + x] = lifts.seed(x, y);
        }
    }
    let (pitch, bottom) = match block {
        Some(b) => ((BITMAP_PITCH * b) as f32, h as f32 - (BITMAP_GAP * b) as f32),
        None => (PITCH * scale, h as f32 - BOTTOM_GAP * scale),
    };
    let cap = match block {
        Some(b) => CAP_ROWS * b,
        None => (pitch * CAP_ROWS as f32 / BITMAP_PITCH as f32).round() as usize,
    };
    // Every line of the grid that holds text: two lines close together could read as one band of ink.
    let mut out = Vec::new();
    for slot in 0..MAX_LINES {
        let top = bottom - slot as f32 * pitch;
        if top < 0.0 {
            break;
        }
        let top = top.round() as usize;
        let count: usize =
            (top..(top + cap).min(h)).map(|y| seeds[y * w..(y + 1) * w].iter().filter(|&&s| s).count()).sum();
        if count < MIN_LINE_SEEDS * step * step {
            continue;
        }
        // A line read with no letter at all is the field's edge, not a message.
        if let Some(line) = line(&lifts, &seeds, top, cap, block)
            && line.text.as_ref().is_none_or(|t| t.chars().any(char::is_alphanumeric))
        {
            out.push(Line { slot, ..line });
        }
    }
    out
}

/// The line whose capitals start at row `top` and are `cap` rows tall.
fn line(lifts: &Lifts<'_>, seeds: &[bool], top: usize, cap: usize, block: Option<usize>) -> Option<Line> {
    let image = lifts.image;
    let (w, h) = (image.width, image.height);
    let b = block.unwrap_or(1);
    // Down to the descenders' tips (two font pixels under the capitals).
    let rows = top..(top + cap + 2 * b).min(h);
    let (from, to) = words(seeds, w, top..(top + cap).min(h), b)?;
    let (mut rg_lift, mut blue_lift) = (Vec::new(), Vec::new());
    let mut colours: [Vec<i32>; 3] = Default::default();
    for y in top..(top + cap).min(h) {
        for x in from..to {
            if seeds[y * w + x]
                && let Some((lift, blue)) = lifts.at(x, y)
            {
                rg_lift.push(lift);
                blue_lift.push(blue);
                for (c, values) in colours.iter_mut().enumerate() {
                    values.push(i32::from(image.pixel(x, y)[c]));
                }
            }
        }
    }
    if rg_lift.is_empty() {
        return None;
    }
    let lift = median(&mut rg_lift);
    let ink = if (median(&mut blue_lift) as f32) < lift as f32 * YELLOW_BLUE { Ink::Yellow } else { Ink::White };
    let colour = colours.map(|mut values| median(&mut values));
    // A stroke running down and right covers its own shadow: such a pixel is ink when it is the colour of the ink
    // under it (a light field beside the text is a few levels off it, the text's own pixels the same).
    let alpha = (lift as f32 / FULL_LIFT).min(1.0);
    let tolerance = MIN_DIAGONAL_DIFF + ((1.0 - alpha) * FADED_DIAGONAL_DIFF) as i32;
    // Red and green only: yellow ink's blue is the field's, a few levels of it showing through.
    let close = |p: [u8; 3], q: [i32; 3], tolerance: i32| (0..2).all(|c| (i32::from(p[c]) - q[c]).abs() <= tolerance);
    // The game clips the shadow under the descenders' last row: there, ink is the line's colour, touching ink above.
    let last = rows.end.saturating_sub(b).max(rows.start);
    let mut on = vec![false; w * rows.len()];
    for y in rows.clone().rev() {
        for x in (from..to).rev() {
            let at = (y - rows.start) * w + x;
            if y >= last {
                on[at] = close(image.pixel(x, y), colour, tolerance + LAST_ROW_DIFF);
                continue;
            }
            let (dx, dy) = (x + b, y + b);
            let follows = dy < rows.end && dx < w && on[(dy - rows.start) * w + dx] && {
                let q = image.pixel(dx, dy).map(i32::from);
                close(image.pixel(x, y), q, tolerance)
            };
            on[at] = seeds[y * w + x] || follows;
        }
    }
    // ...in runs along that row, one of whose pixels touches ink above ('g' ends in a bar under its hook).
    for y in last..rows.end {
        let row = (y - rows.start) * w;
        let mut x = 0;
        while x < w {
            if !on[row + x] {
                x += 1;
                continue;
            }
            let start = x;
            while x < w && on[row + x] {
                x += 1;
            }
            let above = y > rows.start + b
                && (start.saturating_sub(b)..(x + b).min(w)).any(|ax| on[(last - b - rows.start) * w + ax]);
            if !above {
                on[row + start..row + x].fill(false);
            }
        }
    }
    let height = rows.len();
    let inked: Vec<usize> = (0..w).filter(|&x| (0..height).any(|y| on[y * w + x])).collect();
    let (&left, &right) = (inked.first()?, inked.last()?);
    let cut = left < CUT_MARGIN * b;
    let mut gray = GrayImage { width: right + 1 - left, height, data: vec![255; (right + 1 - left) * height] };
    for y in 0..height {
        for x in left..=right {
            if on[y * w + x] {
                gray.data[y * gray.width + x - left] = 0;
            }
        }
    }
    let mask = block.map(|b| font_mask(&on, w, height, left, right, b));
    let text = mask.as_ref().map(read);
    Some(Line { slot: 0, ink, alpha, cut, text, mask, image: gray })
}

/// The columns of the message among the seeds of `rows`: runs of inked columns joined across gaps narrower than
/// `WORD_GAP` font pixels, the one reaching furthest right (messages are right-aligned; specks of the field beside
/// them would be read as letters and would colour the line).
fn words(seeds: &[bool], w: usize, rows: std::ops::Range<usize>, b: usize) -> Option<(usize, usize)> {
    let inked: Vec<bool> = (0..w).map(|x| rows.clone().any(|y| seeds[y * w + x])).collect();
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for x in (0..w).filter(|&x| inked[x]) {
        match runs.last_mut() {
            Some((_, end)) if x - *end <= WORD_GAP * b => *end = x + 1,
            _ => runs.push((x, x + 1)),
        }
    }
    let (from, to) = runs.into_iter().rfind(|(a, z)| z - a >= MIN_WORD * b)?;
    // A stroke's first pixels (down and right of nothing) are no seeds: room for them on the left.
    Some((from.saturating_sub(2 * b), (to + b).min(w)))
}

/// The line's ink in font pixels, capitals from the table's row 2 (the line's first row) down to its descenders.
fn font_mask(on: &[bool], w: usize, height: usize, left: usize, right: usize, b: usize) -> Mask {
    let (mw, mh) = ((right + 1 - left).div_ceil(b), BASELINE_ROW + 4);
    let mut mask = Mask::new(mw, mh);
    let first = BASELINE_ROW + 1 - CAP_ROWS;
    for my in first..mh {
        for mx in 0..mw {
            let (x, y) = (left + mx * b, (my - first) * b);
            if y < height && x < w && on[y * w + x] {
                mask.set(mx, my, true);
            }
        }
    }
    mask
}

fn median(values: &mut [i32]) -> i32 {
    values.sort_unstable();
    values[values.len() / 2]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vision::notice_font::draw;

    const WHITE: [u8; 3] = [255, 255, 255];
    const YELLOW: [u8; 3] = [255, 255, 0];

    /// A field like the captures' (warm rock, light clouds), with message lines on the grid from the bottom.
    fn area_with(lines: &[(&str, [u8; 3])], block: usize) -> RgbImage {
        let (w, h) = (486 * block, 243 * block);
        let mut image = RgbImage::filled(w, h, [221, 164, 109]);
        for y in 0..h / 3 {
            for x in 0..w {
                image.set_pixel(x, y, [226, 226, 230]);
            }
        }
        for (i, (text, colour)) in lines.iter().rev().enumerate() {
            let top = h - (BITMAP_GAP + i * BITMAP_PITCH) * block;
            draw(&mut image, text, w - 5 * block, top, *colour, block);
        }
        image
    }

    #[test]
    fn lines_are_read_bottom_up_with_their_colour() {
        for block in [1, 2] {
            let image = area_with(
                &[
                    ("You have gained mesos (+24)", WHITE),
                    ("You received EXP (+8)", YELLOW),
                    ("Bonus EXP for PARTY (+1)", YELLOW),
                    ("You received EXP (+25)", WHITE),
                ],
                block,
            );
            let found = lines(&image, 0.64 * block as f32, Some(block));
            let read: Vec<(usize, Option<&str>, Ink)> =
                found.iter().map(|l| (l.slot, l.text.as_deref(), l.ink)).collect();
            assert_eq!(
                read,
                [
                    (0, Some("You received EXP (+25)"), Ink::White),
                    (1, Some("Bonus EXP for PARTY (+1)"), Ink::Yellow),
                    (2, Some("You received EXP (+8)"), Ink::Yellow),
                    (3, Some("You have gained mesos (+24)"), Ink::White),
                ],
                "block {block}"
            );
            assert!(found.iter().all(|l| l.alpha > 0.9 && !l.cut));
        }
    }

    #[test]
    fn a_line_over_white_clouds_is_found_by_its_shadow() {
        let mut image = RgbImage::filled(486, 243, [235, 235, 238]);
        draw(&mut image, "Tree Branch x1 earned. (Etc)", 480, 149, WHITE, 1);
        let found = lines(&image, 0.64, Some(1));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].text.as_deref(), Some("Tree Branch x1 earned. (Etc)"));
    }

    #[test]
    fn a_line_the_area_cuts_says_so() {
        let mut image = RgbImage::filled(120, 243, [60, 80, 120]);
        draw(&mut image, "Tree Branch x1 earned. (Etc)", 118, 149, WHITE, 1);
        let found = lines(&image, 0.64, Some(1));
        assert!(found[0].cut);
        assert!(found[0].text.as_deref().is_some_and(|t| t.ends_with("x1 earned. (Etc)")));
    }

    #[test]
    fn the_area_is_the_clients_corner_over_the_bar() {
        let area = area(Rect::new(0, 0, 1920, 1200), 1132, 0.64);
        assert_eq!(area, Rect::new(1434, 889, 486, 243));
    }
}
