//! Ritual "Favours" scanner.
//!
//! 1. Find the Favours window: OCR of its "FAVOURS" title gives the exact position; the 12x10
//!    reward grid sits at a fixed offset below it (scaled with the game's height).
//! 2. Find occupied grid cells (item art / blue item background vs. the near-black empty cells).
//! 3. Identify every item by comparing the screen region with the official item icons
//!    (Omens + Uniques from poe.ninja), only against icons of the same size in cells.
//!
//! Everything runs only on the hotkey; the icon database is built once per session.

use crate::capture::Image;
use crate::economy::EconomyData;
use crate::win::Rect;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// Geometry measured on a 1920x1080 screenshot (all values scale with the game height).
const REF_H: f32 = 1080.0;
const CELL: f32 = 52.7;
const COLS: usize = 12;
const ROWS: usize = 10;
/// Grid top-left relative to the centre of the "FAVOURS" title.
const GRID_FROM_TITLE: (f32, f32) = (-315.0, 114.0);
/// Fallback grid top-left (window anchored to the left edge) if the title is not readable.
const GRID_FALLBACK: (f32, f32) = (307.0, 267.0);
/// Feature resolution: pixels per grid cell used for comparing.
const FPC: u32 = 12;

#[derive(Clone, Debug)]
pub struct Candidate {
    pub name: String,
    pub category: String,
    pub div: f64,
    pub icon: String,
    pub w: u8,
    pub h: u8,
}

struct Feature {
    /// RGBA, (w*FPC) x (h*FPC)
    px: Vec<[u8; 4]>,
}

pub struct IconDb {
    pub candidates: Vec<Candidate>,
    features: Vec<Feature>,
    league: String,
}

#[derive(Clone, Debug)]
pub struct Detection {
    pub col: u8,
    pub row: u8,
    pub w: u8,
    pub h: u8,
    /// best matches (candidate, confidence 0..100), best first
    pub matches: Vec<(Candidate, f32)>,
}

impl Detection {
    pub fn best(&self) -> Option<&(Candidate, f32)> {
        self.matches.first()
    }
    /// Top candidates are too close to call
    pub fn uncertain(&self) -> bool {
        match (self.matches.first(), self.matches.get(1)) {
            (Some(a), Some(b)) => a.1 < 55.0 || (a.1 - b.1 < 3.0 && a.0.name != b.0.name),
            (Some(a), None) => a.1 < 55.0,
            _ => true,
        }
    }
}

#[derive(Clone, Debug)]
pub struct ScanResult {
    pub detections: Vec<Detection>,
    /// grid rectangle in screen pixels
    pub grid: Rect,
    pub found_title: bool,
}

// ------------------------------------------------------------------ icon database

static DB: Mutex<Option<Arc<IconDb>>> = Mutex::new(None);

/// Returns the (cached) icon database, building it if needed. `progress(done, total)`.
pub fn icon_db(eco: &EconomyData, progress: impl Fn(usize, usize) + Sync) -> Result<Arc<IconDb>, String> {
    if let Some(db) = DB.lock().unwrap().as_ref() {
        if db.league == eco.league {
            return Ok(db.clone());
        }
    }
    let db = Arc::new(build_db(eco, &progress)?);
    *DB.lock().unwrap() = Some(db.clone());
    Ok(db)
}

pub fn is_db_ready() -> bool {
    DB.lock().unwrap().is_some()
}

