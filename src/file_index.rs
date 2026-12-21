//! The name index behind search: every file and folder in the library, with its size, date, and
//! kind, kept in OwnNAS's database so a search does not have to walk the disk. It is a cache:
//! folders whose modified time has not changed since the last scan are not read again (adding,
//! removing, or renaming something inside a folder changes its time), so a scan of an unchanged
//! library costs one look per folder. Changes are picked up within seconds: ones made through
//! OwnNAS, and ones made outside it (a terminal, a network share, another program) that the
//! watcher on the shared folder sees, by looking through only the folders they were in. A scan
//! every few minutes catches what the watcher missed, and any folder can be read again in full
//! on request.
//!
//! What a scan finds added, changed, or gone is told to `on_found`'s listeners: when the shared
//! folder cannot be watched, that is how sync clients hear of changes, and it is how reading the
//! words inside files knows which ones to read again.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, UNIX_EPOCH};

use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

use crate::files;
use crate::search_terms::Narrow;
use crate::media_index::Speed;

/// Set once a scan of the whole library has finished: until then, search walks the disk.
pub(crate) const SETTING_COMPLETE: &str = "file_index_complete";
/// How often the library is looked through for changes made outside OwnNAS.
const RESCAN_EVERY: Duration = Duration::from_secs(5 * 60);
/// How long to wait after a change, so a burst of uploads or copies is one scan.
const SETTLE: Duration = Duration::from_secs(3);
/// Past this many changed folders waiting to be looked at, the whole library is looked at instead.
const MANY_FOLDERS: usize = 64;

/// Photo libraries kept as one package (Apple Photos, Aperture) hold hundreds of thousands of
/// files of their own. Their own name is indexed, what is inside them is not.
pub fn is_package(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [".photoslibrary", ".photolibrary", ".aplibrary", ".migratedphotolibrary"].iter().any(|ext| lower.ends_with(ext))
}

/// Whether `rel` is inside such a package (which only a walk of the disk can search).
pub fn inside_package(rel: &str) -> bool {
    rel.split('/').any(is_package)
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub scanning: bool,
    /// What the current scan started from ("" for the whole library).
    pub scope: Option<String>,
    /// Whether the current scan reads every folder again, changed or not.
    pub full: bool,
    /// Folders looked at, and of those read again, in the current (or last) scan.
    pub folders: u64,
    pub folders_read: u64,
    /// Files and folders in the index.
    pub entries: u64,
    /// Whether the whole library has been indexed at least once (search uses the index).
    pub ready: bool,
    pub finished_at: Option<i64>,
    pub took_ms: Option<u64>,
    pub error: Option<String>,
}

/// A scan waiting to run: from `rel`, reading every folder again or only changed ones.
#[derive(Clone, Debug, PartialEq)]
struct Job {
    rel: String,
    full: bool,
}

pub struct FileIndex {
    status: Mutex<Status>,
    queue: Mutex<Vec<Job>>,
    signal: Condvar,
    settling: AtomicBool,
    /// Folders changed since the last look, waiting for things to settle ("" is the library).
    pending: Mutex<Vec<String>>,
    stop: AtomicBool,
    /// Told of each path a scan finds added, changed, or gone.
    found: Mutex<Vec<Found>>,
}

type Found = Box<dyn Fn(&str) + Send + Sync>;

impl Default for FileIndex {
    fn default() -> Self {
        Self {
            status: Mutex::new(Status::default()),
            queue: Mutex::new(Vec::new()),
            signal: Condvar::new(),
            settling: AtomicBool::new(false),
            pending: Mutex::new(Vec::new()),
            stop: AtomicBool::new(false),
            found: Mutex::new(Vec::new()),
        }
    }
}

impl FileIndex {
    pub fn status(&self) -> Status {
        self.status.lock().unwrap_or_else(|err| err.into_inner()).clone()
    }

    pub fn ready(&self) -> bool {
        self.status.lock().unwrap_or_else(|err| err.into_inner()).ready
    }

    /// Reads `rel` and everything under it again in full (`""` is the whole library). A scan
    /// under way stops and starts over when this asks for more than it covers.
    pub fn reindex(&self, rel: &str) {
        let job = Job { rel: rel.to_string(), full: true };
        {
            let status = self.status.lock().unwrap_or_else(|err| err.into_inner());
            if status.scanning && status.full && status.scope.as_deref().is_some_and(|scope| covers(scope, rel)) {
                return;
            }
        }
        self.push(job);
        // A scan of part of the library would only be redone: stop it and start this one.
        self.stop.store(true, Ordering::SeqCst);
    }

    /// Has `listener` (as well as any before it) told of each path a scan finds added, changed, or gone (as a path relative
    /// to the library). Not while the index is first being built: everything would be new.
    pub fn on_found(&self, listener: impl Fn(&str) + Send + Sync + 'static) {
        self.found.lock().unwrap_or_else(|err| err.into_inner()).push(Box::new(listener));
    }

