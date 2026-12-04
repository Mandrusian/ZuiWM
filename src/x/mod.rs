//! The window manager proper: turns X events into model changes and back.
pub mod frame;
mod bus;
mod input;
pub mod props;
pub mod randr;
mod shell;
mod xembed;

use crate::config::Config;
use crate::model::{Model, Rect, WinId};
use crate::ui::{text, theme::Palette};
use frame::TITLE_H;
use anyhow::{anyhow, Context};
use std::collections::{HashMap, HashSet};
use x11rb::connection::Connection;
use x11rb::errors::ReplyOrIdError;
use x11rb::protocol::xproto::*;
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;
use x11rb::{CURRENT_TIME, NONE};

x11rb::atom_manager! {
    pub Atoms: AtomsCookie {
        UTF8_STRING, WM_PROTOCOLS, WM_DELETE_WINDOW, WM_STATE,
        _NET_SUPPORTED, _NET_SUPPORTING_WM_CHECK, _NET_WM_NAME, _NET_CLIENT_LIST,
        _NET_ACTIVE_WINDOW, _NET_NUMBER_OF_DESKTOPS, _NET_CURRENT_DESKTOP,
        _NET_WM_DESKTOP, _NET_CLOSE_WINDOW, _NET_WM_STATE, _NET_WM_STATE_FULLSCREEN, _ZUI_WAKE, MANAGER, _NET_SYSTEM_TRAY_OPCODE,
    }
}

type Res = Result<(), ReplyOrIdError>;

pub struct Wm {
    conn: RustConnection,
    root: Window,
    atoms: Atoms,
    check: Window,
    model: Model,
    mapped: HashSet<WinId>,
    frames: HashMap<WinId, Window>,
    drag: Option<frame::Drag>,
    palette: Palette,
    font: Option<fontdue::Font>,
    gc: Gcontext,
    config: Config,
    keys: HashMap<(u16, u8), crate::keys::Action>,
    super_code: u8,
    super_tap: bool,
    quit: bool,
    panel: Window,
    menu: Option<shell::OpenMenu>,
    tray: Vec<shell::TrayIcon>,
    tray_menu: Option<bus::TrayMenu>,
    bus: Option<std::sync::mpsc::Sender<crate::tray::BusCmd>>,
    bus_tx: crate::tray::BusTx,
    bus_rx: std::sync::mpsc::Receiver<crate::tray::BusMsg>,
    notes: crate::notify::Queue,
    popups: Vec<(u32, Window, Rect)>,
    timers: HashSet<u32>,
}

impl Wm {
    pub fn new(conn: RustConnection, screen: usize, config: Config) -> anyhow::Result<Wm> {
        let root = conn.setup().roots[screen].root;
        let mask = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY | EventMask::PROPERTY_CHANGE;
        conn.change_window_attributes(root, &ChangeWindowAttributesAux::new().event_mask(mask))?
            .check()
            .map_err(|_| anyhow!("another window manager is running"))?;
        let atoms = Atoms::new(&conn)?.reply().context("interning atoms")?;
        let check = conn.generate_id()?;
        conn.create_window(0, check, root, -1, -1, 1, 1, 0, WindowClass::INPUT_ONLY, 0, &CreateWindowAux::new())?;
        randr::watch(&conn, root);
        let mut model = Model::new(config.workspaces, randr::outputs(&conn, root));
        // Read before announcing overwrites it: a restart stays on the same workspace.
        let previous = props::atoms32(&conn, root, atoms._NET_CURRENT_DESKTOP).first().copied().unwrap_or(0);
        model.switch(u8::try_from(previous).unwrap_or(0));
        let gc = conn.generate_id()?;
        conn.create_gc(gc, root, &CreateGCAux::new().graphics_exposures(0))?;
        let font = text::find_font(&config.font).map_err(|e| eprintln!("zuiwm: {e}")).ok();
        let palette = Palette::for_theme(config.theme);
        let (bus_tx, bus_rx) = bus::channel(check, atoms._ZUI_WAKE);
        let mut wm = Wm { conn, root, atoms, check, model, mapped: HashSet::new(), frames: HashMap::new(), drag: None, palette, font, gc, config, keys: HashMap::new(), super_code: 0, super_tap: false, quit: false, panel: NONE, menu: None, tray: Vec::new(), tray_menu: None, bus: None, bus_tx, bus_rx, notes: Default::default(), popups: Vec::new(), timers: HashSet::new() };
        let d = wm.palette.desktop;
        let pixel = u32::from(d.0) << 16 | u32::from(d.1) << 8 | u32::from(d.2);
        wm.conn.change_window_attributes(root, &ChangeWindowAttributesAux::new().background_pixel(pixel))?;
        wm.conn.clear_area(false, root, 0, 0, 0, 0)?;
        wm.panel = wm.create_popup(wm.panel_rect(), EventMask::BUTTON_PRESS)?;
        wm.conn.map_window(wm.panel)?;
        wm.grab_keys()?;
        wm.claim_tray(screen)?;
        shell::start_clock(wm.check, wm.atoms._ZUI_WAKE);
        wm.adopt(u8::try_from(previous).unwrap_or(0))?;
        wm.refresh_panel()?;
        wm.start_bus();
        wm.announce()?;
        Ok(wm)
    }

