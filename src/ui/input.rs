use std::ops::Range;

use ratatui::style::Style;
use ratatui::text::{Line, Span};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::edit::{Edit, Mode};
use crate::text::wrap;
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
    let x = chars[skip..edit.cursor.min(chars.len())].iter().map(|c| c.width().unwrap_or(0)).sum::<usize>() as u16;
    (piece(edit, &chars, skip..(skip + width).min(chars.len())), insert.then_some(x))
}

fn piece(edit: &Edit, chars: &[char], range: Range<usize>) -> Vec<Span<'static>> {
    let insert = edit.mode == Mode::Insert;
    let block = Style::new().fg(BLACK).bg(TX);
    let sel = edit.selection().unwrap_or_default();
    let style = |i: usize| match i {
        _ if !insert && i == edit.cursor => block,
        _ if sel.contains(&i) => Style::new().fg(TX).bg(UI_2),
        _ => Style::new().fg(TX),
    };
    let mut spans: Vec<Span<'static>> = Vec::new();
    for (i, &ch) in chars.iter().enumerate().take(range.end).skip(range.start) {
        match spans.last_mut() {
            Some(last) if last.style == style(i) => last.content.to_mut().push(ch),
            _ => spans.push(Span::styled(ch.to_string(), style(i))),
        }
    }
    if !insert && edit.cursor == range.end && chars.get(range.end).is_none_or(|&ch| ch == '\n') {
        spans.push(Span::styled(" ", block));
    }
    spans
}

pub(super) fn edit_rows(edit: &Edit, width: usize, height: usize, placeholder: &str) -> (Vec<Line<'static>>, Option<(u16, u16)>) {
    if edit.text.is_empty() {
        let (spans, x) = edit_spans(edit, width, placeholder);
        let blank = std::iter::repeat_n(Line::default(), height.saturating_sub(1));
        return (std::iter::once(Line::from(spans)).chain(blank).collect(), x.map(|x| (x, 0)));
    }
    let chars: Vec<char> = edit.text.chars().collect();
    let mut rows: Vec<Range<usize>> = Vec::new();
    let mut start = 0;
    for line in edit.text.split('\n') {
        for range in wrap(line, width) {
            let end = start + line[range].chars().count();
            rows.push(start..end);
            start = end;
        }
        start += 1;
    }
    let at = rows.iter().rposition(|r| r.start <= edit.cursor).unwrap_or(0);
    let top = at.saturating_sub(height / 2).min(rows.len().saturating_sub(height));
    let before: String = chars[rows[at].start..edit.cursor.min(chars.len())].iter().collect();
    let lines = (0..height).map(|i| rows.get(top + i).map_or(Line::default(), |r| Line::from(piece(edit, &chars, r.clone()))));
    (lines.collect(), (edit.mode == Mode::Insert).then_some((before.width().min(width) as u16, (at - top) as u16)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(edit: &Edit, width: usize, height: usize) -> (Vec<String>, Option<(u16, u16)>) {
        let (lines, cursor) = edit_rows(edit, width, height, "nothing yet");
        (lines.iter().map(|l| l.to_string()).collect(), cursor)
    }

    #[test]
    fn long_text_wraps_and_scrolls_with_the_cursor() {
        let mut edit = Edit::long("one two three\n\nfour".into());
        assert_eq!(shown(&edit, 8, 5), (["one two ", "three", "", "four", ""].map(String::from).to_vec(), Some((4, 3))));
        assert_eq!(shown(&edit, 8, 2), (["", "four"].map(String::from).to_vec(), Some((4, 1))));
        edit.cursor = 8;
        assert_eq!(shown(&edit, 8, 5).1, Some((0, 1)));
        edit.cursor = 14;
        assert_eq!(shown(&edit, 8, 5).1, Some((0, 2)));
        assert_eq!(shown(&Edit::long(String::new()), 20, 3), (["nothing yet", "", ""].map(String::from).to_vec(), Some((0, 0))));
    }
}
