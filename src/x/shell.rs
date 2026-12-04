//! The panel and app menu windows.
use super::{Res, Wm};
use crate::apps::{self, App};
use crate::menu::{rows_for, Key, Outcome, Search};
use crate::model::{Rect, PANEL_H};
use crate::panel::{self, Item};
use crate::ui::{icon, Canvas};
use super::xembed::ICON;
use std::path::PathBuf;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;
use x11rb::{CURRENT_TIME, NONE};

const MENU_W: u32 = 360;
const ROW_H: u32 = 36;
/// Search field, ten rows and the Log out line.
const MENU_H: u32 = 48 + 10 * ROW_H + 44;

pub enum TrayIcon {
    Window(Window),
    Item { id: String, icon: Option<resvg::tiny_skia::Pixmap> },
}

pub struct OpenMenu {
    pub win: Window,
    apps: Vec<App>,
    search: Search,
    area: Rect,
    /// Log out was clicked once and waits for a second click.
    confirm: bool,
}

fn app_dirs() -> Vec<PathBuf> {
    let home = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")));
    let system = std::env::var("XDG_DATA_DIRS").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    home.into_iter().chain(system.split(':').map(PathBuf::from)).map(|d| d.join("applications")).collect()
}

/// Wakes the event loop at every new minute so the clock stays right.
pub fn start_clock(target: Window, wake: Atom) {
    std::thread::spawn(move || {
        let Ok((conn, _)) = x11rb::connect(None) else { return };
        loop {
            let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
            std::thread::sleep(std::time::Duration::from_secs(60 - secs % 60));
            let msg = ClientMessageEvent::new(32, target, wake, [0u32; 5]);
            if conn.send_event(false, target, EventMask::NO_EVENT, msg).is_err() || conn.flush().is_err() {
                return;
            }
        }
    });
}

impl Wm {
    pub(super) fn panel_rect(&self) -> Rect {
        let o = self.model.outputs().first().copied().unwrap_or(Rect { x: 0, y: 0, w: 640, h: 480 });
        Rect { x: o.x, y: o.y + o.h.saturating_sub(PANEL_H) as i32, w: o.w, h: PANEL_H }
    }

    pub(super) fn create_popup(&self, r: Rect, events: EventMask) -> Result<Window, x11rb::errors::ReplyOrIdError> {
        let win = self.conn.generate_id()?;
        let aux = CreateWindowAux::new().override_redirect(1).event_mask(events | EventMask::EXPOSURE);
        self.conn.create_window(0, win, self.root, r.x as i16, r.y as i16, r.w as u16, r.h as u16, 0, WindowClass::INPUT_OUTPUT, 0, &aux)?;
        Ok(win)
    }

    fn panel_items(&self) -> Vec<(Item, Rect)> {
        let m = &self.model;
        let tasks: Vec<_> = m.ids().filter(|id| m.get(*id).is_some_and(|c| c.workspace == m.current())).collect();
        panel::layout(self.panel_rect().w, m.workspaces(), &tasks, self.tray.len())
    }

    /// Positions and redraws the panel. Stacking is `restack`'s job.
    pub(super) fn refresh_panel(&self) -> Res {
        let r = self.panel_rect();
        self.conn.configure_window(self.panel, &ConfigureWindowAux::new().x(r.x).y(r.y).width(r.w).height(r.h))?;
        self.draw_panel()
    }

