//! Sets of every lift without its own panel, from `strength-sessions.json`; see `sessions_file`.

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::{
    sessions_file::{self, SessionsStatus},
    state::AppState,
};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Session {
    id: String,
    /// Local time with its offset, `YYYY-MM-DDTHH:MM:SS-06:00`.
    recorded_at: String,
    /// Empty without a video.
    clip: String,
    exercise: String,
    /// 0 is bodyweight.
    weight_lb: f64,
    reps: u32,
    verdict: Option<String>,
    fix: Option<String>,
}

impl sessions_file::Session for Session {
    const FILE_NAME: &'static str = "strength-sessions.json";
    const SCHEMA: &'static str = "strength-sessions/1";
    const SOURCE: &'static str = "strength.source";

    fn id(&self) -> &str {
        &self.id
    }

    fn recorded_at(&self) -> &str {
        &self.recorded_at
    }
}

pub type StrengthStatus = SessionsStatus<Session>;

pub fn set_source(app: &AppState, value: Option<&str>) -> Result<()> {
    sessions_file::set_source::<Session>(app, value)
}

pub fn status(app: &AppState) -> Result<StrengthStatus> {
    sessions_file::status(app)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{database::Database, state::StorageInfo};

    #[test]
    fn reads_what_squats_py_logs() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let storage = StorageInfo { data_dir: String::new(), db_path: ":memory:".into(), fit_files_dir: String::new() };
        let app = AppState::new(Database::new(":memory:")?, storage);
        let file = r#"{"schema":"strength-sessions/1","generated_at":"2026-01-10T00:00:00+00:00","sessions":[
            {"id":"2026-01-09-deadlift","recorded_at":"2026-01-09T20:00:00-06:00","clip":"","reps":5,"verdict":null,
             "logged_at":"2026-01-09T20:00:00.5-06:00","exercise":"Deadlift","weight_lb":225,"fix":null}]}"#;
        std::fs::write(folder.path().join("strength-sessions.json"), file)?;
        set_source(&app, Some(&folder.path().to_string_lossy()))?;
        let session = status(&app)?.data.unwrap().sessions.remove(0);
        assert_eq!((session.exercise.as_str(), session.weight_lb, session.reps), ("Deadlift", 225.0, 5));
        Ok(())
    }
}
