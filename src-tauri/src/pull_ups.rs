//! Pull-up sessions from `pull-up-sessions.json`; see `sessions_file` for how it is read.

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::{
    sessions_file::{self, SessionsStatus},
    state::AppState,
};

const FILE_NAME: &str = "pull-up-sessions.json";
const SCHEMA: &str = "pull-up-sessions/1";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Session {
    id: String,
    /// Local time with its offset, `YYYY-MM-DDTHH:MM:SS-06:00`.
    recorded_at: String,
    clip: String,
    reps: u32,
    /// Seconds from the first pull to the end of the last rep.
    set_s: Option<f64>,
    avg_up_s: Option<f64>,
    avg_down_s: Option<f64>,
    /// 180 is a straight arm.
    avg_elbow_bottom_deg: Option<f64>,
    verdict: Option<String>,
    fix: Option<String>,
}

impl sessions_file::Session for Session {
    const FILE_NAME: &'static str = FILE_NAME;
    const SCHEMA: &'static str = SCHEMA;
    const SOURCE: &'static str = "pull_ups.source";

    fn id(&self) -> &str {
        &self.id
    }

    fn recorded_at(&self) -> &str {
        &self.recorded_at
    }
}

pub type PullUpStatus = SessionsStatus<Session>;

pub fn set_source(app: &AppState, value: Option<&str>) -> Result<()> {
    sessions_file::set_source::<Session>(app, value)
}

pub fn status(app: &AppState) -> Result<PullUpStatus> {
    sessions_file::status(app)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{database::Database, squats, state::StorageInfo};

    #[test]
    fn reads_its_own_file_beside_the_squat_one() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let storage = StorageInfo { data_dir: String::new(), db_path: ":memory:".into(), fit_files_dir: String::new() };
        let app = AppState::new(Database::new(":memory:")?, storage);
        let path = folder.path().to_string_lossy().into_owned();
        let squat = r#"{"schema":"squat-sessions/1","generated_at":"2026-01-10T00:00:00+00:00","sessions":[]}"#;
        std::fs::write(folder.path().join("squat-sessions.json"), squat)?;
        assert!(set_source(&app, Some(&path)).unwrap_err().to_string().contains("pull-up-sessions.json was not found"));

        let pull_ups = r#"{"schema":"pull-up-sessions/1","generated_at":"2026-01-10T00:00:00+00:00","sessions":[
            {"id":"a","recorded_at":"2026-01-09T20:00:00-06:00","clip":"c","reps":7,"avg_elbow_bottom_deg":170.5}]}"#;
        std::fs::write(folder.path().join(FILE_NAME), pull_ups)?;
        set_source(&app, Some(&path))?;
        let session = status(&app)?.data.unwrap().sessions.remove(0);
        assert_eq!((session.reps, session.avg_elbow_bottom_deg, session.set_s), (7, Some(170.5), None));
        assert!(squats::status(&app)?.source.is_none(), "each panel keeps its own folder");
        Ok(())
    }
}
