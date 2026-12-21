//! Build comparison: two characters from poe.ninja, side by side, plus a ready-made request for Claude.
//!
//! poe.ninja shows a "Path of Building" import code on every character page. It is the character
//! exported to PoB 2 (zlib-compressed XML in URL-safe base64): stats calculated by PoB, gear, skill
//! groups with their supports and the allocated passives (as node ids, named with PoB's tree data).

use crate::gamedata::Lazy;
use crate::http;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fmt::Write;
use std::io::Read;
use std::time::Duration;

#[derive(Clone, Debug, Default)]
pub struct Gem {
    pub name: String,
    pub level: u32,
    pub quality: u32,
    pub support: bool,
}

#[derive(Clone, Debug, Default)]
pub struct SkillGroup {
    pub gems: Vec<Gem>,
    /// granted by an item or passive instead of a gem socket
    pub granted: bool,
}

impl SkillGroup {
    fn active(&self) -> Option<&Gem> {
        self.gems.iter().find(|g| !g.support)
    }

    fn supports(&self) -> impl Iterator<Item = &Gem> {
        self.gems.iter().filter(|g| g.support)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Equipped {
    pub slot: String,
    pub rarity: String,
    pub name: String,
    pub base: String,
    pub mods: Vec<String>,
}

impl Equipped {
    pub fn title(&self) -> String {
        if self.name.is_empty() || self.name == self.base {
            self.base.clone()
        } else {
            format!("{} ({})", self.name, self.base)
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Build {
    pub class: String,
    pub ascendancy: String,
    pub level: u32,
    stats: HashMap<String, f64>,
    pub skills: Vec<SkillGroup>,
    /// index into `skills` of PoB's main skill
    pub main: Option<usize>,
    pub items: Vec<Equipped>,
    pub nodes: Vec<u32>,
}

impl Build {
    pub fn stat(&self, key: &str) -> Option<f64> {
        self.stats.get(key).copied()
    }

    pub fn title(&self) -> String {
        let class = if self.ascendancy.is_empty() || self.ascendancy == "None" { &self.class } else { &self.ascendancy };
        format!("{class}, Level {}", self.level)
    }

    pub fn main_skill(&self) -> Option<&str> {
        self.main.and_then(|i| self.skills.get(i)).and_then(|g| g.active()).map(|g| g.name.as_str())
    }
}

// ------------------------------------------------------------------ import code

/// The XML inside a Path of Building import code.
pub fn decode(code: &str) -> Result<String, String> {
    let code: String = code.chars().filter(|c| !c.is_whitespace()).collect();
    if code.is_empty() {
        return Err("Noch kein Code eingefügt".into());
    }
    if code.starts_with("http") {
        return Err("Das ist ein Link. Bitte den Code aus dem Feld „Import Code for Path of Building“ auf der poe.ninja-Seite kopieren.".into());
    }
    let bytes = base64_decode(&code).ok_or("Kein gültiger Path-of-Building-Code (falsche Zeichen)")?;
    let mut xml = String::new();
    flate2::read::ZlibDecoder::new(&bytes[..])
        .take(20 * 1024 * 1024)
        .read_to_string(&mut xml)
        .map_err(|_| "Kein gültiger Path-of-Building-Code (unvollständig kopiert?)".to_string())?;
    Ok(xml)
}

/// Standard and URL-safe alphabet, padding optional.
fn base64_decode(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut buf, mut bits) = (0u32, 0);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            b'=' => break,
            _ => return None,
        } as u32;
        buf = (buf << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
            buf &= (1 << bits) - 1;
        }
    }
    Some(out)
}

pub fn parse_code(code: &str) -> Result<Build, String> {
    parse(&decode(code)?)
}

// ------------------------------------------------------------------ XML (only what PoB writes)

/// Start tags `<name ...>` with their attributes and the position after the tag.
fn elements<'a>(xml: &'a str, name: &'a str) -> impl Iterator<Item = (HashMap<&'a str, String>, usize)> + 'a {
    let open = format!("<{name}");
    let mut pos = 0;
    std::iter::from_fn(move || loop {
        let at = pos + xml[pos..].find(&open)?;
        let after = at + open.len();
        pos = after;
        // "<Skill" must not match "<SkillSet"
        if !xml[after..].starts_with([' ', '>', '/', '\t', '\n', '\r']) {
            continue;
        }
        let end = after + xml[after..].find('>')?;
        pos = end + 1;
        return Some((attributes(&xml[after..end]), end + 1));
    })
}

