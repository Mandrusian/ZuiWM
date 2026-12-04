//! Runs a real zuiwm against $DISPLAY (Xvfb) and talks to it as a client would.
#![allow(dead_code)]
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

pub struct Session {
    pub conn: RustConnection,
    pub root: Window,
    pub wm: Child,
}

pub fn spawn_wm() -> Child {
    spawn_with(std::path::Path::new("/nonexistent"))
}

pub fn spawn_with(config_home: &std::path::Path) -> Child {
    Command::new(env!("CARGO_BIN_EXE_zuiwm")).env("XDG_CONFIG_HOME", config_home).stderr(Stdio::null()).spawn().unwrap()
}

impl Session {
    pub fn start() -> Self {
        Self::start_with(std::path::Path::new("/nonexistent"))
    }
    pub fn start_with(config_home: &std::path::Path) -> Self {
        let (conn, screen) = x11rb::connect(None).expect("tests need an X server; use dev/test.sh");
        let root = conn.setup().roots[screen].root;
        // The X server outlives each test: forget what the previous window manager published,
        // or a stale "ready" mark can point at the new one's reused window id.
        for prop in ["_NET_SUPPORTING_WM_CHECK", "_NET_CLIENT_LIST", "_NET_CURRENT_DESKTOP", "_NET_ACTIVE_WINDOW"] {
            let atom = conn.intern_atom(false, prop.as_bytes()).unwrap().reply().unwrap().atom;
            conn.delete_property(root, atom).unwrap();
        }
        conn.sync().unwrap();
        let s = Session { conn, root, wm: spawn_with(config_home) };
        s.wait_ready();
        s
    }
    /// Ready once _NET_SUPPORTING_WM_CHECK names a live window.
    pub fn wait_ready(&self) {
        wait(|| self.cardinals(self.root, "_NET_SUPPORTING_WM_CHECK").first().is_some_and(|w| self.conn.get_geometry(*w).unwrap().reply().is_ok()));
    }
    pub fn atom(&self, name: &str) -> Atom {
        self.conn.intern_atom(false, name.as_bytes()).unwrap().reply().unwrap().atom
    }
    pub fn cardinals(&self, win: Window, prop: &str) -> Vec<u32> {
        let r = self.conn.get_property(false, win, self.atom(prop), AtomEnum::ANY, 0, 4096).unwrap().reply();
        r.ok().and_then(|r| r.value32().map(|v| v.collect())).unwrap_or_default()
    }
    pub fn create(&self) -> Window {
        let w = self.conn.generate_id().unwrap();
        self.conn.create_window(0, w, self.root, 50, 80, 300, 200, 0, WindowClass::INPUT_OUTPUT, 0, &CreateWindowAux::new()).unwrap();
        w
    }
    pub fn map(&self, w: Window) {
        self.conn.map_window(w).unwrap();
        self.conn.flush().unwrap();
    }
    pub fn mapped(&self) -> Window {
        let w = self.create();
        self.map(w);
        wait(|| self.managed(w));
        w
    }
    pub fn managed(&self, w: Window) -> bool {
        self.cardinals(self.root, "_NET_CLIENT_LIST").contains(&w)
    }
    pub fn set_string(&self, w: Window, prop: &str, value: &[u8]) {
        let utf8 = self.atom("UTF8_STRING");
        self.conn.change_property8(PropMode::REPLACE, w, self.atom(prop), utf8, value).unwrap();
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.wm.kill();
        let _ = self.wm.wait();
    }
}

#[track_caller]
pub fn wait(mut f: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(5);
    while !f() {
        assert!(Instant::now() < end, "timed out");
        std::thread::sleep(Duration::from_millis(10));
    }
}
