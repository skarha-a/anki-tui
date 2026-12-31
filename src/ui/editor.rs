//! Note editor with the functions of the desktop one, drawn in the terminal. It is used in
//! its own window (edit, add) and inside the browser.

use anyhow::{bail, Context, Result};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::{
    layout::{Position, Rect, Size},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::Clear,
    Frame,
};
use serde::Deserialize;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use tui_input::Input;

use super::clipboard::Clipboard;
use super::common::{input_from_key, input_insert_text};
use super::face::{self, fg, FaceState, ACCENT, FAINT, ITALIC, LINE};
use super::rich::{clean_html, Format, Layout, Move, Rich};
use super::widgets::{
    matches, suggestions, Entry, Form, Item, Menu, Page, Popup, Reply, PINK, SELECTED,
};
use crate::anki_backend::request;
use crate::lang::{pick, Text};
use crate::media_view::MediaSession;
use crate::models::{CardFace, NoteField};

#[derive(Debug, Clone, Default, Deserialize)]
pub struct NoteInfo {
    pub note_id: i64,
    pub card_id: i64,
    pub notetype: String,
    pub notetype_id: i64,
    pub cloze: bool,
    pub deck: String,
    pub deck_id: i64,
    pub fields: Vec<NoteField>,
    pub sticky: Vec<bool>,
    pub tags: String,
}

