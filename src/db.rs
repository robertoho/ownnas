use rusqlite::{params, Connection};

use crate::auth::{self, SESSION_SECS};

#[derive(Clone)]
pub struct User {
    pub id: i64,
    pub username: String,
    pub password_hash: String,
    pub is_admin: bool,
    /// Can look at everything and change nothing (never an administrator).
    pub read_only: bool,
    /// Kept to `folders` (never an administrator); with none of them left, it sees nothing.
    pub limited: bool,
    /// The library folders it may use, each read-write or read-only (`limited` accounts only).
    pub folders: Vec<UserFolder>,
    /// Signs in with a code from an authenticator app too.
    pub two_factor: bool,
}

/// The setting saying whose accounts must use two-factor sign-in from outside the local network:
/// "admins" or "everyone" (none: nobody's).
pub const SETTING_TWO_FACTOR_RULE: &str = "two_factor_required";

/// A library folder an account is limited to.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UserFolder {
    pub path: String,
    pub read_only: bool,
}

#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UserInfo {
    pub id: i64,
    pub username: String,
    pub is_admin: bool,
    pub created_at: i64,
    pub read_only: bool,
    pub two_factor: bool,
    pub limited: bool,
    pub folders: Vec<UserFolder>,
}

pub fn open(path: &std::path::Path) -> Result<Connection, String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|_| format!("Could not create {}", parent.display()))?;
    }
    let mut conn = open_file(path)
        .map_err(|_| format!("Could not open the database at {}", path.display()))?;
    crate::db_watch::watch(&mut conn);
    conn.busy_timeout(std::time::Duration::from_secs(5))
        .map_err(|_| "Could not configure SQLite".to_string())?;
    conn.pragma_update(None, "journal_mode", "WAL")
        .map_err(|_| "Could not enable SQLite WAL mode".to_string())?;
    attach_index(&conn, &index_path(path).to_string_lossy())
        .map_err(|_| format!("Could not open the index database at {}", index_path(path).display()))?;
    tune(&conn).map_err(|_| "Could not configure SQLite".to_string())?;
    conn.pragma_update(None, "foreign_keys", "ON")
        .map_err(|_| "Could not enable SQLite foreign keys".to_string())?;
    migrate(&conn)?;
    Ok(conn)
}

/// Opens the file with SQLite's own mutex on: `db_watch::open_reads` asks each connection what
/// it holds from another thread, which is only safe with one.
fn open_file(path: &std::path::Path) -> rusqlite::Result<Connection> {
    use rusqlite::OpenFlags;
    Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE | OpenFlags::SQLITE_OPEN_URI | OpenFlags::SQLITE_OPEN_FULL_MUTEX)
}

/// The second database file, beside the first: what OwnNAS can build again by reading the
/// library (the name and photo indexes, the words in files, photo descriptions, hashes, folder
/// sizes). It takes nearly all the writing, so that can't slow down the rest; it can be deleted
/// to be rebuilt; and backups leave it out. Connections see its tables as their own (it is
/// attached as `idx`), so queries need not say where a table is.
pub const INDEX_FILE: &str = "ownnas-index.db";

/// The tables kept in `INDEX_FILE` (and the full-text table over `content_text`).
const REBUILDABLE: [&str; 6] = ["file_index", "content_text", "media_index", "image_vectors", "file_hashes", "folder_sizes"];

/// `INDEX_FILE` for OwnNAS's database; "<name>-index.db" for one named otherwise (in tests).
pub fn index_path(db: &std::path::Path) -> std::path::PathBuf {
    let stem = db.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    db.with_file_name(format!("{stem}-index.db"))
}

fn attach_index(conn: &Connection, file: &str) -> rusqlite::Result<()> {
    conn.execute("ATTACH DATABASE ?1 AS idx", [file])?;
    conn.query_row("PRAGMA idx.journal_mode = WAL", [], |_| Ok(()))
}

/// The size the write-ahead logs are cut back to once copied into their database. Without a
/// limit a log stays as large as it ever grew.
const WAL_LIMIT: i64 = 64 * 1024 * 1024;

/// What every connection to OwnNAS's databases is set up with: in WAL mode, `NORMAL` commits
/// write the log without waiting for the disk each time (a power cut can lose the last commits,
/// never corrupt the database), and the log is cut back to `WAL_LIMIT` when it is emptied. A
/// larger page cache than SQLite's 2 MB keeps the busy parts of the indexes in memory, and
/// sorting for big queries happens in memory rather than in temporary files.
fn tune(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(&format!(
        "PRAGMA main.synchronous = NORMAL; PRAGMA idx.synchronous = NORMAL;
         PRAGMA main.journal_size_limit = {WAL_LIMIT}; PRAGMA idx.journal_size_limit = {WAL_LIMIT};
         PRAGMA main.cache_size = -8000; PRAGMA idx.cache_size = -24000;
         PRAGMA temp_store = MEMORY;"
    ))
}

/// A further connection to the database (already made by `open`), for background work and
/// anything slow that should not hold up the shared one.
pub fn connect(path: &std::path::Path) -> rusqlite::Result<Connection> {
    let mut conn = open_file(path)?;
    crate::db_watch::watch(&mut conn);
    conn.busy_timeout(std::time::Duration::from_secs(10))?;
    attach_index(&conn, &index_path(path).to_string_lossy())?;
    tune(&conn)?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    Ok(conn)
}

/// The files that make up the databases, with their sizes (0 when missing): the database and
/// its write-ahead log, then the index database and its log.
pub fn file_sizes(path: &std::path::Path) -> [(std::path::PathBuf, u64); 4] {
    let index = index_path(path);
    [path.to_path_buf(), wal_of(path), index.clone(), wal_of(&index)]
        .map(|file| {
            let size = std::fs::metadata(&file).map(|m| m.len()).unwrap_or(0);
            (file, size)
        })
}

/// A write-ahead log larger than this is worth a warning: something keeps it from being emptied.
pub const WAL_WARN: u64 = 1024 * 1024 * 1024;

/// One of the database files, for Settings → Health.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DbFile {
    /// "data" (`ownnas.db`) or "index" (`INDEX_FILE`).
    pub role: &'static str,
    pub name: String,
    pub size: u64,
    /// Its write-ahead log.
    pub wal: u64,
    /// Space inside the file no longer used, which compacting gives back to the disk.
    pub unused: u64,
}

pub fn file_report(conn: &Connection, path: &std::path::Path) -> Vec<DbFile> {
    let [(data, size), (_, wal), (index, index_size), (_, index_wal)] = file_sizes(path);
    let unused = |schema: &str| -> u64 {
        let pages: i64 = conn.query_row(&format!("PRAGMA {schema}.freelist_count"), [], |row| row.get(0)).unwrap_or(0);
        let page: i64 = conn.query_row(&format!("PRAGMA {schema}.page_size"), [], |row| row.get(0)).unwrap_or(0);
        (pages * page).max(0) as u64
    };
    let name = |file: &std::path::Path| file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    vec![
        DbFile { role: "data", name: name(&data), size, wal, unused: unused("main") },
        DbFile { role: "index", name: name(&index), size: index_size, wal: index_wal, unused: unused("idx") },
    ]
}

/// Rewrites both databases without their unused space, then empties the logs the rewrite
/// filled. Needs as much free disk as the larger file, and holds up writing meanwhile.
pub fn compact(conn: &Connection, path: &std::path::Path) -> Result<(), String> {
    conn.execute_batch("VACUUM main; VACUUM idx;").map_err(|err| format!("Could not compact the database: {err}"))?;
    checkpoint(path);
    Ok(())
}

fn wal_of(path: &std::path::Path) -> std::path::PathBuf {
    std::path::PathBuf::from(format!("{}-wal", path.display()))
}

/// Copies the write-ahead logs into their databases and empties the log files, if no one is
/// reading from them. Returns the logs' size before, or `None` when they could not be emptied
/// now (they are then copied as far as they can be, and tried again next time).
pub fn checkpoint(path: &std::path::Path) -> Option<u64> {
    let [_, (_, wal), _, (_, index_wal)] = file_sizes(path);
    // Waits for readers, holding up writers meanwhile: briefly, unless a log has grown large.
    checkpoint_waiting(path, if wal.max(index_wal) > WAL_LIMIT as u64 * 4 { 3000 } else { 500 }, false)
}

/// How far each log was copied the last time it could not be copied to the end, by file.
static COPIED_BEFORE: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<std::path::PathBuf, i64>>> =
    std::sync::LazyLock::new(Default::default);

/// Copies what it can without waiting first. Emptying the log then waits for the reads still
/// on it (up to `wait` ms, holding up writers meanwhile), unless the copy stopped at the same
/// page as last time: a read held that long will not end in a few seconds, and waiting for it
/// each time would only stall every write. `insist` waits anyway.
fn checkpoint_waiting(path: &std::path::Path, wait: u64, insist: bool) -> Option<u64> {
    let [_, (_, wal), _, (_, index_wal)] = file_sizes(path);
    let mut conn = open_file(path).ok()?;
    crate::db_watch::watch(&mut conn);
    attach_index(&conn, &index_path(path).to_string_lossy()).ok()?;
    let mut emptied = true;
    for (schema, size) in [("main", wal), ("idx", index_wal)] {
        let file = if schema == "main" { path.to_path_buf() } else { index_path(path) };
        // (busy, pages in the log, pages copied): pages not copied are held by an open read.
        let run = |mode: &str| -> (i64, i64, i64) {
            conn.query_row(&format!("PRAGMA {schema}.wal_checkpoint({mode})"), [], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
                .unwrap_or((1, -1, -1))
        };
        let _ = conn.busy_timeout(std::time::Duration::ZERO);
        let (mut busy, pages, mut copied) = run("PASSIVE");
        let stuck = {
            let mut before = COPIED_BEFORE.lock().unwrap_or_else(|err| err.into_inner());
            let stuck = copied < pages && before.get(&file) == Some(&copied);
            if copied < pages {
                before.insert(file.clone(), copied);
            } else {
                before.remove(&file);
            }
            stuck
        };
        if busy == 0 && (insist || !stuck) {
            let _ = conn.busy_timeout(std::time::Duration::from_millis(wait));
            (busy, _, copied) = run("TRUNCATE");
            if busy == 0 {
                COPIED_BEFORE.lock().unwrap_or_else(|err| err.into_inner()).remove(&file);
            }
        } else {
            busy = 1;
        }
        let mut known = HOLDERS.lock().unwrap_or_else(|err| err.into_inner());
        known.remove(&file);
        drop(known);
        if busy != 0 {
            emptied = false;
            let holders = other_programs(&file);
            if !holders.is_empty() {
                HOLDERS.lock().unwrap_or_else(|err| err.into_inner()).insert(file.clone(), holders.clone());
            }
            if size > WAL_LIMIT as u64 * 4 {
                let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let mut text = format!(
                    "could not empty the write-ahead log of {name} ({} MB, {copied} of {pages} pages copied); open now:",
                    size / (1024 * 1024)
                );
                if let Some(marks) = read_marks(&file) {
                    text.push_str(&format!(" [{marks}]"));
                }
                let mut open = crate::db_watch::held(std::time::Duration::from_secs(1));
                open.extend(crate::db_watch::open_reads(&file));
                if !holders.is_empty() {
                    text.push_str(&format!(" held by {}: close it, or keep it away from the data folder", holders.join(" and ")));
                } else if open.is_empty() {
                    text.push_str(if cfg!(unix) {
                        " no connection of OwnNAS's has a read open, and no other program holds this file now"
                    } else {
                        " no read in OwnNAS. If the pages copied stay the same, another program has this file open \
                         (a SQLite viewer, or a backup, sync, or antivirus tool): close it, or keep it away from the data folder"
                    });
                }
                for line in open {
                    text.push_str("\n    ");
                    text.push_str(&line);
                }
                crate::db_watch::log(&text);
            }
        }
    }
    emptied.then_some(wal + index_wal)
}

/// Empties the logs as hard as can be done on request: the indexers wait, and it waits for
/// reads even when the copy has not moved since last time. Takes up to half a minute.
pub fn checkpoint_now(path: &std::path::Path) -> Option<u64> {
    crate::db_watch::with_indexing_paused(std::time::Duration::from_secs(20), || checkpoint_waiting(path, 5000, true))
}

/// The programs seen holding a database's logs the last time they could not be emptied.
pub fn log_holders(path: &std::path::Path) -> Vec<String> {
    let known = HOLDERS.lock().unwrap_or_else(|err| err.into_inner());
    let mut names: Vec<String> = [path.to_path_buf(), index_path(path)].iter().filter_map(|file| known.get(file)).flatten().cloned().collect();
    names.dedup();
    names
}

static HOLDERS: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<std::path::PathBuf, Vec<String>>>> =
    std::sync::LazyLock::new(Default::default);

/// The logs' shared memory files, kept open once looked at. On Unix a process loses all its
/// locks on a file when it closes any handle to that file, even one only used to read. Closing
/// one here would drop the locks SQLite holds on it, leaving another program free to think
/// nobody else is using the database.
static SHM_FILES: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<std::path::PathBuf, std::fs::File>>> =
    std::sync::LazyLock::new(Default::default);

fn with_shm<T>(file: &std::path::Path, work: impl FnOnce(&std::fs::File) -> Option<T>) -> Option<T> {
    let shm = std::path::PathBuf::from(format!("{}-shm", file.display()));
    let mut files = SHM_FILES.lock().unwrap_or_else(|err| err.into_inner());
    // SQLite deletes the file when the last connection closes, and makes a new one after.
    #[cfg(unix)]
    if let Some(kept) = files.get(&shm) {
        use std::os::unix::fs::MetadataExt;
        let same = matches!((kept.metadata(), std::fs::metadata(&shm)), (Ok(a), Ok(b)) if a.dev() == b.dev() && a.ino() == b.ino());
        if !same {
            files.remove(&shm);
        }
    }
    let kept = match files.entry(shm) {
        std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
        std::collections::hash_map::Entry::Vacant(entry) => {
            let opened = std::fs::OpenOptions::new().read(true).write(true).open(entry.key()).ok()?;
            entry.insert(opened)
        }
    };
    work(kept)
}

/// The other programs holding a lock that keeps a log from being emptied, as "name (process 12)".
/// The system answers this itself, so it is what is true now rather than a guess. A process is
/// not told of its own locks, so reads inside OwnNAS are not in this list.
#[cfg(unix)]
fn other_programs(file: &std::path::Path) -> Vec<String> {
    use std::os::fd::AsRawFd;
    // Where SQLite's locks start in the file: writing, copying, recovery, then the reader slots.
    // (The byte after them only says a program has the database open.)
    const LOCKS: std::ops::Range<i64> = 120..128;
    let pids = with_shm(file, |shm| {
        let mut pids = Vec::new();
        for byte in LOCKS {
            // SAFETY: flock is plain data, and fcntl only reads and fills in the one passed.
            let mut lock: libc::flock = unsafe { std::mem::zeroed() };
            lock.l_type = libc::F_WRLCK as _;
            lock.l_whence = libc::SEEK_SET as _;
            lock.l_start = byte as _;
            lock.l_len = 1;
            let asked = unsafe { libc::fcntl(shm.as_raw_fd(), libc::F_GETLK, &mut lock) };
            if asked == 0 && i32::from(lock.l_type) != libc::F_UNLCK as i32 && !pids.contains(&lock.l_pid) {
                pids.push(lock.l_pid);
            }
        }
        Some(pids)
    });
    pids.unwrap_or_default().into_iter().map(program_named).collect()
}

#[cfg(not(unix))]
fn other_programs(_file: &std::path::Path) -> Vec<String> {
    Vec::new()
}

#[cfg(unix)]
fn program_named(pid: i32) -> String {
    // No process number comes back from a network disk or across containers.
    if pid <= 0 {
        return "another program".to_string();
    }
    let output = std::process::Command::new("ps").args(["-o", "comm=", "-p", &pid.to_string()]).output();
    let name = output.map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string()).unwrap_or_default();
    let name = name.rsplit('/').next().unwrap_or_default();
    format!("{} (process {pid})", if name.is_empty() { "another program" } else { name })
}

