//! Window bookkeeping, free of X so it can be tested alone.
pub type WinId = u32;
pub const PANEL_H: u32 = 44;
const TITLE_MAX: usize = 256;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

/// Client size limits from `WM_NORMAL_HINTS`; zero means unset.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Hints {
    pub min: (u32, u32),
    pub max: (u32, u32),
    pub inc: (u32, u32),
    pub base: (u32, u32),
}

impl Hints {
    pub fn constrain(&self, w: u32, h: u32) -> (u32, u32) {
        let axis = |v: u32, min: u32, max: u32, inc: u32, base: u32| {
            const LIMIT: u32 = 65535;
            let (min, base) = (min.min(LIMIT), base.min(LIMIT));
            let mut v = v.max(min);
            if max > 0 {
                v = v.min(max.max(min));
            }
            if inc > 1 && v > base {
                let snapped = base + (v - base) / inc * inc;
                v = if snapped < min { snapped.saturating_add(inc) } else { snapped };
            }
            v.clamp(1, LIMIT)
        };
        (axis(w, self.min.0, self.max.0, self.inc.0, self.base.0), axis(h, self.min.1, self.max.1, self.inc.1, self.base.1))
    }

    pub fn fixed(&self) -> bool {
        self.max.0 > 0 && self.max.1 > 0 && self.max.0 <= self.min.0 && self.max.1 <= self.min.1
    }
}

#[derive(Debug, Clone)]
pub struct Client {
    /// Frame rectangle, title bar included.
    pub rect: Rect,
    pub title: String,
    pub workspace: u8,
    pub maximized: bool,
    pub minimized: bool,
    pub fullscreen: bool,
    /// False when the client draws its own title bar.
    pub decorated: bool,
    pub hints: Hints,
    parent: Option<WinId>,
    restore: Rect,
}

#[derive(Debug)]
pub struct Model {
    workspaces: u8,
    current: u8,
    /// The first output is the primary one and holds the panel.
    outputs: Vec<Rect>,
    clients: Vec<(WinId, Client)>,
    /// Most recently focused last.
    history: Vec<WinId>,
}

impl Model {
    pub fn new(workspaces: u8, outputs: Vec<Rect>) -> Self {
        Self { workspaces: workspaces.max(1), current: 0, outputs, clients: Vec::new(), history: Vec::new() }
    }

    pub fn add(&mut self, id: WinId, wanted: Rect, title: &str) {
        self.remove(id);
        let rect = self.clamp(wanted);
        let client = Client { rect, title: truncate(title), workspace: self.current, maximized: false, minimized: false, fullscreen: false, decorated: true, hints: Hints::default(), parent: None, restore: rect };
        self.clients.push((id, client));
        self.history.push(id);
    }

    pub fn remove(&mut self, id: WinId) {
        self.clients.retain(|(i, _)| *i != id);
        self.history.retain(|i| *i != id);
    }

    pub fn focus(&mut self, id: WinId) {
        let Some(c) = self.get_mut(id) else { return };
        c.minimized = false;
        self.current = c.workspace;
        self.history.retain(|i| *i != id);
        self.history.push(id);
    }

    pub fn focused(&self) -> Option<WinId> {
        self.history.iter().rev().copied().find(|id| self.get(*id).is_some_and(|c| self.shown(c)))
    }

    pub fn switch(&mut self, ws: u8) {
        if ws < self.workspaces {
            self.current = ws;
        }
    }

    pub fn send_to(&mut self, id: WinId, ws: u8) {
        if ws < self.workspaces {
            for id in self.family(id) {
                if let Some(c) = self.get_mut(id) {
                    c.workspace = ws;
                }
            }
        }
    }

    /// Focuses the visible window that has waited longest.
    pub fn cycle(&mut self) {
        let oldest = self.history.iter().copied().find(|id| self.get(*id).is_some_and(|c| self.shown(c)));
        if let Some(id) = oldest {
            self.focus(id);
        }
    }

    pub fn visible(&self) -> Vec<WinId> {
        self.clients.iter().filter(|(_, c)| self.shown(c)).map(|(i, _)| *i).collect()
    }

