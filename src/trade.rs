//! Official PoE2 trade API (search + fetch) for items that have no fixed market price (rares etc.).

use crate::economy::EconomyData;
use crate::http;
use crate::ratelimit::{self, Pool, Priority};
use crate::item::{self, Item, Rarity};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

const API: &str = "https://www.pathofexile.com/api/trade2";

pub const DEFAULT_MARGIN: f32 = 0.9;

#[derive(Clone, Debug)]
pub struct StatFilter {
    pub id: String,
    pub text: String,
    /// as shown in game, with roll range
    pub display: String,
    pub kind: item::ModKind,
    /// "Prefix" / "Suffix" (advanced item description)
    pub affix: Option<&'static str>,
    /// the item's own value (first number of the mod)
    pub value: Option<f64>,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub enabled: bool,
    pub tier: Option<u32>,
    /// min = value * margin (per row slider)
    pub margin: f32,
}

/// Weapon/armour property filter ("equipment_filters" on the trade site / in-game Market).
#[derive(Clone, Debug)]
pub struct EquipFilter {
    pub key: &'static str,
    pub label: &'static str,
    pub value: f64,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub enabled: bool,
    pub margin: f32,
}

#[derive(Clone, Debug)]
pub struct Listing {
    pub amount: f64,
    pub currency: String,
    pub div: Option<f64>,
    pub online: bool,
    pub indexed: String,
    pub ilvl: Option<u32>,
    pub quality: Option<u32>,
    pub sockets: u32,
}

pub fn margin_min(value: f64, margin: f32) -> f64 {
    let v = value * margin as f64;
    if value.abs() >= 10.0 {
        v.floor()
    } else {
        (v * 100.0).floor() / 100.0
    }
}

/// Re-applies the price margin to all minimum values ("Preis-Marge" slider).
pub fn apply_margin(stats: &mut [StatFilter], equip: &mut [EquipFilter], margin: f32) {
    for f in stats {
        f.margin = margin;
        f.min = f.value.map(|v| margin_min(v, margin));
    }
    for f in equip {
        f.margin = margin;
        f.min = Some(if f.key == "rune_sockets" { f.value } else { margin_min(f.value, margin) });
    }
}

/// Listing status like the trade site / in-game Market ("securable" = Instant Buyout).
pub const STATUS_OPTIONS: &[(&str, &str)] = &[("securable", "Instant Buyout"), ("available", "Buyout + Persönlich"), ("online", "Online"), ("any", "Alle")];

/// Weapon DPS / defences of the item as trade filters (defaults: DPS for weapons, defences for armour).
pub fn build_equip_filters(it: &Item, margin: f32) -> Vec<EquipFilter> {
    let p = &it.props;
    let mut out = Vec::new();
    let mut push = |key, label, value: f64, enabled| {
        if value > 0.0 {
            out.push(EquipFilter { key, label, value, min: Some(margin_min(value, margin)), max: None, enabled, margin });
        }
    };
    if p.is_weapon() {
        push("dps", "Damage per Second", (p.dps() * 10.0).round() / 10.0, true);
        push("pdps", "Physical DPS", (p.pdps() * 10.0).round() / 10.0, false);
        push("edps", "Elemental DPS", (p.edps() * 10.0).round() / 10.0, false);
        push("aps", "Attacks per Second", p.aps.unwrap_or(0.0), false);
        push("crit", "Critical Chance", p.crit.unwrap_or(0.0), false);
        push("reload_time", "Reload Time", p.reload.unwrap_or(0.0), false);
    }

    push("ar", "Armour", p.armour.unwrap_or(0.0), true);
    push("ev", "Evasion", p.evasion.unwrap_or(0.0), true);
    push("es", "Energy Shield", p.es.unwrap_or(0.0), true);
    push("ward", "Runic Ward", p.ward.unwrap_or(0.0), false);
    push("block", "Block", p.block.unwrap_or(0.0), false);
    push("spirit", "Spirit", p.spirit.unwrap_or(0.0), false);
    push("rune_sockets", "Augmentable Sockets", p.sockets as f64, false);
    if let Some(f) = out.iter_mut().find(|f| f.key == "rune_sockets") {
        f.min = Some(f.value);
    }
    out
}

