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
    gems: Gems,
    pub waystones: Waystones,
    pub tablets: Tablets,
}

/// Skill names that tell something about a build.
#[derive(Deserialize)]
struct Gems {
    /// picture by skill, without the address and ending
    icons: HashMap<String, String>,
    curses: Vec<String>,
    elemental: Vec<String>,
    /// physical attacks without an element
    physical: Vec<String>,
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
    /// picture (address)
    pub icon: String,
    pub mods: Vec<Mod>,
    /// what a waystone can be good at
    pub goals: Vec<Goal>,
    /// what most players want to avoid, as one switch each (`Hide`)
    pub groups: Vec<Group>,
    /// what only some builds want to avoid
    pub switches: Vec<Switch>,
    names: Names,
    other: Vec<String>,
}

/// "Was suchst du?": the values a waystone needs from level 3 on.
#[derive(Deserialize)]
pub struct Goal {
    pub id: String,
    pub label: String,
    pub icon: String,
    levels: [Gives; 3],
    #[serde(flatten)]
    pub reason: Reason,
}

#[derive(Deserialize)]
pub struct Group {
    pub id: String,
    pub label: String,
    pub icon: String,
    pub mods: Vec<String>,
    #[serde(flatten)]
    pub reason: Reason,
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
    /// "Abyss"
    pub label: String,
    pub icon: String,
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
    /// waystones: prefix or suffix, and what the mod adds to the values at the top
    #[serde(default)]
    prefix: bool,
    #[serde(default)]
    pub gives: Gives,
    #[serde(flatten)]
    pub reason: Reason,
}

/// Values at the top of a waystone; each is the sum of what its mods give.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Gives {
    pub rarity: u32,
    pub pack: u32,
    pub monsters: u32,
    pub power: u32,
    pub drop: u32,
}

/// (name on the item, biggest useful minimum, short and still unique piece of the line)
pub const VALUES: [(&str, u32, &str); 5] =
    [("Item Rarity", 90, "m rarity:"), ("Pack Size", 50, "size:"), ("Monster Rarity", 100, "r rarity:"), ("Monster Effectiveness", 85, "ness:"), ("Waystone Drop Chance", 150, "chance:")];

impl Gives {
    /// In the order of `VALUES`.
    pub fn all(&self) -> [u32; 5] {
        [self.rarity, self.pack, self.monsters, self.power, self.drop]
    }

    pub fn set(&mut self, i: usize, v: u32) {
        *[&mut self.rarity, &mut self.pack, &mut self.monsters, &mut self.power, &mut self.drop][i] = v;
    }
}

#[derive(Deserialize)]
pub struct Switch {
    pub id: String,
    pub label: String,
    /// a few words
    #[serde(default)]
    pub short: String,
    #[serde(default)]
    pub icon: String,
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
    /// `show` makes the piece of the regex out of a mod's snippet.
    fn join(&self, ids: &[&str], room: usize, between: &str, show: &dyn Fn(&str, &str) -> String) -> (String, usize) {
        let all = |size: &HashMap<String, String>, n: usize| {
            let mut list: Vec<String> = Vec::new();
            for s in ids[..n].iter().filter_map(|i| Some(show(i, size.get(*i)?))) {
                // twins have the same snippet
                if !list.contains(&s) {
                    list.push(s);
                }
            }
            list.join(between)
        };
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

impl Mechanic {
    /// Finds the tablets by their base: "abyss ta" is in "Abyss Tablet", but not in "Abysses".
    fn base_snippet(&self) -> String {
        match self.base.split_once(' ') {
            Some((kind, _)) => format!("{} ta", kind.to_lowercase()),
            // every type
            None => self.base.to_lowercase(),
        }
    }
}

// ------------------------------------------------------------------ numbers

/// Regex for a number of at least `min` (1-999). Bigger numbers with more digits match by their end, so
/// the number must not be fixed to the left. `max`: the biggest number there is, to save characters.
fn at_least(min: u32, max: u32) -> String {
    let digits: Vec<u32> = min.to_string().bytes().map(|b| (b - b'0') as u32).collect();
    let n = digits.len();
    let range = |a: u32| match a {
        9 => "9".to_string(),
        8 => "[89]".to_string(),
        a => format!("[{a}-9]"),
    };
    let mut out = Vec::new();
    for i in (0..n).rev() {
        // the same digits before, a bigger one here, anything after; the last place also takes the same
        let from = if i == n - 1 { digits[i] } else { digits[i] + 1 };
        // everything after is 0: a bigger digit here includes the number itself
        if i < n - 1 && digits[i + 1..].iter().all(|d| *d == 0) {
            out.clear();
            out.push((i, digits[i]));
        } else if from <= 9 {
            out.push((i, from));
        }
    }
    let smallest = |i: usize, d: u32| digits[..i].iter().fold(0, |a, x| a * 10 + x) * 10u32.pow((n - i) as u32) + d * 10u32.pow((n - 1 - i) as u32);
    let mut parts: Vec<String> = out
        .into_iter()
        .filter(|(i, d)| smallest(*i, *d) <= max)
        .map(|(i, d)| {
            let before: String = digits[..i].iter().map(u32::to_string).collect();
            format!("{before}{}{}", range(d), ".".repeat(n - 1 - i))
        })
        .collect();
    if max >= 10u32.pow(n as u32) {
        parts.push(format!("\\d{}", ".".repeat(n)));
    }
    parts.join("|")
}

/// Snippet of a tablet mod that only matches from a roll on: "(2[89]|3.)%.*of rare m".
fn rolled(m: &Mod, snippet: &str, min: u32) -> String {
    let Some((lo, hi)) = m.roll() else { return snippet.to_string() };
    if min <= lo {
        return snippet.to_string();
    }
    let plain = snippet.trim_start_matches('^');
    let Some((line, at)) = m.text.iter().map(|l| l.to_lowercase()).find_map(|l| l.find(plain).map(|at| (l, at))) else { return snippet.to_string() };
    let (Some(open), Some(close)) = (line.find('('), line.find(')')) else { return snippet.to_string() };
    // "%" or the next letter tells this number from others in the line
    let after: String = line[close + 1..].chars().take(if line[close + 1..].starts_with('%') { 1 } else { 2 }).collect();
    let digits = format!("({})", at_least(min.min(hi), hi));
    let number = format!("{digits}{after}");
    if open < at && at < close + 1 + after.len() {
        // the snippet follows at once
        format!("{digits}{}{snippet}", &line[close + 1..at])
    } else if open < at {
        format!("{number}.*{snippet}")
    } else {
        format!("{snippet}.*{number}")
    }
}

impl Mod {
    /// Smallest and biggest roll: "(40-20)% less" -> (20, 40).
    pub fn roll(&self) -> Option<(u32, u32)> {
        let l = self.text.iter().find(|l| l.contains('('))?;
        let (a, b) = l.split_once('(')?.1.split_once(')')?.0.split_once('-')?;
        let (a, b): (u32, u32) = (a.parse().ok()?, b.parse().ok()?);
        Some((a.min(b), a.max(b)))
    }
}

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
    /// what the waystone should be good at (`Goal`)
    pub goal: String,
    pub waystone_level: u8,
    pub tablet_level: u8,
    /// lowest waystone tier; None = what the level says
    pub min_tier: Option<u8>,
    /// revives by hand; None = what the level says
    pub min_revives: Option<Revives>,
    /// switches that are on (`key`)
    pub switches: BTreeSet<String>,
    /// mods ticked or unticked by hand (`key`)
    pub mods: BTreeMap<String, bool>,
    /// groups of waystone mods to hide
    pub hide: Hide,
    /// everything set by hand instead of levels
    pub pro: bool,
    pub stone: ProStone,
    pub tablet: ProTablet,
}

/// Revives left on a waystone: fewer of them mean more mods and so better loot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Revives {
    Any,
    /// 6 or more mods
    None,
    AtLeast(u8),
}

