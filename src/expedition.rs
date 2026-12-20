//! Expedition Help: what do the island rumours of "Uncharted Waters" mean, and which Saga is worth using?
//!
//! The popup over an unexplored spot of the ocean lists up to three rumours in a handwritten font that
//! Windows reads badly ("StnrÅriwker..."). There are only 20 rumours, so we read the popup at several
//! sizes and take the rumour that fits best.
//!
//! Islands, waystone tiers, area effects, saga texts and boss drops: poe2db (Dec 2026). Ratings: what the
//! guides by Gnejs/Jestra1220, aoeah, epoe and devilcat agree on; where they don't, the text says so.

use crate::capture::Image;
use crate::economy::EconomyData;
use crate::ocr::OcrLine;
use crate::win::Rect;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rating {
    Weak,
    Okay,
    Good,
    Top,
}

use Rating::*;

impl Rating {
    pub fn label(self) -> &'static str {
        match self {
            Top => "Top",
            Good => "Gut",
            Okay => "Okay",
            Weak => "Schwach",
        }
    }
}

#[derive(Debug)]
pub struct Rumour {
    pub text: &'static str,
    pub island: &'static str,
    /// lowest waystone tier (0 = no requirement known)
    pub tier: u32,
    pub rating: Rating,
    pub what: &'static str,
    /// valuable drops with a market price
    pub drops: &'static [&'static str],
    /// index into SAGAS: this island is that saga's boss
    pub saga: Option<usize>,
}

const fn isle(text: &'static str, island: &'static str, tier: u32, rating: Rating, what: &'static str, drops: &'static [&'static str]) -> Rumour {
    Rumour { text, island, tier, rating, what, drops, saga: None }
}

const fn boss(text: &'static str, island: &'static str, rating: Rating, what: &'static str, saga: usize) -> Rumour {
    Rumour { text, island, tier: SAGAS[saga].tier, rating, what, drops: SAGAS[saga].drops, saga: Some(saga) }
}

/// Best first.
pub static RUMOURS: [Rumour; 20] = [
    isle("Fallen stars...", "Moor of Fallen Skies", 6, Top, "Runestones mit sehr vielen Slots, laut Guides die beste Insel. Nimm deine stärksten Runen-Kombinationen.", &["Perfect Flux"]),
    isle("Crazed Chieftain...", "The Jade Isles", 6, Top, "Drei Manoki-Bosse mit Chance auf seltene Lineage-Gems. Keine Expedition, reiner Bosskampf.", &["Rakiata's Flow", "Kaom's Madness", "Tasalio's Rhythm", "Tawhoa's Tending"]),
    isle("Cold as ice...", "Frigid Bluffs", 6, Top, "Expedition im alten Stil mit eigenen Drops. In allen Guides weit oben.", &[]),
    boss("Origin of the fall...", "Obscure Island", Good, "Boss Olroth: Shattered Triskelion (Weg zum Pinnacle-Boss) und Chance auf sehr teure Uhtred-Gems.", OLROTH),
    boss("Stardrinker...", "Secluded Temple", Good, "Boss Uhtred: einmal pro Charakter die Depleted Mana Rune. Danach ist die Beute eher mager.", UHTRED),
    isle("Nothin' to drink...", "Stagnant Basin", 6, Good, "Viele Öle (Liquid Emotions). Solide und leicht zu verkaufen.", &[]),
    isle("Endless cliffs...", "Craggy Peninsula", 6, Good, "Mehr Item-Rarity und zusätzliche Rogue Exiles.", &[]),
    isle("Sulphite!", "Scorched Cay", 6, Good, "Mehr Item-Rarity.", &[]),
    isle("All that glitters...", "Castaway", 0, Good, "500–1000 % mehr Gold und Schätze, aber alle Items werden zu Gold. Gut, wenn du Gold brauchst.", &[]),
    boss("End of the circle...", "Sprawling Jungle", Okay, "Boss Medved: meist wenig, aber Chance auf Vorana's Siege.", MEDVED),
    isle("Unknown ruins...", "Exhumed Ruins", 6, Okay, "Precursor-Türme decken weiteres Meer ohne Logbook auf. Der Turm verbraucht eine aktive Saga.", &[]),
    isle("Somethin' fishy...", "Barren Atoll", 6, Okay, "Viel Gold und Perlen-Amulette.", &[]),
    isle("Wild roaming free...", "Lush Isle", 6, Okay, "Viel XP, gut zum Leveln. Beim genauen Bonus sind sich die Guides uneinig.", &[]),
    isle("Reflective waters...", "The Fractured Lake", 0, Okay, "Gespiegelte seltene Monster und der Fragmented Mirror, dazu Ringe. Guides uneinig: von stark bis schwach.", &[]),
    isle("Almost paradise.", "Untainted Paradise", 0, Okay, "200–400 % mehr XP, aber Monster droppen keine Items. Nur zum Leveln.", &[]),
    boss("The last to fall...", "Mournful Cliffside", Weak, "Boss Vorana: kein wertvoller Drop bekannt. Nur für Quest oder Bonus.", VORANA),
    isle("A good fellow...", "Moment of Zen", 0, Weak, "Friedlicher Ort mit einem Händler, der ein Unique anbietet. Meist wenig wert, kostet aber kaum Zeit.", &[]),
    isle("Warm but risky...", "Grazed Prairie", 6, Weak, "Extra-Monster, aber oft mühsam. Guides raten eher ab.", &[]),
    isle("It's dry at least...", "Sloughed Gully", 6, Weak, "Stärkere Monster ohne passenden Ausgleich.", &[]),
    isle("Bleak and awful...", "Bleached Shoals", 6, Weak, "Zusätzliche Strongboxes, sonst nichts Besonderes.", &[]),
];

#[derive(Debug)]
pub struct Saga {
    pub name: &'static str,
    pub boss: &'static str,
    pub tier: u32,
    /// permanent bonus according to one guide (epoe)
    pub bonus: &'static str,
    pub note: &'static str,
    /// confirmed drops of this boss
    pub drops: &'static [&'static str],
}

