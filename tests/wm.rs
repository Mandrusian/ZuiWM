mod common;
use common::*;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;

#[test]
fn mapped_window_listed_and_focused() {
    let s = Session::start();
    let w = s.mapped();
    wait(|| s.cardinals(s.root, "_NET_ACTIVE_WINDOW") == [w]);
    wait(|| s.conn.get_input_focus().unwrap().reply().unwrap().focus == w);
    s.conn.destroy_window(w).unwrap();
    s.conn.flush().unwrap();
    wait(|| !s.managed(w));
}

#[test]
fn destroy_during_map_survives() {
    let mut s = Session::start();
    for _ in 0..200 {
        let w = s.create();
        s.map(w);
        s.conn.destroy_window(w).unwrap();
    }
    let w = s.mapped();
    assert!(s.wm.try_wait().unwrap().is_none());
    wait(|| s.cardinals(s.root, "_NET_CLIENT_LIST") == [w]);
}

#[test]
fn non_utf8_title_survives() {
    let mut s = Session::start();
    let w = s.create();
    s.set_string(w, "_NET_WM_NAME", &[0xff, 0xfe, b'a']);
    s.conn.change_property(PropMode::REPLACE, w, AtomEnum::WM_NORMAL_HINTS, AtomEnum::WM_SIZE_HINTS, 32, 18, &[0xff; 72]).unwrap();
    s.map(w);
    wait(|| s.managed(w));
    s.set_string(w, "_NET_WM_NAME", "x".repeat(100_000).as_bytes());
    s.mapped();
    assert!(s.wm.try_wait().unwrap().is_none());
}

#[test]
fn second_wm_refuses() {
    let _s = Session::start();
    let out = spawn_wm().wait_with_output().unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("another window manager is running"));
}