/// Dangerous mods give the better loot, so at first only the annoying ones are hidden.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Hide {
    pub annoying: bool,
    pub deaths: bool,
    pub tough: bool,
}

impl Default for Hide {
    fn default() -> Self {
        Self { annoying: true, deaths: false, tough: false }
    }
}

impl Hide {
    /// The switch of a `Group`.
    pub fn of(&mut self, id: &str) -> &mut bool {
        match id {
            "deaths" => &mut self.deaths,
            "tough" => &mut self.tough,
            _ => &mut self.annoying,
        }
    }
}

/// Waystones in the "Pro" mode.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProStone {
    pub tier: u8,
    /// minimum of each value, 0 = any
    pub min: Gives,
    /// None = any, 0 = exactly none, otherwise at least that many
    pub revives: Option<u8>,
    pub corrupted: Option<bool>,
}

impl Default for ProStone {
    fn default() -> Self {
        Self { tier: 15, min: Gives::default(), revives: None, corrupted: None }
    }
}

/// Tablets in the "Pro" mode.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProTablet {
    /// all ticked mods instead of at least one
    pub all: bool,
    /// at least that many uses, 0 = any
    pub uses: u32,
    /// lowest roll by mod (`key`)
    pub rolls: BTreeMap<String, u32>,
}

/// Uses of a fresh tablet; a corrupted one can have up to twice as many.
pub const USES: u32 = 10;

impl Default for Choice {
    fn default() -> Self {
        Self { kind: Kind::Waystones, mechanic: "abyss".into(), goal: "allround".into(), waystone_level: 3, tablet_level: 3, min_tier: None, min_revives: None, switches: Default::default(), mods: Default::default(), hide: Hide::default(), pro: false, stone: Default::default(), tablet: Default::default() }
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

    /// The same mod can be ticked for one mechanic and not for another, and in one mode only.
    pub fn key(&self, id: &str) -> String {
        format!("{}{}", if self.pro { "pro/" } else { "" }, self.switch_key(id))
    }

    /// Switches describe the player, so they count in both modes.
    pub fn switch_key(&self, id: &str) -> String {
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
        self.switches().iter().filter(|s| self.switches.contains(&self.switch_key(&s.id)))
    }

    /// Rating of a tablet mod, including what the switches add.
    pub fn rating(&self, id: &str) -> Option<Rating> {
        let rated = self.mechanic().and_then(|m| m.ratings.get(id)).map(|r| r.rating);
        // the better one counts
        rated.into_iter().chain(self.switched().filter_map(|s| s.adds.get(id).copied())).min()
    }

    /// Why a tablet mod is rated like this.
    pub fn reason(&self, id: &str) -> Option<&'static Reason> {
        let m = self.mechanic().filter(|_| self.kind == Kind::Tablets)?;
        m.ratings.get(id).map(|r| &r.reason).or_else(|| m.switches.iter().find(|s| s.adds.contains_key(id)).map(|s| &s.reason))
    }

