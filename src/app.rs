//! egui UI: one borderless window that is either the dashboard (normal app window) or a
//! small always-on-top overlay next to the game. Hidden when not in use = no rendering cost.

use crate::controller::{self, Msg, RevealHit, Shared, View};
use crate::economy::{Economy, EconomyData};
use crate::deals;
use crate::gamedata::{self, Recipe, EMOTIONS};
use crate::hotkeys::{self, Action, Hotkey};
use crate::icons::Icons;
use crate::item::{self, Item};
use crate::rating::{self, Aim, Focus, Rater};
use crate::settings::Settings;
use crate::theme::{self, *};
use crate::trade::{self, StatFilter, TradeResult};
use crate::updater::{self, UpdateInfo};
use crate::upgrade;
use crate::win::{self, Hwnd};
use eframe::egui::{self, Align, Color32, Layout, RichText, Sense, Stroke};
use std::cell::RefCell;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// "PoE2 MultiTool", or "PoE2 MultiTool BETA memmo" for an RC build (so testers see which one runs).
pub fn window_title() -> &'static str {
    static TITLE: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| match updater::RC {
        Some(rc) => format!("PoE2 MultiTool BETA {rc}"),
        None => "PoE2 MultiTool".into(),
    });
    &TITLE
}

thread_local! {
    /// The tray icon lives on the UI thread; kept here so the tray "Beenden" handler can remove it.
    static TRAY: RefCell<Option<tray_icon::TrayIcon>> = const { RefCell::new(None) };
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Overview,
    Price,
    Upgrade,
    Economy,
    Ritual,
    Runes,
    Essences,
    Reveal,
    Instill,
    Settings,
}

enum TradeState {
    Idle,
    Loading,
    Done(TradeResult),
    Error(String),
}

struct PriceState {
    id: u64,
    item: Item,
    filters: Vec<StatFilter>,
    equip: Vec<trade::EquipFilter>,
    filters_ready: bool,
    margin: f32,
    trade: TradeState,
    trade_req: u64,
    /// query of the last API search (to reuse its search id for "Trade öffnen")
    searched: Option<serde_json::Value>,
    /// non-uniques: search the exact base type instead of the item category
    exact_base: bool,
}

impl PriceState {
    /// "Valuable": good tiers + the item's main property (DPS / defences); uniques by name only.
    fn select_valuable(&mut self) {
        let unique = self.item.rarity == item::Rarity::Unique;
        for f in &mut self.filters {
            f.enabled = match f.tier {
                Some(t) => t <= 2,
                None => !unique && matches!(f.kind, item::ModKind::Explicit | item::ModKind::Fractured | item::ModKind::Desecrated),
            };
        }
        for e in &mut self.equip {
            // uniques are priced by name; their base defences/DPS hardly matter
            e.enabled = !unique && matches!(e.key, "dps" | "ar" | "ev" | "es");
        }
    }

    fn select_all(&mut self, on: bool) {
        self.filters.iter_mut().for_each(|f| f.enabled = on);
        self.equip.iter_mut().for_each(|f| f.enabled = on);
    }
}

/// Progress and results of the bargain finder for one item.
#[derive(Default)]
struct Hunt {
    req: u64,
    /// search that is running (1 = first)
    running: Option<usize>,
    found: Vec<trade::Listing>,
    /// searches done or skipped, out of `steps`
    done: usize,
    steps: usize,
    /// (strength, hits) of the finished searches
    totals: Vec<(i32, u32)>,
    error: Option<String>,
    /// what was searched for, to notice changed settings
    key: Option<serde_json::Value>,
    started: Option<Instant>,
}

/// "Upgrade Item": the search plan for the copied item and its results.
struct UpgradeState {
    id: u64,
    plan: upgrade::Plan,
    /// the mods are known (the first search needs the trade site's stat list)
    ready: bool,
    trade: TradeState,
    trade_req: u64,
    searched: Option<serde_json::Value>,
    hunt: Hunt,
}

enum UpdateUi {
    None,
    Available(UpdateInfo),
    Downloading(UpdateInfo, Arc<AtomicU32>),
    Error(String),
}

pub struct App {
    sh: Arc<Shared>,
    rx: Receiver<Msg>,
    view: View,
    page: Page,
    icons: Icons,
    price: Option<PriceState>,
    price_history: Vec<Item>,
    price_compact: bool,
    price_show_filters: bool,
    price_show_history: bool,
    trade_status: &'static str,
    upgrade: Option<UpgradeState>,
    /// "at least x % better", kept for the next item
    upgrade_percent: f32,
    /// Upgrade Item shows the bargain finder (else: own filters)
    upgrade_deals: bool,
    deal_focus: Focus,
    deal_aim: Aim,
    /// "at least x % better" of the bargain finder for rings, armour etc.
    deal_percent: f32,
    /// recent searches: the same one again costs no request
    trade_cache: Vec<(String, serde_json::Value, Instant, TradeResult)>,
    /// feedback of the last character panel scan: (text, ok)
    character_note: Option<(String, bool)>,
    /// our overlay has the keyboard because the user types a number
    overlay_typing: bool,
    next_trade_req: u64,
    reveal: Option<Result<Vec<RevealHit>, String>>,
    ritual: Option<Result<crate::ritual::ScanResult, String>>,
    ritual_progress: Option<(usize, usize)>,
    /// value currency of the Ritual overlay ("divine" / "exalted" / "chaos")
    ritual_unit: &'static str,

