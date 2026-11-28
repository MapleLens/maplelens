//! The gain messages' letters: the UI's bitmap font (`pixel_font`'s tables, with the '(', '+' and ')' only messages
//! use), read with a little give (pure).
//!
//! The messages are drawn over the moving field, and a pixel or two of a letter can be lost to it (the shadow test
//! misses a stroke's end over a light rock) or gained from it; an exact table lookup then reads '?' for the whole
//! letter, and on 1,475 captures at Ideal Ratio a third of the lines at full strength had one. Here a piece of ink
//! is the letter whose shape differs from it by the fewest pixels, when that is a few pixels at most and no other
//! letter is as close; a piece that is several letters drawn touching is cut where its parts are letters. The
//! messages' grammar (`training::pickups`) and two looks agreeing are what keep a wrong letter from counting.

use std::sync::OnceLock;

use super::Mask;
use super::pixel_font::{PixelFont, shop_small_font};
use crate::image::RgbImage;

type Column = u32;

/// The table's baseline row (`pixel_font`), and the capitals' first row.
pub const BASELINE_ROW: usize = 10;
pub const CAP_ROWS: usize = 9;
/// Blank font pixels between words; letters stand 1-2 apart.
const SPACE_GAP: usize = 3;
/// A letter may differ from its shape by one pixel, and one more for every `PIXELS_PER_MISS` of its ink.
const PIXELS_PER_MISS: u32 = 9;
/// Touching letters are cut into at most this many.
const MAX_JOINED: usize = 3;

/// The bitmap font with the shapes only the messages use (learnt from captures by `examples/build_notice_font`).
pub fn font() -> &'static PixelFont {
    static FONT: OnceLock<PixelFont> = OnceLock::new();
    FONT.get_or_init(|| {
        let mut font = shop_small_font();
        font.merge(&PixelFont::from_json(include_str!("../../assets/glyphs/notice_small.json")).unwrap_or_default());
        font
    })
}

/// The shapes of single letters, with how much ink each has.
fn shapes() -> &'static [(Vec<Column>, char, u32)] {
    static SHAPES: OnceLock<Vec<(Vec<Column>, char, u32)>> = OnceLock::new();
    SHAPES.get_or_init(|| {
        let mut out: Vec<(Vec<Column>, char, u32)> = font()
            .glyphs()
            .filter_map(|(columns, text)| {
                let mut chars = text.chars();
                let (c, None) = (chars.next()?, chars.next()) else { return None };
                Some((columns.to_vec(), c, columns.iter().map(|c| c.count_ones()).sum()))
            })
            .collect();
        out.sort_by(|a, b| (a.1, &a.0).cmp(&(b.1, &b.0)));
        out
    })
}

/// Pixels `piece` and `shape` differ by, the shape placed at its best offset (a lost end column makes the piece a
/// column narrower).
fn distance(piece: &[Column], shape: &[Column]) -> u32 {
    let (long, short) = if piece.len() >= shape.len() { (piece, shape) } else { (shape, piece) };
    let spare = long.len() - short.len();
    (0..=spare)
        .map(|offset| {
            let mut cost: u32 =
                long[..offset].iter().chain(&long[offset + short.len()..]).map(|c| c.count_ones()).sum();
            cost += short.iter().zip(&long[offset..]).map(|(a, b)| (a ^ b).count_ones()).sum::<u32>();
            cost
        })
        .min()
        .unwrap_or(u32::MAX)
}

/// The one letter `piece` is, and how far it is from its shape; None when no letter is close or two are as close.
fn letter(piece: &[Column]) -> Option<(char, u32)> {
    let mut best: Option<(char, u32)> = None;
    let mut tied = false;
    for (shape, c, ink) in shapes() {
        if shape.len().abs_diff(piece.len()) > 1 {
            continue;
        }
        let cost = distance(piece, shape);
        if cost > 1 + ink / PIXELS_PER_MISS {
            continue;
        }
        match best {
            Some((b, best_cost)) if cost == best_cost && b != *c => tied = true,
            Some((_, best_cost)) if cost >= best_cost => {}
            _ => {
                best = Some((*c, cost));
                tied = false;
            }
        }
    }
    best.filter(|_| !tied)
}

/// A piece as up to `joined` letters side by side, the cheapest way: (letters, total distance).
fn letters(piece: &[Column], joined: usize) -> Option<(String, u32)> {
    let mut best = letter(piece).map(|(c, cost)| (c.to_string(), cost));
    if joined < 2 || piece.len() < 4 {
        return best;
    }
    for split in 2..piece.len() - 1 {
        let Some((first, a)) = letter(&piece[..split]) else { continue };
        let Some((rest, b)) = letters(&piece[split..], joined - 1) else { continue };
        // A split costs a pixel: one letter that fits beats two that fit as well.
        let cost = a + b + 1;
        if best.as_ref().is_none_or(|(_, c)| cost < *c) {
            best = Some((format!("{first}{rest}"), cost));
        }
    }
    best
}

