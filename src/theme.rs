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

    /// Contrast of the normal text on its worst background (WCAG: 1 = invisible, from 4.5 easy to read).
    pub fn text_contrast(&self) -> f32 {
        [self.bg, self.panel, self.raised].iter().map(|b| contrast(self.text, *b)).fold(f32::MAX, f32::min)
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
    v.selection.bg_fill = Color32::from_rgb(92, 72, 40);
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
    w.active.bg_fill = Color32::from_rgb(60, 48, 32);
    w.active.weak_bg_fill = Color32::from_rgb(60, 48, 32);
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
        assert!(Palette::GREEN.text_contrast() < 3.0);
        assert!(Palette::GREEN_BRIGHT.text_contrast() > 4.5 && Palette::CLASSIC.text_contrast() > 4.5);
    }
}
