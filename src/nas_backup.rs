//! Backing up the NAS with restic: the library and OwnNAS's own data (its database, file
//! history, and settings) go to a drive, an S3-compatible bucket, another machine over SFTP, or
//! one of rclone's remotes (Google Drive among them), as encrypted snapshots. OwnNAS runs
//! `restic` for each step, on a schedule or when asked, keeps the snapshots the admin chose (so
//! many days, weeks, and months), checks a sample of the backup once a month, and restores a
//! folder from any snapshot into the library.
//!
//! There can be several destinations (a drive at home and a cloud far away, say), each a backup
//! of its own: its schedule, keep rules, password, and state. One restic command runs at a time,
//! so two backups due together run one after the other.
//!
//! The settings are in the database. The backups' passwords and the S3 secret keys are in a file
//! next to it, which is never backed up itself: without the password a backup cannot be read.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rand::Rng;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The one destination there was before there could be several: it is the first of them now,
/// with this id, and keeps its state under the old name.
const SETTING_CONFIG: &str = "nas_backup_config";
const SETTING_DESTINATIONS: &str = "nas_backup_destinations";
const SETTING_STATE: &str = "nas_backup_state";
pub const MAIN: &str = "main";
/// Enough for a drive, a second drive, and a cloud or two.
pub const MAX_DESTINATIONS: usize = 8;
const SECRETS_FILE: &str = "backup-secrets.json";
/// A copy of the database made for each backup, since the live one changes while it is read.
const STAGING_DIR: &str = "backup-staging";
/// restic's cache of the backup's index, which makes each run quicker.
const CACHE_DIR: &str = "backup-cache";
/// Every snapshot OwnNAS makes carries this tag and host, so its keep rules only touch those.
const TAG: &str = "ownnas";
const HOST: &str = "ownnas";
/// Where restored folders go, inside the library.
pub const RESTORE_FOLDER: &str = "Restored from backup";
/// `restore <snapshot>:<folder>` arrived in restic 0.17.
const MIN_VERSION: (u32, u32) = (0, 17);
/// A sample of the backup is read back this often.
const VERIFY_EVERY: i64 = 30 * 86400;
/// After a failed run, it is tried again this much later, a few times.
const RETRY_AFTER: i64 = 3600;
const RETRIES: u32 = 3;
/// A backup does not start with less room than this at the destination (on a drive) or in
/// OwnNAS's data folder (for the database copy and restic's cache).
const MIN_FREE: u64 = 512 * 1024 * 1024;
/// At a drive, a little room is enough to start a backup that adds little: restic writes 16 MB
/// at a time.
const MIN_FREE_DESTINATION: u64 = 64 * 1024 * 1024;
/// How the errors about a full destination begin, so the state can tell them apart.
const FULL: &str = "The backup destination is full";

// restic's exit codes.
const EXIT_PARTIAL: i32 = 3;
const EXIT_NO_REPOSITORY: i32 = 10;
const EXIT_LOCKED: i32 = 11;
const EXIT_WRONG_PASSWORD: i32 = 12;
/// Not restic's: OwnNAS stopped it at an error it was going to retry.
const EXIT_GAVE_UP: i32 = -2;

/// Where backups go.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Destination {
    /// "local", "s3", "sftp", or "rclone".
    pub kind: String,
    /// rclone: the remote's name in rclone's config (the folder in it is `path`).
    pub remote: String,
    /// rclone: the remote's backend ("drive", "onedrive"…), as rclone said when it was saved.
    pub remote_type: String,
    /// local: a folder on this computer, such as a USB drive. sftp: the folder on the other machine.
    pub path: String,
    /// s3: "s3.amazonaws.com", "https://s3.eu-central-003.backblazeb2.com", "http://minio:9000"…
    pub endpoint: String,
    pub bucket: String,
    /// s3: a folder inside the bucket.
    pub prefix: String,
    pub region: String,
    pub access_key_id: String,
    /// sftp
    pub host: String,
    pub port: u16,
    pub user: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Config {
    /// Which destination this is (`MAIN` for the first one there ever was).
    pub id: String,
    /// What the page calls it: "USB drive", "Google Drive"…
    pub name: String,
    pub enabled: bool,
    pub destination: Destination,
    /// "daily", "weekly", or "manual".
    pub frequency: String,
    /// When in the day, in minutes after midnight on this computer's clock, so a backup at
    /// 03:00 stays at 03:00 when the clocks change.
    pub minute: u32,
    /// For weekly backups, the day: 0 is Sunday.
    pub weekday: u8,
    pub keep_daily: u32,
    pub keep_weekly: u32,
    pub keep_monthly: u32,
    /// Leave the library's Trash out.
    pub skip_trash: bool,
    /// restic exclude patterns, such as `*.tmp` or a folder's full path.
    pub excludes: Vec<String>,
    /// Go easy on this computer: restic at low priority, on half the processor's cores and
    /// reading one file at a time, with the thumbnail, photo, and text indexers waiting.
    pub gentle: bool,
    /// When the schedule was last saved: slots before it are not caught up on.
    pub saved_at: i64,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            enabled: false,
            destination: Destination::default(),
            frequency: "daily".into(),
            minute: 3 * 60,
            weekday: 0,
            keep_daily: 7,
            keep_weekly: 4,
            keep_monthly: 12,
            skip_trash: true,
            excludes: Vec::new(),
            gentle: true,
            saved_at: 0,
        }
    }
}

/// The passwords and keys of every destination: the first one's (`MAIN`) where they always were,
/// the others' by id.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Secrets {
    pub password: String,
    pub s3_secret: String,
    pub others: std::collections::BTreeMap<String, Keys>,
}

/// One destination's backup password, and its S3 secret key.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Keys {
    pub password: String,
    pub s3_secret: String,
}

impl Secrets {
    pub fn keys(&self, id: &str) -> Keys {
        if id == MAIN {
            Keys { password: self.password.clone(), s3_secret: self.s3_secret.clone() }
        } else {
            self.others.get(id).cloned().unwrap_or_default()
        }
    }

    pub fn set_keys(&mut self, id: &str, keys: Keys) {
        if id == MAIN {
            self.password = keys.password;
            self.s3_secret = keys.s3_secret;
        } else {
            self.others.insert(id.to_string(), keys);
        }
    }

    pub fn forget(&mut self, id: &str) {
        if id == MAIN {
            self.password.clear();
            self.s3_secret.clear();
        } else {
            self.others.remove(id);
        }
    }
}

/// What a backup did.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Summary {
    pub snapshot: String,
    pub files_new: u64,
    pub files_changed: u64,
    pub files_unmodified: u64,
    pub data_added: u64,
    pub total_files: u64,
    pub total_bytes: u64,
    pub seconds: f64,
    /// Files restic could not read (the snapshot has everything else).
    pub unreadable: u64,
}

/// How the backups have gone, kept in the database.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct State {
    pub last_started: i64,
    pub last_finished: i64,
    /// "ok", "warning" (some files unreadable), "failed", or "stopped".
    pub last_result: String,
    pub last_error: Option<String>,
    pub last_summary: Option<Summary>,
    pub last_success: i64,
    pub failures_in_row: u32,
    /// The last run failed because there was no room left: trying again in an hour would not help.
    pub full: bool,
    /// The last "Free up space": when it ended, and why it failed.
    pub last_tidied: i64,
    pub tidy_error: Option<String>,
    pub last_verified: i64,
    pub verify_result: String,
    pub verify_error: Option<String>,
    /// What the backup takes at the destination, after deduplication and compression.
    pub stored_bytes: Option<u64>,
    pub last_restore: Option<Restored>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Restored {
    pub snapshot: String,
    /// The folder in the library it went to.
    pub to: String,
    pub finished: i64,
    pub error: Option<String>,
}

/// What is happening right now.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    /// "backup", "restore", or "verify".
    pub action: String,
    /// The destination it is for.
    pub destination: String,
    /// What that step is doing, in words.
    pub phase: String,
    pub percent: f64,
    pub files_done: u64,
    pub total_files: u64,
    pub bytes_done: u64,
    pub total_bytes: u64,
    pub seconds_remaining: Option<u64>,
    pub current: Option<String>,
    pub started: i64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub id: String,
    pub short_id: String,
    pub time: String,
    pub paths: Vec<String>,
    /// Where the library was when the snapshot was made.
    pub library: Option<String>,
    pub total_files: Option<u64>,
    pub total_bytes: Option<u64>,
    pub data_added: Option<u64>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub name: String,
    pub dir: bool,
    pub size: u64,
    pub mtime: String,
}

/// The backup worker: one restic command at a time.
#[derive(Default)]
pub struct NasBackup {
    progress: Mutex<Option<Progress>>,
    child: Mutex<Option<Arc<Mutex<Child>>>>,
    stop: AtomicBool,
    /// Each destination's snapshots, as last listed.
    snapshots: Mutex<std::collections::HashMap<String, Vec<Snapshot>>>,
    started: AtomicBool,
}

