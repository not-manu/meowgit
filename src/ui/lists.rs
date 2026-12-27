use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use unicode_width::UnicodeWidthStr;

use super::github::state_glyph;
use super::{short_path, spans_width, spinner};
use crate::app::App;
use crate::config::{EXTENSIONS, ICONS};
use crate::format::ago;
use crate::git::{Change, Commit, Kind, Sync};
use crate::icons;
use crate::theme::{self, *};
use crate::tree::{Row, TreeView};

pub(super) fn row_width(row: &Row) -> usize {
    row.depth * 2 + 4 + row.name.chars().count() + 4
}

pub(super) fn draw_tree(f: &mut Frame, app: &App, tree: &TreeView, commit: bool, cursor: Color, area: Rect, top: usize) {
    if tree.rows.is_empty() {
        let empty = if commit { "no file changes" } else if app.search.is_some() { "no matches" } else { "clean" };
        f.render_widget(Paragraph::new(Line::styled(format!("  {empty}"), Style::new().fg(TX2))), area);
        return;
    }
    let height = area.height as usize;
    let (icons, extensions) = (app.config.on(&ICONS), app.config.on(&EXTENSIONS));
    let lines: Vec<Line> = tree.rows[top..]
        .iter()
        .take(height)
        .enumerate()
        .map(|(i, row)| {
            let line = tree_line(row, &tree.changes, commit, icons, extensions, area.width as usize);
            if top + i == tree.sel { line.style(Style::new().bg(cursor)) } else { line }
        })
        .collect();
    f.render_widget(Paragraph::new(lines), area);
}

fn tree_line<'a>(row: &'a Row, changes: &[Change], commit: bool, icons: bool, extensions: bool, width: usize) -> Line<'a> {
    let mut spans = vec![Span::raw("  "), Span::styled(row.guide.as_str(), Style::new().fg(UI))];
    let Some(i) = row.change else {
        let staged = if commit { None } else { stage_color(changes.iter().filter(|c| row.contains(&c.path))) };
        let (marker, marker_fg) = match (icons, row.expanded) {
            (true, open) => (icons::folder(open), BLUE),
            (false, true) => ('-', BLUE),
            (false, false) => ('+', GREY),
        };
        let name = Style::new().fg(staged.unwrap_or(BLUE));
        let name = if row.expanded { name.add_modifier(Modifier::BOLD) } else { name };
        spans.push(Span::styled(format!("{marker} "), Style::new().fg(staged.unwrap_or(marker_fg))));
        let room = width.saturating_sub(spans_width(&spans));
        spans.push(if row.name.width() <= room {
            Span::styled(row.name.as_str(), name)
        } else {
            Span::styled(format!("{}/", short_path(row.name.trim_end_matches('/'), room.saturating_sub(1))), name)
        });
        return Line::from(spans);
    };
    let change = &changes[i];
    spans.push(if icons { icon_span(&row.name) } else { Span::raw("  ") });
    let staged = if commit { None } else { stage_color(std::iter::once(change)) };
    match (staged, theme::ext_span(&row.name).filter(|_| extensions)) {
        (None, Some((start, ext_fg))) => {
            spans.push(Span::styled(&row.name[..start], Style::new().fg(TX)));
            spans.push(Span::styled(&row.name[start..], Style::new().fg(ext_fg)));
        }
        (fg, _) => spans.push(Span::styled(row.name.as_str(), Style::new().fg(fg.unwrap_or(TX)))),
    }
    if let Some(from) = &change.from {
        let dir = |p: &str| p.rsplit_once('/').map_or("", |(d, _)| d).to_string();
        let shown = if dir(from) == dir(&change.path) { from.rsplit('/').next().unwrap_or(from) } else { from.as_str() };
        spans.push(Span::styled(format!(" ← {shown}"), Style::new().fg(TX2)));
    }
    let used: usize = spans.iter().map(|s| s.width()).sum();
    spans.push(Span::raw(" ".repeat(width.saturating_sub(used + 4))));
    if commit {
        let kind = change.staged.unwrap_or(Kind::Modified);
        spans.push(Span::raw(" "));
        spans.push(Span::styled(kind.letter().to_string(), Style::new().fg(commit_color(kind))));
        return Line::from(spans);
    }
    let letter = |k: Option<Kind>| k.map_or(' ', Kind::letter);
    let (x, x_fg, y, y_fg) = match (change.staged, change.unstaged) {
        (_, Some(Kind::Conflict)) => ('U', ORANGE, 'U', ORANGE),
        (None, Some(Kind::Untracked)) => ('?', RED, '?', RED),
        (staged, unstaged) => (letter(staged), GREEN, letter(unstaged), RED),
    };
    spans.push(Span::styled(x.to_string(), Style::new().fg(x_fg)));
    spans.push(Span::styled(y.to_string(), Style::new().fg(y_fg)));
    Line::from(spans)
}

