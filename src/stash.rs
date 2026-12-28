//! Stash-Ninja: market value of the stackable items in the open stash tab, and what each tab was worth
//! when it was last looked at.
//!
//! The special tabs (currency, runes, catalysts, ...) have a fixed place for every item, so the place says
//! which item it is (`stash_slots.txt`). That matters: "Exalted Orb", "Greater Exalted Orb" and "Perfect
//! Exalted Orb" have the same icon. The icons, which empty slots show dimmed, only tell which tab is open
//! and what is owned. In normal tabs every cell is looked at on its own: only tradable stackable items show
//! a stack size in the top left corner, so rings, flasks or belts are never taken for currency.
//! The essence tab has its own scan (`essences.rs`). The inventory is read like a normal tab.

use crate::capture::Image;
use crate::economy::{EconomyData, PriceEntry};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

/// All geometry is measured on a 1920x1080 screenshot and scales with the game height.
const REF_H: f32 = 1080.0;
/// Size of a drawn icon and of the slot around it.
const ICON: f32 = 52.0;
pub const SLOT: f32 = 56.0;
/// Cells of a normal stash tab: centre of the first one, distance, number per row and column.
const GRID: (f32, f32, f32, usize) = (44.0, 152.7, 52.6, 12);
/// The same for the inventory, which sticks to the right edge of the screen: distance of the first cell
/// from that edge, height, distance, columns, rows.
const INVENTORY: (f32, f32, f32, usize, usize) = (622.0, 616.5, 52.6, 12, 5);
/// Icons are compared at this resolution.
const N: u32 = 40;
/// Correlation of an icon at its exact place: real items 0.78 to 0.98, any other item up to 0.72.
const MIN_FIT: f32 = 0.78;
/// Average over all slots of a special tab: ~0.9 for the open one.
const MIN_PAGE: f32 = 0.7;
/// Contrast compared with the icon: ~0.2 for dimmed (empty) slots, ~1 for owned items.
const MIN_CONTRAST: f32 = 0.5;
/// The same for items without a stack size, where nothing else tells that it is a market item.
const MIN_FIT_SINGLE: f32 = 0.85;
const MIN_CONTRAST_SINGLE: f32 = 0.7;
/// Everything that stacks and is traded in bulk.
const CATEGORIES: [&str; 14] = [
    "Currency", "Fragments", "Abyss", "Essences", "SoulCores", "Idols", "Runes", "Ritual", "Expedition", "Delirium", "Breach", "Verisium", "Forgemarks",
    "LineageSupportGems",
];
/// Fewer pieces than this traded: the price is only a rough guess.
const THIN_MARKET: f64 = 20.0;

#[derive(Clone, Debug)]
pub struct StashCell {
    pub name: String,
    pub item: Option<PriceEntry>,
    /// stack size; None = not readable
    pub count: Option<u32>,
    /// the price can be off: hardly traded, or it is not certain which of two similar items this is
    pub rough: bool,
    /// centre of the slot in screen pixels
    pub x: i32,
    pub y: i32,
}

impl StashCell {
    pub fn new(name: &str, item: Option<PriceEntry>, count: Option<u32>, at: (f32, f32), origin: (i32, i32)) -> Self {
        let rough = item.as_ref().is_some_and(|i| i.div > 0.0 && i.volume / i.div < THIN_MARKET);
        StashCell { name: name.into(), item, count, rough, x: origin.0 + at.0 as i32, y: origin.1 + at.1 as i32 }
    }

    /// Value of the whole stack in divines.
    pub fn value(&self) -> f64 {
        self.item.as_ref().map_or(0.0, |i| i.div) * self.count.unwrap_or(1) as f64
    }
}

#[derive(Clone, Debug, Default)]
pub struct StashScan {
    /// items that get a badge
    pub cells: Vec<StashCell>,
    /// everything owned, for the value of the tab (the essence tab has more than badges)
    pub owned: Vec<StashCell>,
    /// tradable items in the inventory, if it is open
    pub inventory: Vec<StashCell>,
    /// slot size in screen pixels
    pub slot: f32,
    /// where the values of the tab and the inventory are shown: left end and middle of the line
    pub label: (i32, i32),
    pub inventory_label: (i32, i32),
    /// what kind of special tab this is ("Currency"), empty for normal tabs
    pub page: String,
    /// the player's name of the tab
    pub tab: Option<String>,
    /// for the --test-scan report
    pub debug_lines: Vec<String>,
}

impl StashScan {
    pub fn total(&self) -> f64 {
        sum(&self.owned)
    }

    /// Everything that gets a badge.
    pub fn badges(&self) -> impl Iterator<Item = &StashCell> {
        self.cells.iter().chain(&self.inventory)
    }

    /// What the value of the tab belongs to.
    pub fn title(&self) -> &str {
        self.tab.as_deref().unwrap_or(&self.page)
    }
}

/// Value of some stacks in divines.
pub fn sum(cells: &[StashCell]) -> f64 {
    cells.iter().map(StashCell::value).sum::<f64>().max(0.0)
}

// ------------------------------------------------------------------ comparing icons

/// Colour (R, G, B) at a place between pixels.
fn sample(img: &Image, x: f32, y: f32) -> [f32; 3] {
    let (x, y) = ((x - 0.5).clamp(0.0, img.w as f32 - 2.0), (y - 0.5).clamp(0.0, img.h as f32 - 2.0));
    let (x0, y0) = (x as u32, y as u32);
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let p = |x: u32, y: u32, c: usize| img.bgra[((y * img.w + x) * 4) as usize + 2 - c] as f32;
    std::array::from_fn(|c| {
        (p(x0, y0, c) * (1.0 - fx) + p(x0 + 1, y0, c) * fx) * (1.0 - fy) + (p(x0, y0 + 1, c) * (1.0 - fx) + p(x0 + 1, y0 + 1, c) * fx) * fy
    })
}

