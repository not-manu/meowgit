use std::collections::HashMap;
use std::ops::Range;
use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent};

use super::{App, Focus, View};
use crate::clipboard;
use crate::diff::{self, DiffFile, DiffLine, LineKind, Source, hunk_at, next_hunk, previous_hunk};
use crate::git::{Kind, Patch};

const FADE: Duration = Duration::from_millis(300);
const TINT: f32 = 35.0;

pub struct Flash {
    pub lines: Range<usize>,
    since: Instant,
}

impl Flash {
    pub fn percent(&self) -> u32 {
        let left = 1.0 - self.since.elapsed().as_secs_f32() / FADE.as_secs_f32();
        (TINT * left.max(0.0)).round() as u32
    }
}

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Cursor {
    pub at: usize,
    pub from: Option<usize>,
}

impl Cursor {
    fn on(at: usize) -> Self {
        Cursor { at, from: None }
    }

    fn lines(self) -> Option<Range<usize>> {
        self.from.map(|from| from.min(self.at)..from.max(self.at) + 1)
    }
}

#[derive(Debug)]
pub(super) struct Spot {
    pub path: String,
    line: u32,
    source: Source,
}

pub(super) type Kept = (usize, Vec<DiffFile>, Vec<DiffLine>);

pub(super) struct Shown {
    pub row: Option<String>,
    pub diff: Vec<DiffLine>,
    pub files: Vec<DiffFile>,
    pub scroll: usize,
    pub cursor: Cursor,
}

impl Shown {
    pub fn top(&self) -> Option<(String, u32, usize)> {
        let mut rows = self.diff.iter().skip(self.scroll).enumerate().filter(|(_, l)| l.is_source());
        rows.find_map(|(row, l)| Some((self.files.get(l.file)?.path.clone(), l.new?, row)))
    }

    pub fn spot(&self) -> Option<Spot> {
        let at = self.cursor.at;
        let line = || self.diff.get(at).filter(|l| l.is_source()).map(|_| at..at + 1);
        spot(&self.diff, &self.files, hunk_at(&self.diff, at).or_else(line)?)
    }

    pub fn split(&mut self, touched: &str) -> HashMap<String, Kept> {
        let mut kept = HashMap::new();
        while let Some(path) = self.files.last().map(|f| f.path.clone()) {
            let first = self.files.iter().rposition(|f| f.path != path).map_or(0, |i| i + 1);
            let files = self.files.split_off(first);
            let mut lines = self.diff.split_off(files[0].lines.start);
            lines.truncate(files[0].lines.len());
            if path != touched {
                kept.insert(path, (first, files, lines));
            }
        }
        kept
    }
}

impl App {
    pub fn on_hunks(&self) -> bool {
        self.view == View::Status && self.focus == Focus::Diff && !self.status.rows.is_empty()
    }

    pub fn on_lines(&self) -> bool {
        self.focus == Focus::Diff && matches!(self.view, View::Status | View::Log) && !self.diff.is_empty()
    }

    pub fn selecting(&self) -> bool {
        self.on_lines() && self.cursor.from.is_some()
    }

    pub fn on_staged(&self) -> bool {
        self.picked().is_some_and(|(file, _)| file.source == Source::Staged)
    }

    pub fn marked(&self) -> (Range<usize>, Range<usize>) {
        let hunk = hunk_at(&self.diff, self.cursor.at).filter(|_| self.on_hunks());
        let lines = self.cursor.lines().filter(|_| self.on_lines());
        (hunk.unwrap_or_default(), lines.unwrap_or_default())
    }

    pub fn picked(&self) -> Option<(&DiffFile, Range<usize>)> {
        let lines = match self.cursor.lines() {
            Some(lines) => changed(&self.diff, lines)?,
            None => hunk_at(&self.diff, self.cursor.at)?,
        };
        Some((self.files.get(self.diff.get(lines.start)?.file)?, lines))
    }