/// Everything a restic command needs.
#[derive(Clone)]
pub struct Context {
    pub restic: PathBuf,
    pub root: PathBuf,
    pub data: PathBuf,
    pub db_path: PathBuf,
    /// The destination's settings (its id among them).
    pub config: Config,
    pub secrets: Keys,
}

// ---- Settings and secrets ----

/// Every destination, in the order the page shows them. Before there could be several, the one
/// there was is the first, as `MAIN`.
pub fn load_all(conn: &rusqlite::Connection) -> Vec<Config> {
    let mut all: Vec<Config> = match crate::db::get_setting(conn, SETTING_DESTINATIONS).ok().flatten() {
        Some(text) => serde_json::from_str(&text).unwrap_or_default(),
        None => {
            let old: Option<Config> = crate::db::get_setting(conn, SETTING_CONFIG).ok().flatten().and_then(|text| serde_json::from_str(&text).ok());
            old.filter(|config| !config.destination.kind.is_empty())
                .map(|mut config| {
                    config.id = MAIN.into();
                    config
                })
                .into_iter()
                .collect()
        }
    };
    for config in all.iter_mut().filter(|config| config.name.is_empty()) {
        config.name = default_name(&config.destination);
    }
    all
}

pub fn save_all(conn: &rusqlite::Connection, all: &[Config]) -> Result<(), String> {
    crate::db::set_setting(conn, SETTING_DESTINATIONS, Some(&serde_json::to_string(all).unwrap_or_default()))
}

/// A destination by id; with none, the first.
pub fn load_one(conn: &rusqlite::Connection, id: Option<&str>) -> Option<Config> {
    let all = load_all(conn);
    match id.filter(|id| !id.is_empty()) {
        Some(id) => all.into_iter().find(|config| config.id == id),
        None => all.into_iter().next(),
    }
}

/// An id for a new destination: a few letters and digits.
pub fn new_id(taken: &[Config]) -> String {
    loop {
        let id: String = (0..8).map(|_| char::from(b"abcdefghijklmnopqrstuvwxyz0123456789"[rand::thread_rng().gen_range(0..36)])).collect();
        if id != MAIN && !taken.iter().any(|config| config.id == id) {
            return id;
        }
    }
}

/// What the page calls a destination that was given no name.
pub fn default_name(d: &Destination) -> String {
    match d.kind.as_str() {
        "local" => "Drive".into(),
        "s3" => "Bucket".into(),
        "sftp" => d.host.clone(),
        "rclone" if d.remote_type == "drive" => "Google Drive".into(),
        "rclone" => d.remote.clone(),
        _ => "Backup".into(),
    }
}

fn state_key(id: &str) -> String {
    if id == MAIN || id.is_empty() { SETTING_STATE.into() } else { format!("{SETTING_STATE}:{id}") }
}

pub fn load_state(conn: &rusqlite::Connection, id: &str) -> State {
    crate::db::get_setting(conn, &state_key(id)).ok().flatten().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
}

fn save_state(conn: &rusqlite::Connection, id: &str, state: &State) {
    let _ = crate::db::set_setting(conn, &state_key(id), Some(&serde_json::to_string(state).unwrap_or_default()));
}

/// A destination taken off the list: its state goes too (the backup at the destination stays).
pub fn forget_state(conn: &rusqlite::Connection, id: &str) {
    let _ = crate::db::set_setting(conn, &state_key(id), None);
}

pub fn load_secrets(data: &Path) -> Secrets {
    std::fs::read(data.join(SECRETS_FILE)).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
}

pub fn save_secrets(data: &Path, secrets: &Secrets) -> Result<(), String> {
    let path = data.join(SECRETS_FILE);
    let body = serde_json::to_vec_pretty(secrets).unwrap_or_default();
    let temp = data.join(format!("{SECRETS_FILE}.tmp"));
    {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&temp).map_err(|_| "Could not save the backup password".to_string())?;
        std::io::Write::write_all(&mut file, &body).map_err(|_| "Could not save the backup password".to_string())?;
    }
    std::fs::rename(&temp, &path).map_err(|_| "Could not save the backup password".to_string())
}

/// A password for a new backup: 32 letters and digits, easy to write down in groups.
pub fn new_password() -> String {
    const CHARS: &[u8] = b"abcdefghjkmnpqrstuvwxyz23456789";
    let mut rng = rand::thread_rng();
    (0..32).map(|i| {
        let c = CHARS[rng.gen_range(0..CHARS.len())] as char;
        if i > 0 && i % 4 == 0 { format!("-{c}") } else { c.to_string() }
    }).collect()
}

/// Checks a destination before it is saved. Returns it tidied up.
pub fn validate(destination: &Destination, root: &Path, data: &Path) -> Result<Destination, String> {
    let mut d = destination.clone();
    for field in [&mut d.remote, &mut d.remote_type, &mut d.path, &mut d.endpoint, &mut d.bucket, &mut d.prefix, &mut d.region, &mut d.access_key_id, &mut d.host, &mut d.user] {
        *field = field.trim().to_string();
    }
    match d.kind.as_str() {
        "local" => {
            let path = PathBuf::from(&d.path);
            if !path.is_absolute() {
                return Err("Choose the backup folder by its full path, such as /Volumes/Backup/ownnas".into());
            }
            let real = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
            // The folder may not exist yet; what matters is where it would be.
            let target = match path.ancestors().find(|a| a.exists()) {
                Some(existing) => real(existing).join(path.strip_prefix(existing).unwrap_or(Path::new(""))),
                None => path.clone(),
            };
            for (inside, name) in [(real(root), "the library"), (real(data), "OwnNAS's data folder")] {
                if target.starts_with(&inside) || inside.starts_with(&target) {
                    return Err(format!("Keep the backup outside {name}: it would back itself up"));
                }
            }
        }
        "s3" => {
            if d.endpoint.is_empty() {
                d.endpoint = "s3.amazonaws.com".into();
            }
            d.endpoint = d.endpoint.trim_end_matches('/').to_string();
            d.prefix = d.prefix.trim_matches('/').to_string();
            if d.bucket.is_empty() || !d.bucket.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.' || c == '_') {
                return Err("Enter the bucket's name (letters, digits, dots, and dashes)".into());
            }
            if d.access_key_id.is_empty() {
                return Err("Enter the access key ID".into());
            }
        }
        "sftp" => {
            if d.host.is_empty() || d.host.contains(['/', ' ', '@']) {
                return Err("Enter the other machine's name or address".into());
            }
            if d.user.is_empty() || d.user.contains(['/', ' ', '@', ':']) {
                return Err("Enter the user name to sign in to the other machine with".into());
            }
            if d.path.is_empty() {
                return Err("Enter the folder on the other machine, such as /backups/ownnas".into());
            }
            if d.port == 0 {
                d.port = 22;
            }
        }
        "rclone" => {
            if !crate::remotes::valid_name(&d.remote) {
                return Err("Choose one of rclone's remotes".into());
            }
            d.path = crate::remotes::clean_path(&d.path).filter(|path| !path.is_empty()).ok_or("Enter the folder on the remote, such as backups/ownnas")?;
        }
        _ => return Err("Choose where backups go".into()),
    }
    if d.kind != "rclone" {
        d.remote.clear();
        d.remote_type.clear();
    }
    Ok(d)
}

/// The repository in restic's terms.
pub fn repository(d: &Destination) -> String {
    match d.kind.as_str() {
        "s3" => {
            let endpoint = &d.endpoint;
            let prefix = if d.prefix.is_empty() { String::new() } else { format!("/{}", d.prefix) };
            format!("s3:{endpoint}/{}{prefix}", d.bucket)
        }
        "sftp" => {
            // In the URL form an absolute path follows a second slash, "…:22//srv/backup".
            let port = if d.port == 0 { 22 } else { d.port };
            format!("sftp://{}@{}:{}/{}", d.user, d.host, port, d.path)
        }
        "rclone" => format!("rclone:{}:{}", d.remote, d.path),
        _ => d.path.clone(),
    }
}

/// A short description of the destination for the page.
pub fn describe(d: &Destination) -> String {
    match d.kind.as_str() {
        "s3" => format!("{}/{}{}", d.endpoint, d.bucket, if d.prefix.is_empty() { String::new() } else { format!("/{}", d.prefix) }),
        "sftp" => format!("{}@{}:{}", d.user, d.host, d.path),
        "rclone" => format!("{}:{}", d.remote, d.path),
        _ => d.path.clone(),
    }
}

// ---- Finding restic ----

/// Where restic is, also in the usual install folders a service's bare PATH lacks.
pub fn find_restic() -> Option<PathBuf> {
    if let Some(path) = crate::helper_tools::find("restic") {
        return Some(path);
    }
    let candidates: &[&str] = if cfg!(windows) { &[] } else { &["/opt/homebrew/bin/restic", "/usr/local/bin/restic", "/usr/bin/restic", "/snap/bin/restic"] };
    candidates.iter().map(PathBuf::from).find(|p| p.is_file())
}

