//! Desktop clipboard, through a small helper (`scripts/clipboard.py`) started at first use.

use anyhow::{Context, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Stdio};

const SCRIPT: &str = include_str!("../../scripts/clipboard.py");

#[derive(Debug, Default, Clone, Deserialize)]
#[serde(default)]
pub struct Content {
    pub html: String,
    pub text: String,
    pub files: Vec<String>,
    /// The file was made from a copied picture: delete it after use.
    pub temporary: bool,
}

struct Helper {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}

#[derive(Default)]
pub struct Clipboard {
    helper: Option<Helper>,
    /// Used when there is no desktop clipboard.
    own: Content,
    broken: bool,
}

impl Clipboard {
    fn ask(&mut self, request: &Value) -> Result<Content> {
        if self.helper.is_none() {
            let mut command = crate::anki_backend::python_command();
            command.arg("-c").arg(SCRIPT);
            if std::env::var_os("WINDOWID").is_some_and(|id| !id.is_empty()) {
                // The terminal is an X11 window: only X11 programs see the clipboard with it.
                command.env("QT_QPA_PLATFORM", "xcb");
            }
            let mut child = command
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()?;
            let input = child.stdin.take().context("clipboard stdin")?;
            let output = BufReader::new(child.stdout.take().context("clipboard stdout")?);
            self.helper = Some(Helper {
                child,
                input,
                output,
            });
        }
        let helper = self.helper.as_mut().context("clipboard")?;
        helper.input.write_all(format!("{request}\n").as_bytes())?;
        let mut line = String::new();
        helper.output.read_line(&mut line)?;
        serde_json::from_str(&line).context("clipboard answer")
    }

    fn try_ask(&mut self, request: &Value) -> Option<Content> {
        if self.broken {
            return None;
        }
        let answer = self.ask(request).ok();
        if answer.is_none() {
            self.broken = true;
            self.stop();
        }
        answer
    }

    pub fn read(&mut self) -> Content {
        self.try_ask(&json!({ "cmd": "read" }))
            .unwrap_or_else(|| self.own.clone())
    }

    pub fn write(&mut self, html: String, text: String) {
        self.try_ask(&json!({ "cmd": "write", "html": html, "text": text }));
        self.own = Content {
            html,
            text,
            ..Content::default()
        };
    }

    /// Is this what was copied from here? Then its HTML is used as it is.
    pub fn is_own(&self, content: &Content) -> bool {
        !self.own.text.is_empty()
            && self.own.text == content.text
            && content.html.contains(&self.own.html)
    }

    fn stop(&mut self) {
        if let Some(mut helper) = self.helper.take() {
            drop(helper.input);
            let _ = helper.child.wait();
        }
    }
}

impl Drop for Clipboard {
    fn drop(&mut self) {
        self.stop();
    }
}
