//! Market prices from poe.ninja (PoE2 economy API), cached in memory and on disk.
//! Loaded once in the background and refreshed at most every 30 minutes.

use crate::http;
use crate::item::{Item, Rarity};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

const NINJA: &str = "https://poe.ninja/poe2/api/economy";
const MAX_AGE: Duration = Duration::from_secs(30 * 60);

/// poe.ninja "exchange" categories (stackable items).
pub const EXCHANGE_TYPES: &[&str] = &[
    "Currency",
    "Fragments",
    "Abyss",
    "UncutGems",
    "LineageSupportGems",
    "Essences",
    "SoulCores",
    "Idols",
    "Runes",
    "Ritual",
    "Expedition",
    "Delirium",
    "Breach",
    "Verisium",
    "Forgemarks",
];

/// poe.ninja "stash item" categories (uniques).
pub const UNIQUE_TYPES: &[&str] = &[
    "UniqueWeapons",
    "UniqueArmours",
    "UniqueAccessories",
    "UniqueFlasks",
    "UniqueCharms",
    "UniqueJewels",
    "UniqueTablets",
    "UniqueSanctumRelics",
    "PrecursorTablets",
];

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PriceEntry {
    pub name: String,
    /// value in Divine Orbs
    pub div: f64,
    pub icon: String,
    /// poe.ninja type, e.g. "Runes", "UniqueArmours"
    pub category: String,
    /// 7 day change in percent
    pub change: Option<f64>,
    #[serde(default)]
    pub base_type: String,
    #[serde(default)]
    pub listings: u32,
    /// 7-day trend (percent change per day, poe.ninja sparkline)
    #[serde(default)]
    pub spark: Vec<f64>,
    /// traded volume (in divines) on the currency exchange
    #[serde(default)]
    pub volume: f64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct EconomyData {
    pub league: String,
    pub fetched_at: u64,
    pub ex_per_div: f64,
    pub chaos_per_div: f64,
    pub items: Vec<PriceEntry>,
    #[serde(skip)]
    index: HashMap<String, usize>,
}

impl EconomyData {
    pub(crate) fn build_index(&mut self) {
        self.index.clear();
        // several entries can share a name (uniques on "Runeforged"/"Runemastered" bases):
        // the plain lookup returns the most traded one
        for (i, e) in self.items.iter().enumerate() {
            let slot = self.index.entry(e.name.to_lowercase()).or_insert(i);
            if e.listings > self.items[*slot].listings {
                *slot = i;
            }
        }
    }

    /// All entries with this name (base variants of a unique), most traded first.
    pub fn variants(&self, name: &str) -> Vec<&PriceEntry> {
        let n = name.trim();
        let mut v: Vec<&PriceEntry> = self.items.iter().filter(|e| e.name.eq_ignore_ascii_case(n)).collect();
        v.sort_by(|a, b| b.listings.cmp(&a.listings));
        v
    }

    /// A unique on a specific base ("Runemastered Oak Greathammer"), else its most traded variant.
    pub fn find_unique(&self, name: &str, base: &str) -> Option<&PriceEntry> {
        self.variants(name).into_iter().find(|e| e.base_type.eq_ignore_ascii_case(base.trim())).or_else(|| self.find(name))
    }

    pub fn find(&self, name: &str) -> Option<&PriceEntry> {
        self.index.get(&name.trim().to_lowercase()).map(|&i| &self.items[i])
    }

    /// Price of an item from the clipboard.
    pub fn find_item(&self, it: &Item) -> Option<&PriceEntry> {
        if it.rarity == Rarity::Unique {
            return self.find_unique(&it.name, &it.base);
        }
        // uncut gems: "Uncut Skill Gem" with "Level: 19" below is "Uncut Skill Gem (Level 19)" on the market
        let with_level = it.gem_level.map(|l| format!("{} (Level {l})", it.name));
        self.find(&it.name).or_else(|| self.find(&with_level?)).or_else(|| self.find(&it.base))
    }

    pub fn in_category<'a>(&'a self, cat: &'a str) -> impl Iterator<Item = &'a PriceEntry> + 'a {
        self.items.iter().filter(move |e| e.category == cat)
    }

    pub fn to_ex(&self, div: f64) -> f64 {
        div * self.ex_per_div.max(1.0)
    }

    /// "3.2 div" for big values, "45 ex" for small ones.
    pub fn format(&self, div: f64) -> String {
        format_price(div, self.ex_per_div)
    }

    pub fn age_minutes(&self) -> u64 {
        http::now_secs().saturating_sub(self.fetched_at) / 60
    }
}

