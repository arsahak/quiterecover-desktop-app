//! HTTP API used by the desktop app's main process. All JSON is camelCase.
//!
//! GET    /health
//! GET    /drives
//! GET    /locations
//! POST   /scans                          { target, mode }
//! GET    /scans
//! GET    /scans/{id}
//! DELETE /scans/{id}
//! POST   /scans/{id}/pause | /resume | /cancel
//! GET    /scans/{id}/files?offset=&limit=
//! GET    /scans/{id}/files/{fileId}/content
//! GET    /scans/{id}/files/{fileId}/thumbnail    small image for photos, 404 if none
//! POST   /recoveries/check               { scanId, fileIds, destination }
//! POST   /recoveries                     { scanId, fileIds, destination, keepFolders, allowSameDrive }
//! GET    /recoveries/{id}
//! POST   /recoveries/{id}/cancel

use std::path::PathBuf;
use std::sync::{Arc, RwLock};

use axum::extract::{Path, Query, Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::drives::{self, Drive};
use crate::error::{ApiError, ApiResult};
use crate::model::{Category, Found, FoundFile, ScanMode};
use crate::recover::{self, Check, RecoveryJob, RecoveryStatus};
use crate::scan::{ScanJob, ScanStatus, Target};
use crate::thumb;
use crate::util::{PREVIEW_MAX_BYTES, ext_of, preview_mime};

/// Finished scans kept in memory; older ones are dropped.
const MAX_SCANS: usize = 10;

#[derive(Clone)]
pub struct AppState {
    token: Arc<str>,
    scans: Arc<RwLock<Vec<Arc<ScanJob>>>>,
    recoveries: Arc<RwLock<Vec<Arc<RecoveryJob>>>>,
}

impl AppState {
    pub fn new(token: String) -> Self {
        Self {
            token: token.into(),
            scans: Default::default(),
            recoveries: Default::default(),
        }
    }

    fn scan(&self, id: &str) -> ApiResult<Arc<ScanJob>> {
        self.scans
            .read()
            .unwrap()
            .iter()
            .find(|s| s.id == id)
            .cloned()
            .ok_or_else(|| ApiError::not_found("Scan"))
    }
}

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/drives", get(list_drives))
        .route("/locations", get(locations))
        .route("/scans", get(list_scans).post(start_scan))
        .route("/scans/{id}", get(scan_status).delete(delete_scan))
        .route("/scans/{id}/pause", post(pause_scan))
        .route("/scans/{id}/resume", post(resume_scan))
        .route("/scans/{id}/cancel", post(cancel_scan))
        .route("/scans/{id}/files", get(scan_files))
        .route("/scans/{id}/files/{file_id}/content", get(file_content))
        .route("/scans/{id}/files/{file_id}/thumbnail", get(file_thumbnail))
        .route("/recoveries/check", post(check_recovery))
        .route("/recoveries", post(start_recovery))
        .route("/recoveries/{id}", get(recovery_status))
        .route("/recoveries/{id}/cancel", post(cancel_recovery))
        .fallback(|| async { ApiError::not_found("Route") })
        .layer(middleware::from_fn_with_state(state.clone(), auth))
        .with_state(state)
}

/// Only the desktop app may talk to the engine: it must send the secret token it
/// gave the engine at launch. Requests from web pages (which send an Origin header)
/// are refused, so no website can read the user's drives through the engine.
async fn auth(State(state): State<AppState>, req: Request, next: Next) -> Response {
    if req.headers().contains_key(header::ORIGIN) {
        return ApiError::new(
            StatusCode::FORBIDDEN,
            "forbidden",
            "Browser requests are not allowed",
        )
        .into_response();
    }
    let ok = req
        .headers()
        .get("x-engine-token")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|t| constant_time_eq(t.as_bytes(), state.token.as_bytes()));
    if !ok {
        return ApiError::new(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "Missing or wrong engine token",
        )
        .into_response();
    }
    next.run(req).await
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Runs blocking disk work off the async threads.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> ApiResult<T> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(ApiError::internal)
}

async fn health() -> Json<Value> {
    Json(json!({
        "status": "ok",
        "version": env!("CARGO_PKG_VERSION"),
        "platform": std::env::consts::OS,
    }))
}

