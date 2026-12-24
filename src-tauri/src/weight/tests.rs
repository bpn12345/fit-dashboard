use super::*;
use crate::{icloud::tests::fake_icloud, state::StorageInfo};

fn piece(text: &str, x: f64, y: f64) -> Piece {
    Piece { text: text.into(), x, y }
}

/// A report's layout as macOS recognizes it, with made-up values.
fn report(weight: &str, fat_mass: &str, fat_pct: &str, unit: &str) -> Vec<Piece> {
    vec![
        piece("Test Date : Jan 5, 2026 at 7:30:09AM", 0.671, 0.097),
        piece(&format!("Measurement({unit})"), 0.205, 0.147),
        piece("Optimal Range", 0.347, 0.147),
        piece("Weight", 0.053, 0.171),
        piece("140.0-190.0", 0.357, 0.171),
        piece(weight, 0.24, 0.172),
        piece("Body Fat Mass", 0.053, 0.195),
        piece(fat_mass, 0.242, 0.195),
        piece("Bone Mass", 0.053, 0.218),
        piece("9.0", 0.246, 0.219),
        piece("Muscle Mass", 0.053, 0.291),
        piece("150.0", 0.238, 0.291),
        piece("Skeletal", 0.053, 0.308),
        piece("90.0", 0.244, 0.314),
        piece("Muscle Mass", 0.053, 0.318),
        piece("Weight(lb)", 0.051, 0.398),
        piece(&format!("Body Fat Percentage: {fat_pct} %"), 0.645, 0.45),
    ]
}

fn app(directory: &Path) -> Result<AppState> {
    let data_dir = directory.to_string_lossy().into_owned();
    Ok(AppState::new(
        Database::new(":memory:")?,
        StorageInfo { fit_files_dir: data_dir.clone(), db_path: ":memory:".into(), data_dir },
    ))
}

fn reading(time: &str, weight_kg: f64) -> Reading {
    Reading { test_time: time.into(), weight_kg, body_fat_pct: Some(20.0), skeletal_muscle_kg: None }
}

#[test]
fn reads_the_table_and_converts_pounds() {
    let parsed = parse_report(&report("200.0", "40.0", "20.0", "Ib")).unwrap();
    assert_eq!(parsed.test_time, "2026-01-05T07:30:09");
    assert!((parsed.weight_kg - 90.718).abs() < 0.001);
    assert!((parsed.skeletal_muscle_kg.unwrap() - 40.823).abs() < 0.001, "not the plain Muscle Mass row");
    assert_eq!(parsed.body_fat_pct, Some(20.0));
    assert_eq!(parse_report(&report("200.0", "40.0", "20.0", "kg")).unwrap().weight_kg, 200.0);
}

#[test]
fn a_misread_digit_or_missing_value_goes_to_review() {
    for (weight, fat_mass, fat_pct) in [("209.0", "40.0", "20.0"), ("200.0", "46.0", "20.0"), ("200.0", "40.0", "26.0"), ("2000", "400", "20.0")] {
        let (reason, draft) = parse_report(&report(weight, fat_mass, fat_pct, "lb")).unwrap_err();
        assert_eq!(reason, Reason::Suspicious, "{weight} {fat_mass} {fat_pct}");
        assert!(draft.weight_kg.is_some(), "what was read is offered for correction");
    }
    let (reason, draft) = parse_report(&report("--", "40.0", "20.0", "lb")).unwrap_err();
    assert_eq!((reason, draft.weight_kg, draft.body_fat_pct), (Reason::Missing, None, Some(20.0)));
    assert_eq!(parse_report(&[piece("An invoice", 0.1, 0.1)]).unwrap_err(), (Reason::Missing, Draft::default()));
}

#[test]
fn the_same_report_from_two_places_counts_once() -> Result<()> {
    let db = Database::new(":memory:")?;
    assert!(db.save_weight_report("icloud:1", "a.pdf", Some(&reading("2026-01-06T07:00:00", 80.5)))?);
    assert!(!db.save_weight_report("file:1", "a.pdf", Some(&reading("2026-01-06T07:00:00", 80.5)))?);
    assert!(db.save_weight_report("icloud:2", "b.pdf", Some(&reading("2026-01-05T07:00:00", 81.0)))?);
    assert!(!db.save_weight_report("icloud:3", "invoice.pdf", None)?);
    let times: Vec<_> = db.weight_readings()?.into_iter().map(|r| r.test_time).collect();
    assert_eq!(times, ["2026-01-05T07:00:00", "2026-01-06T07:00:00"]);
    assert_eq!(db.weight_report_keys()?.len(), 4);
    Ok(())
}

#[tokio::test]
async fn unreadable_reports_wait_for_review_and_are_not_asked_about_twice() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let app = app(directory.path())?;
    let files = vec![("one", "pdf", b"not a pdf".to_vec()), ("two", "PDF", b"nor this".to_vec()), ("video", "mov", b"x".to_vec())];
    let base = fake_icloud(files, true).await;
    let icloud = Arc::new(ICloud::with_base_url(&base)?);
    let sync = || async {
        *app.weight.progress.lock().unwrap() = Some(Progress::default());
        run_sync(&app, Source::Link("abc".into()), icloud.clone()).await?;
        Ok::<_, anyhow::Error>(status(&app)?.progress.unwrap())
    };

    let progress = sync().await?;
    assert_eq!((progress.total, progress.processed, progress.added), (2, 2, 0), "the video is not a report");
    assert_eq!((progress.review.len(), progress.errors.len()), (2, 0));

    let keys: Vec<_> = progress.review.iter().map(|r| r.key.clone()).collect();
    assert!(resolve_review(&app, &keys[0], Some(&reading("2026-01-05T07:00:00", 5.0))).is_err(), "5 kg is refused");
    resolve_review(&app, &keys[0], Some(&reading("2026-01-05T07:00:00", 80.0)))?;
    resolve_review(&app, &keys[1], None)?;
    assert!(resolve_review(&app, "made-up", None).is_err());

    assert_eq!(sync().await?.total, 0);
    assert_eq!(status(&app)?.readings, [reading("2026-01-05T07:00:00", 80.0)]);
    Ok(())
}

#[tokio::test]
async fn the_source_is_checked_and_stored_encrypted() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let app = app(directory.path())?;
    let icloud = ICloud::with_base_url(&fake_icloud(vec![], true).await)?;
    let link = "https://www.icloud.com/iclouddrive/0secretId#Reports";
    set_source_with(&app, Some(link), &icloud).await?;
    assert_eq!(status(&app)?.source.as_deref(), Some("Reports"));
    for file in std::fs::read_dir(directory.path())? {
        let bytes = std::fs::read(file?.path())?;
        assert!(!bytes.windows(9).any(|w| w == b"0secretId"));
    }

    for bad in ["https://example.com/folder", "reports", "/no/such/folder"] {
        assert!(set_source_with(&app, Some(bad), &icloud).await.is_err(), "{bad}");
    }
    assert_eq!(status(&app)?.source.as_deref(), Some("Reports"), "a bad value keeps the old one");

    let reports = directory.path().join("Reports");
    std::fs::create_dir(&reports)?;
    set_source_with(&app, Some(&reports.to_string_lossy()), &icloud).await?;
    assert_eq!(status(&app)?.source.as_deref(), Some("Reports"));
    set_source_with(&app, None, &icloud).await?;
    assert_eq!(status(&app)?.source, None);
    assert!(start_sync(app.clone()).is_err(), "nothing to sync from");
    Ok(())
}
