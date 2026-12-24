mod bar;
mod branch_log;
mod cats;
mod diff;
mod github;
mod input;
mod lists;
mod logs;
mod overlay;
mod picker;

use std::ops::Range;

use crossterm::event::KeyCode;
use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use unicode_width::UnicodeWidthStr;

use self::bar::draw_hints;
use self::diff::draw_diff;
use self::github::{draw_list, draw_view};
use self::lists::{draw_branches, draw_commits, draw_tree, row_width};
use self::overlay::{draw_palette, draw_popup};
use crate::app::{App, Focus, Hits, PanelHit, Review, View};
use crate::scrollbar::thumb;
use crate::theme::*;

pub use logs::{height as log_height, room as log_room};
pub use picker::draw_picker;

fn layout(f: &mut Frame, widest: usize) -> [Rect; 3] {
    let screen = f.area();
    f.render_widget(Paragraph::new("").style(Style::new().bg(PANEL)), screen);
    let body = Rect { width: screen.width.saturating_sub(2), height: screen.height.saturating_sub(1), ..screen };
    let [main, _, status] =
        Layout::vertical([Constraint::Fill(1), Constraint::Length(1), Constraint::Length(1)]).areas(body);
    let left_width = (widest as u16 + 6).max(main.width * 3 / 10).clamp(44, (main.width * 2 / 5).max(44));
    let [left, _, right] =
        Layout::horizontal([Constraint::Length(left_width + 1), Constraint::Length(3), Constraint::Fill(1)]).areas(main);
    f.render_widget(Paragraph::new("").style(Style::new().bg(BLACK)), Rect { height: screen.height, ..left });
    let inner = Rect { y: left.y + 1, width: left.width.saturating_sub(1), height: left.height.saturating_sub(1), ..left };
    let right = Rect { y: right.y + 1, width: right.width.saturating_sub(4), height: right.height.saturating_sub(1), ..right };
    [inner, right, status]
}

pub fn draw(f: &mut Frame, app: &mut App) {
    let widest = app.status.rows.iter().map(row_width).max().unwrap_or(0);
    let [inner, diff, status] = layout(f, widest);
    let text = Rect { y: diff.y + 2, height: diff.height.saturating_sub(2), ..diff };
    app.page = text.height as usize;
    let views = app.views();
    let weight = |v: &View| Constraint::Fill(if matches!(v, View::Branches | View::Github) { 1 } else { 2 });
    let panels = Layout::vertical(views.iter().map(weight)).split(inner);
    let mut hits = Hits { diff, text, ..Hits::default() };
    for (view, &area) in views.into_iter().zip(panels.iter()) {
        draw_panel(f, app, view, area, &mut hits);
    }
    draw_main(f, app, diff, &mut hits);
    draw_hints(f, app, status, &mut hits);
    if let Some(popup) = &app.popup {
        hits.keys.clear();
        draw_popup(f, popup, app.error.as_deref(), f.area(), &mut hits);
    } else if let Some(palette) = &app.palette {
        draw_palette(f, palette, f.area(), &mut hits);
    }
    app.theme.paint(f.buffer_mut(), hits.popup);
    if let Some(flash) = app.flash.as_ref().filter(|_| hits.popup.is_none()) {
        app.theme.flash(f.buffer_mut(), rows(&flash.lines, app.scroll, beside_bar(text)), flash.percent());
    }
    app.hits = hits;
}

