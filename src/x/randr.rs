//! Monitor layout.
use crate::model::Rect;
use x11rb::connection::Connection;
use x11rb::protocol::randr::{ConnectionExt as _, NotifyMask};
use x11rb::protocol::xproto::Window;

/// Active monitors, primary first. Falls back to the whole screen.
pub fn outputs<C: Connection>(conn: &C, root: Window) -> Vec<Rect> {
    let monitors = conn.randr_get_monitors(root, true).ok().and_then(|c| c.reply().ok());
    let mut list = monitors.map(|r| r.monitors).unwrap_or_default();
    list.retain(|m| m.width > 0 && m.height > 0);
    list.sort_by_key(|m| (!m.primary, m.x, m.y));
    let rects: Vec<Rect> = list.iter().map(|m| Rect { x: m.x.into(), y: m.y.into(), w: m.width.into(), h: m.height.into() }).collect();
    if !rects.is_empty() {
        return rects;
    }
    let s = conn.setup().roots.iter().find(|s| s.root == root);
    vec![s.map_or(Rect { x: 0, y: 0, w: 640, h: 480 }, |s| Rect { x: 0, y: 0, w: s.width_in_pixels.into(), h: s.height_in_pixels.into() })]
}

pub fn watch<C: Connection>(conn: &C, root: Window) {
    // Without RandR there is nothing to watch.
    let _ = conn.randr_select_input(root, NotifyMask::SCREEN_CHANGE);
}
