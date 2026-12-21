use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::{Position, Rect};
use ratatui::style::Style;

use crate::avatar::Avatars;
use crate::ci::{Ci, State};
use crate::diff::{self, DiffLine, LineKind};
use crate::graph::Graph;
use crate::git::{Branch, Change, Commit, Content, Kind, Overview, Push, Repo, Shortstat, Sync};
use crate::highlight::{self, Lang};
use crate::popup::{Action, Item, Outcome, Popup};
use crate::edit::{Edit, Event};
use crate::palette::{self, Command, Palette};
use crate::search::Search;
use crate::tree::{Nav, TreeView};

const MAX_DIFF_LINES: usize = 5000;
const LOG_PAGE: usize = 200;

#[derive(PartialEq, Clone, Copy)]
pub enum View {
    Status,
    Branches,
    Log,
    Actions,
}

impl View {
    pub const ALL: [View; 4] = [View::Status, View::Branches, View::Log, View::Actions];
}

#[derive(Default)]
pub struct Hits {
    pub panels: Vec<PanelHit>,
    pub diff: Rect,
    pub keys: Vec<(Rect, KeyCode)>,
    pub popup: Option<Rect>,
    pub palette: Vec<(Rect, KeyEvent)>,
}

pub struct PanelHit {
    pub view: View,
    pub area: Rect,
    pub list: Rect,
    pub top: usize,
    pub sel: usize,
}

#[derive(PartialEq)]
pub enum Focus {
    List,
    Diff,
}

#[derive(Clone, Copy)]
enum Source {
    Staged,
    Unstaged,
    Commit,
}

#[derive(Default)]
pub struct Log {
    pub commits: Vec<Commit>,
    pub sel: usize,
    pub loaded: bool,
    pub exhausted: bool,
    pub open: Option<TreeView>,
    pub graph: Graph,
    changes: Option<(gix::ObjectId, Vec<Change>)>,
}

impl Log {
    pub fn selected(&self) -> Option<&Commit> {
        self.commits.get(self.sel)
    }
}

pub struct App {
    pub repo: Repo,
    pub name: String,
    pub branch: String,
    pub view: View,
    pub status: TreeView,
    pub branches: Vec<Branch>,
    pub branch_sel: usize,
    pub branch_log: Vec<Commit>,
    pub branch_graph: Graph,
    pub branch_done: bool,
    pub branch_stats: std::collections::HashMap<gix::ObjectId, Shortstat>,
    stats_rx: Option<std::sync::mpsc::Receiver<Vec<(gix::ObjectId, Shortstat)>>>,
    index_tx: Option<std::sync::mpsc::Sender<(bool, Vec<String>)>>,
    index_done: Option<std::sync::mpsc::Receiver<Result<(), String>>>,
    index_pending: usize,
    pub log: Log,
    pub search: Option<Search>,
    all_changes: Vec<Change>,
    pub ci: Ci,
    pub ci_sel: usize,
    pub tags: std::collections::HashMap<gix::ObjectId, Vec<String>>,
    pub focus: Focus,
    pub diff: Vec<DiffLine>,
    pub highlight: highlight::Cache,
    pub avatars: Avatars,
    github: Option<String>,
    hl_files: Vec<[Option<u64>; 2]>,
    rendered: std::collections::HashMap<gix::ObjectId, Rendered>,
    pub scroll: usize,
    pub page: usize,
    pending_g: bool,
    pub error: Option<String>,
    pub popup: Option<Popup>,
    pub palette: Option<Palette>,
    pub pushing: Option<String>,
    pub job: Option<(&'static str, std::thread::JoinHandle<anyhow::Result<()>>)>,
    pub quit: bool,
    stale: bool,
    last_move: Option<Instant>,
    render_cost: Duration,
    loading: Option<std::thread::JoinHandle<Overview>>,
    settle: Option<Instant>,
    sketched: bool,
    pub cat: Option<Cat>,
    pub hits: Hits,
    pub pin: bool,
}

impl App {
    pub fn new() -> anyhow::Result<Self> {
        let repo = Repo::open()?;
        let loading = Some(repo.spawn_overview(LOG_PAGE));
        let github = repo.github();
        let mut app = App {
            name: repo.name(),
            branch: repo.branch(),
            ci: Ci::new(github.clone(), repo.git_dir()),
            github,
            loading,
            repo,
            view: View::Status,
            status: TreeView::default(),
            branches: Vec::new(),
            branch_sel: 0,
            branch_log: Vec::new(),
            branch_graph: Graph::default(),
            branch_done: false,
            branch_stats: Default::default(),
            stats_rx: None,
            index_tx: None,
            index_done: None,
            index_pending: 0,
            log: Log::default(),
            search: None,
            all_changes: Vec::new(),
            ci_sel: 0,
            tags: Default::default(),
            focus: Focus::List,
            diff: Vec::new(),
            highlight: highlight::Cache::new(),
            avatars: Avatars::new(),
            hl_files: Vec::new(),
            rendered: std::collections::HashMap::new(),
            scroll: 0,
            page: 20,
            pending_g: false,
            error: None,
            popup: None,
            palette: None,
            job: None,
            pushing: None,
            quit: false,
            stale: false,
            last_move: None,
            render_cost: Duration::ZERO,
            settle: None,
            sketched: false,
            cat: None,
            hits: Hits::default(),
            pin: false,
        };
        app.refresh_status();
        app.load_diff();
        Ok(app)
    }

    pub fn refresh(&mut self) {
        self.finish_loading();
        self.refresh_status();
        let overview = self.repo.overview(self.log.commits.len().max(LOG_PAGE));
        self.set_overview(overview);
        self.load_diff();
    }

    pub fn finish_loading(&mut self) -> bool {
        let Some(overview) = self.loading.take().and_then(|handle| handle.join().ok()) else { return false };
        self.set_overview(overview);
        true
    }

