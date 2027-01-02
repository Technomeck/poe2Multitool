//! Parser for the item text PoE2 puts into the clipboard (Ctrl+C / Ctrl+Alt+C).

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rarity {
    Normal,
    Magic,
    Rare,
    Unique,
    Currency,
    Gem,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModKind {
    Explicit,
    Implicit,
    Rune,
    Enchant,
    Desecrated,
    Fractured,
    Crafted,
    /// "Grants Skill: Level 19 Frostflame"
    Skill,
}

impl ModKind {
    /// Group of the trade site's stat list.
    pub fn trade_prefix(self) -> &'static str {
        match self {
            ModKind::Explicit => "explicit",
            ModKind::Implicit => "implicit",
            // the ids in it still begin with "rune."
            ModKind::Rune => "augment",
            ModKind::Enchant => "enchant",
            ModKind::Desecrated => "desecrated",
            ModKind::Fractured => "fractured",
            ModKind::Crafted => "explicit",
            ModKind::Skill => "skill",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Mod {
    /// Text without roll ranges and without "(implicit)" etc.
    pub text: String,
    /// Text as shown in game, with roll ranges ("+42(40-49) to maximum Life")
    pub display: String,
    pub kind: ModKind,
    pub values: Vec<f64>,
    /// From the advanced description: "(Tier: 3)"
    pub tier: Option<u32>,
    /// "Prefix" / "Suffix" from the advanced description
    pub affix: Option<&'static str>,
}

#[derive(Clone, Debug)]
pub struct Item {
    pub class: String,
    pub rarity: Rarity,
    pub name: String,
    pub base: String,
    pub item_level: Option<u32>,
    pub gem_level: Option<u32>,
    pub quality: Option<u32>,
    pub stack: Option<(u32, u32)>,
    pub corrupted: bool,
    pub unidentified: bool,
    pub mods: Vec<Mod>,
    pub props: Props,
}

/// Weapon/armour properties as shown on the item (already including quality).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Props {
    pub phys: Option<(f64, f64)>,
    pub ele: Vec<(f64, f64)>,
    pub chaos: Option<(f64, f64)>,
    pub crit: Option<f64>,
    pub aps: Option<f64>,
    pub reload: Option<f64>,
    pub armour: Option<f64>,
    pub evasion: Option<f64>,
    pub es: Option<f64>,
    pub ward: Option<f64>,
    pub block: Option<f64>,
    pub spirit: Option<f64>,
    pub sockets: u32,
}

fn avg(r: (f64, f64)) -> f64 {
    (r.0 + r.1) / 2.0
}

impl Props {
    pub fn is_weapon(&self) -> bool {
        self.aps.is_some() && (self.phys.is_some() || !self.ele.is_empty() || self.chaos.is_some())
    }
    pub fn pdps(&self) -> f64 {
        self.phys.map_or(0.0, avg) * self.aps.unwrap_or(0.0)
    }
    pub fn edps(&self) -> f64 {
        self.ele.iter().map(|r| avg(*r)).sum::<f64>() * self.aps.unwrap_or(0.0)
    }
    pub fn cdps(&self) -> f64 {
        self.chaos.map_or(0.0, avg) * self.aps.unwrap_or(0.0)
    }
    pub fn dps(&self) -> f64 {
        self.pdps() + self.edps() + self.cdps()
    }
}

/// "41-77 (augmented), 4-68" -> [(41,77), (4,68)]
fn ranges(s: &str) -> Vec<(f64, f64)> {
    let n = numbers(&s.replace('-', " - "));
    // numbers() drops the '-', so values come in pairs
    n.chunks_exact(2).map(|c| (c[0], c[1])).collect()
}

/// Parses one property line; returns true if it was a property.
fn parse_prop(line: &str, p: &mut Props) -> bool {
    let num = |s: &str| first_number(s);
    if let Some(v) = line.strip_prefix("Physical Damage: ") {
        p.phys = ranges(v).first().copied();
    } else if let Some(v) = line
        .strip_prefix("Elemental Damage: ")
        .or_else(|| line.strip_prefix("Fire Damage: "))
        .or_else(|| line.strip_prefix("Cold Damage: "))
        .or_else(|| line.strip_prefix("Lightning Damage: "))
    {
        p.ele.extend(ranges(v));
    } else if let Some(v) = line.strip_prefix("Chaos Damage: ") {
        p.chaos = ranges(v).first().copied();
    } else if let Some(v) = line.strip_prefix("Critical Hit Chance: ") {
        p.crit = num(v);
    } else if let Some(v) = line.strip_prefix("Attacks per Second: ") {
        p.aps = num(v);
    } else if let Some(v) = line.strip_prefix("Reload Time: ") {
        p.reload = num(v);
    } else if let Some(v) = line.strip_prefix("Armour: ") {
        p.armour = num(v);
    } else if let Some(v) = line.strip_prefix("Evasion Rating: ") {
        p.evasion = num(v);
    } else if let Some(v) = line.strip_prefix("Energy Shield: ") {
        p.es = num(v);
    } else if let Some(v) = line.strip_prefix("Runic Ward: ") {
        p.ward = num(v);
    } else if let Some(v) = line.strip_prefix("Block chance: ") {
        p.block = num(v);
    } else if let Some(v) = line.strip_prefix("Spirit: ") {
        p.spirit = num(v);
    } else if let Some(v) = line.strip_prefix("Sockets: ") {
        p.sockets = v.split_whitespace().count() as u32;
    } else {
        return false;
    }
    true
}

impl Item {
    pub fn is_stackable(&self) -> bool {
        self.stack.is_some() || self.rarity == Rarity::Currency
    }
}

const SEP: &str = "--------";

pub fn parse(text: &str) -> Option<Item> {
    let text = text.replace("\r\n", "\n");
    let sections: Vec<Vec<&str>> = text
        .split(SEP)
        .map(|s| s.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>())
        .filter(|s: &Vec<&str>| !s.is_empty())
        .collect();
    let header = sections.first()?;

    let mut class = String::new();
    let mut rarity = Rarity::Other;
    let mut names: Vec<&str> = Vec::new();
    for line in header {
        if let Some(v) = line.strip_prefix("Item Class: ") {
            class = v.to_string();
        } else if let Some(v) = line.strip_prefix("Rarity: ") {
            rarity = match v {
                "Normal" => Rarity::Normal,
                "Magic" => Rarity::Magic,
                "Rare" => Rarity::Rare,
                "Unique" => Rarity::Unique,
                "Currency" => Rarity::Currency,
                "Gem" => Rarity::Gem,
                _ => Rarity::Other,
            };
        } else {
            names.push(line);
        }
    }
    if names.is_empty() {
        return None;
    }
    // PoE2 copies have "Item Class:" as first line - reject random clipboard text
    if class.is_empty() && rarity == Rarity::Other {
        return None;
    }
    let (name, base) = match names.as_slice() {
        [n, b, ..] => (n.to_string(), b.to_string()),
        [n] => (n.to_string(), n.to_string()),
        [] => unreachable!(),
    };

    let mut item = Item {
        class,
        rarity,
        name,
        base,
        item_level: None,
        gem_level: None,
        quality: None,
        stack: None,
        corrupted: false,
        unidentified: false,
        mods: Vec::new(),
        props: Props::default(),
    };
    if item.class.contains("Gem") {
        item.rarity = Rarity::Gem;
    }

    for section in sections.iter().skip(1) {
        let mut pending_meta: Option<(Option<&'static str>, Option<u32>, bool)> = None;
        let mut section_is_mods = true;
        for line in section {
            if let Some(v) = line.strip_prefix("Item Level: ") {
                item.item_level = first_number(v).map(|n| n as u32);
                section_is_mods = false;
            } else if let Some(v) = line.strip_prefix("Stack Size: ") {
                let mut it = v.split('/').map(|p| p.trim().replace(['.', ','], "").parse::<u32>().ok());
                if let (Some(Some(a)), Some(Some(b))) = (it.next(), it.next()) {
                    item.stack = Some((a, b));
                }
                section_is_mods = false;
            } else if let Some(v) = line.strip_prefix("Quality: ") {
                item.quality = first_number(v).map(|n| n as u32);
                section_is_mods = false;
            } else if line.starts_with("Level: ") && item.rarity == Rarity::Gem {
                item.gem_level = first_number(line).map(|n| n as u32);
                section_is_mods = false;
            } else if *line == "Corrupted" {
                item.corrupted = true;
            } else if *line == "Unidentified" {
                item.unidentified = true;
            } else if parse_prop(line, &mut item.props) {
                section_is_mods = false;
            } else if line.starts_with('{') {
                pending_meta = Some(parse_mod_header(line));
            } else if is_meta_line(line) {
                section_is_mods = false;
            } else if section_is_mods && looks_like_mod(line) {
                let (display, mut kind) = strip_mod_suffix(line);
                if display.starts_with("Grants Skill: ") {
                    kind = ModKind::Skill;
                }
                let clean = strip_ranges(&display);
                // the header line ("{ Implicit Modifier }") is a header for the whole block
                let (affix, tier, implicit) = match &pending_meta {
                    Some((a, t, i)) if !*i => {
                        let m = (*a, *t, false);
                        pending_meta = None;
                        m
                    }
                    Some((a, t, i)) => (*a, *t, *i),
                    None => (None, None, false),
                };
                if implicit && kind == ModKind::Explicit {
                    kind = ModKind::Implicit;
                }
                item.mods.push(Mod { values: numbers(&clean), text: clean, display, kind, tier, affix });
            }
        }
    }
    Some(item)
}

fn is_meta_line(line: &str) -> bool {
    const META: &[&str] = &[
        "Requires",
        "Requirements",
        "Level:",
        "Str:",
        "Dex:",
        "Int:",
        "Sockets:",
        "Armour:",
        "Evasion Rating:",
        "Energy Shield:",
        "Physical Damage:",
        "Elemental Damage:",
        "Critical Hit Chance:",
        "Attacks per Second:",
        "Reload Time:",
        "Block chance:",
        "Spirit:",
        "Note:",
        "Waystone Tier:",
        "Charm Slots:",
        "Limited to:",
        "Radius:",
    ];
    META.iter().any(|m| line.starts_with(m)) || line.starts_with("Place into") || line.starts_with("Right click")
}

fn looks_like_mod(line: &str) -> bool {
    // flavour text and usage hints usually end with a period or are quoted; mods contain numbers or known words
    !line.starts_with('"') && line.len() < 160
}

fn parse_mod_header(line: &str) -> (Option<&'static str>, Option<u32>, bool) {
    let affix = if line.contains("Prefix Modifier") {
        Some("Prefix")
    } else if line.contains("Suffix Modifier") {
        Some("Suffix")
    } else {
        None
    };
    let tier = line.find("Tier: ").and_then(|i| first_number(&line[i + 6..])).map(|n| n as u32);
    (affix, tier, line.contains("Implicit Modifier"))
}

fn strip_mod_suffix(line: &str) -> (String, ModKind) {
    const SUFFIXES: &[(&str, ModKind)] = &[
        (" (implicit)", ModKind::Implicit),
        (" (rune)", ModKind::Rune),
        (" (enchant)", ModKind::Enchant),
        (" (desecrated)", ModKind::Desecrated),
        (" (fractured)", ModKind::Fractured),
        (" (crafted)", ModKind::Crafted),
        (" (augmented)", ModKind::Explicit),
    ];
    for (suf, kind) in SUFFIXES {
        if let Some(s) = line.strip_suffix(suf) {
            return (s.to_string(), *kind);
        }
    }
    (line.to_string(), ModKind::Explicit)
}

/// "+42(40-49) to maximum Life" -> "+42 to maximum Life"
pub fn strip_ranges(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'(' {
            if let Some(end) = s[i..].find(')') {
                let inner = &s[i + 1..i + end];
                if !inner.is_empty() && inner.chars().all(|c| c.is_ascii_digit() || matches!(c, '-' | '.' | '+' | ' ')) {
                    i += end + 1;
                    continue;
                }
            }
        }
        let ch = s[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

pub fn numbers(s: &str) -> Vec<f64> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for c in s.chars().chain(std::iter::once(' ')) {
        if c.is_ascii_digit() || (c == '.' && !cur.is_empty()) {
            cur.push(c);
        } else if !cur.is_empty() {
            if let Ok(v) = cur.trim_end_matches('.').parse() {
                out.push(v);
            }
            cur.clear();
        }
    }
    out
}

fn first_number(s: &str) -> Option<f64> {
    numbers(s).into_iter().next()
}

/// Replaces every number with '#' to match against trade/mod templates.
pub fn template(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_num = false;
    for c in s.chars() {
        if c.is_ascii_digit() || (in_num && c == '.') {
            if !in_num {
                out.push('#');
                in_num = true;
            }
        } else {
            in_num = false;
            out.push(c);
        }
    }
    out.replace("+#", "#").replace("-#", "#")
}

#[cfg(test)]
mod tests {
    use super::*;

    const RARE: &str = "Item Class: Rings
Rarity: Rare
Dusk Loop
Sapphire Ring
--------
Requires: Level 40
--------
Item Level: 75
--------
{ Implicit Modifier — Elemental, Cold, Resistance }
+12(10-15)% to Cold Resistance (implicit)
--------
{ Prefix Modifier \"Hale\" (Tier: 8) — Life }
+42(40-49) to maximum Life
{ Suffix Modifier \"of the Kaleidoscope\" (Tier: 3) — Elemental, Resistance }
+12(11-15)% to all Elemental Resistances
--------
Corrupted";

    #[test]
    fn parses_rare_ring() {
        let it = parse(RARE).unwrap();
        assert_eq!(it.rarity, Rarity::Rare);
        assert_eq!(it.name, "Dusk Loop");
        assert_eq!(it.base, "Sapphire Ring");
        assert_eq!(it.item_level, Some(75));
        assert!(it.corrupted);
        assert_eq!(it.mods.len(), 3);
        assert_eq!(it.mods[0].kind, ModKind::Implicit);
        assert_eq!(it.mods[1].text, "+42 to maximum Life");
        assert_eq!(it.mods[1].tier, Some(8));
        assert_eq!(it.mods[1].affix, Some("Prefix"));
        assert_eq!(template(&it.mods[2].text), "#% to all Elemental Resistances");
    }

    #[test]
    fn parses_currency() {
        let it = parse("Item Class: Stackable Currency\nRarity: Currency\nExalted Orb\n--------\nStack Size: 3/20\n--------\nAugments a magic item").unwrap();
        assert_eq!(it.name, "Exalted Orb");
        assert_eq!(it.stack, Some((3, 20)));
        assert!(it.is_stackable());
    }

    #[test]
    fn parses_weapon_props() {
        let t = "Item Class: Bows\nRarity: Rare\nGrim Thirst\nRecurve Bow\n--------\nQuality: +20% (augmented)\nPhysical Damage: 41-77 (augmented)\nLightning Damage: 4-68 (augmented)\nCritical Hit Chance: 5.00%\nAttacks per Second: 1.10\n--------\nSockets: S S\n--------\nItem Level: 79\n--------\n+30(25-35)% increased Physical Damage";
        let it = parse(t).unwrap();
        let p = &it.props;
        assert_eq!(p.phys, Some((41.0, 77.0)));
        assert_eq!(p.ele, vec![(4.0, 68.0)]);
        assert_eq!(p.aps, Some(1.1));
        assert_eq!(p.crit, Some(5.0));
        assert_eq!(p.sockets, 2);
        assert!(p.is_weapon());
        assert!((p.pdps() - 64.9).abs() < 0.01);
        assert!((p.dps() - 104.5).abs() < 0.01);
        assert_eq!(it.mods.len(), 1);
        assert_eq!(it.mods[0].display, "+30(25-35)% increased Physical Damage");
    }

    #[test]
    fn parses_armour_props() {
        let t = "Item Class: Gloves\nRarity: Unique\nMaligaro's Virtuosity\nFine Bracers\n--------\nEvasion Rating: 217 (augmented)\n--------\nSockets: S\n--------\nItem Level: 80\n--------\n72(60-80)% increased Evasion Rating\n--------\nCorrupted";
        let it = parse(t).unwrap();
        assert_eq!(it.props.evasion, Some(217.0));
        assert!(!it.props.is_weapon());
        assert_eq!(it.mods[0].text, "72% increased Evasion Rating");
    }

    #[test]
    fn implicit_from_header() {
        let t = "Item Class: Quarterstaves\nRarity: Rare\nDemon Branch\nAnima Quarterstaff\n--------\nPhysical Damage: 47-79\nLightning Damage: 4-106 (augmented)\nCritical Hit Chance: 11.40% (augmented)\nAttacks per Second: 1.30\n--------\nItem Level: 57\n--------\n{ Implicit Modifier }\n10(10-12)% increased Spirit\n--------\n{ Prefix Modifier \"Charged\" (Tier: 5) — Damage, Elemental, Lightning, Attack }\nAdds 4(1-6) to 106(85-112) Lightning Damage\n{ Suffix Modifier \"of Shaking\" (Tier: 6) }\n27(21-30)% increased Stun Buildup";
        let it = parse(t).unwrap();
        assert_eq!(it.mods[0].kind, ModKind::Implicit);
        assert_eq!(it.mods[1].kind, ModKind::Explicit);
        assert_eq!(it.mods[1].affix, Some("Prefix"));
        assert_eq!(it.mods[2].affix, Some("Suffix"));
        assert_eq!(it.mods[2].tier, Some(6));
    }

    #[test]
    fn skill_granted_by_a_unique() {
        let t = "Item Class: Gloves\nRarity: Unique\nBlueflame Bracers\nRunemastered Goldcast Cuffs\n--------\nQuality: +20% (augmented)\nArmour: 228 (augmented)\nEnergy Shield: 65 (augmented)\nRunic Ward: 44\n--------\nRequires: Level 55, 38 Str, 38 Int\n--------\nSockets: S\n--------\nItem Level: 81\n--------\n20% increased Magnitude of Damaging Ailments you inflict (rune)\n--------\nGrants Skill: Level 19 Frostflame\n--------\n{ Unique Modifier — Armour, Energy Shield }\n147(120-160)% increased Armour and Energy Shield\n{ Unique Modifier — Elemental, Cold, Resistance }\n+30(20-30)% to Cold Resistance\n--------\nThe secret was lost with its maker.";
        let it = parse(t).unwrap();
        let skill: Vec<&Mod> = it.mods.iter().filter(|m| m.kind == ModKind::Skill).collect();
        assert_eq!((skill.len(), skill[0].values.as_slice()), (1, &[19.0][..]));
        assert_eq!(template(&skill[0].text), "Grants Skill: Level # Frostflame");
        assert_eq!(it.mods[0].kind, ModKind::Rune);
        assert!(it.mods.iter().filter(|m| m.kind == ModKind::Explicit).count() >= 2);
    }

    #[test]
    fn rejects_random_text() {
        assert!(parse("hello world").is_none());
    }
}
