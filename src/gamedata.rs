//! Static game data downloaded once and cached: instilling recipes and desecrated (revealed) mods.

use crate::http;
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const WEEK: Duration = Duration::from_secs(7 * 24 * 3600);

/// Liquid emotions in recipe-index order (0..=12).
pub const EMOTIONS: [&str; 13] = [
    "Diluted Liquid Ire",
    "Diluted Liquid Guilt",
    "Diluted Liquid Greed",
    "Liquid Paranoia",
    "Liquid Envy",
    "Liquid Disgust",
    "Liquid Despair",
    "Concentrated Liquid Fear",
    "Concentrated Liquid Suffering",
    "Concentrated Liquid Isolation",
    "Potent Liquid Melancholy",
    "Potent Liquid Ferocity",
    "Potent Liquid Contempt",
];

/// Short label for compact UI (the part after "Liquid ").
pub fn emotion_short(i: u8) -> &'static str {
    EMOTIONS.get(i as usize).map(|n| n.rsplit(' ').next().unwrap_or(n)).unwrap_or("?")
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Recipe {
    pub notable: String,
    pub emotions: Vec<u8>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RevealMod {
    pub name: String,
    /// "prefix" / "suffix"
    pub affix: String,
    pub text: String,
    pub group: String,
    pub level: u32,
    /// 1 = best within its group
    pub tier: u32,
    pub tier_count: u32,
}

/// Loading state shared with the UI.
pub enum Load<T> {
    NotLoaded,
    Loading,
    Ready(Arc<T>),
    Failed(String),
}

pub struct Lazy<T: Send + Sync + 'static> {
    state: Mutex<Load<T>>,
}

impl<T: Send + Sync + 'static> Lazy<T> {
    pub const fn new() -> Self {
        Self { state: Mutex::new(Load::NotLoaded) }
    }

    /// Loads on the calling thread if needed (for worker threads).
    pub fn blocking(&'static self, loader: fn() -> Result<T, String>) -> Result<Arc<T>, String> {
        if let Load::Ready(v) = &*self.state.lock().unwrap() {
            return Ok(v.clone());
        }
        let v = Arc::new(loader()?);
        *self.state.lock().unwrap() = Load::Ready(v.clone());
        Ok(v)
    }

    /// Returns the data if loaded, otherwise starts loading in the background (calling `done` afterwards).
    pub fn get_or_start(
        &'static self,
        loader: fn() -> Result<T, String>,
        done: impl FnOnce() + Send + 'static,
    ) -> Result<Option<Arc<T>>, String> {
        let mut st = self.state.lock().unwrap();
        match &*st {
            Load::Ready(v) => return Ok(Some(v.clone())),
            Load::Loading => return Ok(None),
            Load::Failed(e) => {
                let e = e.clone();
                *st = Load::NotLoaded; // allow retry next time
                return Err(e);
            }
            Load::NotLoaded => {}
        }
        *st = Load::Loading;
        drop(st);
        std::thread::spawn(move || {
            let res = loader();
            *self.state.lock().unwrap() = match res {
                Ok(v) => Load::Ready(Arc::new(v)),
                Err(e) => {
                    log::warn!("gamedata load failed: {e}");
                    Load::Failed(e)
                }
            };
            done();
        });
        Ok(None)
    }
}

pub static RECIPES: Lazy<Vec<Recipe>> = Lazy::new();
pub static REVEAL_MODS: Lazy<Vec<RevealMod>> = Lazy::new();

// ------------------------------------------------------------------ instilling

const STATS_NDJSON: &str =
    "https://raw.githubusercontent.com/Kvan7/Exiled-Exchange-2/master/renderer/public/data/en/stats.ndjson";

pub fn load_recipes() -> Result<Vec<Recipe>, String> {
    let name = "instill-recipes.json";
    if let Some(r) = http::read_cache::<Vec<Recipe>>(name, WEEK) {
        return Ok(r);
    }
    match fetch_recipes() {
        Ok(r) => {
            http::write_cache(name, &r);
            Ok(r)
        }
        Err(e) => http::read_cache_any(name).ok_or(e),
    }
}