    fn refresh_status(&mut self) {
        self.check_push();
        self.ci.refresh(false);
        self.branch = self.repo.branch();
        if self.index_busy() {
            return;
        }
        match self.repo.status() {
            Ok(changes) => {
                self.all_changes = changes;
                if let Some(s) = &mut self.search {
                    s.start(&self.all_changes);
                }
                self.apply_status();
            }
            Err(e) => self.error = Some(e.to_string()),
        }
    }

    fn set_overview(&mut self, overview: Overview) {
        self.tags = overview.tags;
        let selected_branch = self.branches.get(self.branch_sel).map(|b| b.name.clone());
        match overview.branches {
            Ok(branches) => self.branches = branches,
            Err(e) => self.error = Some(e.to_string()),
        }
        if let Some(i) = selected_branch.and_then(|name| self.branches.iter().position(|b| b.name == name)) {
            self.branch_sel = i;
        }
        self.branch_sel = self.branch_sel.min(self.branches.len().saturating_sub(1));
        let selected = self.log.selected().map(|c| c.id);
        let count = self.log.commits.len().max(LOG_PAGE);
        self.log.commits.clear();
        self.log.graph.clear();
        self.add_commits(overview.commits, count);
        if let Some(i) = selected.and_then(|id| self.log.commits.iter().position(|c| c.id == id)) {
            self.log.sel = i;
        }
        self.log.sel = self.log.sel.min(self.log.commits.len().saturating_sub(1));
    }

    fn load_commits(&mut self, count: usize) {
        let commits = self.repo.log(None, self.log.commits.len(), count);
        self.add_commits(commits, count);
    }

    fn add_commits(&mut self, commits: anyhow::Result<Vec<Commit>>, count: usize) {
        match commits {
            Ok(commits) => {
                self.log.exhausted = commits.len() < count;
                for c in &commits {
                    self.log.graph.push(c.id, &c.parents);
                }
                self.log.commits.extend(commits);
            }
            Err(e) => {
                self.log.exhausted = true;
                self.error = Some(e.to_string());
            }
        }
        self.log.loaded = true;
    }

    pub fn views(&self) -> Vec<View> {
        View::ALL.into_iter().filter(|v| *v != View::Actions || !self.ci.runs.is_empty()).collect()
    }

    fn cycle(&mut self, forward: bool) {
        let views = self.views();
        let i = views.iter().position(|v| *v == self.view).unwrap_or(0);
        self.switch(views[(i + if forward { 1 } else { views.len() - 1 }) % views.len()]);
    }

    fn switch(&mut self, view: View) {
        if !self.views().contains(&view) {
            return;
        }
        self.focus = Focus::List;
        if self.view != view {
            self.view = view;
            self.load_diff();
        }
    }

    pub fn tree(&self) -> Option<&TreeView> {
        match self.view {
            View::Status => Some(&self.status),
            View::Branches | View::Actions => None,
            View::Log => self.log.open.as_ref(),
        }
    }

    fn tree_mut(&mut self) -> Option<&mut TreeView> {
        match self.view {
            View::Status => Some(&mut self.status),
            View::Branches | View::Actions => None,
            View::Log => self.log.open.as_mut(),
        }
    }

    fn commit_changes(&mut self) -> Vec<Change> {
        let Some(id) = self.log.selected().map(|c| c.id) else { return Vec::new() };
        if let Some((cached, changes)) = &self.log.changes
            && *cached == id
        {
            return changes.clone();
        }
        let changes = self.repo.commit_changes(id).unwrap_or_else(|e| {
            self.error = Some(e.to_string());
            Vec::new()
        });
        self.log.changes = Some((id, changes.clone()));
        changes
    }

    pub fn load_diff(&mut self) {
        self.stale = true;
        self.sketched = false;
    }

    pub fn flush(&mut self) {
        self.settle = None;
        if std::mem::take(&mut self.stale) {
            let start = Instant::now();
            self.reload_diff(false);
            self.highlight.wait(HIGHLIGHT_WAIT);
            self.render_cost = start.elapsed();
        }
    }

    pub fn settling(&self) -> Option<Duration> {
        self.settle.filter(|_| self.stale).map(|t| t.saturating_duration_since(Instant::now()))
    }

    pub fn sync_diff(&mut self) {
        match self.settling() {
            Some(left) if !left.is_zero() && self.rendered_commit().is_none() => {
                if !std::mem::replace(&mut self.sketched, true) {
                    self.reload_diff(true);
                }
            }
            _ => self.flush(),
        }
    }

    fn rendered_commit(&self) -> Option<&Rendered> {
        let commit = self.log.selected().filter(|_| self.view == View::Log && self.log.open.is_none())?;
        let ready = |hl: &Vec<[Option<u64>; 2]>| hl.iter().flatten().flatten().all(|&k| self.highlight.ready(k));
        self.rendered.get(&commit.id).filter(|(_, hl)| ready(hl))
    }

