use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use unicode_width::UnicodeWidthStr;

use super::draw_rows;
use super::github::{WIDE, state_glyph};
use super::logs::spans_of;
use crate::app::App;
use crate::format::ago;
use crate::markdown::{Fill, Ink, Row};
use crate::text::fit;
use crate::theme::{self, *};
use crate::threads::{Kind, Phase, Threads};

pub(super) fn draw_list(f: &mut Frame, threads: &Threads, cursor: Color, area: Rect, top: usize) {
    let width = area.width as usize;
    let digits = threads.items.iter().map(|t| t.number).max().unwrap_or(0).to_string().len();
    let author = threads.items.iter().map(|t| t.author.width()).max().unwrap_or(0).min(14);
    let mut lines: Vec<Line> = Vec::new();
    for (i, t) in threads.items.iter().enumerate().skip(top).take(area.height as usize) {
        let mut spans = vec![Span::raw("  ")];
        if threads.kind == Kind::Pr {
            spans.extend([t.check.map_or(Span::raw(" "), state_glyph), Span::raw(" ")]);
        }
        let quiet = t.phase.ended() || t.phase == Phase::Draft;
        spans.push(Span::styled(format!("{:>digits$} ", t.number), ink(t.phase.ink(), "")));
        let who = match width >= WIDE {
            true => fit(&t.author, author),
            false => fit(&theme::initials(&t.author), 2),
        };
        let time = format!("{:>4}", ago(t.time));
        let note = if t.phase == Phase::Draft { "draft " } else { "" };
        let used = spans.iter().map(Span::width).sum::<usize>() + note.len() + 2 + who.width() + time.len() + 1;
        spans.extend([
            Span::styled(note, Style::new().fg(TX2)),
            Span::styled(fit(&t.title, width.saturating_sub(used)), Style::new().fg(if quiet { TX2 } else { TX })),
            Span::raw("  "),
            Span::styled(who, Style::new().fg(theme::author_color(&t.author))),
            Span::styled(time, Style::new().fg(TX2)),
        ]);
        let line = Line::from(spans);
        lines.push(if i == threads.sel { line.style(Style::new().bg(cursor)) } else { line });
    }
    if lines.len() < area.height as usize && threads.unlisted > 0 {
        lines.push(Line::styled(format!("  {} older ones on github", threads.unlisted), Style::new().fg(TX2)));
    }
    f.render_widget(Paragraph::new(lines), area);
}

pub(super) fn draw_page(f: &mut Frame, app: &App, rows: &[Row], area: Rect) {
    let lines: Vec<Line> = rows
        .iter()
        .skip(app.scroll)
        .take(area.height as usize)
        .map(|row| {
            let mut spans: Vec<Span> = row.spans.iter().map(|(text, kind)| if let Ink::Check(state) = kind { state_glyph(*state) } else { Span::styled(text.as_str(), ink(*kind, text)) }).collect();
            if let (Some(code), Some((text, _))) = (&row.code, row.spans.last())
                && let Some(marks) = code.key.and_then(|key| app.highlight.get(key)?.get(code.line))
            {
                let style = |at: usize| marks.iter().rev().find(|(start, end, _)| (*start..*end).contains(&at)).map_or(Style::new().fg(TX), |(_, _, style)| *style);
                spans.pop();
                spans.extend(spans_of(text.char_indices().map(|(i, ch)| (ch, style(code.start + i)))));
            }
            Line::from(spans).style(match row.fill {
                Fill::None => Style::new(),
                Fill::Head => Style::new().bg(UI_FAINT),
                Fill::Code => Style::new().bg(BLACK),
            })
        })
        .collect();
    draw_rows(f, lines, area);
}

fn ink(ink: Ink, text: &str) -> Style {
    let style = Style::new();
    match ink {
        Ink::Text | Ink::Check(_) => style.fg(TX),
        Ink::Dim => style.fg(TX2),
        Ink::Bold => style.fg(TX).bold(),
        Ink::Italic => style.fg(TX).italic(),
        Ink::Strike => style.fg(TX2).add_modifier(Modifier::CROSSED_OUT),
        Ink::Code => style.fg(CYAN),
        Ink::Link | Ink::Open => style.fg(BLUE),
        Ink::Author => style.fg(theme::author_color(text)),
        Ink::Merged => style.fg(PURPLE),
        Ink::Label => style.fg(TAB).bg(UI),
        Ink::Added => style.fg(GREEN),
        Ink::Removed => style.fg(RED),
    }
}
