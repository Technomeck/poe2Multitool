//! Background "controller": receives hotkey actions, does the blocking work (copying the item,
//! screen capture, OCR, network) off the UI thread and tells the UI what to show.

use crate::economy::Economy;
use crate::gamedata::{self, RevealMod};
use crate::hotkeys::{self, Action};
use crate::item::{self, Item};
use crate::settings::Settings;
use crate::trade::{self, StatFilter};
use crate::updater::UpdateInfo;
use crate::win::{self, Hwnd, Rect};
use crate::{capture, ocr};
use eframe::egui;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex, RwLock};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Dashboard,
    PriceCheck,
    Ritual,
    Reveal,
    Runes,
    Essences,
    Expedition,
    Instill,
}

impl View {
    /// Overlay/window size in points (scaled by DPI and the user's overlay scale).
    pub fn size(self) -> (f32, f32) {
        match self {
            View::Dashboard => (1100.0, 720.0),
            View::PriceCheck => (470.0, 760.0),
            View::Ritual => (440.0, 620.0),
            View::Reveal => (460.0, 380.0),
            View::Runes => (440.0, 620.0),
            View::Essences => (440.0, 620.0),
            View::Expedition => (480.0, 720.0),
            View::Instill => (520.0, 620.0),
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            View::Dashboard => "Übersicht",
            View::PriceCheck => "Preis-Check",
            View::Ritual => "Ritual-Belohnungen",
            View::Reveal => "Verborgene Mods",
            View::Runes => "Runen-Belohnungen",
            View::Essences => "Stash-Ninja",
            View::Expedition => "Inseln & Sagas",
            View::Instill => "Amulett-Instilling",
        }
    }
}

#[derive(Clone, Debug)]
pub struct RevealHit {
    pub ocr: String,
    pub matched: Option<RevealMod>,
}

pub enum Msg {
    SetView(View),
    PriceItem { id: u64, item: Box<Item> },
    PriceFilters { id: u64, filters: Vec<StatFilter> },
    Reveal(Result<Vec<RevealHit>, String>),
    RitualProgress(usize, usize),
    /// rune scan + the screen rectangle of the badge strip window
    Runes(Result<crate::runes::RuneScan, String>, Rect),
    /// trade-site price of a gem reward of rune scan `scan`
    RuneGemPrice { scan: u64, gem: crate::runes::GemReward, price: Result<Option<f64>, String> },
    /// the price of a gem was looked up from the list of rewards
    GemLookedUp(Result<(), String>),
    /// essence tab scan + the screen rectangle of the badge window
    Essences(Result<crate::stash::StashScan, String>, Rect),
    Expedition(Result<crate::expedition::Scan, String>),
    Ritual(Result<crate::ritual::ScanResult, String>),

    #[allow(dead_code)] // status text for the Ritual/Rune screen scans
    ScanNote(View, String),
    TradeDone { req: u64, result: Result<trade::TradeResult, String> },
    Leagues(Vec<String>),
    Update(Result<Option<UpdateInfo>, String>),
    UpdateFailed(String),
    Quit,
    Repaint,
}

pub struct Shared {
    pub hwnd: Hwnd,
    pub settings: RwLock<Settings>,
    pub economy: Arc<Economy>,
    /// (current view, window visible)
    pub view: Mutex<(View, bool)>,
    tx: Sender<Msg>,
    pub ctx: egui::Context,
    check_id: Mutex<u64>,
    /// window rectangles the user moved/resized, per view (windows.json)
    rects: Mutex<std::collections::HashMap<String, Rect>>,
}

fn rects_path() -> std::path::PathBuf {
    crate::settings::data_dir().join("windows.json")
}

fn load_rects() -> std::collections::HashMap<String, Rect> {
    let Ok(text) = std::fs::read_to_string(rects_path()) else { return Default::default() };
    let raw: std::collections::HashMap<String, [i32; 4]> = serde_json::from_str(&text).unwrap_or_default();
    raw.into_iter().map(|(k, [x, y, w, h])| (k, Rect { x, y, w, h })).collect()
}

impl Shared {
    pub fn new(hwnd: Hwnd, settings: Settings, economy: Arc<Economy>, tx: Sender<Msg>, ctx: egui::Context) -> Self {
        Self {
            hwnd,
            settings: RwLock::new(settings),
            economy,
            view: Mutex::new((View::Dashboard, true)),
            tx,
            ctx,
            check_id: Mutex::new(0),
            rects: Mutex::new(load_rects()),
        }
    }

