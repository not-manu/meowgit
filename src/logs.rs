use std::borrow::Cow;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::SystemTime;

use crate::ci::{State, Step};
use crate::gh::{self, Trouble};

const BUDGET: usize = 8 << 20;
const DISK: u64 = 48 << 20;
const MAX_LINE: usize = 2000;
const MAX_ERRORS: usize = 40;
const BEFORE_ERROR: usize = 300;
const AFTER_ERROR: usize = 60;
const NEWS_EVERY: usize = 5000;
const HEADER: &str = "mg-log 1";
const LETTERS: &str = "spfgewnc dx";

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Step,
    Plain,
    Fault,
    Group,
    Error,
    Warning,
    Notice,
    Command,
    Section,
    Debug,
    Gap,
}

impl Kind {
    const ALL: [Kind; 11] = [Kind::Step, Kind::Plain, Kind::Fault, Kind::Group, Kind::Error, Kind::Warning, Kind::Notice, Kind::Command, Kind::Section, Kind::Debug, Kind::Gap];

    fn letter(self) -> char {
        LETTERS.as_bytes()[self as usize] as char
    }

    pub fn is_error(self) -> bool {
        matches!(self, Kind::Error | Kind::Fault)
    }
}

pub struct Line {
    pub kind: Kind,
    pub number: u32,
    pub text: Box<str>,
}

#[derive(Default)]
pub struct Log {
    pub lines: Vec<Line>,
}

pub enum News {
    Reading(usize),
    Done(Result<Log, Trouble>),
}

pub fn open(slug: String, dir: PathBuf, job: u64, steps: Vec<Step>) -> Receiver<News> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let dir = dir.join("mg-ci-logs");
        let path = dir.join(job.to_string());
        let result = match std::fs::read_to_string(&path).ok().and_then(|text| Log::from_disk(&text)) {
            Some(log) => {
                let _ = std::fs::OpenOptions::new().write(true).open(&path).and_then(|f| f.set_modified(SystemTime::now()));
                Ok(log)
            }
            None => download(&slug, job, &steps, &tx),
        };
        let text = result.as_ref().ok().filter(|_| !path.exists()).map(Log::to_disk);
        let _ = tx.send(News::Done(result));
        if let Some(text) = text {
            save(&dir, &path, &text);
        }
    });
    rx
}

fn save(dir: &Path, path: &Path, text: &str) {
    let part = path.with_extension("part");
    let _ = std::fs::create_dir_all(dir).and_then(|_| std::fs::write(&part, text)).and_then(|_| std::fs::rename(&part, path));
    prune(dir, DISK);
}

fn prune(dir: &Path, limit: u64) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut files: Vec<_> = entries.flatten().filter_map(|e| e.metadata().ok().map(|m| (m.modified().unwrap_or(SystemTime::UNIX_EPOCH), m.len(), e.path()))).collect();
    files.sort_by_key(|f| std::cmp::Reverse(f.0));
    let mut total = 0;
    for (_, len, path) in files {
        total += len;
        if total > limit {
            let _ = std::fs::remove_file(path);
        }
    }
}

fn download(slug: &str, job: u64, steps: &[Step], tx: &Sender<News>) -> Result<Log, Trouble> {
    let mut args = vec!["api".to_string(), format!("repos/{slug}/actions/jobs/{job}/logs"), "--allow-escape-sequences".into()];
    loop {
        let mut child = gh::command(&args).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| gh::not_started(&e))?;
        let mut parser = Parser::new(steps);
        if let Some(stdout) = child.stdout.take() {
            let (mut reader, mut line, mut count) = (BufReader::with_capacity(1 << 16, stdout), Vec::new(), 0);
            while read_line(&mut reader, &mut line) {
                parser.line(&String::from_utf8_lossy(&line));
                count += 1;
                if count % NEWS_EVERY == 0 && tx.send(News::Reading(count)).is_err() {
                    let _ = child.kill();
                    break;
                }
            }
        }
        let mut problem = String::new();
        if let Some(mut stderr) = child.stderr.take() {
            let _ = stderr.read_to_string(&mut problem);
        }
        let status = child.wait().map_err(|e| gh::not_started(&e))?;
        if status.success() {
            return Ok(parser.finish());
        }
        if args.len() < 3 || !problem.contains("unknown flag") {
            return Err(gh::trouble(status.code(), &problem));
        }
        args.pop();
    }
}

