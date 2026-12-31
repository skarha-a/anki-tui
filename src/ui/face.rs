//! Study card face: Anki card laid out like the desktop "Lain/OLED" template.
//! No frames; every card in a different place inside the four middle squares of a
//! 4 x 4 grid, with the grades right under the question.

use ratatui::{
    layout::{Position, Rect, Size},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::Paragraph,
    Frame,
};
use unicode_width::UnicodeWidthChar;

use crate::labels::{self, Side};
use crate::media_view::MediaSession;
use crate::models::{CardFace, FaceBlock, FaceColumn, FaceRow, FaceRun};

pub const BLACK: Color = Color::Rgb(0, 0, 0);
/// Text and background are the terminal's own, so its theme and transparency apply.
pub const TEXT: Color = Color::Reset;
pub const BOLD: Color = Color::Reset;
pub const ITALIC: Color = Color::Rgb(0xa2, 0x8c, 0x8a);
pub const FAINT: Color = Color::Rgb(0x7a, 0x5a, 0x5e);
pub const ACCENT: Color = Color::Rgb(0xa8, 0x5d, 0x6f);
pub const LINE: Color = Color::Rgb(0x2a, 0x18, 0x1c);

/// Per-card state: how many clozes are open, scrolling.
#[derive(Debug, Clone, Default)]
pub struct FaceState {
    pub revealed: usize,
    pub scroll: u16,
    /// Set while drawing: rows that do not fit (0 = everything visible).
    pub overflow: u16,
    /// Set while drawing: atlas cards turn a page (question, then notes) instead of
    /// scrolling by lines, because an image is drawn only when it is all on screen.
    page: u16,
    /// Set while drawing: where the grades go, right under the question.
    pub bar: Position,
    /// Place inside the central squares, 0..1 (OLED).
    x: f32,
    y: f32,
}

impl FaceState {
    /// Next card: covered, and clearly away from the place of the previous one.
    pub fn next(&self) -> Self {
        let mut seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(1)
            | 1;
        let mut random = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) as f32 / (1u64 << 53) as f32
        };
        for _ in 0..4 {
            random();
        }
        let (mut x, mut y) = (random(), random());
        for _ in 0..20 {
            if (x - self.x).abs() + (y - self.y).abs() >= 0.4 {
                break;
            }
            (x, y) = (random(), random());
        }
        Self {
            x,
            y,
            ..Self::default()
        }
    }

    pub fn scroll_up(&mut self) {
        self.scroll = if self.page > 0 && self.scroll <= self.page {
            0
        } else {
            self.scroll.saturating_sub(3)
        };
    }

    pub fn scroll_down(&mut self) {
        self.scroll = (self.scroll + 3).max(self.page).min(self.overflow);
    }

    /// Top left corner of a block of this size inside `home`.
    pub fn place(&self, home: Rect, width: u16, height: u16) -> Position {
        let at = |free: u16, t: f32| (free as f32 * t).round() as u16;
        Position::new(
            home.x + at(home.width.saturating_sub(width), self.x),
            home.y + at(home.height.saturating_sub(height), self.y),
        )
    }
}

/// Room for the grades: an empty line, the grades, the status.
const BAR: Size = Size {
    width: 56,
    height: 3,
};

/// The four middle squares of a 4 x 4 grid (more on small terminals).
pub fn center_box(area: Rect) -> Rect {
    let width = (area.width / 2).max(area.width.min(110));
    let height = (area.height / 2).max(area.height.min(24));
    super::common::centered(area, width, height)
}

pub fn fg(color: Color) -> Style {
    Style::default().fg(color)
}

enum Item {
    Line(Line<'static>),
    Image {
        source: String,
        size: Size,
    },
    /// (x offset, width, items)
    Columns(Vec<(u16, u16, Vec<Item>)>),
    /// A table: every cell at its (x, y).
    Grid {
        size: Size,
        cells: Vec<(u16, u16, Vec<Item>)>,
    },
    /// A picture with its names on it, at (x, y) from the corner of the whole.
    Plate {
        source: String,
        size: Size,
        corner: (u16, u16),
        whole: Size,
        names: Vec<(u16, u16, Line<'static>)>,
        /// Where names fall on the drawing, in cells from the corner of the picture.
        shaded: Vec<labels::Block>,
        /// Empty rows added on top of the picture.
        headroom: u16,
    },
}

fn height(items: &[Item]) -> u16 {
    items
        .iter()
        .map(|item| match item {
            Item::Line(_) => 1,
            Item::Image { size, .. } => size.height,
            Item::Plate { whole, .. } => whole.height,
            Item::Columns(columns) => columns.iter().map(|c| height(&c.2)).max().unwrap_or(0),
            Item::Grid { size, .. } => size.height,
        })
        .fold(0u16, u16::saturating_add)
}

fn width(items: &[Item]) -> u16 {
    items
        .iter()
        .map(|item| match item {
            Item::Line(line) => line.width() as u16,
            Item::Image { size, .. } => size.width,
            Item::Plate { whole, .. } => whole.width,
            Item::Columns(columns) => columns.iter().map(|c| c.0 + c.1).max().unwrap_or(0),
            Item::Grid { size, .. } => size.width,
        })
        .max()
        .unwrap_or(0)
}

fn run_style(run: &FaceRun) -> Style {
    let mut style = fg(if run.bold {
        BOLD
    } else if run.italic {
        ITALIC
    } else {
        TEXT
    });
    if let Some(color) = super::study::parse_card_color(&run.color) {
        style = style.fg(color);
    }
    if let Some(color) = super::study::parse_card_color(&run.background) {
        if color != Color::Black && color != BLACK {
            style = style.bg(color);
            if let Color::Rgb(r, g, b) = color {
                if r as u16 + g as u16 + b as u16 > 380 {
                    style = style.fg(BLACK);
                }
            }
        }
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
    style
}

/// Greedy word wrap that keeps the style of every character.
fn wrap(chars: &[(char, Style)], max: u16) -> Vec<Line<'static>> {
    let max = max.max(1) as usize;
    let to_line = |chars: &[(char, Style)]| {
        let mut spans: Vec<(String, Style)> = Vec::new();
        for (ch, style) in chars {
            match spans.last_mut() {
                Some((text, last)) if last == style => text.push(*ch),
                _ => spans.push((ch.to_string(), *style)),
            }
        }
        Line::from(
            spans
                .into_iter()
                .map(|(text, style)| Span::styled(text, style))
                .collect::<Vec<_>>(),
        )
    };
    let mut lines = Vec::new();
    let (mut start, mut used, mut space) = (0usize, 0usize, None);
    let mut i = 0;
    while i < chars.len() {
        let w = chars[i].0.width().unwrap_or(0);
        if used + w > max && i > start {
            let (end, next) = match space {
                _ if chars[i].0 == ' ' => (i, i + 1),
                Some(s) if s > start => (s, s + 1),
                _ => (i, i),
            };
            lines.push(to_line(&chars[start..end]));
            start = next;
            i = next;
            used = 0;
            space = None;
            continue;
        }
        if chars[i].0 == ' ' {
            space = Some(i);
        }
        used += w;
        i += 1;
    }
    if start < chars.len() || lines.is_empty() {
        lines.push(to_line(&chars[start.min(chars.len())..]));
    }
    lines
}

/// Width of the longest line of text.
fn longest(blocks: &[FaceBlock]) -> u16 {
    blocks
        .iter()
        .map(|block| match block {
            FaceBlock::Text { runs } => runs
                .iter()
                .flat_map(|run| run.text.chars())
                .map(|c| c.width().unwrap_or(0) as u16)
                .fold(0u16, u16::saturating_add),
            _ => 0,
        })
        .max()
        .unwrap_or(0)
}

struct Builder<'a> {
    media: &'a MediaSession,
    /// Clozes with an index >= this are still covered.
    revealed: usize,
    image_height: u16,
    /// Atlas card: the picture takes all the room there is.
    atlas: bool,
    placeholder: Option<i32>,
    /// Row where the last revealed cloze ends, to keep it on screen.
    focus: Option<u16>,
}

impl Builder<'_> {
    fn hidden(&self, cloze: i32) -> bool {
        cloze >= 0 && cloze as usize >= self.revealed
    }

