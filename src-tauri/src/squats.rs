//! Squat sessions from `squat-sessions.json`; see `sessions_file` for how it is read.

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::{
    sessions_file::{self, SessionsStatus},
    state::AppState,
};

const FILE_NAME: &str = "squat-sessions.json";
const SCHEMA: &str = "squat-sessions/1";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Session {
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

impl sessions_file::Session for Session {
    const FILE_NAME: &'static str = FILE_NAME;
    const SCHEMA: &'static str = SCHEMA;
    const SOURCE: &'static str = "squats.source";

    fn id(&self) -> &str {
        &self.id
    }

    fn recorded_at(&self) -> &str {
        &self.recorded_at
    }
}

pub type SquatStatus = SessionsStatus<Session>;

pub fn set_source(app: &AppState, value: Option<&str>) -> Result<()> {
    sessions_file::set_source::<Session>(app, value)
}

pub fn status(app: &AppState) -> Result<SquatStatus> {
    sessions_file::status(app)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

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