#[derive(Debug, Clone, Deserialize)]
struct Named {
    id: i64,
    name: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct Names {
    decks: Vec<Named>,
    notetypes: Vec<Named>,
    tags: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct Templates {
    name: String,
    cards: Vec<String>,
    index: usize,
    texts: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Edit,
    Add,
    /// Front, back and style of a card type.
    Templates,
}

struct Field {
    name: String,
    text: Rich,
    /// As it is in the collection.
    saved: String,
    sticky: bool,
    /// Showing the HTML source.
    source: bool,
}

impl Field {
    fn html(&self) -> String {
        self.text.html()
    }
}

/// Button: command, label, what it does.
type Button = (&'static str, Text, Text);

const BUTTONS: [Button; 23] = [
    ("bold", ["B", "B"], ["Grassetto · Ctrl+B", "Bold · Ctrl+B"]),
    (
        "italic",
        ["I", "I"],
        ["Corsivo · Ctrl+I", "Italic · Ctrl+I"],
    ),
    (
        "underline",
        ["U", "U"],
        ["Sottolineato · Ctrl+U", "Underline · Ctrl+U"],
    ),
    ("strike", ["S", "S"], ["Barrato", "Strikethrough"]),
    (
        "super",
        ["x²", "x²"],
        ["Apice · Alt+↑", "Superscript · Alt+↑"],
    ),
    ("sub", ["x₂", "x₂"], ["Pedice · Alt+↓", "Subscript · Alt+↓"]),
    (
        "color",
        ["■", "■"],
        ["Ultimo colore del testo · F7", "Last text colour · F7"],
    ),
    (
        "colors",
        ["▾", "▾"],
        [
            "Scegli il colore del testo · F8",
            "Choose the text colour · F8",
        ],
    ),
    ("highlight", ["▒", "▒"], ["Evidenziatore", "Highlighter"]),
    (
        "clear",
        ["⌫", "⌫"],
        [
            "Togli la formattazione · Ctrl+R",
            "Remove formatting · Ctrl+R",
        ],
    ),
    ("bullets", ["•", "•"], ["Elenco puntato", "Bulleted list"]),
    (
        "numbers",
        ["1.", "1."],
        ["Elenco numerato", "Numbered list"],
    ),
    (
        "align",
        ["≡", "≡"],
        ["Allineamento e rientri", "Alignment and indent"],
    ),
    (
        "cloze",
        ["[…]", "[…]"],
        ["Cloze, numero nuovo · Alt+C", "Cloze, new number · Alt+C"],
    ),
    (
        "cloze_same",
        ["[…]=", "[…]="],
        ["Cloze, stesso numero · Alt+S", "Cloze, same number · Alt+S"],
    ),
    (
        "attach",
        ["file", "file"],
        [
            "Allega immagini o audio · F3",
            "Attach pictures or audio · F3",
        ],
    ),
    (
        "record",
        ["rec", "rec"],
        ["Registra audio · F5", "Record audio · F5"],
    ),
    (
        "math",
        ["∑", "∑"],
        ["Formule MathJax e LaTeX", "MathJax and LaTeX formulas"],
    ),
    (
        "html",
        ["</>", "</>"],
        [
            "Codice HTML del campo · Alt+H",
            "HTML code of the field · Alt+H",
        ],
    ),
    (
        "sticky",
        ["fisso", "sticky"],
        [
            "Campo fisso: resta dopo l'aggiunta · F9",
            "Sticky field: stays after adding · F9",
        ],
    ),
    (
        "fields",
        ["Campi…", "Fields…"],
        ["Campi del tipo di nota", "Fields of the note type"],
    ),
    (
        "cards",
        ["Carte…", "Cards…"],
        ["Modelli delle carte · Ctrl+L", "Card templates · Ctrl+L"],
    ),
    (
        "preview",
        ["Anteprima", "Preview"],
        ["Anteprima della carta · Alt+P", "Card preview · Alt+P"],
    ),
];

const COLORS: Text = [
    "Viola=#8a5fd4,Giallo=#d79921,Rosso=#cc241d,Azzurro=#458588,Arancio=#d65d0e,Verde=#98971a",
    "Purple=#8a5fd4,Yellow=#d79921,Red=#cc241d,Blue=#458588,Orange=#d65d0e,Green=#98971a",
];

/// Text colours of the menu, the first one ready on F7: `ANKI_TUI_COLORS="Name=#rrggbb,…"`.
fn colors() -> Vec<(String, String)> {
    let read = |text: &str| -> Vec<(String, String)> {
        text.split(',')
            .filter_map(|item| item.split_once('='))
            .map(|(name, color)| (name.trim().to_string(), color.trim().to_lowercase()))
            .filter(|(_, c)| {
                c.len() == 7 && c.starts_with('#') && c[1..].chars().all(|d| d.is_ascii_hexdigit())
            })
            .collect()
    };
    let chosen = read(&std::env::var("ANKI_TUI_COLORS").unwrap_or_default());
    if chosen.is_empty() {
        read(pick(COLORS))
    } else {
        chosen
    }
}

const MATH: [(Text, &str, &str); 6] = [
    (["MathJax in linea", "MathJax inline"], "\\(", "\\)"),
    (["MathJax a blocco", "MathJax block"], "\\[", "\\]"),
    (["MathJax chimica", "MathJax chemistry"], "\\(\\ce{", "}\\)"),
    (["LaTeX", "LaTeX"], "[latex]", "[/latex]"),
    (["LaTeX equazione", "LaTeX equation"], "[$]", "[/$]"),
    (
        ["LaTeX ambiente matematico", "LaTeX math environment"],
        "[$$]",
        "[/$$]",
    ),
];

/// What happened to a key: the owner may use the ones that are not for the editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Handled {
    Yes,
    No,
}

/// A row on screen, to find what is under the mouse.
struct Spot {
    y: u16,
    height: u16,
    field: usize,
    row: Option<usize>,
    x: u16,
}

struct Preview {
    face: CardFace,
    state: FaceState,
    answer: bool,
}

struct Recording {
    child: Child,
    path: PathBuf,
    started: Instant,
}

pub struct Editor {
    pub mode: Mode,
    pub note: NoteInfo,
    fields: Vec<Field>,
    tags: Input,
    tags_saved: String,
    tag_choice: Option<usize>,
    /// `fields.len()` is the tags line.
    focus: usize,
    names: Names,
    templates: Templates,
    popup: Option<Popup>,
    preview: Option<Preview>,
    recording: Option<Recording>,
    clipboard: Clipboard,
    color: String,
    scroll: u16,
    /// Bring the caret back on screen at the next frame.
    follow: bool,
    changed_at: Option<Instant>,
    duplicate: bool,
    pub status: String,
    hover: String,
    buttons: Vec<(Rect, &'static str)>,
    spots: Vec<Spot>,
    text_area: Rect,
    /// Notes added in this window, for the history.
    added: Vec<(i64, String)>,
    pub confirm_close: bool,
    folder: PathBuf,
    /// Place of every picture in the last frame: when it changes the screen is redrawn.
    pub pictures: Vec<(String, Rect)>,
}

fn highest_cloze(texts: &[String]) -> usize {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let re = RE.get_or_init(|| regex::Regex::new(r"\{\{c(\d+)::").expect("cloze regex"));
    texts
        .iter()
        .flat_map(|t| re.captures_iter(t))
        .filter_map(|c| c[1].parse().ok())
        .max()
        .unwrap_or(0)
}

/// A colour of its own for each top-level tag.
fn tag_color(tag: &str) -> Color {
    const SHADES: [(u8, u8, u8); 8] = [
        (0xa2, 0x8c, 0x8a),
        (0xb8, 0x6b, 0x7c),
        (0x8f, 0x86, 0xb8),
        (0x7f, 0x9a, 0x78),
        (0xb0, 0x96, 0x6a),
        (0x6f, 0x94, 0x9c),
        (0xb0, 0x7c, 0x5c),
        (0xa0, 0x74, 0xa0),
    ];
    let top = tag.split("::").next().unwrap_or(tag);
    let sum = top
        .bytes()
        .fold(7usize, |a, b| a.wrapping_mul(31).wrapping_add(b as usize));
    let (r, g, b) = SHADES[sum % SHADES.len()];
    Color::Rgb(r, g, b)
}

impl Editor {
    fn empty(mode: Mode) -> Self {
        Self {
            mode,
            note: NoteInfo::default(),
            fields: Vec::new(),
            tags: Input::default(),
            tags_saved: String::new(),
            tag_choice: None,
            focus: 0,
            names: Names::default(),
            templates: Templates::default(),
            popup: None,
            preview: None,
            recording: None,
            clipboard: Clipboard::default(),
            color: colors()[0].1.clone(),
            scroll: 0,
            follow: true,
            changed_at: None,
            duplicate: false,
            status: String::new(),
            hover: String::new(),
            buttons: Vec::new(),
            spots: Vec::new(),
            text_area: Rect::ZERO,
            added: Vec::new(),
            confirm_close: false,
            folder: dirs::home_dir().unwrap_or_default(),
            pictures: Vec::new(),
        }
    }

    /// Edit an existing note.
    pub fn edit(note: NoteInfo) -> Result<Self> {
        let mut out = Self::empty(Mode::Edit);
        out.names = request("names", json!({}))?;
        out.load(note);
        Ok(out)
    }

    pub fn add(deck_id: i64) -> Result<Self> {
        let mut out = Self::empty(Mode::Add);
        out.names = request("names", json!({}))?;
        out.load(request("note_blank", json!({ "deck_id": deck_id }))?);
        Ok(out)
    }

    pub fn templates(notetype_id: i64, index: usize) -> Result<Self> {
        let mut out = Self::empty(Mode::Templates);
        out.load_templates(notetype_id, index)?;
        Ok(out)
    }

    fn load_templates(&mut self, notetype_id: i64, index: usize) -> Result<()> {
        let args = json!({ "notetype_id": notetype_id, "index": index });
        self.templates = request("templates", args)?;
        self.note.notetype_id = notetype_id;
        self.note.notetype = self.templates.name.clone();
        self.fields = [
            tr!("Fronte", "Front"),
            tr!("Retro", "Back"),
            tr!("Stile (CSS)", "Styling (CSS)"),
        ]
        .iter()
        .zip(&self.templates.texts)
        .map(|(name, text)| Field {
            name: name.to_string(),
            text: Rich::source(text),
            saved: text.clone(),
            sticky: false,
            source: true,
        })
        .collect();
        self.focus = 0;
        self.scroll = 0;
        Ok(())
    }

    /// Show another note; the changes to the previous one must be saved already.
    pub fn load(&mut self, note: NoteInfo) {
        self.fields = note
            .fields
            .iter()
            .enumerate()
            .map(|(i, f)| Field {
                name: f.name.clone(),
                text: Rich::new(&f.value),
                saved: f.value.clone(),
                sticky: note.sticky.get(i).copied().unwrap_or(false),
                source: false,
            })
            .collect();
        self.tags = Input::new(note.tags.clone());
        self.tags_saved = note.tags.clone();
        self.note = note;
        self.focus = 0;
        self.scroll = 0;
        self.follow = true;
        self.changed_at = None;
        self.preview = None;
        self.check_duplicate();
    }

    /// Another window changed the collection: show the new text, unless something typed here
    /// is still to be saved.
    pub fn refresh(&mut self) -> Result<()> {
        if self.mode != Mode::Edit || self.dirty() || self.popup.is_some() {
            return Ok(());
        }
        let args = json!({ "note_id": self.note.note_id });
        let note: NoteInfo = request("note_info", args)?;
        let same = note.tags == self.tags_saved
            && note.fields.len() == self.fields.len()
            && note
                .fields
                .iter()
                .zip(&self.fields)
                .all(|(a, b)| a.value == b.saved && a.name == b.name);
        if !same {
            let (focus, card_id) = (self.focus, self.note.card_id);
            self.load(note);
            self.note.card_id = card_id;
            self.focus = focus.min(self.fields.len());
        }
        self.names = request("names", json!({}))?;
        Ok(())
    }

    pub fn dirty(&self) -> bool {
        self.tags.value().trim() != self.tags_saved.trim()
            || self.fields.iter().any(|f| f.html() != f.saved)
    }

    /// HTML of every field as it is on screen.
    pub fn values(&self) -> Vec<String> {
        self.fields.iter().map(Field::html).collect()
    }

    /// Something was typed and not used yet (add window).
    fn has_text(&self) -> bool {
        self.fields.iter().any(|f| f.html() != f.saved)
    }

    /// Write the changes. Nothing is sent when nothing changed.
    pub fn save(&mut self) -> Result<bool> {
        self.changed_at = None;
        if self.mode == Mode::Add || !self.dirty() {
            return Ok(false);
        }
        let values = self.values();
        if self.mode == Mode::Templates {
            let args = json!({
                "notetype_id": self.note.notetype_id,
                "index": self.templates.index,
                "save": values,
            });
            request::<Templates>("templates", args)?;
        } else {
            let fields: Vec<NoteField> = self
                .fields
                .iter()
                .zip(&values)
                .map(|(f, value)| NoteField {
                    name: f.name.clone(),
                    value: value.clone(),
                })
                .collect();
            crate::anki_backend::update_note(self.note.note_id, &fields, self.tags.value())?;
            self.tags_saved = self.tags.value().to_string();
        }
        for (field, value) in self.fields.iter_mut().zip(values) {
            field.saved = value;
        }
        self.check_duplicate();
        Ok(true)
    }

    /// Text that could not be saved goes to a file, so that it is never lost.
    pub fn rescue(&self) -> Result<PathBuf> {
        let path = crate::db::collection_dir()?.join("unsaved-note.json");
        let content = json!({
            "note_id": self.note.note_id,
            "tags": self.tags.value(),
            "fields": self.values(),
        });
        std::fs::write(&path, content.to_string())?;
        Ok(path)
    }

    fn check_duplicate(&mut self) {
        self.duplicate = false;
        if self.mode == Mode::Templates {
            return;
        }
        if let Some(first) = self.fields.first().filter(|f| !f.text.is_empty()) {
            let args = json!({
                "note_id": self.note.note_id,
                "notetype_id": self.note.notetype_id,
                "first": first.html(),
            });
            self.duplicate = request("note_duplicate", args).unwrap_or(false);
        }
    }

    /// Autosave shortly after the last key, like the desktop editor.
    pub fn tick(&mut self) {
        if let Some(at) = self.changed_at {
            if at.elapsed() >= Duration::from_millis(900) {
                match self.mode {
                    Mode::Edit => {
                        if let Err(error) = self.save() {
                            self.status = trf!("Non salvata: {error:#}", "Not saved: {error:#}");
                            // Try again: a sync may be running.
                            self.changed_at = Some(Instant::now());
                        }
                    }
                    Mode::Add => {
                        self.changed_at = None;
                        self.check_duplicate();
                    }
                    Mode::Templates => self.changed_at = None,
                }
            }
        }
    }

    fn touched(&mut self) {
        self.changed_at = Some(Instant::now());
        self.follow = true;
        self.confirm_close = false;
        self.status.clear();
    }

    /// The window wants to close: false when there is still something to decide.
    pub fn close(&mut self) -> bool {
        match self.mode {
            Mode::Add => {
                if self.has_text() && !self.confirm_close {
                    self.confirm_close = true;
                    self.status = tr!(
                        "Nota non aggiunta: Esc di nuovo per buttarla, Ctrl+S per aggiungerla",
                        "Note not added: Esc again to discard it, Ctrl+S to add it"
                    )
                    .into();
                    return false;
                }
                true
            }
            _ => match self.save() {
                Ok(_) => true,
                Err(error) => {
                    let place = match self.rescue() {
                        Ok(path) => trf!("testo in {}", "text in {}", path.display()),
                        Err(error) => format!("{error:#}"),
                    };
                    self.status = trf!(
                        "Non salvata ({error:#}) · {place}",
                        "Not saved ({error:#}) · {place}"
                    );
                    // The second Esc closes anyway: the text is in the file.
                    std::mem::replace(&mut self.confirm_close, true)
                }
            },
        }
    }

    pub fn busy(&self) -> bool {
        self.popup.is_some() || self.preview.is_some() || self.recording.is_some()
    }

    // ---------------------------------------------------------------- commands

    fn text(&mut self) -> Option<&mut Field> {
        self.fields.get_mut(self.focus)
    }

    fn format(&mut self, format: Format, value: &str) {
        if let Some(field) = self.text().filter(|f| !f.source) {
            field.text.toggle(format, value);
            self.touched();
        }
    }

    fn surround(&mut self, before: &str, after: &str) {
        if let Some(field) = self.text() {
            field.text.surround(before, after);
            self.touched();
        }
    }

    fn cloze(&mut self, new: bool) {
        if !self.note.cloze && self.mode != Mode::Templates {
            self.status = tr!(
                "Questo tipo di nota non usa le cloze",
                "This note type does not use cloze"
            )
            .into();
            return;
        }
        let highest = highest_cloze(&self.values());
        let number = (highest + usize::from(new)).max(1);
        self.surround(&format!("{{{{c{number}::"), "}}");
    }

    fn toggle_source(&mut self) {
        if self.mode == Mode::Templates {
            return;
        }
        if let Some(field) = self.text() {
            let html = field.html();
            field.source = !field.source;
            field.text = if field.source {
                Rich::source(&html)
            } else {
                Rich::new(&html)
            };
            self.follow = true;
        }
    }

    fn menu(&mut self, menu: Menu) {
        self.popup = Some(Popup::Menu(menu));
    }

    fn attach_menu(&mut self) {
        let mut folders = Vec::new();
        let mut files = Vec::new();
        for item in std::fs::read_dir(&self.folder)
            .into_iter()
            .flatten()
            .flatten()
        {
            let name = item.file_name().to_string_lossy().into_owned();
            let path = item.path();
            if name.starts_with('.') {
                continue;
            }
            if path.is_dir() {
                folders.push((name, path));
            } else if is_media(&path) {
                let age = item.metadata().and_then(|m| m.modified()).ok();
                files.push((age, name, path));
            }
        }
        folders.sort_by_key(|f| f.0.to_lowercase());
        files.sort_by(|a, b| b.0.cmp(&a.0)); // newest first
        let id = |path: &Path| format!("file:{}", path.display());
        let mut entries = Vec::new();
        if let Some(parent) = self.folder.parent() {
            entries.push(Entry::new("../", "", id(parent)));
        }
        entries.extend(
            files
                .iter()
                .map(|(_, name, path)| Entry::new(name.clone(), "", id(path))),
        );
        entries.extend(
            folders
                .iter()
                .map(|(name, path)| Entry::new(format!("{name}/"), "", id(path))),
        );
        let title = trf!("Allega · {}", "Attach · {}", self.folder.display());
        self.menu(Menu::new(&title, entries).filtered());
    }

    fn attach(&mut self, path: &Path) -> Result<()> {
        let name: String = request("add_media_path", json!({ "path": path }))?;
        let is_image = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| IMAGES.contains(&e.to_ascii_lowercase().as_str()));
        let html = if is_image {
            let name = name.replace('%', "%25").replace('"', "%22");
            crate::media_import::img_tag(&name)
        } else {
            format!("[sound:{name}]")
        };
        if let Some(field) = self.text() {
            field.text.insert_html(&html);
            self.touched();
        }
        Ok(())
    }

    fn record(&mut self) -> Result<()> {
        let path = std::env::temp_dir().join(format!("anki-tui-{}.wav", std::process::id()));
        let child = Command::new("pw-record")
            .arg(&path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .context("pw-record")?;
        self.recording = Some(Recording {
            child,
            path,
            started: Instant::now(),
        });
        Ok(())
    }

    fn stop_recording(&mut self, keep: bool) -> Result<()> {
        let Some(mut recording) = self.recording.take() else {
            return Ok(());
        };
        // SIGINT lets it finish the file.
        let _ = Command::new("kill")
            .args(["-INT", &recording.child.id().to_string()])
            .status();
        let _ = recording.child.wait();
        let result = if keep {
            let stamp = chrono::Local::now().format("rec-%Y%m%d-%H%M%S.mp3");
            let mp3 = std::env::temp_dir().join(stamp.to_string());
            let done = Command::new("ffmpeg")
                .args(["-y", "-loglevel", "error", "-i"])
                .arg(&recording.path)
                .args(["-codec:a", "libmp3lame", "-q:a", "4"])
                .arg(&mp3)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            let result = match done {
                Ok(status) if status.success() => self.attach(&mp3),
                _ => Err(anyhow::anyhow!(tr!(
                    "registrazione non riuscita",
                    "recording failed"
                ))),
            };
            let _ = std::fs::remove_file(mp3);
            result
        } else {
            Ok(())
        };
        let _ = std::fs::remove_file(recording.path);
        result
    }

    fn copy(&mut self, cut: bool) {
        if self.focus == self.fields.len() {
            let text = self.tags.value().to_string();
            self.clipboard.write(String::new(), text);
            return;
        }
        let Some(field) = self.fields.get_mut(self.focus) else {
            return;
        };
        let Some((html, plain)) = field.text.copy() else {
            return;
        };
        if cut {
            field.text.delete_selection();
        }
        let html = if field.source { String::new() } else { html };
        self.clipboard.write(html, plain);
        if cut {
            self.touched();
        }
    }

    fn paste_clipboard(&mut self) -> Result<()> {
        let content = self.clipboard.read();
        let mut done = false;
        for file in &content.files {
            let path = Path::new(file);
            if is_media(path) {
                let result = self.attach(path);
                if content.temporary {
                    let _ = std::fs::remove_file(path);
                    if let Some(folder) = path.parent() {
                        let _ = std::fs::remove_dir(folder);
                    }
                }
                result?;
                done = true;
            }
        }
        if done {
            return Ok(());
        }
        let own = self.clipboard.is_own(&content);
        let rich = self.text().is_some_and(|f| !f.source);
        if rich && !content.html.is_empty() {
            let html = if own {
                content.html
            } else {
                clean_html(&content.html)
            };
            if let Some(field) = self.text() {
                field.text.insert_html(&html);
                self.touched();
            }
        } else {
            self.paste(&content.text);
        }
        Ok(())
    }

    /// Plain text (also what the terminal pastes with Ctrl+Shift+V).
    pub fn paste(&mut self, text: &str) {
        if let Some(popup) = self.popup.as_mut() {
            popup.paste(text);
        } else if self.focus == self.fields.len() {
            input_insert_text(
                &mut self.tags,
                &text.split_whitespace().collect::<Vec<_>>().join(" "),
            );
            self.touched();
        } else if let Some(field) = self.text() {
            field.text.insert_text(text);
            self.touched();
        }
    }

    fn add_note(&mut self) -> Result<()> {
        if self.fields.first().is_none_or(|f| f.text.is_empty()) {
            bail!(tr!("il primo campo è vuoto", "the first field is empty"));
        }
        let values = self.values();
        if self.note.cloze && highest_cloze(&values) == 0 {
            bail!(tr!(
                "manca la cloze: selezionare il testo e premere Alt+C",
                "the cloze is missing: select the text and press Alt+C"
            ));
        }
        let args = json!({
            "deck_id": self.note.deck_id,
            "notetype": self.note.notetype_id,
            "fields": values,
            "tags": self.tags.value(),
        });
        let id: i64 = request("add_full", args)?;
        let title = super::common::truncate(&self.fields[0].text.plain().replace('\n', " "), 60);
        self.added.push((id, title));
        for field in self.fields.iter_mut().filter(|f| !f.sticky) {
            field.text = Rich::default();
            field.saved.clear();
            field.source = false;
        }
        for field in self.fields.iter_mut().filter(|f| f.sticky) {
            field.saved = field.html();
        }
        self.focus = 0;
        self.scroll = 0;
        self.duplicate = false;
        self.confirm_close = false;
        self.changed_at = None;
        self.status = tr!("Nota aggiunta", "Note added").into();
        Ok(())
    }

    /// Keep what was typed when the note type changes: same names first, then same places.
    fn change_blank(&mut self, notetype_id: i64) -> Result<()> {
        let old: Vec<(String, String)> = self
            .fields
            .iter()
            .map(|f| (f.name.clone(), f.html()))
            .collect();
        let tags = self.tags.value().to_string();
        let deck = (self.note.deck_id, self.note.deck.clone());
        let args = json!({ "deck_id": deck.0, "notetype_id": notetype_id });
        self.load(request("note_blank", args)?);
        (self.note.deck_id, self.note.deck) = deck;
        self.tags = Input::new(tags);
        let mut used = vec![false; old.len()];
        for field in &mut self.fields {
            if let Some(i) = old.iter().position(|o| o.0 == field.name) {
                used[i] = true;
                field.text = Rich::new(&old[i].1);
            }
        }
        for field in self.fields.iter_mut().filter(|f| f.text.is_empty()) {
            if let Some(i) = (0..old.len()).find(|&i| !used[i] && !old[i].1.is_empty()) {
                used[i] = true;
                field.text = Rich::new(&old[i].1);
            }
        }
        Ok(())
    }

    fn field_menu(&mut self) {
        let entries = self
            .fields
            .iter()
            .enumerate()
            .map(|(i, f)| Entry::new(f.name.clone(), "", format!("field:{i}")))
            .collect();
        let title = trf!("Campi · {}", "Fields · {}", self.note.notetype);
        self.menu(Menu::new(&title, entries));
    }

    pub fn run(&mut self, command: &str) -> Result<()> {
        let (name, value) = command.split_once(':').unwrap_or((command, ""));
        match name {
            "bold" => self.format(Format::Bold, ""),
            "italic" => self.format(Format::Italic, ""),
            "underline" => self.format(Format::Underline, ""),
            "strike" => self.format(Format::Strike, ""),
            "super" => self.format(Format::Super, ""),
            "sub" => self.format(Format::Sub, ""),
            "color" => {
                let color = self.color.clone();
                self.format(Format::Color, &color);
            }
            "colors" => {
                let mut entries: Vec<Entry> = colors()
                    .iter()
                    .map(|(name, hex)| Entry::new(name, hex, format!("use_color:{hex}")))
                    .collect();
                entries.push(Entry::new(
                    tr!("Altro colore…", "Another colour…"),
                    "",
                    "ask_color",
                ));
                self.menu(Menu::new(tr!("Colore del testo", "Text colour"), entries));
            }
            "use_color" => {
                self.color = value.into();
                self.format(Format::Color, value);
            }
            "ask_color" => {
                let items = vec![Item::text(
                    tr!("Colore (#rrggbb)", "Colour (#rrggbb)"),
                    &self.color,
                )];
                self.popup = Some(Popup::Form(Form::new(
                    tr!("Colore", "Colour"),
                    "color",
                    items,
                )));
            }
            "highlight" => {
                let entries = [
                    (tr!("Giallo", "Yellow"), "#d79921"),
                    (tr!("Verde", "Green"), "#98971a"),
                    (tr!("Rosa", "Pink"), "#d3869b"),
                    (tr!("Azzurro", "Light blue"), "#83a598"),
                ]
                .iter()
                .map(|(name, hex)| Entry::new(*name, *hex, format!("use_highlight:{hex}")))
                .collect();
                self.menu(Menu::new(tr!("Evidenziatore", "Highlighter"), entries));
            }
            "use_highlight" => self.format(Format::Highlight, value),
            "clear" => {
                if let Some(field) = self.text() {
                    field.text.clear_formats();
                    self.touched();
                }
            }
            "bullets" | "numbers" | "left" | "center" | "right" | "justify" | "indent"
            | "outdent" => {
                let Some(field) = self.text().filter(|f| !f.source) else {
                    return Ok(());
                };
                match name {
                    "bullets" => field.text.toggle_list("ul"),
                    "numbers" => field.text.toggle_list("ol"),
                    "left" => field.text.align(None),
                    "indent" => field.text.indent(),
                    "outdent" => field.text.outdent(),
                    other => field.text.align(Some(other)),
                }
                self.touched();
            }
            "align" => self.menu(Menu::new(
                tr!("Allineamento", "Alignment"),
                vec![
                    Entry::new(tr!("A sinistra", "Left"), "", "left"),
                    Entry::new(tr!("Al centro", "Centre"), "", "center"),
                    Entry::new(tr!("A destra", "Right"), "", "right"),
                    Entry::new(tr!("Giustificato", "Justified"), "", "justify"),
                    Entry::new("", "", ""),
                    Entry::new(tr!("Aumenta il rientro", "Increase indent"), "", "indent"),
                    Entry::new(tr!("Riduci il rientro", "Decrease indent"), "", "outdent"),
                ],
            )),
            "cloze" => self.cloze(true),
            "cloze_same" => self.cloze(false),
            "math" => {
                let entries = MATH
                    .iter()
                    .enumerate()
                    .map(|(i, m)| {
                        Entry::new(
                            pick(m.0),
                            format!("{}…{}", m.1, m.2),
                            format!("formula:{i}"),
                        )
                    })
                    .collect();
                self.menu(Menu::new(tr!("Formule", "Formulas"), entries));
            }
            "formula" => {
                let (_, before, after) = MATH[value.parse::<usize>()?.min(MATH.len() - 1)];
                self.surround(before, after);
            }
            "html" => self.toggle_source(),
            "attach" => self.attach_menu(),
            "file" => {
                let path = PathBuf::from(value);
                if path.is_dir() {
                    self.folder = path;
                    self.attach_menu();
                } else {
                    self.attach(&path)?;
                }
            }
            "record" => self.record()?,
            "sticky" if self.focus < self.fields.len() && self.mode != Mode::Templates => {
                let values = [self.note.notetype_id.to_string(), self.focus.to_string()];
                self.status = request("operation", json!({ "op": "sticky", "values": values }))?;
                let field = &mut self.fields[self.focus];
                field.sticky = !field.sticky;
            }
            "fields" if self.mode != Mode::Templates => self.field_menu(),
            "field" => {
                let id = |what: &str| format!("field_do:{what}:{value}");
                let index: usize = value.parse()?;
                let title = self.fields.get(index).map_or("", |f| &f.name).to_string();
                self.menu(Menu::new(
                    &title,
                    vec![
                        Entry::new(tr!("Rinomina…", "Rename…"), "", id("rename")),
                        Entry::new(
                            tr!("Sposta su", "Move up"),
                            tr!("sync completa", "full sync"),
                            id("up"),
                        ),
                        Entry::new(
                            tr!("Sposta giù", "Move down"),
                            tr!("sync completa", "full sync"),
                            id("down"),
                        ),
                        Entry::new(
                            tr!("Aggiungi un campo…", "Add a field…"),
                            tr!("sync completa", "full sync"),
                            id("add"),
                        ),
                        Entry::new(
                            tr!("Elimina il campo…", "Delete the field…"),
                            tr!("sync completa", "full sync"),
                            id("delete"),
                        ),
                    ],
                ));
            }
            "field_do" => {
                let (what, index) = value.split_once(':').context("campo")?;
                let name = self
                    .fields
                    .get(index.parse::<usize>()?)
                    .map_or(String::new(), |f| f.name.clone());
                let warning = tr!(
                    "La prossima sincronizzazione sarà completa: AnkiWeb o questo\ncomputer verrà sostituito per intero, a scelta. Ctrl+Z annulla.",
                    "The next sync will be a full one: AnkiWeb or this computer\nwill be replaced entirely, your choice. Ctrl+Z undoes."
                );
                let id = format!("field_{what}:{index}");
                let form = match what {
                    "rename" => Form::new(
                        tr!("Rinomina il campo", "Rename field"),
                        &id,
                        vec![Item::text(tr!("Nome", "Name"), &name)],
                    ),
                    "add" => Form::new(
                        tr!("Nuovo campo", "New field"),
                        &id,
                        vec![Item::text(tr!("Nome", "Name"), "")],
                    )
                    .note(warning),
                    "delete" => Form::new(
                        &trf!(
                            "Elimina «{name}» da tutte le note",
                            "Delete “{name}” from all notes"
                        ),
                        &id,
                        vec![],
                    )
                    .note(warning),
                    _ => Form::new(tr!("Sposta il campo", "Move field"), &id, vec![]).note(warning),
                };
                self.popup = Some(Popup::Form(form));
            }
            "cards" if self.mode != Mode::Templates => {
                self.save()?;
                super::window::open(super::window::Target::Cards(self.note.notetype_id))?;
            }
            "card" => self.load_templates(self.note.notetype_id, value.parse()?)?,
            "preview" => self.open_preview()?,
            "notetype" => {
                let entries = self
                    .names
                    .notetypes
                    .iter()
                    .map(|n| Entry::new(n.name.clone(), "", format!("use_notetype:{}", n.id)))
                    .collect();
                let current = format!("use_notetype:{}", self.note.notetype_id);
                self.menu(
                    Menu::new(tr!("Tipo di nota", "Note type"), entries)
                        .filtered()
                        .select(&current),
                );
            }
            "use_notetype" => self.change_blank(value.parse()?)?,
            "deck" => {
                let entries = self
                    .names
                    .decks
                    .iter()
                    .map(|n| Entry::new(n.name.clone(), "", format!("use_deck:{}", n.id)))
                    .collect();
                let current = format!("use_deck:{}", self.note.deck_id);
                self.menu(
                    Menu::new(tr!("Mazzo", "Deck"), entries)
                        .filtered()
                        .select(&current),
                );
            }
            "use_deck" => {
                self.note.deck_id = value.parse()?;
                if let Some(deck) = self.names.decks.iter().find(|d| d.id == self.note.deck_id) {
                    self.note.deck = deck.name.clone();
                }
            }
            "history" => {
                let entries = self
                    .added
                    .iter()
                    .rev()
                    .map(|(id, title)| Entry::new(title.clone(), "", format!("open:{id}")))
                    .collect::<Vec<_>>();
                if entries.is_empty() {
                    self.status = tr!(
                        "Nessuna nota aggiunta in questa finestra",
                        "No notes added in this window"
                    )
                    .into();
                } else {
                    self.menu(Menu::new(
                        tr!("Aggiunte in questa finestra", "Added in this window"),
                        entries,
                    ));
                }
            }
            "open" => super::window::open(super::window::Target::Edit(value.parse()?))?,
            "add" => self.add_note()?,
            _ => {}
        }
        Ok(())
    }

    fn submit(&mut self, id: &str, values: &[String]) -> Result<()> {
        let (name, index) = id.split_once(':').unwrap_or((id, "0"));
        if name == "color" {
            let color = values[0].trim();
            let valid = color.len() == 7
                && color.starts_with('#')
                && color[1..].chars().all(|c| c.is_ascii_hexdigit());
            if !valid {
                bail!(tr!(
                    "il colore si scrive come #8a5fd4",
                    "write the colour like #8a5fd4"
                ));
            }
            return self.run(&format!("use_color:{color}"));
        }
        if let Some(what) = name.strip_prefix("field_") {
            self.save()?;
            let new = values.first().map_or("", String::as_str);
            let notetype = self.note.notetype_id.to_string();
            let args = json!({ "op": "field", "values": [what, notetype.as_str(), index, new] });
            self.status = request("operation", args)?;
            if self.mode == Mode::Add {
                self.change_blank(self.note.notetype_id)?;
            } else {
                let card_id = self.note.card_id;
                self.load(request(
                    "note_info",
                    json!({ "note_id": self.note.note_id }),
                )?);
                self.note.card_id = card_id;
            }
        }
        Ok(())
    }

    fn open_preview(&mut self) -> Result<()> {
        if self.mode != Mode::Edit {
            self.status = tr!(
                "L'anteprima è disponibile dopo aver aggiunto la nota",
                "The preview is available after adding the note"
            )
            .into();
            return Ok(());
        }
        let args = json!({ "card_id": self.note.card_id, "fields": self.values() });
        self.preview = Some(Preview {
            face: request("preview", args)?,
            state: FaceState::default().next(),
            answer: false,
        });
        Ok(())
    }

    // ---------------------------------------------------------------- input

    fn attempt(&mut self, result: Result<()>) {
        if let Err(error) = result {
            self.status = format!("{error:#}");
        }
    }

    pub fn key(&mut self, key: KeyEvent) -> Handled {
        if self.recording.is_some() {
            let result = match key.code {
                KeyCode::Enter | KeyCode::F(5) | KeyCode::Char(' ') => self.stop_recording(true),
                KeyCode::Esc => self.stop_recording(false),
                _ => Ok(()),
            };
            self.attempt(result);
            return Handled::Yes;
        }
        if let Some(popup) = self.popup.as_mut() {
            let reply = popup.key(key);
            self.answer(reply);
            return Handled::Yes;
        }
        if let Some(preview) = self.preview.as_mut() {
            match key.code {
                KeyCode::Right
                    if !preview.answer && preview.state.revealed < preview.face.clozes =>
                {
                    preview.state.revealed += 1;
                }
                KeyCode::Left if !preview.answer => {
                    preview.state.revealed = preview.state.revealed.saturating_sub(1);
                }
                KeyCode::Right | KeyCode::Enter | KeyCode::Char(' ') => {
                    preview.answer = !preview.answer;
                }
                KeyCode::Up => preview.state.scroll = preview.state.scroll.saturating_sub(3),
                KeyCode::Down => preview.state.scroll += 3,
                _ => self.preview = None,
            }
            return Handled::Yes;
        }
        self.hover.clear();
        if let Some(command) = self.shortcut(&key) {
            let result = self.run(command);
            self.attempt(result);
            return Handled::Yes;
        }
        if self.focus == self.fields.len() {
            return self.tags_key(key);
        }
        self.text_key(key)
    }

    fn shortcut(&self, key: &KeyEvent) -> Option<&'static str> {
        const KEYS: [(&str, &str); 25] = [
            ("Ctrl+B", "bold"),
            ("Ctrl+I", "italic"),
            ("Ctrl+U", "underline"),
            ("Alt+↑", "super"),
            ("Alt+↓", "sub"),
            ("Ctrl+=", "sub"),
            ("Ctrl+Maiusc+=", "super"),
            ("Ctrl+R", "clear"),
            ("F7", "color"),
            ("F8", "colors"),
            ("Alt+C", "cloze"),
            ("Ctrl+Maiusc+C", "cloze"),
            ("Alt+S", "cloze_same"),
            ("Ctrl+Alt+Maiusc+C", "cloze_same"),
            ("F3", "attach"),
            ("F5", "record"),
            ("Ctrl+T", "math"),
            ("Alt+H", "html"),
            ("Ctrl+Maiusc+X", "html"),
            ("F9", "sticky"),
            ("Ctrl+L", "cards"),
            ("Alt+P", "preview"),
            ("Ctrl+Invio", "add"),
            ("Ctrl+N", "notetype"),
            ("Ctrl+H", "history"),
        ];
        let add_only = ["add", "notetype", "history"];
        let found = KEYS.iter().find(|(shortcut, command)| {
            matches(shortcut, key) && (self.mode == Mode::Add || !add_only.contains(command))
        });
        match found {
            Some((_, command)) => Some(command),
            None if self.mode == Mode::Add && matches("Ctrl+D", key) => Some("deck"),
            None => None,
        }
    }

    fn text_key(&mut self, key: KeyEvent) -> Handled {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        let width = self.text_width();
        let step = match key.code {
            KeyCode::Left if ctrl => Some(Move::WordLeft),
            KeyCode::Right if ctrl => Some(Move::WordRight),
            KeyCode::Home if ctrl => Some(Move::Start),
            KeyCode::End if ctrl => Some(Move::Finish),
            KeyCode::Left => Some(Move::Left),
            KeyCode::Right => Some(Move::Right),
            KeyCode::Up => Some(Move::Up),
            KeyCode::Down => Some(Move::Down),
            KeyCode::Home => Some(Move::Home),
            KeyCode::End => Some(Move::End),
            _ => None,
        };
        let count = self.fields.len() + usize::from(self.mode != Mode::Templates);
        let focus = self.focus;
        let Some(field) = self.fields.get_mut(focus) else {
            return Handled::No;
        };
        if let Some(step) = step {
            let before = field.text.cursor;
            field.text.step(step, shift, width);
            self.follow = true;
            // From the last line to the next field, and back.
            if before == field.text.cursor && !shift {
                if step == Move::Down && focus + 1 < count {
                    self.focus += 1;
                } else if step == Move::Up && focus > 0 {
                    self.focus -= 1;
                }
            }
            return Handled::Yes;
        }
        match key.code {
            KeyCode::Tab => self.focus = (focus + 1) % count,
            KeyCode::BackTab => self.focus = (focus + count - 1) % count,
            KeyCode::PageDown => {
                self.scroll = self.scroll.saturating_add(self.text_area.height / 2);
                return Handled::Yes;
            }
            KeyCode::PageUp => {
                self.scroll = self.scroll.saturating_sub(self.text_area.height / 2);
                return Handled::Yes;
            }
            KeyCode::Char(c) if ctrl && !alt => match c.to_ascii_lowercase() {
                'a' => field.text.select_all(),
                'z' if !shift => {
                    if !field.text.undo() {
                        return Handled::No;
                    }
                    self.touched();
                }
                'z' | 'y' => {
                    field.text.redo();
                    self.touched();
                }
                'c' => self.copy(false),
                'x' => self.copy(true),
                'v' => {
                    let result = self.paste_clipboard();
                    self.attempt(result);
                }
                's' if self.mode == Mode::Add => {
                    let result = self.add_note();
                    self.attempt(result);
                }
                's' => {
                    let result = self.save().map(|_| ());
                    self.status = tr!("Salvata", "Saved").into();
                    self.attempt(result);
                }
                _ => return Handled::No,
            },
            KeyCode::Char(c) if !alt => {
                field.text.insert_char(c);
                self.touched();
            }
            KeyCode::Enter if !ctrl && !alt => {
                field.text.enter();
                self.touched();
            }
            KeyCode::Backspace => {
                field.text.backspace(ctrl);
                self.touched();
            }
            KeyCode::Delete if !ctrl => {
                field.text.delete();
                self.touched();
            }
            _ => return Handled::No,
        }
        self.follow = true;
        Handled::Yes
    }

    fn tag_offers(&self) -> Vec<String> {
        let typed = self.tags.value().rsplit(' ').next().unwrap_or("");
        if typed.is_empty() {
            return Vec::new();
        }
        suggestions(&self.names.tags, typed, 6)
    }

    fn accept_tag(&mut self, index: usize) {
        if let Some(tag) = self.tag_offers().get(index) {
            let kept = self.tags.value().rfind(' ').map_or(0, |i| i + 1);
            self.tags = Input::new(format!("{}{tag} ", &self.tags.value()[..kept]));
            self.touched();
        }
        self.tag_choice = None;
    }

    fn tags_key(&mut self, key: KeyEvent) -> Handled {
        let offers = self.tag_offers().len();
        match key.code {
            KeyCode::Down if offers > 0 => {
                self.tag_choice = Some(self.tag_choice.map_or(0, |c| (c + 1) % offers));
            }
            KeyCode::Up => match self.tag_choice {
                Some(0) => self.tag_choice = None,
                Some(c) => self.tag_choice = Some(c - 1),
                None => self.focus = self.focus.saturating_sub(1),
            },
            KeyCode::Enter | KeyCode::Tab if self.tag_choice.is_some() => {
                self.accept_tag(self.tag_choice.unwrap_or(0));
            }
            KeyCode::Tab => self.focus = 0,
            KeyCode::BackTab => self.focus = self.focus.saturating_sub(1),
            KeyCode::Char('v') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                let text = self.clipboard.read().text;
                self.paste(&text);
            }
            KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => self.copy(false),
            KeyCode::Esc | KeyCode::Enter | KeyCode::Down => return Handled::No,
            _ if key.modifiers.contains(KeyModifiers::ALT) => return Handled::No,
            _ => {
                if !input_from_key(&mut self.tags, key) {
                    return Handled::No;
                }
                self.tag_choice = None;
                self.touched();
            }
        }
        self.follow = true;
        Handled::Yes
    }

    fn answer(&mut self, reply: Reply) {
        match reply {
            Reply::Stay => {}
            Reply::Close => self.popup = None,
            Reply::Picked(id) => {
                self.popup = None;
                let result = self.run(&id);
                self.attempt(result);
            }
            Reply::Sent(id, values) => {
                self.popup = None;
                let result = self.submit(&id, &values);
                self.attempt(result);
            }
        }
    }

    pub fn mouse(&mut self, event: MouseEvent) {
        if self.recording.is_some() {
            return;
        }
        if let Some(popup) = self.popup.as_mut() {
            let reply = popup.mouse(event);
            self.answer(reply);
            return;
        }
        if self.preview.is_some() {
            if matches!(event.kind, MouseEventKind::Down(_)) {
                self.preview = None;
            }
            return;
        }
        let at = Position::new(event.column, event.row);
        let button = self
            .buttons
            .iter()
            .find(|(area, _)| area.contains(at))
            .map(|b| b.1);
        match event.kind {
            MouseEventKind::ScrollDown => self.scroll = self.scroll.saturating_add(3),
            MouseEventKind::ScrollUp => self.scroll = self.scroll.saturating_sub(3),
            MouseEventKind::Moved => {
                self.hover = button
                    .and_then(|b| BUTTONS.iter().find(|x| x.0 == b))
                    .map_or(String::new(), |b| pick(b.2).into());
            }
            MouseEventKind::Down(MouseButton::Left) => {
                if let Some(command) = button {
                    let result = self.run(command);
                    self.attempt(result);
                } else {
                    let twice = event.modifiers.contains(KeyModifiers::ALT);
                    self.point(at, event.modifiers.contains(KeyModifiers::SHIFT));
                    if twice {
                        let width = self.text_width();
                        if let Some(field) = self.text() {
                            field.text.select_word(width);
                        }
                    }
                }
            }
            MouseEventKind::Drag(MouseButton::Left) if button.is_none() => self.point(at, true),
            _ => {}
        }
    }

    /// Double click.
    pub fn select_word(&mut self) {
        let width = self.text_width();
        if let Some(field) = self.text() {
            field.text.select_word(width);
        }
    }

    fn point(&mut self, at: Position, extend: bool) {
        if !self.text_area.contains(at) {
            return;
        }
        let spot = self
            .spots
            .iter()
            .find(|s| (s.y..s.y + s.height).contains(&at.y))
            .or(self.spots.last());
        let Some(spot) = spot else {
            return;
        };
        let (index, row, x) = (spot.field, spot.row, spot.x);
        if extend && index != self.focus {
            return;
        }
        self.focus = index;
        if index == self.fields.len() {
            return;
        }
        let width = self.text_width();
        let field = &mut self.fields[index];
        if let Some(row) = row {
            let layout = field.text.layout(width, None);
            let target = layout.at_point(row, at.x.saturating_sub(x));
            field.text.place(target, extend);
        }
    }

    // ---------------------------------------------------------------- drawing

    fn text_width(&self) -> u16 {
        self.text_area.width.saturating_sub(4).max(8)
    }

    fn draw_buttons(&mut self, frame: &mut Frame, area: Rect) -> u16 {
        self.buttons.clear();
        let (mut x, mut y) = (area.x, area.y);
        let add_only = ["sticky"];
        for (command, label, _) in BUTTONS {
            let label = pick(label);
            let skip = match self.mode {
                Mode::Templates => !["attach", "html"].contains(&command) || command == "html",
                Mode::Edit => add_only.contains(&command),
                Mode::Add => command == "preview",
            };
            if skip {
                continue;
            }
            let width = label.chars().count() as u16 + 2;
            if x + width > area.right() {
                x = area.x;
                y += 1;
            }
            if y >= area.bottom() {
                break;
            }
            let field = self.fields.get(self.focus);
            let on = field.is_some_and(|f| match command {
                "bold" => f.text.has(Format::Bold),
                "italic" => f.text.has(Format::Italic),
                "underline" => f.text.has(Format::Underline),
                "strike" => f.text.has(Format::Strike),
                "super" => f.text.has(Format::Super),
                "sub" => f.text.has(Format::Sub),
                "bullets" => f.text.in_list(),
                "html" => f.source,
                "sticky" => f.sticky,
                _ => false,
            });
            let mut style = if on {
                Style::default().bg(SELECTED).fg(PINK)
            } else {
                fg(ITALIC)
            };
            style = match command {
                "bold" => style.add_modifier(Modifier::BOLD),
                "italic" => style.add_modifier(Modifier::ITALIC),
                "underline" => style.add_modifier(Modifier::UNDERLINED),
                "strike" => style.add_modifier(Modifier::CROSSED_OUT),
                "color" => hex(&self.color).map_or(style, |c| style.fg(c)),
                _ => style,
            };
            let place = Rect::new(x, y, width, 1);
            let text = Line::from(vec![
                Span::raw(" "),
                Span::styled(label, style),
                Span::raw(" "),
            ]);
            frame.render_widget(text, place);
            self.buttons.push((place, command));
            x += width;
        }
        y + 1 - area.y
    }

    fn draw_head(&mut self, frame: &mut Frame, area: Rect) {
        let mut spans = Vec::new();
        let mut x = area.x;
        let mut push = |text: String, style: Style, command: Option<&'static str>| {
            let width = text.chars().count() as u16;
            if let Some(command) = command {
                self.buttons.push((Rect::new(x, area.y, width, 1), command));
            }
            x += width;
            spans.push(Span::styled(text, style));
        };
        match self.mode {
            Mode::Add => {
                push(tr!(" Tipo ", " Type ").into(), fg(FAINT), Some("notetype"));
                push(
                    format!("{} ▾", self.note.notetype),
                    fg(PINK),
                    Some("notetype"),
                );
                push(tr!("   Mazzo ", "   Deck ").into(), fg(FAINT), Some("deck"));
                push(format!("{} ▾", self.note.deck), fg(PINK), Some("deck"));
                push(
                    tr!("   Aggiungi ", "   Add ").into(),
                    fg(ITALIC),
                    Some("add"),
                );
                push("Ctrl+S".into(), fg(FAINT), Some("add"));
                push(
                    tr!("   Cronologia", "   History").into(),
                    fg(ITALIC),
                    Some("history"),
                );
            }
            Mode::Edit => {
                push(format!(" {}", self.note.notetype), fg(FAINT), None);
                push(format!("  ·  {}", self.note.deck), fg(FAINT), None);
            }
            Mode::Templates => {
                push(format!(" {}  ", self.templates.name), fg(PINK), None);
                push(
                    format!(
                        "{} ({}/{})",
                        self.templates
                            .cards
                            .get(self.templates.index)
                            .map_or("", String::as_str),
                        self.templates.index + 1,
                        self.templates.cards.len()
                    ),
                    fg(ITALIC),
                    None,
                );
            }
        }
        frame.render_widget(Line::from(spans), area);
    }

