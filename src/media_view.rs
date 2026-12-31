//! Study-time media: mpv for audio, ratatui-image (Kitty/Sixel/halfblocks) for images.

use anyhow::{bail, Context, Result};
use image::ImageReader;
use ratatui::Frame;
use ratatui_image::{
    picker::{Picker, ProtocolType},
    protocol::StatefulProtocol,
    FilterType, Resize, ResizeEncodeRender, StatefulImage,
};
use regex::Regex;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::OnceLock;

use crate::sync::paths;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MediaRef {
    Sound(String),
    Image(String),
}

#[derive(Debug, Clone)]
pub struct ParsedCardText {
    pub media: Vec<MediaRef>,
}

impl ParsedCardText {
    pub fn sound_count(&self) -> usize {
        self.media
            .iter()
            .filter(|m| matches!(m, MediaRef::Sound(_)))
            .count()
    }

    pub fn has_sound(&self) -> bool {
        self.sound_count() > 0
    }
}

/// Nerd Font md-play (U+F040A). Requires a Nerd Font in the terminal.
pub const NF_PLAY: &str = "󰐊";

/// Ordered pieces of a card field — preserves `<img>` position relative to text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FlowItem {
    Text(String),
    Image(String),
}

/// Split `raw` into text/image items in document order (img tags become Image items).
pub fn parse_flow(raw: &str) -> Vec<FlowItem> {
    let img_re = img_re();
    let mut items = Vec::new();
    let mut last = 0usize;
    for cap in img_re.captures_iter(raw) {
        let full = cap.get(0).expect("img match");
        let fname = cap.get(1).map(|m| m.as_str()).unwrap_or("").to_string();
        if full.start() > last {
            push_flow_text(
                &mut items,
                clean_text_segment(&raw[last..full.start()]),
                true,
            );
        }
        if !fname.is_empty() {
            items.push(FlowItem::Image(fname));
        }
        last = full.end();
    }
    if last < raw.len() {
        // After an <img>, keep blank lines that separate it from following text.
        push_flow_text(&mut items, clean_text_segment(&raw[last..]), false);
    }
    items
}

/// `trim_all`: true for text before an image (drop surrounding blank lines).
/// false for text after an image — keep blank lines that visually separate.
fn push_flow_text(items: &mut Vec<FlowItem>, chunk: String, trim_all: bool) {
    let chunk = if trim_all {
        chunk.trim().to_string()
    } else {
        // The char right after `>` is usually a newline ending the img line —
        // drop only that one; keep further blank lines as spacing under the image.
        let rest = chunk.strip_prefix('\n').unwrap_or(chunk.as_str());
        rest.trim_start_matches([' ', '\t'])
            .trim_end_matches([' ', '\t', '\r'])
            .to_string()
    };
    if chunk.is_empty() {
        return;
    }
    // Keep pure blank-line spacers (e.g. only `\n` left after the strip above).
    if trim_all || !chunk.trim().is_empty() || chunk.contains('\n') {
        items.push(FlowItem::Text(chunk));
    }
}

fn clean_text_segment(raw: &str) -> String {
    let sound_re = sound_re();
    let mut display = sound_re
        .replace_all(raw, format!(" {NF_PLAY} "))
        .into_owned();
    static STYLE: OnceLock<Regex> = OnceLock::new();
    let style_re = STYLE.get_or_init(|| {
        Regex::new(r"(?is)<(?:style|script)\b[^>]*>.*?</(?:style|script)>").expect("style regex")
    });
    display = style_re.replace_all(&display, "").into_owned();
    // Keep structural line breaks before stripping the remaining HTML tags.
    static BREAK: OnceLock<Regex> = OnceLock::new();
    let break_re = BREAK.get_or_init(|| {
        Regex::new(r"(?i)<(?:br|hr)\s*/?>|</(?:div|p|li|tr|h[1-6])\s*>").expect("break regex")
    });
    display = break_re.replace_all(&display, "\n").into_owned();
    let html_re = html_tag_re();
    display = html_re.replace_all(&display, "").into_owned();
    display
        .replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&rarr;", "→")
}