#[derive(Clone, Debug)]
pub struct TradeResult {
    pub search_id: String,
    pub total: u32,
    pub listings: Vec<Listing>,
    /// Rough estimate: median of the cheapest listings (in divines)
    pub estimate: Option<f64>,
    /// art of the first listing (rares have no poe.ninja icon)
    pub icon: Option<String>,
}


// ------------------------------------------------------------------ static data (cached 1 day)

#[derive(Deserialize, serde::Serialize, Default)]
struct StatsCache {
    /// "explicit|# to maximum life" -> "explicit.stat_3299347043"
    map: HashMap<String, String>,
    bases: HashSet<String>,
}

fn static_data() -> Result<&'static StatsCache, String> {
    static DATA: OnceLock<StatsCache> = OnceLock::new();
    static LOCK: Mutex<()> = Mutex::new(());
    if let Some(d) = DATA.get() {
        return Ok(d);
    }
    let _g = LOCK.lock().unwrap();
    if let Some(d) = DATA.get() {
        return Ok(d);
    }
    let cache_name = "trade-static.json";
    let data = match http::read_cache::<StatsCache>(cache_name, Duration::from_secs(24 * 3600)) {
        Some(c) => c,
        None => match fetch_static() {
            Ok(c) => {
                http::write_cache(cache_name, &c);
                c
            }
            Err(e) => http::read_cache_any(cache_name).ok_or(e)?,
        },
    };
    Ok(DATA.get_or_init(|| data))
}

fn fetch_static() -> Result<StatsCache, String> {
    #[derive(Deserialize)]
    struct Entry {
        id: Option<String>,
        text: Option<String>,
        #[serde(rename = "type")]
        ty: Option<String>,
    }
    #[derive(Deserialize)]
    struct Group {
        entries: Vec<Entry>,
    }
    #[derive(Deserialize)]
    struct Resp {
        result: Vec<Group>,
    }
    let stats: Resp = http::get_json(&format!("{API}/data/stats"))?;
    let mut map = HashMap::new();
    for g in stats.result {
        for e in g.entries {
            let (Some(id), Some(text)) = (e.id, e.text) else { continue };
            let ty = e.ty.unwrap_or_default();
            // multi-line stats: only first line is matched
            let first = text.lines().next().unwrap_or(&text);
            map.entry(format!("{ty}|{}", item::template(first).to_lowercase())).or_insert(id);
        }
    }
    let items: Resp = http::get_json(&format!("{API}/data/items"))?;
    let mut bases = HashSet::new();
    for g in items.result {
        for e in g.entries {
            if let Some(t) = e.ty {
                bases.insert(t);
            }
        }
    }
    Ok(StatsCache { map, bases })
}

/// The trade site's name for an OCR'd item or gem name ("Fragments of the Past" -> "Fragments Of The Past").
pub fn match_type(name: &str) -> Option<String> {
    let bases = &static_data().ok()?.bases;
    let lower = name.trim().to_lowercase();
    if let Some(b) = bases.iter().find(|b| b.to_lowercase() == lower) {
        return Some(b.clone());
    }
    let best = bases.iter().map(|b| (b, crate::gamedata::similarity(&lower, &b.to_lowercase()))).max_by(|a, b| a.1.total_cmp(&b.1))?;
    (best.1 >= 0.85).then(|| best.0.clone())
}

/// For magic items the base is hidden inside the name ("Hale Sapphire Ring of Ice").
pub fn resolve_base(it: &Item) -> String {
    if it.rarity != Rarity::Magic {
        return it.base.clone();
    }
    if let Ok(d) = static_data() {
        if let Some(b) = d.bases.iter().filter(|b| it.name.contains(b.as_str())).max_by_key(|b| b.len()) {
            return b.clone();
        }
    }
    it.base.clone()
}

