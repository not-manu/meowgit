use std::ops::Range;

use unicode_width::UnicodeWidthStr;

use crate::ci::State;
use crate::text::{fit, prefix, wrap};

const REACH: usize = 2000;
const MAX_NESTING: usize = 4;
const MAX_INDENT: usize = 12;
const TAGS: [&str; 51] = [
    "a", "abbr", "b", "blockquote", "br", "center", "code", "dd", "del", "details", "div", "dl", "dt", "em", "font", "h1", "h2", "h3", "h4", "h5", "h6", "hr", "i", "img",
    "ins", "kbd", "li", "ol", "p", "picture", "pre", "q", "s", "samp", "small", "source", "span", "strike", "strong", "sub", "summary", "sup", "table", "tbody", "td", "th",
    "thead", "tr", "u", "ul", "video",
];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Ink {
    Text,
    Dim,
    Bold,
    Italic,
    Strike,
    Code,
    Link,
    Author,
    Open,
    Merged,
    Label,
    Added,
    Removed,
    Check(State),
}

#[derive(Clone, Default)]
pub struct Styled {
    text: String,
    runs: Vec<(usize, Ink)>,
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Fill {
    #[default]
    None,
    Head,
    Code,
}

pub struct Code {
    pub key: Option<u64>,
    pub line: usize,
    pub start: usize,
}

#[derive(Default)]
pub struct Row {
    pub spans: Vec<(String, Ink)>,
    pub fill: Fill,
    pub code: Option<Code>,
}

impl Row {
    pub fn is_blank(&self) -> bool {
        self.fill == Fill::None && self.spans.iter().all(|(text, _)| text.trim().is_empty())
    }
}

impl Styled {
    pub fn push(&mut self, text: &str, ink: Ink) {
        if self.runs.last().is_none_or(|(_, last)| *last != ink) {
            self.runs.push((self.text.len(), ink));
        }
        self.text.push_str(text);
    }

    pub fn of(text: &str, ink: Ink) -> Self {
        let mut styled = Styled::default();
        styled.push(text, ink);
        styled
    }

    fn append(&mut self, other: &Styled, plain: Ink) {
        for (text, ink) in other.slice(0..other.text.len()) {
            self.push(&text, if ink == Ink::Text { plain } else { ink });
        }
    }

    fn slice(&self, range: Range<usize>) -> Vec<(String, Ink)> {
        let ends = self.runs.iter().skip(1).map(|r| r.0).chain([self.text.len()]);
        self.runs
            .iter()
            .zip(ends)
            .map(|(&(start, ink), end)| (start.max(range.start)..end.min(range.end), ink))
            .filter(|(r, _)| r.start < r.end)
            .map(|(r, ink)| (self.text[r].to_string(), ink))
            .collect()
    }

    pub fn width(&self) -> usize {
        self.text.width()
    }

    pub fn extend(&mut self, other: &Styled) {
        self.append(other, Ink::Text);
    }

