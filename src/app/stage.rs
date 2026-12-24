use std::sync::mpsc::{Receiver, Sender, channel};

use super::{App, View};
use crate::git::{Change, IndexOp, Kind, Patch, Repo};
use crate::highlight::Lang;

type Status = Result<(Vec<Change>, gix::worktree::Index), String>;

enum Done {
    Op(Result<(), String>),
    Status(Status),
}

#[derive(Default)]
pub(super) struct Queue {
    link: Option<(Sender<IndexOp>, Receiver<Done>)>,
    pending: usize,
    settling: bool,
    failed: bool,
}

#[derive(Default)]
pub struct Review {
    pub staged: usize,
    pub partly: usize,
    pub total: usize,
}

fn worker() -> (Sender<IndexOp>, Receiver<Done>) {
    let (tx, ops) = channel();
    let (done, rx) = channel();
    std::thread::spawn(move || {
        let mut next = None;
        while let Some(op) = next.take().or_else(|| ops.recv().ok()) {
            let result = Repo::discover().and_then(|mut repo| repo.run(&op));
            if done.send(Done::Op(result.map_err(|e| e.to_string()))).is_err() {
                break;
            }
            next = ops.try_recv().ok();
            if next.is_none() {
                let _ = done.send(Done::Status(Repo::discover().map_err(|e| e.to_string()).and_then(|mut repo| status(&mut repo))));
            }
        }
    });
    (tx, rx)
}

fn status(repo: &mut Repo) -> Status {
    let changes = repo.status(|_| ()).map_err(|e| e.to_string())?;
    Ok((changes, repo.index()))
}

impl App {
    pub(super) fn toggle_stage(&mut self) {
        match self.view {
            View::Branches => self.checkout(),
            View::Status => self.toggle_files(self.row_changes()),
            View::Log | View::Github => {}
        }
    }

    pub(super) fn toggle_file(&mut self) {
        if let Some(file) = self.file_here().cloned() {
            self.toggle_files(vec![file]);
        }
    }

    fn toggle_files(&mut self, files: Vec<Change>) {
        let stage = files.iter().any(|c| c.unstaged.is_some());
        if let [file] = &files[..]
            && !stage
            && let Some(edit) = self.repo.rewind(&file.path)
        {
            self.send(IndexOp::Edit(edit));
            return self.show_change(file);
        }
        self.set_stage(files, stage);
    }

    pub(super) fn unstage(&mut self) {
        if self.view == View::Status {
            self.set_stage(self.row_changes(), false);
        }
    }

    pub(super) fn row_changes(&self) -> Vec<Change> {
        self.status.files().into_iter().map(|i| self.status.changes[i].clone()).collect()
    }

    fn set_stage(&mut self, mut files: Vec<Change>, stage: bool) {
        files.retain(|c| if stage { c.unstaged.is_some() } else { c.staged.is_some() });
        if files.is_empty() {
            if !self.all_changes.is_empty() {
                self.error = Some("nothing staged".into());
            }
            return;
        }
        for file in &files {
            if !stage {
                self.repo.forget(&file.path);
            } else if file.staged.is_some() {
                self.repo.remember(file);
                self.repo.set_whole(&file.path, true);
            }
        }
        let paths: Vec<String> = files.iter().flat_map(|c| c.from.iter().chain([&c.path]).cloned()).collect();
        let mut changes = self.all_changes.clone();
        for c in changes.iter_mut().filter(|c| paths.contains(&c.path)) {
            if stage {
                c.staged = match (c.staged, c.unstaged.take()) {
                    (Some(Kind::Added), _) | (_, Some(Kind::Untracked)) => Some(Kind::Added),
                    (_, kind) => kind,
                };
            } else {
                c.unstaged = match (c.staged.take(), c.unstaged) {
                    (Some(Kind::Added | Kind::Renamed | Kind::Copied), Some(Kind::Deleted)) => None,
                    (Some(Kind::Added | Kind::Renamed | Kind::Copied), _) => Some(Kind::Untracked),
                    (staged, unstaged) => unstaged.or(staged),
                };
                c.from = None;
            }
        }
        changes.retain(|c| c.staged.is_some() || c.unstaged.is_some());
        self.all_changes = changes;
        self.apply_status();
        self.load_diff();
        self.send(if stage { IndexOp::Stage(paths) } else { IndexOp::Unstage(paths) });
    }

    pub(super) fn stage_picked(&mut self) {
        let Some(patch) = self.picked_patch() else { return };
        match self.repo.index_edit(&patch) {
            Ok(edit) => {
                self.land_after(&patch, false);
                if let Some((file, _)) = self.picked() {
                    let base = file.recent.as_ref().filter(|_| patch.base.is_some());
                    let colors = [base.map_or(file.colors[0], |recent| recent.colors), file.colors[1]];
                    self.highlight.blend(Lang::detect(&file.path), edit.data(), colors, &edit.origin);
                }
                if !patch.staged {
                    self.repo.remember(&patch.change);
                }
                self.forget_older(&patch);
                self.send(IndexOp::Edit(edit));
                self.show_change(&patch.change);
            }
            Err(e) => self.refuse(e),
        }
    }