pub fn format_price(div: f64, ex_per_div: f64) -> String {
    if div >= 1.0 {
        if div >= 100.0 {
            format!("{div:.0} div")
        } else {
            format!("{div:.1} div")
        }
    } else {
        let ex = div * ex_per_div.max(1.0);
        if ex >= 10.0 {
            format!("{ex:.0} ex")
        } else if ex >= 0.1 {
            format!("{ex:.1} ex")
        } else {
            format!("{ex:.2} ex")
        }
    }
}

#[derive(Default)]
pub struct Economy {
    data: RwLock<Option<Arc<EconomyData>>>,
    loading: AtomicBool,
    pub last_error: Mutex<Option<String>>,
}

impl Economy {
    pub fn get(&self) -> Option<Arc<EconomyData>> {
        self.data.read().unwrap().clone()
    }

    pub fn is_loading(&self) -> bool {
        self.loading.load(Ordering::Relaxed)
    }

    fn cache_name(league: &str) -> String {
        let slug: String = league.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
        format!("economy4-{}.json", slug.to_lowercase())
    }

    /// Cached prices regardless of age (for the offline screenshot test mode).
    pub fn load_cached_any(league: &str) -> Option<EconomyData> {
        let mut d: EconomyData = http::read_cache_any(&Self::cache_name(league))?;
        d.build_index();
        Some(d)
    }

    /// Makes sure prices for `league` are loaded and fresh. Non-blocking; calls `done` when finished.
    pub fn ensure(self: &Arc<Self>, league: &str, done: impl FnOnce() + Send + 'static) {
        self.load(league, false, done);
    }

    /// Fetches fresh prices from poe.ninja right now (ignores the 30 minute cache).
    pub fn refresh(self: &Arc<Self>, league: &str, done: impl FnOnce() + Send + 'static) {
        self.load(league, true, done);
    }

    fn load(self: &Arc<Self>, league: &str, force: bool, done: impl FnOnce() + Send + 'static) {
        if !force {
            if let Some(d) = self.get() {
                if d.league == league && d.age_minutes() < MAX_AGE.as_secs() / 60 {
                    return;
                }
            }
        }
        if self.loading.swap(true, Ordering::SeqCst) {
            return;
        }
        let me = Arc::clone(self);
        let league = league.to_string();
        std::thread::Builder::new()
            .name("economy".into())
            .spawn(move || {
                // fresh disk cache first (no network at all on quick restarts)
                let fresh_cache = if force { None } else { http::read_cache::<EconomyData>(&Self::cache_name(&league), MAX_AGE) };
                if let Some(mut cached) = fresh_cache {
                    cached.build_index();
                    *me.data.write().unwrap() = Some(Arc::new(cached));
                } else {
                    match fetch_all(&league) {
                        Ok(mut data) => {
                            http::write_cache(&Self::cache_name(&league), &data);
                            data.build_index();
                            *me.data.write().unwrap() = Some(Arc::new(data));
                            *me.last_error.lock().unwrap() = None;
                        }
                        Err(e) => {
                            log::warn!("economy fetch failed: {e}");
                            *me.last_error.lock().unwrap() = Some(e);
                            // offline fallback: stale cache is better than nothing
                            if me.get().is_none() {
                                if let Some(mut stale) = http::read_cache_any::<EconomyData>(&Self::cache_name(&league)) {
                                    stale.build_index();
                                    *me.data.write().unwrap() = Some(Arc::new(stale));
                                }
                            }
                        }
                    }
                }
                me.loading.store(false, Ordering::SeqCst);
                done();
            })
            .ok();
    }
}

// ---- poe.ninja response shapes (only the fields we use) ----

