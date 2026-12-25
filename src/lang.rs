//! Interface language: Italian or English. It follows the system unless one was chosen in the
//! settings. Both versions of a text stand side by side where it is used: `tr!` and `trf!`.

use anyhow::{Context, Result};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// The same text in Italian and in English, for constant tables.
pub type Text = [&'static str; 2];

static ITALIAN: AtomicBool = AtomicBool::new(true);

pub fn italian() -> bool {
    ITALIAN.load(Ordering::Relaxed)
}

pub fn pick(text: Text) -> &'static str {
    text[usize::from(!italian())]
}

/// A text in the language in use: `tr!("Mazzo", "Deck")`.
macro_rules! tr {
    ($it:literal, $en:literal $(,)?) => {
        $crate::lang::pick([$it, $en])
    };
}

/// Like `format!`, with the two versions first: `trf!("{} carte", "{} cards", n)`.
macro_rules! trf {
    ($it:literal, $en:literal $(, $arg:expr)* $(,)?) => {
        if $crate::lang::italian() {
            format!($it $(, $arg)*)
        } else {
            format!($en $(, $arg)*)
        }
    };
}

/// A shortcut as printed on the keys: the tables use the Italian names.
pub fn keys(shortcut: &str) -> String {
    if italian() {
        return shortcut.into();
    }
    let name = |part| match part {
        "Maiusc" => "Shift",
        "Canc" => "Del",
        "Invio" => "Enter",
        "Fine" => "End",
        other => other,
    };
    shortcut.split('+').map(name).collect::<Vec<_>>().join("+")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    System,
    Italian,
    English,
}

impl Choice {
    pub const ALL: [Self; 3] = [Self::System, Self::Italian, Self::English];

    /// Name in the settings file; empty: no file.
    pub fn code(self) -> &'static str {
        match self {
            Self::System => "auto",
            Self::Italian => "it",
            Self::English => "en",
        }
    }

    pub fn parse(text: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|c| c.code() == text.trim())
            .unwrap_or(Self::System)
    }

    fn is_italian(self) -> bool {
        match self {
            Self::System => system_is_italian(|name| std::env::var(name).ok()),
            choice => choice == Self::Italian,
        }
    }

    /// Always readable, whatever the language in use.
    pub fn label(self) -> String {
        match self {
            Self::System => {
                let now = if self.is_italian() {
                    "Italiano"
                } else {
                    "English"
                };
                trf!("Come il sistema ({now})", "Same as the system ({now})")
            }
            Self::Italian => "Italiano".into(),
            Self::English => "English".into(),
        }
    }
}

/// The language of messages, by the same rules as every other program (gettext).
fn system_is_italian(variable: impl Fn(&str) -> Option<String>) -> bool {
    let set = |name: &str| variable(name).filter(|v| !v.is_empty());
    let Some(locale) = ["LC_ALL", "LC_MESSAGES", "LANG"].into_iter().find_map(set) else {
        return false;
    };
    let plain = locale.split('.').next().unwrap_or("");
    let locale = if matches!(plain, "C" | "POSIX") {
        locale
    } else {
        set("LANGUAGE").unwrap_or(locale)
    };
    let first = locale.split(':').next().unwrap_or("");
    first.split(['_', '.', '@']).next() == Some("it")
}

fn file() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("anki-tui").join("language"))
}

pub fn choice() -> Choice {
    let text = file().and_then(|path| std::fs::read_to_string(path).ok());
    Choice::parse(&text.unwrap_or_default())
}

/// Read the setting again. True when the language changed (perhaps from another window).
pub fn follow() -> bool {
    let now = choice().is_italian();
    ITALIAN.swap(now, Ordering::Relaxed) != now
}

/// Code for the Python side.
pub fn code() -> &'static str {
    if italian() {
        "it"
    } else {
        "en"
    }
}

/// Save the choice and use it at once, here and in the other windows.
pub fn choose(choice: Choice) -> Result<()> {
    let path = file().context("no configuration folder")?;
    let before = italian();
    ITALIAN.store(choice.is_italian(), Ordering::Relaxed);
    // The helper first: the other windows ask it for new texts as soon as they see the file.
    let saved = crate::anki_backend::set_language(code()).and_then(|()| save(&path, choice));
    if saved.is_err() {
        ITALIAN.store(before, Ordering::Relaxed);
        let _ = crate::anki_backend::set_language(code());
    }
    saved
}

fn save(path: &Path, choice: Choice) -> Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    std::fs::write(path, format!("{}\n", choice.code()))
        .with_context(|| format!("write {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_language_follows_the_usual_variables() {
        let with = |set: &[(&str, &str)]| {
            system_is_italian(|name| {
                let found = set.iter().find(|(n, _)| *n == name);
                found.map(|(_, value)| value.to_string())
            })
        };
        assert!(with(&[("LANG", "it_IT.UTF-8")]));
        assert!(with(&[("LANG", "it")]));
        assert!(!with(&[
            ("LANG", "en_US.UTF-8"),
            ("LC_TIME", "it_IT.UTF-8")
        ]));
        assert!(with(&[
            ("LANG", "en_US.UTF-8"),
            ("LC_MESSAGES", "it_IT.UTF-8")
        ]));
        assert!(!with(&[("LANG", "it_IT.UTF-8"), ("LC_ALL", "C.UTF-8")]));
        assert!(with(&[("LANG", "en_US.UTF-8"), ("LANGUAGE", "it:en")]));
        assert!(!with(&[("LANG", "C"), ("LANGUAGE", "it")]));
        assert!(!with(&[("LANG", ""), ("LC_ALL", "")]));
        assert!(!with(&[("LANG", "de_DE.UTF-8")]));
    }

    #[test]
    fn unknown_setting_means_system() {
        assert_eq!(Choice::parse("en\n"), Choice::English);
        assert_eq!(Choice::parse("it"), Choice::Italian);
        assert_eq!(Choice::parse(""), Choice::System);
        assert_eq!(Choice::parse("xx"), Choice::System);
    }
}