    /// Looks for changes a moment from now: after a change made through OwnNAS.
    pub fn changed(self: &Arc<Self>) {
        self.changed_in("");
    }

    /// Looks for changes a moment from now in the folder that holds `rel`, which changed on disk
    /// (`None`: changes were missed, so anywhere).
    pub fn changed_on_disk(self: &Arc<Self>, rel: Option<&str>) {
        let folder = rel.map_or("", |rel| rel.rsplit_once('/').map_or("", |(parent, _)| parent));
        self.changed_in(folder);
    }

    fn changed_in(self: &Arc<Self>, folder: &str) {
        {
            let mut pending = self.pending.lock().unwrap_or_else(|err| err.into_inner());
            if !pending.iter().any(|waiting| covers(waiting, folder)) {
                pending.retain(|waiting| !covers(folder, waiting));
                pending.push(folder.to_string());
                if pending.len() > MANY_FOLDERS {
                    *pending = vec![String::new()];
                }
            }
        }
        if self.settling.swap(true, Ordering::SeqCst) {
            return;
        }
        let index = self.clone();
        std::thread::spawn(move || {
            std::thread::sleep(SETTLE);
            index.settling.store(false, Ordering::SeqCst);
            let folders = std::mem::take(&mut *index.pending.lock().unwrap_or_else(|err| err.into_inner()));
            for rel in folders {
                index.push(Job { rel, full: false });
            }
        });
    }

    fn push(&self, job: Job) {
        let mut queue = self.queue.lock().unwrap_or_else(|err| err.into_inner());
        // A full scan of a folder covers a quick look at it, and of anything inside it.
        if queue.iter().any(|queued| covers(&queued.rel, &job.rel) && (queued.full || !job.full)) {
            return;
        }
        queue.retain(|queued| !(covers(&job.rel, &queued.rel) && (job.full || !queued.full)));
        queue.push(job);
        self.signal.notify_all();
    }

    /// Scans in a background thread: at start (only changed folders, after the first time),
    /// every few minutes, and when asked. `speed` says how hard it may work.
    pub fn start(self: &Arc<Self>, db_path: PathBuf, root: PathBuf, speed: impl Fn() -> Speed + Send + 'static) {
        if let Ok(conn) = open(&db_path) {
            let ready = crate::db::get_setting(&conn, SETTING_COMPLETE).ok().flatten().is_some();
            let mut status = self.status.lock().unwrap_or_else(|err| err.into_inner());
            status.ready = ready;
            status.entries = count(&conn);
        }
        self.push(Job { rel: String::new(), full: false });
        let index = self.clone();
        std::thread::Builder::new()
            .name("ownnas-file-index".into())
            .spawn(move || loop {
                let job = {
                    let queue = index.queue.lock().unwrap_or_else(|err| err.into_inner());
                    let (mut queue, _) = index
                        .signal
                        .wait_timeout_while(queue, RESCAN_EVERY, |queue| queue.is_empty())
                        .unwrap_or_else(|err| err.into_inner());
                    if queue.is_empty() { Job { rel: String::new(), full: false } } else { queue.remove(0) }
                };
                index.stop.store(false, Ordering::SeqCst);
                if !index.run(&db_path, &root, &job, &speed) {
                    // Stopped for a reindex: carry on after it.
                    index.push(job);
                }
            })
            .expect("could not start the file index thread");
    }

    /// Returns false when stopped part way.
    fn run(&self, db_path: &Path, root: &Path, job: &Job, speed: &dyn Fn() -> Speed) -> bool {
        let started = Instant::now();
        {
            let mut status = self.status.lock().unwrap_or_else(|err| err.into_inner());
            status.scanning = true;
            status.scope = Some(job.rel.clone());
            status.full = job.full;
            status.folders = 0;
            status.folders_read = 0;
            status.error = None;
        }
        let progress = |folders: u64, read: u64| {
            let mut status = self.status.lock().unwrap_or_else(|err| err.into_inner());
            status.folders = folders;
            status.folders_read = read;
        };
        let pace = |worked: Instant| {
            let rest = speed().rest(worked.elapsed());
            if !rest.is_zero() {
                std::thread::sleep(rest);
            }
        };
        // Before the index is complete, what a scan adds was there all along.
        let telling = self.ready();
        let found = |rel: &str| {
            if telling {
                for listener in self.found.lock().unwrap_or_else(|err| err.into_inner()).iter() {
                    listener(rel);
                }
            }
        };
        let result = open(db_path).and_then(|conn| {
            // A folder new to the index is looked at from the nearest one it has, which then
            // adds it as one of its own.
            let mut from = job.rel.as_str();
            while !from.is_empty() && !indexed_folder(&conn, from) {
                from = from.rsplit_once('/').map_or("", |(parent, _)| parent);
            }
            let finished = scan(&conn, root, from, job.full, &progress, &pace, &|| self.stop.load(Ordering::SeqCst), &found)?;
            if finished && job.rel.is_empty() {
                crate::db::set_setting(&conn, SETTING_COMPLETE, Some("1"))?;
            }
            Ok((finished, count(&conn)))
        });
        let mut status = self.status.lock().unwrap_or_else(|err| err.into_inner());
        status.scanning = false;
        match result {
            Ok((finished, entries)) => {
                status.entries = entries;
                if finished {
                    status.finished_at = Some(crate::db::now_secs());
                    status.took_ms = Some(started.elapsed().as_millis() as u64);
                    status.ready |= job.rel.is_empty();
                }
                finished
            }
            Err(err) => {
                status.error = Some(err);
                true
            }
        }
    }
}