    pub(super) fn draw_panel(&self) -> Res {
        let (p, r) = (self.palette, self.panel_rect());
        let mut c = Canvas::new(r.w, r.h);
        c.fill_round(Rect { x: 0, y: 0, w: r.w, h: r.h }, 0.0, p.bg);
        let focused = self.model.focused();
        let label = |c: &mut Canvas, s: &str, at: Rect, pad: u32, color| {
            if let Some(font) = &self.font {
                c.text(font, at.x + pad as i32, 12, s, 13.0, color, at.w.saturating_sub(pad + 8));
            }
        };
        let pill = |at: Rect| Rect { x: at.x + 2, y: 5, w: at.w.saturating_sub(4), h: PANEL_H - 10 };
        for (item, at) in self.panel_items() {
            match item {
                Item::Menu => {
                    c.fill_round(pill(at), 8.0, if self.menu.is_some() { p.raised } else { p.bg });
                    for (dx, dy) in [(0, 0), (9, 0), (0, 9), (9, 9)] {
                        c.fill_round(Rect { x: at.x + 16 + dx, y: 12 + dy, w: 7, h: 7 }, 2.0, p.accent);
                    }
                }
                Item::Workspace(n) => {
                    let here = n == self.model.current();
                    if here {
                        c.fill_round(pill(at), 8.0, p.accent);
                    }
                    label(&mut c, &(n + 1).to_string(), at, 12, if here { p.bg } else { p.muted });
                }
                Item::Task(id) => {
                    let Some(client) = self.model.get(id) else { continue };
                    if focused == Some(id) {
                        c.fill_round(pill(at), 8.0, p.raised);
                    }
                    label(&mut c, &client.title, at, 12, if client.minimized { p.muted } else { p.text });
                }
                Item::Clock => label(&mut c, &chrono::Local::now().format("%H:%M").to_string(), at, 16, p.text),
                Item::Tray(i) => match self.tray.get(i) {
                    Some(TrayIcon::Item { icon: Some(img), .. }) => c.image(at.x + 4, 10, img),
                    Some(TrayIcon::Item { icon: None, .. }) => c.fill_round(Rect { x: at.x + 8, y: 14, w: 12, h: 12 }, 6.0, p.muted),
                    _ => {}
                },
            }
        }
        c.present(&self.conn, self.panel, self.gc)?;
        self.place_tray_windows()
    }

    fn place_tray_windows(&self) -> Res {
        for (item, at) in self.panel_items() {
            if let Item::Tray(i) = item {
                if let Some(TrayIcon::Window(w)) = self.tray.get(i) {
                    let aux = ConfigureWindowAux::new().x(at.x + 4).y(10).width(ICON).height(ICON);
                    self.conn.configure_window(*w, &aux)?;
                }
            }
        }
        Ok(())
    }

    pub(super) fn panel_click(&mut self, x: i16, button: u8) -> Res {
        let x = i32::from(x);
        let hit = self.panel_items().into_iter().find(|(_, r)| x >= r.x && x < r.x + r.w as i32);
        let hit = hit.filter(|(i, _)| button == 1 || (button == 3 && matches!(i, Item::Tray(_))));
        match hit.map(|(i, _)| i) {
            Some(Item::Menu) => return self.toggle_menu(),
            Some(Item::Workspace(n)) => self.model.switch(n),
            Some(Item::Task(id)) if self.model.focused() == Some(id) => self.model.minimize(id),
            Some(Item::Task(id)) => self.model.focus(id),
            Some(Item::Tray(i)) => {
                self.tray_item_click(i, button, x);
                return Ok(());
            }
            _ => return Ok(()),
        }
        self.apply()
    }

