use crossterm::event::KeyEvent;

use super::hunks::describe;
use super::{App, View};
use crate::edit::Edit;
use crate::git::{Change, Commit, Sync};
use crate::popup::{Action, Item, Outcome, Popup};

impl App {
    pub(super) fn start_commit(&mut self) {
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

    pub(super) fn start_reword(&mut self) {
        let Some(commit) = self.unpushed("reword") else { return };
        let body = commit.message.split_once('\n').map_or(String::new(), |(_, rest)| format!("\n{rest}"));
        let (action, text) = (Action::Reword { id: commit.id, body }, commit.subject.clone());
        self.popup = Some(Popup::Input { title: "reword commit".into(), edit: Edit::new(text, true), action });
    }

    pub(super) fn start_drop(&mut self) {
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

    pub(super) fn start_discard(&mut self) {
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

    pub(super) fn start_discard_picked(&mut self) {
        let Some(patch) = self.picked_patch() else { return };
        if let Err(e) = self.repo.verify(&patch) {
            return self.refuse(e);
        }
        let (title, label) = describe(&patch);
        self.popup = Some(Popup::Menu { title, items: vec![Item { key: 'x', label, action: Action::DiscardLines(patch) }], sel: 0 });
    }

    pub(super) fn popup_key(&mut self, key: KeyEvent) {
        let Some(popup) = self.popup.as_mut() else { return };
        match popup.key(key) {
            Outcome::Stay => {}
            Outcome::Close => self.close_popup(),
            Outcome::Run(Action::Reply(reply), text) => self.send_reply(reply, text),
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
                    Action::DiscardLines(ref patch) => return self.discard_picked(patch),
                    Action::Reply(_) => Ok(()),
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
}
