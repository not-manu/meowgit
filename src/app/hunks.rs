use std::collections::HashMap;
use std::ops::Range;

use crossterm::event::{KeyCode, KeyEvent};

use super::{App, Focus, View};
use crate::diff::{self, DiffFile, DiffLine, LineKind, Source, hunk_at, next_hunk, previous_hunk};
use crate::git::{Kind, Patch};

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

pub(super) struct Spot {
    source: Source,
    path: String,
    new: bool,
    line: u32,
}

pub(super) struct Landing {
    pub path: String,
    spot: Option<Spot>,
    row: usize,
    by_line: bool,
}

pub(super) struct Shown {
    pub row: Option<String>,
    pub diff: Vec<DiffLine>,
    pub files: Vec<DiffFile>,
    pub scroll: usize,
    pub cursor: Cursor,
}

impl Shown {
    pub fn split(&mut self, touched: &str) -> HashMap<(Source, String), (DiffFile, Vec<DiffLine>)> {
        let mut blocks = HashMap::new();
        for file in std::mem::take(&mut self.files).into_iter().rev() {
            let mut lines = self.diff.split_off(file.lines.start);
            lines.truncate(file.lines.len());
            if file.path != touched {
                blocks.insert((file.source, file.path.clone()), (file, lines));
            }
        }
        blocks
    }
}

impl App {
    pub fn on_hunks(&self) -> bool {
        self.view == View::Status && self.focus == Focus::Diff && !self.status.rows.is_empty()
    }

    pub fn selecting(&self) -> bool {
        self.on_hunks() && self.cursor.from.is_some()
    }

    pub fn on_staged(&self) -> bool {
        self.picked().is_some_and(|(file, _)| file.source == Source::Staged)
    }

    pub fn marked(&self) -> Option<(Range<usize>, Option<Range<usize>>)> {
        let hunk = self.on_hunks().then(|| hunk_at(&self.diff, self.cursor.at))??;
        Some((hunk, self.cursor.lines()))
    }

    pub fn picked(&self) -> Option<(&DiffFile, Range<usize>)> {
        let lines = self.cursor.lines().or_else(|| hunk_at(&self.diff, self.cursor.at))?;
        Some((self.files.get(self.diff.get(lines.start)?.file)?, lines))
    }

    pub(super) fn hunk_key(&mut self, key: KeyEvent) -> bool {
        self.flush();
        match (key.code, self.cursor.from) {
            (KeyCode::Char('j') | KeyCode::Down, _) => self.step(true),
            (KeyCode::Char('k') | KeyCode::Up, _) => self.step(false),
            (KeyCode::Char(' '), _) => self.stage_picked(),
            (KeyCode::Char('d'), _) => self.start_discard_picked(),
            (KeyCode::Char('v'), None) => self.start_lines(),
            (KeyCode::Char('v') | KeyCode::Esc, Some(_)) => self.stop_lines(),
            (KeyCode::Char('o'), Some(from)) => {
                self.cursor = Cursor { at: from, from: Some(self.cursor.at) };
                self.reveal();
            }
            _ => return false,
        }
        true
    }

    fn step(&mut self, down: bool) {
        if self.selecting() {
            return self.extend(if down { 1 } else { -1 });
        }
        (self.cursor.at, self.scroll) = step(&self.diff, self.cursor.at, self.scroll, self.page.max(1), down);
    }

    pub(super) fn extend(&mut self, delta: isize) {
        let Some(hunk) = hunk_at(&self.diff, self.cursor.at) else { return };
        self.cursor.at = self.cursor.at.saturating_add_signed(delta).clamp(hunk.start + 1, hunk.end - 1);
        self.reveal();
    }

    pub(super) fn follow(&mut self) {
        if self.view == View::Status && self.cursor.from.is_none() {
            self.cursor.at = follow(&self.diff, self.cursor.at, self.scroll, self.page.max(1));
        }
    }

    fn reveal(&mut self) {
        let page = self.page.max(1);
        let hunk = hunk_at(&self.diff, self.cursor.at).filter(|h| h.len() <= page && self.cursor.from.is_none());
        let show = hunk.unwrap_or(self.cursor.at..self.cursor.at + 1);
        self.scroll = self.scroll.max(show.end.saturating_sub(page)).min(show.start);
    }

    pub(super) fn stop_lines(&mut self) {
        if self.cursor.from.take().is_some() {
            self.load_diff();
        }
    }

