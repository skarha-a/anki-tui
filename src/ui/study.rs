use anyhow::Result;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::{
    layout::{Alignment, Constraint, Layout, Position, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph, Wrap},
    Frame,
};
use rs_fsrs::Rating;
use serde_json::json;
use std::time::Instant;

use super::widgets::{Entry, Menu, Page, Popup};
use super::{App, Modal, Screen};
use crate::anki_backend::request;
use crate::media_view::{parse_card_text, NF_PLAY};

/// Ignore a second press this soon after flipping (key repeat, joystick bounce).
const FLIP_GUARD_MS: u128 = 250;

pub fn handle_mouse(app: &mut App, event: MouseEvent, screen: Rect) {
    let click = matches!(event.kind, MouseEventKind::Down(MouseButton::Left));
    match event.kind {
        MouseEventKind::ScrollUp => app.face.scroll_up(),
        MouseEventKind::ScrollDown => app.face.scroll_down(),
        MouseEventKind::Moved | MouseEventKind::Down(MouseButton::Left) => {
            let mouse = Position::new(event.column, event.row);
            app.repaint |= app.media.hover(mouse, click, screen);
        }
        _ => {}
    }
}

pub fn handle_key(app: &mut App, key: KeyEvent) -> Result<()> {
    app.repaint |= app.media.end_zoom();
    if key.modifiers.contains(KeyModifiers::CONTROL) {
        match key.code {
            KeyCode::Char('z') => undo(app)?,
            KeyCode::Up => change_limit(app, 1)?,
            KeyCode::Down => change_limit(app, -1)?,
            _ => {}
        }
        return Ok(());
    }
    if key.modifiers.contains(KeyModifiers::ALT) {
        return Ok(());
    }
    // Caps Lock must not disable the keys.
    let code = match key.code {
        KeyCode::Char(c) => KeyCode::Char(c.to_ascii_lowercase()),
        code => code,
    };
    match code {
        KeyCode::Esc | KeyCode::Char('d') => leave(app, Screen::DeckBrowser)?,
        KeyCode::Right if !app.answer_shown => reveal_next(app),
        KeyCode::Left if !app.answer_shown => {
            app.face.revealed = app.face.revealed.saturating_sub(1);
        }
        KeyCode::Up => app.face.scroll_up(),
        KeyCode::Down => app.face.scroll_down(),
        KeyCode::Char(' ') | KeyCode::Enter if !app.answer_shown => flip(app),
        KeyCode::Char(' ') | KeyCode::Enter => rate(app, Rating::Good)?,
        KeyCode::Char('1') => rate(app, Rating::Again)?,
        KeyCode::Char('2') => rate(app, Rating::Hard)?,
        KeyCode::Char('3') => rate(app, Rating::Good)?,
        KeyCode::Char('4') => rate(app, Rating::Easy)?,
        KeyCode::Char('u') => undo(app)?,
        KeyCode::Char('y') => {
            leave(app, Screen::DeckBrowser)?;
            super::sync::sync_now(app);
        }
        KeyCode::Char('m') | KeyCode::Char('r') | KeyCode::F(5) => {
            if let Some(card) = app.study_queue.get(app.study_index) {
                match app.media.replay_sounds(
                    &card.front,
                    &card.back,
                    app.answer_shown,
                    card.answer_includes_question,
                ) {
                    Ok(msg) => app.status = msg,
                    Err(e) => app.status = format!("{e:#}"),
                }
            }
        }
        KeyCode::Char('e') => {
            let Some(card) = app.study_queue.get(app.study_index) else {
                return Ok(());
            };
            if app.store.uses_official_backend() {
                super::window::open(super::window::Target::Edit(card.card.note_id))?;
            } else {
                super::edit::open_from_study(app)?;
            }
        }
        KeyCode::Char('b') => {
            let card = app.study_queue.get(app.study_index).map(|c| c.card.id);
            open_browser(app, card)?;
        }
        _ if !app.store.uses_official_backend() => {}
        // Anki's own keys, plus letters that every keyboard has.
        KeyCode::Char('s') | KeyCode::Char('@') => put_away(app, "suspend", false)?,
        KeyCode::Char('!') => put_away(app, "suspend", true)?,
        KeyCode::Char('-') => put_away(app, "bury", false)?,
        KeyCode::Char('=') => put_away(app, "bury", true)?,
        KeyCode::Char('*') => {
            app.status = operation(app, "mark", false, &[])?;
            let index = app.study_index;
            if let Some(card) = app.study_queue.get_mut(index) {
                card.marked = !card.marked;
            }
        }
        KeyCode::Char('f') => {
            let flag = app.study_queue.get(app.study_index).map_or(0, |c| c.flag);
            app.popup = Popup::Menu(flag_menu(flag));
            app.modal = Modal::Popup;
        }
        KeyCode::Char('i') => {
            let Some(card) = app.study_queue.get(app.study_index) else {
                return Ok(());
            };
            app.popup = Popup::Page(Page {
                title: tr!("Informazioni sulla carta", "Card info").into(),
                lines: request("card_info", json!({ "card_id": card.card.id }))?,
                scroll: 0,
            });
            app.modal = Modal::Popup;
        }
        KeyCode::Delete => {
            app.edit_card_id = app.study_queue.get(app.study_index).map(|c| c.card.id);
            app.edit_return = Screen::Study;
            app.modal = Modal::ConfirmDeleteCard;
        }
        _ => {}
    }
    Ok(())
}

