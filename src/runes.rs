//! Rune Rewards (Verisium "Runeshape Combinations") scanner.
//!
//! The panel on the left lists rewards as text ("6x Arcanist's Etcher", "1x Greater Storm Rune"), and on
//! bigger runestones also skill gems ("Skill Level 20: Conductive Runes", "Support: Concussive Runes").
//! Every reward stands on a light strip of paper. We find the strips, read their texts, look the names up
//! in the market data and return one value per row together with its screen position, so the overlay can
//! put a value badge right next to it. Some rewards have no market price: skill gems get an estimate at
//! once and are then looked up on the trade site (see `gem_price`), "Unique Jewellery" and the like stay
//! an estimate.

use crate::capture::Image;
use crate::economy::{EconomyData, PriceEntry};
use crate::gamedata::similarity;
use crate::win::Rect;
use std::collections::HashMap;
use std::sync::Mutex;

/// A skill or support gem as reward.
#[derive(Clone, Debug, PartialEq)]
pub struct GemReward {
    /// name as the trade site knows it
    pub name: String,
    pub level: u32,
    pub support: bool,
}

#[derive(Clone, Debug)]
pub struct RuneRow {
    pub qty: u32,
    pub ocr_name: String,
    pub item: Option<PriceEntry>,
    pub gem: Option<GemReward>,
    /// total value of the row in divines (qty * unit price)
    pub value_div: Option<f64>,
    /// only an estimate (shown with "~")
    pub rough: bool,
    /// where the value comes from
    pub note: String,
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
    /// what was read on every strip (for the --test-scan report)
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
    // drop 1-2 character OCR crumbs at the end ("Etcher f", "Rune 'f"), but not the "19)" of "(Level 19)"
    let mut tokens = fixed;
    while tokens.len() > 2 && tokens.last().is_some_and(|t| t.chars().filter(|c| c.is_alphanumeric()).count() <= 2 && !t.contains(|c: char| c.is_ascii_digit())) {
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

/// Best market entry for an OCR'd name that fits at least this well (0..1).
fn match_item_min<'a>(eco: &'a EconomyData, name: &str, min: f32) -> Option<&'a PriceEntry> {
    if let Some(e) = eco.find(name) {
        return Some(e);
    }
    let target = norm(name);
    let digits = |s: &str| s.chars().filter(char::is_ascii_digit).collect::<String>();
    let mut best: Option<(&PriceEntry, f32)> = None;
    for e in &eco.items {
        // the level makes the price: it has to be right
        if e.name.contains("(Level ") && digits(&e.name) != digits(name) {
            continue;
        }
        // plural forms ("Etchers") and OCR noise are handled by the fuzzy score
        let s = similarity(&target, &norm(&e.name));
        if best.map_or(true, |(_, b)| s > b) {
            best = Some((e, s));
        }
    }
    best.filter(|(_, s)| *s >= min).map(|(e, _)| e)
}

/// Names of all rewards runestones can offer (without the gems, which are written differently).
static KNOWN: std::sync::LazyLock<Vec<&'static str>> = std::sync::LazyLock::new(|| {
    include_str!("runestone_rewards.txt").lines().filter_map(|l| l.split_once(" | ")?.1.split_once("x ")).filter(|(n, _)| n.parse::<u32>().is_ok()).map(|(_, name)| name).collect()
});

/// The reward runestones really offer that is written like this, e.g. "Charging Rune". It may not be
/// traded: then a similar market name ("Perfect Charging Rune") must not be used for it.
fn known_name(name: &str) -> Option<&'static str> {
    let target = norm(name);
    let digits = |s: &str| s.chars().filter(char::is_ascii_digit).collect::<String>();
    let (best, score) = KNOWN
        .iter()
        .filter(|k| !k.contains("(Level ") || digits(k) == digits(name))
        .map(|k| (*k, similarity(&target, &norm(k))))
        .max_by(|a, b| a.1.total_cmp(&b.1))?;
    (score >= 0.85).then_some(best)
}