    pub fn toggle_maximize(&mut self, id: WinId) {
        let Some(rect) = self.get(id).map(|c| c.rect) else { return };
        let full = self.work_area(rect);
        if let Some(c) = self.get_mut(id) {
            c.maximized = !c.maximized;
            if c.maximized {
                c.restore = c.rect;
                c.rect = full;
            } else {
                c.rect = c.restore;
            }
        }
    }

    pub fn set_fullscreen(&mut self, id: WinId, on: bool) {
        let Some(rect) = self.get(id).map(|c| c.rect) else { return };
        let screen = self.screen_area(rect);
        if let Some(c) = self.get_mut(id) {
            if c.fullscreen == on {
                return;
            }
            c.fullscreen = on;
            if on {
                c.restore = c.rect;
                c.rect = screen;
            } else {
                c.rect = c.restore;
            }
        }
    }

    /// Records what the client said about itself when it was first managed.
    pub fn describe(&mut self, id: WinId, hints: Hints, decorated: bool) {
        if let Some(c) = self.get_mut(id) {
            c.hints = hints;
            c.decorated = decorated;
        }
    }

    pub fn set_parent(&mut self, id: WinId, parent: WinId) {
        if id != parent && self.get(parent).is_some() {
            if let Some(c) = self.get_mut(id) {
                c.parent = Some(parent);
            }
        }
    }

    /// `id` followed by its dialogs, and theirs: bottom to top.
    pub fn family(&self, id: WinId) -> Vec<WinId> {
        let mut all = vec![id];
        let mut next = 0;
        while next < all.len() {
            for (child, c) in &self.clients {
                if c.parent == Some(all[next]) && !all.contains(child) {
                    all.push(*child);
                }
            }
            next += 1;
        }
        all
    }

    pub fn minimize(&mut self, id: WinId) {
        for id in self.family(id) {
            if let Some(c) = self.get_mut(id) {
                c.minimized = true;
            }
        }
    }

    /// Applies a new monitor layout and brings every window back on screen.
    pub fn set_outputs(&mut self, outputs: Vec<Rect>) {
        if outputs.is_empty() {
            return;
        }
        self.outputs = outputs;
        for i in 0..self.clients.len() {
            let c = &self.clients[i].1;
            let (old, maximized, fullscreen, restore) = (c.rect, c.maximized, c.fullscreen, c.restore);
            let restore = self.clamp(restore);
            let rect = if fullscreen {
                self.screen_area(old)
            } else if maximized {
                self.work_area(old)
            } else {
                self.clamp(old)
            };
            let c = &mut self.clients[i].1;
            (c.rect, c.restore) = (rect, restore);
        }
    }

    pub fn set_title(&mut self, id: WinId, title: &str) {
        if let Some(c) = self.get_mut(id) {
            c.title = truncate(title);
        }
    }

    pub fn set_rect(&mut self, id: WinId, wanted: Rect) {
        let rect = self.clamp(wanted);
        if let Some(c) = self.get_mut(id) {
            c.rect = rect;
            c.maximized = false;
        }
    }

    pub fn get(&self, id: WinId) -> Option<&Client> {
        self.clients.iter().find(|(i, _)| *i == id).map(|(_, c)| c)
    }

