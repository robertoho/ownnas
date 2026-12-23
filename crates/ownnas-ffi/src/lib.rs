//! What the native apps can call in ownnas-core. Every call blocks, so apps run them off
//! the main thread (Kotlin: `Dispatchers.IO`).
use std::path::Path;
use std::sync::Arc;

use ownnas_core::api::{Api, ApiError};
use ownnas_core::trust::Trust;
use ownnas_core::{browse, manage, terminal};

uniffi::setup_scaffolding!();

mod gallery;
pub use gallery::*;

#[derive(Debug, uniffi::Error)]
pub enum ClientError {
    /// The token or password was rejected; sign in again.
    Unauthorized,
    NotFound,
    /// The file changed on the server since it was read.
    Conflict,
    /// [`Transfer::keep_going`] returned false.
    Cancelled,
    /// Terminals have their own password: ask for it and call [`Server::unlock_terminals`].
    Locked,
    /// The server's HTTPS certificate is not trusted: offer [`server_fingerprint`] to pin, or a CA file.
    Untrusted,
    /// The account has two-factor sign-in: ask for a code (an authenticator app's six digits,
    /// or a recovery code) and call [`sign_in`] again with it. Also when the code was wrong;
    /// `reason` is the server's message, to show.
    TwoFactor { reason: String },
    Failed { reason: String },
}

impl std::fmt::Display for ClientError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ClientError::Unauthorized => write!(f, "Sign in again"),
            ClientError::NotFound => write!(f, "Not found on the server"),
            ClientError::Conflict => write!(f, "Changed on the server"),
            ClientError::Cancelled => write!(f, "Cancelled"),
            ClientError::Locked => write!(f, "Enter the terminal password"),
            ClientError::Untrusted => write!(f, "The server's certificate is not trusted"),
            ClientError::TwoFactor { reason } => write!(f, "{reason}"),
            ClientError::Failed { reason } => write!(f, "{reason}"),
        }
    }
}

impl From<ApiError> for ClientError {
    fn from(err: ApiError) -> Self {
        match err {
            ApiError::Unauthorized => ClientError::Unauthorized,
            ApiError::NotFound => ClientError::NotFound,
            ApiError::Conflict => ClientError::Conflict,
            ApiError::Cancelled => ClientError::Cancelled,
            ApiError::Locked => ClientError::Locked,
            ApiError::Untrusted => ClientError::Untrusted,
            ApiError::TwoFactor(reason) => ClientError::TwoFactor { reason },
            ApiError::Other(reason) => ClientError::Failed { reason },
        }
    }
}

fn failed(reason: String) -> ClientError {
    ClientError::Failed { reason }
}

#[derive(uniffi::Record)]
pub struct Account {
    pub username: String,
    pub admin: bool,
    pub readonly: bool,
    pub version: String,
    pub root_name: String,
    pub terminal: bool,
    /// The installation's own id, the same at any address, to tell that a new address leads to
    /// the same server (`None` from servers before 0.9.19).
    pub server_id: Option<String>,
}

#[derive(uniffi::Record)]
pub struct Entry {
    pub name: String,
    pub path: String,
    pub dir: bool,
    pub size: u64,
    /// Milliseconds since the Unix epoch.
    pub modified: i64,
    pub kind: String,
    pub thumb: bool,
    /// Protected from deletion: "self", "contents", or "inside" a protected folder.
    #[uniffi(default = None)]
    pub protected: Option<String>,
}

/// A coding agent that can be started in a folder.
#[derive(uniffi::Record)]
pub struct AgentLauncher {
    /// Such as "claude", "codex", "opencode".
    pub id: String,
    pub label: String,
}

/// Files with the same contents.
#[derive(uniffi::Record)]
pub struct Duplicates {
    pub groups: Vec<DuplicateGroup>,
    /// Room the extra copies take.
    pub wasted: u64,
    pub truncated: bool,
}

#[derive(uniffi::Record)]
pub struct DuplicateGroup {
    pub size: u64,
    pub sha256: String,
    pub copies: Vec<DuplicateCopy>,
}

#[derive(uniffi::Record)]
pub struct DuplicateCopy {
    pub path: String,
    /// Milliseconds since 1970.
    pub modified: i64,
}

/// Which copies of a group to keep and which to move to the Trash.
#[derive(uniffi::Record)]
pub struct DuplicateChoice {
    pub sha256: String,
    pub keep: Vec<String>,
    pub remove: Vec<String>,
}

#[derive(uniffi::Record)]
pub struct TrashedDuplicates {
    pub trashed: u64,
    pub freed: u64,
    /// "path: why" for copies left alone.
    pub skipped: Vec<String>,
}

/// A file a sort moves: from where, into which folder.
#[derive(uniffi::Record, Clone)]
pub struct SortMove {
    pub from: String,
    pub to: String,
}

/// What a sort would do (or did).
#[derive(uniffi::Record)]
pub struct SortResult {
    pub moves: Vec<SortMove>,
    pub total: u64,
    pub folders: u64,
    pub in_place: u64,
    pub failed: u64,
}

/// Something someone did on the server.
#[derive(uniffi::Record)]
pub struct ActivityEvent {
    pub username: String,
    pub action: String,
    pub detail: String,
    /// Milliseconds since 1970.
    pub created_at: i64,
}

/// How much a folder holds.
#[derive(uniffi::Record)]
pub struct FolderUsage {
    pub bytes: u64,
    pub files: u64,
    /// The count stopped early: at least this much.
    pub truncated: bool,
}

