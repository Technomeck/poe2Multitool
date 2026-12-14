//! "Upgrade Item": finds listings that are better than the item the user wears now and that the
//! character can actually equip (level and attributes as upper limits on the trade site).
//!
//! The trade site shows physical damage and defences of uncorrupted items at 20 % quality, so the
//! user's own item is converted the same way before "x % better" is applied.

use crate::item::{self, Item, ModKind};
use crate::settings::Character;
use crate::trade::{self, StatFilter};
use serde_json::{json, Value};

pub const DEFAULT_PERCENT: f32 = 10.0;
pub const MAX_PERCENT: f32 = 150.0;

/// A weapon/armour value the new item has to reach.
#[derive(Clone, Debug)]
pub struct Goal {
    /// key of the trade site's equipment filter
    pub key: &'static str,
    pub label: &'static str,
    /// the own item's value, as the trade site would show it
    pub value: f64,
    /// true: `percent` better than now, false: at least as good as now
    pub better: bool,
    /// minimum typed by the user instead of the automatic one (may be worse than now)
    pub custom: Option<f64>,
    pub enabled: bool,
}

#[derive(Clone, Debug)]
pub struct Plan {
    pub item: Item,
    pub goals: Vec<Goal>,
    /// `min` is only set when the user typed an own minimum
    pub mods: Vec<StatFilter>,
    /// only this base type (uniques: only this unique) instead of the whole category
    pub exact: bool,
    /// how many of the enabled mods a listing must have
    pub need: usize,
    pub percent: f32,
    /// Str/Dex/Int the own item gives (missing once it is taken off)
    pub gives: [u32; 3],
    pub worn: bool,
    pub corrupted: bool,
    pub uniques: bool,
}

/// Only gear can be upgraded (no currency, gems, maps, flasks).
pub fn supported(it: &Item) -> bool {
    trade::category_for(&it.class)
        .is_some_and(|(c, _)| c == "jewel" || ["weapon.", "armour.", "accessory."].iter().any(|p| c.starts_with(p)))
}

/// Factor from the item's quality to the 20 % the trade site assumes.
pub fn quality_factor(it: &Item) -> f64 {
    let q = it.quality.unwrap_or(0);
    if it.corrupted || q >= 20 {
        1.0
    } else {
        1.2 / (1.0 + q as f64 / 100.0)
    }
}

/// Rounded down, so the own value never fails its own filter.
fn floor_to(v: f64) -> f64 {
    let d = if v.abs() >= 10.0 { 10.0 } else { 100.0 };
    (v * d + 1e-6).floor() / d
}

fn target(value: f64, percent: f32, better: bool) -> f64 {
    floor_to(if better { value * (1.0 + percent as f64 / 100.0) } else { value })
}

impl Goal {
    pub fn min(&self, percent: f32) -> f64 {
        self.custom.unwrap_or_else(|| target(self.value, percent, self.better))
    }
}

fn build_goals(it: &Item) -> Vec<Goal> {
    let mut p = it.props.clone();
    let f = quality_factor(it);
    p.phys = p.phys.map(|(a, b)| (a * f, b * f));
    for v in [&mut p.armour, &mut p.evasion, &mut p.es] {
        *v = v.map(|x| x * f);
    }
    let mut out = Vec::new();
    let mut push = |key, label, value: f64, better, enabled| {
        if value > 0.0 {
            out.push(Goal { key, label, value, better, custom: None, enabled });
        }
    };
    if p.is_weapon() {
        // the damage type the weapon lives from must not get worse
        let phys = p.pdps() >= p.dps() / 2.0;
        push("dps", "DPS gesamt", p.dps(), true, true);
        push("pdps", "Physical DPS", p.pdps(), false, phys);
        push("edps", "Elemental DPS", p.edps(), false, !phys && p.edps() >= p.dps() / 2.0);
        push("aps", "Angriffe pro Sekunde", p.aps.unwrap_or(0.0), false, true);
        push("crit", "Krit-Chance", p.crit.unwrap_or(0.0), false, false);
    }
    push("ar", "Armour", p.armour.unwrap_or(0.0), true, true);
    push("ev", "Evasion", p.evasion.unwrap_or(0.0), true, true);
    push("es", "Energy Shield", p.es.unwrap_or(0.0), true, true);
    push("ward", "Runic Ward", p.ward.unwrap_or(0.0), false, false);
    push("block", "Block", p.block.unwrap_or(0.0), false, false);
    push("spirit", "Spirit", p.spirit.unwrap_or(0.0), false, false);
    out
}