    /// `[...]` only once for each covered cloze, however many lines it spans.
    fn cover(&mut self, cloze: i32) -> bool {
        let first = self.placeholder != Some(cloze);
        self.placeholder = Some(cloze);
        first
    }

    fn items(&mut self, blocks: &[FaceBlock], max: u16, top: u16) -> Vec<Item> {
        let mut items: Vec<Item> = Vec::new();
        let covered = fg(ACCENT).add_modifier(Modifier::BOLD);
        for block in blocks {
            let mut last = false;
            match block {
                FaceBlock::Text { runs } => {
                    let mut chars: Vec<(char, Style)> = Vec::new();
                    for run in runs {
                        last |= run.cloze >= 0 && run.cloze as usize + 1 == self.revealed;
                        if self.hidden(run.cloze) {
                            if self.cover(run.cloze) {
                                chars.extend("[...]".chars().map(|c| (c, covered)));
                            }
                        } else {
                            let style = run_style(run);
                            chars.extend(run.text.chars().map(|c| (c, style)));
                        }
                    }
                    if !chars.is_empty() {
                        items.extend(wrap(&chars, max).into_iter().map(Item::Line));
                    }
                }
                FaceBlock::Image { source, cloze } => {
                    last = *cloze >= 0 && *cloze as usize + 1 == self.revealed;
                    if self.hidden(*cloze) {
                        if self.cover(*cloze) {
                            items.push(Item::Line(Line::styled("[...]", covered)));
                        }
                    } else if let Some(size) =
                        self.media
                            .fit_size(source, Size::new(max, self.image_height), self.atlas)
                    {
                        items.push(Item::Image {
                            source: source.clone(),
                            size,
                        });
                    } else {
                        items.push(Item::Line(Line::styled(
                            trf!("[immagine mancante: {source}]", "[missing image: {source}]"),
                            fg(FAINT),
                        )));
                    }
                }
                FaceBlock::Blank { cloze } => {
                    if !self.hidden(*cloze) {
                        items.push(Item::Line(Line::default()));
                    }
                }
                FaceBlock::Separator => {
                    items.push(Item::Line(Line::styled("─".repeat(max as usize), fg(LINE))))
                }
                FaceBlock::Table { columns, rows } => {
                    let start = top + height(&items);
                    let grid = match columns {
                        0 | 1 => None,
                        _ => self.table(*columns, rows, max, start),
                    };
                    if let Some(grid) = grid {
                        items.push(grid);
                    } else {
                        // One column, or no room for more: one cell under the other.
                        for cell in rows.iter().flat_map(|row| &row.cells) {
                            let start = top + height(&items);
                            items.extend(self.items(&cell.blocks, max, start));
                        }
                    }
                }
                FaceBlock::Columns { columns } if self.plate(columns, max, &mut items) => {}
                FaceBlock::Columns { columns } => {
                    // Desktop template: 20% text, 50% image, 20% text.
                    let gap = 2;
                    let images = columns.iter().filter(|c| c.image).count() as u16;
                    let texts = columns.len() as u16 - images;
                    let free = max.saturating_sub(gap * (columns.len() as u16).saturating_sub(1));
                    // No wider than the names need: the rest is for the image.
                    let needed = columns
                        .iter()
                        .filter(|c| !c.image)
                        .map(|c| longest(&c.blocks))
                        .max()
                        .unwrap_or(0);
                    let text_w = (free / 4).clamp(8, 44).min(needed.max(8));
                    let image_w = free.saturating_sub(text_w * texts) / images.max(1);
                    let mut x = 0;
                    let mut out: Vec<(u16, u16, Vec<Item>)> = Vec::new();
                    let first_image = columns.iter().position(|c| c.image);
                    for column in columns {
                        let w = if column.image { image_w } else { text_w };
                        let start = top + height(&items);
                        let inside = self.items(&column.blocks, w.max(1), start);
                        // The names stay next to a picture narrower than its column.
                        let w = if column.image {
                            width(&inside).min(w)
                        } else {
                            w
                        };
                        out.push((x, w, inside));
                        x += w + gap;
                    }
                    // The names sit halfway up the picture and against it, so the eye goes
                    // straight from its lines to them. Their finished height counts:
                    // nothing moves when they are uncovered.
                    let tall = out.iter().map(|c| height(&c.2)).max().unwrap_or(0);
                    for (i, column) in columns.iter().enumerate().filter(|(_, c)| !c.image) {
                        let Some(image) = first_image else { break };
                        let (_, w, names) = &mut out[i];
                        if i < image {
                            for item in names.iter_mut() {
                                if let Item::Line(line) = item {
                                    let pad = w.saturating_sub(line.width() as u16) as usize;
                                    line.spans.insert(0, Span::raw(" ".repeat(pad)));
                                }
                            }
                        }
                        let mut open = Builder {
                            revealed: usize::MAX,
                            placeholder: None,
                            focus: None,
                            ..*self
                        };
                        let finished = height(&open.items(&column.blocks, (*w).max(1), 0));
                        let above = tall.saturating_sub(finished) / 2;
                        names.splice(0..0, (0..above).map(|_| Item::Line(Line::default())));
                    }
                    items.push(Item::Columns(out));
                }
            }
            if last {
                self.focus = Some(top + height(&items));
            }
        }
        items
    }
}

