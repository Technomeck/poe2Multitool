#![windows_subsystem = "windows"]

mod app;
mod builds;
mod capture;
mod controller;
mod economy;
mod essences;
mod expedition;
mod gamedata;
mod hotkeys;
mod http;
mod icon;
mod icons;
mod item;
mod logger;
mod maptracker;
mod ocr;
mod ratelimit;
mod regex;
mod ritual;
mod runes;
mod settings;
mod sound;
mod stash;
mod theme;
mod trade;
mod updater;
mod watch;
mod win;

use eframe::egui;

fn main() -> eframe::Result<()> {
    // Calibration helper: poe2-multitool.exe --test-scan <ritual|runes|essences|stash|expedition> <screenshot> <report.txt>
    let args: Vec<String> = std::env::args().collect();
    if args.len() == 5 && args[1] == "--test-scan" {
        let report = test_scan(&args[2], &args[3]).unwrap_or_else(|e| format!("FEHLER: {e}"));
        let _ = std::fs::write(&args[4], report);
        return Ok(());
    }

    logger::init();
    log::info!("PoE2 MultiTool v{} starting", updater::VERSION);

    if !win::acquire_single_instance() {
        // the running instance shows its dashboard
        return Ok(());
    }

    let settings = settings::Settings::load();
    let (w, h) = controller::View::Dashboard.size();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(app::window_title())
            .with_inner_size([w, h])
            .with_min_inner_size([360.0, 240.0])
            .with_decorations(false)
            .with_transparent(true)
            .with_icon(theme::app_icon()),
        renderer: eframe::Renderer::Glow,
        vsync: true,
        centered: true,
        ..Default::default()
    };
    eframe::run_native(app::window_title(), options, Box::new(move |cc| Ok(Box::new(app::App::new(cc, settings)))))
}

/// Runs a scanner on a saved screenshot and returns a text report (uses the cached prices).
fn test_scan(kind: &str, path: &str) -> Result<String, String> {
    use std::fmt::Write;
    let rgba = image::open(path).map_err(|e| e.to_string())?.to_rgba8();
    let mut bgra = rgba.as_raw().clone();
    for p in bgra.chunks_exact_mut(4) {
        p.swap(0, 2);
    }
    let img = capture::Image { w: rgba.width(), h: rgba.height(), bgra };
    let league = settings::Settings::load().league;
    let eco = economy::Economy::load_cached_any(&league).ok_or("keine gecachten Preise – App einmal normal starten")?;
    let mut out = String::new();
    let _ = writeln!(out, "{kind} scan of {path} ({}x{}), league {league}", img.w, img.h);
    match kind {
        "runes" => {
            let r = runes::scan(&img, (0, 0), &league, &eco)?;
            let _ = writeln!(out, "text right edge: {}", r.text_right);
            for l in &r.debug_lines {
                let _ = writeln!(out, "  ocr {l}");
            }
            if let Some(g) = r.rows.iter().find_map(|r| r.gem.clone()).filter(|_| std::env::var("PRICE_GEM").is_ok()) {
                let _ = writeln!(out, "trade price of {g:?}: {:?}", runes::gem_price(&league, &g, &eco).map(|v| v.map(|d| eco.format(d))));
            }
            for row in r.rows {
                if let Some(g) = &row.gem {
                    let _ = writeln!(out, "y={:4} gem {:?} level {} support {} ~{}", row.y, g.name, g.level, g.support, eco.format(row.value_div.unwrap_or(0.0)));
                    continue;
                }
                let _ = writeln!(
                    out,
                    "y={:4} h={:2}  {}x '{}' -> {} = {}",
                    row.y,
                    row.h,
                    row.qty,
                    row.ocr_name,
                    row.item.as_ref().map_or("-".into(), |i| i.name.clone()),
                    row.value_div.map_or("-".into(), |v| format!("{}{}", if row.rough { "~" } else { "" }, eco.format(v)))
                );
            }
        }
        "expedition" => {
            let r = expedition::scan(&img, (0, 0))?;
            for l in &r.debug_lines {
                let _ = writeln!(out, "  {l}");
            }
            for h in &r.hits {
                let _ = writeln!(out, "{:?} -> {:?}", h.ocr, h.rumour.map(|r| (r.text, r.island, r.rating)));
            }
            let _ = writeln!(out, "logbook {:?}, {:?}", r.logbook, r.verdict());
            for s in &expedition::SAGAS {
                let _ = writeln!(out, "{}: {:?}", s.name, expedition::advice(s, &eco));
            }
        }
        "essences" => {
            let r = essences::scan(&img, (0, 0), &eco)?;
            for l in &r.debug_lines {
                let _ = writeln!(out, "  {l}");
            }
            for c in &r.cells {
                let price = c.item.as_ref().map_or("-".into(), |i| eco.format(i.div));
                let _ = writeln!(out, "({:4},{:4}) {:?}x {} = {}{price}", c.x, c.y, c.count, c.name, if c.rough { "~" } else { "" });
            }
            let _ = writeln!(out, "tab {:?}, all {} = {}", r.tab, r.owned.len(), eco.format(r.total()));
        }
        "stash" => {
            let t = std::time::Instant::now();
            let r = stash::scan(&img, (0, 0), &eco)?;
            for l in &r.debug_lines {
                let _ = writeln!(out, "  {l}");
            }
            for c in &r.owned {
                let _ = writeln!(out, "{:?}x {} = {}{}", c.count, c.name, if c.rough { "~" } else { "" }, eco.format(c.value()));
            }
            let mut lines = Vec::new();
            let bag_time = std::time::Instant::now();
            let bag = stash::inventory(&img, (0, 0), &eco, &mut lines);
            for l in &lines {
                let _ = writeln!(out, "  bag {l}");
            }
            let _ = writeln!(out, "BAG {} ({} items) in {:?}", eco.format(stash::sum(&bag)), bag.len(), bag_time.elapsed());
            let _ = writeln!(out, "SUM {} ({} items) in {:?}", eco.format(r.total()), r.owned.len(), t.elapsed());
        }
        "ritual" => {
            let db = ritual::icon_db(&eco, |_, _| {})?;
            let r = ritual::scan(&img, (0, 0), &db)?;
            let _ = writeln!(out, "title found: {}, grid {:?}", r.found_title, r.grid);
            for d in r.detections {
                let _ = writeln!(out, "cell ({},{}) {}x{}:", d.col, d.row, d.w, d.h);
                for (c, s) in &d.matches {
                    let _ = writeln!(out, "    {s:5.1}%  {} ({}) {}", c.name, c.category, eco.format(c.div));
                }
            }
        }
        _ => return Err("Art muss ritual, runes, essences, stash oder expedition sein".into()),
    }
    Ok(out)
}
