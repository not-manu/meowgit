use std::ops::Range;

use imara_diff::{Algorithm, Diff, InternedInput, sources::byte_lines};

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

#[derive(Clone)]
pub struct DiffLine {
    pub kind: LineKind,
    pub file: usize,
    pub old: Option<u32>,
    pub new: Option<u32>,
    pub text: String,
    pub emph: Option<Range<usize>>,
}

impl DiffLine {
    pub fn plain(kind: LineKind, text: impl Into<String>) -> Self {
        Self { kind, file: 0, old: None, new: None, text: text.into(), emph: None }
    }

    pub fn source_line(&self) -> Option<(bool, usize)> {
        match (self.new, self.old) {
            (Some(n), _) => Some((true, n as usize - 1)),
            (None, Some(o)) => Some((false, o as usize - 1)),
            _ => None,
        }
    }
}

pub fn is_binary(data: &[u8]) -> bool {
    data[..data.len().min(8000)].contains(&0)
}

pub fn lines(old: &[u8], new: &[u8], file: usize, out: &mut Vec<DiffLine>) {
    if is_binary(old) || is_binary(new) {
        out.push(DiffLine::plain(LineKind::Info, "binary file"));
        return;
    }
    let input = InternedInput::new(byte_lines(old), byte_lines(new));
    let mut diff = Diff::compute(Algorithm::Histogram, &input);
    diff.postprocess_lines(&input);
    let hunks: Vec<_> = diff.hunks().collect();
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
        out.push(DiffLine::plain(LineKind::Hunk, ""));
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
