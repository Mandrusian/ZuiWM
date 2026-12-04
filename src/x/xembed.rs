//! The old-style system tray: clients hand us windows to put on the panel.
use super::{shell::TrayIcon, Res, Wm};
use x11rb::protocol::xproto::*;
use x11rb::CURRENT_TIME;

pub const ICON: u32 = 20;
const MAX_ICONS: usize = 32;
const REQUEST_DOCK: u32 = 0;

impl Wm {
    pub(super) fn claim_tray(&self, screen: usize) -> Res {
        let selection = self.conn.intern_atom(false, format!("_NET_SYSTEM_TRAY_S{screen}").as_bytes())?.reply()?.atom;
        if self.conn.get_selection_owner(selection)?.reply()?.owner != 0 {
            eprintln!("zuiwm: another system tray is running");
            return Ok(());
        }
        self.conn.set_selection_owner(self.check, selection, CURRENT_TIME)?;
        let msg = ClientMessageEvent::new(32, self.root, self.atoms.MANAGER, [CURRENT_TIME, selection, self.check, 0, 0]);
        self.conn.send_event(false, self.root, EventMask::STRUCTURE_NOTIFY, msg)?;
        Ok(())
    }

    pub(super) fn tray_message(&mut self, e: ClientMessageEvent) -> Res {
        let data = e.data.as_data32();
        let win = data[2];
        let known = self.tray.iter().any(|t| matches!(t, TrayIcon::Window(w) if *w == win));
        if data[1] != REQUEST_DOCK || known || self.tray.len() >= MAX_ICONS || self.model.get(win).is_some() || win == self.root {
            return Ok(());
        }
        let aux = ChangeWindowAttributesAux::new().event_mask(EventMask::STRUCTURE_NOTIFY);
        self.conn.change_window_attributes(win, &aux)?.check()?;
        self.conn.change_save_set(SetMode::INSERT, win)?;
        self.conn.reparent_window(win, self.panel, 0, 0)?;
        self.conn.map_window(win)?;
        self.tray.push(TrayIcon::Window(win));
        self.draw_panel()
    }

    /// Forgets a tray window that was destroyed. True if it was one.
    pub(super) fn drop_tray_window(&mut self, win: Window) -> Result<bool, x11rb::errors::ReplyOrIdError> {
        let before = self.tray.len();
        self.tray.retain(|t| !matches!(t, TrayIcon::Window(w) if *w == win));
        if self.tray.len() == before {
            return Ok(false);
        }
        self.draw_panel()?;
        Ok(true)
    }
}
