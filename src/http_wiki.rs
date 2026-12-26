//! The wiki: the journal's topic pages (`mcp_journal.rs`) as people browse them. Agents write
//! the pages through `/mcp`; here is the list of them with what changed lately and by whom, one
//! page with where its `[[links]]` lead and what links to it, a search, and starting a page.
//!
//! Nothing is kept anywhere but the files: the links are read from the pages each time.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use super::*;
use crate::mcp_journal as journal;
use crate::wiki::{self, area, Names, Page};

/// The journal's folder in the library and on disk, when it is there.
fn place(state: &AppState) -> Option<(String, PathBuf)> {
    files::resolve(&state.root, &journal::folder(state)).ok().filter(|found| found.full.is_dir()).map(|found| (found.rel, found.full))
}

fn gather(folder: &str, full: &std::path::Path, access: &Access) -> Vec<Page> {
    journal::pages_in(full, true, &|rel| access.holds(&format!("{folder}/{rel}"))).into_iter().filter_map(|(rel, full)| wiki::read(rel, &full)).collect()
}

/// Who changed each of these files last, when OwnNAS saw it done: from the versions kept before
/// a change, and from the activity log for pages just made. A file changed since in another way
/// (sync, an editor on the server) has nobody named.
fn authors(conn: &rusqlite::Connection, files: &[(String, i64)]) -> HashMap<String, String> {
    let mut known = HashMap::new();
    for (path, modified) in files {
        let near = |table: &str, who: &str, what: &str, at: &str| {
            conn.query_row(
                &format!("SELECT {who} FROM {table} WHERE {what} = ?1 AND abs({at} - ?2) <= 60 ORDER BY id DESC LIMIT 1"),
                rusqlite::params![path, modified],
                |row| row.get::<_, Option<String>>(0),
            )
            .ok()
            .flatten()
        };
        if let Some(by) = near("file_versions", "by", "path", "saved_at").or_else(|| near("events", "username", "detail", "created_at")) {
            known.insert(path.clone(), by.strip_prefix("agent: ").unwrap_or(&by).to_string());
        }
    }
    known
}

/// A page whose links were changed to follow another one: the version kept of it, and what it
/// was left holding, so the change can be undone where nobody wrote in it since.
#[derive(serde::Serialize, Deserialize)]
pub(crate) struct Relinked {
    path: String,
    version: Option<i64>,
    now: String,
}

/// Points the links in the wiki (pages and log) where they led before `went` (each moved page's
/// old topic and its new one). `before` are the pages as they were. Only pages `access` may
/// change are changed, each keeping its earlier version. Blocking.
fn follow(state: &AppState, access: &Access, by: &str, folder: &str, full: &std::path::Path, before: &[Page], went: &HashMap<String, String>) -> Vec<Relinked> {
    let after = gather(folder, full, &Access::whole());
    let (old, new) = (Names::new(folder, before), Names::new(folder, &after));
    let was: HashMap<&str, &str> = went.iter().map(|(from, to)| (to.as_str(), from.as_str())).collect();
    let stayed: std::collections::HashSet<&str> = before.iter().map(|page| page.topic.as_str()).collect();
    let mut changed = Vec::new();
    for page in &after {
        let path = format!("{folder}/{}", page.rel);
        let from = if stayed.contains(page.topic.as_str()) { page.topic.as_str() } else { was.get(page.topic.as_str()).copied().unwrap_or(&page.topic) };
        let place = full.join(&page.rel);
        let Ok(text) = std::fs::read_to_string(&place) else { continue };
        let Some(relinked) = wiki::relink(&text, &old, from, &new, &page.topic, went) else { continue };
        if access.check(&state.root, &path, Need::Write).is_err() {
            continue;
        }
        let kept = {
            let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
            crate::versions::keep_for_agent(&conn, &state.versions, &place, &path, by)
        };
        let Ok(version) = kept else { continue };
        let seen = Some(crate::mcp_write::fingerprint(text.as_bytes()));
        if crate::mcp_write::replace_file(&place, relinked.as_bytes(), seen).is_ok() {
            changed.push(Relinked { path, version, now: journal::version_of(relinked.as_bytes()) });
        }
    }
    changed
}

