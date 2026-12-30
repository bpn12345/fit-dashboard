use std::{path::Path as FsPath, sync::Arc, time::Duration};

use axum::{
    extract::{DefaultBodyLimit, Multipart, Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    routing::{get, patch, post, put},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use tower_http::cors::{Any, CorsLayer};
use tower_http::trace::{DefaultMakeSpan, DefaultOnRequest, TraceLayer};

use crate::{
    ask::{self, AskConfig, Turn},
    ask_tools,
    auth::{create_session, hash_password, verify_password},
    garmin_key,
    records,
    fit_parser::{is_non_activity_fit_error, parse_activity_bytes},
    garmin::{GarminStatus, GarminSync, SyncProgress as GarminSyncProgress},
    models::{Credentials, RenameActivityPayload, TokenResponse, UnlockPayload},
    pull_ups,
    squats,
    state::AppState,
    strength,
    weight,
};

const UNLOCK_FAILED_COUNT_KEY: &str = "auth.unlock.failed_count";
const UNLOCK_BLOCK_UNTIL_KEY: &str = "auth.unlock.block_until_utc";

#[derive(Deserialize)]
pub struct RecordsQuery {
    pub resolution_ms: Option<i64>,
}

/// SHA-256 hash of the valid supporter code.
const SUPPORTER_HASH: &str =
    "20268baf2f8af1792eaf2cd864c29b3b6698b4387810f39946fbccbc350bf5c3";
const SYNC_WAL_CHECKPOINT_EVERY_IMPORTED: usize = 10;

pub fn app(state: AppState) -> Router {
    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods(Any)
        .allow_headers(Any);

    Router::new()
        .route("/api/status", get(status))
        .route("/api/onboard", post(onboard))
        .route("/api/unlock", post(unlock))
        .route("/api/logout", post(logout))
        .route("/api/import-fit", post(import_fit))
        .route("/api/sync-fit-files", post(sync_fit_files))
        .route("/api/sync-fit-files/list", get(list_sync_files))
        .route("/api/sync-fit-files/process", post(process_sync_file))
        .route("/api/garmin/status", get(garmin_status))
        .route("/api/garmin/api-key", put(set_garmin_key))
        .route("/api/garmin/sync", post(start_garmin_sync))
        .route("/api/weight", get(weight_status))
        .route("/api/weight/source", put(set_weight_source))
        .route("/api/weight/sync", post(start_weight_sync))
        .route("/api/weight/review", post(resolve_weight_review))
        .route("/api/squats", get(squat_status))
        .route("/api/squats/source", put(set_squat_source))
        .route("/api/pull-ups", get(pull_up_status))
        .route("/api/pull-ups/source", put(set_pull_up_source))
        .route("/api/strength", get(strength_status))
        .route("/api/strength/source", put(set_strength_source))
        .route("/api/storage-info", get(get_storage_info))
        .route("/api/blacklist/count", get(get_blacklisted_hash_count))
        .route("/api/blacklist/clear", post(clear_blacklisted_hashes))
        .route("/api/activities", get(list_activities))
        .route("/api/activities/{id}", patch(rename_activity).delete(delete_activity))
        .route("/api/overview", get(overview))
        .route("/api/records/{id}", get(records))
        .route("/api/supporter/verify", post(verify_supporter_code))
        .route("/api/supporter/status", get(get_supporter_status).post(set_supporter_status))
        .route("/api/supporter/donation", get(get_donation_dismissed).post(set_donation_dismissed))
        .route("/api/ask", post(ask_question))
        .route("/api/ask/tool", post(ask_tool))
        .route("/api/ai/status", get(ai_status))
        .route("/api/ai/key", put(set_ai_key))
        .route("/api/stats/recompute", post(recompute_stats))
        .route("/api/personal-records", get(personal_records))
        .route("/api/personal-records/{key}", get(distance_ranking))
        .route("/api/activities/{id}/efforts", get(activity_efforts))
        .layer(DefaultBodyLimit::max(64 * 1024 * 1024))
        .layer(
            TraceLayer::new_for_http()
                .make_span_with(DefaultMakeSpan::new().level(tracing::Level::DEBUG))
                .on_request(DefaultOnRequest::new().level(tracing::Level::DEBUG))
                .on_response(
                    |response: &axum::http::Response<_>, latency: Duration, _span: &tracing::Span| {
                        let status = response.status();
                        let latency_ms = latency.as_millis();

                        if status.is_server_error() {
                            tracing::error!(status = %status, latency_ms, "request completed with server error");
                        } else if status.is_client_error() {
                            tracing::warn!(status = %status, latency_ms, "request completed with client error");
                        } else {
                            tracing::info!(status = %status, latency_ms, "request completed");
                        }
                    },
                ),
        )
        .layer(cors)
        .with_state(Arc::new(state))
}

async fn status(State(state): State<Arc<AppState>>) -> Result<Json<serde_json::Value>, StatusCode> {
    tracing::debug!("status endpoint invoked");
    let has_user = state
        .db
        .has_user()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!({ "needs_onboarding": !has_user })))
}

