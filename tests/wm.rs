mod common;
use common::*;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;
use x11rb::wrapper::ConnectionExt as _;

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
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_zuiwm")).output().unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("another window manager is running"));
}

fn frame_of(s: &Session, w: Window) -> Window {
    s.conn.query_tree(w).unwrap().reply().unwrap().parent
}

#[test]
fn framed_window_has_32px_titlebar() {
    let s = Session::start();
    let w = s.mapped();
    wait(|| frame_of(&s, w) != s.root);
    let f = s.conn.get_geometry(frame_of(&s, w)).unwrap().reply().unwrap();
    let c = s.conn.get_geometry(w).unwrap().reply().unwrap();
    assert_eq!((c.x, c.y, c.width, c.height), (0, 32, 300, 200));
    assert_eq!((f.width, f.height), (300, 232));
}

#[test]
fn close_button_sends_delete() {
    use x11rb::protocol::xtest::ConnectionExt as _;
    use x11rb::protocol::Event;
    let s = Session::start();
    let w = s.create();
    let (protocols, delete) = (s.atom("WM_PROTOCOLS"), s.atom("WM_DELETE_WINDOW"));
    s.conn.change_property32(PropMode::REPLACE, w, protocols, AtomEnum::ATOM, &[delete]).unwrap();
    s.map(w);
    wait(|| s.managed(w) && frame_of(&s, w) != s.root);
    let f = s.conn.get_geometry(frame_of(&s, w)).unwrap().reply().unwrap();
    let (x, y) = (f.x + f.width as i16 - 16, f.y + 16);
    s.conn.xtest_fake_input(MOTION_NOTIFY_EVENT, 0, 0, s.root, x, y, 0).unwrap();
    s.conn.xtest_fake_input(BUTTON_PRESS_EVENT, 1, 0, s.root, 0, 0, 0).unwrap();
    s.conn.xtest_fake_input(BUTTON_RELEASE_EVENT, 1, 0, s.root, 0, 0, 0).unwrap();
    s.conn.flush().unwrap();
    wait(|| matches!(s.conn.poll_for_event().unwrap(), Some(Event::ClientMessage(m)) if m.data.as_data32()[0] == delete));
}

#[test]
fn dragging_titlebar_moves_window_and_withdraw_releases_it() {
    use x11rb::protocol::xtest::ConnectionExt as _;
    let s = Session::start();
    let w = s.mapped();
    wait(|| frame_of(&s, w) != s.root);
    let frame = frame_of(&s, w);
    let f = s.conn.get_geometry(frame).unwrap().reply().unwrap();
    let fake = |kind, detail, x, y| { s.conn.xtest_fake_input(kind, detail, 0, s.root, x, y, 0).unwrap(); };
    fake(MOTION_NOTIFY_EVENT, 0, f.x + 20, f.y + 10);
    fake(BUTTON_PRESS_EVENT, 1, 0, 0);
    fake(MOTION_NOTIFY_EVENT, 0, f.x + 120, f.y + 60);
    fake(BUTTON_RELEASE_EVENT, 1, 0, 0);
    s.conn.flush().unwrap();
    wait(|| { let g = s.conn.get_geometry(frame).unwrap().reply().unwrap(); (g.x, g.y) == (f.x + 100, f.y + 50) });
    s.conn.unmap_window(w).unwrap();
    s.conn.flush().unwrap();
    wait(|| !s.managed(w) && frame_of(&s, w) == s.root);
}

fn keycode(s: &Session, sym: u32) -> u8 {
    let min = s.conn.setup().min_keycode;
    let m = s.conn.get_keyboard_mapping(min, s.conn.setup().max_keycode - min + 1).unwrap().reply().unwrap();
    let i = m.keysyms.chunks(m.keysyms_per_keycode as usize).position(|k| k[0] == sym).unwrap();
    min + i as u8
}

#[test]
fn grabs_work_with_numlock_on() {
    use x11rb::protocol::xtest::ConnectionExt as _;
    let s = Session::start();
    let key = |kind, sym| { s.conn.xtest_fake_input(kind, keycode(&s, sym), 0, s.root, 0, 0, 0).unwrap(); };
    let (num, sup, two) = (0xff7f, 0xffeb, 0x32);
    key(KEY_PRESS_EVENT, num);
    key(KEY_RELEASE_EVENT, num);
    key(KEY_PRESS_EVENT, sup);
    key(KEY_PRESS_EVENT, two);
    key(KEY_RELEASE_EVENT, two);
    key(KEY_RELEASE_EVENT, sup);
    s.conn.flush().unwrap();
    wait(|| s.cardinals(s.root, "_NET_CURRENT_DESKTOP") == [1]);
    key(KEY_PRESS_EVENT, num);
    key(KEY_RELEASE_EVENT, num);
    s.conn.flush().unwrap();
}

#[test]
fn panel_workspace_button_switches() {
    use x11rb::protocol::xtest::ConnectionExt as _;
    let s = Session::start();
    // Second workspace button: after the 48 px menu button and one 32 px button, panel 40 px at the bottom.
    s.conn.xtest_fake_input(MOTION_NOTIFY_EVENT, 0, 0, s.root, 48 + 32 + 16, 700, 0).unwrap();
    s.conn.xtest_fake_input(BUTTON_PRESS_EVENT, 1, 0, s.root, 0, 0, 0).unwrap();
    s.conn.xtest_fake_input(BUTTON_RELEASE_EVENT, 1, 0, s.root, 0, 0, 0).unwrap();
    s.conn.flush().unwrap();
    wait(|| s.cardinals(s.root, "_NET_CURRENT_DESKTOP") == [1]);
}