/// Colours of Anki's flags, from 1.
const FLAGS: [Color; 7] = [
    Color::Rgb(0xd6, 0x60, 0x6e),
    Color::Rgb(0xd6, 0x8d, 0x4e),
    Color::Rgb(0x96, 0xb0, 0x8a),
    Color::Rgb(0x6f, 0x94, 0xc4),
    Color::Rgb(0xd2, 0x86, 0xb4),
    Color::Rgb(0x6a, 0xb0, 0xa8),
    Color::Rgb(0xa1, 0x84, 0xc9),
];

fn flag_menu(current: usize) -> Menu {
    let names = [
        tr!("Rossa", "Red"),
        tr!("Arancione", "Orange"),
        tr!("Verde", "Green"),
        tr!("Blu", "Blue"),
        tr!("Rosa", "Pink"),
        tr!("Turchese", "Turquoise"),
        tr!("Viola", "Purple"),
    ];
    let entries = names.iter().enumerate().map(|(i, name)| {
        let hint = if i + 1 == current {
            tr!("Invio la toglie", "Enter removes it")
        } else {
            ""
        };
        Entry::new(*name, hint, format!("flag:{}", i + 1))
    });
    Menu::new(tr!("Bandierina", "Flag"), entries.collect())
        .select(&format!("flag:{}", current.max(1)))
}

/// The same flag again removes it, as in Anki.
pub fn set_flag(app: &mut App, flag: usize) -> Result<()> {
    app.status = operation(app, "flag", false, &[flag.to_string()])?;
    let index = app.study_index;
    if let Some(card) = app.study_queue.get_mut(index) {
        card.flag = if card.flag == flag { 0 } else { flag };
    }
    Ok(())
}

/// A command of the browser on this card, or on all the cards of its note.
fn operation(app: &App, op: &str, note: bool, values: &[String]) -> Result<String> {
    let Some(card) = app.study_queue.get(app.study_index) else {
        return Ok(String::new());
    };
    let (id, nid) = (card.card.id, card.card.note_id);
    let args = if note {
        json!({ "op": op, "ids": [nid], "notes": true, "current": nid, "values": values })
    } else {
        json!({ "op": op, "ids": [id], "current": id, "values": values })
    };
    request("operation", args)
}

/// Suspend or bury, then the next card.
fn put_away(app: &mut App, op: &str, note: bool) -> Result<()> {
    if app.study_queue.get(app.study_index).is_none() {
        return Ok(());
    }
    let message = operation(app, op, note, &[])?;
    app.media.stop_audio();
    app.last_rating = None;
    reload(app)?;
    app.status = trf!("{message} · Ctrl+z annulla", "{message} · Ctrl+z undoes");
    Ok(())
}

/// The browser in its own window, on this card if there is one.
pub fn open_browser(app: &mut App, card: Option<i64>) -> Result<()> {
    if app.store.uses_official_backend() {
        super::window::open(super::window::Target::Browser(card.unwrap_or(0)))
    } else {
        super::browse::open(app, card)
    }
}

fn flip(app: &mut App) {
    app.answer_shown = true;
    app.face.scroll = 0;
    app.flipped_at = Instant::now();
}