// ------------------------------------------------------------------ what a reward text means

/// A reward we can put a value on.
#[derive(Clone, Debug)]
struct Reward {
    qty: u32,
    name: String,
    item: Option<PriceEntry>,
    gem: Option<GemReward>,
    /// (value of one in divines, where the number comes from) for rewards without a market price
    guess: Option<(f64, String)>,
}

/// Skill gems from Kalguuran runestones with their trade-site price in Exalted Orbs in Dec 2026
/// ("Conquerors of Wraeclast"): first estimate until the app has looked the gem up itself.
/// (name, support gem, price of the level 20 skill or of the support)
const GEMS: &[(&str, bool, f64)] = &[
    ("Scouring Flame", true, 160.0),
    ("Concussive Runes", true, 26.0),
    ("Runic Extraction", true, 13.0),
    ("Runic Infusion", true, 3.0),
    ("Healing Runes", true, 1.0),
    ("Fist Of Kalguur", true, 1.0),
    ("Runeforged Blades", true, 1.0),
    ("Eternal March", false, 5.0),
    ("Rain of Blades", false, 4.0),
    ("Detonate Living", false, 1.2),
    ("Conductive Runes", false, 1.0),
    ("Wardbound Minions", false, 1.0),
    // not looked up yet: like most others
    ("Refutation", false, 1.2),
    ("Repulsion", false, 1.2),
    ("Frostflame Nova", false, 1.2),
    ("Fragments Of The Past", false, 1.2),
    ("Runic Reprieve", false, 1.2),
    ("Leylines", false, 1.2),
    ("Animus Exchange", false, 1.2),
    ("Voltaic Barrier", false, 1.2),
    ("Hollow Shell", false, 1.2),
    ("Explosive Transmutation", false, 1.2),
    ("Animus Splinters", false, 1.2),
    ("Skyfall", false, 1.2),
    ("Triskelion Cascade", false, 1.2),
    ("Verisium Manifestations", false, 1.2),
    ("Powered by Verisium", false, 1.2),
    ("Remnants of Kalguur", false, 1.2),
    ("Grim Pillars", false, 1.2),
    ("Bitter Dead", false, 1.2),
];
/// Level 1 skills: nearly worthless, whatever the name.
const LEVEL_1_EX: f64 = 1.0;

/// The gem whose name is in the text, also without the "Skill:" in front (the OCR sometimes drops it).
fn loose_gem(text: &str) -> Option<GemReward> {
    let digits: String = text.chars().filter(char::is_ascii_digit).collect();
    let words: Vec<&str> = text.split(|c: char| c.is_whitespace() || c == ':').filter(|w| !w.is_empty()).collect();
    let rest: Vec<&str> = words
        .iter()
        .copied()
        .filter(|w| !["skill", "level", "support"].contains(&w.to_lowercase().as_str()) && !w.chars().all(|c| c.is_ascii_digit()))
        .collect();
    let name = norm(&rest.join(" "));
    let (gem, support, score) = GEMS.iter().map(|(n, s, _)| (*n, *s, similarity(&name, &norm(n)))).max_by(|a, b| a.2.total_cmp(&b.2))?;
    let high = digits.contains("20") || words.iter().any(|w| w.eq_ignore_ascii_case("level"));
    (score >= 0.8).then(|| GemReward { name: gem.into(), level: if support { 0 } else if high { 20 } else { 1 }, support })
}

/// Value at this position of the sorted prices (0.5 = median).
fn quantile(mut prices: Vec<f64>, at: f64) -> Option<f64> {
    prices.sort_by(f64::total_cmp);
    prices.get(((prices.len() as f64 * at) as usize).min(prices.len().saturating_sub(1))).copied()
}

