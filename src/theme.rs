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
    pub const GREEN_BRIGHT: Palette = Palette { text: Color32::from_rgb(196, 222, 140), text_dim: Color32::from_rgb(146, 160, 124), ..Self::GREEN };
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

/// Ready-made colours. The well-known ones are darker than the originals, so that the fixed colours
/// (rarities, good/bad) stay readable on them.
pub const PRESETS: [(&str, Palette); 9] = [
    ("Klassisch (Gold)", Palette::CLASSIC),
    (
        "Mitternacht (Blau)",
        Palette {
            text: rgb(0xc8d3f5),
            text_dim: rgb(0x8f9bc4),
            gold: rgb(0xe0af68),
            gold_bright: rgb(0xffd08a),
            border: rgb(0x3b4470),
            border_bright: rgb(0x7aa2f7),
            bg: rgb(0x12131c),
            panel: rgb(0x191b28),
            raised: rgb(0x222538),
        },
    ),
    (
        "Nord (Eisblau)",
        Palette {
            text: rgb(0xe5e9f0),
            text_dim: rgb(0x9faabd),
            gold: rgb(0xebcb8b),
            gold_bright: rgb(0xf7e0ae),
            border: rgb(0x43506a),
            border_bright: rgb(0x88c0d0),
            bg: rgb(0x14181f),
            panel: rgb(0x1c212b),
            raised: rgb(0x222834),
        },
    ),
    (
        "Dracula (Violett)",
        Palette {
            text: rgb(0xf0f0ec),
            text_dim: rgb(0xa3a9c9),
            gold: rgb(0xffb86c),
            gold_bright: rgb(0xffe08a),
            border: rgb(0x4d4a72),
            border_bright: rgb(0xbd93f9),
            bg: rgb(0x14151d),
            panel: rgb(0x1d1e2a),
            raised: rgb(0x252736),
        },
    ),
    (
        "Gruvbox (Warm)",
        Palette {
            text: rgb(0xebdbb2),
            text_dim: rgb(0xb0a18a),
            gold: rgb(0xe0a94a),
            gold_bright: rgb(0xfbd065),
            border: rgb(0x5a5048),
            border_bright: rgb(0xb57614),
            bg: rgb(0x141413),
            panel: rgb(0x1e1d1b),
            raised: rgb(0x2a2725),
        },
    ),
    (
        "Catppuccin (Sanft)",
        Palette {
            text: rgb(0xcdd6f4),
            text_dim: rgb(0x9fa6c2),
            gold: rgb(0xfab387),
            gold_bright: rgb(0xf9e2af),
            border: rgb(0x4a4b66),
            border_bright: rgb(0xcba6f7),
            bg: rgb(0x11111b),
            panel: rgb(0x191926),
            raised: rgb(0x262637),
        },
    ),
    (
        "Hoher Kontrast",
        Palette {
            text: rgb(0xffffff),
            text_dim: rgb(0xcfcfcf),
            gold: rgb(0xffd24d),
            gold_bright: rgb(0xfff0a8),
            border: rgb(0x8c8c8c),
            border_bright: rgb(0xffffff),
            bg: rgb(0x000000),
            panel: rgb(0x0a0a0a),
            raised: rgb(0x171717),
        },
    ),
    ("Grün, helle Schrift", Palette::GREEN_BRIGHT),
    ("Grün", Palette::GREEN),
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

pub fn apply(ctx: &egui::Context, scale: f32, palette: Palette) {
    apply_palette(ctx, palette);
    ctx.style_mut(|s| {
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
        s.spacing.button_padding = egui::vec2(10.0, 4.0);
        s.spacing.interact_size.y = 24.0;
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
