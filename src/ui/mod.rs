//! Software drawing: a pixmap we paint into and then copy to an X drawable.
pub mod icon;
pub mod text;
pub mod theme;

use crate::model::Rect;
use fontdue::Font;
use theme::Color;
use tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, Stroke, Transform};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{ConnectionExt as _, Drawable, Gcontext, ImageFormat};

pub struct Canvas {
    pixmap: Pixmap,
}

fn paint(c: Color) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color_rgba8(c.0, c.1, c.2, 255);
    p.anti_alias = true;
    p
}

impl Canvas {
    /// Starts black. Sizes are clamped to something a screen could hold.
    pub fn new(w: u32, h: u32) -> Canvas {
        let (w, h) = (w.clamp(1, 8192), h.clamp(1, 8192));
        let mut pixmap = Pixmap::new(w, h).or_else(|| Pixmap::new(1, 1)).expect("1x1 pixmap");
        pixmap.fill(tiny_skia::Color::BLACK);
        Canvas { pixmap }
    }

    /// Starts from packed RGB pixels, veiled with `tint` at `alpha` out of 255.
    pub fn tinted(w: u32, h: u32, rgb: &[u8], tint: Color, alpha: u8) -> Canvas {
        let mut c = Canvas::new(w, h);
        let (w, h) = c.size();
        for (i, p) in rgb.chunks_exact(3).take((w * h) as usize).enumerate() {
            let (x, y) = ((i as u32 % w) as i32, (i as u32 / w) as i32);
            c.blend(x, y, Color(p[0], p[1], p[2]), 255);
            c.blend(x, y, tint, alpha);
        }
        c
    }

    pub fn circle(&mut self, (x, y): (i32, i32), r: u32, color: Color) {
        self.fill_round(Rect { x: x - r as i32, y: y - r as i32, w: 2 * r, h: 2 * r }, r as f32, color);
    }

    pub fn size(&self) -> (u32, u32) {
        (self.pixmap.width(), self.pixmap.height())
    }

    pub fn pixel(&self, x: u32, y: u32) -> Color {
        self.pixmap.pixel(x, y).map(|p| Color(p.red(), p.green(), p.blue())).unwrap_or_default()
    }

    pub fn fill_round(&mut self, r: Rect, radius: f32, color: Color) {
        let (x, y, w, h) = (r.x as f32, r.y as f32, r.w as f32, r.h as f32);
        let k = radius.min(w / 2.0).min(h / 2.0);
        let mut p = PathBuilder::new();
        p.move_to(x + k, y);
        p.line_to(x + w - k, y);
        p.quad_to(x + w, y, x + w, y + k);
        p.line_to(x + w, y + h - k);
        p.quad_to(x + w, y + h, x + w - k, y + h);
        p.line_to(x + k, y + h);
        p.quad_to(x, y + h, x, y + h - k);
        p.line_to(x, y + k);
        p.quad_to(x, y, x + k, y);
        p.close();
        if let Some(path) = p.finish() {
            self.pixmap.fill_path(&path, &paint(color), FillRule::Winding, Transform::identity(), None);
        }
    }

    pub fn line(&mut self, from: (f32, f32), to: (f32, f32), color: Color) {
        let mut p = PathBuilder::new();
        p.move_to(from.0, from.1);
        p.line_to(to.0, to.1);
        if let Some(path) = p.finish() {
            let stroke = Stroke { width: 1.5, ..Stroke::default() };
            self.pixmap.stroke_path(&path, &paint(color), &stroke, Transform::identity(), None);
        }
    }

    /// Composites an icon with its top left at `(x, y)`.
    pub fn image(&mut self, x: i32, y: i32, img: &resvg::tiny_skia::Pixmap) {
        let (w, h) = (img.width() as i32, img.height() as i32);
        for (i, p) in img.pixels().iter().enumerate().filter(|(_, p)| p.alpha() > 0) {
            let c = p.demultiply();
            let (px, py) = (x + i as i32 % w, y + i as i32 / w);
            if py < y + h {
                self.blend(px, py, Color(c.red(), c.green(), c.blue()), c.alpha());
            }
        }
    }

