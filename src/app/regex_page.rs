//! "Regex-Ersteller": a search for the stash (waystones, tablets) by mechanic and strictness.

use super::{page_header, App};
use crate::regex::{build, Built, Choice, Danger, Kind, Mod, Rating, Reason, DATA, LEVELS, MAX_LEN, MAX_TIER};
use crate::theme::{self, *};
use crate::win;
use eframe::egui::{self, Align, Color32, Layout, RichText, Sense};
use std::time::{Duration, Instant};

/// Mechanics in the order of the page; those without data yet are greyed out.
const MECHANICS: [(&str, &str); 9] = [
    ("abyss", "Abyss"),
    ("breach", "Breach"),
    ("ritual", "Ritual"),
    ("delirium", "Delirium"),
    ("expedition", "Expedition"),
    ("temple", "Temple"),
    ("irradiated", "Irradiated"),
    ("overseer", "Overseer"),
    ("allgemein", "Allgemein"),
];

const LEVEL_NAMES: [&str; 5] = ["fast alles", "locker", "mittel", "streng", "nur das Beste"];

#[derive(Default)]
pub(super) struct RegexPage {
    copied: Option<Instant>,
}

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

/// "Gesucht: …" in plain words.
fn wanted(c: &Choice) -> String {
    match c.kind {
        Kind::Waystones => {
            let mut s = match c.tier() {
                0 | 1 => "Waystones jedes Tiers".to_string(),
                MAX_TIER => format!("Waystones Tier {MAX_TIER}"),
                t => format!("Waystones ab Tier {t}"),
            };
            if let Some(r) = c.rarity() {
                s += &format!(" mit mindestens {r} % Item Rarity");
            }
            if c.level() == 5 {
                s += " und 0 Revives (6 oder mehr Mods)";
            }
            s
        }
        Kind::Tablets => {
            let name = MECHANICS.iter().find(|m| m.0 == c.mechanic).map_or("", |m| m.1);
            match c.level() {
                1 => format!("Alle {name} Tablets"),
                5 => format!("{name} Tablets mit Item Rarity und mindestens einem dieser Mods"),
                _ => format!("{name} Tablets mit mindestens einem dieser Mods"),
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

impl App {
    pub(super) fn page_regex(&mut self, ui: &mut egui::Ui) {
        page_header(
            ui,
            "Regex-Ersteller",
            "",
            "Findet die guten Waystones und Tablets in deiner Truhe. Auswählen, kopieren und im Spiel unten in der Truhe ins Suchfeld \
             einfügen (Ctrl+F, Ctrl+V): Was passt, leuchtet. Für den englischen Spielclient.",
        );
        let mut c = self.draft.regex.clone();

        ui.horizontal(|ui| {
            for (kind, name) in [(Kind::Waystones, "Waystones"), (Kind::Tablets, "Tablets")] {
                if ui.selectable_label(c.kind == kind, RichText::new(name).size(17.0)).clicked() {
                    c.kind = kind;
                }
                ui.add_space(4.0);
            }
        });
        ui.add_space(4.0);
        match c.kind {
            Kind::Waystones => {
                ui.label(theme::dim("Gilt für jede Mechanik: Die Mods auf Waystones sind überall dieselben."));
            }
            Kind::Tablets => {
                ui.horizontal_wrapped(|ui| {
                    for (id, name) in MECHANICS {
                        let ready = DATA.tablets.mechanics.contains_key(id);
                        let label = egui::Button::selectable(c.mechanic == id, name);
                        if ui.add_enabled(ready, label).on_disabled_hover_text("Kommt als Nächstes").clicked() {
                            c.mechanic = id.into();
                        }
                    }
                });
            }
        }
        ui.add_space(8.0);

        theme::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new("Wie strikt?").color(pal().gold));
                let mut level = c.level();
                theme::slider(ui, egui::Slider::new(&mut level, LEVELS).show_value(false));
                c.set_level(level);
                ui.label(RichText::new(format!("{level} – {}", LEVEL_NAMES[level as usize - 1])).color(pal().gold_bright).strong());
                // here and not below the result: there they would move with every click
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let many = ui.add_enabled(level < *LEVELS.end(), egui::Button::new("Zu viele Treffer"));
                    if many.on_hover_text("Eine Stufe strenger").clicked() {
                        c.set_level(level + 1);
                    }
                    let few = ui.add_enabled(level > *LEVELS.start(), egui::Button::new("Zu wenig Treffer"));
                    if few.on_hover_text("Eine Stufe lockerer").clicked() {
                        c.set_level(level - 1);
                    }
                });
            });
            if c.kind == Kind::Waystones {
                ui.horizontal(|ui| {
                    ui.label(theme::dim("Mindest-Tier:"));
                    let mut auto = c.min_tier.is_none();
                    if ui.checkbox(&mut auto, "passend zur Stufe").changed() {
                        c.min_tier = if auto { None } else { Some(c.tier()) };
                    }
                    let mut tier = c.tier();
                    ui.add_enabled_ui(!auto, |ui| {
                        if ui.add(egui::DragValue::new(&mut tier).range(1..=MAX_TIER).prefix("Tier ")).changed() {
                            c.min_tier = Some(tier);
                        }
                    });
                });
            }
        });
        ui.add_space(8.0);

        self.regex_result(ui, &c);
        ui.add_space(8.0);
        adjust(ui, &mut c);
        sources(ui);

        ui.add_space(10.0);
        ui.label(theme::dim(format!("Mods und Bewertungen für Patch {}, geprüft am {}. Mod-Texte von poe2.re.", DATA.patch, german(&DATA.checked))).small());

        if c != self.draft.regex {
            self.draft.regex = c;
            let ctx = ui.ctx().clone();
            self.apply_settings(&ctx);
        }
    }

    fn regex_result(&mut self, ui: &mut egui::Ui, c: &Choice) {
        let copied = &mut self.regex_page.copied;
        theme::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            match build(c) {
                Ok(b) => show_result(ui, c, &b, copied),
                Err(e) => {
                    ui.label(RichText::new(e).color(pal().gold));
                }
            }
        });
    }
}