/// Rewards that don't say exactly what you get.
fn vague_reward(eco: &EconomyData, name: &str) -> Option<(f64, String)> {
    let n = norm(name);
    // a level we could not read
    let n = n.split(" level").next().unwrap_or_default().to_string();
    let prices = |f: &dyn Fn(&PriceEntry) -> bool| eco.items.iter().filter(|e| f(e)).map(|e| e.div).collect::<Vec<f64>>();
    let like = |s: &str| similarity(&n, s) >= 0.85;
    if like("thaumaturgic flux") {
        let v = quantile(prices(&|e| e.name.starts_with("Thaumaturgic Flux")), 0.5)?;
        return Some((v, "Die Stufe war nicht lesbar: mittlerer Preis aller Stufen.".into()));
    }
    for kind in ["Skill", "Spirit", "Support"] {
        if like(&format!("uncut {} gem", kind.to_lowercase())) {
            let v = quantile(prices(&|e| e.name.starts_with(&format!("Uncut {kind} Gem"))), 0.5)?;
            return Some((v, "Ohne lesbare Stufe: mittlerer Preis aller Stufen. Hohe Stufen sind viel mehr wert.".into()));
        }
    }
    // "Unique Two Hand Mace", "Unique Body Armour", ...: any unique of that kind
    if let Some(kind) = n.strip_prefix("unique ").filter(|_| !like("unique jewellery")) {
        let of_kind = |cat: &str, bases: &[&str]| {
            quantile(prices(&|e| e.category == cat && (bases.is_empty() || bases.iter().any(|b| e.base_type.to_lowercase().contains(b)))), 0.25)
        };
        let is = |names: &[&str]| names.iter().any(|k| similarity(kind, k) >= 0.8);
        let v = if is(&["ring", "belt", "amulet"]) {
            of_kind("UniqueAccessories", &[kind]).or_else(|| of_kind("UniqueAccessories", &[]))
        } else if is(&["helmet", "gloves", "boots", "body armour", "shield", "focus", "quiver"]) {
            of_kind("UniqueArmours", &[])
        } else if is(&["sword", "wand", "two hand mace", "one hand mace", "talisman", "staff", "spear", "sceptre", "quarterstaff", "crossbow", "bow"]) {
            of_kind("UniqueWeapons", &[])
        } else {
            None
        };
        if let Some(v) = v {
            return Some((v, "Zufälliges Unique dieser Art: die meisten sind wenig wert, einzelne sehr viel.".into()));
        }
    }
    if like("very rare unique item") {
        let v = quantile(prices(&|e| matches!(e.category.as_str(), "UniqueAccessories" | "UniqueWeapons" | "UniqueArmours")), 0.75)?;
        return Some((v, "Zufälliges sehr seltenes Unique: oberes Viertel aller Uniques.".into()));
    }
    if like("unique jewellery") {
        let v = quantile(prices(&|e| e.category == "UniqueAccessories"), 0.25)?;
        return Some((v, "Zufälliges Unique (Ring, Amulett oder Gürtel): die meisten sind wenig wert, einzelne sehr viel.".into()));
    }
    if like("rare unique item") {
        let v = quantile(prices(&|e| matches!(e.category.as_str(), "UniqueAccessories" | "UniqueWeapons" | "UniqueArmours")), 0.5)?;
        return Some((v, "Zufälliges seltenes Unique: mittlerer Preis aller Uniques.".into()));
    }
    if like("random currency") {
        let v = quantile(prices(&|e| e.category == "Currency"), 0.25)?;
        return Some((v, "Zufällige Currency: meist eine der günstigen.".into()));
    }
    if like("verisium pile") {
        let v = eco.items.iter().find(|e| e.name == "Verisium")?.div;
        return Some((v * 10.0, "Die Menge steht nicht im Fenster: gerechnet mit 10 Verisium.".into()));
    }
    None
}

