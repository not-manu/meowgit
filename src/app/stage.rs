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
    pub(super) fn toggle_stage(&mut self, all: bool) {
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
        self.send(if stage { IndexOp::Stage(paths) } else { IndexOp::Unstage(paths) });
    }

    pub(super) fn stage_picked(&mut self) {
        let Some(patch) = self.picked_patch() else { return };
        match self.repo.index_edit(&patch) {
            Ok(edit) => {
                self.land_after(&patch, false);
                if let Some((file, _)) = self.picked() {
                    self.highlight.blend(Lang::detect(&file.path), edit.data(), file.colors, &edit.origin);
                }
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
                self.show_change(&patch.change);
                self.send(IndexOp::Check);
            }
            Err(e) => self.refuse(e),
        }
    }

    pub(super) fn refuse(&mut self, problem: anyhow::Error) {
        self.refresh();
        self.error = Some(problem.to_string());
    }

    fn show_change(&mut self, change: &Change) {
        let now = self.repo.recheck(change);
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