/// Writing on top of an icon, left out of the comparison.
#[derive(Clone, Copy)]
struct Text {
    /// part of the width covered by the stack size at the top
    count: f32,
    /// a level like "XVIII" at the bottom right
    level: bool,
}

const COUNT: Text = Text { count: 0.45, level: false };

/// How well the icon is drawn at (cx, cy): (correlation, contrast relative to the icon).
/// `size` = drawn width and height, `step` > 1 = only every n-th pixel.
fn compare(img: &Image, icon: &image::RgbaImage, cx: f32, cy: f32, size: (f32, f32), text: Text, step: usize) -> (f32, f32) {
    let (mut n, mut sa, mut sb, mut saa, mut sbb, mut sab) = (0f64, 0f64, 0f64, 0f64, 0f64, 0f64);
    for y in (0..N).step_by(step) {
        for x in (0..N).step_by(step) {
            let p = icon.get_pixel(x, y).0;
            let (u, v) = ((x as f32 + 0.5) / N as f32, (y as f32 + 0.5) / N as f32);
            if p[3] <= 140 || (u < text.count && v < 0.32) || (text.level && u > 0.32 && (0.55..0.9).contains(&v)) {
                continue;
            }
            let q = sample(img, cx + (u - 0.5) * size.0, cy + (v - 0.5) * size.1);
            for c in 0..3 {
                let (a, b) = (p[c] as f64, q[c] as f64);
                n += 1.0;
                sa += a;
                sb += b;
                saa += a * a;
                sbb += b * b;
                sab += a * b;
            }
        }
    }
    if n < 30.0 {
        return (0.0, 0.0);
    }
    let (va, vb, cov) = (saa - sa * sa / n, sbb - sb * sb / n, sab - sa * sb / n);
    if va < 1.0 || vb < 1.0 {
        return (0.0, 0.0);
    }
    ((cov / (va * vb).sqrt()) as f32, (cov / va) as f32)
}

/// Best of the places up to 2 px around (cx, cy).
fn compare_near(img: &Image, icon: &image::RgbaImage, cx: f32, cy: f32, size: (f32, f32), text: Text, s: f32) -> (f32, f32) {
    let mut best = (0.0, 0.0);
    for dy in -2..=2 {
        for dx in -2..=2 {
            let r = compare(img, icon, cx + dx as f32 * s, cy + dy as f32 * s, size, text, 1);
            if r.0 > best.0 {
                best = r;
            }
        }
    }
    best
}

/// Decoded icons by address, kept in memory (several items can share one).
type Icons = HashMap<String, image::RgbaImage>;

fn icons(eco: &EconomyData) -> Arc<Icons> {
    static CACHE: Mutex<Option<(String, Arc<Icons>)>> = Mutex::new(None);
    let key = format!("{}|{}", eco.league, eco.items.len());
    let mut cache = CACHE.lock().unwrap();
    if let Some((k, v)) = cache.as_ref() {
        if *k == key && !v.is_empty() {
            return v.clone();
        }
    }
    let mut urls: Vec<&str> = CATEGORIES.iter().chain(&["UncutGems"]).flat_map(|c| eco.in_category(c)).map(|e| e.icon.as_str()).collect();
    urls.sort();
    urls.dedup();
    let next = AtomicUsize::new(0);
    let out = Mutex::new(HashMap::new());
    std::thread::scope(|s| {
        for _ in 0..8 {
            s.spawn(|| {
                while let Some(url) = urls.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let Some(img) = crate::icons::icon_bytes(url).and_then(|b| image::load_from_memory(&b).ok()) else { continue };
                    let small = image::imageops::resize(&img.to_rgba8(), N, N, image::imageops::FilterType::Triangle);
                    out.lock().unwrap().insert(url.to_string(), small);
                }
            });
        }
    });
    let v = Arc::new(out.into_inner().unwrap());
    *cache = Some((key, v.clone()));
    v
}

// ------------------------------------------------------------------ reading the stack size

struct Digit {
    value: u32,
    w: usize,
    h: usize,
    /// brightness, zero mean and unit length
    px: Vec<f32>,
}

fn normalise(v: &mut [f32]) {
    let mean = v.iter().sum::<f32>() / v.len() as f32;
    let len = v.iter().map(|x| (x - mean) * (x - mean)).sum::<f32>().sqrt().max(1.0);
    v.iter_mut().for_each(|x| *x = (*x - mean) / len);
}

static DIGITS: LazyLock<Vec<Digit>> = LazyLock::new(|| {
    let mut lines = include_str!("stash_digits.txt").lines().filter(|l| !l.starts_with('#'));
    let mut out = Vec::new();
    while let Some(head) = lines.next() {
        let n: Vec<usize> = head.split(' ').filter_map(|v| v.parse().ok()).collect();
        let (w, h) = (n[1], n[2]);
        let mut px: Vec<f32> =
            lines.by_ref().take(h).flat_map(|l| (0..w).map(move |x| u8::from_str_radix(&l[x * 2..x * 2 + 2], 16).unwrap_or(0) as f32)).collect();
        normalise(&mut px);
        out.push(Digit { value: n[0] as u32, w, h, px });
    }
    out
});

/// Similarity a digit needs, and how bright its strokes have to be (dimmed icons have no numbers).
const MIN_DIGIT: f32 = 0.8;

/// Small part of the screen in 1080p pixels, reduced to the darkest channel: white text stays bright,
/// coloured icons do not.
struct Light {
    px: Vec<f32>,
    w: usize,
    h: usize,
}

