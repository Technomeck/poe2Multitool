//! "Regex-Ersteller": a search for the stash (waystones, tablets), simple by strictness or "Pro" value by value.

use super::{arrow, key_badge, App};
use crate::icons::Icons;
use crate::regex::{bad, build, hints, share, Built, Choice, Danger, Group, Kind, Mod, Rating, Reason, Switch, DATA, LEVELS, MAX_LEN, MAX_TIER, USES, VALUES};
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
    /// hits of 100 waystones, worked out for this choice
    share: Option<(Choice, f64)>,
}

#[derive(Clone, Copy, PartialEq)]
enum Copied {
    Good,
    Bad,
}

/// Symbols of the groups of waystone mods and of the tablet switches.
fn symbol(id: &str) -> (&'static str, Color32) {
    match id {
        "annoying" => ("🐌", Color32::from_rgb(214, 196, 110)),
        "deaths" => ("💀", BAD),
        "tough" => ("🛡", Color32::from_rgb(120, 170, 220)),
        "risk" => ("🔥", Color32::from_rgb(232, 150, 84)),
        "slow" => ("⏳", Color32::from_rgb(120, 170, 220)),
        _ => ("🔧", pal().text),
    }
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
            if c.pro {
                let min = c.stone.min.all();
                need.extend(min.iter().zip(VALUES).filter(|(v, _)| **v > 0).map(|(v, (name, ..))| format!("mindestens {v} % {name}")));
                match c.stone.revives {
                    Some(0) => need.push("0 Revives".into()),
                    Some(r) => need.push(format!("mindestens {r} Revives")),
                    None => {}
                }
                match c.stone.corrupted {
                    Some(true) => s += ", corrupted",
                    Some(false) => s += ", nicht corrupted",
                    None => {}
                }
            } else {
                need.extend(c.rarity().map(|r| format!("mindestens {r} % Item Rarity")));
                if c.level() == 5 {
                    need.push("0 Revives".into());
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
fn tile(ui: &mut egui::Ui, icons: &Icons, url: &str, name: &str, on: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(77.0, 70.0), Sense::click());
    let fill = if on { pal().raised } else if resp.hovered() { pal().panel } else { pal().bg };
    let line = if on { Stroke::new(1.5_f32, pal().gold) } else { Stroke::new(1.0_f32, pal().border) };
    ui.painter().rect(rect.shrink(1.0), 6.0, fill, line, egui::StrokeKind::Inside);
    icons.paint(ui, url, egui::Rect::from_center_size(rect.center_top() + egui::vec2(0.0, 28.0), egui::vec2(40.0, 40.0)));
    let color = if on { pal().gold_bright } else { pal().text };
    ui.painter().text(rect.center_bottom() - egui::vec2(0.0, 12.0), Align2::CENTER_CENTER, name, FontId::proportional(12.5), color);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Five stars; a click sets the level.
fn stars(ui: &mut egui::Ui, level: u8) -> Option<u8> {
    let mut picked = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        // stars up to the mouse light up
        let start = ui.cursor().min;
        let over = ui.ctx().pointer_hover_pos().filter(|p| (start.y..start.y + 32.0).contains(&p.y) && p.x >= start.x).map(|p| ((p.x - start.x) / 34.0) as u8 + 1).filter(|n| *n <= 5);
        for n in LEVELS {
            let (rect, resp) = ui.allocate_exact_size(egui::vec2(32.0, 32.0), Sense::click());
            let color = match over {
                Some(o) if n <= o => pal().gold_bright,
                None if n <= level => pal().gold,
                _ => pal().border_bright,
            };
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, "★", FontId::proportional(29.0), color);
            if resp.on_hover_text(LEVEL_NAMES[n as usize - 1]).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                picked = Some(n);
            }
        }
    });
    picked
}