fn draw_panel(f: &mut Frame, app: &App, view: View, area: Rect, hits: &mut Hits) {
    let active = app.view == view;
    let (n, name, sel, len) = match view {
        View::Status => ("1", "files", app.status.sel, app.status.rows.len()),
        View::Branches => ("2", "branches", app.branch_sel, app.branches.len()),
        View::Log => match &app.log.open {
            Some(tree) => ("3", "commit files", tree.sel, tree.rows.len()),
            None => ("3", if app.history_path().is_none() { "commits" } else { "history" }, app.log.sel, app.log.commits.len()),
        },
        View::Github => ("4", "github actions", app.github.sel(), app.github.len()),
    };
    let focus = match (active, &app.focus) {
        (true, Focus::List) => Some(true),
        (true, Focus::Diff) => Some(false),
        _ => None,
    };
    let mut title = vec![Span::raw("  ")];
    title.extend(panel_title(n, name, focus));
    let loading = app.loading(view);
    if view == View::Log && app.log.open.is_none() {
        let query = Some(app.query_term()).filter(|term| !term.is_empty()).map(|term| search_label(term, " "));
        let room = (area.width as usize).saturating_sub(spans_width(&title) + 7);
        if let Some(path) = app.history_path() {
            title.push(Span::styled(short_path(path, room.saturating_sub(query.as_ref().map_or(0, Span::width))), Style::new().fg(TX2)));
        }
        title.extend(query);
    }
    let grep = app.search.as_ref().map(|s| s.input.text.as_str()).filter(|term| view == View::Status && !term.is_empty());
    title.extend(grep.map(|term| search_label(term, " ")));
    let review = Some(app.review()).filter(|r| view == View::Status && r.total > 0);
    if let Some(problem) = github::problem(&app.github).filter(|_| view == View::Github && len > 0) {
        let room = (area.width as usize).saturating_sub(if loading { 7 } else { 1 });
        let problem = Span::styled(format!("  {problem}"), Style::new().fg(TX2));
        title.extend(Some(problem).filter(|p| spans_width(&title) + p.width() <= room));
    }
    if let Some(bar) = review.as_ref().map(review_bar) {
        let start = (area.width as usize).saturating_sub(bar.width()) / 2;
        if let Some(gap) = start.checked_sub(spans_width(&title)) {
            title.push(Span::raw(" ".repeat(gap)));
            title.extend(bar.spans);
        }
    }
    f.render_widget(Paragraph::new(Line::from(title)), Rect { height: 1, ..area });
    if loading || review.is_some_and(|r| r.staged == r.total) {
        let (text, fg) = if loading { (spinner(), TX2) } else { ("^.^", GREEN) };
        let corner = Rect { width: area.width.saturating_sub(3), height: 1, ..area };
        f.render_widget(Paragraph::new(Line::styled(text, Style::new().fg(fg))).alignment(Alignment::Right), corner);
    }
    let list = Rect { x: area.x + 1, y: area.y + 1, width: area.width.saturating_sub(2), height: area.height.saturating_sub(2) };
    let height = list.height as usize;
    let top = match app.hits.panels.iter().find(|p| p.view == view) {
        Some(p) if (app.pin || p.sel == sel) && (p.top..p.top + height).contains(&sel) => p.top,
        _ => window(sel, len, height),
    };
    let cursor = match (active, &app.focus) {
        (true, Focus::List) => UI,
        (true, Focus::Diff) => UI_FAINT,
        _ => BLACK,
    };
    match view {
        View::Status => draw_tree(f, app, &app.status, false, cursor, list, top),
        View::Branches => draw_branches(f, app, cursor, list, top),
        View::Log => match &app.log.open {
            Some(tree) => draw_tree(f, app, tree, true, cursor, list, top),
            None => draw_commits(f, app, cursor, list, top),
        },
        View::Github => draw_list(f, app, cursor, list, top),
    }
    draw_scrollbar(f, list, top, len);
    hits.panels.push(PanelHit { view, area, list, top, sel, len });
}

fn draw_main(f: &mut Frame, app: &App, area: Rect, hits: &mut Hits) {
    let (name, title) = match app.view {
        View::Github => ("github", Line::styled(github::title(app, area.width.saturating_sub(7) as usize), Style::new().fg(TX2))),
        _ => ("diff", diff::title(app)),
    };
    let title = match app.within_term() {
        Some((term, on)) => title.clone() + search_label(term, if title.width() == 0 { "" } else { "  " }).patch_style(if on { Style::new() } else { Style::new().fg(TX2) }),
        None => title,
    };
    f.render_widget(Paragraph::new(title), Rect { height: 1, ..area });
    let [num, name] = panel_title("0", name, (app.focus == Focus::Diff).then_some(true));
    let badge = Line::from(vec![num, Span::styled(name.content.trim_end().to_string(), name.style)]);
    let width = (badge.width() as u16 + 2).min(area.width);
    let spot = Rect { x: area.right() + 3 - width, width, height: 1, ..area };
    f.render_widget(Paragraph::new(badge).alignment(Alignment::Right).style(Style::new().bg(PANEL)), spot);
    hits.keys.push((spot, KeyCode::Char('0')));
    match app.view {
        View::Github => draw_view(f, app, hits.text, hits),
        _ => draw_diff(f, app, hits.text),
    }
}

