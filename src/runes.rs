//! Rune Rewards (Verisium "Runeshape Combinations") scanner.
//!
//! The panel on the left lists rewards as text ("6x Arcanist's Etcher", "1x Greater Storm Rune"), and on
//! bigger runestones also skill gems ("Skill Level 20: Conductive Runes", "Support: Concussive Runes").
//! We OCR the left part of the screen, parse quantity + name, look the name up in the market data
//! and return one value per row together with the row's screen position, so the overlay can put a
//! value badge right next to every row. poe.ninja has no prices for skill gems: those rows are priced
//! afterwards on the trade site (see `gem_price`).

use crate::capture::Image;
use crate::economy::{EconomyData, PriceEntry};
use crate::gamedata::similarity;
use crate::win::Rect;

/// A skill or support gem as reward.
#[derive(Clone, Debug, PartialEq)]
pub struct GemReward {
    /// name as the trade site knows it
    pub name: String,
    pub level: u32,
    pub support: bool,
}

#[derive(Clone, Debug)]
pub enum GemPrice {
    Pending,
    Done(Option<f64>),
    Failed(String),
}

#[derive(Clone, Debug)]
pub struct RuneRow {
    pub qty: u32,
    pub ocr_name: String,
    pub item: Option<PriceEntry>,
    pub gem: Option<GemReward>,
    pub gem_price: GemPrice,
    /// total value of the row in divines (qty * unit price)
    pub value_div: Option<f64>,
    /// vertical centre of the row in screen pixels
    pub y: i32,
    pub h: i32,
}

#[derive(Clone, Debug)]
pub struct RuneScan {
    /// tells the trade-site prices of this scan from those of an older one
    pub id: u64,
    pub rows: Vec<RuneRow>,
    /// right edge of the reward texts (screen pixels) - badges go right of it
    pub text_right: i32,
    pub found_title: bool,
    /// raw OCR lines (for the --test-scan report)
    pub debug_lines: Vec<String>,
}

/// "6x Arcanist's Etcher" -> (6, "Arcanist's Etcher"); tolerant to OCR noise in front.
pub fn parse_row(line: &str) -> Option<(u32, String)> {
    // OCR often reads the small "1x" as "IX", "lx", "tx" or "|x"
    let fixed: Vec<String> = line
        .split_whitespace()
        .map(|t| {
            let c: Vec<char> = t.chars().collect();
            if c.len() == 2 && matches!(c[0], 'I' | 'l' | '|' | 't' | 'i' | '!' | 'L' | 'T') && matches!(c[1], 'x' | 'X' | '×') {
                "1x".to_string()
            } else {
                t.to_string()
            }
        })
        .collect();
    // drop 1-2 character OCR crumbs at the end ("Etcher f", "Rune 'f")
    let mut tokens = fixed;
    while tokens.len() > 2 && tokens.last().is_some_and(|t| t.chars().filter(|c| c.is_alphanumeric()).count() <= 2) {
        tokens.pop();
    }
    let line = tokens.join(" ");
    let chars: Vec<char> = line.chars().collect();
    for i in 0..chars.len() {
        if !chars[i].is_ascii_digit() || (i > 0 && chars[i - 1].is_ascii_digit()) {
            continue;
        }
        let mut j = i;
        while j < chars.len() && chars[j].is_ascii_digit() {
            j += 1;
        }
        // optional space, then x / X / ×
        let mut k = j;
        while k < chars.len() && chars[k] == ' ' {
            k += 1;
        }
        if k < chars.len() && matches!(chars[k], 'x' | 'X' | '×') {
            let qty: u32 = chars[i..j].iter().collect::<String>().parse().ok()?;
            let name: String = chars[k + 1..].iter().collect::<String>().trim().trim_end_matches(['.', ',']).to_string();
            if qty > 0 && qty < 1000 && name.len() >= 3 && name.chars().any(|c| c.is_alphabetic()) {
                return Some((qty, name));
            }
        }
    }
    None
}

/// "Skill Level 20: Conductive Runes" -> ("Conductive Runes", 20, false), "Skill: Repulsion" -> level 1,
/// "Support: Concussive Runes" -> support. Tolerant to OCR noise ("-k skill 20: Eternal March").
pub fn parse_gem_row(line: &str) -> Option<(String, u32, bool)> {
    let lower = line.to_lowercase();
    let (support, after) = if let Some(i) = lower.find("support") {
        (true, &line[i + "support".len()..])
    } else {
        let i = lower.find("skill")?;
        (false, &line[i + "skill".len()..])
    };
    let colon = after.find(':')?;
    let head = after[..colon].to_lowercase();
    // only "level" and the level number may stand between "Skill" and the colon
    let rest = head.replace("level", "");
    if !rest.chars().all(|c| c.is_ascii_digit() || c.is_whitespace() || matches!(c, 'l' | 'i' | '|')) {
        return None;
    }
    let level = rest.chars().filter(|c| c.is_ascii_digit()).collect::<String>().parse().unwrap_or(1);
    let name = after[colon + 1..].trim().trim_end_matches(['.', ',']).to_string();
    (name.len() >= 3 && level <= 40).then_some((name, level, support))
}

