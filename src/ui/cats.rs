use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use super::millis;
use crate::app::{App, MILK};
use crate::theme::*;

pub(super) const VERSION: &str = concat!(" v", env!("CARGO_PKG_VERSION"));

pub(super) fn draw_clean(f: &mut Frame, app: &App, area: Rect) {
    let lines = match app.cat.as_ref().and_then(|c| c.milk) {
        Some(start) => milk_cat(start.elapsed().as_millis()),
        None => sleepy_cat(millis()),
    };
    draw_cat(f, lines, &[" all clean", VERSION], area);
}

pub(super) fn draw_cat(f: &mut Frame, mut lines: Vec<Line<'static>>, text: &[&'static str], area: Rect) {
    lines.push(Line::default());
    lines.extend(text.iter().map(|t| Line::styled(*t, Style::new().fg(TX2))));
    let width = 16;
    let height = lines.len() as u16;
    let x = area.x + area.width.saturating_sub(width) / 2;
    let y = area.y + area.height.saturating_sub(height) / 2;
    f.render_widget(Paragraph::new(lines), Rect { x, y, width: width.min(area.width), height: height.min(area.height) });
}

pub(super) fn sleepy_cat(now: u128) -> Vec<Line<'static>> {
    const CAT: [&str; 4] = [r"  /\_/\   ", r" ( -.- )  ", r" /  ^  \  ", r"(_/   \_)"];
    const ZS: [(usize, &str); 3] = [(2, "         z"), (1, "           z"), (0, "             Z")];
    let tick = (now / 450) as usize;
    let mut lines = vec![Line::default(); 3];
    for (i, &(row, z)) in ZS.iter().enumerate() {
        if i < tick % 5 {
            lines[row] = Line::styled(z, Style::new().fg(if i == 2 { CYAN } else { TX2 }));
        }
    }
    let tail = if tick % 4 < 2 { "~ " } else { "_/" };
    for (i, row) in CAT.iter().enumerate() {
        let mut spans = vec![Span::styled(*row, Style::new().fg(TX))];
        if i == CAT.len() - 1 {
            spans.push(Span::styled(tail, Style::new().fg(TX)));
        }
        lines.push(Line::from(spans));
    }
    lines
}

pub(super) fn sad_cat(now: u128) -> Vec<Line<'static>> {
    let rain = if (now / 300).is_multiple_of(2) { "   ' ' '" } else { "    ' ' '" };
    let cat = Style::new().fg(TX);
    vec![
        Line::styled("   .---.", Style::new().fg(TX2)),
        Line::styled("  (     )", Style::new().fg(TX2)),
        Line::styled(rain, Style::new().fg(CYAN)),
        Line::styled(r"  /\_/\", cat),
        Line::styled(r" ( ;_; )", cat),
        Line::styled(r" /  ^  \", cat),
        Line::styled(r"(_/   \_)__", cat),
    ]
}

pub(super) fn github_cat() -> Vec<Line<'static>> {
    const MARK: [&str; 6] = [
        r"  .--------.  ",
        r" / /\____/\ \ ",
        r"| |        | |",
        r"|  \_    _/  |",
        r" \ ~_|  |   / ",
        r"  '--'  '--'  ",
    ];
    MARK.map(|row| Line::styled(row, Style::new().fg(TX))).to_vec()
}

fn milk_cat(elapsed: u128) -> Vec<Line<'static>> {
    let milk = 3 - (elapsed * 4 / MILK.as_millis()).min(3) as usize;
    let lapping = milk > 0 && (elapsed / 450) % 3 == 2;
    let cat = Style::new().fg(TX);
    let mut lines = vec![Line::default(); 3];
    lines.push(Line::from(vec![
        Span::styled(r"  /\_/\   ", cat),
        Span::styled(if lapping { "lap" } else { "" }, Style::new().fg(CYAN)),
    ]));
    lines.push(Line::styled(if lapping { r" ( -w- )" } else { r" ( ^.^ )" }, cat));
    lines.push(Line::from(vec![
        Span::styled(r" /  ^  \ .", cat),
        Span::styled(format!("{:<3}", "~".repeat(milk)), Style::new().fg(TX)),
        Span::styled(".", cat),
    ]));
    lines.push(Line::styled(r"(_/   \_)\___/", cat));
    lines
}