/// A video conversion running on the server.
#[derive(uniffi::Record)]
pub struct VideoJob {
    pub id: String,
    /// Where the new file goes.
    pub output: String,
    /// 0 to 1.
    pub progress: f64,
    pub done: bool,
    pub error: Option<String>,
}

impl From<ownnas_core::manage::VideoJob> for VideoJob {
    fn from(job: ownnas_core::manage::VideoJob) -> Self {
        VideoJob { id: job.id, output: job.output, progress: job.progress, done: job.done, error: job.error }
    }
}

/// An earlier version of a file, kept when it was replaced.
#[derive(uniffi::Record)]
pub struct FileVersion {
    pub id: i64,
    /// When it was replaced (milliseconds since 1970).
    pub saved_at: i64,
    /// When it had last been changed before that (milliseconds since 1970).
    pub modified: i64,
    pub size: u64,
    pub by: String,
    /// What replaced it: "edit", "upload", "sync", or "restore".
    pub reason: String,
}

#[derive(uniffi::Record)]
pub struct Folder {
    pub path: String,
    /// `None` at the top of the share.
    pub parent: Option<String>,
    pub root_name: String,
    pub entries: Vec<Entry>,
    pub truncated: bool,
}

impl From<ownnas_core::browse::Folder> for Folder {
    fn from(folder: ownnas_core::browse::Folder) -> Self {
        Folder {
            // The server reports "" as the parent of a top-level folder and none for the top.
            parent: folder.parent,
            path: folder.path,
            root_name: folder.root_name,
            truncated: folder.truncated,
            entries: folder
                .entries
                .into_iter()
                .map(|entry| Entry {
                    name: entry.name,
                    path: entry.path,
                    dir: entry.dir,
                    size: entry.size,
                    // To the millisecond when the server says, so it matches the change feed and
                    // the version an upload checks.
                    modified: if entry.mtime_ms > 0 { entry.mtime_ms } else { entry.modified.saturating_mul(1000) },
                    kind: entry.kind,
                    thumb: entry.thumb,
                    protected: entry.protected,
                })
                .collect(),
        }
    }
}

/// A path that changed on the server, and what is there now.
#[derive(uniffi::Record, serde::Deserialize)]
pub struct Change {
    pub path: String,
    #[serde(default)]
    pub deleted: bool,
    #[serde(default)]
    pub dir: bool,
    #[serde(default)]
    pub size: u64,
    /// Milliseconds since the Unix epoch.
    #[serde(default, rename = "mtime")]
    pub modified: i64,
}

/// What changed since a cursor (see `Server::changes`).
#[derive(uniffi::Record, serde::Deserialize)]
pub struct Changes {
    /// Where to ask from next.
    pub cursor: String,
    /// The cursor no longer counts (the server restarted, or changes were missed): list again.
    pub expired: bool,
    /// False when the server cannot watch its folder: changes made on its disk are not seen.
    pub watching: bool,
    /// When not watching: the server still finds changes by looking through its folders (within
    /// seconds for changes made through OwnNAS, minutes for ones made on its disk), so they come
    /// in `changes` as usual. False from servers that cannot: then the client must look itself.
    #[serde(default)]
    pub scanning: bool,
    pub changes: Vec<Change>,
}

/// A file or folder that matches a search.
#[derive(uniffi::Record, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchHit {
    pub name: String,
    pub path: String,
    pub dir: bool,
    pub size: u64,
    /// Seconds since the Unix epoch.
    pub modified: i64,
    pub kind: String,
    /// The tag that matched, when it was a tag.
    #[serde(default)]
    pub matched_tag: Option<String>,
    /// The words around the match inside the file, when it was its contents.
    #[serde(default)]
    pub matched_content: Option<String>,
}

/// What to do when an upload's name is taken; the web app's choices.
#[derive(uniffi::Enum, Clone, Copy)]
pub enum Conflict {
    Overwrite,
    KeepBoth,
    ArchiveOlder,
    ArchiveExisting,
    Ignore,
}

impl From<Conflict> for manage::Conflict {
    fn from(conflict: Conflict) -> Self {
        match conflict {
            Conflict::Overwrite => manage::Conflict::Overwrite,
            Conflict::KeepBoth => manage::Conflict::KeepBoth,
            Conflict::ArchiveOlder => manage::Conflict::ArchiveOlder,
            Conflict::ArchiveExisting => manage::Conflict::ArchiveExisting,
            Conflict::Ignore => manage::Conflict::Ignore,
        }
    }
}

/// What the server already has at an upload's name.
#[derive(uniffi::Record)]
pub struct Existing {
    pub dir: bool,
    /// Milliseconds since the Unix epoch.
    pub modified: i64,
    pub size: u64,
}

impl From<manage::Existing> for Existing {
    fn from(existing: manage::Existing) -> Self {
        Existing { dir: existing.dir, modified: existing.modified.saturating_mul(1000), size: existing.size }
    }
}

#[derive(uniffi::Enum)]
pub enum UploadResult {
    Saved,
    Skipped,
    /// The name is taken; ask, then upload again with a [`Conflict`] choice.
    Exists { existing: Existing },
}

/// Follows an upload or download. Called often from the transferring thread.
#[uniffi::export(with_foreign)]
pub trait Transfer: Send + Sync {
    /// `done` bytes have moved so far. Return false to cancel.
    fn keep_going(&self, done: u64) -> bool;
}

