use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{
    layout::Rect,
    style::{Color, Modifier, Style},
    text::Line,
    widgets::{Block, Borders, Paragraph},
    Frame,
};
use tui_input::{Input, InputRequest};
use unicode_width::UnicodeWidthChar;

pub fn input_from_key(input: &mut Input, key: KeyEvent) -> bool {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let req = match key.code {
        KeyCode::Char('u') if ctrl => Some(InputRequest::DeleteLine),
        KeyCode::Char('w') | KeyCode::Backspace if ctrl => Some(InputRequest::DeletePrevWord),
        KeyCode::Left if ctrl => Some(InputRequest::GoToPrevWord),
        KeyCode::Right if ctrl => Some(InputRequest::GoToNextWord),
        KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
            Some(InputRequest::InsertChar(c))
        }
        KeyCode::Backspace => Some(InputRequest::DeletePrevChar),
        KeyCode::Delete => Some(InputRequest::DeleteNextChar),
        KeyCode::Left => Some(InputRequest::GoToPrevChar),
        KeyCode::Right => Some(InputRequest::GoToNextChar),
        KeyCode::Home => Some(InputRequest::GoToStart),
        KeyCode::End => Some(InputRequest::GoToEnd),
        _ => None,
    };
    if let Some(req) = req {
        let _ = input.handle(req);
        true
    } else {
        false
    }
}

/// Insert a clipboard / bracketed-paste payload at the caret.
pub fn input_insert_text(input: &mut Input, text: &str) {
    for ch in text.chars() {
        let _ = input.handle(InputRequest::InsertChar(ch));
    }
}

/// Draw a bordered text field and place the terminal cursor at the real
/// `tui_input` caret (not glued to the end of the string).
pub fn draw_input_field(frame: &mut Frame, area: Rect, title: &str, input: &Input, focused: bool) {
    draw_input_field_ex(frame, area, title, input, focused, false);
}

pub fn draw_input_field_secret(
    frame: &mut Frame,
    area: Rect,
    title: &str,
    input: &Input,
    focused: bool,
) {
    draw_input_field_ex(frame, area, title, input, focused, true);
}

fn draw_input_field_ex(
    frame: &mut Frame,
    area: Rect,
    title: &str,
    input: &Input,
    focused: bool,
    secret: bool,
) {
    let style = if focused {
        Style::default()
            .fg(Color::Cyan)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default()
    };
    let inner_width = area.width.saturating_sub(2) as usize;
    let scroll = input.visual_scroll(inner_width.max(1));
    let shown = if secret {
        "*".repeat(input.value().chars().count())
    } else {
        input.value().to_string()
    };
    frame.render_widget(
        Paragraph::new(shown).scroll((0, scroll as u16)).block(
            Block::default()
                .borders(Borders::ALL)
                .title(title)
                .border_style(style),
        ),
        area,
    );
    if focused && area.width > 2 && area.height > 2 {
        let x_off = input.visual_cursor().saturating_sub(scroll) as u16;
        let x = area.x + 1 + x_off.min(area.width.saturating_sub(3));
        let y = area.y + 1;
        frame.set_cursor_position((x, y));
    }
}

