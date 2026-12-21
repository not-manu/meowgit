use crossterm::event::KeyCode;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use super::cats::{github_cat, sad_cat};
use super::{button, millis, pulse, spans_width};
use crate::app::{App, Hits};
use crate::ci::{self, State};
use crate::format::ago;
use crate::gh::Trouble;
use crate::github::{Github, Tab};
use crate::palette::Do;
use crate::theme::*;

pub(super) fn tab_spans(app: &App, x: u16, y: u16, hits: &mut Hits) -> Vec<Span<'static>> {
    let mut spans: Vec<Span> = Vec::new();
    for tab in Tab::ALL {
        let style = if tab == app.github.tab { Style::new().fg(TAB).bg(UI) } else { Style::new().fg(TX2) };
        let span = Span::styled(format!(" {} ", tab.name()), style);
        hits.spots.push((Rect { x: x + spans_width(&spans) as u16, y, width: span.width() as u16, height: 1 }, Do::Tab(tab)));
        spans.push(span);
    }
    spans
}

pub(super) fn draw_list(f: &mut Frame, app: &App, cursor: Color, area: Rect, top: usize) {
    if app.github.len() == 0 {
        let note = Line::styled(format!("  {}", list_note(&app.github)), Style::new().fg(TX2));
        return f.render_widget(Paragraph::new(note), area);
    }
    match app.github.tab {
        Tab::Actions => draw_runs(f, app, cursor, area, top),
    }
}

pub(super) fn draw_view(f: &mut Frame, app: &App, area: Rect, hits: &mut Hits) {
    if let Some(trouble) = app.github.blocked() {
        return draw_connect(f, trouble, area, hits);
    }
    match app.github.tab {
        Tab::Actions => draw_run(f, app, area),
    }
}

fn list_note(github: &Github) -> &'static str {
    match (github.trouble(), github.tab) {
        (Some(Trouble::Missing), _) => "github cli not installed",
        (Some(Trouble::LoggedOut), _) => "github cli not logged in",
        (Some(Trouble::Failed(_)), Tab::Actions) => "couldn't load runs",
        (None, Tab::Actions) if github.ci.loaded => "no runs yet",
        (None, Tab::Actions) => "loading runs",
    }
}

fn draw_connect(f: &mut Frame, trouble: &Trouble, area: Rect, hits: &mut Hits) {
    let wide = area.width >= 32;
    let (problem, label) = match (trouble, wide) {
        (Trouble::LoggedOut, true) => ("the github cli is not logged in", " log in to github "),
        (Trouble::LoggedOut, false) => ("logged out", " log in "),
        (_, true) => ("the github cli is not installed", " get it at cli.github.com "),
        (_, false) => ("no gh cli", " get it "),
    };
    let (mark, cat) = (github_cat(), sad_cat(millis()));
    let height = area.height as usize;
    let mark = if wide && height >= mark.len() + 4 { mark } else { Vec::new() };
    let above = if mark.is_empty() { 0 } else { mark.len() + 1 };
    let cat = if wide && height >= above + 3 + 2 + cat.len() { cat } else { Vec::new() };
    let below = if cat.is_empty() { 0 } else { cat.len() + 2 };
    let mut y = area.y + height.saturating_sub(above + 3 + below) as u16 / 2;
    let mut block = |lines: Vec<Line<'static>>, gap: u16| {
        let width = lines.iter().map(Line::width).max().unwrap_or(0) as u16;
        let spot = Rect { x: area.x + area.width.saturating_sub(width) / 2, y, width, height: lines.len() as u16 }.intersection(area);
        y += if lines.is_empty() { 0 } else { lines.len() as u16 + gap };
        f.render_widget(Paragraph::new(lines), spot);
        spot
    };
    block(mark, 1);
    block(vec![Line::styled(problem, Style::new().fg(TX))], 1);
    let spot = block(vec![Line::styled(label, button())], 2);
    block(cat, 0);
    hits.keys.push((spot, KeyCode::Enter));
}

