//! Kinds and records: folders and Markdown files that say what they are, so agents (and people)
//! can find things by what they are and not only by name or words.
//!
//! A *record* is a Markdown file whose front matter (the lines between `---` at its top) has a
//! `kind:`. A folder's `README.md` makes the folder the record; any other `.md` file is a record
//! of its own. Its other lines are its fields:
//!
//! ```text
//! ---
//! kind: Location
//! status: active
//! address: Via Roma 1, Milano
//! opened: 2021-04-01
//! ---
//! ```
//!
//! A *kind* is described once, in a Markdown file whose front matter has `defines:`, with the
//! fields its records have (and their types), the ones they must have, and the folders a record
//! folder should hold:
//!
//! ```text
//! ---
//! defines: Location
//! description: A place we run
//! fields:
//!   status: active | planned | closed
//!   address: text
//!   opened: date
//!   bays: number - wash bays
//! required: status, address
//! folders: Installed, Schematics, Licenses
//! ---
//! ```
//!
//! Everything stays in plain files, readable and changeable by people and any program. Nothing is
//! stored apart: the Markdown files the name index knows are read when asked about, and what was
//! read is remembered until the file changes.

use std::cmp::Ordering;
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;

use rusqlite::Connection;
use serde_json::{json, Map, Value};

/// Markdown files looked at, at most, in one go.
const MOST_FILES: usize = 50_000;
/// How much of the top of a file is read for its front matter.
const MOST_FRONT: usize = 64 * 1024;
/// How many days ahead a due date is told of, unless its kind says otherwise.
pub const NOTICE_DAYS: i64 = 30;
/// Names a field may have: a letter, then letters, digits, spaces, `_` and `-`.
const MOST_FIELD_NAME: usize = 40;

#[derive(Clone, Debug, PartialEq)]
pub enum FieldType {
    Text,
    Number,
    Date,
    YesNo,
    List,
    Link,
    Choice(Vec<String>),
}

impl FieldType {
    fn read(spec: &str) -> FieldType {
        if spec.contains('|') {
            return FieldType::Choice(spec.split('|').map(|one| one.trim().to_string()).filter(|one| !one.is_empty()).collect());
        }
        match spec.trim().to_lowercase().as_str() {
            "number" | "integer" | "decimal" | "amount" | "money" | "count" => FieldType::Number,
            "date" => FieldType::Date,
            "yes/no" | "yesno" | "boolean" | "bool" => FieldType::YesNo,
            "list" | "tags" => FieldType::List,
            "link" | "path" | "file" | "folder" => FieldType::Link,
            _ => FieldType::Text,
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            FieldType::Text => "text",
            FieldType::Number => "number",
            FieldType::Date => "date",
            FieldType::YesNo => "yes/no",
            FieldType::List => "list",
            FieldType::Link => "link",
            FieldType::Choice(_) => "choice",
        }
    }
}

#[derive(Clone, Debug)]
pub struct FieldDef {
    pub name: String,
    pub ty: FieldType,
    pub about: String,
}

#[derive(Clone, Debug)]
pub struct Kind {
    pub name: String,
    pub description: String,
    pub fields: Vec<FieldDef>,
    pub required: Vec<String>,
    /// Folders a record that is a folder should hold.
    pub folders: Vec<String>,
    /// Date fields that are deadlines (an expiry, the next service), and how many days ahead
    /// they are told of.
    pub due: Vec<String>,
    pub notice: i64,
    /// Records with one of these values (`status: closed`) have nothing due.
    pub done_when: Vec<(String, String)>,
    /// The Markdown file that describes it.
    pub defined_in: String,
}

impl Kind {
    pub fn field(&self, name: &str) -> Option<&FieldDef> {
        self.fields.iter().find(|field| field.name.eq_ignore_ascii_case(name))
    }

    pub fn to_json(&self) -> Value {
        let fields: Vec<Value> = self
            .fields
            .iter()
            .map(|field| {
                let mut shown = json!({ "name": field.name, "type": field.ty.name() });
                if let FieldType::Choice(choices) = &field.ty {
                    shown["choices"] = json!(choices);
                }
                if !field.about.is_empty() {
                    shown["about"] = json!(field.about);
                }
                if self.required.iter().any(|one| one.eq_ignore_ascii_case(&field.name)) {
                    shown["required"] = json!(true);
                }
                shown
            })
            .collect();
        let mut shown = json!({ "name": self.name, "definedIn": self.defined_in, "fields": fields });
        if !self.description.is_empty() {
            shown["description"] = json!(self.description);
        }
        if !self.folders.is_empty() {
            shown["folders"] = json!(self.folders);
        }
        if !self.due.is_empty() {
            shown["due"] = json!(self.due);
            shown["noticeDays"] = json!(self.notice);
            if !self.done_when.is_empty() {
                shown["doneWhen"] = json!(self.done_when.iter().map(|(field, value)| format!("{field}: {value}")).collect::<Vec<_>>());
            }
        }
        shown
    }
}

#[derive(Clone, Debug)]
pub struct Record {
    /// The folder (for a README.md) or the file the record is about.
    pub path: String,
    pub folder: bool,
    /// The Markdown file its fields are written in.
    pub source: String,
    pub kind: String,
    pub title: String,
    /// Its fields as written, but `kind` and `title`: text, or lists of text.
    pub fields: Map<String, Value>,
}

impl Record {
    /// A field's value as text (a list's items joined with commas); `None` when it has none.
    pub fn value(&self, name: &str) -> Option<String> {
        match name.to_lowercase().as_str() {
            "kind" => return Some(self.kind.clone()),
            "title" => return Some(self.title.clone()),
            "path" => return Some(self.path.clone()),
            _ => {}
        }
        let value = self.fields.iter().find(|(key, _)| key.eq_ignore_ascii_case(name)).map(|(_, value)| value)?;
        let text = match value {
            Value::Array(items) => items.iter().map(text_of).collect::<Vec<_>>().join(", "),
            other => text_of(other),
        };
        (!text.trim().is_empty()).then_some(text)
    }

    fn values(&self, name: &str) -> Vec<String> {
        match self.fields.iter().find(|(key, _)| key.eq_ignore_ascii_case(name)).map(|(_, value)| value) {
            Some(Value::Array(items)) => items.iter().map(text_of).filter(|one| !one.trim().is_empty()).collect(),
            _ => self.value(name).into_iter().collect(),
        }
    }

    pub fn to_json(&self) -> Value {
        json!({ "path": self.path, "folder": self.folder, "kind": self.kind, "title": self.title, "fields": self.fields, "file": self.source })
    }
}

