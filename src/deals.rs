//! Bargain finder of "Upgrade Item": the biggest improvement for the least money, for every kind of gear.
//!
//! The trade site cannot rank by what an item does for the character, so we fetch a few well-chosen offers
//! and rate them ourselves (rating.rs). Attack weapons: the strongest by DPS, and the strongest with skill
//! levels or other damage the DPS number leaves out. Everything else: the cheapest items that have enough
//! of the stats that help this character most ("at least N of these 8"; weighted sums need a login).
//! Only offers are shown for which no cheaper one is as good.

use crate::item::Item;
use crate::rating::{Aim, Focus, Gear, Rater, Score};
use crate::settings::Character;
use crate::trade::{self, Listing};
use crate::upgrade::{self, Plan};
use serde_json::{json, Value};
use std::sync::LazyLock;

/// Searches that run on one click; further ones only on request.
pub const AUTO_SEARCHES: usize = 2;
/// Listings per search: one page, so every search costs just two requests.
pub const TAKE: usize = 10;
/// Stats in one "at least N of these" group (the site rejects much longer queries without a login).
const MAX_STATS: usize = 8;

pub struct Search {
    pub query: Value,
    pub sort: &'static str,
    pub descending: bool,
    /// how demanding it is: after an almost empty result, searches that ask for as much are skipped
    pub strength: i32,
}

pub fn supported(it: &Item) -> bool {
    upgrade::supported(it) && (it.props.is_weapon() || !slot_stats(&it.class).is_empty())
}

// ------------------------------------------------------------------ which stats exist on a slot

struct SlotStat {
    class: &'static str,
    /// lower-case trade template
    template: &'static str,
    /// (required level, average roll)
    tiers: Vec<(u32, f64)>,
}

/// data/slot_stats.tsv: damage and survival mods per item class, from the repoe-fork export.
static SLOT_STATS: LazyLock<Vec<SlotStat>> = LazyLock::new(|| {
    include_str!("../data/slot_stats.tsv")
        .lines()
        .filter_map(|l| {
            let mut c = l.split('\t');
            let (class, template, tiers) = (c.next()?, c.next()?, c.next()?);
            let tiers = tiers.split(',').filter_map(|t| t.split_once(':')).filter_map(|(l, v)| Some((l.parse().ok()?, v.parse().ok()?))).collect();
            Some(SlotStat { class, template, tiers })
        })
        .collect()
});

fn slot_stats(class: &str) -> Vec<&'static SlotStat> {
    SLOT_STATS.iter().filter(|s| s.class.eq_ignore_ascii_case(class)).collect()
}

impl SlotStat {
    /// A decent, affordable roll for the character's level (not the best one).
    fn decent(&self, level: u32) -> f64 {
        let reach = level.max(1) * 6 / 10;
        self.tiers.iter().rev().find(|t| t.0 <= reach).or(self.tiers.first()).map_or(0.0, |t| t.1)
    }

    /// "#% to fire resistance" + 28 -> "28% to fire resistance"
    fn line(&self, v: f64) -> String {
        self.template.replace('#', &format!("{v}"))
    }
}

/// The stats worth most for this character: (stat, decent roll, gain in %), best first.
fn wanted_stats(rater: &Rater, class: &str, level: u32, aim: Aim) -> Vec<(&'static SlotStat, f64, f64)> {
    let mut out: Vec<_> = slot_stats(class)
        .into_iter()
        .map(|s| {
            let v = s.decent(level);
            (s, v, rater.weight(&s.line(v), aim) * v)
        })
        .filter(|s| s.2 > 0.2)
        .collect();
    out.sort_by(|a, b| b.2.total_cmp(&a.2));
    out
}

// ------------------------------------------------------------------ searches

pub struct Wish<'a> {
    pub plan: &'a Plan,
    pub character: &'a Character,
    pub status: &'a str,
    pub focus: Focus,
    pub aim: Aim,
    /// wanted improvement in %
    pub percent: f64,
    /// highest price in Exalted Orbs (the trade site converts other currencies itself)
    pub budget_ex: f64,
}