/// After something was renamed or moved in the library (`from` and `to` are library paths, of a
/// file or a folder): the links to the wiki's pages in it follow. Nothing to do outside it.
pub(crate) async fn follow_moved(state: &Arc<AppState>, access: &Access, by: &str, from: &str, to: &str) {
    let Some((folder, full)) = place(state) else { return };
    let (from, to) = (from.trim_matches('/').to_string(), to.trim_matches('/').to_string());
    if !to.starts_with(&format!("{folder}/")) {
        return;
    }
    let (state, access, by) = (state.clone(), access.clone(), by.to_string());
    let _ = tokio::task::spawn_blocking(move || {
        let (mut before, mut went) = (Vec::new(), HashMap::new());
        for mut page in gather(&folder, &full, &Access::whole()) {
            let path = format!("{folder}/{}", page.rel);
            let moved = path.strip_prefix(&to).filter(|rest| rest.is_empty() || rest.starts_with('/'));
            if let Some(rest) = moved {
                // A page brought in from elsewhere had no links here to follow.
                let Some(rel) = format!("{from}{rest}").strip_prefix(&format!("{folder}/")).map(str::to_string) else { continue };
                let topic = journal::handle(&rel);
                if page.title == wiki::leaf(&page.topic) {
                    page.title = wiki::leaf(&topic).to_string();
                }
                went.insert(topic.clone(), std::mem::replace(&mut page.topic, topic));
                page.rel = rel;
            }
            before.push(page);
        }
        follow(&state, &access, &by, &folder, &full, &before, &went)
    })
    .await;
}

/// What moving a page did.
pub(crate) struct Moved {
    /// Where it is now (a library path).
    pub(crate) path: String,
    /// Whether its heading was its old name and is now the new one.
    pub(crate) retitled: bool,
    pub(crate) links: Vec<Relinked>,
}

/// Moves or renames a page (both are paths inside the journal, with `.md`), making the folders on
/// the way. The links to it follow, and so does its heading when `retitle` and it is the page's
/// name. Never over something there.
pub(crate) async fn move_page(state: &Arc<AppState>, access: &Access, by: &str, from: &str, to: &str, retitle: bool) -> Result<Moved, files::FileError> {
    let (folder, full) = place(state).ok_or(files::FileError::NotFound)?;
    let (worker, access, by, from, to) = (state.clone(), access.clone(), by.to_string(), from.to_string(), to.to_string());
    let (source, moved) = tokio::task::spawn_blocking(move || {
        let state = worker;
        let before = gather(&folder, &full, &Access::whole());
        let mut at = folder.clone();
        for part in to.split('/').rev().skip(1).collect::<Vec<_>>().into_iter().rev() {
            match files::make_dir(&state.root, &at, part) {
                Ok(()) | Err(files::FileError::AlreadyExists) => at = format!("{at}/{part}"),
                Err(err) => return Err(err),
            }
        }
        let source = format!("{folder}/{from}");
        let path = files::move_exact(&state.root, &source, &format!("{folder}/{to}")).map_err(|err| match err {
            files::FileError::Rejected(_) => files::FileError::AlreadyExists,
            err => err,
        })?;
        rewrite_meta(&state, &source, &path);
        let (old, new) = (journal::handle(&from), journal::handle(&to));
        let place = full.join(&to);
        let heading = std::fs::read_to_string(&place).ok().filter(|_| retitle).and_then(|text| {
            let retitled = journal::retitled(&text, wiki::leaf(&old), wiki::leaf(&new))?;
            let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
            crate::versions::keep_for_agent(&conn, &state.versions, &place, &path, &by).ok()?;
            crate::mcp_write::replace_file(&place, retitled.as_bytes(), Some(crate::mcp_write::fingerprint(text.as_bytes()))).ok()
        });
        let links = follow(&state, &access, &by, &folder, &full, &before, &HashMap::from([(old, new)]));
        Ok((source, Moved { path, retitled: heading.is_some(), links }))
    })
    .await
    .map_err(|_| files::FileError::Io("Could not move the page"))??;
    invalidate_sizes(state, &parent_rel_path(&source));
    invalidate_sizes(state, &parent_rel_path(&moved.path));
    Ok(moved)
}

