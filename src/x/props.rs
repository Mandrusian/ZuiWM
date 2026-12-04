//! Reading client properties. Everything here is untrusted input.
use super::Atoms;
use crate::model::Hints;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;

/// At most `4 * LIMIT` bytes of any text property are read.
const LIMIT: u32 = 256;

fn bytes<C: Connection>(conn: &C, win: Window, prop: Atom) -> Option<Vec<u8>> {
    let r = conn.get_property(false, win, prop, AtomEnum::ANY, 0, LIMIT).ok()?.reply().ok()?;
    (r.format == 8 && !r.value.is_empty()).then_some(r.value)
}

/// `_NET_WM_NAME`, then `WM_NAME`; invalid UTF-8 is replaced.
pub fn title<C: Connection>(conn: &C, atoms: &Atoms, win: Window) -> String {
    bytes(conn, win, atoms._NET_WM_NAME)
        .or_else(|| bytes(conn, win, AtomEnum::WM_NAME.into()))
        .map(|b| String::from_utf8_lossy(&b).replace(['\0', '\n'], " "))
        .unwrap_or_default()
}

pub fn atoms32<C: Connection>(conn: &C, win: Window, prop: Atom) -> Vec<u32> {
    let reply = conn.get_property(false, win, prop, AtomEnum::ANY, 0, LIMIT).ok().and_then(|c| c.reply().ok());
    reply.and_then(|r| r.value32().map(|v| v.collect())).unwrap_or_default()
}

pub fn hints<C: Connection>(conn: &C, win: Window) -> Hints {
    let v = atoms32(conn, win, AtomEnum::WM_NORMAL_HINTS.into());
    let get = |i: usize| v.get(i).copied().filter(|n| *n <= 65535).unwrap_or(0);
    let flags = v.first().copied().unwrap_or(0);
    let pair = |flag: u32, i: usize| if flags & flag != 0 { (get(i), get(i + 1)) } else { (0, 0) };
    let (min, base) = (pair(16, 5), pair(256, 15));
    Hints { min, max: pair(32, 7), inc: pair(64, 9), base: if base == (0, 0) { min } else { base } }
}

pub fn exists<C: Connection>(conn: &C, win: Window, prop: Atom) -> bool {
    let reply = conn.get_property(false, win, prop, AtomEnum::ANY, 0, 1).ok().and_then(|c| c.reply().ok());
    reply.is_some_and(|r| r.format != 0)
}
