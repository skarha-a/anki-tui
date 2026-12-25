//! Separate windows (note editor, browser): each is this same program in a terminal window
//! of its own, an ordinary one that the tiling puts beside the others.

use anyhow::{Context, Result};
use crossterm::event::{
    self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, KeyboardEnhancementFlags, MouseButton,
    MouseEvent, MouseEventKind, PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
};
use crossterm::{execute, terminal};
use ratatui::{layout::Rect, DefaultTerminal, Frame};
use serde_json::json;
use std::io::stdout;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::browser::Browser;
use super::editor::{Editor, Handled, Mode};
use crate::anki_backend::{self, request};
use crate::media_view::MediaSession;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Edit(i64),
    /// Deck for the new notes.
    Add(i64),
    /// Card to show, or 0.
    Browser(i64),
    /// Templates of a note type.
    Cards(i64),
}

impl Target {
    fn arguments(self) -> [String; 2] {
        let (name, id) = match self {
            Target::Edit(id) => ("--modifica", id),
            Target::Add(id) => ("--aggiungi", id),
            Target::Browser(id) => ("--browser", id),
            Target::Cards(id) => ("--carte", id),
        };
        [name.into(), id.to_string()]
    }

    /// From the command line of a window.
    pub fn parse(arguments: &[String]) -> Option<Self> {
        let id = arguments.get(1).and_then(|a| a.parse().ok()).unwrap_or(0);
        Some(match arguments.first()?.as_str() {
            "--modifica" => Target::Edit(id),
            "--aggiungi" => Target::Add(id),
            "--browser" => Target::Browser(id),
            "--carte" => Target::Cards(id),
            _ => return None,
        })
    }
}

/// Without a graphical session the window takes the place of this one until it is closed.
static HERE: Mutex<Option<Target>> = Mutex::new(None);
static LAST: Mutex<Option<(Target, Instant)>> = Mutex::new(None);

fn set(name: &str) -> bool {
    std::env::var_os(name).is_some_and(|v| !v.is_empty())
}

fn program() -> Result<std::path::PathBuf> {
    let path = std::env::current_exe()?;
    // Updated while running: use the new file.
    Ok(match path.to_string_lossy().strip_suffix(" (deleted)") {
        Some(path) => path.into(),
        None => path,
    })
}

pub fn open(target: Target) -> Result<()> {
    {
        // The key was held down: one window is enough.
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        if last.is_some_and(|(t, at)| t == target && at.elapsed() < Duration::from_millis(800)) {
            return Ok(());
        }
        *last = Some((target, Instant::now()));
    }
    if let Target::Edit(note_id) = target {
        if request("focus", json!({ "note_id": note_id }))? {
            return Ok(());
        }
    }
    let here = |target| *HERE.lock().unwrap_or_else(|e| e.into_inner()) = Some(target);
    if !set("DISPLAY") && !set("WAYLAND_DISPLAY") {
        here(target);
        return Ok(());
    }
    let mut command = Command::new("konsole");
    command.args(["--separate", "--hide-menubar", "--hide-tabbar", "-e", "env"]);
    if set("WINDOWID") && set("DISPLAY") {
        // This terminal runs on XWayland with real pixels: the new one too.
        let scale: f32 = std::env::var("ANKI_TUI_SCALA")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(1.0);
        let dpi = (96.0 * scale).round().to_string();
        for (name, value) in [
            ("QT_QPA_PLATFORM", "xcb"),
            ("QT_ENABLE_HIGHDPI_SCALING", "0"),
            ("QT_FONT_DPI", dpi.as_str()),
        ] {
            command.env(name, value);
            command.args(["-u", name]);
        }
    }
    let child = command
        .arg(program()?)
        .args(target.arguments())
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    match child {
        Ok(mut child) => {
            std::thread::spawn(move || child.wait());
        }
        Err(_) => here(target), // no Konsole
    }
    Ok(())
}

/// A window to show in this terminal, if any.
pub fn take_here() -> Option<Target> {
    HERE.lock().unwrap_or_else(|e| e.into_inner()).take()
}

pub fn enter_terminal() -> DefaultTerminal {
    let terminal = ratatui::init();
    let _ = execute!(stdout(), EnableBracketedPaste, EnableMouseCapture);
    terminal
}

pub fn leave_terminal() {
    let _ = execute!(stdout(), DisableMouseCapture, DisableBracketedPaste);
    ratatui::restore();
}

