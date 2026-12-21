//! Is the game panel that our price badges belong to still open?
//!
//! The game's panels are opaque and don't move, so their pixels stay the same while they are open. We
//! remember the panel when the badges appear and compare small tiles with the screen: tooltips, hover
//! effects or scrolling change some of them, closing the panel changes practically all.

use crate::capture::Image;

const TILE: u32 = 16;
/// Average difference per colour channel up to which a tile counts as unchanged.
const SAME: u32 = 6;
/// Brightness spread a tile needs: plain black also "matches" a dark game scene.
const MIN_SPREAD: u32 = 30;
/// The panel is open while at least this share of its tiles is unchanged. Real captures: 11 % and more
/// with completely different rewards in the list, at most 0.2 % without the panel.
const MIN_LEFT: f32 = 0.03;

pub struct Panel {
    img: Image,
    /// top left corners of the tiles worth comparing
    tiles: Vec<(u32, u32)>,
}

impl Panel {
    pub fn new(img: Image) -> Self {
        let mut tiles = Vec::new();
        for y in (0..(img.h / TILE) * TILE).step_by(TILE as usize) {
            for x in (0..(img.w / TILE) * TILE).step_by(TILE as usize) {
                let (mut lo, mut hi) = (u32::MAX, 0);
                for_tile(&img, x, y, |i| {
                    let lum = img.bgra[i] as u32 + img.bgra[i + 1] as u32 + img.bgra[i + 2] as u32;
                    lo = lo.min(lum);
                    hi = hi.max(lum);
                });
                if hi - lo >= MIN_SPREAD {
                    tiles.push((x, y));
                }
            }
        }
        Self { img, tiles }
    }

    /// Share of the tiles that still look the same (0..1).
    pub fn left(&self, now: &Image) -> f32 {
        if self.tiles.is_empty() || (now.w, now.h) != (self.img.w, self.img.h) {
            return 0.0;
        }
        let same = self.tiles.iter().filter(|&&(x, y)| {
            let mut diff = 0;
            for_tile(now, x, y, |i| {
                for c in i..i + 3 {
                    diff += now.bgra[c].abs_diff(self.img.bgra[c]) as u32;
                }
            });
            diff <= SAME * 3 * TILE * TILE
        });
        same.count() as f32 / self.tiles.len() as f32
    }

    pub fn is_open(&self, now: &Image) -> bool {
        self.left(now) >= MIN_LEFT
    }
}

/// The items below the badges: another tab or another page of the same tab shows other items there.
pub struct Items {
    img: Image,
    /// top left corner and size of the visible part of every item (above its badge)
    parts: Vec<(u32, u32, u32, u32)>,
}

/// Average difference per colour channel from which an item counts as changed (hovering lights it up a little).
const OTHER_ITEM: u32 = 14;
/// Share of the items that has to change; a tooltip covers some, but never the item under the mouse.
const MOST: f32 = 0.9;

impl Items {
    /// `cells` = centres of the slots in `img`, `s` = scale against 1080p.
    pub fn new(img: Image, cells: &[(i32, i32)], s: f32) -> Self {
        let px = |v: f32| (v * s) as i32;
        let parts = cells
            .iter()
            .map(|(x, y)| ((x - px(22.0)).max(0) as u32, (y - px(22.0)).max(0) as u32, px(44.0) as u32, px(28.0) as u32))
            .filter(|(x, y, w, h)| x + w <= img.w && y + h <= img.h)
            .collect();
        Self { img, parts }
    }

    pub fn replaced(&self, now: &Image) -> bool {
        if self.parts.is_empty() || (now.w, now.h) != (self.img.w, self.img.h) {
            return false;
        }
        let changed = self.parts.iter().filter(|&&(x, y, w, h)| {
            let mut diff = 0;
            for yy in y..y + h {
                let row = ((yy * now.w + x) * 4) as usize..((yy * now.w + x + w) * 4) as usize;
                diff += row.map(|i| now.bgra[i].abs_diff(self.img.bgra[i]) as u32).sum::<u32>();
            }
            diff > OTHER_ITEM * 3 * w * h
        });
        changed.count() as f32 >= MOST * self.parts.len() as f32
    }
}

/// Calls `f` with the byte offset of every pixel of a tile.
fn for_tile(img: &Image, x: u32, y: u32, mut f: impl FnMut(usize)) {
    for yy in y..y + TILE {
        for xx in x..x + TILE {
            f(((yy * img.w + xx) * 4) as usize);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Noise that depends on the seed, like a panel or a game scene.
    fn scene(seed: u32) -> Image {
        let (w, h) = (320, 320);
        let mut v = seed;
        let bgra = (0..w * h * 4)
            .map(|_| {
                v = v.wrapping_mul(1664525).wrapping_add(1013904223);
                (v >> 25) as u8
            })
            .collect();
        Image { w, h, bgra }
    }

    #[test]
    fn closed_panel_is_noticed() {
        let panel = Panel::new(scene(1));
        assert!(panel.is_open(&scene(1)));
        assert!(!panel.is_open(&scene(2)));
        assert!(!panel.is_open(&Image { w: 320, h: 320, bgra: vec![0; 320 * 320 * 4] }));
    }

    #[test]
    fn tooltip_over_the_panel_keeps_it_open() {
        let panel = Panel::new(scene(1));
        // a tooltip hides three quarters
        let mut now = scene(2);
        let quarter = now.bgra.len() / 4;
        now.bgra[..quarter].copy_from_slice(&scene(1).bgra[..quarter]);
        assert!(panel.is_open(&now));
    }
}