fn build_db(eco: &EconomyData, progress: &(impl Fn(usize, usize) + Sync)) -> Result<IconDb, String> {
    let mut seen = std::collections::HashSet::new();
    let mut cands: Vec<Candidate> = Vec::new();
    for e in &eco.items {
        let relevant = e.category == "Ritual" || (e.category.starts_with("Unique") && e.category != "UniqueTablets");
        if !relevant || e.icon.is_empty() || !seen.insert(e.icon.clone()) {
            continue;
        }
        let (w, h) = if e.category == "Ritual" { (1, 1) } else { cell_size_from_url(&e.icon).unwrap_or((1, 1)) };
        // base variants share the icon: price of the most traded variant (the plain base)
        let div = eco.find(&e.name).map_or(e.div, |p| p.div);
        cands.push(Candidate { name: e.name.clone(), category: e.category.clone(), div, icon: e.icon.clone(), w, h });
    }
    let total = cands.len();
    let done = AtomicUsize::new(0);
    let next = AtomicUsize::new(0);
    let results: Vec<Mutex<Option<Feature>>> = (0..total).map(|_| Mutex::new(None)).collect();
    std::thread::scope(|s| {
        for _ in 0..6 {
            s.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                if i >= total {
                    break;
                }
                let c = &cands[i];
                if let Some(f) = crate::icons::icon_bytes(&c.icon).and_then(|b| icon_feature(&b, c.w, c.h)) {
                    *results[i].lock().unwrap() = Some(f);
                }
                let d = done.fetch_add(1, Ordering::Relaxed) + 1;
                if d % 20 == 0 || d == total {
                    progress(d, total);
                }
            });
        }
    });
    let mut candidates = Vec::new();
    let mut features = Vec::new();
    for (c, f) in cands.into_iter().zip(results) {
        if let Some(f) = f.into_inner().unwrap() {
            candidates.push(c);
            features.push(f);
        }
    }
    if candidates.is_empty() {
        return Err("Keine Item-Icons verfügbar (Internetverbindung?)".into());
    }
    log::info!("ritual icon db: {} of {} icons", candidates.len(), total);
    Ok(IconDb { candidates, features, league: eco.league.clone() })
}

fn icon_feature(bytes: &[u8], w: u8, h: u8) -> Option<Feature> {
    let img = image::load_from_memory(bytes).ok()?;
    let img = img.resize_exact(w as u32 * FPC, h as u32 * FPC, image::imageops::FilterType::Triangle).to_rgba8();
    Some(Feature { px: img.pixels().map(|p| p.0).collect() })
}

/// poecdn icon URLs embed base64 JSON like `[25,14,{"f":"...","w":2,"h":2,...}]`.
pub fn cell_size_from_url(url: &str) -> Option<(u8, u8)> {
    let seg = url.split("/gen/image/").nth(1)?.split('/').next()?;
    let json = base64_url_decode(seg)?;
    let v: serde_json::Value = serde_json::from_slice(&json).ok()?;
    let meta = v.as_array()?.iter().find(|x| x.is_object())?;
    let w = meta["w"].as_u64()? as u8;
    let h = meta["h"].as_u64()? as u8;
    ((1..=4).contains(&w) && (1..=4).contains(&h)).then_some((w, h))
}

fn base64_url_decode(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let mut buf = 0u32;
    let mut bits = 0;
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            b'=' => break,
            _ => return None,
        } as u32;
        buf = (buf << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
            buf &= (1 << bits) - 1;
        }
    }
    Some(out)
}

// ------------------------------------------------------------------ scanning

/// Finds the Favours grid in a capture of the game's client area.
fn locate_grid(img: &Image) -> (f32, f32, f32, bool) {
    let s = img.h as f32 / REF_H;
    // OCR only the band where the window title can be (fast: small region)
    let band = img.crop(0, (0.06 * img.h as f32) as u32, (img.w as f32 * 0.6) as u32, (0.18 * img.h as f32) as u32);
    let band_y = (0.06 * img.h as f32) as u32 as f32;
    if let Ok(lines) = crate::ocr::recognize(&band, if img.h <= 1200 { 1.5 } else { 1.0 }) {
        if let Some(l) = lines.iter().find(|l| l.text.to_uppercase().replace(' ', "").contains("FAVOUR")) {
            let cx = l.x + l.w / 2.0;
            let cy = band_y + l.y + l.h / 2.0;
            return (cx + GRID_FROM_TITLE.0 * s, cy + GRID_FROM_TITLE.1 * s, CELL * s, true);
        }
    }
    (GRID_FALLBACK.0 * s, GRID_FALLBACK.1 * s, CELL * s, false)
}

