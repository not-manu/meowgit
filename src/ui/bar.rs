use crossterm::event::KeyCode;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use unicode_width::UnicodeWidthStr;

use super::input::prompt_spans;
use super::lists::track_text;
use super::{spans_width, spinner};
use crate::app::{App, Focus, Hits, View};
use crate::config::HINTS;
use crate::github::Text;
use crate::search::Search;
use crate::theme::*;

pub(super) fn draw_hints(f: &mut Frame, app: &App, area: Rect, hits: &mut Hits) {
    let track = app.branches.iter().find(|b| b.current).map_or(String::new(), |b| track_text(b.track));
    let pushing = if app.pushing.is_some() { format!(" {} pushing", spinner()) } else { String::new() };
    let right = Line::styled(format!(" {}@{}{track}{pushing} ", app.name, app.branch), Style::new().fg(TX2));
    let ((left, cursor), hints) = match (&app.error, &app.job) {
        (_, Some((job, _))) => ((vec![Span::styled(format!(" {} {job} ", spinner()), Style::new().fg(TX2))], None), Vec::new()),
        (Some(e), _) => ((vec![Span::styled(format!(" {e} "), Style::new().fg(RED))], None), Vec::new()),
        _ if app.selecting() => ((vec![Span::styled(" VIS ", Style::new().fg(BLACK).bg(PURPLE).bold()), Span::raw(" ")], None), hints(app)),
        _ => (search_spans(app), hints(app)),
    };
    draw_bar(f, area, left, &hints, right, &mut hits.keys);
    if let Some(x) = cursor.filter(|_| app.popup.is_none()) {
        f.set_cursor_position((area.x + 1 + x, area.y));
    }
}

pub(super) fn draw_bar(f: &mut Frame, area: Rect, mut left: Vec<Span>, hints: &[(&str, &str)], right: Line, keys: &mut Vec<(Rect, KeyCode)>) {
    let skip = spans_width(&left) as u16;
    left.extend(hint_spans(hints));
    let left = Line::from(left);
    let right_width = right.width() as u16;
    let [l, _, r] =
        Layout::horizontal([Constraint::Fill(1), Constraint::Length(2), Constraint::Length(right_width)]).areas(area);
    let l = Rect { x: l.x + 1, width: (left.width() as u16).min(l.width.saturating_sub(1)), ..l };
    keys.extend(hint_hits(hints, l.x + skip, l));
    f.render_widget(Paragraph::new(left).style(Style::new().bg(UI_FAINT)), l);
    f.render_widget(Paragraph::new(right).style(Style::new().bg(UI_FAINT)), r);
}

fn shown_search(app: &App) -> Option<&Search> {
    app.search.as_ref().filter(|_| app.view != View::Log || app.histories.is_empty())
}

fn search_spans(app: &App) -> (Vec<Span<'static>>, Option<u16>) {
    if app.view == View::Github {
        let Some(find) = app.github.log.as_ref().and_then(|l| l.find.as_ref()) else { return (Vec::new(), None) };
        let (mut spans, cursor) = prompt_spans(&find.input, find.typing);
        let count = match find.hits.len() {
            _ if find.typing => String::new(),
            0 => "  no matches".into(),
            1 => "  1 line".into(),
            n => format!("  {n} lines"),
        };
        spans.push(Span::styled(format!("{count}  "), Style::new().fg(TX2)));
        return (spans, cursor);
    }
    if let Some(within) = app.searching_diff() {
        let (mut spans, cursor) = prompt_spans(&within.input, within.typing);
        let count = match (app.matches.place(), app.matches.hits.len()) {
            _ if within.input.text.is_empty() => String::new(),
            (_, 0) => "  no matches".into(),
            (Some(i), n) => format!("  {} of {n}", i + 1),
            (None, 1) => "  1 match".into(),
            (None, n) => format!("  {n} matches"),
        };
        spans.push(Span::styled(format!("{count}  "), Style::new().fg(TX2)));
        return (spans, cursor);
    }
    if let Some(query) = app.query().filter(|_| app.on_results()) {
        let (mut spans, cursor) = prompt_spans(&query.input, query.typing);
        let count = match app.log.commits.len() {
            _ if query.input.text.is_empty() => String::new(),
            0 if app.walking() => format!("  {}", spinner()),
            0 => "  no matches".into(),
            1 => "  1 commit".into(),
            n => format!("  {n} commits"),
        };
        spans.push(Span::styled(format!("{count}  "), Style::new().fg(TX2)));
        return (spans, cursor);
    }
    let Some(s) = shown_search(app) else { return (Vec::new(), None) };
    let (mut spans, cursor) = prompt_spans(&s.input, s.typing);
    let status = match (s.pending(), &s.hits) {
        (true, _) => format!("  {}", spinner()),
        (_, Some(h)) if h.len() == 1 => "  1 file".into(),
        (_, Some(h)) => format!("  {} files", h.len()),
        _ => String::new(),
    };
    spans.push(Span::styled(status, Style::new().fg(TX2)));
    spans.push(Span::raw("  "));
    (spans, cursor)
}

