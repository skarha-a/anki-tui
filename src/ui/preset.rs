//! Deck options: every setting of Anki's own page, with its names and explanations.
//! Rows and values come from `anki_options.py`; only what changed goes back.

use anyhow::Result;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::{
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Padding, Paragraph},
    Frame,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use tui_input::Input;

use super::common::{input_from_key, input_insert_text, truncate};
use super::face::{fg, ACCENT, FAINT, ITALIC, TEXT};
use super::widgets::{Entry, Form, Item, Menu, Page, Popup, PINK, SELECTED};
use super::{App, Modal, Screen};
use crate::anki_backend::request;

type Values = HashMap<String, String>;

/// Preset 1 is the one Anki never lets go.
const DEFAULT: &str = "1";
const LABEL: usize = 66;
const HELP: u16 = 6;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct Row {
    section: String,
    key: String,
    kind: String,
    label: String,
    when: String,
    help: String,
    choices: Vec<(String, String)>,
}

impl Row {
    fn typed(&self) -> bool {
        !matches!(self.kind.as_str(), "bool" | "choice" | "preset")
    }
}

#[derive(Debug, Clone, Deserialize)]
struct Preset {
    id: String,
    name: String,
    uses: usize,
    values: Values,
    /// The saved preset a new one was copied from.
    #[serde(default)]
    from: String,
}

#[derive(Debug, Clone, Deserialize)]
struct State {
    deck: String,
    preset: String,
    presets: Vec<Preset>,
    defaults: Values,
    /// Of the deck ("deck.*") and of the collection ("all.*").
    values: Values,
    rows: Vec<Row>,
}

pub struct Options {
    deck_id: i64,
    now: State,
    saved: State,
    removed: Vec<String>,
    created: usize,
    /// Index in `now.rows`.
    focus: usize,
    input: Input,
    first: usize,
    list: Rect,
}

impl Options {
    fn new(deck_id: i64, mut state: State) -> Self {
        let preset = Row {
            key: "preset".into(),
            kind: "preset".into(),
            label: tr!("Preset di questo mazzo", "Preset of this deck").into(),
            help: tr!(
                "Un preset è un gruppo di opzioni: cambiarlo vale per tutti i mazzi che lo usano. Invio li elenca; F10 per crearne, copiarne, rinominarne o eliminarne uno.",
                "A preset is a group of options: changing it counts for all the decks that use it. Enter lists them; F10 to make, copy, rename or delete one."
            )
            .into(),
            ..Row::default()
        };
        state.rows.insert(0, preset);
        Self {
            deck_id,
            saved: state.clone(),
            now: state,
            removed: Vec::new(),
            created: 0,
            focus: 0,
            input: Input::default(),
            first: 0,
            list: Rect::ZERO,
        }
    }

    fn preset(&self) -> &Preset {
        let found = self.now.presets.iter().find(|p| p.id == self.now.preset);
        found.unwrap_or(&self.now.presets[0])
    }

    fn row(&self) -> &Row {
        &self.now.rows[self.focus]
    }

    fn own(key: &str) -> bool {
        key.starts_with("deck.") || key.starts_with("all.")
    }

    fn value(&self, key: &str) -> &str {
        let values = match key {
            "preset" => return &self.now.preset,
            key if Self::own(key) => &self.now.values,
            _ => &self.preset().values,
        };
        values.get(key).map_or("", String::as_str)
    }

    /// The value before the changes; a new preset is compared with its model.
    fn before(&self, key: &str) -> &str {
        let values = match key {
            "preset" => return &self.saved.preset,
            key if Self::own(key) => &self.saved.values,
            _ => self.model(self.preset()),
        };
        values.get(key).map_or("", String::as_str)
    }

    fn model(&self, preset: &Preset) -> &Values {
        let id = if preset.id.starts_with('-') {
            &preset.from
        } else {
            &preset.id
        };
        let saved = self.saved.presets.iter().find(|p| p.id == *id);
        saved.map_or(&self.saved.defaults, |p| &p.values)
    }

