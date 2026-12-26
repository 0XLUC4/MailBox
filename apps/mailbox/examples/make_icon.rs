//! Renders `assets/icon.svg` to `assets/png/icon-<size>.png` and a multi-size `assets/icon.ico`.
//! A size with its own hand-tuned `assets/icon-<size>.svg` (pixel-aligned, simplified details for
//! 16/24/32 px) is rendered from that file instead.
//!
//! The same letter in every colour of Settings > Appearance > App icon goes to
//! `assets/icons/<colour>.ico` and `.png` (128 px): add a colour to `COLORS` here and to
//! `mailbox_core::settings::IconColor`.
//!
//! `cargo run -p mailbox --example make_icon` (run from anywhere: paths are relative to the
//! workspace root). Commit the outputs; the build embeds `assets/icon.ico` (see `build.rs`).

use std::path::{Path, PathBuf};

const PNG_SIZES: [u32; 8] = [16, 24, 32, 48, 64, 128, 256, 512];
/// Picture shown inside the app and in notifications.
const IN_APP_SIZE: u32 = 128;
/// Flat tones of the letter: flap, paper, fold, line.
type Tones = [&'static str; 4];
/// The tones written in the SVG files.
const WHITE: Tones = ["#ffffff", "#fefefe", "#eef2f6", "#8b9caf"];
const COLORS: [(&str, Tones); 8] = [
    ("white", WHITE),
    ("blue", ["#8cc4f5", "#5ba6ea", "#4794dd", "#2a6bab"]),
    ("teal", ["#7fd6cb", "#43b8aa", "#2fa496", "#1b776c"]),
    ("green", ["#a3d99b", "#6fbf69", "#5cad57", "#3a7d37"]),
    ("yellow", ["#ffe08a", "#f8c84a", "#edb732", "#b48313"]),
    ("orange", ["#ffc08c", "#f79a55", "#ea8740", "#b55c1c"]),
    ("red", ["#f7a39b", "#ea736b", "#db6059", "#a83c37"]),
    ("violet", ["#c7b2f5", "#a283e6", "#8f6fd6", "#6546a8"]),
];
/// Sizes stored in the .ico (Windows uses at most 256 px).
const ICO_SIZES: [u32; 7] = [16, 24, 32, 48, 64, 128, 256];

fn render(tree: &resvg::usvg::Tree, size: u32) -> Result<Vec<u8>, String> {
    let mut pixmap =
        resvg::tiny_skia::Pixmap::new(size, size).ok_or(format!("bad icon size {size}"))?;
    let scale = size as f32 / tree.size().width();
    resvg::render(
        tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    pixmap.encode_png().map_err(|err| err.to_string())
}

/// ICO file whose images are PNG-encoded (supported since Windows Vista).
fn ico(images: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&[0, 0, 1, 0]);
    out.extend_from_slice(&(images.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * images.len() as u32;
    for (size, png) in images {
        // 0 means 256 in the one-byte width/height fields.
        let side = if *size >= 256 { 0 } else { *size as u8 };
        out.extend_from_slice(&[side, side, 0, 0]);
        out.extend_from_slice(&1u16.to_le_bytes()); // colour planes
        out.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
        out.extend_from_slice(&(png.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += png.len() as u32;
    }
    for (_, png) in images {
        out.extend_from_slice(png);
    }
    out
}

/// The SVG in `tones` instead of the white ones.
fn load(path: &Path, tones: &Tones) -> Result<resvg::usvg::Tree, String> {
    let mut svg =
        std::fs::read_to_string(path).map_err(|err| format!("{}: {err}", path.display()))?;
    for (white, tone) in WHITE.iter().zip(tones) {
        svg = svg.replace(white, tone);
    }
    resvg::usvg::Tree::from_str(&svg, &resvg::usvg::Options::default())
        .map_err(|err| format!("{}: {err}", path.display()))
}

/// The icon at every size of [`PNG_SIZES`].
fn images(assets: &Path, tones: &Tones) -> Result<Vec<(u32, Vec<u8>)>, String> {
    let tree = load(&assets.join("icon.svg"), tones)?;
    PNG_SIZES
        .into_iter()
        .map(|size| {
            let tuned = assets.join(format!("icon-{size}.svg"));
            let png = if tuned.exists() {
                render(&load(&tuned, tones)?, size)?
            } else {
                render(&tree, size)?
            };
            Ok((size, png))
        })
        .collect()
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    std::fs::write(path, bytes).map_err(|err| format!("{}: {err}", path.display()))
}

fn run(assets: &Path) -> Result<(), String> {
    let (png_dir, colors_dir) = (assets.join("png"), assets.join("icons"));
    for dir in [&png_dir, &colors_dir] {
        std::fs::create_dir_all(dir).map_err(|err| err.to_string())?;
    }
    for (name, tones) in &COLORS {
        let mut images = images(assets, tones)?;
        if *tones == WHITE {
            for (size, png) in &images {
                write(&png_dir.join(format!("icon-{size}.png")), png)?;
            }
        }
        if let Some((_, png)) = images.iter().find(|(size, _)| *size == IN_APP_SIZE) {
            write(&colors_dir.join(format!("{name}.png")), png)?;
        }
        images.retain(|(size, _)| ICO_SIZES.contains(size));
        let ico = ico(&images);
        if *tones == WHITE {
            write(&assets.join("icon.ico"), &ico)?;
        }
        write(&colors_dir.join(format!("{name}.ico")), &ico)?;
    }
    Ok(())
}

fn main() -> std::process::ExitCode {
    let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    match run(&assets) {
        Ok(()) => {
            println!("icons written to {}", assets.display());
            std::process::ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("make_icon: {err}");
            std::process::ExitCode::FAILURE
        }
    }
}
