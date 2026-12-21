//! "Map-Tracker": play time and map runs from the game's log file, with charts.

use super::{page_header, App};
use crate::maptracker::{self, civil_from_days, per_day, runs, weekday, History, Kind, Run, Visit};
use crate::theme::{self, *};
use eframe::egui::{self, Align2, Color32, FontId, RichText, Sense, Stroke};
use std::collections::BTreeMap;

const WEEKDAYS: [&str; 7] = ["Mo", "Di", "Mi", "Do", "Fr", "Sa", "So"];
pub(super) const RANGES: [(i64, &str); 3] = [(7, "7 Tage"), (30, "30 Tage"), (90, "90 Tage")];

/// "3:25 h" or "45 min"
fn hours(secs: i64) -> String {
    if secs >= 3600 {
        format!("{}:{:02} h", secs / 3600, secs / 60 % 60)
    } else {
        format!("{} min", (secs + 30) / 60)
    }
}

/// "4:39"
fn clock(secs: i64) -> String {
    format!("{}:{:02}", secs / 60, secs % 60)
}

fn date(day: i64) -> String {
    let (_, m, d) = civil_from_days(day);
    format!("{} {d}.{m}.", WEEKDAYS[weekday(day) as usize])
}

fn time_of_day(t: i64) -> String {
    let s = t.rem_euclid(86400);
    format!("{:02}:{:02}", s / 3600, s / 60 % 60)
}

/// One day of the range.
#[derive(Default, Clone)]
struct Day {
    play: i64,
    maps: i64,
    other: i64,
    map_count: usize,
}

struct Stats {
    days: BTreeMap<i64, Day>,
    runs: Vec<Run>,
}

fn stats(h: &History, now: i64, live: bool) -> Stats {
    let visits: Vec<Visit> = h.all_visits(now, live);
    let all_runs = runs(&visits);
    let mut days: BTreeMap<i64, Day> = BTreeMap::new();
    for (d, s) in per_day(&h.all_spans(now, live)) {
        days.entry(d).or_default().play = s;
    }
    for v in &visits {
        let day = days.entry(v.start.div_euclid(86400)).or_default();
        match v.kind() {
            Kind::Map => day.maps += v.end - v.start,
            k if k.is_run() => day.other += v.end - v.start,
            _ => {}
        }
    }
    for r in all_runs.iter().filter(|r| r.kind == Kind::Map) {
        days.entry(r.start.div_euclid(86400)).or_default().map_count += 1;
    }
    Stats { days, runs: all_runs }
}

/// A bar of a chart: stacked parts from the bottom, tooltip on hover.
struct Bar {
    parts: Vec<(f32, Color32)>,
    label: String,
    tip: String,
}