    /// Draw the editor. `active`: it has the keyboard.
    pub fn draw(&mut self, frame: &mut Frame, area: Rect, media: &mut MediaSession, active: bool) {
        self.pictures.clear();
        if area.height < 5 || area.width < 20 {
            return;
        }
        let rows = self.draw_buttons(
            frame,
            Rect {
                height: 4.min(area.height - 3),
                ..area
            },
        );
        self.draw_head(frame, Rect::new(area.x, area.y + rows, area.width, 1));
        let body = Rect::new(
            area.x,
            area.y + rows + 1,
            area.width,
            area.height - rows - 2,
        );
        self.text_area = body;
        let foot = Rect::new(area.x, area.bottom() - 1, area.width, 1);
        let note = if !self.hover.is_empty() {
            Span::styled(format!(" {}", self.hover), fg(ITALIC))
        } else if !self.status.is_empty() {
            Span::styled(format!(" {}", self.status), fg(PINK))
        } else if self.duplicate {
            Span::styled(
                tr!(
                    " Doppione: esiste già una nota con questo primo campo",
                    " Duplicate: a note with this first field already exists"
                ),
                fg(PINK),
            )
        } else {
            let text = match self.mode {
                Mode::Add => tr!(
                    " Tab campo · Ctrl+S o Ctrl+Invio aggiunge · Esc chiudi",
                    " Tab field · Ctrl+S or Ctrl+Enter adds · Esc closes"
                ),
                Mode::Edit => tr!(
                    " Tab campo · si salva da sola · Esc salva e chiudi",
                    " Tab field · saves by itself · Esc saves and closes"
                ),
                Mode::Templates => tr!(
                    " Tab parte · Ctrl+S salva · Esc salva e chiudi",
                    " Tab part · Ctrl+S saves · Esc saves and closes"
                ),
            };
            Span::styled(text, fg(FAINT))
        };
        frame.render_widget(Line::from(note), foot);

        let sources: Vec<String> = self
            .fields
            .iter()
            .filter(|f| !f.source)
            .flat_map(|f| f.text.images())
            .collect();
        media.begin_frame();
        if let Some(preview) = self.preview.as_mut() {
            media.prepare_face(
                (self.note.card_id, false),
                &face::sources(&preview.face),
                false,
                "",
            );
            frame.render_widget(Clear, area);
            face::draw(
                frame,
                area,
                &preview.face,
                preview.answer,
                &mut preview.state,
                media,
            );
            let hint = tr!(
                " → scopre · Invio gira la carta · Esc torna alla nota",
                " → reveals · Enter flips the card · Esc back to the note"
            );
            frame.render_widget(Line::styled(hint, fg(FAINT)), foot);
            self.pictures
                .push((format!("anteprima{}", preview.answer), area));
            return;
        }
        media.prepare_face((self.note.card_id, false), &sources, false, "");
        self.draw_fields(frame, body, media, active);

        if let Some(recording) = &self.recording {
            let seconds = recording.started.elapsed().as_secs();
            let mut page = Popup::Page(Page {
                title: tr!("Registrazione", "Recording").into(),
                lines: vec![
                    format!("● {}:{:02}", seconds / 60, seconds % 60),
                    String::new(),
                    tr!(
                        "Invio ferma e inserisce · Esc butta via",
                        "Enter stops and inserts · Esc discards"
                    )
                    .into(),
                ],
                scroll: 0,
            });
            page.draw(frame, area);
        } else if let Some(popup) = self.popup.as_mut() {
            popup.draw(frame, frame.area());
        }
    }

