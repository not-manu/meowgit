use std::collections::HashSet;
use std::ops::Range;
use std::sync::mpsc::{self, Receiver, TryRecvError};

use crate::edit::Edit;
use crate::diff::{self, DiffLine, LineKind};
use crate::git::{Change, Commit, Content, Repo};

const SHORTEST_HASH: usize = 4;

pub struct Search {
    pub input: Edit,
    pub typing: bool,
    pub hits: Option<HashSet<String>>,
    rx: Option<Receiver<HashSet<String>>>,
}

impl Search {
    pub fn new() -> Self {
        Search { input: Edit::new(String::new(), false), typing: true, hits: None, rx: None }
    }

    pub fn pending(&self) -> bool {
        self.rx.is_some()
    }

    pub fn start(&mut self, changes: &[Change]) {
        if self.input.text.is_empty() {
            self.rx = None;
            self.hits = None;
            return;
        }
        let (tx, rx) = mpsc::channel();
        let (changes, term) = (changes.to_vec(), self.input.text.clone());
        std::thread::spawn(move || {
            let _ = tx.send(grep(&changes, &term));
        });
        self.rx = Some(rx);
    }

    pub fn poll(&mut self) -> bool {
        match self.rx.as_ref().map(Receiver::try_recv) {
            Some(Ok(hits)) => {
                self.rx = None;
                self.hits = Some(hits);
                true
            }
            Some(Err(TryRecvError::Disconnected)) => {
                self.rx = None;
                false
            }
            _ => false,
        }
    }
}

fn grep(changes: &[Change], term: &str) -> HashSet<String> {
    let Ok(repo) = Repo::discover() else { return HashSet::new() };
    let mut hits = HashSet::new();
    let mut lines = Vec::new();
    for change in changes {
        let sides = [(true, change.staged.is_some()), (false, change.unstaged.is_some())];
        let hit = sides.iter().filter(|(_, has)| *has).any(|&(staged, _)| match repo.sides(change, staged) {
            (Content::Large(_), _) | (_, Content::Large(_)) => false,
            (old, new) => diff_hits(&data(old), &data(new), term, &mut lines),
        });
        if hit {
            hits.insert(change.path.clone());
        }
    }
    hits
}

fn data(content: Content) -> Vec<u8> {
    if let Content::Data(d) = content { d } else { Vec::new() }
}

fn diff_hits(old: &[u8], new: &[u8], term: &str, lines: &mut Vec<DiffLine>) -> bool {
    if diff::is_binary(old) || diff::is_binary(new) {
        return false;
    }
    lines.clear();
    diff::lines(old, new, 0, lines);
    lines.iter().any(|l| matches!(l.kind, LineKind::Add | LineKind::Del) && !find(&l.text, term).is_empty())
}

pub fn in_commit(commit: &Commit, term: &str) -> bool {
    let hash = || term.len() >= SHORTEST_HASH && commit.id.to_string().starts_with(&term.to_ascii_lowercase());
    term.is_empty() || [&commit.message, &commit.author, &commit.email].iter().any(|text| !find(text, term).is_empty()) || hash()
}

pub fn find(text: &str, term: &str) -> Vec<Range<usize>> {
    if term.is_empty() || term.len() > text.len() {
        return Vec::new();
    }
    let fold = !term.chars().any(char::is_uppercase);
    let (hay, needle) = if fold { (text.to_ascii_lowercase(), term.to_ascii_lowercase()) } else { (text.to_string(), term.to_string()) };
    hay.match_indices(&needle).map(|(i, m)| i..i + m.len()).collect()
}
