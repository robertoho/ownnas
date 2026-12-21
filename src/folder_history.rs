//! Folder history: snapshots of chosen folders ("Keep history" on a folder), whatever changes
//! them: programs writing on the server's disk, the apps, agents, or the web page. Snapshots are
//! taken once a folder has been quiet for a moment after changing (a program saving a project
//! writes many files at once), hourly or daily, with [restic](https://restic.net), into one
//! store in OwnNAS's data folder: what is in several snapshots, or several folders, is kept once.
//!
//! A snapshot holds the folder as a whole, so a project can be looked at, compared, and put
//! back as it was at that moment. Each history folder has an id of its own, carried by its
//! snapshots as the tag `folder:<id>`, so its history follows it when it is renamed or moved.

use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// Every snapshot carries this tag and host, so nothing else in the store is touched.
pub const TAG: &str = "ownnas-history";
const HOST: &str = "ownnas-history";
/// The store, its password, and restic's cache, in OwnNAS's data folder.
pub const STORE_DIR: &str = "history";
pub const PASSWORD_FILE: &str = "history-password";
pub const CACHE_DIR: &str = "history-cache";
/// How long a folder must be quiet after a change before its snapshot is taken.
pub const QUIET_SECS: i64 = 90;
/// Changes made while OwnNAS was not running, or that it did not see, are looked for this often
/// (restic then reads only what changed, and makes no snapshot when nothing did).
const LOOK_AGAIN_SECS: i64 = 6 * 3600;
/// Pruning (giving back the room of forgotten snapshots) runs at most this often.
const PRUNE_SECS: i64 = 86400;
/// `--skip-if-unchanged` arrived in restic 0.17.
const MIN_VERSION: (u32, u32) = (0, 17);

// ---- Which folders keep their history ----

pub fn ensure(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS folder_history (
            path TEXT PRIMARY KEY,
            id TEXT NOT NULL UNIQUE,
            every TEXT NOT NULL DEFAULT 'changes',
            months INTEGER NOT NULL DEFAULT 12,
            excludes TEXT NOT NULL DEFAULT '',
            created_at INTEGER NOT NULL,
            created_by TEXT NOT NULL DEFAULT '',
            last_snapshot INTEGER NOT NULL DEFAULT 0,
            last_look INTEGER NOT NULL DEFAULT 0,
            last_change INTEGER NOT NULL DEFAULT 0,
            last_error TEXT NOT NULL DEFAULT ''
        );",
    )
    .map_err(|_| "Could not create the folder history table".to_string())
}

/// A folder that keeps its history, and how.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Setting {
    pub path: String,
    pub id: String,
    /// `changes` (once quiet after changes), `hourly`, or `daily`.
    pub every: String,
    /// How many months of snapshots are kept (one a month for the older ones); 0 is forever.
    pub months: i64,
    /// Names or patterns left out (restic's `--exclude`), such as `build` or `*.tmp`.
    pub excludes: Vec<String>,
    pub created_at: i64,
    pub created_by: String,
    pub last_snapshot: i64,
    pub last_look: i64,
    pub last_change: i64,
    pub last_error: String,
}

const COLUMNS: &str = "path, id, every, months, excludes, created_at, created_by, last_snapshot, last_look, last_change, last_error";

fn setting(row: &rusqlite::Row) -> rusqlite::Result<Setting> {
    let excludes: String = row.get(4)?;
    Ok(Setting {
        path: row.get(0)?,
        id: row.get(1)?,
        every: row.get(2)?,
        months: row.get(3)?,
        excludes: excludes.lines().map(str::trim).filter(|line| !line.is_empty()).map(String::from).collect(),
        created_at: row.get(5)?,
        created_by: row.get(6)?,
        last_snapshot: row.get(7)?,
        last_look: row.get(8)?,
        last_change: row.get(9)?,
        last_error: row.get(10)?,
    })
}

pub fn all(conn: &Connection) -> Vec<Setting> {
    let Ok(mut stmt) = conn.prepare(&format!("SELECT {COLUMNS} FROM folder_history ORDER BY path")) else { return Vec::new() };
    stmt.query_map([], setting).map(|rows| rows.filter_map(Result::ok).collect()).unwrap_or_default()
}

pub fn get(conn: &Connection, path: &str) -> Option<Setting> {
    conn.query_row(&format!("SELECT {COLUMNS} FROM folder_history WHERE path = ?1"), [path], setting).optional().ok().flatten()
}