fn show_result(ui: &mut egui::Ui, c: &Choice, b: &Built, copied: &mut Option<Instant>) {
    egui::Frame::new().fill(pal().bg).stroke(egui::Stroke::new(1.0_f32, pal().border_bright)).corner_radius(5).inner_margin(10).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.add(egui::Label::new(RichText::new(&b.regex).monospace().size(14.0).color(pal().text)).wrap());
    });
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        if ui.button(RichText::new("📋 Regex kopieren").color(pal().gold_bright).size(15.0)).clicked() {
            ui.ctx().copy_text(b.regex.clone());
            *copied = Some(Instant::now());
        }
        ui.label(theme::dim(format!("{} / {MAX_LEN} Zeichen", b.regex.len())));
        if copied.is_some_and(|t| t.elapsed() < Duration::from_secs(6)) {
            ui.label(RichText::new("Kopiert – im Spiel in der Truhe Ctrl+F, dann Ctrl+V").color(GOOD));
            ui.ctx().request_repaint_after(Duration::from_secs(1));
        }
    });
    ui.add_space(6.0);

    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Gesucht:").color(pal().gold));
        ui.label(wanted(c));
    });
    match c.kind {
        Kind::Waystones if !b.mods.is_empty() => {
            ui.label(RichText::new("Ausgeblendet, wenn einer dieser Mods drauf ist:").color(pal().gold));
            mod_list(ui, c, &b.mods);
        }
        _ => mod_list(ui, c, &b.mods),
    }
    if !b.dropped.is_empty() {
        ui.add_space(4.0);
        ui.label(RichText::new(format!("Passt nicht mehr in {MAX_LEN} Zeichen und ist deshalb weggefallen:")).color(BAD));
        mod_list(ui, c, &b.dropped);
    }
    if c.kind == Kind::Waystones && c.level() == 5 {
        ui.add_space(4.0);
        ui.label(RichText::new("⚠ 0 Revives: Stirbst du einmal, ist die Map mit allem darin verloren.").color(BAD).strong());
    }
    // without mods on them these items are found although nobody knows what is on them
    if c.level() <= if c.kind == Kind::Waystones { 2 } else { 1 } {
        ui.add_space(2.0);
        ui.label(theme::dim("Unidentifizierte Items zeigen keine Mods und leuchten deshalb mit. Identifiziere sie zuerst.").small());
    }
}

/// Where the ratings come from, newest first.
fn sources(ui: &mut egui::Ui) {
    egui::CollapsingHeader::new(RichText::new("Quellen").color(pal().gold)).id_salt("regex_sources").show(ui, |ui| {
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

/// "Anpassen": switches for builds and every single mod, closed until the player opens it.
fn adjust(ui: &mut egui::Ui, c: &mut Choice) {
    let title = if c.adjusted() { "Anpassen (geändert)" } else { "Anpassen" };
    egui::CollapsingHeader::new(RichText::new(title).color(pal().gold)).id_salt("regex_adjust").show(ui, |ui| {
        if c.adjusted() && ui.button("Auf Standard zurücksetzen").clicked() {
            c.reset();
        }
        ui.add_space(4.0);
        for s in c.switches() {
            let key = c.key(&s.id);
            let mut on = c.switches.contains(&key);
            if ui.checkbox(&mut on, &s.label).on_hover_ui(|ui| { ui.set_max_width(420.0); reason(ui, &s.reason) }).changed() {
                if on {
                    c.switches.insert(key);
                } else {
                    c.switches.remove(&key);
                }
            }
        }
        ui.add_space(8.0);
        ui.label(theme::dim(match c.kind {
            Kind::Waystones => "Einzelne Mods: Haken = Waystones mit diesem Mod ausblenden. Ein selbst gesetzter Haken gilt auf jeder Stufe.",
            Kind::Tablets => "Einzelne Mods: Haken = nach diesem Mod suchen. Ein selbst gesetzter Haken gilt ab Stufe 2.",
        }));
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
                    let rated = c.reason(&m.id);
                    let unsure = rated.unwrap_or(&m.reason).unsure.is_some();
                    let label = if unsure { format!("{} (unsicher)", m.de) } else { m.de.clone() };
                    let mut on = c.is_active(m);
                    if cols[i / half].checkbox(&mut on, label).on_hover_ui(|ui| mod_tip(ui, m, rated)).changed() {
                        c.toggle(m);
                    }
                }
            });
        }
    });
}
