//! Icon lookup: Papirus first so everything matches, then hicolor.
use resvg::tiny_skia::{Pixmap, PixmapPaint, Transform};
use std::path::{Path, PathBuf};

const THEMES: [&str; 2] = ["Papirus", "hicolor"];
const SIZES: [&str; 4] = ["48x48", "scalable", "32x32", "64x64"];

fn find(name: &str) -> Option<PathBuf> {
    if name.starts_with('/') {
        return Some(name.into());
    }
    if name.is_empty() || name.contains('/') {
        return None;
    }
    let themed = THEMES.iter().flat_map(|t| SIZES.iter().map(move |s| format!("/usr/share/icons/{t}/{s}/apps/{name}")));
    themed
        .chain([format!("/usr/share/pixmaps/{name}")])
        .flat_map(|base| [format!("{base}.svg"), format!("{base}.png")])
        .map(PathBuf::from)
        .find(|p| p.is_file())
}

/// A square icon of `size` pixels, or nothing if it is missing or unreadable.
pub fn load(name: &str, size: u32) -> Option<Pixmap> {
    let path = find(name)?;
    let meta = Path::new(&path).metadata().ok()?;
    if !meta.is_file() || meta.len() > 2 << 20 {
        return None;
    }
    let data = std::fs::read(&path).ok()?;
    let mut out = Pixmap::new(size, size)?;
    if path.extension().is_some_and(|e| e == "png") {
        let src = Pixmap::decode_png(&data).ok()?;
        let s = size as f32 / src.width().max(src.height()) as f32;
        let paint = PixmapPaint { quality: resvg::tiny_skia::FilterQuality::Bilinear, ..PixmapPaint::default() };
        out.draw_pixmap(0, 0, src.as_ref(), &paint, Transform::from_scale(s, s), None);
    } else {
        let tree = resvg::usvg::Tree::from_data(&data, &resvg::usvg::Options::default()).ok()?;
        let s = size as f32 / tree.size().width().max(tree.size().height());
        resvg::render(&tree, Transform::from_scale(s, s), &mut out.as_mut());
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    #[test]
    fn missing_icon_is_none() {
        assert!(super::load("zui-no-such-icon", 20).is_none());
        assert!(super::load("../../etc/passwd", 20).is_none());
    }
    #[test]
    fn svg_file_is_rendered_at_size() {
        let p = std::env::temp_dir().join(format!("zui-icon-{}.svg", std::process::id()));
        std::fs::write(&p, r##"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64"><rect width="64" height="64" fill="#ff0000"/></svg>"##).unwrap();
        let i = super::load(p.to_str().unwrap(), 20).unwrap();
        assert_eq!((i.width(), i.height(), i.pixel(10, 10).unwrap().red()), (20, 20, 255));
    }
}
