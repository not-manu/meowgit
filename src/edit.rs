use std::ops::Range;
use std::str::Chars;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Insert,
    Normal,
    Visual,
}

#[derive(PartialEq, Eq, Debug)]
pub enum Event {
    Stay,
    Changed,
    Submit,
    Cancel,
}

pub struct Edit {
    pub text: String,
    pub cursor: usize,
    pub mode: Mode,
    pub pending: String,
    pub modal: bool,
    anchor: usize,
    find: Option<(char, bool, bool)>,
    reg: String,
    undo: Vec<(String, usize)>,
    redo: Vec<(String, usize)>,
}

#[derive(Clone, Copy)]
enum Motion {
    Left,
    Right,
    Start,
    First,
    End,
    Word(bool),
    Back(bool),
    WordEnd(bool),
    Find(char, bool, bool),
    Again(bool),
}

enum Target {
    Motion(Motion),
    Line,
    Object(bool, char),
}

enum Cmd {
    Move(Motion),
    Op(char, Target),
    Object(bool, char),
    Replace(char),
    Key(char),
}

enum Step<T> {
    Need,
    Bad,
    Done(T),
}

impl Edit {
    pub fn new(text: String, modal: bool) -> Self {
        let cursor = text.chars().count();
        let undo = if modal { vec![(text.clone(), cursor)] } else { Vec::new() };
        Edit { text, cursor, mode: Mode::Insert, pending: String::new(), modal, anchor: 0, find: None, reg: String::new(), undo, redo: Vec::new() }
    }

    pub fn selection(&self) -> Option<Range<usize>> {
        (self.mode == Mode::Visual).then(|| self.anchor.min(self.cursor)..self.anchor.max(self.cursor) + 1)
    }

    pub fn key(&mut self, key: KeyEvent) -> Event {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        match key.code {
            KeyCode::Char('c') if ctrl => return Event::Cancel,
            KeyCode::Enter => return Event::Submit,
            KeyCode::Char('j' | 'm') if ctrl => return Event::Submit,
            _ => {}
        }
        let before = self.text.clone();
        let event = match self.mode {
            Mode::Insert => self.insert_key(key.code, ctrl, alt),
            Mode::Normal | Mode::Visual => self.normal_key(key.code, ctrl),
        };
        let len = self.len();
        self.cursor = self.cursor.min(if self.mode == Mode::Insert { len } else { len.saturating_sub(1) });
        self.anchor = self.anchor.min(len.saturating_sub(1));
        match event {
            Some(e) => e,
            None if self.text != before => Event::Changed,
            None => Event::Stay,
        }
    }

    fn insert_key(&mut self, code: KeyCode, ctrl: bool, alt: bool) -> Option<Event> {
        let c = self.chars();
        let at = self.cursor;
        match (code, ctrl, alt) {
            (KeyCode::Esc, ..) if self.modal => {
                self.mode = Mode::Normal;
                self.cursor = at.saturating_sub(1);
            }
            (KeyCode::Esc, ..) => return Some(Event::Cancel),
            (KeyCode::Backspace, ..) if c.is_empty() && !self.modal => return Some(Event::Cancel),
            (KeyCode::Backspace, _, true) | (KeyCode::Char('w'), true, _) => self.splice(prev_word(&c, at, false)..at, ""),
            (KeyCode::Backspace, ..) | (KeyCode::Char('h'), true, _) => self.splice(at.saturating_sub(1)..at, ""),
            (KeyCode::Delete, ..) | (KeyCode::Char('d'), true, _) => self.splice(at..(at + 1).min(c.len()), ""),
            (KeyCode::Char('u'), true, _) => self.splice(0..at, ""),
            (KeyCode::Char('k'), true, _) => self.splice(at..c.len(), ""),
            (KeyCode::Left, ..) | (KeyCode::Char('b'), true, _) => self.cursor = at.saturating_sub(1),
            (KeyCode::Right, ..) | (KeyCode::Char('f'), true, _) => self.cursor = at + 1,
            (KeyCode::Char('b'), _, true) => self.cursor = prev_word(&c, at, false),
            (KeyCode::Char('f'), _, true) => self.cursor = next_word(&c, at, false),
            (KeyCode::Home, ..) | (KeyCode::Char('a'), true, _) => self.cursor = 0,
            (KeyCode::End, ..) | (KeyCode::Char('e'), true, _) => self.cursor = c.len(),
            (KeyCode::Char(ch), false, false) => self.splice(at..at, &ch.to_string()),
            _ => {}
        }
        None
    }