    fn reload_diff(&mut self, sketch: bool) {
        self.diff.clear();
        self.hl_files.clear();
        self.highlight.next_generation();
        self.scroll = 0;
        self.request_avatars();
        match (self.view, &self.log.open) {
            (View::Status, _) => {
                let files = self.status.files();
                let headers = self.status.selected().is_some_and(|r| r.is_dir());
                for (source, title) in [(Source::Staged, "staged changes"), (Source::Unstaged, "unstaged changes")] {
                    let section: Vec<Change> = files
                        .iter()
                        .map(|&i| &self.status.changes[i])
                        .filter(|c| match source {
                            Source::Staged => c.staged.is_some(),
                            _ => c.unstaged.is_some(),
                        })
                        .cloned()
                        .collect();
                    self.push_section(Some(title), section, source, headers);
                }
            }
            (View::Branches, _) => {
                let Some(branch) = self.branches.get(self.branch_sel) else { return };
                self.diff.push(DiffLine::plain(LineKind::Branch, branch.name.clone()));
                self.diff.push(DiffLine::plain(LineKind::Info, ""));
                self.branch_graph.clear();
                self.branch_log.clear();
                self.branch_done = false;
                self.more_branch_log();
            }
            (View::Actions, _) => {
                let Some(run) = self.ci.runs.get(self.ci_sel) else { return };
                let id = run.id;
                self.diff.push(DiffLine::plain(LineKind::Subject, format!("  {}", run.title)));
                self.diff.push(DiffLine::plain(LineKind::Info, ""));
                self.push_checks(&[id], true);
            }
            (View::Log, Some(tree)) => {
                let section: Vec<Change> = tree.files().iter().map(|&i| tree.changes[i].clone()).collect();
                let headers = tree.selected().is_some_and(|r| r.is_dir());
                self.push_section(None, section, Source::Commit, headers);
            }
            (View::Log, None) => {
                if let Some((diff, hl)) = self.rendered_commit() {
                    (self.diff, self.hl_files) = (diff.clone(), hl.clone());
                    return;
                }
                let Some(commit) = self.log.selected() else { return };
                let meta = format!("{}\u{1f}{}  ·  {}", commit.author, date(commit.time, commit.offset), ago(commit.time));
                let mut lines = commit.message.lines();
                let mut header = vec![
                    DiffLine::plain(LineKind::Meta, meta),
                    DiffLine::plain(LineKind::Info, ""),
                    DiffLine::plain(LineKind::Subject, format!("  {}", lines.next().unwrap_or_default())),
                ];
                header.extend(lines.map(|l| DiffLine::plain(LineKind::Message, format!("  {l}"))));
                let id = commit.id;
                self.diff.extend(header);
                if sketch {
                    return;
                }
                let runs: Vec<u64> = self.ci.for_commit(&id).map(|r| r.id).collect();
                if !runs.is_empty() {
                    self.diff.push(DiffLine::plain(LineKind::Info, ""));
                    self.push_checks(&runs, false);
                }
                let start = self.diff.len();
                let changes = self.commit_changes();
                let stats = self.push_section(None, changes, Source::Commit, true);
                let (adds, dels) = stats.iter().fold((0, 0), |(a, d), s| (a + s.1, d + s.2));
                let width = stats.iter().map(|s| s.0.chars().count()).max().unwrap_or(0);
                let stat = |label: String, a: u32, d: u32, file: usize| DiffLine {
                    old: Some(a),
                    new: Some(d),
                    file,
                    ..DiffLine::plain(LineKind::Stat, format!("  {label:<width$}"))
                };
                let mut block = vec![DiffLine::plain(LineKind::Info, "")];
                block.extend(stats.iter().map(|(label, a, d)| stat(label.clone(), *a, *d, 0)));
                let files = if stats.len() == 1 { "1 file".to_string() } else { format!("{} files", stats.len()) };
                block.push(stat(files, adds, dels, usize::MAX));
                self.diff.splice(start..start, block);
                if self.rendered.len() >= 64 {
                    self.rendered.clear();
                }
                self.rendered.insert(id, (self.diff.clone(), self.hl_files.clone()));
            }
        }
    }

    fn push_checks(&mut self, runs: &[u64], all_steps: bool) {
        type Row = (usize, State, i64, i64, String, String);
        let mut rows: Vec<Option<Row>> = Vec::new();
        for &id in runs {
            let Some(run) = self.ci.runs.iter().find(|r| r.id == id) else { continue };
            let mut extra = vec![run.event.clone(), ago(run.created)];
            if all_steps {
                let short = run.sha.to_hex_with_len(7).to_string();
                extra.splice(0..0, [run.branch.clone(), short]);
            }
            let end = if run.state.active() { 0 } else { run.updated };
            rows.push(Some((0, run.state, run.started, end, run.workflow.clone(), extra.join("  ·  "))));
            let Some(jobs) = self.ci.jobs(id) else {
                rows.push(Some((1, State::Queued, 0, 0, "loading jobs".into(), String::new())));
                continue;
            };
            for job in jobs {
                if all_steps {
                    rows.push(None);
                }
                let s = &job.step;
                rows.push(Some((1, s.state, s.started, s.completed, s.name.clone(), String::new())));
                for s in job.steps.iter().filter(|s| all_steps || s.state == State::Failure) {
                    rows.push(Some((2, s.state, s.started, s.completed, s.name.clone(), String::new())));
                }
            }
        }
        let name = |depth: usize, n: &str| -> String { n.chars().take(if depth == 0 { 40 } else { 56 - depth * 4 }).collect() };
        let col = rows.iter().flatten().map(|(d, _, _, _, n, _)| d * 4 + name(*d, n).chars().count()).max().unwrap_or(0);
        for row in rows {
            let Some((depth, state, started, completed, n, extra)) = row else {
                self.diff.push(DiffLine::plain(LineKind::Info, ""));
                continue;
            };
            let n = name(depth, &n);
            let pad = col - depth * 4 - n.chars().count();
            self.diff.push(DiffLine {
                file: depth * 8 + state as usize,
                old: Some(started.max(0) as u32),
                new: Some(completed.max(0) as u32),
                ..DiffLine::plain(LineKind::Check, format!("{n}{}\u{1f}{extra}", " ".repeat(pad)))
            });
        }
    }

    fn open_run(&self) {
        let run = match self.view {
            View::Actions => self.ci.runs.get(self.ci_sel),
            View::Log => self.log.selected().and_then(|c| {
                let mut runs = self.ci.for_commit(&c.id);
                runs.find(|r| r.state == State::Failure).or_else(|| self.ci.for_commit(&c.id).next())
            }),
            _ => None,
        };
        if let Some(run) = run {
            self.ci.open(run.id);
        }
    }

    fn reload_keep(&mut self) {
        let scroll = self.scroll;
        self.reload_diff(false);
        self.scroll = scroll.min(self.diff.len().saturating_sub(1));
    }