/// What SQLite's shared memory file says of a log: its length, how far it was copied, and the
/// frame each reader slot holds the copy back to (a slot in use at that mark is the read that
/// stops it).
fn read_marks(file: &std::path::Path) -> Option<String> {
    use std::io::{Read, Seek};
    let mut head = [0u8; 132];
    with_shm(file, |mut shm| {
        shm.rewind().ok()?;
        shm.read_exact(&mut head).ok()
    })?;
    let word = |at: usize| u32::from_le_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
    let marks: Vec<String> = (0..5)
        .map(|slot| match word(100 + slot * 4) {
            u32::MAX => "-".to_string(),
            mark => mark.to_string(),
        })
        .collect();
    Some(format!(
        "log frames {}, copied {}, reader slots {}",
        word(16),
        word(96),
        marks.join(" ")
    ))
}

/// Empties the write-ahead logs every few minutes, so they cannot grow while a long read holds
/// back SQLite's own checkpoints. And now and then brings the statistics SQLite plans queries
/// with up to date, as the indexes grow (each table sampled, so it stays quick).
pub fn start_checkpoints(path: std::path::PathBuf) {
    const PAUSE_EVERY: std::time::Duration = std::time::Duration::from_secs(10 * 60);
    let _ = std::thread::Builder::new().name("db-checkpoint".into()).spawn(move || {
        let optimize = || {
            if let Ok(conn) = connect(&path) {
                let _ = conn.execute_batch("PRAGMA analysis_limit = 400; PRAGMA optimize = 0x10002;");
            }
        };
        optimize();
        // Each minute: a read held too long goes in the log, and a log grown large is emptied.
        // Every five minutes the logs are emptied anyway, and the statistics every hour.
        let mut paused_at: Option<std::time::Instant> = None;
        for round in (1..=60).cycle() {
            std::thread::sleep(std::time::Duration::from_secs(60));
            crate::db_watch::report_held();
            let [_, (_, wal), _, (_, index_wal)] = file_sizes(&path);
            let large = wal.max(index_wal) > WAL_LIMIT as u64 * 4;
            if (round % 5 == 0 || large) && checkpoint(&path).is_none() && large && paused_at.is_none_or(|at| at.elapsed() >= PAUSE_EVERY) {
                // The indexers read one after another all day; with them waiting, nothing of
                // OwnNAS's should hold the log back. Not more often than PAUSE_EVERY, in case
                // what does is another program.
                paused_at = Some(std::time::Instant::now());
                let emptied = crate::db_watch::with_indexing_paused(std::time::Duration::from_secs(60), || checkpoint_waiting(&path, 10_000, true));
                if let Some(size) = emptied {
                    crate::db_watch::log(&format!("emptied the write-ahead logs ({} MB) with indexing paused", size / (1024 * 1024)));
                }
            }
            // A log that cannot be emptied grows with every write until the disk is full. The
            // indexes write the most and can wait: they are held back until it is emptied.
            let [_, (_, wal), _, (_, index_wal)] = file_sizes(&path);
            let largest = wal.max(index_wal);
            let free = path.parent().and_then(crate::storage::disk).map_or(u64::MAX, |disk| disk.available);
            let filling = largest > WAL_WARN && (largest > 8 * WAL_WARN || free < 4 * WAL_WARN);
            if crate::db_watch::hold_indexing(filling) {
                crate::db_watch::log(&if filling {
                    format!(
                        "indexing held back: a write-ahead log has grown to {} MB and cannot be emptied ({} MB free on the disk)",
                        largest / (1024 * 1024),
                        free / (1024 * 1024)
                    )
                } else {
                    "indexing goes on: the write-ahead logs were emptied".to_string()
                });
            }
            if round == 60 {
                optimize();
            }
        }
    });
}

/// Moves the rebuildable tables a database from before `INDEX_FILE` still has into it, with
/// their rows (the words read from files and photo descriptions take long to make again), then
/// shrinks the database to what is left. Table by table, each copied before it is dropped: if
/// stopped part way, the next start begins that table again.
fn move_to_index(conn: &Connection) -> Result<(), String> {
    let sql_of = |kind: &str, name: &str| -> Option<String> {
        conn.query_row("SELECT sql FROM main.sqlite_schema WHERE type = ?1 AND name = ?2", [kind, name], |row| row.get(0)).ok()
    };
    let waiting: Vec<&str> = REBUILDABLE.iter().copied().filter(|table| sql_of("table", table).is_some()).collect();
    let fts = sql_of("table", "content_fts").is_some();
    if waiting.is_empty() && !fts {
        return Ok(());
    }
    let started = std::time::Instant::now();
    println!("Database: moving the search and photo indexes to {INDEX_FILE} (once; this can take a few minutes)…");
    let fail = |err: rusqlite::Error| format!("Could not move the indexes to {INDEX_FILE}: {err}");
    for table in waiting {
        let create = sql_of("table", table).unwrap_or_default();
        let Some(rest) = create.strip_prefix("CREATE TABLE ") else { continue };
        let columns: Vec<String> = {
            let mut stmt = conn.prepare("SELECT name FROM pragma_table_info(?1, 'main')").map_err(fail)?;
            let names = stmt.query_map([table], |row| row.get::<_, String>(0)).map_err(fail)?;
            names.filter_map(Result::ok).map(|name| format!("\"{name}\"")).collect()
        };
        let indexes: Vec<String> = {
            let mut stmt = conn
                .prepare("SELECT sql FROM main.sqlite_schema WHERE type = 'index' AND tbl_name = ?1 AND sql IS NOT NULL")
                .map_err(fail)?;
            let found = stmt.query_map([table], |row| row.get::<_, String>(0)).map_err(fail)?;
            found.filter_map(Result::ok).filter_map(|sql| sql.strip_prefix("CREATE INDEX ").map(|rest| format!("CREATE INDEX idx.{rest};"))).collect()
        };
        let columns = columns.join(", ");
        conn.execute_batch(&format!(
            "BEGIN;
             DROP TABLE IF EXISTS idx.{table};
             CREATE TABLE idx.{rest};
             INSERT INTO idx.{table}(rowid, {columns}) SELECT rowid, {columns} FROM main.{table};
             {}
             DROP TABLE main.{table};
             COMMIT;",
            indexes.join("\n")
        ))
        .map_err(|err| {
            let _ = conn.execute_batch("ROLLBACK");
            fail(err)
        })?;
    }
    if fts {
        // Built again from its own words, which keeps it in step with `content_text`'s rows.
        let moved = conn.execute_batch(
            "BEGIN;
             DROP TABLE IF EXISTS idx.content_fts;
             CREATE VIRTUAL TABLE idx.content_fts USING fts5(lower, compact, tokenize = 'trigram');
             INSERT INTO idx.content_fts(rowid, lower, compact) SELECT rowid, lower, compact FROM main.content_fts;
             DROP TABLE main.content_fts;
             COMMIT;",
        );
        if moved.is_err() {
            let _ = conn.execute_batch("ROLLBACK");
            // Not worth failing for: the words are read again into a new one.
            let _ = conn.execute_batch("DROP TABLE IF EXISTS main.content_fts; DELETE FROM idx.content_text;");
        }
    }
    // What the tables took is free space in the database file now: give it back to the disk.
    conn.execute_batch("VACUUM main").map_err(fail)?;
    println!("Database: indexes moved in {:.0?}", started.elapsed());
    Ok(())
}

/// The files of exactly this size, the only ones that can have the same contents.
pub fn paths_of_size(conn: &Connection, size: u64) -> Vec<String> {
    let Ok(mut stmt) = conn.prepare(
        "SELECT path FROM file_index WHERE size = ?1 AND dir = 0
         UNION SELECT path FROM media_index WHERE size = ?1 LIMIT 200",
    ) else {
        return Vec::new();
    };
    let rows = stmt.query_map([size as i64], |row| row.get::<_, String>(0));
    rows.into_iter().flatten().filter_map(Result::ok).collect()
}

/// Which of these photos the index knows to move.
pub fn moving_photos(conn: &Connection, paths: &[String]) -> Vec<String> {
    let mut found = Vec::new();
    for part in paths.chunks(500) {
        let marks = vec!["?"; part.len()].join(",");
        let Ok(mut stmt) = conn.prepare(&format!("SELECT path FROM media_index WHERE motion = 1 AND path IN ({marks})")) else { continue };
        let rows = stmt.query_map(rusqlite::params_from_iter(part), |row| row.get::<_, String>(0));
        found.extend(rows.into_iter().flatten().filter_map(Result::ok));
    }
    found
}