fn attributes(s: &str) -> HashMap<&str, String> {
    let mut out = HashMap::new();
    let mut rest = s;
    while let Some(eq) = rest.find("=\"") {
        let key = rest[..eq].trim().trim_start_matches('/');
        let Some(len) = rest[eq + 2..].find('"') else { break };
        out.insert(key, unescape(&rest[eq + 2..eq + 2 + len]));
        rest = &rest[eq + 3 + len..];
    }
    out
}

fn unescape(s: &str) -> String {
    s.replace("&apos;", "'").replace("&quot;", "\"").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&")
}

fn attr_num(a: &HashMap<&str, String>, key: &str) -> Option<f64> {
    a.get(key).and_then(|v| v.parse().ok())
}

pub fn parse(xml: &str) -> Result<Build, String> {
    let Some((b, _)) = elements(xml, "Build").next() else {
        return Err("Kein Path-of-Building-Build im Code".into());
    };
    let mut build = Build {
        class: b.get("className").cloned().unwrap_or_default(),
        ascendancy: b.get("ascendClassName").cloned().unwrap_or_default(),
        level: attr_num(&b, "level").unwrap_or(0.0) as u32,
        ..Default::default()
    };
    for (a, _) in elements(xml, "PlayerStat") {
        if let (Some(k), Some(v)) = (a.get("stat"), attr_num(&a, "value")) {
            build.stats.insert(k.clone(), v);
        }
    }

    // skills of the active skill set (or all, if there is no set)
    let skills_xml = section(xml, "Skills");
    let active_set = elements(xml, "Skills").next().and_then(|(a, _)| a.get("activeSkillSet").cloned()).unwrap_or("1".into());
    let set_xml = elements(skills_xml, "SkillSet")
        .find(|(a, _)| a.get("id") == Some(&active_set))
        .map(|(_, p)| &skills_xml[p..p + skills_xml[p..].find("</SkillSet>").unwrap_or(skills_xml.len() - p)])
        .unwrap_or(skills_xml);
    for (a, p) in elements(set_xml, "Skill") {
        let body = &set_xml[p..p + set_xml[p..].find("</Skill>").unwrap_or(0)];
        let gems: Vec<Gem> = elements(body, "Gem")
            .filter(|(g, _)| g.get("enabled").map_or(true, |e| e == "true"))
            .map(|(g, _)| Gem {
                name: g.get("nameSpec").cloned().unwrap_or_default(),
                level: attr_num(&g, "level").unwrap_or(0.0) as u32,
                quality: attr_num(&g, "quality").unwrap_or(0.0) as u32,
                support: g.get("gemId").is_some_and(|id| id.contains("SupportGem")) || g.get("skillId").is_some_and(|id| id.starts_with("Support")),
            })
            .filter(|g| !g.name.is_empty())
            .collect();
        if a.get("enabled").map_or(true, |e| e == "true") && !gems.is_empty() {
            build.skills.push(SkillGroup { gems, granted: a.get("source").is_some() });
        }
    }
    // mainSocketGroup counts all groups of the set, so look it up the same way
    build.main = attr_num(&b, "mainSocketGroup").map(|m| m as usize).filter(|&m| m >= 1).map(|m| m - 1).filter(|&m| m < build.skills.len());

    // gear: item texts by id, then the slots of the active item set
    let items_xml = section(xml, "Items");
    let mut texts: HashMap<String, String> = HashMap::new();
    for (a, p) in elements(items_xml, "Item") {
        let body = &items_xml[p..p + items_xml[p..].find("</Item>").unwrap_or(0)];
        // the text ends where PoB's own tags (<ModRange .../>) begin
        let text = body.split('<').next().unwrap_or_default();
        if let Some(id) = a.get("id") {
            texts.insert(id.clone(), unescape(text));
        }
    }
    let active_items = elements(xml, "Items").next().and_then(|(a, _)| a.get("activeItemSet").cloned()).unwrap_or("1".into());
    let set_xml = elements(items_xml, "ItemSet")
        .find(|(a, _)| a.get("id") == Some(&active_items))
        .map(|(_, p)| &items_xml[p..p + items_xml[p..].find("</ItemSet>").unwrap_or(items_xml.len() - p)])
        .unwrap_or(items_xml);
    for (a, _) in elements(set_xml, "Slot") {
        let (Some(slot), Some(id)) = (a.get("name"), a.get("itemId")) else { continue };
        if id == "0" || slot.contains("Swap") || slot.contains("Set 3") {
            continue;
        }
        if let Some(text) = texts.get(id) {
            build.items.push(item_from_text(slot, text));
        }
    }

    // passives of the active tree
    let active_spec: usize = elements(xml, "Tree").next().and_then(|(a, _)| attr_num(&a, "activeSpec")).unwrap_or(1.0) as usize;
    if let Some((spec, _)) = elements(xml, "Spec").nth(active_spec.saturating_sub(1)).or_else(|| elements(xml, "Spec").next()) {
        build.nodes = spec.get("nodes").map(|n| n.split(',').filter_map(|v| v.trim().parse().ok()).collect()).unwrap_or_default();
    }
    if build.class.is_empty() && build.items.is_empty() && build.skills.is_empty() {
        return Err("Der Code enthält keinen Charakter".into());
    }
    Ok(build)
}