/// Multiline editor: `\n` becomes a real new row (not a zero-width gap).
pub fn draw_multiline_input_field(
    frame: &mut Frame,
    area: Rect,
    title: &str,
    input: &Input,
    focused: bool,
) {
    let style = if focused {
        Style::default()
            .fg(Color::Cyan)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default()
    };
    let inner_w = area.width.saturating_sub(2) as usize;
    let inner_h = area.height.saturating_sub(2) as usize;
    let value = input.value();
    let (cur_row, cur_col) = cursor_row_col(value, input.cursor());

    // Keep cursor row visible
    let vscroll = cur_row.saturating_sub(inner_h.saturating_sub(1));
    // Horizontal scroll within the cursor's line
    let hscroll = cur_col.saturating_sub(inner_w.saturating_sub(1));

    // `split('\n')` keeps a trailing empty line after Enter; `lines()` would drop it.
    let all_lines: Vec<&str> = if value.is_empty() {
        vec![""]
    } else {
        value.split('\n').collect()
    };

    let view: Vec<Line> = all_lines
        .iter()
        .skip(vscroll)
        .take(inner_h.max(1))
        .map(|line| {
            let shown = slice_by_display_cols(line, hscroll, inner_w);
            Line::from(shown)
        })
        .collect();

    frame.render_widget(
        Paragraph::new(view).block(
            Block::default()
                .borders(Borders::ALL)
                .title(title)
                .border_style(style),
        ),
        area,
    );

    if focused && area.width > 2 && area.height > 2 {
        let x_off = cur_col.saturating_sub(hscroll) as u16;
        let y_off = cur_row.saturating_sub(vscroll) as u16;
        let x = area.x + 1 + x_off.min(area.width.saturating_sub(3));
        let y = area.y + 1 + y_off.min(area.height.saturating_sub(3));
        frame.set_cursor_position((x, y));
    }
}

fn cursor_row_col(value: &str, cursor: usize) -> (usize, usize) {
    cursor_row_col_for_edit(value, cursor)
}

pub(crate) fn cursor_row_col_for_edit(value: &str, cursor: usize) -> (usize, usize) {
    let mut row = 0usize;
    let mut col = 0usize;
    for (i, ch) in value.chars().enumerate() {
        if i == cursor {
            return (row, col);
        }
        if ch == '\n' {
            row += 1;
            col = 0;
        } else {
            col += UnicodeWidthChar::width(ch).unwrap_or(0);
        }
    }
    (row, col)
}

fn slice_by_display_cols(s: &str, start_col: usize, max_cols: usize) -> String {
    if max_cols == 0 {
        return String::new();
    }
    let mut out = String::new();
    let mut col = 0usize;
    for ch in s.chars() {
        let w = UnicodeWidthChar::width(ch).unwrap_or(0);
        if col + w <= start_col {
            col += w;
            continue;
        }
        let visible_at = col.saturating_sub(start_col);
        if visible_at >= max_cols || visible_at + w > max_cols {
            break;
        }
        out.push(ch);
        col += w;
    }
    out
}

/// Rectangle of at most `width` x `height` in the middle of `area`.
pub fn centered(area: Rect, width: u16, height: u16) -> Rect {
    let (width, height) = (width.min(area.width), height.min(area.height));
    Rect::new(
        area.x + (area.width - width) / 2,
        area.y + (area.height - height) / 2,
        width,
        height,
    )
}

pub fn truncate(s: &str, max: usize) -> String {
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i >= max {
            out.push('…');
            break;
        }
        out.push(ch);
    }
    out
}

/// Lines of at most `width` characters, broken at spaces.
pub fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = vec![String::new()];
    for word in text.split_whitespace() {
        let last = lines.last_mut().expect("never empty");
        if last.is_empty() {
            last.push_str(word);
        } else if last.chars().count() + 1 + word.chars().count() <= width {
            last.push(' ');
            last.push_str(word);
        } else {
            lines.push(word.into());
        }
    }
    lines
}

/// The same, keeping the spaces at the start.
pub fn wrap_indented(text: &str, width: usize) -> Vec<String> {
    let indent = &text[..text.len() - text.trim_start().len()];
    let lines = wrap(text, width.saturating_sub(indent.len()).max(1));
    lines.iter().map(|l| format!("{indent}{l}")).collect()
}