/// The tables in `INDEX_FILE`.
fn index_schema(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS idx.file_index (
            path TEXT PRIMARY KEY,
            parent TEXT,
            name_lower TEXT NOT NULL,
            dir INTEGER NOT NULL,
            size INTEGER NOT NULL,
            mtime INTEGER NOT NULL,
            kind TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx.file_index_parent ON file_index(parent);
        CREATE INDEX IF NOT EXISTS idx.file_index_size ON file_index(size);
        -- Folder sizes add up a whole subtree: a range of paths, read from this index alone.
        CREATE INDEX IF NOT EXISTS idx.file_index_tree ON file_index(path, dir, size);
        CREATE TABLE IF NOT EXISTS idx.content_text (
            path TEXT NOT NULL UNIQUE,
            size INTEGER NOT NULL,
            mtime INTEGER NOT NULL,
            body TEXT NOT NULL,
            indexed_at INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS idx.media_index (
            path TEXT PRIMARY KEY,
            kind TEXT NOT NULL,
            size INTEGER NOT NULL,
            mtime INTEGER NOT NULL,
            taken_at INTEGER NOT NULL,
            date_source TEXT NOT NULL,
            width INTEGER,
            height INTEGER,
            indexed_at INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx.media_index_taken ON media_index(taken_at DESC, path DESC);
        CREATE INDEX IF NOT EXISTS idx.media_index_size ON media_index(size);
        CREATE TABLE IF NOT EXISTS idx.image_vectors (
            path TEXT PRIMARY KEY,
            size INTEGER NOT NULL,
            mtime INTEGER NOT NULL,
            vector BLOB NOT NULL,
            indexed_at INTEGER NOT NULL
        );
        -- Counting the photos described (smart.rs) reads these, not every description.
        CREATE INDEX IF NOT EXISTS idx.image_vectors_current ON image_vectors(path, size, mtime);
        CREATE INDEX IF NOT EXISTS idx.media_index_current ON media_index(path, size, mtime);
        CREATE TABLE IF NOT EXISTS idx.file_hashes (
            path TEXT PRIMARY KEY,
            size INTEGER NOT NULL,
            mtime INTEGER NOT NULL,
            sha256 TEXT NOT NULL,
            hashed_at INTEGER NOT NULL
        );
        -- Difference hashes of photos, to find the ones that look alike (near_dupes.rs).
        CREATE TABLE IF NOT EXISTS idx.photo_hashes (
            path TEXT PRIMARY KEY,
            size INTEGER NOT NULL,
            mtime INTEGER NOT NULL,
            dhash INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS idx.folder_sizes (
            path TEXT PRIMARY KEY,
            bytes INTEGER NOT NULL,
            files INTEGER NOT NULL,
            truncated INTEGER NOT NULL,
            max_mtime INTEGER NOT NULL,
            fingerprint TEXT NOT NULL,
            scanned_at INTEGER NOT NULL
        );
        ",
    )
    .map_err(|_| "Could not create the index database's schema".to_string())
}

fn migrate(conn: &Connection) -> Result<(), String> {
    move_to_index(conn)?;
    index_schema(conn)?;
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS users (
            id INTEGER PRIMARY KEY,
            username TEXT NOT NULL UNIQUE COLLATE NOCASE,
            password_hash TEXT NOT NULL,
            created_at INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS sessions (
            token_hash TEXT PRIMARY KEY,
            user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
            expires_at INTEGER NOT NULL,
            created_at INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS settings (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS sessions_user ON sessions(user_id);
        CREATE TABLE IF NOT EXISTS bookmarks (
            user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
            path TEXT NOT NULL,
            created_at INTEGER NOT NULL,
            PRIMARY KEY (user_id, path)
        );
        CREATE TABLE IF NOT EXISTS recents (
            id INTEGER PRIMARY KEY,
            user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
            path TEXT NOT NULL,
            name TEXT NOT NULL,
            opened_at INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS recents_user ON recents(user_id, opened_at);
        CREATE TABLE IF NOT EXISTS events (
            id INTEGER PRIMARY KEY,
            user_id INTEGER,
            username TEXT,
            action TEXT NOT NULL,
            detail TEXT NOT NULL,
            created_at INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS file_tags (
            path TEXT NOT NULL,
            tag TEXT NOT NULL COLLATE NOCASE,
            created_at INTEGER NOT NULL,
            PRIMARY KEY (path, tag)
        );
        CREATE INDEX IF NOT EXISTS file_tags_tag ON file_tags(tag COLLATE NOCASE);
        CREATE INDEX IF NOT EXISTS file_tags_path ON file_tags(path);
        CREATE TABLE IF NOT EXISTS file_comments (
            id INTEGER PRIMARY KEY,
            path TEXT NOT NULL,
            user_id INTEGER,
            username TEXT NOT NULL,
            body TEXT NOT NULL,
            created_at INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS file_comments_path ON file_comments(path, created_at);
        CREATE TABLE IF NOT EXISTS file_fingerprints (
            path TEXT PRIMARY KEY,
            size INTEGER NOT NULL,
            modified INTEGER NOT NULL,
            noted_at INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS folder_appearance (
            path TEXT PRIMARY KEY,
            color TEXT NOT NULL DEFAULT '',
            icon TEXT NOT NULL DEFAULT 'folder'
        );
        CREATE TABLE IF NOT EXISTS agent_keys (
            id INTEGER PRIMARY KEY,
            token_hash TEXT NOT NULL UNIQUE,
            name TEXT NOT NULL,
            level TEXT NOT NULL DEFAULT 'read',
            user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
            created_at INTEGER NOT NULL,
            expires_at INTEGER,
            revoked_at INTEGER,
            last_used_at INTEGER
        );
        CREATE TABLE IF NOT EXISTS agent_key_folders (
            key_id INTEGER NOT NULL REFERENCES agent_keys(id) ON DELETE CASCADE,
            path TEXT NOT NULL,
            PRIMARY KEY (key_id, path)
        );
        CREATE INDEX IF NOT EXISTS agent_key_folders_path ON agent_key_folders(path);
        -- Folders and files a key may not reach even inside its folders; key_id 0 is every key,
        -- including ones made later.
        CREATE TABLE IF NOT EXISTS agent_key_excludes (
            key_id INTEGER NOT NULL,
            path TEXT NOT NULL,
            PRIMARY KEY (key_id, path)
        );
        CREATE INDEX IF NOT EXISTS agent_key_excludes_path ON agent_key_excludes(path);
        CREATE TABLE IF NOT EXISTS agent_key_log (
            id INTEGER PRIMARY KEY,
            key_id INTEGER NOT NULL,
            key_name TEXT NOT NULL,
            at INTEGER NOT NULL,
            tool TEXT NOT NULL,
            path TEXT NOT NULL,
            detail TEXT NOT NULL,
            outcome TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS agent_key_log_key ON agent_key_log(key_id, id);
        -- Changes asked for by organising agent keys: waiting for approval, made (with how to undo
        -- them), declined, failed, or undone.
        CREATE TABLE IF NOT EXISTS agent_changes (
            id INTEGER PRIMARY KEY,
            key_id INTEGER NOT NULL,
            key_name TEXT NOT NULL,
            at INTEGER NOT NULL,
            tool TEXT NOT NULL,
            arguments TEXT NOT NULL,
            summary TEXT NOT NULL DEFAULT '',
            status TEXT NOT NULL,
            undo TEXT,
            result TEXT NOT NULL DEFAULT '',
            decided_by TEXT NOT NULL DEFAULT '',
            decided_at INTEGER
        );
        CREATE INDEX IF NOT EXISTS agent_changes_key ON agent_changes(key_id, id);
        CREATE INDEX IF NOT EXISTS agent_changes_status ON agent_changes(status);
        CREATE TABLE IF NOT EXISTS protected_paths (
            path TEXT PRIMARY KEY,
            contents INTEGER NOT NULL DEFAULT 0,
            protected_by TEXT NOT NULL DEFAULT '',
            protected_at INTEGER NOT NULL DEFAULT 0
        );
        CREATE TABLE IF NOT EXISTS albums (
            id INTEGER PRIMARY KEY,
            parent_id INTEGER REFERENCES albums(id) ON DELETE CASCADE,
            name TEXT NOT NULL,
            cover_path TEXT,
            created_at INTEGER NOT NULL,
            updated_at INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS albums_parent ON albums(parent_id);
        CREATE TABLE IF NOT EXISTS album_items (
            album_id INTEGER NOT NULL REFERENCES albums(id) ON DELETE CASCADE,
            path TEXT NOT NULL,
            added_at INTEGER NOT NULL,
            added_by TEXT NOT NULL DEFAULT '',
            PRIMARY KEY (album_id, path)
        );
        CREATE INDEX IF NOT EXISTS album_items_path ON album_items(path);
        CREATE TABLE IF NOT EXISTS face_scans (
            path TEXT PRIMARY KEY,
            size INTEGER NOT NULL,
            mtime INTEGER NOT NULL,
            faces INTEGER NOT NULL,
            scanned_at INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS face_scans_current ON face_scans(path, size, mtime);
        CREATE TABLE IF NOT EXISTS people (
            id INTEGER PRIMARY KEY,
            name TEXT,
            hidden INTEGER NOT NULL DEFAULT 0,
            centroid BLOB,
            faces INTEGER NOT NULL DEFAULT 0,
            created_at INTEGER NOT NULL,
            updated_at INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS faces (
            id INTEGER PRIMARY KEY,
            path TEXT NOT NULL,
            x REAL NOT NULL,
            y REAL NOT NULL,
            w REAL NOT NULL,
            h REAL NOT NULL,
            score REAL NOT NULL,
            vector BLOB NOT NULL,
            person_id INTEGER REFERENCES people(id) ON DELETE SET NULL,
            manual INTEGER NOT NULL DEFAULT 0,
            created_at INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS faces_path ON faces(path);
        CREATE INDEX IF NOT EXISTS faces_person ON faces(person_id);
        CREATE TABLE IF NOT EXISTS timeline_hidden (
            path TEXT PRIMARY KEY,
            hidden_at INTEGER NOT NULL,
            hidden_by TEXT NOT NULL DEFAULT ''
        );
        -- Photos marked as low quality in the Gallery: left out like hidden ones, and listed
        -- under Low quality. Here, not in the rebuildable photo index, so a rescan keeps them.
        CREATE TABLE IF NOT EXISTS low_quality (
            path TEXT PRIMARY KEY,
            marked_at INTEGER NOT NULL,
            marked_by TEXT NOT NULL DEFAULT ''
        );
        -- Dates set by hand in the Gallery (photo_dates.rs): a wall clock kept as UTC, which wins
        -- over the camera's and the file name's. Here, not in the rebuildable photo index.
        CREATE TABLE IF NOT EXISTS photo_dates (
            path TEXT PRIMARY KEY,
            taken_at INTEGER NOT NULL,
            set_at INTEGER NOT NULL,
            set_by TEXT NOT NULL DEFAULT ''
        );
        CREATE TABLE IF NOT EXISTS image_versions (
            sha256 TEXT NOT NULL,
            parent TEXT NOT NULL,
            operation TEXT NOT NULL,
            width INTEGER,
            height INTEGER,
            parent_width INTEGER,
            parent_height INTEGER,
            path TEXT NOT NULL,
            parent_path TEXT NOT NULL,
            created_at INTEGER NOT NULL,
            created_by TEXT NOT NULL DEFAULT '',
            PRIMARY KEY (sha256, parent)
        );
        CREATE INDEX IF NOT EXISTS image_versions_parent ON image_versions(parent);
        CREATE TABLE IF NOT EXISTS backup_blocked (
            sha256 TEXT PRIMARY KEY,
            size INTEGER NOT NULL,
            name TEXT NOT NULL,
            path TEXT NOT NULL,
            taken_at INTEGER,
            preview BLOB,
            blocked_at INTEGER NOT NULL,
            blocked_by TEXT NOT NULL DEFAULT ''
        );
        CREATE TABLE IF NOT EXISTS file_versions (
            id INTEGER PRIMARY KEY,
            path TEXT NOT NULL,
            saved_at INTEGER NOT NULL,
            modified INTEGER NOT NULL,
            size INTEGER NOT NULL,
            by TEXT NOT NULL,
            reason TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS file_versions_path ON file_versions(path, saved_at);
        -- Ids are never reused: links and remembered choices keep naming the same workspace.
        CREATE TABLE IF NOT EXISTS workspaces (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            name TEXT NOT NULL,
            created_at INTEGER NOT NULL,
            updated_at INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS workspace_folders (
            workspace_id INTEGER NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
            folder TEXT NOT NULL,
            PRIMARY KEY (workspace_id, folder)
        );
        CREATE INDEX IF NOT EXISTS workspace_folders_folder ON workspace_folders(folder);
        -- Photos and videos picked into a workspace one by one, wherever they are stored.
        CREATE TABLE IF NOT EXISTS workspace_items (
            workspace_id INTEGER NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
            path TEXT NOT NULL,
            added_at INTEGER NOT NULL,
            added_by TEXT NOT NULL DEFAULT '',
            PRIMARY KEY (workspace_id, path)
        );
        CREATE INDEX IF NOT EXISTS workspace_items_path ON workspace_items(path);
        ",
    )
    .map_err(|_| "Could not create the database schema".to_string())?;
    ensure_admin_column(conn)?;
    for column in ["lat", "lon"] {
        let has: bool = conn.prepare("SELECT 1 FROM pragma_table_info('media_index') WHERE name = ?1").and_then(|mut stmt| stmt.exists([column])).unwrap_or(false);
        if !has {
            conn.execute(&format!("ALTER TABLE media_index ADD COLUMN {column} REAL"), [])
                .map_err(|_| "Could not update the photo index".to_string())?;
        }
    }
    // Whether a photo moves (Live and Motion Photos). Empty until the next scan looks, which reads
    // only the ends of the photos, so nothing has to be read again in full for it.
    let has_motion: bool = conn.prepare("SELECT 1 FROM pragma_table_info('media_index') WHERE name = 'motion'").and_then(|mut stmt| stmt.exists([])).unwrap_or(false);
    if !has_motion {
        conn.execute("ALTER TABLE media_index ADD COLUMN motion INTEGER", [])
            .map_err(|_| "Could not update the photo index".to_string())?;
    }
    conn.execute_batch(crate::oauth::SCHEMA).map_err(|_| "Could not set up MCP sign-in".to_string())?;
    conn.execute_batch(crate::remotes::SCHEMA).map_err(|_| "Could not set up the remotes".to_string())?;
    let has_key_limits: bool = conn.prepare("SELECT 1 FROM pragma_table_info('agent_keys') WHERE name = 'tools'").and_then(|mut stmt| stmt.exists([])).unwrap_or(false);
    if !has_key_limits {
        // Per key: the tools it may use (all its level allows when empty), its own limits, and
        // folders it may only read.
        conn.execute_batch(
            "ALTER TABLE agent_keys ADD COLUMN tools TEXT;
             ALTER TABLE agent_keys ADD COLUMN calls_per_minute INTEGER;
             ALTER TABLE agent_keys ADD COLUMN daily_changes INTEGER;
             ALTER TABLE agent_key_folders ADD COLUMN read_only INTEGER NOT NULL DEFAULT 0;",
        )
        .map_err(|_| "Could not update the agent keys".to_string())?;
    }
    let has_extensions: bool = conn.prepare("SELECT 1 FROM pragma_table_info('agent_keys') WHERE name = 'extensions'").and_then(|mut stmt| stmt.exists([])).unwrap_or(false);
    if !has_extensions {
        // Per key: the only file extensions it may see and use (JSON list; NULL for all).
        conn.execute("ALTER TABLE agent_keys ADD COLUMN extensions TEXT", [])
            .map_err(|_| "Could not update the agent keys".to_string())?;
    }
    let has_offers: bool = conn.prepare("SELECT 1 FROM pragma_table_info('agent_key_folders') WHERE name = 'offers'").and_then(|mut stmt| stmt.exists([])).unwrap_or(false);
    if !has_offers {
        // A folder a key may only read can still take its files as offers, for a person to
        // accept or decline (`mcp_offers.rs`).
        conn.execute("ALTER TABLE agent_key_folders ADD COLUMN offers INTEGER NOT NULL DEFAULT 0", [])
            .map_err(|_| "Could not update the agent keys".to_string())?;
    }
    let has_approve: bool = conn.prepare("SELECT 1 FROM pragma_table_info('agent_keys') WHERE name = 'approve'").and_then(|mut stmt| stmt.exists([])).unwrap_or(false);
    if !has_approve {
        // Organising keys can wait for a person to approve each change.
        conn.execute("ALTER TABLE agent_keys ADD COLUMN approve INTEGER NOT NULL DEFAULT 0", [])
            .map_err(|_| "Could not update the agent keys".to_string())?;
    }
    let has_scopes: bool = conn.prepare("SELECT 1 FROM pragma_table_info('agent_keys') WHERE name = 'scope_files'").and_then(|mut stmt| stmt.exists([])).unwrap_or(false);
    if !has_scopes {
        // What a key may do, each on its own instead of one level, so any can be given or
        // taken away later. Every key keeps what its level gave it: all read files, and
        // organising and writing keys could add to the journal.
        conn.execute_batch(
            "BEGIN;
             ALTER TABLE agent_keys ADD COLUMN scope_files INTEGER NOT NULL DEFAULT 1;
             ALTER TABLE agent_keys ADD COLUMN scope_journal INTEGER NOT NULL DEFAULT 0;
             ALTER TABLE agent_keys ADD COLUMN scope_organise INTEGER NOT NULL DEFAULT 0;
             ALTER TABLE agent_keys ADD COLUMN scope_write INTEGER NOT NULL DEFAULT 0;
             UPDATE agent_keys SET
                 scope_journal = level IN ('journal', 'organise', 'write'),
                 scope_organise = level IN ('organise', 'write'),
                 scope_write = level = 'write';
             COMMIT;",
        )
        .map_err(|_| "Could not update the agent keys".to_string())?;
    }
    let has_upload_limit: bool = conn.prepare("SELECT 1 FROM pragma_table_info('agent_keys') WHERE name = 'upload_mb'").and_then(|mut stmt| stmt.exists([])).unwrap_or(false);
    if !has_upload_limit {
        // Per key: the largest file it may upload, in MB (NULL for no limit).
        conn.execute_batch("ALTER TABLE agent_keys ADD COLUMN upload_mb INTEGER;")
            .map_err(|_| "Could not update the agent keys".to_string())?;
    }
    let has_workspace: bool = conn.prepare("SELECT 1 FROM pragma_table_info('albums') WHERE name = 'workspace_id'").and_then(|mut stmt| stmt.exists([])).unwrap_or(false);
    if !has_workspace {
        // Albums belong to a Gallery workspace, or to none (they show under All).
        conn.execute_batch(
            "ALTER TABLE albums ADD COLUMN workspace_id INTEGER REFERENCES workspaces(id) ON DELETE SET NULL;
             CREATE INDEX IF NOT EXISTS albums_workspace ON albums(workspace_id);",
        )
        .map_err(|_| "Could not update albums".to_string())?;
    }
    let version: i64 = conn
        .query_row("SELECT value FROM settings WHERE key = 'schema_version'", [], |row| row.get::<_, String>(0))
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    if version < 13 {
        // Photo sizes now follow the camera's rotation (portrait photos were stored as landscape):
        // have the next scan read every photo again.
        conn.execute("UPDATE media_index SET mtime = -1 WHERE kind = 'image'", [])
            .map_err(|_| "Could not update the photo index".to_string())?;
    }
    if version < 14 {
        // Videos now have the date they were filmed, and photos and videos where: read them all
        // again on the next scan.
        conn.execute("UPDATE media_index SET mtime = -1", [])
            .map_err(|_| "Could not update the photo index".to_string())?;
    }
    if version < 15 {
        // Photos and videos without a date inside can now take the one in their names
        // (IMG-20210201-WA0003.jpg): read those again on the next scan (only those).
        conn.execute("UPDATE media_index SET mtime = -1 WHERE date_source = 'file'", [])
            .map_err(|_| "Could not update the photo index".to_string())?;
    }
    crate::folder_notes::ensure(conn)?;
    crate::folder_ask::ensure(conn)?;
    crate::doc_meaning::ensure(conn)?;
    crate::folder_history::ensure(conn)?;
    // An index database deleted to be rebuilt: the name index is not complete any more.
    conn.execute(
        "DELETE FROM settings WHERE key = ?1 AND NOT EXISTS (SELECT 1 FROM file_index)",
        [crate::file_index::SETTING_COMPLETE],
    )
    .map_err(|_| "Could not update the settings".to_string())?;
    conn.execute(
        "INSERT INTO settings(key, value) VALUES('schema_version', '15')
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        [],
    )
    .map_err(|_| "Could not store the schema version".to_string())?;
    Ok(())
}

fn ensure_admin_column(conn: &Connection) -> Result<(), String> {
    let has_admin: bool = conn
        .prepare("PRAGMA table_info(users)")
        .and_then(|mut stmt| {
            let rows = stmt.query_map([], |row| row.get::<_, String>(1))?;
            for name in rows.flatten() {
                if name == "is_admin" {
                    return Ok(true);
                }
            }
            Ok(false)
        })
        .unwrap_or(false);
    if !has_admin {
        conn.execute(
            "ALTER TABLE users ADD COLUMN is_admin INTEGER NOT NULL DEFAULT 0",
            [],
        )
        .map_err(|_| "Could not add the admin column".to_string())?;
    }
    // Two-factor sign-in: the authenticator secret (and one being set up), the last code's
    // step (a code signs in once), and the one-time recovery codes, kept as hashes.
    for (column, kind) in [("totp_secret", "TEXT"), ("totp_pending", "TEXT"), ("totp_used_step", "INTEGER NOT NULL DEFAULT 0"), ("read_only", "INTEGER NOT NULL DEFAULT 0"), ("folder_limited", "INTEGER NOT NULL DEFAULT 0")] {
        let has: bool = conn
            .prepare(&format!("SELECT 1 FROM pragma_table_info('users') WHERE name = '{column}'"))
            .and_then(|mut stmt| stmt.exists([]))
            .unwrap_or(false);
        if !has {
            conn.execute(&format!("ALTER TABLE users ADD COLUMN {column} {kind}"), [])
                .map_err(|_| "Could not update the accounts table".to_string())?;
        }
    }
    // The folders a limited account may use (`users.folder_limited`), as library paths that
    // follow moves and renames like other path metadata.
    conn.execute(
        "CREATE TABLE IF NOT EXISTS user_folders (
            user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
            path TEXT NOT NULL,
            read_only INTEGER NOT NULL DEFAULT 0,
            PRIMARY KEY (user_id, path)
        )",
        [],
    )
    .map_err(|_| "Could not add folder limits to the accounts".to_string())?;
    conn.execute(
        "CREATE TABLE IF NOT EXISTS recovery_codes (
            user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
            code_hash TEXT NOT NULL,
            PRIMARY KEY (user_id, code_hash)
        )",
        [],
    )
    .map_err(|_| "Could not add recovery codes".to_string())?;
    let admins: i64 = conn
        .query_row("SELECT COUNT(*) FROM users WHERE is_admin = 1", [], |row| row.get(0))
        .unwrap_or(0);
    if admins == 0 {
        // Existing installs: promote the oldest account so Settings stays reachable.
        conn.execute(
            "UPDATE users SET is_admin = 1
             WHERE id = (SELECT id FROM users ORDER BY id ASC LIMIT 1)",
            [],
        )
        .map_err(|_| "Could not promote the first administrator".to_string())?;
    }
    Ok(())
}

pub fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub fn get_setting(conn: &Connection, key: &str) -> Result<Option<String>, String> {
    conn.query_row("SELECT value FROM settings WHERE key = ?1", params![key], |row| row.get(0))
        .map(Some)
        .or_else(|err| match err {
            rusqlite::Error::QueryReturnedNoRows => Ok(None),
            _ => Err("Could not read a setting".to_string()),
        })
}

pub fn set_setting(conn: &Connection, key: &str, value: Option<&str>) -> Result<(), String> {
    let result = match value {
        Some(value) => conn.execute(
            "INSERT INTO settings(key, value) VALUES(?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        ),
        None => conn.execute("DELETE FROM settings WHERE key = ?1", params![key]),
    };
    result.map(|_| ()).map_err(|_| "Could not save a setting".to_string())
}

/// This installation's id: random, made the first time it is asked for, and kept in its
/// database, so it stays the same when the server's address or library folder changes. The
/// apps compare it to tell that a new address leads to the same server.
pub fn server_id(conn: &Connection) -> Result<String, String> {
    let fresh = format!("{:032x}", rand::random::<u128>());
    conn.execute("INSERT OR IGNORE INTO settings(key, value) VALUES('server_id', ?1)", params![fresh])
        .map_err(|_| "Could not save a setting".to_string())?;
    get_setting(conn, "server_id")?.ok_or_else(|| "Could not read a setting".to_string())
}

pub fn count_users(conn: &Connection) -> Result<i64, String> {
    conn.query_row("SELECT COUNT(*) FROM users", [], |row| row.get(0))
        .map_err(|_| "Could not read users".to_string())
}

pub fn list_users(conn: &Connection) -> Result<Vec<String>, String> {
    Ok(list_user_infos(conn)?
        .into_iter()
        .map(|user| user.username)
        .collect())
}

pub fn list_user_infos(conn: &Connection) -> Result<Vec<UserInfo>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, username, is_admin, created_at, read_only, totp_secret IS NOT NULL, folder_limited
             FROM users
             ORDER BY username COLLATE NOCASE",
        )
        .map_err(|_| "Could not read users".to_string())?;
    let rows = stmt
        .query_map([], |row| {
            Ok(UserInfo {
                id: row.get(0)?,
                username: row.get(1)?,
                is_admin: row.get::<_, i64>(2)? != 0,
                created_at: row.get(3)?,
                read_only: row.get::<_, i64>(4)? != 0,
                two_factor: row.get(5)?,
                limited: row.get::<_, i64>(6)? != 0,
                folders: Vec::new(),
            })
        })
        .map_err(|_| "Could not read users".to_string())?;
    let mut infos = rows.collect::<Result<Vec<_>, _>>()
        .map_err(|_| "Could not read users".to_string())?;
    for info in &mut infos {
        if info.limited {
            info.folders = user_folders(conn, info.id)?;
        }
    }
    Ok(infos)
}

/// The folders an account is limited to (whether it is limited is `User::limited`).
pub fn user_folders(conn: &Connection, user_id: i64) -> Result<Vec<UserFolder>, String> {
    let fail = |_| "Could not read the account's folders".to_string();
    let mut stmt = conn
        .prepare("SELECT path, read_only FROM user_folders WHERE user_id = ?1 ORDER BY path")
        .map_err(fail)?;
    let rows = stmt
        .query_map([user_id], |row| Ok(UserFolder { path: row.get(0)?, read_only: row.get::<_, i64>(1)? != 0 }))
        .map_err(fail)?;
    rows.collect::<Result<Vec<_>, _>>().map_err(fail)
}

/// Limits an account to `folders` (library paths, already checked), or with `None` gives it the
/// whole library again. Administrators cannot be limited.
pub fn set_user_folders(conn: &mut Connection, username: &str, folders: Option<&[UserFolder]>) -> Result<(), String> {
    let user = find_user(conn, username)?.ok_or_else(|| "That user does not exist".to_string())?;
    if folders.is_some() && user.is_admin {
        return Err("An administrator cannot be limited to some folders. Take away administrator access first.".into());
    }
    let fail = |_| "Could not update the account".to_string();
    let tx = conn.transaction().map_err(fail)?;
    tx.execute("DELETE FROM user_folders WHERE user_id = ?1", [user.id]).map_err(fail)?;
    for folder in folders.unwrap_or_default() {
        tx.execute(
            "INSERT OR REPLACE INTO user_folders(user_id, path, read_only) VALUES (?1, ?2, ?3)",
            params![user.id, folder.path, folder.read_only],
        )
        .map_err(fail)?;
    }
    tx.execute("UPDATE users SET folder_limited = ?1 WHERE id = ?2", params![folders.is_some(), user.id]).map_err(fail)?;
    tx.commit().map_err(fail)
}

pub fn count_admins(conn: &Connection) -> Result<i64, String> {
    conn.query_row("SELECT COUNT(*) FROM users WHERE is_admin = 1", [], |row| row.get(0))
        .map_err(|_| "Could not read administrators".to_string())
}

pub fn create_user(conn: &Connection, username: &str, password: &str) -> Result<(), String> {
    let make_admin = count_users(conn)? == 0;
    create_user_with_admin(conn, username, password, make_admin)
}

pub fn create_user_with_admin(
    conn: &Connection,
    username: &str,
    password: &str,
    is_admin: bool,
) -> Result<(), String> {
    auth::validate_username(username).map_err(|e| e.to_string())?;
    auth::validate_password(password).map_err(|e| e.to_string())?;
    let hash = auth::hash_password(password)?;
    let now = now_secs();
    let admin = if count_users(conn)? == 0 { true } else { is_admin };
    conn.execute(
        "INSERT INTO users(username, password_hash, created_at, is_admin) VALUES(?1, ?2, ?3, ?4)",
        params![username.trim(), hash, now, if admin { 1 } else { 0 }],
    )
    .map_err(|err| {
        if err.to_string().contains("UNIQUE") {
            "That username already exists".to_string()
        } else {
            "Could not save the user".to_string()
        }
    })?;
    Ok(())
}

pub fn find_user(conn: &Connection, username: &str) -> Result<Option<User>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, username, password_hash, is_admin, read_only, folder_limited, totp_secret IS NOT NULL FROM users WHERE username = ?1",
        )
        .map_err(|_| "Could not read users".to_string())?;
    let mut rows = stmt
        .query(params![username.trim()])
        .map_err(|_| "Could not read users".to_string())?;
    if let Some(row) = rows.next().map_err(|_| "Could not read users".to_string())? {
        Ok(Some(with_folders(conn, User {
            id: row.get(0).map_err(|_| "Could not read users".to_string())?,
            username: row.get(1).map_err(|_| "Could not read users".to_string())?,
            password_hash: row.get(2).map_err(|_| "Could not read users".to_string())?,
            is_admin: row.get::<_, i64>(3).map_err(|_| "Could not read users".to_string())? != 0,
            read_only: row.get::<_, i64>(4).map_err(|_| "Could not read users".to_string())? != 0,
            limited: row.get::<_, i64>(5).map_err(|_| "Could not read users".to_string())? != 0,
            folders: Vec::new(),
            two_factor: row.get::<_, i64>(6).map_err(|_| "Could not read users".to_string())? != 0,
        })?))
    } else {
        Ok(None)
    }
}

pub fn set_password(conn: &Connection, username: &str, password: &str) -> Result<(), String> {
    auth::validate_password(password).map_err(|e| e.to_string())?;
    let user = find_user(conn, username)?.ok_or_else(|| "That user does not exist".to_string())?;
    let hash = auth::hash_password(password)?;
    conn.execute(
        "UPDATE users SET password_hash = ?1 WHERE id = ?2",
        params![hash, user.id],
    )
    .map_err(|_| "Could not update the password".to_string())?;
    conn.execute("DELETE FROM sessions WHERE user_id = ?1", params![user.id])
        .map_err(|_| "Could not sign existing sessions out".to_string())?;
    Ok(())
}

pub fn delete_user(conn: &Connection, username: &str) -> Result<(), String> {
    let user = find_user(conn, username)?.ok_or_else(|| "That user does not exist".to_string())?;
    if user.is_admin && count_admins(conn)? <= 1 {
        return Err("Cannot remove the last administrator".into());
    }
    let _ = conn.execute("DELETE FROM recovery_codes WHERE user_id = ?1", params![user.id]);
    let _ = conn.execute("DELETE FROM user_folders WHERE user_id = ?1", params![user.id]);
    let changed = conn
        .execute("DELETE FROM users WHERE username = ?1", params![username.trim()])
        .map_err(|_| "Could not delete the user".to_string())?;
    if changed == 0 {
        return Err("That user does not exist".into());
    }
    Ok(())
}

pub fn set_user_admin(conn: &Connection, username: &str, is_admin: bool) -> Result<(), String> {
    let user = find_user(conn, username)?.ok_or_else(|| "That user does not exist".to_string())?;
    if user.is_admin && !is_admin && count_admins(conn)? <= 1 {
        return Err("Cannot remove the last administrator".into());
    }
    // An administrator changes settings, so is never read-only.
    conn.execute(
        "UPDATE users SET is_admin = ?1, read_only = CASE WHEN ?1 = 1 THEN 0 ELSE read_only END,
             folder_limited = CASE WHEN ?1 = 1 THEN 0 ELSE folder_limited END WHERE id = ?2",
        params![if is_admin { 1 } else { 0 }, user.id],
    )
    .map_err(|_| "Could not update the administrator flag".to_string())?;
    Ok(())
}

/// A read-only account looks at everything and changes nothing. Administrators cannot be.
pub fn set_user_read_only(conn: &Connection, username: &str, read_only: bool) -> Result<(), String> {
    let user = find_user(conn, username)?.ok_or_else(|| "That user does not exist".to_string())?;
    if read_only && user.is_admin {
        return Err("An administrator cannot be read-only. Take away administrator access first.".into());
    }
    conn.execute("UPDATE users SET read_only = ?1 WHERE id = ?2", params![read_only, user.id])
        .map_err(|_| "Could not update the account".to_string())?;
    Ok(())
}

pub fn create_session(conn: &Connection, user_id: i64) -> Result<String, String> {
    purge_expired(conn)?;
    let token = auth::new_token();
    let now = now_secs();
    conn.execute(
        "INSERT INTO sessions(token_hash, user_id, expires_at, created_at) VALUES(?1, ?2, ?3, ?4)",
        params![auth::token_hash(&token), user_id, now + SESSION_SECS, now],
    )
    .map_err(|_| "Could not create a session".to_string())?;
    Ok(token)
}

/// A limited account with its folders read in.
fn with_folders(conn: &Connection, mut user: User) -> Result<User, String> {
    if user.limited {
        user.folders = user_folders(conn, user.id)?;
    }
    Ok(user)
}

pub fn user_for_token(conn: &Connection, token: &str) -> Result<Option<User>, String> {
    let now = now_secs();
    let mut stmt = conn
        .prepare(
            "SELECT u.id, u.username, u.password_hash, u.is_admin, u.read_only, u.folder_limited, u.totp_secret IS NOT NULL
             FROM sessions s
             JOIN users u ON u.id = s.user_id
             WHERE s.token_hash = ?1 AND s.expires_at > ?2",
        )
        .map_err(|_| "Could not read the session".to_string())?;
    let mut rows = stmt
        .query(params![auth::token_hash(token), now])
        .map_err(|_| "Could not read the session".to_string())?;
    if let Some(row) = rows
        .next()
        .map_err(|_| "Could not read the session".to_string())?
    {
        // Sliding expiry: a session (such as a sync client's token) stays valid while in use.
        let _ = conn.execute(
            "UPDATE sessions SET expires_at = ?1 WHERE token_hash = ?2 AND expires_at < ?3",
            params![now + SESSION_SECS, auth::token_hash(token), now + SESSION_SECS / 2],
        );
        Ok(Some(with_folders(conn, User {
            id: row.get(0).map_err(|_| "Could not read the session".to_string())?,
            username: row.get(1).map_err(|_| "Could not read the session".to_string())?,
            password_hash: row.get(2).map_err(|_| "Could not read the session".to_string())?,
            is_admin: row.get::<_, i64>(3).map_err(|_| "Could not read the session".to_string())? != 0,
            read_only: row.get::<_, i64>(4).map_err(|_| "Could not read the session".to_string())? != 0,
            limited: row.get::<_, i64>(5).map_err(|_| "Could not read the session".to_string())? != 0,
            folders: Vec::new(),
            two_factor: row.get::<_, i64>(6).map_err(|_| "Could not read the session".to_string())? != 0,
        })?))
    } else {
        Ok(None)
    }
}

pub fn delete_session(conn: &Connection, token: &str) -> Result<(), String> {
    conn.execute(
        "DELETE FROM sessions WHERE token_hash = ?1",
        params![auth::token_hash(token)],
    )
    .map_err(|_| "Could not sign out".to_string())?;
    Ok(())
}

/// An account's two-factor sign-in: its secret (when on), one being set up, and the step of
/// the last code used.
pub struct TwoFactor {
    pub secret: Option<String>,
    pub pending: Option<String>,
    pub used_step: i64,
}

pub fn two_factor(conn: &Connection, user_id: i64) -> TwoFactor {
    conn.query_row("SELECT totp_secret, totp_pending, totp_used_step FROM users WHERE id = ?1", params![user_id], |row| {
        Ok(TwoFactor { secret: row.get(0)?, pending: row.get(1)?, used_step: row.get(2)? })
    })
    .unwrap_or(TwoFactor { secret: None, pending: None, used_step: 0 })
}

pub fn set_two_factor_pending(conn: &Connection, user_id: i64, secret: Option<&str>) -> Result<(), String> {
    conn.execute("UPDATE users SET totp_pending = ?2 WHERE id = ?1", params![user_id, secret])
        .map(|_| ())
        .map_err(|_| "Could not save two-factor sign-in".to_string())
}

/// Turns it on with the secret being set up, which a right code has just confirmed.
pub fn enable_two_factor(conn: &Connection, user_id: i64, used_step: i64) -> Result<(), String> {
    conn.execute(
        "UPDATE users SET totp_secret = totp_pending, totp_pending = NULL, totp_used_step = ?2 WHERE id = ?1 AND totp_pending IS NOT NULL",
        params![user_id, used_step],
    )
    .map_err(|_| "Could not turn on two-factor sign-in".to_string())
    .and_then(|changed| if changed == 1 { Ok(()) } else { Err("Start setting up two-factor sign-in again".to_string()) })
}

pub fn disable_two_factor(conn: &Connection, user_id: i64) -> Result<(), String> {
    conn.execute("UPDATE users SET totp_secret = NULL, totp_pending = NULL, totp_used_step = 0 WHERE id = ?1", params![user_id])
        .and_then(|_| conn.execute("DELETE FROM recovery_codes WHERE user_id = ?1", params![user_id]))
        .map(|_| ())
        .map_err(|_| "Could not turn off two-factor sign-in".to_string())
}

pub fn set_two_factor_used(conn: &Connection, user_id: i64, step: i64) {
    let _ = conn.execute("UPDATE users SET totp_used_step = ?2 WHERE id = ?1 AND totp_used_step < ?2", params![user_id, step]);
}

/// Replaces the account's recovery codes with these (given as hashes).
pub fn set_recovery_codes(conn: &Connection, user_id: i64, hashes: &[String]) -> Result<(), String> {
    let tx = conn.unchecked_transaction().map_err(|_| "Could not save the recovery codes".to_string())?;
    tx.execute("DELETE FROM recovery_codes WHERE user_id = ?1", params![user_id]).map_err(|_| "Could not save the recovery codes".to_string())?;
    for hash in hashes {
        tx.execute("INSERT OR IGNORE INTO recovery_codes(user_id, code_hash) VALUES (?1, ?2)", params![user_id, hash])
            .map_err(|_| "Could not save the recovery codes".to_string())?;
    }
    tx.commit().map_err(|_| "Could not save the recovery codes".to_string())
}

/// Uses up a recovery code: true when it was one of the account's.
pub fn use_recovery_code(conn: &Connection, user_id: i64, hash: &str) -> bool {
    conn.execute("DELETE FROM recovery_codes WHERE user_id = ?1 AND code_hash = ?2", params![user_id, hash]).is_ok_and(|n| n == 1)
}

pub fn recovery_codes_left(conn: &Connection, user_id: i64) -> i64 {
    conn.query_row("SELECT COUNT(*) FROM recovery_codes WHERE user_id = ?1", params![user_id], |row| row.get(0)).unwrap_or(0)
}

pub fn delete_other_sessions(conn: &Connection, user_id: i64, keep_token: &str) -> Result<(), String> {
    conn.execute(
        "DELETE FROM sessions WHERE user_id = ?1 AND token_hash != ?2",
        params![user_id, auth::token_hash(keep_token)],
    )
    .map_err(|_| "Could not update sessions".to_string())?;
    Ok(())
}

use serde::Serialize;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Recent {
    pub path: String,
    pub name: String,
    pub opened_at: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    pub username: String,
    pub action: String,
    pub detail: String,
    pub created_at: i64,
}

pub fn add_bookmark(conn: &Connection, user_id: i64, path: &str) -> Result<(), String> {
    conn.execute(
        "INSERT INTO bookmarks(user_id, path, created_at) VALUES(?1, ?2, ?3)
         ON CONFLICT(user_id, path) DO NOTHING",
        params![user_id, path, now_secs()],
    )
    .map_err(|_| "Could not save the bookmark".to_string())?;
    Ok(())
}

pub fn remove_bookmark(conn: &Connection, user_id: i64, path: &str) -> Result<(), String> {
    conn.execute(
        "DELETE FROM bookmarks WHERE user_id = ?1 AND path = ?2",
        params![user_id, path],
    )
    .map_err(|_| "Could not remove the bookmark".to_string())?;
    Ok(())
}

pub fn list_bookmarks(conn: &Connection, user_id: i64) -> Result<Vec<String>, String> {
    let mut stmt = conn
        .prepare("SELECT path FROM bookmarks WHERE user_id = ?1 ORDER BY created_at DESC")
        .map_err(|_| "Could not read bookmarks".to_string())?;
    let rows = stmt
        .query_map(params![user_id], |row| row.get(0))
        .map_err(|_| "Could not read bookmarks".to_string())?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|_| "Could not read bookmarks".to_string())
}

pub fn touch_recent(conn: &Connection, user_id: i64, path: &str, name: &str) -> Result<(), String> {
    conn.execute(
        "DELETE FROM recents WHERE user_id = ?1 AND path = ?2",
        params![user_id, path],
    )
    .map_err(|_| "Could not update recent files".to_string())?;
    conn.execute(
        "INSERT INTO recents(user_id, path, name, opened_at) VALUES(?1, ?2, ?3, ?4)",
        params![user_id, path, name, now_secs()],
    )
    .map_err(|_| "Could not update recent files".to_string())?;
    conn.execute(
        "DELETE FROM recents WHERE user_id = ?1 AND id NOT IN (
            SELECT id FROM recents WHERE user_id = ?1 ORDER BY opened_at DESC LIMIT 30
        )",
        params![user_id],
    )
    .map_err(|_| "Could not update recent files".to_string())?;
    Ok(())
}

pub fn list_recent(conn: &Connection, user_id: i64) -> Result<Vec<Recent>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT path, name, opened_at FROM recents
             WHERE user_id = ?1 ORDER BY opened_at DESC LIMIT 30",
        )
        .map_err(|_| "Could not read recent files".to_string())?;
    let rows = stmt
        .query_map(params![user_id], |row| {
            Ok(Recent {
                path: row.get(0)?,
                name: row.get(1)?,
                opened_at: row.get(2)?,
            })
        })
        .map_err(|_| "Could not read recent files".to_string())?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|_| "Could not read recent files".to_string())
}

pub fn log_event(
    conn: &Connection,
    user_id: Option<i64>,
    username: &str,
    action: &str,
    detail: &str,
) -> Result<(), String> {
    conn.execute(
        "INSERT INTO events(user_id, username, action, detail, created_at)
         VALUES(?1, ?2, ?3, ?4, ?5)",
        params![user_id, username, action, detail, now_secs()],
    )
    .map_err(|_| "Could not write the activity log".to_string())?;
    conn.execute(
        "DELETE FROM events WHERE id NOT IN (SELECT id FROM events ORDER BY id DESC LIMIT 300)",
        [],
    )
    .map_err(|_| "Could not trim the activity log".to_string())?;
    Ok(())
}

pub fn list_events(conn: &Connection) -> Result<Vec<Event>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT username, action, detail, created_at FROM events
             ORDER BY id DESC LIMIT 80",
        )
        .map_err(|_| "Could not read the activity log".to_string())?;
    let rows = stmt
        .query_map([], |row| {
            Ok(Event {
                username: row.get::<_, Option<String>>(0)?.unwrap_or_default(),
                action: row.get(1)?,
                detail: row.get(2)?,
                created_at: row.get(3)?,
            })
        })
        .map_err(|_| "Could not read the activity log".to_string())?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|_| "Could not read the activity log".to_string())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Comment {
    pub id: i64,
    pub username: String,
    pub body: String,
    pub created_at: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Annotations {
    pub path: String,
    pub tags: Vec<String>,
    pub comments: Vec<Comment>,
    pub changed: bool,
    pub noted_at: Option<i64>,
    pub noted_size: Option<i64>,
    pub noted_modified: Option<i64>,
    pub current_size: i64,
    pub current_modified: i64,
}

pub fn normalize_tag(raw: &str) -> Result<String, String> {
    let tag = raw.trim();
    if tag.is_empty() {
        return Err("Enter a tag".into());
    }
    if tag.len() > 48 {
        return Err("Tags must be 48 characters or fewer".into());
    }
    if tag.contains('/') || tag.contains('\0') {
        return Err("That tag contains invalid characters".into());
    }
    Ok(tag.to_string())
}

pub fn normalize_comment(raw: &str) -> Result<String, String> {
    let body = raw.trim();
    if body.is_empty() {
        return Err("Enter a comment".into());
    }
    if body.len() > 4000 {
        return Err("Comments must be 4000 characters or fewer".into());
    }
    Ok(body.to_string())
}

pub fn list_annotations(
    conn: &Connection,
    path: &str,
    current_size: i64,
    current_modified: i64,
) -> Result<Annotations, String> {
    let fingerprint = get_fingerprint(conn, path)?;
    let changed = match &fingerprint {
        Some(fp) => fp.size != current_size || fp.modified != current_modified,
        None => false,
    };
    Ok(Annotations {
        path: path.to_string(),
        tags: list_tags(conn, path)?,
        comments: list_comments(conn, path)?,
        changed,
        noted_at: fingerprint.as_ref().map(|fp| fp.noted_at),
        noted_size: fingerprint.as_ref().map(|fp| fp.size),
        noted_modified: fingerprint.as_ref().map(|fp| fp.modified),
        current_size,
        current_modified,
    })
}

struct Fingerprint {
    size: i64,
    modified: i64,
    noted_at: i64,
}

fn get_fingerprint(conn: &Connection, path: &str) -> Result<Option<Fingerprint>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT size, modified, noted_at FROM file_fingerprints WHERE path = ?1",
        )
        .map_err(|_| "Could not read the file fingerprint".to_string())?;
    let mut rows = stmt
        .query(params![path])
        .map_err(|_| "Could not read the file fingerprint".to_string())?;
    match rows.next().map_err(|_| "Could not read the file fingerprint".to_string())? {
        Some(row) => Ok(Some(Fingerprint {
            size: row.get(0).map_err(|_| "Could not read the file fingerprint".to_string())?,
            modified: row.get(1).map_err(|_| "Could not read the file fingerprint".to_string())?,
            noted_at: row.get(2).map_err(|_| "Could not read the file fingerprint".to_string())?,
        })),
        None => Ok(None),
    }
}

pub fn touch_fingerprint(
    conn: &Connection,
    path: &str,
    size: i64,
    modified: i64,
) -> Result<(), String> {
    conn.execute(
        "INSERT INTO file_fingerprints(path, size, modified, noted_at) VALUES(?1, ?2, ?3, ?4)
         ON CONFLICT(path) DO UPDATE SET
            size = excluded.size,
            modified = excluded.modified,
            noted_at = excluded.noted_at",
        params![path, size, modified, now_secs()],
    )
    .map_err(|_| "Could not update the file fingerprint".to_string())?;
    Ok(())
}

pub fn list_tags(conn: &Connection, path: &str) -> Result<Vec<String>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT tag FROM file_tags WHERE path = ?1 ORDER BY tag COLLATE NOCASE",
        )
        .map_err(|_| "Could not read tags".to_string())?;
    let rows = stmt
        .query_map(params![path], |row| row.get(0))
        .map_err(|_| "Could not read tags".to_string())?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|_| "Could not read tags".to_string())
}