    fn set(&mut self, key: &str, value: String) {
        if key == "preset" {
            self.now.preset = value;
        } else if Self::own(key) {
            self.now.values.insert(key.into(), value);
        } else {
            let id = self.preset().id.clone();
            if let Some(preset) = self.now.presets.iter_mut().find(|p| p.id == id) {
                preset.values.insert(key.into(), value);
            }
        }
        self.reload();
    }

    /// The text field shows the value of the row in focus.
    fn reload(&mut self) {
        let value = self.value(&self.row().key).to_string();
        if self.input.value() != value {
            self.input = Input::new(value);
        }
    }

    fn shown(&self, row: &Row) -> bool {
        let fsrs = self.value("all.fsrs") == "1";
        match row.when.as_str() {
            "fsrs" => fsrs,
            "sm2" => !fsrs,
            _ => true,
        }
    }

    fn visible(&self) -> Vec<usize> {
        let rows = self.now.rows.iter().enumerate();
        rows.filter(|(_, r)| self.shown(r))
            .map(|(i, _)| i)
            .collect()
    }

    fn go(&mut self, index: usize) {
        self.focus = index;
        self.input = Input::default();
        self.reload();
    }

    fn step(&mut self, by: isize) {
        let rows: Vec<usize> = self
            .visible()
            .into_iter()
            .filter(|&i| self.now.rows[i].section.is_empty())
            .collect();
        let at = rows.iter().position(|&i| i == self.focus).unwrap_or(0) as isize;
        self.go(rows[(at + by).clamp(0, rows.len() as isize - 1) as usize]);
    }

    fn section(&mut self, forward: bool) {
        let starts: Vec<usize> = std::iter::once(0)
            .chain(self.visible().windows(2).filter_map(|pair| {
                let title = !self.now.rows[pair[0]].section.is_empty();
                title.then_some(pair[1])
            }))
            .collect();
        let next = if forward {
            starts.iter().find(|&&i| i > self.focus)
        } else {
            starts.iter().rev().find(|&&i| i < self.focus)
        };
        self.go(next.copied().unwrap_or(0));
    }

    fn choices(&self) -> Vec<(String, String)> {
        match self.row().kind.as_str() {
            "preset" => {
                let presets = self.now.presets.iter();
                presets.map(|p| (p.id.clone(), p.name.clone())).collect()
            }
            "bool" => vec![("0".into(), String::new()), ("1".into(), String::new())],
            _ => self.row().choices.clone(),
        }
    }

    fn cycle(&mut self, by: isize) {
        let (choices, key) = (self.choices(), self.row().key.clone());
        let at = choices.iter().position(|c| c.0 == self.value(&key));
        let next = (at.unwrap_or(0) as isize + by).rem_euclid(choices.len().max(1) as isize);
        if let Some(choice) = choices.get(next as usize) {
            self.set(&key, choice.0.clone());
        }
    }

    /// Names and values that changed, in every preset.
    fn changes(&self) -> Vec<Value> {
        let presets = self.now.presets.iter();
        presets.filter_map(|p| self.change(p)).collect()
    }

    fn change(&self, preset: &Preset) -> Option<Value> {
        let model = self.model(preset);
        let values = preset.values.iter();
        let values: Values = values
            .filter(|(key, value)| model.get(*key) != Some(*value))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        let old = self.saved.presets.iter().find(|p| p.id == preset.id);
        let same_name = old.is_some_and(|p| p.name == preset.name);
        (!values.is_empty() || !same_name).then(|| {
            json!({ "id": preset.id, "from": preset.from, "name": preset.name, "values": values })
        })
    }

    fn dirty(&self) -> bool {
        !self.removed.is_empty()
            || self.now.preset != self.saved.preset
            || self.now.values != self.saved.values
            || !self.changes().is_empty()
    }

