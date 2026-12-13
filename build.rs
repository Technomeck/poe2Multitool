// Generates the .ico from src/icon.rs and embeds icon + version info into the exe.
include!("src/icon.rs");

fn main() {
    println!("cargo:rerun-if-changed=src/icon.rs");
    println!("cargo:rerun-if-changed=build.rs");

    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let ico_path = out.join("app.ico");
    std::fs::write(&ico_path, build_ico(&[16, 24, 32, 48, 64, 256])).unwrap();

    // also keep a copy for the installer script
    let assets = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("assets");
    let _ = std::fs::create_dir_all(&assets);
    let _ = std::fs::copy(&ico_path, assets.join("app.ico"));

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon(ico_path.to_str().unwrap());
        res.set("ProductName", "PoE2 MultiTool");
        res.set("FileDescription", "PoE2 MultiTool");
        res.compile().expect("failed to embed Windows resources");
    }
}

/// Minimal ICO writer using 32-bit BMP entries.
fn build_ico(sizes: &[u32]) -> Vec<u8> {
    let mut images: Vec<Vec<u8>> = Vec::new();
    for &s in sizes {
        let rgba = icon_rgba(s);
        let mut bmp = Vec::new();
        // BITMAPINFOHEADER (height doubled: color + AND mask)
        bmp.extend_from_slice(&40u32.to_le_bytes());
        bmp.extend_from_slice(&(s as i32).to_le_bytes());
        bmp.extend_from_slice(&((s * 2) as i32).to_le_bytes());
        bmp.extend_from_slice(&1u16.to_le_bytes());
        bmp.extend_from_slice(&32u16.to_le_bytes());
        bmp.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
        let mask_row = s.div_ceil(32) * 4;
        let size_img = s * s * 4 + mask_row * s;
        bmp.extend_from_slice(&size_img.to_le_bytes());
        bmp.extend_from_slice(&[0u8; 16]);
        // pixels bottom-up, BGRA
        for y in (0..s).rev() {
            for x in 0..s {
                let i = ((y * s + x) * 4) as usize;
                bmp.extend_from_slice(&[rgba[i + 2], rgba[i + 1], rgba[i], rgba[i + 3]]);
            }
        }
        // AND mask (all zero = use alpha)
        bmp.extend(std::iter::repeat(0u8).take((mask_row * s) as usize));
        images.push(bmp);
    }

    let mut ico = Vec::new();
    ico.extend_from_slice(&0u16.to_le_bytes());
    ico.extend_from_slice(&1u16.to_le_bytes());
    ico.extend_from_slice(&(sizes.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * sizes.len() as u32;
    for (i, &s) in sizes.iter().enumerate() {
        let dim = if s >= 256 { 0u8 } else { s as u8 };
        ico.push(dim);
        ico.push(dim);
        ico.push(0);
        ico.push(0);
        ico.extend_from_slice(&1u16.to_le_bytes());
        ico.extend_from_slice(&32u16.to_le_bytes());
        ico.extend_from_slice(&(images[i].len() as u32).to_le_bytes());
        ico.extend_from_slice(&offset.to_le_bytes());
        offset += images[i].len() as u32;
    }
    for img in images {
        ico.extend_from_slice(&img);
    }
    ico
}
