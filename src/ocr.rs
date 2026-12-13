//! Text recognition with the OCR engine built into Windows 10/11 (Windows.Media.Ocr).
//! No extra download, runs on the CPU in a few milliseconds per region.

use crate::capture::Image;
use windows::core::HSTRING;
use windows::Globalization::Language;
use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;

#[derive(Clone, Debug)]
#[allow(dead_code)] // positions are for the Ritual/Rune grid scans
pub struct OcrLine {
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

fn engine() -> Result<OcrEngine, String> {
    // Prefer English (game text), fall back to whatever OCR language the user has installed;
    // German/other Latin OCR packs read English text fine.
    if let Ok(lang) = Language::CreateLanguage(&HSTRING::from("en-US")) {
        if OcrEngine::IsLanguageSupported(&lang).unwrap_or(false) {
            if let Ok(e) = OcrEngine::TryCreateFromLanguage(&lang) {
                return Ok(e);
            }
        }
    }
    OcrEngine::TryCreateFromUserProfileLanguages().map_err(|e| format!("Windows-OCR nicht verfügbar: {e}"))
}

/// Recognises text lines. `upscale` > 1 improves accuracy for small game fonts.
pub fn recognize(img: &Image, upscale: f32) -> Result<Vec<OcrLine>, String> {
    let max_dim = OcrEngine::MaxImageDimension().unwrap_or(2600) as f32;
    let mut factor = upscale.max(0.1);
    let biggest = img.w.max(img.h) as f32 * factor;
    if biggest > max_dim {
        factor *= max_dim / biggest;
    }
    let scaled;
    let src = if (factor - 1.0).abs() > 0.01 {
        scaled = img.scale((img.w as f32 * factor) as u32, (img.h as f32 * factor) as u32);
        &scaled
    } else {
        img
    };

    let run = || -> windows::core::Result<Vec<OcrLine>> {
        let writer = DataWriter::new()?;
        writer.WriteBytes(&src.bgra)?;
        let buffer = writer.DetachBuffer()?;
        let bmp = SoftwareBitmap::CreateCopyWithAlphaFromBuffer(
            &buffer,
            BitmapPixelFormat::Bgra8,
            src.w as i32,
            src.h as i32,
            BitmapAlphaMode::Ignore,
        )?;
        let engine = engine().map_err(|e| windows::core::Error::new(windows::core::HRESULT(-1), e))?;
        let result = engine.RecognizeAsync(&bmp)?.get()?;
        let mut out = Vec::new();
        for line in result.Lines()? {
            let text = line.Text()?.to_string_lossy();
            let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
            for word in line.Words()? {
                let r = word.BoundingRect()?;
                x0 = x0.min(r.X);
                y0 = y0.min(r.Y);
                x1 = x1.max(r.X + r.Width);
                y1 = y1.max(r.Y + r.Height);
            }
            if x0 == f32::MAX {
                continue;
            }
            out.push(OcrLine { text, x: x0 / factor, y: y0 / factor, w: (x1 - x0) / factor, h: (y1 - y0) / factor });
        }
        Ok(out)
    };
    run().map_err(|e| format!("OCR fehlgeschlagen: {}", e.message()))
}