impl Wish<'_> {
    fn query(&self, max: f64) -> Value {
        let mut q = self.plan.base_query(self.character, self.status);
        q["filters"]["trade_filters"] = json!({ "filters": { "price": { "max": (max * 10.0).ceil() / 10.0 } } });
        q
    }
}

fn filter(template: &str, min: f64) -> Option<Value> {
    trade::explicit_stat(template).map(|id| json!({ "id": id, "disabled": false, "value": { "min": (min * 10.0).floor() / 10.0 } }))
}

fn count(min: usize, filters: Vec<Value>) -> Value {
    json!({ "type": "count", "value": { "min": min.min(filters.len()) }, "filters": filters })
}

/// All searches of a hunt, the most promising first.
pub fn searches(rater: &Rater, w: &Wish) -> Vec<Search> {
    if rater.by_dps() {
        weapon_searches(rater, w)
    } else {
        stat_searches(rater, w)
    }
}

fn weapon_searches(rater: &Rater, w: &Wish) -> Vec<Search> {
    let sort = match w.focus {
        Focus::All => "dps",
        Focus::Phys => "pdps",
        Focus::Ele => "edps",
    };
    let by_dps = |query| Search { query, sort, descending: true, strength: 0 };
    // weapons with damage that is not part of the DPS number; levels at least like now
    let levels = rater.own_levels().max(1.0);
    let mut hidden: Vec<Value> = rater.level_stats().iter().filter_map(|t| filter(t, levels)).take(MAX_STATS - 2).collect();
    hidden.extend(filter("#% to critical damage bonus", 15.0));
    if w.focus != Focus::Phys {
        hidden.extend(filter("#% increased elemental damage with attacks", 40.0));
    }
    let mut out = vec![by_dps(w.query(w.budget_ex))];
    if !hidden.is_empty() {
        let mut q = w.query(w.budget_ex);
        q["stats"] = json!([count(1, hidden)]);
        out.push(by_dps(q));
    }
    // cheaper price ranges
    out.push(by_dps(w.query(w.budget_ex / 4.0)));
    out.push(by_dps(w.query(w.budget_ex / 16.0)));
    out
}

fn stat_searches(rater: &Rater, w: &Wish) -> Vec<Search> {
    let class = w.plan.item.class.as_str();
    let level = if w.character.level > 0 { w.character.level } else { 80 };
    let mut stats = wanted_stats(rater, class, level, w.aim);
    // skill levels on caster weapons and amulets can be worth more than everything else: ask for them separately
    let typical = stats.iter().filter(|s| !s.0.template.starts_with("# to level")).map(|s| s.2).next().unwrap_or(0.0);
    let (levels, rest): (Vec<_>, Vec<_>) = stats.drain(..).partition(|s| s.0.template.starts_with("# to level") && s.2 > typical * 1.5);
    let level_min = rater.own_levels();
    let levels: Vec<&SlotStat> = levels.into_iter().take(3).map(|s| s.0).collect();
    let stats: Vec<_> = rest.into_iter().take(MAX_STATS - levels.len()).collect();

    // how many decent rolls make up the own item plus the wanted improvement; a bit less, because offers
    // also have stats that are not in the list (asking for too many finds nothing at all)
    let mean = stats.iter().map(|s| s.2).sum::<f64>() / stats.len().max(1) as f64;
    let own = rater.own_mod_gain(w.aim) - if levels.is_empty() { 0.0 } else { rater.level_gain(level_min) };
    let need = if mean > 0.0 { ((own + w.percent) / mean - 0.7).round().max(1.0) as i32 } else { 1 };
    let top = (stats.len() as i32).clamp(1, 6);
    let need = need.clamp(if levels.is_empty() { 2.min(top) } else { 1 }, (top - 1).max(1));

    // the defences of the base should at least be comparable
    let base: serde_json::Map<String, Value> =
        w.plan.goals.iter().filter(|g| matches!(g.key, "ar" | "ev" | "es")).map(|g| (g.key.to_string(), json!({ "min": (g.value * 0.5).floor() }))).collect();

    let make = |n: i32, more_levels: f64| {
        let mut q = w.query(w.budget_ex);
        let mut groups = Vec::new();
        if !levels.is_empty() {
            groups.push(count(1, levels.iter().filter_map(|s| filter(s.template, (level_min + more_levels).max(1.0))).collect()));
        }
        if !stats.is_empty() {
            groups.push(count(n as usize, stats.iter().filter_map(|s| filter(s.0.template, s.1 * 0.9)).collect()));
        }
        if !groups.is_empty() {
            q["stats"] = json!(groups);
        }
        if !base.is_empty() {
            q["filters"]["equipment_filters"] = json!({ "filters": base });
        }
        Search { query: q, sort: "price", descending: false, strength: n + more_levels as i32 * 2 }
    };
    // the cheapest that are good enough, then the cheapest that are better still
    let mut out = vec![make(need, 0.0)];
    if !levels.is_empty() {
        out.push(make(need, 1.0));
    }
    if need < top {
        out.push(make(need + 1, 0.0));
    }
    if need > 1 {
        out.push(make(need - 1, 0.0));
    }
    if need + 1 < top {
        out.push(make(need + 2, 0.0));
    }
    out
}