/// Str/Dex/Int from the item's mods (runes included).
fn attributes(it: &Item) -> [u32; 3] {
    let mut out = [0; 3];
    for m in &it.mods {
        let tpl = item::template(&m.text).to_lowercase();
        let (Some(what), Some(v)) = (tpl.strip_prefix("# to "), m.values.first()) else { continue };
        let all = what == "all attributes";
        // "dexterity" or "strength and dexterity", nothing else ("# to dexterity per ..." is not flat)
        let parts: Vec<&str> = what.split(" and ").collect();
        const NAMES: [&str; 3] = ["strength", "dexterity", "intelligence"];
        if !all && !parts.iter().all(|p| NAMES.contains(p)) {
            continue;
        }
        for (i, n) in NAMES.iter().enumerate() {
            if all || parts.contains(n) {
                out[i] += *v as u32;
            }
        }
    }
    out
}

/// Local mods that are already part of DPS / defences: asking for them again would only exclude good items.
fn covered(text: &str, goals: &[Goal]) -> bool {
    let has = |k: &str| goals.iter().any(|g| g.key == k);
    let t = text.to_lowercase();
    if has("dps")
        && ((t.starts_with("adds ") && t.ends_with(" damage"))
            || t.ends_with("% increased physical damage")
            || t.ends_with("% increased attack speed")
            || t.ends_with("to critical hit chance"))
    {
        return true;
    }
    let tail = item::template(&t);
    let tail = tail.strip_prefix("#% increased ").or_else(|| tail.strip_prefix("# to ")).unwrap_or("");
    let tail = tail.strip_prefix("maximum ").unwrap_or(tail);
    (has("ar") || has("ev") || has("es"))
        && !tail.is_empty()
        && tail.replace(',', " and").split(" and ").all(|p| matches!(p.trim(), "armour" | "evasion" | "evasion rating" | "energy shield"))
}

impl Plan {
    pub fn new(it: Item, percent: f32) -> Self {
        Self {
            goals: build_goals(&it),
            mods: Vec::new(),
            need: 0,
            percent,
            gives: attributes(&it),
            worn: true,
            corrupted: it.corrupted,
            uniques: it.rarity == item::Rarity::Unique,
            exact: it.rarity == item::Rarity::Unique,
            item: it,
        }
    }

    /// Weapons/armour are compared by DPS/defences, everything else by its mods.
    pub fn by_mods(&self) -> bool {
        !self.goals.iter().any(|g| g.better)
    }

    pub fn set_mods(&mut self, filters: Vec<StatFilter>) {
        self.mods = filters
            .into_iter()
            .filter(|f| matches!(f.kind, ModKind::Explicit | ModKind::Fractured | ModKind::Desecrated | ModKind::Crafted))
            .filter(|f| !covered(&f.text, &self.goals))
            .collect();
        let on = self.by_mods();
        for m in &mut self.mods {
            m.enabled = on && m.value.is_some();
            m.min = None;
        }
        // the same three or more mods, all better, hardly exist: half of them is a useful start
        let n = self.mods_on();
        self.need = n.div_ceil(2).max(n.min(2));
    }

    pub fn mods_on(&self) -> usize {
        self.mods.iter().filter(|m| m.enabled).count()
    }

    /// After a mod was (de)selected: on weapons/armour every chosen mod is wanted.
    pub fn mods_changed(&mut self) {
        let n = self.mods_on();
        self.need = if self.by_mods() { self.need.clamp(n.min(1), n) } else { n };
    }

    pub fn mod_min(&self, m: &StatFilter) -> Option<f64> {
        m.value.map(|v| m.min.unwrap_or_else(|| target(v, self.percent, self.by_mods())))
    }

    /// The slider was moved: it replaces the own minimums it is in charge of.
    pub fn percent_changed(&mut self) {
        for g in self.goals.iter_mut().filter(|g| g.better) {
            g.custom = None;
        }
        if self.by_mods() {
            self.mods.iter_mut().for_each(|m| m.min = None);
        }
    }

    fn is_unique(&self) -> bool {
        self.item.rarity == item::Rarity::Unique
    }

