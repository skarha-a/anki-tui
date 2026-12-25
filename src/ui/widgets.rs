//! Menus and forms shared by the browser and the editor.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::{
    layout::{Position, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph},
    Frame,
};
use tui_input::Input;

use super::common::{centered, input_from_key, input_insert_text};
use super::face::{fg, ACCENT, FAINT, ITALIC, LINE};
use crate::lang::Choice;

pub const SELECTED: Color = Color::Rgb(0x2c, 0x1a, 0x1f);
pub const PINK: Color = Color::Rgb(0xd2, 0x74, 0x8b);

/// What the owner has to do after a key or a click on a popup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    Stay,
    Close,
    Picked(String),
    /// Form name and its values; check boxes give "1" or "0".
    Sent(String, Vec<String>),
}

#[derive(Debug, Clone)]
pub struct Entry {
    pub label: String,
    pub hint: String,
    pub id: String,
}

impl Entry {
    pub fn new(label: impl Into<String>, hint: impl Into<String>, id: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            hint: hint.into(),
            id: id.into(),
        }
    }
}

pub struct Menu {
    pub title: String,
    pub entries: Vec<Entry>,
    filter: Option<Input>,
    selected: usize,
    /// Top left corner; None: in the middle.
    at: Option<Position>,
    area: Rect,
    first: usize,
}

impl Menu {
    pub fn new(title: &str, entries: Vec<Entry>) -> Self {
        Self {
            title: title.into(),
            entries,
            filter: None,
            selected: 0,
            at: None,
            area: Rect::ZERO,
            first: 0,
        }
    }

    pub fn at(mut self, x: u16, y: u16) -> Self {
        self.at = Some(Position::new(x, y));
        self
    }

    /// Letters typed narrow the list.
    pub fn filtered(mut self) -> Self {
        self.filter = Some(Input::default());
        self
    }

    pub fn select(mut self, id: &str) -> Self {
        self.selected = self.entries.iter().position(|e| e.id == id).unwrap_or(0);
        self
    }

    fn shown(&self) -> Vec<&Entry> {
        let words = self
            .filter
            .as_ref()
            .map_or(String::new(), |f| f.value().to_lowercase());
        self.entries
            .iter()
            .filter(|e| {
                let label = e.label.to_lowercase();
                words.split_whitespace().all(|w| label.contains(w))
            })
            .collect()
    }

    fn step(&mut self, by: isize) {
        let shown = self.shown();
        let count = shown.len() as isize;
        if count == 0 {
            return;
        }
        let mut next = self.selected as isize;
        for _ in 0..count {
            next = if by.abs() > 1 {
                (next + by).clamp(0, count - 1)
            } else {
                (next + by).rem_euclid(count)
            };
            if !shown[next as usize].id.is_empty() || by.abs() > 1 {
                break;
            }
        }
        self.selected = next as usize;
    }

    pub fn key(&mut self, key: KeyEvent) -> Reply {
        match key.code {
            KeyCode::Esc => return Reply::Close,
            KeyCode::Up => self.step(-1),
            KeyCode::Down | KeyCode::Tab => self.step(1),
            KeyCode::PageUp => self.step(-10),
            KeyCode::PageDown => self.step(10),
            KeyCode::Enter => return self.pick(self.selected),
            _ => {
                if let Some(filter) = self.filter.as_mut() {
                    if input_from_key(filter, key) {
                        self.selected = 0;
                        self.first = 0;
                    }
                }
            }
        }
        Reply::Stay
    }

    fn pick(&self, index: usize) -> Reply {
        match self.shown().get(index) {
            Some(entry) if !entry.id.is_empty() => Reply::Picked(entry.id.clone()),
            _ => Reply::Stay,
        }
    }

    fn top(&self) -> u16 {
        self.area.y + 1 + u16::from(self.filter.is_some())
    }