/// Same rule as the card template: opening the last cloze also flips the card,
/// unless the card scrolls; then one more press flips it.
fn reveal_next(app: &mut App) {
    let clozes = app
        .study_queue
        .get(app.study_index)
        .and_then(|card| card.face.as_ref())
        .map_or(0, |face| face.clozes);
    if app.face.revealed < clozes {
        app.face.revealed += 1;
        if app.face.revealed < clozes || app.face.overflow > 0 {
            return;
        }
    }
    flip(app);
}

/// Ask for the queue again after an edit or a visit to the browser. The same card stays
/// as it was, open or covered.
pub fn refresh_card(app: &mut App) -> Result<()> {
    let shown = app.study_queue.get(app.study_index).map(|c| c.card.id);
    refill_official_queue(app)?;
    app.repaint = true;
    app.media.reset();
    if app.study_queue.is_empty() {
        leave(app, Screen::Overview)
    } else {
        app.screen = Screen::Study;
        if app.study_queue.first().map(|c| c.card.id) != shown {
            new_card(app);
        }
        Ok(())
    }
}

/// Another window changed something: redraw only if this card is different now.
pub fn follow_changes(app: &mut App) -> Result<()> {
    let look = |app: &App| {
        app.study_queue
            .get(app.study_index)
            .map(|c| (c.card.id, c.front.clone(), c.back.clone(), c.tags.clone()))
    };
    let before = look(app);
    let old = app.study_queue.clone();
    let index = app.study_index;
    refill_official_queue(app)?;
    if look(app) != before {
        app.study_queue = old;
        app.study_index = index;
        refresh_card(app)?;
    }
    Ok(())
}

/// A new card is on screen: everything covered.
pub fn new_card(app: &mut App) {
    app.answer_shown = false;
    app.face = app.face.next();
    app.study_started_at = Instant::now();
}

fn leave(app: &mut App, screen: Screen) -> Result<()> {
    app.media.reset();
    app.screen = screen;
    app.status.clear();
    app.refresh_decks()
}

/// Reload the queue; with nothing left, go to the deck page like Anki does.
fn reload(app: &mut App) -> Result<()> {
    refill_official_queue(app)?;
    if app.study_queue.is_empty() {
        leave(app, Screen::Overview)
    } else {
        new_card(app);
        Ok(())
    }
}

pub fn undo(app: &mut App) -> Result<()> {
    if !app.store.uses_official_backend() {
        return Ok(());
    }
    let message = crate::anki_backend::undo()?;
    app.refresh_decks()?;
    if app.screen == Screen::Study || (app.screen == Screen::Overview && app.study_done > 0) {
        app.screen = Screen::Study;
        app.last_rating = None;
        reload(app)?;
    } else if app.screen == Screen::Browse {
        super::browse::reload(app)?;
    }
    app.status = message;
    Ok(())
}

pub fn change_limit(app: &mut App, step: i64) -> Result<()> {
    if !app.store.uses_official_backend() {
        return Ok(());
    }
    let message = crate::anki_backend::new_limit(step)?;
    app.refresh_decks()?;
    if app.screen == Screen::Study {
        let shown = app.study_queue.get(app.study_index).map(|c| c.card.id);
        refill_official_queue(app)?;
        if app.study_queue.is_empty() {
            leave(app, Screen::Overview)?;
        } else if app.study_queue.first().map(|c| c.card.id) != shown {
            new_card(app);
        }
    }
    app.status = message;
    Ok(())
}