    /// Remembers where the user put the window for `view` (used on every later show).
    pub fn remember_rect(&self, view: View, r: Rect) {
        if matches!(view, View::Runes | View::Essences) || r.w < 100 || r.h < 100 {
            return;
        }
        let mut map = self.rects.lock().unwrap();
        map.insert(format!("{view:?}"), r);
        let raw: std::collections::HashMap<&String, [i32; 4]> = map.iter().map(|(k, r)| (k, [r.x, r.y, r.w, r.h])).collect();
        if let Ok(json) = serde_json::to_string_pretty(&raw) {
            let _ = std::fs::write(rects_path(), json);
        }
    }

    pub fn forget_rects(&self) {
        self.rects.lock().unwrap().clear();
        let _ = std::fs::remove_file(rects_path());
    }

    pub fn has_custom_rects(&self) -> bool {
        !self.rects.lock().unwrap().is_empty()
    }

    pub fn send(&self, m: Msg) {
        let _ = self.tx.send(m);
        self.ctx.request_repaint();
    }

    pub fn settings(&self) -> Settings {
        self.settings.read().unwrap().clone()
    }

    /// Positions + shows the window for `view`. Works while the window is hidden (no UI frame needed).
    pub fn show(&self, view: View, anchor: Option<(i32, i32)>) {
        self.show_placed(view, anchor, None);
    }

    /// Like `show`, but `top_left` (screen pixels) overrides the automatic position.
    pub fn show_placed(&self, view: View, anchor: Option<(i32, i32)>, top_left: Option<(i32, i32)>) {
        // the main window keeps its size whatever the font size; overlays have to fit their content
        let user_scale = if view == View::Dashboard { 1.0 } else { self.settings.read().unwrap().overlay_scale.clamp(0.6, 2.0) };
        let game = win::game_window().and_then(win::client_rect);
        let (ax, ay) = anchor.or(game.map(|g| g.center())).unwrap_or_else(win::cursor_pos);
        let (mon, dpi) = win::monitor_at(ax, ay);
        let s = dpi * user_scale;
        let (wp, hp) = view.size();
        let w = ((wp * s) as i32).min(mon.w);
        let mut h = ((hp * s) as i32).min(mon.h);
        // the price check is docked at full game height next to the inventory/stash panel
        if let (View::PriceCheck, Some(g)) = (view, game) {
            if g.h > 0 {
                h = g.h.min(mon.h);
            }
        }
        let area = if view == View::Dashboard { mon } else { game.filter(|g| g.w > 0).unwrap_or(mon) };
        let (mut x, mut y) = match view {
            View::Dashboard => (mon.x + (mon.w - w) / 2, mon.y + (mon.h - h) / 2),
            View::PriceCheck => match game.filter(|g| g.h > 0) {
                Some(g) => {
                    // PoE2 side panels (inventory right, stash left) are ~0.614 x game height wide
                    let panel = (g.h as f32 * 0.614) as i32;
                    let x = if ax > g.x + g.w / 2 { g.x + g.w - panel - w } else { g.x + panel };
                    (x, g.y)
                }
                None => {
                    let x = if ax > area.x + area.w / 2 { ax - w - 32 } else { ax + 32 };
                    (x, ay - h / 3)
                }
            },
            // left side of the game, vertically centred: keeps the game's own panels visible
            _ => (area.x + (area.w as f32 * 0.02) as i32, area.y + (area.h - h) / 2),
        };
        let (mut w, mut h) = (w, h);
        if let Some((tx, ty)) = top_left {
            x = tx;
            y = ty;
        } else if let Some(r) = self.rects.lock().unwrap().get(&format!("{view:?}")).copied() {
            // the user moved/resized this window before: keep it there (on the monitor it is on)
            let (m, _) = win::monitor_at(r.x + r.w / 2, r.y + r.h / 2);
            w = r.w.min(m.w);
            h = r.h.min(m.h);
            x = r.x.clamp(m.x, m.x + m.w - w);
            y = r.y.clamp(m.y, m.y + m.h - h);
            self.show_rect(view, Rect { x, y, w, h });
            return;
        }
        x = x.clamp(mon.x, mon.x + mon.w - w);
        y = y.clamp(mon.y, mon.y + mon.h - h);
        self.show_rect(view, Rect { x, y, w, h });
    }