/// Puts a page whose text is in another one now in the Trash; the links to it lead to that one
/// (`into`, its topic). Where it is in the Trash, and the pages whose links changed.
pub(crate) async fn merge_page(state: &Arc<AppState>, access: &Access, by: &str, from: &str, into: &str) -> Result<(String, Vec<Relinked>), files::FileError> {
    let (folder, full) = place(state).ok_or(files::FileError::NotFound)?;
    let (worker, access, by, from, into) = (state.clone(), access.clone(), by.to_string(), from.to_string(), into.to_string());
    let (source, trashed, links) = tokio::task::spawn_blocking(move || {
        let state = worker;
        let before = gather(&folder, &full, &Access::whole());
        let source = format!("{folder}/{from}");
        let trashed = files::trash_entry(&state.root, &source)?;
        rewrite_meta(&state, &source, &trashed);
        let links = follow(&state, &access, &by, &folder, &full, &before, &HashMap::from([(journal::handle(&from), into)]));
        Ok::<_, files::FileError>((source, trashed, links))
    })
    .await
    .map_err(|_| files::FileError::Io("Could not merge the page"))??;
    invalidate_sizes(state, &parent_rel_path(&source));
    Ok((trashed, links))
}

/// Puts back the links `merge_page` changed, in the pages nobody wrote in since. Blocking.
pub(crate) fn put_links_back(state: &AppState, links: &[Relinked], by: &str) {
    for link in links {
        let same = files::resolve(&state.root, &link.path).ok().and_then(|found| std::fs::read(found.full).ok()).is_some_and(|bytes| journal::version_of(&bytes) == link.now);
        if let (true, Some(version)) = (same, link.version) {
            let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
            let _ = crate::versions::restore(&conn, &state.versions, &state.root, version, by);
        }
    }
}

fn unreadable<T>(_: T) -> ApiError {
    ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not read the journal")
}

