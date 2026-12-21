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
        }
        rows(&self.changes, &HashSet::new())
            .into_iter()
            .filter_map(|r| r.change)
            .filter(|&i| row.contains(&self.changes[i].path))
            .collect()
    }

    pub fn expand(&mut self, expanded: bool) -> Nav {
        let Some(row) = self.selected() else { return Nav::Stay };
        if row.is_dir() && row.expanded != expanded {
            let path = row.path.clone();
            if expanded {
                self.collapsed.remove(&path);
            } else {
                self.collapsed.insert(path.clone());
            }
            self.rebuild(Some(path));
            return Nav::Moved;
        }
        if expanded {
            return if row.is_dir() { Nav::Stay } else { Nav::OpenFile };
        }
        let depth = row.depth;
        match self.rows[..self.sel].iter().rposition(|r| r.depth < depth) {
            Some(parent) if depth > 0 => {
                self.sel = parent;
                Nav::Moved
            }
            _ => Nav::AtRoot,
        }
    }
}

pub fn sorts_before(a: &str, b: &str) -> bool {
    sort_keys(a).lt(sort_keys(b))
}

fn sort_keys(path: &str) -> impl Iterator<Item = (bool, String)> {
    let dirs = path.matches('/').count();
    path.split('/').enumerate().map(move |(i, part)| if i < dirs { (false, part.to_string()) } else { (true, part.to_lowercase()) })
}

fn rows(changes: &[Change], collapsed: &HashSet<String>) -> Vec<Row> {
    let mut root = Dir::default();
    for (i, change) in changes.iter().enumerate() {
        let mut parts: Vec<&str> = change.path.split('/').collect();
        let file = parts.pop().unwrap_or_default();
        let mut dir = &mut root;
        for part in parts {
            dir = dir.dirs.entry(part.to_string()).or_default();
        }
        dir.files.push((file.to_string(), i));
    }
    if changes.is_empty() {
        return Vec::new();
    }
    let expanded = !collapsed.contains("");
    let mut out = vec![Row { depth: 0, name: "/".into(), path: String::new(), change: None, expanded }];
    if expanded {
        flatten(&root, "", 1, changes, collapsed, &mut out);
    }
    out
}

fn flatten(dir: &Dir, prefix: &str, depth: usize, changes: &[Change], collapsed: &HashSet<String>, out: &mut Vec<Row>) {
    for (name, child) in &dir.dirs {
        let path = format!("{prefix}{name}");
        let expanded = !collapsed.contains(&path);
        out.push(Row { depth, name: format!("{name}/"), path: path.clone(), change: None, expanded });
        if expanded {
            flatten(child, &format!("{path}/"), depth + 1, changes, collapsed, out);
        }
    }
    let mut files = dir.files.clone();
    files.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
    for (name, i) in files {
        out.push(Row { depth, name, path: changes[i].path.clone(), change: Some(i), expanded: false });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorts_paths_like_the_tree_shows_them() {
        let paths = ["README.md", "b/z.rs", "a.txt", "b/a/deep.rs", "Zed/x", "b/B.rs", "b/a.rs", "abc/x", ".gitignore"];
        let tree = TreeView::new(paths.map(|path| Change { path: path.into(), ..Default::default() }).to_vec());
        let shown: Vec<&str> = tree.files().into_iter().map(|i| paths[i]).collect();
        assert_eq!(shown.len(), paths.len());
        for (i, a) in shown.iter().enumerate() {
            for (j, b) in shown.iter().enumerate() {
                assert_eq!(sorts_before(a, b), i < j, "{a} {b}");
            }
        }
    }
}