fn text_of(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

// ---- Front matter ----------------------------------------------------------------------------

/// The front matter at the top of a Markdown text (the lines between its first two `---`), and
/// where the rest of the text starts.
pub fn split_front(text: &str) -> Option<(&str, usize)> {
    let start = if text.starts_with('\u{feff}') { '\u{feff}'.len_utf8() } else { 0 };
    let rest = &text[start..];
    let first_end = rest.find('\n')?;
    if rest[..first_end].trim_end() != "---" {
        return None;
    }
    let mut pos = first_end + 1;
    while pos <= rest.len() {
        let end = rest[pos..].find('\n').map_or(rest.len(), |at| pos + at);
        let line = rest[pos..end].trim_end();
        if line == "---" || line == "..." {
            let body = if end < rest.len() { end + 1 } else { end };
            return Some((&rest[first_end + 1..pos], start + body));
        }
        if end >= rest.len() {
            break;
        }
        pos = end + 1;
    }
    None
}

/// A top-level `key: value` line: its key and what follows the colon.
fn split_key(line: &str) -> Option<(String, &str)> {
    if line.starts_with(' ') || line.starts_with('\t') || line.starts_with('-') || line.starts_with('#') {
        return None;
    }
    let (key, rest) = if let Some(quote @ ('"' | '\'')) = line.chars().next() {
        let close = line[1..].find(quote)? + 1;
        let rest = line[close + 1..].trim_start().strip_prefix(':')?;
        (line[1..close].to_string(), rest)
    } else {
        let colon = line.char_indices().find(|(at, ch)| *ch == ':' && line[at + 1..].chars().next().is_none_or(char::is_whitespace))?.0;
        (line[..colon].trim().to_string(), &line[colon + 1..])
    };
    (!key.is_empty()).then_some((key, rest))
}

/// Reads front matter written in the simple YAML people write by hand: `key: value`, lists as
/// `[a, b]` or as `- a` lines below the key, and one level of `key:` with `sub: value` lines below
/// it. Every value is kept as text.
pub fn parse_front(front: &str) -> Map<String, Value> {
    let lines: Vec<&str> = front.lines().collect();
    let mut map = Map::new();
    let mut at = 0;
    while at < lines.len() {
        let Some((key, value)) = split_key(lines[at]) else {
            at += 1;
            continue;
        };
        at += 1;
        let below_start = at;
        while at < lines.len() && (lines[at].trim().is_empty() || lines[at].starts_with(' ') || lines[at].starts_with('\t') || lines[at].starts_with('-')) {
            at += 1;
        }
        let below: Vec<&str> = lines[below_start..at].iter().copied().filter(|line| !line.trim().is_empty() && !line.trim_start().starts_with('#')).collect();
        let value = value.trim();
        let parsed = if value == "|" || value == ">" || value == "|-" || value == ">-" {
            let joiner = if value.starts_with('|') { "\n" } else { " " };
            Value::String(below.iter().map(|line| line.trim()).collect::<Vec<_>>().join(joiner))
        } else if !value.is_empty() && !value.starts_with('#') {
            scalar(value)
        } else if below.iter().all(|line| line.trim_start().starts_with("- ") || line.trim() == "-") && !below.is_empty() {
            Value::Array(below.iter().map(|line| scalar(line.trim_start().trim_start_matches('-').trim())).collect())
        } else if !below.is_empty() {
            let mut inner = Map::new();
            for line in &below {
                let trimmed = line.trim_start();
                if let Some((sub, rest)) = split_key(trimmed) {
                    inner.insert(sub, scalar(rest.trim()));
                } else if let Some(item) = trimmed.strip_prefix("- ") {
                    // A list of names below a key that holds a map (fields: - address).
                    inner.insert(text_of(&scalar(item.trim())), Value::String(String::new()));
                }
            }
            Value::Object(inner)
        } else {
            Value::Null
        };
        map.insert(key, parsed);
    }
    map
}

/// One value: quoted text, a `[list]`, or plain text with any ` #comment` taken off.
fn scalar(text: &str) -> Value {
    let text = text.trim();
    if text.starts_with('[') && text.ends_with(']') {
        return Value::Array(split_items(&text[1..text.len() - 1]).iter().map(|item| unquote(item)).filter(|item| !item.is_empty()).map(Value::String).collect());
    }
    if text == "~" || text == "null" {
        return Value::Null;
    }
    if text.starts_with('"') || text.starts_with('\'') {
        return Value::String(unquote(text));
    }
    let plain = text.find(" #").map_or(text, |at| &text[..at]).trim();
    Value::String(plain.to_string())
}

fn unquote(text: &str) -> String {
    let text = text.trim();
    if text.len() >= 2 && text.starts_with('"') && text.ends_with('"') {
        if let Ok(Value::String(read)) = serde_json::from_str::<Value>(text) {
            return read;
        }
        return text[1..text.len() - 1].to_string();
    }
    if text.len() >= 2 && text.starts_with('\'') && text.ends_with('\'') {
        return text[1..text.len() - 1].replace("''", "'");
    }
    text.to_string()
}

/// The items of an inline list, split at commas outside quotes.
fn split_items(inner: &str) -> Vec<String> {
    let (mut items, mut current, mut quote) = (Vec::new(), String::new(), None);
    for ch in inner.chars() {
        match (ch, quote) {
            ('"' | '\'', None) => {
                quote = Some(ch);
                current.push(ch);
            }
            (c, Some(open)) if c == open => {
                quote = None;
                current.push(ch);
            }
            (',', None) => items.push(std::mem::take(&mut current)),
            _ => current.push(ch),
        }
    }
    items.push(current);
    items.into_iter().map(|item| item.trim().to_string()).collect()
}

/// A list written as `[a, b]`, or as text with commas.
fn names(value: Option<&Value>) -> Vec<String> {
    match value {
        Some(Value::Array(items)) => items.iter().map(text_of).map(|one| one.trim().to_string()).filter(|one| !one.is_empty()).collect(),
        Some(Value::String(text)) => text.split(',').map(|one| one.trim().to_string()).filter(|one| !one.is_empty()).collect(),
        _ => Vec::new(),
    }
}

/// Text as YAML writes it: plain when that reads back the same, else in double quotes.
fn yaml_text(text: &str) -> String {
    let plain = !text.is_empty()
        && text.trim() == text
        && !text.contains(": ")
        && !text.contains(" #")
        && !text.contains('\n')
        && !text.ends_with(':')
        && !text.starts_with(|ch: char| "-?:,[]{}#&*!|>'\"%@`".contains(ch))
        && !matches!(text, "~" | "null");
    if plain {
        text.to_string()
    } else {
        serde_json::to_string(text).unwrap_or_default()
    }
}

fn yaml_value(value: &Value) -> String {
    match value {
        Value::Array(items) => {
            let items: Vec<String> = items
                .iter()
                .map(|item| {
                    let text = text_of(item);
                    if text.contains(',') || text.contains(']') { serde_json::to_string(&text).unwrap_or_default() } else { yaml_text(&text) }
                })
                .collect();
            format!("[{}]", items.join(", "))
        }
        other => yaml_text(&text_of(other)),
    }
}

/// `text` with its front matter changed: each named key set to its value, or taken out for
/// `None`. Other lines, and the rest of the text, stay as they were. A text without front
/// matter gets some at its top.
pub fn set_front(text: &str, changes: &[(String, Option<Value>)]) -> String {
    let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let bom = if text.starts_with('\u{feff}') { "\u{feff}" } else { "" };
    let (mut lines, body): (Vec<String>, &str) = match split_front(text) {
        Some((front, body)) => (front.lines().map(str::to_string).collect(), &text[body..]),
        None => (Vec::new(), &text[bom.len()..]),
    };
    for (key, value) in changes {
        // Where the key's lines are: its own, and those indented below it.
        let start = lines.iter().position(|line| split_key(line).is_some_and(|(found, _)| found.eq_ignore_ascii_case(key)));
        let span = start.map(|start| {
            let mut end = start + 1;
            while end < lines.len() && (lines[end].starts_with(' ') || lines[end].starts_with('\t') || lines[end].starts_with('-') || lines[end].trim().is_empty()) {
                end += 1;
            }
            // Blank lines at the end belong to what follows.
            while end > start + 1 && lines[end - 1].trim().is_empty() {
                end -= 1;
            }
            (start, end)
        });
        let written = value.as_ref().map(|value| {
            let name = start.and_then(|at| split_key(&lines[at]).map(|(found, _)| found)).unwrap_or_else(|| key.clone());
            let name = if split_key(&format!("{name}: x")).is_some_and(|(read, _)| read == name) { name } else { serde_json::to_string(&name).unwrap_or_default() };
            format!("{name}: {}", yaml_value(value))
        });
        match (span, written) {
            (Some((start, end)), Some(line)) => {
                lines.splice(start..end, [line]);
            }
            (Some((start, end)), None) => {
                lines.drain(start..end);
            }
            (None, Some(line)) => {
                // After the last line that holds something.
                let at = lines.iter().rposition(|line| !line.trim().is_empty()).map_or(0, |at| at + 1);
                lines.insert(at, line);
            }
            (None, None) => {}
        }
    }
    let mut out = format!("{bom}---{eol}");
    for line in &lines {
        out += line;
        out += eol;
    }
    out += "---";
    out += eol;
    out += body;
    out
}

// ---- Kinds and records from files ------------------------------------------------------------

#[derive(Clone, Debug)]
enum Parsed {
    Nothing,
    Kind(Kind),
    Record(Record),
}

fn read_kind(map: &Map<String, Value>, rel: &str) -> Option<Kind> {
    let name = text_of(map.iter().find(|(key, _)| key.eq_ignore_ascii_case("defines"))?.1).trim().to_string();
    if name.is_empty() {
        return None;
    }
    let get = |wanted: &str| map.iter().find(|(key, _)| key.eq_ignore_ascii_case(wanted)).map(|(_, value)| value);
    let fields = match get("fields") {
        Some(Value::Object(fields)) => fields
            .iter()
            .filter(|(name, _)| valid_field_name(name))
            .map(|(name, spec)| {
                let spec = text_of(spec);
                let (ty, about) = match [" — ", " -- ", " - "].iter().filter_map(|mark| spec.find(mark).map(|at| (at, mark.len()))).min() {
                    Some((at, len)) => (spec[..at].to_string(), spec[at + len..].trim().to_string()),
                    None => (spec.clone(), String::new()),
                };
                FieldDef { name: name.clone(), ty: FieldType::read(&ty), about }
            })
            .collect(),
        other => names(other).into_iter().filter(|name| valid_field_name(name)).map(|name| FieldDef { name, ty: FieldType::Text, about: String::new() }).collect(),
    };
    Some(Kind {
        name,
        description: get("description").map(text_of).unwrap_or_default().trim().to_string(),
        fields,
        required: names(get("required")),
        folders: names(get("folders")),
        due: names(get("due")),
        notice: get("notice").and_then(|value| text_of(value).trim().trim_end_matches("days").trim().parse::<i64>().ok()).filter(|days| (0..=3660).contains(days)).unwrap_or(NOTICE_DAYS),
        done_when: names(get("done when").or_else(|| get("done_when")))
            .iter()
            .filter_map(|pair| pair.split_once(['=', ':']).map(|(field, value)| (field.trim().to_string(), value.trim().to_string())))
            .filter(|(field, value)| !field.is_empty() && !value.is_empty())
            .collect(),
        defined_in: rel.to_string(),
    })
}

fn read_record(map: &Map<String, Value>, rel: &str) -> Option<Record> {
    let kind = map.iter().find(|(key, _)| key.eq_ignore_ascii_case("kind")).map(|(_, value)| match value {
        Value::Array(items) => items.first().map(text_of).unwrap_or_default(),
        other => text_of(other),
    })?;
    let kind = kind.trim().to_string();
    if kind.is_empty() {
        return None;
    }
    let (path, folder) = record_place(rel);
    let named = path.rsplit('/').next().unwrap_or(&path).to_string();
    let named = if folder { named } else { named.rsplit_once('.').map_or(named.clone(), |(stem, _)| stem.to_string()) };
    let title = map.iter().find(|(key, _)| key.eq_ignore_ascii_case("title")).map(|(_, value)| text_of(value).trim().to_string()).filter(|title| !title.is_empty()).unwrap_or(named);
    let fields = map
        .iter()
        .filter(|(key, value)| !key.eq_ignore_ascii_case("kind") && !key.eq_ignore_ascii_case("title") && !value.is_null() && !value.is_object())
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    Some(Record { path, folder, source: rel.to_string(), kind, title, fields })
}

/// Whether a Markdown file speaks for its folder.
pub fn is_readme(name: &str) -> bool {
    name.eq_ignore_ascii_case("README.md")
}

fn is_markdown(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".md") || lower.ends_with(".markdown")
}