/// restic's version, such as (0, 19, 1).
pub fn version(restic: &Path) -> Option<(u32, u32, u32)> {
    let output = Command::new(restic).arg("version").stdin(Stdio::null()).output().ok()?;
    parse_version(&String::from_utf8_lossy(&output.stdout))
}

fn parse_version(text: &str) -> Option<(u32, u32, u32)> {
    let word = text.split_whitespace().nth(1)?;
    let mut parts = word.trim_start_matches('v').split('.').map(|p| p.chars().take_while(char::is_ascii_digit).collect::<String>().parse::<u32>().ok());
    Some((parts.next()??, parts.next()??, parts.next().flatten().unwrap_or(0)))
}

pub fn new_enough(version: (u32, u32, u32)) -> bool {
    (version.0, version.1) >= MIN_VERSION
}

// ---- The schedule ----

/// The next scheduled time after `now`, on this computer's clock.
pub fn next_slot(config: &Config, now: i64) -> Option<i64> {
    slots_in(config, now, &chrono::Local).find(|&slot| slot > now)
}

/// The scheduled times from a week before `now` to a week after it, in order.
fn slots_in<Tz: chrono::TimeZone>(config: &Config, now: i64, tz: &Tz) -> impl Iterator<Item = i64> {
    use chrono::{Datelike, Duration as Days, NaiveTime};
    let scheduled = matches!(config.frequency.as_str(), "daily" | "weekly");
    let weekly = config.frequency == "weekly";
    let minute = config.minute.min(24 * 60 - 1);
    let time = NaiveTime::from_hms_opt(minute / 60, minute % 60, 0).unwrap_or_default();
    let today = tz.timestamp_opt(now, 0).single().map(|at| at.date_naive());
    let weekday = u32::from(config.weekday % 7);
    let tz = tz.clone();
    (-8i64..=8)
        .filter_map(move |offset| {
            let day = today? + Days::days(offset);
            if !scheduled || (weekly && day.weekday().num_days_from_sunday() != weekday) {
                return None;
            }
            let at = day.and_time(time);
            // In the hour skipped when clocks go forward, an hour later.
            tz.from_local_datetime(&at)
                .earliest()
                .or_else(|| tz.from_local_datetime(&(at + Days::hours(1))).earliest())
                .map(|at| at.timestamp())
        })
}

/// Whether a scheduled backup should start now: a slot passed since the last one started (also
/// one missed while the computer was off), or the last one failed and a retry is due.
pub fn due(config: &Config, state: &State, now: i64) -> bool {
    due_in(config, state, now, &chrono::Local)
}

fn due_in<Tz: chrono::TimeZone>(config: &Config, state: &State, now: i64, tz: &Tz) -> bool {
    if !config.enabled {
        return false;
    }
    if state.last_result == "failed" && !state.full && state.failures_in_row > 0 && state.failures_in_row <= RETRIES && now - state.last_finished >= RETRY_AFTER {
        return config.frequency != "manual";
    }
    match slots_in(config, now, tz).filter(|&slot| slot <= now).last() {
        Some(slot) => state.last_started < slot && slot >= config.saved_at,
        None => false,
    }
}

/// A notice for the page's Health line: the last backup failed, or none has worked for too long.
pub fn alert(config: &Config, state: &State, now: i64) -> Option<Value> {
    if !config.enabled {
        return None;
    }
    if state.last_result == "failed" {
        return Some(serde_json::json!({ "kind": "backup", "level": "low", "problem": "failed", "error": state.last_error, "lastSuccess": state.last_success, "destination": config.id, "name": config.name }));
    }
    let interval = match config.frequency.as_str() {
        "daily" => 86400,
        "weekly" => 7 * 86400,
        _ => return None,
    };
    let since = if state.last_success > 0 { state.last_success } else { config.saved_at };
    (since > 0 && now - since > 2 * interval + 6 * 3600)
        .then(|| serde_json::json!({ "kind": "backup", "level": "low", "problem": "late", "lastSuccess": state.last_success, "destination": config.id, "name": config.name }))
}

// ---- Running restic ----

impl Context {
    fn command(&self, args: &[&str]) -> Command {
        let mut cmd = Command::new(&self.restic);
        let d = &self.config.destination;
        if d.kind == "sftp" {
            // No password prompts: the other machine must accept this computer's SSH key.
            let port = if d.port == 0 { 22 } else { d.port };
            cmd.arg("-o").arg(format!("sftp.args=-p {port} -o BatchMode=yes -o StrictHostKeyChecking=accept-new -o ConnectTimeout=20"));
        }
        if d.kind == "rclone" {
            // restic starts rclone itself, with the remotes' settings OwnNAS was given.
            let settings = crate::remotes::settings_from(&self.db_path);
            if let Some(program) = crate::remotes::program(&settings) {
                cmd.arg("-o").arg(format!("rclone.program={}", program.display()));
            }
            if !settings.config.is_empty() {
                cmd.env("RCLONE_CONFIG", &settings.config);
            }
            if d.remote_type == "drive" {
                // What restic deletes (old snapshots' data, when pruning) is deleted, not moved
                // to Google Drive's own trash, where it would keep taking the account's room.
                cmd.arg("-o").arg("rclone.args=serve restic --stdio --b2-hard-delete --drive-use-trash=false");
                // Fewer, larger files: Google Drive is slow with many small ones and limits how
                // many requests are made a second.
                cmd.arg("--pack-size").arg("64");
            }
        }
        cmd.args(args)
            .env("RESTIC_REPOSITORY", repository(d))
            .env("RESTIC_PASSWORD", &self.secrets.password)
            .env("RESTIC_CACHE_DIR", self.data.join(CACHE_DIR))
            .env("RESTIC_PROGRESS_FPS", "1")
            .env_remove("RESTIC_PASSWORD_FILE")
            .env_remove("RESTIC_PASSWORD_COMMAND")
            .env_remove("RESTIC_REPOSITORY_FILE")
            .stdin(Stdio::null());
        // The commands that read or write the whole backup.
        if self.config.gentle && matches!(args.first(), Some(&("backup" | "check" | "forget" | "prune" | "restore"))) {
            let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2);
            cmd.env("GOMAXPROCS", (cores / 2).max(1).to_string());
            lower_priority(&mut cmd);
        }
        if d.kind == "s3" {
            cmd.env("AWS_ACCESS_KEY_ID", &d.access_key_id).env("AWS_SECRET_ACCESS_KEY", &self.secrets.s3_secret);
            if !d.region.is_empty() {
                cmd.env("AWS_DEFAULT_REGION", &d.region);
            }
        }
        cmd
    }

    /// The library's Trash and OwnNAS's caches and live database stay out of the backup.
    fn excludes(&self) -> Vec<String> {
        // Folder history is a history on this server, not a backup: its snapshots stay out.
        let mut out: Vec<String> = ["thumbs", "text-cache", "terminal-uploads", "models", CACHE_DIR, SECRETS_FILE, &format!("{SECRETS_FILE}.tmp"), crate::folder_history::STORE_DIR, crate::folder_history::CACHE_DIR, crate::folder_history::PASSWORD_FILE]
            .iter()
            .map(|name| self.data.join(name).display().to_string())
            .collect();
        // The database is backed up from a copy; the index database, which OwnNAS builds again
        // by reading the library, not at all.
        let index = crate::db::INDEX_FILE;
        for name in self.db_path.file_name().and_then(|n| n.to_str()).into_iter().chain([index]) {
            for suffix in ["", "-wal", "-shm", "-journal"] {
                out.push(self.data.join(format!("{name}{suffix}")).display().to_string());
            }
        }
        if self.config.skip_trash {
            out.push(self.root.join(crate::files::TRASH_DIR).display().to_string());
        }
        out.extend(self.config.excludes.iter().map(|p| p.trim().to_string()).filter(|p| !p.is_empty()));
        out
    }
}

/// How errors about OwnNAS's own data folder being full begin.
const DATA_FULL: &str = "OwnNAS's data folder is almost full";

/// The space on the disk that holds `path` (or would hold it, when it does not exist yet):
/// its size and what is free.
pub fn free_space(path: &Path) -> Option<(u64, u64)> {
    let existing = path.ancestors().find(|a| a.exists())?;
    let stats = fs4::statvfs(existing).ok()?;
    Some((stats.total_space(), stats.available_space()))
}