/// Mean colour + luminance spread of a cell's interior.
fn cell_activity(img: &Image, x: f32, y: f32, size: f32) -> f32 {
    let inset = size * 0.2;
    let (x0, y0) = ((x + inset) as u32, (y + inset) as u32);
    let (x1, y1) = (((x + size - inset) as u32).min(img.w), ((y + size - inset) as u32).min(img.h));
    if x1 <= x0 || y1 <= y0 {
        return 0.0;
    }
    let (mut sum, mut sum2, mut blue, mut n) = (0f32, 0f32, 0f32, 0f32);
    for yy in y0..y1 {
        for xx in x0..x1 {
            let i = ((yy * img.w + xx) * 4) as usize;
            let (b, g, r) = (img.bgra[i] as f32, img.bgra[i + 1] as f32, img.bgra[i + 2] as f32);
            let l = 0.299 * r + 0.587 * g + 0.114 * b;
            sum += l;
            sum2 += l * l;
            blue += (b - r).max(0.0);
            n += 1.0;
        }
    }
    let mean = sum / n;
    let std = (sum2 / n - mean * mean).max(0.0).sqrt();
    mean + std + blue / n
}

/// Area-averaged RGB sample of a screen region at feature resolution.
fn region_feature(img: &Image, x: f32, y: f32, w: u8, h: u8, cell: f32) -> Vec<[u8; 3]> {
    let (ow, oh) = (w as u32 * FPC, h as u32 * FPC);
    let step = cell / FPC as f32;
    let mut out = Vec::with_capacity((ow * oh) as usize);
    for oy in 0..oh {
        for ox in 0..ow {
            let sx0 = (x + ox as f32 * step) as u32;
            let sy0 = (y + oy as f32 * step) as u32;
            let sx1 = ((x + (ox + 1) as f32 * step) as u32).max(sx0 + 1).min(img.w);
            let sy1 = ((y + (oy + 1) as f32 * step) as u32).max(sy0 + 1).min(img.h);
            let (mut r, mut g, mut b, mut n) = (0u32, 0u32, 0u32, 0u32);
            for yy in sy0.min(img.h - 1)..sy1 {
                for xx in sx0.min(img.w - 1)..sx1 {
                    let i = ((yy * img.w + xx) * 4) as usize;
                    b += img.bgra[i] as u32;
                    g += img.bgra[i + 1] as u32;
                    r += img.bgra[i + 2] as u32;
                    n += 1;
                }
            }
            let n = n.max(1);
            out.push([(r / n) as u8, (g / n) as u8, (b / n) as u8]);
        }
    }
    out
}

/// 0..100: how well the screen region matches the icon (only where the icon is opaque).
fn score(region: &[[u8; 3]], icon: &Feature) -> f32 {
    let (mut diff, mut n) = (0f32, 0f32);
    for (r, p) in region.iter().zip(&icon.px) {
        if p[3] < 140 {
            continue;
        }
        diff += ((r[0] as f32 - p[0] as f32).abs() + (r[1] as f32 - p[1] as f32).abs() + (r[2] as f32 - p[2] as f32).abs()) / 3.0;
        n += 1.0;
    }
    // icons that are mostly transparent at this size give unreliable scores
    if n < region.len() as f32 * 0.15 {
        return 0.0;
    }
    ((1.0 - (diff / n) / 70.0) * 100.0).clamp(0.0, 100.0)
}

