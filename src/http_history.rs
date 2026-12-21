//! Folder history over HTTP (`folder_history.rs`): turning it on or off for a folder, its
//! snapshots, what changed in each, the folder as it was, a file as it was, and putting things
//! back (as a copy beside them, or in their place).

use std::sync::Arc;

use super::*;
use crate::folder_history::{self, Setting, Snapshot, Store};

fn failed(err: String) -> ApiError {
    ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err)
}

fn refused(err: String) -> ApiError {
    ApiError::new(StatusCode::BAD_REQUEST, err)
}

/// A folder of the library (not its top, nor the Trash) that is there now.
fn folder(state: &AppState, path: &str) -> Result<String, ApiError> {
    let found = files::resolve(&state.root, path)?;
    if found.rel.is_empty() || files::is_under_trash(&found.rel) || found.rel == files::TRASH_DIR {
        return Err(refused("Choose a folder inside the library, outside the Trash".into()));
    }
    if !found.full.is_dir() {
        return Err(FileError::NotADirectory.into());
    }
    Ok(found.rel)
}

fn setting_of(state: &AppState, path: &str) -> Result<Setting, ApiError> {
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    folder_history::get(&conn, path).ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "This folder does not keep its history"))
}

fn store(state: &AppState) -> Result<Store, ApiError> {
    Store::open(&state.data_dir()).map_err(failed)
}

fn snapshot_of(store: &Store, setting: &Setting, id: &str) -> Result<(Snapshot, Option<Snapshot>), ApiError> {
    let snapshots = store.snapshots(&setting.id).map_err(failed)?;
    let at = snapshots.iter().position(|snapshot| snapshot.id == id || snapshot.short_id == id).ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "That snapshot is not kept any more"))?;
    // The newest come first: the one before is the next in the list.
    Ok((snapshots[at].clone(), snapshots.get(at + 1).cloned()))
}

#[derive(Deserialize)]
pub(super) struct HistoryQuery {
    path: Option<String>,
    id: Option<String>,
    /// A path inside the history folder ("" for the folder itself).
    inside: Option<String>,
    download: Option<String>,
}

