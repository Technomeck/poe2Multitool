//! "Regex-Ersteller": a search for the stash (waystones, tablets), simple by strictness or "Pro" value by value.

use super::{key_badge, App};
use crate::icons::Icons;
use crate::regex::{bad, build, full, hints, limits, make_possible, share, skill_icon, Built, Choice, Danger, Group, Kind, Mod, Rating, Reason, Revives, Switch, DATA, LEVELS, MAX_LEN, MAX_TIER, USES, VALUES};
use crate::theme::{self, *};
use crate::win;
use eframe::egui::{self, Align, Align2, Color32, FontId, Layout, RichText, Sense, Stroke};
use std::time::{Duration, Instant};

/// Mechanics in the order of the page.
const MECHANICS: [&str; 9] = ["abyss", "breach", "ritual", "delirium", "expedition", "temple", "irradiated", "overseer", "allgemein"];

const LEVEL_NAMES: [&str; 5] = ["fast alles", "locker", "mittel", "streng", "nur das Beste"];

#[derive(Default)]
pub(super) struct RegexPage {
    /// what was copied last, and when
    copied: Option<(Copied, Instant)>,
    /// hits of 100 waystones and the end of each slider, worked out for this choice
    share: Option<(Choice, f64, [u32; 5])>,
}

impl RegexPage {
    /// (hits of 100 waystones, how far each slider goes)
    fn stones(&mut self, c: &Choice) -> (f64, [u32; 5]) {
        match &self.share {
            Some((of, share, limits)) if of == c => (*share, *limits),
            _ => {
                let (share, limits) = (share(c), limits(c));
                self.share = Some((c.clone(), share, limits));
                (share, limits)
            }
        }
    }
}

/// Width of `n` tiles next to each other, or of half as many if they get too narrow.
fn tile_width(ui: &egui::Ui, n: usize, min: f32, max: f32) -> f32 {
    let gap = 6.0;
    let fit = |n: usize| ((ui.available_width() - gap * (n - 1) as f32) / n as f32).floor();
    let w = if fit(n) >= min { fit(n) } else { fit(n.div_ceil(2)) };
    w.clamp(min.min(w.max(40.0)), max)
}

#[derive(Clone, Copy, PartialEq)]
enum Copied {
    Good,
    Bad,
}

/// Symbols in the order of `VALUES`.
const VALUE_SYMBOLS: [&str; 5] = ["💎", "👥", "⭐", "💪", "🗺"];

/// "2026-12-31" -> "31.12.2026"
fn german(date: &str) -> String {
    date.split('-').rev().collect::<Vec<_>>().join(".")
}

/// Why a mod is rated like this, where that comes from, and what is uncertain about it.
fn reason(ui: &mut egui::Ui, r: &Reason) {
    if !r.why.is_empty() {
        ui.label(&r.why);
    }
    if let Some(u) = &r.unsure {
        ui.label(RichText::new(format!("Unsicher: {u}")).color(pal().gold));
    }
    for s in r.sources.iter().filter_map(|s| DATA.sources.get(s)) {
        ui.label(theme::dim(format!("{} (Patch {}, {})", s.name, s.patch, german(&s.date))).small());
    }
}

fn mod_tip(ui: &mut egui::Ui, m: &Mod, rated: Option<&Reason>) {
    ui.set_max_width(420.0);
    m.text.iter().for_each(|l| {
        ui.label(RichText::new(l).color(MAGIC));
    });
    let gives: Vec<String> = m.gives.all().iter().zip(VALUES).filter(|(v, _)| **v > 0).map(|(v, (name, ..))| format!("+{v} % {name}")).collect();
    if !gives.is_empty() {
        ui.label(format!("Bringt {}", gives.join(", ")));
    }
    reason(ui, rated.unwrap_or(&m.reason));
}

fn danger_name(d: Option<Danger>) -> (&'static str, Color32) {
    match d {
        Some(Danger::Deadly) => ("tödlich", BAD),
        Some(Danger::Dangerous) => ("gefährlich", Color32::from_rgb(232, 150, 84)),
        Some(Danger::Annoying) => ("lästig", Color32::from_rgb(214, 196, 110)),
        None => ("nur für manche Builds ein Problem", pal().text_dim),
    }
}

fn rating_name(r: Option<Rating>) -> (&'static str, Color32) {
    match r {
        Some(Rating::Top) => ("top", pal().gold_bright),
        Some(Rating::Gut) => ("gut", GOOD),
        Some(Rating::Okay) => ("okay", pal().text),
        None => ("egal", pal().text_dim),
    }
}

