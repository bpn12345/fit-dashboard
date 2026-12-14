use std::{collections::HashMap, sync::Arc};

use axum::{
    extract::{Path as RoutePath, Query},
    http::HeaderMap,
    response::IntoResponse,
    routing::{get, post},
    Json, Router,
};
use serde_json::json;
use zip::write::SimpleFileOptions;

use super::*;
use crate::{database::Database, fit_parser::parse_activity_bytes, state::StorageInfo};

// A FIT header, two timestamped records, and a file CRC.
const FIT_BYTES: &[u8] = &[
    12, 16, 0, 0, 19, 0, 0, 0, 46, 70, 73, 84, 64, 0, 0, 20, 0, 1, 253, 4, 134, 0, 0, 202, 154, 59,
    0, 10, 202, 154, 59, 136, 192,
];

#[tokio::test]
async fn downloads_only_missing_ids_and_retries_a_rate_limited_request() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let fit_dir = directory.path().join("fit-files");
    fs::create_dir(&fit_dir)?;
    let app = AppState::new(
        Database::new(":memory:")?,
        StorageInfo {
            data_dir: directory.path().to_string_lossy().into_owned(),
            db_path: ":memory:".into(),
            fit_files_dir: fit_dir.to_string_lossy().into_owned(),
        },
    );
    app.db
        .insert_activity(parse_activity_bytes("101_ACTIVITY.fit", FIT_BYTES)?)?;
    fs::write(fit_dir.join("garmin_102.fit"), FIT_BYTES)?;
    app.garmin.state.lock().unwrap().progress = Some(SyncProgress::default());

    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    zip.start_file(
        "../104_ACTIVITY.FIT",
        SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated),
    )?;
    zip.write_all(FIT_BYTES)?;
    let zip = zip.finish()?.into_inner();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let download_requests = requests.clone();
    let mock = Router::new()
        .route(TOKEN_PATH, post(|headers: HeaderMap| async move {
            assert_eq!(headers[AUTHORIZATION], "ApiKey test-key");
            "test-token\n"
        }))
        .route(ACTIVITIES_PATH, get(|headers: HeaderMap, Query(query): Query<HashMap<String, String>>| async move {
            assert_eq!(headers[AUTHORIZATION], "Bearer test-token");
            assert_eq!(query["excludeChildren"], "false");
            Json(match query["start"].as_str() {
                "0" => json!([{ "activityId": 101 }, { "activityId": 102 }]),
                "2" => json!([{ "activityId": 103, "manualActivity": true }, { "activityId": 104 }]),
                "4" => json!([]),
                _ => panic!("Unexpected activity list offset"),
            })
        }))
        .route(&format!("{DOWNLOAD_PATH}/{{id}}"), get(move |headers: HeaderMap, RoutePath(id): RoutePath<i64>| {
            let zip = zip.clone();
            let requests = download_requests.clone();
            async move {
                assert_eq!(headers[AUTHORIZATION], "Bearer test-token");
                assert_eq!(id, 104);
                let mut requests = requests.lock().unwrap();
                requests.push(Instant::now());
                if requests.len() == 1 {
                    (StatusCode::TOO_MANY_REQUESTS, [(RETRY_AFTER, "2")]).into_response()
                } else {
                    zip.into_response()
                }
            }
        }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let address = listener.local_addr()?;
    let server = tokio::spawn(async move { axum::serve(listener, mock).await });
    let result = run_sync(&app, "test-key", &format!("http://{address}")).await;
    server.abort();
    result?;

    let state = app.garmin.state.lock().unwrap();
    let progress = state.progress.as_ref().unwrap();
    let requests = requests.lock().unwrap();
    assert_eq!(requests.len(), 2);
    assert!(requests[1] - requests[0] >= Duration::from_secs(2));
    assert_eq!(progress.total, 2);
    assert_eq!(progress.processed, 2);
    assert_eq!(progress.downloaded, 1);
    assert_eq!(progress.without_fit, 1);
    assert!(progress.errors.is_empty());
    assert_eq!(fs::read(fit_dir.join("garmin_104.fit"))?, FIT_BYTES);
    assert!(!directory.path().join("104_ACTIVITY.FIT").exists());
    Ok(())
}

#[tokio::test]
async fn remembers_activities_without_a_fit_file_and_skips_them_next_sync() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let fit_dir = directory.path().join("fit-files");
    fs::create_dir(&fit_dir)?;
    let app = AppState::new(
        Database::new(":memory:")?,
        StorageInfo {
            data_dir: directory.path().to_string_lossy().into_owned(),
            db_path: ":memory:".into(),
            fit_files_dir: fit_dir.to_string_lossy().into_owned(),
        },
    );

    // Activity 201 has a FIT file; 202's export holds only a GPX track.
    let zip_with = |name: &str, bytes: &[u8]| -> Result<Vec<u8>> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file(name, SimpleFileOptions::default())?;
        zip.write_all(bytes)?;
        Ok(zip.finish()?.into_inner())
    };
    let fit_zip = zip_with("201_ACTIVITY.fit", FIT_BYTES)?;
    let gpx_zip = zip_with("202_ACTIVITY.gpx", b"<gpx></gpx>")?;
    let downloads = Arc::new(Mutex::new(Vec::<i64>::new()));
    let seen = downloads.clone();
    let mock = Router::new()
        .route(TOKEN_PATH, post(|| async { "test-token" }))
        .route(ACTIVITIES_PATH, get(|Query(query): Query<HashMap<String, String>>| async move {
            Json(match query["start"].as_str() {
                "0" => json!([{ "activityId": 201 }, { "activityId": 202 }]),
                _ => json!([]),
            })
        }))
        .route(&format!("{DOWNLOAD_PATH}/{{id}}"), get(move |RoutePath(id): RoutePath<i64>| {
            let (fit_zip, gpx_zip, seen) = (fit_zip.clone(), gpx_zip.clone(), seen.clone());
            async move {
                seen.lock().unwrap().push(id);
                if id == 201 { fit_zip } else { gpx_zip }
            }
        }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let address = listener.local_addr()?;
    let server = tokio::spawn(async move { axum::serve(listener, mock).await });
    let base = format!("http://{address}");

    app.garmin.state.lock().unwrap().progress = Some(SyncProgress::default());
    run_sync(&app, "test-key", &base).await?;
    {
        let state = app.garmin.state.lock().unwrap();
        let progress = state.progress.as_ref().unwrap();
        assert_eq!((progress.total, progress.downloaded, progress.without_fit), (2, 1, 1));
    }

    app.garmin.state.lock().unwrap().progress = Some(SyncProgress::default());
    run_sync(&app, "test-key", &base).await?;
    server.abort();

    let state = app.garmin.state.lock().unwrap();
    let progress = state.progress.as_ref().unwrap();
    assert_eq!(progress.total, 0, "second sync should have nothing left to fetch");
    assert_eq!(*downloads.lock().unwrap(), vec![201, 202], "202 must not be requested twice");
    assert!(progress.errors.is_empty());
    Ok(())
}