/// Paragraph lengths and longest word of a cell, to share out the width of a table.
fn measure(blocks: &[FaceBlock]) -> (Vec<u16>, u16) {
    let (mut lengths, mut word) = (Vec::new(), 0);
    for block in blocks {
        match block {
            FaceBlock::Text { runs } => {
                let text: String = runs.iter().map(|run| run.text.as_str()).collect();
                let wide = |t: &str| {
                    t.chars()
                        .map(|c| c.width().unwrap_or(0) as u16)
                        .sum::<u16>()
                };
                lengths.push(wide(&text));
                word = word.max(text.split(' ').map(wide).max().unwrap_or(0));
            }
            _ => lengths.push(1),
        }
    }
    (lengths, word)
}

fn has_image(blocks: &[FaceBlock]) -> bool {
    blocks.iter().any(|b| matches!(b, FaceBlock::Image { .. }))
}

/// Space between the columns of a table.
const GAP: u16 = 3;

/// Column widths: at least the longest word, then every free cell goes where it makes
/// the table shorter. None when not even the words fit.
fn column_widths(columns: usize, rows: &[FaceRow], max: u16) -> Option<Vec<u16>> {
    let mut widths = vec![3u16; columns];
    let mut wanted = vec![3u16; columns];
    let mut picture = vec![false; columns];
    let mut texts: Vec<Vec<(usize, Vec<u16>)>> = Vec::new();
    for row in rows {
        let mut line = Vec::new();
        for cell in row.cells.iter().filter(|c| c.width == 1) {
            let (lengths, word) = measure(&cell.blocks);
            widths[cell.column] = widths[cell.column].max(word);
            let longest = lengths.iter().copied().max().unwrap_or(0);
            wanted[cell.column] = wanted[cell.column].max(longest);
            picture[cell.column] |= has_image(&cell.blocks);
            line.push((cell.column, lengths));
        }
        texts.push(line);
    }
    let gaps = GAP * (columns as u16).saturating_sub(1);
    let free = max.checked_sub(gaps)?;
    for (column, _) in picture.iter().enumerate().filter(|(_, p)| **p) {
        let share = (free / 5).clamp(10, 40);
        widths[column] = widths[column].max(share);
        wanted[column] = widths[column];
    }
    let mut used: u16 = widths.iter().sum();
    if used > free {
        return None;
    }
    while used < free {
        // Rows of text saved by one more cell, for the tallest cells above all.
        let mut weight = vec![0f32; columns];
        for line in &texts {
            let tall: Vec<(f32, f32)> = line
                .iter()
                .map(|(column, lengths)| {
                    let w = widths[*column] as f32;
                    lengths.iter().fold((0.0, 0.0), |(rows, saved), l| {
                        let l = *l as f32;
                        let less = if l > w { l / w - l / (w + 1.0) } else { 0.0 };
                        (rows + (l / w).max(1.0), saved + less)
                    })
                })
                .collect();
            let most = tall.iter().map(|t| t.0).fold(1.0, f32::max);
            for ((column, _), (rows, saved)) in line.iter().zip(tall) {
                weight[*column] += saved * (rows / most).powi(3);
            }
        }
        let next = (0..columns)
            .filter(|c| widths[*c] < wanted[*c])
            .max_by(|a, b| weight[*a].total_cmp(&weight[*b]));
        let Some(next) = next else { break };
        widths[next] += 1;
        used += 1;
    }
    Some(widths)
}

impl Builder<'_> {
    /// Sizes come from the finished table: nothing moves while its clozes open.
    fn table(&mut self, columns: usize, rows: &[FaceRow], max: u16, top: u16) -> Option<Item> {
        let widths = column_widths(columns, rows, max)?;
        let starts: Vec<u16> = widths
            .iter()
            .scan(0, |x, w| {
                let start = *x;
                *x += w + GAP;
                Some(start)
            })
            .collect();
        let span = |column: usize, width: usize| {
            let last = (column + width).min(columns) - 1;
            starts[last] + widths[last] - starts[column]
        };
        let finished = |cap: u16, blocks: &[FaceBlock], w: u16| {
            let mut open = Builder {
                revealed: usize::MAX,
                placeholder: None,
                focus: None,
                image_height: cap,
                ..*self
            };
            height(&open.items(blocks, w, 0))
        };
        // Text first: the pictures are as tall as the rows beside them.
        let mut tall = vec![1u16; rows.len()];
        // Between two rows: the line of the headers, or an empty one.
        const BETWEEN: u16 = 1;
        for (r, row) in rows.iter().enumerate() {
            for cell in row.cells.iter().filter(|c| c.height == 1) {
                if !has_image(&cell.blocks) {
                    let h = finished(
                        self.image_height,
                        &cell.blocks,
                        span(cell.column, cell.width),
                    );
                    tall[r] = tall[r].max(h);
                }
            }
        }
        let mut caps = std::collections::HashMap::new();
        for (r, row) in rows.iter().enumerate() {
            for (i, cell) in row.cells.iter().enumerate() {
                let end = (r + cell.height).min(rows.len());
                if cell.height == 1 && !has_image(&cell.blocks) {
                    continue;
                }
                let gaps = BETWEEN * (end - 1 - r) as u16;
                let beside = tall[r..end].iter().sum::<u16>() + gaps;
                let pictures = cell
                    .blocks
                    .iter()
                    .filter(|b| matches!(b, FaceBlock::Image { .. }))
                    .count()
                    .max(1) as u16;
                let cap = (beside.max(12) / pictures).clamp(4, self.image_height.max(4));
                caps.insert((r, i), cap);
                let h = finished(cap, &cell.blocks, span(cell.column, cell.width));
                tall[end - 1] += h.saturating_sub(beside);
            }
        }
        let whole_w = starts[columns - 1] + widths[columns - 1];
        let mut cells = Vec::new();
        let mut y = 0;
        for (r, row) in rows.iter().enumerate() {
            for (i, cell) in row.cells.iter().enumerate() {
                let cap = caps.get(&(r, i)).copied().unwrap_or(self.image_height);
                let cap = std::mem::replace(&mut self.image_height, cap);
                let inside = self.items(&cell.blocks, span(cell.column, cell.width), top + y);
                self.image_height = cap;
                cells.push((starts[cell.column], y, inside));
            }
            y += tall[r];
            if r + 1 < rows.len() {
                if row.rule {
                    let rule = Line::styled("─".repeat(whole_w as usize), fg(ACCENT));
                    cells.push((0, y, vec![Item::Line(rule)]));
                }
                y += BETWEEN;
            }
        }
        Some(Item::Grid {
            size: Size::new(whole_w, y),
            cells,
        })
    }
}

