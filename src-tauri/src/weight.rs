//! Body weight from Renpho PDF reports: syncs a shared iCloud folder (or a folder on this
//! computer), reads each report's numbers with macOS text recognition, and keeps them in kg.
//! Reports that cannot be read with confidence go to a review list instead of being saved.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

use anyhow::{bail, ensure, Context, Result};
use chrono::{Local, NaiveDateTime};
use duckdb::params;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::task::JoinSet;

use crate::{
    database::Database,
    garmin_key::RENPHO_SOURCE,
    icloud::{self, ICloud, SharedFile},
    state::AppState,
};

const SOURCE_LABEL: &str = "weight.source_label";
const TIME_FORMAT: &str = "%Y-%m-%dT%H:%M:%S";
const MAX_REPORT_BYTES: u64 = 20 * 1024 * 1024;
const PARALLEL: usize = 4;
const KG_PER_LB: f64 = 0.45359237;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Reading {
    /// Local time printed on the report, `YYYY-MM-DDTHH:MM:SS`.
    pub test_time: String,
    pub weight_kg: f64,
    pub body_fat_pct: Option<f64>,
    pub skeletal_muscle_kg: Option<f64>,
}

/// What could be read from a report that needs checking.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
struct Draft {
    test_time: Option<String>,
    weight_kg: Option<f64>,
    body_fat_pct: Option<f64>,
    skeletal_muscle_kg: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Reason {
    /// Some values were not found.
    Missing,
    /// Values were found but contradict each other or are out of range.
    Suspicious,
    /// Text recognition needs macOS.
    Unsupported,
}

#[derive(Debug, Clone, Serialize)]
struct Review {
    key: String,
    file_name: String,
    reason: Reason,
    draft: Draft,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Progress {
    running: bool,
    processed: usize,
    total: usize,
    added: usize,
    review: Vec<Review>,
    errors: Vec<String>,
}

#[derive(Serialize)]
pub struct WeightStatus {
    /// Folder name of the saved link or path; None until one is set.
    source: Option<String>,
    readings: Vec<Reading>,
    progress: Option<Progress>,
}

#[derive(Default)]
pub struct WeightSync {
    progress: Mutex<Option<Progress>>,
}

impl WeightSync {
    fn update(&self, change: impl FnOnce(&mut Progress)) {
        if let Some(progress) = self.progress.lock().expect("weight sync mutex poisoned").as_mut() {
            change(progress);
        }
    }

    fn ensure_idle(&self) -> Result<()> {
        let progress = self.progress.lock().expect("weight sync mutex poisoned");
        ensure!(!progress.as_ref().is_some_and(|p| p.running), "A sync is in progress. Try again when it finishes");
        Ok(())
    }
}

enum Source {
    Link(String),
    Folder(PathBuf),
}

impl Source {
    fn parse(value: &str) -> Result<Self> {
        let value = value.trim();
        if let Some(id) = icloud::share_id(value) {
            return Ok(Self::Link(id));
        }
        ensure!(
            !value.contains("://"),
            "Paste an iCloud Drive folder link (https://www.icloud.com/iclouddrive/…) or a folder path"
        );
        let path = match value.strip_prefix("~/") {
            Some(rest) => dirs::home_dir().context("Could not find your home folder")?.join(rest),
            None => PathBuf::from(value),
        };
        ensure!(path.is_absolute(), "Enter the full folder path, starting with /");
        ensure!(path.is_dir(), "That folder was not found on this computer");
        Ok(Self::Folder(path))
    }