fn rate(app: &mut App, rating: Rating) -> Result<()> {
    if !app.answer_shown || app.flipped_at.elapsed().as_millis() < FLIP_GUARD_MS {
        return Ok(());
    }
    let Some(current) = app.study_queue.get(app.study_index).cloned() else {
        return Ok(());
    };
    app.status.clear();
    app.media.stop_audio();
    if app.store.uses_official_backend() {
        let Some(deck_id) = app.current_deck_id() else {
            return Ok(());
        };
        app.study_queue = crate::anki_backend::answer_card(
            current.card.id,
            rating as i32,
            app.study_started_at.elapsed().as_millis(),
            &current.scheduling_states_hex,
            deck_id,
            QUEUE,
        )?;
        app.study_index = 0;
    } else {
        let (updated, _) = app.scheduler.review(&current.card, rating);
        app.store.update_card_schedule(&updated, rating as i32)?;
        app.study_index += 1;
        if app.study_index >= app.study_queue.len() {
            refill_official_queue(app)?;
        }
    }
    app.study_done += 1;
    app.last_rating = Some(rating);
    let mut sound = match rating {
        Rating::Again => "again",
        Rating::Hard => "hard",
        Rating::Good => "good",
        Rating::Easy => "easy",
    };
    if app.store.uses_official_backend() {
        // As the desktop add-on: promoted to review, or suspended as a leech.
        match (
            current.queue_kind,
            crate::anki_backend::card_queue(current.card.id)?,
        ) {
            (0 | 1, 2) => sound = "graduate",
            (_, -1) => sound = "suspended",
            _ => {}
        }
    }
    app.media.play_answer_sound(sound);
    if app.study_queue.is_empty() {
        app.media.play_answer_sound("finish.deck");
        leave(app, Screen::Overview)?;
        app.status = trf!("{} carte ripassate", "{} cards reviewed", app.study_done);
    } else {
        new_card(app);
    }
    Ok(())
}

/// The scheduler is asked again after every answer, so one card is enough.
pub const QUEUE: usize = 1;

pub fn refill_official_queue(app: &mut App) -> Result<()> {
    if let Some(deck_id) = app.current_deck_id() {
        app.study_queue = app.store.next_study_queue(deck_id, QUEUE)?;
    } else {
        app.study_queue.clear();
    }
    app.study_index = 0;
    Ok(())
}

pub fn draw(frame: &mut Frame, area: Rect, app: &mut App) {
    use super::face;
    let Some(card) = app.study_queue.get(app.study_index).cloned() else {
        return;
    };
    // Fallback (standalone collection): show the plain fields.
    app.media.begin_frame();
    let content = card.face.clone().unwrap_or_else(|| plain_face(&card));
    app.media.prepare_face(
        (card.card.id, app.answer_shown),
        &face::sources(&content),
        face::is_atlas(&content),
        if app.answer_shown {
            &card.back
        } else {
            &card.front
        },
    );
    face::draw(
        frame,
        area,
        &content,
        app.answer_shown,
        &mut app.face,
        &mut app.media,
    );
    draw_bar(frame, area, app, &card);
    app.media.draw_zoom(frame);
}

fn plain_face(card: &crate::models::StudyCard) -> crate::models::CardFace {
    use crate::media_view::{parse_flow, FlowItem};
    use crate::models::{CardFace, FaceBlock, FaceRun};
    let blocks = |raw: &str| -> Vec<FaceBlock> {
        parse_flow(raw)
            .into_iter()
            .flat_map(|item| match item {
                FlowItem::Image(source) => vec![FaceBlock::Image { source, cloze: -1 }],
                FlowItem::Text(text) => text
                    .lines()
                    .map(|line| FaceBlock::Text {
                        runs: vec![FaceRun {
                            text: line.into(),
                            cloze: -1,
                            ..FaceRun::default()
                        }],
                    })
                    .collect(),
            })
            .collect()
    };
    CardFace {
        front: blocks(&card.front),
        extra: blocks(&card.back),
        ..CardFace::default()
    }
}

const RATINGS: [(Rating, &str, Color); 4] = [
    (Rating::Again, "Again", Color::Rgb(0xd6, 0x60, 0x6e)),
    (Rating::Hard, "Hard", Color::Rgb(0xc3, 0xb1, 0x92)),
    (Rating::Good, "Good", Color::Rgb(0x96, 0xb0, 0x8a)),
    (Rating::Easy, "Easy", Color::Rgb(0xd2, 0x74, 0x8b)),
];