    runes: Option<(Result<crate::runes::RuneScan, String>, win::Rect)>,
    scan_note: Option<(View, String)>,
    leagues: Vec<String>,
    update: UpdateUi,
    update_status: Option<String>,
    draft: Settings,
    hotkey_errors: Vec<String>,
    search_ritual: String,
    search_runes: String,
    essences: Option<(Result<crate::essences::EssenceScan, String>, win::Rect)>,
    search_essences: String,
    search_instill: String,
    instill_by_emotion: bool,
    instill_pick: [Option<u8>; 3],
    paste_text: String,
    first_frame: bool,
    eco_view: EcoView,
    /// hotkey row currently waiting for a key press, and its start time
    hk_record: Option<(usize, Instant)>,
    /// feedback below the hotkey rows: (row, text, is_error)
    hk_msg: Option<(usize, String, bool)>,
    /// title-bar move / edge resize in progress
    win_drag: Option<WinDrag>,
    game_running: bool,
    last_game_check: Instant,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, settings: Settings) -> Self {
        let ctx = cc.egui_ctx.clone();
        let hwnd = own_hwnd(cc);
        win::set_own_hwnd(hwnd);
        theme::apply(&ctx, settings.overlay_scale);

        let economy = Arc::new(Economy::default());
        let (tx, rx) = channel();
        let sh = Arc::new(Shared::new(hwnd, settings.clone(), economy.clone(), tx, ctx.clone()));

        // hotkeys -> controller thread
        let (atx, arx) = channel::<Action>();
        hotkeys::start(atx);
        let hotkey_errors = apply_hotkeys(&settings);
        controller::spawn(sh.clone(), arx);

        // a second start of the exe just brings up our dashboard
        let sh_act = sh.clone();
        win::spawn_activation_listener(move || sh_act.show(View::Dashboard, None));

        TRAY.with(|t| *t.borrow_mut() = build_tray(sh.clone()));

        // background: leagues, prices, update check
        {
            let sh = sh.clone();
            std::thread::spawn(move || match crate::economy::fetch_leagues() {
                Ok(l) => sh.send(Msg::Leagues(l)),
                Err(e) => log::warn!("leagues: {e}"),
            });
        }
        if !settings.league.is_empty() {
            let sh2 = sh.clone();
            economy.ensure(&settings.league, move || sh2.send(Msg::Repaint));
        }
        // dev helper: POE2MT_DEMO_UPDATE=<markdown file> shows the update dialog with these notes
        if let Ok(path) = std::env::var("POE2MT_DEMO_UPDATE") {
            let notes = std::fs::read_to_string(path).unwrap_or_default();
            sh.send(Msg::Update(Ok(Some(UpdateInfo { version: "9.9.9".into(), notes, download_url: String::new(), size: 0 }))));
        }
        // dev helper: POE2MT_DEMO_PRICE=<item text file> opens the price check with that item
        if let Ok(path) = std::env::var("POE2MT_DEMO_PRICE") {
            if let Some(it) = std::fs::read_to_string(path).ok().and_then(|t| item::parse(&t)) {
                let sh = sh.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(4000));
                    controller::start_price_check(&sh, it, Some((1400, 500)));
                });
            }
        }
        // dev helper: the same for "Upgrade Item"
        if let Ok(path) = std::env::var("POE2MT_DEMO_UPGRADE") {
            if let Some(it) = std::fs::read_to_string(path).ok().and_then(|t| item::parse(&t)) {
                let sh = sh.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(4000));
                    controller::start_upgrade(&sh, it, Some((1400, 500)));
                });
            }
        }
        if settings.check_updates {
            let sh = sh.clone();
            std::thread::spawn(move || sh.send(Msg::Update(updater::check())));
        }

        Self {
            sh,
            rx,
            view: View::Dashboard,
            page: Page::Overview,
            icons: Icons::new(ctx),
            price: None,
            next_trade_req: 0,
            price_history: Vec::new(),
            price_compact: false,
            price_show_filters: true,
            price_show_history: false,
            trade_status: trade::STATUS_OPTIONS[0].0,
            upgrade: None,
            upgrade_percent: upgrade::DEFAULT_PERCENT,
            upgrade_deals: true,
            deal_focus: Focus::All,
            deal_aim: Aim::Balanced,
            deal_percent: 2.0,
            trade_cache: Vec::new(),
            overlay_typing: false,
            character_note: None,
            reveal: None,
            ritual: None,
            ritual_progress: None,
            ritual_unit: "exalted",

            runes: None,
            scan_note: None,
            leagues: Vec::new(),
            update: UpdateUi::None,
            update_status: None,
            draft: settings,
            hotkey_errors,
            search_ritual: String::new(),
            search_runes: String::new(),
            essences: None,
            search_essences: String::new(),
            search_instill: String::new(),
            instill_by_emotion: false,
            instill_pick: [None; 3],
            paste_text: String::new(),
            first_frame: true,
            eco_view: EcoView::default(),
            hk_record: None,
            hk_msg: None,
            win_drag: None,
            game_running: false,
            last_game_check: Instant::now() - Duration::from_secs(10),
        }
    }

    fn eco(&self) -> Option<Arc<EconomyData>> {
        self.sh.economy.get()
    }

    // ------------------------------------------------------------------ messages

    fn process_messages(&mut self, ctx: &egui::Context) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::SetView(v) => {
                    self.view = v;
                    if v == View::PriceCheck {
                        self.page = Page::Price;
                    }
                    if v == View::Upgrade {
                        self.page = Page::Upgrade;
                    }
                    self.overlay_typing = false;
                }
                Msg::PriceItem { id, item } => {
                    let stackable = item.is_stackable();
                    self.price_history.retain(|h| !(h.name == item.name && h.base == item.base));
                    self.price_history.insert(0, (*item).clone());
                    self.price_history.truncate(10);
                    self.price_show_history = false;
                    self.price = Some(PriceState {
                        id,
                        equip: trade::build_equip_filters(&item, trade::DEFAULT_MARGIN),
                        item: *item,
                        filters: Vec::new(),
                        filters_ready: stackable,
                        margin: trade::DEFAULT_MARGIN,
                        trade: TradeState::Idle,
                        trade_req: 0,
                        searched: None,
                        exact_base: false,
                    });
                    self.ensure_economy();
                }
                Msg::PriceFilters { id, filters } => {
                    if let Some(p) = &mut self.price {
                        if p.id == id {
                            p.filters = filters;
                            p.filters_ready = true;
                            p.select_valuable();
                            // always search: the listings show what players actually ask (e.g. "1 × Alchemy")
                            self.start_trade();
                        }
                    }
                }
                Msg::UpgradeItem { id, item } => {
                    self.character_note = None;
                    // rings, armour etc. are rated with the last weapon
                    if let Some(w) = rating::weapon_of(&item) {
                        self.draft.weapon = Some(w);
                    }
                    let supported = upgrade::supported(&item);
                    // the same item again within a few minutes: keep the results, they cost searches
                    let hunt = match self.upgrade.take() {
                        Some(u) if u.plan.item.name == item.name && u.plan.item.mods.len() == item.mods.len() && u.hunt.running.is_none() && u.hunt.started.is_some_and(|t| t.elapsed() < TRADE_CACHE_FOR) => u.hunt,
                        _ => Hunt::default(),
                    };
                    self.upgrade = Some(UpgradeState {
                        id,
                        plan: upgrade::Plan::new(*item, self.upgrade_percent),
                        ready: !supported,
                        trade: TradeState::Idle,
                        trade_req: 0,
                        searched: None,
                        hunt,
                    });
                    self.ensure_economy();
                }
                Msg::UpgradeMods { id, filters } => {
                    // without a character the results may be unusable: let the user enter it first
                    let known = self.draft.character.level > 0;
                    let hunting = self.upgrade_deals;
                    if let Some(u) = self.upgrade.as_mut().filter(|u| u.id == id) {
                        u.plan.set_mods(filters);
                        u.ready = true;
                        let deals_view = hunting && deals::supported(&u.plan.item);
                        let fresh = u.hunt.started.is_none();
                        if known && !deals_view {
                            self.start_upgrade_search();
                        } else if known && fresh && crate::ratelimit::budget().searches >= AUTO_HUNT_FROM {
                            self.start_hunt(false);
                        }
                    }
                }
                Msg::CharacterRead(None) => {
                    self.character_note = Some(("Charakterfenster nicht gefunden. Öffne es im Spiel (Taste C) und lass die linke Seite frei.".into(), false));
                }
                Msg::CharacterRead(Some((c, panel))) => {
                    let changed = self.draft.character != c;
                    self.draft.character = c;
                    self.draft.panel.update(&panel);
                    self.character_note = Some(("Werte aus dem Charakterfenster übernommen.".into(), true));
                    self.apply_settings(ctx);
                    let (view, visible) = *self.sh.view.lock().unwrap();
                    let wanted = self.upgrade.as_ref().is_some_and(|u| u.ready && upgrade::supported(&u.plan.item) && (changed || matches!(u.trade, TradeState::Idle)));
                    let hunting = self.upgrade_deals && self.upgrade.as_ref().is_some_and(|u| deals::supported(&u.plan.item));
                    if wanted && visible && view == View::Upgrade && !hunting && crate::ratelimit::budget().searches > AUTO_SEARCH_RESERVE {
                        self.start_upgrade_search();
                    }
                    // first reading: the bargain finder has waited for it
                    let waiting = self.upgrade.as_ref().is_some_and(|u| u.ready && u.hunt.started.is_none());
                    if waiting && hunting && visible && view == View::Upgrade && crate::ratelimit::budget().searches >= AUTO_HUNT_FROM {
                        self.start_hunt(false);
                    }
                }
                Msg::DealsStep { req, step } => {
                    if let Some(h) = self.hunt_mut(req) {
                        h.running = Some(step);
                    }
                }
                Msg::DealsPart { req, listings, total, strength } => {
                    if let Some(h) = self.hunt_mut(req) {
                        h.found.extend(listings);
                        h.totals.push((strength, total));
                    }
                }
                Msg::DealsDone { req, done, error } => {
                    if let Some(h) = self.hunt_mut(req) {
                        h.running = None;
                        h.done = done;
                        h.error = error;
                    }
                }
                Msg::UpgradeDone { req, result } => {
                    if let Some(u) = self.upgrade.as_mut().filter(|u| u.trade_req == req) {
                        if let (Ok(r), Some(q)) = (&result, &u.searched) {
                            remember(&mut self.trade_cache, &self.sh.settings.read().unwrap().league, q, r);
                        }
                        u.trade = match result {
                            Ok(r) => TradeState::Done(r),
                            Err(e) => TradeState::Error(e),
                        };
                    }
                }
                Msg::TradeDone { req, result } => {
                    if let Some(p) = &mut self.price {
                        if p.trade_req == req {
                            if let (Ok(r), Some(q)) = (&result, &p.searched) {
                                remember(&mut self.trade_cache, &self.sh.settings.read().unwrap().league, q, r);
                            }
                            p.trade = match result {
                                Ok(r) => TradeState::Done(r),
                                Err(e) => TradeState::Error(e),
                            };
                        }
                    }
                }
                Msg::Reveal(r) => self.reveal = Some(r),
                Msg::Runes(r, rect) => self.runes = Some((r, rect)),
                Msg::Essences(r, rect) => self.essences = Some((r, rect)),
                Msg::RitualProgress(d, t) => self.ritual_progress = Some((d, t)),
                Msg::Ritual(r) => {

                    self.ritual = Some(r);
                    self.ritual_progress = None;
                }

                Msg::ScanNote(v, s) => self.scan_note = Some((v, s)),
                Msg::Leagues(list) => {
                    self.leagues = list;
                    if self.draft.league.is_empty() || !self.leagues.contains(&self.draft.league) {
                        if let Some(l) = default_league(&self.leagues) {
                            if self.draft.league.is_empty() {
                                self.draft.league = l;
                            }
                        }
                    }
                    self.apply_settings(ctx);
                    self.ensure_economy();
                }
                Msg::Update(Ok(Some(info))) => {
                    self.update = UpdateUi::Available(info);
                    self.update_status = None;
                    let (_, visible) = *self.sh.view.lock().unwrap();
                    if !visible || self.view != View::Dashboard {
                        self.sh.show(View::Dashboard, None);
                    }
                }
                Msg::Update(Ok(None)) => {
                    self.update_status = updater::REPO.map(|_| "Du hast die neueste Version.".to_string());
                }
                Msg::Update(Err(e)) => self.update_status = Some(format!("Update-Prüfung fehlgeschlagen: {e}")),
                Msg::UpdateFailed(e) => self.update = UpdateUi::Error(e),
                Msg::Quit => quit(),
                Msg::Repaint => {}
            }
        }
    }

    fn ensure_economy(&self) {
        let league = self.sh.settings.read().unwrap().league.clone();
        if league.is_empty() {
            return;
        }
        let sh = self.sh.clone();
        self.sh.economy.ensure(&league, move || sh.send(Msg::Repaint));
    }

    fn start_trade(&mut self) {
        let Some(p) = &mut self.price else { return };
        self.next_trade_req += 1;
        let req = self.next_trade_req;
        p.trade_req = req;
        p.trade = TradeState::Loading;
        let query = trade::build_query(&p.item, &p.filters, &p.equip, self.trade_status, p.exact_base);
        p.searched = Some(query.clone());
        let item = p.item.clone();
        let league = self.sh.settings.read().unwrap().league.clone();
        if let Some(r) = recall(&self.trade_cache, &league, &query) {
            p.trade = TradeState::Done(r);
            return;
        }
        let eco = self.sh.economy.get();
        let sh = self.sh.clone();
        std::thread::spawn(move || {
            let started = Instant::now();
            let result = trade::search(&league, query, eco.as_deref());
            match &result {
                Ok(r) => log::info!("trade search '{}': {} total, {} listings in {:?}", item.name, r.total, r.listings.len(), started.elapsed()),
                Err(e) => log::warn!("trade search '{}' failed: {e}", item.name),
            }
            sh.send(Msg::TradeDone { req, result });
        });
    }

    fn start_upgrade_search(&mut self) {
        let Some(u) = &mut self.upgrade else { return };
        self.next_trade_req += 1;
        let req = self.next_trade_req;
        u.trade_req = req;
        u.trade = TradeState::Loading;
        let query = u.plan.query(&self.draft.character, self.trade_status);
        u.searched = Some(query.clone());
        let name = u.plan.item.name.clone();
        let league = self.sh.settings.read().unwrap().league.clone();
        if let Some(r) = recall(&self.trade_cache, &league, &query) {
            u.trade = TradeState::Done(r);
            return;
        }
        let eco = self.sh.economy.get();
        let sh = self.sh.clone();
        std::thread::spawn(move || {
            log::debug!("upgrade search '{name}': {query}");
            let result = trade::search(&league, query, eco.as_deref());
            match &result {
                Ok(r) => log::info!("upgrade search '{name}': {} total, {} listings", r.total, r.listings.len()),
                Err(e) => log::warn!("upgrade search '{name}' failed: {e}"),
            }
            sh.send(Msg::UpgradeDone { req, result });
        });
    }

    /// Highest price of the bargain hunt in Exalted Orbs; None while the exchange rates are unknown.
    fn deal_budget_ex(&self) -> Option<f64> {
        let s = &self.draft;
        if s.deal_unit == "exalted" {
            return Some(s.deal_budget);
        }
        let e = self.eco()?;
        let rate = unit_rate(&e, &s.deal_unit);
        (rate > 0.0).then(|| s.deal_budget / rate * e.ex_per_div)
    }

    fn hunt_mut(&mut self, req: u64) -> Option<&mut Hunt> {
        self.upgrade.as_mut().map(|u| &mut u.hunt).filter(|h| h.req == req)
    }

    /// Rates items for the slot of `plan` and the user's character.
    fn rater(&self, plan: &upgrade::Plan) -> Rater {
        let s = &self.draft;
        Rater::new(&plan.item, plan.worn, s.character.level, &s.panel, s.weapon.as_ref(), &s.main_skill, self.deal_focus)
    }

    /// Runs the first searches of a bargain hunt (or with `more` the next one) in the background.
    fn start_hunt(&mut self, more: bool) {
        let Some(budget_ex) = self.deal_budget_ex() else { return };
        let Some(mut u) = self.upgrade.take() else { return };
        let rater = self.rater(&u.plan);
        let aim = rater.aim(self.deal_aim);
        let percent = if rater.by_dps() { u.plan.percent } else { self.deal_percent } as f64;
        let wish = deals::Wish { plan: &u.plan, character: &self.draft.character, status: self.trade_status, focus: self.deal_focus, aim, percent, budget_ex };
        let list = deals::searches(&rater, &wish);
        self.next_trade_req += 1;
        let req = self.next_trade_req;
        if !more {
            u.hunt = Hunt { key: Some(self.hunt_key(&u.plan, budget_ex)), ..Default::default() };
        }
        let from = u.hunt.done;
        let want = if more { 1 } else { deals::AUTO_SEARCHES };
        u.hunt.req = req;
        u.hunt.running = Some(1);
        u.hunt.steps = list.len();
        u.hunt.error = None;
        u.hunt.started = Some(Instant::now());
        let mut totals = u.hunt.totals.clone();
        let name = u.plan.item.name.clone();
        self.upgrade = Some(u);

        let league = self.sh.settings.read().unwrap().league.clone();
        let eco = self.sh.economy.get();
        let sh = self.sh.clone();
        std::thread::spawn(move || {
            let (mut done, mut ran, mut error) = (from, 0, None);
            for s in list.into_iter().skip(from) {
                if ran == want {
                    break;
                }
                if !deals::worth_it(&s, &totals) {
                    done += 1;
                    continue;
                }
                ran += 1;
                sh.send(Msg::DealsStep { req, step: ran });
                log::debug!("bargain hunt '{name}' {}: {}", done + 1, s.query);
                match trade::search_sorted(&league, s.query, s.sort, s.descending, deals::TAKE, eco.as_deref()) {
                    Ok(r) => {
                        log::info!("bargain hunt '{name}' {}: {} total, {} listings", done + 1, r.total, r.listings.len());
                        totals.push((s.strength, r.total));
                        done += 1;
                        sh.send(Msg::DealsPart { req, listings: r.listings, total: r.total, strength: s.strength });
                    }
                    Err(e) => {
                        log::warn!("bargain hunt '{name}' {}: {e}", done + 1);
                        error = Some(e);
                        break;
                    }
                }
            }
            sh.send(Msg::DealsDone { req, done, error });
        });
    }

    /// Identifies what a hunt searches for, to notice changed settings.
    fn hunt_key(&self, p: &upgrade::Plan, budget: f64) -> serde_json::Value {
        let s = &self.draft;
        let aim = if p.item.props.is_weapon() { format!("{:?}", self.deal_focus) } else { format!("{:?}", self.deal_aim) };
        serde_json::json!([p.base_query(&s.character, self.trade_status), aim, s.main_skill, (budget * 100.0).round()])
    }

    fn apply_settings(&mut self, ctx: &egui::Context) {
        let old = self.sh.settings();
        if old == self.draft {
            return;
        }
        let new = self.draft.clone();
        new.save();
        *self.sh.settings.write().unwrap() = new.clone();
        if old.hotkeys != new.hotkeys || old.hotkeys_only_in_game != new.hotkeys_only_in_game {
            self.hotkey_errors = apply_hotkeys(&new);
        }
        if (old.overlay_scale - new.overlay_scale).abs() > 0.001 {
            ctx.set_zoom_factor(new.overlay_scale.clamp(0.6, 2.0));
        }
        if old.league != new.league {
            self.ensure_economy();
        }
    }

    // ------------------------------------------------------------------ chrome

    /// Moves/resizes the window with Win32 while `resp` is dragged (works for the no-focus overlay too)
    /// and remembers the result for this view.
    fn window_drag(&mut self, resp: &egui::Response, kind: DragKind) {
        if resp.drag_started() {
            if let Some(r) = win::window_rect(self.sh.hwnd) {
                self.win_drag = Some(WinDrag { kind, cursor: win::cursor_pos(), rect: r });
            }
        }
        if resp.dragged() {
            if let Some(d) = self.win_drag.as_ref().filter(|d| d.kind == kind) {
                let (cx, cy) = win::cursor_pos();
                let (dx, dy) = (cx - d.cursor.0, cy - d.cursor.1);
                let mut r = d.rect;
                match d.kind {
                    DragKind::Move => {
                        r.x += dx;
                        r.y += dy;
                    }
                    DragKind::Right => r.w += dx,
                    DragKind::Bottom => r.h += dy,
                    DragKind::Left => {
                        r.x += dx;
                        r.w -= dx;
                    }
                    DragKind::BottomRight => {
                        r.w += dx;
                        r.h += dy;
                    }
                    DragKind::BottomLeft => {
                        r.x += dx;
                        r.w -= dx;
                        r.h += dy;
                    }
                }
                // the dashboard needs room for its side menu + settings rows
                let (min_w, min_h) = if self.view == View::Dashboard { (860, 520) } else { (320, 220) };
                if r.w < min_w {
                    if matches!(d.kind, DragKind::Left | DragKind::BottomLeft) {
                        r.x -= min_w - r.w;
                    }
                    r.w = min_w;
                }
                r.h = r.h.max(min_h);
                win::move_resize(self.sh.hwnd, r);
            }
        }
        if resp.drag_stopped() && self.win_drag.as_ref().is_some_and(|d| d.kind == kind) {
            self.win_drag = None;
            if let Some(r) = win::window_rect(self.sh.hwnd) {
                self.sh.remember_rect(self.view, r);
            }
        }
    }

    /// Invisible grab zones on the left/right/bottom edges + a grip in the bottom-right corner.
    fn resize_edges(&mut self, ui: &mut egui::Ui) {
        use egui::{pos2, CursorIcon, Rect};
        let s = ui.ctx().screen_rect();
        let (e, c) = (6.0, 16.0);
        let zones = [
            (DragKind::BottomRight, Rect::from_min_max(pos2(s.right() - c, s.bottom() - c), s.max), CursorIcon::ResizeNwSe),
            (DragKind::BottomLeft, Rect::from_min_max(pos2(s.left(), s.bottom() - c), pos2(s.left() + c, s.bottom())), CursorIcon::ResizeNeSw),
            (DragKind::Right, Rect::from_min_max(pos2(s.right() - e, s.top() + 40.0), pos2(s.right(), s.bottom() - c)), CursorIcon::ResizeHorizontal),
            (DragKind::Left, Rect::from_min_max(pos2(s.left(), s.top() + 40.0), pos2(s.left() + e, s.bottom() - c)), CursorIcon::ResizeHorizontal),
            (DragKind::Bottom, Rect::from_min_max(pos2(s.left() + c, s.bottom() - e), pos2(s.right() - c, s.bottom())), CursorIcon::ResizeVertical),
        ];
        for (i, (kind, rect, icon)) in zones.into_iter().enumerate() {
            let resp = ui.interact(rect, egui::Id::new(("resize_zone", i)), Sense::drag());
            if resp.hovered() || resp.dragged() {
                ui.ctx().set_cursor_icon(icon);
            }
            self.window_drag(&resp, kind);
        }
        // grip lines
        let p = ui.painter();
        let st = Stroke::new(1.0_f32, BORDER_BRIGHT);
        for k in [4.0, 8.0, 12.0] {
            p.line_segment([pos2(s.right() - 3.0 - k, s.bottom() - 3.0), pos2(s.right() - 3.0, s.bottom() - 3.0 - k)], st);
        }
    }

    /// Custom title bar: drag to move, buttons on the right.
    fn title_bar(&mut self, ui: &mut egui::Ui, title: &str, overlay: bool) {
        let height = if overlay { 32.0 } else { 38.0 };
        let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), height), Sense::hover());
        let drag = ui.interact(rect, ui.id().with("titlebar"), Sense::click_and_drag());
        self.window_drag(&drag, DragKind::Move);
        let painter = ui.painter();
        painter.rect_filled(rect, egui::CornerRadius { nw: 8, ne: 8, sw: 0, se: 0 }, BG);
        painter.line_segment([rect.left_bottom(), rect.right_bottom()], Stroke::new(1.0_f32, BORDER));
        // diamond logo
        diamond(painter, egui::pos2(rect.left() + 20.0, rect.center().y), 7.0, GOLD, GOLD_BRIGHT);
        painter.text(
            egui::pos2(rect.left() + 36.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            title,
            egui::FontId::proportional(if overlay { 14.0 } else { 15.0 }),
            GOLD_BRIGHT,
        );

        let mut child = ui.new_child(
            egui::UiBuilder::new().max_rect(rect.shrink2(egui::vec2(8.0, 4.0))).layout(Layout::right_to_left(Align::Center)),
        );
        let close = icon_button(&mut child, IconKind::Close);
        if close.on_hover_text(if overlay { "Schließen (Esc)" } else { "Schließen – läuft im Tray weiter" }).clicked() {
            self.sh.hide();
            if overlay {
                win::focus_game();
            }
        }
        if !overlay {
            if icon_button(&mut child, IconKind::Minimize).on_hover_text("Minimieren").clicked() {
                win::minimize(self.sh.hwnd);
            }
        } else if child.add(egui::Button::new(RichText::new("⚙").size(14.0)).frame(false)).on_hover_text("Dashboard öffnen").clicked() {
            self.page = match self.view {
                View::PriceCheck => Page::Price,
                View::Upgrade => Page::Upgrade,
                View::Ritual => Page::Ritual,
                View::Runes => Page::Runes,
                View::Essences => Page::Essences,
                View::Reveal => Page::Reveal,
                View::Instill => Page::Instill,
                View::Dashboard => Page::Overview,
            };
            self.sh.show(View::Dashboard, None);
        }
        if !overlay {
            child.label(theme::dim(format!("v{}", updater::VERSION)).small());
        }
    }

    fn ui_dashboard(&mut self, ui: &mut egui::Ui) {
        self.title_bar(ui, window_title(), false);

        egui::TopBottomPanel::bottom("status")
            .frame(egui::Frame::new().fill(BG).inner_margin(egui::Margin::symmetric(12, 5)))
            .show_inside(ui, |ui| {
                ui.horizontal(|ui| {
                    let s = self.sh.settings();
                    ui.label(theme::dim(format!("Liga: {}", if s.league.is_empty() { "…" } else { &s.league })).small());
                    ui.label(theme::dim("·").small());
                    match self.eco() {
                        Some(e) => ui.label(theme::dim(format!("Preise: {} Einträge, vor {} min", e.items.len(), e.age_minutes())).small()),
                        None if self.sh.economy.is_loading() => ui.label(theme::dim("Preise werden geladen…").small()),
                        None => ui.label(RichText::new("Keine Preisdaten").color(BAD).small()),
                    };
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(theme::dim("Nicht mit Grinding Gear Games verbunden").small());
                    });
                });
            });

        egui::SidePanel::left("nav")
            .exact_width(196.0)
            .resizable(false)
            .frame(egui::Frame::new().fill(BG).inner_margin(egui::Margin::symmetric(10, 12)))
            .show_inside(ui, |ui| {
                let items = [
                    (Page::Overview, "Übersicht"),
                    (Page::Price, "Price Checker"),
                    (Page::Upgrade, "Upgrade Item"),
                    (Page::Economy, "Economy"),
                    (Page::Ritual, "Ritual Loot"),
                    (Page::Reveal, "Reveal Mods"),
                    (Page::Runes, "Rune Rewards"),
                    (Page::Essences, "Essences"),
                    (Page::Instill, "Instilling"),
                ];
                for (p, label) in items {
                    self.nav_button(ui, p, label);
                }
                ui.add_space(12.0);
                ui.separator();
                ui.add_space(4.0);
                self.nav_button(ui, Page::Settings, "Einstellungen");
            });

        if self.page != Page::Settings && self.hk_record.take().is_some() {
            hotkeys::cancel_recording();
        }

        egui::CentralPanel::default()
            .frame(egui::Frame::new().inner_margin(egui::Margin::same(18)))
            .show_inside(ui, |ui| {
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match self.page {
                    Page::Overview => self.page_overview(ui),
                    Page::Price => self.page_price(ui),
                    Page::Upgrade => self.page_upgrade(ui),
                    Page::Economy => self.page_economy(ui),
                    Page::Ritual => {
                        page_header(ui, "Ritual Loot", &self.hk(|h| &h.ritual_loot), "Werte der Ritual-Belohnungen (Omens) auf einen Blick. Belohnungen über deiner Schwelle werden hervorgehoben. Für Uniques im Favours-Fenster: Maus drauf und Price-Check-Hotkey drücken.");
                        self.body_ritual(ui);
                    }
                    Page::Runes => {
                        page_header(ui, "Rune Rewards", &self.hk(|h| &h.rune_rewards), "Aktuelle Marktwerte aller Runen, damit du bei Runen-Belohnungen schnell die wertvollste wählst.");
                        self.body_runes(ui);
                    }
                    Page::Essences => {
                        page_header(ui, "Essences", &self.hk(|h| &h.essences), "Öffne im Spiel den Essence-Tab deiner Truhe und drücke den Hotkey: Auf der größten Stufe, die du von jeder Essence hast, steht ihr Marktwert pro Stück. Gold = ab deiner Schwelle, grau = unter 1 ex, „~“ = wird kaum gehandelt, Preis nur grob.");
                        self.body_essences(ui);
                    }
                    Page::Reveal => {
                        page_header(ui, "Reveal Mods", &self.hk(|h| &h.reveal_mods), "Öffne im Spiel die Auswahl der drei aufgedeckten (desecrated) Modifier und drücke den Hotkey. Die Texte werden per Windows-Texterkennung gelesen und mit Tier angezeigt.");
                        self.body_reveal(ui);
                    }
                    Page::Instill => {
                        page_header(ui, "Instilling", &self.hk(|h| &h.instilling), "Welche Liquid Emotions ergeben welches Notable – inklusive aktueller Kosten.");
                        self.body_instill(ui);
                    }
                    Page::Settings => self.page_settings(ui),
                });
            });
    }

    /// Exchange rates like poe.ninja's economy pages (all currency-exchange categories).
    fn page_economy(&mut self, ui: &mut egui::Ui) {
        page_header(ui, "Economy", "", "Wechselkurse vom Currency Exchange (Quelle: poe.ninja). Klick auf eine Spaltenüberschrift sortiert.");
        let league = self.sh.settings().league;
        let Some(eco) = self.eco() else {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(theme::dim("Lade Marktpreise…"));
            });
            if let Some(e) = self.sh.economy.last_error.lock().unwrap().as_ref() {
                ui.label(RichText::new(e).color(BAD));
            }
            return;
        };
        let ecor = Some(&*eco);
        let icons = &self.icons;
        let v = &mut self.eco_view;

        // ---- headline rates
        ui.horizontal_wrapped(|ui| {
            let ex_per_chaos = if eco.ex_per_div > 0.0 { eco.chaos_per_div / eco.ex_per_div } else { 0.0 };
            for (from, to, rate) in [("divine", "exalted", eco.ex_per_div), ("divine", "chaos", eco.chaos_per_div), ("exalted", "chaos", ex_per_chaos)] {
                theme::card().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        ui.label(RichText::new("1").color(TEXT).size(16.0));
                        currency_icon_or_text(ui, icons, ecor, from, 24.0);
                        ui.label(RichText::new("=").color(TEXT_DIM).size(16.0));
                        ui.label(RichText::new(fmt_rate(rate)).color(GOLD_BRIGHT).size(18.0).strong());
                        currency_icon_or_text(ui, icons, ecor, to, 24.0);
                    });
                });
            }
        });
        ui.add_space(6.0);

        // ---- category chips
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
            for (key, label) in ECO_CATEGORIES {
                if ui.selectable_label(v.category == *key, *label).clicked() {
                    v.category = key;
                }
            }
        });
        ui.add_space(4.0);

        // ---- toolbar: search, value currency, refresh
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut v.search).hint_text("🔍 Suchen…").desired_width(200.0));
            ui.add_space(8.0);
            ui.label(theme::dim("Wert in").small());
            for (cur, label) in [("divine", "Divine"), ("exalted", "Exalted"), ("chaos", "Chaos")] {
                if ui.selectable_label(v.unit == cur, label).clicked() {
                    v.unit = cur;
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let loading = self.sh.economy.is_loading();
                if ui.add_enabled(!loading, egui::Button::new(if loading { "Lädt…" } else { "Aktualisieren" })).clicked() {
                    let sh = self.sh.clone();
                    self.sh.economy.refresh(&league, move || sh.send(Msg::Repaint));
                }
                ui.label(theme::dim(format!("Stand: vor {} min", eco.age_minutes())).small());
                if ui.small_button("Auf poe.ninja").clicked() {
                    let slug: String = league.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_lowercase();
                    win::open_url(&format!("https://poe.ninja/poe2/economy/{slug}/{}", kebab(v.category)));
                }
            });
        });
        ui.add_space(6.0);

        // ---- rows
        let unit_rate = match v.unit {
            "exalted" => eco.ex_per_div,
            "chaos" => eco.chaos_per_div,
            _ => 1.0,
        }
        .max(1e-9);
        let needle = v.search.to_lowercase();
        let mut rows: Vec<&crate::economy::PriceEntry> =
            eco.in_category(v.category).filter(|e| needle.is_empty() || e.name.to_lowercase().contains(&needle)).collect();
        let cmp_f = |a: f64, b: f64| a.partial_cmp(&b).unwrap_or(std::cmp::Ordering::Equal);
        rows.sort_by(|a, b| {
            let o = match v.sort {
                EcoSort::Name => a.name.cmp(&b.name),
                EcoSort::Value => cmp_f(a.div, b.div),
                EcoSort::Change => cmp_f(a.change.unwrap_or(0.0), b.change.unwrap_or(0.0)),
                EcoSort::Volume => cmp_f(a.volume, b.volume),
            };
            if v.desc {
                o.reverse()
            } else {
                o
            }
        });

        // column widths: icon | name | value | 7 days | volume
        let (w_val, w_trend, w_vol) = (130.0, 150.0, 90.0);
        let header = |ui: &mut egui::Ui, v: &mut EcoView, sort: EcoSort, label: &str, w: f32, right: bool| {
            let layout = if right { Layout::right_to_left(Align::Center) } else { Layout::left_to_right(Align::Center) };
            ui.allocate_ui_with_layout(egui::vec2(w, 18.0), layout, |ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                // painted sort triangle (the font has no arrow glyphs); first in right-to-left = rightmost
                let draw_arrow = |ui: &mut egui::Ui| {
                    if v.sort == sort {
                        let (r, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), Sense::hover());
                        let (t, b) = (r.top() + 1.0, r.bottom() - 1.0);
                        let pts = if v.desc {
                            vec![egui::pos2(r.left(), t), egui::pos2(r.right(), t), egui::pos2(r.center().x, b)]
                        } else {
                            vec![egui::pos2(r.left(), b), egui::pos2(r.right(), b), egui::pos2(r.center().x, t)]
                        };
                        ui.painter().add(egui::Shape::convex_polygon(pts, GOLD, Stroke::NONE));
                    }
                };
                if right {
                    draw_arrow(ui);
                }
                let r = ui.add(egui::Label::new(RichText::new(label).color(GOLD).size(11.0)).sense(Sense::click()));
                if !right {
                    draw_arrow(ui);
                }
                if r.clicked() {
                    if v.sort == sort {
                        v.desc = !v.desc;
                    } else {
                        v.sort = sort;
                        v.desc = sort != EcoSort::Name;
                    }
                }
            });
        };
        ui.horizontal(|ui| {
            ui.add_space(34.0);
            let w_name = (ui.available_width() - w_val - w_trend - w_vol - 3.0 * ui.spacing().item_spacing.x).max(120.0);
            header(ui, v, EcoSort::Name, "NAME", w_name, false);
            header(ui, v, EcoSort::Value, "WERT", w_val, true);
            header(ui, v, EcoSort::Change, "7 TAGE", w_trend, true);
            header(ui, v, EcoSort::Volume, "VOLUMEN", w_vol, true);
        });
        ui.separator();
        if rows.is_empty() {
            ui.label(theme::dim("Keine Einträge."));
            return;
        }
        let unit = v.unit;
        let row_h = 34.0;
        egui::ScrollArea::vertical().id_salt("eco_rows").auto_shrink([false, true]).max_height(ui.available_height().max(260.0)).show_rows(
            ui,
            row_h,
            rows.len(),
            |ui, range| {
                for (i, e) in rows[range.clone()].iter().enumerate() {
                    let stripe = (range.start + i) % 2 == 0;
                    egui::Frame::new()
                        .fill(if stripe { Color32::from_rgba_unmultiplied(255, 255, 255, 5) } else { Color32::TRANSPARENT })
                        .corner_radius(4)
                        .inner_margin(egui::Margin::symmetric(4, 1))
                        .show(ui, |ui| {
                            ui.set_height(row_h - 4.0);
                            ui.horizontal_centered(|ui| {
                                icons.show(ui, &e.icon, 26.0);
                                let w_name = (ui.available_width() - w_val - w_trend - w_vol - 3.0 * ui.spacing().item_spacing.x).max(120.0);
                                ui.allocate_ui_with_layout(egui::vec2(w_name, row_h - 4.0), Layout::left_to_right(Align::Center), |ui| {
                                    ui.add(egui::Label::new(RichText::new(&e.name).color(TEXT)).truncate());
                                });
                                let value = e.div * unit_rate;
                                let r = ui
                                    .allocate_ui_with_layout(egui::vec2(w_val, row_h - 4.0), Layout::right_to_left(Align::Center), |ui| {
                                        ui.spacing_mut().item_spacing.x = 3.0;
                                        currency_icon_or_text(ui, icons, ecor, unit, 20.0);
                                        ui.label(RichText::new(fmt_rate(value)).color(GOLD_BRIGHT).strong());
                                    })
                                    .response;
                                if value > 0.0 && value < 1.0 {
                                    let name = trade::currency_name(unit).unwrap_or(unit);
                                    r.on_hover_text(format!("1 {name} = {} × {}", fmt_rate(1.0 / value), e.name));
                                }
                                ui.allocate_ui_with_layout(egui::vec2(w_trend, row_h - 4.0), Layout::right_to_left(Align::Center), |ui| {
                                    let ch = e.change.unwrap_or(0.0);
                                    let col = if ch > 0.5 {
                                        GOOD
                                    } else if ch < -0.5 {
                                        BAD
                                    } else {
                                        TEXT_DIM
                                    };
                                    ui.add_sized([46.0, 18.0], egui::Label::new(RichText::new(format!("{ch:+.0}%")).color(col).small()));
                                    if e.spark.len() >= 2 {
                                        sparkline_colored(ui, &e.spark, egui::vec2(90.0, 22.0), col);
                                    }
                                });
                                ui.allocate_ui_with_layout(egui::vec2(w_vol, row_h - 4.0), Layout::right_to_left(Align::Center), |ui| {
                                    let text = if e.volume > 0.0 { format!("{} div", fmt_rate(e.volume)) } else { "–".into() };
                                    ui.label(RichText::new(text).color(TEXT_DIM).small());
                                });
                            });
                        });
                }
            },
        );
    }

    fn hk(&self, f: impl Fn(&crate::settings::Hotkeys) -> &String) -> String {
        f(&self.sh.settings.read().unwrap().hotkeys).clone()
    }

    fn nav_button(&mut self, ui: &mut egui::Ui, page: Page, label: &str) {
        let selected = self.page == page;
        let text = RichText::new(format!("      {label}")).size(14.5).color(if selected { GOLD_BRIGHT } else { TEXT });
        let btn = egui::Button::new(text)
            .fill(if selected { BG_RAISED } else { Color32::TRANSPARENT })
            .stroke(if selected { Stroke::new(1.0_f32, BORDER) } else { Stroke::NONE })
            .min_size(egui::vec2(ui.available_width(), 32.0));
        let resp = ui.add(btn);
        let r = resp.rect;
        let c = egui::pos2(r.left() + 18.0, r.center().y);
        if selected {
            ui.painter().rect_filled(egui::Rect::from_min_size(r.min, egui::vec2(3.0, r.height())), 1.0, GOLD);
            diamond(ui.painter(), c, 5.0, GOLD, GOLD_BRIGHT);
        } else {
            diamond(ui.painter(), c, 4.5, Color32::TRANSPARENT, if resp.hovered() { GOLD } else { BORDER_BRIGHT });
        }
        if resp.clicked() {
            self.page = page;
        }
    }

    fn ui_overlay(&mut self, ui: &mut egui::Ui, view: View) {
        self.title_bar(ui, view.title(), true);
        egui::Frame::new().inner_margin(egui::Margin::same(12)).show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match view {
                View::PriceCheck => self.body_price(ui),
                View::Upgrade => self.body_upgrade(ui),
                View::Ritual => self.body_ritual(ui),
                View::Runes => self.body_runes(ui),
                View::Essences => self.body_essences(ui),
                View::Reveal => self.body_reveal(ui),
                View::Instill => self.body_instill(ui),
                View::Dashboard => {}
            });
        });
    }

    // ------------------------------------------------------------------ pages

    fn page_overview(&mut self, ui: &mut egui::Ui) {
        if self.last_game_check.elapsed() > Duration::from_secs(2) {
            self.game_running = win::game_window().is_some();
            self.last_game_check = Instant::now();
        }
        ui.ctx().request_repaint_after(Duration::from_secs(2));

        ui.label(theme::gold_heading("Willkommen, Exile"));
        ui.label(theme::dim("Spiele Path of Exile 2 im Modus „Windowed Fullscreen“, damit die Overlays über dem Spiel erscheinen."));
        ui.add_space(12.0);

        ui.columns(3, |cols| {
            theme::card().show(&mut cols[0], |ui| {
                ui.set_min_height(70.0);
                ui.label(theme::dim("Spiel"));
                if self.game_running {
                    ui.horizontal(|ui| { dot(ui, GOOD, true); ui.label(RichText::new("Path of Exile 2 läuft").color(GOOD).size(15.0)); });
                } else {
                    ui.horizontal(|ui| { dot(ui, TEXT_DIM, false); ui.label(RichText::new("nicht gestartet").color(TEXT_DIM).size(15.0)); });
                }
            });
            theme::card().show(&mut cols[1], |ui| {
                ui.set_min_height(70.0);
                ui.label(theme::dim("Liga"));
                self.league_combo(ui, "league_overview");
            });
            theme::card().show(&mut cols[2], |ui| {
                ui.set_min_height(70.0);
                ui.label(theme::dim("Divine Orb"));
                match self.eco() {
                    Some(e) => {
                        ui.label(RichText::new(format!("1 div = {:.0} ex", e.ex_per_div)).color(GOLD_BRIGHT).size(15.0));
                    }
                    None => {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(theme::dim("lädt…"));
                        });
                    }
                }
            });
        });
        let current_league = self.sh.settings().league;
        if self.draft.league != current_league {
            let ctx = ui.ctx().clone();
            self.apply_settings(&ctx);
        }

        ui.add_space(14.0);
        ui.label(theme::gold_heading("Hotkeys"));
        ui.add_space(4.0);
        let s = self.sh.settings();
        theme::card().show(ui, |ui| {
            egui::Grid::new("hk_overview").num_columns(3).spacing([24.0, 8.0]).show(ui, |ui| {
                let rows = [
                    ("Price Check", &s.hotkeys.price_check, "Maus über ein Item, Hotkey drücken"),
                    ("Upgrade Item", &s.hotkeys.upgrade, "Bessere Items finden, die du tragen kannst"),
                    ("Ritual Loot", &s.hotkeys.ritual_loot, "Ritual-Belohnungen bewerten"),
                    ("Reveal Mods", &s.hotkeys.reveal_mods, "Aufgedeckte Mods scannen"),
                    ("Rune Rewards", &s.hotkeys.rune_rewards, "Runen-Werte"),
                    ("Essences", &s.hotkeys.essences, "Essence-Tab in der Truhe bewerten"),
                    ("Instilling", &s.hotkeys.instilling, "Instilling-Rechner"),
                    ("Dashboard", &s.hotkeys.dashboard, "Dieses Fenster ein/aus"),
                ];
                for (name, key, desc) in rows {
                    ui.label(RichText::new(name).color(TEXT));
                    key_badge(ui, key);
                    ui.label(theme::dim(desc));
                    ui.end_row();
                }
            });
        });
        for e in &self.hotkey_errors {
            ui.label(RichText::new(format!("Achtung: {e}")).color(BAD));
        }

        ui.add_space(14.0);
        ui.label(theme::gold_heading("Version"));
        ui.add_space(4.0);
        theme::card().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(format!("PoE2 MultiTool v{}", updater::VERSION));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button("Nach Updates suchen").clicked() {
                        self.update_status = Some("Prüfe…".into());
                        let sh = self.sh.clone();
                        std::thread::spawn(move || sh.send(Msg::Update(updater::check())));
                    }
                });
            });
            if let Some(rc) = updater::RC {
                ui.label(
                    theme::dim(format!(
                        "BETA „{rc}“ (Release Candidate) zum Testen: läuft neben der normalen App, mit eigenen Einstellungen, ohne Auto-Update."
                    ))
                    .small(),
                );
            } else if updater::REPO.is_none() {
                ui.label(theme::dim("Lokaler Entwickler-Build: Auto-Update ist nur in Release-Builds aktiv.").small());
            }
            if let Some(s) = &self.update_status {
                ui.label(theme::dim(s));
            }
        });
    }

    fn page_price(&mut self, ui: &mut egui::Ui) {
        page_header(ui, "Price Checker", &self.hk(|h| &h.price_check), "Fahre im Spiel mit der Maus über ein Item und drücke den Hotkey. Das Item wird kopiert, Marktpreise kommen von poe.ninja, Rares werden live auf der offiziellen Trade-Seite gesucht.");
        ui.collapsing("Test ohne Spiel: Item-Text einfügen", |ui| {
            ui.add(
                egui::TextEdit::multiline(&mut self.paste_text)
                    .desired_rows(5)
                    .desired_width(f32::INFINITY)
                    .hint_text("Item im Spiel mit Ctrl+C kopieren und hier einfügen…"),
            );
            if ui.button("Preis prüfen").clicked() {
                match item::parse(&self.paste_text) {
                    Some(it) => controller::start_price_check(&self.sh, it, None),
                    None => self.price = None,
                }
            }
        });
        ui.add_space(8.0);
        self.body_price(ui);
    }

    fn page_upgrade(&mut self, ui: &mut egui::Ui) {
        page_header(ui, "Upgrade Item", &self.hk(|h| &h.upgrade), "Fahre im Spiel mit der Maus über das Item, das du ersetzen willst, und drücke den Hotkey. Gesucht wird auf der offiziellen Trade-Seite nach ähnlichen, aber besseren Items, die dein Charakter tragen kann.");
        ui.collapsing("Test ohne Spiel: Item-Text einfügen", |ui| {
            ui.add(
                egui::TextEdit::multiline(&mut self.paste_text)
                    .desired_rows(5)
                    .desired_width(f32::INFINITY)
                    .hint_text("Item im Spiel mit Ctrl+C kopieren und hier einfügen…"),
            );
            if ui.button("Upgrade suchen").clicked() {
                match item::parse(&self.paste_text) {
                    Some(it) => controller::start_upgrade(&self.sh, it, None),
                    None => self.upgrade = None,
                }
            }
        });
        ui.add_space(8.0);
        self.body_upgrade(ui);
    }

    fn page_settings(&mut self, ui: &mut egui::Ui) {
        ui.label(theme::gold_heading("Einstellungen"));
        ui.label(theme::dim("Änderungen werden sofort gespeichert."));
        ui.add_space(10.0);

        theme::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Allgemein").color(GOLD));
            egui::Grid::new("general").num_columns(2).spacing([20.0, 8.0]).show(ui, |ui| {
                ui.label("Liga");
                self.league_combo(ui, "league_settings");
                ui.end_row();
                ui.label("Overlay-Größe");
                ui.add(egui::Slider::new(&mut self.draft.overlay_scale, 0.7..=1.6).step_by(0.05).custom_formatter(|v, _| format!("{:.0} %", v * 100.0)));
                ui.end_row();
                ui.label("Gold ab").on_hover_text("Ritual Loot und Essences: ab diesem Wert golden hervorheben");
                ui.add(egui::DragValue::new(&mut self.draft.ritual_threshold_ex).range(0.0..=100000.0).speed(0.5).suffix(" ex"));
                ui.end_row();
                ui.label("Fensterpositionen");
                ui.horizontal(|ui| {
                    let custom = self.sh.has_custom_rects();
                    if ui.add_enabled(custom, egui::Button::new("Zurücksetzen")).clicked() {
                        self.sh.forget_rects();
                    }
                    ui.label(theme::dim(if custom { "eigene Position/Größe gespeichert" } else { "Standard (Titelleiste ziehen = verschieben, Rand = Größe)" }).small());
                });
                ui.end_row();
            });
            ui.checkbox(&mut self.draft.advanced_copy, "Erweiterte Item-Beschreibung kopieren (Ctrl+Alt+C, zeigt Mod-Tiers)");
            ui.checkbox(&mut self.draft.hotkeys_only_in_game, "Hotkeys nur aktiv, wenn Path of Exile 2 im Vordergrund ist");
            ui.checkbox(&mut self.draft.start_minimized, "Im Tray starten (ohne Dashboard)");
            ui.checkbox(&mut self.draft.check_updates, "Beim Start nach Updates suchen");
            ui.checkbox(&mut self.draft.debug_captures, "Screenshots von Scans speichern (für die Kalibrierung)");
        });
        ui.add_space(10.0);

        theme::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Hotkeys").color(GOLD));
            ui.label(theme::dim("„Ändern“ klicken und die gewünschte Tastenkombination drücken (Esc bricht ab).").small());
            ui.add_space(4.0);
            self.hotkey_rows(ui);
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui.button("Standard-Hotkeys").clicked() {
                    hotkeys::cancel_recording();
                    self.hk_record = None;
                    self.draft.hotkeys = Default::default();
                    self.hk_msg = None;
                }
            });
            for e in &self.hotkey_errors {
                ui.label(RichText::new(format!("Achtung: {e}")).color(BAD));
            }
        });        ui.add_space(10.0);

        theme::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Mein Charakter").color(GOLD));
            ui.label(theme::dim("Für „Upgrade Item“: zeigt nur Items, die du tragen kannst. 0 = nicht beachten.").small());
            ui.add_space(4.0);
            character_fields(ui, &mut self.draft.character, &mut FieldFocus::Same);
            ui.checkbox(&mut self.draft.read_character, "Werte automatisch übernehmen, wenn ich im Spiel das Charakterfenster öffne (Taste C)");
        });
        ui.add_space(10.0);

        theme::card().show(ui, |ui| {
            ui.label(RichText::new("Daten").color(GOLD));
            ui.horizontal(|ui| {
                if ui.button("Datenordner öffnen").clicked() {
                    win::open_url(&crate::settings::data_dir().to_string_lossy());
                }
                if ui.button("Cache leeren").on_hover_text("Lädt Preise und Spieldaten beim nächsten Bedarf neu").clicked() {
                    let _ = std::fs::remove_dir_all(crate::settings::cache_dir());
                }
            });
        });

        let ctx = ui.ctx().clone();
        self.apply_settings(&ctx);
    }

    /// One row per action: name, current keys, "Ändern" (records the next key press), "×" (off).
    fn hotkey_rows(&mut self, ui: &mut egui::Ui) {
        const ROWS: [(&str, &str); 8] = [
            ("Price Check", "Maus über ein Item halten"),
            ("Upgrade Item", "Maus über dein Item halten"),
            ("Ritual Loot", "Favours-Fenster bewerten"),
            ("Reveal Mods", "Aufgedeckte Mods scannen"),
            ("Rune Rewards", "Runen-Belohnungen bewerten"),
            ("Essences", "Essence-Tab in der Truhe bewerten"),
            ("Instilling", "Instilling-Rechner"),
            ("Dashboard", "Dieses Fenster ein/aus"),
        ];
        fn slot(h: &mut crate::settings::Hotkeys, i: usize) -> &mut String {
            match i {
                0 => &mut h.price_check,
                1 => &mut h.upgrade,
                2 => &mut h.ritual_loot,
                3 => &mut h.reveal_mods,
                4 => &mut h.rune_rewards,
                5 => &mut h.essences,
                6 => &mut h.instilling,
                _ => &mut h.dashboard,
            }
        }

        // fallback: the dashboard has the focus while recording, so egui sees the key if the hook missed it
        if self.hk_record.is_some() {
            let pressed = ui.input(|i| {
                i.events.iter().find_map(|e| match e {
                    egui::Event::Key { key, pressed: true, modifiers, repeat: false, .. } if *key != egui::Key::Escape => {
                        let mut s = String::new();
                        for (on, m) in [(modifiers.ctrl, "Ctrl+"), (modifiers.shift, "Shift+"), (modifiers.alt, "Alt+")] {
                            if on {
                                s.push_str(m);
                            }
                        }
                        s.push_str(key.name());
                        Some(s)
                    }
                    _ => None,
                })
            });
            // validation (e.g. "letters need Ctrl") happens below, like for keys from the hook
            if let Some(hk) = pressed.and_then(|s| Hotkey::parse_keys(&s).ok()) {
                log::info!("hotkey recorded via window input: {}", hk.display());
                hotkeys::offer_recorded(hk);
            }
        }

        // a key was captured by the keyboard hook
        if let Some((row, started)) = self.hk_record {
            match hotkeys::take_recorded() {
                Some(hotkeys::Recorded::Cancelled) => {
                    self.hk_record = None;
                    self.hk_msg = None;
                }
                Some(hotkeys::Recorded::Key(hk)) => {
                    self.hk_record = None;
                    let text = hk.display();
                    let taken = (0..ROWS.len())
                        .filter(|&j| j != row)
                        .find(|&j| Hotkey::parse(slot(&mut self.draft.hotkeys, j)).is_ok_and(|o| o == hk));
                    self.hk_msg = Some(match (hk.validate(), taken) {
                        (Err(e), _) => (row, format!("{}: {e}", hk.label()), true),
                        (_, Some(j)) => (row, format!("{} ist schon für {} belegt", hk.label(), ROWS[j].0), true),
                        _ => {
                            *slot(&mut self.draft.hotkeys, row) = text;
                            (row, format!("Gespeichert: {}", hk.label()), false)
                        }
                    });
                }
                None if started.elapsed().as_millis() as u64 > hotkeys::RECORD_TIMEOUT_MS => {
                    hotkeys::cancel_recording();
                    self.hk_record = None;
                }
                None => ui.ctx().request_repaint_after(Duration::from_millis(40)),
            }
        }

        egui::Grid::new("hotkeys").num_columns(4).spacing([14.0, 6.0]).min_row_height(34.0).show(ui, |ui| {
            for (i, (name, hint)) in ROWS.iter().enumerate() {
                ui.vertical(|ui| {
                    ui.set_min_width(190.0);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.add(egui::Label::new(RichText::new(*name).color(TEXT)).extend());
                    ui.add(egui::Label::new(theme::dim(*hint).small()).extend());
                });

                let recording = self.hk_record.is_some_and(|(r, _)| r == i);
                let value = slot(&mut self.draft.hotkeys, i).clone();
                let (text, color, stroke) = if recording {
                    let (c, s, a) = hotkeys::held_modifiers();
                    let mut t = String::new();
                    for (on, m) in [(c, "Ctrl + "), (s, "Shift + "), (a, "Alt + ")] {
                        if on {
                            t.push_str(m);
                        }
                    }
                    t.push_str("Taste drücken…");
                    (t, GOLD_BRIGHT, GOLD)
                } else if value.trim().is_empty() {
                    ("aus".to_string(), TEXT_DIM, BORDER)
                } else {
                    match Hotkey::parse(&value) {
                        Ok(hk) => (hk.label(), TEXT, BORDER_BRIGHT),
                        Err(_) => (value.clone(), BAD, BAD),
                    }
                };
                let badge = egui::Frame::new()
                    .fill(BG)
                    .stroke(Stroke::new(if recording { 1.5_f32 } else { 1.0 }, stroke))
                    .corner_radius(4)
                    .inner_margin(egui::Margin::symmetric(10, 4))
                    .show(ui, |ui| {
                        ui.set_min_width(190.0);
                        ui.set_max_height(20.0);
                        ui.add(egui::Label::new(RichText::new(text).color(color).monospace()).extend());
                    })
                    .response
                    .interact(Sense::click());
                if badge.clicked() && !recording {
                    hotkeys::start_recording();
                    self.hk_record = Some((i, Instant::now()));
                    self.hk_msg = None;
                }

                ui.horizontal(|ui| {
                    if recording {
                        if ui.button("Abbrechen").clicked() {
                            hotkeys::cancel_recording();
                            self.hk_record = None;
                        }
                    } else {
                        if ui.button("Ändern").clicked() {
                            hotkeys::start_recording();
                            self.hk_record = Some((i, Instant::now()));
                            self.hk_msg = None;
                        }
                        if ui.add_enabled(!value.trim().is_empty(), egui::Button::new("×")).on_hover_text("Hotkey ausschalten").clicked() {
                            slot(&mut self.draft.hotkeys, i).clear();
                            self.hk_msg = Some((i, "Ausgeschaltet".into(), false));
                        }
                    }
                });

                match &self.hk_msg {
                    Some((r, msg, err)) if *r == i => {
                        ui.label(RichText::new(msg).color(if *err { BAD } else { GOOD }).small());
                    }
                    _ => {
                        ui.label("");
                    }
                }
                ui.end_row();
            }
        });
    }

    fn league_combo(&mut self, ui: &mut egui::Ui, id: &str) {
        let current = if self.draft.league.is_empty() { "…".to_string() } else { self.draft.league.clone() };
        egui::ComboBox::from_id_salt(id).selected_text(current).width(200.0).show_ui(ui, |ui| {
            for l in &self.leagues {
                ui.selectable_value(&mut self.draft.league, l.clone(), l);
            }
            if self.leagues.is_empty() {
                ui.label(theme::dim("Ligen werden geladen…"));
            }
        });
    }

    // ------------------------------------------------------------------ feature bodies

    fn body_price(&mut self, ui: &mut egui::Ui) {
        let eco = self.eco();
        let ecor = eco.as_deref();
        let hotkey = self.hk(|h| &h.price_check);
        let league = self.sh.settings().league;
        if self.price.is_none() {
            empty_state(ui, &format!("Maus im Spiel über ein Item halten und {hotkey} drücken."));
            ui.add_space(12.0);
            self.price_history_list(ui);
            return;
        }
        let ex_per_div = ecor.map_or(100.0, |e| e.ex_per_div);
        let compact = self.price_compact;
        let mut do_search = false;
        let icons = &self.icons;
        let p = self.price.as_mut().unwrap();
        let unique = p.item.rarity == item::Rarity::Unique;
        let market = ecor.and_then(|e| {
            (if unique { e.find_unique(&p.item.name, &p.item.base) } else { e.find(&p.item.name) })
                .or_else(|| if unique || p.item.base == p.item.name { None } else { e.find(&p.item.base) })
                .cloned()
        });
        let trade_icon = match &p.trade {
            TradeState::Done(r) => r.icon.clone(),
            _ => None,
        };
        let item_icon = market.as_ref().map(|m| m.icon.clone()).filter(|s| !s.is_empty()).or(trade_icon);

        // ---- header: icon left, name + base centered (like the in-game tooltip)
        let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 48.0), Sense::hover());
        if let Some(u) = &item_icon {
            icons.paint(ui, u, egui::Rect::from_min_size(rect.min + egui::vec2(2.0, 4.0), egui::vec2(40.0, 40.0)));
        }
        let two = p.item.base != p.item.name;
        let cy = rect.center().y;
        let painter = ui.painter();
        painter.text(
            egui::pos2(rect.center().x + 10.0, if two { cy - 9.0 } else { cy }),
            egui::Align2::CENTER_CENTER,
            p.item.name.to_uppercase(),
            egui::FontId::proportional(16.0),
            if p.item.rarity == item::Rarity::Rare { GOLD_BRIGHT } else { rarity_color(p.item.rarity) },
        );
        if two {
            painter.text(egui::pos2(rect.center().x + 10.0, cy + 10.0), egui::Align2::CENTER_CENTER, p.item.base.to_uppercase(), egui::FontId::proportional(13.0), GOLD);
        }

        // ---- currency rates: 1 [div] -> [ex] 105.7 -> [chaos] 21.5
        if let Some(e) = ecor {
            centered_row(ui, "rates", |ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                ui.label(RichText::new("1").color(TEXT));
                currency_icon_or_text(ui, icons, ecor, "divine", 18.0);
                arrow(ui, 14.0, TEXT_DIM);
                currency_icon_or_text(ui, icons, ecor, "exalted", 18.0);
                ui.label(RichText::new(format!("{:.1}", e.ex_per_div)).color(TEXT));
                arrow(ui, 14.0, TEXT_DIM);
                currency_icon_or_text(ui, icons, ecor, "chaos", 18.0);
                ui.label(RichText::new(format!("{:.1}", e.chaos_per_div)).color(TEXT));
            });
        }
        let mut info = vec![p.item.class.clone(), format!("{:?}", p.item.rarity)];
        if let Some(il) = p.item.item_level {
            info.push(format!("iLvl {il}"));
        }
        if let Some((n, _)) = p.item.stack {
            info.push(format!("Stapel {n}"));
        }
        centered_row(ui, "info", |ui| {
            ui.label(theme::dim(info.join(" — ")).small());
        });
        ui.add_space(2.0);

        // ---- price hero: [icon] -> 13.95 [ex]      ~~~ 7 day chart
        let estimate = match &p.trade {
            TradeState::Done(r) => r.estimate.or_else(|| ecor.and_then(|e| trade::estimate(&r.listings, e))),
            _ => None,
        };
        let hero = market.as_ref().map(|m| m.div * p.item.stack.map_or(1, |s| s.0.max(1)) as f64).or(estimate);
        theme::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        if let Some(u) = &item_icon {
                            icons.show(ui, u, 34.0);
                        }
                        arrow(ui, 20.0, GOLD);
                        match hero {
                            Some(v) => {
                                let (amount, cur) = price_parts(v, ex_per_div);
                                let r = ui.scope(|ui| price_label(ui, icons, ecor, &amount, cur, 28.0, GOLD_BRIGHT)).response;
                                if let Some(e) = ecor {
                                    r.on_hover_text(price_equivalents(e, v));
                                }
                            }
                            None if matches!(p.trade, TradeState::Loading) || !p.filters_ready => {
                                ui.spinner();
                            }
                            None => {
                                ui.label(RichText::new("kein Preis gefunden").color(TEXT_DIM).size(16.0));
                            }
                        }
                    });
                    let listings = match (&market, &p.trade) {
                        (Some(m), _) if m.listings > 0 => format!("Listings: {}", m.listings),
                        (_, TradeState::Done(r)) => format!("Listings: {}", r.total),
                        (Some(_), _) => "poe.ninja".to_string(),
                        _ => String::new(),
                    };
                    ui.label(theme::dim(listings).small());
                    // what players actually ask on the trade site
                    if let TradeState::Done(r) = &p.trade {
                        if let Some((amount, cur, n, of)) = trade::common_ask(&r.listings) {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 3.0;
                                ui.label(RichText::new("Meist eingestellt für").color(TEXT_DIM).small());
                                ui.label(RichText::new(format!("{} ×", fmt_amount(amount))).color(TEXT).strong());
                                currency_icon_or_text(ui, icons, ecor, &cur, 16.0);
                                let name = trade::currency_name(&cur).unwrap_or(&cur);
                                ui.label(RichText::new(name).color(TEXT).small());
                            })
                            .response
                            .on_hover_text(format!("{n} der {of} günstigsten Angebote ({}) haben genau diesen Preis", trade::STATUS_OPTIONS.iter().find(|o| o.0 == self.trade_status).map_or("", |o| o.1)));
                        }
                    }
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if let Some(m) = &market {
                        if let Some(ch) = m.change {
                            ui.label(RichText::new(format!("{ch:+.0} %")).color(if ch >= 0.0 { GOOD } else { BAD }).small());
                        }
                        if !compact && m.spark.len() >= 2 {
                            sparkline(ui, &m.spark, egui::vec2(150.0, 44.0));
                        }
                    }
                });
            });
        });

        // ---- item properties as chips (like the in-game Market's equipment filters)
        let pr = p.item.props.clone();
        let corrupted = p.item.corrupted;
        let chip = |ui: &mut egui::Ui, dotc: Color32, label: &str, value: String, col: Color32| {
            dot(ui, dotc, true);
            ui.label(RichText::new(label).color(TEXT_DIM).small());
            ui.label(RichText::new(value).color(col).strong());
            ui.add_space(8.0);
        };
        if pr.is_weapon() {
            centered_row(ui, "chips_dps", |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                chip(ui, GOLD, "DPS", format!("{:.1}", pr.dps()), GOLD_BRIGHT);
                if pr.pdps() > 0.0 {
                    chip(ui, TEXT, "pDPS", format!("{:.1}", pr.pdps()), TEXT);
                }
                if pr.edps() > 0.0 {
                    chip(ui, MAGIC, "eDPS", format!("{:.1}", pr.edps()), MAGIC);
                }
            });
        }
        centered_row(ui, "chips", |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if let Some(a) = pr.aps {
                chip(ui, TEXT_DIM, "APS", format!("{a:.2}"), TEXT);
            }
            if let Some(c) = pr.crit {
                chip(ui, TEXT_DIM, "Krit", format!("{c:.1}%"), TEXT);
            }
            let defs = [
                ("AR", pr.armour, Color32::from_rgb(220, 150, 90)),
                ("EV", pr.evasion, GOOD),
                ("ES", pr.es, Color32::from_rgb(120, 170, 255)),
                ("Ward", pr.ward, Color32::from_rgb(200, 200, 140)),
                ("Spirit", pr.spirit, Color32::from_rgb(200, 160, 255)),
            ];
            for (l, v, col) in defs {
                if let Some(v) = v {
                    chip(ui, col, l, format!("{v:.0}"), col);
                }
            }
            if let Some(b) = pr.block {
                chip(ui, TEXT_DIM, "Block", format!("{b:.0}%"), TEXT);
            }
            if pr.sockets > 0 {
                chip(ui, TEXT_DIM, "Sockets", pr.sockets.to_string(), TEXT);
            }
            if corrupted {
                dot(ui, BAD, true);
                ui.label(RichText::new("Corrupted").color(BAD).strong());
            }
        });

        if p.item.is_stackable() {
            return;
        }
        ui.add_space(4.0);

        // ---- filter toolbar
        if !p.filters_ready {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(theme::dim("Lade Trade-Daten…"));
            });
            return;
        }
        ui.horizontal(|ui| {
            if ui.button("Valuable").on_hover_text("Gute Tiers + Haupteigenschaft").clicked() {
                p.select_valuable();
            }
            if ui.button("All").clicked() {
                p.select_all(true);
            }
            if ui.button("None").clicked() {
                p.select_all(false);
            }
            if ui.selectable_label(self.price_compact, "Compact UI").clicked() {
                self.price_compact = !self.price_compact;
            }
            if !compact && self.price_show_filters {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.small_button("Reset").clicked() {
                        p.margin = trade::DEFAULT_MARGIN;
                        trade::apply_margin(&mut p.filters, &mut p.equip, p.margin);
                    }
                    ui.vertical(|ui| {
                        ui.label(RichText::new(format!("Preis-Marge {:.0}%", p.margin * 100.0)).color(TEXT_DIM).size(9.5));
                        let mut pct = p.margin * 100.0;
                        if mini_slider(ui, &mut pct, 50.0, 100.0, 80.0, true) {
                            p.margin = pct / 100.0;
                            trade::apply_margin(&mut p.filters, &mut p.equip, p.margin);
                        }
                    });
                });
            }
        });
        if !compact && self.price_show_filters {
            let total = p.filters.len() + p.equip.len();
            let on = p.filters.iter().filter(|f| f.enabled).count() + p.equip.iter().filter(|f| f.enabled).count();
            filter_header(ui, on, total);
            let mut stripe = false;
            // item type: category (default for non-uniques) or the exact base
            if !unique {
                if let Some((_, cat)) = trade::category_for(&p.item.class) {
                    stripe = !stripe;
                    let base = trade::resolve_base(&p.item);
                    let text = if p.exact_base { format!("Basis: {base}") } else { format!("Item Category: {cat}") };
                    let hover = if p.exact_base {
                        format!("Sucht nur {base}. Anklicken: alle Items der Kategorie {cat}")
                    } else {
                        format!("Sucht alle Items der Kategorie {cat}. Anklicken: nur {base}")
                    };
                    type_row(ui, stripe, &mut p.exact_base, &text, &hover);
                }
            }
            for f in &mut p.equip {
                stripe = !stripe;
                let text = format!("{}: {}", f.label, fmt_amount(f.value));
                filter_row(ui, stripe, &mut f.enabled, "Basis", TEXT_DIM, &text, TEXT, "Eigenschaft des Items (Equipment Filter)", Some(f.value), &mut f.margin, &mut f.min, &mut f.max, None);
            }
            for f in &mut p.filters {
                stripe = !stripe;
                let (kind, col) = mod_kind_label(f.kind, f.affix, unique);
                let hover = format!("Trade-Stat: {}", f.text);
                filter_row(ui, stripe, &mut f.enabled, kind, col, &f.display, MAGIC, &hover, f.value, &mut f.margin, &mut f.min, &mut f.max, f.tier);
            }
            if p.filters.is_empty() && p.equip.is_empty() {
                ui.label(theme::dim("Keine durchsuchbaren Mods – Suche nur nach Typ.").small());
            }
        }

        // ---- recommended price + actions
        ui.add_space(6.0);
        ui.label(RichText::new("EMPFOHLENER PREIS").color(TEXT_DIM).size(10.5));
        match &p.trade {
            TradeState::Done(r) => {
                ui.horizontal(|ui| match estimate {
                    Some(v) => {
                        let (amount, cur) = price_parts(v, ex_per_div);
                        price_label(ui, icons, ecor, &amount, cur, 18.0, GOLD_BRIGHT);
                    }
                    None => {
                        ui.label(theme::dim("–"));
                    }
                });
                ui.label(theme::dim(if r.listings.is_empty() { "Keine passenden Angebote".to_string() } else { format!("{} Angebote", r.total) }).small());
            }
            TradeState::Loading => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    match crate::ratelimit::waiting_secs() {
                        Some(s) => {
                            ui.label(RichText::new(format!("Trade-Limit: warte {s} s …")).color(GOLD)).on_hover_text(
                                "Die offizielle Trade-Seite erlaubt nur wenige Suchen pro Minute (pro IP, zählt auch deinen Browser mit). \
                                 Die App wartet kurz, statt sich bis zu 30 Minuten sperren zu lassen.",
                            );
                            ui.ctx().request_repaint_after(Duration::from_millis(250));
                        }
                        None => {
                            ui.label(theme::dim("Suche auf dem Trade-Markt…"));
                        }
                    }
                });
            }
            TradeState::Error(e) => {
                ui.label(RichText::new(e).color(BAD));
            }
            TradeState::Idle => {
                ui.label(theme::dim("Noch nicht gesucht").small());
            }
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let loading = matches!(p.trade, TradeState::Loading);
            if ui.add_enabled(!loading, egui::Button::new(RichText::new("Suchen").color(GOLD_BRIGHT))).clicked() {
                do_search = true;
            }
            if ui.button("Trade öffnen").on_hover_text("Öffnet die Trade-Seite mit genau diesen Filtern").clicked() {
                let q = trade::build_query(&p.item, &p.filters, &p.equip, self.trade_status, p.exact_base);
                let url = match &p.trade {
                    TradeState::Done(r) if !r.search_id.is_empty() && p.searched.as_ref() == Some(&q) => trade::trade_url(&league, &r.search_id),
                    _ => trade::query_link(&league, &q),
                };
                win::open_url(&url);
            }
            if ui.selectable_label(self.price_show_filters, "Trade Filters").clicked() {
                self.price_show_filters = !self.price_show_filters;
            }
            do_search |= status_combo(ui, &mut self.trade_status);
            if ui.selectable_label(self.price_show_history, "Verlauf").clicked() {
                self.price_show_history = !self.price_show_history;
            }
        });
        trade_counter(ui);

        // ---- listings
        if let TradeState::Done(r) = &p.trade {
            if !r.listings.is_empty() {
                ui.add_space(6.0);
                egui::Grid::new("listings").num_columns(5).striped(true).spacing([14.0, 4.0]).show(ui, |ui| {
                    for h in ["PREIS", "ILVL", "QUALITÄT", "SOCKEL", "GELISTET"] {
                        ui.label(RichText::new(h).color(TEXT_DIM).size(10.0));
                    }
                    ui.end_row();
                    for l in &r.listings {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 3.0;
                            price_label(ui, icons, ecor, &fmt_amount(l.amount), &l.currency, 13.0, GOLD_BRIGHT);
                        })
                        .response
                        .on_hover_text(l.div.map(|d| format!("≈ {}", crate::economy::format_price(d, ex_per_div))).unwrap_or_default());
                        ui.label(RichText::new(l.ilvl.map_or("-".into(), |v| v.to_string())).color(TEXT));
                        ui.label(RichText::new(l.quality.map_or("-".into(), |v| format!("{v}%"))).color(TEXT));
                        ui.label(RichText::new(l.sockets.to_string()).color(TEXT));
                        ui.horizontal(|ui| {
                            dot(ui, if l.online { GOOD } else { TEXT_DIM }, l.online);
                            ui.label(theme::dim(&l.indexed).small());
                        });
                        ui.end_row();
                    }
                });
            }
        }

        if do_search {
            self.start_trade();
        }
        if self.price_show_history {
            ui.add_space(8.0);
            self.price_history_list(ui);
        }
    }
    /// Last 10 checked items; click = check again.
    fn price_history_list(&mut self, ui: &mut egui::Ui) {
        if self.price_history.is_empty() {
            return;
        }
        ui.label(RichText::new("VERLAUF").color(TEXT_DIM).small());
        let mut again: Option<Item> = None;
        for it in &self.price_history {
            let resp = ui.add(egui::Button::new(RichText::new(&it.name).color(rarity_color(it.rarity))).frame(false));
            if resp.clicked() {
                again = Some(it.clone());
            }
        }
        if let Some(it) = again {
            controller::start_price_check(&self.sh, it, None);
        }
    }
    fn body_upgrade(&mut self, ui: &mut egui::Ui) {
        // taken out while drawing, so the rest of the app stays usable
        let Some(mut u) = self.upgrade.take() else {
            let hotkey = self.hk(|h| &h.upgrade);
            empty_state(ui, &format!("Maus im Spiel über dein Item halten und {hotkey} drücken."));
            return;
        };
        let action = self.draw_upgrade(ui, &mut u);
        self.upgrade_percent = u.plan.percent;
        self.upgrade = Some(u);
        match action {
            UpgradeAction::None => {}
            UpgradeAction::Search => self.start_upgrade_search(),
            UpgradeAction::Hunt { more } => self.start_hunt(more),
        }
        let ctx = ui.ctx().clone();
        self.apply_settings(&ctx);
    }

    fn draw_upgrade(&mut self, ui: &mut egui::Ui, u: &mut UpgradeState) -> UpgradeAction {
        let eco = self.eco();
        let ecor = eco.as_deref();
        let ex_per_div = ecor.map_or(100.0, |e| e.ex_per_div);
        let hunting = self.upgrade_deals && deals::supported(&u.plan.item);
        let p = &mut u.plan;
        // `search`: asked for; `auto`: a side effect of changing something, only while enough searches are left
        let (mut search, mut auto) = (false, false);
        let mut focus = FieldFocus::Same;

        // ---- own item
        ui.vertical_centered(|ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.label(RichText::new(p.item.name.to_uppercase()).color(rarity_color(p.item.rarity)).size(16.0));
            if p.item.base != p.item.name {
                ui.label(RichText::new(p.item.base.to_uppercase()).color(GOLD).size(13.0));
            }
        });
        if !upgrade::supported(&p.item) {
            ui.add_space(8.0);
            ui.label(theme::dim("Upgrades gibt es nur für Ausrüstung: Waffen, Rüstung, Schmuck und Jewels."));
            return UpgradeAction::None;
        }
        ui.add_space(4.0);

        // ---- character
        theme::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Mein Charakter").color(GOLD));
            ui.horizontal(|ui| {
                character_fields(ui, &mut self.draft.character, &mut focus);
                if ui.small_button("Einlesen").on_hover_text("Liest die Werte aus dem geöffneten Charakterfenster").clicked() {
                    controller::read_character(&self.sh, true);
                }
            });
            let by_key = self.draft.read_character;
            match &self.character_note {
                Some((text, ok)) => {
                    ui.label(RichText::new(text).color(if *ok { GOOD } else { BAD }).small());
                }
                None if self.draft.character.level == 0 && by_key => {
                    ui.label(RichText::new("Drück im Spiel C (Charakterfenster): Level und Attribute werden automatisch eingetragen.").color(GOLD_BRIGHT).small());
                }
                None if self.draft.character.level == 0 => {
                    ui.label(RichText::new("Öffne das Charakterfenster und klick auf „Einlesen“, oder trag die Werte ein.").color(GOLD_BRIGHT).small());
                }
                None => {
                    ui.label(theme::dim(if by_key { "Aktualisiert sich, wenn du im Spiel C drückst. 0 = nicht beachten." } else { "0 = nicht beachten." }).small());
                }
            }
            if hunting && !p.item.props.is_weapon() {
                let k = &self.draft.panel;
                if k.known() {
                    let names = ["Feuer", "Kälte", "Blitz", "Chaos"];
                    let res: Vec<String> = names.iter().zip(k.res).map(|(n, r)| format!("{n} {}", r.map_or("?".into(), |r| format!("{r} %")))).collect();
                    let life = format!("Leben {}", k.life.unwrap_or(0));
                    let es = k.es.filter(|v| *v > 0).map(|v| format!(" · ES {v}")).unwrap_or_default();
                    ui.label(theme::dim(format!("{life}{es} · {}", res.join(" · "))).small())
                        .on_hover_text("Aus deinem Charakterfenster (Taste C). Danach richtet sich, welche Resistenzen dir am meisten bringen.\n„?“ = war nicht lesbar, dann wird ein typischer Wert angenommen.");
                } else {
                    ui.label(RichText::new("Drück einmal C: Leben und Resistenzen fehlen noch für eine gute Bewertung.").color(GOLD_BRIGHT).small());
                }
            }
            if p.gives.iter().any(|g| *g > 0) {
                let list: Vec<String> =
                    ["Str", "Dex", "Int"].iter().zip(p.gives).filter(|(_, g)| *g > 0).map(|(n, g)| format!("{g} {n}")).collect();
                ui.checkbox(&mut p.worn, format!("Ich trage das Item: seine {} abziehen", list.join(" / ")))
                    .on_hover_text("Diese Attribute kommen von deinem jetzigen Item. Sie fehlen dir, sobald du es gegen das neue tauschst.");
            }
        });
        ui.add_space(4.0);

        // ---- bargain finder or own filters
        if deals::supported(&p.item) {
            ui.columns(2, |c| {
                for (ui, (on, text)) in c.iter_mut().zip([(true, "Schnäppchen finden"), (false, "Eigene Filter")]) {
                    let text = RichText::new(text).color(if hunting == on { GOLD_BRIGHT } else { TEXT_DIM }).size(15.0);
                    let b = egui::Button::new(text).selected(hunting == on).min_size(egui::vec2(ui.available_width(), 30.0));
                    if ui.add(b).clicked() {
                        self.upgrade_deals = on;
                    }
                }
            });
            ui.add_space(4.0);
        }

        // ---- same base or the whole category
        if let Some((_, cat)) = trade::category_for(&p.item.class) {
            ui.horizontal_wrapped(|ui| {
                ui.label(theme::dim("Suche"));
                let before = p.exact;
                ui.selectable_value(&mut p.exact, false, format!("Jede Basis ({cat})")).on_hover_text(format!("Alle Items der Kategorie {cat}, egal welche Basis"));
                let name = p.exact_name();
                ui.selectable_value(&mut p.exact, true, format!("Nur {name}")).on_hover_text(format!("Nur {name}, mit besseren Werten"));
                auto |= u.ready && before != p.exact;
            });
            ui.add_space(4.0);
        }

        // ---- how much better (a ring never makes a character 50 % better, a weapon does)
        let small_steps = hunting && !p.item.props.is_weapon();
        let percent_shown = if small_steps { self.deal_percent } else { p.percent };
        theme::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new("Mindestens").color(TEXT));
                ui.label(RichText::new(format!("{percent_shown:.0} %")).color(GOLD_BRIGHT).size(20.0).strong());
                ui.label(RichText::new("besser als jetzt").color(TEXT));
            });
            ui.spacing_mut().slider_width = ui.available_width() - 8.0;
            // the theme's widget fill equals the card's: give the rail its own colours
            ui.visuals_mut().widgets.inactive.bg_fill = BORDER;
            ui.visuals_mut().selection.bg_fill = GOLD;
            ui.visuals_mut().slider_trailing_fill = true;
            let slider = if small_steps { egui::Slider::new(&mut self.deal_percent, 0.0..=30.0) } else { egui::Slider::new(&mut p.percent, 0.0..=upgrade::MAX_PERCENT) };
            let r = ui.add(slider.step_by(1.0).show_value(false));
            if r.changed() && !small_steps {
                p.percent_changed();
            }
            // search once when the slider is released, not on every step (trade site rate limit)
            auto |= u.ready && (r.drag_stopped() || (r.changed() && !r.dragged()));
        });
        ui.add_space(4.0);
        if hunting {
            let action = self.draw_deals(ui, u, &mut focus);
            self.overlay_focus(focus);
            return action;
        }

        // ---- weapon / armour values
        let percent = p.percent;
        if !p.goals.is_empty() {
            egui::Grid::new("upgrade_goals").num_columns(4).striped(true).spacing([12.0, 4.0]).show(ui, |ui| {
                for h in ["WERT", "JETZT", "GESUCHT", ""] {
                    ui.label(RichText::new(h).color(TEXT_DIM).size(10.0));
                }
                ui.end_row();
                for g in &mut p.goals {
                    ui.checkbox(&mut g.enabled, g.label);
                    ui.label(RichText::new(fmt_goal(g.key, g.value)).color(TEXT));
                    let decimals = match g.key {
                        "aps" | "crit" => 2,
                        "dps" | "pdps" | "edps" => 1,
                        _ => 0,
                    };
                    if let Some(v) = min_field(ui, g.min(percent), decimals, &mut focus) {
                        g.custom = Some(v);
                        g.enabled = true;
                    }
                    if let Some(v) = g.custom {
                        let text = format!("eigener Wert ({:+.0} %)", (v / g.value - 1.0) * 100.0);
                        if ui.small_button(text).on_hover_text("Zurück zum automatischen Wert").clicked() {
                            g.custom = None;
                        }
                    } else {
                        let text = if g.better { format!("+{percent:.0} %") } else { "wie jetzt".to_string() };
                        if ui.small_button(text).on_hover_text("Umschalten: um den Regler-Wert besser / mindestens so gut wie jetzt").clicked() {
                            g.better = !g.better;
                        }
                    }
                    ui.end_row();
                }
            });
            if (upgrade::quality_factor(&p.item) - 1.0).abs() > 0.001 {
                ui.label(theme::dim(format!("Gerechnet mit 20 % Qualität wie auf der Trade-Seite (dein Item hat {} %).", p.item.quality.unwrap_or(0))).small());
            }
        }

        // ---- mods
        if !u.ready {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(theme::dim("Lade Trade-Daten…"));
            });
        } else if !p.mods.is_empty() {
            ui.add_space(4.0);
            let by_mods = p.by_mods();
            ui.label(RichText::new(if by_mods { "MODS" } else { "DIESE MODS BEHALTEN (OPTIONAL)" }).color(TEXT_DIM).size(10.5));
            let mut changed = false;
            for i in 0..p.mods.len() {
                let min = p.mod_min(&p.mods[i]);
                let m = &mut p.mods[i];
                ui.horizontal_wrapped(|ui| {
                    let col = if m.enabled { MAGIC } else { TEXT_DIM };
                    changed |= ui.checkbox(&mut m.enabled, RichText::new(&m.display).color(col)).changed();
                    if let Some(v) = min {
                        // whole-number rolls get whole-number steps
                        let decimals = if m.value.is_some_and(|v| v.fract() != 0.0) || v.fract() != 0.0 { 1 } else { 0 };
                        if let Some(v) = min_field(ui, v, decimals, &mut focus) {
                            m.min = Some(v);
                            changed |= !m.enabled;
                            m.enabled = true;
                        }
                        if m.min.is_some() && ui.small_button("×").on_hover_text("Zurück zum automatischen Wert").clicked() {
                            m.min = None;
                        }
                    }
                });
            }
            if changed {
                p.mods_changed();
            }
            let on = p.mods_on();
            if on > 1 {
                ui.horizontal(|ui| {
                    ui.label("Mindestens");
                    if ui.small_button("–").clicked() {
                        p.need = p.need.saturating_sub(1).max(1);
                    }
                    ui.label(RichText::new(p.need.to_string()).color(GOLD_BRIGHT).strong());
                    if ui.small_button("+").clicked() {
                        p.need = (p.need + 1).min(on);
                    }
                    ui.label(format!("von {on} Mods müssen passen"));
                });
            }
        } else if p.goals.is_empty() {
            ui.label(theme::dim("Keine durchsuchbaren Mods gefunden.").small());
        }

        self.overlay_focus(focus);

        // ---- options + actions
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if !(p.exact && p.item.rarity == item::Rarity::Unique) {
                ui.checkbox(&mut p.uniques, "Auch Uniques");
            }
            ui.checkbox(&mut p.corrupted, "Auch Corrupted");
        });
        let query = p.query(&self.draft.character, self.trade_status);
        let outdated = u.searched.as_ref().is_some_and(|q| *q != query);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let free = u.ready && !matches!(u.trade, TradeState::Loading);
            if ui.add_enabled(free, egui::Button::new(RichText::new("Suchen").color(GOLD_BRIGHT))).clicked() {
                search = true;
            }
            if ui.add_enabled(u.ready, egui::Button::new("Auf Trade-Seite öffnen")).on_hover_text("Öffnet die Trade-Seite im Browser, alle Filter sind schon ausgefüllt").clicked() {
                let league = self.sh.settings().league;
                let url = match &u.trade {
                    TradeState::Done(r) if !r.search_id.is_empty() && !outdated => trade::trade_url(&league, &r.search_id),
                    _ => trade::query_link(&league, &query),
                };
                win::open_url(&url);
            }
            auto |= status_combo(ui, &mut self.trade_status) && u.ready;
        });
        trade_counter(ui);
        search |= auto && crate::ratelimit::budget().searches > AUTO_SEARCH_RESERVE;
        if outdated && !search {
            ui.label(RichText::new("Filter geändert – auf „Suchen“ klicken").color(GOLD_BRIGHT).small());
        }
        ui.add_space(6.0);

        // ---- results, cheapest first
        match &u.trade {
            TradeState::Idle => {}
            TradeState::Loading => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    match crate::ratelimit::waiting_secs() {
                        Some(s) => {
                            ui.label(RichText::new(format!("Trade-Limit: warte {s} s …")).color(GOLD));
                            ui.ctx().request_repaint_after(Duration::from_millis(250));
                        }
                        None => {
                            ui.label(theme::dim("Suche auf dem Trade-Markt…"));
                        }
                    }
                });
            }
            TradeState::Error(e) => {
                ui.label(RichText::new(e).color(BAD));
            }
            TradeState::Done(r) if r.listings.is_empty() => {
                ui.label(RichText::new("Keine Angebote gefunden. Stell den Regler niedriger oder nimm Haken raus.").color(TEXT));
            }
            TradeState::Done(r) => {
                ui.label(theme::dim(format!("{} Treffer, die günstigsten zuerst (Maus drauf = ganzes Item)", r.total)).small());
                let p = &u.plan;
                let rater = self.rater(p);
                let (own, aim) = (rater.own_score(), rater.aim(self.deal_aim));
                let rated = own.total(aim) > 0.0 && deals::supported(&p.item);
                let shown: Vec<&upgrade::Goal> = p.goals.iter().filter(|g| g.enabled).take(2).collect();
                egui::Grid::new("upgrade_listings").num_columns(shown.len() + 4).striped(true).spacing([8.0, 4.0]).show(ui, |ui| {
                    let head = |ui: &mut egui::Ui, t: &str| ui.label(RichText::new(t).color(TEXT_DIM).size(10.0));
                    head(ui, "PREIS");
                    head(ui, "BASIS");
                    for g in &shown {
                        head(ui, goal_short(g.key));
                    }
                    if rated {
                        head(ui, if aim == Aim::Damage { "GES.-SCHADEN" } else { "GESAMT" }).on_hover_text(RATING_HELP);
                    }
                    head(ui, "LEVEL");
                    ui.end_row();
                    for l in &r.listings {
                        let d = &l.details;
                        let tip = format!("{}\n\nGelistet vor {}{}", listing_tip(d), l.indexed, if l.online { ", Verkäufer online" } else { "" });
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 3.0;
                            price_label(ui, &self.icons, ecor, &fmt_amount(l.amount), &l.currency, 13.0, GOLD_BRIGHT);
                        })
                        .response
                        .on_hover_text(match l.div {
                            Some(v) => format!("≈ {}\n\n{tip}", crate::economy::format_price(v, ex_per_div)),
                            None => tip.clone(),
                        });
                        ui.horizontal(|ui| {
                            ui.set_width(100.0);
                            let name = egui::Label::new(RichText::new(&d.base).color(TEXT).size(12.0)).truncate().sense(Sense::click());
                            if ui.add(name).on_hover_text(format!("{tip}\n\nKlick: Angebot auf der Trade-Seite öffnen")).clicked() {
                                win::open_url(&trade::listing_link(&self.sh.settings().league, l, self.trade_status));
                            }
                        });
                        for g in &shown {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                match d.value(g.key) {
                                    Some(v) => {
                                        ui.label(RichText::new(fmt_goal(g.key, v)).color(TEXT));
                                        let gain = (v / g.value - 1.0) * 100.0;
                                        if gain.round() != 0.0 {
                                            ui.label(RichText::new(format!("{gain:+.0}%")).color(if gain > 0.0 { GOOD } else { BAD }).small());
                                        }
                                    }
                                    None => {
                                        ui.label(theme::dim("-"));
                                    }
                                }
                            })
                            .response
                            .on_hover_text(&tip);
                        }
                        if rated {
                            let (gear, _, [gain, ..]) = deals::compare(&rater, &own, l, &p.item.class, aim);
                            ui.label(RichText::new(format!("{} %", signed(gain))).color(if gain > 0.0 { GOOD } else { BAD }).strong())
                                .on_hover_ui(|ui| {
                                    ui.label(parts_text(&rater.parts(&gear, aim)));
                                });
                        }
                        ui.label(RichText::new(d.level.map_or("-".into(), |v| v.to_string())).color(TEXT)).on_hover_text(&tip);
                        ui.end_row();
                    }
                });
            }
        }
        if search { UpgradeAction::Search } else { UpgradeAction::None }
    }

    /// The overlay normally leaves the keyboard to the game: take it only while a number is typed.
    fn overlay_focus(&mut self, focus: FieldFocus) {
        match focus {
            FieldFocus::Gained if self.view != View::Dashboard => {
                self.overlay_typing = true;
                win::focus_own();
            }
            FieldFocus::Lost if self.overlay_typing => {
                self.overlay_typing = false;
                win::focus_game();
            }
            _ => {}
        }
    }

    /// Bargain finder: settings, the own item's rating, offers.
    fn draw_deals(&mut self, ui: &mut egui::Ui, u: &mut UpgradeState, focus: &mut FieldFocus) -> UpgradeAction {
        let eco = self.eco();
        let ecor = eco.as_deref();
        let p = &mut u.plan;
        let weapon = p.item.props.is_weapon();

        // ---- what for
        let rater = self.rater(p);
        let damage_only = rater.aim(Aim::Balanced) == Aim::Damage;
        ui.horizontal(|ui| {
            if weapon {
                ui.label(theme::dim("Schaden"));
                for (f, text) in [(Focus::All, "Alles"), (Focus::Phys, "Nur Physical"), (Focus::Ele, "Nur Elemental")] {
                    ui.selectable_value(&mut self.deal_focus, f, text);
                }
            } else if !damage_only {
                ui.label(theme::dim("Ziel"));
                for (a, text) in [(Aim::Balanced, "Ausgewogen"), (Aim::Damage, "Schaden"), (Aim::Survival, "Überleben")] {
                    ui.selectable_value(&mut self.deal_aim, a, text);
                }
            }
        });
        let class = if weapon || damage_only { p.item.class.clone() } else { self.draft.weapon.as_ref().map(|w| w.class.clone()).unwrap_or_default() };
        ui.horizontal(|ui| {
            ui.label(theme::dim("Hauptskill"));
            let skills = rating::skills_for(&class);
            let current = skills.iter().find(|s| s.name == self.draft.main_skill).map_or("Durchschnitt aller Skills", |s| s.name);
            egui::ComboBox::from_id_salt("main_skill").selected_text(current).width(190.0).height(320.0).show_ui(ui, |ui| {
                ui.selectable_value(&mut self.draft.main_skill, String::new(), "Durchschnitt aller Skills");
                for s in skills {
                    ui.selectable_value(&mut self.draft.main_skill, s.name.to_string(), s.name);
                }
            });
            ui.label(theme::dim(format!("+{:.0} % je Level", rater.growth())).small())
                .on_hover_text("So viel mehr Schaden macht der Skill mit jedem zusätzlichen Level (aus den Spieldaten).");
        });
        if !weapon && !damage_only && self.draft.weapon.is_none() && self.deal_aim != Aim::Survival {
            ui.label(RichText::new(format!("Tipp: Drück einmal {} auf deine Waffe, dann stimmt die Schadensbewertung.", self.hk(|h| &h.upgrade))).color(GOLD_BRIGHT).small());
        }
        // a click above changes the rating
        let rater = self.rater(p);
        if rater.needs_skill() {
            ui.label(RichText::new("Wähl deinen Hauptskill, sonst zählen Skill-Level für ein bestimmtes Element nicht mit.").color(GOLD_BRIGHT).small());
        }
        let aim = rater.aim(self.deal_aim);

        // ---- budget + options
        ui.horizontal(|ui| {
            ui.label(theme::dim("Budget"));
            let r = ui
                .add_sized([64.0, 24.0], egui::DragValue::new(&mut self.draft.deal_budget).range(0.1..=100000.0).speed(0.1).max_decimals(1))
                .on_hover_text("Höchstpreis: ziehen oder anklicken und tippen");
            focus.note(&r);
            for (unit, text) in [("divine", "Divine"), ("exalted", "Exalted"), ("chaos", "Chaos")] {
                if ui.selectable_label(self.draft.deal_unit == unit, text).clicked() && self.draft.deal_unit != unit {
                    // same value in the other currency
                    if let Some(e) = ecor {
                        let v = self.draft.deal_budget / unit_rate(e, &self.draft.deal_unit).max(0.001) * unit_rate(e, unit);
                        self.draft.deal_budget = ((v * 10.0).round() / 10.0).max(0.1);
                    }
                    self.draft.deal_unit = unit.into();
                }
            }
        });
        ui.horizontal(|ui| {
            if !(p.exact && p.item.rarity == item::Rarity::Unique) {
                ui.checkbox(&mut p.uniques, "Auch Uniques");
            }
            ui.checkbox(&mut p.corrupted, "Auch Corrupted");
            status_combo(ui, &mut self.trade_status);
        });

        // ---- the own item
        let own = rater.own_score();
        theme::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            let parts = rater.parts(&rater.own, aim);
            let r = ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                if weapon {
                    ui.label(RichText::new("Gesamtschaden deiner Waffe").color(GOLD));
                    ui.label(RichText::new(format!("{:.0}", own.damage)).color(GOLD_BRIGHT).size(18.0).strong());
                } else {
                    ui.label(RichText::new("Was dein Item dir bringt").color(GOLD));
                    ui.label(RichText::new(format!("{:+.0} %", rater.own_gain(aim))).color(GOLD_BRIGHT).size(18.0).strong());
                }
            });
            r.response.on_hover_text(RATING_HELP);
            let best: Vec<String> = parts.iter().take(4).map(|(n, g)| format!("{n} ({g:+.0} %)")).collect();
            ui.add(egui::Label::new(theme::dim(if best.is_empty() { "Keine Werte, die hier zählen".into() } else { best.join("  ·  ") }).small()).wrap())
                .on_hover_text(parts_text(&parts));
        });
        ui.add_space(2.0);

        // ---- search
        let budget_ex = self.deal_budget_ex();
        let free = crate::ratelimit::budget();
        let key = budget_ex.map(|b| self.hunt_key(p, b));
        let h = &u.hunt;
        let outdated = h.key.is_some() && key.is_some() && h.key != key;
        let idle = u.ready && h.running.is_none() && budget_ex.is_some() && own.total(aim) > 0.0;
        let mut action = UpgradeAction::None;
        ui.horizontal(|ui| {
            let b = egui::Button::new(RichText::new("Schnäppchen suchen").color(GOLD_BRIGHT).size(15.0)).min_size(egui::vec2(170.0, 30.0));
            let can = idle && free.searches >= deals::AUTO_SEARCHES && (outdated || h.key.is_none() || h.error.is_some() || h.started.is_none_or(|t| t.elapsed() > TRADE_CACHE_FOR));
            let why = if can || outdated || h.key.is_none() { format!("Braucht {} Suchen", deals::AUTO_SEARCHES) } else { "Die Ergebnisse unten sind noch aktuell".into() };
            if ui.add_enabled(can, b).on_hover_text(&why).on_disabled_hover_text(&why).clicked() {
                action = UpgradeAction::Hunt { more: false };
            }
            if h.key.is_some() && !outdated && h.done < h.steps {
                let b = egui::Button::new("Weitersuchen").min_size(egui::vec2(110.0, 30.0));
                let what = if weapon { "Sucht in einer günstigeren Preisklasse weiter" } else { "Sucht mit anderen Anforderungen weiter" };
                if ui.add_enabled(idle && free.searches >= 1, b).on_hover_text(format!("{what} und ergänzt die Liste. Braucht 1 Suche.")).clicked() {
                    action = UpgradeAction::Hunt { more: true };
                }
            }
        });
        trade_counter(ui);
        if budget_ex.is_none() {
            ui.label(theme::dim("Wechselkurse werden geladen…").small());
        }
        if own.total(aim) <= 0.0 {
            ui.label(RichText::new("Dein Item hat diese Schadensart nicht.").color(BAD));
            return action;
        }
        if outdated && h.running.is_none() {
            ui.label(RichText::new("Einstellungen geändert: neu suchen für passende Ergebnisse").color(GOLD_BRIGHT).small());
        }
        ui.add_space(4.0);

        // ---- offers
        if let Some(step) = h.running {
            ui.horizontal(|ui| {
                ui.spinner();
                let wait = crate::ratelimit::waiting_secs().map(|s| format!(", warte {s} s")).unwrap_or_default();
                ui.label(theme::dim(format!("Suche {step}{wait}…")));
            });
            ui.ctx().request_repaint_after(Duration::from_millis(250));
        }
        if let Some(e) = &h.error {
            ui.label(RichText::new(e).color(BAD));
        }
        if h.key.is_none() {
            ui.label(theme::dim(if weapon {
                "Findet den meisten Gesamtschaden fürs Geld. Skill-Level, Krit, Elementarschaden mit Attacken und leere Runen-Sockel zählen mit, nicht nur die DPS-Anzeige."
            } else {
                "Findet die günstigsten Items mit den Werten, die deinem Charakter am meisten bringen, zum Beispiel fehlende Resistenzen."
            }).small());
            return action;
        }
        let percent = if weapon { p.percent } else { self.deal_percent } as f64;
        let price = |l: &trade::Listing| l.div.or_else(|| ecor.and_then(|e| trade::currency_to_div(e, &l.currency, l.amount)));
        // rated anew on every frame (a few dozen listings), so the slider works without a search
        let deals = deals::pick(&rater, &h.found, &p.item.class, aim, percent, price);
        if !deals.is_empty() {
            ui.label(theme::dim("Von billig nach teuer, jeweils das Beste für den Preis. Klick öffnet das Angebot.").small());
        } else if h.running.is_none() && h.error.is_none() {
            ui.label(RichText::new(format!("Nichts gefunden, das mindestens {percent:.0} % besser ist. Stell den Regler niedriger, das Budget höher oder klick auf „Weitersuchen“.")).color(TEXT));
        }
        for d in &deals {
            let l = &h.found[d.listing];
            if deal_row(ui, &self.icons, ecor, l, d, &rater, aim) {
                win::open_url(&trade::listing_link(&self.sh.settings().league, l, self.trade_status));
            }
        }
        action
    }

    fn body_ritual(&mut self, ui: &mut egui::Ui) {
        if let Some((View::Ritual, note)) = &self.scan_note {
            ui.label(theme::dim(note));
        }
        let s = self.sh.settings();
        let threshold = s.ritual_threshold_ex;
        let overlay = self.view != View::Dashboard;

        if let Some((done, total)) = self.ritual_progress {
            ui.label(RichText::new("Lade Item-Icons (nur beim ersten Mal)…").color(TEXT));
            let p = if total > 0 { done as f32 / total as f32 } else { 0.0 };
            ui.add(egui::ProgressBar::new(p).text(format!("{done} / {total}")));
            ui.add_space(8.0);
        }

        let mut show_table = !overlay;
        match &self.ritual {
            None if overlay => show_table = self.ritual_progress.is_none(),
            None => {}
            Some(Err(e)) => {
                ui.label(RichText::new(e).color(BAD));
                ui.label(theme::dim("Tipp: Favours-Fenster offen lassen und F5 drücken. Spiel im Modus „Windowed Fullscreen“.").small());
                ui.add_space(6.0);
                show_table = true;
            }
            Some(Ok(res)) => {
                let eco = self.eco();
                ui.label(theme::dim(format!(
                    "{} Belohnung(en) erkannt · Liga: {}. Für den exakten Preis: Maus aufs Item + {}.",
                    res.detections.len(),
                    s.league,
                    s.hotkeys.price_check
                )).small());
                ui.add_space(4.0);
                let unit = &mut self.ritual_unit;
                ui.horizontal(|ui| {
                    ui.label(theme::dim("Wert in").small());
                    for (cur, label) in [("divine", "Divine"), ("exalted", "Exalted"), ("chaos", "Chaos")] {
                        if ui.selectable_label(*unit == cur, label).clicked() {
                            *unit = cur;
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(RichText::new("Wie kommen die Werte zustande?").color(MAGIC).small().underline()).on_hover_text(
                            "Preis (gold): Schätzung von poe.ninja. Uniques gibt es oft auf mehreren Basen (normal, Runeforged, Runemastered), \
                             die im Favours-Fenster gleich aussehen – dann steht dort die Spanne von der günstigsten bis zur teuersten Variante. \
                             Omens: Kurs am Currency Exchange.\n\n\
                             Sortiert und golden hervorgehoben wird nach dem unteren Wert, damit nichts teurer aussieht, als es sicher ist.\n\n\
                             „Trade“ öffnet die aktuellen Angebote auf der Trade-Seite (ohne das Trade-Limit der App zu belasten).\n\n\
                             Prozent: wie sicher das Item im Favours-Fenster am Bild erkannt wurde (nicht der Preis).",
                        );
                    });
                });
                ui.add_space(2.0);
                let mut dets: Vec<&crate::ritual::Detection> = res.detections.iter().collect();
                dets.sort_by(|a, b| {
                    let va = self.ritual_value(a, eco.as_deref()).map_or(0.0, |v| v.0 + v.1 * 1e-6);
                    let vb = self.ritual_value(b, eco.as_deref()).map_or(0.0, |v| v.0 + v.1 * 1e-6);
                    vb.partial_cmp(&va).unwrap_or(std::cmp::Ordering::Equal)
                });
                for d in dets {
                    self.ritual_row(ui, d, eco.as_deref(), threshold);
                }
                ui.add_space(4.0);
                ui.label(theme::dim(format!("{} erneut scannen · Esc schließen · hervorgehoben ab {threshold} ex", s.hotkeys.ritual_loot)).small());
            }
        }

        if show_table {
            ui.add_space(6.0);
            ui.label(RichText::new("Alle Omen-Preise").color(GOLD));
            ui.label(theme::dim(format!("Hervorgehoben ab {threshold} ex (änderbar in den Einstellungen)")).small());
            let mut search = std::mem::take(&mut self.search_ritual);
            self.price_table(ui, &["Ritual"], &mut search, Some(threshold));
            self.search_ritual = search;
        }
    }

    /// Value range of a detected reward in divines (poe.ninja): uniques that exist on several bases
    /// (normal / Runeforged / Runemastered) look identical, so cheapest..most expensive variant.
    fn ritual_value(&self, d: &crate::ritual::Detection, eco: Option<&EconomyData>) -> Option<(f64, f64)> {
        let (best, _) = d.best()?;
        let vals: Vec<f64> = match eco {
            Some(e) if best.category != "Ritual" => e.variants(&best.name).iter().map(|v| v.div).collect(),
            _ => Vec::new(),
        };
        if vals.is_empty() {
            return Some((best.div, best.div));
        }
        let lo = vals.iter().cloned().fold(f64::MAX, f64::min);
        let hi = vals.iter().cloned().fold(f64::MIN, f64::max);
        Some((lo, hi))
    }

    fn ritual_row(&self, ui: &mut egui::Ui, d: &crate::ritual::Detection, eco: Option<&EconomyData>, threshold: f32) {
        let Some((best, conf)) = d.best() else {
            ui.label(theme::dim(format!("Unbekanntes Item ({}×{})", d.w, d.h)));
            return;
        };
        let uncertain = d.uncertain();
        let (lo, hi) = self.ritual_value(d, eco).unwrap_or((best.div, best.div));
        // highlighted only if even the cheapest variant is worth it
        let hot = !uncertain && eco.map_or(0.0, |e| e.to_ex(lo)) >= threshold as f64;
        let unit = self.ritual_unit;
        let league = self.sh.settings().league;
        let omen = best.category == "Ritual";
        let frame = egui::Frame::new()
            .fill(if hot { Color32::from_rgb(52, 42, 22) } else { BG_RAISED })
            .stroke(Stroke::new(1.0_f32, if hot { GOLD } else { BORDER }))
            .corner_radius(6)
            .inner_margin(egui::Margin::same(8));
        frame.show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                self.icons.show(ui, &best.icon, 36.0);
                ui.vertical(|ui| {
                    let title = if uncertain { format!("Möglich: {}", best.name) } else { best.name.clone() };
                    ui.label(RichText::new(title).color(if hot { GOLD_BRIGHT } else { TEXT }).strong());
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        ui.label(theme::dim(if omen { "Omen" } else { "Unique" }).small());
                        if !omen && !uncertain {
                            // a share link needs no API request, so it never touches the trade limit
                            let q = serde_json::json!({
                                "status": { "option": "securable" },
                                "name": best.name,
                                "stats": [{ "type": "and", "filters": [] }],
                            });
                            if ui.small_button("Trade").on_hover_text("Angebote auf der Trade-Seite öffnen (Sofortkauf)").clicked() {
                                win::open_url(&trade::query_link(&league, &q));
                            }
                        }
                    });
                    if uncertain && d.matches.len() > 1 {
                        let names: Vec<&str> = d.matches.iter().map(|m| m.0.name.as_str()).collect();
                        ui.label(RichText::new(format!("Unsicher. Möglich: {}", names.join(", "))).color(MAGIC).small());
                    }
                    // the same unique on special bases looks identical but is priced separately
                    if let Some(e) = eco.filter(|_| !omen) {
                        let vars = e.variants(&best.name);
                        if vars.len() > 1 {
                            let rate = unit_rate(e, unit);
                            let short = unit_short(unit);
                            let list: Vec<String> = vars
                                .iter()
                                .map(|v| {
                                    let kind = if v.base_type.starts_with("Rune") { v.base_type.split(' ').next().unwrap_or("") } else { "normal" };
                                    format!("{kind} {} {short}", fmt_rate(v.div * rate))
                                })
                                .collect();
                            ui.label(RichText::new(list.join(" · ")).color(TEXT_DIM).small()).on_hover_text(format!(
                                "Dieses Unique gibt es auf {} Basen, die im Favours-Fenster gleich aussehen – daher die Spanne.\n\
                                 Welche Basis es ist, zeigt der Price Check: Maus aufs Item + {}.",
                                vars.len(),
                                self.sh.settings().hotkeys.price_check
                            ));
                        }
                    }
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.vertical(|ui| {
                        if let Some(e) = eco {
                            let rate = unit_rate(e, unit);
                            let text = if (hi - lo).abs() < 1e-9 { fmt_rate(lo * rate) } else { format!("{} – {}", fmt_rate(lo * rate), fmt_rate(hi * rate)) };
                            let r = ui
                                .horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 3.0;
                                    ui.label(RichText::new(text).color(if hot { GOLD_BRIGHT } else { GOLD }).size(16.0).strong());
                                    currency_icon_or_text(ui, &self.icons, eco, unit, 20.0);
                                })
                                .response;
                            let listings: u32 = e.variants(&best.name).iter().map(|v| v.listings).sum();
                            let src = if omen {
                                "poe.ninja: aktueller Kurs am Currency Exchange.".to_string()
                            } else {
                                format!(
                                    "poe.ninja: Preisschätzung aus den Angeboten auf der Trade-Seite ({listings} Angebote). \
                                     Rolls sind nicht berücksichtigt.\nBei günstigen Uniques liegt die Schätzung oft über dem, was sie wirklich bringen – \
                                     „Trade“ zeigt die aktuellen Angebote."
                                )
                            };
                            r.on_hover_text(format!(
                                "{src}\n\n= {} div · {} ex · {} chaos",
                                range_text(lo, hi, 1.0),
                                range_text(lo, hi, e.ex_per_div),
                                range_text(lo, hi, e.chaos_per_div)
                            ));
                            ui.label(RichText::new("poe.ninja").color(TEXT_DIM).size(10.0));
                        }
                        let col = if *conf >= 70.0 { GOOD } else if *conf >= 55.0 { GOLD } else { BAD };
                        ui.label(RichText::new(format!("{conf:.0} % sicher")).color(col).small()).on_hover_text(format!(
                            "Erkennungssicherheit: Wie genau das Bild im Favours-Fenster ({}×{} Felder) mit dem offiziellen Icon übereinstimmt.\nAb 70 % sicher · 55–70 % bitte prüfen · unter 55 % unsicher.\nDer Prozentwert sagt nichts über den Preis aus.",
                            d.w, d.h
                        ));
                    });
                });
            });
        });
        ui.add_space(4.0);
    }
    /// Transparent strip next to the Runeshape panel: one value badge per reward row.
    fn ui_rune_strip(&mut self, ui: &mut egui::Ui, scan: &crate::runes::RuneScan, rect: win::Rect) {
        let ppp = ui.ctx().pixels_per_point();
        let eco = self.eco();
        let ex_per_div = eco.as_ref().map_or(100.0, |e| e.ex_per_div);
        let best = scan.rows.iter().filter_map(|r| r.value_div).fold(f64::MIN, f64::max);
        let area = ui.max_rect();
        for (i, row) in scan.rows.iter().enumerate() {
            let cy = area.top() + (row.y - rect.y) as f32 / ppp;
            let h = (row.h as f32 * 1.9 / ppp).clamp(20.0, 36.0);
            let r = egui::Rect::from_min_size(egui::pos2(area.left() + 2.0, cy - h / 2.0), egui::vec2(area.width() - 4.0, h));
            let is_best = row.value_div.is_some_and(|v| (v - best).abs() < 1e-12);
            let painter = ui.painter();
            painter.rect_filled(r, 5.0, Color32::from_rgba_unmultiplied(14, 12, 10, 235));
            painter.rect_stroke(
                r,
                5.0,
                Stroke::new(if is_best { 2.0_f32 } else { 1.0_f32 }, if is_best { GOLD_BRIGHT } else { BORDER_BRIGHT }),
                egui::StrokeKind::Inside,
            );
            let (text, col) = match row.value_div {
                Some(v) => (crate::economy::format_price(v, ex_per_div), if is_best { GOLD_BRIGHT } else { TEXT }),
                None => ("?".to_string(), TEXT_DIM),
            };
            painter.text(
                egui::pos2(r.left() + 8.0, r.center().y),
                egui::Align2::LEFT_CENTER,
                text,
                egui::FontId::proportional((h * 0.55).clamp(12.0, 17.0)),
                col,
            );
            let tip = match &row.item {
                Some(it) => format!("{}x {} à {}", row.qty, it.name, crate::economy::format_price(it.div, ex_per_div)),
                None => format!("{}x {} (kein Marktpreis gefunden)", row.qty, row.ocr_name),
            };
            ui.interact(r, ui.id().with(("rune", i)), Sense::hover()).on_hover_text(tip);
        }
    }

    fn body_runes(&mut self, ui: &mut egui::Ui) {
        if let Some((Err(e), _)) = &self.runes {
            ui.label(RichText::new(e).color(BAD));
            ui.label(theme::dim("Tipp: Runeshape-Fenster offen lassen und F6 drücken. Unten alle Runen-Preise.").small());
            ui.add_space(6.0);
        }
        let mut search = std::mem::take(&mut self.search_runes);
        self.price_table(ui, &["Runes"], &mut search, None);
        self.search_runes = search;
    }

    /// Transparent window over the essence stash tab: one value badge on the biggest owned tier of each essence.
    fn ui_essence_badges(&self, ui: &mut egui::Ui, scan: &crate::essences::EssenceScan, rect: win::Rect) {
        let ppp = ui.ctx().pixels_per_point();
        let ex_per_div = self.eco().map_or(100.0, |e| e.ex_per_div.max(1.0));
        let threshold = self.sh.settings.read().unwrap().ritual_threshold_ex as f64;
        let origin = ui.max_rect().min;
        let size = egui::vec2(scan.slot, scan.slot * 0.34) / ppp;
        for c in &scan.cells {
            // at the bottom of the slot, so the stack size stays readable
            let bottom = origin + egui::vec2((c.x - rect.x) as f32, (c.y - rect.y) as f32 + scan.slot * 0.5) / ppp;
            let r = egui::Rect::from_min_size(bottom - egui::vec2(size.x / 2.0, size.y), size);
            let ex = c.item.as_ref().map(|i| i.div * ex_per_div);
            let (text, color, border) = match ex {
                Some(ex) => {
                    let value = if ex >= ex_per_div {
                        format!("{:.1} div", ex / ex_per_div)
                    } else if ex >= 10.0 {
                        format!("{ex:.0} ex")
                    } else {
                        format!("{ex:.1} ex")
                    };
                    let (color, border) = match ex {
                        ex if ex >= threshold => (GOLD_BRIGHT, GOLD_BRIGHT),
                        ex if ex < 1.0 => (TEXT_DIM, BORDER_BRIGHT),
                        _ => (TEXT, BORDER_BRIGHT),
                    };
                    (if c.rough() { format!("~{value}") } else { value }, color, border)
                }
                None => ("?".to_string(), TEXT_DIM, BORDER_BRIGHT),
            };
            let painter = ui.painter();
            painter.rect_filled(r, 3.0, Color32::from_rgba_unmultiplied(14, 12, 10, 235));
            painter.rect_stroke(r, 3.0, Stroke::new(1.0_f32, border), egui::StrokeKind::Inside);
            painter.text(r.center(), egui::Align2::CENTER_CENTER, text, egui::FontId::proportional(size.y * 0.72), color);
        }
    }

    fn body_essences(&mut self, ui: &mut egui::Ui) {
        if let Some((Err(e), _)) = &self.essences {
            ui.label(RichText::new(e).color(BAD));
            ui.label(theme::dim(format!("Tipp: Essence-Tab in der Truhe öffnen und {} drücken. Unten alle Essence-Preise.", self.sh.settings().hotkeys.essences)).small());
            ui.add_space(6.0);
        }
        let mut search = std::mem::take(&mut self.search_essences);
        self.price_table(ui, &["Essences"], &mut search, None);
        self.search_essences = search;
    }

    /// Searchable, value-sorted price list of one or more poe.ninja categories (virtualised rows).
    fn price_table(&mut self, ui: &mut egui::Ui, cats: &[&str], search: &mut String, threshold_ex: Option<f32>) {
        let Some(eco) = self.eco() else {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(theme::dim("Lade Marktpreise…"));
            });
            if let Some(e) = self.sh.economy.last_error.lock().unwrap().as_ref() {
                ui.label(RichText::new(e).color(BAD));
            }
            return;
        };
        ui.add(egui::TextEdit::singleline(search).hint_text("🔍 Suchen…").desired_width(f32::INFINITY));
        ui.add_space(4.0);
        let needle = search.to_lowercase();
        let mut rows: Vec<&crate::economy::PriceEntry> = cats
            .iter()
            .flat_map(|c| eco.in_category(c))
            .filter(|e| needle.is_empty() || e.name.to_lowercase().contains(&needle))
            .collect();
        rows.sort_by(|a, b| b.div.partial_cmp(&a.div).unwrap_or(std::cmp::Ordering::Equal));
        if rows.is_empty() {
            ui.label(theme::dim("Keine Einträge."));
            return;
        }
        let row_h = 30.0;
        egui::ScrollArea::vertical().id_salt(cats.join(",")).auto_shrink([false, true]).max_height(ui.available_height().max(260.0)).show_rows(
            ui,
            row_h,
            rows.len(),
            |ui, range| {
                for e in &rows[range] {
                    let hot = threshold_ex.is_some_and(|t| eco.to_ex(e.div) >= t as f64);
                    let frame = egui::Frame::new()
                        .fill(if hot { Color32::from_rgb(52, 42, 22) } else { Color32::TRANSPARENT })
                        .corner_radius(4)
                        .inner_margin(egui::Margin::symmetric(4, 1));
                    frame.show(ui, |ui| {
                        ui.set_height(row_h - 4.0);
                        ui.horizontal_centered(|ui| {
                            self.icons.show(ui, &e.icon, 24.0);
                            ui.label(RichText::new(&e.name).color(if hot { GOLD_BRIGHT } else { TEXT }));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(RichText::new(eco.format(e.div)).color(if hot { GOLD_BRIGHT } else { GOLD }).strong());
                                if let Some(ch) = e.change {
                                    let col = if ch >= 0.0 { GOOD } else { BAD };
                                    ui.label(RichText::new(format!("{ch:+.0}%")).color(col).small());
                                }
                            });
                        });
                    });
                }
            },
        );
    }

    fn body_reveal(&mut self, ui: &mut egui::Ui) {
        match &self.reveal {
            None => empty_state(ui, &format!("Im Spiel die Mod-Auswahl öffnen und {} drücken.", self.hk(|h| &h.reveal_mods))),
            Some(Err(e)) => {
                ui.label(RichText::new(e).color(BAD));
            }
            Some(Ok(hits)) if hits.is_empty() => {
                ui.label(RichText::new("Keine Modifier erkannt.").color(TEXT));
                ui.label(theme::dim("Ist das Auswahlfenster offen und nicht verdeckt? Tipp: In den Einstellungen „Screenshots von Scans speichern“ aktivieren und mir den Screenshot schicken."));
            }
            Some(Ok(hits)) => {
                for h in hits {
                    theme::card().show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        if let Some(m) = &h.matched {
                            ui.horizontal(|ui| {
                                let affix = if m.affix == "prefix" { "Präfix" } else { "Suffix" };
                                ui.label(RichText::new(affix).color(TEXT_DIM).small());
                                let col = match m.tier {
                                    1 => GOLD_BRIGHT,
                                    2 => GOLD,
                                    _ => TEXT,
                                };
                                ui.label(RichText::new(format!("T{} / {}", m.tier, m.tier_count)).color(col).strong());
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.label(theme::dim(format!("„{}“ · Lvl {}", m.name, m.level)).small());
                                });
                            });
                            ui.label(RichText::new(&m.text).color(DESECRATED));
                        }
                        ui.label(theme::dim(format!("erkannt: {}", h.ocr)).small());
                    });
                    ui.add_space(4.0);
                }
            }
        }
    }

    fn body_instill(&mut self, ui: &mut egui::Ui) {
        let sh = self.sh.clone();
        let recipes = match gamedata::RECIPES.get_or_start(gamedata::load_recipes, move || sh.send(Msg::Repaint)) {
            Ok(Some(r)) => r,
            Ok(None) => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(theme::dim("Lade Instilling-Rezepte…"));
                });
                return;
            }
            Err(e) => {
                ui.label(RichText::new(e).color(BAD));
                return;
            }
        };
        let eco = self.eco();
        let cost = |r: &Recipe| -> Option<f64> {
            let e = eco.as_ref()?;
            r.emotions.iter().map(|&i| e.find(EMOTIONS[i as usize]).map(|p| p.div)).sum()
        };

        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.instill_by_emotion, false, "Notable suchen");
            ui.selectable_value(&mut self.instill_by_emotion, true, "Emotionen wählen");
        });
        ui.add_space(4.0);

        let ex_per_div = eco.as_ref().map_or(100.0, |e| e.ex_per_div);
        let list: Vec<&Recipe> = if self.instill_by_emotion {
            ui.horizontal(|ui| {
                for (slot, pick) in self.instill_pick.iter_mut().enumerate() {
                    let label = pick.map(gamedata::emotion_short).unwrap_or("–");
                    egui::ComboBox::from_id_salt(("emo", slot)).selected_text(label).width(110.0).show_ui(ui, |ui| {
                        ui.selectable_value(pick, None, "–");
                        for (i, name) in EMOTIONS.iter().enumerate() {
                            ui.selectable_value(pick, Some(i as u8), *name);
                        }
                    });
                }
            });
            recipes
                .iter()
                .filter(|r| self.instill_pick.iter().enumerate().all(|(i, p)| p.is_none_or(|p| r.emotions.get(i) == Some(&p))))
                .collect()
        } else {
            ui.add(egui::TextEdit::singleline(&mut self.search_instill).hint_text("🔍 Notable, z. B. Heavy Buffer").desired_width(f32::INFINITY));
            let needle = self.search_instill.to_lowercase();
            recipes.iter().filter(|r| needle.is_empty() || r.notable.to_lowercase().contains(&needle)).collect()
        };
        ui.label(theme::dim(format!("{} Treffer", list.len())).small());
        ui.add_space(2.0);

        let row_h = 46.0;
        egui::ScrollArea::vertical().id_salt("instill").auto_shrink([false, true]).show_rows(ui, row_h, list.len(), |ui, range| {
            for r in &list[range] {
                egui::Frame::new().inner_margin(egui::Margin::symmetric(4, 2)).show(ui, |ui| {
                    ui.set_height(row_h - 6.0);
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&r.notable).color(GOLD_BRIGHT));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if let Some(c) = cost(r) {
                                    ui.label(RichText::new(crate::economy::format_price(c, ex_per_div)).color(GOLD).strong());
                                }
                            });
                        });
                        ui.horizontal(|ui| {
                            for &e in &r.emotions {
                                emotion_chip(ui, e);
                            }
                        });
                    });
                });
                ui.separator();
            }
        });
    }

    // ------------------------------------------------------------------ update dialog

    fn ui_update_dialog(&mut self, ctx: &egui::Context) {
        if matches!(self.update, UpdateUi::None) || self.view != View::Dashboard {
            return;
        }
        let mut close = false;
        let mut start: Option<UpdateInfo> = None;
        egui::Window::new(RichText::new("Update verfügbar").color(GOLD_BRIGHT))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .fixed_size(egui::vec2(440.0, 0.0))
            .show(ctx, |ui| match &self.update {
                UpdateUi::Available(info) => {
                    ui.label(RichText::new(format!("Neue Version {} verfügbar!", info.version)).size(16.0).strong());
                    ui.label(theme::dim(format!("Du hast Version {}.", updater::VERSION)));
                    if !info.notes.trim().is_empty() {
                        ui.add_space(6.0);
                        ui.label(RichText::new("WAS IST NEU").color(TEXT_DIM).size(10.5));
                        theme::card().show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            egui::ScrollArea::vertical().max_height(240.0).show(ui, |ui| release_notes(ui, &info.notes));
                        });
                    }
                    if let Some(repo) = updater::REPO {
                        if ui.small_button("Alle Änderungen auf GitHub").clicked() {
                            win::open_url(&format!("https://github.com/{repo}/releases"));
                        }
                    }
                    ui.add_space(8.0);
                    ui.label("Möchtest du jetzt updaten?");
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        if ui.add(egui::Button::new(RichText::new("  Ja  ").strong()).fill(Color32::from_rgb(92, 72, 40))).clicked() {
                            start = Some(info.clone());
                        }
                        if ui.button("  Nein  ").clicked() {
                            close = true;
                        }
                    });
                }
                UpdateUi::Downloading(info, progress) => {
                    let p = progress.load(Ordering::Relaxed) as f32 / 1000.0;
                    ui.label(format!("Lade Version {} herunter…", info.version));
                    ui.add(egui::ProgressBar::new(p).show_percentage());
                    ui.label(theme::dim("Die App startet nach dem Update automatisch neu.").small());
                    ui.ctx().request_repaint_after(Duration::from_millis(100));
                }
                UpdateUi::Error(e) => {
                    ui.label(RichText::new(format!("Update fehlgeschlagen: {e}")).color(BAD));
                    if ui.button("OK").clicked() {
                        close = true;
                    }
                }
                UpdateUi::None => {}
            });
        if close {
            self.update = UpdateUi::None;
        }
        if let Some(info) = start {
            let progress = Arc::new(AtomicU32::new(0));
            self.update = UpdateUi::Downloading(info.clone(), progress.clone());
            let sh = self.sh.clone();
            std::thread::spawn(move || match updater::download_and_run(&info, progress) {
                Ok(()) => sh.send(Msg::Quit),
                Err(e) => sh.send(Msg::UpdateFailed(e)),
            });
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.process_messages(ctx);

        if ctx.input(|i| i.viewport().close_requested()) {
            // Alt+F4 / taskbar close: keep running in the tray
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.sh.hide();
        }
        if self.first_frame {
            self.first_frame = false;
            if self.sh.settings().start_minimized {
                self.sh.hide();
            }
        }

        let view = self.view;
        if view == View::Runes {
            if let Some((Ok(scan), rect)) = &self.runes {
                let (scan, rect) = (scan.clone(), *rect);
                egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx, |ui| self.ui_rune_strip(ui, &scan, rect));
                return;
            }
        }
        if view == View::Essences {
            if let Some((Ok(scan), rect)) = &self.essences {
                let (scan, rect) = (scan.clone(), *rect);
                egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx, |ui| self.ui_essence_badges(ui, &scan, rect));
                return;
            }
        }
        egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx, |ui| {
            theme::window_frame().show(ui, |ui| {
                ui.set_min_size(ui.available_size());
                if view == View::Dashboard {
                    self.ui_dashboard(ui);
                } else {
                    self.ui_overlay(ui, view);
                }
            });
            self.resize_edges(ui);
        });
        self.ui_update_dialog(ctx);
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }
}

