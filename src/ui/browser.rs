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
use super::widgets::{
    language_menu, matches, Entry, Form, Item, Menu, Page, Popup, Reply, PINK, SELECTED,
};
use super::window::{self, Target};
use crate::anki_backend::request;
use crate::lang::{keys, pick, Choice, Text};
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
type Command = (Text, Text, &'static str, &'static str);

const COMMANDS: &[Command] = &[
    (["Modifica", "Edit"], ["Annulla", "Undo"], "Ctrl+Z", "undo"),
    (
        ["Modifica", "Edit"],
        ["Ripeti", "Redo"],
        "Ctrl+Maiusc+Z",
        "redo",
    ),
    (["Modifica", "Edit"], ["", ""], "", ""),
    (
        ["Modifica", "Edit"],
        ["Seleziona tutto", "Select all"],
        "Ctrl+Alt+A",
        "select_all",
    ),
    (
        ["Modifica", "Edit"],
        ["Seleziona le note", "Select notes"],
        "",
        "select_notes",
    ),
    (
        ["Modifica", "Edit"],
        ["Inverti la selezione", "Invert selection"],
        "Ctrl+Alt+S",
        "invert",
    ),
    (["Modifica", "Edit"], ["", ""], "", ""),
    (
        ["Modifica", "Edit"],
        ["Crea un mazzo filtrato…", "Create filtered deck…"],
        "Ctrl+G",
        "filtered",
    ),
    (
        ["Modifica", "Edit"],
        ["Salva questa ricerca…", "Save this search…"],
        "",
        "save_search",
    ),
    (["Modifica", "Edit"], ["", ""], "", ""),
    (["Modifica", "Edit"], ["Chiudi", "Close"], "Ctrl+W", "close"),
    (
        ["Note", "Notes"],
        ["Aggiungi note…", "Add notes…"],
        "Ctrl+E",
        "add",
    ),
    (
        ["Note", "Notes"],
        ["Crea una copia", "Create copy"],
        "Ctrl+Alt+E",
        "copy",
    ),
    (
        ["Note", "Notes"],
        ["Duplica subito", "Duplicate at once"],
        "Alt+D",
        "duplicate",
    ),
    (
        ["Note", "Notes"],
        ["Esporta note…", "Export notes…"],
        "Ctrl+Maiusc+E",
        "export",
    ),
    (["Note", "Notes"], ["", ""], "", ""),
    (
        ["Note", "Notes"],
        ["Aggiungi etichette…", "Add tags…"],
        "Ctrl+Maiusc+A",
        "add_tags",
    ),
    (
        ["Note", "Notes"],
        ["Togli etichette…", "Remove tags…"],
        "Ctrl+Alt+Maiusc+A",
        "remove_tags",
    ),
    (
        ["Note", "Notes"],
        ["Togli le etichette inutilizzate", "Clear unused tags"],
        "",
        "clear_tags",
    ),
    (
        ["Note", "Notes"],
        ["Segna / togli il segno", "Toggle mark"],
        "Ctrl+K",
        "mark",
    ),
    (["Note", "Notes"], ["", ""], "", ""),
    (
        ["Note", "Notes"],
        ["Cambia tipo di nota…", "Change note type…"],
        "Ctrl+Maiusc+M",
        "notetype",
    ),
    (
        ["Note", "Notes"],
        ["Trova doppioni…", "Find duplicates…"],
        "",
        "duplicates",
    ),
    (
        ["Note", "Notes"],
        ["Trova e sostituisci…", "Find and replace…"],
        "Ctrl+Alt+F",
        "replace",
    ),
    (
        ["Note", "Notes"],
        ["Gestisci tipi di nota…", "Manage note types…"],
        "",
        "notetypes",
    ),
    (["Note", "Notes"], ["", ""], "", ""),
    (
        ["Note", "Notes"],
        ["Elimina", "Delete"],
        "Ctrl+Canc",
        "delete",
    ),
    (
        ["Carte", "Cards"],
        ["Cambia mazzo…", "Change deck…"],
        "Ctrl+D",
        "deck",
    ),
    (["Carte", "Cards"], ["", ""], "", ""),
    (
        ["Carte", "Cards"],
        ["Imposta scadenza…", "Set due date…"],
        "Ctrl+Maiusc+D",
        "due",
    ),
    (
        ["Carte", "Cards"],
        ["Valuta ora…", "Grade now…"],
        "Ctrl+Maiusc+G",
        "grade",
    ),
    (
        ["Carte", "Cards"],
        ["Riporta a nuove…", "Reset to new…"],
        "Ctrl+Alt+N",
        "forget",
    ),
    (
        ["Carte", "Cards"],
        ["Riposiziona le nuove…", "Reposition new cards…"],
        "Ctrl+Maiusc+S",
        "reposition",
    ),
    (["Carte", "Cards"], ["", ""], "", ""),
    (
        ["Carte", "Cards"],
        ["Sospendi / riattiva", "Toggle suspend"],
        "Ctrl+J",
        "suspend",
    ),
    (
        ["Carte", "Cards"],
        ["Seppellisci / dissotterra", "Toggle bury"],
        "Ctrl+Maiusc+J",
        "bury",
    ),
    (["Carte", "Cards"], ["", ""], "", ""),
    (
        ["Carte", "Cards"],
        ["Flag rossa", "Red flag"],
        "Ctrl+1",
        "flag:1",
    ),
    (
        ["Carte", "Cards"],
        ["Flag arancione", "Orange flag"],
        "Ctrl+2",
        "flag:2",
    ),
    (
        ["Carte", "Cards"],
        ["Flag verde", "Green flag"],
        "Ctrl+3",
        "flag:3",
    ),
    (
        ["Carte", "Cards"],
        ["Flag blu", "Blue flag"],
        "Ctrl+4",
        "flag:4",
    ),
    (
        ["Carte", "Cards"],
        ["Flag rosa", "Pink flag"],
        "Ctrl+5",
        "flag:5",
    ),
    (
        ["Carte", "Cards"],
        ["Flag turchese", "Turquoise flag"],
        "Ctrl+6",
        "flag:6",
    ),
    (
        ["Carte", "Cards"],
        ["Flag viola", "Purple flag"],
        "Ctrl+7",
        "flag:7",
    ),
    (["Carte", "Cards"], ["", ""], "", ""),
    (
        ["Carte", "Cards"],
        ["Informazioni…", "Info…"],
        "Ctrl+Maiusc+I",
        "info",
    ),
    (["Vai", "Go"], ["Trova", "Find"], "Ctrl+F", "find"),
    (
        ["Vai", "Go"],
        ["Filtro della barra laterale", "Sidebar filter"],
        "Ctrl+Maiusc+F",
        "filter",
    ),
    (["Vai", "Go"], ["Nota", "Note"], "Ctrl+Maiusc+N", "note"),
    (
        ["Vai", "Go"],
        ["Elenco delle carte", "Card list"],
        "Ctrl+Maiusc+L",
        "list",
    ),
    (
        ["Vai", "Go"],
        ["Barra laterale", "Sidebar"],
        "Ctrl+Maiusc+R",
        "sidebar",
    ),
    (["Vai", "Go"], ["", ""], "", ""),
    (
        ["Vai", "Go"],
        ["Prima carta", "First card"],
        "Home",
        "first",
    ),
    (
        ["Vai", "Go"],
        ["Carta precedente", "Previous card"],
        "Ctrl+P",
        "previous",
    ),
    (
        ["Vai", "Go"],
        ["Carta successiva", "Next card"],
        "Ctrl+N",
        "next",
    ),
    (["Vai", "Go"], ["Ultima carta", "Last card"], "Fine", "last"),
    (
        ["Vista", "View"],
        ["Mostra carte / note", "Toggle cards / notes"],
        "Ctrl+Alt+T",
        "mode",
    ),
    (["Vista", "View"], ["Colonne…", "Columns…"], "", "columns"),
    (
        ["Vista", "View"],
        ["Anteprima", "Preview"],
        "Alt+P",
        "preview",
    ),
    (["Vista", "View"], ["", ""], "", ""),
    (
        ["Vista", "View"],
        [
            "Mostra o nascondi la barra laterale",
            "Show or hide the sidebar",
        ],
        "Alt+B",
        "show_sidebar",
    ),
    (
        ["Vista", "View"],
        ["Mostra o nascondi l'editor", "Show or hide the editor"],
        "Alt+E",
        "show_editor",
    ),
    (
        ["Vista", "View"],
        ["Editor sotto / a fianco", "Editor below / beside"],
        "Alt+L",
        "layout",
    ),
    (
        ["FSRS", "FSRS"],
        ["Giorni leggeri della settimana…", "Easy days of the week…"],
        "",
        "fsrs_week",
    ),
    (
        ["FSRS", "FSRS"],
        [
            "Giorni leggeri in date precise…",
            "Easy days on specific dates…",
        ],
        "",
        "fsrs:dates",
    ),
    (
        ["FSRS", "FSRS"],
        ["Applica ora i giorni leggeri", "Apply easy days now"],
        "",
        "fsrs:easy",
    ),
    (["FSRS", "FSRS"], ["", ""], "", ""),
    (
        ["FSRS", "FSRS"],
        ["Ripianifica le carte recenti…", "Reschedule recent cards…"],
        "",
        "fsrs:recent",
    ),
    (
        ["FSRS", "FSRS"],
        ["Ripianifica tutto…", "Reschedule everything…"],
        "",
        "fsrs:reschedule",
    ),
    (
        ["FSRS", "FSRS"],
        ["Ripianifica le selezionate", "Reschedule selected cards"],
        "",
        "fsrs:selected",
    ),
    (["FSRS", "FSRS"], ["", ""], "", ""),
    (
        ["FSRS", "FSRS"],
        ["Programma una pausa…", "Schedule a break…"],
        "",
        "fsrs:break",
    ),
    (
        ["FSRS", "FSRS"],
        ["Rimanda…", "Postpone…"],
        "",
        "fsrs:postpone",
    ),
    (
        ["FSRS", "FSRS"],
        ["Anticipa…", "Advance…"],
        "",
        "fsrs:advance",
    ),
    (
        ["FSRS", "FSRS"],
        ["Limita i ripassi al giorno…", "Limit reviews per day…"],
        "",
        "fsrs:flatten",
    ),
    (
        ["FSRS", "FSRS"],
        ["Distanzia le carte sorelle…", "Spread sibling cards…"],
        "",
        "fsrs:disperse",
    ),
    (
        ["Aiuto", "Help"],
        ["Tasti e ricerca", "Keys and search"],
        "F1",
        "help",
    ),
    (
        ["Aiuto", "Help"],
        ["Lingua · Language…", "Language · Lingua…"],
        "",
        "settings",
    ),
];

