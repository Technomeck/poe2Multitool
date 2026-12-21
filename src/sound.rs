//! The sound of the start animation: the player's own file, or a short one made here.

use std::path::{Path, PathBuf};

/// Second at which the name pops up (animation and built-in sound).
pub const POP: f32 = 1.6;

/// File name (without extension) of the player's own sound in the data folder.
const OWN: &str = "startup-sound";
const TYPES: [&str; 4] = ["mp3", "wav", "wma", "m4a"];

/// The player's own sound, if there is one.
pub fn own() -> Option<PathBuf> {
    let dir = crate::settings::data_dir();
    TYPES.iter().map(|t| dir.join(format!("{OWN}.{t}"))).find(|p| p.is_file())
}

pub fn remove_own() {
    while let Some(p) = own() {
        if std::fs::remove_file(p).is_err() {
            return;
        }
    }
}

/// Takes over a sound file as the player's own.
pub fn set_own(file: &Path) -> Result<(), String> {
    let ext = file.extension().and_then(|e| e.to_str()).unwrap_or_default().to_lowercase();
    if !TYPES.contains(&ext.as_str()) {
        return Err("Bitte eine mp3-, wav-, wma- oder m4a-Datei nehmen.".into());
    }
    let data = std::fs::read(file).map_err(|e| format!("Datei nicht lesbar: {e}"))?;
    if data.len() > 20 << 20 {
        return Err("Die Datei ist zu groß (höchstens 20 MB).".into());
    }
    remove_own();
    std::fs::write(crate::settings::data_dir().join(format!("{OWN}.{ext}")), data).map_err(|e| format!("Konnte den Sound nicht speichern: {e}"))
}

/// Plays the start sound in the background (volume 0..1).
pub fn play(volume: f32) {
    std::thread::spawn(move || {
        let file = own().unwrap_or_else(|| {
            let path = crate::settings::cache_dir().join("startup.wav");
            if !path.is_file() {
                let _ = std::fs::write(&path, wav(&samples()));
            }
            path
        });
        if let Err(e) = crate::win::play_sound(&file, volume) {
            log::warn!("start sound {}: {e}", file.display());
        }
    });
}

const RATE: u32 = 44100;

/// A rising whoosh and, when the name pops up, a bright bell chord.
fn samples() -> Vec<f32> {
    use std::f32::consts::TAU;
    let n = (RATE as f32 * (POP + 2.2)) as usize;
    let mut seed = 0x2545_F491u32;
    let (mut low, mut band) = (0f32, 0f32);
    (0..n)
        .map(|i| {
            let t = i as f32 / RATE as f32;
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let noise = seed as f32 / u32::MAX as f32 * 2.0 - 1.0;
            // resonant filter that sweeps upwards; the loudness pulses like something spinning
            let p = (t / POP).min(1.0);
            let f = 2.0 * (std::f32::consts::PI * (180.0 + 2600.0 * p * p) / RATE as f32).sin();
            low += f * band;
            band += f * (noise - low - 0.35 * band);
            let spin = 0.6 + 0.4 * (TAU * (3.0 * t + 2.0 * t * t)).sin();
            let whoosh = if t < POP { band * 0.16 * p * spin } else { band * 0.16 * (-(t - POP) * 14.0).exp() };
            let mut bell = 0.0;
            if t >= POP {
                let u = t - POP;
                for (k, hz) in [329.63f32, 493.88, 659.26, 830.61, 1318.5].iter().enumerate() {
                    let u = u - k as f32 * 0.035;
                    if u > 0.0 {
                        let ring = (TAU * hz * u).sin() + 0.35 * (TAU * hz * 2.76 * u).sin() * (-u * 6.0).exp();
                        bell += ring * (-u * 2.6).exp() * (1.0 - (-u * 400.0).exp()) * 0.11;
                    }
                }
                bell += (TAU * 82.4 * u).sin() * (-u * 9.0).exp() * 0.4;
            }
            let end = ((n - i) as f32 / (RATE as f32 * 0.2)).min(1.0);
            ((whoosh + bell) * end).clamp(-1.0, 1.0)
        })
        .collect()
}

/// 16-bit mono WAV file.
fn wav(samples: &[f32]) -> Vec<u8> {
    let size = samples.len() as u32 * 2;
    let mut out = Vec::with_capacity(44 + size as usize);
    out.extend(b"RIFF");
    out.extend((36 + size).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(RATE.to_le_bytes());
    out.extend((RATE * 2).to_le_bytes());
    out.extend(2u16.to_le_bytes());
    out.extend(16u16.to_le_bytes());
    out.extend(b"data");
    out.extend(size.to_le_bytes());
    samples.iter().for_each(|s| out.extend(((s * 32767.0) as i16).to_le_bytes()));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_sound_is_audible_and_clean() {
        let s = samples();
        let loudest = |a: f32, b: f32| s[(a * RATE as f32) as usize..(b * RATE as f32) as usize].iter().fold(0f32, |m, v| m.max(v.abs()));
        assert!(loudest(0.0, 0.2) < loudest(1.2, POP), "rises");
        assert!((0.25..0.99).contains(&loudest(POP, POP + 0.3)), "{}", loudest(POP, POP + 0.3));
        assert!(s.last().unwrap().abs() < 0.01);
        assert_eq!(wav(&s).len(), 44 + s.len() * 2);
    }
}
