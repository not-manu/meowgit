use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use super::lists::{ci_spans, commit_line, tag_spans, track_text};
use super::spans_width;
use crate::app::App;
use crate::format::ago;
use crate::git::Commit;
use crate::theme::{self, *};

const BAR: usize = 10;

pub(super) struct BranchCols {
    name: usize,
    files: usize,
    add: usize,
    del: usize,
    most: u32,
    graph: usize,
    wide: bool,
}

impl BranchCols {
    pub(super) fn of(app: &App, width: usize) -> Self {
        let stats = || app.branch_log.iter().filter_map(|c| app.branch_stats.get(&c.id));
        let digits = |n: u32| n.to_string().len() + 1;
        let mut cols = BranchCols {
            name: app.branch_log.iter().map(|c| who(c).0.width() + who(c).1.len()).max().unwrap_or(0),
            files: stats().map(|s| files_text(s.files).len()).max().unwrap_or(0),
            add: stats().map(|s| digits(s.adds)).max().unwrap_or(0),
            del: stats().map(|s| digits(s.dels)).max().unwrap_or(0),
            most: stats().map(|s| s.adds + s.dels).max().unwrap_or(1).max(1),
            graph: app.branch_graph.rows.iter().map(Vec::len).max().unwrap_or(0).min(width / 4),
            wide: false,
        };
        cols.wide = cols.subject(width) >= 24;
        cols
    }

    fn right(&self) -> usize {
        self.name + 2 + self.files + 2 + self.add + 1 + self.del + 2 + BAR + 2 + 3
    }

    fn subject(&self, width: usize) -> usize {
        width.saturating_sub(2 + self.graph + 1 + self.right() + 4)
    }
}

fn files_text(n: u32) -> String {
    if n == 1 { "1 file".into() } else { format!("{n} files") }
}

fn who(c: &Commit) -> (String, String) {
    let co = c.message.lines().filter(|l| l.to_ascii_lowercase().starts_with("co-authored-by:")).count();
    let mut used = 0;
    let name: String = c.author.chars().take_while(|ch| { used += ch.width().unwrap_or(0); used <= 18 }).collect();
    (name, if co > 0 { format!(" +{co}") } else { String::new() })
}

pub(super) fn branch_row<'a>(app: &'a App, c: &'a Commit, row: Option<&'a Vec<(char, usize)>>, width: usize, cols: &BranchCols) -> Line<'a> {
    if !cols.wide {
        return commit_line(app, c, row, width + 2, "");
    }
    let graph = &row.map_or(&[][..], |r| r.as_slice())[..row.map_or(0, |r| r.len().min(cols.graph))];
    let stat = app.branch_stats.get(&c.id);
    let (ci, tags) = (ci_spans(app, &c.id), tag_spans(app, &c.id));
    let room = cols.subject(width).saturating_sub(spans_width(&ci) + spans_width(&tags));
    let mut used = 0;
    let subject: String = c.subject.chars().take_while(|ch| { used += ch.width().unwrap_or(0); used <= room }).collect();
    let pad = room - subject.width();
    let (name, co) = who(c);
    let name_pad = cols.name - name.width() - co.len();
    let mut spans = vec![Span::raw("  ")];
    spans.extend(graph.iter().map(|&(ch, lane)| Span::styled(ch.to_string(), Style::new().fg(theme::lane_color(lane)))));
    spans.push(Span::raw(" ".repeat(cols.graph - graph.len())));
    spans.extend(ci);
    spans.push(Span::raw(" "));
    spans.extend(tags);
    spans.extend([
        Span::styled(subject, Style::new().fg(TX)),
        Span::raw(" ".repeat(pad + 4)),
        Span::styled(name, Style::new().fg(theme::author_color(&c.author))),
        Span::styled(co, Style::new().fg(TX2)),
        Span::raw(" ".repeat(name_pad + 2)),
    ]);
    match stat {
        Some(s) if s.files > 0 => {
            let total = s.adds + s.dels;
            let len = if total == 0 { 0 } else { ((BAR as f64) * (total as f64).ln_1p() / (cols.most as f64).ln_1p()).ceil() as usize };
            let green = if total == 0 { 0 } else { (len * s.adds as usize).div_ceil(total as usize).min(len) };
            spans.extend([
                Span::styled(format!("{:<w$}", files_text(s.files), w = cols.files), Style::new().fg(TX2)),
                Span::styled(format!("  {:>w$}", format!("+{}", s.adds), w = cols.add), Style::new().fg(if s.adds > 0 { GREEN } else { TX2 })),
                Span::styled(format!(" {:>w$}", format!("-{}", s.dels), w = cols.del), Style::new().fg(if s.dels > 0 { RED } else { TX2 })),
                Span::raw("  "),
                Span::styled("━".repeat(green), Style::new().fg(GREEN)),
                Span::styled("━".repeat(len - green), Style::new().fg(RED)),
                Span::styled("─".repeat(BAR - len), Style::new().fg(UI)),
            ]);
        }
        Some(_) => spans.push(Span::styled(format!("{:<w$}", "merge", w = cols.files + 2 + cols.add + 1 + cols.del + 2 + BAR), Style::new().fg(TX2))),
        None => spans.push(Span::raw(" ".repeat(cols.files + 2 + cols.add + 1 + cols.del + 2 + BAR))),
    }
    spans.push(Span::styled(format!("  {:>3}", ago(c.time)), Style::new().fg(TX2)));
    Line::from(spans)
}

pub(super) fn branch_header(app: &App) -> Line<'_> {
    let Some(b) = app.branches.get(app.branch_sel) else { return Line::default() };
    let mut spans = vec![Span::styled(format!("  {}", b.name), Style::new().fg(BLUE).add_modifier(Modifier::BOLD))];
    if let Some((ahead, behind)) = b.track {
        spans.push(Span::styled(
            if ahead == 0 && behind == 0 { "  ✓".to_string() } else { format!(" {}", track_text(b.track)) },
            Style::new().fg(if behind > 0 { YELLOW } else { GREEN }),
        ));
    }
    if b.current {
        spans.push(Span::styled("  checked out", Style::new().fg(TX2)));
    }
    spans.push(Span::styled(format!("  ·  {}{} commits  ·  {}", app.branch_log.len(), if app.branch_done { "" } else { "+" }, ago(b.time)), Style::new().fg(TX2)));
    Line::from(spans)
}