pub fn tags_for_paths(
    conn: &Connection,
    paths: &[String],
) -> Result<std::collections::HashMap<String, Vec<String>>, String> {
    let mut map = std::collections::HashMap::new();
    if paths.is_empty() {
        return Ok(map);
    }
    // Keep batches small for SQLite variable limits.
    for chunk in paths.chunks(200) {
        let placeholders = std::iter::repeat("?")
            .take(chunk.len())
            .collect::<Vec<_>>()
            .join(",");
        let sql = format!(
            "SELECT path, tag FROM file_tags WHERE path IN ({placeholders}) ORDER BY tag COLLATE NOCASE"
        );
        let mut stmt = conn
            .prepare(&sql)
            .map_err(|_| "Could not read tags".to_string())?;
        let mut rows = stmt
            .query(rusqlite::params_from_iter(chunk.iter()))
            .map_err(|_| "Could not read tags".to_string())?;
        while let Some(row) = rows
            .next()
            .map_err(|_| "Could not read tags".to_string())?
        {
            let path: String = row
                .get(0)
                .map_err(|_| "Could not read tags".to_string())?;
            let tag: String = row
                .get(1)
                .map_err(|_| "Could not read tags".to_string())?;
            map.entry(path).or_insert_with(Vec::new).push(tag);
        }
    }
    Ok(map)
}