async fn list_drives() -> ApiResult<Json<Value>> {
    let drives: Vec<Drive> =
        blocking(|| drives::list().into_iter().map(|d| d.drive).collect()).await?;
    Ok(Json(json!({ "drives": drives })))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Location {
    id: &'static str,
    label: &'static str,
    path: Option<String>,
}

fn location_list() -> Vec<Location> {
    let trash = if cfg!(windows) {
        "Recycle Bin"
    } else {
        "Trash"
    };
    let mut v = vec![Location {
        id: "trash",
        label: trash,
        path: None,
    }];
    if let Some(p) = dirs::desktop_dir() {
        v.push(Location {
            id: "desktop",
            label: "Desktop",
            path: Some(p.display().to_string()),
        });
    }
    if let Some(p) = dirs::download_dir() {
        v.push(Location {
            id: "downloads",
            label: "Downloads",
            path: Some(p.display().to_string()),
        });
    }
    if let Some(p) = dirs::document_dir() {
        v.push(Location {
            id: "documents",
            label: "Documents",
            path: Some(p.display().to_string()),
        });
    }
    v
}

async fn locations() -> Json<Value> {
    Json(json!({ "locations": location_list() }))
}

#[derive(Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum TargetReq {
    Drive { drive_id: String },
    Location { location_id: String },
    Folder { path: String },
}

#[derive(Deserialize)]
struct StartScan {
    target: TargetReq,
    mode: ScanMode,
}

async fn start_scan(
    State(state): State<AppState>,
    Json(req): Json<StartScan>,
) -> ApiResult<Json<ScanStatus>> {
    let target = match req.target {
        TargetReq::Drive { drive_id } => {
            let d = blocking(move || drives::find(&drive_id)).await?;
            Target::Drive(d.ok_or_else(|| ApiError::not_found("Drive"))?)
        }
        TargetReq::Location { location_id } => {
            let loc = location_list()
                .into_iter()
                .find(|l| l.id == location_id)
                .ok_or_else(|| ApiError::not_found("Location"))?;
            Target::Location {
                label: loc.label.to_string(),
                folder: loc.path.map(PathBuf::from),
            }
        }
        TargetReq::Folder { path } => {
            let p = PathBuf::from(&path);
            if !p.is_absolute() || !p.is_dir() {
                return Err(ApiError::bad_request("Choose an existing folder"));
            }
            let label = p
                .file_name()
                .map_or(path.clone(), |n| n.to_string_lossy().into_owned());
            Target::Location {
                label,
                folder: Some(p),
            }
        }
    };
    let mode = req.mode;
    let job = blocking(move || ScanJob::start(target, mode)).await?;
    let status = job.status();
    let mut scans = state.scans.write().unwrap();
    scans.push(job);
    while scans.len() > MAX_SCANS {
        match scans.iter().position(|s| s.is_finished()) {
            Some(i) => {
                scans.remove(i);
            }
            None => break,
        }
    }
    Ok(Json(status))
}

async fn list_scans(State(state): State<AppState>) -> Json<Value> {
    let scans: Vec<ScanStatus> = state
        .scans
        .read()
        .unwrap()
        .iter()
        .rev()
        .map(|s| s.status())
        .collect();
    Json(json!({ "scans": scans }))
}

