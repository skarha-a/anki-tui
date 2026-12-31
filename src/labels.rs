//! Where the names of an atlas plate go: next to the leader line of each one.
//!
//! The places come from a file prepared once (`labels.json`): for every picture, the
//! names with the point (pixels of the original file) where the text touches its line.
//! Cards and names that are not in it keep the usual lists beside the picture.

use ratatui::layout::Size;
use serde::Deserialize;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::OnceLock;

/// Side of the point where the text goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Left,
    Right,
    Above,
    Below,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Label {
    pub name: String,
    /// Position of the name on the card: tells equal names apart.
    pub order: usize,
    pub x: f32,
    pub y: f32,
    pub side: Side,
    /// It falls on the drawing: it needs a background to be read.
    #[serde(default)]
    pub over: bool,
    /// Number on the plate, written before the name when the text cannot be next to it.
    #[serde(default)]
    pub number: Option<u32>,
}

fn file() -> Option<PathBuf> {
    match std::env::var_os("ANKI_TUI_LABELS") {
        Some(path) => (!path.is_empty()).then(|| path.into()),
        None => Some(dirs::data_dir()?.join("anki-tui").join("labels.json")),
    }
}

/// Labels of a picture; empty when it is not in the file.
pub fn of(source: &str) -> &'static [Label] {
    static ALL: OnceLock<HashMap<String, Vec<Label>>> = OnceLock::new();
    ALL.get_or_init(|| {
        file()
            .and_then(|path| std::fs::read(path).ok())
            .and_then(|text| serde_json::from_slice(&text).ok())
            .unwrap_or_default()
    })
    .get(source)
    .map_or(&[], Vec::as_slice)
}

fn plain(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// For each name of the card, in order, its labels (more than one when the plate shows
/// the same thing twice).
pub fn assign<'a>(names: &[String], labels: &'a [Label]) -> Vec<Vec<&'a Label>> {
    let mut used: Vec<usize> = Vec::new();
    names
        .iter()
        .map(|name| {
            let name = plain(name);
            let order = labels
                .iter()
                .filter(|l| !used.contains(&l.order) && plain(&l.name) == name)
                .map(|l| l.order)
                .min();
            let Some(order) = order.filter(|_| !name.is_empty()) else {
                return Vec::new();
            };
            used.push(order);
            labels.iter().filter(|l| l.order == order).collect()
        })
        .collect()
}

/// Text block of a label, in cells from the top left corner of the picture.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Block {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Block {
    /// A free column between two texts on the same row.
    fn hits(&self, other: &Block) -> bool {
        self.x < other.x + other.w + 1
            && other.x < self.x + self.w + 1
            && self.y < other.y + other.h
            && other.y < self.y + self.h
    }
}

/// Place texts of size `(w, h)` at their points `(x, y)` (in cells), none over another.
pub fn arrange(items: &[(f32, f32, Side, u16, u16)]) -> Vec<Block> {
    let mut out: Vec<Block> = items
        .iter()
        .map(|&(x, y, side, w, h)| {
            let (w, h) = (w as i32, h as i32);
            let (left, top) = match side {
                Side::Left => (x.floor() as i32 - w, (y - h as f32 / 2.0).round() as i32),
                Side::Right => (x.ceil() as i32, (y - h as f32 / 2.0).round() as i32),
                Side::Above => ((x - w as f32 / 2.0).round() as i32, y.round() as i32 - h),
                Side::Below => ((x - w as f32 / 2.0).round() as i32, y.round() as i32),
            };
            Block {
                x: left,
                y: top,
                w,
                h,
            }
        })
        .collect();

    // Names on one side: each as near as possible to its line, in the order of the lines.
    for side in [Side::Left, Side::Right] {
        let mut rows: Vec<usize> = (0..items.len()).filter(|&i| items[i].2 == side).collect();
        rows.sort_by(|&a, &b| items[a].1.total_cmp(&items[b].1));
        // Those that share columns form a pile; two views side by side make two of them.
        let mut piles: Vec<Vec<usize>> = Vec::new();
        for i in rows {
            let meets = |pile: &Vec<usize>| {
                pile.iter().any(|&j| {
                    out[i].x < out[j].x + out[j].w + 1 && out[j].x < out[i].x + out[i].w + 1
                })
            };
            let (mut same, rest): (Vec<_>, Vec<_>) = piles.into_iter().partition(meets);
            piles = rest;
            let mut pile = same.drain(..).flatten().collect::<Vec<_>>();
            pile.push(i);
            pile.sort_by(|&a, &b| items[a].1.total_cmp(&items[b].1));
            piles.push(pile);
        }
        for pile in piles {
            // Runs of touching texts, moved together to the mean of the places they want.
            let mut runs: Vec<(Vec<usize>, f32, i32)> = Vec::new();
            for i in pile {
                let mut run = (vec![i], out[i].y as f32, out[i].h);
                while let Some(last) = runs.last() {
                    if last.1.round() as i32 + last.2 <= run.1.round() as i32 {
                        break;
                    }
                    let (mut ids, top, height) = runs.pop().expect("a run");
                    let (a, b) = (ids.len() as f32, run.0.len() as f32);
                    let mean = (top * a + (run.1 - height as f32) * b) / (a + b);
                    ids.append(&mut run.0);
                    run = (ids, mean, height + run.2);
                }
                runs.push(run);
            }
            for (ids, top, _) in runs {
                let mut y = top.round() as i32;
                for i in ids {
                    out[i].y = y;
                    y += out[i].h;
                }
            }
        }
    }

    // The others move away from the picture until they are free.
    let mut done: Vec<usize> = Vec::new();
    let mut order: Vec<usize> = (0..items.len()).collect();
    order.sort_by_key(|&i| matches!(items[i].2, Side::Above | Side::Below));
    for i in order {
        let start = out[i].y;
        for step in 0..200 {
            out[i].y = start
                + match items[i].2 {
                    Side::Above => -step,
                    Side::Below => step,
                    // 0, 1, -1, 2, -2...
                    _ if step % 2 == 1 => step / 2 + 1,
                    _ => -(step / 2),
                };
            if !done.iter().any(|&j| out[i].hits(&out[j])) {
                break;
            }
        }
        done.push(i);
    }
    out
}