/// A line's mask (font pixels, the table's rows) as text, '?' for each piece no letters explain.
pub fn read(mask: &Mask) -> String {
    let column = |x: usize| (0..mask.height.min(32)).fold(0, |bits, y| bits | (Column::from(mask.get(x, y)) << y));
    let mut pieces: Vec<(usize, Vec<Column>)> = Vec::new();
    let (mut piece, mut gap) = (Vec::new(), 0);
    for x in 0..mask.width {
        match column(x) {
            0 if piece.is_empty() => gap += 1,
            0 => {
                pieces.push((gap, std::mem::take(&mut piece)));
                gap = 1;
            }
            bits => piece.push(bits),
        }
    }
    if !piece.is_empty() {
        pieces.push((gap, piece));
    }
    let mut text = String::new();
    for (gap, piece) in pieces {
        let spelt = letters(&piece, MAX_JOINED).map(|(s, _)| s);
        // A narrow '1' leaves a word-sized gap; numbers never hold spaces.
        let in_number = text.ends_with(|c: char| c.is_ascii_digit() || c == ',')
            && spelt.as_ref().is_some_and(|s| s.starts_with(|c: char| c.is_ascii_digit() || c == ','));
        if gap >= SPACE_GAP && !text.is_empty() && !in_number {
            text.push(' ');
        }
        text.push_str(spelt.as_deref().unwrap_or("?"));
    }
    text
}

/// Draw `text` in the bitmap font into `image`, ending at `right`, its capitals' top at `top`, in `colour` with the
/// game's shadow, as the game draws a message line (tests and examples: no capture of a message is committed).
pub fn draw(image: &mut RgbImage, text: &str, right: usize, top: usize, colour: [u8; 3], block: usize) {
    let shapes = font().shapes();
    let mut columns: Vec<Column> = Vec::new();
    for (i, word) in text.split(' ').enumerate() {
        if i > 0 {
            columns.extend([0, 0, 0]);
        }
        for (j, c) in word.chars().enumerate() {
            if j > 0 {
                columns.push(0);
            }
            if let Some(shape) = shapes.get(&c.to_string()) {
                columns.extend(shape);
            }
        }
    }
    let first = BASELINE_ROW + 1 - CAP_ROWS;
    // A line wider than the image starts left of it, as the area cuts a long one.
    let left = right as i64 - (columns.len() * block) as i64;
    let mut put = |fx: usize, fy: usize, rgb: [u8; 3]| {
        for dy in 0..block {
            for dx in 0..block {
                let (x, y) = (left + (fx * block + dx) as i64, top + (fy - first) * block + dy);
                if let Ok(x) = usize::try_from(x)
                    && x < image.width
                    && y < image.height
                {
                    image.set_pixel(x, y, rgb);
                }
            }
        }
    };
    let ink = |fx: usize, fy: usize| columns.get(fx).is_some_and(|c| c >> fy & 1 == 1);
    // The game clips the shadow under the descenders' last row.
    let last = BASELINE_ROW + 2;
    for (fx, column) in columns.iter().enumerate() {
        for fy in first..last {
            if column >> fy & 1 == 1 && !ink(fx + 1, fy + 1) {
                put(fx + 1, fy + 1, [0, 0, 0]);
            }
        }
    }
    for (fx, column) in columns.iter().enumerate() {
        for fy in first..=last {
            if column >> fy & 1 == 1 {
                put(fx, fy, colour);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `text` in the font's shapes, letters a column apart, words three.
    fn mask_of(text: &str) -> Mask {
        let shapes = font().shapes();
        let mut mask = Mask::new(400, BASELINE_ROW + 4);
        let mut x = 0;
        for c in text.chars() {
            if c == ' ' {
                x += 2;
                continue;
            }
            for column in &shapes[&c.to_string()] {
                for y in 0..mask.height {
                    mask.set(x, y, column >> y & 1 == 1);
                }
                x += 1;
            }
            x += 1;
        }
        mask
    }

    #[test]
    fn a_letter_a_pixel_off_still_reads() {
        let mut mask = mask_of("You received EXP (+25)");
        assert_eq!(read(&mask), "You received EXP (+25)");
        // Lose a pixel of the 'e' and of the '2'.
        let flips: Vec<(usize, usize)> = (0..mask.width).flat_map(|x| (0..14).map(move |y| (x, y))).collect();
        let lit: Vec<&(usize, usize)> = flips.iter().filter(|(x, y)| mask.get(*x, *y)).collect();
        let (x, y) = *lit[30];
        mask.set(x, y, false);
        assert_eq!(read(&mask), "You received EXP (+25)");
    }

    #[test]
    fn touching_letters_are_cut_apart() {
        let mut mask = mask_of("Leaf");
        // Close the gap between 'e' and 'a'.
        let gap = (0..mask.width).position(|x| x > 4 && (0..14).all(|y| !mask.get(x, y))).unwrap_or(0);
        let gap = (gap + 1..mask.width).position(|x| (0..14).all(|y| !mask.get(x, y))).map_or(0, |p| p + gap + 1);
        let fill = (0..14).find(|&y| mask.get(gap - 1, y)).unwrap_or(8);
        mask.set(gap, fill, true);
        assert_eq!(read(&mask), "Leaf");
    }
}
