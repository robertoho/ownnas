//! The wiki: the journal's topic pages (`mcp_journal.rs`) as people browse them. Agents write
//! the pages through `/mcp`; here is the list of them with what changed lately and by whom, one
//! page with where its `[[links]]` lead and what links to it, a search, and starting a page.
//!
//! Nothing is kept anywhere but the files: the links are read from the pages each time.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Arc;

use super::*;
use crate::mcp_journal as journal;

/// Days of the log that are named as linking to a page.
const MOST_DAYS: usize = 30;

/// A page, or a day of the log, as the wiki needs it.
struct Page {
    rel: String,
    topic: String,
    title: String,
    kind: String,
    status: Option<String>,
    labels: Vec<String>,
    updated: Option<String>,
    modified: i64,
    summary: String,
    log: bool,
    /// The names its `[[links]]` give.
    links: Vec<String>,
}

fn read(rel: String, full: &std::path::Path) -> Option<Page> {
    let text = journal::read_page(full)?;
    let (header, body) = journal::split_header(&text);
    let log = journal::is_log(&rel);
    let topic = journal::handle(&rel);
    Some(Page {
        title: if log { topic.clone() } else { journal::title_of(body, &rel) },
        kind: if log { "log".to_string() } else { journal::page_kind(&header, &rel) },
        status: header.get("status").map(str::to_string),
        labels: header.labels(),
        updated: header.get("updated").map(str::to_string),
        modified: journal::modified(full),
        summary: journal::summary_of(body),
        links: crate::notes::links(body),
        log,
        topic,
        rel,
    })
}

/// Which page a `[[link]]` means. It may give the whole topic ("ABOX/Kamery"), with the
/// journal's folder before it or not, or only the page's name or title. Of several pages with
/// that name, the one beside the page the link is on.
struct Names {
    folder: String,
    topics: HashMap<String, String>,
    names: HashMap<String, Vec<String>>,
}

impl Names {
    fn new(folder: &str, pages: &[Page]) -> Names {
        let mut names: HashMap<String, Vec<String>> = HashMap::new();
        for page in pages.iter().filter(|page| !page.log) {
            let stem = page.topic.rsplit('/').next().unwrap_or(&page.topic).to_lowercase();
            let title = page.title.to_lowercase();
            if title != stem {
                names.entry(title).or_default().push(page.topic.clone());
            }
            names.entry(stem).or_default().push(page.topic.clone());
        }
        for found in names.values_mut() {
            found.sort();
        }
        Names { folder: format!("{}/", folder.to_lowercase()), topics: pages.iter().map(|page| (page.topic.to_lowercase(), page.topic.clone())).collect(), names }
    }

    fn find(&self, link: &str, from: &str) -> Option<&str> {
        let wanted = link.trim().trim_matches('/').to_lowercase();
        let wanted = wanted.strip_suffix(".md").unwrap_or(&wanted);
        let inside = wanted.strip_prefix(&self.folder).unwrap_or(wanted);
        if let Some(topic) = self.topics.get(inside) {
            return Some(topic);
        }
        let found = self.names.get(inside)?;
        let beside = |topic: &&String| area(topic) == area(from);
        found.iter().find(beside).or_else(|| found.first()).map(String::as_str)
    }
}

/// The top folder a topic is in, or "" for a page beside them.
fn area(topic: &str) -> &str {
    topic.split_once('/').map_or("", |(top, _)| top)
}

/// The journal's folder in the library and on disk, when it is there.
fn place(state: &AppState) -> Option<(String, PathBuf)> {
    files::resolve(&state.root, &journal::folder(state)).ok().filter(|found| found.full.is_dir()).map(|found| (found.rel, found.full))
}

fn gather(folder: &str, full: &std::path::Path, access: &Access) -> Vec<Page> {
    journal::pages_in(full, true, &|rel| access.holds(&format!("{folder}/{rel}"))).into_iter().filter_map(|(rel, full)| read(rel, &full)).collect()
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
        days.truncate(MOST_DAYS);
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
        json!({ "folder": folder, "exists": true, "pages": pages, "days": days })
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
        let links: BTreeMap<&str, Option<&str>> = page.links.iter().map(|link| (link.as_str(), names.find(link, &page.topic))).collect();
        let (mut linked, mut days) = (Vec::new(), Vec::new());
        for other in all.iter().filter(|other| other.topic != page.topic) {
            if other.links.iter().any(|link| names.find(link, &other.topic) == Some(page.topic.as_str())) {
                if other.log {
                    days.push(other.topic.as_str());
                } else {
                    linked.push((other.title.as_str(), other.topic.as_str()));
                }
            }
        }
        linked.sort_unstable();
        days.sort_unstable_by(|a, b| b.cmp(a));
        days.truncate(MOST_DAYS);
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
            "links": links,
            "linkedFrom": linked.iter().map(|(title, topic)| json!({ "title": title, "topic": topic })).collect::<Vec<_>>(),
            "days": days,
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

#[cfg(test)]
mod tests {
    use super::*;

    fn page(topic: &str, title: &str) -> Page {
        Page { rel: format!("{topic}.md"), topic: topic.into(), title: title.into(), kind: "topic".into(), status: None, labels: vec![], updated: None, modified: 0, summary: String::new(), log: false, links: vec![] }
    }

    #[test]
    fn links_lead_to_the_page_they_mean() {
        let pages = [page("ABOX/DisplayLED", "DisplayLED"), page("Projects/DisplayLED", "DisplayLED"), page("ABOX/Panele", "Panele sterujące"), page("README", "Journal")];
        let names = Names::new("Journal", &pages);
        assert_eq!(names.find("ABOX/DisplayLED", ""), Some("ABOX/DisplayLED"));
        assert_eq!(names.find("journal/abox/displayled.md", ""), Some("ABOX/DisplayLED"), "from the library's top, in any case");
        assert_eq!(names.find("DisplayLED", "Projects/OwnNAS"), Some("Projects/DisplayLED"), "the one beside it");
        assert_eq!(names.find("DisplayLED", "Learning/Rust"), Some("ABOX/DisplayLED"));
        assert_eq!(names.find("PANELE STERUJĄCE", ""), Some("ABOX/Panele"), "by its title");
        assert_eq!(names.find("Panele", ""), Some("ABOX/Panele"), "by its file's name");
        assert_eq!(names.find("Learning/Panele", ""), None, "another area's page is not taken for it");
    }
}