/// What lights up, in plain words.
fn wanted(c: &Choice) -> String {
    match c.kind {
        Kind::Waystones => {
            let tier = if c.pro { c.stone.tier } else { c.tier() };
            let mut s = match tier {
                0 | 1 => "Waystones jedes Tiers".to_string(),
                MAX_TIER => format!("Waystones Tier {MAX_TIER}"),
                t => format!("Waystones ab Tier {t}"),
            };
            let mut need: Vec<String> = Vec::new();
            need.extend(c.minimum().all().iter().zip(VALUES).filter(|(v, _)| **v > 0).map(|(v, (name, ..))| format!("{v} %+ {name}")));
            match c.revives() {
                Some(0) => need.push("0 Revives".into()),
                Some(r) => need.push(format!("mindestens {r} Revives")),
                None => {}
            }
            if c.pro {
                match c.stone.corrupted {
                    Some(true) => s += ", corrupted",
                    Some(false) => s += ", nicht corrupted",
                    None => {}
                }
            }
            if !need.is_empty() {
                s += &format!(" mit {}", need.join(", "));
            }
            s
        }
        Kind::Tablets => {
            // "Allgemein" stands for every type
            let name = c.mechanic().filter(|_| c.mechanic != "allgemein").map_or(String::new(), |m| format!("{} ", m.label));
            if c.pro {
                let uses = if c.tablet.uses > 0 { format!(" mit mindestens {} Uses", c.tablet.uses) } else { String::new() };
                let mods = if c.tablet.all { "allen diesen Mods" } else { "mindestens einem dieser Mods" };
                return format!("{name}Tablets{uses}{} {mods}", if uses.is_empty() { " mit" } else { " und" });
            }
            match c.level() {
                1 => format!("Alle {name}Tablets"),
                5 => format!("{name}Tablets mit Item Rarity und mindestens einem dieser Mods"),
                _ => format!("{name}Tablets mit mindestens einem dieser Mods"),
            }
        }
    }
}

/// The mods of the result as a flowing list with tooltips.
fn mod_list(ui: &mut egui::Ui, c: &Choice, mods: &[&'static Mod]) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
        for m in mods {
            let color = match c.kind {
                Kind::Waystones => danger_name(m.danger).1,
                Kind::Tablets => rating_name(c.rating(&m.id)).1,
            };
            let rated = c.reason(&m.id);
            // a button, because a frame would not wrap to the next line
            let chip = egui::Button::new(RichText::new(&m.de).color(color).small()).fill(pal().bg).stroke(egui::Stroke::new(1.0_f32, pal().border));
            ui.add(chip.sense(Sense::hover()).wrap_mode(egui::TextWrapMode::Extend)).on_hover_ui(|ui| mod_tip(ui, m, rated));
        }
    });
}

/// A picture with a name below, to pick what to look for.
fn tile(ui: &mut egui::Ui, icons: &Icons, url: &str, name: &str, on: bool, width: f32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, 70.0), Sense::click());
    let fill = if on { pal().raised } else if resp.hovered() { pal().panel } else { pal().bg };
    let line = if on { Stroke::new(1.5_f32, pal().gold) } else { Stroke::new(1.0_f32, pal().border) };
    ui.painter().rect(rect.shrink(1.0), 6.0, fill, line, egui::StrokeKind::Inside);
    icons.paint(ui, url, egui::Rect::from_center_size(rect.center_top() + egui::vec2(0.0, 28.0), egui::vec2(40.0, 40.0)));
    let color = if on { pal().gold_bright } else { pal().text };
    // long names get smaller instead of leaving the tile
    let long = ui.painter().layout_no_wrap(name.to_string(), FontId::proportional(12.5), color).rect.width();
    let size = (12.5 * (width - 8.0) / long).clamp(8.5, 12.5);
    ui.painter().text(rect.center_bottom() - egui::vec2(0.0, 12.0), Align2::CENTER_CENTER, name, FontId::proportional(size), color);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A switch: what disturbs the build, and how the app knows.
fn chip(ui: &mut egui::Ui, name: &str, why: &str, on: bool) -> egui::Response {
    let mut text = egui::text::LayoutJob::default();
    let part = |size: f32, color: Color32| egui::TextFormat { font_id: FontId::proportional(size), color, valign: Align::Center, ..Default::default() };
    if on {
        text.append("✖", 0.0, part(13.0, BAD));
    }
    text.append(name, if on { 6.0 } else { 0.0 }, part(14.0, if on { pal().gold_bright } else { pal().text }));
    if !why.is_empty() {
        text.append(why, 8.0, part(11.5, pal().text_dim));
    }
    let line = if on { Stroke::new(1.5_f32, pal().gold) } else { Stroke::new(1.0_f32, pal().border) };
    let button = egui::Button::new(text).fill(if on { pal().raised } else { pal().bg }).stroke(line).corner_radius(6).min_size(egui::vec2(0.0, 30.0));
    ui.add(button.wrap_mode(egui::TextWrapMode::Extend)).on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// One half of the big switch between the two modes.
fn mode_button(ui: &mut egui::Ui, symbol: &str, name: &str, hint: &str, on: bool, width: f32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, 46.0), Sense::click());
    let fill = if on { pal().raised } else if resp.hovered() { pal().panel } else { pal().bg };
    let line = if on { Stroke::new(1.5_f32, pal().gold) } else { Stroke::new(1.0_f32, pal().border) };
    let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    p.rect(rect.shrink(1.0), 7.0, fill, line, egui::StrokeKind::Inside);
    let (big, small) = if on { (pal().gold_bright, pal().text) } else { (pal().text, pal().text_dim) };
    p.text(rect.left_center() + egui::vec2(26.0, 0.0), Align2::CENTER_CENTER, symbol, FontId::proportional(21.0), big);
    let x = rect.left() + 48.0;
    // in a narrow window only the name
    let hint = p.layout_no_wrap(hint.to_string(), FontId::proportional(12.0), small);
    let fits = x + hint.rect.width() + 6.0 < rect.right();
    p.text(egui::pos2(x, if fits { rect.top() + 15.0 } else { rect.center().y }), Align2::LEFT_CENTER, name, FontId::proportional(16.0), big);
    if fits {
        p.galley(egui::pos2(x, rect.top() + 25.0), hint, small);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A small label in a frame: one condition.
fn badge(ui: &mut egui::Ui, text: String) {
    let b = egui::Button::new(RichText::new(text).color(pal().text).size(13.0)).fill(pal().bg).stroke(Stroke::new(1.0_f32, pal().border));
    ui.add(b.sense(Sense::hover()).wrap_mode(egui::TextWrapMode::Extend));
}

fn title(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).color(pal().gold).size(15.0));
}