    /// Draws one line with its top at `y`, ending in an ellipsis if it would
    /// pass `max_w`. Returns the width used.
    pub fn text(&mut self, font: &Font, x: i32, y: i32, s: &str, size: f32, color: Color, max_w: u32) -> u32 {
        let advance = |c: char| font.metrics(c, size).advance_width;
        let max = max_w as f32;
        let mut chars: Vec<char> = Vec::new();
        let mut width = 0.0;
        let mut cut = false;
        for c in s.chars() {
            if width + advance(c) > max {
                cut = true;
                break;
            }
            width += advance(c);
            chars.push(c);
        }
        if cut {
            while width + advance('…') > max {
                let Some(c) = chars.pop() else { return 0 };
                width -= advance(c);
            }
            chars.push('…');
            width += advance('…');
        }
        let baseline = y + font.horizontal_line_metrics(size).map_or(size, |m| m.ascent).round() as i32;
        let mut pen = x as f32;
        for c in chars {
            let (m, coverage) = font.rasterize(c, size);
            let left = pen.round() as i32 + m.xmin;
            let top = baseline - m.height as i32 - m.ymin;
            for (i, a) in coverage.iter().enumerate().filter(|(_, a)| **a > 0) {
                let px = left + (i % m.width) as i32;
                let py = top + (i / m.width) as i32;
                if px >= x && px < x + max_w as i32 {
                    self.blend(px, py, color, *a);
                }
            }
            pen += m.advance_width;
        }
        width.min(max) as u32
    }

    fn blend(&mut self, x: i32, y: i32, c: Color, alpha: u8) {
        let (w, h) = self.size();
        if x < 0 || y < 0 || x as u32 >= w || y as u32 >= h {
            return;
        }
        let i = (y as usize * w as usize + x as usize) * 4;
        let data = self.pixmap.data_mut();
        for (o, v) in [c.0, c.1, c.2].into_iter().enumerate() {
            let old = u32::from(data[i + o]);
            data[i + o] = ((u32::from(v) * u32::from(alpha) + old * (255 - u32::from(alpha))) / 255) as u8;
        }
    }

    /// Copies to a 24-bit drawable, in bands small enough for any server.
    pub fn present<C: Connection>(&self, conn: &C, drawable: Drawable, gc: Gcontext) -> Result<(), x11rb::errors::ReplyError> {
        self.present_at(conn, drawable, gc, (0, 0))
    }

    pub fn present_at<C: Connection>(&self, conn: &C, drawable: Drawable, gc: Gcontext, (x, y): (i16, i16)) -> Result<(), x11rb::errors::ReplyError> {
        let (w, _) = self.size();
        let rows = (65_536 / (w as usize * 4)).max(1);
        for (n, band) in self.pixmap.data().chunks(rows * w as usize * 4).enumerate() {
            let bgrx: Vec<u8> = band.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], 0]).collect();
            let height = (bgrx.len() / (w as usize * 4)) as u16;
            conn.put_image(ImageFormat::Z_PIXMAP, drawable, gc, w as u16, height, x, y.saturating_add((n * rows) as i16), 0, 24, &bgrx)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Rect;
    use theme::Color;

    #[test]
    fn text_never_exceeds_max_w() {
        let font = text::find_font(&None).unwrap();
        let mut c = Canvas::new(400, 32);
        let drawn = c.text(&font, 10, 4, &"wide words ".repeat(50), 14.0, Color(255, 255, 255), 100);
        assert!(drawn > 50 && drawn <= 100);
        assert!((110..400).all(|x| (0..32).all(|y| c.pixel(x, y) == Color(0, 0, 0))));
    }
    #[test]
    fn bad_font_path_falls_back() {
        assert!(text::find_font(&Some("/nonexistent.ttf".into())).is_ok());
    }
    #[test]
    fn round_rect_leaves_corner_empty() {
        let mut c = Canvas::new(40, 40);
        c.fill_round(Rect { x: 0, y: 0, w: 40, h: 40 }, 8.0, Color(200, 100, 50));
        assert_eq!(c.pixel(0, 0), Color(0, 0, 0));
        assert_eq!(c.pixel(20, 20), Color(200, 100, 50));
    }
}