impl Light {
    /// `left`, `top`: screen pixels.
    fn new(img: &Image, left: f32, top: f32, w: usize, h: usize) -> Self {
        let s = img.h as f32 / REF_H;
        // text is drawn on whole pixels: reading between them would blur it
        let (left, top) = (left.round() + 0.5, top.round() + 0.5);
        let at = |i: usize| {
            let p = sample(img, left + (i % w) as f32 * s, top + (i / w) as f32 * s);
            p[0].min(p[1]).min(p[2])
        };
        Self { px: (0..w * h).map(at).collect(), w, h }
    }

    /// How well the character fits at this place (up to 1).
    fn score(&self, d: &Digit, x0: usize, y0: usize) -> f32 {
        if x0 + d.w > self.w || y0 + d.h > self.h {
            return 0.0;
        }
        let mut v = [0f32; 13 * 16];
        let v = &mut v[..d.w * d.h];
        for y in 0..d.h {
            let from = (y0 + y) * self.w + x0;
            v[y * d.w..(y + 1) * d.w].copy_from_slice(&self.px[from..from + d.w]);
        }
        if v.iter().copied().fold(0.0, f32::max) < 180.0 {
            return 0.0;
        }
        normalise(v);
        v.iter().zip(&d.px).map(|(a, b)| a * b).sum()
    }
}

/// The white stack size in the top left corner of the slot around (cx, cy): (number, its right end in
/// 1080p pixels from the centre).
pub fn read_count(img: &Image, cx: f32, cy: f32) -> Option<(u32, f32)> {
    let s = img.h as f32 / REF_H;
    let light = Light::new(img, cx - 27.0 * s, cy - 26.0 * s, 48, 24);
    let find = |xs: std::ops::RangeInclusive<usize>, ys: std::ops::RangeInclusive<usize>| {
        let mut best: Option<(f32, u32, usize, usize)> = None;
        for d in DIGITS.iter() {
            for x in xs.clone() {
                for y in ys.clone() {
                    let q = light.score(d, x, y);
                    if q >= MIN_DIGIT && best.map_or(true, |b| q > b.0) {
                        best = Some((q, d.value, x + d.w, y));
                    }
                }
            }
        }
        best
    };
    // digits start 6 to 8 px from the left edge (one less with the margin of the templates)
    let (_, mut number, mut end, mut top) = find(4..=10, 2..=8)?;
    for _ in 0..4 {
        // the margins of two neighbours overlap
        let Some((_, d, e, y)) = find(end.saturating_sub(3)..=end + 1, top.saturating_sub(2)..=top + 2) else { break };
        number = number * 10 + d;
        end = e;
        top = y;
    }
    (number > 0).then_some((number, end as f32 - 27.0))
}

/// What a stack size ending at `end` covers.
fn covered(end: f32) -> Text {
    Text { count: ((end + 1.0) / ICON + 0.5).max(0.45), ..COUNT }
}

// ------------------------------------------------------------------ special tabs

struct Slot {
    x: f32,
    y: f32,
    /// width and height of the icon
    size: (f32, f32),
    /// None = any item; two names = same icon
    names: Vec<&'static str>,
}

impl Slot {
    /// The stack size, which stands in the top left corner whatever the size of the slot.
    fn count(&self, img: &Image, s: f32) -> Option<(u32, f32)> {
        let shift = |icon: f32| if icon > 1.8 * ICON { ICON / 2.0 } else { 0.0 };
        // the only wide slot is two slots wide, its icon isn't
        let dx = if self.size.0 > self.size.1 { ICON / 2.0 } else { shift(self.size.0) };
        read_count(img, (self.x - dx) * s, (self.y - shift(self.size.1)) * s)
    }
}

static PAGES: LazyLock<Vec<(&'static str, Vec<Slot>)>> = LazyLock::new(|| {
    let mut pages: Vec<(&str, Vec<Slot>)> = Vec::new();
    for line in include_str!("stash_slots.txt").lines().filter(|l| !l.starts_with('#') && !l.is_empty()) {
        if let Some(title) = line.strip_prefix('@') {
            pages.push((title, Vec::new()));
            continue;
        }
        let mut parts = line.splitn(3, ' ');
        let mut num = || parts.next().and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
        let (x, y) = (num(), num());
        let name = parts.next().unwrap_or("*").trim();
        let (size, name) = match name.split_at(name.len().min(2)) {
            ("B ", n) => ((2.0 * ICON, 2.0 * ICON), n),
            ("W ", n) => ((1.5 * ICON, ICON), n),
            _ => ((ICON, ICON), name),
        };
        let names = if name == "*" { Vec::new() } else { name.split(" / ").collect() };
        if let Some((_, slots)) = pages.last_mut() {
            slots.push(Slot { x, y, size, names });
        }
    }
    pages
});

/// Market entry of a slot; for two items with the same icon the cheaper one.
fn entry_of<'a>(eco: &'a EconomyData, slot: &Slot) -> Option<&'a PriceEntry> {
    slot.names.iter().filter_map(|n| eco.find(n)).min_by(|a, b| a.div.total_cmp(&b.div))
}

/// The special tab that is open: its index and how well the icons fit.
fn open_page(img: &Image, eco: &EconomyData, icons: &Icons, s: f32) -> (usize, f32) {
    let mut best = (0, 0.0);
    for (i, (_, slots)) in PAGES.iter().enumerate() {
        let fits: Vec<f32> = slots
            .iter()
            .filter_map(|slot| {
                let icon = icons.get(&entry_of(eco, slot)?.icon)?;
                Some(compare(img, icon, slot.x * s, slot.y * s, (slot.size.0 * s, slot.size.1 * s), COUNT, 2).0)
            })
            .collect();
        let fit = fits.iter().sum::<f32>() / fits.len().max(1) as f32;
        if fits.len() > 5 && fit > best.1 {
            best = (i, fit);
        }
    }
    best
}