/// Checks and normalizes a typed server address, adding `http://` when there is no scheme.
#[uniffi::export]
pub fn normalize_address(input: String) -> Result<String, ClientError> {
    browse::normalize_address(&input).map_err(failed)
}

/// A header sent with every request to a server, for a reverse proxy in front of it that
/// asks for one (an access key, a client id).
#[derive(uniffi::Record, Clone)]
pub struct Header {
    pub name: String,
    pub value: String,
}

/// Whether a header can be sent as an extra one; the error says why not, in words to show.
/// An empty name and value together mean no header and pass.
#[uniffi::export]
pub fn check_header(name: String, value: String) -> Result<(), ClientError> {
    ownnas_core::trust::check_header(&name, &value).map_err(failed)
}

fn trust(ca_pem: Option<Vec<u8>>, pinned: Vec<String>, headers: Vec<Header>) -> Trust {
    Trust { ca_pem, pinned, headers: headers.into_iter().map(|header| (header.name, header.value)).collect() }
}

/// Signs in with a password and returns a token for [`Server::new`]. `ca_pem` is a private
/// CA to trust (the `ca.crt` from `ownnas tls generate`); `pinned` are certificate
/// fingerprints the user accepted. `code` is the two-factor code, for an account that has
/// it on: without one (or with a wrong one) this fails with [`ClientError::TwoFactor`].
/// `headers` go with every request, for a reverse proxy that asks for them.
#[uniffi::export(default(code = None, headers = []))]
pub fn sign_in(
    address: String,
    username: String,
    password: String,
    ca_pem: Option<Vec<u8>>,
    pinned: Vec<String>,
    code: Option<String>,
    headers: Vec<Header>,
) -> Result<String, ClientError> {
    let api = Api::with_trust(&address, None, &trust(ca_pem, pinned, headers)).map_err(failed)?;
    Ok(api.login(&username, &password, code.as_deref())?)
}

/// The SHA-256 fingerprint (`AB:CD:…`) of the certificate an `https://` server presents, to
/// compare with what `ownnas serve` prints before pinning it.
#[uniffi::export]
pub fn server_fingerprint(address: String) -> Result<String, ClientError> {
    ownnas_core::trust::server_fingerprint(&address).map_err(failed)
}

/// One signed-in server.
#[derive(uniffi::Object)]
pub struct Server {
    api: Api,
    /// The Gallery workspace the gallery calls show (`None`: every photo).
    workspace: std::sync::Mutex<Option<i64>>,
}

#[uniffi::export]
impl Server {
    /// `headers` go with every request, for a reverse proxy that asks for them.
    #[uniffi::constructor(default(headers = []))]
    pub fn new(address: String, token: String, ca_pem: Option<Vec<u8>>, pinned: Vec<String>, headers: Vec<Header>) -> Result<Arc<Self>, ClientError> {
        let api = Api::with_trust(&address, Some(token), &trust(ca_pem, pinned, headers)).map_err(failed)?;
        Ok(Arc::new(Server { api, workspace: std::sync::Mutex::new(None) }))
    }

    /// Ends this token's session on the server.
    pub fn sign_out(&self) -> Result<(), ClientError> {
        Ok(self.api.logout()?)
    }

    pub fn account(&self) -> Result<Account, ClientError> {
        let account = self.api.account()?;
        Ok(Account {
            username: account.username,
            admin: account.admin,
            readonly: account.readonly,
            version: account.version,
            root_name: account.root_name,
            terminal: account.terminal,
            server_id: account.server_id,
        })
    }

    pub fn list(&self, path: String) -> Result<Folder, ClientError> {
        self.list_with_hidden(path, false)
    }

    /// Lists a folder, with hidden files (names starting with a dot) when `hidden`.
    pub fn list_with_hidden(&self, path: String, hidden: bool) -> Result<Folder, ClientError> {
        Ok(self.api.list_with(&path, hidden)?.into())
    }

    /// Lists a folder whole, however much is in it. `truncated` when an older server stopped at
    /// its limit: something missing here may well be there.
    pub fn list_all(&self, path: String, hidden: bool) -> Result<Folder, ClientError> {
        Ok(self.api.list_all(&path, hidden)?.into())
    }

    /// Looks for one file or folder: the listing of `folder`, with `name` in it if it is there
    /// (and maybe others). Not in it means not there, unless `truncated`: the server could not tell.
    pub fn list_one(&self, folder: String, name: String, hidden: bool) -> Result<Folder, ClientError> {
        Ok(self.api.list_one(&folder, &name, hidden)?.into())
    }

    /// What changed on the server since `cursor` ("" starts from now), waiting up to
    /// `wait_seconds` for a change when there is none yet.
    pub fn changes(&self, cursor: String, wait_seconds: u32) -> Result<Changes, ClientError> {
        let wait = wait_seconds.min(55).to_string();
        Ok(self.api.get_json("/api/sync/changes", &[("cursor", &cursor), ("wait", &wait)])?)
    }

    /// PNG bytes of a file's thumbnail.
    pub fn thumbnail(&self, path: String) -> Result<Vec<u8>, ClientError> {
        Ok(self.api.thumbnail(&path)?)
    }

    /// Downloads a file to the local path `destination`; returns its size.
    pub fn download(&self, path: String, destination: String, transfer: Arc<dyn Transfer>) -> Result<u64, ClientError> {
        Ok(self.api.download_to(&path, Path::new(&destination), &|done| transfer.keep_going(done))?)
    }

