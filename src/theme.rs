//! Dark "Wraeclast" look: near-black warm backgrounds, bronze borders, gold accents.

use eframe::egui::{self, Color32, CornerRadius, Stroke, Visuals};
use serde::{Deserialize, Serialize};
use std::sync::RwLock;

/// The colours the user can change in the settings.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Palette {
    #[serde(with = "hex")]
    pub text: Color32,
    #[serde(with = "hex")]
    pub text_dim: Color32,
    /// headings and prices
    #[serde(with = "hex")]
    pub gold: Color32,
    /// highlights
    #[serde(with = "hex")]
    pub gold_bright: Color32,
    #[serde(with = "hex")]
    pub border: Color32,
    #[serde(with = "hex")]
    pub border_bright: Color32,
    /// title bar, navigation, input fields
    #[serde(with = "hex")]
    pub bg: Color32,
    #[serde(with = "hex")]
    pub panel: Color32,
    /// cards and buttons
    #[serde(with = "hex")]
    pub raised: Color32,
}

impl Palette {
    pub const GREEN: Palette = Palette {
        text: Color32::from_rgb(45, 63, 14),
        text_dim: Color32::from_rgb(138, 129, 114),
        gold: Color32::from_rgb(200, 168, 105),
        gold_bright: Color32::from_rgb(238, 206, 140),
        border: Color32::from_rgb(140, 179, 29),
        border_bright: Color32::from_rgb(120, 96, 60),
        bg: Color32::from_rgb(10, 12, 9),
        panel: Color32::from_rgb(27, 31, 26),
        raised: Color32::from_rgb(32, 27, 21),
    };
    #[cfg(test)]
    pub const CLASSIC: Palette = Palette {
        text: Color32::from_rgb(208, 200, 184),
        border: Color32::from_rgb(74, 60, 40),
        bg: Color32::from_rgb(14, 12, 10),
        panel: Color32::from_rgb(22, 19, 15),
        ..Self::GREEN
    };

    /// Buttons under the mouse: a little lighter than the cards.
    pub fn hover(&self) -> Color32 {
        let [r, g, b, _] = self.raised.to_array();
        let up = |v: u8| v.saturating_add(4 + v / 4);
        Color32::from_rgb(up(r), up(g), up(b))
    }

    /// Cards with a touch of the price colour (0 = none, 1 = only that): marked rows, pressed buttons.
    pub fn tint(&self, amount: f32) -> Color32 {
        let mix = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * amount).round() as u8;
        let (a, b) = (self.raised, self.gold);
        Color32::from_rgb(mix(a.r(), b.r()), mix(a.g(), b.g()), mix(a.b(), b.b()))
    }

    /// Contrast of the normal text on its worst background (WCAG: 1 = invisible, from 4.5 easy to read).
    pub fn text_contrast(&self) -> f32 {
        [self.bg, self.panel, self.raised].iter().map(|b| contrast(self.text, *b)).fold(f32::MAX, f32::min)
    }
}

