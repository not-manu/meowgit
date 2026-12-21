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
        Some(s) if s.typing => vec![("enter", "keep"), ("esc", "cancel")],
        _ if app.selecting() => vec![("space", if app.on_staged() { "unstage lines" } else { "stage lines" }), ("d", "discard lines"), ("esc", "back"), ("j/k", "extend"), ("o", "other end")],
        Some(_) if app.on_hunks() => [&[("n/N", "next match")], hunk_keys(app)].concat(),
        Some(_) => vec![("n/N", "next match"), ("/", "new search"), ("esc", "clear")],
        None if app.on_hunks() => hunk_keys(app).to_vec(),
        None if app.focus == Focus::Diff => diff_keys(app.view).to_vec(),
        None => keys(app).to_vec(),
    }
}

fn hunk_keys(app: &App) -> &'static [(&'static str, &'static str)] {
    match app.on_staged() {
        true => &[("space", "unstage hunk"), ("v", "lines"), ("d", "discard"), ("j/k", "hunk"), ("ctrl-d/u", "page"), ("1", "back to list"), ("?", "commands"), ("q", "quit")],
        false => &[("space", "stage hunk"), ("v", "lines"), ("d", "discard"), ("j/k", "hunk"), ("ctrl-d/u", "page"), ("1", "back to list"), ("?", "commands"), ("q", "quit")],
    }
}

fn diff_keys(view: View) -> [(&'static str, &'static str); 5] {
    let back = match view {
        View::Status => "1",
        View::Branches => "2",
        View::Log => "3",
        View::Github => "4",
    };
    [("j/k", "scroll"), ("ctrl-d/u", "page"), (back, "back to list"), ("?", "commands"), ("q", "quit")]
}

fn keys(app: &App) -> &'static [(&'static str, &'static str)] {
    match (app.view, app.log.open.is_some()) {
        (View::Log, false) if !app.histories.is_empty() => &[("enter", "files"), ("o", "checks on github"), ("esc", "back"), ("tab", "panel"), ("0", "diff"), ("?", "commands"), ("q", "quit")],
        (View::Status, _) => &[
            ("space", "stage"),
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
        (View::Log, false) => &[("enter", "files"), ("r", "reword"), ("d", "drop"),("o", "checks on github"), ("p", "pull"), ("P", "push"), ("tab", "panel"), ("0", "diff"), ("?", "commands"), ("q", "quit")],
        (View::Log, true) if !app.histories.is_empty() => &[("esc", "back"), ("H", "history"), ("tab", "panel"), ("0", "diff"), ("?", "commands"), ("q", "quit")],
        (View::Log, true) => &[("esc", "commits"), ("H", "history"), ("tab", "panel"), ("0", "diff"), ("?", "commands"), ("q", "quit")],
        (View::Github, _) if app.github.blocked().is_some() => &[("enter", "connect"), ("r", "refresh"), ("tab", "panel"), ("?", "commands"), ("q", "quit")],
        (View::Github, _) => &[("enter", "jobs"), ("o", "open on github"), ("r", "refresh"), ("tab", "panel"), ("0", "view"), ("?", "commands"), ("q", "quit")],
    }
}
