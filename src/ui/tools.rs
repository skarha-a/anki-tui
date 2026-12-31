//! Import, backups and checks. `anki_tools.py` does the work and says what to show next:
//! a menu, a form, a page or a line.

use anyhow::Result;
use serde::Deserialize;
use serde_json::json;

use super::widgets::{Entry, Form, Item, Menu, Page, Popup};
use super::{App, Modal};
use crate::anki_backend::request;

#[derive(Deserialize)]
struct MenuData {
    title: String,
    /// Label, hint and next step.
    entries: Vec<(String, String, String)>,
}

#[derive(Deserialize)]
struct ItemData {
    label: String,
    kind: String,
    value: String,
    options: Vec<String>,
}

#[derive(Deserialize)]
struct FormData {
    title: String,
    id: String,
    note: String,
    items: Vec<ItemData>,
}

#[derive(Deserialize)]
struct PageData {
    title: String,
    lines: Vec<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Answer {
    menu: Option<MenuData>,
    form: Option<FormData>,
    page: Option<PageData>,
    status: String,
    changed: bool,
    no_sync: bool,
}

pub fn open(app: &mut App) {
    start(app, "tools_menu", Vec::new());
}

/// A step may take long: first the screen says so.
pub fn start(app: &mut App, step: &str, values: Vec<String>) {
    app.tool = Some((step.into(), values));
    app.later(tr!("Un momento…", "One moment…"), run);
}

fn run(app: &mut App) -> Result<()> {
    let Some((step, values)) = app.tool.take() else {
        return Ok(());
    };
    app.status.clear();
    let args = json!({ "step": step, "values": values });
    let answer: Answer = match request("tool", args) {
        Ok(answer) => answer,
        Err(error) => {
            // The form stays, with what was typed, to be corrected.
            if matches!(&app.popup, Popup::Form(form) if form.id == format!("tool:{step}")) {
                app.modal = Modal::Popup;
            }
            return Err(error);
        }
    };
    app.no_sync |= answer.no_sync;
    if answer.changed {
        app.refresh_decks()?;
    }
    app.status = answer.status;
    let popup = if let Some(menu) = answer.menu {
        let entries = menu.entries.into_iter().map(|(label, hint, step)| {
            let id = if step.is_empty() {
                step
            } else {
                format!("tool:{step}")
            };
            Entry::new(label, hint, id)
        });
        Popup::Menu(Menu::new(&menu.title, entries.collect()))
    } else if let Some(form) = answer.form {
        let items = form.items.into_iter().map(|item| match item.kind.as_str() {
            "check" => Item::check(&item.label, item.value == "1"),
            _ => Item::choice(&item.label, &item.value, item.options),
        });
        let id = format!("tool:{}", form.id);
        Popup::Form(Form::new(&form.title, &id, items.collect()).note(&form.note))
    } else if let Some(page) = answer.page {
        let lines = page.lines.iter();
        Popup::Page(Page {
            title: page.title,
            lines: lines
                .flat_map(|l| super::common::wrap_indented(l, 100))
                .collect(),
            scroll: 0,
        })
    } else {
        return Ok(());
    };
    app.popup = popup;
    app.modal = Modal::Popup;
    Ok(())
}