    pub(super) fn picking_in(&self) -> Option<String> {
        let (file, _) = self.picked().filter(|_| self.selecting() && self.landing.is_none())?;
        Some(file.path.clone())
    }

    fn show_removed(&mut self) {
        let Some((_, hunk)) = self.picked().filter(|(file, _)| file.whole.is_some()) else { return };
        let at = self.cursor.at.max(self.scroll).clamp(hunk.start + 1, hunk.end - 1);
        self.cursor = Cursor { at, from: Some(at) };
        self.load_diff();
        self.flush();
    }

    fn start_lines(&mut self) {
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
        let Some(hunk) = hunk_at(&self.diff, line) else { return };
        self.cursor = match self.cursor.from.filter(|from| hunk.contains(from) && line > hunk.start) {
            Some(from) => Cursor { at: line, from: Some(from) },
            None => {
                self.stop_lines();
                Cursor::on(line)
            }
        };
    }

    pub(super) fn picked_patch(&mut self) -> Option<Patch> {
        self.flush();
        let problem = match self.picked() {
            None => "no hunks here, use the file list",
            Some((_, lines)) if lines.end <= self.scroll || lines.start >= self.scroll + self.page.max(1) => {
                self.reveal();
                return None;
            }
            Some((file, lines)) => {
                let (start, staged, shown) = (file.lines.start, file.source == Source::Staged, &self.diff[file.lines.clone()]);
                let (all, chosen) = match &file.whole {
                    Some(whole) => (whole.as_slice(), diff::whole_hunk(shown, lines.start - start, whole)?),
                    None => (shown, lines.start - start..lines.end - start),
                };
                if all[chosen.clone()].iter().any(|l| l.kind.is_change()) {
                    let change = self.all_changes.iter().find(|c| c.path == file.path)?.clone();
                    return Some(Patch { change, staged, lines: all.to_vec(), chosen });
                }
                "only unchanged lines selected"
            }
        };
        self.error = Some(problem.into());
        None
    }

    pub(super) fn land_after(&mut self, patch: &Patch, discard: bool) {
        self.flush();
        let source = if patch.staged { Source::Staged } else { Source::Unstaged };
        let new = !patch.staged && !discard;
        let by_line = patch.lines[patch.chosen.start].kind != LineKind::Hunk;
        let landing = |spot, row| Landing { path: patch.change.path.clone(), spot, row, by_line };
        let Some(file) = self.files.iter().find(|f| f.source == source && f.path == patch.change.path) else {
            self.landing = Some(landing(None, 0));
            return;
        };
        let shown = |l: &&DiffLine| file.whole.is_none() || l.kind != LineKind::Del;
        let [start, end] = [patch.chosen.start, patch.chosen.end].map(|i| file.lines.start + patch.lines[..i].iter().filter(shown).count());
        let left = |i: &usize| {
            let (kind, file) = (self.diff[*i].kind, self.diff[*i].file);
            (kind.is_change() || kind == LineKind::Hunk && self.files[file].whole.is_some()) && self.files[file].source == source
        };
        let next = (end..self.diff.len()).find(left).or_else(|| (0..start).rev().find(left));
        let spot = match next.or_else(|| (start..end).find(left)) {
            Some(i) if next.is_none() => self.spot(i, new).map(|spot| Spot { source: if patch.staged { Source::Unstaged } else { Source::Staged }, ..spot }),
            Some(i) => self.spot(i, new),
            None => None,
        };
        self.landing = Some(landing(spot, start.saturating_sub(self.scroll)));
    }

    fn spot(&self, at: usize, new: bool) -> Option<Spot> {
        spot(&self.diff, &self.files, at, new)
    }

    pub(super) fn land(&mut self, landing: Landing) {
        let found = landing.spot.and_then(|spot| find(&self.diff, &self.files, &spot, LineKind::is_change));
        let at = found.or_else(|| next_hunk(&self.diff, 0).map(|h| h.start)).unwrap_or(0);
        let top = hunk_at(&self.diff, at).map_or(at, |h| h.start);
        self.cursor = Cursor::on(if landing.by_line { at } else { top });
        self.scroll = top.saturating_sub(landing.row).min(self.diff.len().saturating_sub(self.page.max(1)));
        self.reveal();
    }