    fn mouse(&mut self, event: MouseEvent) -> Reply {
        let inside = self.area.contains(Position::new(event.column, event.row));
        let row = (event.row >= self.top() && event.row + 1 < self.area.bottom() && inside)
            .then(|| self.first + (event.row - self.top()) as usize)
            .filter(|&row| row < self.shown().len());
        match event.kind {
            MouseEventKind::Moved => {
                if let Some(row) = row {
                    self.selected = row;
                }
            }
            MouseEventKind::ScrollDown => self.step(3),
            MouseEventKind::ScrollUp => self.step(-3),
            MouseEventKind::Down(MouseButton::Left) => match row {
                Some(row) => return self.pick(row),
                None if !inside => return Reply::Close,
                None => {}
            },
            MouseEventKind::Down(_) if !inside => return Reply::Close,
            _ => {}
        }
        Reply::Stay
    }

    pub fn draw(&mut self, frame: &mut Frame, area: Rect) {
        let width_of = |e: &Entry| e.label.chars().count() + e.hint.chars().count() + 7;
        let width = self
            .entries
            .iter()
            .map(width_of)
            .max()
            .unwrap_or(0)
            .max(self.title.chars().count() + 6)
            .clamp(24, 110) as u16;
        let extra = 2 + u16::from(self.filter.is_some());
        let height = (self.entries.len() as u16 + extra).min(area.height * 4 / 5);
        self.area = match self.at {
            Some(at) => Rect::new(
                at.x.min(area.right().saturating_sub(width)),
                at.y.min(area.bottom().saturating_sub(height)),
                width.min(area.width),
                height.min(area.height),
            ),
            None => centered(area, width, height),
        };
        let inner = panel(frame, self.area, &self.title);
        let mut list = inner;
        if let Some(filter) = &self.filter {
            let row = Rect { height: 1, ..inner };
            frame.render_widget(
                Line::from(vec![
                    Span::styled("› ", fg(ACCENT)),
                    Span::raw(filter.value()),
                ]),
                row,
            );
            frame.set_cursor_position((inner.x + 2 + filter.visual_cursor() as u16, inner.y));
            list.y += 1;
            list.height = list.height.saturating_sub(1);
        }
        let visible = list.height as usize;
        if self.selected < self.first {
            self.first = self.selected;
        } else if visible > 0 && self.selected >= self.first + visible {
            self.first = self.selected + 1 - visible;
        }
        let lines: Vec<Line> = self
            .shown()
            .into_iter()
            .enumerate()
            .skip(self.first)
            .take(visible)
            .map(|(i, entry)| {
                if entry.id.is_empty() {
                    return if entry.label.is_empty() {
                        Line::styled("─".repeat(list.width as usize), fg(LINE))
                    } else {
                        Line::styled(format!(" {}", entry.label), fg(FAINT))
                    };
                }
                let room = (list.width as usize).saturating_sub(entry.hint.chars().count() + 3);
                let label = super::common::truncate(&entry.label, room.saturating_sub(1));
                let line = Line::from(vec![
                    Span::raw(format!(" {label:<room$}")),
                    Span::styled(format!("{} ", entry.hint), fg(FAINT)),
                ]);
                if i == self.selected {
                    line.style(Style::default().bg(SELECTED).fg(PINK))
                } else {
                    line
                }
            })
            .collect();
        frame.render_widget(Paragraph::new(lines), list);
    }
}

pub enum Kind {
    Text {
        input: Input,
        /// Suggestions; ↑/↓ choose one.
        options: Vec<String>,
        /// Words separated by spaces, each with its own suggestion (tags).
        words: bool,
    },
    Check(bool),
}

pub struct Item {
    pub label: String,
    pub kind: Kind,
}

impl Item {
    pub fn text(label: &str, value: &str) -> Self {
        Self::choice(label, value, Vec::new())
    }