/// Whether the index has the folder `rel`.
fn indexed_folder(conn: &Connection, rel: &str) -> bool {
    conn.query_row("SELECT 1 FROM file_index WHERE path = ?1 AND dir = 1", [rel], |_| Ok(())).optional().ok().flatten().is_some()
}

/// Whether a scan from `scope` takes in `rel`.
fn covers(scope: &str, rel: &str) -> bool {
    scope.is_empty() || rel == scope || rel.starts_with(&format!("{scope}/"))
}

fn open(db_path: &Path) -> Result<Connection, String> {
    crate::db::connect(db_path).map_err(|err| format!("Could not open the database: {err}"))
}

pub fn count(conn: &Connection) -> u64 {
    conn.query_row("SELECT count(*) FROM file_index WHERE path != ''", [], |row| row.get::<_, i64>(0)).unwrap_or(0) as u64
}

fn parent_of(rel: &str) -> &str {
    rel.rsplit_once('/').map_or("", |(parent, _)| parent)
}

fn name_of(rel: &str) -> &str {
    rel.rsplit_once('/').map_or(rel, |(_, name)| name)
}

/// A modified time to the nanosecond, so a change in the same second as a scan still shows.
fn stamp(time: std::io::Result<std::time::SystemTime>) -> i64 {
    time.ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos() as i64)
}

struct Entry {
    rel: String,
    dir: bool,
    size: i64,
    mtime: i64,
    kind: &'static str,
}

