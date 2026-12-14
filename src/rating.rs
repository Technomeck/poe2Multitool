//! What an item is worth for the user's character: total damage ("Gesamtschaden") and survival.
//!
//! Both are models for comparing items, not the numbers of the game. The character is the one from the
//! character panel (life, energy shield, resistances), the weapon is the last one the user looked up, and
//! the main skill decides what a skill level is worth and which damage types count. Everything else the
//! character has (passives, other gear) is assumed with the `OTHER_*` values below.

use crate::item::{self, Item, ModKind};
use crate::settings::{Panel, SavedWeapon};
use crate::trade::ListingDetails;
use crate::upgrade;
use std::sync::LazyLock;

/// Increases from passives and other gear, in %: the same kinds of bonus on the item add up with them.
const OTHER_DAMAGE: f64 = 150.0;
const OTHER_SPEED: f64 = 30.0;
const OTHER_CRIT: f64 = 100.0;
const OTHER_CRIT_BONUS: f64 = 50.0;
const OTHER_DEFENCE: f64 = 50.0;
/// Added damage from rings, gloves, quiver as a share of the weapon's average hit.
const OTHER_FLAT: f64 = 0.15;
/// Damage per skill level without a chosen skill: median of all skills between gem level 15 and 25
/// (game data, Dec 2026). Minions are an estimate.
const ATTACK_GROWTH: f64 = 5.0;
const SPELL_GROWTH: f64 = 14.5;
const MINION_GROWTH: f64 = 8.0;
/// Average hit of a Greater Storm Rune ("Adds 1 to 30 Lightning Damage").
const RUNE_HIT: f64 = 15.5;
/// Typical hit of a spell around gem level 20, to weigh "Adds # to # Damage to Spells".
const SPELL_HIT: f64 = 300.0;
const SPELL_CRIT: f64 = 9.0;
/// 30 spirit carry about one more persistent buff.
const DAMAGE_PER_SPIRIT: f64 = 0.003;

const PHYS: usize = 0;
const FIRE: usize = 1;
const COLD: usize = 2;
const LIGHTNING: usize = 3;
const CHAOS: usize = 4;
const TYPES: [&str; 5] = ["physical", "fire", "cold", "lightning", "chaos"];

// ------------------------------------------------------------------ skills

#[derive(Debug)]
pub struct Skill {
    pub name: &'static str,
    pub attack: bool,
    /// "P"rojectile, "M"elee or "-"
    tag: &'static str,
    /// more damage per gem level, in %
    pub growth: f64,
    /// share of physical damage converted to `element`
    conversion: f64,
    element: Option<usize>,
    /// gem tags like "Bow" or "Mace/Primal"
    weapons: &'static str,
}

/// data/skills.tsv: made from the repoe-fork export of the game data.
static SKILLS: LazyLock<Vec<Skill>> = LazyLock::new(|| {
    include_str!("../data/skills.tsv")
        .lines()
        .filter_map(|l| {
            let c: Vec<&'static str> = l.split('\t').collect();
            let [name, kind, tag, growth, conversion, element, weapons] = c[..] else { return None };
            Some(Skill {
                name,
                attack: kind == "A",
                tag,
                growth: growth.parse().ok()?,
                conversion: conversion.parse::<f64>().ok()? / 100.0,
                element: TYPES.iter().position(|t| *t == element),
                weapons,
            })
        })
        .collect()
});

pub fn skill(name: &str) -> Option<&'static Skill> {
    SKILLS.iter().find(|s| s.name == name)
}

/// Skills that make sense with this weapon class.
pub fn skills_for(class: &str) -> Vec<&'static Skill> {
    let c = class.to_lowercase();
    let gem = match c.as_str() {
        "bows" => "Bow",
        "crossbows" => "Crossbow",
        "spears" => "Spear",
        "quarterstaves" => "Quarterstaff",
        "daggers" => "Dagger",
        "one hand maces" | "two hand maces" => "Mace",
        "one hand swords" | "two hand swords" => "Sword",
        "talismans" => "Primal",
        "wands" | "staves" | "sceptres" | "foci" => return SKILLS.iter().filter(|s| !s.attack).collect(),
        _ => return SKILLS.iter().filter(|s| s.attack).collect(),
    };
    SKILLS.iter().filter(|s| s.weapons.split(['/', ' ']).any(|w| w == gem)).collect()
}

fn caster_weapon(class: &str) -> bool {
    matches!(class, "wands" | "staves" | "sceptres")
}

// ------------------------------------------------------------------ what an item gives

