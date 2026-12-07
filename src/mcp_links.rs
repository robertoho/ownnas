//! Links for big files. An agent asks for a link with a tool, then sends or fetches the file
//! itself over plain HTTP, so the file never travels as base64 inside a message: the server
//! streams it to or from the disk and holds no copy of it in memory.
//!
//! An upload link works once; a download link works until it expires, so a broken download can
//! go on where it stopped. Both last `LINK_LIFE`, and both check the key again when used: a key
//! revoked, or no longer given that folder, cannot use a link it was given before.

use crate::agent_keys::{self, AgentKey};
use crate::http::AppState;
use crate::mcp::{allowed, as_text, failed, Args, Stop};
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use futures_util::StreamExt;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};
use tokio::io::AsyncWriteExt;

pub const LINK_LIFE: Duration = Duration::from_secs(15 * 60);

/// A link goes to the address the agent reached this server at. A reverse proxy in front of it
/// may want a header of its own (and keep it from OwnNAS, which so cannot name it), so the agent
/// is reminded to send what it sends to reach MCP.
pub const SAME_HEADERS: &str = "If you connect to this MCP server with extra HTTP headers (for a reverse proxy, say), send the same headers with the link's request too, or the proxy will refuse it.";

tokio::task_local! {
    /// The address the agent reached this server at, for the links it is given.
    pub static ORIGIN: String;
}

enum Kind {
    /// `offer`: kept as an offer for a person to accept (`mcp_offers.rs`), not put in the folder.
    Upload { folder: String, name: String, replace: bool, offer: bool },
    Download { rel: String },
}

struct Ticket {
    key_id: i64,
    kind: Kind,
    until: Instant,
}

/// Kept in memory only: a restart ends every link, which is safe.
static TICKETS: LazyLock<Mutex<HashMap<String, Ticket>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

fn issue(key_id: i64, kind: Kind) -> String {
    let mut bytes = [0u8; 32];
    rand::RngCore::fill_bytes(&mut rand::thread_rng(), &mut bytes);
    let token = hex::encode(bytes);
    let mut tickets = TICKETS.lock().unwrap_or_else(|err| err.into_inner());
    let now = Instant::now();
    tickets.retain(|_, ticket| ticket.until > now);
    tickets.insert(token.clone(), Ticket { key_id, kind, until: now + LINK_LIFE });
    token
}

fn link(path: &str) -> String {
    let origin = ORIGIN.try_with(Clone::clone).unwrap_or_default();
    format!("{origin}{path}")
}

pub fn read_tools() -> Vec<Value> {
    vec![json!({
        "name": "download_link",
        "title": "Get a link to download a file",
        "description": "Gives a link to fetch a file's raw bytes with an HTTP GET, for example: curl -o NAME 'LINK'. It needs no key (only the extra headers you send this MCP server, if any, such as for a reverse proxy) and lasts 15 minutes; ranges are answered, so a broken download can go on. Use it to save a big or binary file to disk instead of reading it into the conversation (only if you can make HTTP requests).",
        "inputSchema": { "type": "object", "required": ["path"], "properties": {
            "path": { "type": "string", "description": "The file." },
        } },
        "annotations": { "readOnlyHint": true, "destructiveHint": false, "idempotentHint": false, "openWorldHint": false },
    })]
}

pub fn write_tool() -> Value {
    json!({
        "name": "upload_link",
        "title": "Get a link to upload a file",
        "description": "For a file of any size on your disk: gives a link to send its raw bytes to with an HTTP PUT, for example: curl -T FILE 'LINK'. It needs no key (only the extra headers you send this MCP server, if any, such as for a reverse proxy), works once and lasts 15 minutes; the answer to the PUT says where it was saved. A name already taken gets a number added, unless replace is true; what a replaced file held is kept in its history. Better than upload_file whenever you can make HTTP requests: nothing is sent as base64. In a folder that is read-only for this key but takes offers, nothing is written there: the file waits as an offer for the user to accept or decline (see pending_changes).",
        "inputSchema": { "type": "object", "required": ["path", "name"], "properties": {
            "path": { "type": "string", "description": "The folder to save it in." },
            "name": { "type": "string", "description": "The file's name, with its extension." },
            "replace": { "type": "boolean", "description": "Replace a file with that name." },
        } },
        "annotations": { "readOnlyHint": false, "destructiveHint": false, "idempotentHint": false, "openWorldHint": false },
    })
}