/// Value of a reward that is certainly this one but has no market price right now.
fn unsold(eco: &EconomyData, name: &str) -> Option<(f64, String)> {
    let kind = name.split(" (Level").next().filter(|k| *k != name)?;
    let same: Vec<f64> = eco.items.iter().filter(|e| e.name.starts_with(kind)).map(|e| e.div).collect();
    Some((quantile(same, 0.0)?, "Diese Stufe wird gerade nicht gehandelt: Preis der günstigsten Stufe.".into()))
}

/// Reads one reward text; None if we can't tell what it is. `min` = how exact a market name has to fit.
fn understand(eco: &EconomyData, text: &str, min: f32) -> Option<Reward> {
    let reward = |qty, name: &str, item: Option<&PriceEntry>, gem, guess| Some(Reward { qty, name: name.into(), item: item.cloned(), gem, guess });
    if let Some((name, level, support)) = parse_gem_row(text) {
        if let Some(gem) = loose_gem(&name).map(|g| GemReward { level: if g.support { 0 } else { level }, ..g }) {
            return reward(1, &gem.name.clone(), None, Some(gem), None);
        }
        if let Some(known) = crate::trade::match_type(&name) {
            return reward(1, &known, None, Some(GemReward { name: known.clone(), level: if support { 0 } else { level }, support }), None);
        }
    }
    let (qty, name) = parse_row(text).unwrap_or_else(|| (1, text.trim().to_string()));
    let name = known_name(&name).map_or(name, str::to_string);
    if known_name(&name) == Some(&name) && eco.find(&name).is_none() {
        // certain what it is, but nobody trades it
        return reward(qty, &name, None, None, unsold(eco, &name).or_else(|| vague_reward(eco, &name)));
    }
    if let Some(item) = match_item_min(eco, &name, min) {
        return reward(qty, &name, Some(item), None, None);
    }
    // "(Level 1..." with an unreadable number: read it again first, guess only as a last resort
    if !name.to_lowercase().contains("level") || min < 0.8 {
        if let Some(guess) = vague_reward(eco, &name) {
            return reward(qty, &name, None, None, Some(guess));
        }
    }
    loose_gem(text).and_then(|gem| reward(1, &gem.name.clone(), None, Some(gem), None))
}

impl Reward {
    /// (value in divines, only an estimate, where it comes from)
    fn value(&self, league: &str, eco: &EconomyData) -> (Option<f64>, bool, String) {
        match (&self.item, &self.gem, &self.guess) {
            (Some(i), _, _) => (Some(i.div * self.qty as f64), false, String::new()),
            (_, Some(g), _) => {
                let (v, note) = gem_estimate(league, g, eco);
                (Some(v), true, note)
            }
            (_, _, Some((v, note))) => (Some(v * self.qty as f64), true, note.clone()),
            _ if known_name(&self.name) == Some(&self.name) => (None, true, "Wird auf poe.ninja nicht gehandelt.".to_string()),
            _ => (None, true, "Nicht erkannt oder kein Marktpreis bekannt.".to_string()),
        }
    }
}

/// One of the rewards runestones can offer, for the list in the app.
#[derive(Clone, Debug)]
pub struct Offer {
    /// "Currency", "Gems", "Alloys", "Runes", "Uniques"
    pub group: &'static str,
    /// as written in the game: "3x Exalted Orb", "Skill Level 20: Skyfall"
    pub text: &'static str,
    pub item: Option<PriceEntry>,
    pub gem: Option<GemReward>,
    pub value_div: Option<f64>,
    pub rough: bool,
    pub note: String,
}