/// Paths whose tags match `query` (substring, case-insensitive), optionally under a folder and
/// of these formats.
pub fn search_tags(
    conn: &Connection,
    query: &str,
    under: &str,
    exact: bool,
    formats: &crate::search_terms::Formats,
) -> Result<Vec<(String, String)>, String> {
    let needle = query.trim();
    if needle.is_empty() {
        return Ok(Vec::new());
    }
    let only = formats.sql("lower(path)");
    let mut stmt = if exact {
        conn.prepare(&format!(
            "SELECT path, tag FROM file_tags
             WHERE tag = ?1 COLLATE NOCASE AND {only}
             ORDER BY path COLLATE NOCASE
             LIMIT 200",
        ))
    } else {
        conn.prepare(&format!(
            "SELECT path, tag FROM file_tags
             WHERE tag LIKE '%' || ?1 || '%' ESCAPE '\\' COLLATE NOCASE AND {only}
             ORDER BY path COLLATE NOCASE
             LIMIT 200",
        ))
    }
    .map_err(|_| "Could not search tags".to_string())?;
    let pattern = if exact {
        needle.to_string()
    } else {
        escape_like(needle)
    };
    let rows = stmt
        .query_map(params![pattern], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(|_| "Could not search tags".to_string())?;
    let mut out = Vec::new();
    for row in rows {
        let (path, tag) = row.map_err(|_| "Could not search tags".to_string())?;
        if under.is_empty()
            || path == under
            || path.starts_with(&format!("{under}/"))
        {
            out.push((path, tag));
        }
        if out.len() >= 100 {
            break;
        }
    }
    Ok(out)
}

fn escape_like(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

pub fn add_tag(conn: &Connection, path: &str, tag: &str) -> Result<String, String> {
    let tag = normalize_tag(tag)?;
    conn.execute(
        "INSERT INTO file_tags(path, tag, created_at) VALUES(?1, ?2, ?3)
         ON CONFLICT(path, tag) DO NOTHING",
        params![path, tag, now_secs()],
    )
    .map_err(|_| "Could not save the tag".to_string())?;
    Ok(tag)
}

pub fn remove_tag(conn: &Connection, path: &str, tag: &str) -> Result<(), String> {
    let tag = normalize_tag(tag)?;
    conn.execute(
        "DELETE FROM file_tags WHERE path = ?1 AND tag = ?2",
        params![path, tag],
    )
    .map_err(|_| "Could not remove the tag".to_string())?;
    Ok(())
}

pub fn list_comments(conn: &Connection, path: &str) -> Result<Vec<Comment>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, username, body, created_at FROM file_comments
             WHERE path = ?1 ORDER BY created_at ASC, id ASC",
        )
        .map_err(|_| "Could not read comments".to_string())?;
    let rows = stmt
        .query_map(params![path], |row| {
            Ok(Comment {
                id: row.get(0)?,
                username: row.get(1)?,
                body: row.get(2)?,
                created_at: row.get(3)?,
            })
        })
        .map_err(|_| "Could not read comments".to_string())?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|_| "Could not read comments".to_string())
}