fn read_line(reader: &mut impl BufRead, line: &mut Vec<u8>) -> bool {
    line.clear();
    let mut any = false;
    loop {
        let chunk = match reader.fill_buf() {
            Ok(chunk) if !chunk.is_empty() => chunk,
            _ => return any,
        };
        any = true;
        let end = chunk.iter().position(|&b| b == b'\n');
        let part = &chunk[..end.unwrap_or(chunk.len())];
        line.extend_from_slice(&part[..part.len().min((MAX_LINE * 4).saturating_sub(line.len()))]);
        let used = part.len() + end.is_some() as usize;
        reader.consume(used);
        if end.is_some() {
            return true;
        }
    }
}

impl Log {
    pub fn errors(&self) -> impl DoubleEndedIterator<Item = usize> {
        self.lines.iter().enumerate().filter(|(_, l)| l.kind.is_error()).map(|(i, _)| i)
    }

    pub fn step_at(&self, line: usize) -> Option<usize> {
        self.lines[..self.lines.len().min(line + 1)].iter().rev().find(|l| l.kind == Kind::Step).map(|l| l.number as usize)
    }

    pub fn start(&self, step: usize) -> usize {
        self.lines.iter().rposition(|l| l.kind == Kind::Step && l.number as usize <= step).unwrap_or(0)
    }

    pub fn first_error(&self, step: usize) -> Option<usize> {
        let start = self.start(step);
        let len = self.lines[start..].iter().skip(1).take_while(|l| l.kind != Kind::Step).count();
        self.errors().find(|i| (start..=start + len).contains(i))
    }

    pub fn matches(&self, term: &str) -> Vec<usize> {
        let hit = |l: &Line| l.kind != Kind::Gap && !crate::search::find(&plain(&l.text), term).is_empty();
        self.lines.iter().enumerate().filter(|(_, l)| hit(l)).map(|(i, _)| i).collect()
    }

    fn to_disk(&self) -> String {
        use std::fmt::Write;
        let mut out = format!("{HEADER}\n");
        for l in &self.lines {
            let _ = writeln!(out, "{}{}\t{}", l.kind.letter(), l.number, l.text);
        }
        out
    }

    fn from_disk(text: &str) -> Option<Log> {
        let line = |l: &str| {
            let kind = Kind::ALL[LETTERS.find(l.chars().next()?)?];
            let (number, text) = l[1..].split_once('\t')?;
            Some(Line { kind, number: number.parse().ok()?, text: text.into() })
        };
        let body = text.strip_prefix(HEADER)?.strip_prefix('\n')?;
        body.split_terminator('\n').map(line).collect::<Option<Vec<_>>>().map(|lines| Log { lines })
    }
}

struct Parser<'a> {
    steps: &'a [Step],
    step: Option<usize>,
    number: u32,
    lines: Vec<Line>,
    weight: usize,
    group: Option<bool>,
    nested: usize,
    style: String,
}

impl<'a> Parser<'a> {
    fn new(steps: &'a [Step]) -> Self {
        Parser { steps, step: None, number: 0, lines: Vec::new(), weight: 0, group: None, nested: 0, style: String::new() }
    }

