//! Dashboard page "Build-Vergleich": two poe.ninja characters side by side and a request for Claude.

use super::{page_header, App};
use crate::builds::{self, Build, Passive};
use crate::theme::{self, *};
use crate::win;
use eframe::egui::{self, Color32, RichText};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Somewhere between fine and a problem.
const WORSE: Color32 = Color32::from_rgb(230, 160, 70);

#[derive(Default, Serialize, Deserialize)]
struct Codes {
    mine: String,
    theirs: String,
}

#[derive(Default)]
pub(super) struct BuildPage {
    codes: Codes,
    loaded: bool,
    /// (code it was read from, result)
    mine: Option<(String, Result<Build, String>)>,
    theirs: Option<(String, Result<Build, String>)>,
    question: String,
    copied: Option<Instant>,
    tree_error: Option<String>,
}

impl BuildPage {
    pub(super) fn load(&mut self) {
        if !self.loaded {
            self.loaded = true;
            if let Some(c) = std::fs::read_to_string(codes_path()).ok().and_then(|t| serde_json::from_str(&t).ok()) {
                self.codes = c;
            }
        }
        refresh(&mut self.mine, &self.codes.mine);
    }

    fn save(&self) {
        if let Ok(json) = serde_json::to_string(&self.codes) {
            let _ = std::fs::write(codes_path(), json);
        }
    }

    /// The player's own character, also used by the regex builder.
    pub(super) fn set_mine(&mut self, code: &str) {
        self.codes.mine = code.to_string();
        refresh(&mut self.mine, &self.codes.mine);
        self.save();
    }

    pub(super) fn has_mine(&self) -> bool {
        !self.codes.mine.trim().is_empty()
    }

    pub(super) fn mine_result(&self) -> Option<&Result<Build, String>> {
        self.mine.as_ref().map(|(_, r)| r)
    }

    pub(super) fn my_build(&self) -> Option<&Build> {
        parsed(&self.mine)
    }
}

fn codes_path() -> std::path::PathBuf {
    crate::settings::data_dir().join("builds.json")
}

/// Re-reads a code only when it changed.
fn refresh(slot: &mut Option<(String, Result<Build, String>)>, code: &str) {
    if slot.as_ref().map_or(true, |(c, _)| c != code) {
        let res = if code.trim().is_empty() { Err(String::new()) } else { builds::parse_code(code) };
        *slot = Some((code.to_string(), res));
    }
}

fn parsed(slot: &Option<(String, Result<Build, String>)>) -> Option<&Build> {
    slot.as_ref().and_then(|(_, r)| r.as_ref().ok())
}