/// A folder's history: whether it keeps one (or is inside a folder that does), how, and its
/// snapshots, the newest first.
pub(super) async fn history(State(state): State<Arc<AppState>>, headers: HeaderMap, Query(query): Query<HistoryQuery>) -> Result<impl IntoResponse, ApiError> {
    require_user(&state, &headers)?;
    let rel = files::resolve(&state.root, query.path.as_deref().unwrap_or(""))?.rel;
    let worker = state.clone();
    let answer = tokio::task::spawn_blocking(move || -> Result<serde_json::Value, ApiError> {
        let (own, holding) = {
            let conn = worker.db.lock().unwrap_or_else(|err| err.into_inner());
            (folder_history::get(&conn, &rel), folder_history::holding(&conn, &rel).map(|setting| setting.path))
        };
        let Some(setting) = own else {
            // Whether restic is there to keep one, said before it is turned on.
            let ready = Store::open(&worker.data_dir()).err();
            return Ok(json!({ "on": false, "holding": holding, "problem": ready, "canChange": !worker.readonly }));
        };
        let store = Store::open(&worker.data_dir());
        let (snapshots, problem) = match &store {
            Ok(store) => match store.snapshots(&setting.id) {
                Ok(snapshots) => (snapshots, None),
                Err(err) => (Vec::new(), Some(err)),
            },
            Err(err) => (Vec::new(), Some(err.clone())),
        };
        let size = store.as_ref().map(Store::size).unwrap_or(0);
        Ok(json!({
            "on": true,
            "setting": setting,
            "snapshots": snapshots,
            "working": worker.history.working().as_deref() == Some(setting.path.as_str()),
            "waiting": worker.history.pending(&setting.path),
            "quietSeconds": folder_history::QUIET_SECS,
            "storeSize": size,
            "problem": problem.or_else(|| (!setting.last_error.is_empty()).then(|| setting.last_error.clone())),
            "canChange": !worker.readonly,
        }))
    })
    .await
    .map_err(|_| failed("Could not read the history".into()))??;
    Ok(Json(answer))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct HistoryBody {
    path: String,
    on: bool,
    #[serde(default)]
    every: Option<String>,
    #[serde(default)]
    months: Option<i64>,
    #[serde(default)]
    excludes: Option<Vec<String>>,
}

/// Turns a folder's history on (taking its first snapshot), changes how it is kept, or turns
/// it off, which deletes its snapshots (nothing could reach them any more).
pub(super) async fn set_history(State(state): State<Arc<AppState>>, headers: HeaderMap, Json(body): Json<HistoryBody>) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_write(&state)?;
    let worker = state.clone();
    let answer = tokio::task::spawn_blocking(move || -> Result<serde_json::Value, ApiError> {
        if body.on {
            let rel = folder(&worker, &body.path)?;
            // restic must be there before anything is promised.
            Store::open(&worker.data_dir()).map_err(refused)?;
            let conn = worker.db.lock().unwrap_or_else(|err| err.into_inner());
            let existing = folder_history::get(&conn, &rel);
            let every = body.every.clone().or_else(|| existing.as_ref().map(|s| s.every.clone())).unwrap_or_else(|| "changes".into());
            let months = body.months.or_else(|| existing.as_ref().map(|s| s.months)).unwrap_or(12);
            let excludes = body.excludes.clone().or_else(|| existing.as_ref().map(|s| s.excludes.clone())).unwrap_or_default();
            let setting = folder_history::set(&conn, &rel, &every, months, &excludes, &user.username).map_err(refused)?;
            worker.history.reload(&conn);
            drop(conn);
            if existing.is_none() {
                worker.history.ask(&rel);
                record(&worker, &user, "history-on", &rel);
            } else {
                record(&worker, &user, "history-change", &rel);
            }
            return Ok(json!({ "ok": true, "setting": setting }));
        }
        let rel = files::resolve(&worker.root, &body.path)?.rel;
        let removed = {
            let conn = worker.db.lock().unwrap_or_else(|err| err.into_inner());
            let removed = folder_history::remove(&conn, &rel).map_err(failed)?;
            worker.history.reload(&conn);
            removed
        };
        let Some(removed) = removed else { return Ok(json!({ "ok": true })) };
        // Its snapshots go, and their room comes back now.
        if let Ok(store) = Store::open(&worker.data_dir()) {
            let _writing = worker.history.writing.lock().unwrap_or_else(|err| err.into_inner());
            store.forget_all(&removed.id).map_err(failed)?;
            let _ = store.prune();
        }
        record(&worker, &user, "history-off", &rel);
        Ok(json!({ "ok": true }))
    })
    .await
    .map_err(|_| failed("Could not change the history".into()))??;
    Ok(Json(answer))
}

#[derive(Deserialize)]
pub(super) struct SnapshotBody {
    path: String,
}

/// Takes a snapshot of a history folder now (if anything changed since the last).
pub(super) async fn snapshot_now(State(state): State<Arc<AppState>>, headers: HeaderMap, Json(body): Json<SnapshotBody>) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    require_user(&state, &headers)?;
    require_write(&state)?;
    let rel = files::resolve(&state.root, &body.path)?.rel;
    setting_of(&state, &rel)?;
    state.history.ask(&rel);
    Ok(Json(json!({ "ok": true })))
}

/// What changed in a snapshot: since the snapshot before it, or since `from`.
pub(super) async fn history_changes(State(state): State<Arc<AppState>>, headers: HeaderMap, Query(query): Query<HistoryQuery>) -> Result<impl IntoResponse, ApiError> {
    require_user(&state, &headers)?;
    let rel = files::resolve(&state.root, query.path.as_deref().unwrap_or(""))?.rel;
    let setting = setting_of(&state, &rel)?;
    let id = query.id.unwrap_or_default();
    let worker = state.clone();
    let changes = tokio::task::spawn_blocking(move || -> Result<serde_json::Value, ApiError> {
        let store = store(&worker)?;
        let (snapshot, before) = snapshot_of(&store, &setting, &id)?;
        let Some(before) = before else {
            return Ok(json!({ "first": true, "changes": [] }));
        };
        let changes = store.changes(&before, &snapshot).map_err(failed)?;
        Ok(json!({ "first": false, "from": before.id, "changes": changes }))
    })
    .await
    .map_err(|_| failed("Could not compare the snapshots".into()))??;
    Ok(Json(changes))
}