/// The history folder that holds `path` (itself, or the nearest folder above it).
pub fn holding(conn: &Connection, path: &str) -> Option<Setting> {
    let mut at = path.to_string();
    loop {
        if let Some(found) = get(conn, &at) {
            return Some(found);
        }
        match at.rfind('/') {
            Some(slash) => at.truncate(slash),
            None => return None,
        }
    }
}

/// Of `paths`, the folders that keep their history.
pub fn kept(conn: &Connection, paths: &[String]) -> HashSet<String> {
    let Ok(mut stmt) = conn.prepare("SELECT 1 FROM folder_history WHERE path = ?1") else { return HashSet::new() };
    paths.iter().filter(|path| stmt.exists([path.as_str()]).unwrap_or(false)).cloned().collect()
}

/// Turns history on for `path`, or changes how it is kept. A folder inside another history
/// folder, or holding one, is refused: its files are already in a history (or would be twice).
pub fn set(conn: &Connection, path: &str, every: &str, months: i64, excludes: &[String], by: &str) -> Result<Setting, String> {
    if path.is_empty() {
        return Err("Choose a folder: the whole library cannot keep a history (Settings → Backup backs it up)".into());
    }
    if crate::files::is_under_trash(path) {
        return Err("Folders in the Trash cannot keep a history".into());
    }
    if !matches!(every, "changes" | "hourly" | "daily") {
        return Err("Choose after changes, hourly, or daily".into());
    }
    if !(0..=600).contains(&months) {
        return Err("Choose how many months to keep".into());
    }
    let excludes: Vec<String> = excludes.iter().map(|line| line.trim().to_string()).filter(|line| !line.is_empty()).collect();
    if excludes.iter().any(|line| line.len() > 300 || line.chars().any(char::is_control)) || excludes.len() > 100 {
        return Err("The list of what to leave out is too long".into());
    }
    if get(conn, path).is_none() {
        if let Some(above) = holding(conn, path) {
            return Err(format!("“{}” already keeps the history of everything in it, this folder too", above.path));
        }
        let inside: Option<String> = conn
            .query_row("SELECT path FROM folder_history WHERE path >= ?1 AND path < ?2 LIMIT 1", params![format!("{path}/"), format!("{path}0")], |row| row.get(0))
            .optional()
            .map_err(|err| err.to_string())?;
        if let Some(inside) = inside {
            return Err(format!("“{inside}”, inside this folder, keeps its own history: turn that off first"));
        }
        let id: String = (0..16).map(|_| format!("{:x}", rand::random::<u8>() & 15)).collect();
        conn.execute(
            "INSERT INTO folder_history (path, id, every, months, excludes, created_at, created_by) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![path, id, every, months, excludes.join("\n"), crate::db::now_secs(), by],
        )
        .map_err(|err| err.to_string())?;
    } else {
        conn.execute("UPDATE folder_history SET every = ?2, months = ?3, excludes = ?4 WHERE path = ?1", params![path, every, months, excludes.join("\n")])
            .map_err(|err| err.to_string())?;
    }
    get(conn, path).ok_or_else(|| "Could not save the folder's history".into())
}

pub fn remove(conn: &Connection, path: &str) -> Result<Option<Setting>, String> {
    let found = get(conn, path);
    conn.execute("DELETE FROM folder_history WHERE path = ?1", [path]).map_err(|err| err.to_string())?;
    Ok(found)
}

fn note(conn: &Connection, path: &str, column: &str, value: i64) {
    let _ = conn.execute(&format!("UPDATE folder_history SET {column} = ?2 WHERE path = ?1"), params![path, value]);
}

fn note_error(conn: &Connection, path: &str, error: &str) {
    let _ = conn.execute("UPDATE folder_history SET last_error = ?2 WHERE path = ?1", params![path, error]);
}

// ---- The store ----

/// One snapshot of a folder, with what changed since the one before.
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub id: String,
    pub short_id: String,
    pub time: String,
    /// Where the folder was on the disk then.
    pub path: String,
    pub files: u64,
    pub bytes: u64,
    pub added: u64,
    pub changed: u64,
    pub removed: u64,
}