impl App {
    pub(super) fn page_builds(&mut self, ui: &mut egui::Ui) {
        page_header(
            ui,
            "Build-Vergleich",
            "",
            "Vergleiche deinen Charakter mit dem eines starken Spielers. Auf poe.ninja den Charakter öffnen, beim Feld \
             „Import Code for Path of Building“ den Code kopieren und hier einfügen. Danach bekommst du eine fertige Anfrage \
             für Claude: Claude fragt zuerst, was du verbessern willst, und sagt dir dann, was du ändern solltest.",
        );
        let p = &mut self.builds;
        p.load();

        theme::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            let mut changed = false;
            for (label, code, slot) in [("Dein Charakter", &mut p.codes.mine, &mut p.mine), ("Vergleichs-Build", &mut p.codes.theirs, &mut p.theirs)] {
                ui.label(RichText::new(label).color(pal().gold));
                changed |= ui
                    .add(egui::TextEdit::singleline(code).hint_text("Path-of-Building-Code von poe.ninja einfügen (Ctrl+V)").desired_width(f32::INFINITY))
                    .changed();
                refresh(slot, code);
                match slot.as_ref().map(|(_, r)| r) {
                    Some(Ok(b)) => {
                        let skill = b.main_skill().map_or(String::new(), |s| format!(" · {s}"));
                        ui.label(RichText::new(format!("✔ {}{skill}", b.title())).color(GOOD).small());
                    }
                    Some(Err(e)) if !e.is_empty() => {
                        ui.label(RichText::new(e).color(BAD).small());
                    }
                    _ => {}
                }
                ui.add_space(6.0);
            }
            if changed {
                p.save();
            }
            if ui.button("poe.ninja öffnen").on_hover_text("Charakter suchen, Seite öffnen, Code kopieren").clicked() {
                win::open_url("https://poe.ninja/poe2/builds");
            }
        });

        let (Some(mine), Some(theirs)) = (parsed(&self.builds.mine).cloned(), parsed(&self.builds.theirs).cloned()) else {
            return;
        };
        let tree = self.passive_tree(ui.ctx());
        ui.add_space(10.0);
        self.ask_claude(ui, &mine, &theirs, tree.as_deref());
        ui.add_space(10.0);
        stats_card(ui, &mine, &theirs);
        ui.add_space(10.0);
        skills_card(ui, &mine, &theirs);
        ui.add_space(10.0);
        gear_card(ui, &mine, &theirs);
        ui.add_space(10.0);
        let tree_error = self.builds.tree_error.clone();
        passives_card(ui, &mine, &theirs, tree.as_deref(), tree_error.as_deref());
    }

    /// Notable names, loaded once in the background (None while loading or if it failed).
    fn passive_tree(&mut self, ctx: &egui::Context) -> Option<Arc<HashMap<u32, Passive>>> {
        if self.builds.tree_error.is_some() {
            return None;
        }
        let ctx = ctx.clone();
        match builds::TREE.get_or_start(builds::load_tree, move || ctx.request_repaint()) {
            Ok(t) => t,
            Err(e) => {
                self.builds.tree_error = Some(e);
                None
            }
        }
    }

    fn ask_claude(&mut self, ui: &mut egui::Ui, mine: &Build, theirs: &Build, tree: Option<&HashMap<u32, Passive>>) {
        let p = &mut self.builds;
        theme::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Claude fragen").color(pal().gold));
            ui.label(theme::dim("Eigene Frage (optional). Leer lassen: Claude fragt dich zuerst, ob du mehr Schaden, mehr Überleben, schnelleres Mapping … willst.").small());
            ui.add(egui::TextEdit::multiline(&mut p.question).hint_text("z. B. Warum sterbe ich ständig an Bossen?").desired_rows(2).desired_width(f32::INFINITY));
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui.button(RichText::new("📋 Anfrage kopieren").color(pal().gold_bright)).clicked() {
                    ui.ctx().copy_text(builds::claude_request(mine, theirs, tree, &p.question));
                    p.copied = Some(Instant::now());
                }
                if ui.button("claude.ai öffnen").clicked() {
                    win::open_url("https://claude.ai/new");
                }
                if p.copied.is_some_and(|t| t.elapsed() < Duration::from_secs(10)) {
                    ui.label(RichText::new("Kopiert – in claude.ai einfügen (Ctrl+V) und abschicken").color(GOOD));
                    ui.ctx().request_repaint_after(Duration::from_secs(1));
                }
            });
            if tree.is_none() && p.tree_error.is_none() {
                ui.label(theme::dim("Passivbaum wird noch geladen – kurz warten, dann stehen auch die Notables in der Anfrage.").small());
            }
        });
    }
}

fn header(ui: &mut egui::Ui, mine: &Build, theirs: &Build) {
    ui.label("");
    ui.label(RichText::new(format!("Du ({})", mine.title())).color(pal().gold).strong());
    ui.label(RichText::new(format!("Vergleich ({})", theirs.title())).color(pal().gold).strong());
    ui.end_row();
}

fn stats_card(ui: &mut egui::Ui, mine: &Build, theirs: &Build) {
    theme::card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new("Werte").color(pal().gold));
        ui.label(theme::dim("Rot = deutlich schlechter (unter halb so viel, Resistenz unter 50 %), orange = schlechter. Berechnet von Path of Building, nur ungefähr.").small());
        ui.add_space(4.0);
        egui::Grid::new("build_stats").num_columns(3).striped(true).spacing([24.0, 4.0]).show(ui, |ui| {
            header(ui, mine, theirs);
            for (label, key, _, unit) in builds::STATS {
                let (m, t) = (mine.stat(key), theirs.stat(key));
                if m.unwrap_or(0.0) == 0.0 && t.unwrap_or(0.0) == 0.0 {
                    continue;
                }
                let color = match (m, t) {
                    (Some(m), Some(t)) => [pal().text, WORSE, BAD][builds::badness(key, m, t) as usize],
                    _ => pal().text,
                };
                ui.label(*label);
                ui.label(RichText::new(m.map_or("–".into(), |v| builds::fmt_stat(v, unit))).color(color));
                ui.label(RichText::new(t.map_or("–".into(), |v| builds::fmt_stat(v, unit))).color(pal().text_dim));
                ui.end_row();
            }
        });
    });
}