pub const OLROTH: usize = 0;
pub const MEDVED: usize = 1;
pub const UHTRED: usize = 2;
pub const VORANA: usize = 3;

pub const SAGAS: [Saga; 4] = [
    Saga {
        name: "Olroth's Saga",
        boss: "Olroth",
        tier: 14,
        bonus: "1 Weapon-Set-Passivpunkt",
        note: "Droppt die teuersten Expedition-Gems und Shattered Triskelions.",
        drops: &["Uhtred's Exodus", "Uhtred's Augury", "Uhtred's Omen", "Svalinn", "Heroic Tragedy", "Olroth's Resolve", "Shattered Triskelion"],
    },
    Saga {
        name: "Medved's Saga",
        boss: "Medved",
        tier: 11,
        bonus: "5 % mehr maximales Leben und Mana",
        note: "Einziger teurer Drop ist Vorana's Siege. Glückssache, dafür schon ab T11.",
        drops: &["Vorana's Siege"],
    },
    Saga {
        name: "Uhtred's Saga",
        boss: "Uhtred",
        tier: 14,
        bonus: "+10 maximaler Spirit",
        note: "Für die Depleted Mana Rune (einmal pro Charakter).",
        drops: &["Uhtred's Chalice", "Uhtred's Constellation", "Uhtred's Rite"],
    },
    Saga {
        name: "Vorana's Saga",
        boss: "Vorana",
        tier: 11,
        bonus: "5 % alle Elementar-Resistenzen",
        note: "Kein wertvoller Drop bekannt.",
        drops: &[],
    },
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Advice {
    /// the best drop is worth many sagas
    Use,
    Maybe,
    Sell,
    Unknown,
}

impl Advice {
    pub fn label(self) -> &'static str {
        match self {
            Advice::Use => "benutzen, wenn du den Boss schaffst",
            Advice::Maybe => "Ansichtssache",
            Advice::Sell => "eher verkaufen",
            Advice::Unknown => "kein Preis",
        }
    }
}

/// Cheapest variant of an item ("Svalinn" exists on several bases), in divines.
pub fn price(eco: &EconomyData, name: &str) -> Option<f64> {
    eco.variants(name).iter().map(|e| e.div).min_by(f64::total_cmp)
}

/// Compares what the saga sells for with its boss's best drop. Drop rates are not public.
pub fn advice(saga: &Saga, eco: &EconomyData) -> Advice {
    let Some(cost) = price(eco, saga.name) else { return Advice::Unknown };
    let best = saga.drops.iter().filter_map(|d| price(eco, d)).fold(0.0, f64::max);
    match best / cost.max(1e-9) {
        x if x >= 20.0 => Advice::Use,
        x if x >= 3.0 => Advice::Maybe,
        _ => Advice::Sell,
    }
}

// ------------------------------------------------------------------ scanning

#[derive(Clone, Debug)]
pub struct Hit {
    /// as read (shown for lines we could not match)
    pub ocr: String,
    pub rumour: Option<&'static Rumour>,
}

