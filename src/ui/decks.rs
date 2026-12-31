use anyhow::Result;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{
    layout::{Alignment, Constraint, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Cell, Padding, Paragraph, Row, Table, TableState},
    Frame,
};
use tui_input::Input;

use super::{App, Modal, Screen};

pub fn handle_key(app: &mut App, key: KeyEvent) -> Result<()> {
    if crate::sync::paths::migration_required() {
        if key.code == KeyCode::Char('y') {
            super::sync::open(app);
        } else {
            app.status = tr!(
                "Vecchia copia bloccata · premi y, fai l'accesso, poi F2 per scaricare da AnkiWeb",
                "Legacy shadow is blocked · press y, sign in, then use F2 to download from AnkiWeb"
            )
            .into();
        }
        return Ok(());
    }

    if key.modifiers.contains(KeyModifiers::CONTROL) {
        match key.code {
            KeyCode::Char('z') => super::study::undo(app)?,
            KeyCode::Up | KeyCode::Down => {
                if let Some(id) = app.current_deck_id() {
                    if app.store.uses_official_backend() {
                        crate::anki_backend::select_deck(id)?;
                    }
                    super::study::change_limit(app, if key.code == KeyCode::Up { 1 } else { -1 })?;
                }
            }
            _ => {}
        }
        return Ok(());
    }

    let code = match key.code {
        KeyCode::Char(c) => KeyCode::Char(c.to_ascii_lowercase()),
        code => code,
    };
    match code {
        KeyCode::Up | KeyCode::Char('k') => {
            if app.selected_deck > 0 {
                app.selected_deck -= 1;
            }
        }
        KeyCode::Down | KeyCode::Char('j') => {
            if app.selected_deck + 1 < app.decks.len() {
                app.selected_deck += 1;
            }
        }
        KeyCode::Enter | KeyCode::Char(' ') => {
            if let Some(id) = app.current_deck_id() {
                if app.store.uses_official_backend() {
                    crate::anki_backend::select_deck(id)?;
                }
                app.study_done = 0;
                app.status.clear();
                app.screen = Screen::Overview;
            }
        }
        KeyCode::Char('a') => {
            if let Some(id) = app.current_deck_id() {
                if app.store.uses_official_backend() {
                    return super::window::open(super::window::Target::Add(id));
                }
                app.add_field = super::AddField::Front;
                app.add_front = Input::default();
                app.add_back = Input::default();
                app.add_tags = Input::default();
                app.screen = Screen::AddNote;
                app.status = tr!("Aggiungi una nota", "Add a new note").into();
            }
        }
        KeyCode::Char('b') => {
            // Its first search is the current deck.
            if let (Some(id), true) = (app.current_deck_id(), app.store.uses_official_backend()) {
                crate::anki_backend::select_deck(id)?;
            }
            super::study::open_browser(app, None)?;
        }
        KeyCode::Char('s') | KeyCode::Char('t') => {
            app.stats = app.store.stats()?;
            app.screen = Screen::Stats;
        }
        KeyCode::Char('y') => {
            super::sync::sync_now(app);
        }
        KeyCode::Char('o') => {
            if let Some(id) = app.current_deck_id() {
                if app.store.uses_official_backend() {
                    return super::preset::open(app, id);
                }
                if let Some(deck) = app.store.get_deck(id)? {
                    app.options_field = super::OptionsField::NewPerDay;
                    app.options_new = Input::new(deck.new_per_day.to_string());
                    app.options_rev = Input::new(deck.rev_per_day.to_string());
                    app.screen = Screen::DeckOptions;
                }
            }
        }
        KeyCode::Char('n') => {
            app.modal = Modal::CreateDeck;
            app.modal_input = Input::default();
        }
        KeyCode::Char('r') => {
            if let Some(deck) = app.decks.get(app.selected_deck) {
                app.modal = Modal::RenameDeck;
                app.modal_input = Input::new(deck.name.clone());
            }
        }
        KeyCode::Char('c') if app.store.uses_official_backend() => super::tools::open(app),
        KeyCode::Char(',') => {
            app.modal = Modal::Popup;
            app.popup = super::widgets::Popup::Menu(super::widgets::language_menu());
        }
        // `d` (Decks) and `f` do nothing here: a joystick sends them.
        KeyCode::Delete => {
            app.modal = Modal::ConfirmDeleteDeck;
        }
        KeyCode::Right => collapse(app, false)?,
        KeyCode::Left => collapse(app, true)?,
        _ => {}
    }
    Ok(())
}

