//! egui UI: one borderless window that is either the dashboard (normal app window) or a
//! small always-on-top overlay next to the game. Hidden when not in use = no rendering cost.

use crate::controller::{self, Msg, RevealHit, Shared, View};
use crate::economy::{Economy, EconomyData};
use crate::gamedata::{self, Recipe, EMOTIONS};
use crate::hotkeys::{self, Action, Hotkey};
use crate::icons::Icons;
use crate::item::{self, Item};
use crate::settings::Settings;
use crate::theme::{self, *};
use crate::trade::{self, StatFilter, TradeResult};
use crate::updater::{self, UpdateInfo};
use crate::win::{self, Hwnd};
use eframe::egui::{self, Align, Color32, Layout, RichText, Sense, Stroke};
use std::cell::RefCell;

mod build_page;
mod expedition_page;
mod maps_page;
mod regex_page;
mod runes_page;
mod splash;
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
    Economy,
    Ritual,
    Runes,
    Essences,
    Regex,
    Expedition,
    Reveal,
    Instill,
    Builds,
    Maps,
    Settings,
}

/// The menu, sorted by the game's mechanics.
/// Limits for the menu width (logical pixels).
const NAV_MIN: f32 = 150.0;
const NAV_MAX: f32 = 340.0;

const NAV: &[(&str, &[Page])] = &[
    ("", &[Page::Overview]),
    ("HANDEL", &[Page::Price, Page::Economy, Page::Essences, Page::Regex]),
    ("EXPEDITION", &[Page::Runes, Page::Expedition]),
    ("RITUAL", &[Page::Ritual]),
    ("ABYSS", &[Page::Reveal]),
    ("DELIRIUM", &[Page::Instill]),
    ("SPIELER", &[Page::Builds, Page::Maps]),
    ("APP", &[Page::Settings]),
];

impl Page {
    fn name(self) -> &'static str {
        match self {
            Page::Overview => "Übersicht",
            Page::Price => View::PriceCheck.title(),
            Page::Economy => "Marktpreise",
            Page::Runes => View::Runes.title(),
            Page::Expedition => View::Expedition.title(),
            Page::Ritual => View::Ritual.title(),
            Page::Reveal => View::Reveal.title(),
            Page::Instill => View::Instill.title(),
            Page::Essences => View::Essences.title(),
            Page::Regex => "Regex-Ersteller",
            Page::Builds => "Build-Vergleich",
            Page::Maps => "Map-Tracker",
            Page::Settings => "Einstellungen",
        }
    }

    /// Item whose icon stands for the page.
    fn item(self) -> Option<&'static str> {
        Some(match self {
            Page::Price => "Exalted Orb",
            Page::Economy => "Divine Orb",
            Page::Runes => "Greater Storm Rune",
            Page::Expedition => "Expedition Logbook",
            Page::Ritual => "Omen of Light",
            Page::Reveal => "Ancient Jawbone",
            Page::Instill => "Concentrated Liquid Isolation",
            Page::Essences => "Chaos Orb",
            Page::Builds => "Uncut Skill Gem (Level 20)",
            Page::Overview | Page::Regex | Page::Maps | Page::Settings => return None,
        })
    }
}

/// What the hotkeys do, in the order of the menu: (page, None = the dashboard itself; hint).
const HOTKEYS: [(Option<Page>, &str); 8] = [
    (Some(Page::Price), "Maus über ein Item halten"),
    (Some(Page::Essences), "Truhe: Werte im offenen Tab (Currency, Essences, Runen …)"),
    (Some(Page::Runes), "Expedition: Belohnungen am Runestone bewerten"),
    (Some(Page::Expedition), "Expedition: Weltkarte, Maus auf „Uncharted Waters“"),
    (Some(Page::Ritual), "Ritual: Favours-Fenster bewerten"),
    (Some(Page::Reveal), "Abyss: die drei aufgedeckten Mods bewerten"),
    (Some(Page::Instill), "Delirium: Liquid Emotions und Notables"),
    (None, "Dieses Fenster ein/aus"),
];

fn hotkey_name(i: usize) -> &'static str {
    HOTKEYS[i].0.map_or("Dashboard", Page::name)
}