    /// Shows the window for `view` at an exact screen rectangle (physical pixels).
    pub fn show_rect(&self, view: View, Rect { x, y, w, h }: Rect) {
        // hold the lock for the whole switch so two threads (hotkey, tray, 2nd start) can't interleave
        let mut cur = self.view.lock().unwrap();
        *cur = (view, true);
        self.send(Msg::SetView(view));
        win::set_click_through(self.hwnd, false);
        win::show_at(self.hwnd, Rect { x, y, w, h }, view != View::Dashboard);
        hotkeys::set_overlay_open(view != View::Dashboard);
        drop(cur);
    }

    pub fn hide(&self) {
        let mut v = self.view.lock().unwrap();
        v.1 = false;
        win::hide(self.hwnd);
        hotkeys::set_overlay_open(false);
    }

    fn current(&self) -> (View, bool) {
        *self.view.lock().unwrap()
    }

    fn next_check_id(&self) -> u64 {
        let mut id = self.check_id.lock().unwrap();
        *id += 1;
        *id
    }
}

pub fn spawn(shared: Arc<Shared>, rx: Receiver<Action>) {
    std::thread::Builder::new()
        .name("controller".into())
        .spawn(move || {
            while let Ok(action) = rx.recv() {
                log::debug!("action {action:?}");
                handle(&shared, action);
            }
        })
        .expect("controller thread");
}

fn handle(sh: &Arc<Shared>, action: Action) {
    let (view, visible) = sh.current();
    match action {
        Action::CloseOverlay => {
            if visible && view != View::Dashboard {
                sh.hide();
            }
        }
        Action::Dashboard => {
            if visible && view == View::Dashboard {
                sh.hide();
            } else {
                sh.show(View::Dashboard, None);
            }
        }
        Action::PriceCheck => price_check(sh),
        Action::Instilling => toggle(sh, View::Instill),
        Action::RitualLoot => ritual_scan(sh),
        Action::RuneRewards => rune_scan(sh),
        Action::Essences => essence_scan(sh),
        Action::Expedition => expedition_scan(sh),
        Action::RevealMods => reveal_scan(sh),
    }
}

/// Same hotkey again closes the overlay.
fn toggle(sh: &Shared, v: View) {
    let (view, visible) = sh.current();
    if visible && view == v {
        sh.hide();
    } else {
        sh.show(v, None);
    }
}

fn price_check(sh: &Arc<Shared>) {
    let adv = sh.settings.read().unwrap().advanced_copy;
    let text = win::copy_item_text(adv).or_else(|| if adv { win::copy_item_text(false) } else { None });
    let Some(text) = text else {
        log::debug!("price check: nothing copied");
        return; // silent: cursor was not over an item
    };
    log::debug!("clipboard item text:\n{text}");
    let Some(it) = item::parse(&text) else {
        log::debug!("price check: not an item");
        return;
    };
    start_price_check(sh, it, Some(win::cursor_pos()));
}

/// Shared by the hotkey and the dashboard's "paste item text" test field.
pub fn start_price_check(sh: &Arc<Shared>, it: Item, anchor: Option<(i32, i32)>) {
    let id = sh.next_check_id();
    let needs_trade = !it.is_stackable();
    sh.send(Msg::PriceItem { id, item: Box::new(it.clone()) });
    if anchor.is_some() {
        sh.show(View::PriceCheck, anchor);
    }
    if needs_trade {
        let sh = sh.clone();
        std::thread::spawn(move || {
            let filters = trade::build_filters(&it, trade::DEFAULT_MARGIN);
            sh.send(Msg::PriceFilters { id, filters });
        });
    }
}

