//! Where things sit on the panel. Pure geometry.
use crate::model::{Rect, WinId, PANEL_H};

pub const MENU_W: u32 = 48;
pub const WS_W: u32 = 32;
pub const TRAY_W: u32 = 28;
pub const CLOCK_W: u32 = 72;
const TASK_MAX: u32 = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Item {
    Menu,
    Workspace(u8),
    Task(WinId),
    Tray(usize),
    Clock,
}

/// Left to right, never overlapping. Task buttons share whatever is left.
pub fn layout(width: u32, workspaces: u8, tasks: &[WinId], tray: usize) -> Vec<(Item, Rect)> {
    let mut items = Vec::new();
    let mut x = 0u32;
    let put = |items: &mut Vec<(Item, Rect)>, x: &mut u32, item, w: u32, end: u32| {
        let w = w.min(end.saturating_sub(*x));
        if w > 0 {
            items.push((item, Rect { x: *x as i32, y: 0, w, h: PANEL_H }));
            *x += w;
        }
    };
    let right = width.saturating_sub(CLOCK_W + TRAY_W * tray.min(64) as u32);
    put(&mut items, &mut x, Item::Menu, MENU_W, right);
    for ws in 0..workspaces {
        put(&mut items, &mut x, Item::Workspace(ws), WS_W, right);
    }
    x += 8;
    let each = (right.saturating_sub(x) / tasks.len().max(1) as u32).min(TASK_MAX);
    for &t in tasks {
        put(&mut items, &mut x, Item::Task(t), each, right);
    }
    let mut x = right.max(x.min(width));
    for i in 0..tray {
        put(&mut items, &mut x, Item::Tray(i), TRAY_W, width);
    }
    put(&mut items, &mut x, Item::Clock, CLOCK_W, width);
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fifty_tasks_fit_panel_width() {
        let tasks: Vec<u32> = (1..=50).collect();
        let items = layout(1280, 4, &tasks, 3);
        assert_eq!(items.iter().filter(|(i, _)| matches!(i, Item::Task(_))).count(), 50);
        let mut end = 0;
        for (_, r) in &items {
            assert!(r.x >= end && r.w >= 1, "overlap at {r:?}");
            end = r.x + r.w as i32;
        }
        assert!(end <= 1280);
    }
    #[test]
    fn narrow_screen_does_not_underflow() {
        assert!(layout(100, 9, &[1, 2], 9).iter().all(|(_, r)| r.w < 200));
    }
}