/// Builds the stat filters for an item (all mods that exist on the trade site, min = margin * roll).
pub fn build_filters(it: &Item, margin: f32) -> Vec<StatFilter> {
    let Ok(data) = static_data() else { return Vec::new() };
    let mut out = Vec::new();
    for m in &it.mods {
        let tpl = item::template(&m.text).to_lowercase();
        let id = data
            .map
            .get(&format!("{}|{tpl}", m.kind.trade_prefix()))
            .or_else(|| data.map.get(&format!("explicit|{tpl}")));
        let Some(id) = id else { continue };
        let value = m.values.first().map(|v| {
            if m.values.len() >= 2 && m.text.contains(" to ") && m.text.contains("Adds") {
                (m.values[0] + m.values[1]) / 2.0
            } else {
                *v
            }
        });
        out.push(StatFilter {
            id: id.clone(),
            text: m.text.clone(),
            display: m.display.clone(),
            kind: m.kind,
            affix: m.affix,
            value,
            min: value.map(|v| margin_min(v, margin)),
            max: None,
            // implicits/runes rarely matter for price, explicits do
            enabled: matches!(m.kind, item::ModKind::Explicit | item::ModKind::Fractured | item::ModKind::Desecrated),
            tier: m.tier,
            margin,
        });
    }
    out
}

// ------------------------------------------------------------------ search


/// Trade site link for a finished API search.
pub fn trade_url(league: &str, search_id: &str) -> String {
    format!("https://www.pathofexile.com/trade2/search/poe2/{}/{search_id}", http::url_encode(league))
}

/// Trade site link that carries the whole query (gzip + base64), like the site's own share links.
/// Needs no API call, so it is never rate limited.
pub fn query_link(league: &str, query: &Value) -> String {
    use std::io::Write;
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    let _ = gz.write_all(query.to_string().as_bytes());
    let bytes = gz.finish().unwrap_or_default();
    format!("https://www.pathofexile.com/trade2/search/poe2/{}/{}", http::url_encode(league), base64url(&bytes))
}

fn base64url(data: &[u8]) -> String {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(data.len() * 4 / 3 + 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..=c.len() {
            out.push(T[(n >> (18 - 6 * i)) as usize & 63] as char);
        }
    }
    out
}

pub fn search(league: &str, query: Value, eco: Option<&EconomyData>) -> Result<TradeResult, String> {
    search_prio(league, query, eco, Priority::High)
}

pub fn search_prio(league: &str, query: Value, eco: Option<&EconomyData>, prio: Priority) -> Result<TradeResult, String> {
    let body = json!({ "query": query, "sort": { "price": "asc" } });
    search_body(league, body, eco, prio)
}

