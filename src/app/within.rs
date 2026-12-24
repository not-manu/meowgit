use std::ops::Range;

use crossterm::event::KeyEvent;

use super::hunks::Cursor;
use super::{App, Focus, View};
use crate::diff::{DiffLine, LineKind, hunk_at};
use crate::edit::{Edit, Event};
use crate::search::find;

type Hit = (usize, usize);

pub struct Within {
    pub input: Edit,
    pub typing: bool,
    from: (usize, Cursor),
}

#[derive(Default)]
pub struct Matches {
    pub hits: Vec<Hit>,
    pub at: Option<Hit>,
    term: String,
}

impl Matches {
    pub fn place(&self) -> Option<usize> {
        self.hits.binary_search(&self.at?).ok()
    }

    pub fn on_line(&self, line: usize) -> Option<usize> {
        self.at.filter(|at| at.0 == line).map(|at| at.1)
    }
}

impl App {
    pub(super) fn search_diff(&mut self) {
        self.stop_lines();
        self.flush();
        self.within = Some(Within { input: Edit::new(String::new(), false), typing: true, from: (self.scroll, self.cursor) });
    }

    pub(super) fn within_key(&mut self, key: KeyEvent) {
        let Some(within) = &mut self.within else { return };
        match within.input.key(key) {
            Event::Stay => {}
            Event::Changed => {
                (self.scroll, self.cursor) = within.from;
                self.go_to_match(self.scroll, true);
            }
            Event::Submit if !within.input.text.is_empty() => within.typing = false,
            Event::Submit | Event::Cancel => {
                (self.scroll, self.cursor) = within.from;
                self.within = None;
            }
        }
    }

    fn diff_term(&self) -> &str {
        match self.within_term() {
            Some((term, true)) => term,
            _ => self.search.as_ref().filter(|_| self.view == View::Status).map_or("", |s| &s.input.text),
        }
    }

    pub fn within_term(&self) -> Option<(&str, bool)> {
        let grepping = self.view == View::Status && self.focus == Focus::List && self.search.is_some();
        self.within.as_ref().map(|w| (w.input.text.as_str(), !grepping)).filter(|(term, _)| !term.is_empty())
    }

    pub(super) fn sync_matches(&mut self) {
        if self.matches.term != self.diff_term() {
            self.matches = Matches { term: self.diff_term().to_string(), ..Matches::default() };
            self.count_matches();
        }
    }

    pub(super) fn count_matches(&mut self) {
        let hits = |(i, l)| find(searchable(l).unwrap_or(""), self.found_in(l)).into_iter().map(move |found| (i, found.start));
        self.matches.hits = match self.matches.term.is_empty() {
            true => Vec::new(),
            false => self.diff.iter().enumerate().flat_map(hits).collect(),
        };
        self.matches.at = self.matches.at.filter(|at| at.0 == self.cursor.at && self.matches.hits.binary_search(at).is_ok());
    }

    pub(super) fn next_match(&mut self, forward: bool) {
        self.stop_lines();
        self.flush();
        self.go_to_match(self.here(), forward);
    }

    pub(super) fn here(&self) -> usize {
        if self.on_screen().contains(&self.cursor.at) { self.cursor.at } else { self.scroll }
    }

    fn on_screen(&self) -> Range<usize> {
        self.scroll..self.scroll + self.page.max(1)
    }

    fn go_to_match(&mut self, from: usize, forward: bool) {
        self.sync_matches();
        let shown = self.on_screen();
        let at = self.matches.at.filter(|at| shown.contains(&at.0));
        let Some(hit) = next_hit(&self.matches.hits, at, from, forward) else { return };
        self.matches.at = Some(hit);
        let line = hit.0;
        if !shown.contains(&line) {
            self.scroll = line.saturating_sub(shown.len() / 3).min(self.last_page());
        }
        match self.view == View::Status && hunk_at(&self.diff, line).is_none() {
            true => self.follow(),
            false => self.cursor = Cursor { at: line, from: None },
        }
    }

    pub fn found_in(&self, line: &DiffLine) -> &str {
        match self.view {
            _ if searchable(line).is_none() => "",
            _ if self.within_term().is_some_and(|(_, on)| on) => self.diff_term(),
            View::Status if line.is_source() => self.diff_term(),
            View::Log if !line.is_source() && line.kind != LineKind::File => self.query_term(),
            _ => "",
        }
    }

    pub fn searching_diff(&self) -> Option<&Within> {
        self.within.as_ref().filter(|_| self.focus == Focus::Diff)
    }
}

fn searchable(line: &DiffLine) -> Option<&str> {
    match line.kind {
        LineKind::File | LineKind::Subject | LineKind::Message => Some(&line.text),
        LineKind::Meta => line.text.split('\u{1f}').next(),
        _ => line.is_source().then_some(line.text.as_str()),
    }
}

fn next_hit(hits: &[Hit], at: Option<Hit>, from: usize, forward: bool) -> Option<Hit> {
    let next = match forward {
        true => hits.iter().find(|&&hit| at.map_or(hit.0 >= from, |at| hit > at)).or(hits.first()),
        false => hits.iter().rfind(|&&hit| hit < at.unwrap_or((from, 0))).or(hits.last()),
    };
    next.copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_go_on_from_the_last_one_or_the_cursor_and_wrap() {
        let hits = [(3, 0), (10, 4), (10, 9), (40, 0)];
        let next = |at: Option<Hit>, from: usize, forward: bool| next_hit(&hits, at, from, forward).unwrap();
        assert_eq!((next(None, 0, true), next(None, 10, true), next(None, 41, true)), ((3, 0), (10, 4), (3, 0)));
        assert_eq!((next(Some((10, 4)), 0, true), next(Some((10, 9)), 0, true), next(Some((40, 0)), 30, true)), ((10, 9), (40, 0), (3, 0)));
        assert_eq!((next(None, 10, false), next(Some((10, 9)), 0, false), next(Some((3, 0)), 0, false)), ((3, 0), (10, 4), (40, 0)));
        assert_eq!((next_hit(&[], None, 0, true), next_hit(&[], Some((1, 0)), 0, false)), (None, None));
    }

    #[test]
    fn searches_what_the_diff_shows_as_text() {
        let line = |kind, text: &str| DiffLine::plain(kind, text);
        assert_eq!(searchable(&line(LineKind::Meta, "manu\u{1f}Dec 24")), Some("manu"));
        assert_eq!(searchable(&line(LineKind::Add, "let a = 1;")), Some("let a = 1;"));
        assert_eq!((searchable(&line(LineKind::Stat, "  a.rs")), searchable(&line(LineKind::Info, "binary"))), (None, None));
    }
}
