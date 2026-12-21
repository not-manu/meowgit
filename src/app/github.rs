use crossterm::event::{KeyCode, KeyEvent};

use super::{App, View};
use crate::ci::State;
use crate::gh::{self, Trouble};
use crate::github::Tab;
use crate::palette::{Command, Do};

impl App {
    pub(super) fn github_key(&mut self, key: KeyEvent) -> bool {
        match key.code {
            KeyCode::Enter if self.github.blocked().is_some() => self.connect(),
            KeyCode::Char('[') => self.open_tab(self.github.tab.next(false)),
            KeyCode::Char(']') => self.open_tab(self.github.tab.next(true)),
            _ => return false,
        }
        true
    }

    pub(super) fn github_commands(&self) -> Vec<Command> {
        let key = |key, label, code| Command::new(key, label, Do::Key(KeyEvent::from(code)));
        if self.github.blocked().is_some() {
            return vec![key("enter", "connect github", KeyCode::Enter)];
        }
        let tabs = Tab::ALL.into_iter().filter(|t| *t != self.github.tab).map(|t| Command { note: "github tab", ..Command::new("", t.name(), Do::Tab(t)) });
        [key("enter", "show jobs", KeyCode::Enter), key("o", "open run on github", KeyCode::Char('o'))].into_iter().chain(tabs).collect()
    }

    pub(super) fn open_tab(&mut self, tab: Tab) {
        self.switch(View::Github);
        if self.github.tab != tab {
            self.github.tab = tab;
            self.load_diff();
        }
    }

    pub(super) fn open_run(&self) {
        let ci = &self.github.ci;
        let run = match self.view {
            View::Github => self.github.selected_run(),
            View::Log => self.log.selected().and_then(|c| {
                ci.for_commit(&c.id).find(|r| r.state == State::Failure).or_else(|| ci.for_commit(&c.id).next())
            }),
            _ => None,
        };
        if let Some(run) = run {
            ci.open(run.id);
        }
    }

    fn connect(&mut self) {
        match self.github.blocked() {
            Some(Trouble::LoggedOut) => self.github.login = true,
            _ => gh::browse(gh::HOME),
        }
    }
}