    pub(super) fn keep_place(&mut self, before: Shown) {
        if self.diff == before.diff {
            (self.scroll, self.cursor) = (before.scroll, before.cursor);
            return;
        }
        let new = |f: &DiffFile| f.source == Source::Unstaged;
        let spot = before.diff.get(before.cursor.at).and_then(|l| before.files.get(l.file)).and_then(|f| spot(&before.diff, &before.files, before.cursor.at, new(f)));
        let at = spot.filter(|_| before.scroll > 0 || self.focus == Focus::Diff).and_then(|spot| find(&self.diff, &self.files, &spot, LineKind::is_code));
        if let Some(at) = at {
            self.cursor = Cursor::on(at);
            self.scroll = (at + before.scroll).saturating_sub(before.cursor.at).min(self.diff.len().saturating_sub(1));
            self.follow();
        }
    }

    pub(super) fn first_hunk(&mut self) {
        self.cursor = Cursor::on(next_hunk(&self.diff, 0).map_or(0, |h| h.start));
    }

    pub(super) fn last_hunk(&mut self) {
        self.cursor = Cursor::on(previous_hunk(&self.diff, self.diff.len()).map_or(0, |h| h.start));
    }
}

fn number(line: &DiffLine, new: bool) -> Option<u32> {
    if new { line.new } else { line.old }
}

fn spot(lines: &[DiffLine], files: &[DiffFile], at: usize, new: bool) -> Option<Spot> {
    hunk_at(lines, at)?;
    let file = files.get(lines[at].file)?;
    let line = lines.get(at..file.lines.end)?.iter().find_map(|l| number(l, new)).unwrap_or(u32::MAX);
    Some(Spot { source: file.source, path: file.path.clone(), new, line })
}

fn find(lines: &[DiffLine], files: &[DiffFile], spot: &Spot, fits: fn(LineKind) -> bool) -> Option<usize> {
    let file = files.iter().find(|f| f.source == spot.source && f.path == spot.path)?;
    let fits = if file.whole.is_some() { LineKind::is_code } else { fits };
    let (mut found, mut last, mut line) = (None, None, u32::MAX);
    for i in file.lines.clone().rev().filter(|&i| lines[i].kind.is_code()) {
        line = number(&lines[i], spot.new).unwrap_or(line);
        if fits(lines[i].kind) {
            last = last.or(Some(i));
            found = if line >= spot.line { Some(i) } else { found };
        }
    }
    found.or(last)
}

fn lead(lines: &[DiffLine], start: usize) -> usize {
    let header = |l: &DiffLine| matches!(l.kind, LineKind::File | LineKind::Title) || (l.kind == LineKind::Info && l.text.is_empty());
    start - lines[..start].iter().rev().take_while(|l| header(l)).count()
}