// ---------------------------------------------------------------------------------------------

/// poe.ninja currency-exchange categories (type id, label).
const ECO_CATEGORIES: &[(&str, &str)] = &[
    ("Currency", "Currency"),
    ("Fragments", "Fragments"),
    ("Runes", "Runes"),
    ("Essences", "Essences"),
    ("SoulCores", "Soul Cores"),
    ("Ritual", "Omens"),
    ("Abyss", "Abyss"),
    ("UncutGems", "Uncut Gems"),
    ("LineageSupportGems", "Lineage Gems"),
    ("Idols", "Idols"),
    ("Expedition", "Expedition"),
    ("Delirium", "Delirium"),
    ("Breach", "Breach"),
    ("Verisium", "Verisium"),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum EcoSort {
    Name,
    Value,
    Change,
    Volume,
}

struct EcoView {
    category: &'static str,
    unit: &'static str,
    search: String,
    sort: EcoSort,
    desc: bool,
}

impl Default for EcoView {
    fn default() -> Self {
        Self { category: "Currency", unit: "exalted", search: String::new(), sort: EcoSort::Value, desc: true }
    }
}

/// "UncutGems" -> "uncut-gems" (poe.ninja URL slug)
fn kebab(s: &str) -> String {
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if c.is_uppercase() && i > 0 {
            out.push('-');
        }
        out.extend(c.to_lowercase());
    }
    out
}