/// All rewards runestones can offer, the most valuable first.
pub fn offers(league: &str, eco: &EconomyData) -> Vec<Offer> {
    let lines = include_str!("runestone_rewards.txt").lines().filter(|l| !l.starts_with('#'));
    let mut out: Vec<Offer> = lines
        .filter_map(|l| l.split_once(" | "))
        .map(|(group, text)| {
            // the names are exact here: a similar one is a different item
            let reward = understand(eco, text, 0.97);
            let (value_div, rough, note) = reward.as_ref().map_or((None, true, "Wird auf poe.ninja nicht gehandelt.".into()), |r| r.value(league, eco));
            let (item, gem) = reward.map_or((None, None), |r| (r.item, r.gem));
            Offer { group, text, item, gem, value_div, rough, note }
        })
        .collect();
    out.sort_by(|a, b| b.value_div.unwrap_or(-1.0).total_cmp(&a.value_div.unwrap_or(-1.0)));
    out
}

// ------------------------------------------------------------------ finding the rewards

/// Where things are in the panel (1920x1080, scales with the height): both ends of the paper strips the
/// rewards stand on, the area only text can be in, the end of every text, and the visible part of the list.
const STRIP_LEFT: [f32; 2] = [51.0, 54.0];
const STRIP_RIGHT: [f32; 2] = [536.0, 541.0];
const TEXT_X: [f32; 2] = [256.0, 541.0];
const INK_X: [f32; 2] = [450.0, 534.0];
const LIST_Y: [f32; 2] = [135.0, 692.0];