/// Brings the index in line with the library under `start`. Folders whose modified time is the
/// one indexed are not read again, unless `full`. Each path found added, changed, or gone is
/// told to `found`. Returns false when asked to stop part way.
#[allow(clippy::too_many_arguments)]
fn scan(
    conn: &Connection,
    root: &Path,
    start: &str,
    full: bool,
    progress: &dyn Fn(u64, u64),
    pace: &dyn Fn(Instant),
    stop: &dyn Fn() -> bool,
    found_change: &dyn Fn(&str),
) -> Result<bool, String> {
    let sql = |err: rusqlite::Error| err.to_string();
    let mut queue = VecDeque::from([start.to_string()]);
    let (mut folders, mut read) = (0u64, 0u64);
    // One transaction per folder. Looks are read-only; before writing, the transaction starts
    // again holding the write lock, so it waits its turn (a read turned write would fail at once
    // if another write came first). None is kept open across folders, nor while resting between
    // them: an open read stops SQLite from emptying its write-ahead log, which then grows
    // without end while the other indexes write.
    let mut tx = conn.unchecked_transaction().map_err(sql)?;
    while let Some(rel) = queue.pop_front() {
        macro_rules! start_writing {
            () => {
                tx.commit().map_err(sql)?;
                tx = rusqlite::Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate).map_err(sql)?;
            };
        }
        if stop() {
            tx.commit().map_err(sql)?;
            return Ok(false);
        }
        let worked = Instant::now();
        folders += 1;
        let full_path = if rel.is_empty() { root.to_path_buf() } else { root.join(&rel) };
        let Ok(meta) = full_path.symlink_metadata() else {
            // Gone: forget it and everything that was in it.
            start_writing!();
            if forget(&tx, &rel)? {
                found_change(&rel);
            }
            continue;
        };
        if !meta.is_dir() || meta.file_type().is_symlink() {
            continue;
        }
        let mtime = stamp(meta.modified());
        let indexed: Option<i64> = tx
            .query_row("SELECT mtime FROM file_index WHERE path = ?1 AND dir = 1", [&rel], |row| row.get(0))
            .optional()
            .map_err(sql)?;
        let packaged = !rel.is_empty() && is_package(name_of(&rel));
        if !full && indexed == Some(mtime) {
            let mut stmt = tx.prepare("SELECT path FROM file_index WHERE parent = ?1 AND dir = 1").map_err(sql)?;
            let children: Vec<String> = stmt.query_map([&rel], |row| row.get(0)).map_err(sql)?.filter_map(Result::ok).collect();
            queue.extend(children);
        } else {
            read += 1;
            start_writing!();
            let mut found = Vec::new();
            if !packaged {
                if let Ok(entries) = std::fs::read_dir(&full_path) {
                    for entry in entries.flatten() {
                        let name = entry.file_name().to_string_lossy().into_owned();
                        let child = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
                        // Links are not followed: they could lead outside the library or loop.
                        let Ok(meta) = entry.path().symlink_metadata() else { continue };
                        if meta.file_type().is_symlink() {
                            continue;
                        }
                        let dir = meta.is_dir();
                        found.push(Entry {
                            kind: if dir { "folder" } else { files::kind_of(&name) },
                            rel: child,
                            dir,
                            size: if dir { 0 } else { meta.len() as i64 },
                            mtime: stamp(meta.modified()),
                        });
                    }
                }
            }
            let known: HashMap<String, bool> = {
                let mut stmt = tx.prepare("SELECT path, dir FROM file_index WHERE parent = ?1").map_err(sql)?;
                let rows = stmt.query_map([&rel], |row| Ok((row.get(0)?, row.get(1)?))).map_err(sql)?;
                rows.filter_map(Result::ok).collect()
            };
            let present: std::collections::HashSet<(&str, bool)> = found.iter().map(|entry| (entry.rel.as_str(), entry.dir)).collect();
            for (path, was_dir) in &known {
                if !present.contains(&(path.as_str(), *was_dir)) {
                    forget(&tx, path)?;
                    found_change(path);
                }
            }
            {
                let mut stmt = tx
                    .prepare(
                        "INSERT INTO file_index(path, parent, name_lower, dir, size, mtime, kind) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)
                         ON CONFLICT(path) DO UPDATE SET size = excluded.size, kind = excluded.kind,
                           mtime = CASE WHEN file_index.dir = 1 THEN file_index.mtime ELSE excluded.mtime END
                         WHERE file_index.size IS NOT excluded.size OR file_index.kind IS NOT excluded.kind
                           OR (file_index.dir = 0 AND file_index.mtime IS NOT excluded.mtime)",
                    )
                    .map_err(sql)?;
                for entry in &found {
                    let name = name_of(&entry.rel);
                    // A new folder gets no time, so it is read in turn.
                    let mtime = if entry.dir { -1 } else { entry.mtime };
                    if stmt.execute(params![entry.rel, rel, name.to_lowercase(), entry.dir, entry.size, mtime, entry.kind]).map_err(sql)? > 0 {
                        found_change(&entry.rel);
                    }
                }
            }
            // The folder's own row keeps the time it had when read: changed later, it is read again.
            tx.execute(
                "INSERT INTO file_index(path, parent, name_lower, dir, size, mtime, kind) VALUES(?1, ?2, ?3, 1, 0, ?4, 'folder')
                 ON CONFLICT(path) DO UPDATE SET mtime = excluded.mtime WHERE file_index.mtime IS NOT excluded.mtime",
                params![rel, if rel.is_empty() { None } else { Some(parent_of(&rel)) }, name_of(&rel).to_lowercase(), mtime],
            )
            .map_err(sql)?;
            queue.extend(found.into_iter().filter(|entry| entry.dir).map(|entry| entry.rel));
        }
        tx.commit().map_err(sql)?;
        if folders % 50 == 0 {
            progress(folders, read);
        }
        pace(worked);
        crate::db_watch::pause_point();
        tx = conn.unchecked_transaction().map_err(sql)?;
    }
    tx.commit().map_err(sql)?;
    progress(folders, read);
    Ok(true)
}

/// Removes `rel` and everything under it from the index. Returns whether it had any of it.
fn forget(conn: &Connection, rel: &str) -> Result<bool, String> {
    if rel.is_empty() {
        return Ok(conn.execute("DELETE FROM file_index", []).map_err(|err| err.to_string())? > 0);
    }
    let removed = conn
        .execute(
            "DELETE FROM file_index WHERE path = ?1 OR (path >= ?1 || '/' AND path < ?1 || '0')",
            [rel],
        )
        .map_err(|err| err.to_string())?;
    Ok(removed > 0)
}

/// How many folders the index has (the library's, once it is complete).
pub fn folder_count(conn: &Connection) -> u64 {
    conn.query_row("SELECT count(*) FROM file_index WHERE dir = 1", [], |row| row.get::<_, i64>(0)).map_or(0, |n| n.max(0) as u64)
}

/// A file or folder whose name has the search in it.
pub struct NameHit {
    pub path: String,
    pub dir: bool,
}