async fn scan_status(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<ScanStatus>> {
    Ok(Json(state.scan(&id)?.status()))
}

async fn delete_scan(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    let job = state.scan(&id)?;
    job.cancel();
    state.scans.write().unwrap().retain(|s| s.id != id);
    Ok(StatusCode::NO_CONTENT)
}

async fn pause_scan(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<ScanStatus>> {
    let job = state.scan(&id)?;
    job.pause();
    Ok(Json(job.status()))
}

async fn resume_scan(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<ScanStatus>> {
    let job = state.scan(&id)?;
    job.resume();
    Ok(Json(job.status()))
}

async fn cancel_scan(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<ScanStatus>> {
    let job = state.scan(&id)?;
    job.cancel();
    Ok(Json(job.status()))
}

#[derive(Deserialize)]
struct Page {
    offset: Option<usize>,
    limit: Option<usize>,
}

#[derive(Serialize)]
struct FilesPage {
    files: Vec<FoundFile>,
    total: usize,
    offset: usize,
}

async fn scan_files(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(page): Query<Page>,
) -> ApiResult<Json<FilesPage>> {
    let job = state.scan(&id)?;
    let offset = page.offset.unwrap_or(0);
    let (files, total) = job.files(offset, page.limit.unwrap_or(5000).min(20_000));
    Ok(Json(FilesPage {
        files,
        total,
        offset,
    }))
}

async fn file_content(
    State(state): State<AppState>,
    Path((id, file_id)): Path<(String, String)>,
) -> ApiResult<Response> {
    let job = state.scan(&id)?;
    let found = job
        .get(&file_id)
        .ok_or_else(|| ApiError::not_found("File"))?;
    let mime = preview_mime(&ext_of(&found.file.name)).unwrap_or("application/octet-stream");
    if found.file.size > PREVIEW_MAX_BYTES {
        return Err(ApiError::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "too_large",
            "This file is too big to preview",
        ));
    }
    let bytes = blocking(move || recover::read_all(&job, &found, PREVIEW_MAX_BYTES))
        .await?
        .map_err(ApiError::internal)?;
    Ok((
        [(header::CONTENT_TYPE, HeaderValue::from_static(mime))],
        bytes,
    )
        .into_response())
}

/// Photos up to this size are sent whole when they have no Exif thumbnail;
/// the app shrinks them.
const THUMB_FULL_MAX: u64 = 12 * 1024 * 1024;
/// How much of a JPEG to read to find its Exif thumbnail (Exif fits in 64 KB).
const EXIF_HEAD: u64 = 128 * 1024;

async fn file_thumbnail(
    State(state): State<AppState>,
    Path((id, file_id)): Path<(String, String)>,
) -> ApiResult<Response> {
    let job = state.scan(&id)?;
    let found = job
        .get(&file_id)
        .ok_or_else(|| ApiError::not_found("File"))?;
    let none = || ApiError::new(StatusCode::NOT_FOUND, "no_thumbnail", "No thumbnail");
    let ext = ext_of(&found.file.name);
    let mime = preview_mime(&ext)
        .filter(|m| m.starts_with("image/") && found.file.category == Category::Photo)
        .ok_or_else(none)?;
    let size = found.file.size;
    let image = blocking(
        move || -> std::io::Result<Option<(Vec<u8>, &'static str)>> {
            if matches!(ext.as_str(), "jpg" | "jpeg") {
                let head = recover::read_all(&job, &found, EXIF_HEAD)?;
                if let Some(t) = thumb::exif_thumbnail(&head) {
                    return Ok(Some((t.to_vec(), "image/jpeg")));
                }
            }
            if size <= THUMB_FULL_MAX {
                return Ok(Some((recover::read_all(&job, &found, size)?, mime)));
            }
            Ok(None)
        },
    )
    .await?
    .map_err(ApiError::internal)?
    .ok_or_else(none)?;
    Ok((
        [
            (header::CONTENT_TYPE, HeaderValue::from_static(image.1)),
            (
                header::CACHE_CONTROL,
                HeaderValue::from_static("max-age=3600"),
            ),
        ],
        image.0,
    )
        .into_response())
}

fn selected(job: &ScanJob, ids: &[String]) -> ApiResult<Vec<Found>> {
    if ids.is_empty() {
        return Err(ApiError::bad_request("Select at least one file"));
    }
    ids.iter()
        .map(|id| job.get(id).ok_or_else(|| ApiError::not_found("File")))
        .collect()
}

fn destination(path: &str) -> ApiResult<PathBuf> {
    let p = PathBuf::from(path);
    if !p.is_absolute() {
        return Err(ApiError::bad_request(
            "Choose a folder to save the files in",
        ));
    }
    Ok(p)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CheckReq {
    scan_id: String,
    file_ids: Vec<String>,
    destination: String,
}

async fn check_recovery(
    State(state): State<AppState>,
    Json(req): Json<CheckReq>,
) -> ApiResult<Json<Check>> {
    let job = state.scan(&req.scan_id)?;
    let files = selected(&job, &req.file_ids)?;
    let dest = destination(&req.destination)?;
    Ok(Json(
        blocking(move || recover::check(&job, &files, &dest)).await?,
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RecoverReq {
    scan_id: String,
    file_ids: Vec<String>,
    destination: String,
    #[serde(default = "yes")]
    keep_folders: bool,
    #[serde(default)]
    allow_same_drive: bool,
}

fn yes() -> bool {
    true
}

async fn start_recovery(
    State(state): State<AppState>,
    Json(req): Json<RecoverReq>,
) -> ApiResult<Json<RecoveryStatus>> {
    let job = state.scan(&req.scan_id)?;
    let files = selected(&job, &req.file_ids)?;
    let dest = destination(&req.destination)?;

    let (j, f, d) = (job.clone(), files.clone(), dest.clone());
    let check = blocking(move || recover::check(&j, &f, &d)).await?;
    if check.same_drive && !req.allow_same_drive {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "same_drive",
            "Saving to the drive you are recovering from can overwrite the files you want back. Choose a folder on another drive.",
        ));
    }
    if check
        .free_bytes
        .is_some_and(|free| free < check.needed_bytes)
    {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "not_enough_space",
            "There is not enough free space in the chosen folder.",
        ));
    }
    let rec = RecoveryJob::start(job, files, dest, req.keep_folders);
    let status = rec.status();
    state.recoveries.write().unwrap().push(rec);
    Ok(Json(status))
}

fn recovery(state: &AppState, id: &str) -> ApiResult<Arc<RecoveryJob>> {
    state
        .recoveries
        .read()
        .unwrap()
        .iter()
        .find(|r| r.id == id)
        .cloned()
        .ok_or_else(|| ApiError::not_found("Recovery"))
}

async fn recovery_status(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<RecoveryStatus>> {
    Ok(Json(recovery(&state, &id)?.status()))
}

async fn cancel_recovery(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<RecoveryStatus>> {
    let r = recovery(&state, &id)?;
    r.cancel();
    Ok(Json(r.status()))
}
