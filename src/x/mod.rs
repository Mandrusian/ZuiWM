//! The window manager proper: turns X events into model changes and back.
pub mod frame;
mod bus;
mod desktop;
mod grip;
mod input;
pub mod props;
mod focus;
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
        WM_TAKE_FOCUS, WM_CHANGE_STATE, _NET_WM_STATE_MAXIMIZED_VERT, _NET_WM_STATE_MAXIMIZED_HORZ,
        _NET_WM_STATE_HIDDEN, _NET_WM_WINDOW_TYPE, _NET_WM_WINDOW_TYPE_DOCK, _NET_WM_WINDOW_TYPE_DESKTOP,
        _NET_WM_WINDOW_TYPE_SPLASH, _MOTIF_WM_HINTS, _XEMBED_INFO,
    }
}

type Res = Result<(), ReplyOrIdError>;

/// Drawing assumes 32-bit pixels at depth 24.
fn check_depth(depth: u8) -> anyhow::Result<()> {
    anyhow::ensure!(depth == 24, "ZuiWM needs a 24-bit display, this one is {depth}-bit");
    Ok(())
}

pub struct Wm {
    conn: RustConnection,
    root: Window,
    atoms: Atoms,
    check: Window,
    model: Model,
    mapped: HashSet<WinId>,
    frames: HashMap<WinId, Window>,
    grips: HashMap<WinId, Window>,
    cursors: HashMap<u8, Cursor>,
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
    /// The focused window and whether it was fullscreen, as last put on screen.
    shown_focus: Option<(Option<WinId>, bool)>,
}

