//! Regex builder for the search box of the stash: waystones and tablets by strictness instead of by mod.
//!
//! All mods, ratings and sources are in `regex_mods.json`. The snippets are worked out from the mod texts:
//! as short as possible, but found in no other mod, fixed text or random name of such an item.
//! Lists are sorted so that a stricter level always uses the start of the next looser one (and the other way
//! round for mods to hide). Whatever does not fit is cut from the end, so a looser level never finds less.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::LazyLock;

/// Limit of the game's search box.
pub const MAX_LEN: usize = 250;
pub const LEVELS: std::ops::RangeInclusive<u8> = 1..=5;
pub const MAX_TIER: u8 = 16;

// ------------------------------------------------------------------ data

#[derive(Deserialize)]
pub struct Data {
    pub patch: String,
    /// day the texts and ratings were checked (YYYY-MM-DD)
    pub checked: String,
    pub sources: HashMap<String, Source>,
    pub waystones: Waystones,
    pub tablets: Tablets,
}

#[derive(Deserialize)]
pub struct Source {
    pub name: String,
    pub url: String,
    pub date: String,
    pub patch: String,
}

#[derive(Deserialize)]
pub struct Waystones {
    pub mods: Vec<Mod>,
    pub switches: Vec<Switch>,
    names: Names,
    other: Vec<String>,
}

#[derive(Deserialize)]
pub struct Tablets {
    pub mechanics: BTreeMap<String, Mechanic>,
    pub mods: Vec<Mod>,
    names: Names,
    other: Vec<String>,
}

#[derive(Deserialize)]
pub struct Mechanic {
    /// "Abyss Tablet"
    base: String,
    /// the Item Rarity mod (level 5)
    rarity: String,
    pub ratings: HashMap<String, Rated>,
    pub switches: Vec<Switch>,
}

#[derive(Deserialize)]
pub struct Rated {
    pub rating: Rating,
    #[serde(flatten)]
    pub reason: Reason,
}

#[derive(Deserialize, Default)]
pub struct Reason {
    #[serde(default)]
    pub why: String,
    #[serde(default)]
    pub sources: Vec<String>,
    /// sources disagree, are old or only count for some builds
    pub unsure: Option<String>,
}

#[derive(Deserialize, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Rating {
    Top,
    Gut,
    Okay,
}

#[derive(Deserialize, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Danger {
    #[serde(rename = "tödlich")]
    Deadly,
    #[serde(rename = "gefährlich")]
    Dangerous,
    #[serde(rename = "lästig")]
    Annoying,
}

#[derive(Deserialize)]
pub struct Mod {
    pub id: String,
    /// affix name, part of the name of magic items
    #[serde(default)]
    name: String,
    /// the lines on the item, with ranges: "(15-30)% increased …"
    pub text: Vec<String>,
    /// short German description
    #[serde(default)]
    pub de: String,
    /// tablets: the mechanic it can roll on, or "alle"
    #[serde(default)]
    on: String,
    pub danger: Option<Danger>,
    #[serde(flatten)]
    pub reason: Reason,
}

#[derive(Deserialize)]
pub struct Switch {
    pub id: String,
    pub label: String,
    /// waystones: mods to hide
    #[serde(default)]
    mods: Vec<String>,
    /// tablets: mods to look for
    #[serde(default)]
    adds: HashMap<String, Rating>,
    #[serde(flatten)]
    pub reason: Reason,
}

/// Words of the random names of rare items ("Cursed Frontier").
#[derive(Deserialize)]
struct Names {
    first: Vec<String>,
    second: Vec<String>,
}

pub static DATA: LazyLock<Data> = LazyLock::new(|| serde_json::from_str(include_str!("regex_mods.json")).expect("regex_mods.json"));

impl Data {
    pub fn mods(&self, kind: Kind) -> &[Mod] {
        match kind {
            Kind::Waystones => &self.waystones.mods,
            Kind::Tablets => &self.tablets.mods,
        }
    }
}

// ------------------------------------------------------------------ snippets

/// Lowercase pieces of a line without numbers: "(40-20)% less X" -> ["% less x"].
fn pieces(line: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut range = false;
    for c in line.to_lowercase().chars() {
        // "(40-20)" is one number
        range = (range || c == '(') && c != ')';
        if range || c.is_ascii_digit() || matches!(c, ')' | '#') {
            if !out.last().unwrap().is_empty() {
                out.push(String::new());
            }
        } else {
            out.last_mut().unwrap().push(c);
        }
    }
    out
}

/// The same with "^" at the start of the line, which a snippet can begin with ("^monsters have").
fn anchored(line: &str) -> Vec<String> {
    let mut p = pieces(line);
    if line.starts_with(|c: char| c.is_ascii_alphabetic()) {
        p[0].insert(0, '^');
    }
    p
}