    fn draw_fields(
        &mut self,
        frame: &mut Frame,
        body: Rect,
        media: &mut MediaSession,
        active: bool,
    ) {
        let width = self.text_width();
        let tallest = (body.height * 2 / 3).clamp(3, 30);
        // (field, layout, height of each row)
        let layouts: Vec<(Layout, Vec<u16>)> = self
            .fields
            .iter()
            .enumerate()
            .map(|(i, field)| {
                let selection = field.text.selection().filter(|_| i == self.focus);
                let layout = field.text.layout(width, selection);
                let heights = layout
                    .rows
                    .iter()
                    .map(|row| match &row.image {
                        Some(source) => media
                            .fit_size(source, Size::new(width, tallest), false)
                            .map_or(1, |s| s.height),
                        None => 1,
                    })
                    .collect();
                (layout, heights)
            })
            .collect();

        // Where the caret is, to keep it on screen.
        let mut top = 0u16;
        let mut caret = (0u16, 1u16);
        let mut total = 0u16;
        for (i, (layout, heights)) in layouts.iter().enumerate() {
            let content: u16 = heights.iter().sum();
            if i == self.focus {
                let row = layout.caret(self.fields[i].text.cursor).0;
                top = total;
                caret = (
                    total + 1 + heights[..row].iter().sum::<u16>(),
                    heights.get(row).copied().unwrap_or(1),
                );
            }
            total += content + 2;
        }
        let with_tags = self.mode != Mode::Templates;
        if self.focus == self.fields.len() {
            (top, caret) = (total, (total + 1, 7));
        }
        if with_tags {
            total += 9;
        }
        let limit = total.saturating_sub(body.height);
        if self.follow {
            if caret.0 < self.scroll + 1 {
                // The name of the field too, when it is near.
                self.scroll = if caret.0 - top <= 2 { top } else { caret.0 - 1 };
            } else if caret.0 + caret.1 > self.scroll + body.height {
                self.scroll = (caret.0 + caret.1).saturating_sub(body.height);
            }
            self.follow = false;
        }
        self.scroll = self.scroll.min(limit);

        self.spots.clear();
        let mut y = body.y as i32 - self.scroll as i32;
        let visible =
            |y: i32, height: u16| y >= body.y as i32 && y + height as i32 <= body.bottom() as i32;
        for (i, (layout, heights)) in layouts.iter().enumerate() {
            let focused = i == self.focus;
            let field = &self.fields[i];
            let bar = if focused && active { ACCENT } else { LINE };
            if visible(y, 1) {
                let mut name = field.name.clone();
                if field.sticky && self.mode == Mode::Add {
                    name.push_str(tr!("  · fisso", "  · sticky"));
                }
                if field.source && self.mode != Mode::Templates {
                    name.push_str("  · HTML");
                }
                let style = if focused { fg(PINK) } else { fg(FAINT) };
                frame.render_widget(
                    Line::styled(format!(" {name}"), style),
                    Rect::new(body.x, y as u16, body.width, 1),
                );
                self.spots.push(Spot {
                    y: y as u16,
                    height: 1,
                    field: i,
                    row: Some(0),
                    x: body.x + 3,
                });
            }
            y += 1;
            let caret = layout.caret(field.text.cursor);
            for (n, row) in layout.rows.iter().enumerate() {
                let height = heights[n];
                if y >= body.bottom() as i32 {
                    break;
                }
                for line in 0..height as i32 {
                    if visible(y + line, 1) {
                        frame.render_widget(
                            Line::styled(" ▏", fg(bar)),
                            Rect::new(body.x, (y + line) as u16, 2, 1),
                        );
                    }
                }
                let shift = if row.center {
                    width.saturating_sub(row.width()) / 2
                } else {
                    0
                };
                let x = body.x + 3 + shift;
                let on_screen = y + height as i32 > body.y as i32;
                if on_screen {
                    let from = y.max(body.y as i32) as u16;
                    self.spots.push(Spot {
                        y: from,
                        height: (y + height as i32 - from as i32) as u16,
                        field: i,
                        row: Some(n),
                        x,
                    });
                }
                match &row.image {
                    Some(source) if height > 1 && visible(y, height) => {
                        if let Some(size) = media.fit_size(source, Size::new(width, tallest), false)
                        {
                            let place = Rect::new(x, y as u16, size.width, size.height);
                            media.render_exact(frame, place, source);
                            self.pictures.push((source.clone(), place));
                        }
                    }
                    Some(source) if on_screen => {
                        let at = y.max(body.y as i32) as u16;
                        frame.render_widget(
                            Line::styled(
                                trf!("[immagine {source}]", "[image {source}]"),
                                fg(FAINT),
                            ),
                            Rect::new(x, at, width, 1),
                        );
                    }
                    None if visible(y, 1) => {
                        let spans: Vec<Span> = row
                            .cells
                            .iter()
                            .map(|c| Span::styled(c.text.clone(), c.style))
                            .collect();
                        frame.render_widget(
                            Line::from(spans),
                            Rect::new(x, y as u16, body.right().saturating_sub(x), 1),
                        );
                    }
                    _ => {}
                }
                if focused && active && !self.busy() && n == caret.0 && visible(y, 1) {
                    frame.set_cursor_position((x + caret.1.min(width), y as u16));
                }
                y += height as i32;
            }
            y += 1;
        }
        if with_tags {
            self.draw_tags(frame, body, y, active);
        }
    }

