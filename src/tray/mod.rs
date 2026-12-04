//! Messages between the D-Bus threads and the X event loop.
use crate::notify::Note;
use resvg::tiny_skia::Pixmap;
use std::sync::{mpsc, Arc};

pub mod sni;

/// D-Bus to window manager.
pub enum BusMsg {
    /// Add, or replace the icon of, a StatusNotifier item.
    TrayAdd { id: String, icon: Option<Pixmap> },
    TrayRemove(String),
    /// Reply to `BusCmd::ContextMenu` for items that export a dbusmenu.
    TrayMenu { id: String, items: Vec<(i32, String)> },
    Notify(Note),
    /// The sender closed a notification itself.
    CloseNote(u32),
}

/// Window manager to D-Bus. Coordinates are screen positions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BusCmd {
    Activate { id: String, x: i32, y: i32 },
    ContextMenu { id: String, x: i32, y: i32 },
    MenuClick { id: String, item: i32 },
}

/// Sends to the window manager and wakes its event loop.
#[derive(Clone)]
pub struct BusTx {
    tx: mpsc::Sender<BusMsg>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl BusTx {
    pub fn new(tx: mpsc::Sender<BusMsg>, wake: impl Fn() + Send + Sync + 'static) -> BusTx {
        BusTx { tx, wake: Arc::new(wake) }
    }

    pub fn send(&self, msg: BusMsg) {
        if self.tx.send(msg).is_ok() {
            (self.wake)();
        }
    }
}