/// What `rel` and everything below it hold, from the index: bytes, files, and the photo-library
/// packages inside it (indexed only by name: measure those on disk). `None` when `rel` is not
/// in the index yet, or is inside a package itself.
pub fn folder_total(conn: &Connection, rel: &str) -> Result<Option<(u64, u64, Vec<String>)>, String> {
    let sql = |err: rusqlite::Error| err.to_string();
    if inside_package(rel) {
        return Ok(None);
    }
    if !rel.is_empty() {
        let known: Option<i64> = conn
            .query_row("SELECT 1 FROM file_index WHERE path = ?1 AND dir = 1", [rel], |row| row.get(0))
            .optional()
            .map_err(sql)?;
        if known.is_none() {
            return Ok(None);
        }
    }
    // Paths below `rel` sort between "rel/" and "rel0" ('0' follows '/'). The whole library is
    // its own query: an `OR` for it would keep SQLite from reading just the range from an
    // index, so every folder would read the whole index.
    let (range, args): (&str, Vec<String>) = if rel.is_empty() {
        ("1 = 1", Vec::new())
    } else {
        ("path >= ?1 AND path < ?2", vec![format!("{rel}/"), format!("{rel}0")])
    };
    let (bytes, files): (i64, i64) = conn
        .query_row(
            &format!("SELECT COALESCE(SUM(size), 0), COUNT(*) FROM file_index WHERE {range} AND dir = 0"),
            rusqlite::params_from_iter(args.iter()),
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(sql)?;
    let mut stmt = conn
        .prepare(&format!(
            "SELECT path FROM file_index
             WHERE {range} AND dir = 1
               AND (lower(path) LIKE '%.photoslibrary' OR lower(path) LIKE '%.photolibrary'
                    OR lower(path) LIKE '%.aplibrary' OR lower(path) LIKE '%.migratedphotolibrary')"
        ))
        .map_err(sql)?;
    let packages = stmt
        .query_map(rusqlite::params_from_iter(args.iter()), |row| row.get::<_, String>(0))
        .map_err(sql)?
        .filter_map(Result::ok)
        .collect();
    Ok(Some((bytes.max(0) as u64, files.max(0) as u64, packages)))
}

/// How many files and folders are directly inside each of `folders` (library paths), from the
/// index, hidden ones (names starting with a dot) left out, as Finder and Explorer count them.
/// Folders the index does not know are left out of the answer.
pub fn child_counts(conn: &Connection, folders: &[String]) -> Result<std::collections::HashMap<String, (u64, u64)>, String> {
    let mut counts = std::collections::HashMap::new();
    let mut stmt = conn
        .prepare("SELECT COALESCE(SUM(dir = 0), 0), COALESCE(SUM(dir = 1), 0) FROM file_index WHERE parent = ?1 AND name_lower NOT LIKE '.%'")
        .map_err(|err| err.to_string())?;
    let mut known = conn.prepare("SELECT 1 FROM file_index WHERE path = ?1 AND dir = 1").map_err(|err| err.to_string())?;
    for folder in folders {
        if inside_package(folder) || is_package(name_of(folder)) || !known.exists([folder]).unwrap_or(false) {
            continue;
        }
        let (files, dirs): (i64, i64) = stmt.query_row([folder], |row| Ok((row.get(0)?, row.get(1)?))).map_err(|err| err.to_string())?;
        counts.insert(folder.clone(), (files.max(0) as u64, dirs.max(0) as u64));
    }
    Ok(counts)
}

/// How many files and folders `rel` holds at every level, from the index, hidden ones (and
/// what is inside hidden folders) left out. `None` when `rel` is not in the index yet.
pub fn folder_counts(conn: &Connection, rel: &str) -> Result<Option<(u64, u64)>, String> {
    let sql = |err: rusqlite::Error| err.to_string();
    if inside_package(rel) {
        return Ok(None);
    }
    if !rel.is_empty() {
        let known: Option<i64> = conn.query_row("SELECT 1 FROM file_index WHERE path = ?1 AND dir = 1", [rel], |row| row.get(0)).optional().map_err(sql)?;
        if known.is_none() {
            return Ok(None);
        }
    }
    // What follows `rel/` in each path: hidden when any of its names starts with a dot.
    let (range, args): (&str, Vec<rusqlite::types::Value>) = if rel.is_empty() {
        ("path != '' AND path NOT LIKE '.%' AND path NOT LIKE '%/.%'", Vec::new())
    } else {
        (
            "path >= ?1 AND path < ?2 AND substr(path, ?3) NOT LIKE '.%' AND substr(path, ?3) NOT LIKE '%/.%'",
            vec![format!("{rel}/").into(), format!("{rel}0").into(), ((rel.chars().count() + 2) as i64).into()],
        )
    };
    let (files, dirs): (i64, i64) = conn
        .query_row(&format!("SELECT COALESCE(SUM(dir = 0), 0), COALESCE(SUM(dir = 1), 0) FROM file_index WHERE {range}"), rusqlite::params_from_iter(args.iter()), |row| Ok((row.get(0)?, row.get(1)?)))
        .map_err(sql)?;
    Ok(Some((files.max(0) as u64, dirs.max(0) as u64)))
}

/// Files and folders under `rel` whose names have `query` in them (lower case; an empty query
/// takes every name), folders and the shallowest first. Narrowed to sizes or formats, only the
/// files that fit; with a size range, the largest first.
pub fn search_names(conn: &Connection, rel: &str, query: &str, narrow: &Narrow, limit: usize) -> Result<Vec<NameHit>, String> {
    let mut sql = String::from("SELECT path, dir FROM file_index WHERE path != ''");
    let mut args: Vec<rusqlite::types::Value> = Vec::new();
    let mut arg = |value: rusqlite::types::Value| {
        args.push(value);
        format!("?{}", args.len())
    };
    if !query.is_empty() {
        sql += &format!(" AND instr(name_lower, {}) > 0", arg(query.to_string().into()));
    }
    if !rel.is_empty() {
        // Paths below `rel` sort between "rel/" and "rel0" ('0' follows '/').
        sql += &format!(" AND path >= {} AND path < {}", arg(format!("{rel}/").into()), arg(format!("{rel}0").into()));
    }
    let bytes = |size: u64| rusqlite::types::Value::Integer(size.min(i64::MAX as u64) as i64);
    let size = narrow.size;
    if narrow.is_set() {
        sql += " AND dir = 0";
    }
    if narrow.formats.is_set() {
        sql += &format!(" AND {}", narrow.formats.sql("name_lower"));
    }
    if size.is_set() {
        if let Some(min) = size.min {
            sql += &format!(" AND size >= {}", arg(bytes(min)));
        }
        if let Some(max) = size.max {
            sql += &format!(" AND size <= {}", arg(bytes(max)));
        }
        sql += " ORDER BY size DESC, path";
    } else {
        sql += " ORDER BY dir DESC, length(path) - length(replace(path, '/', '')), path";
    }
    sql += &format!(" LIMIT {}", arg(rusqlite::types::Value::Integer(limit as i64)));
    let mut stmt = conn.prepare(&sql).map_err(|err| err.to_string())?;
    let rows = stmt
        .query_map(rusqlite::params_from_iter(args.iter()), |row| Ok(NameHit { path: row.get(0)?, dir: row.get(1)? }))
        .map_err(|err| err.to_string())?;
    Ok(rows.filter_map(Result::ok).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search_terms::{Formats, SizeRange};
    use std::fs;

    struct Library {
        root: PathBuf,
        conn: Connection,
    }

    impl Drop for Library {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    fn library() -> Library {
        let root = std::env::temp_dir().join(format!("ownnas-file-index-{}-{}", std::process::id(), rand::random::<u64>()));
        fs::create_dir_all(root.join("lib")).unwrap();
        let conn = crate::db::open(&root.join("ownnas.db")).unwrap();
        Library { root, conn }
    }

    fn scan_all(library: &Library, start: &str, full: bool) -> (u64, u64) {
        scan_telling(library, start, full).0
    }

    /// Also what the scan found added, changed, or gone, in order.
    fn scan_telling(library: &Library, start: &str, full: bool) -> ((u64, u64), Vec<String>) {
        let counts = std::cell::Cell::new((0, 0));
        let found = std::cell::RefCell::new(Vec::new());
        let tell = |rel: &str| found.borrow_mut().push(rel.to_string());
        assert!(scan(&library.conn, &library.root.join("lib"), start, full, &|f, r| counts.set((f, r)), &|_| {}, &|| false, &tell).unwrap());
        let mut found = found.into_inner();
        found.sort();
        (counts.get(), found)
    }

    fn names(library: &Library, query: &str, rel: &str) -> Vec<String> {
        search_names(&library.conn, rel, query, &Narrow::default(), 100).unwrap().into_iter().map(|hit| hit.path).collect()
    }

    /// Let the clock move on, so a change gives a folder a new time.
    fn next_second() {
        std::thread::sleep(Duration::from_millis(20));
    }

    #[test]
    fn indexes_finds_and_follows_changes() {
        let library = library();
        let lib = library.root.join("lib");
        fs::create_dir_all(lib.join("iPod/iPod Photo Cache")).unwrap();
        fs::create_dir_all(lib.join("Photos Library.photoslibrary/resources/Photo Cache")).unwrap();
        fs::create_dir_all(lib.join("docs/old")).unwrap();
        fs::write(lib.join("docs/old/photo cache notes.txt"), b"hello").unwrap();
        scan_all(&library, "", false);
        assert_eq!(names(&library, "photo cache", ""), ["iPod/iPod Photo Cache", "docs/old/photo cache notes.txt"]);
        assert_eq!(names(&library, "photoslibrary", ""), ["Photos Library.photoslibrary"]);
        assert_eq!(names(&library, "cache", "docs"), ["docs/old/photo cache notes.txt"]);

        // Nothing changed: only the folders' times are looked at.
        let (folders, read) = scan_all(&library, "", false);
        assert_eq!((folders, read), (6, 0));
        // Read again in full, nothing is written.
        let changes = library.conn.total_changes();
        scan_all(&library, "", true);
        assert_eq!(library.conn.total_changes(), changes);

        next_second();
        fs::rename(lib.join("docs/old"), lib.join("docs/archive")).unwrap();
        fs::write(lib.join("iPod/new photo cache.jpg"), b"x").unwrap();
        let ((_, read), found) = scan_telling(&library, "", false);
        assert_eq!(read, 3, "docs, iPod, and the renamed folder");
        // What sync clients are told when the folder cannot be watched: a move is the old path
        // gone and the new one (and what is in it) added.
        assert_eq!(found, ["docs/archive", "docs/archive/photo cache notes.txt", "docs/old", "iPod/new photo cache.jpg"]);
        assert!(scan_telling(&library, "", false).1.is_empty(), "nothing new the next time");
        next_second();
        fs::write(lib.join("iPod/new photo cache.jpg"), b"longer").unwrap();
        assert_eq!(scan_telling(&library, "iPod", true).1, ["iPod/new photo cache.jpg"], "a file changed in place, seen when its folder is read");
        assert_eq!(names(&library, "photo cache", ""), ["iPod/iPod Photo Cache", "iPod/new photo cache.jpg", "docs/archive/photo cache notes.txt"]);

        // A full scan of one folder reads it whether or not its time changed.
        let (folders, read) = scan_all(&library, "docs", true);
        assert_eq!((folders, read), (2, 2));

        fs::remove_dir_all(lib.join("docs")).unwrap();
        assert_eq!(scan_telling(&library, "", false).1, ["docs"], "a folder gone is told once, not with each thing in it");
        assert_eq!(names(&library, "notes", ""), Vec::<String>::new());
    }

    #[test]
    fn a_move_between_folders_is_told_at_both_ends() {
        let library = library();
        let lib = library.root.join("lib");
        fs::create_dir_all(lib.join("Inbox")).unwrap();
        fs::create_dir_all(lib.join("Archive/2025")).unwrap();
        fs::write(lib.join("Inbox/report.txt"), b"hi").unwrap();
        scan_all(&library, "", false);
        next_second();
        fs::rename(lib.join("Inbox/report.txt"), lib.join("Archive/2025/report.txt")).unwrap();
        assert_eq!(scan_telling(&library, "", false).1, ["Archive/2025/report.txt", "Inbox/report.txt"]);
    }

    #[test]
    fn changes_on_disk_wait_as_the_folders_they_were_in() {
        let index = Arc::new(FileIndex::default());
        let pending = || index.pending.lock().unwrap().clone();
        index.changed_on_disk(Some("Fotos/2016/IMG_1.jpg"));
        index.changed_on_disk(Some("Fotos/2016/IMG_2.jpg"));
        index.changed_on_disk(Some("Docs/a/b.txt"));
        assert_eq!(pending(), ["Fotos/2016", "Docs/a"]);
        // A folder takes in the changes inside it.
        index.changed_on_disk(Some("Fotos/new"));
        assert_eq!(pending(), ["Docs/a", "Fotos"]);
        index.changed_on_disk(Some("Fotos/2016/x/y.jpg"));
        assert_eq!(pending(), ["Docs/a", "Fotos"]);
        // Missed changes, or a change at the top, mean the whole library.
        index.changed_on_disk(None);
        assert_eq!(pending(), [""]);
        index.changed_on_disk(Some("Docs/c.txt"));
        assert_eq!(pending(), [""]);
    }

    #[test]
    fn a_look_at_a_new_folder_starts_from_the_nearest_indexed_one() {
        let library = library();
        let lib = library.root.join("lib");
        fs::create_dir_all(lib.join("Fotos")).unwrap();
        scan_all(&library, "", false);
        // Made outside OwnNAS: a folder and the folders inside it, all new.
        fs::create_dir_all(lib.join("Fotos/2026/trip")).unwrap();
        fs::write(lib.join("Fotos/2026/trip/beach.jpg"), b"jpg").unwrap();
        let index = FileIndex::default();
        let job = Job { rel: "Fotos/2026/trip".into(), full: false };
        assert!(index.run(&library.root.join("ownnas.db"), &lib, &job, &|| Speed::Fast));
        assert_eq!(names(&library, "beach", ""), ["Fotos/2026/trip/beach.jpg"]);
        assert_eq!(names(&library, "2026", ""), ["Fotos/2026"]);
    }

    #[test]
    fn folder_totals_count_every_level() {
        let library = library();
        let lib = library.root.join("lib");
        fs::create_dir_all(lib.join("Fotos/2016/2016-09-26")).unwrap();
        fs::create_dir_all(lib.join("Fotos2")).unwrap();
        fs::create_dir_all(lib.join("Fotos/Photos.photoslibrary")).unwrap();
        fs::write(lib.join("Fotos/a.jpg"), b"12").unwrap();
        fs::write(lib.join("Fotos/2016/2016-09-26/b.jpg"), b"345").unwrap();
        fs::write(lib.join("Fotos2/c.jpg"), b"6789").unwrap();
        scan_all(&library, "", false);
        let (bytes, files, packages) = folder_total(&library.conn, "Fotos").unwrap().unwrap();
        assert_eq!((bytes, files), (5, 2), "both levels, not Fotos2");
        assert_eq!(packages, ["Fotos/Photos.photoslibrary"]);
        assert_eq!(folder_total(&library.conn, "Fotos/2016").unwrap().map(|t| (t.0, t.1)), Some((3, 1)));
        assert_eq!(folder_total(&library.conn, "").unwrap().map(|t| (t.0, t.1)), Some((9, 3)));
        assert_eq!(folder_total(&library.conn, "Nope").unwrap(), None, "not indexed");
        // Counted as Finder does: hidden names and what is in hidden folders left out.
        fs::create_dir_all(library.root.join("lib/Fotos/.thumbs")).unwrap();
        fs::write(library.root.join("lib/Fotos/.thumbs/x.jpg"), b"x").unwrap();
        fs::write(library.root.join("lib/Fotos/.DS_Store"), b"x").unwrap();
        fs::create_dir_all(library.root.join("lib/Fotos/Empty")).unwrap();
        scan_all(&library, "", true);
        // Fotos: a.jpg and 2016/2016-09-26/b.jpg; folders 2016, 2016-09-26, the photo library, Empty.
        assert_eq!(folder_counts(&library.conn, "Fotos").unwrap(), Some((2, 4)));
        let children = child_counts(&library.conn, &["Fotos".to_string(), "Fotos/Empty".to_string(), "Nope".to_string()]).unwrap();
        assert_eq!(children["Fotos"], (1, 3), "a.jpg; 2016, the photo library, Empty");
        assert_eq!(children["Fotos/Empty"], (0, 0));
        assert!(!children.contains_key("Nope"));
        assert_eq!(folder_counts(&library.conn, "").unwrap(), Some((3, 6)), "and Fotos, Fotos2 and c.jpg");
        assert_eq!(folder_counts(&library.conn, "Nope").unwrap(), None);
    }

    #[test]
    fn finds_files_by_size() {
        let library = library();
        let lib = library.root.join("lib");
        fs::create_dir_all(lib.join("Videos/big")).unwrap();
        fs::create_dir_all(lib.join("Docs")).unwrap();
        fs::write(lib.join("Videos/small clip.mp4"), vec![0u8; 100]).unwrap();
        fs::write(lib.join("Videos/big/long clip.mp4"), vec![0u8; 5000]).unwrap();
        fs::write(lib.join("Videos/big/trailer.mov"), vec![0u8; 2000]).unwrap();
        fs::write(lib.join("Docs/clip notes.txt"), vec![0u8; 3000]).unwrap();
        scan_all(&library, "", false);
        let sized = |query: &str, rel: &str, min: Option<u64>, max: Option<u64>| -> Vec<String> {
            search_names(&library.conn, rel, query, &Narrow { size: SizeRange::new(min, max), ..Narrow::default() }, 100).unwrap().into_iter().map(|hit| hit.path).collect()
        };
        // Largest first, folders left out (their names match too).
        assert_eq!(sized("", "", Some(1000), None), ["Videos/big/long clip.mp4", "Docs/clip notes.txt", "Videos/big/trailer.mov"]);
        assert_eq!(sized("", "", None, Some(2000)), ["Videos/big/trailer.mov", "Videos/small clip.mp4"]);
        assert_eq!(sized("", "", Some(2000), Some(3000)), ["Docs/clip notes.txt", "Videos/big/trailer.mov"], "both ends included");
        // With the name and the folder searched.
        assert_eq!(sized("clip", "", Some(1000), None), ["Videos/big/long clip.mp4", "Docs/clip notes.txt"]);
        assert_eq!(sized("clip", "Videos", Some(1000), None), ["Videos/big/long clip.mp4"]);
        assert_eq!(sized("big", "", Some(1), None), Vec::<String>::new(), "the folder named big is not a file");
        assert_eq!(sized("", "Videos/big", None, Some(u64::MAX)), ["Videos/big/long clip.mp4", "Videos/big/trailer.mov"]);
        // By format, with or without a size or a name.
        let formats = |query: &str, rel: &str, ext: &str, min: Option<u64>| -> Vec<String> {
            let narrow = Narrow { size: SizeRange::new(min, None), formats: Formats::read(ext).unwrap() };
            search_names(&library.conn, rel, query, &narrow, 100).unwrap().into_iter().map(|hit| hit.path).collect()
        };
        assert_eq!(formats("", "", "mp4", None), ["Videos/small clip.mp4", "Videos/big/long clip.mp4"]);
        assert_eq!(formats("clip", "", "txt,mov", None), ["Docs/clip notes.txt"]);
        assert_eq!(formats("", "Videos", "mp4 mov", Some(1000)), ["Videos/big/long clip.mp4", "Videos/big/trailer.mov"]);
        // Without a size, folders still come first.
        assert_eq!(names(&library, "big", ""), ["Videos/big"]);
    }

    #[test]
    fn queued_scans_merge() {
        let index = FileIndex::default();
        index.push(Job { rel: "a/b".into(), full: false });
        index.push(Job { rel: "a".into(), full: true });
        index.push(Job { rel: "a/c".into(), full: true });
        index.push(Job { rel: "".into(), full: false });
        let queue = index.queue.lock().unwrap().clone();
        assert_eq!(queue, [Job { rel: "a".into(), full: true }, Job { rel: "".into(), full: false }]);
        assert!(inside_package("x/Photos Library.photoslibrary/y"));
        assert!(!inside_package("x/photos"));
    }
}
