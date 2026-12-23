use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use super::branch_log::{BranchCols, branch_header, branch_row};
use super::cats::{draw_cat, draw_clean, sad_cat};
use super::github::check_line;
use super::lists::{icon_span, sync_color, tag_spans};
use super::millis;
use crate::app::{App, View};
use crate::ci::State;
use crate::config::ICONS;
use crate::diff::{LineKind, Mark};
use crate::theme::{self, *};

pub(super) fn title(app: &App) -> String {
    let path = app.tree().and_then(|t| t.selected()).map(|r| r.path.as_str()).unwrap_or_default();
    match (app.view, app.log.selected()) {
        (View::Log, Some(commit)) if app.log.open.is_some() => format!("{}  {path}", commit.short),
        (View::Log, _) => app.row_path().unwrap_or_default().to_string(),
        _ => path.to_string(),
    }
}

fn path_icon(path: &str) -> Span<'static> {
    icon_span(path.rsplit('/').next().unwrap_or(path))
}

pub(super) fn draw_diff(f: &mut Frame, app: &App, area: Rect) {
    if app.clean() {
        return draw_clean(f, app, area);
    }
    if app.grep_empty() {
        return draw_cat(f, sad_cat(millis()), &[" no matches"], area);
    }
    let num =|n: Option<u32>| n.map_or("    ".to_string(), |n| format!("{n:>4}"));
    let stats = StatWidths::of(&app.diff);
    let icons = app.config.on(&ICONS);
    let cols = BranchCols::of(app, area.width as usize);
    let first = app.scroll.min(app.diff.len());
    let (hunk, picked) = app.marked().unwrap_or_default();
    let picked = picked.unwrap_or_default();
    for y in hunk.clone().filter(|i| *i >= first).map(|i| (i - first) as u16).take_while(|y| *y < area.height) {
        let bg = if first + y as usize == hunk.start { UI } else { UI_FAINT };
        f.render_widget(Paragraph::new("").style(Style::new().bg(bg)), Rect { y: area.y + y, height: 1, ..area });
    }
    let lines: Vec<Line> = app.diff[first..]
        .iter()
        .enumerate()
        .take(area.height as usize)
        .map(|(i, l)| match l.kind {
            LineKind::Title => Line::styled(l.text.as_str(), Style::new().fg(TX2).add_modifier(Modifier::BOLD)),
            LineKind::Message => Line::styled(l.text.as_str(), Style::new().fg(TX)),
            LineKind::File => {
                let mut spans = if icons { vec![path_icon(&l.text)] } else { Vec::new() };
                spans.push(Span::styled(l.text.as_str(), Style::new().fg(BLUE).add_modifier(Modifier::BOLD)));
                if let (Some(a), Some(d)) = (l.old, l.new) {
                    spans.push(Span::styled(format!("  +{a}"), Style::new().fg(GREEN)));
                    spans.push(Span::styled(format!(" -{d}"), Style::new().fg(RED)));
                }
                Line::from(spans)
            }
            LineKind::Meta => {
                let (author, when) = l.text.split_once('\u{1f}').unwrap_or((&l.text, ""));
                let Some(c) = app.log.selected() else { return Line::default() };
                let mut spans = vec![Span::styled(format!("  {}  ", c.short), Style::new().fg(sync_color(c.sync)))];
                spans.extend(tag_spans(app, &c.id));
                spans.extend([
                    Span::styled(author, Style::new().fg(theme::author_color(author))),
                    Span::styled(format!("  {when}"), Style::new().fg(TX2)),
                ]);
                Line::from(spans)
            }
            LineKind::Check => {
                let (depth, state) = (l.file / 8, State::from_u32((l.file % 8) as u32));
                let (name, extra) = l.text.split_once('\u{1f}').unwrap_or((&l.text, ""));
                check_line(depth, state, [l.old, l.new].map(|t| t.unwrap_or(0) as i64), name, extra)
            }
            LineKind::Branch => branch_header(app),
            LineKind::LogRow => match app.branch_log.get(l.file) {
                Some(c) => branch_row(app, c, app.branch_graph.rows.get(l.file), area.width as usize, &cols),
                None => Line::default(),
            },
            LineKind::Subject => Line::styled(l.text.as_str(), Style::new().fg(TX).add_modifier(Modifier::BOLD)),
            LineKind::Stat => {
                let (a, d) = (l.old.unwrap_or(0), l.new.unwrap_or(0));
                let total = l.file == usize::MAX;
                let (margin, name) = l.text.split_at(2);
                let mut spans = vec![
                    if icons && !total { path_icon(name.trim_end()) } else { Span::raw(margin) },
                    Span::styled(name, Style::new().fg(if total { TX2 } else { TX })),
                    Span::styled(format!("  {:>w$}", format!("+{a}"), w = stats.add_width), Style::new().fg(GREEN)),
                    Span::styled(format!(" {:<w$}", format!("-{d}"), w = stats.del_width), Style::new().fg(RED)),
                ];
                if !total {
                    let used = l.text.chars().count() + 3 + stats.add_width + stats.del_width + 2;
                    let room = (area.width as usize).saturating_sub(used + 2).max(1) as u32;
                    let room = room.min(60);
                    let scale = |n: u32| (n * room).div_ceil(stats.most);
                    spans.push(Span::raw("  "));
                    spans.push(Span::styled("━".repeat(scale(a) as usize), Style::new().fg(GREEN)));
                    spans.push(Span::styled("━".repeat(scale(d) as usize), Style::new().fg(RED)));
                }
                Line::from(spans)
            }
            LineKind::Hunk if hunk.contains(&(first + i)) => Line::styled(l.text.as_str(), Style::new().fg(TX).bg(UI)),
            LineKind::Info | LineKind::Hunk => Line::styled(l.text.as_str(), Style::new().fg(TX2)),
            LineKind::Context | LineKind::Add | LineKind::Del => {
                let plain = if hunk.contains(&(first + i)) { UI_FAINT } else { PANEL };
                let (sign, fg, bg, word_bg) = match (l.mark, l.kind) {
                    (Some(Mark::Added), _) => ("▎", GREEN, plain, plain),
                    (Some(Mark::Changed), _) => ("▎", YELLOW, plain, plain),
                    (Some(Mark::Removed), _) => ("▁", RED, plain, plain),
                    (None, LineKind::Add) => ("+", GREEN, ADD_BG, ADD_WORD_BG),
                    (None, LineKind::Del) => ("-", RED, DEL_BG, DEL_WORD_BG),
                    _ => (" ", TX, plain, plain),
                };
                let gutter = match first + i {
                    i if picked.contains(&i) => Style::new().fg(TAG).bg(TAG_BG),
                    i if hunk.contains(&i) => Style::new().fg(TX).bg(UI),
                    _ => Style::new().fg(TX2),
                };
                let mut spans = vec![
                    Span::styled(format!("{} {} ", num(l.old), num(l.new)), gutter),
                    Span::styled(sign, Style::new().fg(fg)),
                ];
                let found = match (&app.search, app.view) {
                    (Some(s), View::Status) => crate::search::find(&l.text, &s.input.text),
                    _ => Vec::new(),
                };
                spans.extend(code_spans(&l.text, app.line_highlights(l).unwrap_or_default(), l.emph.as_ref(), word_bg, &found));
                if l.unended && l.kind.is_change() {
                    spans.push(Span::styled("  no newline at the end", Style::new().fg(TX2)));
                }
                Line::from(spans).style(Style::new().bg(bg))
            }
        })
        .collect();
    f.render_widget(Paragraph::new(lines), area);
}