/// What changed between two snapshots: a path inside the folder, and `+`, `-`, `M` (contents),
/// `T` (a file became a folder or the other way) or `U` (only its details, such as its date).
#[derive(Serialize, Clone, Debug)]
pub struct Change {
    pub path: String,
    pub how: String,
    pub dir: bool,
}

/// An item of a folder in a snapshot.
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub name: String,
    pub path: String,
    pub dir: bool,
    pub size: u64,
    pub modified: String,
}

pub struct Store {
    restic: PathBuf,
    dir: PathBuf,
    cache: PathBuf,
    password: String,
}

impl Store {
    /// The store in `data`, made (with a password of its own) the first time.
    pub fn open(data: &Path) -> Result<Store, String> {
        let restic = crate::nas_backup::find_restic().ok_or("Folder history needs restic on the server (brew install restic, sudo apt install restic, or winget install restic.restic)")?;
        let version = crate::nas_backup::version(&restic).ok_or("restic on the server did not say its version")?;
        if (version.0, version.1) < MIN_VERSION {
            return Err(format!("Folder history needs restic 0.17 or newer; the server has {}.{}.{}", version.0, version.1, version.2));
        }
        let password_file = data.join(PASSWORD_FILE);
        let password = match std::fs::read_to_string(&password_file) {
            Ok(text) if !text.trim().is_empty() => text.trim().to_string(),
            _ => {
                let password = crate::nas_backup::new_password();
                write_private(&password_file, &password)?;
                password
            }
        };
        let store = Store { restic, dir: data.join(STORE_DIR), cache: data.join(CACHE_DIR), password };
        if !store.dir.join("config").is_file() {
            std::fs::create_dir_all(&store.dir).map_err(|err| format!("Could not make the history store: {err}"))?;
            store.run(&["init"], false)?;
        }
        Ok(store)
    }