    pub fn rows(&self, first: Vec<(String, Ink)>, width: usize) -> Vec<Row> {
        let hang = first.iter().map(|(text, _)| text.width()).sum::<usize>();
        let room = width.saturating_sub(hang).max(8);
        let rows = wrap(&self.text, room).into_iter().enumerate().map(|(i, range)| {
            let range = range.start..range.start + self.text[range].trim_end().len();
            let lead = if i == 0 { first.clone() } else { vec![(" ".repeat(hang), Ink::Text)] };
            Row { spans: lead.into_iter().chain(self.slice(range)).collect(), ..Row::default() }
        });
        rows.collect()
    }
}

pub fn render(source: &str, width: usize, highlight: &mut dyn FnMut(&str, &str) -> Option<u64>) -> Vec<Row> {
    let text = without_html(source);
    let mut rows = blocks(&text.lines().collect::<Vec<_>>(), width, highlight, 0);
    while rows.last().is_some_and(Row::is_blank) {
        rows.pop();
    }
    rows
}

fn blocks(lines: &[&str], width: usize, highlight: &mut dyn FnMut(&str, &str) -> Option<u64>, depth: usize) -> Vec<Row> {
    let mut rows: Vec<Row> = Vec::new();
    let mut at = 0;
    while let Some(&line) = lines.get(at) {
        at += 1;
        let body = line.trim_start();
        let indent = (line.len() - body.len()).min(MAX_INDENT).min(width / 3);
        let body = body.trim_end();
        let blank = rows.last().is_none_or(Row::is_blank);
        let run = |from: usize, belongs: &dyn Fn(&str) -> bool| from + lines[from..].iter().take_while(|l| belongs(l.trim())).count();
        if let Some((fence, lang)) = fence(body) {
            let end = run(at, &|l| !(l.starts_with(fence) && l.trim_start_matches(&fence[..1]).is_empty()));
            rows.extend(code(&lines[at..end], line.len() - line.trim_start().len(), indent, lang, width, highlight));
            at = end + 1;
        } else if body.is_empty() || is_rule(body) {
            if !blank {
                rows.push(Row::default());
            }
        } else if let Some(alert) = body.strip_prefix("[!").and_then(|b| b.strip_suffix(']')).filter(|_| depth > 0) {
            rows.push(Row { spans: vec![(alert.to_lowercase(), Ink::Bold)], ..Row::default() });
        } else if body.starts_with('>') && depth < MAX_NESTING {
            let end = run(at, &|l| l.starts_with('>'));
            let inner: Vec<&str> = lines[at - 1..end].iter().map(|l| l.trim_start()[1..].strip_prefix(' ').unwrap_or(&l.trim_start()[1..])).collect();
            rows.extend(blocks(&inner, width.saturating_sub(2), highlight, depth + 1).into_iter().map(quoted));
            at = end;
        } else if is_table(body, lines.get(at).copied()) {
            let end = run(at, &|l| l.contains('|'));
            rows.extend(table(&lines[at - 1..end], width));
            at = end;
        } else if let Some(title) = heading(body) {
            if !blank {
                rows.push(Row::default());
            }
            let mut text = Styled::default();
            text.append(&inline(title, 0), Ink::Bold);
            if !title.is_empty() {
                rows.extend(text.rows(Vec::new(), width));
            }
        } else if !is_definition(body) {
            let (marker, rest) = item(body);
            let mut first = vec![(" ".repeat(indent), Ink::Text)];
            first.extend(marker.map(|m| (m, Ink::Dim)));
            rows.extend(inline(rest, 0).rows(first, width));
        }
    }
    rows
}

fn quoted(mut row: Row) -> Row {
    for (_, ink) in &mut row.spans {
        *ink = if *ink == Ink::Text { Ink::Dim } else { *ink };
    }
    row.spans.insert(0, ("> ".into(), Ink::Dim));
    row
}

fn fence(body: &str) -> Option<(&str, &str)> {
    let mark = body.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let rest = body.trim_start_matches(mark);
    let fence = &body[..body.len() - rest.len()];
    (fence.len() >= 3 && !rest.contains('`')).then(|| (fence, rest.split([' ', ',', '{']).find(|w| !w.is_empty()).unwrap_or("")))
}

fn is_rule(body: &str) -> bool {
    let marks = body.replace(' ', "");
    marks.len() >= 3 && ['-', '*', '_', '='].iter().any(|&m| marks.chars().all(|c| c == m))
}

fn heading(body: &str) -> Option<&str> {
    let title = body.trim_start_matches('#');
    let level = body.len() - title.len();
    ((1..=6).contains(&level) && (title.is_empty() || title.starts_with(' '))).then(|| title.trim().trim_end_matches('#').trim_end())
}

fn is_definition(body: &str) -> bool {
    body.starts_with('[') && body.split_once("]: ").is_some_and(|(name, _)| !name[1..].contains(['[', ']']))
}

fn item(body: &str) -> (Option<String>, &str) {
    let digits = body.len() - body.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let (marker, rest) = match body.as_bytes() {
        [b'-' | b'*' | b'+', b' ', ..] => ("- ".to_string(), &body[2..]),
        bytes if (1..=4).contains(&digits) && matches!(bytes.get(digits), Some(b'.' | b')')) && bytes.get(digits + 1) == Some(&b' ') => {
            (format!("{} ", &body[..=digits]), &body[digits + 2..])
        }
        _ => return (None, body),
    };
    let rest = rest.trim_start();
    match ["[ ] ", "[x] ", "[X] "].iter().find_map(|b| rest.strip_prefix(b).map(|r| (b, r))) {
        Some((checkbox, rest)) => (Some(format!("{marker}{}", checkbox.to_lowercase())), rest),
        None => (Some(marker), rest),
    }
}

fn code(lines: &[&str], strip: usize, indent: usize, lang: &str, width: usize, highlight: &mut dyn FnMut(&str, &str) -> Option<u64>) -> Vec<Row> {
    let lines: Vec<&str> = lines.iter().map(|l| &l[l.len().min(strip).min(l.len() - l.trim_start().len())..]).collect();
    let key = highlight(lang, &lines.join("\n"));
    let room = width.saturating_sub(indent + 2).max(8);
    let mut rows = Vec::new();
    for (line, text) in lines.iter().enumerate() {
        let ink = match text.chars().next() {
            Some('+') if matches!(lang, "diff" | "patch") => Ink::Added,
            Some('-') if matches!(lang, "diff" | "patch") => Ink::Removed,
            _ => Ink::Text,
        };
        let mut start = 0;
        loop {
            let first = text[start..].chars().next().map_or(0, char::len_utf8);
            let end = start + prefix(&text[start..], room).max(first);
            let spans = vec![(" ".repeat(indent + 1), Ink::Text), (text[start..end].to_string(), ink)];
            rows.push(Row { spans, fill: Fill::Code, code: Some(Code { key, line, start }) });
            start = end;
            if start >= text.len() {
                break;
            }
        }
    }
    rows
}

fn is_separator(line: &str) -> bool {
    line.contains('-') && line.contains('|') && line.chars().all(|c| matches!(c, '|' | '-' | ':' | ' '))
}

fn is_table(body: &str, next: Option<&str>) -> bool {
    body.contains('|') && (next.is_some_and(|l| is_separator(l.trim())) || (body.starts_with('|') && body.len() > 1 && body.ends_with('|')))
}

fn cells(line: &str) -> Vec<Styled> {
    let line = line.trim();
    let line = line.strip_prefix('|').unwrap_or(line);
    let line = line.strip_suffix('|').unwrap_or(line).replace("\\|", "\u{1}");
    line.split('|').map(|cell| inline(&cell.trim().replace('\u{1}', "|"), 0)).collect()
}

fn table(lines: &[&str], width: usize) -> Vec<Row> {
    let headed = lines.get(1).is_some_and(|l| is_separator(l.trim()));
    let grid: Vec<Vec<Styled>> = lines.iter().filter(|l| !is_separator(l.trim())).map(|l| cells(l)).collect();
    let columns = grid.iter().map(Vec::len).max().unwrap_or(0);
    let widths: Vec<usize> = (0..columns).map(|c| grid.iter().filter_map(|row| row.get(c)).map(|cell| cell.text.width()).max().unwrap_or(0)).collect();
    let aligned = widths.iter().sum::<usize>() + 2 * columns.saturating_sub(1) <= width;
    let mut rows = Vec::new();
    for (i, cells) in grid.iter().enumerate() {
        let mut line = Styled::default();
        for (c, cell) in cells.iter().enumerate().filter(|(_, cell)| aligned || !cell.text.is_empty()) {
            if !line.text.is_empty() || (aligned && c > 0) {
                line.push("  ", Ink::Text);
            }
            line.append(cell, if headed && i == 0 { Ink::Bold } else { Ink::Text });
            if aligned && c + 1 < cells.len() {
                line.push(&fit("", widths[c] - cell.text.width()), Ink::Text);
            }
        }
        if aligned || !line.text.is_empty() {
            rows.extend(if aligned { vec![Row { spans: line.slice(0..line.text.len()), ..Row::default() }] } else { line.rows(Vec::new(), width) });
        }
    }
    rows
}

fn entity(text: &str) -> Option<(char, usize)> {
    let end = text.bytes().take(10).position(|b| b == b';')?;
    let name = &text[1..end];
    let number = name.strip_prefix('#').and_then(|n| n.strip_prefix(['x', 'X']).map_or_else(|| n.parse().ok(), |hex| u32::from_str_radix(hex, 16).ok()));
    let ch = match (name, number) {
        (_, Some(n)) => char::from_u32(n).filter(|c| !c.is_control())?,
        ("amp", _) => '&',
        ("lt", _) => '<',
        ("gt", _) => '>',
        ("quot", _) => '"',
        ("apos", _) => '\'',
        ("nbsp", _) => ' ',
        ("hellip", _) => '…',
        ("mdash", _) => '—',
        ("ndash", _) => '–',
        ("rarr", _) => '→',
        _ => return None,
    };
    Some((ch, end + 1))
}

fn near(text: &str) -> &str {
    let mut end = text.len().min(REACH);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

fn closing(text: &str, open: char, close: char) -> Option<usize> {
    let mut depth = 0;
    for (i, ch) in near(text).char_indices() {
        if ch == open {
            depth += 1;
        } else if ch == close {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

fn link(text: &str) -> Option<(&str, usize)> {
    let end = closing(text, '[', ']')?;
    let rest = &text[end + 1..];
    let after = match rest.as_bytes().first() {
        Some(b'(') => closing(rest, '(', ')')?,
        Some(b'[') => closing(rest, '[', ']')?,
        _ => return None,
    };
    Some((&text[1..end], end + 1 + after + 1))
}

fn url(text: &str) -> Option<usize> {
    if !text.starts_with("https://") && !text.starts_with("http://") {
        return None;
    }
    let text = near(text);
    let end = text.find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '`' | '|')).unwrap_or(text.len());
    let mut link = text[..end].trim_end_matches(['.', ',', ';', ':', '!', '?', '\'', '*', '_', ']']);
    while link.ends_with(')') && link.matches(')').count() > link.matches('(').count() {
        link = &link[..link.len() - 1];
    }
    Some(link.len())
}

fn emphasis(text: &str, before: Option<char>) -> Option<(&str, &'static str, Ink)> {
    let (mark, ink) = [("***", Ink::Bold), ("**", Ink::Bold), ("__", Ink::Bold), ("~~", Ink::Strike), ("*", Ink::Italic), ("_", Ink::Italic)].into_iter().find(|(m, _)| text.starts_with(m))?;
    let word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    let inner = near(&text[mark.len()..]);
    let under = mark.starts_with('_');
    if inner.starts_with(char::is_whitespace) || (under && word(before)) {
        return None;
    }
    let ends = |&(i, _): &(usize, &str)| {
        let after = inner[i + mark.len()..].chars().next();
        i > 0 && !inner[..i].ends_with(char::is_whitespace) && !(under && word(after)) && (mark.len() > 1 || after != mark.chars().next())
    };
    let end = inner.match_indices(mark).take(32).find(ends)?.0;
    Some((&inner[..end], mark, ink))
}

fn inline(text: &str, depth: usize) -> Styled {
    let mut out = Styled::default();
    let mut at = 0;
    while let Some(ch) = text[at..].chars().next() {
        let rest = &text[at..];
        let before = text[..at].chars().next_back();
        at += match ch {
            '\\' if rest[1..].starts_with(|c: char| c.is_ascii_punctuation()) => {
                out.push(&rest[1..2], Ink::Text);
                2
            }
            '`' => {
                let ticks = &rest[..rest.len() - rest.trim_start_matches('`').len()];
                let inner = near(&rest[ticks.len()..]);
                let end = inner.match_indices(ticks).map(|(i, _)| i).find(|i| !inner[i + ticks.len()..].starts_with('`') && !inner[..*i].ends_with('`'));
                out.push(end.map_or(ticks, |end| inner[..end].trim()), if end.is_some() { Ink::Code } else { Ink::Text });
                end.map_or(ticks.len(), |end| 2 * ticks.len() + end)
            }
            '!' if rest[1..].starts_with('[') && link(&rest[1..]).is_some() => {
                let (alt, len) = link(&rest[1..]).unwrap_or_default();
                out.push(&if alt.is_empty() { "image".to_string() } else { format!("image: {alt}") }, Ink::Dim);
                1 + len
            }
            '[' if depth < MAX_NESTING && link(rest).is_some() => {
                let (label, len) = link(rest).unwrap_or_default();
                out.append(&inline(label, depth + 1), Ink::Link);
                len
            }
            '<' if url(&rest[1..]).is_some_and(|len| rest[1 + len..].starts_with('>')) => {
                let len = url(&rest[1..]).unwrap_or(0);
                out.push(&rest[1..1 + len], Ink::Link);
                len + 2
            }
            'h' if url(rest).is_some() && !before.is_some_and(char::is_alphanumeric) => {
                let len = url(rest).unwrap_or(0);
                out.push(&rest[..len], Ink::Link);
                len
            }
            '&' if entity(rest).is_some() => {
                let (decoded, len) = entity(rest).unwrap_or((' ', 1));
                out.push(decoded.encode_utf8(&mut [0; 4]), Ink::Text);
                len
            }
            '*' | '_' | '~' if depth < MAX_NESTING => match emphasis(rest, before) {
                Some((inner, mark, ink)) => {
                    out.append(&inline(inner, depth + 1), ink);
                    inner.len() + 2 * mark.len()
                }
                None => {
                    let marks = rest.len() - rest.trim_start_matches(ch).len();
                    out.push(&rest[..marks], Ink::Text);
                    marks
                }
            },
            _ => {
                out.push(&rest[..ch.len_utf8()], Ink::Text);
                ch.len_utf8()
            }
        };
    }
    out
}

fn attribute<'a>(tag: &'a str, name: &str) -> &'a str {
    let Some((_, rest)) = tag.split_once(&format!("{name}=")) else { return "" };
    let quote = rest.chars().next().filter(|c| matches!(c, '"' | '\''));
    match quote {
        Some(q) => rest[1..].split(q).next().unwrap_or(""),
        None => rest.split([' ', '>']).next().unwrap_or(""),
    }
}

fn without_html(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    let mut links: Vec<String> = Vec::new();
    let (mut hidden, mut pre, mut coded) = (false, false, false);
    let mut open: Option<String> = None;
    for line in source.lines() {
        let body = line.trim_start_matches([' ', '>']);
        if let Some(mark) = open.as_ref() {
            if body.starts_with(mark.as_str()) && body.trim_end().trim_start_matches(&mark[..1]).is_empty() {
                open = None;
            }
            out.push_str(line);
            out.push('\n');
            continue;
        }
        if !hidden && let Some((mark, _)) = fence(body) {
            open = Some(mark.to_string());
            out.push_str(line);
            out.push('\n');
            continue;
        }
        let was_hidden = hidden;
        let before = out.len();
        let mut at = 0;
        while let Some(ch) = line[at..].chars().next() {
            let rest = &line[at..];
            if hidden {
                let end = rest.find("-->").map(|i| i + 3);
                hidden = end.is_none();
                at += end.unwrap_or(rest.len());
                continue;
            }
            if rest.starts_with("<!--") {
                hidden = true;
                at += 4;
                continue;
            }
            if ch == '`' && !pre && !coded {
                let ticks = &rest[..rest.len() - rest.trim_start_matches('`').len()];
                let len = near(&rest[ticks.len()..]).find(ticks).map_or(ticks.len(), |end| end + 2 * ticks.len());
                out.push_str(&rest[..len]);
                at += len;
                continue;
            }
            if (pre || coded) && let Some((decoded, len)) = entity(rest).filter(|_| ch == '&') {
                out.push(decoded);
                at += len;
                continue;
            }
            let tag = near(rest).find('>').filter(|_| ch == '<').map(|end| &rest[1..end]);
            let name = tag.map(|t| t.trim_start_matches('/').split([' ', '/']).next().unwrap_or("").to_ascii_lowercase()).filter(|n| TAGS.contains(&n.as_str()));
            let (Some(tag), Some(name)) = (tag, name) else {
                out.push(ch);
                at += ch.len_utf8();
                continue;
            };
            at += tag.len() + 2;
            let close = tag.starts_with('/');
            match (name.as_str(), close) {
                ("pre", _) => {
                    pre = !close;
                    out.push_str("\n```\n");
                }
                _ if pre => {}
                ("a", false) => {
                    links.push(attribute(tag, "href").to_string());
                    out.push('[');
                }
                ("a", true) => out.push_str(&links.pop().map_or(String::new(), |href| format!("]({href})"))),
                ("img", _) => out.push_str(&format!("![{}]()", attribute(tag, "alt"))),
                ("code" | "kbd" | "samp", _) => {
                    coded = !close;
                    out.push('`');
                }
                ("b" | "strong", _) => out.push_str("**"),
                ("i" | "em", _) => out.push('*'),
                ("del" | "s" | "strike", _) => out.push_str("~~"),
                ("br", _) => out.push('\n'),
                ("h1" | "h2" | "h3" | "h4" | "h5" | "h6", false) => out.push_str("\n### "),
                ("summary", false) => out.push_str("\n\n#### "),
                ("li" | "dt" | "tr", false) => {
                    if !out.is_empty() && !out.ends_with('\n') {
                        out.push('\n');
                    }
                    out.push_str(if name == "tr" { "|" } else { "- " });
                }
                ("td" | "th", true) => out.push_str(" |"),
                ("p" | "table" | "ul" | "ol" | "blockquote" | "details" | "hr" | "summary" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6", _) => out.push_str("\n\n"),
                _ => {}
            }
        }
        if out.len() > before || !(hidden || was_hidden) {
            out.push('\n');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn show(source: &str, width: usize) -> Vec<String> {
        render(source, width, &mut |_, _| None).iter().map(|r| r.spans.iter().map(|(text, _)| text.as_str()).collect::<String>().trim_end().to_string()).collect()
    }

    fn inks(source: &str) -> Vec<(String, Ink)> {
        let styled = inline(source, 0);
        styled.slice(0..styled.text.len())
    }

    #[test]
    fn blocks_become_plain_rows() {
        let source = "# Title #\ntext right below\n\n\n\n- one two three\n  - nested\n1. first\n- [X] done\n---\n> quoted *text*\n> > deeper\n";
        let expected = ["Title", "text right", "below", "", "- one two", "  three", "  - nested", "1. first", "- [x] done", "", "> quoted text", "> > deeper"];
        assert_eq!(show(source, 13), expected);
        let diff = render("```diff\n-old\n+new\n same\n```", 30, &mut |_, _| None);
        assert_eq!(diff.iter().map(|row| row.spans[1].1).collect::<Vec<_>>(), [Ink::Removed, Ink::Added, Ink::Text]);
        assert_eq!(show("> [!NOTE]\n> Careful.", 30), ["> note", "> Careful."]);
    }

    #[test]
    fn template_comments_are_hidden_but_not_in_code() {
        let source = "<!-- please\nfill this in -->\nhello <!-- x -->there\n\n```html\n<!-- kept -->\n```\n`<!-- kept too -->`";
        assert_eq!(show(source, 40), ["hello there", "", " <!-- kept -->", "<!-- kept too -->"]);
        assert_eq!(show("<!-- only a comment -->\n\n<!--\n-->", 40), Vec::<String>::new());
    }

    #[test]
    fn html_reads_like_markdown() {
        let source = "<details>\n<summary>Notes</summary>\n<p><em>From <a href=\"https://x.y\">the log</a></em></p>\n<ul>\n<li>Fix <code>a&lt;b&gt;</code></li>\n</ul>\n</details>\nVec<String> stays, 1 < 2 &amp; 3 > 2<br>next";
        assert_eq!(show("<ul>\n<li>a</li>\n<li>b</li>\n</ul>", 60), ["- a", "- b"]);
        assert_eq!(show(source, 60), ["Notes", "", "From the log", "", "- Fix a<b>", "", "Vec<String> stays, 1 < 2 & 3 > 2", "next"]);
    }

    #[test]
    fn inline_marks() {
        let text = |t: &str| (t.to_string(), Ink::Text);
        assert_eq!(inks("a **b** `c*d` [e](http://f)"), [text("a "), ("b".into(), Ink::Bold), text(" "), ("c*d".into(), Ink::Code), text(" "), ("e".into(), Ink::Link)]);
        assert_eq!(inks("snake_case_name 2 * 3 * 4 \\*x\\* **open"), [text("snake_case_name 2 * 3 * 4 *x* **open")]);
        assert_eq!(inks("(see https://a.b/c_d_e)."), [text("(see "), ("https://a.b/c_d_e".into(), Ink::Link), text(").")]);
        assert_eq!(inks("[![badge](x)](y) ![](z)"), [("image: badge".into(), Ink::Dim), text(" "), ("image".into(), Ink::Dim)]);
        assert_eq!(inks("[#1](x): [plain] text"), [("#1".into(), Ink::Link), text(": [plain] text")]);
    }

    #[test]
    fn tables_line_up_or_wrap() {
        let source = "| name | 語 |\n|---|---|\n| a | `b|\n| longer | c |";
        assert_eq!(show(source, 30), ["name    語", "a       `b", "longer  c"]);
        assert_eq!(show("| aaaa bbbb | cccc |\n|-|-|", 9), ["aaaa bbbb", "cccc"]);
    }

    #[test]
    fn code_is_split_not_reflowed() {
        let mut asked = Vec::new();
        let rows = render("  ```rust title\n  let x = 1;\n\n  ```\nafter", 9, &mut |lang, src| {
            asked.push((lang.to_string(), src.to_string()));
            Some(7)
        });
        let code: Vec<_> = rows.iter().filter_map(|r| r.code.as_ref().map(|c| (c.key, c.line, c.start))).collect();
        assert_eq!(asked, [("rust".to_string(), "let x = 1;\n".to_string())]);
        assert_eq!(code, [(Some(7), 0, 0), (Some(7), 0, 8), (Some(7), 1, 0)]);
        assert_eq!(rows.len(), 4);
    }

    #[test]
    fn hostile_text_neither_panics_nor_takes_forever() {
        let start = std::time::Instant::now();
        for piece in ["*", "[", "`", "_a", "<", "![", "~~", "> ", "|", "&", "\\", "👩‍👩‍👧", "<a href='", "**é", "``` ", "<!--"] {
            for width in [0, 1, 20, 200] {
                render(&piece.repeat(3_000), width, &mut |_, _| None);
            }
            render(&format!("{piece}\n").repeat(500), 40, &mut |_, _| None);
        }
        assert!(start.elapsed().as_secs() < 30, "{:?}", start.elapsed());
    }
}
