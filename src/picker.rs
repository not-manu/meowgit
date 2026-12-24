use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::{Position, Rect};

use crate::config::{Config, HINTS, THEME};
use crate::edit::{Edit, Event};
use crate::scrollbar::Grab;
use crate::themes::Theme;

const SKIP: [&str; 3] = ["Library", "node_modules", "target"];
const MAX_DEPTH: usize = 5;
const MAX_DIRS: usize = 20_000;

pub struct Picker {
    pub root: PathBuf,
    pub repos: Vec<String>,
    pub filter: Edit,
    pub typing: bool,
    pub sel: usize,
    pub top: usize,
    pub list: Rect,
    pub keys: Vec<(Rect, KeyCode)>,
    pub hints: bool,
    pub theme: Theme,
    pub done: Option<Option<PathBuf>>,
    bar: Option<Grab>,
    rx: Option<Receiver<String>>,
}

impl Picker {
    pub fn new(root: PathBuf) -> Self {
        let (tx, rx) = mpsc::channel();
        let dir = root.clone();
        let config = Config::load();
        std::thread::spawn(move || scan(&dir, &tx));
        Picker {
            root,
            repos: Vec::new(),
            filter: Edit::new(String::new(), false),
            typing: false,
            sel: 0,
            top: 0,
            list: Rect::default(),
            keys: Vec::new(),
            hints: config.on(&HINTS),
            theme: Theme::named(config.text(&THEME)),
            done: None,
            bar: None,
            rx: Some(rx),
        }
    }

    pub fn scanning(&self) -> bool {
        self.rx.is_some()
    }

    pub fn poll(&mut self) {
        let Some(rx) = &self.rx else { return };
        loop {
            match rx.try_recv() {
                Ok(repo) => self.repos.push(repo),
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => return self.rx = None,
            }
        }
    }

    pub fn shown(&self) -> Vec<&str> {
        let filter = self.filter.text.to_lowercase();
        let hit = |s: &str| s.to_lowercase().contains(&filter);
        let (mut names, paths): (Vec<&str>, Vec<&str>) = self
            .repos
            .iter()
            .map(String::as_str)
            .filter(|r| hit(r))
            .partition(|r| hit(r.rsplit('/').next().unwrap_or(r)));
        names.extend(paths);
        names
    }

    pub fn key(&mut self, key: KeyEvent) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if self.typing {
            return match key.code {
                KeyCode::Down => self.step(1),
                KeyCode::Char('n') if ctrl => self.step(1),
                KeyCode::Up => self.step(-1),
                KeyCode::Char('p') if ctrl => self.step(-1),
                _ => match self.filter.key(key) {
                    Event::Stay => {}
                    Event::Changed => self.sel = 0,
                    Event::Submit => self.open(),
                    Event::Cancel => self.set_filter(false),
                },
            };
        }
        match key.code {
            KeyCode::Char('c') if ctrl => self.done = Some(None),
            KeyCode::Esc | KeyCode::Char('q') if !self.filter.text.is_empty() => self.set_filter(false),
            KeyCode::Esc | KeyCode::Char('q') => self.done = Some(None),
            KeyCode::Char('/') => self.set_filter(true),
            KeyCode::Char('j') | KeyCode::Down => self.step(1),
            KeyCode::Char('k') | KeyCode::Up => self.step(-1),
            KeyCode::Char('g') | KeyCode::Home => self.sel = 0,
            KeyCode::Char('G') | KeyCode::End => self.sel = self.shown().len().saturating_sub(1),
            KeyCode::Enter | KeyCode::Char('l' | 'o' | ' ') => self.open(),
            _ => {}
        }
    }

    pub fn mouse(&mut self, event: MouseEvent) {
        let at = Position::new(event.column, event.row);
        match event.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                if let Some(&(_, code)) = self.keys.iter().find(|(r, _)| r.contains(at)) {
                    return self.key(KeyEvent::from(code));
                }
                self.bar = Grab::new(at, self.list, self.top, self.shown().len());
                self.slide(at);
                if !self.list.contains(at) {
                    return;
                }
                let row = self.top + (at.y - self.list.y) as usize;
                if row == self.sel {
                    self.open();
                } else if row < self.shown().len() {
                    self.sel = row;
                }
            }
            MouseEventKind::Drag(MouseButton::Left) => self.slide(at),
            MouseEventKind::Up(MouseButton::Left) => self.bar = None,
            MouseEventKind::ScrollDown => self.step(1),
            MouseEventKind::ScrollUp => self.step(-1),
            _ => {}
        }
    }

    fn slide(&mut self, at: Position) {
        let Some(bar) = self.bar else { return };
        let Some(top) = bar.top(at, self.top) else { return };
        self.top = top;
        self.sel = bar.keep(top, self.sel).min(self.shown().len().saturating_sub(1));
    }

    fn set_filter(&mut self, typing: bool) {
        self.typing = typing;
        self.filter = Edit::new(String::new(), false);
        self.sel = 0;
    }

    fn step(&mut self, delta: isize) {
        self.sel = self.sel.saturating_add_signed(delta).min(self.shown().len().saturating_sub(1));
    }

    fn open(&mut self) {
        let path = self.shown().get(self.sel).map(|repo| self.root.join(repo));
        if path.is_some() {
            self.done = Some(path);
        }
    }
}

fn scan(root: &Path, tx: &Sender<String>) {
    let mut queue = VecDeque::from([(root.to_path_buf(), 0)]);
    let mut visited = 0;
    while let Some((dir, depth)) = queue.pop_front() {
        visited += 1;
        if visited > MAX_DIRS {
            return;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        let mut dirs: Vec<PathBuf> =
            entries.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.path()).collect();
        dirs.sort_by_key(|p| p.file_name().map(|n| n.to_ascii_lowercase()));
        for path in dirs {
            let name = path.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned());
            if path.join(".git").exists() {
                let rel = path.strip_prefix(root).unwrap_or(&path).to_string_lossy().into_owned();
                if tx.send(rel).is_err() {
                    return;
                }
            } else if depth < MAX_DEPTH && !name.starts_with('.') && !SKIP.contains(&name.as_str()) {
                queue.push_back((path, depth + 1));
            }
        }
    }
}