fn size_text(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["bytes", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1000.0 && unit < UNITS.len() - 1 {
        value /= 1000.0;
        unit += 1;
    }
    if unit == 0 { format!("{bytes} bytes") } else { format!("{value:.1} {}", UNITS[unit]) }
}

fn full_text(available: Option<u64>) -> String {
    let left = available.map(|a| format!(" ({} left)", size_text(a))).unwrap_or_default();
    format!(
        "{FULL}{left}. Make room there, keep fewer snapshots (then choose Free up space), or leave large folders out of the backup, then back up again. \
         Your earlier snapshots are unharmed."
    )
}

/// Whether restic stopped because a disk or a quota was full.
fn ran_out_of_space(finished: &Finished) -> bool {
    let text = format!("{}\n{}", finished.stderr, finished.stdout).to_ascii_lowercase();
    ["no space left on device", "disk quota exceeded", "not enough space on the disk", "insufficient storage", "quotaexceeded", "storage quota", "file too large"]
        .iter()
        .any(|marker| text.contains(marker))
}

impl Context {
    /// The message for a restic command that ran out of room: at the destination, or in
    /// OwnNAS's data folder (restic's cache is there).
    fn full_error(&self, finished: &Finished) -> Option<String> {
        if !ran_out_of_space(finished) {
            return None;
        }
        let data = self.data.display().to_string();
        let ours = finished.stderr.lines().any(|line| line.contains(&data) && line.to_ascii_lowercase().contains("space"));
        if ours {
            let left = free_space(&self.data).map(|(_, a)| format!(" ({} left)", size_text(a))).unwrap_or_default();
            return Some(format!("{DATA_FULL}{left}: restic keeps its cache there ({}). Make room on that disk, then back up again.", self.data.join(CACHE_DIR).display()));
        }
        // Not what is left: once what this run copied is removed, that is more than now.
        Some(full_text(None))
    }
}

/// Holds OwnNAS's heavy indexers while a backup runs, until dropped.
struct HoldIndexing(bool);

impl HoldIndexing {
    fn new(hold: bool) -> Self {
        if hold {
            crate::db_watch::hold_for_backup(true);
        }
        Self(hold)
    }
}

impl Drop for HoldIndexing {
    fn drop(&mut self) {
        if self.0 {
            crate::db_watch::hold_for_backup(false);
        }
    }
}

/// Runs restic below everything else: the processor and the disk go to people using OwnNAS
/// first, and the backup gets what is left.
#[cfg(unix)]
pub(crate) fn lower_priority(cmd: &mut Command) {
    use std::os::unix::process::CommandExt;
    #[cfg(target_os = "macos")]
    unsafe extern "C" {
        fn setiopolicy_np(iotype: libc::c_int, scope: libc::c_int, policy: libc::c_int) -> libc::c_int;
    }
    // SAFETY: only system calls run between fork and exec, and their failures are ignored.
    unsafe {
        cmd.pre_exec(|| {
            libc::setpriority(libc::PRIO_PROCESS, 0, 15);
            // The idle class: the disk serves restic when nothing else is waiting.
            #[cfg(target_os = "linux")]
            libc::syscall(libc::SYS_ioprio_set, 1, 0, 3 << 13);
            // IOPOL_TYPE_DISK, IOPOL_SCOPE_PROCESS, IOPOL_UTILITY; kept across exec.
            #[cfg(target_os = "macos")]
            setiopolicy_np(0, 0, 4);
            Ok(())
        });
    }
}

#[cfg(windows)]
pub(crate) fn lower_priority(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;
    cmd.creation_flags(BELOW_NORMAL_PRIORITY_CLASS);
}

#[cfg(not(any(unix, windows)))]
pub(crate) fn lower_priority(_: &mut Command) {}

/// `restic forget` with the keep rules, and `--prune` last.
fn keep_rules(c: &Config) -> Vec<String> {
    [
        "forget".to_string(), "--tag".into(), TAG.into(), "--host".into(), HOST.into(),
        "--keep-last".into(), "1".into(),
        "--keep-daily".into(), c.keep_daily.to_string(),
        "--keep-weekly".into(), c.keep_weekly.to_string(),
        "--keep-monthly".into(), c.keep_monthly.to_string(),
        "--prune".into(),
    ]
    .into()
}

/// Interrupts restic as Ctrl+C would (killing it where that is not possible).
fn interrupt(child: &Mutex<Child>) {
    let mut child = child.lock().unwrap_or_else(|e| e.into_inner());
    #[cfg(unix)]
    if let Ok(pid) = libc::pid_t::try_from(child.id()) {
        // SAFETY: a signal to the child, which has not been waited for, so its id is still its own.
        if unsafe { libc::kill(pid, libc::SIGINT) } == 0 {
            return;
        }
    }
    let _ = child.kill();
}

/// What a finished restic command printed, and how it ended.
struct Finished {
    code: i32,
    stdout: String,
    stderr: String,
}

/// The last useful line restic wrote to stderr, as a message for the page.
fn error_text(finished: &Finished) -> String {
    match finished.code {
        EXIT_WRONG_PASSWORD => return "The backup password does not open the backup at this destination. Enter the password it was made with.".into(),
        EXIT_LOCKED => return "Another program is using the backup right now (restic says it is locked). Try again later.".into(),
        EXIT_NO_REPOSITORY => return "There is no backup at this destination yet.".into(),
        _ => {}
    }
    // "Stat(<config/>) returned error, retrying after 928ms: Stat: The request signature…"
    if let Some(reason) = finished.stderr.lines().find_map(|l| l.split_once("retrying after ").and_then(|(_, rest)| rest.split_once(": ")).map(|(_, reason)| reason.trim())) {
        let reason = reason.trim_start_matches("Stat: ").trim_start_matches("Load: ");
        return explain(reason);
    }
    let line = finished
        .stderr
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('{'))
        .filter(|l| !l.starts_with("Load(") && !l.starts_with("Save("))
        .find(|l| l.starts_with("Fatal:") || l.contains("rror"))
        .or_else(|| finished.stderr.lines().map(str::trim).rfind(|l| !l.is_empty()))
        .unwrap_or("restic failed")
        .trim_start_matches("Fatal: ")
        .to_string();
    explain(&line)
}

/// Adds what to do about the errors people run into most.
fn explain(line: &str) -> String {
    let lower = line.to_ascii_lowercase();
    if lower.contains("no space left on device") || lower.contains("disk quota exceeded") {
        return full_text(None);
    }
    if lower.contains("permission denied (publickey") || lower.contains("host key verification failed") {
        return format!("The other machine did not accept this computer's SSH key. Add the key shown on this page to its ~/.ssh/authorized_keys. ({line})");
    }
    if lower.contains("unable to start the sftp session") {
        return format!("Could not sign in to the other computer over SSH. Check its name, port, and user, and that it accepts this computer's SSH key. ({line})");
    }
    if lower.contains("connection refused") || lower.contains("no such host") || lower.contains("could not resolve") || lower.contains("i/o timeout") {
        return format!("Could not reach the destination. ({line})");
    }
    if lower.contains("access denied") || lower.contains("signature") || lower.contains("access key") || lower.contains("invalidaccesskeyid") {
        return format!("The bucket refused the access key. ({line})");
    }
    line.chars().take(400).collect()
}

impl NasBackup {
    pub fn progress(&self) -> Option<Progress> {
        self.progress.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn busy(&self) -> bool {
        self.progress().is_some()
    }

    fn set_progress(&self, update: impl FnOnce(&mut Progress)) {
        if let Some(progress) = self.progress.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            update(progress);
        }
    }

    /// Claims the worker for one action, or says what it is busy with.
    fn begin(&self, ctx: &Context, action: &str, phase: &str) -> Result<(), String> {
        let mut slot = self.progress.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(running) = slot.as_ref() {
            return Err(format!("A {} is already running", running.action));
        }
        self.stop.store(false, Ordering::SeqCst);
        *slot = Some(Progress { action: action.into(), destination: ctx.config.id.clone(), phase: phase.into(), started: crate::db::now_secs(), ..Progress::default() });
        Ok(())
    }

