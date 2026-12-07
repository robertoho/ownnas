//! Offers: files an agent hands over for a folder it may only read. A folder a key may only read
//! can take offers too (`AgentKey::may_offer`). The tools that make a new file there
//! (`upload_file`, `write_file`, `upload_link`) then leave the folder as it is: the file is
//! kept apart, in OwnNAS's data folder, and waits as a change for a person to accept or decline
//! in Settings → Agents. Accepted, it is put in the folder (a name taken gets a number, unless it
//! was offered to replace that file, whose old contents are kept in its history) and can be
//! undone like any change. Declined, or left for `OFFER_DAYS`, it is deleted. The agent sees
//! what became of each with `pending_changes`: pending, accepted, declined or expired.

use crate::agent_keys::{self, AgentKey, Change};
use crate::http::AppState;
use crate::mcp::{allowed, as_text, blocking, Args, Stop};
use crate::mcp_write;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// How long an offer waits for a decision before it expires and its file is deleted.
pub const OFFER_DAYS: i64 = 30;
/// Unfinished files (an upload by link that broke off) are cleared after this long.
const PART_HOURS: u64 = 24;
const PART_PREFIX: &str = ".part-";

/// The tools that can become offers.
pub fn can_offer(tool: &str) -> bool {
    matches!(tool, "upload_file" | "write_file" | "upload_link")
}

/// Where offered files wait: OwnNAS's data folder, out of the library and of every key's reach.
pub fn dir(state: &AppState) -> PathBuf {
    state.data_dir().join("offers")
}

fn staged(state: &AppState, id: i64) -> PathBuf {
    dir(state).join(id.to_string())
}

/// Whether a change is an offer.
pub fn is_offer(change: &Change) -> bool {
    change.arguments.get("offer").and_then(Value::as_bool).unwrap_or(false)
}