    fn normal_key(&mut self, code: KeyCode, ctrl: bool) -> Option<Event> {
        if ctrl {
            if code == KeyCode::Char('r') {
                self.restore(true);
            }
            self.pending.clear();
            return None;
        }
        let code = if code == KeyCode::Char('q') && self.pending.is_empty() { KeyCode::Esc } else { code };
        let ch = match code {
            KeyCode::Char(ch) => ch,
            KeyCode::Esc if !self.pending.is_empty() || self.mode == Mode::Visual => {
                self.pending.clear();
                self.mode = Mode::Normal;
                return None;
            }
            KeyCode::Esc => return Some(Event::Cancel),
            KeyCode::Left | KeyCode::Backspace => 'h',
            KeyCode::Right => 'l',
            KeyCode::Home => '0',
            KeyCode::End => '$',
            KeyCode::Delete => 'x',
            _ => return None,
        };
        self.pending.push(ch);
        match parse(&self.pending, self.mode == Mode::Visual) {
            Step::Need => {}
            Step::Bad => self.pending.clear(),
            Step::Done((n, cmd)) => {
                self.pending.clear();
                self.run(n.min(999), cmd);
            }
        }
        None
    }

    fn run(&mut self, n: usize, cmd: Cmd) {
        let c = self.chars();
        let (at, len) = (self.cursor, c.len());
        match cmd {
            Cmd::Move(m) => {
                if let Some((p, _)) = self.motion(&c, m, n) {
                    self.cursor = p;
                }
            }
            Cmd::Object(inner, o) => {
                if let Some(r) = object(&c, at, inner, o).filter(|r| !r.is_empty()) {
                    (self.anchor, self.cursor) = (r.start, r.end - 1);
                }
            }
            Cmd::Op(op, target) => {
                let range = match target {
                    Target::Line => 0..len,
                    Target::Object(inner, o) => match object(&c, at, inner, o) {
                        Some(r) => r,
                        None => return,
                    },
                    Target::Motion(Motion::Word(big)) if op == 'c' && at < len && class(c[at], big) != 0 => {
                        let mut end = at;
                        while end + 1 < len && class(c[end + 1], big) == class(c[at], big) {
                            end += 1;
                        }
                        for _ in 1..n {
                            end = word_end(&c, end, big);
                        }
                        at..end + 1
                    }
                    Target::Motion(m) => match self.motion(&c, m, n) {
                        Some((p, inclusive)) => at.min(p)..(at.max(p) + inclusive as usize).min(len),
                        None => return,
                    },
                };
                self.operate(op, range);
            }
            Cmd::Replace(ch) => match self.selection() {
                Some(r) => {
                    let r = r.start..r.end.min(len);
                    self.save();
                    self.splice(r.clone(), &ch.to_string().repeat(r.len()));
                    (self.cursor, self.mode) = (r.start, Mode::Normal);
                }
                None if at + n <= len => {
                    self.save();
                    self.splice(at..at + n, &ch.to_string().repeat(n));
                    self.cursor = at + n - 1;
                }
                None => {}
            },
            Cmd::Key(k) if self.mode == Mode::Visual => self.visual(k, len),
            Cmd::Key(k) => match k {
                'x' if len > 0 => self.operate('d', at..(at + n).min(len)),
                'X' if at > 0 => self.operate('d', at.saturating_sub(n)..at),
                's' => self.operate('c', at..(at + n).min(len)),
                'S' => self.operate('c', 0..len),
                'D' => self.operate('d', at..len),
                'C' => self.operate('c', at..len),
                'Y' => self.operate('y', at..len),
                'p' | 'P' if !self.reg.is_empty() => {
                    let pos = if k == 'p' { (at + 1).min(len) } else { at };
                    let text = self.reg.repeat(n);
                    self.save();
                    self.splice(pos..pos, &text);
                    self.cursor -= 1;
                }
                'u' => (0..n).for_each(|_| self.restore(false)),
                'i' => self.insert(at),
                'a' => self.insert((at + 1).min(len)),
                'I' => self.insert(first(&c)),
                'A' => self.insert(len),
                'v' if len > 0 => (self.mode, self.anchor) = (Mode::Visual, at),
                'V' if len > 0 => (self.mode, self.anchor, self.cursor) = (Mode::Visual, 0, len - 1),
                '~' if len > 0 => {
                    let r = at..(at + n).min(len);
                    self.save();
                    self.splice(r.clone(), &c[r.clone()].iter().map(|&ch| toggle(ch)).collect::<String>());
                    self.cursor = r.end;
                }
                _ => {}
            },
        }
    }