    fn command(&self, args: &[&str], heavy: bool) -> Command {
        let mut cmd = Command::new(&self.restic);
        cmd.args(args)
            .env("RESTIC_REPOSITORY", &self.dir)
            .env("RESTIC_PASSWORD", &self.password)
            .env("RESTIC_CACHE_DIR", &self.cache)
            .env_remove("RESTIC_PASSWORD_FILE")
            .env_remove("RESTIC_PASSWORD_COMMAND")
            .env_remove("RESTIC_REPOSITORY_FILE")
            .stdin(Stdio::null());
        if heavy {
            // People using OwnNAS come first.
            let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2);
            cmd.env("GOMAXPROCS", (cores / 2).max(1).to_string());
            crate::nas_backup::lower_priority(&mut cmd);
        }
        cmd
    }

    fn run(&self, args: &[&str], heavy: bool) -> Result<String, String> {
        self.run_in(args, heavy, None)
    }

    fn run_in(&self, args: &[&str], heavy: bool, dir: Option<&Path>) -> Result<String, String> {
        let mut cmd = self.command(args, heavy);
        if let Some(dir) = dir {
            cmd.current_dir(dir);
        }
        let output = cmd.output().map_err(|err| format!("Could not run restic: {err}"))?;
        if output.status.success() {
            return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
        }
        Err(problem(&String::from_utf8_lossy(&output.stderr), &String::from_utf8_lossy(&output.stdout)))
    }

    /// A snapshot of `folder` (on disk) for `setting`. `None` when nothing changed since the
    /// last one (and `always` is false).
    pub fn snapshot(&self, folder: &Path, setting: &Setting, always: bool) -> Result<Option<String>, String> {
        let tag = format!("folder:{}", setting.id);
        // From inside the folder ("."): a snapshot holds the folder alone, at its top, so what
        // changes beside it (or in the folders above it) is not a change of its own.
        let mut args: Vec<&str> = vec!["backup", "--json", "--quiet", "--tag", TAG, "--tag", &tag, "--host", HOST];
        if !always {
            args.push("--skip-if-unchanged");
        }
        for exclude in &setting.excludes {
            args.push("--exclude");
            args.push(exclude);
        }
        args.push(".");
        let out = self.run_in(&args, true, Some(folder))?;
        let summary = out.lines().rev().filter_map(|line| serde_json::from_str::<Value>(line).ok()).find(|value| value["message_type"] == "summary");
        Ok(summary.and_then(|summary| summary["snapshot_id"].as_str().map(String::from)))
    }

    /// Forgets the snapshots past the keep rules: every one for two days, then one a day for a
    /// month, one a week for half a year, and one a month for `months` (0: forever).
    pub fn forget(&self, setting: &Setting) -> Result<usize, String> {
        let tag = format!("folder:{}", setting.id);
        let months = if setting.months == 0 { "-1".to_string() } else { setting.months.to_string() };
        let daily = if setting.months == 0 { 30 } else { (setting.months * 31).min(30) }.to_string();
        let weekly = if setting.months == 0 { 26 } else { (setting.months * 4 + 1).min(26) }.to_string();
        let out = self.run(
            &["forget", "--json", "--tag", &tag, "--host", HOST, "--group-by", "tags", "--keep-within", "2d", "--keep-daily", &daily, "--keep-weekly", &weekly, "--keep-monthly", &months, "--keep-last", "1"],
            true,
        )?;
        let groups: Vec<Value> = serde_json::from_str(out.trim()).unwrap_or_default();
        Ok(groups.iter().map(|group| group["remove"].as_array().map_or(0, Vec::len)).sum())
    }

    /// Gives back the room of forgotten snapshots.
    pub fn prune(&self) -> Result<(), String> {
        self.run(&["prune", "--quiet"], true).map(|_| ())
    }

    /// Forgets every snapshot of a history folder (when its history is deleted).
    pub fn forget_all(&self, id: &str) -> Result<(), String> {
        let tag = format!("folder:{id}");
        let snapshots = self.snapshots(id)?;
        if snapshots.is_empty() {
            return Ok(());
        }
        let mut args = vec!["forget", "--tag", &tag, "--host", HOST];
        let ids: Vec<&str> = snapshots.iter().map(|snapshot| snapshot.id.as_str()).collect();
        args.extend(ids);
        self.run(&args, true).map(|_| ())
    }

    /// The snapshots of a history folder, the newest first, each with what changed since the
    /// one before it.
    pub fn snapshots(&self, id: &str) -> Result<Vec<Snapshot>, String> {
        let tag = format!("folder:{id}");
        let out = self.run(&["snapshots", "--json", "--no-lock", "--tag", &tag, "--host", HOST], false)?;
        let items: Vec<Value> = serde_json::from_str(out.trim()).map_err(|_| "restic answered something OwnNAS did not understand".to_string())?;
        let mut snapshots: Vec<Snapshot> = Vec::new();
        let mut before: Option<u64> = None;
        let mut sorted = items;
        sorted.sort_by(|a, b| a["time"].as_str().unwrap_or("").cmp(b["time"].as_str().unwrap_or("")));
        for item in sorted {
            let summary = &item["summary"];
            let number = |key: &str| summary[key].as_u64().unwrap_or(0);
            let files = number("total_files_processed");
            let (changed, unmodified) = (number("files_changed"), number("files_unmodified"));
            snapshots.push(Snapshot {
                id: item["id"].as_str().unwrap_or_default().to_string(),
                short_id: item["short_id"].as_str().unwrap_or_default().to_string(),
                time: item["time"].as_str().unwrap_or_default().to_string(),
                path: item["paths"][0].as_str().unwrap_or_default().to_string(),
                files,
                bytes: number("total_bytes_processed"),
                added: number("files_new"),
                changed,
                removed: before.map_or(0, |before| before.saturating_sub(changed + unmodified)),
            });
            before = Some(files);
        }
        snapshots.reverse();
        Ok(snapshots)
    }

    /// What changed from snapshot `from` to snapshot `to`, as paths inside the folder.
    pub fn changes(&self, from: &Snapshot, to: &Snapshot) -> Result<Vec<Change>, String> {
        let out = self.run(&["diff", "--json", "--no-lock", &from.id, &to.id], false)?;
        let mut changes: Vec<Change> = out
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .filter(|value| value["message_type"] == "change")
            .filter_map(|value| {
                let inside = value["path"].as_str()?.trim_start_matches('/');
                // restic names folders with a "/" at the end.
                Some(Change { path: inside.trim_end_matches('/').to_string(), how: value["modifier"].as_str().unwrap_or("M").to_string(), dir: inside.ends_with('/') })
            })
            // A folder is listed as changed when anything in it is: the files say what.
            .filter(|change| !(change.how == "M" && change.path.is_empty()))
            .collect();
        changes.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(changes)
    }

    /// The items of the folder `inside` (a path inside the history folder; "" for itself) in a
    /// snapshot.
    pub fn list(&self, snapshot: &Snapshot, inside: &str) -> Result<Vec<Item>, String> {
        let dir = within(inside)?;
        let out = self.run(&["ls", "--json", "--no-lock", &snapshot.id, &dir], false)?;
        let mut items: Vec<Item> = out
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .filter(|value| value["struct_type"] == "node")
            .filter_map(|value| {
                let path = value["path"].as_str()?;
                let rest = path.strip_prefix(dir.trim_end_matches('/'))?.strip_prefix('/')?;
                (!rest.is_empty() && !rest.contains('/')).then(|| Item {
                    name: value["name"].as_str().unwrap_or(rest).to_string(),
                    path: if inside.is_empty() { rest.to_string() } else { format!("{inside}/{rest}") },
                    dir: value["type"] == "dir",
                    size: value["size"].as_u64().unwrap_or(0),
                    modified: value["mtime"].as_str().unwrap_or_default().to_string(),
                })
            })
            .collect();
        items.sort_by(|a, b| b.dir.cmp(&a.dir).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
        Ok(items)
    }

    /// A file as it was in a snapshot, to read.
    pub fn file(&self, snapshot: &Snapshot, inside: &str) -> Result<impl Read + Send + 'static, String> {
        if inside.is_empty() {
            return Err("Choose a file".into());
        }
        let file = within(inside)?;
        let mut child = self.command(&["dump", "--no-lock", &snapshot.id, &file], false).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|err| format!("Could not run restic: {err}"))?;
        let stdout = child.stdout.take().ok_or("Could not read the file")?;
        // The child is waited for once the file has been read (or dropped).
        Ok(Dump { child, stdout })
    }

    /// Writes the folder `inside` (or the whole history folder) as it was in a snapshot into
    /// `target`, which must be empty or not there yet.
    pub fn restore(&self, snapshot: &Snapshot, inside: &str, target: &Path) -> Result<(), String> {
        let source = format!("{}:{}", snapshot.id, within(inside)?);
        let target_text = target.display().to_string();
        self.run(&["restore", "--quiet", "--no-lock", &source, "--target", &target_text], true).map(|_| ())
    }

    /// How much room the store takes on the disk.
    pub fn size(&self) -> u64 {
        fn walk(dir: &Path) -> u64 {
            std::fs::read_dir(dir).map(|entries| entries.flatten().map(|entry| match entry.file_type() {
                Ok(kind) if kind.is_dir() => walk(&entry.path()),
                Ok(_) => entry.metadata().map(|meta| meta.len()).unwrap_or(0),
                Err(_) => 0,
            }).sum()).unwrap_or(0)
        }
        walk(&self.dir)
    }
}