/// A file name for a shell command, in single quotes.
fn quoted(name: &str) -> String {
    format!("'{}'", name.replace('\'', "'\\''"))
}

fn expires() -> Value {
    json!(LINK_LIFE.as_secs())
}

pub(crate) async fn download_link(state: &Arc<AppState>, key: &AgentKey, path: &str) -> Result<Vec<Value>, Stop> {
    let found = allowed(state, key, path).await?;
    let Ok(meta) = std::fs::metadata(&found.full) else { return failed("That file is not there.") };
    if !meta.is_file() {
        return failed("That is a folder: ask for a link to each file in it.");
    }
    let token = issue(key.id, Kind::Download { rel: found.rel.clone() });
    let url = link(&format!("/mcp/download/{token}"));
    let file = found.full.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_else(|| "file".to_string());
    let example = format!("curl -fo {} '{url}'", quoted(&file));
    Ok(as_text(&json!({ "path": found.rel, "size": meta.len(), "url": url, "method": "GET", "expiresInSeconds": expires(), "example": example, "note": SAME_HEADERS })))
}

/// The checks `upload_file` makes on a name.
pub(crate) fn check_name(key: &AgentKey, name: &str) -> Result<(), Stop> {
    if name.is_empty() || name.starts_with('.') || name.contains('/') || name.contains('\\') {
        return failed("Give the file a name that does not start with a dot.");
    }
    if !key.allows_name(name) {
        return failed("This key can only make files with certain extensions.");
    }
    Ok(())
}

/// Called once `mcp_organise` has checked the key may write there without asking first, or
/// that the folder takes offers (`offer`).
pub(crate) async fn upload_link(state: &Arc<AppState>, key: &AgentKey, args: &Args<'_>, offer: bool) -> Result<Vec<Value>, Stop> {
    let name = args.text("name").trim().to_string();
    check_name(key, &name)?;
    let place = allowed(state, key, &args.path()).await?;
    if !place.full.is_dir() {
        return failed("Upload it into a folder.");
    }
    let replace = args.raw().get("replace").and_then(Value::as_bool).unwrap_or(false);
    let token = issue(key.id, Kind::Upload { folder: place.rel.clone(), name, replace, offer });
    let url = link(&format!("/mcp/upload/{token}"));
    let example = format!("curl -T {} '{url}'", quoted(&args.text("name")));
    let mut answer = json!({ "url": url, "method": "PUT", "expiresInSeconds": expires(), "example": example, "note": SAME_HEADERS });
    if let Some(mb) = key.upload_mb {
        answer["mostMegabytes"] = json!(mb);
    }
    if offer {
        answer["offer"] = json!(true);
        answer["note"] = json!(format!("The folder is read-only for this key: the file sent will wait as an offer for the user to accept or decline in OwnNAS. Use pending_changes to see what became of it. {SAME_HEADERS}"));
    }
    Ok(as_text(&answer))
}

fn refused(status: StatusCode, why: &str) -> Response {
    (status, Json(json!({ "error": why }))).into_response()
}

const GONE: &str = "This link is not valid: it was used already, or it expired. Ask for a new one.";

fn key_of(state: &AppState, key_id: i64) -> Option<AgentKey> {
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    agent_keys::usable(&conn, key_id, chrono::Utc::now().timestamp()).ok().flatten()
}

