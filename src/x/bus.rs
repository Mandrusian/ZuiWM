//! What arrives from D-Bus: tray items, their menus and notifications.
use super::{shell::TrayIcon, Res, Wm};
use crate::model::Rect;
use crate::notify::Note;
use crate::tray::{sni, BusCmd, BusMsg, BusTx};
use crate::ui::Canvas;
use std::sync::mpsc;
use std::time::Duration;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;
use x11rb::{CURRENT_TIME, NONE};

const NOTE_W: u32 = 320;
const LINE: u32 = 18;
const ENTRY_H: u32 = 30;

pub struct TrayMenu {
    pub win: Window,
    id: String,
    items: Vec<(i32, String)>,
    area: Rect,
}

/// A sender whose messages wake the event loop through a second X connection.
pub fn channel(target: Window, wake: Atom) -> (BusTx, mpsc::Receiver<BusMsg>) {
    let (tx, rx) = mpsc::channel();
    let waker = x11rb::connect(None).ok().map(|(c, _)| c);
    let tx = BusTx::new(tx, move || {
        let Some(conn) = &waker else { return };
        let msg = ClientMessageEvent::new(32, target, wake, [0u32; 5]);
        // If the server is gone the main loop is already ending.
        let _ = conn.send_event(false, target, EventMask::NO_EVENT, msg).map(|_| conn.flush());
    });
    (tx, rx)
}

impl Wm {
    pub(super) fn start_bus(&mut self) {
        self.bus = sni::spawn(self.bus_tx.clone());
    }

    pub(super) fn drain_bus(&mut self) -> Res {
        while let Ok(msg) = self.bus_rx.try_recv() {
            match msg {
                BusMsg::TrayAdd { id, icon } => {
                    let new = TrayIcon::Item { id: id.clone(), icon };
                    match self.tray.iter().position(|t| matches!(t, TrayIcon::Item { id: i, .. } if *i == id)) {
                        Some(at) => self.tray[at] = new,
                        None if self.tray.len() < 64 => self.tray.push(new),
                        None => {}
                    }
                }
                BusMsg::TrayRemove(id) => self.tray.retain(|t| !matches!(t, TrayIcon::Item { id: i, .. } if *i == id)),
                BusMsg::TrayMenu { id, items } => self.open_tray_menu(id, items)?,
                BusMsg::Notify(note) => self.notify(note)?,
                BusMsg::CloseNote(id) => self.close_note(id)?,
            }
        }
        self.draw_panel()
    }

    pub fn notify(&mut self, note: Note) -> Res {
        self.notes.push(note);
        self.show_notes()
    }

    fn close_note(&mut self, id: u32) -> Res {
        self.notes.close(id);
        self.timers.remove(&id);
        self.show_notes()
    }

    /// Rebuilds the popup stack in the top right corner of the primary monitor.
    fn show_notes(&mut self) -> Res {
        for (_, win, _) in self.popups.drain(..) {
            self.conn.destroy_window(win)?;
        }
        let screen = self.model.outputs().first().copied().unwrap_or_default();
        let mut y = screen.y + 8;
        let visible: Vec<Note> = self.notes.visible().to_vec();
        for note in visible {
            let lines = note.body.lines().count() as u32;
            let area = Rect { x: screen.x + screen.w.saturating_sub(NOTE_W + 8) as i32, y, w: NOTE_W, h: 36 + lines * LINE + 8 };
            let win = self.create_popup(area, EventMask::BUTTON_PRESS)?;
            self.conn.map_window(win)?;
            self.popups.push((note.id, win, area));
            y += area.h as i32 + 8;
            // The clock starts when a note first appears, not while it waits its turn.
            if note.timeout_ms > 0 && self.timers.insert(note.id) {
                let (tx, id, wait) = (self.bus_tx.clone(), note.id, Duration::from_millis(note.timeout_ms.into()));
                std::thread::spawn(move || {
                    std::thread::sleep(wait);
                    tx.send(BusMsg::CloseNote(id));
                });
            }
        }
        self.raise_popups()?;
        self.draw_notes()
    }

