mod commands;
mod github;
mod history;
mod hunks;
mod mouse;
mod popups;
mod stage;
mod within;

use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::style::Style;

use crate::avatar::Avatars;
use crate::config::{self, Config};
use crate::diff::{self, DiffFile, DiffLine, LineKind, Recent, Source};
use crate::format::{ago, bytes, date};
use crate::graph::Graph;
use crate::git::{Branch, Change, Commit, Content, Overview, Push, Repo, Shortstat, SyncSets};
use crate::github::Github;
use crate::highlight::{self, Lang};
use crate::popup::Popup;
use crate::edit::Event;
use crate::palette::{Do, Page, Palette};
use crate::scrollbar::Grab;
use crate::search::Search;
use crate::themes::Theme;
use crate::tree::{Nav, TreeView};
use self::history::History;
use self::hunks::{Cursor, Flash, Kept, Shown, Spot};
use self::stage::Queue;
use self::within::{Matches, Within};
pub use self::stage::Review;

const MAX_DIFF_LINES: usize = 5000;
const LOG_PAGE: usize = 200;

#[derive(PartialEq, Clone, Copy)]
pub enum View {
    Status,
    Branches,
    Log,
    Github,
}

impl View {
    pub const ALL: [View; 4] = [View::Status, View::Branches, View::Log, View::Github];
}

#[derive(Default)]
pub struct Hits {
    pub panels: Vec<PanelHit>,
    pub diff: Rect,
    pub text: Rect,
    pub keys: Vec<(Rect, KeyCode)>,
    pub spots: Vec<(Rect, Do)>,
    pub popup: Option<Rect>,
    pub palette: Vec<(Rect, usize)>,
}

pub struct PanelHit {
    pub view: View,
    pub area: Rect,
    pub list: Rect,
    pub top: usize,
    pub sel: usize,
    pub len: usize,
}

#[derive(PartialEq)]
pub enum Focus {
    List,
    Diff,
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
    index: Queue,
    pub log: Log,
    pub histories: Vec<History>,
    sync: SyncSets,
    pub search: Option<Search>,
    pub within: Option<Within>,
    pub matches: Matches,
    all_changes: Vec<Change>,
    pub github: Github,
    pub config: Config,
    pub theme: Theme,
    pub tags: std::collections::HashMap<gix::ObjectId, Vec<String>>,
    pub focus: Focus,
    pub diff: Vec<DiffLine>,
    pub highlight: highlight::Cache,
    pub avatars: Avatars,
    pub files: Vec<DiffFile>,
    reuse: std::collections::HashMap<String, Kept>,
    shown: Option<String>,
    landing: Option<Spot>,
    picking: Option<(String, usize)>,
    pub cursor: Cursor,
    pub flash: Option<Flash>,
    grab: Option<(usize, u16)>,
    bar: Option<(Option<View>, Grab)>,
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
        let github = Github::new(repo.github(), repo.git_dir());
        let config = Config::load();
        let mut app = App {
            name: repo.name(),
            branch: repo.branch(),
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
            index: Queue::default(),
            log: Log::default(),
            histories: Vec::new(),
            sync: SyncSets::default(),
            search: None,
            within: None,
            matches: Matches::default(),
            all_changes: Vec::new(),
            tags: Default::default(),
            focus: Focus::List,
            diff: Vec::new(),
            highlight: highlight::Cache::new(),
            avatars: Avatars::new(),
            files: Vec::new(),
            reuse: Default::default(),
            shown: None,
            landing: None,
            picking: None,
            cursor: Cursor::default(),
            flash: None,
            grab: None,
            bar: None,
            rendered: std::collections::HashMap::new(),
            scroll: 0,
            page: 20,
            pending_g: false,
            error: config.problem.clone(),
            config,
            theme: Theme::default(),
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
        app.apply_config();
        app.refresh_status();
        app.load_diff();
        Ok(app)
    }

