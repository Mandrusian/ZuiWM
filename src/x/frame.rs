//! The decoration window around each client, and dragging it about.
use super::{Res, Wm};
use crate::model::{Rect, WinId};
use crate::resize;
use crate::ui::{theme::Color, Canvas};
use x11rb::connection::Connection;
use x11rb::protocol::shape::{self, ConnectionExt as _};
use x11rb::protocol::xproto::*;
use x11rb::NONE;

pub const TITLE_H: u32 = 32;
const BUTTON: u32 = 32;
const RADIUS: u32 = 8;

#[derive(Clone, Copy)]
pub struct Drag {
    pub win: WinId,
    pub edges: u8,
    pub pointer: (i16, i16),
    pub start: Rect,
}

impl Wm {
    pub(super) fn frame_client(&mut self, win: Window, rect: Rect) -> Res {
        let frame = self.conn.generate_id()?;
        let events = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY | EventMask::EXPOSURE
            | EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::BUTTON1_MOTION;
        let aux = CreateWindowAux::new().event_mask(events);
        self.conn.create_window(0, frame, self.root, rect.x as i16, rect.y as i16, rect.w as u16, rect.h as u16, 0, WindowClass::INPUT_OUTPUT, 0, &aux)?;
        self.conn.change_save_set(SetMode::INSERT, win)?;
        self.conn.reparent_window(win, frame, 0, TITLE_H as i16)?;
        self.conn.map_window(win)?;
        self.frames.insert(win, frame);
        self.create_grip(win)?;
        // Click to focus, and Super+drag to move (left) or resize (right).
        self.conn.grab_button(false, win, EventMask::BUTTON_PRESS, GrabMode::SYNC, GrabMode::ASYNC, NONE, NONE, ButtonIndex::M1, ModMask::ANY)?;
        let drag = EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::BUTTON_MOTION;
        for locks in [0, u16::from(ModMask::LOCK), u16::from(ModMask::M2), u16::from(ModMask::LOCK | ModMask::M2)] {
            let mods = ModMask::from(u16::from(ModMask::M4) | locks);
            self.conn.grab_button(false, frame, drag, GrabMode::ASYNC, GrabMode::ASYNC, NONE, NONE, ButtonIndex::M3, mods)?;
            self.conn.grab_button(false, frame, drag, GrabMode::ASYNC, GrabMode::ASYNC, NONE, NONE, ButtonIndex::M1, mods)?;
        }
        Ok(())
    }

    /// Gives a withdrawn client back to the root and drops its frame.
    pub(super) fn unframe(&mut self, win: Window, alive: bool) -> Res {
        let Some(frame) = self.frames.remove(&win) else { return Ok(()) };
        if alive {
            // A leftover synchronous grab would freeze the pointer on the next click.
            self.conn.ungrab_button(ButtonIndex::ANY, win, ModMask::ANY)?;
            self.set32(win, self.atoms.WM_STATE, self.atoms.WM_STATE, &[0, NONE])?;
            self.conn.delete_property(win, self.atoms._NET_WM_DESKTOP)?;
            self.conn.delete_property(win, self.atoms._NET_WM_STATE)?;
            // The client may be gone already; errors arrive later and are only logged.
            let r = self.model.get(win).map(|c| c.rect).unwrap_or_default();
            self.conn.reparent_window(win, self.root, r.x as i16, r.y as i16)?;
            self.conn.change_save_set(SetMode::DELETE, win)?;
        }
        self.conn.destroy_window(frame)?;
        if let Some(grip) = self.grips.remove(&win) {
            self.conn.destroy_window(grip)?;
        }
        Ok(())
    }

    pub(super) fn client_of_frame(&self, frame: Window) -> Option<WinId> {
        self.frames.iter().find(|(_, f)| **f == frame).map(|(c, _)| *c)
    }

    /// Sizes frame and client to the model rectangle and tells the client where it is.
    pub(super) fn place(&self, win: WinId) -> Res {
        let (Some(c), Some(&frame)) = (self.model.get(win), self.frames.get(&win)) else { return Ok(()) };
        let r = c.rect;
        let top = if c.fullscreen || !c.decorated { 0 } else { TITLE_H.min(r.h.saturating_sub(1)) };
        let h = r.h.saturating_sub(top).max(1);
        self.conn.configure_window(frame, &ConfigureWindowAux::new().x(r.x).y(r.y).width(r.w).height(r.h.max(1)))?;
        self.conn.configure_window(win, &ConfigureWindowAux::new().x(0).y(top as i32).width(r.w).height(h).border_width(0))?;
        let notify = ConfigureNotifyEvent {
            response_type: CONFIGURE_NOTIFY_EVENT, sequence: 0, event: win, window: win, above_sibling: NONE,
            x: r.x as i16, y: (r.y + top as i32) as i16, width: r.w as u16, height: h as u16, border_width: 0, override_redirect: false,
        };
        self.conn.send_event(false, win, EventMask::STRUCTURE_NOTIFY, notify)?;
        self.round_corners(frame, r, c.decorated && !c.fullscreen && !c.maximized)?;
        self.place_grip(win)?;
        self.draw(win)
    }

