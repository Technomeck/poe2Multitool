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
    Upgrade,
    Ritual,
    Reveal,
    Runes,
    Essences,
    Instill,
}

impl View {
    /// Overlay/window size in points (scaled by DPI and the user's overlay scale).
    pub fn size(self) -> (f32, f32) {
        match self {
            View::Dashboard => (1100.0, 720.0),
            View::PriceCheck => (470.0, 760.0),
            View::Upgrade => (470.0, 760.0),
            View::Ritual => (440.0, 620.0),
            View::Reveal => (460.0, 380.0),
            View::Runes => (440.0, 620.0),
            View::Essences => (440.0, 620.0),
            View::Instill => (520.0, 620.0),
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            View::Dashboard => "Übersicht",
            View::PriceCheck => "Price Check",
            View::Upgrade => "Upgrade Item",
            View::Ritual => "Ritual Loot",
            View::Reveal => "Reveal Mods",
            View::Runes => "Rune Rewards",
            View::Essences => "Essences",
            View::Instill => "Instilling",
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
    UpgradeItem { id: u64, item: Box<Item> },
    UpgradeMods { id: u64, filters: Vec<StatFilter> },
    /// level/attributes read from the character panel; None = panel not found (only when asked for)
    CharacterRead(Option<(crate::settings::Character, crate::settings::Panel)>),
    /// bargain hunt: search number `step` is running
    DealsStep { req: u64, step: usize },
    /// listings of one finished search; shown while the next one is still running
    DealsPart { req: u64, listings: Vec<trade::Listing>, total: u32, strength: i32 },
    /// number of searches that ran (or were skipped as hopeless), and an error if it had to stop
    DealsDone { req: u64, done: usize, error: Option<String> },
    UpgradeDone { req: u64, result: Result<trade::TradeResult, String> },
    Reveal(Result<Vec<RevealHit>, String>),
    RitualProgress(usize, usize),
    /// rune scan + the screen rectangle of the badge strip window
    Runes(Result<crate::runes::RuneScan, String>, Rect),
    /// essence tab scan + the screen rectangle of the badge window
    Essences(Result<crate::essences::EssenceScan, String>, Rect),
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
        let user_scale = self.settings.read().unwrap().overlay_scale.clamp(0.6, 2.0);
        let game = win::game_window().and_then(win::client_rect);
        let (ax, ay) = anchor.or(game.map(|g| g.center())).unwrap_or_else(win::cursor_pos);
        let (mon, dpi) = win::monitor_at(ax, ay);
        let s = dpi * user_scale;
        let (wp, hp) = view.size();
        let w = ((wp * s) as i32).min(mon.w);
        let mut h = ((hp * s) as i32).min(mon.h);
        // price check and upgrade are docked at full game height next to the inventory/stash panel
        if let (View::PriceCheck | View::Upgrade, Some(g)) = (view, game) {
            if g.h > 0 {
                h = g.h.min(mon.h);
            }
        }
        let area = if view == View::Dashboard { mon } else { game.filter(|g| g.w > 0).unwrap_or(mon) };
        let (mut x, mut y) = match view {
            View::Dashboard => (mon.x + (mon.w - w) / 2, mon.y + (mon.h - h) / 2),
            View::PriceCheck | View::Upgrade => match game.filter(|g| g.h > 0) {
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
        Action::Upgrade => upgrade_check(sh),
        Action::CharacterPanel => {
            if sh.settings.read().unwrap().read_character {
                read_character(sh, false);
            }
        }
        Action::Instilling => toggle(sh, View::Instill),
        Action::RitualLoot => ritual_scan(sh),
        Action::RuneRewards => rune_scan(sh),
        Action::Essences => essence_scan(sh),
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

/// Copies and parses the item under the cursor; None (silently) if there is none.
fn copy_item(sh: &Shared) -> Option<Item> {
    let adv = sh.settings.read().unwrap().advanced_copy;
    let text = win::copy_item_text(adv).or_else(|| if adv { win::copy_item_text(false) } else { None });
    let Some(text) = text else {
        log::debug!("item copy: nothing copied");
        return None;
    };
    log::debug!("clipboard item text:\n{text}");
    let it = item::parse(&text);
    if it.is_none() {
        log::debug!("item copy: not an item");
    }
    it
}

fn price_check(sh: &Arc<Shared>) {
    if let Some(it) = copy_item(sh) {
        start_price_check(sh, it, Some(win::cursor_pos()));
    }
}

fn upgrade_check(sh: &Arc<Shared>) {
    if let Some(it) = copy_item(sh) {
        start_upgrade(sh, it, Some(win::cursor_pos()));
    }
}

/// Shared by the hotkey and the dashboard's "paste item text" test field.
pub fn start_upgrade(sh: &Arc<Shared>, it: Item, anchor: Option<(i32, i32)>) {
    let id = sh.next_check_id();
    sh.send(Msg::UpgradeItem { id, item: Box::new(it.clone()) });
    if anchor.is_some() {
        sh.show(View::Upgrade, anchor);
    }
    if crate::upgrade::supported(&it) {
        let sh = sh.clone();
        std::thread::spawn(move || sh.send(Msg::UpgradeMods { id, filters: trade::build_filters(&it, 1.0) }));
    }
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

/// Reads level and attributes from the open character panel in the background.
/// `asked`: the user clicked the button, so a failure is reported too.
pub fn read_character(sh: &Arc<Shared>, asked: bool) {
    use std::sync::atomic::{AtomicBool, Ordering};
    static BUSY: AtomicBool = AtomicBool::new(false);
    if BUSY.swap(true, Ordering::AcqRel) {
        return; // key repeat, or C typed in the chat
    }
    let sh = sh.clone();
    std::thread::spawn(move || {
        let mut found = None;
        // after C the panel first slides in
        for wait in if asked { [0, 400] } else { [400, 600] } {
            std::thread::sleep(std::time::Duration::from_millis(wait));
            let Some(game) = win::game_window().and_then(win::client_rect).filter(|r| r.w > 0 && r.h > 0) else { break };
            // the panel fills the left side, nothing else is needed
            let left = Rect { w: game.w.min(game.h * 2 / 3), ..game };
            let read = capture::capture(left).and_then(|img| {
                let Some(c) = crate::character::scan(&img)? else { return Ok(None) };
                Ok(Some((c, crate::character::scan_panel(&img)?)))
            });
            match read {
                Ok(c) => found = c,
                Err(e) => log::warn!("character scan: {e}"),
            }
            if found.is_some() {
                break;
            }
        }
        BUSY.store(false, Ordering::Release);
        if let Some(c) = &found {
            log::info!("character panel: {c:?}");
        }
        if found.is_some() || asked {
            sh.send(Msg::CharacterRead(found));
        }
    });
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
    let res = (|| -> Result<(crate::runes::RuneScan, Rect), String> {
        let game = game.ok_or("Path of Exile 2 wurde nicht gefunden")?;
        let img = capture_game(sh, "runes")?;
        let eco = sh.economy.get().ok_or("Preisdaten werden noch geladen – gleich nochmal F6 drücken")?;
        let scan = crate::runes::scan(&img, (game.x, game.y), &eco)?;
        Ok((scan.clone(), strip_rect(sh, &scan, game)))
    })();
    match res {
        Ok((scan, rect)) => {
            log::info!("rune scan: {} rows, title {}", scan.rows.len(), scan.found_title);
            for r in &scan.rows {
                log::info!("  {}x '{}' -> {:?} = {:?} div", r.qty, r.ocr_name, r.item.as_ref().map(|i| &i.name), r.value_div);
            }
            sh.send(Msg::Runes(Ok(scan), rect));
            sh.show_rect(View::Runes, rect);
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

/// F10: price badges on the essence stash tab (F10 again closes).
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
    let res = (|| -> Result<(crate::essences::EssenceScan, Rect), String> {
        let game = game.ok_or("Path of Exile 2 wurde nicht gefunden")?;
        let img = capture_game(sh, "essences")?;
        let eco = sh.economy.get().ok_or("Preisdaten werden noch geladen – gleich nochmal versuchen")?;
        let scan = crate::essences::scan(&img, (game.x, game.y), &eco)?;
        // just big enough for all badges
        let half = (scan.slot * 0.6) as i32;
        let (xs, ys) = (|| scan.cells.iter().map(|c| c.x), || scan.cells.iter().map(|c| c.y));
        let (x, y) = (xs().min().unwrap_or(0) - half, ys().min().unwrap_or(0) - half);
        let rect = Rect { x, y, w: xs().max().unwrap_or(0) + half - x, h: ys().max().unwrap_or(0) + half - y };
        Ok((scan, rect))
    })();
    match res {
        Ok((scan, rect)) => {
            for c in &scan.cells {
                log::info!("  {} = {:?} div", c.name, c.item.as_ref().map(|i| i.div));
            }
            sh.send(Msg::Essences(Ok(scan), rect));
            sh.show_rect(View::Essences, rect);
            // the badges lie on top of the items: the stash must stay usable
            win::set_click_through(sh.hwnd, true);
        }
        Err(e) => {
            log::info!("essence scan failed: {e}");
            sh.send(Msg::Essences(Err(e), Rect::default()));
            // next to the stash panel
            let place = game.map(|g| (g.x + (g.w as f32 * 0.40) as i32, g.y + (g.h as f32 * 0.15) as i32));
            sh.show_placed(View::Essences, None, place);
        }
    }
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