    /// Without the player's own ticks: the level up to which a tablet mod counts (waystones: hidden on
    /// every level), then its rank for the order.
    fn rule(&self, m: &Mod) -> Option<(u8, u8)> {
        match self.kind {
            Kind::Waystones => {
                let mut hide = self.hide;
                let groups = DATA.waystones.groups.iter().filter(|g| g.mods.contains(&m.id) && *hide.of(&g.id)).map(|g| match g.id.as_str() {
                    "deaths" if m.danger == Some(Danger::Deadly) => 0,
                    "deaths" => 1,
                    "tough" => 2,
                    _ => 3,
                });
                let build = self.switched().any(|s| s.mods.contains(&m.id)).then_some(1);
                groups.chain(build).min().map(|rank| (1, rank))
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
                    Kind::Waystones => true,
                    // the mode starts with the good and top mods
                    Kind::Tablets if self.pro => *l >= 3,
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

    /// Is anything changed from what the mode starts with?
    pub fn adjusted(&self) -> bool {
        let mut plain = self.clone();
        plain.reset();
        plain != *self
    }

    /// Is any single mod ticked or unticked by hand?
    pub fn ticked(&self) -> bool {
        let prefix = self.key("");
        self.mods.keys().chain(self.tablet.rolls.keys().filter(|_| self.pro)).any(|k| k.starts_with(&prefix))
    }

    pub fn reset(&mut self) {
        let (prefix, switches) = (self.key(""), self.switch_key(""));
        self.switches.retain(|k| !k.starts_with(&switches));
        self.mods.retain(|k, _| !k.starts_with(&prefix));
        if self.kind == Kind::Waystones {
            self.hide = Hide::default();
        }
        if self.pro {
            match self.kind {
                Kind::Waystones => self.stone = ProStone::default(),
                Kind::Tablets => {
                    self.tablet.rolls.retain(|k, _| !k.starts_with(&prefix));
                    (self.tablet.all, self.tablet.uses) = (false, 0);
                }
            }
        }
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

    /// What the values at the top of a waystone have to be at least.
    pub fn minimum(&self) -> Gives {
        if self.pro {
            return self.stone.min;
        }
        if self.waystone_level <= 2 {
            return Gives::default();
        }
        let goals = &DATA.waystones.goals;
        let goal = goals.iter().find(|g| g.id == self.goal).unwrap_or(&goals[0]);
        let mut min = goal.levels[(self.waystone_level as usize - 3).min(2)];
        // the goals are made for 6 mods: more revives mean fewer mods, and these give less
        let mods = full(self) as u32;
        (0..VALUES.len()).for_each(|i| min.set(i, (min.all()[i] * mods).div_ceil(6)));
        // and every mod gives only one of these, besides the drop chance
        if [min.rarity, min.pack, min.monsters].iter().filter(|v| **v > 0).count() > mods as usize {
            min.pack = 0;
        }
        if min.rarity > 0 && min.monsters > 0 && mods < 2 {
            min.monsters = 0;
        }
        min
    }

    /// None = any.
    pub fn revives(&self) -> Option<u8> {
        if self.pro {
            return self.stone.revives;
        }
        match self.min_revives {
            None => (self.waystone_level >= 5).then_some(0),
            Some(Revives::Any) => None,
            Some(Revives::None) => Some(0),
            Some(Revives::AtLeast(n)) => Some(n),
        }
    }

    /// Conditions of a waystone besides the mods. `short`: as few characters as possible.
    fn conditions(&self, short: bool) -> Vec<String> {
        let min = self.minimum();
        let (tier, revives) = (if self.pro { self.stone.tier } else { self.tier() }, self.revives());
        let mut out = Vec::new();
        match tier.min(MAX_TIER) {
            0 | 1 => {}
            MAX_TIER => out.push(format!("er {MAX_TIER}\\)")),
            15 => out.push("er 1[56]\\)".into()),
            t @ 11.. => out.push(format!("er 1[{}-{}]\\)", t - 10, MAX_TIER - 10)),
            10 => out.push("er 1.\\)".into()),
            9 => out.push("er (9|1.)\\)".into()),
            t => out.push(format!("er ([{t}-9]|1.)\\)")),
        }
        for (v, (name, _, piece)) in min.all().into_iter().zip(VALUES).filter(|(v, _)| *v > 0) {
            let line = if short { piece.to_string() } else { format!("{}:", name.to_lowercase()) };
            out.push(format!("{line}.*({})%", at_least(v, 999)));
        }
        match revives {
            None => {}
            Some(n @ (0 | 5..)) => out.push(format!("available: {}", n.min(5))),
            Some(4) => out.push("available: [45]".into()),
            Some(n) => out.push(format!("available: [{n}-5]")),
        }
        if self.pro && self.stone.corrupted == Some(true) {
            out.push("corrupted".into());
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
    let ids: Vec<&str> = mods.iter().map(|m| m.id.as_str()).collect();
    match c.kind {
        Kind::Waystones => {
            let plain = |_: &str, s: &str| s.to_string();
            let not = if c.pro && c.stone.corrupted == Some(false) { "corrupted" } else { "" };
            // levels: the same room on every one, or a strict one could drop a mod that a looser one hides
            let used = |short| match c.pro {
                true => quoted(&c.conditions(short)).len(),
                false => LEVELS.map(|l| quoted(&Choice { waystone_level: l, ..c.clone() }.conditions(short)).len()).max().unwrap_or(0),
            };
            let attempt = |short| WAYSTONE.join(&ids, MAX_LEN.saturating_sub(used(short) + " \"!|\"".len() + not.len()), "|", &plain);
            let long = Some(attempt(false)).filter(|(_, n)| *n == ids.len() && used(false) + not.len() + 4 <= MAX_LEN);
            let short = long.is_none();
            let (list, n) = long.unwrap_or_else(|| attempt(true));
            let dropped = mods.split_off(n);
            let mut parts = c.conditions(short);
            let hide: Vec<&str> = [not, &list].into_iter().filter(|s| !s.is_empty()).collect();
            if !hide.is_empty() {
                parts.push(format!("!{}", hide.join("|")));
            }
            if parts.is_empty() {
                return Err("So wird nichts gefiltert. Stell mindestens einen Wert ein oder blende einen Mod aus.".into());
            }
            Ok(Built { regex: quoted(&parts), mods, dropped })
        }
        Kind::Tablets => {
            let m = c.mechanic().ok_or("Für diese Mechanik gibt es noch keine Daten.")?;
            let mut parts = vec![m.base_snippet()];
            if c.pro && c.tablet.uses > 0 {
                parts.push(format!("({}) uses", at_least(c.tablet.uses.min(USES), 2 * USES)));
            }
            if !c.pro && c.level() == 1 {
                return Ok(Built { regex: quoted(&parts), mods: Vec::new(), dropped: Vec::new() });
            }
            let rarity = TABLET.0[0].get(&m.rarity).cloned().unwrap_or_default();
            let show = |id: &str, s: &str| match c.tablet.rolls.get(&c.key(id)).filter(|_| c.pro) {
                Some(min) => mods.iter().find(|m| m.id == id).map_or(s.to_string(), |m| rolled(m, s, *min)),
                None => s.to_string(),
            };
            let between = if c.pro && c.tablet.all { "\" \"" } else { "|" };
            let used = if c.pro { quoted(&parts).len() } else { quoted(&[parts[0].clone(), rarity.clone()]).len() };
            let (list, n) = TABLET.join(&ids, MAX_LEN - used - " \"\"".len(), between, &show);
            let dropped = mods.split_off(n);
            if !list.is_empty() {
                parts.push(list);
            } else if !c.pro {
                return Err("Kein Mod mehr übrig, nach dem gesucht werden kann: Wähle eine lockerere Stufe oder hake unter „Einzelne Mods“ einen an.".into());
            }
            if !c.pro && c.level() == 5 {
                parts.push(rarity);
            }
            Ok(Built { regex: quoted(&parts), mods, dropped })
        }
    }
}

/// The other way round: lights up the waystones with one of the hidden mods, to take them out of the
/// stash. With it how many of 100 random waystones with 6 mods that are.
pub fn bad(c: &Choice) -> Option<(String, f64)> {
    let mods = c.selected();
    let ids: Vec<&str> = mods.iter().map(|m| m.id.as_str()).collect();
    let (list, _) = WAYSTONE.join(&ids, MAX_LEN - 2, "|", &|_, s| s.to_string());
    (c.kind == Kind::Waystones && !list.is_empty()).then(|| (format!("\"{list}\""), 100.0 - allowed(c, [0; 5])))
}

/// Mods a full waystone has: every one from the second on costs a revive, with 6 none is left.
pub fn full(c: &Choice) -> usize {
    6 - c.revives().unwrap_or(0).min(5) as usize
}

/// How many of 100 random full waystones with a high enough tier the choice leaves over. All mods are
/// equally common; at most three are prefixes and three suffixes.
pub fn share(c: &Choice) -> f64 {
    allowed(c, c.minimum().all())
}

/// What `n` of the mods give together, for every set without a hidden one; and how many sets there are.
fn sets(c: &Choice, prefix: bool, n: usize) -> (Vec<[u32; 5]>, f64) {
    let all: Vec<&Mod> = DATA.waystones.mods.iter().filter(|m| m.prefix == prefix).collect();
    let allowed: Vec<[u32; 5]> = all.iter().filter(|m| !c.is_active(m)).map(|m| m.gives.all()).collect();
    let mut out = vec![([0u32; 5], 0)];
    for _ in 0..n {
        out = out.iter().flat_map(|(sum, from)| (*from..allowed.len()).map(|i| (std::array::from_fn(|v| sum[v] + allowed[i][v]), i + 1))).collect();
    }
    let count = (0..n).fold(1.0, |k, i| k * (all.len() - i) as f64 / (i + 1) as f64);
    (out.into_iter().map(|(sum, _)| sum).collect(), count)
}

/// Every waystone with as many mods as possible: calls `f` with its values, returns how many there are
/// including those with hidden mods.
fn every_stone(c: &Choice, mut f: impl FnMut([u32; 5])) -> f64 {
    let n = full(c);
    let mut total = 0.0;
    for p in n.saturating_sub(3)..=n.min(3) {
        let ((pre, pre_all), (suf, suf_all)) = (sets(c, true, p), sets(c, false, n - p));
        total += pre_all * suf_all;
        for a in &pre {
            for b in &suf {
                f(std::array::from_fn(|v| a[v] + b[v]));
            }
        }
    }
    total
}

/// The same as `share` for these minimums and the hidden mods only.
fn allowed(c: &Choice, min: [u32; 5]) -> f64 {
    let mut hits = 0usize;
    let total = every_stone(c, |v| hits += (0..5).all(|i| v[i] >= min[i]) as usize);
    100.0 * hits as f64 / total
}

/// How high each minimum can go so that at least one waystone is left, with the others as they are.
pub fn limits(c: &Choice) -> [u32; 5] {
    let min = c.minimum().all();
    let mut best = [0; 5];
    every_stone(c, |v| {
        let mut missed = (0..5).filter(|i| v[*i] < min[*i]);
        match (missed.next(), missed.next()) {
            (None, _) => (0..5).for_each(|i| best[i] = best[i].max(v[i])),
            // only this one stands in the way
            (Some(i), None) => best[i] = best[i].max(v[i]),
            _ => {}
        }
    });
    best
}

/// Lowers minimums that no waystone can reach together any more, e.g. after hiding more mods.
pub fn make_possible(c: &mut Choice) {
    if !c.pro || c.kind != Kind::Waystones {
        return;
    }
    let mut stones = Vec::new();
    every_stone(c, |v| stones.push(v));
    for i in 0..5 {
        let most = stones.iter().map(|v| v[i]).max().unwrap_or(0);
        let min = c.stone.min.all()[i].min(most);
        c.stone.min.set(i, min);
        stones.retain(|v| v[i] >= min);
    }
}

// ------------------------------------------------------------------ build

/// Picture of the build's main skill.
pub fn skill_icon(name: &str) -> Option<String> {
    DATA.gems.icons.get(name).map(|p| format!("https://repoe-fork.github.io/poe2/Art/2DArt/SkillIcons/{p}.webp"))
}

/// A switch that fits the player's build.
pub struct Hint {
    pub switch: &'static str,
    pub why: String,
}

/// What the character (from a Path of Building code) is sensitive to. Cooldowns, standing still and low
/// damage cannot be told from it.
pub fn hints(b: &crate::builds::Build) -> Vec<Hint> {
    let stat = |k: &str| b.stat(k).unwrap_or(0.0);
    let mut out = Vec::new();
    let mut add = |switch, why| out.push(Hint { switch, why });
    let elements = [("Feuer", "FireResist"), ("Kälte", "ColdResist"), ("Blitz", "LightningResist")];
    if b.stat("FireResist").is_some() {
        // the part above the cap is what a curse or a mod can take away unnoticed
        let (name, spare) = elements.map(|(n, k)| (n, stat(&format!("{k}OverCap")))).into_iter().min_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
        if let Some((n, k)) = elements.into_iter().find(|(_, k)| stat(k) < 75.0) {
            add("low-res", format!("{n}-Resistenz nur {:.0} %", stat(k)));
        } else if spare < 15.0 {
            add("low-res", format!("nur {spare:.0} % Puffer bei {name}"));
        }
    }
    // Chaos Inoculation: one life, no chaos damage
    let immune = b.stat("Life").is_some_and(|l| l <= 1.0);
    if let Some(r) = b.stat("ChaosResist").filter(|r| *r < 40.0 && !immune) {
        add("low-chaos", format!("{r:.0} % Chaos-Resistenz"));
    }
    if stat("EnergyShield") > stat("Life") {
        add("energy-shield", "mehr Energy Shield als Leben".into());
    }
    if stat("CritChance") >= 25.0 {
        add("crit", format!("{:.0} % Crit-Chance", stat("CritChance")));
    }
    if let Some(h) = b.stat("HitChance").filter(|h| *h > 0.0 && *h < 90.0) {
        add("attacks", format!("nur {h:.0} % Trefferchance"));
    }
    let total = stat("CombinedDPS").max(stat("TotalDPS"));
    if total > 0.0 && stat("IgniteDPS") + stat("PoisonDPS") > total * 0.25 {
        add("ailments", "viel Schaden durch Ignite oder Poison".into());
    }
    let gems = &DATA.gems;
    if let Some(main) = b.main_skill() {
        if gems.elemental.iter().any(|g| g == main) {
            add("elemental", format!("vermutlich, wegen {main}"));
        } else if gems.physical.iter().any(|g| g == main) {
            add("physical", format!("vermutlich, wegen {main}"));
        }
    }
    let curse = b.skills.iter().flat_map(|s| &s.gems).find(|g| gems.curses.contains(&g.name));
    if let Some(g) = curse {
        add("curses", format!("du benutzt {}", g.name));
    }
    out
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

    #[test]
    fn bases_are_unique() {
        for m in DATA.tablets.mechanics.values().filter(|m| m.base.contains(' ')) {
            let s = m.base_snippet();
            for o in DATA.tablets.other.iter().chain(DATA.tablets.mods.iter().flat_map(|m| m.text.iter().chain([&m.name]))) {
                assert_eq!(has(o, &s), *o == m.base, "'{s}' in {o}");
            }
        }
    }

    /// Is the snippet in one of the lines? (without the slow regex)
    fn has(text: &str, snippet: &str) -> bool {
        text.to_lowercase().lines().any(|l| snippet.strip_prefix('^').map_or(l.contains(snippet), |s| l.starts_with(s)))
    }

    /// Every mod with the ones that do the same.
    static TWINS: LazyLock<HashMap<&'static str, Vec<&'static str>>> = LazyLock::new(|| {
        let same = |mods: &'static [Mod]| {
            let of = |m: &'static Mod| (m.id.as_str(), mods.iter().filter(|x| x.id == m.id || twins(&x.text[0], &m.text[0])).map(|x| x.id.as_str()).collect());
            mods.iter().map(of).collect::<Vec<_>>()
        };
        same(&DATA.waystones.mods).into_iter().chain(same(&DATA.tablets.mods)).collect()
    });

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

    /// One of the 8 combinations.
    fn hide(bits: usize) -> Hide {
        Hide { annoying: bits & 1 > 0, deaths: bits & 2 > 0, tough: bits & 4 > 0 }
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
        for g in &DATA.waystones.groups {
            check(&g.id, &g.reason);
            assert!(!g.mods.is_empty() && g.mods.iter().all(|m| DATA.waystones.mods.iter().any(|x| x.id == *m)));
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
                assert!(r.rating != Rating::Top || r.reason.sources.len() >= 2, "{name}: top needs two sources: {id}");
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
            assert!(list.len() <= b.mods.len());
            // snippet by snippet: finds the mod, and nothing else that can be on these items
            let possible: BTreeSet<&str> = c.possible().map(|m| m.id.as_str()).collect();
            let found: BTreeSet<&str> = list.iter().flat_map(|s| &FOUND[*s]).filter(|i| possible.contains(*i)).copied().collect();
            let wanted: BTreeSet<&str> = b.mods.iter().map(|m| m.id.as_str()).collect();
            assert!(wanted.is_subset(&found), "{}", b.regex);
            assert!(found.iter().all(|i| wanted.iter().any(|w| TWINS[w].contains(i))), "{found:?} {}", b.regex);
            assert!(b.mods.iter().chain(&b.dropped).all(|m| c.is_active(m)));
            let ids: Vec<&str> = b.mods.iter().map(|m| m.id.as_str()).collect();
            if let Some((strict, s)) = &stricter {
                match c.kind {
                    // the stricter level hides at least the same
                    Kind::Waystones => {
                        assert!(ids.iter().all(|i| strict.contains(i)), "level {level}: {ids:?} / {strict:?}");
                        assert!(c.tier() <= s.tier() && c.minimum().all().iter().zip(s.minimum().all()).all(|(a, b)| *a <= b));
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
            // all combinations of both would take too long
            c.hide = hide(bits ^ bits >> 3);
            c.switches = DATA.waystones.switches.iter().enumerate().filter(|(i, _)| bits >> i & 1 == 1).map(|(_, s)| c.switch_key(&s.id)).collect();
            check(&c);
        }
        for (name, m) in &DATA.tablets.mechanics {
            for bits in 0..1usize << m.switches.len() {
                let mut c = tablet(name, 1);
                c.switches = m.switches.iter().enumerate().filter(|(i, _)| bits >> i & 1 == 1).map(|(_, s)| c.switch_key(&s.id)).collect();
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
        c.goal = rng.pick(&DATA.waystones.goals).id.clone();
        c.min_revives = [None, Some(Revives::Any), Some(Revives::None), Some(Revives::AtLeast(1 + rng.below(5) as u8))][rng.below(4)];
        c.switches = c.switches().iter().filter(|_| rng.below(4) == 0).map(|s| c.switch_key(&s.id)).collect();
        c.hide = hide(rng.below(8));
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
                for (name, ..) in VALUES {
                    let v = rng.below(130);
                    if v > 0 {
                        t += &format!("{name}: +{v}%\n");
                    }
                }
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
        let has = |m: &&Mod| mods.iter().any(|x| TWINS[m.id.as_str()].contains(&x.id.as_str()));
        match c.kind {
            Kind::Waystones => {
                number(text, "Waystone (Tier").unwrap() >= c.tier() as u32
                    && VALUES.iter().zip(c.minimum().all()).all(|((name, ..), min)| number(text, &format!("{name}:")).unwrap_or(0) >= min)
                    && c.revives().map_or(true, |r| if r == 0 { number(text, "Revives") == Some(0) } else { number(text, "Revives") >= Some(r as u32) })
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
                let Ok(b) = build(&Choice { min_tier: Some(min), goal: "rarity".into(), ..waystone(level) }) else { continue };
                let s = Search::new(&b.regex);
                for tier in 1..=16 {
                    for rarity in [0, 5, 24, 25, 39, 40, 99, 100, 115, 250] {
                        for revives in 0..=5 {
                            let t = format!("Waystone (Tier {tier})\nRevives Available: {revives}\nItem Rarity: +{rarity}%\nMonster Rarity: +99%");
                            let want = tier >= min as u32 && (level < 3 || rarity >= [25, 30, 40][level as usize - 3]) && (level < 5 || revives == 0);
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
        c.switches.insert(c.switch_key("cooldowns"));
        assert!(!finds(&c, stone));
        let deadly = stone.replace("22% more Monster Life", "-7% maximum Player Resistances");
        let mut c = waystone(1);
        assert!(finds(&c, &deadly));
        c.hide.deaths = true;
        assert!(!finds(&c, &deadly));
        assert!(!finds(&waystone(1), &stone.replace("22% more Monster Life", "Players are periodically Cursed with Temporal Chains")));
        let tab = "Transcendental Apex\nAbyss Tablet\nRarity: Rare\nAdds Abysses to a Map\n9 uses remaining\n3 additional Rare Monsters are spawned from Abysses in Map\n29% increased Gold found in Map";
        assert!((1..=4).all(|l| finds(&tablet("abyss", l), tab)) && !finds(&tablet("abyss", 5), tab));
        assert!(!finds(&tablet("abyss", 1), &tab.replace("Abyss Tablet", "Breach Tablet")));
    }

    #[test]
    fn ticks_by_hand() {
        let mut c = waystone(4);
        c.hide.deaths = true;
        let m = |id: &str| DATA.waystones.mods.iter().find(|m| m.id == id).unwrap();
        c.toggle(m("penetrating"));
        assert!(!c.is_active(m("penetrating")) && c.adjusted());
        c.toggle(m("penetrating"));
        assert!(c.is_active(m("penetrating")) && c.mods.is_empty());
        c.toggle(m("tough"));
        c.set_level(1);
        assert!(c.is_active(m("tough")));
        // other lists are not touched
        c.mods.insert("abyss/brimming".into(), false);
        c.reset();
        assert!(!c.adjusted() && c.mods.len() == 1);
    }

    #[test]
    fn at_least_matches_exactly() {
        for max in [12, 40, 99, 150, 999] {
            for min in 1..=max.min(260) {
                let r = Regex::new(&format!("^x: .*({})%", at_least(min, max))).unwrap();
                for v in 0..=max {
                    assert_eq!(r.is_match(&format!("x: +{v}%")), v >= min, "{} for {v}", r.as_str());
                }
            }
        }
        assert_eq!([at_least(25, 999), at_least(40, 999), at_least(28, 35)], ["2[5-9]|[3-9].|\\d..", "[4-9].|\\d..", "2[89]|[3-9]."]);
    }

    /// Every roll of every tablet mod against every minimum.
    #[test]
    fn rolls_of_tablets() {
        for m in &DATA.tablets.mods {
            let Some((lo, hi)) = m.roll() else { continue };
            for size in &TABLET.0 {
                let Some(s) = size.get(&m.id) else { continue };
                for min in lo..=hi {
                    let search = Search::new(&format!("\"{}\"", rolled(m, s, min)));
                    let line = m.text.iter().find(|l| l.contains('(')).unwrap();
                    let range = Regex::new(r"\(\d+-\d+\)").unwrap();
                    for v in lo..=hi {
                        let t = range.replace(line, v.to_string());
                        assert_eq!(search.finds(&t), v >= min, "{min}: {} in {t}", rolled(m, s, min));
                    }
                }
            }
        }
    }

    #[test]
    fn pro_waystones() {
        let mut rng = Rng(5);
        for round in 0..400 {
            let mut c = Choice { pro: true, ..Default::default() };
            c.stone.tier = 1 + rng.below(16) as u8;
            for (i, (_, max, _)) in VALUES.iter().enumerate() {
                if rng.below(2) == 0 || round < 20 {
                    c.stone.min.set(i, rng.below(*max as usize + 1) as u32);
                }
            }
            c.stone.revives = [None, Some(rng.below(6) as u8)][rng.below(2)];
            c.stone.corrupted = [None, Some(true), Some(false)][rng.below(3)];
            let many = 1 + rng.below(6);
            c.mods = c.possible().filter_map(|m| (rng.below(many) == 0).then(|| (c.key(&m.id), rng.below(3) > 0))).collect();
            let Ok(b) = build(&c) else { continue };
            assert!(b.regex.len() <= MAX_LEN, "{}", b.regex);
            assert_eq!(b.mods.len() + b.dropped.len(), c.selected().len());
            let search = Search::new(&b.regex);
            for _ in 0..60 {
                let all = &DATA.waystones.mods;
                let mods: BTreeSet<usize> = (0..rng.below(7)).map(|_| rng.below(all.len())).collect();
                let tier = 1 + rng.below(16) as u8;
                let revives = rng.below(6) as u8;
                let corrupted = rng.below(2) == 0;
                // near the limits most mistakes would show
                let v: [u32; 5] = std::array::from_fn(|i| (c.stone.min.all()[i] + rng.below(12) as u32).saturating_sub(4 * rng.below(2) as u32));
                let mut t = format!("Waystone (Tier {tier})\nRarity: Rare\nRevives Available: {revives}\n");
                VALUES.iter().zip(v).filter(|(_, v)| *v > 0).for_each(|((n, ..), v)| t += &format!("{n}: +{v}%\n"));
                mods.iter().for_each(|i| t += &format!("{}\n", text(&all[*i], false)));
                if corrupted {
                    t += "Corrupted";
                }
                let want = tier >= c.stone.tier
                    && v.iter().zip(c.stone.min.all()).all(|(v, min)| *v >= min)
                    && c.stone.revives.map_or(true, |r| if r == 0 { revives == 0 } else { revives >= r })
                    && c.stone.corrupted.map_or(true, |x| x == corrupted)
                    && !mods.iter().any(|i| b.mods.iter().any(|m| m.id == all[*i].id));
                assert_eq!(search.finds(&t), want, "{}\n{t}", b.regex);
            }
        }
    }

    #[test]
    fn pro_tablets() {
        let mut rng = Rng(11);
        for _ in 0..300 {
            let mechanics: Vec<&String> = DATA.tablets.mechanics.keys().collect();
            let mut c = Choice { pro: true, ..tablet(rng.pick(&mechanics), 3) };
            c.tablet.all = rng.below(2) == 0;
            c.tablet.uses = [0, 1 + rng.below(10) as u32][rng.below(2)];
            let many = 1 + rng.below(9);
            c.mods = c.possible().map(|m| (c.key(&m.id), rng.below(many) == 0)).collect();
            let rolls = c.possible().filter_map(|m| m.roll().map(|(lo, hi)| (c.key(&m.id), lo + rng.below((hi - lo + 1) as usize) as u32))).collect();
            c.tablet.rolls = rolls;
            let b = build(&c).unwrap();
            assert!(b.regex.len() <= MAX_LEN, "{}", b.regex);
            let search = Search::new(&b.regex);
            let pool: Vec<&Mod> = c.possible().collect();
            for _ in 0..60 {
                let mut mods: Vec<(&Mod, Option<u32>)> = Vec::new();
                for _ in 0..rng.below(5) {
                    let m = *rng.pick(&pool);
                    if !mods.iter().any(|x| x.0.id == m.id) {
                        mods.push((m, m.roll().map(|(lo, hi)| lo + rng.below((hi - lo + 1) as usize) as u32)));
                    }
                }
                let uses = 1 + rng.below(20) as u32;
                let mut t = format!("{}\nRarity: Rare\nAdds Vaal Beacons to a Map\n{uses} uses remaining\n", c.mechanic().unwrap().base);
                let range = Regex::new(r"\(\d+-\d+\)").unwrap();
                mods.iter().for_each(|(m, v)| t += &format!("{}\n", range.replace(&m.text[0], v.unwrap_or(0).to_string())));
                // a twin without a number of its own counts as 1
                let fits = |m: &&Mod| mods.iter().any(|(x, v)| TWINS[m.id.as_str()].contains(&x.id.as_str()) && c.tablet.rolls.get(&c.key(&m.id)).map_or(true, |min| v.unwrap_or(1) >= *min));
                let want = uses >= c.tablet.uses && (b.mods.is_empty() || if c.tablet.all { b.mods.iter().all(fits) } else { b.mods.iter().any(fits) });
                assert_eq!(search.finds(&t), want, "{}\n{t}", b.regex);
            }
        }
    }

    #[test]
    fn share_of_random_waystones() {
        // 2 of 18 suffixes hidden: 16*15*14 / (18*17*16)
        let annoying = share(&waystone(1));
        assert!((annoying - 100.0 * 3360.0 / 4896.0).abs() < 0.01, "{annoying}");
        assert!(LEVELS.map(|l| share(&waystone(l))).collect::<Vec<_>>().windows(2).all(|w| w[0] >= w[1]));
        let mut c = Choice { pro: true, ..waystone(1) };
        assert!((share(&c) - annoying).abs() < 0.01);
        // nothing gives more than 130 with six mods
        c.stone.min.drop = 131;
        assert_eq!(share(&c), 0.0);
    }

    #[test]
    fn bad_waystones_to_take_out() {
        let mut c = waystone(5);
        for i in 0..8 {
            c.hide = hide(i);
            let Some((regex, share)) = bad(&c) else {
                assert_eq!(i, 0);
                continue;
            };
            let s = Search::new(&regex);
            for m in &DATA.waystones.mods {
                let t = format!("Cursed Route\nWaystone (Tier 15)\nItem Rarity: +30%\n{}\nCorrupted", text(m, true));
                assert_eq!(s.finds(&t), c.is_active(m), "{}", m.id);
            }
            assert!(share > 0.0 && share < 100.0);
        }
        // only the annoying ones: 16*15*14 of 18*17*16 sets of suffixes have none of the two
        assert!((bad(&waystone(5)).unwrap().1 - 100.0 * (1.0 - 3360.0 / 4896.0)).abs() < 0.01);
    }

    /// Whatever the revives: every goal leaves something over, and more mods never ask for less.
    #[test]
    fn revives_by_hand() {
        for g in &DATA.waystones.goals {
            for level in LEVELS {
                let mut last = [u32::MAX; 5];
                for n in 0..=5 {
                    let c = Choice { goal: g.id.clone(), min_revives: Some(if n == 0 { Revives::None } else { Revives::AtLeast(n) }), ..waystone(level) };
                    assert_eq!((c.revives(), full(&c)), (Some(n), 6 - n as usize));
                    assert!(share(&c) > 0.0, "{} level {level}, {n} revives: {:?}", g.id, c.minimum());
                    let min = c.minimum().all();
                    assert!(min.iter().zip(last).all(|(a, b)| *a <= b));
                    last = min;
                    let t = |r: u8| format!("Waystone (Tier 16)\nRevives Available: {r}\nItem Rarity: +99%\nPack Size: +99%\nMonster Rarity: +99%\nWaystone Drop Chance: +199%");
                    let s = Search::new(&build(&c).unwrap().regex);
                    (0..=5).for_each(|r| assert_eq!(s.finds(&t(r)), if n == 0 { r == 0 } else { r >= n }, "{n} {r}"));
                }
            }
        }
        // automatic: only the best ones need 0 revives
        assert_eq!(LEVELS.map(|l| waystone(l).revives()).collect::<Vec<_>>(), [None, None, None, None, Some(0)]);
        let any = Choice { min_revives: Some(Revives::Any), ..waystone(5) };
        assert_eq!((any.revives(), any.minimum()), (None, waystone(5).minimum()));
    }

    #[test]
    fn sliders_end_where_something_is_left() {
        let mut rng = Rng(21);
        for round in 0..40 {
            let mut c = Choice { pro: true, ..waystone(3) };
            c.hide = hide(rng.below(8));
            c.stone.revives = [None, Some(0), Some(1), Some(2), Some(4)][round % 5];
            for (i, (_, max, _)) in VALUES.iter().enumerate() {
                if rng.below(3) == 0 {
                    c.stone.min.set(i, rng.below(*max as usize) as u32);
                }
            }
            make_possible(&mut c);
            assert!(share(&c) > 0.0, "{:?}", c.stone);
            let before = c.clone();
            make_possible(&mut c);
            assert_eq!(c, before, "possible choices stay as they are");
            // all the way to the right something is left, one more and nothing is
            for (i, most) in limits(&c).into_iter().enumerate() {
                assert!(most >= c.stone.min.all()[i]);
                let mut far = c.clone();
                far.stone.min.set(i, most);
                assert!(share(&far) > 0.0);
                far.stone.min.set(i, most + 1);
                assert_eq!(share(&far), 0.0);
            }
        }
        // six mods: nothing set, nothing hidden
        let mut c = Choice { pro: true, ..waystone(3) };
        c.hide = hide(0);
        assert_eq!(limits(&c), [87, 51, 103, 86, 130]);
    }

    /// Every goal leaves over about the same at each level, and never nothing.
    #[test]
    fn goals_are_equally_strict() {
        for g in &DATA.waystones.goals {
            assert!(!g.reason.why.is_empty() && !g.reason.sources.is_empty());
            let s = LEVELS.map(|l| share(&Choice { goal: g.id.clone(), ..waystone(l) })).collect::<Vec<_>>();
            println!("{} {s:.0?}", g.id);
            assert!((35.0..52.0).contains(&s[2]) && (22.0..36.0).contains(&s[3]) && (12.0..22.0).contains(&s[4]), "{} {s:?}", g.id);
            // all levels together still fit with everything hidden
            let mut c = Choice { goal: g.id.clone(), ..waystone(5) };
            c.hide = hide(7);
            assert!(build(&c).unwrap().dropped.is_empty());
        }
        // an unknown goal from another version
        assert_eq!(Choice { goal: "?".into(), ..waystone(5) }.minimum(), waystone(5).minimum());
    }

    #[test]
    fn dangerous_mods_stay_until_asked() {
        let active = |c: &Choice| DATA.waystones.mods.iter().filter(|m| c.is_active(m)).map(|m| m.danger).collect::<Vec<_>>();
        for pro in [false, true] {
            let mut c = Choice { pro, ..waystone(5) };
            assert!(active(&c).iter().all(|d| *d == Some(Danger::Annoying)) && !active(&c).is_empty());
            c.hide.deaths = true;
            assert_eq!(active(&c).len(), DATA.waystones.mods.iter().filter(|m| m.danger.is_some()).count());
            c.reset();
            assert_eq!(c.hide, Hide::default());
        }
        // a selection saved by an older version
        let old: Choice = serde_json::from_str(r#"{"kind":"Waystones","waystone_level":4,"switches":[]}"#).unwrap();
        assert!(old.hide.annoying && old.waystone_level == 4);
        // the strictest level has to leave something over
        assert!(share(&waystone(5)) > 10.0, "{}", share(&waystone(5)));
    }

    #[test]
    fn every_tablet_type_finds_only_its_own() {
        let bases: Vec<(&String, &Mechanic)> = DATA.tablets.mechanics.iter().collect();
        for (name, m) in &bases {
            let s = Search::new(&build(&tablet(name, 1)).unwrap().regex);
            for (_, x) in bases.iter().filter(|(n, _)| *n != "allgemein") {
                let t = format!("Void Abyss\n{}\nRarity: Rare\nMap contains an additional Abyss", x.base);
                assert_eq!(s.finds(&t), *name == "allgemein" || x.base == m.base, "{name}: {t}");
            }
        }
        assert_eq!(bases.len(), 9);
    }

    #[test]
    fn modes_do_not_mix() {
        let mut c = waystone(3);
        c.pro = true;
        assert!(!c.adjusted());
        let m = DATA.waystones.mods.iter().find(|m| m.id == "penetrating").unwrap();
        c.toggle(m);
        c.stone.min.drop = 80;
        assert!(c.adjusted() && c.is_active(m));
        c.pro = false;
        assert!(!c.adjusted() && !c.is_active(m));
        // the build counts in both
        c.switches.insert(c.switch_key("crit"));
        let crit = |c: &Choice| build(c).unwrap().mods.iter().any(|m| m.id == "obstruction");
        assert!(crit(&c));
        c.pro = true;
        assert!(crit(&c));
        c.reset();
        assert_eq!(c, Choice { pro: true, ..waystone(3) });
    }

    #[test]
    fn hints_from_a_build() {
        let xml = |stats: &[(&str, f64)], gem: &str| {
            let stats: String = stats.iter().map(|(k, v)| format!("<PlayerStat stat=\"{k}\" value=\"{v}\"/>")).collect();
            format!("<PathOfBuilding2><Build className=\"Duelist\" level=\"90\" mainSocketGroup=\"1\">{stats}</Build><Skills activeSkillSet=\"1\"><SkillSet id=\"1\"><Skill enabled=\"true\"><Gem nameSpec=\"{gem}\" level=\"20\" enabled=\"true\"/></Skill></SkillSet></Skills></PathOfBuilding2>")
        };
        let found = |stats: &[(&str, f64)], gem: &str| hints(&crate::builds::parse(&xml(stats, gem)).unwrap()).iter().map(|h| h.switch).collect::<Vec<_>>();
        let res = |cold: f64| [("FireResist", 75.0), ("FireResistOverCap", 30.0), ("ColdResist", 75.0), ("ColdResistOverCap", cold), ("LightningResist", 75.0), ("LightningResistOverCap", 30.0), ("Life", 2500.0), ("ChaosResist", 60.0), ("CritChance", 5.0), ("HitChance", 99.0)];
        assert_eq!(found(&res(11.0), "Eviscerate"), ["low-res", "physical"]);
        assert_eq!(found(&res(20.0), "Despair"), ["curses"]);
        let chaos_immune = [("Life", 1.0), ("EnergyShield", 9000.0), ("ChaosResist", 0.0), ("CritChance", 60.0), ("TotalDPS", 100.0), ("IgniteDPS", 50.0), ("HitChance", 80.0)];
        assert_eq!(found(&chaos_immune, "Arc"), ["energy-shield", "crit", "attacks", "ailments", "elemental"]);
        let ids: Vec<&str> = DATA.waystones.switches.iter().map(|s| s.id.as_str()).collect();
        for id in ["low-res", "low-chaos", "energy-shield", "crit", "attacks", "ailments", "elemental", "physical", "curses"] {
            assert!(ids.contains(&id), "{id}");
        }
    }

    /// However much is ticked: what had to be left out is reported.
    #[test]
    fn reports_what_did_not_fit() {
        let c = Choice::default();
        let ids: Vec<&str> = DATA.waystones.mods.iter().map(|m| m.id.as_str()).collect();
        let join = |room| WAYSTONE.join(&ids, room, "|", &|_, s| s.to_string());
        assert_eq!(join(MAX_LEN).1, ids.len());
        let (list, n) = join(50);
        assert!(list.len() <= 50 && n > 3 && n < ids.len() && list.split('|').count() == n);
        assert!(build(&c).unwrap().dropped.is_empty());
    }

    /// cargo test show_regex -- --ignored --nocapture
    #[test]
    #[ignore]
    fn show_regex() {
        let tablets = DATA.tablets.mechanics.keys().flat_map(|k| LEVELS.map(|l| tablet(k, l)));
        for c in LEVELS.map(waystone).chain(tablets) {
            let b = build(&c).unwrap();
            println!("{:?} {} {} ({:3}) {}", c.kind, if c.kind == Kind::Tablets { &c.mechanic } else { "" }, c.level(), b.regex.len(), b.regex);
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
            if kind == Kind::Waystones && !mods.is_empty() {
                for (v, (name, ..)) in VALUES.iter().enumerate() {
                    // mods with two lines are found twice
                    let ids: BTreeMap<&str, u32> = mods.iter().map(|m| (m.id.as_str(), m.gives.all()[v])).collect();
                    assert_eq!(number(&i.text, &format!("{name}:")).unwrap_or(0), ids.values().sum::<u32>(), "{name}\n{}", i.text);
                }
            }
            for l in LEVELS {
                let own = if i.base == "Breach Tablet" { "breach" } else { "abyss" };
                let c = if kind == Kind::Waystones { waystone(l) } else { tablet(own, l) };
                let b = build(&c).unwrap();
                let want = expected(&c, &b, &mods, &i.text);
                assert_eq!(Search::new(&b.regex).finds(&i.text), want, "{}\n{}", b.regex, i.text);
                *hits.entry(format!("{kind:?} {l}")).or_default() += want as usize;
            }
        }
        println!("{} items, found per level: {hits:#?}\nlines without a known mod: {unknown:#?}", items.len());
    }
}