    pub(super) fn draw_notes(&self) -> Res {
        let p = self.palette;
        for &(id, win, area) in &self.popups {
            let Some(note) = self.notes.visible().iter().find(|n| n.id == id) else { continue };
            let mut c = Canvas::new(area.w, area.h);
            c.fill_round(Rect { x: 0, y: 0, w: area.w, h: area.h }, 0.0, p.raised);
            c.fill_round(Rect { x: 0, y: 0, w: 4, h: area.h }, 0.0, p.accent);
            if let Some(font) = &self.font {
                c.text(font, 16, 12, &note.summary, 14.0, p.text, area.w - 32);
                for (i, line) in note.body.lines().enumerate() {
                    c.text(font, 16, 36 + i as i32 * LINE as i32, line, 13.0, p.muted, area.w - 32);
                }
            }
            c.present(&self.conn, win, self.gc)?;
        }
        Ok(())
    }

    /// True if the click was on a notification, which dismisses it.
    pub(super) fn note_click(&mut self, win: Window) -> Result<bool, x11rb::errors::ReplyOrIdError> {
        let Some(&(id, ..)) = self.popups.iter().find(|p| p.1 == win) else { return Ok(false) };
        self.close_note(id)?;
        Ok(true)
    }

    pub(super) fn tray_item_click(&mut self, index: usize, button: u8, x: i32) {
        let Some(TrayIcon::Item { id, .. }) = self.tray.get(index) else { return };
        let (id, y) = (id.clone(), self.panel_rect().y);
        let cmd = if button == 3 { BusCmd::ContextMenu { id, x, y } } else { BusCmd::Activate { id, x, y } };
        self.send_bus(cmd);
    }

    fn send_bus(&self, cmd: BusCmd) {
        if let Some(bus) = &self.bus {
            if bus.send(cmd).is_err() {
                eprintln!("zuiwm: the D-Bus thread has stopped");
            }
        }
    }

    fn open_tray_menu(&mut self, id: String, items: Vec<(i32, String)>) -> Res {
        self.close_tray_menu()?;
        self.close_menu()?;
        if items.is_empty() {
            return Ok(());
        }
        let panel = self.panel_rect();
        let h = (items.len() as u32 * ENTRY_H + 8).min(panel.y.max(40) as u32);
        let pointer = self.conn.query_pointer(self.root)?.reply()?;
        let left = i32::from(pointer.root_x).min(panel.x + panel.w as i32 - 228).max(panel.x);
        let area = Rect { x: left, y: panel.y - h as i32 - 4, w: 220, h };
        let win = self.create_popup(area, EventMask::BUTTON_PRESS)?;
        self.conn.map_window(win)?;
        let grab = self.conn.grab_pointer(false, win, EventMask::BUTTON_PRESS, GrabMode::ASYNC, GrabMode::ASYNC, NONE, NONE, CURRENT_TIME)?.reply()?;
        if grab.status != GrabStatus::SUCCESS {
            self.conn.destroy_window(win)?;
            return Ok(());
        }
        self.tray_menu = Some(TrayMenu { win, id, items, area });
        self.draw_tray_menu()
    }

    pub(super) fn draw_tray_menu(&self) -> Res {
        let Some(m) = &self.tray_menu else { return Ok(()) };
        let p = self.palette;
        let mut c = Canvas::new(m.area.w, m.area.h);
        c.fill_round(Rect { x: 0, y: 0, w: m.area.w, h: m.area.h }, 0.0, p.bg);
        if let Some(font) = &self.font {
            for (i, (_, label)) in m.items.iter().enumerate() {
                c.text(font, 14, 12 + i as i32 * ENTRY_H as i32, label, 13.0, p.text, m.area.w - 28);
            }
        }
        Ok(c.present(&self.conn, m.win, self.gc)?)
    }

    pub(super) fn close_tray_menu(&mut self) -> Res {
        if let Some(m) = self.tray_menu.take() {
            self.conn.ungrab_pointer(CURRENT_TIME)?;
            self.conn.destroy_window(m.win)?;
        }
        Ok(())
    }

    pub(super) fn tray_menu_window(&self) -> Option<Window> {
        self.tray_menu.as_ref().map(|m| m.win)
    }

    pub(super) fn tray_menu_click(&mut self, button: u8, x: i16, y: i16) -> Res {
        if button > 3 {
            return Ok(());
        }
        let Some(m) = &self.tray_menu else { return Ok(()) };
        let inside = button == 1 && x >= 0 && y >= 4 && (x as u32) < m.area.w && (y as u32) < m.area.h;
        if let Some(&(item, _)) = inside.then(|| m.items.get((y as usize - 4) / ENTRY_H as usize)).flatten() {
            self.send_bus(BusCmd::MenuClick { id: m.id.clone(), item });
        }
        self.close_tray_menu()
    }
}