/// The same effect on another tablet: "Map contains an additional Shrine" and, on Overseer Tablets,
/// "Map contains (1-2) additional Shrines". The search cannot tell them apart, and need not.
fn twins(a: &str, b: &str) -> bool {
    let plain = |t: &str| pieces(&t.replace(" an ", " # ")).join("#");
    let (a, b) = (plain(a), plain(b));
    a == b || [("s", &a, &b), ("es", &a, &b), ("s", &b, &a), ("es", &b, &a)].iter().any(|(end, one, more)| more.strip_suffix(end) == Some(one.as_str()))
}

/// Everything a snippet must not be found in.
struct Haystack {
    /// (ids of the mod and its twins, pieces of its lines and its affix name)
    texts: Vec<(Vec<String>, Vec<String>)>,
    first: Vec<String>,
    second: Vec<String>,
}

impl Haystack {
    fn new(mods: &[Mod], other: &[String], names: &Names) -> Self {
        let mut texts: Vec<_> = other.iter().map(|o| (Vec::new(), anchored(o))).collect();
        for m in mods {
            let same = mods.iter().filter(|x| x.id == m.id || twins(&x.text[0], &m.text[0])).map(|x| x.id.clone()).collect();
            texts.push((same, m.text.iter().chain([&m.name]).flat_map(|l| anchored(l)).collect()));
        }
        let lower = |v: &[String]| v.iter().map(|w| w.to_lowercase()).collect();
        Self { texts, first: lower(&names.first), second: lower(&names.second) }
    }

    fn free(&self, snippet: &str, own: &str) -> bool {
        let in_name = |s: &str| {
            self.first.iter().chain(&self.second).any(|w| w.contains(s))
                || s.split_once(' ').is_some_and(|(a, b)| self.first.iter().any(|w| w.ends_with(a)) && self.second.iter().any(|w| w.starts_with(b)))
        };
        !in_name(snippet) && !self.texts.iter().any(|(ids, t)| !ids.iter().any(|i| i == own) && t.iter().any(|p| p.contains(snippet)))
    }

    /// The best snippet of `lines` with at least `min` characters. Long enough to be readable, it starts
    /// with a word; where every character counts, only the length matters.
    fn snippet(&self, lines: &[String], own: &str, min: usize, readable: bool) -> Option<String> {
        let mut best: Option<(usize, String)> = None;
        for p in lines.iter().flat_map(|l| anchored(l)) {
            let b = p.as_bytes();
            for start in 0..b.len() {
                let word = start == 0 || matches!(b[start - 1], b' ' | b'^');
                let anchor = b[start] == b'^';
                for end in start + min..=b.len() {
                    // the start of the line only where nothing else tells two mods apart
                    let cost = end - start + if anchor { 10 } else if readable && !word { 3 } else { 0 };
                    if best.as_ref().is_some_and(|(c, _)| *c <= cost) {
                        break;
                    }
                    let Some(s) = p.get(start..end) else { continue };
                    // no characters with a meaning in a regex, no spaces at the ends
                    if s.bytes().enumerate().all(|(i, c)| c.is_ascii_lowercase() || c == b' ' || anchor && i == 0) && s.trim().len() == s.len() && self.free(s, own) {
                        best = Some((cost, s.to_string()));
                        break;
                    }
                }
            }
        }
        best.map(|b| b.1)
    }
}

/// Snippets by mod id, from readable to as short as possible.
struct Snippets([HashMap<String, String>; 3]);

/// Shorter ones are only used when the regex gets too long.
const SIZES: [(usize, bool); 3] = [(7, true), (4, false), (3, false)];

impl Snippets {
    fn new(hay: &Haystack, items: &[(&str, &[String])]) -> Self {
        Self(SIZES.map(|(min, readable)| {
            items.iter().filter_map(|(id, lines)| Some((id.to_string(), hay.snippet(lines, id, min, readable)?))).collect()
        }))
    }

    /// "a|b|c" of as many mods (from the start) as fit into `room`, and how many that are.
    fn join(&self, ids: &[&str], room: usize) -> (String, usize) {
        let all = |size: &HashMap<String, String>, n: usize| ids[..n].iter().filter_map(|i| size.get(*i)).map(String::as_str).collect::<Vec<_>>().join("|");
        for size in &self.0 {
            let s = all(size, ids.len());
            if s.len() <= room {
                return (s, ids.len());
            }
        }
        let shortest = &self.0[2];
        (0..ids.len()).rev().map(|n| (all(shortest, n), n)).find(|(s, _)| s.len() <= room).unwrap_or_default()
    }
}

static WAYSTONE: LazyLock<Snippets> = LazyLock::new(|| {
    let w = &DATA.waystones;
    let items: Vec<_> = w.mods.iter().map(|m| (m.id.as_str(), &m.text[..])).collect();
    Snippets::new(&Haystack::new(&w.mods, &w.other, &w.names), &items)
});

static TABLET: LazyLock<Snippets> = LazyLock::new(|| {
    let t = &DATA.tablets;
    let items: Vec<_> = t.mods.iter().map(|m| (m.id.as_str(), &m.text[..])).collect();
    Snippets::new(&Haystack::new(&t.mods, &t.other, &t.names), &items)
});