    pub fn choice(label: &str, value: &str, options: Vec<String>) -> Self {
        Self {
            label: label.into(),
            kind: Kind::Text {
                input: Input::new(value.into()),
                options,
                words: false,
            },
        }
    }

    pub fn tags(label: &str, options: Vec<String>) -> Self {
        Self {
            label: label.into(),
            kind: Kind::Text {
                input: Input::default(),
                options,
                words: true,
            },
        }
    }

    pub fn check(label: &str, on: bool) -> Self {
        Self {
            label: label.into(),
            kind: Kind::Check(on),
        }
    }
}

/// Suggestions for what is being typed: names that start with it first.
pub fn suggestions(options: &[String], typed: &str, count: usize) -> Vec<String> {
    let typed = typed.to_lowercase();
    let mut found: Vec<&String> = options
        .iter()
        .filter(|o| o.to_lowercase().contains(&typed) && o.to_lowercase() != typed)
        .collect();
    found.sort_by_key(|o| {
        let low = o.to_lowercase();
        let part = low.rsplit("::").next().unwrap_or("").starts_with(&typed);
        (!low.starts_with(&typed), !part)
    });
    found.into_iter().take(count).cloned().collect()
}

pub struct Form {
    pub title: String,
    pub id: String,
    pub note: String,
    items: Vec<Item>,
    focus: usize,
    choice: Option<usize>,
    area: Rect,
    rows: Vec<(u16, usize)>,
}

impl Form {
    pub fn new(title: &str, id: &str, items: Vec<Item>) -> Self {
        Self {
            title: title.into(),
            id: id.into(),
            note: String::new(),
            items,
            focus: 0,
            choice: None,
            area: Rect::ZERO,
            rows: Vec::new(),
        }
    }

    pub fn note(mut self, text: &str) -> Self {
        self.note = text.into();
        self
    }

    fn offers(&self) -> Vec<String> {
        match self.items.get(self.focus).map(|i| &i.kind) {
            Some(Kind::Text {
                input,
                options,
                words,
            }) if !options.is_empty() => {
                let typed = if *words {
                    input.value().rsplit(' ').next().unwrap_or("")
                } else {
                    input.value()
                };
                if *words && typed.is_empty() {
                    return Vec::new();
                }
                // A finished choice still shows the whole list.
                let typed = if options.iter().any(|o| o == typed) {
                    ""
                } else {
                    typed
                };
                suggestions(options, typed, 8)
            }
            _ => Vec::new(),
        }
    }

    fn accept(&mut self) -> bool {
        let Some(text) = self.choice.and_then(|i| self.offers().get(i).cloned()) else {
            return false;
        };
        if let Some(Item {
            kind: Kind::Text { input, words, .. },
            ..
        }) = self.items.get_mut(self.focus)
        {
            let value = if *words {
                let kept = input.value().rfind(' ').map_or(0, |i| i + 1);
                format!("{}{text} ", &input.value()[..kept])
            } else {
                text
            };
            *input = Input::new(value);
        }
        self.choice = None;
        true
    }

    fn send(&self) -> Reply {
        let values = self
            .items
            .iter()
            .map(|item| match &item.kind {
                Kind::Text { input, .. } => input.value().to_string(),
                Kind::Check(on) => if *on { "1" } else { "0" }.to_string(),
            })
            .collect();
        Reply::Sent(self.id.clone(), values)
    }