/// The cloze of a line that is only that, and its text.
fn single_name(block: &FaceBlock) -> Option<(i32, String)> {
    let FaceBlock::Text { runs } = block else {
        return None;
    };
    let mut cloze = None;
    let mut text = String::new();
    for run in runs.iter().filter(|run| !run.text.trim().is_empty()) {
        if run.cloze < 0 || cloze.is_some_and(|c| c != run.cloze) {
            return None;
        }
        cloze = Some(run.cloze);
        text.push_str(&run.text);
    }
    Some((cloze?, text))
}

impl Builder<'_> {
    /// Names at their leader lines. False when the places of this plate are not known.
    fn plate(&mut self, columns: &[FaceColumn], max: u16, items: &mut Vec<Item>) -> bool {
        let source = columns
            .iter()
            .filter(|c| c.image)
            .flat_map(|c| &c.blocks)
            .find_map(|b| match b {
                FaceBlock::Image { source, cloze } if !self.hidden(*cloze) => Some(source),
                _ => None,
            });
        let Some(source) = source.filter(|_| self.atlas) else {
            return false;
        };
        let labels = labels::of(source);
        if labels.is_empty() || !self.media.has_ready_image_for(source) {
            return false;
        }
        let blocks: Vec<&FaceBlock> = columns
            .iter()
            .filter(|c| !c.image)
            .flat_map(|c| &c.blocks)
            .collect();
        let known: Vec<Option<(i32, String)>> = blocks.iter().map(|b| single_name(b)).collect();
        let names: Vec<String> = known
            .iter()
            .map(|n| n.as_ref().map(|n| n.1.clone()).unwrap_or_default())
            .collect();
        let found = labels::assign(&names, labels);
        // Without a place: listed beside the picture, as on the other cards.
        let rest: Vec<FaceBlock> = blocks
            .iter()
            .zip(&found)
            .filter(|(b, f)| f.is_empty() && !matches!(b, FaceBlock::Blank { .. }))
            .map(|(b, _)| (*b).clone())
            .collect();
        let gap = 2;
        let rest_w = longest(&rest).min(max / 5);
        let free = max.saturating_sub(if rest_w > 0 { rest_w + gap } else { 0 });
        let texts: Vec<(i32, Vec<(char, Style)>, &labels::Label)> = blocks
            .iter()
            .zip(&known)
            .zip(&found)
            .filter_map(|((block, name), found)| Some((*block, name.as_ref()?.0, found)))
            .flat_map(|(block, cloze, found)| {
                let mut chars = Vec::new();
                if let FaceBlock::Text { runs } = block {
                    for run in runs {
                        chars.extend(
                            run.text
                                .trim_matches('\n')
                                .chars()
                                .map(|c| (c, run_style(run))),
                        );
                    }
                }
                found.iter().map(move |label| {
                    let number = label.number.map(|n| format!("{n} ")).unwrap_or_default();
                    let mut text: Vec<_> = number.chars().map(|c| (c, fg(ITALIC))).collect();
                    text.extend(chars.iter().copied());
                    (cloze, text, *label)
                })
            })
            .collect();

        // The largest picture that leaves room for its names; shorter lines of text
        // only when the longer ones would make it smaller.
        let mut best: Option<(Size, Vec<Vec<Line>>, Vec<labels::Block>, labels::Block)> = None;
        for text_w in [44u16, 32, 24, 18] {
            let wrapped: Vec<Vec<Line>> = texts
                .iter()
                .map(|(_, chars, _)| wrap(chars, text_w))
                .collect();
            let mut cap = Size::new(free, self.image_height);
            while cap.height >= 4 && cap.width >= 8 {
                let Some(size) = self.media.fit_size(source, cap, true) else {
                    break;
                };
                if best.as_ref().is_some_and(|b| b.0.height >= size.height) {
                    break;
                }
                let wanted: Vec<_> = texts
                    .iter()
                    .zip(&wrapped)
                    .filter_map(|((_, _, label), lines)| {
                        let (x, y) = self.media.cell_of(source, size, (label.x, label.y))?;
                        let w = lines.iter().map(|l| l.width()).max().unwrap_or(0).max(5) as u16;
                        Some((x, y, label.side, w, lines.len() as u16))
                    })
                    .collect();
                let placed = labels::arrange(&wanted);
                let mut whole = labels::bounds(size, &placed);
                let above = (labels::headroom(size, &placed) + whole.y).max(0);
                whole.y -= above;
                whole.h += above;
                if whole.w <= free as i32 && whole.h <= self.image_height as i32 {
                    best = Some((size, wrapped, placed, whole));
                    break;
                }
                cap = Size::new(
                    cap.width.min(size.width),
                    size.height - size.height.div_ceil(40),
                );
            }
        }
        let Some((size, wrapped, placed, whole)) = best else {
            return false;
        };

        let headroom = labels::headroom(size, &placed) as u16;
        let shaded = texts
            .iter()
            .zip(&placed)
            .filter(|((_, _, label), _)| label.over)
            .map(|(_, place)| *place)
            .collect();
        let mut names = Vec::new();
        for (((cloze, _, label), lines), place) in texts.iter().zip(wrapped).zip(placed) {
            let hidden = self.hidden(*cloze);
            let lines = if hidden {
                // The next one to answer stands out.
                let color = if *cloze as usize == self.revealed {
                    ACCENT
                } else {
                    FAINT
                };
                let style = fg(color).add_modifier(Modifier::BOLD);
                let mark = Line::from(Span::styled("[...]", style));
                let above = (lines.len() - 1) / 2;
                let mut covered = vec![Line::default(); above];
                covered.push(mark);
                covered
            } else {
                lines
            };
            // Always the whole block, blanks too: over a picture the terminal keeps what
            // was written before, and `[...]` would show through a shorter name.
            let mut lines = lines.into_iter();
            for row in 0..place.h {
                let mut line = lines.next().unwrap_or_default();
                let room = (place.w - line.width() as i32).max(0) as usize;
                let before = match label.side {
                    Side::Left => room,
                    Side::Right => 0,
                    Side::Above | Side::Below => room / 2,
                };
                line.spans.insert(0, Span::raw(" ".repeat(before)));
                line.spans.push(Span::raw(" ".repeat(room - before)));
                names.push((
                    (place.x - whole.x) as u16,
                    (place.y - whole.y + row) as u16,
                    line,
                ));
            }
        }
        let whole_size = Size::new(whole.w as u16, whole.h as u16);
        let plate = Item::Plate {
            source: source.clone(),
            size,
            corner: (-whole.x as u16, -whole.y as u16),
            whole: whole_size,
            names,
            shaded,
            headroom,
        };
        if rest.is_empty() {
            items.push(plate);
            return true;
        }
        let mut list = self.items(&rest, rest_w.max(8), 0);
        let above = whole_size.height.saturating_sub(height(&list)) / 2;
        list.splice(0..0, (0..above).map(|_| Item::Line(Line::default())));
        items.push(Item::Columns(vec![
            (0, whole_size.width, vec![plate]),
            (whole_size.width + gap, rest_w.max(8), list),
        ]));
        true
    }
}