/// The trade query for an item with the selected filters. `corrupted`: None = either.
pub fn build_query(it: &Item, filters: &[StatFilter], equip: &[EquipFilter], status: &str, exact_base: bool, corrupted: Option<bool>) -> Value {
    let mut query = json!({
        "status": { "option": status },
        "stats": [{
            "type": "and",
            "filters": filters.iter().filter(|f| f.enabled).map(|f| {
                let mut v = json!({ "id": f.id, "disabled": false });
                let mut val = serde_json::Map::new();
                if let Some(min) = f.min { val.insert("min".into(), json!(min)); }
                if let Some(max) = f.max { val.insert("max".into(), json!(max)); }
                if !val.is_empty() { v["value"] = Value::Object(val); }
                v
            }).collect::<Vec<_>>()
        }],
        "filters": {}
    });
    match it.rarity {
        Rarity::Unique => {
            query["name"] = json!(it.name);
            query["type"] = json!(it.base);
        }
        Rarity::Gem | Rarity::Currency | Rarity::Other => {
            query["type"] = json!(it.name);
        }
        // normal/magic/rare: search the item category (like the market's "Item Category: Ring"),
        // the exact base only when asked for or when the class is unknown
        _ => match category_for(&it.class) {
            Some((cat, _)) if !exact_base => {
                query["filters"]["type_filters"] = json!({ "filters": { "category": { "option": cat } } });
            }
            _ => query["type"] = json!(resolve_base(it)),
        },
    }
    let mut misc = serde_json::Map::new();
    if let Some(c) = corrupted.filter(|_| it.rarity != Rarity::Currency) {
        misc.insert("corrupted".into(), json!({ "option": if c { "true" } else { "false" } }));
    }
    if let Some(lvl) = it.gem_level {
        misc.insert("gem_level".into(), json!({ "min": lvl }));
    }
    if it.rarity == Rarity::Rare || it.rarity == Rarity::Magic {
        if let Some(ilvl) = it.item_level {
            let base_search = exact_base || category_for(&it.class).is_none();
            if base_search && filters.iter().all(|f| !f.enabled) {
                // base-only search: item level matters
                misc.insert("ilvl".into(), json!({ "min": ilvl.min(82) }));
            }
        }
    }
    if !misc.is_empty() {
        query["filters"]["misc_filters"] = json!({ "filters": misc });
    }
    let mut eq = serde_json::Map::new();
    for f in equip.iter().filter(|f| f.enabled) {
        let mut val = serde_json::Map::new();
        if let Some(min) = f.min {
            val.insert("min".into(), json!(min));
        }
        if let Some(max) = f.max {
            val.insert("max".into(), json!(max));
        }
        eq.insert(f.key.into(), Value::Object(val));
    }
    if !eq.is_empty() {
        query["filters"]["equipment_filters"] = json!({ "filters": eq });
    }
    query
}

/// Trade-site item category for the clipboard's "Item Class" (id, label as on the market).
pub fn category_for(class: &str) -> Option<(&'static str, &'static str)> {
    let c = class.to_ascii_lowercase();
    let c = c.trim();
    Some(match c {
        "rings" => ("accessory.ring", "Ring"),
        "amulets" => ("accessory.amulet", "Amulet"),
        "belts" => ("accessory.belt", "Belt"),
        "helmets" => ("armour.helmet", "Helmet"),
        "body armours" => ("armour.chest", "Body Armour"),
        "gloves" => ("armour.gloves", "Gloves"),
        "boots" => ("armour.boots", "Boots"),
        "quivers" => ("armour.quiver", "Quiver"),
        "shields" => ("armour.shield", "Shield"),
        "foci" => ("armour.focus", "Focus"),
        "bucklers" => ("armour.buckler", "Buckler"),
        "claws" => ("weapon.claw", "Claw"),
        "daggers" => ("weapon.dagger", "Dagger"),
        "one hand swords" => ("weapon.onesword", "One-Handed Sword"),
        "one hand axes" => ("weapon.oneaxe", "One-Handed Axe"),
        "one hand maces" => ("weapon.onemace", "One-Handed Mace"),
        "spears" => ("weapon.spear", "Spear"),
        "flails" => ("weapon.flail", "Flail"),
        "two hand swords" => ("weapon.twosword", "Two-Handed Sword"),
        "two hand axes" => ("weapon.twoaxe", "Two-Handed Axe"),
        "two hand maces" => ("weapon.twomace", "Two-Handed Mace"),
        "quarterstaves" => ("weapon.warstaff", "Quarterstaff"),
        "talismans" => ("weapon.talisman", "Talisman"),
        "bows" => ("weapon.bow", "Bow"),
        "crossbows" => ("weapon.crossbow", "Crossbow"),
        "wands" => ("weapon.wand", "Wand"),
        "sceptres" => ("weapon.sceptre", "Sceptre"),
        "staves" => ("weapon.staff", "Staff"),
        "traps" => ("weapon.trap", "Trap"),
        "jewels" => ("jewel", "Jewel"),
        "life flasks" => ("flask.life", "Life Flask"),
        "mana flasks" => ("flask.mana", "Mana Flask"),
        "charms" => ("flask.charm", "Charm"),
        "waystones" => ("map.waystone", "Waystone"),
        "tablets" | "precursor tablets" => ("map.tablet", "Tablet"),
        "relics" => ("sanctum.relic", "Relic"),
        _ => return None,
    })
}