#[derive(Deserialize)]
struct Rates {
    #[serde(default)]
    exalted: f64,
    #[serde(default)]
    chaos: f64,
}

#[derive(Deserialize)]
struct Core {
    rates: Option<Rates>,
}

#[derive(Deserialize)]
struct Sparkline {
    #[serde(rename = "totalChange")]
    total_change: Option<f64>,
    #[serde(default)]
    data: Vec<Option<f64>>,
}

impl Sparkline {
    fn points(&self) -> Vec<f64> {
        self.data.iter().map(|v| v.unwrap_or(0.0)).collect()
    }
}

#[derive(Deserialize)]
struct ExchangeLine {
    id: String,
    #[serde(rename = "primaryValue")]
    primary_value: Option<f64>,
    #[serde(rename = "volumePrimaryValue", default)]
    volume: Option<f64>,
    sparkline: Option<Sparkline>,
}

#[derive(Deserialize)]
struct ExchangeItem {
    id: String,
    name: String,
    #[serde(default)]
    image: String,
}

#[derive(Deserialize)]
struct ExchangeOverview {
    core: Option<Core>,
    #[serde(default)]
    lines: Vec<ExchangeLine>,
    #[serde(default)]
    items: Vec<ExchangeItem>,
}

#[derive(Deserialize)]
struct StashLine {
    name: String,
    #[serde(rename = "baseType", default)]
    base_type: String,
    #[serde(default)]
    icon: String,
    #[serde(rename = "primaryValue")]
    primary_value: Option<f64>,
    #[serde(rename = "listingCount", default)]
    listing_count: u32,
    #[serde(default)]
    corrupted: bool,
    #[serde(rename = "sparkLine")]
    spark_line: Option<Sparkline>,
}

#[derive(Deserialize)]
struct StashOverview {
    core: Option<Core>,
    #[serde(default)]
    lines: Vec<StashLine>,
}

#[derive(Deserialize, Clone)]
pub struct League {
    pub name: String,
}

pub fn fetch_leagues() -> Result<Vec<String>, String> {
    let list: Vec<League> = http::get_json(&format!("{NINJA}/leagues"))?;
    Ok(list.into_iter().map(|l| l.name).collect())
}