/// Bottom line: deck counts on the question, the four grades on the answer.
/// Right under the question, so it moves with the card.
fn draw_bar(frame: &mut Frame, area: Rect, app: &App, card: &crate::models::StudyCard) {
    use super::face::{fg, FAINT, ITALIC};
    let mut spans = Vec::new();
    if app.answer_shown {
        for (i, (rating, name, color)) in RATINGS.iter().enumerate() {
            let interval = card
                .answer_intervals
                .get(i)
                .cloned()
                .unwrap_or_else(|| app.scheduler.preview_intervals(&card.card)[i].1.clone());
            if i > 0 {
                spans.push(Span::raw("    "));
            }
            let mut style = fg(*color);
            if *rating == Rating::Good {
                style = style.add_modifier(Modifier::BOLD); // Enter
            }
            spans.push(Span::styled(format!("{name} "), style));
            spans.push(Span::styled(interval, fg(ITALIC)));
        }
    } else {
        // Echo of the grade just given: the counts take its colour.
        let echo = app
            .last_rating
            .filter(|_| app.study_started_at.elapsed().as_millis() < 700)
            .and_then(|rating| RATINGS.iter().find(|r| r.0 == rating))
            .map(|r| r.2);
        for (i, count) in card.counts.iter().enumerate() {
            if i > 0 {
                spans.push(Span::styled(" + ", fg(FAINT)));
            }
            let mut style = fg(echo.unwrap_or(FAINT));
            if i == card.queue_kind {
                style = style.add_modifier(Modifier::UNDERLINED);
            }
            spans.push(Span::styled(count.to_string(), style));
        }
    }
    if app.face.overflow > 0 {
        spans.push(Span::styled("   ↑↓", fg(FAINT)));
    }
    if let Some(color) = card.flag.checked_sub(1).and_then(|i| FLAGS.get(i)) {
        spans.push(Span::styled("   ⚑", fg(*color)));
    }
    if card.marked {
        spans.push(Span::styled("   ★", fg(RATINGS[1].2)));
    }
    let place = app.face.bar;
    let row =
        |y: u16| Rect::new(place.x, y, area.right().saturating_sub(place.x), 1).intersection(area);
    frame.render_widget(Line::from(spans), row(place.y));
    if !app.status.is_empty() {
        frame.render_widget(
            Line::styled(app.status.clone(), fg(ITALIC)),
            row(place.y + 1),
        );
    }
}

pub struct CardPreview<'a> {
    pub front: &'a str,
    pub back: &'a str,
    pub front_document: Option<&'a crate::models::CardDocument>,
    pub back_document: Option<&'a crate::models::CardDocument>,
    pub answer_shown: bool,
    pub answer_includes_question: bool,
    pub title_prefix: Option<&'a str>,
}