/// Whether the next search can find anything after one of this strength found only `total` offers.
pub fn worth_it(next: &Search, done: &[(i32, u32)]) -> bool {
    done.iter().all(|(strength, total)| next.strength == 0 || *total >= 3 || next.strength < *strength)
}

// ------------------------------------------------------------------ choice

#[derive(Clone, Debug)]
pub struct Deal {
    /// index into the listings
    pub listing: usize,
    pub gear: Gear,
    pub score: Score,
    /// better than the own item, in %: altogether, damage, survival
    pub gain: f64,
    pub damage: f64,
    pub survival: f64,
    pub price: f64,
    /// cheaper than offers that are about as good, in %
    pub below: Option<f64>,
    pub tip: bool,
}

/// Compares one listing with the own item.
pub fn compare(rater: &Rater, own: &Score, l: &Listing, class: &str, aim: Aim) -> (Gear, Score, [f64; 3]) {
    let gear = Gear::from_listing(&l.details, class);
    let s = rater.score(&gear);
    let pct = |new: f64, old: f64| if old > 0.0 { (new / old - 1.0) * 100.0 } else { 0.0 };
    let gains = [pct(s.total(aim), own.total(aim)), pct(s.damage, own.damage), pct(s.survival, own.survival)];
    (gear, s, gains)
}