/// Everything between `<name ...>` and `</name>` (empty if missing).
fn section<'a>(xml: &'a str, name: &str) -> &'a str {
    let Some((_, start)) = elements(xml, name).next() else { return "" };
    let end = xml[start..].find(&format!("</{name}>")).map_or(xml.len(), |e| start + e);
    &xml[start..end]
}

/// PoB's item text: "Rarity: RARE", name, base, meta lines ("Item Level: 82"), then the mods.
fn item_from_text(slot: &str, text: &str) -> Equipped {
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let mut it = Equipped { slot: slot.to_string(), ..Default::default() };
    let mut i = 0;
    if let Some(r) = lines.first().and_then(|l| l.strip_prefix("Rarity: ")) {
        it.rarity = r.to_string();
        i = 1;
    }
    let named = matches!(it.rarity.as_str(), "RARE" | "UNIQUE" | "RELIC");
    if named {
        it.name = lines.get(i).unwrap_or(&"").to_string();
        i += 1;
    }
    it.base = lines.get(i).unwrap_or(&"").to_string();
    i += 1;
    const META: &[&str] = &[
        "Unique ID:", "Item Level:", "LevelReq:", "Implicits:", "Quality:", "Sockets:", "Rune:", "Limited to:", "Radius:",
        "Armour:", "Evasion:", "Energy Shield:", "Ward:", "Spirit:", "Requires", "Selected Variant:", "Has Alt Variant",
        "League:", "Catalyst:", "Talisman Tier:", "Item Class:", "Prefix:", "Suffix:",
    ];
    for l in &lines[i.min(lines.len())..] {
        if META.iter().any(|m| l.starts_with(m)) || *l == "Corrupted" || *l == "Twice Corrupted" || *l == "Mirrored" {
            continue;
        }
        // "{enchant}+5 to Dexterity", "{crafted}...", "{tags:...}{range:0.5}..." -> text plus a short note
        let mut text = *l;
        let mut kinds = Vec::new();
        while let Some(rest) = text.strip_prefix('{') {
            let Some(end) = rest.find('}') else { break };
            let tag = &rest[..end];
            if matches!(tag, "enchant" | "crafted" | "desecrated" | "fractured" | "rune" | "implicit") {
                kinds.push(tag);
            }
            text = &rest[end + 1..];
        }
        if text.is_empty() {
            continue;
        }
        it.mods.push(if kinds.is_empty() { text.to_string() } else { format!("{text} ({})", kinds.join(", ")) });
    }
    it
}

// ------------------------------------------------------------------ passive tree names

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Passive {
    pub name: String,
    pub keystone: bool,
    pub ascendancy: bool,
    pub stats: Vec<String>,
}

/// Notables and keystones by node id (from Path of Building's tree data).
pub static TREE: Lazy<HashMap<u32, Passive>> = Lazy::new();

const TREE_DIRS: &str = "https://api.github.com/repos/PathOfBuildingCommunity/PathOfBuilding-PoE2/contents/src/TreeData";
const TREE_FILE: &str = "https://raw.githubusercontent.com/PathOfBuildingCommunity/PathOfBuilding-PoE2/dev/src/TreeData";