fn special_tab(img: &Image, origin: (i32, i32), eco: &EconomyData, icons: &Icons, page: usize, s: f32, debug: &mut Vec<String>) -> Vec<StashCell> {
    let mut cells = Vec::new();
    for slot in &PAGES[page].1 {
        let at = (slot.x * s, slot.y * s);
        let count = slot.count(img, s);
        if slot.names.is_empty() {
            cells.extend(identify(img, origin, eco, icons, at, count, s, debug));
            continue;
        }
        let Some(entry) = entry_of(eco, slot) else { continue };
        let Some(icon) = icons.get(&entry.icon) else { continue };
        let (fit, contrast) = compare_near(img, icon, at.0, at.1, (slot.size.0 * s, slot.size.1 * s), count.map_or(COUNT, |c| covered(c.1)), s);
        if contrast < MIN_CONTRAST || fit < 0.6 {
            continue;
        }
        debug.push(format!("({:4.0},{:4.0}) fit {fit:.2} contrast {contrast:.2} {}x {}", at.0, at.1, count.map_or("?".into(), |c| c.0.to_string()), entry.name));
        let mut cell = StashCell::new(&entry.name, Some(entry.clone()), count.map(|c| c.0), at, origin);
        cell.rough |= slot.names.len() > 1;
        cells.push(cell);
    }
    cells
}

// ------------------------------------------------------------------ normal tabs

/// Vertical strokes of the small white "II" / "III" in the bottom right corner (Greater / Perfect orbs).
fn tier_strokes(img: &Image, cx: f32, cy: f32, s: f32) -> usize {
    let white = |x: i32, y: i32| {
        let p = sample(img, cx + (x as f32 + 0.5) * s, cy + (y as f32 + 0.5) * s);
        p[0].min(p[1]).min(p[2]) >= 170.0
    };
    // a stroke is white over its whole height, with a dark gap next to it
    let full: Vec<bool> = (2..25).map(|x| (10..17).filter(|&y| white(x, y)).count() >= 6).collect();
    let runs: Vec<&[bool]> = full.split(|w| !w).filter(|r| !r.is_empty()).collect();
    if runs.iter().all(|r| r.len() <= 3) && (2..=3).contains(&runs.len()) {
        runs.len()
    } else {
        1
    }
}

/// Roman letters of the level on uncut gems (# = white, + = half), with the distance to the next letter.
const ROMAN: [(char, usize, [&str; 10]); 3] = [
    ('I', 5, [".+#+.", ".+#+.", ".+#+.", ".+#+.", ".+#+.", ".+#+.", ".+#+.", ".+#+.", ".+#+.", ".+#+."]),
    ('V', 9, ["##+....##+", ".##....+#.", ".##....##.", ".+#+...#..", "..##..+#..", "..##..+#..", "..+#+.#...", "...###+...", "...###....", "....##...."]),
    ('X', 9, ["+##...##.", ".##...#..", "..##.##..", "..####...", "...##....", "...##+...", "..####...", "..#.+#+..", ".#+..##..", "##...+##."]),
];

static ROMAN_DIGITS: LazyLock<Vec<Digit>> = LazyLock::new(|| {
    let digit = |(c, _, rows): &(char, usize, [&str; 10])| {
        let mut px: Vec<f32> = rows.iter().flat_map(|r| r.bytes().map(|b| match b { b'#' => 1.0, b'+' => 0.5, _ => 0.0 })).collect();
        normalise(&mut px);
        Digit { value: *c as u32, w: rows[0].len(), h: rows.len(), px }
    };
    ROMAN.iter().map(digit).collect()
});

/// Level of an uncut gem: the Roman number in the bottom right corner of its slot.
fn roman_level(img: &Image, cx: f32, cy: f32, s: f32) -> Option<u32> {
    let light = Light::new(img, cx - 28.0 * s, cy, 60, 28);
    let letter = |c: char| ROMAN.iter().position(|r| r.0 == c).unwrap_or(0);
    let mut best: Option<(f32, u32)> = None;
    for level in 1..=20 {
        let letters: Vec<usize> = roman(level).chars().map(letter).collect();
        for y in 0..=light.h - 10 {
            for x in 0..light.w {
                let (mut x, mut fit) = (x, 1f32);
                for (n, &l) in letters.iter().enumerate() {
                    // the distances vary by a pixel
                    let from = if n == 0 { x..=x } else { x.saturating_sub(1)..=x + 1 };
                    let Some((q, at)) = from.map(|x| (light.score(&ROMAN_DIGITS[l], x, y), x)).max_by(|a, b| a.0.total_cmp(&b.0)) else { break };
                    fit = fit.min(q);
                    if fit < MIN_DIGIT {
                        break;
                    }
                    x = at + ROMAN[l].1;
                }
                // the longest number that fits: "XV" also contains a "V"
                if fit >= MIN_DIGIT && best.map_or(true, |(q, l)| (roman(level).len(), fit) > (roman(l).len(), q)) {
                    best = Some((fit, level));
                }
            }
        }
    }
    best.map(|b| b.1)
}

fn roman(mut n: u32) -> String {
    let mut out = String::new();
    for (v, t) in [(10, "X"), (9, "IX"), (5, "V"), (4, "IV"), (1, "I")] {
        while n >= v {
            out += t;
            n -= v;
        }
    }
    out
}