    pub(super) fn line_key(&mut self, key: KeyEvent) -> bool {
        self.flush();
        match (key.code, self.cursor.from) {
            (KeyCode::Char('v'), None) => self.start_lines(),
            (KeyCode::Char('v') | KeyCode::Esc, Some(_)) => self.stop_lines(),
            (KeyCode::Char('y'), Some(_)) => self.copy_lines(),
            (KeyCode::Char('o'), Some(from)) => self.select_lines(self.cursor.at, from),
            _ => return false,
        }
        true
    }

    pub(super) fn hunk_key(&mut self, key: KeyEvent) -> bool {
        self.flush();
        match (key.code, self.cursor.from) {
            (KeyCode::Char('d'), None) => self.step(true),
            (KeyCode::Char('u'), None) => self.step(false),
            (KeyCode::Char('d' | 'u'), Some(_)) => {}
            (KeyCode::Char(' '), _) => self.stage_picked(),
            (KeyCode::Char('a'), None) => self.toggle_file(),
            (KeyCode::Char('x'), _) => self.start_discard_picked(),
            _ => return false,
        }
        true
    }

    fn step(&mut self, down: bool) {
        let here = hunk_at(&self.diff, self.cursor.at).unwrap_or(self.cursor.at..self.cursor.at);
        let next = if down { next_hunk(&self.diff, here.end) } else { previous_hunk(&self.diff, here.start) };
        if let Some(next) = next {
            self.cursor = Cursor::on(next.start);
            self.reveal();
        }
    }

    pub(super) fn extend(&mut self, delta: isize) {
        let from = self.cursor.from.unwrap_or(self.cursor.at);
        self.select_lines(from, self.cursor.at.saturating_add_signed(delta));
    }

    pub(super) fn select_lines(&mut self, from: usize, at: usize) {
        let last = self.diff.len().saturating_sub(1);
        self.cursor = Cursor { at: at.min(last), from: Some(from.min(last)) };
        self.reveal();
    }

    fn copy_lines(&mut self) {
        let Some(lines) = self.cursor.lines() else { return };
        let sha = self.log.selected().map_or("", |c| &c.short);
        let copied = |l: &DiffLine| if l.kind == LineKind::Meta { format!("{sha}  {}\n", l.copied()) } else { l.copied() + "\n" };
        let text: String = self.diff[lines.clone()].iter().map(copied).collect();
        if let Err(e) = clipboard::copy(&text) {
            self.error = Some(format!("couldn't copy: {e}"));
            return;
        }
        self.cursor = Cursor::on(lines.start);
        self.follow();
        self.flash = Some(Flash { lines, since: Instant::now() });
    }

    pub(super) fn end_flash(&mut self) {
        if self.flash.take_if(|flash| flash.since.elapsed() >= FADE).is_some() && self.picking.is_some() && !self.selecting() {
            self.load_diff();
        }
    }

    pub(super) fn follow(&mut self) {
        if self.view == View::Status && self.cursor.from.is_none() {
            self.cursor.at = follow(&self.diff, self.cursor.at, self.scroll, self.page.max(1));
        }
    }

    fn reveal(&mut self) {
        let (page, at) = (self.page.max(1), self.cursor.at);
        let hunk = hunk_at(&self.diff, at).filter(|_| self.cursor.from.is_none());
        let show = hunk.map_or(at..at + 1, |hunk| around(&self.diff, hunk));
        let end = show.end.min(show.start + page);
        self.scroll = self.scroll.max(end.saturating_sub(page)).min(show.start);
    }

    pub(super) fn stop_lines(&mut self) {
        if self.cursor.from.take().is_some() && self.view == View::Status {
            self.follow();
            self.load_diff();
        }
    }

    pub(super) fn picking_in(&self) -> Option<(String, usize)> {
        if !self.selecting() || self.landing.is_some() {
            return None;
        }
        if self.picking.is_some() {
            return self.picking.clone();
        }
        let (file, lines) = self.picked()?;
        Some((file.path.clone(), diff::block_at(&file.whole, self.diff[lines.start].at?).start))
    }

    fn show_removed(&mut self) {
        let Some((_, hunk)) = self.picked().filter(|(file, _)| file.source == Source::Staged) else { return };
        let at = self.cursor.at.max(self.scroll).clamp(hunk.start, hunk.end - 1);
        self.cursor = Cursor { at, from: Some(at) };
        self.load_diff();
        self.flush();
    }

