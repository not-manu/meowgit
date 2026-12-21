use crossterm::event::{KeyCode, KeyEvent};

use super::{App, View};
use crate::config::{self, Setting, Value};
use crate::palette::{Command, Do, Outcome, Page, Palette};

impl App {
    pub(super) fn palette_key(&mut self, key: KeyEvent) {
        let Some(p) = self.palette.as_mut() else { return };
        let outcome = p.key(key);
        self.palette_outcome(outcome);
    }

    pub(super) fn palette_pick(&mut self, i: usize) {
        let Some(p) = self.palette.as_mut() else { return };
        let outcome = p.pick(i);
        self.palette_outcome(outcome);
    }

    pub(super) fn close_palette(&mut self) {
        while let Some(p) = self.palette.as_mut() {
            let outcome = p.back();
            self.palette_outcome(outcome);
        }
    }

    fn palette_outcome(&mut self, outcome: Outcome) {
        match outcome {
            Outcome::Stay => {}
            Outcome::Run(what) => self.run(what),
            Outcome::Close(undo) => {
                self.palette = None;
                if let Some(undo) = undo {
                    self.run(undo);
                }
            }
        }
    }

    pub(super) fn run(&mut self, what: Do) {
        match what {
            Do::Key(key) => {
                self.palette = None;
                self.key(key);
            }
            Do::Tab(tab) => {
                self.palette = None;
                self.open_tab(tab);
            }
            Do::Settings => self.open_page(Page::new("settings", self.settings())),
            Do::Toggle(setting) => self.toggle(setting),
        }
    }

    fn open_page(&mut self, page: Page) {
        match &mut self.palette {
            Some(p) => p.open(page),
            None => self.palette = Some(Palette::new(page)),
        }
    }

    fn settings(&self) -> Vec<Command> {
        config::ALL
            .into_iter()
            .map(|s| Command { note: s.label, value: self.config.get(s).shown(), ..Command::new("", s.key, Do::Toggle(s)) })
            .collect()
    }

    fn toggle(&mut self, setting: &'static Setting) {
        let Value::Bool(on) = *self.config.get(setting) else { return };
        if let Err(e) = self.config.set(setting, Value::Bool(!on)) {
            self.error = Some(e);
        }
        self.apply_config();
        for c in self.palette.iter_mut().flat_map(Palette::commands_mut) {
            if let Do::Toggle(s) = c.run {
                c.value = self.config.get(s).shown();
            }
        }
    }

    pub(super) fn commands(&self) -> Vec<Command> {
        let mut list = Vec::new();
        let mut add = |key, label, code| list.push(Command::new(key, label, Do::Key(KeyEvent::from(code))));
        let on_commit = self.on_commit();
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
            View::Log if self.log.open.is_none() && !self.histories.is_empty() => {
                add("enter", "show files", KeyCode::Enter);
                add("o", "open checks on github", KeyCode::Char('o'));
                add("esc", "leave file history", KeyCode::Esc);
            }
            View::Log => add("esc", if self.histories.is_empty() { "back to commits" } else { "back to file history" }, KeyCode::Esc),
            View::Github => {}
        }
        if self.tree().is_some_and(|t| t.selected().is_some()) {
            add("H", "file history", KeyCode::Char('H'));
        }
        if self.search.is_some() {
            add("n", "next match", KeyCode::Char('n'));
            add("N", "previous match", KeyCode::Char('N'));
            if self.view == View::Status {
                add("esc", "clear search", KeyCode::Esc);
            }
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
                View::Github => add("4", "go to github", KeyCode::Char('4')),
            }
        }
        add("0", if self.view == View::Github { "focus github view" } else { "focus diff" }, KeyCode::Char('0'));
        add("tab", "next panel", KeyCode::Tab);
        add("shift-tab", "previous panel", KeyCode::BackTab);
        add("q", "quit", KeyCode::Char('q'));
        list.push(Command::new(",", "settings", Do::Settings));
        list.extend(self.settings());
        if self.view == View::Github {
            list.splice(0..0, self.github_commands());
        }
        list
    }
}