pub fn load_tree() -> Result<HashMap<u32, Passive>, String> {
    let name = "passive-tree.json";
    if let Some(t) = http::read_cache::<HashMap<u32, Passive>>(name, Duration::from_secs(7 * 24 * 3600)) {
        return Ok(t);
    }
    let fetched = (|| {
        // newest game version folder ("1_0", "1_1", ...)
        #[derive(Deserialize)]
        struct Entry {
            name: String,
        }
        let dirs: Vec<Entry> = http::get_json(TREE_DIRS).unwrap_or_default();
        let version = dirs
            .iter()
            .filter_map(|e| {
                let (a, b) = e.name.split_once('_')?;
                Some(((a.parse::<u32>().ok()?, b.parse::<u32>().ok()?), e.name.clone()))
            })
            .max()
            .map_or("1_0".to_string(), |(_, n)| n);
        let lua = http::get_string(&format!("{TREE_FILE}/{version}/tree.lua"))?;
        let tree = parse_tree_lua(&lua);
        if tree.len() < 100 {
            return Err(format!("Passivbaum-Daten unvollständig ({} Notables)", tree.len()));
        }
        Ok(tree)
    })();
    match fetched {
        Ok(t) => {
            http::write_cache(name, &t);
            Ok(t)
        }
        Err(e) => http::read_cache_any(name).ok_or(e),
    }
}

/// Node blocks of PoB's tree.lua: `[id]={ ... name="...", isNotable=true, skill=id, stats={ [1]="..." } }`.
fn parse_tree_lua(lua: &str) -> HashMap<u32, Passive> {
    let mut out = HashMap::new();
    let mut block: Vec<&str> = Vec::new();
    let mut flush = |block: &mut Vec<&str>| {
        let (mut id, mut name, mut notable, mut keystone, mut asc, mut stats, mut in_stats) = (None, String::new(), false, false, false, Vec::new(), false);
        for l in block.iter().map(|l| l.trim()) {
            if let Some(v) = l.strip_prefix("skill=") {
                id = v.trim_end_matches(',').parse::<u32>().ok();
            } else if let Some(v) = l.strip_prefix("name=\"") {
                name = v.trim_end_matches(',').trim_end_matches('"').to_string();
            } else if l.starts_with("isNotable=true") {
                notable = true;
            } else if l.starts_with("isKeystone=true") {
                keystone = true;
            } else if l.starts_with("ascendancyName=") {
                asc = true;
            } else if l.starts_with("stats={") {
                in_stats = !l.ends_with("},") && !l.ends_with('}');
            } else if in_stats {
                if l.starts_with('}') {
                    in_stats = false;
                } else if let Some((_, v)) = l.split_once("]=\"") {
                    stats.push(v.trim_end_matches(',').trim_end_matches('"').replace("\\n", " "));
                }
            }
        }
        if let (Some(id), true) = (id, notable || keystone) {
            out.insert(id, Passive { name, keystone, ascendancy: asc, stats });
        }
        block.clear();
    };
    for line in lua.lines() {
        // a node starts at two tabs: "\t\t[74]={"
        if line.starts_with("\t\t[") && !line.starts_with("\t\t\t") && line.trim_end().ends_with("={") {
            flush(&mut block);
        }
        block.push(line);
    }
    flush(&mut block);
    out
}

// ------------------------------------------------------------------ comparison

/// (label, PoB stat key, higher is better, unit)
pub const STATS: &[(&str, &str, bool, &str)] = &[
    ("DPS (Hauptskill)", "CombinedDPS", true, ""),
    ("Treffer/Zauber pro s", "Speed", true, "/s"),
    ("Krit-Chance", "CritChance", true, "%"),
    ("Leben", "Life", true, ""),
    ("Energieschild", "EnergyShield", true, ""),
    ("Mana", "Mana", true, ""),
    ("Effektive Lebenspunkte", "TotalEHP", true, ""),
    ("Größter Treffer: physisch", "PhysicalMaximumHitTaken", true, ""),
    ("Größter Treffer: Feuer", "FireMaximumHitTaken", true, ""),
    ("Größter Treffer: Kälte", "ColdMaximumHitTaken", true, ""),
    ("Größter Treffer: Blitz", "LightningMaximumHitTaken", true, ""),
    ("Größter Treffer: Chaos", "ChaosMaximumHitTaken", true, ""),
    ("Feuer-Resistenz", "FireResist", true, "%"),
    ("Kälte-Resistenz", "ColdResist", true, "%"),
    ("Blitz-Resistenz", "LightningResist", true, "%"),
    ("Chaos-Resistenz", "ChaosResist", true, "%"),
    ("Rüstung", "Armour", true, ""),
    ("Ausweichen", "Evasion", true, ""),
    ("Ausweich-Chance", "EvadeChance", true, "%"),
    ("Deflect-Chance", "DeflectChance", true, "%"),
    ("Block-Chance", "EffectiveBlockChance", true, "%"),
    ("Freier Spirit", "SpiritUnreserved", true, ""),
    ("Leben-Regeneration", "LifeRegenRecovery", true, "/s"),
    ("Mana-Regeneration", "ManaRegenRecovery", true, "/s"),
    ("Stärke", "Str", true, ""),
    ("Geschick", "Dex", true, ""),
    ("Intelligenz", "Int", true, ""),
];