    fn key(&mut self, key: KeyEvent) -> Reply {
        let count = self.items.len().max(1);
        match key.code {
            KeyCode::Esc => return Reply::Close,
            KeyCode::Enter => {
                if !self.accept() {
                    return self.send();
                }
            }
            KeyCode::Tab => {
                if !self.accept() {
                    self.focus = (self.focus + 1) % count;
                }
            }
            KeyCode::BackTab => {
                self.choice = None;
                self.focus = (self.focus + count - 1) % count;
            }
            KeyCode::Down => {
                let offers = self.offers().len();
                if offers > 0 {
                    self.choice = Some(self.choice.map_or(0, |c| (c + 1) % offers));
                } else {
                    self.focus = (self.focus + 1) % count;
                }
            }
            KeyCode::Up => match self.choice {
                Some(0) => self.choice = None,
                Some(c) => self.choice = Some(c - 1),
                None => self.focus = (self.focus + count - 1) % count,
            },
            _ => match self.items.get_mut(self.focus).map(|i| &mut i.kind) {
                Some(Kind::Check(on)) if key.code == KeyCode::Char(' ') => *on = !*on,
                Some(Kind::Text { input, .. }) => {
                    if input_from_key(input, key) {
                        self.choice = None;
                    }
                }
                _ => {}
            },
        }
        Reply::Stay
    }

    fn paste(&mut self, text: &str) {
        if let Some(Kind::Text { input, .. }) = self.items.get_mut(self.focus).map(|i| &mut i.kind)
        {
            input_insert_text(input, text.trim());
        }
    }

    fn mouse(&mut self, event: MouseEvent) -> Reply {
        if event.kind != MouseEventKind::Down(MouseButton::Left) {
            return Reply::Stay;
        }
        if !self.area.contains(Position::new(event.column, event.row)) {
            return Reply::Close;
        }
        if event.row + 2 == self.area.bottom() {
            // The two buttons.
            return if event.column < self.area.x + self.area.width / 2 {
                self.send()
            } else {
                Reply::Close
            };
        }
        let Some(&(_, index)) = self.rows.iter().find(|r| r.0 == event.row) else {
            return Reply::Stay;
        };
        if index >= 1000 {
            self.choice = Some(index - 1000);
            self.accept();
        } else {
            self.focus = index;
            self.choice = None;
            if let Kind::Check(on) = &mut self.items[index].kind {
                *on = !*on;
            }
        }
        Reply::Stay
    }

    fn draw(&mut self, frame: &mut Frame, area: Rect) {
        let offers = self.offers();
        let label = self
            .items
            .iter()
            .map(|i| i.label.chars().count())
            .max()
            .unwrap_or(0)
            + 2;
        let has_options = self
            .items
            .iter()
            .any(|i| matches!(&i.kind, Kind::Text { options, .. } if !options.is_empty()));
        let notes = self.note.lines().count() as u16;
        let height = self.items.len() as u16
            + notes
            + u16::from(notes > 0)
            + 4
            + if has_options { 8 } else { 0 };
        self.area = centered(area, 86, height);
        let inner = panel(frame, self.area, &self.title);
        self.rows.clear();
        let mut lines: Vec<Line> = self
            .note
            .lines()
            .map(|l| Line::styled(format!(" {l}"), fg(ITALIC)))
            .collect();
        if notes > 0 {
            lines.push(Line::default());
        }
        for (i, item) in self.items.iter().enumerate() {
            let focused = i == self.focus;
            let y = inner.y + lines.len() as u16;
            self.rows.push((y, i));
            let style = if focused { fg(PINK) } else { fg(ITALIC) };
            let mut spans = vec![Span::styled(format!(" {:<label$}", item.label), style)];
            match &item.kind {
                Kind::Check(on) => {
                    spans.push(Span::styled(if *on { "[×]" } else { "[ ]" }, style));
                }
                Kind::Text { input, .. } => {
                    let room = (inner.width as usize).saturating_sub(label + 2);
                    let scroll = input.visual_scroll(room.max(1));
                    let text: String = input.value().chars().skip(scroll).take(room).collect();
                    spans.push(Span::styled(
                        format!("{text:<room$}"),
                        Style::default().add_modifier(Modifier::UNDERLINED),
                    ));
                    if focused {
                        let x = inner.x as usize + 1 + label + input.visual_cursor() - scroll;
                        frame.set_cursor_position((x as u16, y));
                    }
                }
            }
            lines.push(Line::from(spans));
            if focused {
                for (n, offer) in offers.iter().enumerate() {
                    self.rows.push((inner.y + lines.len() as u16, 1000 + n));
                    let style = if self.choice == Some(n) {
                        Style::default().bg(SELECTED).fg(PINK)
                    } else {
                        fg(FAINT)
                    };
                    lines.push(Line::styled(
                        format!("{}{offer}", " ".repeat(label + 1)),
                        style,
                    ));
                }
            }
        }
        frame.render_widget(Paragraph::new(lines), inner);
        let buttons = Rect::new(inner.x, inner.bottom().saturating_sub(1), inner.width, 1);
        frame.render_widget(
            Line::from(vec![
                Span::styled(tr!(" Invio conferma", " Enter confirms"), fg(PINK)),
                Span::styled(
                    format!(
                        "{:>1$}",
                        tr!("Esc annulla ", "Esc cancels "),
                        inner.width as usize - 15
                    ),
                    fg(FAINT),
                ),
            ]),
            buttons,
        );
    }
}