/// One item, from the clipboard or from a listing.
#[derive(Clone, Debug, Default)]
pub struct Gear {
    /// only attack weapons
    pub weapon: Option<SavedWeapon>,
    empty_sockets: u32,
    armour: f64,
    evasion: f64,
    es: f64,
    block: f64,
    mods: Vec<String>,
}

impl Gear {
    /// With 20 % quality, like everything on the trade site.
    pub fn from_item(it: &Item) -> Self {
        let p = &it.props;
        let q = upgrade::quality_factor(it);
        let avg = |r: Option<(f64, f64)>| r.map_or(0.0, |(a, b)| (a + b) / 2.0);
        Self {
            weapon: p.is_weapon().then(|| SavedWeapon {
                name: it.name.clone(),
                class: it.class.clone(),
                hit: [avg(p.phys) * q, p.ele_hit[0], p.ele_hit[1], p.ele_hit[2], avg(p.chaos)],
                aps: p.aps.unwrap_or(0.0),
                crit: p.crit.unwrap_or(0.0),
            }),
            empty_sockets: if it.mods.iter().any(|m| m.kind == ModKind::Rune) { 0 } else { p.sockets },
            armour: p.armour.unwrap_or(0.0) * q,
            evasion: p.evasion.unwrap_or(0.0) * q,
            es: p.es.unwrap_or(0.0) * q,
            block: p.block.unwrap_or(0.0),
            mods: it.mods.iter().map(|m| m.text.clone()).collect(),
        }
    }

    pub fn from_listing(d: &ListingDetails, class: &str) -> Self {
        let v = |k| d.value(k).unwrap_or(0.0);
        let aps = v("aps");
        Self {
            weapon: (v("dps") > 0.0 && aps > 0.0).then(|| {
                let ele = v("edps") / aps;
                // the split comes from the shown damage ranges, the sum from the site's own number
                let sum: f64 = d.ele_hit.iter().sum();
                let part = |i: usize| if sum > 0.0 { ele * d.ele_hit[i] / sum } else { ele / 3.0 };
                SavedWeapon {
                    name: d.name.clone(),
                    class: class.into(),
                    hit: [v("pdps") / aps, part(0), part(1), part(2), (v("dps") - v("pdps") - v("edps")).max(0.0) / aps],
                    aps,
                    crit: v("crit"),
                }
            }),
            empty_sockets: d.empty_sockets,
            armour: v("ar"),
            evasion: v("ev"),
            es: v("es"),
            block: v("block"),
            mods: d.mods.iter().flat_map(|m| m.lines()).map(String::from).collect(),
        }
    }
}

/// The weapon to remember for rating other slots (caster weapons only by class).
pub fn weapon_of(it: &Item) -> Option<SavedWeapon> {
    let caster = caster_weapon(&it.class.to_lowercase()).then(|| SavedWeapon { name: it.name.clone(), class: it.class.clone(), ..Default::default() });
    Gear::from_item(it).weapon.or(caster)
}

