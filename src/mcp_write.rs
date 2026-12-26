//! Tools for keys at the "write" level: making text files, changing them, adding rows to tables,
//! and copying. Like the organising tools (`mcp_organise.rs`, which runs these too, with
//! approval and undo), they work only inside the key's folders. Before a file is changed, what
//! it held is kept in its history (`versions::keep_for_agent`), so every change can be undone;
//! a file or copy the agent made is undone by moving it to the Trash.

use crate::agent_keys::{self, AgentKey};
use crate::files;
use crate::http::AppState;
use crate::mcp::{allowed, blocking, failed, Args, Stop};
use crate::mcp_organise::{done, file_error, Done};
use serde_json::{json, Value};
use std::io::Write;
use std::path::Path;
use std::sync::Arc;

/// The largest text an agent can write in one go, and the largest file it can change.
const MOST_TEXT: usize = 5 * 1024 * 1024;
const MOST_ROWS: usize = 10_000;

pub fn tools() -> Vec<Value> {
    let changes = json!({ "readOnlyHint": false, "destructiveHint": false, "idempotentHint": false, "openWorldHint": false });
    let path = |about: &str| json!({ "type": "string", "description": about });
    let mut tools = vec![
        json!({
            "name": "write_file",
            "title": "Write a text file",
            "description": "Makes a new text file (Markdown, plain text, CSV, JSON, code…) with the given text. To replace a file that is there, pass replace: true; what it held is kept in its history. In a folder that is read-only for this key but takes offers, nothing is written there: the file waits as an offer for the user to accept or decline (see pending_changes).",
            "inputSchema": { "type": "object", "required": ["path", "text"], "properties": {
                "path": path("The file to write, with its folder and name, such as Notes/summary.md."),
                "text": { "type": "string", "description": "Everything the file should hold." },
                "replace": { "type": "boolean", "description": "Replace the file if it is there. Leave out to only make new files." },
            } },
            "annotations": changes,
        }),
        json!({
            "name": "edit_text",
            "title": "Change a passage",
            "description": "Replaces an exact passage of a text file, or of a Word (docx) or OpenDocument (odt) document, with new text. In a Word document the new text keeps the formatting where the passage starts, even across differently formatted parts of a paragraph. The passage must appear exactly once (include enough around it to make it unique; in a document, within one paragraph), unless all is true, which replaces it everywhere. Says how many times it was replaced. What the file held is kept in its history.",
            "inputSchema": { "type": "object", "required": ["path", "find", "replace"], "properties": {
                "path": path("The text file or document."),
                "find": { "type": "string", "description": "The exact text to replace, as it is in the file." },
                "replace": { "type": "string", "description": "The new text (empty to take the passage out)." },
                "all": { "type": "boolean", "description": "Replace every time it appears, not only a passage that is there once." },
            } },
            "annotations": changes,
        }),
        json!({
            "name": "append_rows",
            "title": "Add rows to a table",
            "description": "Adds rows after the last row of a CSV or TSV file, or after the last row with something in it of a sheet of a spreadsheet (xlsx), where empty rows formatted ahead are filled in. Numbers stay numbers. What the file held is kept in its history.",
            "inputSchema": { "type": "object", "required": ["path", "rows"], "properties": {
                "path": path("The CSV, TSV or xlsx file."),
                "sheet": { "type": "string", "description": "For a spreadsheet: the sheet's name. Leave out for the first." },
                "rows": { "type": "array", "maxItems": MOST_ROWS, "items": { "type": "array", "items": { "type": ["string", "number", "boolean", "null"] } }, "description": "The rows, each a list of cells." },
            } },
            "annotations": changes,
        }),
        json!({
            "name": "set_cells",
            "title": "Set cells of a spreadsheet",
            "description": "Sets cells of a sheet of a spreadsheet (xlsx), each by its reference (B4), in place: the sheet's look, the other sheets and the formulas stay. Numbers are stored as numbers, \"2026-12-04\" (or with a time, \"2026-12-04T09:30\") as a date shown as one, true and false as such, text starting with = as a formula (\"=SUM(B2:B9)\"), and null empties a cell. A cell holding a formula, filled by an array formula, or hidden inside merged cells is refused, so nothing is lost or hidden. Formulas are worked out again when the file is opened. read_table lists the sheets. What the file held is kept in its history.",
            "inputSchema": { "type": "object", "required": ["path", "cells"], "properties": {
                "path": path("The xlsx file."),
                "sheet": { "type": "string", "description": "The sheet's name. Leave out for the first." },
                "cells": { "type": "object", "description": "The cells: references such as \"B4\" to their new values.", "additionalProperties": { "type": ["string", "number", "boolean", "null"] }, "maxProperties": 10000 },
            } },
            "annotations": changes,
        }),
        json!({
            "name": "create_note",
            "title": "Make a note",
            "description": "Makes a note in the user's notes (a Markdown file in their notes folder, shown as a card in OwnNAS Notes): a title, text, and checklist items. Use #words in the text as labels and [[Note name]] to link to another note.",
            "inputSchema": { "type": "object", "properties": {
                "title": { "type": "string", "description": "The note's title." },
                "text": { "type": "string", "description": "Its text, in Markdown." },
                "checklist": { "type": "array", "items": { "type": "string" }, "maxItems": 500, "description": "Checklist items, unticked." },
            } },
            "annotations": changes,
        }),
        json!({
            "name": "append_to_note",
            "title": "Add to a note",
            "description": "Adds text (or checklist lines such as \"- [ ] milk\") to the end of a note.",
            "inputSchema": { "type": "object", "required": ["path", "text"], "properties": {
                "path": path("The note, from list_notes."),
                "text": { "type": "string", "description": "What to add, in Markdown." },
            } },
            "annotations": changes,
        }),
        json!({
            "name": "tick_item",
            "title": "Tick a checklist item",
            "description": "Ticks a checklist item in a note (or clears it with done: false), found by its text.",
            "inputSchema": { "type": "object", "required": ["path", "item"], "properties": {
                "path": path("The note."),
                "item": { "type": "string", "description": "The item's text, as list_notes or read_note give it." },
                "done": { "type": "boolean", "description": "Ticked (the default) or not." },
            } },
            "annotations": changes,
        }),
        json!({
            "name": "add_paragraphs",
            "title": "Add paragraphs",
            "description": "Adds paragraphs at the end of a Word (docx) or OpenDocument (odt) document, or of a text or Markdown file, in one of the document's paragraph styles if you like. The document's look and everything else in it stay as they were; what it held is kept in its history.",
            "inputSchema": { "type": "object", "required": ["path", "paragraphs"], "properties": {
                "path": path("The document."),
                "paragraphs": { "type": "array", "items": { "type": "string" }, "minItems": 1, "maxItems": 1000, "description": "The paragraphs, as plain text." },
                "style": { "type": "string", "description": "For docx or odt: a paragraph style of the document, by its name (\"Heading 1\") or id. Leave out for the usual one. An unknown name is refused with the list of the document's styles." },
            } },
            "annotations": changes,
        }),
        json!({
            "name": "upload_file",
            "title": "Upload a file",
            "description": "Saves a file of any kind (a picture, PDF, spreadsheet…) from base64, in a folder (the key may set a largest size). A name already taken gets a number added, unless replace is true; what a replaced file held is kept in its history. In a folder that is read-only for this key but takes offers, nothing is written there: the file waits as an offer for the user to accept or decline (see pending_changes).",
            "inputSchema": { "type": "object", "required": ["path", "name", "base64"], "properties": {
                "path": path("The folder to save it in."),
                "name": { "type": "string", "description": "The file's name, with its extension." },
                "base64": { "type": "string", "description": "The file's contents, base64-encoded." },
                "replace": { "type": "boolean", "description": "Replace a file with that name." },
            } },
            "annotations": changes,
        }),
        json!({
            "name": "copy",
            "title": "Copy",
            "description": "Copies a file or folder into a folder. A name already taken there gets a number added. Returns the copy's path.",
            "inputSchema": { "type": "object", "required": ["path", "to"], "properties": {
                "path": path("The file or folder to copy."),
                "to": path("The folder to copy it into."),
            } },
            "annotations": changes,
        }),
        json!({
            "name": "set_fields",
            "title": "Set a record's fields",
            "description": "Says what a folder or Markdown file is, and fills in its fields: its kind (see list_kinds) and values such as status, address or an expiry date. For a folder they are kept in the front matter of its README.md (made if there is none); for a Markdown file, in its own. Only the fields named change; null takes one out. Values are checked against the kind: a number, a date written 2024-03-31, yes or no, one of its choices, or a link to a path in the library. What the file held is kept in its history.",
            "inputSchema": { "type": "object", "required": ["path"], "properties": {
                "path": path("The folder, or the Markdown file, the record is about."),
                "kind": { "type": "string", "description": "Its kind, as list_kinds names it. Needed for a record that has none yet." },
                "fields": { "type": "object", "description": "Field names and their values: text, a number, true or false, a list of text, or null to take the field out. Example: {\"status\": \"active\", \"opened\": \"2021-04-01\"}." },
            } },
            "annotations": changes,
        }),
    ];
    tools.push(crate::mcp_links::write_tool());
    tools.push(crate::mcp_import::tool());
    tools
}

