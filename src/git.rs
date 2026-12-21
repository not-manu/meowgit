use std::collections::{BTreeMap, HashSet};
use std::io::{Read, Seek, SeekFrom};
use std::ops::ControlFlow;
use std::path::PathBuf;

use anyhow::{Context, Result};
use gix::bstr::{BStr, ByteSlice};
use gix::index::entry::{Flags, Mode, Stat};
use gix::objs::tree::EntryKind;
use gix::status::index_worktree::iter::Summary;

use crate::highlight;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Added,
    Modified,
    Deleted,
    TypeChange,
    Conflict,
    Untracked,
    Renamed,
    Copied,
}

impl Kind {
    pub fn letter(self) -> char {
        match self {
            Kind::Added => 'A',
            Kind::Modified => 'M',
            Kind::Deleted => 'D',
            Kind::TypeChange => 'T',
            Kind::Conflict => 'U',
            Kind::Untracked => '?',
            Kind::Renamed => 'R',
            Kind::Copied => 'C',
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Change {
    pub path: String,
    pub staged: Option<Kind>,
    pub unstaged: Option<Kind>,
    pub from: Option<String>,
    pub blobs: [Option<gix::ObjectId>; 2],
}

impl Change {
    pub fn label(&self) -> String {
        match &self.from {
            Some(from) => format!("{from} → {}", self.path),
            None => self.path.clone(),
        }
    }
}

pub struct Branch {
    pub name: String,
    pub current: bool,
    pub time: i64,
    pub track: Option<(usize, usize)>,
}

pub enum Push {
    Idle,
    Running(String),
    Failed(String),
}

#[derive(Clone, Copy, Default)]
pub struct Shortstat {
    pub files: u32,
    pub adds: u32,
    pub dels: u32,
}

pub struct Commit {
    pub id: gix::ObjectId,
    pub short: String,
    pub subject: String,
    pub message: String,
    pub author: String,
    pub email: String,
    pub time: i64,
    pub offset: i32,
    pub sync: Sync,
    pub parents: Vec<gix::ObjectId>,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Sync {
    Unpushed,
    Pushed,
    Merged,
}

#[derive(Default)]
pub struct SyncSets {
    unmerged: Option<HashSet<gix::ObjectId>>,
    unpushed: Option<HashSet<gix::ObjectId>>,
}

impl SyncSets {
    pub fn of(&self, id: &gix::ObjectId) -> Sync {
        match (&self.unmerged, &self.unpushed) {
            (Some(unmerged), _) if !unmerged.contains(id) => Sync::Merged,
            (_, Some(unpushed)) if !unpushed.contains(id) => Sync::Pushed,
            _ => Sync::Unpushed,
        }
    }
}

pub struct Overview {
    pub tags: std::collections::HashMap<gix::ObjectId, Vec<String>>,
    pub branches: Result<Vec<Branch>>,
    pub commits: Result<(Vec<Commit>, SyncSets)>,
}

pub struct Repo {
    pub repo: gix::Repository,
    index: gix::worktree::Index,
}

impl Repo {
    pub fn found() -> bool {
        std::env::current_dir().is_ok_and(|dir| gix::discover::upwards(&dir).is_ok())
    }

    pub fn discover() -> Result<Self> {
        let mut repo = Self::open()?;
        repo.index = repo.fresh_index()?;
        Ok(repo)
    }

    pub fn open() -> Result<Self> {
        let repo = gix::discover(std::env::current_dir()?).context("not a git repository")?;
        Ok(Self { index: empty_index(&repo), repo })
    }

    pub fn overview(&self, count: usize) -> Overview {
        Overview { tags: self.tags(), branches: self.branches(), commits: self.log(None, 0, count) }
    }

    pub fn spawn_overview(&self, count: usize) -> std::thread::JoinHandle<Overview> {
        self.spawn(move |repo| repo.overview(count))
    }

    pub fn warm_commit(&self, id: gix::ObjectId) {
        self.spawn(move |repo| {
            if let Ok(paths) = repo.changed_paths(id, MAX_WARM_FILES) {
                highlight::load_slowest(paths.iter().map(String::as_str));
            }
        });
    }

    pub fn spawn<T: Send + 'static>(&self, work: impl FnOnce(Repo) -> T + Send + 'static) -> std::thread::JoinHandle<T> {
        let shared = self.repo.clone().into_sync();
        std::thread::spawn(move || {
            let repo = shared.to_thread_local();
            work(Repo { index: empty_index(&repo), repo })
        })
    }

    fn fresh_index(&self) -> Result<gix::worktree::Index> {
        let index = self.repo.index_or_empty()?;
        if index.checksum() == index_checksum(&self.repo.index_path()) {
            return Ok(index);
        }
        Ok(gix::worktree::Index::new(self.repo.open_index()?.into()))
    }

    pub fn name(&self) -> String {
        self.workdir()
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    }

    pub fn branch(&self) -> String {
        match self.repo.head_name() {
            Ok(Some(name)) => name.shorten().to_string(),
            _ => self
                .repo
                .head_id()
                .map(|id| id.to_hex_with_len(7).to_string())
                .unwrap_or_else(|_| "HEAD".into()),
        }
    }

    fn workdir(&self) -> PathBuf {
        self.repo.workdir().map(PathBuf::from).unwrap_or_default()
    }

    pub fn status(&mut self, mut found: impl FnMut(&str)) -> Result<Vec<Change>> {
        use gix::status::Item;
        self.index = self.fresh_index()?;
        let iter = self
            .repo
            .status(gix::progress::Discard)?
            .index(self.index.clone().into())
            .untracked_files(gix::status::UntrackedFiles::Files)
            .index_worktree_rewrites(None)
            .tree_index_track_renames(gix::status::tree_index::TrackRenames::AsConfigured)
            .into_iter(Vec::new())?;
        let mut map: BTreeMap<String, Change> = BTreeMap::new();
        for item in iter {
            let item = item?;
            let path = item.location().to_str_lossy().into_owned();
            let (staged, kind) = match &item {
                Item::IndexWorktree(i) => {
                    let Some(summary) = i.summary() else { continue };
                    (false, worktree_kind(summary))
                }
                Item::TreeIndex(c) => (true, tree_kind(c)),
            };
            found(&path);
            let from = match &item {
                Item::TreeIndex(gix::diff::index::ChangeRef::Rewrite { source_location, .. }) => Some(source_location.to_str_lossy().into_owned()),
                _ => None,
            };
            let entry = map.entry(path.clone()).or_insert(Change { path, ..Default::default() });
            if from.is_some() {
                entry.from = from;
            }
            if staged {
                entry.staged = Some(kind);
            } else {
                entry.unstaged = Some(kind);
            }
        }
        Ok(map.into_values().collect())
    }

    pub fn stage(&mut self, paths: &[&str]) -> Result<()> {
        let (mut pipeline, _) = self.repo.filter_pipeline(None)?;
        let mut objects = Vec::with_capacity(paths.len());
        for path in paths {
            let obj = pipeline.worktree_file_to_object(path.as_bytes().as_bstr(), &self.index)?;
            let entry = match obj {
                Some((id, kind, _)) => {
                    let md = gix::index::fs::Metadata::from_path_no_follow(&self.workdir().join(path))?;
                    Some((Stat::from_fs(&md)?, id, mode(kind)))
                }
                None => None,
            };
            objects.push((*path, entry));
        }
        drop(pipeline);
        self.replace(objects)
    }

    pub fn unstage(&mut self, paths: &[&str]) -> Result<()> {
        let tree = self.repo.head_tree().ok();
        let mut objects = Vec::with_capacity(paths.len());
        for path in paths {
            let entry = match &tree {
                Some(tree) => tree
                    .lookup_entry_by_path(path)?
                    .map(|e| (Stat::default(), e.object_id(), mode(e.mode().kind()))),
                None => None,
            };
            objects.push((*path, entry));
        }
        drop(tree);
        self.replace(objects)
    }

    fn replace(&mut self, objects: Vec<(&str, Option<(Stat, gix::ObjectId, Mode)>)>) -> Result<()> {
        let mut index = self.fresh_index()?.into_owned_or_cloned();
        let targets: Vec<&BStr> = objects.iter().map(|(p, _)| p.as_bytes().as_bstr()).collect();
        index.remove_entries(|_, path, _| targets.contains(&path));
        for (path, entry) in &objects {
            if let Some((stat, id, mode)) = entry {
                index.dangerously_push_entry(*stat, *id, Flags::empty(), *mode, path.as_bytes().as_bstr());
            }
        }
        index.sort_entries();
        index.write(Default::default(), Default::default())?;
        self.index = gix::worktree::Index::new(index.into());
        Ok(())
    }

    fn git(&self, args: &[&str]) -> Result<()> {
        run_git(&self.workdir(), args)
    }

    pub fn git_dir(&self) -> PathBuf {
        self.repo.git_dir().to_path_buf()
    }

    fn push_dir(&self) -> PathBuf {
        self.git_dir().join("mg-push")
    }

    pub fn tags(&self) -> std::collections::HashMap<gix::ObjectId, Vec<String>> {
        let mut tags: std::collections::HashMap<gix::ObjectId, Vec<String>> = Default::default();
        let Ok(refs) = self.repo.references() else { return tags };
        let Ok(iter) = refs.tags() else { return tags };
        for mut r in iter.filter_map(Result::ok) {
            let name = r.name().shorten().to_string();
            if let Ok(id) = r.peel_to_id() {
                tags.entry(id.detach()).or_default().push(name);
            }
        }
        for names in tags.values_mut() {
            names.sort();
        }
        tags
    }

    pub fn push(&self) -> Result<()> {
        use std::os::unix::process::CommandExt;
        if matches!(self.push_state(), Push::Running(_)) {
            anyhow::bail!("already pushing");
        }
        let dir = self.push_dir();
        std::fs::create_dir_all(&dir)?;
        for name in ["exit", "reported", "pid"] {
            let _ = std::fs::remove_file(dir.join(name));
        }
        std::fs::write(dir.join("branch"), self.branch())?;
        let log = std::fs::File::create(dir.join("log"))?;
        let script = "trap '' HUP
if git rev-parse --abbrev-ref @{u} >/dev/null 2>&1; then git push --quiet; else git push --quiet --set-upstream origin HEAD; fi
echo $? > \"$1/exit.tmp\" && mv \"$1/exit.tmp\" \"$1/exit\"
";
        let mut command = std::process::Command::new("sh");
        command
            .args(["-c", script, "sh"])
            .arg(&dir)
            .current_dir(self.workdir())
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("LC_ALL", "C")
            .stdin(std::process::Stdio::null())
            .stdout(log.try_clone()?)
            .stderr(log);
        unsafe {
            command.pre_exec(|| {
                libc::setsid();
                Ok(())
            });
        }
        let child = command.spawn()?;
        std::fs::write(dir.join("pid"), child.id().to_string())?;
        std::thread::spawn(move || {
            let mut child = child;
            child.wait()
        });
        Ok(())
    }

    pub fn push_state(&self) -> Push {
        let dir = self.push_dir();
        let read = |name: &str| std::fs::read_to_string(dir.join(name)).ok();
        let Some(exit) = read("exit") else {
            let alive = read("pid")
                .and_then(|p| p.trim().parse::<i32>().ok())
                .is_some_and(|pid| unsafe { libc::kill(pid, 0) } == 0);
            return if alive { Push::Running(read("branch").unwrap_or_default()) } else { Push::Idle };
        };
        let reported = std::fs::OpenOptions::new().write(true).create_new(true).open(dir.join("reported"));
        if exit.trim() == "0" || reported.is_err() {
            return Push::Idle;
        }
        Push::Failed(git_error(&read("log").unwrap_or_default()))
    }

    fn upstream_id(&self, name: &gix::refs::FullNameRef) -> Option<gix::ObjectId> {
        let upstream = self.repo.branch_remote_tracking_ref_name(name, gix::remote::Direction::Fetch)?.ok()?;
        Some(self.repo.find_reference(upstream.as_ref()).ok()?.into_fully_peeled_id().ok()?.detach())
    }

    fn only_in(&self, tip: gix::ObjectId, hidden: &[gix::ObjectId]) -> HashSet<gix::ObjectId> {
        self.repo
            .rev_walk([tip])
            .with_hidden(hidden.iter().copied())
            .all()
            .map(|walk| walk.filter_map(Result::ok).map(|info| info.id).take(10_000).collect())
            .unwrap_or_default()
    }

    pub fn github(&self) -> Option<String> {
        let remote = self.repo.find_remote("origin").ok()?;
        let url = remote.url(gix::remote::Direction::Fetch)?.to_bstring().to_string();
        let rest = url.split_once("://").map_or(url.as_str(), |(_, r)| r);
        let (host, path) = rest.split_once('/').filter(|(h, _)| !h.contains(':')).or_else(|| rest.split_once(':'))?;
        host.contains("github").then(|| path.trim_start_matches('/').trim_end_matches(".git").to_string())
    }

    fn track(&self, name: &gix::refs::FullNameRef, id: gix::ObjectId) -> Option<(usize, usize)> {
        let upstream = self.upstream_id(name)?;
        let count = |from: gix::ObjectId, hide: gix::ObjectId| {
            self.repo.rev_walk([from]).with_hidden([hide]).all().map_or(0, |walk| walk.count())
        };
        Some((count(id, upstream), count(upstream, id)))
    }

    pub fn shortstats(&self, branch: &str, limit: usize) -> std::sync::mpsc::Receiver<Vec<(gix::ObjectId, Shortstat)>> {
        let (tx, rx) = std::sync::mpsc::channel();
        let dir = self.workdir();
        let args = ["log", "--no-renames", "--format=%H", "--shortstat", &format!("-n{limit}"), branch].map(String::from);
        std::thread::spawn(move || {
            let Ok(out) = std::process::Command::new("git").arg("-C").arg(&dir).args(&args).output() else { return };
            let mut stats = Vec::new();
            for line in String::from_utf8_lossy(&out.stdout).lines() {
                if let Ok(id) = gix::ObjectId::from_hex(line.as_bytes()) {
                    stats.push((id, Shortstat::default()));
                } else if let Some((_, stat)) = stats.last_mut() {
                    for part in line.split(", ") {
                        let n = part.trim().split(' ').next().and_then(|n| n.parse().ok()).unwrap_or(0);
                        match part {
                            p if p.contains("file") => stat.files = n,
                            p if p.contains("insertion") => stat.adds = n,
                            p if p.contains("deletion") => stat.dels = n,
                            _ => {}
                        }
                    }
                }
            }
            let _ = tx.send(stats);
        });
        rx
    }

    pub fn pull(&self) -> std::thread::JoinHandle<Result<()>> {
        let dir = self.workdir();
        std::thread::spawn(move || run_git(&dir, &["pull", "--quiet"]))
    }

    pub fn commit(&self, message: &str) -> Result<()> {
        self.git(&["commit", "--quiet", "-m", message])
    }

    pub fn reword(&self, id: gix::ObjectId, message: &str) -> Result<()> {
        let head = self.repo.head_id()?.detach();
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(self.workdir())
            .args(["rev-list", "--topo-order", "--reverse", "--ancestry-path", &format!("{id}..{head}")])
            .stdin(std::process::Stdio::null())
            .output()?;
        if !out.status.success() {
            anyhow::bail!("{}", git_error(&String::from_utf8_lossy(&out.stderr)));
        }
        let mut todo = vec![id];
        for line in String::from_utf8_lossy(&out.stdout).lines() {
            todo.push(gix::ObjectId::from_hex(line.as_bytes())?);
        }
        let mut moved = std::collections::HashMap::new();
        for old in todo {
            let mut commit = self.repo.find_commit(old)?.decode()?.into_owned()?;
            if old == id {
                commit.message = message.into();
            }
            commit.parents = commit.parents.iter().map(|p| *moved.get(p).unwrap_or(p)).collect();
            commit.extra_headers.retain(|(key, _)| !key.starts_with(b"gpgsig"));
            moved.insert(old, self.repo.write_object(&commit)?.detach());
        }
        self.git(&["update-ref", "-m", "mg: reword", "HEAD", &moved[&head].to_string(), &head.to_string()])
    }

    pub fn discard(&self, changes: &[&Change], unstaged_only: bool) -> Result<()> {
        if unstaged_only {
            let tracked: Vec<&str> = changes
                .iter()
                .filter(|c| c.unstaged.is_some_and(|k| k != Kind::Untracked))
                .map(|c| c.path.as_str())
                .collect();
            if !tracked.is_empty() {
                self.git(&[&["restore", "--worktree", "--"], &tracked[..]].concat())?;
            }
            for change in changes.iter().filter(|c| c.unstaged == Some(Kind::Untracked)) {
                std::fs::remove_file(self.workdir().join(&change.path))?;
            }
            return Ok(());
        }
        let is_new = |c: &Change| c.unstaged == Some(Kind::Untracked) || c.staged == Some(Kind::Added);
        let tracked: Vec<&str> = changes.iter().filter(|c| !is_new(c)).map(|c| c.path.as_str()).collect();
        let staged_new: Vec<&str> =
            changes.iter().filter(|c| c.staged == Some(Kind::Added)).map(|c| c.path.as_str()).collect();
        if !tracked.is_empty() {
            self.git(&[&["restore", "--source=HEAD", "--staged", "--worktree", "--"], &tracked[..]].concat())?;
        }
        if !staged_new.is_empty() {
            self.git(&[&["rm", "--cached", "--quiet", "-f", "--"], &staged_new[..]].concat())?;
        }
        for change in changes.iter().filter(|c| is_new(c)) {
            let path = self.workdir().join(&change.path);
            if path.symlink_metadata().is_ok() {
                std::fs::remove_file(&path)?;
            }
        }
        Ok(())
    }

    pub fn branches(&self) -> Result<Vec<Branch>> {
        let current = self.repo.head_name().ok().flatten().map(|n| n.shorten().to_string());
        let mut out = Vec::new();
        for reference in self.repo.references()?.local_branches()? {
            let Ok(mut reference) = reference else { continue };
            let name = reference.name().shorten().to_string();
            let Ok(commit) = reference.peel_to_commit() else { continue };
            let time = commit.time().map_or(0, |t| t.seconds);
            let track = self.track(reference.name(), commit.id);
            out.push(Branch { current: current.as_deref() == Some(name.as_str()), name, time, track });
        }
        out.sort_by(|a, b| b.current.cmp(&a.current).then(b.time.cmp(&a.time)));
        Ok(out)
    }

    pub fn drop_commit(&self, id: gix::ObjectId, parent: gix::ObjectId) -> Result<()> {
        let dir = self.git_dir();
        if dir.join("rebase-merge").exists() || dir.join("rebase-apply").exists() {
            anyhow::bail!("a rebase is already in progress");
        }
        let (id, parent) = (id.to_string(), parent.to_string());
        let result = self.git(&["-c", "core.editor=true", "rebase", "--quiet", "--autostash", "--rebase-merges", "--onto", &parent, &id]);
        if result.is_err() {
            let _ = self.git(&["rebase", "--abort"]);
        }
        result.map_err(|e| anyhow::anyhow!("drop failed, nothing changed: {e}"))
    }

    pub fn switch(&self, branch: &str) -> Result<()> {
        self.git(&["switch", "--quiet", branch])
    }

    pub fn log(&self, branch: Option<&str>, skip: usize, limit: usize) -> Result<(Vec<Commit>, SyncSets)> {
        use gix::revision::walk::Sorting;
        let (current, head) = match branch {
            Some(name) => {
                let reference = self.repo.find_reference(format!("refs/heads/{name}").as_str())?;
                (Some(reference.name().to_owned()), reference.into_fully_peeled_id()?.detach())
            }
            None => match self.repo.head_id() {
                Ok(id) => (self.repo.head_name().ok().flatten(), id.detach()),
                Err(_) => return Ok(Default::default()),
            },
        };
        let walk = self.repo.rev_walk([head]).sorting(Sorting::ByCommitTime(Default::default())).all()?;
        let upstream = current.as_ref().and_then(|name| self.upstream_id(name.as_ref()));
        let mains: Vec<gix::ObjectId> = ["refs/remotes/origin/main", "refs/remotes/origin/master", "refs/heads/main", "refs/heads/master"]
            .into_iter()
            .filter(|name| current.as_ref().is_none_or(|c| c.as_bstr() != *name))
            .filter_map(|name| self.repo.find_reference(name).ok()?.into_fully_peeled_id().ok().map(|id| id.detach()))
            .collect();
        let sync = SyncSets { unmerged: (!mains.is_empty()).then(|| self.only_in(head, &mains)), unpushed: upstream.map(|u| self.only_in(head, &[u])) };
        let mut out = Vec::new();
        for info in walk.skip(skip).take(limit) {
            let commit = self.describe(info?.id)?;
            out.push(Commit { sync: sync.of(&commit.id), ..commit });
        }
        Ok((out, sync))
    }

    pub fn describe(&self, id: gix::ObjectId) -> Result<Commit> {
        let commit = self.repo.find_commit(id)?;
        let message = commit.message_raw_sloppy().to_str_lossy().trim_end().to_string();
        let author = commit.author()?;
        Ok(Commit {
            id,
            short: id.to_hex_with_len(7).to_string(),
            subject: message.lines().next().unwrap_or_default().to_string(),
            author: author.name.to_str_lossy().into_owned(),
            email: author.email.to_str_lossy().into_owned(),
            parents: commit.parent_ids().map(|p| p.detach()).collect(),
            time: author.time()?.seconds,
            offset: author.time()?.offset,
            sync: Sync::Unpushed,
            message,
        })
    }

    pub fn shallow(&self) -> Vec<gix::ObjectId> {
        self.repo.shallow_commits().ok().flatten().map_or(Vec::new(), |ids| ids.iter().copied().collect())
    }

    fn commit_trees(&self, id: gix::ObjectId) -> Result<(Option<gix::Tree<'_>>, gix::Tree<'_>)> {
        let commit = self.repo.find_commit(id)?;
        let parent = match commit.parent_ids().next().filter(|_| !self.shallow().contains(&id)) {
            Some(parent) => Some(parent.object()?.into_commit().tree()?),
            None => None,
        };
        Ok((parent, commit.tree()?))
    }

    fn changed_paths(&self, id: gix::ObjectId, limit: usize) -> Result<Vec<String>> {
        let (parent, tree) = self.commit_trees(id)?;
        let parent = parent.unwrap_or_else(|| self.repo.empty_tree());
        let mut paths = Vec::new();
        let _ = parent.changes()?.options(|o| _ = o.track_rewrites(None)).for_each_to_obtain_tree(&tree, |change| {
            if !change.entry_mode().is_tree() {
                paths.push(change.location().to_str_lossy().into_owned());
            }
            Ok(if paths.len() < limit { ControlFlow::Continue(()) } else { ControlFlow::Break(()) })
        });
        Ok(paths)
    }

    pub fn commit_changes(&self, id: gix::ObjectId) -> Result<Vec<Change>> {
        let (parent, tree) = self.commit_trees(id)?;
        self.tree_changes(parent.as_ref(), &tree, None)
    }

    pub fn tree_changes(&self, old: Option<&gix::Tree>, new: &gix::Tree, options: Option<gix::diff::Options>) -> Result<Vec<Change>> {
        use gix::object::tree::diff::ChangeDetached as C;
        let mut out: Vec<Change> = Vec::new();
        for change in self.repo.diff_tree_to_tree(old, new, options)? {
            let (path, kind, from, old, new, mode) = match change {
                C::Addition { location, id, entry_mode, .. } => (location, Kind::Added, None, None, Some(id), entry_mode),
                C::Deletion { location, id, entry_mode, .. } => (location, Kind::Deleted, None, Some(id), None, entry_mode),
                C::Modification { location, previous_id, id, entry_mode, previous_entry_mode, .. } => {
                    let kind = if previous_entry_mode.kind() == entry_mode.kind() { Kind::Modified } else { Kind::TypeChange };
                    (location, kind, None, Some(previous_id), Some(id), entry_mode)
                }
                C::Rewrite { source_location, source_id, location, id, entry_mode, copy, .. } => {
                    let kind = if copy { Kind::Copied } else { Kind::Renamed };
                    (location, kind, Some(source_location.to_str_lossy().into_owned()), Some(source_id), Some(id), entry_mode)
                }
            };
            if mode.is_tree() {
                continue;
            }
            out.push(Change {
                path: path.to_str_lossy().into_owned(),
                staged: Some(kind),
                unstaged: None,
                from,
                blobs: [old, new],
            });
        }
        out.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(out)
    }

    pub fn blob(&self, id: Option<gix::ObjectId>) -> Content {
        let Some(id) = id else { return Content::Missing };
        match self.repo.find_header(id) {
            Ok(h) if h.size() > MAX_BLOB => Content::Large(h.size()),
            Ok(_) => self.repo.find_blob(id).map_or(Content::Missing, |b| Content::Data(b.detach().data)),
            Err(_) => Content::Missing,
        }
    }

    pub fn head_blob(&self, path: &str) -> Content {
        let id = self.repo.head_tree().ok().and_then(|t| t.lookup_entry_by_path(path).ok().flatten()).map(|e| e.object_id());
        self.blob(id)
    }

    pub fn index_blob(&self, path: &str) -> Content {
        self.blob(self.index.entry_by_path(path.as_bytes().as_bstr()).map(|e| e.id))
    }

    pub fn sides(&self, change: &Change, staged: bool) -> (Content, Content) {
        let path = change.path.as_str();
        if staged {
            (self.head_blob(change.from.as_deref().unwrap_or(path)), self.index_blob(path))
        } else {
            (self.index_blob(path), self.worktree_blob(path))
        }
    }

    pub fn worktree_blob(&self, path: &str) -> Content {
        self.worktree_data(path).map_or(Content::Missing, |d| d)
    }

    fn worktree_data(&self, path: &str) -> Option<Content> {
        let full = self.workdir().join(path);
        let md = std::fs::symlink_metadata(&full).ok()?;
        if md.is_symlink() {
            return Some(Content::Data(std::fs::read_link(&full).ok()?.to_string_lossy().into_owned().into_bytes()));
        }
        if !md.is_file() {
            return None;
        }
        if md.len() > MAX_BLOB {
            return Some(Content::Large(md.len()));
        }
        std::fs::read(&full).ok().map(Content::Data)
    }
}

const MAX_BLOB: u64 = 1 << 20;
const MAX_WARM_FILES: usize = 100;

pub enum Content {
    Missing,
    Data(Vec<u8>),
    Large(u64),
}

impl Content {
    pub fn size(&self) -> u64 {
        match self {
            Content::Missing => 0,
            Content::Data(d) => d.len() as u64,
            Content::Large(n) => *n,
        }
    }
}

fn empty_index(repo: &gix::Repository) -> gix::worktree::Index {
    gix::worktree::Index::new(gix::index::File::from_state(gix::index::State::new(repo.object_hash()), repo.index_path()).into())
}

fn index_checksum(path: &std::path::Path) -> Option<gix::ObjectId> {
    let mut file = std::fs::File::open(path).ok()?;
    let mut hash = [0; 20];
    file.seek(SeekFrom::End(-(hash.len() as i64))).ok()?;
    file.read_exact(&mut hash).ok()?;
    Some(gix::ObjectId::from_bytes_or_panic(&hash))
}

fn mode(kind: EntryKind) -> Mode {
    match kind {
        EntryKind::BlobExecutable => Mode::FILE_EXECUTABLE,
        EntryKind::Link => Mode::SYMLINK,
        EntryKind::Commit => Mode::COMMIT,
        EntryKind::Tree => Mode::DIR,
        EntryKind::Blob => Mode::FILE,
    }
}

fn worktree_kind(summary: Summary) -> Kind {
    match summary {
        Summary::Added => Kind::Untracked,
        Summary::Removed => Kind::Deleted,
        Summary::TypeChange => Kind::TypeChange,
        Summary::Conflict => Kind::Conflict,
        Summary::IntentToAdd => Kind::Added,
        _ => Kind::Modified,
    }
}

fn tree_kind(change: &gix::diff::index::Change) -> Kind {
    use gix::diff::index::ChangeRef;
    match change {
        ChangeRef::Addition { .. } => Kind::Added,
        ChangeRef::Deletion { .. } => Kind::Deleted,
        ChangeRef::Rewrite { copy: true, .. } => Kind::Copied,
        ChangeRef::Rewrite { .. } => Kind::Renamed,
        _ => Kind::Modified,
    }
}

fn run_git(dir: &std::path::Path, args: &[&str]) -> Result<()> {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(std::process::Stdio::null())
        .output()?;
    if !out.status.success() {
        anyhow::bail!("{}", git_error(&String::from_utf8_lossy(&out.stderr)));
    }
    Ok(())
}

fn git_error(stderr: &str) -> String {
    let mut lines = stderr.lines().map(str::trim).filter(|l| !l.is_empty());
    lines
        .clone()
        .find(|l| l.starts_with("error:") || l.starts_with("fatal:") || l.starts_with("! "))
        .or_else(|| lines.next_back())
        .unwrap_or("git failed")
        .to_string()
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub struct Fixture {
        pub dir: PathBuf,
        pub repo: Repo,
    }

    impl Fixture {
        pub fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("mg-test-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            run_git(&dir, &["init", "--quiet"]).unwrap();
            for (key, value) in [("user.name", "test"), ("user.email", "test@example.com"), ("commit.gpgsign", "false"), ("core.autocrlf", "false")] {
                run_git(&dir, &["config", key, value]).unwrap();
            }
            let repo = gix::open(&dir).unwrap();
            Fixture { dir, repo: Repo { index: empty_index(&repo), repo } }
        }

        pub fn write(&self, path: &str, text: &str) {
            let path = self.dir.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }

        pub fn git(&self, args: &[&str]) {
            run_git(&self.dir, args).unwrap();
        }

        pub fn commit(&self, files: &[(&str, &str)]) -> gix::ObjectId {
            for (path, text) in files {
                self.write(path, text);
            }
            self.git(&["add", "--all"]);
            self.git(&["commit", "--quiet", "-m", "x"]);
            self.repo.repo.head_id().unwrap().detach()
        }

        fn status(&mut self) -> Vec<(String, Option<Kind>, Option<Kind>)> {
            self.repo.status(|_| ()).unwrap().into_iter().map(|c| (c.path, c.staged, c.unstaged)).collect()
        }

        fn staged_text(&self, path: &str) -> String {
            match self.repo.index_blob(path) {
                Content::Data(data) => String::from_utf8(data).unwrap(),
                _ => panic!("{path} is not in the index"),
            }
        }

        fn index_file(&self) -> PathBuf {
            self.repo.repo.index_path()
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn change(path: &str, staged: Option<Kind>, unstaged: Option<Kind>) -> (String, Option<Kind>, Option<Kind>) {
        (path.into(), staged, unstaged)
    }

    #[test]
    fn status_sees_git_add_from_outside() {
        let mut f = Fixture::new("outside");
        f.commit(&[("a.txt", "one\n")]);
        f.write("a.txt", "two\n");
        assert_eq!(f.status(), [change("a.txt", None, Some(Kind::Modified))]);
        assert_eq!(f.staged_text("a.txt"), "one\n");
        f.git(&["add", "a.txt"]);
        assert_eq!(f.status(), [change("a.txt", Some(Kind::Modified), None)]);
        assert_eq!(f.staged_text("a.txt"), "two\n");
        f.git(&["reset", "--quiet"]);
        assert_eq!(f.status(), [change("a.txt", None, Some(Kind::Modified))]);
        assert_eq!(f.staged_text("a.txt"), "one\n");
    }

    #[test]
    fn status_sees_an_index_that_changed_without_a_newer_time() {
        for skip_hash in ["false", "true"] {
            let mut f = Fixture::new(&format!("same-time-{skip_hash}"));
            f.git(&["config", "index.skipHash", skip_hash]);
            f.commit(&[("a.txt", "one\n")]);
            f.repo.repo = gix::open(&f.dir).unwrap();
            f.write("a.txt", "two\n");
            assert_eq!(f.status(), [change("a.txt", None, Some(Kind::Modified))]);
            let read_at = f.index_file().metadata().unwrap().modified().unwrap();
            f.git(&["add", "a.txt"]);
            assert_eq!(index_checksum(&f.index_file()).unwrap().is_null(), skip_hash == "true");
            for time in [read_at, read_at - std::time::Duration::from_secs(60)] {
                std::fs::File::options().write(true).open(f.index_file()).unwrap().set_modified(time).unwrap();
                assert_eq!(f.status(), [change("a.txt", Some(Kind::Modified), None)], "skipHash {skip_hash}");
                assert_eq!(f.staged_text("a.txt"), "two\n");
            }
        }
    }

    #[test]
    fn status_sees_its_own_staging() {
        let mut f = Fixture::new("own");
        f.commit(&[("a.txt", "one\n")]);
        f.write("a.txt", "two\n");
        f.write("new.txt", "new\n");
        let unstaged = [change("a.txt", None, Some(Kind::Modified)), change("new.txt", None, Some(Kind::Untracked))];
        assert_eq!(f.status(), unstaged);
        for _ in 0..3 {
            f.repo.stage(&["a.txt", "new.txt"]).unwrap();
            assert_eq!(f.status(), [change("a.txt", Some(Kind::Modified), None), change("new.txt", Some(Kind::Added), None)]);
            f.repo.unstage(&["a.txt", "new.txt"]).unwrap();
            assert_eq!(f.status(), unstaged);
        }
    }

    #[test]
    fn status_and_staging_work_before_the_first_commit() {
        let mut f = Fixture::new("unborn");
        f.write("a.txt", "one\n");
        assert!(!f.index_file().exists());
        assert_eq!(f.status(), [change("a.txt", None, Some(Kind::Untracked))]);
        f.repo.stage(&["a.txt"]).unwrap();
        assert_eq!(f.status(), [change("a.txt", Some(Kind::Added), None)]);
        std::fs::remove_file(f.index_file()).unwrap();
        assert_eq!(f.status(), [change("a.txt", None, Some(Kind::Untracked))]);
    }

    #[test]
    fn staging_leaves_a_broken_index_alone() {
        let mut f = Fixture::new("broken");
        f.commit(&[("a.txt", "one\n"), ("b.txt", "one\n")]);
        f.write("a.txt", "two\n");
        std::fs::write(f.index_file(), "not an index, but longer than a checksum").unwrap();
        assert!(f.repo.status(|_| ()).is_err());
        assert!(f.repo.stage(&["a.txt"]).is_err() && f.repo.unstage(&["a.txt"]).is_err());
        assert_eq!(std::fs::read_to_string(f.index_file()).unwrap(), "not an index, but longer than a checksum");
    }

    #[test]
    fn lists_changed_paths_up_to_a_limit() {
        let f = Fixture::new("paths");
        let first = f.commit(&[("a.txt", "one\n"), ("src/b.rs", "one\n"), ("src/c.rs", "one\n")]);
        let second = f.commit(&[("src/c.rs", "two\n")]);
        let paths = |id, limit| {
            let mut paths = f.repo.changed_paths(id, limit).unwrap();
            paths.sort();
            paths
        };
        assert_eq!(paths(first, 100), ["a.txt", "src/b.rs", "src/c.rs"]);
        assert_eq!(paths(second, 100), ["src/c.rs"]);
        assert_eq!(paths(first, 2).len(), 2);
    }
}