    pub fn refresh(&mut self) {
        self.finish_loading();
        self.refresh_status();
        self.swap_log();
        let overview = self.repo.overview(self.log.commits.len().max(LOG_PAGE));
        self.set_overview(overview);
        self.swap_log();
        self.refresh_history();
        match self.view {
            View::Github => self.reload_keep(),
            _ => self.load_diff(),
        }
    }

    pub fn finish_loading(&mut self) -> bool {
        let Some(overview) = self.loading.take().and_then(|handle| handle.join().ok()) else { return false };
        self.set_overview(overview);
        if let Some(commit) = self.log.selected() {
            self.repo.warm_commit(commit.id);
        }
        true
    }

    fn refresh_status(&mut self) {
        self.check_push();
        self.github.refresh(false);
        self.branch = self.repo.branch();
        if self.index_busy() {
            return;
        }
        let (mut warmup, empty) = (highlight::Warmup::default(), self.status.rows.is_empty());
        match self.repo.status(|path| if empty { warmup.found(path) }) {
            Ok(changes) => {
                self.repo.forget_stale(&changes);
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
        self.reselect(selected);
    }

    fn reselect(&mut self, id: Option<gix::ObjectId>) {
        if let Some(i) = id.and_then(|id| self.log.commits.iter().position(|c| c.id == id)) {
            self.log.sel = i;
            return;
        }
        self.log.sel = self.log.sel.min(self.log.commits.len().saturating_sub(1));
        if self.log.open.is_some() {
            let changes = self.commit_changes();
            if let Some(tree) = &mut self.log.open {
                tree.set_changes(changes);
            }
        }
    }

    fn load_commits(&mut self, count: usize) {
        let commits = self.repo.log(None, self.log.commits.len(), count);
        self.add_commits(commits, count);
    }

    fn add_commits(&mut self, commits: anyhow::Result<(Vec<Commit>, SyncSets)>, count: usize) {
        match commits {
            Ok((commits, sync)) => {
                self.sync = sync;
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

    fn on_commit(&self) -> bool {
        self.view == View::Log && self.log.open.is_none() && self.histories.is_empty() && self.focus == Focus::List
    }

    pub fn on_results(&self) -> bool {
        self.view == View::Log && self.log.open.is_none() && self.query().is_some()
    }

    pub fn views(&self) -> Vec<View> {
        View::ALL.into_iter().filter(|v| *v != View::Github || self.github.slug.is_some()).collect()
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
        self.stop_lines();
        self.close_log();
        if self.view != view {
            self.view = view;
            self.within = None;
            self.load_diff();
        }
    }

    pub fn tree(&self) -> Option<&TreeView> {
        match self.view {
            View::Status => Some(&self.status),
            View::Branches | View::Github => None,
            View::Log => self.log.open.as_ref(),
        }
    }

    fn tree_mut(&mut self) -> Option<&mut TreeView> {
        match self.view {
            View::Status => Some(&mut self.status),
            View::Branches | View::Github => None,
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
            let (start, landing) = (Instant::now(), self.landing.is_some());
            self.reload_diff(false);
            self.highlight.wait(if landing { Duration::ZERO } else { HIGHLIGHT_WAIT });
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
        self.sync_matches();
    }

    fn rendered_commit(&self) -> Option<&Rendered> {
        let commit = self.log.selected().filter(|_| self.view == View::Log && self.log.open.is_none())?;
        let ready = |files: &[DiffFile]| files.iter().flat_map(|f| f.colors).flatten().all(|k| self.highlight.ready(k));
        self.rendered.get(&commit.id).filter(|(_, files)| ready(files))
    }

    fn reload_diff(&mut self, sketch: bool) {
        self.rebuild_diff(sketch);
        self.count_matches();
    }

    fn rebuild_diff(&mut self, sketch: bool) {
        let row = self.status.selected().filter(|_| self.view == View::Status).map(|r| r.path.clone());
        self.picking = self.picking_in();
        let mut before = Shown {
            row: std::mem::replace(&mut self.shown, row),
            diff: std::mem::take(&mut self.diff),
            files: std::mem::take(&mut self.files),
            scroll: std::mem::take(&mut self.scroll),
            cursor: std::mem::take(&mut self.cursor),
        };
        let (landing, top, spot) = (self.landing.take(), before.top(), before.spot());
        let flash = self.flash.take();
        match &landing {
            Some(landing) => self.reuse = before.split(&landing.path),
            None => self.highlight.next_generation(),
        }
        self.build_diff(sketch);
        self.reuse.clear();
        let same = !self.diff.is_empty() && self.diff == before.diff;
        if self.view != View::Status {
            if same {
                (self.scroll, self.cursor, self.flash) = (before.scroll, before.cursor, flash);
            }
            return;
        }
        self.first_hunk();
        self.show_first_hunk();
        if before.row != self.shown {
            return;
        }
        if landing.is_none() && same {
            (self.scroll, self.cursor, self.flash) = (before.scroll, before.cursor, flash);
            return;
        }
        self.stay(before.scroll, top, landing.or(spot));
    }

    fn build_diff(&mut self, sketch: bool) {
        self.request_avatars();
        match (self.view, &self.log.open) {
            (View::Status, _) => {
                let files = self.status.files();
                let headers = self.status.selected().is_some_and(|r| r.is_dir());
                let section: Vec<Change> = files.iter().map(|&i| self.status.changes[i].clone()).collect();
                self.push_files(&section, headers);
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
            (View::Github, _) => self.github.load_view(),
            (View::Log, Some(tree)) => {
                let section: Vec<Change> = tree.files().iter().map(|&i| tree.changes[i].clone()).collect();
                let headers = tree.selected().is_some_and(|r| r.is_dir());
                self.push_files(&section, headers);
            }
            (View::Log, None) => {
                if let Some((diff, files)) = self.rendered_commit() {
                    (self.diff, self.files) = (diff.clone(), files.clone());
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
                let runs: Vec<u64> = self.github.ci.for_commit(&id).map(|r| r.id).collect();
                if !runs.is_empty() {
                    self.diff.push(DiffLine::plain(LineKind::Info, ""));
                    self.push_checks(&runs);
                }
                let start = self.diff.len();
                let changes = self.commit_changes();
                let changes = self.only_history(changes);
                let stats = self.push_files(&changes, true);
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
                for file in &mut self.files {
                    file.lines = file.lines.start + block.len()..file.lines.end + block.len();
                }
                self.diff.splice(start..start, block);
                if self.rendered.len() >= 64 {
                    self.rendered.clear();
                }
                self.rendered.insert(id, (self.diff.clone(), self.files.clone()));
            }
        }
    }

    fn push_checks(&mut self, runs: &[u64]) {
        let rows = self.github.ci.rows(runs, false);
        self.diff.extend(rows.into_iter().flatten().map(|r| DiffLine {
            file: r.depth * 8 + r.step.state as usize,
            old: Some(r.step.started.max(0) as u32),
            new: Some(r.step.completed.max(0) as u32),
            ..DiffLine::plain(LineKind::Check, format!("{}\u{1f}{}", r.step.name, r.extra))
        }));
    }

    fn apply_config(&mut self) {
        self.avatars.set_enabled(self.config.on(&config::AVATARS));
        self.theme = Theme::named(self.config.text(&config::THEME));
        self.request_avatars();
    }

    fn reload_keep(&mut self) {
        let (scroll, cursor, len) = (self.scroll, self.cursor, self.diff.len());
        self.reload_diff(false);
        self.scroll = scroll.min(self.main_len().saturating_sub(1));
        if self.diff.len() == len {
            self.cursor = cursor;
        }
    }

    pub fn request_avatars(&mut self) {
        let (sel, span) = (self.log.sel, self.page.max(20));
        let end = (sel + span).min(self.log.commits.len());
        for c in &self.log.commits[sel.saturating_sub(span).min(end)..end] {
            self.avatars.request(&c.email, c.id.to_string(), self.github.slug.clone());
        }
    }

    fn push_files(&mut self, changes: &[Change], headers: bool) -> Vec<(String, u32, u32)> {
        let mut stats = Vec::new();
        for (n, change) in changes.iter().enumerate() {
            if self.diff.len() > MAX_DIFF_LINES {
                let more = changes.len() - n;
                self.diff.push(DiffLine::plain(LineKind::Info, format!("... {more} more files")));
                break;
            }
            if headers {
                if !self.diff.is_empty() {
                    self.diff.push(DiffLine::plain(LineKind::Info, ""));
                }
                self.diff.push(DiffLine::plain(LineKind::File, change.label()));
            }
            let body = self.diff.len();
            let (adds, dels) = match self.reuse.remove(&change.path) {
                Some(kept) => self.push_kept(kept),
                None => self.push_file(change, headers),
            };
            if headers {
                (self.diff[body - 1].old, self.diff[body - 1].new) = (Some(adds), Some(dels));
            }
            stats.push((change.label(), adds, dels));
        }
        stats
    }

    fn push_kept(&mut self, (first, files, lines): Kept) -> (u32, u32) {
        let (body, shift) = (self.diff.len(), self.files.len());
        self.diff.extend(lines.into_iter().map(|l| DiffLine { file: l.file.max(first) - first + shift, ..l }));
        let lines = body..self.diff.len();
        self.files.extend(files.into_iter().map(|f| DiffFile { lines: lines.clone(), ..f }));
        count_changes(self.files[shift..].iter().flat_map(|f| &f.whole))
    }

    fn push_file(&mut self, change: &Change, headers: bool) -> (u32, u32) {
        let (body, first) = (self.diff.len(), self.files.len());
        let sides: Vec<(Source, (Content, Content))> = if self.view == View::Status {
            let layers = [(Source::Staged, change.staged), (Source::Unstaged, change.unstaged)];
            layers.into_iter().filter(|(_, kind)| kind.is_some()).map(|(source, _)| (source, self.repo.sides(change, source == Source::Staged))).collect()
        } else {
            vec![(Source::Commit, (self.repo.blob(change.blobs[0]), self.repo.blob(change.blobs[1])))]
        };
        let sizes = (sides.first().map_or(0, |(_, (old, _))| old.size()), sides.last().map_or(0, |(_, (_, new))| new.size()));
        let large = sides.iter().any(|(_, (old, new))| matches!(old, Content::Large(_)) || matches!(new, Content::Large(_)));
        let data = |c: Content| if let Content::Data(d) = c { d } else { Vec::new() };
        let sides: Vec<(Source, [Vec<u8>; 2])> = sides.into_iter().map(|(source, (old, new))| (source, [data(old), data(new)])).collect();
        let binary = sides.iter().flat_map(|(_, sides)| sides).any(|data| diff::is_binary(data));
        let lang = Lang::detect(&change.path);
        for (source, [old, new]) in &sides {
            let mut file = DiffFile { path: change.path.clone(), source: *source, colors: [None, None], lines: body..body + 1, whole: Vec::new(), recent: None };
            if !large && !binary {
                file.colors = [old, new].map(|src| self.highlight.request(lang, src));
                diff::lines(old, new, self.files.len(), &mut file.whole);
                if let Some((base, data)) = self.repo.base_data(&change.path).filter(|_| *source == Source::Staged) {
                    let mut lines = Vec::new();
                    diff::lines(&data, new, self.files.len(), &mut lines);
                    file.recent = Some(Recent { base, colors: self.highlight.request(lang, &data), lines });
                }
            }
            self.files.push(file);
        }
        if large || binary {
            let what = if large { "large file" } else { "binary" };
            self.diff.push(DiffLine::plain(LineKind::Info, format!("{what}  {}  →  {}", bytes(sizes.0), bytes(sizes.1))));
            return (0, 0);
        }
        let count = count_changes(self.files[first..].iter().flat_map(|f| &f.whole));
        if self.view == View::Status && count != (0, 0) {
            let lines = self.overlay(&self.files[first..], &sides, headers);
            self.diff.extend(lines);
        } else if let Some(file) = self.files.last_mut() {
            self.diff.append(&mut file.whole);
        }
        for file in &mut self.files[first..] {
            file.lines = body..self.diff.len();
        }
        count
    }

    fn overlay(&self, files: &[DiffFile], sides: &[(Source, [Vec<u8>; 2])], headers: bool) -> Vec<DiffLine> {
        let whole = |source| files.iter().find(|f| f.source == source).map_or(&[][..], |f| &f.whole);
        let recent = files.iter().find_map(|f| f.recent.as_ref()).map_or(&[][..], |r| &r.lines);
        let index = sides.iter().map(|(source, sides)| &sides[usize::from(*source == Source::Staged)]).next().map_or(&[][..], |d| d);
        let short = index.iter().filter(|&&b| b == b'\n').count() < MAX_DIFF_LINES;
        let term = self.search.as_ref().map_or("", |s| &s.input.text);
        let found = |lines: &[DiffLine]| lines.iter().any(|l| l.kind == LineKind::Del && !crate::search::find(&l.text, term).is_empty());
        let picked = |start| self.picking.as_ref().is_some_and(|(path, at)| *at == start && *path == files[0].path);
        diff::overlay(whole(Source::Staged), recent, whole(Source::Unstaged), index, short && !headers, |lines, start| picked(start) || found(lines))
    }

    pub fn line_highlights(&self, line: &DiffLine) -> Option<&[(usize, usize, Style)]> {
        let (new, index) = line.source_line()?;
        let file = self.files.get(line.file)?;
        let newest = self.files[line.file..].iter().take_while(|f| f.lines == file.lines).last()?;
        let key = if new { newest.colors[1] } else { file.colors[0] }?;
        Some(self.highlight.get(key)?.get(index)?.as_slice())
    }

    fn main_len(&self) -> usize {
        if self.view == View::Github { self.github.view_len() } else { self.diff.len() }
    }

    fn list_len(&self) -> usize {
        match (self.view, self.tree()) {
            (_, Some(tree)) => tree.rows.len(),
            (View::Branches, _) => self.branches.len(),
            (View::Github, _) => self.github.len(),
            _ => self.log.commits.len(),
        }
    }

    fn list_sel(&self) -> usize {
        match (self.view, self.tree()) {
            (_, Some(tree)) => tree.sel,
            (View::Branches, _) => self.branch_sel,
            (View::Github, _) => self.github.sel(),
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
            None if view == View::Github => self.github.select(i),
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
            Focus::Diff if self.selecting() => self.extend(delta),
            Focus::Diff if self.on_steps() => self.step_by(delta),
            Focus::Diff => self.scroll_by(delta),
        }
    }

    fn scroll_by(&mut self, delta: isize) {
        let max = self.last_page().max(self.scroll);
        self.scroll = self.scroll.saturating_add_signed(delta).min(max);
        if self.scroll + self.page * 2 >= self.diff.len() {
            self.more_branch_log();
        }
        self.follow();
    }

    fn jump(&mut self, end: bool) {
        match self.focus {
            Focus::List => self.select(if end { self.list_len().saturating_sub(1) } else { 0 }),
            Focus::Diff if self.selecting() => self.extend(if end { isize::MAX } else { isize::MIN }),
            Focus::Diff if self.on_steps() => self.step_by(if end { isize::MAX } else { isize::MIN }),
            Focus::Diff => {
                if end {
                    self.more_branch_log();
                }
                self.scroll = if end { self.last_page() } else { 0 };
                match (self.view, end) {
                    (View::Status, true) => self.last_hunk(),
                    (View::Status, false) => self.first_hunk(),
                    _ => {}
                }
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
            Ok((commits, _)) => {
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
        if self.view == View::Github {
            return self.open_github();
        }
        if self.view == View::Log && self.log.open.is_none() {
            if self.log.selected().is_some() {
                let changes = self.commit_changes();
                let mut tree = TreeView::new(changes);
                self.select_history_path(&mut tree);
                self.log.open = Some(tree);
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
            Some(Nav::AtRoot) | None => self.close(),
            _ => {}
        }
    }

    pub fn inside(&self) -> bool {
        self.focus == Focus::Diff
            || match self.view {
                View::Status => self.search.is_some(),
                View::Branches => false,
                View::Log => self.log.open.is_some() || !self.histories.is_empty(),
                View::Github => self.github.log.is_some(),
            }
    }

    fn close(&mut self) {
        if self.view != View::Log {
            return;
        }
        match self.log.open.take() {
            Some(_) => self.load_diff(),
            None => self.close_history(),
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

    fn apply_status(&mut self) {
        let hits = self.search.as_ref().and_then(|s| s.hits.as_ref());
        let changes: Vec<Change> = self.all_changes.iter().filter(|c| hits.is_none_or(|h| h.contains(&c.path))).cloned().collect();
        let same = changes.len() == self.status.changes.len()
            && changes.iter().zip(&self.status.changes).all(|(a, b)| a.path == b.path && a.staged == b.staged && a.unstaged == b.unstaged);
        if same && !self.search.as_ref().is_some_and(|s| s.typing) {
            return;
        }
        let row = self.status.selected().map(|r| r.path.clone());
        let kept = self.status.set_changes(changes);
        if self.view == View::Status && !kept {
            self.focus = Focus::List;
        } else if self.view == View::Status && self.shown == row {
            self.shown = self.status.selected().map(|r| r.path.clone());
        }
        self.load_diff();
    }

    fn stop_search(&mut self) {
        self.search = None;
        self.load_diff();
    }

    fn search_key(&mut self, key: KeyEvent) {
        let Some(search) = self.search.as_mut() else { return };
        match search.input.key(key) {
            Event::Stay => return,
            Event::Cancel => self.stop_search(),
            Event::Submit if search.input.text.is_empty() => self.stop_search(),
            Event::Submit => search.typing = false,
            Event::Changed => search.start(&self.all_changes),
        }
        self.apply_status();
    }

    pub fn loading(&self, view: View) -> bool {
        match view {
            View::Status => self.index_busy() || self.search_pending(),
            View::Branches => self.stats_pending(),
            View::Log => self.walking(),
            View::Github => self.github.fetching(),
        }
    }

    pub fn search_pending(&self) -> bool {
        self.search.as_ref().is_some_and(Search::pending)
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
                self.github.ci.watch();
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
        if self.on_results() {
            return self.log.commits.is_empty() && !self.walking();
        }
        self.view == View::Status
            && self.status.rows.is_empty()
            && self.search.as_ref().is_some_and(|s| !s.input.text.is_empty() && !s.pending() && s.hits.is_some())
    }

    pub fn sad(&self) -> bool {
        self.grep_empty() || self.palette.as_ref().is_some_and(|p| p.page.shown().is_empty()) || (self.view == View::Github && self.github.blocked().is_some())
    }

    pub fn poll_job(&mut self) {
        if self.search.as_mut().is_some_and(Search::poll) {
            let before = self.shown.clone().filter(|_| self.scroll > 0 && self.search.as_ref().is_some_and(|s| !s.typing));
            self.apply_status();
            if before.is_some() {
                self.flush();
                if self.shown != before {
                    self.next_match(true);
                }
            }
        }
        self.poll_index(false);
        self.poll_history();
        self.tick_cat();
        self.end_flash();
        if self.poll_github() {
            self.rendered.clear();
            let commit = self.log.selected().filter(|_| self.log.open.is_none()).map(|c| c.id);
            if self.view == View::Log && commit.is_some_and(|id| self.github.ci.for_commit(&id).next().is_some()) {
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
        if self.finding() {
            return self.find_key(key);
        }
        if self.within.as_ref().is_some_and(|w| w.typing) {
            return self.within_key(key);
        }
        if self.view == View::Log && self.query().is_some_and(|q| q.typing) {
            return self.query_key(key);
        }
        let key = if key.code == KeyCode::Char('q') && !ctrl && self.inside() { KeyEvent::from(KeyCode::Esc) } else { key };
        let on_commit = self.on_commit();
        match key.code {
            KeyCode::Char('c') if ctrl => self.quit = true,
            _ if !ctrl && self.view == View::Github && self.github_key(key) => {}
            _ if !ctrl && self.on_lines() && self.line_key(key) => {}
            _ if !ctrl && self.on_hunks() && self.hunk_key(key) => {}
            KeyCode::Char('c') => self.start_commit(),
            KeyCode::Char('d') if !ctrl && on_commit => self.start_drop(),
            KeyCode::Char('d') if !ctrl => self.start_discard(),
            KeyCode::Char('d') if ctrl => self.move_by(half),
            KeyCode::Char('u') if ctrl => self.move_by(-half),
            KeyCode::Char('e') if ctrl => self.scroll_by(1),
            KeyCode::Char('y') if ctrl => self.scroll_by(-1),
            KeyCode::Char('q') => self.quit = true,
            KeyCode::Char('?') => self.palette = Some(Palette::new(Page::new("commands", self.commands()))),
            KeyCode::Char(',') => self.run(Do::Settings),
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
            KeyCode::Char('4') => self.switch(View::Github),
            KeyCode::Char('o') => self.browse(),
            KeyCode::Char('H') => self.open_history(),
            KeyCode::Tab => self.cycle(true),
            KeyCode::BackTab => self.cycle(false),
            KeyCode::Esc if self.searching_diff().is_some() => self.within = None,
            KeyCode::Char('h') | KeyCode::Left | KeyCode::Esc if self.focus == Focus::Diff => {
                self.stop_lines();
                self.focus = Focus::List;
            }
            KeyCode::Char('/') if self.on_lines() => self.search_diff(),
            KeyCode::Char('/') if self.view == View::Status => {
                self.search = Some(Search::new());
                self.apply_status();
            }
            KeyCode::Char('/') if self.view == View::Log && self.log.open.is_none() => self.search_commits(),
            KeyCode::Char(n @ ('n' | 'N')) if self.on_results() && self.searching_diff().is_none() => self.select(self.log.sel.saturating_add_signed(if n == 'n' { 1 } else { -1 })),
            KeyCode::Char(n @ ('n' | 'N')) if self.within.is_some() || self.search.is_some() => self.next_match(n == 'n'),
            KeyCode::Esc if self.view == View::Status && self.search.is_some() => {
                self.stop_search();
                self.apply_status();
            }
            KeyCode::Esc if self.within.is_some() && !self.inside() => self.within = None,
            KeyCode::Esc => self.close(),
            KeyCode::Char('h') | KeyCode::Left => self.back(),
            KeyCode::Char('l') | KeyCode::Right | KeyCode::Enter => self.open(),
            KeyCode::Char(' ') => self.toggle_stage(),
            KeyCode::Char('u') => self.unstage(),
            KeyCode::Char('r') if on_commit => self.start_reword(),
            KeyCode::Char('r') => {
                self.rendered.clear();
                self.github.refresh(true);
                self.refresh();
            }
            KeyCode::Char('P') => self.push(),
            KeyCode::Char('p') => self.start_job("pulling", Repo::pull),
            _ => {}
        }
    }
}

type Rendered = (Vec<DiffLine>, Vec<DiffFile>);

fn count_changes<'a>(lines: impl Iterator<Item = &'a DiffLine>) -> (u32, u32) {
    lines.fold((0, 0), |(adds, dels), l| (adds + u32::from(l.kind == LineKind::Add), dels + u32::from(l.kind == LineKind::Del)))
}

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