pub fn has(name: &str) -> bool {
    tools().iter().any(|tool| tool["name"] == name)
}

pub(crate) async fn run(state: &Arc<AppState>, key: &AgentKey, name: &str, args: &Args<'_>) -> Result<Done, Stop> {
    let replace_text = args.raw().get("replace").and_then(Value::as_str).map(str::to_string);
    match name {
        "write_file" => write_file(state, key, &args.path(), &args.text("text"), args.raw().get("replace").and_then(Value::as_bool).unwrap_or(false)).await,
        "edit_text" => edit_text(state, key, &args.path(), &args.text("find"), replace_text.as_deref(), args.raw().get("all").and_then(Value::as_bool).unwrap_or(false)).await,
        "import_url" => crate::mcp_import::import(state, key, args).await,
        "set_cells" => set_cells(state, key, &args.path(), &args.text("sheet"), args.raw().get("cells")).await,
        "append_rows" if args.path().to_ascii_lowercase().ends_with(".xlsx") => append_sheet_rows(state, key, &args.path(), &args.text("sheet"), args.raw().get("rows")).await,
        "append_rows" => append_rows(state, key, &args.path(), args.raw().get("rows")).await,
        "add_paragraphs" => add_paragraphs(state, key, &args.path(), &args.texts("paragraphs"), args.raw().get("style").and_then(Value::as_str)).await,
        "upload_file" => upload_file(state, key, &args.path(), &args.text("name"), &args.text("base64"), args.raw().get("replace").and_then(Value::as_bool).unwrap_or(false)).await,
        "copy" => copy(state, key, &args.path(), &args.text("to")).await,
        "set_fields" => set_fields(state, key, &args.path(), &args.text("kind"), args.raw().get("fields")).await,
        "create_note" => create_note(state, key, &args.text("title"), &args.text("text"), &args.texts("checklist")).await,
        "append_to_note" => append_to_note(state, key, &args.path(), &args.text("text")).await,
        "tick_item" => tick_item(state, key, &args.path(), &args.text("item"), args.raw().get("done").and_then(Value::as_bool).unwrap_or(true)).await,
        _ => failed("Unknown tool"),
    }
}

/// Keeps what a file holds before it changes; the version's id (`None` for an empty file).
pub(crate) fn keep(state: &AppState, key: &AgentKey, full: &Path, rel: &str) -> Result<Option<i64>, Stop> {
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    crate::versions::keep_for_agent(&conn, &state.versions, full, rel, &format!("agent: {}", key.name))
        .map_err(|_| Stop::Failed("Could not keep a copy of the file before changing it, so it was left as it is.".to_string()))
}