/// What a record in this Markdown file is about: its folder for a README.md, else the file.
fn record_place(rel: &str) -> (String, bool) {
    let (parent, name) = rel.rsplit_once('/').unwrap_or(("", rel));
    if is_readme(name) {
        (parent.to_string(), true)
    } else {
        (rel.to_string(), false)
    }
}

pub fn valid_field_name(name: &str) -> bool {
    let mut chars = name.chars();
    name.chars().count() <= MOST_FIELD_NAME
        && chars.next().is_some_and(char::is_alphabetic)
        && chars.all(|ch| ch.is_alphanumeric() || matches!(ch, ' ' | '_' | '-'))
        && name.trim() == name
}

struct Seen {
    modified: Option<SystemTime>,
    len: u64,
    parsed: Parsed,
}

fn cache() -> &'static Mutex<HashMap<PathBuf, Seen>> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, Seen>>> = OnceLock::new();
    CACHE.get_or_init(Default::default)
}

/// Markdown files written lately by OwnNAS itself, which the name index may not have yet.
fn recent() -> &'static Mutex<BTreeSet<String>> {
    static RECENT: OnceLock<Mutex<BTreeSet<String>>> = OnceLock::new();
    RECENT.get_or_init(Default::default)
}

/// Tells that a Markdown file was written, so it is read at once, before the next scan.
pub fn note_written(rel: &str) {
    let mut recent = recent().lock().unwrap_or_else(|err| err.into_inner());
    if recent.len() < 10_000 {
        recent.insert(rel.to_string());
    }
}