/// Divines -> chosen value currency.
fn unit_rate(e: &EconomyData, unit: &str) -> f64 {
    match unit {
        "divine" => 1.0,
        "chaos" => e.chaos_per_div,
        _ => e.ex_per_div,
    }
}

/// "exalted" -> "Exalted"
fn unit_short(unit: &str) -> &str {
    trade::currency_name(unit).map_or(unit, |n| n.split(' ').next().unwrap_or(n))
}

/// "1.2 – 9.5" (or one number if both are the same), values in divines times `rate`.
fn range_text(lo: f64, hi: f64, rate: f64) -> String {
    if (hi - lo).abs() < 1e-9 {
        fmt_rate(lo * rate)
    } else {
        format!("{} – {}", fmt_rate(lo * rate), fmt_rate(hi * rate))
    }
}

/// Number formatting for exchange rates: more decimals for small values.
fn fmt_rate(v: f64) -> String {
    let a = v.abs();
    if a >= 100.0 {
        format!("{v:.0}")
    } else if a >= 10.0 {
        format!("{v:.1}")
    } else if a >= 1.0 {
        format!("{v:.2}")
    } else if a >= 0.01 {
        format!("{v:.3}")
    } else {
        format!("{v:.4}")
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DragKind {
    Move,
    Left,
    Right,
    Bottom,
    BottomLeft,
    BottomRight,
}

struct WinDrag {
    kind: DragKind,
    cursor: (i32, i32),
    rect: win::Rect,
}

fn own_hwnd(cc: &eframe::CreationContext<'_>) -> Hwnd {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    cc.window_handle()
        .ok()
        .and_then(|h| match h.as_raw() {
            RawWindowHandle::Win32(w) => Some(Hwnd(w.hwnd.get())),
            _ => None,
        })
        .unwrap_or_default()
}

fn apply_hotkeys(s: &Settings) -> Vec<String> {
    let h = &s.hotkeys;
    hotkeys::set_bindings(
        &[
            (Action::PriceCheck, h.price_check.as_str()),
            (Action::Upgrade, h.upgrade.as_str()),
            (Action::RitualLoot, h.ritual_loot.as_str()),
            (Action::RevealMods, h.reveal_mods.as_str()),
            (Action::RuneRewards, h.rune_rewards.as_str()),
            (Action::Essences, h.essences.as_str()),
            (Action::Instilling, h.instilling.as_str()),
            (Action::Dashboard, h.dashboard.as_str()),
        ],
        s.hotkeys_only_in_game,
    )
}

/// First league that is neither Standard nor Hardcore = current challenge league.
fn default_league(list: &[String]) -> Option<String> {
    list.iter()
        .find(|l| !l.contains("Standard") && !l.contains("Hardcore") && !l.starts_with("HC") && !l.contains("Early Access"))
        .or_else(|| list.first())
        .cloned()
}

fn build_tray(sh: Arc<Shared>) -> Option<tray_icon::TrayIcon> {
    use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
    use tray_icon::{Icon, MouseButton, TrayIconBuilder, TrayIconEvent};
    let menu = Menu::new();
    let open = MenuItem::new("Dashboard öffnen", true, None);
    let quit_item = MenuItem::new("Beenden", true, None);
    menu.append_items(&[&open, &PredefinedMenuItem::separator(), &quit_item]).ok()?;
    let (open_id, quit_id) = (open.id().clone(), quit_item.id().clone());
    let sh1 = sh.clone();
    MenuEvent::set_event_handler(Some(move |e: MenuEvent| {
        if e.id == open_id {
            sh1.show(View::Dashboard, None);
        } else if e.id == quit_id {
            quit();
        }
    }));
    TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
        if let TrayIconEvent::DoubleClick { button: MouseButton::Left, .. } = e {
            sh.show(View::Dashboard, None);
        }
    }));
    let icon = Icon::from_rgba(crate::icon::icon_rgba(32), 32, 32).ok()?;
    TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip(window_title())
        .with_icon(icon)
        .build()
        .map_err(|e| log::warn!("tray: {e}"))
        .ok()
}

