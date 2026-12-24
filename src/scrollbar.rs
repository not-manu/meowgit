use std::ops::Range;

use ratatui::layout::{Position, Rect};

#[derive(Clone, Copy)]
pub struct Grab {
    list: Rect,
    len: usize,
    offset: usize,
}

impl Grab {
    pub fn new(at: Position, list: Rect, top: usize, len: usize) -> Option<Self> {
        let bar = Rect { x: list.right(), width: 2, ..list };
        let thumb = thumb(top, len, list.height as usize).filter(|_| bar.contains(at))?;
        let row = (at.y - list.y) as usize;
        let offset = if thumb.contains(&row) { row - thumb.start } else { thumb.len() / 2 };
        Some(Grab { list, len, offset })
    }

    pub fn top(&self, at: Position, top: usize) -> Option<usize> {
        let height = self.list.height as usize;
        let thumb = thumb(top, self.len, height)?;
        let room = height - thumb.len();
        let start = (at.y.saturating_sub(self.list.y) as usize).saturating_sub(self.offset).min(room);
        if start == thumb.start { None } else { (start * (self.len - height)).checked_div(room) }
    }

    pub fn keep(&self, top: usize, sel: usize) -> usize {
        sel.clamp(top, top + self.list.height as usize - 1)
    }
}

pub fn thumb(top: usize, len: usize, height: usize) -> Option<Range<usize>> {
    let hidden = len.checked_sub(height).filter(|&hidden| hidden > 0 && height > 0)?;
    let size = (height * height / len).max(1);
    let start = (top.min(hidden) * (height - size)).div_ceil(hidden);
    Some(start..start + size)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_thumb_reaches_both_ends_and_hides_when_everything_fits() {
        assert_eq!((thumb(0, 10, 10), thumb(0, 0, 10), thumb(0, 5, 0)), (None, None, None));
        for (len, height) in [(11, 10), (20, 10), (5000, 10), (3, 1), (199, 30)] {
            let at = |top| thumb(top, len, height).unwrap();
            assert_eq!((at(0).start, at(len - height).end, at(len).end), (0, height, height), "{len} in {height}");
            assert!((0..len - height).all(|top| at(top).start <= at(top + 1).start && !at(top).is_empty()));
        }
    }

    #[test]
    fn the_thumb_stays_under_the_mouse() {
        let list = Rect { x: 1, y: 5, width: 20, height: 10 };
        let on = |row: u16| Position::new(list.right(), list.y + row);
        for len in [40, 200, 5000] {
            let size = thumb(0, len, 10).unwrap().len();
            for held in 0..size {
                let grab = Grab::new(on(held as u16), list, 0, len).unwrap();
                assert_eq!(grab.top(on(held as u16), 0), None);
                for start in 1..=10 - size {
                    let top = grab.top(on((start + held) as u16), 0).unwrap();
                    assert_eq!(thumb(top, len, 10).unwrap().start, start, "{len} rows, held at {held}");
                }
                assert_eq!(grab.top(Position::new(0, 99), 0), Some(len - 10));
                assert_eq!(grab.top(Position::new(0, 0), len - 10), Some(0));
            }
        }
    }

    #[test]
    fn only_a_visible_bar_can_be_grabbed() {
        let list = Rect { x: 1, y: 5, width: 20, height: 10 };
        let grab = |x, y, len| Grab::new(Position::new(x, y), list, 0, len).is_some();
        assert!(grab(21, 5, 40) && grab(22, 14, 40));
        assert!(!grab(20, 5, 40) && !grab(23, 5, 40) && !grab(21, 4, 40) && !grab(21, 15, 40) && !grab(21, 5, 10));
        let click = Grab::new(Position::new(21, 14), list, 0, 40).unwrap();
        let top = click.top(Position::new(21, 14), 0).unwrap();
        assert_eq!((top, click.keep(top, 3), click.keep(top, 35), click.keep(0, 35)), (30, 30, 35, 9));
    }
}
