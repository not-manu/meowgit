use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};

use anyhow::Result;
use gix::ObjectId;
use gix::hashtable::{HashMap, hash_map};
use gix::objs::FindExt;
use gix::objs::tree::EntryKind;
use gix::traverse::commit::ParentIds;

use crate::git::{Commit, Kind, Repo};
use crate::search::in_commit;

const ROWS_AHEAD: usize = 256;
const HELPERS: usize = 4;
const CHUNKS_AHEAD: usize = 2;
const FIRST_CHUNK: usize = 16;
const LARGEST_CHUNK: usize = 256;
const MISSES_BEFORE_HELP: usize = 64;
const MISSES_BEFORE_MOVING: usize = 1024;
const LONGEST_SIDE_BRANCH: usize = 32;

pub struct Row {
    pub commit: Commit,
    pub path: Arc<str>,
}

pub struct Walk {
    pub rows: Receiver<Result<Row>>,
    stop: Arc<AtomicBool>,
}

impl Drop for Walk {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Repo {
    pub fn history(&self, start: ObjectId, path: &str, term: &str) -> Walk {
        let (path, term) = (path.to_string(), term.to_string());
        self.walk(move |repo, stopped, tx| {
            Walker::new(repo, start, &path)?.run(stopped, |row| !in_commit(&row.commit, &term) || tx.send(Ok(row)).is_ok())
        })
    }

    pub fn find_commits(&self, start: ObjectId, term: &str) -> Walk {
        let term = term.to_string();
        self.walk(move |repo, stopped, tx| {
            for id in repo.newest_first(start)? {
                let commit = repo.describe(id?)?;
                if stopped.load(Ordering::Relaxed) || (in_commit(&commit, &term) && tx.send(Ok(Row { commit, path: "".into() })).is_err()) {
                    break;
                }
            }
            Ok(())
        })
    }

    fn walk(&self, work: impl FnOnce(&Repo, &AtomicBool, &SyncSender<Result<Row>>) -> Result<()> + Send + 'static) -> Walk {
        let (tx, rows) = sync_channel(ROWS_AHEAD);
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        self.spawn(move |repo| {
            if let Err(e) = work(&repo, &stopped, &tx) {
                let _ = tx.send(Err(e));
            }
        });
        Walk { rows, stop }
    }

    pub fn head(&self) -> Option<ObjectId> {
        self.repo.head_id().ok().map(|id| id.detach())
    }

    pub fn has_path(&self, commit: ObjectId, path: &str) -> bool {
        let mut trees = Trees::new(self.repo.clone(), Vec::new(), path);
        trees.commit(commit).and_then(|c| trees.entry(c.tree)).is_ok_and(|entry| entry.is_some())
    }

    fn renamed_from(&self, parent: ObjectId, commit: ObjectId, path: &str) -> Result<Option<String>> {
        let tree = |id| anyhow::Ok(self.repo.find_commit(id)?.tree()?);
        let options = gix::diff::Options::default().with_rewrites(Some(Default::default()));
        let changes = self.tree_changes(Some(&tree(parent)?), &tree(commit)?, Some(options))?;
        Ok(changes.into_iter().find(|c| c.path == path && c.staged == Some(Kind::Renamed)).and_then(|c| c.from))
    }
}

type Entry = Option<(EntryKind, ObjectId)>;

struct Bare {
    id: ObjectId,
    tree: ObjectId,
    parents: ParentIds,
    time: i64,
}

struct Node {
    entry: Entry,
    parents: ParentIds,
    time: i64,
    queued: bool,
}

impl Node {
    fn new(bare: Bare, entry: Entry) -> (ObjectId, Node) {
        (bare.id, Node { entry, parents: bare.parents, time: bare.time, queued: false })
    }
}

struct Trees {
    repo: gix::Repository,
    parts: Vec<String>,
    shallow: Vec<ObjectId>,
    subtrees: HashMap<ObjectId, Entry>,
    buf: Vec<u8>,
}

impl Trees {
    fn new(repo: gix::Repository, shallow: Vec<ObjectId>, path: &str) -> Self {
        let parts = path.split('/').filter(|p| !p.is_empty()).map(String::from).collect();
        Trees { repo, parts, shallow, subtrees: HashMap::default(), buf: Vec::new() }
    }