fn quit() {
    // remove the tray icon cleanly (otherwise a ghost icon stays until hovered)
    let _ = TRAY.try_with(|t| t.borrow_mut().take());
    std::process::exit(0);
}

fn page_header(ui: &mut egui::Ui, title: &str, hotkey: &str, text: &str) {
    ui.horizontal(|ui| {
        ui.label(theme::gold_heading(title));
        if !hotkey.is_empty() {
            key_badge(ui, hotkey);
        }
    });
    ui.label(theme::dim(text));
    ui.add_space(10.0);
}

fn key_badge(ui: &mut egui::Ui, key: &str) {
    egui::Frame::new()
        .fill(BG)
        .stroke(Stroke::new(1.0_f32, BORDER_BRIGHT))
        .corner_radius(4)
        .inner_margin(egui::Margin::symmetric(6, 1))
        .show(ui, |ui| {
            ui.label(RichText::new(if key.is_empty() { "–" } else { key }).color(GOLD_BRIGHT).monospace().size(12.0));
        });
}

fn empty_state(ui: &mut egui::Ui, text: &str) {
    ui.add_space(30.0);
    ui.vertical_centered(|ui| {
        let (r, _) = ui.allocate_exact_size(egui::vec2(28.0, 28.0), Sense::hover()); diamond(ui.painter(), r.center(), 10.0, BG_RAISED, BORDER_BRIGHT);
        ui.label(theme::dim(text));
    });
}