async fn onboard(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<Credentials>,
) -> Result<Json<TokenResponse>, StatusCode> {
    tracing::info!(username = %payload.username, "onboard attempt");
    if state.db.has_user().map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)? {
        tracing::warn!("onboard denied: user already exists");
        return Err(StatusCode::CONFLICT);
    }
    if payload.setup_code.trim() != &*state.setup_code {
        tracing::warn!("onboard denied: wrong setup code");
        return Err(StatusCode::FORBIDDEN);
    }

    let hash = hash_password(&payload.password).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    state
        .db
        .create_user(&payload.username, &hash)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let token = create_session(&state.db).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    tracing::info!("onboard successful and session issued");
    Ok(Json(TokenResponse { token }))
}

async fn unlock(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<UnlockPayload>,
) -> Result<Json<TokenResponse>, StatusCode> {
    if let Some(until) = get_unlock_block_until(&state)? {
        if chrono::Utc::now() < until {
            let wait_seconds = (until - chrono::Utc::now()).num_seconds().max(1);
            tracing::warn!(wait_seconds, "unlock temporarily blocked due to repeated failures");
            return Err(StatusCode::TOO_MANY_REQUESTS);
        }
    }

    let hash = state
        .db
        .get_password_hash()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::NOT_FOUND)?;

    let ok = verify_password(&payload.password, &hash).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if !ok {
        let blocked = register_unlock_failure(&state)?;
        if blocked {
            tracing::warn!("unlock failed; applied 30-second throttle window");
            return Err(StatusCode::TOO_MANY_REQUESTS);
        }
        tracing::warn!("unlock failed with invalid password");
        return Err(StatusCode::UNAUTHORIZED);
    }

    clear_unlock_throttle(&state)?;

    let token = create_session(&state.db).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    tracing::info!("unlock successful and session rotated");
    Ok(Json(TokenResponse { token }))
}

async fn logout(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, StatusCode> {
    let token = extract_session(&state, &headers)?;
    state
        .db
        .delete_session(&token)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    tracing::info!("logout successful; session deleted");
    Ok(StatusCode::NO_CONTENT)
}

async fn import_fit(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    mut multipart: Multipart,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    tracing::info!("import-fit request received");
    ensure_session(&state, &headers)
        .map_err(|s| (s, Json(serde_json::json!({ "error": "unauthorized" }))))?;

    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|_| {
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "invalid multipart request" })),
            )
        })?
    {
        if field.name() != Some("file") {
            continue;
        }

        let file_name = field.file_name().unwrap_or("activity.fit").to_string();
        tracing::info!(file_name = %file_name, "processing activity upload");
        let bytes = field.bytes().await.map_err(|_| {
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "failed reading upload bytes" })),
            )
        })?;
        let hash = sha256_hex(&bytes);

        match state.db.is_hash_blacklisted(&hash) {
            Ok(true) => {
                tracing::info!(file_name = %file_name, file_hash = %hash, "upload skipped: blacklisted");
                return Ok(Json(serde_json::json!({ "status": "skipped" })));
            }
            Ok(false) => {}
            Err(_) => {
                return Err((
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({ "error": "database query failed" })),
                ));
            }
        }

        let parsed = match parse_activity_bytes(&file_name, &bytes) {
            Ok(v) => v,
            Err(e) => {
                if is_non_activity_fit_error(&e) {
                    state
                        .db
                        .add_blacklisted_hash(&hash)
                        .map_err(|_| {
                            (
                                StatusCode::INTERNAL_SERVER_ERROR,
                                Json(serde_json::json!({ "error": "failed updating blacklist" })),
                            )
                        })?;
                    tracing::info!(file_name = %file_name, "upload skipped: non-activity FIT file");
                    return Ok(Json(serde_json::json!({ "status": "skipped" })));
                }
                return Err((
                    StatusCode::BAD_REQUEST,
                    Json(serde_json::json!({ "error": format!("parse failed: {e}") })),
                ));
            }
        };

        // Manual imports always clear blacklist for this hash.
        state
            .db
            .remove_blacklisted_hash(&parsed.file_hash)
            .map_err(|_| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({ "error": "failed updating blacklist" })),
                )
            })?;

        if state
            .db
            .is_file_imported(&parsed.file_hash)
            .map_err(|_| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({ "error": "database query failed" })),
                )
            })?
        {
            tracing::info!(file_name = %file_name, file_hash = %parsed.file_hash, "duplicate activity upload skipped");
            return Ok(Json(serde_json::json!({ "status": "duplicate" })));
        }

        if state
            .db
            .activity_exists_with_exact_times(&parsed.start_ts_utc, &parsed.end_ts_utc)
            .map_err(|_| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({ "error": "database query failed" })),
                )
            })?
        {
            tracing::info!(file_name = %file_name, start_ts = %parsed.start_ts_utc, end_ts = %parsed.end_ts_utc, "duplicate activity upload skipped: start/end timestamps already exist");
            return Ok(Json(serde_json::json!({ "status": "duplicate" })));
        }

        let source_format = parsed.source_format.clone();
        let file_hash = parsed.file_hash.clone();
        let id = state
            .db
            .insert_activity(parsed)
            .map_err(|_| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({ "error": "failed inserting activity" })),
                )
            })?;

        if let Err(e) = persist_fit_file(&state, &file_name, &bytes, &file_hash).await {
            tracing::error!(activity_id = id, file_name = %file_name, error = %e, "upload persistence failed after DB insert; rolling back activity");
            if let Err(rb_err) = state.db.delete_activity(id) {
                tracing::error!(activity_id = id, file_name = %file_name, error = %rb_err, "rollback failed after upload persistence error");
            }
            return Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": format!("failed storing file: {e}") })),
            ));
        }

        tracing::info!(activity_id = id, file_name = %file_name, source_format = %source_format, "activity upload imported successfully");
        return Ok(Json(serde_json::json!({ "status": "ok", "activity_id": id })));
    }

    Err((
        StatusCode::BAD_REQUEST,
        Json(serde_json::json!({ "error": "no file field found; expected field named 'file'" })),
    ))
}