    pub(super) fn toggle_menu(&mut self) -> Res {
        if self.menu.is_some() {
            return self.close_menu();
        }
        let panel = self.panel_rect();
        let h = MENU_H.min((panel.y.max(0)) as u32).max(PANEL_H);
        let area = Rect { x: panel.x + 6, y: panel.y - h as i32 - 6, w: MENU_W.min(panel.w), h };
        let win = self.create_popup(area, EventMask::BUTTON_PRESS)?;
        self.conn.map_window(win)?;
        self.conn.configure_window(win, &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE))?;
        let keyboard = self.conn.grab_keyboard(false, win, CURRENT_TIME, GrabMode::ASYNC, GrabMode::ASYNC)?.reply()?.status;
        let pointer = self.conn.grab_pointer(false, win, EventMask::BUTTON_PRESS, GrabMode::ASYNC, GrabMode::ASYNC, NONE, NONE, CURRENT_TIME)?.reply()?.status;
        if keyboard != GrabStatus::SUCCESS || pointer != GrabStatus::SUCCESS {
            // Someone else holds the input: a menu we cannot control is worse than none.
            self.conn.ungrab_keyboard(CURRENT_TIME)?;
            self.conn.ungrab_pointer(CURRENT_TIME)?;
            self.conn.destroy_window(win)?;
            return Ok(());
        }
        self.menu = Some(OpenMenu { win, apps: apps::scan(&app_dirs()), search: Search::default(), area, confirm: false });
        self.draw_menu()?;
        self.draw_panel()
    }

    pub(super) fn close_menu(&mut self) -> Res {
        let Some(m) = self.menu.take() else { return Ok(()) };
        self.conn.ungrab_keyboard(CURRENT_TIME)?;
        self.conn.ungrab_pointer(CURRENT_TIME)?;
        self.conn.destroy_window(m.win)?;
        self.draw_panel()
    }

    pub(super) fn draw_menu(&self) -> Res {
        let Some(m) = &self.menu else { return Ok(()) };
        let p = self.palette;
        let (w, h) = (m.area.w, m.area.h);
        let mut c = Canvas::new(w, h);
        c.fill_round(Rect { x: 0, y: 0, w, h }, 0.0, p.bg);
        c.fill_round(Rect { x: 8, y: 8, w: w.saturating_sub(16), h: 32 }, 8.0, p.raised);
        let list = apps::filter(&m.apps, &m.search.query);
        let rows = rows_for(h);
        let first = (m.search.selected + 1).saturating_sub(rows);
        if let Some(font) = &self.font {
            let (query, ink) = if m.search.query.is_empty() { ("Search apps", p.muted) } else { (m.search.query.as_str(), p.text) };
            c.text(font, 20, 16, query, 14.0, ink, w.saturating_sub(40));
            for (row, app) in list.iter().skip(first).take(rows).enumerate() {
                let y = 48 + row as i32 * ROW_H as i32;
                if first + row == m.search.selected {
                    c.fill_round(Rect { x: 8, y, w: w.saturating_sub(16), h: ROW_H }, 8.0, p.raised);
                }
                if let Some(img) = app.icon.as_deref().and_then(|n| icon::load(n, 22)) {
                    c.image(18, y + 7, &img);
                }
                c.text(font, 52, y + 10, &app.name, 14.0, p.text, w.saturating_sub(68));
            }
            let (label, ink) = if m.confirm { ("Click again to log out", p.danger) } else { ("Log out", p.muted) };
            c.text(font, 20, h as i32 - 30, label, 14.0, ink, w.saturating_sub(40));
        }
        Ok(c.present(&self.conn, m.win, self.gc)?)
    }

    pub(super) fn menu_key(&mut self, e: KeyPressEvent) -> Res {
        let shift = u16::from(e.state) & u16::from(ModMask::SHIFT) != 0;
        let map = self.conn.get_keyboard_mapping(e.detail, 1)?.reply()?;
        let sym = map.keysyms.get(usize::from(shift)).copied().filter(|s| *s != 0).or_else(|| map.keysyms.first().copied()).unwrap_or(0);
        let key = match sym {
            0xff08 => Key::Backspace,
            0xff52 => Key::Up,
            0xff54 => Key::Down,
            0xff0d => Key::Return,
            0xff1b | crate::keys::SUPER_L => Key::Escape,
            0x20..=0x7e | 0xa0..=0xff => Key::Char(char::from(sym as u8)),
            _ => return Ok(()),
        };
        let Some(m) = self.menu.as_mut() else { return Ok(()) };
        let rows = apps::filter(&m.apps, &m.search.query).len();
        match m.search.press(key, rows) {
            Outcome::Redraw => self.draw_menu(),
            Outcome::Close => self.close_menu(),
            Outcome::Choose(i) => self.choose(i),
        }
    }

    /// Coordinates are relative to the menu, which holds the pointer grab.
    pub(super) fn menu_click(&mut self, button: u8, x: i16, y: i16) -> Res {
        let Some(m) = self.menu.as_mut() else { return Ok(()) };
        let (x, y) = (i32::from(x), i32::from(y));
        if button == 4 || button == 5 {
            let listed = apps::filter(&m.apps, &m.search.query).len();
            m.search.press(if button == 4 { Key::Up } else { Key::Down }, listed);
            return self.draw_menu();
        }
        if x < 0 || y < 0 || x >= m.area.w as i32 || y >= m.area.h as i32 {
            return self.close_menu();
        }
        if button != 1 {
            return Ok(());
        }
        if y >= m.area.h as i32 - 44 {
            if std::mem::replace(&mut m.confirm, true) {
                self.quit = true;
                return Ok(());
            }
            return self.draw_menu();
        }
        m.confirm = false;
        let rows = rows_for(m.area.h);
        if y >= 48 && ((y - 48) as u32 / ROW_H) < rows as u32 {
            let first = (m.search.selected + 1).saturating_sub(rows);
            return self.choose(first + ((y - 48) as u32 / ROW_H) as usize);
        }
        self.draw_menu()
    }

    fn choose(&mut self, index: usize) -> Res {
        let Some(m) = &self.menu else { return Ok(()) };
        let Some(app) = apps::filter(&m.apps, &m.search.query).get(index).map(|a| (*a).clone()) else { return Ok(()) };
        let mut argv = app.exec;
        if app.terminal {
            argv.splice(0..0, [self.config.terminal.clone(), "-e".into()]);
        }
        self.close_menu()?;
        self.launch(&argv);
        Ok(())
    }
}