fn collapse(app: &mut App, collapsed: bool) -> Result<()> {
    let Some(deck) = app.decks.get(app.selected_deck) else {
        return Ok(());
    };
    if deck.has_children && deck.collapsed != collapsed && app.store.uses_official_backend() {
        crate::anki_backend::set_collapsed(deck.deck_id, collapsed)?;
        app.refresh_decks()?;
    }
    Ok(())
}

pub fn start_study(app: &mut App) -> Result<()> {
    super::study::refill_official_queue(app)?;
    if app.study_queue.is_empty() {
        app.status = tr!("Nessuna carta da studiare adesso", "No cards to study now").into();
    } else {
        app.status.clear();
        app.last_rating = None;
        app.screen = Screen::Study;
        super::study::new_card(app);
    }
    Ok(())
}

/// Deck page between the list and the review, as in Anki (Enter, Enter).
pub fn handle_overview_key(app: &mut App, key: KeyEvent) -> Result<()> {
    if key.modifiers.contains(KeyModifiers::CONTROL) {
        match key.code {
            KeyCode::Char('z') => super::study::undo(app)?,
            KeyCode::Up => super::study::change_limit(app, 1)?,
            KeyCode::Down => super::study::change_limit(app, -1)?,
            _ => {}
        }
        return Ok(());
    }
    match key.code {
        KeyCode::Enter | KeyCode::Char(' ') | KeyCode::Char('s') => start_study(app)?,
        KeyCode::Char('u') => super::study::undo(app)?,
        KeyCode::Esc | KeyCode::Char('d') => {
            app.status.clear();
            app.screen = Screen::DeckBrowser;
            app.refresh_decks()?;
        }
        KeyCode::Char('y') => {
            app.screen = Screen::DeckBrowser;
            super::sync::sync_now(app);
        }
        _ => {}
    }
    Ok(())
}

pub fn draw_overview(frame: &mut Frame, area: Rect, app: &App) {
    use super::face::{fg, BOLD, FAINT, ITALIC, TEXT};
    let Some(deck) = app.decks.get(app.selected_deck) else {
        return;
    };
    let finished = deck.due_total() == 0;
    let count = |label: &str, n: i64| {
        Line::from(vec![
            Span::styled(format!("{label:<12}"), fg(ITALIC)),
            Span::styled(format!("{n:>5}"), fg(TEXT)),
        ])
    };
    let lines = vec![
        Line::styled(deck.name.clone(), fg(BOLD).add_modifier(Modifier::BOLD)),
        Line::default(),
        count(tr!("nuove", "new"), deck.new),
        count(tr!("in corso", "learning"), deck.learning),
        count(tr!("da ripassare", "to review"), deck.review),
        Line::default(),
        Line::styled(
            if finished {
                tr!(
                    "Finito per ora · Ctrl+↑/↓ nuove di oggi · D mazzi",
                    "Done for now · Ctrl+↑/↓ new today · D decks"
                )
            } else {
                tr!(
                    "Invio studia · Ctrl+↑/↓ nuove di oggi · D mazzi",
                    "Enter studies · Ctrl+↑/↓ new today · D decks"
                )
            },
            fg(FAINT),
        ),
        Line::styled(app.status.clone(), fg(ITALIC)),
    ];
    let w = lines.iter().map(Line::width).max().unwrap_or(0) as u16;
    // Room for the status line, so that the block does not move when it appears.
    let (w, h) = (w.max(32), lines.len() as u16);
    let corner = app.face.place(super::face::center_box(area), w, h);
    let rect = Rect::new(corner.x, corner.y, w, h).intersection(area);
    frame.render_widget(Paragraph::new(lines), rect);
}

/// Weeks of the heatmap: 44 past, 8 ahead.
const WEEKS: i64 = 53;
const AHEAD: i64 = 8;
const HEATMAP: u16 = 10;

fn list_height(app: &App) -> u16 {
    app.decks.len().max(1) as u16 + 4
}

/// Size of the deck list, frame included, and of the heatmap when there is room for it.
pub fn size(app: &App, screen: u16) -> (u16, u16) {
    let list = list_height(app);
    let room = !app.heatmap.days.is_empty() && list + HEATMAP + 5 <= screen;
    (110, list + if room { HEATMAP } else { 0 })
}

