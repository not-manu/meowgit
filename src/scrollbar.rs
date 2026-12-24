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
    let size = (height * height).div_ceil(len).min(height - 1).max(1);
    let room = height - size;
    let start = (top.min(hidden) * room).div_ceil(hidden);
    let start = if top < hidden && room > 1 { start.min(room - 1) } else { start };
    Some(start..start + size)
}

pub fn mark_rows<T: Copy + Ord>(len: usize, height: usize, marks: impl Iterator<Item = (usize, T)>) -> Vec<Option<T>> {
    let mut rows = vec![None; height];
    for (line, mark) in marks {
        if let Some(best) = rows.get_mut(line * height / len) {
            *best = (*best).max(Some(mark));
        }
    }
    rows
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
    fn marks_on_screen_stay_within_a_row_of_the_thumb() {
        for (len, height) in [(12, 10), (25, 10), (300, 10), (5000, 40), (41, 40), (617, 47)] {
            let row = |line| mark_rows(len, height, [(line, ())].into_iter()).iter().position(Option::is_some).unwrap();
            for top in 0..=len - height {
                let thumb = thumb(top, len, height).unwrap();
                let (first, last) = (row(top), row(top + height - 1));
                assert!(first + 1 >= thumb.start && last <= thumb.end, "{len} in {height}, {top} at the top: {first}..={last} and {thumb:?}");
                assert!(top == 0 || thumb.start > 0, "a change on the first line is hidden");
                assert!(top == len - height || thumb.len() + 1 >= height || thumb.end < height, "a change on the last line is hidden");
            }
        }
        assert_eq!(mark_rows(40, 4, [(30, 1), (31, 3), (32, 2)].into_iter()), [None, None, None, Some(3)]);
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