const MENUS: [Text; 7] = [
    ["Modifica", "Edit"],
    ["Note", "Notes"],
    ["Carte", "Cards"],
    ["Vai", "Go"],
    ["Vista", "View"],
    ["FSRS", "FSRS"],
    ["Aiuto", "Help"],
];

const WEEK: [Text; 7] = [
    ["Lunedì", "Monday"],
    ["Martedì", "Tuesday"],
    ["Mercoledì", "Wednesday"],
    ["Giovedì", "Thursday"],
    ["Venerdì", "Friday"],
    ["Sabato", "Saturday"],
    ["Domenica", "Sunday"],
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
            open: open_at_first(),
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
        trf!(
            "Anki · Cerca · {}",
            "Anki · Browse · {}",
            self.query.value()
        )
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
                self.status = trf!("Ricerca: {text}", "Search: {text}");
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

    /// The language changed: everything that came already written is asked again.
    pub fn translate(&mut self) {
        self.popup = None;
        self.status.clear();
        self.open = open_at_first();
        if let Ok(table) = request("browser_state", json!({})) {
            self.table = table;
        }
        self.rows.clear();
        self.refresh();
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
                self.status = trf!("Nota non salvata: {error:#}", "Note not saved: {error:#}");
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
            entries.push(Entry::new(
                tr!("Cerca", "Search"),
                tr!("Invio", "Enter"),
                "leaf_search",
            ));
            entries.push(Entry::new(
                tr!("Aggiungi alla ricerca (e)", "Add to search (and)"),
                tr!("Ctrl+clic", "Ctrl+click"),
                "leaf_and",
            ));
            entries.push(Entry::new(
                tr!("Aggiungi alla ricerca (o)", "Add to search (or)"),
                tr!("Maiusc+clic", "Shift+click"),
                "leaf_or",
            ));
        }
        match leaf.node.kind.as_str() {
            "deck" => entries.push(Entry::new(
                tr!("Rinomina il mazzo…", "Rename deck…"),
                "",
                "leaf_rename_deck",
            )),
            "tag" => {
                entries.push(Entry::new(
                    tr!("Rinomina l'etichetta…", "Rename tag…"),
                    "",
                    "leaf_rename_tag",
                ));
                entries.push(Entry::new(
                    tr!("Elimina l'etichetta…", "Delete tag…"),
                    "",
                    "leaf_delete_tag",
                ));
            }
            "saved" => entries.push(Entry::new(
                tr!("Elimina la ricerca", "Delete search"),
                "",
                "leaf_delete_search",
            )),
            "saved_root" => entries.push(Entry::new(
                tr!("Salva la ricerca attuale…", "Save current search…"),
                "",
                "save_search",
            )),
            "tag_root" => {
                entries.push(Entry::new(
                    tr!("Togli le etichette inutilizzate", "Clear unused tags"),
                    "",
                    "clear_tags",
                ));
            }
            "notetype" => {
                entries.push(Entry::new(
                    tr!("Modelli delle carte…", "Card templates…"),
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
        let name = pick(MENUS[index]);
        let entries = COMMANDS
            .iter()
            .filter(|c| c.0 == MENUS[index])
            .map(|c| Entry::new(pick(c.1), keys(c.2), c.3))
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
        self.status = trf!("{status} · Ctrl+Z annulla", "{status} · Ctrl+Z undoes");
        Ok(())
    }

    fn fsrs_form(&mut self, tool: &str) -> Result<()> {
        let info: Fsrs = request("fsrs_info", json!({}))?;
        let all = tr!("(tutti i mazzi)", "(all decks)");
        let mut decks = vec![all.to_string()];
        decks.extend(self.names("decks"));
        let deck = Item::choice(tr!("Mazzo", "Deck"), all, decks);
        let id = format!("fsrs:{tool}");
        let undo = tr!("Ctrl+Z annulla.", "Ctrl+Z undoes.");
        match tool {
            "easy" | "selected" => self.fsrs_tool(tool, &[])?,
            "dates" => self.form(
                tr!("Giorni leggeri in date precise", "Easy days on specific dates"),
                &id,
                vec![Item::text(tr!("Date", "Dates"), &info.dates.join(" "))],
                &trf!("Come 2027-01-15, separate da spazi. Le carte di quei giorni si spostano subito ai giorni vicini. {undo}", "Like 2027-01-15, separated by spaces. The cards of those days move to nearby days at once. {undo}"),
            ),
            "recent" => self.form(
                tr!("Ripianifica le carte recenti", "Reschedule recent cards"),
                &id,
                vec![deck],
                &trf!("Le carte ripassate negli ultimi {} giorni. {undo}", "The cards reviewed in the last {} days. {undo}", info.recent),
            ),
            "reschedule" => self.form(
                tr!("Ripianifica tutto", "Reschedule everything"),
                &id,
                vec![deck],
                &trf!("Ricalcola la scadenza di tutte le carte: oggi possono diventarne molte. {undo}", "Recalculates when every card is due: many may become due today. {undo}"),
            ),
            "break" => self.form(
                tr!("Programma una pausa", "Schedule a break"),
                &id,
                vec![
                    Item::text(tr!("Giorni di pausa", "Days of break"), "3"),
                    Item::text(tr!("Recupera in giorni", "Catch up in days"), "7"),
                    deck,
                ],
                &trf!("Sposta dopo la pausa anche le arretrate e quelle di oggi. {undo}", "Overdue cards and those of today also move after the break. {undo}"),
            ),
            "postpone" | "advance" => {
                let (title, safe) = if tool == "postpone" {
                    (tr!("Rimanda", "Postpone"), info.postpone)
                } else {
                    (tr!("Anticipa", "Advance"), info.advance)
                };
                self.form(
                    title,
                    &id,
                    vec![Item::text(tr!("Quante carte", "How many cards"), &safe.clamp(1, 10).to_string()), deck],
                    &trf!("Su tutti i mazzi, fino a {safe} carte senza rischi per la memoria. {undo}", "On all decks, up to {safe} cards without harm to your memory. {undo}"),
                );
            }
            "flatten" => self.form(
                tr!("Limita i ripassi al giorno", "Limit reviews per day"),
                &id,
                vec![Item::text(tr!("Ripassi al giorno", "Reviews per day"), "100"), deck],
                &trf!("Sposta avanti quelli in più. Può abbassare di molto la ritenzione. {undo}", "Moves the extra ones forward. It can lower retention a lot. {undo}"),
            ),
            "disperse" => self.form(
                tr!("Distanzia le carte sorelle", "Spread sibling cards"),
                &id,
                vec![deck],
                &trf!("Allontana tra loro le carte della stessa nota. {undo}", "Moves the cards of the same note away from each other. {undo}"),
            ),
            "week" => {
                let entries = info
                    .presets
                    .iter()
                    .map(|p| {
                        let light: Vec<String> = WEEK
                            .iter()
                            .zip(&p.days)
                            .filter(|(_, load)| *load != tr!("Normale", "Normal"))
                            .map(|(day, load)| {
                                let day: String = pick(*day).chars().take(3).collect();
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
        let loads = [
            tr!("Normale", "Normal"),
            tr!("Ridotto", "Reduced"),
            tr!("Minimo", "Minimum"),
        ]
        .map(String::from)
        .to_vec();
        let items = WEEK
            .iter()
            .zip(&found.days)
            .map(|(day, load)| Item::choice(pick(*day), load, loads.clone()))
            .collect();
        let note = if info.balancer {
            tr!("Vale dai prossimi ripassi. Per spostare anche le carte già programmate: Applica ora i giorni leggeri.", "Counts from the next reviews. To move the cards already scheduled too: Apply easy days now.")
        } else {
            tr!("Il bilanciamento del carico è spento in Anki: finché lo è, questi giorni non contano.", "The load balancer is off in Anki: until it is on, these days have no effect.")
        };
        self.form(
            &trf!("Giorni leggeri · {}", "Easy days · {}", found.name),
            &format!("fsrs_week:{preset}"),
            items,
            note,
        );
        Ok(())
    }

    fn count(&self) -> String {
        match self.selected.len() {
            1 => tr!("1 selezionata", "1 selected").into(),
            n => trf!("{n} selezionate", "{n} selected"),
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
                tr!("Elimina le note", "Delete notes"),
                "delete",
                Vec::new(),
                &trf!("{count}: le note e tutte le loro carte. Ctrl+Z annulla.", "{count}: the notes and all their cards. Ctrl+Z undoes."),
            ),
            "add_tags" => {
                let tags = self.names("tags");
                self.form(tr!("Aggiungi etichette", "Add tags"), "add_tags", vec![Item::tags(tr!("Etichette", "Tags"), tags)], &count);
            }
            "remove_tags" => {
                let tags = self.names("tags");
                self.form(tr!("Togli etichette", "Remove tags"), "remove_tags", vec![Item::tags(tr!("Etichette", "Tags"), tags)], &count);
            }
            "deck" => {
                let decks = self.names("decks");
                let deck = self
                    .editor
                    .as_ref()
                    .map_or(String::new(), |e| e.note.deck.clone());
                self.form(tr!("Cambia mazzo", "Change deck"), "deck", vec![Item::choice(tr!("Mazzo", "Deck"), &deck, decks)], &count);
            }
            "due" => self.form(
                tr!("Imposta scadenza", "Set due date"),
                "due",
                vec![Item::text(tr!("Giorni", "Days"), "")],
                &trf!("{count}\n0 = oggi · 1 = domani · 3-7 = a caso tra 3 e 7 · 7! = cambia anche l'intervallo", "{count}\n0 = today · 1 = tomorrow · 3-7 = random between 3 and 7 · 7! = also changes the interval"
                ),
            ),
            "forget" => self.form(
                tr!("Riporta a nuove", "Reset to new"),
                "forget",
                vec![
                    Item::check(tr!("Rimetti nella posizione originale", "Restore original position"), true),
                    Item::check(tr!("Azzera ripassi ed errori", "Reset review and lapse counts"), false),
                ],
                &count,
            ),
            "reposition" => self.form(
                tr!("Riposiziona le carte nuove", "Reposition new cards"),
                "reposition",
                vec![
                    Item::text(tr!("Posizione iniziale", "Start position"), "0"),
                    Item::text(tr!("Passo", "Step"), "1"),
                    Item::check(tr!("Ordine casuale", "Randomize order"), false),
                    Item::check(tr!("Sposta le carte esistenti", "Shift position of existing cards"), false),
                ],
                &count,
            ),
            "grade" => {
                let entries = ["Again", "Hard", "Good", "Easy"]
                    .iter()
                    .enumerate()
                    .map(|(i, n)| Entry::new(*n, "", format!("give:{}", i + 1)))
                    .collect();
                self.popup = Some(Popup::Menu(Menu::new(tr!("Valuta ora", "Grade now"), entries)));
            }
            "notetype" => {
                let types = self.names("notetypes");
                let current = self
                    .editor
                    .as_ref()
                    .map_or(String::new(), |e| e.note.notetype.clone());
                self.form(
                    tr!("Cambia tipo di nota", "Change note type"),
                    "notetype",
                    vec![Item::choice(tr!("Nuovo tipo", "New type"), &current, types)],
                    &trf!("{count}. I campi passano a quelli con lo stesso nome, poi in ordine.\nLa prossima sincronizzazione sarà completa.", "{count}. Fields go to those with the same name, then in order.\nThe next sync will be a full one."),
                );
            }
            "notetypes" => {
                let entries = self
                    .tree
                    .iter()
                    .find(|n| n.kind == "types_root")
                    .into_iter()
                    .flat_map(|n| &n.children)
                    .map(|n| Entry::new(n.label.clone(), tr!("modelli", "templates"), format!("cards:{}", n.id)))
                    .collect();
                self.popup = Some(Popup::Menu(Menu::new(tr!("Tipi di nota", "Note types"), entries).filtered()));
            }
            "replace" => {
                let mut fields = vec![tr!("(tutti i campi)", "(all fields)").to_string()];
                if let Some(editor) = &self.editor {
                    fields.extend(editor.note.fields.iter().map(|f| f.name.clone()));
                }
                self.form(
                    tr!("Trova e sostituisci", "Find and replace"),
                    "replace",
                    vec![
                        Item::text(tr!("Trova", "Find"), ""),
                        Item::text(tr!("Sostituisci con", "Replace with"), ""),
                        Item::choice(tr!("Campo", "Field"), tr!("(tutti i campi)", "(all fields)"), fields),
                        Item::check(tr!("Espressione regolare", "Regular expression"), false),
                        Item::check(tr!("Maiuscole e minuscole diverse", "Match case"), false),
                        Item::check(tr!("Solo le note selezionate", "Selected notes only"), true),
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
                    tr!("Trova doppioni", "Find duplicates"),
                    "duplicates",
                    vec![Item::choice(tr!("Campo", "Field"), &first, fields), Item::text(tr!("Solo in", "Only in"), "")],
                    tr!("«Solo in» è una ricerca facoltativa, per esempio deck:Storia", "“Only in” is an optional search, for example deck:History"),
                );
            }
            "find_nids" => self.set_query(format!("nid:{value}")),
            "filtered" => {
                let query = self.query.value().to_string();
                self.form(
                    tr!("Mazzo filtrato", "Filtered deck"),
                    "filtered",
                    vec![
                        Item::text(tr!("Nome", "Name"), tr!("Mazzo filtrato", "Filtered deck")),
                        Item::text(tr!("Ricerca", "Search"), &query),
                        Item::text(tr!("Carte al massimo", "Card limit"), "100"),
                        Item::check(tr!("Le risposte cambiano la programmazione", "Answers change the scheduling"), true),
                    ],
                    "",
                );
            }
            "save_search" => {
                let query = self.query.value().to_string();
                self.form(
                    tr!("Salva la ricerca", "Save search"),
                    "save_search",
                    vec![Item::text(tr!("Nome", "Name"), ""), Item::text(tr!("Ricerca", "Search"), &query)],
                    "",
                );
            }
            "export" => {
                let home = dirs::home_dir().unwrap_or_default();
                let path = home.join(trf!("note-{}.apkg", "notes-{}.apkg",
                    chrono::Local::now().format("%Y%m%d-%H%M%S")
                ));
                self.form(
                    tr!("Esporta le note", "Export notes"),
                    "export",
                    vec![
                        Item::text("File", &path.display().to_string()),
                        Item::check(tr!("Con la programmazione", "With scheduling"), false),
                    ],
                    &trf!("{count}\n.apkg con immagini e audio · .txt solo testo", "{count}\n.apkg with pictures and audio · .txt text only"),
                );
            }
            "info" => {
                let args = json!({ "card_id": self.card_id() });
                self.popup = Some(Popup::Page(Page {
                    title: tr!("Informazioni sulla carta", "Card info").into(),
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
                    self.status = tr!("Questa colonna non si può ordinare", "This column cannot be sorted").into();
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
            "settings" => self.popup = Some(Popup::Menu(language_menu())),
            "language" => {
                crate::lang::choose(Choice::parse(value))?;
                self.translate();
            }
            "layout" => self.beside = Some(!self.is_beside()),
            "help" => {
                self.popup = Some(Popup::Page(Page {
                    title: tr!("Tasti e ricerca", "Keys and search").into(),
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
                        let items = vec![Item::text(tr!("Nome completo", "Full name"), &full)];
                        self.form(tr!("Rinomina il mazzo", "Rename deck"), &format!("rename_deck:{id}"), items, "");
                    }
                    "leaf_rename_tag" => {
                        let items = vec![Item::text(tr!("Nome completo", "Full name"), &id)];
                        self.form(tr!("Rinomina l'etichetta", "Rename tag"), &format!("rename_tag:{id}"), items, "");
                    }
                    "leaf_delete_tag" => {
                        let text = trf!("«{id}» verrà tolta da tutte le note. Ctrl+Z annulla.", "“{id}” will be removed from all notes. Ctrl+Z undoes.");
                        self.form(tr!("Elimina l'etichetta", "Delete tag"), &format!("delete_tag:{id}"), vec![], &text);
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
        let menu = Menu::new(tr!("Colonne", "Columns"), entries).select(&format!("column:{at}"));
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
                    self.status = tr!("Nessun doppione", "No duplicates").into();
                    return Ok(());
                }
                let join =
                    |ids: &[i64]| ids.iter().map(i64::to_string).collect::<Vec<_>>().join(",");
                let every: Vec<i64> = groups.iter().flat_map(|g| g.nids.clone()).collect();
                let mut entries = vec![Entry::new(
                    trf!(
                        "Mostrali tutti ({} note)",
                        "Show them all ({} notes)",
                        every.len()
                    ),
                    "",
                    format!("find_nids:{}", join(&every)),
                )];
                entries.extend(groups.iter().map(|g| {
                    let hint = trf!("{} note", "{} notes", g.nids.len());
                    Entry::new(g.text.clone(), hint, format!("find_nids:{}", join(&g.nids)))
                }));
                let title = trf!(
                    "{} gruppi di doppioni",
                    "{} groups of duplicates",
                    groups.len()
                );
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
            self.status = trf!("Errore: {text}", "Error: {text}");
        }
    }

    // ---------------------------------------------------------------- input

    /// True when the window must close.
    pub fn key(&mut self, key: KeyEvent) -> bool {
        if let Some(popup) = self.popup.as_mut() {
            // Left and right go from menu to menu.
            let bar = match popup {
                Popup::Menu(menu) => MENUS.iter().position(|m| pick(*m) == menu.title),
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
        for menu in [["Carte", "Cards"], ["Note", "Notes"]] {
            entries.push(Entry::new(pick(menu), "", ""));
            entries.extend(
                COMMANDS
                    .iter()
                    .filter(|c| c.0 == menu && !c.3.is_empty())
                    .map(|c| Entry::new(pick(c.1), keys(c.2), c.3)),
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
            frame.render_widget(
                Line::raw(tr!("Finestra troppo piccola", "Window too small")),
                area,
            );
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
                false,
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
                    Line::styled(tr!(" Nessuna nota", " No note"), fg(FAINT)),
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
        for (index, name) in MENUS.iter().map(|m| pick(*m)).enumerate() {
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
            Span::styled(
                tr!("cerca (sintassi di Anki) · F1", "search (Anki syntax) · F1"),
                fg(FAINT),
            )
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
            Span::styled(tr!("filtro", "filter"), fg(FAINT))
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
        let kind = if self.table.notes {
            tr!("note", "notes")
        } else {
            tr!("carte", "cards")
        };
        let place = format!("{} {kind} · {} ", self.ids.len(), self.count());
        let room = (area.width as usize).saturating_sub(place.chars().count());
        let left = if self.status.is_empty() {
            let hint = match self.pane {
                Pane::Query => tr!(" Invio cerca · ↓ elenco · Tab avanti", " Enter searches · ↓ list · Tab next"),
                Pane::Sidebar => tr!(" Invio cerca · Ctrl+Invio aggiunge · ←/→ chiudi/apri · Spazio menu · / filtro", " Enter searches · Ctrl+Enter adds · ←/→ close/open · Space menu · / filter"),
                Pane::Table => tr!(" Invio modifica · / cerca · ← barra · Maiusc+↑/↓ seleziona · F10 menu · Esc chiudi", " Enter edits · / search · ← sidebar · Shift+↑/↓ selects · F10 menu · Esc closes"),
                Pane::Editor => tr!(" Esc torna all'elenco", " Esc back to the list"),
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

/// Branches of the sidebar open at the start.
fn open_at_first() -> HashSet<String> {
    [
        tr!("Oggi", "Today"),
        tr!("Stato carta", "Card state"),
        tr!("Mazzi", "Decks"),
        tr!("Ricerche salvate", "Saved searches"),
    ]
    .map(String::from)
    .into()
}

fn help() -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for menu in MENUS {
        out.push(pick(menu).to_uppercase());
        for command in COMMANDS.iter().filter(|c| c.0 == menu && !c.2.is_empty()) {
            out.push(format!("  {:<22}{}", keys(command.2), pick(command.1)));
        }
        out.push(String::new());
    }
    out.extend(
        [
            tr!("NOTA", "NOTE"),
            tr!(
                "  Ctrl+B / I / U        grassetto, corsivo, sottolineato",
                "  Ctrl+B / I / U        bold, italic, underline"
            ),
            tr!(
                "  Alt+↑ / Alt+↓         apice, pedice",
                "  Alt+↑ / Alt+↓         superscript, subscript"
            ),
            tr!(
                "  F7 / F8               ultimo colore, scegli il colore",
                "  F7 / F8               last colour, choose the colour"
            ),
            tr!(
                "  Ctrl+R                togli la formattazione",
                "  Ctrl+R                remove formatting"
            ),
            tr!(
                "  Alt+C / Alt+S         cloze con numero nuovo, con lo stesso numero",
                "  Alt+C / Alt+S         cloze with a new number, with the same number"
            ),
            tr!(
                "  F3 / F5               allega un file, registra",
                "  F3 / F5               attach a file, record"
            ),
            tr!(
                "  Ctrl+T                formule",
                "  Ctrl+T                formulas"
            ),
            tr!(
                "  Alt+H                 codice HTML",
                "  Alt+H                 HTML code"
            ),
            tr!(
                "  Alt+P                 anteprima",
                "  Alt+P                 preview"
            ),
            "",
            tr!("RICERCA", "SEARCH"),
            tr!(
                "  parola parola         entrambe     parola or parola   una delle due",
                "  word word             both         word or word       either one"
            ),
            tr!(
                "  -parola               senza        \"due parole\"       insieme",
                "  -word                 without      \"two words\"        together"
            ),
            tr!(
                "  deck:nome             mazzo        tag:nome           etichetta",
                "  deck:name             deck         tag:name           tag"
            ),
            "  is:due is:new is:suspended is:learn is:review is:buried",
            tr!(
                "  flag:1                contrassegno rated:7:1          sbagliate in 7 giorni",
                "  flag:1                flag         rated:7:1          failed in 7 days"
            ),
            tr!(
                "  added:7 edited:7      ultimi giorni",
                "  added:7 edited:7      last days"
            ),
            "  prop:ivl>=21          prop:lapses>3   prop:due=1    prop:reps<10",
            tr!(
                "  Campo:testo           campo preciso    re:espressione  regolare",
                "  Field:text            one field    re:expression      regular expression"
            ),
        ]
        .map(String::from),
    );
    out
}
