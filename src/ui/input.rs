use ratatui::style::Style;
use ratatui::text::Span;
use unicode_width::UnicodeWidthChar;

use crate::edit::{Edit, Mode};
use crate::theme::*;

pub(super) fn prompt_spans(edit: &Edit, typing: bool) -> (Vec<Span<'static>>, Option<u16>) {
    let (text, cursor) = edit_spans(edit, 40, "");
    let mut spans = vec![Span::styled(" /", Style::new().fg(CYAN))];
    spans.extend(text);
    (spans, cursor.filter(|_| typing).map(|x| x + 2))
}

pub(super) fn edit_spans(edit: &Edit, width: usize, placeholder: &str) -> (Vec<Span<'static>>, Option<u16>) {
    let insert = edit.mode == Mode::Insert;
    let block = Style::new().fg(BLACK).bg(TX);
    if edit.text.is_empty() {
        let mut rest = placeholder.chars();
        return match (insert, rest.next()) {
            (true, _) | (_, None) => (vec![Span::styled(placeholder.to_string(), Style::new().fg(TX3))], insert.then_some(0)),
            (false, Some(first)) => (vec![Span::styled(first.to_string(), block), Span::styled(rest.collect::<String>(), Style::new().fg(TX3))], None),
        };
    }
    let chars: Vec<char> = edit.text.chars().collect();
    let skip = (edit.cursor + 1).saturating_sub(width.max(1));
    let sel = edit.selection().unwrap_or_default();
    let style = |i: usize| match i {
        _ if !insert && i == edit.cursor => block,
        _ if sel.contains(&i) => Style::new().fg(TX).bg(UI_2),
        _ => Style::new().fg(TX),
    };
    let mut spans: Vec<Span<'static>> = Vec::new();
    for (i, &ch) in chars.iter().enumerate().skip(skip).take(width) {
        match spans.last_mut() {
            Some(last) if last.style == style(i) => last.content.to_mut().push(ch),
            _ => spans.push(Span::styled(ch.to_string(), style(i))),
        }
    }
    if !insert && edit.cursor >= chars.len() {
        spans.push(Span::styled(" ", block));
    }
    let x = chars[skip..edit.cursor.min(chars.len())].iter().map(|c| c.width().unwrap_or(0)).sum::<usize>() as u16;
    (spans, insert.then_some(x))
}