fn review_bar(&Review { staged, partly, total }: &Review) -> Line<'static> {
    const CELLS: usize = 10;
    let cells = |n: usize| if n == 0 { 0 } else { (n * CELLS / total).max(1) };
    let green = cells(staged);
    let yellow = if partly == 0 { 0 } else { cells(staged + partly).max(green + 1) - green };
    let part = |n: usize, fg| Span::styled("━".repeat(n), Style::new().fg(fg));
    Line::from(vec![part(green, GREEN), part(yellow, YELLOW), part(CELLS - green - yellow, UI_2)])
}

fn search_label(term: &str, gap: &str) -> Span<'static> {
    Span::styled(format!("{gap}/{term}"), Style::new().fg(CYAN))
}

fn panel_title(n: &str, name: &str, focus: Option<bool>) -> [Span<'static>; 2] {
    let (num, label) = match focus {
        Some(true) => (Style::new().fg(BLUE_DARK).bold(), Style::new().fg(BLUE).bold()),
        Some(false) => (Style::new().fg(TX3), Style::new().fg(TX)),
        None => (Style::new().fg(TX3), Style::new().fg(TX2)),
    };
    [Span::styled(format!("{n} "), num), Span::styled(format!("{name} "), label)]
}

fn short_path(path: &str, room: usize) -> String {
    let path = if path.is_empty() { "/" } else { path };
    if path.width() <= room {
        return path.to_string();
    }
    let folders = path.match_indices('/').map(|(i, _)| format!("…{}", &path[i..]));
    let letters = path.char_indices().map(|(i, _)| format!("…{}", &path[i..]));
    folders.chain(letters).find(|p| p.width() <= room).unwrap_or_default()
}

fn button() -> Style {
    Style::new().fg(PAPER).bg(BUTTON).bold()
}

fn draw_rows(f: &mut Frame, lines: Vec<Line>, area: Rect) {
    for (y, line) in (area.y..area.bottom()).zip(&lines) {
        f.buffer_mut().set_style(Rect { y, height: 1, ..area }, line.style);
    }
    f.render_widget(Paragraph::new(lines), area);
}

fn beside_bar(area: Rect) -> Rect {
    Rect { width: area.width.saturating_sub(2), ..area }
}

fn draw_scrollbar(f: &mut Frame, list: Rect, top: usize, len: usize) {
    let Some(thumb) = thumb(top, len, list.height as usize) else { return };
    let cell = |row| if thumb.contains(&row) { Line::styled("┃", Style::new().fg(TX3)) } else { Line::styled("│", Style::new().fg(UI)) };
    let track: Vec<Line> = (0..list.height as usize).map(cell).collect();
    f.render_widget(Paragraph::new(track), Rect { x: list.right(), width: 1, ..list });
}

fn rows(lines: &Range<usize>, scroll: usize, area: Rect) -> Rect {
    let row = |line: usize| line.saturating_sub(scroll).min(area.height as usize) as u16;
    let (top, bottom) = (row(lines.start), row(lines.end));
    Rect { y: area.y + top, height: bottom - top, ..area }
}

fn window(sel: usize, len: usize, height: usize) -> usize {
    if sel < height { 0 } else { sel.saturating_sub(height / 2).min(len.saturating_sub(height)) }
}

fn spans_width(spans: &[Span]) -> usize {
    spans.iter().map(Span::width).sum()
}

fn millis() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis())
}

fn spinner() -> &'static str {
    const FRAMES: [&str; 4] = ["●∙∙", "∙●∙", "∙∙●", "∙●∙"];
    FRAMES[(millis() / 180) as usize % FRAMES.len()]
}

fn pulse() -> &'static str {
    if (millis() / 360).is_multiple_of(2) { "●" } else { "∙" }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_paths_lose_folders_before_letters() {
        assert_eq!(short_path("src/app/history.rs", 18), "src/app/history.rs");
        assert_eq!(short_path("src/app/history.rs", 17), "…/app/history.rs");
        assert_eq!(short_path("src/app/history.rs", 12), "…/history.rs");
        assert_eq!(short_path("src/app/history.rs", 8), "…tory.rs");
        assert_eq!((short_path("", 5), short_path("a/b", 0)), ("/".to_string(), String::new()));
    }
}