    fn commit(&mut self, id: ObjectId) -> Result<Bare> {
        let commit = self.repo.objects.find_commit(&id, &mut self.buf)?;
        let parents = if self.shallow.contains(&id) { ParentIds::new() } else { commit.parents().collect() };
        let time = commit.committer()?.seconds();
        Ok(Bare { id, tree: commit.tree(), parents, time })
    }

    fn entry(&mut self, tree: ObjectId) -> Result<Entry> {
        let mut found = Some((EntryKind::Tree, tree));
        let mut passed = Vec::new();
        for (depth, part) in self.parts.iter().enumerate() {
            let Some((EntryKind::Tree, id)) = found else {
                found = None;
                break;
            };
            if depth > 0 {
                if let Some(known) = self.subtrees.get(&id) {
                    found = *known;
                    break;
                }
                passed.push(id);
            }
            found = None;
            for entry in self.repo.objects.find_tree_iter(&id, &mut self.buf)? {
                let entry = entry?;
                if entry.filename == part.as_str() {
                    found = Some((entry.mode.kind(), entry.oid.to_owned()));
                    break;
                }
            }
        }
        self.subtrees.extend(passed.into_iter().map(|id| (id, found)));
        Ok(found)
    }

    fn chunk(&mut self, commits: Vec<Bare>) -> Result<Chunk> {
        let reached = commits.last().map_or(i64::MIN, |bare| bare.time);
        let mut nodes = Vec::with_capacity(commits.len());
        for bare in commits {
            let entry = self.entry(bare.tree)?;
            nodes.push(Node::new(bare, entry));
        }
        for i in 1..nodes.len() {
            let merge: &Node = &nodes[i - 1].1;
            if merge.entry != nodes[i].1.entry {
                for side in merge.parents.clone().into_iter().skip(1) {
                    self.side_branch(side, &mut nodes)?;
                }
            }
        }
        Ok(Chunk { nodes, reached })
    }

    fn side_branch(&mut self, mut next: ObjectId, nodes: &mut Vec<(ObjectId, Node)>) -> Result<()> {
        for _ in 0..LONGEST_SIDE_BRANCH {
            let bare = self.commit(next)?;
            let &[parent] = bare.parents.as_slice() else { break };
            next = parent;
            let entry = self.entry(bare.tree)?;
            nodes.push(Node::new(bare, entry));
        }
        Ok(())
    }
}

struct Chunk {
    nodes: Vec<(ObjectId, Node)>,
    reached: i64,
}

struct Spine {
    trail: usize,
    helpers: Vec<Receiver<Chunk>>,
    turn: usize,
    reached: i64,
}

impl Spine {
    fn new(repo: &Repo, trail: usize, path: &str, start: ObjectId) -> Self {
        let (shared, shallow) = (repo.repo.clone().into_sync(), repo.shallow());
        let (jobs, helpers): (Vec<_>, Vec<_>) = (0..HELPERS)
            .map(|_| {
                let (job_tx, job_rx) = sync_channel::<Vec<Bare>>(CHUNKS_AHEAD);
                let (tx, rx) = sync_channel(CHUNKS_AHEAD);
                let (shared, shallow, path) = (shared.clone(), shallow.clone(), path.to_string());
                std::thread::spawn(move || {
                    let mut trees = Trees::new(shared.to_thread_local(), shallow, &path);
                    for commits in job_rx {
                        let Ok(chunk) = trees.chunk(commits) else { break };
                        if tx.send(chunk).is_err() {
                            break;
                        }
                    }
                });
                (job_tx, rx)
            })
            .unzip();
        std::thread::spawn(move || scout(Trees::new(shared.to_thread_local(), shallow, ""), start, &jobs));
        Spine { trail, helpers, turn: 0, reached: i64::MAX }
    }