pub(crate) fn after_write(state: &AppState, key: &AgentKey, action: &str, rel: &str) {
    crate::http::invalidate_sizes(state, rel.rsplit_once('/').map_or("", |(parent, _)| parent));
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    let _ = crate::db::log_event(&conn, None, &format!("agent: {}", key.name), action, rel);
}

/// A file an agent read before changing it, with a fingerprint of what it held then, so a
/// change made meanwhile (saved from an editor, say) is not written over.
pub(crate) struct Read {
    found: agent_keys::Allowed,
    seen: Option<[u8; 32]>,
    /// The character set its text is in, when not UTF-8: changes are written back in it.
    encoding: Option<&'static encoding_rs::Encoding>,
}

impl std::ops::Deref for Read {
    type Target = agent_keys::Allowed;
    fn deref(&self) -> &agent_keys::Allowed {
        &self.found
    }
}

pub(crate) fn fingerprint(bytes: &[u8]) -> [u8; 32] {
    use sha2::Digest;
    sha2::Sha256::digest(bytes).into()
}

/// Puts `bytes` in place of the file at `full` all at once: written beside it under a hidden
/// name, stored to the disk, then renamed over it, so a crash leaves the old file or the new
/// one, never part of one. Refused, with nothing changed, when the file no longer holds what was
/// `seen`. The file keeps its permissions.
pub(crate) fn replace_file(full: &Path, bytes: &[u8], seen: Option<[u8; 32]>) -> Result<(), Stop> {
    let unwritable = || Stop::Failed("Could not write the file.".to_string());
    if let Some(seen) = seen {
        let now = std::fs::read(full).map_err(|_| unwritable())?;
        if fingerprint(&now) != seen {
            return failed("The file changed while you were working on it (it was saved from somewhere else). Read it again and make your change again.");
        }
    }
    let parent = full.parent().ok_or_else(unwritable)?;
    let temp = parent.join(format!(".ownnas-agent-{}-{}.tmp", std::process::id(), rand::random::<u64>()));
    let written = (|| -> std::io::Result<()> {
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&temp)?;
        file.write_all(bytes)?;
        if let Ok(meta) = std::fs::metadata(full) {
            let _ = file.set_permissions(meta.permissions());
        }
        file.sync_all()?;
        drop(file);
        std::fs::rename(&temp, full)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    written.map_err(|_| unwritable())
}

/// A text file the key may change: allowed, a file, and small enough to work on.
async fn text_file(state: &Arc<AppState>, key: &AgentKey, path: &str) -> Result<(Read, String), Stop> {
    let found = allowed(state, key, path).await?;
    let full = found.full.clone();
    let text = blocking(move || {
        if full.is_dir() {
            return failed("That is a folder.");
        }
        let size = std::fs::metadata(&full).map_err(|_| Stop::Refused)?.len();
        if size as usize > MOST_TEXT {
            return failed("That file is too large to change here.");
        }
        let bytes = std::fs::read(&full).map_err(|_| Stop::Failed("Could not read that file.".to_string()))?;
        let seen = fingerprint(&bytes);
        // In the character set it was written in: UTF-8, or UTF-16 or Windows-1252 from older
        // Windows programs.
        let (text, encoding) = crate::text_encoding::decode(&bytes, false).ok_or_else(|| Stop::Failed("That file is not text. Only text files can be changed here.".to_string()))?;
        Ok((text, seen, encoding))
    })
    .await?;
    Ok((Read { found, seen: Some(text.1), encoding: text.2 }, text.0))
}

/// Writes `text` over a file that exists, keeping what it held first, in the character set it
/// was in.
async fn overwrite(state: &Arc<AppState>, key: &AgentKey, found: &Read, text: String) -> Result<Option<i64>, Stop> {
    let bytes = crate::text_encoding::encode(&text, found.encoding).map_err(|c| {
        let set = found.encoding.map(crate::text_encoding::name).unwrap_or_default();
        Stop::Failed(format!("That file is in an older character set ({set}), which cannot hold \u{201c}{c}\u{201d}. Leave it out, or use write_file with replace: true to write the whole file again in UTF-8."))
    })?;
    overwrite_bytes(state, key, found, bytes).await
}

/// What `write_file` may write.
pub(crate) fn check_text(text: &str) -> Result<(), Stop> {
    if text.len() > MOST_TEXT {
        return failed("That is too much text for one file here (5 MB at most).");
    }
    if text.contains('\0') {
        return failed("Only text can be written.");
    }
    Ok(())
}

async fn write_file(state: &Arc<AppState>, key: &AgentKey, path: &str, text: &str, replace: bool) -> Result<Done, Stop> {
    check_text(text)?;
    let (parent, name) = path.rsplit_once('/').unwrap_or(("", path));
    let name = name.trim();
    if name.is_empty() || name.starts_with('.') || name == ".." {
        return failed("Give the file a name that does not start with a dot.");
    }
    if !key.allows_name(name) {
        return failed("This key can only make files with certain extensions.");
    }
    let folder = allowed(state, key, parent).await?;
    if !folder.full.is_dir() {
        return failed("Its folder is not there. Make it first with create_folder.");
    }
    let target = folder.full.join(name);
    let rel = if folder.rel.is_empty() { name.to_string() } else { format!("{}/{name}", folder.rel) };
    if target.exists() || target.is_symlink() {
        if !replace {
            return failed("There is a file with that name already. Pass replace: true to replace it, or use edit_text.");
        }
        let (mut found, _) = text_file(state, key, &rel).await?;
        // A whole new text: written in UTF-8, whatever the file was in.
        found.encoding = None;
        let version = overwrite(state, key, &found, text.to_string()).await?;
        after_write(state, key, "agent-write", &found.rel);
        return done(json!({ "path": found.rel, "replaced": true }), json!({ "kind": "version", "path": found.rel, "version": version }));
    }
    let (full, body) = (target.clone(), text.to_string());
    blocking(move || {
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&full).map_err(|_| Stop::Failed("Could not make the file.".to_string()))?;
        file.write_all(body.as_bytes()).map_err(|_| Stop::Failed("Could not write the file.".to_string()))
    })
    .await?;
    // Made through a link, it could be somewhere else: then it goes again.
    if allowed(state, key, &rel).await.is_err() {
        let _ = std::fs::remove_file(&target);
        return Err(Stop::Refused);
    }
    after_write(state, key, "agent-create", &rel);
    done(json!({ "path": rel, "replaced": false }), json!({ "kind": "created", "path": rel }))
}

