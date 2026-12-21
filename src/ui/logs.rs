use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use unicode_width::UnicodeWidthChar;

use super::draw_rows;
use super::github::{draw_note, state_glyph};
use crate::app::App;
use crate::ci;
use crate::gh::Trouble;
use crate::github::{LogView, Text};
use crate::logs::{self, Kind, Log, pieces, plain};
use crate::theme::*;

type Cell = (char, Style);

pub(super) fn title(view: &LogView, scroll: usize) -> String {
    let Some(log) = view.log() else { return view.name.clone() };
    let step = log.step_at(scroll).and_then(|s| view.steps.get(s)).map_or(String::new(), |s| format!("  ·  {}", s.name));
    let place = |all: Vec<usize>, what: &str| view.mark.and_then(|m| all.iter().position(|&i| i == m)).map(|i| format!("{what} {} of {}  ·  ", i + 1, all.len()));
    let found = view.find.as_ref().and_then(|f| place(f.hits.clone(), "match"));
    let place = found.or_else(|| place(log.errors().collect(), "error")).unwrap_or_default();
    format!("{place}{}{step}", view.name)
}

pub(super) fn draw(f: &mut Frame, app: &App, view: &LogView, area: Rect) {
    let log = match &view.text {
        Text::Ready(log) if log.lines.is_empty() => return draw_note(f, "this log is empty", "", area),
        Text::Ready(log) => log,
        Text::Reading(0) => return draw_note(f, "loading the log", "", area),
        Text::Reading(lines) => return draw_note(f, "loading the log", &format!("{lines} lines so far"), area),
        Text::Failed(Trouble::NoAccess(why)) if why.contains("404") => return draw_note(f, "this log is gone", "github deletes logs after a while", area),
        Text::Failed(Trouble::Failed(why)) if why.contains("410") => return draw_note(f, "this log is gone", "github deletes logs after a while", area),
        Text::Failed(trouble) => return draw_note(f, "couldn't load the log", trouble.why(), area),
    };
    let room = room(log, area.width);
    let digits = (area.width as usize).saturating_sub(room + 1);
    let term = view.find.as_ref().filter(|f| !f.typing).map_or("", |f| f.input.text.as_str());
    let mut lines: Vec<Line> = Vec::new();
    for (i, line) in log.lines.iter().enumerate().skip(app.scroll) {
        if lines.len() >= area.height as usize {
            break;
        }
        let marked = view.mark == Some(i);
        match line.kind {
            Kind::Step => {
                let step = &view.steps.get(line.number as usize);
                let mut spans = vec![Span::raw("  ")];
                spans.extend(step.map(|s| state_glyph(s.state)));
                spans.push(Span::styled(format!(" {}", line.text), Style::new().fg(TX).bold()));
                spans.extend(step.map(|s| Span::styled(format!("  {}", ci::duration(s.started, s.completed)), Style::new().fg(TX2))));
                lines.push(Line::from(spans).style(Style::new().bg(if marked { UI } else { UI_FAINT })));
            }
            Kind::Gap => {
                let note = format!("{}{} lines left out, o shows the whole log on github", " ".repeat(digits + 1), line.number);
                lines.push(Line::styled(note, Style::new().fg(TX2)));
            }
            _ => {
                let bg = match (line.kind.is_error(), marked) {
                    (true, true) => DEL_WORD_BG,
                    (true, false) => DEL_BG,
                    (false, true) => UI,
                    _ => PANEL,
                };
                for (n, row) in rows(&cells(line, term), room).into_iter().enumerate() {
                    let number = if n == 0 { line.number.to_string() } else { String::new() };
                    let mut spans = vec![Span::styled(format!("{number:>digits$} "), Style::new().fg(TX2))];
                    spans.extend(spans_of(row.iter().copied()));
                    lines.push(Line::from(spans).style(Style::new().bg(bg)));
                }
            }
        }
    }
    draw_rows(f, lines, area);
}

pub fn room(log: &Log, width: u16) -> usize {
    let digits = log.lines.iter().filter(|l| l.kind != Kind::Gap).map(|l| l.number).max().unwrap_or(0).to_string().len().max(4);
    (width as usize).saturating_sub(digits + 1).max(1)
}

pub fn height(line: &logs::Line, room: usize) -> usize {
    if matches!(line.kind, Kind::Step | Kind::Gap) { 1 } else { rows(&cells(line, ""), room).len() }
}

fn rows(cells: &[Cell], room: usize) -> Vec<&[Cell]> {
    let mut rows = Vec::new();
    let (mut start, mut used) = (0, 0);
    for (i, (ch, _)) in cells.iter().enumerate() {
        let width = ch.width().unwrap_or(0);
        if used + width > room && i > start {
            rows.push(&cells[start..i]);
            (start, used) = (i, 0);
        }
        used += width;
    }
    rows.push(&cells[start..]);
    rows
}

pub(super) fn spans_of(cells: impl Iterator<Item = Cell>) -> Vec<Span<'static>> {
    let mut spans: Vec<Span<'static>> = Vec::new();
    for (ch, style) in cells {
        match spans.last_mut() {
            Some(last) if last.style == style => last.content.to_mut().push(ch),
            _ => spans.push(Span::styled(ch.to_string(), style)),
        }
    }
    spans
}

