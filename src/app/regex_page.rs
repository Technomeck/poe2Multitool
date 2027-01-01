//! "Regex-Ersteller": a search for the stash (waystones, tablets), simple by strictness or "Pro" value by value.

use super::{page_header, App};
use crate::regex::{build, worst, hints, share, Built, Choice, Danger, Kind, Mod, Rating, Reason, Switch, DATA, LEVELS, MAX_LEN, MAX_TIER, USES, VALUES};
use crate::theme::{self, *};
use crate::win;
use eframe::egui::{self, Align, Color32, Layout, RichText, Sense};
use std::time::{Duration, Instant};

/// Mechanics in the order of the page.
const MECHANICS: [&str; 9] = ["abyss", "breach", "ritual", "delirium", "expedition", "temple", "irradiated", "overseer", "allgemein"];

const LEVEL_NAMES: [&str; 5] = ["fast alles", "locker", "mittel", "streng", "nur das Beste"];

#[derive(Default)]
pub(super) struct RegexPage {
    copied: Option<Instant>,
    /// the same for the buttons of `sort_out`
    sorted: Option<Instant>,
    /// hits of 100 waystones, worked out for this choice
    share: Option<(Choice, f64)>,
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

/// "Gesucht: …" in plain words.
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
                    need.push("0 Revives (6 oder mehr Mods)".into());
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
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                for (pro, name, hint) in [(true, "Pro", "Jeden Wert und jeden Mod selbst einstellen"), (false, "Einfach", "Nur sagen, wie streng gefiltert wird")] {
                    if ui.selectable_label(c.pro == pro, RichText::new(name).size(15.0)).on_hover_text(hint).clicked() {
                        c.pro = pro;
                    }
                }
                ui.label(theme::dim("Bedienung:"));
            });
        });
        if c.kind == Kind::Tablets {
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                for id in MECHANICS {
                    let Some(m) = DATA.tablets.mechanics.get(id) else { continue };
                    let mut button = ui.selectable_label(c.mechanic == id, &m.label);
                    if id == "allgemein" {
                        button = button.on_hover_text("Tablets jeder Art, bewertet nur nach den Mods, die jedes Tablet haben kann");
                    }
                    if button.clicked() {
                        c.mechanic = id.into();
                    }
                }
            });
        }
        ui.add_space(8.0);

        theme::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            match (c.pro, c.kind) {
                (false, _) => strictness(ui, &mut c),
                (true, Kind::Waystones) => stone_values(ui, &mut c),
                (true, Kind::Tablets) => tablet_values(ui, &mut c),
            }
        });
        ui.add_space(8.0);

        self.regex_result(ui, &c);
        ui.add_space(8.0);
        if c.kind == Kind::Waystones {
            sort_out(ui, &mut self.regex_page.sorted);
            ui.add_space(8.0);
            self.regex_build(ui, &mut c);
        }
        single_mods(ui, &mut c);
        sources(ui);

        ui.add_space(10.0);
        ui.label(theme::dim(format!("Mods und Bewertungen für Patch {}, geprüft am {}. Mod-Texte von poe2.re.", DATA.patch, german(&DATA.checked))).small());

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
            (Some(n), 0) => format!("Mein Build: {n}"),
            (Some(n), on) => format!("Mein Build: {n} ({on} Haken)"),
            (None, 0) => "Mein Build (optional)".to_string(),
            (None, on) => format!("Mein Build ({on} Haken)"),
        };
        egui::CollapsingHeader::new(RichText::new(title).color(pal().gold)).id_salt("regex_build").show(ui, |ui| {
            ui.label(theme::dim("Auf poe.ninja deinen Charakter öffnen, beim Feld „Import Code for Path of Building“ kopieren und hier einfügen. Gilt auch für den Build-Vergleich."));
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
            ui.label(theme::dim("Jeder Haken blendet weitere Waystones aus. Die Zahl unter der Regex zeigt, wie viele übrig bleiben. Cooldowns, Stillstehen und niedrigen Schaden kann die App nicht erkennen.").small());
        });
    }

    fn regex_result(&mut self, ui: &mut egui::Ui, c: &Choice) {
        let page = &mut self.regex_page;
        if c.kind == Kind::Waystones && page.share.as_ref().map_or(true, |(of, _)| of != c) {
            page.share = Some((c.clone(), share(c)));
        }
        theme::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            match build(c) {
                Ok(b) => {
                    show_result(ui, c, &b, &mut page.copied);
                    if let Some((_, share)) = page.share.as_ref().filter(|_| c.kind == Kind::Waystones) {
                        show_share(ui, c, *share);
                    }
                }
                Err(e) => {
                    ui.label(RichText::new(e).color(pal().gold));
                }
            }
        });
    }
}

/// "Schlechteste aussortieren": two regexes to clean up a full stash tab once.
fn sort_out(ui: &mut egui::Ui, copied: &mut Option<Instant>) {
    let w = worst();
    theme::card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(RichText::new("Schlechteste aussortieren").color(pal().gold)).on_hover_ui(|ui| {
                ui.set_max_width(420.0);
                reason(ui, w.reason);
            });
            for (name, regex, hint) in [
                ("📋 Nur die schlechtesten zeigen", &w.show, "Was leuchtet, kann raus: in einen anderen Tab, verkaufen oder beim Reforgen verbrauchen"),
                ("📋 Schlechteste ausblenden", &w.hide, "Die schlechtesten werden dunkel, alles andere leuchtet"),
            ] {
                if ui.button(name).on_hover_text(format!("{hint}\n{regex}")).clicked() {
                    ui.ctx().copy_text(regex.clone());
                    *copied = Some(Instant::now());
                }
            }
            copied_note(ui, *copied, "Kopiert");
        });
        let names: Vec<&str> = w.mods.iter().map(|m| m.de.as_str()).collect();
        ui.label(theme::dim(format!("Waystones mit: {}. Das sind etwa {:.0} von 100 mit 6 Mods.", names.join(" · "), w.share)).small());
    });
}