impl App {
    pub(super) fn page_regex(&mut self, ui: &mut egui::Ui) {
        let mut c = self.draft.regex.clone();
        ui.label(theme::gold_heading("Regex-Ersteller"));
        ui.label(theme::dim("Lässt in deiner Truhe die Waystones und Tablets leuchten, die sich lohnen. Für den englischen Spielclient."));
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let width = (ui.available_width() - 8.0) / 2.0;
            for (pro, symbol, name, hint) in [(false, "⭐", "Einfach", "Ziel aussuchen, Regler schieben, fertig"), (true, "🔧", "Pro", "Jeden Wert und jeden Mod selbst einstellen")] {
                if mode_button(ui, symbol, name, hint, c.pro == pro, width).clicked() {
                    c.pro = pro;
                }
            }
        });
        ui.add_space(8.0);

        // ---- what
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
            let width = tile_width(ui, 1 + MECHANICS.len(), 66.0, 84.0);
            if tile(ui, &self.icons, &DATA.waystones.icon, "Waystones", c.kind == Kind::Waystones, width).clicked() {
                c.kind = Kind::Waystones;
            }
            for id in MECHANICS {
                let Some(m) = DATA.tablets.mechanics.get(id) else { continue };
                let on = c.kind == Kind::Tablets && c.mechanic == id;
                let hint = if id == "allgemein" { "Tablets jeder Art, bewertet nach den Mods, die jedes haben kann".to_string() } else { format!("{} Tablets", m.label) };
                if tile(ui, &self.icons, &m.icon, &m.label, on, width).on_hover_text(hint).clicked() {
                    c.kind = Kind::Tablets;
                    c.mechanic = id.into();
                }
            }
        });
        ui.add_space(8.0);

        // ---- how good
        theme::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            match (c.pro, c.kind) {
                (false, _) => how_good(ui, &self.icons, &mut c),
                (true, Kind::Waystones) => {
                    let limits = self.regex_page.stones(&c).1;
                    stone_values(ui, &mut c, limits);
                }
                (true, Kind::Tablets) => tablet_values(ui, &mut c),
            }
        });
        ui.add_space(6.0);

        // ---- what bothers, and the player's build
        match c.kind {
            Kind::Waystones => {
                // side by side, or below each other in a narrow window
                let columns = if ui.available_width() >= 640.0 { 2 } else { 1 };
                ui.columns(columns, |cols| {
                    let icons = &self.icons;
                    side_card(&mut cols[0], |ui| {
                        title(ui, "Was soll weg?");
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                            let width = tile_width(ui, 3, 84.0, 150.0);
                            DATA.waystones.groups.iter().for_each(|g| group_tile(ui, icons, &mut c, g, width));
                        });
                    });
                    if columns == 1 {
                        cols[0].add_space(6.0);
                    }
                    side_card(&mut cols[columns - 1], |ui| self.regex_build(ui, &mut c));
                });
                self.regex_hints(ui, &mut c);
            }
            Kind::Tablets => {
                theme::card().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    title(ui, "Soll noch etwas dazu?");
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                        c.switches().iter().for_each(|s| switch_tile(ui, &self.icons, &mut c, s));
                    });
                });
            }
        }
        ui.add_space(6.0);

        theme::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            match build(&c) {
                Ok(b) => explain(ui, &c, &b),
                Err(e) => {
                    ui.label(RichText::new(e).color(pal().gold));
                }
            }
        });
        ui.add_space(8.0);
        if c.kind == Kind::Waystones {
            self.regex_more(ui, &mut c);
        }
        single_mods(ui, &mut c);
        sources(ui);

        ui.add_space(10.0);
        ui.label(theme::dim(format!("Patch {}, geprüft am {}. Mod-Texte von poe2.re.", DATA.patch, german(&DATA.checked))).small());

        if c != self.draft.regex {
            make_possible(&mut c);
            self.draft.regex = c;
            let ctx = ui.ctx().clone();
            self.apply_settings(&ctx);
        }
    }

    /// "Mein Build": a picture of the character's main skill and the import code of the build comparison.
    fn regex_build(&mut self, ui: &mut egui::Ui, c: &mut Choice) {
        let page = &mut self.builds;
        page.load();
        let build = page.my_build();
        let skill = build.and_then(|b| b.main_skill()).unwrap_or_default().to_string();
        let icon = skill_icon(&skill).or_else(|| skill_icon("Eviscerate")).unwrap_or_default();
        let name = build.map(|b| b.title());
        ui.horizontal_top(|ui| {
            self.icons.show(ui, &icon, 64.0);
            ui.add_space(4.0);
            ui.vertical(|ui| {
                match &name {
                    Some(n) => {
                        ui.label(RichText::new("👤 Mein Build").color(pal().gold).size(15.0));
                        ui.label(RichText::new(n).color(pal().gold_bright).strong());
                        ui.label(theme::dim(&skill).small());
                    }
                    None => {
                        ui.label(RichText::new("👤 An meinen Build anpassen").color(pal().gold).size(15.0));
                        ui.label(theme::dim("Die App erkennt, welche Mods deinen Build stören."));
                    }
                }
                ui.horizontal_wrapped(|ui| {
                    let text = if name.is_some() { "📋 Neuer Code" } else { "📋 Code einfügen" };
                    let tip = "So geht’s: Auf poe.ninja deinen Charakter öffnen, den „Import Code for Path of Building“ kopieren, dann hier klicken. Gilt auch für den Build-Vergleich.";
                    if ui.button(RichText::new(text).color(pal().gold_bright)).on_hover_text(tip).clicked() {
                        if let Some(text) = win::read_clipboard_text() {
                            page.set_mine(text.trim());
                        }
                    }
                    if ui.button("🌍 poe.ninja").on_hover_text("Öffnet die Builds auf poe.ninja").clicked() {
                        win::open_url("https://poe.ninja/poe2/builds");
                    }
                    if page.has_mine() && ui.button("🗑").on_hover_text("Code löschen").clicked() {
                        page.set_mine("");
                        // the ticks came from this build
                        let prefix = c.switch_key("");
                        c.switches.retain(|k| !k.starts_with(&prefix));
                    }
                });
                if let Some(Err(e)) = page.mine_result().filter(|_| page.has_mine()) {
                    ui.label(RichText::new(e).color(BAD).small());
                }
            });
        });
    }

    /// What the build is sensitive to, as switches.
    fn regex_hints(&mut self, ui: &mut egui::Ui, c: &mut Choice) {
        let found = self.builds.my_build().map(hints).unwrap_or_default();
        if found.is_empty() {
            return;
        }
        ui.add_space(6.0);
        theme::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            title(ui, "Das stört deinen Build. Anklicken blendet es aus:");
            ui.add_space(2.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                for h in &found {
                    if let Some(s) = c.switches().iter().find(|s| s.id == h.switch) {
                        build_chip(ui, c, s, &h.why);
                    }
                }
            });
        });
    }

    /// The switches the app could not work out by itself.
    fn regex_more(&mut self, ui: &mut egui::Ui, c: &mut Choice) {
        let found = self.builds.my_build().map(hints).unwrap_or_default();
        let rest: Vec<&Switch> = c.switches().iter().filter(|s| !found.iter().any(|h| h.switch == s.id)).collect();
        let on = rest.iter().filter(|s| c.switches.contains(&c.switch_key(&s.id))).count();
        let title = if on > 0 { format!("👤 Was meinen Build noch stört ({on})") } else { "👤 Was meinen Build noch stört".to_string() };
        egui::CollapsingHeader::new(RichText::new(title).color(pal().gold)).id_salt("regex_build").show(ui, |ui| {
            ui.label(theme::dim("Womit spielst du? Anklicken blendet die Mods aus, die dagegen wirken.").small());
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                rest.into_iter().for_each(|s| build_chip(ui, c, s, ""));
            });
        });
    }

    /// Bar at the bottom of the window, always in sight: copy, and how much is left over.
    pub(super) fn regex_bar(&mut self, ui: &mut egui::Ui) {
        let c = &self.draft.regex;
        let page = &mut self.regex_page;
        let share = (c.kind == Kind::Waystones).then(|| page.stones(c).0);
        let good = build(c).ok().map(|b| b.regex);
        egui::TopBottomPanel::bottom("regex_bar").frame(egui::Frame::new().inner_margin(egui::Margin { top: 8, right: theme::SCROLL_BAR as i8, ..Default::default() })).show_inside(ui, |ui| {
            ui.horizontal(|ui| {
                let roomy = ui.available_width() > 800.0;
                let button = ui.add_enabled_ui(good.is_some(), |ui| big_button(ui, "📋  Gute finden", true)).inner;
                if button.on_hover_text("Kopiert die Regex. Was im Spiel leuchtet, lohnt sich.").clicked() {
                    ui.ctx().copy_text(good.unwrap_or_default());
                    page.copied = Some((Copied::Good, Instant::now()));
                }
                if let Some((regex, part)) = bad(c) {
                    let tip = format!("Zum Aussortieren: Was im Spiel leuchtet, hat einen Mod, den du nicht willst (etwa {part:.0} von 100).\n{regex}");
                    if big_button(ui, "🗑  Schlechte finden", false).on_hover_text(tip).clicked() {
                        ui.ctx().copy_text(regex);
                        page.copied = Some((Copied::Bad, Instant::now()));
                    }
                }
                match page.copied.filter(|(_, t)| t.elapsed() < Duration::from_secs(8)) {
                    Some((what, _)) => {
                        let (text, color) = match what {
                            Copied::Good => ("✔ Kopiert", GOOD),
                            Copied::Bad if roomy => ("✔ Kopiert: was leuchtet, kann raus", pal().gold),
                            Copied::Bad => ("✔ Kopiert", pal().gold),
                        };
                        ui.label(RichText::new(text).color(color).strong());
                        ui.ctx().request_repaint_after(Duration::from_secs(1));
                    }
                    None if !roomy => {}
                    None => {
                        ui.add_space(6.0);
                        ui.spacing_mut().item_spacing.x = 6.0;
                        ui.label(theme::dim("dann in der Truhe"));
                        key_badge(ui, "Ctrl+F");
                        key_badge(ui, "Ctrl+V");
                    }
                }
                if let Some(share) = share {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| gauge(ui, c, share, roomy));
                }
            });
        });
    }
}