    fn add(&mut self, name: &str, copy: bool) {
        self.created += 1;
        let mut fresh = self.preset().clone();
        if copy {
            if !fresh.id.starts_with('-') {
                fresh.from = fresh.id.clone();
            }
        } else {
            fresh.from = String::new();
            fresh.values = self.now.defaults.clone();
        }
        fresh.id = format!("-{}", self.created);
        fresh.uses = 0;
        fresh.name = name.into();
        self.now.preset = fresh.id.clone();
        self.now.presets.push(fresh);
        self.go(0);
    }

    fn remove(&mut self) {
        let id = self.preset().id.clone();
        self.now.presets.retain(|p| p.id != id);
        if !id.starts_with('-') {
            self.removed.push(id);
        }
        self.now.preset = DEFAULT.into();
        self.go(0);
    }
}

pub fn open(app: &mut App, deck_id: i64) -> Result<()> {
    let state: State = request("options_state", json!({ "deck_id": deck_id }))?;
    app.options = Some(Options::new(deck_id, state));
    app.status.clear();
    app.screen = Screen::Preset;
    Ok(())
}

fn close(app: &mut App) -> Result<()> {
    app.options = None;
    app.screen = Screen::DeckBrowser;
    app.refresh_decks()
}

fn popup(app: &mut App, popup: Popup) {
    app.popup = popup;
    app.modal = Modal::Popup;
}

pub fn handle_key(app: &mut App, key: KeyEvent) -> Result<()> {
    let Some(page) = app.options.as_mut() else {
        return close(app);
    };
    if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('s') {
        return picked(app, "save");
    }
    let typed = page.row().typed();
    match key.code {
        KeyCode::Esc => return leave(app),
        KeyCode::F(10) => actions(app),
        KeyCode::F(1) => {
            let row = page.row();
            let page = Page {
                title: row.label.clone(),
                lines: super::common::wrap(&row.help, 100),
                scroll: 0,
            };
            popup(app, Popup::Page(page));
        }
        KeyCode::Up => page.step(-1),
        KeyCode::Down => page.step(1),
        KeyCode::PageUp => page.step(-10),
        KeyCode::PageDown => page.step(10),
        KeyCode::Tab => page.section(true),
        KeyCode::BackTab => page.section(false),
        KeyCode::Enter if typed => page.step(1),
        KeyCode::Enter if page.row().kind != "bool" => list(app),
        KeyCode::Enter | KeyCode::Char(' ') | KeyCode::Right if !typed => page.cycle(1),
        KeyCode::Left if !typed => page.cycle(-1),
        _ if typed => {
            input_from_key(&mut page.input, key);
            let (key, value) = (page.row().key.clone(), page.input.value().to_string());
            if page.value(&key) != value {
                page.set(&key, value);
            }
        }
        _ => {}
    }
    Ok(())
}

pub fn paste(app: &mut App, text: &str) {
    if let Some(page) = app.options.as_mut().filter(|p| p.row().typed()) {
        input_insert_text(&mut page.input, text.trim());
        let (key, value) = (page.row().key.clone(), page.input.value().to_string());
        page.set(&key, value);
    }
}

pub fn handle_mouse(app: &mut App, event: MouseEvent) {
    let Some(page) = app.options.as_mut() else {
        return;
    };
    match event.kind {
        MouseEventKind::ScrollUp => page.step(-3),
        MouseEventKind::ScrollDown => page.step(3),
        MouseEventKind::Down(MouseButton::Left)
            if page.list.contains((event.column, event.row).into()) =>
        {
            let line = page.first + (event.row - page.list.y) as usize;
            let Some(&index) = page.visible().get(line) else {
                return;
            };
            if page.now.rows[index].section.is_empty() {
                page.go(index);
                match page.row().kind.as_str() {
                    "bool" => page.cycle(1),
                    "choice" | "preset" => list(app),
                    _ => {}
                }
            }
        }
        _ => {}
    }
}