pub const RESISTS: &[&str] = &["FireResist", "ColdResist", "LightningResist"];

/// How bad my value is compared with theirs: 0 = fine, 1 = worse, 2 = a real problem.
pub fn badness(key: &str, mine: f64, theirs: f64) -> u8 {
    if RESISTS.contains(&key) {
        return if mine < 75.0 { if mine < 50.0 { 2 } else { 1 } } else { 0 };
    }
    if key == "SpiritUnreserved" && mine < 0.0 {
        return 2;
    }
    if theirs <= 0.0 || mine >= theirs {
        return 0;
    }
    match mine / theirs {
        r if r < 0.5 => 2,
        r if r < 0.85 => 1,
        _ => 0,
    }
}

pub fn fmt_stat(v: f64, unit: &str) -> String {
    match unit {
        "%" => format!("{v:.0} %"),
        "/s" => format!("{v:.1}{unit}"),
        _ => fmt_big(v),
    }
}

/// 286094 -> "286.095", 1.2e6 -> "1,2 Mio."
pub fn fmt_big(v: f64) -> String {
    if v.abs() >= 1e6 {
        return format!("{} Mio.", format!("{:.1}", v / 1e6).replace('.', ","));
    }
    let n = v.round() as i64;
    let s = n.abs().to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push('.');
        }
        out.push(c);
    }
    if n < 0 {
        out.insert(0, '-');
    }
    out
}

/// Supports one group uses that the matching group of the other build doesn't.
pub struct SkillDiff<'a> {
    pub skill: &'a str,
    pub theirs_only: Vec<&'a str>,
    pub mine_only: Vec<&'a str>,
    /// I don't use this skill at all
    pub missing: bool,
}

/// Their skills compared with mine (granted skills and skills without supports are left out).
pub fn skill_diffs<'a>(mine: &'a Build, theirs: &'a Build) -> Vec<SkillDiff<'a>> {
    let mut out = Vec::new();
    for g in &theirs.skills {
        let Some(active) = g.active() else { continue };
        if g.granted && g.supports().next().is_none() {
            continue;
        }
        let my = mine.skills.iter().find(|m| m.active().is_some_and(|a| a.name == active.name));
        let their_sup: Vec<&str> = g.supports().map(|s| s.name.as_str()).collect();
        let my_sup: Vec<&str> = my.map(|m| m.supports().map(|s| s.name.as_str()).collect()).unwrap_or_default();
        out.push(SkillDiff {
            skill: &active.name,
            theirs_only: their_sup.iter().copied().filter(|s| !my_sup.contains(s)).collect(),
            mine_only: my_sup.iter().copied().filter(|s| !their_sup.contains(s)).collect(),
            missing: my.is_none(),
        });
    }
    out
}

/// Notables/keystones (names) only in `a`.
pub fn passives_only<'a>(a: &Build, b: &Build, tree: &'a HashMap<u32, Passive>) -> Vec<&'a Passive> {
    let other: HashSet<u32> = b.nodes.iter().copied().collect();
    let mut v: Vec<&Passive> = a.nodes.iter().filter(|n| !other.contains(n)).filter_map(|n| tree.get(n)).collect();
    v.sort_by(|x, y| (!x.keystone, !x.ascendancy, &x.name).cmp(&(!y.keystone, !y.ascendancy, &y.name)));
    v
}

// ------------------------------------------------------------------ request for Claude