#[derive(Clone, Debug)]
pub struct Scan {
    pub hits: Vec<Hit>,
    /// "Expedition Logbook" or a quest logbook ("Uhtred's Logbook")
    pub logbook: Option<&'static str>,
    /// centre of the popup in screen pixels
    pub center_x: i32,
    pub debug_lines: Vec<String>,
}

const LOGBOOKS: [&str; 6] = ["Expedition Logbook", "Makoru's Logbook", "Medved's Logbook", "Vorana's Logbook", "Uhtred's Logbook", "Olroth's Logbook"];

impl Scan {
    pub fn quest_logbook(&self) -> Option<&'static str> {
        self.logbook.filter(|l| *l != LOGBOOKS[0])
    }

    /// (how good, sentence for the headline)
    pub fn verdict(&self) -> (Rating, &'static str) {
        let count = |min: Rating| self.hits.iter().filter_map(|h| h.rumour).filter(|r| r.rating >= min).count();
        match (count(Top), count(Good)) {
            _ if self.hits.iter().all(|h| h.rumour.is_none()) => (Okay, "Rumours nicht erkannt."),
            (1.., _) => (Top, "Lohnt sich sehr: eine Top-Insel ist dabei."),
            (_, 2..) => (Good, "Lohnt sich: mindestens zwei gute Inseln."),
            (_, 1) => (Okay, "Geht in Ordnung: eine gute Insel."),
            _ => (Weak, "Eher sparen: keine gute Insel dabei."),
        }
    }
}

/// Lower case letters only, with the usual misreadings of the handwriting undone.
fn norm(s: &str) -> Vec<char> {
    s.to_lowercase()
        .chars()
        .filter_map(|c| match c {
            'å' | 'ä' | 'á' | 'à' | 'â' => Some('a'),
            'ö' | 'ó' | '0' => Some('o'),
            'ü' | 'ú' => Some('u'),
            'é' | 'è' => Some('e'),
            '4' | '9' => Some('g'),
            '1' | '|' => Some('l'),
            'w' => Some('n'),
            c if c.is_ascii_lowercase() => Some(c),
            _ => None,
        })
        .collect()
}

/// 0..1: edit distance and shared letter pairs, averaged.
fn closeness(a: &str, b: &str) -> f32 {
    let (a, b) = (norm(a), norm(b));
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut diag = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let cost = (diag + (x != y) as usize).min(row[j] + 1).min(row[j + 1] + 1);
            diag = std::mem::replace(&mut row[j + 1], cost);
        }
    }
    let edit = 1.0 - row[b.len()] as f32 / a.len().max(b.len()) as f32;
    let (sa, sb): (String, String) = (a.iter().collect(), b.iter().collect());
    (edit + crate::gamedata::similarity(&sa, &sb)) / 2.0
}

/// The rumour that fits best to any reading of one line, if it is clearly ahead of the others.
fn match_rumour(readings: &[&str]) -> Option<&'static Rumour> {
    let mut scored: Vec<(f32, &'static Rumour)> =
        RUMOURS.iter().map(|r| (readings.iter().map(|t| closeness(t, r.text)).fold(0.0, f32::max), r)).collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0));
    (scored[0].0 >= 0.45 && scored[0].0 - scored[1].0 >= 0.1).then_some(scored[0].1)
}

fn mid(l: &OcrLine) -> (f32, f32) {
    (l.x + l.w / 2.0, l.y + l.h / 2.0)
}