#[cfg(test)]
thread_local!(static LAST_HEADROOM: std::cell::Cell<u16> = const { std::cell::Cell::new(0) });

fn draw_items(
    frame: &mut Frame,
    media: &mut MediaSession,
    items: &[Item],
    x: u16,
    y: i32,
    clip: Rect,
) {
    let mut row = y;
    for item in items {
        let h = height(std::slice::from_ref(item)) as i32;
        let visible = row + h > clip.y as i32 && row < clip.bottom() as i32;
        match item {
            Item::Line(line) if visible => frame.render_widget(
                Paragraph::new(line.clone()),
                Rect::new(x, row as u16, clip.right().saturating_sub(x), 1).intersection(clip),
            ),
            Item::Image { source, size } if visible => {
                let area = Rect::new(x, row.max(0) as u16, size.width, size.height);
                // An image cannot be cut: draw it only when it is entirely on screen.
                if row >= clip.y as i32 && area.intersection(clip) == area {
                    // Without names on it: no rows or shades left from a larger window.
                    media.shade(source, *size, 0, &[]);
                    media.render_exact(frame, area, source);
                } else {
                    let first = row.max(clip.y as i32) as u16;
                    frame.render_widget(
                        Paragraph::new(Line::styled(
                            tr!("[immagine: ↑/↓ per scorrere]", "[image: ↑/↓ to scroll]"),
                            fg(FAINT),
                        )),
                        Rect::new(x, first, clip.right().saturating_sub(x), 1).intersection(clip),
                    );
                }
            }
            Item::Plate {
                source,
                size,
                corner,
                names,
                whole,
                shaded,
                headroom,
            } if visible => {
                let picture = Rect::new(
                    x + corner.0,
                    (row + corner.1 as i32).max(0) as u16,
                    size.width,
                    size.height,
                );
                let all = Rect::new(x, row.max(0) as u16, whole.width, whole.height);
                if row >= clip.y as i32 && all.intersection(clip) == all {
                    media.shade(source, *size, *headroom, shaded);
                    #[cfg(test)]
                    LAST_HEADROOM.with(|h| h.set(*headroom));
                    media.render_plate(frame, picture, *headroom, source);
                    let picture = Rect::new(
                        picture.x,
                        picture.y - headroom,
                        picture.width,
                        picture.height + headroom,
                    );
                    let covered = media.zoom_area();
                    for (dx, dy, line) in names {
                        write_over(frame, x + dx, row as u16 + dy, line, picture, covered);
                    }
                } else {
                    let first = row.max(clip.y as i32) as u16;
                    frame.render_widget(
                        Paragraph::new(Line::styled(
                            tr!("[immagine: ↑/↓ per scorrere]", "[image: ↑/↓ to scroll]"),
                            fg(FAINT),
                        )),
                        Rect::new(x, first, clip.right().saturating_sub(x), 1).intersection(clip),
                    );
                }
            }
            Item::Columns(columns) => {
                for (dx, _, items) in columns {
                    draw_items(frame, media, items, x + dx, row, clip);
                }
            }
            Item::Grid { cells, .. } => {
                for (dx, dy, items) in cells {
                    draw_items(frame, media, items, x + dx, row + *dy as i32, clip);
                }
            }
            _ => {}
        }
        row += h;
    }
}

/// Text over a picture: only its own cells are sent, the picture stays under them.
fn write_over(
    frame: &mut Frame,
    mut x: u16,
    y: u16,
    line: &Line,
    picture: Rect,
    covered: Option<Rect>,
) {
    let area = frame.area();
    for span in &line.spans {
        for c in span.content.chars() {
            let at = Position::new(x, y);
            let w = c.width().unwrap_or(0) as u16;
            x += w;
            // The first cell of the picture holds the whole of it.
            let holds = at == Position::new(picture.x, picture.y);
            if w == 0 || holds || !area.contains(at) || covered.is_some_and(|z| z.contains(at)) {
                continue;
            }
            if let Some(cell) = frame.buffer_mut().cell_mut(at) {
                cell.reset();
                cell.set_char(c).set_style(span.style);
            }
        }
    }
}

fn has_columns(blocks: &[FaceBlock]) -> bool {
    blocks
        .iter()
        .any(|b| matches!(b, FaceBlock::Columns { .. }))
}

/// A picture with lists of names beside it, in columns.
pub fn is_atlas(face: &CardFace) -> bool {
    has_columns(&face.front) || has_columns(&face.answer_front)
}

/// A card laid out as a table with headers: it needs more width than the others.
fn is_table(face: &CardFace) -> bool {
    [&face.front, &face.answer_front]
        .iter()
        .flat_map(|blocks| blocks.iter())
        .any(|b| matches!(b, FaceBlock::Table { columns, .. } if *columns > 2))
}