    /// The folder's name and the PDF reports in it.
    async fn list(self, icloud: &ICloud) -> Result<(String, Vec<Report>)> {
        match self {
            Self::Link(id) => {
                let folder = icloud.list(&id).await?;
                let reports = folder.files.into_iter().filter(|f| is_pdf(Path::new(&f.name)));
                Ok((folder.title, reports.map(|f| Report { key: f.key.clone(), name: f.name.clone(), place: Place::ICloud(f) }).collect()))
            }
            Self::Folder(path) => tokio::task::spawn_blocking(move || list_folder(&path)).await?,
        }
    }
}

fn is_pdf(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
}

fn list_folder(path: &Path) -> Result<(String, Vec<Report>)> {
    let mut reports = Vec::new();
    for entry in std::fs::read_dir(path).context("Could not open that folder")? {
        let file = entry?.path();
        if !is_pdf(&file) || !file.is_file() {
            continue;
        }
        let bytes = read_local(&file)?;
        reports.push(Report {
            key: format!("file:{}", hex::encode(Sha256::digest(&bytes))),
            name: file.file_name().unwrap_or_default().to_string_lossy().into_owned(),
            place: Place::Local(file),
        });
    }
    reports.sort_by(|a, b| a.name.cmp(&b.name));
    Ok((path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned(), reports))
}

fn read_local(path: &Path) -> Result<Vec<u8>> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let size = std::fs::metadata(path).with_context(|| format!("Could not read {name}"))?.len();
    ensure!(size <= MAX_REPORT_BYTES, "{name} is too large to be a report");
    std::fs::read(path).with_context(|| format!("Could not read {name}"))
}

enum Place {
    ICloud(SharedFile),
    Local(PathBuf),
}

struct Report {
    key: String,
    name: String,
    place: Place,
}

/// Saves the link or folder path after checking it can be opened; None removes it. Saved readings
/// stay either way.
pub async fn set_source(app: &AppState, value: Option<&str>) -> Result<()> {
    set_source_with(app, value, &ICloud::new()?).await
}

async fn set_source_with(app: &AppState, value: Option<&str>, icloud: &ICloud) -> Result<()> {
    app.weight.ensure_idle()?;
    let directory = Path::new(&app.storage.data_dir);
    match value.map(str::trim).filter(|v| !v.is_empty()) {
        Some(value) => {
            let (label, _) = Source::parse(value)?.list(icloud).await?;
            RENPHO_SOURCE.save(directory, value)?;
            app.db.set_setting(SOURCE_LABEL, &label)?;
        }
        None => {
            RENPHO_SOURCE.remove(directory)?;
            app.db.delete_setting(SOURCE_LABEL)?;
        }
    }
    *app.weight.progress.lock().expect("weight sync mutex poisoned") = None;
    Ok(())
}

pub fn status(app: &AppState) -> Result<WeightStatus> {
    let progress = app.weight.progress.lock().expect("weight sync mutex poisoned").clone();
    Ok(WeightStatus { source: app.db.get_setting(SOURCE_LABEL)?, readings: app.db.weight_readings()?, progress })
}

/// Starts a sync in the background; does nothing if one is already running.
pub fn start_sync(app: AppState) -> Result<()> {
    let source = Source::parse(&RENPHO_SOURCE.load(Path::new(&app.storage.data_dir))?)?;
    let icloud = Arc::new(ICloud::new()?);
    {
        let mut progress = app.weight.progress.lock().expect("weight sync mutex poisoned");
        if progress.as_ref().is_some_and(|p| p.running) {
            return Ok(());
        }
        *progress = Some(Progress { running: true, ..Progress::default() });
    }
    tokio::spawn(async move {
        let result = run_sync(&app, source, icloud).await;
        app.weight.update(|p| {
            p.running = false;
            if let Err(error) = &result {
                p.errors.push(format!("{error:#}"));
            }
            tracing::info!(total = p.total, added = p.added, review = p.review.len(), errors = p.errors.len(), "weight sync finished");
        });
    });
    Ok(())
}

async fn run_sync(app: &AppState, source: Source, icloud: Arc<ICloud>) -> Result<()> {
    let (_, mut reports) = source.list(&icloud).await?;
    let known = app.db.weight_report_keys()?;
    reports.retain(|r| !known.contains(&r.key));
    app.weight.update(|p| p.total = reports.len());

    let mut waiting = reports.into_iter();
    let mut tasks = JoinSet::new();
    loop {
        while tasks.len() < PARALLEL {
            let Some(report) = waiting.next() else { break };
            let icloud = icloud.clone();
            tasks.spawn(async move {
                let result = read_report(&icloud, &report).await;
                (report, result)
            });
        }
        let Some(done) = tasks.join_next().await else { break };
        let (report, result) = done.context("Reading a report stopped unexpectedly")?;
        let mut added = false;
        let mut review = None;
        let mut error = None;
        match result {
            Ok(Ok(reading)) => added = app.db.save_weight_report(&report.key, &report.name, Some(&reading))?,
            Ok(Err((reason, draft))) => {
                review = Some(Review { key: report.key, file_name: report.name, reason, draft });
            }
            Err(e) => error = Some(format!("{}: {e:#}", report.name)),
        }
        app.weight.update(|p| {
            p.processed += 1;
            p.added += usize::from(added);
            p.review.extend(review);
            p.errors.extend(error);
        });
    }
    app.db.checkpoint_if_wal_exceeds_limit()?;
    Ok(())
}

type Parsed = std::result::Result<Reading, (Reason, Draft)>;

/// Err means the file could not be fetched and is tried again on the next sync.
async fn read_report(icloud: &ICloud, report: &Report) -> Result<Parsed> {
    let bytes = match &report.place {
        Place::ICloud(file) => icloud.download(file, MAX_REPORT_BYTES).await?,
        Place::Local(path) => read_local(path)?,
    };
    if !cfg!(target_os = "macos") {
        return Ok(Err((Reason::Unsupported, Draft::default())));
    }
    Ok(match recognize_text(&bytes).await {
        Ok(pieces) => parse_report(&pieces),
        Err(error) => {
            tracing::warn!(error = %format!("{error:#}"), "could not read a weight report");
            Err((Reason::Missing, Draft::default()))
        }
    })
}

/// A piece of recognized text with its left edge and vertical middle, both 0 to 1 from the top left.
#[derive(Debug, Deserialize)]
struct Piece {
    text: String,
    x: f64,
    y: f64,
}

async fn recognize_text(pdf: &[u8]) -> Result<Vec<Piece>> {
    let file = tempfile::Builder::new().suffix(".pdf").tempfile()?;
    std::fs::write(file.path(), pdf)?;
    let output = tokio::process::Command::new("/usr/bin/osascript")
        .args(["-l", "JavaScript", "-e", include_str!("read_pdf_text.js")])
        .arg(file.path())
        .kill_on_drop(true)
        .output();
    let output = tokio::time::timeout(Duration::from_secs(60), output).await.context("Reading the report took too long")??;
    if !output.status.success() {
        bail!("{}", String::from_utf8_lossy(&output.stderr).trim());
    }
    serde_json::from_slice(&output.stdout).context("Unexpected text recognition output")
}

fn number(text: &str) -> Option<f64> {
    let text = text.trim_start_matches(|c: char| !c.is_ascii_digit());
    let end = text.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(text.len());
    text[..end].parse().ok()
}

/// Reads the table on a report's first page. The value of a row is the number in the
/// "Measurement" column at the row label's height.
fn parse_report(pieces: &[Piece]) -> Parsed {
    let Some(header) = pieces.iter().find(|p| p.text.starts_with("Measurement")) else {
        return Err((Reason::Missing, Draft::default()));
    };
    let to_kg = if header.text.to_lowercase().contains("kg") { 1.0 } else { KG_PER_LB };
    let row = |label: &str| {
        // The charts lower on the page repeat the labels, so take the topmost.
        let label = pieces
            .iter()
            .filter(|p| p.x < header.x - 0.1 && p.y > header.y && p.text.trim().eq_ignore_ascii_case(label))
            .min_by(|a, b| a.y.total_cmp(&b.y))?;
        pieces
            .iter()
            .filter(|p| p.x > header.x - 0.02 && p.x < header.x + 0.1 && (p.y - label.y).abs() < 0.011)
            .min_by(|a, b| (a.y - label.y).abs().total_cmp(&(b.y - label.y).abs()))
            .and_then(|p| number(&p.text))
    };
    let after = |label: &str| pieces.iter().find_map(|p| p.text.split_once(label).map(|(_, rest)| rest.trim_start_matches([':', ' '])));

    let fat_mass = row("Body Fat Mass").map(|v| v * to_kg);
    let draft = Draft {
        test_time: after("Test Date").and_then(parse_test_date),
        weight_kg: row("Weight").map(|v| v * to_kg),
        body_fat_pct: after("Body Fat Percentage").and_then(number),
        // Printed on two lines, "Skeletal" above "Muscle Mass".
        skeletal_muscle_kg: row("Skeletal").or_else(|| row("Skeletal Muscle Mass")).map(|v| v * to_kg),
    };
    let (Some(test_time), Some(weight_kg), Some(fat_pct), Some(muscle_kg), Some(fat_mass)) =
        (draft.test_time.clone(), draft.weight_kg, draft.body_fat_pct, draft.skeletal_muscle_kg, fat_mass)
    else {
        return Err((Reason::Missing, draft));
    };
    let reading = Reading { test_time, weight_kg, body_fat_pct: Some(fat_pct), skeletal_muscle_kg: Some(muscle_kg) };
    // A misread digit in weight, fat mass or fat % breaks this; 0.15 allows for printed rounding.
    let agrees = (fat_mass / weight_kg * 100.0 - fat_pct).abs() <= 0.15 && (0.2..0.7).contains(&(muscle_kg / weight_kg));
    if !agrees || check(&reading).is_err() {
        return Err((Reason::Suspicious, draft));
    }
    Ok(reading)
}

/// "Dec 6, 2026 at 9:01:13 AM", with or without the space before AM.
fn parse_test_date(text: &str) -> Option<String> {
    let time = NaiveDateTime::parse_from_str(text.trim(), "%b %d, %Y at %I:%M:%S %p").ok()?;
    Some(time.format(TIME_FORMAT).to_string())
}

fn check(reading: &Reading) -> Result<()> {
    let time = NaiveDateTime::parse_from_str(&reading.test_time, TIME_FORMAT).context("Enter a valid date and time")?;
    ensure!(time <= Local::now().naive_local() + chrono::Duration::days(1), "The date is in the future");
    ensure!((20.0..=300.0).contains(&reading.weight_kg), "Check the weight");
    ensure!(reading.body_fat_pct.is_none_or(|v| (1.0..=75.0).contains(&v)), "Check the body fat %");
    ensure!(reading.skeletal_muscle_kg.is_none_or(|v| v > 0.0 && v < reading.weight_kg), "Check the skeletal muscle");
    Ok(())
}

/// Saves the values typed in for a report on the review list, or skips the report for good (None).
pub fn resolve_review(app: &AppState, key: &str, reading: Option<&Reading>) -> Result<()> {
    if let Some(reading) = reading {
        check(reading)?;
    }
    let mut progress = app.weight.progress.lock().expect("weight sync mutex poisoned");
    let review = &mut progress.as_mut().context("Sync again to review this report")?.review;
    let index = review.iter().position(|r| r.key == key).context("That report was already reviewed")?;
    app.db.save_weight_report(key, &review[index].file_name, reading)?;
    review.remove(index);
    Ok(())
}

impl Database {
    fn weight_report_keys(&self) -> Result<HashSet<String>> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare("SELECT source_key FROM weight_reports")?;
            let keys = stmt.query_map([], |r| r.get(0))?.collect::<duckdb::Result<_>>()?;
            Ok(keys)
        })
    }

    /// Returns whether this added a reading that was not there yet. A report without a reading is
    /// one the user skipped.
    fn save_weight_report(&self, key: &str, file_name: &str, reading: Option<&Reading>) -> Result<bool> {
        self.with_conn(|conn| {
            let time = reading.map(|r| r.test_time.as_str());
            let known: i64 = conn.query_row(
                "SELECT COUNT(*) FROM weight_reports WHERE test_time = CAST(?1 AS TIMESTAMP)",
                params![time],
                |r| r.get(0),
            )?;
            conn.execute(
                "INSERT INTO weight_reports (source_key, file_name, test_time, weight_kg, body_fat_pct, skeletal_muscle_kg) \
                 VALUES (?1, ?2, CAST(?3 AS TIMESTAMP), ?4, ?5, ?6) ON CONFLICT DO NOTHING",
                params![
                    key,
                    file_name,
                    time,
                    reading.map(|r| r.weight_kg),
                    reading.and_then(|r| r.body_fat_pct),
                    reading.and_then(|r| r.skeletal_muscle_kg)
                ],
            )?;
            Ok(reading.is_some() && known == 0)
        })
    }

    /// Oldest first. The same report from two places (a link, then a folder) counts once.
    fn weight_readings(&self) -> Result<Vec<Reading>> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT DISTINCT ON (test_time) strftime(test_time, '%Y-%m-%dT%H:%M:%S'), weight_kg, body_fat_pct, skeletal_muscle_kg \
                 FROM weight_reports WHERE test_time IS NOT NULL ORDER BY test_time, imported_at DESC",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok(Reading { test_time: r.get(0)?, weight_kg: r.get(1)?, body_fat_pct: r.get(2)?, skeletal_muscle_kg: r.get(3)? })
            })?;
            Ok(rows.collect::<duckdb::Result<_>>()?)
        })
    }
}

#[cfg(test)]
mod tests;
