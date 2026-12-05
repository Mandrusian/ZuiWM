//! Finding, reading and scaling the background picture.
use image::imageops::FilterType;
use image::{ImageReader, Limits, RgbImage};
use std::io::Cursor;
use std::path::{Path, PathBuf};

/// Photo by Rudra Gupta on Unsplash.
const DEFAULT: &[u8] = include_bytes!("../data/wallpapers/default.jpg");
const MAX_FILE: u64 = 40 << 20;
const MAX_SIDE: u32 = 12_000;
const MAX_LISTED: usize = 200;

/// The picture at `path`, or the built-in one for `None`.
pub fn load(path: Option<&Path>) -> Result<image::DynamicImage, String> {
    let bytes = match path {
        None => DEFAULT.to_vec(),
        Some(p) => {
            let fail = |e: &dyn std::fmt::Display| format!("{}: {e}", p.display());
            let meta = p.metadata().map_err(|e| fail(&e))?;
            if !meta.is_file() || meta.len() > MAX_FILE {
                return Err(fail(&"not a picture of a sensible size"));
            }
            std::fs::read(p).map_err(|e| fail(&e))?
        }
    };
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format().map_err(|e| e.to_string())?;
    let mut limits = Limits::default();
    (limits.max_image_width, limits.max_image_height) = (Some(MAX_SIDE), Some(MAX_SIDE));
    reader.limits(limits);
    reader.decode().map_err(|e| format!("cannot read the wallpaper: {e}"))
}

/// Fills `w` by `h`, cropping whatever hangs over.
pub fn cover(img: &image::DynamicImage, w: u32, h: u32) -> RgbImage {
    img.resize_to_fill(w.max(1), h.max(1), FilterType::Triangle).into_rgb8()
}

/// Pictures in `dirs` and one level below, sorted by path.
pub fn list(dirs: &[PathBuf]) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for dir in dirs {
        scan(dir, 1, &mut found);
    }
    found.sort();
    found.dedup();
    found.truncate(MAX_LISTED);
    found
}

fn scan(dir: &Path, depth: u8, found: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten().take(2000) {
        let path = entry.path();
        if path.is_dir() {
            if depth > 0 {
                scan(&path, depth - 1, found);
            }
        } else if path.extension().and_then(|e| e.to_str()).is_some_and(|e| ["jpg", "jpeg", "png", "webp"].contains(&e.to_ascii_lowercase().as_str())) {
            found.push(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_picture_covers_any_shape() {
        let img = load(None).unwrap();
        assert_eq!(cover(&img, 320, 400).dimensions(), (320, 400));
    }
    #[test]
    fn junk_is_an_error_not_a_crash() {
        let p = std::env::temp_dir().join(format!("zui-junk-{}.png", std::process::id()));
        std::fs::write(&p, b"not a picture").unwrap();
        assert!(load(Some(&p)).is_err());
        assert!(load(Some(Path::new("/nonexistent.jpg"))).is_err());
    }
}