/// Writes a record's kind and fields into the front matter of a folder's README.md (made when
/// there is none) or of a Markdown file, checked against its kind.
async fn set_fields(state: &Arc<AppState>, key: &AgentKey, path: &str, kind: &str, fields: Option<&Value>) -> Result<Done, Stop> {
    let fields = match fields {
        None | Some(Value::Null) => serde_json::Map::new(),
        Some(Value::Object(fields)) => fields.clone(),
        Some(_) => return failed("fields must be an object of field names and values, such as {\"status\": \"active\"}."),
    };
    let kind = kind.trim();
    if fields.is_empty() && kind.is_empty() {
        return failed("Give the fields to set, or the kind.");
    }
    let target = allowed(state, key, path).await?;
    let (library, _) = crate::mcp_records::library(state, key, "").await?;
    // The Markdown file the fields go in: the folder's README.md, or the file itself.
    let (file, folder) = if target.full.is_dir() {
        let readme = std::fs::read_dir(&target.full).ok().and_then(|entries| entries.filter_map(Result::ok).map(|entry| entry.file_name().to_string_lossy().to_string()).find(|name| crate::records::is_readme(name)));
        let name = readme.unwrap_or_else(|| "README.md".to_string());
        (if target.rel.is_empty() { name } else { format!("{}/{name}", target.rel) }, true)
    } else {
        let lower = target.rel.to_ascii_lowercase();
        if !lower.ends_with(".md") && !lower.ends_with(".markdown") {
            return failed("Fields are kept in Markdown: give a folder (its README.md holds them) or a .md file. For another file, set the fields on its folder, or on a Markdown file about it.");
        }
        (target.rel.clone(), false)
    };
    let exists = target.full.is_file() || state.root.join(&file).is_file();
    let (found, text) = if exists { let (found, text) = text_file(state, key, &file).await?; (Some(found), text) } else { (None, String::new()) };
    let had = crate::records::split_front(&text).map(|(front, _)| crate::records::parse_front(front)).unwrap_or_default();
    let had_kind = had.iter().find(|(name, _)| name.eq_ignore_ascii_case("kind")).map(|(_, value)| value.as_str().unwrap_or_default().trim().to_string()).unwrap_or_default();
    if had.iter().any(|(name, _)| name.eq_ignore_ascii_case("defines")) {
        return failed("That file describes a kind: change it with edit_text.");
    }
    let kind_name = if kind.is_empty() { had_kind.clone() } else { kind.to_string() };
    if kind_name.is_empty() {
        return failed("It has no kind yet: give one with kind (list_kinds lists them).");
    }
    let Some(kind_def) = library.kind(&kind_name).cloned() else {
        let known: Vec<&str> = library.kinds.iter().map(|kind| kind.name.as_str()).collect();
        return failed(&if known.is_empty() { format!("There is no kind named {kind_name}: no kinds are described yet. {}", crate::records::HOW) } else { format!("There is no kind named {kind_name}. The kinds are: {}. To add one, describe it with write_file.", known.join(", ")) });
    };
    let mut changes: Vec<(String, Option<Value>)> = Vec::new();
    if !kind.is_empty() || had_kind.is_empty() {
        changes.push(("kind".to_string(), Some(json!(kind_def.name))));
    }
    let mut wrong = Vec::new();
    for (name, value) in &fields {
        let name = name.trim();
        if !crate::records::valid_field_name(name) || ["kind", "defines"].iter().any(|taken| taken.eq_ignore_ascii_case(name)) {
            wrong.push(format!("\u{201c}{name}\u{201d} cannot be a field's name (a letter, then letters, digits, spaces, _ or -; kind is given apart)."));
            continue;
        }
        let def = kind_def.field(name);
        let name = def.map_or(name.to_string(), |def| def.name.clone());
        let tidy = |text: String| -> Result<String, String> {
            match def {
                Some(def) if !text.trim().is_empty() => crate::records::check_value(&state.root, def, &text).map(|_| crate::records::tidy_value(def, &text)),
                _ => Ok(text.trim().to_string()),
            }
        };
        let value = match value {
            Value::Null => None,
            Value::Bool(yes) => Some(Value::String(if *yes { "yes" } else { "no" }.to_string())),
            Value::Number(number) => Some(Value::String(number.to_string())),
            Value::String(text) if text.contains('\n') => {
                wrong.push(format!("{name} must be on one line."));
                continue;
            }
            Value::String(text) => Some(Value::String(text.clone())),
            Value::Array(items) if items.iter().all(|item| item.is_string() || item.is_number()) => Some(Value::Array(items.iter().map(|item| Value::String(item.as_str().map_or_else(|| item.to_string(), str::to_string))).collect())),
            _ => {
                wrong.push(format!("{name} must be text, a number, yes or no, a list of text, or null."));
                continue;
            }
        };
        let value = match value {
            Some(Value::String(text)) => match tidy(text) {
                Ok(text) if text.is_empty() => None,
                Ok(text) => Some(Value::String(text)),
                Err(why) => {
                    wrong.push(why);
                    continue;
                }
            },
            Some(Value::Array(items)) => {
                let mut kept = Vec::new();
                for item in items {
                    match tidy(item.as_str().unwrap_or_default().to_string()) {
                        Ok(text) if !text.is_empty() => kept.push(Value::String(text)),
                        Ok(_) => {}
                        Err(why) => wrong.push(why),
                    }
                }
                Some(Value::Array(kept))
            }
            other => other,
        };
        changes.push((name, value));
    }
    if !wrong.is_empty() {
        return failed(&format!("Nothing was changed: {}", wrong.join(" ")));
    }
    let (record_path, _) = if folder { (target.rel.clone(), true) } else { (file.clone(), false) };
    let changed = crate::records::set_front(&text, &changes);
    let (made, undo) = match found {
        Some(found) => {
            if changed == text {
                (false, None)
            } else {
                let version = overwrite(state, key, &found, changed.clone()).await?;
                after_write(state, key, "agent-edit", &found.rel);
                (false, Some(json!({ "kind": "version", "path": found.rel, "version": version })))
            }
        }
        None => {
            let name = file.rsplit('/').next().unwrap_or(&file).to_string();
            if !key.allows_name(&name) {
                return failed("This key cannot make Markdown files, so it cannot make the folder's README.md.");
            }
            let title = if record_path.is_empty() { "Library".to_string() } else { record_path.rsplit('/').next().unwrap_or(&record_path).to_string() };
            let body = crate::records::set_front(&format!("# {title}\n"), &changes);
            let full = state.root.join(&file);
            let written = body.clone();
            blocking(move || {
                let mut out = std::fs::OpenOptions::new().write(true).create_new(true).open(&full).map_err(|_| Stop::Failed("Could not make the folder's README.md.".to_string()))?;
                out.write_all(written.as_bytes()).map_err(|_| Stop::Failed("Could not write the folder's README.md.".to_string()))
            })
            .await?;
            if allowed(state, key, &file).await.is_err() {
                let _ = std::fs::remove_file(state.root.join(&file));
                return Err(Stop::Refused);
            }
            after_write(state, key, "agent-create", &file);
            (true, Some(json!({ "kind": "created", "path": file })))
        }
    };
    crate::records::note_written(&file);
    let record = if folder { crate::records::folder_record(&state.root, &record_path) } else { None };
    let fields_now = record.as_ref().map(|record| json!(record.fields)).unwrap_or_else(|| {
        let text = std::fs::read_to_string(state.root.join(&file)).unwrap_or_default();
        let mut map = crate::records::split_front(&text).map(|(front, _)| crate::records::parse_front(front)).unwrap_or_default();
        map.retain(|name, _| !name.eq_ignore_ascii_case("kind") && !name.eq_ignore_ascii_case("title"));
        json!(map)
    });
    let missing: Vec<String> = kind_def.required.iter().filter(|name| fields_now.as_object().is_none_or(|map| !map.iter().any(|(key, value)| key.eq_ignore_ascii_case(name) && !value.as_str().is_some_and(|text| text.trim().is_empty())))).map(|name| format!("{name} is missing.")).collect();
    let answer = json!({ "path": record_path, "file": file, "made": made, "changed": undo.is_some(), "kind": kind_def.name, "fields": fields_now, "problems": missing });
    match undo {
        Some(undo) => done(answer, undo),
        None => crate::mcp_organise::unchanged(answer),
    }
}

