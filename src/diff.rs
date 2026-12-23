use std::ops::{Range, RangeInclusive};

use imara_diff::{Algorithm, Diff, Hunk, InternedInput, sources::byte_lines};

const CONTEXT: u32 = 3;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LineKind {
    Title,
    Meta,
    Subject,
    Branch,
    LogRow,
    Check,
    Message,
    File,
    Stat,
    Hunk,
    Context,
    Add,
    Del,
    Info,
}

impl LineKind {
    pub fn is_change(self) -> bool {
        matches!(self, LineKind::Add | LineKind::Del)
    }

    pub fn is_code(self) -> bool {
        self.is_change() || self == LineKind::Context
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Source {
    Staged,
    Unstaged,
    Commit,
}

#[derive(Clone)]
pub struct DiffFile {
    pub path: String,
    pub source: Source,
    pub colors: [Option<u64>; 2],
    pub lines: Range<usize>,
    pub whole: Option<Vec<DiffLine>>,
}

#[derive(Clone, PartialEq)]
pub struct DiffLine {
    pub kind: LineKind,
    pub file: usize,
    pub old: Option<u32>,
    pub new: Option<u32>,
    pub text: String,
    pub emph: Option<Range<usize>>,
    pub unended: bool,
}

impl DiffLine {
    pub fn plain(kind: LineKind, text: impl Into<String>) -> Self {
        Self { kind, file: 0, old: None, new: None, text: text.into(), emph: None, unended: false }
    }

    pub fn source_line(&self) -> Option<(bool, usize)> {
        match (self.new, self.old) {
            (Some(n), _) => Some((true, n as usize - 1)),
            (None, Some(o)) => Some((false, o as usize - 1)),
            _ => None,
        }
    }
}

pub fn hunk_at(lines: &[DiffLine], at: usize) -> Option<Range<usize>> {
    let start = (0..=at).rev().find(|&i| lines.get(i).is_none_or(|l| !l.kind.is_code()))?;
    if lines.get(start)?.kind != LineKind::Hunk {
        return None;
    }
    let len = lines[start + 1..].iter().take_while(|l| l.kind.is_code()).count();
    Some(start..start + 1 + len)
}

pub fn next_hunk(lines: &[DiffLine], from: usize) -> Option<Range<usize>> {
    let start = lines.iter().skip(from).position(|l| l.kind == LineKind::Hunk)?;
    hunk_at(lines, from + start)
}

pub fn previous_hunk(lines: &[DiffLine], before: usize) -> Option<Range<usize>> {
    hunk_at(lines, lines[..before].iter().rposition(|l| l.kind == LineKind::Hunk)?)
}

pub fn keep_result(lines: &mut Vec<DiffLine>, start: usize) -> Option<Vec<DiffLine>> {
    let has = |kind| lines[start..].iter().any(|l| l.kind == kind);
    if !has(LineKind::Add) || !has(LineKind::Del) {
        return None;
    }
    let whole = lines.split_off(start);
    lines.extend(whole.iter().filter(|l| l.kind != LineKind::Del).cloned());
    Some(whole)
}

pub fn whole_hunk(shown: &[DiffLine], at: usize, whole: &[DiffLine]) -> Option<Range<usize>> {
    let header = |l: &&DiffLine| l.kind == LineKind::Hunk;
    let nth = shown[..=at].iter().filter(header).count().checked_sub(1)?;
    let start = whole.iter().enumerate().filter(|(_, l)| header(l)).nth(nth)?.0;
    hunk_at(whole, start)
}

#[derive(PartialEq, Debug)]
pub struct Place {
    pub new: bool,
    pub lines: RangeInclusive<u32>,
}

pub fn place(lines: &[DiffLine]) -> Option<Place> {
    let has = |kind| lines.iter().any(|l| l.kind == kind);
    let new = has(LineKind::Add) || !has(LineKind::Del);
    let mut numbers = lines.iter().filter_map(|l| if new { l.new } else { l.old });
    let first = numbers.next()?;
    Some(Place { new, lines: first..=numbers.next_back().unwrap_or(first) })
}

pub struct Mix {
    pub data: Vec<u8>,
    pub origin: Vec<(usize, usize)>,
}

pub fn mix(old: &[u8], new: &[u8], lines: &[DiffLine], chosen: &Range<usize>, forward: bool) -> Mix {
    let sides = [old, new].map(|data| data.split_inclusive(|&b| b == b'\n').collect::<Vec<_>>());
    let base = usize::from(!forward);
    let (mut origin, mut done) = (Vec::new(), 0);
    for (i, line) in lines.iter().enumerate() {
        let (side, number) = match line.kind {
            LineKind::Add => (1, line.new),
            LineKind::Del => (0, line.old),
            LineKind::Context => (base, if forward { line.old } else { line.new }),
            _ => continue,
        };
        let index = number.map_or(0, |n| n as usize - 1);
        if side == base {
            origin.extend((done..index).map(|n| (base, n)));
            done = index + 1;
        }
        if chosen.contains(&i) == (side != base) || line.kind == LineKind::Context {
            origin.push((side, index));
        }
    }
    origin.extend((done..sides[base].len()).map(|n| (base, n)));
    let text = |&(side, n): &(usize, usize)| sides[side][n];
    let newline: &[u8] = if origin.iter().any(|o| text(o).ends_with(b"\r\n")) { b"\r\n" } else { b"\n" };
    let mut data = Vec::with_capacity(old.len().max(new.len()));
    for (i, line) in origin.iter().map(text).enumerate() {
        data.extend_from_slice(line);
        if i + 1 < origin.len() && !line.ends_with(b"\n") {
            data.extend_from_slice(newline);
        }
    }
    Mix { data, origin }
}

pub fn carry(base: &[u8], edited: &[u8], origin: &[(usize, usize)], onto: &[u8]) -> Option<Vec<u8>> {
    let split = |data| <[u8]>::split_inclusive(data, |&b| b == b'\n').collect::<Vec<_>>();
    let (lines, onto_lines) = (split(base), split(onto));
    let (mut all, mut text, mut done) = (Vec::new(), Vec::new(), 0);
    for (line, &(side, n)) in split(edited).into_iter().zip(origin) {
        if side == 0 || lines[n] != line {
            text.extend(line);
        } else {
            all.push((done..n, std::mem::take(&mut text)));
            done = n + 1;
        }
    }
    all.push((done..lines.len(), text));
    all.retain(|(range, text)| !range.is_empty() || !text.is_empty());
    let range = |r: &Range<u32>| r.start as usize..r.end as usize;
    let others: Vec<_> = compare(base, onto).1.iter().map(|h| (range(&h.before), onto_lines[range(&h.after)].concat())).collect();
    if all.iter().any(|(a, _)| others.iter().any(|(b, _)| a.start <= b.end && b.start <= a.end)) {
        return None;
    }
    all.extend(others);
    all.sort_by_key(|(range, _)| range.start);
    let (mut out, mut done) = (Vec::new(), 0);
    for (range, text) in all {
        out.extend(lines[done..range.start].concat());
        out.extend(text);
        done = range.end;
    }
    out.extend(lines[done..].concat());
    Some(out)
}

fn compare<'a>(old: &'a [u8], new: &'a [u8]) -> (InternedInput<&'a [u8]>, Vec<Hunk>) {
    let input = InternedInput::new(byte_lines(old), byte_lines(new));
    let mut diff = Diff::compute(Algorithm::Histogram, &input);
    diff.postprocess_lines(&input);
    let hunks = diff.hunks().collect();
    (input, hunks)
}

pub fn is_binary(data: &[u8]) -> bool {
    data[..data.len().min(8000)].contains(&0)
}

pub fn lines(old: &[u8], new: &[u8], file: usize, out: &mut Vec<DiffLine>) {
    if is_binary(old) || is_binary(new) {
        out.push(DiffLine::plain(LineKind::Info, "binary file"));
        return;
    }
    let (input, hunks) = compare(old, new);
    if hunks.is_empty() {
        out.push(DiffLine::plain(LineKind::Info, "no textual changes"));
        return;
    }
    let line = |kind, old: Option<u32>, new: Option<u32>, token: &imara_diff::Token| DiffLine {
        kind,
        file,
        old: old.map(|n| n + 1),
        new: new.map(|n| n + 1),
        text: render(input.interner[*token]),
        emph: None,
        unended: !input.interner[*token].ends_with(b"\n"),
    };
    let before_len = input.before.len() as u32;
    let mut i = 0;
    while i < hunks.len() {
        let mut j = i;
        while j + 1 < hunks.len() && hunks[j + 1].before.start - hunks[j].before.end <= 2 * CONTEXT {
            j += 1;
        }
        let start_b = hunks[i].before.start.saturating_sub(CONTEXT);
        let start_a = hunks[i].after.start - (hunks[i].before.start - start_b);
        let end_b = (hunks[j].before.end + CONTEXT).min(before_len);
        let header = out.len();
        out.push(DiffLine { file, ..DiffLine::plain(LineKind::Hunk, "") });
        let (mut b, mut a) = (start_b, start_a);
        let context = |out: &mut Vec<DiffLine>, b: &mut u32, a: &mut u32, until: u32| {
            while *b < until {
                out.push(line(LineKind::Context, Some(*b), Some(*a), &input.before[*b as usize]));
                *b += 1;
                *a += 1;
            }
        };
        for hunk in &hunks[i..=j] {
            context(out, &mut b, &mut a, hunk.before.start);
            let dels = out.len();
            for k in hunk.before.clone() {
                out.push(line(LineKind::Del, Some(k), None, &input.before[k as usize]));
            }
            let adds = out.len();
            for k in hunk.after.clone() {
                out.push(line(LineKind::Add, None, Some(k), &input.after[k as usize]));
            }
            for n in 0..(adds - dels).min(out.len() - adds) {
                let (del, add) = emphasis(&out[dels + n].text, &out[adds + n].text);
                out[dels + n].emph = del;
                out[adds + n].emph = add;
            }
            b = hunk.before.end;
            a = hunk.after.end;
        }
        context(out, &mut b, &mut a, end_b);
        let range = |start: u32, len: u32| format!("{},{len}", if len == 0 { start } else { start + 1 });
        out[header].text = format!("@@ -{} +{} @@", range(start_b, end_b - start_b), range(start_a, a - start_a));
        i = j + 1;
    }
}

fn emphasis(old: &str, new: &str) -> (Option<Range<usize>>, Option<Range<usize>>) {
    let prefix = old.char_indices().zip(new.chars()).find(|((_, a), b)| a != b).map_or(old.len().min(new.len()), |((i, _), _)| i);
    let suffix = old[prefix..]
        .chars()
        .rev()
        .zip(new[prefix..].chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum::<usize>();
    let old_range = prefix..old.len() - suffix;
    let new_range = prefix..new.len() - suffix;
    let similar = old_range.len().max(new_range.len()) * 2 < old.len().max(new.len());
    if !similar {
        return (None, None);
    }
    let keep = |r: Range<usize>| (!r.is_empty()).then_some(r);
    (keep(old_range), keep(new_range))
}

fn render(line: &[u8]) -> String {
    let line = line.strip_suffix(b"\n").unwrap_or(line);
    let line = line.strip_suffix(b"\r").unwrap_or(line);
    String::from_utf8_lossy(line).into_owned()
}
