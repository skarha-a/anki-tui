#[macro_use]
mod lang;

mod anki_backend;
mod db;
mod labels;
mod media_import;
mod media_view;
mod models;
mod scheduler;
mod sync;
mod ui;
mod white;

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
    let mut app = match open_app() {
        Err(error) if in_use(&error) => match take_over()? {
            Some(app) => app,
            None => return Ok(()),
        },
        opened => opened?,
    };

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

fn open_app() -> Result<App> {
    let store = Store::open_default().context("failed to open collection database")?;
    App::new(store, Scheduler::new())
}

fn in_use(error: &anyhow::Error) -> bool {
    let text = format!("{error:#}");
    text.contains("already open") || text.contains("locked")
}

/// Anki has the collection. Ask, close Anki in the normal way (it saves, and syncs if it is
/// set to), wait for it and open. None: the user prefers to keep Anki.
fn take_over() -> Result<Option<App>> {
    use std::io::Write;
    print!(
        "\n  {}\n\n  {}\n  {}\n\n  ",
        tr!(
            "Anki è aperto e usa la collezione. Chiudo Anki e continuo?",
            "Anki is open and is using the collection. Close Anki and continue?"
        ),
        tr!("Invio      chiudi Anki", "Enter      close Anki"),
        tr!("n, Invio   lascialo aperto", "n, Enter   keep it open"),
    );
    stdout().flush()?;
    let mut answer = String::new();
    if std::io::stdin().read_line(&mut answer)? == 0 || !answer.trim().is_empty() {
        return Ok(None);
    }
    match anki_backend::close_desktop() {
        Ok(()) => println!(
            "  {}",
            tr!("Aspetto che Anki finisca…", "Waiting for Anki to finish…")
        ),
        Err(error) => println!(
            "  {}\n  {}",
            trf!(
                "Non riesco a chiuderlo io: {error:#}",
                "I cannot close it: {error:#}"
            ),
            tr!(
                "Chiudilo tu: appena è chiuso continuo da solo (Ctrl+C per uscire).",
                "Close it yourself: I go on as soon as it is closed (Ctrl+C to leave)."
            )
        ),
    }
    loop {
        std::thread::sleep(Duration::from_millis(400));
        match open_app() {
            Err(error) if in_use(&error) => {}
            opened => return opened.map(Some),
        }
    }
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
