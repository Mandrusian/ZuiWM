//! StatusNotifierItem tray and notification service.
//!
//! One connection, served by zbus; calls out to items happen on one worker
//! thread so that no incoming call ever waits on another client.
use super::{BusCmd, BusMsg, BusTx};
use crate::ui::icon;
use resvg::tiny_skia::{FilterQuality, Pixmap, PixmapPaint, PremultipliedColorU8, Transform};
use std::collections::{HashMap, HashSet};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{mpsc, Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use zbus::blocking::{connection::Builder, fdo::DBusProxy, Connection, MessageIterator};
use zbus::fdo::RequestNameFlags;
use zbus::message::{Header, Type};
use zbus::names::BusName;
use zbus::zvariant::{DynamicType, ObjectPath, OwnedValue, Value};
use zbus::{MatchRule, Message};

const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &str = "/StatusNotifierWatcher";
const ITEM: &str = "org.kde.StatusNotifierItem";
const ITEM_PATH: &str = "/StatusNotifierItem";
const MENU: &str = "com.canonical.dbusmenu";
const ICON_SIZE: u32 = 20;
const PIXMAP_MAX: i32 = 512;
const REPLY_MAX: usize = 4 << 20;
const ITEMS_MAX: usize = 64;
const ID_MAX: usize = 512;
const MENU_MAX: usize = 32;
const LABEL_MAX: usize = 64;
const TIMEOUT: Duration = Duration::from_secs(2);

enum Event {
    Register { bus: String, path: String },
    Host,
    Lost(String),
    Changed { sender: String, path: String },
    Cmd(BusCmd),
    Quit,
}

type Registered = Arc<Mutex<Vec<String>>>;
type Pending = Arc<Mutex<HashSet<(String, String)>>>;
/// A dbusmenu node, (ia{sv}av).
type Layout = (i32, HashMap<String, OwnedValue>, Vec<OwnedValue>);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

struct Watcher {
    events: mpsc::Sender<Event>,
    registered: Registered,
}

#[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
impl Watcher {
    fn register_status_notifier_item(&self, service: &str, #[zbus(header)] header: Header<'_>) -> zbus::fdo::Result<()> {
        // Ayatana passes an object path on its own connection; KDE passes a bus name.
        let (bus, path) = if service.starts_with('/') {
            (header.sender().map(|s| s.to_string()).unwrap_or_default(), service)
        } else {
            (service.to_string(), ITEM_PATH)
        };
        if bus.len() + path.len() > ID_MAX || BusName::try_from(bus.as_str()).is_err() || ObjectPath::try_from(path).is_err() {
            return Err(zbus::fdo::Error::InvalidArgs("not a status notifier item".into()));
        }
        let _ = self.events.send(Event::Register { bus, path: path.to_string() });
        Ok(())
    }

    fn register_status_notifier_host(&self, _service: &str) {
        let _ = self.events.send(Event::Host);
    }

    #[zbus(property(emits_changed_signal = "false"))]
    fn registered_status_notifier_items(&self) -> Vec<String> {
        lock(&self.registered).clone()
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn is_status_notifier_host_registered(&self) -> bool {
        true
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn protocol_version(&self) -> i32 {
        0
    }
}

struct Item {
    bus: String,
    /// Unique name behind `bus`, which is what signals come from.
    owner: String,
    path: String,
    menu: Option<String>,
}

struct Worker {
    conn: Connection,
    tx: BusTx,
    items: HashMap<String, Item>,
    registered: Registered,
    pending: Pending,
}

impl Worker {
    fn call<B: serde::Serialize + DynamicType>(&self, item: &Item, path: &str, iface: &str, method: &str, body: &B) -> zbus::Result<Message> {
        self.conn.call_method(Some(item.bus.as_str()), path, Some(iface), method, body)
    }

    fn emit<B: serde::Serialize + DynamicType>(&self, signal: &str, body: &B) {
        if let Err(e) = self.conn.emit_signal(None::<&str>, WATCHER_PATH, WATCHER, signal, body) {
            eprintln!("zuiwm: tray: {e}");
        }
    }

    /// Reads the item's properties: its icon, and its menu path as a side effect.
    fn read(&self, item: &mut Item) -> Option<Pixmap> {
        let reply = self.call(item, &item.path, "org.freedesktop.DBus.Properties", "GetAll", &(ITEM,)).ok()?;
        if reply.data().len() > REPLY_MAX {
            return None;
        }
        let props: HashMap<String, OwnedValue> = reply.body().deserialize().ok()?;
        item.menu = match props.get("Menu").map(|v| inner(v)) {
            Some(Value::ObjectPath(p)) if p.as_str() != "/" && p.as_str() != "/NO_DBUSMENU" => Some(p.to_string()),
            _ => None,
        };
        props.get("IconPixmap").and_then(|v| from_argb(&pixmaps(v))).or_else(|| match props.get("IconName").map(|v| inner(v)) {
            Some(Value::Str(name)) => icon::load(name.as_str(), ICON_SIZE),
            _ => None,
        })
    }

    fn owner(&self, bus: &str) -> Option<String> {
        let name = BusName::try_from(bus).ok()?;
        Some(DBusProxy::new(&self.conn).ok()?.get_name_owner(name).ok()?.to_string())
    }

    fn register(&mut self, bus: String, path: String) {
        let id = format!("{bus}{path}");
        if self.items.len() >= ITEMS_MAX && !self.items.contains_key(&id) {
            return;
        }
        // Gone already: its NameOwnerChanged may have been handled before this.
        let Some(owner) = self.owner(&bus) else { return };
        let mut item = Item { bus, owner, path, menu: None };
        let icon = self.read(&mut item);
        let new = self.items.insert(id.clone(), item).is_none();
        if new {
            lock(&self.registered).push(id.clone());
            self.emit("StatusNotifierItemRegistered", &(id.as_str(),));
        }
        self.tx.send(BusMsg::TrayAdd { id, icon });
    }

    fn lost(&mut self, name: &str) {
        let gone: Vec<String> = self.items.iter().filter(|(_, i)| i.bus == name).map(|(id, _)| id.clone()).collect();
        for id in gone {
            self.items.remove(&id);
            lock(&self.registered).retain(|r| *r != id);
            self.emit("StatusNotifierItemUnregistered", &(id.as_str(),));
            self.tx.send(BusMsg::TrayRemove(id));
        }
    }

    fn changed(&mut self, sender: &str, path: &str) {
        let ids: Vec<String> = self.items.iter().filter(|(_, i)| i.owner == sender && i.path == path).map(|(id, _)| id.clone()).collect();
        for id in ids {
            let Some(mut item) = self.items.remove(&id) else { continue };
            let icon = self.read(&mut item);
            self.items.insert(id.clone(), item);
            self.tx.send(BusMsg::TrayAdd { id, icon });
        }
    }

    fn menu(&self, item: &Item, path: &str) -> Option<Vec<(i32, String)>> {
        // Optional in practice: many items do not implement it.
        let _ = self.call(item, path, MENU, "AboutToShow", &(0i32,));
        let reply = self.call(item, path, MENU, "GetLayout", &(0i32, 1i32, ["label", "enabled", "visible", "type"].as_slice())).ok()?;
        if reply.data().len() > REPLY_MAX {
            return None;
        }
        let (_, (_, _, children)): (u32, Layout) = reply.body().deserialize().ok()?;
        Some(children.iter().filter_map(|c| entry(c)).take(MENU_MAX).collect())
    }

    fn command(&self, cmd: BusCmd) {
        let (id, result) = match cmd {
            BusCmd::Activate { id, x, y } => {
                let Some(item) = self.items.get(&id) else { return };
                let r = self.call(item, &item.path, ITEM, "Activate", &(x, y));
                (id, r)
            }
            BusCmd::ContextMenu { id, x, y } => {
                let Some(item) = self.items.get(&id) else { return };
                if let Some(entries) = item.menu.as_deref().and_then(|p| self.menu(item, p)).filter(|e| !e.is_empty()) {
                    self.tx.send(BusMsg::TrayMenu { id, items: entries });
                    return;
                }
                let r = self.call(item, &item.path, ITEM, "ContextMenu", &(x, y));
                (id, r)
            }
            BusCmd::MenuClick { id, item: entry } => {
                let Some(item) = self.items.get(&id) else { return };
                let Some(menu) = item.menu.as_deref() else { return };
                let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as u32).unwrap_or(0);
                let r = self.call(item, menu, MENU, "Event", &(entry, "clicked", Value::from(0i32), now));
                (id, r)
            }
        };
        if let Err(e) = result {
            eprintln!("zuiwm: tray: {id}: {e}");
        }
    }

    fn handle(&mut self, event: Event) {
        match event {
            Event::Register { bus, path } => self.register(bus, path),
            Event::Host => self.emit("StatusNotifierHostRegistered", &()),
            Event::Lost(name) => self.lost(&name),
            Event::Changed { sender, path } => {
                lock(&self.pending).remove(&(sender.clone(), path.clone()));
                self.changed(&sender, &path);
            }
            Event::Cmd(cmd) => self.command(cmd),
            Event::Quit => {}
        }
    }
}

fn inner<'a, 'v>(mut v: &'a Value<'v>) -> &'a Value<'v> {
    while let Value::Value(b) = v {
        v = b;
    }
    v
}

/// IconPixmap is a(iiay).
fn pixmaps(v: &Value<'_>) -> Vec<(i32, i32, Vec<u8>)> {
    let Value::Array(all) = inner(v) else { return Vec::new() };
    all.iter()
        .take(16)
        .filter_map(|e| {
            let Value::Structure(s) = e else { return None };
            let [Value::I32(w), Value::I32(h), Value::Array(data)] = s.fields() else { return None };
            let bytes = data.iter().map(|b| if let Value::U8(b) = b { Some(*b) } else { None }).collect::<Option<Vec<u8>>>()?;
            Some((*w, *h, bytes))
        })
        .collect()
}

/// The best of the offered ARGB32 (network order) images, at icon size.
fn from_argb(all: &[(i32, i32, Vec<u8>)]) -> Option<Pixmap> {
    let valid = all.iter().filter(|(w, h, d)| {
        (1..=PIXMAP_MAX).contains(w) && (1..=PIXMAP_MAX).contains(h) && d.len() == *w as usize * *h as usize * 4
    });
    // Smallest that is big enough, else the biggest.
    let (w, h, data) = valid.min_by_key(|(w, h, _)| {
        let side = (*w).max(*h);
        if side >= ICON_SIZE as i32 { (0, side) } else { (1, -side) }
    })?;
    let mut src = Pixmap::new(*w as u32, *h as u32)?;
    for (out, p) in src.pixels_mut().iter_mut().zip(data.chunks_exact(4)) {
        let mul = |c: u8| (u16::from(c) * u16::from(p[0]) / 255) as u8;
        *out = PremultipliedColorU8::from_rgba(mul(p[1]), mul(p[2]), mul(p[3]), p[0])?;
    }
    let mut out = Pixmap::new(ICON_SIZE, ICON_SIZE)?;
    let s = ICON_SIZE as f32 / src.width().max(src.height()) as f32;
    let paint = PixmapPaint { quality: FilterQuality::Bilinear, ..PixmapPaint::default() };
    out.draw_pixmap(0, 0, src.as_ref(), &paint, Transform::from_scale(s, s), None);
    Some(out)
}

/// One dbusmenu child, (ia{sv}av), if it is something that can be clicked.
fn entry(v: &Value<'_>) -> Option<(i32, String)> {
    let Value::Structure(s) = inner(v) else { return None };
    let [Value::I32(id), Value::Dict(props), _] = s.fields() else { return None };
    let mut text = None;
    for (key, value) in props.iter() {
        let Value::Str(key) = inner(key) else { continue };
        match (key.as_str(), inner(value)) {
            ("visible" | "enabled", Value::Bool(false)) => return None,
            ("type", Value::Str(t)) if t.as_str() == "separator" => return None,
            ("label", Value::Str(l)) => text = Some(label(l.as_str())),
            _ => {}
        }
    }
    text.filter(|t| !t.is_empty()).map(|t| (*id, t))
}

/// Drops `_` mnemonic markers (`__` is a literal underscore) and caps the length.
fn label(raw: &str) -> String {
    let mut chars = raw.chars();
    std::iter::from_fn(|| match chars.next()? {
        '_' => chars.next(),
        c => Some(c),
    })
    .map(|c| if c.is_control() { ' ' } else { c })
    .take(LABEL_MAX)
    .collect()
}

fn signals(conn: &Connection, rule: MatchRule<'static>, mut f: impl FnMut(Message) -> bool + Send + 'static) -> zbus::Result<()> {
    let messages = MessageIterator::for_match_rule(rule, conn, None)?;
    std::thread::Builder::new().name("zui-bus-signal".into()).spawn(move || {
        for message in messages.map_while(Result::ok) {
            if !f(message) {
                break;
            }
        }
    })?;
    Ok(())
}

fn watch(conn: &Connection, events: &mpsc::Sender<Event>, pending: &Pending) -> zbus::Result<()> {
    let lost = events.clone();
    let rule = MatchRule::builder()
        .msg_type(Type::Signal)
        .sender("org.freedesktop.DBus")?
        .interface("org.freedesktop.DBus")?
        .member("NameOwnerChanged")?
        .build();
    signals(conn, rule, move |m| match m.body().deserialize::<(String, String, String)>() {
        Ok((name, _, new)) if new.is_empty() => lost.send(Event::Lost(name)).is_ok(),
        _ => true,
    })?;
    let changed = events.clone();
    let pending = pending.clone();
    let rule = MatchRule::builder().msg_type(Type::Signal).interface(ITEM)?.build();
    signals(conn, rule, move |m| {
        let header = m.header();
        let (Some(sender), Some(path), Some(member)) = (header.sender(), header.path(), header.member()) else { return true };
        if !matches!(member.as_str(), "NewIcon" | "NewStatus") {
            return true;
        }
        // One refresh in the queue per item, however fast it signals.
        let key = (sender.to_string(), path.to_string());
        if !lock(&pending).insert(key.clone()) {
            return true;
        }
        changed.send(Event::Changed { sender: key.0, path: key.1 }).is_ok()
    })
}

fn connect(tx: BusTx, events: &mpsc::Sender<Event>) -> zbus::Result<Worker> {
    let conn = Builder::session()?.method_timeout(TIMEOUT).build()?;
    let registered = Registered::default();
    let pending = Pending::default();
    // Whatever fails here, the other services still work.
    if let Err(e) = crate::notify::serve(&conn, tx.clone()) {
        eprintln!("zuiwm: notifications unavailable: {e}");
    }
    let tray = || -> zbus::Result<()> {
        watch(&conn, events, &pending)?;
        conn.object_server().at(WATCHER_PATH, Watcher { events: events.clone(), registered: registered.clone() })?;
        conn.request_name_with_flags(WATCHER, RequestNameFlags::DoNotQueue.into())?;
        let host = format!("org.kde.StatusNotifierHost-{}", std::process::id());
        conn.request_name_with_flags(host.as_str(), RequestNameFlags::DoNotQueue.into())?;
        Ok(())
    };
    if let Err(e) = tray() {
        eprintln!("zuiwm: status notifier tray unavailable: {e}");
    }
    Ok(Worker { conn, tx, items: HashMap::new(), registered, pending })
}

/// Starts the D-Bus services. `None` (logged) without a session bus.
/// Dropping the returned sender shuts them down.
pub fn spawn(tx: BusTx) -> Option<mpsc::Sender<BusCmd>> {
    let (events, queue) = mpsc::channel();
    let mut worker = match connect(tx, &events) {
        Ok(w) => w,
        Err(e) => {
            eprintln!("zuiwm: no session bus: {e}");
            return None;
        }
    };
    let (commands, incoming) = mpsc::channel();
    let forward = events;
    let started = std::thread::Builder::new()
        .name("zui-bus-cmd".into())
        .spawn(move || {
            for cmd in incoming {
                if forward.send(Event::Cmd(cmd)).is_err() {
                    return;
                }
            }
            let _ = forward.send(Event::Quit);
        })
        .and_then(|_| {
            std::thread::Builder::new().name("zui-bus".into()).spawn(move || {
                for event in queue {
                    if matches!(event, Event::Quit) {
                        break;
                    }
                    if catch_unwind(AssertUnwindSafe(|| worker.handle(event))).is_err() {
                        eprintln!("zuiwm: tray: request failed");
                    }
                }
                // Closing releases our names and ends the signal threads.
                let _ = worker.conn.clone().close();
            })
        });
    match started {
        Ok(_) => Some(commands),
        Err(e) => {
            eprintln!("zuiwm: D-Bus thread: {e}");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mnemonics_removed_and_labels_capped() {
        assert_eq!(label("_File"), "File");
        assert_eq!(label("a__b_c"), "a_bc");
        assert_eq!(label(&"x".repeat(100_000)).len(), LABEL_MAX);
    }

    #[test]
    fn bad_pixmaps_rejected() {
        assert!(from_argb(&[(0, 0, vec![])]).is_none());
        assert!(from_argb(&[(-1, -1, vec![0; 4])]).is_none());
        assert!(from_argb(&[(2, 2, vec![0; 15])]).is_none());
        assert!(from_argb(&[(i32::MAX, i32::MAX, vec![0; 4])]).is_none());
        let p = from_argb(&[(20, 20, [255, 255, 0, 0].repeat(400))]).unwrap();
        let c = p.pixel(10, 10).unwrap();
        assert_eq!((p.width(), c.red(), c.blue()), (20, 255, 0));
    }
}