async fn edit_text(state: &Arc<AppState>, key: &AgentKey, path: &str, find: &str, replace: Option<&str>, all: bool) -> Result<Done, Stop> {
    if find.is_empty() {
        return failed("Give the exact passage to replace.");
    }
    let Some(replace) = replace else { return failed("Give the new text (an empty one takes the passage out).") };
    let lower = path.to_ascii_lowercase();
    if lower.ends_with(".docx") || lower.ends_with(".odt") {
        let (found, bytes) = binary_file(state, key, path).await?;
        let (find, replace, word) = (find.to_string(), replace.to_string(), lower.ends_with(".docx"));
        let (changed, times) = blocking(move || if word { crate::office_edit::docx_replace(&bytes, &find, &replace, all) } else { crate::office_edit::odt_replace(&bytes, &find, &replace, all) }.map_err(Stop::Failed)).await?;
        let version = overwrite_bytes(state, key, &found, changed).await?;
        after_write(state, key, "agent-edit", &found.rel);
        return done(json!({ "path": found.rel, "changed": true, "replaced": times }), json!({ "kind": "version", "path": found.rel, "version": version }));
    }
    let (found, text) = text_file(state, key, path).await?;
    let times = text.matches(find).count();
    if times == 0 {
        return failed("That passage is not in the file. Copy it exactly, with its spaces and line breaks, from read_text.");
    }
    if times > 1 && !all {
        return failed(&format!("That passage is in the file {times} times: include more of the text around it, so it is there only once, or replace them all with all: true."));
    }
    let changed = text.replace(find, replace);
    if changed.len() > MOST_TEXT {
        return failed("The file would be too large.");
    }
    let version = overwrite(state, key, &found, changed).await?;
    after_write(state, key, "agent-edit", &found.rel);
    done(json!({ "path": found.rel, "changed": true, "replaced": times }), json!({ "kind": "version", "path": found.rel, "version": version }))
}

