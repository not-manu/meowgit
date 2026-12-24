use std::sync::Arc;
use std::sync::mpsc::{RecvTimeoutError, TryRecvError};
use std::time::Duration;

use crossterm::event::KeyEvent;

use super::{App, Focus, LOG_PAGE, Log, View};
use crate::edit::{Edit, Event};
use crate::git::{Change, Commit, Kind};
use crate::history::{Row, Walk};
use crate::tree::TreeView;

const FIRST_ROW_WAIT: Duration = Duration::from_millis(12);
const ROWS_AT_ONCE: usize = 5000;
const FURTHEST_JUMP: usize = 20_000;

pub struct Query {
    pub input: Edit,
    pub typing: bool,
}

impl Query {
    fn new() -> Self {
        Query { input: Edit::new(String::new(), false), typing: true }
    }
}

pub struct History {
    path: String,
    query: Option<Query>,
    old_path: Option<String>,
    start: Option<gix::ObjectId>,
    tip: gix::ObjectId,
    paths: Vec<Arc<str>>,
    walk: Option<Walk>,
    done: bool,
    rewalk: Option<(Vec<Commit>, Vec<Arc<str>>)>,
    below: Log,
    from: Place,
}

struct Place {
    view: View,
    focus: Focus,
    scroll: usize,
    top: Option<(usize, usize)>,
}

impl App {
    pub(super) fn open_history(&mut self) {
        let Some(tree) = self.tree() else { return };
        let Some(row) = tree.selected() else { return };
        let path = row.path.clone();
        let old_path = row.change.and_then(|i| tree.changes[i].from.clone()).filter(|_| self.view == View::Status);
        let start = if self.view == View::Log { self.log.selected().map(|c| c.id) } else { None };
        let known = |tip: &gix::ObjectId| start.is_some() || [Some(&path), old_path.as_ref()].into_iter().flatten().any(|p| self.repo.has_path(*tip, p));
        let Some(tip) = start.or_else(|| self.repo.head()).filter(known) else {
            return self.error = Some("no history yet, not committed".into());
        };
        self.push_history(path, old_path, start, tip, None);
        self.walk_history();
        self.load_diff();
    }

    fn push_history(&mut self, path: String, old_path: Option<String>, start: Option<gix::ObjectId>, tip: gix::ObjectId, query: Option<Query>) {
        let mut from = Place { view: self.view, focus: std::mem::replace(&mut self.focus, Focus::List), scroll: self.scroll, top: self.log_top() };
        if from.view == View::Status {
            while let Some(history) = self.histories.pop() {
                (self.log, from.top) = (history.below, history.from.top);
            }
        } else if let Some(history) = self.histories.last_mut() {
            history.walk = None;
        }
        let below = std::mem::replace(&mut self.log, Log { loaded: true, exhausted: true, ..Log::default() });
        self.histories.push(History { path, query, old_path, start, tip, paths: Vec::new(), walk: None, done: false, rewalk: None, below, from });
        self.view = View::Log;
        self.rendered.clear();
    }

    pub(super) fn search_commits(&mut self) {
        if let Some(query) = self.histories.last_mut().and_then(|h| h.query.as_mut()) {
            *query = Query::new();
            self.focus = Focus::List;
            return self.run_query();
        }
        let (path, old_path, start, tip) = match self.histories.last() {
            Some(h) => (h.path.clone(), h.old_path.clone(), h.start, Some(h.tip)),
            None => (String::new(), None, None, self.repo.head()),
        };
        let Some(tip) = tip else { return };
        self.push_history(path, old_path, start, tip, Some(Query::new()));
        self.run_query();
    }

    fn run_query(&mut self) {
        let term = self.query_term().to_string();
        let paths = self.histories.iter().rev().nth(1).map(|h| h.paths.clone());
        let Some(history) = self.histories.last_mut() else { return };
        (history.walk, history.rewalk, history.done) = (None, None, term.is_empty());
        if term.is_empty() {
            (self.log.commits, self.log.sel) = (history.below.commits.clone(), history.below.sel);
            history.paths = paths.unwrap_or_else(|| vec!["".into(); self.log.commits.len()]);
        } else {
            (self.log.commits, self.log.sel) = (Vec::new(), 0);
            history.paths.clear();
            self.walk_history();
        }
        self.load_diff();
    }