/// The status an agent is told: an offer that was made is "accepted".
pub fn shown_status(change: &Change) -> &str {
    if is_offer(change) && change.status == "done" {
        "accepted"
    } else {
        &change.status
    }
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

fn size_text(bytes: u64) -> String {
    match bytes {
        0..1024 => format!("{bytes} B"),
        1024..1_048_576 => format!("{:.0} KB", bytes as f64 / 1024.0),
        1_048_576..1_073_741_824 => format!("{:.1} MB", bytes as f64 / 1_048_576.0),
        _ => format!("{:.1} GB", bytes as f64 / 1_073_741_824.0),
    }
}

/// Where a call would make its file: the folder as given and the file's name.
fn place_of(tool: &str, args: &Args<'_>) -> (String, String) {
    if tool == "write_file" {
        let path = args.path();
        let (parent, name) = path.rsplit_once('/').unwrap_or(("", &path));
        (parent.to_string(), name.trim().to_string())
    } else {
        (args.path(), args.text("name").trim().to_string())
    }
}

/// The folder (as the key reaches it) a call should offer its file to instead of making it
/// there, or `None` to go on as usual: a folder that is writable, read-only without offers (and
/// so refused as before), or one the key cannot reach at all.
pub(crate) async fn folder_to_offer(state: &Arc<AppState>, key: &AgentKey, tool: &str, args: &Args<'_>) -> Option<agent_keys::Allowed> {
    if !can_offer(tool) || key.offers.is_empty() || !key.can_write() {
        return None;
    }
    let (folder, name) = place_of(tool, args);
    let place = allowed(state, key, &folder).await.ok()?;
    let rel = if place.rel.is_empty() { name } else { format!("{}/{name}", place.rel) };
    (place.full.is_dir() && !key.may_change(&rel) && key.may_offer(&rel)).then_some(place)
}

fn answer(id: i64, folder: &str) -> Value {
    json!({
        "status": "pending",
        "request": id,
        "offer": true,
        "note": format!(
            "Nothing has changed yet: {} is read-only for this key, so the file waits as an offer for the user to accept or decline in OwnNAS. Use pending_changes to see what became of it (accepted, declined, or expired if no one decides within {OFFER_DAYS} days), and don't offer it again in the meantime.",
            if folder.is_empty() { "the library" } else { folder }
        ),
    })
}

/// Offers what an `upload_file` or `write_file` call would have made.
pub(crate) async fn offer(state: &Arc<AppState>, key: &AgentKey, tool: &str, args: &Args<'_>, place: agent_keys::Allowed) -> Result<Vec<Value>, Stop> {
    let (_, name) = place_of(tool, args);
    crate::mcp_links::check_name(key, &name)?;
    let bytes = if tool == "write_file" {
        let text = args.text("text");
        mcp_write::check_text(&text)?;
        text.into_bytes()
    } else {
        mcp_write::decode_upload(key, &args.text("base64"))?
    };
    let replace = args.raw().get("replace").and_then(Value::as_bool).unwrap_or(false);
    let temp = part_path(state);
    let (written, size) = (temp.clone(), bytes.len() as u64);
    blocking(move || {
        if let Some(parent) = written.parent() {
            std::fs::create_dir_all(parent).map_err(|_| Stop::Failed("Could not keep the file.".to_string()))?;
        }
        std::fs::write(&written, bytes).map_err(|_| Stop::Failed("Could not keep the file.".to_string()))
    })
    .await?;
    let id = record(state, key, tool, &place.rel, &name, replace, &temp, size, "").map_err(Stop::Failed)?;
    Ok(as_text(&answer(id, &place.rel)))
}

/// A new place for a file on its way in.
pub(crate) fn part_path(state: &AppState) -> PathBuf {
    dir(state).join(format!("{PART_PREFIX}{:016x}", rand::random::<u64>()))
}

/// Writes down an offer of the finished file at `part` (from `part_path`) and keeps the file
/// for it. Returns the offer's id; the file is deleted if it cannot be kept.
pub(crate) fn record(state: &AppState, key: &AgentKey, tool: &str, folder: &str, name: &str, replace: bool, part: &Path, size: u64, how: &str) -> Result<i64, String> {
    let shown = if folder.is_empty() { "/" } else { folder };
    let summary = format!("Offer {name} ({}) for {shown}{how}{}", size_text(size), if replace { ", replacing the file of that name" } else { "" });
    let arguments = json!({ "path": folder, "name": name, "replace": replace, "offer": true, "size": size });
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    let id = match agent_keys::add_change(&conn, key, tool, &arguments, &summary, "pending", None, "", now()) {
        Ok(id) => id,
        Err(err) => {
            let _ = std::fs::remove_file(part);
            return Err(err);
        }
    };
    if std::fs::rename(part, staged(state, id)).is_err() {
        let _ = std::fs::remove_file(part);
        let _ = agent_keys::settle_change(&conn, id, "failed", None, "Could not keep the file.", "", now());
        return Err("Could not keep the file.".into());
    }
    let _ = crate::db::log_event(&conn, None, &format!("agent: {}", key.name), "agent-offer", &format!("{shown}/{name}"));
    Ok(id)
}

/// The file an offer holds, for a person to look at before deciding.
pub fn file_of(state: &AppState, change: &Change) -> Option<PathBuf> {
    let path = staged(state, change.id);
    (is_offer(change) && change.status == "pending" && path.is_file()).then_some(path)
}

/// Puts an offered file in its folder: what was made, and how to undo it. Accepting is a
/// person's choice, so a folder the key may only read takes it, but it must still be one of
/// the key's folders. An error leaves the offer waiting.
pub(crate) async fn accept(state: &Arc<AppState>, key: &AgentKey, change: &Change) -> Result<(Value, Value), String> {
    let source = staged(state, change.id);
    if !source.is_file() {
        return Err("The offered file is no longer there".into());
    }
    let text = |name: &str| change.arguments.get(name).and_then(Value::as_str).unwrap_or_default().to_string();
    let (folder, name) = (text("path"), text("name"));
    let replace = change.arguments.get("replace").and_then(Value::as_bool).unwrap_or(false);
    let message = |stop: Stop| match stop {
        Stop::Refused => "The folder is no longer one this key can use".to_string(),
        Stop::Failed(why) => why,
    };
    crate::mcp_links::check_name(key, &name).map_err(message)?;
    let place = allowed(state, key, &folder).await.map_err(message)?;
    if !place.full.is_dir() {
        return Err("The folder is no longer there".into());
    }
    let target = place.full.join(&name);
    let rel_of = |file: &str| if place.rel.is_empty() { file.to_string() } else { format!("{}/{file}", place.rel) };
    // Copied next to where it goes first, so it lands in one step even from another disk.
    let temp = crate::files::upload_temp(&target);
    let (from, to) = (source.clone(), temp.clone());
    tokio::task::spawn_blocking(move || std::fs::copy(from, to)).await.map_err(|_| "Could not put the file there".to_string())?.map_err(|_| "Could not put the file there".to_string())?;
    let placed = if replace && target.is_file() {
        let rel = rel_of(&name);
        let version = match mcp_write::keep(state, key, &target, &rel) {
            Ok(version) => version,
            Err(stop) => {
                let _ = std::fs::remove_file(&temp);
                return Err(message(stop));
            }
        };
        if std::fs::rename(&temp, &target).is_err() {
            let _ = std::fs::remove_file(&temp);
            return Err("Could not put the file there".into());
        }
        (json!({ "path": rel, "replaced": true }), json!({ "kind": "version", "path": rel, "version": version }))
    } else {
        let (dir, file_name, part) = (place.full.clone(), name.clone(), temp.clone());
        let saved = tokio::task::spawn_blocking(move || crate::mcp_links::place_new(&dir, &file_name, &part)).await.ok().and_then(Result::ok);
        let Some(saved) = saved else {
            let _ = std::fs::remove_file(&temp);
            return Err("Could not put the file there".into());
        };
        let rel = rel_of(&saved);
        (json!({ "path": rel, "replaced": false }), json!({ "kind": "created", "path": rel }))
    };
    let _ = std::fs::remove_file(&source);
    mcp_write::after_write(state, key, "agent-upload", placed.0["path"].as_str().unwrap_or_default());
    Ok(placed)
}

/// Deletes the file an offer held, once it is decided on.
pub fn discard(state: &AppState, id: i64) {
    let _ = std::fs::remove_file(staged(state, id));
}

/// Marks offers no one decided on in `OFFER_DAYS` as expired and deletes their files, along
/// with files no offer is waiting for (decided on while the server was stopped, say) and
/// unfinished ones.
pub fn expire(state: &AppState) {
    let cutoff = now() - OFFER_DAYS * 86_400;
    let (expired, waiting): (Vec<i64>, Vec<i64>) = {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        let ids = |sql: &str, cutoff: i64| -> Vec<i64> {
            conn.prepare(sql)
                .and_then(|mut statement| statement.query_map([cutoff], |row| row.get(0))?.collect::<Result<Vec<i64>, _>>())
                .unwrap_or_default()
        };
        let pending = "status = 'pending' AND json_extract(arguments, '$.offer') = 1";
        let expired = ids(&format!("SELECT id FROM agent_changes WHERE {pending} AND at < ?1"), cutoff);
        for id in &expired {
            let _ = agent_keys::settle_change(&conn, *id, "expired", None, &format!("No one accepted it within {OFFER_DAYS} days, so it was deleted."), "", now());
        }
        let waiting = ids(&format!("SELECT id FROM agent_changes WHERE {pending} AND at >= ?1"), cutoff);
        (expired, waiting)
    };
    for id in expired {
        discard(state, id);
    }
    let Ok(entries) = std::fs::read_dir(dir(state)) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let stale = match name.parse::<i64>() {
            Ok(id) => !waiting.contains(&id),
            Err(_) if name.starts_with(PART_PREFIX) => entry
                .metadata()
                .and_then(|meta| meta.modified())
                .ok()
                .and_then(|at| at.elapsed().ok())
                .is_some_and(|age| age.as_secs() > PART_HOURS * 3600),
            Err(_) => false,
        };
        if stale {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Expires offers now and then, for as long as the server runs.
pub fn start_expiring(state: Arc<AppState>) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(std::time::Duration::from_secs(3600));
        loop {
            tick.tick().await;
            let state = state.clone();
            let _ = tokio::task::spawn_blocking(move || expire(&state)).await;
        }
    });
}