#[derive(Clone, Debug, Default)]
struct Effects {
    flat: [f64; 5],
    flat_spell: f64,
    /// increases that apply to all damage of the build / only to one type
    inc: f64,
    inc_type: [f64; 5],
    speed: f64,
    crit: f64,
    crit_bonus: f64,
    /// "+#% to Critical Damage Bonus" of the weapon itself
    crit_base: f64,
    levels: f64,
    extra: f64,
    extra_phys: f64,
    pen: f64,
    spirit: f64,
    life: f64,
    life_inc: f64,
    es: f64,
    es_inc: f64,
    res: [f64; 4],
    strength: f64,
    move_speed: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Attack,
    Spell,
    Minion,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus {
    All,
    Phys,
    Ele,
}

/// What an upgrade is for (weapons always count by damage).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Aim {
    Balanced,
    Damage,
    Survival,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Score {
    /// equals the tooltip DPS for an attack weapon without crit, levels and other gear
    pub damage: f64,
    pub survival: f64,
}

impl Score {
    pub fn total(&self, aim: Aim) -> f64 {
        match aim {
            Aim::Balanced => self.damage * self.survival,
            Aim::Damage => self.damage,
            Aim::Survival => self.survival,
        }
    }
}

/// Rates items for one slot of one character.
pub struct Rater {
    mode: Mode,
    skill: Option<&'static Skill>,
    /// spells without a chosen skill: the element the own item is made for
    guess: Option<usize>,
    /// the weapon the character attacks with (the own item, if that is a weapon)
    weapon: SavedWeapon,
    panel: Panel,
    level: f64,
    focus: Focus,
    pub own: Gear,
    own_fx: Effects,
    worn: bool,
    caster_item: bool,
}

impl Rater {
    pub fn new(it: &Item, worn: bool, level: u32, panel: &Panel, saved: Option<&SavedWeapon>, skill_name: &str, focus: Focus) -> Self {
        let own = Gear::from_item(it);
        let class = it.class.to_lowercase();
        let weapon = own.weapon.clone().or_else(|| saved.cloned()).unwrap_or_else(|| SavedWeapon {
            // a typical weapon for the level
            hit: [level.max(10) as f64 * 2.5, 0.0, 0.0, 0.0, 0.0],
            aps: 1.2,
            crit: 5.0,
            ..Default::default()
        });
        let slot = if own.weapon.is_some() || caster_weapon(&class) { class.clone() } else { weapon.class.to_lowercase() };
        // the main skill counts if it fits the weapon
        let skill = skill(skill_name).filter(|s| slot.is_empty() || skills_for(&slot).iter().any(|o| o.name == s.name));
        let mode = match (skill, slot.as_str()) {
            (Some(s), _) if s.attack => Mode::Attack,
            (Some(_), _) => Mode::Spell,
            (None, "sceptres") => Mode::Minion,
            (None, "wands" | "staves") => Mode::Spell,
            _ if class == "foci" => Mode::Spell,
            _ => Mode::Attack,
        };
        let mut out = Self {
            mode,
            skill,
            guess: None,
            weapon,
            panel: panel.or_typical(level),
            level: level.max(1) as f64,
            focus,
            own,
            own_fx: Effects::default(),
            worn,
            caster_item: caster_weapon(&class),
        };
        if mode == Mode::Spell && skill.is_none() {
            out.guess = out.own.mods.iter().find_map(|m| {
                let m = m.to_lowercase();
                let for_spells = m.contains("to level of all") || m.ends_with("damage") && m.contains("% increased");
                TYPES.iter().position(|t| for_spells && m.contains(&format!(" {t} ")))
            });
        }
        out.own_fx = out.effects(&out.own);
        out
    }

    /// Melee/projectile tag of the attacks, from the skill or the weapon class.
    fn tag(&self) -> &'static str {
        match (self.skill, self.weapon.class.to_lowercase().as_str()) {
            (Some(s), _) => s.tag,
            (None, "bows" | "crossbows") => "P",
            (None, "spears") => "PM",
            _ => "M",
        }
    }

    fn element(&self) -> Option<usize> {
        self.skill.map_or(self.guess, |s| s.element)
    }

    /// Spells, but neither the skill nor the element is known: "+# to Level of all Cold Spell Skills" counts for nothing.
    pub fn needs_skill(&self) -> bool {
        self.mode == Mode::Spell && self.skill.is_none() && self.guess.is_none()
    }

    /// "projectile", "lightning spell", "lightning arrow", "" ... of "+# to Level of all ... Skills"
    fn levels_apply(&self, what: &str) -> bool {
        if what.is_empty() || self.skill.is_some_and(|s| s.name.eq_ignore_ascii_case(what)) {
            return true;
        }
        what.split(' ').all(|w| match w {
            "projectile" => match self.mode {
                Mode::Attack => self.tag().contains('P'),
                Mode::Spell => self.skill.is_some_and(|s| s.tag == "P"),
                Mode::Minion => false,
            },
            "melee" => self.mode == Mode::Attack && self.tag().contains('M'),
            "attack" => self.mode == Mode::Attack,
            "spell" => self.mode == Mode::Spell,
            "minion" => self.mode == Mode::Minion,
            "elemental" => self.element().is_some_and(|e| (FIRE..=LIGHTNING).contains(&e)),
            _ => TYPES.iter().position(|t| *t == w).is_some_and(|t| self.element() == Some(t)),
        })
    }

    fn effects(&self, gear: &Gear) -> Effects {
        let mut fx = Effects::default();
        for m in &gear.mods {
            self.read_mod(m, gear, &mut fx);
        }
        fx
    }

