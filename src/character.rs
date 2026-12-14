//! Reads level and attributes from the game's character panel (key C): left side of the screen,
//! "Level 74 Deadeye" on the left and "Strength 66 / Dexterity 159 / Intelligence 62" on the right.

use crate::capture::Image;
use crate::gamedata::similarity;
use crate::ocr::{self, OcrLine};
use crate::settings::{Character, Panel};

/// The header of the panel as fractions of the game height (the panel is docked to the left edge
/// and scales with the height only).
const X: (f32, f32) = (0.0, 0.62);
const Y: (f32, f32) = (0.08, 0.20);
/// OCR runs at several sizes; a number only counts if two of them agree.
const TEXT_HEIGHTS: [f32; 4] = [2160.0, 2700.0, 3240.0, 3780.0];

/// A number as read by the OCR, with the usual mix-ups repaired ("I59" -> 159).
fn number(tok: &str) -> Option<u32> {
    let t = tok.trim_matches(|c: char| !c.is_alphanumeric());
    if t.is_empty() || t.len() > 4 || !t.chars().any(|c| c.is_ascii_digit()) {
        return None;
    }
    let fixed: String = t
        .chars()
        .map(|c| match c {
            'O' | 'o' | 'Q' | 'D' => '0',
            'I' | 'l' | 'i' => '1',
            'S' | 's' => '5',
            'B' => '8',
            'Z' | 'z' => '2',
            c => c,
        })
        .collect();
    fixed.parse().ok()
}

/// [level, strength, dexterity, intelligence]
fn parse(lines: &[OcrLine]) -> [Option<u32>; 4] {
    const NAMES: [&str; 4] = ["level", "strength", "dexterity", "intelligence"];
    let mut out = [None; 4];
    for l in lines {
        let toks: Vec<&str> = l.text.split_whitespace().collect();
        for (i, tok) in toks.iter().enumerate() {
            let word = tok.to_lowercase();
            let Some(n) = NAMES.iter().position(|n| similarity(n, &word) >= 0.7) else { continue };
            // the number follows in the same line, or is a line of its own at the same height
            let same = toks.get(i + 1).and_then(|t| number(t));
            let right = || {
                let (cy, end) = (l.y + l.h / 2.0, l.x + l.w);
                lines
                    .iter()
                    .filter(|o| o.x >= end - 2.0 && (o.y + o.h / 2.0 - cy).abs() < l.h * 0.6)
                    .min_by(|a, b| a.x.total_cmp(&b.x))
                    .and_then(|o| o.text.split_whitespace().next().and_then(number))
            };
            let value = same.or_else(|| if i + 1 == toks.len() { right() } else { None });
            out[n] = out[n].or(value.filter(|v| *v > 0 && (n > 0 || *v <= 100)));
        }
    }
    out
}

/// The attribute block with the wide gap between names and numbers removed: the Windows OCR skips
/// a short number that stands alone ("66"), but reads "STRENGTH 66".
fn attribute_block(img: &Image, lines: &[OcrLine], h: f32) -> Option<Image> {
    // any of the three names tells where the block is (rows are 0.0224 x game height apart)
    let (row, l) = lines.iter().find_map(|l| {
        let word = l.text.split_whitespace().next()?.to_lowercase();
        ["strength", "dexterity", "intelligence"].iter().position(|n| similarity(n, &word) >= 0.7).map(|i| (i, l))
    })?;
    let x = l.x - 0.004 * h;
    let y = l.y - (row as f32 * 0.0224 + 0.008) * h;
    let px = |v: f32| v.max(0.0) as u32;
    let names = img.crop(px(x), px(y), px(0.094 * h), px(0.074 * h));
    let numbers = img.crop(px(x + 0.114 * h), px(y), px(0.048 * h), px(0.074 * h));
    (names.h == numbers.h).then(|| names.beside(&numbers))
}