pub fn scan(img: &Image, origin: (i32, i32), db: &IconDb) -> Result<ScanResult, String> {
    let (gx, gy, cell, found_title) = locate_grid(img);
    if gx < 0.0 || gy < 0.0 || gx + cell * COLS as f32 > img.w as f32 || gy + cell * ROWS as f32 > img.h as f32 {
        return Err("Favours-Fenster nicht gefunden".into());
    }

    // occupied cells: adaptive threshold (most cells are empty)
    let mut act = [[0f32; COLS]; ROWS];
    let mut all = Vec::with_capacity(COLS * ROWS);
    for (r, row) in act.iter_mut().enumerate() {
        for (c, a) in row.iter_mut().enumerate() {
            *a = cell_activity(img, gx + c as f32 * cell, gy + r as f32 * cell, cell);
            all.push(*a);
        }
    }
    all.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let empty_level = all[all.len() / 2];
    let threshold = empty_level * 1.8 + 14.0;
    let mut occupied = [[false; COLS]; ROWS];
    for r in 0..ROWS {
        for c in 0..COLS {
            occupied[r][c] = act[r][c] > threshold;
        }
    }
    let occupied_count = occupied.iter().flatten().filter(|&&o| o).count();
    if occupied_count == 0 {
        return Err(if found_title { "Keine Belohnungen im Favours-Fenster erkannt".into() } else { "Favours-Fenster nicht gefunden – ist es geöffnet?".into() });
    }
    if occupied_count > COLS * ROWS * 3 / 4 {
        return Err("Favours-Raster nicht eindeutig erkannt (bitte Debug-Screenshot schicken)".into());
    }

    let mut shapes: Vec<(u8, u8)> = db.candidates.iter().map(|c| (c.w, c.h)).collect();
    shapes.sort_unstable();
    shapes.dedup();

    let mut assigned = [[false; COLS]; ROWS];
    let mut detections = Vec::new();
    for r in 0..ROWS {
        for c in 0..COLS {
            if !occupied[r][c] || assigned[r][c] {
                continue;
            }
            // try every item size that fits into the occupied, unassigned area here
            let mut best: Option<(u8, u8, Vec<(usize, f32)>)> = None;
            for &(w, h) in &shapes {
                let (w_, h_) = (w as usize, h as usize);
                if c + w_ > COLS || r + h_ > ROWS {
                    continue;
                }
                let fits = (r..r + h_).all(|rr| (c..c + w_).all(|cc| occupied[rr][cc] && !assigned[rr][cc]));
                if !fits {
                    continue;
                }
                let region = region_feature(img, gx + c as f32 * cell, gy + r as f32 * cell, w, h, cell);
                let mut scored: Vec<(usize, f32)> = db
                    .candidates
                    .iter()
                    .enumerate()
                    .filter(|(_, cd)| cd.w == w && cd.h == h)
                    .map(|(i, _)| (i, score(&region, &db.features[i])))
                    .collect();
                scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());
                scored.truncate(3);
                let top = scored.first().map_or(0.0, |s| s.1);
                if best.as_ref().map_or(true, |b| top > b.2.first().map_or(0.0, |s| s.1)) {
                    best = Some((w, h, scored));
                }
            }
            let (w, h, scored) = best.unwrap_or((1, 1, Vec::new()));
            for rr in r..r + h as usize {
                for cc in c..c + w as usize {
                    assigned[rr][cc] = true;
                }
            }
            detections.push(Detection {
                col: c as u8,
                row: r as u8,
                w,
                h,
                matches: scored.into_iter().map(|(i, s)| (db.candidates[i].clone(), s)).collect(),
            });
        }
    }

    let grid = Rect {
        x: origin.0 + gx as i32,
        y: origin.1 + gy as i32,
        w: (cell * COLS as f32) as i32,
        h: (cell * ROWS as f32) as i32,
    };
    Ok(ScanResult { detections, grid, found_title })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_cell_size() {
        let url = "https://web.poecdn.com/gen/image/WzI1LDE0LHsiZiI6IjJESXRlbXMvQXJtb3Vycy9Cb290cy9VbmlxdWVzL0JyaWFycGF0Y2giLCJ3IjoyLCJoIjoyLCJzY2FsZSI6MSwicmVhbG0iOiJwb2UyIn1d/5729410c81/Briarpatch.png";
        assert_eq!(cell_size_from_url(url), Some((2, 2)));
        assert_eq!(cell_size_from_url("https://assets.poe.ninja/x.webp"), None);
    }
}
