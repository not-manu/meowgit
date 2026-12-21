use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::config::Setting;
use crate::edit::{Edit, Event};
use crate::github::Tab;

#[derive(Clone)]
pub enum Do {
    Key(KeyEvent),
    Settings,
    Toggle(&'static Setting),
    Themes,
    ShowTheme(String),
    SaveTheme(&'static str),
    Tab(Tab),
    Step(usize),
}

pub struct Command {
    pub key: &'static str,
    pub label: &'static str,
    pub note: &'static str,
    pub value: String,
    pub run: Do,
    pub preview: Option<Do>,
}

impl Command {
    pub fn new(key: &'static str, label: &'static str, run: Do) -> Self {
        Command { key, label, note: "", value: String::new(), run, preview: None }
    }
}

pub struct Page {
    pub title: &'static str,
    pub commands: Vec<Command>,
    pub cancel: Option<Do>,
    pub input: Edit,
    pub sel: usize,
}

impl Page {
    pub fn new(title: &'static str, commands: Vec<Command>) -> Self {
        Page { title, commands, cancel: None, input: Edit::new(String::new(), false), sel: 0 }
    }

    pub fn shown(&self) -> Vec<&Command> {
        let query = self.input.text.to_lowercase();
        let hay = |c: &Command| format!("{} {} {}", c.label, c.note, c.key).to_lowercase();
        let (mut exact, fuzzy): (Vec<&Command>, Vec<&Command>) = self
            .commands
            .iter()
            .filter(|c| {
                let mut hay = hay(c).chars().collect::<Vec<_>>().into_iter();
                query.chars().all(|q| hay.any(|h| h == q))
            })
            .partition(|c| hay(c).contains(&query));
        exact.extend(fuzzy);
        exact
    }

    fn step(&mut self, delta: isize) {
        self.sel = self.sel.saturating_add_signed(delta).min(self.shown().len().saturating_sub(1));
    }
}

pub struct Palette {
    pub page: Page,
    parents: Vec<Page>,
}

pub enum Outcome {
    Stay,
    Run(Do),
    Close(Option<Do>),
}

impl Palette {
    pub fn new(page: Page) -> Self {
        Palette { page, parents: Vec::new() }
    }

    pub fn open(&mut self, page: Page) {
        self.parents.push(std::mem::replace(&mut self.page, page));
    }

    pub fn back(&mut self) -> Outcome {
        let undo = self.page.cancel.take();
        match self.parents.pop() {
            Some(parent) => {
                self.page = parent;
                undo.map_or(Outcome::Stay, Outcome::Run)
            }
            None => Outcome::Close(undo),
        }
    }

    pub fn commands_mut(&mut self) -> impl Iterator<Item = &mut Command> {
        self.parents.iter_mut().chain([&mut self.page]).flat_map(|p| &mut p.commands)
    }

    pub fn pick(&mut self, i: usize) -> Outcome {
        self.page.sel = i;
        self.page.shown().get(i).map_or(Outcome::Stay, |c| Outcome::Run(c.run.clone()))
    }

    pub fn key(&mut self, key: KeyEvent) -> Outcome {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let row = |page: &Page| page.shown().get(page.sel).map(|c| *c as *const Command);
        let before = row(&self.page);
        match key.code {
            KeyCode::Down => self.page.step(1),
            KeyCode::Up => self.page.step(-1),
            KeyCode::Char('n') if ctrl => self.page.step(1),
            KeyCode::Char('p') if ctrl => self.page.step(-1),
            _ => match self.page.input.key(key) {
                Event::Cancel => return self.back(),
                Event::Submit => return self.pick(self.page.sel),
                Event::Changed => self.page.sel = 0,
                Event::Stay => {}
            },
        }
        if row(&self.page) == before {
            return Outcome::Stay;
        }
        let shown = self.page.shown();
        shown.get(self.page.sel).and_then(|c| c.preview.clone()).map_or(Outcome::Stay, Outcome::Run)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmd(key: &'static str, label: &'static str, c: char) -> Command {
        Command::new(key, label, press(c))
    }

    fn press(c: char) -> Do {
        Do::Key(KeyEvent::from(KeyCode::Char(c)))
    }

    fn send(p: &mut Palette, code: KeyCode) -> Outcome {
        p.key(KeyEvent::from(code))
    }

    fn runs(outcome: Outcome) -> Option<char> {
        match outcome {
            Outcome::Run(Do::Key(KeyEvent { code: KeyCode::Char(c), .. })) => Some(c),
            _ => None,
        }
    }

    fn choices() -> Page {
        let row = |label, preview, run| Command { preview: Some(press(preview)), ..cmd("", label, run) };
        Page { sel: 1, cancel: Some(press('0')), ..Page::new("choices", vec![row("ayu", 'a', 'A'), row("flexoki", 'f', 'F'), row("nord", 'n', 'N')]) }
    }

    #[test]
    fn filters_and_runs() {
        let mut p = Palette::new(Page::new("commands", vec![cmd("p", "pull", 'p'), cmd("P", "push", 'P'), cmd("c", "commit staged changes", 'c')]));
        for ch in "psh".chars() {
            send(&mut p, KeyCode::Char(ch));
        }
        assert_eq!(p.page.shown().iter().map(|c| c.label).collect::<Vec<_>>(), ["push"]);
        assert_eq!(runs(send(&mut p, KeyCode::Enter)), Some('P'));
        let mut p = Palette::new(Page::new("commands", vec![cmd("p", "pull", 'p'), cmd("c", "commit staged changes", 'c')]));
        send(&mut p, KeyCode::Char('c'));
        assert_eq!(p.page.shown()[0].label, "commit staged changes");
        assert!(matches!(send(&mut p, KeyCode::Esc), Outcome::Close(None)));
    }

    #[test]
    fn nested_page_previews_while_moving_and_restores_on_cancel() {
        let mut p = Palette::new(Page::new("commands", vec![cmd("p", "pull", 'p'), cmd("P", "push", 'P')]));
        assert!(matches!(send(&mut p, KeyCode::Down), Outcome::Stay));
        p.open(choices());
        assert_eq!(runs(send(&mut p, KeyCode::Down)), Some('n'));
        assert!(matches!(send(&mut p, KeyCode::Down), Outcome::Stay));
        assert_eq!(runs(send(&mut p, KeyCode::Char('f'))), Some('f'));
        assert_eq!(runs(send(&mut p, KeyCode::Enter)), Some('F'));
        assert_eq!(runs(send(&mut p, KeyCode::Esc)), Some('0'));
        assert_eq!((p.page.title, p.page.sel), ("commands", 1));
        assert!(matches!(send(&mut p, KeyCode::Esc), Outcome::Close(None)));
    }

    #[test]
    fn cancelling_a_page_opened_on_its_own_closes_and_restores() {
        let mut p = Palette::new(choices());
        assert_eq!(runs(p.pick(0)), Some('A'));
        assert!(matches!(p.back(), Outcome::Close(Some(Do::Key(k))) if k.code == KeyCode::Char('0')));
    }
}