pub fn parse_card_text(raw: &str) -> ParsedCardText {
    let flow = parse_flow(raw);
    let mut media = Vec::new();
    // Also collect sounds from original (parse_flow only keeps images as items).
    for cap in sound_re().captures_iter(raw) {
        let fname = cap.get(1).map(|m| m.as_str()).unwrap_or("").to_string();
        if !fname.is_empty() {
            media.push(MediaRef::Sound(fname));
        }
    }

    for item in flow {
        match item {
            FlowItem::Text(_) => {}
            FlowItem::Image(f) => {
                media.push(MediaRef::Image(f));
            }
        }
    }

    ParsedCardText { media }
}

fn sound_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)\[sound:([^\]]+)\]").expect("sound regex"))
}

fn img_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r#"(?i)<img[^>]+src\s*=\s*["']([^"']+)["'][^>]*>"#).expect("img regex")
    })
}

fn html_tag_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?is)<[^>]+>").expect("html regex"))
}

/// `<img src>` may be URL-encoded ("a%20b.png").
fn percent_decode(name: &str) -> String {
    let bytes = name.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = name
            .get(i + 1..i + 3)
            .filter(|_| bytes[i] == b'%')
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        out.push(hex.unwrap_or(bytes[i]));
        i += if hex.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).replace(['/', '\\'], "_")
}

pub fn media_path(fname: &str) -> Result<PathBuf> {
    let folder = paths::media_folder()?;
    let name = Path::new(fname)
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| fname.to_string());
    let mut path = folder.join(&name);
    if !path.exists() && name.contains('%') {
        path = folder.join(percent_decode(&name));
    }
    if !path.exists() {
        bail!("media file missing: {name} under {}", folder.display());
    }
    Ok(path)
}

/// Anki card zoom (1.4) x screen scale (1.25).
fn image_zoom() -> f32 {
    static ZOOM: OnceLock<f32> = OnceLock::new();
    *ZOOM.get_or_init(|| {
        std::env::var("ANKI_TUI_ZOOM")
            .ok()
            .and_then(|v| v.parse::<f32>().ok())
            .unwrap_or(1.0)
            .clamp(0.25, 8.0)
    })
}

/// OLED: images at the same opacity as the desktop template (over black).
fn image_level() -> f32 {
    static LEVEL: OnceLock<f32> = OnceLock::new();
    *LEVEL.get_or_init(|| {
        std::env::var("ANKI_TUI_IMG")
            .ok()
            .and_then(|v| v.parse::<f32>().ok())
            .unwrap_or(1.0)
            .clamp(0.05, 1.0)
    })
}

/// Under the mouse: 0.8 on the desktop cards, times their overall 0.85.
fn zoom_level() -> f32 {
    image_level().max(0.68)
}

fn dim_image(image: image::DynamicImage, level: f32) -> image::DynamicImage {
    if level >= 1.0 {
        return image;
    }
    let mut pixels = image.into_rgba8();
    for pixel in pixels.pixels_mut() {
        let alpha = pixel[3] as f32 / 255.0 * level;
        for channel in 0..3 {
            pixel[channel] = (pixel[channel] as f32 * alpha) as u8;
        }
        pixel[3] = 255;
    }
    image::DynamicImage::ImageRgba8(pixels)
}

pub fn kitty_supported() -> bool {
    if std::env::var_os("KITTY_WINDOW_ID").is_some() {
        return true;
    }
    if std::env::var_os("KITTY_PID").is_some() {
        return true;
    }
    if std::env::var_os("WEZTERM_EXECUTABLE").is_some() {
        return true;
    }
    if std::env::var("TERM")
        .map(|t| {
            let t = t.to_ascii_lowercase();
            t.contains("kitty") || t.contains("wezterm")
        })
        .unwrap_or(false)
    {
        return true;
    }
    std::env::var("TERM_PROGRAM")
        .map(|t| {
            let t = t.to_ascii_lowercase();
            t.contains("kitty") || t.contains("wezterm")
        })
        .unwrap_or(false)
}