pub fn add_comment(
    conn: &Connection,
    path: &str,
    user_id: i64,
    username: &str,
    body: &str,
) -> Result<Comment, String> {
    let body = normalize_comment(body)?;
    let now = now_secs();
    conn.execute(
        "INSERT INTO file_comments(path, user_id, username, body, created_at)
         VALUES(?1, ?2, ?3, ?4, ?5)",
        params![path, user_id, username, body, now],
    )
    .map_err(|_| "Could not save the comment".to_string())?;
    let id = conn.last_insert_rowid();
    Ok(Comment {
        id,
        username: username.to_string(),
        body,
        created_at: now,
    })
}

/// The file a comment is on.
pub fn comment_path(conn: &Connection, id: i64) -> Option<String> {
    conn.query_row("SELECT path FROM file_comments WHERE id = ?1", [id], |row| row.get(0)).ok()
}

pub fn remove_comment(conn: &Connection, id: i64) -> Result<(), String> {
    let changed = conn
        .execute("DELETE FROM file_comments WHERE id = ?1", params![id])
        .map_err(|_| "Could not remove the comment".to_string())?;
    if changed == 0 {
        return Err("Comment not found".into());
    }
    Ok(())
}

/// Move tags/comments (and bookmarks/recents) from one path tree to another.
pub fn rewrite_path_meta(conn: &Connection, from: &str, to: &str) -> Result<(), String> {
    if from.is_empty() || from == to {
        return Ok(());
    }
    delete_path_meta(conn, to)?;
    conn.execute(
        "UPDATE folder_appearance SET path = CASE WHEN path = ?1 THEN ?2 ELSE ?2 || substr(path, length(?1) + 1) END
         WHERE path = ?1 OR (path >= ?1 || '/' AND path < ?1 || '0')",
        params![from, to],
    ).map_err(|_| "Could not move folder appearance".to_string())?;
    conn.execute(
        "UPDATE agent_key_folders SET path = CASE WHEN path = ?1 THEN ?2 ELSE ?2 || substr(path, length(?1) + 1) END
         WHERE path = ?1 OR (path >= ?1 || '/' AND path < ?1 || '0')",
        params![from, to],
    ).map_err(|_| "Could not move an agent key's folder".to_string())?;
    conn.execute(
        "UPDATE OR REPLACE user_folders SET path = CASE WHEN path = ?1 THEN ?2 ELSE ?2 || substr(path, length(?1) + 1) END
         WHERE path = ?1 OR (path >= ?1 || '/' AND path < ?1 || '0')",
        params![from, to],
    ).map_err(|_| "Could not move an account's folder".to_string())?;
    conn.execute(
        "UPDATE agent_key_excludes SET path = CASE WHEN path = ?1 THEN ?2 ELSE ?2 || substr(path, length(?1) + 1) END
         WHERE path = ?1 OR (path >= ?1 || '/' AND path < ?1 || '0')",
        params![from, to],
    ).map_err(|_| "Could not move an agent key's exclusion".to_string())?;
    conn.execute(
        "UPDATE protected_paths SET path = CASE WHEN path = ?1 THEN ?2 ELSE ?2 || substr(path, length(?1) + 1) END
         WHERE path = ?1 OR (path >= ?1 || '/' AND path < ?1 || '0')",
        params![from, to],
    ).map_err(|_| "Could not move the protection from deletion".to_string())?;
    let start = (from.len() + 1) as i64;
    conn.execute(
        "UPDATE file_tags SET path = CASE
            WHEN path = ?1 THEN ?2
            ELSE ?2 || substr(path, ?3)
         END
         WHERE path = ?1 OR (path >= ?1 || '/' AND path < ?1 || '0')",
        params![from, to, start],
    )
    .map_err(|_| "Could not update tags".to_string())?;
    conn.execute(
        "UPDATE file_comments SET path = CASE
            WHEN path = ?1 THEN ?2
            ELSE ?2 || substr(path, ?3)
         END
         WHERE path = ?1 OR (path >= ?1 || '/' AND path < ?1 || '0')",
        params![from, to, start],
    )
    .map_err(|_| "Could not update comments".to_string())?;
    conn.execute(
        "UPDATE file_fingerprints SET path = CASE
            WHEN path = ?1 THEN ?2
            ELSE ?2 || substr(path, ?3)
         END
         WHERE path = ?1 OR (path >= ?1 || '/' AND path < ?1 || '0')",
        params![from, to, start],
    )
    .map_err(|_| "Could not update fingerprints".to_string())?;
    conn.execute(
        "UPDATE bookmarks SET path = CASE
            WHEN path = ?1 THEN ?2
            ELSE ?2 || substr(path, ?3)
         END
         WHERE path = ?1 OR (path >= ?1 || '/' AND path < ?1 || '0')",
        params![from, to, start],
    )
    .map_err(|_| "Could not update bookmarks".to_string())?;
    conn.execute(
        "UPDATE recents SET path = CASE
            WHEN path = ?1 THEN ?2
            ELSE ?2 || substr(path, ?3)
         END
         WHERE path = ?1 OR (path >= ?1 || '/' AND path < ?1 || '0')",
        params![from, to, start],
    )
    .map_err(|_| "Could not update recent files".to_string())?;
    if let Some((_, name)) = to.rsplit_once('/') {
        let _ = conn.execute(
            "UPDATE recents SET name = ?1 WHERE path = ?2",
            params![name, to],
        );
    } else if !to.is_empty() {
        let _ = conn.execute(
            "UPDATE recents SET name = ?1 WHERE path = ?2",
            params![to, to],
        );
    }
    // Albums keep the photos they hold, wherever they move (into the Trash and back too).
    for (table, column) in [("album_items", "path"), ("albums", "cover_path"), ("media_index", "path"), ("timeline_hidden", "path"), ("low_quality", "path"), ("photo_dates", "path"), ("image_vectors", "path"), ("face_scans", "path"), ("faces", "path"), ("file_hashes", "path"), ("content_text", "path"), ("file_versions", "path"), ("workspace_folders", "folder"), ("workspace_items", "path"), ("folder_notes", "path"), ("folder_history", "path")] {
        conn.execute(
            &format!(
                "UPDATE OR REPLACE {table} SET {column} = CASE WHEN {column} = ?1 THEN ?2 ELSE ?2 || substr({column}, length(?1) + 1) END
                 WHERE {column} = ?1 OR ({column} >= ?1 || '/' AND {column} < ?1 || '0')"
            ),
            params![from, to],
        )
        .map_err(|_| "Could not move album entries".to_string())?;
    }
    invalidate_folder_sizes(conn, from)?;
    invalidate_folder_sizes(conn, to)?;
    Ok(())
}

/// Copy tags/comments from one path tree onto another (for duplicate/copy).
pub fn copy_path_meta(conn: &Connection, from: &str, to: &str) -> Result<(), String> {
    if from.is_empty() || from == to {
        return Ok(());
    }
    conn.execute(
        "INSERT INTO folder_appearance(path, color, icon)
         SELECT CASE WHEN path = ?1 THEN ?2 ELSE ?2 || substr(path, length(?1) + 1) END, color, icon
         FROM folder_appearance WHERE path = ?1 OR (path >= ?1 || '/' AND path < ?1 || '0')
         ON CONFLICT(path) DO UPDATE SET color = excluded.color, icon = excluded.icon",
        params![from, to],
    ).map_err(|_| "Could not copy folder appearance".to_string())?;
    conn.execute(
        "INSERT INTO folder_notes(path, description, leave_out, updated_at, updated_by)
         SELECT CASE WHEN path = ?1 THEN ?2 ELSE ?2 || substr(path, length(?1) + 1) END, description, leave_out, updated_at, updated_by
         FROM folder_notes WHERE path = ?1 OR (path >= ?1 || '/' AND path < ?1 || '0')
         ON CONFLICT(path) DO NOTHING",
        params![from, to],
    ).map_err(|_| "Could not copy folder descriptions".to_string())?;
    crate::folder_notes::reindex_missing(conn)?;
    let start = (from.len() + 1) as i64;
    conn.execute(
        "INSERT INTO file_tags(path, tag, created_at)
         SELECT CASE
            WHEN path = ?1 THEN ?2
            ELSE ?2 || substr(path, ?3)
         END, tag, created_at
         FROM file_tags
         WHERE path = ?1 OR (path >= ?1 || '/' AND path < ?1 || '0')
         ON CONFLICT(path, tag) DO NOTHING",
        params![from, to, start],
    )
    .map_err(|_| "Could not copy tags".to_string())?;
    conn.execute(
        "INSERT INTO file_comments(path, user_id, username, body, created_at)
         SELECT CASE
            WHEN path = ?1 THEN ?2
            ELSE ?2 || substr(path, ?3)
         END, user_id, username, body, created_at
         FROM file_comments
         WHERE path = ?1 OR (path >= ?1 || '/' AND path < ?1 || '0')",
        params![from, to, start],
    )
    .map_err(|_| "Could not copy comments".to_string())?;
    conn.execute(
        "INSERT INTO file_fingerprints(path, size, modified, noted_at)
         SELECT CASE
            WHEN path = ?1 THEN ?2
            ELSE ?2 || substr(path, ?3)
         END, size, modified, noted_at
         FROM file_fingerprints
         WHERE path = ?1 OR (path >= ?1 || '/' AND path < ?1 || '0')
         ON CONFLICT(path) DO UPDATE SET
            size = excluded.size,
            modified = excluded.modified,
            noted_at = excluded.noted_at",
        params![from, to, start],
    )
    .map_err(|_| "Could not copy fingerprints".to_string())?;
    // A date set by hand is the copy's too.
    conn.execute(
        "INSERT OR REPLACE INTO photo_dates(path, taken_at, set_at, set_by)
         SELECT CASE WHEN path = ?1 THEN ?2 ELSE ?2 || substr(path, length(?1) + 1) END, taken_at, set_at, set_by
         FROM photo_dates WHERE path = ?1 OR (path >= ?1 || '/' AND path < ?1 || '0')",
        params![from, to],
    )
    .map_err(|_| "Could not copy the photo dates".to_string())?;
    // The copy shows in the timeline right away; it is not added to the original's albums.
    conn.execute(
        "INSERT OR REPLACE INTO media_index(path, kind, size, mtime, taken_at, date_source, width, height, indexed_at, lat, lon, motion)
         SELECT CASE WHEN path = ?1 THEN ?2 ELSE ?2 || substr(path, length(?1) + 1) END,
                kind, size, mtime, taken_at, date_source, width, height, indexed_at, lat, lon, NULL
         FROM media_index WHERE path = ?1 OR (path >= ?1 || '/' AND path < ?1 || '0')",
        params![from, to],
    )
    .map_err(|_| "Could not copy the photo index".to_string())?;
    Ok(())
}

/// A file's SHA-256 (hex) noted earlier, while it still has the same size and time.
pub fn cached_hash(conn: &Connection, path: &str, size: u64, mtime: i64) -> Option<String> {
    conn.query_row(
        "SELECT sha256 FROM file_hashes WHERE path = ?1 AND size = ?2 AND mtime = ?3",
        params![path, size as i64, mtime],
        |row| row.get(0),
    )
    .ok()
}

pub fn store_hash(conn: &Connection, path: &str, size: u64, mtime: i64, sha256: &str) -> Result<(), String> {
    conn.execute(
        "INSERT INTO file_hashes(path, size, mtime, sha256, hashed_at) VALUES(?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(path) DO UPDATE SET size = excluded.size, mtime = excluded.mtime, sha256 = excluded.sha256, hashed_at = excluded.hashed_at",
        params![path, size as i64, mtime, sha256, now_secs()],
    )
    .map_err(|_| "Could not store the file hash".to_string())?;
    Ok(())
}

/// One photo made from another (smaller, for now), both known by SHA-256. A photo's history is
/// a chain of these, so a phone with the original knows the server has it, resized.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageVersion {
    pub sha256: String,
    pub parent: String,
    /// What was done, as people read it: "Resized to 50%".
    pub operation: String,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub parent_width: Option<i64>,
    pub parent_height: Option<i64>,
    /// Where each was when it was made.
    pub path: String,
    pub parent_path: String,
    pub created_at: i64,
    pub created_by: String,
}

pub fn record_version(conn: &Connection, version: &ImageVersion) -> Result<(), String> {
    conn.execute(
        "INSERT OR REPLACE INTO image_versions(sha256, parent, operation, width, height, parent_width, parent_height, path, parent_path, created_at, created_by)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        params![
            version.sha256.to_ascii_lowercase(),
            version.parent.to_ascii_lowercase(),
            version.operation,
            version.width,
            version.height,
            version.parent_width,
            version.parent_height,
            version.path,
            version.parent_path,
            version.created_at,
            version.created_by
        ],
    )
    .map_err(|_| "Could not remember where the photo came from".to_string())?;
    Ok(())
}

fn version_rows(conn: &Connection, sql: &str, sha256: &str) -> Vec<ImageVersion> {
    let Ok(mut stmt) = conn.prepare(sql) else { return Vec::new() };
    stmt.query_map([sha256], |row| {
        Ok(ImageVersion {
            sha256: row.get(0)?,
            parent: row.get(1)?,
            operation: row.get(2)?,
            width: row.get(3)?,
            height: row.get(4)?,
            parent_width: row.get(5)?,
            parent_height: row.get(6)?,
            path: row.get(7)?,
            parent_path: row.get(8)?,
            created_at: row.get(9)?,
            created_by: row.get(10)?,
        })
    })
    .map(|rows| rows.filter_map(Result::ok).collect())
    .unwrap_or_default()
}

const VERSION_COLUMNS: &str = "sha256, parent, operation, width, height, parent_width, parent_height, path, parent_path, created_at, created_by";

/// Where a photo came from: its parent, the parent's parent, and so on (newest step first).
pub fn earlier_versions(conn: &Connection, sha256: &str) -> Vec<ImageVersion> {
    let sql = format!("SELECT {VERSION_COLUMNS} FROM image_versions WHERE sha256 = ?1 ORDER BY created_at DESC LIMIT 1");
    let mut chain: Vec<ImageVersion> = Vec::new();
    let mut at = sha256.to_ascii_lowercase();
    while chain.len() < 32 {
        let Some(step) = version_rows(conn, &sql, &at).into_iter().next() else { break };
        if step.parent == sha256 || chain.iter().any(|seen| seen.parent == step.parent) {
            break;
        }
        at = step.parent.clone();
        chain.push(step);
    }
    chain
}

/// Every photo made from this one, and from those (closest first).
pub fn later_versions(conn: &Connection, sha256: &str) -> Vec<ImageVersion> {
    let sql = format!("SELECT {VERSION_COLUMNS} FROM image_versions WHERE parent = ?1 ORDER BY created_at");
    let mut found: Vec<ImageVersion> = Vec::new();
    let mut queue = vec![sha256.to_ascii_lowercase()];
    while let Some(at) = queue.pop() {
        for step in version_rows(conn, &sql, &at) {
            if found.len() >= 200 || step.sha256 == sha256 || found.iter().any(|seen| seen.sha256 == step.sha256) {
                continue;
            }
            queue.insert(0, step.sha256.clone());
            found.push(step);
        }
    }
    found
}