/// Simple bar chart drawn with the painter (no extra dependency, uses the theme colours).
fn bar_chart(ui: &mut egui::Ui, bars: &[Bar], height: f32, unit: &dyn Fn(f32) -> String, average: Option<f32>) {
    let width = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, height), Sense::hover());
    let p = ui.painter_at(rect);
    let left = 44.0;
    let plot = egui::Rect::from_min_max(egui::pos2(rect.left() + left, rect.top() + 6.0), egui::pos2(rect.right() - 4.0, rect.bottom() - 16.0));
    let max = bars.iter().map(|b| b.parts.iter().map(|p| p.0).sum::<f32>()).fold(0.0, f32::max).max(average.unwrap_or(0.0));
    if bars.is_empty() || max <= 0.0 {
        p.text(rect.center(), Align2::CENTER_CENTER, "Noch keine Daten", FontId::proportional(13.0), pal().text_dim);
        return;
    }
    let small = FontId::proportional(10.5);
    // two grid lines with their values
    for k in [0.5, 1.0] {
        let y = plot.bottom() - plot.height() * k;
        p.hline(plot.x_range(), y, Stroke::new(1.0_f32, pal().border.gamma_multiply(0.6)));
        p.text(egui::pos2(rect.left() + left - 6.0, y), Align2::RIGHT_CENTER, unit(max * k as f32), small.clone(), pal().text_dim);
    }
    p.hline(plot.x_range(), plot.bottom(), Stroke::new(1.0_f32, pal().border));
    let slot = plot.width() / bars.len() as f32;
    let bar_w = (slot * 0.7).clamp(2.0, 28.0);
    let hover = resp.hover_pos().filter(|h| plot.x_range().contains(h.x)).map(|h| ((h.x - plot.left()) / slot) as usize);
    let label_every = ((36.0 / slot).ceil() as usize).max(1);
    for (i, b) in bars.iter().enumerate() {
        let cx = plot.left() + slot * (i as f32 + 0.5);
        let mut y = plot.bottom();
        let lit = hover == Some(i);
        for (v, c) in &b.parts {
            let h = plot.height() * v / max;
            if h > 0.0 {
                let r = egui::Rect::from_min_max(egui::pos2(cx - bar_w / 2.0, y - h), egui::pos2(cx + bar_w / 2.0, y));
                p.rect_filled(r, 2.0, if lit { *c } else { c.gamma_multiply(0.85) });
                y -= h;
            }
        }
        if (bars.len() - 1 - i) % label_every == 0 {
            p.text(egui::pos2(cx, plot.bottom() + 2.0), Align2::CENTER_TOP, &b.label, small.clone(), pal().text_dim);
        }
    }
    if let Some(avg) = average {
        let y = plot.bottom() - plot.height() * avg / max;
        let line = [egui::pos2(plot.left(), y), egui::pos2(plot.right(), y)];
        p.extend(egui::Shape::dashed_line(&line, Stroke::new(1.5_f32, pal().text), 6.0, 4.0));
    }
    if let Some(b) = hover.and_then(|i| bars.get(i)) {
        resp.on_hover_text_at_pointer(&b.tip);
    }
}

/// Heading of a chart; the average stands on the right, with the dashed line it has in the chart.
fn chart_title(ui: &mut egui::Ui, title: &str, average: Option<String>) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(title).color(pal().gold));
        if let Some(avg) = average {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new(format!("Ø {avg}")).color(pal().text).strong());
                let (r, _) = ui.allocate_exact_size(egui::vec2(24.0, 10.0), Sense::hover());
                let line = [r.left_center(), r.right_center()];
                ui.painter().extend(egui::Shape::dashed_line(&line, Stroke::new(1.5_f32, pal().text), 6.0, 4.0));
            });
        }
    });
}

fn legend(ui: &mut egui::Ui, items: &[(&str, Color32)]) {
    ui.horizontal(|ui| {
        for (name, c) in items {
            let (r, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), Sense::hover());
            ui.painter().rect_filled(r, 2.0, *c);
            ui.label(theme::dim(*name).small());
            ui.add_space(8.0);
        }
    });
}

/// Small summary card: title, play time, maps, average map time.
fn summary(ui: &mut egui::Ui, title: &str, big: String, line: String) {
    theme::card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.vertical(|ui| {
            ui.label(theme::dim(title).small());
            ui.label(RichText::new(big).color(pal().gold_bright).size(19.0));
            ui.label(RichText::new(line).color(pal().text).small());
        });
    });
}

fn maps_line(maps: usize, map_time: i64) -> String {
    let avg = if maps > 0 { format!(" · Ø {}", clock(map_time / maps as i64)) } else { String::new() };
    format!("{maps} Maps{avg}")
}