/// One trade API request under the rate limiter: waits if needed, reads the limit headers.
fn limited(pool: Pool, prio: Priority, req: impl FnOnce() -> Result<ureq::Response, ureq::Error>) -> Result<Value, String> {
    let max_wait = Duration::from_secs(20);
    ratelimit::acquire(pool, prio, max_wait)?;
    match req() {
        Ok(r) => {
            ratelimit::record(pool, r.header("X-Rate-Limit-Ip"), r.header("X-Rate-Limit-Ip-State"));
            r.into_json().map_err(|e| e.to_string())
        }
        Err(ureq::Error::Status(429, r)) => {
            let secs = r.header("Retry-After").and_then(|s| s.trim().parse::<u64>().ok()).unwrap_or(60);
            ratelimit::record(pool, r.header("X-Rate-Limit-Ip"), r.header("X-Rate-Limit-Ip-State"));
            ratelimit::blocked(pool, secs);
            Err(format!("Trade-Seite hat zu viele Anfragen gemeldet – gesperrt für {secs} s"))
        }
        Err(e) => Err(http::err_text(e)),
    }
}

fn search_body(league: &str, body: Value, eco: Option<&EconomyData>, prio: Priority) -> Result<TradeResult, String> {
    let url = format!("{API}/search/poe2/{}", http::url_encode(league));
    let resp = limited(Pool::Search, prio, || http::agent().post(&url).set("Accept", "application/json").send_json(body))?;

    let search_id = resp["id"].as_str().unwrap_or_default().to_string();
    let total = resp["total"].as_u64().unwrap_or(0) as u32;
    let ids: Vec<String> = resp["result"]
        .as_array()
        .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).take(10).collect())
        .unwrap_or_default();

    let mut listings = Vec::new();
    let mut icon = None;
    for chunk in ids.chunks(10) {
        let url = format!("{API}/fetch/{}?query={search_id}&realm=poe2", chunk.join(","));
        let fetched = limited(Pool::Fetch, prio, || http::agent().get(&url).set("Accept", "application/json").call())?;
        for r in fetched["result"].as_array().into_iter().flatten() {
            let l = &r["listing"];
            if icon.is_none() {
                icon = r["item"]["icon"].as_str().map(String::from);
            }
            let amount = l["price"]["amount"].as_f64().unwrap_or(0.0);
            let currency = l["price"]["currency"].as_str().unwrap_or("").to_string();
            if currency.is_empty() {
                continue;
            }
            listings.push(Listing {
                div: eco.and_then(|e| currency_to_div(e, &currency, amount)),
                amount,
                currency,
                online: !l["account"]["online"].is_null(),
                indexed: l["indexed"].as_str().map(time_ago).unwrap_or_default(),
                ilvl: r["item"]["ilvl"].as_u64().map(|v| v as u32),
                quality: r["item"]["properties"].as_array().and_then(|props| {
                    props.iter().find(|p| p["name"].as_str().is_some_and(|n| n.contains("Quality"))).and_then(|p| {
                        p["values"][0][0].as_str().and_then(|s| item::numbers(s).first().map(|v| *v as u32))
                    })
                }),
                sockets: r["item"]["sockets"].as_array().map_or(0, |a| a.len() as u32),
            });
        }
    }

    let estimate = estimate_divs(listings.iter().filter_map(|l| l.div).collect());
    Ok(TradeResult { search_id, total, listings, estimate, icon })
}

