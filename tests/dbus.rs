//! End to end against a real session bus.
#![cfg(target_os = "linux")]
use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};
use zbus::blocking::{connection::Builder, fdo::DBusProxy, Connection};
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};
use zuiwm::tray::{sni, BusCmd, BusMsg, BusTx};

const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const NOTIFY: &str = "org.freedesktop.Notifications";

struct Item {
    menu: &'static str,
    calls: Sender<String>,
}

#[zbus::interface(name = "org.kde.StatusNotifierItem")]
impl Item {
    #[zbus(property)]
    fn menu(&self) -> OwnedObjectPath {
        OwnedObjectPath::try_from(self.menu).unwrap()
    }
    #[zbus(property)]
    fn icon_pixmap(&self) -> Vec<(i32, i32, Vec<u8>)> {
        vec![(2, 2, [255, 0, 255, 0].repeat(4))]
    }
    fn activate(&self, x: i32, y: i32) {
        let _ = self.calls.send(format!("activate {x} {y}"));
    }
    fn context_menu(&self, x: i32, y: i32) {
        let _ = self.calls.send(format!("context {x} {y}"));
    }
}

struct Menu(Sender<String>);

type Layout = (i32, HashMap<String, OwnedValue>, Vec<OwnedValue>);

fn child(id: i32, props: &[(&str, Value<'static>)]) -> OwnedValue {
    let props: HashMap<String, Value<'static>> = props.iter().map(|(k, v)| (k.to_string(), v.try_clone().unwrap())).collect();
    Value::new((id, props, Vec::<Value<'static>>::new())).try_into().unwrap()
}

#[zbus::interface(name = "com.canonical.dbusmenu")]
impl Menu {
    fn get_layout(&self, _parent: i32, _depth: i32, _names: Vec<String>) -> (u32, Layout) {
        let children = vec![
            child(1, &[("label", "_Open".into())]),
            child(2, &[("type", "separator".into())]),
            child(3, &[("label", "Hidden".into()), ("visible", false.into())]),
            child(4, &[("label", "Greyed".into()), ("enabled", false.into())]),
            child(5, &[("label", "Quit".into())]),
        ];
        (1, (0, HashMap::new(), children))
    }
    fn event(&self, id: i32, kind: &str, _data: OwnedValue, _time: u32) {
        let _ = self.0.send(format!("{kind} {id}"));
    }
}

fn owned(conn: &Connection, name: &str) -> bool {
    DBusProxy::new(conn).unwrap().name_has_owner(name.try_into().unwrap()).unwrap()
}

#[track_caller]
fn until(mut f: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(5);
    while !f() {
        assert!(Instant::now() < end, "timed out");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[track_caller]
fn next<T>(rx: &Receiver<T>) -> T {
    rx.recv_timeout(Duration::from_secs(5)).expect("no message")
}

fn start() -> (Sender<BusCmd>, Receiver<BusMsg>, Connection) {
    let client = Connection::session().expect("needs a session bus; use dev/test.sh");
    until(|| !owned(&client, WATCHER) && !owned(&client, NOTIFY));
    let (tx, rx) = channel();
    let cmds = sni::spawn(BusTx::new(tx, || {})).unwrap();
    (cmds, rx, client)
}

fn item(menu: &'static str) -> (Connection, Receiver<String>) {
    let (calls, seen) = channel();
    let conn = Builder::session()
        .unwrap()
        .serve_at("/StatusNotifierItem", Item { menu, calls: calls.clone() })
        .unwrap()
        .serve_at("/Menu", Menu(calls))
        .unwrap()
        .build()
        .unwrap();
    conn.call_method(Some(WATCHER), "/StatusNotifierWatcher", Some(WATCHER), "RegisterStatusNotifierItem", &("/StatusNotifierItem",)).unwrap();
    (conn, seen)
}

#[test]
fn sni_menu_items_listed() {
    let (cmds, rx, _client) = start();
    let (conn, seen) = item("/Menu");
    let id = match next(&rx) {
        BusMsg::TrayAdd { id, icon } => {
            let icon = icon.expect("icon from pixmap");
            assert_eq!((icon.width(), icon.pixel(10, 10).unwrap().green()), (20, 255));
            id
        }
        _ => panic!("expected TrayAdd"),
    };
    cmds.send(BusCmd::ContextMenu { id: id.clone(), x: 1, y: 2 }).unwrap();
    match next(&rx) {
        BusMsg::TrayMenu { items, .. } => assert_eq!(items, [(1, "Open".to_string()), (5, "Quit".to_string())]),
        _ => panic!("expected TrayMenu"),
    }
    cmds.send(BusCmd::MenuClick { id: id.clone(), item: 5 }).unwrap();
    assert_eq!(next(&seen), "clicked 5");
    cmds.send(BusCmd::Activate { id: id.clone(), x: 3, y: 4 }).unwrap();
    assert_eq!(next(&seen), "activate 3 4");
    conn.close().unwrap();
    assert!(matches!(next(&rx), BusMsg::TrayRemove(gone) if gone == id));
}

#[test]
fn item_without_menu_gets_context_menu_call() {
    let (cmds, rx, _client) = start();
    let (_conn, seen) = item("/");
    let BusMsg::TrayAdd { id, .. } = next(&rx) else { panic!("expected TrayAdd") };
    cmds.send(BusCmd::ContextMenu { id, x: 7, y: 8 }).unwrap();
    assert_eq!(next(&seen), "context 7 8");
}

#[test]
fn notify_arrives_as_bus_msg() {
    let (_cmds, rx, client) = start();
    until(|| owned(&client, NOTIFY));
    let hints = HashMap::<&str, Value>::new();
    let body = ("app", 0u32, "", "Hello", "<b>World</b>", Vec::<&str>::new(), hints, -1i32);
    let id: u32 = client.call_method(Some(NOTIFY), "/org/freedesktop/Notifications", Some(NOTIFY), "Notify", &body).unwrap().body().deserialize().unwrap();
    let BusMsg::Notify(n) = next(&rx) else { panic!("expected Notify") };
    assert_eq!((n.id, n.summary.as_str(), n.body.as_str(), n.timeout_ms), (id, "Hello", "World", 5000));
    client.call_method(Some(NOTIFY), "/org/freedesktop/Notifications", Some(NOTIFY), "CloseNotification", &(id,)).unwrap();
    assert!(matches!(next(&rx), BusMsg::CloseNote(c) if c == id));
}