fn hint_spans(hints: &[(&str, &str)]) -> Vec<Span<'static>> {
    hints
        .iter()
        .flat_map(|(key, action)| {
            [Span::styled(format!(" {key} "), Style::new().fg(CYAN)), Span::styled(format!("{action} "), Style::new().fg(TX))]
        })
        .collect()
}

fn hint_code(key: &str) -> Option<KeyCode> {
    match key {
        "space" => Some(KeyCode::Char(' ')),
        "enter" => Some(KeyCode::Enter),
        "esc" => Some(KeyCode::Esc),
        "tab" => Some(KeyCode::Tab),
        "n/N" => Some(KeyCode::Char('n')),
        "e/E" => Some(KeyCode::Char('e')),
        _ => {
            let mut chars = key.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) => Some(KeyCode::Char(c)),
                _ => None,
            }
        }
    }
}

fn hint_hits(hints: &[(&str, &str)], mut x: u16, bounds: Rect) -> Vec<(Rect, KeyCode)> {
    let mut hits = Vec::new();
    for (key, action) in hints {
        let width = (key.width() + action.width() + 3) as u16;
        if let Some(code) = hint_code(key)
            && x + width <= bounds.right()
        {
            hits.push((Rect { x, y: bounds.y, width, height: 1 }, code));
        }
        x += width;
    }
    hits
}

fn hints(app: &App) -> Vec<(&'static str, &'static str)> {
    match shown_search(app) {
        _ if !app.config.on(&HINTS) => Vec::new(),
        _ if app.view == View::Github => github_keys(app),
        Some(s) if s.typing => vec![("enter", "keep"), ("esc", "cancel")],
        _ if app.searching_diff().is_some_and(|w| w.typing) => vec![("enter", "keep"), ("esc", "cancel")],
        _ if app.on_results() && app.query().is_some_and(|q| q.typing) => vec![("enter", "keep"), ("esc", "cancel")],
        _ if app.selecting() => line_keys(app),
        _ if app.searching_diff().is_some() => [&[("n/N", "next match"), ("esc", "clear")][..], if app.on_hunks() { hunk_keys(app) } else { &LINE_KEYS }].concat(),
        Some(_) if app.on_hunks() => [&[("n/N", "next match")], hunk_keys(app)].concat(),
        Some(_) => vec![("n/N", "next match"), ("/", "new search"), ("esc", "clear")],
        None if app.on_hunks() => hunk_keys(app).to_vec(),
        None if app.on_lines() => LINE_KEYS.to_vec(),
        None if app.focus == Focus::Diff => DIFF_KEYS.to_vec(),
        None if app.on_results() => vec![("enter", "files"), ("n/N", "next match"), ("/", "new search"), ("esc", "show in all commits"), ("0", "diff"), ("?", "commands")],
        None if app.view == View::Status => file_keys(app),
        None => keys(app).to_vec(),
    }
}

fn file_keys(app: &App) -> Vec<(&'static str, &'static str)> {
    let whole = app.has_edits().then_some(("u", "unstage"));
    [("space", app.stage_label())].into_iter().chain(whole).chain(keys(app).iter().copied()).collect()
}

fn line_keys(app: &App) -> Vec<(&'static str, &'static str)> {
    let mut keys = vec![("y", "copy")];
    if app.picked().is_some() {
        keys.extend([("space", if app.on_staged() { "unstage lines" } else { "stage lines" }), ("x", "discard lines")]);
    }
    keys.extend([("esc", "back"), ("j/k", "extend"), ("o", "other end")]);
    keys
}

