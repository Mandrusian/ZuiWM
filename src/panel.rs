//! Where things sit on the panel. Pure geometry.
use crate::model::{Rect, PANEL_H};

pub const MENU_W: u32 = 48;
pub const WS_W: u32 = 28;
pub const TRAY_W: u32 = 28;
pub const CLOCK_W: u32 = 172;
pub const DOCK_W: u32 = 46;
const GAP: u32 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Item {
    Menu,
    Workspace(u8),
    Dock(usize),
    Tray(usize),
    Clock,
}

/// Launcher and workspaces on the left, tray and clock on the right, and the
/// dock centred on the screen between them. Nothing overlaps.
pub fn layout(width: u32, workspaces: u8, dock: usize, tray: usize, clock: bool) -> Vec<(Item, Rect)> {
    let mut items = Vec::new();
    let put = |items: &mut Vec<(Item, Rect)>, x: &mut u32, item, w: u32, end: u32| {
        let w = w.min(end.saturating_sub(*x));
        if w > 0 {
            items.push((item, Rect { x: *x as i32, y: 0, w, h: PANEL_H }));
            *x += w;
        }
    };
    let clock_w = if clock { CLOCK_W } else { GAP };
    let right = width.saturating_sub(clock_w + TRAY_W * tray.min(64) as u32);
    let mut x = 0;
    put(&mut items, &mut x, Item::Menu, MENU_W, right);
    for ws in 0..workspaces {
        put(&mut items, &mut x, Item::Workspace(ws), WS_W, right);
    }
    let (left, end) = (x + GAP, right.saturating_sub(GAP));
    let count = dock.min(256) as u32;
    if count > 0 {
        let each = (end.saturating_sub(left) / count).min(DOCK_W);
        let total = each * count;
        let mut x = (width.saturating_sub(total) / 2).min(end.saturating_sub(total)).max(left);
        for i in 0..count as usize {
            put(&mut items, &mut x, Item::Dock(i), each, end);
        }
    }
    let mut x = right.max(x.min(width));
    for i in 0..tray {
        put(&mut items, &mut x, Item::Tray(i), TRAY_W, width);
    }
    if clock {
        put(&mut items, &mut x, Item::Clock, CLOCK_W, width);
    }
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    fn no_overlap(items: &[(Item, Rect)], width: u32) {
        let mut end = 0;
        for (_, r) in items {
            assert!(r.x >= end && r.w >= 1, "overlap at {r:?}");
            end = r.x + r.w as i32;
        }
        assert!(end <= width as i32);
    }
    #[test]
    fn dock_is_centred() {
        let items = layout(1280, 4, 3, 0, true);
        let dock: Vec<Rect> = items.iter().filter(|(i, _)| matches!(i, Item::Dock(_))).map(|(_, r)| *r).collect();
        assert_eq!(dock[0].x + (dock[2].x + dock[2].w as i32 - dock[0].x) / 2, 640);
    }
    #[test]
    fn fifty_icons_fit() {
        let items = layout(1280, 4, 50, 3, true);
        assert_eq!(items.iter().filter(|(i, _)| matches!(i, Item::Dock(_))).count(), 50);
        no_overlap(&items, 1280);
    }
    #[test]
    fn narrow_screen_and_hidden_clock() {
        no_overlap(&layout(100, 9, 4, 9, true), 100);
        assert!(!layout(1280, 4, 1, 0, false).iter().any(|(i, _)| *i == Item::Clock));
    }
}
