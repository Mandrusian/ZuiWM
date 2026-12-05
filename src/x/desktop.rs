//! The background behind everything.
use super::{Res, Wm};
use crate::ui::{theme::Color, Canvas};
use crate::wallpaper;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;

impl Wm {
    pub(super) fn paint_wallpaper(&self) -> Res {
        let d = self.palette.desktop;
        let flat = u32::from(d.0) << 16 | u32::from(d.1) << 8 | u32::from(d.2);
        let wanted = self.config.wallpaper.as_deref();
        let picture = if wanted.is_some_and(|p| p.as_os_str() == "none") {
            None
        } else {
            wallpaper::load(wanted).or_else(|e| {
                eprintln!("zuiwm: {e}");
                wallpaper::load(None)
            }).ok()
        };
        let Some(picture) = picture else {
            self.conn.change_window_attributes(self.root, &ChangeWindowAttributesAux::new().background_pixel(flat))?;
            self.conn.clear_area(false, self.root, 0, 0, 0, 0)?;
            return Ok(());
        };
        let screen = self.conn.get_geometry(self.root)?.reply()?;
        let pixmap = self.conn.generate_id()?;
        self.conn.create_pixmap(24, pixmap, self.root, screen.width, screen.height)?;
        for o in self.model.outputs() {
            let scaled = wallpaper::cover(&picture, o.w, o.h);
            Canvas::tinted(o.w, o.h, scaled.as_raw(), Color::default(), 0).present_at(&self.conn, pixmap, self.gc, (o.x as i16, o.y as i16))?;
        }
        self.conn.change_window_attributes(self.root, &ChangeWindowAttributesAux::new().background_pixmap(pixmap))?;
        self.conn.clear_area(false, self.root, 0, 0, 0, 0)?;
        // The server keeps its own reference for the background.
        self.conn.free_pixmap(pixmap)?;
        Ok(())
    }
}
