//! Documents found by meaning: the words inside files (`text_index.rs`) read by Ask's sentence
//! model (`folder_ask.rs`), so "pump maintenance manual" finds `Bedienungsanleitung_K200.pdf`,
//! and a question in one language finds a text written in another (with the multilingual
//! model). It runs on the server, like Ask; nothing leaves it.
//!
//! Each document's text is cut into passages, and the first few are read (a document's
//! beginning says most of what it is about). Their vectors are kept in the index database, a
//! byte per number, and found again only when the text changes. It is on when Ask's model is on
//! and "Documents by meaning" is turned on in Settings → Indexing → Ask; reading a large library
//! takes hours on a small computer, at the indexing speed.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rusqlite::{params, Connection};
use serde::Serialize;

use crate::folder_ask::{Embed, TextModel};
use crate::media_index::Speed;

/// Whether documents are read by meaning (with Ask's model on).
pub const SETTING_ON: &str = "ask_documents";
/// Characters in a passage, about what the models read at once.
const PASSAGE: usize = 900;
/// Passages read of one document, from its start.
const MOST_PASSAGES: usize = 4;
/// Documents read before looking again for changes.
const BATCH: usize = 200;

pub fn enabled(conn: &Connection) -> bool {
    crate::db::get_setting(conn, SETTING_ON).ok().flatten().as_deref() == Some("1")
}

pub fn ensure(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS idx.doc_meaning (
            path TEXT NOT NULL,
            model TEXT NOT NULL,
            -- The text's indexed_at when it was read: read again when that changes.
            stamp INTEGER NOT NULL,
            PRIMARY KEY (path, model)
        );
        CREATE TABLE IF NOT EXISTS idx.doc_vectors (
            path TEXT NOT NULL,
            model TEXT NOT NULL,
            passage INTEGER NOT NULL,
            -- Where the passage is in the text (characters), to show it.
            start INTEGER NOT NULL,
            len INTEGER NOT NULL,
            vector BLOB NOT NULL,
            PRIMARY KEY (path, model, passage)
        );",
    )
    .map_err(|_| "Could not create the document vectors".to_string())
}

/// The passages of a text: about `PASSAGE` characters each, ended at a paragraph or sentence
/// when one is near, as (start, length) in characters, at most `MOST_PASSAGES`.
pub fn passages(text: &str) -> Vec<(usize, usize)> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut start = 0;
    while start < chars.len() && out.len() < MOST_PASSAGES {
        // Skip blank space between passages.
        while start < chars.len() && chars[start].is_whitespace() {
            start += 1;
        }
        if start >= chars.len() {
            break;
        }
        let hard = (start + PASSAGE).min(chars.len());
        let mut end = hard;
        if hard < chars.len() {
            let window = &chars[start + PASSAGE / 2..hard];
            let at = |marks: &[char]| window.iter().rposition(|ch| marks.contains(ch)).map(|at| start + PASSAGE / 2 + at + 1);
            end = at(&['\n']).or_else(|| at(&['.', '!', '?', '。'])).or_else(|| at(&[' '])).unwrap_or(hard);
        }
        let len = end - start;
        if chars[start..end].iter().filter(|ch| ch.is_alphanumeric()).count() >= 20 {
            out.push((start, len));
        }
        start = end;
    }
    out
}