/// GET /mcp/download/{token}
pub async fn send(State(state): State<Arc<AppState>>, Path(token): Path<String>, headers: HeaderMap) -> Response {
    let rel = {
        let tickets = TICKETS.lock().unwrap_or_else(|err| err.into_inner());
        match tickets.get(&token) {
            Some(Ticket { key_id, kind: Kind::Download { rel }, until }) if *until > Instant::now() => Some((*key_id, rel.clone())),
            _ => None,
        }
    };
    let Some((key_id, rel)) = rel else { return refused(StatusCode::NOT_FOUND, GONE) };
    let Some(key) = key_of(&state, key_id).filter(AgentKey::can_files) else {
        return refused(StatusCode::FORBIDDEN, "This key may no longer read files.");
    };
    let Ok(found) = allowed(&state, &key, &rel).await else {
        return refused(StatusCode::FORBIDDEN, "This key may no longer read that file.");
    };
    let name = found.full.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_else(|| "file".to_string());
    match crate::http::send_file(&headers, &found.full, &name, true).await {
        Ok(response) => response,
        Err(err) => err.into_response(),
    }
}

/// PUT (or POST) /mcp/upload/{token}: the file's raw bytes.
pub async fn receive(State(state): State<Arc<AppState>>, Path(token): Path<String>, body: Body) -> Response {
    let ticket = {
        let mut tickets = TICKETS.lock().unwrap_or_else(|err| err.into_inner());
        match tickets.get(&token) {
            Some(Ticket { kind: Kind::Upload { .. }, until, .. }) if *until > Instant::now() => tickets.remove(&token),
            _ => None,
        }
    };
    let Some(Ticket { key_id, kind: Kind::Upload { folder, name, replace, offer }, .. }) = ticket else {
        return refused(StatusCode::NOT_FOUND, GONE);
    };
    if state.readonly {
        return refused(StatusCode::FORBIDDEN, "This OwnNAS server is read-only.");
    }
    let Some(key) = key_of(&state, key_id).filter(AgentKey::can_write) else {
        return refused(StatusCode::FORBIDDEN, "This key may no longer write files.");
    };
    match store(&state, &key, &folder, &name, replace, offer, body).await {
        Ok(answer) => Json(answer).into_response(),
        Err((status, why)) => refused(status, &why),
    }
}