fn big_button(ui: &mut egui::Ui, text: &str, main: bool) -> egui::Response {
    let (color, line) = if main { (pal().gold_bright, Stroke::new(1.5_f32, pal().gold)) } else { (pal().text, Stroke::new(1.0_f32, pal().border_bright)) };
    ui.add(egui::Button::new(RichText::new(text).color(color).size(16.0)).stroke(line).corner_radius(6).min_size(egui::vec2(0.0, 36.0)))
}

/// Ten boxes, filled by how many waystones are left over: an empty stash tab should be no surprise.
fn gauge(ui: &mut egui::Ui, c: &Choice, share: f64, boxes: bool) {
    let (color, text) = match share {
        0.0 => (BAD, "geht nicht".to_string()),
        s if s < 1.0 => (BAD, "weniger als 1 von 100".to_string()),
        s if s < 6.0 => (Color32::from_rgb(232, 150, 84), format!("wenige: ≈ {s:.0} von 100")),
        s => (GOOD, format!("≈ {s:.0} von 100")),
    };
    let filled = if share > 0.0 { (share / 10.0).round().max(1.0) as usize } else { 0 };
    let tip = format!("So viele von 100 zufälligen Waystones mit {} Mods passen. Berechnet aus allen Mods und ihren Boni, ohne das Tier. In deiner Truhe können es mehr oder weniger sein.", full(c));
    // right to left: the text first
    let label = ui.label(RichText::new(text).color(color).strong()).on_hover_text(&tip);
    if !boxes {
        return;
    }
    let (rect, bar) = ui.allocate_exact_size(egui::vec2(10.0 * 11.0, 14.0), Sense::hover());
    for i in 0..10 {
        let r = egui::Rect::from_min_size(rect.min + egui::vec2(11.0 * i as f32, 0.0), egui::vec2(9.0, 14.0));
        ui.painter().rect_filled(r, 2.0, if i < filled { color } else { pal().border });
    }
    let _ = label;
    bar.on_hover_text(tip);
}

