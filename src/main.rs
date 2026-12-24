mod app;
mod avatar;
mod ci;
mod clipboard;
mod config;
mod diff;
mod edit;
mod format;
mod gh;
mod git;
mod github;
mod graph;
mod highlight;
mod history;
mod icons;
mod logs;
mod palette;
mod picker;
mod popup;
mod scrollbar;
mod search;
mod text;
mod theme;
mod themes;
mod tree;
mod ui;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use anyhow::Result;
use crossterm::event::{self, Event, KeyEventKind};
use crossterm::execute;
use crossterm::style::Print;
use crossterm::terminal::{BeginSynchronizedUpdate, EndSynchronizedUpdate, EnterAlternateScreen, enable_raw_mode};
use ratatui::style::Color;
use ratatui::{DefaultTerminal, Frame};

use app::App;
use git::Repo;
use picker::Picker;

const MOUSE_ON: &str = "\x1b[?1002h\x1b[?1006h";
const MOUSE_OFF: &str = "\x1b[?1006l\x1b[?1002l";
static CURSOR_TINTED: AtomicBool = AtomicBool::new(false);

fn main() -> Result<()> {
    let mut terminal = ratatui::init();
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = report(false);
        hook(info);
    }));
    report(true)?;
    let result = start(&mut terminal);
    report(false)?;
    ratatui::restore();
    result
}

fn tint_cursor(color: Option<Color>) -> std::io::Result<()> {
    let tinted = CURSOR_TINTED.swap(color.is_some(), Ordering::Relaxed);
    match color {
        Some(color) => execute!(std::io::stdout(), Print(format!("\x1b]12;{color}\x07"))),
        None if tinted => execute!(std::io::stdout(), Print("\x1b]112\x07")),
        None => Ok(()),
    }
}

fn report(on: bool) -> std::io::Result<()> {
    if !on {
        tint_cursor(None)?;
    }
    match on {
        true => execute!(std::io::stdout(), event::EnableFocusChange, Print(MOUSE_ON)),
        false => execute!(std::io::stdout(), event::DisableFocusChange, Print(MOUSE_OFF)),
    }
}

fn outside<T>(terminal: &mut DefaultTerminal, task: impl FnOnce() -> T) -> Result<T> {
    report(false)?;
    ratatui::restore();
    terminal.show_cursor()?;
    let result = task();
    enable_raw_mode()?;
    execute!(std::io::stdout(), EnterAlternateScreen)?;
    report(true)?;
    terminal.resize(terminal.size()?.into())?;
    Ok(result)
}

fn start(terminal: &mut DefaultTerminal) -> Result<()> {
    let app = App::new();
    if app.is_ok() || Repo::found() {
        return run(terminal, &mut app?);
    }
    let Some(dir) = pick(terminal)? else { return Ok(()) };
    std::env::set_current_dir(dir)?;
    run(terminal, &mut App::new()?)
}

fn once() -> bool {
    std::env::args().any(|a| a == "--once")
}

fn draw(terminal: &mut DefaultTerminal, render: impl FnOnce(&mut Frame)) -> Result<()> {
    execute!(std::io::stdout(), BeginSynchronizedUpdate)?;
    terminal.draw(render)?;
    execute!(std::io::stdout(), EndSynchronizedUpdate)?;
    Ok(())
}

fn pick(terminal: &mut DefaultTerminal) -> Result<Option<PathBuf>> {
    let mut picker = Picker::new(std::env::current_dir()?);
    tint_cursor(picker.theme.cursor)?;
    let once = once();
    loop {
        picker.poll();
        draw(terminal, |f| ui::draw_picker(f, &mut picker))?;
        if once {
            return Ok(None);
        }
        if event::poll(Duration::from_millis(100))? {
            match event::read()? {
                Event::Key(key) if key.kind != KeyEventKind::Release => picker.key(key),
                Event::Mouse(mouse) => picker.mouse(mouse),
                _ => {}
            }
        }
        if let Some(done) = picker.done.take() {
            return Ok(done);
        }
    }
}

fn run(terminal: &mut DefaultTerminal, app: &mut App) -> Result<()> {
    let once = once();
    let mut requested = false;
    let mut cursor = None;
    while !app.quit {
        app.sync_diff();
        if cursor != app.theme.cursor {
            cursor = app.theme.cursor;
            tint_cursor(cursor)?;
        }
        draw(terminal, |f| ui::draw(f, app))?;
        if app.finish_loading() {
            continue;
        }
        if once {
            break;
        }
        if !std::mem::replace(&mut requested, true) {
            app.request_avatars();
        }
        let background = app.job.is_some() || app.pushing.is_some() || app.stats_pending() || app.clean() || app.sad() || app.github.busy() || app.index_busy() || app.search_pending();
        let busy = app.highlight.is_pending() || app.avatars.is_pending() || app.walking() || app.flash.is_some() || background;
        let wait = Duration::from_millis(if background && app.flash.is_none() { 80 } else { 10 });
        let wait = match app.settling() {
            Some(left) if busy => wait.min(left),
            Some(left) => left,
            None => wait,
        };
        let mut ready = (!busy && app.settling().is_none()) || event::poll(wait.max(Duration::from_millis(1)))?;
        while ready && !app.quit {
            match event::read()? {
                Event::Key(key) if key.kind != KeyEventKind::Release => app.key(key),
                Event::Mouse(mouse) => app.mouse(mouse),
                Event::FocusGained => {
                    app.avatars.refocus();
                    app.refresh();
                }
                _ => {}
            }
            ready = event::poll(Duration::ZERO)?;
        }
        app.highlight.drain();
        app.avatars.drain();
        app.avatars.transmit(&mut std::io::stdout())?;
        app.poll_job();
        if std::mem::take(&mut app.github.login) {
            let done = outside(terminal, gh::login)?.is_ok_and(|status| status.success());
            cursor = None;
            app.avatars.start_over();
            app.github.retry();
            app.refresh();
            if !done {
                app.error = Some("gh auth login didn't finish".into());
            }
        }
    }
    app.finish_index();
    app.avatars.clear(&mut std::io::stdout())?;
    Ok(())
}