    fn start_lines(&mut self) {
        let shown = self.scroll..self.scroll + self.page.max(1);
        let near = hunk_at(&self.diff, self.cursor.at).filter(|h| self.on_hunks() && h.start < shown.end && h.end > shown.start);
        if near.is_none() {
            let code = || shown.clone().find(|&i| self.diff.get(i).is_some_and(DiffLine::is_source));
            let at = Some(self.cursor.at).filter(|at| *at > 0 && shown.contains(at)).or_else(code).unwrap_or(self.scroll);
            return self.select_lines(at, at);
        }
        self.picking = None;
        self.show_removed();
        let Some(hunk) = hunk_at(&self.diff, self.cursor.at) else { return };
        let change = |i: &usize| self.diff[*i].kind.is_change();
        let seen = self.cursor.at.max(self.scroll).max(hunk.start);
        if let Some(at) = (seen..hunk.end).find(change).or_else(|| (hunk.start..seen).rev().find(change)) {
            self.cursor = Cursor { at, from: Some(at) };
            self.reveal();
        }
    }

    pub(super) fn click_line(&mut self, line: usize) {
        self.stop_lines();
        if self.view == View::Log || hunk_at(&self.diff, line).is_some() {
            self.cursor = Cursor::on(line);
        }
    }

    pub(super) fn picked_patch(&mut self) -> Option<Patch> {
        self.flush();
        let Some((file, lines)) = self.picked().filter(|(_, lines)| self.diff[lines.start].at.is_some()) else {
            self.error = Some(self.nothing_picked().into());
            return None;
        };
        let folded = self.diff[lines.clone()].iter().any(|l| l.mark.is_some());
        if folded && hunk_at(&self.diff, lines.start) != Some(lines.clone()) {
            self.error = Some("that's part of a staged change, start with v on it to pick lines".into());
            return None;
        }
        let seen = self.cursor.lines().unwrap_or(lines.clone());
        if seen.end <= self.scroll || seen.start >= self.scroll + self.page.max(1) {
            self.reveal();
            return None;
        }
        let change = self.all_changes.iter().find(|c| c.path == file.path)?.clone();
        let staged = file.source == Source::Staged;
        let line = self.diff[lines.clone()].iter().find(|l| folded && l.kind == LineKind::Add).and_then(|l| file.whole[l.at?].new);
        if let Some(recent) = &file.recent
            && let Some(chosen) = line.and_then(|line| recent.block_on(line))
        {
            return Some(Patch { change, staged, base: Some(recent.base), lines: recent.lines.clone(), chosen });
        }
        let first = self.diff[lines.start].at?;
        let chosen = if self.cursor.from.is_some() && !folded { first..self.diff[lines.end - 1].at? + 1 } else { diff::block_at(&file.whole, first) };
        Some(Patch { change, staged, base: None, lines: file.whole.clone(), chosen })
    }