/// How strict the choice is, so that nobody ends up with an empty stash tab without knowing why.
fn show_share(ui: &mut egui::Ui, c: &Choice, share: f64) {
    if c.pro && c.stone.revives.is_some_and(|r| r > 0) {
        return;
    }
    let (text, color) = match share {
        0.0 => ("Kein Waystone mit 6 Mods kann das erfüllen. Mehr als 6 Mods gibt es nur durch Corrupten.".to_string(), BAD),
        s if s < 1.0 => ("Sehr streng: Von 100 zufälligen Waystones mit 6 Mods passt weniger als einer.".to_string(), BAD),
        s => (format!("Von 100 zufälligen Waystones mit 6 Mods passen etwa {s:.0}."), if s < 5.0 { Color32::from_rgb(232, 150, 84) } else { pal().text }),
    };
    ui.add_space(4.0);
    ui.label(RichText::new(text).color(color)).on_hover_text("Berechnet aus den Mods, die es gibt, und dem, was jeder oben auf dem Waystone dazugibt. Dein Mindest-Tier ist nicht eingerechnet.");
}

/// Simple mode: one slider, and the lowest tier for those who do not play tier 15 yet.
fn strictness(ui: &mut egui::Ui, c: &mut Choice) {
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
                value_row(ui, name, HINTS[i], &mut v, *max, |v| format!("ab {v} %"));
                p.min.set(i, v);
                ui.end_row();
            }
        });
        egui::Grid::new("regex_base").num_columns(3).spacing([10.0, 8.0]).show(&mut cols[1], |ui| {
            ui.label("Tier");
            theme::slider(ui, egui::Slider::new(&mut p.tier, 1..=MAX_TIER).show_value(false));
            let text = match p.tier {
                0 | 1 => "egal".to_string(),
                MAX_TIER => format!("nur {MAX_TIER}"),
                t => format!("ab {t}"),
            };
            ui.label(RichText::new(text).color(pal().gold_bright).strong());
            ui.end_row();

            ui.label("Revives").on_hover_text("0 Revives haben Waystones mit 6 oder mehr Mods: am meisten Beute, aber stirbst du einmal, ist die Map verloren.");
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

            ui.label("Corrupted").on_hover_text("Corrupted Waystones lassen sich nicht mehr verändern.");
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
        value_row(ui, "Uses", "Wie oft das Tablet noch benutzt werden kann", &mut c.tablet.uses, USES, |v| format!("ab {v}"));
    });
    ui.label(theme::dim("Unten bei „Einzelne Mods“ hakst du an, was du suchst. Bei Mods mit einer Zahl stellst du daneben den Mindestwert ein.").small());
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

fn copied_note(ui: &mut egui::Ui, at: Option<Instant>, text: &str) {
    if at.is_some_and(|t| t.elapsed() < Duration::from_secs(6)) {
        ui.label(RichText::new(text).color(GOOD));
        ui.ctx().request_repaint_after(Duration::from_secs(1));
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
        copied_note(ui, *copied, "Kopiert – im Spiel in der Truhe Ctrl+F, dann Ctrl+V");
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
    if c.kind == Kind::Waystones && if c.pro { c.stone.revives == Some(0) } else { c.level() == 5 } {
        ui.add_space(4.0);
        ui.label(RichText::new("⚠ 0 Revives: Stirbst du einmal, ist die Map mit allem darin verloren.").color(BAD).strong());
    }
    // without mods on them these items are found although nobody knows what is on them
    let any = match (c.pro, c.kind) {
        (false, Kind::Waystones) => c.level() <= 2,
        (true, Kind::Waystones) => c.stone.min == Default::default() && c.stone.revives.is_none(),
        (_, Kind::Tablets) => b.mods.is_empty(),
    };
    if any {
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

/// Every single mod; closed in the simple mode until the player opens it.
fn single_mods(ui: &mut egui::Ui, c: &mut Choice) {
    let title = if c.adjusted() { "Einzelne Mods (geändert)" } else { "Einzelne Mods" };
    let id = if c.pro { "regex_mods_pro" } else { "regex_mods" };
    egui::CollapsingHeader::new(RichText::new(title).color(pal().gold)).id_salt(id).default_open(c.pro).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(theme::dim(match c.kind {
                Kind::Waystones => "Haken = Waystones mit diesem Mod ausblenden.",
                Kind::Tablets => "Haken = nach diesem Mod suchen.",
            }));
            if c.adjusted() && ui.small_button("Auf Standard zurücksetzen").on_hover_text("Auch die Haken bei „Mein Build“ und die Regler im Pro-Modus").clicked() {
                c.reset();
            }
        });
        if c.kind == Kind::Tablets {
            for s in c.switches() {
                switch(ui, c, s, "");
            }
        }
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