fn read_file(root: &Path, rel: &str) -> Parsed {
    let full = root.join(rel);
    let Ok(meta) = std::fs::metadata(&full) else { return Parsed::Nothing };
    if !meta.is_file() {
        return Parsed::Nothing;
    }
    let modified = meta.modified().ok();
    {
        let cache = cache().lock().unwrap_or_else(|err| err.into_inner());
        if let Some(seen) = cache.get(&full).filter(|seen| seen.modified == modified && seen.len == meta.len()) {
            return seen.parsed.clone();
        }
    }
    let parsed = read_top(&full)
        .and_then(|top| {
            let (front, body) = split_front(&top)?;
            let map = parse_front(front);
            read_kind(&map, rel).map(Parsed::Kind).or_else(|| {
                let mut record = read_record(&map, rel)?;
                // Without a title field, its first heading names it, as people read it.
                if !map.keys().any(|key| key.eq_ignore_ascii_case("title")) {
                    if let Some(heading) = first_heading(&top[body..]) {
                        record.title = heading;
                    }
                }
                Some(Parsed::Record(record))
            })
        })
        .unwrap_or(Parsed::Nothing);
    let mut cache = cache().lock().unwrap_or_else(|err| err.into_inner());
    if cache.len() > 200_000 {
        cache.clear();
    }
    cache.insert(full, Seen { modified, len: meta.len(), parsed: parsed.clone() });
    parsed
}

/// The text of the first `# ` heading, before anything but blank lines and other headings.
fn first_heading(body: &str) -> Option<String> {
    body.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .and_then(|line| line.strip_prefix("# "))
        .map(|heading| heading.trim().trim_end_matches('#').trim().to_string())
        .filter(|heading| !heading.is_empty())
}

fn read_top(full: &Path) -> Option<String> {
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(full).ok()?.take(MOST_FRONT as u64).read_to_end(&mut bytes).ok()?;
    let text = String::from_utf8_lossy(&bytes).to_string();
    // A file that does not start with front matter is not looked at further.
    let front = text.strip_prefix('\u{feff}').unwrap_or(&text).starts_with("---");
    front.then_some(text)
}

/// The record a folder's README.md holds, if any (`folder` is a library path).
pub fn folder_record(root: &Path, folder: &str) -> Option<Record> {
    let dir = root.join(folder);
    let name = std::fs::read_dir(&dir).ok()?.filter_map(Result::ok).map(|entry| entry.file_name().to_string_lossy().to_string()).find(|name| is_readme(name))?;
    let rel = if folder.is_empty() { name } else { format!("{folder}/{name}") };
    match read_file(root, &rel) {
        Parsed::Record(record) => Some(record),
        _ => None,
    }
}

/// The Markdown files the name index knows (inside `scope`, a library path; "" for all).
pub fn markdown_files(conn: &Connection, scope: &str) -> Result<(Vec<String>, bool), String> {
    let mut sql = String::from("SELECT path FROM file_index WHERE dir = 0 AND (substr(name_lower, -3) = '.md' OR substr(name_lower, -9) = '.markdown')");
    let mut args: Vec<String> = Vec::new();
    if !scope.is_empty() {
        sql += " AND path >= ?1 AND path < ?2";
        args.push(format!("{scope}/"));
        args.push(format!("{scope}0"));
    }
    sql += &format!(" ORDER BY path LIMIT {}", MOST_FILES + 1);
    let mut stmt = conn.prepare(&sql).map_err(|err| err.to_string())?;
    let mut paths: Vec<String> = stmt.query_map(rusqlite::params_from_iter(args.iter()), |row| row.get(0)).map_err(|err| err.to_string())?.filter_map(Result::ok).collect();
    let more = paths.len() > MOST_FILES;
    paths.truncate(MOST_FILES);
    Ok((paths, more))
}

pub struct Library {
    pub kinds: Vec<Kind>,
    pub records: Vec<Record>,
    /// Kinds described in more than one file: the name and the files after the first.
    pub twice: Vec<(String, String)>,
    /// Not every Markdown file was looked at.
    pub more: bool,
}

impl Library {
    pub fn kind(&self, name: &str) -> Option<&Kind> {
        self.kinds.iter().find(|kind| kind.name.eq_ignore_ascii_case(name))
    }

    /// What is wrong with or missing from a record, by its kind.
    pub fn problems(&self, root: &Path, record: &Record) -> Vec<String> {
        let Some(kind) = self.kind(&record.kind) else {
            return vec![format!("Its kind, {}, is not described: describe it in a Markdown file whose front matter has defines: {}.", record.kind, record.kind)];
        };
        let mut problems = Vec::new();
        for name in &kind.required {
            if record.value(name).is_none() {
                problems.push(format!("{name} is missing."));
            }
        }
        for (name, value) in &record.fields {
            let Some(field) = kind.field(name) else { continue };
            let items = match value {
                Value::Array(items) => items.iter().map(text_of).collect(),
                other => vec![text_of(other)],
            };
            for item in items.iter().filter(|item| !item.trim().is_empty()) {
                if let Err(why) = check_value(root, field, item) {
                    problems.push(why);
                } else if field.ty == FieldType::Link && self.resolve(root, item).is_none() {
                    problems.push(format!("{} points to {}, which is not in the library.", field.name, item.trim()));
                }
            }
        }
        if record.folder {
            let held: Vec<String> = std::fs::read_dir(root.join(&record.path))
                .map(|entries| entries.filter_map(Result::ok).filter(|entry| entry.path().is_dir()).map(|entry| entry.file_name().to_string_lossy().to_string()).collect())
                .unwrap_or_default();
            for wanted in &kind.folders {
                if !held.iter().any(|name| name.eq_ignore_ascii_case(wanted)) {
                    problems.push(format!("It has no {wanted} folder."));
                }
            }
        }
        problems
    }
}

/// Reads every kind and record among `files` that `reaches` allows.
pub fn gather(root: &Path, files: Vec<String>, more: bool, reaches: &dyn Fn(&str) -> bool) -> Library {
    let mut files = files;
    {
        let recent = recent().lock().unwrap_or_else(|err| err.into_inner());
        files.extend(recent.iter().cloned());
    }
    files.sort();
    files.dedup();
    let (mut kinds, mut records, mut twice): (Vec<Kind>, Vec<Record>, Vec<(String, String)>) = Default::default();
    for rel in files {
        let name = rel.rsplit('/').next().unwrap_or(&rel);
        if !is_markdown(name) || name.starts_with('.') || !reaches(&rel) {
            continue;
        }
        match read_file(root, &rel) {
            Parsed::Kind(kind) => {
                if kinds.iter().any(|known: &Kind| known.name.eq_ignore_ascii_case(&kind.name)) {
                    twice.push((kind.name, rel));
                } else {
                    kinds.push(kind);
                }
            }
            Parsed::Record(record) => records.push(record),
            Parsed::Nothing => {}
        }
    }
    Library { kinds, records, twice, more }
}