fn norm(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric() || *c == ' ').collect::<String>().to_lowercase()
}

/// Best market entry for an OCR'd name.
pub fn match_item<'a>(eco: &'a EconomyData, name: &str) -> Option<&'a PriceEntry> {
    match_item_min(eco, name, 0.72)
}

fn match_item_min<'a>(eco: &'a EconomyData, name: &str, min: f32) -> Option<&'a PriceEntry> {
    if let Some(e) = eco.find(name) {
        return Some(e);
    }
    let target = norm(name);
    let mut best: Option<(&PriceEntry, f32)> = None;
    for e in &eco.items {
        // plural forms ("Etchers") and OCR noise are handled by the fuzzy score
        let s = similarity(&target, &norm(&e.name));
        if best.map_or(true, |(_, b)| s > b) {
            best = Some((e, s));
        }
    }
    best.filter(|(_, s)| *s >= min).map(|(e, _)| e)
}

/// `img` = capture of the game client area, `origin` = its screen position.
pub fn scan(img: &Image, origin: (i32, i32), eco: &EconomyData) -> Result<RuneScan, String> {
    // the panel lives in the left ~45 % of the screen, upper ~75 %
    let region = Rect { x: 0, y: 0, w: (img.w as f32 * 0.45) as i32, h: (img.h as f32 * 0.75) as i32 };
    let crop = img.crop(0, 0, region.w as u32, region.h as u32);
    let upscale = if img.h <= 1200 { 1.6 } else { 1.2 };
    let mut lines = crate::ocr::recognize(&crop, upscale)?;
    let has_rows = |lines: &[crate::ocr::OcrLine]| lines.iter().any(|l| parse_row(&l.text).is_some() || parse_gem_row(&l.text).is_some());
    // with only two or three rewards Windows sometimes reads none of them: try other sizes
    for factor in [1.25, 0.8, 1.6] {
        if has_rows(&lines) {
            break;
        }
        let again = crate::ocr::recognize(&crop, upscale * factor)?;
        if has_rows(&again) {
            lines = again;
        }
    }

    let found_title = lines.iter().any(|l| {
        let t = l.text.to_lowercase();
        t.contains("runeshape") || t.contains("combination")
    });

    let mut rows = Vec::new();
    let mut text_right = 0f32;
    let mut row = |l: &crate::ocr::OcrLine, qty: u32, name: String, item: Option<PriceEntry>, gem: Option<GemReward>| {
        text_right = text_right.max(l.x + l.w);
        RuneRow {
            value_div: item.as_ref().map(|e| e.div * qty as f64),
            gem_price: if gem.is_some() { GemPrice::Pending } else { GemPrice::Done(None) },
            qty,
            ocr_name: name,
            item,
            gem,
            y: origin.1 + (l.y + l.h / 2.0) as i32,
            h: l.h as i32,
        }
    };
    let mut loose = Vec::new();
    let mut edges = Vec::new();
    for l in &lines {
        if parse_row(&l.text).is_some() || parse_gem_row(&l.text).is_some() {
            edges.push(l.x + l.w);
        }
        if let Some((qty, name)) = parse_row(&l.text) {
            let item = match_item(eco, &name).cloned();
            rows.push(row(l, qty, name, item, None));
        } else if let Some((name, level, support)) = parse_gem_row(&l.text) {
            let known = crate::trade::match_type(&name).unwrap_or(name.clone());
            let gem = GemReward { name: known, level: if support { 0 } else { level }, support };
            rows.push(row(l, 1, name, None, Some(gem)));
        } else {
            loose.push(l);
        }
    }
    // rewards without a count ("Verisium Pile", "Uncut Skill Gem"): only lines that end where the others end
    if let Some(edge) = median(edges) {
        let s = img.h as f32 / 1080.0;
        let (tol, step) = (12.0 * s, (70.0 * s) as i32);
        let mut top = rows.iter().map(|r| r.y).min().unwrap_or(0);
        let mut bottom = rows.iter().map(|r| r.y).max().unwrap_or(0);
        // top to bottom, so a list of several such rows can grow row by row
        loose.sort_by(|a, b| a.y.total_cmp(&b.y));
        for l in loose {
            let y = origin.1 + (l.y + l.h / 2.0) as i32;
            let name = l.text.trim().to_string();
            if (l.x + l.w - edge).abs() > tol || y < top - step || y > bottom + step || name.len() < 4 || !name.chars().next().is_some_and(char::is_alphabetic) {
                continue;
            }
            top = top.min(y);
            bottom = bottom.max(y);
            // exact enough to trust, else shown with "?"
            let item = match_item_min(eco, &name, 0.85).cloned();
            rows.push(row(l, 1, name, item, None));
        }
    }
    rows.sort_by_key(|r| r.y);
    if rows.is_empty() {
        return Err(if found_title {
            "Runeshape-Fenster gefunden, aber keine Belohnungen gelesen".into()
        } else {
            "Kein Runeshape-Fenster gefunden – ist es geöffnet?".into()
        });
    }
    static SCANS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let id = SCANS.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
    let debug_lines = lines.iter().map(|l| format!("[{:.0},{:.0} {:.0}x{:.0}] {}", l.x, l.y, l.w, l.h, l.text)).collect();
    Ok(RuneScan { id, rows, text_right: origin.0 + text_right as i32, found_title, debug_lines })
}

