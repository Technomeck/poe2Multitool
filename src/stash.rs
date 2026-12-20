//! Stash-Ninja: market value of everything stackable in an open stash tab (currency, fragments, runes,
//! omens, catalysts, …), without knowing the tab's layout.
//!
//! Items you own are drawn bright, empty slots only as a dark silhouette. So: find bright spots of
//! about an item's size, then compare each with the official icons of all stackable items (first
//! roughly against all of them, then exactly against the best few, at slightly different places
//! and sizes). The essence tab has its own, exact scan (`essences.rs`); this one is for all other tabs.

use crate::capture::Image;
use crate::economy::{EconomyData, PriceEntry};
use crate::essences::{EssenceCell, EssenceScan};
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

/// Geometry on a 1920x1080 screenshot (scales with the game height).
const REF_H: f32 = 1080.0;
/// The stash panel (left side of the screen), below the tab names.
const PANEL: [f32; 4] = [14.0, 128.0, 650.0, 880.0];
/// Bright-spot grid cell.
const CELL: f32 = 4.0;
/// Sizes an icon can be drawn at (special tabs and the normal grid).
const SIZES: [f32; 6] = [40.0, 44.0, 48.0, 52.0, 56.0, 60.0];
/// Categories with their own icons (uncut gems all look the same, uniques are not stackable).
const CATEGORIES: [&str; 13] =
    ["Currency", "Fragments", "Abyss", "Essences", "SoulCores", "Idols", "Runes", "Ritual", "Expedition", "Delirium", "Breach", "Verisium", "LineageSupportGems"];

/// Rough comparison resolution (all icons) and exact one (the best few).
const COARSE: usize = 12;
const FINE: u32 = 24;
const SHORTLIST: usize = 10;
/// Masked correlation needed for a match, and contrast compared with the icon (dimmed = empty slot).
/// Below SURE_FIT the icon must also fit clearly better than any other one (measured on 17 captures:
/// real matches from 0.68 with a lead of 0.05, wrong ones up to 0.69: a slot button of the breach tab).
/// The essence tab, where the weakest real matches were, has its own scan.
const MIN_FIT: f32 = 0.70;
const SURE_FIT: f32 = 0.74;
const MIN_LEAD: f32 = 0.04;
const MIN_CONTRAST: f32 = 0.5;

struct Icon {
    entry: PriceEntry,
    /// zero mean, unit length, icon drawn on a dark slot background (COARSE x COARSE x RGB)
    coarse: Vec<f32>,
    fine: image::RgbaImage,
}

/// The slot background the icons are drawn on (dark brown).
const SLOT_BG: [f32; 3] = [24.0, 21.0, 19.0];

fn normalise(v: &mut [f32]) -> bool {
    let mean = v.iter().sum::<f32>() / v.len() as f32;
    let mut len = 0.0;
    for x in v.iter_mut() {
        *x -= mean;
        len += *x * *x;
    }
    if len < 1.0 {
        return false;
    }
    let inv = 1.0 / len.sqrt();
    v.iter_mut().for_each(|x| *x *= inv);
    true
}

/// Decoded icons, kept while the prices stay the same (decoding ~600 icons takes a moment).
fn icons(eco: &EconomyData) -> std::sync::Arc<Vec<Icon>> {
    static CACHE: Mutex<Option<(String, std::sync::Arc<Vec<Icon>>)>> = Mutex::new(None);
    let key = format!("{}|{}", eco.league, eco.items.len());
    let mut cache = CACHE.lock().unwrap();
    if let Some((k, v)) = cache.as_ref() {
        if *k == key && !v.is_empty() {
            return v.clone();
        }
    }
    let v = std::sync::Arc::new(load_icons(eco));
    *cache = Some((key, v.clone()));
    v
}