/// Whether a value fits its field; why not, if it does not.
pub fn check_value(root: &Path, field: &FieldDef, value: &str) -> Result<(), String> {
    let value = value.trim();
    let name = &field.name;
    match &field.ty {
        FieldType::Number if number(value).is_none() => Err(format!("{name} should be a number, not \u{201c}{value}\u{201d}.")),
        FieldType::Date if !is_date(value) => Err(format!("{name} should be a date written as 2024-03-31 (or 2024-03, or 2024), not \u{201c}{value}\u{201d}.")),
        FieldType::YesNo if yes_no(value).is_none() => Err(format!("{name} should be yes or no, not \u{201c}{value}\u{201d}.")),
        FieldType::Choice(choices) if !choices.iter().any(|choice| choice.eq_ignore_ascii_case(value)) => Err(format!("{name} should be one of {}, not \u{201c}{value}\u{201d}.", choices.join(", "))),
        // A link by name ([[Rome]]) is found among the records; a path must be there.
        FieldType::Link if link_target(value).is_none_or(|rel| rel.contains('/') && !root.join(rel).exists()) => Err(format!("{name} points to {value}, which is not in the library.")),
        _ => Ok(()),
    }
}

/// A value as its field keeps it: yes or no, a choice as the kind spells it.
pub fn tidy_value(field: &FieldDef, value: &str) -> String {
    let value = value.trim();
    match &field.ty {
        FieldType::YesNo => match yes_no(value) {
            Some(true) => "yes".into(),
            Some(false) => "no".into(),
            None => value.into(),
        },
        FieldType::Choice(choices) => choices.iter().find(|choice| choice.eq_ignore_ascii_case(value)).cloned().unwrap_or_else(|| value.into()),
        // A path is kept as a path; a name keeps its brackets, so it reads as a link.
        FieldType::Link => match link_target(value) {
            Some(rel) if rel.contains('/') => rel.to_string(),
            Some(named) => format!("[[{named}]]"),
            None => value.to_string(),
        },
        _ => value.to_string(),
    }
}

/// A link's library path: as written, or inside `[[ ]]`, without a leading `/`.
fn link_target(value: &str) -> Option<&str> {
    let value = value.trim();
    let value = value.strip_prefix("[[").and_then(|inner| inner.strip_suffix("]]")).unwrap_or(value);
    let value = value.trim().trim_start_matches('/');
    (!value.is_empty() && !value.split('/').any(|part| part == ".." || part.is_empty())).then_some(value)
}

fn number(value: &str) -> Option<f64> {
    let cleaned: String = value.chars().filter(|ch| !matches!(ch, '_' | ' ' | '\u{a0}')).collect();
    cleaned.parse::<f64>().ok().filter(|number| number.is_finite())
}

fn yes_no(value: &str) -> Option<bool> {
    match value.trim().to_lowercase().as_str() {
        "yes" | "true" | "y" | "1" => Some(true),
        "no" | "false" | "n" | "0" => Some(false),
        _ => None,
    }
}

fn is_date(value: &str) -> bool {
    let parts: Vec<&str> = value.split('-').collect();
    let digits = |part: &str, len: usize| part.len() == len && part.chars().all(|ch| ch.is_ascii_digit());
    match parts.as_slice() {
        [year] => digits(year, 4),
        [year, month] => digits(year, 4) && digits(month, 2) && (1..=12).contains(&month.parse::<u32>().unwrap_or(0)),
        [year, month, day] => {
            digits(year, 4) && digits(month, 2) && digits(day, 2) && {
                let (y, m, d) = (year.parse::<i32>().unwrap_or(0), month.parse::<u32>().unwrap_or(0), day.parse::<u32>().unwrap_or(0));
                chrono::NaiveDate::from_ymd_opt(y, m, d).is_some()
            }
        }
        _ => false,
    }
}

// ---- Links between records ------------------------------------------------------------------

/// A link from a record's field to a place in the library.
pub struct Link<'a> {
    pub from: &'a Record,
    pub field: String,
    pub written: String,
    /// Where it leads (a folder for a folder's README.md), or `None` when it leads nowhere.
    pub to: Option<String>,
}

impl Link<'_> {
    /// The link from the side it leaves.
    pub fn outgoing_json(&self, library: &Library) -> Value {
        let mut shown = json!({ "field": self.field, "written": self.written });
        match &self.to {
            Some(to) => {
                shown["path"] = json!(to);
                if let Some(record) = library.record_at(to) {
                    shown["title"] = json!(record.title);
                    shown["kind"] = json!(record.kind);
                }
            }
            None => shown["missing"] = json!(true),
        }
        shown
    }

    /// The link from the side it reaches.
    pub fn incoming_json(&self) -> Value {
        json!({ "path": self.from.path, "folder": self.from.folder, "title": self.from.title, "kind": self.from.kind, "field": self.field })
    }
}

/// Where a path leads, as records are kept: a folder for its README.md.
fn record_path(rel: &str) -> String {
    let rel = rel.trim_matches('/');
    match rel.rsplit_once('/') {
        Some((parent, name)) if is_readme(name) => parent.to_string(),
        None if is_readme(rel) => String::new(),
        _ => rel.to_string(),
    }
}

impl Library {
    /// The record about a path (a folder, or a Markdown file).
    pub fn record_at(&self, path: &str) -> Option<&Record> {
        let path = record_path(path);
        self.records.iter().find(|record| record.path == path)
    }

    /// Where a link's value leads: a path in the library that is there, or a record whose title
    /// or name it is ([[Rome]]), when only one has it.
    pub fn resolve(&self, root: &Path, value: &str) -> Option<String> {
        let target = link_target(value)?;
        if target.contains('/') || root.join(target).exists() {
            return root.join(target).exists().then(|| record_path(target));
        }
        let named = |record: &&Record| {
            let name = record.path.rsplit('/').next().unwrap_or(&record.path);
            let stem = if record.folder { name } else { name.rsplit_once('.').map_or(name, |(stem, _)| stem) };
            record.title.eq_ignore_ascii_case(target) || stem.eq_ignore_ascii_case(target)
        };
        let mut found = self.records.iter().filter(named);
        let first = found.next()?;
        found.next().is_none().then(|| first.path.clone())
    }

    /// A record's links: its fields of a link type, and any value written as `[[…]]`.
    pub fn links_from<'a>(&'a self, root: &Path, record: &'a Record) -> Vec<Link<'a>> {
        let kind = self.kind(&record.kind);
        let mut links = Vec::new();
        for (name, value) in &record.fields {
            let typed = kind.and_then(|kind| kind.field(name)).is_some_and(|field| field.ty == FieldType::Link);
            let items: Vec<String> = match value {
                Value::Array(items) => items.iter().map(text_of).collect(),
                other => vec![text_of(other)],
            };
            for item in items {
                let written = item.trim();
                let bracketed = written.starts_with("[[") && written.ends_with("]]");
                if written.is_empty() || !(typed || bracketed) {
                    continue;
                }
                links.push(Link { from: record, field: name.clone(), written: written.to_string(), to: self.resolve(root, written) });
            }
        }
        links
    }

