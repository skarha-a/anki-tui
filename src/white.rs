//! Atlas plates on white paper, shown on a dark terminal: the paper becomes transparent,
//! black labels and leader lines on it become light, the drawing itself stays opaque.

use image::{Rgba, RgbaImage};
use std::collections::VecDeque;

/// Labels and lines that lay on the paper (the terminal theme's text colour).
const INK: [f32; 3] = [232.0, 201.0, 198.0];
/// How far (pixels) the drawing may fade into the paper.
const FADE: u16 = 40;

/// `mask` grown by `r` pixels in every direction (square).
fn grow(mask: &[bool], w: usize, h: usize, r: usize) -> Vec<bool> {
    let pass = |src: &[bool], lines: usize, len: usize, at: &dyn Fn(usize, usize) -> usize| {
        let mut out = vec![false; src.len()];
        for line in 0..lines {
            let mut near = 0usize; // set pixels in the window
            for i in 0..len + r {
                if i < len && src[at(line, i)] {
                    near += 1;
                }
                if i > 2 * r && src[at(line, i - 2 * r - 1)] {
                    near -= 1;
                }
                if i >= r {
                    out[at(line, i - r)] = near > 0;
                }
            }
        }
        out
    };
    let rows = pass(mask, h, w, &|y, x| y * w + x);
    pass(&rows, w, h, &|x, y| y * w + x)
}

fn neighbours(i: usize, w: usize, h: usize) -> impl Iterator<Item = usize> {
    let (x, y) = (i % w, i / w);
    [
        (x > 0).then(|| i - 1),
        (x + 1 < w).then(|| i + 1),
        (y > 0).then(|| i - w),
        (y + 1 < h).then(|| i + w),
    ]
    .into_iter()
    .flatten()
}

/// White paper: every white region touching the border, plus the large ones cut off from it
/// only by leader lines. Those enclosed by the drawing (cavities, highlights) stay white.
fn paper(white: &[bool], pure: &[bool], grey: &[bool], w: usize, h: usize) -> Vec<bool> {
    let mut seen = vec![false; white.len()];
    let mut paper = vec![false; white.len()];
    let large = (w * h / 2000).max(30);
    let mut enclosed: Vec<Vec<usize>> = Vec::new();
    let mut region = Vec::new();
    for start in 0..white.len() {
        if !white[start] || seen[start] {
            continue;
        }
        region.clear();
        region.push(start);
        seen[start] = true;
        let (mut next, mut border, mut clean) = (0, false, 0usize);
        while next < region.len() {
            let i = region[next];
            next += 1;
            let (x, y) = (i % w, i / w);
            border |= x == 0 || y == 0 || x + 1 == w || y + 1 == h;
            clean += pure[i] as usize;
            for n in neighbours(i, w, h) {
                if white[n] && !seen[n] {
                    seen[n] = true;
                    region.push(n);
                }
            }
        }
        if border {
            for &i in &region {
                paper[i] = true;
            }
        } else if region.len() >= large && clean * 10 >= region.len() * 9 {
            // Only its outline is needed to see what is around it, but all of it to fill it.
            enclosed.push(region.clone());
        }
    }
    // Paper on the other side of a thin line, along more than a point of the outline. Again while
    // something changes: there may be several lines in a row.
    let line = (w.max(h) / 400).clamp(2, 6) + 4;
    while !enclosed.is_empty() {
        // Reached from the paper by crossing a line: a few grey pixels, never a tissue.
        let mut near = paper.clone();
        let mut front: Vec<usize> = (0..w * h).filter(|&i| paper[i]).collect();
        for _ in 0..line {
            let mut next = Vec::new();
            for &i in &front {
                for n in neighbours(i, w, h) {
                    if !near[n] && grey[n] && !white[n] {
                        near[n] = true;
                        next.push(n);
                    }
                }
            }
            front = next;
        }
        let before = enclosed.len();
        enclosed.retain(|region| {
            let outline = region
                .iter()
                .filter(|&&i| neighbours(i, w, h).any(|n| !white[n]));
            let (mut all, mut open) = (0usize, 0usize);
            for &i in outline {
                all += 1;
                open += neighbours(i, w, h).any(|n| near[n]) as usize;
            }
            let cut_off = open * 20 < all;
            if !cut_off {
                for &i in region {
                    paper[i] = true;
                }
            }
            cut_off
        });
        if enclosed.len() == before {
            break;
        }
    }
    paper
}

