//! The slots of the player's own windows: empty or an item, by icon or a learnt fingerprint, with its count; the
//! visible page of a grid; which inventory tab is open (pure).

use super::{Area, FoundWindow, Grid, area_in, crop};
use crate::character::inventory::{Page, Slot};
use crate::geometry::Rect;
use crate::image::{RgbImage, luma};
use crate::vision::item_icon::IconSet;
use crate::vision::quickslot::CountFont;

/// A slot whose pixels vary less than this (luma standard deviation) holds nothing.
const EMPTY_SPREAD: f32 = 6.0;
/// The count digits and icons are drawn at the UI scale x this against their 1x art (the status bar is 800 px at
/// 1:1 and 1250 at UI scale 1).
const ART_PER_UI: f32 = 1250.0 / 800.0;

/// A fingerprint of a slot's picture: 4x4 blocks' mean colour, 4 bits a channel, hashed. Two reads of the same
/// icon at the same scale give the same key (the count, drawn in the bottom-left, is left out).
pub fn icon_key(frame: &RgbImage, r: Rect) -> Option<u64> {
    let image = crop(frame, r)?;
    let (w, h) = (image.width, image.height * 2 / 3);
    if w < 4 || h < 4 {
        return None;
    }
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for by in 0..4 {
        for bx in 0..4 {
            let mut sum = [0u32; 3];
            let mut n = 0u32;
            for y in by * h / 4..(by + 1) * h / 4 {
                for x in bx * w / 4..(bx + 1) * w / 4 {
                    let p = image.pixel(x, y);
                    for c in 0..3 {
                        sum[c] += u32::from(p[c]);
                    }
                    n += 1;
                }
            }
            for s in sum {
                hash ^= u64::from(s / n.max(1) / 16);
                hash = hash.wrapping_mul(0x100_0000_01b3);
            }
        }
    }
    Some(hash)
}

fn is_empty_slot(frame: &RgbImage, r: Rect) -> bool {
    let Some(image) = crop(frame, r) else { return true };
    let lum: Vec<f32> = image.data.as_chunks::<3>().0.iter().map(|p| f32::from(luma(p[0], p[1], p[2]))).collect();
    let mean = lum.iter().sum::<f32>() / lum.len().max(1) as f32;
    let var = lum.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / lum.len().max(1) as f32;
    var.sqrt() < EMPTY_SPREAD
}

/// One slot: empty, an item told by its icon, or an unknown icon's fingerprint; with its count.
pub fn read_slot(
    frame: &RgbImage,
    r: Rect,
    scale: f32,
    icons: &mut IconSet,
    learnt: &dyn Fn(u64) -> Option<u32>,
) -> Slot {
    if is_empty_slot(frame, r) {
        return Slot::Empty;
    }
    let k = scale * ART_PER_UI;
    let count = CountFont::new(k).read(frame, r);
    if let Some(found) = icons.identify(frame, r, k) {
        return Slot::Item { id: found.id, count };
    }
    match icon_key(frame, r) {
        Some(key) => match learnt(key) {
            Some(id) => Slot::Item { id, count },
            None => Slot::Unknown { key, count },
        },
        None => Slot::Empty,
    }
}

/// The visible page of a grid window.
pub fn read_grid(
    frame: &RgbImage,
    found: &FoundWindow,
    grid: &Grid,
    scale: f32,
    icons: &mut IconSet,
    learnt: &dyn Fn(u64) -> Option<u32>,
) -> Page {
    (0..grid.rows)
        .map(|row| {
            (0..grid.cols)
                .map(|col| {
                    let at = (
                        grid.origin.0 + col as i32 * grid.pitch.0,
                        grid.origin.1 + row as i32 * grid.pitch.1,
                        grid.cell.0,
                        grid.cell.1,
                    );
                    read_slot(frame, area_in(found, at), scale, icons, learnt)
                })
                .collect()
        })
        .collect()
}

/// Which tab is open: the one tab whose mean brightness stands apart from the others' (the game draws the open tab
/// lighter). None when none stands clearly apart.
pub fn open_tab(frame: &RgbImage, found: &FoundWindow, tabs: &[Area]) -> Option<usize> {
    let means: Vec<f32> = tabs
        .iter()
        .map(|&t| {
            crop(frame, area_in(found, t)).map_or(0.0, |img| {
                let l: u32 = img.data.as_chunks::<3>().0.iter().map(|p| u32::from(luma(p[0], p[1], p[2]))).sum();
                l as f32 / (img.width * img.height).max(1) as f32
            })
        })
        .collect();
    let mut sorted = means.clone();
    sorted.sort_by(f32::total_cmp);
    let median = *sorted.get(sorted.len() / 2)?;
    let (index, far) =
        means.iter().enumerate().map(|(i, m)| (i, (m - median).abs())).max_by(|a, b| a.1.total_cmp(&b.1))?;
    // The rest must be alike among themselves: a clear odd one out.
    let rest =
        means.iter().enumerate().filter(|(i, _)| *i != index).map(|(_, m)| (m - median).abs()).fold(0.0, f32::max);
    (far >= TAB_CONTRAST && rest * 3.0 <= far).then_some(index)
}

/// The open tab's brightness stands this far from the others'.
const TAB_CONTRAST: f32 = 12.0;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vision::char_window::WindowKind;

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

    #[test]
    fn empty_slots_and_icon_keys() {
        let mut frame = panel(64, 32);
        assert!(is_empty_slot(&frame, Rect::new(0, 0, 32, 32)));
        paint(&mut frame, (36, 4, 20, 14), [200, 40, 40]);
        paint(&mut frame, (40, 8, 6, 6), [40, 40, 200]);
        let r = Rect::new(32, 0, 32, 32);
        assert!(!is_empty_slot(&frame, r));
        let key = icon_key(&frame, r).unwrap();
        // The count's corner does not change the key.
        paint(&mut frame, (34, 26, 8, 5), [255, 255, 255]);
        assert_eq!(icon_key(&frame, r), Some(key));
        let mut icons = IconSet::default();
        let slot = read_slot(&frame, r, 0.64, &mut icons, &|k| (k == key).then_some(2000000));
        assert!(matches!(slot, Slot::Item { id: 2000000, .. }));
        assert!(matches!(read_slot(&frame, r, 0.64, &mut icons, &|_| None), Slot::Unknown { .. }));
    }

    #[test]
    fn the_open_tab_is_the_one_that_stands_out() {
        let mut frame = panel(200, 40);
        let found = FoundWindow { kind: WindowKind::Inventory, rect: Rect::new(0, 0, 200, 40), factor: 1.0, spec: 0 };
        let tabs: Vec<Area> = (0..5).map(|i| (i * 40, 0, 38, 12)).collect();
        for i in 0..5 {
            paint(&mut frame, (i * 40, 0, 38, 12), [150, 160, 180]);
        }
        assert_eq!(open_tab(&frame, &found, &tabs), None);
        paint(&mut frame, (80, 0, 38, 12), [230, 235, 240]);
        assert_eq!(open_tab(&frame, &found, &tabs), Some(2));
    }
}