/// Run a window in this terminal and come back.
pub fn show_here(target: Target) -> Result<DefaultTerminal> {
    leave_terminal();
    let result = Command::new(program()?).args(target.arguments()).status();
    let terminal = enter_terminal();
    result.context(tr!("apertura della finestra", "opening the window"))?;
    Ok(terminal)
}

enum View {
    Editor(Box<Editor>),
    Browser(Box<Browser>),
}

struct Window {
    view: View,
    media: MediaSession,
    done: bool,
    clicked: Option<(Instant, u16, u16)>,
}

impl Window {
    fn draw(&mut self, frame: &mut Frame) {
        let area = frame.area();
        match &mut self.view {
            View::Editor(editor) => {
                let inside = Rect::new(
                    area.x + 1,
                    area.y,
                    area.width.saturating_sub(2),
                    area.height,
                );
                editor.draw(frame, inside, &mut self.media, true);
            }
            View::Browser(browser) => browser.draw(frame, area, &mut self.media),
        }
    }

    /// Pictures now on screen: moving one needs a full redraw.
    fn pictures(&self) -> Vec<(String, Rect)> {
        match &self.view {
            View::Editor(editor) => {
                let mut out = editor.pictures.clone();
                if editor.busy() {
                    out.push(("menu".into(), Rect::ZERO));
                }
                out
            }
            View::Browser(browser) => browser.pictures(),
        }
    }

    fn close(&mut self) {
        self.done = match &mut self.view {
            View::Editor(editor) => editor.close(),
            View::Browser(browser) => browser.close(),
        };
    }

    fn key(&mut self, key: KeyEvent) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match &mut self.view {
            View::Editor(editor) => {
                if editor.key(key) == Handled::Yes {
                    return;
                }
                let finish = key.code == KeyCode::Enter && ctrl && editor.mode != Mode::Add;
                if key.code == KeyCode::Esc || finish {
                    self.close();
                } else if key.code == KeyCode::F(2) && editor.mode == Mode::Templates {
                    editor.choose_card();
                }
            }
            View::Browser(browser) => {
                if browser.key(key) {
                    self.close();
                }
            }
        }
    }

    fn mouse(&mut self, event: MouseEvent) {
        let mut twice = false;
        if event.kind == MouseEventKind::Down(MouseButton::Left) {
            let now = (Instant::now(), event.column, event.row);
            twice = self.clicked.is_some_and(|(at, x, y)| {
                (x, y) == (event.column, event.row) && at.elapsed() < Duration::from_millis(400)
            });
            self.clicked = (!twice).then_some(now);
        }
        match &mut self.view {
            View::Editor(editor) => {
                if twice && !editor.busy() {
                    editor.select_word();
                } else {
                    editor.mouse(event);
                }
            }
            View::Browser(browser) => {
                if browser.mouse(event, twice) {
                    self.close();
                }
            }
        }
    }

    fn paste(&mut self, text: &str) {
        match &mut self.view {
            View::Editor(editor) => editor.paste(text),
            View::Browser(browser) => browser.paste(text),
        }
    }
}

/// Empty the screen and draw everything again at the next frame. `Terminal::clear` asks the
/// terminal where the cursor is, and fails when keys arrive before the answer.
pub fn wipe(terminal: &mut DefaultTerminal) -> Result<()> {
    let size = terminal.size()?;
    terminal.resize(Rect::new(0, 0, size.width, size.height))?;
    Ok(())
}

fn paint(terminal: &mut DefaultTerminal, window: &mut Window, force: bool) -> Result<()> {
    let before = window.pictures();
    execute!(stdout(), terminal::BeginSynchronizedUpdate)?;
    if force {
        wipe(terminal)?;
    }
    let mut result = terminal.draw(|frame| window.draw(frame)).map(|_| ());
    if result.is_ok() && !force && before != window.pictures() {
        // Terminal pictures leave traces when they move: start from an empty screen. It is
        // shown in one go together with the new content.
        wipe(terminal)?;
        result = terminal.draw(|frame| window.draw(frame)).map(|_| ());
    }
    execute!(stdout(), terminal::EndSynchronizedUpdate)?;
    Ok(result?)
}

