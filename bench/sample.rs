use std::collections::{BTreeMap, HashSet};

use crate::git::Change;

#[derive(Default)]
struct Dir {
    dirs: BTreeMap<String, Dir>,
    files: Vec<(String, usize)>,
}

pub struct Row {
    pub depth: usize,
    pub name: String,
    pub path: String,
    pub change: Option<usize>,
    pub expanded: bool,
}

impl Row {
    pub fn is_dir(&self) -> bool {
        self.change.is_none()
    }

    pub fn contains(&self, path: &str) -> bool {
        match self.change {
            Some(_) => self.path == path,
            None => self.path.is_empty() || path.strip_prefix(&self.path).is_some_and(|rest| rest.starts_with('/')),
        }
    }
}

pub enum Nav {
    Moved,
    Stay,
    OpenFile,
    AtRoot,
}

#[derive(Default)]
pub struct TreeView {
    pub changes: Vec<Change>,
    pub collapsed: HashSet<String>,
    pub rows: Vec<Row>,
    pub sel: usize,
}

impl TreeView {
    pub fn new(changes: Vec<Change>) -> Self {
        let mut view = TreeView { changes, ..Default::default() };
        view.rebuild(None);
        view
    }

    pub fn set_changes(&mut self, changes: Vec<Change>) {
        let selected = self.selected().map(|r| r.path.clone());
        self.changes = changes;
        self.rebuild(selected);
    }

    fn rebuild(&mut self, selected: Option<String>) {
        self.rows = rows(&self.changes, &self.collapsed);
        if let Some(i) = selected.and_then(|path| self.rows.iter().position(|r| r.path == path)) {
            self.sel = i;
        }
        self.sel = self.sel.min(self.rows.len().saturating_sub(1));
    }

    pub fn selected(&self) -> Option<&Row> {
        self.rows.get(self.sel)
    }

    pub fn select(&mut self, i: usize) -> bool {
        let i = i.min(self.rows.len().saturating_sub(1));
        std::mem::replace(&mut self.sel, i) != i
    }

    pub fn files(&self) -> Vec<usize> {
        let Some(row) = self.selected() else { return Vec::new() };
        if let Some(i) = row.change {
            return vec![i];