/// Which item lies in the slot around `at`; None if no market item fits really well.
/// `count`: stack size and its right end, None = none visible (breachstones, keys, lineage gems).
#[allow(clippy::too_many_arguments)]
fn identify(img: &Image, origin: (i32, i32), eco: &EconomyData, icons: &Icons, at: (f32, f32), count: Option<(u32, f32)>, s: f32, debug: &mut Vec<String>) -> Option<StashCell> {
    let (mut fit, mut contrast, mut url, size) = (0.0, 0.0, "", (ICON * s, ICON * s));
    // items with a level, and thin ones that need the exact place: only if nothing fits as it is
    let tries: &[(bool, f32)] = if count.is_some() { &[(false, 0.0), (true, 0.0), (false, -1.5), (false, 1.5)] } else { &[(false, 0.0)] };
    for &(level, off) in tries {
        let text = count.map_or(Text { count: 0.0, level }, |c| Text { level, ..covered(c.1) });
        let (x, y) = (at.0 + off * s, at.1 + off * s);
        let mut rough: Vec<(f32, &String)> = icons.iter().map(|(url, icon)| (compare(img, icon, x, y, size, text, 2).0, url)).collect();
        rough.sort_by(|a, b| b.0.total_cmp(&a.0));
        // empty slots and equipment
        if count.is_none() && rough.first().map_or(true, |r| r.0 < 0.5) {
            return None;
        }
        for (_, u) in rough.iter().take(8).filter(|(_, u)| !level || u.contains("gemcurrency")) {
            let (f, c) = compare_near(img, &icons[*u], at.0, at.1, size, text, s);
            if f > fit {
                (fit, contrast, url) = (f, c, u.as_str());
            }
        }
        if fit >= MIN_FIT {
            break;
        }
    }
    let mut same: Vec<&PriceEntry> = CATEGORIES.iter().flat_map(|c| eco.in_category(c)).filter(|e| e.icon == url).collect();
    same.sort_by(|a, b| a.div.total_cmp(&b.div));
    let first = *same.first()?;
    let ok = if count.is_some() { fit >= MIN_FIT && contrast >= MIN_CONTRAST } else { fit >= MIN_FIT_SINGLE && contrast >= MIN_CONTRAST_SINGLE };
    let number = count.map_or(1, |c| c.0);
    // without a stack size nearly every slot ends up here
    if !ok && count.is_none() && fit < MIN_FIT {
        return None;
    }
    debug.push(format!("({:4.0},{:4.0}) fit {fit:.2} contrast {contrast:.2} {number}x {}{}{}", at.0, at.1, if count.is_some() { "" } else { "single " }, first.name, if ok { "" } else { " REJECTED" }));
    if !ok {
        return None;
    }
    let mut certain = true;
    let entry = if same.len() == 1 {
        first
    } else if same.iter().any(|e| e.name.starts_with("Perfect ")) {
        let prefix = match tier_strokes(img, at.0, at.1, s) {
            2 => "Greater ",
            3 => "Perfect ",
            _ => "",
        };
        same.iter().copied().find(|e| if prefix.is_empty() { !e.name.starts_with("Greater ") && !e.name.starts_with("Perfect ") } else { e.name.starts_with(prefix) })?
    } else {
        let level = first.name.contains("(Level ").then(|| roman_level(img, at.0, at.1, s)).flatten();
        let exact = level.and_then(|l| same.iter().copied().find(|e| e.name.ends_with(&format!("(Level {l})"))));
        certain = exact.is_some();
        exact.unwrap_or(first)
    };
    let mut cell = StashCell::new(&entry.name, Some(entry.clone()), Some(number), at, origin);
    cell.rough |= !certain;
    Some(cell)
}

fn normal_tab(img: &Image, origin: (i32, i32), eco: &EconomyData, icons: &Icons, s: f32, debug: &mut Vec<String>) -> Vec<StashCell> {
    let (x0, y0, step, n) = GRID;
    let places: Vec<(f32, f32)> = (0..n * n).map(|i| ((x0 + (i % n) as f32 * step) * s, (y0 + (i / n) as f32 * step) * s)).collect();
    counted_cells(img, origin, eco, icons, &places, s, debug)
}

/// Tradable items in the inventory; empty if it isn't open.
pub fn inventory(img: &Image, origin: (i32, i32), eco: &EconomyData, debug: &mut Vec<String>) -> Vec<StashCell> {
    let s = img.h as f32 / REF_H;
    let (right, y0, step, cols, rows) = INVENTORY;
    let x0 = img.w as f32 - right * s;
    let places: Vec<(f32, f32)> = (0..cols * rows).map(|i| (x0 + (i % cols) as f32 * step * s, (y0 + (i / cols) as f32 * step) * s)).collect();
    counted_cells(img, origin, eco, &icons(eco), &places, s, debug)
}

/// Where the value of the inventory stands: left end and middle of the line, right of the gold.
pub fn inventory_label(game: crate::win::Rect) -> (i32, i32) {
    let s = game.h as f32 / REF_H;
    (game.x + game.w - (520.0 * s) as i32, game.y + (880.0 * s) as i32)
}