/// None = the character panel is not open (or not readable).
pub fn scan(game: &Image) -> Result<Option<Character>, String> {
    let h = game.h as f32;
    let px = |v: f32| (v * h) as u32;
    let img = game.crop(px(X.0), px(Y.0), px(X.1 - X.0), px(Y.1 - Y.0));
    let mut votes: [Vec<u32>; 4] = Default::default();
    for (i, t) in TEXT_HEIGHTS.iter().enumerate() {
        let lines = ocr::recognize(&img, t / h)?;
        let mut reads = vec![parse(&lines)];
        if let Some(block) = attribute_block(&img, &lines, h) {
            reads.push(parse(&ocr::recognize(&block, t / h)?));
        }
        log::debug!("character scan x{:.1}: {reads:?}", t / h);
        for got in reads {
            for (v, g) in votes.iter_mut().zip(got) {
                v.extend(g);
            }
        }
        // usual case, panel not open: nothing found, no second try needed
        if votes.iter().all(|v| v.is_empty()) && i == 0 {
            return Ok(None);
        }
        if let Some(c) = decide(&votes) {
            return Ok(Some(c));
        }
    }
    Ok(None)
}

/// Life, defences and resistances further down on the panel. Best effort: every value needs two equal
/// readings, the rest stays None.
pub fn scan_panel(game: &Image) -> Result<Panel, String> {
    let h = game.h as f32;
    let top = 0.22 * h;
    let img = game.crop(0, top as u32, (0.62 * h) as u32, (0.33 * h) as u32);
    let mut votes: [Vec<i32>; 8] = Default::default();
    for t in [1620.0, 2160.0, 2700.0, 3240.0] {
        for (v, got) in votes.iter_mut().zip(parse_panel(&ocr::recognize(&img, t / h)?, h)) {
            v.extend(got);
        }
    }
    let pick = |v: &Vec<i32>| v.iter().copied().find(|x| v.iter().filter(|y| *y == x).count() >= 2);
    let num = |i: usize| pick(&votes[i]).map(|v| v.max(0) as u32);
    Ok(Panel {
        life: num(0).filter(|v| *v > 0),
        es: num(1),
        armour: num(2).filter(|v| *v <= 100),
        evasion: num(3).filter(|v| *v <= 100),
        res: [4, 5, 6, 7].map(|i| pick(&votes[i]).filter(|v| (-200..=300).contains(v))),
    })
}

/// [life, energy shield, armour, evasion, fire, cold, lightning, chaos]
fn parse_panel(lines: &[OcrLine], h: f32) -> [Option<i32>; 8] {
    let center = |l: &OcrLine| (l.x + l.w / 2.0, l.y + l.h / 2.0);
    let is = |l: &OcrLine, name: &str| similarity(&l.text.to_lowercase(), name) >= 0.75;
    // "1315" below "LIFE", "47%" below "EVASION"
    let below = |name: &str| {
        let (cx, cy) = lines.iter().find(|l| is(l, name)).map(center)?;
        lines
            .iter()
            .filter(|l| {
                let (x, y) = center(l);
                (x - cx).abs() < 0.04 * h && y > cy + 0.012 * h && y < cy + 0.036 * h
            })
            .find_map(|l| number(l.text.trim().trim_end_matches('%')))
            .map(|v| v as i32)
    };
    // "51% (51%)" right of "FIRE": the second number is the uncapped value
    let right = |name: &str| {
        let label = lines.iter().find(|l| l.text.split_whitespace().next().is_some_and(|w| similarity(&w.to_lowercase(), name) >= 0.75))?;
        let cy = center(label).1;
        let same_row = lines.iter().filter(|l| (center(l).1 - cy).abs() < 0.008 * h && l.x >= label.x && l.x < label.x + 0.2 * h);
        same_row.flat_map(|l| l.text.split_whitespace()).filter(|t| t.contains('%')).filter_map(signed).last()
    };
    [below("life"), below("energy shield"), below("armour"), below("evasion"), right("fire"), right("cold"), right("lightning"), right("chaos")]
}