/// Finds the tablets of a mechanic by their base: "abyss t" (in "Abyss Tablet", but not in "Abysses").
static BASE: LazyLock<HashMap<&'static str, String>> = LazyLock::new(|| {
    let t = &DATA.tablets;
    let snippet = |m: &'static Mechanic| {
        let other: Vec<String> = t.other.iter().filter(|o| **o != m.base).cloned().collect();
        let hay = Haystack::new(&t.mods, &other, &t.names);
        (m.base.as_str(), hay.snippet(std::slice::from_ref(&m.base), "", 6, true).unwrap_or_else(|| m.base.to_lowercase()))
    };
    t.mechanics.values().map(snippet).collect()
});

// ------------------------------------------------------------------ choice

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    #[default]
    Waystones,
    Tablets,
}

/// What the player picked (kept in the settings).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Choice {
    pub kind: Kind,
    pub mechanic: String,
    pub waystone_level: u8,
    pub tablet_level: u8,
    /// lowest waystone tier; None = what the level says
    pub min_tier: Option<u8>,
    /// switches that are on (`key`)
    pub switches: BTreeSet<String>,
    /// mods ticked or unticked by hand (`key`)
    pub mods: BTreeMap<String, bool>,
}

impl Default for Choice {
    fn default() -> Self {
        Self { kind: Kind::Waystones, mechanic: "abyss".into(), waystone_level: 3, tablet_level: 3, min_tier: None, switches: Default::default(), mods: Default::default() }
    }
}

impl Choice {
    pub fn level(&self) -> u8 {
        let l = if self.kind == Kind::Waystones { self.waystone_level } else { self.tablet_level };
        l.clamp(*LEVELS.start(), *LEVELS.end())
    }

    pub fn set_level(&mut self, level: u8) {
        let level = level.clamp(*LEVELS.start(), *LEVELS.end());
        match self.kind {
            Kind::Waystones => self.waystone_level = level,
            Kind::Tablets => self.tablet_level = level,
        }
    }

    /// The same mod can be ticked for one mechanic and not for another.
    pub fn key(&self, id: &str) -> String {
        match self.kind {
            Kind::Waystones => format!("waystone/{id}"),
            Kind::Tablets => format!("{}/{id}", self.mechanic),
        }
    }