/// All the choices of a row.
fn list(app: &mut App) {
    let Some(page) = &app.options else { return };
    let uses = |id: &str| {
        let preset = page.now.presets.iter().find(|p| p.id == id);
        preset.map_or(String::new(), |p| decks(p.uses))
    };
    let preset = page.row().kind == "preset";
    let entries = page.choices().into_iter().map(|(value, name)| {
        let hint = if preset { uses(&value) } else { String::new() };
        Entry::new(name, hint, format!("opt:set:{value}"))
    });
    let menu = Menu::new(&page.row().label, entries.collect());
    let current = format!("opt:set:{}", page.value(&page.row().key));
    let menu = if preset { menu.filtered() } else { menu };
    popup(app, Popup::Menu(menu.select(&current)));
}

fn decks(count: usize) -> String {
    match count {
        0 => tr!("nessun mazzo", "no decks").into(),
        1 => tr!("1 mazzo", "1 deck").into(),
        n => trf!("{n} mazzi", "{n} decks"),
    }
}

fn actions(app: &mut App) {
    let Some(page) = &app.options else { return };
    let mut entries = vec![
        Entry::new(tr!("Salva", "Save"), "Ctrl+S", "opt:save"),
        Entry::new(
            tr!(
                "Salva e dai questo preset anche ai sottomazzi",
                "Save and give this preset to the subdecks too"
            ),
            "",
            "opt:ask:children",
        ),
        Entry::new("", "", ""),
    ];
    if page.value("all.fsrs") == "1" {
        entries.extend([
            Entry::new(
                tr!(
                    "Ottimizza i parametri FSRS di questo preset",
                    "Optimize the FSRS parameters of this preset"
                ),
                "",
                "opt:optimize",
            ),
            Entry::new(
                tr!(
                    "Salva e ottimizza tutti i preset",
                    "Save and optimize all presets"
                ),
                "",
                "opt:ask:optimize_all",
            ),
            Entry::new("", "", ""),
        ]);
    }
    entries.extend([
        Entry::new(tr!("Nuovo preset…", "New preset…"), "", "opt:ask:new"),
        Entry::new(
            tr!("Copia questo preset…", "Copy this preset…"),
            "",
            "opt:ask:copy",
        ),
        Entry::new(tr!("Rinomina…", "Rename…"), "", "opt:ask:rename"),
    ]);
    if page.preset().id != DEFAULT {
        entries.push(Entry::new(
            tr!("Elimina questo preset…", "Delete this preset…"),
            "",
            "opt:ask:remove",
        ));
    }
    let key = &page.row().key;
    if page.now.defaults.contains_key(key) {
        entries.push(Entry::new("", "", ""));
        entries.push(Entry::new(
            tr!(
                "Rimetti il valore predefinito di Anki",
                "Back to Anki's default value"
            ),
            truncate(&page.row().label, 40),
            "opt:default",
        ));
    }
    popup(
        app,
        Popup::Menu(Menu::new(&page.preset().name.clone(), entries)),
    );
}

fn leave(app: &mut App) -> Result<()> {
    if !app.options.as_ref().is_some_and(Options::dirty) {
        return close(app);
    }
    let entries = vec![
        Entry::new(tr!("Salva", "Save"), "Ctrl+S", "opt:save"),
        Entry::new(
            tr!("Esci senza salvare", "Leave without saving"),
            "",
            "opt:leave",
        ),
        Entry::new(tr!("Resta qui", "Stay here"), "Esc", "opt:stay"),
    ];
    let title = tr!("Ci sono modifiche non salvate", "There are unsaved changes");
    popup(app, Popup::Menu(Menu::new(title, entries)));
    Ok(())
}

/// A choice of one of the menus above, without its "opt:".
pub fn picked(app: &mut App, id: &str) -> Result<()> {
    let Some(page) = app.options.as_mut() else {
        return Ok(());
    };
    let (command, value) = id.split_once(':').unwrap_or((id, ""));
    match command {
        "set" => {
            let key = page.row().key.clone();
            page.set(&key, value.into());
        }
        "default" => {
            let key = page.row().key.clone();
            let value = page.now.defaults.get(&key).cloned().unwrap_or_default();
            page.set(&key, value);
        }
        "leave" => {
            app.status = tr!("Opzioni non salvate", "Options not saved").into();
            close(app)?;
        }
        "save" => app.later(tr!("Salvo…", "Saving…"), |app| save(app, "")),
        "optimize" => app.later(
            tr!("Calcolo i parametri…", "Computing the parameters…"),
            optimize,
        ),
        "ask" => ask(app, value),
        _ => {}
    }
    Ok(())
}