fn describe(out: &mut String, b: &Build, tree: Option<&HashMap<u32, Passive>>) {
    let _ = writeln!(out, "Klasse: {} ({}), Level {}", b.ascendancy, b.class, b.level);
    if let Some(m) = b.main_skill() {
        let _ = writeln!(out, "Hauptskill laut Path of Building: {m}");
    }
    let _ = writeln!(out, "\nWerte:");
    for (label, key, _, unit) in STATS {
        if let Some(v) = b.stat(key) {
            let _ = writeln!(out, "- {label}: {}", fmt_stat(v, unit));
        }
    }
    if let Some(m) = b.stat("EffectiveMovementSpeedMod") {
        let _ = writeln!(out, "- Bewegungsgeschwindigkeit: {:+.0} %", (m - 1.0) * 100.0);
    }
    let _ = writeln!(out, "\nSkills (Skill: Supports):");
    for g in &b.skills {
        let Some(a) = g.active() else { continue };
        let sup: Vec<String> = g.supports().map(|s| s.name.clone()).collect();
        let q = if a.quality > 0 { format!(", {} % Qualität", a.quality) } else { String::new() };
        let _ = writeln!(out, "- {} (Level {}{q}){}: {}", a.name, a.level, if g.granted { ", von Item/Passive" } else { "" }, if sup.is_empty() { "-".into() } else { sup.join(", ") });
    }
    let _ = writeln!(out, "\nAusrüstung:");
    for it in &b.items {
        let _ = writeln!(out, "- {}: {} [{}]", it.slot, it.title(), it.rarity.to_lowercase());
        for m in &it.mods {
            let _ = writeln!(out, "    {m}");
        }
    }
    match tree {
        Some(t) => {
            let names = |f: &dyn Fn(&Passive) -> bool| -> String {
                let mut v: Vec<&str> = b.nodes.iter().filter_map(|n| t.get(n)).filter(|p| f(p)).map(|p| p.name.as_str()).collect();
                v.sort_unstable();
                v.join(", ")
            };
            let _ = writeln!(out, "\nPassivbaum ({} Punkte):", b.nodes.len());
            let _ = writeln!(out, "- Keystones: {}", names(&|p| p.keystone));
            let _ = writeln!(out, "- Ascendancy: {}", names(&|p| p.ascendancy && !p.keystone));
            let _ = writeln!(out, "- Notables: {}", names(&|p| !p.ascendancy && !p.keystone));
        }
        None => {
            let _ = writeln!(out, "\nPassivbaum: {} Punkte (Namen nicht verfügbar)", b.nodes.len());
        }
    }
}

