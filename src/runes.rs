//! Rune Rewards (Verisium "Runeshape Combinations") scanner.
//!
//! The panel on the left lists rewards as text ("6x Arcanist's Etcher", "1x Greater Storm Rune").
//! We OCR the left part of the screen, parse quantity + name, look the name up in the market data
//! and return one value per row together with the row's screen position, so the overlay can put a
//! value badge right next to every row.

use crate::capture::Image;
use crate::economy::{EconomyData, PriceEntry};
use crate::gamedata::similarity;
use crate::win::Rect;

#[derive(Clone, Debug)]
pub struct RuneRow {
    pub qty: u32,
    pub ocr_name: String,
    pub item: Option<PriceEntry>,
    /// total value of the row in divines (qty * unit price)
    pub value_div: Option<f64>,
    /// vertical centre of the row in screen pixels
    pub y: i32,
    pub h: i32,
}

#[derive(Clone, Debug)]
pub struct RuneScan {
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

fn norm(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric() || *c == ' ').collect::<String>().to_lowercase()
}

/// Best market entry for an OCR'd name.
pub fn match_item<'a>(eco: &'a EconomyData, name: &str) -> Option<&'a PriceEntry> {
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
    best.filter(|(_, s)| *s >= 0.72).map(|(e, _)| e)
}

/// `img` = capture of the game client area, `origin` = its screen position.
pub fn scan(img: &Image, origin: (i32, i32), eco: &EconomyData) -> Result<RuneScan, String> {
    // the panel lives in the left ~45 % of the screen, upper ~75 %
    let region = Rect { x: 0, y: 0, w: (img.w as f32 * 0.45) as i32, h: (img.h as f32 * 0.75) as i32 };
    let crop = img.crop(0, 0, region.w as u32, region.h as u32);
    let upscale = if img.h <= 1200 { 1.6 } else { 1.2 };
    let lines = crate::ocr::recognize(&crop, upscale)?;

    let found_title = lines.iter().any(|l| {
        let t = l.text.to_lowercase();
        t.contains("runeshape") || t.contains("combination")
    });

    let mut rows = Vec::new();
    let mut text_right = 0f32;
    for l in &lines {
        let Some((qty, name)) = parse_row(&l.text) else { continue };
        let item = match_item(eco, &name).cloned();
        let value_div = item.as_ref().map(|e| e.div * qty as f64);
        text_right = text_right.max(l.x + l.w);
        rows.push(RuneRow {
            qty,
            ocr_name: name,
            item,
            value_div,
            y: origin.1 + (l.y + l.h / 2.0) as i32,
            h: l.h as i32,
        });
    }
    rows.sort_by_key(|r| r.y);
    if rows.is_empty() {
        return Err(if found_title {
            "Runeshape-Fenster gefunden, aber keine Belohnungen gelesen".into()
        } else {
            "Kein Runeshape-Fenster gefunden – ist es geöffnet?".into()
        });
    }
    let debug_lines = lines.iter().map(|l| format!("[{:.0},{:.0} {:.0}x{:.0}] {}", l.x, l.y, l.w, l.h, l.text)).collect();
    Ok(RuneScan { rows, text_right: origin.0 + text_right as i32, found_title, debug_lines })
}

#[cfg(test)]
mod tests {
    use super::*;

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
