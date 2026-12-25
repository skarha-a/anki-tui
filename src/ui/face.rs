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

use crate::media_view::MediaSession;
use crate::models::{CardFace, FaceBlock, FaceRun};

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
}

fn height(items: &[Item]) -> u16 {
    items
        .iter()
        .map(|item| match item {
            Item::Line(_) => 1,
            Item::Image { size, .. } => size.height,
            Item::Columns(columns) => columns.iter().map(|c| height(&c.2)).max().unwrap_or(0),
        })
        .fold(0u16, u16::saturating_add)
}

fn width(items: &[Item]) -> u16 {
    items
        .iter()
        .map(|item| match item {
            Item::Line(line) => line.width() as u16,
            Item::Image { size, .. } => size.width,
            Item::Columns(columns) => columns.iter().map(|c| c.0 + c.1).max().unwrap_or(0),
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

struct Builder<'a> {
    media: &'a MediaSession,
    /// Clozes with an index >= this are still covered.
    revealed: usize,
    image_height: u16,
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
                    } else if let Some(size) = self
                        .media
                        .fit_size(source, Size::new(max, self.image_height))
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
                FaceBlock::Columns { columns } => {
                    // Desktop template: 20% text, 50% image, 20% text.
                    let gap = 2;
                    let images = columns.iter().filter(|c| c.image).count() as u16;
                    let texts = columns.len() as u16 - images;
                    let free = max.saturating_sub(gap * (columns.len() as u16).saturating_sub(1));
                    let text_w = (free / 4).clamp(8, 44);
                    let image_w = free.saturating_sub(text_w * texts) / images.max(1);
                    let mut x = 0;
                    let mut out = Vec::new();
                    for column in columns {
                        let w = if column.image { image_w } else { text_w };
                        let start = top + height(&items);
                        out.push((x, w, self.items(&column.blocks, w.max(1), start)));
                        x += w + gap;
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
            Item::Columns(columns) => {
                for (dx, _, items) in columns {
                    draw_items(frame, media, items, x + dx, row, clip);
                }
            }
            _ => {}
        }
        row += h;
    }
}

fn has_columns(blocks: &[FaceBlock]) -> bool {
    blocks
        .iter()
        .any(|b| matches!(b, FaceBlock::Columns { .. }))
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
    let home = center_box(clip);
    let answer_blocks = if face.answer_front.is_empty() {
        &face.front
    } else {
        &face.answer_front
    };
    // Question on the left, notes on the right; alone, it gets the whole width.
    let wide = has_columns(answer_blocks);
    let side_by_side = !wide && !face.extra.is_empty() && home.width >= 80;
    let gap = 4;
    // The card takes at most 85% of the squares: the rest is room to move.
    let roomy = |n: u16| if n >= 40 { n - n * 15 / 100 } else { n };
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
    let layout = |media: &MediaSession, answer: bool, revealed: usize, cap: u16| {
        let mut builder = Builder {
            media,
            revealed: if answer { usize::MAX } else { revealed },
            image_height: cap,
            placeholder: None,
            focus: None,
        };
        let blocks = if answer { answer_blocks } else { &face.front };
        let mut front = builder.items(blocks, column, 0);
        let mut back = Vec::new();
        if answer && !face.extra.is_empty() {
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
    let mut cap = box_h;
    let mut full = layout(media, true, 0, cap);
    while full.2 > box_h && cap > box_h / 3 {
        cap = (cap * 9 / 10).max(box_h / 3);
        full = layout(media, true, 0, cap);
    }
    while full.2 > clip.height && cap > 8 {
        cap = (cap * 4 / 5).max(8);
        full = layout(media, true, 0, cap);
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
    let tallest = full_total.max(total).min(clip.height);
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

    state.overflow = total.saturating_sub(clip.height);
    if !answer {
        if let Some(focus) = focus.filter(|_| state.overflow > 0) {
            state.scroll = state.scroll.max(focus.saturating_sub(clip.height));
        }
    }
    state.scroll = state.scroll.min(state.overflow);
    let y = top as i32 - state.scroll as i32;

    draw_items(frame, media, &front, x, y, clip);
    if side_by_side {
        draw_items(frame, media, &back, x + question_w + gap, y, clip);
    } else if !back.is_empty() {
        let y = y + height(&front) as i32 + 1;
        draw_items(frame, media, &back, x, y, clip);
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
}