    fn next(&mut self) -> Option<Vec<(ObjectId, Node)>> {
        let chunk = self.helpers[self.turn].recv().ok()?;
        self.turn = (self.turn + 1) % self.helpers.len();
        self.reached = chunk.reached;
        Some(chunk.nodes)
    }
}

fn scout(mut trees: Trees, start: ObjectId, jobs: &[SyncSender<Vec<Bare>>]) {
    let (mut next, mut size) = (Some(start), FIRST_CHUNK);
    for job in jobs.iter().cycle() {
        let mut chunk = Vec::with_capacity(size);
        while let Some(bare) = next.filter(|_| chunk.len() < size).and_then(|id| trees.commit(id).ok()) {
            next = bare.parents.first().copied();
            chunk.push(bare);
        }
        if chunk.is_empty() || job.send(chunk).is_err() {
            return;
        }
        size = (size * 2).min(LARGEST_CHUNK);
    }
}

struct Trail {
    path: Arc<str>,
    trees: Trees,
    nodes: HashMap<ObjectId, Node>,
    misses: usize,
}

struct Walker<'a> {
    repo: &'a Repo,
    trails: Vec<Trail>,
    spine: Option<Spine>,
    queue: BinaryHeap<(i64, Reverse<usize>, usize, ObjectId)>,
    pushed: usize,
}

impl<'a> Walker<'a> {
    fn new(repo: &'a Repo, start: ObjectId, path: &str) -> Result<Self> {
        let mut walker = Walker { repo, trails: Vec::new(), spine: None, queue: BinaryHeap::new(), pushed: 0 };
        let trail = walker.trail(path);
        walker.push(trail, start)?;
        Ok(walker)
    }

    fn trail(&mut self, path: &str) -> usize {
        if let Some(i) = self.trails.iter().position(|t| &*t.path == path) {
            return i;
        }
        self.trails.push(Trail { path: path.into(), trees: Trees::new(self.repo.repo.clone(), self.repo.shallow(), path), nodes: HashMap::default(), misses: 0 });
        self.trails.len() - 1
    }

    fn push(&mut self, trail: usize, id: ObjectId) -> Result<()> {
        let node = self.node(trail, id)?;
        let time = node.time;
        if !std::mem::replace(&mut node.queued, true) {
            self.pushed += 1;
            self.queue.push((time, Reverse(self.pushed), trail, id));
        }
        Ok(())
    }

    fn node(&mut self, index: usize, id: ObjectId) -> Result<&mut Node> {
        let trail = &mut self.trails[index];
        if !trail.nodes.contains_key(&id) {
            let bare = trail.trees.commit(id)?;
            let helped = self.spine.as_ref().is_some_and(|s| s.trail == index);
            if trail.misses >= if helped { MISSES_BEFORE_MOVING } else { MISSES_BEFORE_HELP } {
                trail.misses = 0;
                self.spine = Some(Spine::new(self.repo, index, &trail.path, id));
            }
            while let Some(spine) = self.spine.as_mut().filter(|s| s.trail == index && s.reached >= bare.time) {
                match spine.next() {
                    Some(nodes) => {
                        trail.misses = 0;
                        nodes.into_iter().for_each(|(id, node)| _ = trail.nodes.entry(id).or_insert(node));
                    }
                    None => self.spine = None,
                }
            }
            if let hash_map::Entry::Vacant(slot) = trail.nodes.entry(id) {
                let entry = trail.trees.entry(bare.tree)?;
                slot.insert(Node::new(bare, entry).1);
                trail.misses += 1;
            }
        }
        Ok(trail.nodes.get_mut(&id).expect("just added"))
    }

