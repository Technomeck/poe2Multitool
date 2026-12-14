//! Preiswecker: watches Currency-Exchange rates (poe.ninja) in the background and pops up a small
//! no-focus overlay (plus a system sound) as soon as a wished rate is reached.
//!
//! poe.ninja gets the exchange data from GGG as hourly aggregates, so checking every few minutes
//! is plenty. Each check loads only the categories the alerts need (usually one request).

use crate::controller::{Msg, Shared, View};
use crate::economy::{self, EconomyData};
use crate::http;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// How often the rates are fetched while at least one alert is active.
pub const CHECK_EVERY: Duration = Duration::from_secs(5 * 60);
/// The notification overlay hides itself after this long.
const TOAST_FOR: Duration = Duration::from_secs(45);

/// Currencies you can pay with / get paid in (trade ids as in `trade::currency_name`).
pub const PAY_CURRENCIES: &[&str] = &["exalted", "chaos", "divine"];

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum Side {
    /// alarm when one item costs at most the target
    #[default]
    Buy,
    /// alarm when one item is worth at least the target
    Sell,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PriceAlert {
    pub id: u64,
    /// the item to buy or sell, e.g. "Chaos Orb"
    pub item: String,
    /// paid with / sold for: "exalted" | "chaos" | "divine"
    pub currency: String,
    pub side: Side,
    /// wished price of one `item`, in `currency`
    pub target: f64,
    pub enabled: bool,
    /// notified already; armed again once the rate is no longer reached
    pub fired: bool,
    /// unix time of the last notification
    pub fired_at: u64,
}

impl Default for PriceAlert {
    fn default() -> Self {
        Self {
            id: 0,
            item: "Chaos Orb".into(),
            currency: "exalted".into(),
            side: Side::Buy,
            target: 1.0,
            enabled: true,
            fired: false,
            fired_at: 0,
        }
    }
}

impl PriceAlert {
    pub fn is_met(&self, price: f64) -> bool {
        match self.side {
            Side::Buy => price <= self.target,
            Side::Sell => price >= self.target,
        }
    }
}

/// A reached alert, as shown in the notification.
#[derive(Clone, Debug)]
pub struct Fired {
    pub alert: PriceAlert,
    /// price of one item in the alert's currency at that moment
    pub price: f64,
}

/// Latest Divine values from the alert checks (fresher than the 30 min economy cache).
#[derive(Default, Clone)]
pub struct Rates {
    /// lowercase item name -> value in Divine Orbs
    pub div: HashMap<String, f64>,
    pub checked_at: u64,
    pub error: Option<String>,
}

#[derive(Default)]
pub struct Alerts {
    list: Mutex<Vec<PriceAlert>>,
    rates: Mutex<Rates>,
    /// reached alerts the user has not dismissed yet (shown in the overlay / dashboard banner)
    toast: Mutex<Vec<Fired>>,
    /// when the notification overlay was put on screen
    shown_at: Mutex<Option<Instant>>,
    /// set to run a check right away (alert added/changed, league changed)
    wake: (Mutex<bool>, Condvar),
}

fn path() -> std::path::PathBuf {
    crate::settings::data_dir().join("alerts.json")
}

impl Alerts {
    pub fn load() -> Self {
        let list: Vec<PriceAlert> =
            std::fs::read_to_string(path()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        Self { list: Mutex::new(list), ..Default::default() }
    }

    fn save(list: &[PriceAlert]) {
        if let Ok(json) = serde_json::to_string_pretty(list) {
            let tmp = path().with_extension("json.tmp");
            if std::fs::write(&tmp, json).is_ok() {
                let _ = std::fs::rename(&tmp, path());
            }
        }
    }

    pub fn list(&self) -> Vec<PriceAlert> {
        self.list.lock().unwrap().clone()
    }

    pub fn rates(&self) -> Rates {
        self.rates.lock().unwrap().clone()
    }

    pub fn toast(&self) -> Vec<Fired> {
        self.toast.lock().unwrap().clone()
    }

    pub fn add(&self, mut a: PriceAlert) {
        let mut list = self.list.lock().unwrap();
        a.id = list.iter().map(|x| x.id).max().unwrap_or(0) + 1;
        a.fired = false;
        list.push(a);
        Self::save(&list);
        drop(list);
        self.check_now();
    }

    pub fn remove(&self, id: u64) {
        let mut list = self.list.lock().unwrap();
        list.retain(|a| a.id != id);
        Self::save(&list);
        drop(list);
        self.toast.lock().unwrap().retain(|f| f.alert.id != id);
    }

    pub fn set_enabled(&self, id: u64, on: bool) {
        let mut list = self.list.lock().unwrap();
        if let Some(a) = list.iter_mut().find(|a| a.id == id) {
            a.enabled = on;
            // switched on again: notify again if the rate is (still) reached
            a.fired = false;
        }
        Self::save(&list);
        drop(list);
        if on {
            self.check_now();
        }
    }

    /// Runs a check right away (instead of waiting for the next interval).
    pub fn check_now(&self) {
        *self.wake.0.lock().unwrap() = true;
        self.wake.1.notify_all();
    }

    /// Value of one `name` in Divine Orbs: alert check rates first, then the economy data.
    pub fn div_value(&self, name: &str, eco: Option<&EconomyData>) -> Option<f64> {
        if name.eq_ignore_ascii_case("Divine Orb") {
            return Some(1.0);
        }
        let key = name.to_lowercase();
        if let Some(&v) = self.rates.lock().unwrap().div.get(&key) {
            return Some(v);
        }
        eco.and_then(|e| e.find(name)).map(|e| e.div).filter(|&v| v > 0.0)
    }

    /// Current price of one alert item in the alert's currency.
    pub fn price(&self, a: &PriceAlert, eco: Option<&EconomyData>) -> Option<f64> {
        let cur = crate::trade::currency_name(&a.currency)?;
        let item = self.div_value(&a.item, eco)?;
        let pay = self.div_value(cur, eco)?;
        (pay > 0.0).then(|| item / pay)
    }

    /// The user closed the notification.
    pub fn dismiss(&self, sh: &Shared) {
        self.toast.lock().unwrap().clear();
        *self.shown_at.lock().unwrap() = None;
        let (view, visible) = *sh.view.lock().unwrap();
        if visible && view == View::Alert {
            sh.hide();
        }
    }

    /// Shows a sample notification with the first alert (or a made-up one).
    pub fn test_toast(&self, sh: &Shared) {
        let eco = sh.economy.get();
        let alert = self.list().into_iter().next().unwrap_or_default();
        let price = self.price(&alert, eco.as_deref()).unwrap_or(alert.target);
        self.toast.lock().unwrap().push(Fired { alert, price });
        beep();
        // the test button sits in the dashboard: show the overlay right away, on top of the game
        *self.shown_at.lock().unwrap() = Some(Instant::now());
        sh.show(View::Alert, None);
    }
}

/// Background thread: fetch rates every few minutes, compare, notify.
pub fn spawn(sh: Arc<Shared>) {
    std::thread::Builder::new()
        .name("alerts".into())
        .spawn(move || {
            let al = sh.alerts.clone();
            let mut last_check: Option<Instant> = None;
            loop {
                // sleep in short steps: hides the overlay on time and shows waiting notifications
                let woken = {
                    let guard = al.wake.0.lock().unwrap();
                    let (mut g, _) = al.wake.1.wait_timeout_while(guard, Duration::from_secs(3), |w| !*w).unwrap();
                    std::mem::replace(&mut *g, false)
                };
                let due = woken || last_check.is_none_or(|t| t.elapsed() >= CHECK_EVERY);
                let league = sh.settings.read().unwrap().league.clone();
                let active = al.list.lock().unwrap().iter().any(|a| a.enabled);
                if due && active && !league.is_empty() {
                    last_check = Some(Instant::now());
                    check(&sh, &league);
                }
                present(&sh);
            }
        })
        .expect("alerts thread");
}

fn check(sh: &Arc<Shared>, league: &str) {
    let al = &sh.alerts;
    let eco = sh.economy.get();
    // categories the active alerts need; "Currency" always (Divine/Exalted/Chaos rates)
    let mut types: Vec<String> = vec!["Currency".into()];
    for a in al.list.lock().unwrap().iter().filter(|a| a.enabled) {
        if let Some(e) = eco.as_deref().and_then(|e| e.find(&a.item)) {
            if economy::EXCHANGE_TYPES.contains(&e.category.as_str()) && !types.contains(&e.category) {
                types.push(e.category.clone());
            }
        }
    }
    let mut rates = Rates { checked_at: http::now_secs(), ..Default::default() };
    for ty in &types {
        match economy::fetch_exchange(league, ty) {
            Ok((core, entries)) => {
                if let Some((ex, chaos)) = core {
                    rates.div.insert("exalted orb".into(), 1.0 / ex);
                    if chaos > 0.0 {
                        rates.div.insert("chaos orb".into(), 1.0 / chaos);
                    }
                }
                for e in entries {
                    rates.div.insert(e.name.to_lowercase(), e.div);
                }
            }
            Err(e) => {
                log::warn!("price alerts: {ty}: {e}");
                rates.error = Some(e);
            }
        }
    }
    if rates.div.is_empty() {
        // keep the previous rates, just show the error
        al.rates.lock().unwrap().error = rates.error;
        sh.send(Msg::Repaint);
        return;
    }
    *al.rates.lock().unwrap() = rates;

    let mut fired = Vec::new();
    {
        let mut list = al.list.lock().unwrap();
        let mut changed = false;
        for a in list.iter_mut().filter(|a| a.enabled) {
            let Some(price) = al.price(a, eco.as_deref()) else { continue };
            let met = a.is_met(price);
            if met && !a.fired {
                a.fired = true;
                a.fired_at = http::now_secs();
                fired.push(Fired { alert: a.clone(), price });
                changed = true;
                log::info!("price alert {}: 1 {} = {price:.4} {} (target {})", a.id, a.item, a.currency, a.target);
            } else if !met && a.fired {
                a.fired = false; // armed again for the next time the rate gets there
                changed = true;
            }
        }
        if changed {
            Alerts::save(&list);
        }
    }
    if !fired.is_empty() {
        let mut toast = al.toast.lock().unwrap();
        toast.retain(|t| !fired.iter().any(|f| f.alert.id == t.alert.id));
        toast.extend(fired);
        drop(toast);
        *al.shown_at.lock().unwrap() = None;
        beep();
    }
    sh.send(Msg::Repaint);
}

/// Puts waiting notifications on screen without getting in the way: never on top of another
/// overlay (price check, ritual …) - those come first, the notification waits until they close.
/// With the dashboard open it shows as a banner there instead.
fn present(sh: &Shared) {
    let al = &sh.alerts;
    if al.toast.lock().unwrap().is_empty() {
        return;
    }
    let (view, visible) = *sh.view.lock().unwrap();
    let mut shown_at = al.shown_at.lock().unwrap();
    match (visible, view) {
        (true, View::Alert) => {
            if shown_at.is_none() {
                // a new alert arrived while the notification was open: restart its timer
                *shown_at = Some(Instant::now());
            } else if shown_at.is_some_and(|t| t.elapsed() >= TOAST_FOR) {
                // nobody clicked it: hide the overlay, the alert stays marked on the Preiswecker page
                *shown_at = None;
                drop(shown_at);
                al.toast.lock().unwrap().clear();
                sh.hide();
            }
        }
        (false, _) => {
            *shown_at = Some(Instant::now());
            drop(shown_at);
            sh.show(View::Alert, None);
        }
        // dashboard: banner (drawn by the UI); other overlays: wait until they close
        _ => {}
    }
}

/// Windows "information" sound (asynchronous, mixed with the game audio).
fn beep() {
    use windows::Win32::System::Diagnostics::Debug::MessageBeep;
    use windows::Win32::UI::WindowsAndMessaging::MB_ICONASTERISK;
    unsafe {
        let _ = MessageBeep(MB_ICONASTERISK);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buy_and_sell_thresholds() {
        let buy = PriceAlert { side: Side::Buy, target: 2.0, ..Default::default() };
        assert!(buy.is_met(1.9));
        assert!(buy.is_met(2.0));
        assert!(!buy.is_met(5.4));
        let sell = PriceAlert { side: Side::Sell, target: 6.0, ..Default::default() };
        assert!(sell.is_met(6.2));
        assert!(!sell.is_met(5.4));
    }

    /// LEAGUE=... cargo test live_alert_check -- --ignored --nocapture (one poe.ninja request)
    #[test]
    #[ignore]
    fn live_alert_check() {
        let league = std::env::var("LEAGUE").unwrap_or_else(|_| "Standard".into());
        let (core, entries) = economy::fetch_exchange(&league, "Currency").unwrap();
        let al = Alerts::default();
        {
            let mut r = al.rates.lock().unwrap();
            let (ex, chaos) = core.unwrap();
            r.div.insert("exalted orb".into(), 1.0 / ex);
            r.div.insert("chaos orb".into(), 1.0 / chaos);
            for e in entries {
                r.div.insert(e.name.to_lowercase(), e.div);
            }
        }
        let a = PriceAlert { item: "Chaos Orb".into(), currency: "exalted".into(), target: 2.0, ..Default::default() };
        let p = al.price(&a, None).unwrap();
        println!("1 Chaos Orb = {p:.3} ex -> alarm at <= 2 ex: {}", a.is_met(p));
        let d = PriceAlert { item: "Divine Orb".into(), currency: "exalted".into(), ..Default::default() };
        println!("1 Divine Orb = {:.1} ex", al.price(&d, None).unwrap());
        let alch = PriceAlert { item: "Orb of Alchemy".into(), currency: "chaos".into(), ..Default::default() };
        println!("1 Orb of Alchemy = {:.3} chaos", al.price(&alch, None).unwrap());
    }

    #[test]
    fn price_in_pay_currency() {
        // 1 div = 114.8 ex = 21.42 chaos  ->  1 chaos = 5.36 ex
        let al = Alerts::default();
        {
            let mut r = al.rates.lock().unwrap();
            r.div.insert("exalted orb".into(), 1.0 / 114.8);
            r.div.insert("chaos orb".into(), 1.0 / 21.42);
        }
        let a = PriceAlert { item: "Chaos Orb".into(), currency: "exalted".into(), ..Default::default() };
        let p = al.price(&a, None).unwrap();
        assert!((p - 5.359).abs() < 0.01, "{p}");
        let d = PriceAlert { item: "Divine Orb".into(), currency: "chaos".into(), ..Default::default() };
        assert!((al.price(&d, None).unwrap() - 21.42).abs() < 1e-6);
    }
}