/// Bounds of the picture and its texts together.
/// Empty rows to add on top of the picture so that no text touches its first row:
/// Konsole drops a whole picture as soon as something is written there.
pub fn headroom(picture: Size, blocks: &[Block]) -> i32 {
    let mut rows = 0;
    while blocks
        .iter()
        .any(|b| (b.y..b.y + b.h).contains(&-rows) && b.x < picture.width as i32 && b.x + b.w > 0)
    {
        rows += 1;
    }
    rows
}

pub fn bounds(picture: Size, blocks: &[Block]) -> Block {
    let (mut x0, mut y0) = (0, 0);
    let (mut x1, mut y1) = (picture.width as i32, picture.height as i32);
    for b in blocks {
        x0 = x0.min(b.x);
        y0 = y0.min(b.y);
        x1 = x1.max(b.x + b.w);
        y1 = y1.max(b.y + b.h);
    }
    Block {
        x: x0,
        y: y0,
        w: x1 - x0,
        h: y1 - y0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_row_of_the_picture_stays_free() {
        let at = |x, y, h| Block { x, y, w: 5, h };
        let size = Size::new(40, 20);
        assert_eq!(
            headroom(size, &[at(3, 1, 2), at(-5, 0, 1), at(40, 0, 1)]),
            0
        );
        assert_eq!(headroom(size, &[at(3, 0, 1)]), 1);
        // The name above it would be on the new first row.
        assert_eq!(headroom(size, &[at(3, 0, 1), at(20, -2, 2)]), 3);
        assert_eq!(headroom(size, &[at(3, -4, 2)]), 0);
    }

    fn label(name: &str, order: usize, x: f32) -> Label {
        Label {
            name: name.into(),
            order,
            x,
            y: 0.0,
            side: Side::Left,
            over: false,
            number: None,
        }
    }

    #[test]
    fn names_find_their_labels() {
        let labels = [
            label("Monte Bianco", 0, 1.0),
            label("Adige", 1, 2.0),
            label("Adige", 1, 3.0),
            label("Monte Bianco", 3, 4.0),
        ];
        let names = ["monte  bianco", "Adige", "Monte Rosa", "Monte Bianco"].map(String::from);
        let xs: Vec<Vec<f32>> = assign(&names, &labels)
            .iter()
            .map(|l| l.iter().map(|l| l.x).collect())
            .collect();
        assert_eq!(xs, [vec![1.0], vec![2.0, 3.0], vec![], vec![4.0]]);
    }

    #[test]
    fn texts_never_overlap_and_keep_their_order() {
        let mut seed = 7u32;
        let mut random = |n: u32| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (seed >> 16) % n
        };
        for _ in 0..300 {
            let items: Vec<_> = (0..24)
                .map(|_| {
                    let side =
                        [Side::Left, Side::Right, Side::Above, Side::Below][random(4) as usize];
                    let (x, y) = match side {
                        Side::Left => (0.0, random(60) as f32),
                        Side::Right => (100.0, random(60) as f32),
                        Side::Above => (random(100) as f32, 0.0),
                        Side::Below => (random(100) as f32, 60.0),
                    };
                    (x, y, side, 5 + random(25) as u16, 1 + random(3) as u16)
                })
                .collect();
            let out = arrange(&items);
            for i in 0..out.len() {
                for j in 0..i {
                    assert!(!out[i].hits(&out[j]), "{:?} {:?}", out[i], out[j]);
                }
            }
        }
        // Three lines close together: around the middle one, in order.
        let near = [
            (0.0, 10.0, Side::Left, 8, 1),
            (0.0, 10.4, Side::Left, 8, 1),
            (0.0, 10.8, Side::Left, 8, 1),
        ];
        let out = arrange(&near);
        assert!(out[0].y < out[1].y && out[1].y < out[2].y && out[2].y - out[0].y == 2);
        assert!((9..=11).contains(&out[1].y));
    }
}