fn load_icons(eco: &EconomyData) -> Vec<Icon> {
    let items: Vec<&PriceEntry> = CATEGORIES.iter().flat_map(|c| eco.in_category(c)).collect();
    let next = AtomicUsize::new(0);
    let out = Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..6 {
            s.spawn(|| {
                while let Some(e) = items.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let Some(img) = crate::icons::icon_bytes(&e.icon).and_then(|b| image::load_from_memory(&b).ok()) else { continue };
                    let rgba = img.to_rgba8();
                    let small = image::imageops::resize(&rgba, COARSE as u32, COARSE as u32, image::imageops::FilterType::Triangle);
                    let mut coarse = Vec::with_capacity(COARSE * COARSE * 3);
                    for p in small.pixels() {
                        let a = p.0[3] as f32 / 255.0;
                        for c in 0..3 {
                            coarse.push(p.0[c] as f32 * a + SLOT_BG[c] * (1.0 - a));
                        }
                    }
                    if !normalise(&mut coarse) {
                        continue;
                    }
                    let fine = image::imageops::resize(&rgba, FINE, FINE, image::imageops::FilterType::Triangle);
                    out.lock().unwrap().push(Icon { entry: (*e).clone(), coarse, fine });
                }
            });
        }
    });
    out.into_inner().unwrap()
}

/// Brightness of a pixel (max of R, G, B).
fn value(img: &Image, x: u32, y: u32) -> u8 {
    let i = ((y * img.w + x) * 4) as usize;
    img.bgra[i].max(img.bgra[i + 1]).max(img.bgra[i + 2])
}

/// Bright spots in the panel: (centre x, centre y, width, height) in pixels.
fn spots(img: &Image, s: f32) -> Vec<(f32, f32, f32, f32)> {
    let [x0, y0, x1, y1] = PANEL.map(|v| v * s);
    let (x0, y0) = (x0.max(0.0) as u32, y0.max(0.0) as u32);
    let (x1, y1) = ((x1 as u32).min(img.w), (y1 as u32).min(img.h));
    if x1 <= x0 + 8 || y1 <= y0 + 8 {
        return Vec::new();
    }
    let cell = (CELL * s).round().max(2.0) as u32;
    let (gw, gh) = ((x1 - x0) / cell, (y1 - y0) / cell);
    let mut on = vec![false; (gw * gh) as usize];
    for gy in 0..gh {
        for gx in 0..gw {
            let mut bright = 0;
            for y in 0..cell {
                for x in 0..cell {
                    if value(img, x0 + gx * cell + x, y0 + gy * cell + y) >= 105 {
                        bright += 1;
                    }
                }
            }
            on[(gy * gw + gx) as usize] = bright * 4 >= cell * cell;
        }
    }
    // join parts of one icon: grow by one cell, then label
    let mut grown = on.clone();
    for gy in 0..gh as i32 {
        for gx in 0..gw as i32 {
            if on[(gy * gw as i32 + gx) as usize] {
                for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                    let (nx, ny) = (gx + dx, gy + dy);
                    if nx >= 0 && ny >= 0 && nx < gw as i32 && ny < gh as i32 {
                        grown[(ny * gw as i32 + nx) as usize] = true;
                    }
                }
            }
        }
    }
    let mut seen = vec![false; grown.len()];
    let mut out = Vec::new();
    for start in 0..grown.len() {
        if !grown[start] || seen[start] {
            continue;
        }
        let (mut minx, mut miny, mut maxx, mut maxy) = (u32::MAX, u32::MAX, 0, 0);
        let mut stack = vec![start];
        seen[start] = true;
        while let Some(i) = stack.pop() {
            let (gx, gy) = (i as u32 % gw, i as u32 / gw);
            // the bounding box only counts really bright cells (not the grown border)
            if on[i] {
                minx = minx.min(gx);
                miny = miny.min(gy);
                maxx = maxx.max(gx);
                maxy = maxy.max(gy);
            }
            for (dx, dy) in [(-1i32, 0i32), (1, 0), (0, -1), (0, 1), (-1, -1), (1, 1), (-1, 1), (1, -1)] {
                let (nx, ny) = (gx as i32 + dx, gy as i32 + dy);
                if nx < 0 || ny < 0 || nx >= gw as i32 || ny >= gh as i32 {
                    continue;
                }
                let j = (ny as u32 * gw + nx as u32) as usize;
                if grown[j] && !seen[j] {
                    seen[j] = true;
                    stack.push(j);
                }
            }
        }
        if maxx < minx {
            continue;
        }
        let w = ((maxx - minx + 1) * cell) as f32;
        let h = ((maxy - miny + 1) * cell) as f32;
        let cx = x0 as f32 + (minx * cell) as f32 + w / 2.0;
        let cy = y0 as f32 + (miny * cell) as f32 + h / 2.0;
        out.push((cx, cy, w, h));
    }
    out
}

