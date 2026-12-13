// Procedurally drawn app icon. Shared by build.rs (for the .ico embedded into the exe)
// and by the app itself (window + tray icon), so there is no binary asset to maintain.

/// Returns `size * size` RGBA pixels (top-down).
pub fn icon_rgba(size: u32) -> Vec<u8> {
    let mut px = vec![0u8; (size * size * 4) as usize];
    let s = size as f32;
    let aa = 1.2 / s; // anti-aliasing width in normalized units
    for y in 0..size {
        for x in 0..size {
            // normalized coords, center = 0, range about -0.5..0.5
            let nx = (x as f32 + 0.5) / s - 0.5;
            let ny = (y as f32 + 0.5) / s - 0.5;
            let r = (nx * nx + ny * ny).sqrt();

            // dark disc
            let disc = smooth(0.485 - r, aa);
            let mut col = [0.075f32, 0.058, 0.043];
            let mut alpha = disc;

            // gold ring with slight vertical gradient
            let ring = smooth(0.47 - r, aa) * smooth(r - 0.395, aa);
            let g = 0.85 + 0.25 * (-ny);
            let gold = [0.86 * g, 0.69 * g, 0.40 * g];
            col = mix(col, gold, ring);

            // inner diamond
            let d = nx.abs() + ny.abs();
            let diamond = smooth(0.25 - d, aa);
            let inner = smooth(d - 0.13, aa);
            let bright = [1.0, 0.86, 0.55];
            col = mix(col, bright, diamond * inner);
            // tiny core
            let core = smooth(0.06 - d, aa);
            col = mix(col, gold, core);

            alpha = alpha.clamp(0.0, 1.0);
            let i = ((y * size + x) * 4) as usize;
            px[i] = (col[0].clamp(0.0, 1.0) * 255.0) as u8;
            px[i + 1] = (col[1].clamp(0.0, 1.0) * 255.0) as u8;
            px[i + 2] = (col[2].clamp(0.0, 1.0) * 255.0) as u8;
            px[i + 3] = (alpha * 255.0) as u8;
        }
    }
    px
}

fn smooth(v: f32, aa: f32) -> f32 {
    (v / aa + 0.5).clamp(0.0, 1.0)
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}