pub(super) fn icon_span(name: &str) -> Span<'static> {
    Span::styled(format!("{} ", icons::file(name)), Style::new().fg(theme::ext_span(name).map_or(TX2, |(_, color)| color)))
}

fn commit_color(kind: Kind) -> Color {
    match kind {
        Kind::Added | Kind::Untracked => GREEN,
        Kind::Deleted => RED,
        Kind::Copied => CYAN,
        Kind::TypeChange => MAGENTA,
        Kind::Conflict => ORANGE,
        Kind::Modified | Kind::Renamed => YELLOW,
    }
}

fn stage_color<'a>(changes: impl Iterator<Item = &'a Change>) -> Option<Color> {
    let (mut staged, mut unstaged) = (false, false);
    for change in changes {
        staged |= change.staged.is_some();
        unstaged |= change.unstaged.is_some();
    }
    match (staged, unstaged) {
        (true, false) => Some(GREEN),
        (true, true) => Some(YELLOW),
        _ => None,
    }
}

pub(super) fn draw_branches(f: &mut Frame, app: &App, cursor: Color, area: Rect, top: usize) {
    let height = area.height as usize;
    let width = area.width as usize;
    let lines: Vec<Line> = app.branches[top..]
        .iter()
        .take(height)
        .enumerate()
        .map(|(i, b)| {
            let time = if app.pushing.as_deref() == Some(b.name.as_str()) { format!("{} pushing", spinner()) } else { ago(b.time) };
            let track = track_text(b.track);
            let room = width.saturating_sub(4 + track.chars().count() + time.chars().count() + 3);
            let name: String = b.name.chars().take(room).collect();
            let pad = room.saturating_sub(name.chars().count());
            let line = Line::from(vec![
                Span::styled(if b.current { "  ● " } else { "    " }, Style::new().fg(BLUE)),
                Span::styled(name, Style::new().fg(if b.current { BLUE } else { TX })),
                Span::styled(track, Style::new().fg(TX2)),
                Span::raw(" ".repeat(pad + 1)),
                Span::styled(time, Style::new().fg(TX2)),
            ]);
            if top + i == app.branch_sel { line.style(Style::new().bg(cursor)) } else { line }
        })
        .collect();
    f.render_widget(Paragraph::new(lines), area);
}

pub(super) fn track_text(track: Option<(usize, usize)>) -> String {
    let Some((ahead, behind)) = track else { return String::new() };
    match (ahead, behind) {
        (0, 0) => String::new(),
        (a, 0) => format!(" ↑{a}"),
        (0, b) => format!(" ↓{b}"),
        (a, b) => format!(" ↑{a}↓{b}"),
    }
}