#[test]
fn failed_launch_keeps_wm_running() {
    use x11rb::protocol::xtest::ConnectionExt as _;
    let dir = std::env::temp_dir().join(format!("zui-home-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("zuiwm")).unwrap();
    std::fs::write(dir.join("zuiwm/config.toml"), "terminal = \"/nonexistent/term\"").unwrap();
    let mut s = Session::start_with(&dir);
    for (kind, sym) in [(KEY_PRESS_EVENT, 0xffeb), (KEY_PRESS_EVENT, 0xff0d), (KEY_RELEASE_EVENT, 0xff0d), (KEY_RELEASE_EVENT, 0xffeb)] {
        s.conn.xtest_fake_input(kind, keycode(&s, sym), 0, s.root, 0, 0, 0).unwrap();
    }
    s.mapped();
    assert!(s.wm.try_wait().unwrap().is_none());
}

fn dock(s: &Session) -> Window {
    let selection = s.atom("_NET_SYSTEM_TRAY_S0");
    let owner = s.conn.get_selection_owner(selection).unwrap().reply().unwrap().owner;
    assert_ne!(owner, 0, "no tray");
    let icon = s.create();
    let msg = ClientMessageEvent::new(32, owner, s.atom("_NET_SYSTEM_TRAY_OPCODE"), [0, 0, icon, 0, 0]);
    s.conn.send_event(false, owner, EventMask::NO_EVENT, msg).unwrap();
    s.conn.flush().unwrap();
    wait(|| frame_of(s, icon) != s.root && s.conn.get_window_attributes(icon).unwrap().reply().unwrap().map_state == MapState::VIEWABLE && s.conn.get_geometry(icon).unwrap().reply().unwrap().x > 1000);
    icon
}

#[test]
fn xembed_icon_docked() {
    let s = Session::start();
    let icon = dock(&s);
    let panel = s.conn.get_geometry(frame_of(&s, icon)).unwrap().reply().unwrap();
    assert_eq!((panel.y, panel.height), (680, 40));
    assert_eq!(s.conn.get_geometry(icon).unwrap().reply().unwrap().width, 20);
}

#[test]
fn dead_tray_client_removed() {
    let s = Session::start();
    let (a, b) = (dock(&s), dock(&s));
    let x = |w| s.conn.get_geometry(w).unwrap().reply().unwrap().x;
    let first = x(a);
    assert_eq!(x(b), first + 28);
    s.conn.destroy_window(a).unwrap();
    s.conn.flush().unwrap();
    // The tray hugs the clock, so the survivor stays on the right and the gap closes.
    wait(|| x(b) == first + 28);
    let c = dock(&s);
    wait(|| (x(b), x(c)) == (first, first + 28));
}

#[test]
fn no_session_bus_still_starts() {
    let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_zuiwm"));
    cmd.env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent").env("XDG_CONFIG_HOME", "/nonexistent");
    let s = Session::start_command(cmd);
    s.mapped();
}

#[test]
fn restart_readopts_windows_on_same_workspace() {
    let mut s = Session::start();
    let (here, there) = (s.mapped(), s.mapped());
    let msg = ClientMessageEvent::new(32, there, s.atom("_NET_WM_DESKTOP"), [2, 0, 0, 0, 0]);
    s.conn.send_event(false, s.root, EventMask::SUBSTRUCTURE_REDIRECT, msg).unwrap();
    s.conn.flush().unwrap();
    wait(|| s.cardinals(there, "_NET_WM_DESKTOP") == [2]);
    let before = s.conn.translate_coordinates(here, s.root, 0, 0).unwrap().reply().unwrap();
    s.restart();
    wait(|| s.managed(here) && s.managed(there));
    assert_eq!(s.cardinals(there, "_NET_WM_DESKTOP"), [2]);
    assert_eq!(s.cardinals(here, "_NET_WM_DESKTOP"), [0]);
    wait(|| frame_of(&s, here) != s.root);
    let after = s.conn.translate_coordinates(here, s.root, 0, 0).unwrap().reply().unwrap();
    assert_eq!((after.dst_x, after.dst_y), (before.dst_x, before.dst_y));
}

/// Override-redirect windows currently on screen, other than the panel, as (x, y, width).
fn popups(s: &Session) -> Vec<(i16, i16, u16)> {
    let kids = s.conn.query_tree(s.root).unwrap().reply().unwrap().children;
    kids.into_iter()
        .filter_map(|w| {
            let a = s.conn.get_window_attributes(w).unwrap().reply().ok()?;
            let g = s.conn.get_geometry(w).unwrap().reply().ok()?;
            (a.override_redirect && a.map_state == MapState::VIEWABLE && g.height != 40).then_some((g.x, g.y, g.width))
        })
        .collect()
}

#[test]
fn broken_config_shows_popup() {
    let dir = std::env::temp_dir().join(format!("zui-broken-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("zuiwm")).unwrap();
    std::fs::write(dir.join("zuiwm/config.toml"), "workspaces = [").unwrap();
    let s = Session::start_with(&dir);
    wait(|| popups(&s) == [(1280 - 320 - 8, 8, 320)]);
}

#[test]
fn desktop_has_a_themed_background() {
    let s = Session::start();
    let img = s.conn.get_image(ImageFormat::Z_PIXMAP, s.root, 640, 300, 1, 1, !0).unwrap().reply().unwrap();
    assert_eq!(img.data[..3], [58, 46, 36], "BGR of the dark desktop colour");
}