fn emotion_chip(ui: &mut egui::Ui, idx: u8) {
    let col = match idx {
        0..=2 => Color32::from_rgb(150, 150, 150),
        3..=6 => Color32::from_rgb(120, 170, 220),
        7..=9 => Color32::from_rgb(200, 120, 220),
        _ => Color32::from_rgb(235, 170, 80),
    };
    egui::Frame::new()
        .stroke(Stroke::new(1.0_f32, col))
        .corner_radius(10)
        .inner_margin(egui::Margin::symmetric(7, 0))
        .show(ui, |ui| {
            ui.label(RichText::new(gamedata::emotion_short(idx)).color(col).small());
        })
        .response
        .on_hover_text(EMOTIONS[idx as usize]);
}

// ---- painted icons (the bundled fonts lack many symbol glyphs) ----

fn diamond(painter: &egui::Painter, c: egui::Pos2, r: f32, fill: Color32, stroke: Color32) {
    painter.add(egui::Shape::convex_polygon(
        vec![egui::pos2(c.x, c.y - r), egui::pos2(c.x + r, c.y), egui::pos2(c.x, c.y + r), egui::pos2(c.x - r, c.y)],
        fill,
        Stroke::new(1.2_f32, stroke),
    ));
}

fn dot(ui: &mut egui::Ui, color: Color32, filled: bool) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), Sense::hover());
    if filled {
        ui.painter().circle_filled(rect.center(), 4.0, color);
    } else {
        ui.painter().circle_stroke(rect.center(), 3.5, Stroke::new(1.2_f32, color));
    }
}