/// The text to paste into claude.ai. Without a question Claude first asks what I want to improve.
pub fn claude_request(mine: &Build, theirs: &Build, tree: Option<&HashMap<u32, Passive>>, question: &str) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "Du bist ein erfahrener Path of Exile 2 Spieler und Build-Coach. Unten stehen mein Charakter und zum Vergleich \
         der Charakter eines starken Spielers, beide von poe.ninja. Die Werte hat Path of Building mit seiner \
         Standard-Konfiguration berechnet, sie sind also nur ungefähr (Buffs, Ladungen, Gegner-Einstellungen).\n"
    );
    let q = question.trim();
    if q.is_empty() {
        let _ = writeln!(
            out,
            "WICHTIG: Gib noch keine Tipps. Frag mich zuerst, was ich verbessern will, und warte auf meine Antwort. \
             Biete mir dafür kurz zur Auswahl an:\n\
             1. Mehr Schaden\n\
             2. Mehr Überleben (ich sterbe zu oft – frag, woran ich sterbe)\n\
             3. Schneller mappen / clearen\n\
             4. Bosse besser schaffen\n\
             5. Probleme mit Mana, Spirit oder Attributen\n\
             6. Eine eigene Frage\n\
             Frag auch nach meinem Budget (in Divine), wenn es für die Antwort wichtig ist.\n"
        );
    } else {
        let _ = writeln!(out, "Meine Frage: {q}\nWenn dir für eine gute Antwort etwas fehlt (Ziel, Budget, woran ich sterbe), frag zuerst nach.\n");
    }
    let _ = writeln!(
        out,
        "Wenn du antwortest: Vergleiche gezielt für mein Ziel, nenne die wichtigsten Änderungen nach Wirkung sortiert \
         (was zuerst, was es ungefähr bringt, was es kostet) und sag auch, was ich nicht ändern muss oder was beim \
         Vergleichs-Build nur teurer Luxus ist. Antworte auf Deutsch, Namen von Items, Skills und Passives bitte auf \
         Englisch wie im Spiel.\n"
    );
    let _ = writeln!(out, "=== MEIN CHARAKTER ===");
    describe(&mut out, mine, tree);
    let _ = writeln!(out, "\n=== VERGLEICHS-BUILD ===");
    describe(&mut out, theirs, tree);

    let _ = writeln!(out, "\n=== UNTERSCHIEDE (automatisch) ===");
    for (label, key, _, unit) in STATS {
        if let (Some(m), Some(t)) = (mine.stat(key), theirs.stat(key)) {
            if badness(key, m, t) > 0 {
                let _ = writeln!(out, "- {label}: ich {}, Vergleich {}", fmt_stat(m, unit), fmt_stat(t, unit));
            }
        }
    }
    for d in skill_diffs(mine, theirs) {
        if d.missing {
            let _ = writeln!(out, "- Der Vergleichs-Build nutzt {}, ich nicht", d.skill);
        } else if !d.theirs_only.is_empty() || !d.mine_only.is_empty() {
            let _ = writeln!(out, "- {}: Supports nur im Vergleich {:?}, nur bei mir {:?}", d.skill, d.theirs_only, d.mine_only);
        }
    }
    if let Some(t) = tree {
        let names = |v: Vec<&Passive>| v.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join(", ");
        let _ = writeln!(out, "- Passives nur im Vergleichs-Build: {}", names(passives_only(theirs, mine, t)));
        let _ = writeln!(out, "- Passives nur bei mir: {}", names(passives_only(mine, theirs, t)));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;

    /// Shaped like poe.ninja's export (Dec 2026), shortened.
    const XML: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<PathOfBuilding2>
	<Build ascendClassName="Acolyte of Chayula" className="Monk" level="100" mainSocketGroup="2" targetVersion="0_1" viewMode="TREE">
		<PlayerStat stat="CombinedDPS" value="286094.94591179"/>
		<PlayerStat stat="Life" value="1428"/>
		<PlayerStat stat="ColdResist" value="38"/>
		<PlayerStat stat="SpiritUnreserved" value="-99"/>
	</Build>
	<Items activeItemSet="1" showStatDifferences="true" weaponSet="1">
		<Item id="1">
			Rarity: RARE
Plague Wound
Emerald
Unique ID: 5967e2
Item Level: 80
LevelReq: 0
Implicits: 1
{enchant}+5 to Dexterity
8% increased Attack Damage
{crafted}2% increased Movement Speed
Corrupted
			<ModRange id="1" range="0.5"/>
		</Item>
		<Item id="2">
			Rarity: UNIQUE
Pale Sovereign&apos;s Demand
Diamond
Limited to: 1
Grants Lesser Entropy Affinity
		</Item>
		<ItemSet id="1" useSecondWeaponSet="nil">
			<Slot itemId="1" itemPbURL="" name="Ring 1"/>
			<Slot itemId="2" itemPbURL="" name="Weapon 1 Swap"/>
			<Slot itemId="0" itemPbURL="" name="Helmet"/>
		</ItemSet>
	</Items>
	<Skills activeSkillSet="1" defaultGemLevel="normalMaximum">
		<SkillSet id="1">
			<Skill enabled="true" label="" mainActiveSkill="1" source="Tree:50098">
				<Gem enabled="true" gemId="Metadata/Items/Gem/SkillGemAscendancyIntoTheBreach" level="20" nameSpec="Into the Breach" quality="0" skillId="IntoTheBreachPlayer"/>
			</Skill>
			<Skill enabled="true" label="" mainActiveSkill="1">
				<Gem enabled="true" gemId="Metadata/Items/Gems/SkillGemChayulaClone" level="20" nameSpec="Keeper of the Flame" quality="0" skillId="ChayulaClonePlayer"/>
				<Gem enabled="true" gemId="Metadata/Items/Gems/SupportGemMeatShieldTwo" level="1" nameSpec="Meat Shield II" quality="0" skillId="SupportMeatShieldPlayerTwo"/>
				<Gem enabled="false" gemId="Metadata/Items/Gem/SupportGemLoyalty" level="1" nameSpec="Loyalty" quality="0" skillId="SupportLoyaltyPlayer"/>
			</Skill>
		</SkillSet>
	</Skills>
	<Tree activeSpec="1">
		<Spec ascendClassId="3" classId="10" nodes="74,144,328" treeVersion="0_1">
		</Spec>
	</Tree>
</PathOfBuilding2>"#;

    fn code(xml: &str) -> String {
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        z.write_all(xml.as_bytes()).unwrap();
        let bytes = z.finish().unwrap();
        const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
        let mut s = String::new();
        for c in bytes.chunks(3) {
            let n = c.iter().enumerate().fold(0u32, |n, (i, b)| n | (*b as u32) << (16 - 8 * i));
            for i in 0..=c.len() {
                s.push(A[(n >> (18 - 6 * i) & 63) as usize] as char);
            }
        }
        s
    }

    #[test]
    fn reads_poe_ninja_code() {
        let b = parse_code(&format!("  {}\n", code(XML))).unwrap();
        assert_eq!(b.title(), "Acolyte of Chayula, Level 100");
        assert_eq!(b.stat("Life"), Some(1428.0));
        assert_eq!(b.skills.len(), 2);
        assert!(b.skills[0].granted);
        assert_eq!(b.main_skill(), Some("Keeper of the Flame"));
        // disabled gems don't count
        assert_eq!(b.skills[1].supports().map(|g| g.name.as_str()).collect::<Vec<_>>(), ["Meat Shield II"]);
        // swap weapons and empty slots are left out
        assert_eq!(b.items.len(), 1);
        let ring = &b.items[0];
        assert_eq!((ring.slot.as_str(), ring.title().as_str()), ("Ring 1", "Plague Wound (Emerald)"));
        assert_eq!(ring.mods, ["+5 to Dexterity (enchant)", "8% increased Attack Damage", "2% increased Movement Speed (crafted)"]);
        assert_eq!(b.nodes, [74, 144, 328]);
    }

    #[test]
    fn explains_bad_codes() {
        assert!(parse_code("https://poe.ninja/poe2/builds/x").unwrap_err().contains("Link"));
        assert!(parse_code("abc def!").is_err());
        assert!(parse_code("eNrtfVtz").is_err());
    }

    #[test]
    fn compares_and_writes_request() {
        let mine = parse_code(&code(XML)).unwrap();
        let theirs = parse_code(&code(&XML.replace("\"1428\"", "\"4000\"").replace("Meat Shield II", "Elemental Army").replace("\"38\"", "\"76\""))).unwrap();
        assert_eq!(badness("Life", 1428.0, 4000.0), 2);
        assert_eq!(badness("ColdResist", 38.0, 76.0), 2);
        assert_eq!(badness("SpiritUnreserved", -99.0, 10.0), 2);
        let d = skill_diffs(&mine, &theirs);
        assert_eq!(d.len(), 1, "granted skills without supports are left out");
        assert_eq!((d[0].theirs_only.clone(), d[0].mine_only.clone()), (vec!["Elemental Army"], vec!["Meat Shield II"]));
        let tree: HashMap<u32, Passive> = [(144, Passive { name: "Heavy Buffer".into(), keystone: false, ascendancy: false, stats: vec![] })].into();
        let mut other = theirs.clone();
        other.nodes = vec![74, 328];
        assert_eq!(passives_only(&mine, &other, &tree)[0].name, "Heavy Buffer");

        let ask = claude_request(&mine, &theirs, Some(&tree), "");
        assert!(ask.contains("Frag mich zuerst"));
        assert!(ask.contains("- Leben: ich 1.428, Vergleich 4.000"));
        assert!(ask.contains("Keeper of the Flame (Level 20): Meat Shield II"));
        let direct = claude_request(&mine, &theirs, None, "Warum sterbe ich an Bossen?");
        assert!(direct.contains("Meine Frage: Warum sterbe ich an Bossen?") && !direct.contains("Frag mich zuerst"));
    }

    #[test]
    fn reads_tree_lua() {
        let lua = "return {\n\tnodes={\n\t\t[328]={\n\t\t\tname=\"Bow Accuracy Rating\",\n\t\t\tskill=328,\n\t\t\tstats={\n\t\t\t\t[1]=\"10% increased Accuracy\"\n\t\t\t}\n\t\t},\n\t\t[144]={\n\t\t\tisNotable=true,\n\t\t\tname=\"Heavy Buffer\",\n\t\t\tskill=144,\n\t\t\tstats={\n\t\t\t\t[1]=\"20% increased Armour\",\n\t\t\t\t[2]=\"+5 to Strength\"\n\t\t\t}\n\t\t},\n\t\t[9]={\n\t\t\tascendancyName=\"Chayula\",\n\t\t\tisKeystone=true,\n\t\t\tname=\"Into the Breach\",\n\t\t\tskill=9,\n\t\t\tstats={}\n\t\t}\n\t}\n}";
        let t = parse_tree_lua(lua);
        assert_eq!(t.len(), 2);
        assert_eq!(t[&144].name, "Heavy Buffer");
        assert_eq!(t[&144].stats, ["20% increased Armour", "+5 to Strength"]);
        assert!(t[&9].keystone && t[&9].ascendancy);
    }

    #[test]
    fn formats_numbers() {
        assert_eq!(fmt_big(286094.9), "286.095");
        assert_eq!(fmt_big(-99.0), "-99");
        assert_eq!(fmt_big(950.0), "950");
    }

    #[test]
    #[ignore]
    fn live_tree() {
        let t = load_tree().unwrap();
        println!("{} notables/keystones", t.len());
        for id in [74, 144, 328, 1347, 50098] {
            println!("{id}: {:?}", t.get(&id).map(|p| &p.name));
        }
    }
}