    /// Creates the folder `name` inside `parent`; returns its path.
    pub fn create_folder(&self, parent: String, name: String) -> Result<String, ClientError> {
        Ok(self.api.create_folder(&parent, &name)?)
    }

    /// Renames in place; returns the new path.
    pub fn rename(&self, path: String, name: String) -> Result<String, ClientError> {
        Ok(self.api.rename(&path, &name)?)
    }

    /// Moves into the folder `dest` (`""` is the top); returns the new path.
    pub fn move_to(&self, path: String, dest: String) -> Result<String, ClientError> {
        Ok(self.api.move_to(&path, &dest)?)
    }

    /// Copies into the folder `dest`, keeping both when the name is taken; returns the copy's path.
    pub fn copy_to(&self, path: String, dest: String) -> Result<String, ClientError> {
        Ok(self.api.copy_to(&path, &dest)?)
    }

    /// Copies next to itself ("name copy"); returns the copy's path.
    pub fn duplicate(&self, path: String) -> Result<String, ClientError> {
        Ok(self.api.duplicate(&path)?)
    }

    /// Puts an item in the Trash back where it was; returns its path.
    pub fn restore(&self, path: String) -> Result<String, ClientError> {
        Ok(self.api.restore(&path)?)
    }

    /// Packs items from one folder into an archive beside them ("zip", "tar", "tar.gz",
    /// "tar.xz"); returns its path.
    pub fn compress(&self, paths: Vec<String>, format: String) -> Result<String, ClientError> {
        Ok(self.api.compress(&paths, &format)?)
    }

    /// Unpacks an archive into a folder beside it, or loose beside it with `here`; returns
    /// the paths made.
    pub fn extract(&self, path: String, here: bool) -> Result<Vec<String>, ClientError> {
        Ok(self.api.extract(&path, here)?)
    }

    /// Tags a file or folder; returns the tag as stored.
    pub fn add_tag(&self, path: String, tag: String) -> Result<String, ClientError> {
        Ok(self.api.add_tag(&path, &tag)?)
    }

    /// Protects items from deletion, or allows it again; `contents` covers what folders hold.
    pub fn set_protection(&self, paths: Vec<String>, protect: bool, contents: bool) -> Result<(), ClientError> {
        Ok(self.api.set_protection(&paths, protect, contents)?)
    }

    /// A copy of a photo in another format beside it; returns its path.
    pub fn convert_image(&self, path: String, format: String) -> Result<String, ClientError> {
        Ok(self.api.convert_image(&path, &format)?)
    }

    /// Makes a photo smaller (to `percent`, or to fit `longest` pixels), as a copy or in place
    /// with `replace`. False when it was that small already.
    pub fn resize_image(&self, path: String, percent: Option<u32>, longest: Option<u32>, replace: bool) -> Result<bool, ClientError> {
        Ok(self.api.resize_image(&path, percent, longest, replace)?)
    }

    /// Pages ("1,3,5-8") of a PDF into a new one, or one per page with `separate`.
    pub fn pdf_extract(&self, path: String, pages: String, separate: bool) -> Result<Vec<String>, ClientError> {
        Ok(self.api.pdf_extract(&path, &pages, separate)?)
    }

    /// One PDF per page, in a folder beside it.
    pub fn pdf_split(&self, path: String) -> Result<Vec<String>, ClientError> {
        Ok(self.api.pdf_split(&path)?)
    }

    /// Joins PDFs in this order; returns the new one's path.
    pub fn pdf_merge(&self, paths: Vec<String>) -> Result<String, ClientError> {
        Ok(self.api.pdf_merge(&paths)?)
    }

    /// Turns pages (all when `pages` is empty) clockwise; returns the new PDF's path.
    pub fn pdf_rotate(&self, path: String, pages: String, degrees: i64) -> Result<String, ClientError> {
        Ok(self.api.pdf_rotate(&path, &pages, degrees)?)
    }

    /// Earlier versions of a file, newest first.
    pub fn versions(&self, path: String) -> Result<Vec<FileVersion>, ClientError> {
        Ok(self
            .api
            .versions(&path)?
            .into_iter()
            .map(|version| FileVersion {
                id: version.id,
                saved_at: version.saved_at * 1000,
                modified: version.modified * 1000,
                size: version.size,
                by: version.by,
                reason: version.reason,
            })
            .collect())
    }

    /// Puts an earlier version back.
    pub fn restore_version(&self, id: i64) -> Result<(), ClientError> {
        Ok(self.api.restore_version(id)?)
    }

    pub fn delete_version(&self, id: i64) -> Result<(), ClientError> {
        Ok(self.api.delete_version(id)?)
    }

    /// Deletes everything in the Trash for good.
    pub fn empty_trash(&self) -> Result<(), ClientError> {
        Ok(self.api.empty_trash()?)
    }

    /// How much a folder holds, everything inside counted.
    pub fn folder_usage(&self, path: String) -> Result<FolderUsage, ClientError> {
        let usage = self.api.folder_usage(&path)?;
        Ok(FolderUsage { bytes: usage.bytes, files: usage.files, truncated: usage.truncated })
    }

    /// Folders this user bookmarked.
    pub fn bookmarks(&self) -> Result<Vec<String>, ClientError> {
        Ok(self.api.bookmarks()?)
    }

    pub fn set_bookmark(&self, path: String, marked: bool) -> Result<(), ClientError> {
        if marked { Ok(self.api.add_bookmark(&path)?) } else { Ok(self.api.remove_bookmark(&path)?) }
    }

