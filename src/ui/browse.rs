use super::common::{draw_input_field, input_from_key, truncate};
use super::face::FAINT;
use super::{App, Modal, Screen};
use anyhow::Result;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{
    layout::{Constraint, Layout, Rect},
    style::{Color, Modifier, Style},
    widgets::{Block, Borders, Padding, Paragraph, Row, Table, TableState, Wrap},
    Frame,
};
use std::time::Instant;
use tui_input::Input;

const LIMIT: i64 = 500;

/// Open on the current deck; from the review, on the card being studied.
pub fn open(app: &mut App, card: Option<i64>) -> Result<()> {
    app.browse_return = app.screen;
    if app.store.uses_official_backend() {
        if let Some(id) = app.current_deck_id() {
            crate::anki_backend::select_deck(id)?;
        }
        app.browse_query = Input::new(match card {
            Some(id) => format!("cid:{id}"),
            None => "deck:current ".into(),
        });
    } else {
        app.browse_query = Input::default();
    }
    app.browse_focus_query = false;
    app.browse_selected = 0;
    app.media.reset();
    app.repaint = true;
    app.screen = Screen::Browse;
    reload(app)
}

/// The same card stays selected when it is still in the list.
pub fn reload(app: &mut App) -> Result<()> {
    app.browse_typed = None;
    let selected = app
        .browse_rows
        .get(app.browse_selected)
        .map(|row| row.card_id);
    match app.store.browse(app.browse_query.value(), LIMIT) {
        Ok(rows) => app.browse_rows = rows,
        Err(_) => {
            // Usually a search still being typed, such as `deck:"`.
            app.status = tr!("Ricerca non valida", "Invalid search").into();
            return Ok(());
        }
    }
    app.browse_selected = app
        .browse_rows
        .iter()
        .position(|row| Some(row.card_id) == selected)
        .unwrap_or(app.browse_selected)
        .min(app.browse_rows.len().saturating_sub(1));
    app.status = match app.browse_rows.len() as i64 {
        LIMIT => trf!(
            "Prime {LIMIT} carte: affina la ricerca per le altre",
            "First {LIMIT} cards: narrow the search for the others"
        ),
        1 => tr!("1 carta", "1 card").into(),
        n => trf!("{n} carte", "{n} cards"),
    };
    Ok(())
}

/// Search shortly after the last key, not on every key.
pub fn tick(app: &mut App) -> Result<()> {
    if app.screen == Screen::Browse
        && app
            .browse_typed
            .is_some_and(|t| t.elapsed().as_millis() > 300)
    {
        reload(app)?;
    }
    Ok(())
}

pub fn handle_key(app: &mut App, key: KeyEvent) -> Result<()> {
    if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('z') {
        return super::study::undo(app);
    }
    if app.browse_focus_query {
        match key.code {
            KeyCode::Esc | KeyCode::Enter | KeyCode::Down => {
                app.browse_focus_query = false;
                if app.browse_typed.is_some() {
                    reload(app)?;
                }
            }
            _ => {
                if input_from_key(&mut app.browse_query, key) {
                    app.browse_typed = Some(Instant::now());
                }
            }
        }
        return Ok(());
    }

    let last = app.browse_rows.len().saturating_sub(1);
    let row = app.browse_rows.get(app.browse_selected).cloned();
    match key.code {
        KeyCode::Esc => {
            app.status.clear();
            if app.browse_return == Screen::Study {
                super::study::refresh_card(app)?;
            } else {
                app.screen = Screen::DeckBrowser;
            }
            app.refresh_decks()?;
        }
        KeyCode::Char('/') => app.browse_focus_query = true,
        KeyCode::Up | KeyCode::Char('k') => {
            app.browse_selected = app.browse_selected.saturating_sub(1);
        }
        KeyCode::Down | KeyCode::Char('j') => {
            app.browse_selected = (app.browse_selected + 1).min(last);
        }
        KeyCode::PageUp => app.browse_selected = app.browse_selected.saturating_sub(20),
        KeyCode::PageDown => app.browse_selected = (app.browse_selected + 20).min(last),
        KeyCode::Home => app.browse_selected = 0,
        KeyCode::End => app.browse_selected = last,
        KeyCode::Enter | KeyCode::Char('e') => {
            if let Some(row) = row {
                super::edit::open_from_browse(app, row);
            }
        }
        KeyCode::Char('s') => {
            if let Some(row) = row {
                app.store.set_card_suspended(row.card_id, !row.suspended)?;
                reload(app)?;
                app.status = if row.suspended {
                    tr!("Carta riattivata", "Card unsuspended").into()
                } else {
                    tr!("Carta sospesa", "Card suspended").into()
                };
            }
        }
        KeyCode::Delete => {
            if let Some(row) = row {
                app.edit_card_id = Some(row.card_id);
                app.edit_return = Screen::Browse;
                app.modal = Modal::ConfirmDeleteCard;
            }
        }
        // Capital: a joystick sends plain `f`.
        KeyCode::Char('F') => {
            if let Some(row) = row {
                app.store.forget_card(row.card_id)?;
                reload(app)?;
                app.status = tr!(
                    "Carta riportata a nuova · Ctrl+z annulla",
                    "Card reset to new · Ctrl+z undoes"
                )
                .into();
            }
        }
        _ => {}
    }
    Ok(())
}