fn hunk_keys(app: &App) -> &'static [(&'static str, &'static str)] {
    match app.on_staged() {
        true => &[("space", "unstage hunk"), ("d/u", "next/previous"), ("v", "lines"), ("x", "discard"), ("/", "search"), ("j/k", "scroll"), ("ctrl-d/u", "page"), ("?", "commands"), ("q", "back")],
        false => &[("space", "stage hunk"), ("d/u", "next/previous"), ("v", "lines"), ("x", "discard"), ("/", "search"), ("j/k", "scroll"), ("ctrl-d/u", "page"), ("?", "commands"), ("q", "back")],
    }
}

fn github_keys(app: &App) -> Vec<(&'static str, &'static str)> {
    let reading = app.focus == Focus::Diff;
    let mut keys = match &app.github.log {
        _ if app.github.blocked().is_some() => return vec![("enter", "connect"), ("r", "refresh"), ("tab", "panel"), ("?", "commands"), ("q", "quit")],
        _ if app.github.len() == 0 => return vec![("r", "refresh"), ("tab", "panel"), ("?", "commands"), ("q", "quit")],
        Some(log) if log.log().is_none() => match log.text {
            Text::Failed(_) => vec![("r", "try again"), ("q", "back to jobs"), ("o", "open on github")],
            _ => vec![("q", "back to jobs"), ("o", "open on github")],
        },
        Some(log) => match &log.find {
            Some(find) if find.typing => return vec![("enter", "search"), ("esc", "cancel")],
            Some(_) => vec![("n/N", "next match"), ("/", "new search"), ("esc", "clear")],
            None => vec![("e/E", "next error"), ("/", "search"), ("q", "back to jobs"), ("o", "open on github")],
        },
        None if reading => vec![("j/k", "move"), ("enter", "log"), ("o", "open on github"), ("q", "back to runs")],
        None => vec![("enter", "jobs"), ("o", "open on github"), ("r", "refresh")],
    };
    if !reading {
        keys.push(("tab", "panel"));
    }
    keys.push(("?", "commands"));
    if !app.inside() {
        keys.push(("q", "quit"));
    }
    keys
}

const LINE_KEYS: [(&str, &str); 6] = [("v", "lines"), ("/", "search"), ("j/k", "scroll"), ("ctrl-d/u", "page"), ("?", "commands"), ("q", "back")];
const DIFF_KEYS: [(&str, &str); 4] = [("j/k", "scroll"), ("ctrl-d/u", "page"), ("?", "commands"), ("q", "back")];

fn keys(app: &App) -> &'static [(&'static str, &'static str)] {
    match (app.view, app.log.open.is_some()) {
        (View::Log, false) if !app.histories.is_empty() => &[("enter", "files"), ("/", "search"), ("o", "checks on github"), ("tab", "panel"), ("0", "diff"), ("?", "commands"), ("q", "back")],
        (View::Status, _) => &[
            ("a", "all"),
            ("c", "commit"),
            ("d", "discard"),
            ("/", "grep"),
            ("H", "history"),
            ("p", "pull"),
            ("P", "push"),
            ("tab", "panel"),
            ("0", "diff"),
            ("?", "commands"),
            ("q", "quit"),
        ],
        (View::Branches, _) => &[("space", "checkout"), ("p", "pull"), ("P", "push"), ("tab", "panel"), ("0", "diff"), ("?", "commands"), ("q", "quit")],
        (View::Log, false) => &[("enter", "files"), ("/", "search"), ("r", "reword"), ("d", "drop"), ("o", "checks on github"), ("p", "pull"), ("P", "push"), ("tab", "panel"), ("0", "diff"), ("?", "commands"), ("q", "quit")],
        (View::Log, true) if !app.histories.is_empty() => &[("H", "history"), ("tab", "panel"), ("0", "diff"), ("?", "commands"), ("q", "back")],
        (View::Log, true) => &[("H", "history"), ("tab", "panel"), ("0", "diff"), ("?", "commands"), ("q", "commits")],
        (View::Github, _) => &[],
    }
}
