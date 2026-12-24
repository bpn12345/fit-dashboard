//! Reviewed training sessions from a JSON file on this computer. The file is written by the video
//! review and is the only copy: it is read on every request and nothing is stored here, so the
//! dashboard cannot drift from it.

use std::path::{Path, PathBuf};

use anyhow::{ensure, Context, Result};
use serde::{de::DeserializeOwned, Deserialize, Serialize};

use crate::state::AppState;

const MAX_FILE_BYTES: u64 = 5 * 1024 * 1024;

/// One kind of session, and the file it comes from.
pub trait Session: DeserializeOwned {
    const FILE_NAME: &'static str;
    const SCHEMA: &'static str;
    /// Setting that holds the file's path.
    const SOURCE: &'static str;

    fn id(&self) -> &str;
    /// Local time with its offset, `YYYY-MM-DDTHH:MM:SS-06:00`.
    fn recorded_at(&self) -> &str;
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionsFile<T> {
    pub schema: String,
    /// When the review last wrote the file, RFC 3339.
    pub generated_at: String,
    /// Page with the frames of every rep.
    #[serde(default)]
    pub tracker_url: Option<String>,
    pub sessions: Vec<T>,
}

#[derive(Serialize)]
pub struct SessionsStatus<T> {
    /// Name of the saved folder; None until one is set.
    pub source: Option<String>,
    pub data: Option<SessionsFile<T>>,
    /// Why a saved file could not be read.
    pub error: Option<String>,
}

/// The file at a folder or file path typed by the user.
fn file_path(value: &str, file_name: &str) -> Result<PathBuf> {
    let value = value.trim();
    let path = match value.strip_prefix("~/") {
        Some(rest) => dirs::home_dir().context("Could not find your home folder")?.join(rest),
        None => PathBuf::from(value),
    };
    ensure!(path.is_absolute(), "Enter the full folder path, starting with /");
    Ok(if path.file_name().is_some_and(|n| n == file_name) { path } else { path.join(file_name) })
}

fn read<T: Session>(path: &Path) -> Result<SessionsFile<T>> {
    let name = T::FILE_NAME;
    let size = std::fs::metadata(path).with_context(|| format!("{name} was not found in that folder"))?.len();
    ensure!(size <= MAX_FILE_BYTES, "{name} is too large");
    let text = std::fs::read_to_string(path).with_context(|| format!("Could not read {name}"))?;
    let mut file: SessionsFile<T> = serde_json::from_str(&text).with_context(|| format!("{name} is not in the expected format"))?;
    ensure!(file.schema == T::SCHEMA, "{name} has an unknown version ({})", file.schema);
    for session in &file.sessions {
        chrono::DateTime::parse_from_rfc3339(session.recorded_at())
            .with_context(|| format!("{name}: session {} has an invalid time", session.id()))?;
    }
    file.sessions.sort_by_key(|s| chrono::DateTime::parse_from_rfc3339(s.recorded_at()).ok());
    Ok(file)
}

/// Saves the folder after checking its file can be read; None removes it.
pub fn set_source<T: Session>(app: &AppState, value: Option<&str>) -> Result<()> {
    match value.map(str::trim).filter(|v| !v.is_empty()) {
        Some(value) => {
            let path = file_path(value, T::FILE_NAME)?;
            read::<T>(&path)?;
            app.db.set_setting(T::SOURCE, &path.to_string_lossy())
        }
        None => app.db.delete_setting(T::SOURCE),
    }
}

pub fn status<T: Session>(app: &AppState) -> Result<SessionsStatus<T>> {
    let Some(source) = app.db.get_setting(T::SOURCE)? else {
        return Ok(SessionsStatus { source: None, data: None, error: None });
    };
    let path = PathBuf::from(source);
    let folder = path.parent().and_then(Path::file_name).unwrap_or_default().to_string_lossy().into_owned();
    let (data, error) = match read(&path) {
        Ok(data) => (Some(data), None),
        Err(error) => (None, Some(format!("{error:#}"))),
    };
    Ok(SessionsStatus { source: Some(folder), data, error })
}
