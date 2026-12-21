use crossterm::event::KeyCode;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use unicode_width::UnicodeWidthStr;

use super::cats::{github_cat, sad_cat};
use super::{button, draw_rows, logs, millis, pulse, spans_width, threads};
use crate::app::{App, Focus, Hits};
use crate::ci::{self, State};
use crate::format::ago;
use crate::gh::Trouble;
use crate::github::{Github, Tab};
use crate::palette::Do;
use crate::text::{fit, prefix, wrap};
use crate::theme::*;

pub(super) const WIDE: usize = 56;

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
    match app.github.threads() {
        Some(threads) => threads::draw_list(f, threads, cursor, area, top),
        None => draw_runs(f, app, cursor, area, top),
    }
}

pub(super) fn title(app: &App, width: usize) -> String {
    let title = match (&app.github.log, app.github.threads().and_then(|t| t.selected()), &app.github.run) {
        (Some(log), ..) => logs::title(log, app.scroll),
        (_, Some(thread), _) if app.scroll > 0 => format!("  #{} {}", thread.number, thread.title),
        (_, None, Some(run)) if app.scroll > 0 => format!("  {}", run.title),
        _ => String::new(),
    };
    title[..prefix(&title, width)].to_string()
}

pub(super) fn counter(github: &Github) -> Option<&'static str> {
    match github.trouble()? {
        Trouble::Offline => Some("offline"),
        _ => Some("not updated"),
    }
}

pub(super) fn draw_view(f: &mut Frame, app: &App, area: Rect, hits: &mut Hits) {
    if let Some(trouble) = app.github.blocked() {
        return draw_connect(f, trouble, area, hits);
    }
    match (app.github.threads(), &app.github.log) {
        (Some(threads), _) if !threads.items.is_empty() => threads::draw_page(f, app, threads.rows(), area),
        (None, Some(log)) => logs::draw(f, app, log, area),
        (None, None) if app.github.run.is_some() && !app.github.ci.runs.is_empty() => draw_run(f, app, area, hits),
        _ => {
            let (note, detail) = view_note(&app.github);
            draw_note(f, &note, &detail, area);
        }
    }
}

fn list_note(github: &Github) -> &'static str {
    let (loaded, enabled) = github.threads().map_or((github.ci.loaded, true), |t| (t.loaded, t.enabled));
    match (github.trouble(), github.tab) {
        (Some(trouble @ (Trouble::Missing | Trouble::LoggedOut)), _) => if *trouble == Trouble::Missing { "github cli not installed" } else { "github cli not logged in" },
        (Some(Trouble::Offline), _) => "can't reach github",
        (Some(Trouble::NoAccess(_)), _) => "no access to this repo",
        (Some(Trouble::Failed(_)), Tab::Actions) => "couldn't load runs",
        (Some(Trouble::Failed(_)), Tab::Prs) => "couldn't load prs",
        (Some(Trouble::Failed(_)), Tab::Issues) => "couldn't load issues",
        (None, Tab::Actions) => if loaded { "no runs yet" } else { "loading runs" },
        (None, Tab::Prs) => if loaded { "no prs yet" } else { "loading prs" },
        (None, Tab::Issues) if !enabled => "issues are turned off",
        (None, Tab::Issues) => if loaded { "no issues yet" } else { "loading issues" },
    }
}

fn view_note(github: &Github) -> (String, String) {
    let slug = github.slug.as_deref().unwrap_or("this repo");
    match github.trouble() {
        Some(Trouble::NoAccess(why)) => (format!("no access to {slug}"), why.clone()),
        Some(Trouble::Failed(why)) => (list_note(github).into(), why.clone()),
        Some(Trouble::Offline) => (list_note(github).into(), "r tries again".into()),
        _ if !github.issues.enabled && github.tab == Tab::Issues => (format!("issues are turned off for {slug}"), String::new()),
        _ => (list_note(github).into(), String::new()),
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

pub(super) fn draw_note(f: &mut Frame, note: &str, detail: &str, area: Rect) {
    let room = area.width.saturating_sub(4) as usize;
    let lines: Vec<Line> = [note, detail].iter().flat_map(|text| wrap(text, room).into_iter().map(|r| Line::styled(text[r].trim_end().to_string(), Style::new().fg(TX2)))).collect();
    let height = lines.len() as u16;
    let y = area.y + area.height.saturating_sub(height) / 2;
    f.render_widget(Paragraph::new(lines).centered(), Rect { y, height, ..area }.intersection(area));
}

fn draw_run(f: &mut Frame, app: &App, area: Rect, hits: &mut Hits) {
    let Some(run) = &app.github.run else { return };
    let cursor = run.cursor().filter(|_| app.focus == Focus::Diff);
    let title = [Line::styled(format!("  {}", run.title), Style::new().fg(TX).add_modifier(Modifier::BOLD)), Line::default()];
    let rows = run.rows.iter().enumerate().map(|(i, row)| match row {
        Some(r) => {
            let line = check_line(r.depth, r.step.state, [r.step.started, r.step.completed], &r.step.name, &r.extra);
            if cursor == Some(i) { line.style(Style::new().bg(UI)) } else { line }
        }
        None => Line::default(),
    });
    let lines: Vec<Line> = title.into_iter().chain(rows).skip(app.scroll).take(area.height as usize).collect();
    draw_rows(f, lines, area);
    let placed = run.rows.iter().enumerate().filter(|(_, r)| r.as_ref().is_some_and(|r| r.place.is_some())).map(|(i, _)| i);
    let shown = placed.filter(|i| (app.scroll..app.scroll + area.height as usize).contains(&(i + 2)));
    hits.spots.extend(shown.map(|i| (Rect { y: area.y + (i + 2 - app.scroll) as u16, height: 1, ..area }, Do::Step(i))));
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
    let wide = width >= WIDE;
    let names = runs.iter().map(|r| r.workflow.width()).max().unwrap_or(0).min(if wide { width / 3 } else { 12 });
    let lines: Vec<Line> = runs[top..]
        .iter()
        .take(height)
        .enumerate()
        .map(|(i, r)| {
            let time = format!("{:>4}", ago(r.created));
            let took = if wide { format!("  {:>6}", ci::duration(r.started, if r.state.active() { 0 } else { r.updated })) } else { String::new() };
            let room = width.saturating_sub(4 + 2 + names + 1 + time.len() + took.len() + 1);
            let line = Line::from(vec![
                Span::raw("  "),
                state_glyph(r.state),
                Span::raw(" "),
                Span::styled(fit(&r.title, room), Style::new().fg(TX)),
                Span::raw("  "),
                Span::styled(fit(&r.workflow, names), Style::new().fg(TX2)),
                Span::raw(" "),
                Span::styled(time, Style::new().fg(TX2)),
                Span::styled(took, Style::new().fg(TX2)),
            ]);
            if top + i == app.github.run_sel { line.style(Style::new().bg(cursor)) } else { line }
        })
        .collect();
    f.render_widget(Paragraph::new(lines), area);
}

pub(super) fn state_glyph(state: State) -> Span<'static> {
    let fg = match state {
        State::Success => GREEN,
        State::Failure => RED,
        State::Running | State::Queued => YELLOW,
        State::Cancelled => TX2,
        State::Skipped => TX3,
    };
    Span::styled(if state == State::Running { pulse() } else { ci::glyph(state) }, Style::new().fg(fg))
}