const fn rgb(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

/// Ready-made colours: one accent colour each (headings, prices, selection), calm borders in the
/// background's own hue, and backgrounds dark enough for the fixed colours (rarities, good/bad).
pub const PRESETS: [(&str, Palette); 8] = [
    (
        "Wraeclast (Gold)",
        Palette {
            text: rgb(0xe8e0cf),
            text_dim: rgb(0xa89e8a),
            gold: rgb(0xd9b061),
            gold_bright: rgb(0xf4d898),
            border: rgb(0x3a3126),
            border_bright: rgb(0x6e5c40),
            bg: rgb(0x0d0b09),
            panel: rgb(0x15120e),
            raised: rgb(0x1f1a14),
        },
    ),
    (
        "Graphit (Bernstein)",
        Palette {
            text: rgb(0xe6e7e9),
            text_dim: rgb(0x9fa3aa),
            gold: rgb(0xe5a845),
            gold_bright: rgb(0xffd38a),
            border: rgb(0x34363c),
            border_bright: rgb(0x5b5f68),
            bg: rgb(0x101113),
            panel: rgb(0x17181b),
            raised: rgb(0x202226),
        },
    ),
    (
        "Mitternacht (Blau)",
        Palette {
            text: rgb(0xdfe6ef),
            text_dim: rgb(0x8f9cad),
            gold: rgb(0x69aef5),
            gold_bright: rgb(0xb4d8ff),
            border: rgb(0x2a3442),
            border_bright: rgb(0x4a5b72),
            bg: rgb(0x0c1016),
            panel: rgb(0x131922),
            raised: rgb(0x1a222e),
        },
    ),
    (
        "Smaragd (Grün)",
        Palette {
            text: rgb(0xe0ebe3),
            text_dim: rgb(0x90a698),
            gold: rgb(0xd8bf6e),
            gold_bright: rgb(0xf2dc9c),
            border: rgb(0x2a3a30),
            border_bright: rgb(0x4a6a55),
            bg: rgb(0x0b100d),
            panel: rgb(0x111914),
            raised: rgb(0x182219),
        },
    ),
    (
        "Glut (Rot)",
        Palette {
            text: rgb(0xefe3e0),
            text_dim: rgb(0xab9592),
            gold: rgb(0xee9a5a),
            gold_bright: rgb(0xffc898),
            border: rgb(0x3e2a28),
            border_bright: rgb(0x704642),
            bg: rgb(0x110c0b),
            panel: rgb(0x191211),
            raised: rgb(0x231a18),
        },
    ),
    (
        "Amethyst (Violett)",
        Palette {
            text: rgb(0xe8e3f2),
            text_dim: rgb(0x9f97b3),
            gold: rgb(0xc09cf5),
            gold_bright: rgb(0xe2cfff),
            border: rgb(0x352f46),
            border_bright: rgb(0x5d527c),
            bg: rgb(0x100e16),
            panel: rgb(0x17141f),
            raised: rgb(0x201c2b),
        },
    ),
    (
        "Gletscher (Türkis)",
        Palette {
            text: rgb(0xddecee),
            text_dim: rgb(0x8ca5aa),
            gold: rgb(0x62cdd8),
            gold_bright: rgb(0xb2eef3),
            border: rgb(0x26383d),
            border_bright: rgb(0x42636b),
            bg: rgb(0x0a1113),
            panel: rgb(0x10191b),
            raised: rgb(0x172225),
        },
    ),
    (
        "Hoher Kontrast",
        Palette {
            text: rgb(0xffffff),
            text_dim: rgb(0xd0d0d0),
            gold: rgb(0xffd24d),
            gold_bright: rgb(0xfff0a8),
            border: rgb(0x7a7a7a),
            border_bright: rgb(0xffffff),
            bg: rgb(0x000000),
            panel: rgb(0x080808),
            raised: rgb(0x151515),
        },
    ),
];

/// The personal colours follow changes made while they are in use (and start with the first change).
/// Choosing or changing a preset leaves them alone.
pub fn follow_changes(personal: &mut Option<Palette>, before: Palette, after: Palette) {
    if before != after && personal.map_or(true, |p| p == before) {
        *personal = Some(after);
    }
}

impl Default for Palette {
    fn default() -> Self {
        Self::GREEN
    }
}

fn contrast(a: Color32, b: Color32) -> f32 {
    let lum = |c: Color32| {
        let lin = |v: u8| {
            let v = v as f32 / 255.0;
            if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * lin(c.r()) + 0.7152 * lin(c.g()) + 0.0722 * lin(c.b())
    };
    let (a, b) = (lum(a), lum(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// Colours are "#rrggbb" in settings.json.
mod hex {
    use super::Color32;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(c: &Color32, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b()))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Color32, D::Error> {
        let s = String::deserialize(d)?;
        let v = s.strip_prefix('#').filter(|h| h.len() == 6).and_then(|h| u32::from_str_radix(h, 16).ok());
        v.map(|v| Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)).ok_or_else(|| serde::de::Error::custom("Farbe als #rrggbb"))
    }
}

static PALETTE: RwLock<Palette> = RwLock::new(Palette::GREEN);

/// The colours in use.
pub fn pal() -> Palette {
    *PALETTE.read().unwrap()
}

/// Background of the price badges over the game.
pub fn badge_fill() -> Color32 {
    let [r, g, b, _] = pal().bg.to_array();
    Color32::from_rgba_unmultiplied(r, g, b, 235)
}

pub const GOOD: Color32 = Color32::from_rgb(120, 200, 110);
pub const BAD: Color32 = Color32::from_rgb(220, 90, 70);
pub const MAGIC: Color32 = Color32::from_rgb(136, 136, 255);
pub const RARE: Color32 = Color32::from_rgb(255, 255, 119);
pub const UNIQUE: Color32 = Color32::from_rgb(175, 96, 37);
pub const CURRENCY: Color32 = Color32::from_rgb(170, 158, 130);
pub const GEM: Color32 = Color32::from_rgb(27, 162, 155);
pub const DESECRATED: Color32 = Color32::from_rgb(100, 200, 150);

pub fn rarity_color(r: crate::item::Rarity) -> Color32 {
    use crate::item::Rarity::*;
    match r {
        Normal => pal().text,
        Magic => MAGIC,
        Rare => RARE,
        Unique => UNIQUE,
        Currency => CURRENCY,
        Gem => GEM,
        Other => pal().text,
    }
}

/// Colours only (also while the user picks them).
pub fn apply_palette(ctx: &egui::Context, palette: Palette) {
    *PALETTE.write().unwrap() = palette;
    ctx.options_mut(|o| o.theme_preference = egui::ThemePreference::Dark);
    let mut v = Visuals::dark();
    v.override_text_color = Some(pal().text);
    v.panel_fill = pal().panel;
    v.window_fill = pal().panel;
    v.window_stroke = Stroke::new(1.0_f32, pal().border);
    v.extreme_bg_color = pal().bg;
    v.faint_bg_color = pal().raised;
    v.code_bg_color = pal().raised;
    v.hyperlink_color = pal().gold_bright;
    v.selection.bg_fill = pal().tint(0.3);
    v.selection.stroke = Stroke::new(1.0_f32, pal().gold_bright);
    v.window_corner_radius = CornerRadius::same(6);
    v.menu_corner_radius = CornerRadius::same(4);

    let w = &mut v.widgets;
    w.noninteractive.bg_fill = pal().panel;
    w.noninteractive.bg_stroke = Stroke::new(1.0_f32, pal().border);
    w.noninteractive.fg_stroke = Stroke::new(1.0_f32, pal().text);
    w.inactive.bg_fill = pal().raised;
    w.inactive.weak_bg_fill = pal().raised;
    w.inactive.bg_stroke = Stroke::new(1.0_f32, pal().border);
    w.inactive.fg_stroke = Stroke::new(1.0_f32, pal().text);
    w.hovered.bg_fill = pal().hover();
    w.hovered.weak_bg_fill = pal().hover();
    w.hovered.bg_stroke = Stroke::new(1.0_f32, pal().border_bright);
    w.hovered.fg_stroke = Stroke::new(1.0_f32, pal().gold_bright);
    w.active.bg_fill = pal().tint(0.15);
    w.active.weak_bg_fill = pal().tint(0.15);
    w.active.bg_stroke = Stroke::new(1.0_f32, pal().gold);
    w.active.fg_stroke = Stroke::new(1.0_f32, pal().gold_bright);
    w.open = w.active;
    for wv in [&mut w.noninteractive, &mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open] {
        wv.corner_radius = CornerRadius::same(4);
    }
    ctx.set_visuals(v);
}

/// Room for a scroll bar, so it never covers the content.
pub const SCROLL_BAR: f32 = 14.0;

pub fn apply(ctx: &egui::Context, scale: f32, palette: Palette) {
    apply_palette(ctx, palette);
    ctx.style_mut(|s| {
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
        s.spacing.button_padding = egui::vec2(10.0, 4.0);
        s.spacing.interact_size.y = 24.0;
        s.spacing.scroll.floating_allocated_width = SCROLL_BAR;
        s.interaction.tooltip_delay = 0.25;
        // no fade animations: fewer repaints on weak hardware
        s.animation_time = 0.0;
        use egui::{FontFamily::Proportional, FontId, TextStyle};
        s.text_styles = [
            (TextStyle::Heading, FontId::new(19.0, Proportional)),
            (TextStyle::Body, FontId::new(14.0, Proportional)),
            (TextStyle::Monospace, FontId::new(13.0, egui::FontFamily::Monospace)),
            (TextStyle::Button, FontId::new(14.0, Proportional)),
            (TextStyle::Small, FontId::new(11.5, Proportional)),
        ]
        .into();
    });
    ctx.set_zoom_factor(scale.clamp(0.6, 2.0));
}

/// Outer frame for every window/overlay.
pub fn window_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(pal().panel)
        .stroke(Stroke::new(1.0_f32, pal().border_bright))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin::same(0))
}

/// A slider whose rail stays visible on cards (egui paints the rail in the card's own colour).
pub fn slider(ui: &mut egui::Ui, slider: egui::Slider) -> egui::Response {
    ui.scope(|ui| {
        let v = ui.visuals_mut();
        v.widgets.inactive.bg_fill = pal().border;
        v.widgets.hovered.bg_fill = pal().border_bright;
        v.widgets.active.bg_fill = pal().gold;
        v.selection.bg_fill = pal().gold.gamma_multiply(0.7);
        ui.spacing_mut().slider_width = 170.0;
        ui.spacing_mut().slider_rail_height = 5.0;
        ui.add(slider.trailing_fill(true))
    })
    .inner
}

pub fn card() -> egui::Frame {
    egui::Frame::new()
        .fill(pal().raised)
        .stroke(Stroke::new(1.0_f32, pal().border))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin::same(10))
}

