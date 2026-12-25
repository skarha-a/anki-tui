//! Formatted text of a note field. The HTML is cut into tokens that keep their exact source,
//! so what is not touched is written back identical. Visible tokens are characters, line
//! breaks and pictures; tags have no width.

use ratatui::style::{Color, Modifier, Style};
use unicode_width::UnicodeWidthChar;

use super::face::{ACCENT, FAINT, ITALIC, LINE};

#[derive(Debug, Clone, PartialEq, Eq)]
enum Kind {
    Char(char),
    Break,
    Image(String),
    Rule,
    Open(String),
    Close(String),
    /// Comments, `<style>`, `<meta>`: kept, not shown.
    Hidden,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Token {
    kind: Kind,
    raw: String,
}

const VOID: [&str; 9] = [
    "br", "img", "hr", "meta", "input", "link", "wbr", "col", "source",
];
const BLOCKS: [&str; 30] = [
    "div",
    "p",
    "ul",
    "ol",
    "li",
    "table",
    "tbody",
    "thead",
    "tr",
    "td",
    "th",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "blockquote",
    "pre",
    "details",
    "summary",
    "section",
    "article",
    "center",
    "dl",
    "dt",
    "dd",
    "figure",
    "header",
    "footer",
];

const INLINE: [&str; 10] = [
    "b", "i", "u", "s", "sup", "sub", "span", "font", "strong", "em",
];

fn is_block(name: &str) -> bool {
    BLOCKS.contains(&name)
}

fn escape(c: char) -> String {
    match c {
        '&' => "&amp;".into(),
        '<' => "&lt;".into(),
        '>' => "&gt;".into(),
        '\u{a0}' => "&nbsp;".into(),
        c => c.to_string(),
    }
}

fn character(c: char) -> Token {
    Token {
        kind: Kind::Char(c),
        raw: escape(c),
    }
}

fn plain_token(c: char) -> Token {
    Token {
        kind: if c == '\n' {
            Kind::Break
        } else {
            Kind::Char(c)
        },
        raw: c.to_string(),
    }
}

fn tag(raw: &str) -> Token {
    let inner = raw.trim_start_matches('<').trim_end_matches('>');
    let closing = inner.starts_with('/');
    let name: String = inner
        .trim_start_matches('/')
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_lowercase();
    let kind = match name.as_str() {
        "br" => Kind::Break,
        "hr" => Kind::Rule,
        "img" => Kind::Image(attribute(raw, "src").unwrap_or_default()),
        _ if VOID.contains(&name.as_str()) || name.is_empty() => Kind::Hidden,
        _ if closing => Kind::Close(name),
        _ if inner.ends_with('/') => Kind::Hidden,
        _ => Kind::Open(name),
    };
    Token {
        kind,
        raw: raw.to_string(),
    }
}

/// Value of an attribute, without quotes.
fn attribute(raw: &str, name: &str) -> Option<String> {
    let lower = raw.to_ascii_lowercase();
    let mut from = 0;
    while let Some(at) = lower[from..].find(name) {
        let start = from + at;
        from = start + name.len();
        let before = lower[..start].chars().next_back()?;
        if !(before.is_whitespace() || before == '"' || before == '\'') {
            continue;
        }
        let rest = raw[from..].trim_start();
        let Some(rest) = rest.strip_prefix('=') else {
            continue;
        };
        let rest = rest.trim_start();
        let value = match rest.chars().next()? {
            quote @ ('"' | '\'') => rest[1..].split(quote).next()?,
            _ => rest.split([' ', '>', '\t', '\n']).next()?,
        };
        return Some(entities(value));
    }
    None
}

fn entity(name: &str) -> Option<char> {
    if let Some(number) = name.strip_prefix('#') {
        let code = match number.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16).ok()?,
            None => number.parse().ok()?,
        };
        return char::from_u32(code);
    }
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{a0}',
        "rarr" => '→',
        "larr" => '←',
        "uarr" => '↑',
        "darr" => '↓',
        "harr" => '↔',
        "times" => '×',
        "deg" => '°',
        "mdash" => '—',
        "ndash" => '–',
        "hellip" => '…',
        "bull" => '•',
        "middot" => '·',
        "laquo" => '«',
        "raquo" => '»',
        "egrave" => 'è',
        "eacute" => 'é',
        "agrave" => 'à',
        "ograve" => 'ò',
        "ugrave" => 'ù',
        "igrave" => 'ì',
        "alpha" => 'α',
        "beta" => 'β',
        "gamma" => 'γ',
        "delta" => 'δ',
        "micro" | "mu" => 'μ',
        "le" => '≤',
        "ge" => '≥',
        "plusmn" => '±',
        "lsquo" => '‘',
        "rsquo" => '’',
        "ldquo" => '“',
        "rdquo" => '”',
        _ => return None,
    })
}

fn entities(text: &str) -> String {
    tokenize(text)
        .into_iter()
        .filter_map(|t| match t.kind {
            Kind::Char(c) => Some(c),
            _ => None,
        })
        .collect()
}

fn tokenize(html: &str) -> Vec<Token> {
    let mut out = Vec::new();
    let mut rest = html;
    while let Some(first) = rest.chars().next() {
        let length = match first {
            '<' => {
                let next = rest[1..].chars().next().unwrap_or(' ');
                if rest.starts_with("<!--") {
                    let end = rest.find("-->").map_or(rest.len(), |i| i + 3);
                    out.push(Token {
                        kind: Kind::Hidden,
                        raw: rest[..end].into(),
                    });
                    end
                } else if next.is_ascii_alphabetic() || next == '/' || next == '!' {
                    match tag_end(rest) {
                        Some(mut end) => {
                            let mut token = tag(&rest[..end]);
                            if let Kind::Open(name) = &token.kind {
                                if name == "style" || name == "script" {
                                    let close = format!("</{name}");
                                    let after = rest[end..].to_ascii_lowercase();
                                    end = after
                                        .find(&close)
                                        .and_then(|i| {
                                            tag_end(&rest[end + i..]).map(|e| end + i + e)
                                        })
                                        .unwrap_or(rest.len());
                                    token = Token {
                                        kind: Kind::Hidden,
                                        raw: rest[..end].into(),
                                    };
                                }
                            }
                            out.push(token);
                            end
                        }
                        None => {
                            out.push(Token {
                                kind: Kind::Char('<'),
                                raw: "<".into(),
                            });
                            1
                        }
                    }
                } else {
                    out.push(Token {
                        kind: Kind::Char('<'),
                        raw: "<".into(),
                    });
                    1
                }
            }
            '&' => {
                let known = rest
                    .char_indices()
                    .take(12)
                    .find(|(_, c)| *c == ';')
                    .and_then(|(end, _)| entity(&rest[1..end]).map(|c| (c, end + 1)));
                let (c, end) = known.unwrap_or(('&', 1));
                out.push(Token {
                    kind: Kind::Char(c),
                    raw: rest[..end].into(),
                });
                end
            }
            c => {
                out.push(Token {
                    kind: Kind::Char(c),
                    raw: c.to_string(),
                });
                c.len_utf8()
            }
        };
        rest = &rest[length..];
    }
    out
}

/// End of the tag that starts here; `>` inside quotes does not count.
fn tag_end(text: &str) -> Option<usize> {
    let mut quote = None;
    for (i, c) in text.char_indices() {
        match (quote, c) {
            (None, '>') => return Some(i + 1),
            (None, '"' | '\'') if text[..i].trim_end().ends_with('=') => quote = Some(c),
            (Some(q), c) if c == q => quote = None,
            _ => {}
        }
    }
    None
}

fn join(tokens: &[Token]) -> String {
    tokens.iter().map(|t| t.raw.as_str()).collect()
}

fn css(raw: &str, property: &str) -> Option<String> {
    let style = attribute(raw, "style")?;
    style.split(';').find_map(|part| {
        let (name, value) = part.split_once(':')?;
        (name.trim().eq_ignore_ascii_case(property)).then(|| value.trim().to_ascii_lowercase())
    })
}