    fn request_avatars(&mut self) {
        let (sel, span) = (self.log.sel, self.page.max(20));
        let end = (sel + span).min(self.log.commits.len());
        for c in &self.log.commits[sel.saturating_sub(span).min(end)..end] {
            self.avatars.request(&c.email, c.id.to_string(), self.github.clone());
        }
    }

    fn push_section(&mut self, title: Option<&str>, changes: Vec<Change>, source: Source, headers: bool) -> Vec<(String, u32, u32)> {
        let mut stats = Vec::new();
        if changes.is_empty() {
            return stats;
        }
        if let Some(title) = title {
            if !self.diff.is_empty() {
                self.diff.push(DiffLine::plain(LineKind::Info, ""));
            }
            self.diff.push(DiffLine::plain(LineKind::Title, title));
        }
        for (n, change) in changes.iter().enumerate() {
            if self.diff.len() > MAX_DIFF_LINES {
                let more = changes.len() - n;
                self.diff.push(DiffLine::plain(LineKind::Info, format!("... {more} more files")));
                break;
            }
            if headers {
                self.diff.push(DiffLine::plain(LineKind::Info, ""));
                self.diff.push(DiffLine::plain(LineKind::File, change.label()));
            }
            let header = self.diff.len().checked_sub(1).filter(|_| headers);
            let body = self.diff.len();
            let path = &change.path;
            let (old, new) = match source {
                Source::Staged => self.repo.sides(change, true),
                Source::Unstaged => self.repo.sides(change, false),
                Source::Commit => (self.repo.blob(change.blobs[0]), self.repo.blob(change.blobs[1])),
            };
            let sizes = (old.size(), new.size());
            let large = matches!(old, Content::Large(_)) || matches!(new, Content::Large(_));
            let data = |c: Content| if let Content::Data(d) = c { d } else { Vec::new() };
            let (old, new) = (data(old), data(new));
            let skip = if large { Some("large file") } else if diff::is_binary(&old) || diff::is_binary(&new) { Some("binary") } else { None };
            if let Some(what) = skip {
                self.hl_files.push([None, None]);
                self.diff.push(DiffLine::plain(LineKind::Info, format!("{what}  {}  →  {}", bytes(sizes.0), bytes(sizes.1))));
                stats.push((change.label(), 0, 0));
                continue;
            }
            let lang = Lang::detect(path);
            let keys = [&old, &new].map(|src| self.highlight.request(lang, src));
            self.hl_files.push(keys);
            diff::lines(&old, &new, self.hl_files.len() - 1, &mut self.diff);
            let count = |kind| self.diff[body..].iter().filter(|l| l.kind == kind).count() as u32;
            let (adds, dels) = (count(LineKind::Add), count(LineKind::Del));
            if let Some(i) = header {
                self.diff[i].old = Some(adds);
                self.diff[i].new = Some(dels);
            }
            stats.push((change.label(), adds, dels));
        }
        stats
    }

    pub fn line_highlights(&self, line: &DiffLine) -> Option<&[(usize, usize, Style)]> {
        let (new, index) = line.source_line()?;
        let key = self.hl_files.get(line.file)?[new as usize]?;
        Some(self.highlight.get(key)?.get(index)?.as_slice())
    }

    fn list_len(&self) -> usize {
        match (self.view, self.tree()) {
            (_, Some(tree)) => tree.rows.len(),
            (View::Branches, _) => self.branches.len(),
            (View::Actions, _) => self.ci.runs.len(),
            _ => self.log.commits.len(),
        }
    }

    fn list_sel(&self) -> usize {
        match (self.view, self.tree()) {
            (_, Some(tree)) => tree.sel,
            (View::Branches, _) => self.branch_sel,
            (View::Actions, _) => self.ci_sel,
            _ => self.log.sel,
        }
    }

    fn select(&mut self, i: usize) {
        let view = self.view;
        let changed = match self.tree_mut() {
            Some(tree) => tree.select(i),
            None if view == View::Branches => {
                let i = i.min(self.branches.len().saturating_sub(1));
                std::mem::replace(&mut self.branch_sel, i) != i
            }
            None if view == View::Actions => {
                let i = i.min(self.ci.runs.len().saturating_sub(1));
                std::mem::replace(&mut self.ci_sel, i) != i
            }
            None => {
                let i = i.min(self.log.commits.len().saturating_sub(1));
                let changed = self.log.sel != i;
                self.log.sel = i;
                if changed {
                    let now = Instant::now();
                    let rapid = self.render_cost > SLOW_RENDER && self.last_move.is_some_and(|t| now - t < SETTLE);
                    self.last_move = Some(now);
                    self.settle = rapid.then_some(now + SETTLE);
                }
                if !self.log.exhausted && i + 50 >= self.log.commits.len() {
                    self.load_commits(LOG_PAGE);
                }
                changed
            }
        };
        if changed {
            self.load_diff();
        }
    }

    fn move_by(&mut self, delta: isize) {
        match self.focus {
            Focus::List => self.select(self.list_sel().saturating_add_signed(delta)),
            Focus::Diff => self.scroll_by(delta),
        }
    }

    fn scroll_by(&mut self, delta: isize) {
        let max = self.diff.len().saturating_sub(1);
        self.scroll = self.scroll.saturating_add_signed(delta).min(max);
        if self.scroll + self.page * 2 >= self.diff.len() {
            self.more_branch_log();
        }
    }

    fn jump(&mut self, end: bool) {
        match self.focus {
            Focus::List => self.select(if end { self.list_len().saturating_sub(1) } else { 0 }),
            Focus::Diff => {
                if end {
                    self.more_branch_log();
                }
                self.scroll = if end { self.diff.len().saturating_sub(self.page) } else { 0 };
            }
        }
    }