fn cells(line: &logs::Line, term: &str) -> Vec<Cell> {
    let fg = |color| Style::new().fg(color);
    let (label, base) = match line.kind {
        Kind::Error if plain(&line.text).trim_start().to_ascii_lowercase().starts_with("error") => (("", TX), fg(TX)),
        Kind::Error => (("error: ", RED), fg(TX)),
        Kind::Warning => (("warning: ", YELLOW), fg(TX)),
        Kind::Notice => (("notice: ", BLUE), fg(TX)),
        Kind::Command => (("$ ", TX2), fg(CYAN)),
        Kind::Group | Kind::Section => (("", TX), fg(TX).bold()),
        Kind::Debug => (("", TX), fg(TX2)),
        _ => (("", TX), fg(TX)),
    };
    let mut cells: Vec<Cell> = Vec::with_capacity(line.text.len());
    let mut style = base;
    for (codes, text) in pieces(&line.text) {
        style = codes.map_or(style, |codes| paint(style, base, codes));
        cells.extend(text.chars().map(|ch| (ch, style)));
    }
    if !term.is_empty() {
        let text = plain(&line.text);
        let found = crate::search::find(&text, term);
        for (cell, (at, _)) in cells.iter_mut().zip(text.char_indices()).filter(|(_, (at, _))| found.iter().any(|r| r.contains(at))) {
            debug_assert!(at < text.len());
            cell.1 = cell.1.fg(BLACK).bg(YELLOW);
        }
    }
    let indent = cells.iter().take_while(|(ch, _)| *ch == ' ').count();
    cells.splice(indent..indent, label.0.chars().map(|ch| (ch, fg(label.1).bold())));
    cells
}

fn basic(n: u8) -> Color {
    match n % 8 {
        0 => TX3,
        1 => RED,
        2 => GREEN,
        3 => YELLOW,
        4 => BLUE,
        5 => MAGENTA,
        6 => CYAN,
        _ => TX,
    }
}

fn paint(style: Style, base: Style, codes: &str) -> Style {
    let mut style = style;
    let mut codes = codes.split([';', ':']).map(|c| c.parse::<u8>().unwrap_or(0));
    while let Some(code) = codes.next() {
        style = match code {
            0 => base,
            1 => style.add_modifier(Modifier::BOLD),
            2 => style.fg(TX2),
            3 => style.add_modifier(Modifier::ITALIC),
            4 => style.add_modifier(Modifier::UNDERLINED),
            7 => style.add_modifier(Modifier::REVERSED),
            9 => style.add_modifier(Modifier::CROSSED_OUT),
            22 => style.remove_modifier(Modifier::BOLD),
            23 => style.remove_modifier(Modifier::ITALIC),
            24 => style.remove_modifier(Modifier::UNDERLINED),
            27 => style.remove_modifier(Modifier::REVERSED),
            29 => style.remove_modifier(Modifier::CROSSED_OUT),
            30 | 90 => style.fg(TX2),
            31..=37 => style.fg(basic(code - 30)),
            91..=97 => style.fg(basic(code - 90)),
            39 => Style { fg: base.fg, ..style },
            49 => Style { bg: None, ..style },
            40..=47 => style.bg(basic(code - 40)),
            100..=107 => style.bg(basic(code - 100)),
            38 | 48 => {
                let color = match codes.next() {
                    Some(5) => codes.next().map(|n| if n < 16 { basic(n) } else { Color::Indexed(n) }),
                    Some(2) => codes.next().zip(codes.next()).zip(codes.next()).map(|((r, g), b)| Color::Rgb(r, g, b)),
                    _ => None,
                };
                match color {
                    Some(color) if code == 38 => style.fg(color),
                    Some(color) => style.bg(color),
                    None => style,
                }
            }
            _ => style,
        };
    }
    style
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(kind: Kind, text: &str) -> logs::Line {
        logs::Line { kind, number: 1, text: text.into() }
    }

    fn text(cells: &[Cell]) -> String {
        cells.iter().map(|(ch, _)| ch).collect()
    }

    #[test]
    fn colours_come_from_the_theme() {
        let line = line(Kind::Plain, "a\x1b[1;31mb\x1b[39mc\x1b[0md\x1b[38;5;245me\x1b[38;2;1;2;3mf\x1b[48;5mg");
        let styles: Vec<Style> = cells(&line, "").into_iter().map(|(_, s)| s).collect();
        let tx = Style::new().fg(TX);
        assert_eq!(styles, [tx, Style::new().fg(RED).bold(), tx.bold(), tx, tx.fg(Color::Indexed(245)), tx.fg(Color::Rgb(1, 2, 3)), tx.fg(Color::Rgb(1, 2, 3))]);
    }

    #[test]
    fn markers_become_words_after_the_indent() {
        assert_eq!(text(&cells(&line(Kind::Error, "it broke"), "")), "error: it broke");
        assert_eq!(text(&cells(&line(Kind::Error, "Error: it broke"), "")), "Error: it broke");
        assert_eq!(text(&cells(&line(Kind::Warning, "  careful"), "")), "  warning: careful");
        assert_eq!(text(&cells(&line(Kind::Command, "git version"), "")), "$ git version");
    }

    #[test]
    fn long_lines_wrap_and_matches_light_up() {
        let line = line(Kind::Plain, "\x1b[32m日本語\x1b[0m abc ABC");
        let cells = cells(&line, "abc");
        let lit: String = cells.iter().filter(|(_, s)| s.bg == Some(YELLOW)).map(|(ch, _)| ch).collect();
        assert_eq!(lit, "abcABC");
        assert_eq!(rows(&cells, 5).into_iter().map(text).collect::<Vec<_>>(), ["日本", "語 ab", "c ABC"]);
        assert_eq!((height(&line, 5), height(&line, 100), rows(&[], 5).len()), (3, 1, 1));
    }
}