    pub(super) fn query_key(&mut self, key: KeyEvent) {
        let Some(query) = self.histories.last_mut().and_then(|h| h.query.as_mut()) else { return };
        match query.input.key(key) {
            Event::Stay => {}
            Event::Changed => self.run_query(),
            Event::Submit if !query.input.text.is_empty() => query.typing = false,
            Event::Submit | Event::Cancel => self.close_history(),
        }
    }

    pub fn query(&self) -> Option<&Query> {
        self.histories.last()?.query.as_ref()
    }

    pub fn query_term(&self) -> &str {
        self.query().map_or("", |q| &q.input.text)
    }

    pub fn history_path(&self) -> Option<&str> {
        self.histories.last().filter(|h| h.query.is_none() || !h.path.is_empty()).map(|h| h.path.as_str())
    }

    fn show_commit(&mut self, id: gix::ObjectId) -> bool {
        let place = |app: &App| app.log.commits.iter().position(|c| c.id == id);
        while place(self).is_none() && self.histories.is_empty() && !self.log.exhausted && self.log.commits.len() < FURTHEST_JUMP {
            self.load_commits(self.log.commits.len().max(LOG_PAGE));
        }
        let Some(i) = place(self).filter(|i| *i != self.log.sel) else { return false };
        self.log.sel = i;
        true
    }

    pub(super) fn close_history(&mut self) {
        let Some(history) = self.histories.pop() else { return };
        let picked = history.query.filter(|q| !q.typing).and_then(|_| self.log.selected().map(|c| c.id));
        self.log = history.below;
        let Place { view, focus, scroll, top } = history.from;
        (self.view, self.focus) = (view, focus);
        self.rendered.clear();
        if picked.is_some_and(|id| self.show_commit(id)) {
            self.focus = Focus::List;
            self.load_diff();
            return self.catch_up_history();
        }
        self.load_diff();
        if let (Some(at), Some(panel)) = (top, self.hits.panels.iter_mut().find(|p| p.view == View::Log)) {
            (panel.top, panel.sel) = at;
        }
        if scroll > 0 {
            self.flush();
            self.scroll_by(scroll as isize);
        }
        self.catch_up_history();
    }

    pub(super) fn swap_log(&mut self) {
        if let Some(history) = self.histories.first_mut() {
            std::mem::swap(&mut self.log, &mut history.below);
        }
    }

    fn log_top(&self) -> Option<(usize, usize)> {
        self.hits.panels.iter().find(|p| p.view == View::Log).map(|p| (p.top, p.sel))
    }

    fn walk_history(&mut self) {
        let Some(history) = self.histories.last_mut() else { return };
        let old_path = history.old_path.as_ref().filter(|_| !self.repo.has_path(history.tip, &history.path));
        let term = history.query.as_ref().map_or("", |q| &q.input.text);
        let walk = match history.query.is_some() && history.path.is_empty() {
            true => self.repo.find_commits(history.tip, term),
            false => self.repo.history(history.tip, old_path.unwrap_or(&history.path), term),
        };
        history.done = false;
        if self.log.commits.is_empty() {
            match walk.rows.recv_timeout(FIRST_ROW_WAIT) {
                Ok(row) => self.add_history(row),
                Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => {}
            }
        } else {
            history.rewalk = Some(Default::default());
        }
        if let Some(history) = self.histories.last_mut() {
            history.walk = Some(walk);
        }
        self.poll_history();
    }

    fn catch_up_history(&mut self) {
        let head = self.repo.head();
        let Some(history) = self.histories.last_mut() else { return };
        let moved = head.filter(|head| history.start.is_none() && *head != history.tip);
        if moved.is_some() || (history.walk.is_none() && !history.done) {
            history.tip = moved.unwrap_or(history.tip);
            self.walk_history();
        }
    }