fn ask(app: &mut App, what: &str) {
    let Some(page) = &app.options else { return };
    let name = page.preset().name.clone();
    let field = |value: &str| vec![Item::text(tr!("Nome", "Name"), value)];
    let id = format!("opt:{what}");
    let form = match what {
        "new" => Form::new(tr!("Nuovo preset", "New preset"), &id, field("")).note(tr!(
            "Parte dai valori predefiniti di Anki. Si crea quando salvi.",
            "It starts from Anki's default values. It is made when you save."
        )),
        "copy" => {
            let copy = trf!("{name} (copia)", "{name} (copy)");
            Form::new(tr!("Copia il preset", "Copy the preset"), &id, field(&copy))
        }
        "rename" => Form::new(tr!("Rinomina il preset", "Rename the preset"), &id, field(&name)),
        "children" => Form::new(&name, &id, Vec::new()).note(tr!(
            "Salva, e assegna questo preset anche a tutti i sottomazzi di questo mazzo,\nal posto di quello che hanno ora.",
            "Saves, and gives this preset to all the subdecks of this deck too,\nin place of the one they have now."
        )),
        "optimize_all" => Form::new(
            tr!("Ottimizza tutti i preset", "Optimize all presets"),
            &id,
            Vec::new(),
        )
        .note(tr!(
            "Salva le modifiche e ricalcola i parametri FSRS di tutti i preset.\nPuò durare qualche minuto.",
            "Saves the changes and computes the FSRS parameters of all presets again.\nIt can take a few minutes."
        )),
        "remove" => {
            let uses = decks(page.preset().uses);
            Form::new(tr!("Elimina il preset", "Delete the preset"), &id, Vec::new()).note(&trf!(
                "«{name}» ({uses}): i suoi mazzi passano al preset predefinito.\nDopo il salvataggio la prossima sincronizzazione sarà completa, in un solo verso,\ne va fatta da Anki: prima sincronizza gli altri dispositivi.",
                "“{name}” ({uses}): its decks go to the default preset.\nAfter saving, the next sync will be a full one, in one direction only,\nand has to be done from Anki: sync your other devices first."
            ))
        }
        _ => return,
    };
    popup(app, Popup::Form(form));
}

/// One of the forms above was confirmed.
pub fn sent(app: &mut App, id: &str, values: &[String]) -> Result<()> {
    let Some(page) = app.options.as_mut() else {
        return Ok(());
    };
    let name = values.first().map_or("", |v| v.trim());
    if matches!(id, "new" | "copy" | "rename") {
        let current = &page.preset().id;
        let same = |p: &&Preset| p.name == name && (id != "rename" || p.id != *current);
        if name.is_empty() || page.now.presets.iter().any(|p| same(&p)) {
            app.status = tr!(
                "Serve un nome che non abbia già un altro preset",
                "A name that no other preset has is needed"
            )
            .into();
            return Ok(());
        }
    }
    match id {
        "new" => page.add(name, false),
        "copy" => page.add(name, true),
        "rename" => {
            let current = page.preset().id.clone();
            if let Some(preset) = page.now.presets.iter_mut().find(|p| p.id == current) {
                preset.name = name.into();
            }
        }
        "remove" => page.remove(),
        "children" => app.later(tr!("Salvo…", "Saving…"), |app| save(app, "children")),
        "optimize_all" => app.later(
            tr!("Ottimizzo tutti i preset…", "Optimizing all presets…"),
            |app| save(app, "optimize"),
        ),
        _ => {}
    }
    Ok(())
}