/// Every connected piece outside the paper, with its left, top, right and bottom.
fn pieces(paper: &[bool], w: usize, h: usize, mut found: impl FnMut(&[usize], [usize; 4])) {
    let mut seen = paper.to_vec();
    let mut region = Vec::new();
    for start in 0..w * h {
        if seen[start] {
            continue;
        }
        seen[start] = true;
        region.clear();
        region.push(start);
        let mut b = [w, h, 0, 0];
        let mut next = 0;
        while next < region.len() {
            let i = region[next];
            next += 1;
            let (x, y) = (i % w, i / w);
            b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
            for n in neighbours(i, w, h) {
                if !seen[n] {
                    seen[n] = true;
                    region.push(n);
                }
            }
        }
        found(&region, b);
    }
}

/// Start and end of the longest stretch where `keep` holds.
fn longest_run(range: std::ops::Range<u32>, keep: impl Fn(u32) -> bool) -> Option<(u32, u32)> {
    let (mut best, mut start) = (None, range.start);
    for i in range.clone() {
        if !keep(i) {
            start = i + 1;
        } else if best.is_none_or(|(a, b)| i + 1 - start > b - a) {
            best = Some((start, i + 1));
        }
    }
    best
}

/// Screenshots of a reader: cut the black bars around the page, if there are any.
fn without_bars(image: &RgbaImage) -> Option<(RgbaImage, (u32, u32))> {
    let (mut x0, mut y0, mut x1, mut y1) = (0, 0, image.width(), image.height());
    let black = |x: u32, y: u32| {
        let p = image.get_pixel(x, y);
        p[3] == 255 && p[0].max(p[1]).max(p[2]) < 40
    };
    // Icons and scribbles may interrupt a bar.
    let bar = |hits: usize, length: u32| hits * 10 >= length as usize * 6;
    // Twice: side bars hide the end of the others, and the other way round.
    for _ in 0..2 {
        let row = |y: u32| bar((x0..x1).filter(|&x| black(x, y)).count(), x1 - x0);
        (y0, y1) = longest_run(y0..y1, |y| !row(y))?;
        let column = |x: u32| bar((y0..y1).filter(|&y| black(x, y)).count(), y1 - y0);
        (x0, x1) = longest_run(x0..x1, |x| !column(x))?;
    }
    let (width, height) = (x1 - x0, y1 - y0);
    if (width, height) == image.dimensions() || width < 40 || height < 40 {
        return None;
    }
    // The first lines of the page are still blended with the bar.
    let page = image::imageops::crop_imm(image, x0 + 3, y0 + 3, width - 6, height - 6).to_image();
    Some((page, (x0 + 3, y0 + 3)))
}

/// The picture without its paper and empty margins, its colours at `level` brightness.
/// None when it is not a drawing on white (radiographs, photos...).
#[cfg(test)]
pub fn clear(image: &RgbaImage, level: f32) -> Option<RgbaImage> {
    clear_at(image, level).map(|(image, _)| image)
}