    fn announce(&self) -> Res {
        let a = &self.atoms;
        let supported = [
            a._NET_SUPPORTING_WM_CHECK, a._NET_WM_NAME, a._NET_CLIENT_LIST, a._NET_ACTIVE_WINDOW,
            a._NET_NUMBER_OF_DESKTOPS, a._NET_CURRENT_DESKTOP, a._NET_WM_DESKTOP, a._NET_CLOSE_WINDOW,
            a._NET_WM_STATE, a._NET_WM_STATE_FULLSCREEN,
        ];
        self.set32(self.root, a._NET_SUPPORTED, AtomEnum::ATOM, &supported)?;
        self.set32(self.root, a._NET_NUMBER_OF_DESKTOPS, AtomEnum::CARDINAL, &[self.model.workspaces().into()])?;
        self.conn.change_property8(PropMode::REPLACE, self.check, a._NET_WM_NAME, a.UTF8_STRING, b"ZuiWM")?;
        self.set32(self.check, a._NET_SUPPORTING_WM_CHECK, AtomEnum::WINDOW, &[self.check])?;
        self.publish()?;
        // Last: clients and tests treat this as "ready".
        self.set32(self.root, a._NET_SUPPORTING_WM_CHECK, AtomEnum::WINDOW, &[self.check])?;
        self.conn.flush()?;
        Ok(())
    }

    /// Runs until the X connection is lost. Anything else is logged and survived.
    pub fn run(&mut self) -> anyhow::Result<()> {
        while !self.quit {
            self.conn.flush()?;
            let event = self.conn.wait_for_event().context("lost the X server")?;
            match self.handle(event) {
                Ok(()) => {}
                Err(ReplyOrIdError::ConnectionError(e)) => return Err(e).context("lost the X server"),
                // Usually a window that vanished while we were working on it.
                Err(e) => eprintln!("zuiwm: {e}"),
            }
        }
        Ok(())
    }