pub fn mpv_available() -> bool {
    Command::new("mpv")
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// The picture and the point of the file where it starts (its margins may be cut).
fn read_image(
    fname: &str,
    level: f32,
    clear_white: bool,
) -> Result<(image::DynamicImage, (u32, u32))> {
    let path = media_path(fname)?;
    let bytes = std::fs::read(&path).with_context(|| format!("read {}", path.display()))?;
    let image = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .context("guess image format")
        .and_then(|reader| reader.decode().context("decode image"))?;
    // Without the glare of the paper the drawing can be brighter.
    let cleared = clear_white
        .then(|| crate::white::clear_at(&image.to_rgba8(), zoom_level()))
        .flatten();
    Ok(match cleared {
        Some((image, start)) => (image::DynamicImage::ImageRgba8(image), start),
        None => (dim_image(image, level), (0, 0)),
    })
}

struct Zoom {
    source: String,
    area: ratatui::layout::Rect,
    full: bool,
    image: StatefulProtocol,
}

/// Active media playback / display session for the study screen.
pub struct MediaSession {
    player: Option<Child>,
    /// Answer sound; separate so the next card does not cut it off.
    effect: Option<Child>,
    picker: Option<Picker>,
    images: Vec<(String, StatefulProtocol)>,
    /// Where the images of the current frame are.
    placed: Vec<(String, ratatui::layout::Rect)>,
    /// Enlarged image under the mouse.
    zoom: Option<Zoom>,
    /// Original size in pixels, by file name.
    pixels: std::collections::HashMap<String, (u32, u32)>,
    /// Atlas pictures as they were read, and the parts darkened under the names.
    plates: std::collections::HashMap<String, (image::DynamicImage, Vec<[u32; 4]>)>,
    /// Where the shown part starts in the file, by file name.
    starts: std::collections::HashMap<String, (u32, u32)>,
    last_key: Option<(i64, bool)>,
    last_image_sources: Vec<String>,
    /// Atlas card: white paper becomes transparent.
    clear_white: bool,
    pub last_image_status: Option<String>,
}

impl Default for MediaSession {
    fn default() -> Self {
        Self::new()
    }
}

impl MediaSession {
    pub fn new() -> Self {
        Self {
            player: None,
            effect: None,
            picker: None,
            images: Vec::new(),
            placed: Vec::new(),
            zoom: None,
            pixels: std::collections::HashMap::new(),
            plates: std::collections::HashMap::new(),
            starts: std::collections::HashMap::new(),
            last_key: None,
            last_image_sources: Vec::new(),
            clear_white: false,
            last_image_status: None,
        }
    }

    /// Detect terminal graphics capability. Call once after `ratatui::init()`.
    pub fn init_picker(&mut self) {
        if self.picker.is_some() {
            return;
        }
        let picker = match Picker::from_query_stdio() {
            Ok(mut p) => {
                // The library only knows Konsole's Sixel/Kitty problems and falls back to
                // blocks; Konsole does draw iTerm2 inline images at full resolution.
                let konsole = std::env::var("KONSOLE_VERSION").is_ok_and(|v| !v.is_empty());
                if konsole && p.protocol_type() == ProtocolType::Halfblocks {
                    p.set_protocol_type(ProtocolType::Iterm2);
                }
                p
            }
            Err(_) => {
                // Fallback when capability query fails (e.g. nested TERM).
                let mut p = Picker::halfblocks();
                if kitty_supported() {
                    p.set_protocol_type(ProtocolType::Kitty);
                }
                p
            }
        };
        self.picker = Some(picker);
    }

    /// Same terminal as another session: no need to ask it again.
    pub fn init_like(&mut self, other: &Self) {
        if self.picker.is_none() {
            self.picker.clone_from(&other.picker);
        }
    }

    #[cfg(test)]
    pub fn for_test() -> Self {
        let mut media = Self::new();
        let mut picker = Picker::halfblocks();
        picker.set_protocol_type(ProtocolType::Iterm2);
        media.picker = Some(picker);
        media
    }

    /// Drop detected picker (e.g. after TUI suspend/restore).
    pub fn picker_reset(&mut self) {
        self.picker = None;
        self.clear_images();
        self.last_key = None;
    }

    pub fn has_ready_image_for(&self, source: &str) -> bool {
        self.images.iter().any(|(name, _)| name == source)
    }

    pub fn stop_audio(&mut self) {
        if let Some(mut child) = self.player.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    pub fn clear_images(&mut self) {
        self.images.clear();
        self.plates.clear();
        self.placed.clear();
        self.zoom = None;
        self.last_image_sources.clear();
    }

    pub fn reset(&mut self) {
        self.stop_audio();
        self.clear_images();
        self.last_key = None;
        self.last_image_status = None;
    }

    /// Load / refresh image + autoplay audio when the visible card side changes.
    pub fn prepare_card(
        &mut self,
        card_id: i64,
        answer_shown: bool,
        answer_includes_question: bool,
        front: &str,
        back: &str,
    ) -> Result<()> {
        self.init_picker();

        let key = (card_id, answer_shown);
        let text = if answer_shown && !answer_includes_question {
            format!("{front}\n{back}")
        } else if answer_shown {
            back.to_string()
        } else {
            front.to_string()
        };
        let parsed = parse_card_text(&text);
        let image_sources: Vec<String> = parsed
            .media
            .iter()
            .filter_map(|media| match media {
                MediaRef::Image(source) => Some(source.clone()),
                MediaRef::Sound(_) => None,
            })
            .collect();

        let side_changed = self.last_key != Some(key);
        self.last_key = Some(key);

        if side_changed {
            self.stop_audio();
            let sounds: Vec<_> = parsed
                .media
                .iter()
                .filter_map(|m| match m {
                    MediaRef::Sound(f) => Some(f.as_str()),
                    _ => None,
                })
                .collect();
            if !sounds.is_empty() {
                if let Ok(paths) = sounds
                    .iter()
                    .map(|f| media_path(f))
                    .collect::<Result<Vec<_>>>()
                {
                    let _ = self.play_mpv_playlist(&paths);
                }
            }
        }

        if image_sources == self.last_image_sources {
            return Ok(());
        }

        self.images.clear();
        self.last_image_sources = image_sources.clone();
        self.last_image_status = None;
        for source in image_sources {
            match self.load_image(&source) {
                Ok(protocol) => self.images.push((source, protocol)),
                Err(error) => {
                    if self.last_image_status.is_none() {
                        self.last_image_status = Some(format!("img: {error:#}"));
                    }
                }
            }
        }
        Ok(())
    }

    /// Study screen: load every image of the card once, and play its sounds when
    /// the visible side changes.
    pub fn prepare_face(
        &mut self,
        key: (i64, bool),
        images: &[String],
        clear_white: bool,
        sounds_html: &str,
    ) {
        self.init_picker();
        if self.last_key != Some(key) {
            self.last_key = Some(key);
            self.stop_audio();
            let mut paths: Vec<PathBuf> = Vec::new();
            for cap in sound_re().captures_iter(sounds_html) {
                if let Ok(path) = media_path(&cap[1]) {
                    if !paths.contains(&path) {
                        paths.push(path);
                    }
                }
            }
            let _ = self.play_mpv_playlist(&paths);
        }
        if images == self.last_image_sources && clear_white == self.clear_white {
            return;
        }
        self.clear_white = clear_white;
        self.images.clear();
        self.plates.clear();
        self.zoom = None;
        self.last_image_sources = images.to_vec();
        // Read and cleaned all at once: a plate takes a moment.
        let read: Vec<_> = std::thread::scope(|scope| {
            let jobs: Vec<_> = images
                .iter()
                .map(|source| scope.spawn(move || read_image(source, image_level(), clear_white)))
                .collect();
            jobs.into_iter().map(|job| job.join()).collect()
        });
        for (source, image) in images.iter().zip(read) {
            if let Ok(Ok((image, start))) = image {
                self.starts.insert(source.clone(), start);
                if clear_white && !crate::labels::of(source).is_empty() {
                    self.plates
                        .insert(source.clone(), (image.clone(), Vec::new()));
                }
                if let Ok(image) = self.show_image(source, image) {
                    self.images.push((source.clone(), image));
                }
            }
        }
    }

    /// Random file from the folders of the desktop "Answer Sounds" add-on.
    pub fn play_answer_sound(&mut self, kind: &str) {
        let folder = match std::env::var_os("ANKI_TUI_SOUNDS") {
            Some(dir) if !dir.is_empty() => PathBuf::from(dir).join(kind),
            _ => return,
        };
        let mut files: Vec<PathBuf> = std::fs::read_dir(folder)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| {
                path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                    ["mp3", "wav", "ogg", "opus", "flac", "m4a", "aac"]
                        .contains(&e.to_ascii_lowercase().as_str())
                })
            })
            .collect();
        if files.is_empty() {
            return;
        }
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos() as usize / 1000);
        let file = files.swap_remove(nanos % files.len());
        if let Some(mut old) = self.effect.take() {
            let _ = old.kill();
            let _ = old.wait();
        }
        self.effect = Command::new("mpv")
            .args([
                "--no-config",
                "--no-video",
                "--no-terminal",
                "--audio-channels=7.1,5.1,stereo",
            ])
            .arg(file)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .ok();
    }

    pub fn begin_frame(&mut self) {
        self.placed.clear();
    }

    /// Mouse over an image: enlarge it 1.5x like the desktop cards (`full`, after a
    /// click: as large as the screen allows) and make it brighter.
    /// Returns true when the picture on screen must change.
    pub fn hover(
        &mut self,
        mouse: ratatui::layout::Position,
        click: bool,
        screen: ratatui::layout::Rect,
    ) -> bool {
        // A plate is already as large as it can be, and its names are written around it:
        // only a click covers them, and the next click brings them back.
        if self.clear_white && (self.zoom.is_some() || !click) {
            let inside = self.zoom.as_ref().is_some_and(|z| z.area.contains(mouse));
            return (click || !inside) && self.zoom.take().is_some();
        }
        let target = match &self.zoom {
            Some(zoom) if zoom.area.contains(mouse) => {
                if !click {
                    return false;
                }
                Some((zoom.source.clone(), !zoom.full))
            }
            _ => self
                .placed
                .iter()
                .find(|(_, area)| area.contains(mouse))
                .map(|(source, _)| (source.clone(), click)),
        };
        let Some((source, full)) = target else {
            return self.zoom.take().is_some();
        };
        let Some(base) = self.placed.iter().find(|(s, _)| *s == source).map(|p| p.1) else {
            return self.zoom.take().is_some();
        };
        let mut scale = (screen.width as f32 / base.width.max(1) as f32)
            .min(screen.height as f32 / base.height.max(1) as f32);
        if !full {
            scale = scale.min(1.5);
        }
        let scale = scale.max(1.0);
        let width = ((base.width as f32 * scale) as u16).min(screen.width);
        let height = ((base.height as f32 * scale) as u16).min(screen.height);
        // Centred on the original, but always inside the screen: the mouse stays on it.
        let place = |start: u16, old: u16, new: u16, low: u16, high: u16| {
            (start + old / 2)
                .saturating_sub(new / 2)
                .clamp(low, high - new)
        };
        let area = ratatui::layout::Rect::new(
            place(base.x, base.width, width, screen.x, screen.right()),
            place(base.y, base.height, height, screen.y, screen.bottom()),
            width,
            height,
        );
        let image = match self.zoom.take() {
            Some(zoom) if zoom.source == source => Some(zoom.image),
            _ => self.open_image(&source, zoom_level()).ok(),
        };
        self.zoom = image.map(|mut image| {
            // Encode now, while the old picture is still up: doing it after the
            // screen has been cleared shows an empty screen for a moment.
            let resize = Resize::Scale(Some(FilterType::Lanczos3));
            let size = ratatui::layout::Size::new(area.width, area.height);
            if let Some(size) = image.needs_resize(&resize, size) {
                image.resize_encode(&resize, size);
            }
            Zoom {
                source,
                area,
                full,
                image,
            }
        });
        true
    }

    /// Drop the enlarged image (card or side changed). True if there was one.
    pub fn end_zoom(&mut self) -> bool {
        self.zoom.take().is_some()
    }

    pub fn zoom_area(&self) -> Option<ratatui::layout::Rect> {
        self.zoom.as_ref().map(|zoom| zoom.area)
    }

    pub fn draw_zoom(&mut self, frame: &mut Frame) {
        if let Some(zoom) = self.zoom.as_mut() {
            frame.render_widget(ratatui::widgets::Clear, zoom.area);
            frame.render_stateful_widget(
                StatefulImage::new().resize(Resize::Scale(Some(FilterType::Lanczos3))),
                zoom.area,
                &mut zoom.image,
            );
        }
    }

    /// `enlarge`: as large as `max` allows, whatever the size of the file.
    pub fn fit_size(
        &self,
        source: &str,
        max: ratatui::layout::Size,
        enlarge: bool,
    ) -> Option<ratatui::layout::Size> {
        self.images.iter().find(|(name, _)| name == source)?;
        let (w, h) = *self.pixels.get(source)?;
        let font = self.picker.as_ref()?.font_size();
        let (font_w, font_h) = (font.width.max(1) as f32, font.height.max(1) as f32);
        let (w, h) = (w.max(1) as f32, h.max(1) as f32);
        // Small pictures are enlarged as much as the desktop cards do, never more.
        let limit = if enlarge { 4.0 } else { image_zoom() };
        let scale = limit
            .min(max.width as f32 * font_w / w)
            .min(max.height as f32 * font_h / h);
        Some(ratatui::layout::Size::new(
            ((w * scale / font_w).ceil() as u16).clamp(1, max.width.max(1)),
            ((h * scale / font_h).ceil() as u16).clamp(1, max.height.max(1)),
        ))
    }

    /// Point of the file, in cells from the corner of the picture shown at this size.
    pub fn cell_of(
        &self,
        source: &str,
        size: ratatui::layout::Size,
        (x, y): (f32, f32),
    ) -> Option<(f32, f32)> {
        let (w, h) = *self.pixels.get(source)?;
        let (left, top) = self.starts.get(source).copied().unwrap_or_default();
        let font = self.picker.as_ref()?.font_size();
        let (font_w, font_h) = (font.width.max(1) as f32, font.height.max(1) as f32);
        // The picture keeps its shape: it may leave part of the last cells empty.
        let scale = (size.width as f32 * font_w / w.max(1) as f32)
            .min(size.height as f32 * font_h / h.max(1) as f32);
        Some((
            (x - left as f32) * scale / font_w,
            (y - top as f32) * scale / font_h,
        ))
    }

    /// Darken the picture under these texts (cells from its corner). The terminal paints
    /// the background of a cell under the picture, so it has to be done in the picture.
    pub fn shade(
        &mut self,
        source: &str,
        size: ratatui::layout::Size,
        headroom: u16,
        texts: &[crate::labels::Block],
    ) {
        let (Some((plate, done)), Some(picker)) =
            (self.plates.get_mut(source), self.picker.as_ref())
        else {
            return;
        };
        let font = picker.font_size();
        let (font_w, font_h) = (font.width.max(1) as f32, font.height.max(1) as f32);
        let (w, h) = (plate.width() as f32, plate.height() as f32);
        let scale = (size.width as f32 * font_w / w).min(size.height as f32 * font_h / h);
        let above = (headroom as f32 * font_h / scale) as u32;
        let mut parts: Vec<[u32; 4]> = texts
            .iter()
            .map(|b| {
                let x = |cells: f32| (cells * font_w / scale).clamp(0.0, w) as u32;
                let y = |cells: f32| (cells * font_h / scale).clamp(0.0, h) as u32;
                [
                    x(b.x as f32 - 0.5),
                    y(b.y as f32),
                    x((b.x + b.w) as f32 + 0.5),
                    y((b.y + b.h) as f32),
                ]
            })
            .collect();
        if above > 0 {
            // Darkens nothing: it only tells this picture from the one without rows.
            parts.push([0, 0, 0, above]);
        }
        if parts == *done {
            return;
        }
        let mut pixels = plate.to_rgba8();
        for &[x0, y0, x1, y1] in &parts {
            for y in y0..y1.min(pixels.height()) {
                for x in x0..x1 {
                    let pixel = pixels.get_pixel_mut(x, y);
                    for channel in 0..3 {
                        pixel[channel] = (pixel[channel] as u16 / 5) as u8;
                    }
                }
            }
        }
        *done = parts;
        if above > 0 {
            let mut taller = image::RgbaImage::new(pixels.width(), pixels.height() + above);
            image::imageops::replace(&mut taller, &pixels, 0, above as i64);
            pixels = taller;
        }
        let shaded = picker.new_resize_protocol(image::DynamicImage::ImageRgba8(pixels));
        if let Some((_, shown)) = self.images.iter_mut().find(|(name, _)| name == source) {
            *shown = shaded;
        }
    }

    pub fn render_exact(&mut self, frame: &mut Frame, area: ratatui::layout::Rect, source: &str) {
        self.render_plate(frame, area, 0, source);
    }

    /// Empty pixels on top of the picture, as `shade` left it.
    #[cfg(test)]
    pub fn rows_added(&self, source: &str) -> u32 {
        let done = self.plates.get(source).map(|plate| plate.1.as_slice());
        match done.and_then(|parts| parts.last()) {
            Some(&[0, 0, 0, above]) => above,
            _ => 0,
        }
    }

    /// `headroom`: empty rows that `shade` has put on top of the picture.
    pub fn render_plate(
        &mut self,
        frame: &mut Frame,
        area: ratatui::layout::Rect,
        headroom: u16,
        source: &str,
    ) {
        self.placed.push((source.to_string(), area));
        let area = ratatui::layout::Rect::new(
            area.x,
            area.y - headroom,
            area.width,
            area.height + headroom,
        );
        // Terminal images cannot overlap: leave out those under the enlarged one.
        if self.zoom.as_ref().is_some_and(|z| z.area.intersects(area)) {
            return;
        }
        if let Some((_, proto)) = self.images.iter_mut().find(|(name, _)| name == source) {
            // The library's default filter is nearest-neighbour.
            frame.render_stateful_widget(
                StatefulImage::new().resize(Resize::Scale(Some(FilterType::Lanczos3))),
                area,
                proto,
            );
        }
    }

    fn load_image(&mut self, fname: &str) -> Result<StatefulProtocol> {
        self.open_image(fname, image_level())
    }

    fn open_image(&mut self, fname: &str, level: f32) -> Result<StatefulProtocol> {
        let (image, start) = read_image(fname, level, self.clear_white)?;
        self.starts.insert(fname.to_string(), start);
        self.show_image(fname, image)
    }

    fn show_image(&mut self, fname: &str, image: image::DynamicImage) -> Result<StatefulProtocol> {
        let Some(picker) = self.picker.as_ref() else {
            bail!("picker not ready");
        };
        self.pixels
            .insert(fname.to_string(), (image.width(), image.height()));
        Ok(picker.new_resize_protocol(image))
    }

    pub fn image_cell_size_for(
        &self,
        source: &str,
        max: ratatui::layout::Size,
    ) -> Option<ratatui::layout::Size> {
        let (_, proto) = self.images.iter().find(|(name, _)| name == source)?;
        self.protocol_cell_size(proto, max)
    }

    fn protocol_cell_size(
        &self,
        proto: &StatefulProtocol,
        max: ratatui::layout::Size,
    ) -> Option<ratatui::layout::Size> {
        // Cap so Fit does not upscale into a giant empty placement.
        let capped = ratatui::layout::Size::new(max.width.clamp(4, 48), max.height.clamp(4, 18));
        Some(proto.size_for(Resize::Fit(None), capped))
    }

    pub fn render_image_for(
        &mut self,
        frame: &mut Frame,
        area: ratatui::layout::Rect,
        source: &str,
    ) {
        if area.width < 2 || area.height < 2 {
            return;
        }
        let needed = self
            .image_cell_size_for(source, ratatui::layout::Size::new(area.width, area.height))
            .unwrap_or(ratatui::layout::Size::new(area.width, area.height));
        let w = needed.width.min(area.width).max(1);
        let h = needed.height.min(area.height).max(1);
        let centered = ratatui::layout::Rect {
            x: area.x + (area.width.saturating_sub(w)) / 2,
            y: area.y + (area.height.saturating_sub(h)) / 2,
            width: w,
            height: h,
        };
        let Some((_, proto)) = self.images.iter_mut().find(|(name, _)| name == source) else {
            return;
        };
        let widget = StatefulImage::new().resize(Resize::Fit(None));
        frame.render_stateful_widget(widget, centered, proto);
    }

    pub fn replay_sounds(
        &mut self,
        front: &str,
        back: &str,
        answer_shown: bool,
        answer_includes_question: bool,
    ) -> Result<String> {
        if !mpv_available() {
            bail!("mpv not found — install mpv to play audio");
        }
        let text = if answer_shown && !answer_includes_question {
            format!("{front}\n{back}")
        } else if answer_shown {
            back.to_string()
        } else {
            front.to_string()
        };
        let parsed = parse_card_text(&text);
        let sounds: Vec<_> = parsed
            .media
            .iter()
            .filter_map(|m| match m {
                MediaRef::Sound(f) => Some(f.as_str()),
                _ => None,
            })
            .collect();
        if sounds.is_empty() {
            return Ok(tr!("Nessun audio su questo lato", "No audio on this side").into());
        }
        let paths: Result<Vec<_>, _> = sounds.iter().map(|f| media_path(f)).collect();
        let paths = paths?;
        self.stop_audio();
        self.play_mpv_playlist(&paths)?;
        Ok(trf!(
            "Riproduzione con mpv: {} file",
            "Playing {} file(s) via mpv",
            paths.len()
        ))
    }

    fn play_mpv_playlist(&mut self, paths: &[PathBuf]) -> Result<()> {
        if paths.is_empty() {
            return Ok(());
        }
        self.stop_audio();
        let mut cmd = Command::new("mpv");
        cmd.args([
            "--no-terminal",
            "--force-window=no",
            "--audio-display=no",
            "--keep-open=no",
        ]);
        for p in paths {
            cmd.arg(p);
        }
        let child = cmd
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .context("spawn mpv playlist")?;
        self.player = Some(child);
        Ok(())
    }
}

