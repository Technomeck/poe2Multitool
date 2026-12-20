//! Essence stash tab: what is the biggest tier you own of every essence worth?
//!
//! The tab has a fixed layout: one row per essence (Lesser, normal, Greater, Perfect) and six special
//! essences in the middle. Slots you own show the bright icon, all others the same icon heavily dimmed.
//! Comparing every slot with its official icon therefore tells both that the tab is open (even the dimmed
//! icons match) and which slots are filled (the contrast), without relying on the tab's name.

use crate::capture::Image;
use crate::economy::{EconomyData, PriceEntry};
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

/// Geometry measured on a 1920x1080 screenshot (all values scale with the game height).
const REF_H: f32 = 1080.0;
const ROW_Y: f32 = 170.5;
const ROW_STEP: f32 = 60.75;
const LEFT_X: [f32; 4] = [71.0, 125.5, 179.0, 236.5];
const RIGHT_X: [f32; 4] = [431.0, 485.5, 539.0, 596.5];
const MIDDLE_X: [f32; 2] = [307.5, 361.5];
const MIDDLE_FIRST_ROW: usize = 7;
/// Size of the drawn icon and of the slot around it.
const ICON: f32 = 48.0;
pub const SLOT: f32 = 52.0;

const TIERS: [&str; 4] = ["Lesser Essence of ", "Essence of ", "Greater Essence of ", "Perfect Essence of "];
const LEFT: [&str; 10] = ["the Body", "the Mind", "Enhancement", "Flames", "Insulation", "Ice", "Thawing", "Electricity", "Grounding", "Ruin"];
const RIGHT: [&str; 9] = ["Command", "Abrasion", "Sorcery", "Haste", "Alacrity", "Seeking", "Battle", "the Infinite", "Opulence"];
const MIDDLE: [[&str; 2]; 3] = [["Hysteria", "Horror"], ["Delirium", "Insanity"], ["the Abyss", "the Breach"]];

/// Icons are compared at this resolution.
const N: u32 = 24;
/// Average correlation of all slots with their icons: ~0.8 on the essence tab, ~0 anywhere else.
const MIN_MATCH: f32 = 0.6;
/// Contrast compared with the original icon: ~0.2 for dimmed slots, ~1 for owned ones.
const MIN_CONTRAST: f32 = 0.5;
/// Fewer pieces than this traded: the price is only a rough guess.
const THIN_MARKET: f64 = 20.0;

#[derive(Clone, Debug)]
pub struct EssenceCell {
    pub name: String,
    pub item: Option<PriceEntry>,
    /// centre of the slot in screen pixels
    pub x: i32,
    pub y: i32,
}

impl EssenceCell {
    /// Hardly traded, so the price can be far off.
    pub fn rough(&self) -> bool {
        self.item.as_ref().is_some_and(|i| i.div > 0.0 && i.volume / i.div < THIN_MARKET)
    }
}

#[derive(Clone, Debug)]
pub struct EssenceScan {
    /// the biggest owned tier of every essence + owned special essences
    pub cells: Vec<EssenceCell>,
    /// slot size in screen pixels
    pub slot: f32,
    /// one line per slot (for the --test-scan report)
    pub debug_lines: Vec<String>,
}

struct Slot {
    name: String,
    x: f32,
    y: f32,
}

/// All slots, grouped by essence, lowest tier first (reference coordinates).
fn layout() -> Vec<Vec<Slot>> {
    let y = |row: usize| ROW_Y + ROW_STEP * row as f32;
    let mut groups = Vec::new();
    for (kinds, xs) in [(&LEFT[..], LEFT_X), (&RIGHT[..], RIGHT_X)] {
        for (row, kind) in kinds.iter().enumerate() {
            groups.push(TIERS.iter().zip(xs).map(|(tier, x)| Slot { name: format!("{tier}{kind}"), x, y: y(row) }).collect());
        }
    }
    for (row, pair) in MIDDLE.iter().enumerate() {
        for (kind, x) in pair.iter().zip(MIDDLE_X) {
            groups.push(vec![Slot { name: format!("Essence of {kind}"), x, y: y(MIDDLE_FIRST_ROW + row) }]);
        }
    }
    groups
}

/// Essence icons by name (downloaded once, then from the disk cache).
fn load_icons(eco: &EconomyData) -> HashMap<String, image::RgbaImage> {
    let items: Vec<&PriceEntry> = eco.in_category("Essences").collect();
    let next = AtomicUsize::new(0);
    let icons = Mutex::new(HashMap::new());
    std::thread::scope(|s| {
        for _ in 0..6 {
            s.spawn(|| {
                while let Some(e) = items.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let Some(img) = crate::icons::icon_bytes(&e.icon).and_then(|b| image::load_from_memory(&b).ok()) else { continue };
                    let small = image::imageops::resize(&img.to_rgba8(), N, N, image::imageops::FilterType::Triangle);
                    icons.lock().unwrap().insert(e.name.clone(), small);
                }
            });
        }
    });
    icons.into_inner().unwrap()
}