/// A big switch with a symbol.
fn chip(ui: &mut egui::Ui, (symbol, tint): (&str, Color32), name: &str, on: bool) -> egui::Response {
    let color = if on { pal().gold_bright } else { pal().text };
    let mut text = egui::text::LayoutJob::default();
    let part = |size: f32, color: Color32| egui::TextFormat { font_id: FontId::proportional(size), color, valign: Align::Center, ..Default::default() };
    text.append(symbol, 0.0, part(19.0, tint));
    text.append(name, 8.0, part(14.5, color));
    let line = if on { Stroke::new(1.5_f32, pal().gold) } else { Stroke::new(1.0_f32, pal().border) };
    let button = egui::Button::new(text).fill(if on { pal().raised } else { pal().bg }).stroke(line).corner_radius(6).min_size(egui::vec2(0.0, 32.0));
    ui.add(button.wrap_mode(egui::TextWrapMode::Extend)).on_hover_cursor(egui::CursorIcon::PointingHand)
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
        ui.horizontal(|ui| {
            ui.label(theme::gold_heading("Regex-Ersteller"));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                for (pro, name, hint) in [(true, "🔧 Pro", "Jeden Wert und jeden Mod selbst einstellen"), (false, "⭐ Einfach", "Sterne anklicken, fertig")] {
                    if ui.selectable_label(c.pro == pro, RichText::new(name).size(15.0)).on_hover_text(hint).clicked() {
                        c.pro = pro;
                    }
                }
            });
        });
        ui.label(theme::dim("Lässt in deiner Truhe die Waystones und Tablets leuchten, die sich lohnen. Für den englischen Spielclient."));
        ui.add_space(8.0);

        // ---- what
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
            if tile(ui, &self.icons, &DATA.waystones.icon, "Waystones", c.kind == Kind::Waystones).clicked() {
                c.kind = Kind::Waystones;
            }
            for id in MECHANICS {
                let Some(m) = DATA.tablets.mechanics.get(id) else { continue };
                let on = c.kind == Kind::Tablets && c.mechanic == id;
                let hint = if id == "allgemein" { "Tablets jeder Art, bewertet nach den Mods, die jedes haben kann".to_string() } else { format!("{} Tablets", m.label) };
                if tile(ui, &self.icons, &m.icon, &m.label, on).on_hover_text(hint).clicked() {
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
                (false, _) => how_good(ui, &mut c),
                (true, Kind::Waystones) => stone_values(ui, &mut c),
                (true, Kind::Tablets) => tablet_values(ui, &mut c),
            }
        });
        ui.add_space(6.0);

        // ---- what bothers
        theme::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
                ui.set_min_height(34.0);
                title(ui, if c.kind == Kind::Waystones { "Was soll weg?" } else { "Dazunehmen:" });
                match c.kind {
                    Kind::Waystones => DATA.waystones.groups.iter().for_each(|g| group_chip(ui, &mut c, g)),
                    Kind::Tablets => c.switches().iter().for_each(|s| switch_chip(ui, &mut c, s)),
                }
            });
        });
        ui.add_space(6.0);

        self.regex_result(ui, &c);
        ui.add_space(8.0);
        if c.kind == Kind::Waystones {
            self.regex_build(ui, &mut c);
        }
        single_mods(ui, &mut c);
        sources(ui);

        ui.add_space(10.0);
        ui.label(theme::dim(format!("Patch {}, geprüft am {}. Mod-Texte von poe2.re.", DATA.patch, german(&DATA.checked))).small());

        if c != self.draft.regex {
            self.draft.regex = c;
            let ctx = ui.ctx().clone();
            self.apply_settings(&ctx);
        }
    }

    /// "Mein Build": the import code of the build comparison, what it says about the character, and the switches.
    fn regex_build(&mut self, ui: &mut egui::Ui, c: &mut Choice) {
        let on = c.switches().iter().filter(|s| c.switches.contains(&c.switch_key(&s.id))).count();
        let page = &mut self.builds;
        page.load();
        let name = page.my_build().map(|b| b.title());
        let title = match (&name, on) {
            (Some(n), 0) => format!("👤 Mein Build: {n}"),
            (Some(n), on) => format!("👤 Mein Build: {n} ({on} Haken)"),
            (None, 0) => "👤 Mein Build".to_string(),
            (None, on) => format!("👤 Mein Build ({on} Haken)"),
        };
        egui::CollapsingHeader::new(RichText::new(title).color(pal().gold)).id_salt("regex_build").show(ui, |ui| {
            ui.label(theme::dim("Sagt dir, welche Mods deinen Build stören. Auf poe.ninja deinen Charakter öffnen und den „Import Code for Path of Building“ kopieren."));
            ui.horizontal(|ui| {
                if ui.button(RichText::new("📋 Code einfügen").color(pal().gold_bright)).on_hover_text("Nimmt den Code aus der Zwischenablage").clicked() {
                    if let Some(text) = win::read_clipboard_text() {
                        page.set_mine(text.trim());
                    }
                }
                if ui.button("poe.ninja öffnen").clicked() {
                    win::open_url("https://poe.ninja/poe2/builds");
                }
                if page.has_mine() && ui.button("Code löschen").clicked() {
                    page.set_mine("");
                }
            });
            let found = match page.mine_result() {
                Some(Ok(b)) => {
                    let skill = b.main_skill().map_or(String::new(), |s| format!(" · {s}"));
                    ui.label(RichText::new(format!("✔ Erkannt: {}{skill}", b.title())).color(GOOD));
                    hints(b)
                }
                Some(Err(e)) if page.has_mine() => {
                    ui.label(RichText::new(e).color(BAD));
                    Vec::new()
                }
                _ => Vec::new(),
            };
            ui.add_space(6.0);

            // what fits the build comes first
            let (fits, rest): (Vec<_>, Vec<_>) = c.switches().iter().partition(|s| found.iter().any(|h| h.switch == s.id));
            if !fits.is_empty() {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Vorschläge für deinen Build").color(pal().gold));
                    let open = fits.iter().any(|s| !c.switches.contains(&c.switch_key(&s.id)));
                    if open && ui.small_button("Alle anhaken").clicked() {
                        c.switches.extend(fits.iter().map(|s| c.switch_key(&s.id)).collect::<Vec<_>>());
                    }
                });
                for s in fits {
                    let why = found.iter().find(|h| h.switch == s.id).map_or("", |h| h.why.as_str());
                    switch(ui, c, s, why);
                }
                ui.add_space(6.0);
                ui.label(RichText::new("Weitere").color(pal().text_dim));
            }
            let half = rest.len().div_ceil(2);
            ui.columns(2, |cols| rest.into_iter().enumerate().for_each(|(i, s)| switch(&mut cols[i / half], c, s, "")));
            ui.add_space(4.0);
            ui.label(theme::dim("Jeder Haken blendet weitere Waystones aus. Cooldowns und Stillstehen kann die App nicht erkennen.").small());
        });
    }

    fn regex_result(&mut self, ui: &mut egui::Ui, c: &Choice) {
        let page = &mut self.regex_page;
        if c.kind == Kind::Waystones && page.share.as_ref().map_or(true, |(of, _)| of != c) {
            page.share = Some((c.clone(), share(c)));
        }
        theme::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            let b = match build(c) {
                Ok(b) => b,
                Err(e) => {
                    ui.label(RichText::new(e).color(pal().gold));
                    return;
                }
            };
            ui.horizontal(|ui| {
                if big_button(ui, "📋  Gute finden", true).on_hover_text("Kopiert die Regex. Was im Spiel leuchtet, lohnt sich.").clicked() {
                    ui.ctx().copy_text(b.regex.clone());
                    page.copied = Some((Copied::Good, Instant::now()));
                }
                if let Some((regex, part)) = bad(c) {
                    let tip = format!("Zum Aussortieren: Was im Spiel leuchtet, hat einen Mod, den du nicht willst (etwa {part:.0} von 100).\n{regex}");
                    if big_button(ui, "🗑  Schlechte finden", false).on_hover_text(tip).clicked() {
                        ui.ctx().copy_text(regex);
                        page.copied = Some((Copied::Bad, Instant::now()));
                    }
                }
                if let Some((what, _)) = page.copied.filter(|(_, t)| t.elapsed() < Duration::from_secs(8)) {
                    let (text, color) = if what == Copied::Good { ("✔ Kopiert", GOOD) } else { ("✔ Kopiert: was leuchtet, kann raus", pal().gold) };
                    ui.label(RichText::new(text).color(color).strong());
                    ui.ctx().request_repaint_after(Duration::from_secs(1));
                }
                if let Some((_, share)) = page.share.as_ref().filter(|_| c.kind == Kind::Waystones) {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| gauge(ui, c, *share));
                }
            });
            ui.add_space(6.0);
            steps(ui);
            ui.add_space(6.0);
            explain(ui, c, &b);
        });
    }
}