struct Dump {
    child: std::process::Child,
    stdout: std::process::ChildStdout,
}

impl Read for Dump {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.stdout.read(buf)
    }
}

impl Drop for Dump {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// `inside` (a path inside a history folder) as restic names it in a snapshot: the folder is the
/// snapshot's top ("/").
fn within(inside: &str) -> Result<String, String> {
    let inside = inside.trim_matches('/');
    if inside.split('/').any(|part| part == ".." || part == ".") {
        return Err("Unknown item".into());
    }
    Ok(format!("/{inside}"))
}

/// What went wrong, from restic's own words.
fn problem(stderr: &str, stdout: &str) -> String {
    let from_json = stdout.lines().chain(stderr.lines()).filter_map(|line| serde_json::from_str::<Value>(line).ok()).find_map(|value| value["message"].as_str().map(String::from));
    let line = from_json.or_else(|| stderr.lines().map(str::trim).filter(|line| !line.is_empty()).last().map(String::from)).unwrap_or_else(|| "restic stopped".into());
    let line = line.trim_start_matches("Fatal: ").to_string();
    if line.contains("no space left") {
        return "The disk with OwnNAS's data folder is full".into();
    }
    line
}

fn write_private(path: &Path, text: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path).map_err(|_| "Could not save the history store's password".to_string())?;
    std::io::Write::write_all(&mut file, text.as_bytes()).map_err(|_| "Could not save the history store's password".to_string())
}

// ---- Taking snapshots ----