    fn read_mod(&self, text: &str, gear: &Gear, fx: &mut Effects) {
        let nums = item::numbers(text);
        let Some(first) = nums.first().copied() else { return };
        let lower = item::template(text).to_lowercase();
        let negative = text.trim_start().starts_with('-') || lower.contains("% reduced ");
        let v = if negative { -first } else { first };
        let tpl = lower.replace("% reduced ", "% increased ");
        let attack = self.mode == Mode::Attack;
        let spell = self.mode == Mode::Spell;
        let minion = self.mode == Mode::Minion;

        if let Some(rest) = tpl.strip_prefix("# to level of all ") {
            let what = rest.trim_end_matches(" gems").trim_end_matches("skills").trim_end_matches("skill").trim();
            if self.levels_apply(what) {
                fx.levels += v;
            }
            return;
        }
        if let Some(rest) = tpl.strip_prefix("adds # to # ") {
            let avg = (first + nums.get(1).copied().unwrap_or(first)) / 2.0;
            let Some(t) = TYPES.iter().position(|t| rest.starts_with(t)) else { return };
            // "adds # to # fire damage" on weapons is local: already in the hit
            if rest.ends_with("damage to attacks") {
                fx.flat[t] += avg;
            } else if rest.ends_with("damage to spells") {
                fx.flat_spell += avg;
            }
            return;
        }
        let extra = tpl
            .strip_prefix("gain #% of ")
            .or_else(|| tpl.strip_prefix("attacks gain #% of ").filter(|_| attack))
            .or_else(|| tpl.strip_prefix("spells gain #% of ").filter(|_| spell));
        if let Some(rest) = extra {
            let end = rest.ends_with(" damage") || (attack && rest.ends_with(" damage with attacks")) || (spell && rest.ends_with(" damage with spells"));
            if end && !minion && rest.starts_with("damage as extra ") {
                fx.extra += v;
            } else if end && attack && rest.starts_with("physical damage as extra ") {
                fx.extra_phys += v;
            }
            return;
        }
        if let Some(rest) = tpl.strip_prefix("damage penetrates #% ") {
            let one = TYPES.iter().position(|t| rest.trim_start_matches("of ") == format!("{t} resistance"));
            if rest.contains("elemental resistances") || one.is_some_and(|t| self.element().is_none_or(|e| e == t)) {
                fx.pen += v;
            }
            return;
        }
        if let Some(rest) = tpl.strip_prefix("#% increased ") {
            match rest {
                // local on attack weapons
                "attack speed" | "physical damage" | "critical hit chance" if gear.weapon.is_some() => {}
                "attack speed" | "critical hit chance for attacks" | "critical damage bonus for attack damage" | "attack damage" if !attack => {}
                "cast speed" | "critical hit chance for spells" | "critical spell damage bonus" | "spell damage" if !spell => {}
                "attack speed" | "cast speed" => fx.speed += v,
                "maximum life" => fx.life_inc += v,
                "maximum energy shield" => fx.es_inc += v,
                "movement speed" => fx.move_speed += v,
                _ if minion => {}
                "attack and cast speed" | "skill speed" => fx.speed += v,
                "critical hit chance" | "critical hit chance for attacks" | "critical hit chance for spells" => fx.crit += v,
                "critical damage bonus" | "critical damage bonus for attack damage" | "critical spell damage bonus" => fx.crit_bonus += v,
                "damage" | "attack damage" | "spell damage" => fx.inc += v,
                "projectile damage" if self.tag().contains('P') => fx.inc += v,
                "melee damage" if attack && self.tag().contains('M') => fx.inc += v,
                "damage with bow skills" | "damage with bows" if attack && self.weapon.class.eq_ignore_ascii_case("bows") => fx.inc += v,
                "elemental damage with attacks" if !attack => {}
                "elemental damage with attacks" | "elemental damage" => (FIRE..=LIGHTNING).for_each(|t| fx.inc_type[t] += v),
                "global physical damage" => fx.inc_type[PHYS] += v,
                _ => {
                    if let Some(t) = TYPES.iter().position(|t| rest == format!("{t} damage")) {
                        fx.inc_type[t] += v;
                    }
                }
            }
            return;
        }
        match tpl.as_str() {
            "#% more spell damage" if spell => fx.extra = (100.0 + fx.extra) * (100.0 + v) / 100.0 - 100.0,
            "minions deal #% increased damage" if minion => fx.inc += v,
            "minions have #% increased attack and cast speed" if minion => fx.speed += v,
            "#% to critical damage bonus" => fx.crit_base += v,
            "# to maximum life" => fx.life += v,
            // local on armour with energy shield
            "# to maximum energy shield" if gear.es > 0.0 => {}
            "# to maximum energy shield" => fx.es += v,
            "# to spirit" => fx.spirit += v,
            "#% to all elemental resistances" => (0..3).for_each(|i| fx.res[i] += v),
            "# to all attributes" => fx.strength += v,
            _ => {
                if let Some(rest) = tpl.strip_prefix("#% to ").and_then(|r| r.strip_suffix(" resistance").or_else(|| r.strip_suffix(" resistances"))) {
                    for w in rest.split(" and ") {
                        if let Some(t) = TYPES.iter().position(|t| *t == w).filter(|t| *t > 0) {
                            fx.res[t - 1] += v;
                        }
                    }
                } else if tpl.strip_prefix("# to ").is_some_and(|r| r.split(" and ").any(|w| w == "strength")) {
                    fx.strength += v;
                }
            }
        }
    }