    pub fn mechanic(&self) -> Option<&'static Mechanic> {
        DATA.tablets.mechanics.get(&self.mechanic)
    }

    pub fn switches(&self) -> &'static [Switch] {
        match self.kind {
            Kind::Waystones => &DATA.waystones.switches,
            Kind::Tablets => self.mechanic().map_or(&[], |m| &m.switches),
        }
    }

    /// Mods that can be on the chosen items.
    pub fn possible(&self) -> impl Iterator<Item = &'static Mod> + '_ {
        DATA.mods(self.kind).iter().filter(|m| self.kind == Kind::Waystones || m.on == "alle" || m.on == self.mechanic)
    }

    fn switched(&self) -> impl Iterator<Item = &'static Switch> + '_ {
        self.switches().iter().filter(|s| self.switches.contains(&self.key(&s.id)))
    }

    /// Rating of a tablet mod, including what the switches add.
    pub fn rating(&self, id: &str) -> Option<Rating> {
        let rated = self.mechanic().and_then(|m| m.ratings.get(id)).map(|r| r.rating);
        rated.or_else(|| self.switched().find_map(|s| s.adds.get(id).copied()))
    }

    /// Why a tablet mod is rated like this.
    pub fn reason(&self, id: &str) -> Option<&'static Reason> {
        let m = self.mechanic().filter(|_| self.kind == Kind::Tablets)?;
        m.ratings.get(id).map(|r| &r.reason).or_else(|| m.switches.iter().find(|s| s.adds.contains_key(id)).map(|s| &s.reason))
    }

    /// Without the player's own ticks: the level from which a waystone mod is hidden, or up to which a
    /// tablet mod counts; then its rank for the order.
    fn rule(&self, m: &Mod) -> Option<(u8, u8)> {
        match self.kind {
            Kind::Waystones => {
                if self.switched().any(|s| s.mods.contains(&m.id)) && m.danger != Some(Danger::Deadly) {
                    return Some((1, 1));
                }
                m.danger.map(|d| match d {
                    Danger::Deadly => (1, 0),
                    Danger::Dangerous => (3, 2),
                    Danger::Annoying => (4, 3),
                })
            }
            Kind::Tablets => self.rating(&m.id).map(|r| match r {
                Rating::Top => (5, 1),
                Rating::Gut => (3, 2),
                Rating::Okay => (2, 3),
            }),
        }
    }

    /// Is the mod hidden (waystones) or looked for (tablets) at the chosen level?
    fn active(&self, m: &Mod) -> Option<u8> {
        let rule = self.rule(m);
        match self.mods.get(&self.key(&m.id)) {
            Some(false) => None,
            // ticked by hand: on every level
            Some(true) => Some(rule.map_or(1, |r| r.1.min(1))),
            None => rule
                .filter(|(l, _)| match self.kind {
                    Kind::Waystones => self.level() >= *l,
                    Kind::Tablets => self.level() <= *l,
                })
                .map(|r| r.1),
        }
    }

    pub fn is_active(&self, m: &Mod) -> bool {
        self.active(m).is_some()
    }

    pub fn toggle(&mut self, m: &Mod) {
        let on = !self.is_active(m);
        let key = self.key(&m.id);
        self.mods.remove(&key);
        if self.is_active(m) != on {
            self.mods.insert(key, on);
        }
    }

    /// Is anything changed below "Anpassen"?
    pub fn adjusted(&self) -> bool {
        let prefix = self.key("");
        self.switches.iter().chain(self.mods.keys()).any(|k| k.starts_with(&prefix))
    }

    pub fn reset(&mut self) {
        let prefix = self.key("");
        self.switches.retain(|k| !k.starts_with(&prefix));
        self.mods.retain(|k, _| !k.starts_with(&prefix));
    }

    /// Active mods, the most important first.
    fn selected(&self) -> Vec<&'static Mod> {
        let mut list: Vec<(u8, &Mod)> = self.possible().filter_map(|m| Some((self.active(m)?, m))).collect();
        list.sort_by_key(|(rank, _)| *rank);
        list.into_iter().map(|(_, m)| m).collect()
    }

    pub fn tier(&self) -> u8 {
        self.min_tier.unwrap_or(match self.waystone_level {
            0 | 1 => 1,
            2 => 14,
            _ => 15,
        })
    }

    /// Item Rarity a waystone needs at this level.
    pub fn rarity(&self) -> Option<u8> {
        match self.waystone_level {
            0..=2 => None,
            3 => Some(25),
            _ => Some(40),
        }
    }

    /// Conditions of a waystone besides the mods.
    fn conditions(&self) -> Vec<String> {
        let mut out = Vec::new();
        match self.tier().min(MAX_TIER) {
            0 | 1 => {}
            MAX_TIER => out.push(format!("er {MAX_TIER}\\)")),
            15 => out.push("er 1[56]\\)".into()),
            t @ 11.. => out.push(format!("er 1[{}-{}]\\)", t - 10, MAX_TIER - 10)),
            10 => out.push("er 1.\\)".into()),
            9 => out.push("er (9|1.)\\)".into()),
            t => out.push(format!("er ([{t}-9]|1.)\\)")),
        }
        match self.rarity() {
            Some(25) => out.push("item rarity:.*(2[5-9]|[3-9].|\\d..)%".into()),
            Some(_) => out.push("item rarity:.*([4-9].|\\d..)%".into()),
            None => {}
        }
        if self.waystone_level >= 5 {
            out.push("available: 0".into());
        }
        out
    }
}

// ------------------------------------------------------------------ result

pub struct Built {
    pub regex: String,
    /// hidden (waystones) or looked for (tablets)
    pub mods: Vec<&'static Mod>,
    /// did not fit any more
    pub dropped: Vec<&'static Mod>,
}

fn quoted(parts: &[String]) -> String {
    parts.iter().map(|p| format!("\"{p}\"")).collect::<Vec<_>>().join(" ")
}