fn fetch_recipes() -> Result<Vec<Recipe>, String> {
    let text = http::get_string(STATS_NDJSON)?;
    let line = text
        .lines()
        .find(|l| l.contains("\"mod_granted_passive_hash\""))
        .ok_or("Instilling-Daten nicht gefunden")?;
    let v: serde_json::Value = serde_json::from_str(line).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for m in v["matchers"].as_array().into_iter().flatten() {
        let (Some(s), Some(oils)) = (m["string"].as_str(), m["oils"].as_str()) else { continue };
        let emotions: Vec<u8> = oils.split(',').filter_map(|p| p.trim().parse().ok()).collect();
        if emotions.is_empty() {
            continue;
        }
        out.push(Recipe { notable: s.trim_start_matches("Allocates ").to_string(), emotions });
    }
    out.sort_by(|a, b| a.notable.cmp(&b.notable));
    if out.is_empty() {
        return Err("Keine Instilling-Rezepte gefunden".into());
    }
    Ok(out)
}

// ------------------------------------------------------------------ desecrated mods

const REPOE_MODS: &str = "https://repoe-fork.github.io/poe2/mods.min.json";

pub fn load_reveal_mods() -> Result<Vec<RevealMod>, String> {
    let name = "desecrated-mods.json";
    if let Some(r) = http::read_cache::<Vec<RevealMod>>(name, WEEK) {
        return Ok(r);
    }
    match fetch_reveal_mods() {
        Ok(r) => {
            http::write_cache(name, &r);
            Ok(r)
        }
        Err(e) => http::read_cache_any(name).ok_or(e),
    }
}

fn fetch_reveal_mods() -> Result<Vec<RevealMod>, String> {
    let bytes = http::get_bytes(REPOE_MODS, 64 * 1024 * 1024)?;
    let v: serde_json::Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    let obj = v.as_object().ok_or("mods.json: unerwartetes Format")?;
    let mut mods: Vec<RevealMod> = Vec::new();
    for m in obj.values() {
        if m["domain"].as_str() != Some("desecrated") {
            continue;
        }
        let affix = m["generation_type"].as_str().unwrap_or("").to_string();
        if affix != "prefix" && affix != "suffix" {
            continue;
        }
        let text = m["text"].as_str().unwrap_or("").to_string();
        if text.is_empty() {
            continue;
        }
        mods.push(RevealMod {
            name: m["name"].as_str().unwrap_or("").to_string(),
            affix,
            text,
            group: m["type"].as_str().unwrap_or("").to_string(),
            level: m["required_level"].as_u64().unwrap_or(0) as u32,
            tier: 0,
            tier_count: 0,
        });
    }
    // tier = rank within (group, affix) by required level, highest level = T1
    let mut groups: std::collections::HashMap<(String, String), Vec<usize>> = Default::default();
    for (i, m) in mods.iter().enumerate() {
        groups.entry((m.group.clone(), m.affix.clone())).or_default().push(i);
    }
    for idx in groups.values_mut() {
        idx.sort_by(|&a, &b| mods[b].level.cmp(&mods[a].level));
        let n = idx.len() as u32;
        for (rank, &i) in idx.iter().enumerate() {
            mods[i].tier = rank as u32 + 1;
            mods[i].tier_count = n;
        }
    }
    if mods.is_empty() {
        return Err("Keine Desecrated-Mods gefunden".into());
    }
    Ok(mods)
}

/// Finds the best matching revealed mod for an OCR'd line (tolerant to OCR noise).
pub fn match_reveal_mod<'a>(mods: &'a [RevealMod], ocr: &str) -> Option<&'a RevealMod> {
    let target = normalize(ocr);
    if target.len() < 6 {
        return None;
    }
    let mut best: Option<(&RevealMod, f32)> = None;
    for m in mods {
        let cand = normalize(&crate::item::strip_ranges(&m.text));
        let score = similarity(&target, &cand);
        if best.map_or(true, |(_, s)| score > s) {
            best = Some((m, score));
        }
    }
    best.filter(|(_, s)| *s > 0.6).map(|(m, _)| m)
}

fn normalize(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphabetic() || *c == ' ' || *c == '%')
        .collect::<String>()
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Bigram (Dice) similarity, 0..1.
pub fn similarity(a: &str, b: &str) -> f32 {
    let bigrams = |s: &str| -> Vec<(char, char)> {
        let c: Vec<char> = s.chars().collect();
        c.windows(2).map(|w| (w[0], w[1])).collect()
    };
    let (a, mut b) = (bigrams(a), bigrams(b));
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let total = (a.len() + b.len()) as f32;
    let mut hits = 0;
    for x in &a {
        if let Some(p) = b.iter().position(|y| y == x) {
            b.swap_remove(p);
            hits += 1;
        }
    }
    2.0 * hits as f32 / total
}
