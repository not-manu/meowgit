mod app;
mod avatar;
mod ci;
mod diff;
mod edit;
mod git;
mod graph;
mod highlight;
mod palette;
mod picker;
mod popup;
mod search;
mod theme;
mod tree;
mod ui;

use std::path::PathBuf;
use std::time::Duration;

use anyhow::Result;
use crossterm::event::{self, Event, KeyEventKind};
use crossterm::execute;
use crossterm::style::Print;
use crossterm::terminal::{BeginSynchronizedUpdate, EndSynchronizedUpdate};
use ratatui::{DefaultTerminal, Frame};

use app::App;
use git::Repo;
use picker::Picker;

const MOUSE_ON: &str = "\x1b[?1000h\x1b[?1006h";
const MOUSE_OFF: &str = "\x1b[?1006l\x1b[?1000l";

fn main() -> Result<()> {
    let mut terminal = ratatui::init();
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = execute!(std::io::stdout(), event::DisableFocusChange, Print(MOUSE_OFF));
        hook(info);
    }));
    execute!(std::io::stdout(), event::EnableFocusChange, Print(MOUSE_ON))?;
    let result = start(&mut terminal);
    execute!(std::io::stdout(), event::DisableFocusChange, Print(MOUSE_OFF))?;
    ratatui::restore();
    result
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
    while !app.quit {
        app.sync_diff();
        draw(terminal, |f| ui::draw(f, app))?;
        if app.finish_loading() {
            continue;
        }
        if once {
            break;
        }
        let background = app.job.is_some() || app.pushing.is_some() || app.stats_pending() || app.clean() || app.sad() || app.ci.busy() || app.index_busy() || app.search_pending();
        let busy = app.highlight.is_pending() || app.avatars.is_pending() || background;
        let wait = Duration::from_millis(if background { 80 } else { 10 });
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
                Event::FocusGained => app.refresh(),
                _ => {}
            }
            ready = event::poll(Duration::ZERO)?;
        }
        app.highlight.drain();
        app.avatars.drain();
        app.avatars.transmit(&mut std::io::stdout())?;
        app.poll_job();
    }
    Ok(())
}