    fn round_corners(&self, frame: Window, r: Rect, round: bool) -> Res {
        let k = if round && r.w > 2 * RADIUS && r.h > RADIUS { RADIUS } else { 0 };
        let mut parts = vec![Rectangle { x: 0, y: k as i16, width: r.w as u16, height: (r.h - k) as u16 }];
        for row in 0..k {
            let dy = (k - row) as f32 - 0.5;
            let inset = (k as f32 - ((k * k) as f32 - dy * dy).sqrt()).round() as u32;
            parts.push(Rectangle { x: inset as i16, y: row as i16, width: (r.w - 2 * inset) as u16, height: 1 });
        }
        self.conn.shape_rectangles(shape::SO::SET, shape::SK::BOUNDING, ClipOrdering::UNSORTED, frame, 0, 0, &parts)?;
        Ok(())
    }

    pub(super) fn draw(&self, win: WinId) -> Res {
        let (Some(c), Some(&frame)) = (self.model.get(win), self.frames.get(&win)) else { return Ok(()) };
        if c.fullscreen || !c.decorated {
            return Ok(());
        }
        let p = self.palette;
        let focused = self.model.focused() == Some(win);
        let w = c.rect.w;
        let mut canvas = Canvas::new(w, TITLE_H);
        canvas.fill_round(Rect { x: 0, y: 0, w, h: TITLE_H }, 0.0, if focused { p.raised } else { p.bg });
        let ink: Color = if focused { p.text } else { p.muted };
        if let Some(font) = &self.font {
            canvas.text(font, 12, 8, &c.title, 14.0, ink, w.saturating_sub(3 * BUTTON + 20));
        }
        let mid = |n: u32| (w as f32 - (n * BUTTON) as f32 + 16.0, 16.0);
        let (x, y) = mid(1);
        let close = if focused { p.danger } else { p.muted };
        canvas.line((x - 5.0, y - 5.0), (x + 5.0, y + 5.0), close);
        canvas.line((x - 5.0, y + 5.0), (x + 5.0, y - 5.0), close);
        let (x, y) = mid(2);
        for (a, b) in [((-5.0, -5.0), (5.0, -5.0)), ((5.0, -5.0), (5.0, 5.0)), ((5.0, 5.0), (-5.0, 5.0)), ((-5.0, 5.0), (-5.0, -5.0))] {
            canvas.line((x + a.0, y + a.1), (x + b.0, y + b.1), ink);
        }
        let (x, y) = mid(3);
        canvas.line((x - 5.0, y + 4.0), (x + 5.0, y + 4.0), ink);
        Ok(canvas.present(&self.conn, frame, self.gc)?)
    }

    pub(super) fn button_press(&mut self, e: ButtonPressEvent) -> Res {
        if let Some(win) = self.client_of_grip(e.event) {
            return self.grip_press(win, e);
        }
        let super_held = u16::from(e.state) & u16::from(ModMask::M4) != 0;
        if self.model.get(e.event).is_some() {
            // The synchronous click-to-focus grab on a client.
            self.model.focus(e.event);
            self.apply()?;
            self.conn.allow_events(Allow::REPLAY_POINTER, e.time)?;
            return Ok(());
        }
        let Some(win) = self.client_of_frame(e.event) else {
            // Never leave a synchronous grab waiting.
            self.conn.allow_events(Allow::REPLAY_POINTER, e.time)?;
            return Ok(());
        };
        self.model.focus(win);
        let Some((start, decorated)) = self.model.get(win).map(|c| (c.rect, c.decorated)) else { return Ok(()) };
        let pointer = (e.root_x, e.root_y);
        if super_held {
            self.drag = Some(Drag { win, edges: if e.detail == 3 { resize::RIGHT | resize::BOTTOM } else { 0 }, pointer, start });
        } else if e.detail == 1 && decorated && e.event_y >= 0 && (e.event_y as u32) < TITLE_H {
            let from_right = start.w.saturating_sub(e.event_x.max(0) as u32);
            match from_right.saturating_sub(1) / BUTTON {
                0 => self.close(win)?,
                1 => self.maximize(win),
                2 => self.model.minimize(win),
                _ => self.drag = Some(Drag { win, edges: 0, pointer, start }),
            }
        }
        self.apply()
    }

    pub(super) fn motion(&mut self, e: MotionNotifyEvent) -> Res {
        let Some(d) = self.drag else { return self.grip_hover(e) };
        let (dx, dy) = (i32::from(e.root_x) - i32::from(d.pointer.0), i32::from(e.root_y) - i32::from(d.pointer.1));
        if dx == 0 && dy == 0 {
            return Ok(());
        }
        let mut r = d.start;
        if d.edges != 0 {
            let Some(c) = self.model.get(d.win) else { return Ok(()) };
            let top = if c.decorated { TITLE_H } else { 0 };
            r = resize::resized(r, d.edges, (dx, dy), top, &c.hints, self.model.area_of(d.win));
        } else {
            r.x += dx;
            r.y += dy;
        }
        self.model.set_rect(d.win, r);
        self.place(d.win)
    }
}