/// The background worker: hears of changes from the name index and takes snapshots.
#[derive(Default)]
pub struct FolderHistory {
    /// The history folders (kept in memory, since changes are told for every path).
    folders: Mutex<Vec<String>>,
    /// When a change was last seen in each history folder.
    touched: Mutex<HashMap<String, i64>>,
    /// Snapshots asked for now (Take a snapshot now, or history just turned on).
    asked: Mutex<HashSet<String>>,
    wake: (Mutex<bool>, Condvar),
    /// The folder a snapshot is being taken of.
    working: Mutex<Option<String>>,
    /// One restic writing to the store at a time.
    pub writing: Mutex<()>,
    started: AtomicBool,
}

impl FolderHistory {
    /// Reads which folders keep their history again (after one is turned on or off, or moved).
    pub fn reload(&self, conn: &Connection) {
        *self.folders.lock().unwrap_or_else(|err| err.into_inner()) = all(conn).into_iter().map(|setting| setting.path).collect();
    }

    /// `rel` was added, changed or removed.
    pub fn touch(&self, rel: &str) {
        let folders = self.folders.lock().unwrap_or_else(|err| err.into_inner());
        if let Some(folder) = folders.iter().find(|folder| rel == folder.as_str() || rel.strip_prefix(folder.as_str()).is_some_and(|rest| rest.starts_with('/'))) {
            self.touched.lock().unwrap_or_else(|err| err.into_inner()).insert(folder.clone(), crate::db::now_secs());
        }
    }

    /// Takes a snapshot of `path` as soon as it can.
    pub fn ask(&self, path: &str) {
        self.asked.lock().unwrap_or_else(|err| err.into_inner()).insert(path.to_string());
        self.wake();
    }

    pub fn wake(&self) {
        let (lock, signal) = &self.wake;
        *lock.lock().unwrap_or_else(|err| err.into_inner()) = true;
        signal.notify_all();
    }

    /// The folder a snapshot is being taken of now.
    pub fn working(&self) -> Option<String> {
        self.working.lock().unwrap_or_else(|err| err.into_inner()).clone()
    }

    /// Whether a snapshot of `path` is waiting to be taken.
    pub fn pending(&self, path: &str) -> bool {
        self.asked.lock().unwrap_or_else(|err| err.into_inner()).contains(path)
            || self.touched.lock().unwrap_or_else(|err| err.into_inner()).contains_key(path)
    }

    pub fn start(self: &Arc<Self>, db_path: PathBuf, root: PathBuf, data: PathBuf) {
        if self.started.swap(true, Ordering::SeqCst) {
            return;
        }
        if let Ok(conn) = crate::db::connect(&db_path) {
            self.reload(&conn);
        }
        let worker = self.clone();
        let _ = std::thread::Builder::new().name("ownnas-folder-history".into()).spawn(move || {
            let mut last_prune = 0i64;
            let mut forgotten = false;
            loop {
                {
                    let (lock, signal) = &worker.wake;
                    let mut woken = lock.lock().unwrap_or_else(|err| err.into_inner());
                    if !*woken {
                        woken = signal.wait_timeout(woken, Duration::from_secs(20)).map(|(guard, _)| guard).unwrap_or_else(|err| err.into_inner().0);
                    }
                    *woken = false;
                }
                let Ok(conn) = crate::db::connect(&db_path) else { continue };
                let settings = all(&conn);
                if settings.is_empty() {
                    continue;
                }
                let now = crate::db::now_secs();
                for setting in settings {
                    let touched = worker.touched.lock().unwrap_or_else(|err| err.into_inner()).get(&setting.path).copied();
                    let last_change = setting.last_change.max(touched.unwrap_or(0));
                    if touched.is_some_and(|at| at > setting.last_change) {
                        note(&conn, &setting.path, "last_change", last_change);
                    }
                    let asked = worker.asked.lock().unwrap_or_else(|err| err.into_inner()).contains(&setting.path);
                    let looked = setting.last_look.max(setting.last_snapshot);
                    let every = match setting.every.as_str() { "hourly" => 3600, "daily" => 86400, _ => 0 };
                    let changed = last_change > looked && now - last_change >= QUIET_SECS && now - looked >= every;
                    if !(asked || changed || now - looked >= LOOK_AGAIN_SECS.max(every)) || crate::files::is_under_trash(&setting.path) {
                        continue;
                    }
                    let folder = root.join(&setting.path);
                    if !folder.is_dir() {
                        continue;
                    }
                    let store = match Store::open(&data) {
                        Ok(store) => store,
                        Err(err) => {
                            note_error(&conn, &setting.path, &err);
                            continue;
                        }
                    };
                    *worker.working.lock().unwrap_or_else(|err| err.into_inner()) = Some(setting.path.clone());
                    let result = {
                        let _writing = worker.writing.lock().unwrap_or_else(|err| err.into_inner());
                        store.snapshot(&folder, &setting, asked && setting.last_snapshot == 0)
                    };
                    *worker.working.lock().unwrap_or_else(|err| err.into_inner()) = None;
                    worker.asked.lock().unwrap_or_else(|err| err.into_inner()).remove(&setting.path);
                    // Changes seen while the snapshot was taken wait for the next one.
                    {
                        let mut touched_now = worker.touched.lock().unwrap_or_else(|err| err.into_inner());
                        if touched_now.get(&setting.path).is_some_and(|at| *at <= last_change) {
                            touched_now.remove(&setting.path);
                        }
                    }
                    note(&conn, &setting.path, "last_look", crate::db::now_secs());
                    match result {
                        Ok(made) => {
                            note_error(&conn, &setting.path, "");
                            if made.is_some() {
                                note(&conn, &setting.path, "last_snapshot", crate::db::now_secs());
                                let _writing = worker.writing.lock().unwrap_or_else(|err| err.into_inner());
                                forgotten |= store.forget(&setting).unwrap_or(0) > 0;
                            }
                        }
                        Err(err) => note_error(&conn, &setting.path, &err),
                    }
                }
                if forgotten && now - last_prune >= PRUNE_SECS {
                    if let Ok(store) = Store::open(&data) {
                        let _writing = worker.writing.lock().unwrap_or_else(|err| err.into_inner());
                        if store.prune().is_ok() {
                            last_prune = now;
                            forgotten = false;
                        }
                    }
                }
            }
        });
    }
}