/// Text to read, with scrolling.
pub struct Page {
    pub title: String,
    pub lines: Vec<String>,
    pub scroll: usize,
}

/// Settings: the language, with the one chosen already selected.
pub fn language_menu() -> Menu {
    let entries = Choice::ALL
        .into_iter()
        .map(|c| Entry::new(c.label(), "", format!("language:{}", c.code())))
        .collect();
    let title = tr!("Impostazioni · Lingua", "Settings · Language");
    Menu::new(title, entries).select(&format!("language:{}", crate::lang::choice().code()))
}

pub enum Popup {
    Menu(Menu),
    Form(Form),
    Page(Page),
}

impl Popup {
    pub fn key(&mut self, key: KeyEvent) -> Reply {
        // Shortcuts of the window below must not end in a text field.
        if key.modifiers.contains(KeyModifiers::ALT) {
            return Reply::Stay;
        }
        match self {
            Popup::Menu(menu) => menu.key(key),
            Popup::Form(form) => form.key(key),
            Popup::Page(page) => {
                match key.code {
                    KeyCode::Up => page.scroll = page.scroll.saturating_sub(1),
                    KeyCode::Down => page.scroll += 1,
                    KeyCode::PageUp => page.scroll = page.scroll.saturating_sub(20),
                    KeyCode::PageDown | KeyCode::Char(' ') => page.scroll += 20,
                    _ => return Reply::Close,
                }
                Reply::Stay
            }
        }
    }

    pub fn mouse(&mut self, event: MouseEvent) -> Reply {
        match self {
            Popup::Menu(menu) => menu.mouse(event),
            Popup::Form(form) => form.mouse(event),
            Popup::Page(page) => match event.kind {
                MouseEventKind::ScrollUp => {
                    page.scroll = page.scroll.saturating_sub(3);
                    Reply::Stay
                }
                MouseEventKind::ScrollDown => {
                    page.scroll += 3;
                    Reply::Stay
                }
                MouseEventKind::Down(_) => Reply::Close,
                _ => Reply::Stay,
            },
        }
    }

    pub fn paste(&mut self, text: &str) {
        match self {
            Popup::Form(form) => form.paste(text),
            Popup::Menu(Menu {
                filter: Some(filter),
                ..
            }) => input_insert_text(filter, text.trim()),
            _ => {}
        }
    }

    pub fn draw(&mut self, frame: &mut Frame, area: Rect) {
        match self {
            Popup::Menu(menu) => menu.draw(frame, area),
            Popup::Form(form) => form.draw(frame, area),
            Popup::Page(page) => {
                let width = page.lines.iter().map(|l| l.chars().count()).max();
                let width = width.unwrap_or(0).max(30) as u16 + 4;
                let height = (page.lines.len() as u16 + 2).min(area.height * 9 / 10);
                let inner = panel(frame, centered(area, width, height), &page.title);
                let hidden = page.lines.len().saturating_sub(inner.height as usize);
                page.scroll = page.scroll.min(hidden);
                let lines: Vec<Line> = page
                    .lines
                    .iter()
                    .skip(page.scroll)
                    .take(inner.height as usize)
                    .map(|l| Line::raw(format!(" {l}")))
                    .collect();
                frame.render_widget(Paragraph::new(lines), inner);
            }
        }
    }
}