    fn visual(&mut self, k: char, len: usize) {
        let Some(sel) = self.selection() else { return };
        let sel = sel.start..sel.end.min(len);
        match k {
            'd' | 'x' => self.operate('d', sel),
            'c' | 's' => self.operate('c', sel),
            'y' => self.operate('y', sel),
            'D' | 'X' => self.operate('d', 0..len),
            'C' | 'S' => self.operate('c', 0..len),
            'Y' => self.operate('y', 0..len),
            'o' => std::mem::swap(&mut self.anchor, &mut self.cursor),
            'v' | 'V' => self.mode = Mode::Normal,
            'p' | 'P' if !self.reg.is_empty() => {
                let text = self.reg.clone();
                self.save();
                self.splice(sel, &text);
                self.cursor -= 1;
                self.mode = Mode::Normal;
            }
            '~' | 'u' | 'U' => {
                let c = self.chars();
                let map = |ch: char| match k {
                    'u' => ch.to_lowercase().next().unwrap_or(ch),
                    'U' => ch.to_uppercase().next().unwrap_or(ch),
                    _ => toggle(ch),
                };
                self.save();
                self.splice(sel.clone(), &c[sel.clone()].iter().map(|&ch| map(ch)).collect::<String>());
                (self.cursor, self.mode) = (sel.start, Mode::Normal);
            }
            _ => {}
        }
    }

    fn motion(&mut self, c: &[char], m: Motion, n: usize) -> Option<(usize, bool)> {
        let at = self.cursor;
        let repeat = |f: &dyn Fn(usize) -> usize| (0..n).fold(at, |p, _| f(p));
        Some(match m {
            Motion::Left => (at.saturating_sub(n), false),
            Motion::Right => ((at + n).min(c.len()), false),
            Motion::Start => (0, false),
            Motion::First => (first(c), false),
            Motion::End => (c.len(), false),
            Motion::Word(big) => (repeat(&|p| next_word(c, p, big)), false),
            Motion::Back(big) => (repeat(&|p| prev_word(c, p, big)), false),
            Motion::WordEnd(big) => (repeat(&|p| word_end(c, p, big)), true),
            Motion::Find(ch, fwd, till) => {
                self.find = Some((ch, fwd, till));
                return find(c, at, n, ch, fwd, till, false);
            }
            Motion::Again(reverse) => {
                let (ch, fwd, till) = self.find?;
                return find(c, at, n, ch, fwd != reverse, till, true);
            }
        })
    }

    fn operate(&mut self, op: char, r: Range<usize>) {
        let c = self.chars();
        if !r.is_empty() {
            self.reg = c[r.clone()].iter().collect();
        }
        self.mode = Mode::Normal;
        match op {
            'y' => self.cursor = r.start,
            'd' => {
                self.save();
                self.splice(r, "");
            }
            'c' => {
                self.save();
                self.splice(r, "");
                self.mode = Mode::Insert;
            }
            _ => {}
        }
    }

