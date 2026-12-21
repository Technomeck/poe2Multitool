//! "Runen-Belohnungen": everything a runestone can offer with its value, also the skills and Kalguuran
//! gems of Grand Expeditions.

use super::App;
use crate::controller::Msg;
use crate::runes::{GemReward, Offer};
use crate::theme::{self, *};
use eframe::egui::{self, Align, Layout, RichText, Sense};

const GROUPS: [(&str, &str); 6] =
    [("", "Alle"), ("Gems", "Skills & Gems"), ("Currency", "Currency"), ("Runes", "Runen"), ("Alloys", "Alloys"), ("Uniques", "Uniques")];

/// State of the list.
#[derive(Default)]
pub(super) struct Offers {
    /// (league and age of the prices, all offers)
    list: Option<((String, u64), Vec<Offer>)>,
    group: &'static str,
    search: String,
    /// gem being looked up on the trade site right now
    pub(super) looking_up: Option<GemReward>,
    pub(super) error: Option<String>,
}

impl Offers {
    /// A gem got a new price.
    pub(super) fn outdated(&mut self) {
        self.list = None;
    }
}

impl App {
    pub(super) fn body_runes(&mut self, ui: &mut egui::Ui) {
        if let Some((Err(e), _)) = &self.runes {
            ui.label(RichText::new(e).color(BAD));
            ui.label(theme::dim(format!("Tipp: Runeshape-Fenster offen lassen und {} drücken.", self.sh.settings().hotkeys.rune_rewards)).small());
            ui.add_space(6.0);
        }
        let Some(eco) = self.eco() else {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(theme::dim("Lade Marktpreise…"));
            });
            return;
        };
        let league = self.sh.settings().league;
        let key = (league.clone(), eco.fetched_at);
        if self.offers.list.as_ref().map_or(true, |(k, _)| *k != key) {
            self.offers.list = Some((key, crate::runes::offers(&league, &eco)));
        }

        ui.horizontal_wrapped(|ui| {
            for (id, name) in GROUPS {
                if ui.selectable_label(self.offers.group == id, name).clicked() {
                    self.offers.group = id;
                }
            }
        });
        ui.add(egui::TextEdit::singleline(&mut self.offers.search).hint_text("🔍 Suchen… (z. B. Skyfall)").desired_width(f32::INFINITY));
        if self.offers.group == "Gems" {
            ui.label(
                theme::dim("Skills und Kalguuran-Gems gibt es vor allem an den großen Runestones der Grand Expeditions. „~“ = geschätzt. ↻ fragt den echten Preis auf der Trade-Seite ab, er gilt dann zwei Tage.")
                    .small(),
            );
        }
        if let Some(e) = &self.offers.error {
            ui.label(RichText::new(e).color(BAD).small());
        }
        ui.add_space(4.0);

        let needle = self.offers.search.to_lowercase();
        let Some((_, all)) = &self.offers.list else { return };
        let rows: Vec<&Offer> = all
            .iter()
            .filter(|o| (self.offers.group.is_empty() || o.group == self.offers.group) && (needle.is_empty() || o.text.to_lowercase().contains(&needle)))
            .collect();
        if rows.is_empty() {
            ui.label(theme::dim("Keine Einträge."));
            return;
        }
        let icon_of = |name: &str| eco.find(name).map(|e| e.icon.clone()).unwrap_or_default();
        let (skill_icon, support_icon) = (icon_of("Uncut Skill Gem (Level 20)"), icon_of("Uncut Support Gem (Level 5)"));
        let mut look_up = None;
        let row_h = 28.0;
        egui::ScrollArea::vertical().id_salt("offers").auto_shrink([false, true]).max_height(ui.available_height().max(320.0)).show_rows(ui, row_h, rows.len(), |ui, range| {
            for o in &rows[range] {
                ui.horizontal(|ui| {
                    ui.set_height(row_h - 4.0);
                    let icon = match (&o.item, &o.gem) {
                        (Some(i), _) => i.icon.as_str(),
                        (_, Some(g)) => if g.support { &support_icon } else { &skill_icon },
                        _ => "",
                    };
                    if icon.is_empty() {
                        ui.allocate_exact_size(egui::vec2(22.0, 22.0), Sense::hover());
                    } else {
                        self.icons.show(ui, icon, 22.0);
                    }
                    ui.label(RichText::new(o.text).color(pal().text));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        // level 1 skills are not worth a request
                        if let Some(g) = o.gem.as_ref().filter(|g| g.support || g.level >= 20) {
                            if self.offers.looking_up.as_ref() == Some(g) {
                                ui.add_sized([24.0, 18.0], egui::Spinner::new().size(14.0));
                            } else if ui
                                .add_enabled(self.offers.looking_up.is_none(), egui::Button::new("↻").min_size(egui::vec2(24.0, 18.0)))
                                .on_hover_text("Echten Preis auf der Trade-Seite nachsehen")
                                .clicked()
                            {
                                look_up = Some(g.clone());
                            }
                        } else {
                            ui.add_space(32.0);
                        }
                        let r = match o.value_div {
                            Some(v) => ui.label(RichText::new(format!("{}{}", if o.rough { "~" } else { "" }, eco.format(v))).color(pal().gold).strong()),
                            None => ui.label(theme::dim("kein Preis")),
                        };
                        if !o.note.is_empty() {
                            r.on_hover_text(&o.note);
                        }
                    });
                });
            }
        });
        if let Some(gem) = look_up {
            self.offers.looking_up = Some(gem.clone());
            self.offers.error = None;
            let sh = self.sh.clone();
            std::thread::spawn(move || {
                let price = crate::runes::gem_price(&league, &gem, &eco);
                sh.send(Msg::GemLookedUp(price.map(|_| ())));
            });
        }
    }
}