    /// More damage per skill level, in %.
    pub fn growth(&self) -> f64 {
        self.skill.map_or(
            match self.mode {
                Mode::Attack => ATTACK_GROWTH,
                Mode::Spell => SPELL_GROWTH,
                Mode::Minion => MINION_GROWTH,
            },
            |s| s.growth,
        )
    }

    fn damage(&self, gear: &Gear, fx: &Effects) -> f64 {
        let common = (1.0 + self.growth() / 100.0).powf(fx.levels)
            * (1.0 + fx.extra / 100.0)
            * (1.0 + fx.spirit * DAMAGE_PER_SPIRIT)
            * (100.0 + OTHER_SPEED + fx.speed)
            / (100.0 + OTHER_SPEED);
        let crit = |base: f64| {
            let chance = (base / 100.0 * (100.0 + OTHER_CRIT + fx.crit) / 100.0).clamp(0.0, 1.0);
            1.0 + chance * (100.0 + fx.crit_base) / 100.0 * (100.0 + OTHER_CRIT_BONUS + fx.crit_bonus) / 100.0
        };
        let inc = |t: Option<usize>| {
            let typed = match t {
                Some(t) => fx.inc_type[t],
                // type unknown: a bonus for one of the elements helps every third time
                None => (fx.inc_type[FIRE] + fx.inc_type[COLD] + fx.inc_type[LIGHTNING]) / 3.0,
            };
            (100.0 + OTHER_DAMAGE + fx.inc + typed) / (100.0 + OTHER_DAMAGE)
        };
        match self.mode {
            Mode::Minion => common * (100.0 + OTHER_DAMAGE + fx.inc) / (100.0 + OTHER_DAMAGE),
            Mode::Spell => common * inc(self.element()) * (1.0 + fx.flat_spell / SPELL_HIT) * (1.0 + fx.pen / 70.0) * crit(SPELL_CRIT),
            Mode::Attack => {
                let w = gear.weapon.as_ref().unwrap_or(&self.weapon);
                let mut hit = w.hit;
                if gear.weapon.is_some() {
                    hit[LIGHTNING] += gear.empty_sockets as f64 * RUNE_HIT;
                }
                for (h, f) in hit.iter_mut().zip(fx.flat) {
                    *h += f;
                }
                // the same for every item compared: taken from the character's own weapon
                hit[self.element().unwrap_or(PHYS)] += self.weapon.hit.iter().sum::<f64>() * OTHER_FLAT;
                match self.focus {
                    Focus::All => {}
                    Focus::Phys => hit[FIRE..=CHAOS].fill(0.0),
                    Focus::Ele => (hit[PHYS], hit[CHAOS]) = (0.0, 0.0),
                }
                let phys = hit[PHYS];
                if let Some((s, e)) = self.skill.and_then(|s| s.element.map(|e| (s, e))).filter(|(_, e)| *e != PHYS) {
                    hit[e] += phys * s.conversion;
                    hit[PHYS] -= phys * s.conversion;
                }
                let sum: f64 = hit.iter().sum();
                if sum <= 0.0 {
                    return 0.0;
                }
                let ele: f64 = hit[FIRE..=LIGHTNING].iter().sum();
                let typed: f64 = hit.iter().enumerate().map(|(t, h)| h * inc(Some(t))).sum();
                common * typed * w.aps * crit(w.crit) * (1.0 + fx.extra_phys / 100.0 * phys / sum) * (1.0 + fx.pen / 70.0 * ele / sum)
            }
        }
    }