/// Err: with this choice nothing is left to look for.
pub fn build(c: &Choice) -> Result<Built, String> {
    let mut mods = c.selected();
    match c.kind {
        Kind::Waystones => {
            let mut parts = c.conditions();
            // the same room on every level: otherwise a strict one could drop a mod that a looser one hides
            let most = LEVELS.map(|l| quoted(&Choice { waystone_level: l, ..c.clone() }.conditions()).len()).max().unwrap_or(0);
            let ids: Vec<&str> = mods.iter().map(|m| m.id.as_str()).collect();
            let (list, n) = WAYSTONE.join(&ids, MAX_LEN - most - " \"!\"".len());
            let dropped = mods.split_off(n);
            if !list.is_empty() {
                parts.push(format!("!{list}"));
            }
            if parts.is_empty() {
                return Err("So wird nichts gefiltert: Wähle eine strengere Stufe oder blende unter „Anpassen“ mindestens einen Mod aus.".into());
            }
            Ok(Built { regex: quoted(&parts), mods, dropped })
        }
        Kind::Tablets => {
            let m = c.mechanic().ok_or("Für diese Mechanik gibt es noch keine Daten.")?;
            let mut parts = vec![BASE[m.base.as_str()].clone()];
            if c.level() == 1 {
                return Ok(Built { regex: quoted(&parts), mods: Vec::new(), dropped: Vec::new() });
            }
            let rarity = TABLET.0[0].get(&m.rarity).cloned().unwrap_or_default();
            let ids: Vec<&str> = mods.iter().map(|m| m.id.as_str()).collect();
            let (list, n) = TABLET.join(&ids, MAX_LEN - quoted(&[parts[0].clone(), rarity.clone()]).len() - " \"\"".len());
            let dropped = mods.split_off(n);
            if list.is_empty() {
                return Err("Kein Mod mehr übrig, nach dem gesucht werden kann: Wähle eine lockerere Stufe oder hake unter „Anpassen“ einen Mod an.".into());
            }
            parts.push(list);
            if c.level() == 5 {
                parts.push(rarity);
            }
            Ok(Built { regex: quoted(&parts), mods, dropped })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ::regex::{Regex, RegexBuilder};

    /// The game's search: every quoted part has to be found, "!a|b" must not be found.
    struct Search(Vec<(bool, Regex)>);

    impl Search {
        fn new(s: &str) -> Self {
            assert_eq!(s.matches('"').count() % 2, 0, "{s}");
            let part = |p: &str| {
                let (not, p) = p.strip_prefix('!').map_or((false, p), |p| (true, p));
                (not, RegexBuilder::new(p).case_insensitive(true).multi_line(true).build().unwrap())
            };
            Self(s.split('"').skip(1).step_by(2).map(part).collect())
        }

        fn finds(&self, text: &str) -> bool {
            self.0.iter().all(|(not, r)| r.is_match(text) != *not)
        }
    }

    /// Small deterministic random numbers.
    struct Rng(u64);

    impl Rng {
        fn below(&mut self, n: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 % n as u64) as usize
        }

        fn pick<'a, T>(&mut self, v: &'a [T]) -> &'a T {
            &v[self.below(v.len())]
        }
    }

    /// A line as the game shows it: a number instead of the range.
    fn shown(line: &str, high: bool) -> String {
        static RANGE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\((\d+)-(\d+)\)").unwrap());
        RANGE.replace_all(line, |c: &::regex::Captures| c[if high { 2 } else { 1 }].to_string()).into_owned()
    }

    fn text(m: &Mod, high: bool) -> String {
        m.text.iter().map(|l| shown(l, high)).collect::<Vec<_>>().join("\n")
    }

    /// Is the snippet in one of the lines? (without the slow regex)
    fn has(text: &str, snippet: &str) -> bool {
        text.to_lowercase().lines().any(|l| snippet.strip_prefix('^').map_or(l.contains(snippet), |s| l.starts_with(s)))
    }

    /// Which mods are found by which snippet of any size.
    static FOUND: LazyLock<HashMap<String, BTreeSet<&'static str>>> = LazyLock::new(|| {
        let mut out = HashMap::new();
        for (mods, snippets) in [(&DATA.waystones.mods, &*WAYSTONE), (&DATA.tablets.mods, &*TABLET)] {
            for s in snippets.0.iter().flat_map(|s| s.values()) {
                out.insert(s.clone(), mods.iter().filter(|m| has(&text(m, false), s)).map(|m| m.id.as_str()).collect());
            }
        }
        out
    });

    fn waystone(level: u8) -> Choice {
        Choice { waystone_level: level, ..Default::default() }
    }

    fn tablet(mechanic: &str, level: u8) -> Choice {
        Choice { kind: Kind::Tablets, mechanic: mechanic.into(), tablet_level: level, ..Default::default() }
    }

    #[test]
    fn data_is_complete() {
        let ids: BTreeSet<&str> = DATA.waystones.mods.iter().chain(&DATA.tablets.mods).map(|m| m.id.as_str()).collect();
        assert_eq!(ids.len(), DATA.waystones.mods.len() + DATA.tablets.mods.len(), "ids have to be unique");
        let check = |what: &str, r: &Reason| {
            assert!(!r.why.is_empty() && !r.sources.is_empty(), "{what}: reason or source missing");
            r.sources.iter().for_each(|s| assert!(DATA.sources.contains_key(s), "{what}: unknown source {s}"));
        };
        for m in &DATA.waystones.mods {
            assert!(!m.de.is_empty());
            if m.danger.is_some() {
                check(&m.id, &m.reason);
                assert!(m.reason.sources.len() >= 2, "{}: dangerous needs two sources", m.id);
            }
        }
        for s in &DATA.waystones.switches {
            check(&s.id, &s.reason);
            assert!(!s.mods.is_empty());
            s.mods.iter().for_each(|m| assert!(DATA.waystones.mods.iter().any(|x| x.id == *m), "{m}"));
        }
        for (name, mechanic) in &DATA.tablets.mechanics {
            let c = tablet(name, 3);
            for (id, r) in &mechanic.ratings {
                check(id, &r.reason);
                assert!(c.possible().any(|m| m.id == *id && !m.de.is_empty()), "{name}: {id}");
            }
            mechanic.switches.iter().for_each(|s| check(&s.id, &s.reason));
            assert!(c.possible().any(|m| m.id == mechanic.rarity));
        }
    }

    /// Every snippet finds its own mod and nothing else that can be on such an item.
    #[test]
    fn snippets_are_unique() {
        for (mods, other, names, snippets) in [
            (&DATA.waystones.mods, &DATA.waystones.other, &DATA.waystones.names, &*WAYSTONE),
            (&DATA.tablets.mods, &DATA.tablets.other, &DATA.tablets.names, &*TABLET),
        ] {
            let used: BTreeSet<&str> = if mods[0].on.is_empty() {
                mods.iter().map(|m| m.id.as_str()).collect()
            } else {
                DATA.tablets.mechanics.keys().flat_map(|k| tablet(k, 1).possible().map(|m| m.id.as_str()).collect::<Vec<_>>()).collect()
            };
            for (i, size) in snippets.0.iter().enumerate() {
                for m in mods.iter().filter(|m| used.contains(m.id.as_str())) {
                    let s = size.get(&m.id).unwrap_or_else(|| panic!("no snippet for {}", m.id));
                    assert!(s.len() >= SIZES[i].0);
                    for high in [false, true] {
                        for x in mods.iter() {
                            let same = x.id == m.id || twins(&x.text[0], &m.text[0]);
                            assert_eq!(has(&text(x, high), s), same, "'{s}' of {} in {}", m.id, x.id);
                            assert!(same || !has(&x.name, s), "'{s}' in the name {}", x.name);
                        }
                    }
                    other.iter().for_each(|o| assert!(!has(o, s), "'{s}' in {o}"));
                    for a in &names.first {
                        names.second.iter().for_each(|b| assert!(!has(&format!("{a} {b}"), s), "'{s}' in {a} {b}"));
                    }
                }
            }
        }
    }

    /// Checks one choice on all levels: length, exactly the right mods, and looser levels keep everything.
    fn check(c: &Choice) {
        let mut stricter: Option<(Vec<&str>, Choice)> = None;
        for level in LEVELS.rev() {
            let mut c = c.clone();
            c.set_level(level);
            let Ok(b) = build(&c) else { continue };
            assert!(b.regex.len() <= MAX_LEN, "{} characters: {}", b.regex.len(), b.regex);
            let parts: Vec<&str> = b.regex.split('"').skip(1).step_by(2).collect();
            let list = match c.kind {
                Kind::Waystones => parts.iter().find_map(|p| p.strip_prefix('!')),
                Kind::Tablets => parts.get(1).copied(),
            };
            let list: Vec<&str> = list.map_or(Vec::new(), |l| l.split('|').collect());
            assert_eq!(list.len(), b.mods.len());
            // snippet by snippet: finds the mod, and nothing else that can be on these items
            let possible: BTreeSet<&str> = c.possible().map(|m| m.id.as_str()).collect();
            let found: BTreeSet<&str> = list.iter().flat_map(|s| &FOUND[*s]).filter(|i| possible.contains(*i)).copied().collect();
            assert_eq!(found, b.mods.iter().map(|m| m.id.as_str()).collect(), "{}", b.regex);
            assert!(b.mods.iter().chain(&b.dropped).all(|m| c.is_active(m)));
            let ids: Vec<&str> = b.mods.iter().map(|m| m.id.as_str()).collect();
            if let Some((strict, s)) = &stricter {
                match c.kind {
                    // the stricter level hides at least the same
                    Kind::Waystones => {
                        assert!(ids.iter().all(|i| strict.contains(i)), "level {level}: {ids:?} / {strict:?}");
                        assert!(c.tier() <= s.tier() && c.rarity() <= s.rarity());
                    }
                    // the stricter level looks for nothing else
                    Kind::Tablets => assert!(level == 1 || strict.iter().all(|i| ids.contains(i)), "level {level}: {ids:?} / {strict:?}"),
                }
            }
            stricter = Some((ids, c));
        }
    }

    #[test]
    fn all_switches_on_all_levels() {
        let n = DATA.waystones.switches.len();
        for bits in 0..1usize << n {
            let mut c = waystone(1);
            c.switches = DATA.waystones.switches.iter().enumerate().filter(|(i, _)| bits >> i & 1 == 1).map(|(_, s)| c.key(&s.id)).collect();
            check(&c);
        }
        for (name, m) in &DATA.tablets.mechanics {
            for bits in 0..1usize << m.switches.len() {
                let mut c = tablet(name, 1);
                c.switches = m.switches.iter().enumerate().filter(|(i, _)| bits >> i & 1 == 1).map(|(_, s)| c.key(&s.id)).collect();
                check(&c);
            }
        }
    }

    #[test]
    fn everything_ticked_still_fits() {
        for mut c in DATA.tablets.mechanics.keys().map(|k| tablet(k, 2)).chain([waystone(5)]) {
            c.min_tier = Some(5);
            c.mods = c.possible().map(|m| (c.key(&m.id), true)).collect();
            check(&c);
        }
    }

    fn random_choice(rng: &mut Rng) -> Choice {
        let mechanics: Vec<&String> = DATA.tablets.mechanics.keys().collect();
        let mut c = if rng.below(2) == 0 { waystone(1) } else { tablet(rng.pick(&mechanics), 1) };
        c.min_tier = [None, Some(1 + rng.below(16) as u8)][rng.below(2)];
        c.switches = c.switches().iter().filter(|_| rng.below(4) == 0).map(|s| c.key(&s.id)).collect();
        let some = 1 + rng.below(12);
        c.mods = c.possible().filter_map(|m| (rng.below(some) == 0).then(|| (c.key(&m.id), rng.below(2) == 0))).collect();
        c
    }

    #[test]
    fn random_ticks() {
        let mut rng = Rng(7);
        (0..3000).for_each(|_| check(&random_choice(&mut rng)));
    }

    /// A random item and its text like in the game.
    fn random_item(rng: &mut Rng, kind: Kind, mechanic: &str) -> (Vec<&'static Mod>, String) {
        let names = if kind == Kind::Waystones { &DATA.waystones.names } else { &DATA.tablets.names };
        let c = Choice { kind, mechanic: mechanic.into(), ..Default::default() };
        let pool: Vec<&Mod> = c.possible().collect();
        let n = if kind == Kind::Waystones { rng.below(8) } else { rng.below(5) };
        let mut mods: Vec<&'static Mod> = Vec::new();
        for _ in 0..n {
            let m = *rng.pick(&pool);
            if !mods.iter().any(|x| x.id == m.id) {
                mods.push(m);
            }
        }
        let mut t = format!("{} {}\n", rng.pick(&names.first), rng.pick(&names.second));
        match kind {
            Kind::Waystones => {
                t += &format!("Waystone (Tier {})\nRarity: Rare\nMonster Level: 79\n", 1 + rng.below(16));
                t += &format!("Revives Available: {}\n", 6usize.saturating_sub(mods.len()).min(5));
                let rarity = rng.below(130);
                if rarity > 0 {
                    t += &format!("Item Rarity: +{rarity}%\n");
                }
                t += &format!("Monster Rarity: +{}%\nWaystone Drop Chance: +{}%\n", rng.below(130), rng.below(130));
            }
            Kind::Tablets => t += &format!("{}\nRarity: Rare\nAdds Abysses to a Map\n10 uses remaining\n", c.mechanic().unwrap().base),
        }
        mods.iter().for_each(|m| t += &format!("{}\n", text(m, rng.below(2) == 0)));
        (mods, t)
    }

    fn number(text: &str, line: &str) -> Option<u32> {
        let l = text.lines().find(|l| l.starts_with(line))?;
        l.chars().filter(char::is_ascii_digit).collect::<String>().parse().ok()
    }

    /// What the levels promise, worked out from the item instead of with the regex.
    fn expected(c: &Choice, b: &Built, mods: &[&Mod], text: &str) -> bool {
        let has = |m: &&Mod| mods.iter().any(|x| x.id == m.id);
        match c.kind {
            Kind::Waystones => {
                number(text, "Waystone (Tier").unwrap() >= c.tier() as u32
                    && number(text, "Item Rarity").unwrap_or(0) >= c.rarity().unwrap_or(0) as u32
                    && (c.waystone_level < 5 || number(text, "Revives") == Some(0))
                    && !b.mods.iter().any(has)
            }
            Kind::Tablets => c.tablet_level == 1 || b.mods.iter().any(has) && (c.tablet_level < 5 || mods.iter().any(|m| m.id == c.mechanic().unwrap().rarity)),
        }
    }

    #[test]
    fn finds_the_right_random_items() {
        let mut rng = Rng(99);
        for round in 0..60 {
            let base = if round < 10 { [waystone(1), tablet("abyss", 1)][round % 2].clone() } else { random_choice(&mut rng) };
            let items: Vec<_> = (0..150).map(|_| random_item(&mut rng, base.kind, &base.mechanic)).collect();
            let mut looser: Option<Vec<bool>> = None;
            for level in LEVELS {
                let mut c = base.clone();
                c.set_level(level);
                let Ok(b) = build(&c) else { continue };
                let search = Search::new(&b.regex);
                let found: Vec<bool> = items.iter().map(|(_, t)| search.finds(t)).collect();
                for ((mods, t), f) in items.iter().zip(&found) {
                    assert_eq!(*f, expected(&c, &b, mods, t), "level {level}, {}\n{t}", b.regex);
                }
                if let Some(l) = &looser {
                    assert!(found.iter().zip(l).all(|(strict, loose)| !strict || *loose), "level {level} finds more than the one before");
                }
                looser = Some(found);
            }
        }
    }

    #[test]
    fn conditions_of_waystones() {
        for min in 1..=16u8 {
            for level in LEVELS {
                let Ok(b) = build(&Choice { min_tier: Some(min), ..waystone(level) }) else { continue };
                let s = Search::new(&b.regex);
                for tier in 1..=16 {
                    for rarity in [0, 5, 24, 25, 39, 40, 99, 100, 115, 250] {
                        for revives in 0..=5 {
                            let t = format!("Waystone (Tier {tier})\nRevives Available: {revives}\nItem Rarity: +{rarity}%\nMonster Rarity: +99%");
                            let want = tier >= min as u32 && (level < 3 || rarity >= if level == 3 { 25 } else { 40 }) && (level < 5 || revives == 0);
                            assert_eq!(s.finds(&t), want, "{} {t}", b.regex);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_real_waystone_and_tablet() {
        let stone = "Secluded Stone\nWaystone (Tier 15)\nRarity: Rare\nMonster Level: 79\nRevives Available: 0\nItem Rarity: +51%\nPack Size: +14%\nMonster Rarity: +23%\nWaystone Drop Chance: +115%\nArea has patches of Shocked Ground\n22% more Monster Life\nMonsters deal 15% of Damage as Extra Chaos\nPlayers have 29% less Cooldown Recovery Rate\nCorrupted";
        let finds = |c: &Choice, t: &str| Search::new(&build(c).unwrap().regex).finds(t);
        assert!((1..=5).all(|l| finds(&waystone(l), stone)));
        let mut c = waystone(3);
        c.switches.insert(c.key("cooldowns"));
        assert!(!finds(&c, stone));
        assert!(!finds(&waystone(1), &stone.replace("22% more Monster Life", "-7% maximum Player Resistances")));
        let tab = "Transcendental Apex\nAbyss Tablet\nRarity: Rare\nAdds Abysses to a Map\n9 uses remaining\n3 additional Rare Monsters are spawned from Abysses in Map\n29% increased Gold found in Map";
        assert!((1..=4).all(|l| finds(&tablet("abyss", l), tab)) && !finds(&tablet("abyss", 5), tab));
        assert!(!finds(&tablet("abyss", 1), &tab.replace("Abyss Tablet", "Breach Tablet")));
    }

    #[test]
    fn ticks_by_hand() {
        let mut c = waystone(3);
        let m = |id: &str| DATA.waystones.mods.iter().find(|m| m.id == id).unwrap();
        c.toggle(m("penetrating"));
        assert!(!c.is_active(m("penetrating")) && c.adjusted());
        c.toggle(m("penetrating"));
        assert!(c.is_active(m("penetrating")) && !c.adjusted());
        c.toggle(m("tough"));
        c.set_level(1);
        assert!(c.is_active(m("tough")));
        // other lists are not touched
        c.mods.insert("abyss/brimming".into(), false);
        c.reset();
        assert!(!c.adjusted() && c.mods.len() == 1);
    }

    /// However much is ticked: what had to be left out is reported.
    #[test]
    fn reports_what_did_not_fit() {
        let c = Choice::default();
        let ids: Vec<&str> = DATA.waystones.mods.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(WAYSTONE.join(&ids, MAX_LEN).1, ids.len());
        let (list, n) = WAYSTONE.join(&ids, 50);
        assert!(list.len() <= 50 && n > 3 && n < ids.len() && list.split('|').count() == n);
        assert!(build(&c).unwrap().dropped.is_empty());
    }

    /// cargo test show_regex -- --ignored --nocapture
    #[test]
    #[ignore]
    fn show_regex() {
        for c in LEVELS.map(waystone).chain(LEVELS.map(|l| tablet("abyss", l))) {
            let b = build(&c).unwrap();
            println!("{:?} {} ({:3}) {}", c.kind, c.level(), b.regex.len(), b.regex);
        }
    }

    /// Items from the trade site, checked with all levels:
    /// ITEMS=<json: [{"base", "mods": [lines], "text"}]> cargo test real_items -- --ignored --nocapture
    #[test]
    #[ignore]
    fn real_items() {
        #[derive(Deserialize)]
        struct Item {
            base: String,
            mods: Vec<String>,
            text: String,
        }
        let items: Vec<Item> = serde_json::from_str(&std::fs::read_to_string(std::env::var("ITEMS").unwrap()).unwrap()).unwrap();
        let shape = |l: &str| pieces(l).join("#").trim_matches(['#', '-', '+', ' ']).replace("an additional", "# additional").replace("#-#", "#");
        let mut unknown = BTreeSet::new();
        let mut hits = BTreeMap::<String, usize>::new();
        for i in &items {
            let kind = if i.base.starts_with("Waystone") { Kind::Waystones } else { Kind::Tablets };
            let mut mods: Vec<&Mod> = Vec::new();
            for l in &i.mods {
                match DATA.mods(kind).iter().find(|m| m.text.iter().any(|t| shape(t) == shape(l))) {
                    Some(m) => mods.push(m),
                    None => drop(unknown.insert(l.clone())),
                }
            }
            for l in LEVELS {
                let c = if kind == Kind::Waystones { waystone(l) } else { tablet("abyss", l) };
                let b = build(&c).unwrap();
                let want = (kind == Kind::Waystones || i.base == "Abyss Tablet") && expected(&c, &b, &mods, &i.text);
                assert_eq!(Search::new(&b.regex).finds(&i.text), want, "{}\n{}", b.regex, i.text);
                *hits.entry(format!("{kind:?} {l}")).or_default() += want as usize;
            }
        }
        println!("{} items, found per level: {hits:#?}\nlines without a known mod: {unknown:#?}", items.len());
    }
}