    fn insert(&mut self, at: usize) {
        self.save();
        (self.mode, self.cursor) = (Mode::Insert, at);
    }

    fn save(&mut self) {
        self.undo.push((self.text.clone(), self.cursor));
        self.redo.clear();
    }

    fn restore(&mut self, redo: bool) {
        let (from, to) = if redo { (&mut self.redo, &mut self.undo) } else { (&mut self.undo, &mut self.redo) };
        while let Some((text, cursor)) = from.pop() {
            if text != self.text {
                to.push((std::mem::replace(&mut self.text, text), self.cursor));
                self.cursor = cursor;
                return;
            }
        }
    }

    fn chars(&self) -> Vec<char> {
        self.text.chars().collect()
    }

    fn len(&self) -> usize {
        self.text.chars().count()
    }

    fn splice(&mut self, r: Range<usize>, with: &str) {
        let mut c = self.chars();
        let start = r.start;
        c.splice(r, with.chars());
        self.text = c.into_iter().collect();
        self.cursor = start + with.chars().count();
    }
}

fn parse(keys: &str, visual: bool) -> Step<(usize, Cmd)> {
    let mut it = keys.chars();
    let (n1, k) = count(&mut it);
    let Some(k) = k else { return Step::Need };
    let n = n1.unwrap_or(1);
    let cmd = match k {
        'd' | 'c' | 'y' if !visual => {
            let (n2, k2) = count(&mut it);
            let Some(k2) = k2 else { return Step::Need };
            let target = match k2 {
                _ if k2 == k => Target::Line,
                'i' | 'a' => match it.next() {
                    Some(o) => Target::Object(k2 == 'i', o),
                    None => return Step::Need,
                },
                _ => match motion(k2, &mut it) {
                    Step::Done(m) => Target::Motion(m),
                    Step::Need => return Step::Need,
                    Step::Bad => return Step::Bad,
                },
            };
            return Step::Done((n * n2.unwrap_or(1), Cmd::Op(k, target)));
        }
        'r' => match it.next() {
            Some(ch) => Cmd::Replace(ch),
            None => return Step::Need,
        },
        'i' | 'a' if visual => match it.next() {
            Some(o) => Cmd::Object(k == 'i', o),
            None => return Step::Need,
        },
        'x' | 'X' | 's' | 'S' | 'D' | 'C' | 'Y' | 'p' | 'P' | 'u' | 'U' | 'i' | 'a' | 'I' | 'A' | 'v' | 'V' | '~' | 'o' | 'd'
        | 'c' | 'y' => Cmd::Key(k),
        _ => match motion(k, &mut it) {
            Step::Done(m) => Cmd::Move(m),
            Step::Need => return Step::Need,
            Step::Bad => return Step::Bad,
        },
    };
    Step::Done((n, cmd))
}

fn count(it: &mut Chars) -> (Option<usize>, Option<char>) {
    let mut n: Option<usize> = None;
    for c in it.by_ref() {
        match c.to_digit(10) {
            Some(d) if n.is_some() || d > 0 => n = Some(n.unwrap_or(0).saturating_mul(10).saturating_add(d as usize)),
            _ => return (n, Some(c)),
        }
    }
    (n, None)
}

fn motion(k: char, it: &mut Chars) -> Step<Motion> {
    Step::Done(match k {
        'h' => Motion::Left,
        'l' | ' ' => Motion::Right,
        '0' => Motion::Start,
        '^' | '_' => Motion::First,
        '$' => Motion::End,
        'w' | 'W' => Motion::Word(k == 'W'),
        'b' | 'B' => Motion::Back(k == 'B'),
        'e' | 'E' => Motion::WordEnd(k == 'E'),
        ';' => Motion::Again(false),
        ',' => Motion::Again(true),
        'f' | 'F' | 't' | 'T' => match it.next() {
            Some(ch) => Motion::Find(ch, matches!(k, 'f' | 't'), matches!(k, 't' | 'T')),
            None => return Step::Need,
        },
        _ => return Step::Bad,
    })
}