fn big_button(ui: &mut egui::Ui, text: &str, main: bool) -> egui::Response {
    let (color, line) = if main { (pal().gold_bright, Stroke::new(1.5_f32, pal().gold)) } else { (pal().text, Stroke::new(1.0_f32, pal().border_bright)) };
    ui.add(egui::Button::new(RichText::new(text).color(color).size(16.0)).stroke(line).corner_radius(6).min_size(egui::vec2(0.0, 36.0)))
}

/// How the regex gets into the game, as a row of pictures.
fn steps(ui: &mut egui::Ui) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 7.0;
        let dim = |t: &str| theme::dim(t);
        ui.label(dim("📋 Kopieren"));
        arrow(ui, 12.0, pal().text_dim);
        ui.label(dim("📦 Truhe öffnen"));
        arrow(ui, 12.0, pal().text_dim);
        key_badge(ui, "Ctrl+F");
        key_badge(ui, "Ctrl+V");
        arrow(ui, 12.0, pal().text_dim);
        ui.label(dim("✨ Was leuchtet, passt"));
    });
}

/// Ten boxes, filled by how many waystones are left over: an empty stash tab should be no surprise.
fn gauge(ui: &mut egui::Ui, c: &Choice, share: f64) {
    if c.pro && c.stone.revives.is_some_and(|r| r > 0) {
        return;
    }
    let (color, text) = match share {
        0.0 => (BAD, "geht nicht".to_string()),
        s if s < 1.0 => (BAD, "fast keine Treffer".to_string()),
        s if s < 6.0 => (Color32::from_rgb(232, 150, 84), format!("wenige: ≈ {s:.0} von 100")),
        s => (GOOD, format!("≈ {s:.0} von 100")),
    };
    let full = if share > 0.0 { (share / 10.0).round().max(1.0) as usize } else { 0 };
    let tip = "So viele von 100 zufälligen Waystones mit 6 Mods passen. Berechnet aus allen Mods und ihren Boni, ohne das Tier. In deiner Truhe können es mehr oder weniger sein.";
    // right to left: the text first
    let label = ui.label(RichText::new(text).color(color).strong());
    let (rect, boxes) = ui.allocate_exact_size(egui::vec2(10.0 * 11.0, 14.0), Sense::hover());
    for i in 0..10 {
        let r = egui::Rect::from_min_size(rect.min + egui::vec2(11.0 * i as f32, 0.0), egui::vec2(9.0, 14.0));
        ui.painter().rect_filled(r, 2.0, if i < full { color } else { pal().border });
    }
    (label | boxes).on_hover_text(tip);
}