    pub(super) fn discard_picked(&mut self, patch: &Patch) {
        match self.repo.discard_lines(patch) {
            Ok(()) => {
                self.land_after(patch, true);
                self.forget_older(patch);
                self.show_change(&patch.change);
                self.send(IndexOp::Check);
            }
            Err(e) => self.refuse(e),
        }
    }

    fn forget_older(&mut self, patch: &Patch) {
        if patch.staged && patch.base.is_none() {
            self.repo.forget(&patch.change.path);
        }
    }

    pub(super) fn refuse(&mut self, problem: anyhow::Error) {
        self.refresh();
        self.error = Some(problem.to_string());
    }

    fn show_change(&mut self, change: &Change) {
        let now = self.repo.recheck(change);
        self.repo.set_whole(&now.path, now.unstaged.is_none());
        for c in self.all_changes.iter_mut().filter(|c| c.path == now.path) {
            *c = now.clone();
        }
        self.all_changes.retain(|c| c.staged.is_some() || c.unstaged.is_some());
        self.apply_status();
        self.load_diff();
    }

    fn send(&mut self, op: IndexOp) {
        self.repo.hold(&op);
        let (tx, _) = self.index.link.get_or_insert_with(worker);
        if tx.send(op).is_ok() {
            self.index.pending += 1;
            self.index.settling = true;
        }
    }

    pub fn staged_label(&self) -> Option<&'static str> {
        let files = self.status.files();
        let any = |side: fn(&Change) -> bool| files.iter().any(|&i| side(&self.status.changes[i]));
        match (any(|c| c.staged.is_some()), any(|c| c.unstaged.is_some())) {
            (true, true) => Some("partly staged"),
            (true, false) => Some("staged changes"),
            (false, true) => Some("unstaged changes"),
            (false, false) => None,
        }
    }

    pub fn review(&self) -> Review {
        let mut review = Review { total: self.all_changes.len(), ..Default::default() };
        for change in &self.all_changes {
            match (change.staged, change.unstaged) {
                (Some(_), None) => review.staged += 1,
                (Some(_), Some(_)) => review.partly += 1,
                _ => {}
            }
        }
        review
    }

    pub fn has_edits(&self) -> bool {
        self.row_change().is_some_and(|c| c.staged.is_some() && (c.unstaged.is_some() || self.repo.base(&c.path).is_some()))
    }

    pub fn stage_label(&self) -> &'static str {
        match (self.row_change().is_none_or(|c| c.unstaged.is_some()), self.has_edits()) {
            (true, false) => "stage",
            (true, true) => "stage edits",
            (false, true) => "unstage edits",
            (false, false) => "unstage",
        }
    }

    pub fn file_label(&self) -> &'static str {
        match self.file_here().filter(|c| c.unstaged.is_none()) {
            Some(c) if self.repo.base(&c.path).is_some() => "unstage edits",
            Some(_) => "unstage file",
            None => "stage file",
        }
    }

    fn file_here(&self) -> Option<&Change> {
        self.row_change().or_else(|| {
            let line = self.here();
            let file = self.files.iter().rfind(|f| f.lines.start <= line + 1)?;
            self.all_changes.iter().find(|c| c.path == file.path)
        })
    }

    fn row_change(&self) -> Option<&Change> {
        self.status.changes.get(self.status.selected()?.change?)
    }

    pub fn index_busy(&self) -> bool {
        self.index.settling
    }

    pub fn finish_index(&mut self) {
        while self.index.pending > 0 && self.next_done(true) {}
    }

    pub(super) fn poll_index(&mut self, block: bool) {
        if block {
            self.finish_index();
            if self.index.settling {
                let status = status(&mut self.repo);
                self.settle(status);
            }
        } else {
            while self.index.settling && self.next_done(false) {}
        }
    }

    fn next_done(&mut self, block: bool) -> bool {
        let Some((_, rx)) = &self.index.link else { return false };
        let Some(done) = (if block { rx.recv().ok() } else { rx.try_recv().ok() }) else { return false };
        match done {
            Done::Op(result) => {
                self.index.pending -= 1;
                if let Err(e) = result {
                    self.error = Some(e);
                    self.index.failed = true;
                }
            }
            Done::Status(status) if self.index.pending == 0 => self.settle(status),
            Done::Status(_) => {}
        }
        true
    }

    fn settle(&mut self, status: Status) {
        self.index.settling = false;
        match status {
            Ok((changes, index)) => {
                self.repo.settle(index);
                self.all_changes = changes;
                self.apply_status();
            }
            Err(e) => {
                self.repo.settle(self.repo.index());
                self.error = Some(e);
            }
        }
        if std::mem::take(&mut self.index.failed) {
            self.load_diff();
        }
    }
}
