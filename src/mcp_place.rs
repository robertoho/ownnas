//! "Where does this go?" for `/mcp`: the folders a new file most likely belongs in, so agents
//! file things where the library's owner keeps them instead of making folders of their own. It
//! weighs what the library already says about itself:
//!
//! - records the file is about (`records.rs`): a scan that names "Rome" goes with the Rome
//!   location, in its folder for the file's kind (Licenses for a License);
//! - where records of the file's kind are kept already;
//! - folder descriptions, as Ask matches them (`folder_ask.rs`);
//! - folders that already hold files with similar names.
//!
//! Each suggestion says why, the folder's description and rules for agents, and whether the key
//! may put the file there, or only offer it.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use serde_json::{json, Value};

use crate::agent_keys::{self, AgentKey};
use crate::http::AppState;
use crate::mcp::{as_text, blocking, failed, Args, Stop};
use crate::records::Record;

const MOST_SUGGESTED: usize = 5;
/// Files looked at, at most, for each word of a name.
const NAME_HITS: usize = 300;

/// Words that say nothing about where a file goes.
const PLAIN: &[&str] = &[
    "the", "and", "for", "with", "from", "this", "that", "pdf", "scan", "scanned", "copy", "final", "new", "document", "documents", "file", "files", "img", "image", "photo", "doc", "docx", "xlsx", "jpg", "jpeg", "png", "heic", "page", "pages", "version", "draft", "signed", "del", "las", "los", "der", "die", "das", "und", "of", "to", "in", "on", "at", "by", "or", "is", "an", "de", "la", "le", "el", "en", "un", "da", "di", "et", "y",
];

pub fn tool() -> Value {
    json!({
        "name": "suggest_place",
        "title": "Where does this file go?",
        "description": "Suggests the folders a new file belongs in, best first, from what the library says about itself: the records the file is about (a location, a customer, a machine named in its name or text), where records of its kind are kept, folder descriptions, and folders holding files with similar names. Each suggestion says why, gives the folder's description, its rules for agents (follow them, such as how to name files there) and its README, and whether this key may put the file there (write), may only offer it for the user to accept (offer), or may only read there. Use it before uploading, writing or moving a file whose place you are not sure of, instead of making new folders.",
        "inputSchema": { "type": "object", "properties": {
            "name": { "type": "string", "description": "The file's name, such as \"Fire certificate Rome 2025.pdf\"." },
            "about": { "type": "string", "description": "What the file is or says, in a few words or its first lines: who it is from, what it is about." },
            "kind": { "type": "string", "description": "The kind of record it is, if known (see list_kinds), such as License." },
        } },
        "annotations": { "readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false },
    })
}

/// The words of a name or text that may say where it goes: lowercase, without its extension,
/// numbers, single letters or common short words (two letters are kept for names such as HQ).
fn words(text: &str) -> BTreeSet<String> {
    let text = text.to_lowercase();
    let text = match text.rsplit_once('.') {
        Some((stem, ext)) if ext.len() <= 5 && !ext.contains(' ') => stem.to_string(),
        _ => text,
    };
    text.split(|ch: char| !ch.is_alphanumeric())
        .filter(|word| word.chars().count() >= 2 && !word.chars().all(|ch| ch.is_ascii_digit()) && !PLAIN.contains(word))
        .map(str::to_string)
        .collect()
}

/// Whether a folder's name is for things of a kind: "Licenses" or "License" for License.
fn holds_kind(folder: &str, kind: &str) -> bool {
    let (folder, kind) = (folder.to_lowercase(), kind.to_lowercase());
    !kind.is_empty() && (folder == kind || folder.starts_with(&kind) && folder.len() <= kind.len() + 3)
}

#[derive(Default)]
struct Place {
    points: f32,
    why: Vec<String>,
}

fn add(places: &mut HashMap<String, Place>, folder: &str, points: f32, why: String) {
    let place = places.entry(folder.to_string()).or_default();
    place.points += points;
    if !place.why.contains(&why) {
        place.why.push(why);
    }
}

fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(parent, _)| parent)
}