/// The lines of text on the paper strips, top to bottom (y from, y to). Empty without the panel.
fn strips(img: &Image) -> Vec<(u32, u32)> {
    let s = img.h as f32 / 1080.0;
    let px = |v: f32| ((v * s) as u32).min(img.w.saturating_sub(1));
    let red = |x: u32, y: u32| img.bgra[((y * img.w + x) * 4 + 2) as usize] as f32;
    let column = |r: [f32; 2]| -> Vec<f32> {
        let (a, b) = (px(r[0]), px(r[1]).max(px(r[0]) + 1));
        ((LIST_Y[0] * s) as u32..((LIST_Y[1] * s) as u32).min(img.h)).map(|y| (a..b).map(|x| red(x, y)).sum::<f32>() / (b - a) as f32).collect()
    };
    let (right, left) = (column(STRIP_RIGHT), column(STRIP_LEFT));
    let top = (LIST_Y[0] * s) as u32;
    let around = (28.0 * s) as usize;
    let brightest = |v: &[f32], i: usize| v[i.saturating_sub(around)..(i + around).min(v.len())].iter().copied().fold(0.0, f32::max);
    // the strips get darker towards the bottom, but the gaps between them are always much darker still
    let is_gap = |i: usize| right[i] < 0.68 * brightest(&right, i);
    let mut out = Vec::new();
    let mut from = None;
    for i in 0..=right.len() {
        let gap = i == right.len() || is_gap(i);
        match (gap, from) {
            (false, None) => from = Some(i),
            (true, Some(a)) => {
                from = None;
                let len = (i - a) as f32;
                // one line high, or two for rewards that stand below their runes
                if len < 20.0 * s || len > 90.0 * s || brightest(&right, (a + i) / 2) < 125.0 || brightest(&left, (a + i) / 2) < 100.0 {
                    continue;
                }
                // the text: from the first to the last line with dark pixels at the end of the strip
                let paper = brightest(&right, (a + i) / 2);
                let cells = (px(INK_X[1]) - px(INK_X[0])) as usize;
                let margin = (4.0 * s) as usize;
                let inked: Vec<usize> =
                    (a + margin..i.saturating_sub(margin)).filter(|&k| (px(INK_X[0])..px(INK_X[1])).filter(|&x| red(x, top + k as u32) < 0.5 * paper).count() * 33 > cells).collect();
                if let (Some(&y0), Some(&y1)) = (inked.first(), inked.last()) {
                    let pad = 8.0 * s;
                    if (y1 - y0) as f32 > 6.0 * s && inked.len() as f32 > 6.0 * s {
                        out.push((top + y0.saturating_sub(pad as usize) as u32, (top + y1 as u32 + pad as u32).min(img.h)));
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// Text of the lines within a strip, left to right.
fn join_lines(lines: &[crate::ocr::OcrLine], from: f32, to: f32) -> String {
    let mut inside: Vec<&crate::ocr::OcrLine> = lines.iter().filter(|l| (from..to).contains(&(l.y + l.h / 2.0))).collect();
    inside.sort_by(|a, b| a.x.total_cmp(&b.x));
    inside.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join(" ")
}

/// `img` = capture of the game client area, `origin` = its screen position.
pub fn scan(img: &Image, origin: (i32, i32), league: &str, eco: &EconomyData) -> Result<RuneScan, String> {
    let s = img.h as f32 / 1080.0;
    let strips = strips(img);
    if strips.is_empty() {
        return Err("Kein Runeshape-Fenster gefunden – ist es geöffnet?".into());
    }
    // one pass over the whole list; what is unclear after that is read again strip by strip
    let region = Rect { x: 0, y: 0, w: (560.0 * s) as i32, h: (720.0 * s) as i32 };
    let crop = img.crop(0, 0, region.w as u32, region.h as u32);
    let lines = crate::ocr::recognize(&crop, if img.h <= 1200 { 1.6 } else { 1.2 })?;

    let mut rows = Vec::new();
    let mut debug_lines = Vec::new();
    let mut understood = 0;
    for (a, b) in strips {
        let mut texts = vec![join_lines(&lines, a as f32, b as f32)];
        let mut reward = understand(eco, &texts[0], 0.85);
        for size in [3.0, 2.2, 4.0] {
            if reward.is_some() {
                break;
            }
            let (x0, x1) = ((TEXT_X[0] * s) as u32, (TEXT_X[1] * s) as u32);
            let strip = img.crop(x0, a, x1 - x0, b - a);
            let text = join_lines(&crate::ocr::recognize(&strip, size / s)?, 0.0, (b - a) as f32);
            reward = understand(eco, &text, 0.85);
            texts.push(text);
        }
        debug_lines.push(format!("strip {a}-{b}: {}", texts.join(" | ")));
        // last chance: a less exact name
        let reward = reward.or_else(|| texts.iter().find_map(|t| understand(eco, t, 0.72)));
        let name = texts.into_iter().max_by_key(|t| t.len()).unwrap_or_default();
        // the last strip is often cut off by the edge of the list
        if reward.is_none() && b as f32 > (LIST_Y[1] - 12.0) * s {
            continue;
        }
        understood += reward.is_some() as u32;
        let reward = reward.unwrap_or(Reward { qty: 1, name, item: None, gem: None, guess: None });
        let (value_div, rough, note) = reward.value(league, eco);
        rows.push(RuneRow {
            qty: reward.qty,
            ocr_name: reward.name,
            item: reward.item,
            gem: reward.gem,
            value_div,
            rough,
            note,
            y: origin.1 + ((a + b) / 2) as i32,
            h: (17.0 * s) as i32,
        });
    }
    // something else that looks a little like a strip of paper
    if understood == 0 {
        return Err("Kein Runeshape-Fenster gefunden oder nichts davon lesbar. Ist es geöffnet?".into());
    }
    static SCANS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let id = SCANS.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
    Ok(RuneScan { id, rows, text_right: origin.0 + (535.0 * s) as i32, debug_lines })
}

// ------------------------------------------------------------------ gem prices

/// "name|level" -> (seconds since 1970, price in Exalted Orbs; None = nobody sells it)
type GemPrices = HashMap<String, (u64, Option<f64>)>;

/// Looked-up gem prices, kept on disk so that the next runestone has them at once.
fn with_gem_prices<T>(league: &str, f: impl FnOnce(&mut GemPrices) -> T) -> T {
    static PRICES: Mutex<Option<(String, GemPrices)>> = Mutex::new(None);
    let mut slot = PRICES.lock().unwrap();
    if slot.as_ref().map_or(true, |(l, _)| l != league) {
        *slot = Some((league.to_string(), crate::http::read_cache_any(&gem_file(league)).unwrap_or_default()));
    }
    f(&mut slot.as_mut().unwrap().1)
}

fn gem_file(league: &str) -> String {
    let slug: String = league.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    format!("gem-prices-{}.json", slug.to_lowercase())
}

fn gem_key(gem: &GemReward) -> String {
    format!("{}|{}", gem.name, gem.level)
}

/// Value right now, without asking anybody: (divines, where it comes from).
fn gem_estimate(league: &str, gem: &GemReward, eco: &EconomyData) -> (f64, String) {
    let known = with_gem_prices(league, |p| p.get(&gem_key(gem)).copied());
    let (ex, note) = match known {
        Some((at, Some(ex))) => {
            let hours = crate::http::now_secs().saturating_sub(at) / 3600;
            let age = if hours < 1 { "eben".to_string() } else if hours < 48 { format!("vor {hours} h") } else { format!("vor {} Tagen", hours / 24) };
            (ex, format!("Trade-Seite, {age} nachgesehen."))
        }
        _ if !gem.support && gem.level < 10 => (LEVEL_1_EX, "Geschätzt: Skills der Stufe 1 sind kaum etwas wert.".into()),
        _ => match GEMS.iter().find(|g| g.0 == gem.name) {
            Some(g) => (g.2, "Geschätzt nach dem Trade-Preis vom Dezember 2026.".into()),
            None => {
                let same: Vec<f64> = GEMS.iter().filter(|g| g.1 == gem.support).map(|g| g.2).collect();
                (quantile(same, 0.5).unwrap_or(1.0), "Geschätzt: üblicher Preis solcher Gems.".into())
            }
        },
    };
    (ex / eco.ex_per_div.max(1.0), note)
}

/// Trade-site value of a skill gem in divines (median of the cheapest instant-buyout listings); looked up
/// again after two days at the earliest: the trade site locks us out after about 30 requests in ten minutes,
/// and that would also stop the user's own price checks.
pub fn gem_price(league: &str, gem: &GemReward, eco: &EconomyData) -> Result<Option<f64>, String> {
    let now = crate::http::now_secs();
    let rate = eco.ex_per_div.max(1.0);
    if let Some((at, ex)) = with_gem_prices(league, |p| p.get(&gem_key(gem)).copied()) {
        if now.saturating_sub(at) < 48 * 3600 {
            return Ok(ex.map(|v| v / rate));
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
    let all = with_gem_prices(league, |p| {
        p.insert(gem_key(gem), (now, res.estimate.map(|v| v * rate)));
        p.clone()
    });
    crate::http::write_cache(&gem_file(league), &all);
    Ok(res.estimate)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eco() -> EconomyData {
        let e = |name: &str, category: &str, div: f64| PriceEntry {
            name: name.into(), div, icon: String::new(), category: category.into(), change: None, base_type: String::new(), listings: 0, spark: vec![], volume: 0.0,
        };
        let mut d = EconomyData::default();
        d.ex_per_div = 100.0;
        d.items = vec![
                e("Uncut Spirit Gem (Level 4)", "UncutGems", 0.01), e("Uncut Spirit Gem (Level 18)", "UncutGems", 0.07), e("Uncut Spirit Gem (Level 19)", "UncutGems", 0.3),
                e("Perfect Charging Rune", "Runes", 1.5), e("Exalted Orb", "Currency", 0.01), e("Chaos Orb", "Currency", 0.1), e("Verisium", "Verisium", 0.0001),
                e("Cheap Ring", "UniqueAccessories", 0.01), e("Rich Ring", "UniqueAccessories", 5.0),
        ];
        d.build_index();
        d
    }

    #[test]
    fn understands_rewards_without_count_or_price() {
        let eco = eco();
        let read = |t: &str| understand(&eco, t, 0.85);
        assert_eq!(read("3x Exalted Orb").unwrap().item.unwrap().name, "Exalted Orb");
        assert_eq!(read("IX Uncut Spirit Gem (Level 19)").unwrap().item.unwrap().name, "Uncut Spirit Gem (Level 19)");
        // unreadable level: not just any level
        assert!(read("lx Uncut Spirit Gem (Level lg)").is_none());
        assert!(understand(&eco, "lx Uncut Spirit Gem (Level lg)", 0.72).unwrap().guess.is_some());
        for t in ["Uncut Spirit Gem", "Unique Jewellery", "5x Random Currency", "Verisium Pile"] {
            assert!(read(t).unwrap().guess.is_some_and(|g| g.0 > 0.0), "{t}");
        }
        // "Skill:" dropped or the colon unreadable
        assert_eq!(read("Conductive Runes").unwrap().gem, Some(GemReward { name: "Conductive Runes".into(), level: 1, support: false }));
        assert_eq!(read("Skill Level Fragments 0fThe Past").unwrap().gem, Some(GemReward { name: "Fragments Of The Past".into(), level: 20, support: false }));
        assert!(read("WTS 4th sekhemas Trial").is_none());
        // a real reward without a market price is not taken for the similar "Perfect Charging Rune"
        let charging = read("1x Charging Rune").unwrap();
        assert!(charging.name == "Charging Rune" && charging.item.is_none() && charging.guess.is_none());
    }

    /// Every gem a runestone can offer is recognised, in every way it is written.
    #[test]
    fn knows_all_gem_offers() {
        let offers = offers("test", &eco());
        let gems: Vec<&Offer> = offers.iter().filter(|o| o.group == "Gems" && (o.text.starts_with("Skill") || o.text.starts_with("Support"))).collect();
        assert_eq!((offers.len(), gems.len()), (324, 51));
        for o in gems {
            let gem = o.gem.as_ref().unwrap_or_else(|| panic!("{}", o.text));
            assert!(o.text.ends_with(&gem.name) && o.value_div.is_some_and(|v| v > 0.0), "{} {gem:?}", o.text);
            assert_eq!((gem.level == 20, gem.support), (o.text.contains("Level 20"), o.text.starts_with("Support")), "{}", o.text);
        }
    }

    /// ECONOMY=<economy3-....json> cargo test offers_with_prices -- --ignored --nocapture
    #[test]
    #[ignore]
    fn offers_with_prices() {
        let text = std::fs::read_to_string(std::env::var("ECONOMY").unwrap()).unwrap();
        let mut eco: EconomyData = serde_json::from_str(&text).unwrap();
        eco.build_index();
        for o in offers("test", &eco) {
            let name = o.item.as_ref().map(|i| i.name.as_str()).unwrap_or("-");
            let odd = if name != "-" && !o.text.ends_with(name) { " <<<" } else { "" };
            println!("{:8} {:45} {:>10} {}{odd}", o.group, o.text, o.value_div.map_or("?".into(), |v| format!("{}{}", if o.rough { "~" } else { "" }, eco.format(v))), name);
            // what the scanner makes of it (less strict because of OCR errors)
            let read = understand(&eco, o.text, 0.85).or_else(|| understand(&eco, o.text, 0.72));
            let same = read.as_ref().map(|r| (r.item.as_ref().map(|i| i.name.clone()), r.gem.clone(), r.guess.is_some()));
            let want = Some((o.item.as_ref().map(|i| i.name.clone()), o.gem.clone(), o.item.is_none() && o.gem.is_none() && o.value_div.is_some()));
            if same != want && !(o.value_div.is_none() && read.is_none()) {
                println!("     SCANNER READS {:?}", same);
            }
        }
    }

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
        assert_eq!(parse_row("1x Uncut Spirit Gem (Level 19)"), Some((1, "Uncut Spirit Gem (Level 19)".into())));
        assert_eq!(parse_row("6x Arcanist's Etcher f"), Some((6, "Arcanist's Etcher".into())));
    }
}