fn save(app: &mut App, mode: &str) -> Result<()> {
    let Some(page) = &app.options else {
        return Ok(());
    };
    let args = json!({
        "deck_id": page.deck_id,
        "preset": page.now.preset,
        "presets": page.changes(),
        "values": page.now.values,
        "removed": page.removed,
        "mode": mode,
    });
    let status = request("options_save", args)?;
    close(app)?;
    app.status = status;
    Ok(())
}

fn optimize(app: &mut App) -> Result<()> {
    #[derive(Deserialize)]
    struct Found {
        params: String,
        lines: Vec<String>,
    }
    let Some(page) = app.options.as_mut() else {
        return Ok(());
    };
    let preset = page.preset();
    let change = page.change(preset);
    let found: Found = request(
        "options_optimize",
        json!({
            "deck_id": page.deck_id,
            "preset": change.unwrap_or_else(|| json!({ "id": preset.id })),
            "health_check": page.value("all.fsrs_health_check"),
        }),
    )?;
    if !found.params.is_empty() {
        page.set("params", found.params);
    }
    let title = page.preset().name.clone();
    app.status.clear();
    let lines = found.lines.iter();
    let page = Page {
        title,
        lines: lines.flat_map(|l| super::common::wrap(l, 90)).collect(),
        scroll: 0,
    };
    popup(app, Popup::Page(page));
    Ok(())
}