/// Whole life of a window: from the command line to the last save.
pub fn run(target: Target) -> Result<()> {
    // The terminal window closed by the desktop: the note must still be saved.
    let hangup = Arc::new(AtomicBool::new(false));
    for signal in [signal_hook::consts::SIGHUP, signal_hook::consts::SIGTERM] {
        signal_hook::flag::register(signal, hangup.clone())?;
    }
    let view = match target {
        Target::Edit(note_id) => {
            let window: i64 = std::env::var("WINDOWID")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(0);
            let args = json!({ "note_id": note_id, "window": window });
            request::<()>("register", args)?;
            let note = request("note_info", json!({ "note_id": note_id }))?;
            View::Editor(Box::new(Editor::edit(note)?))
        }
        Target::Add(deck_id) => View::Editor(Box::new(Editor::add(deck_id)?)),
        Target::Cards(notetype_id) => {
            let mut editor = Editor::templates(notetype_id, 0)?;
            editor.status = tr!("F2 cambia tipo di carta", "F2 changes the card type").into();
            View::Editor(Box::new(editor))
        }
        Target::Browser(card_id) => View::Browser(Box::new(Browser::new(card_id)?)),
    };
    let mut window = Window {
        view,
        media: MediaSession::new(),
        done: false,
        clicked: None,
    };
    let mut terminal = enter_terminal();
    let _ = execute!(
        stdout(),
        PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)
    );
    window.media.init_picker();
    if let View::Browser(browser) = &mut window.view {
        browser.init_media();
    }
    let result = events(&mut terminal, &mut window, &hangup);
    if !window.done {
        // Closed from outside or broken terminal: last chance to save.
        window.close();
        if !window.done {
            window.close();
        }
    }
    let _ = execute!(stdout(), PopKeyboardEnhancementFlags);
    leave_terminal();
    drop(window);
    anki_backend::shutdown();
    if hangup.load(Ordering::Relaxed) {
        return Ok(());
    }
    result
}

/// Keys and mouse read in a thread of their own: when the terminal is gone, reading never
/// returns, and the window must still be able to save and leave.
struct Reader {
    events: Receiver<Event>,
    paused: Arc<AtomicBool>,
}

const TICK: Duration = Duration::from_millis(100);

impl Reader {
    fn start() -> Self {
        let (sender, events) = channel();
        let paused = Arc::new(AtomicBool::new(false));
        let pause = paused.clone();
        std::thread::spawn(move || loop {
            if pause.load(Ordering::Relaxed) {
                std::thread::sleep(TICK);
                continue;
            }
            match event::poll(TICK) {
                Ok(false) => {}
                Ok(true) => {
                    let sent = event::read().is_ok_and(|event| sender.send(event).is_ok());
                    if !sent {
                        return;
                    }
                }
                Err(_) => return,
            }
        });
        Self { events, paused }
    }

    /// Leave the keyboard to another program in this terminal.
    fn pause(&self, on: bool) {
        self.paused.store(on, Ordering::Relaxed);
        if on {
            std::thread::sleep(TICK * 2);
        }
    }
}

fn events(terminal: &mut DefaultTerminal, window: &mut Window, hangup: &AtomicBool) -> Result<()> {
    let reader = Reader::start();
    let mut polled = Instant::now();
    let mut title = String::new();
    let mut force = false;
    while !window.done && !hangup.load(Ordering::Relaxed) {
        if polled.elapsed() >= Duration::from_millis(300) {
            polled = Instant::now();
            if crate::lang::follow() {
                if let View::Browser(browser) = &mut window.view {
                    browser.translate();
                }
            }
            if anki_backend::changed() {
                match &mut window.view {
                    View::Editor(editor) => {
                        if let Err(error) = editor.refresh() {
                            // Deleted elsewhere: nothing left to edit.
                            if format!("{error:#}").contains("NotFound") {
                                window.done = true;
                                continue;
                            }
                        }
                    }
                    View::Browser(browser) => browser.refresh(),
                }
            }
        }
        match &mut window.view {
            View::Editor(editor) => editor.tick(),
            View::Browser(browser) => browser.tick(),
        }
        if let Some(target) = take_here() {
            reader.pause(true);
            *terminal = show_here(target)?;
            reader.pause(false);
            force = true;
        }
        let name = match &window.view {
            View::Editor(editor) => editor.title(),
            View::Browser(browser) => browser.title(),
        };
        if name != title {
            execute!(stdout(), terminal::SetTitle(&name))?;
            title = name;
        }
        paint(terminal, window, std::mem::take(&mut force))?;

        let mut next = match reader.events.recv_timeout(TICK) {
            Ok(event) => Some(event),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
        };
        // Everything already typed, then one drawing.
        while let Some(event) = next {
            match event {
                Event::Key(key) if key.kind != KeyEventKind::Release => window.key(key),
                Event::Mouse(mouse) => window.mouse(mouse),
                Event::Paste(text) => window.paste(&text),
                Event::Resize(..) => force = true,
                _ => {}
            }
            if window.done {
                break;
            }
            next = reader.events.try_recv().ok();
        }
    }
    Ok(())
}