pub fn gold_heading(text: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text).color(pal().gold_bright).size(17.0).strong()
}

pub fn dim(text: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text).color(pal().text_dim)
}

pub fn app_icon() -> egui::IconData {
    let size = 64;
    egui::IconData { rgba: crate::icon::icon_rgba(size), width: size, height: size }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_survives_settings_file() {
        let json = serde_json::to_string(&Palette::CLASSIC).unwrap();
        assert!(json.contains("\"text\":\"#d0c8b8\""), "{json}");
        assert_eq!(serde_json::from_str::<Palette>(&json).unwrap(), Palette::CLASSIC);
        // settings from before: the colours so far
        assert_eq!(serde_json::from_str::<Palette>("{}").unwrap(), Palette::GREEN);
    }

    #[test]
    fn readable_presets() {
        let mut bad = Vec::new();
        for (name, p) in PRESETS.iter().filter(|(_, p)| *p != Palette::GREEN) {
            for (what, color, min) in [
                ("text", p.text, 7.0),
                ("text_dim", p.text_dim, 4.3),
                ("gold", p.gold, 4.5),
                ("gold_bright", p.gold_bright, 7.0),
                ("GOOD", GOOD, 4.5),
                ("BAD", BAD, 3.8),
                ("MAGIC", MAGIC, 4.5),
                ("RARE", RARE, 4.5),
                ("UNIQUE", UNIQUE, 3.0),
                ("GEM", GEM, 4.5),
            ] {
                let c = [p.bg, p.panel, p.raised].iter().map(|b| contrast(color, *b)).fold(f32::MAX, f32::min);
                if c < min {
                    bad.push(format!("{name} {what} {c:.1} < {min}"));
                }
            }
            // text on marked rows and pressed buttons
            for (what, c) in [("marked", contrast(p.gold_bright, p.tint(0.15))), ("selected", contrast(p.text, p.tint(0.3)))] {
                if c < 4.5 {
                    bad.push(format!("{name} {what} {c:.1}"));
                }
            }
        }
        assert!(bad.is_empty(), "{bad:#?}");
    }

    #[test]
    fn personal_colours_are_kept() {
        let (a, b) = (PRESETS[0].1, PRESETS[1].1);
        let mine = Palette { text: BAD, ..a };
        let mut personal = None;
        // the first own change starts them, later ones are followed
        follow_changes(&mut personal, a, mine);
        assert_eq!(personal, Some(mine));
        let mine2 = Palette { gold: GOOD, ..mine };
        follow_changes(&mut personal, mine, mine2);
        assert_eq!(personal, Some(mine2));
        // trying and changing a preset doesn't touch them
        follow_changes(&mut personal, b, Palette { text: BAD, ..b });
        assert_eq!(personal, Some(mine2));
    }
}