    fn end(&self) {
        *self.progress.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    /// Stops what is running.
    /// restic is interrupted as with Ctrl+C, so it removes its lock on the backup; if it has
    /// not ended a while later, it is killed.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
        let Some(child) = self.child.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return };
        let pid = child.lock().unwrap_or_else(|e| e.into_inner()).id();
        #[cfg(unix)]
        let interrupted = Command::new("kill").args(["-INT", &pid.to_string()]).status().is_ok_and(|s| s.success());
        #[cfg(not(unix))]
        let interrupted = { let _ = pid; false };
        if !interrupted {
            let _ = child.lock().unwrap_or_else(|e| e.into_inner()).kill();
            return;
        }
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(15));
            let mut child = child.lock().unwrap_or_else(|e| e.into_inner());
            if matches!(child.try_wait(), Ok(None)) {
                let _ = child.kill();
            }
        });
    }

    fn stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    /// Runs a step of the action under way to the end (Stop ends it), handing each line of its
    /// JSON output to `line`.
    fn run(&self, cmd: Command, line: impl FnMut(&Value)) -> Result<Finished, String> {
        if self.stopped() {
            return Err("Stopped".into());
        }
        let finished = self.exec(cmd, true, false, line)?;
        if self.stopped() {
            return Err("Stopped".into());
        }
        Ok(finished)
    }

    /// Runs a command that only reads (the snapshots, a folder in one), also while a backup runs.
    /// It gives up at the first error restic would retry, so the page is not kept waiting.
    fn query(&self, cmd: Command, line: impl FnMut(&Value)) -> Result<Finished, String> {
        self.exec(cmd, false, true, line)
    }

    /// Tries the destination: like `run`, but a wrong key or address fails at once instead of
    /// being retried for minutes.
    fn probe(&self, cmd: Command) -> Result<Finished, String> {
        if self.stopped() {
            return Err("Stopped".into());
        }
        self.exec(cmd, true, true, |_| {})
    }

    fn exec(&self, mut cmd: Command, stoppable: bool, no_retries: bool, mut line: impl FnMut(&Value)) -> Result<Finished, String> {
        let mut child = cmd.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|_| "Could not start restic".to_string())?;
        let stdout = child.stdout.take();
        let stderr_pipe = child.stderr.take();
        let child = Arc::new(Mutex::new(child));
        if stoppable {
            *self.child.lock().unwrap_or_else(|e| e.into_inner()) = Some(child.clone());
        }
        let watched = child.clone();
        let stderr_thread = std::thread::spawn(move || {
            let mut text = String::new();
            let mut gave_up = false;
            if let Some(pipe) = stderr_pipe {
                for line in BufReader::new(pipe).lines().map_while(Result::ok) {
                    if no_retries && !gave_up && line.contains("retrying after") {
                        gave_up = true;
                        let _ = watched.lock().unwrap_or_else(|e| e.into_inner()).kill();
                    }
                    // restic would retry writing to a full disk for many minutes: it is
                    // interrupted at once instead (as with Ctrl+C, so it removes its lock).
                    if !gave_up && line.to_ascii_lowercase().contains("no space left on device") {
                        gave_up = true;
                        interrupt(&watched);
                    }
                    if text.len() < 1 << 20 {
                        text.push_str(&line);
                        text.push('\n');
                    }
                }
            }
            (text, gave_up)
        });
        let mut out = String::new();
        if let Some(stdout) = stdout {
            for text in BufReader::new(stdout).lines().map_while(Result::ok) {
                match serde_json::from_str::<Value>(&text) {
                    Ok(value) => line(&value),
                    Err(_) => {
                        if out.len() < 1 << 20 {
                            out.push_str(&text);
                            out.push('\n');
                        }
                    }
                }
            }
        }
        if stoppable {
            self.child.lock().unwrap_or_else(|e| e.into_inner()).take();
        }
        let status = child.lock().unwrap_or_else(|e| e.into_inner()).wait();
        let (stderr, gave_up) = stderr_thread.join().unwrap_or_default();
        let code = match status {
            _ if gave_up => EXIT_GAVE_UP,
            Ok(status) => status.code().unwrap_or(-1),
            Err(_) => -1,
        };
        Ok(Finished { code, stdout: out, stderr })
    }

    /// Opens the backup at the destination, making a new one when there is none yet.
    /// Returns whether it was made now.
    pub fn connect(&self, ctx: &Context) -> Result<bool, String> {
        let finished = self.probe(ctx.command(&["cat", "config", "--no-lock"]))?;
        match finished.code {
            0 => Ok(false),
            EXIT_NO_REPOSITORY => {
                let made = self.probe(ctx.command(&["init"]))?;
                if made.code == 0 { Ok(true) } else { Err(error_text(&made)) }
            }
            _ => Err(error_text(&finished)),
        }
    }

    /// Tries the destination now, for the Save button. Not while something else runs.
    pub fn test(&self, ctx: &Context) -> Result<bool, String> {
        self.begin(ctx, "connect", "Connecting to the destination")?;
        let result = self.connect(ctx);
        self.end();
        result
    }

    /// One backup: a copy of the database, the snapshot, the keep rules, and now and then a
    /// check that the backup reads back.
    pub fn backup(&self, ctx: &Context, conn: &rusqlite::Connection) -> Result<Summary, String> {
        self.begin(ctx, "backup", "Getting ready")?;
        let _held = HoldIndexing::new(ctx.config.gentle);
        let mut state = load_state(conn, &ctx.config.id);
        state.last_started = crate::db::now_secs();
        save_state(conn, &ctx.config.id, &state);
        let result = self.backup_steps(ctx, conn);
        let mut state = load_state(conn, &ctx.config.id);
        state.last_finished = crate::db::now_secs();
        match &result {
            Ok(summary) => {
                state.last_result = if summary.unreadable > 0 { "warning" } else { "ok" }.into();
                state.last_error = (summary.unreadable > 0).then(|| format!("{} files could not be read and are not in this backup", summary.unreadable));
                state.last_summary = Some(summary.clone());
                state.last_success = state.last_finished;
                state.failures_in_row = 0;
                state.full = false;
            }
            Err(err) if self.stopped() || err == "Stopped" => {
                state.last_result = "stopped".into();
                state.last_error = None;
            }
            Err(err) => {
                state.last_result = "failed".into();
                state.last_error = Some(err.clone());
                state.failures_in_row += 1;
                state.full = err.starts_with(FULL) || err.starts_with(DATA_FULL);
            }
        }
        save_state(conn, &ctx.config.id, &state);
        // What the run copied before the destination filled up is of no use (restic had not
        // written down what is in it yet): it goes, so the destination has its room back.
        if matches!(&result, Err(err) if err.starts_with(FULL)) && !self.stopped() {
            let tidied = self.tidy_steps(ctx, conn);
            let mut state = load_state(conn, &ctx.config.id);
            state.last_tidied = crate::db::now_secs();
            state.tidy_error = tidied.err();
            if state.tidy_error.is_none() {
                state.last_error = state.last_error.map(|e| format!("{e} What this run copied was removed again."));
            }
            save_state(conn, &ctx.config.id, &state);
        }
        if result.is_ok() && !self.stopped() && state.last_finished - state.last_verified > VERIFY_EVERY {
            let _ = self.verify_steps(ctx, conn, "2%");
        }
        self.end();
        result
    }

    fn backup_steps(&self, ctx: &Context, conn: &rusqlite::Connection) -> Result<Summary, String> {
        let d = &ctx.config.destination;
        if d.kind == "local" {
            let folder = Path::new(&d.path);
            // A drive that is not plugged in leaves an empty folder where it mounts, on the
            // system's own disk: a new backup there would fill that disk.
            if !folder.exists() && load_state(conn, &ctx.config.id).last_success > 0 {
                return Err(format!("The backup folder {} is not there. Is the backup drive connected?", folder.display()));
            }
            if let Some((_, available)) = free_space(folder) {
                if available < MIN_FREE_DESTINATION {
                    return Err(full_text(Some(available)));
                }
            }
        }
        if let Some((_, available)) = free_space(&ctx.data) {
            if available < MIN_FREE {
                return Err(format!("{DATA_FULL} ({} left): the backup needs room there for a copy of the database and its cache.", size_text(available)));
            }
        }
        // A consistent copy of the database, taken while OwnNAS keeps running.
        let staging = ctx.data.join(STAGING_DIR);
        std::fs::create_dir_all(&staging).map_err(|_| "Could not prepare the database copy".to_string())?;
        let copy = staging.join("ownnas.db");
        let _ = std::fs::remove_file(&copy);
        self.set_progress(|p| p.phase = "Copying OwnNAS's database".into());
        conn.execute("VACUUM INTO ?1", [copy.display().to_string()]).map_err(|err| format!("Could not copy the database: {err}"))?;

        self.set_progress(|p| p.phase = "Connecting to the destination".into());
        self.connect(ctx)?;
        // Locks left by a restic that did not end cleanly (only those whose program is gone).
        let _ = self.run(ctx.command(&["unlock"]), |_| {})?;

        self.set_progress(|p| p.phase = "Backing up".into());
        let root = ctx.root.display().to_string();
        let data = ctx.data.display().to_string();
        let mut args: Vec<String> = ["backup", "--json", "--tag", TAG, "--host", HOST].iter().map(|s| s.to_string()).collect();
        if ctx.config.gentle {
            // One file at a time (restic reads two): a hard disk is not kept seeking between them.
            args.extend(["--read-concurrency".into(), "1".into()]);
        }
        for pattern in ctx.excludes() {
            args.push("--exclude".into());
            args.push(pattern);
        }
        args.push(root);
        args.push(data);
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        let mut summary = Summary::default();
        let mut unreadable = 0u64;
        let finished = self.run(ctx.command(&refs), |value| match value["message_type"].as_str() {
            Some("status") => self.set_progress(|p| apply_status(p, value)),
            Some("error") => unreadable += 1,
            Some("summary") => summary = parse_summary(value),
            _ => {}
        })?;
        if finished.code != 0 && finished.code != EXIT_PARTIAL {
            return Err(ctx.full_error(&finished).unwrap_or_else(|| error_text(&finished)));
        }
        summary.unreadable = unreadable;
        let _ = std::fs::remove_file(&copy);

        self.set_progress(|p| {
            p.phase = "Removing old snapshots".into();
            p.current = None;
        });
        let keep = keep_rules(&ctx.config);
        let refs: Vec<&str> = keep.iter().map(String::as_str).collect();
        let forgot = self.run(ctx.command(&refs), |_| {})?;
        if forgot.code != 0 {
            // The snapshot is safe; only the tidying failed.
            return Err(format!("The backup worked, but removing old snapshots failed: {}", ctx.full_error(&forgot).unwrap_or_else(|| error_text(&forgot))));
        }

        self.measure(ctx, conn)?;
        self.snapshots.lock().unwrap_or_else(|e| e.into_inner()).remove(&ctx.config.id);
        Ok(summary)
    }

    fn tidy_steps(&self, ctx: &Context, conn: &rusqlite::Connection) -> Result<(), String> {
        self.connect(ctx)?;
        let _ = self.run(ctx.command(&["unlock"]), |_| {})?;
        self.set_progress(|p| {
            p.phase = "Removing snapshots past the keep rules".into();
            p.current = None;
        });
        let keep = keep_rules(&ctx.config);
        let refs: Vec<&str> = keep[..keep.len() - 1].iter().map(String::as_str).collect();
        let forgot = self.run(ctx.command(&refs), |_| {})?;
        if forgot.code != 0 {
            return Err(ctx.full_error(&forgot).unwrap_or_else(|| error_text(&forgot)));
        }
        // Its own step, as `forget --prune` does not prune when no snapshot went. Only files
        // nothing uses are deleted, none rewritten: that would need room the destination lacks.
        self.set_progress(|p| p.phase = "Deleting what nothing uses".into());
        let pruned = self.run(ctx.command(&["prune", "--max-unused", "unlimited"]), |_| {})?;
        if pruned.code != 0 {
            return Err(ctx.full_error(&pruned).unwrap_or_else(|| error_text(&pruned)));
        }
        self.measure(ctx, conn)
    }

    /// Writes down what the backup takes at the destination.
    fn measure(&self, ctx: &Context, conn: &rusqlite::Connection) -> Result<(), String> {
        self.set_progress(|p| p.phase = "Measuring the backup".into());
        let mut stored = None;
        let stats = self.run(ctx.command(&["stats", "--json", "--mode", "raw-data", "--no-lock"]), |value| {
            if let Some(size) = value["total_size"].as_u64() {
                stored = Some(size);
            }
        })?;
        if stats.code == 0 && stored.is_some() {
            let mut state = load_state(conn, &ctx.config.id);
            state.stored_bytes = stored;
            save_state(conn, &ctx.config.id, &state);
        }
        Ok(())
    }

    /// Frees room at a full destination: snapshots past the keep rules go, and so does what
    /// backups that did not finish copied. Nothing is rewritten, which would need room itself.
    pub fn tidy(&self, ctx: &Context, conn: &rusqlite::Connection) -> Result<(), String> {
        self.begin(ctx, "tidy", "Freeing space")?;
        let _held = HoldIndexing::new(ctx.config.gentle);
        let result = self.tidy_steps(ctx, conn);
        let mut state = load_state(conn, &ctx.config.id);
        state.last_tidied = crate::db::now_secs();
        state.tidy_error = result.as_ref().err().cloned();
        save_state(conn, &ctx.config.id, &state);
        self.snapshots.lock().unwrap_or_else(|e| e.into_inner()).remove(&ctx.config.id);
        self.end();
        result
    }

    /// Reads back a share of the backup (such as "5%") to check it is all there and intact.
    pub fn verify(&self, ctx: &Context, conn: &rusqlite::Connection, subset: &str) -> Result<(), String> {
        self.begin(ctx, "verify", "Checking the backup")?;
        let _held = HoldIndexing::new(ctx.config.gentle);
        let result = self.verify_steps(ctx, conn, subset);
        self.end();
        result
    }

    fn verify_steps(&self, ctx: &Context, conn: &rusqlite::Connection, subset: &str) -> Result<(), String> {
        // After a backup this is still part of it, as far as the page is concerned.
        self.set_progress(|p| {
            p.phase = format!("Checking the backup (reading {subset} of it back)");
            p.percent = 0.0;
            p.current = None;
        });
        let finished = self.run(ctx.command(&["check", "--read-data-subset", subset]), |_| {});
        let mut state = load_state(conn, &ctx.config.id);
        match &finished {
            Err(_) => return Err("Stopped".into()),
            Ok(done) if done.code == 0 => {
                state.last_verified = crate::db::now_secs();
                state.verify_result = "ok".into();
                state.verify_error = None;
            }
            Ok(done) => {
                state.last_verified = crate::db::now_secs();
                state.verify_result = "failed".into();
                let text = if done.code == 1 && (done.stdout.contains("error") || done.stderr.contains("error")) {
                    let all = format!("{}\n{}", done.stdout, done.stderr);
                    all.lines().map(str::trim).find(|l| l.to_ascii_lowercase().contains("error")).unwrap_or("The check found problems").to_string()
                } else {
                    error_text(done)
                };
                state.verify_error = Some(text);
            }
        }
        let ok = state.verify_result == "ok";
        let error = state.verify_error.clone();
        save_state(conn, &ctx.config.id, &state);
        if ok { Ok(()) } else { Err(error.unwrap_or_default()) }
    }

    /// The snapshots at the destination, newest first.
    pub fn snapshots(&self, ctx: &Context, fresh: bool) -> Result<Vec<Snapshot>, String> {
        if !fresh {
            if let Some(list) = self.snapshots.lock().unwrap_or_else(|e| e.into_inner()).get(&ctx.config.id).cloned() {
                return Ok(list);
            }
        }
        let mut list: Vec<Snapshot> = Vec::new();
        let finished = self.query(ctx.command(&["snapshots", "--json", "--no-lock", "--tag", TAG]), |value| {
            if let Some(items) = value.as_array() {
                list = items.iter().map(|item| parse_snapshot(item, &ctx.data)).collect();
            }
        })?;
        if finished.code != 0 {
            return Err(error_text(&finished));
        }
        list.sort_by(|a, b| b.time.cmp(&a.time));
        self.snapshots.lock().unwrap_or_else(|e| e.into_inner()).insert(ctx.config.id.clone(), list.clone());
        Ok(list)
    }

    /// The folders and files directly inside a folder of a snapshot's library.
    pub fn browse(&self, ctx: &Context, snapshot: &str, library: &str, rel: &str) -> Result<Vec<Entry>, String> {
        check_id(snapshot)?;
        let dir = snapshot_path(library, rel)?;
        let mut entries = Vec::new();
        let finished = self.query(ctx.command(&["ls", "--json", "--no-lock", snapshot, &dir]), |value| {
            if value["struct_type"].as_str() == Some("node") && value["path"].as_str().map(|p| p.trim_end_matches('/')) != Some(dir.trim_end_matches('/')) {
                entries.push(Entry {
                    name: value["name"].as_str().unwrap_or_default().to_string(),
                    dir: value["type"].as_str() == Some("dir"),
                    size: value["size"].as_u64().unwrap_or(0),
                    mtime: value["mtime"].as_str().unwrap_or_default().to_string(),
                });
            }
        })?;
        if finished.code != 0 {
            return Err(error_text(&finished));
        }
        entries.retain(|e| !(rel.is_empty() && e.name == crate::files::TRASH_DIR));
        entries.sort_by(|a, b| b.dir.cmp(&a.dir).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
        Ok(entries)
    }

    /// Restores a folder (or the whole library) of a snapshot into `target`, a new folder.
    #[allow(clippy::too_many_arguments)]
    pub fn restore(&self, ctx: &Context, conn: &rusqlite::Connection, snapshot: &str, library: &str, rel: &str, target: &Path, shown_as: &str) -> Result<(), String> {
        check_id(snapshot)?;
        let from = snapshot_path(library, rel)?;
        self.begin(ctx, "restore", "Restoring")?;
        let spec = format!("{snapshot}:{from}");
        let target_text = target.display().to_string();
        let result = self
            .run(ctx.command(&["restore", &spec, "--target", &target_text, "--json"]), |value| {
                if value["message_type"].as_str() == Some("status") {
                    self.set_progress(|p| apply_status(p, value));
                }
            })
            .and_then(|finished| if finished.code == 0 { Ok(()) } else { Err(error_text(&finished)) });
        let mut state = load_state(conn, &ctx.config.id);
        state.last_restore = Some(Restored { snapshot: snapshot.chars().take(8).collect(), to: shown_as.into(), finished: crate::db::now_secs(), error: result.as_ref().err().cloned() });
        save_state(conn, &ctx.config.id, &state);
        self.end();
        result
    }

    /// Starts the scheduler: once a minute it looks whether a backup is due.
    pub fn start_scheduler(self: &Arc<Self>, root: PathBuf, data: PathBuf, db_path: PathBuf) {
        if self.started.swap(true, Ordering::SeqCst) {
            return;
        }
        let worker = self.clone();
        std::thread::Builder::new()
            .name("ownnas-backup".into())
            .spawn(move || {
                let Ok(conn) = crate::db::open(&db_path) else { return };
                // A backup that was running when OwnNAS stopped did not finish.
                for config in load_all(&conn) {
                    let mut state = load_state(&conn, &config.id);
                    if state.last_started > state.last_finished {
                        state.last_finished = state.last_started;
                        state.last_result = "failed".into();
                        state.last_error = Some("OwnNAS stopped during the backup".into());
                        state.failures_in_row += 1;
                        save_state(&conn, &config.id, &state);
                    }
                }
                loop {
                    std::thread::sleep(Duration::from_secs(60));
                    if worker.busy() {
                        continue;
                    }
                    // One backup at a time: the first due now, the next one a minute after it ends.
                    let now = crate::db::now_secs();
                    let Some(config) = load_all(&conn).into_iter().find(|config| due(config, &load_state(&conn, &config.id), now)) else { continue };
                    let Some(restic) = find_restic() else {
                        let mut state = load_state(&conn, &config.id);
                        state.last_started = crate::db::now_secs();
                        state.last_finished = state.last_started;
                        state.last_result = "failed".into();
                        state.last_error = Some("restic is not installed".into());
                        state.failures_in_row += 1;
                        save_state(&conn, &config.id, &state);
                        continue;
                    };
                    let secrets = load_secrets(&data).keys(&config.id);
                    let ctx = Context { restic, root: root.clone(), data: data.clone(), db_path: db_path.clone(), config, secrets };
                    let _ = worker.backup(&ctx, &conn);
                }
            })
            .ok();
    }
}