async fn list_activities(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, StatusCode> {
    ensure_session(&state, &headers)?;
    let rows = state
        .db
        .list_activities()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    tracing::debug!(count = rows.len(), "list_activities completed");
    Ok(Json(serde_json::json!(rows)))
}

async fn overview(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, StatusCode> {
    ensure_session(&state, &headers)?;
    let stats = state
        .db
        .overview()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    tracing::debug!(
        activity_count = stats.activity_count,
        total_distance_m = stats.total_distance_m,
        total_duration_s = stats.total_duration_s,
        "overview completed"
    );
    Ok(Json(serde_json::json!(stats)))
}

async fn records(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Query(q): Query<RecordsQuery>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    ensure_session(&state, &headers)?;
    let resolution = q.resolution_ms.unwrap_or(10_000);
    let rows = state
        .db
        .records_downsampled(id, resolution)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    tracing::debug!(activity_id = id, resolution_ms = resolution, count = rows.len(), "records completed");
    Ok(Json(serde_json::json!(rows)))
}

async fn rename_activity(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(payload): Json<RenameActivityPayload>,
) -> Result<impl IntoResponse, StatusCode> {
    ensure_session(&state, &headers)?;
    tracing::info!(activity_id = id, "rename_activity endpoint invoked");
    let name = payload.name.trim();
    if name.is_empty() {
        tracing::warn!(activity_id = id, "rename_activity rejected: empty name");
        return Err(StatusCode::BAD_REQUEST);
    }

    let changed = state
        .db
        .rename_activity(id, name)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if !changed {
        tracing::warn!(activity_id = id, "rename_activity failed: not found");
        return Err(StatusCode::NOT_FOUND);
    }
    tracing::info!(activity_id = id, "rename_activity completed");
    Ok(StatusCode::NO_CONTENT)
}

async fn delete_activity(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Result<impl IntoResponse, StatusCode> {
    ensure_session(&state, &headers)?;
    tracing::info!(activity_id = id, "delete_activity endpoint invoked");
    let file_hash = state
        .db
        .get_activity_hash(id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let changed = state
        .db
        .delete_activity(id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if !changed {
        tracing::warn!(activity_id = id, "delete_activity failed: not found");
        return Err(StatusCode::NOT_FOUND);
    }
    if let Some(hash) = file_hash {
        state
            .db
            .add_blacklisted_hash(&hash)
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    }
    tracing::info!(activity_id = id, "delete_activity completed");
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize)]
struct SyncSummary {
    scanned: usize,
    imported: usize,
    duplicates: usize,
    blacklisted: usize,
    skipped: usize,
    failed: usize,
}

async fn sync_fit_files(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, StatusCode> {
    tracing::info!("sync-fit-files request received");
    ensure_session(&state, &headers)?;

    let mut summary = SyncSummary {
        scanned: 0,
        imported: 0,
        duplicates: 0,
        blacklisted: 0,
        skipped: 0,
        failed: 0,
    };
    let mut imported_since_checkpoint = 0usize;

    let mut dir = tokio::fs::read_dir(&state.storage.fit_files_dir)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    while let Some(entry) = dir
        .next_entry()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    {
        let path = entry.path();
        if !is_supported_activity_file(&path) {
            continue;
        }

        summary.scanned += 1;
        let bytes = match tokio::fs::read(&path).await {
            Ok(b) => b,
            Err(_) => {
                summary.failed += 1;
                continue;
            }
        };
        let hash = sha256_hex(&bytes);

        match state.db.is_hash_blacklisted(&hash) {
            Ok(true) => {
                summary.blacklisted += 1;
                continue;
            }
            Ok(false) => {}
            Err(_) => {
                summary.failed += 1;
                continue;
            }
        }

        match state.db.is_file_imported(&hash) {
            Ok(true) => {
                summary.duplicates += 1;
                continue;
            }
            Ok(false) => {}
            Err(_) => {
                summary.failed += 1;
                continue;
            }
        }

        let file_name = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("activity")
            .to_string();

        let parsed = match parse_activity_bytes(&file_name, &bytes) {
            Ok(v) => v,
            Err(e) => {
                if is_non_activity_fit_error(&e) {
                    if state.db.add_blacklisted_hash(&hash).is_err() {
                        summary.failed += 1;
                        continue;
                    }
                    if is_fit_file(&path)
                        && move_sync_file_to_incompatible(&state, &path, &hash)
                            .await
                            .is_err()
                    {
                        summary.failed += 1;
                        continue;
                    }
                    summary.skipped += 1;
                } else {
                    if is_fit_file(&path)
                        && move_sync_file_to_incompatible(&state, &path, &hash)
                            .await
                            .is_ok()
                    {
                        summary.skipped += 1;
                    } else {
                        summary.failed += 1;
                    }
                }
                continue;
            }
        };

        match state
            .db
            .activity_exists_with_exact_times(&parsed.start_ts_utc, &parsed.end_ts_utc)
        {
            Ok(true) => {
                summary.duplicates += 1;
                continue;
            }
            Ok(false) => {}
            Err(_) => {
                summary.failed += 1;
                continue;
            }
        }

        match state.db.insert_activity(parsed) {
            Ok(_) => {
                summary.imported += 1;
                imported_since_checkpoint += 1;
                if imported_since_checkpoint >= SYNC_WAL_CHECKPOINT_EVERY_IMPORTED {
                    state
                        .db
                        .flush_wal_to_disk()
                        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
                    imported_since_checkpoint = 0;
                }
            }
            Err(_) => summary.failed += 1,
        }
    }

    if imported_since_checkpoint > 0 {
        state
            .db
            .flush_wal_to_disk()
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    }

    tracing::info!(
        scanned = summary.scanned,
        imported = summary.imported,
        duplicates = summary.duplicates,
        blacklisted = summary.blacklisted,
        skipped = summary.skipped,
        failed = summary.failed,
        "sync-fit-files completed"
    );

    Ok(Json(serde_json::json!(summary)))
}

async fn list_sync_files(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, StatusCode> {
    ensure_session(&state, &headers)?;
    let started = std::time::Instant::now();
    let imported_names: std::collections::HashSet<String> = state
        .db
        .activity_file_names()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .into_iter()
        .collect();
    let (mut scanned, mut skipped_by_name) = (0_usize, 0_usize);
    let mut files = Vec::new();
    let mut dir = tokio::fs::read_dir(&state.storage.fit_files_dir)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    while let Some(entry) = dir
        .next_entry()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    {
        let path = entry.path();
        if is_supported_activity_file(&path) {
            scanned += 1;
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
            if already_imported_by_name(name, &imported_names) {
                skipped_by_name += 1;
                continue;
            }
            let bytes = match tokio::fs::read(&path).await {
                Ok(b) => b,
                Err(_) => continue,
            };
            if bytes.is_empty() {
                continue;
            }
            let hash = sha256_hex(&bytes);

            if let Ok(true) = state.db.is_hash_blacklisted(&hash) {
                continue;
            }
            if let Ok(true) = state.db.is_file_imported(&hash) {
                continue;
            }
            files.push(path.to_string_lossy().to_string());
        }
    }

    files.sort();
    tracing::info!(
        scanned,
        skipped_by_name,
        to_import = files.len(),
        elapsed_ms = started.elapsed().as_millis() as u64,
        "listed sync files"
    );
    Ok(Json(serde_json::json!(files)))
}

/// Garmin downloads are named after the Garmin activity ID (`garmin_<id>.fit`), so one whose name
/// is already in the database is that same activity and needs no reading or hashing. Other names,
/// such as manual uploads, can repeat with different contents, so they are still hashed.
fn already_imported_by_name(name: &str, imported: &std::collections::HashSet<String>) -> bool {
    name.to_ascii_lowercase().starts_with("garmin_") && imported.contains(name)
}

#[derive(Deserialize)]
struct SyncFilePayload {
    path: String,
}

async fn process_sync_file(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(payload): Json<SyncFilePayload>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    ensure_session(&state, &headers)?;
    let path = std::path::Path::new(&payload.path);
    if !is_supported_activity_file(path) {
        return Ok(Json(serde_json::json!({ "status": "ignored", "file": payload.path })));
    }

    let file_name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("activity")
        .to_string();

    let bytes = tokio::fs::read(path)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let hash = sha256_hex(&bytes);

    match state.db.is_hash_blacklisted(&hash) {
        Ok(true) => {
            tracing::info!(file = %file_name, "sync file skipped: blacklisted");
            return Ok(Json(serde_json::json!({ "status": "blacklisted", "file": file_name })));
        }
        Ok(false) => {}
        Err(_) => return Err(StatusCode::INTERNAL_SERVER_ERROR),
    }

    match state.db.is_file_imported(&hash) {
        Ok(true) => {
            tracing::info!(file = %file_name, "sync file skipped: duplicate");
            return Ok(Json(serde_json::json!({ "status": "duplicate", "file": file_name })));
        }
        Ok(false) => {}
        Err(_) => return Err(StatusCode::INTERNAL_SERVER_ERROR),
    }

    let parsed = match parse_activity_bytes(&file_name, &bytes) {
        Ok(v) => v,
        Err(e) => {
            if is_non_activity_fit_error(&e) {
                state
                    .db
                    .add_blacklisted_hash(&hash)
                    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
                if is_fit_file(path) {
                    move_sync_file_to_incompatible(&state, path, &hash)
                        .await
                        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
                }
                tracing::info!(file = %file_name, "sync file skipped: non-activity FIT file");
                return Ok(Json(serde_json::json!({ "status": "skipped", "file": file_name })));
            }
            if is_fit_file(path) {
                move_sync_file_to_incompatible(&state, path, &hash)
                    .await
                    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
                tracing::info!(file = %file_name, "sync file skipped: incompatible FIT file moved to incompatible");
                return Ok(Json(serde_json::json!({ "status": "skipped", "file": file_name })));
            }
            return Err(StatusCode::BAD_REQUEST);
        }
    };

    match state
        .db
        .activity_exists_with_exact_times(&parsed.start_ts_utc, &parsed.end_ts_utc)
    {
        Ok(true) => {
            tracing::info!(file = %file_name, start_ts = %parsed.start_ts_utc, end_ts = %parsed.end_ts_utc, "sync file skipped: duplicate start/end timestamps");
            return Ok(Json(serde_json::json!({ "status": "duplicate", "file": file_name })));
        }
        Ok(false) => {}
        Err(_) => return Err(StatusCode::INTERNAL_SERVER_ERROR),
    }

    state
        .db
        .insert_activity(parsed)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    tracing::info!(file = %file_name, "sync file imported");

    Ok(Json(serde_json::json!({ "status": "imported", "file": file_name })))
}

type GarminApiError = (StatusCode, Json<serde_json::Value>);

fn garmin_session(state: &AppState, headers: &HeaderMap) -> Result<(), GarminApiError> {
    ensure_session(state, headers).map_err(|status| {
        let message = if status == StatusCode::UNAUTHORIZED {
            "Sign in to FIT Dashboard again to use Garmin sync"
        } else {
            "Could not verify the FIT Dashboard session"
        };
        (status, Json(serde_json::json!({ "error": message })))
    })
}

fn garmin_error(error: anyhow::Error) -> GarminApiError {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(serde_json::json!({ "error": format!("{error:#}") })),
    )
}

async fn garmin_status(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<Json<GarminStatus>, GarminApiError> {
    garmin_session(&state, &headers)?;
    let status = state.garmin.status(FsPath::new(&state.storage.data_dir)).map_err(garmin_error)?;
    Ok(Json(status))
}

#[derive(Deserialize)]
struct GarminKeyPayload {
    #[serde(deserialize_with = "Deserialize::deserialize")]
    api_key: Option<String>,
}

async fn set_garmin_key(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(payload): Json<GarminKeyPayload>,
) -> Result<StatusCode, GarminApiError> {
    garmin_session(&state, &headers)?;
    state.garmin
        .set_key(FsPath::new(&state.storage.data_dir), payload.api_key.as_deref())
        .map_err(garmin_error)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn start_garmin_sync(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<Json<GarminSyncProgress>, GarminApiError> {
    garmin_session(&state, &headers)?;
    Ok(Json(GarminSync::start((*state).clone()).map_err(garmin_error)?))
}

async fn get_storage_info(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, StatusCode> {
    ensure_session(&state, &headers)?;
    tracing::debug!("get_storage_info completed");
    Ok(Json(serde_json::json!({
        "data_dir": state.storage.data_dir.clone(),
        "db_path": state.storage.db_path.clone(),
        "fit_files_dir": state.storage.fit_files_dir.clone()
    })))
}

async fn clear_blacklisted_hashes(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, StatusCode> {
    ensure_session(&state, &headers)?;
    let removed = state
        .db
        .clear_blacklisted_hashes()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    tracing::info!(removed, "clear_blacklisted_hashes completed");
    Ok(Json(serde_json::json!({ "removed": removed })))
}

async fn get_blacklisted_hash_count(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, StatusCode> {
    ensure_session(&state, &headers)?;
    let count = state
        .db
        .blacklisted_hash_count()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!({ "count": count })))
}

fn extract_session(state: &AppState, headers: &HeaderMap) -> Result<String, StatusCode> {
    let token = headers
        .get("X-Session")
        .and_then(|v| v.to_str().ok())
        .ok_or(StatusCode::UNAUTHORIZED)?
        .to_string();

    if !state
        .db
        .session_valid(&token)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    {
        tracing::warn!("session validation failed");
        return Err(StatusCode::UNAUTHORIZED);
    }

    Ok(token)
}

fn ensure_session(state: &AppState, headers: &HeaderMap) -> Result<(), StatusCode> {
    extract_session(state, headers).map(|_| ())
}

// ============================================================================
// SUPPORTER BADGE
// ============================================================================

#[derive(Deserialize)]
struct VerifySupporterPayload {
    code: String,
}

async fn verify_supporter_code(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<VerifySupporterPayload>,
) -> Result<Json<bool>, StatusCode> {
    use sha2::{Digest, Sha256};

    let trimmed = payload.code.trim().to_string();
    if trimmed.is_empty() {
        tracing::warn!("verify_supporter_code rejected: empty code");
        return Ok(Json(false));
    }

    let mut hasher = Sha256::new();
    hasher.update(trimmed.as_bytes());
    let hash_bytes = hasher.finalize();
    let hash_hex: String = hash_bytes.iter().map(|b| format!("{:02x}", b)).collect();

    if hash_hex != SUPPORTER_HASH {
        tracing::warn!("verify_supporter_code rejected: invalid code");
        return Ok(Json(false));
    }

    state
        .db
        .set_setting("supporter_badge_active", "true")
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    state
        .db
        .set_setting("donation_dismissed", "true")
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    tracing::info!("verify_supporter_code accepted and supporter status enabled");

    Ok(Json(true))
}

async fn get_supporter_status(
    State(state): State<Arc<AppState>>,
) -> Json<bool> {
    let active = state
        .db
        .get_setting("supporter_badge_active")
        .ok()
        .flatten()
        .as_deref()
        == Some("true");
    tracing::debug!(active, "get_supporter_status completed");
    Json(active)
}

async fn get_donation_dismissed(
    State(state): State<Arc<AppState>>,
) -> Json<bool> {
    let dismissed = state
        .db
        .get_setting("donation_dismissed")
        .ok()
        .flatten()
        .as_deref()
        == Some("true");
    tracing::debug!(dismissed, "get_donation_dismissed completed");
    Json(dismissed)
}

#[derive(Deserialize)]
struct DonationDismissedPayload {
    dismissed: bool,
}

#[derive(Deserialize)]
struct SupporterStatusPayload {
    active: bool,
}

async fn set_supporter_status(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<SupporterStatusPayload>,
) -> Result<Json<bool>, StatusCode> {
    state
        .db
        .set_setting(
            "supporter_badge_active",
            if payload.active { "true" } else { "false" },
        )
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    tracing::info!(active = payload.active, "set_supporter_status completed");
    Ok(Json(payload.active))
}

async fn set_donation_dismissed(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<DonationDismissedPayload>,
) -> Result<Json<bool>, StatusCode> {
    state
        .db
        .set_setting(
            "donation_dismissed",
            if payload.dismissed { "true" } else { "false" },
        )
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    tracing::info!(dismissed = payload.dismissed, "set_donation_dismissed completed");
    Ok(Json(payload.dismissed))
}

fn get_unlock_block_until(state: &AppState) -> Result<Option<chrono::DateTime<chrono::Utc>>, StatusCode> {
    let raw = state
        .db
        .get_setting(UNLOCK_BLOCK_UNTIL_KEY)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let Some(raw) = raw else {
        return Ok(None);
    };
    let parsed = chrono::DateTime::parse_from_rfc3339(&raw)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .with_timezone(&chrono::Utc);
    Ok(Some(parsed))
}

fn register_unlock_failure(state: &AppState) -> Result<bool, StatusCode> {
    let prev = state
        .db
        .get_setting(UNLOCK_FAILED_COUNT_KEY)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(0);

    let next = prev + 1;
    state
        .db
        .set_setting(UNLOCK_FAILED_COUNT_KEY, &next.to_string())
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    if next % 5 == 0 {
        let block_until = chrono::Utc::now() + chrono::Duration::seconds(30);
        state
            .db
            .set_setting(UNLOCK_BLOCK_UNTIL_KEY, &block_until.to_rfc3339())
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        return Ok(true);
    }

    Ok(false)
}

fn clear_unlock_throttle(state: &AppState) -> Result<(), StatusCode> {
    state
        .db
        .delete_setting(UNLOCK_FAILED_COUNT_KEY)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    state
        .db
        .delete_setting(UNLOCK_BLOCK_UNTIL_KEY)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(())
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

fn is_supported_activity_file(path: &FsPath) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| {
            e.eq_ignore_ascii_case("fit")
                || e.eq_ignore_ascii_case("tcx")
                || e.eq_ignore_ascii_case("gpx")
        })
        .unwrap_or(false)
}

fn is_fit_file(path: &FsPath) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("fit"))
        .unwrap_or(false)
}

async fn move_sync_file_to_incompatible(
    state: &AppState,
    source_path: &FsPath,
    file_hash: &str,
) -> Result<(), anyhow::Error> {
    let fit_dir = FsPath::new(&state.storage.fit_files_dir);
    let incompatible_dir = fit_dir.join("incompatible");
    tokio::fs::create_dir_all(&incompatible_dir).await?;

    let file_name = source_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("activity.fit");

    let mut target = incompatible_dir.join(file_name);
    if let Ok(existing) = tokio::fs::read(&target).await {
        let existing_hash = sha256_hex(&existing);
        if existing_hash == file_hash {
            tokio::fs::remove_file(source_path).await?;
            return Ok(());
        }

        let stem = target
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("activity");
        let ext = target
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("fit");
        let suffix = &file_hash[..8.min(file_hash.len())];
        target = incompatible_dir.join(format!("{stem}_{suffix}.{ext}"));

        if let Ok(existing_renamed) = tokio::fs::read(&target).await {
            let existing_hash = sha256_hex(&existing_renamed);
            if existing_hash == file_hash {
                tokio::fs::remove_file(source_path).await?;
                return Ok(());
            }
        }
    }

    if tokio::fs::rename(source_path, &target).await.is_err() {
        tokio::fs::copy(source_path, &target).await?;
        tokio::fs::remove_file(source_path).await?;
    }

    tracing::info!(source = %source_path.display(), destination = %target.display(), "moved incompatible sync file");
    Ok(())
}

async fn persist_fit_file(
    state: &AppState,
    original_name: &str,
    bytes: &[u8],
    file_hash: &str,
) -> Result<(), anyhow::Error> {
    let fit_dir = FsPath::new(&state.storage.fit_files_dir);
    tokio::fs::create_dir_all(fit_dir).await?;

    let sanitized = FsPath::new(original_name)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("activity.fit");

    let mut target = fit_dir.join(sanitized);
    if let Ok(existing) = tokio::fs::read(&target).await {
        let existing_hash = sha256_hex(&existing);
        if existing_hash == file_hash {
            return Ok(());
        }

        let stem = target
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("activity");
        let ext = target
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("fit");
        let suffix = &file_hash[..8.min(file_hash.len())];
        target = fit_dir.join(format!("{stem}_{suffix}.{ext}"));

        if let Ok(existing_renamed) = tokio::fs::read(&target).await {
            let existing_hash = sha256_hex(&existing_renamed);
            if existing_hash == file_hash {
                return Ok(());
            }
        }
    }

    tokio::fs::write(target, bytes).await?;
    Ok(())
}

// ============================================================================
// ASK PANEL
// ============================================================================

type JsonError = (StatusCode, Json<serde_json::Value>);

fn json_error(status: u16, message: impl Into<String>) -> JsonError {
    (
        StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
        Json(serde_json::json!({ "error": message.into() })),
    )
}

fn ask_session(state: &AppState, headers: &HeaderMap) -> Result<(), JsonError> {
    ensure_session(state, headers).map_err(|s| json_error(s.as_u16(), "Sign in to FIT Dashboard again."))
}

#[derive(Deserialize)]
struct AskPayload {
    question: String,
    #[serde(default)]
    history: Vec<Turn>,
}

async fn ask_question(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(payload): Json<AskPayload>,
) -> Result<Json<ask::AskAnswer>, JsonError> {
    ask_session(&state, &headers)?;
    let cfg = AskConfig::from_env_or_store(FsPath::new(&state.storage.data_dir), &state.db)
        .ok_or_else(|| json_error(409, "Add an Anthropic API key in Settings → AI assistant to ask your own questions."))?;
    let started = std::time::Instant::now();
    let result = ask::ask(&state.db, &cfg, &payload.question, &payload.history).await;
    tracing::info!(ok = result.is_ok(), ms = started.elapsed().as_millis() as u64, "ask completed");
    result.map(Json).map_err(|e| json_error(e.status, e.message))
}

#[derive(Deserialize)]
struct ToolPayload {
    name: String,
    #[serde(default)]
    input: serde_json::Value,
}

/// Runs a query tool directly, without the AI: used by the suggested-question chips.
async fn ask_tool(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(payload): Json<ToolPayload>,
) -> Result<Json<ask_tools::ToolOutput>, JsonError> {
    ask_session(&state, &headers)?;
    let input = if payload.input.is_null() { serde_json::json!({}) } else { payload.input };
    ask_tools::run_tool(&state.db, &payload.name, &input)
        .map(Json)
        .map_err(|e| json_error(400, format!("{e:#}")))
}

async fn ai_status(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Result<Json<serde_json::Value>, JsonError> {
    ask_session(&state, &headers)?;
    let model = state.db.get_setting(ask::MODEL_SETTING).ok().flatten().unwrap_or_else(|| ask::DEFAULT_MODEL.to_string());
    Ok(Json(serde_json::json!({
        "key_source": AskConfig::key_source(FsPath::new(&state.storage.data_dir)),
        "model": model,
    })))
}

#[derive(Deserialize)]
struct AiKeyPayload {
    /// A key to save, or null to remove the saved key.
    api_key: Option<String>,
}

async fn set_ai_key(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(payload): Json<AiKeyPayload>,
) -> Result<StatusCode, JsonError> {
    ask_session(&state, &headers)?;
    let dir = FsPath::new(&state.storage.data_dir);
    match payload.api_key.as_deref().map(str::trim) {
        Some(key) if !key.is_empty() => {
            if key.len() > 512 || !key.bytes().all(|b| b.is_ascii_graphic()) {
                return Err(json_error(400, "That does not look like an API key."));
            }
            garmin_key::ANTHROPIC.save(dir, key).map_err(|e| json_error(500, format!("{e:#}")))?
        }
        _ => garmin_key::ANTHROPIC.remove(dir).map_err(|e| json_error(500, format!("{e:#}")))?,
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn recompute_stats(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Result<Json<serde_json::Value>, JsonError> {
    ask_session(&state, &headers)?;
    let db = state.db.clone();
    let started = std::time::Instant::now();
    let processed = tokio::task::spawn_blocking(move || db.backfill_activity_stats(true))
        .await
        .map_err(|_| json_error(500, "Recompute stopped unexpectedly."))?
        .map_err(|e| json_error(500, format!("{e:#}")))?;
    Ok(Json(serde_json::json!({ "processed": processed, "ms": started.elapsed().as_millis() as u64 })))
}

// ============================================================================
// WEIGHT
// ============================================================================

async fn weight_status(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Result<Json<weight::WeightStatus>, JsonError> {
    ask_session(&state, &headers)?;
    weight::status(&state).map(Json).map_err(|e| json_error(500, format!("{e:#}")))
}

#[derive(Deserialize)]
struct WeightSourcePayload {
    /// An iCloud Drive folder link or a folder path, or null to remove the saved one.
    source: Option<String>,
}

async fn set_weight_source(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(payload): Json<WeightSourcePayload>,
) -> Result<StatusCode, JsonError> {
    ask_session(&state, &headers)?;
    weight::set_source(&state, payload.source.as_deref()).await.map_err(|e| json_error(400, format!("{e:#}")))?;
    Ok(StatusCode::NO_CONTENT)
}

async fn start_weight_sync(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Result<StatusCode, JsonError> {
    ask_session(&state, &headers)?;
    weight::start_sync((*state).clone()).map_err(|e| json_error(400, format!("{e:#}")))?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct WeightReviewPayload {
    key: String,
    /// The checked values, or null to skip the report.
    reading: Option<weight::Reading>,
}

async fn resolve_weight_review(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(payload): Json<WeightReviewPayload>,
) -> Result<StatusCode, JsonError> {
    ask_session(&state, &headers)?;
    weight::resolve_review(&state, &payload.key, payload.reading.as_ref()).map_err(|e| json_error(400, format!("{e:#}")))?;
    Ok(StatusCode::NO_CONTENT)
}

// ============================================================================
// SQUATS, PULL-UPS AND STRENGTH
// ============================================================================

async fn squat_status(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Result<Json<squats::SquatStatus>, JsonError> {
    ask_session(&state, &headers)?;
    squats::status(&state).map(Json).map_err(|e| json_error(500, format!("{e:#}")))
}

#[derive(Deserialize)]
struct SessionsSourcePayload {
    /// The folder that holds the sessions file, or null to remove the saved one.
    source: Option<String>,
}

async fn set_squat_source(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(payload): Json<SessionsSourcePayload>,
) -> Result<StatusCode, JsonError> {
    ask_session(&state, &headers)?;
    squats::set_source(&state, payload.source.as_deref()).map_err(|e| json_error(400, format!("{e:#}")))?;
    Ok(StatusCode::NO_CONTENT)
}

async fn pull_up_status(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Result<Json<pull_ups::PullUpStatus>, JsonError> {
    ask_session(&state, &headers)?;
    pull_ups::status(&state).map(Json).map_err(|e| json_error(500, format!("{e:#}")))
}

async fn set_pull_up_source(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(payload): Json<SessionsSourcePayload>,
) -> Result<StatusCode, JsonError> {
    ask_session(&state, &headers)?;
    pull_ups::set_source(&state, payload.source.as_deref()).map_err(|e| json_error(400, format!("{e:#}")))?;
    Ok(StatusCode::NO_CONTENT)
}

async fn strength_status(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Result<Json<strength::StrengthStatus>, JsonError> {
    ask_session(&state, &headers)?;
    strength::status(&state).map(Json).map_err(|e| json_error(500, format!("{e:#}")))
}

async fn set_strength_source(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(payload): Json<SessionsSourcePayload>,
) -> Result<StatusCode, JsonError> {
    ask_session(&state, &headers)?;
    strength::set_source(&state, payload.source.as_deref()).map_err(|e| json_error(400, format!("{e:#}")))?;
    Ok(StatusCode::NO_CONTENT)
}

// ============================================================================
// PERSONAL RECORDS
// ============================================================================

#[derive(Deserialize)]
struct RecordsSportQuery {
    sport: Option<String>,
    /// Optional inclusive date range, `YYYY-MM-DD`.
    from: Option<String>,
    to: Option<String>,
}

impl RecordsSportQuery {
    fn sport(&self) -> String {
        self.sport.clone().unwrap_or_else(|| "running".to_string())
    }

    fn range(&self) -> Result<records::DateRange, StatusCode> {
        records::DateRange::parse(self.from.as_deref(), self.to.as_deref()).map_err(|e| {
            tracing::warn!(error = %e, "invalid records date range");
            StatusCode::BAD_REQUEST
        })
    }
}

async fn personal_records(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(q): Query<RecordsSportQuery>,
) -> Result<Json<records::PersonalRecords>, StatusCode> {
    ensure_session(&state, &headers)?;
    let range = q.range()?;
    records::personal_records(&state.db, &q.sport(), range).map(Json).map_err(|e| {
        tracing::warn!(error = %e, "personal records failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })
}

async fn activity_efforts(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Result<Json<Vec<records::RankedEffort>>, StatusCode> {
    ensure_session(&state, &headers)?;
    records::activity_efforts(&state.db, id).map(Json).map_err(|e| {
        tracing::warn!(error = %e, activity_id = id, "activity efforts failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })
}

async fn distance_ranking(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(key): Path<String>,
    Query(q): Query<RecordsSportQuery>,
) -> Result<Json<Vec<records::RankingRow>>, StatusCode> {
    ensure_session(&state, &headers)?;
    let range = q.range()?;
    records::distance_ranking(&state.db, &key, &q.sport(), range).map(Json).map_err(|e| {
        tracing::warn!(error = %e, key = %key, "distance ranking failed");
        StatusCode::BAD_REQUEST
    })
}

#[cfg(test)]
mod onboard_tests {
    use super::*;
    use crate::{database::Database, state::StorageInfo};

    #[tokio::test]
    async fn the_account_needs_the_setup_code_and_is_created_once() -> anyhow::Result<()> {
        let storage = StorageInfo { data_dir: String::new(), db_path: String::new(), fit_files_dir: String::new() };
        let state = Arc::new(AppState::new(Database::new(":memory:")?, storage));
        let attempt = |code: &str| {
            let payload = Credentials { username: "me".into(), password: "long password".into(), setup_code: code.into() };
            onboard(State(state.clone()), Json(payload))
        };
        for wrong in ["", "wrong"] {
            assert_eq!(attempt(wrong).await.err(), Some(StatusCode::FORBIDDEN));
        }
        assert!(!state.db.has_user()?);
        let code = state.setup_code.to_string();
        assert!(attempt(&code).await.is_ok());
        assert_eq!(attempt(&code).await.err(), Some(StatusCode::CONFLICT));
        Ok(())
    }
}

#[cfg(test)]
mod sync_list_tests {
    use super::already_imported_by_name;
    use std::collections::HashSet;

    #[test]
    fn garmin_files_already_in_the_database_are_skipped_by_name() {
        let imported: HashSet<String> =
            ["garmin_101.fit", "Morning_Run.fit"].iter().map(|s| s.to_string()).collect();
        assert!(already_imported_by_name("garmin_101.fit", &imported));
        assert!(!already_imported_by_name("garmin_102.fit", &imported), "new download");
        assert!(
            !already_imported_by_name("Morning_Run.fit", &imported),
            "non-Garmin names can repeat, so they are hashed"
        );
    }
}
