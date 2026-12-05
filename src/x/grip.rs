//! An invisible border around each window: grab it to resize.
use super::{frame::Drag, Res, Wm};
use crate::model::{Rect, WinId};
use crate::resize::{self, BOTTOM, GRIP, LEFT, RIGHT, TOP};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;

impl Wm {
    pub(super) fn create_grip(&mut self, win: WinId) -> Res {
        let grip = self.conn.generate_id()?;
        let events = EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::BUTTON1_MOTION | EventMask::POINTER_MOTION;
        let aux = CreateWindowAux::new().override_redirect(1).event_mask(events);
        self.conn.create_window(0, grip, self.root, 0, 0, 1, 1, 0, WindowClass::INPUT_ONLY, 0, &aux)?;
        self.grips.insert(win, grip);
        Ok(())
    }

    /// The grip's rectangle; windows that cannot be resized hide it under the frame.
    fn grip_rect(&self, win: WinId) -> Option<Rect> {
        let c = self.model.get(win)?;
        let r = c.rect;
        let g = if c.decorated && !c.maximized && !c.fullscreen && !c.hints.fixed() { GRIP } else { 0 };
        Some(Rect { x: r.x - g as i32, y: r.y - g as i32, w: r.w + 2 * g, h: r.h.max(1) + 2 * g })
    }

    /// Sizes the grip and keeps it directly beneath its frame.
    pub(super) fn place_grip(&self, win: WinId) -> Res {
        let (Some(&grip), Some(&frame), Some(r)) = (self.grips.get(&win), self.frames.get(&win), self.grip_rect(win)) else { return Ok(()) };
        let aux = ConfigureWindowAux::new().x(r.x).y(r.y).width(r.w).height(r.h).sibling(frame).stack_mode(StackMode::BELOW);
        self.conn.configure_window(grip, &aux)?;
        Ok(())
    }

    pub(super) fn show_grip(&self, win: WinId, on: bool) -> Res {
        if let Some(&grip) = self.grips.get(&win) {
            if on {
                self.conn.map_window(grip)?;
            } else {
                self.conn.unmap_window(grip)?;
            }
        }
        Ok(())
    }

    pub(super) fn client_of_grip(&self, grip: Window) -> Option<WinId> {
        self.grips.iter().find(|(_, g)| **g == grip).map(|(c, _)| *c)
    }

    fn edges_at(&self, win: WinId, x: i16, y: i16) -> u8 {
        self.grip_rect(win).map_or(0, |r| resize::zone(x.into(), y.into(), r.w, r.h))
    }

    pub(super) fn grip_press(&mut self, win: WinId, e: ButtonPressEvent) -> Res {
        let edges = self.edges_at(win, e.event_x, e.event_y);
        if e.detail != 1 || edges == 0 {
            return Ok(());
        }
        self.model.focus(win);
        if let Some(start) = self.model.get(win).map(|c| c.rect) {
            self.drag = Some(Drag { win, edges, pointer: (e.root_x, e.root_y), start });
        }
        self.apply()
    }

    /// Shows which way the edge under the pointer will pull.
    pub(super) fn grip_hover(&mut self, e: MotionNotifyEvent) -> Res {
        let Some(win) = self.client_of_grip(e.event) else { return Ok(()) };
        let edges = self.edges_at(win, e.event_x, e.event_y);
        let cursor = match self.cursors.get(&edges) {
            Some(&c) => c,
            None => {
                // Glyphs of the core cursor font.
                let glyph: u16 = match edges {
                    x if x == LEFT | TOP => 134,
                    x if x == RIGHT | TOP => 136,
                    x if x == LEFT | BOTTOM => 12,
                    x if x == RIGHT | BOTTOM => 14,
                    LEFT => 70,
                    RIGHT => 96,
                    TOP => 138,
                    BOTTOM => 16,
                    _ => 68,
                };
                let (font, c) = (self.conn.generate_id()?, self.conn.generate_id()?);
                self.conn.open_font(font, b"cursor")?;
                self.conn.create_glyph_cursor(c, font, font, glyph, glyph + 1, 0, 0, 0, u16::MAX, u16::MAX, u16::MAX)?;
                self.conn.close_font(font)?;
                self.cursors.insert(edges, c);
                c
            }
        };
        self.conn.change_window_attributes(e.event, &ChangeWindowAttributesAux::new().cursor(cursor))?;
        Ok(())
    }
}
