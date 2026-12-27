use std::collections::{BTreeMap, HashSet};

use crate::git::Change;

#[derive(Default)]
struct Dir {
    dirs: BTreeMap<String, Dir>,
    files: Vec<(String, usize)>,
}

pub struct Row {
    pub depth: usize,
    pub guide: String,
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
            None => within(path, &self.path),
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

    pub fn set_changes(&mut self, changes: Vec<Change>) -> bool {
        let selected = self.selected().map(|r| r.path.clone());
        self.changes = changes;
        self.rebuild(selected)
    }

    fn rebuild(&mut self, selected: Option<String>) -> bool {
        self.rows = rows(&self.changes, &self.collapsed);
        let kept = selected.and_then(|path| self.rows.iter().position(|r| within(&r.path, &path)));
        self.sel = kept.unwrap_or(self.sel.min(self.rows.len().saturating_sub(1)));
        kept.is_some()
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

pub fn within(path: &str, dir: &str) -> bool {
    dir.is_empty() || path.strip_prefix(dir).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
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
    let mut out = vec![Row { depth: 0, guide: String::new(), name: "/".into(), path: String::new(), change: None, expanded }];
    if expanded {
        flatten(&root, "", 1, "", changes, collapsed, &mut out);
    }
    out
}

fn flatten(dir: &Dir, prefix: &str, depth: usize, stem: &str, changes: &[Change], collapsed: &HashSet<String>, out: &mut Vec<Row>) {
    let mut left = dir.dirs.len() + dir.files.len();
    let mut guides = || {
        left -= 1;
        let (branch, below) = match (depth, left) {
            (1, _) => ("  ", "  "),
            (_, 0) => ("└ ", "  "),
            _ => ("├ ", "│ "),
        };
        (format!("{stem}{branch}"), format!("{stem}{below}"))
    };
    for (name, child) in &dir.dirs {
        let (guide, stem) = guides();
        let (path, child) = join(format!("{prefix}{name}"), child, collapsed);
        let expanded = !collapsed.contains(&path);
        out.push(Row { depth, guide, name: format!("{}/", &path[prefix.len()..]), path: path.clone(), change: None, expanded });
        if expanded {
            flatten(child, &format!("{path}/"), depth + 1, &stem, changes, collapsed, out);
        }
    }
    let mut files = dir.files.clone();
    files.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
    for (name, i) in files {
        out.push(Row { depth, guide: guides().0, name, path: changes[i].path.clone(), change: Some(i), expanded: false });
    }
}

fn join<'a>(mut path: String, mut dir: &'a Dir, collapsed: &HashSet<String>) -> (String, &'a Dir) {
    while dir.files.is_empty()
        && dir.dirs.len() == 1
        && !collapsed.contains(&path)
        && let Some((name, only)) = dir.dirs.first_key_value()
    {
        path = format!("{path}/{name}");
        dir = only;
    }
    (path, dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn changes(paths: &[&str]) -> Vec<Change> {
        paths.iter().map(|&path| Change { path: path.into(), ..Default::default() }).collect()
    }

    fn shown(tree: &TreeView) -> Vec<String> {
        tree.rows.iter().map(|r| format!("{}{}", r.guide, r.name)).collect()
    }

    #[test]
    fn folders_with_one_folder_inside_share_a_row() {
        let mut tree = TreeView::new(changes(&["apps/web/src/layout.tsx"]));
        assert_eq!(shown(&tree), ["/", "  apps/web/src/", "  └ layout.tsx"]);
        tree.select(1);
        assert!(matches!(tree.expand(false), Nav::Moved));
        assert_eq!(shown(&tree), ["/", "  apps/web/src/"]);
        assert!(matches!(tree.expand(true), Nav::Moved));
        tree.select(2);
        assert!(matches!(tree.expand(false), Nav::Moved));
        assert_eq!(tree.sel, 1);
    }

    #[test]
    fn guides_end_at_the_last_thing_in_a_folder() {
        let tree = TreeView::new(changes(&["src/app/a.rs", "src/app/b.rs", "src/ui/c.rs", "src/z.rs", "docs/d.md", "README.md"]));
        let want = ["/", "  docs/", "  └ d.md", "  src/", "  ├ app/", "  │ ├ a.rs", "  │ └ b.rs", "  ├ ui/", "  │ └ c.rs", "  └ z.rs", "  README.md"];
        assert_eq!(shown(&tree), want);
        let tree = TreeView::new(changes(&["src/a/x.rs", "src/b/y.rs"]));
        assert_eq!(shown(&tree), ["/", "  src/", "  ├ a/", "  │ └ x.rs", "  └ b/", "    └ y.rs"]);
    }

    #[test]
    fn the_selected_folder_stays_selected_as_rows_join_and_split() {
        let mut tree = TreeView::new(changes(&["a.rs", "lib/x.rs", "src/app/b.rs", "src/c.rs"]));
        tree.select(3);
        assert_eq!(tree.selected().unwrap().path, "src");
        assert!(tree.set_changes(changes(&["src/app/b.rs"])));
        assert_eq!(tree.selected().unwrap().path, "src/app");
        assert!(tree.set_changes(changes(&["lib/x.rs", "src/app/b.rs", "src/c.rs"])));
        assert_eq!(tree.selected().unwrap().path, "src/app");
        assert!(!tree.set_changes(changes(&["lib/x.rs"])));
    }

    #[test]
    fn a_closed_folder_stays_closed_when_its_parent_joins_it() {
        let mut tree = TreeView::new(changes(&["src/app/ui/b.rs", "src/c.rs"]));
        tree.collapsed.insert("src/app".into());
        tree.set_changes(changes(&["src/app/ui/b.rs"]));
        assert_eq!(shown(&tree), ["/", "  src/app/"]);
        tree.select(1);
        tree.expand(true);
        assert_eq!(shown(&tree), ["/", "  src/app/ui/", "  └ b.rs"]);
        assert_eq!(tree.sel, 1);
    }

    #[test]
    fn sorts_paths_like_the_tree_shows_them() {
        let paths = ["README.md", "b/z.rs", "a.txt", "b/a/deep.rs", "Zed/x", "b/B.rs", "b/a.rs", "abc/x", ".gitignore"];
        let tree = TreeView::new(changes(&paths));
        let shown: Vec<&str> = tree.files().into_iter().map(|i| paths[i]).collect();
        assert_eq!(shown.len(), paths.len());
        for (i, a) in shown.iter().enumerate() {
            for (j, b) in shown.iter().enumerate() {
                assert_eq!(sorts_before(a, b), i < j, "{a} {b}");
            }
        }
    }
}