    fn line(&mut self, raw: &str) {
        let raw = raw.trim_start_matches('\u{feff}').trim_end_matches('\r');
        let (time, text) = match raw.split_once(' ').map(|(stamp, text)| (seconds(stamp), text)).filter(|(time, _)| time.is_some()) {
            Some(found) => found,
            None => (seconds(raw), if seconds(raw).is_some() { "" } else { raw }),
        };
        let (mark, body) = match text.strip_prefix("##[").and_then(|t| t.split_once(']')) {
            Some((mark, body)) => (mark, body),
            None => text.strip_prefix("[command]").map_or(("", text), |body| ("command", body)),
        };
        if mark.starts_with("start-action") {
            self.nested += 1;
            return;
        }
        if mark.starts_with("end-action") {
            self.nested = self.nested.saturating_sub(1);
            return;
        }
        let begins = self.nested == 0 && ((mark == "group" && body.starts_with("Run ")) || (mark.is_empty() && matches!(text, "Post job cleanup." | "Cleaning up orphan processes")));
        self.advance(time, begins.then_some(body));
        let kind = match mark {
            "group" => Kind::Group,
            "error" => Kind::Error,
            "warning" => Kind::Warning,
            "notice" => Kind::Notice,
            "command" => Kind::Command,
            "section" => Kind::Section,
            "debug" => Kind::Debug,
            "endgroup" => return self.group = None,
            "add-matcher" | "remove-matcher" => return,
            _ => Kind::Plain,
        };
        if !mark.is_empty() {
            self.style.clear();
        }
        let indent = if self.group.is_some() && kind != Kind::Group { "  " } else { "" };
        let text = clean(if kind == Kind::Plain { text } else { body }, &format!("{indent}{}", self.style));
        carry(&mut self.style, &text);
        if kind == Kind::Group {
            self.group = Some(body.starts_with("Run "));
        }
        let failed = self.step.is_none_or(|s| self.steps[s].state == State::Failure);
        let kind = if kind == Kind::Plain && failed && self.group != Some(true) && looks_wrong(plain(&text).trim()) { Kind::Fault } else { kind };
        self.number += 1;
        self.push(kind, self.number, &text);
    }

    fn push(&mut self, kind: Kind, number: u32, text: &str) {
        self.weight += cost(text);
        self.lines.push(Line { kind, number, text: text.into() });
        if self.weight > BUDGET {
            self.shrink(BUDGET);
        }
    }

    fn advance(&mut self, time: Option<i64>, begins: Option<&str>) {
        let from = self.step.map_or(0, |s| s + 1);
        let ran = |i: &usize| self.steps[*i].state != State::Skipped && self.steps[*i].started > 0;
        let time = match time {
            _ if self.step.is_none() && !self.steps.is_empty() => 0,
            Some(time) => time,
            None => return,
        };
        let due: Vec<usize> = (from..self.steps.len()).filter(ran).take_while(|&i| self.steps[i].started <= time).collect();
        let name = |i: &usize| self.steps[*i].name.as_str();
        let next = match begins {
            _ if self.step.is_none() && !self.steps.is_empty() => Some(0),
            Some("Post job cleanup.") => due.iter().copied().find(|i| name(i).starts_with("Post ")).or(due.first().copied()),
            Some("Cleaning up orphan processes") => due.iter().copied().find(|i| name(i) == "Complete job"),
            Some(title) => due.iter().copied().find(|i| name(i) == title).or(due.iter().copied().find(|i| name(i) != "Complete job")),
            None => due.iter().copied().rfind(|&i| self.steps[i].started < time),
        };
        if let Some(next) = next {
            (self.step, self.number, self.group) = (Some(next), 0, None);
            self.style.clear();
            let name = self.steps[next].name.clone();
            self.push(Kind::Step, next as u32, &name);
        }
    }