/// Study-style card face (question centered / answer with FrontSide + hr + Back).
/// Used by Study and by Edit's live preview pane.
///
/// Images are placed in document order (where `<img>` appears in the field).
pub fn draw_card_preview(
    frame: &mut Frame,
    area: Rect,
    preview: CardPreview<'_>,
    mut media: Option<&mut crate::media_view::MediaSession>,
) {
    use crate::media_view::{parse_flow, FlowItem};

    let CardPreview {
        front: front_raw,
        back: back_raw,
        front_document,
        back_document,
        answer_shown,
        answer_includes_question,
        title_prefix,
    } = preview;

    let side = if answer_shown && !answer_includes_question {
        parse_card_text(&format!("{front_raw}\n{back_raw}"))
    } else if answer_shown {
        parse_card_text(back_raw)
    } else {
        parse_card_text(front_raw)
    };

    let kind = if side.has_sound() {
        if answer_shown {
            trf!("Risposta  {NF_PLAY}", "Answer  {NF_PLAY}")
        } else {
            trf!("Domanda  {NF_PLAY}", "Question  {NF_PLAY}")
        }
    } else if answer_shown {
        tr!("Risposta", "Answer").into()
    } else {
        tr!("Domanda", "Question").into()
    };
    let title = match title_prefix {
        Some(p) => format!(" {p} · {kind} "),
        None => format!(" {kind} "),
    };
    let border_style = Style::default().fg(if answer_shown {
        Color::Green
    } else {
        Color::Cyan
    });

    let block = Block::default()
        .borders(Borders::ALL)
        .title(title)
        .border_style(border_style);
    let inner = block.inner(area);
    frame.render_widget(block, area);

    #[derive(Clone)]
    enum Row {
        Text {
            lines: Vec<Line<'static>>,
            alignment: Alignment,
            background: Option<Color>,
        },
        Separator,
        Blank,
        Image {
            source: String,
        },
        Audio {
            count: usize,
        },
    }

    let mut rows: Vec<Row> = Vec::new();
    let front_style = if answer_shown {
        Style::default().fg(Color::DarkGray)
    } else {
        Style::default()
            .fg(Color::White)
            .add_modifier(Modifier::BOLD)
    };
    let back_style = Style::default()
        .fg(Color::White)
        .add_modifier(Modifier::BOLD);

    let push_text_rows = |rows: &mut Vec<Row>, text: String, style: Style| {
        // Leading blank lines (after <img>, etc.) become explicit Blank rows.
        let mut rest = text.as_str();
        while let Some(r) = rest.strip_prefix('\n') {
            rows.push(Row::Blank);
            rest = r;
        }
        if !rest.is_empty() {
            rows.push(Row::Text {
                lines: text_lines(rest, style),
                alignment: Alignment::Center,
                background: None,
            });
        } else if text.is_empty() {
            rows.push(Row::Blank);
        }
    };

    let official_document = if answer_shown {
        back_document
    } else {
        front_document
    };

    if let Some(document) = official_document {
        use crate::models::CardBlock;
        for block in &document.blocks {
            match block {
                CardBlock::Text {
                    runs,
                    alignment,
                    background,
                } => rows.push(Row::Text {
                    lines: styled_document_lines(runs),
                    alignment: parse_alignment(alignment),
                    background: parse_card_color(background),
                }),
                CardBlock::Separator => rows.push(Row::Separator),
                CardBlock::Image { source } => rows.push(Row::Image {
                    source: source.clone(),
                }),
                CardBlock::Audio { sources } => rows.push(Row::Audio {
                    count: sources.len(),
                }),
                CardBlock::Spacer => rows.push(Row::Blank),
            }
        }
        if let Some(background) = parse_card_color(&document.background) {
            frame.render_widget(
                Block::default().style(Style::default().bg(background)),
                inner,
            );
        }
    } else {
        // Standalone cards do not have official rendered template metadata.
        if !answer_shown || !answer_includes_question {
            for item in parse_flow(front_raw) {
                match item {
                    FlowItem::Text(t) => push_text_rows(&mut rows, t, front_style),
                    FlowItem::Image(source) => rows.push(Row::Image { source }),
                }
            }
        }
        if answer_shown && !answer_includes_question {
            rows.push(Row::Separator);
        }
        if answer_shown {
            for item in parse_flow(back_raw) {
                match item {
                    FlowItem::Text(t) => push_text_rows(&mut rows, t, back_style),
                    FlowItem::Image(source) => rows.push(Row::Image { source }),
                }
            }
        }
    }

    if rows.is_empty() {
        frame.render_widget(
            Paragraph::new("(empty)")
                .alignment(Alignment::Center)
                .style(front_style),
            inner,
        );
        return;
    }

    let horizontal_margin: u16 = if inner.width >= 8 { 2 } else { 0 };
    let text_width = inner
        .width
        .saturating_sub(horizontal_margin.saturating_mul(2))
        .max(1);

    // Fixed block heights (image capped), then center the card's document flow.
    let row_heights: Vec<u16> = rows
        .iter()
        .map(|r| match r {
            Row::Text { lines, .. } => lines
                .iter()
                .map(|line| line.width().max(1).div_ceil(text_width as usize))
                .sum::<usize>()
                .clamp(1, 16) as u16,
            Row::Separator => 3,
            Row::Blank => 1,
            Row::Image { source } => media
                .as_ref()
                .and_then(|session| {
                    session.image_cell_size_for(
                        source,
                        ratatui::layout::Size::new(inner.width, inner.height.saturating_sub(6)),
                    )
                })
                .map(|size| size.height.max(4))
                .unwrap_or(1),
            Row::Audio { .. } => 1,
        })
        .collect();

    let content_h: u16 = row_heights.iter().sum();
    let spare = inner.height.saturating_sub(content_h);
    let pad_top = spare / 2;
    let pad_bottom = spare.saturating_sub(pad_top);

    let mut constraints: Vec<Constraint> = Vec::with_capacity(rows.len() + 2);
    if pad_top > 0 {
        constraints.push(Constraint::Length(pad_top));
    }
    for h in &row_heights {
        constraints.push(Constraint::Length(*h));
    }
    if pad_bottom > 0 {
        constraints.push(Constraint::Length(pad_bottom));
    }

    let chunks = Layout::vertical(constraints).split(inner);
    let row_chunks = if pad_top > 0 {
        &chunks[1..1 + rows.len()]
    } else {
        &chunks[..rows.len()]
    };

    for (row, rect) in rows.iter().zip(row_chunks.iter()) {
        let content_rect = Rect {
            x: rect.x.saturating_add(horizontal_margin),
            y: rect.y,
            width: rect
                .width
                .saturating_sub(horizontal_margin.saturating_mul(2)),
            height: rect.height,
        };
        match row {
            Row::Text {
                lines,
                alignment,
                background,
            } => {
                let mut style = Style::default();
                if let Some(background) = background {
                    style = style.bg(*background);
                }
                frame.render_widget(
                    Paragraph::new(lines.clone())
                        .alignment(*alignment)
                        .style(style)
                        .wrap(Wrap { trim: false }),
                    content_rect,
                );
            }
            Row::Separator => {
                let line = Line::from(Span::styled(
                    "─".repeat(content_rect.width as usize),
                    Style::default().fg(Color::DarkGray),
                ));
                frame.render_widget(
                    Paragraph::new(vec![Line::from(""), line, Line::from("")]),
                    content_rect,
                );
            }
            Row::Blank => {
                frame.render_widget(Paragraph::new(""), *rect);
            }
            Row::Image { source } => {
                if let Some(ref mut m) = media {
                    if m.has_ready_image_for(source) {
                        m.render_image_for(frame, *rect, source);
                    } else {
                        draw_image_placeholder(frame, content_rect, source);
                    }
                } else {
                    draw_image_placeholder(frame, content_rect, source);
                }
            }
            Row::Audio { count } => draw_audio_buttons(frame, content_rect, *count),
        }
    }
}