/// F5: scan the Favours window (F5 again = rescan, Esc closes).
fn ritual_scan(sh: &Arc<Shared>) {
    let (view, visible) = sh.current();
    if visible && view != View::Dashboard {
        win::hide(sh.hwnd);
        std::thread::sleep(std::time::Duration::from_millis(80));
    }
    let Some(game) = win::game_window().and_then(win::client_rect).filter(|r| r.w > 0 && r.h > 0) else {
        sh.send(Msg::Ritual(Err("Path of Exile 2 wurde nicht gefunden".into())));
        sh.show(View::Ritual, None);
        return;
    };
    // capture first, before any overlay of ours is visible
    let img = match capture_game(sh, "ritual") {
        Ok(i) => i,
        Err(e) => {
            sh.send(Msg::Ritual(Err(e)));
            sh.show(View::Ritual, None);
            return;
        }
    };
    let Some(eco) = sh.economy.get() else {
        sh.send(Msg::Ritual(Err("Preisdaten werden noch geladen – gleich nochmal F5 drücken".into())));
        sh.show(View::Ritual, None);
        return;
    };
    // default spot: right of where the Favours window usually is
    let s = game.h as f32 / 1080.0;
    let mut place = (game.x + (950.0 * s) as i32, game.y + (150.0 * s) as i32);
    if !crate::ritual::is_db_ready() {
        sh.send(Msg::RitualProgress(0, 0));
        sh.show_placed(View::Ritual, None, Some(place));
    }
    let res = crate::ritual::icon_db(&eco, |d, t| sh.send(Msg::RitualProgress(d, t)))
        .and_then(|db| crate::ritual::scan(&img, (game.x, game.y), &db));
    if let Ok(r) = &res {
        place = (r.grid.x + r.grid.w + (22.0 * s) as i32, r.grid.y - (110.0 * s) as i32);
        log::info!("ritual scan: {} items, title found: {}, grid {:?}", r.detections.len(), r.found_title, r.grid);
        for d in &r.detections {
            let top: Vec<String> = d.matches.iter().map(|(c, s)| format!("{} {s:.0}%", c.name)).collect();
            log::info!("  cell ({},{}) {}x{}: {}", d.col, d.row, d.w, d.h, top.join(" | "));
        }
    }
    sh.send(Msg::Ritual(res));
    sh.show_placed(View::Ritual, None, Some(place));
}

/// The game panels with price badges: x, y, w, h on a 1920x1080 screen (left side, scales with the height).
const RUNE_PANEL: [f32; 4] = [25.0, 95.0, 520.0, 610.0];
const ESSENCE_PANEL: [f32; 4] = [40.0, 140.0, 585.0, 610.0];
/// The stash with the names of its tabs.
const STASH: [f32; 4] = [0.0, 85.0, 660.0, 690.0];
/// The inventory with the equipment above it; x counts from the right edge.
const INVENTORY_PANEL: [f32; 4] = [650.0, 100.0, 635.0, 760.0];
/// Real captures: 44 % and more with completely different items, at most 5 % when it is closed.
const MIN_LEFT_INVENTORY: f32 = 0.1;

/// A game panel with badges that is being watched.
struct Watched {
    area: Rect,
    panel: crate::watch::Panel,
    /// open while at least this share of it is unchanged
    min_left: f32,
    /// the items below the badges, and where to look for them
    items: Option<(crate::watch::Items, Rect)>,
    /// name of the stash tab
    tab: Option<String>,
}