fn apply_status(p: &mut Progress, value: &Value) {
    p.percent = value["percent_done"].as_f64().unwrap_or(p.percent);
    p.total_files = value["total_files"].as_u64().unwrap_or(p.total_files);
    p.files_done = value["files_done"].as_u64().or_else(|| value["files_restored"].as_u64()).unwrap_or(p.files_done);
    p.total_bytes = value["total_bytes"].as_u64().unwrap_or(p.total_bytes);
    p.bytes_done = value["bytes_done"].as_u64().or_else(|| value["bytes_restored"].as_u64()).unwrap_or(p.bytes_done);
    p.seconds_remaining = value["seconds_remaining"].as_u64();
    p.current = value["current_files"].as_array().and_then(|files| files.first()).and_then(Value::as_str).map(str::to_string);
}

fn parse_summary(value: &Value) -> Summary {
    let n = |key: &str| value[key].as_u64().unwrap_or(0);
    Summary {
        snapshot: value["snapshot_id"].as_str().unwrap_or_default().to_string(),
        files_new: n("files_new"),
        files_changed: n("files_changed"),
        files_unmodified: n("files_unmodified"),
        // What was sent, after compression.
        data_added: value["data_added_packed"].as_u64().unwrap_or_else(|| n("data_added")),
        total_files: n("total_files_processed"),
        total_bytes: n("total_bytes_processed"),
        seconds: value["total_duration"].as_f64().unwrap_or(0.0),
        unreadable: 0,
    }
}

