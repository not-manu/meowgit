use crossterm::event::KeyCode;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph};
use unicode_width::UnicodeWidthStr;

use super::cats::sad_cat;
use super::input::edit_spans;
use super::millis;
use crate::app::Hits;
use crate::edit::Mode;
use crate::palette::Palette;
use crate::popup::{Action, Popup};
use crate::text::{prefix, wrap};
use crate::theme::*;

fn modal(f: &mut Frame, lines: Vec<Line>, width: u16, screen: Rect) -> (Rect, Rect) {
    let height = (lines.len() as u16 + 2).min(screen.height);
    let area = Rect {
        x: screen.x + screen.width.saturating_sub(width) / 2,
        y: screen.y + screen.height.saturating_sub(height) / 3,
        width,
        height,
    };
    f.render_widget(Clear, area);
    f.render_widget(Paragraph::new("").style(Style::new().bg(UI)), area);
    let body = Rect { y: area.y + 1, height: area.height.saturating_sub(1), ..area };
    f.render_widget(Paragraph::new(lines).style(Style::new().bg(UI)), body);
    (area, body)
}

pub(super) fn draw_palette(f: &mut Frame, palette: &Palette, screen: Rect, hits: &mut Hits) {
    let page = &palette.page;
    let preview = page.commands.iter().any(|c| c.preview.is_some());
    let rows = if preview { (screen.height.saturating_sub(12) as usize / 2).clamp(5, 15) } else { 12 };
    let width = if preview { 36 } else { 64 }.min(screen.width.saturating_sub(4));
    let screen = if preview { Rect { x: screen.right().saturating_sub(width + 3), width, ..screen } } else { screen };
    let inner = width.saturating_sub(4) as usize;
    let shown = page.shown();
    let top = page.sel.saturating_sub(rows - 1);
    let (input, x) = edit_spans(&page.input, inner.saturating_sub(2), "type to filter");
    let mut lines = vec![
        Line::styled(format!("  {}", page.title), Style::new().fg(TX).bold()),
        Line::raw(""),
        Line::from([vec![Span::styled("  > ", Style::new().fg(CYAN))], input].concat()),
        Line::raw(""),
    ];
    let first = lines.len() as u16;
    let notes = page.commands.iter().filter(|c| !c.note.is_empty()).map(|c| c.label.width()).max().unwrap_or(0);
    for (i, c) in shown.iter().enumerate().skip(top).take(rows) {
        let label = if c.note.is_empty() { c.label.to_string() } else { format!("{:<notes$}  ", c.label) };
        let (right, fg) = if c.value.is_empty() { (c.key, CYAN) } else { (c.value.as_str(), if c.value == "off" { TX2 } else { BLUE }) };
        let pad = inner.saturating_sub(label.width() + c.note.width() + right.width());
        let line = Line::from(vec![
            Span::styled(format!("  {label}"), Style::new().fg(TX)),
            Span::styled(c.note, Style::new().fg(TX2)),
            Span::raw(" ".repeat(pad)),
            Span::styled(right, Style::new().fg(fg)),
        ]);
        lines.push(if i == page.sel { line.style(Style::new().bg(UI_2)) } else { line });
    }
    if shown.is_empty() {
        let pad = " ".repeat(inner.saturating_sub(10) / 2);
        lines.extend(sad_cat(millis()).into_iter().map(|l| Line::from([vec![Span::raw(pad.clone())], l.spans].concat())));
        lines.push(Line::raw(""));
        lines.push(Line::styled(format!("{pad} no matches"), Style::new().fg(TX2)));
    }
    lines.push(Line::raw(""));
    let (area, body) = modal(f, lines, width, screen);
    let row = |y: u16| Rect { y: body.y + y, height: 1, ..area }.intersection(area);
    hits.palette = (top..shown.len()).take(rows).map(|i| (row(first + (i - top) as u16), i)).collect();
    let esc = Rect { x: area.right().saturating_sub(5), width: 3, ..row(0) };
    f.render_widget(Paragraph::new(Span::styled("esc", Style::new().fg(TX3))), esc);
    hits.keys = vec![(esc, KeyCode::Esc)];
    hits.popup = Some(area);
    if let Some(x) = x {
        f.set_cursor_position((body.x + 4 + x, body.y + 2));
    }
}