#[derive(Clone, Copy)]
enum IconKind {
    Close,
    Minimize,
}

fn icon_button(ui: &mut egui::Ui, kind: IconKind) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(26.0, 24.0), Sense::click());
    let hovered = resp.hovered();
    if hovered {
        let bg = if matches!(kind, IconKind::Close) { Color32::from_rgb(120, 40, 30) } else { BG_HOVER };
        ui.painter().rect_filled(rect, 4.0, bg);
    }
    let col = if hovered { GOLD_BRIGHT } else { TEXT };
    let c = rect.center();
    let s = 5.0;
    let stroke = Stroke::new(1.5_f32, col);
    match kind {
        IconKind::Close => {
            ui.painter().line_segment([egui::pos2(c.x - s, c.y - s), egui::pos2(c.x + s, c.y + s)], stroke);
            ui.painter().line_segment([egui::pos2(c.x - s, c.y + s), egui::pos2(c.x + s, c.y - s)], stroke);
        }
        IconKind::Minimize => {
            ui.painter().line_segment([egui::pos2(c.x - s, c.y + 3.0), egui::pos2(c.x + s, c.y + 3.0)], stroke);
        }
    }
    resp
}

enum UpgradeAction {
    None,
    Search,
    /// the first searches, or one more
    Hunt { more: bool },
}

/// Searches that changing a slider or option must leave for the user.
const AUTO_SEARCH_RESERVE: usize = 3;

/// F7 starts the bargain finder by itself while at least this many searches are free.
const AUTO_HUNT_FROM: usize = 6;

const RATING_HELP: &str = "Geschätzt für deinen Charakter, zum Vergleichen von Items (nicht der Wert aus dem Spiel).\n\n\
    Gesamtschaden: DPS der Waffe (mit 20 % Qualität), Krit, Skill-Level deines Hauptskills, Elementarschaden, \
    Angriffstempo, zusätzlicher Schaden und leere Runen-Sockel.\n\
    Überleben: Leben, Energy Shield, Resistenzen (bis 75 %), Rüstung, Evasion, Block und Lauftempo.\n\n\
    Angenommen wird, dass du aus Passiven und anderem Gear schon 150 % erhöhten Schaden, 30 % Tempo und 100 % Krit-Chance hast.";

/// "+5", "-3", "0" (never "-0")
fn signed(v: f64) -> String {
    let v = v.round();
    if v == 0.0 { "0".into() } else { format!("{v:+.0}") }
}

fn parts_text(parts: &[(String, f64)]) -> String {
    let lines: Vec<String> = parts.iter().map(|(n, g)| format!("{n}: {g:+.1} %")).collect();
    if lines.is_empty() { "Nichts davon zählt für die Bewertung".into() } else { format!("So viel bringt jeder Wert für sich:\n{}", lines.join("\n")) }
}

const TRADE_CACHE_FOR: Duration = Duration::from_secs(180);

fn remember(cache: &mut Vec<(String, serde_json::Value, Instant, TradeResult)>, league: &str, query: &serde_json::Value, r: &TradeResult) {
    cache.retain(|c| c.2.elapsed() < TRADE_CACHE_FOR && !(c.0 == league && c.1 == *query));
    cache.push((league.into(), query.clone(), Instant::now(), r.clone()));
}

fn recall(cache: &[(String, serde_json::Value, Instant, TradeResult)], league: &str, query: &serde_json::Value) -> Option<TradeResult> {
    cache.iter().find(|c| c.0 == league && c.1 == *query && c.2.elapsed() < TRADE_CACHE_FOR).map(|c| c.3.clone())
}

fn secs_text(s: u64) -> String {
    if s < 60 { format!("{s} s") } else { format!("{}:{:02} min", s / 60, s % 60) }
}

/// "Noch 6 Suchen frei": how often the user may search before the trade site could lock us out.
fn trade_counter(ui: &mut egui::Ui) {
    let b = crate::ratelimit::budget();
    let (text, color) = match (b.locked, b.searches, b.next) {
        (Some(s), ..) => (format!("Trade-Seite hat dich gesperrt: noch {}", secs_text(s)), BAD),
        (_, 0, next) => (format!("Pause: in {} geht es weiter (schützt dich vor der Sperre)", secs_text(next.unwrap_or(1))), GOLD),
        (_, n, Some(next)) => (format!("Noch {n} {} frei, nächste in {}", if n == 1 { "Suche" } else { "Suchen" }, secs_text(next)), if n <= 3 { GOLD } else { TEXT_DIM }),
        (_, n, None) => (format!("Noch {n} {} frei", if n == 1 { "Suche" } else { "Suchen" }), if n <= 3 { GOLD } else { GOOD }),
    };
    ui.horizontal(|ui| {
        dot(ui, color, b.locked.is_none() && b.searches > 0);
        ui.label(RichText::new(text).color(color).small());
    })
    .response
    .on_hover_text(
        "So viele Suchen gehen gerade, bevor die Trade-Seite dich sperren könnte. Nach 10 Minuten ist eine Suche wieder frei.\n\
         Gezählt wird pro Internetanschluss: Suchen im Browser verbrauchen mit, die App sieht sie erst bei der nächsten eigenen Suche.\n\
         Dieselbe Suche innerhalb von 3 Minuten kostet nichts.",
    );
    if b.locked.is_some() || b.next.is_some() {
        ui.ctx().request_repaint_after(Duration::from_secs(1));
    } else {
        ui.ctx().request_repaint_after(Duration::from_secs(5));
    }
}

