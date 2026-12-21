use ratatui::Frame;
use ratatui::layout::{Alignment, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use unicode_width::UnicodeWidthStr;

use super::bar::draw_bar;
use super::cats::{VERSION, draw_cat, sad_cat, sleepy_cat};
use super::input::prompt_spans;
use super::{layout, millis, panel_title, spinner, window};
use crate::picker::Picker;
use crate::theme::*;

pub fn draw_picker(f: &mut Frame, picker: &mut Picker) {
    let shown = picker.shown();
    let widest = shown.iter().map(|r| r.width() + 4).max().unwrap_or(0);
    let [area, right, status] = layout(f, widest);
    let (sel, len) = (picker.sel, shown.len());
    let mut title = vec![Span::raw(" ")];
    title.extend(panel_title("", "repos", Some(true)));
    if len > 0 {
        title.push(Span::styled(format!("  {} of {len}", sel + 1), Style::new().fg(TX3)));
    }
    f.render_widget(Paragraph::new(Line::from(title)), Rect { height: 1, ..area });
    if picker.scanning() {
        let dots = Paragraph::new(Line::styled(spinner(), Style::new().fg(TX2))).alignment(Alignment::Right);
        f.render_widget(dots, Rect { x: area.x + 1, width: area.width.saturating_sub(4), height: 1, ..area });
    }
    let list = Rect { x: area.x + 1, y: area.y + 1, width: area.width.saturating_sub(2), height: area.height.saturating_sub(2) };
    let height = list.height as usize;
    let top = if (picker.top..picker.top + height).contains(&sel) { picker.top } else { window(sel, len, height) };
    let lines: Vec<Line> = match shown.is_empty() {
        true if picker.scanning() => Vec::new(),
        true => vec![Line::styled(if picker.filter.text.is_empty() { "  no repos in here" } else { "  no matches" }, Style::new().fg(TX3))],
        false => shown[top..]
            .iter()
            .take(height)
            .enumerate()
            .map(|(i, repo)| {
                let (parent, name) = repo.rsplit_once('/').unwrap_or(("", repo));
                let room = (list.width as usize).saturating_sub(name.width() + 4);
                let parent = match parent.chars().count() {
                    n if n > room => format!("…{}", parent.chars().skip(n + 1 - room.max(1)).collect::<String>()),
                    _ => parent.to_string(),
                };
                let parent = format!("{parent:<room$}");
                let line = Line::from(vec![
                    Span::styled(format!("  {name}  "), Style::new().fg(TX)),
                    Span::styled(parent, Style::new().fg(TX3)),
                ]);
                if top + i == sel { line.style(Style::new().bg(UI)) } else { line }
            })
            .collect(),
    };
    f.render_widget(Paragraph::new(lines), list);
    match shown.is_empty() && !picker.filter.text.is_empty() {
        true => draw_cat(f, sad_cat(millis()), &[" no matches"], right),
        false => draw_cat(f, sleepy_cat(millis()), &[" not a git repo", VERSION], right),
    }
    let (mut left, mut cursor) = (Vec::new(), None);
    if picker.typing || !picker.filter.text.is_empty() {
        (left, cursor) = prompt_spans(&picker.filter, picker.typing);
        left.push(Span::raw("  "));
    }
    let hints: &[(&str, &str)] = match (picker.typing, picker.filter.text.is_empty()) {
        _ if !picker.hints => &[],
        (true, _) => &[("enter", "open"), ("esc", "cancel")],
        (false, true) => &[("enter", "open"), ("/", "filter"), ("q", "quit")],
        (false, false) => &[("enter", "open"), ("/", "new filter"), ("esc", "clear"), ("q", "quit")],
    };
    let home = std::env::var("HOME").unwrap_or_default();
    let root = picker.root.to_string_lossy();
    let root = match root.strip_prefix(&home) {
        Some(rest) if !home.is_empty() => format!("~{rest}"),
        _ => root.into_owned(),
    };
    let right = Line::styled(format!(" {root} "), Style::new().fg(TX2));
    let mut keys = Vec::new();
    draw_bar(f, status, left, hints, right, &mut keys);
    if let Some(x) = cursor {
        f.set_cursor_position((status.x + 1 + x, status.y));
    }
    picker.theme.paint(f.buffer_mut(), None);
    (picker.top, picker.list, picker.keys) = (top, list, keys);
}