    /// Effective life: pool divided by the share of damage that gets through.
    fn survival(&self, gear: &Gear, fx: &Effects) -> f64 {
        let (no_gear, no_fx) = (Gear::default(), Effects::default());
        // the panel includes the own item: take it off, then put the new one on
        let (old, old_fx) = if self.worn { (&self.own, &self.own_fx) } else { (&no_gear, &no_fx) };
        let p = &self.panel;
        let n = |v: Option<u32>| v.unwrap_or(0) as f64;
        let life_of = |f: &Effects| f.life + 2.0 * f.strength + n(p.life) * f.life_inc / 130.0;
        let es_of = |g: &Gear, f: &Effects| (g.es + f.es) * (100.0 + OTHER_DEFENCE) / 100.0 + n(p.es) * f.es_inc / (100.0 + OTHER_DEFENCE);
        let life = (n(p.life) - life_of(old_fx) + life_of(fx)).max(1.0);
        let es = (n(p.es) - es_of(old, old_fx) + es_of(gear, fx)).max(0.0);
        // chance = rating / (rating + k); k is an estimate that grows with the level
        let rating = |percent: f64, k: f64, old: f64, new: f64| {
            let c = (percent / 100.0).clamp(0.0, 0.9);
            let total = (k * c / (1.0 - c) + (new - old) * (100.0 + OTHER_DEFENCE) / 100.0).max(0.0);
            total / (total + k)
        };
        let evade = rating(n(p.evasion), 30.0 * self.level, old.evasion, gear.evasion);
        let armour = rating(n(p.armour), 60.0 * self.level, old.armour, gear.armour);
        let taken = |i: usize| {
            let r = p.res[i].unwrap_or(0) as f64 - old_fx.res[i] + fx.res[i];
            1.0 - r.clamp(-100.0, 75.0) / 100.0
        };
        // rough mix of incoming damage; evasion and block do nothing against part of it
        let through = 0.40 * (1.0 - armour) + 0.17 * (taken(0) + taken(1) + taken(2)) + 0.09 * taken(3);
        let avoided = (1.0 - 0.6 * evade) * (1.0 - 0.7 * gear.block / 100.0);
        (life + es) / (through * avoided).max(0.01) * (1.0 + 0.5 * fx.move_speed / 100.0)
    }

    pub fn score(&self, gear: &Gear) -> Score {
        let fx = self.effects(gear);
        Score { damage: self.damage(gear, &fx), survival: self.survival(gear, &fx) }
    }

    pub fn own_score(&self) -> Score {
        self.score(&self.own)
    }

    /// Attack weapon: the trade site can sort by its DPS.
    pub fn by_dps(&self) -> bool {
        self.own.weapon.is_some()
    }

    /// Weapons (casters' too) are only about damage.
    pub fn aim(&self, wanted: Aim) -> Aim {
        if self.by_dps() || self.caster_item { Aim::Damage } else { wanted }
    }

    fn bare(gear: &Gear) -> Gear {
        Gear { weapon: gear.weapon.clone(), ..Default::default() }
    }

    /// Which lines of an item are worth how much (in %), best first.
    pub fn parts(&self, gear: &Gear, aim: Aim) -> Vec<(String, f64)> {
        let bare = Self::bare(gear);
        let base = self.score(&bare).total(aim);
        let mut out: Vec<(String, f64)> = Vec::new();
        if base <= 0.0 {
            return out;
        }
        let gain = |g: &Gear| (self.score(g).total(aim) / base - 1.0) * 100.0;
        for m in &gear.mods {
            out.push((m.clone(), gain(&Gear { mods: vec![m.clone()], ..bare.clone() })));
        }
        for (name, g) in [
            (format!("{:.0} Armour", gear.armour), Gear { armour: gear.armour, ..bare.clone() }),
            (format!("{:.0} Evasion", gear.evasion), Gear { evasion: gear.evasion, ..bare.clone() }),
            (format!("{:.0} Energy Shield", gear.es), Gear { es: gear.es, ..bare.clone() }),
            (format!("{:.0} % Block", gear.block), Gear { block: gear.block, ..bare.clone() }),
        ] {
            out.push((name, gain(&g)));
        }
        if let Some(w) = &gear.weapon {
            let name = if gear.empty_sockets == 1 { "1 leerer Runen-Sockel".into() } else { format!("{} leere Runen-Sockel", gear.empty_sockets) };
            out.push((name, gain(&Gear { empty_sockets: gear.empty_sockets, ..bare.clone() })));
            let calm = Gear { weapon: Some(SavedWeapon { crit: 0.0, ..w.clone() }), ..Default::default() };
            let without = self.score(&calm).total(aim);
            if without > 0.0 {
                out.push((format!("{:.1} % Krit-Chance", w.crit), (base / without - 1.0) * 100.0));
            }
        }
        out.retain(|p| p.1.abs() >= 0.1);
        out.sort_by(|a, b| b.1.total_cmp(&a.1));
        out
    }

    /// Value of one line like "+30% to Fire Resistance" per unit, in %, with the own item taken off.
    /// Used as the weight for the trade site's own ranking.
    pub fn weight(&self, line: &str, aim: Aim) -> f64 {
        let bare = Self::bare(&self.own);
        let v = item::numbers(line).first().copied().unwrap_or(1.0).max(0.01);
        let base = self.score(&bare).total(aim);
        let with = self.score(&Gear { mods: vec![line.to_string()], ..bare }).total(aim);
        if base > 0.0 {
            (with / base - 1.0) * 100.0 / v
        } else {
            0.0
        }
    }