pub fn draw(frame: &mut Frame, area: Rect, app: &mut App) {
    let modal = app.modal != Modal::None;
    let Some(page) = app.options.as_mut() else {
        return;
    };
    let title = Span::styled(format!(" {} ", page.now.deck), fg(PINK));
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(fg(FAINT))
        .padding(Padding::horizontal(1))
        .title(title);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let help = HELP.min(inner.height / 3);
    page.list = Rect {
        height: inner.height.saturating_sub(help + 1),
        ..inner
    };

    let rows = page.visible();
    let height = page.list.height as usize;
    let at = rows.iter().position(|&i| i == page.focus).unwrap_or(0);
    // The title of a section comes into view with its first row.
    let above = usize::from(at > 0 && !page.now.rows[rows[at - 1]].section.is_empty());
    page.first = page
        .first
        .min(at - above)
        .max((at + 1).saturating_sub(height))
        .min(rows.len().saturating_sub(height));

    let room = (inner.width as usize).saturating_sub(LABEL + 2);
    let mut lines = Vec::new();
    for (line, &index) in rows.iter().enumerate().skip(page.first).take(height) {
        let row = &page.now.rows[index];
        if !row.section.is_empty() {
            let bold = fg(ACCENT).add_modifier(Modifier::BOLD);
            lines.push(Line::styled(row.section.clone(), bold));
            continue;
        }
        let focused = index == page.focus;
        let value = page.value(&row.key);
        let changed = value != page.before(&row.key);
        let mut spans = vec![Span::raw(format!(
            "{} {:<LABEL$}",
            if changed { "•" } else { " " },
            truncate(&row.label, LABEL - 2)
        ))];
        let text = match row.kind.as_str() {
            "bool" => if value == "1" { "[×]" } else { "[ ]" }.to_string(),
            "choice" => {
                let choice = row.choices.iter().find(|c| c.0 == value);
                choice.map_or(value, |c| &c.1).to_string()
            }
            "preset" => format!("{} · {}", page.preset().name, decks(page.preset().uses)),
            _ if focused => {
                let scroll = page.input.visual_scroll(room.max(2) - 1);
                if !modal {
                    let x = LABEL + 2 + page.input.visual_cursor() - scroll;
                    let y = page.list.y + (line - page.first) as u16;
                    frame.set_cursor_position((inner.x + x as u16, y));
                }
                let text: String = value.chars().skip(scroll).take(room).collect();
                format!("{text:<room$}")
            }
            _ if value.is_empty() => "—".to_string(),
            _ => value.to_string(),
        };
        let style = match (focused, row.typed(), value.is_empty()) {
            (true, true, _) => Style::default().add_modifier(Modifier::UNDERLINED),
            (true, ..) => fg(PINK),
            (_, _, true) => fg(FAINT),
            _ => fg(TEXT),
        };
        spans.push(Span::styled(truncate(&text, room.max(1) - 1), style));
        let style = if focused {
            Style::default().bg(SELECTED).fg(PINK)
        } else {
            fg(ITALIC)
        };
        lines.push(Line::from(spans).style(style));
    }
    frame.render_widget(Paragraph::new(lines), page.list);

    let below = Rect {
        y: page.list.bottom(),
        height: help + 1,
        ..inner
    }
    .intersection(inner);
    let mut lines = super::common::wrap(&page.row().help, inner.width as usize);
    if lines.len() > help as usize {
        lines.truncate(help as usize);
        if let Some(last) = lines.last_mut() {
            *last = truncate(last, (inner.width as usize).saturating_sub(16));
            last.push_str(tr!("… F1 continua", "… F1 goes on"));
        }
    }
    let help = Paragraph::new(lines.join("\n")).style(fg(ITALIC)).block(
        Block::default()
            .borders(Borders::TOP)
            .border_style(fg(FAINT)),
    );
    frame.render_widget(help, below);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page() -> Options {
        let preset = |id: &str, name: &str, new: &str| json!({ "id": id, "name": name, "uses": 2, "values": { "new": new, "order": "0" } });
        let state = json!({
            "deck": "A", "preset": "7",
            "presets": [preset("1", "Default", "20"), preset("7", "Mine", "5")],
            "defaults": { "new": "20", "order": "0" },
            "values": { "deck.new": "", "all.fsrs": "0" },
            "rows": [
                { "section": "Limits" },
                { "key": "new", "kind": "int", "label": "New" },
                { "key": "deck.new", "kind": "limit", "label": "New, deck" },
                { "key": "all.fsrs", "kind": "bool", "label": "FSRS" },
                { "section": "Order" },
                { "key": "order", "kind": "choice", "label": "Order", "choices": [["0", "a"], ["3", "b"]] },
                { "key": "keep", "kind": "percent", "label": "Retention", "when": "fsrs" },
                { "key": "ease", "kind": "float", "label": "Ease", "when": "sm2" },
            ],
        });
        Options::new(9, serde_json::from_value(state).unwrap())
    }

    #[test]
    fn only_changes_are_sent() {
        let mut page = page();
        assert!(!page.dirty());
        page.set("new", "6".into());
        page.set("order", "3".into());
        page.set("order", "0".into());
        assert_eq!(
            page.changes(),
            [json!({ "id": "7", "from": "", "name": "Mine", "values": { "new": "6" } })]
        );
        page.set("new", "5".into());
        assert!(!page.dirty());
        page.set("deck.new", "3".into());
        assert!(page.dirty() && page.changes().is_empty());
    }

    #[test]
    fn copies_keep_what_was_changed_and_changes_stay_with_their_preset() {
        let mut page = page();
        page.set("new", "6".into());
        page.add("Copy", true);
        assert_eq!((page.value("new"), page.value("preset")), ("6", "-1"));
        page.set("preset", "1".into());
        assert_eq!(page.value("new"), "20");
        assert_eq!(
            page.changes(),
            [
                json!({ "id": "7", "from": "", "name": "Mine", "values": { "new": "6" } }),
                json!({ "id": "-1", "from": "7", "name": "Copy", "values": { "new": "6" } }),
            ]
        );
        page.set("preset", "7".into());
        page.remove();
        assert_eq!((page.value("preset"), page.removed.len()), ("1", 1));
    }

    #[test]
    fn rows_follow_the_scheduler_and_moving_skips_the_titles() {
        let mut page = page();
        let label = |page: &Options| page.row().label.clone();
        page.step(1);
        assert_eq!(label(&page), "New");
        page.section(true);
        assert_eq!(label(&page), "Order");
        page.step(1);
        assert_eq!(label(&page), "Ease");
        page.set("all.fsrs", "1".into());
        page.step(-100);
        page.step(100);
        assert_eq!(label(&page), "Retention");
        page.section(false);
        page.cycle(-1);
        assert_eq!(page.value("order"), "3");
    }
}
