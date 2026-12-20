use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::edit::{Edit, Event};

pub struct Command {
    pub key: &'static str,
    pub label: &'static str,
    pub code: KeyEvent,
}

pub struct Palette {
    pub input: Edit,
    pub sel: usize,
    commands: Vec<Command>,
}

pub enum Outcome {
    Stay,
    Close,
    Run(KeyEvent),
}

impl Palette {
    pub fn new(commands: Vec<Command>) -> Self {
        Palette { input: Edit::new(String::new(), false), sel: 0, commands }
    }

    pub fn shown(&self) -> Vec<&Command> {
        let query = self.input.text.to_lowercase();
        let hay = |c: &Command| format!("{} {}", c.label, c.key).to_lowercase();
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

    pub fn key(&mut self, key: KeyEvent) -> Outcome {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Down => self.step(1),
            KeyCode::Up => self.step(-1),
            KeyCode::Char('n') if ctrl => self.step(1),
            KeyCode::Char('p') if ctrl => self.step(-1),
            _ => match self.input.key(key) {
                Event::Cancel => return Outcome::Close,
                Event::Submit => return self.shown().get(self.sel).map_or(Outcome::Stay, |c| Outcome::Run(c.code)),
                Event::Changed => self.sel = 0,
                Event::Stay => {}
            },
        }
        Outcome::Stay
    }

    fn step(&mut self, delta: isize) {
        self.sel = self.sel.saturating_add_signed(delta).min(self.shown().len().saturating_sub(1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_and_runs() {
        let cmd = |key, label, c| Command { key, label, code: KeyEvent::from(KeyCode::Char(c)) };
        let mut p = Palette::new(vec![cmd("p", "pull", 'p'), cmd("P", "push", 'P'), cmd("c", "commit staged changes", 'c')]);
        for ch in "psh".chars() {
            p.key(KeyEvent::from(KeyCode::Char(ch)));
        }
        assert_eq!(p.shown().iter().map(|c| c.label).collect::<Vec<_>>(), ["push"]);
        assert!(matches!(p.key(KeyEvent::from(KeyCode::Enter)), Outcome::Run(k) if k.code == KeyCode::Char('P')));
        let mut p = Palette::new(vec![cmd("p", "pull", 'p'), cmd("c", "commit staged changes", 'c')]);
        p.key(KeyEvent::from(KeyCode::Char('c')));
        assert_eq!(p.shown()[0].label, "commit staged changes");
        assert!(matches!(p.key(KeyEvent::from(KeyCode::Esc)), Outcome::Close));
    }
}
