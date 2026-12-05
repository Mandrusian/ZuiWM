//! Edge and corner resizing. Pure geometry.
use crate::model::{Hints, Rect};

pub const LEFT: u8 = 1;
pub const RIGHT: u8 = 2;
pub const TOP: u8 = 4;
pub const BOTTOM: u8 = 8;
/// How far outside a window the pointer can grab it.
pub const GRIP: u32 = 7;
const CORNER: i32 = 22;
const MIN_W: i64 = 120;
const MIN_CLIENT_H: i64 = 40;

/// Which edges a point on the grip window belongs to. The grip is `w` by `h`.
pub fn zone(x: i32, y: i32, w: u32, h: u32) -> u8 {
    let (w, h, g) = (w as i32, h as i32, GRIP as i32);
    let (side, level) = (x < g || x >= w - g, y < g || y >= h - g);
    let mut edges = 0;
    if x < g || (level && x < CORNER) {
        edges |= LEFT;
    } else if x >= w - g || (level && x >= w - CORNER) {
        edges |= RIGHT;
    }
    if y < g || (side && y < CORNER) {
        edges |= TOP;
    } else if y >= h - g || (side && y >= h - CORNER) {
        edges |= BOTTOM;
    }
    edges
}

/// The frame after dragging `edges` by `(dx, dy)`. Opposite edges stay put, and
/// the left and top edges never leave `area`. `top` is the title bar height.
pub fn resized(start: Rect, edges: u8, (dx, dy): (i32, i32), top: u32, hints: &Hints, area: Rect) -> Rect {
    let has = |e| edges & e != 0;
    let dx = if has(LEFT) { dx.max(area.x - start.x) } else { dx };
    let dy = if has(TOP) { dy.max(area.y - start.y) } else { dy };
    let grow = |size: u32, d: i32, before: u8, after: u8| {
        i64::from(size) + if has(after) { i64::from(d) } else if has(before) { -i64::from(d) } else { 0 }
    };
    let w = grow(start.w, dx, LEFT, RIGHT).clamp(MIN_W, 65535) as u32;
    let h = (grow(start.h, dy, TOP, BOTTOM) - i64::from(top)).clamp(MIN_CLIENT_H, 65535) as u32;
    let (w, h) = hints.constrain(w, h);
    let h = h + top;
    let x = if has(LEFT) { start.x + start.w as i32 - w as i32 } else { start.x };
    let y = if has(TOP) { start.y + start.h as i32 - h as i32 } else { start.y };
    Rect { x, y, w, h }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Rect = Rect { x: 0, y: 0, w: 1280, h: 676 };
    const START: Rect = Rect { x: 100, y: 100, w: 300, h: 232 };

    #[test]
    fn edges_and_corners_are_found() {
        assert_eq!(zone(2, 100, 314, 246), LEFT);
        assert_eq!(zone(312, 100, 314, 246), RIGHT);
        assert_eq!(zone(150, 2, 314, 246), TOP);
        assert_eq!(zone(150, 244, 314, 246), BOTTOM);
        assert_eq!(zone(2, 2, 314, 246), LEFT | TOP);
        assert_eq!(zone(300, 244, 314, 246), RIGHT | BOTTOM);
        assert_eq!(zone(312, 230, 314, 246), RIGHT | BOTTOM);
    }
    #[test]
    fn left_and_top_keep_the_far_edges() {
        let r = resized(START, LEFT | TOP, (-20, -10), 32, &Hints::default(), AREA);
        assert_eq!(r, Rect { x: 80, y: 90, w: 320, h: 242 });
    }
    #[test]
    fn stops_at_the_minimum_without_sliding() {
        let r = resized(START, LEFT, (1000, 0), 32, &Hints::default(), AREA);
        assert_eq!((r.x + r.w as i32, r.w), (400, 120));
    }
    #[test]
    fn top_edge_cannot_leave_the_screen() {
        let r = resized(START, TOP, (0, -500), 32, &Hints::default(), AREA);
        assert_eq!((r.y, r.h), (0, 332));
    }
}