/// Simple mode: what to look for, how strict, and below that what the slider asks for.
fn how_good(ui: &mut egui::Ui, icons: &Icons, c: &mut Choice) {
    if c.kind == Kind::Waystones {
        title(ui, "Was suchst du?");
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
            let width = tile_width(ui, DATA.waystones.goals.len(), 76.0, 130.0);
            for g in &DATA.waystones.goals {
                let tip = |ui: &mut egui::Ui| {
                    ui.set_max_width(420.0);
                    reason(ui, &g.reason);
                };
                if tile(ui, icons, &g.icon, &g.label, c.goal == g.id, width).on_hover_ui(tip).clicked() {
                    c.goal = g.id.clone();
                }
            }
        });
        ui.add_space(4.0);
    }
    let level = c.level();
    let more = |ui: &mut egui::Ui, c: &mut Choice| {
        if ui.add_enabled(level < *LEVELS.end(), egui::Button::new("➕ Zu viele Treffer")).on_hover_text("Eine Stufe strenger").clicked() {
            c.set_level(level + 1);
        }
    };
    let fewer = |ui: &mut egui::Ui, c: &mut Choice| {
        if ui.add_enabled(level > *LEVELS.start(), egui::Button::new("➖ Zu wenig Treffer")).on_hover_text("Eine Stufe lockerer").clicked() {
            c.set_level(level - 1);
        }
    };
    let roomy = ui.available_width() > 660.0;
    ui.horizontal(|ui| {
        ui.set_min_height(34.0);
        if ui.available_width() > 420.0 {
            title(ui, "Wie gut soll es sein?");
            ui.add_space(6.0);
        }
        let mut picked = level;
        theme::slider(ui, egui::Slider::new(&mut picked, LEVELS).show_value(false));
        c.set_level(picked);
        ui.label(RichText::new(LEVEL_NAMES[c.level() as usize - 1]).color(pal().gold_bright).strong());
        if roomy {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                more(ui, c);
                fewer(ui, c);
            });
        }
    });
    if !roomy {
        ui.horizontal_wrapped(|ui| {
            fewer(ui, c);
            more(ui, c);
        });
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
        if c.kind == Kind::Tablets {
            match c.level() {
                1 => badge(ui, "alle".into()),
                n => badge(ui, format!("mindestens ein Mod: {}", ["okay, gut oder top", "gut oder top", "top", "top"][n as usize - 2])),
            }
            if c.level() == 5 {
                badge(ui, "💎 dazu Item Rarity".into());
            }
            return;
        }
        let name = |t: u8| if t <= 1 { "jedes Tier".to_string() } else if t == MAX_TIER { format!("Tier {t}") } else { format!("Tier {t}+") };
        let auto = Choice { min_tier: None, ..c.clone() }.tier();
        egui::ComboBox::from_id_salt("regex_tier").width(96.0).selected_text(name(c.tier())).show_ui(ui, |ui| {
            ui.selectable_value(&mut c.min_tier, None, format!("automatisch ({})", name(auto)));
            for t in (1..=MAX_TIER).rev() {
                ui.selectable_value(&mut c.min_tier, Some(t), name(t));
            }
        });
        revives_box(ui, c);
        for (i, v) in c.minimum().all().into_iter().enumerate().filter(|(_, v)| *v > 0) {
            badge(ui, format!("{} {v} %+ {}", VALUE_SYMBOLS[i], VALUES[i].0));
        }
        if c.revives() == Some(0) {
            ui.label(RichText::new("⚠ Ein Tod und die Map ist weg").color(BAD));
        }
    });
}