fn skills_card(ui: &mut egui::Ui, mine: &Build, theirs: &Build) {
    theme::card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new("Skills und Supports des Vergleichs-Builds").color(pal().gold));
        ui.add_space(4.0);
        for d in builds::skill_diffs(mine, theirs) {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(d.skill).color(GEM).strong());
                if d.missing {
                    ui.label(RichText::new("nutzt du nicht").color(WORSE));
                } else if d.theirs_only.is_empty() && d.mine_only.is_empty() {
                    ui.label(RichText::new("gleiche Supports").color(GOOD));
                } else {
                    if !d.theirs_only.is_empty() {
                        ui.label(theme::dim("nur im Vergleich:"));
                        ui.label(RichText::new(d.theirs_only.join(", ")).color(WORSE));
                    }
                    if !d.mine_only.is_empty() {
                        ui.label(theme::dim("nur du:"));
                        ui.label(d.mine_only.join(", "));
                    }
                }
            });
        }
    });
}

fn rarity_color(r: &str) -> Color32 {
    match r {
        "UNIQUE" | "RELIC" => UNIQUE,
        "RARE" => RARE,
        "MAGIC" => MAGIC,
        _ => pal().text,
    }
}

fn gear_card(ui: &mut egui::Ui, mine: &Build, theirs: &Build) {
    theme::card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new("Ausrüstung").color(pal().gold));
        ui.label(theme::dim("Maus über ein Item: seine Mods.").small());
        ui.add_space(4.0);
        let mut slots: Vec<&str> = mine.items.iter().chain(&theirs.items).map(|i| i.slot.as_str()).collect();
        slots.dedup();
        let mut seen = std::collections::HashSet::new();
        slots.retain(|s| seen.insert(*s));
        egui::Grid::new("build_gear").num_columns(3).striped(true).spacing([24.0, 4.0]).show(ui, |ui| {
            header(ui, mine, theirs);
            for slot in slots {
                ui.label(theme::dim(slot));
                for b in [mine, theirs] {
                    match b.items.iter().find(|i| i.slot == slot) {
                        Some(it) => {
                            let tip = if it.mods.is_empty() { it.title() } else { format!("{}\n\n{}", it.title(), it.mods.join("\n")) };
                            ui.label(RichText::new(it.title()).color(rarity_color(&it.rarity))).on_hover_text(tip);
                        }
                        None => {
                            ui.label(theme::dim("–"));
                        }
                    }
                }
                ui.end_row();
            }
        });
    });
}

fn passives_card(ui: &mut egui::Ui, mine: &Build, theirs: &Build, tree: Option<&HashMap<u32, Passive>>, error: Option<&str>) {
    theme::card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(format!("Passivbaum (du {} Punkte, Vergleich {})", mine.nodes.len(), theirs.nodes.len())).color(pal().gold));
        let Some(tree) = tree else {
            match error {
                Some(e) => ui.label(theme::dim(format!("Namen der Passives nicht verfügbar: {e}")).small()),
                None => ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(theme::dim("Lade Passivbaum…"));
                }).response,
            };
            return;
        };
        for (label, list) in [("Nur im Vergleichs-Build", builds::passives_only(theirs, mine, tree)), ("Nur bei dir", builds::passives_only(mine, theirs, tree))] {
            ui.add_space(4.0);
            ui.label(theme::dim(format!("{label} ({}):", list.len())));
            ui.horizontal_wrapped(|ui| {
                for p in list {
                    let text = RichText::new(&p.name).color(if p.keystone { pal().gold_bright } else if p.ascendancy { UNIQUE } else { pal().text });
                    ui.label(if p.keystone { text.strong() } else { text }).on_hover_text(p.stats.join("\n"));
                    ui.label(theme::dim("·"));
                }
            });
        }
        ui.label(theme::dim("Gold = Keystone, braun = Ascendancy, Maus drüber: Wirkung.").small());
    });
}