pub(crate) async fn suggest_place(state: &Arc<AppState>, key: &AgentKey, args: &Args<'_>) -> Result<Vec<Value>, Stop> {
    let name: String = args.text("name").trim().chars().take(300).collect();
    let about: String = args.text("about").trim().chars().take(2000).collect();
    if name.is_empty() && about.is_empty() {
        return failed("Give the file's name, or what it is about.");
    }
    let (library, _) = crate::mcp_records::library(state, key, "").await?;
    let asked: BTreeSet<String> = words(&name).union(&words(&about)).cloned().collect();
    // The kind: as given, or a kind's name among its words.
    let kind_given = args.text("kind");
    let kind = if kind_given.trim().is_empty() {
        library.kinds.iter().find(|kind| asked.iter().any(|word| holds_kind(word, &kind.name))).map(|kind| kind.name.clone())
    } else {
        match library.kind(kind_given.trim()) {
            Some(kind) => Some(kind.name.clone()),
            None => {
                let known: Vec<&str> = library.kinds.iter().map(|kind| kind.name.as_str()).collect();
                return failed(&if known.is_empty() { format!("There is no kind named {}: no kinds are described.", kind_given.trim()) } else { format!("There is no kind named {}. The kinds are: {}.", kind_given.trim(), known.join(", ")) });
            }
        }
    };
    let mut places: HashMap<String, Place> = HashMap::new();

    // Records it is about: their words in its name or text.
    let about_records: Vec<(&Record, usize)> = library
        .records
        .iter()
        .filter(|record| kind.as_deref().is_none_or(|kind| !record.kind.eq_ignore_ascii_case(kind)))
        .filter_map(|record| {
            let own = words(&record.title).union(&words(record.path.rsplit('/').next().unwrap_or(&record.path))).cloned().collect::<BTreeSet<_>>();
            let shared = own.intersection(&asked).count();
            (shared > 0).then_some((record, shared))
        })
        .collect();
    let root = state.root.clone();
    for (record, shared) in &about_records {
        let folder = if record.folder { record.path.clone() } else { parent(&record.path).to_string() };
        let points = 3.0 * *shared as f32;
        add(&mut places, &folder, points, format!("It is about {} ({}).", record.title, record.kind));
        // Its folder for things of this kind: Rome/Licenses for a License about Rome.
        if let (Some(kind), true) = (kind.as_deref(), record.folder) {
            let inside = std::fs::read_dir(root.join(&record.path)).map(|entries| entries.filter_map(Result::ok).filter(|entry| entry.path().is_dir()).map(|entry| entry.file_name().to_string_lossy().to_string()).collect::<Vec<_>>()).unwrap_or_default();
            for sub in inside.iter().filter(|sub| holds_kind(sub, kind)) {
                add(&mut places, &format!("{folder}/{sub}"), points + 4.0, format!("It is the {sub} folder of {}, where {kind} records about it go.", record.title));
            }
        }
    }

    // Where records of its kind are kept already.
    if let Some(kind) = kind.as_deref() {
        let mut kept: HashMap<String, usize> = HashMap::new();
        for record in library.records.iter().filter(|record| record.kind.eq_ignore_ascii_case(kind)) {
            // A record is kept in the folder above it, whether it is a folder or a file.
            let folder = parent(&record.path);
            *kept.entry(folder.to_string()).or_default() += 1;
        }
        for (folder, count) in kept {
            add(&mut places, &folder, 1.5 + (count.min(5) as f32) * 0.3, format!("It holds {count} {kind} record{} already.", if count == 1 { "" } else { "s" }));
        }
    }

    // Folder descriptions, as Ask matches them, and folders with files named alike.
    let question = if about.is_empty() { name.clone() } else { format!("{name} {about}") };
    let (worker, scope) = (state.clone(), key.scope());
    let wanted: Vec<String> = asked.iter().filter(|word| word.chars().count() >= 4).take(8).cloned().collect();
    let (described, alike) = blocking(move || {
        let root = worker.root.clone();
        let reachable = |path: &str| agent_keys::check(&root, &scope, path).is_some();
        let described = crate::http::answer_question(&worker, &question.chars().take(300).collect::<String>(), "", &reachable).ok();
        let mut alike: HashMap<String, Vec<String>> = HashMap::new();
        let conn = worker.db.lock().unwrap_or_else(|err| err.into_inner());
        for word in &wanted {
            for hit in crate::file_index::search_names(&conn, "", word, &Default::default(), NAME_HITS).unwrap_or_default() {
                if hit.dir || !scope.holds_name(&hit.path) {
                    continue;
                }
                let names = alike.entry(parent(&hit.path).to_string()).or_default();
                let file = hit.path.rsplit('/').next().unwrap_or(&hit.path).to_string();
                if !names.contains(&file) {
                    names.push(file);
                }
            }
        }
        Ok((described, alike))
    })
    .await?;
    if let Some(described) = described {
        for (rank, folder) in described["folders"].as_array().into_iter().flatten().take(3).enumerate() {
            let (Some(path), Some(description)) = (folder["path"].as_str(), folder["description"].as_str()) else { continue };
            let snippet: String = description.chars().take(80).collect();
            add(&mut places, path, 3.0 - rank as f32, format!("Its description fits: \u{201c}{snippet}{}\u{201d}.", if description.chars().count() > 80 { "…" } else { "" }));
        }
    }
    for (folder, names) in alike {
        if names.len() >= 2 {
            let shown: Vec<&str> = names.iter().take(2).map(String::as_str).collect();
            add(&mut places, &folder, (names.len().min(6) as f32) * 0.5, format!("It holds files named alike, such as {}.", shown.join(" and ")));
        }
    }

    // Only folders that are there and that the key reaches, best first.
    let mut ranked: Vec<(String, Place)> = places.into_iter().collect();
    ranked.sort_by(|a, b| b.1.points.partial_cmp(&a.1.points).unwrap_or(std::cmp::Ordering::Equal).then_with(|| b.0.len().cmp(&a.0.len())));
    let (root, scope) = (state.root.clone(), key.scope());
    let ranked = blocking(move || Ok(ranked.into_iter().filter(|(folder, _)| agent_keys::check(&root, &scope, folder).is_some_and(|found| found.full.is_dir())).take(MOST_SUGGESTED).collect::<Vec<_>>())).await?;
    let mut suggested = Vec::new();
    for (folder, place) in ranked {
        let can = if !key.can_write() && !key.can_organise() {
            "read"
        } else if key.may_change(&folder) {
            "write"
        } else if key.may_offer(&folder) {
            "offer"
        } else {
            "read"
        };
        let mut shown = json!({ "folder": folder, "why": place.why, "can": can });
        if let Some(about) = crate::mcp::about_folder(state, key, &folder).await {
            shown["about"] = about;
        }
        suggested.push(shown);
    }
    let mut answer = json!({ "suggested": suggested });
    if let Some(kind) = kind {
        answer["kind"] = json!(kind);
    }
    if answer["suggested"].as_array().is_none_or(Vec::is_empty) {
        answer["note"] = json!("Nothing in the library says where this goes. Ask the user, or look with list_folder and folder_descriptions.");
    }
    Ok(as_text(&answer))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_words_and_kinds() {
        assert_eq!(words("Fire_certificate-ROME 2025 scan.pdf").into_iter().collect::<Vec<_>>(), ["certificate", "fire", "rome"]);
        assert_eq!(words("Permit of the HQ.docx").into_iter().collect::<Vec<_>>(), ["hq", "permit"]);
        assert!(holds_kind("Licenses", "License") && holds_kind("license", "License"));
        assert!(!holds_kind("Licensing agreements", "License") && !holds_kind("Rome", ""));
    }
}