    fn more_branch_log(&mut self) {
        const CHUNK: usize = 200;
        if self.view != View::Branches || self.branch_done {
            return;
        }
        let Some(name) = self.branches.get(self.branch_sel).map(|b| b.name.clone()) else { return };
        let skip = self.branch_log.len();
        match self.repo.log(Some(&name), skip, CHUNK) {
            Ok(commits) => {
                self.branch_done = commits.len() < CHUNK;
                for (i, c) in commits.iter().enumerate() {
                    self.branch_graph.push(c.id, &c.parents);
                    self.diff.push(DiffLine { file: skip + i, ..DiffLine::plain(LineKind::LogRow, "") });
                }
                if commits.iter().any(|c| !self.branch_stats.contains_key(&c.id)) {
                    self.stats_rx = Some(self.repo.shortstats(&name, skip + CHUNK));
                }
                self.branch_log.extend(commits);
            }
            Err(e) => self.error = Some(e.to_string()),
        }
    }

    fn open(&mut self) {
        if self.view == View::Actions {
            self.focus = Focus::Diff;
            return;
        }
        if self.view == View::Log && self.log.open.is_none() {
            if self.log.selected().is_some() {
                let changes = self.commit_changes();
                self.log.open = Some(TreeView::new(changes));
                self.load_diff();
            }
            return;
        }
        match self.tree_mut().map(|t| t.expand(true)) {
            Some(Nav::Moved) => self.load_diff(),
            Some(Nav::OpenFile) => self.focus = Focus::Diff,
            _ => {}
        }
    }

    fn back(&mut self) {
        match self.tree_mut().map(|t| t.expand(false)) {
            Some(Nav::Moved) => self.load_diff(),
            Some(Nav::AtRoot) => self.close(),
            _ => {}
        }
    }

    fn close(&mut self) {
        if self.view == View::Log && self.log.open.take().is_some() {
            self.load_diff();
        }
    }

    fn checkout(&mut self) {
        self.poll_index(true);
        let Some(branch) = self.branches.get(self.branch_sel) else { return };
        if branch.current {
            return;
        }
        if let Err(e) = self.repo.switch(&branch.name) {
            self.error = Some(e.to_string());
        }
        self.refresh();
    }

    fn toggle_stage(&mut self, all: bool) {
        if self.view == View::Branches && !all {
            return self.checkout();
        }
        if self.view != View::Status {
            return;
        }
        let files: Vec<&Change> = if all {
            self.status.changes.iter().collect()
        } else {
            self.status.files().into_iter().map(|i| &self.status.changes[i]).collect()
        };
        let stage = files.iter().any(|c| c.unstaged.is_some());
        let paths: Vec<String> = files
            .iter()
            .filter(|c| !stage || c.unstaged.is_some())
            .flat_map(|c| c.from.iter().chain([&c.path]).cloned())
            .collect();
        let mut changes = self.all_changes.clone();
        for c in changes.iter_mut().filter(|c| paths.contains(&c.path)) {
            if stage {
                c.staged = match (c.staged, c.unstaged.take()) {
                    (Some(Kind::Added), _) | (_, Some(Kind::Untracked)) => Some(Kind::Added),
                    (_, kind) => kind,
                };
            } else {
                let kind = c.staged.take();
                c.unstaged = c.unstaged.or(if matches!(kind, Some(Kind::Added | Kind::Renamed | Kind::Copied)) { Some(Kind::Untracked) } else { kind });
                c.from = None;
            }
        }
        changes.retain(|c| c.staged.is_some() || c.unstaged.is_some());
        self.all_changes = changes;
        self.apply_status();
        self.load_diff();
        self.index_op(stage, paths);
    }

    fn index_op(&mut self, stage: bool, paths: Vec<String>) {
        let tx = self.index_tx.get_or_insert_with(|| {
            let (tx, rx) = std::sync::mpsc::channel::<(bool, Vec<String>)>();
            let (done_tx, done_rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                for (stage, paths) in rx {
                    let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
                    let result = Repo::discover().and_then(|mut repo| if stage { repo.stage(&paths) } else { repo.unstage(&paths) });
                    if done_tx.send(result.map_err(|e| e.to_string())).is_err() {
                        break;
                    }
                }
            });
            self.index_done = Some(done_rx);
            tx
        });
        if tx.send((stage, paths)).is_ok() {
            self.index_pending += 1;
        }
    }

    fn poll_index(&mut self, block: bool) {
        let Some(rx) = &self.index_done else { return };
        let before = self.index_pending;
        while self.index_pending > 0 {
            let result = if block { rx.recv().ok() } else { rx.try_recv().ok() };
            let Some(result) = result else { break };
            self.index_pending -= 1;
            if let Err(e) = result {
                self.error = Some(e);
            }
        }
        if before > 0 && self.index_pending == 0 {
            self.refresh();
        }
    }

    fn apply_status(&mut self) {
        let hits = self.search.as_ref().and_then(|s| s.hits.as_ref());
        let changes: Vec<Change> = self.all_changes.iter().filter(|c| hits.is_none_or(|h| h.contains(&c.path))).cloned().collect();
        let same = changes.len() == self.status.changes.len()
            && changes.iter().zip(&self.status.changes).all(|(a, b)| a.path == b.path && a.staged == b.staged && a.unstaged == b.unstaged);
        if same && !self.search.as_ref().is_some_and(|s| s.typing) {
            return;
        }
        self.status.set_changes(changes);
        self.load_diff();
    }

    fn search_key(&mut self, key: KeyEvent) {
        let Some(search) = self.search.as_mut() else { return };
        match search.input.key(key) {
            Event::Stay => return,
            Event::Cancel => self.search = None,
            Event::Submit if search.input.text.is_empty() => self.search = None,
            Event::Submit => search.typing = false,
            Event::Changed => search.start(&self.all_changes),
        }
        self.apply_status();
    }