pub(super) fn draw_popup(f: &mut Frame, popup: &Popup, error: Option<&str>, screen: Rect, hits: &mut Hits) {
    let width = 64.min(screen.width.saturating_sub(4));
    let inner = width.saturating_sub(4) as usize;
    let (title, action) = match popup {
        Popup::Menu { title, items, sel } => (title, items.get(*sel).map(|i| &i.action)),
        Popup::Input { title, action, .. } => (title, Some(action)),
    };
    let title = &title[..prefix(title, inner.saturating_sub(5))];
    let mut lines = vec![Line::styled(format!("  {title}"), Style::new().fg(TX).bold()), Line::raw("")];
    let mut cursor = None;
    let mut rows = Vec::new();
    match popup {
        Popup::Menu { items, sel, .. } => {
            for (i, item) in items.iter().enumerate() {
                rows.push((lines.len() as u16, KeyCode::Char(item.key)));
                let line = Line::from(vec![
                    Span::styled(format!("  {}  ", item.key), Style::new().fg(ORANGE)),
                    Span::styled(item.label.clone(), Style::new().fg(TX)),
                ]);
                lines.push(if i == *sel { line.style(Style::new().bg(UI_2)) } else { line });
            }
        }
        Popup::Input { edit, action, .. } => {
            let placeholder = if matches!(action, Action::Commit) { "describe your changes" } else { "commit message" };
            let (spans, x) = edit_spans(edit, inner, placeholder);
            cursor = x.map(|x| (2 + x, lines.len() as u16));
            lines.push(Line::from([vec![Span::raw("  ")], spans].concat()));
        }
    }
    lines.push(Line::raw(""));
    if let Some(e) = error {
        lines.extend(wrap(e, inner).into_iter().map(|r| Line::styled(format!("  {}", &e[r]), Style::new().fg(RED))));
    }
    let buttons = lines.len() as u16;
    lines.push(Line::raw(""));
    let (area, body) = modal(f, lines, width, screen);
    let row = |y: u16| Rect { y: body.y + y, height: 1, ..area }.intersection(area);
    hits.keys.extend(rows.into_iter().map(|(y, code)| (row(y), code)));
    let verb = action.map_or("ok", Action::verb);
    let empty = matches!(popup, Popup::Input { edit, .. } if edit.text.trim().is_empty());
    let (fill, off) = match action {
        Some(Action::Discard { .. } | Action::DiscardLines(_) | Action::Drop { .. }) => (BUTTON_DANGER, BUTTON_DANGER),
        _ => (BUTTON, BUTTON_OFF),
    };
    let primary = if empty { Style::new().fg(TX2).bg(off) } else { super::button().bg(fill) };
    let right = area.right().saturating_sub(2);
    let mut button = |label: String, style: Style, code: KeyCode, y: u16, end: u16| {
        let width = label.width() as u16;
        let spot = Rect { x: end.saturating_sub(width), width, ..row(y) };
        f.render_widget(Paragraph::new(Span::styled(label, style)), spot);
        hits.keys.push((spot, code));
        spot.x
    };
    let x = button(format!(" {verb} "), primary, KeyCode::Enter, buttons, right);
    button(" cancel ".into(), Style::new().fg(TX2), KeyCode::Esc, buttons, x.saturating_sub(1));
    button("esc".into(), Style::new().fg(TX3), KeyCode::Esc, 0, right);
    if let Popup::Input { edit, .. } = popup
        && edit.modal
    {
        let (label, color) = match edit.mode {
            Mode::Insert => (" INS ", GREEN),
            Mode::Normal => (" NOR ", BLUE),
            Mode::Visual => (" VIS ", PURPLE),
        };
        let line = Line::from(vec![
            Span::styled(label, Style::new().fg(BLACK).bg(color).bold()),
            Span::styled(format!("  {}", edit.pending), Style::new().fg(TX2)),
        ]);
        f.render_widget(Paragraph::new(line), Rect { x: area.x + 2, width: 16, ..row(buttons) });
    }
    hits.popup = Some(area);
    if let Some((x, y)) = cursor {
        f.set_cursor_position((body.x + x, body.y + y));
    }
}