/// "(-20%)" -> -20
fn signed(t: &str) -> Option<i32> {
    let t = t.trim_matches(['(', ')']);
    let v = number(t.trim_end_matches('%').trim_start_matches('-'))? as i32;
    Some(if t.starts_with('-') { -v } else { v })
}

/// All four numbers must have been read the same way twice.
fn decide(votes: &[Vec<u32>; 4]) -> Option<Character> {
    let pick = |v: &Vec<u32>| v.iter().copied().find(|x| v.iter().filter(|y| *y == x).count() >= 2);
    Some(Character { level: pick(&votes[0])?, strength: pick(&votes[1])?, dexterity: pick(&votes[2])?, intelligence: pick(&votes[3])? })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str, x: f32, y: f32, w: f32) -> OcrLine {
        OcrLine { text: text.into(), x, y, w, h: 12.0 }
    }

    #[test]
    fn parses_panel() {
        let l = [
            line("LEVEL 74 DEADEYE", 76.0, 134.0, 170.0),
            line("STRENGTH", 413.0, 134.0, 68.0),
            line("66", 540.0, 135.0, 16.0),
            line("DEXTERITY I59", 413.0, 157.0, 150.0),
            line("INTELLIGENCE", 413.0, 181.0, 92.0),
            line("62", 540.0, 182.0, 16.0),
        ];
        assert_eq!(parse(&l), [Some(74), Some(66), Some(159), Some(62)]);
        // item text elsewhere must not count: no number next to the word
        assert_eq!(parse(&[line("+29 to Dexterity", 0.0, 0.0, 90.0), line("66", 200.0, 80.0, 10.0)]), [None; 4]);
    }

    #[test]
    fn parses_life_and_resistances() {
        let l = [
            line("LIFE", 96.0, 271.0, 24.0),
            line("1315", 92.0, 296.0, 30.0),
            line("ENERGY SHIELD", 208.0, 271.0, 100.0),
            line("401", 246.0, 296.0, 22.0),
            line("EVASION", 304.0, 378.0, 55.0),
            line("47%", 318.0, 402.0, 29.0),
            line("ARMOUR", 147.0, 378.0, 59.0),
            line("FIRE", 115.0, 483.0, 26.0),
            line("51% (51%)", 234.0, 482.0, 72.0),
            line("COLD", 396.0, 482.0, 36.0),
            line("(-20%)", 550.0, 483.0, 39.0),
            line("LIGHTNING 75% (82%)", 115.0, 540.0, 190.0),
            line("CHAOS", 396.0, 540.0, 46.0),
        ];
        assert_eq!(parse_panel(&l, 1070.0), [Some(1315), Some(401), None, Some(47), Some(51), Some(-20), Some(82), None]);
    }

    #[test]
    fn needs_two_equal_readings() {
        assert!(decide(&[vec![74, 74], vec![66, 66], vec![159, 169], vec![62, 62]]).is_none());
        let c = decide(&[vec![74, 74], vec![66, 66], vec![159, 169, 159], vec![62, 62]]).unwrap();
        assert_eq!((c.level, c.dexterity), (74, 159));
    }
}

/// Every single reading, for `--test-scan character`.
pub fn report(game: &Image) -> Result<String, String> {
    let h = game.h as f32;
    let px = |v: f32| (v * h) as u32;
    let img = game.crop(px(X.0), px(Y.0), px(X.1 - X.0), px(Y.1 - Y.0));
    let mut out = String::new();
    for t in TEXT_HEIGHTS {
        let lines = ocr::recognize(&img, t / h)?;
        let block = attribute_block(&img, &lines, h).map(|b| ocr::recognize(&b, t / h)).transpose()?;
        out += &format!("{t}: {:?} block {:?}\n", parse(&lines), block.map(|b| parse(&b)));
    }
    Ok(out)
}