    /// The links that lead to a path (a folder or file; a folder's README.md counts as the
    /// folder), from every record.
    pub fn links_to(&self, root: &Path, path: &str) -> Vec<Link<'_>> {
        let path = record_path(path);
        self.records.iter().flat_map(|record| self.links_from(root, record)).filter(|link| link.to.as_deref() == Some(path.as_str())).collect()
    }
}

// ---- Due dates ----------------------------------------------------------------------------

/// A deadline: a due field's date on a record.
pub struct Due<'a> {
    pub record: &'a Record,
    pub field: String,
    /// As written.
    pub written: String,
    pub date: chrono::NaiveDate,
    /// Days from today: below 0 when it has passed.
    pub days: i64,
}

impl Due<'_> {
    pub fn to_json(&self) -> Value {
        json!({ "path": self.record.path, "folder": self.record.folder, "kind": self.record.kind, "title": self.record.title, "field": self.field, "date": self.written, "days": self.days, "overdue": self.days < 0 })
    }
}

/// The day a due date falls on: the day given, or the last day of a month or year given alone.
pub fn due_day(value: &str) -> Option<chrono::NaiveDate> {
    let value = value.trim();
    if !is_date(value) {
        return None;
    }
    let parts: Vec<u32> = value.split('-').filter_map(|part| part.parse().ok()).collect();
    match parts.as_slice() {
        [year] => chrono::NaiveDate::from_ymd_opt(*year as i32, 12, 31),
        [year, month] => {
            let next = if *month == 12 { chrono::NaiveDate::from_ymd_opt(*year as i32 + 1, 1, 1) } else { chrono::NaiveDate::from_ymd_opt(*year as i32, month + 1, 1) };
            next.and_then(|day| day.pred_opt())
        }
        [year, month, day] => chrono::NaiveDate::from_ymd_opt(*year as i32, *month, *day),
        _ => None,
    }
}

impl Library {
    /// The deadlines that have passed or come within `within` days of `today` (each kind's own
    /// notice when `None`), soonest first. Records whose kind says they are done are left out.
    pub fn due(&self, today: chrono::NaiveDate, within: Option<i64>) -> Vec<Due<'_>> {
        let mut due = Vec::new();
        for record in &self.records {
            let Some(kind) = self.kind(&record.kind) else { continue };
            if kind.done_when.iter().any(|(field, value)| record.values(field).iter().any(|one| one.eq_ignore_ascii_case(value))) {
                continue;
            }
            let ahead = within.unwrap_or(kind.notice);
            for field in &kind.due {
                for written in record.values(field) {
                    let Some(date) = due_day(&written) else { continue };
                    let days = (date - today).num_days();
                    if days <= ahead {
                        let field = record.fields.keys().find(|key| key.eq_ignore_ascii_case(field)).cloned().unwrap_or_else(|| field.clone());
                        due.push(Due { record, field, written, date, days });
                    }
                }
            }
        }
        due.sort_by(|a, b| a.date.cmp(&b.date).then_with(|| a.record.path.cmp(&b.record.path)));
        due
    }
}

// ---- Finding records -------------------------------------------------------------------------

/// Orders two values: as numbers when both are, else as text without case (which orders dates
/// written as 2024-03-31 too).
fn compare(a: &str, b: &str) -> Ordering {
    match (number(a), number(b)) {
        (Some(x), Some(y)) => x.partial_cmp(&y).unwrap_or(Ordering::Equal),
        _ => a.to_lowercase().cmp(&b.to_lowercase()),
    }
}

/// Orders a value against a limit: as numbers when the limit is one (a value that is not, such
/// as "many", is neither above nor below it), else as text.
fn ordered(value: &str, limit: &str) -> Option<Ordering> {
    let (value, limit) = (value.trim(), limit.trim());
    if number(value).is_some() && number(limit).is_some() {
        return Some(compare(value, limit));
    }
    // A year is a date too: 2022 compares with 2021-04-01 as text does.
    if number(limit).is_some() && !is_date(limit) {
        return None;
    }
    Some(compare(value, limit))
}

/// One condition on a field, from `where`: a value it must have, or `{"above": 3}` and the like.
pub struct Condition {
    field: String,
    test: Test,
}

enum Test {
    Is(Vec<String>),
    Not(Vec<String>),
    Contains(String),
    Above(String, bool),
    Below(String, bool),
    Set(bool),
}

const TESTS: &str = "is, not, contains, above, below, from, to, after, before, in, set";

/// Reads `where`: `{"status": "active", "opened": {"after": "2020"}, "manager": {"set": true}}`.
pub fn conditions(value: Option<&Value>) -> Result<Vec<Condition>, String> {
    let Some(value) = value.filter(|value| !value.is_null()) else { return Ok(Vec::new()) };
    let Value::Object(map) = value else { return Err("where must be an object of field names and what they must hold, such as {\"status\": \"active\"}.".into()) };
    let mut out = Vec::new();
    for (field, wanted) in map {
        let texts = |value: &Value| -> Vec<String> {
            match value {
                Value::Array(items) => items.iter().map(text_of).collect(),
                Value::Bool(yes) => vec![if *yes { "yes".into() } else { "no".into() }],
                other => vec![text_of(other)],
            }
        };
        match wanted {
            Value::Object(tests) => {
                for (test, value) in tests {
                    let one = || texts(value).into_iter().next().unwrap_or_default();
                    let test = match test.to_lowercase().as_str() {
                        "is" | "in" | "equals" => Test::Is(texts(value)),
                        "not" => Test::Not(texts(value)),
                        "contains" => Test::Contains(one().to_lowercase()),
                        "above" | "after" => Test::Above(one(), false),
                        "from" => Test::Above(one(), true),
                        "below" | "before" => Test::Below(one(), false),
                        "to" => Test::Below(one(), true),
                        "set" => Test::Set(value.as_bool().unwrap_or(true)),
                        other => return Err(format!("\u{201c}{other}\u{201d} is not a test this knows. Use {TESTS}.")),
                    };
                    out.push(Condition { field: field.clone(), test });
                }
            }
            Value::Null => out.push(Condition { field: field.clone(), test: Test::Set(false) }),
            other => out.push(Condition { field: field.clone(), test: Test::Is(texts(other)) }),
        }
    }
    Ok(out)
}

impl Condition {
    pub fn holds(&self, record: &Record) -> bool {
        let values = record.values(&self.field);
        match &self.test {
            Test::Set(wanted) => values.is_empty() != *wanted,
            Test::Is(any) => values.iter().any(|value| any.iter().any(|one| compare(value, one) == Ordering::Equal)),
            Test::Not(none) => !values.iter().any(|value| none.iter().any(|one| compare(value, one) == Ordering::Equal)),
            Test::Contains(part) => values.iter().any(|value| value.to_lowercase().contains(part.as_str())),
            Test::Above(limit, equal) => values.iter().any(|value| match ordered(value, limit) {
                Some(Ordering::Greater) => true,
                Some(Ordering::Equal) => *equal,
                _ => false,
            }),
            Test::Below(limit, equal) => values.iter().any(|value| match ordered(value, limit) {
                Some(Ordering::Less) => true,
                Some(Ordering::Equal) => *equal,
                _ => false,
            }),
        }
    }
}