/// Removes the badges as soon as their game panel is closed (or covered completely). If the list in the
/// rune panel changes (scrolled, rune chosen), its rewards are read again.
fn watch_panel(sh: &Arc<Shared>, view: View, game: Rect, img: &capture::Image, stash: Option<&crate::stash::StashScan>) {
    use std::sync::atomic::{AtomicU64, Ordering};
    static LATEST: AtomicU64 = AtomicU64::new(0);
    let id = LATEST.fetch_add(1, Ordering::Relaxed) + 1;
    let s = game.h as f32 / 1080.0;
    let place = |p: [f32; 4]| {
        let [x, y, w, h] = p.map(|v| (v * s) as i32);
        Rect { x: game.x + x, y: game.y + y, w, h }
    };
    let crop = |r: Rect| img.crop((r.x - game.x) as u32, (r.y - game.y) as u32, r.w as u32, r.h as u32);
    let watched = |area: Rect, whole: Rect, cells: &[crate::stash::StashCell], tab: Option<String>| {
        let cells: Vec<(i32, i32)> = cells.iter().map(|c| (c.x - whole.x, c.y - whole.y)).collect();
        let items = (!cells.is_empty()).then(|| (crate::watch::Items::new(crop(whole), &cells, s), whole));
        Watched { area, panel: crate::watch::Panel::new(crop(area)), min_left: crate::watch::MIN_LEFT, items, tab }
    };
    let mut panels = Vec::new();
    match stash {
        Some(scan) => {
            if !scan.cells.is_empty() {
                panels.push(watched(place(ESSENCE_PANEL), place(STASH), &scan.cells, scan.tab.clone()));
            }
            if !scan.inventory.is_empty() {
                let [right, y, w, h] = INVENTORY_PANEL;
                let area = place([game.w as f32 / s - right, y, w, h]);
                panels.push(Watched { min_left: MIN_LEFT_INVENTORY, ..watched(area, area, &scan.inventory, None) });
            }
        }
        None => panels.push(watched(place(RUNE_PANEL), place(RUNE_PANEL), &[], None)),
    }
    let sh = sh.clone();
    std::thread::spawn(move || {
        let (mut read, mut before) = (None, None::<crate::watch::Panel>);
        let mut misses = 0;
        let (mut other, mut round) = (0, 0u32);
        loop {
            std::thread::sleep(std::time::Duration::from_millis(150));
            if LATEST.load(Ordering::Relaxed) != id || sh.current() != (view, true) {
                return;
            }
            // another program in front says nothing about the panel
            if !win::foreground_is_game_or_own() {
                continue;
            }
            let Ok(now) = panels.iter().map(|p| capture::capture(p.area)).collect::<Result<Vec<_>, _>>() else { continue };
            if panels.iter().zip(&now).any(|(p, now)| p.panel.left(now) < p.min_left) {
                misses += 1;
                // twice in a row: not just a single odd frame
                if misses >= 2 {
                    log::info!("{view:?}: panel closed, badges removed");
                    sh.hide();
                    return;
                }
                continue;
            }
            misses = 0;
            if view != View::Runes {
                round += 1;
                let replaced = panels.iter().any(|p| {
                    let Some((items, whole)) = &p.items else { return false };
                    let Ok(now) = capture::capture(*whole) else { return false };
                    // reading the name takes longer: twice a second is enough
                    let renamed = || {
                        let Some(tab) = p.tab.as_ref().filter(|_| round % 3 == 0) else { return false };
                        let above = (whole.y - game.y) as u32;
                        let mut bar = capture::Image { w: now.w, h: (s * 1080.0) as u32, bgra: vec![0; (above * now.w * 4) as usize] };
                        bar.bgra.extend(&now.bgra);
                        bar.bgra.resize((bar.w * bar.h * 4) as usize, 0);
                        crate::stash::tab_name(&bar).is_some_and(|name| crate::gamedata::similarity(&name.to_lowercase(), &tab.to_lowercase()) < 0.7)
                    };
                    items.replaced(&now) || renamed()
                });
                if replaced {
                    other += 1;
                } else if round % 3 == 0 {
                    other = 0;
                }
                if other >= 2 {
                    log::info!("other items, badges removed");
                    sh.hide();
                    return;
                }
                continue;
            }
            let (Some(panel), Some(now)) = (panels.first().map(|p| &p.panel), now.into_iter().next()) else { return };
            // changed since the rewards were read, and no longer moving?
            let changed = read.as_ref().unwrap_or(panel).left(&now) < 0.95;
            let settled = before.as_ref().is_some_and(|b| b.left(&now) > 0.98);
            let now = crate::watch::Panel::new(now);
            if changed && settled {
                reread_runes(&sh, game);
                read = Some(now);
                before = None;
            } else {
                before = changed.then_some(now);
            }
        }
    });
}

/// Reads the rewards again while the badges are visible; keeps them if nothing new was found.
fn reread_runes(sh: &Arc<Shared>, game: Rect) {
    let (Ok(mut img), Some(eco)) = (capture::capture(game), sh.economy.get()) else { return };
    if let Some(r) = win::window_rect(sh.hwnd) {
        img.blank(Rect { x: r.x - game.x, y: r.y - game.y, ..r });
    }
    let league = sh.settings().league;
    let Ok(scan) = crate::runes::scan(&img, (game.x, game.y), &league, &eco) else { return };
    log::info!("rune list changed: {} rows", scan.rows.len());
    if sh.current() == (View::Runes, true) {
        show_runes(sh, scan, game);
    }
}