/// The square around (cx, cy) as a normalised COARSE x COARSE x RGB vector (box averages).
fn patch(img: &Image, cx: f32, cy: f32, size: f32) -> Option<Vec<f32>> {
    let step = size / COARSE as f32;
    let (left, top) = (cx - size / 2.0, cy - size / 2.0);
    if left < 0.0 || top < 0.0 || left + size >= img.w as f32 || top + size >= img.h as f32 {
        return None;
    }
    let mut v = Vec::with_capacity(COARSE * COARSE * 3);
    let n = (step.max(1.0) as u32).max(1);
    for gy in 0..COARSE {
        for gx in 0..COARSE {
            let (px, py) = ((left + gx as f32 * step) as u32, (top + gy as f32 * step) as u32);
            let mut sum = [0u32; 3];
            for y in 0..n {
                for x in 0..n {
                    let i = (((py + y) * img.w + px + x) * 4) as usize;
                    sum[0] += img.bgra[i + 2] as u32;
                    sum[1] += img.bgra[i + 1] as u32;
                    sum[2] += img.bgra[i] as u32;
                }
            }
            v.extend(sum.map(|c| c as f32 / (n * n) as f32));
        }
    }
    normalise(&mut v).then_some(v)
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

#[derive(Clone)]
struct Hit {
    icon: usize,
    x: f32,
    y: f32,
    size: f32,
    /// correlation minus a penalty for a different colour (icons of one kind often differ only in colour)
    fit: f32,
    contrast: f32,
    /// best fit of any other icon at this spot (a real match stands out)
    second: f32,
}

/// Like `essences::compare`, plus how different the average colours are (0 = same hue).
fn compare(img: &Image, icon: &image::RgbaImage, cx: f32, cy: f32, size: f32) -> (f32, f32, f32) {
    let (fit, contrast) = crate::essences::compare(img, icon, cx, cy, size);
    let (mut a, mut b) = ([0f32; 3], [0f32; 3]);
    let n = icon.width() as f32;
    for (x, y, p) in icon.enumerate_pixels() {
        if p.0[3] < 140 {
            continue;
        }
        let px = (cx - size / 2.0 + (x as f32 + 0.5) * size / n) as u32;
        let py = (cy - size / 2.0 + (y as f32 + 0.5) * size / n) as u32;
        if px >= img.w || py >= img.h {
            return (0.0, 0.0, 1.0);
        }
        let i = ((py * img.w + px) * 4) as usize;
        for c in 0..3 {
            a[c] += p.0[c] as f32;
            b[c] += img.bgra[i + 2 - c] as f32;
        }
    }
    let chroma = |v: [f32; 3]| {
        let sum = v.iter().sum::<f32>().max(1.0);
        v.map(|c| c / sum)
    };
    let (ca, cb) = (chroma(a), chroma(b));
    let diff = (0..3).map(|c| (ca[c] - cb[c]).abs()).sum::<f32>();
    (fit, contrast, diff)
}

/// Weight of the colour difference against the correlation.
const HUE_WEIGHT: f32 = 1.5;

/// Best icon for one bright spot, if any fits well enough.
fn identify(img: &Image, icons: &[Icon], spot: (f32, f32, f32, f32), s: f32) -> Option<Hit> {
    let (cx, cy, w, h) = spot;
    // rough: every icon, a few places and sizes around the spot
    let mut best: Vec<(f32, usize)> = Vec::new();
    let guess = w.max(h);
    let sizes: Vec<f32> = SIZES.iter().map(|v| v * s).filter(|z| *z >= guess * 0.8 && *z <= guess * 1.6 + 8.0 * s).collect();
    let sizes = if sizes.is_empty() { vec![48.0 * s] } else { sizes };
    let mut patches = Vec::new();
    for &size in &sizes {
        for dy in [-2.0f32, -1.0, 0.0, 1.0, 2.0] {
            for dx in [-2.0f32, -1.0, 0.0, 1.0, 2.0] {
                if let Some(p) = patch(img, cx + dx * 4.0 * s, cy + dy * 4.0 * s, size) {
                    patches.push(p);
                }
            }
        }
    }
    if patches.is_empty() {
        return None;
    }
    for (i, icon) in icons.iter().enumerate() {
        let score = patches.iter().map(|p| dot(p, &icon.coarse)).fold(f32::MIN, f32::max);
        best.push((score, i));
    }
    best.sort_by(|a, b| b.0.total_cmp(&a.0));
    // exact: the best few; from each size, walk to the place and size that fit best
    let mut per_icon: Vec<Hit> = Vec::new();
    for &(_, i) in best.iter().take(SHORTLIST) {
        let mut mine: Option<Hit> = None;
        for &size in &sizes {
            let h = climb(img, &icons[i].fine, i, cx, cy, size, s);
            if mine.as_ref().map_or(true, |t| h.fit > t.fit) {
                mine = Some(h);
            }
        }
        per_icon.extend(mine);
    }
    per_icon.sort_by(|a, b| b.fit.total_cmp(&a.fit));
    let mut top = per_icon.first()?.clone();
    let name = &icons[top.icon].entry.name;
    top.second = per_icon.iter().find(|h| icons[h.icon].entry.name != *name).map_or(0.0, |h| h.fit);
    Some(top)
}

/// Moves the compared square in shrinking steps while the fit gets better.
fn climb(img: &Image, icon: &image::RgbaImage, index: usize, x: f32, y: f32, size: f32, s: f32) -> Hit {
    let eval = |x: f32, y: f32, size: f32| {
        let (fit, contrast, hue) = compare(img, icon, x, y, size);
        Hit { icon: index, x, y, size, fit: fit - HUE_WEIGHT * hue, contrast, second: f32::MIN }
    };
    let mut cur = eval(x, y, size);
    for step in [4.0, 2.0, 1.0] {
        let d = step * s;
        loop {
            let mut better: Option<Hit> = None;
            for (dx, dy, dz) in [(-d, 0.0, 0.0), (d, 0.0, 0.0), (0.0, -d, 0.0), (0.0, d, 0.0), (0.0, 0.0, -d), (0.0, 0.0, d)] {
                let z = cur.size + dz;
                if z < 30.0 * s || z > 66.0 * s {
                    continue;
                }
                let h = eval(cur.x + dx, cur.y + dy, z);
                if h.fit > better.as_ref().map_or(cur.fit, |b| b.fit) + 0.002 {
                    better = Some(h);
                }
            }
            match better {
                Some(b) if (b.x - x).abs() < 16.0 * s && (b.y - y).abs() < 16.0 * s => cur = b,
                _ => break,
            }
        }
    }
    cur
}

/// Several items next to each other form one spot: split it into item-sized parts, cutting at the
/// darkest lines (the gaps between the slots).
fn split(img: &Image, spot: (f32, f32, f32, f32), s: f32) -> Vec<(f32, f32, f32, f32)> {
    let (cx, cy, w, h) = spot;
    // a row of icons: one per slot (icon + gap)
    let unit = (w.min(h) * 1.1).clamp(44.0 * s, 62.0 * s);
    let (nx, ny) = ((w / unit).round().max(1.0) as usize, (h / unit).round().max(1.0) as usize);
    let (left, top) = (cx - w / 2.0, cy - h / 2.0);
    // bright pixels per column / row of the spot
    let bright = |x: f32, y: f32| x >= 0.0 && y >= 0.0 && (x as u32) < img.w && (y as u32) < img.h && value(img, x as u32, y as u32) >= 105;
    let cuts = |n: usize, start: f32, len: f32, across: (f32, f32), vertical: bool| -> Vec<f32> {
        let mut out = vec![start];
        let pitch = len / n as f32;
        for k in 1..n {
            let expect = start + pitch * k as f32;
            let (mut best, mut best_count) = (expect, usize::MAX);
            let mut t = expect - pitch * 0.3;
            while t <= expect + pitch * 0.3 {
                let mut count = 0;
                let mut u = across.0;
                while u < across.1 {
                    if if vertical { bright(t, u) } else { bright(u, t) } {
                        count += 1;
                    }
                    u += 1.0;
                }
                if count < best_count || (count == best_count && (t - expect).abs() < (best - expect).abs()) {
                    best = t;
                    best_count = count;
                }
                t += 1.0;
            }
            out.push(best);
        }
        out.push(start + len);
        out
    };
    let xs = cuts(nx, left, w, (top, top + h), true);
    let ys = cuts(ny, top, h, (left, left + w), false);
    let mut out = Vec::new();
    for y in ys.windows(2) {
        for x in xs.windows(2) {
            out.push(((x[0] + x[1]) / 2.0, (y[0] + y[1]) / 2.0, x[1] - x[0], y[1] - y[0]));
        }
    }
    out
}

/// `img` = capture of the game client area, `origin` = its screen position.
pub fn scan(img: &Image, origin: (i32, i32), eco: &EconomyData) -> Result<EssenceScan, String> {
    let s = img.h as f32 / REF_H;
    let t = std::time::Instant::now();
    let icons = icons(eco);
    let load = t.elapsed();
    if icons.is_empty() {
        return Err("Keine Item-Icons verfügbar (Internetverbindung?)".into());
    }
    let icons = &icons[..];
    let max = 640.0 * s;
    let raw = spots(img, s);
    let raw_lines: Vec<String> = raw.iter().map(|(x, y, w, h)| format!("  spot ({x:4.0},{y:4.0}) {w:3.0}x{h:3.0}")).collect();
    let found: Vec<(f32, f32, f32, f32)> = raw
        .into_iter()
        .filter(|(_, _, w, h)| *w >= 14.0 * s && *h >= 14.0 * s && *w <= max && *h <= max)
        .flat_map(|spot| split(img, spot, s))
        .collect();
    let next = AtomicUsize::new(0);
    let hits = Mutex::new(Vec::new());
    let rejected = Mutex::new(Vec::new());
    std::thread::scope(|sc| {
        for _ in 0..std::thread::available_parallelism().map_or(4, |n| n.get()).min(8) {
            sc.spawn(|| {
                while let Some(spot) = found.get(next.fetch_add(1, Ordering::Relaxed)) {
                    match identify(img, icons, *spot, s) {
                        Some(h) if h.fit >= MIN_FIT && h.contrast >= MIN_CONTRAST && (h.fit >= SURE_FIT || h.fit - h.second >= MIN_LEAD) => {
                            hits.lock().unwrap().push(h)
                        }
                        Some(h) => rejected.lock().unwrap().push((*spot, h)),
                        None => {}
                    }
                }
            });
        }
    });
    let mut hits = hits.into_inner().unwrap();
    // one item per place: the best fit wins
    hits.sort_by(|a, b| b.fit.total_cmp(&a.fit));
    let mut kept: Vec<Hit> = Vec::new();
    for h in hits {
        if kept.iter().all(|k| (k.x - h.x).hypot(k.y - h.y) > k.size.min(h.size) * 0.6) {
            kept.push(h);
        }
    }
    kept.sort_by(|a, b| (a.y as i32 / 8, a.x as i32).cmp(&(b.y as i32 / 8, b.x as i32)));
    let mut debug_lines = vec![format!("{} bright spots, {} items; icons {load:?}, all {:?}", found.len(), kept.len(), t.elapsed())];
    debug_lines.extend(raw_lines);
    for ((x, y, w, h), r) in rejected.into_inner().unwrap() {
        debug_lines.push(format!("  rejected spot ({x:4.0},{y:4.0}) {w:3.0}x{h:3.0}: fit {:.2} contrast {:.2} {}", r.fit, r.contrast, icons[r.icon].entry.name));
    }
    let mut sizes: Vec<f32> = kept.iter().map(|h| h.size).collect();
    sizes.sort_by(f32::total_cmp);
    let slot = sizes.get(sizes.len() / 2).copied().unwrap_or(48.0 * s) * 1.08;
    let mut counts: HashMap<&str, usize> = HashMap::new();
    let cells = kept
        .iter()
        .map(|h| {
            let e = &icons[h.icon].entry;
            *counts.entry(&e.category).or_default() += 1;
            debug_lines.push(format!("({:4.0},{:4.0}) size {:2.0} fit {:.2} second {:.2} contrast {:.2} {} [{}]", h.x, h.y, h.size, h.fit, h.second, h.contrast, e.name, e.category));
            EssenceCell { name: e.name.clone(), item: Some(e.clone()), x: origin.0 + h.x as i32, y: origin.1 + h.y as i32 }
        })
        .collect::<Vec<_>>();
    log::info!("stash scan: {} spots, {} items {:?}", found.len(), cells.len(), counts);
    if cells.is_empty() {
        return Err("Keine handelbaren Items in diesem Tab erkannt – ist ein Truhen-Tab offen?".into());
    }
    Ok(EssenceScan { cells, slot, debug_lines })
}