    /// The "+# to Level of all ... Skills" that help this build (trade stat templates).
    pub fn level_stats(&self) -> Vec<String> {
        let mut kinds: Vec<String> = ["projectile", "melee", "attack", "spell", "minion"].map(String::from).to_vec();
        for t in TYPES {
            kinds.push(t.into());
            kinds.push(format!("{t} spell"));
        }
        kinds.extend(self.skill.map(|s| s.name.to_lowercase()));
        let mut out: Vec<String> = kinds.iter().filter(|k| self.levels_apply(k)).map(|k| format!("# to level of all {k} skills")).collect();
        out.push("# to level of all skills".into());
        out
    }

    pub fn own_levels(&self) -> f64 {
        self.own_fx.levels
    }

    /// What that many skill levels are worth, in %.
    pub fn level_gain(&self, levels: f64) -> f64 {
        ((1.0 + self.growth() / 100.0).powf(levels) - 1.0) * 100.0
    }

    /// What the own item is worth compared to an empty slot, in %.
    pub fn own_gain(&self, aim: Aim) -> f64 {
        let base = self.score(&Self::bare(&self.own)).total(aim);
        if base > 0.0 {
            (self.own_score().total(aim) / base - 1.0) * 100.0
        } else {
            0.0
        }
    }

    /// What all mods of the own item are worth together, in %.
    pub fn own_mod_gain(&self, aim: Aim) -> f64 {
        let bare = Self::bare(&self.own);
        let base = self.score(&bare).total(aim);
        if base <= 0.0 {
            return 0.0;
        }
        (self.score(&Gear { mods: self.own.mods.clone(), ..bare }).total(aim) / base - 1.0) * 100.0
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub const BOW: &str = "Item Class: Bows\nRarity: Rare\nRage Fletch\nGreatbow\n--------\nQuality: +12% (augmented)\nPhysical Damage: 87-174 (augmented)\nLightning Damage: 4-199 (lightning)\nCritical Hit Chance: 6.50%\nAttacks per Second: 1.10\n--------\nSockets: S S \n--------\nItem Level: 66\n--------\nAdds 2 to 60 Lightning Damage (rune)\n--------\n{ Prefix Modifier \"Wicked\" (Tier: 6) }\n77(65-84)% increased Physical Damage\n{ Suffix Modifier \"of the Sharpshooter\" (Tier: 3) }\n+2 to Level of all Projectile Skills\n{ Suffix Modifier \"of the Jaguar\" (Tier: 2) }\n+29(28-30) to Dexterity";
    pub const RING: &str = "Item Class: Rings\nRarity: Rare\nDusk Loop\nSapphire Ring\n--------\nItem Level: 75\n--------\n+50 to maximum Life\n+20% to Fire Resistance";

    pub fn panel() -> Panel {
        Panel { life: Some(1315), es: Some(401), evasion: Some(47), armour: Some(10), res: [Some(51), Some(20), Some(43), Some(0)] }
    }

    pub fn rater(text: &str, skill: &str) -> Rater {
        let bow = Gear::from_item(&item::parse(BOW).unwrap()).weapon;
        Rater::new(&item::parse(text).unwrap(), true, 74, &panel(), bow.as_ref(), skill, Focus::All)
    }

    fn gain(r: &Rater, mods: &[&str], aim: Aim) -> f64 {
        let bare = Rater::bare(&r.own);
        let with = Gear { mods: mods.iter().map(|s| s.to_string()).collect(), ..bare.clone() };
        (r.score(&with).total(aim) / r.score(&bare).total(aim) - 1.0) * 100.0
    }

    #[test]
    fn skill_table() {
        let la = skill("Lightning Arrow").unwrap();
        assert!(la.attack && la.tag == "P" && la.element == Some(LIGHTNING) && la.conversion == 0.8);
        assert!(skills_for("Bows").iter().any(|s| s.name == "Lightning Arrow"));
        assert!(skills_for("Bows").iter().all(|s| s.attack));
        assert!(skills_for("Wands").iter().any(|s| s.name == "Spark"));
        assert!(SKILLS.len() > 300 && SKILLS.iter().all(|s| s.growth > 0.0 && s.growth < 40.0));
    }

    #[test]
    fn skill_levels() {
        let r = rater(BOW, "");
        assert!((gain(&r, &["+2 to Level of all Projectile Skills"], Aim::Damage) - 10.25).abs() < 0.01);
        assert_eq!(gain(&r, &["+5 to Level of all Melee Skills"], Aim::Damage), 0.0);
        // a skill with more damage per level
        assert!(gain(&rater(BOW, "Ice Shot"), &["+2 to Level of all Projectile Skills"], Aim::Damage) > 13.0);
        assert!(gain(&rater(BOW, "Ice Shot"), &["+2 to Level of all Ice Shot Skills"], Aim::Damage) > 13.0);
        assert_eq!(gain(&rater(BOW, "Ice Shot"), &["+2 to Level of all Lightning Skills"], Aim::Damage), 0.0);
        // spells live from levels
        let wand = rater("Item Class: Wands\nRarity: Rare\nA\nBone Wand\n--------\nItem Level: 70\n--------\n30% increased Spell Damage", "Spark");
        assert!(gain(&wand, &["+4 to Level of all Lightning Spell Skills"], Aim::Damage) > 55.0);
        assert!(gain(&wand, &["50% increased Spell Damage"], Aim::Damage) > 15.0);
        assert_eq!(gain(&wand, &["50% increased Attack Damage"], Aim::Damage), 0.0);
        // without a chosen skill the own wand tells the element
        let text = "Item Class: Wands\nRarity: Rare\nA\nBone Wand\n--------\nItem Level: 70\n--------\n+2 to Level of all Lightning Spell Skills";
        let wand = rater(text, "");
        assert!(!wand.needs_skill() && wand.own_levels() == 2.0);
        assert!(gain(&wand, &["+4 to Level of all Lightning Spell Skills"], Aim::Damage) > 60.0);
        assert_eq!(gain(&wand, &["+4 to Level of all Cold Spell Skills"], Aim::Damage), 0.0);
        assert!(rater("Item Class: Wands\nRarity: Normal\nBone Wand\n--------\nItem Level: 70", "").needs_skill());
    }

    #[test]
    fn conversion_makes_elemental_bonuses_count() {
        let m = ["100% increased Elemental Damage with Attacks"];
        let plain = gain(&rater(BOW, ""), &m, Aim::Damage);
        let la = gain(&rater(BOW, "Lightning Arrow"), &m, Aim::Damage);
        assert!(la > plain * 1.5 && la < 40.0, "{plain} {la}");
    }

    #[test]
    fn levels_against_dps() {
        let r = rater(BOW, "Lightning Arrow");
        let own = r.own_score().damage;
        let offer = |dps: f64, mods: &[&str]| {
            let d = ListingDetails {
                values: vec![("dps", dps), ("pdps", dps), ("edps", 0.0), ("aps", 1.1), ("crit", 6.5)],
                mods: mods.iter().map(|s| s.to_string()).collect(),
                ..Default::default()
            };
            r.score(&Gear::from_listing(&d, "Bows")).damage
        };
        // 5 % more DPS without the two levels is a downgrade, with them an upgrade
        assert!(offer(279.0, &[]) < own);
        assert!(offer(279.0, &["+2 to Level of all Projectile Skills"]) > own);
        assert!(offer(255.0, &["+4 to Level of all Projectile Skills"]) > own);
    }

    #[test]
    fn rings_by_need() {
        let mut r = rater(RING, "");
        let cold = gain(&r, &["+30% to Cold Resistance"], Aim::Survival);
        assert!(cold > 5.0 && cold < 15.0, "{cold}");
        assert!(gain(&r, &["+100 to maximum Life"], Aim::Survival) > 4.0);
        assert!(gain(&r, &["Adds 10 to 30 Lightning Damage to Attacks"], Aim::Damage) > 4.0);
        assert_eq!(gain(&r, &["+100 to maximum Life"], Aim::Damage), 0.0);
        assert!(r.weight("+30% to Cold Resistance", Aim::Survival) > 0.0);
        assert_eq!(r.parts(&r.own, Aim::Balanced).len(), 2);
        // nothing beyond the cap
        r.panel.res[1] = Some(90);
        assert_eq!(gain(&r, &["+30% to Cold Resistance"], Aim::Survival), 0.0);
    }

    #[test]
    fn local_mods_do_not_count_twice() {
        let r = rater(BOW, "");
        assert_eq!(gain(&r, &["77% increased Physical Damage", "15% increased Attack Speed", "Adds 10 to 20 Fire Damage"], Aim::Damage), 0.0);
        let ring = rater(RING, "");
        assert!(gain(&ring, &["15% increased Attack Speed"], Aim::Damage) > 10.0);
        assert!(gain(&ring, &["10% reduced Attack Speed"], Aim::Damage) < -7.0);
    }
}
