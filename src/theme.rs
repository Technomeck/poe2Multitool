//! Dark "Wraeclast" look: near-black warm backgrounds, bronze borders, gold accents.

use eframe::egui::{self, Color32, CornerRadius, Stroke, Visuals};

pub const BG: Color32 = Color32::from_rgb(14, 12, 10);
pub const BG_PANEL: Color32 = Color32::from_rgb(22, 19, 15);
pub const BG_RAISED: Color32 = Color32::from_rgb(32, 27, 21);
pub const BG_HOVER: Color32 = Color32::from_rgb(44, 37, 28);
pub const BORDER: Color32 = Color32::from_rgb(74, 60, 40);
pub const BORDER_BRIGHT: Color32 = Color32::from_rgb(120, 96, 60);
pub const GOLD: Color32 = Color32::from_rgb(200, 168, 105);
pub const GOLD_BRIGHT: Color32 = Color32::from_rgb(238, 206, 140);
pub const TEXT: Color32 = Color32::from_rgb(208, 200, 184);
pub const TEXT_DIM: Color32 = Color32::from_rgb(138, 129, 114);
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
        Normal => TEXT,
        Magic => MAGIC,
        Rare => RARE,
        Unique => UNIQUE,
        Currency => CURRENCY,
        Gem => GEM,
        Other => TEXT,
    }
}

pub fn apply(ctx: &egui::Context, scale: f32) {
    ctx.options_mut(|o| o.theme_preference = egui::ThemePreference::Dark);
    let mut v = Visuals::dark();
    v.override_text_color = Some(TEXT);
    v.panel_fill = BG_PANEL;
    v.window_fill = BG_PANEL;
    v.window_stroke = Stroke::new(1.0_f32, BORDER);
    v.extreme_bg_color = BG;
    v.faint_bg_color = BG_RAISED;
    v.code_bg_color = BG_RAISED;
    v.hyperlink_color = GOLD_BRIGHT;
    v.selection.bg_fill = Color32::from_rgb(92, 72, 40);
    v.selection.stroke = Stroke::new(1.0_f32, GOLD_BRIGHT);
    v.window_corner_radius = CornerRadius::same(6);
    v.menu_corner_radius = CornerRadius::same(4);

    let w = &mut v.widgets;
    w.noninteractive.bg_fill = BG_PANEL;
    w.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    w.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    w.inactive.bg_fill = BG_RAISED;
    w.inactive.weak_bg_fill = BG_RAISED;
    w.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    w.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    w.hovered.bg_fill = BG_HOVER;
    w.hovered.weak_bg_fill = BG_HOVER;
    w.hovered.bg_stroke = Stroke::new(1.0_f32, BORDER_BRIGHT);
    w.hovered.fg_stroke = Stroke::new(1.0_f32, GOLD_BRIGHT);
    w.active.bg_fill = Color32::from_rgb(60, 48, 32);
    w.active.weak_bg_fill = Color32::from_rgb(60, 48, 32);
    w.active.bg_stroke = Stroke::new(1.0_f32, GOLD);
    w.active.fg_stroke = Stroke::new(1.0_f32, GOLD_BRIGHT);
    w.open = w.active;
    for wv in [&mut w.noninteractive, &mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open] {
        wv.corner_radius = CornerRadius::same(4);
    }
    ctx.set_visuals(v);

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
        .fill(BG_PANEL)
        .stroke(Stroke::new(1.0_f32, BORDER_BRIGHT))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin::same(0))
}

pub fn card() -> egui::Frame {
    egui::Frame::new()
        .fill(BG_RAISED)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin::same(10))
}

pub fn gold_heading(text: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text).color(GOLD_BRIGHT).size(17.0).strong()
}

pub fn dim(text: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text).color(TEXT_DIM)
}

pub fn app_icon() -> egui::IconData {
    let size = 64;
    egui::IconData { rgba: crate::icon::icon_rgba(size), width: size, height: size }
}