fn parse_snapshot(item: &Value, data: &Path) -> Snapshot {
    let paths: Vec<String> = item["paths"].as_array().map(|a| a.iter().filter_map(|p| p.as_str().map(str::to_string)).collect()).unwrap_or_default();
    // The library is the path that is not OwnNAS's data folder.
    let data_name = data.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let data_text = data.display().to_string();
    let library = paths
        .iter()
        .find(|p| **p != data_text && !p.trim_end_matches(['/', '\\']).ends_with(&data_name))
        .or(paths.first())
        .cloned();
    let summary = &item["summary"];
    Snapshot {
        id: item["id"].as_str().unwrap_or_default().to_string(),
        short_id: item["short_id"].as_str().unwrap_or_default().to_string(),
        time: item["time"].as_str().unwrap_or_default().to_string(),
        paths,
        library,
        total_files: summary["total_files_processed"].as_u64(),
        total_bytes: summary["total_bytes_processed"].as_u64(),
        data_added: summary["data_added_packed"].as_u64().or_else(|| summary["data_added"].as_u64()),
    }
}

fn check_id(id: &str) -> Result<(), String> {
    if id.len() >= 8 && id.len() <= 64 && id.chars().all(|c| c.is_ascii_hexdigit()) {
        Ok(())
    } else {
        Err("Unknown snapshot".into())
    }
}

/// A folder of the snapshot's library, in restic's form ("/" separators; "C:\x" is "/C/x").
fn snapshot_path(library: &str, rel: &str) -> Result<String, String> {
    if rel.split(['/', '\\']).any(|part| part == ".." || part == ".") {
        return Err("Invalid folder".into());
    }
    let mut base = library.replace('\\', "/");
    if base.len() >= 2 && base.as_bytes()[1] == b':' {
        base = format!("/{}{}", &base[..1], &base[2..]);
    }
    let base = base.trim_end_matches('/').to_string();
    let rel = rel.trim_matches(['/', '\\']).replace('\\', "/");
    Ok(if rel.is_empty() { if base.is_empty() { "/".into() } else { base } } else { format!("{base}/{rel}") })
}

/// This computer's SSH public key, to add to the other machine for SFTP backups.
pub fn ssh_public_key() -> Option<String> {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))?;
    let dir = PathBuf::from(home).join(".ssh");
    ["id_ed25519.pub", "id_ecdsa.pub", "id_rsa.pub"].iter().find_map(|name| std::fs::read_to_string(dir.join(name)).ok()).map(|key| key.trim().to_string())
}

