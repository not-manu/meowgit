use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use super::branch_log::{BranchCols, branch_header, branch_row};
use super::cats::{draw_cat, draw_clean, sad_cat};
use super::github::check_line;
use super::lists::{found_spans, found_style, icon_span, sync_color, tag_spans};
use super::{beside_bar, draw_scrollbar, millis, rows};
use crate::app::{App, View};
use crate::ci::State;
use crate::config::ICONS;
use crate::diff::{DiffLine, LineKind, Mark, Source};
use crate::scrollbar::mark_rows;
use crate::icons;
use crate::theme::{self, *};

pub(super) fn title(app: &App) -> Line<'_> {
    let Some(row) = app.tree().and_then(|t| t.selected()) else {
        return Line::from(heading(None, app.row_path().filter(|_| app.view == View::Log).unwrap_or_default()));
    };
    let icon = app.config.on(&ICONS).then(|| match row.is_dir() {
        true => Span::styled(format!("{} ", icons::folder(row.expanded)), Style::new().fg(BLUE)),
        false => path_icon(&row.path),
    });
    let commit = app.log.selected().filter(|_| app.view == View::Log);
    let mut spans: Vec<Span> = commit.map(|c| Span::styled(format!("{}  ", c.short), Style::new().fg(TX2))).into_iter().collect();
    if !row.path.is_empty() {
        spans.extend(heading(icon, &row.path));
    }
    if let Some(label) = app.staged_label().filter(|_| app.view == View::Status) {
        let gap = if spans.is_empty() { "" } else { "  " };
        spans.extend([Span::raw(gap), Span::styled(label, Style::new().fg(TX2))]);
    }
    Line::from(spans)
}

const HEADING: Style = Style::new().fg(BLUE).add_modifier(Modifier::BOLD);