fn styled_document_lines(runs: &[crate::models::CardTextRun]) -> Vec<Line<'static>> {
    let mut lines = vec![Vec::new()];
    for run in runs {
        let mut style = Style::default();
        if let Some(color) = parse_card_color(&run.color) {
            style = style.fg(color);
        }
        if run.bold {
            style = style.add_modifier(Modifier::BOLD);
        }
        if run.italic {
            style = style.add_modifier(Modifier::ITALIC);
        }
        if run.underline {
            style = style.add_modifier(Modifier::UNDERLINED);
        }
        if run.crossed_out {
            style = style.add_modifier(Modifier::CROSSED_OUT);
        }
        for (index, part) in run.text.split('\n').enumerate() {
            if index > 0 {
                lines.push(Vec::new());
            }
            if !part.is_empty() {
                lines
                    .last_mut()
                    .expect("document line")
                    .push(Span::styled(part.to_string(), style));
            }
        }
    }
    lines.into_iter().map(Line::from).collect()
}

fn parse_alignment(value: &str) -> Alignment {
    match value.trim().to_ascii_lowercase().as_str() {
        "left" | "start" => Alignment::Left,
        "right" | "end" => Alignment::Right,
        _ => Alignment::Center,
    }
}

pub(super) fn parse_card_color(value: &str) -> Option<Color> {
    let value = value.trim().to_ascii_lowercase();
    if value.is_empty() || matches!(value.as_str(), "transparent" | "none" | "inherit") {
        return None;
    }
    if let Some(hex) = value.strip_prefix('#') {
        let expanded;
        let hex = if hex.len() == 3 {
            expanded = hex.chars().flat_map(|ch| [ch, ch]).collect::<String>();
            expanded.as_str()
        } else {
            hex
        };
        if hex.len() >= 6 {
            let red = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let green = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let blue = u8::from_str_radix(&hex[4..6], 16).ok()?;
            return Some(Color::Rgb(red, green, blue));
        }
    }
    if let Some(rgb) = value.strip_prefix("rgb(").and_then(|v| v.strip_suffix(')')) {
        let channels: Vec<_> = rgb
            .split(',')
            .filter_map(|part| part.trim().parse::<u8>().ok())
            .collect();
        if channels.len() == 3 {
            return Some(Color::Rgb(channels[0], channels[1], channels[2]));
        }
    }
    match value.as_str() {
        "black" => Some(Color::Black),
        "white" => Some(Color::White),
        "red" => Some(Color::Red),
        "green" => Some(Color::Green),
        "yellow" => Some(Color::Yellow),
        "blue" => Some(Color::Blue),
        "magenta" | "fuchsia" => Some(Color::Magenta),
        "cyan" | "aqua" => Some(Color::Cyan),
        "gray" | "grey" => Some(Color::Gray),
        _ => None,
    }
}

