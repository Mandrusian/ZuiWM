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
    let dir = std::env::temp_dir().join(format!("zui-flat-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("zuiwm")).unwrap();
    std::fs::write(dir.join("zuiwm/config.toml"), "wallpaper = \"none\"").unwrap();
    let s = Session::start_with(&dir);
    let img = s.conn.get_image(ImageFormat::Z_PIXMAP, s.root, 640, 300, 1, 1, !0).unwrap().reply().unwrap();
    assert_eq!(img.data[..3], [58, 46, 36], "BGR of the dark desktop colour");
}

fn click(s: &Session, button: u8, x: i16, y: i16) {
    use x11rb::protocol::xtest::ConnectionExt as _;
    s.conn.xtest_fake_input(MOTION_NOTIFY_EVENT, 0, 0, s.root, x, y, 0).unwrap();
    s.conn.xtest_fake_input(BUTTON_PRESS_EVENT, button, 0, s.root, 0, 0, 0).unwrap();
    s.conn.xtest_fake_input(BUTTON_RELEASE_EVENT, button, 0, s.root, 0, 0, 0).unwrap();
    s.conn.flush().unwrap();
}

fn settle() {
    std::thread::sleep(std::time::Duration::from_millis(250));
}

/// The app menu is the 360 px wide popup.
fn menu(s: &Session) -> Option<Window> {
    let kids = s.conn.query_tree(s.root).unwrap().reply().unwrap().children;
    kids.into_iter().find(|w| s.conn.get_geometry(*w).unwrap().reply().is_ok_and(|g| g.width == 360) && viewable(s, *w))
}

fn viewable(s: &Session, w: Window) -> bool {
    s.conn.get_window_attributes(w).unwrap().reply().is_ok_and(|a| a.map_state == MapState::VIEWABLE)
}

/// Position in the stacking order, higher is nearer the user.
fn height_of(s: &Session, w: Window) -> usize {
    let kids = s.conn.query_tree(s.root).unwrap().reply().unwrap().children;
    kids.iter().position(|k| *k == w).unwrap()
}

fn set32(s: &Session, w: Window, prop: &str, kind: AtomEnum, data: &[u32]) {
    s.conn.change_property32(PropMode::REPLACE, w, s.atom(prop), kind, data).unwrap();
}

fn geometry(s: &Session, w: Window) -> (i16, i16, u16, u16) {
    let g = s.conn.get_geometry(w).unwrap().reply().unwrap();
    (g.x, g.y, g.width, g.height)
}

#[test]
fn wheel_and_right_click_never_log_out_or_minimize() {
    let mut s = Session::start();
    let w = s.mapped();
    wait(|| frame_of(&s, w) != s.root);
    let frame = frame_of(&s, w);
    // The task button of the only window.
    for button in [3, 4, 5] {
        click(&s, button, 48 + 128 + 8 + 20, 700);
    }
    settle();
    assert!(viewable(&s, frame));
    click(&s, 1, 20, 700);
    wait(|| menu(&s).is_some());
    let g = geometry(&s, menu(&s).unwrap());
    let logout = (g.0 + 40, g.1 + g.3 as i16 - 20);
    for button in [3, 4, 5] {
        click(&s, button, logout.0, logout.1);
    }
    click(&s, 1, logout.0, logout.1);
    settle();
    assert!(s.wm.try_wait().unwrap().is_none(), "one click must only ask for confirmation");
    click(&s, 1, logout.0, logout.1);
    wait(|| s.wm.try_wait().unwrap().is_some());
}

#[test]
fn reused_window_does_not_freeze_the_pointer() {
    let s = Session::start();
    let w = s.mapped();
    wait(|| frame_of(&s, w) != s.root);
    s.conn.unmap_window(w).unwrap();
    s.conn.flush().unwrap();
    wait(|| frame_of(&s, w) == s.root);
    assert_eq!(s.cardinals(w, "WM_STATE").first(), Some(&0));
    assert!(s.cardinals(w, "_NET_WM_DESKTOP").is_empty());
    s.conn.change_window_attributes(w, &ChangeWindowAttributesAux::new().override_redirect(1)).unwrap();
    s.map(w);
    click(&s, 1, 100, 120);
    settle();
    click(&s, 1, 48 + 32 + 16, 700);
    wait(|| s.cardinals(s.root, "_NET_CURRENT_DESKTOP") == [1]);
}

#[test]
fn menu_does_not_open_without_the_keyboard() {
    let s = Session::start();
    let status = s.conn.grab_keyboard(false, s.root, 0u32, GrabMode::ASYNC, GrabMode::ASYNC).unwrap().reply().unwrap().status;
    assert_eq!(status, GrabStatus::SUCCESS);
    click(&s, 1, 20, 700);
    settle();
    assert!(menu(&s).is_none());
}

#[test]
fn new_windows_do_not_cover_the_menu() {
    let s = Session::start();
    click(&s, 1, 20, 700);
    wait(|| menu(&s).is_some());
    let w = s.mapped();
    wait(|| frame_of(&s, w) != s.root);
    settle();
    assert!(height_of(&s, menu(&s).unwrap()) > height_of(&s, frame_of(&s, w)));
}

#[test]
fn dialog_stays_above_its_parent_and_is_centred() {
    let s = Session::start();
    let parent = s.mapped();
    let dialog = s.conn.generate_id().unwrap();
    s.conn.create_window(0, dialog, s.root, 0, 0, 100, 80, 0, WindowClass::INPUT_OUTPUT, 0, &CreateWindowAux::new()).unwrap();
    set32(&s, dialog, "WM_TRANSIENT_FOR", AtomEnum::WINDOW, &[parent]);
    s.map(dialog);
    wait(|| s.managed(dialog) && frame_of(&s, dialog) != s.root);
    let (p, d) = (frame_of(&s, parent), frame_of(&s, dialog));
    let (pg, dg) = (geometry(&s, p), geometry(&s, d));
    assert_eq!(dg.0 + dg.2 as i16 / 2, pg.0 + pg.2 as i16 / 2);
    let msg = ClientMessageEvent::new(32, parent, s.atom("_NET_ACTIVE_WINDOW"), [2, 0, 0, 0, 0]);
    s.conn.send_event(false, s.root, EventMask::SUBSTRUCTURE_REDIRECT, msg).unwrap();
    s.conn.flush().unwrap();
    wait(|| s.cardinals(s.root, "_NET_ACTIVE_WINDOW") == [parent]);
    wait(|| height_of(&s, d) > height_of(&s, p));
}

#[test]
fn take_focus_clients_are_asked_not_forced() {
    use x11rb::protocol::Event;
    let s = Session::start();
    let w = s.create();
    let take = s.atom("WM_TAKE_FOCUS");
    set32(&s, w, "WM_PROTOCOLS", AtomEnum::ATOM, &[take]);
    set32(&s, w, "WM_HINTS", AtomEnum::WM_HINTS, &[1, 0, 0, 0, 0, 0, 0, 0, 0]);
    s.map(w);
    wait(|| matches!(s.conn.poll_for_event().unwrap(), Some(Event::ClientMessage(m)) if m.data.as_data32()[0] == take));
    assert_ne!(s.conn.get_input_focus().unwrap().reply().unwrap().focus, w);
}

#[test]
fn window_asking_for_fullscreen_before_mapping_gets_it() {
    let s = Session::start();
    let w = s.create();
    let full = s.atom("_NET_WM_STATE_FULLSCREEN");
    set32(&s, w, "_NET_WM_STATE", AtomEnum::ATOM, &[full]);
    s.map(w);
    wait(|| s.managed(w) && geometry(&s, w) == (0, 0, 1280, 720));
    assert_eq!(s.cardinals(w, "_NET_WM_STATE"), [full]);
}

#[test]
fn restart_keeps_maximized_and_leaves_tray_icons_alone() {
    let mut s = Session::start();
    let w = s.mapped();
    let (v, h) = (s.atom("_NET_WM_STATE_MAXIMIZED_VERT"), s.atom("_NET_WM_STATE_MAXIMIZED_HORZ"));
    let msg = ClientMessageEvent::new(32, w, s.atom("_NET_WM_STATE"), [1, v, h, 0, 0]);
    s.conn.send_event(false, s.root, EventMask::SUBSTRUCTURE_REDIRECT, msg).unwrap();
    s.conn.flush().unwrap();
    wait(|| geometry(&s, w).2 == 1280);
    let icon = s.create();
    set32(&s, icon, "_XEMBED_INFO", AtomEnum::CARDINAL, &[0, 1]);
    s.conn.change_window_attributes(icon, &ChangeWindowAttributesAux::new().override_redirect(0)).unwrap();
    s.map(icon);
    wait(|| s.managed(icon));
    s.restart();
    wait(|| s.managed(w) && geometry(&s, w).2 == 1280);
    assert!(s.cardinals(w, "_NET_WM_STATE").contains(&v));
    assert!(!s.managed(icon));
}

#[test]
fn size_hints_window_types_and_decoration_requests() {
    let s = Session::start();
    // Fixed size 300x200 survives a maximize request.
    let fixed = s.create();
    let mut hints = [0u32; 18];
    (hints[0], hints[5], hints[6], hints[7], hints[8]) = (16 | 32, 300, 200, 300, 200);
    set32(&s, fixed, "WM_NORMAL_HINTS", AtomEnum::WM_SIZE_HINTS, &hints);
    s.map(fixed);
    wait(|| s.managed(fixed));
    s.conn.configure_window(fixed, &ConfigureWindowAux::new().width(900)).unwrap();
    s.conn.flush().unwrap();
    settle();
    assert_eq!(geometry(&s, fixed).2, 300);
    // A dock is shown but not managed.
    let dock = s.create();
    let kind = s.atom("_NET_WM_WINDOW_TYPE_DOCK");
    set32(&s, dock, "_NET_WM_WINDOW_TYPE", AtomEnum::ATOM, &[kind]);
    s.map(dock);
    wait(|| viewable(&s, dock));
    assert!(!s.managed(dock));
    // No decorations when the client draws its own.
    let bare = s.create();
    set32(&s, bare, "_MOTIF_WM_HINTS", AtomEnum::CARDINAL, &[2, 0, 0, 0, 0]);
    s.map(bare);
    wait(|| s.managed(bare) && frame_of(&s, bare) != s.root);
    assert_eq!(geometry(&s, bare).1, 0);
    // Its own minimize button works.
    let msg = ClientMessageEvent::new(32, bare, s.atom("WM_CHANGE_STATE"), [3, 0, 0, 0, 0]);
    s.conn.send_event(false, s.root, EventMask::SUBSTRUCTURE_REDIRECT, msg).unwrap();
    s.conn.flush().unwrap();
    wait(|| !viewable(&s, frame_of(&s, bare)));
}

#[test]
fn one_clients_resize_does_not_poke_the_others() {
    use x11rb::protocol::Event;
    let s = Session::start();
    let (a, b) = (s.mapped(), s.mapped());
    s.conn.change_window_attributes(a, &ChangeWindowAttributesAux::new().event_mask(EventMask::STRUCTURE_NOTIFY)).unwrap();
    settle();
    while s.conn.poll_for_event().unwrap().is_some() {}
    s.conn.configure_window(b, &ConfigureWindowAux::new().width(400)).unwrap();
    s.conn.flush().unwrap();
    wait(|| geometry(&s, b).2 == 400);
    settle();
    while let Some(e) = s.conn.poll_for_event().unwrap() {
        assert!(!matches!(e, Event::ConfigureNotify(_)), "{e:?}");
    }
}

#[test]
fn desktop_pointer_is_an_arrow_not_the_big_x() {
    use x11rb::protocol::xfixes::ConnectionExt as _;
    let s = Session::start();
    s.conn.xfixes_query_version(5, 0).unwrap().reply().unwrap();
    click(&s, 2, 640, 300);
    settle();
    let c = s.conn.xfixes_get_cursor_image().unwrap().reply().unwrap();
    assert!(c.xhot <= 4 && c.yhot <= 4, "hot spot {},{}", c.xhot, c.yhot);
}

#[test]
fn dragging_just_outside_the_right_edge_resizes() {
    use x11rb::protocol::xtest::ConnectionExt as _;
    let s = Session::start();
    let w = s.mapped();
    wait(|| frame_of(&s, w) != s.root);
    let f = geometry(&s, frame_of(&s, w));
    let (x, y) = (f.0 + f.2 as i16 + 3, f.1 + 100);
    for (kind, detail, x, y) in [(MOTION_NOTIFY_EVENT, 0, x, y), (BUTTON_PRESS_EVENT, 1, 0, 0), (MOTION_NOTIFY_EVENT, 0, x + 80, y), (BUTTON_RELEASE_EVENT, 1, 0, 0)] {
        s.conn.xtest_fake_input(kind, detail, 0, s.root, x, y, 0).unwrap();
    }
    s.conn.flush().unwrap();
    wait(|| geometry(&s, w).2 == f.2 + 80);
}
