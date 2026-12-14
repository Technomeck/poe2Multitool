//! Screen capture via GDI BitBlt (works with "Windowed Fullscreen" / windowed mode).
//! Only runs on demand (hotkey), so there is zero cost while idle.

use crate::win::Rect;
use windows::Win32::Graphics::Gdi::*;

#[derive(Clone)]
pub struct Image {
    pub w: u32,
    pub h: u32,
    /// BGRA, top-down
    pub bgra: Vec<u8>,
}

impl Image {
    #[allow(dead_code)] // for the Ritual/Rune grid scans (calibrated from screenshots)
    pub fn crop(&self, x: u32, y: u32, w: u32, h: u32) -> Image {
        let x = x.min(self.w);
        let y = y.min(self.h);
        let w = w.min(self.w - x);
        let h = h.min(self.h - y);
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for row in y..y + h {
            let start = ((row * self.w + x) * 4) as usize;
            out.extend_from_slice(&self.bgra[start..start + (w * 4) as usize]);
        }
        Image { w, h, bgra: out }
    }

    /// Both images next to each other (same height).
    pub fn beside(&self, right: &Image) -> Image {
        let h = self.h.min(right.h);
        let mut out = Vec::with_capacity(((self.w + right.w) * h * 4) as usize);
        for y in 0..h {
            for i in [self, right] {
                let start = (y * i.w * 4) as usize;
                out.extend_from_slice(&i.bgra[start..start + (i.w * 4) as usize]);
            }
        }
        Image { w: self.w + right.w, h, bgra: out }
    }

    /// Nearest-neighbour-free box/bilinear-ish scale (good enough for OCR upscaling + icon hashing).
    pub fn scale(&self, nw: u32, nh: u32) -> Image {
        let mut out = vec![0u8; (nw * nh * 4) as usize];
        let sx = self.w as f32 / nw as f32;
        let sy = self.h as f32 / nh as f32;
        for y in 0..nh {
            let fy = ((y as f32 + 0.5) * sy - 0.5).max(0.0);
            let y0 = (fy as u32).min(self.h - 1);
            let y1 = (y0 + 1).min(self.h - 1);
            let ty = fy - y0 as f32;
            for x in 0..nw {
                let fx = ((x as f32 + 0.5) * sx - 0.5).max(0.0);
                let x0 = (fx as u32).min(self.w - 1);
                let x1 = (x0 + 1).min(self.w - 1);
                let tx = fx - x0 as f32;
                for c in 0..4 {
                    let p = |xx: u32, yy: u32| self.bgra[((yy * self.w + xx) * 4 + c) as usize] as f32;
                    let top = p(x0, y0) * (1.0 - tx) + p(x1, y0) * tx;
                    let bot = p(x0, y1) * (1.0 - tx) + p(x1, y1) * tx;
                    out[((y * nw + x) * 4 + c) as usize] = (top * (1.0 - ty) + bot * ty) as u8;
                }
            }
        }
        Image { w: nw, h: nh, bgra: out }
    }

    pub fn save_png(&self, path: &std::path::Path) -> Result<(), String> {
        let mut rgba = self.bgra.clone();
        for px in rgba.chunks_exact_mut(4) {
            px.swap(0, 2);
        }
        image::save_buffer(path, &rgba, self.w, self.h, image::ColorType::Rgba8).map_err(|e| e.to_string())
    }
}

/// Captures a rectangle of the screen (physical pixels).
pub fn capture(r: Rect) -> Result<Image, String> {
    if r.w <= 0 || r.h <= 0 {
        return Err("leerer Bereich".into());
    }
    unsafe {
        let screen = GetDC(None);
        if screen.is_invalid() {
            return Err("GetDC fehlgeschlagen".into());
        }
        let mem = CreateCompatibleDC(Some(screen));
        let bmp = CreateCompatibleBitmap(screen, r.w, r.h);
        let old = SelectObject(mem, bmp.into());
        let ok = BitBlt(mem, 0, 0, r.w, r.h, Some(screen), r.x, r.y, SRCCOPY | CAPTUREBLT).is_ok();

        let mut bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: r.w,
                biHeight: -r.h, // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut buf = vec![0u8; (r.w * r.h * 4) as usize];
        let lines = GetDIBits(mem, bmp, 0, r.h as u32, Some(buf.as_mut_ptr() as *mut _), &mut bi, DIB_RGB_COLORS);

        SelectObject(mem, old);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);

        if !ok || lines == 0 {
            return Err("Bildschirmaufnahme fehlgeschlagen (Spiel im Vollbild? Bitte 'Windowed Fullscreen' nutzen)".into());
        }
        Ok(Image { w: r.w as u32, h: r.h as u32, bgra: buf })
    }
}