    fn nothing_picked(&self) -> &'static str {
        match self.cursor.lines() {
            Some(lines) if self.diff[lines.clone()].iter().any(|l| l.at.is_some()) => "that's more than one hunk, pick lines from one",
            Some(_) => "no changes in these lines",
            None if next_hunk(&self.diff, 0).is_none() => "no hunks here, a takes the whole file",
            None => "no change here, d and u go to one",
        }
    }

    pub(super) fn land_after(&mut self, patch: &Patch, discard: bool) {
        self.flush();
        let from = if patch.staged { Source::Staged } else { Source::Unstaged };
        let to = if patch.staged { Source::Unstaged } else { Source::Staged };
        let ours = |l: &DiffLine| l.at.is_some_and(|at| patch.chosen.contains(&at)) && self.files[l.file].source == from && self.files[l.file].path == patch.change.path;
        let start = self.diff.iter().position(ours);
        let range = match patch.base {
            Some(_) => self.picked().map(|(_, lines)| lines),
            None => start.map(|start| start..start + self.diff[start..].iter().take_while(|l| ours(l)).count()),
        };
        let line = range.and_then(|range| spot(&self.diff, &self.files, range)).map_or(0, |s| s.line);
        self.landing = Some(Spot { path: patch.change.path.clone(), line, source: if discard { from } else { to } });
    }

    pub(super) fn stay(&mut self, scroll: usize, top: Option<(String, u32, usize)>, spot: Option<Spot>) {
        let row = |path: &str, line: u32| self.diff.iter().position(|l| l.is_source() && l.new >= Some(line) && self.files[l.file].path == path);
        let top = top.and_then(|(path, line, above)| Some(row(&path, line)?.saturating_sub(above)));
        let found = spot.and_then(|s| nearest(&self.diff, &self.files, &s).or_else(|| row(&s.path, s.line)));
        self.scroll = if scroll == 0 { 0 } else { top.unwrap_or(scroll).min(self.diff.len().saturating_sub(1)) };
        self.cursor = found.map_or(self.cursor, Cursor::on);
        if self.focus == Focus::List {
            self.follow();
        }
    }

    pub(super) fn first_hunk(&mut self) {
        self.cursor = Cursor::on(next_hunk(&self.diff, 0).map_or(0, |h| h.start));
    }

    pub(super) fn show_first_hunk(&mut self) {
        let Some(hunk) = next_hunk(&self.diff, 0).filter(|h| self.page > 0 && h.end > self.page) else { return };
        if self.diff[..hunk.start].last().is_some_and(|l| l.kind == LineKind::Rest) {
            self.scroll = hunk.start.saturating_sub(self.page / 4).min(self.diff.len().saturating_sub(self.page));
        }
    }

    pub(super) fn last_hunk(&mut self) {
        self.cursor = Cursor::on(previous_hunk(&self.diff, self.diff.len()).map_or(0, |h| h.start));
    }
}

fn spot(lines: &[DiffLine], files: &[DiffFile], range: Range<usize>) -> Option<Spot> {
    let file = files.get(lines.get(range.start)?.file)?;
    let numbered = |l: &&DiffLine| l.new.is_some();
    let added = lines[range.clone()].iter().find(|l| l.kind == LineKind::Add);
    let line = added.or_else(|| lines[range.clone()].iter().find(numbered));
    let line = line.or_else(|| lines[..range.start].iter().rev().take_while(|l| l.is_source()).find(numbered));
    Some(Spot { path: file.path.clone(), line: line.and_then(|l| l.new).unwrap_or(0), source: file.source })
}

fn nearest(lines: &[DiffLine], files: &[DiffFile], to: &Spot) -> Option<usize> {
    let hunks = std::iter::successors(next_hunk(lines, 0), |hunk| next_hunk(lines, hunk.end));
    let near = hunks.filter_map(|hunk| {
        let here = spot(lines, files, hunk.clone()).filter(|here| here.path == to.path)?;
        Some((here.line.abs_diff(to.line), here.source != to.source, hunk.start))
    });
    near.filter(|(far, ..)| *far <= 1).min().map(|(.., at)| at)
}

fn changed(lines: &[DiffLine], range: Range<usize>) -> Option<Range<usize>> {
    let change = |i: &usize| lines.get(*i).is_some_and(|l| l.at.is_some());
    let start = range.clone().find(change)?;
    let end = range.rev().find(change)? + 1;
    hunk_at(lines, start).filter(|hunk| end <= hunk.end).map(|_| start..end)
}

fn around(lines: &[DiffLine], hunk: Range<usize>) -> Range<usize> {
    let rest = |l: &&DiffLine| l.kind == LineKind::Rest;
    let header = |l: &&DiffLine| l.kind == LineKind::File || (l.kind == LineKind::Info && l.text.is_empty());
    let start = hunk.start - lines[..hunk.start].iter().rev().take(3).take_while(rest).count();
    let start = start - lines[..start].iter().rev().take_while(header).count();
    start..hunk.end + lines[hunk.end..].iter().take(3).take_while(rest).count()
}

fn follow(lines: &[DiffLine], at: usize, scroll: usize, height: usize) -> usize {
    let bottom = (scroll + height).min(lines.len());
    let seen = |h: &Range<usize>| h.start < bottom && h.end > scroll;
    if hunk_at(lines, at).is_some_and(|h| seen(&h)) {
        return at;
    }
    let near = if at >= bottom { previous_hunk(lines, bottom) } else { hunk_at(lines, scroll).or_else(|| next_hunk(lines, scroll)) };
    near.filter(seen).map_or(at, |h| h.start)
}