    fn next_match(&mut self, forward: bool) {
        let Some(term) = self.search.as_ref().map(|s| s.input.text.clone()) else { return };
        self.flush();
        let hit = |l: &DiffLine| matches!(l.kind, LineKind::Add | LineKind::Del | LineKind::Context) && !crate::search::find(&l.text, &term).is_empty();
        let at = self.scroll + 3;
        let found = if forward {
            self.diff.iter().enumerate().skip(at + 1).find(|(_, l)| hit(l)).or_else(|| self.diff.iter().enumerate().find(|(_, l)| hit(l)))
        } else {
            self.diff[..at.min(self.diff.len())].iter().enumerate().rev().find(|(_, l)| hit(l)).or_else(|| self.diff.iter().enumerate().rev().find(|(_, l)| hit(l)))
        };
        if let Some((i, _)) = found {
            self.scroll = i.saturating_sub(3);
        }
    }

    pub fn loading(&self, view: View) -> bool {
        match view {
            View::Status => self.index_busy() || self.search_pending(),
            View::Branches => self.stats_pending(),
            View::Log => false,
            View::Actions => self.ci.fetching(),
        }
    }

    pub fn search_pending(&self) -> bool {
        self.search.as_ref().is_some_and(Search::pending)
    }

    pub fn index_busy(&self) -> bool {
        self.index_pending > 0
    }

    fn start_commit(&mut self) {
        if self.view != View::Status {
            return;
        }
        if self.status.changes.iter().all(|c| c.staged.is_none()) {
            self.error = Some("nothing staged".into());
            return;
        }
        self.popup = Some(Popup::Input { title: "commit message".into(), edit: Edit::new(String::new(), true), action: Action::Commit });
    }

    fn unpushed(&mut self, verb: &str) -> Option<&Commit> {
        if self.log.selected()?.sync != Sync::Unpushed {
            self.error = Some(format!("already pushed, can't {verb}"));
            return None;
        }
        self.log.selected()
    }

    fn start_reword(&mut self) {
        let Some(commit) = self.unpushed("reword") else { return };
        let body = commit.message.split_once('\n').map_or(String::new(), |(_, rest)| format!("\n{rest}"));
        let (action, text) = (Action::Reword { id: commit.id, body }, commit.subject.clone());
        self.popup = Some(Popup::Input { title: "reword commit".into(), edit: Edit::new(text, true), action });
    }

    fn start_drop(&mut self) {
        let Some(commit) = self.unpushed("drop") else { return };
        let (id, label) = (commit.id, format!("{}  {}", commit.short, commit.subject));
        let parent = match commit.parents[..] {
            [parent] => parent,
            [] => return self.error = Some("can't drop the root commit".into()),
            _ => return self.error = Some("can't drop a merge commit".into()),
        };
        let item = Item { key: 'd', label, action: Action::Drop { id, parent } };
        self.popup = Some(Popup::Menu { title: "drop commit".into(), items: vec![item], sel: 0 });
    }

    fn start_discard(&mut self) {
        if self.view != View::Status {
            return;
        }
        let files: Vec<Change> = self.status.files().into_iter().map(|i| self.status.changes[i].clone()).collect();
        let Some(row) = self.status.selected() else { return };
        let name = if row.path.is_empty() { "everything".to_string() } else { row.path.clone() };
        let mut items = vec![Item {
            key: 'x',
            label: "discard all changes".into(),
            action: Action::Discard { files: files.clone(), unstaged_only: false },
        }];
        if files.iter().any(|c| c.staged.is_some()) && files.iter().any(|c| c.unstaged.is_some()) {
            items.push(Item {
                key: 'u',
                label: "discard unstaged changes".into(),
                action: Action::Discard { files, unstaged_only: true },
            });
        }
        self.popup = Some(Popup::Menu { title: format!("discard {name}"), items, sel: 0 });
    }

    fn popup_key(&mut self, key: KeyEvent) {
        let Some(popup) = self.popup.as_mut() else { return };
        match popup.key(key) {
            Outcome::Stay => {}
            Outcome::Close => self.popup = None,
            Outcome::Run(action, text) => {
                self.poll_index(true);
                self.popup = None;
                let result = match action {
                    Action::Commit => self.repo.commit(&text),
                    Action::Reword { id, ref body } => self.repo.reword(id, &format!("{}{body}\n", text.trim())),
                    Action::Drop { id, parent } => self.repo.drop_commit(id, parent),
                    Action::Discard { ref files, unstaged_only } => {
                        self.repo.discard(&files.iter().collect::<Vec<_>>(), unstaged_only)
                    }
                };
                if let Err(e) = result {
                    self.error = Some(e.to_string());
                    if matches!(action, Action::Commit) {
                        self.popup = Some(Popup::Input { title: "commit message".into(), edit: Edit::new(text, true), action });
                    }
                }
                self.refresh();
            }
        }
    }

    fn palette_key(&mut self, key: KeyEvent) {
        let Some(p) = self.palette.as_mut() else { return };
        match p.key(key) {
            palette::Outcome::Stay => {}
            palette::Outcome::Close => self.palette = None,
            palette::Outcome::Run(key) => {
                self.palette = None;
                self.key(key);
            }
        }
    }