async fn store(state: &Arc<AppState>, key: &AgentKey, folder: &str, name: &str, replace: bool, offer: bool, body: Body) -> Result<Value, (StatusCode, String)> {
    let stopped = |stop: Stop| match stop {
        Stop::Refused => (StatusCode::FORBIDDEN, "This key may no longer write there.".to_string()),
        Stop::Failed(why) => (StatusCode::BAD_REQUEST, why),
    };
    // The same checks as when the link was made: the key or its folders may have changed since.
    let args_value = json!({ "path": folder, "name": name, "replace": replace });
    let args = Args(&args_value);
    check_name(key, name).map_err(stopped)?;
    let place = if offer {
        crate::mcp_offers::folder_to_offer(state, key, "upload_file", &args).await.ok_or_else(|| stopped(Stop::Refused))?
    } else {
        crate::mcp_organise::may_change_now(state, key, "upload_file", &args).await.map_err(stopped)?;
        allowed(state, key, folder).await.map_err(stopped)?
    };
    if !place.full.is_dir() {
        return Err((StatusCode::BAD_REQUEST, "That folder is not there any more.".to_string()));
    }
    let most = key.upload_mb.map(|mb| u64::from(mb) * 1024 * 1024);
    let temp = if offer { crate::mcp_offers::part_path(state) } else { crate::files::upload_temp(&place.full.join(name)) };
    if offer {
        let _ = tokio::fs::create_dir_all(crate::mcp_offers::dir(state)).await;
    }
    let failed_store = || (StatusCode::INTERNAL_SERVER_ERROR, "Could not save the file.".to_string());
    let written = async {
        let mut out = tokio::fs::File::create(&temp).await.map_err(|_| failed_store())?;
        let mut stream = body.into_data_stream();
        let mut size: u64 = 0;
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|_| (StatusCode::BAD_REQUEST, "The upload was interrupted.".to_string()))?;
            size += chunk.len() as u64;
            if most.is_some_and(|most| size > most) {
                let mb = key.upload_mb.unwrap_or_default();
                return Err((StatusCode::PAYLOAD_TOO_LARGE, format!("That file is too large for this key ({mb} MB at most).")));
            }
            out.write_all(&chunk).await.map_err(|_| failed_store())?;
        }
        out.flush().await.map_err(|_| failed_store())?;
        out.sync_all().await.map_err(|_| failed_store())?;
        Ok(size)
    }
    .await;
    let size = match written {
        Ok(size) => size,
        Err(err) => {
            let _ = tokio::fs::remove_file(&temp).await;
            return Err(err);
        }
    };
    if offer {
        let id = crate::mcp_offers::record(state, key, "upload_link", &place.rel, name, replace, &temp, size, " (by link)").map_err(|why| (StatusCode::INTERNAL_SERVER_ERROR, why))?;
        return Ok(json!({ "status": "pending", "request": id, "offer": true, "size": size }));
    }
    let target = place.full.join(name);
    let rel_of = |file: &str| if place.rel.is_empty() { file.to_string() } else { format!("{}/{file}", place.rel) };
    let (rel, undo, replaced) = if replace && target.is_file() {
        let rel = rel_of(name);
        let version = match crate::mcp_write::keep(state, key, &target, &rel) {
            Ok(version) => version,
            Err(stop) => {
                let _ = tokio::fs::remove_file(&temp).await;
                return Err(stopped(stop));
            }
        };
        if tokio::fs::rename(&temp, &target).await.is_err() {
            let _ = tokio::fs::remove_file(&temp).await;
            return Err(failed_store());
        }
        (rel.clone(), json!({ "kind": "version", "path": rel, "version": version }), true)
    } else {
        let (dir, file_name, temp_path) = (place.full.clone(), name.to_string(), temp.clone());
        let saved = tokio::task::spawn_blocking(move || place_new(&dir, &file_name, &temp_path)).await.ok().and_then(Result::ok);
        let Some(saved) = saved else {
            let _ = tokio::fs::remove_file(&temp).await;
            return Err(failed_store());
        };
        let rel = rel_of(&saved);
        (rel.clone(), json!({ "kind": "created", "path": rel }), false)
    };
    crate::mcp_write::after_write(state, key, "agent-upload", &rel);
    let answer = json!({ "path": rel, "size": size, "replaced": replaced });
    {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        let summary = format!("Upload {name} into {} (by link)", if folder.is_empty() { "/" } else { folder });
        let _ = agent_keys::add_change(&conn, key, "upload_file", &args_value, &summary, "done", Some(&undo), &answer.to_string(), chrono::Utc::now().timestamp());
    }
    Ok(answer)
}

/// Puts a finished temporary file in `dir` under `name`, or "name 2.ext" and so on when that is
/// taken, never over a file. Returns the name it got.
pub(crate) fn place_new(dir: &std::path::Path, name: &str, temp: &std::path::Path) -> Result<String, ()> {
    let (stem, extension) = name.rsplit_once('.').map_or((name.to_string(), String::new()), |(stem, ext)| (stem.to_string(), format!(".{ext}")));
    let mut candidate = dir.join(name);
    let mut n = 2;
    loop {
        if !candidate.exists() && !candidate.is_symlink() {
            match std::fs::hard_link(temp, &candidate) {
                Ok(()) => {
                    let _ = std::fs::remove_file(temp);
                    break;
                }
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {}
                // A file system without links: move it there instead.
                Err(_) => {
                    std::fs::rename(temp, &candidate).map_err(|_| ())?;
                    break;
                }
            }
        }
        candidate = dir.join(format!("{stem} {n}{extension}"));
        n += 1;
    }
    Ok(candidate.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_default())
}