    fn handle(&mut self, event: Event) -> Res {
        match event {
            Event::MapRequest(e) => self.manage(e.window),
            Event::ConfigureRequest(e) => self.configure_request(e),
            Event::DestroyNotify(e) => match self.drop_tray_window(e.window)? {
                true => Ok(()),
                false => self.unmanage(e.window, false),
            },
            // A client unmapped inside its frame (we only ever unmap frames), or a
            // synthetic withdrawal. Real ones on the root come from reparenting.
            Event::UnmapNotify(e) if e.event != self.root || e.response_type & 0x80 != 0 => self.unmanage(e.window, true),
            Event::Expose(e) if e.window == self.panel => self.draw_panel(),
            Event::Expose(e) if self.popups.iter().any(|p| p.1 == e.window) => self.draw_notes(),
            Event::Expose(e) if self.tray_menu.as_ref().is_some_and(|m| m.win == e.window) => self.draw_tray_menu(),
            Event::Expose(e) if self.menu.as_ref().is_some_and(|m| m.win == e.window) => self.draw_menu(),
            Event::Expose(e) if e.count == 0 => match self.client_of_frame(e.window) {
                Some(win) => self.draw(win),
                None => Ok(()),
            },
            Event::MotionNotify(e) => self.motion(e),
            Event::KeyPress(e) if self.menu.is_some() => self.menu_key(e),
            Event::KeyPress(e) => self.key_press(e),
            Event::KeyRelease(e) => self.key_release(e),
            Event::MappingNotify(_) => self.grab_keys(),
            Event::RandrScreenChangeNotify(_) => {
                self.model.set_outputs(randr::outputs(&self.conn, self.root));
                self.apply()
            }
            Event::ButtonRelease(_) => {
                self.drag = None;
                Ok(())
            }
            Event::PropertyNotify(e) if self.model.get(e.window).is_some() => {
                if e.atom == self.atoms._NET_WM_NAME || e.atom == u32::from(AtomEnum::WM_NAME) {
                    let title = props::title(&self.conn, &self.atoms, e.window);
                    self.model.set_title(e.window, &title);
                    self.draw(e.window)?;
                    self.draw_panel()?;
                }
                Ok(())
            }
            Event::ButtonPress(e) => {
                self.super_tap = false;
                if self.tray_menu.is_some() {
                    self.tray_menu_click(e.event_x, e.event_y)
                } else if self.menu.is_some() {
                    self.menu_click(e.event_x, e.event_y)
                } else if self.note_click(e.event)? {
                    Ok(())
                } else if e.event == self.panel {
                    self.panel_click(e.event_x, e.detail)
                } else {
                    self.button_press(e)
                }
            }
            Event::ClientMessage(e) if e.type_ == self.atoms._ZUI_WAKE => self.drain_bus(),
            Event::ClientMessage(e) if e.type_ == self.atoms._NET_SYSTEM_TRAY_OPCODE => self.tray_message(e),
            Event::ClientMessage(e) => self.client_message(e),
            Event::Error(e) => {
                eprintln!("zuiwm: X error {:?} from {:?}", e.error_kind, e.request_name);
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// Takes over windows that were already there, putting each on its old workspace.
    fn adopt(&mut self, current: u8) -> Res {
        let existing = self.conn.query_tree(self.root)?.reply()?.children;
        for win in existing {
            let Some(attrs) = self.conn.get_window_attributes(win)?.reply().ok() else { continue };
            if attrs.override_redirect || attrs.map_state != MapState::VIEWABLE || win == self.panel {
                continue;
            }
            let ws = props::atoms32(&self.conn, win, self.atoms._NET_WM_DESKTOP).first().copied();
            let y = self.conn.get_geometry(win)?.reply().map_or(0, |g| i32::from(g.y));
            if let Err(e) = self.take(win, y - TITLE_H as i32) {
                eprintln!("zuiwm: cannot adopt a window: {e}");
                continue;
            }
            if let Some(ws) = ws.and_then(|w| u8::try_from(w).ok()) {
                self.model.send_to(win, ws);
            }
        }
        self.model.switch(current);
        self.apply()
    }

    fn manage(&mut self, win: Window) -> Res {
        if self.model.get(win).is_some() {
            self.model.focus(win);
            return self.apply();
        }
        let attrs = self.conn.get_window_attributes(win)?.reply()?;
        if attrs.override_redirect {
            return Ok(());
        }
        let y = self.conn.get_geometry(win)?.reply()?.y;
        self.take(win, y.into())?;
        self.apply()
    }

    /// Frames a client and records it, with the frame top at `y`.
    fn take(&mut self, win: Window, y: i32) -> Res {
        let g = self.conn.get_geometry(win)?.reply()?;
        let aux = ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE);
        self.conn.change_window_attributes(win, &aux)?.check()?;
        let title = props::title(&self.conn, &self.atoms, win);
        let rect = Rect { x: g.x.into(), y, w: g.width.into(), h: u32::from(g.height) + TITLE_H };
        self.model.add(win, rect, &title);
        let rect = self.model.get(win).map_or(rect, |c| c.rect);
        self.frame_client(win, rect)
    }

    fn unmanage(&mut self, win: Window, alive: bool) -> Res {
        if self.model.get(win).is_none() {
            return Ok(());
        }
        self.unframe(win, alive)?;
        self.model.remove(win);
        self.mapped.remove(&win);
        if self.drag.is_some_and(|d| d.win == win) {
            self.drag = None;
        }
        self.apply()
    }

    fn configure_request(&mut self, e: ConfigureRequestEvent) -> Res {
        let Some(c) = self.model.get(e.window) else {
            self.conn.configure_window(e.window, &ConfigureWindowAux::from_configure_request(&e))?;
            return Ok(());
        };
        if !c.fullscreen && !c.maximized {
            let mut r = c.rect;
            let m = e.value_mask;
            if m.contains(ConfigWindow::X) { r.x = e.x.into() }
            if m.contains(ConfigWindow::Y) { r.y = e.y.into() }
            if m.contains(ConfigWindow::WIDTH) { r.w = e.width.into() }
            if m.contains(ConfigWindow::HEIGHT) { r.h = u32::from(e.height) + TITLE_H }
            self.model.set_rect(e.window, r);
        }
        self.apply()
    }

    fn client_message(&mut self, e: ClientMessageEvent) -> Res {
        let data = e.data.as_data32();
        if e.type_ == self.atoms._NET_CURRENT_DESKTOP {
            self.model.switch(u8::try_from(data[0]).unwrap_or(u8::MAX));
        } else if self.model.get(e.window).is_none() {
            return Ok(());
        } else if e.type_ == self.atoms._NET_ACTIVE_WINDOW {
            self.model.focus(e.window);
        } else if e.type_ == self.atoms._NET_WM_DESKTOP {
            self.model.send_to(e.window, u8::try_from(data[0]).unwrap_or(u8::MAX));
        } else if e.type_ == self.atoms._NET_CLOSE_WINDOW {
            return self.close(e.window);
        } else if e.type_ == self.atoms._NET_WM_STATE && data[1..3].contains(&self.atoms._NET_WM_STATE_FULLSCREEN) {
            let now = self.model.get(e.window).is_some_and(|c| c.fullscreen);
            self.model.set_fullscreen(e.window, match data[0] { 0 => false, 1 => true, _ => !now });
        } else {
            return Ok(());
        }
        self.apply()
    }

    /// Asks politely when the client supports it, otherwise disconnects it.
    pub fn close(&self, win: Window) -> Res {
        let a = &self.atoms;
        if props::atoms32(&self.conn, win, a.WM_PROTOCOLS).contains(&a.WM_DELETE_WINDOW) {
            let msg = ClientMessageEvent::new(32, win, a.WM_PROTOCOLS, [a.WM_DELETE_WINDOW, CURRENT_TIME, 0, 0, 0]);
            self.conn.send_event(false, win, EventMask::NO_EVENT, msg)?;
        } else {
            self.conn.kill_client(win)?;
        }
        Ok(())
    }

    /// Makes the screen match the model. One vanished window must not stop the rest.
    fn apply(&mut self) -> Res {
        let visible = self.model.visible();
        let focused = self.model.focused();
        for id in self.model.ids().collect::<Vec<_>>() {
            let Some(c) = self.model.get(id) else { continue };
            let (ws, full) = (c.workspace, c.fullscreen);
            let show = visible.contains(&id);
            let Some(&frame) = self.frames.get(&id) else { continue };
            if show {
                self.place(id)?;
                if self.mapped.insert(id) {
                    self.conn.map_window(frame)?;
                }
            } else if self.mapped.remove(&id) {
                self.conn.unmap_window(frame)?;
            }
            self.set32(id, self.atoms.WM_STATE, self.atoms.WM_STATE, &[if show { 1 } else { 3 }, NONE])?;
            self.set32(id, self.atoms._NET_WM_DESKTOP, AtomEnum::CARDINAL, &[ws.into()])?;
            let state: &[u32] = if full { &[self.atoms._NET_WM_STATE_FULLSCREEN] } else { &[] };
            self.set32(id, self.atoms._NET_WM_STATE, AtomEnum::ATOM, state)?;
        }
        match focused {
            Some(id) => {
                if let Some(&frame) = self.frames.get(&id) {
                    self.conn.configure_window(frame, &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE))?;
                }
                self.conn.set_input_focus(InputFocus::POINTER_ROOT, id, CURRENT_TIME)?;
            }
            None => {
                self.conn.set_input_focus(InputFocus::POINTER_ROOT, self.root, CURRENT_TIME)?;
            }
        }
        self.refresh_panel()?;
        self.publish()
    }

    fn publish(&self) -> Res {
        let a = &self.atoms;
        let ids: Vec<u32> = self.model.ids().collect();
        self.set32(self.root, a._NET_CLIENT_LIST, AtomEnum::WINDOW, &ids)?;
        self.set32(self.root, a._NET_ACTIVE_WINDOW, AtomEnum::WINDOW, &[self.model.focused().unwrap_or(NONE)])?;
        self.set32(self.root, a._NET_CURRENT_DESKTOP, AtomEnum::CARDINAL, &[self.model.current().into()])
    }

    fn set32(&self, win: Window, prop: Atom, kind: impl Into<Atom>, data: &[u32]) -> Res {
        self.conn.change_property32(PropMode::REPLACE, win, prop, kind, data)?;
        Ok(())
    }
}
