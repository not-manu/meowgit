use crossterm::event::{KeyCode, KeyEvent};

use super::{App, Focus, View};
use crate::ci::State;
use crate::edit::{Edit, Event};
use crate::gh::{self, Trouble};
use crate::github::{Find, Reply, Tab, Text};
use crate::highlight::Lang;
use crate::palette::{Command, Do};
use crate::popup::{Action, Popup};

const LEAD: usize = 3;

impl App {
    pub(super) fn github_key(&mut self, key: KeyEvent) -> bool {
        let in_log = self.github.log.is_some();
        match key.code {
            KeyCode::Enter if self.github.blocked().is_some() => self.connect(),
            KeyCode::Char('[') => self.open_tab(self.github.tab.next(false)),
            KeyCode::Char(']') => self.open_tab(self.github.tab.next(true)),
            KeyCode::Char('c') => self.start_reply(),
            KeyCode::Char('/') if in_log => {
                if let Some(log) = self.github.log.as_mut().filter(|l| l.log().is_some()) {
                    log.find = Some(Find { input: Edit::new(String::new(), false), typing: true, hits: Vec::new() });
                }
            }
            KeyCode::Char('e') if in_log => self.jump_log(true, true),
            KeyCode::Char('E') if in_log => self.jump_log(false, true),
            KeyCode::Char('n') if in_log => self.jump_log(true, false),
            KeyCode::Char('N') if in_log => self.jump_log(false, false),
            KeyCode::Char('r') if in_log => {
                if let Some(Text::Failed(_)) = self.github.log.as_ref().map(|l| &l.text) {
                    self.close_log();
                    self.open_github();
                }
            }
            KeyCode::Esc if self.github.log.as_ref().is_some_and(|l| l.find.is_some()) => self.clear_find(),
            KeyCode::Char('h') | KeyCode::Left | KeyCode::Esc if in_log => self.close_log(),
            _ => return false,
        }
        true
    }

    pub(super) fn github_commands(&self) -> Vec<Command> {
        let key = |key, label, code| Command::new(key, label, Do::Key(KeyEvent::from(code)));
        if self.github.blocked().is_some() {
            return vec![key("enter", "connect github", KeyCode::Enter)];
        }
        let mut list = match (self.github.tab, &self.github.log) {
            (Tab::Actions, Some(log)) => {
                let mut list = vec![
                    key("e", "next error", KeyCode::Char('e')),
                    key("E", "previous error", KeyCode::Char('E')),
                    key("/", "search the log", KeyCode::Char('/')),
                ];
                if log.find.is_some() {
                    list.extend([key("n", "next match", KeyCode::Char('n')), key("N", "previous match", KeyCode::Char('N'))]);
                }
                list.extend([key("esc", "back to jobs", KeyCode::Esc), key("o", "open job on github", KeyCode::Char('o'))]);
                list
            }
            (Tab::Actions, None) if self.focus == Focus::Diff => {
                vec![key("enter", "show log", KeyCode::Enter), key("o", "open job on github", KeyCode::Char('o')), key("esc", "back to runs", KeyCode::Esc)]
            }
            (Tab::Actions, None) => vec![key("enter", "show jobs", KeyCode::Enter), key("o", "open run on github", KeyCode::Char('o'))],
            (Tab::Prs, _) => vec![key("enter", "read pr", KeyCode::Enter), key("c", "reply to pr", KeyCode::Char('c')), key("o", "open pr on github", KeyCode::Char('o'))],
            (Tab::Issues, _) => vec![key("enter", "read issue", KeyCode::Enter), key("c", "reply to issue", KeyCode::Char('c')), key("o", "open issue on github", KeyCode::Char('o'))],
        };
        list.extend(Tab::ALL.into_iter().filter(|t| *t != self.github.tab).map(|t| {
            let shortcut = if t == self.github.tab.next(true) { "]" } else { "[" };
            Command { note: "github tab", ..Command::new(shortcut, t.name(), Do::Tab(t)) }
        }));
        list
    }