/// The library paths whose last known contents had this hash, with the size and time they had.
pub fn paths_with_hash(conn: &Connection, sha256: &str) -> Vec<(String, u64, i64)> {
    let Ok(mut stmt) = conn.prepare("SELECT path, size, mtime FROM file_hashes WHERE sha256 = ?1") else { return Vec::new() };
    stmt.query_map([sha256.to_ascii_lowercase()], |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)? as u64, row.get::<_, i64>(2)?)))
        .map(|rows| rows.filter_map(Result::ok).collect())
        .unwrap_or_default()
}

/// A photo deleted from the server that phones must not back up again.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BlockedPhoto {
    pub sha256: String,
    pub size: i64,
    pub name: String,
    /// Where it was when it was deleted.
    pub path: String,
    pub taken_at: Option<i64>,
    pub blocked_at: i64,
    pub blocked_by: String,
}

pub fn block_backup(conn: &Connection, photo: &BlockedPhoto, preview: Option<&[u8]>) -> Result<(), String> {
    conn.execute(
        "INSERT INTO backup_blocked(sha256, size, name, path, taken_at, preview, blocked_at, blocked_by)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
         ON CONFLICT(sha256) DO UPDATE SET name = excluded.name, path = excluded.path, taken_at = excluded.taken_at,
           preview = COALESCE(excluded.preview, backup_blocked.preview), blocked_at = excluded.blocked_at, blocked_by = excluded.blocked_by",
        params![photo.sha256, photo.size, photo.name, photo.path, photo.taken_at, preview, photo.blocked_at, photo.blocked_by],
    )
    .map_err(|_| "Could not remember the deleted photo".to_string())?;
    Ok(())
}

/// Whether phones must not back this photo up: it was deleted on the server, or a photo made
/// from it (resized) was.
pub fn is_backup_blocked(conn: &Connection, sha256: &str) -> bool {
    let blocked = |hash: &str| conn.query_row("SELECT 1 FROM backup_blocked WHERE sha256 = ?1", [hash.to_ascii_lowercase()], |_| Ok(())).is_ok();
    blocked(sha256) || later_versions(conn, sha256).iter().any(|version| blocked(&version.sha256))
}

pub fn blocked_backups(conn: &Connection) -> Result<Vec<BlockedPhoto>, String> {
    let mut stmt = conn
        .prepare("SELECT sha256, size, name, path, taken_at, blocked_at, blocked_by FROM backup_blocked ORDER BY blocked_at DESC")
        .map_err(|_| "Could not read the deleted photos".to_string())?;
    let rows = stmt
        .query_map([], |row| {
            Ok(BlockedPhoto {
                sha256: row.get(0)?,
                size: row.get(1)?,
                name: row.get(2)?,
                path: row.get(3)?,
                taken_at: row.get(4)?,
                blocked_at: row.get(5)?,
                blocked_by: row.get(6)?,
            })
        })
        .map_err(|_| "Could not read the deleted photos".to_string())?;
    rows.collect::<Result<_, _>>().map_err(|_| "Could not read the deleted photos".to_string())
}

pub fn blocked_preview(conn: &Connection, sha256: &str) -> Option<Vec<u8>> {
    conn.query_row("SELECT preview FROM backup_blocked WHERE sha256 = ?1", [sha256], |row| row.get::<_, Option<Vec<u8>>>(0)).ok().flatten()
}

/// Lets phones back the photo up again. Returns whether it was blocked.
pub fn unblock_backup(conn: &Connection, sha256: &str) -> Result<bool, String> {
    conn.execute("DELETE FROM backup_blocked WHERE sha256 = ?1", [sha256])
        .map(|n| n > 0)
        .map_err(|_| "Could not change the deleted photos".to_string())
}

pub fn delete_path_meta(conn: &Connection, path: &str) -> Result<(), String> {
    if path.is_empty() {
        return Ok(());
    }
    conn.execute(
        "DELETE FROM folder_appearance WHERE path = ?1 OR (path >= ?1 || '/' AND path < ?1 || '0')",
        params![path],
    ).map_err(|_| "Could not remove folder appearance".to_string())?;
    conn.execute(
        "DELETE FROM folder_notes WHERE path = ?1 OR (path >= ?1 || '/' AND path < ?1 || '0')",
        params![path],
    ).map_err(|_| "Could not remove a folder description".to_string())?;
    conn.execute(
        "DELETE FROM agent_key_folders WHERE path = ?1 OR (path >= ?1 || '/' AND path < ?1 || '0')",
        params![path],
    ).map_err(|_| "Could not remove an agent key's folder".to_string())?;
    // The account stays limited (`users.folder_limited`), to what is left.
    conn.execute(
        "DELETE FROM user_folders WHERE path = ?1 OR (path >= ?1 || '/' AND path < ?1 || '0')",
        params![path],
    ).map_err(|_| "Could not remove an account's folder".to_string())?;
    conn.execute(
        "DELETE FROM agent_key_excludes WHERE path = ?1 OR (path >= ?1 || '/' AND path < ?1 || '0')",
        params![path],
    ).map_err(|_| "Could not remove an agent key's exclusion".to_string())?;
    conn.execute(
        "DELETE FROM protected_paths WHERE path = ?1 OR (path >= ?1 || '/' AND path < ?1 || '0')",
        params![path],
    ).map_err(|_| "Could not remove the protection from deletion".to_string())?;
    conn.execute(
        "DELETE FROM file_tags WHERE path = ?1 OR (path >= ?1 || '/' AND path < ?1 || '0')",
        params![path],
    )
    .map_err(|_| "Could not remove tags".to_string())?;
    conn.execute(
        "DELETE FROM file_comments WHERE path = ?1 OR (path >= ?1 || '/' AND path < ?1 || '0')",
        params![path],
    )
    .map_err(|_| "Could not remove comments".to_string())?;
    conn.execute(
        "DELETE FROM file_fingerprints WHERE path = ?1 OR (path >= ?1 || '/' AND path < ?1 || '0')",
        params![path],
    )
    .map_err(|_| "Could not remove fingerprints".to_string())?;
    conn.execute(
        "DELETE FROM bookmarks WHERE path = ?1 OR (path >= ?1 || '/' AND path < ?1 || '0')",
        params![path],
    )
    .map_err(|_| "Could not remove bookmarks".to_string())?;
    conn.execute(
        "DELETE FROM recents WHERE path = ?1 OR (path >= ?1 || '/' AND path < ?1 || '0')",
        params![path],
    )
    .map_err(|_| "Could not remove recent files".to_string())?;
    for (table, column) in [("album_items", "path"), ("media_index", "path"), ("timeline_hidden", "path"), ("low_quality", "path"), ("photo_dates", "path"), ("image_vectors", "path"), ("face_scans", "path"), ("faces", "path"), ("file_hashes", "path"), ("content_text", "path"), ("file_versions", "path"), ("workspace_folders", "folder"), ("workspace_items", "path")] {
        conn.execute(
            &format!("DELETE FROM {table} WHERE {column} = ?1 OR ({column} >= ?1 || '/' AND {column} < ?1 || '0')"),
            params![path],
        )
        .map_err(|_| "Could not remove album entries".to_string())?;
    }
    conn.execute(
        "UPDATE albums SET cover_path = NULL WHERE cover_path = ?1 OR (cover_path >= ?1 || '/' AND cover_path < ?1 || '0')",
        params![path],
    )
    .map_err(|_| "Could not update album covers".to_string())?;
    // People who lost faces with it: keep their counts right, and drop unnamed ones left empty.
    conn.execute_batch(
        "UPDATE people SET faces = (SELECT count(*) FROM faces WHERE person_id = people.id);
         DELETE FROM people WHERE faces = 0 AND name IS NULL;",
    )
    .map_err(|_| "Could not update people".to_string())?;
    invalidate_folder_sizes(conn, path)?;
    Ok(())
}

#[derive(Clone, Debug)]
pub struct FolderSizeRow {
    pub bytes: u64,
    pub files: u64,
    pub truncated: bool,
    pub max_mtime: i64,
    pub fingerprint: String,
}

pub fn get_folder_size(conn: &Connection, path: &str) -> Result<Option<FolderSizeRow>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT path, bytes, files, truncated, max_mtime, fingerprint, scanned_at
             FROM folder_sizes WHERE path = ?1",
        )
        .map_err(|_| "Could not read folder sizes".to_string())?;
    let mut rows = stmt
        .query(params![path])
        .map_err(|_| "Could not read folder sizes".to_string())?;
    let Some(row) = rows.next().map_err(|_| "Could not read folder sizes".to_string())? else {
        return Ok(None);
    };
    Ok(Some(FolderSizeRow {
        bytes: row.get::<_, i64>(1).map_err(|_| "Could not read folder sizes".to_string())? as u64,
        files: row.get::<_, i64>(2).map_err(|_| "Could not read folder sizes".to_string())? as u64,
        truncated: row.get::<_, i64>(3).map_err(|_| "Could not read folder sizes".to_string())? != 0,
        max_mtime: row.get(4).map_err(|_| "Could not read folder sizes".to_string())?,
        fingerprint: row.get(5).map_err(|_| "Could not read folder sizes".to_string())?,
    }))
}

pub fn upsert_folder_size(
    conn: &Connection,
    path: &str,
    bytes: u64,
    files: u64,
    truncated: bool,
    max_mtime: i64,
    fingerprint: &str,
) -> Result<(), String> {
    conn.execute(
        "INSERT INTO folder_sizes(path, bytes, files, truncated, max_mtime, fingerprint, scanned_at)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT(path) DO UPDATE SET
            bytes = excluded.bytes,
            files = excluded.files,
            truncated = excluded.truncated,
            max_mtime = excluded.max_mtime,
            fingerprint = excluded.fingerprint,
            scanned_at = excluded.scanned_at",
        params![
            path,
            bytes as i64,
            files as i64,
            if truncated { 1 } else { 0 },
            max_mtime,
            fingerprint,
            now_secs()
        ],
    )
    .map_err(|_| "Could not save folder size".to_string())?;
    Ok(())
}

fn folder_parent(path: &str) -> Option<String> {
    if path.is_empty() {
        return None;
    }
    match path.rfind('/') {
        Some(idx) => Some(path[..idx].to_string()),
        None => Some(String::new()),
    }
}

/// Drop cached sizes for this path, its descendants, and its ancestors.
/// Call after OwnNAS changes files, or when a folder stamp no longer matches.
pub fn invalidate_folder_sizes(conn: &Connection, path: &str) -> Result<(), String> {
    if path.is_empty() {
        conn.execute("DELETE FROM folder_sizes", [])
            .map_err(|_| "Could not clear folder sizes".to_string())?;
        return Ok(());
    }
    conn.execute(
        "DELETE FROM folder_sizes WHERE path = ?1 OR (path >= ?1 || '/' AND path < ?1 || '0')",
        params![path],
    )
    .map_err(|_| "Could not clear folder sizes".to_string())?;
    let mut cursor = folder_parent(path);
    while let Some(parent) = cursor {
        conn.execute("DELETE FROM folder_sizes WHERE path = ?1", params![parent])
            .map_err(|_| "Could not clear folder sizes".to_string())?;
        cursor = if parent.is_empty() {
            None
        } else {
            folder_parent(&parent)
        };
    }
    Ok(())
}

/// Drop only ancestor caches (keep this path), e.g. before writing a fresh measurement.
pub fn invalidate_folder_size_ancestors(conn: &Connection, path: &str) -> Result<(), String> {
    let mut cursor = folder_parent(path);
    while let Some(parent) = cursor {
        conn.execute("DELETE FROM folder_sizes WHERE path = ?1", params![parent])
            .map_err(|_| "Could not clear folder sizes".to_string())?;
        cursor = if parent.is_empty() {
            None
        } else {
            folder_parent(&parent)
        };
    }
    Ok(())
}

