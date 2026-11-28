//! Item buffs ending (pure): the buff icons at the game's top right, searched for the items the player picked (a
//! Warrior Potion, a Speed Potion...), by their icons in colour like the quickslots' (`vision::item_icon`). A buff
//! seen on two looks and then missing from two in a row has ended: the platform plays a short sound.
//!
//! Not checked on a real capture yet: where the game draws its buff icons and at what size is a guess (the item's own
//! icon at the UI's scale, in the client's top-right corner); `--debug` saves the area for when it can be.

use std::collections::HashMap;

use crate::geometry::Rect;
use crate::image::RgbImage;
use crate::vision::item_icon::{Found, IconSet};

/// The items whose buffs the settings window offers (names as the item list spells them).
pub const OFFERED: [&str; 5] = ["Warrior Potion", "Magic Potion", "Sniper Potion", "Dexterity Potion", "Speed Potion"];
/// The buff icons' corner at UI scale 1: this wide from the client's right edge, this tall from its top.
const AREA: (f32, f32) = (700.0, 90.0);
/// Looks at the corner this often (a search for each picked icon costs a few milliseconds).
const POLL_S: f64 = 1.0;
/// Looks in a row an icon must be seen in to count as on, and missing from to count as ended.
const SEEN: u32 = 2;
const MISSED: u32 = 2;

/// The buffs' corner of a client `bounds` at UI scale `scale`.
pub fn area(bounds: Rect, scale: f32) -> Rect {
    let (w, h) = ((AREA.0 * scale).round() as i32, (AREA.1 * scale).round() as i32);
    let (w, h) = (w.min(bounds.w), h.min(bounds.h));
    Rect::new(bounds.right() - w, bounds.y, w, h)
}

/// A buff that ended: `seq` grows by one each time, so the platform chimes once for each.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BuffEnded {
    pub seq: u64,
    pub name: String,
    pub at: f64,
}

#[derive(Clone, Copy, Debug, Default)]
struct Presence {
    found: Option<Found>,
    hits: u32,
    misses: u32,
}

/// Follows the picked buffs' icons.
#[derive(Debug, Default)]
pub struct BuffWatcher {
    watched: Vec<String>,
    presence: HashMap<u32, Presence>,
    next: f64,
    ended: Option<BuffEnded>,
}

impl BuffWatcher {
    /// The items whose buffs to follow (by name, as the item list spells them).
    pub fn set_watched(&mut self, names: &[String]) {
        if self.watched != names {
            self.watched = names.to_vec();
            self.presence.clear();
        }
    }

    pub fn is_idle(&self) -> bool {
        self.watched.is_empty()
    }

    /// The last buff that ended.
    pub fn ended(&self) -> Option<&BuffEnded> {
        self.ended.as_ref()
    }

    pub fn due(&self, now: f64) -> bool {
        !self.watched.is_empty() && now >= self.next
    }

    /// Look at `image` (the corner `area` gives) at icon scale `k`.
    pub fn look(&mut self, image: &RgbImage, icons: &mut IconSet, k: f32, now: f64) {
        self.next = now + POLL_S;
        let whole = Rect::new(0, 0, image.width as i32, image.height as i32);
        for name in self.watched.clone() {
            let Some(id) = icons.id_of(&name) else { continue };
            let entry = self.presence.entry(id).or_default();
            // Where it was is checked first: a whole search of the corner costs far more.
            let kept = entry.found.filter(|f| icons.still_there(image, *f, k));
            let found = kept.or_else(|| icons.locate(image, whole, k, id));
            match found {
                Some(found) => {
                    entry.found = Some(found);
                    entry.hits += 1;
                    entry.misses = 0;
                }
                None => {
                    entry.found = None;
                    entry.misses += 1;
                    if entry.hits >= SEEN && entry.misses >= MISSED {
                        let seq = self.ended.as_ref().map_or(1, |e| e.seq + 1);
                        self.ended = Some(BuffEnded { seq, name: name.clone(), at: now });
                        entry.hits = 0;
                    }
                    if entry.misses >= MISSED {
                        entry.hits = 0;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::encode_png;

    fn icon(rgb: [u8; 3]) -> Vec<u8> {
        let mut image = RgbImage::filled(12, 12, rgb);
        for i in 0..12 {
            image.set_pixel(i, 11 - i, [250, 250, 250]);
        }
        encode_png(&image)
    }

    fn corner(with: Option<[u8; 3]>) -> RgbImage {
        let mut image = RgbImage::filled(120, 30, [40, 60, 90]);
        if let Some(rgb) = with {
            for y in 0..12 {
                for x in 0..12 {
                    image.set_pixel(90 + x, 4 + y, if x == 11 - y { [250, 250, 250] } else { rgb });
                }
            }
        }
        image
    }

    #[test]
    fn a_buff_seen_and_then_gone_ends_once() {
        let mut icons = IconSet::default();
        icons.add_png(2_002_000, "Warrior Potion", &icon([200, 40, 40]));
        icons.add_png(2_002_004, "Speed Potion", &icon([40, 200, 40]));
        let mut buffs = BuffWatcher::default();
        buffs.set_watched(&["Warrior Potion".to_string()]);
        let on = corner(Some([200, 40, 40]));
        let off = corner(None);
        let mut t = 0.0;
        for image in [&on, &on, &off] {
            buffs.look(image, &mut icons, 1.0, t);
            t += 1.0;
        }
        assert!(buffs.ended().is_none(), "one look without it: covered, maybe");
        buffs.look(&off, &mut icons, 1.0, t);
        assert_eq!(buffs.ended().map(|e| (e.seq, e.name.as_str())), Some((1, "Warrior Potion")));
        buffs.look(&off, &mut icons, 1.0, t + 1.0);
        assert_eq!(buffs.ended().map(|e| e.seq), Some(1), "once");
        // Another buff's icon is not this one.
        buffs.look(&corner(Some([40, 200, 40])), &mut icons, 1.0, t + 2.0);
        buffs.look(&corner(Some([40, 200, 40])), &mut icons, 1.0, t + 3.0);
        assert_eq!(buffs.ended().map(|e| e.seq), Some(1));
    }

    #[test]
    fn the_corner_is_the_clients_top_right() {
        assert_eq!(area(Rect::new(0, 0, 1920, 1080), 1.0), Rect::new(1220, 0, 700, 90));
    }
}