    pub(super) fn open_tab(&mut self, tab: Tab) {
        self.switch(View::Github);
        if self.github.tab != tab {
            self.github.open_tab(tab);
            self.load_diff();
        }
    }

    pub(super) fn browse(&self) {
        let github = &self.github;
        let run = match self.view {
            View::Github => {
                if let (Some(threads), Some(slug)) = (github.threads(), &github.slug) {
                    if let Some(thread) = threads.selected() {
                        gh::detach("gh", &[threads.kind.command(), "view", &thread.number.to_string(), "-R", slug, "--web"]);
                    }
                    return;
                }
                let job = github.log.as_ref().map(|l| l.job).or_else(|| github.run.as_ref().filter(|_| self.on_steps())?.place().map(|p| p.job));
                if let Some(job) = job {
                    return github.ci.open_job(job);
                }
                github.selected_run()
            }
            View::Log => self.log.selected().and_then(|c| {
                github.ci.for_commit(&c.id).find(|r| r.state == State::Failure).or_else(|| github.ci.for_commit(&c.id).next())
            }),
            _ => None,
        };
        if let Some(run) = run {
            github.ci.open(run.id);
        }
    }

    fn connect(&mut self) {
        match self.github.blocked() {
            Some(Trouble::LoggedOut) => self.github.login = true,
            _ => gh::browse(gh::HOME),
        }
    }

    pub fn lay_out_github(&mut self, width: u16) {
        if self.view != View::Github {
            return;
        }
        let highlight = &mut self.highlight;
        if let Some(threads) = self.github.threads_mut() {
            threads.lay_out(width as usize, &mut |name, code| highlight.request(language(name), code.as_bytes()));
            self.scroll = self.scroll.min(threads.rows().len().saturating_sub(1));
        }
    }

    pub(super) fn poll_github(&mut self) -> bool {
        let polled = self.github.poll(self.view == View::Github && self.focus == Focus::Diff);
        if polled.view && self.view == View::Github {
            self.reload_keep();
            if self.on_steps() && self.focus == Focus::Diff && !self.github.run.as_ref().is_some_and(|r| r.moved()) {
                self.show_step();
            }
        }
        if polled.sent && self.view == View::Github {
            self.lay_out_github(self.hits.diff.width);
            self.scroll = self.last_page();
        }
        if polled.log && let Some(log) = &mut self.github.log {
            let line = log.land();
            self.show_line(line);
        }
        if self.popup.is_none()
            && self.palette.is_none()
            && !self.finding()
            && !self.search.as_ref().is_some_and(|s| s.typing)
            && let Some((reply, why)) = self.github.unsent.take()
        {
            self.open_reply(reply);
            self.error = Some(why);
        }
        polled.ci
    }

    pub(super) fn open_github(&mut self) {
        if !self.on_steps() || self.focus == Focus::List {
            self.focus = Focus::Diff;
            if self.on_steps() {
                self.show_step();
            }
            return;
        }
        match self.github.open_log(self.scroll) {
            Ok(()) => self.scroll = 0,
            Err(why) => self.error = Some(why.into()),
        }
    }

    pub(super) fn on_steps(&self) -> bool {
        self.view == View::Github && self.github.tab == Tab::Actions && self.github.log.is_none() && self.github.blocked().is_none()
    }

    pub(super) fn step_by(&mut self, delta: isize) {
        let Some(run) = self.github.run.as_mut().filter(|r| r.cursor().is_some()) else { return self.scroll_by(delta) };
        run.step_by(delta);
        self.show_step();
    }

    pub(super) fn click_step(&mut self, row: usize) {
        let focused = self.focus == Focus::Diff;
        self.focus = Focus::Diff;
        if self.github.run.as_mut().is_some_and(|run| run.choose(row)) && focused {
            self.open_github();
        }
    }

    fn show_step(&mut self) {
        let Some(run) = &self.github.run else { return };
        let Some(line) = run.cursor().map(|row| row + 2) else { return };
        let first = run.rows.iter().take(line - 2).flatten().all(|r| r.place.is_none());
        let top = if first { 0 } else { line.saturating_sub(LEAD) };
        self.scroll = self.scroll.min(top).max((line + 2).min(self.main_len()).saturating_sub(self.page));
    }