/// Trade currency id ("exalted", "divine", ...) -> value in divines.
pub fn currency_to_div(eco: &EconomyData, cur: &str, amount: f64) -> Option<f64> {
    match cur {
        "divine" => Some(amount),
        "exalted" => Some(amount / eco.ex_per_div.max(1.0)),
        "chaos" if eco.chaos_per_div > 0.0 => Some(amount / eco.chaos_per_div),
        _ => eco.find(currency_name(cur)?).map(|e| e.div * amount),
    }
}

/// Price estimate from listings, converting with `eco` (for results fetched before prices were loaded).
pub fn estimate(listings: &[Listing], eco: &EconomyData) -> Option<f64> {
    estimate_divs(listings.iter().filter_map(|l| l.div.or_else(|| currency_to_div(eco, &l.currency, l.amount))).collect())
}

/// Ignores the cheapest outliers (price fixers) and takes the median of the next few.
fn estimate_divs(mut vals: Vec<f64>) -> Option<f64> {
    vals.sort_by(|a, b| a.partial_cmp(b).unwrap());
    if vals.len() >= 3 {
        let skip = (vals.len() / 5).min(2);
        let slice = &vals[skip..vals.len().min(skip + 6)];
        Some(slice[slice.len() / 2])
    } else {
        vals.first().copied()
    }
}

/// The usual asking price among the cheapest listings: most frequent (amount, currency),
/// ties go to the cheaper one. Returns (amount, currency, count, considered).
pub fn common_ask(listings: &[Listing]) -> Option<(f64, String, usize, usize)> {
    let cheap: Vec<&Listing> = listings.iter().take(10).collect();
    let mut groups: Vec<(f64, &str, usize)> = Vec::new();
    for l in &cheap {
        match groups.iter_mut().find(|g| g.0 == l.amount && g.1 == l.currency) {
            Some(g) => g.2 += 1,
            None => groups.push((l.amount, &l.currency, 1)),
        }
    }
    // listings are sorted by price, so the first group with the highest count is the cheapest
    let best = groups.iter().fold(None::<&(f64, &str, usize)>, |acc, g| match acc {
        Some(a) if a.2 >= g.2 => Some(a),
        _ => Some(g),
    })?;
    Some((best.0, best.1.to_string(), best.2, cheap.len()))
}