fn median(mut v: Vec<f32>) -> Option<f32> {
    v.sort_by(|a, b| a.total_cmp(b));
    v.get(v.len() / 2).copied()
}

/// Trade-site value of a skill gem (median of the cheapest instant-buyout listings), cached for 20 minutes.
pub fn gem_price(league: &str, gem: &GemReward, eco: &EconomyData) -> Result<Option<f64>, String> {
    use std::collections::HashMap;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};
    static CACHE: Mutex<Option<HashMap<(String, String, u32), (Instant, Option<f64>)>>> = Mutex::new(None);
    let key = (league.to_string(), gem.name.clone(), gem.level);
    if let Some((at, v)) = CACHE.lock().unwrap().get_or_insert_with(HashMap::new).get(&key) {
        if at.elapsed() < Duration::from_secs(20 * 60) {
            return Ok(*v);
        }
    }
    let mut misc = serde_json::json!({ "corrupted": { "option": "false" } });
    if !gem.support {
        misc["gem_level"] = serde_json::json!({ "min": gem.level, "max": gem.level });
    }
    let query = serde_json::json!({
        "status": { "option": "securable" },
        "type": gem.name,
        "stats": [{ "type": "and", "filters": [] }],
        "filters": { "misc_filters": { "filters": misc } }
    });
    // background lookup: keeps a reserve of the trade limit for the user's own price checks
    let res = crate::trade::search_prio(league, query, Some(eco), crate::ratelimit::Priority::Low)?;
    CACHE.lock().unwrap().get_or_insert_with(HashMap::new).insert(key, (Instant::now(), res.estimate));
    Ok(res.estimate)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_gem_rows() {
        // real OCR output of a runestone with gems (Dec 2026)
        assert_eq!(parse_gem_row("Skill Level 20: Conductive Runes"), Some(("Conductive Runes".into(), 20, false)));
        assert_eq!(parse_gem_row("skill 20: Eternal March"), Some(("Eternal March".into(), 20, false)));
        assert_eq!(parse_gem_row("-k skill Level 20: Detonate Living"), Some(("Detonate Living".into(), 20, false)));
        assert_eq!(parse_gem_row("Skill: Repulsion"), Some(("Repulsion".into(), 1, false)));
        assert_eq!(parse_gem_row("Support: Concussive Runes"), Some(("Concussive Runes".into(), 1, true)));
        assert_eq!(parse_gem_row("Uncut Skill Gem"), None);
        assert_eq!(parse_gem_row("Verisium Pile"), None);
        assert_eq!(parse_gem_row("@ Svovatricepsss: WTS 4th sekhemas Trial"), None);
        assert_eq!(parse_gem_row("6x Arcanist's Etcher"), None);
    }

    #[test]
    fn parses_rows() {
        assert_eq!(parse_row("6x Arcanist's Etcher"), Some((6, "Arcanist's Etcher".into())));
        assert_eq!(parse_row("1x Greater Storm Rune"), Some((1, "Greater Storm Rune".into())));
        assert_eq!(parse_row("@ $ 1 x Resolve Rune"), Some((1, "Resolve Rune".into())));
        assert_eq!(parse_row("Runeshape Combinations"), None);
        // real OCR output from a 1.0 screenshot
        assert_eq!(parse_row("IX Greater Storm Rune"), Some((1, "Greater Storm Rune".into())));
        assert_eq!(parse_row("IX Greater Resolve Rune 'f"), Some((1, "Greater Resolve Rune".into())));
        assert_eq!(parse_row("tx Resolve Rune"), Some((1, "Resolve Rune".into())));
        assert_eq!(parse_row("6x Arcanist's Etcher f"), Some((6, "Arcanist's Etcher".into())));
    }
}

