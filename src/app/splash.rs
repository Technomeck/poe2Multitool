//! The start animation: the name spins in, pops up in a burst of sparks and gives way to the window.

use crate::sound::POP;
use crate::theme::*;
use eframe::egui::{self, epaint, Color32, FontId, Pos2, Stroke, Vec2};
use std::f32::consts::TAU;
use std::time::Instant;

/// When it starts to fade and when it is over (seconds).
const FADE: f32 = 2.9;
const END: f32 = 3.4;

pub(super) struct Splash {
    start: Option<Instant>,
    volume: Option<f32>,
}

impl Splash {
    /// `volume`: None = without sound.
    pub(super) fn new(volume: Option<f32>) -> Self {
        Splash { start: None, volume }
    }

    /// Draws one frame over everything else; false when it is over.
    pub(super) fn show(&mut self, ctx: &egui::Context) -> bool {
        let start = *self.start.get_or_insert_with(|| {
            if let Some(v) = self.volume {
                crate::sound::play(v);
            }
            Instant::now()
        });
        let t = start.elapsed().as_secs_f32();
        // a click or key skips it
        if t >= END || (t > 0.3 && ctx.input(|i| i.pointer.any_pressed() || i.events.iter().any(|e| matches!(e, egui::Event::Key { pressed: true, .. })))) {
            return false;
        }
        paint(ctx, t);
        ctx.request_repaint();
        true
    }
}

fn ease_out(x: f32) -> f32 {
    1.0 - (1.0 - x.clamp(0.0, 1.0)).powi(3)
}

/// Goes a little past the goal and settles there.
fn ease_out_back(x: f32) -> f32 {
    let (x, c) = (x.clamp(0.0, 1.0) - 1.0, 2.6);
    1.0 + (c + 1.0) * x * x * x + c * x * x
}

fn fade(c: Color32, a: f32) -> Color32 {
    c.gamma_multiply(a.clamp(0.0, 1.0))
}

fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let m = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t.clamp(0.0, 1.0)) as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

/// Text turned around its vertical axis by `angle` (0 = facing us), centred on `at`.
fn spinning_text(ctx: &egui::Context, p: &egui::Painter, text: &str, at: Pos2, size: f32, scale: f32, angle: f32, color: Color32, alpha: f32) {
    let galley = ctx.fonts(|f| f.layout_no_wrap(text.to_string(), FontId::proportional(size), Color32::WHITE));
    let atlas = ctx.fonts(|f| f.font_image_size());
    let middle = galley.rect.center();
    let half = galley.size().x / 2.0;
    let (turn, depth) = (angle.cos(), angle.sin());
    let mut mesh = epaint::Mesh::with_texture(egui::TextureId::default());
    for row in &galley.rows {
        let base = mesh.vertices.len() as u32;
        let src = &row.visuals.mesh;
        for v in &src.vertices {
            let d = v.pos + row.pos.to_vec2() - middle;
            // the side turned towards us is larger and brighter
            let near = 1.0 + 0.35 * depth * d.x / half.max(1.0);
            let shine = 0.35 + 0.65 * turn.abs() + 0.25 * depth * d.x / half.max(1.0);
            mesh.vertices.push(epaint::Vertex {
                pos: at + Vec2::new(d.x * turn, d.y * near) * scale,
                uv: egui::pos2(v.uv.x / atlas[0] as f32, v.uv.y / atlas[1] as f32),
                color: fade(mix(Color32::BLACK, color, shine.clamp(0.0, 1.0)), alpha),
            });
        }
        mesh.indices.extend(src.indices.iter().map(|i| i + base));
    }
    p.add(epaint::Shape::mesh(mesh));
}

/// The emblem, turned like the text.
fn emblem(p: &egui::Painter, at: Pos2, r: f32, angle: f32, alpha: f32) {
    let turn = angle.cos();
    let corner = |x: f32, y: f32| at + Vec2::new(x * turn, y);
    let points = vec![corner(0.0, -r), corner(r * 0.8, 0.0), corner(0.0, r), corner(-r * 0.8, 0.0)];
    let light = mix(pal().gold, pal().gold_bright, turn.abs());
    p.add(epaint::Shape::convex_polygon(points, fade(pal().raised, alpha), Stroke::new(2.5_f32, fade(light, alpha))));
    let r = r * 0.52;
    let points = vec![corner(0.0, -r), corner(r * 0.8, 0.0), corner(0.0, r), corner(-r * 0.8, 0.0)];
    p.add(epaint::Shape::convex_polygon(points, fade(light, alpha), Stroke::NONE));
}