fn step(lines: &[DiffLine], at: usize, scroll: usize, height: usize, down: bool) -> (usize, usize) {
    let bottom = scroll + height;
    let here = hunk_at(lines, at).unwrap_or(at..at);
    let (unseen, next) = if down {
        (here.end > bottom, next_hunk(lines, here.end))
    } else {
        (here.start < scroll, previous_hunk(lines, here.start))
    };
    let Some(next) = next.filter(|_| !unseen) else {
        let end = lines.len().saturating_sub(height).max(scroll);
        return (at, if down { (scroll + 1).min(end) } else { scroll.saturating_sub(1) });
    };
    let (top, fit) = (lead(lines, next.start), next.end.saturating_sub(height));
    let target = if down { scroll.max(fit.min(top)) } else { scroll.min(top.max(fit)) };
    if target > bottom {
        return (at, bottom);
    }
    if target + height < scroll {
        return (at, scroll - height);
    }
    (next.start, target)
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
    let born = (patch.change.staged, patch.change.unstaged) == new && adds == count(&patch.lines, LineKind::Add);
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

    fn sections(files: &[(Source, &str, &str, &str)]) -> (Vec<DiffLine>, Vec<DiffFile>) {
        let (mut lines, mut out) = (Vec::new(), Vec::new());
        for (source, path, old, new) in files {
            lines.push(DiffLine::plain(LineKind::Info, ""));
            lines.push(DiffLine::plain(LineKind::File, *path));
            let start = lines.len();
            diff::lines(old.as_bytes(), new.as_bytes(), out.len(), &mut lines);
            out.push(DiffFile { path: path.to_string(), source: *source, colors: [None, None], lines: start..lines.len(), whole: None });
        }
        (lines, out)
    }

    fn sample() -> Vec<DiffLine> {
        let old = numbered(0..100);
        let new = old.replace("line 20\n", "TWENTY\n").replace("line 40\n", &"FORTY\n".repeat(30)).replace("line 90\n", "");
        sections(&[(Source::Unstaged, "a", &old, &new), (Source::Unstaged, "b", "", "one\ntwo\n")]).0
    }

    #[test]
    fn steps_show_every_line_and_reach_every_hunk_both_ways() {
        let lines = sample();
        let hunks: Vec<usize> = lines.iter().enumerate().filter(|(_, l)| l.kind == LineKind::Hunk).map(|(i, _)| i).collect();
        assert_eq!(hunks.len(), 4);
        for height in [7, 12, 25, 200] {
            let (mut at, mut scroll) = (hunks[0], 0);
            for down in [true, false] {
                let (mut seen, mut visited) = (vec![false; lines.len()], vec![hunk_at(&lines, at).unwrap().start]);
                for _ in 0..500 {
                    seen.iter_mut().skip(scroll).take(height).for_each(|s| *s = true);
                    let shown = hunk_at(&lines, at).unwrap();
                    assert!(shown.start < scroll + height && shown.end > scroll, "height {height}: the current hunk left the screen");
                    (at, scroll) = step(&lines, at, scroll, height, down);
                    if visited.last() != Some(&at) {
                        visited.push(at);
                    }
                }
                assert!(seen.iter().all(|s| *s), "height {height}: skipped lines");
                let expected: Vec<usize> = if down { hunks.clone() } else { hunks.iter().rev().copied().collect() };
                assert_eq!(visited, expected, "height {height}");
            }
            assert_eq!(scroll, 0);
        }
    }

    #[test]
    fn steps_stop_at_files_without_hunks_on_the_way() {
        let mut lines = sample();
        let second = next_hunk(&lines, 4).unwrap().start;
        lines.splice(second..second, (0..50).map(|n| DiffLine::plain(LineKind::Info, format!("binary {n}"))));
        let (at, scroll) = step(&lines, 2, 0, 12, true);
        assert_eq!((at, scroll), (2, 12));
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

    #[test]
    fn finds_the_same_change_after_the_other_side_moved() {
        let old = numbered(0..60);
        let new = old.replace("line 10\n", "TEN\nTEN\n").replace("line 30\n", "THIRTY\n").replace("line 50\n", "");
        let (lines, files) = sections(&[(Source::Unstaged, "a", &old, &new)]);
        let change = |lines: &[DiffLine], text: &str| lines.iter().position(|l| l.text == text && l.kind.is_change()).unwrap();
        let place = |lines: &[DiffLine], files: &[DiffFile], text: &str| spot(lines, files, change(lines, text), true).unwrap();
        let index = old.replace("line 10\n", "TEN\nTEN\n");
        let (later, later_files) = sections(&[(Source::Staged, "a", &old, &index), (Source::Unstaged, "a", &index, &new)]);
        for text in ["line 30", "THIRTY", "line 50"] {
            let found = find(&later, &later_files, &place(&lines, &files, text), LineKind::is_change).unwrap();
            assert_eq!(hunk_at(&later, found), hunk_at(&later, change(&later, text)), "{text}");
        }
        let gone = Spot { path: "b".into(), ..place(&lines, &files, "THIRTY") };
        assert!(find(&later, &later_files, &gone, LineKind::is_change).is_none());
    }

    #[test]
    fn a_staged_file_collapses_to_marks_and_still_picks_whole_hunks() {
        use diff::Mark::{Added, Changed, Removed};
        let old = numbered(0..60);
        let build = |new: &str| {
            let mut lines = vec![DiffLine::plain(LineKind::Title, "staged changes")];
            diff::lines(old.as_bytes(), new.as_bytes(), 0, &mut lines);
            let whole = diff::collapse(&mut lines, 1);
            (lines.split_off(1), whole)
        };
        let marks = |new: &str| build(new).0.into_iter().filter_map(|l| Some((l.text, l.mark?))).collect::<Vec<_>>();
        let marked = |all: &[(&str, diff::Mark)]| all.iter().map(|(text, mark)| (text.to_string(), *mark)).collect::<Vec<_>>();
        let new = old.replace("line 10\n", "line TEN\n").replace("line 30\n", "").replace("line 50\n", "more\nline 500\n");
        assert_eq!(marks(&new), marked(&[("line TEN", Changed), ("line 29", Removed), ("more", Added), ("line 500", Changed)]));
        assert_eq!(marks(&old.replace("line 10\n", "line 10\nmore\n")), marked(&[("more", Added)]));
        assert_eq!(marks(&numbered(2..58)), marked(&[("line 2", Removed), ("line 57", Removed)]));
        assert_eq!(marks(&old.replace("line 10\nline 11\n", "line 110\n")), marked(&[("line 9", Removed), ("line 110", Changed)]));

        let (shown, whole) = build(&new);
        let whole = whole.unwrap();
        assert!(shown.iter().all(|l| l.kind != LineKind::Del));
        let (mut at, mut from) = (0, 0);
        for changed in [vec!["line 10", "line TEN"], vec!["line 30"], vec!["line 50", "more", "line 500"]] {
            let here = next_hunk(&shown, at).unwrap();
            let picked = diff::whole_hunk(&shown, here.start, &whole).unwrap();
            assert_eq!(Some(picked.clone()), next_hunk(&whole, from));
            assert_eq!(whole[picked.clone()].iter().filter(|l| l.kind.is_change()).map(|l| l.text.as_str()).collect::<Vec<_>>(), changed);
            (at, from) = (here.end, picked.end);
        }
        let (shown, whole) = build("");
        assert!(whole.is_none() && shown.iter().skip(1).all(|l| l.kind == LineKind::Del && l.mark.is_none()));
    }

    #[test]
    fn finds_the_right_hunk_when_its_removed_lines_are_hidden() {
        let old = numbered(0..60);
        let new = ["line 10\n", "line 30\n", "line 50\n"].iter().fold(old.clone(), |text, line| text.replace(line, ""));
        let (full, full_files) = sections(&[(Source::Staged, "a", &old, &new)]);
        let (mut lines, mut files) = (full.clone(), full_files.clone());
        files[0].whole = diff::collapse(&mut lines, files[0].lines.start);
        files[0].lines.end = lines.len();
        for (n, text) in ["line 10", "line 30", "line 50"].into_iter().enumerate() {
            let removed = full.iter().position(|l| l.text == text).unwrap();
            let header = lines.iter().enumerate().filter(|(_, l)| l.kind == LineKind::Hunk).nth(n).unwrap().0;
            for place in [spot(&full, &full_files, removed, false), spot(&lines, &files, header, false)] {
                let found = find(&lines, &files, &place.unwrap(), LineKind::is_change).unwrap();
                assert_eq!(hunk_at(&lines, found).unwrap().start, header, "{text}");
            }
        }
    }

    #[test]
    fn says_exactly_what_a_discard_removes() {
        let old = numbered(1..20);
        let new = old.replace("line 5\n", "FIVE\nFIVE\n");
        let mut lines = Vec::new();
        diff::lines(old.as_bytes(), new.as_bytes(), 0, &mut lines);
        let change = crate::git::Change { path: "src/a.rs".into(), ..Default::default() };
        let patch = |chosen: Range<usize>, staged| Patch { change: change.clone(), staged, lines: lines.clone(), chosen };
        let said = |p: &Patch| describe(p);
        assert_eq!(said(&patch(0..lines.len(), false)), ("discard lines 5-6 of a.rs".into(), "remove 2 added, bring back 1 deleted".into()));
        assert_eq!(said(&patch(4..5, true)), ("discard staged line 5 of a.rs".into(), "bring back 1 deleted, also in the index".into()));
        assert_eq!(said(&patch(6..7, false)), ("discard line 6 of a.rs".into(), "remove 1 added".into()));
        lines.clear();
        diff::lines(b"", b"one\ntwo\n", 0, &mut lines);
        let patch = |chosen: Range<usize>, kind| Patch { change: crate::git::Change { unstaged: Some(kind), ..change.clone() }, staged: false, lines: lines.clone(), chosen };
        assert_eq!(said(&patch(0..3, Kind::Untracked)).1, "delete the file");
        assert_eq!(said(&patch(1..2, Kind::Untracked)).1, "remove 1 added");
        assert_eq!(said(&patch(0..3, Kind::Modified)).1, "remove 2 added");
    }
}