pub(super) fn draw_commits(f: &mut Frame, app: &App, cursor: Color, area: Rect, top: usize) {
    let commits = &app.log.commits;
    if commits.is_empty() {
        f.render_widget(Paragraph::new(Line::styled(if app.walking() { "" } else if app.query().is_some() { "  no matches" } else { "  no commits" }, Style::new().fg(TX2))), area);
        return;
    }
    let height = area.height as usize;
    let width = area.width as usize;
    let dots = ['▪', '■'].map(|dot| vec![(dot, 0), (' ', 0)]);
    let lines: Vec<Line> = commits[top..]
        .iter()
        .take(height)
        .enumerate()
        .map(|(i, c)| {
            let dot = &dots[(c.parents.len() > 1) as usize];
            let line = commit_line(app, c, app.log.graph.rows.get(top + i).or(Some(dot)), width, app.query_term());
            if top + i == app.log.sel { line.style(Style::new().bg(cursor)) } else { line }
        })
        .collect();
    f.render_widget(Paragraph::new(lines), area);
}

pub(super) fn commit_line<'a>(app: &'a App, c: &'a Commit, graph: Option<&'a Vec<(char, usize)>>, width: usize, term: &str) -> Line<'a> {
    let time = ago(c.time);
    let graph = graph.map_or(&[][..], |r| r.as_slice());
    let (ci, tags) = (ci_spans(app, &c.id), tag_spans(app, &c.id));
    let room = width.saturating_sub(2 + c.short.len() + spans_width(&ci) + 6 + graph.len() + 1 + spans_width(&tags) + time.len() + 3);
    let subject: String = c.subject.chars().take(room).collect();
    let pad = room.saturating_sub(subject.chars().count());
    let mut spans = vec![Span::raw("  "), Span::styled(c.short.as_str(), Style::new().fg(sync_color(c.sync)))];
    spans.extend(ci);
    spans.push(Span::raw("  "));
    match app.avatars.cells(&c.email) {
        Some(cells) => spans.extend(cells.map(|(s, fg)| Span::styled(s, Style::new().fg(fg)))),
        None => spans.push(Span::styled(theme::initials(&c.author), Style::new().fg(theme::author_color(&c.author)))),
    }
    spans.push(Span::raw("  "));
    spans.extend(graph.iter().map(|&(ch, lane)| Span::styled(ch.to_string(), Style::new().fg(theme::lane_color(lane)))));
    spans.push(Span::raw(" "));
    spans.extend(tags);
    spans.extend(found_spans(&subject, term, Style::new().fg(TX), None));
    spans.extend([Span::raw(" ".repeat(pad + 1)), Span::styled(time, Style::new().fg(TX2))]);
    Line::from(spans)
}

pub(super) fn found_style(style: Style, start: usize, current: Option<usize>) -> Style {
    style.fg(BLACK).bg(if current == Some(start) { ORANGE } else { YELLOW })
}

pub(super) fn found_spans(text: &str, term: &str, style: Style, current: Option<usize>) -> Vec<Span<'static>> {
    let mut spans = Vec::new();
    let mut at = 0;
    for found in crate::search::find(text, term) {
        spans.push(Span::styled(text[at..found.start].to_string(), style));
        spans.push(Span::styled(text[found.clone()].to_string(), found_style(style, found.start, current)));
        at = found.end;
    }
    spans.push(Span::styled(text[at..].to_string(), style));
    spans
}

pub(super) fn sync_color(sync: Sync) -> Color {
    match sync {
        Sync::Unpushed => RED,
        Sync::Pushed => YELLOW,
        Sync::Merged => GREEN,
    }
}

pub(super) fn ci_spans(app: &App, id: &gix::ObjectId) -> Vec<Span<'static>> {
    if app.github.slug.is_none() {
        return Vec::new();
    }
    vec![Span::raw(" "), app.github.ci.state(id).map_or(Span::raw(" "), state_glyph)]
}

pub(super) fn tag_spans<'a>(app: &'a App, id: &gix::ObjectId) -> Vec<Span<'a>> {
    app.tags.get(id).map_or(Vec::new(), |tags| {
        tags.iter()
            .flat_map(|t| [Span::styled(format!(" {t} "), Style::new().fg(TAG).bg(TAG_BG).bold()), Span::raw(" ")])
            .collect()
    })
}