/// Uncut gem in the slot around `at`. They don't stack and show their level ("XVIII") instead of a number.
fn uncut_gem(img: &Image, origin: (i32, i32), eco: &EconomyData, icons: &Icons, at: (f32, f32), s: f32, debug: &mut Vec<String>) -> Option<StashCell> {
    let text = Text { count: 0.0, level: true };
    let size = (ICON * s, ICON * s);
    let fits = gem_icons(eco, icons).into_iter().filter(|(_, icon)| compare(img, icon, at.0, at.1, size, text, 2).0 > 0.5);
    let ((fit, contrast), kind) = fits.map(|(k, icon)| (compare_near(img, icon, at.0, at.1, size, text, s), k)).max_by(|a, b| a.0 .0.total_cmp(&b.0 .0))?;
    let level = (fit >= MIN_FIT && contrast >= MIN_CONTRAST).then(|| roman_level(img, at.0, at.1, s));
    debug.push(format!("({:4.0},{:4.0}) fit {fit:.2} contrast {contrast:.2} Uncut {kind} Gem {level:?}", at.0, at.1));
    let kind = format!("Uncut {kind} Gem (Level ");
    let level = level?;
    // level not readable: at least the cheapest one
    let entry = match level {
        Some(l) => eco.find(&format!("{kind}{l})"))?,
        None => eco.in_category("UncutGems").filter(|e| e.name.starts_with(&kind)).min_by(|a, b| a.div.total_cmp(&b.div))?,
    };
    let mut cell = StashCell::new(&entry.name, Some(entry.clone()), Some(1), at, origin);
    cell.rough |= level.is_none();
    Some(cell)
}

/// All market items in these cells.
fn counted_cells(img: &Image, origin: (i32, i32), eco: &EconomyData, icons: &Icons, places: &[(f32, f32)], s: f32, debug: &mut Vec<String>) -> Vec<StashCell> {
    let next = AtomicUsize::new(0);
    let out = Mutex::new(Vec::new());
    std::thread::scope(|sc| {
        for _ in 0..std::thread::available_parallelism().map_or(4, |n| n.get()).min(8) {
            sc.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(&at) = places.get(i) else { break };
                let mut lines = Vec::new();
                let cell = match read_count(img, at.0, at.1) {
                    Some(count) => identify(img, origin, eco, icons, at, Some(count), s, &mut lines),
                    None => uncut_gem(img, origin, eco, icons, at, s, &mut lines).or_else(|| identify(img, origin, eco, icons, at, None, s, &mut lines)),
                };
                out.lock().unwrap().push((i, cell, lines));
            });
        }
    });
    let mut out = out.into_inner().unwrap();
    out.sort_by_key(|o| o.0);
    out.into_iter()
        .filter_map(|(_, cell, lines)| {
            debug.extend(lines);
            cell
        })
        .collect()
}

// ------------------------------------------------------------------ gem tab

/// Icons of the three kinds of uncut gems.
fn gem_icons<'a>(eco: &EconomyData, icons: &'a Icons) -> Vec<(&'static str, &'a image::RgbaImage)> {
    ["Skill", "Support", "Spirit"]
        .into_iter()
        .filter_map(|k| Some((k, icons.get(&eco.in_category("UncutGems").find(|e| e.name.starts_with(&format!("Uncut {k} Gem")))?.icon)?)))
        .collect()
}

/// Uncut gems of the gem tab, in rows below headings like "Level 19".
fn gem_tab(img: &Image, origin: (i32, i32), eco: &EconomyData, icons: &Icons, s: f32, debug: &mut Vec<String>) -> Option<Vec<StashCell>> {
    let (x0, y0) = ((28.0 * s) as u32, (185.0 * s) as u32);
    let crop = img.crop(x0, y0, (130.0 * s) as u32, (570.0 * s) as u32);
    let mut heads: Vec<(f32, u32)> = crate::ocr::recognize(&crop, 2.0 / s)
        .ok()?
        .into_iter()
        .filter_map(|l| {
            let text = l.text.to_lowercase();
            let level = text.strip_prefix("level")?.trim().replace(['l', 'i', '|'], "1").replace('o', "0").parse().ok()?;
            Some((l.y + l.h / 2.0 + y0 as f32, level))
        })
        .collect();
    if heads.len() < 2 {
        return None;
    }
    heads.sort_by(|a, b| a.0.total_cmp(&b.0));
    let kinds = gem_icons(eco, icons);
    let mut cells = Vec::new();
    for (i, &(y, level)) in heads.iter().enumerate() {
        let end = heads.get(i + 1).map_or(745.0 * s, |h| h.0 - 14.0 * s);
        let mut row = y + 38.0 * s;
        while row + 18.0 * s < end {
            for col in 0..12 {
                let at = ((54.0 + 48.0 * col as f32) * s, row);
                let text = Text { count: 0.0, level: true };
                let best = kinds.iter().map(|(k, icon)| (compare_near(img, icon, at.0, at.1, (47.0 * s, 47.0 * s), text, s), *k)).max_by(|a, b| a.0 .0.total_cmp(&b.0 .0));
                let Some(((fit, contrast), kind)) = best else { continue };
                if contrast < MIN_CONTRAST || fit < MIN_FIT {
                    continue;
                }
                // support gems all lie below "Level 1", whatever their own level is
                let level = roman_level(img, at.0, at.1, s).unwrap_or(level);
                let name = format!("Uncut {kind} Gem (Level {level})");
                debug.push(format!("({:4.0},{:4.0}) fit {fit:.2} contrast {contrast:.2} {name}", at.0, at.1));
                if let Some(e) = eco.find(&name) {
                    cells.push(StashCell::new(&name, Some(e.clone()), Some(1), at, origin));
                }
            }
            row += 48.0 * s;
        }
    }
    Some(cells)
}

// ------------------------------------------------------------------ the scan

