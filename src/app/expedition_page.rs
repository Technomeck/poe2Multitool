//! "Expedition Help": verdict on the scanned island rumours, the sagas, and the list of all rumours.

use super::App;
use crate::economy::EconomyData;
use crate::expedition::{self, Advice, Rating, Rumour, Scan, RUMOURS, SAGAS};
use crate::theme::{self, *};
use eframe::egui::{self, Align, Color32, Layout, RichText};

/// Long texts need more contrast than TEXT has on the cards.
const BODY: Color32 = CURRENCY;

fn rating_color(r: Rating) -> Color32 {
    match r {
        Rating::Top => GOLD_BRIGHT,
        Rating::Good => GOOD,
        Rating::Okay => CURRENCY,
        Rating::Weak => BAD,
    }
}

fn drops_line(ui: &mut egui::Ui, drops: &[&str], eco: Option<&EconomyData>) {
    let Some(eco) = eco else { return };
    let mut priced: Vec<(&str, f64)> = drops.iter().filter_map(|d| expedition::price(eco, d).map(|p| (*d, p))).collect();
    priced.sort_by(|a, b| b.1.total_cmp(&a.1));
    if !priced.is_empty() {
        let text: Vec<String> = priced.iter().take(4).map(|(n, p)| format!("{n} {}", eco.format(*p))).collect();
        ui.label(RichText::new(format!("Möglich: {}", text.join(" · "))).color(GOLD).small());
    }
}

fn rumour_row(ui: &mut egui::Ui, r: &Rumour, eco: Option<&EconomyData>) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(r.text).color(GOLD_BRIGHT).strong());
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(RichText::new(r.rating.label()).color(rating_color(r.rating)).strong());
        });
    });
    let tier = if r.tier > 0 { format!(" · Waystone ab T{}", r.tier) } else { String::new() };
    ui.label(theme::dim(format!("{}{tier}", r.island)).small());
    ui.label(RichText::new(r.what).color(BODY));
    drops_line(ui, r.drops, eco);
}

impl App {
    pub(super) fn body_expedition(&mut self, ui: &mut egui::Ui, dashboard: bool) {
        let eco = self.eco();
        let eco = eco.as_deref();
        let hotkey = self.sh.settings().hotkeys.expedition;
        let scan = match &self.expedition {
            Some(Ok(s)) => Some(s),
            Some(Err(e)) => {
                ui.label(RichText::new(e).color(BAD));
                ui.add_space(8.0);
                None
            }
            None => None,
        };
        if let Some(scan) = scan {
            verdict_card(ui, scan, eco);
            ui.add_space(8.0);
            if !dashboard {
                ui.label(theme::dim(format!("{hotkey}: nächsten Punkt prüfen · Esc: schließen")).small());
                ui.add_space(8.0);
            }
        }
        sagas_card(ui, scan, eco);
        ui.add_space(8.0);
        egui::CollapsingHeader::new(RichText::new("Alle 20 Rumours").color(GOLD)).default_open(dashboard).show(ui, |ui| {
            for r in &RUMOURS {
                rumour_row(ui, r, eco);
                ui.add_space(8.0);
            }
            ui.label(theme::dim("Inseln und Drops: poe2db. Bewertung: mehrere Guides zusammengefasst, Stand Dezember 2026.").small());
        });
    }
}

fn verdict_card(ui: &mut egui::Ui, scan: &Scan, eco: Option<&EconomyData>) {
    theme::card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        let (rating, why) = scan.verdict();
        ui.label(RichText::new(why).color(rating_color(rating)).size(16.0).strong());
        if scan.quest_logbook().is_none() {
            if let Some((e, p)) = eco.and_then(|e| Some((e, expedition::price(e, "Expedition Logbook")?))) {
                ui.label(theme::dim(format!("Ein Expedition Logbook kostet gerade {}.", e.format(p))).small());
            }
        }
        ui.add_space(8.0);
        for h in &scan.hits {
            match h.rumour {
                Some(r) => rumour_row(ui, r, eco),
                None => {
                    ui.label(RichText::new(format!("„{}“ nicht erkannt. Bitte nochmal drücken.", h.ocr)).color(BAD));
                }
            }
            ui.add_space(8.0);
        }
        if let Some(l) = scan.quest_logbook() {
            ui.label(RichText::new(format!("{l} ist ein Quest-Logbook. Schalte aktive Sagas vorher aus: Ob sie hier wirken oder nur verbraucht werden, ist nicht belegt.")).color(GOLD));
        }
    });
}

fn sagas_card(ui: &mut egui::Ui, scan: Option<&Scan>, eco: Option<&EconomyData>) {
    theme::card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new("Welche Saga lohnt sich?").color(GOLD_BRIGHT).strong());
        ui.label(theme::dim("Rechtsklick im Inventar aktiviert sie (roter Rand). Dein nächstes Logbook deckt dann garantiert diesen Boss auf, die Saga ist danach weg.").small());
        ui.add_space(6.0);
        for (i, s) in SAGAS.iter().enumerate() {
            let here = scan.is_some_and(|sc| sc.hits.iter().any(|h| h.rumour.is_some_and(|r| r.saga == Some(i))));
            let advice = eco.map_or(Advice::Unknown, |e| expedition::advice(s, e));
            ui.horizontal(|ui| {
                ui.label(RichText::new(s.name).color(GOLD_BRIGHT).strong());
                if let Some((e, p)) = eco.and_then(|e| Some((e, expedition::price(e, s.name)?))) {
                    ui.label(RichText::new(e.format(p)).color(GOLD));
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let color = match advice {
                        Advice::Use => GOOD,
                        Advice::Sell => BAD,
                        _ => CURRENCY,
                    };
                    ui.label(RichText::new(advice.label()).color(color));
                });
            });
            if here {
                ui.label(RichText::new(format!("{} ist hier schon dabei, diese Saga nicht aktivieren.", s.boss)).color(GOOD));
            }
            ui.label(RichText::new(format!("Boss {}, Waystone ab T{}. {}", s.boss, s.tier, s.note)).color(BODY));
            ui.label(theme::dim(format!("Dauerhafter Bonus laut Guide: {}", s.bonus)).small());
            drops_line(ui, s.drops, eco);
            ui.add_space(8.0);
        }
        ui.label(theme::dim("Empfehlung = Verkaufspreis der Saga gegen den teuersten möglichen Drop. Wie oft er droppt, ist nicht bekannt. Auf Boss-Inseln verlierst du beim Sterben keine XP.").small());
    });
}
