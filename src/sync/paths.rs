use anyhow::{Context, Result};
use std::fs;
use std::path::PathBuf;

use crate::db::collection_dir;

const OFFICIAL_MARKER: &str = ".official-backend-v1";

/// Anki Desktop profile folder used directly (same collection, no second copy).
pub fn profile_dir() -> Option<PathBuf> {
    std::env::var_os("ANKI_TUI_PROFILE")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
}

pub fn anki_dir() -> Result<PathBuf> {
    if let Some(dir) = profile_dir() {
        anyhow::ensure!(
            dir.join("collection.anki2").is_file(),
            "{}: {}",
            tr!("profilo Anki non trovato", "Anki profile not found"),
            dir.display()
        );
        return Ok(dir);
    }
    let dir = collection_dir()?.join("anki");
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

pub fn anki2_path() -> Result<PathBuf> {
    Ok(anki_dir()?.join("collection.anki2"))
}

pub fn media_folder() -> Result<PathBuf> {
    let dir = anki_dir()?.join("collection.media");
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

pub fn media_db_path() -> Result<PathBuf> {
    Ok(anki_dir()?.join("collection.media.db2"))
}

pub fn anki2_exists() -> bool {
    anki2_path().map(|p| p.exists()).unwrap_or(false)
}

pub fn official_ready() -> bool {
    if profile_dir().is_some() {
        return anki2_exists();
    }
    anki_dir()
        .map(|dir| dir.join(OFFICIAL_MARKER).exists())
        .unwrap_or(false)
        && anki2_exists()
}

pub fn migration_required() -> bool {
    anki2_exists() && !official_ready()
}

pub fn mark_official_ready(anki_version: &str) -> Result<()> {
    if profile_dir().is_some() {
        return Ok(());
    }
    let marker = anki_dir()?.join(OFFICIAL_MARKER);
    fs::write(&marker, format!("anki={anki_version}\n"))
        .with_context(|| format!("write {}", marker.display()))
}