pub fn help_text() -> String {
    [
        tr!("Mazzi", "Decks"),
        tr!(
            "  ↑/↓           scegli il mazzo",
            "  ↑/↓           choose a deck"
        ),
        tr!(
            "  Invio         apri, poi studia",
            "  Enter         open, then study"
        ),
        tr!(
            "  ←/→           chiudi / apri i sottomazzi",
            "  ←/→           close / open subdecks"
        ),
        tr!(
            "  a             aggiungi una nota (finestra)",
            "  a             add a note (window)"
        ),
        tr!(
            "  b             cerca tra le carte (finestra)",
            "  b             browse the cards (window)"
        ),
        tr!("  s             statistiche", "  s             statistics"),
        tr!("  y             sincronizza", "  y             sync"),
        tr!(
            "  Ctrl+↑ / ↓    nuove carte di oggi +1 / -1, solo questo mazzo",
            "  Ctrl+↑ / ↓    new cards today +1 / -1, only this deck"
        ),
        tr!(
            "  o             tutte le opzioni del mazzo, FSRS compreso",
            "  o             all the options of the deck, FSRS too"
        ),
        tr!(
            "  c             collezione: importa, backup, controlli",
            "  c             collection: import, backups, checks"
        ),
        tr!(
            "  ,             impostazioni: lingua",
            "  ,             settings: language"
        ),
        tr!(
            "  n / r / Canc  nuovo / rinomina / elimina mazzo",
            "  n / r / Del   new / rename / delete deck"
        ),
        tr!("  Ctrl+z        annulla", "  Ctrl+z        undo"),
        tr!("  q             esci", "  q             quit"),
        "",
        tr!("Studio", "Study"),
        tr!(
            "  → / ←         scopri il prossimo cloze / ricopri",
            "  → / ←         reveal the next cloze / cover it again"
        ),
        tr!(
            "  Invio, Spazio risposta, poi Good",
            "  Enter, Space  answer, then Good"
        ),
        "  1 2 3 4       Again / Hard / Good / Easy",
        tr!(
            "  ↑ / ↓         scorri le carte lunghe",
            "  ↑ / ↓         scroll long cards"
        ),
        tr!("  Ctrl+z, u     annulla", "  Ctrl+z, u     undo"),
        tr!(
            "  e             modifica la nota (finestra)",
            "  e             edit the note (window)"
        ),
        tr!(
            "  b             mostra la carta nel browser (finestra)",
            "  b             show the card in the browser (window)"
        ),
        tr!(
            "  s / -         sospendi / rimanda a domani la carta",
            "  s / -         suspend / bury the card until tomorrow"
        ),
        tr!(
            "  ! / =         lo stesso, per tutta la nota",
            "  ! / =         the same, for the whole note"
        ),
        tr!(
            "  f / *         bandierina / segna la nota",
            "  f / *         flag / mark the note"
        ),
        tr!(
            "  i / Canc      storia della carta / elimina la nota",
            "  i / Del       card history / delete the note"
        ),
        tr!(
            "  Ctrl+↑ / ↓    nuove carte di oggi +1 / -1",
            "  Ctrl+↑ / ↓    new cards today +1 / -1"
        ),
        tr!(
            "  m             riascolta l'audio",
            "  m             play the audio again"
        ),
        tr!(
            "  d, Esc        torna ai mazzi",
            "  d, Esc        back to the decks"
        ),
        "",
        tr!(
            "Finestre (si affiancano da sole)",
            "Windows (each in its own terminal)"
        ),
        tr!(
            "  Modifica      si salva da sola; Esc salva e chiude",
            "  Edit          saves by itself; Esc saves and closes"
        ),
        tr!(
            "                Alt+C cloze · Alt+S stesso numero · F3 allega",
            "                Alt+C cloze · Alt+S same number · F3 attach"
        ),
        tr!(
            "                Ctrl+B I U · F7 F8 colori · Alt+H HTML · Alt+P anteprima",
            "                Ctrl+B I U · F7 F8 colours · Alt+H HTML · Alt+P preview"
        ),
        tr!(
            "  Aggiungi      Ctrl+S o Ctrl+Invio aggiunge la nota",
            "  Add           Ctrl+S or Ctrl+Enter adds the note"
        ),
        tr!(
            "  Cerca         F10 menu · F1 tutti i tasti",
            "  Browse        F10 menu · F1 all the keys"
        ),
        "",
        tr!(
            "Ctrl+C          esci da qualunque schermata",
            "Ctrl+C          quit from any screen"
        ),
    ]
    .join("\n")
}