fn heading<'a>(icon: Option<Span<'a>>, path: &'a str) -> Vec<Span<'a>> {
    icon.into_iter().chain([Span::styled(path, HEADING)]).collect()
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
    let bar = area;
    let area = beside_bar(area);
    let stats = StatWidths::of(&app.diff);
    let icons = app.config.on(&ICONS);
    let cols = BranchCols::of(app, area.width as usize);
    let first = app.scroll.min(app.diff.len());
    let (hunk, picked) = app.marked();
    let found = |i: usize, l: &DiffLine, text: &str, style: Style| found_spans(text, app.found_in(l), style, app.matches.on_line(first + i));
    f.render_widget(Paragraph::new("").style(Style::new().bg(UI_FAINT)), rows(&hunk, first, area));
    let lines: Vec<Line> = app.diff[first..]
        .iter()
        .enumerate()
        .take(area.height as usize)
        .map(|(i, l)| match l.kind {
            LineKind::Message => Line::from(found(i, l, &l.text, Style::new().fg(TX))),
            LineKind::File => {
                let mut spans: Vec<Span> = icons.then(|| path_icon(&l.text)).into_iter().collect();
                spans.extend(found(i, l, &l.text, HEADING));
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
                spans.extend(found(i, l, author, Style::new().fg(theme::author_color(author))));
                spans.push(Span::styled(format!("  {when}"), Style::new().fg(TX2)));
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
            LineKind::Subject => Line::from(found(i, l, &l.text, Style::new().fg(TX).add_modifier(Modifier::BOLD))),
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
            LineKind::Hunk => Line::default(),
            LineKind::Info => Line::styled(l.text.as_str(), Style::new().fg(TX2)),
            LineKind::Context | LineKind::Rest | LineKind::Add | LineKind::Del => {
                let plain = if hunk.contains(&(first + i)) { UI_FAINT } else { PANEL };
                let (sign, fg, bg, word_bg) = match (l.mark, l.kind) {
                    (Some(Mark::Added | Mark::Replaced), _) => ("▎", GREEN, plain, plain),
                    (Some(Mark::Removed), _) => ("▁", RED, plain, plain),
                    (None, LineKind::Add) => ("+", GREEN, ADD_BG, ADD_WORD_BG),
                    (None, LineKind::Del) => ("-", RED, DEL_BG, DEL_WORD_BG),
                    _ => (" ", TX, plain, plain),
                };
                let gutter = match first + i {
                    i if picked.contains(&i) => Style::new().fg(TAG).bg(TAG_BG),
                    i if app.matches.on_line(i).is_some() => Style::new().fg(ORANGE).bg(if hunk.contains(&i) { UI } else { bg }),
                    i if hunk.contains(&i) => Style::new().fg(TX).bg(UI),
                    _ => Style::new().fg(TX2),
                };
                let cut = if l.mark == Some(Mark::Replaced) { "▔" } else { "" };
                let number = l.new.map_or(String::new(), |n| n.to_string());
                let mut spans = vec![
                    Span::styled(sign, gutter.fg(fg)),
                    Span::styled(cut, gutter.fg(RED)),
                    Span::styled(format!("{number:>w$} ", w = 4 - cut.chars().count()), gutter),
                    Span::raw(" "),
                ];
                let hits = crate::search::find(&l.text, app.found_in(l));
                spans.extend(code_spans(&l.text, app.line_highlights(l).unwrap_or_default(), l.emph.as_ref(), word_bg, &hits, app.matches.on_line(first + i)));
                if l.unended && l.old.is_some() != l.new.is_some() {
                    spans.push(Span::styled("  no newline at the end", Style::new().fg(TX2)));
                }
                Line::from(spans).style(Style::new().bg(bg))
            }
        })
        .collect();
    f.render_widget(Paragraph::new(lines), area);
    for at in rows(&picked, first, area).positions() {
        let cell = &mut f.buffer_mut()[at];
        if ![TAG_BG, YELLOW, ORANGE].contains(&cell.bg) {
            cell.bg = UI_2;
        }
    }
    f.render_widget(Paragraph::new(change_marks(app, bar.height as usize)), Rect { x: bar.right(), width: 1, ..bar });
    draw_scrollbar(f, Rect { width: bar.width + 2, ..bar }, first, app.diff.len());
}

fn change_marks(app: &App, height: usize) -> Vec<Line<'static>> {
    let mut source = app.diff.iter().filter(|l| l.is_source()).map(|l| change(app, l));
    let first = source.next().flatten();
    if app.view != View::Status || app.diff.len() <= height || (first.is_some() && source.all(|c| c == first)) {
        return Vec::new();
    }
    let changes = app.diff.iter().enumerate().filter_map(|(i, l)| Some((i, change(app, l)?)));
    let color = |mark| match mark {
        (true, true) => ADD_BAR,
        (true, false) => DEL_BAR,
        (false, true) => ADD_WORD_BG,
        (false, false) => DEL_WORD_BG,
    };
    mark_rows(app.diff.len(), height, changes).into_iter().map(|mark| mark.map_or(Line::default(), |mark| Line::styled("┃", Style::new().fg(color(mark))))).collect()
}

fn change(app: &App, line: &DiffLine) -> Option<(bool, bool)> {
    let added = match (line.mark, line.kind) {
        (Some(Mark::Removed), _) | (None, LineKind::Del) => false,
        (Some(_), _) | (None, LineKind::Add) => true,
        _ => return None,
    };
    let unstaged = line.mark.is_none() && app.files.get(line.file).is_none_or(|f| f.source != Source::Staged);
    Some((unstaged, added))
}

fn code_spans<'a>(
    text: &'a str,
    highlights: &[(usize, usize, Style)],
    emph: Option<&std::ops::Range<usize>>,
    word_bg: Color,
    found: &[std::ops::Range<usize>],
    current: Option<usize>,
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
            let style = found.iter().find(|r| r.start <= start && end <= r.end).map_or(style, |r| found_style(style, r.start, current));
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
    fn of(lines: &[DiffLine]) -> Self {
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