    fn shrink(&mut self, budget: usize) {
        let count = self.lines.len();
        let mut keep: Vec<bool> = self.lines.iter().map(|l| l.kind == Kind::Step).collect();
        let mut mark = |indexes: &mut dyn Iterator<Item = usize>, share: usize| {
            let mut used = 0;
            for i in indexes {
                used += cost(&self.lines[i].text);
                if used > share {
                    break;
                }
                keep[i] = true;
            }
        };
        mark(&mut (0..count), budget / 8);
        mark(&mut (0..count).rev(), budget / 2);
        let errors: Vec<usize> = (0..count).filter(|&i| self.lines[i].kind.is_error()).take(MAX_ERRORS).collect();
        for i in &errors {
            mark(&mut (*i..count.min(i + AFTER_ERROR)), budget / 8 / errors.len());
            mark(&mut (i.saturating_sub(BEFORE_ERROR)..*i).rev(), budget / 8 / errors.len());
        }
        let mut lines = Vec::with_capacity(count / 2);
        let mut cut = 0;
        for (line, keep) in std::mem::take(&mut self.lines).into_iter().zip(keep) {
            if keep && line.kind != Kind::Gap {
                if cut > 0 {
                    lines.push(Line { kind: Kind::Gap, number: std::mem::take(&mut cut), text: "".into() });
                }
                lines.push(line);
            } else {
                cut += if line.kind == Kind::Gap { line.number } else { 1 };
            }
        }
        self.weight = lines.iter().map(|l| cost(&l.text)).sum();
        self.lines = lines;
    }

    fn finish(mut self) -> Log {
        self.lines.shrink_to_fit();
        Log { lines: self.lines }
    }
}

fn cost(text: &str) -> usize {
    text.len() + 40
}

fn seconds(stamp: &str) -> Option<i64> {
    let bytes = stamp.as_bytes();
    if bytes.len() < 20 || !stamp.ends_with('Z') || bytes[4] != b'-' || bytes[10] != b'T' {
        return None;
    }
    let n = |r: std::ops::Range<usize>| stamp.get(r)?.parse::<i64>().ok();
    let (year, month, day) = (n(0..4)?, n(5..7)?, n(8..10)?);
    let (y, m) = if month > 2 { (year, month - 3) } else { (year - 1, month + 9) };
    let days = 365 * y + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400) + (153 * m + 2) / 5 + day - 1 - 719468;
    Some(days * 86400 + n(11..13)? * 3600 + n(14..16)? * 60 + n(17..19)?)
}

fn looks_wrong(text: &str) -> bool {
    const STARTS: [&str; 12] = ["error:", "error[", "error TS", "Error:", "ERROR", "fatal:", "Fatal:", "FAIL", "--- FAIL", "failures:", "Traceback (most recent", "npm ERR!"];
    const INSIDE: [&str; 5] = [" panicked at ", " ... FAILED", ": error: ", ": error TS", ": fatal error: "];
    STARTS.iter().any(|s| text.starts_with(s)) || INSIDE.iter().any(|s| text.contains(s))
}

fn clean(raw: &str, lead: &str) -> String {
    let mut out = String::with_capacity(lead.len() + raw.len().min(MAX_LINE));
    out.push_str(lead);
    let mut chars = raw.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\x1b' => match chars.next() {
                Some('[') => {
                    let mut params = String::new();
                    let last = loop {
                        match chars.next() {
                            Some(c @ ' '..='?') => params.push(c),
                            other => break other,
                        }
                    };
                    if last == Some('m') && params.chars().all(|c| c.is_ascii_digit() || matches!(c, ';' | ':')) {
                        out.push_str(&format!("\x1b[{params}m"));
                    }
                }
                Some(']') => while let Some(c) = chars.next() {
                    if c == '\x07' || (c == '\x1b' && chars.next_if_eq(&'\\').is_some()) {
                        break;
                    }
                },
                _ => {}
            },
            '\r' if chars.peek().is_some_and(|&c| c != '\r') => {
                out.clear();
                out.push_str(lead);
            }
            '\t' => out.push_str("    "),
            c if c.is_control() || c == '\u{feff}' => {}
            c => out.push(c),
        }
        if out.len() > MAX_LINE {
            out.push('…');
            break;
        }
    }
    out
}

pub fn pieces(text: &str) -> impl Iterator<Item = (Option<&str>, &str)> {
    let mut parts = text.split("\x1b[");
    let first = parts.next().map(|t| (None, t));
    first.into_iter().chain(parts.map(|p| p.split_once('m').map_or((None, p), |(codes, t)| (Some(codes), t))))
}

