use crossterm::event::{KeyCode, KeyEvent, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::{Position, Rect};

use super::{App, Focus, PanelHit, View};
use crate::popup::Popup;
use crate::scrollbar::Grab;

const JITTER: u16 = 2;

impl App {
    pub fn mouse(&mut self, event: MouseEvent) {
        let at = Position::new(event.column, event.row);
        match event.kind {
            MouseEventKind::Down(MouseButton::Left) => self.click(at),
            MouseEventKind::Drag(MouseButton::Left) => self.drag(at),
            MouseEventKind::Up(MouseButton::Left) => (self.grab, self.bar) = (None, None),
            MouseEventKind::ScrollDown => self.wheel(at, 1),
            MouseEventKind::ScrollUp => self.wheel(at, -1),
            _ => {}
        }
    }

    fn click(&mut self, at: Position) {
        (self.grab, self.bar) = (None, None);
        if let Some(&(_, code)) = self.hits.keys.iter().find(|(r, _)| r.contains(at)) {
            return self.key(KeyEvent::from(code));
        }
        self.error = None;
        if self.palette.is_some() {
            match self.hits.palette.iter().find(|(r, _)| r.contains(at)) {
                Some(&(_, i)) => self.palette_pick(i),
                None if !self.hits.popup.is_some_and(|r| r.contains(at)) => self.close_palette(),
                None => {}
            }
            return;
        }
        if self.popup.is_some() {
            if matches!(self.popup, Some(Popup::Menu { .. })) && !self.hits.popup.is_some_and(|r| r.contains(at)) {
                self.popup = None;
            }
            return;
        }
        if self.search.as_ref().is_some_and(|s| s.typing) {
            self.search_key(KeyEvent::from(KeyCode::Enter));
        }
        if self.within.as_ref().is_some_and(|w| w.typing) {
            self.within_key(KeyEvent::from(KeyCode::Enter));
        }
        if self.view == View::Log && self.query().is_some_and(|q| q.typing) {
            self.query_key(KeyEvent::from(KeyCode::Enter));
        }
        if let Some((_, what)) = self.hits.spots.iter().find(|(r, _)| r.contains(at)) {
            return self.run(what.clone());
        }
        if let Some((view, bar)) = self.hits.panels.iter().find_map(|p| Some((p.view, Grab::new(at, p.list, p.top, p.len)?))) {
            self.switch(view);
            self.bar = Some((Some(view), bar));
            return self.slide(at);
        }
        let text = self.hits.text;
        let beside = Position { x: at.x.min(text.right()), ..at };
        if let Some(bar) = Grab::new(beside, text, self.scroll, self.diff.len()).filter(|_| self.view != View::Github) {
            self.focus = Focus::Diff;
            self.bar = Some((None, bar));
            return self.slide(at);
        }
        if self.hits.diff.contains(at) {
            self.focus = Focus::Diff;
            if self.on_lines() {
                self.flush();
                let (line, len) = (self.scroll + at.y.saturating_sub(text.y) as usize, self.diff.len());
                self.click_line(line);
                self.flush();
                self.grab = Some((line, at.x)).filter(|_| line < len && len == self.diff.len());
            }
            return;
        }
        let Some(&PanelHit { view, list, top, .. }) = self.hits.panels.iter().find(|p| p.area.contains(at)) else { return };
        let again = view == self.view && self.focus == Focus::List;
        let row = (list.y..list.bottom()).contains(&at.y).then(|| top + (at.y - list.y) as usize);
        self.switch(view);
        let Some(i) = row.filter(|&i| i < self.list_len()) else { return };
        self.pin = true;
        if again && i == self.list_sel() {
            self.activate();
        } else {
            self.select(i);
        }
    }

    fn slide(&mut self, at: Position) {
        let Some((view, bar)) = self.bar else { return };
        let Some(view) = view else {
            let top = bar.top(at, self.scroll).unwrap_or(self.scroll);
            return self.scroll_by(top as isize - self.scroll as isize);
        };
        let Some(panel) = self.hits.panels.iter_mut().find(|p| p.view == view) else { return };
        let Some(top) = bar.top(at, panel.top) else { return };
        panel.top = top;
        self.pin = true;
        self.select(bar.keep(top, self.list_sel()));
    }

    fn drag(&mut self, at: Position) {
        self.slide(at);
        let Some((from, x)) = self.grab.filter(|_| self.on_lines()) else { return };
        let row = at.y.checked_sub(self.hits.text.y).map(usize::from);
        let line = row.map_or(self.scroll.saturating_sub(1), |row| self.scroll + row.min(self.page));
        if self.selecting() || line != from || at.x.abs_diff(x) > JITTER {
            self.select_lines(from, line);
        }
    }

    fn wheel(&mut self, at: Position, delta: isize) {
        self.pin = false;
        if self.popup.is_some() {
            return;
        }
        if self.palette.is_some() {
            return self.palette_key(KeyEvent::from(if delta > 0 { KeyCode::Down } else { KeyCode::Up }));
        }
        if (Rect { width: self.hits.diff.width + 6, ..self.hits.diff }).contains(at) {
            return self.scroll_by(delta * 3);
        }
        let Some(view) = self.hits.panels.iter().find(|p| p.area.contains(at)).map(|p| p.view) else { return };
        if view != self.view {
            self.switch(view);
        }
        self.select(self.list_sel().saturating_add_signed(delta));
    }

    fn activate(&mut self) {
        match self.tree_mut() {
            Some(tree) if tree.selected().is_some_and(|r| r.is_dir()) => {
                let expanded = tree.selected().is_some_and(|r| r.expanded);
                tree.expand(!expanded);
                self.load_diff();
            }
            _ => self.open(),
        }
    }
}