/// Name of the open tab: its text is brighter than that of the others. None if something covers it.
pub fn tab_name(img: &Image) -> Option<String> {
    let s = img.h as f32 / REF_H;
    let (x0, y0) = ((38.0 * s) as u32, (92.0 * s) as u32);
    let crop = img.crop(x0, y0, (566.0 * s) as u32, (38.0 * s) as u32);
    let mut open = None;
    for l in crate::ocr::recognize(&crop, 2.5 / s).ok()? {
        let mut green: Vec<u8> = Vec::new();
        for y in l.y as u32..((l.y + l.h) as u32).min(crop.h) {
            green.extend((l.x as u32..((l.x + l.w) as u32).min(crop.w)).map(|x| crop.bgra[((y * crop.w + x) * 4 + 1) as usize]));
        }
        green.sort_unstable();
        // 208 for the open tab, 176 for the others, 255 for a tooltip over the tabs
        match green.get(green.len() * 95 / 100) {
            Some(231..) => return None,
            Some(195..) => open = open.or(Some(l.text.trim().to_string())),
            _ => {}
        }
    }
    // half hidden names are read as "AUGMr--"
    open.filter(|t| t.chars().any(char::is_alphanumeric) && !t.contains(['•', '…', '.']) && !t.contains("--"))
}

/// `img` = capture of the game client area, `origin` = its screen position.
pub fn scan(img: &Image, origin: (i32, i32), eco: &EconomyData) -> Result<StashScan, String> {
    let s = img.h as f32 / REF_H;
    let t = std::time::Instant::now();
    let icons = icons(eco);
    let load = t.elapsed();
    if icons.is_empty() {
        return Err("Keine Item-Icons verfügbar (Internetverbindung?)".into());
    }
    let mut lines = Vec::new();
    let (page, fit) = open_page(img, eco, &icons, s);
    let (title, cells) = if fit >= MIN_PAGE {
        (PAGES[page].0, special_tab(img, origin, eco, &icons, page, s, &mut lines))
    } else {
        let cells = normal_tab(img, origin, eco, &icons, s, &mut lines);
        // the gem tab has other slots, but one of its gems can lie in the grid of a normal tab by chance
        let only_gems = cells.iter().all(|c| c.item.as_ref().is_some_and(|i| i.category == "UncutGems"));
        match only_gems.then(|| gem_tab(img, origin, eco, &icons, s, &mut lines)).flatten() {
            Some(gems) => ("Gems", gems),
            None => ("", cells),
        }
    };
    let tab = tab_name(img);
    lines.insert(0, format!("page {title:?} (best {} {fit:.2}), tab {tab:?}, icons {load:?}, all {:?}", PAGES[page].0, t.elapsed()));
    log::info!("stash scan: {}", lines[0]);
    Ok(StashScan { owned: cells.clone(), cells, slot: SLOT * s, page: title.into(), tab, debug_lines: lines, ..Default::default() })
}

// ------------------------------------------------------------------ what the tabs were worth

/// Value of a stash tab when it was last looked at.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TabValue {
    pub tab: String,
    /// kind of special tab, also tells the pages of one tab apart ("Runen", "Soul Cores")
    pub page: String,
    pub div: f64,
    /// different items
    pub items: usize,
    /// seconds since 1970
    pub at: u64,
}

fn values_path(league: &str) -> std::path::PathBuf {
    let slug: String = league.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    crate::settings::data_dir().join(format!("stash-{}.json", slug.to_lowercase()))
}

