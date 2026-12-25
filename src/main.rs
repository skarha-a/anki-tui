#[macro_use]
mod lang;

mod anki_backend;
mod db;
mod media_import;
mod media_view;
mod models;
mod scheduler;
mod sync;
mod ui;

use anyhow::{Context, Result};
use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use crossterm::execute;
use ratatui::DefaultTerminal;
use std::io::stdout;
use std::time::Duration;

use crate::db::Store;
use crate::scheduler::Scheduler;
use crate::ui::window::{enter_terminal, leave_terminal, show_here, take_here, wipe, Target};
use crate::ui::{App, PendingExternal, Screen};

fn main() -> Result<()> {
    lang::follow();
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if let Some(target) = Target::parse(&arguments) {
        return ui::window::run(target);
    }
    let store = Store::open_default().context("failed to open collection database")?;
    let scheduler = Scheduler::new();
    let mut app = App::new(store, scheduler).map_err(|error| {
        let text = format!("{error:#}");
        if text.contains("already open") || text.contains("locked") {
            anyhow::anyhow!(tr!(
                "Anki è aperto e sta usando la collezione: chiudilo e rilancia anki-tui",
                "Anki is open and is using the collection: close it and start anki-tui again"
            ))
        } else {
            error
        }
    })?;

    let mut terminal = enter_terminal();
    // Query Kitty/Sixel/etc. once; may briefly touch stdin before the event loop.
    app.media.init_picker();
    app.start_automatic_sync();
    let result = run(&mut terminal, &mut app);
    app.media.reset();
    anki_backend::shutdown();
    leave_terminal();
    if let Some(error) = app.take_exit_sync_error() {
        eprintln!("{error}");
    }
    result
}

fn run(terminal: &mut DefaultTerminal, app: &mut App) -> Result<()> {
    loop {
        app.poll_sync()?;
        app.tick()?;
        if app.should_quit {
            break;
        }

        if app.pending_external != PendingExternal::None {
            let action = std::mem::replace(&mut app.pending_external, PendingExternal::None);
            run_external(terminal, app, action)?;
            continue;
        }

        if let Some(target) = take_here() {
            app.media.reset();
            *terminal = show_here(target)?;
            app.repaint = true;
        }

        let repaint = std::mem::take(&mut app.repaint);
        if repaint {
            // Shown in one go by terminals that support synchronized updates.
            execute!(stdout(), crossterm::terminal::BeginSynchronizedUpdate)?;
            wipe(terminal)?;
        }
        let drawn = terminal.draw(|frame| ui::draw(frame, app)).map(|_| ());
        if repaint {
            execute!(stdout(), crossterm::terminal::EndSynchronizedUpdate)?;
        }
        drawn?;

        // Take everything already queued (mouse moves come in bursts), then draw once.
        let mut wait = Duration::from_millis(100);
        while event::poll(wait)? {
            wait = Duration::ZERO;
            match event::read()? {
                Event::Key(key) if key.kind == KeyEventKind::Press => {
                    if key.modifiers.contains(KeyModifiers::CONTROL)
                        && matches!(key.code, KeyCode::Char('c'))
                    {
                        app.request_quit();
                    } else {
                        // A failed action (bad search, helper error) must not close the program.
                        if let Err(error) = app.handle_key(key) {
                            app.status = trf!("Errore: {error:#}", "Error: {error:#}");
                        }
                    }
                    // One key, one frame: what the next key does may depend on it.
                    break;
                }
                Event::Mouse(mouse) => {
                    let size = terminal.size()?;
                    app.handle_mouse(
                        mouse,
                        ratatui::layout::Rect::from((ratatui::layout::Position::ORIGIN, size)),
                    );
                }
                Event::Paste(text) => {
                    app.handle_paste(&text)?;
                }
                Event::Resize(_, _) => {}
                _ => {}
            }
        }
    }
    Ok(())
}

fn run_external(
    terminal: &mut DefaultTerminal,
    app: &mut App,
    action: PendingExternal,
) -> Result<()> {
    match action {
        PendingExternal::None => {}
        PendingExternal::YaziPickImage => {
            leave_terminal();
            let result = match app.screen {
                Screen::AddNote => ui::add::insert_image_via_yazi(app),
                _ => ui::edit::insert_image_via_yazi(app),
            };
            *terminal = enter_terminal();
            // Re-detect graphics after alternate screen restore.
            app.media.picker_reset();
            app.media.init_picker();
            match result {
                Ok(Some(fname)) => {
                    app.status = trf!(
                        "Inserita <img src=\"{fname}\">",
                        "Inserted <img src=\"{fname}\">"
                    );
                }
                Ok(None) => {
                    app.status = tr!("Nessuna immagine scelta", "Image pick cancelled").into();
                }
                Err(e) => {
                    app.status = format!("{e:#}");
                }
            }
        }
    }
    Ok(())
}