fn hotkey_slot(h: &mut crate::settings::Hotkeys, i: usize) -> &mut String {
    match i {
        0 => &mut h.price_check,
        1 => &mut h.essences,
        2 => &mut h.rune_rewards,
        3 => &mut h.expedition,
        4 => &mut h.ritual_loot,
        5 => &mut h.reveal_mods,
        6 => &mut h.instilling,
        _ => &mut h.dashboard,
    }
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
    /// search corrupted items, others, or (None) both
    corrupted: Option<bool>,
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
    offers: runes_page::Offers,
    essences: Option<(Result<crate::stash::StashScan, String>, win::Rect)>,
    /// what every stash tab was worth when it was last looked at (league, values)
    stash_values: Option<(String, Vec<crate::stash::TabValue>)>,
    expedition: Option<Result<crate::expedition::Scan, String>>,
    builds: build_page::BuildPage,
    maps: crate::maptracker::Tracker,
    /// days shown by the map tracker
    map_range: i64,
    regex_page: regex_page::RegexPage,
    search_instill: String,
    instill_by_emotion: bool,
    instill_pick: [Option<u8>; 3],
    paste_text: String,
    first_frame: bool,
    splash: Option<splash::Splash>,
    /// result of taking over a sound file
    sound_note: Option<Result<(), String>>,
    eco_view: EcoView,
    /// hotkey row currently waiting for a key press, and its start time
    hk_record: Option<(usize, Instant)>,
    /// Size slider value while it is being dragged (applied on release, so the slider doesn't jump).
    scale_drag: Option<f32>,
    /// Menu width while its edge is being dragged (saved on release).
    nav_drag: Option<f32>,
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
        theme::apply(&ctx, settings.overlay_scale, settings.colors);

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
        if settings.check_updates {
            let sh = sh.clone();
            std::thread::spawn(move || sh.send(Msg::Update(updater::check())));
        }

        Self {
            sh,
            rx,
            view: View::Dashboard,
            // POE2MT_DEMO_PAGE=<name>: start on this page (for screenshots)
            page: std::env::var("POE2MT_DEMO_PAGE")
                .ok()
                .and_then(|n| NAV.iter().flat_map(|(_, p)| p.iter()).copied().find(|p| p.name() == n))
                .unwrap_or(Page::Overview),
            icons: Icons::new(ctx),
            price: None,
            next_trade_req: 0,
            price_history: Vec::new(),
            price_compact: false,
            price_show_filters: true,
            price_show_history: false,
            trade_status: trade::STATUS_OPTIONS[0].0,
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
            offers: Default::default(),
            essences: None,
            stash_values: None,
            expedition: None,
            builds: Default::default(),
            maps: Default::default(),
            map_range: 30,
            regex_page: Default::default(),
            search_instill: String::new(),
            instill_by_emotion: false,
            instill_pick: [None; 3],
            paste_text: String::new(),
            first_frame: true,
            splash: None,
            sound_note: None,
            eco_view: EcoView::default(),
            hk_record: None,
            scale_drag: None,
            nav_drag: None,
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
                        corrupted: Some(item.corrupted),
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
                Msg::TradeDone { req, result } => {
                    if let Some(p) = &mut self.price {
                        if p.trade_req == req {
                            p.trade = match result {
                                Ok(r) => TradeState::Done(r),
                                Err(e) => TradeState::Error(e),
                            };
                        }
                    }
                }
                Msg::Reveal(r) => self.reveal = Some(r),
                Msg::Runes(r, rect) => self.runes = Some((r, rect)),
                Msg::GemLookedUp(res) => {
                    self.offers.looking_up = None;
                    self.offers.error = res.err();
                    self.offers.outdated();
                }
                Msg::RuneGemPrice { scan, gem, price } => {
                    self.offers.outdated();
                    if let Some((Ok(s), _)) = self.runes.as_mut().filter(|(r, _)| r.as_ref().is_ok_and(|s| s.id == scan)) {
                        for row in s.rows.iter_mut().filter(|r| r.gem.as_ref() == Some(&gem)) {
                            match &price {
                                Ok(Some(v)) => {
                                    row.value_div = Some(*v);
                                    row.rough = false;
                                    row.note = "Trade-Seite, Sofortkauf: üblicher Preis unter den günstigsten Angeboten.".into();
                                }
                                // keep the estimate
                                Ok(None) => row.note += " Gerade bietet es niemand zum Sofortkauf an.",
                                Err(_) => {}
                            }
                        }
                    }
                }
                Msg::Essences(r, rect) => {
                    self.essences = Some((r, rect));
                    self.stash_values = None;
                }
                Msg::Expedition(r) => self.expedition = Some(r),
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
        let query = trade::build_query(&p.item, &p.filters, &p.equip, self.trade_status, p.exact_base, p.corrupted);
        p.searched = Some(query.clone());
        let item = p.item.clone();
        let league = self.sh.settings.read().unwrap().league.clone();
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
        if old.colors != new.colors {
            theme::apply_palette(ctx, new.colors);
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
        let st = Stroke::new(1.0_f32, pal().border_bright);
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
        painter.rect_filled(rect, egui::CornerRadius { nw: 8, ne: 8, sw: 0, se: 0 }, pal().bg);
        painter.line_segment([rect.left_bottom(), rect.right_bottom()], Stroke::new(1.0_f32, pal().border));
        // diamond logo
        diamond(painter, egui::pos2(rect.left() + 20.0, rect.center().y), 7.0, pal().gold, pal().gold_bright);
        painter.text(
            egui::pos2(rect.left() + 36.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            title,
            egui::FontId::proportional(if overlay { 14.0 } else { 15.0 }),
            pal().gold_bright,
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
                View::Ritual => Page::Ritual,
                View::Runes => Page::Runes,
                View::Essences => Page::Essences,
                View::Expedition => Page::Expedition,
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
            .frame(egui::Frame::new().fill(pal().bg).inner_margin(egui::Margin::symmetric(12, 5)))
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

        let nav_w = self.nav_drag.unwrap_or(self.draft.nav_width).clamp(NAV_MIN, NAV_MAX);
        let nav = egui::SidePanel::left("nav")
            .exact_width(nav_w)
            .resizable(false)
            .frame(egui::Frame::new().fill(pal().bg).inner_margin(egui::Margin::symmetric(10, 12)))
            .show_inside(ui, |ui| {
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    let mut first = true;
                    for (group, pages) in NAV {
                        if group.is_empty() {
                            ui.add_space(2.0);
                        } else {
                            ui.add_space(if first { 0.0 } else { 7.0 });
                            nav_heading(ui, group);
                        }
                        first = false;
                        for p in *pages {
                            self.nav_button(ui, *p);
                        }
                    }
                });
            });
        self.nav_edge(ui, nav.response.rect);

        if self.page != Page::Settings && self.hk_record.take().is_some() {
            hotkeys::cancel_recording();
        }

        egui::CentralPanel::default()
            // the scroll bar stands in the right margin instead of on top of the page
            .frame(egui::Frame::new().inner_margin(egui::Margin { right: 4, ..egui::Margin::same(18) }))
            .show_inside(ui, |ui| {
                if self.page == Page::Regex {
                    self.regex_bar(ui);
                }
                page_scroll(ui, |ui| match self.page {
                    Page::Overview => self.page_overview(ui),
                    Page::Price => self.page_price(ui),
                    Page::Economy => self.page_economy(ui),
                    Page::Ritual => {
                        page_header(ui, self.page.name(), &self.hk(|h| &h.ritual_loot), "Werte der Ritual-Belohnungen (Omens) auf einen Blick. Belohnungen über deiner Schwelle werden hervorgehoben. Für Uniques im Favours-Fenster: Maus drauf und Price-Check-Hotkey drücken.");
                        self.body_ritual(ui);
                    }
                    Page::Runes => {
                        page_header(ui, self.page.name(), &self.hk(|h| &h.rune_rewards), "Runeshape-Fenster offen lassen und den Hotkey drücken: neben jeder Belohnung steht ihr Wert, die wertvollste ist golden. Skill- und Support-Gems (z. B. „Skill Level 20: Conductive Runes“) haben keinen Marktpreis: „~“ heißt geschätzt, einige schlägt die App danach auf der Trade-Seite nach. Unten steht alles, was Runestones anbieten können.");
                        self.body_runes(ui);
                    }
                    Page::Essences => {
                        page_header(ui, self.page.name(), &self.hk(|h| &h.essences), "Öffne einen Truhen-Tab oder dein Inventar und drücke den Hotkey: Auf jedem Item, das man an der Currency Exchange handelt, steht sein Marktwert pro Stück, darunter der Gesamtwert. So siehst du nach einer Map sofort, was die Currency im Inventar wert ist. Die Spezial-Tabs für Currency, Fragmente, Runen, Gems, Breach, Ritual, Expedition, Delirium und Abyss werden erkannt. Im Essence-Tab nur auf der größten Stufe jeder Essence. Gold = ab deiner Schwelle, grau = unter 1 ex, „~“ = wird kaum gehandelt, Preis nur grob.");
                        self.body_essences(ui);
                    }
                    Page::Expedition => {
                        page_header(ui, self.page.name(), &self.hk(|h| &h.expedition), "Weltkarte öffnen, Maus auf einen unerforschten Punkt im Meer („Uncharted Waters“) halten und den Hotkey drücken: Du siehst, was hinter den Island Rumours steckt, ob sich das Logbook lohnt und welche Saga du benutzen oder verkaufen solltest.");
                        self.body_expedition(ui, true);
                    }
                    Page::Reveal => {
                        page_header(ui, self.page.name(), &self.hk(|h| &h.reveal_mods), "Öffne im Spiel die Auswahl der drei aufgedeckten (desecrated) Modifier und drücke den Hotkey. Die Texte werden per Windows-Texterkennung gelesen und mit Tier angezeigt.");
                        self.body_reveal(ui);
                    }
                    Page::Instill => {
                        page_header(ui, self.page.name(), &self.hk(|h| &h.instilling), "Welche Liquid Emotions ergeben welches Notable – inklusive aktueller Kosten.");
                        self.body_instill(ui);
                    }
                    Page::Builds => self.page_builds(ui),
                    Page::Maps => self.page_maps(ui),
                    Page::Regex => self.page_regex(ui),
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
                        ui.label(RichText::new("1").color(pal().text).size(16.0));
                        currency_icon_or_text(ui, icons, ecor, from, 24.0);
                        ui.label(RichText::new("=").color(pal().text_dim).size(16.0));
                        ui.label(RichText::new(fmt_rate(rate)).color(pal().gold_bright).size(18.0).strong());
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
                    win::open_url(&format!("https://poe.ninja/poe2/economy/{slug}/{}", ninja_slug(v.category)));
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
                        ui.painter().add(egui::Shape::convex_polygon(pts, pal().gold, Stroke::NONE));
                    }
                };
                if right {
                    draw_arrow(ui);
                }
                let r = ui.add(egui::Label::new(RichText::new(label).color(pal().gold).size(11.0)).sense(Sense::click()));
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
                                    ui.add(egui::Label::new(RichText::new(&e.name).color(pal().text)).truncate());
                                });
                                let value = e.div * unit_rate;
                                let r = ui
                                    .allocate_ui_with_layout(egui::vec2(w_val, row_h - 4.0), Layout::right_to_left(Align::Center), |ui| {
                                        ui.spacing_mut().item_spacing.x = 3.0;
                                        currency_icon_or_text(ui, icons, ecor, unit, 20.0);
                                        ui.label(RichText::new(fmt_rate(value)).color(pal().gold_bright).strong());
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
                                        pal().text_dim
                                    };
                                    ui.add_sized([46.0, 18.0], egui::Label::new(RichText::new(format!("{ch:+.0}%")).color(col).small()));
                                    if e.spark.len() >= 2 {
                                        sparkline_colored(ui, &e.spark, egui::vec2(90.0, 22.0), col);
                                    }
                                });
                                ui.allocate_ui_with_layout(egui::vec2(w_vol, row_h - 4.0), Layout::right_to_left(Align::Center), |ui| {
                                    let text = if e.volume > 0.0 { format!("{} div", fmt_rate(e.volume)) } else { "–".into() };
                                    ui.label(RichText::new(text).color(pal().text_dim).small());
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

    fn nav_button(&mut self, ui: &mut egui::Ui, page: Page) {
        let selected = self.page == page;
        let color = if selected { pal().gold_bright } else { pal().text };
        let btn = egui::Button::new("")
            .fill(if selected { pal().raised } else { Color32::TRANSPARENT })
            .stroke(if selected { Stroke::new(1.0_f32, pal().border) } else { Stroke::NONE })
            .min_size(egui::vec2(ui.available_width(), 25.0));
        let resp = ui.add(btn);
        let r = resp.rect;
        if selected {
            ui.painter().rect_filled(egui::Rect::from_min_size(r.min, egui::vec2(3.0, r.height())), 1.0, pal().gold);
        }
        self.page_icon(ui, page, egui::Rect::from_center_size(egui::pos2(r.left() + 18.0, r.center().y), egui::vec2(19.0, 19.0)), selected || resp.hovered());
        ui.painter().text(egui::pos2(r.left() + 34.0, r.center().y), egui::Align2::LEFT_CENTER, page.name(), egui::FontId::proportional(14.0), color);
        if resp.clicked() {
            self.page = page;
        }
    }

    /// Sound of the start animation: volume and the player's own file (dropped onto the window).
    fn start_sound_settings(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.checkbox(&mut self.draft.start_sound, "mit Sound");
            if self.draft.start_sound {
                let mut percent = (self.draft.start_volume * 100.0).round();
                theme::slider(ui, egui::Slider::new(&mut percent, 5.0..=100.0).step_by(5.0).suffix(" %"));
                self.draft.start_volume = percent / 100.0;
            }
        });
        if !self.draft.start_sound {
            return;
        }
        let own = crate::sound::own().is_some();
        ui.horizontal(|ui| {
            ui.label(theme::dim(if own { "Es spielt dein eigener Sound." } else { "Eigener Sound: mp3- oder wav-Datei auf dieses Fenster ziehen." }).small());
            if own && ui.small_button("Entfernen").on_hover_text("Wieder den eingebauten Sound nehmen").clicked() {
                crate::sound::remove_own();
                self.sound_note = None;
            }
        });
        if let Some(file) = ui.ctx().input(|i| i.raw.dropped_files.first().and_then(|f| f.path.clone())) {
            self.sound_note = Some(crate::sound::set_own(&file));
        }
        if let Some(Err(e)) = &self.sound_note {
            ui.label(RichText::new(e).color(BAD).small());
        }
    }

    /// The menu's right edge: drag it to change the menu width.
    fn nav_edge(&mut self, ui: &mut egui::Ui, nav: egui::Rect) {
        let zone = egui::Rect::from_x_y_ranges(nav.right() - 3.0..=nav.right() + 4.0, nav.y_range());
        let resp = ui.interact(zone, egui::Id::new("nav_edge"), Sense::drag());
        let active = resp.hovered() || resp.dragged();
        if active {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
        let line = if active { Stroke::new(2.0_f32, pal().gold) } else { Stroke::new(1.0_f32, pal().border) };
        ui.painter().vline(nav.right(), nav.y_range(), line);
        if resp.dragged() {
            if let Some(p) = resp.interact_pointer_pos() {
                self.nav_drag = Some((p.x - nav.left()).clamp(NAV_MIN, NAV_MAX));
            }
        } else if let Some(w) = self.nav_drag.take() {
            self.draft.nav_width = w.round();
            let ctx = ui.ctx().clone();
            self.apply_settings(&ctx);
        }
        if resp.double_clicked() {
            self.draft.nav_width = 196.0;
            let ctx = ui.ctx().clone();
            self.apply_settings(&ctx);
        }
    }

    /// A small picture for the page: an item of its mechanic, or a symbol.
    fn page_icon(&self, ui: &egui::Ui, page: Page, rect: egui::Rect, active: bool) {
        let url = page.item().and_then(|name| self.eco().and_then(|e| e.find(name).map(|i| i.icon.clone())));
        let color = if active { pal().gold } else { pal().border_bright };
        match url {
            Some(url) if self.icons.get(ui.ctx(), &url).is_some() => self.icons.paint(ui, &url, rect),
            _ if page == Page::Maps => clock_icon(ui.painter(), rect, color),
            _ if page == Page::Regex => lens_icon(ui.painter(), rect, color),
            _ if page == Page::Settings => {
                ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, "⚙", egui::FontId::proportional(17.0), color);
            }
            // overview, or the picture is still loading
            _ => diamond(ui.painter(), rect.center(), 5.0, if active { pal().gold } else { Color32::TRANSPARENT }, color),
        }
    }

    fn ui_overlay(&mut self, ui: &mut egui::Ui, view: View) {
        self.title_bar(ui, view.title(), true);
        egui::Frame::new().inner_margin(egui::Margin { right: 0, ..egui::Margin::same(12) }).show(ui, |ui| {
            page_scroll(ui, |ui| match view {
                View::PriceCheck => self.body_price(ui),
                View::Ritual => self.body_ritual(ui),
                View::Runes => self.body_runes(ui),
                View::Essences => self.body_essences(ui),
                View::Expedition => self.body_expedition(ui, false),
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
                    ui.horizontal(|ui| { dot(ui, pal().text_dim, false); ui.label(RichText::new("nicht gestartet").color(pal().text_dim).size(15.0)); });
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
                        ui.label(RichText::new(format!("1 div = {:.0} ex", e.ex_per_div)).color(pal().gold_bright).size(15.0));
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
                let mut h = s.hotkeys.clone();
                for (i, (page, desc)) in HOTKEYS.iter().enumerate() {
                    ui.horizontal(|ui| {
                        let (rect, _) = ui.allocate_exact_size(egui::vec2(20.0, 20.0), Sense::hover());
                        self.page_icon(ui, page.unwrap_or(Page::Overview), rect, false);
                        ui.label(RichText::new(hotkey_name(i)).color(pal().text));
                    });
                    key_badge(ui, hotkey_slot(&mut h, i));
                    ui.label(theme::dim(*desc));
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
        page_header(ui, self.page.name(), &self.hk(|h| &h.price_check), "Fahre im Spiel mit der Maus über ein Item und drücke den Hotkey. Das Item wird kopiert, Marktpreise kommen von poe.ninja, Rares werden live auf der offiziellen Trade-Seite gesucht.");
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

    fn page_settings(&mut self, ui: &mut egui::Ui) {
        ui.label(theme::gold_heading("Einstellungen"));
        ui.label(theme::dim("Änderungen werden sofort gespeichert."));
        ui.add_space(10.0);

        theme::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Allgemein").color(pal().gold));
            egui::Grid::new("general").num_columns(2).spacing([20.0, 8.0]).show(ui, |ui| {
                ui.label("Liga");
                self.league_combo(ui, "league_settings");
                ui.end_row();
                ui.label("Schriftgröße").on_hover_text("Gilt für dieses Fenster und alle Overlays. Wird beim Loslassen übernommen; das Fenster bleibt gleich groß.");
                ui.horizontal(|ui| {
                    let mut v = self.scale_drag.unwrap_or(self.draft.overlay_scale);
                    let r = theme::slider(
                        ui,
                        egui::Slider::new(&mut v, 0.7..=1.6)
                            .step_by(0.05)
                            .custom_formatter(|v, _| format!("{:.0} %", v * 100.0))
                            .custom_parser(|s| s.trim().trim_end_matches('%').trim().replace(',', ".").parse::<f64>().ok().map(|p| p / 100.0)),
                    );
                    if r.dragged() {
                        self.scale_drag = Some(v);
                    } else {
                        self.scale_drag = None;
                        self.draft.overlay_scale = v;
                    }
                    if ui.add_enabled((self.draft.overlay_scale - 1.0).abs() > 0.001, egui::Button::new("100 %").small()).clicked() {
                        self.draft.overlay_scale = 1.0;
                    }
                });
                ui.end_row();
                ui.label("Gold ab").on_hover_text("Ritual-Belohnungen und Stash-Ninja: ab diesem Wert golden hervorheben");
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
            ui.checkbox(&mut self.draft.advanced_copy, "Erweiterte Item-Beschreibung kopieren (Ctrl+Alt+C, zeigt Mod-Tiers)")
                .on_hover_text("Alt pinnt im Spiel auch den Tooltip an, die App löst ihn danach wieder. Aus: Alt wird gar nicht gedrückt, dafür fehlen beim Preis-Check die Mod-Tiers.");
            ui.checkbox(&mut self.draft.hotkeys_only_in_game, "Hotkeys nur aktiv, wenn Path of Exile 2 im Vordergrund ist");
            ui.checkbox(&mut self.draft.start_minimized, "Im Tray starten (ohne Dashboard)");
            ui.horizontal(|ui| {
                ui.checkbox(&mut self.draft.start_animation, "Startanimation");
                if ui.small_button("▶ Ansehen").clicked() {
                    self.splash = Some(splash::Splash::new(self.draft.start_sound.then_some(self.draft.start_volume)));
                }
            });
            if self.draft.start_animation {
                ui.indent("start_sound", |ui| self.start_sound_settings(ui));
            }
            ui.checkbox(&mut self.draft.check_updates, "Beim Start nach Updates suchen");
            ui.checkbox(&mut self.draft.debug_captures, "Screenshots von Scans speichern (für die Kalibrierung)");
        });
        ui.add_space(10.0);

        theme::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Farben").color(pal().gold));
            color_rows(ui, &mut self.draft.colors, &mut self.draft.personal_colors);
        });
        ui.add_space(10.0);

        theme::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Hotkeys").color(pal().gold));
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
        });
        ui.add_space(10.0);

        theme::card().show(ui, |ui| {
            ui.label(RichText::new("Daten").color(pal().gold));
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
                    let taken = (0..HOTKEYS.len())
                        .filter(|&j| j != row)
                        .find(|&j| Hotkey::parse(hotkey_slot(&mut self.draft.hotkeys, j)).is_ok_and(|o| o == hk));
                    self.hk_msg = Some(match (hk.validate(), taken) {
                        (Err(e), _) => (row, format!("{}: {e}", hk.label()), true),
                        (_, Some(j)) => (row, format!("{} ist schon für {} belegt", hk.label(), hotkey_name(j)), true),
                        _ => {
                            *hotkey_slot(&mut self.draft.hotkeys, row) = text;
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
            for (i, (_, hint)) in HOTKEYS.iter().enumerate() {
                ui.vertical(|ui| {
                    ui.set_min_width(190.0);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.add(egui::Label::new(RichText::new(hotkey_name(i)).color(pal().text)).extend());
                    ui.add(egui::Label::new(theme::dim(*hint).small()).extend());
                });

                let recording = self.hk_record.is_some_and(|(r, _)| r == i);
                let value = hotkey_slot(&mut self.draft.hotkeys, i).clone();
                let (text, color, stroke) = if recording {
                    let (c, s, a) = hotkeys::held_modifiers();
                    let mut t = String::new();
                    for (on, m) in [(c, "Ctrl + "), (s, "Shift + "), (a, "Alt + ")] {
                        if on {
                            t.push_str(m);
                        }
                    }
                    t.push_str("Taste drücken…");
                    (t, pal().gold_bright, pal().gold)
                } else if value.trim().is_empty() {
                    ("aus".to_string(), pal().text_dim, pal().border)
                } else {
                    match Hotkey::parse(&value) {
                        Ok(hk) => (hk.label(), pal().text, pal().border_bright),
                        Err(_) => (value.clone(), BAD, BAD),
                    }
                };
                let badge = egui::Frame::new()
                    .fill(pal().bg)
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
                            hotkey_slot(&mut self.draft.hotkeys, i).clear();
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
        let market = ecor.and_then(|e| e.find_item(&p.item)).cloned();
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
            if p.item.rarity == item::Rarity::Rare { pal().gold_bright } else { rarity_color(p.item.rarity) },
        );
        if two {
            painter.text(egui::pos2(rect.center().x + 10.0, cy + 10.0), egui::Align2::CENTER_CENTER, p.item.base.to_uppercase(), egui::FontId::proportional(13.0), pal().gold);
        }

        // ---- currency rates: 1 [div] -> [ex] 105.7 -> [chaos] 21.5
        if let Some(e) = ecor {
            centered_row(ui, "rates", |ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                ui.label(RichText::new("1").color(pal().text));
                currency_icon_or_text(ui, icons, ecor, "divine", 18.0);
                arrow(ui, 14.0, pal().text_dim);
                currency_icon_or_text(ui, icons, ecor, "exalted", 18.0);
                ui.label(RichText::new(format!("{:.1}", e.ex_per_div)).color(pal().text));
                arrow(ui, 14.0, pal().text_dim);
                currency_icon_or_text(ui, icons, ecor, "chaos", 18.0);
                ui.label(RichText::new(format!("{:.1}", e.chaos_per_div)).color(pal().text));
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
                        arrow(ui, 20.0, pal().gold);
                        match hero {
                            Some(v) => {
                                let (amount, cur) = price_parts(v, ex_per_div);
                                let r = ui.scope(|ui| price_label(ui, icons, ecor, &amount, cur, 28.0, pal().gold_bright)).response;
                                if let Some(e) = ecor {
                                    r.on_hover_text(price_equivalents(e, v));
                                }
                            }
                            None if matches!(p.trade, TradeState::Loading) || !p.filters_ready => {
                                ui.spinner();
                            }
                            None if p.item.is_stackable() => {
                                let text = if ecor.is_some() { "zurzeit kein Kurs" } else { "Preise werden geladen…" };
                                ui.label(RichText::new(text).color(pal().text_dim).size(16.0))
                                    .on_hover_text("poe.ninja führt für dieses Item gerade keinen Kurs, es wird also kaum gehandelt.");
                            }
                            None => {
                                ui.label(RichText::new("kein Preis gefunden").color(pal().text_dim).size(16.0));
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
                                ui.label(RichText::new("Meist eingestellt für").color(pal().text_dim).small());
                                ui.label(RichText::new(format!("{} ×", fmt_amount(amount))).color(pal().text).strong());
                                currency_icon_or_text(ui, icons, ecor, &cur, 16.0);
                                let name = trade::currency_name(&cur).unwrap_or(&cur);
                                ui.label(RichText::new(name).color(pal().text).small());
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
            ui.label(RichText::new(label).color(pal().text_dim).small());
            ui.label(RichText::new(value).color(col).strong());
            ui.add_space(8.0);
        };
        if pr.is_weapon() {
            centered_row(ui, "chips_dps", |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                chip(ui, pal().gold, "DPS", format!("{:.1}", pr.dps()), pal().gold_bright);
                if pr.pdps() > 0.0 {
                    chip(ui, pal().text, "pDPS", format!("{:.1}", pr.pdps()), pal().text);
                }
                if pr.edps() > 0.0 {
                    chip(ui, MAGIC, "eDPS", format!("{:.1}", pr.edps()), MAGIC);
                }
            });
        }
        centered_row(ui, "chips", |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if let Some(a) = pr.aps {
                chip(ui, pal().text_dim, "APS", format!("{a:.2}"), pal().text);
            }
            if let Some(c) = pr.crit {
                chip(ui, pal().text_dim, "Krit", format!("{c:.1}%"), pal().text);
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
                chip(ui, pal().text_dim, "Block", format!("{b:.0}%"), pal().text);
            }
            if pr.sockets > 0 {
                chip(ui, pal().text_dim, "Sockets", pr.sockets.to_string(), pal().text);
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
                        p.corrupted = Some(p.item.corrupted);
                        trade::apply_margin(&mut p.filters, &mut p.equip, p.margin);
                    }
                    ui.vertical(|ui| {
                        ui.label(RichText::new(format!("Preis-Marge {:.0}%", p.margin * 100.0)).color(pal().text_dim).size(9.5));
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
            stripe = !stripe;
            corrupted_row(ui, stripe, &mut p.corrupted);
            for f in &mut p.equip {
                stripe = !stripe;
                let text = format!("{}: {}", f.label, fmt_amount(f.value));
                filter_row(ui, stripe, &mut f.enabled, "Basis", pal().text_dim, &text, pal().text, "Eigenschaft des Items (Equipment Filter)", Some(f.value), &mut f.margin, &mut f.min, &mut f.max, None);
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
        ui.label(RichText::new("EMPFOHLENER PREIS").color(pal().text_dim).size(10.5));
        match &p.trade {
            TradeState::Done(r) => {
                ui.horizontal(|ui| match estimate {
                    Some(v) => {
                        let (amount, cur) = price_parts(v, ex_per_div);
                        price_label(ui, icons, ecor, &amount, cur, 18.0, pal().gold_bright);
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
                            ui.label(RichText::new(format!("Trade-Limit: warte {s} s …")).color(pal().gold)).on_hover_text(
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
            if ui.add_enabled(!loading, egui::Button::new(RichText::new("Suchen").color(pal().gold_bright))).clicked() {
                do_search = true;
            }
            if ui.button("Trade öffnen").on_hover_text("Öffnet die Trade-Seite mit genau diesen Filtern").clicked() {
                let q = trade::build_query(&p.item, &p.filters, &p.equip, self.trade_status, p.exact_base, p.corrupted);
                let url = match &p.trade {
                    TradeState::Done(r) if !r.search_id.is_empty() && p.searched.as_ref() == Some(&q) => trade::trade_url(&league, &r.search_id),
                    _ => trade::query_link(&league, &q),
                };
                win::open_url(&url);
            }
            if ui.selectable_label(self.price_show_filters, "Trade Filters").clicked() {
                self.price_show_filters = !self.price_show_filters;
            }
            egui::ComboBox::from_id_salt("trade_status")
                .selected_text(trade::STATUS_OPTIONS.iter().find(|o| o.0 == self.trade_status).map_or("", |o| o.1))
                .width(104.0)
                .show_ui(ui, |ui| {
                    for (k, l) in trade::STATUS_OPTIONS {
                        if ui.selectable_label(self.trade_status == *k, *l).clicked() && self.trade_status != *k {
                            self.trade_status = k;
                            do_search = true;
                        }
                    }
                });
            if ui.selectable_label(self.price_show_history, "Verlauf").clicked() {
                self.price_show_history = !self.price_show_history;
            }
        });

        // ---- listings
        if let TradeState::Done(r) = &p.trade {
            if !r.listings.is_empty() {
                ui.add_space(6.0);
                egui::Grid::new("listings").num_columns(5).striped(true).spacing([14.0, 4.0]).show(ui, |ui| {
                    for h in ["PREIS", "ILVL", "QUALITÄT", "SOCKEL", "GELISTET"] {
                        ui.label(RichText::new(h).color(pal().text_dim).size(10.0));
                    }
                    ui.end_row();
                    for l in &r.listings {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 3.0;
                            price_label(ui, icons, ecor, &fmt_amount(l.amount), &l.currency, 13.0, pal().gold_bright);
                        })
                        .response
                        .on_hover_text(l.div.map(|d| format!("≈ {}", crate::economy::format_price(d, ex_per_div))).unwrap_or_default());
                        ui.label(RichText::new(l.ilvl.map_or("-".into(), |v| v.to_string())).color(pal().text));
                        ui.label(RichText::new(l.quality.map_or("-".into(), |v| format!("{v}%"))).color(pal().text));
                        ui.label(RichText::new(l.sockets.to_string()).color(pal().text));
                        ui.horizontal(|ui| {
                            dot(ui, if l.online { GOOD } else { pal().text_dim }, l.online);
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
        ui.label(RichText::new("VERLAUF").color(pal().text_dim).small());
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
    fn body_ritual(&mut self, ui: &mut egui::Ui) {
        if let Some((View::Ritual, note)) = &self.scan_note {
            ui.label(theme::dim(note));
        }
        let s = self.sh.settings();
        let threshold = s.ritual_threshold_ex;
        let overlay = self.view != View::Dashboard;

        if let Some((done, total)) = self.ritual_progress {
            ui.label(RichText::new("Lade Item-Icons (nur beim ersten Mal)…").color(pal().text));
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
            ui.label(RichText::new("Alle Omen-Preise").color(pal().gold));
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
            .fill(if hot { pal().tint(0.15) } else { pal().raised })
            .stroke(Stroke::new(1.0_f32, if hot { pal().gold } else { pal().border }))
            .corner_radius(6)
            .inner_margin(egui::Margin::same(8));
        frame.show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                self.icons.show(ui, &best.icon, 36.0);
                ui.vertical(|ui| {
                    let title = if uncertain { format!("Möglich: {}", best.name) } else { best.name.clone() };
                    ui.label(RichText::new(title).color(if hot { pal().gold_bright } else { pal().text }).strong());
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
                            ui.label(RichText::new(list.join(" · ")).color(pal().text_dim).small()).on_hover_text(format!(
                                "Dieses Unique gibt es auf {} Basen, die im Favours-Fenster gleich aussehen – daher die Spanne.\n\
                                 Welche Basis es ist, zeigt der Preis-Check: Maus aufs Item + {}.",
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
                                    ui.label(RichText::new(text).color(if hot { pal().gold_bright } else { pal().gold }).size(16.0).strong());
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
                            ui.label(RichText::new("poe.ninja").color(pal().text_dim).size(10.0));
                        }
                        let col = if *conf >= 70.0 { GOOD } else if *conf >= 55.0 { pal().gold } else { BAD };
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
            painter.rect_filled(r, 5.0, theme::badge_fill());
            painter.rect_stroke(
                r,
                5.0,
                Stroke::new(if is_best { 2.0_f32 } else { 1.0_f32 }, if is_best { pal().gold_bright } else { pal().border_bright }),
                egui::StrokeKind::Inside,
            );
            let (text, col) = match row.value_div {
                Some(v) => {
                    let about = if row.rough { "~" } else { "" };
                    (format!("{about}{}", crate::economy::format_price(v, ex_per_div)), if is_best { pal().gold_bright } else { pal().text })
                }
                None => ("?".to_string(), pal().text_dim),
            };
            painter.text(
                egui::pos2(r.left() + 8.0, r.center().y),
                egui::Align2::LEFT_CENTER,
                text,
                egui::FontId::proportional((h * 0.55).clamp(12.0, 17.0)),
                col,
            );
            let tip = match (&row.item, &row.gem) {
                (Some(it), _) => format!("{}x {} à {}", row.qty, it.name, crate::economy::format_price(it.div, ex_per_div)),
                (None, Some(g)) if g.support => format!("Support-Gem {}\n{}", g.name, row.note),
                (None, Some(g)) => format!("Skill-Gem {}, Level {}\n{}", g.name, g.level.max(1), row.note),
                (None, None) => format!("{}x {}\n{}", row.qty, row.ocr_name, row.note),
            };
            ui.interact(r, ui.id().with(("rune", i)), Sense::hover()).on_hover_text(tip);
        }
    }

    /// Transparent window over the stash tab and the inventory: a value badge on every item, and the value of
    /// all of them below.
    fn ui_essence_badges(&self, ui: &mut egui::Ui, scan: &crate::stash::StashScan, rect: win::Rect) {
        let ppp = ui.ctx().pixels_per_point();
        let ex_per_div = self.eco().map_or(100.0, |e| e.ex_per_div.max(1.0));
        let threshold = self.sh.settings.read().unwrap().ritual_threshold_ex as f64;
        let origin = ui.max_rect().min;
        let size = egui::vec2(scan.slot, scan.slot * 0.34) / ppp;
        for c in scan.badges() {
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
                        ex if ex >= threshold => (pal().gold_bright, pal().gold_bright),
                        ex if ex < 1.0 => (pal().text_dim, pal().border_bright),
                        _ => (pal().text, pal().border_bright),
                    };
                    (if c.rough { format!("~{value}") } else { value }, color, border)
                }
                None => ("?".to_string(), pal().text_dim, pal().border_bright),
            };
            let painter = ui.painter();
            painter.rect_filled(r, 3.0, theme::badge_fill());
            painter.rect_stroke(r, 3.0, Stroke::new(1.0_f32, border), egui::StrokeKind::Inside);
            painter.text(r.center(), egui::Align2::CENTER_CENTER, text, egui::FontId::proportional(size.y * 0.72), color);
        }
        // value of the whole tab and of the inventory; (x, y) = left end and middle on the screen
        let sum = |name: &str, value: f64, (x, y): (i32, i32)| {
            let painter = ui.painter();
            let value = self.eco().map_or(String::new(), |e| e.format(value));
            let galley = painter.layout_no_wrap(format!("{name}: {value}"), egui::FontId::proportional(size.y * 0.95), pal().gold_bright);
            let left = origin + egui::vec2((x - rect.x) as f32, (y - rect.y) as f32) / ppp;
            let box_size = galley.size() + egui::vec2(16.0, 8.0);
            let r = egui::Rect::from_min_size(left - egui::vec2(0.0, box_size.y / 2.0), box_size);
            painter.rect_filled(r, 4.0, theme::badge_fill());
            painter.rect_stroke(r, 4.0, Stroke::new(1.0_f32, pal().gold), egui::StrokeKind::Inside);
            painter.galley(r.min + egui::vec2(8.0, 4.0), galley, pal().gold_bright);
        };
        if !scan.cells.is_empty() {
            sum(scan.title(), scan.total(), scan.label);
        }
        if !scan.inventory.is_empty() {
            sum("Inventar", crate::stash::sum(&scan.inventory), scan.inventory_label);
        }
    }

    fn body_essences(&mut self, ui: &mut egui::Ui) {
        let league = self.sh.settings().league;
        if self.stash_values.as_ref().map_or(true, |(l, _)| *l != league) {
            self.stash_values = Some((league.clone(), crate::stash::load_values(&league)));
        }
        let hotkey = self.sh.settings().hotkeys.essences;
        if let Some((Err(e), _)) = &self.essences {
            ui.label(RichText::new(e).color(BAD));
            ui.add_space(6.0);
        }
        let Some(eco) = self.eco() else {
            ui.label(theme::dim("Lade Marktpreise…"));
            return;
        };

        // the stash at a glance
        let mut remove = None;
        if let Some((_, values)) = &self.stash_values {
            theme::card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                let total: f64 = values.iter().map(|v| v.div).sum();
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Deine Truhe").color(pal().gold));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(RichText::new(eco.format(total)).color(pal().gold_bright).size(19.0));
                    });
                });
                if values.is_empty() {
                    ui.label(theme::dim(format!("Noch nichts bewertet. Öffne einen Truhen-Tab und drücke {hotkey}: sein Wert steht danach hier.")));
                    return;
                }
                let mut order: Vec<usize> = (0..values.len()).collect();
                order.sort_by(|a, b| values[*b].div.total_cmp(&values[*a].div));
                let most = values.iter().map(|v| v.div).fold(0.0, f64::max).max(1e-9);
                let now = crate::http::now_secs();
                egui::Grid::new("stash_values").num_columns(6).spacing([16.0, 5.0]).striped(true).show(ui, |ui| {
                    for title in ["Tab", "Wert", "", "Items", "Stand", ""] {
                        ui.label(theme::dim(title).small());
                    }
                    ui.end_row();
                    for i in order {
                        let v = &values[i];
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&v.tab).color(pal().text));
                            if !v.page.is_empty() && !v.page.eq_ignore_ascii_case(&v.tab) {
                                ui.label(theme::dim(&v.page).small());
                            }
                        });
                        ui.label(RichText::new(eco.format(v.div)).color(pal().gold_bright));
                        // how big a part of the stash this is
                        let (r, _) = ui.allocate_exact_size(egui::vec2(110.0, 8.0), Sense::hover());
                        ui.painter().rect_filled(r, 3.0, pal().bg);
                        let part = egui::Rect::from_min_size(r.min, egui::vec2(r.width() * (v.div / most) as f32, r.height()));
                        ui.painter().rect_filled(part, 3.0, pal().gold);
                        ui.label(theme::dim(v.items.to_string()));
                        ui.label(theme::dim(ago(now.saturating_sub(v.at))));
                        if ui.small_button("×").on_hover_text("Aus der Übersicht entfernen").clicked() {
                            remove = Some(i);
                        }
                        ui.end_row();
                    }
                });
                ui.label(theme::dim(format!("Werte zum Kurs beim letzten Ansehen. Zum Aktualisieren den Tab öffnen und {hotkey} drücken.")).small());
            });
        }
        if let (Some(i), Some((_, values))) = (remove, &mut self.stash_values) {
            values.remove(i);
            crate::stash::save_values(&league, values);
        }

        // what is worth the most in the tab looked at last
        let last = self.essences.as_ref().and_then(|(r, _)| r.as_ref().ok());
        for (name, cells) in last.iter().flat_map(|scan| [("Inventar", &scan.inventory), (scan.title(), &scan.owned)]) {
            let mut found: Vec<&crate::stash::StashCell> = cells.iter().filter(|c| c.item.is_some()).collect();
            if found.is_empty() {
                continue;
            }
            found.sort_by(|a, b| b.value().total_cmp(&a.value()));
            ui.add_space(6.0);
            theme::card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(format!("Zuletzt bewertet: {name} ({})", eco.format(crate::stash::sum(cells)))).color(pal().gold));
                egui::Grid::new(("stash_found", name)).num_columns(4).spacing([16.0, 2.0]).show(ui, |ui| {
                    for c in found.iter().take(12) {
                        ui.label(theme::dim(c.count.map_or("?".to_string(), |n| format!("{n}×"))));
                        ui.label(&c.name);
                        let each = c.item.as_ref().map_or(0.0, |i| i.div);
                        ui.label(theme::dim(format!("{}{}", if c.rough { "~" } else { "" }, eco.format(each))));
                        ui.label(RichText::new(eco.format(c.value())).color(pal().gold_bright));
                        ui.end_row();
                    }
                });
                if found.len() > 12 {
                    let rest: f64 = found[12..].iter().map(|c| c.value()).sum();
                    ui.label(theme::dim(format!("… und {} weitere für {}", found.len() - 12, eco.format(rest))).small());
                }
            });
        }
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
                        .fill(if hot { pal().tint(0.15) } else { Color32::TRANSPARENT })
                        .corner_radius(4)
                        .inner_margin(egui::Margin::symmetric(4, 1));
                    frame.show(ui, |ui| {
                        ui.set_height(row_h - 4.0);
                        ui.horizontal_centered(|ui| {
                            self.icons.show(ui, &e.icon, 24.0);
                            ui.label(RichText::new(&e.name).color(if hot { pal().gold_bright } else { pal().text }));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(RichText::new(eco.format(e.div)).color(if hot { pal().gold_bright } else { pal().gold }).strong());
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
                ui.label(RichText::new("Keine Modifier erkannt.").color(pal().text));
                ui.label(theme::dim("Ist das Auswahlfenster offen und nicht verdeckt? Tipp: In den Einstellungen „Screenshots von Scans speichern“ aktivieren und mir den Screenshot schicken."));
            }
            Some(Ok(hits)) => {
                for h in hits {
                    theme::card().show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        if let Some(m) = &h.matched {
                            ui.horizontal(|ui| {
                                let affix = if m.affix == "prefix" { "Präfix" } else { "Suffix" };
                                ui.label(RichText::new(affix).color(pal().text_dim).small());
                                let col = match m.tier {
                                    1 => pal().gold_bright,
                                    2 => pal().gold,
                                    _ => pal().text,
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
                            ui.label(RichText::new(&r.notable).color(pal().gold_bright));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if let Some(c) = cost(r) {
                                    ui.label(RichText::new(crate::economy::format_price(c, ex_per_div)).color(pal().gold).strong());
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
        egui::Window::new(RichText::new("Update verfügbar").color(pal().gold_bright))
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
                        ui.label(RichText::new("WAS IST NEU").color(pal().text_dim).size(10.5));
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
                        if ui.add(egui::Button::new(RichText::new("  Ja  ").strong()).fill(pal().tint(0.3))).clicked() {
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
            let s = self.sh.settings();
            if s.start_minimized {
                self.sh.hide();
            } else if s.start_animation {
                self.splash = Some(splash::Splash::new(s.start_sound.then_some(s.start_volume)));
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
        if let Some(splash) = &mut self.splash {
            // only over the main window: a hotkey's overlay has to be readable at once
            if view != View::Dashboard || !splash.show(ctx) {
                self.splash = None;
            }
        }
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
    ("Forgemarks", "Conquerors"),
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

/// Page of a category on poe.ninja.
fn ninja_slug(category: &str) -> String {
    match category {
        "Abyss" => "abyssal-bones".into(),
        "Ritual" => "omens".into(),
        "Delirium" => "liquid-emotions".into(),
        "Breach" => "breach-catalyst".into(),
        "Forgemarks" => "forgemarks-and-bloodmarks".into(),
        c => kebab(c),
    }
}

/// "UncutGems" -> "uncut-gems"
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
            (Action::RitualLoot, h.ritual_loot.as_str()),
            (Action::RevealMods, h.reveal_mods.as_str()),
            (Action::RuneRewards, h.rune_rewards.as_str()),
            (Action::Essences, h.essences.as_str()),
            (Action::Expedition, h.expedition.as_str()),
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

/// Colour settings: ready-made sets and one picker per colour.
fn color_rows(ui: &mut egui::Ui, p: &mut Palette, personal: &mut Option<Palette>) {
    let is_preset = |p: &Palette| theme::PRESETS.iter().any(|(_, q)| q == p);
    // own colours from before there was a place for them
    if personal.is_none() && !is_preset(p) {
        *personal = Some(*p);
    }
    // every button shows its own colours
    let button = |ui: &mut egui::Ui, name: &str, q: &Palette, active: bool| {
        let stroke = if active { Stroke::new(2.0_f32, q.gold_bright) } else { Stroke::new(1.0_f32, q.border) };
        let name = if active { format!("✔ {name}") } else { name.to_string() };
        ui.add(egui::Button::new(RichText::new(name).color(q.gold_bright)).fill(q.raised).stroke(stroke)).clicked()
    };
    ui.horizontal_wrapped(|ui| {
        let q = personal.unwrap_or(*p);
        if button(ui, "Persönlich", &q, *personal == Some(*p)) {
            *personal = Some(q);
            *p = q;
        }
        ui.label(theme::dim("Deine eigenen Farben. Sie bleiben gespeichert, auch wenn du ein anderes Farbset wählst.").small());
    });
    ui.horizontal_wrapped(|ui| {
        for (name, preset) in &theme::PRESETS {
            if button(ui, name, preset, p == preset && *personal != Some(*p)) {
                *p = *preset;
            }
        }
    });
    ui.add_space(4.0);
    let before = *p;
    egui::Grid::new("colors").num_columns(6).spacing([12.0, 8.0]).show(ui, |ui| {
        let rows = [
            [("Schrift", &mut p.text), ("Nebentext", &mut p.text_dim), ("Überschriften, Preise", &mut p.gold)],
            [("Hervorhebung", &mut p.gold_bright), ("Rahmen", &mut p.border), ("Rahmen außen", &mut p.border_bright)],
            [("Titelleiste, Felder", &mut p.bg), ("Fenster", &mut p.panel), ("Karten, Knöpfe", &mut p.raised)],
        ];
        for row in rows {
            for (name, color) in row {
                // the frame keeps dark colours visible on the dark card
                egui::Frame::new().stroke(Stroke::new(1.0_f32, pal().text_dim)).corner_radius(4).inner_margin(1).show(ui, |ui| {
                    // take over only what the user changed, not the picker's rounding
                    let mut c = *color;
                    if egui::color_picker::color_edit_button_srgba(ui, &mut c, egui::color_picker::Alpha::Opaque).changed() {
                        *color = c;
                    }
                });
                ui.label(theme::dim(name));
            }
            ui.end_row();
        }
    });
    theme::follow_changes(personal, before, *p);
    if *personal != Some(*p) && !is_preset(p) {
        ui.horizontal_wrapped(|ui| {
            ui.label(theme::dim("Geändertes Farbset, noch nicht in „Persönlich“."));
            if ui.button(RichText::new("Als „Persönlich“ speichern").color(pal().gold_bright)).clicked() {
                *personal = Some(*p);
            }
        });
    }
    if p.text_contrast() < 3.0 {
        ui.label(RichText::new("Die Schrift hebt sich kaum vom Hintergrund ab. Wähle eine hellere Schrift oder einen anderen Hintergrund.").color(BAD));
    }
}

/// Scrolls a whole page; its bar stands in the right margin (`SCROLL_BAR`) instead of on top of the content.
fn page_scroll(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    let inner = std::mem::take(&mut ui.spacing_mut().scroll.floating_allocated_width);
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        // always the same width, so nothing moves when the bar appears
        ui.set_max_width(ui.available_width() - theme::SCROLL_BAR);
        ui.spacing_mut().scroll.floating_allocated_width = inner;
        add(ui);
    });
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
        .fill(pal().bg)
        .stroke(Stroke::new(1.0_f32, pal().border_bright))
        .corner_radius(4)
        .inner_margin(egui::Margin::symmetric(6, 1))
        .show(ui, |ui| {
            ui.label(RichText::new(if key.is_empty() { "–" } else { key }).color(pal().gold_bright).monospace().size(12.0));
        });
}

fn empty_state(ui: &mut egui::Ui, text: &str) {
    ui.add_space(30.0);
    ui.vertical_centered(|ui| {
        let (r, _) = ui.allocate_exact_size(egui::vec2(28.0, 28.0), Sense::hover()); diamond(ui.painter(), r.center(), 10.0, pal().raised, pal().border_bright);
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

/// "vor 12 min", "vor 3 h", "vor 2 Tagen"
fn ago(secs: u64) -> String {
    match secs {
        0..=89 => "gerade eben".into(),
        90..=5399 => format!("vor {} min", (secs + 30) / 60),
        5400..=86399 => format!("vor {} h", (secs + 1800) / 3600),
        86400..=172799 => "vor 1 Tag".into(),
        _ => format!("vor {} Tagen", secs / 86400),
    }
}

/// A small clock (map tracker).
fn clock_icon(p: &egui::Painter, rect: egui::Rect, color: Color32) {
    let c = rect.center();
    let r = rect.width() * 0.36;
    let st = Stroke::new(1.6_f32, color);
    p.circle_stroke(c, r, st);
    p.line_segment([c, c + egui::vec2(0.0, -r * 0.7)], st);
    p.line_segment([c, c + egui::vec2(r * 0.5, r * 0.15)], st);
    p.line_segment([c + egui::vec2(-r * 0.35, -r - 2.5), c + egui::vec2(r * 0.35, -r - 2.5)], st);
}

/// A small magnifying glass (regex builder).
fn lens_icon(p: &egui::Painter, rect: egui::Rect, color: Color32) {
    let c = rect.center() - egui::vec2(1.5, 1.5);
    let r = rect.width() * 0.27;
    p.circle_stroke(c, r, Stroke::new(1.6_f32, color));
    p.line_segment([c + egui::vec2(r * 0.75, r * 0.75), c + egui::vec2(r * 1.9, r * 1.9)], Stroke::new(2.2_f32, color));
}

/// Group heading in the menu: spaced gold capitals.
fn nav_heading(ui: &mut egui::Ui, text: &str) {
    let spaced: String = text.chars().flat_map(|c| [c, '\u{2009}']).collect();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 16.0), Sense::hover());
    let p = ui.painter();
    let galley = p.layout_no_wrap(spaced.trim_end().to_string(), egui::FontId::proportional(12.0), pal().gold);
    p.galley(egui::pos2(rect.left() + 3.0, rect.bottom() - galley.size().y), galley, pal().gold);
}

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
        let bg = if matches!(kind, IconKind::Close) { Color32::from_rgb(120, 40, 30) } else { pal().hover() };
        ui.painter().rect_filled(rect, 4.0, bg);
    }
    let col = if hovered { pal().gold_bright } else { pal().text };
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
        let text_h = ui.fonts(|f| f.layout(text.to_string(), egui::FontId::proportional(12.0), pal().text, mid_w).size().y);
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
                let col = if *enabled { text_col } else { pal().text_dim };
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
                        ui.label(RichText::new(format!("{pct:.0}%")).color(pal().text_dim).size(9.5));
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
            ui.label(RichText::new(h).color(pal().gold).strong());
        } else if let Some(item) = plain.trim_start().strip_prefix("- ").or_else(|| plain.trim_start().strip_prefix("* ")) {
            ui.horizontal_wrapped(|ui| {
                ui.add_space(if plain.starts_with(' ') { 14.0 } else { 2.0 });
                dot(ui, pal().gold, true);
                ui.add(egui::Label::new(RichText::new(item).color(pal().text).size(12.5)).wrap());
            });
        } else if plain.trim().is_empty() {
            ui.add_space(2.0);
        } else {
            ui.add(egui::Label::new(RichText::new(plain).color(pal().text).size(12.5)).wrap());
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
    p.rect_filled(rail, 1.5, pal().border);
    let (fill, knob) = if enabled { (pal().gold, pal().gold_bright) } else { (pal().border_bright, pal().text_dim) };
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
        pal().text_dim,
    );
    for (x, t) in [(min_c, "MIN"), (max_c, "MAX"), (tier_c, "TIER")] {
        p.text(egui::pos2(x, y), egui::Align2::CENTER_CENTER, t, font.clone(), pal().gold);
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
    p.rect_stroke(rect, 3.0, Stroke::new(1.0_f32, pal().border), egui::StrokeKind::Inside);
    if let Some(t) = tier {
        let col = match t {
            1 => pal().gold_bright,
            2 => GOOD,
            _ => pal().text,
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
            ui.label(RichText::new(trade::currency_label(cur)).color(pal().text_dim).size(size * 0.6));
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
    child.painter().text(tr.left_center(), egui::Align2::LEFT_CENTER, "Typ", egui::FontId::proportional(11.0), pal().text_dim);
    child.label(RichText::new(text).color(if *exact { pal().text } else { pal().gold_bright }));
    child.with_layout(Layout::right_to_left(Align::Center), |ui| {
        let label = if *exact { "nur diese Basis" } else { "alle Basen" };
        ui.label(RichText::new(label).color(pal().text_dim).small());
    });
}

/// Corrupted items only, others only, or both.
fn corrupted_row(ui: &mut egui::Ui, stripe: bool, corrupted: &mut Option<bool>) {
    let fill = if stripe { Color32::from_rgba_unmultiplied(255, 255, 255, 6) } else { Color32::TRANSPARENT };
    egui::Frame::new().fill(fill).corner_radius(3.0).inner_margin(egui::Margin::symmetric(4, 1)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.set_min_height(22.0);
            let (tag, _) = ui.allocate_exact_size(egui::vec2(68.0, 22.0), Sense::hover());
            ui.painter().text(tag.right_center() - egui::vec2(8.0, 0.0), egui::Align2::RIGHT_CENTER, "Zustand", egui::FontId::proportional(10.5), pal().text_dim);
            ui.label(RichText::new("Corrupted").color(if *corrupted == Some(true) { BAD } else { pal().text }).size(12.0));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                for (c, name, hint) in [(None, "egal", "Beides suchen"), (Some(false), "nein", "Nur Items, die nicht corrupted sind"), (Some(true), "ja", "Nur corrupted Items")] {
                    if ui.selectable_label(*corrupted == c, RichText::new(name).size(12.0)).on_hover_text(hint).clicked() {
                        *corrupted = c;
                    }
                }
            });
        });
    });
}

fn mod_kind_label(kind: item::ModKind, affix: Option<&'static str>, unique: bool) -> (&'static str, Color32) {
    use item::ModKind::*;
    match kind {
        Explicit if !unique && affix.is_some() => (affix.unwrap(), if affix == Some("Prefix") { Color32::from_rgb(140, 170, 255) } else { Color32::from_rgb(150, 210, 160) }),
        Implicit => ("Implicit", pal().text_dim),
        Rune => ("Rune", Color32::from_rgb(200, 120, 200)),
        Enchant => ("Enchant", Color32::from_rgb(180, 180, 255)),
        Desecrated => ("Desecr.", DESECRATED),
        Fractured => ("Fractured", Color32::from_rgb(200, 170, 110)),
        Crafted => ("Crafted", Color32::from_rgb(180, 220, 255)),
        Skill => ("Skill", GEM),
        Explicit if unique => ("Unique", UNIQUE),
        Explicit => ("Mod", pal().text_dim),
    }
}

/// Small 7-day trend line.
fn sparkline(ui: &mut egui::Ui, data: &[f64], size: egui::Vec2) {
    sparkline_colored(ui, data, size, pal().gold);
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
