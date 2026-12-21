use super::{App, View};
use crate::git::{Change, Kind, Repo};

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

    pub(super) fn poll_index(&mut self, block: bool) {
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
}