/// Trade currency id -> item name (for prices and icons).
pub fn currency_name(cur: &str) -> Option<&'static str> {
    Some(match cur {
        "divine" => "Divine Orb",
        "exalted" => "Exalted Orb",
        "chaos" => "Chaos Orb",
        "annul" => "Orb of Annulment",
        "alch" => "Orb of Alchemy",
        "regal" => "Regal Orb",
        "vaal" => "Vaal Orb",
        "mirror" => "Mirror of Kalandra",
        "aug" => "Orb of Augmentation",
        "transmute" => "Orb of Transmutation",
        "chance" => "Orb of Chance",
        "gcp" => "Gemcutter's Prism",
        "bauble" => "Glassblower's Bauble",
        "artificers" => "Artificer's Orb",
        "fracturing-orb" => "Fracturing Orb",
        _ => return None,
    })
}
pub fn currency_label(cur: &str) -> &str {
    match cur {
        "divine" => "div",
        "exalted" => "ex",
        "chaos" => "c",
        "annul" => "annul",
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Live test against the real trade API: `cargo test -- --ignored live_trade --nocapture`
    #[test]
    #[ignore]
    fn live_trade() {
        let text = "Item Class: Rings\nRarity: Rare\nTest Loop\nSapphire Ring\n--------\nItem Level: 75\n--------\n+12% to Cold Resistance (implicit)\n--------\n+40 to maximum Life\n+30% to Fire Resistance";
        let it = item::parse(text).unwrap();
        let filters = build_filters(&it, DEFAULT_MARGIN);
        println!("filters: {filters:#?}");
        assert!(filters.len() >= 2, "stat mapping failed");
        let league = std::env::var("LEAGUE").unwrap_or("Standard".into());
        let r = search(&league, build_query(&it, &filters, &[], "online", false, Some(false)), None).expect("search failed");
        println!("total {} listings {} first {:?}", r.total, r.listings.len(), r.listings.first());
        assert!(!r.search_id.is_empty());
    }

    #[test]
    fn corrupted_is_a_choice() {
        let it = crate::item::parse("Item Class: Rings\nRarity: Rare\nTest Loop\nRuby Ring\n--------\nItem Level: 56\n--------\nCorrupted").unwrap();
        let option = |c| build_query(&it, &[], &[], "securable", false, c)["filters"]["misc_filters"]["filters"]["corrupted"]["option"].clone();
        assert_eq!((option(Some(true)), option(Some(false)), option(None)), (json!("true"), json!("false"), Value::Null));
    }

    /// LEAGUE=... cargo test live_skill -- --ignored --nocapture (4 searches)
    #[test]
    #[ignore]
    fn live_skill() {
        let t = "Item Class: Gloves\nRarity: Unique\nBlueflame Bracers\nGoldcast Cuffs\n--------\nItem Level: 81\n--------\n20% increased Magnitude of Damaging Ailments you inflict (rune)\n--------\nGrants Skill: Level 19 Frostflame\n--------\n+30(20-30)% to Cold Resistance";
        let it = item::parse(t).unwrap();
        let mut filters = build_filters(&it, DEFAULT_MARGIN);
        filters.iter().for_each(|f| println!("{:?} {} min {:?}", f.kind, f.id, f.min));
        let league = std::env::var("LEAGUE").unwrap();
        let mut total = |kind: Option<item::ModKind>, min: Option<f64>| {
            for f in &mut filters {
                f.enabled = Some(f.kind) == kind;
                f.min = min;
            }
            std::thread::sleep(Duration::from_secs(6));
            let mut q = build_query(&it, &filters, &[], "securable", false, None);
            q.as_object_mut().unwrap().remove("type");
            search(&league, q, None).expect("search failed").total
        };
        let all = total(None, None);
        let high = total(Some(item::ModKind::Skill), Some(19.0));
        let too_high = total(Some(item::ModKind::Skill), Some(40.0));
        let rune = total(Some(item::ModKind::Rune), Some(1.0));
        println!("all {all}, level 19+ {high}, level 40+ {too_high}, with the rune {rune}");
        assert!(high > 0 && high < all && too_high == 0);
    }

    #[test]
    fn common_ask_picks_most_frequent() {
        let l = |amount: f64, cur: &str| Listing {
            amount,
            currency: cur.into(),
            div: None,
            online: true,
            indexed: String::new(),
            ilvl: None,
            quality: None,
            sockets: 0,
        };
        let list = vec![l(1.0, "exalted"), l(1.0, "alch"), l(1.0, "alch"), l(1.0, "alch"), l(2.0, "exalted"), l(2.0, "exalted")];
        assert_eq!(common_ask(&list), Some((1.0, "alch".into(), 3, 6)));
        // tie -> cheapest (first) group
        let list = vec![l(1.0, "exalted"), l(1.0, "exalted"), l(3.0, "chaos"), l(3.0, "chaos")];
        assert_eq!(common_ask(&list).unwrap().1, "exalted");
        assert_eq!(common_ask(&[]), None);
    }

    #[test]
    fn rare_ring_searches_category() {
        let text = "Item Class: Rings\nRarity: Normal\nRuby Ring\n--------\nItem Level: 56\n--------\n+21(20-30)% to Fire Resistance (implicit)";
        let it = crate::item::parse(text).unwrap();
        let q = build_query(&it, &[], &[], "securable", false, Some(false));
        assert_eq!(q["filters"]["type_filters"]["filters"]["category"]["option"], "accessory.ring");
        assert!(q.get("type").is_none() && q.get("name").is_none());
        assert!(q["filters"]["misc_filters"]["filters"].get("ilvl").is_none());
        let q = build_query(&it, &[], &[], "securable", true, Some(false));
        assert_eq!(q["type"], "Ruby Ring");
        assert!(q["filters"].get("type_filters").is_none());
    }

    #[test]
    fn link_roundtrip() {
        use std::io::Read;
        let q = json!({"status":{"option":"securable"},"stats":[{"type":"and","filters":[]}]});
        let link = query_link("Conquerors of Wraeclast", &q);
        assert!(link.starts_with("https://www.pathofexile.com/trade2/search/poe2/Conquerors%20of%20Wraeclast/H4sI"));
        let b64 = link.rsplit('/').next().unwrap();
        // decode base64url
        let t = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
        let mut bits = 0u32;
        let mut n = 0;
        let mut bytes = Vec::new();
        for ch in b64.bytes() {
            bits = bits << 6 | t.iter().position(|&x| x == ch).unwrap() as u32;
            n += 6;
            if n >= 8 {
                n -= 8;
                bytes.push((bits >> n) as u8);
            }
        }
        let mut s = String::new();
        flate2::read::GzDecoder::new(&bytes[..]).read_to_string(&mut s).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&s).unwrap(), q);
    }

    #[test]
    #[ignore]
    fn live_equip() {
        let t = "Item Class: Bows\nRarity: Rare\nGrim Thirst\nRecurve Bow\n--------\nPhysical Damage: 41-77 (augmented)\nCritical Hit Chance: 5.00%\nAttacks per Second: 1.10\n--------\nItem Level: 79\n--------\n+30(25-35)% increased Physical Damage";
        let it = item::parse(t).unwrap();
        let equip = build_equip_filters(&it, DEFAULT_MARGIN);
        println!("equip: {equip:#?}");
        assert!(equip.iter().any(|f| f.key == "dps" && f.enabled));
        let league = std::env::var("LEAGUE").unwrap_or("Standard".into());
        let q = build_query(&it, &[], &equip, "securable", false, Some(false));
        println!("{}", query_link(&league, &q));
        let r = search(&league, q, None).expect("search failed");
        println!("total {} listings {}", r.total, r.listings.len());
        for l in &r.listings {
            println!("{} {} ilvl {:?} q {:?} sockets {} {}", l.amount, l.currency, l.ilvl, l.quality, l.sockets, l.indexed);
        }
        assert!(r.total > 0);
    }
}

