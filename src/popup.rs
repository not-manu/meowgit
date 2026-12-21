use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::edit::{Edit, Event};
use crate::git::{Change, Patch};
use crate::github::Reply;

#[derive(Clone)]
pub enum Action {
    Discard { files: Vec<Change>, unstaged_only: bool },
    DiscardLines(Patch),
    Commit,
    Reword { id: gix::ObjectId, body: String },
    Drop { id: gix::ObjectId, parent: gix::ObjectId },
    Reply(Reply),
}

impl Action {
    pub fn verb(&self) -> &'static str {
        match self {
            Action::Discard { .. } | Action::DiscardLines(_) => "discard",
            Action::Commit => "commit",
            Action::Reword { .. } => "reword",
            Action::Drop { .. } => "drop",
            Action::Reply(_) => "send",
        }
    }
}

pub struct Item {
    pub key: char,
    pub label: String,
    pub action: Action,
}

pub enum Popup {
    Menu { title: String, items: Vec<Item>, sel: usize },
    Input { title: String, edit: Edit, action: Action },
}

pub enum Outcome {
    Stay,
    Close,
    Run(Action, String),
}

impl Popup {
    pub fn key(&mut self, key: KeyEvent) -> Outcome {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match self {
            Popup::Menu { items, sel, .. } => match key.code {
                KeyCode::Esc | KeyCode::Char('q') => Outcome::Close,
                KeyCode::Char('c') if ctrl => Outcome::Close,
                KeyCode::Char('j') | KeyCode::Down => {
                    *sel = (*sel + 1).min(items.len().saturating_sub(1));
                    Outcome::Stay
                }
                KeyCode::Char('k') | KeyCode::Up => {
                    *sel = sel.saturating_sub(1);
                    Outcome::Stay
                }
                KeyCode::Enter => items.get(*sel).map_or(Outcome::Close, |i| Outcome::Run(i.action.clone(), String::new())),
                KeyCode::Char(c) => match items.iter().find(|i| i.key == c) {
                    Some(item) => Outcome::Run(item.action.clone(), String::new()),
                    None => Outcome::Stay,
                },
                _ => Outcome::Stay,
            },
            Popup::Input { edit, action, .. } => match edit.key(key) {
                Event::Cancel => Outcome::Close,
                Event::Submit if !edit.text.trim().is_empty() => Outcome::Run(action.clone(), edit.text.clone()),
                _ => Outcome::Stay,
            },
        }
    }
}