fn draw_image_placeholder(frame: &mut Frame, area: Rect, source: &str) {
    frame.render_widget(
        Paragraph::new(trf!("[immagine: {source}]", "[image: {source}]"))
            .alignment(Alignment::Center),
        area,
    );
}

fn draw_audio_buttons(frame: &mut Frame, area: Rect, count: usize) {
    let mut spans = Vec::new();
    for index in 0..count {
        if index > 0 {
            spans.push(Span::raw("    "));
        }
        spans.push(Span::styled(
            NF_PLAY.to_string(),
            Style::default()
                .fg(Color::White)
                .add_modifier(Modifier::BOLD),
        ));
    }
    frame.render_widget(
        Paragraph::new(Line::from(spans)).alignment(Alignment::Center),
        area,
    );
}

fn text_lines(text: &str, style: Style) -> Vec<Line<'static>> {
    // Preserve blank lines from the field (e.g. empty line under <img>).
    if text.is_empty() {
        return vec![Line::from("")];
    }
    if text.trim().is_empty() {
        return text.lines().map(|_| Line::from("")).collect();
    }
    text.lines()
        .map(|l| {
            if l.trim().is_empty() {
                Line::from("")
            } else {
                Line::from(spans_with_play_icon(l, style))
            }
        })
        .collect()
}

/// Highlight Nerd Font play glyphs in cyan so they read as buttons.
fn spans_with_play_icon(text: &str, style: Style) -> Vec<Span<'static>> {
    let play_style = Style::default()
        .fg(Color::Cyan)
        .add_modifier(Modifier::BOLD);
    let mut spans = Vec::new();
    let mut rest = text;
    while let Some(idx) = rest.find(NF_PLAY) {
        if idx > 0 {
            spans.push(Span::styled(rest[..idx].to_string(), style));
        }
        spans.push(Span::styled(NF_PLAY.to_string(), play_style));
        rest = &rest[idx + NF_PLAY.len()..];
    }
    if !rest.is_empty() || spans.is_empty() {
        spans.push(Span::styled(rest.to_string(), style));
    }
    spans
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{CardBlock, CardDocument, CardTextRun};
    use ratatui::{backend::TestBackend, Terminal};

    #[test]
    fn parses_template_colors() {
        assert_eq!(parse_card_color("#00aaaa"), Some(Color::Rgb(0, 170, 170)));
        assert_eq!(parse_card_color("#9CF"), Some(Color::Rgb(153, 204, 255)));
        assert_eq!(
            parse_card_color("rgb(255, 0, 255)"),
            Some(Color::Rgb(255, 0, 255))
        );
        assert_eq!(parse_card_color("transparent"), None);
    }

    #[test]
    fn renders_official_document_styles_and_audio_on_one_line() {
        let document = CardDocument {
            background: "black".into(),
            blocks: vec![
                CardBlock::Text {
                    runs: vec![CardTextRun {
                        text: "Meaning: To avoid something.".into(),
                        color: "#00aaaa".into(),
                        italic: true,
                        ..CardTextRun::default()
                    }],
                    alignment: "left".into(),
                    background: "black".into(),
                },
                CardBlock::Separator,
                CardBlock::Audio {
                    sources: vec!["one.mp3".into(), "two.mp3".into(), "three.mp3".into()],
                },
            ],
        };
        let mut terminal = Terminal::new(TestBackend::new(80, 14)).unwrap();
        terminal
            .draw(|frame| {
                draw_card_preview(
                    frame,
                    frame.area(),
                    CardPreview {
                        front: "",
                        back: "",
                        front_document: Some(&document),
                        back_document: Some(&document),
                        answer_shown: true,
                        answer_includes_question: true,
                        title_prefix: None,
                    },
                    None,
                );
            })
            .unwrap();

        let buffer = terminal.backend().buffer();
        let rendered = buffer
            .content
            .iter()
            .map(|cell| cell.symbol())
            .collect::<String>();
        assert!(rendered.contains("Meaning: To avoid something."));
        assert_eq!(rendered.matches(NF_PLAY).count(), 3);

        let meaning_cell = buffer
            .content
            .iter()
            .find(|cell| cell.symbol() == "M")
            .unwrap();
        assert_eq!(meaning_cell.fg, Color::Rgb(0, 170, 170));
        assert!(meaning_cell.modifier.contains(Modifier::ITALIC));
    }
}