/// Every page, the newest changes first, with who made them, and the latest days of the log.
pub(super) async fn pages(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Result<impl IntoResponse, ApiError> {
    let (_, access) = require_access(&state, &headers)?;
    let Some((folder, full)) = place(&state) else {
        return Ok(Json(json!({ "folder": journal::folder(&state), "exists": false, "pages": [], "days": [] })));
    };
    let worker = state.clone();
    let answer = tokio::task::spawn_blocking(move || {
        let mut all = gather(&folder, &full, &access);
        all.sort_by(|a, b| b.modified.cmp(&a.modified).then(a.topic.cmp(&b.topic)));
        let names = Names::new(&folder, &all);
        // How many other pages link to each.
        let mut linked: HashMap<&str, usize> = HashMap::new();
        for page in all.iter().filter(|page| !page.log) {
            let mut to: Vec<&str> = page.links.iter().filter_map(|link| names.find(link, &page.topic)).filter(|topic| *topic != page.topic).collect();
            to.sort_unstable();
            to.dedup();
            for topic in to {
                *linked.entry(topic).or_default() += 1;
            }
        }
        let paths: Vec<(String, i64)> = all.iter().filter(|page| !page.log).map(|page| (format!("{folder}/{}", page.rel), page.modified)).collect();
        let by = {
            let conn = worker.db.lock().unwrap_or_else(|err| err.into_inner());
            authors(&conn, &paths[..paths.len().min(200)])
        };
        let mut days: Vec<&str> = all.iter().filter(|page| page.log).map(|page| page.topic.as_str()).collect();
        days.sort_unstable_by(|a, b| b.cmp(a));
        days.truncate(wiki::MOST_DAYS);
        let pages: Vec<serde_json::Value> = all
            .iter()
            .filter(|page| !page.log)
            .map(|page| {
                let path = format!("{folder}/{}", page.rel);
                json!({
                    "by": by.get(&path),
                    "path": path,
                    "topic": page.topic,
                    "title": page.title,
                    "area": area(&page.topic),
                    "kind": page.kind,
                    "status": page.status,
                    "labels": page.labels,
                    "updated": page.updated,
                    "modified": page.modified,
                    "summary": page.summary,
                    "linkedFrom": linked.get(page.topic.as_str()).copied().unwrap_or(0),
                })
            })
            .collect();
        let check = wiki::check(&all, &names, chrono::Local::now().date_naive());
        json!({ "folder": folder, "exists": true, "pages": pages, "days": days, "check": check })
    })
    .await
    .map_err(unreadable)?;
    Ok(Json(answer))
}

#[derive(Deserialize)]
pub(super) struct TopicQuery {
    /// A topic ("ABOX/Kamery"), a day of the log ("2026-12-25"), or a page's name.
    topic: String,
    /// The page a link to it is on, to tell pages of one name apart.
    from: Option<String>,
}

/// One page (or a day of the log): its text, where each of its links leads, and what links to it.
pub(super) async fn page(State(state): State<Arc<AppState>>, headers: HeaderMap, Query(query): Query<TopicQuery>) -> Result<impl IntoResponse, ApiError> {
    let (_, access) = require_access(&state, &headers)?;
    let missing = || ApiError::new(StatusCode::NOT_FOUND, format!("There is no page “{}” in the wiki", query.topic.trim()));
    let (folder, full) = place(&state).ok_or_else(missing)?;
    let (wanted, from, worker) = (query.topic.clone(), query.from.clone().unwrap_or_default(), state.clone());
    let answer = tokio::task::spawn_blocking(move || -> Option<serde_json::Value> {
        let all = gather(&folder, &full, &access);
        let names = Names::new(&folder, &all);
        let topic = names.find(&wanted, &from)?;
        let page = all.iter().find(|page| page.topic == topic)?;
        let text = journal::read_page(&full.join(&page.rel))?;
        let path = format!("{folder}/{}", page.rel);
        let by = {
            let conn = worker.db.lock().unwrap_or_else(|err| err.into_inner());
            authors(&conn, &[(path.clone(), page.modified)]).remove(&path)
        };
        let around = wiki::around(&all, &names, page);
        Some(json!({
            "path": path,
            "topic": page.topic,
            "title": page.title,
            "area": area(&page.topic),
            "kind": page.kind,
            "status": page.status,
            "labels": page.labels,
            "updated": page.updated,
            "modified": page.modified,
            "by": by,
            "log": page.log,
            "text": text,
            "links": around.links,
            "linkedFrom": around.linked.iter().map(|(title, topic)| json!({ "title": title, "topic": topic })).collect::<Vec<_>>(),
            "days": around.days,
        }))
    })
    .await
    .map_err(unreadable)?
    .ok_or_else(missing)?;
    Ok(Json(answer))
}

#[derive(Deserialize)]
pub(super) struct SearchQuery {
    q: String,
}

/// Pages and days of the log with the words, the best first, as `journal_recall` finds them.
pub(super) async fn search(State(state): State<Arc<AppState>>, headers: HeaderMap, Query(query): Query<SearchQuery>) -> Result<impl IntoResponse, ApiError> {
    let (_, access) = require_access(&state, &headers)?;
    let words = journal::words_of(&query.q);
    let (Some((folder, full)), false) = (place(&state), words.is_empty()) else {
        return Ok(Json(json!({ "more": false, "found": [] })));
    };
    let found = tokio::task::spawn_blocking(move || journal::find(journal::pages_in(&full, true, &|rel| access.holds(&format!("{folder}/{rel}"))), &words, 30))
        .await
        .map_err(unreadable)?;
    Ok(Json(found))
}

#[derive(Deserialize)]
pub(super) struct NewPageBody {
    topic: String,
}

/// Starts a page, with the header and Summary the agents' pages have. One already there is left
/// as it is.
pub(super) async fn create(State(state): State<Arc<AppState>>, headers: HeaderMap, Json(body): Json<NewPageBody>) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, access) = require_access(&state, &headers)?;
    require_write(&state)?;
    let refused = || ApiError::new(StatusCode::BAD_REQUEST, "Give the page a name, or an area and a name with / between them, such as “Projects/Garden”");
    let inside = journal::topic_path(&body.topic).map_err(|_| refused())?;
    let wanted = format!("{}/{inside}", journal::folder(&state));
    check_access(&state, &access, &wanted, Need::Write)?;
    let (parents, name) = wanted.rsplit_once('/').ok_or_else(refused)?;
    let mut at = String::new();
    for part in parents.split('/') {
        match files::make_dir(&state.root, &at, part) {
            Ok(()) | Err(files::FileError::AlreadyExists) => {}
            Err(err) => return Err(ApiError::from(err)),
        }
        at = if at.is_empty() { part.to_string() } else { format!("{at}/{part}") };
    }
    // Where it really is, in case a folder on the way is a link.
    let folder = files::resolve(&state.root, parents)?;
    let rel = format!("{}/{name}", folder.rel);
    check_access(&state, &access, &rel, Need::Write)?;
    let title = name.trim_end_matches(".md");
    let kind = inside.split_once('/').map_or_else(|| "topic".to_string(), |(top, _)| journal::kind_of(top));
    let text = format!("---\nkind: {kind}\nstatus: active\nupdated: {}\n---\n\n# {title}\n\n## Summary\n\n", chrono::Local::now().format("%Y-%m-%d"));
    let target = folder.full.join(name);
    tokio::task::spawn_blocking(move || {
        use std::io::Write;
        std::fs::OpenOptions::new().write(true).create_new(true).open(target).and_then(|mut file| file.write_all(text.as_bytes()))
    })
    .await
    .map_err(unreadable)?
    .map_err(|err| match err.kind() {
        std::io::ErrorKind::AlreadyExists => ApiError::new(StatusCode::CONFLICT, "There is a page with that name already"),
        _ => ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not make the page"),
    })?;
    invalidate_sizes(&state, &parent_rel_path(&rel));
    record(&state, &user, "wiki-create", &rel);
    Ok(Json(json!({ "path": rel, "topic": inside.trim_end_matches(".md") })))
}