/// The same, with the point of the original where the cut picture starts.
pub fn clear_at(image: &RgbaImage, level: f32) -> Option<(RgbaImage, (u32, u32))> {
    let trimmed = without_bars(image);
    let (image, origin) = match &trimmed {
        Some((page, start)) => (page, *start),
        None => (image, (0, 0)),
    };
    let (w, h) = (image.width() as usize, image.height() as usize);
    if w < 16 || h < 16 {
        return None;
    }
    // Pixels that are already transparent count as paper.
    let rgb: Vec<[u8; 3]> = image
        .pixels()
        .map(|p| {
            let over = |c: u8| ((c as u32 * p[3] as u32 + 255 * (255 - p[3] as u32)) / 255) as u8;
            [over(p[0]), over(p[1]), over(p[2])]
        })
        .collect();
    let low = |i: usize| rgb[i][0].min(rgb[i][1]).min(rgb[i][2]);
    let chroma = |i: usize| rgb[i][0].max(rgb[i][1]).max(rgb[i][2]) - low(i);
    let white: Vec<bool> = (0..w * h)
        .map(|i| low(i) >= 236 && chroma(i) <= 14)
        .collect();
    let pure: Vec<bool> = (0..w * h).map(|i| low(i) >= 248).collect();
    let grey: Vec<bool> = (0..w * h).map(|i| chroma(i) < 40).collect();
    let edge: Vec<usize> = (0..w)
        .flat_map(|x| [x, (h - 1) * w + x])
        .chain((0..h).flat_map(|y| [y * w, y * w + w - 1]))
        .collect();
    if edge.iter().filter(|&&i| white[i]).count() * 3 < edge.len()
        || white.iter().filter(|&&v| v).count() * 8 < white.len()
    {
        return None;
    }
    let mut paper = paper(&white, &pure, &grey, w, h);
    // Flashcard pages: a coloured band with the title on top and the copyright line at the
    // bottom would keep the figure small. The card already has its own title.
    // (The band may be a gradient that starts white.)
    let printed = |y: &usize| !paper[y * w + w / 50];
    let start = (0..h * 3 / 100).find(printed).unwrap_or(0);
    let band = start + (start..h).take_while(printed).count();
    if (h * 3 / 100..h * 12 / 100).contains(&band)
        && (0..w * 6 / 10).all(|x| !paper[(start + band) / 2 * w + x])
    {
        paper[..(band + 3) * w].fill(true);
        paper[h * 96 / 100 * w..].fill(true);
    }
    // Letters, words of touching letters, numbered circles: low and grey. All of it is ink,
    // and white inside is paper too.
    let small = w.max(h) / 25;
    let mut text = vec![false; w * h];
    let mut holes = Vec::new();
    pieces(&paper, w, h, |region, b| {
        let grey = region.iter().filter(|&&i| chroma(i) < 40).count();
        if b[3] - b[1] <= small && b[2] - b[0] <= small * 6 && grey * 10 >= region.len() * 9 {
            for &i in region {
                text[i] = true;
            }
            holes.extend(region.iter().copied().filter(|&i| low(i) >= 215));
        }
    });
    for i in holes {
        paper[i] = true;
    }

    // What vanishes when the rest is shrunk by a few pixels is thin: text and lines.
    let r = (w.max(h) / 400).clamp(2, 6);
    let core: Vec<bool> = grow(&paper, w, h, r).iter().map(|v| !v).collect();
    let mut body = grow(&core, w, h, r + 1);
    for i in (0..w * h).filter(|&i| text[i]) {
        body[i] = false;
    }

    // Distance from the paper, only through pale colours: the soft edge of the drawing.
    let mut far = vec![u16::MAX; w * h];
    let mut queue: VecDeque<usize> = VecDeque::new();
    for i in 0..w * h {
        if paper[i] {
            far[i] = 0;
            queue.push_back(i);
        }
    }
    while let Some(i) = queue.pop_front() {
        if far[i] >= FADE {
            continue;
        }
        for n in neighbours(i, w, h) {
            if far[n] == u16::MAX && low(n) >= 200 && chroma(n) <= 60 {
                far[n] = far[i] + 1;
                queue.push_back(n);
            }
        }
    }

    let ink: Vec<bool> = (0..w * h)
        .map(|i| !paper[i] && !body[i] && chroma(i) < 40)
        .collect();
    let near_ink = grow(&ink, w, h, 2);
    let mut out = RgbaImage::new(w as u32, h as u32);
    for (i, pixel) in out.pixels_mut().enumerate() {
        let dark = 1.0 - low(i) as f32 / 255.0;
        // Colour that gives this pixel back when laid on white with this opacity.
        let unmix = |alpha: f32| {
            let c = |v: u8| {
                let v = v as f32 - 255.0 * (1.0 - alpha);
                (v / alpha.max(0.01)).clamp(0.0, 255.0) * level
            };
            [c(rgb[i][0]), c(rgb[i][1]), c(rgb[i][2])]
        };
        let (color, alpha) = if paper[i] {
            // Its colour still counts when the picture is scaled.
            (if near_ink[i] { INK } else { [0.0; 3] }, 0.0)
        } else if ink[i] {
            (INK, (dark / 0.6).min(1.0))
        } else if !body[i] {
            let alpha = (dark / 0.3).min(1.0);
            (unmix(alpha), alpha)
        } else if far[i] != u16::MAX {
            let inside = (far[i] as f32 / FADE as f32).powi(2);
            let alpha = (dark / 0.22).min(1.0);
            let alpha = alpha + (1.0 - alpha) * inside;
            (unmix(alpha), alpha)
        } else {
            (unmix(1.0), 1.0)
        };
        *pixel = Rgba([
            color[0] as u8,
            color[1] as u8,
            color[2] as u8,
            (alpha * 255.0) as u8,
        ]);
    }

    // Cut the empty margins; stray dots do not count.
    let mut frame: Option<[usize; 4]> = None;
    pieces(&paper, w, h, |_, b| {
        if (b[2] - b[0]).max(b[3] - b[1]) >= 12 {
            let f = frame.unwrap_or(b);
            frame = Some([
                f[0].min(b[0]),
                f[1].min(b[1]),
                f[2].max(b[2]),
                f[3].max(b[3]),
            ]);
        }
    });
    let [left, top, right, bottom] = frame?;
    let (x, y) = (left.saturating_sub(8), top.saturating_sub(8));
    let (width, height) = ((right + 9).min(w) - x, (bottom + 9).min(h) - y);
    let [x, y, width, height] = [x, y, width, height].map(|v| v as u32);
    let cut = image::imageops::crop_imm(&out, x, y, width, height).to_image();
    Some((cut, (origin.0 + x, origin.1 + y)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plate() -> RgbaImage {
        RgbaImage::from_fn(400, 300, |x, y| {
            let drawing = (100..200).contains(&x) && (100..200).contains(&y);
            if drawing && (140..146).contains(&x) && (140..146).contains(&y) {
                Rgba([255, 255, 255, 255]) // highlight
            } else if drawing {
                Rgba([200, 80, 60, 255])
            } else if (200..300).contains(&x) && (150..152).contains(&y) {
                Rgba([10, 10, 10, 255]) // leader line
            } else {
                Rgba([255, 255, 255, 255])
            }
        })
    }

    #[test]
    fn paper_goes_drawing_stays_lines_turn_light() {
        let out = clear(&plate(), 1.0).unwrap();
        // Margins cut to 8 pixels around the drawing and its line.
        assert_eq!((out.width(), out.height()), (216, 116));
        let at = |x: u32, y: u32| *out.get_pixel(x - 92, y - 92);
        assert_eq!(at(250, 120)[3], 0);
        assert_eq!(at(120, 120), Rgba([200, 80, 60, 255]));
        assert_eq!(at(142, 142), Rgba([255, 255, 255, 255]));
        let line = at(250, 150);
        assert!(line[3] > 240 && line[0] > 200, "{line:?}");
    }

    #[test]
    fn cavities_stay_pockets_between_lines_go() {
        let page = RgbaImage::from_fn(600, 400, |x, y| {
            let ring = (100..300).contains(&x) && (100..300).contains(&y);
            let cavity = (150..250).contains(&x) && (150..250).contains(&y);
            // A box of thin lines on the right side of the drawing.
            let frame = (300..500).contains(&x) && (150..250).contains(&y);
            let inside = (300..498).contains(&x) && (152..248).contains(&y);
            // A leader line from the paper into the cavity.
            let leader = (20..200).contains(&x) && (200..202).contains(&y);
            if leader || (frame && !inside) {
                Rgba([10, 10, 10, 255])
            } else if ring && !cavity {
                Rgba([200, 80, 60, 255])
            } else {
                Rgba([255, 255, 255, 255])
            }
        });
        let out = clear(&page, 1.0).unwrap();
        let at = |x: u32, y: u32| *out.get_pixel(x - 12, y - 92);
        assert_eq!(at(220, 170), Rgba([255, 255, 255, 255]));
        assert_eq!(at(400, 200)[3], 0);
        assert_eq!(at(50, 150)[3], 0);
    }

    #[test]
    fn dark_pictures_are_left_alone() {
        let radiograph = RgbaImage::from_pixel(200, 200, Rgba([20, 20, 20, 255]));
        assert!(clear(&radiograph, 1.0).is_none());
    }

    #[test]
    fn black_bars_go_too() {
        let mut screenshot = RgbaImage::from_pixel(500, 400, Rgba([0, 0, 0, 255]));
        image::imageops::replace(&mut screenshot, &plate(), 50, 50);
        let out = clear(&screenshot, 1.0).unwrap();
        assert_eq!((out.width(), out.height()), (216, 116));
    }

    #[test]
    fn title_band_and_copyright_go() {
        let page = RgbaImage::from_fn(300, 500, |x, y| match (x, y) {
            (_, 0..40) => Rgba([200, 80, 60, 255]),
            (100..200, 200..300) => Rgba([200, 80, 60, 255]),
            (100..200, 488..492) => Rgba([0, 0, 0, 255]),
            _ => Rgba([255, 255, 255, 255]),
        });
        let out = clear(&page, 1.0).unwrap();
        assert_eq!((out.width(), out.height()), (116, 116));
    }

    /// ANKI_TUI_WHITE_IN="a.png:b.png" ANKI_TUI_WHITE_OUT=dir cargo test ... -- --ignored
    #[test]
    #[ignore]
    fn convert_files() {
        let out = std::env::var("ANKI_TUI_WHITE_OUT").unwrap();
        for file in std::env::var("ANKI_TUI_WHITE_IN").unwrap().split(':') {
            let image = image::open(file).unwrap().into_rgba8();
            let start = std::time::Instant::now();
            let result = clear(&image, 0.68);
            let cleared = start.elapsed();
            if let Some(result) = &result {
                use ratatui_image::{picker::*, FilterType, Resize, ResizeEncodeRender};
                let start = std::time::Instant::now();
                let mut picker = Picker::halfblocks();
                picker.set_protocol_type(ProtocolType::Iterm2);
                let mut image = picker.new_resize_protocol(result.clone().into());
                let size = ratatui::layout::Size::new(180, 100);
                image.resize_encode(&Resize::Scale(Some(FilterType::Lanczos3)), size);
                println!("{file} clear {cleared:?} encode {:?}", start.elapsed());
            }
            if let Some(result) = result {
                let name = std::path::Path::new(file).file_name().unwrap();
                result.save(std::path::Path::new(&out).join(name)).unwrap();
            }
        }
    }

    /// ANKI_TUI_WHITE_LIST=file with one path per line: prints size before and after.
    #[test]
    #[ignore]
    fn measure_list() {
        let list = std::fs::read_to_string(std::env::var("ANKI_TUI_WHITE_LIST").unwrap()).unwrap();
        let files: Vec<&str> = list.lines().collect();
        std::thread::scope(|scope| {
            for part in files.chunks(files.len().div_ceil(8)) {
                scope.spawn(move || {
                    for file in part {
                        let image = image::open(file).unwrap().into_rgba8();
                        let out = clear(&image, 0.68)
                            .map(|o| (o.dimensions(), o.pixels().filter(|p| p[3] == 0).count()));
                        println!("SIZE {file} {:?} {out:?}", image.dimensions());
                    }
                });
            }
        });
    }

    /// ANKI_TUI_WHITE_LIST=file with one path per line, ANKI_TUI_WHITE_OUT=dir: saves the
    /// cleaned pictures and prints where each one starts in the original.
    #[test]
    #[ignore]
    fn export_list() {
        let out = std::path::PathBuf::from(std::env::var("ANKI_TUI_WHITE_OUT").unwrap());
        let level = std::env::var("ANKI_TUI_WHITE_LEVEL").map_or(0.68, |l| l.parse().unwrap());
        let list = std::fs::read_to_string(std::env::var("ANKI_TUI_WHITE_LIST").unwrap()).unwrap();
        let files: Vec<&str> = list.lines().collect();
        std::thread::scope(|scope| {
            for part in files.chunks(files.len().div_ceil(8)) {
                let out = &out;
                scope.spawn(move || {
                    for file in part {
                        let image = image::open(file).unwrap().into_rgba8();
                        let name = std::path::Path::new(file).file_name().unwrap();
                        let (result, (x, y)) = clear_at(&image, level).unwrap_or((image, (0, 0)));
                        let (w, h) = result.dimensions();
                        result.save(out.join(name)).unwrap();
                        println!("PLATE {} {x} {y} {w} {h}", name.to_string_lossy());
                    }
                });
            }
        });
    }
}