/// Simple mode: stars, and below them what they ask for.
fn how_good(ui: &mut egui::Ui, c: &mut Choice) {
    ui.horizontal(|ui| {
        ui.set_min_height(34.0);
        title(ui, if c.kind == Kind::Waystones { "Wie gut soll der Waystone sein?" } else { "Wie gut soll das Tablet sein?" });
        ui.add_space(6.0);
        let level = c.level();
        if let Some(n) = stars(ui, level) {
            c.set_level(n);
        }
        ui.label(RichText::new(LEVEL_NAMES[c.level() as usize - 1]).color(pal().gold_bright).strong());
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let many = ui.add_enabled(level < *LEVELS.end(), egui::Button::new("➕ Zu viele Treffer"));
            if many.on_hover_text("Ein Stern mehr").clicked() {
                c.set_level(level + 1);
            }
            let few = ui.add_enabled(level > *LEVELS.start(), egui::Button::new("➖ Zu wenig Treffer"));
            if few.on_hover_text("Ein Stern weniger").clicked() {
                c.set_level(level - 1);
            }
        });
    });
    ui.horizontal(|ui| {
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
        if let Some(r) = c.rarity() {
            badge(ui, format!("💎 {r} %+ Item Rarity"));
        }
        if c.level() == 5 {
            badge(ui, "💔 0 Revives".into());
            ui.label(RichText::new("⚠ Ein Tod und die Map ist weg").color(BAD));
        }
    });
}

/// "Was soll weg?": one group of waystone mods.
fn group_chip(ui: &mut egui::Ui, c: &mut Choice, g: &Group) {
    let on = *c.hide.of(&g.id);
    let tip = |ui: &mut egui::Ui| {
        ui.set_max_width(420.0);
        for m in DATA.waystones.mods.iter().filter(|m| g.mods.contains(&m.id)) {
            ui.label(RichText::new(format!("✖ {}", m.de)).color(danger_name(m.danger).1));
        }
        reason(ui, &g.reason);
    };
    if chip(ui, symbol(&g.id), &g.label, on).on_hover_ui(tip).clicked() {
        *c.hide.of(&g.id) = !on;
    }
}

fn switch_chip(ui: &mut egui::Ui, c: &mut Choice, s: &Switch) {
    let key = c.switch_key(&s.id);
    let on = c.switches.contains(&key);
    let tip = |ui: &mut egui::Ui| {
        ui.set_max_width(420.0);
        reason(ui, &s.reason);
    };
    if chip(ui, symbol(&s.id), &s.label, on).on_hover_ui(tip).clicked() {
        if on {
            c.switches.remove(&key);
        } else {
            c.switches.insert(key);
        }
    }
}