    pub fn ids(&self) -> impl Iterator<Item = WinId> + '_ {
        self.clients.iter().map(|(i, _)| *i)
    }

    pub fn current(&self) -> u8 {
        self.current
    }

    pub fn workspaces(&self) -> u8 {
        self.workspaces
    }

    pub fn outputs(&self) -> &[Rect] {
        &self.outputs
    }

    fn get_mut(&mut self, id: WinId) -> Option<&mut Client> {
        self.clients.iter_mut().find(|(i, _)| *i == id).map(|(_, c)| c)
    }

    fn shown(&self, c: &Client) -> bool {
        c.workspace == self.current && !c.minimized
    }

    /// The whole output under `r`, panel area included.
    fn screen_area(&self, r: Rect) -> Rect {
        let work = self.work_area(r);
        let same = |o: &&Rect| o.x == work.x && o.y == work.y;
        self.outputs.iter().find(same).copied().unwrap_or(work)
    }

    /// The part of its monitor that `id` may use.
    pub fn area_of(&self, id: WinId) -> Rect {
        self.work_area(self.get(id).map(|c| c.rect).unwrap_or_default())
    }

    /// Usable area of the output holding the centre of `r`.
    fn work_area(&self, r: Rect) -> Rect {
        let cx = r.x.saturating_add((r.w / 2).min(i32::MAX as u32) as i32);
        let cy = r.y.saturating_add((r.h / 2).min(i32::MAX as u32) as i32);
        let holds = |o: &Rect| cx >= o.x && cy >= o.y && cx < o.x + o.w as i32 && cy < o.y + o.h as i32;
        // Off every monitor (dragged past an edge): the nearest one wins.
        let distance = |o: &Rect| {
            let dx = (i64::from(o.x) - i64::from(cx)).max(i64::from(cx) - i64::from(o.x) - i64::from(o.w)).max(0);
            let dy = (i64::from(o.y) - i64::from(cy)).max(i64::from(cy) - i64::from(o.y) - i64::from(o.h)).max(0);
            dx.saturating_mul(dx).saturating_add(dy.saturating_mul(dy))
        };
        let nearest = || (0..self.outputs.len()).min_by_key(|i| distance(&self.outputs[*i])).unwrap_or(0);
        let i = self.outputs.iter().position(holds).unwrap_or_else(nearest);
        let mut area = self.outputs.get(i).copied().unwrap_or(Rect { x: 0, y: 0, w: 640, h: 480 });
        if i == 0 {
            area.h = area.h.saturating_sub(PANEL_H).max(1);
        }
        area
    }

    fn clamp(&self, r: Rect) -> Rect {
        let a = self.work_area(r);
        let w = r.w.clamp(1, a.w.max(1));
        let h = r.h.clamp(1, a.h.max(1));
        Rect { x: r.x.clamp(a.x, a.x + (a.w - w) as i32), y: r.y.clamp(a.y, a.y + (a.h - h) as i32), w, h }
    }
}