fn parse_color(text: &str) -> Option<Color> {
    let text = text.trim();
    if let Some(hex) = text.strip_prefix('#') {
        let hex = if hex.len() == 3 {
            hex.chars().flat_map(|c| [c, c]).collect()
        } else {
            hex.to_string()
        };
        let part = |i: usize| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok();
        return Some(Color::Rgb(part(0)?, part(2)?, part(4)?));
    }
    if let Some(inner) = text
        .strip_prefix("rgba(")
        .or_else(|| text.strip_prefix("rgb("))
    {
        let mut numbers = inner
            .trim_end_matches(')')
            .split(',')
            .map(|n| n.trim().parse::<f32>());
        let mut next = || numbers.next()?.ok();
        let (r, g, b, a) = (next()?, next()?, next()?, next().unwrap_or(1.0));
        return (a > 0.0).then_some(Color::Rgb(r as u8, g as u8, b as u8));
    }
    Some(match text {
        "red" => Color::Rgb(255, 0, 0),
        "blue" => Color::Rgb(90, 90, 255),
        "green" => Color::Rgb(0, 160, 0),
        "yellow" => Color::Rgb(255, 255, 0),
        "orange" => Color::Rgb(255, 165, 0),
        "white" => Color::Reset,
        _ => return None,
    })
}

/// Formats that a button switches on and off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Bold,
    Italic,
    Underline,
    Strike,
    Super,
    Sub,
    Color,
    Highlight,
}

pub const FORMATS: [Format; 8] = [
    Format::Bold,
    Format::Italic,
    Format::Underline,
    Format::Strike,
    Format::Super,
    Format::Sub,
    Format::Color,
    Format::Highlight,
];

impl Format {
    fn open(self, value: &str) -> String {
        match self {
            Format::Bold => "<b>".into(),
            Format::Italic => "<i>".into(),
            Format::Underline => "<u>".into(),
            Format::Strike => "<s>".into(),
            Format::Super => "<sup>".into(),
            Format::Sub => "<sub>".into(),
            Format::Color => format!("<span style=\"color: {value};\">"),
            Format::Highlight => format!("<span style=\"background-color: {value};\">"),
        }
    }

    fn close(self) -> String {
        let open = self.open("");
        let name: String = open[1..]
            .chars()
            .take_while(char::is_ascii_alphabetic)
            .collect();
        format!("</{name}>")
    }

    fn names(self) -> &'static [&'static str] {
        match self {
            Format::Bold => &["b", "strong"],
            Format::Italic => &["i", "em"],
            Format::Underline => &["u"],
            Format::Strike => &["s", "strike", "del"],
            Format::Super => &["sup"],
            Format::Sub => &["sub"],
            Format::Color | Format::Highlight => &[],
        }
    }

    fn property(self) -> &'static str {
        match self {
            Format::Bold => "font-weight",
            Format::Italic => "font-style",
            Format::Underline | Format::Strike => "text-decoration",
            Format::Super | Format::Sub => "vertical-align",
            Format::Color => "color",
            Format::Highlight => "background-color",
        }
    }

    fn given_by(self, name: &str, raw: &str) -> bool {
        if self.names().contains(&name) || (self == Format::Color && name == "font") {
            return true;
        }
        if is_block(name) {
            return false;
        }
        css(raw, self.property()).is_some_and(|value| match self {
            Format::Bold => value == "bold" || value.parse::<u32>().is_ok_and(|w| w >= 600),
            Format::Italic => value == "italic",
            Format::Underline => value.contains("underline"),
            Format::Strike => value.contains("line-through"),
            Format::Super => value == "super",
            Format::Sub => value == "sub",
            Format::Highlight => value != "transparent",
            Format::Color => true,
        })
    }

    /// The tag without this format; None when nothing is left of it.
    fn strip(self, name: &str, raw: &str) -> Option<String> {
        if self.names().contains(&name) || name == "font" {
            return None;
        }
        let style = attribute(raw, "style")?;
        let kept: Vec<&str> = style
            .split(';')
            .map(str::trim)
            .filter(|part| {
                let property = part.split(':').next().unwrap_or("").trim();
                !part.is_empty() && !property.eq_ignore_ascii_case(self.property())
            })
            .collect();
        (!kept.is_empty()).then(|| format!("<{name} style=\"{};\">", kept.join("; ")))
    }
}

#[derive(Debug, Clone)]
pub struct Cell {
    /// Position of the token, or None for what the editor adds (bullets).
    at: Option<usize>,
    pub text: String,
    pub style: Style,
    pub width: u16,
}

#[derive(Debug, Clone, Default)]
pub struct Row {
    pub cells: Vec<Cell>,
    /// Caret position after the last character, on the last row of a line.
    end: Option<usize>,
    /// Rows of the same line of text have the same number.
    line: usize,
    pub image: Option<String>,
    pub center: bool,
}

impl Row {
    pub fn width(&self) -> u16 {
        self.cells.iter().map(|c| c.width).sum()
    }
}

#[derive(Debug, Clone, Default)]
pub struct Layout {
    pub rows: Vec<Row>,
}

#[derive(Clone, Copy)]
struct Stop {
    at: usize,
    row: usize,
    x: u16,
}

impl Layout {
    fn stops(&self) -> Vec<Stop> {
        let mut out: Vec<Stop> = Vec::new();
        for (row, content) in self.rows.iter().enumerate() {
            let mut x = 0;
            for cell in &content.cells {
                if let Some(at) = cell.at {
                    out.push(Stop { at, row, x });
                }
                x += cell.width;
            }
            if let Some(at) = content.end {
                out.push(Stop { at, row, x });
            }
        }
        out
    }

    fn locate(&self, cursor: usize) -> Option<Stop> {
        let stops = self.stops();
        // Between a letter and a closed tag the caret shows where the next stop is.
        stops
            .iter()
            .find(|s| s.at >= cursor)
            .or(stops.last())
            .copied()
    }

    pub fn caret(&self, cursor: usize) -> (usize, u16) {
        self.locate(cursor).map_or((0, 0), |s| (s.row, s.x))
    }