    /// A new file ("txt", "md", "docx", "xlsx", "odt", "csv", "json", "html", "m3u8") in
    /// `parent`; returns its path.
    pub fn create_file(&self, parent: String, name: String, kind: String) -> Result<String, ClientError> {
        Ok(self.api.create_file(&parent, &name, &kind)?)
    }

    /// Downloads a folder as a ZIP to the local path `destination`; returns its size.
    pub fn download_zip(&self, path: String, destination: String, transfer: Arc<dyn Transfer>) -> Result<u64, ClientError> {
        Ok(self.api.zip_to(&path, Path::new(&destination), &|done| transfer.keep_going(done))?)
    }

    /// Starts converting a video beside it; follow it with `video_job`.
    pub fn convert_video(&self, path: String, format: String, height: Option<u32>, speed: f64, audio: bool) -> Result<VideoJob, ClientError> {
        Ok(self.api.convert_video(&path, &format, height, speed, audio)?.into())
    }

    pub fn video_job(&self, id: String) -> Result<VideoJob, ClientError> {
        Ok(self.api.video_job(&id)?.into())
    }

    pub fn cancel_video_job(&self, id: String) -> Result<(), ClientError> {
        Ok(self.api.cancel_video_job(&id)?)
    }

    /// Files with the same contents in `path` and below.
    pub fn duplicates(&self, path: String) -> Result<Duplicates, ClientError> {
        let found = self.api.duplicates(&path)?;
        Ok(Duplicates {
            wasted: found.wasted,
            truncated: found.truncated,
            groups: found
                .groups
                .into_iter()
                .map(|group| DuplicateGroup {
                    size: group.size,
                    sha256: group.sha256,
                    copies: group.copies.into_iter().map(|copy| DuplicateCopy { path: copy.path, modified: copy.modified * 1000 }).collect(),
                })
                .collect(),
        })
    }

    /// Moves extra copies to the Trash.
    pub fn trash_duplicates(&self, choices: Vec<DuplicateChoice>) -> Result<TrashedDuplicates, ClientError> {
        let choices: Vec<_> = choices
            .into_iter()
            .map(|c| ownnas_core::manage::DuplicateChoice { sha256: c.sha256, keep: c.keep, remove: c.remove })
            .collect();
        let (trashed, freed, skipped) = self.api.trash_duplicates(&choices)?;
        Ok(TrashedDuplicates { trashed, freed, skipped })
    }

    /// What sorting a folder by `pattern` would do; with `apply`, does it.
    pub fn sort_folder(&self, path: String, pattern: String, date: String, recursive: bool, months: Vec<String>, apply: bool) -> Result<SortResult, ClientError> {
        let result = self.api.sort_folder(&path, &pattern, &date, recursive, &months, apply)?;
        Ok(SortResult {
            moves: result.moves.into_iter().map(|m| SortMove { from: m.from, to: m.to }).collect(),
            total: result.total,
            folders: result.folders,
            in_place: result.in_place,
            failed: result.failed,
        })
    }

    /// Puts back what a sort moved; returns how many went back.
    pub fn undo_sort(&self, moves: Vec<SortMove>) -> Result<u64, ClientError> {
        let moves: Vec<_> = moves.into_iter().map(|m| ownnas_core::manage::SortMove { from: m.from, to: m.to }).collect();
        Ok(self.api.undo_sort(&moves)?)
    }

    /// What people did on the server lately.
    pub fn activity(&self) -> Result<Vec<ActivityEvent>, ClientError> {
        Ok(self
            .api
            .activity()?
            .into_iter()
            .map(|e| ActivityEvent { username: e.username, action: e.action, detail: e.detail, created_at: e.created_at * 1000 })
            .collect())
    }

    /// Files and folders in `path` and below whose name, tags, or contents (text, PDFs, and
    /// pictures read by OCR) match `words`. `tag:name` finds one tag exactly; `size:>100MB`,
    /// `size:<2GB` or `size:10MB..1GB` keeps files of those sizes (no folders), the largest first.
    pub fn search(&self, path: String, words: String) -> Result<Vec<SearchHit>, ClientError> {
        #[derive(serde::Deserialize)]
        struct Hits {
            hits: Vec<SearchHit>,
        }
        let hits: Hits = self.api.get_json("/api/search", &[("path", &path), ("q", &words)])?;
        Ok(hits.hits)
    }

    /// Moves to the server's Trash (or deletes, inside the Trash).
    pub fn trash(&self, path: String) -> Result<(), ClientError> {
        Ok(self.api.trash(&path)?)
    }

    /// What is already at `name` in `dir`, if anything. Check before [`Server::upload_fd`].
    pub fn check_upload(&self, dir: String, name: String) -> Result<Option<Existing>, ClientError> {
        Ok(self.api.check_upload(&dir, &name)?.map(Existing::from))
    }