    fn commands(&self) -> Vec<Command> {
        let mut list = Vec::new();
        let mut add = |key, label, code| list.push(Command { key, label, code: KeyEvent::from(code) });
        let on_commit = self.view == View::Log && self.log.open.is_none() && self.focus == Focus::List;
        match self.view {
            View::Status => {
                add("c", "commit staged changes", KeyCode::Char('c'));
                add("space", "stage or unstage", KeyCode::Char(' '));
                add("a", "stage or unstage all", KeyCode::Char('a'));
                add("d", "discard changes", KeyCode::Char('d'));
                add("/", "grep changes", KeyCode::Char('/'));
            }
            View::Branches => add("space", "checkout branch", KeyCode::Char(' ')),
            View::Log if on_commit => {
                add("enter", "show files", KeyCode::Enter);
                add("r", "reword commit", KeyCode::Char('r'));
                add("d", "drop commit", KeyCode::Char('d'));
                add("o", "open checks on github", KeyCode::Char('o'));
            }
            View::Log => add("esc", "back to commits", KeyCode::Esc),
            View::Actions => {
                add("enter", "show jobs", KeyCode::Enter);
                add("o", "open run on github", KeyCode::Char('o'));
            }
        }
        if self.search.is_some() {
            add("n", "next match", KeyCode::Char('n'));
            add("N", "previous match", KeyCode::Char('N'));
            add("esc", "clear search", KeyCode::Esc);
        }
        add("p", "pull", KeyCode::Char('p'));
        add("P", "push", KeyCode::Char('P'));
        if !on_commit {
            add("r", "refresh", KeyCode::Char('r'));
        }
        for view in self.views() {
            match view {
                View::Status => add("1", "go to files", KeyCode::Char('1')),
                View::Branches => add("2", "go to branches", KeyCode::Char('2')),
                View::Log => add("3", "go to commits", KeyCode::Char('3')),
                View::Actions => add("4", "go to actions", KeyCode::Char('4')),
            }
        }
        add("0", "focus diff", KeyCode::Char('0'));
        add("tab", "next panel", KeyCode::Tab);
        add("shift-tab", "previous panel", KeyCode::BackTab);
        add("q", "quit", KeyCode::Char('q'));
        list
    }

    fn start_job(&mut self, name: &'static str, start: fn(&Repo) -> std::thread::JoinHandle<anyhow::Result<()>>) {
        self.poll_index(true);
        if self.job.is_none() {
            self.job = Some((name, start(&self.repo)));
        }
    }

    fn push(&mut self) {
        self.poll_index(true);
        match self.repo.push() {
            Ok(()) => {
                self.pushing = Some(self.branch.clone());
                self.ci.watch();
            }
            Err(e) => self.error = Some(e.to_string()),
        }
    }

    fn check_push(&mut self) -> bool {
        let was = self.pushing.take();
        match self.repo.push_state() {
            Push::Running(branch) => self.pushing = Some(branch),
            Push::Failed(e) => self.error = Some(format!("push failed: {e}")),
            Push::Idle => {}
        }
        was.is_some() && self.pushing.is_none()
    }

    pub fn stats_pending(&self) -> bool {
        self.stats_rx.is_some()
    }

    fn tick_cat(&mut self) {
        if !self.clean() {
            self.cat = None;
            return;
        }
        let now = std::time::Instant::now();
        let cat = self.cat.get_or_insert_with(|| Cat::nap(now));
        if now >= cat.until {
            *cat = if cat.milk.is_some() { Cat::nap(now) } else { Cat { milk: Some(now), until: now + MILK } };
        }
    }

    pub fn clean(&self) -> bool {
        self.view == View::Status && self.status.rows.is_empty() && self.search.is_none()
    }

    pub fn grep_empty(&self) -> bool {
        self.view == View::Status
            && self.status.rows.is_empty()
            && self.search.as_ref().is_some_and(|s| !s.input.text.is_empty() && !s.pending() && s.hits.is_some())
    }

    pub fn sad(&self) -> bool {
        self.grep_empty() || self.palette.as_ref().is_some_and(|p| p.shown().is_empty())
    }

    pub fn poll_job(&mut self) {
        if self.search.as_mut().is_some_and(Search::poll) {
            let jumped = self.scroll > 0 && self.search.as_ref().is_some_and(|s| !s.typing);
            self.apply_status();
            if jumped {
                self.flush();
                self.scroll = 0;
                self.next_match(true);
            }
        }
        self.poll_index(false);
        self.tick_cat();
        if self.ci.poll() {
            self.rendered.clear();
            if !self.views().contains(&self.view) {
                self.switch(View::Log);
            }
            self.ci_sel = self.ci_sel.min(self.ci.runs.len().saturating_sub(1));
            let commit = self.log.selected().filter(|_| self.log.open.is_none()).map(|c| c.id);
            let shows = match self.view {
                View::Actions => true,
                View::Log => commit.is_some_and(|id| self.ci.for_commit(&id).next().is_some()),
                _ => false,
            };
            if shows {
                self.reload_keep();
            }
        }
        match self.stats_rx.as_ref().map(|rx| rx.try_recv()) {
            Some(Ok(stats)) => {
                self.branch_stats.extend(stats);
                self.stats_rx = None;
            }
            Some(Err(std::sync::mpsc::TryRecvError::Disconnected)) => self.stats_rx = None,
            _ => {}
        }
        if self.pushing.is_some() && self.check_push() {
            self.refresh();
        }
        if !self.job.as_ref().is_some_and(|(_, handle)| handle.is_finished()) {
            return;
        }
        let Some((_, handle)) = self.job.take() else { return };
        match handle.join() {
            Ok(Err(e)) => self.error = Some(e.to_string()),
            Err(_) => self.error = Some("git crashed".to_string()),
            Ok(Ok(())) => {}
        }
        self.refresh();
    }

    pub fn mouse(&mut self, event: MouseEvent) {
        let at = Position::new(event.column, event.row);
        match event.kind {
            MouseEventKind::Down(MouseButton::Left) => self.click(at),
            MouseEventKind::ScrollDown => self.wheel(at, 1),
            MouseEventKind::ScrollUp => self.wheel(at, -1),
            _ => {}
        }
    }