pub fn plain(text: &str) -> Cow<'_, str> {
    if text.contains('\x1b') { pieces(text).map(|(_, t)| t).collect::<String>().into() } else { text.into() }
}

fn carry(style: &mut String, text: &str) {
    for codes in pieces(text).filter_map(|(codes, _)| codes) {
        if codes.split(';').any(|c| matches!(c, "" | "0" | "39")) {
            style.clear();
        }
        if !matches!(codes, "" | "0" | "39") && style.len() < 64 {
            style.push_str(&format!("\x1b[{codes}m"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(name: &str, state: State, started: i64) -> Step {
        Step { name: name.into(), state, started, completed: started + 1 }
    }

    fn at(second: i64, text: &str) -> String {
        format!("2026-12-19T15:42:{second:02}.3356043Z {text}")
    }

    fn base() -> i64 {
        seconds("2026-12-19T15:42:00.0Z").unwrap()
    }

    fn parse(steps: &[Step], lines: &[String]) -> Log {
        let mut parser = Parser::new(steps);
        lines.iter().for_each(|l| parser.line(l));
        parser.finish()
    }

    fn show(log: &Log) -> Vec<String> {
        log.lines.iter().map(|l| format!("{:?} {} {}", l.kind, l.number, plain(&l.text))).collect()
    }

    #[test]
    fn stamps_are_epoch_seconds() {
        assert_eq!(seconds("1970-01-01T00:00:01Z"), Some(1));
        assert_eq!(seconds("2024-02-29T12:00:00.123Z"), Some(1_709_208_000));
        assert_eq!(seconds("not-a-stamp-at-all-Z"), None);
        assert_eq!(seconds("hello"), None);
    }

    #[test]
    fn lines_land_in_their_steps() {
        let t = base();
        let steps = [
            step("Set up job", State::Success, t + 1),
            step("Run actions/checkout@v7", State::Success, t + 3),
            step("Build on windows", State::Skipped, t + 4),
            step("Test", State::Failure, t + 4),
            step("Quiet", State::Success, t + 9),
            step("Post Run actions/checkout@v7", State::Success, t + 9),
            step("Complete job", State::Success, t + 9),
        ];
        let log = parse(&steps, &[
            format!("\u{feff}{}", at(1, "Current runner version: '2.338.2'")),
            at(3, "still setting up"),
            at(3, "##[group]Run actions/checkout@v7"),
            at(3, "with:"),
            at(3, "##[endgroup]"),
            at(4, "Syncing repository"),
            at(4, "##[start-action display=x;id=y]"),
            at(4, "##[group]Run nested"),
            at(4, "##[endgroup]"),
            at(4, "##[end-action id=y;outcome=success]"),
            at(4, "##[group]Run cargo test"),
            at(4, "error: only the script"),
            at(4, "##[endgroup]"),
            at(8, "\x1b[1m\x1b[31merror\x1b[0m: it broke"),
            at(9, "##[error]Process completed with exit code 101."),
            at(9, "##[group]Run true"),
            at(9, "Post job cleanup."),
            at(9, "[command]/usr/bin/git version"),
            at(9, "Cleaning up orphan processes"),
        ]);
        assert_eq!(show(&log), [
            "Step 0 Set up job",
            "Plain 1 Current runner version: '2.338.2'",
            "Plain 2 still setting up",
            "Step 1 Run actions/checkout@v7",
            "Group 1 Run actions/checkout@v7",
            "Plain 2   with:",
            "Plain 3 Syncing repository",
            "Group 4 Run nested",
            "Step 3 Test",
            "Group 1 Run cargo test",
            "Plain 2   error: only the script",
            "Fault 3 error: it broke",
            "Error 4 Process completed with exit code 101.",
            "Step 4 Quiet",
            "Group 1 Run true",
            "Step 5 Post Run actions/checkout@v7",
            "Plain 1 Post job cleanup.",
            "Command 2 /usr/bin/git version",
            "Step 6 Complete job",
            "Plain 1 Cleaning up orphan processes",
        ]);
        assert_eq!(log.first_error(3), Some(11));
        assert_eq!((log.first_error(1), log.start(2), log.start(3), log.step_at(10)), (None, 3, 8, Some(3)));
        assert_eq!(log.errors().collect::<Vec<_>>(), [11, 12]);
        assert_eq!(log.matches("RUN"), Vec::<usize>::new());
        assert_eq!(log.matches("nested"), [7]);
        let again = Log::from_disk(&log.to_disk()).unwrap();
        assert_eq!(show(&again), show(&log));
        assert!(Log::from_disk("mg-log 0\np1\tx\n").is_none() && Log::from_disk("mg-log 1\n?1\tx\n").is_none());
    }

    #[test]
    fn escapes_are_reduced_to_colours() {
        assert_eq!(clean("a\x1b[2Kb\x1b[31mc\x1b[0m\x1b]8;;http://x\x07link\x1b]8;;\x1b\\\x07", ""), "ab\x1b[31mc\x1b[0mlink");
        assert_eq!(clean("10%\r50%\r100% done\r", "> "), "> 100% done");
        assert_eq!(clean("\ta\x1b", ""), "    a");
        assert!(clean(&"é".repeat(5000), "").len() < MAX_LINE + 10);
        let mut style = String::new();
        carry(&mut style, "\x1b[1;31mred");
        assert_eq!(style, "\x1b[1;31m");
        carry(&mut style, "still red\x1b[0m");
        assert_eq!(style, "");
        assert_eq!(plain("\x1b[38;5;245mgrey\x1b[m m"), "grey m");
    }

    #[test]
    fn huge_logs_keep_the_failure_and_the_end() {
        let steps = [step("Set up job", State::Success, base()), step("Test", State::Failure, base() + 1)];
        let mut parser = Parser::new(&steps);
        parser.line(&at(0, "start"));
        parser.line(&at(1, "##[group]Run test"));
        parser.line(&at(1, "##[endgroup]"));
        for i in 0..400_000 {
            parser.line(&at(2, &if i == 150_000 { "error: the one".to_string() } else { format!("line {i} {}", "x".repeat(60)) }));
            assert!(parser.weight <= BUDGET);
        }
        parser.line(&at(3, "##[error]Process completed with exit code 1."));
        let log = parser.finish();
        let fault = log.first_error(1).unwrap();
        assert_eq!((&*log.lines[fault].text, log.lines[fault].number), ("error: the one", 150_002));
        assert_eq!((log.lines[fault - 1].number, log.lines[fault + 1].number), (150_001, 150_003));
        assert_eq!(log.lines.last().unwrap().number, 400_002);
        let (mut gaps, mut number) = (0, 0);
        for l in &log.lines {
            match l.kind {
                Kind::Step => number = 0,
                Kind::Gap => (gaps, number) = (gaps + 1, number + l.number),
                _ => {
                    number += 1;
                    assert_eq!(l.number, number);
                }
            }
        }
        assert!(gaps == 2, "{gaps}");
    }

    #[test]
    fn long_lines_are_read_in_pieces() {
        let text = format!("one\n{}\n\nlast", "x".repeat(100_000));
        let mut reader = BufReader::with_capacity(64, text.as_bytes());
        let mut line = Vec::new();
        let mut lengths = Vec::new();
        while read_line(&mut reader, &mut line) {
            lengths.push(line.len());
        }
        assert_eq!(lengths, [3, MAX_LINE * 4, 0, 4]);
    }

    #[test]
    fn old_logs_make_room_on_disk() {
        let dir = std::env::temp_dir().join(format!("mg-logs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (i, name) in ["old", "middle", "new"].iter().enumerate() {
            std::fs::write(dir.join(name), [b'x'; 100]).unwrap();
            let file = std::fs::OpenOptions::new().write(true).open(dir.join(name)).unwrap();
            file.set_modified(SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(i as u64 * 100)).unwrap();
        }
        prune(&dir, 250);
        assert!(!dir.join("old").exists() && dir.join("middle").exists() && dir.join("new").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