    /// What `exact` searches for: the unique itself or the base type.
    pub fn exact_name(&self) -> String {
        if self.is_unique() {
            self.item.name.clone()
        } else {
            trade::resolve_base(&self.item)
        }
    }

    /// Highest (level, [str, dex, int]) an item may require; None = no limit.
    pub fn limits(&self, ch: &Character) -> (Option<u32>, [Option<u32>; 3]) {
        let set = |v: u32| (v > 0).then_some(v);
        let mut attrs = [set(ch.strength), set(ch.dexterity), set(ch.intelligence)];
        if self.worn {
            for (a, g) in attrs.iter_mut().zip(self.gives) {
                *a = a.map(|v| v.saturating_sub(g));
            }
        }
        (set(ch.level), attrs)
    }

    /// Category/base, rarity, requirements: everything except the wanted values.
    pub fn base_query(&self, ch: &Character, status: &str) -> Value {
        let mut types = serde_json::Map::new();
        if let (false, Some((cat, _))) = (self.exact, trade::category_for(&self.item.class)) {
            types.insert("category".into(), json!({ "option": cat }));
        }
        if !self.uniques && !(self.exact && self.is_unique()) {
            types.insert("rarity".into(), json!({ "option": "nonunique" }));
        }
        let mut q = json!({
            "status": { "option": status },
            "stats": [{ "type": "and", "filters": [] }],
            "filters": { "type_filters": { "filters": types } }
        });
        if self.exact {
            if self.is_unique() {
                q["name"] = json!(self.item.name);
                q["type"] = json!(self.item.base);
            } else {
                q["type"] = json!(self.exact_name());
            }
        }
        let (lvl, mut attrs) = self.limits(ch);
        // jewellery needs no attributes, and the trade site drops items without any from such a search
        if matches!(self.item.class.to_lowercase().as_str(), "rings" | "amulets" | "belts" | "quivers" | "jewels") {
            attrs = [None; 3];
        }
        let req: serde_json::Map<String, Value> = [("lvl", lvl), ("str", attrs[0]), ("dex", attrs[1]), ("int", attrs[2])]
            .into_iter()
            .filter_map(|(k, v)| v.map(|v| (k.to_string(), json!({ "max": v }))))
            .collect();
        if !req.is_empty() {
            q["filters"]["req_filters"] = json!({ "filters": req });
        }
        if !self.corrupted {
            q["filters"]["misc_filters"] = json!({ "filters": { "corrupted": { "option": "false" } } });
        }
        q
    }