    /// Uploads from an open file descriptor, which this call takes over and closes, through the
    /// web app's upload endpoint. Without `conflict`, a taken name returns
    /// [`UploadResult::Exists`] so the app can ask. `mtime_ms` becomes the saved file's
    /// modification time and is what [`Conflict::ArchiveOlder`] compares.
    #[cfg(unix)]
    #[allow(clippy::too_many_arguments)]
    /// Sends a file that must not be lost, such as a scan: a name that is taken gets a new one
    /// (nothing is replaced or skipped), and the server is asked afterwards how large the saved
    /// file is, so the caller deletes its own copy only once all of it is there. Returns where it
    /// was saved. Takes the descriptor over and closes it.
    pub fn send_confirmed(
        &self,
        dir: String,
        name: String,
        fd: i32,
        size: u64,
        mtime_ms: Option<i64>,
        transfer: Arc<dyn Transfer>,
    ) -> Result<String, ClientError> {
        use std::os::fd::{FromRawFd, OwnedFd};
        if fd < 0 {
            return Err(failed("The file could not be opened".into()));
        }
        // SAFETY: the caller hands over an open descriptor it no longer uses.
        let file = std::fs::File::from(unsafe { OwnedFd::from_raw_fd(fd) });
        let (outcome, saved) = self.api.upload_file_at(&dir, &name, Some(manage::Conflict::KeepBoth), mtime_ms, Some(size), file, &|done| transfer.keep_going(done))?;
        if !matches!(outcome, manage::Uploaded::Saved) {
            return Err(failed("The server did not keep the file".into()));
        }
        // A server from before uploads said where they went: its answer has to do.
        let Some(saved) = saved else {
            return Ok(if dir.is_empty() { name } else { format!("{dir}/{name}") });
        };
        let there = self.api.file_size(&saved)?;
        if there != size {
            return Err(failed(format!("The server has only {there} of the file's {size} bytes; it will be sent again")));
        }
        Ok(saved)
    }

    pub fn upload_fd(
        &self,
        dir: String,
        name: String,
        fd: i32,
        size: Option<u64>,
        mtime_ms: Option<i64>,
        conflict: Option<Conflict>,
        transfer: Arc<dyn Transfer>,
    ) -> Result<UploadResult, ClientError> {
        use std::os::fd::{FromRawFd, OwnedFd};
        if fd < 0 {
            return Err(failed("The file could not be opened".into()));
        }
        // SAFETY: the caller hands over an open descriptor it no longer uses.
        let file = std::fs::File::from(unsafe { OwnedFd::from_raw_fd(fd) });
        let outcome = self.api.upload_file(
            &dir,
            &name,
            conflict.map(manage::Conflict::from),
            mtime_ms,
            size,
            file,
            &|done| transfer.keep_going(done),
        )?;
        Ok(match outcome {
            manage::Uploaded::Saved => UploadResult::Saved,
            manage::Uploaded::Skipped => UploadResult::Skipped,
            manage::Uploaded::Exists(existing) => UploadResult::Exists { existing: existing.into() },
        })
    }

    /// Saves a file at `path` only if the server still has the version the caller started from
    /// (`base_size` and `base_mtime_ms`; both `None`: nothing may be there yet), as sync clients
    /// do so that an edit on one side never silently replaces one on the other. Returns what
    /// is there now; [`ClientError::Conflict`] when it changed on the server meanwhile.
    #[allow(clippy::too_many_arguments)]
    pub fn upload_if_unchanged(
        &self,
        path: String,
        fd: i32,
        size: u64,
        mtime_ms: i64,
        base_size: Option<u64>,
        base_mtime_ms: Option<i64>,
        transfer: Arc<dyn Transfer>,
    ) -> Result<Change, ClientError> {
        use std::os::fd::{FromRawFd, OwnedFd};
        if fd < 0 {
            return Err(failed("The file could not be opened".into()));
        }
        // SAFETY: the caller hands over an open descriptor it no longer uses.
        let file = std::fs::File::from(unsafe { OwnedFd::from_raw_fd(fd) });
        let base = match (base_size, base_mtime_ms) {
            (Some(size), Some(mtime)) => Some(ownnas_core::model::Stamp { size, mtime }),
            _ => None,
        };
        let cancelled = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let body = Counting { inner: file, done: 0, transfer, cancelled: cancelled.clone() };
        match self.api.upload(&path, base, mtime_ms, size, body) {
            Ok(stamp) => Ok(Change { path, deleted: false, dir: false, size: stamp.size, modified: stamp.mtime }),
            Err(_) if cancelled.load(std::sync::atomic::Ordering::Relaxed) => Err(ClientError::Cancelled),
            Err(err) => Err(err.into()),
        }
    }
}

/// A file being sent, telling `transfer` how far it got (and stopping when told to).
struct Counting {
    inner: std::fs::File,
    done: u64,
    transfer: Arc<dyn Transfer>,
    cancelled: Arc<std::sync::atomic::AtomicBool>,
}

impl std::io::Read for Counting {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let read = self.inner.read(buf)?;
        self.done += read as u64;
        if !self.transfer.keep_going(self.done) {
            self.cancelled.store(true, std::sync::atomic::Ordering::Relaxed);
            return Err(std::io::Error::new(std::io::ErrorKind::Interrupted, "cancelled"));
        }
        Ok(read)
    }
}

#[derive(uniffi::Record)]
pub struct Agent {
    /// Agent id such as "claude"; `None` when no coding agent runs in the terminal.
    pub name: Option<String>,
    pub label: Option<String>,
    /// "working", "waiting" (needs you), "idle", "done", or "error".
    pub status: Option<String>,
    pub detail: Option<String>,
    pub attention: Option<String>,
    pub last_message: Option<String>,
}

#[derive(uniffi::Record)]
pub struct TerminalInfo {
    pub id: String,
    pub path: String,
    pub owner: String,
    /// Milliseconds since the Unix epoch.
    pub created: i64,
    pub running: bool,
    pub exit_code: Option<u32>,
    pub title: Option<String>,
    pub name: Option<String>,
    pub agent: Agent,
}