/// The items of a folder in a snapshot.
pub(super) async fn history_list(State(state): State<Arc<AppState>>, headers: HeaderMap, Query(query): Query<HistoryQuery>) -> Result<impl IntoResponse, ApiError> {
    require_user(&state, &headers)?;
    let rel = files::resolve(&state.root, query.path.as_deref().unwrap_or(""))?.rel;
    let setting = setting_of(&state, &rel)?;
    let (id, inside) = (query.id.unwrap_or_default(), query.inside.unwrap_or_default());
    let worker = state.clone();
    let items = tokio::task::spawn_blocking(move || -> Result<serde_json::Value, ApiError> {
        let store = store(&worker)?;
        let (snapshot, _) = snapshot_of(&store, &setting, &id)?;
        let items = store.list(&snapshot, &inside).map_err(failed)?;
        Ok(json!({ "inside": inside, "items": items }))
    })
    .await
    .map_err(|_| failed("Could not read the snapshot".into()))??;
    Ok(Json(items))
}

/// A file as it was in a snapshot, to open or download.
pub(super) async fn history_file(State(state): State<Arc<AppState>>, headers: HeaderMap, Query(query): Query<HistoryQuery>) -> Result<Response, ApiError> {
    require_user(&state, &headers)?;
    let rel = files::resolve(&state.root, query.path.as_deref().unwrap_or(""))?.rel;
    let setting = setting_of(&state, &rel)?;
    let (id, inside) = (query.id.unwrap_or_default(), query.inside.unwrap_or_default());
    let download = query.download.is_some_and(|value| value == "1" || value == "true");
    let name = inside.rsplit('/').next().unwrap_or("file").to_string();
    let worker = state.clone();
    let temp = tokio::task::spawn_blocking(move || -> Result<PathBuf, ApiError> {
        let store = store(&worker)?;
        let (snapshot, _) = snapshot_of(&store, &setting, &id)?;
        let temp = worker.data_dir().join(format!("history-file-{}", rand::random::<u64>()));
        let mut out = std::fs::File::create(&temp).map_err(|err| failed(format!("Could not read the file: {err}")))?;
        let mut reader = store.file(&snapshot, &inside).map_err(failed)?;
        let copied = std::io::copy(&mut reader, &mut out);
        drop(reader);
        if copied.is_err() {
            let _ = std::fs::remove_file(&temp);
            return Err(failed("Could not read the file from the snapshot".into()));
        }
        Ok(temp)
    })
    .await
    .map_err(|_| failed("Could not read the file".into()))??;
    let file = tokio::fs::File::open(&temp).await.map_err(|_| failed("Could not read the file".into()))?;
    let len = file.metadata().await.map(|meta| meta.len()).unwrap_or(0);
    let mime = mime_guess::from_path(&name).first_raw().unwrap_or("application/octet-stream");
    // Opened in the browser only as plain kinds a page cannot run in.
    let safe = mime.starts_with("image/") && mime != "image/svg+xml" || mime == "application/pdf" || mime.starts_with("text/plain") || mime.starts_with("video/") || mime.starts_with("audio/");
    Response::builder()
        .header(header::CONTENT_TYPE, if safe { mime } else { "application/octet-stream" })
        .header(header::CONTENT_LENGTH, len)
        .header(header::CONTENT_DISPOSITION, files::content_disposition(&name, download || !safe))
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .body(Body::from_stream(ReaderStream::new(DeleteOnDrop { inner: file, path: temp })))
        .map_err(|_| failed("Could not send the file".into()))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RestoreBody {
    path: String,
    id: String,
    /// What to put back, inside the history folder ("" for all of it).
    #[serde(default)]
    inside: String,
    /// In its place (what is there now goes to the Trash, after a snapshot of it), rather than
    /// as a copy beside it.
    #[serde(default)]
    replace: bool,
}

/// Puts a file or folder back as it was in a snapshot.
pub(super) async fn history_restore(State(state): State<Arc<AppState>>, headers: HeaderMap, Json(body): Json<RestoreBody>) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_write(&state)?;
    let rel = files::resolve(&state.root, &body.path)?.rel;
    let setting = setting_of(&state, &rel)?;
    let worker = state.clone();
    let made = tokio::task::spawn_blocking(move || -> Result<String, ApiError> {
        let store = store(&worker)?;
        let (snapshot, _) = snapshot_of(&store, &setting, &body.id)?;
        let inside = body.inside.trim_matches('/').to_string();
        // Whether it is a folder, from the snapshot itself.
        let is_dir = if inside.is_empty() {
            true
        } else {
            let (parent, name) = inside.rsplit_once('/').unwrap_or(("", inside.as_str()));
            store.list(&snapshot, parent).map_err(failed)?.into_iter().find(|item| item.name == name).ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "That item is not in the snapshot"))?.dir
        };
        let original = if inside.is_empty() { setting.path.clone() } else { format!("{}/{inside}", setting.path) };
        let name = original.rsplit('/').next().unwrap_or(&original).to_string();
        let parent = original.rsplit_once('/').map(|(parent, _)| parent.to_string()).unwrap_or_default();
        // Restored next to the library's folders, so the last step is a rename on the same disk.
        let temp = worker.root.join(format!(".ownnas-history-restore-{}", rand::random::<u64>()));
        let fill = |temp: &std::path::Path| -> Result<(), ApiError> {
            if is_dir {
                store.restore(&snapshot, &inside, temp).map_err(failed)
            } else {
                let mut out = std::fs::File::create(temp).map_err(|err| failed(format!("Could not restore: {err}")))?;
                let mut reader = store.file(&snapshot, &inside).map_err(failed)?;
                std::io::copy(&mut reader, &mut out).map(|_| ()).map_err(|_| failed("Could not read the file from the snapshot".into()))
            }
        };
        let target = if body.replace {
            // What is there now is kept first: in a snapshot, and in the Trash.
            {
                let _writing = worker.history.writing.lock().unwrap_or_else(|err| err.into_inner());
                store.snapshot(&worker.root.join(&setting.path), &setting, false).map_err(failed)?;
            }
            fill(&temp).inspect_err(|_| {
                let _ = std::fs::remove_dir_all(&temp);
                let _ = std::fs::remove_file(&temp);
            })?;
            let now = worker.root.join(&original);
            if now.exists() {
                check_deletable(&worker, &original).inspect_err(|_| {
                    let _ = std::fs::remove_dir_all(&temp);
                    let _ = std::fs::remove_file(&temp);
                })?;
                // Its tags, description and other marks stay with the path, which it keeps.
                files::trash_entry(&worker.root, &original).map_err(ApiError::from)?;
            }
            if let Some(dir) = now.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            std::fs::rename(&temp, &now).map_err(|err| failed(format!("Could not put it back: {err}")))?;
            original.clone()
        } else {
            // A copy beside it (or at the top of the history folder when its folder is gone).
            let parent = if worker.root.join(&parent).is_dir() { parent } else { setting.path.clone() };
            let copy = files::unique_path(worker.root.join(&parent).join(folder_history::copy_name(&name, &snapshot.time, !is_dir)));
            fill(&temp).inspect_err(|_| {
                let _ = std::fs::remove_dir_all(&temp);
                let _ = std::fs::remove_file(&temp);
            })?;
            std::fs::rename(&temp, &copy).map_err(|err| failed(format!("Could not restore: {err}")))?;
            let copy_name = copy.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
            if parent.is_empty() { copy_name } else { format!("{parent}/{copy_name}") }
        };
        record(&worker, &user, if body.replace { "history-restore" } else { "history-copy" }, &format!("{target} (from {})", snapshot.time.chars().take(16).collect::<String>()));
        Ok(target)
    })
    .await
    .map_err(|_| failed("Could not restore".into()))??;
    state.file_index.changed();
    invalidate_sizes(&state, &rel);
    Ok(Json(json!({ "ok": true, "path": made })))
}

/// Marks the folders of a listing that keep their history (`history: true`).
pub(super) fn decorate(state: &AppState, entries: &mut serde_json::Value) {
    let Some(entries) = entries.as_array_mut() else { return };
    let paths: Vec<String> = entries.iter().filter(|entry| entry["dir"] == true).filter_map(|entry| entry["path"].as_str().map(String::from)).collect();
    if paths.is_empty() {
        return;
    }
    let kept = {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        folder_history::kept(&conn, &paths)
    };
    for entry in entries {
        if entry["path"].as_str().is_some_and(|path| kept.contains(path)) {
            entry["history"] = json!(true);
        }
    }
}