/// Simple mode: how many revives are left, by itself or by hand.
fn revives_box(ui: &mut egui::Ui, c: &mut Choice) {
    let name = |r: Option<u8>| match r {
        None => "❤ Revives egal".to_string(),
        Some(0) => "💔 0 Revives".to_string(),
        Some(5) => "❤ 5 Revives".to_string(),
        Some(r) => format!("❤ {r}+ Revives"),
    };
    let auto = Choice { min_revives: None, ..c.clone() }.revives();
    let list = egui::ComboBox::from_id_salt("regex_simple_revives").width(126.0).selected_text(name(c.revives())).show_ui(ui, |ui| {
        ui.selectable_value(&mut c.min_revives, None, format!("automatisch ({})", name(auto)));
        ui.selectable_value(&mut c.min_revives, Some(Revives::Any), name(None));
        ui.selectable_value(&mut c.min_revives, Some(Revives::None), name(Some(0)));
        for n in 1..=5 {
            ui.selectable_value(&mut c.min_revives, Some(Revives::AtLeast(n)), name(Some(n)));
        }
    });
    list.response.on_hover_ui(revives_tip);
}

fn revives_tip(ui: &mut egui::Ui) {
    ui.set_max_width(340.0);
    ui.label(RichText::new("Weniger Revives = mehr Mods = bessere Beute").color(pal().gold).strong());
    egui::Grid::new("revives_tip").num_columns(2).spacing([18.0, 2.0]).show(ui, |ui| {
        for (r, mods) in [("💔 0", "6 oder mehr Mods, am meisten Beute"), ("❤ 1", "5 Mods"), ("❤ 2", "4 Mods"), ("❤ 3", "3 Mods"), ("❤ 4", "2 Mods"), ("❤ 5", "0 oder 1 Mod, am sichersten")] {
            ui.label(r);
            ui.label(theme::dim(mods));
            ui.end_row();
        }
    });
    ui.label(theme::dim("Bei 0 Revives ist die Map nach einem Tod verloren.").small());
}

/// Two cards side by side, equally high.
fn side_card(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    theme::card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.set_min_height(98.0);
        ui.vertical(add);
    });
}

/// "Was soll weg?": one group of waystone mods.
fn group_tile(ui: &mut egui::Ui, icons: &Icons, c: &mut Choice, g: &Group, width: f32) {
    let on = *c.hide.of(&g.id);
    let tip = |ui: &mut egui::Ui| {
        ui.set_max_width(420.0);
        ui.label(RichText::new(if on { "Wird ausgeblendet:" } else { "Anklicken blendet aus:" }).strong());
        for m in DATA.waystones.mods.iter().filter(|m| g.mods.contains(&m.id)) {
            ui.label(RichText::new(format!("✖ {}", m.de)).color(danger_name(m.danger).1));
        }
        reason(ui, &g.reason);
    };
    let resp = tile(ui, icons, &g.icon, &g.label, on, width);
    crossed(ui, &resp, on);
    if resp.on_hover_ui(tip).clicked() {
        *c.hide.of(&g.id) = !on;
    }
}

/// A red cross in the corner: this is hidden.
fn crossed(ui: &egui::Ui, tile: &egui::Response, on: bool) {
    if on {
        let c = tile.rect.right_top() + egui::vec2(-14.0, 14.0);
        ui.painter().circle_filled(c, 9.0, BAD);
        ui.painter().text(c, Align2::CENTER_CENTER, "✖", FontId::proportional(12.0), Color32::WHITE);
    }
}

fn toggle_switch(c: &mut Choice, key: String) {
    if !c.switches.remove(&key) {
        c.switches.insert(key);
    }
}

fn switch_tile(ui: &mut egui::Ui, icons: &Icons, c: &mut Choice, s: &Switch) {
    let key = c.switch_key(&s.id);
    let tip = |ui: &mut egui::Ui| {
        ui.set_max_width(420.0);
        reason(ui, &s.reason);
    };
    if tile(ui, icons, &s.icon, &s.label, c.switches.contains(&key), 160.0).on_hover_ui(tip).clicked() {
        toggle_switch(c, key);
    }
}

fn build_chip(ui: &mut egui::Ui, c: &mut Choice, s: &Switch, why: &str) {
    let key = c.switch_key(&s.id);
    let tip = |ui: &mut egui::Ui| {
        ui.set_max_width(420.0);
        ui.label(&s.label);
        reason(ui, &s.reason);
    };
    if chip(ui, &s.short, why, c.switches.contains(&key)).on_hover_ui(tip).clicked() {
        toggle_switch(c, key);
    }
}

