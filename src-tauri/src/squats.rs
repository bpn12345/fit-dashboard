//! Squat sessions from a `squat-sessions.json` file on this computer. The file is written by the
//! squat video review and is the only copy: it is read on every request and nothing is stored
//! here, so the dashboard cannot drift from it.

use std::path::{Path, PathBuf};

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use crate::state::AppState;

const FILE_NAME: &str = "squat-sessions.json";
const SCHEMA: &str = "squat-sessions/1";
const SOURCE: &str = "squats.source";
const MAX_FILE_BYTES: u64 = 5 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SquatFile {
    schema: String,
    /// When the review last wrote the file, RFC 3339.
    generated_at: String,
    /// Page with the frames of every rep.
    #[serde(default)]
    tracker_url: Option<String>,
    sessions: Vec<Session>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Session {
    id: String,
    /// Local time with its offset, `YYYY-MM-DDTHH:MM:SS-06:00`.
    recorded_at: String,
    clip: String,
    weight_lb: f64,
    /// "Confirmed", "Inferred" or "To confirm".
    weight_status: String,
    reps: u32,
    depth: Option<String>,
    safety_arms: Option<String>,
    footwear: Option<String>,
    verdict: Option<String>,
    fix: Option<String>,
    avg_down_s: Option<f64>,
    avg_up_s: Option<f64>,
    avg_lean_bottom_deg: Option<f64>,
    avg_extra_lean_deg: Option<f64>,
}

#[derive(Serialize)]
pub struct SquatStatus {
    /// Name of the saved folder; None until one is set.
    source: Option<String>,
    data: Option<SquatFile>,
    /// Why a saved file could not be read.
    error: Option<String>,
}

/// The file at a folder or file path typed by the user.
fn file_path(value: &str) -> Result<PathBuf> {
    let value = value.trim();
    let path = match value.strip_prefix("~/") {
        Some(rest) => dirs::home_dir().context("Could not find your home folder")?.join(rest),
        None => PathBuf::from(value),
    };
    ensure!(path.is_absolute(), "Enter the full folder path, starting with /");
    Ok(if path.file_name().is_some_and(|n| n == FILE_NAME) { path } else { path.join(FILE_NAME) })
}

fn read(path: &Path) -> Result<SquatFile> {
    let size = std::fs::metadata(path).with_context(|| format!("{FILE_NAME} was not found in that folder"))?.len();
    ensure!(size <= MAX_FILE_BYTES, "{FILE_NAME} is too large");
    let text = std::fs::read_to_string(path).with_context(|| format!("Could not read {FILE_NAME}"))?;
    let mut file: SquatFile = serde_json::from_str(&text).with_context(|| format!("{FILE_NAME} is not in the expected format"))?;
    ensure!(file.schema == SCHEMA, "{FILE_NAME} has an unknown version ({})", file.schema);
    for session in &file.sessions {
        chrono::DateTime::parse_from_rfc3339(&session.recorded_at)
            .with_context(|| format!("{FILE_NAME}: session {} has an invalid time", session.id))?;
    }
    file.sessions.sort_by_key(|s| chrono::DateTime::parse_from_rfc3339(&s.recorded_at).ok());
    Ok(file)
}

/// Saves the folder after checking its file can be read; None removes it.
pub fn set_source(app: &AppState, value: Option<&str>) -> Result<()> {
    match value.map(str::trim).filter(|v| !v.is_empty()) {
        Some(value) => {
            let path = file_path(value)?;
            read(&path)?;
            app.db.set_setting(SOURCE, &path.to_string_lossy())
        }
        None => app.db.delete_setting(SOURCE),
    }
}

pub fn status(app: &AppState) -> Result<SquatStatus> {
    let Some(source) = app.db.get_setting(SOURCE)? else {
        return Ok(SquatStatus { source: None, data: None, error: None });
    };
    let path = PathBuf::from(source);
    let folder = path.parent().and_then(Path::file_name).unwrap_or_default().to_string_lossy().into_owned();
    let (data, error) = match read(&path) {
        Ok(data) => (Some(data), None),
        Err(error) => (None, Some(format!("{error:#}"))),
    };
    Ok(SquatStatus { source: Some(folder), data, error })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{database::Database, state::StorageInfo};

    fn app() -> Result<AppState> {
        let storage = StorageInfo { data_dir: String::new(), db_path: ":memory:".into(), fit_files_dir: String::new() };
        Ok(AppState::new(Database::new(":memory:")?, storage))
    }

    fn write(folder: &Path, schema: &str, sessions: &[(&str, &str, f64)]) -> Result<()> {
        let sessions: Vec<_> = sessions
            .iter()
            .map(|(id, time, weight)| {
                serde_json::json!({ "id": id, "recorded_at": time, "clip": "clip", "weight_lb": weight,
                    "weight_status": "Confirmed", "reps": 5, "avg_extra_lean_deg": null, "rep_data": [{ "rep": 1 }] })
            })
            .collect();
        let file = serde_json::json!({ "schema": schema, "generated_at": "2026-01-10T00:00:00+00:00", "sessions": sessions });
        std::fs::write(folder.join(FILE_NAME), file.to_string())?;
        Ok(())
    }

    #[test]
    fn a_changed_file_shows_without_a_sync() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let app = app()?;
        write(folder.path(), SCHEMA, &[("b", "2026-01-09T20:00:00-06:00", 110.0)])?;
        set_source(&app, Some(&folder.path().to_string_lossy()))?;
        assert_eq!(status(&app)?.data.unwrap().sessions.len(), 1);

        write(folder.path(), SCHEMA, &[("b", "2026-01-09T20:00:00-06:00", 115.0), ("a", "2026-01-05T20:00:00-06:00", 100.0)])?;
        let sessions = status(&app)?.data.unwrap().sessions;
        assert_eq!(sessions.iter().map(|s| (s.id.as_str(), s.weight_lb)).collect::<Vec<_>>(), [("a", 100.0), ("b", 115.0)], "oldest first");
        Ok(())
    }

    #[test]
    fn only_a_readable_file_can_be_saved() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let app = app()?;
        let path = folder.path().to_string_lossy().into_owned();
        assert!(set_source(&app, Some("reports")).unwrap_err().to_string().contains("full folder path"));
        assert!(set_source(&app, Some(&path)).unwrap_err().to_string().contains("not found"));
        write(folder.path(), "squat-sessions/9", &[])?;
        assert!(set_source(&app, Some(&path)).unwrap_err().to_string().contains("unknown version"));
        write(folder.path(), SCHEMA, &[("a", "yesterday", 100.0)])?;
        assert!(set_source(&app, Some(&path)).unwrap_err().to_string().contains("invalid time"));
        assert!(status(&app)?.source.is_none(), "nothing was saved");
        Ok(())
    }

    #[test]
    fn a_missing_file_is_reported_and_can_be_disconnected() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let app = app()?;
        write(folder.path(), SCHEMA, &[])?;
        // The file's own path works as well as its folder's.
        set_source(&app, Some(&folder.path().join(FILE_NAME).to_string_lossy()))?;
        std::fs::remove_file(folder.path().join(FILE_NAME))?;
        let after = status(&app)?;
        assert!(after.source.is_some() && after.data.is_none());
        assert!(after.error.unwrap().contains("not found"));
        set_source(&app, None)?;
        assert!(status(&app)?.source.is_none());
        Ok(())
    }
}