/// A name for a copy of `name` restored from a snapshot taken at `time` (restic's RFC 3339):
/// "Project (as of 2026-12-21 14.30)", or "plan (as of …).txt" for a file.
pub fn copy_name(name: &str, time: &str, file: bool) -> String {
    let when = chrono::DateTime::parse_from_rfc3339(time)
        .map(|at| at.with_timezone(&chrono::Local).format("%Y-%m-%d %H.%M").to_string())
        .unwrap_or_else(|_| time.chars().take(16).collect::<String>().replace([':', 'T'], " "));
    match name.rfind('.').filter(|dot| file && *dot > 0) {
        Some(dot) => format!("{} (as of {when}){}", &name[..dot], &name[dot..]),
        None => format!("{name} (as of {when})"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conn() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        ensure(&conn).unwrap();
        conn
    }

    #[test]
    fn folders_keep_their_history_once() {
        let conn = conn();
        let made = set(&conn, "Work/Project", "changes", 12, &["build".into(), " ".into(), "*.tmp".into()], "ada").unwrap();
        assert_eq!(made.excludes, ["build", "*.tmp"]);
        assert_eq!(made.id.len(), 16);
        assert_eq!(holding(&conn, "Work/Project/src/main.c").unwrap().path, "Work/Project");
        assert!(holding(&conn, "Work/Project2").is_none());
        assert!(set(&conn, "Work/Project/src", "changes", 12, &[], "ada").unwrap_err().contains("already keeps"));
        assert!(set(&conn, "Work", "changes", 12, &[], "ada").unwrap_err().contains("keeps its own history"));
        assert!(set(&conn, "", "changes", 12, &[], "ada").is_err());
        assert!(set(&conn, "Work/Other", "weekly", 12, &[], "ada").is_err());
        let changed = set(&conn, "Work/Project", "hourly", 0, &[], "ada").unwrap();
        assert_eq!((changed.id, changed.every.as_str(), changed.months), (made.id, "hourly", 0), "the same history, kept another way");
        assert_eq!(kept(&conn, &["Work/Project".into(), "Work".into()]), HashSet::from(["Work/Project".to_string()]));
        remove(&conn, "Work/Project").unwrap();
        assert!(all(&conn).is_empty());
    }

    #[test]
    fn changes_are_heard_inside_history_folders_only() {
        let conn = conn();
        set(&conn, "Work/Project", "changes", 12, &[], "ada").unwrap();
        let history = FolderHistory::default();
        history.reload(&conn);
        history.touch("Work/Project2/a.txt");
        history.touch("Work/notes.txt");
        assert!(!history.pending("Work/Project"));
        history.touch("Work/Project/src/a.c");
        assert!(history.pending("Work/Project"));
    }

    #[test]
    fn copies_are_named_for_their_moment() {
        let time = "2026-12-21T14:30:05+01:00";
        let local = chrono::DateTime::parse_from_rfc3339(time).unwrap().with_timezone(&chrono::Local).format("%Y-%m-%d %H.%M").to_string();
        assert_eq!(copy_name("Project", time, false), format!("Project (as of {local})"));
        assert_eq!(copy_name("plan.v2.txt", time, true), format!("plan.v2 (as of {local}).txt"));
        assert_eq!(copy_name(".env", time, true), format!(".env (as of {local})"));
    }

    /// With restic installed: snapshots after changes, what changed, browsing, a file, and a
    /// folder put back.
    #[test]
    fn keeps_a_folder_as_it_was() {
        if crate::nas_backup::find_restic().is_none() {
            eprintln!("restic is not installed: skipped");
            return;
        }
        let dir = std::env::temp_dir().join(format!("ownnas-history-{}-{}", std::process::id(), rand::random::<u32>()));
        let (root, data) = (dir.join("root"), dir.join("data"));
        let folder = root.join("Project");
        std::fs::create_dir_all(folder.join("src")).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(folder.join("a.txt"), "one").unwrap();
        std::fs::write(folder.join("src/main.c"), "int main;").unwrap();
        std::fs::write(folder.join("cache.tmp"), "skip me").unwrap();
        let conn = conn();
        let setting = set(&conn, "Project", "changes", 12, &["*.tmp".into()], "ada").unwrap();
        let store = Store::open(&data).unwrap();
        let first = store.snapshot(&folder, &setting, true).unwrap();
        assert!(first.is_some());
        assert_eq!(store.snapshot(&folder, &setting, false).unwrap(), None, "nothing changed");
        std::fs::remove_file(folder.join("a.txt")).unwrap();
        std::fs::write(folder.join("src/main.c"), "int main(void);").unwrap();
        std::fs::write(folder.join("b.txt"), "two").unwrap();
        assert!(store.snapshot(&folder, &setting, false).unwrap().is_some());
        let snapshots = store.snapshots(&setting.id).unwrap();
        assert_eq!(snapshots.len(), 2);
        let snapshots = snapshots;
        let (newest, oldest) = (&snapshots[0], &snapshots[1]);
        assert_eq!((newest.added, newest.changed, newest.removed), (1, 1, 1));
        std::fs::create_dir_all(folder.join("assets")).unwrap();
        std::fs::write(folder.join("assets/logo.png"), "png").unwrap();
        assert!(store.snapshot(&folder, &setting, false).unwrap().is_some());
        let changes: Vec<(String, String)> = store.changes(oldest, newest).unwrap().into_iter().map(|c| (c.path, c.how)).collect();
        assert_eq!(changes, [("a.txt".into(), "-".into()), ("b.txt".into(), "+".into()), ("src/main.c".into(), "M".into())]);
        let latest = &store.snapshots(&setting.id).unwrap()[0];
        let added: Vec<(String, bool)> = store.changes(newest, latest).unwrap().into_iter().map(|c| (c.path, c.dir)).collect();
        assert_eq!(added, [("assets".into(), true), ("assets/logo.png".into(), false)]);
        let names: Vec<String> = store.list(oldest, "").unwrap().into_iter().map(|item| item.name).collect();
        assert_eq!(names, ["src", "a.txt"], "folders first; *.tmp left out");
        assert_eq!(store.list(oldest, "src").unwrap()[0].path, "src/main.c");
        let mut text = String::new();
        store.file(oldest, "src/main.c").unwrap().read_to_string(&mut text).unwrap();
        assert_eq!(text, "int main;");
        let target = root.join("Project (old)");
        store.restore(oldest, "", &target).unwrap();
        assert_eq!(std::fs::read_to_string(target.join("a.txt")).unwrap(), "one");
        assert!(!target.join("b.txt").exists());
        store.forget_all(&setting.id).unwrap();
        assert!(store.snapshots(&setting.id).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
