//! The app menu's search box and selection, independent of drawing.

/// Menu rows that fit above the Log out line in a menu `h` pixels tall.
pub fn rows_for(h: u32) -> usize {
    (h.saturating_sub(48 + 44) / 36).clamp(1, 10) as usize
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Backspace,
    Up,
    Down,
    Return,
    Escape,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Redraw,
    Choose(usize),
    Close,
}

#[derive(Debug, Default)]
pub struct Search {
    pub query: String,
    pub selected: usize,
}

impl Search {
    /// `rows` is the number of entries currently listed.
    pub fn press(&mut self, key: Key, rows: usize) -> Outcome {
        match key {
            Key::Char(c) if !c.is_control() && self.query.len() < 128 => {
                self.query.push(c);
                self.selected = 0;
            }
            Key::Backspace => {
                self.query.pop();
                self.selected = 0;
            }
            Key::Up => self.selected = self.selected.saturating_sub(1),
            Key::Down => self.selected = (self.selected + 1).min(rows.saturating_sub(1)),
            Key::Return if self.selected < rows => return Outcome::Choose(self.selected),
            Key::Escape => return Outcome::Close,
            _ => {}
        }
        Outcome::Redraw
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_filters_and_resets_selection() {
        let mut m = Search::default();
        m.press(Key::Down, 5);
        assert_eq!(m.selected, 1);
        assert_eq!(m.press(Key::Char('f'), 5), Outcome::Redraw);
        assert_eq!((m.query.as_str(), m.selected), ("f", 0));
        m.press(Key::Backspace, 5);
        assert_eq!(m.query, "");
    }
    #[test]
    fn short_screens_get_fewer_rows() {
        assert_eq!(rows_for(488), 10);
        assert_eq!(rows_for(440), 9);
        assert_eq!(rows_for(10), 1);
    }
    #[test]
    fn selection_stays_in_range() {
        let mut m = Search::default();
        m.press(Key::Up, 3);
        assert_eq!(m.selected, 0);
        for _ in 0..10 { m.press(Key::Down, 3); }
        assert_eq!(m.selected, 2);
        assert_eq!(m.press(Key::Return, 3), Outcome::Choose(2));
        assert_eq!(m.press(Key::Escape, 3), Outcome::Close);
        assert_eq!(Search::default().press(Key::Return, 0), Outcome::Redraw);
    }
}