    pub(super) fn refresh_history(&mut self) {
        if self.histories.is_empty() {
            return;
        }
        let logs = self.histories.iter_mut().skip(1).map(|h| &mut h.below).chain([&mut self.log]);
        for commit in logs.flat_map(|log| &mut log.commits) {
            commit.sync = self.sync.of(&commit.id);
        }
        self.catch_up_history();
    }

    fn add_history(&mut self, row: anyhow::Result<Row>) {
        let Some(history) = self.histories.last_mut() else { return };
        match row {
            Ok(Row { commit, path }) => {
                let commit = Commit { sync: self.sync.of(&commit.id), ..commit };
                let (commits, paths) = match &mut history.rewalk {
                    Some((commits, paths)) => (commits, paths),
                    None => (&mut self.log.commits, &mut history.paths),
                };
                commits.push(commit);
                paths.push(path);
            }
            Err(e) => self.error = Some(e.to_string()),
        }
    }

    pub(super) fn poll_history(&mut self) {
        let before = self.log.commits.len();
        while self.walking() {
            let Some(walk) = self.histories.last().and_then(|h| h.walk.as_ref()) else { break };
            match walk.rows.try_recv() {
                Ok(row) => self.add_history(row),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    if let Some(history) = self.histories.last_mut() {
                        (history.walk, history.done) = (None, true);
                    }
                }
            }
        }
        let Some(history) = self.histories.last_mut() else { return };
        if let Some((commits, paths)) = history.rewalk.take_if(|(commits, _)| history.done || commits.len() >= self.log.commits.len()) {
            let selected = self.log.selected().map(|c| c.id);
            history.paths = paths;
            self.log.commits = commits;
            self.reselect(selected);
            if self.log.selected().map(|c| c.id) != selected {
                self.load_diff();
            }
        } else if before == 0 && !self.log.commits.is_empty() {
            self.load_diff();
        } else if self.log.commits.len() > before && before < self.log.sel + self.page {
            self.request_avatars();
        }
    }

    pub fn walking(&self) -> bool {
        let Some(history) = self.histories.last() else { return false };
        let found = history.rewalk.as_ref().map_or(self.log.commits.len(), |(commits, _)| commits.len());
        history.walk.is_some() && found < (self.log.sel / ROWS_AT_ONCE + 2) * ROWS_AT_ONCE
    }

    pub fn row_path(&self) -> Option<&str> {
        self.histories.last().filter(|_| self.log.open.is_none())?.paths.get(self.log.sel).map(|p| &**p)
    }

    pub(super) fn only_history(&self, changes: Vec<Change>) -> Vec<Change> {
        let Some(path) = self.row_path() else { return changes };
        changes.into_iter().filter(|c| touches(c, path)).collect()
    }

    pub(super) fn select_history_path(&self, tree: &mut TreeView) {
        let Some(path) = self.row_path() else { return };
        let exact = tree.rows.iter().position(|r| r.path == path);
        let moved = || tree.rows.iter().position(|r| r.change.is_some_and(|i| touches(&tree.changes[i], path)));
        tree.sel = exact.or_else(moved).unwrap_or(0);
    }
}

fn touches(change: &Change, path: &str) -> bool {
    let within = |p: &str| path.is_empty() || p.strip_prefix(path).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'));
    within(&change.path) || (change.staged == Some(Kind::Renamed) && change.from.as_deref().is_some_and(within))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_touches_its_path_its_folders_and_what_it_was_renamed_from() {
        let change = |path: &str, kind, from: Option<&str>| Change { path: path.into(), staged: Some(kind), from: from.map(String::from), ..Default::default() };
        let edit = change("src/app/main.rs", Kind::Modified, None);
        assert!(["", "src", "src/app", "src/app/main.rs"].iter().all(|p| touches(&edit, p)));
        assert!(["sr", "src/ap", "main.rs", "src/app/main.rs/x"].iter().all(|p| !touches(&edit, p)));
        assert!(touches(&change("b.rs", Kind::Renamed, Some("a.rs")), "a.rs"));
        assert!(!touches(&change("b.rs", Kind::Copied, Some("a.rs")), "a.rs"));
    }
}
