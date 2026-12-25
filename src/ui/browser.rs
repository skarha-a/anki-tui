//! Card browser with the functions of the desktop one: sidebar, search, table, editor,
//! preview and the same menus.

use anyhow::Result;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::{
    layout::{Position, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::Paragraph,
    Frame,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};
use tui_input::Input;
use unicode_width::UnicodeWidthChar;

use super::common::{input_from_key, input_insert_text};
use super::editor::{Editor, Handled};
use super::face::{self, fg, FaceState, ACCENT, FAINT, ITALIC, LINE};
use super::widgets::{matches, Entry, Form, Item, Menu, Page, Popup, Reply, PINK, SELECTED};
use super::window::{self, Target};
use crate::anki_backend::request;
use crate::media_view::MediaSession;
use crate::models::CardFace;

#[derive(Debug, Clone, Deserialize)]
struct Column {
    key: String,
    label: String,
    sortable: bool,
}

#[derive(Debug, Clone, Deserialize)]
struct Table {
    notes: bool,
    columns: Vec<Column>,
    active: Vec<String>,
    sort: String,
    reverse: bool,
}

#[derive(Debug, Clone, Deserialize)]
struct Row {
    cells: Vec<String>,
    color: String,
}

#[derive(Debug, Clone, Deserialize)]
struct Node {
    label: String,
    search: String,
    kind: String,
    #[serde(rename = "ref")]
    id: String,
    children: Vec<Node>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pane {
    Sidebar,
    Query,
    Table,
    Editor,
}

/// Line of the sidebar on screen.
#[derive(Clone)]
struct Leaf {
    depth: usize,
    node: Node,
    path: String,
    open: bool,
}

struct Preview {
    face: CardFace,
    state: FaceState,
    answer: bool,
    /// Card and text it was made from.
    source: String,
    media: MediaSession,
}

/// Menu, text, shortcut, command. An empty command is a separator.
type Command = (&'static str, &'static str, &'static str, &'static str);

const COMMANDS: &[Command] = &[
    ("Modifica", "Annulla", "Ctrl+Z", "undo"),
    ("Modifica", "Ripeti", "Ctrl+Maiusc+Z", "redo"),
    ("Modifica", "", "", ""),
    ("Modifica", "Seleziona tutto", "Ctrl+Alt+A", "select_all"),
    ("Modifica", "Seleziona le note", "", "select_notes"),
    ("Modifica", "Inverti la selezione", "Ctrl+Alt+S", "invert"),
    ("Modifica", "", "", ""),
    ("Modifica", "Crea un mazzo filtrato…", "Ctrl+G", "filtered"),
    ("Modifica", "Salva questa ricerca…", "", "save_search"),
    ("Modifica", "", "", ""),
    ("Modifica", "Chiudi", "Ctrl+W", "close"),
    ("Note", "Aggiungi note…", "Ctrl+E", "add"),
    ("Note", "Crea una copia", "Ctrl+Alt+E", "copy"),
    ("Note", "Duplica subito", "Alt+D", "duplicate"),
    ("Note", "Esporta note…", "Ctrl+Maiusc+E", "export"),
    ("Note", "", "", ""),
    ("Note", "Aggiungi etichette…", "Ctrl+Maiusc+A", "add_tags"),
    (
        "Note",
        "Togli etichette…",
        "Ctrl+Alt+Maiusc+A",
        "remove_tags",
    ),
    ("Note", "Togli le etichette inutilizzate", "", "clear_tags"),
    ("Note", "Segna / togli il segno", "Ctrl+K", "mark"),
    ("Note", "", "", ""),
    ("Note", "Cambia tipo di nota…", "Ctrl+Maiusc+M", "notetype"),
    ("Note", "Trova doppioni…", "", "duplicates"),
    ("Note", "Trova e sostituisci…", "Ctrl+Alt+F", "replace"),
    ("Note", "Gestisci tipi di nota…", "", "notetypes"),
    ("Note", "", "", ""),
    ("Note", "Elimina", "Ctrl+Canc", "delete"),
    ("Carte", "Cambia mazzo…", "Ctrl+D", "deck"),
    ("Carte", "", "", ""),
    ("Carte", "Imposta scadenza…", "Ctrl+Maiusc+D", "due"),
    ("Carte", "Valuta ora…", "Ctrl+Maiusc+G", "grade"),
    ("Carte", "Riporta a nuove…", "Ctrl+Alt+N", "forget"),
    (
        "Carte",
        "Riposiziona le nuove…",
        "Ctrl+Maiusc+S",
        "reposition",
    ),
    ("Carte", "", "", ""),
    ("Carte", "Sospendi / riattiva", "Ctrl+J", "suspend"),
    (
        "Carte",
        "Seppellisci / dissotterra",
        "Ctrl+Maiusc+J",
        "bury",
    ),
    ("Carte", "", "", ""),
    ("Carte", "Flag rossa", "Ctrl+1", "flag:1"),
    ("Carte", "Flag arancione", "Ctrl+2", "flag:2"),
    ("Carte", "Flag verde", "Ctrl+3", "flag:3"),
    ("Carte", "Flag blu", "Ctrl+4", "flag:4"),
    ("Carte", "Flag rosa", "Ctrl+5", "flag:5"),
    ("Carte", "Flag turchese", "Ctrl+6", "flag:6"),
    ("Carte", "Flag viola", "Ctrl+7", "flag:7"),
    ("Carte", "", "", ""),
    ("Carte", "Informazioni…", "Ctrl+Maiusc+I", "info"),
    ("Vai", "Trova", "Ctrl+F", "find"),
    (
        "Vai",
        "Filtro della barra laterale",
        "Ctrl+Maiusc+F",
        "filter",
    ),
    ("Vai", "Nota", "Ctrl+Maiusc+N", "note"),
    ("Vai", "Elenco delle carte", "Ctrl+Maiusc+L", "list"),
    ("Vai", "Barra laterale", "Ctrl+Maiusc+R", "sidebar"),
    ("Vai", "", "", ""),
    ("Vai", "Prima carta", "Home", "first"),
    ("Vai", "Carta precedente", "Ctrl+P", "previous"),
    ("Vai", "Carta successiva", "Ctrl+N", "next"),
    ("Vai", "Ultima carta", "Fine", "last"),
    ("Vista", "Mostra carte / note", "Ctrl+Alt+T", "mode"),
    ("Vista", "Colonne…", "", "columns"),
    ("Vista", "Anteprima", "Alt+P", "preview"),
    ("Vista", "", "", ""),
    (
        "Vista",
        "Mostra o nascondi la barra laterale",
        "Alt+B",
        "show_sidebar",
    ),
    (
        "Vista",
        "Mostra o nascondi l'editor",
        "Alt+E",
        "show_editor",
    ),
    ("Vista", "Editor sotto / a fianco", "Alt+L", "layout"),
    ("FSRS", "Giorni leggeri della settimana…", "", "fsrs_week"),
    ("FSRS", "Giorni leggeri in date precise…", "", "fsrs:dates"),
    ("FSRS", "Applica ora i giorni leggeri", "", "fsrs:easy"),
    ("FSRS", "", "", ""),
    ("FSRS", "Ripianifica le carte recenti…", "", "fsrs:recent"),
    ("FSRS", "Ripianifica tutto…", "", "fsrs:reschedule"),
    ("FSRS", "Ripianifica le selezionate", "", "fsrs:selected"),
    ("FSRS", "", "", ""),
    ("FSRS", "Programma una pausa…", "", "fsrs:break"),
    ("FSRS", "Rimanda…", "", "fsrs:postpone"),
    ("FSRS", "Anticipa…", "", "fsrs:advance"),
    ("FSRS", "Limita i ripassi al giorno…", "", "fsrs:flatten"),
    ("FSRS", "Distanzia le carte sorelle…", "", "fsrs:disperse"),
    ("Aiuto", "Tasti e ricerca", "F1", "help"),
];

const MENUS: [&str; 7] = ["Modifica", "Note", "Carte", "Vai", "Vista", "FSRS", "Aiuto"];

const WEEK: [&str; 7] = [
    "Lunedì",
    "Martedì",
    "Mercoledì",
    "Giovedì",
    "Venerdì",
    "Sabato",
    "Domenica",
];

/// Settings of the FSRS menu, as the helper reports them.
#[derive(Deserialize)]
struct Fsrs {
    presets: Vec<Preset>,
    dates: Vec<String>,
    recent: u32,
    balancer: bool,
    postpone: usize,
    advance: usize,
}

#[derive(Deserialize)]
struct Preset {
    id: i64,
    name: String,
    days: Vec<String>,
}

const FLAG_COLORS: [Color; 8] = [
    FAINT,
    Color::Rgb(0xd6, 0x60, 0x6e),
    Color::Rgb(0xd0, 0x8a, 0x50),
    Color::Rgb(0x7f, 0xa8, 0x70),
    Color::Rgb(0x6f, 0x94, 0xc8),
    Color::Rgb(0xd8, 0x88, 0xb0),
    Color::Rgb(0x60, 0xb0, 0xa8),
    Color::Rgb(0x9c, 0x7c, 0xc8),
];

fn row_color(name: &str) -> Option<Color> {
    Some(match name {
        "suspended" => Color::Rgb(0xb0, 0xa0, 0x60),
        "buried" => Color::Rgb(0x90, 0x70, 0x50),
        "marked" => Color::Rgb(0xa8, 0x80, 0xd0),
        "deleted" => FAINT,
        other => {
            let names = [
                "red",
                "orange",
                "green",
                "blue",
                "pink",
                "turquoise",
                "purple",
            ];
            let index = names.iter().position(|n| other.contains(n))?;
            FLAG_COLORS[index + 1]
        }
    })
}

/// Cut or fill to exactly `width` columns.
fn fit(text: &str, width: usize) -> String {
    let mut out = String::new();
    let mut used = 0;
    let total: usize = text.chars().map(|c| c.width().unwrap_or(0)).sum();
    for c in text.chars() {
        let w = c.width().unwrap_or(0);
        if used + w > width || (total > width && used + w + 1 > width) {
            out.push('…');
            used += 1;
            break;
        }
        out.push(c);
        used += w;
    }
    out.push_str(&" ".repeat(width.saturating_sub(used)));
    out
}

pub struct Browser {
    table: Table,
    query: Input,
    typed: Option<Instant>,
    /// The whole search is selected: the next letter replaces it.
    replace: bool,
    ids: Vec<i64>,
    rows: HashMap<i64, Row>,
    cursor: usize,
    /// Where a Shift selection starts.
    anchor: usize,
    selected: HashSet<i64>,
    first: usize,
    pane: Pane,
    tree: Vec<Node>,
    open: HashSet<String>,
    leaves: Vec<Leaf>,
    leaf: usize,
    leaf_first: usize,
    filter: Input,
    filtering: bool,
    editor: Option<Editor>,
    /// Row whose note is in the editor, and since when another is wanted.
    shown: i64,
    moved: Option<Instant>,
    preview: Option<Preview>,
    preview_on: bool,
    media_ready: bool,
    show_sidebar: bool,
    show_editor: bool,
    beside: Option<bool>,
    popup: Option<Popup>,
    status: String,
    menu_bar: Vec<(Rect, usize)>,
    areas: Areas,
    headers: Vec<(Rect, String)>,
}

#[derive(Default)]
struct Areas {
    query: Rect,
    sidebar: Rect,
    filter: Rect,
    table: Rect,
    editor: Rect,
    preview: Rect,
}

impl Browser {
    pub fn new(card_id: i64) -> Result<Self> {
        let table: Table = request("browser_state", json!({}))?;
        let mut out = Self {
            table,
            query: Input::default(),
            typed: None,
            replace: card_id == 0,
            ids: Vec::new(),
            rows: HashMap::new(),
            cursor: 0,
            anchor: 0,
            selected: HashSet::new(),
            first: 0,
            pane: Pane::Table,
            tree: request("sidebar", json!({}))?,
            open: ["Oggi", "Stato carta", "Mazzi", "Ricerche salvate"]
                .map(String::from)
                .into(),
            leaves: Vec::new(),
            leaf: 0,
            leaf_first: 0,
            filter: Input::default(),
            filtering: false,
            editor: None,
            shown: 0,
            moved: None,
            preview: None,
            preview_on: false,
            media_ready: false,
            show_sidebar: true,
            show_editor: true,
            beside: None,
            popup: None,
            status: String::new(),
            menu_bar: Vec::new(),
            areas: Areas::default(),
            headers: Vec::new(),
        };
        out.query = Input::new(if card_id == 0 {
            "deck:current".into()
        } else {
            format!("cid:{card_id}")
        });
        if card_id == 0 {
            out.pane = Pane::Query;
        }
        out.search()?;
        out.build_leaves();
        Ok(out)
    }

    pub fn init_media(&mut self) {
        self.media_ready = true;
    }

    pub fn title(&self) -> String {
        format!("Anki · Cerca · {}", self.query.value())
    }

    pub fn pictures(&self) -> Vec<(String, Rect)> {
        let mut out = self
            .editor
            .as_ref()
            .filter(|_| self.show_editor)
            .map_or(Vec::new(), |e| e.pictures.clone());
        if self.popup.is_some() || self.editor.as_ref().is_some_and(Editor::busy) {
            out.push(("menu".into(), Rect::ZERO));
        }
        if let Some(preview) = &self.preview {
            let key = format!("{}{}", preview.source, preview.answer);
            out.push((key, self.areas.preview));
        }
        out
    }

    // ---------------------------------------------------------------- data

    fn search(&mut self) -> Result<()> {
        self.typed = None;
        let current = self.current();
        let args = json!({
            "query": self.query.value(),
            "notes": self.table.notes,
            "sort": self.table.sort,
            "reverse": self.table.reverse,
        });
        self.ids = request("browser_search", args)?;
        self.rows.clear();
        let known: HashSet<i64> = self.ids.iter().copied().collect();
        self.selected.retain(|id| known.contains(id));
        self.cursor = current
            .and_then(|id| self.ids.iter().position(|&i| i == id))
            .unwrap_or_else(|| self.cursor.min(self.ids.len().saturating_sub(1)));
        if self.selected.is_empty() {
            self.select_only(self.cursor);
        }
        self.moved = Some(Instant::now());
        Ok(())
    }

    fn try_search(&mut self) {
        let result = self.search();
        match result {
            Ok(()) => self.status.clear(),
            Err(error) => {
                self.ids.clear();
                self.selected.clear();
                let text = format!("{error:#}").replace(['\u{2068}', '\u{2069}'], "");
                self.status = format!("Ricerca: {text}");
            }
        }
    }

    /// Something changed, here or in another window.
    pub fn refresh(&mut self) {
        if let Ok(tree) = request("sidebar", json!({})) {
            self.tree = tree;
            self.build_leaves();
        }
        self.try_search();
        if let Some(editor) = self.editor.as_mut() {
            if editor.refresh().is_err() {
                self.editor = None;
                self.shown = 0;
            }
        }
        self.moved = Some(Instant::now());
    }

    pub fn tick(&mut self) {
        if self
            .typed
            .is_some_and(|at| at.elapsed() >= Duration::from_millis(300))
        {
            self.first = 0;
            self.try_search();
        }
        if let Some(editor) = self.editor.as_mut() {
            editor.tick();
        }
        if self
            .moved
            .is_some_and(|at| at.elapsed() >= Duration::from_millis(60))
        {
            self.moved = None;
            self.show_current();
        }
        if self.preview_on {
            self.update_preview();
        }
    }

    fn current(&self) -> Option<i64> {
        self.ids.get(self.cursor).copied()
    }

    fn show_current(&mut self) {
        let id = self.current().unwrap_or(0);
        if id == self.shown && self.editor.is_some() {
            return;
        }
        if !self.save_note() {
            return;
        }
        self.shown = id;
        if id == 0 {
            self.editor = None;
            return;
        }
        let key = if self.table.notes {
            "note_id"
        } else {
            "card_id"
        };
        let loaded = request(
            "note_info",
            Value::Object([(key.to_string(), json!(id))].into_iter().collect()),
        )
        .and_then(|note| match self.editor.as_mut() {
            Some(editor) => {
                editor.load(note);
                Ok(())
            }
            None => {
                self.editor = Some(Editor::edit(note)?);
                Ok(())
            }
        });
        if loaded.is_err() {
            self.editor = None;
        }
    }

    /// False when the open note could not be saved: it stays on screen.
    fn save_note(&mut self) -> bool {
        let Some(editor) = self.editor.as_mut() else {
            return true;
        };
        match editor.save() {
            Ok(saved) => {
                if saved {
                    self.rows.clear();
                }
                true
            }
            Err(error) => {
                self.status = format!("Nota non salvata: {error:#}");
                false
            }
        }
    }

    pub fn close(&mut self) -> bool {
        self.editor.as_mut().is_none_or(Editor::close)
    }

    fn update_preview(&mut self) {
        let Some(editor) = &self.editor else {
            self.preview = None;
            return;
        };
        let values = editor.values();
        let source = format!("{}\n{}", editor.note.card_id, values.join("\u{1f}"));
        if self.preview.as_ref().is_some_and(|p| p.source == source) {
            return;
        }
        let args = json!({ "card_id": editor.note.card_id, "fields": values });
        let Ok(face) = request("preview", args) else {
            return;
        };
        let old = self.preview.take();
        let answer = old.as_ref().is_some_and(|p| p.answer);
        let media = old.map(|p| p.media).unwrap_or_default();
        self.preview = Some(Preview {
            face,
            state: FaceState::default().next(),
            answer,
            source,
            media,
        });
    }

    fn ensure_rows(&mut self, from: usize, count: usize) {
        let wanted: Vec<i64> = self
            .ids
            .iter()
            .skip(from)
            .take(count)
            .filter(|id| !self.rows.contains_key(id))
            .copied()
            .collect();
        if wanted.is_empty() {
            return;
        }
        let args = json!({ "ids": wanted, "notes": self.table.notes });
        if let Ok(rows) = request::<Vec<Row>>("browser_rows", args) {
            self.rows.extend(wanted.into_iter().zip(rows));
        }
    }

    // ---------------------------------------------------------------- selection

    fn select_only(&mut self, index: usize) {
        self.selected.clear();
        self.selected.extend(self.ids.get(index));
        self.anchor = index;
    }

    fn go(&mut self, index: usize, extend: bool) {
        if self.ids.is_empty() {
            return;
        }
        self.cursor = index.min(self.ids.len() - 1);
        if extend {
            let (a, b) = (self.anchor.min(self.cursor), self.anchor.max(self.cursor));
            self.selected = self.ids[a.min(self.ids.len() - 1)..=b]
                .iter()
                .copied()
                .collect();
        } else {
            self.select_only(self.cursor);
        }
        self.moved = Some(Instant::now());
        self.status.clear();
    }

    /// Selected rows, in the order of the table.
    fn chosen(&self) -> Vec<i64> {
        self.ids
            .iter()
            .filter(|id| self.selected.contains(id))
            .copied()
            .collect()
    }

    // ---------------------------------------------------------------- sidebar

    fn build_leaves(&mut self) {
        fn walk(
            nodes: &[Node],
            depth: usize,
            parent: &str,
            open: &HashSet<String>,
            words: &str,
            out: &mut Vec<Leaf>,
        ) -> bool {
            let mut any = false;
            for node in nodes {
                let path = if parent.is_empty() {
                    node.label.clone()
                } else {
                    format!("{parent}\u{1f}{}", node.label)
                };
                let at = out.len();
                let is_open = open.contains(&path) || !words.is_empty();
                out.push(Leaf {
                    depth,
                    node: Node {
                        children: Vec::new(),
                        ..node.clone()
                    },
                    path: path.clone(),
                    open: is_open,
                });
                // `kind` keeps whether there is something to open.
                let mut found = words.is_empty() || node.label.to_lowercase().contains(words);
                if is_open && !node.children.is_empty() {
                    found |= walk(&node.children, depth + 1, &path, open, words, out);
                }
                if found {
                    any = true;
                } else {
                    out.truncate(at);
                }
            }
            any
        }
        let words = self.filter.value().to_lowercase();
        let mut leaves = Vec::new();
        walk(&self.tree, 0, "", &self.open, &words, &mut leaves);
        self.leaves = leaves;
        self.leaf = self.leaf.min(self.leaves.len().saturating_sub(1));
    }

    fn has_children(&self, leaf: &Leaf) -> bool {
        let mut nodes = &self.tree;
        let mut found = None;
        for part in leaf.path.split('\u{1f}') {
            found = nodes.iter().find(|n| n.label == part);
            match found {
                Some(node) => nodes = &node.children,
                None => return false,
            }
        }
        found.is_some_and(|n| !n.children.is_empty())
    }

    fn toggle_leaf(&mut self, index: usize, open: Option<bool>) {
        let Some(leaf) = self.leaves.get(index) else {
            return;
        };
        let path = leaf.path.clone();
        let want = open.unwrap_or(!self.open.contains(&path));
        if want {
            self.open.insert(path);
        } else {
            self.open.remove(&path);
        }
        self.build_leaves();
    }

    /// Click: search this; with Ctrl: this too; with Shift: this or the old search.
    fn search_leaf(&mut self, index: usize, modifiers: KeyModifiers) {
        let Some(leaf) = self.leaves.get(index).cloned() else {
            return;
        };
        self.leaf = index;
        if leaf.node.search.is_empty() {
            self.toggle_leaf(index, None);
            return;
        }
        let old = self.query.value().trim().to_string();
        let new = leaf.node.search;
        let text = if old.is_empty()
            || !modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::SHIFT)
        {
            new
        } else if modifiers.contains(KeyModifiers::CONTROL) {
            format!("{old} {new}")
        } else {
            format!("({old}) or ({new})")
        };
        self.set_query(text);
    }

    fn set_query(&mut self, text: String) {
        self.query = Input::new(text);
        self.first = 0;
        self.cursor = 0;
        self.selected.clear();
        self.try_search();
    }

    fn leaf_menu(&mut self, index: usize, at: Position) {
        let Some(leaf) = self.leaves.get(index).cloned() else {
            return;
        };
        self.leaf = index;
        let mut entries = Vec::new();
        if !leaf.node.search.is_empty() {
            entries.push(Entry::new("Cerca", "Invio", "leaf_search"));
            entries.push(Entry::new(
                "Aggiungi alla ricerca (e)",
                "Ctrl+clic",
                "leaf_and",
            ));
            entries.push(Entry::new(
                "Aggiungi alla ricerca (o)",
                "Maiusc+clic",
                "leaf_or",
            ));
        }
        match leaf.node.kind.as_str() {
            "deck" => entries.push(Entry::new("Rinomina il mazzo…", "", "leaf_rename_deck")),
            "tag" => {
                entries.push(Entry::new("Rinomina l'etichetta…", "", "leaf_rename_tag"));
                entries.push(Entry::new("Elimina l'etichetta…", "", "leaf_delete_tag"));
            }
            "saved" => entries.push(Entry::new("Elimina la ricerca", "", "leaf_delete_search")),
            "saved_root" => {
                entries.push(Entry::new("Salva la ricerca attuale…", "", "save_search"))
            }
            "tag_root" => {
                entries.push(Entry::new(
                    "Togli le etichette inutilizzate",
                    "",
                    "clear_tags",
                ));
            }
            "notetype" => {
                entries.push(Entry::new(
                    "Modelli delle carte…",
                    "",
                    format!("cards:{}", leaf.node.id),
                ));
            }
            _ => {}
        }
        if !entries.is_empty() {
            self.popup = Some(Popup::Menu(
                Menu::new(&leaf.node.label, entries).at(at.x, at.y),
            ));
        }
    }

    // ---------------------------------------------------------------- commands

    fn open_menu(&mut self, index: usize) {
        let name = MENUS[index];
        let entries = COMMANDS
            .iter()
            .filter(|c| c.0 == name)
            .map(|c| Entry::new(c.1, c.2, c.3))
            .collect();
        let at = self
            .menu_bar
            .get(index)
            .map_or(Position::ORIGIN, |(area, _)| {
                Position::new(area.x, area.y + 1)
            });
        self.popup = Some(Popup::Menu(Menu::new(name, entries).at(at.x, at.y)));
    }

    fn form(&mut self, title: &str, id: &str, items: Vec<Item>, note: &str) {
        self.popup = Some(Popup::Form(Form::new(title, id, items).note(note)));
    }

    /// Names for the suggestions of the forms.
    fn names(&self, what: &str) -> Vec<String> {
        let all: Value = request("names", json!({})).unwrap_or_default();
        all[what]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str().or(v["name"].as_str()).map(String::from))
            .collect()
    }

    fn operation(&mut self, op: &str, values: &[&str]) -> Result<()> {
        if !self.save_note() {
            return Ok(());
        }
        let ids = self.chosen();
        let args = json!({
            "op": op,
            "ids": ids,
            "current": self.current(),
            "notes": self.table.notes,
            "values": values,
        });
        let status: String = request("operation", args)?;
        if op == "delete" {
            self.editor = None;
            self.shown = 0;
        }
        self.refresh();
        self.status = status;
        Ok(())
    }

    /// One tool of the FSRS Helper add-on.
    fn fsrs_tool(&mut self, tool: &str, values: &[&str]) -> Result<()> {
        if !self.save_note() {
            return Ok(());
        }
        let args = json!({
            "tool": tool,
            "ids": self.chosen(),
            "notes": self.table.notes,
            "values": values,
        });
        let status: String = request("fsrs_tool", args)?;
        self.refresh();
        self.status = format!("{status} · Ctrl+Z annulla");
        Ok(())
    }

    fn fsrs_form(&mut self, tool: &str) -> Result<()> {
        let info: Fsrs = request("fsrs_info", json!({}))?;
        let all = "(tutti i mazzi)";
        let mut decks = vec![all.to_string()];
        decks.extend(self.names("decks"));
        let deck = Item::choice("Mazzo", all, decks);
        let id = format!("fsrs:{tool}");
        let undo = "Ctrl+Z annulla.";
        match tool {
            "easy" | "selected" => self.fsrs_tool(tool, &[])?,
            "dates" => self.form(
                "Giorni leggeri in date precise",
                &id,
                vec![Item::text("Date", &info.dates.join(" "))],
                &format!("Come 2027-01-15, separate da spazi. Le carte di quei giorni si spostano subito ai giorni vicini. {undo}"),
            ),
            "recent" => self.form(
                "Ripianifica le carte recenti",
                &id,
                vec![deck],
                &format!("Le carte ripassate negli ultimi {} giorni. {undo}", info.recent),
            ),
            "reschedule" => self.form(
                "Ripianifica tutto",
                &id,
                vec![deck],
                &format!("Ricalcola la scadenza di tutte le carte: oggi possono diventarne molte. {undo}"),
            ),
            "break" => self.form(
                "Programma una pausa",
                &id,
                vec![
                    Item::text("Giorni di pausa", "3"),
                    Item::text("Recupera in giorni", "7"),
                    deck,
                ],
                &format!("Sposta dopo la pausa anche le arretrate e quelle di oggi. {undo}"),
            ),
            "postpone" | "advance" => {
                let (title, safe) = if tool == "postpone" {
                    ("Rimanda", info.postpone)
                } else {
                    ("Anticipa", info.advance)
                };
                self.form(
                    title,
                    &id,
                    vec![Item::text("Quante carte", &safe.clamp(1, 10).to_string()), deck],
                    &format!("Su tutti i mazzi, fino a {safe} carte senza rischi per la memoria. {undo}"),
                );
            }
            "flatten" => self.form(
                "Limita i ripassi al giorno",
                &id,
                vec![Item::text("Ripassi al giorno", "100"), deck],
                &format!("Sposta avanti quelli in più. Può abbassare di molto la ritenzione. {undo}"),
            ),
            "disperse" => self.form(
                "Distanzia le carte sorelle",
                &id,
                vec![deck],
                &format!("Allontana tra loro le carte della stessa nota. {undo}"),
            ),
            "week" => {
                let entries = info
                    .presets
                    .iter()
                    .map(|p| {
                        let light: Vec<String> = WEEK
                            .iter()
                            .zip(&p.days)
                            .filter(|(_, load)| *load != "Normale")
                            .map(|(day, load)| {
                                let day: String = day.chars().take(3).collect();
                                format!("{day} {}", load.to_lowercase())
                            })
                            .collect();
                        Entry::new(p.name.clone(), light.join(", "), format!("fsrs_days:{}", p.id))
                    })
                    .collect();
                self.popup = Some(Popup::Menu(Menu::new("Preset", entries)));
            }
            _ => {}
        }
        Ok(())
    }

    fn fsrs_days(&mut self, preset: i64) -> Result<()> {
        let info: Fsrs = request("fsrs_info", json!({}))?;
        let Some(found) = info.presets.iter().find(|p| p.id == preset) else {
            return Ok(());
        };
        let loads = ["Normale", "Ridotto", "Minimo"].map(String::from).to_vec();
        let items = WEEK
            .iter()
            .zip(&found.days)
            .map(|(day, load)| Item::choice(day, load, loads.clone()))
            .collect();
        let note = if info.balancer {
            "Vale dai prossimi ripassi. Per spostare anche le carte già programmate: Applica ora i giorni leggeri."
        } else {
            "Il bilanciamento del carico è spento in Anki: finché lo è, questi giorni non contano."
        };
        self.form(
            &format!("Giorni leggeri · {}", found.name),
            &format!("fsrs_week:{preset}"),
            items,
            note,
        );
        Ok(())
    }

    fn count(&self) -> String {
        match self.selected.len() {
            1 => "1 selezionata".into(),
            n => format!("{n} selezionate"),
        }
    }

    fn card_id(&self) -> i64 {
        self.editor.as_ref().map_or(0, |e| e.note.card_id)
    }

    fn run(&mut self, command: &str) -> Result<()> {
        let (name, value) = command.split_once(':').unwrap_or((command, ""));
        let count = self.count();
        match name {
            "undo" | "redo" | "suspend" | "bury" | "mark" | "clear_tags" => {
                self.operation(name, &[])?;
            }
            "fsrs_week" => self.fsrs_form("week")?,
            "fsrs_days" => self.fsrs_days(value.parse()?)?,
            "fsrs" => self.fsrs_form(value)?,
            "duplicate" => self.operation("copy", &[])?,
            "flag" => self.operation("flag", &[value])?,
            "give" => self.operation("grade", &[value])?,
            "select_all" => {
                self.selected = self.ids.iter().copied().collect();
                self.status = self.count();
            }
            "invert" => {
                self.selected = self
                    .ids
                    .iter()
                    .filter(|id| !self.selected.contains(id))
                    .copied()
                    .collect();
                self.status = self.count();
            }
            "select_notes" => {
                // All the cards of the selected notes, as the desktop browser does.
                let ids: Vec<String> = self.chosen().iter().map(i64::to_string).collect();
                let kind = if self.table.notes { "nid" } else { "cid" };
                let mut notes: Vec<i64> = Vec::new();
                for part in ids.chunks(500) {
                    let query = format!("{kind}:{}", part.join(","));
                    let args = json!({ "query": query, "notes": true, "sort": "noteFld", "reverse": false });
                    notes.extend(request::<Vec<i64>>("browser_search", args)?);
                }
                let list: Vec<String> = notes.iter().map(i64::to_string).collect();
                self.set_query(format!("nid:{}", list.join(",")));
                self.selected = self.ids.iter().copied().collect();
            }
            "close" => {}
            "add" => {
                let deck = self.editor.as_ref().map_or(0, |e| e.note.deck_id);
                window::open(Target::Add(deck))?;
            }
            "cards" => window::open(Target::Cards(value.parse()?))?,
            "copy" => self.operation("copy", &[])?,
            "delete" => self.form(
                "Elimina le note",
                "delete",
                Vec::new(),
                &format!("{count}: le note e tutte le loro carte. Ctrl+Z annulla."),
            ),
            "add_tags" => {
                let tags = self.names("tags");
                self.form("Aggiungi etichette", "add_tags", vec![Item::tags("Etichette", tags)], &count);
            }
            "remove_tags" => {
                let tags = self.names("tags");
                self.form("Togli etichette", "remove_tags", vec![Item::tags("Etichette", tags)], &count);
            }
            "deck" => {
                let decks = self.names("decks");
                let deck = self
                    .editor
                    .as_ref()
                    .map_or(String::new(), |e| e.note.deck.clone());
                self.form("Cambia mazzo", "deck", vec![Item::choice("Mazzo", &deck, decks)], &count);
            }
            "due" => self.form(
                "Imposta scadenza",
                "due",
                vec![Item::text("Giorni", "")],
                &format!(
                    "{count}\n0 = oggi · 1 = domani · 3-7 = a caso tra 3 e 7 · 7! = cambia anche l'intervallo"
                ),
            ),
            "forget" => self.form(
                "Riporta a nuove",
                "forget",
                vec![
                    Item::check("Rimetti nella posizione originale", true),
                    Item::check("Azzera ripassi ed errori", false),
                ],
                &count,
            ),
            "reposition" => self.form(
                "Riposiziona le carte nuove",
                "reposition",
                vec![
                    Item::text("Posizione iniziale", "0"),
                    Item::text("Passo", "1"),
                    Item::check("Ordine casuale", false),
                    Item::check("Sposta le carte esistenti", false),
                ],
                &count,
            ),
            "grade" => {
                let entries = ["Again", "Hard", "Good", "Easy"]
                    .iter()
                    .enumerate()
                    .map(|(i, n)| Entry::new(*n, "", format!("give:{}", i + 1)))
                    .collect();
                self.popup = Some(Popup::Menu(Menu::new("Valuta ora", entries)));
            }
            "notetype" => {
                let types = self.names("notetypes");
                let current = self
                    .editor
                    .as_ref()
                    .map_or(String::new(), |e| e.note.notetype.clone());
                self.form(
                    "Cambia tipo di nota",
                    "notetype",
                    vec![Item::choice("Nuovo tipo", &current, types)],
                    &format!("{count}. I campi passano a quelli con lo stesso nome, poi in ordine.\nLa prossima sincronizzazione sarà completa."),
                );
            }
            "notetypes" => {
                let entries = self
                    .tree
                    .iter()
                    .find(|n| n.label == "Tipi di nota")
                    .into_iter()
                    .flat_map(|n| &n.children)
                    .map(|n| Entry::new(n.label.clone(), "modelli", format!("cards:{}", n.id)))
                    .collect();
                self.popup = Some(Popup::Menu(Menu::new("Tipi di nota", entries).filtered()));
            }
            "replace" => {
                let mut fields = vec!["(tutti i campi)".to_string()];
                if let Some(editor) = &self.editor {
                    fields.extend(editor.note.fields.iter().map(|f| f.name.clone()));
                }
                self.form(
                    "Trova e sostituisci",
                    "replace",
                    vec![
                        Item::text("Trova", ""),
                        Item::text("Sostituisci con", ""),
                        Item::choice("Campo", "(tutti i campi)", fields),
                        Item::check("Espressione regolare", false),
                        Item::check("Maiuscole e minuscole diverse", false),
                        Item::check("Solo le note selezionate", true),
                    ],
                    &count,
                );
            }
            "duplicates" => {
                let fields = self.editor.as_ref().map_or(Vec::new(), |e| {
                    e.note.fields.iter().map(|f| f.name.clone()).collect()
                });
                let first = fields.first().cloned().unwrap_or_default();
                self.form(
                    "Trova doppioni",
                    "duplicates",
                    vec![Item::choice("Campo", &first, fields), Item::text("Solo in", "")],
                    "«Solo in» è una ricerca facoltativa, per esempio deck:Storia",
                );
            }
            "find_nids" => self.set_query(format!("nid:{value}")),
            "filtered" => {
                let query = self.query.value().to_string();
                self.form(
                    "Mazzo filtrato",
                    "filtered",
                    vec![
                        Item::text("Nome", "Mazzo filtrato"),
                        Item::text("Ricerca", &query),
                        Item::text("Carte al massimo", "100"),
                        Item::check("Le risposte cambiano la programmazione", true),
                    ],
                    "",
                );
            }
            "save_search" => {
                let query = self.query.value().to_string();
                self.form(
                    "Salva la ricerca",
                    "save_search",
                    vec![Item::text("Nome", ""), Item::text("Ricerca", &query)],
                    "",
                );
            }
            "export" => {
                let home = dirs::home_dir().unwrap_or_default();
                let path = home.join(format!(
                    "note-{}.apkg",
                    chrono::Local::now().format("%Y%m%d-%H%M%S")
                ));
                self.form(
                    "Esporta le note",
                    "export",
                    vec![
                        Item::text("File", &path.display().to_string()),
                        Item::check("Con la programmazione", false),
                    ],
                    &format!("{count}\n.apkg con immagini e audio · .txt solo testo"),
                );
            }
            "info" => {
                let args = json!({ "card_id": self.card_id() });
                self.popup = Some(Popup::Page(Page {
                    title: "Informazioni sulla carta".into(),
                    lines: request("card_info", args)?,
                    scroll: 0,
                }));
            }
            "find" => {
                self.pane = Pane::Query;
                self.replace = true;
            }
            "filter" => {
                self.show_sidebar = true;
                self.pane = Pane::Sidebar;
                self.filtering = true;
            }
            "note" => {
                self.show_editor = true;
                self.pane = Pane::Editor;
            }
            "list" => self.pane = Pane::Table,
            "sidebar" => {
                self.show_sidebar = true;
                self.pane = Pane::Sidebar;
                self.filtering = false;
            }
            "first" => self.go(0, false),
            "last" => self.go(usize::MAX, false),
            "previous" => self.go(self.cursor.saturating_sub(1), false),
            "next" => self.go(self.cursor + 1, false),
            "mode" => {
                let query: Vec<String> = self.chosen().iter().map(i64::to_string).collect();
                let first = query.first().cloned();
                let was = if self.table.notes { "nid" } else { "cid" };
                self.table = request("browser_state", json!({ "notes": !self.table.notes }))?;
                self.selected.clear();
                self.shown = 0;
                self.search()?;
                // Stay on the same note.
                if let Some(id) = first {
                    let args = json!({
                        "query": format!("{was}:{id}"),
                        "notes": self.table.notes,
                        "sort": self.table.sort,
                        "reverse": self.table.reverse,
                    });
                    let same: Vec<i64> = request("browser_search", args)?;
                    if let Some(at) = same
                        .first()
                        .and_then(|id| self.ids.iter().position(|i| i == id))
                    {
                        self.go(at, false);
                    }
                }
            }
            "columns" => self.columns_menu(""),
            "column" => {
                let mut active = self.table.active.clone();
                match active.iter().position(|k| k == value) {
                    Some(at) if active.len() > 1 => {
                        active.remove(at);
                    }
                    Some(_) => {}
                    None => active.push(value.into()),
                }
                self.table = request("browser_state", json!({ "columns": active }))?;
                self.rows.clear();
                self.columns_menu(value);
            }
            "sort" => {
                let sortable = self
                    .table
                    .columns
                    .iter()
                    .any(|c| c.key == value && c.sortable);
                if sortable {
                    let reverse = self.table.sort == value && !self.table.reverse;
                    let args = json!({ "sort": value, "reverse": reverse });
                    self.table = request("browser_state", args)?;
                    self.search()?;
                } else {
                    self.status = "Questa colonna non si può ordinare".into();
                }
            }
            "preview" => {
                self.preview_on = !self.preview_on;
                if !self.preview_on {
                    self.preview = None;
                }
            }
            "show_sidebar" => {
                self.show_sidebar = !self.show_sidebar;
                if self.pane == Pane::Sidebar {
                    self.pane = Pane::Table;
                }
            }
            "show_editor" => {
                self.show_editor = !self.show_editor;
                if self.pane == Pane::Editor {
                    self.pane = Pane::Table;
                }
            }
            "layout" => self.beside = Some(!self.is_beside()),
            "help" => {
                self.popup = Some(Popup::Page(Page {
                    title: "Tasti e ricerca".into(),
                    lines: help(),
                    scroll: 0,
                }));
            }
            "leaf_search" => self.search_leaf(self.leaf, KeyModifiers::empty()),
            "leaf_and" => self.search_leaf(self.leaf, KeyModifiers::CONTROL),
            "leaf_or" => self.search_leaf(self.leaf, KeyModifiers::SHIFT),
            "leaf_rename_deck" | "leaf_rename_tag" | "leaf_delete_tag" | "leaf_delete_search" => {
                let Some(leaf) = self.leaves.get(self.leaf).cloned() else {
                    return Ok(());
                };
                let id = leaf.node.id;
                match name {
                    "leaf_rename_deck" => {
                        let full = leaf.path.replace('\u{1f}', "::");
                        let full = full.split_once("::").map_or("", |p| p.1).to_string();
                        let items = vec![Item::text("Nome completo", &full)];
                        self.form("Rinomina il mazzo", &format!("rename_deck:{id}"), items, "");
                    }
                    "leaf_rename_tag" => {
                        let items = vec![Item::text("Nome completo", &id)];
                        self.form("Rinomina l'etichetta", &format!("rename_tag:{id}"), items, "");
                    }
                    "leaf_delete_tag" => {
                        let text = format!("«{id}» verrà tolta da tutte le note. Ctrl+Z annulla.");
                        self.form("Elimina l'etichetta", &format!("delete_tag:{id}"), vec![], &text);
                    }
                    _ => self.operation("delete_search", &[&id])?,
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn columns_menu(&mut self, at: &str) {
        let entries = self
            .table
            .columns
            .iter()
            .map(|c| {
                let on = self.table.active.contains(&c.key);
                let label = format!("{} {}", if on { "[×]" } else { "[ ]" }, c.label);
                Entry::new(label, "", format!("column:{}", c.key))
            })
            .collect();
        let menu = Menu::new("Colonne", entries).select(&format!("column:{at}"));
        self.popup = Some(Popup::Menu(menu));
    }

    fn submit(&mut self, id: &str, values: &[String]) -> Result<()> {
        let (name, target) = id.split_once(':').unwrap_or((id, ""));
        let mut all: Vec<&str> = values.iter().map(String::as_str).collect();
        match name {
            "rename_deck" | "rename_tag" | "delete_tag" => {
                all.insert(0, target);
                self.operation(name, &all)?;
            }
            "duplicates" => {
                #[derive(Deserialize)]
                struct Group {
                    text: String,
                    nids: Vec<i64>,
                }
                let args = json!({ "field": values[0], "search": values[1] });
                let groups: Vec<Group> = request("duplicates", args)?;
                if groups.is_empty() {
                    self.status = "Nessun doppione".into();
                    return Ok(());
                }
                let join =
                    |ids: &[i64]| ids.iter().map(i64::to_string).collect::<Vec<_>>().join(",");
                let every: Vec<i64> = groups.iter().flat_map(|g| g.nids.clone()).collect();
                let mut entries = vec![Entry::new(
                    format!("Mostrali tutti ({} note)", every.len()),
                    "",
                    format!("find_nids:{}", join(&every)),
                )];
                entries.extend(groups.iter().map(|g| {
                    let hint = format!("{} note", g.nids.len());
                    Entry::new(g.text.clone(), hint, format!("find_nids:{}", join(&g.nids)))
                }));
                let title = format!("{} gruppi di doppioni", groups.len());
                self.popup = Some(Popup::Menu(Menu::new(&title, entries).filtered()));
            }
            "fsrs" => self.fsrs_tool(target, &all)?,
            "fsrs_week" => {
                all.insert(0, target);
                self.fsrs_tool("week", &all)?;
            }
            _ => self.operation(name, &all)?,
        }
        Ok(())
    }

    fn attempt(&mut self, result: Result<()>) {
        if let Err(error) = result {
            let text = format!("{error:#}").replace(['\u{2068}', '\u{2069}'], "");
            self.status = format!("Errore: {text}");
        }
    }

    // ---------------------------------------------------------------- input

    /// True when the window must close.
    pub fn key(&mut self, key: KeyEvent) -> bool {
        if let Some(popup) = self.popup.as_mut() {
            // Left and right go from menu to menu.
            let bar = match popup {
                Popup::Menu(menu) => MENUS.iter().position(|m| *m == menu.title),
                _ => None,
            };
            if let (Some(index), KeyCode::Left | KeyCode::Right) = (bar, key.code) {
                let step = if key.code == KeyCode::Right {
                    1
                } else {
                    MENUS.len() - 1
                };
                self.open_menu((index + step) % MENUS.len());
                return false;
            }
            let reply = popup.key(key);
            return self.answer(reply);
        }
        let editing = self.pane == Pane::Editor;
        if let Some(editor) = self.editor.as_mut() {
            if editing || editor.busy() {
                if editor.key(key) == Handled::Yes {
                    return false;
                }
                if key.code == KeyCode::Esc {
                    self.save_note();
                    self.pane = Pane::Table;
                    return false;
                }
            }
        }
        if key.code == KeyCode::F(10) {
            self.open_menu(0);
            return false;
        }
        // Home and End belong to the text fields.
        let typing = editing || self.pane == Pane::Query || self.filtering;
        let command = COMMANDS.iter().find(|c| {
            matches(c.2, &key) && !(typing && matches!(key.code, KeyCode::Home | KeyCode::End))
        });
        if let Some(command) = command {
            if command.3 == "close" {
                return true;
            }
            let result = self.run(command.3);
            self.attempt(result);
            return false;
        }
        match self.pane {
            Pane::Query => match key.code {
                KeyCode::Char('a') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    self.replace = true;
                }
                KeyCode::Esc => {
                    if self.query.value().is_empty() {
                        return true;
                    }
                    self.pane = Pane::Table;
                }
                KeyCode::Enter | KeyCode::Down => {
                    if self.typed.is_some() || key.code == KeyCode::Enter {
                        self.try_search();
                    }
                    self.pane = Pane::Table;
                }
                KeyCode::Tab => self.pane = Pane::Table,
                KeyCode::BackTab => self.pane = Pane::Sidebar,
                _ => {
                    let before = self.query.value().to_string();
                    let all = std::mem::take(&mut self.replace);
                    let types = matches!(key.code, KeyCode::Char(_));
                    if all && (types || key.code == KeyCode::Backspace) {
                        self.query = Input::default();
                    }
                    input_from_key(&mut self.query, key);
                    if before != self.query.value() {
                        self.typed = Some(Instant::now());
                    }
                }
            },
            Pane::Sidebar => self.sidebar_key(key),
            Pane::Table => return self.table_key(key),
            Pane::Editor => {
                if key.code == KeyCode::Tab || self.editor.is_none() {
                    self.pane = Pane::Table;
                }
            }
        }
        false
    }

    fn table_key(&mut self, key: KeyEvent) -> bool {
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        let page = self.areas.table.height.saturating_sub(2).max(1) as usize;
        match key.code {
            KeyCode::Esc => return true,
            KeyCode::Up if self.cursor == 0 && !shift => self.pane = Pane::Query,
            KeyCode::Up => self.go(self.cursor.saturating_sub(1), shift),
            KeyCode::Down => self.go(self.cursor + 1, shift),
            KeyCode::PageUp => self.go(self.cursor.saturating_sub(page), shift),
            KeyCode::PageDown => self.go(self.cursor + page, shift),
            KeyCode::Home => self.go(0, shift),
            KeyCode::End => self.go(usize::MAX, shift),
            KeyCode::Char(' ') => {
                if let Some(id) = self.current() {
                    if !self.selected.remove(&id) {
                        self.selected.insert(id);
                    }
                    self.anchor = self.cursor;
                }
            }
            KeyCode::Char('/') => {
                self.pane = Pane::Query;
                self.replace = true;
            }
            KeyCode::Char('a') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                let result = self.run("select_all");
                self.attempt(result);
            }
            KeyCode::Enter | KeyCode::Tab => {
                self.show_editor = true;
                self.pane = Pane::Editor;
            }
            KeyCode::BackTab => self.pane = Pane::Query,
            KeyCode::Left if self.show_sidebar => self.pane = Pane::Sidebar,
            KeyCode::Delete => {
                let result = self.run("delete");
                self.attempt(result);
            }
            _ => {}
        }
        false
    }

    fn sidebar_key(&mut self, key: KeyEvent) {
        if self.filtering {
            match key.code {
                KeyCode::Esc => {
                    self.filter = Input::default();
                    self.filtering = false;
                }
                KeyCode::Enter | KeyCode::Down | KeyCode::Tab => self.filtering = false,
                _ => {
                    input_from_key(&mut self.filter, key);
                }
            }
            self.build_leaves();
            return;
        }
        match key.code {
            KeyCode::Up if self.leaf == 0 => self.filtering = true,
            KeyCode::Up => self.leaf -= 1,
            KeyCode::Down => self.leaf = (self.leaf + 1).min(self.leaves.len().saturating_sub(1)),
            KeyCode::PageUp => self.leaf = self.leaf.saturating_sub(20),
            KeyCode::PageDown => {
                self.leaf = (self.leaf + 20).min(self.leaves.len().saturating_sub(1));
            }
            KeyCode::Home => self.leaf = 0,
            KeyCode::End => self.leaf = self.leaves.len().saturating_sub(1),
            KeyCode::Right => {
                let leaf = self.leaves.get(self.leaf);
                if leaf.is_some_and(|l| !l.open && self.has_children(l)) {
                    self.toggle_leaf(self.leaf, Some(true));
                } else {
                    self.pane = Pane::Table;
                }
            }
            KeyCode::Left => {
                let Some(leaf) = self.leaves.get(self.leaf).cloned() else {
                    return;
                };
                if leaf.open && self.has_children(&leaf) {
                    self.toggle_leaf(self.leaf, Some(false));
                } else if let Some(parent) = (0..self.leaf)
                    .rev()
                    .find(|&i| self.leaves[i].depth < leaf.depth)
                {
                    self.leaf = parent;
                }
            }
            KeyCode::Enter => self.search_leaf(self.leaf, key.modifiers),
            KeyCode::Char('/') => self.filtering = true,
            KeyCode::Char(' ') | KeyCode::Delete => {
                let y = self.areas.sidebar.y + (self.leaf - self.leaf_first.min(self.leaf)) as u16;
                self.leaf_menu(self.leaf, Position::new(self.areas.sidebar.x + 4, y + 1));
            }
            KeyCode::Tab | KeyCode::Esc => self.pane = Pane::Table,
            KeyCode::BackTab => self.pane = Pane::Editor,
            _ => {}
        }
    }

    fn answer(&mut self, reply: Reply) -> bool {
        match reply {
            Reply::Stay => {}
            Reply::Close => self.popup = None,
            Reply::Picked(id) => {
                self.popup = None;
                if id == "close" {
                    return true;
                }
                let result = self.run(&id);
                self.attempt(result);
            }
            Reply::Sent(id, values) => {
                self.popup = None;
                let result = self.submit(&id, &values);
                self.attempt(result);
            }
        }
        false
    }

    pub fn paste(&mut self, text: &str) {
        if let Some(popup) = self.popup.as_mut() {
            popup.paste(text);
        } else if self.pane == Pane::Editor {
            if let Some(editor) = self.editor.as_mut() {
                editor.paste(text);
            }
        } else if self.filtering {
            input_insert_text(&mut self.filter, text.trim());
            self.build_leaves();
        } else {
            self.pane = Pane::Query;
            if std::mem::take(&mut self.replace) {
                self.query = Input::default();
            }
            input_insert_text(&mut self.query, text.trim());
            self.typed = Some(Instant::now());
        }
    }

    /// True when the window must close.
    pub fn mouse(&mut self, event: MouseEvent, twice: bool) -> bool {
        if let Some(popup) = self.popup.as_mut() {
            let at = Position::new(event.column, event.row);
            let click = matches!(event.kind, MouseEventKind::Down(_));
            // Another menu of the bar.
            let bar = self.menu_bar.iter().find(|(area, _)| area.contains(at));
            if let (true, Some(&(_, index))) = (click, bar) {
                self.open_menu(index);
                return false;
            }
            let reply = popup.mouse(event);
            return self.answer(reply);
        }
        self.point(event, twice);
        false
    }

    fn point(&mut self, event: MouseEvent, twice: bool) {
        let at = Position::new(event.column, event.row);
        let on_editor = self.show_editor && self.areas.editor.contains(at);
        if let Some(editor) = self.editor.as_mut() {
            if on_editor || editor.busy() {
                if matches!(event.kind, MouseEventKind::Down(_)) {
                    self.pane = Pane::Editor;
                }
                if twice && !editor.busy() {
                    editor.select_word();
                } else {
                    editor.mouse(event);
                }
                return;
            }
        }
        let down = matches!(event.kind, MouseEventKind::Down(_));
        let right = event.kind == MouseEventKind::Down(MouseButton::Right);
        if let Some(&(_, index)) = self.menu_bar.iter().find(|(area, _)| area.contains(at)) {
            if down {
                self.open_menu(index);
            }
        } else if self.areas.query.contains(at) {
            if down {
                self.replace = self.pane != Pane::Query;
                self.pane = Pane::Query;
            }
        } else if self.show_sidebar && self.areas.filter.contains(at) {
            if down {
                self.pane = Pane::Sidebar;
                self.filtering = true;
            }
        } else if self.show_sidebar && self.areas.sidebar.contains(at) {
            match event.kind {
                MouseEventKind::ScrollDown => {
                    let last = self.leaves.len().saturating_sub(1);
                    self.leaf_first = (self.leaf_first + 3).min(last);
                    self.leaf = self.leaf.max(self.leaf_first);
                }
                MouseEventKind::ScrollUp => {
                    self.leaf_first = self.leaf_first.saturating_sub(3);
                    let last = self.leaf_first + self.areas.sidebar.height as usize - 1;
                    self.leaf = self.leaf.min(last);
                }
                MouseEventKind::Down(_) => {
                    self.pane = Pane::Sidebar;
                    self.filtering = false;
                    let index = self.leaf_first + (at.y - self.areas.sidebar.y) as usize;
                    let Some(leaf) = self.leaves.get(index) else {
                        return;
                    };
                    let arrow = self.areas.sidebar.x + 2 * leaf.depth as u16 + 1;
                    if right {
                        self.leaf_menu(index, at);
                    } else if at.x <= arrow && self.has_children(leaf) {
                        self.leaf = index;
                        self.toggle_leaf(index, None);
                    } else {
                        self.search_leaf(index, event.modifiers);
                    }
                }
                _ => {}
            }
        } else if self.areas.table.contains(at) {
            let header = self.headers.iter().find(|(area, _)| area.contains(at));
            match event.kind {
                MouseEventKind::ScrollDown => {
                    let page = self.areas.table.height.saturating_sub(1) as usize;
                    self.first = (self.first + 3).min(self.ids.len().saturating_sub(page));
                }
                MouseEventKind::ScrollUp => self.first = self.first.saturating_sub(3),
                MouseEventKind::Down(_) if at.y == self.areas.table.y => {
                    if right {
                        self.columns_menu("");
                    } else if let Some((_, key)) = header {
                        let result = self.run(&format!("sort:{key}"));
                        self.attempt(result);
                    }
                }
                MouseEventKind::Down(_) => {
                    self.pane = Pane::Table;
                    let index = self.first + (at.y - self.areas.table.y - 1) as usize;
                    let Some(&id) = self.ids.get(index) else {
                        return;
                    };
                    if right {
                        if !self.selected.contains(&id) {
                            self.go(index, false);
                        }
                        self.table_menu(at);
                    } else if event.modifiers.contains(KeyModifiers::CONTROL) {
                        self.cursor = index;
                        self.anchor = index;
                        if !self.selected.remove(&id) {
                            self.selected.insert(id);
                        }
                        self.moved = Some(Instant::now());
                    } else {
                        self.go(index, event.modifiers.contains(KeyModifiers::SHIFT));
                        if twice {
                            self.show_editor = true;
                            self.pane = Pane::Editor;
                        }
                    }
                }
                MouseEventKind::Drag(MouseButton::Left) if at.y > self.areas.table.y => {
                    self.go(self.first + (at.y - self.areas.table.y - 1) as usize, true);
                }
                _ => {}
            }
        } else if self.areas.preview.contains(at) {
            if let Some(preview) = self.preview.as_mut() {
                match event.kind {
                    MouseEventKind::Down(_) => preview.answer = !preview.answer,
                    MouseEventKind::ScrollDown => preview.state.scroll += 3,
                    MouseEventKind::ScrollUp => {
                        preview.state.scroll = preview.state.scroll.saturating_sub(3);
                    }
                    _ => {}
                }
            }
        }
    }

    /// Right click on a row: cards and notes commands together.
    fn table_menu(&mut self, at: Position) {
        let mut entries = Vec::new();
        for menu in ["Carte", "Note"] {
            entries.push(Entry::new(menu, "", ""));
            entries.extend(
                COMMANDS
                    .iter()
                    .filter(|c| c.0 == menu && !c.3.is_empty())
                    .map(|c| Entry::new(c.1, c.2, c.3)),
            );
        }
        self.popup = Some(Popup::Menu(
            Menu::new(&self.count(), entries).at(at.x, at.y),
        ));
    }

    // ---------------------------------------------------------------- drawing

    fn is_beside(&self) -> bool {
        self.beside
            .unwrap_or(self.areas.table.width.max(self.areas.editor.width) > 230)
    }

    pub fn draw(&mut self, frame: &mut Frame, area: Rect, media: &mut MediaSession) {
        if area.width < 40 || area.height < 12 {
            frame.render_widget(Line::raw("Finestra troppo piccola"), area);
            return;
        }
        self.draw_menu_bar(frame, Rect { height: 1, ..area });
        let mut body = Rect::new(area.x, area.y + 1, area.width, area.height - 2);
        if self.show_sidebar {
            let width = (area.width / 4).clamp(24, 38);
            self.draw_sidebar(frame, Rect { width, ..body });
            for y in body.y..body.bottom() {
                frame.render_widget(
                    Line::styled("│", fg(LINE)),
                    Rect::new(body.x + width, y, 1, 1),
                );
            }
            body.x += width + 1;
            body.width -= width + 1;
        }
        self.draw_query(frame, Rect::new(body.x + 1, body.y, body.width - 1, 1));
        let body = Rect::new(body.x, body.y + 1, body.width, body.height - 1);
        let lower = self.show_editor || self.preview_on;
        let (table, note) = if !lower {
            (body, Rect::ZERO)
        } else if self.is_beside() {
            let width = body.width / 2;
            (
                Rect { width, ..body },
                Rect::new(
                    body.x + width + 1,
                    body.y,
                    body.width - width - 1,
                    body.height,
                ),
            )
        } else {
            let height = (body.height * 2 / 5).max(5);
            let line = Rect::new(body.x, body.y + height, body.width, 1);
            frame.render_widget(
                Line::styled("─".repeat(body.width as usize), fg(LINE)),
                line,
            );
            (
                Rect { height, ..body },
                Rect::new(
                    body.x,
                    body.y + height + 1,
                    body.width,
                    body.height - height - 1,
                ),
            )
        };
        self.draw_table(frame, table);
        let (editor, preview) = match (self.show_editor, self.preview_on) {
            (true, true) => {
                let width = note.width / 2;
                (
                    Rect { width, ..note },
                    Rect::new(note.x + width, note.y, note.width - width, note.height),
                )
            }
            (true, false) => (note, Rect::ZERO),
            (false, true) => (Rect::ZERO, note),
            _ => (Rect::ZERO, Rect::ZERO),
        };
        self.areas.editor = editor;
        self.areas.preview = preview;
        if let Some(preview_state) = self.preview.as_mut().filter(|_| preview.width > 0) {
            if self.media_ready {
                preview_state.media.init_like(media);
            }
            preview_state.media.begin_frame();
            preview_state.media.prepare_face(
                (self.shown, false),
                &face::sources(&preview_state.face),
                "",
            );
            face::draw(
                frame,
                preview,
                &preview_state.face,
                preview_state.answer,
                &mut preview_state.state,
                &mut preview_state.media,
            );
        }
        if self.show_editor {
            if let Some(editor_state) = self.editor.as_mut() {
                let active = self.pane == Pane::Editor && self.popup.is_none();
                editor_state.draw(frame, editor, media, active);
            } else {
                frame.render_widget(
                    Line::styled(" Nessuna nota", fg(FAINT)),
                    Rect {
                        height: 1,
                        ..editor
                    }
                    .intersection(editor),
                );
            }
        }
        self.draw_status(frame, Rect::new(area.x, area.bottom() - 1, area.width, 1));
        if let Some(popup) = self.popup.as_mut() {
            popup.draw(frame, area);
        }
    }

    fn draw_menu_bar(&mut self, frame: &mut Frame, area: Rect) {
        self.menu_bar.clear();
        let mut x = area.x;
        let mut spans = Vec::new();
        for (index, name) in MENUS.iter().enumerate() {
            let width = name.chars().count() as u16 + 2;
            self.menu_bar.push((Rect::new(x, area.y, width, 1), index));
            spans.push(Span::styled(format!(" {name} "), fg(ITALIC)));
            x += width;
        }
        spans.push(Span::styled("  F10", fg(FAINT)));
        frame.render_widget(Line::from(spans), area);
    }

    fn draw_query(&mut self, frame: &mut Frame, area: Rect) {
        self.areas.query = area;
        let focused = self.pane == Pane::Query && self.popup.is_none();
        let room = area.width.saturating_sub(3) as usize;
        let scroll = self.query.visual_scroll(room.max(1));
        let shown: String = self.query.value().chars().skip(scroll).take(room).collect();
        let text = if shown.is_empty() && !focused {
            Span::styled("cerca (sintassi di Anki) · F1", fg(FAINT))
        } else {
            let style = if focused && self.replace {
                Style::default().bg(SELECTED)
            } else {
                Style::default()
            };
            Span::styled(shown, style)
        };
        let mark = if focused { PINK } else { FAINT };
        frame.render_widget(Line::from(vec![Span::styled("› ", fg(mark)), text]), area);
        if focused {
            let x = area.x as usize + 2 + self.query.visual_cursor() - scroll;
            frame.set_cursor_position((x as u16, area.y));
        }
    }

    fn draw_sidebar(&mut self, frame: &mut Frame, area: Rect) {
        let filter = Rect { height: 1, ..area };
        let list = Rect::new(area.x, area.y + 1, area.width, area.height - 1);
        self.areas.filter = filter;
        self.areas.sidebar = list;
        let focused = self.pane == Pane::Sidebar && self.popup.is_none();
        let typing = focused && self.filtering;
        let text = if self.filter.value().is_empty() && !typing {
            Span::styled("filtro", fg(FAINT))
        } else {
            Span::raw(self.filter.value())
        };
        let mark = if typing { PINK } else { FAINT };
        frame.render_widget(
            Line::from(vec![Span::styled(" › ", fg(mark)), text]),
            filter,
        );
        if typing {
            let x = filter.x + 3 + self.filter.visual_cursor() as u16;
            frame.set_cursor_position((x.min(filter.right() - 1), filter.y));
        }
        let height = list.height as usize;
        if self.leaf < self.leaf_first {
            self.leaf_first = self.leaf;
        } else if self.leaf >= self.leaf_first + height {
            self.leaf_first = self.leaf + 1 - height;
        }
        let width = area.width as usize;
        let lines: Vec<Line> = self
            .leaves
            .iter()
            .enumerate()
            .skip(self.leaf_first)
            .take(height)
            .map(|(i, leaf)| {
                let arrow = match (self.has_children(leaf), leaf.open) {
                    (true, true) => "▾ ",
                    (true, false) => "▸ ",
                    _ => "  ",
                };
                let text = format!("{}{arrow}{}", "  ".repeat(leaf.depth), leaf.node.label);
                let mut style = if leaf.depth == 0 {
                    fg(ITALIC).add_modifier(Modifier::BOLD)
                } else {
                    Style::default()
                };
                if leaf.node.kind == "flag" {
                    let flag: usize = leaf.node.id.parse().unwrap_or(0);
                    style = fg(FLAG_COLORS[flag.min(7)]);
                }
                if i == self.leaf {
                    style = if focused && !self.filtering {
                        style.bg(SELECTED).fg(PINK)
                    } else {
                        style.fg(PINK)
                    };
                }
                Line::styled(fit(&text, width), style)
            })
            .collect();
        frame.render_widget(Paragraph::new(lines), list);
    }

    fn draw_table(&mut self, frame: &mut Frame, area: Rect) {
        self.areas.table = area;
        let height = area.height.saturating_sub(1) as usize;
        // Keep the current row on screen, but let the wheel go elsewhere.
        if self.moved.is_some() {
            if self.cursor < self.first {
                self.first = self.cursor;
            } else if height > 0 && self.cursor >= self.first + height {
                self.first = self.cursor + 1 - height;
            }
        }
        self.first = self.first.min(self.ids.len().saturating_sub(1));
        self.ensure_rows(self.first, height);

        // Long columns share what the short ones leave.
        let weight = |key: &str| match key {
            "noteFld" => 40,
            "question" | "answer" => 30,
            "deck" | "noteTags" => 16,
            "note" => 12,
            "template" | "noteCrt" | "noteMod" | "cardMod" => 10,
            _ => 8,
        };
        let total: usize = self.table.active.iter().map(|k| weight(k)).sum();
        let room = (area.width as usize).saturating_sub(1 + self.table.active.len());
        let widths: Vec<usize> = self
            .table
            .active
            .iter()
            .map(|k| (room * weight(k) / total.max(1)).max(4))
            .collect();
        self.headers.clear();
        let mut x = area.x + 1;
        let mut header = vec![Span::raw(" ")];
        for (key, &width) in self.table.active.iter().zip(&widths) {
            let label = self
                .table
                .columns
                .iter()
                .find(|c| c.key == *key)
                .map_or(key.as_str(), |c| c.label.as_str());
            let sorted = self.table.sort == *key;
            let mark = match (sorted, self.table.reverse) {
                (true, true) => "▼ ",
                (true, false) => "▲ ",
                _ => "",
            };
            let color = if sorted { PINK } else { ITALIC };
            header.push(Span::styled(
                fit(&format!("{mark}{label}"), width),
                fg(color),
            ));
            header.push(Span::raw(" "));
            self.headers
                .push((Rect::new(x, area.y, width as u16, 1), key.clone()));
            x += width as u16 + 1;
        }
        let focused = self.pane == Pane::Table;
        let mut lines = vec![Line::from(header)];
        for (index, id) in self.ids.iter().enumerate().skip(self.first).take(height) {
            let row = self.rows.get(id);
            let color = row.and_then(|r| row_color(&r.color));
            let selected = self.selected.contains(id);
            let current = index == self.cursor;
            let mut spans = vec![Span::styled(
                if current { "▌" } else { " " },
                fg(if focused { ACCENT } else { LINE }),
            )];
            for (i, &width) in widths.iter().enumerate() {
                let text = row.and_then(|r| r.cells.get(i)).map_or("", String::as_str);
                let style = color.map_or_else(Style::default, fg);
                spans.push(Span::styled(fit(text, width), style));
                spans.push(Span::raw(" "));
            }
            let mut line = Line::from(spans);
            if selected {
                line = line.style(Style::default().bg(SELECTED));
            }
            lines.push(line);
        }
        frame.render_widget(Paragraph::new(lines), area);
    }

    fn draw_status(&self, frame: &mut Frame, area: Rect) {
        let kind = if self.table.notes { "note" } else { "carte" };
        let place = format!("{} {kind} · {} ", self.ids.len(), self.count());
        let room = (area.width as usize).saturating_sub(place.chars().count());
        let left = if self.status.is_empty() {
            let hint = match self.pane {
                Pane::Query => " Invio cerca · ↓ elenco · Tab avanti",
                Pane::Sidebar => " Invio cerca · Ctrl+Invio aggiunge · ←/→ chiudi/apri · Spazio menu · / filtro",
                Pane::Table => " Invio modifica · / cerca · ← barra · Maiusc+↑/↓ seleziona · F10 menu · Esc chiudi",
                Pane::Editor => " Esc torna all'elenco",
            };
            Span::styled(fit(hint, room), fg(FAINT))
        } else {
            Span::styled(fit(&format!(" {}", self.status), room), fg(PINK))
        };
        frame.render_widget(
            Line::from(vec![left, Span::styled(place, fg(ITALIC))]),
            area,
        );
    }
}

fn help() -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for menu in MENUS {
        out.push(menu.to_uppercase());
        for command in COMMANDS.iter().filter(|c| c.0 == menu && !c.2.is_empty()) {
            out.push(format!("  {:<22}{}", command.2, command.1));
        }
        out.push(String::new());
    }
    out.extend(
        [
            "NOTA",
            "  Ctrl+B / I / U        grassetto, corsivo, sottolineato",
            "  Alt+↑ / Alt+↓         apice, pedice",
            "  F7 / F8               ultimo colore, scegli il colore",
            "  Ctrl+R                togli la formattazione",
            "  Alt+C / Alt+S         cloze con numero nuovo, con lo stesso numero",
            "  F3 / F5               allega un file, registra",
            "  Ctrl+T                formule",
            "  Alt+H                 codice HTML",
            "  Alt+P                 anteprima",
            "",
            "RICERCA",
            "  parola parola         entrambe     parola or parola   una delle due",
            "  -parola               senza        \"due parole\"       insieme",
            "  deck:nome             mazzo        tag:nome           etichetta",
            "  is:due is:new is:suspended is:learn is:review is:buried",
            "  flag:1                contrassegno rated:7:1          sbagliate in 7 giorni",
            "  added:7 edited:7      ultimi giorni",
            "  prop:ivl>=21          prop:lapses>3   prop:due=1    prop:reps<10",
            "  Campo:testo           campo preciso    re:espressione  regolare",
        ]
        .map(String::from),
    );
    out
}