/// `img` = capture of the game client area, `origin` = its screen position.
pub fn scan(img: &Image, origin: (i32, i32)) -> Result<Scan, String> {
    let h = img.h as f32;
    let not_found = || "Kein „Uncharted Waters“-Fenster gefunden. Öffne die Weltkarte, halte die Maus auf einen unerforschten Punkt im Meer und drücke den Hotkey.".to_string();

    // where is the popup? Its title and "Consumes:" are in the normal, readable game font
    let lines = crate::ocr::recognize(img, 1430.0 / h)?;
    let title = lines.iter().find(|l| l.text.to_uppercase().contains("UNCHARTED") || closeness(&l.text, "uncharted waters") > 0.75).map(mid);
    let consumes = lines.iter().find(|l| closeness(&l.text, "consumes") > 0.7).map(mid);
    let (cx, top, bottom) = match (title, consumes) {
        (Some(t), Some(c)) if c.1 > t.1 && c.1 - t.1 < 0.4 * h => (t.0, t.1, c.1),
        (Some(t), _) => (t.0, t.1, t.1 + 0.215 * h),
        (None, Some(c)) => (c.0, c.1 - 0.215 * h, c.1),
        _ => return Err(not_found()),
    };
    // the rumours stand between the "Island Rumours" headline and "Consumes:"
    let (first, last) = (top + 0.088 * h, bottom - 0.012 * h);
    let (x0, y0) = ((cx - 0.17 * h).max(0.0), (top - 0.02 * h).max(0.0));
    let crop = img.crop(x0 as u32, y0 as u32, (0.34 * h) as u32, (bottom + 0.06 * h - y0) as u32);

    let mut debug_lines = Vec::new();
    let mut read: Vec<(f32, String)> = Vec::new();
    let mut logbook: Option<(f32, &'static str)> = None;
    // every size misreads something else
    for size in [1600.0, 2000.0, 2400.0, 3200.0] {
        for l in crate::ocr::recognize(&crop, size / h)? {
            // the crop starts at a whole pixel
            let y = y0.floor() + mid(&l).1;
            debug_lines.push(format!("size {size} y {y:.0}: {}", l.text));
            if y > first && y < last {
                read.push((y, l.text));
            } else if y > last {
                for name in LOGBOOKS {
                    let s = closeness(&l.text, name);
                    if s > 0.7 && logbook.map_or(true, |(b, _)| s > b) {
                        logbook = Some((s, name));
                    }
                }
            }
        }
    }
    read.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut rows: Vec<Vec<(f32, String)>> = Vec::new();
    for (y, text) in read {
        match rows.last_mut() {
            Some(row) if y - row[0].0 < 0.016 * h => row.push((y, text)),
            _ => rows.push(vec![(y, text)]),
        }
    }
    let hits: Vec<Hit> = rows
        .iter()
        .map(|row| {
            let readings: Vec<&str> = row.iter().map(|r| r.1.as_str()).collect();
            Hit { ocr: readings.iter().max_by_key(|t| t.len()).unwrap_or(&"").to_string(), rumour: match_rumour(&readings) }
        })
        // leave out specks
        .filter(|hit| hit.rumour.is_some() || norm(&hit.ocr).len() >= 5)
        .collect();
    if hits.is_empty() {
        return Err(if title.is_some() { "„Uncharted Waters“ gefunden, aber keine Rumours gelesen. Bitte nochmal drücken.".into() } else { not_found() });
    }
    Ok(Scan { hits, logbook: logbook.map(|l| l.1), center_x: origin.0 + cx as i32, debug_lines })
}

/// Horizontal place for the help window so that it does not cover the popup.
pub fn window_x(game: Rect, popup_x: i32, width: i32) -> i32 {
    let gap = (game.w as f32 * 0.02) as i32;
    if popup_x < game.x + game.w / 2 {
        game.x + game.w - width - gap
    } else {
        game.x + gap
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(readings: &[&str]) -> Option<&'static str> {
        match_rumour(readings).map(|r| r.text)
    }

    #[test]
    fn matches_misread_handwriting() {
        // real OCR output (Dec 2026)
        assert_eq!(name(&["StnrÅriwker...", "Stnydriwker...", "StarÅriwkÜ..."]), Some("Stardrinker..."));
        assert_eq!(name(&["nothiw' drink..", "to drink...", "rt.ooviw' to dripk.."]), Some("Nothin' to drink..."));
        assert_eq!(name(&["A 400d fdlow..."]), Some("A good fellow..."));
        assert_eq!(name(&["USE A LOGBOOK TO CHART THE AREA"]), None);
        assert_eq!(name(&["xqz"]), None);
    }

    #[test]
    fn rumours_are_told_apart() {
        for r in &RUMOURS {
            assert_eq!(name(&[r.text]), Some(r.text));
            for o in RUMOURS.iter().filter(|o| o.text != r.text) {
                assert!(closeness(r.text, o.text) < 0.6, "{} / {}", r.text, o.text);
            }
        }
        for (i, s) in SAGAS.iter().enumerate() {
            assert_eq!(RUMOURS.iter().filter(|r| r.saga == Some(i)).count(), 1, "{}", s.name);
        }
    }

    #[test]
    fn verdict_counts_good_islands() {
        let verdict = |texts: &[&str]| {
            let hits = texts.iter().map(|t| Hit { ocr: t.to_string(), rumour: match_rumour(&[t]) }).collect();
            Scan { hits, logbook: None, center_x: 0, debug_lines: vec![] }.verdict().0
        };
        assert_eq!(verdict(&["Stardrinker", "Nothin' to drink", "A good fellow"]), Good);
        assert_eq!(verdict(&["Fallen stars", "Bleak and awful"]), Top);
        assert_eq!(verdict(&["Sulphite!", "Bleak and awful"]), Okay);
        assert_eq!(verdict(&["Bleak and awful", "A good fellow"]), Weak);
    }
}