impl Drop for MediaSession {
    fn drop(&mut self) {
        self.stop_audio();
        if let Some(mut effect) = self.effect.take() {
            let _ = effect.kill();
            let _ = effect.wait();
        }
        self.clear_images();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sound_and_img() {
        let p = parse_card_text(r#"Hello [sound:foo.mp3]<br><img src="bar.png" alt="x"> world"#);
        assert!(p.media.contains(&MediaRef::Sound("foo.mp3".into())));
        assert!(p.media.contains(&MediaRef::Image("bar.png".into())));
        assert!(p.has_sound());
        assert_eq!(p.sound_count(), 1);
    }

    #[test]
    fn flow_keeps_img_before_following_text() {
        let flow = parse_flow("<img src=\"apple.jpeg\">\n苹果");
        assert_eq!(
            flow,
            vec![
                FlowItem::Image("apple.jpeg".into()),
                FlowItem::Text("苹果".into()),
            ]
        );
    }

    #[test]
    fn flow_keeps_blank_line_under_img() {
        // Field: <img…>\n\n苹果  → one blank line under the image
        let flow = parse_flow("<img src=\"apple.jpeg\">\n\n苹果");
        assert_eq!(
            flow,
            vec![
                FlowItem::Image("apple.jpeg".into()),
                FlowItem::Text("\n苹果".into()),
            ]
        );
    }

    #[test]
    fn hover_enlarges_inside_the_screen() {
        use ratatui::layout::{Position, Rect};
        let mut media = MediaSession::new();
        media.picker = Some(Picker::halfblocks());
        let screen = Rect::new(0, 0, 200, 50);
        let base = Rect::new(170, 2, 30, 20);
        media.placed.push(("a.png".into(), base));
        let image =
            || Picker::halfblocks().new_resize_protocol(image::DynamicImage::new_rgb8(30, 40));
        media.zoom = Some(Zoom {
            source: "a.png".into(),
            area: base,
            full: false,
            image: image(),
        });
        // Still on the image: nothing to redraw. Click: as large as possible.
        assert!(!media.hover(Position::new(180, 5), false, screen));
        assert!(media.hover(Position::new(180, 5), true, screen));
        let zoom = media.zoom.as_ref().unwrap();
        assert!(zoom.full && zoom.area.height == 50);
        assert_eq!(zoom.area.intersection(screen), zoom.area);
        assert!(zoom.area.contains(Position::new(180, 5)));
        // Mouse away: back to normal, once.
        assert!(media.hover(Position::new(5, 40), false, screen));
        assert!(media.zoom.is_none());
        assert!(!media.hover(Position::new(5, 40), false, screen));

        // Plates: the mouse passing over does nothing; a click enlarges, another restores.
        media.clear_white = true;
        assert!(!media.hover(Position::new(180, 5), false, screen));
        media.zoom = Some(Zoom {
            source: "a.png".into(),
            area: screen,
            full: true,
            image: image(),
        });
        assert!(!media.hover(Position::new(180, 5), false, screen));
        assert!(media.hover(Position::new(180, 5), true, screen));
        assert!(media.zoom.is_none());
    }
}