impl App {
    pub(super) fn page_maps(&mut self, ui: &mut egui::Ui) {
        page_header(
            ui,
            "Map-Tracker",
            "",
            "Liest die Logdatei des Spiels (logs\\Client.txt): wann du gespielt hast, welche Maps und wie lange. Zeiten mit \
             „AFK“ und Pausen über 20 Minuten zählen nicht. Es wird nichts hochgeladen.",
        );
        let ctx = ui.ctx().clone();
        self.maps.refresh(&self.draft.game_log, &ctx);
        if let Some(path) = self.maps.log_path().map(|p| p.display().to_string()) {
            if path != self.draft.game_log {
                self.draft.game_log = path;
                self.apply_settings(&ctx);
            }
        }
        let Some(h) = self.maps.history() else {
            if let Some(e) = self.maps.error() {
                ui.label(RichText::new(e).color(BAD));
                ui.label(theme::dim("Starte das Spiel einmal, während die App läuft: dann findet sie die Logdatei von selbst."));
            } else {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(theme::dim("Logdatei wird gelesen… (beim ersten Mal einige Sekunden)"));
                });
            }
            return;
        };
        let live = crate::win::game_window().is_some();
        let now = maptracker::now();
        if live {
            ctx.request_repaint_after(std::time::Duration::from_secs(1));
        }
        let st = stats(&h, now, live);
        let today = now.div_euclid(86400);
        let range = self.map_range;

        // right now
        if let Some(v) = h.current().filter(|v| live && v.start != i64::MAX && now - h.last_line() < maptracker::IDLE) {
            let kind = v.kind();
            let since = clock((now - v.start).max(0));
            let text = if kind.is_run() {
                let run_inside = st.runs.last().filter(|r| r.name == v.name).map_or(now - v.start, |r| r.inside);
                format!("Gerade in: {} ({}, Stufe {}) · {} drin", v.name, kind.label(), v.level, clock(run_inside.max(0)))
            } else {
                format!("Gerade in: {} · seit {since}", v.name)
            };
            ui.label(RichText::new(text).color(pal().gold_bright).strong());
            ui.add_space(6.0);
        }

        // summary cards
        let sum = |from: i64| {
            let days = st.days.range(from..=today);
            let (mut play, mut maps, mut count) = (0, 0, 0);
            for (_, d) in days {
                play += d.play;
                maps += d.maps;
                count += d.map_count;
            }
            (play, count, maps)
        };
        ui.columns(4, |cols| {
            let (p, c, m) = sum(today);
            summary(&mut cols[0], "Heute", hours(p), maps_line(c, m));
            let monday = today - weekday(today);
            let (p, c, m) = sum(monday);
            summary(&mut cols[1], "Diese Woche", hours(p), maps_line(c, m));
            let (p, c, m) = sum(today - range + 1);
            summary(&mut cols[2], &format!("Letzte {range} Tage"), hours(p), maps_line(c, m));
            let played_days = st.days.range(today - range + 1..=today).filter(|(_, d)| d.play > 0).count().max(1) as i64;
            summary(&mut cols[3], "Ø pro Spieltag", hours(p / played_days), format!("{:.1} Maps · {played_days} Spieltage", c as f64 / played_days as f64));
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label(theme::dim("Zeitraum:"));
            for (days, name) in RANGES {
                if ui.selectable_label(self.map_range == days, name).clicked() {
                    self.map_range = days;
                }
            }
        });
        ui.add_space(6.0);

        let (c_maps, c_other, c_rest) = (pal().gold, GEM, pal().border_bright.gamma_multiply(0.55));
        let day_list: Vec<i64> = (today - range + 1..=today).collect();
        let bars: Vec<Bar> = day_list
            .iter()
            .map(|d| {
                let x = st.days.get(d).cloned().unwrap_or_default();
                let rest = (x.play - x.maps - x.other).max(0);
                Bar {
                    parts: vec![(x.maps as f32, c_maps), (x.other as f32, c_other), (rest as f32, c_rest)],
                    label: civil_from_days(*d).2.to_string(),
                    tip: format!("{}\nGespielt: {}\nIn Maps: {}\nAndere Inhalte: {}\nMaps: {}", date(*d), hours(x.play), hours(x.maps), hours(x.other), x.map_count),
                }
            })
            .collect();
        theme::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            let played: Vec<i64> = day_list.iter().filter_map(|d| st.days.get(d)).map(|d| d.play).filter(|p| *p > 0).collect();
            let avg = (!played.is_empty()).then(|| played.iter().sum::<i64>() as f32 / played.len() as f32);
            chart_title(ui, "Spielzeit pro Tag", avg.map(|a| hours(a as i64)));
            legend(ui, &[("in Maps", c_maps), ("Bosse, Logbooks, Breach …", c_other), ("Hideout, Stadt, Kampagne", c_rest)]);
            bar_chart(ui, &bars, 150.0, &|v| hours(v as i64), avg);
        });
        ui.add_space(6.0);

        let bars: Vec<Bar> = day_list
            .iter()
            .map(|d| {
                let n = st.days.get(d).map_or(0, |x| x.map_count);
                Bar { parts: vec![(n as f32, c_maps)], label: civil_from_days(*d).2.to_string(), tip: format!("{}: {n} Maps", date(*d)) }
            })
            .collect();
        theme::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Maps pro Tag").color(pal().gold));
            bar_chart(ui, &bars, 110.0, &|v| format!("{v:.0}"), None);
        });
        ui.add_space(6.0);

        let from = (today - range + 1) * 86400;
        let recent: Vec<&Run> = st.runs.iter().filter(|r| r.kind == Kind::Map && r.start >= from).collect();
        let last: Vec<&Run> = recent.iter().rev().take(40).rev().copied().collect();
        let bars: Vec<Bar> = last
            .iter()
            .map(|r| Bar {
                parts: vec![(r.inside as f32, c_maps)],
                label: String::new(),
                tip: format!("{} (Stufe {})\n{} {}\nDrin: {}{}", r.name, r.level, date(r.start.div_euclid(86400)), time_of_day(r.start), clock(r.inside), if r.visits > 1 { format!(" ({}× betreten)", r.visits) } else { String::new() }),
            })
            .collect();
        theme::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            let avg = (!last.is_empty()).then(|| last.iter().map(|r| r.inside as f32).sum::<f32>() / last.len() as f32);
            chart_title(ui, &format!("Zeit pro Map (letzte {})", last.len()), avg.map(|a| clock(a as i64)));
            bar_chart(ui, &bars, 120.0, &|v| clock(v as i64), avg);
        });
        ui.add_space(6.0);

        ui.columns(2, |cols| {
            // what you did in the range
            theme::card().show(&mut cols[0], |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new("Inhalte").color(pal().gold));
                let mut by_kind: BTreeMap<&str, (usize, i64)> = BTreeMap::new();
                for r in st.runs.iter().filter(|r| r.start >= from) {
                    let e = by_kind.entry(r.kind.label()).or_default();
                    e.0 += 1;
                    e.1 += r.inside;
                }
                let mut rows: Vec<_> = by_kind.into_iter().collect();
                rows.sort_by_key(|(_, (_, t))| -t);
                if rows.is_empty() {
                    ui.label(theme::dim("Keine in diesem Zeitraum"));
                }
                egui::Grid::new("kinds").num_columns(4).spacing([14.0, 3.0]).show(ui, |ui| {
                    for (name, (n, t)) in rows {
                        ui.label(name);
                        ui.label(theme::dim(format!("{n}×")));
                        ui.label(hours(t));
                        ui.label(theme::dim(format!("Ø {}", clock(t / n as i64))));
                        ui.end_row();
                    }
                });
            });
            // the last runs
            theme::card().show(&mut cols[1], |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new("Zuletzt").color(pal().gold));
                egui::Grid::new("last_runs").num_columns(3).spacing([10.0, 3.0]).show(ui, |ui| {
                    for r in st.runs.iter().rev().take(12) {
                        let day = r.start.div_euclid(86400);
                        let when = if day == today { time_of_day(r.start) } else { format!("{} {}", date(day), time_of_day(r.start)) };
                        ui.label(theme::dim(when).small());
                        let color = if r.kind == Kind::Map { pal().text } else { GEM };
                        ui.label(RichText::new(&r.name).color(color)).on_hover_text(format!("{}, Stufe {}", r.kind.label(), r.level));
                        ui.label(clock(r.inside));
                        ui.end_row();
                    }
                });
            });
        });
        if let Some(first) = st.days.keys().next() {
            ui.add_space(4.0);
            let total: i64 = st.days.values().map(|d| d.play).sum();
            let maps: usize = st.days.values().map(|d| d.map_count).sum();
            ui.label(theme::dim(format!("Seit {}: {} gespielt, {maps} Maps · {}", date(*first), hours(total), self.draft.game_log)).small());
        }
        if self.maps.busy() {
            ui.label(theme::dim("aktualisiere…").small());
        }
    }
}