async fn set_cells(state: &Arc<AppState>, key: &AgentKey, path: &str, sheet: &str, cells: Option<&Value>) -> Result<Done, Stop> {
    if !path.to_ascii_lowercase().ends_with(".xlsx") {
        return failed("Cells can be set in xlsx spreadsheets.");
    }
    let Some(cells) = cells.and_then(Value::as_object).filter(|cells| !cells.is_empty()) else {
        return failed("Give the cells, such as {\"B4\": 120}.");
    };
    if cells.len() > MOST_ROWS {
        return failed(&format!("Give at most {MOST_ROWS} cells at a time."));
    }
    let cells: Vec<(String, Value)> = cells.iter().map(|(reference, value)| (reference.clone(), value.clone())).collect();
    let count = cells.len();
    let (found, bytes) = binary_file(state, key, path).await?;
    let sheet = sheet.to_string();
    let changed = blocking(move || crate::office_edit::xlsx_set_cells(&bytes, &sheet, &cells).map_err(Stop::Failed)).await?;
    let version = overwrite_bytes(state, key, &found, changed).await?;
    after_write(state, key, "agent-cells", &found.rel);
    done(json!({ "path": found.rel, "set": count }), json!({ "kind": "version", "path": found.rel, "version": version }))
}

fn cell_text(cell: &Value) -> String {
    match cell {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// A row as CSV or TSV, quoting the cells that need it.
fn delimited(row: &[Value], separator: char) -> String {
    row.iter()
        .map(|cell| {
            let text = cell_text(cell);
            if text.contains(separator) || text.contains('"') || text.contains('\n') || text.contains('\r') {
                format!("\"{}\"", text.replace('"', "\"\""))
            } else {
                text
            }
        })
        .collect::<Vec<_>>()
        .join(&separator.to_string())
}

async fn append_rows(state: &Arc<AppState>, key: &AgentKey, path: &str, rows: Option<&Value>) -> Result<Done, Stop> {
    let Some(rows) = rows.and_then(Value::as_array).filter(|rows| !rows.is_empty()) else {
        return failed("Give at least one row, as a list of cells.");
    };
    if rows.len() > MOST_ROWS {
        return failed(&format!("Give at most {MOST_ROWS} rows at a time."));
    }
    let extension = path.rsplit_once('.').map(|(_, ext)| ext.to_ascii_lowercase()).unwrap_or_default();
    let separator = match extension.as_str() {
        "csv" => ',',
        "tsv" | "tab" => '\t',
        _ => return failed("Rows can be added to CSV and TSV files only."),
    };
    let (found, mut text) = text_file(state, key, path).await?;
    // Excel writes CSV with semicolons where the comma is the decimal mark: keep to the file's.
    let first = text.lines().next().unwrap_or_default();
    let separator = if separator == ',' && first.matches(';').count() > first.matches(',').count() { ';' } else { separator };
    let line_end = if text.contains("\r\n") { "\r\n" } else { "\n" };
    if !text.is_empty() && !text.ends_with('\n') {
        text.push_str(line_end);
    }
    for row in rows {
        let Some(cells) = row.as_array() else { return failed("Each row is a list of cells.") };
        text.push_str(&delimited(cells, separator));
        text.push_str(line_end);
    }
    if text.len() > MOST_TEXT {
        return failed("The file would be too large.");
    }
    let version = overwrite(state, key, &found, text).await?;
    after_write(state, key, "agent-append", &found.rel);
    done(json!({ "path": found.rel, "added": rows.len() }), json!({ "kind": "version", "path": found.rel, "version": version }))
}

async fn copy(state: &Arc<AppState>, key: &AgentKey, path: &str, to: &str) -> Result<Done, Stop> {
    let found = allowed(state, key, path).await?;
    let dest = allowed(state, key, to).await?;
    if !dest.full.is_dir() {
        return failed("Copy it into a folder.");
    }
    if found.full.is_dir() && key.scope().holds_excluded(&found.rel) {
        return failed("That folder holds something this key may not reach, so it cannot copy it.");
    }
    if found.full.is_dir() && key.extensions.is_some() {
        let (scope, full) = (key.scope(), found.full.clone());
        if !blocking(move || Ok(scope.folder_fits(&full))).await? {
            return failed("That folder holds files of kinds this key cannot use, so it cannot copy it.");
        }
    }
    let (root, from, into) = (state.root.clone(), found.rel.clone(), dest.rel.clone());
    let made = blocking(move || files::copy_entry(&root, &from, &into).map_err(file_error)).await?;
    after_write(state, key, "agent-copy", &made);
    done(json!({ "path": made }), json!({ "kind": "created", "path": made }))
}

async fn create_note(state: &Arc<AppState>, key: &AgentKey, title: &str, text: &str, checklist: &[String]) -> Result<Done, Stop> {
    let mut body = String::new();
    if !title.trim().is_empty() {
        body.push_str(&format!("# {}\n\n", title.trim()));
    }
    if !text.trim().is_empty() {
        body.push_str(text.trim_end());
        body.push('\n');
    }
    for item in checklist.iter().map(|item| item.trim()).filter(|item| !item.is_empty()) {
        body.push_str(&format!("- [ ] {}\n", item.replace('\n', " ")));
    }
    if body.trim().is_empty() {
        return failed("Give the note a title, text or checklist items.");
    }
    if body.len() > MOST_TEXT || body.contains('\0') {
        return failed("That note is too long, or not text.");
    }
    let place = crate::mcp_notes::notes_place(state, key).await?;
    let name = crate::notes::name_for(&body, &chrono::Local::now().format("%Y-%m-%d %H.%M").to_string());
    let dir = place.full.clone();
    let created = blocking(move || {
        let target = crate::notes::free_path(&dir, &name);
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&target).map_err(|_| Stop::Failed("Could not make the note.".to_string()))?;
        file.write_all(body.as_bytes()).map_err(|_| Stop::Failed("Could not write the note.".to_string()))?;
        Ok(target.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_default())
    })
    .await?;
    let rel = format!("{}/{created}", place.rel);
    after_write(state, key, "agent-note", &rel);
    done(json!({ "path": rel }), json!({ "kind": "created", "path": rel }))
}

fn is_note(rel: &str) -> bool {
    rel.to_ascii_lowercase().ends_with(".md")
}

async fn append_to_note(state: &Arc<AppState>, key: &AgentKey, path: &str, text: &str) -> Result<Done, Stop> {
    if text.trim().is_empty() {
        return failed("Give the text to add.");
    }
    let (found, mut body) = text_file(state, key, path).await?;
    if !is_note(&found.rel) {
        return failed("That is not a note (a Markdown file). Use edit_text for other files.");
    }
    if !body.is_empty() && !body.ends_with('\n') {
        body.push('\n');
    }
    body.push_str(text.trim_end_matches(['\n', '\r']));
    body.push('\n');
    if body.len() > MOST_TEXT {
        return failed("The note would be too long.");
    }
    let version = overwrite(state, key, &found, body).await?;
    after_write(state, key, "agent-note", &found.rel);
    done(json!({ "path": found.rel, "added": true }), json!({ "kind": "version", "path": found.rel, "version": version }))
}

async fn tick_item(state: &Arc<AppState>, key: &AgentKey, path: &str, item: &str, done_now: bool) -> Result<Done, Stop> {
    let (found, body) = text_file(state, key, path).await?;
    if !is_note(&found.rel) {
        return failed("That is not a note.");
    }
    let note = crate::notes::read_note(&found.rel, "", &body, 0, 0, false);
    let wanted = item.trim();
    let mut matching: Vec<&crate::notes::Item> = note.items.iter().filter(|candidate| candidate.text.eq_ignore_ascii_case(wanted)).collect();
    if matching.is_empty() {
        matching = note.items.iter().filter(|candidate| candidate.text.to_lowercase().contains(&wanted.to_lowercase())).collect();
        if matching.len() > 1 {
            return failed("More than one item matches: give its whole text.");
        }
    }
    let Some(target) = matching.iter().find(|candidate| candidate.done != done_now).or(matching.first()) else {
        return failed("There is no checklist item like that in the note. read_note lists them.");
    };
    if target.done == done_now {
        return failed(if done_now { "That item is ticked already." } else { "That item is not ticked." });
    }
    let ticked = crate::notes::tick(&body, target.line, &target.text, done_now).map_err(|why| Stop::Failed(why.to_string()))?;
    let version = overwrite(state, key, &found, ticked).await?;
    after_write(state, key, "agent-note", &found.rel);
    done(json!({ "path": found.rel, "item": target.text, "done": done_now }), json!({ "kind": "version", "path": found.rel, "version": version }))
}

/// A file the key may change, as bytes (for documents and spreadsheets).
async fn binary_file(state: &Arc<AppState>, key: &AgentKey, path: &str) -> Result<(Read, Vec<u8>), Stop> {
    let found = allowed(state, key, path).await?;
    let full = found.full.clone();
    let bytes = blocking(move || {
        let size = std::fs::metadata(&full).map_err(|_| Stop::Refused)?.len();
        if full.is_dir() {
            return failed("That is a folder.");
        }
        if size > 50 * 1024 * 1024 {
            return failed("That file is too large to change here.");
        }
        std::fs::read(&full).map_err(|_| Stop::Failed("Could not read that file.".to_string()))
    })
    .await?;
    let seen = Some(fingerprint(&bytes));
    Ok((Read { found, seen, encoding: None }, bytes))
}

async fn overwrite_bytes(state: &Arc<AppState>, key: &AgentKey, found: &Read, bytes: Vec<u8>) -> Result<Option<i64>, Stop> {
    // Checked before a version is kept, so a refused change leaves nothing behind.
    if let Some(seen) = found.seen {
        let full = found.full.clone();
        blocking(move || {
            let now = std::fs::read(&full).map_err(|_| Stop::Failed("Could not read that file.".to_string()))?;
            if fingerprint(&now) != seen {
                return failed("The file changed while you were working on it (it was saved from somewhere else). Read it again and make your change again.");
            }
            Ok(())
        })
        .await?;
    }
    let version = keep(state, key, &found.full, &found.rel)?;
    let (full, seen) = (found.full.clone(), found.seen);
    blocking(move || replace_file(&full, &bytes, seen)).await?;
    Ok(version)
}

async fn append_sheet_rows(state: &Arc<AppState>, key: &AgentKey, path: &str, sheet: &str, rows: Option<&Value>) -> Result<Done, Stop> {
    let Some(rows) = rows.and_then(Value::as_array).filter(|rows| !rows.is_empty()) else {
        return failed("Give at least one row, as a list of cells.");
    };
    if rows.len() > MOST_ROWS {
        return failed(&format!("Give at most {MOST_ROWS} rows at a time."));
    }
    let rows: Vec<Vec<Value>> = rows.iter().map(|row| row.as_array().cloned().unwrap_or_default()).collect();
    let (found, bytes) = binary_file(state, key, path).await?;
    let sheet = sheet.to_string();
    let count = rows.len();
    let changed = blocking(move || crate::office_edit::xlsx_add_rows(&bytes, &sheet, &rows).map_err(Stop::Failed)).await?;
    let version = overwrite_bytes(state, key, &found, changed).await?;
    after_write(state, key, "agent-append", &found.rel);
    done(json!({ "path": found.rel, "added": count }), json!({ "kind": "version", "path": found.rel, "version": version }))
}

async fn add_paragraphs(state: &Arc<AppState>, key: &AgentKey, path: &str, paragraphs: &[String], style: Option<&str>) -> Result<Done, Stop> {
    let style = style.map(str::to_string);
    let paragraphs: Vec<String> = paragraphs.iter().map(|text| text.trim_end().to_string()).collect();
    if paragraphs.is_empty() || paragraphs.len() > 1000 {
        return failed("Give between 1 and 1000 paragraphs.");
    }
    let extension = path.rsplit_once('.').map(|(_, ext)| ext.to_ascii_lowercase()).unwrap_or_default();
    let (found, version) = match extension.as_str() {
        "docx" | "odt" => {
            let (found, bytes) = binary_file(state, key, path).await?;
            let list = paragraphs.clone();
            let changed = blocking(move || {
                if extension == "docx" { crate::office_edit::docx_add_paragraphs(&bytes, &list, style.as_deref()) } else { crate::office_edit::odt_add_paragraphs(&bytes, &list, style.as_deref()) }.map_err(Stop::Failed)
            })
            .await?;
            let version = overwrite_bytes(state, key, &found, changed).await?;
            (found, version)
        }
        "txt" | "md" | "markdown" | "text" => {
            let (found, mut body) = text_file(state, key, path).await?;
            if !body.is_empty() && !body.ends_with('\n') {
                body.push('\n');
            }
            if !body.is_empty() {
                body.push('\n');
            }
            body.push_str(&paragraphs.join("\n\n"));
            body.push('\n');
            let version = overwrite(state, key, &found, body).await?;
            (found, version)
        }
        _ => return failed("Paragraphs can be added to docx, odt, text and Markdown files."),
    };
    after_write(state, key, "agent-edit", &found.rel);
    done(json!({ "path": found.rel, "added": paragraphs.len() }), json!({ "kind": "version", "path": found.rel, "version": version }))
}

/// An upload's bytes from its base64, within the key's largest upload.
pub(crate) fn decode_upload(key: &AgentKey, encoded: &str) -> Result<Vec<u8>, Stop> {
    if let Some(mb) = key.upload_mb {
        if encoded.len() > (mb as usize).saturating_mul(1024 * 1024).div_ceil(3).saturating_mul(4) + 8 {
            return failed(&format!("That file is too large for this key ({mb} MB at most)."));
        }
    }
    let compact: String = encoded.chars().filter(|c| !c.is_whitespace()).collect();
    crate::http::base64_decode(&compact).map_err(|()| Stop::Failed("That is not base64.".to_string()))
}

async fn upload_file(state: &Arc<AppState>, key: &AgentKey, folder: &str, name: &str, encoded: &str, replace: bool) -> Result<Done, Stop> {
    let name = name.trim();
    if name.is_empty() || name.starts_with('.') || name.contains('/') || name.contains('\\') {
        return failed("Give the file a name that does not start with a dot.");
    }
    if !key.allows_name(name) {
        return failed("This key can only make files with certain extensions.");
    }
    let bytes = decode_upload(key, encoded)?;
    let place = allowed(state, key, folder).await?;
    if !place.full.is_dir() {
        return failed("Upload it into a folder.");
    }
    let rel = if place.rel.is_empty() { name.to_string() } else { format!("{}/{name}", place.rel) };
    let target = place.full.join(name);
    if replace && target.is_file() {
        let found = Read { found: allowed(state, key, &rel).await?, seen: None, encoding: None };
        let version = overwrite_bytes(state, key, &found, bytes).await?;
        after_write(state, key, "agent-upload", &found.rel);
        return done(json!({ "path": found.rel, "replaced": true }), json!({ "kind": "version", "path": found.rel, "version": version }));
    }
    let (dir, file_name) = (place.full.clone(), name.to_string());
    let saved = blocking(move || {
        // A name already taken gets a number: "report 2.pdf".
        let (stem, extension) = file_name.rsplit_once('.').map_or((file_name.clone(), String::new()), |(stem, ext)| (stem.to_string(), format!(".{ext}")));
        let mut candidate = dir.join(&file_name);
        let mut n = 2;
        while candidate.exists() || candidate.is_symlink() {
            candidate = dir.join(format!("{stem} {n}{extension}"));
            n += 1;
        }
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&candidate).map_err(|_| Stop::Failed("Could not save the file.".to_string()))?;
        file.write_all(&bytes).map_err(|_| Stop::Failed("Could not save the file.".to_string()))?;
        Ok(candidate.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_default())
    })
    .await?;
    let rel = if place.rel.is_empty() { saved } else { format!("{}/{saved}", place.rel) };
    after_write(state, key, "agent-upload", &rel);
    done(json!({ "path": rel, "replaced": false }), json!({ "kind": "created", "path": rel }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_are_quoted_only_where_needed() {
        let row = [json!("plain"), json!("a, b"), json!("say \"hi\""), json!(12.5), json!(null), json!(true)];
        assert_eq!(delimited(&row, ','), "plain,\"a, b\",\"say \"\"hi\"\"\",12.5,,true");
        assert_eq!(delimited(&row, '\t'), "plain\ta, b\t\"say \"\"hi\"\"\"\t12.5\t\ttrue");
    }
}

#[cfg(test)]
mod replace_tests {
    use super::*;

    #[test]
    fn files_are_replaced_whole_and_not_over_a_newer_save() {
        let dir = std::env::temp_dir().join(format!("ownnas-replace-{}-{}", std::process::id(), rand::random::<u32>()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("notes.txt");
        std::fs::write(&file, "first").unwrap();
        #[cfg(unix)]
        std::fs::set_permissions(&file, std::os::unix::fs::PermissionsExt::from_mode(0o640)).unwrap();
        let seen = fingerprint(b"first");
        #[cfg(unix)]
        let before = std::os::unix::fs::MetadataExt::ino(&std::fs::metadata(&file).unwrap());
        replace_file(&file, b"second", Some(seen)).unwrap_or_else(|_| panic!("replaced"));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "second");
        #[cfg(unix)]
        {
            let meta = std::fs::metadata(&file).unwrap();
            assert_ne!(std::os::unix::fs::MetadataExt::ino(&meta), before, "a new file renamed into place, not the old one written over");
            assert_eq!(std::os::unix::fs::PermissionsExt::mode(&meta.permissions()) & 0o777, 0o640, "its permissions kept");
        }
        // Saved meanwhile from somewhere else: refused, and the newer save stays.
        let Err(Stop::Failed(message)) = replace_file(&file, b"third", Some(seen)) else { panic!("refused") };
        assert!(message.contains("changed while you were working"), "{message}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "second");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "no temporary file left");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