    /// Caret position nearest to a point.
    pub fn at_point(&self, row: usize, x: u16) -> usize {
        let row = row.min(self.rows.len().saturating_sub(1));
        self.stops()
            .iter()
            .filter(|s| s.row == row)
            .min_by_key(|s| s.x.abs_diff(x))
            .or(self
                .stops()
                .iter()
                .min_by_key(|s| s.row.abs_diff(row))
                .copied()
                .as_ref())
            .map_or(0, |s| s.at)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Move {
    Left,
    Right,
    Up,
    Down,
    WordLeft,
    WordRight,
    Home,
    End,
    Start,
    Finish,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct State {
    tokens: Vec<Token>,
    cursor: usize,
}

#[derive(Debug, Clone, Default)]
pub struct Rich {
    tokens: Vec<Token>,
    pub cursor: usize,
    pub anchor: Option<usize>,
    /// Column kept while moving up and down.
    column: Option<u16>,
    /// Formats switched with nothing selected: they apply to the next letters.
    pending: Vec<(Format, bool, String)>,
    undo: Vec<State>,
    redo: Vec<State>,
    /// The last change was typing: more letters join the same undo step.
    typing: bool,
    /// Shows the source: every character stands for itself, no tags.
    source: bool,
}

impl Rich {
    pub fn new(html: &str) -> Self {
        let mut out = Self {
            tokens: tokenize(html),
            ..Self::default()
        };
        out.cursor = out.first_stop();
        out
    }

    /// Editor of the source itself: the HTML view, templates, CSS.
    pub fn source(text: &str) -> Self {
        Self {
            tokens: text.chars().map(plain_token).collect(),
            source: true,
            ..Self::default()
        }
    }

    fn token(&self, c: char) -> Token {
        if self.source {
            plain_token(c)
        } else {
            character(c)
        }
    }

    pub fn html(&self) -> String {
        join(&self.tokens)
    }

    fn first_stop(&self) -> usize {
        self.layout(10_000, None)
            .stops()
            .first()
            .map_or(0, |s| s.at)
    }

    pub fn is_empty(&self) -> bool {
        !self.tokens.iter().any(|t| {
            matches!(t.kind, Kind::Char(c) if !c.is_whitespace())
                || matches!(t.kind, Kind::Image(_))
        })
    }

    pub fn images(&self) -> Vec<String> {
        self.tokens
            .iter()
            .filter_map(|t| match &t.kind {
                Kind::Image(source) => Some(source.clone()),
                _ => None,
            })
            .collect()
    }

    pub fn plain(&self) -> String {
        self.layout(10_000, None)
            .rows
            .iter()
            .map(|row| {
                row.cells
                    .iter()
                    .map(|c| c.text.as_str())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    // -------------------------------------------------------------- layout

    /// Rows of at most `width` columns.
    pub fn layout(&self, width: u16, selection: Option<(usize, usize)>) -> Layout {
        let mut maker = Maker {
            width: width.max(8),
            rows: Vec::new(),
            row: Row::default(),
            line: 0,
            content: false,
            space: true,
            stack: Vec::new(),
        };
        let mut after_break = true;
        for (at, token) in self.tokens.iter().enumerate() {
            match &token.kind {
                Kind::Char(c) => {
                    if c.is_ascii_whitespace() && maker.space && !self.source {
                        continue; // HTML shows one space only
                    }
                    let mut style = maker.style();
                    if selection.is_some_and(|(a, b)| (a..b).contains(&at)) {
                        style = style.bg(Color::Rgb(0x4a, 0x2a, 0x34));
                    }
                    maker.char(at, *c, style);
                    after_break = false;
                }
                Kind::Break => {
                    maker.end_line(at);
                    after_break = true;
                }
                Kind::Image(source) => {
                    let selected = selection.is_some_and(|(a, b)| (a..b).contains(&at));
                    maker.alone(at, Some(source.clone()), selected);
                    after_break = false;
                }
                Kind::Rule => {
                    maker.alone(at, None, false);
                    after_break = false;
                }
                Kind::Open(name) => {
                    if is_block(name) {
                        if name == "td" || name == "th" {
                            if maker.content {
                                maker.decoration("  │  ", FAINT);
                            }
                        } else if maker.content {
                            maker.end_line(maker.after_last());
                            after_break = false;
                        }
                    }
                    maker.open(name, &token.raw);
                }
                Kind::Close(name) => {
                    if is_block(name) {
                        if name == "td" || name == "th" {
                            maker.empty_cell(at);
                        } else if maker.content {
                            let bullet_only = maker.row.cells.iter().all(|c| c.at.is_none());
                            maker.end_line(if bullet_only { at } else { maker.after_last() });
                        }
                        after_break = false;
                    }
                    maker.close(name);
                }
                Kind::Hidden => {}
            }
        }
        if maker.content {
            maker.end_line(maker.after_last_or(self.tokens.len()));
        } else if after_break || maker.rows.is_empty() {
            maker.end_line(self.tokens.len());
        }
        let mut layout = Layout { rows: maker.rows };
        color_clozes(&mut layout);
        layout
    }

    // -------------------------------------------------------------- moving

    pub fn selection(&self) -> Option<(usize, usize)> {
        let anchor = self.anchor?;
        (anchor != self.cursor).then(|| (anchor.min(self.cursor), anchor.max(self.cursor)))
    }

    pub fn select_all(&mut self) {
        let layout = self.layout(10_000, None);
        let stops = layout.stops();
        if let (Some(first), Some(last)) = (stops.first(), stops.last()) {
            self.anchor = Some(first.at);
            self.cursor = last.at;
        }
    }

    pub fn place(&mut self, at: usize, select: bool) {
        self.typing = false;
        self.pending.clear();
        self.column = None;
        if select {
            self.anchor.get_or_insert(self.cursor);
        } else {
            self.anchor = None;
        }
        self.cursor = at;
    }

    pub fn step(&mut self, step: Move, select: bool, width: u16) {
        let layout = self.layout(width, None);
        let stops = layout.stops();
        let Some(here) = layout.locate(self.cursor) else {
            return;
        };
        let index = stops
            .iter()
            .position(|s| s.at == here.at && s.row == here.row)
            .unwrap_or(0);
        if let (Some((a, b)), false, Move::Left | Move::Right) = (self.selection(), select, step) {
            self.place(if step == Move::Left { a } else { b }, false);
            return;
        }
        let letter = |i: usize| match self.tokens.get(stops[i].at).map(|t| &t.kind) {
            Some(Kind::Char(c)) => c.is_alphanumeric(),
            _ => false,
        };
        let column = self.column.unwrap_or(here.x);
        let target = match step {
            Move::Left => stops[index.saturating_sub(1)].at,
            Move::Right => stops[(index + 1).min(stops.len() - 1)].at,
            Move::WordLeft => {
                let mut i = index.saturating_sub(1);
                while i > 0 && !letter(i) {
                    i -= 1;
                }
                while i > 0 && letter(i - 1) {
                    i -= 1;
                }
                stops[i].at
            }
            Move::WordRight => {
                let mut i = index;
                while i + 1 < stops.len() && letter(i) {
                    i += 1;
                }
                while i + 1 < stops.len() && !letter(i) {
                    i += 1;
                }
                stops[i].at
            }
            Move::Up if here.row == 0 => stops[0].at,
            Move::Up => layout.at_point(here.row - 1, column),
            Move::Down if here.row + 1 >= layout.rows.len() => stops[stops.len() - 1].at,
            Move::Down => layout.at_point(here.row + 1, column),
            Move::Home => stops.iter().find(|s| s.row == here.row).map_or(0, |s| s.at),
            Move::End => stops
                .iter()
                .rev()
                .find(|s| s.row == here.row)
                .map_or(0, |s| s.at),
            Move::Start => stops[0].at,
            Move::Finish => stops[stops.len() - 1].at,
        };
        self.place(target, select);
        if matches!(step, Move::Up | Move::Down) {
            self.column = Some(column);
        }
    }

    pub fn select_word(&mut self, width: u16) {
        self.step(Move::Right, false, width);
        self.step(Move::WordLeft, false, width);
        let start = self.cursor;
        let layout = self.layout(width, None);
        let end = layout
            .stops()
            .iter()
            .filter(|s| s.at >= start)
            .find(|s| {
                !matches!(self.tokens.get(s.at).map(|t| &t.kind), Some(Kind::Char(c)) if c.is_alphanumeric())
            })
            .map_or(start, |s| s.at);
        self.anchor = Some(start);
        self.cursor = end;
    }

    // -------------------------------------------------------------- undo

    fn remember(&mut self, typing: bool) {
        if !(typing && self.typing) {
            self.undo.push(State {
                tokens: self.tokens.clone(),
                cursor: self.cursor,
            });
            if self.undo.len() > 300 {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
        self.typing = typing;
        self.column = None;
    }

    fn swap(&mut self, back: bool) -> bool {
        let state = if back {
            self.undo.pop()
        } else {
            self.redo.pop()
        };
        let Some(state) = state else {
            return false;
        };
        let now = State {
            tokens: std::mem::replace(&mut self.tokens, state.tokens),
            cursor: std::mem::replace(&mut self.cursor, state.cursor),
        };
        if back {
            self.redo.push(now);
        } else {
            self.undo.push(now);
        }
        self.anchor = None;
        self.typing = false;
        self.pending.clear();
        true
    }

    pub fn undo(&mut self) -> bool {
        self.swap(true)
    }

    pub fn redo(&mut self) -> bool {
        self.swap(false)
    }

    // -------------------------------------------------------------- editing

    /// For every tag, the position of its partner.
    fn pairs(&self) -> Vec<Option<usize>> {
        let mut out = vec![None; self.tokens.len()];
        let mut open: Vec<(usize, &str)> = Vec::new();
        for (i, token) in self.tokens.iter().enumerate() {
            match &token.kind {
                Kind::Open(name) => open.push((i, name)),
                Kind::Close(name) => {
                    if let Some(found) = open.iter().rposition(|(_, n)| n == name) {
                        let start = open[found].0;
                        open.truncate(found);
                        out[i] = Some(start);
                        out[start] = Some(i);
                    }
                }
                _ => {}
            }
        }
        out
    }

    /// Tags open at this position, outermost first.
    fn ancestors(&self, at: usize) -> Vec<usize> {
        let pairs = self.pairs();
        (0..at.min(self.tokens.len()))
            .filter(|&i| {
                matches!(self.tokens[i].kind, Kind::Open(_))
                    && pairs[i].is_some_and(|end| end >= at)
            })
            .collect()
    }

    fn name(&self, at: usize) -> &str {
        match &self.tokens[at].kind {
            Kind::Open(name) | Kind::Close(name) => name,
            _ => "",
        }
    }

    fn insert_tokens(&mut self, at: usize, tokens: Vec<Token>) {
        self.tokens.splice(at..at, tokens);
    }

    pub fn insert_char(&mut self, c: char) {
        self.remember(c != ' ');
        self.delete_selected();
        self.apply_pending();
        // Spaces that HTML would swallow.
        let near = |i: Option<usize>| {
            i.and_then(|i| self.tokens.get(i))
                .is_some_and(|t| matches!(t.kind, Kind::Char(c) if c.is_ascii_whitespace()))
        };
        let line_start = {
            let layout = self.layout(10_000, None);
            layout.locate(self.cursor).is_none_or(|s| s.x == 0)
        };
        let c = if c == ' '
            && !self.source
            && (line_start || near(self.cursor.checked_sub(1)) || near(Some(self.cursor)))
        {
            '\u{a0}'
        } else {
            c
        };
        self.insert_tokens(self.cursor, vec![self.token(c)]);
        self.cursor += 1;
        self.remove_empty(&INLINE);
    }

    fn apply_pending(&mut self) {
        for (format, on, value) in std::mem::take(&mut self.pending) {
            if on {
                let pair = vec![tag(&format.open(&value)), tag(&format.close())];
                self.insert_tokens(self.cursor, pair);
                self.cursor += 1;
            } else {
                self.cursor = self.split_out(self.cursor, self.cursor, &[format]);
            }
        }
    }

    /// Text from outside: line breaks become `<br>`.
    pub fn insert_text(&mut self, text: &str) {
        self.remember(false);
        self.delete_selected();
        if self.source {
            let tokens: Vec<Token> = text.replace('\r', "").chars().map(plain_token).collect();
            let count = tokens.len();
            self.insert_tokens(self.cursor, tokens);
            self.cursor += count;
            return;
        }
        let mut tokens = Vec::new();
        let mut last = '\n';
        for c in text.replace("\r\n", "\n").replace('\r', "\n").chars() {
            match c {
                '\n' => tokens.push(tag("<br>")),
                '\t' => tokens.extend([character('\u{a0}'), character(' ')]),
                ' ' if last == ' ' || last == '\n' => tokens.push(character('\u{a0}')),
                c if c.is_control() => {}
                c => tokens.push(character(c)),
            }
            last = c;
        }
        let count = tokens.len();
        self.insert_tokens(self.cursor, tokens);
        self.cursor += count;
    }

    pub fn insert_html(&mut self, html: &str) {
        if self.source {
            return self.insert_text(html);
        }
        self.remember(false);
        self.delete_selected();
        let tokens = tokenize(html);
        let count = tokens.len();
        self.insert_tokens(self.cursor, tokens);
        self.cursor += count;
    }

    pub fn enter(&mut self) {
        self.remember(false);
        self.delete_selected();
        if self.source {
            self.insert_tokens(self.cursor, vec![plain_token('\n')]);
            self.cursor += 1;
            return;
        }
        let ancestors = self.ancestors(self.cursor);
        let item = ancestors.iter().rposition(|&i| self.name(i) == "li");
        if let Some(level) = item {
            let start = ancestors[level];
            let end = self.pairs()[start].unwrap_or(self.tokens.len());
            let blank = !self.tokens[start..end].iter().any(|t| {
                matches!(t.kind, Kind::Char(c) if !c.is_ascii_whitespace())
                    || matches!(t.kind, Kind::Image(_))
            });
            if blank {
                // Enter on an empty item leaves the list.
                self.tokens.drain(start..=end.min(self.tokens.len() - 1));
                let at = self.outside_list(start);
                self.insert_tokens(at, vec![tag("<div>"), tag("<br>"), tag("</div>")]);
                self.cursor = at + 1;
                self.remove_empty_lists();
                return;
            }
            let inner = &ancestors[level + 1..];
            let mut new: Vec<Token> = Vec::new();
            for &i in inner.iter().rev() {
                new.push(tag(&format!("</{}>", self.name(i))));
            }
            new.push(tag("</li>"));
            new.push(tag("<li>"));
            for &i in inner {
                new.push(self.tokens[i].clone());
            }
            let count = new.len();
            self.insert_tokens(self.cursor, new);
            self.cursor += count;
            return;
        }
        // A last <br> is not shown inside a block: two are needed.
        let visible_after = self.tokens[self.cursor..]
            .iter()
            .find(|t| match &t.kind {
                Kind::Char(c) => !c.is_ascii_whitespace(),
                Kind::Hidden => false,
                Kind::Open(name) | Kind::Close(name) => is_block(name),
                _ => true,
            })
            .map(|t| !matches!(t.kind, Kind::Open(_) | Kind::Close(_)));
        let mut new = vec![tag("<br>")];
        if visible_after == Some(false) {
            new.push(tag("<br>"));
        }
        self.insert_tokens(self.cursor, new);
        self.cursor += 1;
    }

    /// Position right after the outermost list that contains `at`.
    fn outside_list(&self, at: usize) -> usize {
        let pairs = self.pairs();
        self.ancestors(at)
            .into_iter()
            .find(|&i| matches!(self.name(i), "ul" | "ol"))
            .and_then(|i| pairs[i])
            .map_or(at, |end| end + 1)
    }

    fn remove_empty_lists(&mut self) {
        self.remove_empty(&["ul", "ol"]);
    }

    /// Drop elements of these kinds with nothing inside, keeping the caret where it is.
    fn remove_empty(&mut self, names: &[&str]) {
        loop {
            let pairs = self.pairs();
            let empty = (0..self.tokens.len()).find_map(|i| {
                let end = pairs[i].filter(|&end| end > i)?;
                (names.contains(&self.name(i))
                    && self.tokens[i + 1..end].iter().all(|t| {
                        is_block(self.name(i))
                            && matches!(t.kind, Kind::Char(c) if c.is_ascii_whitespace())
                    }))
                .then_some((i, end))
            });
            let Some((start, end)) = empty else {
                return;
            };
            self.tokens.drain(start..=end);
            if self.cursor > end {
                self.cursor -= end + 1 - start;
            } else if self.cursor > start {
                self.cursor = start;
            }
        }
    }

    pub fn backspace(&mut self, word: bool) {
        if self.selection().is_some() {
            self.remember(false);
            self.delete_selected();
            return;
        }
        if word {
            self.step(Move::WordLeft, true, 10_000);
            return self.backspace(false);
        }
        let layout = self.layout(10_000, None);
        let Some(here) = layout.locate(self.cursor) else {
            return;
        };
        let line = layout.rows[here.row].line;
        // The letter before the caret, on the same line.
        let before = layout
            .rows
            .iter()
            .filter(|r| r.line == line)
            .flat_map(|r| r.cells.iter().filter_map(|c| c.at))
            .filter(|&at| at < self.cursor && !matches!(self.tokens[at].kind, Kind::Close(_)))
            .max();
        if let Some(at) = before {
            // Cells of a table stay apart.
            if (at..self.cursor).any(|i| matches!(self.name(i), "td" | "th")) {
                return;
            }
            self.remember(true);
            self.tokens.remove(at);
            self.cursor = at;
            self.remove_empty(&INLINE);
            return;
        }
        if line == 0 {
            // At the very start of a list: the item becomes ordinary text.
            if self.in_list() {
                self.toggle_list("ul");
            }
            return;
        }
        self.remember(false);
        self.join_with_previous(line);
    }

    pub fn delete(&mut self) {
        if self.selection().is_some() {
            return self.backspace(false);
        }
        let before = self.cursor;
        let html = self.html();
        self.step(Move::Right, false, 10_000);
        let layout = self.layout(10_000, None);
        // The caret did not move: end of the text.
        if layout.locate(before).map(|s| s.at) == layout.locate(self.cursor).map(|s| s.at)
            && self.html() == html
        {
            self.cursor = before;
            return;
        }
        self.backspace(false);
    }

    /// Lines of text: (first token, position after the last one, tokens shown).
    fn lines(&self) -> Vec<(usize, usize, Vec<usize>)> {
        let layout = self.layout(10_000, None);
        let mut out: Vec<(usize, usize, Vec<usize>)> = Vec::new();
        for row in &layout.rows {
            let cells: Vec<usize> = row.cells.iter().filter_map(|c| c.at).collect();
            if out.len() <= row.line {
                let start = cells.first().copied().or(row.end).unwrap_or(0);
                out.push((start, start, Vec::new()));
            }
            let entry = &mut out[row.line];
            entry.2.extend(cells);
            if let Some(end) = row.end {
                entry.1 = end;
            }
        }
        out
    }

    fn join_with_previous(&mut self, line: usize) {
        let lines = self.lines();
        let (Some(previous), Some(current)) = (lines.get(line - 1), lines.get(line)) else {
            return;
        };
        let (target, start, end) = (previous.1, current.0, current.1);
        // Two lines divided by a <br> only: take it away.
        let between = &self.tokens[target..start];
        let blocks = between
            .iter()
            .any(|t| matches!(&t.kind, Kind::Open(n) | Kind::Close(n) if is_block(n)));
        if let (false, Some(at)) = (blocks, between.iter().position(|t| t.kind == Kind::Break)) {
            self.tokens.remove(target + at);
            self.cursor = target;
            return;
        }
        // Otherwise the line moves to the end of the one before.
        let pairs = self.pairs();
        let mut stop = end;
        if matches!(self.tokens.get(end).map(|t| &t.kind), Some(Kind::Break)) {
            stop = end + 1;
        }
        let mut moved = Vec::new();
        let mut kept = Vec::new();
        for at in start..stop {
            let whole = match &self.tokens[at].kind {
                Kind::Open(name) | Kind::Close(name) => {
                    !is_block(name) && pairs[at].is_some_and(|p| (start..stop).contains(&p))
                }
                _ => true,
            };
            let token = self.tokens[at].clone();
            if at >= end {
                continue; // the <br> that closed the line
            }
            if whole {
                moved.push(token);
            } else {
                kept.push(token);
            }
        }
        self.tokens.splice(start..stop, kept);
        // The line before could end with a <br> of its own.
        if matches!(self.tokens.get(target).map(|t| &t.kind), Some(Kind::Break)) {
            self.tokens.remove(target);
        }
        self.insert_tokens(target, moved);
        self.cursor = target;
        self.remove_empty(&[
            "li",
            "ul",
            "ol",
            "div",
            "p",
            "b",
            "i",
            "u",
            "span",
            "font",
            "tr",
            "table",
            "tbody",
            "blockquote",
        ]);
    }

    fn delete_selected(&mut self) {
        let Some((a, b)) = self.selection() else {
            self.anchor = None;
            return;
        };
        self.anchor = None;
        let lines = self.lines();
        let line_of = |at: usize| lines.iter().rposition(|l| l.0 <= at).unwrap_or(0);
        let several = line_of(a) != line_of(b);
        let pairs = self.pairs();
        let mut keep = Vec::new();
        for at in a..b {
            let drop = match &self.tokens[at].kind {
                Kind::Open(_) | Kind::Close(_) => pairs[at].is_none_or(|p| (a..b).contains(&p)),
                _ => true,
            };
            if !drop {
                keep.push(self.tokens[at].clone());
            }
        }
        let blocks_left = keep
            .iter()
            .any(|t| matches!(&t.kind, Kind::Open(n) | Kind::Close(n) if is_block(n)));
        self.tokens.splice(a..b, keep);
        self.cursor = a;
        if several && blocks_left {
            // What is left of the last line follows the caret.
            let lines = self.lines();
            if let Some(line) = lines.iter().position(|l| l.0 > a).filter(|&l| l > 0) {
                if lines[line - 1].1 <= a || lines[line - 1].2.is_empty() {
                    self.join_with_previous(line);
                }
            }
        }
        self.remove_empty(&INLINE);
    }

    pub fn delete_selection(&mut self) {
        if self.selection().is_some() {
            self.remember(false);
            self.delete_selected();
        }
    }

    /// HTML and plain text of the selection.
    pub fn copy(&self) -> Option<(String, String)> {
        let (a, b) = self.selection()?;
        if self.source {
            let text = join(&self.tokens[a..b]);
            return Some((text.clone(), text));
        }
        let pairs = self.pairs();
        // Formats that start before the selection come along.
        let inline: Vec<usize> = self
            .ancestors(a)
            .into_iter()
            .filter(|&i| !is_block(self.name(i)))
            .collect();
        let mut part: Vec<Token> = inline.iter().map(|&i| self.tokens[i].clone()).collect();
        let mut open: Vec<String> = inline.iter().map(|&i| self.name(i).to_string()).collect();
        for at in a..b {
            match &self.tokens[at].kind {
                Kind::Open(name) if pairs[at].is_some() => open.push(name.clone()),
                Kind::Open(_) => continue,
                Kind::Close(name) => match open.iter().rposition(|n| n == name) {
                    Some(found) => {
                        open.remove(found);
                    }
                    None => continue,
                },
                _ => {}
            }
            part.push(self.tokens[at].clone());
        }
        for name in open.iter().rev() {
            part.push(tag(&format!("</{name}>")));
        }
        let html = join(&part);
        let plain = Rich::new(&html).plain();
        Some((html, plain))
    }

    // -------------------------------------------------------------- formats

    fn format_at(&self, at: usize, format: Format) -> bool {
        self.ancestors(at)
            .into_iter()
            .any(|i| format.given_by(self.name(i), &self.tokens[i].raw))
    }

    /// Is this format on, for the buttons.
    pub fn has(&self, format: Format) -> bool {
        if let Some((_, on, _)) = self.pending.iter().find(|p| p.0 == format) {
            return *on;
        }
        match self.selection() {
            Some((a, b)) => {
                let mut letters = (a..b)
                    .filter(|&i| matches!(self.tokens[i].kind, Kind::Char(c) if !c.is_whitespace()))
                    .peekable();
                letters.peek().is_some() && letters.all(|i| self.format_at(i, format))
            }
            None => self.format_at(self.cursor, format),
        }
    }

    pub fn toggle(&mut self, format: Format, value: &str) {
        let color = matches!(format, Format::Color | Format::Highlight);
        let on = color || !self.has(format);
        let Some((a, b)) = self.selection() else {
            self.pending.retain(|p| p.0 != format);
            if color && self.format_at(self.cursor, format) {
                self.pending.push((format, false, String::new()));
            }
            if color || self.format_at(self.cursor, format) != on {
                self.pending.push((format, on, value.into()));
            }
            return;
        };
        self.remember(false);
        let mut end = b;
        if color || !on {
            end = self.split_range(a, b, &[format]);
        }
        if on {
            end = self.wrap(self.selection_start(a), end, format, value);
        }
        self.reselect(a, end);
    }

    fn selection_start(&self, a: usize) -> usize {
        a.min(self.tokens.len())
    }

    pub fn clear_formats(&mut self) {
        if self.source {
            return;
        }
        let Some((a, b)) = self.selection() else {
            return;
        };
        self.remember(false);
        let end = self.split_range(a, b, &FORMATS);
        self.reselect(a, end);
    }

    fn reselect(&mut self, a: usize, b: usize) {
        self.anchor = Some(a);
        self.cursor = b;
        self.remove_empty_inline(a, b);
    }

    fn remove_empty_inline(&mut self, a: usize, b: usize) {
        let mut end = b;
        loop {
            let found = (0..self.tokens.len().saturating_sub(1)).find(|&i| {
                matches!((&self.tokens[i].kind, &self.tokens[i + 1].kind),
                    (Kind::Open(x), Kind::Close(y)) if x == y && !is_block(x))
            });
            let Some(at) = found else {
                break;
            };
            self.tokens.drain(at..at + 2);
            if at < end {
                end -= 2.min(end - at);
            }
            if at < a {
                // Only possible right before the selection: nothing visible moves.
                self.anchor = self.anchor.map(|x| x.saturating_sub(2));
            }
        }
        self.cursor = end.min(self.tokens.len());
    }

    /// Runs of tokens without tags inside [a, b).
    fn runs(&self, a: usize, b: usize) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        let mut start = None;
        for at in a..=b {
            let inside = at < b
                && matches!(
                    self.tokens[at].kind,
                    Kind::Char(_) | Kind::Image(_) | Kind::Hidden
                );
            match (inside, start) {
                (true, None) => start = Some(at),
                (false, Some(from)) => {
                    let blank = self.tokens[from..at]
                        .iter()
                        .all(|t| matches!(t.kind, Kind::Char('\n' | '\r' | '\t') | Kind::Hidden));
                    if !blank {
                        out.push((from, at));
                    }
                    start = None;
                }
                _ => {}
            }
        }
        out
    }

    fn wrap(&mut self, a: usize, b: usize, format: Format, value: &str) -> usize {
        let mut end = b;
        for (from, to) in self.runs(a, b).into_iter().rev() {
            if self.format_at(from, format) {
                continue;
            }
            self.insert_tokens(to, vec![tag(&format.close())]);
            self.insert_tokens(from, vec![tag(&format.open(value))]);
            end += 2;
        }
        end
    }

    fn split_range(&mut self, a: usize, b: usize, formats: &[Format]) -> usize {
        let mut end = b;
        for (from, to) in self.runs(a, b).into_iter().rev() {
            let before = self.tokens.len();
            self.split_out(from, to, formats);
            end += self.tokens.len() - before;
        }
        end
    }

    /// Take [from, to) out of the elements that give these formats: they are closed before
    /// and opened again after. Returns where the content starts now.
    fn split_out(&mut self, from: usize, to: usize, formats: &[Format]) -> usize {
        let ancestors = self.ancestors(from);
        let gives = |i: usize| {
            formats
                .iter()
                .any(|f| f.given_by(self.name(i), &self.tokens[i].raw))
        };
        let Some(level) = ancestors.iter().position(|&i| gives(i)) else {
            return from;
        };
        let chain = &ancestors[level..];
        if chain.iter().any(|&i| is_block(self.name(i))) {
            return from; // formats around whole blocks stay
        }
        let closed: Vec<Token> = chain
            .iter()
            .rev()
            .map(|&i| tag(&format!("</{}>", self.name(i))))
            .collect();
        let opened: Vec<Token> = chain.iter().map(|&i| self.tokens[i].clone()).collect();
        let mut inside = Vec::new();
        for &i in chain {
            let name = self.name(i).to_string();
            let mut raw = Some(self.tokens[i].raw.clone());
            for format in formats {
                raw = raw.and_then(|r| {
                    if format.given_by(&name, &r) {
                        format.strip(&name, &r)
                    } else {
                        Some(r)
                    }
                });
            }
            inside.extend(raw.map(|r| tag(&r)));
        }
        let inside_closed: Vec<Token> = inside
            .iter()
            .rev()
            .map(|t| match &t.kind {
                Kind::Open(name) => tag(&format!("</{name}>")),
                _ => t.clone(),
            })
            .collect();
        let mut after = inside_closed;
        after.extend(opened);
        let mut before = closed;
        before.extend(inside);
        let shift = before.len();
        self.insert_tokens(to, after);
        self.insert_tokens(from, before);
        from + shift
    }

    /// Put text around the selection (cloze, formulas); the caret stays inside.
    pub fn surround(&mut self, before: &str, after: &str) {
        self.remember(false);
        let (a, b) = self.selection().unwrap_or((self.cursor, self.cursor));
        let text = |s: &str| s.chars().map(|c| self.token(c)).collect::<Vec<_>>();
        let (start, end) = (text(before), text(after));
        let shift = start.len();
        self.insert_tokens(b, end);
        self.insert_tokens(a, start);
        self.anchor = None;
        self.cursor = b + shift;
    }

    // -------------------------------------------------------------- blocks

    pub fn in_list(&self) -> bool {
        self.ancestors(self.cursor)
            .iter()
            .any(|&i| self.name(i) == "li")
    }

    /// Lines of the selection become a list, or go back to ordinary lines.
    pub fn toggle_list(&mut self, kind: &str) {
        self.remember(false);
        let pairs = self.pairs();
        let list = self
            .ancestors(self.cursor)
            .into_iter()
            .rev()
            .find(|&i| matches!(self.name(i), "ul" | "ol"));
        if let Some(start) = list {
            let Some(end) = pairs[start] else {
                return;
            };
            if self.name(start) != kind {
                // Bullets to numbers, or the other way round.
                self.tokens[start] = tag(&format!("<{kind}>"));
                self.tokens[end] = tag(&format!("</{kind}>"));
                return;
            }
            // <li> of this list become <div>.
            let depth_items: Vec<usize> = (start + 1..end)
                .filter(|&i| {
                    self.name(i) == "li"
                        && matches!(self.tokens[i].kind, Kind::Open(_))
                        && self
                            .ancestors(i)
                            .into_iter()
                            .rev()
                            .find(|&p| matches!(self.name(p), "ul" | "ol"))
                            == Some(start)
                })
                .collect();
            for i in depth_items {
                if let Some(close) = pairs[i] {
                    self.tokens[i] = tag("<div>");
                    self.tokens[close] = tag("</div>");
                }
            }
            self.tokens.remove(end);
            self.tokens.remove(start);
            let shift = |at: usize| at - usize::from(at > start) - usize::from(at > end);
            self.cursor = shift(self.cursor);
            self.anchor = self.anchor.map(shift);
            return;
        }
        self.wrap_lines(&format!("<{kind}>"), &format!("</{kind}>"), true);
    }

    /// Align the lines of the selection; None: back to the left.
    pub fn align(&mut self, value: Option<&str>) {
        self.remember(false);
        let blocks: Vec<usize> = self
            .ancestors(self.cursor)
            .into_iter()
            .filter(|&i| css(&self.tokens[i].raw, "text-align").is_some())
            .collect();
        let pairs = self.pairs();
        if let Some(&start) = blocks.last() {
            match (value, pairs[start]) {
                (Some(value), _) => {
                    let name = self.name(start).to_string();
                    self.tokens[start] = tag(&format!("<{name} style=\"text-align: {value};\">"));
                }
                (None, Some(_)) => {
                    let name = self.name(start).to_string();
                    self.tokens[start] = tag(&format!("<{name}>"));
                }
                _ => {}
            }
            return;
        }
        if let Some(value) = value {
            self.wrap_lines(
                &format!("<div style=\"text-align: {value};\">"),
                "</div>",
                false,
            );
        }
    }

    pub fn indent(&mut self) {
        self.remember(false);
        self.wrap_lines("<blockquote>", "</blockquote>", false);
    }

    pub fn outdent(&mut self) {
        let pairs = self.pairs();
        let found = self
            .ancestors(self.cursor)
            .into_iter()
            .rev()
            .find(|&i| self.name(i) == "blockquote");
        if let Some((start, end)) = found.and_then(|s| pairs[s].map(|e| (s, e))) {
            self.remember(false);
            self.tokens[start] = tag("<div>");
            self.tokens[end] = tag("</div>");
        }
    }

    /// Put the lines touched by the selection inside a block.
    fn wrap_lines(&mut self, open: &str, close: &str, items: bool) {
        let (a, b) = self.selection().unwrap_or((self.cursor, self.cursor));
        let lines = self.lines();
        let touched: Vec<_> = lines
            .iter()
            .enumerate()
            .filter(|(i, l)| {
                let next = lines.get(i + 1).map_or(usize::MAX, |n| n.0);
                l.0 <= b && a < next && (l.1 >= a)
            })
            .map(|(_, l)| (l.0, l.1))
            .collect();
        let Some((&first, &last)) = touched.first().zip(touched.last()) else {
            return;
        };
        // Keep tags balanced: grow over the elements that are cut.
        let pairs = self.pairs();
        let (mut start, mut end) = (first.0, last.1);
        loop {
            let grown = (start..end).find_map(|i| pairs[i].filter(|p| !(start..end).contains(p)));
            match grown {
                Some(p) if p < start => start = p,
                Some(p) => end = p + 1,
                None => break,
            }
        }
        let inner: Vec<Token> = self.tokens[start..end].to_vec();
        let mut stop = end;
        if matches!(self.tokens.get(end).map(|t| &t.kind), Some(Kind::Break)) {
            stop += 1;
        }
        let part = Rich {
            tokens: inner,
            ..Rich::default()
        };
        let mut new = vec![tag(open)];
        if items {
            // One item per line, with the content of each line.
            for (from, to, _) in part.lines() {
                let pairs = part.pairs();
                new.push(tag("<li>"));
                new.extend((from..to).filter_map(|i| {
                    let whole = match &part.tokens[i].kind {
                        Kind::Open(n) | Kind::Close(n) => {
                            !is_block(n) && pairs[i].is_some_and(|p| (from..to).contains(&p))
                        }
                        Kind::Break => false,
                        _ => true,
                    };
                    whole.then(|| part.tokens[i].clone())
                }));
                new.push(tag("</li>"));
            }
        } else if part.lines().iter().all(|l| l.2.is_empty()) {
            new.push(tag("<br>"));
        } else {
            new.extend(part.tokens);
        }
        new.push(tag(close));
        let count = new.len();
        self.tokens.splice(start..stop, new);
        self.anchor = None;
        // End of the last wrapped line.
        let lines = self.lines();
        self.cursor = lines
            .iter()
            .filter(|l| l.1 < start + count)
            .map(|l| l.1)
            .next_back()
            .unwrap_or(start + 1);
    }
}

struct Maker {
    width: u16,
    rows: Vec<Row>,
    row: Row,
    line: usize,
    /// Something is on the current line.
    content: bool,
    /// The next space would not be shown.
    space: bool,
    stack: Vec<(String, String, u32)>,
}

impl Maker {
    fn style(&self) -> Style {
        let mut style = Style::default();
        for (name, raw, _) in &self.stack {
            for format in FORMATS {
                if !format.given_by(name, raw) {
                    continue;
                }
                style = match format {
                    Format::Bold => style.add_modifier(Modifier::BOLD),
                    Format::Italic => style.fg(ITALIC).add_modifier(Modifier::ITALIC),
                    Format::Underline => style.add_modifier(Modifier::UNDERLINED),
                    Format::Strike => style.add_modifier(Modifier::CROSSED_OUT),
                    Format::Super | Format::Sub => style.fg(ACCENT),
                    Format::Color => {
                        let value = css(raw, "color").or_else(|| attribute(raw, "color"));
                        value
                            .and_then(|v| parse_color(&v))
                            .map_or(style, |c| style.fg(c))
                    }
                    Format::Highlight => css(raw, "background-color")
                        .and_then(|v| parse_color(&v))
                        .map_or(style, |c| style.bg(c).fg(Color::Black)),
                };
            }
            if name == "a" {
                style = style.add_modifier(Modifier::UNDERLINED);
            }
            if name.len() == 2 && name.starts_with('h') || name == "summary" || name == "th" {
                style = style.add_modifier(Modifier::BOLD);
            }
        }
        style
    }

    fn lifted(&self, c: char) -> char {
        let inside = |format: Format| {
            self.stack
                .iter()
                .any(|(name, raw, _)| format.given_by(name, raw))
        };
        let table = if inside(Format::Super) {
            "⁰¹²³⁴⁵⁶⁷⁸⁹⁺⁻"
        } else if inside(Format::Sub) {
            "₀₁₂₃₄₅₆₇₈₉₊₋"
        } else {
            return c;
        };
        "0123456789+-"
            .find(c)
            .and_then(|i| table.chars().nth(i))
            .unwrap_or(c)
    }

    fn char(&mut self, at: usize, c: char, style: Style) {
        self.space = c.is_ascii_whitespace();
        self.content = true;
        let shown = match c {
            '\n' | '\t' | '\r' | '\u{a0}' => ' ',
            c => self.lifted(c),
        };
        let width = UnicodeWidthChar::width(shown).unwrap_or(0) as u16;
        self.row.cells.push(Cell {
            at: Some(at),
            text: shown.to_string(),
            style,
            width,
        });
        if self.row.width() > self.width {
            self.wrap();
        }
    }

    /// Move the last word to a new row.
    fn wrap(&mut self) {
        let cells = &self.row.cells;
        let decorations = cells.iter().take_while(|c| c.at.is_none()).count();
        let cut = cells
            .iter()
            .rposition(|c| c.text == " ")
            .map(|i| i + 1)
            .filter(|&i| i > decorations && i < cells.len())
            .unwrap_or(cells.len() - 1)
            .max(1);
        let rest = self.row.cells.split_off(cut);
        let indent: u16 = self.row.cells[..decorations.min(cut)]
            .iter()
            .map(|c| c.width)
            .sum();
        let row = std::mem::take(&mut self.row);
        self.push(row);
        if indent > 0 {
            self.decoration(&" ".repeat(indent.min(self.width / 2) as usize), LINE);
        }
        self.row.cells.extend(rest);
    }

    fn push(&mut self, mut row: Row) {
        row.line = self.line;
        row.center = self.stack.iter().any(|(name, raw, _)| {
            name == "center" || css(raw, "text-align").is_some_and(|v| v == "center")
        });
        self.rows.push(row);
    }

    fn decoration(&mut self, text: &str, color: Color) {
        self.row.cells.push(Cell {
            at: None,
            text: text.into(),
            style: Style::default().fg(color),
            width: text.chars().count() as u16,
        });
    }

    fn after_last(&self) -> usize {
        self.after_last_or(0)
    }

    fn after_last_or(&self, default: usize) -> usize {
        self.row
            .cells
            .iter()
            .rev()
            .find_map(|c| c.at)
            .or(self
                .rows
                .iter()
                .rev()
                .take_while(|r| r.line == self.line)
                .find_map(|r| r.cells.last().and_then(|c| c.at)))
            .map_or(default, |at| at + 1)
    }

    fn end_line(&mut self, end: usize) {
        let mut row = std::mem::take(&mut self.row);
        row.end = Some(end);
        self.push(row);
        self.line += 1;
        self.content = false;
        self.space = true;
    }

    /// A picture or a rule, on its own row.
    fn alone(&mut self, at: usize, image: Option<String>, selected: bool) {
        if !self.row.cells.is_empty() {
            let row = std::mem::take(&mut self.row);
            self.push(row);
        }
        let mut style = Style::default().fg(FAINT);
        if selected {
            style = style.bg(Color::Rgb(0x4a, 0x2a, 0x34));
        }
        let row = Row {
            cells: vec![Cell {
                at: Some(at),
                text: if image.is_some() {
                    String::new()
                } else {
                    "─".repeat(self.width.min(60) as usize)
                },
                style,
                width: 1,
            }],
            image,
            ..Row::default()
        };
        self.push(row);
        self.content = true;
        self.space = true;
    }

    fn empty_cell(&mut self, at: usize) {
        if self.row.cells.last().is_none_or(|c| c.at.is_none()) {
            self.row.cells.push(Cell {
                at: Some(at),
                text: " ".into(),
                style: Style::default(),
                width: 1,
            });
            self.content = true;
        }
    }

    fn open(&mut self, name: &str, raw: &str) {
        let depth = self
            .stack
            .iter()
            .filter(|(n, _, _)| matches!(n.as_str(), "ul" | "ol" | "blockquote"))
            .count();
        if name == "li" {
            let mut mark = "• ".to_string();
            if let Some((list, _, count)) = self
                .stack
                .iter_mut()
                .rev()
                .find(|(n, _, _)| n == "ul" || n == "ol")
            {
                *count += 1;
                if list == "ol" {
                    mark = format!("{count}. ");
                }
            }
            let indent = "  ".repeat(depth.saturating_sub(1));
            self.decoration(&format!("{indent}{mark}"), ACCENT);
            self.content = true;
        } else if name == "summary" {
            self.decoration("▾ ", ACCENT);
        } else if depth > 0 && matches!(name, "div" | "p") && self.row.cells.is_empty() {
            let quoted = self.stack.iter().any(|(n, _, _)| n == "blockquote");
            if quoted {
                self.decoration(&"  ".repeat(depth), LINE);
            }
        }
        self.stack.push((name.into(), raw.into(), 0));
    }

    fn close(&mut self, name: &str) {
        if let Some(found) = self.stack.iter().rposition(|(n, _, _)| n == name) {
            self.stack.truncate(found);
        }
    }
}

/// `{{c1::` and `}}` in the accent colour, so that the clozes stand out.
fn color_clozes(layout: &mut Layout) {
    let mut cells: Vec<&mut Cell> = layout
        .rows
        .iter_mut()
        .flat_map(|r| r.cells.iter_mut())
        .filter(|c| c.at.is_some())
        .collect();
    let text: Vec<char> = cells
        .iter()
        .map(|c| c.text.chars().next().unwrap_or(' '))
        .collect();
    let mut depth = 0;
    let mut i = 0;
    while i < text.len() {
        let mut length = 0;
        if text[i..].starts_with(&['{', '{', 'c']) {
            let digits = text[i + 3..]
                .iter()
                .take_while(|c| c.is_ascii_digit())
                .count();
            if digits > 0 && text[i + 3 + digits..].starts_with(&[':', ':']) {
                length = 5 + digits;
                depth += 1;
            }
        } else if depth > 0 && text[i..].starts_with(&['}', '}']) {
            length = 2;
            depth -= 1;
        }
        for cell in cells.iter_mut().skip(i).take(length) {
            cell.style = cell.style.fg(ACCENT);
        }
        i += length.max(1);
    }
}

/// HTML from other programs: only the structure and the basic formats survive.
pub fn clean_html(html: &str) -> String {
    const KEPT: [&str; 26] = [
        "b",
        "strong",
        "i",
        "em",
        "u",
        "s",
        "sup",
        "sub",
        "div",
        "p",
        "ul",
        "ol",
        "li",
        "table",
        "tbody",
        "thead",
        "tr",
        "td",
        "th",
        "h1",
        "h2",
        "h3",
        "h4",
        "blockquote",
        "pre",
        "code",
    ];
    let body = html
        .find("<!--StartFragment-->")
        .map_or(html, |i| &html[i + 20..]);
    let body = body.split("<!--EndFragment-->").next().unwrap_or(body);
    let mut out = String::new();
    for token in tokenize(body) {
        match &token.kind {
            Kind::Char('\n' | '\r' | '\t') => out.push(' '),
            Kind::Char(_) => out.push_str(&token.raw),
            Kind::Break => out.push_str("<br>"),
            Kind::Rule => out.push_str("<hr>"),
            Kind::Image(source) if !source.contains(':') => {
                out.push_str(&crate::media_import::img_tag(source));
            }
            Kind::Open(name) if KEPT.contains(&name.as_str()) => {
                out.push_str(&format!("<{name}>"));
            }
            Kind::Close(name) if KEPT.contains(&name.as_str()) => {
                out.push_str(&format!("</{name}>"));
            }
            _ => {}
        }
    }
    out.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(rich: &Rich) -> String {
        rich.plain()
    }

    fn balanced(html: &str) -> bool {
        let rich = Rich::new(html);
        let pairs = rich.pairs();
        let mut depth: Vec<usize> = Vec::new();
        rich.tokens.iter().enumerate().all(|(i, t)| match t.kind {
            Kind::Open(_) => {
                depth.push(i);
                pairs[i].is_some()
            }
            Kind::Close(_) => depth.pop() == pairs[i] && pairs[i].is_some(),
            _ => true,
        })
    }

    #[test]
    fn untouched_html_is_identical() {
        for html in [
            "a &amp; b&nbsp;<b class='x'>c</b><br/>d<!-- n --><style>p{a>b}</style>",
            "<div>uno</div><div><br></div><ul><li>a</li><li></li></ul><img src=\"a>b.png\">",
            "x < y & z &unknown; <3 </b> aperto <i>",
            "",
        ] {
            assert_eq!(Rich::new(html).html(), html);
        }
    }

    #[test]
    fn lines_follow_the_blocks() {
        let rows = |html: &str| text(&Rich::new(html));
        assert_eq!(rows("<div>a<br></div><div>b</div>"), "a\nb");
        assert_eq!(rows("<div>a</div><div><br></div><div>b</div>"), "a\n\nb");
        assert_eq!(rows("<ul><li>a</li><li>b</li></ul>c"), "• a\n• b\nc");
        assert_eq!(rows("a\n  <div>\n b</div>\n"), "a \nb");
    }

    #[test]
    fn typing_enter_and_backspace() {
        let mut rich = Rich::new("");
        for c in "ab".chars() {
            rich.insert_char(c);
        }
        rich.enter();
        rich.insert_char('c');
        assert_eq!(rich.html(), "ab<br>c");
        rich.step(Move::Home, false, 80);
        rich.backspace(false);
        assert_eq!(rich.html(), "abc");
        assert!(rich.undo());
        assert_eq!(rich.html(), "ab<br>c");
        assert!(rich.redo());
        assert_eq!(rich.html(), "abc");
    }

    #[test]
    fn list_items() {
        let mut rich = Rich::new("<ul><li>a <b>bc</b></li></ul>");
        rich.step(Move::Finish, false, 80);
        rich.step(Move::Left, false, 80);
        rich.enter();
        assert_eq!(rich.html(), "<ul><li>a <b>b</b></li><li><b>c</b></li></ul>");
        rich.backspace(false);
        assert_eq!(text(&rich), "• a bc");
        assert!(balanced(&rich.html()), "{}", rich.html());
        let mut rich = Rich::new("<ul><li>a</li><li></li></ul>");
        rich.step(Move::Finish, false, 80);
        rich.enter();
        rich.insert_char('x');
        assert_eq!(text(&rich), "• a\nx");
        assert!(balanced(&rich.html()), "{}", rich.html());
    }

    #[test]
    fn formats_on_and_off() {
        let mut rich = Rich::new("uno due tre");
        rich.place(4, false);
        rich.place(7, true);
        rich.toggle(Format::Bold, "");
        assert_eq!(rich.html(), "uno <b>due</b> tre");
        assert!(rich.has(Format::Bold));
        rich.toggle(Format::Color, "#8a5fd4");
        assert_eq!(text(&rich), "uno due tre");
        assert!(rich.has(Format::Color) && rich.has(Format::Bold));
        rich.clear_formats();
        assert_eq!(rich.html(), "uno due tre");
        // Half of a bold word.
        let mut rich = Rich::new("<b>abcd</b>");
        rich.place(2, false);
        rich.place(4, true);
        rich.toggle(Format::Bold, "");
        assert_eq!(rich.html(), "<b>a</b>bc<b>d</b>");
        // Without a selection: for the next letters.
        let mut rich = Rich::new("");
        rich.toggle(Format::Italic, "");
        rich.insert_char('x');
        rich.toggle(Format::Italic, "");
        rich.insert_char('y');
        assert_eq!(rich.html(), "<i>x</i>y");
    }

    #[test]
    fn cloze_and_lists_around_the_selection() {
        let mut rich = Rich::new("parola nota");
        rich.place(7, false);
        rich.place(11, true);
        rich.surround("{{c1::", "}}");
        assert_eq!(rich.html(), "parola {{c1::nota}}");
        let mut rich = Rich::new("a<br>b<div>c</div>");
        rich.select_all();
        rich.toggle_list("ul");
        assert_eq!(rich.html(), "<ul><li>a</li><li>b</li><li>c</li></ul>");
        rich.toggle_list("ul");
        assert_eq!(text(&rich), "a\nb\nc");
    }

    /// Random keys on real markup: never a crash, tags always balanced, every step undone.
    #[test]
    fn random_editing_keeps_tags_balanced() {
        let samples = [
            "<div>uno <b>due</b></div><ul><li>a</li><li>b<ul><li>c</li></ul></li></ul>fine",
            "<table><tbody><tr><td>a</td><td></td></tr><tr><td>b</td><td>c</td></tr></tbody></table>",
            "a<br><i>b<br>c</i><img src=\"x.png\"><details><summary>t</summary>d</details>",
        ];
        let mut seed = 7u64;
        let mut random = |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % n
        };
        for round in 0..600 {
            let start = samples[round % samples.len()];
            let mut rich = Rich::new(start);
            let mut log = Vec::new();
            for _ in 0..25 {
                let action = random(15);
                let select = random(3) == 0;
                log.push((action, select));
                match action {
                    0 => rich.insert_char('x'),
                    1 => rich.insert_char(' '),
                    2 => rich.enter(),
                    3 | 4 => rich.backspace(false),
                    5 => rich.delete(),
                    6 => rich.toggle(Format::Bold, ""),
                    7 => rich.toggle(Format::Color, "#ff0000"),
                    8 => rich.toggle_list("ul"),
                    9 => rich.step(Move::Up, select, 20),
                    10 => rich.step(Move::WordRight, select, 20),
                    11 => rich.step(Move::WordLeft, select, 20),
                    12 => rich.clear_formats(),
                    13 => rich.surround("{{c1::", "}}"),
                    _ => rich.step(Move::Right, select, 20),
                }
                let html = rich.html();
                assert!(balanced(&html), "{start}\n{log:?}\n{html}");
                assert!(rich.cursor <= rich.tokens.len(), "{log:?}");
            }
            while rich.undo() {}
            assert_eq!(rich.html(), start);
        }
    }
}