/// ISO timestamp -> "5 min", "3 h", "2 d"
fn time_ago(iso: &str) -> String {
    // minimal parser for "2026-12-13T10:20:30Z"
    let parse = || -> Option<u64> {
        let (date, time) = iso.split_once('T')?;
        let mut d = date.split('-').map(|p| p.parse::<i64>().ok());
        let (y, m, day) = (d.next()??, d.next()??, d.next()??);
        let mut t = time.trim_end_matches('Z').split(':').map(|p| p.parse::<f64>().ok());
        let (hh, mm, ss) = (t.next()??, t.next()??, t.next()??);
        // days from civil (Howard Hinnant)
        let y2 = if m <= 2 { y - 1 } else { y };
        let era = if y2 >= 0 { y2 } else { y2 - 399 } / 400;
        let yoe = y2 - era * 400;
        let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + day - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        let days = era * 146097 + doe - 719468;
        Some((days * 86400) as u64 + (hh * 3600.0 + mm * 60.0 + ss) as u64)
    };
    let Some(ts) = parse() else { return String::new() };
    let diff = http::now_secs().saturating_sub(ts);
    match diff {
        0..=3599 => format!("{} min", diff / 60),
        3600..=86399 => format!("{} h", diff / 3600),
        _ => format!("{} d", diff / 86400),
    }

}