/// The offers worth a look, cheapest first: at least `percent` better than the own item and better than
/// everything that costs less. `price`: listing -> value in one common currency.
pub fn pick(rater: &Rater, listings: &[Listing], class: &str, aim: Aim, percent: f64, price: impl Fn(&Listing) -> Option<f64>) -> Vec<Deal> {
    const MAX: usize = 12;
    let own = rater.own_score();
    if own.total(aim) <= 0.0 {
        return Vec::new();
    }
    // weapons differ a lot, a ring only by a few percent
    let (step, alike) = if rater.by_dps() { (0.5, 20.0) } else { (0.2, 5.0) };
    let mut seen = std::collections::HashSet::new();
    let mut all: Vec<Deal> = listings
        .iter()
        .enumerate()
        .filter(|(_, l)| l.details.id.is_empty() || seen.insert(l.details.id.clone()))
        .filter_map(|(i, l)| {
            let price = price(l).filter(|p| *p > 0.0)?;
            let (gear, score, [gain, damage, survival]) = compare(rater, &own, l, class, aim);
            Some(Deal { listing: i, gear, score, gain, damage, survival, price, below: None, tip: false })
        })
        .collect();
    let others: Vec<(f64, f64)> = all.iter().map(|d| (d.gain, d.price)).collect();
    for (i, d) in all.iter_mut().enumerate() {
        let mut p: Vec<f64> =
            others.iter().enumerate().filter(|(j, o)| *j != i && (d.gain - alike / 7.0..=d.gain + alike).contains(&o.0)).map(|(_, o)| o.1).collect();
        if p.len() >= 4 {
            p.sort_by(f64::total_cmp);
            d.below = Some((1.0 - d.price / p[p.len() / 2]) * 100.0).filter(|b| *b >= 10.0);
        }
    }
    let order = |a: &Deal, b: &Deal| a.price.total_cmp(&b.price).then(b.gain.total_cmp(&a.gain));
    all.retain(|d| d.gain >= percent);
    all.sort_by(order);
    // best so far = nothing cheaper is as good; a second round fills up short lists
    let mut out: Vec<Deal> = Vec::new();
    for _ in 0..2 {
        let mut best = f64::MIN;
        let (mut take, mut rest) = (Vec::new(), Vec::new());
        for d in all {
            if d.gain > best + step {
                best = d.gain;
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
    out.sort_by(order);
    // long list: drop the steps that bring the least
    while out.len() > MAX {
        let i = (1..out.len() - 1).min_by(|&a, &b| (out[a].gain - out[a - 1].gain).total_cmp(&(out[b].gain - out[b - 1].gain)));
        out.remove(i.unwrap_or(0));
    }
    if let Some(d) = out.iter_mut().filter(|d| d.below.is_some_and(|b| b >= 25.0)).max_by(|a, b| a.below.unwrap_or(0.0).total_cmp(&b.below.unwrap_or(0.0))) {
        d.tip = true;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::item;
    use crate::rating::tests::{rater, BOW, RING};
    use crate::trade::ListingDetails;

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
                values: if dps > 0.0 { vec![("dps", dps), ("pdps", dps), ("edps", 0.0), ("aps", 1.1), ("crit", 5.0)] } else { vec![] },
                mods: mods.iter().map(|s| s.to_string()).collect(),
                ..Default::default()
            },
        }
    }

    #[test]
    fn picks_only_offers_worth_their_price() {
        let r = rater(BOW, "");
        let mut list = vec![
            offer(10.0, 400.0, &[]),
            offer(20.0, 390.0, &[]), // dearer and weaker
            offer(30.0, 500.0, &[]),
            offer(5.0, 230.0, &[]), // weaker than the own bow
        ];
        let run = |list: &[Listing], percent| pick(&r, list, "Bows", Aim::Damage, percent, |l| Some(l.amount));
        assert_eq!(run(&list, 0.0).iter().map(|d| d.price).collect::<Vec<_>>(), [10.0, 20.0, 30.0]);
        for i in 0..6 {
            list.push(offer(40.0 + i as f64, 410.0 + 10.0 * i as f64, &[]));
        }
        let deals = run(&list, 0.0);
        assert!(deals.iter().all(|d| d.price != 5.0));
        assert!(deals[0].tip && deals[0].below.unwrap() > 70.0);
        assert!(deals.iter().skip(1).all(|d| !d.tip));
        assert!(run(&list, 300.0).is_empty());
    }

    #[test]
    fn rings_are_compared_by_need() {
        let r = rater(RING, "");
        let list = [
            offer(10.0, 0.0, &["+30% to Cold Resistance", "+80 to maximum Life"]),
            offer(5.0, 0.0, &["+50 to maximum Mana"]),
            offer(20.0, 0.0, &["+30% to Cold Resistance", "+80 to maximum Life", "Adds 5 to 30 Lightning Damage to Attacks"]),
        ];
        let deals = pick(&r, &list, "Rings", Aim::Balanced, 0.0, |l| Some(l.amount));
        assert_eq!(deals.iter().map(|d| d.price).collect::<Vec<_>>(), [10.0, 20.0]);
        assert!(deals[0].damage.abs() < 1e-6 && deals[0].survival > 3.0 && deals[1].damage > 3.0);
    }

    #[test]
    fn knows_the_stats_of_every_slot() {
        for class in ["Rings", "Amulets", "Belts", "Helmets", "Gloves", "Boots", "Body Armours", "Quivers", "Shields", "Foci", "Wands", "Staves"] {
            assert!(!slot_stats(class).is_empty(), "{class}");
        }
        assert!(slot_stats("Life Flasks").is_empty());
        let r = rater(RING, "");
        let best = wanted_stats(&r, "Rings", 74, Aim::Survival);
        // cold is the lowest resistance, all of them and life are worth it; damage is not
        assert!(best.iter().any(|s| s.0.template == "#% to cold resistance" && s.1 >= 20.0));
        assert!(best.iter().all(|s| !s.0.template.contains("damage to attacks")));
        assert!(wanted_stats(&r, "Rings", 74, Aim::Damage).iter().all(|s| !s.0.template.contains("resistance")));
        // "Damage" for the bow's quiver: attack bonuses, no spells
        let q = wanted_stats(&r, "Quivers", 74, Aim::Damage);
        assert!(q.len() >= 3 && q.iter().all(|s| !s.0.template.contains("spell")));
    }

    fn strength(strength: i32) -> Search {
        Search { query: Value::Null, sort: "price", descending: false, strength }
    }

    #[test]
    fn skips_hopeless_searches() {
        assert!(worth_it(&strength(4), &[(3, 50)]));
        assert!(!worth_it(&strength(4), &[(3, 1)]));
        assert!(worth_it(&strength(2), &[(3, 1)]));
        assert!(worth_it(&strength(0), &[(0, 0)]));
    }

    /// `cargo test -- --ignored live_deals --nocapture` (LEAGUE=, ITEM=<file>, SKILL=): one click on the
    /// button. Costs AUTO_SEARCHES searches of the user's limit!
    #[test]
    #[ignore]
    fn live_deals() {
        let league = std::env::var("LEAGUE").unwrap_or("Standard".into());
        let text = std::env::var("ITEM").ok().and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or(BOW.into());
        let r = rater(&text, &std::env::var("SKILL").unwrap_or_default());
        let ch = Character { level: 74, strength: 66, dexterity: 159, intelligence: 62 };
        let it = item::parse(&text).unwrap();
        let class = it.class.clone();
        let aim = r.aim(Aim::Balanced);
        let plan = Plan::new(it, 10.0);
        let wish = Wish { plan: &plan, character: &ch, status: "securable", focus: Focus::All, aim, percent: 3.0, budget_ex: 135.0 };
        let mut all = Vec::new();
        let mut totals = Vec::new();
        for s in searches(&r, &wish) {
            if totals.len() == AUTO_SEARCHES || !worth_it(&s, &totals) {
                continue;
            }
            println!("{} {}", s.strength, s.query["stats"]);
            let res = trade::search_sorted(&league, s.query, s.sort, s.descending, TAKE, None).expect("search failed");
            println!("{} total, {} fetched", res.total, res.listings.len());
            totals.push((s.strength, res.total));
            all.extend(res.listings);
        }
        println!("own {:?} {:?}", r.own_score(), r.parts(&r.own, aim));
        let price = |l: &Listing| match l.currency.as_str() {
            "exalted" => Some(l.amount),
            "divine" => Some(l.amount * 135.0),
            "chaos" => Some(l.amount * 1.5),
            _ => None,
        };
        for d in pick(&r, &all, &class, aim, 0.0, price) {
            let l = &all[d.listing];
            println!(
                "{}{} {} | {} {} | {:+.1}% (dmg {:+.1}, surv {:+.1}) | below {:?} | {:?}",
                if d.tip { "TIP " } else { "" },
                l.amount,
                l.currency,
                l.details.name,
                l.details.base,
                d.gain,
                d.damage,
                d.survival,
                d.below.map(|b| b.round()),
                r.parts(&d.gear, aim).into_iter().take(4).collect::<Vec<_>>()
            );
        }
    }
}