fn draw_note(f: &mut Frame, note: &str, detail: &str, area: Rect) {
    let lines = [note, detail].map(|text| Line::styled(text.to_string(), Style::new().fg(TX2)));
    let y = area.y + area.height.saturating_sub(2) / 2;
    f.render_widget(Paragraph::new(lines.to_vec()).centered(), Rect { y, height: 2, ..area }.intersection(area));
}

fn draw_run(f: &mut Frame, app: &App, area: Rect) {
    let Some(run) = app.github.run.as_ref().filter(|_| !app.github.ci.runs.is_empty()) else {
        let detail = if let Some(Trouble::Failed(why)) = app.github.trouble() { why } else { "" };
        return draw_note(f, list_note(&app.github), detail, area);
    };
    let title = [Line::styled(format!("  {}", run.title), Style::new().fg(TX).add_modifier(Modifier::BOLD)), Line::default()];
    let rows = run.rows.iter().map(|row| match row {
        Some(r) => check_line(r.depth, r.step.state, [r.step.started, r.step.completed], &r.step.name, &r.extra),
        None => Line::default(),
    });
    let lines: Vec<Line> = title.into_iter().chain(rows).skip(app.scroll).take(area.height as usize).collect();
    f.render_widget(Paragraph::new(lines), area);
}

pub(super) fn check_line<'a>(depth: usize, state: State, [started, completed]: [i64; 2], name: &'a str, extra: &'a str) -> Line<'a> {
    let fg = match (depth, state) {
        (_, State::Skipped | State::Cancelled) => TX3,
        (2, State::Failure) => RED,
        (2, _) => TX2,
        _ => TX,
    };
    let style = Style::new().fg(fg).add_modifier(if depth == 0 { Modifier::BOLD } else { Modifier::empty() });
    let took = ci::duration(started, completed);
    Line::from(vec![
        Span::raw(" ".repeat(2 + depth * 4)),
        state_glyph(state),
        Span::raw(" "),
        Span::styled(name, style),
        Span::styled(format!("  {took:>6}"), Style::new().fg(TX2)),
        Span::styled(if extra.is_empty() { String::new() } else { format!("  {extra}") }, Style::new().fg(TX2)),
    ])
}

fn draw_runs(f: &mut Frame, app: &App, cursor: Color, area: Rect, top: usize) {
    let runs = &app.github.ci.runs;
    let height = area.height as usize;
    let width = area.width as usize;
    let lines: Vec<Line> = runs[top..]
        .iter()
        .take(height)
        .enumerate()
        .map(|(i, r)| {
            let time = ago(r.created);
            let took = format!("{:>6}", ci::duration(r.started, if r.state.active() { 0 } else { r.updated }));
            let room = width.saturating_sub(4 + r.workflow.width() + 3 + time.len() + 2 + took.len() + 2);
            let mut used = 0;
            let title: String = r.title.chars().take_while(|ch| { used += ch.width().unwrap_or(0); used <= room }).collect();
            let pad = room - title.width();
            let line = Line::from(vec![
                Span::raw("  "),
                state_glyph(r.state),
                Span::raw(" "),
                Span::styled(title, Style::new().fg(TX)),
                Span::raw(" ".repeat(pad + 2)),
                Span::styled(r.workflow.as_str(), Style::new().fg(TX2)),
                Span::raw(" "),
                Span::styled(time, Style::new().fg(TX2)),
                Span::raw("  "),
                Span::styled(took, Style::new().fg(TX2)),
            ]);
            if top + i == app.github.run_sel { line.style(Style::new().bg(cursor)) } else { line }
        })
        .collect();
    f.render_widget(Paragraph::new(lines), area);
}

pub(super) fn state_glyph(state: State) -> Span<'static> {
    let (glyph, fg) = match state {
        State::Success => ('✓', GREEN),
        State::Failure => ('✗', RED),
        State::Running => (pulse(), YELLOW),
        State::Queued => ('○', YELLOW),
        State::Cancelled => ('-', TX2),
        State::Skipped => ('-', TX3),
    };
    Span::styled(glyph.to_string(), Style::new().fg(fg))
}