/// Image sources used by the face, each once.
pub fn sources(face: &CardFace) -> Vec<String> {
    fn walk(blocks: &[FaceBlock], out: &mut Vec<String>) {
        for block in blocks {
            match block {
                FaceBlock::Image { source, .. } if !out.contains(source) => {
                    out.push(source.clone())
                }
                FaceBlock::Columns { columns } => columns.iter().for_each(|c| walk(&c.blocks, out)),
                FaceBlock::Table { rows, .. } => rows
                    .iter()
                    .flat_map(|row| &row.cells)
                    .for_each(|c| walk(&c.blocks, out)),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    for blocks in [&face.front, &face.answer_front, &face.extra] {
        walk(blocks, &mut out);
    }
    out
}

pub fn draw(
    frame: &mut Frame,
    area: Rect,
    face: &CardFace,
    answer: bool,
    state: &mut FaceState,
    media: &mut MediaSession,
) {
    if area.width < 20 || area.height < 6 {
        return;
    }
    let clip = Rect::new(area.x + 2, area.y + 1, area.width - 4, area.height - 2);
    // A plate needs the whole screen; the other cards stay in the central squares.
    let atlas = is_atlas(face);
    let table = !atlas && is_table(face);
    let home = if atlas {
        clip
    } else if table {
        // Still in the middle, but as wide as the columns need.
        let center = center_box(clip);
        super::common::centered(clip, center.width.max(clip.width.min(200)), center.height)
    } else {
        center_box(clip)
    };
    let answer_blocks = if face.answer_front.is_empty() {
        &face.front
    } else {
        &face.answer_front
    };
    // Question on the left, notes on the right; alone, it gets the whole width.
    let side_by_side = !atlas && !table && !face.extra.is_empty() && home.width >= 80;
    let gap = 4;
    // The card takes at most 85% of the squares: the rest is room to move.
    let roomy = |n: u16| {
        if n >= 40 && !atlas {
            n - n * 15 / 100
        } else {
            n
        }
    };
    let (box_w, box_h) = (
        roomy(home.width),
        roomy(home.height).saturating_sub(BAR.height),
    );
    let column = if side_by_side {
        (box_w - gap) / 2
    } else {
        box_w
    };
    // The grades always stay on screen, under what scrolls.
    let clip = Rect::new(
        clip.x,
        clip.y,
        clip.width,
        clip.height.saturating_sub(BAR.height),
    );

    // Lay out the finished answer first: position and image size come from it, so
    // nothing moves while clozes open or when the card is turned.
    let layout =
        |media: &MediaSession, answer: bool, revealed: usize, (cap, extra_cap): (u16, u16)| {
            let mut builder = Builder {
                media,
                revealed: if answer { usize::MAX } else { revealed },
                image_height: cap,
                atlas,
                placeholder: None,
                focus: None,
            };
            let blocks = if answer { answer_blocks } else { &face.front };
            let mut front = builder.items(blocks, column, 0);
            let mut back = Vec::new();
            if answer && !face.extra.is_empty() {
                builder.image_height = extra_cap;
                back = builder.items(&face.extra, column, 0);
            }
            if answer && !face.tags.is_empty() {
                let target = if back.is_empty() {
                    &mut front
                } else {
                    &mut back
                };
                target.push(Item::Line(Line::default()));
                let tags = face.tags.join("  ");
                let tags: Vec<_> = tags.chars().map(|c| (c, fg(FAINT))).collect();
                target.extend(wrap(&tags, column).into_iter().map(Item::Line));
            }
            let total = if side_by_side {
                height(&front).max(height(&back))
            } else if back.is_empty() {
                height(&front)
            } else {
                height(&front) + 1 + height(&back)
            };
            (front, back, total, builder.focus)
        };

    // Images shrink until the card stays in the squares, then (long text) the card
    // grows out of them, and only a card taller than the screen scrolls.
    let mut cap = (box_h, box_h);
    let mut full = layout(media, true, 0, cap);
    if atlas {
        // A page for the question and one for the notes, each as tall as the screen.
        for _ in 0..4 {
            let over = |items: &[Item]| height(items).saturating_sub(clip.height);
            let over = (over(&full.0), over(&full.1));
            if over == (0, 0) || cap == (8, 8) {
                break;
            }
            cap.0 = cap.0.saturating_sub(over.0).max(8);
            cap.1 = cap.1.saturating_sub(over.1).max(8);
            full = layout(media, true, 0, cap);
        }
    } else if table {
        // The table alone decides the size of its pictures; the notes have their page.
        cap.1 = clip.height;
        full = layout(media, true, 0, cap);
        while height(&full.0) > box_h && cap.0 > 12 {
            cap.0 = (cap.0 * 4 / 5).max(12);
            full = layout(media, true, 0, cap);
        }
        while height(&full.1) > clip.height && cap.1 > clip.height / 4 {
            cap.1 = (cap.1 * 4 / 5).max(clip.height / 4);
            full = layout(media, true, 0, cap);
        }
    } else {
        while full.2 > box_h && cap.0 > box_h / 3 {
            cap = [(cap.0 * 9 / 10).max(box_h / 3); 2].into();
            full = layout(media, true, 0, cap);
        }
        while full.2 > clip.height && cap.0 > 8 {
            cap = [(cap.0 * 4 / 5).max(8); 2].into();
            full = layout(media, true, 0, cap);
        }
    }
    let question_w = width(&full.0).max(BAR.width).min(column);
    let question_h = height(&full.0);
    let used = if side_by_side {
        question_w + gap + width(&full.1)
    } else {
        question_w.max(width(&full.1))
    };
    let full_total = full.2;
    let (front, back, total, focus) = if answer {
        full
    } else {
        layout(media, false, state.revealed, cap)
    };
    state.overflow = total.saturating_sub(clip.height);
    state.page = 0;
    let pages = atlas && state.overflow > 0 || table;
    if pages && !back.is_empty() && height(&front) <= clip.height {
        state.page = height(&front) + 1;
        state.overflow = state.overflow.max(state.page);
    }
    if !answer {
        if let Some(focus) = focus.filter(|_| state.overflow > 0) {
            state.scroll = state.scroll.max(focus.saturating_sub(clip.height));
        }
    }
    state.scroll = state.scroll.min(state.overflow);

    // The two pages of a table: the first has the grades under it, wherever it is.
    let first_page = table && question_h <= clip.height && state.scroll < state.page.max(1);
    let tallest = if first_page {
        question_h
    } else {
        full_total.max(total).min(clip.height)
    };
    // Side by side the grades sit under the question, otherwise under the whole card.
    let bar_after = if side_by_side { question_h } else { tallest };
    let block_h = tallest.max(bar_after + BAR.height);
    let corner = state.place(home, used, block_h);
    let x = corner.x;
    let top = corner
        .y
        .min((clip.bottom() + BAR.height).saturating_sub(block_h));
    let top = top.max(clip.y);
    state.bar = Position::new(x, (top + bar_after).min(clip.bottom()) + 1);
    let y = top as i32 - state.scroll as i32;

    draw_items(frame, media, &front, x, y, clip);
    if side_by_side {
        draw_items(frame, media, &back, x + question_w + gap, y, clip);
    } else if !back.is_empty() && !first_page {
        let y = y + height(&front) as i32 + 1;
        // Notes narrower than the question are centred under it (atlas).
        let shift = if atlas {
            used.saturating_sub(width(&back)) / 2
        } else {
            0
        };
        draw_items(frame, media, &back, x + shift, y, clip);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{backend::TestBackend, Terminal};

    fn run(text: &str, cloze: i32) -> FaceRun {
        FaceRun {
            text: text.into(),
            cloze,
            ..FaceRun::default()
        }
    }

    fn screen(
        face: &CardFace,
        answer: bool,
        revealed: usize,
        w: u16,
        h: u16,
    ) -> (String, FaceState) {
        let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
        let mut media = MediaSession::new();
        let mut state = FaceState::default();
        state.revealed = revealed;
        terminal
            .draw(|f| draw(f, f.area(), face, answer, &mut state, &mut media))
            .unwrap();
        let text = terminal
            .backend()
            .buffer()
            .content
            .iter()
            .map(|c| c.symbol())
            .collect();
        (text, state)
    }

    fn face() -> CardFace {
        CardFace {
            front: vec![
                FaceBlock::Text {
                    runs: vec![run("Origine: ", -1), run("SEGRETO1", 0)],
                },
                FaceBlock::Text {
                    runs: vec![run("continua1", 0)],
                },
                FaceBlock::Image {
                    source: "segreta.png".into(),
                    cloze: 1,
                },
                FaceBlock::Text {
                    runs: vec![run("SEGRETO2", 1)],
                },
            ],
            extra: vec![FaceBlock::Text {
                runs: vec![run("NOTA", -1)],
            }],
            clozes: 2,
            ..CardFace::default()
        }
    }

    #[test]
    fn clozes_open_one_at_a_time() {
        let (s, _) = screen(&face(), false, 0, 120, 30);
        assert_eq!(s.matches("[...]").count(), 2);
        assert!(!s.contains("SEGRETO") && !s.contains("continua1") && !s.contains("segreta"));
        let (s, _) = screen(&face(), false, 1, 120, 30);
        assert!(s.contains("SEGRETO1") && s.contains("continua1"));
        assert!(!s.contains("SEGRETO2") && !s.contains("segreta") && !s.contains("NOTA"));
        assert_eq!(s.matches("[...]").count(), 1);
    }

    #[test]
    fn answer_shows_everything_at_any_size() {
        for (w, h) in [(200, 50), (120, 30), (60, 24), (20, 6), (10, 3)] {
            for _ in 0..20 {
                let (s, _) = screen(&face(), true, 0, w, h);
                if w >= 60 {
                    assert!(s.contains("SEGRETO2") && s.contains("NOTA"), "{w}x{h}");
                    assert!(!s.contains("[...]"));
                }
            }
        }
    }

    fn table() -> CardFace {
        let cell = |column: usize, text: &str, cloze: i32| crate::models::FaceCell {
            column,
            width: 1,
            height: 1,
            blocks: vec![FaceBlock::Text {
                runs: vec![run(text, cloze)],
            }],
        };
        let row = |rule, cells| FaceRow { rule, cells };
        let long = "MOLTE parole che vanno a capo dentro la loro colonna senza uscire mai FINE";
        CardFace {
            front: vec![FaceBlock::Table {
                columns: 3,
                rows: vec![
                    row(
                        true,
                        vec![
                            cell(0, "NOME", -1),
                            cell(1, "ORIGINE", -1),
                            cell(2, "AZIONE", -1),
                        ],
                    ),
                    row(
                        false,
                        vec![cell(0, "primo", -1), cell(1, "ALFA", 0), cell(2, long, 1)],
                    ),
                    row(
                        false,
                        vec![
                            cell(0, "secondo", -1),
                            cell(1, "BETA", 2),
                            cell(2, "GAMMA", 3),
                        ],
                    ),
                ],
            }],
            extra: vec![FaceBlock::Text {
                runs: vec![run("NOTA", -1)],
            }],
            clozes: 4,
            ..CardFace::default()
        }
    }

    #[test]
    fn tables_keep_their_columns() {
        for w in [60u16, 90, 200] {
            let at = |s: &str, word: &str| {
                let cells: Vec<char> = s.chars().collect();
                let word: Vec<char> = word.chars().collect();
                let i = cells.windows(word.len()).position(|c| c == word);
                let i = i.unwrap_or_else(|| panic!("{word:?} {w}")) as u16;
                (i % w, i / w)
            };
            let (covered, _) = screen(&table(), false, 0, w, 40);
            assert_eq!(covered.matches("[...]").count(), 4);
            let (s, state) = screen(&table(), true, 0, w, 40);
            assert!(
                at(&s, "ORIGINE").0 == at(&s, "ALFA").0 && at(&s, "ALFA").0 == at(&s, "BETA").0
            );
            assert!(
                at(&s, "AZIONE").0 == at(&s, "MOLTE").0 && at(&s, "MOLTE").0 == at(&s, "GAMMA").0
            );
            assert_eq!(at(&s, "primo").1, at(&s, "ALFA").1);
            assert_eq!(at(&s, "secondo").1, at(&s, "GAMMA").1);
            for word in ["primo", "secondo", "AZIONE"] {
                assert_eq!(at(&s, word), at(&covered, word));
            }
            // The notes are on the next page.
            assert!(!s.contains("NOTA") && state.page > 0);
        }
        // Too narrow for columns: everything is still there.
        let (s, _) = screen(&table(), true, 0, 22, 60);
        assert!(s.contains("ALFA") && s.contains("GAMMA"));
    }

    #[test]
    fn long_card_scrolls() {
        let long = CardFace {
            front: (0..80)
                .map(|i| FaceBlock::Text {
                    runs: vec![run(&format!("r{i}"), -1)],
                })
                .collect(),
            ..CardFace::default()
        };
        let (_, state) = screen(&long, false, 0, 100, 30);
        assert_eq!(state.overflow, 80 - 25);
    }

    #[test]
    fn atlas_cards_turn_pages() {
        let mut state = FaceState {
            page: 51,
            overflow: 60,
            ..FaceState::default()
        };
        state.scroll_down();
        assert_eq!(state.scroll, 51);
        state.scroll_down();
        assert_eq!(state.scroll, 54);
        state.scroll_up();
        assert_eq!(state.scroll, 51);
        state.scroll_up();
        assert_eq!(state.scroll, 0);
    }

    #[test]
    fn wrap_keeps_all_words() {
        let text = "uno due tre quattro parolalunghissimadavvero cinque";
        let chars: Vec<_> = text.chars().map(|c| (c, Style::default())).collect();
        let lines = wrap(&chars, 10);
        assert!(lines.iter().all(|l| l.width() <= 10));
        let joined: String = lines.iter().map(|l| l.to_string()).collect();
        assert_eq!(joined.replace(' ', ""), text.replace(' ', ""));
    }

    #[test]
    fn card_moves_inside_the_central_squares() {
        let (w, h) = (380, 97);
        let find = |text: &str, word: &str| {
            let chars: Vec<char> = text.chars().collect();
            let word: Vec<char> = word.chars().collect();
            let at = chars.windows(word.len()).position(|c| c == word).unwrap() as u16;
            (at % w, at / w)
        };
        let mut state = FaceState::default().next();
        let mut places = std::collections::HashSet::new();
        for _ in 0..60 {
            let mut shown = Vec::new();
            for answer in [false, true] {
                let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
                let mut media = MediaSession::new();
                terminal
                    .draw(|f| draw(f, f.area(), &face(), answer, &mut state, &mut media))
                    .unwrap();
                let cells = &terminal.backend().buffer().content;
                shown.push((
                    cells.iter().map(|c| c.symbol()).collect::<String>(),
                    state.bar,
                ));
            }
            // Turning the card moves neither the question nor the grades.
            let question = find(&shown[0].0, "Origine");
            assert_eq!(question, find(&shown[1].0, "Origine"));
            assert_eq!(shown[0].1, shown[1].1);
            let bar = shown[1].1;
            assert!(bar.x == question.0 && bar.y > question.1);
            let note = find(&shown[1].0, "NOTA");
            assert!(
                note.0 >= bar.x + BAR.width,
                "the notes leave room for the grades"
            );
            for (x, y) in [question, note, (bar.x + BAR.width, bar.y)] {
                assert!((w / 4 - 1..=w * 3 / 4 + 1).contains(&x), "{x}");
                assert!((h / 4 - 1..=h * 3 / 4 + 1).contains(&y), "{y}");
            }
            places.insert(question);
            let next = state.next();
            assert!((next.x - state.x).abs() + (next.y - state.y).abs() >= 0.4);
            state = next;
        }
        assert!(places.len() > 40);
    }

    /// Draws the faces of ANKI_TUI_FACES (a JSON list) at several window sizes: every
    /// cloze must be there, and opening them must not move the headers.
    #[test]
    #[ignore]
    fn faces_from_file() {
        let path = std::env::var("ANKI_TUI_FACES").unwrap();
        let faces: Vec<CardFace> = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        for (i, face) in faces.iter().enumerate() {
            let mut media = MediaSession::for_test();
            media.prepare_face((i as i64, false), &sources(face), false, "");
            for (w, h) in [(384u16, 98u16), (190, 48), (120, 40)] {
                let mut state = FaceState::default();
                let mut heads = Vec::new();
                for answer in [false, true] {
                    let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
                    let mut seen = Vec::new();
                    terminal
                        .draw(|f| {
                            media.begin_frame();
                            draw(f, f.area(), face, answer, &mut state, &mut media);
                            seen = f.buffer_mut().content.clone();
                        })
                        .unwrap();
                    let rows: Vec<String> = seen
                        .chunks(w as usize)
                        .map(|r| {
                            r.iter()
                                .map(|c| {
                                    if c.symbol().len() > 9 {
                                        "#"
                                    } else {
                                        c.symbol()
                                    }
                                })
                                .collect()
                        })
                        .collect();
                    heads.push(rows.iter().position(|r| r.contains("ORIGINE")));
                    let covered = rows.concat().matches("[...]").count();
                    println!(
                        "{i} {w}x{h} {answer} coperti={covered}/{} scorre={} pagina={}",
                        face.clozes, state.overflow, state.page
                    );
                    if std::env::var("ANKI_TUI_SHOW").is_ok_and(|n| n == i.to_string()) {
                        rows.iter().for_each(|r| println!("{}", r.trim_end()));
                    }
                }
                if heads[0] != heads[1] {
                    println!("SPOSTATA {i} {w}x{h} {heads:?}");
                }
            }
        }
    }

    /// Every plate of the real labels file, at several window sizes: the picture and all
    /// the names must be there. Run with ANKI_TUI_PROFILE and `--include-ignored`.
    #[test]
    #[ignore]
    fn all_plates_are_drawn() {
        let path = dirs::data_dir().unwrap().join("anki-tui/labels.json");
        let all: std::collections::BTreeMap<String, Vec<labels::Label>> =
            serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        let all: Vec<_> = all.into_iter().collect();
        let next = std::sync::atomic::AtomicUsize::new(0);
        std::thread::scope(|scope| {
            for _ in 0..12 {
                scope.spawn(|| loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some((source, found)) = all.get(i) else {
                        break;
                    };
                    let mut names: Vec<(usize, String)> =
                        found.iter().map(|l| (l.order, l.name.clone())).collect();
                    names.sort();
                    names.dedup();
                    let texts = |range: std::ops::Range<usize>| FaceColumn {
                        image: false,
                        blocks: range
                            .map(|i| FaceBlock::Text {
                                runs: vec![run(&names[i].1, i as i32)],
                            })
                            .collect(),
                    };
                    let half = names.len() / 2;
                    let face = CardFace {
                        front: vec![
                            FaceBlock::Text {
                                runs: vec![run("Titolo", -1)],
                            },
                            FaceBlock::Columns {
                                columns: vec![
                                    texts(0..half),
                                    FaceColumn {
                                        image: true,
                                        blocks: vec![FaceBlock::Image {
                                            source: source.clone(),
                                            cloze: -1,
                                        }],
                                    },
                                    texts(half..names.len()),
                                ],
                            },
                        ],
                        clozes: names.len(),
                        ..CardFace::default()
                    };
                    let mut media = MediaSession::for_test();
                    media.prepare_face((1, false), &sources(&face), true, "");
                    for (w, h) in [(384, 98), (190, 98), (190, 48), (120, 40), (100, 30)] {
                        for answer in [false, true] {
                            let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
                            let mut state = FaceState::default().next();
                            let mut seen = Vec::new();
                            LAST_HEADROOM.with(|h| h.set(0));
                            let result =
                                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                    terminal
                                        .draw(|f| {
                                            media.begin_frame();
                                            draw(
                                                f,
                                                f.area(),
                                                &face,
                                                answer,
                                                &mut state,
                                                &mut media,
                                            );
                                            seen = f.buffer_mut().content.clone();
                                        })
                                        .unwrap();
                                }));
                            let cells = &seen;
                            let shown = cells.iter().any(|c| c.symbol().len() > 1000);
                            // Nothing written on the first row of the picture.
                            let clean = cells
                                .iter()
                                .position(|c| c.symbol().len() > 1000)
                                .is_some_and(|i| {
                                    let data = cells[i].symbol();
                                    let start = data.find('[').unwrap() + 1;
                                    let end = data.find('X').unwrap();
                                    let wide: usize = data[start..end].parse().unwrap();
                                    cells[i + 1..i + wide].iter().all(|c| {
                                        c.diff_option == ratatui::buffer::CellDiffOption::Skip
                                    })
                                });
                            // The rows counted are really in the picture.
                            let counted = LAST_HEADROOM.with(|h| h.get());
                            let clean = clean && (counted > 0) == (media.rows_added(source) > 0);
                            if result.is_err() || !shown || !clean {
                                println!(
                                    "SENZA {source} {w}x{h} {answer} panic={} pulita={clean}",
                                    result.is_err()
                                );
                            }
                        }
                    }
                });
            }
        });
    }
}
