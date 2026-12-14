//! Bargain finder of "Upgrade Item": the most damage for the least money.
//!
//! People price weapons by the DPS number on the tooltip and by a few famous mods. The real damage also
//! depends on things that number leaves out: crit chance and crit damage, skill levels, elemental damage
//! with attacks and empty rune sockets. So we ask the trade site for the strongest weapons in several
//! price ranges plus weapons with hidden damage mods, rate all of them ourselves, and only show offers
//! for which no cheaper one is as strong.

use crate::item::{self, Item};
use crate::settings::Character;
use crate::trade::{self, Listing, ListingDetails};
use crate::upgrade::{self, Plan};
use serde_json::{json, Value};

/// One hunt: searches on the trade site (shown on the button, see the rate limit counter).
pub const SEARCHES: usize = 4;

/// Damage per gem level: median growth of all projectile and melee attacks between gem level 12 and 20
/// (game data, Dec 2026: 5.0 %).
const PER_LEVEL: f64 = 1.05;
/// "% increased" on the weapon adds up with the increases from passives and other gear. Assumed there: 150 %.
const OTHER_INCREASES: f64 = 150.0;
/// Average hit of a Greater Storm Rune ("Adds 1 to 30 Lightning Damage", level 52).
const RUNE_HIT: f64 = 15.5;
/// Base critical damage bonus of every character.
const CRIT_BONUS: f64 = 100.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus {
    All,
    Phys,
    Ele,
}

impl Focus {
    fn sort_key(self) -> &'static str {
        match self {
            Focus::All => "dps",
            Focus::Phys => "pdps",
            Focus::Ele => "edps",
        }
    }
}

/// What a weapon can do, from the own item or from a listing.
#[derive(Clone, Debug, Default)]
struct Weapon {
    pdps: f64,
    edps: f64,
    cdps: f64,
    aps: f64,
    crit: f64,
    empty_sockets: u32,
    mods: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rating {
    pub damage: f64,
    /// damage the tooltip number does not show, biggest first: ("+2 Skill-Level", +10.3 %)
    pub hidden: Vec<(String, f64)>,
}

/// Only weapons with attack damage have a number to compare.
pub fn supported(it: &Item) -> bool {
    upgrade::supported(it) && it.props.is_weapon()
}

/// Which "+# to Level of all ... Skills" the weapon's attacks use.
fn level_mods(class: &str) -> &'static [&'static str] {
    match class.to_lowercase().as_str() {
        "bows" | "crossbows" => &["projectile"],
        "spears" => &["projectile", "melee"],
        _ => &["melee"],
    }
}

fn rate(w: &Weapon, class: &str, focus: Focus) -> Rating {
    let (mut ele_inc, mut crit_bonus, mut levels) = (0.0, 0.0, [0.0f64; 2]);
    for m in &w.mods {
        let tpl = item::template(m).to_lowercase();
        let Some(v) = item::numbers(m).first().copied() else { continue };
        match tpl.as_str() {
            "#% increased elemental damage with attacks" | "#% increased elemental damage with attack skills" => ele_inc += v,
            "#% to critical damage bonus" => crit_bonus += v,
            _ => {
                for (i, kind) in level_mods(class).iter().enumerate() {
                    if tpl == format!("# to level of all {kind} skills") {
                        levels[i] += v;
                    }
                }
            }
        }
    }
    let (phys, ele, chaos) = match focus {
        Focus::All => (w.pdps, w.edps, w.cdps),
        Focus::Phys => (w.pdps, 0.0, 0.0),
        Focus::Ele => (0.0, w.edps, 0.0),
    };
    let runes = if focus == Focus::Phys { 0.0 } else { w.empty_sockets as f64 * RUNE_HIT * w.aps };
    let shown = phys + ele + chaos;
    let mut hidden = Vec::new();
    if shown <= 0.0 {
        return Rating::default();
    }
    let mut damage = shown;
    let mut step = |name: String, factor: f64| {
        damage *= factor;
        if factor > 1.005 {
            hidden.push((name, (factor - 1.0) * 100.0));
        }
    };
    let sockets = if w.empty_sockets == 1 { "1 leerer Runen-Sockel".to_string() } else { format!("{} leere Runen-Sockel", w.empty_sockets) };
    step(sockets, (shown + runes) / shown);
    let ele_gain = (ele + runes) * ele_inc / (100.0 + OTHER_INCREASES);
    step(format!("{ele_inc:.0} % Elementarschaden mit Attacken"), 1.0 + ele_gain / (shown + runes));
    step(
        if crit_bonus > 0.0 { format!("{:.1} % Krit, +{crit_bonus:.0} % Krit-Schaden", w.crit) } else { format!("{:.1} % Krit", w.crit) },
        1.0 + w.crit / 100.0 * (CRIT_BONUS + crit_bonus) / 100.0,
    );
    let lv = levels[0].max(levels[1]);
    step(format!("+{lv:.0} Skill-Level"), PER_LEVEL.powf(lv));
    hidden.sort_by(|a, b| b.1.total_cmp(&a.1));
    Rating { damage, hidden }
}