/// Name, slider and the value in words; 0 means "egal".
fn value_row(ui: &mut egui::Ui, name: &str, hint: &str, v: &mut u32, max: u32, show: impl Fn(u32) -> String) {
    ui.label(name).on_hover_text(hint);
    // nothing left to choose: the other settings rule this value out
    if max > 0 {
        theme::slider(ui, egui::Slider::new(v, 0..=max).show_value(false));
    } else {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(170.0, 18.0), Sense::hover());
        let rail = egui::Rect::from_center_size(rect.center(), egui::vec2(rect.width(), 5.0));
        ui.painter().rect_filled(rail, 2.5, pal().border.gamma_multiply(0.6));
    }
    let text = if max == 0 { theme::dim("nicht möglich") } else if *v == 0 { theme::dim("egal") } else { RichText::new(show(*v)).color(pal().gold_bright).strong() };
    // always as wide as the longest text, so nothing beside it moves
    ui.allocate_ui_with_layout(egui::vec2(96.0, 18.0), Layout::left_to_right(Align::Center), |ui| {
        ui.set_min_width(96.0);
        ui.label(text);
    });
}

/// Pro mode: the values at the top of a waystone.
fn stone_values(ui: &mut egui::Ui, c: &mut Choice, limits: [u32; 5]) {
    const HINTS: [&str; 5] = [
        "Bessere Drops",
        "Größere Gruppen",
        "Mehr Magic und Rare Monster",
        "Monster sind stärker und geben mehr. Hohe Werte sind gefährlich.",
        "Mehr Waystones, und auch mehr Fragmente von Bossen",
    ];
    let p = &mut c.stone;
    // side by side, or below each other in a narrow window
    let layout = if ui.available_width() >= 750.0 { Layout::left_to_right(Align::TOP) } else { Layout::top_down(Align::LEFT) };
    ui.with_layout(layout, |ui| {
        egui::Grid::new("regex_values").num_columns(3).spacing([10.0, 8.0]).show(ui, |ui| {
            for (i, (name, ..)) in VALUES.iter().enumerate() {
                let mut v = p.min.all()[i];
                // to the right end: the best waystone there can be with the other settings
                let most = limits[i];
                value_row(ui, &format!("{} {name}", VALUE_SYMBOLS[i]), HINTS[i], &mut v, most, |v| if v == most { format!("ab {v} % (max)") } else { format!("ab {v} %") });
                p.min.set(i, v);
                ui.end_row();
            }
        });
        egui::Grid::new("regex_base").num_columns(3).spacing([10.0, 8.0]).show(ui, |ui| {
            ui.label("🏆 Tier");
            theme::slider(ui, egui::Slider::new(&mut p.tier, 1..=MAX_TIER).show_value(false));
            let text = match p.tier {
                0 | 1 => "egal".to_string(),
                MAX_TIER => format!("nur {MAX_TIER}"),
                t => format!("ab {t}"),
            };
            ui.label(RichText::new(text).color(pal().gold_bright).strong());
            ui.end_row();

            ui.label("❤ Revives").on_hover_ui(revives_tip);
            let name = |r: Option<u8>| match r {
                None => "egal".to_string(),
                Some(0) => "genau 0 (6+ Mods)".to_string(),
                Some(r) => format!("mindestens {r}"),
            };
            egui::ComboBox::from_id_salt("regex_revives").selected_text(name(p.revives)).show_ui(ui, |ui| {
                for r in [None, Some(0), Some(1), Some(2), Some(3), Some(4), Some(5)] {
                    ui.selectable_value(&mut p.revives, r, name(r));
                }
            });
            ui.end_row();

            ui.label("🔒 Corrupted").on_hover_text("Corrupted Waystones lassen sich nicht mehr verändern.");
            let name = |x: Option<bool>| match x {
                None => "egal",
                Some(true) => "nur corrupted",
                Some(false) => "nicht corrupted",
            };
            egui::ComboBox::from_id_salt("regex_corrupted").selected_text(name(p.corrupted)).show_ui(ui, |ui| {
                for x in [None, Some(false), Some(true)] {
                    ui.selectable_value(&mut p.corrupted, x, name(x));
                }
            });
            ui.end_row();
        });
    });
}

/// Pro mode: how the ticked mods count, and the uses left.
fn tablet_values(ui: &mut egui::Ui, c: &mut Choice) {
    ui.horizontal(|ui| {
        ui.label("Gesuchte Mods:");
        for (all, name) in [(false, "mindestens einer"), (true, "alle zusammen")] {
            if ui.selectable_label(c.tablet.all == all, name).clicked() {
                c.tablet.all = all;
            }
        }
    });
    ui.horizontal(|ui| {
        value_row(ui, "🔁 Uses", "Wie oft das Tablet noch benutzt werden kann", &mut c.tablet.uses, USES, |v| format!("ab {v}"));
    });
    ui.label(theme::dim("Unten anhaken, was du suchst, und den Mindestwert einstellen.").small());
}

