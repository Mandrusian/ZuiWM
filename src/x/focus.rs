//! Who gets the keyboard, what covers what, and the pointer's shape.
use super::{props, Res, Wm};
use crate::model::WinId;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;
use x11rb::CURRENT_TIME;

impl Wm {
    /// The ICCCM focus models: set it, ask the client to take it, or both.
    pub(super) fn give_focus(&self, target: Option<WinId>) -> Res {
        let Some(win) = target else {
            self.conn.set_input_focus(InputFocus::POINTER_ROOT, self.root, CURRENT_TIME)?;
            return Ok(());
        };
        let hints = props::atoms32(&self.conn, win, AtomEnum::WM_HINTS.into());
        let wants_input = !(hints.first().is_some_and(|f| f & 1 != 0) && hints.get(1) == Some(&0));
        if wants_input {
            self.conn.set_input_focus(InputFocus::POINTER_ROOT, win, CURRENT_TIME)?;
        }
        let a = &self.atoms;
        if props::atoms32(&self.conn, win, a.WM_PROTOCOLS).contains(&a.WM_TAKE_FOCUS) {
            let msg = ClientMessageEvent::new(32, win, a.WM_PROTOCOLS, [a.WM_TAKE_FOCUS, CURRENT_TIME, 0, 0, 0]);
            self.conn.send_event(false, win, EventMask::NO_EVENT, msg)?;
        }
        Ok(())
    }

    fn raise(&self, win: Window) -> Res {
        self.conn.configure_window(win, &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE))?;
        Ok(())
    }

    /// Bottom to top: windows, the focused one with its dialogs, the panel
    /// (under a fullscreen window), then our own popups.
    pub(super) fn restack(&self, focused: Option<WinId>) -> Res {
        let full = focused.and_then(|id| self.model.get(id)).is_some_and(|c| c.fullscreen);
        if full {
            self.raise(self.panel)?;
        }
        for id in focused.map(|f| self.model.family(f)).unwrap_or_default() {
            if let Some(&frame) = self.frames.get(&id) {
                self.raise(frame)?;
                self.place_grip(id)?;
            }
        }
        if !full {
            self.raise(self.panel)?;
        }
        self.raise_popups()
    }

    pub(super) fn raise_popups(&self) -> Res {
        let menus = self.menu.as_ref().map(|m| m.win).into_iter().chain(self.tray_menu_window());
        for win in self.popups.iter().map(|p| p.1).chain(menus) {
            self.raise(win)?;
        }
        Ok(())
    }

    /// The plain arrow instead of the server's default cross.
    pub(super) fn set_cursor(&self) -> Res {
        const LEFT_PTR: u16 = 68;
        let (font, cursor) = (self.conn.generate_id()?, self.conn.generate_id()?);
        self.conn.open_font(font, b"cursor")?;
        self.conn.create_glyph_cursor(cursor, font, font, LEFT_PTR, LEFT_PTR + 1, 0, 0, 0, u16::MAX, u16::MAX, u16::MAX)?;
        self.conn.change_window_attributes(self.root, &ChangeWindowAttributesAux::new().cursor(cursor))?;
        self.conn.close_font(font)?;
        Ok(())
    }
}