fn code_spans<'a>(
    text: &'a str,
    highlights: &[(usize, usize, Style)],
    emph: Option<&std::ops::Range<usize>>,
    word_bg: Color,
    found: &[std::ops::Range<usize>],
) -> Vec<Span<'a>> {
    let mut cuts = vec![0, text.len()];
    for r in found {
        cuts.extend([r.start, r.end]);
    }
    for &(start, end, _) in highlights {
        cuts.extend([start, end]);
    }
    if let Some(r) = emph {
        cuts.extend([r.start, r.end]);
    }
    cuts.retain(|&c| c <= text.len() && text.is_char_boundary(c));
    cuts.sort_unstable();
    cuts.dedup();
    cuts.windows(2)
        .map(|w| {
            let (start, end) = (w[0], w[1]);
            let style = highlights
                .iter()
                .rev()
                .find(|(s, e, _)| *s <= start && end <= *e)
                .map_or(Style::new().fg(TX), |(_, _, style)| *style);
            let style = if emph.is_some_and(|r| r.start <= start && end <= r.end) { style.bg(word_bg) } else { style };
            let style = if found.iter().any(|r| r.start <= start && end <= r.end) { style.fg(BLACK).bg(YELLOW) } else { style };
            let piece = &text[start..end];
            if piece.contains('\t') { Span::styled(piece.replace('\t', "    "), style) } else { Span::styled(piece, style) }
        })
        .collect()
}

struct StatWidths {
    add_width: usize,
    del_width: usize,
    most: u32,
}

impl StatWidths {
    fn of(lines: &[crate::diff::DiffLine]) -> Self {
        let stats: Vec<(u32, u32)> = lines
            .iter()
            .take_while(|l| l.kind != LineKind::File)
            .filter(|l| l.kind == LineKind::Stat)
            .map(|l| (l.old.unwrap_or(0), l.new.unwrap_or(0)))
            .collect();
        StatWidths {
            add_width: stats.iter().map(|s| s.0.to_string().len() + 1).max().unwrap_or(0),
            del_width: stats.iter().map(|s| s.1.to_string().len() + 1).max().unwrap_or(0),
            most: stats.iter().filter(|s| s.0 + s.1 > 0).map(|s| s.0 + s.1).max().unwrap_or(1).max(1),
        }
    }
}