fn class(ch: char, big: bool) -> u8 {
    if ch.is_whitespace() {
        0
    } else if big || ch.is_alphanumeric() || ch == '_' {
        1
    } else {
        2
    }
}

fn first(c: &[char]) -> usize {
    c.iter().position(|ch| !ch.is_whitespace()).unwrap_or(c.len())
}

fn next_word(c: &[char], mut i: usize, big: bool) -> usize {
    let n = c.len();
    if i >= n {
        return n;
    }
    let k = class(c[i], big);
    while k != 0 && i < n && class(c[i], big) == k {
        i += 1;
    }
    while i < n && class(c[i], big) == 0 {
        i += 1;
    }
    i
}

fn prev_word(c: &[char], mut i: usize, big: bool) -> usize {
    i = i.min(c.len());
    while i > 0 && class(c[i - 1], big) == 0 {
        i -= 1;
    }
    let Some(&prev) = i.checked_sub(1).and_then(|p| c.get(p)) else { return 0 };
    let k = class(prev, big);
    while i > 0 && class(c[i - 1], big) == k {
        i -= 1;
    }
    i
}

fn word_end(c: &[char], i: usize, big: bool) -> usize {
    let n = c.len();
    let mut i = i + 1;
    while i < n && class(c[i], big) == 0 {
        i += 1;
    }
    if i >= n {
        return n.saturating_sub(1);
    }
    let k = class(c[i], big);
    while i + 1 < n && class(c[i + 1], big) == k {
        i += 1;
    }
    i
}

fn find(c: &[char], at: usize, n: usize, ch: char, fwd: bool, till: bool, again: bool) -> Option<(usize, bool)> {
    let mut p = at;
    for _ in 0..n {
        let skip = (again && till) as usize;
        let hit = if fwd {
            (p + 1 + skip..c.len()).find(|&i| c[i] == ch)
        } else {
            (0..p.saturating_sub(skip)).rev().find(|&i| c[i] == ch)
        }?;
        p = match (till, fwd) {
            (true, true) => hit - 1,
            (true, false) => hit + 1,
            _ => hit,
        };
    }
    Some((p, fwd))
}

fn object(c: &[char], at: usize, inner: bool, o: char) -> Option<Range<usize>> {
    let n = c.len();
    let at = at.min(n.checked_sub(1)?);
    let (open, close) = match o {
        'w' | 'W' => {
            let big = o == 'W';
            let k = class(c[at], big);
            let (mut s, mut e) = (at, at + 1);
            while s > 0 && class(c[s - 1], big) == k {
                s -= 1;
            }
            while e < n && class(c[e], big) == k {
                e += 1;
            }
            if !inner {
                if k != 0 && e < n && class(c[e], big) == 0 {
                    while e < n && class(c[e], big) == 0 {
                        e += 1;
                    }
                } else {
                    while s > 0 && class(c[s - 1], big) == 0 {
                        s -= 1;
                    }
                }
            }
            return Some(s..e);
        }
        '"' | '\'' | '`' => {
            let quotes: Vec<usize> = (0..n).filter(|&i| c[i] == o).collect();
            let (s, e) = quotes.chunks_exact(2).map(|q| (q[0], q[1])).find(|&(_, e)| at <= e)?;
            return Some(if inner { s + 1..e } else { s..e + 1 });
        }
        '(' | ')' | 'b' => ('(', ')'),
        '[' | ']' => ('[', ']'),
        '{' | '}' | 'B' => ('{', '}'),
        '<' | '>' => ('<', '>'),
        _ => return None,
    };
    let mut depth = 0;
    let mut start = None;
    for i in (0..=at).rev() {
        if c[i] == close && i != at {
            depth += 1;
        } else if c[i] == open {
            if depth == 0 {
                start = Some(i);
                break;
            }
            depth -= 1;
        }
    }
    let s = start?;
    let mut depth = 0;
    let e = (s + 1..n).find(|&i| {
        if c[i] == open {
            depth += 1;
        } else if c[i] == close {
            if depth == 0 {
                return true;
            }
            depth -= 1;
        }
        false
    })?;
    Some(if inner { s + 1..e } else { s..e + 1 })
}