fn truncate(title: &str) -> String {
    title.chars().take(TITLE_MAX).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    const SCREEN: Rect = Rect { x: 0, y: 0, w: 1280, h: 720 };
    fn model() -> Model { Model::new(4, vec![SCREEN]) }
    fn r() -> Rect { Rect { x: 10, y: 50, w: 300, h: 200 } }

    #[test]
    fn removing_focused_focuses_previous() {
        let mut m = model();
        m.add(1, r(), "a"); m.add(2, r(), "b");
        m.remove(2);
        assert_eq!(m.focused(), Some(1));
    }
    #[test]
    fn switch_hides_other_workspace() {
        let mut m = model();
        m.add(1, r(), "a");
        m.switch(1);
        assert!(m.visible().is_empty());
        assert_eq!(m.focused(), None);
        m.add(2, r(), "b");
        m.send_to(2, 0);
        assert!(m.visible().is_empty());
        m.switch(0);
        assert_eq!(m.visible(), vec![1, 2]);
    }
    #[test]
    fn huge_and_zero_sizes_clamped() {
        let mut m = model();
        m.add(1, Rect { x: i32::MAX, y: -5000, w: 100_000, h: 0 }, "a");
        let c = m.get(1).unwrap().rect;
        assert!(c.w <= 1280 && c.h >= 1);
        assert!(c.x >= 0 && c.y >= 0 && c.y as u32 + c.h <= 720 - PANEL_H);
    }
    #[test]
    fn long_title_truncated() {
        let mut m = model();
        m.add(1, r(), &"é".repeat(100_000));
        assert!(m.get(1).unwrap().title.chars().count() <= 256);
    }
    #[test]
    fn maximize_restores_previous_rect() {
        let mut m = model();
        m.add(1, r(), "a");
        m.toggle_maximize(1);
        assert_eq!(m.get(1).unwrap().rect, Rect { x: 0, y: 0, w: 1280, h: 720 - PANEL_H });
        m.toggle_maximize(1);
        assert_eq!(m.get(1).unwrap().rect, r());
    }
    #[test]
    fn fullscreen_covers_panel_and_restores() {
        let mut m = model();
        m.add(1, r(), "a");
        m.set_fullscreen(1, true);
        assert_eq!(m.get(1).unwrap().rect, SCREEN);
        m.set_fullscreen(1, false);
        assert_eq!(m.get(1).unwrap().rect, r());
    }
    #[test]
    fn cycle_visits_every_window() {
        let mut m = model();
        for i in 1..=3 { m.add(i, r(), "a"); }
        let seen: Vec<_> = (0..3).map(|_| { m.cycle(); m.focused().unwrap() }).collect();
        assert_eq!(seen, vec![1, 2, 3]);
    }
    #[test]
    fn unplug_moves_windows_onscreen() {
        let right = Rect { x: 1280, y: 0, w: 1280, h: 720 };
        let mut m = Model::new(4, vec![SCREEN, right]);
        m.add(1, Rect { x: 1500, y: 50, w: 300, h: 200 }, "a");
        m.add(2, Rect { x: 1500, y: 50, w: 300, h: 200 }, "b");
        m.toggle_maximize(2);
        m.set_outputs(vec![SCREEN]);
        for id in [1, 2] {
            let r = m.get(id).unwrap().rect;
            assert!(r.x >= 0 && r.x as u32 + r.w <= 1280, "{r:?}");
        }
        m.toggle_maximize(2);
        let r = m.get(2).unwrap().rect;
        assert!(r.x as u32 + r.w <= 1280);
    }
    #[test]
    fn empty_output_list_keeps_previous() {
        let mut m = model();
        m.set_outputs(vec![]);
        assert_eq!(m.outputs(), [SCREEN]);
    }
    #[test]
    fn window_dragged_past_second_monitor_stays_on_it() {
        let right = Rect { x: 1280, y: 0, w: 1280, h: 720 };
        let mut m = Model::new(4, vec![SCREEN, right]);
        m.add(1, Rect { x: 1500, y: 50, w: 300, h: 200 }, "a");
        m.set_rect(1, Rect { x: 4000, y: 900, w: 300, h: 200 });
        assert!(m.get(1).unwrap().rect.x >= 1280);
    }
    #[test]
    fn size_hints_are_applied_and_nonsense_survives() {
        let h = Hints { min: (200, 100), max: (400, 300), inc: (10, 20), base: (4, 4) };
        assert_eq!(h.constrain(1000, 1000), (394, 284));
        assert_eq!(h.constrain(1, 1), (204, 104));
        let bad = Hints { min: (u32::MAX, u32::MAX), max: (1, 1), inc: (u32::MAX, 0), base: (u32::MAX, 0) };
        let (w, h) = bad.constrain(300, 200);
        assert!(w >= 1 && h >= 1 && w <= 65535 && h <= 65535);
    }
    #[test]
    fn dialogs_follow_their_parent() {
        let mut m = model();
        m.add(1, r(), "a"); m.add(2, r(), "dialog"); m.set_parent(2, 1);
        m.focus(1);
        assert_eq!(m.family(1), vec![1, 2]);
        m.send_to(1, 2);
        assert_eq!(m.get(2).unwrap().workspace, 2);
        m.minimize(1);
        assert!(m.get(2).unwrap().minimized);
        m.set_parent(1, 2);
        assert_eq!(m.family(1), vec![1, 2], "a loop of parents must end");
    }
    #[test]
    fn invalid_workspace_ignored() {
        let mut m = model();
        m.add(1, r(), "a");
        m.switch(9); m.send_to(1, 9);
        assert_eq!(m.visible(), vec![1]);
    }
    #[test]
    fn minimize_hides_and_focus_restores() {
        let mut m = model();
        m.add(1, r(), "a"); m.add(2, r(), "b");
        m.minimize(2);
        assert_eq!((m.visible(), m.focused()), (vec![1], Some(1)));
        m.focus(2);
        assert_eq!((m.visible(), m.focused()), (vec![1, 2], Some(2)));
    }
}