impl Wm {
    pub fn new(conn: RustConnection, screen: usize, config: Config) -> anyhow::Result<Wm> {
        let root = conn.setup().roots[screen].root;
        check_depth(conn.setup().roots[screen].root_depth)?;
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
        let mut wm = Wm { conn, root, atoms, check, model, mapped: HashSet::new(), frames: HashMap::new(), grips: HashMap::new(), cursors: HashMap::new(), drag: None, palette, font, gc, config, keys: HashMap::new(), super_code: 0, super_tap: false, quit: false, panel: NONE, menu: None, tray: Vec::new(), tray_menu: None, bus: None, bus_tx, bus_rx, notes: Default::default(), popups: Vec::new(), timers: HashSet::new(), shown_focus: None };
        wm.paint_wallpaper()?;
        wm.set_cursor()?;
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
        let mut next = None;
        while !self.quit {
            self.conn.flush()?;
            let mut event = match next.take() {
                Some(e) => e,
                None => self.conn.wait_for_event().context("lost the X server")?,
            };
            // Only the newest pointer position matters while dragging.
            while matches!(event, Event::MotionNotify(_)) {
                match self.conn.poll_for_event().context("lost the X server")? {
                    Some(e @ Event::MotionNotify(_)) => event = e,
                    other => {
                        next = other;
                        break;
                    }
                }
            }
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
                self.paint_wallpaper()?;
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
                if self.tray_menu.as_ref().is_some_and(|m| m.win == e.event) {
                    self.tray_menu_click(e.detail, e.event_x, e.event_y)
                } else if self.menu.as_ref().is_some_and(|m| m.win == e.event) {
                    self.menu_click(e.detail, e.event_x, e.event_y)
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
            // Tray icons handed back by a crash dock again by themselves.
            let tray_icon = props::exists(&self.conn, win, self.atoms._XEMBED_INFO);
            if attrs.override_redirect || attrs.map_state != MapState::VIEWABLE || win == self.panel || tray_icon {
                continue;
            }
            let ws = props::atoms32(&self.conn, win, self.atoms._NET_WM_DESKTOP).first().copied();
            let y = self.conn.get_geometry(win)?.reply().map_or(0, |g| i32::from(g.y));
            if let Err(e) = self.take(win, Some(y)) {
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
        if self.leave_unmanaged(win)? {
            return Ok(());
        }
        self.take(win, None)?;
        self.apply()
    }

    /// Docks, desktops and splash screens are shown but not framed.
    fn leave_unmanaged(&self, win: Window) -> Result<bool, ReplyOrIdError> {
        let a = &self.atoms;
        let kinds = props::atoms32(&self.conn, win, a._NET_WM_WINDOW_TYPE);
        let desktop = kinds.contains(&a._NET_WM_WINDOW_TYPE_DESKTOP);
        if !desktop && !kinds.contains(&a._NET_WM_WINDOW_TYPE_DOCK) && !kinds.contains(&a._NET_WM_WINDOW_TYPE_SPLASH) {
            return Ok(false);
        }
        self.conn.map_window(win)?;
        if desktop {
            self.conn.configure_window(win, &ConfigureWindowAux::new().stack_mode(StackMode::BELOW))?;
        }
        Ok(true)
    }

    /// Frames a client and records it. `adopted_y` is where an already visible
    /// client sits, which puts its frame one title bar higher.
    fn take(&mut self, win: Window, adopted_y: Option<i32>) -> Res {
        let g = self.conn.get_geometry(win)?.reply()?;
        let aux = ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE);
        self.conn.change_window_attributes(win, &aux)?.check()?;
        let a = self.atoms;
        let motif = props::atoms32(&self.conn, win, a._MOTIF_WM_HINTS);
        let decorated = !(motif.first().is_some_and(|f| f & 2 != 0) && motif.get(2) == Some(&0));
        let top = if decorated { TITLE_H } else { 0 };
        let hints = props::hints(&self.conn, win);
        let (w, h) = hints.constrain(g.width.into(), g.height.into());
        let title = props::title(&self.conn, &a, win);
        let parent = props::atoms32(&self.conn, win, AtomEnum::WM_TRANSIENT_FOR.into()).first().copied();
        let states = props::atoms32(&self.conn, win, a._NET_WM_STATE);
        let mut rect = Rect { x: g.x.into(), y: adopted_y.map_or(g.y.into(), |y| y - top as i32), w, h: h + top };
        if adopted_y.is_none() && (g.x, g.y) == (0, 0) {
            // No position asked for: over the parent, otherwise cascade from the middle.
            let around = parent.and_then(|p| self.model.get(p)).map(|c| c.rect);
            let step = if around.is_some() { 0 } else { (self.model.ids().count() % 6) as i32 * 28 };
            let area = around.or_else(|| self.model.outputs().first().copied()).unwrap_or(rect);
            rect.x = area.x + (area.w as i32 - rect.w as i32) / 2 + step;
            rect.y = area.y + (area.h as i32 - rect.h as i32) / 2 + step;
        }
        self.model.add(win, rect, &title);
        self.model.describe(win, hints, decorated);
        if let Some(p) = parent {
            self.model.set_parent(win, p);
        }
        if states.contains(&a._NET_WM_STATE_MAXIMIZED_VERT) && states.contains(&a._NET_WM_STATE_MAXIMIZED_HORZ) {
            self.maximize(win);
        }
        if states.contains(&a._NET_WM_STATE_FULLSCREEN) {
            self.model.set_fullscreen(win, true);
        }
        if states.contains(&a._NET_WM_STATE_HIDDEN) {
            self.model.minimize(win);
        }
        let rect = self.model.get(win).map_or(rect, |c| c.rect);
        self.frame_client(win, rect)
    }

    /// Fixed-size windows stay the size they are.
    fn maximize(&mut self, win: WinId) {
        if self.model.get(win).is_some_and(|c| !c.hints.fixed()) {
            self.model.toggle_maximize(win);
        }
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
            let top = if c.decorated { TITLE_H } else { 0 };
            let hints = c.hints;
            if m.contains(ConfigWindow::X) { r.x = e.x.into() }
            if m.contains(ConfigWindow::Y) { r.y = e.y.into() }
            if m.contains(ConfigWindow::WIDTH) { r.w = e.width.into() }
            if m.contains(ConfigWindow::HEIGHT) { r.h = u32::from(e.height) + top }
            let (w, h) = hints.constrain(r.w, r.h.saturating_sub(top));
            (r.w, r.h) = (w, h + top);
            self.model.set_rect(e.window, r);
        }
        self.place(e.window)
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
        } else if e.type_ == self.atoms.WM_CHANGE_STATE && data[0] == 3 {
            self.model.minimize(e.window);
        } else if e.type_ == self.atoms._NET_WM_STATE {
            let asked = &data[1..3];
            let wanted = |now: bool| match data[0] { 0 => false, 1 => true, _ => !now };
            let Some((full, max)) = self.model.get(e.window).map(|c| (c.fullscreen, c.maximized)) else { return Ok(()) };
            if asked.contains(&self.atoms._NET_WM_STATE_FULLSCREEN) {
                self.model.set_fullscreen(e.window, wanted(full));
            }
            let maximize = [self.atoms._NET_WM_STATE_MAXIMIZED_VERT, self.atoms._NET_WM_STATE_MAXIMIZED_HORZ];
            if maximize.iter().any(|a| asked.contains(a)) && wanted(max) != max {
                self.maximize(e.window);
            }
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
            let (ws, full, max, hidden) = (c.workspace, c.fullscreen, c.maximized, c.minimized);
            let show = visible.contains(&id);
            let Some(&frame) = self.frames.get(&id) else { continue };
            if show {
                self.place(id)?;
                if self.mapped.insert(id) {
                    self.conn.map_window(frame)?;
                    self.show_grip(id, true)?;
                }
            } else if self.mapped.remove(&id) {
                self.conn.unmap_window(frame)?;
                self.show_grip(id, false)?;
            }
            self.set32(id, self.atoms.WM_STATE, self.atoms.WM_STATE, &[if show { 1 } else { 3 }, NONE])?;
            self.set32(id, self.atoms._NET_WM_DESKTOP, AtomEnum::CARDINAL, &[ws.into()])?;
            let a = &self.atoms;
            let mut state = Vec::new();
            if full {
                state.push(a._NET_WM_STATE_FULLSCREEN);
            }
            if max {
                state.extend([a._NET_WM_STATE_MAXIMIZED_VERT, a._NET_WM_STATE_MAXIMIZED_HORZ]);
            }
            if hidden {
                state.push(a._NET_WM_STATE_HIDDEN);
            }
            self.set32(id, a._NET_WM_STATE, AtomEnum::ATOM, &state)?;
        }
        // Focus and stacking change only when the focused window does, so that
        // popups and subwindow focus belonging to clients are left alone.
        let now = (focused, focused.and_then(|id| self.model.get(id)).is_some_and(|c| c.fullscreen));
        if self.shown_focus != Some(now) {
            self.restack(focused)?;
            if self.shown_focus.map(|f| f.0) != Some(focused) {
                self.give_focus(focused)?;
            }
            self.shown_focus = Some(now);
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
