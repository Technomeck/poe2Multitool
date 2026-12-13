//! Lazy item-icon loader: downloads once (disk cache), decodes off the UI thread,
//! downsizes to 48 px and uploads a GPU texture only for icons actually on screen.

use eframe::egui;
use std::collections::HashMap;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};

const ICON_PX: u32 = 48;

enum Slot {
    Pending,
    Decoded(egui::ColorImage),
    Ready(egui::TextureHandle),
    Failed,
}

#[derive(Clone)]
pub struct Icons {
    slots: Arc<Mutex<HashMap<String, Slot>>>,
    queue: Sender<String>,
}

impl Icons {
    pub fn new(ctx: egui::Context) -> Self {
        let slots: Arc<Mutex<HashMap<String, Slot>>> = Arc::default();
        let (tx, rx) = channel::<String>();
        let worker_slots = slots.clone();
        std::thread::Builder::new()
            .name("icons".into())
            .spawn(move || {
                let dir = crate::settings::cache_dir().join("icons");
                let _ = std::fs::create_dir_all(&dir);
                while let Ok(url) = rx.recv() {
                    let slot = match load(&dir, &url) {
                        Some(img) => Slot::Decoded(img),
                        None => Slot::Failed,
                    };
                    worker_slots.lock().unwrap().insert(url, slot);
                    ctx.request_repaint();
                }
            })
            .expect("icon thread");
        Self { slots, queue: tx }
    }

    /// Returns the texture if available; queues the download otherwise.
    pub fn get(&self, ctx: &egui::Context, url: &str) -> Option<egui::TextureHandle> {
        if url.is_empty() {
            return None;
        }
        let mut slots = self.slots.lock().unwrap();
        match slots.get_mut(url) {
            Some(Slot::Ready(t)) => Some(t.clone()),
            Some(Slot::Pending) | Some(Slot::Failed) => None,
            Some(slot @ Slot::Decoded(_)) => {
                let Slot::Decoded(img) = std::mem::replace(slot, Slot::Failed) else { unreachable!() };
                let tex = ctx.load_texture(url, img, egui::TextureOptions::LINEAR);
                *slot = Slot::Ready(tex.clone());
                Some(tex)
            }
            None => {
                slots.insert(url.to_string(), Slot::Pending);
                let _ = self.queue.send(url.to_string());
                None
            }
        }
    }

    /// Draws an icon of `size` points, or an empty placeholder of the same size.
    /// Paints the icon into `rect` without taking layout space (nothing while loading).
    pub fn paint(&self, ui: &egui::Ui, url: &str, rect: egui::Rect) {
        if let Some(t) = self.get(ui.ctx(), url) {
            egui::Image::new(&t).paint_at(ui, rect);
        }
    }

    pub fn show(&self, ui: &mut egui::Ui, url: &str, size: f32) {
        match self.get(ui.ctx(), url) {
            Some(t) => {
                ui.add(egui::Image::new(&t).fit_to_exact_size(egui::vec2(size, size)));
            }
            None => {
                ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
            }
        }
    }
}

fn cache_key(url: &str) -> String {
    // FNV-1a, good enough for file names
    let mut h: u64 = 0xcbf29ce484222325;
    for b in url.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}.bin")
}

/// Raw icon file bytes from the disk cache, downloading them on first use.
pub fn icon_bytes(url: &str) -> Option<Vec<u8>> {
    let dir = crate::settings::cache_dir().join("icons");
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join(cache_key(url));
    match std::fs::read(&path) {
        Ok(b) if !b.is_empty() => Some(b),
        _ => {
            let b = crate::http::get_bytes(url, 4 * 1024 * 1024).ok()?;
            let tmp = path.with_extension("part");
            if std::fs::write(&tmp, &b).is_ok() {
                let _ = std::fs::rename(&tmp, &path);
            }
            Some(b)
        }
    }
}

fn load(_dir: &std::path::Path, url: &str) -> Option<egui::ColorImage> {
    let bytes = icon_bytes(url)?;
    let img = image::load_from_memory(&bytes).ok()?;
    let img = if img.width() > ICON_PX || img.height() > ICON_PX {
        img.resize(ICON_PX, ICON_PX, image::imageops::FilterType::Triangle)
    } else {
        img
    };
    let rgba = img.to_rgba8();
    Some(egui::ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw()))
}
