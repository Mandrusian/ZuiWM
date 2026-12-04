use anyhow::anyhow;
use fontdue::{Font, FontSettings};
use std::path::{Path, PathBuf};

const KNOWN: &[&str] = &[
    "/usr/share/fonts/truetype/inter/Inter-Regular.ttf",
    "/usr/share/fonts/opentype/inter/Inter-Regular.otf",
    "/usr/share/fonts/inter/Inter-Regular.ttf",
    "/usr/share/fonts/TTF/Inter-Regular.ttf",
    "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    "/usr/share/fonts/dejavu/DejaVuSans.ttf",
    "/usr/share/fonts/TTF/DejaVuSans.ttf",
];

fn open(path: &Path) -> Option<Font> {
    Font::from_bytes(std::fs::read(path).ok()?, FontSettings::default()).ok()
}

/// Configured font, then Inter, then DejaVu Sans, then any installed TrueType font.
pub fn find_font(configured: &Option<PathBuf>) -> anyhow::Result<Font> {
    configured
        .iter()
        .map(PathBuf::as_path)
        .chain(KNOWN.iter().map(Path::new))
        .find_map(open)
        .or_else(|| scan(Path::new("/usr/share/fonts"), 4))
        .ok_or_else(|| anyhow!("no usable font found"))
}

fn scan(dir: &Path, depth: u8) -> Option<Font> {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).collect();
    entries.sort();
    entries.iter().find_map(|p| {
        if p.is_dir() && depth > 0 {
            scan(p, depth - 1)
        } else if p.extension().is_some_and(|e| e == "ttf" || e == "otf") {
            open(p)
        } else {
            None
        }
    })
}