fn toggle(ch: char) -> char {
    if ch.is_uppercase() { ch.to_lowercase().next().unwrap_or(ch) } else { ch.to_uppercase().next().unwrap_or(ch) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(text: &str, keys: &str) -> Edit {
        let mut e = Edit::new(text.into(), true);
        e.key(KeyEvent::from(KeyCode::Esc));
        e.key(KeyEvent::from(KeyCode::Char('0')));
        for ch in keys.chars() {
            let code = if ch == '\x1b' { KeyCode::Esc } else { KeyCode::Char(ch) };
            e.key(KeyEvent::from(code));
        }
        e
    }

    #[test]
    fn motions_and_operators() {
        assert_eq!(run("fix the bug", "dw").text, "the bug");
        assert_eq!(run("fix the bug", "wcwa\x1b").text, "fix a bug");
        assert_eq!(run("fix the bug", "2dw").text, "bug");
        assert_eq!(run("fix the bug", "d2w").text, "bug");
        assert_eq!(run("fix the bug", "de").text, " the bug");
        assert_eq!(run("fix the bug", "$D").text, "fix the bu");
        assert_eq!(run("fix the bug", "wD").text, "fix ");
        assert_eq!(run("fix the bug", "dtb").text, "bug");
        assert_eq!(run("fix the bug", "dfe").text, " bug");
        assert_eq!(run("a.b.c", "f.;D").text, "a.b");
        assert_eq!(run("fix the bug", "cc").text, "");
        assert_eq!(run("fix the bug", "xxx").text, " the bug");
        assert_eq!(run("fix the bug", "3x").text, " the bug");
        assert_eq!(run("fix the bug", "~~~").text, "FIX the bug");
        assert_eq!(run("fix the bug", "rF").text, "Fix the bug");
    }

    #[test]
    fn objects() {
        assert_eq!(run("call(foo, bar) x", "fodi(").text, "call() x");
        assert_eq!(run("say \"hi there\" ok", "fhci\"yo\x1b").text, "say \"yo\" ok");
        assert_eq!(run("one two three", "wdaw").text, "one three");
        assert_eq!(run("one two three", "wdiw").text, "one  three");
        assert_eq!(run("a [b [c] d] e", "fcda[").text, "a [b  d] e");
    }

    #[test]
    fn visual_undo_paste() {
        assert_eq!(run("fix the bug", "wvex").text, "fix  bug");
        assert_eq!(run("fix the bug", "wviwU").text, "fix THE bug");
        assert_eq!(run("fix the bug", "dwu").text, "fix the bug");
        let mut e = run("fix the bug", "dw");
        e.key(KeyEvent::from(KeyCode::Char('u')));
        e.key(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL));
        assert_eq!(e.text, "the bug");
        assert_eq!(run("ab", "ywP").text, "abab");
        assert_eq!(run("ab", "xp").text, "ba");
    }

    #[test]
    fn insert_editing() {
        let mut e = Edit::new("fix the bug".into(), false);
        e.key(KeyEvent::new(KeyCode::Char('w'), KeyModifiers::CONTROL));
        assert_eq!(e.text, "fix the ");
        e.key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL));
        e.key(KeyEvent::from(KeyCode::Char('x')));
        assert_eq!(e.text, "xfix the ");
        assert_eq!(e.key(KeyEvent::from(KeyCode::Esc)), Event::Cancel);
        let mut e = Edit::new("ab".into(), true);
        e.key(KeyEvent::from(KeyCode::Esc));
        assert_eq!((e.mode, e.cursor), (Mode::Normal, 1));
        e.key(KeyEvent::from(KeyCode::Char('u')));
        assert_eq!(e.text, "ab");
        assert_eq!(e.key(KeyEvent::from(KeyCode::Esc)), Event::Cancel);
        assert_eq!(run("aqb", "0fqx").text, "ab");
        assert_eq!(e.key(KeyEvent::from(KeyCode::Char('q'))), Event::Cancel);
    }
}