pub fn draw(frame: &mut Frame, area: Rect, app: &App) {
    let chunks = Layout::vertical([
        Constraint::Length(3),
        Constraint::Min(0),
        Constraint::Length((area.height / 3).min(16)),
    ])
    .areas::<3>(area);
    draw_input_field(
        frame,
        chunks[0],
        tr!(" Cerca · / per scrivere ", " Search · / to type "),
        &app.browse_query,
        app.browse_focus_query,
    );
    let border = Style::default().fg(FAINT);
    let header = Row::new([
        tr!("Mazzo", "Deck"),
        tr!("Domanda", "Question"),
        tr!("Scadenza", "Due"),
        tr!("Ripassi", "Reviews"),
        tr!("Errori", "Lapses"),
    ])
    .style(Style::default().add_modifier(Modifier::BOLD))
    .bottom_margin(1);
    let rows = app.browse_rows.iter().enumerate().map(|(i, r)| {
        let style = if i == app.browse_selected {
            Style::default()
                .bg(Color::Rgb(0x24, 0x16, 0x19))
                .fg(Color::Rgb(0xd2, 0x74, 0x8b))
                .add_modifier(Modifier::BOLD)
        } else if r.suspended {
            Style::default().fg(FAINT)
        } else {
            Style::default()
        };
        let due = if r.suspended {
            tr!("sospesa", "suspended").into()
        } else if r.due_label.is_empty() {
            r.due.format("%Y-%m-%d").to_string()
        } else {
            r.due_label.replace("New #", tr!("nuova ", "new "))
        };
        Row::new([
            r.deck_name.rsplit("::").next().unwrap_or("").to_string(),
            truncate(&one_line(&r.front), 160),
            due,
            r.reps.to_string(),
            r.lapses.to_string(),
        ])
        .style(style)
    });
    let table = Table::new(
        rows,
        [
            Constraint::Length(26),
            Constraint::Min(20),
            Constraint::Length(16),
            Constraint::Length(7),
            Constraint::Length(6),
        ],
    )
    .column_spacing(2)
    .header(header)
    .block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(border)
            .padding(Padding::horizontal(1)),
    );
    let mut state = TableState::default().with_selected(Some(app.browse_selected));
    frame.render_stateful_widget(table, chunks[1], &mut state);

    // The whole answer of the selected card.
    let text = app
        .browse_rows
        .get(app.browse_selected)
        .map(|r| {
            let mut text = r.back.trim().to_string();
            if !r.tags.is_empty() {
                text.push_str(&format!("\n\n{}", r.tags));
            }
            text
        })
        .unwrap_or_default();
    frame.render_widget(
        Paragraph::new(text).wrap(Wrap { trim: true }).block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(border)
                .title(tr!(" Risposta ", " Answer "))
                .padding(Padding::horizontal(1)),
        ),
        chunks[2],
    );
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}