fn purge_expired(conn: &Connection) -> Result<(), String> {
    conn.execute(
        "DELETE FROM sessions WHERE expires_at <= ?1",
        params![now_secs()],
    )
    .map_err(|_| "Could not clean up sessions".to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn scratch_db() -> (PathBuf, Connection) {
        // The clock alone can repeat between tests running side by side (macOS has microseconds).
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "ownnas-db-{}-{}-{}.sqlite",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let conn = open(&path).unwrap();
        (path, conn)
    }

    #[test]
    fn a_read_begun_on_an_empty_log_stops_all_copying_and_is_named() {
        let (path, writer) = scratch_db();
        let index = index_path(&path);
        writer.execute_batch("CREATE TABLE idx.probe(x); INSERT INTO idx.probe VALUES (1);").unwrap();
        assert!(checkpoint_now(&path).is_some(), "nothing holds the log yet");

        // Begun with the log empty, so it reads the database file itself.
        let first = connect(&path).unwrap();
        let mut stmt = first.prepare("SELECT x FROM idx.probe /* first */").unwrap();
        let mut rows = stmt.query([]).unwrap();
        rows.next().unwrap();
        writer.execute("INSERT INTO idx.probe VALUES (2)", []).unwrap();

        // Then one on the log, then more writing.
        let second = connect(&path).unwrap();
        second.execute_batch("BEGIN; SELECT count(*) FROM idx.probe;").unwrap();
        writer.execute("INSERT INTO idx.probe VALUES (3)", []).unwrap();

        let pass = open_file(&path).unwrap();
        attach_index(&pass, &index.to_string_lossy()).unwrap();
        let (busy, pages, copied): (i64, i64, i64) =
            pass.query_row("PRAGMA idx.wal_checkpoint(PASSIVE)", [], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?))).unwrap();
        assert_eq!((busy, copied), (0, 0), "of {pages} pages, nothing is copied: the log on the server looked like this");
        let marks = read_marks(&index).unwrap();
        assert!(marks.contains("copied 0, reader slots 0 "), "{marks}");

        let reads = crate::db_watch::open_reads(&index);
        assert!(reads.iter().any(|line| line.contains("with no transaction begun") && line.contains("/* first */")), "{reads:?}");
        assert!(reads.iter().any(|line| line.contains("inside a transaction left open")), "{reads:?}");

        drop(rows);
        second.execute_batch("COMMIT").unwrap();
        assert!(crate::db_watch::open_reads(&index).is_empty());
        assert!(checkpoint_now(&path).is_some(), "and with them closed it empties");
    }

    #[test]
    fn a_read_the_statement_log_loses_is_still_named() {
        let (path, writer) = scratch_db();
        writer.execute_batch("CREATE TABLE idx.probe(x); INSERT INTO idx.probe VALUES (1), (2);").unwrap();
        const SQL: &str = "SELECT x FROM idx.probe /* hidden read */";
        let holder = connect(&path).unwrap();
        let mut stmt = holder.prepare(SQL).unwrap();
        let mut rows = stmt.query([]).unwrap();
        rows.next().unwrap();
        // The same statement finishing on this thread, on another connection.
        let other = connect(&path).unwrap();
        other.prepare(SQL).unwrap().query_map([], |_| Ok(())).unwrap().for_each(drop);
        let seen = crate::db_watch::held(std::time::Duration::ZERO);
        assert!(!seen.iter().any(|line| line.contains("hidden read")), "the blind spot this covers: {seen:?}");
        let reads = crate::db_watch::open_reads(&index_path(&path));
        assert!(reads.iter().any(|line| line.contains("hidden read")), "{reads:?}");
    }

    #[test]
    fn read_marks_name_the_frame_a_read_holds() {
        let (path, conn) = scratch_db();
        add_tag(&conn, "a.jpg", "one").unwrap();
        let reader = connect(&path).unwrap();
        reader.execute_batch("BEGIN; SELECT count(*) FROM file_tags;").unwrap();
        let frames = |marks: &str| marks.split(", ").next().unwrap().trim_start_matches("log frames ").to_string();
        let held = frames(&read_marks(&path).unwrap());
        for n in 0..20 {
            add_tag(&conn, &format!("{n}.jpg"), "two").unwrap();
        }
        let marks = read_marks(&path).unwrap();
        assert_ne!(frames(&marks), held, "{marks}");
        assert!(marks.ends_with(&format!(" {held}")) || marks.contains(&format!(" {held} ")), "{marks}");
        reader.execute_batch("COMMIT").unwrap();
    }

    /// Not a test by itself: the second process `a_program_holding_the_log_is_named` starts.
    #[cfg(unix)]
    #[test]
    fn log_helper_process() {
        let Ok(job) = std::env::var("OWNNAS_LOG_HELPER") else { return };
        let (what, path) = job.split_once(':').unwrap();
        if what == "read" {
            let conn = Connection::open(path).unwrap();
            conn.execute_batch("BEGIN; SELECT count(*) FROM sqlite_schema;").unwrap();
            println!("HELPER ready");
            // Holds the read until the test closes this pipe.
            let mut line = String::new();
            std::io::stdin().read_line(&mut line).unwrap();
        } else {
            println!("HELPER {:?}", other_programs(std::path::Path::new(path)));
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_program_holding_the_log_is_named() {
        use std::io::BufRead;
        use std::process::{Command, Stdio};
        let helper = |job: String| {
            Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "db::tests::log_helper_process", "--nocapture"])
                .env("OWNNAS_LOG_HELPER", job)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap()
        };
        let (path, conn) = scratch_db();
        add_tag(&conn, "a.jpg", "one").unwrap();

        // A read of our own is not "another program", and looking must not lose its lock: the
        // lock has to stay visible to a second process.
        let reader = connect(&path).unwrap();
        reader.execute_batch("BEGIN; SELECT count(*) FROM file_tags;").unwrap();
        assert!(other_programs(&path).is_empty());
        assert!(read_marks(&path).is_some());
        let seen = helper(format!("look:{}", path.display())).wait_with_output().unwrap();
        let seen = String::from_utf8_lossy(&seen.stdout).into_owned();
        assert!(seen.contains(&format!("process {})", std::process::id())), "our lock was lost: {seen}");
        reader.execute_batch("COMMIT").unwrap();

        // Another process holding a read is named, and the log can't be emptied until it ends.
        let mut holder = helper(format!("read:{}", path.display()));
        let mut lines = std::io::BufReader::new(holder.stdout.take().unwrap()).lines();
        assert!(lines.any(|line| line.unwrap().contains("HELPER ready")));
        add_tag(&conn, "b.jpg", "two").unwrap();
        assert!(checkpoint_waiting(&path, 100, true).is_none());
        let named = log_holders(&path);
        assert!(named.iter().any(|name| name.contains(&format!("process {})", holder.id()))), "{named:?}");

        drop(holder.stdin.take());
        holder.wait().unwrap();
        assert!(checkpoint_waiting(&path, 400, true).is_some());
        assert_eq!(file_sizes(&path)[1].1, 0);
        assert!(log_holders(&path).is_empty(), "the holder is forgotten once the log is emptied");
    }

    #[test]
    fn checkpoint_stops_waiting_for_a_read_that_stays() {
        let (path, conn) = scratch_db();
        add_tag(&conn, "a.jpg", "one").unwrap();
        let reader = connect(&path).unwrap();
        reader.execute_batch("BEGIN; SELECT count(*) FROM file_tags;").unwrap();
        let write = |from: usize| {
            for n in from..from + 20 {
                add_tag(&conn, &format!("{n}.jpg"), "two").unwrap();
            }
        };
        write(0);
        let timed = || {
            let started = std::time::Instant::now();
            let emptied = checkpoint_waiting(&path, 400, false);
            (emptied, started.elapsed())
        };
        // The first time it waits for the read; then, the copy stuck at the same page, it does not.
        let (emptied, first) = timed();
        assert!(emptied.is_none() && first >= std::time::Duration::from_millis(350), "{first:?}");
        write(20);
        let (emptied, again) = timed();
        assert!(emptied.is_none() && again < std::time::Duration::from_millis(200), "{again:?}");
        // Insisting waits anyway, and once the read ends the log is emptied.
        reader.execute_batch("COMMIT").unwrap();
        assert!(checkpoint_waiting(&path, 400, true).is_some());
        assert_eq!(file_sizes(&path)[1].1, 0);
        write(40);
        assert!(checkpoint(&path).is_some());
    }

    #[test]
    fn tags_and_comments_follow_path_rewrites() {
        let (path, conn) = scratch_db();
        add_tag(&conn, "photos/a.jpg", "family").unwrap();
        touch_fingerprint(&conn, "photos/a.jpg", 12, 100).unwrap();
        add_tag(&conn, "photos/trip/b.jpg", "travel").unwrap();
        add_comment(&conn, "photos/a.jpg", 1, "admin", "keep this").unwrap();

        let notes = list_annotations(&conn, "photos/a.jpg", 12, 100).unwrap();
        assert!(!notes.changed);
        let changed = list_annotations(&conn, "photos/a.jpg", 99, 100).unwrap();
        assert!(changed.changed);

        rewrite_path_meta(&conn, "photos/a.jpg", "archive/a.jpg").unwrap();
        assert_eq!(list_tags(&conn, "archive/a.jpg").unwrap(), vec!["family".to_string()]);
        assert!(list_tags(&conn, "photos/a.jpg").unwrap().is_empty());
        assert_eq!(list_comments(&conn, "archive/a.jpg").unwrap()[0].body, "keep this");
        assert!(list_annotations(&conn, "archive/a.jpg", 12, 100).unwrap().noted_size.is_some());

        rewrite_path_meta(&conn, "photos", "media").unwrap();
        assert_eq!(list_tags(&conn, "media/trip/b.jpg").unwrap(), vec!["travel".to_string()]);

        copy_path_meta(&conn, "archive/a.jpg", "archive/a copy.jpg").unwrap();
        assert_eq!(list_tags(&conn, "archive/a copy.jpg").unwrap(), vec!["family".to_string()]);

        delete_path_meta(&conn, "archive").unwrap();
        assert!(list_tags(&conn, "archive/a.jpg").unwrap().is_empty());
        assert!(list_comments(&conn, "archive/a.jpg").unwrap().is_empty());
        assert!(list_annotations(&conn, "archive/a.jpg", 12, 100).unwrap().noted_size.is_none());

        let _ = std::fs::remove_file(path);
    }
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct FolderAppearance {
    pub color: String,
    pub icon: String,
}

pub fn folder_appearance_for_paths(conn: &Connection, paths: &[String]) -> Result<std::collections::HashMap<String, FolderAppearance>, String> {
    let mut result = std::collections::HashMap::new();
    for chunk in paths.chunks(200) {
        let placeholders = vec!["?"; chunk.len()].join(",");
        let mut stmt = conn.prepare(&format!("SELECT path, color, icon FROM folder_appearance WHERE path IN ({placeholders})"))
            .map_err(|_| "Could not read folder appearance".to_string())?;
        let rows = stmt.query_map(rusqlite::params_from_iter(chunk.iter()), |row| {
            Ok((row.get::<_, String>(0)?, FolderAppearance { color: row.get(1)?, icon: row.get(2)? }))
        }).map_err(|_| "Could not read folder appearance".to_string())?;
        for row in rows { let (path, appearance) = row.map_err(|_| "Could not read folder appearance".to_string())?; result.insert(path, appearance); }
    }
    Ok(result)
}

pub fn set_folder_appearance(conn: &Connection, paths: &[String], color: &str, icon: &str) -> Result<(), String> {
    if !(color.is_empty() || (color.len() == 7 && color.starts_with('#') && color[1..].bytes().all(|c| c.is_ascii_hexdigit()))) {
        return Err("Choose a valid folder color".into());
    }
    if !["folder", "documents", "photos", "music", "video", "code", "work", "star", "heart", "archive", "cloud"].contains(&icon) {
        return Err("Choose a supported folder icon".into());
    }
    let tx = conn.unchecked_transaction().map_err(|_| "Could not save folder appearance".to_string())?;
    for path in paths {
        if color.is_empty() && icon == "folder" {
            tx.execute("DELETE FROM folder_appearance WHERE path = ?1", params![path])
        } else {
            tx.execute("INSERT INTO folder_appearance(path,color,icon) VALUES(?1,?2,?3) ON CONFLICT(path) DO UPDATE SET color=excluded.color, icon=excluded.icon", params![path, color.to_ascii_lowercase(), icon])
        }.map_err(|_| "Could not save folder appearance".to_string())?;
    }
    tx.commit().map_err(|_| "Could not save folder appearance".to_string())
}

/// How an item is protected from deletion: "self" (it cannot be deleted, nor a folder holding
/// it), "contents" (a folder, and nothing in it either), or "inside" (it is in such a folder).
pub fn protection_for_paths(conn: &Connection, paths: &[String]) -> Result<std::collections::HashMap<String, &'static str>, String> {
    use rusqlite::OptionalExtension;
    let fail = |_| "Could not read the protection from deletion".to_string();
    let mut result = std::collections::HashMap::new();
    let any: i64 = conn.query_row("SELECT count(*) FROM protected_paths", [], |row| row.get(0)).map_err(fail)?;
    if any == 0 {
        return Ok(result);
    }
    let mut own = conn.prepare("SELECT contents FROM protected_paths WHERE path = ?1").map_err(fail)?;
    let mut inside = conn
        .prepare("SELECT 1 FROM protected_paths WHERE contents = 1 AND ?1 >= path || '/' AND ?1 < path || '0' LIMIT 1")
        .map_err(fail)?;
    for path in paths {
        let found = match own.query_row([path], |row| row.get::<_, bool>(0)).optional().map_err(fail)? {
            Some(true) => Some("contents"),
            Some(false) => Some("self"),
            None => inside.exists([path]).map_err(fail)?.then_some("inside"),
        };
        if let Some(how) = found {
            result.insert(path.clone(), how);
        }
    }
    Ok(result)
}

/// The protected item that stops `path` being deleted, if any: itself, something inside it,
/// or a folder protecting everything in it.
pub fn deletion_blocker(conn: &Connection, path: &str) -> Result<Option<String>, String> {
    use rusqlite::OptionalExtension;
    conn.query_row(
        "SELECT path FROM protected_paths
         WHERE path = ?1 OR (path >= ?1 || '/' AND path < ?1 || '0') OR (contents = 1 AND ?1 >= path || '/' AND ?1 < path || '0')
         ORDER BY length(path) LIMIT 1",
        [path],
        |row| row.get(0),
    )
    .optional()
    .map_err(|_| "Could not read the protection from deletion".to_string())
}

/// Protects `paths` from deletion (with `contents`, everything in a folder too), or with `None`
/// lets them be deleted again.
pub fn set_protection(conn: &Connection, paths: &[String], protect: Option<bool>, by: &str) -> Result<(), String> {
    let fail = |_| "Could not save the protection from deletion".to_string();
    let tx = conn.unchecked_transaction().map_err(fail)?;
    for path in paths {
        match protect {
            Some(contents) => tx.execute(
                "INSERT INTO protected_paths(path, contents, protected_by, protected_at) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(path) DO UPDATE SET contents = excluded.contents, protected_by = excluded.protected_by, protected_at = excluded.protected_at",
                params![path, contents, by, now_secs()],
            ),
            None => tx.execute("DELETE FROM protected_paths WHERE path = ?1", [path]),
        }
        .map_err(fail)?;
    }
    tx.commit().map_err(fail)
}

#[cfg(test)]
mod protection_tests {
    use super::*;

    #[test]
    fn protection_blocks_deletion_and_follows_moves() {
        let conn = Connection::open_in_memory().unwrap();
        attach_index(&conn, ":memory:").unwrap();
        migrate(&conn).unwrap();
        let paths = |list: &[&str]| list.iter().map(|p| p.to_string()).collect::<Vec<_>>();
        set_protection(&conn, &paths(&["docs/tax.pdf"]), Some(false), "ana").unwrap();
        set_protection(&conn, &paths(&["photos"]), Some(true), "ana").unwrap();
        let blocker = |path: &str| deletion_blocker(&conn, path).unwrap();
        assert_eq!(blocker("docs/tax.pdf").as_deref(), Some("docs/tax.pdf"));
        assert_eq!(blocker("docs").as_deref(), Some("docs/tax.pdf"), "a folder holding it");
        assert_eq!(blocker("docs/other.pdf"), None);
        assert_eq!(blocker("docs/tax.pdf.bak"), None);
        assert_eq!(blocker("photos/2024/a.jpg").as_deref(), Some("photos"), "inside a folder protecting its contents");
        assert_eq!(blocker("photoshop"), None);
        let how = protection_for_paths(&conn, &paths(&["docs/tax.pdf", "photos", "photos/a.jpg", "docs/x"])).unwrap();
        assert_eq!((how["docs/tax.pdf"], how["photos"], how["photos/a.jpg"]), ("self", "contents", "inside"));
        assert!(!how.contains_key("docs/x"));

        // Moves and renames keep it; copies do not get it.
        rewrite_path_meta(&conn, "docs", "papers").unwrap();
        assert_eq!(blocker("papers/tax.pdf").as_deref(), Some("papers/tax.pdf"));
        assert_eq!(blocker("docs/tax.pdf"), None);
        copy_path_meta(&conn, "papers", "papers copy").unwrap();
        assert_eq!(blocker("papers copy/tax.pdf"), None);

        set_protection(&conn, &paths(&["papers/tax.pdf"]), None, "ana").unwrap();
        assert_eq!(blocker("papers"), None);
    }
}

#[cfg(test)]
mod appearance_tests {
    use super::*;
    #[test]
    fn appearance_follows_folder_trees_and_validates_values() {
        let conn = Connection::open_in_memory().unwrap(); attach_index(&conn, ":memory:").unwrap(); migrate(&conn).unwrap();
        let paths = vec!["żółć_100%".to_string(), "żółć_100%/child".to_string()];
        set_folder_appearance(&conn, &paths, "#AB12EF", "photos").unwrap();
        set_folder_appearance(&conn, &["żółćX100Y/child".into()], "#123456", "work").unwrap();
        assert!(set_folder_appearance(&conn, &paths, "red;", "folder").is_err());
        assert!(set_folder_appearance(&conn, &paths, "", "<script>").is_err());
        copy_path_meta(&conn, &paths[0], "copy").unwrap();
        rewrite_path_meta(&conn, &paths[0], ".ownnas-trash/item").unwrap();
        let moved = folder_appearance_for_paths(&conn, &[".ownnas-trash/item/child".into(), "copy/child".into(), "żółćX100Y/child".into()]).unwrap();
        assert_eq!(moved.len(), 3);
        assert_eq!(moved["copy/child"].color, "#ab12ef");
        rewrite_path_meta(&conn, ".ownnas-trash/item", "restored").unwrap();
        delete_path_meta(&conn, "copy").unwrap();
        assert!(folder_appearance_for_paths(&conn, &["copy/child".into()]).unwrap().is_empty());
        assert!(folder_appearance_for_paths(&conn, &["restored/child".into()]).unwrap().contains_key("restored/child"));
        set_folder_appearance(&conn, &["restored/child".into()], "", "folder").unwrap();
        assert!(folder_appearance_for_paths(&conn, &["restored/child".into()]).unwrap().is_empty());
    }
}