/// Shows the badges and starts looking up the gems.
fn show_runes(sh: &Arc<Shared>, scan: crate::runes::RuneScan, game: Rect) {
    let rect = strip_rect(sh, &scan, game);
    let (id, gems) = (scan.id, gem_rewards(&scan));
    sh.send(Msg::Runes(Ok(scan), rect));
    sh.show_rect(View::Runes, rect);
    price_gems(sh, id, gems);
}

/// F6: value badges next to every Runeshape reward (F6 again closes).
fn rune_scan(sh: &Arc<Shared>) {
    let (view, visible) = sh.current();
    if visible && view == View::Runes {
        sh.hide();
        return;
    }
    if visible && view != View::Dashboard {
        win::hide(sh.hwnd);
        std::thread::sleep(std::time::Duration::from_millis(80));
    }
    let game = win::game_window().and_then(win::client_rect).filter(|r| r.w > 0 && r.h > 0);
    let res = (|| -> Result<(crate::runes::RuneScan, Rect, capture::Image), String> {
        let game = game.ok_or("Path of Exile 2 wurde nicht gefunden")?;
        let img = capture_game(sh, "runes")?;
        let eco = sh.economy.get().ok_or("Preisdaten werden noch geladen – gleich nochmal F6 drücken")?;
        let scan = crate::runes::scan(&img, (game.x, game.y), &sh.settings().league, &eco)?;
        Ok((scan, game, img))
    })();
    match res {
        Ok((scan, game, img)) => {
            log::info!("rune scan: {} rows", scan.rows.len());
            for r in &scan.rows {
                log::info!("  {}x '{}' -> {:?} = {:?} div", r.qty, r.ocr_name, r.item.as_ref().map(|i| &i.name), r.value_div);
            }
            show_runes(sh, scan, game);
            watch_panel(sh, View::Runes, game, &img, None);
        }
        Err(e) => {
            log::info!("rune scan failed: {e}");
            sh.send(Msg::Runes(Err(e), Rect::default()));
            // normal panel in the middle of the game so it doesn't cover the reward list
            let place = game.map(|g| (g.x + (g.w as f32 * 0.40) as i32, g.y + (g.h as f32 * 0.15) as i32));
            sh.show_placed(View::Runes, None, place);
        }
    }
}

/// F10: price badges on the open stash tab and in the inventory (F10 again closes). The essence tab has its
/// own exact scan (only the biggest tier of each essence), every other tab the general one.
fn essence_scan(sh: &Arc<Shared>) {
    let (view, visible) = sh.current();
    if visible && view == View::Essences {
        sh.hide();
        return;
    }
    if visible && view != View::Dashboard {
        win::hide(sh.hwnd);
        std::thread::sleep(std::time::Duration::from_millis(80));
    }
    let game = win::game_window().and_then(win::client_rect).filter(|r| r.w > 0 && r.h > 0);
    let res = (|| -> Result<(crate::stash::StashScan, Rect, Rect, capture::Image), String> {
        let game = game.ok_or("Path of Exile 2 wurde nicht gefunden")?;
        let img = capture_game(sh, "stash")?;
        let eco = sh.economy.get().ok_or("Preisdaten werden noch geladen – gleich nochmal versuchen")?;
        let mut scan = match crate::essences::scan(&img, (game.x, game.y), &eco) {
            Ok(scan) => scan,
            Err(e) => {
                log::info!("not the essence tab ({e}), general stash scan");
                crate::stash::scan(&img, (game.x, game.y), &eco)?
            }
        };
        let mut lines = Vec::new();
        scan.inventory = crate::stash::inventory(&img, (game.x, game.y), &eco, &mut lines);
        log::info!("inventory: {} items", scan.inventory.len());
        let league = sh.settings().league;
        let mut values = crate::stash::load_values(&league);
        crate::stash::remember(&mut values, &scan, crate::http::now_secs());
        crate::stash::save_values(&league, &values);
        if scan.cells.is_empty() && scan.inventory.is_empty() {
            return Err(match (&scan.tab, scan.page.as_str()) {
                (Some(tab), "") => format!("Im Tab „{tab}“ liegt nichts, was man stapelweise handelt."),
                (None, "") => "Weder in der Truhe noch im Inventar etwas gefunden, was man stapelweise handelt. Ist eins von beiden offen?".into(),
                (_, page) => format!("Hier ({page}) liegt gerade nichts mit Marktpreis."),
            });
        }
        let rect = stash_rect(&scan, game);
        scan.label = (rect.x + 4, game.y + (803.0 * game.h as f32 / 1080.0) as i32);
        scan.inventory_label = crate::stash::inventory_label(game);
        Ok((scan, rect, game, img))
    })();
    match res {
        Ok((scan, rect, game, img)) => {
            for c in scan.badges() {
                log::info!("  {:?}x {} = {:?} div", c.count, c.name, c.item.as_ref().map(|i| i.div));
            }
            sh.send(Msg::Essences(Ok(scan.clone()), rect));
            sh.show_rect(View::Essences, rect);
            // the badges lie on top of the items: the stash must stay usable
            win::set_click_through(sh.hwnd, true);
            watch_panel(sh, View::Essences, game, &img, Some(&scan));
        }
        Err(e) => {
            log::info!("stash scan failed: {e}");
            sh.send(Msg::Essences(Err(e), Rect::default()));
            // next to the stash panel
            let place = game.map(|g| (g.x + (g.w as f32 * 0.40) as i32, g.y + (g.h as f32 * 0.15) as i32));
            sh.show_placed(View::Essences, None, place);
        }
    }
}