    fn click(&mut self, at: Position) {
        if let Some(&(_, code)) = self.hits.keys.iter().find(|(r, _)| r.contains(at)) {
            return self.key(KeyEvent::from(code));
        }
        self.error = None;
        if self.palette.is_some() {
            match self.hits.palette.iter().find(|(r, _)| r.contains(at)) {
                Some(&(_, key)) => {
                    self.palette = None;
                    self.key(key);
                }
                None if !self.hits.popup.is_some_and(|r| r.contains(at)) => self.palette = None,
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
        if self.hits.diff.contains(at) {
            self.focus = Focus::Diff;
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

    fn wheel(&mut self, at: Position, delta: isize) {
        self.pin = false;
        if self.popup.is_some() {
            return;
        }
        if let Some(p) = &mut self.palette {
            p.key(KeyEvent::from(if delta > 0 { KeyCode::Down } else { KeyCode::Up }));
            return;
        }
        if self.hits.diff.contains(at) {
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

    pub fn key(&mut self, key: KeyEvent) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let half = (self.page / 2).max(1) as isize;
        let g = std::mem::take(&mut self.pending_g);
        self.error = None;
        self.pin = false;
        if self.popup.is_some() {
            return self.popup_key(key);
        }
        if self.palette.is_some() {
            return self.palette_key(key);
        }
        if self.search.as_ref().is_some_and(|s| s.typing) {
            return self.search_key(key);
        }
        let on_commit = self.view == View::Log && self.log.open.is_none() && self.focus == Focus::List;
        match key.code {
            KeyCode::Char('c') if ctrl => self.quit = true,
            KeyCode::Char('c') => self.start_commit(),
            KeyCode::Char('d') if !ctrl && on_commit => self.start_drop(),
            KeyCode::Char('d') if !ctrl => self.start_discard(),
            KeyCode::Char('d') if ctrl => self.move_by(half),
            KeyCode::Char('u') if ctrl => self.move_by(-half),
            KeyCode::Char('e') if ctrl => self.scroll_by(1),
            KeyCode::Char('y') if ctrl => self.scroll_by(-1),
            KeyCode::Char('q') => self.quit = true,
            KeyCode::Char('?') => self.palette = Some(Palette::new(self.commands())),
            KeyCode::Char('j') | KeyCode::Down => self.move_by(1),
            KeyCode::Char('k') | KeyCode::Up => self.move_by(-1),
            KeyCode::Char('J') => self.scroll_by(1),
            KeyCode::Char('K') => self.scroll_by(-1),
            KeyCode::Char('g') if g => self.jump(false),
            KeyCode::Char('g') => self.pending_g = true,
            KeyCode::Char('G') => self.jump(true),
            KeyCode::Char('0') => self.focus = Focus::Diff,
            KeyCode::Char('1') => self.switch(View::Status),
            KeyCode::Char('2') => self.switch(View::Branches),
            KeyCode::Char('3') => self.switch(View::Log),
            KeyCode::Char('4') => self.switch(View::Actions),
            KeyCode::Char('o') => self.open_run(),
            KeyCode::Tab => self.cycle(true),
            KeyCode::BackTab => self.cycle(false),
            KeyCode::Char('h') | KeyCode::Left | KeyCode::Esc if self.focus == Focus::Diff => self.focus = Focus::List,
            KeyCode::Char('/') if self.view == View::Status => {
                self.search = Some(Search::new());
                self.apply_status();
            }
            KeyCode::Char('n') if self.search.is_some() => self.next_match(true),
            KeyCode::Char('N') if self.search.is_some() => self.next_match(false),
            KeyCode::Esc if self.view == View::Status && self.search.is_some() => {
                self.search = None;
                self.apply_status();
            }
            KeyCode::Esc => self.close(),
            KeyCode::Char('h') | KeyCode::Left => self.back(),
            KeyCode::Char('l') | KeyCode::Right | KeyCode::Enter => self.open(),
            KeyCode::Char(' ') => self.toggle_stage(false),
            KeyCode::Char('a') => self.toggle_stage(true),
            KeyCode::Char('r') if on_commit => self.start_reword(),
            KeyCode::Char('r') => {
                self.ci.refresh(true);
                self.refresh();
            }
            KeyCode::Char('P') => self.push(),
            KeyCode::Char('p') => self.start_job("pulling", Repo::pull),
            _ => {}
        }
    }
}

type Rendered = (Vec<DiffLine>, Vec<[Option<u64>; 2]>);

const HIGHLIGHT_WAIT: Duration = Duration::from_millis(80);
const SLOW_RENDER: Duration = Duration::from_millis(16);
const SETTLE: Duration = Duration::from_millis(120);

pub const MILK: std::time::Duration = std::time::Duration::from_secs(12);

pub struct Cat {
    pub milk: Option<std::time::Instant>,
    until: std::time::Instant,
}

impl Cat {
    fn nap(now: std::time::Instant) -> Cat {
        use std::hash::{BuildHasher, Hasher};
        let roll = std::collections::hash_map::RandomState::new().build_hasher().finish();
        Cat { milk: None, until: now + std::time::Duration::from_secs(5 + roll % 26) }
    }
}

pub fn ago(time: i64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let s = (now - time).max(0);
    match s {
        0..60 => "now".into(),
        60..3600 => format!("{}m", s / 60),
        3600..86400 => format!("{}h", s / 3600),
        86400..604800 => format!("{}d", s / 86400),
        604800..2592000 => format!("{}w", s / 604800),
        2592000..31536000 => format!("{}mo", s / 2592000),
        _ => format!("{}y", s / 31536000),
    }
}

fn bytes(n: u64) -> String {
    match n {
        0 => "—".into(),
        1..1024 => format!("{n} B"),
        1024..1_048_576 => format!("{:.1} KB", n as f64 / 1024.0),
        _ => format!("{:.1} MB", n as f64 / 1_048_576.0),
    }
}

pub fn date(time: i64, offset: i32) -> String {
    let local = time + offset as i64;
    let (days, secs) = (local.div_euclid(86400), local.rem_euclid(86400));
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    format!(
        "{} {day} {year} {:02}:{:02}",
        MONTHS[month as usize - 1],
        secs / 3600,
        secs % 3600 / 60
    )
}