/// Name, slider and the value in words; 0 means "egal".
fn value_row(ui: &mut egui::Ui, name: &str, hint: &str, v: &mut u32, max: u32, show: impl Fn(u32) -> String) {
    ui.label(name).on_hover_text(hint);
    theme::slider(ui, egui::Slider::new(v, 0..=max).show_value(false));
    let text = if *v == 0 { theme::dim("egal") } else { RichText::new(show(*v)).color(pal().gold_bright).strong() };
    ui.add_sized([70.0, 18.0], egui::Label::new(text).halign(Align::LEFT));
}

/// Pro mode: the values at the top of a waystone.
fn stone_values(ui: &mut egui::Ui, c: &mut Choice) {
    const HINTS: [&str; 5] = [
        "Bessere Drops",
        "Größere Gruppen",
        "Mehr Magic und Rare Monster",
        "Monster sind stärker und geben mehr. Hohe Werte sind gefährlich.",
        "Mehr Waystones, und auch mehr Fragmente von Bossen",
    ];
    let p = &mut c.stone;
    ui.columns(2, |cols| {
        egui::Grid::new("regex_values").num_columns(3).spacing([10.0, 8.0]).show(&mut cols[0], |ui| {
            for (i, (name, max, _)) in VALUES.iter().enumerate() {
                let mut v = p.min.all()[i];
                value_row(ui, &format!("{} {name}", VALUE_SYMBOLS[i]), HINTS[i], &mut v, *max, |v| format!("ab {v} %"));
                p.min.set(i, v);
                ui.end_row();
            }
        });
        egui::Grid::new("regex_base").num_columns(3).spacing([10.0, 8.0]).show(&mut cols[1], |ui| {
            ui.label("🏆 Tier");
            theme::slider(ui, egui::Slider::new(&mut p.tier, 1..=MAX_TIER).show_value(false));
            let text = match p.tier {
                0 | 1 => "egal".to_string(),
                MAX_TIER => format!("nur {MAX_TIER}"),
                t => format!("ab {t}"),
            };
            ui.label(RichText::new(text).color(pal().gold_bright).strong());
            ui.end_row();

            ui.label("❤ Revives").on_hover_text("0 Revives haben Waystones mit 6 oder mehr Mods: am meisten Beute, aber stirbst du einmal, ist die Map verloren.");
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
        ui.add_space(24.0);
        value_row(ui, "🔁 Uses", "Wie oft das Tablet noch benutzt werden kann", &mut c.tablet.uses, USES, |v| format!("ab {v}"));
    });
    ui.label(theme::dim("Unten anhaken, was du suchst, und den Mindestwert einstellen.").small());
}

/// One build switch, with the reason why it is suggested.
fn switch(ui: &mut egui::Ui, c: &mut Choice, s: &Switch, why: &str) {
    let key = c.switch_key(&s.id);
    let mut on = c.switches.contains(&key);
    ui.horizontal(|ui| {
        let tip = |ui: &mut egui::Ui| {
            ui.set_max_width(420.0);
            reason(ui, &s.reason);
        };
        if ui.checkbox(&mut on, &s.label).on_hover_ui(tip).changed() {
            if on {
                c.switches.insert(key);
            } else {
                c.switches.remove(&key);
            }
        }
        if !why.is_empty() {
            ui.label(theme::dim(why).small());
        }
    });
}

/// The regex itself, and in one line each what lights up and what stays dark.
fn explain(ui: &mut egui::Ui, c: &Choice, b: &Built) {
    egui::Frame::new().fill(pal().bg).stroke(Stroke::new(1.0_f32, pal().border)).corner_radius(5).inner_margin(egui::Margin::symmetric(9, 6)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.add(egui::Label::new(RichText::new(&b.regex).monospace().size(12.5).color(pal().text)).wrap()).on_hover_text(format!("{} von {MAX_LEN} Zeichen", b.regex.len()));
    });
    ui.add_space(2.0);
    let names = |mods: &[&'static Mod]| {
        let some: Vec<&str> = mods.iter().take(3).map(|m| m.de.as_str()).collect();
        let more = if mods.len() > 3 { format!(" und {} weitere", mods.len() - 3) } else { String::new() };
        format!("{}{more}", some.join(" · "))
    };
    ui.horizontal(|ui| {
        ui.label(RichText::new("✔").color(GOOD));
        ui.label(wanted(c));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(theme::dim(format!("{} / {MAX_LEN} Zeichen", b.regex.len())).small());
        });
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
        (false, Kind::Waystones) => c.level() <= 2,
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