/// Window over the stash and the inventory: just big enough for all badges and the values below the panels.
fn stash_rect(scan: &crate::stash::StashScan, game: Rect) -> Rect {
    let half = (scan.slot * 0.6) as i32;
    let s = game.h as f32 / 1080.0;
    let px = |v: f32| (v * s) as i32;
    // left, top, right, bottom
    let mut all: Vec<[i32; 4]> = scan.badges().map(|c| [c.x - half, c.y - half, c.x + half, c.y + half]).collect();
    if !scan.cells.is_empty() {
        all.push([game.x + px(30.0), i32::MAX, game.x + px(260.0), game.y + px(820.0)]);
    }
    if !scan.inventory.is_empty() {
        let (x, y) = crate::stash::inventory_label(game);
        all.push([x, i32::MAX, x + px(300.0), y + px(20.0)]);
    }
    let min = |i: usize| all.iter().map(|r| r[i]).min().unwrap_or(0);
    let max = |i: usize| all.iter().map(|r| r[i]).max().unwrap_or(0);
    Rect { x: min(0), y: min(1), w: max(2) - min(0), h: max(3) - min(1) }
}

/// F11: island rumours of the "Uncharted Waters" popup (F11 again = next spot, Esc closes).
fn expedition_scan(sh: &Arc<Shared>) {
    let (view, visible) = sh.current();
    if visible && view != View::Dashboard {
        win::hide(sh.hwnd);
        std::thread::sleep(std::time::Duration::from_millis(80));
    }
    let game = win::game_window().and_then(win::client_rect).filter(|r| r.w > 0 && r.h > 0);
    let res = game
        .ok_or_else(|| "Path of Exile 2 wurde nicht gefunden".to_string())
        .and_then(|g| crate::expedition::scan(&capture_game(sh, "expedition")?, (g.x, g.y)));
    let mut place = None;
    match (&res, game) {
        (Ok(scan), Some(g)) => {
            for h in &scan.hits {
                log::info!("rumour '{}' -> {:?}", h.ocr, h.rumour.map(|r| r.text));
            }
            // beside the popup, unless the user has chosen a place
            if !sh.rects.lock().unwrap().contains_key("Expedition") {
                let scale = sh.settings.read().unwrap().overlay_scale.clamp(0.6, 2.0) * win::monitor_at(g.x + g.w / 2, g.y + g.h / 2).1;
                let (w, h) = View::Expedition.size();
                let x = crate::expedition::window_x(g, scan.center_x, (w * scale) as i32);
                place = Some((x, g.y + (g.h - (h * scale) as i32).max(0) / 2));
            }
        }
        (Err(e), _) => log::info!("expedition scan failed: {e}"),
        _ => {}
    }
    sh.send(Msg::Expedition(res));
    sh.show_placed(View::Expedition, None, place);
}