    pub fn query(&self, ch: &Character, status: &str) -> Value {
        let mut q = self.base_query(ch, status);
        let eq: serde_json::Map<String, Value> =
            self.goals.iter().filter(|g| g.enabled).map(|g| (g.key.to_string(), json!({ "min": g.min(self.percent) }))).collect();
        if !eq.is_empty() {
            q["filters"]["equipment_filters"] = json!({ "filters": eq });
        }
        let mods: Vec<Value> = self
            .mods
            .iter()
            .filter(|m| m.enabled)
            .map(|m| match self.mod_min(m) {
                Some(min) => json!({ "id": m.id, "disabled": false, "value": { "min": min } }),
                None => json!({ "id": m.id, "disabled": false }),
            })
            .collect();
        if !mods.is_empty() {
            q["stats"] = json!([{ "type": "count", "value": { "min": self.need.clamp(1, mods.len()) }, "filters": mods }]);
        }
        q
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOW: &str = "Item Class: Bows\nRarity: Rare\nRage Fletch\nGreatbow\n--------\nQuality: +12% (augmented)\nPhysical Damage: 87-174 (augmented)\nLightning Damage: 4-199 (lightning)\nCritical Hit Chance: 6.50%\nAttacks per Second: 1.10\n--------\nRequires: Level 58, 66 Str, 66 Dex\n--------\nSockets: S S \n--------\nItem Level: 66\n--------\nAdds 2 to 60 Lightning Damage (rune)\n--------\n{ Implicit Modifier }\n+20% to Maximum Quality\n50% reduced Projectile Range\n--------\n{ Prefix Modifier \"Gleaming\" (Tier: 5) — Damage, Physical, Attack }\nAdds 11(10-15) to 20(18-26) Physical Damage\n{ Prefix Modifier \"Wicked\" (Tier: 6) — Damage, Physical, Attack }\n77(65-84)% increased Physical Damage\n{ Suffix Modifier \"of the Sharpshooter\" (Tier: 3) }\n+2 to Level of all Projectile Skills\n{ Suffix Modifier \"of the Jaguar\" (Tier: 2) — Attribute }\n+29(28-30) to Dexterity";
    const RING: &str = "Item Class: Rings\nRarity: Rare\nDusk Loop\nSapphire Ring\n--------\nItem Level: 75\n--------\n+12(10-15)% to Cold Resistance (implicit)\n--------\n+80 to maximum Life\n+30% to Fire Resistance\n+20 to Strength and Dexterity\n+5 to all Attributes";

    fn filters(it: &Item) -> Vec<StatFilter> {
        it.mods
            .iter()
            .map(|m| StatFilter {
                id: format!("x|{}", item::template(&m.text)),
                text: m.text.clone(),
                display: m.display.clone(),
                kind: m.kind,
                affix: m.affix,
                value: m.values.first().copied(),
                min: None,
                max: None,
                enabled: true,
                tier: m.tier,
                margin: 1.0,
            })
            .collect()
    }

    fn plan(text: &str, percent: f32) -> Plan {
        let it = item::parse(text).unwrap();
        let f = filters(&it);
        let mut p = Plan::new(it, percent);
        p.set_mods(f);
        p
    }

    fn hero() -> Character {
        Character { level: 62, strength: 70, dexterity: 130, intelligence: 0 }
    }

    #[test]
    fn bow_query() {
        let p = plan(BOW, 10.0);
        // 12 % quality -> 20 %, like the trade site: 143.55 * 1.2 / 1.12 + 111.65
        let dps = p.goals.iter().find(|g| g.key == "dps").unwrap();
        assert!((dps.value - 265.45).abs() < 0.02, "{}", dps.value);
        let q = p.query(&hero(), "securable");
        let eq = &q["filters"]["equipment_filters"]["filters"];
        assert_eq!(eq["dps"]["min"], 291.9);
        assert_eq!(eq["pdps"]["min"], 153.8);
        assert_eq!(eq["aps"]["min"], 1.1);
        assert!(eq.get("crit").is_none());
        // the bow's own +29 Dex is gone once it is taken off
        let req = &q["filters"]["req_filters"]["filters"];
        assert_eq!((&req["lvl"]["max"], &req["str"]["max"], &req["dex"]["max"]), (&json!(62), &json!(70), &json!(101)));
        assert!(req.get("int").is_none(), "0 = no limit");
        assert_eq!(q["filters"]["type_filters"]["filters"]["category"]["option"], "weapon.bow");
        assert_eq!(q["filters"]["type_filters"]["filters"]["rarity"]["option"], "nonunique");
        assert_eq!(q["stats"][0]["type"], "and");
    }

    #[test]
    fn bow_mods_are_optional() {
        let mut p = plan(BOW, 50.0);
        let names: Vec<&str> = p.mods.iter().map(|m| m.text.as_str()).collect();
        assert_eq!(names, ["+2 to Level of all Projectile Skills", "+29 to Dexterity"]);
        assert_eq!(p.mods_on(), 0);
        p.mods[0].enabled = true;
        p.mods_changed();
        let q = p.query(&hero(), "any");
        assert_eq!(q["stats"][0]["value"]["min"], 1);
        // kept, not "50 % better"
        assert_eq!(q["stats"][0]["filters"][0]["value"]["min"], 2.0);
    }

    #[test]
    fn own_minimums() {
        let mut p = plan(BOW, 10.0);
        // "+1 is enough" although the bow has +2
        p.mods[0].enabled = true;
        p.mods[0].min = Some(1.0);
        p.goals[0].custom = Some(200.0);
        p.mods_changed();
        let q = p.query(&hero(), "any");
        assert_eq!(q["stats"][0]["filters"][0]["value"]["min"], 1.0);
        assert_eq!(q["filters"]["equipment_filters"]["filters"]["dps"]["min"], 200.0);
        // the slider takes over DPS again, the kept mod stays as typed
        p.percent = 20.0;
        p.percent_changed();
        assert_eq!(p.goals[0].min(20.0), 318.5);
        assert_eq!(p.mod_min(&p.mods[0]), Some(1.0));
    }

    #[test]
    fn exact_base_or_category() {
        let mut p = plan(BOW, 10.0);
        assert!(!p.exact && p.query(&hero(), "any").get("type").is_none());
        p.exact = true;
        let q = p.query(&hero(), "any");
        assert_eq!(q["type"], "Greatbow");
        assert!(q.get("name").is_none() && q["filters"]["type_filters"]["filters"].get("category").is_none());

        // uniques: the same unique by default
        let mut p = plan(&BOW.replace("Rarity: Rare\nRage Fletch\nGreatbow", "Rarity: Unique\nLioneye's Glare\nHeavy Bow"), 10.0);
        let q = p.query(&hero(), "any");
        assert_eq!((&q["name"], &q["type"]), (&json!("Lioneye's Glare"), &json!("Heavy Bow")));
        assert!(q["filters"]["type_filters"]["filters"].get("rarity").is_none());
        p.exact = false;
        assert_eq!(p.query(&hero(), "any")["filters"]["type_filters"]["filters"]["category"]["option"], "weapon.bow");
    }

    #[test]
    fn not_worn_and_no_character() {
        let mut p = plan(BOW, 0.0);
        p.worn = false;
        assert_eq!(p.limits(&hero()), (Some(62), [Some(70), Some(130), None]));
        assert!(p.query(&Character::default(), "any")["filters"].get("req_filters").is_none());
    }

    #[test]
    fn ring_by_mods() {
        let p = plan(RING, 10.0);
        assert!(p.by_mods() && p.goals.is_empty());
        assert_eq!(p.gives, [25, 25, 5]);
        // only the level: with attribute limits the site finds no rings at all
        assert_eq!(p.base_query(&hero(), "any")["filters"]["req_filters"]["filters"], json!({ "lvl": { "max": 62 } }));
        assert_eq!((p.mods_on(), p.need), (4, 2));
        let q = p.query(&hero(), "any");
        assert_eq!(q["stats"][0]["type"], "count");
        assert_eq!(q["stats"][0]["filters"][0]["value"]["min"], 88.0);
        assert!(q["filters"].get("equipment_filters").is_none());
    }

    #[test]
    fn armour_goals() {
        let t = "Item Class: Gloves\nRarity: Rare\nA\nFine Bracers\n--------\nEvasion Rating: 100 (augmented)\n--------\nItem Level: 80\n--------\n72(60-80)% increased Evasion Rating\n+40 to maximum Life\n20% faster start of Energy Shield Recharge";
        let mut p = plan(t, 20.0);
        assert_eq!(p.query(&hero(), "any")["filters"]["equipment_filters"]["filters"]["ev"]["min"], 144.0);
        assert_eq!(p.mods.len(), 2);
        // corrupted items are shown as they are
        p.item.corrupted = true;
        assert_eq!(quality_factor(&p.item), 1.0);
    }

    #[test]
    fn only_gear() {
        assert!(supported(&item::parse(BOW).unwrap()));
        assert!(!supported(&item::parse("Item Class: Stackable Currency\nRarity: Currency\nExalted Orb").unwrap()));
        assert!(!supported(&item::parse("Item Class: Waystones\nRarity: Rare\nA\nWaystone (Tier 3)").unwrap()));
    }

    /// `cargo test -- --ignored live_upgrade --nocapture` (LEAGUE=...)
    #[test]
    #[ignore]
    fn live_upgrade() {
        let it = item::parse(BOW).unwrap();
        let f = trade::build_filters(&it, 1.0);
        let mut p = Plan::new(it, 10.0);
        p.set_mods(f);
        assert!(!p.mods.is_empty());
        let league = std::env::var("LEAGUE").unwrap_or("Standard".into());
        let r = trade::search(&league, p.query(&hero(), "securable"), None).expect("search failed");
        println!("total {}", r.total);
        let own = p.goals[0].value;
        for l in &r.listings {
            let d = &l.details;
            println!("{} {} | {} {} | {:?} | lvl {:?} {:?} | {} mods", l.amount, l.currency, d.name, d.base, d.values, d.level, d.attrs, d.mods.len());
            assert!(d.value("dps").unwrap() >= own * 1.09);
            assert!(d.level.unwrap_or(0) <= 62 && d.attrs[0] <= 70 && d.attrs[1] <= 101);
        }
        assert!(!r.listings.is_empty());
    }
}