/// The own item, with 20 % quality like everything on the trade site.
pub fn rate_own(it: &Item, focus: Focus) -> Rating {
    let p = &it.props;
    let has_runes = it.mods.iter().any(|m| m.kind == item::ModKind::Rune);
    let w = Weapon {
        pdps: p.pdps() * upgrade::quality_factor(it),
        edps: p.edps(),
        cdps: p.cdps(),
        aps: p.aps.unwrap_or(0.0),
        crit: p.crit.unwrap_or(0.0),
        empty_sockets: if has_runes { 0 } else { p.sockets },
        mods: it.mods.iter().map(|m| m.text.clone()).collect(),
    };
    rate(&w, &it.class, focus)
}

pub fn rate_listing(d: &ListingDetails, class: &str, focus: Focus) -> Rating {
    let v = |k| d.value(k).unwrap_or(0.0);
    let w = Weapon {
        pdps: v("pdps"),
        edps: v("edps"),
        cdps: (v("dps") - v("pdps") - v("edps")).max(0.0),
        aps: v("aps"),
        crit: v("crit"),
        empty_sockets: d.empty_sockets,
        mods: d.mods.clone(),
    };
    rate(&w, class, focus)
}

/// A search of the hunt: (query, sort key).
pub type Search = (Value, &'static str);
/// Listings per search: one page, so every search costs just two requests.
pub const TAKE: usize = 10;

/// `budget_ex`: highest price in Exalted Orbs (the trade site converts other currencies itself).
pub fn searches(plan: &Plan, ch: &Character, status: &str, focus: Focus, budget_ex: f64) -> Vec<Search> {
    let key = focus.sort_key();
    let query = |max: f64| {
        let mut q = plan.base_query(ch, status);
        q["filters"]["trade_filters"] = json!({ "filters": { "price": { "max": (max * 10.0).ceil() / 10.0 } } });
        q
    };
    // the strongest weapons for the whole budget, a quarter and a sixteenth of it
    let mut out = vec![(query(budget_ex), key), (query(budget_ex / 4.0), key), (query(budget_ex / 16.0), key)];
    // weapons with damage that is not part of the DPS number
    let mut wanted: Vec<(String, f64)> = level_mods(&plan.item.class).iter().map(|k| (format!("# to level of all {k} skills"), 1.0)).collect();
    wanted.push(("#% to critical damage bonus".into(), 15.0));
    if focus != Focus::Phys {
        wanted.push(("#% increased elemental damage with attacks".into(), 40.0));
    }
    let filters: Vec<Value> = wanted
        .iter()
        .filter_map(|(tpl, min)| trade::explicit_stat(tpl).map(|id| json!({ "id": id, "disabled": false, "value": { "min": min } })))
        .collect();
    if !filters.is_empty() {
        let mut q = query(budget_ex / 2.0);
        q["stats"] = json!([{ "type": "count", "value": { "min": 1 }, "filters": filters }]);
        out.push((q, key));
    }
    out
}

#[derive(Clone, Debug)]
pub struct Deal {
    /// index into the listings
    pub listing: usize,
    pub rating: Rating,
    /// better than the own item, in %
    pub gain: f64,
    pub price: f64,
    /// cheaper than offers with about the same damage (up to 20 % more), in %
    pub below: Option<f64>,
    pub tip: bool,
}

/// The offers worth a look, cheapest first: at least `percent` better than the own item and stronger than
/// everything that costs less. `price`: listing -> value in one common currency.
pub fn pick(listings: &[Listing], own: &Item, focus: Focus, percent: f32, price: impl Fn(&Listing) -> Option<f64>) -> Vec<Deal> {
    const MAX: usize = 12;
    let base = rate_own(own, focus).damage;
    if base <= 0.0 {
        return Vec::new();
    }
    let mut seen = std::collections::HashSet::new();
    let mut all: Vec<Deal> = listings
        .iter()
        .enumerate()
        .filter(|(_, l)| l.details.id.is_empty() || seen.insert(l.details.id.clone()))
        .filter_map(|(i, l)| {
            let rating = rate_listing(&l.details, &own.class, focus);
            let price = price(l).filter(|p| *p > 0.0)?;
            Some(Deal { listing: i, gain: (rating.damage / base - 1.0) * 100.0, rating, price, below: None, tip: false })
        })
        .collect();
    // typical price of at least (almost) the same damage
    let others: Vec<(f64, f64)> = all.iter().map(|d| (d.rating.damage, d.price)).collect();
    for (i, d) in all.iter_mut().enumerate() {
        let mut p: Vec<f64> = others.iter().enumerate().filter(|(j, o)| *j != i && (0.97..=1.2).contains(&(o.0 / d.rating.damage))).map(|(_, o)| o.1).collect();
        if p.len() >= 4 {
            p.sort_by(f64::total_cmp);
            d.below = Some((1.0 - d.price / p[p.len() / 2]) * 100.0).filter(|b| *b >= 10.0);
        }
    }
    all.retain(|d| d.gain >= percent as f64);
    all.sort_by(|a, b| a.price.total_cmp(&b.price).then(b.rating.damage.total_cmp(&a.rating.damage)));
    // best damage so far = nothing cheaper is as strong; a second round fills up short lists
    let mut out: Vec<Deal> = Vec::new();
    for _ in 0..2 {
        let mut best = 0.0;
        let (mut take, mut rest) = (Vec::new(), Vec::new());
        for d in all {
            if d.rating.damage > best * 1.005 {
                best = d.rating.damage;
                take.push(d);
            } else {
                rest.push(d);
            }
        }
        out.extend(take);
        all = rest;
        if out.len() >= MAX / 2 {
            break;
        }
    }
    out.sort_by(|a, b| a.price.total_cmp(&b.price).then(b.rating.damage.total_cmp(&a.rating.damage)));
    // long list: drop the steps that bring the least
    while out.len() > MAX {
        let i = (1..out.len() - 1).min_by(|&a, &b| (out[a].rating.damage - out[a - 1].rating.damage).total_cmp(&(out[b].rating.damage - out[b - 1].rating.damage)));
        out.remove(i.unwrap_or(0));
    }
    if let Some(d) = out.iter_mut().filter(|d| d.below.is_some_and(|b| b >= 25.0)).max_by(|a, b| a.below.partial_cmp(&b.below).unwrap()) {
        d.tip = true;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOW: &str = "Item Class: Bows\nRarity: Rare\nRage Fletch\nGreatbow\n--------\nQuality: +12% (augmented)\nPhysical Damage: 87-174 (augmented)\nLightning Damage: 4-199 (lightning)\nCritical Hit Chance: 6.50%\nAttacks per Second: 1.10\n--------\nSockets: S S \n--------\nItem Level: 66\n--------\nAdds 2 to 60 Lightning Damage (rune)\n--------\n{ Prefix Modifier \"Wicked\" (Tier: 6) }\n77(65-84)% increased Physical Damage\n{ Suffix Modifier \"of the Sharpshooter\" (Tier: 3) }\n+2 to Level of all Projectile Skills";

    fn own() -> Item {
        item::parse(BOW).unwrap()
    }

    fn offer(price: f64, dps: f64, mods: &[&str]) -> Listing {
        Listing {
            amount: price,
            currency: "exalted".into(),
            div: None,
            online: true,
            indexed: String::new(),
            ilvl: None,
            quality: None,
            sockets: 0,
            details: ListingDetails {
                values: vec![("dps", dps), ("pdps", dps), ("edps", 0.0), ("aps", 1.2), ("crit", 5.0)],
                mods: mods.iter().map(|s| s.to_string()).collect(),
                ..Default::default()
            },
        }
    }

    #[test]
    fn rates_own_bow() {
        // 265.45 DPS * 6.5 % crit * 2 levels
        let r = rate_own(&own(), Focus::All);
        assert!((r.damage - 265.45 * 1.065 * 1.1025).abs() < 0.1, "{}", r.damage);
        assert_eq!(r.hidden[0].0, "+2 Skill-Level");
        // the runes are in: no empty sockets
        assert!(r.hidden.iter().all(|h| !h.0.contains("Sockel")));
    }

    #[test]
    fn hidden_damage_counts() {
        let plain = rate_listing(&offer(1.0, 200.0, &[]).details, "Bows", Focus::All).damage;
        let mut l = offer(1.0, 200.0, &["+4 to Level of all Projectile Skills", "+5 to Level of all Melee Skills"]);
        let r = rate_listing(&l.details, "Bows", Focus::All);
        assert!((r.damage / plain - 1.05f64.powi(4)).abs() < 1e-9, "melee levels do nothing for a bow");
        // elemental damage with attacks only helps the elemental part
        l.details.mods = vec!["100% increased Elemental Damage with Attacks".into()];
        assert_eq!(rate_listing(&l.details, "Bows", Focus::All).damage, plain);
        l.details.values = vec![("dps", 200.0), ("pdps", 0.0), ("edps", 200.0), ("aps", 1.2), ("crit", 5.0)];
        assert!((rate_listing(&l.details, "Bows", Focus::All).damage / plain - 1.4).abs() < 1e-9);
        // two empty sockets: 2 * 15.5 * 1.2 DPS
        l.details.mods.clear();
        l.details.empty_sockets = 2;
        assert!((rate_listing(&l.details, "Bows", Focus::All).damage / plain - 1.186).abs() < 1e-9);
        assert_eq!(rate_listing(&l.details, "Bows", Focus::Phys).damage, 0.0);
    }

    #[test]
    fn picks_only_offers_worth_their_price() {
        let mut list = vec![
            offer(10.0, 400.0, &[]),
            offer(20.0, 390.0, &[]), // dearer and weaker
            offer(30.0, 500.0, &[]),
            offer(5.0, 250.0, &[]), // weaker than the own bow
        ];
        let deals = pick(&list, &own(), Focus::All, 0.0, |l| Some(l.amount));
        assert_eq!(deals.iter().map(|d| d.price).collect::<Vec<_>>(), [10.0, 20.0, 30.0]);
        // enough good ones: the bad one is gone, and the far too cheap one is the tip
        for i in 0..6 {
            list.push(offer(40.0 + i as f64, 410.0 + 10.0 * i as f64, &[]));
        }
        let deals = pick(&list, &own(), Focus::All, 0.0, |l| Some(l.amount));
        assert!(deals.iter().all(|d| d.price != 5.0));
        assert!(deals[0].tip && deals[0].below.unwrap() > 70.0);
        assert!(deals.iter().skip(1).all(|d| !d.tip));
        assert!(pick(&list, &own(), Focus::All, 300.0, |l| Some(l.amount)).is_empty());
    }

    /// `cargo test -- --ignored live_deals --nocapture` (LEAGUE=...): one whole hunt
    #[test]
    #[ignore]
    fn live_deals() {
        let league = std::env::var("LEAGUE").unwrap_or("Standard".into());
        let ch = Character { level: 74, strength: 66, dexterity: 159, intelligence: 62 };
        let plan = Plan::new(own(), 10.0);
        let mut all = Vec::new();
        for (q, sort) in searches(&plan, &ch, "securable", Focus::All, 135.0) {
            let r = trade::search_sorted(&league, q, sort, TAKE, None).expect("search failed");
            println!("{} total, {} fetched", r.total, r.listings.len());
            all.extend(r.listings);
        }
        println!("own {:?}", rate_own(&plan.item, Focus::All));
        let price = |l: &Listing| match l.currency.as_str() {
            "exalted" => Some(l.amount),
            "divine" => Some(l.amount * 135.0),
            "chaos" => Some(l.amount * 1.5),
            _ => None,
        };
        for d in pick(&all, &plan.item, Focus::All, 10.0, price) {
            let l = &all[d.listing];
            println!("{}{} {} | {} {} | shown {:?} | real {:.0} {:+.0}% | below {:?} | {:?}", if d.tip { "TIP " } else { "" }, l.amount, l.currency, l.details.name, l.details.base, l.details.value("dps"), d.rating.damage, d.gain, d.below.map(|b| b.round()), d.rating.hidden);
        }
        println!("{:?}", crate::ratelimit::budget());
    }
}