    pub(super) fn close_log(&mut self) {
        if let Some(log) = self.github.log.take() {
            self.scroll = log.back;
        }
    }

    fn show_line(&mut self, line: usize) {
        let last = self.github.log.as_ref().and_then(|l| Some(l.log()?.lines.get(line)?.text.starts_with("Process completed with exit code"))).unwrap_or(false);
        self.scroll = line.saturating_sub(if last { self.page * 3 / 4 } else { LEAD });
    }

    fn jump_log(&mut self, forward: bool, errors: bool) {
        let (scroll, page) = (self.scroll, self.page);
        let Some(log) = &mut self.github.log else { return };
        log.mark.take_if(|mark| !(scroll..scroll + page).contains(mark));
        match log.jump(scroll, forward, errors) {
            Some(line) => self.show_line(line),
            None if errors && log.log().is_some() => self.error = Some("no errors in this log".into()),
            None => {}
        }
    }

    pub(super) fn last_page(&self) -> usize {
        let len = self.main_len();
        let Some(log) = self.github.log.as_ref().and_then(|l| l.log()).filter(|_| self.view == View::Github) else { return len.saturating_sub(self.page) };
        let room = crate::ui::log_room(log, self.hits.diff.width);
        let mut left = self.page;
        let fits = log.lines.iter().rev().take_while(|line| {
            let height = crate::ui::log_height(line, room);
            let fits = height <= left;
            left = left.saturating_sub(height);
            fits
        });
        len - fits.count().max(1).min(len)
    }

    pub(super) fn finding(&self) -> bool {
        self.view == View::Github && self.github.log.as_ref().and_then(|l| l.find.as_ref()).is_some_and(|f| f.typing)
    }

    pub(super) fn find_key(&mut self, key: KeyEvent) {
        let Some(log) = &mut self.github.log else { return };
        let Some(find) = &mut log.find else { return };
        match find.input.key(key) {
            Event::Stay | Event::Changed => {}
            Event::Submit if !find.input.text.is_empty() => {
                log.search();
                self.jump_log(true, false);
            }
            Event::Submit | Event::Cancel => self.clear_find(),
        }
    }

    fn clear_find(&mut self) {
        if let Some(log) = &mut self.github.log {
            log.find = None;
        }
    }

    fn start_reply(&mut self) {
        let Some(threads) = self.github.threads() else { return };
        let Some(thread) = threads.selected().filter(|_| self.github.blocked().is_none()) else { return };
        if self.github.sending().is_some() {
            self.error = Some("still sending your last reply".into());
            return;
        }
        self.open_reply(Reply { kind: threads.kind, number: thread.number, title: thread.title.clone() });
    }

    fn open_reply(&mut self, reply: Reply) {
        let text = self.github.drafts.get(&reply.key()).cloned().unwrap_or_default();
        self.popup = Some(Popup::Input { title: format!("reply to #{} {}", reply.number, reply.title), edit: Edit::long(text), action: Action::Reply(reply) });
    }

    pub(super) fn send_reply(&mut self, reply: Reply, text: String) {
        self.popup = None;
        self.github.drafts.remove(&reply.key());
        self.github.send(reply, text, self.config.on(&crate::config::SIGNATURE));
    }

    pub(super) fn close_popup(&mut self) {
        if let Some(Popup::Input { edit, action: Action::Reply(reply), .. }) = self.popup.take() {
            match edit.text.trim().is_empty() {
                true => self.github.drafts.remove(&reply.key()),
                false => self.github.drafts.insert(reply.key(), edit.text),
            };
        }
    }
}

fn language(name: &str) -> Option<Lang> {
    let name = name.to_ascii_lowercase();
    let extension = match name.as_str() {
        "rust" => "rs",
        "typescript" => "ts",
        "javascript" | "node" => "js",
        "python" | "python3" => "py",
        "golang" => "go",
        "shell" | "console" | "shellsession" | "fish" => "sh",
        "markdown" => "md",
        "latex" => "tex",
        other => other,
    };
    Lang::detect(&format!(".{extension}"))
}