    fn draw_tags(&mut self, frame: &mut Frame, body: Rect, y: i32, active: bool) {
        let focused = self.focus == self.fields.len();
        let index = self.fields.len();
        let mut put = |line: Line, y: i32| {
            if y >= body.y as i32 && y < body.bottom() as i32 {
                frame.render_widget(line, Rect::new(body.x, y as u16, body.width, 1));
                self.spots.push(Spot {
                    y: y as u16,
                    height: 1,
                    field: index,
                    row: None,
                    x: body.x + 3,
                });
            }
        };
        let style = if focused { fg(PINK) } else { fg(FAINT) };
        put(Line::styled(tr!(" Etichette", " Tags"), style), y);
        let bar = if focused && active { ACCENT } else { LINE };
        if !focused {
            let mut spans = vec![Span::styled(" ▏ ", fg(bar))];
            for tag in self.tags.value().split_whitespace() {
                spans.push(Span::styled(format!("{tag}  "), fg(tag_color(tag))));
            }
            put(Line::from(spans), y + 1);
            return;
        }
        let room = body.width.saturating_sub(5) as usize;
        let scroll = self.tags.visual_scroll(room.max(1));
        let shown: String = self.tags.value().chars().skip(scroll).take(room).collect();
        put(
            Line::from(vec![Span::styled(" ▏ ", fg(bar)), Span::raw(shown)]),
            y + 1,
        );
        let offers = {
            let typed = self.tags.value().rsplit(' ').next().unwrap_or("");
            if typed.is_empty() {
                Vec::new()
            } else {
                suggestions(&self.names.tags, typed, 6)
            }
        };
        for (n, tag) in offers.iter().enumerate() {
            let style = if self.tag_choice == Some(n) {
                Style::default().bg(SELECTED).fg(PINK)
            } else {
                fg(tag_color(tag))
            };
            put(
                Line::from(vec![Span::raw("   "), Span::styled(tag.clone(), style)]),
                y + 2 + n as i32,
            );
        }
        let caret = body.x as usize + 3 + self.tags.visual_cursor() - scroll;
        let row = y + 1;
        if active && !self.busy() && row >= body.y as i32 && row < body.bottom() as i32 {
            frame.set_cursor_position((caret as u16, row as u16));
        }
    }