/// Gem rewards of a scan, each once, the ones that can be valuable first: supports, then high levels.
fn gem_rewards(scan: &crate::runes::RuneScan) -> Vec<crate::runes::GemReward> {
    let mut gems: Vec<crate::runes::GemReward> = Vec::new();
    for g in scan.rows.iter().filter_map(|r| r.gem.clone()) {
        if !gems.contains(&g) {
            gems.push(g);
        }
    }
    gems.sort_by_key(|g| (!g.support, std::cmp::Reverse(g.level)));
    gems
}

/// Looks the gems up on the trade site one after another; stops when a newer scan started.
fn price_gems(sh: &Arc<Shared>, scan: u64, gems: Vec<crate::runes::GemReward>) {
    use std::sync::atomic::{AtomicU64, Ordering};
    static LATEST: AtomicU64 = AtomicU64::new(0);
    LATEST.store(scan, Ordering::Relaxed);
    let (Some(eco), false) = (sh.economy.get(), gems.is_empty()) else { return };
    let league = sh.settings().league;
    let sh = sh.clone();
    std::thread::spawn(move || {
        for gem in gems {
            if LATEST.load(Ordering::Relaxed) != scan {
                return;
            }
            let price = crate::runes::gem_price(&league, &gem, &eco);
            log::info!("rune gem {} level {}: {price:?}", gem.name, gem.level);
            // trade limit (nearly) reached: the estimates stay
            let stop = price.is_err();
            sh.send(Msg::RuneGemPrice { scan, gem, price });
            if stop {
                return;
            }
        }
    });
}

/// Narrow transparent window right of the reward texts, spanning all rows.
fn strip_rect(sh: &Shared, scan: &crate::runes::RuneScan, game: Rect) -> Rect {
    let user_scale = sh.settings.read().unwrap().overlay_scale.clamp(0.6, 2.0);
    let (_, dpi) = win::monitor_at(game.x + game.w / 2, game.y + game.h / 2);
    let s = game.h as f32 / 1080.0;
    let pad = (40.0 * s) as i32;
    let top = scan.rows.first().map_or(game.y, |r| r.y) - pad;
    let bottom = scan.rows.last().map_or(game.y, |r| r.y) + pad;
    Rect {
        x: scan.text_right + (18.0 * s) as i32,
        y: top,
        w: (130.0 * dpi * user_scale) as i32,
        h: bottom - top,
    }
}

fn reveal_scan(sh: &Arc<Shared>) {
    let (view, visible) = sh.current();
    if visible && view == View::Reveal {
        sh.hide();
        return;
    }
    // our overlay must not be in the screenshot
    if visible {
        win::hide(sh.hwnd);
        std::thread::sleep(std::time::Duration::from_millis(80));
    }
    let res = (|| -> Result<Vec<RevealHit>, String> {
        let img = capture_game(sh, "reveal")?;
        let mods = gamedata::REVEAL_MODS.blocking(gamedata::load_reveal_mods)?;
        let upscale = if img.h <= 1200 { 1.6 } else { 1.0 };
        let lines = ocr::recognize(&img, upscale)?;
        let mut hits: Vec<RevealHit> = Vec::new();
        for l in lines {
            if let Some(m) = gamedata::match_reveal_mod(&mods, &l.text) {
                if !hits.iter().any(|h| h.matched.as_ref().is_some_and(|x| x.text == m.text && x.name == m.name)) {
                    hits.push(RevealHit { ocr: l.text, matched: Some(m.clone()) });
                }
            }
        }
        Ok(hits)
    })();
    sh.send(Msg::Reveal(res));
    sh.show(View::Reveal, None);
}

fn capture_game(sh: &Shared, tag: &str) -> Result<capture::Image, String> {
    let rect = win::game_window()
        .and_then(win::client_rect)
        .filter(|r| r.w > 0 && r.h > 0)
        .ok_or("Path of Exile 2 wurde nicht gefunden")?;
    let img = capture::capture(rect)?;
    if sh.settings.read().unwrap().debug_captures {
        save_debug(&img, tag);
    }
    Ok(img)
}

fn save_debug(img: &capture::Image, tag: &str) {
    let dir = crate::settings::data_dir().join("debug");
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join(format!("{tag}-{}.png", crate::http::now_secs()));
    // encoding a PNG takes a moment - keep it off the hotkey path
    let img = img.clone();
    std::thread::spawn(move || {
        if let Err(e) = img.save_png(&path) {
            log::warn!("debug capture failed: {e}");
        }
    });
}