/// What the model reads for a passage: the file's name, then the passage.
fn passage_text(path: &str, text: &str, (start, len): (usize, usize)) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    let words: String = text.chars().skip(start).take(len).collect();
    format!("{name}: {}", words.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// A vector as kept: each number (between -1 and 1 for the models' unit vectors) as a byte.
fn to_bytes(vector: &[f32]) -> Vec<u8> {
    vector.iter().map(|value| (value.clamp(-1.0, 1.0) * 127.0).round() as i8 as u8).collect()
}

fn similarity(query: &[f32], kept: &[u8]) -> f32 {
    query.iter().zip(kept).map(|(a, b)| a * (*b as i8 as f32 / 127.0)).sum()
}

fn unit(mut vector: Vec<f32>) -> Vec<f32> {
    let norm = vector.iter().map(|value| value * value).sum::<f32>().sqrt();
    if norm > 0.0 {
        for value in &mut vector {
            *value /= norm;
        }
    }
    vector
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hit {
    pub path: String,
    /// How close in meaning, about 0 to 1.
    pub score: f32,
    /// The passage that came closest.
    pub snippet: String,
}

/// The documents closest in meaning to a question (its vector, from the same model), inside
/// `scope` ("" for all) and among those `reachable` allows; one hit per document, its closest
/// passage, best first.
pub fn search(conn: &Connection, model: &str, query: &[f32], scope: &str, reachable: &dyn Fn(&str) -> bool, limit: usize) -> Result<Vec<Hit>, String> {
    let query = unit(query.to_vec());
    let mut sql = String::from("SELECT path, start, len, vector FROM doc_vectors WHERE model = ?1");
    let (from, to) = (format!("{scope}/"), format!("{scope}0"));
    if !scope.is_empty() {
        sql += " AND path >= ?2 AND path < ?3";
    }
    let mut stmt = conn.prepare(&sql).map_err(|err| err.to_string())?;
    let mut best: std::collections::HashMap<String, (f32, usize, usize)> = std::collections::HashMap::new();
    let mut take = |row: &rusqlite::Row| -> rusqlite::Result<()> {
        let path: String = row.get(0)?;
        let vector: Vec<u8> = row.get(3)?;
        let score = similarity(&query, &vector);
        let entry = best.entry(path).or_insert((f32::MIN, 0, 0));
        if score > entry.0 {
            *entry = (score, row.get::<_, i64>(1)? as usize, row.get::<_, i64>(2)? as usize);
        }
        Ok(())
    };
    let mut rows = if scope.is_empty() { stmt.query(params![model]) } else { stmt.query(params![model, from, to]) }.map_err(|err| err.to_string())?;
    while let Some(row) = rows.next().map_err(|err| err.to_string())? {
        take(row).map_err(|err| err.to_string())?;
    }
    let mut ranked: Vec<(String, (f32, usize, usize))> = best.into_iter().collect();
    ranked.sort_by(|a, b| b.1 .0.partial_cmp(&a.1 .0).unwrap_or(std::cmp::Ordering::Equal).then_with(|| a.0.cmp(&b.0)));
    let mut hits = Vec::new();
    for (path, (score, start, len)) in ranked {
        if hits.len() >= limit {
            break;
        }
        if !reachable(&path) {
            continue;
        }
        let body: Option<String> = conn.query_row("SELECT body FROM content_text WHERE path = ?1", [&path], |row| row.get(0)).ok();
        let snippet: String = body.map(|body| body.chars().skip(start).take(len.min(300)).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")).unwrap_or_default();
        hits.push(Hit { path, score, snippet });
    }
    Ok(hits)
}

/// Reads documents whose text is new or changed since they were read with `model`, at most
/// `BATCH`, and forgets those whose text is gone; how many were read.
pub fn read_some(conn: &Connection, model: &TextModel, embed: &Embed, threads: usize, rest: &dyn Fn(Duration) -> Duration, stop: &dyn Fn() -> bool) -> Result<usize, String> {
    conn.execute("DELETE FROM doc_vectors WHERE model != ?1", [model.id]).map_err(|err| err.to_string())?;
    conn.execute("DELETE FROM doc_meaning WHERE model != ?1", [model.id]).map_err(|err| err.to_string())?;
    conn.execute("DELETE FROM doc_vectors WHERE path NOT IN (SELECT path FROM content_text)", []).map_err(|err| err.to_string())?;
    conn.execute("DELETE FROM doc_meaning WHERE path NOT IN (SELECT path FROM content_text)", []).map_err(|err| err.to_string())?;
    let waiting: Vec<(String, String, i64)> = {
        let mut stmt = conn
            .prepare("SELECT c.path, c.body, c.indexed_at FROM content_text c LEFT JOIN doc_meaning m ON m.path = c.path AND m.model = ?1 WHERE m.stamp IS NULL OR m.stamp != c.indexed_at LIMIT ?2")
            .map_err(|err| err.to_string())?;
        let rows = stmt.query_map(params![model.id, BATCH as i64], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?))).map_err(|err| err.to_string())?;
        rows.filter_map(Result::ok).collect()
    };
    let mut read = 0;
    for (path, body, stamp) in waiting {
        if stop() {
            break;
        }
        let started = Instant::now();
        let mut vectors = Vec::new();
        for (passage, place) in passages(&body).into_iter().enumerate() {
            let vector = unit(embed(model, &passage_text(&path, &body, place), false, threads)?);
            vectors.push((passage, place, to_bytes(&vector)));
        }
        conn.execute("DELETE FROM doc_vectors WHERE path = ?1 AND model = ?2", params![path, model.id]).map_err(|err| err.to_string())?;
        for (passage, (start, len), vector) in vectors {
            conn.execute(
                "INSERT INTO doc_vectors(path, model, passage, start, len, vector) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![path, model.id, passage as i64, start as i64, len as i64, vector],
            )
            .map_err(|err| err.to_string())?;
        }
        conn.execute(
            "INSERT INTO doc_meaning(path, model, stamp) VALUES (?1, ?2, ?3) ON CONFLICT(path, model) DO UPDATE SET stamp = excluded.stamp",
            params![path, model.id, stamp],
        )
        .map_err(|err| err.to_string())?;
        read += 1;
        let pause = rest(started.elapsed());
        if !pause.is_zero() {
            std::thread::sleep(pause);
        }
    }
    Ok(read)
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub working: bool,
    /// Documents with words, and how many the current model has read.
    pub documents: u64,
    pub ready: u64,
    pub error: Option<String>,
}

pub fn count(conn: &Connection, model: Option<&str>) -> (u64, u64) {
    let documents: i64 = conn.query_row("SELECT count(*) FROM content_text", [], |row| row.get(0)).unwrap_or(0);
    let ready: i64 = model
        .map(|model| conn.query_row("SELECT count(*) FROM doc_meaning m JOIN content_text c ON c.path = m.path AND c.indexed_at = m.stamp WHERE m.model = ?1", [model], |row| row.get(0)).unwrap_or(0))
        .unwrap_or(0);
    (documents.max(0) as u64, ready.max(0) as u64)
}

/// Reads documents in the background whenever Ask's model is on and documents are turned on.
#[derive(Default)]
pub struct DocIndex {
    status: Mutex<Status>,
    wake: AtomicBool,
}

impl DocIndex {
    pub fn status(&self) -> Status {
        self.status.lock().unwrap_or_else(|err| err.into_inner()).clone()
    }

    pub fn wake(&self) {
        self.wake.store(true, Ordering::SeqCst);
    }

    pub fn start(
        self: &Arc<Self>,
        db_path: PathBuf,
        speed: impl Fn() -> Speed + Send + 'static,
        current: impl Fn(&Connection) -> Option<&'static TextModel> + Send + 'static,
        embed: Arc<Embed>,
    ) {
        let index = self.clone();
        std::thread::Builder::new()
            .name("ownnas-doc-meaning".into())
            .spawn(move || {
                let mut last = Instant::now() - Duration::from_secs(3600);
                loop {
                    if index.wake.swap(false, Ordering::SeqCst) || last.elapsed() >= Duration::from_secs(120) {
                        last = Instant::now();
                        if let Ok(conn) = crate::db::connect(&db_path) {
                            let model = current(&conn).filter(|_| enabled(&conn));
                            if let Some(model) = model {
                                {
                                    let (documents, ready) = count(&conn, Some(model.id));
                                    let mut status = index.status.lock().unwrap_or_else(|err| err.into_inner());
                                    *status = Status { working: ready < documents, documents, ready, error: None };
                                }
                                let threads = if speed() == Speed::Fast { 2 } else { 1 };
                                let rest = |took: Duration| speed().rest(took);
                                let stop = || index.wake.load(Ordering::SeqCst);
                                let result = read_some(&conn, model, &*embed, threads, &rest, &stop);
                                let (documents, ready) = count(&conn, Some(model.id));
                                let mut status = index.status.lock().unwrap_or_else(|err| err.into_inner());
                                status.documents = documents;
                                status.ready = ready;
                                status.working = matches!(result, Ok(read) if read > 0);
                                status.error = result.err();
                                // More waiting: go on at once.
                                if status.working {
                                    last = Instant::now() - Duration::from_secs(3600);
                                }
                            } else {
                                let (documents, _) = count(&conn, None);
                                *index.status.lock().unwrap_or_else(|err| err.into_inner()) = Status { documents, ..Status::default() };
                            }
                        }
                    }
                    std::thread::sleep(Duration::from_secs(2));
                }
            })
            .expect("could not start the document meaning thread");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stand-in for the model: words that mean the same thing count as one.
    fn fake(_: &TextModel, text: &str, _: bool, _: usize) -> Result<Vec<f32>, String> {
        let topics = [["pump", "pumpe", "bomba"], ["invoice", "rechnung", "factura"], ["holiday", "urlaub", "vacaciones"]];
        let lower = text.to_lowercase();
        Ok(topics.iter().map(|words| words.iter().filter(|word| lower.contains(*word)).count() as f32).chain([0.1]).collect())
    }

    #[test]
    fn cuts_text_into_passages() {
        let text = format!("{}\n\n{}", "First paragraph about pumps. ".repeat(20), "Second part. ".repeat(200));
        let cut = passages(&text);
        assert_eq!(cut.len(), MOST_PASSAGES);
        assert!(cut[0].1 <= PASSAGE && cut[0].1 >= PASSAGE / 2, "{cut:?}");
        assert!(passages("too short").is_empty());
    }

    #[test]
    fn finds_documents_by_meaning() {
        let dir = std::env::temp_dir().join(format!("ownnas-meaning-{}-{}", std::process::id(), rand::random::<u32>()));
        std::fs::create_dir_all(&dir).unwrap();
        let conn = crate::db::open(&dir.join("ownnas.db")).unwrap();
        assert!(crate::text_index::ensure(&conn));
        ensure(&conn).unwrap();
        let add = |path: &str, body: &str, stamp: i64| {
            conn.execute("INSERT INTO content_text(path, size, mtime, body, indexed_at) VALUES (?1, 1, 1, ?2, ?3) ON CONFLICT(path) DO UPDATE SET body = excluded.body, indexed_at = excluded.indexed_at", params![path, body, stamp]).unwrap();
        };
        add("Manuals/Bedienungsanleitung_K200.pdf", "Die Pumpe K200 muss jedes Jahr gewartet werden. Wartung der Pumpe: Filter wechseln.", 1);
        add("Office/2024/rechnung-0042.pdf", "Rechnung Nummer 42 für Reinigungsmittel, zahlbar in 30 Tagen, Betrag netto.", 1);
        add("Family/plans.txt", "Vacaciones de verano en la playa con toda la familia, hotel reservado.", 1);
        let model = &crate::folder_ask::ENGLISH;
        let none = |_: Duration| Duration::ZERO;
        assert_eq!(read_some(&conn, model, &fake, 1, &none, &|| false).unwrap(), 3);
        // Nothing changed: nothing to read.
        assert_eq!(read_some(&conn, model, &fake, 1, &none, &|| false).unwrap(), 0);
        let query = fake(model, "pump maintenance manual", true, 1).unwrap();
        let hits = search(&conn, model.id, &query, "", &|_| true, 2).unwrap();
        assert_eq!(hits[0].path, "Manuals/Bedienungsanleitung_K200.pdf");
        assert!(hits[0].snippet.starts_with("Die Pumpe K200"), "{:?}", hits[0]);
        assert!(hits[0].score > hits[1].score);
        // Within a folder, and only what may be reached.
        let query = fake(model, "invoice", true, 1).unwrap();
        assert_eq!(search(&conn, model.id, &query, "Office", &|_| true, 5).unwrap().len(), 1);
        assert!(search(&conn, model.id, &query, "", &|path| !path.starts_with("Office"), 1).unwrap()[0].path != "Office/2024/rechnung-0042.pdf");
        // A changed text is read again, a gone one forgotten.
        add("Family/plans.txt", "Urlaub im August.", 2);
        conn.execute("DELETE FROM content_text WHERE path = 'Office/2024/rechnung-0042.pdf'", []).unwrap();
        assert_eq!(read_some(&conn, model, &fake, 1, &none, &|| false).unwrap(), 1);
        assert_eq!(count(&conn, Some(model.id)), (2, 2));
        let left: i64 = conn.query_row("SELECT count(*) FROM doc_vectors WHERE path LIKE 'Office/%'", [], |row| row.get(0)).unwrap();
        assert_eq!(left, 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