/// One offer of the bargain finder; true if clicked.
fn deal_row(ui: &mut egui::Ui, icons: &Icons, eco: Option<&EconomyData>, l: &trade::Listing, d: &deals::Deal, rater: &Rater, aim: Aim) -> bool {
    let det = &l.details;
    let parts = rater.parts(&d.gear, aim);
    let frame = egui::Frame::new()
        .fill(BG_RAISED)
        .stroke(Stroke::new(1.0_f32, if d.tip { GOLD } else { BORDER }))
        .corner_radius(5)
        .inner_margin(egui::Margin::symmetric(8, 5));
    let r = frame
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            // the whole row is the button
            ui.style_mut().interaction.selectable_labels = false;
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                price_label(ui, icons, eco, &fmt_amount(l.amount), &l.currency, 15.0, GOLD_BRIGHT);
                ui.add_space(6.0);
                ui.label(RichText::new(&det.base).color(TEXT));
                if d.tip {
                    ui.label(RichText::new("TIPP").color(GOLD_BRIGHT).small().strong());
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new(format!("{} %", signed(d.gain))).color(if d.gain >= 0.0 { GOOD } else { BAD }).size(16.0).strong());
                    if rater.by_dps() {
                        ui.label(theme::dim(format!("{:.0}", d.score.damage)));
                    }
                });
            });
            let mut facts = Vec::new();
            if rater.by_dps() {
                facts.push(format!("Anzeige {:.0} DPS", det.value("dps").unwrap_or(0.0)));
            } else if aim == Aim::Balanced {
                facts.push(format!("Schaden {} %, Überleben {} %", signed(d.damage), signed(d.survival)));
            }
            let shown = if rater.by_dps() { 2 } else { 3 };
            // crit chance is on every weapon, only worth a word in the tooltip
            facts.extend(parts.iter().filter(|(n, g)| *g >= 1.0 && !n.ends_with("Krit-Chance")).take(shown).map(|(n, g)| format!("{n} ({g:+.0} %)")));
            if let Some(b) = d.below {
                facts.push(format!("{b:.0} % billiger als ähnlich gute"));
            }
            ui.add(egui::Label::new(theme::dim(facts.join("  ·  ")).small()).wrap());
        })
        .response
        .interact(Sense::click());
    let listed = format!("Gelistet vor {}{}", l.indexed, if l.online { ", Verkäufer online" } else { "" });
    r.on_hover_text(format!("{}\n\n{}\n\n{listed}", listing_tip(det), parts_text(&parts))).clicked()
}

#[derive(Clone, Copy, PartialEq)]
enum FieldFocus {
    Same,
    Gained,
    Lost,
}

impl FieldFocus {
    /// Moving from one field to another counts as still typing.
    fn note(&mut self, r: &egui::Response) {
        if r.clicked() || r.gained_focus() {
            *self = Self::Gained;
        } else if r.lost_focus() && *self == Self::Same {
            *self = Self::Lost;
        }
    }
}

/// Editable minimum ("ab 291.9"): drag, or click and type. Some = changed by the user.
fn min_field(ui: &mut egui::Ui, value: f64, decimals: usize, focus: &mut FieldFocus) -> Option<f64> {
    let mut v = value;
    let step = 10f64.powi(-(decimals as i32));
    let r = ui
        .add_sized([76.0, 24.0], egui::DragValue::new(&mut v).prefix("ab ").range(0.0..=f64::MAX).speed((value * 0.005).max(step * 0.1)).max_decimals(decimals))
        .on_hover_text("Mindestwert: ziehen oder anklicken und tippen. Darf auch schlechter sein als jetzt.");
    focus.note(&r);
    (r.changed() && v != value).then_some(v)
}

/// Level / Str / Dex / Int boxes.
fn character_fields(ui: &mut egui::Ui, c: &mut crate::settings::Character, focus: &mut FieldFocus) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        for (label, v, max) in [("Level", &mut c.level, 100), ("Str", &mut c.strength, 2000), ("Dex", &mut c.dexterity, 2000), ("Int", &mut c.intelligence, 2000)] {
            ui.label(theme::dim(label));
            let r = ui.add_sized([50.0, 24.0], egui::DragValue::new(v).range(0..=max).speed(0.3));
            focus.note(&r);
            ui.add_space(2.0);
        }
    });
}

/// Listing status of both trade searches; true if the user picked another one.
fn status_combo(ui: &mut egui::Ui, status: &mut &'static str) -> bool {
    let mut changed = false;
    egui::ComboBox::from_id_salt("trade_status")
        .selected_text(trade::STATUS_OPTIONS.iter().find(|o| o.0 == *status).map_or("", |o| o.1))
        .width(104.0)
        .show_ui(ui, |ui| {
            for (k, l) in trade::STATUS_OPTIONS {
                if ui.selectable_label(*status == *k, *l).clicked() && *status != *k {
                    *status = k;
                    changed = true;
                }
            }
        });
    changed
}

fn goal_short(key: &str) -> &'static str {
    match key {
        "dps" => "DPS",
        "pdps" => "PHYS. DPS",
        "edps" => "ELE. DPS",
        "aps" => "APS",
        "crit" => "KRIT",
        "ar" => "ARMOUR",
        "ev" => "EVASION",
        "es" => "ES",
        "ward" => "WARD",
        "block" => "BLOCK",
        _ => "SPIRIT",
    }
}

fn fmt_goal(key: &str, v: f64) -> String {
    match key {
        "aps" => format!("{v:.2}"),
        "crit" => format!("{v:.2} %"),
        "dps" | "pdps" | "edps" => format!("{v:.1}"),
        _ => format!("{v:.0}"),
    }
}

/// Tooltip of a listing: name, requirements and mods.
fn listing_tip(d: &trade::ListingDetails) -> String {
    let mut out = if d.name.is_empty() { d.base.clone() } else { format!("{}\n{}", d.name, d.base) };
    let mut req: Vec<String> = d.level.map(|l| format!("Level {l}")).into_iter().collect();
    req.extend(["Str", "Dex", "Int"].iter().zip(d.attrs).filter(|(_, v)| *v > 0).map(|(n, v)| format!("{v} {n}")));
    if !req.is_empty() {
        out += &format!("\nBenötigt: {}", req.join(", "));
    }
    if d.corrupted {
        out += "\nCorrupted";
    }
    if !d.mods.is_empty() {
        out += &format!("\n\n{}", d.mods.join("\n"));
    }
    out
}

/// One trade filter row: [x] Tag | text + margin slider | min | max | tier.
/// Clicking the tag or the text toggles the filter.
#[allow(clippy::too_many_arguments)]
fn filter_row(
    ui: &mut egui::Ui,
    stripe: bool,
    enabled: &mut bool,
    tag: &str,
    tag_col: Color32,
    text: &str,
    text_col: Color32,
    hover: &str,
    value: Option<f64>,
    margin: &mut f32,
    min: &mut Option<f64>,
    max: &mut Option<f64>,
    tier: Option<u32>,
) {
    let fill = if *enabled {
        Color32::from_rgba_unmultiplied(200, 168, 105, 14)
    } else if stripe {
        Color32::from_rgba_unmultiplied(255, 255, 255, 5)
    } else {
        Color32::TRANSPARENT
    };
    egui::Frame::new().fill(fill).corner_radius(4.0).inner_margin(egui::Margin::symmetric(4, 2)).show(ui, |ui| {
        let right = 52.0 + 44.0 + 26.0 + 5.0 * 5.0;
        let left = 18.0 + 42.0;
        let mid_w = (ui.available_width() - right - left).max(80.0);
        // row height known up front so everything can be centered vertically
        let text_h = ui.fonts(|f| f.layout(text.to_string(), egui::FontId::proportional(12.0), TEXT, mid_w).size().y);
        let row_h = (text_h + if value.is_some() { 13.0 } else { 0.0 }).max(24.0);
        ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), row_h), Layout::left_to_right(Align::Center), |ui| {
            ui.set_height(row_h);
            ui.spacing_mut().item_spacing.x = 5.0;
            ui.spacing_mut().interact_size.y = 18.0;
            ui.checkbox(enabled, "");
            let tag_resp = ui.add_sized([42.0, 18.0], egui::Label::new(RichText::new(tag).color(tag_col).size(10.5)).sense(Sense::click()));
            let mut toggled = tag_resp.clicked();
            ui.allocate_ui_with_layout(egui::vec2(mid_w, row_h), Layout::top_down(Align::Min), |ui| {
                ui.set_width(mid_w);
                ui.spacing_mut().item_spacing.y = 1.0;
                let content_h = text_h + if value.is_some() { 13.0 } else { 0.0 };
                ui.add_space(((row_h - content_h) / 2.0).max(0.0));
                let col = if *enabled { text_col } else { TEXT_DIM };
                let l = ui.add(egui::Label::new(RichText::new(text).color(col).size(12.0)).wrap().sense(Sense::click())).on_hover_text(hover);
                toggled |= l.clicked();
                if let Some(v) = value {
                    ui.spacing_mut().interact_size.y = 10.0;
                    ui.horizontal(|ui| {
                        let mut pct = *margin * 100.0;
                        if mini_slider(ui, &mut pct, 50.0, 100.0, (mid_w - 36.0).clamp(50.0, 110.0), *enabled) {
                            *margin = pct / 100.0;
                            *min = Some(trade::margin_min(v, *margin));
                        }
                        ui.label(RichText::new(format!("{pct:.0}%")).color(TEXT_DIM).size(9.5));
                    });
                }
            });            if toggled {
                *enabled = !*enabled;
            }
            ui.add_enabled_ui(*enabled, |ui| {
                let mut lo = min.unwrap_or(0.0);
                if ui.add_sized([52.0, 22.0], egui::DragValue::new(&mut lo).speed(0.5).max_decimals(2)).on_hover_text("Minimum").changed() {
                    *min = Some(lo);
                }
                let mut hi = max.unwrap_or(0.0);
                let r = ui.add_sized(
                    [44.0, 22.0],
                    egui::DragValue::new(&mut hi)
                        .speed(0.5)
                        .max_decimals(2)
                        .custom_formatter(|v, _| if v <= 0.0 { String::new() } else { format!("{v}") }),
                );
                if r.on_hover_text("Maximum (leer = keins)").changed() {
                    *max = (hi > 0.0).then_some(hi);
                }
            });
            tier_box(ui, tier);
        });
    });
}

/// Renders the markdown of a release (CHANGELOG.md section): headings, bullets, **bold** markers removed.
fn release_notes(ui: &mut egui::Ui, md: &str) {
    ui.spacing_mut().item_spacing.y = 2.0;
    for line in md.lines() {
        let l = line.trim_end();
        let plain = l.replace("**", "").replace('`', "");
        if let Some(h) = plain.strip_prefix("### ").or_else(|| plain.strip_prefix("## ")) {
            ui.add_space(4.0);
            ui.label(RichText::new(h).color(GOLD).strong());
        } else if let Some(item) = plain.trim_start().strip_prefix("- ").or_else(|| plain.trim_start().strip_prefix("* ")) {
            ui.horizontal_wrapped(|ui| {
                ui.add_space(if plain.starts_with(' ') { 14.0 } else { 2.0 });
                dot(ui, GOLD, true);
                ui.add(egui::Label::new(RichText::new(item).color(TEXT).size(12.5)).wrap());
            });
        } else if plain.trim().is_empty() {
            ui.add_space(2.0);
        } else {
            ui.add(egui::Label::new(RichText::new(plain).color(TEXT).size(12.5)).wrap());
        }
    }
}

/// Thin slider (rail + small knob) used for the price margin; returns true when changed.
fn mini_slider(ui: &mut egui::Ui, value: &mut f32, lo: f32, hi: f32, width: f32, enabled: bool) -> bool {
    let sense = if enabled { Sense::click_and_drag() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, 10.0), sense);
    let mut changed = false;
    if enabled {
        if let Some(pos) = resp.interact_pointer_pos() {
            let t = ((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
            let v = (lo + t * (hi - lo)).round();
            if v != *value {
                *value = v;
                changed = true;
            }
        }
    }
    let t = ((*value - lo) / (hi - lo)).clamp(0.0, 1.0);
    let x = rect.left() + t * rect.width();
    let rail = egui::Rect::from_min_max(egui::pos2(rect.left(), rect.center().y - 1.5), egui::pos2(rect.right(), rect.center().y + 1.5));
    let p = ui.painter();
    p.rect_filled(rail, 1.5, BORDER);
    let (fill, knob) = if enabled { (GOLD, GOLD_BRIGHT) } else { (BORDER_BRIGHT, TEXT_DIM) };
    p.rect_filled(egui::Rect::from_min_max(rail.min, egui::pos2(x, rail.max.y)), 1.5, fill);
    p.circle_filled(egui::pos2(x, rect.center().y), if resp.hovered() || resp.dragged() { 5.0 } else { 4.0 }, knob);
    changed
}

/// Column legend above the filter rows; positions match `filter_row` (frame margin 4, boxes 52/44/26, gap 5).
fn filter_header(ui: &mut egui::Ui, on: usize, total: usize) {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 16.0), Sense::hover());
    let p = ui.painter();
    let font = egui::FontId::proportional(10.0);
    let y = rect.center().y;
    let right = rect.right() - 4.0;
    let tier_c = right - 13.0;
    let max_c = right - 26.0 - 5.0 - 22.0;
    let min_c = right - 26.0 - 5.0 - 44.0 - 5.0 - 26.0;
    p.text(
        egui::pos2(rect.left() + 4.0, y),
        egui::Align2::LEFT_CENTER,
        format!("FILTER  {on}/{total} aktiv · Zeile anklicken = an/aus"),
        font.clone(),
        TEXT_DIM,
    );
    for (x, t) in [(min_c, "MIN"), (max_c, "MAX"), (tier_c, "TIER")] {
        p.text(egui::pos2(x, y), egui::Align2::CENTER_CENTER, t, font.clone(), GOLD);
    }
    resp.on_hover_text(
        "MIN – gesuchter Mindestwert. Startwert = Wert deines Items × Marge (Regler unter dem Text).\n\
         MAX – Höchstwert; leer = keine Obergrenze.\n\
         TIER – Mod-Tier laut Spiel (1 = bester Wurf, gold = T1, grün = T2);\n\
         leer bei Basiswerten und Unique-Mods, die haben keine Tiers.\n\
         Werte lassen sich per Ziehen oder Doppelklick + Eintippen ändern.",
    );
}

fn tier_box(ui: &mut egui::Ui, tier: Option<u32>) {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(26.0, 22.0), Sense::hover());
    let p = ui.painter();
    p.rect_stroke(rect, 3.0, Stroke::new(1.0_f32, BORDER), egui::StrokeKind::Inside);
    if let Some(t) = tier {
        let col = match t {
            1 => GOLD_BRIGHT,
            2 => GOOD,
            _ => TEXT,
        };
        p.text(rect.center(), egui::Align2::CENTER_CENTER, t.to_string(), egui::FontId::proportional(12.0), col);
        resp.on_hover_text(format!("Tier {t} (1 = bester)"));
    }
}

/// Small painted right arrow (the default font has no arrow glyph).
fn arrow(ui: &mut egui::Ui, size: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), Sense::hover());
    let c = rect.center();
    let h = size * 0.32;
    let st = Stroke::new(1.6_f32, color);
    let p = ui.painter();
    p.line_segment([egui::pos2(c.x - h, c.y), egui::pos2(c.x + h, c.y)], st);
    p.line_segment([egui::pos2(c.x + h * 0.2, c.y - h * 0.7), egui::pos2(c.x + h, c.y)], st);
    p.line_segment([egui::pos2(c.x + h * 0.2, c.y + h * 0.7), egui::pos2(c.x + h, c.y)], st);
}

/// Lays out a row horizontally centered (width measured on the previous frame).
fn centered_row(ui: &mut egui::Ui, salt: &str, add: impl FnOnce(&mut egui::Ui)) {
    let id = ui.id().with(salt);
    let last: f32 = ui.ctx().data(|d| d.get_temp(id)).unwrap_or(0.0);
    let avail = ui.available_width();
    ui.horizontal(|ui| {
        ui.add_space(((avail - last) / 2.0).max(0.0));
        let start = ui.cursor().min.x;
        add(ui);
        let used = ui.min_rect().right() - start;
        if (used - last).abs() > 0.5 {
            ui.ctx().data_mut(|d| d.insert_temp(id, used));
            ui.ctx().request_repaint();
        }
    });
}

/// "≈ 1.0 Orb of Alchemy" etc. – the same price in the usual trade currencies.
fn price_equivalents(e: &EconomyData, div: f64) -> String {
    let mut lines = vec!["Entspricht ungefähr:".to_string()];
    for name in ["Divine Orb", "Exalted Orb", "Chaos Orb", "Orb of Alchemy", "Regal Orb"] {
        if let Some(p) = e.find(name).filter(|p| p.div > 0.0) {
            let n = div / p.div;
            if (0.05..10000.0).contains(&n) {
                lines.push(format!("{} × {name}", fmt_amount((n * 100.0).round() / 100.0)));
            }
        }
    }
    lines.join("\n")
}

/// Divine value -> shown amount + trade currency id (exalted below 1 div).
fn price_parts(div: f64, ex_per_div: f64) -> (String, &'static str) {
    if div >= 1.0 {
        (if div >= 100.0 { format!("{div:.0}") } else { format!("{div:.1}") }, "divine")
    } else {
        let ex = div * ex_per_div.max(1.0);
        let s = if ex >= 10.0 {
            format!("{ex:.0}")
        } else if ex >= 0.1 {
            format!("{ex:.1}")
        } else {
            format!("{ex:.2}")
        };
        (s, "exalted")
    }
}

fn currency_icon_or_text(ui: &mut egui::Ui, icons: &crate::icons::Icons, eco: Option<&EconomyData>, cur: &str, size: f32) {
    match eco.and_then(|e| e.find(trade::currency_name(cur)?)).map(|p| p.icon.clone()).filter(|s| !s.is_empty()) {
        Some(u) => icons.show(ui, &u, size),
        None => {
            ui.label(RichText::new(trade::currency_label(cur)).color(TEXT_DIM).size(size * 0.6));
        }
    }
}

/// "13.9 [exalted icon]"
fn price_label(ui: &mut egui::Ui, icons: &crate::icons::Icons, eco: Option<&EconomyData>, amount: &str, cur: &str, size: f32, color: Color32) {
    ui.label(RichText::new(amount).color(color).size(size).strong());
    currency_icon_or_text(ui, icons, eco, cur, size * 1.1);
}
/// Filter row for the item type: always active, the checkbox means "exact base instead of category".
fn type_row(ui: &mut egui::Ui, stripe: bool, exact: &mut bool, text: &str, hover: &str) {
    let h = 24.0;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), h), Sense::click());
    if stripe {
        ui.painter().rect_filled(rect, 3.0, Color32::from_rgba_unmultiplied(255, 255, 255, 6));
    }
    let resp = resp.on_hover_text(hover);
    if resp.clicked() {
        *exact = !*exact;
    }
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(egui::vec2(4.0, 0.0))).layout(Layout::left_to_right(Align::Center)));
    let mut on = true;
    child.add_enabled(false, egui::Checkbox::without_text(&mut on));
    let tag_w = 52.0;
    let (tr, _) = child.allocate_exact_size(egui::vec2(tag_w, h), Sense::hover());
    child.painter().text(tr.left_center(), egui::Align2::LEFT_CENTER, "Typ", egui::FontId::proportional(11.0), TEXT_DIM);
    child.label(RichText::new(text).color(if *exact { TEXT } else { GOLD_BRIGHT }));
    child.with_layout(Layout::right_to_left(Align::Center), |ui| {
        let label = if *exact { "nur diese Basis" } else { "alle Basen" };
        ui.label(RichText::new(label).color(TEXT_DIM).small());
    });
}

fn mod_kind_label(kind: item::ModKind, affix: Option<&'static str>, unique: bool) -> (&'static str, Color32) {
    use item::ModKind::*;
    match kind {
        Explicit if !unique && affix.is_some() => (affix.unwrap(), if affix == Some("Prefix") { Color32::from_rgb(140, 170, 255) } else { Color32::from_rgb(150, 210, 160) }),
        Implicit => ("Implicit", TEXT_DIM),
        Rune => ("Rune", Color32::from_rgb(200, 120, 200)),
        Enchant => ("Enchant", Color32::from_rgb(180, 180, 255)),
        Desecrated => ("Desecr.", DESECRATED),
        Fractured => ("Fractured", Color32::from_rgb(200, 170, 110)),
        Crafted => ("Crafted", Color32::from_rgb(180, 220, 255)),
        Explicit if unique => ("Unique", UNIQUE),
        Explicit => ("Mod", TEXT_DIM),
    }
}

/// Small 7-day trend line.
fn sparkline(ui: &mut egui::Ui, data: &[f64], size: egui::Vec2) {
    sparkline_colored(ui, data, size, GOLD);
}

fn sparkline_colored(ui: &mut egui::Ui, data: &[f64], size: egui::Vec2, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let lo = data.iter().cloned().fold(f64::MAX, f64::min);
    let hi = data.iter().cloned().fold(f64::MIN, f64::max);
    let span = (hi - lo).max(1e-6);
    let n = (data.len() - 1).max(1) as f32;
    let pts: Vec<egui::Pos2> = data
        .iter()
        .enumerate()
        .map(|(i, v)| {
            egui::pos2(
                rect.left() + i as f32 / n * rect.width(),
                rect.bottom() - 3.0 - ((v - lo) / span) as f32 * (rect.height() - 6.0),
            )
        })
        .collect();
    ui.painter().add(egui::Shape::line(pts, Stroke::new(2.0_f32, color)));
}

fn fmt_amount(v: f64) -> String {
    if (v - v.round()).abs() < 1e-6 {
        format!("{v:.0}")
    } else {
        format!("{v:.2}").trim_end_matches('0').to_string()
    }
}