#[derive(Deserialize)]
pub(super) struct MovePageBody {
    /// The page's topic, and the one it is to have.
    topic: String,
    to: String,
}

/// Renames a page or moves it to another area; the links to it follow.
pub(super) async fn move_to(State(state): State<Arc<AppState>>, headers: HeaderMap, Json(body): Json<MovePageBody>) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, access) = require_access(&state, &headers)?;
    require_write(&state)?;
    let refused = |_| ApiError::new(StatusCode::BAD_REQUEST, "Give the page a name, or an area and a name with / between them, such as “Projects/Garden”");
    let (from, to) = (journal::topic_path(&body.topic).map_err(refused)?, journal::topic_path(&body.to).map_err(refused)?);
    let folder = journal::folder(&state);
    // Moving a page takes it from where it was, as deleting it would.
    check_access(&state, &access, &format!("{folder}/{from}"), Need::Remove)?;
    check_access(&state, &access, &format!("{folder}/{to}"), Need::Write)?;
    if !state.root.join(&folder).join(&from).is_file() {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "That page is no longer there"));
    }
    let moved = move_page(&state, &access, &user.username, &from, &to, true).await.map_err(|err| match err {
        files::FileError::AlreadyExists => ApiError::new(StatusCode::CONFLICT, "There is a page with that name already"),
        err => ApiError::from(err),
    })?;
    record(&state, &user, "rename", &format!("{folder}/{from} → {}", moved.path));
    Ok(Json(json!({ "path": moved.path, "topic": journal::handle(&to), "links": moved.links.len() })))
}