/// How well the slot around (cx, cy) shows this icon: (correlation -1..1, contrast relative to the icon).
pub fn compare(img: &Image, icon: &image::RgbaImage, cx: f32, cy: f32, size: f32) -> (f32, f32) {
    let (mut n, mut sa, mut sb, mut saa, mut sbb, mut sab) = (0f64, 0f64, 0f64, 0f64, 0f64, 0f64);
    for (x, y, p) in icon.enumerate_pixels() {
        if p.0[3] < 140 {
            continue;
        }
        let px = cx - size / 2.0 + (x as f32 + 0.5) * size / N as f32;
        let py = cy - size / 2.0 + (y as f32 + 0.5) * size / N as f32;
        if px < 0.0 || py < 0.0 || px >= img.w as f32 || py >= img.h as f32 {
            return (0.0, 0.0);
        }
        let i = ((py as u32 * img.w + px as u32) * 4) as usize;
        for c in 0..3 {
            let (a, b) = (p.0[c] as f64, img.bgra[i + 2 - c] as f64);
            n += 1.0;
            sa += a;
            sb += b;
            saa += a * a;
            sbb += b * b;
            sab += a * b;
        }
    }
    if n == 0.0 {
        return (0.0, 0.0);
    }
    let (va, vb, cov) = (saa - sa * sa / n, sbb - sb * sb / n, sab - sa * sb / n);
    if va < 1.0 || vb < 1.0 {
        return (0.0, 0.0);
    }
    ((cov / (va * vb).sqrt()) as f32, (cov / va) as f32)
}

/// Owned slots have a blue background (visible in the corners, next to the icon).
fn blue_background(img: &Image, cx: f32, cy: f32, s: f32) -> bool {
    let (mut red, mut blue) = (0i32, 0i32);
    let corners = [(18.0, -19.0), (19.0, 18.0), (-19.0, 19.0), (17.0, -19.0), (19.0, -17.0)];
    for (dx, dy) in corners {
        let (x, y) = ((cx + dx * s) as u32, (cy + dy * s) as u32);
        if x >= img.w || y >= img.h {
            return false;
        }
        let i = ((y * img.w + x) * 4) as usize;
        blue += img.bgra[i] as i32;
        red += img.bgra[i + 2] as i32;
    }
    blue - red > 10 * corners.len() as i32
}

/// `img` = capture of the game client area, `origin` = its screen position.
pub fn scan(img: &Image, origin: (i32, i32), eco: &EconomyData) -> Result<EssenceScan, String> {
    let s = img.h as f32 / REF_H;
    let icons = load_icons(eco);
    if icons.is_empty() {
        return Err("Keine Essence-Icons verfügbar (Internetverbindung?)".into());
    }
    let mut debug_lines = Vec::new();
    let (mut sum, mut compared) = (0f32, 0f32);
    let mut cells = Vec::new();
    for group in layout() {
        let mut biggest = None;
        for slot in group {
            let (cx, cy) = (slot.x * s, slot.y * s);
            let blue = blue_background(img, cx, cy, s);
            let owned = match icons.get(&slot.name) {
                Some(icon) => {
                    let (fit, contrast) = compare(img, icon, cx, cy, ICON * s);
                    sum += fit;
                    compared += 1.0;
                    debug_lines.push(format!("fit {fit:.2} contrast {contrast:.2} blue {blue:5} {}", slot.name));
                    contrast > MIN_CONTRAST
                }
                // not traded at all right now, so there is no icon to compare with
                None => {
                    debug_lines.push(format!("no icon, blue {blue:5} {}", slot.name));
                    blue
                }
            };
            if owned {
                biggest = Some(slot);
            }
        }
        if let Some(slot) = biggest {
            cells.push(EssenceCell {
                item: eco.find(&slot.name).cloned(),
                name: slot.name,
                x: origin.0 + (slot.x * s) as i32,
                y: origin.1 + (slot.y * s) as i32,
            });
        }
    }
    let fit = sum / f32::max(compared, 1.0);
    debug_lines.push(format!("average fit {fit:.2}"));
    log::info!("essence scan: average fit {fit:.2}, {} owned", cells.len());
    if fit < MIN_MATCH {
        return Err("Essence-Tab nicht gefunden – ist er in deiner Truhe geöffnet?".into());
    }
    if cells.is_empty() {
        return Err("In diesem Tab liegen keine Essences".into());
    }
    Ok(EssenceScan { cells, slot: SLOT * s, debug_lines })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_has_every_essence_once() {
        let groups = layout();
        assert_eq!(groups.len(), 25);
        let names: std::collections::HashSet<String> = groups.into_iter().flatten().map(|s| s.name).collect();
        assert_eq!(names.len(), 19 * 4 + 6);
        for n in ["Lesser Essence of the Body", "Essence of Ruin", "Perfect Essence of Opulence", "Essence of the Breach"] {
            assert!(names.contains(n), "{n}");
        }
    }

    /// Dimmed icons still correlate, but with far less contrast.
    #[test]
    fn tells_owned_from_dimmed() {
        let icon = image::RgbaImage::from_fn(N, N, |x, y| image::Rgba([(x * 10) as u8, (y * 10) as u8, ((x * y) % 200) as u8, 255]));
        let shot = |gain: f32| {
            let mut bgra = Vec::new();
            for y in 0..N {
                for x in 0..N {
                    let p = icon.get_pixel(x, y).0;
                    bgra.extend([p[2], p[1], p[0]].map(|v| (v as f32 * gain) as u8 + 5));
                    bgra.push(255);
                }
            }
            Image { w: N, h: N, bgra }
        };
        let c = N as f32 / 2.0;
        let (fit, contrast) = compare(&shot(0.9), &icon, c, c, N as f32);
        assert!(fit > 0.95 && contrast > MIN_CONTRAST, "{fit} {contrast}");
        let (fit, contrast) = compare(&shot(0.2), &icon, c, c, N as f32);
        assert!(fit > 0.95 && contrast < MIN_CONTRAST, "{fit} {contrast}");
    }
}