/// One square per day, a column per week, the present near the right edge.
fn draw_heatmap(frame: &mut Frame, area: Rect, map: &crate::anki_backend::Heatmap) {
    use super::face::{fg, FAINT, ITALIC};
    let done: std::collections::HashMap<i64, i64> = map.days.iter().copied().collect();
    let due: std::collections::HashMap<i64, i64> = map.due.iter().copied().collect();
    let shade = |count: i64| {
        let share = count as f32 / map.average.max(1) as f32;
        match share {
            s if s <= 0.0 => Color::Rgb(0x24, 0x18, 0x1b),
            s if s < 0.4 => Color::Rgb(0x52, 0x2a, 0x3a),
            s if s < 0.9 => Color::Rgb(0x7c, 0x3a, 0x54),
            s if s < 1.6 => Color::Rgb(0xa6, 0x4d, 0x70),
            _ => Color::Rgb(0xcc, 0x6a, 0x90),
        }
    };
    let mut lines = Vec::new();
    for row in 0..7 {
        let mut spans = Vec::new();
        for week in 0..WEEKS {
            let day = (week - (WEEKS - 1 - AHEAD)) * 7 + row - map.weekday;
            let (mark, color) = if day <= 0 {
                let color = shade(done.get(&day).copied().unwrap_or(0));
                (if day == 0 { "◆ " } else { "■ " }, color)
            } else if due.contains_key(&day) {
                ("□ ", FAINT)
            } else {
                ("· ", Color::Rgb(0x24, 0x18, 0x1b))
            };
            spans.push(Span::styled(mark, fg(color)));
        }
        lines.push(Line::from(spans).centered());
    }
    let days = |n: i64| match n {
        1 => tr!("1 giorno", "1 day").to_string(),
        n => trf!("{n} giorni", "{n} days"),
    };
    lines.push(Line::default());
    lines.push(
        Line::styled(
            trf!(
                "media {} carte al giorno · giorni studiati {}% · serie più lunga {} · attuale {}",
                "average {} cards a day · days learned {}% · longest streak {} · current {}",
                map.average,
                map.learned,
                days(map.longest),
                days(map.current)
            ),
            fg(ITALIC),
        )
        .centered(),
    );
    frame.render_widget(Paragraph::new(lines), area);
}

pub fn draw(frame: &mut Frame, area: Rect, app: &App) {
    let mut area = area;
    let list = list_height(app);
    if area.height >= list + HEATMAP && !app.heatmap.days.is_empty() {
        let map = Rect::new(area.x, area.y + list + 1, area.width, HEATMAP - 1);
        draw_heatmap(frame, map, &app.heatmap);
        area.height = list;
    }
    let title = Style::default().add_modifier(Modifier::BOLD);
    let number = |text: String, style: Style| {
        Cell::from(Line::from(text).alignment(Alignment::Right)).style(style)
    };
    let header = Row::new([
        Cell::from(tr!("Mazzo", "Deck")),
        number(tr!("Nuove", "New").into(), title),
        number(tr!("In corso", "Learning").into(), title),
        number(tr!("Ripasso", "Review").into(), title),
        number(tr!("Oggi", "Today").into(), title),
        number(tr!("Totale", "Total").into(), title),
    ])
    .style(title)
    .bottom_margin(1);

    let rows = app.decks.iter().enumerate().map(|(i, d)| {
        let style = if i == app.selected_deck {
            Style::default()
                .bg(Color::Rgb(0x24, 0x16, 0x19))
                .fg(Color::Rgb(0xd2, 0x74, 0x8b))
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default()
        };
        // Zeros stay faint: the decks with something to do stand out.
        let count = |n: i64, color: Color| {
            let color = if n == 0 { super::face::FAINT } else { color };
            number(n.to_string(), Style::default().fg(color))
        };
        Row::new([
            Cell::from(format!(
                "{}{}{}",
                "  ".repeat(d.level),
                match (d.has_children, d.collapsed) {
                    (true, true) => "+ ",
                    (true, false) => "- ",
                    _ => "  ",
                },
                d.name
            )),
            count(d.new, Color::Blue),
            count(d.learning, Color::Yellow),
            count(d.review, Color::Green),
            count(d.due_total(), Color::Reset),
            number(
                d.total.to_string(),
                Style::default().fg(super::face::ITALIC),
            ),
        ])
        .style(style)
    });

    let table = Table::new(
        rows,
        [
            Constraint::Min(20),
            Constraint::Length(8),
            Constraint::Length(9),
            Constraint::Length(8),
            Constraint::Length(8),
            Constraint::Length(8),
        ],
    )
    .column_spacing(2)
    .header(header)
    .block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(super::face::FAINT))
            .padding(Padding::horizontal(1)),
    );
    let mut state = TableState::default().with_selected(Some(app.selected_deck));
    frame.render_stateful_widget(table, area, &mut state);
}