impl From<terminal::TerminalInfo> for TerminalInfo {
    fn from(info: terminal::TerminalInfo) -> Self {
        TerminalInfo {
            id: info.id,
            path: info.path,
            owner: info.owner,
            created: info.created.saturating_mul(1000),
            running: info.running,
            exit_code: info.exit_code,
            title: info.title,
            name: info.name,
            agent: Agent {
                name: info.agent.name,
                label: info.agent.label,
                status: info.agent.status,
                detail: info.agent.detail,
                attention: info.agent.attention,
                last_message: info.agent.last_message,
            },
        }
    }
}

#[uniffi::export]
impl Server {
    /// Every open terminal; [`ClientError::Locked`] means ask for the terminal password.
    pub fn terminals(&self) -> Result<Vec<TerminalInfo>, ClientError> {
        Ok(self.api.terminals()?.into_iter().map(TerminalInfo::from).collect())
    }

    /// Starts a shell in the folder `path`.
    pub fn open_terminal(&self, path: String, rows: u16, cols: u16) -> Result<TerminalInfo, ClientError> {
        Ok(self.api.open_terminal(&path, cols, rows)?.into())
    }

    /// Opens a terminal in `path` with an enabled coding agent (such as "claude") started in it.
    pub fn open_terminal_with_agent(&self, path: String, rows: u16, cols: u16, agent: String) -> Result<TerminalInfo, ClientError> {
        Ok(self.api.open_terminal_with(&path, cols, rows, Some(&agent))?.into())
    }

    /// The coding agents an administrator lets this account start in a folder (empty when none,
    /// or when terminals are off).
    pub fn agent_launchers(&self) -> Result<Vec<AgentLauncher>, ClientError> {
        Ok(self.api.agent_launchers()?.into_iter().map(|(id, label)| AgentLauncher { id, label }).collect())
    }

    /// Library paths as the terminal's shell sees them now: relative to its current folder,
    /// or full paths outside it.
    pub fn terminal_paths(&self, id: String, paths: Vec<String>) -> Result<Vec<String>, ClientError> {
        Ok(self.api.terminal_paths(&id, &paths)?)
    }

    /// Ends a terminal and everything running in it.
    pub fn close_terminal(&self, id: String) -> Result<(), ClientError> {
        Ok(self.api.close_terminal(&id)?)
    }

    /// Names a terminal, as shown in every app and in the web app's tabs.
    pub fn rename_terminal(&self, id: String, name: String) -> Result<TerminalInfo, ClientError> {
        Ok(self.api.rename_terminal(&id, &name)?.into())
    }

    pub fn unlock_terminals(&self, password: String) -> Result<(), ClientError> {
        Ok(self.api.unlock_terminals(&password)?)
    }

    /// Uploads a pasted or attached file (an open descriptor this call takes over) into the
    /// terminal's temporary folder on the server; returns its path there for
    /// [`TerminalSession::paste_paths`].
    #[cfg(unix)]
    pub fn upload_to_terminal(
        &self,
        id: String,
        name: String,
        fd: i32,
        size: Option<u64>,
        transfer: Arc<dyn Transfer>,
    ) -> Result<String, ClientError> {
        use std::os::fd::{FromRawFd, OwnedFd};
        if fd < 0 {
            return Err(failed("The file could not be opened".into()));
        }
        // SAFETY: the caller hands over an open descriptor it no longer uses.
        let file = std::fs::File::from(unsafe { OwnedFd::from_raw_fd(fd) });
        Ok(self.api.upload_to_terminal(&id, &name, size, file, &|done| transfer.keep_going(done))?)
    }

    pub fn mark_terminal_seen(&self, id: String) -> Result<(), ClientError> {
        Ok(self.api.mark_terminal_seen(&id)?)
    }

    /// Connects to a terminal's screen. It reconnects by itself until closed.
    pub fn connect_terminal(
        &self,
        id: String,
        rows: u16,
        cols: u16,
        listener: Arc<dyn TerminalListener>,
    ) -> Result<Arc<TerminalSession>, ClientError> {
        let session = terminal::Session::connect(&self.api, &id, rows, cols, Arc::new(Relay(listener)))?;
        Ok(Arc::new(TerminalSession { session }))
    }
}

#[derive(uniffi::Enum, Clone, Copy)]
pub enum TerminalConnection {
    Connecting,
    Live,
    Reconnecting,
    Exited { code: Option<u32> },
    Closed,
}

/// Hears about a terminal session, on the session's own thread.
#[uniffi::export(with_foreign)]
pub trait TerminalListener: Send + Sync {
    /// The screen changed; draw a new [`TerminalSession::snapshot`] when convenient.
    fn screen_changed(&self);
    fn connection_changed(&self, connection: TerminalConnection, message: Option<String>);
}

struct Relay(Arc<dyn TerminalListener>);

impl terminal::Listener for Relay {
    fn screen_changed(&self) {
        self.0.screen_changed();
    }

    fn connection_changed(&self, connection: terminal::Connection, message: Option<String>) {
        let connection = match connection {
            terminal::Connection::Connecting => TerminalConnection::Connecting,
            terminal::Connection::Live => TerminalConnection::Live,
            terminal::Connection::Reconnecting => TerminalConnection::Reconnecting,
            terminal::Connection::Exited(code) => TerminalConnection::Exited { code },
            terminal::Connection::Closed => TerminalConnection::Closed,
        };
        self.0.connection_changed(connection, message);
    }
}