pub fn load_values(league: &str) -> Vec<TabValue> {
    std::fs::read(values_path(league)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

pub fn save_values(league: &str, values: &[TabValue]) {
    if let Ok(json) = serde_json::to_vec_pretty(values) {
        let path = values_path(league);
        let tmp = path.with_extension("tmp");
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(tmp, path);
        }
    }
}

/// Replaces the value of the same tab, or adds it. A normal tab without anything tradable is only
/// updated: a tab for belts does not belong in the list.
pub fn remember(values: &mut Vec<TabValue>, scan: &StashScan, at: u64) {
    // a tooltip can hide the name: then it is the special tab of this kind we already know
    // (the five pages of the augment tab belong together)
    let augment = |p: &str| ["Runen", "Runen 2", "Soul Cores", "Idole", "Ancient Augments"].contains(&p);
    let known = || {
        let named = |v: &&TabValue| v.tab != v.page;
        let same = values.iter().filter(named).find(|v| !scan.page.is_empty() && v.page == scan.page);
        same.or_else(|| values.iter().filter(named).find(|v| augment(&v.page) && augment(&scan.page))).map(|v| v.tab.clone())
    };
    let Some(tab) = scan.tab.clone().or_else(known).or_else(|| (!scan.page.is_empty()).then(|| scan.page.clone())) else { return };
    // seen before without its name
    values.retain(|v| tab == scan.page || v.page != scan.page || v.tab != v.page || v.page.is_empty());
    if scan.owned.is_empty() && scan.page.is_empty() && !values.iter().any(|v| v.tab == tab && v.page.is_empty()) {
        return;
    }
    let mut names: Vec<&str> = scan.owned.iter().map(|c| c.name.as_str()).collect();
    names.sort_unstable();
    names.dedup();
    let new = TabValue { tab, page: scan.page.clone(), div: scan.total(), items: names.len(), at };
    match values.iter_mut().find(|v| v.tab == new.tab && v.page == new.page) {
        Some(v) => *v = new,
        None => values.push(new),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slot_table_is_complete() {
        let count = |t: &str| PAGES.iter().find(|p| p.0 == t).map_or(0, |p| p.1.len());
        assert_eq!((count("Currency"), count("Catalysts"), PAGES.len()), (51, 29, 12));
        assert!(PAGES.iter().flat_map(|p| &p.1).all(|s| (30.0..640.0).contains(&s.x) && (140.0..740.0).contains(&s.y)));
        // every special tab can hold an item only once
        for (title, slots) in PAGES.iter() {
            let mut names: Vec<_> = slots.iter().filter(|s| s.names.len() == 1).map(|s| s.names[0]).collect();
            let n = names.len();
            names.sort_unstable();
            names.dedup();
            assert_eq!(names.len(), n, "{title}");
        }
    }

    #[test]
    fn reads_drawn_numbers() {
        assert_eq!(DIGITS.iter().map(|d| d.value).collect::<Vec<_>>(), (0..10).collect::<Vec<u32>>());
        let empty = Image { w: 1920, h: 1080, bgra: vec![20; 1920 * 1080 * 4] };
        assert_eq!(read_count(&empty, 300.0, 300.0), None);
    }

    #[test]
    fn roman_numbers() {
        assert_eq!([4, 9, 14, 18, 19, 20].map(roman), ["IV", "IX", "XIV", "XVIII", "XIX", "XX"]);
    }

    #[test]
    fn reads_the_level_of_gems() {
        for level in 1..=20 {
            let mut img = Image { w: 100, h: 1080, bgra: vec![0; 100 * 1080 * 4] };
            let mut left = 32;
            for c in roman(level).chars() {
                let (_, next, rows) = ROMAN.iter().find(|r| r.0 == c).unwrap();
                for (y, row) in rows.iter().enumerate() {
                    for (x, b) in row.bytes().enumerate().filter(|(_, b)| *b != b'.') {
                        let i = ((510 + y) * 100 + left + x) * 4;
                        img.bgra[i..i + 3].fill(if b == b'#' { 255 } else { 128 });
                    }
                }
                left += next;
            }
            assert_eq!(roman_level(&img, 50.0, 500.0, 1.0), Some(level));
        }
        assert_eq!(roman_level(&Image { w: 100, h: 1080, bgra: vec![0; 100 * 1080 * 4] }, 50.0, 500.0, 1.0), None);
    }

    #[test]
    fn remembers_the_latest_value_per_tab() {
        let entry = PriceEntry { name: "Chaos Orb".into(), div: 0.5, icon: String::new(), category: String::new(), change: None, base_type: String::new(), listings: 0, spark: vec![], volume: 0.0 };
        let scan = |tab: Option<&str>, page: &str, count| StashScan {
            owned: vec![StashCell::new("Chaos Orb", Some(entry.clone()), Some(count), (0.0, 0.0), (0, 0))],
            page: page.into(),
            tab: tab.map(Into::into),
            ..Default::default()
        };
        let mut v = Vec::new();
        remember(&mut v, &scan(Some("Gringotts"), "Currency", 10), 1);
        remember(&mut v, &scan(Some("AUGMENTS"), "Runen", 1), 2);
        remember(&mut v, &scan(Some("AUGMENTS"), "Soul Cores", 1), 3);
        assert_eq!(v.len(), 3);
        // name hidden by a tooltip: same tab as before
        remember(&mut v, &scan(None, "Currency", 4), 5);
        assert_eq!((v.len(), v[0].div, v[0].at, v[0].tab.as_str()), (3, 2.0, 5, "Gringotts"));
        // another page of the augment tab, name hidden
        remember(&mut v, &scan(None, "Idole", 1), 5);
        assert_eq!((v.len(), v[3].tab.as_str()), (4, "AUGMENTS"));
        v.pop();
        // first seen without a name, then with it
        remember(&mut v, &scan(None, "Gems", 1), 5);
        assert_eq!(v[3].tab, "Gems");
        remember(&mut v, &scan(Some("My gems"), "Gems", 1), 5);
        assert_eq!((v.len(), v[3].tab.as_str()), (4, "My gems"));
        v.pop();
        // nothing tradable: not listed, but a known tab gets emptied
        let nothing = |tab: &str| StashScan { tab: Some(tab.into()), ..Default::default() };
        remember(&mut v, &nothing("BELTS"), 6);
        assert_eq!(v.len(), 3);
        // unknown normal tab: nothing to remember it by
        remember(&mut v, &scan(None, "", 4), 6);
        assert_eq!(v.len(), 3);
    }

    /// Which items a slot shows, to add the slots of another special tab:
    /// SHOT=<screenshot> ECONOMY=<economy3-....json> SLOTS="x,y x,y,B ..." cargo test fitting_items -- --ignored --nocapture
    #[test]
    #[ignore]
    fn fitting_items() {
        let env = |k: &str| std::env::var(k).unwrap();
        let mut eco: EconomyData = serde_json::from_str(&std::fs::read_to_string(env("ECONOMY")).unwrap()).unwrap();
        eco.build_index();
        let rgba = image::open(env("SHOT")).unwrap().to_rgba8();
        let bgra = rgba.pixels().flat_map(|p| [p.0[2], p.0[1], p.0[0], 255]).collect();
        let img = Image { w: rgba.width(), h: rgba.height(), bgra };
        let icons = icons(&eco);
        for slot in env("SLOTS").split_whitespace() {
            let v: Vec<&str> = slot.split(',').collect();
            let (x, y): (f32, f32) = (v[0].parse().unwrap(), v[1].parse().unwrap());
            let size = if v.len() > 2 { (2.0 * ICON, 2.0 * ICON) } else { (ICON, ICON) };
            let mut fits: Vec<_> = icons.iter().map(|(url, icon)| (compare_near(&img, icon, x, y, size, COUNT, 1.0), url)).collect();
            fits.sort_by(|a, b| b.0 .0.total_cmp(&a.0 .0));
            let text: Vec<String> = fits.iter().take(4).map(|((f, c), u)| format!("{f:.2} c{c:.2} {}", eco.items.iter().filter(|e| e.icon == **u).map(|e| e.name.as_str()).collect::<Vec<_>>().join(" / "))).collect();
            println!("{slot} {:?} | {}", read_count(&img, x, y).map(|c| c.0), text.join(" | "));
        }
    }
}