/// The regex itself, and in one line each what lights up and what stays dark.
fn explain(ui: &mut egui::Ui, c: &Choice, b: &Built) {
    egui::Frame::new().fill(pal().bg).stroke(Stroke::new(1.0_f32, pal().border)).corner_radius(5).inner_margin(egui::Margin::symmetric(9, 6)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.add(egui::Label::new(RichText::new(&b.regex).monospace().size(12.5).color(pal().text)).wrap());
    });
    ui.add_space(2.0);
    let names = |mods: &[&'static Mod]| {
        let some: Vec<&str> = mods.iter().take(3).map(|m| m.de.as_str()).collect();
        let more = if mods.len() > 3 { format!(" und {} weitere", mods.len() - 3) } else { String::new() };
        format!("{}{more}", some.join(" · "))
    };
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("✔").color(GOOD));
        ui.label(wanted(c));
        ui.label(theme::dim(format!("({} / {MAX_LEN} Zeichen)", b.regex.len())).small());
    });
    if c.kind == Kind::Tablets {
        mod_list(ui, c, &b.mods);
    } else if !b.mods.is_empty() {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("✖").color(BAD));
            ui.label(theme::dim(format!("Nicht mit: {}", names(&b.mods)))).on_hover_ui(|ui| b.mods.iter().for_each(|m| drop(ui.label(&m.de))));
        });
    }
    if !b.dropped.is_empty() {
        ui.label(RichText::new(format!("⚠ Passt nicht mehr in {MAX_LEN} Zeichen und fehlt deshalb: {}", names(&b.dropped))).color(BAD));
    }
    // without mods on them these items are found although nobody knows what is on them
    let any = match (c.pro, c.kind) {
        (false, Kind::Waystones) => c.level() <= 2 && c.revives().is_none(),
        (true, Kind::Waystones) => c.stone.min == Default::default() && c.stone.revives.is_none(),
        (_, Kind::Tablets) => b.mods.is_empty(),
    };
    if any {
        ui.label(theme::dim("❓ Unidentifizierte leuchten auch, weil man ihre Mods nicht sieht.").small());
    }
}

/// Where the ratings come from, newest first.
fn sources(ui: &mut egui::Ui) {
    egui::CollapsingHeader::new(RichText::new("📖 Quellen").color(pal().gold)).id_salt("regex_sources").show(ui, |ui| {
        let mut list: Vec<_> = DATA.sources.values().collect();
        // those without a date last
        list.sort_by_key(|s| (!s.date.starts_with('2'), std::cmp::Reverse(&s.date), &s.name));
        for s in list {
            ui.horizontal(|ui| {
                if ui.link(&s.name).on_hover_text(&s.url).clicked() {
                    win::open_url(&s.url);
                }
                ui.label(theme::dim(format!("Patch {}, {}", s.patch, german(&s.date))).small());
            });
        }
    });
}

/// Every single mod; closed in the simple mode until the player opens it.
fn single_mods(ui: &mut egui::Ui, c: &mut Choice) {
    let title = if c.ticked() { "🔧 Einzelne Mods (geändert)" } else { "🔧 Einzelne Mods" };
    let id = if c.pro { "regex_mods_pro" } else { "regex_mods" };
    egui::CollapsingHeader::new(RichText::new(title).color(pal().gold)).id_salt(id).default_open(c.pro).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(theme::dim(match c.kind {
                Kind::Waystones => "Haken = Waystones mit diesem Mod ausblenden.",
                Kind::Tablets => "Haken = nach diesem Mod suchen.",
            }));
            if c.adjusted() && ui.small_button("Auf Standard zurücksetzen").on_hover_text("Setzt auch die Knöpfe, „Mein Build“ und die Regler im Pro-Modus zurück").clicked() {
                c.reset();
            }
        });
        let mut mods: Vec<(u8, (&str, Color32), &'static Mod)> = c
            .possible()
            .map(|m| match c.kind {
                Kind::Waystones => (m.danger.map_or(9, |d| d as u8), danger_name(m.danger), m),
                Kind::Tablets => (c.rating(&m.id).map_or(9, |r| r as u8), rating_name(c.rating(&m.id)), m),
            })
            .collect();
        mods.sort_by_key(|m| m.0);
        for group in mods.chunk_by(|a, b| a.0 == b.0) {
            ui.add_space(4.0);
            let (name, color) = group[0].1;
            ui.label(RichText::new(name).color(color).strong());
            let half = group.len().div_ceil(2);
            ui.columns(2, |cols| {
                for (i, (_, _, m)) in group.iter().enumerate() {
                    single_mod(&mut cols[i / half], c, m);
                }
            });
        }
    });
}

fn single_mod(ui: &mut egui::Ui, c: &mut Choice, m: &'static Mod) {
    let rated = c.reason(&m.id);
    let unsure = rated.unwrap_or(&m.reason).unsure.is_some();
    let label = if unsure { format!("{} (unsicher)", m.de) } else { m.de.clone() };
    let mut on = c.is_active(m);
    if ui.checkbox(&mut on, label).on_hover_ui(|ui| mod_tip(ui, m, rated)).changed() {
        c.toggle(m);
    }
    // tablets in the pro mode: the lowest roll
    let Some((lo, hi)) = m.roll().filter(|_| on && c.pro && c.kind == Kind::Tablets) else { return };
    let key = c.key(&m.id);
    let mut min = c.tablet.rolls.get(&key).copied().unwrap_or(lo).clamp(lo, hi);
    ui.horizontal(|ui| {
        ui.add_space(22.0);
        let moved = theme::slider(ui, egui::Slider::new(&mut min, lo..=hi).show_value(false)).changed();
        let unit = if m.text.iter().any(|l| l.contains(")%")) { " %" } else { "" };
        ui.label(if min > lo { RichText::new(format!("ab {min}{unit}")).color(pal().gold_bright) } else { theme::dim(format!("egal ({lo}–{hi}{unit})")) });
        if moved && min > lo {
            c.tablet.rolls.insert(key, min);
        } else if moved {
            c.tablet.rolls.remove(&key);
        }
    });
}