/// Makes an SSH key for this computer's account when it has none.
pub fn create_ssh_key() -> Result<String, String> {
    if let Some(key) = ssh_public_key() {
        return Ok(key);
    }
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).ok_or("No home folder")?;
    let dir = PathBuf::from(home).join(".ssh");
    std::fs::create_dir_all(&dir).map_err(|_| "Could not create ~/.ssh".to_string())?;
    let status = Command::new("ssh-keygen")
        .args(["-t", "ed25519", "-N", "", "-C", "ownnas-backup", "-f"])
        .arg(dir.join("id_ed25519"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|_| "ssh-keygen is not installed".to_string())?;
    if !status.success() {
        return Err("ssh-keygen could not make a key".into());
    }
    ssh_public_key().ok_or_else(|| "ssh-keygen could not make a key".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(frequency: &str, minute: u32, weekday: u8) -> Config {
        Config { enabled: true, frequency: frequency.into(), minute, weekday, ..Config::default() }
    }

    fn last_in<Tz: chrono::TimeZone>(config: &Config, now: i64, tz: &Tz) -> Option<i64> {
        slots_in(config, now, tz).filter(|&slot| slot <= now).last()
    }

    fn next_in<Tz: chrono::TimeZone>(config: &Config, now: i64, tz: &Tz) -> Option<i64> {
        slots_in(config, now, tz).find(|&slot| slot > now)
    }

    #[test]
    fn repositories_in_restic_terms() {
        let s3 = Destination { kind: "s3".into(), endpoint: "https://s3.example.com".into(), bucket: "nas".into(), prefix: "home".into(), ..Default::default() };
        assert_eq!(repository(&s3), "s3:https://s3.example.com/nas/home");
        let sftp = Destination { kind: "sftp".into(), user: "me".into(), host: "box".into(), port: 2222, path: "/srv/backup".into(), ..Default::default() };
        assert_eq!(repository(&sftp), "sftp://me@box:2222//srv/backup");
        let relative = Destination { path: "backup".into(), ..sftp };
        assert_eq!(repository(&relative), "sftp://me@box:2222/backup");
        let remote = Destination { kind: "rclone".into(), remote: "onedrive".into(), path: "/Backups//OwnNAS/".into(), ..Default::default() };
        let checked = validate(&remote, Path::new("/library"), Path::new("/data")).unwrap();
        assert_eq!((repository(&checked), describe(&checked)), ("rclone:onedrive:Backups/OwnNAS".to_string(), "onedrive:Backups/OwnNAS".to_string()));
        assert!(validate(&Destination { remote: "a:b".into(), ..remote.clone() }, Path::new("/library"), Path::new("/data")).is_err());
        assert!(validate(&Destination { path: "".into(), ..remote }, Path::new("/library"), Path::new("/data")).is_err());
    }

    #[test]
    fn daily_and_weekly_slots() {
        // 2026-10-24 (a Saturday) 10:00 UTC.
        let now = 1_792_836_000;
        let utc = chrono::Utc;
        let daily = config("daily", 2 * 60, 0);
        assert_eq!(last_in(&daily, now, &utc), Some(1_792_807_200)); // 02:00 the same day
        assert_eq!(next_in(&daily, now, &utc), Some(1_792_807_200 + 86400));
        let late = config("daily", 23 * 60, 0);
        assert_eq!(last_in(&late, now, &utc), Some(1_792_796_400)); // 23:00 the day before
        let sunday = config("weekly", 2 * 60, 0);
        assert_eq!(last_in(&sunday, now, &utc), Some(1_792_807_200 - 6 * 86400)); // Sunday the 18th
        assert_eq!(next_in(&sunday, now, &utc), Some(1_792_807_200 + 86400)); // Sunday the 25th
        assert_eq!(last_in(&config("manual", 0, 0), now, &utc), None);
        // On a clock two hours ahead of UTC, 02:00 is midnight UTC.
        let cest = chrono::FixedOffset::east_opt(2 * 3600).unwrap();
        assert_eq!(last_in(&daily, now, &cest), Some(1_792_807_200 - 2 * 3600));
    }

    #[test]
    fn when_a_backup_is_due() {
        let now = 1_792_836_000;
        let mut c = config("daily", 2 * 60, 0);
        c.saved_at = now - 30 * 86400;
        let mut s = State::default();
        assert!(due_in(&c, &s, now, &chrono::Utc), "the 02:00 backup was missed");
        s.last_started = now - 3600;
        assert!(!due_in(&c, &s, now, &chrono::Utc), "it ran after 02:00");
        // Saved after today's slot: wait for tomorrow's.
        c.saved_at = now - 60;
        assert!(!due_in(&c, &State::default(), now, &chrono::Utc));
        // A failure is retried an hour later, a few times.
        c.saved_at = now - 30 * 86400;
        s = State { last_started: now - 4000, last_finished: now - 3700, last_result: "failed".into(), failures_in_row: 1, ..State::default() };
        assert!(due_in(&c, &s, now, &chrono::Utc));
        s.failures_in_row = RETRIES + 1;
        assert!(!due_in(&c, &s, now, &chrono::Utc));
        // A full destination is not: it waits for the next slot.
        s.failures_in_row = 1;
        s.full = true;
        assert!(!due_in(&c, &s, now, &chrono::Utc));
        c.enabled = false;
        assert!(!due_in(&c, &State::default(), now, &chrono::Utc));
    }

    #[test]
    fn alerts_when_failed_or_late() {
        let now = 1_792_836_000;
        let mut c = config("daily", 120, 0);
        c.saved_at = now - 10 * 86400;
        let ok = State { last_success: now - 86400, last_result: "ok".into(), ..State::default() };
        assert!(alert(&c, &ok, now).is_none());
        let late = State { last_success: now - 3 * 86400, last_result: "ok".into(), ..State::default() };
        assert_eq!(alert(&c, &late, now).unwrap()["problem"], "late");
        let failed = State { last_result: "failed".into(), last_error: Some("x".into()), ..State::default() };
        assert_eq!(alert(&c, &failed, now).unwrap()["problem"], "failed");
    }

    #[test]
    fn running_out_of_space() {
        let finished = |stderr: &str| Finished { code: 1, stdout: String::new(), stderr: stderr.into() };
        let ctx = Context {
            restic: "restic".into(),
            root: "/library".into(),
            data: "/var/ownnas".into(),
            db_path: "/var/ownnas/ownnas.db".into(),
            config: Config { destination: Destination { kind: "sftp".into(), ..Destination::default() }, ..Config::default() },
            secrets: Keys::default(),
        };
        let full = finished("Save(<data/1f2e>) returned error, retrying after 552ms: write /mnt/backup/data/1f/1f2e: no space left on device");
        assert!(ctx.full_error(&full).unwrap().starts_with(FULL));
        let cache = finished("Fatal: unable to save to cache: write /var/ownnas/backup-cache/abc/data/12: no space left on device");
        assert!(ctx.full_error(&cache).unwrap().starts_with(DATA_FULL), "restic's cache is in OwnNAS's data folder");
        assert!(ctx.full_error(&finished("Fatal: wrong password or no key found")).is_none());
        assert!(explain("write /x: disk quota exceeded").starts_with(FULL));
        assert!(Config::default().gentle, "backups go easy on the computer unless told otherwise");
        let old: Config = serde_json::from_str(r#"{"enabled":true,"frequency":"daily"}"#).unwrap();
        assert!(old.gentle, "settings saved before the option have it on");
        assert_eq!(size_text(1_500_000_000), "1.5 GB");
    }

    #[test]
    fn versions_and_paths() {
        assert_eq!(parse_version("restic 0.19.1 compiled with go1.27.1 on darwin/arm64"), Some((0, 19, 1)));
        assert!(new_enough((0, 17, 0)) && !new_enough((0, 16, 4)));
        assert_eq!(snapshot_path("/srv/library", "").unwrap(), "/srv/library");
        assert_eq!(snapshot_path("/srv/library/", "Docs/2024").unwrap(), "/srv/library/Docs/2024");
        assert_eq!(snapshot_path("C:\\Users\\me\\Library", "Docs").unwrap(), "/C/Users/me/Library/Docs");
        assert!(snapshot_path("/srv/library", "../etc").is_err());
    }

    #[test]
    fn local_destinations_stay_outside() {
        let dir = std::env::temp_dir().join(format!("ownnas-backup-test-{}", std::process::id()));
        let root = dir.join("library");
        let data = dir.join("data");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        let local = |path: PathBuf| Destination { kind: "local".into(), path: path.display().to_string(), ..Default::default() };
        assert!(validate(&local(root.join("backup")), &root, &data).is_err());
        assert!(validate(&local(data.join("x")), &root, &data).is_err());
        assert!(validate(&local(dir.clone()), &root, &data).is_err());
        assert!(validate(&local(dir.join("backup")), &root, &data).is_ok());
        assert!(validate(&local(PathBuf::from("relative")), &root, &data).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_one_destination_there_was_becomes_the_first() {
        let dir = std::env::temp_dir().join(format!("ownnas-backup-dests-{}-{}", std::process::id(), rand::random::<u32>()));
        std::fs::create_dir_all(&dir).unwrap();
        let conn = crate::db::open(&dir.join("ownnas.db")).unwrap();
        assert!(load_all(&conn).is_empty(), "none at first");
        // As it was saved before there could be several.
        let old = r#"{"enabled":true,"destination":{"kind":"local","path":"/Volumes/USB/backup"},"frequency":"daily","minute":180}"#;
        crate::db::set_setting(&conn, SETTING_CONFIG, Some(old)).unwrap();
        crate::db::set_setting(&conn, SETTING_STATE, Some(r#"{"lastSuccess":42}"#)).unwrap();
        let all = load_all(&conn);
        assert_eq!(all.len(), 1);
        assert_eq!((all[0].id.as_str(), all[0].name.as_str()), (MAIN, "Drive"));
        assert_eq!(load_state(&conn, MAIN).last_success, 42, "its state is kept");
        // A second one, with a state of its own.
        let mut cloud = Config { id: new_id(&all), name: "Google Drive".into(), ..Config::default() };
        cloud.destination = Destination { kind: "rclone".into(), remote: "gdrive".into(), remote_type: "drive".into(), path: "OwnNAS backup".into(), ..Destination::default() };
        save_all(&conn, &[all[0].clone(), cloud.clone()]).unwrap();
        save_state(&conn, &cloud.id, &State { last_success: 7, ..State::default() });
        assert_eq!(load_all(&conn).len(), 2);
        assert_eq!(load_one(&conn, None).unwrap().id, MAIN, "the first when none is named");
        assert_eq!(load_one(&conn, Some(&cloud.id)).unwrap().name, "Google Drive");
        assert!(load_one(&conn, Some("nope")).is_none());
        assert_eq!((load_state(&conn, MAIN).last_success, load_state(&conn, &cloud.id).last_success), (42, 7));
        forget_state(&conn, &cloud.id);
        assert_eq!(load_state(&conn, &cloud.id).last_success, 0);
        assert_eq!(repository(&cloud.destination), "rclone:gdrive:OwnNAS backup");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn each_destination_has_its_own_password() {
        // The first one's keys stay where they always were, so an older OwnNAS still reads them.
        let mut secrets: Secrets = serde_json::from_str(r#"{"password":"first","s3Secret":"s3"}"#).unwrap();
        assert_eq!(secrets.keys(MAIN).password, "first");
        assert!(secrets.keys("other").password.is_empty());
        secrets.set_keys("other", Keys { password: "second".into(), s3_secret: String::new() });
        let saved: Secrets = serde_json::from_str(&serde_json::to_string(&secrets).unwrap()).unwrap();
        assert_eq!((saved.password.as_str(), saved.keys("other").password.as_str()), ("first", "second"));
        secrets.forget("other");
        assert!(secrets.others.is_empty());
        assert_eq!(secrets.keys(MAIN).s3_secret, "s3");
    }

    #[test]
    fn passwords_are_long_and_grouped() {
        let password = new_password();
        assert_eq!(password.len(), 32 + 7);
        assert_eq!(password.split('-').count(), 8);
    }
}
