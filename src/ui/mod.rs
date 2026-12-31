pub(crate) mod add;
pub(crate) mod browse;
mod browser;
mod clipboard;
mod common;
mod decks;
pub(crate) mod edit;
mod editor;
mod face;
mod options;
mod preset;
mod rich;
mod stats;
pub(crate) mod study;
mod sync;
mod tools;
mod widgets;
pub(crate) mod window;

use anyhow::Result;
use crossterm::event::{KeyCode, KeyEvent, MouseEvent};
use ratatui::{
    layout::{Constraint, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph},
    Frame,
};
use std::time::Instant;
use tui_input::Input;

use crate::db::Store;
use crate::media_view::MediaSession;
use crate::models::{BrowseRow, DeckCounts, StatsSummary, StudyCard};
use crate::scheduler::Scheduler;

use self::sync::SyncField;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    DeckBrowser,
    Overview,
    Study,
    AddNote,
    Browse,
    Stats,
    EditNote,
    DeckOptions,
    /// All the options of a deck; `DeckOptions` is for when Anki's library is missing.
    Preset,
    Sync,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PendingExternal {
    None,
    /// Suspend TUI and open yazi to pick an image for the current Front/Back field.
    YaziPickImage,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Modal {
    None,
    CreateDeck,
    RenameDeck,
    ConfirmDeleteDeck,
    ConfirmDeleteCard,
    Help,
    /// Whatever is in `App::popup`.
    Popup,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddField {
    Front,
    Back,
    Tags,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OptionsField {
    NewPerDay,
    RevPerDay,
}

pub struct App {
    pub store: Store,
    pub scheduler: Scheduler,
    pub should_quit: bool,
    pub screen: Screen,
    pub modal: Modal,
    pub popup: widgets::Popup,
    pub options: Option<preset::Options>,
    /// Next step of a collection tool, with the values of its form.
    tool: Option<(String, Vec<String>)>,
    /// The collection was replaced: no automatic sync until the next start, as in Anki.
    pub no_sync: bool,
    /// Slow work, done once the screen shows what is going on. True: already shown.
    slow: Option<(bool, fn(&mut App) -> Result<()>)>,
    pub status: String,
    pub decks: Vec<DeckCounts>,
    pub heatmap: crate::anki_backend::Heatmap,
    pub selected_deck: usize,
    pub study_queue: Vec<StudyCard>,
    pub study_index: usize,
    pub answer_shown: bool,
    pub study_done: usize,
    pub add_field: AddField,
    pub add_front: Input,
    pub add_back: Input,
    pub add_tags: Input,
    pub browse_query: Input,
    pub browse_focus_query: bool,
    pub browse_rows: Vec<BrowseRow>,
    pub browse_selected: usize,
    /// Last change of the search text not searched yet.
    pub browse_typed: Option<Instant>,
    pub browse_return: Screen,
    pub edit_note_id: Option<i64>,
    pub edit_card_id: Option<i64>,
    pub edit_fields: Vec<(String, Input)>,
    /// `edit_fields.len()` means the Tags input is focused.
    pub edit_focus: usize,
    pub edit_tags: Input,
    /// Cached official template render for the Edit preview pane.
    pub edit_preview: Option<crate::models::CardPreviewRender>,
    pub edit_preview_key: String,
    pub options_field: OptionsField,
    pub options_new: Input,
    pub options_rev: Input,
    pub modal_input: Input,
    pub stats: StatsSummary,
    pub sync_field: SyncField,
    pub sync_user: Input,
    pub sync_pass: Input,
    pub sync_log: String,
    pub sync_busy: bool,
    sync_progress: Option<crate::anki_backend::BackendProgress>,
    sync_task: Option<sync::SyncTask>,
    quit_after_sync: bool,
    exit_sync_drawn: bool,
    exit_sync_complete: bool,
    exit_sync_started_at: Option<Instant>,
    exit_sync_error: Option<String>,
    pub media: MediaSession,
    /// Where EditNote should return (Browse or Study).
    pub edit_return: Screen,
    pub pending_external: PendingExternal,
    pub study_started_at: Instant,
    polled_at: Instant,
    pub flipped_at: Instant,
    /// Clear the terminal before the next frame (an image went away or moved).
    pub repaint: bool,
    pub face: face::FaceState,
    pub last_rating: Option<rs_fsrs::Rating>,
}

impl App {
    pub fn new(store: Store, scheduler: Scheduler) -> Result<Self> {
        if crate::sync::paths::official_ready() && !crate::anki_backend::available() {
            anyhow::bail!(
                "official Anki collection is initialized, but the Python 'anki' package is unavailable; refusing to open a divergent fallback collection"
            );
        }
        let mut app = Self {
            store,
            scheduler,
            should_quit: false,
            screen: Screen::DeckBrowser,
            modal: Modal::None,
            popup: widgets::Popup::Menu(widgets::language_menu()),
            options: None,
            tool: None,
            no_sync: false,
            slow: None,
            status: String::new(),
            decks: Vec::new(),
            heatmap: Default::default(),
            selected_deck: 0,
            study_queue: Vec::new(),
            study_index: 0,
            answer_shown: false,
            study_done: 0,
            add_field: AddField::Front,
            add_front: Input::default(),
            add_back: Input::default(),
            add_tags: Input::default(),
            browse_query: Input::default(),
            browse_focus_query: true,
            browse_rows: Vec::new(),
            browse_selected: 0,
            browse_typed: None,
            browse_return: Screen::DeckBrowser,
            edit_note_id: None,
            edit_card_id: None,
            edit_fields: Vec::new(),
            edit_focus: 0,
            edit_tags: Input::default(),
            edit_preview: None,
            edit_preview_key: String::new(),
            options_field: OptionsField::NewPerDay,
            options_new: Input::default(),
            options_rev: Input::default(),
            modal_input: Input::default(),
            stats: StatsSummary::default(),
            sync_field: SyncField::User,
            sync_user: Input::default(),
            sync_pass: Input::default(),
            sync_log: String::new(),
            sync_busy: false,
            sync_progress: None,
            sync_task: None,
            quit_after_sync: false,
            exit_sync_drawn: false,
            exit_sync_complete: false,
            exit_sync_started_at: None,
            exit_sync_error: None,
            media: MediaSession::new(),
            edit_return: Screen::Browse,
            pending_external: PendingExternal::None,
            study_started_at: Instant::now(),
            polled_at: Instant::now(),
            flipped_at: Instant::now(),
            repaint: false,
            face: face::FaceState::default().next(),
            last_rating: None,
        };
        if crate::sync::paths::migration_required() {
            app.status = tr!(
                "Vecchia copia bloccata · premi y, fai l'accesso, poi F2 per scaricare da AnkiWeb",
                "Legacy shadow is blocked · press y, sign in, then use F2 to download from AnkiWeb"
            )
            .into();
        } else {
            app.refresh_decks()?;
            // Start on the deck in use, like the desktop deck list.
            if let Some(index) = app.decks.iter().position(|d| d.current) {
                app.selected_deck = index;
            }
        }
        Ok(app)
    }

    pub fn refresh_decks(&mut self) -> Result<()> {
        // Decks can appear or go (collapse, sync): keep the same one selected.
        let selected = self.current_deck_id();
        self.decks = self.store.list_deck_counts()?;
        // Only the deck list shows it: not during reviews.
        if self.screen == Screen::DeckBrowser && self.store.uses_official_backend() {
            self.heatmap = crate::anki_backend::heatmap()?;
        }
        if let Some(index) = self.decks.iter().position(|d| Some(d.deck_id) == selected) {
            self.selected_deck = index;
        }
        if self.selected_deck >= self.decks.len() && !self.decks.is_empty() {
            self.selected_deck = self.decks.len() - 1;
        }
        Ok(())
    }

    pub fn current_deck_id(&self) -> Option<i64> {
        self.decks.get(self.selected_deck).map(|d| d.deck_id)
    }

    /// Work that does not come from a key: search text settled, changes made in other windows.
    pub fn tick(&mut self) -> Result<()> {
        let result = self
            .slow_work()
            .and_then(|()| browse::tick(self))
            .and_then(|()| self.follow_changes());
        if let Err(error) = result {
            self.status = trf!("Errore: {error:#}", "Error: {error:#}");
        }
        Ok(())
    }

    /// Show `status`, then do the work.
    pub fn later(&mut self, status: &str, work: fn(&mut App) -> Result<()>) {
        self.status = status.into();
        self.slow = Some((false, work));
    }

    fn slow_work(&mut self) -> Result<()> {
        match self.slow.take() {
            Some((true, work)) => work(self),
            Some((false, work)) => {
                self.slow = Some((true, work));
                Ok(())
            }
            None => Ok(()),
        }
    }

    fn follow_changes(&mut self) -> Result<()> {
        if self.sync_busy || self.polled_at.elapsed().as_millis() < 300 {
            return Ok(());
        }
        crate::lang::follow();
        self.polled_at = Instant::now();
        if self.store.uses_official_backend() && crate::anki_backend::changed() {
            self.refresh_decks()?;
            if self.screen == Screen::Study {
                study::follow_changes(self)?;
            }
        }
        Ok(())
    }

    /// Letters go into a text field.
    fn typing(&self) -> bool {
        match self.screen {
            Screen::Browse => self.browse_focus_query,
            screen => matches!(
                screen,
                Screen::AddNote
                    | Screen::EditNote
                    | Screen::DeckOptions
                    | Screen::Preset
                    | Screen::Sync
            ),
        }
    }

    pub fn handle_key(&mut self, key: KeyEvent) -> Result<()> {
        let modal = self.modal;
        let result = self.dispatch_key(key);
        self.after_modal(modal);
        result
    }

    /// A panel cannot be drawn over a picture: the card is hidden while it is open.
    fn after_modal(&mut self, before: Modal) {
        if before != self.modal && self.screen == Screen::Study {
            self.media.reset();
            self.repaint = true;
        }
    }

    fn dispatch_key(&mut self, key: KeyEvent) -> Result<()> {
        if self.sync_busy {
            if self.screen == Screen::DeckBrowser && key.code == KeyCode::Char('q') {
                self.request_quit();
            }
            return Ok(());
        }

        if self.modal != Modal::None {
            return self.handle_modal_key(key);
        }

        // Global shortcuts when not typing heavily
        match (self.screen, key.code) {
            (_, KeyCode::Char('?')) if !self.typing() => {
                self.modal = Modal::Help;
                return Ok(());
            }
            (Screen::DeckBrowser, KeyCode::Char('q')) => {
                self.request_quit();
                return Ok(());
            }
            _ => {}
        }

        match self.screen {
            Screen::DeckBrowser => decks::handle_key(self, key)?,
            Screen::Overview => decks::handle_overview_key(self, key)?,
            Screen::Study => study::handle_key(self, key)?,
            Screen::AddNote => add::handle_key(self, key)?,
            Screen::Browse => browse::handle_key(self, key)?,
            Screen::Stats => stats::handle_key(self, key)?,
            Screen::EditNote => edit::handle_key(self, key)?,
            Screen::DeckOptions => options::handle_key(self, key)?,
            Screen::Preset => preset::handle_key(self, key)?,
            Screen::Sync => sync::handle_key(self, key)?,
        }
        Ok(())
    }

    pub fn handle_mouse(&mut self, event: MouseEvent, screen: Rect) {
        if self.sync_busy {
            return;
        }
        match (self.modal, self.screen) {
            (Modal::None, Screen::Study) => study::handle_mouse(self, event, screen),
            (Modal::None, Screen::Preset) => preset::handle_mouse(self, event),
            (Modal::Popup, _) => {
                let modal = self.modal;
                let reply = self.popup.mouse(event);
                if let Err(error) = self.popup_reply(reply) {
                    self.status = trf!("Errore: {error:#}", "Error: {error:#}");
                }
                self.after_modal(modal);
            }
            _ => {}
        }
    }

    pub fn start_automatic_sync(&mut self) {
        sync::start_automatic(self);
    }

    pub fn poll_sync(&mut self) -> Result<()> {
        sync::poll(self)
    }

    pub fn request_quit(&mut self) {
        sync::request_quit(self);
    }

    pub fn take_exit_sync_error(&mut self) -> Option<String> {
        self.exit_sync_error.take()
    }

    pub fn handle_paste(&mut self, text: &str) -> Result<()> {
        if self.modal != Modal::None {
            if matches!(self.modal, Modal::CreateDeck | Modal::RenameDeck) {
                common::input_insert_text(&mut self.modal_input, text);
            } else if self.modal == Modal::Popup {
                self.popup.paste(text);
            }
            return Ok(());
        }
        match self.screen {
            Screen::EditNote => {
                let input = if self.edit_focus < self.edit_fields.len() {
                    &mut self.edit_fields[self.edit_focus].1
                } else {
                    &mut self.edit_tags
                };
                common::input_insert_text(input, text);
            }
            Screen::AddNote => {
                let input = match self.add_field {
                    AddField::Front => &mut self.add_front,
                    AddField::Back => &mut self.add_back,
                    AddField::Tags => &mut self.add_tags,
                };
                common::input_insert_text(input, text);
            }
            Screen::Browse if self.browse_focus_query => {
                common::input_insert_text(&mut self.browse_query, text);
                self.browse_typed = Some(Instant::now());
            }
            Screen::Preset => preset::paste(self, text),
            Screen::Sync if !self.sync_busy => {
                let input = match self.sync_field {
                    sync::SyncField::User => &mut self.sync_user,
                    sync::SyncField::Pass => &mut self.sync_pass,
                };
                common::input_insert_text(input, text);
            }
            _ => {}
        }
        Ok(())
    }

    fn popup_reply(&mut self, reply: widgets::Reply) -> Result<()> {
        if reply == widgets::Reply::Stay {
            return Ok(());
        }
        // Closed first: what follows may open another one.
        self.modal = Modal::None;
        match reply {
            widgets::Reply::Picked(id) => match id.split_once(':').unwrap_or((&id, "")) {
                ("flag", flag) => study::set_flag(self, flag.parse()?)?,
                ("opt", command) => preset::picked(self, command)?,
                ("tool", step) => tools::start(self, step, Vec::new()),
                (_, code) => {
                    crate::lang::choose(crate::lang::Choice::parse(code))?;
                    self.status = trf!("Lingua: {}", "Language: {}", crate::lang::choice().label());
                    self.refresh_decks()?;
                }
            },
            widgets::Reply::Sent(id, values) => {
                if let Some(command) = id.strip_prefix("opt:") {
                    preset::sent(self, command, &values)?;
                } else if let Some(step) = id.strip_prefix("tool:") {
                    let step = step.to_string();
                    tools::start(self, &step, values);
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn handle_modal_key(&mut self, key: KeyEvent) -> Result<()> {
        match self.modal {
            Modal::Help => {
                self.modal = Modal::None;
            }
            Modal::Popup => {
                let reply = self.popup.key(key);
                self.popup_reply(reply)?;
            }
            Modal::CreateDeck | Modal::RenameDeck => match key.code {
                KeyCode::Esc => {
                    self.modal = Modal::None;
                    self.modal_input.reset();
                }
                KeyCode::Enter => {
                    let name = self.modal_input.value().trim().to_string();
                    if name.is_empty() {
                        self.status = tr!(
                            "Il nome del mazzo non può essere vuoto",
                            "Deck name cannot be empty"
                        )
                        .into();
                    } else if self.modal == Modal::CreateDeck {
                        match self.store.create_deck(&name) {
                            Ok(_) => {
                                self.status =
                                    trf!("Creato il mazzo «{name}»", "Created deck '{name}'");
                                self.refresh_decks()?;
                            }
                            Err(e) => {
                                self.status = trf!("Mazzo non creato: {e}", "Create failed: {e}")
                            }
                        }
                    } else if let Some(id) = self.current_deck_id() {
                        match self.store.rename_deck(id, &name) {
                            Ok(()) => {
                                self.status = trf!("Rinominato in «{name}»", "Renamed to '{name}'");
                                self.refresh_decks()?;
                            }
                            Err(e) => {
                                self.status =
                                    trf!("Mazzo non rinominato: {e}", "Rename failed: {e}")
                            }
                        }
                    }
                    self.modal = Modal::None;
                    self.modal_input.reset();
                }
                _ => {
                    let _ = common::input_from_key(&mut self.modal_input, key);
                }
            },
            Modal::ConfirmDeleteDeck => match key.code {
                KeyCode::Char('y') | KeyCode::Char('Y') => {
                    if let Some(id) = self.current_deck_id() {
                        match self.store.delete_deck(id) {
                            Ok(()) => {
                                self.status = tr!("Mazzo eliminato", "Deck deleted").into();
                                self.refresh_decks()?;
                            }
                            Err(e) => {
                                self.status =
                                    trf!("Eliminazione non riuscita: {e}", "Delete failed: {e}")
                            }
                        }
                    }
                    self.modal = Modal::None;
                }
                _ => self.modal = Modal::None,
            },
            Modal::ConfirmDeleteCard => match key.code {
                KeyCode::Char('y') | KeyCode::Char('Y') => {
                    if let Some(card_id) = self.edit_card_id {
                        match self.store.delete_card(card_id) {
                            Ok(()) => {
                                self.status = tr!("Carta eliminata", "Card deleted").into();
                                if self.edit_return == Screen::Study {
                                    edit::after_delete_from_study(self)?;
                                } else {
                                    self.screen = Screen::Browse;
                                    browse::reload(self)?;
                                }
                            }
                            Err(e) => {
                                self.status =
                                    trf!("Eliminazione non riuscita: {e}", "Delete failed: {e}")
                            }
                        }
                    }
                    self.modal = Modal::None;
                }
                _ => self.modal = Modal::None,
            },
            Modal::None => {}
        }
        Ok(())
    }
}

pub fn draw(frame: &mut Frame, app: &mut App) {
    let area = frame.area();
    if matches!(app.screen, Screen::Study | Screen::Overview)
        && app.modal == Modal::None
        && !app.quit_after_sync
    {
        // Nothing fixed on screen while studying (OLED).
        if app.screen == Screen::Study {
            study::draw(frame, area, app);
        } else {
            app.media.reset();
            decks::draw_overview(frame, area, app);
        }
        return;
    }
    // Everything in the middle of the screen, never stretched.
    let (width, height) = match app.screen {
        Screen::DeckBrowser => decks::size(app, area.height),
        Screen::Browse => (190, (area.height * 4 / 5).max(30)),
        Screen::EditNote => (190, 50),
        Screen::AddNote => (110, 22),
        Screen::Stats => (90, 14),
        Screen::DeckOptions => (80, 13),
        Screen::Preset => (130, 48),
        _ => (100, 28),
    };
    let chunks = Layout::vertical([
        Constraint::Length(2),
        Constraint::Min(0),
        Constraint::Length(3),
    ])
    .areas::<3>(common::centered(area, width, height + 5));

    draw_title(frame, chunks[0], app);
    match app.screen {
        Screen::DeckBrowser => {
            app.media.reset();
            decks::draw(frame, chunks[1], app);
        }
        // Konsole repaints only the cells that change: without a different colour, pieces of the
        // picture that was here would stay on screen.
        Screen::Study if app.modal != Modal::None => {
            frame
                .buffer_mut()
                .set_style(area, Style::default().fg(face::FAINT));
        }
        Screen::Study => study::draw(frame, chunks[1], app),
        Screen::Overview => decks::draw_overview(frame, chunks[1], app),
        Screen::AddNote => {
            app.media.reset();
            add::draw(frame, chunks[1], app);
        }
        Screen::Browse => {
            app.media.reset();
            browse::draw(frame, chunks[1], app);
        }
        Screen::Stats => {
            app.media.reset();
            stats::draw(frame, chunks[1], app);
        }
        Screen::EditNote => edit::draw(frame, chunks[1], app),
        Screen::DeckOptions => {
            app.media.reset();
            options::draw(frame, chunks[1], app);
        }
        Screen::Preset => {
            app.media.reset();
            preset::draw(frame, chunks[1], app);
        }
        Screen::Sync => {
            app.media.reset();
            sync::draw(frame, chunks[1], app);
        }
    }
    draw_status(frame, chunks[2], app);

    if app.modal != Modal::None {
        draw_modal(frame, area, app);
    }
    if app.quit_after_sync {
        sync::draw_exit_progress(frame, area, app.sync_progress.as_ref());
        app.exit_sync_drawn = true;
    }
}

fn draw_title(frame: &mut Frame, area: Rect, app: &App) {
    let title = match app.screen {
        Screen::DeckBrowser => tr!("anki-tui · Mazzi", "anki-tui · Decks"),
        Screen::Study => tr!("anki-tui · Studio", "anki-tui · Study"),
        Screen::Overview => tr!("anki-tui · Mazzo", "anki-tui · Deck"),
        Screen::AddNote => tr!("anki-tui · Aggiungi", "anki-tui · Add"),
        Screen::Browse => tr!("anki-tui · Cerca", "anki-tui · Browse"),
        Screen::Stats => tr!("anki-tui · Statistiche", "anki-tui · Stats"),
        Screen::EditNote => tr!("anki-tui · Modifica", "anki-tui · Edit"),
        Screen::DeckOptions | Screen::Preset => {
            tr!("anki-tui · Opzioni del mazzo", "anki-tui · Deck Options")
        }
        Screen::Sync => tr!(
            "anki-tui · Sincronizzazione con AnkiWeb",
            "anki-tui · AnkiWeb Sync"
        ),
    };
    let line = Line::from(vec![
        Span::styled(
            format!(" {title}"),
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw("  "),
        Span::styled(
            tr!("? aiuto", "? help"),
            Style::default().fg(Color::DarkGray),
        ),
    ]);
    frame.render_widget(Paragraph::new(line), area);
}

fn draw_status(frame: &mut Frame, area: Rect, app: &App) {
    let hints = match app.screen {
        Screen::DeckBrowser => {
            tr!("Invio studia · Ctrl+↑/↓ nuove di oggi · a aggiungi · b cerca · y sync · c collezione · , lingua · ? aiuto", "Enter studies · Ctrl+↑/↓ new today · a add · b browse · y sync · c collection · , language · ? help")
        }
        Screen::Study | Screen::Overview => "",
        Screen::AddNote => tr!(
            "Tab campo · Ctrl+o immagine · Invio salva · Esc indietro",
            "Tab field · Ctrl+o image · Enter saves · Esc back"
        ),
        Screen::Browse => {
            tr!("/ cerca · Invio modifica · s sospendi · Canc elimina · Ctrl+z annulla · Esc indietro", "/ search · Enter edits · s suspend · Del deletes · Ctrl+z undo · Esc back")
        }
        Screen::Stats => tr!("Esc indietro", "Esc back"),
        Screen::EditNote => tr!(
            "Tab campo · Ctrl+o immagine · Ctrl+s salva · Ctrl+d elimina · Esc",
            "Tab field · Ctrl+o image · Ctrl+s saves · Ctrl+d deletes · Esc"
        ),
        Screen::DeckOptions => tr!(
            "Tab campo · Invio salva · Esc indietro",
            "Tab field · Enter saves · Esc back"
        ),
        Screen::Preset => tr!(
            "↑/↓ riga · Tab sezione · ←/→ cambia · Ctrl+S salva · F1 spiegazione · F10 altro · Esc indietro",
            "↑/↓ row · Tab section · ←/→ change · Ctrl+S saves · F1 explanation · F10 more · Esc back"
        ),
        Screen::Sync => tr!(
            "F1 login · F5 sync · F6 media · F2/F3 completa · Esc",
            "F1 login · F5 sync · F6 media · F2/F3 full · Esc"
        ),
    };
    let lines = vec![
        Line::default(),
        Line::styled(
            format!(" {}", app.status),
            Style::default().fg(face::ITALIC),
        ),
        Line::styled(format!(" {hints}"), Style::default().fg(face::FAINT)),
    ];
    frame.render_widget(Paragraph::new(lines), area);
}

fn draw_modal(frame: &mut Frame, area: Rect, app: &mut App) {
    if app.modal == Modal::Popup {
        app.popup.draw(frame, area);
        return;
    }
    let popup = match app.modal {
        Modal::Help => {
            let text = common::help_text();
            let width = text.lines().map(|l| l.chars().count()).max().unwrap_or(0);
            common::centered(area, width as u16 + 4, text.lines().count() as u16 + 2)
        }
        _ => common::centered(area, 70, 8),
    };
    frame.render_widget(Clear, popup);

    match app.modal {
        Modal::Help => {
            let help = Paragraph::new(common::help_text())
                .block(Block::default().borders(Borders::ALL).title(tr!(
                    " Aiuto · un tasto per chiudere ",
                    " Help · any key closes "
                )))
                .style(Style::default());
            frame.render_widget(help, popup);
        }
        Modal::CreateDeck | Modal::RenameDeck => {
            let title = if app.modal == Modal::CreateDeck {
                tr!(" Nuovo mazzo ", " New Deck ")
            } else {
                tr!(" Rinomina il mazzo ", " Rename Deck ")
            };
            let body = Paragraph::new(vec![
                Line::from(tr!("Nome del mazzo:", "Enter deck name:")),
                Line::from(app.modal_input.value()),
                Line::from(""),
                Line::from(tr!(
                    "Invio conferma · Esc annulla",
                    "Enter confirm · Esc cancel"
                )),
            ])
            .block(Block::default().borders(Borders::ALL).title(title));
            frame.render_widget(body, popup);
            // Cursor on the name line (inside border, under the prompt)
            if popup.width > 2 && popup.height > 3 {
                let scroll = app
                    .modal_input
                    .visual_scroll(popup.width.saturating_sub(2) as usize);
                let x_off = app.modal_input.visual_cursor().saturating_sub(scroll) as u16;
                let x = popup.x + 1 + x_off.min(popup.width.saturating_sub(3));
                frame.set_cursor_position((x, popup.y + 2));
            }
        }
        Modal::ConfirmDeleteDeck => {
            let name = app
                .decks
                .get(app.selected_deck)
                .map(|d| d.name.as_str())
                .unwrap_or("?");
            let body = Paragraph::new(vec![
                Line::from(trf!(
                    "Eliminare il mazzo «{name}» e tutte le sue carte?",
                    "Delete deck '{name}' and all its cards?"
                )),
                Line::from(""),
                Line::from(tr!(
                    "y conferma · un altro tasto annulla",
                    "y confirm · any other key cancel"
                )),
            ])
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .title(tr!(" Conferma l'eliminazione ", " Confirm Delete "))
                    .border_style(Style::default().fg(Color::Red)),
            );
            frame.render_widget(body, popup);
        }
        Modal::ConfirmDeleteCard => {
            let body = Paragraph::new(vec![
                Line::from(tr!(
                    "Eliminare questa nota e tutte le sue carte? (Ctrl+z annulla)",
                    "Delete this note and all its cards? (Ctrl+z undoes)"
                )),
                Line::from(""),
                Line::from(tr!(
                    "y conferma · un altro tasto annulla",
                    "y confirm · any other key cancel"
                )),
            ])
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .title(tr!(" Conferma l'eliminazione ", " Confirm Delete "))
                    .border_style(Style::default().fg(Color::Red)),
            );
            frame.render_widget(body, popup);
        }
        Modal::Popup | Modal::None => {}
    }
}