    fn run(mut self, stop: &AtomicBool, mut found: impl FnMut(Row) -> bool) -> Result<()> {
        while let Some((.., trail, id)) = self.queue.pop() {
            if stop.load(Ordering::Relaxed) {
                break;
            }
            let node = self.node(trail, id)?;
            let (entry, parents) = (node.entry, node.parents.clone());
            let mut changed = Vec::with_capacity(parents.len());
            let mut same = None;
            for &parent in &parents {
                let before = self.node(trail, parent)?.entry;
                if before == entry {
                    same = Some(parent);
                    break;
                }
                changed.push((parent, before));
            }
            if let Some(parent) = same {
                self.push(trail, parent)?;
                continue;
            }
            if (entry.is_some() || !parents.is_empty()) && !found(Row { commit: self.repo.describe(id)?, path: self.trails[trail].path.clone() }) {
                break;
            }
            let is_file = entry.is_some_and(|(kind, _)| kind != EntryKind::Tree);
            for (parent, before) in changed {
                let from = if is_file && before.is_none() { self.repo.renamed_from(parent, id, &self.trails[trail].path)? } else { None };
                let trail = from.map_or(trail, |path| self.trail(&path));
                self.push(trail, parent)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::tests::Fixture;

    const TEXT: &str = "one\ntwo\nthree\nfour\nfive\nsix\nseven\neight\n";

    fn rows(f: &Fixture, start: ObjectId, path: &str) -> Vec<(ObjectId, String)> {
        f.repo.history(start, path, "").rows.iter().map(|row| row.unwrap()).map(|row| (row.commit.id, row.path.to_string())).collect()
    }

    fn ids(f: &Fixture, path: &str) -> Vec<ObjectId> {
        rows(f, f.repo.head().unwrap(), path).into_iter().map(|(id, _)| id).collect()
    }

    fn log(f: &Fixture, path: &str) -> Vec<ObjectId> {
        let out = std::process::Command::new("git").arg("-C").arg(&f.dir).args(["log", "--format=%H", "--", path]).output().unwrap();
        String::from_utf8(out.stdout).unwrap().lines().map(|line| ObjectId::from_hex(line.as_bytes()).unwrap()).collect()
    }

    fn remove(f: &Fixture, path: &str) -> ObjectId {
        std::fs::remove_file(f.dir.join(path)).unwrap();
        f.commit(&[])
    }

    fn merge(f: &Fixture, branch: &str) -> ObjectId {
        f.git(&["merge", "--quiet", "--no-ff", "-m", "merge", branch]);
        f.repo.head().unwrap()
    }

    fn named<const N: usize>(rows: [(ObjectId, &str); N]) -> Vec<(ObjectId, String)> {
        rows.map(|(id, path)| (id, path.to_string())).to_vec()
    }

    #[test]
    fn lists_only_commits_that_touch_the_path_down_to_the_root() {
        let f = Fixture::new("history-plain");
        let root = f.commit(&[("a.txt", "1"), ("src/deep/b.txt", "1"), ("src/c.txt", "1")]);
        let b = f.commit(&[("src/deep/b.txt", "2")]);
        let c = f.commit(&[("src/c.txt", "2")]);
        assert_eq!(ids(&f, "a.txt"), [root]);
        assert_eq!(ids(&f, "src/deep/b.txt"), [b, root]);
        assert_eq!(ids(&f, "src/deep"), [b, root]);
        assert_eq!(ids(&f, "src"), [c, b, root]);
        assert_eq!(ids(&f, ""), [c, b, root]);
        assert_eq!(rows(&f, b, "src/c.txt"), named([(root, "src/c.txt")]));
        assert!(ids(&f, "src/deep/b.txt/x").is_empty());
        assert!(f.repo.has_path(c, "src/deep") && f.repo.has_path(c, "a.txt") && !f.repo.has_path(c, "src/a.txt"));
    }

    #[test]
    fn finds_commits_by_message_author_or_hash() {
        let f = Fixture::new("history-find");
        let commit = |path: &str, author: &str, message: &str| {
            std::fs::write(f.dir.join(path), message).unwrap();
            f.git(&["add", "-A"]);
            f.git(&["commit", "--quiet", "--allow-empty", "--author", author, "-m", message]);
            f.repo.head().unwrap()
        };
        let first = commit("a.txt", "Ada <ada@example.com>", "Add the scrollbar");
        let second = commit("b.txt", "Bob <bob@example.com>", "fix typo\n\nin the scrollbar docs");
        f.git(&["commit", "--quiet", "--allow-empty", "-m", "v1.0"]);
        let empty = f.repo.head().unwrap();
        let find = |term: &str| f.repo.find_commits(empty, term).rows.iter().map(|row| row.unwrap().commit.id).collect::<Vec<_>>();
        assert_eq!(find(""), [empty, second, first]);
        assert_eq!(find("scrollbar"), [second, first]);
        assert_eq!((find("add"), find("Fix"), find("nothing")), (vec![first], vec![], vec![]));
        assert_eq!((find("ada"), find("bob@"), find("v1")), (vec![first], vec![second], vec![empty]));
        assert_eq!(find(&first.to_string()[..7].to_uppercase()), [first]);
        assert_eq!(find(&first.to_string()[..7]), [first]);
        let within: Vec<ObjectId> = f.repo.history(empty, "b.txt", "scrollbar").rows.iter().map(|row| row.unwrap().commit.id).collect();
        assert_eq!(within, [second]);
    }

    #[test]
    fn follows_renames_and_keeps_the_old_path_on_older_rows() {
        let f = Fixture::new("history-rename");
        let root = f.commit(&[("old.txt", TEXT), ("other.txt", "x")]);
        let edit = f.commit(&[("old.txt", &TEXT.replace("two", "2"))]);
        f.git(&["mv", "old.txt", "new.txt"]);
        let renamed = f.commit(&[("new.txt", &TEXT.replace("two", "2").replace("six", "6"))]);
        let last = f.commit(&[("new.txt", &TEXT.replace("six", "6"))]);
        assert_eq!(rows(&f, last, "new.txt"), named([(last, "new.txt"), (renamed, "new.txt"), (edit, "old.txt"), (root, "old.txt")]));
        assert_eq!(ids(&f, "old.txt"), [renamed, edit, root]);
        assert_eq!(log(&f, "old.txt"), [renamed, edit, root]);
    }

    #[test]
    fn follows_each_side_of_a_merge_under_its_own_name() {
        let f = Fixture::new("history-rename-merge");
        let root = f.commit(&[("old.txt", TEXT)]);
        f.git(&["branch", "side"]);
        f.git(&["mv", "old.txt", "new.txt"]);
        let renamed = f.commit(&[]);
        let main = f.commit(&[("new.txt", &TEXT.replace("one", "1"))]);
        f.git(&["checkout", "--quiet", "side"]);
        let side = f.commit(&[("old.txt", &TEXT.replace("eight", "8"))]);
        f.git(&["checkout", "--quiet", "-"]);
        let merged = merge(&f, "side");
        let mut found = rows(&f, merged, "new.txt");
        assert_eq!(found[0].0, merged);
        found.sort();
        let mut expected = named([(merged, "new.txt"), (main, "new.txt"), (renamed, "new.txt"), (side, "old.txt"), (root, "old.txt")]);
        expected.sort();
        assert_eq!(found, expected);
    }

    #[test]
    fn simplifies_merges_like_git() {
        let f = Fixture::new("history-merge");
        f.commit(&[("a.txt", TEXT), ("b.txt", "1")]);
        f.git(&["branch", "side"]);
        f.commit(&[("a.txt", &TEXT.replace("one", "1"))]);
        f.git(&["checkout", "--quiet", "side"]);
        f.commit(&[("a.txt", &TEXT.replace("eight", "8")), ("b.txt", "2")]);
        f.git(&["checkout", "--quiet", "-"]);
        let both = merge(&f, "side");
        f.git(&["checkout", "--quiet", "-b", "ours"]);
        let dropped = f.commit(&[("b.txt", "3")]);
        f.git(&["checkout", "--quiet", "-"]);
        f.commit(&[("c.txt", "1")]);
        f.git(&["merge", "--quiet", "--no-ff", "-m", "merge", "-s", "ours", "ours"]);
        assert!(ids(&f, "a.txt").contains(&both));
        assert!(!ids(&f, "b.txt").contains(&both) && !ids(&f, "b.txt").contains(&dropped));
        for path in ["a.txt", "b.txt", "c.txt", ""] {
            assert_eq!(ids(&f, path), log(&f, if path.is_empty() { "." } else { path }), "{path}");
        }
    }

    #[test]
    fn sees_deletes_mode_changes_and_a_file_becoming_a_folder() {
        use std::os::unix::fs::PermissionsExt;
        let f = Fixture::new("history-kinds");
        let root = f.commit(&[("a.txt", TEXT), ("run.sh", "x"), ("thing", "y")]);
        let gone = remove(&f, "a.txt");
        std::fs::set_permissions(f.dir.join("run.sh"), std::fs::Permissions::from_mode(0o755)).unwrap();
        let mode = f.commit(&[]);
        std::fs::remove_file(f.dir.join("thing")).unwrap();
        let folder = f.commit(&[("thing/inner.txt", "z")]);
        assert_eq!(ids(&f, "a.txt"), [gone, root]);
        let again = f.commit(&[("a.txt", "a new start")]);
        assert_eq!(ids(&f, "a.txt"), [again, gone, root]);
        assert_eq!(ids(&f, "run.sh"), [mode, root]);
        assert_eq!(ids(&f, "thing"), [folder, root]);
        for path in ["a.txt", "run.sh", "thing"] {
            assert_eq!(ids(&f, path), log(&f, path));
        }
    }

    #[test]
    fn stops_at_the_edge_of_a_shallow_clone() {
        let f = Fixture::new("history-shallow");
        f.commit(&[("a.txt", "1")]);
        let edge = f.commit(&[("a.txt", "2")]);
        f.commit(&[("b.txt", "1")]);
        std::fs::write(f.dir.join(".git/shallow"), format!("{edge}\n")).unwrap();
        assert_eq!(ids(&f, "a.txt"), [edge]);
        assert_eq!(f.repo.commit_changes(edge).unwrap()[0].staged, Some(Kind::Added));
    }

    #[test]
    fn helpers_find_the_same_commits_on_a_long_history() {
        let f = Fixture::new("history-long");
        let mut script = String::from("blob\nmark :1\ndata 2\n0\n\n");
        let mut mark = 1;
        for i in 1..1500 {
            let (blob, commit) = (mark + 1, mark + 2);
            let path = if i % 7 == 0 { "dir/a.txt" } else { "b.txt" };
            let merge = if i % 50 == 0 { format!("merge :{}\n", mark - 60) } else { String::new() };
            script += &format!("blob\nmark :{blob}\ndata 5\n{i:04}\n\ncommit refs/heads/long\nmark :{commit}\ncommitter t <t@e> {} +0000\ndata 1\nx\n{merge}M 100644 :{blob} {path}\n\n", 1_700_000_000 + i * 60);
            mark = commit;
        }
        std::fs::write(f.dir.join("stream"), script).unwrap();
        let input = std::fs::File::open(f.dir.join("stream")).unwrap();
        assert!(std::process::Command::new("git").arg("-C").arg(&f.dir).args(["fast-import", "--quiet"]).stdin(input).status().unwrap().success());
        f.git(&["symbolic-ref", "HEAD", "refs/heads/long"]);
        for path in ["dir/a.txt", "dir", "b.txt"] {
            assert_eq!(ids(&f, path), log(&f, path), "{path}");
        }
    }
}