fn panel(frame: &mut Frame, area: Rect, title: &str) -> Rect {
    frame.render_widget(Clear, area);
    let mut block = Block::default()
        .borders(Borders::ALL)
        .border_style(fg(FAINT));
    if !title.is_empty() {
        block = block.title(Span::styled(format!(" {title} "), fg(PINK)));
    }
    let inner = block.inner(area);
    frame.render_widget(block, area);
    inner
}

/// Does a key match a shortcut written as in the menus, like "Ctrl+Maiusc+D"?
pub fn matches(shortcut: &str, key: &KeyEvent) -> bool {
    let mut wanted = KeyModifiers::empty();
    let mut code = None;
    for part in shortcut.split('+').filter(|p| !p.is_empty()) {
        match part {
            "Ctrl" => wanted |= KeyModifiers::CONTROL,
            "Alt" => wanted |= KeyModifiers::ALT,
            "Maiusc" => wanted |= KeyModifiers::SHIFT,
            "Canc" => code = Some(KeyCode::Delete),
            "Invio" => code = Some(KeyCode::Enter),
            "Home" => code = Some(KeyCode::Home),
            "Fine" => code = Some(KeyCode::End),
            "↑" => code = Some(KeyCode::Up),
            "↓" => code = Some(KeyCode::Down),
            other => {
                code = other
                    .strip_prefix('F')
                    .and_then(|n| n.parse().ok())
                    .map(KeyCode::F)
                    .or_else(|| {
                        let mut letters = other.chars();
                        let letter = letters.next()?.to_ascii_lowercase();
                        letters.next().is_none().then_some(KeyCode::Char(letter))
                    });
            }
        }
    }
    let mut pressed =
        key.modifiers & (KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SHIFT);
    let actual = match key.code {
        KeyCode::Char(c) => {
            if c.is_ascii_uppercase() {
                pressed |= KeyModifiers::SHIFT;
            }
            KeyCode::Char(c.to_ascii_lowercase())
        }
        code => code,
    };
    code == Some(actual) && pressed == wanted
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcuts_match_the_menu_text() {
        let key = |code, modifiers| KeyEvent::new(code, modifiers);
        let ctrl = KeyModifiers::CONTROL;
        assert!(matches("Ctrl+D", &key(KeyCode::Char('d'), ctrl)));
        assert!(!matches("Ctrl+Maiusc+D", &key(KeyCode::Char('d'), ctrl)));
        assert!(matches("Ctrl+Maiusc+D", &key(KeyCode::Char('D'), ctrl)));
        assert!(matches("Ctrl+Canc", &key(KeyCode::Delete, ctrl)));
        assert!(matches("F3", &key(KeyCode::F(3), KeyModifiers::empty())));
        assert!(!matches("", &key(KeyCode::Null, KeyModifiers::empty())));
    }

    #[test]
    fn form_completes_tags_and_answers() {
        let options = vec!["03_TESTA::osso".to_string(), "marked".to_string()];
        let mut form = Form::new("t", "add", vec![Item::tags("Etichette", options)]);
        for c in "uno oss".chars() {
            form.key(KeyEvent::from(KeyCode::Char(c)));
        }
        form.key(KeyEvent::from(KeyCode::Down));
        form.key(KeyEvent::from(KeyCode::Enter));
        assert_eq!(
            form.key(KeyEvent::from(KeyCode::Enter)),
            Reply::Sent("add".into(), vec!["uno 03_TESTA::osso ".into()])
        );
    }
}