/// Whether every word is somewhere in the record: its title, path or fields.
pub fn has_words(record: &Record, words: &str) -> bool {
    let haystack = format!("{} {} {}", record.title, record.path, record.fields.values().map(|value| match value {
        Value::Array(items) => items.iter().map(text_of).collect::<Vec<_>>().join(" "),
        other => text_of(other),
    }).collect::<Vec<_>>().join(" "))
    .to_lowercase();
    words.to_lowercase().split_whitespace().all(|word| haystack.contains(word))
}

/// Sorts records by a field (`-field` for the other way), those without it last; by path when
/// no field is given.
pub fn sort(records: &mut [&Record], by: &str) {
    let by = by.trim();
    let (field, down) = match by.strip_prefix('-') {
        Some(field) => (field.trim(), true),
        None => (by, false),
    };
    if field.is_empty() {
        records.sort_by(|a, b| a.path.cmp(&b.path));
        return;
    }
    records.sort_by(|a, b| match (a.value(field), b.value(field)) {
        (Some(x), Some(y)) => {
            let order = compare(&x, &y);
            (if down { order.reverse() } else { order }).then_with(|| a.path.cmp(&b.path))
        }
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => a.path.cmp(&b.path),
    });
}

/// How to describe kinds and records, for an agent that finds none.
pub const HOW: &str = "Describe a kind once, in a Markdown file (in a folder such as _kinds) whose front matter has defines: and its fields, one per line below fields:, each with its type: text, number, date (2024-03-31), yes/no, list, link (a path in the library), or choices written as a | b | c; after the type, \" - \" and what the field is for. required: lists the fields a record must have, folders: the folders a record that is a folder should hold, due: the date fields that are deadlines (told of notice: days ahead, 30 by default; done when: status = closed leaves records out). Then a folder is a record when its README.md starts with front matter with kind: and its fields, and any other Markdown file is a record of its own the same way. set_fields writes them.";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_front_matter() {
        let text = "---\nkind: Location\ntitle: \"Rome: centre\"\nstatus: active # open\ntags: [wash, 'self, service']\nteam:\n  - Ana\n  - Bo\nnotes: |\n  one\n  two\n---\n# Rome\n";
        let (front, body) = split_front(text).unwrap();
        assert_eq!(&text[body..], "# Rome\n");
        let map = parse_front(front);
        assert_eq!(map["kind"], "Location");
        assert_eq!(map["title"], "Rome: centre");
        assert_eq!(map["status"], "active");
        assert_eq!(map["tags"], json!(["wash", "self, service"]));
        assert_eq!(map["team"], json!(["Ana", "Bo"]));
        assert_eq!(map["notes"], "one\ntwo");
        assert!(split_front("# no front\n").is_none());
        assert!(split_front("---\nopen: never closed\n").is_none());
        assert!(split_front("\u{feff}---\r\na: b\r\n---\r\nrest").is_some());
    }

    #[test]
    fn reads_a_kind() {
        let front = "defines: Location\ndescription: A place we run\nfields:\n  status: active | planned | closed\n  opened: date\n  bays: number - wash bays\n  manager: link\nrequired: status, opened\nfolders: [Licenses, Schematics]\n";
        let kind = read_kind(&parse_front(front), "_kinds/Location.md").unwrap();
        assert_eq!(kind.name, "Location");
        assert_eq!(kind.field("status").unwrap().ty, FieldType::Choice(vec!["active".into(), "planned".into(), "closed".into()]));
        assert_eq!(kind.field("Opened").unwrap().ty, FieldType::Date);
        let bays = kind.field("bays").unwrap();
        assert_eq!((bays.ty.clone(), bays.about.as_str()), (FieldType::Number, "wash bays"));
        assert_eq!(kind.required, ["status", "opened"]);
        assert_eq!(kind.folders, ["Licenses", "Schematics"]);
    }

    #[test]
    fn follows_links_both_ways() {
        let root = std::env::temp_dir().join(format!("ownnas-links-{}-{}", std::process::id(), rand::random::<u64>()));
        for folder in ["Places/Rome", "Places/Milan", "People", "Suppliers/Acme"] {
            std::fs::create_dir_all(root.join(folder)).unwrap();
        }
        let files = [
            ("_kinds/Machine.md", "---\ndefines: Machine\nfields:\n  site: link\n  serviced by: link\n---\n"),
            ("Places/Rome/README.md", "---\nkind: Location\ntitle: Rome car wash\n---\n"),
            ("Places/Milan/README.md", "---\nkind: Location\nmanager: \"[[ana]]\"\n---\n"),
            ("People/ana.md", "---\nkind: Person\ntitle: Ana Ruiz\n---\n"),
            ("Suppliers/Acme/README.md", "---\nkind: Supplier\n---\n"),
            ("Places/Rome/pump.md", "---\nkind: Machine\nsite: Places/Rome/README.md\nserviced by: \"[[Acme]]\"\nnotes: plain text\n---\n"),
            ("Places/Rome/dryer.md", "---\nkind: Machine\nsite: \"[[Rome car wash]]\"\nserviced by: \"[[Nobody]]\"\n---\n"),
        ];
        std::fs::create_dir_all(root.join("_kinds")).unwrap();
        for (path, text) in files {
            std::fs::write(root.join(path), text).unwrap();
        }
        let library = gather(&root, files.iter().map(|(path, _)| path.to_string()).collect(), false, &|_| true);
        let pump = library.record_at("Places/Rome/pump.md").unwrap();
        let out: Vec<(String, Option<String>)> = library.links_from(&root, pump).into_iter().map(|link| (link.field, link.to)).collect();
        assert_eq!(out, [("site".to_string(), Some("Places/Rome".to_string())), ("serviced by".to_string(), Some("Suppliers/Acme".to_string()))]);
        // Into Rome: from the pump by path, from the dryer by title.
        let mut into: Vec<String> = library.links_to(&root, "Places/Rome/README.md").into_iter().map(|link| link.from.path.clone()).collect();
        into.sort();
        assert_eq!(into, ["Places/Rome/dryer.md", "Places/Rome/pump.md"]);
        // By file name, without a kind saying it is a link.
        assert_eq!(library.links_to(&root, "People/ana.md").len(), 1);
        let dryer = library.record_at("Places/Rome/dryer.md").unwrap();
        assert!(library.problems(&root, dryer).iter().any(|problem| problem.contains("[[Nobody]]")), "{:?}", library.problems(&root, dryer));
        assert!(library.problems(&root, pump).is_empty() || !library.problems(&root, pump).iter().any(|problem| problem.contains("points to")));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn finds_what_is_due() {
        let front = "defines: License\nfields:\n  expires: date\n  renewed: date\n  status: valid | cancelled\ndue: expires\nnotice: 60 days\ndone when: status = cancelled\n";
        let kind = read_kind(&parse_front(front), "_kinds/License.md").unwrap();
        assert_eq!((kind.due.clone(), kind.notice), (vec!["expires".to_string()], 60));
        let record = |path: &str, fields: &str| read_record(&parse_front(&format!("kind: License\n{fields}")), path).unwrap();
        let library = Library {
            kinds: vec![kind],
            records: vec![
                record("a.md", "expires: 2026-01-10\n"),
                record("b.md", "expires: 2025-12\nrenewed: 2026-01-01\n"),
                record("c.md", "expires: 2026-06-01\n"),
                record("d.md", "expires: 2025-11-01\nstatus: Cancelled\n"),
                record("e.md", "expires: soon\n"),
            ],
            twice: Vec::new(),
            more: false,
        };
        let today = chrono::NaiveDate::from_ymd_opt(2025, 12, 20).unwrap();
        let due: Vec<(String, i64)> = library.due(today, None).iter().map(|due| (due.record.path.clone(), due.days)).collect();
        // b's month ends on the 31st; c is past the notice; d is cancelled; e is no date.
        assert_eq!(due, [("b.md".to_string(), 11), ("a.md".to_string(), 21)]);
        assert_eq!(library.due(today, Some(365)).len(), 3);
        assert_eq!(library.due(chrono::NaiveDate::from_ymd_opt(2026, 1, 15).unwrap(), Some(0)).iter().map(|due| due.days).collect::<Vec<_>>(), [-15, -5]);
        assert_eq!(due_day("2024-02"), chrono::NaiveDate::from_ymd_opt(2024, 2, 29));
        assert_eq!(due_day("2024"), chrono::NaiveDate::from_ymd_opt(2024, 12, 31));
    }

    #[test]
    fn changes_front_matter_and_keeps_the_rest() {
        let text = "---\nkind: Location\n# a comment\nstatus: planned\nteam:\n  - Ana\n\nopened: 2020\n---\n# Rome\n\nText.\n";
        // A field keeps the spelling it was written with.
        let changed = set_front(text, &[("Status".into(), Some(json!("active"))), ("team".into(), None), ("bays".into(), Some(json!(4))), ("city".into(), Some(json!("Roma: centro")))]);
        assert_eq!(changed, "---\nkind: Location\n# a comment\nstatus: active\n\nopened: 2020\nbays: 4\ncity: \"Roma: centro\"\n---\n# Rome\n\nText.\n");
        let map = parse_front(split_front(&changed).unwrap().0);
        assert_eq!(map["city"], "Roma: centro");
        assert!(map.get("team").is_none());
        // No front matter yet: it goes on top, in the file's line breaks.
        assert_eq!(set_front("# HQ\r\n", &[("kind".into(), Some(json!("Location"))), ("tags".into(), Some(json!(["a", "b,c"])))]), "---\r\nkind: Location\r\ntags: [a, \"b,c\"]\r\n---\r\n# HQ\r\n");
    }

    #[test]
    fn checks_and_finds_records() {
        let root = std::env::temp_dir().join(format!("ownnas-records-{}-{}", std::process::id(), rand::random::<u64>()));
        std::fs::create_dir_all(root.join("_kinds")).unwrap();
        std::fs::create_dir_all(root.join("Places/Rome/Licenses")).unwrap();
        std::fs::create_dir_all(root.join("Places/Milan")).unwrap();
        std::fs::create_dir_all(root.join("People")).unwrap();
        std::fs::write(root.join("_kinds/Location.md"), "---\ndefines: Location\nfields:\n  status: active | closed\n  opened: date\n  bays: number\n  manager: link\nrequired: status\nfolders: Licenses\n---\n").unwrap();
        std::fs::write(root.join("People/ana.md"), "# Ana\n").unwrap();
        std::fs::write(root.join("Places/Rome/README.md"), "---\nkind: location\nstatus: Active\nopened: 2021-04-01\nbays: 6\nmanager: People/ana.md\n---\n").unwrap();
        std::fs::write(root.join("Places/Milan/readme.md"), "---\nkind: Location\nopened: 2023-02-30\nbays: many\nmanager: People/bo.md\n---\n").unwrap();
        std::fs::write(root.join("Places/notes.md"), "no front matter").unwrap();
        let files = ["_kinds/Location.md", "People/ana.md", "Places/Rome/README.md", "Places/Milan/readme.md", "Places/notes.md"].map(String::from).to_vec();
        let library = gather(&root, files, false, &|_| true);
        assert_eq!(library.kinds.len(), 1);
        assert_eq!(library.records.len(), 2);
        let rome = library.records.iter().find(|record| record.path == "Places/Rome").unwrap();
        assert!(rome.folder && rome.title == "Rome");
        assert_eq!(first_heading("\n# Rome car wash #\n\nText"), Some("Rome car wash".to_string()));
        assert_eq!(first_heading("Text first\n# Late"), None);
        assert!(library.problems(&root, rome).is_empty(), "{:?}", library.problems(&root, rome));
        let milan = library.records.iter().find(|record| record.path == "Places/Milan").unwrap();
        let problems = library.problems(&root, milan);
        assert_eq!(problems.len(), 5, "{problems:?}");
        assert!(problems.iter().any(|one| one.contains("status is missing")));
        assert!(problems.iter().any(|one| one.contains("no Licenses folder")));

        let find = |conditions: Value| -> Vec<String> {
            let tests = super::conditions(Some(&conditions)).unwrap();
            library.records.iter().filter(|record| tests.iter().all(|test| test.holds(record))).map(|record| record.path.clone()).collect()
        };
        assert_eq!(find(json!({ "status": "active" })), ["Places/Rome"]);
        assert_eq!(find(json!({ "opened": { "after": "2022" } })), ["Places/Milan"]);
        assert_eq!(find(json!({ "bays": { "from": 6 } })), ["Places/Rome"]);
        assert_eq!(find(json!({ "status": { "set": false } })), ["Places/Milan"]);
        assert_eq!(find(json!({ "status": { "not": "closed" } })), ["Places/Milan", "Places/Rome"]);
        assert!(super::conditions(Some(&json!({ "a": { "near": 1 } }))).is_err());
        let mut sorted: Vec<&Record> = library.records.iter().collect();
        sort(&mut sorted, "-opened");
        assert_eq!(sorted[0].path, "Places/Milan");
        assert!(has_words(rome, "rome ana"));
        // A changed file is read again.
        std::fs::write(root.join("Places/Rome/README.md"), "---\nkind: Location\nstatus: closed\nbays: 6\n---\nlonger now").unwrap();
        assert_eq!(folder_record(&root, "Places/Rome").unwrap().value("status").as_deref(), Some("closed"));
        let _ = std::fs::remove_dir_all(&root);
    }
}