/// A soft light: `color` in the middle, fading out towards the edge.
fn light(p: &egui::Painter, c: Pos2, r: f32, color: Color32) {
    const N: u32 = 48;
    // brightness at these parts of the radius
    let rings = [(0.25, 0.62), (0.5, 0.26), (0.75, 0.07), (1.0, 0.0)];
    let mut mesh = epaint::Mesh::default();
    mesh.colored_vertex(c, color);
    for (at, strength) in rings {
        for i in 0..N {
            let a = i as f32 / N as f32 * TAU;
            mesh.colored_vertex(c + Vec2::new(a.cos(), a.sin() * 0.7) * r * at, fade(color, strength));
        }
    }
    for i in 0..N {
        let next = (i + 1) % N;
        mesh.add_triangle(0, 1 + i, 1 + next);
        for k in 0..rings.len() as u32 - 1 {
            let (inner, outer) = (1 + k * N, 1 + (k + 1) * N);
            mesh.add_triangle(inner + i, outer + i, outer + next);
            mesh.add_triangle(inner + i, outer + next, inner + next);
        }
    }
    p.add(epaint::Shape::mesh(mesh));
}

fn paint(ctx: &egui::Context, t: f32) {
    let screen = ctx.screen_rect();
    let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("splash")));
    let alpha = 1.0 - ease_out((t - FADE) / (END - FADE));
    p.rect_filled(screen, 6.0, fade(pal().bg, alpha));
    let c = screen.center() + Vec2::new(0.0, 20.0);

    // soft light behind the name, brightest at the pop
    let after = t - POP;
    let glow = if after < 0.0 { 0.25 * ease_out(t / POP) } else { 0.25 + 0.75 * (-after * 3.0).exp() };
    light(&p, c, screen.width() * 0.5, fade(pal().gold, alpha * glow * 0.3));

    // spin in: fast at first, facing us at the pop
    let spin = (1.0 - ease_out(t / POP)) * 4.0 * TAU;
    let grow = ease_out(t / (POP * 0.8));
    let pop = if after < 0.0 { 0.72 * grow } else { 0.72 + 0.28 * ease_out_back(after / 0.45) };
    let size = (screen.width() * 0.075).clamp(30.0, 78.0);

    if after >= 0.0 {
        // shock wave
        for (delay, width) in [(0.0, 5.0), (0.12, 2.5)] {
            let u = after - delay;
            if (0.0..0.9).contains(&u) {
                p.circle_stroke(c, ease_out(u / 0.9) * screen.width() * 0.55, Stroke::new(width * (1.0 - u / 0.9), fade(pal().gold_bright, alpha * (1.0 - u / 0.9))));
            }
        }
        // sparks: thrown out, slowed down, falling
        for i in 0..70 {
            let rnd = |k: f32| ((i as f32 * 12.9898 + k * 78.233).sin() * 43758.547).rem_euclid(1.0);
            let life = 0.7 + rnd(1.0) * 0.9;
            let u = after / life;
            if u >= 1.0 {
                continue;
            }
            let a = rnd(2.0) * TAU;
            let dist = screen.width() * (0.12 + 0.42 * rnd(3.0)) * ease_out(u);
            let at = c + Vec2::new(a.cos() * dist, a.sin() * dist * 0.6 + 130.0 * u * u);
            let color = mix(pal().gold_bright, pal().gold, u);
            p.circle_filled(at, (1.2 + 2.6 * rnd(4.0)) * (1.0 - u), fade(color, alpha * (1.0 - u * u)));
        }
    }

    let name = "PoE2 MultiTool";
    let bright = if after < 0.0 { pal().gold } else { mix(Color32::WHITE, pal().gold_bright, after / 0.5) };
    let up = c - Vec2::new(0.0, size * 1.45);
    emblem(&p, up, size * 0.62 * pop, spin, alpha * grow);
    spinning_text(ctx, &p, name, c + Vec2::new(2.0, 4.0), size, pop, spin, Color32::BLACK, alpha * grow * 0.7);
    // twice, a hair apart: bold
    for dx in [-0.5, 0.5] {
        spinning_text(ctx, &p, name, c + Vec2::new(dx, 0.0), size, pop, spin, bright, alpha * grow);
    }

    // underline and subtitle after the pop
    let line = ease_out((after - 0.15) / 0.5);
    if line > 0.0 {
        let y = c.y + size * 0.78;
        let w = size * 3.4 * line;
        p.hline(c.x - w..=c.x + w, y, Stroke::new(1.5_f32, fade(pal().gold, alpha * line)));
        let text = if crate::updater::RC.is_some() { "BETA für Path of Exile 2" } else { "für Path of Exile 2" };
        p.text(egui::pos2(c.x, y + 10.0), egui::Align2::CENTER_TOP, text, FontId::proportional(size * 0.27), fade(pal().text_dim, alpha * line));
    }
}