/// A run of cells that look the same. Colors are 0xAARRGGBB; 0 is the theme's default color,
/// 1 the default background drawn as text (inverse), and 2 the default text color drawn as
/// background.
#[derive(uniffi::Record)]
pub struct TerminalRun {
    pub col: u16,
    pub width: u16,
    pub text: String,
    pub fg: u32,
    pub bg: u32,
    pub bold: bool,
    pub dim: bool,
    pub italic: bool,
    pub underline: bool,
}

#[derive(uniffi::Record)]
pub struct TerminalScreen {
    pub rows: u16,
    pub cols: u16,
    pub lines: Vec<Vec<TerminalRun>>,
    pub cursor_row: u16,
    pub cursor_col: u16,
    pub cursor_visible: bool,
    pub scrolled_back: u32,
    pub application_cursor: bool,
    pub title: Option<String>,
}

#[derive(uniffi::Object)]
pub struct TerminalSession {
    session: terminal::Session,
}

#[uniffi::export]
impl TerminalSession {
    pub fn snapshot(&self) -> TerminalScreen {
        let snapshot = self.session.snapshot();
        TerminalScreen {
            rows: snapshot.rows,
            cols: snapshot.cols,
            lines: snapshot
                .lines
                .into_iter()
                .map(|line| {
                    line.into_iter()
                        .map(|run| TerminalRun {
                            col: run.col,
                            width: run.width,
                            text: run.text,
                            fg: run.fg,
                            bg: run.bg,
                            bold: run.bold,
                            dim: run.dim,
                            italic: run.italic,
                            underline: run.underline,
                        })
                        .collect()
                })
                .collect(),
            cursor_row: snapshot.cursor_row,
            cursor_col: snapshot.cursor_col,
            cursor_visible: snapshot.cursor_visible,
            scrolled_back: snapshot.scrolled_back,
            application_cursor: snapshot.application_cursor,
            title: snapshot.title,
        }
    }

    /// Text typed on the keyboard; returns the view to the live screen.
    pub fn type_text(&self, text: String) {
        self.session.type_text(&text);
    }

    /// Raw bytes, such as an escape sequence for a special key.
    pub fn send_bytes(&self, bytes: Vec<u8>) {
        self.session.scroll_to(0);
        self.session.send(bytes);
    }

    pub fn paste(&self, text: String) {
        self.session.paste(&text);
    }

    /// Pastes uploaded files' paths, shell-quoted and separated by spaces, as the web terminal does.
    pub fn paste_paths(&self, paths: Vec<String>) {
        self.session.paste_paths(&paths);
    }

    pub fn resize(&self, rows: u16, cols: u16) {
        self.session.resize(rows, cols);
    }

    /// Positive scrolls back into history. Returns how far back the view now is.
    pub fn scroll_by(&self, lines: i32) -> u32 {
        self.session.scroll_by(lines)
    }

    /// Disconnects; the shell keeps running on the server.
    pub fn disconnect(&self) {
        self.session.close();
    }
}

#[derive(uniffi::Record)]
pub struct SyncSummary {
    pub uploaded: u32,
    pub downloaded: u32,
    pub deleted_on_server: u32,
    pub deleted_here: u32,
    pub folders: u32,
    pub conflicts: u32,
    pub skipped: u32,
    pub failed: u32,
    /// Local changes not sent because the server is read-only.
    pub held: u32,
    /// Conflicts, skips, and errors worth showing, one per line.
    pub notices: Vec<String>,
}

#[uniffi::export]
impl Server {
    /// Two-way sync of the local folder `local_root` with the server folder `remote`, as
    /// `ownnas-sync run` does: deletions go to the server's Trash or to `.ownnas-sync/deleted`
    /// here (kept 30 days), and edits on both sides keep both copies. `device` names this phone
    /// in conflict copies. State lives in `local_root/.ownnas-sync`, so syncs resume.
    pub fn sync_folder(&self, local_root: String, remote: String, device: String) -> Result<SyncSummary, ClientError> {
        let root = Path::new(&local_root);
        std::fs::create_dir_all(root).map_err(|err| failed(format!("Could not open {local_root}: {err}")))?;
        ownnas_core::local::prune_deleted(root, 30);
        let config = ownnas_core::model::Config {
            server: String::new(),
            remote: remote.trim_matches('/').to_string(),
            username: String::new(),
            token: String::new(),
            ca_cert: None,
        };
        let notices = std::sync::Mutex::new(Vec::new());
        let collect = |message: String| notices.lock().unwrap_or_else(|err| err.into_inner()).push(message);
        let syncer = ownnas_core::engine::Syncer {
            root,
            config: &config,
            api: &self.api,
            host: device,
            dry_run: false,
            verbose: false,
            notices: Some(&collect),
        };
        let summary = syncer.run().map_err(|err| {
            if err == ApiError::Unauthorized.to_string() { ClientError::Unauthorized } else { failed(err) }
        })?;
        let count = |n: usize| n.min(u32::MAX as usize) as u32;
        Ok(SyncSummary {
            uploaded: count(summary.uploaded),
            downloaded: count(summary.downloaded),
            deleted_on_server: count(summary.deleted_remote),
            deleted_here: count(summary.deleted_local),
            folders: count(summary.folders),
            conflicts: count(summary.conflicts),
            skipped: count(summary.skipped),
            failed: count(summary.failed),
            held: count(summary.held),
            notices: notices.into_inner().unwrap_or_default(),
        })
    }
}