pub(super) fn describe(patch: &Patch) -> (String, String) {
    let changed: Vec<usize> = patch.chosen.clone().filter(|&i| patch.lines[i].kind.is_change()).collect();
    let (first, last) = (changed.first().map_or(0, |i| *i), changed.last().map_or(0, |i| i + 1));
    let lines = diff::place(&patch.lines[first..last]).map_or(String::new(), |p| match (p.lines.start(), p.lines.end()) {
        (a, b) if a == b => format!("line {a}"),
        (a, b) => format!("lines {a}-{b}"),
    });
    let name = patch.change.path.rsplit('/').next().unwrap_or_default();
    let title = format!("discard {}{lines} of {name}", if patch.staged { "staged " } else { "" });
    let count = |lines: &[DiffLine], kind| lines.iter().filter(|l| l.kind == kind).count();
    let chosen = &patch.lines[patch.chosen.clone()];
    let (adds, dels) = (count(chosen, LineKind::Add), count(chosen, LineKind::Del));
    let new = if patch.staged { (Some(Kind::Added), None) } else { (None, Some(Kind::Untracked)) };
    let born = patch.base.is_none() && (patch.change.staged, patch.change.unstaged) == new && adds == count(&patch.lines, LineKind::Add);
    let label = match (adds, dels) {
        _ if born => "delete the file".to_string(),
        (a, 0) => format!("remove {a} added"),
        (0, d) => format!("bring back {d} deleted"),
        (a, d) => format!("remove {a} added, bring back {d} deleted"),
    };
    (title, if patch.staged { label + ", also in the index" } else { label })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn numbered(range: Range<usize>) -> String {
        range.map(|n| format!("line {n}\n")).collect()
    }

    fn sample() -> Vec<DiffLine> {
        let old = numbered(0..100);
        let new = old.replace("line 20\n", "TWENTY\n").replace("line 40\n", &"FORTY\n".repeat(30)).replace("line 90\n", "");
        let mut lines = Vec::new();
        for (file, (old, new)) in [(old.as_str(), new.as_str()), ("", "one\ntwo\n")].into_iter().enumerate() {
            lines.extend([DiffLine::plain(LineKind::Info, ""), DiffLine::plain(LineKind::File, "a")]);
            diff::lines(old.as_bytes(), new.as_bytes(), file, &mut lines);
        }
        lines
    }

    #[test]
    fn scrolling_takes_the_cursor_to_a_hunk_on_screen() {
        let lines = sample();
        let hunks: Vec<usize> = lines.iter().enumerate().filter(|(_, l)| l.kind == LineKind::Hunk).map(|(i, _)| i).collect();
        assert_eq!(follow(&lines, hunks[0], 1, 10), hunks[0]);
        assert_eq!(follow(&lines, hunks[0], hunks[1] + 5, 10), hunks[1]);
        assert_eq!(follow(&lines, hunks[3], hunks[1] + 5, 10), hunks[1]);
        assert_eq!(follow(&lines, hunks[3], 0, 5), hunks[0]);
        assert_eq!(follow(&lines, hunks[1] + 8, hunks[1] + 5, 10), hunks[1] + 8);
        assert_eq!(follow(&[], 0, 0, 10), 0);
    }

    fn view(head: &str, index: &str, work: &str, full: bool) -> (Vec<DiffLine>, Vec<DiffFile>) {
        let whole = |old: &str, new: &str, file| {
            let mut lines = Vec::new();
            diff::lines(old.as_bytes(), new.as_bytes(), file, &mut lines);
            lines
        };
        let (staged, unstaged) = (whole(head, index, 0), whole(index, work, 1));
        let lines = diff::overlay(&staged, &[], &unstaged, index.as_bytes(), full, |_, _| false);
        let file = |source, whole| DiffFile { path: "a".into(), source, colors: [None, None], lines: 0..lines.len(), whole, recent: None };
        let files = vec![file(Source::Staged, staged), file(Source::Unstaged, unstaged)];
        (lines, files)
    }

    fn hunks(lines: &[DiffLine]) -> Vec<Range<usize>> {
        std::iter::successors(next_hunk(lines, 0), |hunk| next_hunk(lines, hunk.end)).collect()
    }

    #[test]
    fn staged_parts_fold_to_marks_and_unstaged_parts_stay_a_diff() {
        let old = numbered(0..20);
        let index = old.replace("line 0\n", "ZERO\n").replace("line 5\n", "FIVE\nmore\n").replace("line 10\n", "");
        let work = index.replace("line 15\n", "FIFTEEN\n");
        let show = |lines: &[DiffLine]| {
            let sign = |l: &DiffLine| match (l.mark, l.kind) {
                (Some(diff::Mark::Added), _) => "|",
                (Some(diff::Mark::Removed), _) => "_",
                (Some(diff::Mark::Replaced), _) => "%",
                (_, LineKind::Add) => "+",
                (_, LineKind::Del) => "-",
                _ => " ",
            };
            lines.iter().filter(|l| l.at.is_some()).map(|l| format!("{}{}", sign(l), l.text)).collect::<Vec<_>>()
        };
        assert_eq!(show(&view(&old, &index, &work, true).0), ["%ZERO", "_line 4", "|FIVE", "|more", "_line 9", "-line 15", "+FIFTEEN"]);
        assert_eq!(show(&view(&old, &work, &work, true).0), ["%ZERO", "_line 4", "|FIVE", "|more", "_line 9", "_line 14", "|FIFTEEN"]);
        assert_eq!(show(&view(&old, &numbered(1..20), &numbered(1..20), true).0), ["_line 1"]);
        assert_eq!(show(&view("a\nb\n", "", "", true).0), ["-a", "-b"]);
    }

    #[test]
    fn new_edits_in_a_staged_block_are_hunks_of_their_own() {
        let base = numbered(0..10);
        let index = base.replace("line 4\n", "FOUR\nfour\n").replace("line 8\n", "");
        let whole = |old: &str| {
            let mut lines = Vec::new();
            diff::lines(old.as_bytes(), index.as_bytes(), 0, &mut lines);
            lines
        };
        let shown = |recent: &[DiffLine]| hunks(&diff::overlay(&whole(""), recent, &[], index.as_bytes(), true, |_, _| false));
        assert_eq!(shown(&[]), vec![0..10]);
        assert_eq!(shown(&whole(&base)), vec![0..4, 4..6, 6..8, 8..9, 9..10]);
    }

    #[test]
    fn one_view_has_every_line_and_every_change_and_staging_stays_put() {
        let mut seed = 7u64;
        let mut roll = |n: usize| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as usize % n
        };
        let mut edit = |text: &str| {
            let mut lines: Vec<String> = text.lines().map(String::from).collect();
            for _ in 0..roll(5) {
                let at = roll(lines.len());
                match roll(3) {
                    0 if lines.len() > 5 => drop(lines.remove(at)),
                    1 => lines[at] = format!("changed {}", roll(1000)),
                    _ => lines.insert(at, format!("added {}", roll(1000))),
                }
            }
            lines.join("\n") + "\n"
        };
        for round in 0..3000 {
            let head = numbered(0..25);
            let index = edit(&head);
            let work = edit(&index);
            let (lines, files) = view(&head, &index, &work, true);
            let numbers = lines.iter().filter(|l| l.new.is_some()).map(|l| (l.new.unwrap(), l.text.as_str())).collect::<Vec<_>>();
            assert_eq!(numbers, work.lines().enumerate().map(|(i, l)| (i as u32 + 1, l)).collect::<Vec<_>>(), "round {round}");
            let picked: Vec<usize> = lines.iter().filter(|l| l.file == 1).filter_map(|l| l.at).collect();
            let all: Vec<usize> = (0..files[1].whole.len()).filter(|&i| files[1].whole[i].kind.is_change()).collect();
            assert_eq!(picked, all, "round {round}");
            assert!(lines.iter().all(|l| l.at.is_some() == l.kind.is_code()));
            let (parts, _) = view(&head, &index, &work, false);
            let code = |lines: &[DiffLine]| lines.iter().filter(|l| l.at.is_some()).cloned().collect::<Vec<_>>();
            assert!(code(&parts) == code(&lines), "round {round}");

            let (lines, files) = view(&index, &index, &work, true);
            for hunk in hunks(&lines) {
                let here = spot(&lines, &files, hunk.clone()).unwrap();
                let whole = &files[1].whole;
                let chosen = diff::block_at(whole, lines[hunk.start].at.unwrap());
                let next = String::from_utf8(diff::mix(index.as_bytes(), work.as_bytes(), whole, &chosen, true).data).unwrap();
                let (after, after_files) = view(&index, &next, &work, true);
                let at = nearest(&after, &after_files, &Spot { source: Source::Staged, ..here }).unwrap();
                assert_eq!(after_files[after[at].file].source, Source::Staged, "round {round}");
                let back = spot(&after, &after_files, hunk_at(&after, at).unwrap()).unwrap();
                let at = nearest(&lines, &files, &Spot { source: Source::Unstaged, ..back }).unwrap();
                assert_eq!(at, hunk.start, "round {round}");
            }
        }
    }

    #[test]
    fn a_selection_stages_only_inside_one_hunk() {
        let old = numbered(0..20);
        let work = old.replace("line 5\n", "FIVE\n").replace("line 15\n", "FIFTEEN\n");
        let (lines, _) = view(&old, &old, &work, true);
        let hunks = hunks(&lines);
        assert_eq!((hunks.len(), hunks[0].len()), (2, 2));
        let (first, second) = (hunks[0].clone(), hunks[1].clone());
        assert_eq!(changed(&lines, 0..second.start), Some(first.clone()));
        assert_eq!(changed(&lines, first.end - 1..second.start), Some(first.end - 1..first.end));
        assert_eq!(changed(&lines, 0..lines.len()), None);
        assert_eq!(changed(&lines, 0..first.start), None);
    }

    #[test]
    fn copies_what_is_on_screen_without_signs() {
        let mut lines = vec![DiffLine::plain(LineKind::Meta, "ann\u{1f}today"), DiffLine::plain(LineKind::Subject, "  fix it"), DiffLine::plain(LineKind::Message, "    indented")];
        diff::lines(b"a\n\told\n", b"a\n\tnew  \n", 0, &mut lines);
        assert_eq!(lines.iter().map(DiffLine::copied).collect::<Vec<_>>(), ["ann  today", "fix it", "  indented", "", "a", "\told", "\tnew  "]);
    }

    #[test]
    fn says_exactly_what_a_discard_removes() {
        let old = numbered(1..20);
        let new = old.replace("line 5\n", "FIVE\nFIVE\n");
        let mut lines = Vec::new();
        diff::lines(old.as_bytes(), new.as_bytes(), 0, &mut lines);
        let change = crate::git::Change { path: "src/a.rs".into(), ..Default::default() };
        let patch = |chosen: Range<usize>, staged| Patch { change: change.clone(), staged, base: None, lines: lines.clone(), chosen };
        let said = |p: &Patch| describe(p);
        assert_eq!(said(&patch(0..lines.len(), false)), ("discard lines 5-6 of a.rs".into(), "remove 2 added, bring back 1 deleted".into()));
        assert_eq!(said(&patch(4..5, true)), ("discard staged line 5 of a.rs".into(), "bring back 1 deleted, also in the index".into()));
        assert_eq!(said(&patch(6..7, false)), ("discard line 6 of a.rs".into(), "remove 1 added".into()));
        lines.clear();
        diff::lines(b"", b"one\ntwo\n", 0, &mut lines);
        let patch = |chosen: Range<usize>, kind| Patch { change: crate::git::Change { unstaged: Some(kind), ..change.clone() }, staged: false, base: None, lines: lines.clone(), chosen };
        assert_eq!(said(&patch(0..3, Kind::Untracked)).1, "delete the file");
        assert_eq!(said(&patch(1..2, Kind::Untracked)).1, "remove 1 added");
        assert_eq!(said(&patch(0..3, Kind::Modified)).1, "remove 2 added");
    }
}
