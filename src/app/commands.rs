use crossterm::event::{KeyCode, KeyEvent};

use super::{App, View};
use crate::config::{self, Setting, THEME, Value};
use crate::palette::{Command, Do, Outcome, Page, Palette};
use crate::themes::{self, Theme};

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
            Do::Step(row) => self.click_step(row),
            Do::Settings => self.open_page(Page::new("settings", self.settings())),
            Do::Toggle(setting) => self.toggle(setting),
            Do::Themes => self.open_page(self.themes()),
            Do::ShowTheme(name) => self.theme = Theme::named(&name),
            Do::SaveTheme(name) => {
                self.save_setting(&THEME, Value::Text(name.into()));
                if let Some(p) = self.palette.as_mut() {
                    p.page.cancel = None;
                    let outcome = p.back();
                    self.palette_outcome(outcome);
                }
            }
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
            .map(|s| (s, if s.key == THEME.key { Do::Themes } else { Do::Toggle(s) }))
            .map(|(s, run)| Command { note: s.label, value: self.config.get(s).shown(), ..Command::new("", s.key, run) })
            .collect()
    }

    fn themes(&self) -> Page {
        let current = self.config.text(&THEME);
        let row = |(name, note): (&'static str, &'static str)| Command {
            note,
            value: if name == current { "current".into() } else { String::new() },
            preview: Some(Do::ShowTheme(name.into())),
            ..Command::new("", name, Do::SaveTheme(name))
        };
        let sel = themes::all().position(|(name, _)| name == current).unwrap_or(0);
        Page { sel, cancel: Some(Do::ShowTheme(current.into())), ..Page::new("theme", themes::all().map(row).collect()) }
    }

    fn toggle(&mut self, setting: &'static Setting) {
        let Value::Bool(on) = *self.config.get(setting) else { return };
        self.save_setting(setting, Value::Bool(!on));
    }

    fn save_setting(&mut self, setting: &'static Setting, value: Value) {
        if let Err(e) = self.config.set(setting, value) {
            self.error = Some(e);
        }
        self.apply_config();
        for c in self.palette.iter_mut().flat_map(Palette::commands_mut) {
            match c.run {
                Do::Toggle(s) => c.value = self.config.get(s).shown(),
                Do::Themes => c.value = self.config.get(&THEME).shown(),
                _ => {}
            }
        }
    }

    pub(super) fn commands(&self) -> Vec<Command> {
        let mut list = Vec::new();
        let mut add = |key, label, code| list.push(Command::new(key, label, Do::Key(KeyEvent::from(code))));
        let on_commit = self.on_commit();
        if self.on_lines() && !self.on_hunks() && !self.selecting() {
            add("v", "select lines", KeyCode::Char('v'));
        }
        match self.view {
            _ if self.selecting() => {
                add("y", "copy selected lines", KeyCode::Char('y'));
                if self.picked().is_some() {
                    add("space", if self.on_staged() { "unstage selected lines" } else { "stage selected lines" }, KeyCode::Char(' '));
                    add("x", "discard selected lines", KeyCode::Char('x'));
                }
                add("j", "extend selection down", KeyCode::Char('j'));
                add("k", "extend selection up", KeyCode::Char('k'));
                add("o", "move the other end of the selection", KeyCode::Char('o'));
                add("esc", "stop selecting", KeyCode::Esc);
            }
            View::Status if self.on_hunks() => {
                add("space", if self.on_staged() { "unstage hunk" } else { "stage hunk" }, KeyCode::Char(' '));
                add("v", "select lines", KeyCode::Char('v'));
                add("x", "discard hunk", KeyCode::Char('x'));
                add("d", "next hunk", KeyCode::Char('d'));
                add("u", "previous hunk", KeyCode::Char('u'));
                add("c", "commit staged changes", KeyCode::Char('c'));
                add("a", "stage or unstage all", KeyCode::Char('a'));
            }
            View::Status => {
                add("c", "commit staged changes", KeyCode::Char('c'));
                add("space", self.stage_label(), KeyCode::Char(' '));
                add("u", "unstage the whole file", KeyCode::Char('u'));
                add("a", "stage or unstage all", KeyCode::Char('a'));
                add("d", "discard changes", KeyCode::Char('d'));
                add("/", "grep changes", KeyCode::Char('/'));
            }
            View::Branches => add("space", "checkout branch", KeyCode::Char(' ')),
            View::Log if on_commit => {
                add("enter", "show files", KeyCode::Enter);
                add("r", "reword commit", KeyCode::Char('r'));
                add("d", "drop commit", KeyCode::Char('d'));
                add("/", "search commits", KeyCode::Char('/'));
                add("o", "open checks on github", KeyCode::Char('o'));
            }
            View::Log if self.log.open.is_none() && !self.histories.is_empty() => {
                add("enter", "show files", KeyCode::Enter);
                add("/", "search commits", KeyCode::Char('/'));
                add("o", "open checks on github", KeyCode::Char('o'));
                add("esc", if self.query().is_some() { "clear search" } else { "leave file history" }, KeyCode::Esc);
            }
            View::Log => add("esc", if self.history_path().is_none() { "back to commits" } else { "back to file history" }, KeyCode::Esc),
            View::Github => {}
        }
        if self.tree().is_some_and(|t| t.selected().is_some()) {
            add("H", "file history", KeyCode::Char('H'));
        }
        if self.on_lines() {
            add("/", "search the diff", KeyCode::Char('/'));
        }
        if self.search.is_some() || self.within.is_some() || self.on_results() {
            add("n", "next match", KeyCode::Char('n'));
            add("N", "previous match", KeyCode::Char('N'));
            if self.searching_diff().is_some() || (self.view == View::Status && self.search.is_some()) {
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
        add("q", if self.inside() { "back" } else { "quit" }, KeyCode::Char('q'));
        list.push(Command::new(",", "settings", Do::Settings));
        list.extend(self.settings());
        if self.view == View::Github {
            list.splice(0..0, self.github_commands());
        }
        list
    }
}