    pub fn title(&self) -> String {
        match self.mode {
            Mode::Add => tr!("Aggiungi", "Add").into(),
            Mode::Templates => trf!("Carte · {}", "Cards · {}", self.templates.name),
            Mode::Edit => {
                let first = self
                    .fields
                    .first()
                    .map_or(String::new(), |f| f.text.plain());
                let first = first.split_whitespace().collect::<Vec<_>>().join(" ");
                trf!(
                    "Modifica · {}",
                    "Edit · {}",
                    super::common::truncate(&first, 40)
                )
            }
        }
    }

    /// Choose which card type to show (templates window).
    pub fn choose_card(&mut self) {
        let entries = self
            .templates
            .cards
            .iter()
            .enumerate()
            .map(|(i, name)| Entry::new(name.clone(), "", format!("card:{i}")))
            .collect();
        self.menu(Menu::new(tr!("Tipo di carta", "Card type"), entries));
    }
}

impl Drop for Editor {
    fn drop(&mut self) {
        let _ = self.stop_recording(false);
    }
}

const IMAGES: [&str; 9] = [
    "jpg", "jpeg", "png", "gif", "webp", "svg", "avif", "bmp", "tiff",
];
const SOUNDS: [&str; 12] = [
    "mp3", "wav", "ogg", "opus", "flac", "m4a", "aac", "oga", "mp4", "webm", "mkv", "3gp",
];

fn is_media(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        let e = e.to_ascii_lowercase();
        IMAGES.contains(&e.as_str()) || SOUNDS.contains(&e.as_str())
    })
}

fn hex(text: &str) -> Option<Color> {
    let part = |i: usize| u8::from_str_radix(text.get(i..i + 2)?, 16).ok();
    Some(Color::Rgb(part(1)?, part(3)?, part(5)?))
}