fn fetch_all(league: &str) -> Result<EconomyData, String> {
    let lg = http::url_encode(league);
    let mut data = EconomyData { league: league.to_string(), fetched_at: http::now_secs(), ..Default::default() };
    let mut errors = 0;

    for ty in EXCHANGE_TYPES {
        let url = format!("{NINJA}/exchange/current/overview?league={lg}&type={ty}");
        match http::get_json::<ExchangeOverview>(&url) {
            Ok(ov) => {
                if let Some(r) = ov.core.and_then(|c| c.rates) {
                    if r.exalted > 0.0 {
                        data.ex_per_div = r.exalted;
                        data.chaos_per_div = r.chaos;
                    }
                }
                let items: HashMap<&str, &ExchangeItem> = ov.items.iter().map(|i| (i.id.as_str(), i)).collect();
                for line in &ov.lines {
                    let (Some(item), Some(v)) = (items.get(line.id.as_str()), line.primary_value) else { continue };
                    data.items.push(PriceEntry {
                        name: item.name.clone(),
                        div: v,
                        icon: item.image.clone(),
                        category: ty.to_string(),
                        change: line.sparkline.as_ref().and_then(|s| s.total_change),
                        base_type: String::new(),
                        listings: 0,
                        spark: line.sparkline.as_ref().map(|s| s.points()).unwrap_or_default(),
                        volume: line.volume.unwrap_or(0.0),
                    });
                }
            }
            Err(e) => {
                log::warn!("ninja {ty}: {e}");
                errors += 1;
            }
        }
        std::thread::sleep(Duration::from_millis(120)); // be gentle
    }

    for ty in UNIQUE_TYPES {
        let url = format!("{NINJA}/stash/current/item/overview?league={lg}&type={ty}");
        match http::get_json::<StashOverview>(&url) {
            Ok(ov) => {
                if data.ex_per_div <= 0.0 {
                    if let Some(r) = ov.core.and_then(|c| c.rates) {
                        data.ex_per_div = r.exalted;
                        data.chaos_per_div = r.chaos;
                    }
                }
                // prefer the non-corrupted variant per name (first occurrence wins in the index)
                let mut lines = ov.lines;
                lines.sort_by_key(|l| l.corrupted);
                for l in lines {
                    let Some(v) = l.primary_value else { continue };
                    data.items.push(PriceEntry {
                        name: l.name,
                        div: v,
                        icon: l.icon,
                        category: ty.to_string(),
                        change: l.spark_line.as_ref().and_then(|s| s.total_change),
                        spark: l.spark_line.as_ref().map(|s| s.points()).unwrap_or_default(),
                        volume: 0.0,
                        base_type: l.base_type,
                        listings: l.listing_count,
                    });
                }
            }
            Err(e) => {
                log::warn!("ninja {ty}: {e}");
                errors += 1;
            }
        }
        std::thread::sleep(Duration::from_millis(120));
    }

    if data.items.is_empty() {
        return Err(format!("Keine Preisdaten von poe.ninja erhalten ({errors} Fehler)"));
    }
    // Divine itself is not in the list as "1 div" - make sure conversions work
    if data.ex_per_div <= 0.0 {
        data.ex_per_div = 100.0;
    }
    log::info!("economy loaded: {} items, 1 div = {:.1} ex", data.items.len(), data.ex_per_div);
    Ok(data)
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unique_variants_prefer_most_traded() {
        let e = |base: &str, div: f64, listings: u32| PriceEntry {
            name: "Hrimnor's Hymn".into(),
            div,
            icon: String::new(),
            category: "UniqueWeapons".into(),
            change: None,
            base_type: base.into(),
            listings,
            spark: Vec::new(),
            volume: 0.0,
        };
        let mut d = EconomyData::default();
        d.items = vec![e("Runemastered Oak Greathammer", 0.91, 34), e("Runeforged Oak Greathammer", 0.41, 14), e("Oak Greathammer", 0.10, 204)];
        d.build_index();
        assert_eq!(d.find("Hrimnor's Hymn").unwrap().base_type, "Oak Greathammer");
        assert_eq!(d.find_unique("Hrimnor's Hymn", "Runemastered Oak Greathammer").unwrap().div, 0.91);
        assert_eq!(d.variants("hrimnor's hymn").len(), 3);
    }

    #[test]
    fn finds_copied_items() {
        let e = |name: &str, div: f64| PriceEntry { name: name.into(), div, ..Default::default() };
        let mut d = EconomyData::default();
        d.items = vec![e("Sanguar Resin", 0.1), e("Uncut Skill Gem (Level 18)", 0.2), e("Uncut Skill Gem (Level 19)", 0.3), e("Arakaali's Lust", 0.4)];
        d.build_index();
        let div = |text: &str| d.find_item(&crate::item::parse(text).unwrap()).map(|e| e.div);
        assert_eq!(div("Item Class: Stackable Currency\nRarity: Currency\nSanguar Resin\n--------\nStack Size: 1/20"), Some(0.1));
        assert_eq!(div("Item Class: Uncut Skill Gems\nRarity: Currency\nUncut Skill Gem\n--------\nLevel: 19"), Some(0.3));
        assert_eq!(div("Item Class: Uncut Skill Gems\nRarity: Currency\nUncut Skill Gem (Level 18)"), Some(0.2));
        assert_eq!(div("Item Class: Support Gems\nRarity: Gem\nArakaali's Lust\n--------\nSupport"), Some(0.4));
        assert_eq!(div("Item Class: Stackable Currency\nRarity: Currency\nMark of Silas"), None);
    }

    #[test]
    #[ignore]
    fn live_fetch() {
        let t = std::time::Instant::now();
        let d = super::fetch_all("Conquerors of Wraeclast").unwrap();
        for ty in EXCHANGE_TYPES {
            println!("{ty}: {}", d.in_category(ty).count());
            assert!(d.in_category(ty).count() > 0, "{ty} is empty");
        }
        println!("{} items in {:?}, spark sample {:?}", d.items.len(), t.elapsed(), d.items.first().map(|i| &i.spark));
    }
}