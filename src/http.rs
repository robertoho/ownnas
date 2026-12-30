use std::io;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Mutex;
use std::task::{Context, Poll};
use std::time::{Duration, Instant};
use std::future::{Future, IntoFuture};

use axum::body::Body;
use axum::extract::{DefaultBodyLimit, Multipart, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncSeekExt, ReadBuf};
use tokio_util::io::ReaderStream;

use crate::access::{Access, Need};
use crate::auth::{self, COOKIE_NAME};
use crate::db::{self, User};
use crate::files::{self, FileError};
use crate::pdf_ops;
use crate::preview;
use crate::search_terms::{Formats, Narrow, SizeRange};
use crate::thumbs;

const INDEX_HTML: &str = include_str!("../web/index.html");
const APP_CSS: &str = include_str!("../web/app.css");
const DOCX_EDITOR_CSS: &str = include_str!("../web/docx-editor.css");
const DOCX_EDITOR_JS: &str = include_str!("../web/docx-editor.js");
const ODT_EDITOR_JS: &str = include_str!("../web/odt-editor.js");
const XLSX_EDITOR_JS: &str = include_str!("../web/xlsx-editor.js");
const SHEET_FORMULA_JS: &str = include_str!("../web/sheet-formula.js");
const SHEET_CHART_JS: &str = include_str!("../web/sheet-chart.js");
const SQLITE_VIEWER_JS: &str = include_str!("../web/sqlite-viewer.js");
const MOTION_THUMBS_JS: &str = include_str!("../web/motion-thumbs.js");
const PHOTO_UPLOAD_JS: &str = include_str!("../web/photo-upload.js");
const THEME_JS: &str = include_str!("../web/theme.js");
const GALLERY_JS: &str = include_str!("../web/gallery.js");
const NOTES_JS: &str = include_str!("../web/notes.js");
const WIKI_JS: &str = include_str!("../web/wiki.js");
const REMOTES_JS: &str = include_str!("../web/remotes.js");
const VIEWERS_JS: &str = include_str!("../web/viewers.js");
const APP_JS: &str = include_str!("../web/app.js");
const MODEL_VIEWER_JS: &str = include_str!("../web/model-viewer.js");
const DXF_VIEWER_JS: &str = include_str!("../web/dxf-viewer.js");
const THREE_MODULE_JS: &str = include_str!("../web/vendor/three/three.module.min.js");
const THREE_ORBIT_CONTROLS_JS: &str = include_str!("../web/vendor/three/addons/controls/OrbitControls.js");
const THREE_OBJ_LOADER_JS: &str = include_str!("../web/vendor/three/addons/loaders/OBJLoader.js");
/// More three.js add-ons (0.170.0), served by `three_addon`: loaders for FBX, COLLADA, 3DS, AMF,
/// and USDZ models, and what they use.
const THREE_ADDONS: [(&str, &str); 9] = [
    ("loaders/FBXLoader.js", include_str!("../web/vendor/three/addons/loaders/FBXLoader.js")),
    ("loaders/ColladaLoader.js", include_str!("../web/vendor/three/addons/loaders/ColladaLoader.js")),
    ("loaders/TGALoader.js", include_str!("../web/vendor/three/addons/loaders/TGALoader.js")),
    ("loaders/TDSLoader.js", include_str!("../web/vendor/three/addons/loaders/TDSLoader.js")),
    ("loaders/AMFLoader.js", include_str!("../web/vendor/three/addons/loaders/AMFLoader.js")),
    ("loaders/USDZLoader.js", include_str!("../web/vendor/three/addons/loaders/USDZLoader.js")),
    ("curves/NURBSCurve.js", include_str!("../web/vendor/three/addons/curves/NURBSCurve.js")),
    ("curves/NURBSUtils.js", include_str!("../web/vendor/three/addons/curves/NURBSUtils.js")),
    ("libs/fflate.module.js", include_str!("../web/vendor/three/addons/libs/fflate.module.js")),
];
const THREE_STL_LOADER_JS: &str = include_str!("../web/vendor/three/addons/loaders/STLLoader.js");
const THREE_GLTF_LOADER_JS: &str = include_str!("../web/vendor/three/addons/loaders/GLTFLoader.js");
const THREE_PLY_LOADER_JS: &str = include_str!("../web/vendor/three/addons/loaders/PLYLoader.js");
const THREE_3MF_LOADER_JS: &str = include_str!("../web/vendor/three/addons/loaders/3MFLoader.js");
const THREE_FFLATE_JS: &str = include_str!("../web/vendor/three/addons/libs/fflate.module.js");
const THREE_BUFFER_GEOMETRY_UTILS_JS: &str =
    include_str!("../web/vendor/three/addons/utils/BufferGeometryUtils.js");
const OCCT_IMPORT_JS: &str = include_str!("../web/vendor/occt/occt-import-js.js");
const OCCT_WORKER_JS: &str = include_str!("../web/vendor/occt/ownnas-occt-worker.js");
const OCCT_WASM: &[u8] = include_bytes!("../web/vendor/occt/occt-import-js.wasm");
const TERMINAL_HTML: &str = include_str!("../web/terminal.html");
const TERMINAL_JS: &str = include_str!("../web/terminal.js");
const TERMINAL_PANEL_JS: &str = include_str!("../web/terminal-panel.js");
const NAS_BACKUP_JS: &str = include_str!("../web/nas-backup.js");
const AGENT_KEYS_JS: &str = include_str!("../web/agent-keys.js");
const MUSIC_JS: &str = include_str!("../web/music.js");
const TERMINAL_CSS: &str = include_str!("../web/terminal.css");
const XTERM_JS: &str = include_str!("../web/vendor/xterm/xterm.mjs");
const XTERM_FIT_JS: &str = include_str!("../web/vendor/xterm/addon-fit.mjs");
const XTERM_CSS: &str = include_str!("../web/vendor/xterm/xterm.css");
const MANIFEST: &str = include_str!("../web/manifest.webmanifest");
const ICON_192: &[u8] = include_bytes!("../web/icons/icon-192.png");
const ICON_512: &[u8] = include_bytes!("../web/icons/icon-512.png");
const ICON_180: &[u8] = include_bytes!("../web/icons/icon-180.png");

pub struct AppState {
    pub db: Mutex<rusqlite::Connection>,
    pub root: PathBuf,
    pub thumbs: PathBuf,
    pub text_cache: PathBuf,
    /// Files pasted into terminals, one folder per terminal.
    pub terminal_uploads: PathBuf,
    pub readonly: bool,
    pub secure_cookie: bool,
    pub ffmpeg: bool,
    pub ocr: bool,
    pub update: crate::update::UpdateConfig,
    pub update_status: Mutex<Option<serde_json::Value>>,
    /// The smart features' counts (photos, described, scanned for faces, photos without videos)
    /// and when they were counted: counting takes minutes on a large library on a slow disk.
    pub ml_progress: Mutex<Option<(std::time::Instant, (i64, i64, i64, i64))>>,
    /// Set while the counts above are being counted again.
    pub ml_counting: std::sync::atomic::AtomicBool,
    pub restart_notify: tokio::sync::Notify,
    pub restart_requested: std::sync::atomic::AtomicBool,
    pub supervisor_restart: bool,
    pub attempts: Mutex<AttemptGate>,
    /// Reverse proxies whose `X-Forwarded-For` and `X-Forwarded-Proto` count (`guard.rs`).
    pub trusted_proxies: Vec<crate::guard::Net>,
    /// Hosts and networks agents may import from though they are not public.
    pub agent_import_allow: crate::mcp_import::Allowed,
    /// Whose accounts must use two-factor sign-in from outside the local network (`TwoFactorRule`).
    pub two_factor_rule: std::sync::atomic::AtomicU8,
    /// Password checks running at once: each takes a moment of the processor and some memory.
    pub verifying: tokio::sync::Semaphore,
    /// Signed-in sessions seen lately, by token hash, so most requests need not wait for the
    /// database to know who is asking. Emptied whenever sessions or accounts change.
    pub sessions: Mutex<std::collections::HashMap<String, (db::User, std::time::Instant)>>,
    /// Served over native HTTPS (`--tls-cert`).
    pub https: bool,
    pub terminals: crate::terminal::Terminals,
    /// What changed in the shared folder, for sync clients (`/api/sync/changes`).
    pub changes: std::sync::Arc<crate::changes::Changes>,
    /// Loopback URL that agent hooks inside terminals report to.
    pub agent_url: std::sync::OnceLock<String>,
    /// The Gallery's photo index, kept up to date in the background once started.
    pub media: std::sync::Arc<crate::media_index::Indexer>,
    /// Every file and folder name, for search.
    pub file_index: std::sync::Arc<crate::file_index::FileIndex>,
    /// The words inside files, for search.
    pub text_index: std::sync::Arc<crate::text_index::TextIndex>,
    /// Folder descriptions read by Ask's model, in the background.
    pub ask: std::sync::Arc<crate::folder_ask::AskIndex>,
    /// Documents read by Ask's model, so they are found by meaning (`doc_meaning.rs`).
    pub doc_meaning: std::sync::Arc<crate::doc_meaning::DocIndex>,
    /// Folders that keep their history (`folder_history.rs`).
    pub history: std::sync::Arc<crate::folder_history::FolderHistory>,
    /// Copies of files from before OwnNAS saved over them (`versions.rs`).
    pub versions: PathBuf,
    /// Files uploaded with `flush=later`, not yet made sure of on the disk.
    pub unflushed: std::sync::Mutex<Vec<PathBuf>>,
    /// Held while flushing, so one client's flush also waits for what another one has taken.
    pub flushing: tokio::sync::Mutex<()>,
    /// The drives' health reports, asked for now and then.
    pub health: std::sync::Arc<crate::health::Health>,
    /// How full the disk is, and how much the library and OwnNAS's data take.
    pub storage: std::sync::Arc<crate::storage::Storage>,
    /// The Gallery's machine-learning models (downloaded when switched on).
    #[cfg(ownnas_ml)]
    pub models: std::sync::Arc<crate::ml::Models>,
    pub db_path: PathBuf,
    /// Backups of the library and OwnNAS's data, with restic.
    pub nas_backup: std::sync::Arc<crate::nas_backup::NasBackup>,
}

impl AppState {
    /// OwnNAS's data folder: the database, caches, and file history.
    pub fn data_dir(&self) -> PathBuf {
        self.db_path.parent().map(std::path::Path::to_path_buf).unwrap_or_default()
    }

    /// Starts indexing the library's photos and videos for the Gallery timeline.
    pub fn start_media_index(&self) {
        let speed = setting(self, crate::media_index::SETTING_SPEED)
            .and_then(|value| crate::media_index::Speed::parse(&value))
            .unwrap_or(crate::media_index::Speed::Medium);
        self.media.set_speed(speed);
        #[cfg(ownnas_ml)]
        let _ = self.media.models.set(self.models.clone());
        self.media.start(self.db_path.clone(), self.root.clone(), self.thumbs.clone(), self.ffmpeg);
        // Search's name index works at the same speed.
        let media = self.media.clone();
        self.file_index.start(self.db_path.clone(), self.root.clone(), move || media.speed());
        // Changes made on disk outside OwnNAS reach the index as the watcher sees them. The data
        // folder (should it be inside the shared one) changes as the indexes write: not those.
        let index = std::sync::Arc::downgrade(&self.file_index);
        let data = self.data_dir();
        let own = [Some(self.root.clone()), std::fs::canonicalize(&self.root).ok()]
            .into_iter()
            .flatten()
            .find_map(|root| data.strip_prefix(&root).ok().map(|rel| rel.to_string_lossy().replace('\\', "/")))
            .filter(|rel| !rel.is_empty());
        let own_data = move |rel: &str| own.as_deref().is_some_and(|own| rel == own || rel.starts_with(&format!("{own}/")));
        let ours = own_data.clone();
        self.changes.on_change(move |rel| {
            if rel.is_some_and(&ours) {
                return;
            }
            if let Some(index) = index.upgrade() {
                index.changed_on_disk(rel);
            }
        });
        // When the shared folder cannot be watched, sync clients hear of changes from the index
        // instead: it looks through changed folders a few seconds after each change made through
        // OwnNAS, and through everything every few minutes (for changes made on the disk).
        let feed = std::sync::Arc::downgrade(&self.changes);
        self.file_index.on_found(move |rel| {
            if let Some(feed) = feed.upgrade() {
                if !feed.watching() && !own_data(rel) {
                    feed.record(rel.to_string());
                }
            }
        });
        // Folders that keep their history hear of their changes the same way.
        let history = self.history.clone();
        self.file_index.on_found(move |rel| history.touch(rel));
        self.history.start(self.db_path.clone(), self.root.clone(), self.data_dir());
        // And so does reading the words inside files, after each scan of the names.
        let media = self.media.clone();
        self.text_index.start(
            self.db_path.clone(),
            self.root.clone(),
            self.text_cache.clone(),
            self.ocr,
            self.file_index.clone(),
            move || media.speed(),
        );
        ask_routes::start_ask_index(self);
    }
}

/// Wrong passwords: they slow down whoever sends them, more with each one, and never lock
/// anyone out (`guard.rs`).
pub struct AttemptGate {
    /// By the client's address: a quarter of an hour at most between guesses.
    clients: crate::guard::Throttle,
    /// By account, from any address: half a minute at most, so a stranger cannot keep its
    /// owner out for long, while guessing from many addresses stays slow.
    accounts: crate::guard::Throttle,
    /// A signed-in user's own password asked again, or the terminal password, by user.
    scoped: crate::guard::Throttle,
}

impl AttemptGate {
    fn new() -> Self {
        Self {
            clients: crate::guard::Throttle::new(5, Duration::from_secs(15 * 60)),
            accounts: crate::guard::Throttle::new(5, Duration::from_secs(30)),
            scoped: crate::guard::Throttle::new(5, Duration::from_secs(15 * 60)),
        }
    }
}

#[path = "http_ask.rs"]
mod ask_routes;
#[path = "http_history.rs"]
mod history_routes;
#[path = "http_wiki.rs"]
pub(crate) mod wiki_routes;
pub(crate) use ask_routes::{answer_question, documents_by_meaning};

pub fn new_state(
    root: PathBuf,
    data_dir: PathBuf,
    readonly: bool,
    secure_cookie: bool,
    ffmpeg: bool,
    ocr: bool,
    update: crate::update::UpdateConfig,
) -> Result<AppState, String> {
    let db_path = data_dir.join("ownnas.db");
    crate::db_watch::log_to(&data_dir);
    let conn = db::open(&db_path)?;
    let two_factor_rule = TwoFactorRule::saved(&conn) as u8;
    // Before anything else reads it: a log left large by an earlier run is emptied and cut back.
    if let Some(before) = db::checkpoint(&db_path).filter(|&before| before > 256 * 1024 * 1024) {
        crate::db_watch::log(&format!("emptied a {} MB write-ahead log", before / (1024 * 1024)));
    }
    db::start_checkpoints(db_path.clone());
    let thumbs = crate::thumbs::prepare_cache(&data_dir.join("thumbs"))?;
    let text_cache = crate::content_index::ensure_cache_dir(&data_dir)?;
    // Pasted files belong to terminals, which do not survive a restart.
    let terminal_uploads = data_dir.join("terminal-uploads");
    let _ = std::fs::remove_dir_all(&terminal_uploads);
    let changes = crate::changes::Changes::new();
    changes.watch(&root);
    Ok(AppState {
        db: Mutex::new(conn),
        root,
        thumbs,
        text_cache,
        terminal_uploads,
        readonly,
        secure_cookie,
        ffmpeg,
        ocr,
        update,
        update_status: Mutex::new(None),
        ml_progress: Mutex::new(None),
        ml_counting: std::sync::atomic::AtomicBool::new(false),
        restart_notify: tokio::sync::Notify::new(),
        restart_requested: std::sync::atomic::AtomicBool::new(false),
        supervisor_restart: false,
        attempts: Mutex::new(AttemptGate::new()),
        trusted_proxies: crate::guard::default_trusted(),
        agent_import_allow: crate::mcp_import::Allowed::default(),
        two_factor_rule: std::sync::atomic::AtomicU8::new(two_factor_rule),
        verifying: tokio::sync::Semaphore::new(4),
        sessions: Mutex::default(),
        https: false,
        terminals: crate::terminal::Terminals::default(),
        changes,
        agent_url: std::sync::OnceLock::new(),
        media: std::sync::Arc::default(),
        file_index: std::sync::Arc::default(),
        text_index: std::sync::Arc::default(),
        ask: std::sync::Arc::default(),
        doc_meaning: std::sync::Arc::default(),
        history: std::sync::Arc::default(),
        versions: crate::versions::store_dir(&data_dir),
        unflushed: std::sync::Mutex::default(),
        flushing: tokio::sync::Mutex::const_new(()),
        health: std::sync::Arc::default(),
        storage: {
            let storage = std::sync::Arc::new(crate::storage::Storage::default());
            storage.load(&db_path);
            storage
        },
        #[cfg(ownnas_ml)]
        models: std::sync::Arc::new(crate::ml::Models::new(&data_dir)),
        db_path,
        nas_backup: std::sync::Arc::default(),
    })
}

pub fn router(state: std::sync::Arc<AppState>) -> Router {
    Router::new()
        .route("/", get(index))
        .route("/assets/app.css", get(css))
        .route("/assets/app.js", get(javascript))
        .route("/assets/docx-editor.js", get(docx_editor_javascript))
        .route("/assets/odt-editor.js", get(odt_editor_javascript))
        .route("/assets/xlsx-editor.js", get(xlsx_editor_javascript))
        .route("/assets/sheet-formula.js", get(sheet_formula_javascript))
        .route("/assets/sheet-chart.js", get(sheet_chart_javascript))
        .route("/assets/sqlite-viewer.js", get(sqlite_viewer_javascript))
        .route("/assets/motion-thumbs.js", get(motion_thumbs_javascript))
        .route("/assets/photo-upload.js", get(photo_upload_javascript))
        .route("/assets/theme.js", get(theme_javascript))
        .route("/assets/gallery.js", get(gallery_javascript))
        .route("/assets/notes.js", get(notes_javascript))
        .route("/assets/wiki.js", get(wiki_javascript))
        .route("/assets/remotes.js", get(remotes_javascript))
        .route("/assets/viewers.js", get(viewers_javascript))
        .route("/assets/vendor/three/addons/{*file}", get(three_addon))
        .route("/assets/docx-editor.css", get(docx_editor_css))
        .route("/assets/model-viewer.js", get(model_viewer_javascript))
        .route("/assets/dxf-viewer.js", get(dxf_viewer_javascript))
        .route("/assets/vendor/three/three.module.min.js", get(three_module))
        .route(
            "/assets/vendor/three/addons/controls/OrbitControls.js",
            get(three_orbit_controls),
        )
        .route(
            "/assets/vendor/three/addons/loaders/OBJLoader.js",
            get(three_obj_loader),
        )
        .route(
            "/assets/vendor/three/addons/loaders/STLLoader.js",
            get(three_stl_loader),
        )
        .route(
            "/assets/vendor/three/addons/loaders/GLTFLoader.js",
            get(three_gltf_loader),
        )
        .route(
            "/assets/vendor/three/addons/loaders/PLYLoader.js",
            get(three_ply_loader),
        )
        .route(
            "/assets/vendor/three/addons/loaders/3MFLoader.js",
            get(three_3mf_loader),
        )
        .route(
            "/assets/vendor/three/addons/libs/fflate.module.js",
            get(three_fflate),
        )
        .route(
            "/assets/vendor/three/addons/utils/BufferGeometryUtils.js",
            get(three_buffer_geometry_utils),
        )
        .route(
            "/assets/vendor/occt/occt-import-js.js",
            get(occt_import_javascript),
        )
        .route(
            "/assets/vendor/occt/ownnas-occt-worker.js",
            get(occt_worker_javascript),
        )
        .route("/assets/vendor/occt/occt-import-js.wasm", get(occt_wasm))
        .route("/api/health", get(health))
        .route("/api/login", post(login))
        .route("/api/logout", post(logout))
        .route("/api/me", get(me))
        .route("/api/update/check", get(update_check))
        .route("/api/update/status", get(update_status))
        .route("/api/update/apply", post(update_apply))
        .route("/api/password", post(change_password))
        .route("/api/two-factor", get(two_factor_status))
        .route("/api/two-factor/setup", post(two_factor_setup))
        .route("/api/two-factor/enable", post(two_factor_enable))
        .route("/api/two-factor/disable", post(two_factor_disable))
        .route("/api/two-factor/recovery", post(two_factor_recovery))
        .route("/api/users", get(list_users).post(create_managed_user))
        .route("/api/users/password", post(admin_set_password))
        .route("/api/users/admin", post(set_user_admin))
        .route("/api/users/read-only", post(set_user_read_only))
        .route("/api/users/folders", post(set_user_folders))
        .route("/api/users/two-factor-rule", post(set_two_factor_rule))
        .route("/api/users/remove", post(remove_managed_user))
        .route("/.well-known/oauth-protected-resource", get(oauth_resource_metadata).options(oauth_preflight))
        .route("/.well-known/oauth-protected-resource/mcp", get(oauth_resource_metadata).options(oauth_preflight))
        .route("/.well-known/oauth-authorization-server", get(oauth_server_metadata).options(oauth_preflight))
        .route("/.well-known/oauth-authorization-server/mcp", get(oauth_server_metadata).options(oauth_preflight))
        .route("/oauth/register", post(oauth_register).options(oauth_preflight))
        .route("/oauth/authorize", get(oauth_authorize))
        .route("/oauth/token", post(oauth_token).options(oauth_preflight))
        .route("/api/oauth/client", get(oauth_client_info))
        .route("/api/oauth/approve", post(oauth_approve))
        .route("/mcp", post(crate::mcp::handle).get(crate::mcp::events).delete(crate::mcp::not_offered).layer(DefaultBodyLimit::disable()))
        // Big files for agents, by a link a tool gave them (`mcp_links`).
        .route("/mcp/upload/{token}", put(crate::mcp_links::receive).post(crate::mcp_links::receive).layer(DefaultBodyLimit::disable()))
        .route("/mcp/download/{token}", get(crate::mcp_links::send))
        .route("/api/agent-keys", get(list_agent_keys).post(create_agent_key))
        .route("/api/agent-keys/revoke", post(revoke_agent_key))
        .route("/api/agent-keys/log", get(agent_key_log))
        .route("/api/agent-keys/approval", post(set_agent_key_approval))
        .route("/api/agent-keys/settings", post(set_agent_key_settings))
        .route("/api/agent-keys/scopes", post(set_agent_key_scopes))
        .route("/api/agent-keys/folders", post(set_agent_key_folders))
        .route("/api/agent-keys/access", post(agent_key_access))
        .route("/api/agent-keys/rules", post(set_agent_key_rule))
        .route("/api/agent-keys/marks", get(agent_key_marks))
        .route("/api/agent-keys/tools", get(agent_key_tools))
        .route("/api/agent-keys/usage", get(agent_key_usage))
        .route("/api/agent-keys/attention", get(agent_key_attention))
        .route("/api/agent-keys/changes", get(agent_key_changes))
        .route("/api/agent-keys/changes/decide", post(decide_agent_change))
        .route("/api/agent-keys/changes/offer", get(agent_offer_file))
        .route("/api/agent-keys/changes/undo", post(undo_agent_change))
        .route("/api/agent-keys/changes/undo-since", post(undo_agent_changes_since))
        .route("/api/list", get(list))
        .route("/api/meta", get(meta))
        .route("/api/raw", get(raw))
        .route("/api/docx", get(read_docx))
        .route("/api/odt", get(read_odt))
        .route("/api/xlsx", get(read_xlsx))
        .route("/api/sqlite", get(sqlite_overview))
        .route("/api/sqlite/rows", get(sqlite_rows))
        .route("/api/sqlite/query", post(sqlite_query))
        .route("/api/sqlite/value", get(sqlite_value))
        .route("/api/thumb", get(thumb))
        .route("/api/display", get(display_image))
        .route("/api/photo/motion", get(photo_motion))
        .route("/api/photo/motion/video", get(photo_motion_video))
        .route("/api/photo/motion/clip", get(photo_motion_clip))
        .route("/api/gallery/upload/check", post(gallery_upload_check))
        .route("/api/photo/motion/known", post(photo_motion_known))
        .route("/api/audio/info", get(audio_info))
        .route("/api/audio/cover", get(audio_cover))
        .route("/api/music/folder", get(music_folder))
        .route("/api/video/probe", get(video_probe))
        .route("/api/video/stream", get(video_stream))
        .route("/api/subtitles", get(subtitles))
        .route("/api/document", get(document_view))
        .route("/api/document/picture", get(document_picture))
        .route("/api/document/pdf", get(document_pdf))
        .route("/api/djvu/info", get(djvu_info))
        .route("/api/djvu/page", get(djvu_page))
        .route("/api/archive/entry", get(archive_entry))
        .route("/api/archive/list", get(archive_list))
        .route("/api/book/info", get(book_info))
        .route("/api/mail", get(mail_view))
        .route("/api/mbox", get(mailbox_view))
        .route("/api/mail/html", get(mail_html))
        .route("/api/mail/attachment", get(mail_attachment))
        .route("/api/font/info", get(font_info))
        .route("/api/plist", get(plist_view))
        .route("/api/map/tile/{z}/{x}/{y}", get(map_tile))
        .route("/api/book/{book}/{*entry}", get(book_part))
        .route("/api/mkdir", post(mkdir))
        .route("/api/create", post(create_entry))
        .route("/api/write", post(write_entry))
        .route("/api/write-docx", post(write_docx_entry).layer(DefaultBodyLimit::max(36 * 1024 * 1024)))
        .route("/api/write-odt", post(write_odt_entry).layer(DefaultBodyLimit::max(36 * 1024 * 1024)))
        .route("/api/write-xlsx", post(write_xlsx_entry).layer(DefaultBodyLimit::max(files::XLSX_MAX_BYTES + 12 * 1024 * 1024)))
        .route("/api/write-image", post(write_image_entry))
        .route("/api/convert-image", post(convert_image_entry))
        .route("/api/pdf/info", get(pdf_info))
        .route("/api/pdf/extract", post(pdf_extract))
        .route("/api/pdf/split", post(pdf_split))
        .route("/api/pdf/merge", post(pdf_merge))
        .route("/api/pdf/rotate", post(pdf_rotate))
        .route("/api/rename", post(rename))
        .route("/api/upload", post(upload).layer(DefaultBodyLimit::disable()))
        .route("/api/upload/conflicts", post(upload_conflicts))
        .route("/api/upload/same-size", post(upload_same_size))
        .route("/api/upload/duplicates", post(upload_duplicates))
        .route("/api/upload/directories", post(upload_directories))
        .route("/api/entry", axum::routing::delete(delete_entry))
        .route("/api/restore", post(restore_item))
        .route("/api/trash/empty", post(empty_trash))
        .route("/api/trash/summary", get(trash_summary))
        .route("/api/bookmarks", get(list_bookmarks).post(add_bookmark).delete(remove_bookmark))
        .route("/api/recent", get(list_recent).post(touch_recent))
        .route("/api/due", get(list_due))
        .route("/api/related", get(list_related))
        .route("/api/search", get(search))
        .route("/api/usage", get(folder_usage))
        .route("/api/hash", get(file_hash))
        .route("/api/duplicates", get(find_duplicates))
        .route("/api/near-duplicates", get(find_near_duplicates))
        .route("/api/drives", get(list_drives))
        .route("/api/remotes", get(remotes_overview))
        .route("/api/remotes/list", get(remote_list))
        .route("/api/remotes/file", get(remote_file))
        .route("/api/remotes/access", post(remote_access))
        .route("/api/remotes/settings", post(remote_settings))
        .route("/api/remotes/google-drive", post(connect_google_drive))
        .route("/api/remotes/transfer", post(remote_transfer))
        .route("/api/remotes/transfers", get(remote_transfers))
        .route("/api/remotes/transfers/stop", post(remote_transfer_stop))
        .route("/api/remotes/mkdir", post(remote_mkdir))
        .route("/api/remotes/rename", post(remote_rename))
        .route("/api/remotes/delete", post(remote_delete))
        .route("/api/cleanup/large", get(cleanup_large))
        .route("/api/cleanup/empty", get(cleanup_empty))
        .route("/api/cleanup/dates", get(cleanup_dates).post(cleanup_fix_dates))
        .route("/api/cleanup/compare", get(cleanup_compare))
        .route("/api/activity", get(activity))
        .route("/api/zip", get(zip_folder))
        .route("/api/download", post(download_selection))
        .route("/api/compress", post(compress_entries))
        .route("/api/extract", post(extract_archive))
        .route("/api/move", post(move_item))
        .route("/api/undo-move", post(undo_move_item))
        .route("/api/copy", post(copy_item))
        .route("/api/duplicate", post(duplicate_item))
        .route("/api/folder-appearance", get(get_folder_appearance).post(set_folder_appearance))
        .route("/api/folder-note", get(ask_routes::get_note).post(ask_routes::set_note))
        .route("/api/folder-note/suggest", get(ask_routes::suggest))
        .route("/api/ask", get(ask_routes::ask))
        .route("/api/search/meaning", get(ask_routes::search_meaning))
        .route("/api/history", get(history_routes::history))
        .route("/api/history/settings", post(history_routes::set_history))
        .route("/api/history/snapshot", post(history_routes::snapshot_now))
        .route("/api/history/changes", get(history_routes::history_changes))
        .route("/api/history/list", get(history_routes::history_list))
        .route("/api/history/file", get(history_routes::history_file))
        .route("/api/history/restore", post(history_routes::history_restore))
        .route("/api/ask/settings", get(ask_routes::settings).post(ask_routes::set_settings))
        .route("/api/protect", post(set_protection))
        .route("/api/annotations", get(get_annotations).post(ack_annotations))
        .route("/api/tags", post(add_tag).delete(remove_tag))
        .route("/api/tags/all", get(all_tags))
        .route("/api/gallery/status", get(gallery_status))
        .route("/api/gallery/details", get(photo_details))
        .route("/api/gallery/rescan", post(gallery_rescan))
        .route("/api/gallery/timeline", get(gallery_timeline))
        .route("/api/gallery/days", get(gallery_days))
        .route("/api/gallery/places", get(gallery_places))
        .route("/api/gallery/places/items", get(gallery_place_items))
        .route("/api/gallery/memories", get(gallery_memories))
        .route("/api/ml", get(ml_status).post(set_ml_settings))
        .route("/api/backup", get(backup_config).post(set_backup_config))
        .route("/api/backup/upload", post(backup_upload).layer(DefaultBodyLimit::disable()))
        .route("/api/backup/has", get(backup_has))
        .route("/api/images/resize", post(resize_images))
        .route("/api/nas-backup", get(nas_backup_status))
        .route("/api/nas-backup/config", post(set_nas_backup_config))
        .route("/api/nas-backup/remove", post(remove_nas_backup_destination))
        .route("/api/nas-backup/password", post(reveal_nas_backup_password))
        .route("/api/nas-backup/run", post(run_nas_backup))
        .route("/api/nas-backup/verify", post(verify_nas_backup))
        .route("/api/nas-backup/stop", post(stop_nas_backup))
        .route("/api/nas-backup/tidy", post(tidy_nas_backup))
        .route("/api/nas-backup/snapshots", get(nas_backup_snapshots))
        .route("/api/nas-backup/browse", get(browse_nas_backup))
        .route("/api/nas-backup/restore", post(restore_nas_backup))
        .route("/api/nas-backup/ssh-key", post(create_nas_backup_ssh_key))
        .route("/api/storage", get(storage_status))
        .route("/api/storage/measure", post(measure_storage))
        .route("/api/index", get(index_status))
        .route("/api/helpers", get(helper_programs))
        .route("/api/versions", get(list_versions))
        .route("/api/system", get(health_report))
        .route("/api/system/alerts", get(health_alerts))
        .route("/api/system/database/checkpoint", post(database_checkpoint))
        .route("/api/system/database/compact", post(database_compact))
        .route("/api/duplicates/trash", post(trash_duplicates))
        .route("/api/versions/file", get(version_file))
        .route("/api/versions/compare", get(compare_versions))
        .route("/api/versions/restore", post(restore_version))
        .route("/api/versions/delete", post(delete_version))
        .route("/api/index/reindex", post(reindex))
        .route("/api/videos/convert", post(convert_video))
        .route("/api/videos/job", get(video_job).delete(cancel_video_job))
        .route("/api/backup/blocked", get(blocked_backups).post(block_backups).delete(unblock_backup))
        .route("/api/backup/blocked/preview", get(blocked_preview))
        .route("/api/ml/forget-faces", post(forget_faces))
        .route("/api/gallery/search", get(gallery_search))
        .route("/api/gallery/similar", get(gallery_similar).post(gallery_similar).layer(DefaultBodyLimit::max(60 * 1024 * 1024)))
        .route("/api/people", get(list_people).post(change_person))
        .route("/api/people/photos", get(person_photos))
        .route("/api/faces/move", post(move_faces))
        .route("/api/faces/crop", get(face_crop))
        .route("/api/faces/in", get(faces_in_photo))
        .route("/api/gallery/settings", get(gallery_settings).post(set_gallery_settings))
        .route("/api/gallery/hidden", get(gallery_hidden).post(set_gallery_hidden).layer(DefaultBodyLimit::max(8 * 1024 * 1024)))
        .route("/api/gallery/low-quality", get(gallery_low_quality).post(set_gallery_low_quality).layer(DefaultBodyLimit::max(8 * 1024 * 1024)))
        .route("/api/gallery/dates", post(set_gallery_dates).layer(DefaultBodyLimit::max(8 * 1024 * 1024)))
        .route("/api/gallery/tag", get(gallery_tag))
        .route("/api/albums", get(get_album).post(create_album).patch(update_album).delete(delete_album))
        .route("/api/albums/tree", get(album_tree))
        .route("/api/workspaces", get(list_workspaces).post(create_workspace).patch(update_workspace).delete(delete_workspace))
        .route("/api/workspaces/items", post(workspace_items).layer(DefaultBodyLimit::max(8 * 1024 * 1024)))
        .route("/api/workspaces/membership", post(workspace_membership).layer(DefaultBodyLimit::max(8 * 1024 * 1024)))
        .route("/api/workspaces/folders", post(workspace_folders_change))
        .route("/api/sort-folder", post(sort_folder).layer(DefaultBodyLimit::max(1024 * 1024)))
        .route("/api/rename-many", post(rename_many).layer(DefaultBodyLimit::max(16 * 1024 * 1024)))
        .route("/api/sort-folder/undo", post(sort_folder_undo).layer(DefaultBodyLimit::max(32 * 1024 * 1024)))
        .route("/api/wiki", get(wiki_routes::pages).post(wiki_routes::create))
        .route("/api/wiki/page", get(wiki_routes::page))
        .route("/api/wiki/move", post(wiki_routes::move_to))
        .route("/api/wiki/search", get(wiki_routes::search))
        .route("/api/notes", get(list_notes).post(create_note))
        .route("/api/notes/tick", post(tick_note))
        .route("/api/notes/meta", post(note_meta))
        .route("/api/notes/archive", post(archive_note))
        .route("/api/notes/daily", post(daily_note))
        .route("/api/notes/folder", post(set_notes_folder))
        .route("/api/workspaces/folder-membership", post(workspace_folder_membership))
        .route("/api/albums/items", post(album_items).layer(DefaultBodyLimit::max(8 * 1024 * 1024)))
        .route("/api/tags/bulk", post(bulk_tags))
        .route("/api/comments", post(add_comment).delete(remove_comment))
        .route("/manifest.webmanifest", get(manifest))
        .route("/assets/icons/icon-192.png", get(|| async { png(ICON_192) }))
        .route("/assets/icons/icon-512.png", get(|| async { png(ICON_512) }))
        .route("/assets/icons/icon-180.png", get(|| async { png(ICON_180) }))
        .route("/terminal", get(terminal_page))
        .route("/assets/terminal.js", get(terminal_javascript))
        .route("/assets/terminal-panel.js", get(terminal_panel_javascript))
        .route("/assets/nas-backup.js", get(nas_backup_javascript))
        .route("/assets/agent-keys.js", get(agent_keys_javascript))
        .route("/assets/music.js", get(music_javascript))
        .route("/assets/terminal.css", get(terminal_css))
        .route("/assets/vendor/xterm/xterm.mjs", get(xterm_module))
        .route("/assets/vendor/xterm/addon-fit.mjs", get(xterm_fit_module))
        .route("/assets/vendor/xterm/xterm.css", get(xterm_css))
        .route("/api/terminal/config", get(terminal_config).post(set_terminal_config))
        .route("/api/terminal/unlock", post(terminal_unlock))
        .route("/api/terminal/lock", post(terminal_lock))
        .route("/api/terminals", get(list_terminals).post(open_terminal).delete(close_terminal))
        .route("/api/terminals/ws", get(terminal_socket))
        .route("/api/terminals/seen", post(terminal_seen))
        .route("/api/terminals/rename", post(rename_terminal))
        .route("/api/terminals/cwd", get(terminal_cwd))
        .route("/api/terminals/paths", post(terminal_paths))
        .route(
            "/api/terminals/upload",
            post(terminal_upload).layer(DefaultBodyLimit::disable()),
        )
        .route("/api/terminals/changes", get(terminal_changes))
        .route("/api/terminals/diff", get(terminal_diff))
        .route("/api/agents/stream", get(agent_stream))
        .route("/api/agents/integrations", get(agent_integrations).post(set_agent_integration))
        .route("/api/agents/found", get(agents_found))
        .route("/api/agents/launchers", get(agent_launchers).post(set_agent_launchers))
        .route("/api/sync/tree", get(sync_tree))
        .route(
            "/api/sync/file",
            get(sync_download)
                .put(sync_upload)
                .layer(DefaultBodyLimit::disable()),
        )
        .route("/api/sync/flush", post(sync_flush))
        .route("/api/sync/mkdir", post(sync_mkdir))
        .route("/api/sync/delete", post(sync_delete))
        .route("/api/sync/changes", get(sync_changes))
        .layer(axum::middleware::from_fn_with_state(state.clone(), note_changes))
        .layer(axum::middleware::from_fn_with_state(state.clone(), read_only_accounts))
        .layer(axum::middleware::from_fn_with_state(state.clone(), two_factor_outside))
        .layer(axum::middleware::from_fn_with_state(state.clone(), folder_limits))
        .layer(axum::middleware::from_fn_with_state(state.clone(), strict_transport))
        .with_state(state)
}

/// Requests that may add, move, or remove files have the search index look for changes (it
/// waits a moment, so a burst of them is one look, and only reads folders that changed).
async fn note_changes(
    State(state): State<std::sync::Arc<AppState>>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    const QUIET: [&str; 11] = [
        "/api/login", "/api/logout", "/api/terminals", "/api/index", "/api/ml", "/api/gallery", "/api/albums", "/api/storage", "/api/agent",
        "/api/folder-note", "/api/ask",
    ];
    let path = request.uri().path();
    let changes = request.method() != axum::http::Method::GET
        && request.method() != axum::http::Method::HEAD
        && path.starts_with("/api/")
        && !QUIET.iter().any(|quiet| path.starts_with(quiet));
    let response = next.run(request).await;
    if changes && response.status().is_success() {
        state.file_index.changed();
    }
    response
}

pub async fn serve(state: std::sync::Arc<AppState>, addr: &str, open_browser: bool) -> Result<(), String> {
    let shutdown_state = state.clone();
    serve_with_shutdown(state, addr, open_browser, None, async move { shutdown_state.restart_notify.notified().await }).await
}

/// Serve HTTPS directly using a supplied PEM certificate chain and private key.
pub async fn serve_https(
    state: std::sync::Arc<AppState>,
    addr: &str,
    open_browser: bool,
    cert: &std::path::Path,
    key: &std::path::Path,
) -> Result<(), String> {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let config = axum_server::tls_rustls::RustlsConfig::from_pem_file(cert, key)
        .await
        .map_err(|err| format!("Could not load HTTPS certificate/key: {err}"))?;
    let listener = std::net::TcpListener::bind(addr)
        .map_err(|err| format!("Could not listen on {addr}: {err}"))?;
    listener.set_nonblocking(true).map_err(|err| err.to_string())?;
    let bound = listener.local_addr().map_err(|err| err.to_string())?;
    print_banner(&state, bound, "https");
    if open_browser {
        open_url(&format!("https://127.0.0.1:{}", bound.port()));
    }
    start_agent_services(state.clone()).await;
    crate::mcp_offers::start_expiring(state.clone());
    let handle = axum_server::Handle::new();
    let shutdown_handle = handle.clone();
    let shutdown_state = state.clone();
    let shutdown = tokio::spawn(async move {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {},
            _ = shutdown_state.restart_notify.notified() => {},
        }
        shutdown_handle.graceful_shutdown(Some(CLOSING_TIME));
    });
    let result = axum_server::from_tcp_rustls(listener, config)
        .map_err(|err| err.to_string())?
        .handle(handle)
        .serve(router(state).into_make_service_with_connect_info::<SocketAddr>())
        .await
        .map_err(|err| format!("HTTPS server stopped: {err}"));
    shutdown.abort();
    result
}

/// How long a server that is stopping waits for its open connections to finish.
const CLOSING_TIME: Duration = Duration::from_secs(5);

/// Start the HTTP server and optionally report the bound address before serving.
///
/// The Android bridge uses this variant so Java can wait until the loopback
/// listener is ready before loading the WebView. Desktop callers should use
/// `serve`, which keeps the original Ctrl+C-driven lifecycle.
pub async fn serve_with_shutdown<F>(
    state: std::sync::Arc<AppState>,
    addr: &str,
    open_browser: bool,
    ready: Option<std::sync::mpsc::Sender<Result<SocketAddr, String>>>,
    shutdown: F,
) -> Result<(), String>
where
    F: Future<Output = ()> + Send + 'static,
{
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .map_err(|_| {
            let error = format!("Could not listen on {addr}. The port may already be in use.");
            if let Some(sender) = &ready {
                let _ = sender.send(Err(error.clone()));
            }
            error
        })?;
    let bound = listener
        .local_addr()
        .map_err(|_| {
            let error = "Could not read the listen address".to_string();
            if let Some(sender) = &ready {
                let _ = sender.send(Err(error.clone()));
            }
            error
        })?;
    if let Some(sender) = ready {
        let _ = sender.send(Ok(bound));
    }
    print_banner(&state, bound, "http");
    start_agent_services(state.clone()).await;
    crate::mcp_offers::start_expiring(state.clone());
    if open_browser {
        let url = format!("http://127.0.0.1:{}", bound.port());
        open_url(&url);
    }
    let app = router(state).into_make_service_with_connect_info::<SocketAddr>();
    let (stopping, stopped) = tokio::sync::oneshot::channel::<()>();
    let serving = axum::serve(listener, app)
        .with_graceful_shutdown(async move {
            shutdown.await;
            let _ = stopping.send(());
        })
        .into_future();
    // A graceful shutdown waits for every open connection, and some never end (an agent
    // listening on /mcp, a stalled download): the server then no longer listened but never
    // exited, and systemd did not start the updated binary.
    let out_of_time = async move {
        if stopped.await.is_err() {
            std::future::pending::<()>().await;
        }
        tokio::time::sleep(CLOSING_TIME).await;
    };
    tokio::select! {
        result = serving => result.map_err(|_| "The server stopped because of a network error".to_string()),
        _ = out_of_time => Ok(()),
    }
}

/// A path as people write it: Windows' long-path prefix (`\\?\`) left off.
fn shown_path(path: &std::path::Path) -> String {
    let text = path.display().to_string();
    if let Some(share) = text.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{share}")
    } else {
        text.strip_prefix(r"\\?\").map_or(text.clone(), str::to_string)
    }
}

fn print_banner(state: &AppState, bound: SocketAddr, scheme: &str) {
    let local = match bound.ip() {
        std::net::IpAddr::V4(ip) if ip.is_unspecified() => format!("{scheme}://127.0.0.1:{}", bound.port()),
        std::net::IpAddr::V6(ip) if ip.is_unspecified() => format!("{scheme}://[::1]:{}", bound.port()),
        _ => format!("{scheme}://{bound}"),
    };
    println!("OwnNAS is listening on {scheme}://{bound}");
    println!("On this machine: {local}");
    println!("Sharing: {}", shown_path(&state.root));
    println!("Database: {}", shown_path(&state.db_path));
    if state.readonly {
        println!("Mode: read-only");
    }
    if state.ffmpeg {
        println!("Video thumbnails: ffmpeg");
    } else {
        println!("Video thumbnails: install ffmpeg and restart OwnNAS to enable them");
    }
    if state.ocr {
        println!("Image OCR search: tesseract");
    } else {
        println!("Image OCR search: install tesseract and restart OwnNAS to enable it");
    }
    if crate::content_index::pdftotext_available() {
        println!("PDF text search: pdftotext");
    } else {
        println!("PDF text search: built-in extractor (install poppler/pdftotext for better PDF search)");
    }
    println!("Use the VPN address of this computer from other devices. Press Ctrl+C to stop.");
}

fn open_url(url: &str) {
    let result = {
        #[cfg(target_os = "windows")]
        {
            std::process::Command::new("cmd")
                .args(["/C", "start", "", url])
                .spawn()
        }
        #[cfg(target_os = "macos")]
        {
            std::process::Command::new("open").arg(url).spawn()
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            std::process::Command::new("xdg-open").arg(url).spawn()
        }
    };
    if let Err(err) = result {
        eprintln!("Could not open a browser: {err}");
    }
}

pub(crate) struct ApiError {
    status: StatusCode,
    body: serde_json::Value,
}

impl ApiError {
    fn new(status: StatusCode, message: impl Into<String>) -> Self {
        Self {
            status,
            body: json!({ "error": message.into() }),
        }
    }

    fn conflict(existing: files::ExistingFile) -> Self {
        Self {
            status: StatusCode::CONFLICT,
            body: json!({
                "error": "An item with that name already exists",
                "exists": true,
                "dir": existing.dir,
                "modified": existing.modified,
                "size": existing.size,
            }),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.status, Json(self.body)).into_response()
    }
}

impl From<FileError> for ApiError {
    fn from(err: FileError) -> Self {
        match err {
            FileError::Forbidden => ApiError::new(StatusCode::FORBIDDEN, "That path is outside the shared folder"),
            FileError::NotFound => ApiError::new(StatusCode::NOT_FOUND, "Not found"),
            FileError::NotADirectory => ApiError::new(StatusCode::BAD_REQUEST, "That path is not a folder"),
            FileError::IsADirectory => ApiError::new(StatusCode::BAD_REQUEST, "That path is a folder"),
            FileError::AlreadyExists => {
                ApiError::new(StatusCode::CONFLICT, "An item with that name already exists")
            }
            FileError::InvalidName => ApiError::new(StatusCode::BAD_REQUEST, "That name is not allowed"),
            FileError::Cancelled => ApiError::new(StatusCode::BAD_REQUEST, "Cancelled"),
            FileError::Rejected(message) => ApiError::new(StatusCode::BAD_REQUEST, message),
            FileError::Changed => ApiError::new(StatusCode::CONFLICT, "This file was changed somewhere else after you opened it, so it was not saved over. Copy your changes, open the file again, and make them there."),
            FileError::Io(message) => ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, message),
        }
    }
}

/// Sets a cancel flag when the HTTP handler is dropped (client abort / disconnect).
struct CancelOnDrop(files::CancelFlag);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

#[derive(Deserialize)]
struct LoginBody {
    username: String,
    password: String,
    /// Native clients ask for the session token in the response body and send it back as
    /// `Authorization: Bearer <token>` instead of a cookie.
    #[serde(default)]
    token: bool,
    /// The authenticator app's six digits, or a recovery code, for accounts with two-factor
    /// sign-in. Without it such an account is told to send one (`"twoFactor": true`).
    #[serde(default)]
    code: Option<String>,
}

#[derive(Deserialize)]
struct PasswordBody {
    current: String,
    new: String,
}

#[derive(Deserialize)]
struct PathQuery {
    path: Option<String>,
    download: Option<String>,
    hidden: Option<String>,
    slow: Option<String>,
    /// For a folder's size: count every file on disk now (and refresh the index from it).
    full: Option<String>,
    /// For a listing: everything in the folder, not only its first `files::MAX_LIST` items.
    all: Option<String>,
    /// For a listing: only the item by this name.
    name: Option<String>,
}

#[derive(Deserialize)]
struct UploadQuery {
    path: Option<String>,
    conflict: Option<String>,
    /// The upload's modification time in seconds, compared by "archive older".
    modified: Option<i64>,
    /// The upload's modification time in milliseconds since the Unix epoch, given to the saved file.
    mtime: Option<i64>,
}

#[derive(Deserialize)]
struct ConflictBody {
    path: Option<String>,
    names: Vec<String>,
}

#[derive(Deserialize)]
struct UploadDirectoriesBody {
    path: Option<String>,
    names: Vec<String>,
}

#[derive(Deserialize)]
struct NameBody {
    path: Option<String>,
    name: String,
    /// For a new folder: what it holds (`folder_notes`).
    #[serde(default)]
    description: Option<String>,
}

#[derive(Deserialize)]
struct CreateBody {
    path: Option<String>,
    name: String,
    kind: String,
}

#[derive(Deserialize)]
struct WriteBody {
    path: String,
    content: String,
    /// The character set the file was opened in, when not UTF-8 (as the preview named it).
    #[serde(default)]
    encoding: Option<String>,
    /// The SHA-256 of the file as it was opened (as the preview gave it): not saved over a
    /// newer file.
    #[serde(default)]
    expected_hash: Option<String>,
}

#[derive(Deserialize)]
struct WriteImageBody {
    path: String,
    /// Base64-encoded image bytes (optionally data-URL prefixed).
    data: String,
}

#[derive(Deserialize)]
struct ConvertImageBody {
    path: String,
    /// Target format: jpeg, png, webp, gif, bmp, tiff
    format: String,
}

#[derive(Deserialize)]
struct PdfExtractBody {
    path: String,
    /// Page list like "1,3,5-8"
    pages: String,
    /// "combined" (one PDF) or "separate" (one file per page)
    mode: String,
}

#[derive(Deserialize)]
struct PdfPathBody {
    path: String,
}

#[derive(Deserialize)]
struct PdfMergeBody {
    paths: Vec<String>,
}

#[derive(Deserialize)]
struct PdfRotateBody {
    path: String,
    /// Empty = all pages. Otherwise "1,3,5-8".
    pages: Option<String>,
    /// 90, 180, or 270 (clockwise).
    degrees: i64,
}

#[derive(Deserialize)]
struct RenameBody {
    path: String,
    name: String,
}

#[derive(Deserialize)]
struct BulkTagsBody {
    paths: Vec<String>,
    tag: String,
    /// "add" (default) or "remove"
    action: Option<String>,
}

fn flag(value: &Option<String>) -> bool {
    matches!(value.as_deref(), Some("1") | Some("true") | Some("yes"))
}

fn rel_of(value: &Option<String>) -> String {
    value.clone().unwrap_or_default()
}

fn check_csrf(headers: &HeaderMap) -> Result<(), ApiError> {
    // Browsers never attach a bearer token on their own, so it cannot be forged cross-site.
    if bearer_token(headers).is_some() {
        return Ok(());
    }
    match headers.get("x-ownnas").and_then(|v| v.to_str().ok()) {
        Some("1") => Ok(()),
        _ => Err(ApiError::new(StatusCode::FORBIDDEN, "Missing request header")),
    }
}

pub(crate) fn bearer_token(headers: &HeaderMap) -> Option<String> {
    let raw = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let token = raw.strip_prefix("Bearer ")?.trim();
    (!token.is_empty()).then(|| token.to_string())
}

fn session_token(headers: &HeaderMap) -> Option<String> {
    if let Some(token) = bearer_token(headers) {
        return Some(token);
    }
    let raw = headers.get(header::COOKIE)?.to_str().ok()?;
    auth::read_cookie(raw, COOKIE_NAME)
}

fn require_user(state: &AppState, headers: &HeaderMap) -> Result<(User, String), ApiError> {
    let token = session_token(headers)
        .ok_or_else(|| ApiError::new(StatusCode::UNAUTHORIZED, "Sign in required"))?;
    let key = auth::token_hash(&token);
    if let Some((user, _)) = state.sessions.lock().unwrap_or_else(|err| err.into_inner()).get(&key).filter(|(_, seen)| seen.elapsed() < SESSION_RECHECK) {
        return Ok((user.clone(), token));
    }
    let user = state
        .db
        .lock()
        .unwrap_or_else(|err| err.into_inner())
        .pipe(|conn| db::user_for_token(&conn, &token))
        .map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?
        .ok_or_else(|| ApiError::new(StatusCode::UNAUTHORIZED, "Sign in required"))?;
    let mut sessions = state.sessions.lock().unwrap_or_else(|err| err.into_inner());
    sessions.retain(|_, (_, seen)| seen.elapsed() < SESSION_RECHECK);
    sessions.insert(key, (user.clone(), std::time::Instant::now()));
    Ok((user, token))
}

/// How long a session found in the database is taken as still valid without asking again.
const SESSION_RECHECK: std::time::Duration = std::time::Duration::from_secs(30);

/// After a sign-out or a change to accounts: every session is looked up again.
fn forget_sessions(state: &AppState) {
    state.sessions.lock().unwrap_or_else(|err| err.into_inner()).clear();
}

trait Pipe: Sized {
    fn pipe<T>(self, f: impl FnOnce(Self) -> T) -> T {
        f(self)
    }
}
impl<T> Pipe for T {}

fn require_write(state: &AppState) -> Result<(), ApiError> {
    if state.readonly {
        Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "This OwnNAS server is read-only",
        ))
    } else {
        Ok(())
    }
}

fn require_admin(user: &User) -> Result<(), ApiError> {
    if user.is_admin {
        Ok(())
    } else {
        Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "Administrator access required",
        ))
    }
}

/// For a password asked again of a signed-in user (`scope:username`).
fn login_allowed(gate: &mut AttemptGate, key: &str) -> bool {
    gate.scoped.wait(&key.trim().to_ascii_lowercase(), Instant::now()).is_none()
}

fn login_failed(gate: &mut AttemptGate, key: &str) {
    gate.scoped.failed(&key.trim().to_ascii_lowercase(), Instant::now());
}

fn login_succeeded(gate: &mut AttemptGate, key: &str) {
    gate.scoped.succeeded(&key.trim().to_ascii_lowercase());
}

/// The address of whoever is asking (through a trusted proxy, the client's).
fn client_ip(state: &AppState, headers: &HeaderMap, peer: &Peer) -> Option<std::net::IpAddr> {
    crate::guard::client_ip(peer.0, headers, &state.trusted_proxies)
}

/// Whether the request came over HTTPS: to OwnNAS itself, or to a trusted proxy.
fn over_https(state: &AppState, headers: &HeaderMap, peer: &Peer) -> bool {
    state.https || crate::guard::forwarded_https(peer.0, headers, &state.trusted_proxies)
}

/// The session cookie is `Secure` when asked to be, and whenever the request came over HTTPS.
fn secure_cookie(state: &AppState, headers: &HeaderMap, peer: &Peer) -> bool {
    state.secure_cookie || over_https(state, headers, peer)
}

/// A password checked off the async threads, a few at a time.
async fn verify_password_slowly(state: &AppState, password: &str, hash: Option<&str>) -> bool {
    let _permit = state.verifying.acquire().await;
    let (password, hash) = (password.to_string(), hash.map(str::to_string));
    tokio::task::spawn_blocking(move || match hash {
        Some(hash) => auth::verify_password(&password, &hash),
        // No such account: the same work, so how long it takes does not tell.
        None => {
            auth::verify_password(&password, &auth::DUMMY_HASH);
            false
        }
    })
    .await
    .unwrap_or(false)
}

/// HTTPS is remembered for a year (`Strict-Transport-Security`) when the request came over it.
async fn strict_transport(
    State(state): State<std::sync::Arc<AppState>>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let peer = Peer(request.extensions().get::<axum::extract::ConnectInfo<SocketAddr>>().map(|info| info.0));
    let https = over_https(&state, request.headers(), &peer);
    let mut response = next.run(request).await;
    if https {
        response.headers_mut().insert(header::STRICT_TRANSPORT_SECURITY, header::HeaderValue::from_static("max-age=31536000"));
    }
    response
}

async fn index() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (header::CACHE_CONTROL, "no-cache"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::X_FRAME_OPTIONS, "SAMEORIGIN"),
            (
                header::CONTENT_SECURITY_POLICY,
                "default-src 'self'; img-src 'self' blob:; media-src 'self'; frame-src 'self'; style-src 'self'; script-src 'self' 'wasm-unsafe-eval'; worker-src 'self'; base-uri 'none'; form-action 'self'",
            ),
            (header::REFERRER_POLICY, "no-referrer"),
        ],
        INDEX_HTML,
    )
}

async fn css() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "text/css; charset=utf-8"),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        APP_CSS,
    )
}

async fn javascript() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "text/javascript; charset=utf-8"),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        APP_JS,
    )
}

fn module_javascript(body: &'static str) -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "text/javascript; charset=utf-8"),
            (header::CACHE_CONTROL, "public, max-age=86400"),
        ],
        body,
    )
}

fn app_module_javascript(body: &'static str) -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "text/javascript; charset=utf-8"),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        body,
    )
}

async fn docx_editor_css() -> impl IntoResponse {
    ([(header::CONTENT_TYPE, "text/css; charset=utf-8"), (header::CACHE_CONTROL, "no-cache")], DOCX_EDITOR_CSS)
}

async fn docx_editor_javascript() -> impl IntoResponse {
    app_module_javascript(DOCX_EDITOR_JS)
}

async fn odt_editor_javascript() -> impl IntoResponse {
    app_module_javascript(ODT_EDITOR_JS)
}

async fn xlsx_editor_javascript() -> impl IntoResponse {
    app_module_javascript(XLSX_EDITOR_JS)
}

async fn sheet_formula_javascript() -> impl IntoResponse {
    app_module_javascript(SHEET_FORMULA_JS)
}

async fn sheet_chart_javascript() -> impl IntoResponse {
    app_module_javascript(SHEET_CHART_JS)
}

async fn music_javascript() -> impl IntoResponse {
    app_module_javascript(MUSIC_JS)
}

async fn agent_keys_javascript() -> impl IntoResponse {
    app_module_javascript(AGENT_KEYS_JS)
}

async fn nas_backup_javascript() -> impl IntoResponse {
    app_module_javascript(NAS_BACKUP_JS)
}

async fn photo_upload_javascript() -> impl IntoResponse {
    app_module_javascript(PHOTO_UPLOAD_JS)
}

async fn motion_thumbs_javascript() -> impl IntoResponse {
    app_module_javascript(MOTION_THUMBS_JS)
}

async fn sqlite_viewer_javascript() -> impl IntoResponse {
    app_module_javascript(SQLITE_VIEWER_JS)
}

async fn theme_javascript() -> impl IntoResponse {
    app_module_javascript(THEME_JS)
}

async fn gallery_javascript() -> impl IntoResponse {
    app_module_javascript(GALLERY_JS)
}

async fn notes_javascript() -> impl IntoResponse {
    app_module_javascript(NOTES_JS)
}

async fn wiki_javascript() -> impl IntoResponse {
    app_module_javascript(WIKI_JS)
}

async fn remotes_javascript() -> impl IntoResponse {
    app_module_javascript(REMOTES_JS)
}

async fn viewers_javascript() -> impl IntoResponse {
    app_module_javascript(VIEWERS_JS)
}

async fn model_viewer_javascript() -> impl IntoResponse {
    app_module_javascript(MODEL_VIEWER_JS)
}
async fn dxf_viewer_javascript() -> impl IntoResponse {
    app_module_javascript(DXF_VIEWER_JS)
}
async fn three_module() -> impl IntoResponse {
    module_javascript(THREE_MODULE_JS)
}
async fn three_orbit_controls() -> impl IntoResponse {
    module_javascript(THREE_ORBIT_CONTROLS_JS)
}
async fn three_addon(axum::extract::Path(file): axum::extract::Path<String>) -> Response {
    match THREE_ADDONS.iter().find(|(name, _)| *name == file) {
        Some((_, body)) => module_javascript(body).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn three_obj_loader() -> impl IntoResponse {
    module_javascript(THREE_OBJ_LOADER_JS)
}
async fn three_stl_loader() -> impl IntoResponse {
    module_javascript(THREE_STL_LOADER_JS)
}
async fn three_gltf_loader() -> impl IntoResponse {
    module_javascript(THREE_GLTF_LOADER_JS)
}
async fn three_ply_loader() -> impl IntoResponse {
    module_javascript(THREE_PLY_LOADER_JS)
}
async fn three_3mf_loader() -> impl IntoResponse {
    module_javascript(THREE_3MF_LOADER_JS)
}
async fn three_fflate() -> impl IntoResponse {
    module_javascript(THREE_FFLATE_JS)
}
async fn three_buffer_geometry_utils() -> impl IntoResponse {
    module_javascript(THREE_BUFFER_GEOMETRY_UTILS_JS)
}
async fn occt_import_javascript() -> impl IntoResponse {
    module_javascript(OCCT_IMPORT_JS)
}
async fn occt_worker_javascript() -> impl IntoResponse {
    app_module_javascript(OCCT_WORKER_JS)
}
async fn occt_wasm() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "application/wasm"),
            (header::CACHE_CONTROL, "public, max-age=86400"),
        ],
        OCCT_WASM,
    )
}

async fn health() -> impl IntoResponse {
    Json(json!({ "ok": true }))
}

async fn login(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    peer: Peer,
    Json(body): Json<LoginBody>,
) -> Result<Response, ApiError> {
    check_csrf(&headers)?;
    let client = client_ip(&state, &headers, &peer).map(|ip| ip.to_string()).unwrap_or_default();
    let account = body.username.trim().to_ascii_lowercase();
    {
        let now = Instant::now();
        let mut gate = state.attempts.lock().unwrap_or_else(|err| err.into_inner());
        let wait = [gate.clients.wait(&client, now), gate.accounts.wait(&account, now)].into_iter().flatten().max();
        if let Some(wait) = wait {
            let mut response = ApiError::new(
                StatusCode::TOO_MANY_REQUESTS,
                format!("Too many wrong sign-ins. Try again in {}.", crate::guard::wait_text(wait)),
            )
            .into_response();
            if let Ok(value) = header::HeaderValue::from_str(&wait.as_secs().max(1).to_string()) {
                response.headers_mut().insert(header::RETRY_AFTER, value);
            }
            return Ok(response);
        }
    }
    let user = {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        db::find_user(&conn, &body.username)
            .map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?
    };
    let valid = verify_password_slowly(&state, &body.password, user.as_ref().map(|user| user.password_hash.as_str())).await;
    let failed = |state: &AppState| {
        let now = Instant::now();
        let mut gate = state.attempts.lock().unwrap_or_else(|err| err.into_inner());
        gate.clients.failed(&client, now);
        gate.accounts.failed(&account, now);
    };
    if !valid {
        failed(&state);
        if let Some(user) = &user {
            let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
            let _ = db::log_event(&conn, Some(user.id), &user.username, "sign-in-failed", &client);
        }
        return Err(ApiError::new(
            StatusCode::UNAUTHORIZED,
            "Invalid username or password",
        ));
    }
    let user = user.unwrap();
    // An account that must use two-factor sign-in but has not turned it on can sign in only from
    // the local network or VPN, where it can turn it on: from outside, the password is not enough.
    if must_turn_on_two_factor(&state, &user) && !client_ip(&state, &headers, &peer).is_some_and(local_network) {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        let _ = db::log_event(&conn, Some(user.id), &user.username, "sign-in-refused", &format!("{client} (needs two-factor sign-in)"));
        return Err(ApiError::new(StatusCode::FORBIDDEN, TWO_FACTOR_NEEDED));
    }
    // The password is right; an account with two-factor sign-in also needs a code.
    let second = {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        db::two_factor(&conn, user.id)
    };
    if let Some(secret) = &second.secret {
        let code = body.code.as_deref().map(str::trim).unwrap_or_default();
        if code.is_empty() {
            return Err(ApiError {
                status: StatusCode::UNAUTHORIZED,
                body: json!({ "error": "Enter the 6-digit code from your authenticator app", "twoFactor": true }),
            });
        }
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        let accepted = match crate::totp::check(secret, code, db::now_secs(), second.used_step) {
            Some(step) => {
                db::set_two_factor_used(&conn, user.id, step);
                true
            }
            None => crate::totp::normalize_recovery(code).is_some_and(|code| {
                let used = db::use_recovery_code(&conn, user.id, &auth::token_hash(&code));
                if used {
                    let _ = db::log_event(&conn, Some(user.id), &user.username, "recovery-code-used", &client);
                }
                used
            }),
        };
        if !accepted {
            let _ = db::log_event(&conn, Some(user.id), &user.username, "sign-in-failed", &format!("{client} (wrong code)"));
            drop(conn);
            failed(&state);
            return Err(ApiError {
                status: StatusCode::UNAUTHORIZED,
                body: json!({ "error": "That code is not right. Codes change every 30 seconds.", "twoFactor": true }),
            });
        }
    }
    let token = {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        let token = db::create_session(&conn, user.id)
            .map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?;
        let _ = db::log_event(&conn, Some(user.id), &user.username, "sign-in", &client);
        token
    };
    {
        let mut gate = state.attempts.lock().unwrap_or_else(|err| err.into_inner());
        gate.clients.succeeded(&client);
        gate.accounts.succeeded(&account);
    }
    Ok((
        [(
            header::SET_COOKIE,
            auth::session_cookie(&token, secure_cookie(&state, &headers, &peer)),
        )],
        Json(if body.token {
            json!({ "username": user.username, "token": token })
        } else {
            json!({ "username": user.username })
        }),
    )
        .into_response())
}

async fn logout(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    peer: Peer,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    if let Some(token) = session_token(&headers) {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        if let Ok(Some(user)) = db::user_for_token(&conn, &token) {
            let _ = db::log_event(&conn, Some(user.id), &user.username, "sign-out", "");
        }
        let _ = db::delete_session(&conn, &token);
        forget_sessions(&state);
        state.terminals.lock(Some(&auth::token_hash(&token)));
    }
    Ok((
        [(
            header::SET_COOKIE,
            auth::clear_cookie(secure_cookie(&state, &headers, &peer)),
        )],
        Json(json!({ "ok": true })),
    ))
}

// ---- Two-factor sign-in (`totp.rs`) ----

async fn two_factor_status(State(state): State<std::sync::Arc<AppState>>, headers: HeaderMap) -> Result<impl IntoResponse, ApiError> {
    let (user, _) = require_user(&state, &headers)?;
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    let second = db::two_factor(&conn, user.id);
    Ok(Json(json!({ "enabled": second.secret.is_some(), "recoveryLeft": db::recovery_codes_left(&conn, user.id) })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TwoFactorBody {
    #[serde(default)]
    account_password: String,
    #[serde(default)]
    code: String,
}

/// Starts setting it up: a new secret, as text and as a QR code for the authenticator app.
async fn two_factor_setup(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<TwoFactorBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    confirm_account_password(&state, &user, &body.account_password, "two-factor")?;
    let secret = crate::totp::new_secret();
    {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        db::set_two_factor_pending(&conn, user.id, Some(&secret)).map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?;
    }
    let host = headers.get(header::HOST).and_then(|value| value.to_str().ok()).map(|host| host.split(':').next().unwrap_or(host).to_string()).unwrap_or_default();
    let issuer = if host.is_empty() || host == "localhost" || host.parse::<std::net::IpAddr>().is_ok() { "OwnNAS".to_string() } else { format!("OwnNAS ({host})") };
    let uri = crate::totp::uri(&issuer, &user.username, &secret);
    Ok(Json(json!({ "secret": secret, "uri": uri, "qr": crate::totp::qr_svg(&uri) })))
}

fn new_recovery_codes(conn: &rusqlite::Connection, user_id: i64) -> Result<Vec<String>, ApiError> {
    let codes = crate::totp::new_recovery_codes();
    let hashes: Vec<String> = codes.iter().map(|code| auth::token_hash(code)).collect();
    db::set_recovery_codes(conn, user_id, &hashes).map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?;
    Ok(codes)
}

/// Turns it on once a code from the app shows it was set up right; answers the recovery codes.
async fn two_factor_enable(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<TwoFactorBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, token) = require_user(&state, &headers)?;
    let gate_key = format!("two-factor-code:{}", user.username);
    if !login_allowed(&mut state.attempts.lock().unwrap_or_else(|err| err.into_inner()), &gate_key) {
        return Err(ApiError::new(StatusCode::TOO_MANY_REQUESTS, "Too many attempts. Wait a few minutes and try again."));
    }
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    let pending = db::two_factor(&conn, user.id).pending.ok_or_else(|| ApiError::new(StatusCode::CONFLICT, "Start setting up two-factor sign-in again"))?;
    let Some(step) = crate::totp::check(&pending, &body.code, db::now_secs(), 0) else {
        login_failed(&mut state.attempts.lock().unwrap_or_else(|err| err.into_inner()), &gate_key);
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "That code is not right. Check the phone's clock, and type the code the app shows now."));
    };
    login_succeeded(&mut state.attempts.lock().unwrap_or_else(|err| err.into_inner()), &gate_key);
    db::enable_two_factor(&conn, user.id, step).map_err(|err| ApiError::new(StatusCode::CONFLICT, err))?;
    let codes = new_recovery_codes(&conn, user.id)?;
    // Other places signed in to this account sign in again, now with a code.
    let _ = db::delete_other_sessions(&conn, user.id, &token);
    let _ = db::log_event(&conn, Some(user.id), &user.username, "two-factor-on", "");
    drop(conn);
    forget_sessions(&state);
    Ok(Json(json!({ "enabled": true, "recoveryCodes": codes })))
}

async fn two_factor_disable(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<TwoFactorBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    confirm_account_password(&state, &user, &body.account_password, "two-factor")?;
    if TwoFactorRule::now(&state).covers(&user) {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "This account must use two-factor sign-in: an administrator chose so under Users"));
    }
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    db::disable_two_factor(&conn, user.id).map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?;
    let _ = db::log_event(&conn, Some(user.id), &user.username, "two-factor-off", "");
    drop(conn);
    // Sessions remembered as using it are looked up again.
    forget_sessions(&state);
    Ok(Json(json!({ "enabled": false })))
}

/// New recovery codes in place of the old ones.
async fn two_factor_recovery(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<TwoFactorBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    confirm_account_password(&state, &user, &body.account_password, "two-factor")?;
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    if db::two_factor(&conn, user.id).secret.is_none() {
        return Err(ApiError::new(StatusCode::CONFLICT, "Two-factor sign-in is off"));
    }
    let codes = new_recovery_codes(&conn, user.id)?;
    Ok(Json(json!({ "recoveryCodes": codes })))
}

async fn me(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, ApiError> {
    let (user, _) = require_user(&state, &headers)?;
    use sha2::Digest;
    let library_id = hex::encode(sha2::Sha256::digest(state.root.to_string_lossy().as_bytes()));
    let server_id = db::server_id(&state.db.lock().unwrap_or_else(|err| err.into_inner()))
        .map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?;
    Ok(Json(json!({
        "libraryId": library_id,
        // Stays the same when the address changes: the apps check it before moving to a new one.
        "serverId": server_id,
        "username": user.username,
        "admin": user.is_admin,
        // The web app hides changes either way: the whole server, or this account, is read-only.
        "readonly": state.readonly || user.read_only,
        // What the page may not keep in an upload's name: only what this server's disk refuses.
        "names": { "windows": cfg!(windows), "maxBytes": crate::files::NAME_MAX_BYTES },
        "accountReadOnly": user.read_only,
        // Kept to some folders: the web app hides what such an account cannot use.
        "folders": Access::of(&user).limited().then(|| user.folders.clone()),
        "twoFactor": db::two_factor(&state.db.lock().unwrap_or_else(|err| err.into_inner()), user.id).secret.is_some(),
        // This account must use two-factor sign-in (from outside the local network).
        "twoFactorRequired": TwoFactorRule::now(&state).covers(&user),
        "version": env!("CARGO_PKG_VERSION"),
        "rootName": files::root_label(&state.root),
        "ffmpeg": state.ffmpeg,
        "ocr": state.ocr,
        "updatesConfigured": state.update.url.is_some(),
        "updatesSigned": state.update.pubkey.is_some(),
        "updateTarget": crate::update::current_target(),
        "terminal": user.is_admin && terminal_enabled(&state),
        // Remotes are outside the library, so an account limited to some folders has none.
        "remotes": user.is_admin || (!Access::of(&user).limited() && {
            let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
            crate::remotes::shared_with_any(&conn, user.id)
        }),
    })))
}

async fn update_check(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, ApiError> {
    let (user, _) = require_user(&state, &headers)?;
    require_admin(&user)?;
    if state.update.url.is_none() {
        return Ok(Json(json!({
            "current": env!("CARGO_PKG_VERSION"),
            "latest": env!("CARGO_PKG_VERSION"),
            "notes": "",
            "available": false,
            "target": crate::update::current_target(),
            "artifactUrl": null,
            "signed": false,
            "updateUrl": null,
            "configured": false,
        })));
    }
    let config = state.update.clone();
    let result = tokio::task::spawn_blocking(move || crate::update::check(&config))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Update check failed"))?
        .map_err(|err| ApiError::new(StatusCode::BAD_GATEWAY, err))?;
    let value = json!({
        "current": result.current,
        "latest": result.latest,
        "notes": result.notes,
        "available": result.available,
        "target": result.target,
        "artifactUrl": result.artifact_url,
        "signed": result.signed,
        "updateUrl": result.update_url,
        "configured": true,
        "checkedAt": format!("{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs()),
    });
    *state.update_status.lock().unwrap_or_else(|e| e.into_inner()) = Some(value.clone());
    Ok(Json(value))
}

async fn update_status(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, ApiError> {
    let (user, _) = require_user(&state, &headers)?;
    require_admin(&user)?;
    let result = state.update_status.lock().unwrap_or_else(|e| e.into_inner()).clone();
    Ok(Json(result.unwrap_or_else(|| json!({"configured": state.update.url.is_some(), "available": false, "checkedAt": null}))))
}

async fn update_apply(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_admin(&user)?;
    if state.update.url.is_none() {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "Updates are not configured. Pass --update-url when starting OwnNAS.",
        ));
    }
    let config = state.update.clone();
    let version = tokio::task::spawn_blocking(move || crate::update::download_and_replace(&config))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Update failed"))?
        .map_err(|err| ApiError::new(StatusCode::BAD_GATEWAY, err))?;
    record(&state, &user, "update", &format!("installed {version}"));
    state.restart_requested.store(true, std::sync::atomic::Ordering::SeqCst);
    state.restart_notify.notify_one();
    Ok(Json(json!({
        "ok": true,
        "version": version,
        "restarting": true,
    })))
}

async fn list_users(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, ApiError> {
    let (user, _) = require_user(&state, &headers)?;
    require_admin(&user)?;
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    let users = db::list_user_infos(&conn)
        .map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?;
    Ok(Json(json!({ "users": users, "twoFactorRule": TwoFactorRule::now(&state).name() })))
}

/// Whose accounts must use two-factor sign-in. It counts from outside the local network (and
/// VPN): there a password alone does not sign in, and a session made inside does not work. From
/// inside, such an account can still sign in, to turn two-factor sign-in on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
enum TwoFactorRule {
    Nobody = 0,
    Admins = 1,
    Everyone = 2,
}

const TWO_FACTOR_NEEDED: &str = "This account must use two-factor sign-in, which is not on yet. Sign in from your local network or VPN and turn it on (the shield button), then you can sign in from anywhere.";

impl TwoFactorRule {
    fn parse(name: &str) -> Option<Self> {
        match name {
            "nobody" => Some(Self::Nobody),
            "admins" => Some(Self::Admins),
            "everyone" => Some(Self::Everyone),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Nobody => "nobody",
            Self::Admins => "admins",
            Self::Everyone => "everyone",
        }
    }

    fn saved(conn: &rusqlite::Connection) -> Self {
        db::get_setting(conn, db::SETTING_TWO_FACTOR_RULE).ok().flatten().and_then(|name| Self::parse(&name)).unwrap_or(Self::Nobody)
    }

    fn now(state: &AppState) -> Self {
        match state.two_factor_rule.load(std::sync::atomic::Ordering::Relaxed) {
            1 => Self::Admins,
            2 => Self::Everyone,
            _ => Self::Nobody,
        }
    }

    fn covers(self, user: &User) -> bool {
        match self {
            Self::Nobody => false,
            Self::Admins => user.is_admin,
            Self::Everyone => true,
        }
    }
}

/// The account must use two-factor sign-in and has not turned it on.
fn must_turn_on_two_factor(state: &AppState, user: &User) -> bool {
    !user.two_factor && TwoFactorRule::now(state).covers(user)
}

/// From outside the local network, a session of an account that must use two-factor sign-in but
/// has not turned it on (made inside, before the rule, or before turning it off) does nothing but
/// turn it on. AI agents' keys (bearer tokens) are not sessions: they have their own rules.
async fn two_factor_outside(
    State(state): State<std::sync::Arc<AppState>>,
    peer: Peer,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    const ALLOWED: [&str; 5] = ["/api/me", "/api/logout", "/api/two-factor", "/api/two-factor/setup", "/api/two-factor/enable"];
    if TwoFactorRule::now(&state) != TwoFactorRule::Nobody
        && bearer_token(request.headers()).is_none()
        && !ALLOWED.contains(&request.uri().path())
        && !client_ip(&state, request.headers(), &peer).is_some_and(local_network)
    {
        if let Ok((user, _)) = require_user(&state, request.headers()) {
            if must_turn_on_two_factor(&state, &user) {
                return ApiError::new(StatusCode::FORBIDDEN, TWO_FACTOR_NEEDED).into_response();
            }
        }
    }
    next.run(request).await
}

#[derive(Deserialize)]
struct TwoFactorRuleBody {
    rule: String,
}

/// Sets whose accounts must use two-factor sign-in. Only an administrator who uses it can.
async fn set_two_factor_rule(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<TwoFactorRuleBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_admin(&user)?;
    let rule = TwoFactorRule::parse(&body.rule).ok_or_else(|| ApiError::new(StatusCode::BAD_REQUEST, "Choose nobody, admins, or everyone"))?;
    if rule != TwoFactorRule::Nobody && !user.two_factor {
        return Err(ApiError::new(StatusCode::CONFLICT, "Turn on two-factor sign-in for your own account first (the shield button)"));
    }
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    db::set_setting(&conn, db::SETTING_TWO_FACTOR_RULE, (rule != TwoFactorRule::Nobody).then_some(rule.name()))
        .map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?;
    state.two_factor_rule.store(rule as u8, std::sync::atomic::Ordering::Relaxed);
    let _ = db::log_event(&conn, Some(user.id), &user.username, "two-factor-rule", rule.name());
    Ok(Json(json!({ "twoFactorRule": rule.name() })))
}

#[derive(Deserialize)]
struct ManagedUserBody {
    username: String,
    password: String,
    #[serde(default)]
    admin: bool,
}

async fn create_managed_user(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<ManagedUserBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_admin(&user)?;
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    db::create_user_with_admin(&conn, &body.username, &body.password, body.admin)
        .map_err(|err| ApiError::new(StatusCode::BAD_REQUEST, err))?;
    drop(conn);
    record(
        &state,
        &user,
        "user-add",
        &format!("{}{}", body.username.trim(), if body.admin { " (admin)" } else { "" }),
    );
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct AdminPasswordBody {
    username: String,
    password: String,
}

async fn admin_set_password(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<AdminPasswordBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_admin(&user)?;
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    db::set_password(&conn, &body.username, &body.password)
        .map_err(|err| ApiError::new(StatusCode::BAD_REQUEST, err))?;
    forget_sessions(&state);
    drop(conn);
    record(&state, &user, "user-password", body.username.trim());
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct AdminFlagBody {
    username: String,
    admin: bool,
}

async fn set_user_admin(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<AdminFlagBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_admin(&user)?;
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    db::set_user_admin(&conn, &body.username, body.admin)
        .map_err(|err| ApiError::new(StatusCode::BAD_REQUEST, err))?;
    forget_sessions(&state);
    drop(conn);
    record(
        &state,
        &user,
        if body.admin { "user-admin-grant" } else { "user-admin-revoke" },
        body.username.trim(),
    );
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReadOnlyBody {
    username: String,
    read_only: bool,
}

async fn set_user_read_only(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<ReadOnlyBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_admin(&user)?;
    {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        db::set_user_read_only(&conn, &body.username, body.read_only).map_err(|err| ApiError::new(StatusCode::BAD_REQUEST, err))?;
    }
    forget_sessions(&state);
    record(&state, &user, if body.read_only { "user-read-only" } else { "user-read-write" }, body.username.trim());
    Ok(Json(json!({ "ok": true })))
}

/// Requests that look and change nothing, which a read-only account may also send as POST.
const READ_ONLY_POSTS: [&str; 12] = [
    "/api/login",
    "/api/logout",
    "/api/password",
    "/api/two-factor/setup",
    "/api/two-factor/enable",
    "/api/two-factor/disable",
    "/api/two-factor/recovery",
    "/api/download",
    "/api/gallery/similar",
    "/api/recent",
    "/api/photo/motion/known",
    "/api/terminal/lock",
];

/// Read-only accounts change nothing: every request but a look (and the few above) is
/// refused before it reaches its handler, so a request added later is covered too.
async fn read_only_accounts(
    State(state): State<std::sync::Arc<AppState>>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let method = request.method();
    let looks = method == axum::http::Method::GET || method == axum::http::Method::HEAD || method == axum::http::Method::OPTIONS;
    if !looks && !READ_ONLY_POSTS.contains(&request.uri().path()) {
        if let Ok((user, _)) = require_user(&state, request.headers()) {
            if user.read_only {
                return ApiError::new(StatusCode::FORBIDDEN, "This account can look at files but not change them").into_response();
            }
        }
    }
    next.run(request).await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UserFoldersBody {
    username: String,
    /// The folders to limit the account to; `null` for the whole library again.
    folders: Option<Vec<UserFolderBody>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UserFolderBody {
    path: String,
    #[serde(default)]
    read_only: bool,
}

/// Limits an account to some library folders, each read-write or read-only (`access.rs`), or
/// gives it the whole library again.
async fn set_user_folders(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<UserFoldersBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_admin(&user)?;
    let folders = match &body.folders {
        None => None,
        Some(chosen) => {
            if chosen.len() > 200 {
                return Err(ApiError::new(StatusCode::BAD_REQUEST, "Choose up to 200 folders"));
            }
            let mut folders: Vec<db::UserFolder> = Vec::new();
            for folder in chosen {
                let not_folder = || ApiError::new(StatusCode::BAD_REQUEST, format!("“{}” is not a folder in the library", folder.path.trim()));
                // Kept as where it really is, as the checks compare (links followed).
                let found = files::resolve(&state.root, folder.path.trim()).map_err(|_| not_folder())?;
                if !found.full.is_dir() {
                    return Err(not_folder());
                }
                let rel = found.full.strip_prefix(state.root.canonicalize().unwrap_or_else(|_| state.root.clone())).map_err(|_| not_folder())?
                    .components().map(|part| part.as_os_str().to_string_lossy().into_owned()).collect::<Vec<_>>().join("/");
                if files::is_under_trash(&rel) {
                    return Err(ApiError::new(StatusCode::BAD_REQUEST, "A folder in the Trash cannot be given to an account"));
                }
                folders.retain(|known| known.path != rel);
                folders.push(db::UserFolder { path: rel, read_only: folder.read_only });
            }
            folders.sort_by(|a, b| a.path.cmp(&b.path));
            Some(folders)
        }
    };
    {
        let mut conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        db::set_user_folders(&mut conn, &body.username, folders.as_deref()).map_err(|err| ApiError::new(StatusCode::BAD_REQUEST, err))?;
    }
    forget_sessions(&state);
    let detail = match &folders {
        None => format!("{}: the whole library", body.username.trim()),
        Some(folders) => format!(
            "{}: {}",
            body.username.trim(),
            folders.iter().map(|folder| if folder.read_only { format!("{} (read-only)", folder.path) } else { folder.path.clone() }).collect::<Vec<_>>().join(", ")
        ),
    };
    record(&state, &user, "user-folders", &detail);
    Ok(Json(json!({ "ok": true })))
}

/// Accounts limited to some folders (`access.rs`): a request not in `access::ROUTES` is refused,
/// and every library path one carries is checked before the handler runs, so a handler cannot
/// forget to. Lists are kept to the account's folders by the handlers that return them.
async fn folder_limits(
    State(state): State<std::sync::Arc<AppState>>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let path = request.uri().path().to_string();
    if !path.starts_with("/api/") {
        return next.run(request).await;
    }
    // Not signed in: the handler says so.
    let Ok((user, _)) = require_user(&state, request.headers()) else { return next.run(request).await };
    let access = Access::of(&user);
    if !access.limited() {
        return next.run(request).await;
    }
    let Some(fields) = crate::access::route(request.method(), &path) else {
        return ApiError::new(StatusCode::FORBIDDEN, "This account is limited to some folders and cannot use this").into_response();
    };
    let unreadable = || ApiError::new(StatusCode::BAD_REQUEST, "Could not read the request").into_response();
    let mut wanted: Vec<(String, Need)> = Vec::new();
    if let Some(rest) = path.strip_prefix("/api/book/").filter(|_| path != "/api/book/info") {
        let Some(book) = rest.split('/').next().and_then(crate::access::decode_segment) else { return unreadable() };
        wanted.push((book, Need::Read));
    }
    let query: Vec<(String, String)> = if fields.iter().any(|(field, _)| field.starts_with("q:")) {
        match axum::extract::Query::<Vec<(String, String)>>::try_from_uri(request.uri()) {
            Ok(axum::extract::Query(pairs)) => pairs,
            Err(_) => return unreadable(),
        }
    } else {
        Vec::new()
    };
    for (field, need) in fields.iter().filter_map(|(field, need)| field.strip_prefix("q:").map(|name| (name, *need))) {
        let mut values: Vec<String> = query.iter().filter(|(name, _)| name == field).map(|(_, value)| value.clone()).collect();
        if values.is_empty() {
            // Left out, it is the top of the library to the handler.
            values.push(String::new());
        }
        wanted.extend(values.into_iter().map(|value| (value, need)));
    }
    let request = if fields.iter().any(|(field, _)| field.starts_with("b:")) {
        let (parts, body) = request.into_parts();
        let Ok(bytes) = axum::body::to_bytes(body, LIMITED_BODY_MOST).await else {
            return ApiError::new(StatusCode::PAYLOAD_TOO_LARGE, "That request is too large").into_response();
        };
        let value: serde_json::Value = if bytes.is_empty() {
            json!({})
        } else {
            match serde_json::from_slice(&bytes) {
                Ok(value) => value,
                Err(_) => return unreadable(),
            }
        };
        for (field, need) in fields.iter().filter_map(|(field, need)| field.strip_prefix("b:").map(|name| (name, *need))) {
            let Ok(values) = crate::access::body_values(&value, field) else { return unreadable() };
            wanted.extend(values.into_iter().map(|value| (value, need)));
        }
        axum::extract::Request::from_parts(parts, axum::body::Body::from(bytes))
    } else {
        request
    };
    if !wanted.is_empty() {
        let root = state.root.clone();
        let refused = tokio::task::spawn_blocking(move || wanted.iter().find_map(|(rel, need)| access.check(&root, rel, *need).err())).await;
        match refused {
            Ok(None) => {}
            Ok(Some(refusal)) => return ApiError::new(refusal.status(), refusal.message()).into_response(),
            Err(_) => return ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not check the request").into_response(),
        }
    }
    next.run(request).await
}

/// The largest request body read to check a limited account's paths (saving a spreadsheet is
/// the largest).
const LIMITED_BODY_MOST: usize = files::XLSX_MAX_BYTES + 16 * 1024 * 1024;

/// The account asking, and where it may go.
fn require_access(state: &AppState, headers: &HeaderMap) -> Result<(User, Access), ApiError> {
    let (user, _) = require_user(state, headers)?;
    let access = Access::of(&user);
    Ok((user, access))
}

/// Refuses what the account may not do with a path, for handlers that find the path themselves
/// (a version, a face, a comment by its id; the notes folder).
fn check_access(state: &AppState, access: &Access, rel: &str, need: Need) -> Result<(), ApiError> {
    access.check(&state.root, rel, need).map_err(|refusal| ApiError::new(refusal.status(), refusal.message()))
}

#[derive(Deserialize)]
struct RemoveUserBody {
    username: String,
}

async fn remove_managed_user(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<RemoveUserBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_admin(&user)?;
    if user.username.eq_ignore_ascii_case(body.username.trim()) {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "You cannot remove your own account while signed in",
        ));
    }
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    db::delete_user(&conn, &body.username)
        .map_err(|err| ApiError::new(StatusCode::BAD_REQUEST, err))?;
    forget_sessions(&state);
    drop(conn);
    record(&state, &user, "user-remove", body.username.trim());
    Ok(Json(json!({ "ok": true })))
}

async fn change_password(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    peer: Peer,
    Json(body): Json<PasswordBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, token) = require_user(&state, &headers)?;
    let gate_key = format!("password:{}", user.username);
    if !login_allowed(&mut state.attempts.lock().unwrap_or_else(|err| err.into_inner()), &gate_key) {
        return Err(ApiError::new(StatusCode::TOO_MANY_REQUESTS, "Too many attempts. Wait a few minutes and try again."));
    }
    if !verify_password_slowly(&state, &body.current, Some(&user.password_hash)).await {
        login_failed(&mut state.attempts.lock().unwrap_or_else(|err| err.into_inner()), &gate_key);
        return Err(ApiError::new(StatusCode::UNAUTHORIZED, "Current password is wrong"));
    }
    login_succeeded(&mut state.attempts.lock().unwrap_or_else(|err| err.into_inner()), &gate_key);
    auth::validate_password(&body.new).map_err(|err| ApiError::new(StatusCode::BAD_REQUEST, err))?;
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    db::set_password(&conn, &user.username, &body.new)
        .map_err(|err| ApiError::new(StatusCode::BAD_REQUEST, err))?;
    db::delete_other_sessions(&conn, user.id, &token)
        .map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?;
    let new_token = db::create_session(&conn, user.id)
        .map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?;
    let _ = db::delete_session(&conn, &token);
    forget_sessions(&state);
    Ok((
        [(
            header::SET_COOKIE,
            auth::session_cookie(&new_token, secure_cookie(&state, &headers, &peer)),
        )],
        Json(json!({ "ok": true })),
    ))
}

async fn list(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<PathQuery>,
) -> Result<impl IntoResponse, ApiError> {
    let (_, access) = require_access(&state, &headers)?;
    let root = state.root.clone();
    let migrations = tokio::task::spawn_blocking({
        let root = root.clone();
        move || files::migrate_legacy_dirs(&root)
    })
    .await
    .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not prepare special folders"))?
    .map_err(ApiError::from)?;
    for (from, to) in migrations {
        rewrite_meta(&state, &from, &to);
    }
    let rel = rel_of(&query.path);
    let hidden = flag(&query.hidden);
    let ffmpeg = state.ffmpeg;
    let (all, name) = (flag(&query.all), query.name);
    let mut listing = tokio::task::spawn_blocking(move || files::list_dir_with(&root, &rel, hidden, ffmpeg, files::Which { all, name: name.as_deref() }))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not list the folder"))?
        .map_err(ApiError::from)?;
    if access.limited() {
        // Above its folders, and in the Trash, only what leads to them or came from them.
        listing.entries.retain(|entry| access.sees(&state.root, &entry.path));
    }
    let paths: Vec<String> = listing.entries.iter().map(|entry| entry.path.clone()).collect();
    // With the index ready, folder sizes come from it afterwards (/api/usage, which the page asks
    // for each folder in the background): adding up big subtrees here would hold the listing,
    // and the sizes measured before miss changes deeper down. Before it is ready, those
    // measured sizes are shown.
    let sizes_later = state.file_index.ready();
    if !paths.is_empty() {
        // The sizes measured before, kept only for folders unchanged since: reading the folders
        // to tell happens after, without holding the database.
        let mut sizes = Vec::new();
        {
            let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
            if let Ok(map) = db::tags_for_paths(&conn, &paths) {
                for entry in &mut listing.entries {
                    if let Some(tags) = map.get(&entry.path) {
                        entry.tags = tags.clone();
                    }
                }
            }
            for (index, entry) in listing.entries.iter().enumerate().filter(|(_, entry)| entry.dir && !sizes_later) {
                if let Ok(Some(row)) = db::get_folder_size(&conn, &entry.path) {
                    sizes.push((index, entry.path.clone(), row));
                }
            }
        }
        let root = state.root.clone();
        let unchanged = tokio::task::spawn_blocking(move || {
            sizes.into_iter().filter(|(_, path, row)| files::folder_stamp(&root, path).is_ok_and(|stamp| stamp == row.fingerprint)).collect::<Vec<_>>()
        })
        .await
        .unwrap_or_default();
        for (index, _, row) in unchanged {
            listing.entries[index].measured_size = Some(row.bytes);
            listing.entries[index].measured_truncated = Some(row.truncated);
        }
    }
    // How many items each folder holds directly, as Finder shows, from the name index.
    if state.file_index.ready() {
        let folders: Vec<String> = listing.entries.iter().filter(|entry| entry.dir).map(|entry| entry.path.clone()).take(5000).collect();
        if !folders.is_empty() {
            let worker = state.clone();
            let counts = tokio::task::spawn_blocking(move || own_connection(&worker).ok().and_then(|conn| crate::file_index::child_counts(&conn, &folders).ok())).await.ok().flatten().unwrap_or_default();
            for entry in listing.entries.iter_mut().filter(|entry| entry.dir) {
                if let Some((files, folders)) = counts.get(&entry.path) {
                    entry.item_files = Some(*files);
                    entry.item_folders = Some(*folders);
                }
            }
        }
    }
    let mut payload = serde_json::to_value(listing).map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not list folder"))?;
    decorate_folder_appearance(&state, &mut payload["entries"])?;
    decorate_protection(&state, &mut payload["entries"])?;
    history_routes::decorate(&state, &mut payload["entries"]);
    ask_routes::decorate_descriptions(&state, &mut payload["entries"])?;
    payload["note"] = ask_routes::note_for(&state, &access, payload["path"].as_str().unwrap_or_default())?;
    // The history folder this folder is in (or is), for History… in its menu.
    payload["historyOf"] = {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        json!(crate::folder_history::holding(&conn, payload["path"].as_str().unwrap_or_default()).map(|setting| setting.path))
    };
    Ok(Json(payload))
}

async fn meta(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<PathQuery>,
) -> Result<impl IntoResponse, ApiError> {
    require_user(&state, &headers)?;
    let root = state.root.clone();
    let rel = rel_of(&query.path);
    let ffmpeg = state.ffmpeg;
    let payload = tokio::task::spawn_blocking(move || -> Result<serde_json::Value, FileError> {
        let resolved = files::resolve(&root, &rel)?;
        if resolved.full.is_dir() {
            return Err(FileError::IsADirectory);
        }
        let name = resolved
            .full
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "file".to_string());
        let file_meta = std::fs::metadata(&resolved.full).map_err(|_| FileError::NotFound)?;
        let inspection = preview::inspect(&resolved.full, &name);
        let resizable = crate::image_edit::resizable(&name);
        let shown = if files::kind_of(&name) == "image" { crate::image_edit::shown_size(&resolved.full) } else { None };
        let video = if ffmpeg && files::kind_of(&name) == "video" { crate::video_edit::probe(&resolved.full) } else { None };
        Ok(json!({
            "duration": video.map(|(seconds, _)| seconds),
            "hasAudio": video.map(|(_, audio)| audio),
            "width": shown.map(|(w, _)| w),
            "height": shown.map(|(_, h)| h),
            "resizable": resizable,
            "name": name,
            "path": resolved.rel,
            "size": file_meta.len(),
            "modified": file_meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0),
            "kind": files::kind_of(&name),
            "text": inspection.text,
            "archive": inspection.archive,
            "archiveTruncated": inspection.archive_truncated,
            "note": inspection.note,
        }))
    })
    .await
    .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not read the file"))?
    .map_err(ApiError::from)?;
    Ok(Json(payload))
}

async fn read_docx(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<PathQuery>,
) -> Result<Response, ApiError> {
    use sha2::Digest;
    require_user(&state, &headers)?;
    let target = files::resolve(&state.root, &rel_of(&query.path))?;
    if !target.full.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("docx")) {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "Expected a DOCX file"));
    }
    let mut file = tokio::fs::File::open(target.full).await.map_err(|_| ApiError::from(FileError::NotFound))?;
    use tokio::io::AsyncReadExt;
    let mut bytes = Vec::new();
    (&mut file).take(25 * 1024 * 1024 + 1).read_to_end(&mut bytes).await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not read document"))?;
    if bytes.len() > 25 * 1024 * 1024 { return Err(ApiError::new(StatusCode::BAD_REQUEST, "Documents up to 25 MB are supported")); }
    let hash = hex::encode(sha2::Sha256::digest(&bytes));
    Ok(([(header::CONTENT_TYPE.as_str(), "application/vnd.openxmlformats-officedocument.wordprocessingml.document"),
        ("x-docx-hash", hash.as_str()), ("cache-control", "no-store")], bytes).into_response())
}

async fn read_odt(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<PathQuery>,
) -> Result<Response, ApiError> {
    use sha2::Digest;
    require_user(&state, &headers)?;
    let target = files::resolve(&state.root, &rel_of(&query.path))?;
    if !target.full.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("odt")) {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "Expected an ODT file"));
    }
    let mut file = tokio::fs::File::open(target.full).await.map_err(|_| ApiError::from(FileError::NotFound))?;
    use tokio::io::AsyncReadExt;
    let mut bytes = Vec::new();
    (&mut file).take(25 * 1024 * 1024 + 1).read_to_end(&mut bytes).await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not read document"))?;
    if bytes.len() > 25 * 1024 * 1024 { return Err(ApiError::new(StatusCode::BAD_REQUEST, "Documents up to 25 MB are supported")); }
    let hash = hex::encode(sha2::Sha256::digest(&bytes));
    Ok(([(header::CONTENT_TYPE.as_str(), "application/vnd.oasis.opendocument.text"),
        ("x-odt-hash", hash.as_str()), ("cache-control", "no-store")], bytes).into_response())
}

async fn read_xlsx(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<PathQuery>,
) -> Result<Response, ApiError> {
    use sha2::Digest;
    require_user(&state, &headers)?;
    let target = files::resolve(&state.root, &rel_of(&query.path))?;
    if !target.full.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("xlsx")) {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "Expected an XLSX file"));
    }
    let mut file = tokio::fs::File::open(target.full).await.map_err(|_| ApiError::from(FileError::NotFound))?;
    let mut bytes = Vec::new();
    (&mut file).take(files::XLSX_MAX_BYTES as u64 + 1).read_to_end(&mut bytes).await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not read spreadsheet"))?;
    if bytes.len() > files::XLSX_MAX_BYTES { return Err(ApiError::new(StatusCode::BAD_REQUEST, "Spreadsheets up to 50 MB are supported")); }
    let hash = hex::encode(sha2::Sha256::digest(&bytes));
    Ok(([(header::CONTENT_TYPE.as_str(), "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"),
        ("x-xlsx-hash", hash.as_str()), ("cache-control", "no-store")], bytes).into_response())
}

impl From<crate::sqlite_view::ViewError> for ApiError {
    fn from(err: crate::sqlite_view::ViewError) -> Self {
        use crate::sqlite_view::ViewError;
        let status = match err {
            ViewError::NotFound(_) => StatusCode::NOT_FOUND,
            _ => StatusCode::BAD_REQUEST,
        };
        ApiError::new(status, err.to_string())
    }
}

/// Opens the SQLite database at a library path (read-only) and runs `work` on it.
async fn with_sqlite<T: Send + 'static>(
    state: &AppState,
    path: &Option<String>,
    work: impl FnOnce(&rusqlite::Connection) -> Result<T, crate::sqlite_view::ViewError> + Send + 'static,
) -> Result<T, ApiError> {
    let target = files::resolve(&state.root, &rel_of(path))?;
    if !target.full.is_file() {
        return Err(FileError::NotFound.into());
    }
    tokio::task::spawn_blocking(move || work(&crate::sqlite_view::open(&target.full)?))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not read the database"))?
        .map_err(ApiError::from)
}

async fn sqlite_overview(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<PathQuery>,
) -> Result<impl IntoResponse, ApiError> {
    require_user(&state, &headers)?;
    Ok(Json(with_sqlite(&state, &query.path, crate::sqlite_view::overview).await?))
}

#[derive(Deserialize)]
struct SqliteRowsQuery {
    path: Option<String>,
    table: String,
    offset: Option<usize>,
    limit: Option<usize>,
    order: Option<String>,
    desc: Option<String>,
    filter: Option<String>,
}

async fn sqlite_rows(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<SqliteRowsQuery>,
) -> Result<impl IntoResponse, ApiError> {
    require_user(&state, &headers)?;
    let path = query.path.clone();
    let result = with_sqlite(&state, &path, move |conn| {
        crate::sqlite_view::rows(conn, &crate::sqlite_view::Page {
            table: &query.table,
            offset: query.offset.unwrap_or(0),
            limit: query.limit.unwrap_or(100),
            order: query.order.as_deref().filter(|order| !order.is_empty()),
            descending: query.desc.as_deref() == Some("1"),
            filter: query.filter.as_deref().unwrap_or(""),
        })
    })
    .await?;
    Ok(Json(result))
}

#[derive(Deserialize)]
struct SqliteQueryBody {
    path: Option<String>,
    sql: String,
}

async fn sqlite_query(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<SqliteQueryBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    require_user(&state, &headers)?;
    if body.sql.len() > 100_000 {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "That query is too long"));
    }
    let sql = body.sql;
    Ok(Json(with_sqlite(&state, &body.path, move |conn| crate::sqlite_view::query(conn, &sql)).await?))
}

#[derive(Deserialize)]
struct SqliteValueQuery {
    path: Option<String>,
    table: String,
    rowid: i64,
    column: String,
}

/// One whole value from a table: text to read, or a blob to download.
async fn sqlite_value(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<SqliteValueQuery>,
) -> Result<Response, ApiError> {
    require_user(&state, &headers)?;
    let name = format!("{}-{}-{}", query.table, query.rowid, query.column);
    let (bytes, text) = with_sqlite(&state, &query.path.clone(), move |conn| {
        crate::sqlite_view::value(conn, &query.table, query.rowid, &query.column)
    })
    .await?;
    let response = Response::builder()
        .header(header::CACHE_CONTROL, "no-store")
        .header("x-content-type-options", "nosniff");
    let response = if text {
        response.header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
    } else {
        response
            .header(header::CONTENT_TYPE, "application/octet-stream")
            .header(header::CONTENT_DISPOSITION, files::content_disposition(&format!("{name}.bin"), true))
    };
    response
        .body(Body::from(bytes))
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not send the value"))
}

impl From<crate::albums::AlbumError> for ApiError {
    fn from(err: crate::albums::AlbumError) -> Self {
        use crate::albums::AlbumError;
        let status = match err {
            AlbumError::NotFound | AlbumError::Missing(_) => StatusCode::NOT_FOUND,
            AlbumError::Invalid(_) => StatusCode::BAD_REQUEST,
            AlbumError::Conflict(_) => StatusCode::CONFLICT,
            AlbumError::Db(_) => StatusCode::INTERNAL_SERVER_ERROR,
        };
        ApiError::new(status, err.to_string())
    }
}

/// The Gallery workspace a request is about (`?workspace=<id>`); none means every photo.
#[derive(Deserialize)]
struct WorkspaceQuery {
    workspace: Option<i64>,
}

impl WorkspaceQuery {
    /// The workspace, checked to exist (or `UNSORTED`, the photos in no workspace), within the
    /// account's folders.
    fn check(&self, conn: &rusqlite::Connection, access: &Access) -> Result<crate::workspaces::View, ApiError> {
        Ok(crate::workspaces::View::of(crate::workspaces::check_view(conn, self.workspace)?, access))
    }

    /// Who is in the workspace (within the account's folders), for filtering in memory.
    fn members(&self, conn: &rusqlite::Connection, access: &Access) -> Result<crate::workspaces::Members, ApiError> {
        let view = self.check(conn, access)?;
        Ok(crate::workspaces::members(conn, &view)?)
    }
}

/// Media items as the Gallery shows them: with their kind, and whether the file is still there
/// (it may have been moved or deleted outside OwnNAS).
fn gallery_items(state: &AppState, items: Vec<crate::albums::MediaItem>, check_missing: bool) -> Vec<serde_json::Value> {
    items
        .into_iter()
        .map(|mut item| {
            if item.kind.is_none() {
                let name = item.path.rsplit('/').next().unwrap_or(&item.path);
                item.kind = Some(files::kind_of(name).to_string());
            }
            let mut value = serde_json::to_value(&item).unwrap_or_default();
            if check_missing && !state.root.join(&item.path).exists() {
                value["missing"] = json!(true);
            }
            value
        })
        .collect()
}

/// The Gallery's filter, for the timeline: `q` words in the path, `kind` image or video, and
/// taken in `[since, until)`.
#[derive(Deserialize)]
struct MediaFilterQuery {
    q: Option<String>,
    kind: Option<String>,
    since: Option<i64>,
    until: Option<i64>,
}

impl MediaFilterQuery {
    fn filter(&self) -> crate::albums::MediaFilter {
        crate::albums::MediaFilter::new(self.q.as_deref().unwrap_or(""), self.kind.as_deref().unwrap_or(""), self.since, self.until)
    }
}

async fn gallery_days(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(scope): Query<WorkspaceQuery>,
    Query(filter): Query<MediaFilterQuery>,
) -> Result<impl IntoResponse, ApiError> {
    let (_, access) = require_access(&state, &headers)?;
    let filter = filter.filter();
    let (days, hidden, low_quality) = {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        let workspace = scope.check(&conn, &access)?;
        (crate::albums::days(&conn, &workspace, &filter)?, crate::albums::hidden_count(&conn, &workspace)?, crate::albums::low_quality_count(&conn, &workspace)?)
    };
    Ok(Json(json!({
        "days": days.into_iter().map(|(day, count)| json!({ "day": day, "count": count })).collect::<Vec<_>>(),
        "hidden": hidden,
        "lowQuality": low_quality,
        "status": state.media.status(),
    })))
}

#[derive(Deserialize)]
struct PlacesQuery {
    zoom: Option<u8>,
    west: Option<f64>,
    south: Option<f64>,
    east: Option<f64>,
    north: Option<f64>,
    limit: Option<usize>,
    /// "extent": only the box around them all, for the map to fit before it asks for places.
    only: Option<String>,
}

impl PlacesQuery {
    fn bounds(&self) -> Option<crate::albums::Bounds> {
        Some(crate::albums::Bounds { west: self.west?, south: self.south?, east: self.east?, north: self.north? })
    }
}

/// Photos with a place, grouped for the map at a zoom (all of them without a box), and the box
/// around them all (to fit the map to them at first).
async fn gallery_places(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<PlacesQuery>,
    Query(scope): Query<WorkspaceQuery>,
) -> Result<impl IntoResponse, ApiError> {
    let (_, access) = require_access(&state, &headers)?;
    let conn = own_connection(&state)?;
    let workspace = scope.check(&conn, &access)?;
    let zoom = query.zoom.unwrap_or(2);
    let bounds = query.bounds();
    let extent_only = query.only.as_deref() == Some("extent");
    let (places, extent) = tokio::task::spawn_blocking(move || -> Result<_, ApiError> {
        let places = if extent_only { Vec::new() } else { crate::albums::places(&conn, zoom, bounds, 72.0, &workspace)? };
        Ok((places, crate::albums::place_extent(&conn, &workspace)?))
    })
    .await
    .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not read the places"))??;
    Ok(Json(json!({
        "places": places,
        "extent": extent.map(|(b, count)| json!({ "west": b.west, "south": b.south, "east": b.east, "north": b.north, "count": count })),
    })))
}

/// The photos on a part of the map, newest first.
async fn gallery_place_items(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<PlacesQuery>,
    Query(scope): Query<WorkspaceQuery>,
) -> Result<impl IntoResponse, ApiError> {
    let (_, access) = require_access(&state, &headers)?;
    let bounds = query.bounds().ok_or_else(|| ApiError::new(StatusCode::BAD_REQUEST, "Say which part of the map"))?;
    let limit = query.limit.unwrap_or(500).min(5000);
    let conn = own_connection(&state)?;
    let workspace = scope.check(&conn, &access)?;
    let (items, total) = crate::albums::placed_items(&conn, bounds, limit, &workspace)?;
    Ok(Json(json!({ "items": items, "total": total })))
}

#[derive(Deserialize)]
struct MemoriesQuery {
    month: u32,
    day: u32,
    year: i32,
}

/// Photos taken on this day in earlier years (the day as the viewer sees it).
async fn gallery_memories(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<MemoriesQuery>,
    Query(scope): Query<WorkspaceQuery>,
) -> Result<impl IntoResponse, ApiError> {
    let (_, access) = require_access(&state, &headers)?;
    if !(1..=12).contains(&query.month) || !(1..=31).contains(&query.day) {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "That is not a day"));
    }
    let conn = own_connection(&state)?;
    let workspace = scope.check(&conn, &access)?;
    let years = crate::albums::on_this_day(&conn, query.month, query.day, query.year, 60, &workspace)?;
    Ok(Json(json!({
        "years": years.into_iter().map(|(year, count, items)| json!({ "year": year, "count": count, "items": items })).collect::<Vec<_>>(),
    })))
}

async fn gallery_settings(State(state): State<std::sync::Arc<AppState>>, headers: HeaderMap) -> Result<impl IntoResponse, ApiError> {
    require_user(&state, &headers)?;
    Ok(Json(json!({ "speed": state.media.speed(), "status": state.media.status() })))
}

#[derive(Deserialize)]
struct GallerySettingsBody {
    speed: String,
}

/// How hard background indexing works the machine (administrators only).
async fn set_gallery_settings(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<GallerySettingsBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_admin(&user)?;
    let speed = crate::media_index::Speed::parse(&body.speed)
        .ok_or_else(|| ApiError::new(StatusCode::BAD_REQUEST, "Choose slow, medium, or fast"))?;
    {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        db::set_setting(&conn, crate::media_index::SETTING_SPEED, Some(speed.as_str()))
            .map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?;
    }
    state.media.set_speed(speed);
    record(&state, &user, "index-speed", speed.as_str());
    Ok(Json(json!({ "speed": speed, "status": state.media.status() })))
}

// ---- Smart search and people (on-device machine learning) ----

#[cfg(ownnas_ml)]
fn ml_feature_on(state: &AppState, feature: crate::ml::Feature) -> bool {
    setting(state, feature.setting()).as_deref() == Some("1")
}

/// How long the smart features' counts are kept before they are counted again.
#[cfg(ownnas_ml)]
const ML_PROGRESS_KEPT: std::time::Duration = std::time::Duration::from_secs(5 * 60);

/// The smart features' counts. They are counted on a connection of their own, off the shared
/// one, and never waited for: on a large library on a slow disk counting takes minutes, and every
/// request (or the Gallery, waiting for this answer to show its search) waited for it. Counts
/// older than `ML_PROGRESS_KEPT` are shown while new ones are counted; before the first ones are
/// ready there are none (`None`).
#[cfg(ownnas_ml)]
fn ml_progress(state: &std::sync::Arc<AppState>) -> Option<(i64, i64, i64, i64)> {
    use std::sync::atomic::Ordering;
    let kept = *state.ml_progress.lock().unwrap_or_else(|err| err.into_inner());
    let fresh = kept.is_some_and(|(at, _)| at.elapsed() < ML_PROGRESS_KEPT);
    // Counted behind, once at a time.
    if !fresh && !state.ml_counting.swap(true, Ordering::SeqCst) {
        let state = state.clone();
        tokio::task::spawn_blocking(move || {
            let counts = db::open(&state.db_path).and_then(|conn| crate::smart::progress_with_photos(&conn));
            match counts {
                Ok(counts) => *state.ml_progress.lock().unwrap_or_else(|err| err.into_inner()) = Some((std::time::Instant::now(), counts)),
                Err(err) => eprintln!("Could not count the photos described and scanned for faces: {err}"),
            }
            state.ml_counting.store(false, Ordering::SeqCst);
        });
    }
    kept.map(|(_, counts)| counts)
}

/// What the smart features are doing, for Settings and the Gallery.
async fn ml_status(State(state): State<std::sync::Arc<AppState>>, headers: HeaderMap) -> Result<impl IntoResponse, ApiError> {
    require_user(&state, &headers)?;
    #[cfg(not(ownnas_ml))]
    {
        return Ok(Json(json!({ "available": false })));
    }
    #[cfg(ownnas_ml)]
    {
        use crate::ml::Feature;
        let progress = ml_progress(&state);
        let feature = |feature: Feature| {
            json!({
                "enabled": ml_feature_on(&state, feature),
                "ready": state.models.ready(feature),
                "download": state.models.download_state(feature),
                "size": feature.download_size(),
            })
        };
        Ok(Json(json!({
            "available": true,
            "search": feature(Feature::Search),
            "faces": feature(Feature::Faces),
            // Null until the first count is ready (`counting`).
            "photos": progress.map(|p| p.0),
            "described": progress.map(|p| p.1),
            "scanned": progress.map(|p| p.2),
            "images": progress.map(|p| p.3),
            "counting": progress.is_none(),
            "status": state.media.status(),
        })))
    }
}

#[derive(Deserialize)]
struct MlSettingsBody {
    search: Option<bool>,
    faces: Option<bool>,
}

/// Turns smart search or faces on (downloading their models first) or off (administrators).
async fn set_ml_settings(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<MlSettingsBody>,
) -> Result<Response, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_admin(&user)?;
    #[cfg(not(ownnas_ml))]
    {
        let _ = body;
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "Smart search is not available on this device"));
    }
    #[cfg(ownnas_ml)]
    {
        use crate::ml::Feature;
        for (feature, on) in [(Feature::Search, body.search), (Feature::Faces, body.faces)] {
            let Some(on) = on else { continue };
            {
                let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
                db::set_setting(&conn, feature.setting(), Some(if on { "1" } else { "0" }))
                    .map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?;
            }
            record(&state, &user, if on { "ml-on" } else { "ml-off" }, &format!("{feature:?}"));
            if on {
                let media = state.media.clone();
                if state.models.ready(feature) {
                    media.rescan();
                } else {
                    state.models.download(feature, move || media.rescan());
                }
            }
        }
        Ok(ml_status(State(state), headers).await?.into_response())
    }
}

/// Deletes every face and person, and the face models (administrators). Photos are untouched.
async fn forget_faces(State(state): State<std::sync::Arc<AppState>>, headers: HeaderMap) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_admin(&user)?;
    {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        crate::smart::forget_faces(&conn).map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?;
        #[cfg(ownnas_ml)]
        db::set_setting(&conn, crate::ml::Feature::Faces.setting(), Some("0")).map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?;
    }
    #[cfg(ownnas_ml)]
    state.models.remove(crate::ml::Feature::Faces);
    // The faces count is now 0: counted again next time.
    *state.ml_progress.lock().unwrap_or_else(|err| err.into_inner()) = None;
    let _ = std::fs::remove_dir_all(state.thumbs.join("faces"));
    record(&state, &user, "faces-forget", "all faces and people");
    Ok(Json(json!({ "ok": true })))
}

/// Whether smart search can answer now (for `/mcp`).
#[cfg(ownnas_ml)]
pub(crate) fn smart_search_on(state: &AppState) -> bool {
    ml_feature_on(state, crate::ml::Feature::Search) && state.models.ready(crate::ml::Feature::Search)
}

#[cfg(ownnas_ml)]
fn search_ready(state: &AppState) -> Result<(), ApiError> {
    if !ml_feature_on(state, crate::ml::Feature::Search) || !state.models.ready(crate::ml::Feature::Search) {
        return Err(ApiError::new(StatusCode::CONFLICT, "Smart search is off. An administrator can turn it on in Settings → Gallery."));
    }
    Ok(())
}

/// Photos for a list of (path, score), best first.
fn scored_items(state: &AppState, found: Vec<(String, f32)>) -> Vec<serde_json::Value> {
    let paths: Vec<String> = found.iter().map(|(path, _)| path.clone()).collect();
    let items = {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        crate::albums::media_items(&conn, &paths).unwrap_or_default()
    };
    gallery_items(state, items, false)
        .into_iter()
        .zip(found)
        .map(|(mut item, (_, score))| {
            item["score"] = json!(score);
            item
        })
        .collect()
}

#[derive(Deserialize)]
struct SmartSearchQuery {
    q: String,
}

/// Photos that show what the words describe ("dog on a beach").
async fn gallery_search(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<SmartSearchQuery>,
    Query(scope): Query<WorkspaceQuery>,
) -> Result<impl IntoResponse, ApiError> {
    let (_, access) = require_access(&state, &headers)?;
    #[cfg(not(ownnas_ml))]
    {
        let _ = (query, scope);
        return Err::<Json<serde_json::Value>, _>(ApiError::new(StatusCode::BAD_REQUEST, "Smart search is not available on this device"));
    }
    #[cfg(ownnas_ml)]
    {
        search_ready(&state)?;
        let text = query.q.trim().chars().take(300).collect::<String>();
        if text.is_empty() {
            return Ok(Json(json!({ "items": [] })));
        }
        let members = scope.members(&state.db.lock().unwrap_or_else(|err| err.into_inner()), &access)?;
        let worker = state.clone();
        let found = tokio::task::spawn_blocking(move || -> Result<Vec<(String, f32)>, String> {
            let vector = worker.models.describe_text(&text)?;
            let neutral = worker.models.neutral_text()?;
            let descriptions = {
                let conn = worker.db.lock().unwrap_or_else(|err| err.into_inner());
                worker.media.descriptions.get(&conn)?
            };
            let keep = |path: &str| members.has(path);
            Ok(crate::smart::matching_text_where(&descriptions, &vector, &neutral, 300, &keep))
        })
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not search"))?
        .map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?;
        Ok(Json(json!({ "items": scored_items(&state, found) })))
    }
}

#[derive(Deserialize)]
struct SimilarQuery {
    path: Option<String>,
}

/// Photos that look like one in the library (`?path=`) or like an image sent in the body.
async fn gallery_similar(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<SimilarQuery>,
    Query(scope): Query<WorkspaceQuery>,
    body: axum::body::Bytes,
) -> Result<impl IntoResponse, ApiError> {
    let (_, access) = require_access(&state, &headers)?;
    #[cfg(not(ownnas_ml))]
    {
        let _ = (query, scope, body);
        return Err::<Json<serde_json::Value>, _>(ApiError::new(StatusCode::BAD_REQUEST, "Smart search is not available on this device"));
    }
    #[cfg(ownnas_ml)]
    {
        search_ready(&state)?;
        let sample = match &query.path {
            Some(path) => Some(files::resolve(&state.root, path)?),
            None if body.is_empty() => return Err(ApiError::new(StatusCode::BAD_REQUEST, "Choose a photo, or drop one in")),
            None => None,
        };
        let members = scope.members(&state.db.lock().unwrap_or_else(|err| err.into_inner()), &access)?;
        let worker = state.clone();
        let skip = sample.as_ref().map(|target| target.rel.clone());
        let found = tokio::task::spawn_blocking(move || -> Result<Vec<(String, f32)>, String> {
            let stored = match &sample {
                Some(target) => {
                    let conn = worker.db.lock().unwrap_or_else(|err| err.into_inner());
                    crate::smart::description(&conn, &target.rel)?.filter(|vector| !vector.is_empty())
                }
                None => None,
            };
            let vector = match stored {
                Some(vector) => vector,
                None => {
                    let image = match &sample {
                        Some(target) => crate::thumbs::decode_for_analysis(&target.full, 640)?,
                        None => {
                            // Written to a file first, so HEIC and the like go through the converter too.
                            let temp = std::env::temp_dir().join(format!("ownnas-sample-{}", rand::random::<u64>()));
                            let kind = image::guess_format(&body).ok().and_then(|format| format.extensions_str().first().copied()).unwrap_or("heic");
                            let file = temp.with_extension(kind);
                            std::fs::write(&file, &body).map_err(|_| "Could not read the image".to_string())?;
                            let decoded = crate::thumbs::decode_for_analysis(&file, 640);
                            let _ = std::fs::remove_file(&file);
                            decoded.map_err(|_| "That does not look like a picture OwnNAS can read".to_string())?
                        }
                    };
                    worker.models.describe_image(&image, 2)?
                }
            };
            let descriptions = {
                let conn = worker.db.lock().unwrap_or_else(|err| err.into_inner());
                worker.media.descriptions.get(&conn)?
            };
            let keep = |path: &str| skip.as_deref() != Some(path) && members.has(path);
            let found = crate::smart::nearest_where(&descriptions, &vector, 200, &keep);
            Ok(found.into_iter().filter(|(_, score)| *score >= 0.6).collect())
        })
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not search"))?
        .map_err(|err| ApiError::new(StatusCode::BAD_REQUEST, err))?;
        Ok(Json(json!({ "items": scored_items(&state, found) })))
    }
}

#[derive(Deserialize)]
struct PeopleQuery {
    hidden: Option<String>,
}

async fn list_people(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<PeopleQuery>,
    Query(scope): Query<WorkspaceQuery>,
) -> Result<impl IntoResponse, ApiError> {
    let (_, access) = require_access(&state, &headers)?;
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    let workspace = scope.check(&conn, &access)?;
    let hidden = query.hidden.as_deref() == Some("1");
    let people = crate::smart::people_in(&conn, hidden, &workspace).map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?;
    let hidden_count = if hidden { 0 } else { crate::smart::people_in(&conn, true, &workspace).map(|list| list.len()).unwrap_or(0) };
    Ok(Json(json!({ "people": people, "hiddenCount": hidden_count })))
}

#[derive(Deserialize)]
struct PersonQuery {
    id: i64,
}

async fn person_photos(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<PersonQuery>,
    Query(scope): Query<WorkspaceQuery>,
) -> Result<impl IntoResponse, ApiError> {
    let (_, access) = require_access(&state, &headers)?;
    let (person, photos) = {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        let workspace = scope.check(&conn, &access)?;
        let person = crate::smart::person(&conn, query.id)
            .map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?
            .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "That person is no longer there"))?;
        (person, crate::smart::person_photos_in(&conn, query.id, &workspace).map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?)
    };
    let face_ids: Vec<i64> = photos.iter().map(|(_, face)| *face).collect();
    let items = gallery_items(&state, photos.into_iter().map(|(item, _)| item).collect(), true)
        .into_iter()
        .zip(face_ids)
        .map(|(mut item, face)| {
            item["faceId"] = json!(face);
            item
        })
        .collect::<Vec<_>>();
    Ok(Json(json!({ "person": person, "items": items })))
}

#[derive(Deserialize)]
struct PersonChangeBody {
    id: i64,
    name: Option<String>,
    hidden: Option<bool>,
    /// Merge this person into another (they are the same).
    into: Option<i64>,
}

async fn change_person(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<PersonChangeBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_write(&state)?;
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    let fail = |err: String| ApiError::new(StatusCode::BAD_REQUEST, err);
    if let Some(name) = &body.name {
        crate::smart::rename_person(&conn, body.id, name).map_err(fail)?;
    }
    if let Some(hidden) = body.hidden {
        crate::smart::hide_person(&conn, body.id, hidden).map_err(fail)?;
    }
    let id = match body.into {
        Some(into) => {
            crate::smart::merge_people(&conn, body.id, into).map_err(fail)?;
            into
        }
        None => body.id,
    };
    drop(conn);
    record(&state, &user, "person-change", &id.to_string());
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    Ok(Json(json!({ "person": crate::smart::person(&conn, id).map_err(fail)? })))
}

#[derive(Deserialize)]
struct MoveFacesBody {
    faces: Vec<i64>,
    /// Another person, or null for "not this person" (a new person of their own).
    to: Option<i64>,
}

async fn move_faces(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<MoveFacesBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_write(&state)?;
    if body.faces.is_empty() || body.faces.len() > 10_000 {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "Choose some faces"));
    }
    let to = {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        crate::smart::move_faces(&conn, &body.faces, body.to).map_err(|err| ApiError::new(StatusCode::BAD_REQUEST, err))?
    };
    record(&state, &user, "faces-move", &format!("{} faces", body.faces.len()));
    Ok(Json(json!({ "to": to })))
}

#[derive(Deserialize)]
struct FaceQuery {
    id: i64,
}

/// A face cut out of its photo (square, 192 pixels), for the People view.
async fn face_crop(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<FaceQuery>,
) -> Result<Response, ApiError> {
    let (_, access) = require_access(&state, &headers)?;
    let found = {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        crate::smart::face_box(&conn, query.id).map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?
    };
    let (path, x, y, w, h) = found.ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "No such face"))?;
    check_access(&state, &access, &path, Need::Read)?;
    let target = files::resolve(&state.root, &path)?;
    let cache = state.thumbs.join("faces");
    let id = query.id;
    let bytes = tokio::task::spawn_blocking(move || -> Result<Vec<u8>, String> {
        let meta = std::fs::metadata(&target.full).map_err(|_| "The photo is gone".to_string())?;
        let modified = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
        let file = cache.join(format!("{id}-{}-{modified}.jpg", meta.len()));
        if let Ok(bytes) = std::fs::read(&file) {
            return Ok(bytes);
        }
        let image = crate::thumbs::decode_for_analysis(&target.full, 1600)?;
        let (iw, ih) = (image.width() as f32, image.height() as f32);
        // A square around the face, with some room for hair and chin.
        let side = (w * iw).max(h * ih) * 1.6;
        let cx = (x + w / 2.0) * iw;
        let cy = (y + h / 2.0) * ih;
        let left = (cx - side / 2.0).clamp(0.0, (iw - 1.0).max(0.0));
        let top = (cy - side / 2.0).clamp(0.0, (ih - 1.0).max(0.0));
        let side = side.min(iw - left).min(ih - top).max(1.0);
        let crop = image.crop_imm(left as u32, top as u32, side as u32, side as u32).resize_exact(192, 192, image::imageops::FilterType::CatmullRom);
        let mut out = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 85)
            .encode_image(&crop.to_rgb8())
            .map_err(|_| "Could not make the picture".to_string())?;
        let _ = std::fs::create_dir_all(&cache);
        let _ = std::fs::write(&file, &out);
        Ok(out)
    })
    .await
    .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not make the picture"))?
    .map_err(|err| ApiError::new(StatusCode::NOT_FOUND, err))?;
    Ok(([(header::CONTENT_TYPE, "image/jpeg"), (header::CACHE_CONTROL, "private, max-age=86400")], bytes).into_response())
}

/// The people in one photo, for the preview.
async fn faces_in_photo(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<PathQuery>,
) -> Result<impl IntoResponse, ApiError> {
    require_user(&state, &headers)?;
    let path = rel_of(&query.path);
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    let faces = crate::smart::faces_in(&conn, &path).map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?;
    Ok(Json(json!({ "faces": faces.into_iter().map(|(id, person, name)| json!({ "id": id, "personId": person, "name": name })).collect::<Vec<_>>() })))
}

// ---- Phone backups: a media upload folder that phones back their photos up to ----

const SETTING_BACKUP_FOLDER: &str = "backup_folder";

fn backup_folder(state: &AppState) -> Option<String> {
    setting(state, SETTING_BACKUP_FOLDER).filter(|folder| !folder.is_empty())
}

async fn backup_config(State(state): State<std::sync::Arc<AppState>>, headers: HeaderMap) -> Result<impl IntoResponse, ApiError> {
    require_user(&state, &headers)?;
    Ok(Json(json!({ "folder": backup_folder(&state) })))
}

#[derive(Deserialize)]
struct BackupConfigBody {
    /// A folder in the library ("" or null turns phone backups off).
    folder: Option<String>,
}

/// Sets where phones back their photos up to (administrators). The folder is made if needed.
async fn set_backup_config(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<BackupConfigBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_admin(&user)?;
    require_write(&state)?;
    let folder = body.folder.unwrap_or_default().trim().trim_matches('/').to_string();
    if !folder.is_empty() {
        if files::is_under_trash(&folder) {
            return Err(ApiError::new(StatusCode::BAD_REQUEST, "Choose a folder outside the Trash"));
        }
        // Made now (like a folder upload would), so it shows in the library straight away.
        let root = state.root.clone();
        let probe = format!("{folder}/.ownnas-probe");
        tokio::task::spawn_blocking(move || files::prepare_upload(&root, "", &probe, Some(files::UploadChoice::KeepBoth)))
            .await
            .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not make the folder"))?
            .map_err(ApiError::from)?;
    }
    {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        db::set_setting(&conn, SETTING_BACKUP_FOLDER, (!folder.is_empty()).then_some(folder.as_str()))
            .map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?;
    }
    record(&state, &user, "backup-folder", if folder.is_empty() { "off" } else { &folder });
    Ok(Json(json!({ "folder": (!folder.is_empty()).then_some(folder) })))
}

#[derive(Deserialize)]
struct BackupUploadQuery {
    /// The phone's name: each phone gets its own folder.
    device: String,
    name: String,
    /// When the photo was taken or last changed, in milliseconds (also picks the month folder).
    mtime: i64,
    size: Option<u64>,
    /// The file's SHA-256 (hex). Without it (older apps) a same-named file of the same size counts
    /// as the same photo.
    #[serde(default)]
    sha256: Option<String>,
}

/// Where a photo goes: `<backup folder>/<phone>/<year>/<month>/<name>`.
fn backup_target(state: &AppState, query: &BackupUploadQuery) -> Result<String, ApiError> {
    let folder = backup_folder(state)
        .ok_or_else(|| ApiError::new(StatusCode::CONFLICT, "Phone backups are off. An administrator can choose a media upload folder in Settings → Gallery."))?;
    let device = safe_name(&query.device, "Phone");
    let name = safe_name(&query.name, "photo.jpg");
    let (year, month) = year_month(query.mtime / 1000);
    Ok(format!("{folder}/{device}/{year:04}/{month:02}/{name}"))
}

/// Whether `candidate` is `wanted` or a numbered copy of it ("IMG_1 (2).jpg" for "IMG_1.jpg").
fn same_or_numbered(candidate: &str, wanted: &str) -> bool {
    if candidate == wanted {
        return true;
    }
    let (stem, ext) = match wanted.rfind('.') {
        Some(dot) if dot > 0 => (&wanted[..dot], &wanted[dot..]),
        _ => (wanted, ""),
    };
    let Some(rest) = candidate.strip_prefix(stem).and_then(|rest| rest.strip_prefix(" (")) else {
        return false;
    };
    let Some(number) = rest.strip_suffix(ext).and_then(|rest| rest.strip_suffix(')')) else {
        return false;
    };
    !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit())
}

/// A file's SHA-256 (hex), from the cache while its size and time are unchanged.
fn file_sha256(state: &AppState, rel: &str, full: &std::path::Path, meta: &std::fs::Metadata) -> Option<String> {
    use sha2::Digest;
    let mtime = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis() as i64;
    {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        if let Some(hash) = db::cached_hash(&conn, rel, meta.len(), mtime) {
            return Some(hash);
        }
    }
    let mut file = std::fs::File::open(full).ok()?;
    let mut hasher = sha2::Sha256::new();
    std::io::copy(&mut file, &mut hasher).ok()?;
    let hash = hex::encode(hasher.finalize());
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    let _ = db::store_hash(&conn, rel, meta.len(), mtime, &hash);
    Some(hash)
}

/// The photo already in its month folder, under its name or a numbered copy of it: the same size
/// and contents. Without a hash, only a file with its exact name and size counts.
fn find_backup_copy(state: &AppState, target: &str, size: Option<u64>, sha256: Option<&str>) -> Option<String> {
    let (dir, wanted) = target.rsplit_once('/')?;
    let found = files::resolve(&state.root, dir).ok()?;
    let Some(sha256) = sha256 else {
        let meta = std::fs::metadata(found.full.join(wanted)).ok()?;
        return (meta.is_file() && Some(meta.len()) == size).then(|| target.to_string());
    };
    for entry in std::fs::read_dir(&found.full).ok()?.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !same_or_numbered(&name, wanted) {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        if !meta.is_file() || size.is_some_and(|size| size != meta.len()) {
            continue;
        }
        let rel = format!("{dir}/{name}");
        if file_sha256(state, &rel, &entry.path(), &meta).is_some_and(|hash| hash.eq_ignore_ascii_case(sha256)) {
            return Some(rel);
        }
    }
    None
}

/// A smaller copy of the photo with this hash (or a copy of a copy) that is still in the library:
/// a phone with the original need not send it again.
fn find_resized_copy(state: &AppState, sha256: &str) -> Option<String> {
    let candidates: Vec<(String, u64, i64)> = {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        db::later_versions(&conn, sha256).iter().flat_map(|version| db::paths_with_hash(&conn, &version.sha256)).collect()
    };
    candidates.into_iter().find_map(|(path, size, mtime)| {
        if files::is_under_trash(&path) {
            return None;
        }
        let found = files::resolve(&state.root, &path).ok()?;
        let meta = std::fs::metadata(&found.full).ok()?;
        let modified = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis() as i64;
        (meta.is_file() && meta.len() == size && modified == mtime).then_some(path)
    })
}

/// Every file in the library (outside the Trash) with exactly these contents. Only files of the
/// same size are compared, each read once and its hash kept, so the whole library is never read.
fn library_copies(state: &AppState, size: u64, sha256: &str) -> Vec<String> {
    if size == 0 {
        return Vec::new();
    }
    // Files known to have had this hash (kept with them when moved through OwnNAS), then every
    // file of this size the indexes know.
    let candidates = {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        let mut paths: Vec<String> = db::paths_with_hash(&conn, sha256).into_iter().map(|(path, _, _)| path).collect();
        for path in db::paths_of_size(&conn, size) {
            if !paths.contains(&path) {
                paths.push(path);
            }
        }
        paths
    };
    candidates
        .into_iter()
        .filter(|path| {
            if files::is_under_trash(path) {
                return false;
            }
            let Ok(found) = files::resolve(&state.root, path) else { return false };
            let Ok(meta) = std::fs::metadata(&found.full) else { return false };
            meta.is_file() && meta.len() == size && file_sha256(state, path, &found.full, &meta).is_some_and(|hash| hash.eq_ignore_ascii_case(sha256))
        })
        .collect()
}

/// Where the server already has a phone's photo: in its month folder, anywhere else in the
/// library (moved there to be organised), or as a smaller copy made from it.
fn find_existing(state: &AppState, target: &str, size: Option<u64>, sha256: Option<&str>) -> Option<String> {
    find_backup_copy(state, target, size, sha256).or_else(|| {
        let sha256 = sha256?;
        size.and_then(|size| library_copies(state, size, sha256).into_iter().next()).or_else(|| find_resized_copy(state, sha256))
    })
}

fn backup_blocked(state: &AppState, sha256: &str) -> bool {
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    db::is_backup_blocked(&conn, sha256)
}

/// A small JPEG of a photo or video, kept with a deleted photo so people can see what it was.
fn small_preview(state: &AppState, full: &std::path::Path, name: &str) -> Option<Vec<u8>> {
    if !files::can_thumb(name, state.ffmpeg) {
        return None;
    }
    let cached = thumbs::ensure(full, &state.thumbs, files::kind_of(name) == "video").ok()?;
    let bytes = thumbs::read_cached(&cached).ok()?;
    let picture = image::load_from_memory(&bytes).ok()?.thumbnail(192, 192).to_rgb8();
    let mut out = Vec::new();
    picture.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Jpeg).ok()?;
    Some(out)
}

#[derive(Deserialize)]
struct BlockBody {
    paths: Vec<String>,
    /// Also delete the files (into Trash, or for good when already there). On by default.
    #[serde(default = "default_true")]
    delete: bool,
}

fn default_true() -> bool {
    true
}

/// Remembers photos (by SHA-256) so phones never back them up again, and deletes them.
async fn block_backups(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<BlockBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_write(&state)?;
    let worker = state.clone();
    let (blocked, problems) = tokio::task::spawn_blocking(move || {
        let state = worker;
        let mut blocked = 0;
        let mut problems = Vec::new();
        for raw in body.paths {
            let rel = rel_of(&Some(raw.clone()));
            let outcome = (|| -> Result<(), ApiError> {
                let resolved = files::resolve(&state.root, &rel)?;
                let meta = std::fs::metadata(&resolved.full).map_err(|_| ApiError::from(FileError::NotFound))?;
                if !meta.is_file() {
                    return Err(ApiError::new(StatusCode::BAD_REQUEST, "Only photos and videos can be blocked, not folders"));
                }
                let name = resolved.full.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let sha256 = file_sha256(&state, &resolved.rel, &resolved.full, &meta)
                    .ok_or_else(|| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not read the file"))?;
                let preview = small_preview(&state, &resolved.full, &name);
                {
                    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
                    let taken_at = conn
                        .query_row("SELECT taken_at FROM media_index WHERE path = ?1", [&resolved.rel], |r| r.get::<_, Option<i64>>(0))
                        .ok()
                        .flatten()
                        .or_else(|| meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok().map(|d| d.as_secs() as i64));
                    let photo = db::BlockedPhoto {
                        sha256,
                        size: meta.len() as i64,
                        name,
                        path: resolved.rel.clone(),
                        taken_at,
                        blocked_at: db::now_secs(),
                        blocked_by: user.username.clone(),
                    };
                    db::block_backup(&conn, &photo, preview.as_deref()).map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?;
                }
                if body.delete {
                    check_deletable(&state, &resolved.rel)?;
                    let (action, new_path) = files::trash_or_delete(&state.root, &resolved.rel)?;
                    match new_path {
                        Some(to) => rewrite_meta(&state, &resolved.rel, &to),
                        None => delete_meta(&state, &resolved.rel),
                    }
                    record(&state, &user, action, &resolved.rel);
                }
                record(&state, &user, "backup-block", &resolved.rel);
                Ok(())
            })();
            match outcome {
                Ok(()) => blocked += 1,
                Err(err) => problems.push(json!({ "path": raw, "error": err.body.get("error").cloned().unwrap_or_default() })),
            }
        }
        (blocked, problems)
    })
    .await
    .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not delete the photos"))?;
    if blocked > 0 {
        state.media.rescan_soon();
    }
    Ok(Json(json!({ "blocked": blocked, "problems": problems })))
}

/// Photos deleted from the server that phones will not back up again.
async fn blocked_backups(State(state): State<std::sync::Arc<AppState>>, headers: HeaderMap) -> Result<impl IntoResponse, ApiError> {
    require_user(&state, &headers)?;
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    let photos = db::blocked_backups(&conn).map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?;
    Ok(Json(json!({ "photos": photos })))
}

#[derive(Deserialize)]
struct ShaQuery {
    sha256: String,
}

async fn blocked_preview(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<ShaQuery>,
) -> Result<Response, ApiError> {
    require_user(&state, &headers)?;
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    let bytes = db::blocked_preview(&conn, &query.sha256).ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "No preview"))?;
    Ok(([(header::CONTENT_TYPE, "image/jpeg"), (header::CACHE_CONTROL, "private, max-age=86400")], bytes).into_response())
}

/// Lets phones back a deleted photo up again.
async fn unblock_backup(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<ShaQuery>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_write(&state)?;
    let found = {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        db::unblock_backup(&conn, &query.sha256).map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?
    };
    if found {
        record(&state, &user, "backup-unblock", &query.sha256);
    }
    Ok(Json(json!({ "ok": found })))
}

/// Whether a phone's photo is on the server already, so it need not be sent.
async fn backup_has(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<BackupUploadQuery>,
) -> Result<impl IntoResponse, ApiError> {
    require_user(&state, &headers)?;
    let target = backup_target(&state, &query)?;
    if query.sha256.as_deref().is_some_and(|hash| backup_blocked(&state, hash)) {
        return Ok(Json(json!({ "path": null, "blocked": true })));
    }
    let found = tokio::task::spawn_blocking(move || find_existing(&state, &target, query.size, query.sha256.as_deref()))
    .await
    .unwrap_or(None);
    Ok(Json(json!({ "path": found })))
}

/// A name from a phone, kept exactly unless the disk cannot store it (`files::storable_name`).
fn safe_name(raw: &str, fallback: &str) -> String {
    crate::files::storable_name(raw, fallback)
}

/// One photo or video from a phone, filed as `<backup folder>/<phone>/<year>/<month>/<name>`.
/// A copy already there (same contents, under its name or a numbered one) is not stored again
/// (`skipped`); a different photo with the same name is kept too, under a numbered name. The
/// original time is kept, and a file whose contents don't match its hash is refused.
async fn backup_upload(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<BackupUploadQuery>,
    body: Body,
) -> Result<impl IntoResponse, ApiError> {
    use sha2::Digest;
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_write(&state)?;
    let rel = backup_target(&state, &query)?;
    let sha256 = query.sha256.as_ref().map(|hash| hash.to_ascii_lowercase());
    if sha256.as_ref().is_some_and(|hash| hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit())) {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "The photo's hash is not valid"));
    }
    let probe = (state.clone(), rel.clone(), query.size, sha256.clone());
    let already = tokio::task::spawn_blocking(move || find_existing(&probe.0, &probe.1, probe.2, probe.3.as_deref()))
    .await
    .unwrap_or(None);
    if let Some(path) = already {
        return Ok(Json(json!({ "path": path, "skipped": true })));
    }
    if sha256.as_deref().is_some_and(|hash| backup_blocked(&state, hash)) {
        return Ok(Json(json!({ "path": "", "skipped": true, "blocked": true })));
    }
    let root = state.root.clone();
    let target = rel.clone();
    let prepared = tokio::task::spawn_blocking(move || files::prepare_upload(&root, "", &target, Some(files::UploadChoice::KeepBoth)))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not store the upload"))?
        .map_err(ApiError::from)?;
    let files::PreparedUpload::Write(dest) = prepared else {
        return Err(ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not store the upload"));
    };
    let partial = dest.with_file_name(format!(".{}.part", dest.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()));
    let written = async {
        let mut out = tokio::fs::File::create(&partial).await.ok()?;
        let mut stream = body.into_data_stream();
        let mut total = 0u64;
        let mut hasher = sha2::Sha256::new();
        while let Some(chunk) = futures_util::StreamExt::next(&mut stream).await {
            let chunk = chunk.ok()?;
            total += chunk.len() as u64;
            hasher.update(&chunk);
            tokio::io::AsyncWriteExt::write_all(&mut out, &chunk).await.ok()?;
        }
        tokio::io::AsyncWriteExt::flush(&mut out).await.ok()?;
        let file = out.into_std().await;
        if query.mtime > 0 {
            let _ = file.set_modified(std::time::UNIX_EPOCH + Duration::from_millis(query.mtime as u64));
        }
        Some((total, hex::encode(hasher.finalize())))
    }
    .await;
    // Only a complete file takes the photo's name, so an interrupted upload is never mistaken for one.
    let complete = match (&written, query.size) {
        (Some((got, _)), Some(want)) => *got == want,
        (Some(_), None) => true,
        (None, _) => false,
    };
    let damaged = matches!((&written, &sha256), (Some((_, got)), Some(want)) if got != want);
    // Older apps send no hash: a deleted photo is only recognised once it has arrived.
    if complete && !damaged && matches!(&written, Some((_, got)) if backup_blocked(&state, got)) {
        let _ = tokio::fs::remove_file(&partial).await;
        return Ok(Json(json!({ "path": "", "skipped": true, "blocked": true })));
    }
    // Nor is a photo the library has somewhere else stored twice.
    if let (true, false, None, Some((size, got))) = (complete, damaged, &sha256, &written) {
        let (worker, size, got) = (state.clone(), *size, got.clone());
        let elsewhere = tokio::task::spawn_blocking(move || library_copies(&worker, size, &got).into_iter().next()).await.unwrap_or(None);
        if let Some(path) = elsewhere {
            let _ = tokio::fs::remove_file(&partial).await;
            return Ok(Json(json!({ "path": path, "skipped": true })));
        }
    }
    if !complete || damaged || tokio::fs::rename(&partial, &dest).await.is_err() {
        let _ = tokio::fs::remove_file(&partial).await;
        let message = if damaged { "The photo arrived damaged or changed while it was sent" } else { "The upload was interrupted" };
        return Err(ApiError::new(StatusCode::BAD_REQUEST, message));
    }
    let saved = dest
        .strip_prefix(state.root.canonicalize().unwrap_or_else(|_| state.root.clone()))
        .map(|rel| rel.to_string_lossy().replace('\\', "/"))
        .unwrap_or(rel);
    // The next phone asking about this photo needn't read it again.
    if let (Some((size, hash)), Ok(meta)) = (&written, std::fs::metadata(&dest)) {
        if let Some(mtime) = meta.modified().ok().and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok()) {
            let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
            let _ = db::store_hash(&conn, &saved, *size, mtime.as_millis() as i64, hash);
        }
    }
    invalidate_sizes(&state, &parent_rel_path(&saved));
    record(&state, &user, "backup", &saved);
    state.media.rescan_soon();
    Ok(Json(json!({ "path": saved, "skipped": false })))
}

/// The year and month (UTC) of a Unix time.
fn year_month(secs: i64) -> (i64, i64) {
    let days = secs.div_euclid(86_400);
    // Howard Hinnant's civil-from-days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + if month <= 2 { 1 } else { 0 };
    (year, month)
}

async fn gallery_hidden(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(scope): Query<WorkspaceQuery>,
) -> Result<impl IntoResponse, ApiError> {
    let (_, access) = require_access(&state, &headers)?;
    let items = {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        let workspace = scope.check(&conn, &access)?;
        crate::albums::hidden(&conn, &workspace)?
    };
    Ok(Json(json!({ "items": gallery_items(&state, items, true) })))
}

#[derive(Deserialize)]
struct HiddenBody {
    paths: Vec<String>,
    hidden: bool,
}

/// Leaves photos out of the Photos timeline, or puts them back. The files are not touched.
async fn set_gallery_hidden(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<HiddenBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_write(&state)?;
    let mut paths = Vec::new();
    for raw in &body.paths {
        let path = raw.trim().trim_start_matches('/').to_string();
        if body.hidden {
            let target = files::resolve(&state.root, &path)?;
            if !target.full.is_file() || !matches!(files::kind_of(&target.rel), "image" | "video" | "svg") {
                return Err(ApiError::new(StatusCode::BAD_REQUEST, "Only photos and videos can be hidden from Photos"));
            }
            paths.push(target.rel);
        } else {
            paths.push(path);
        }
    }
    let changed = {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        crate::albums::set_hidden(&conn, &paths, body.hidden, &user.username)?
    };
    record(&state, &user, if body.hidden { "photos-hide" } else { "photos-show" }, &format!("{changed} photos"));
    Ok(Json(json!({ "changed": changed })))
}

async fn gallery_low_quality(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(scope): Query<WorkspaceQuery>,
) -> Result<impl IntoResponse, ApiError> {
    let (_, access) = require_access(&state, &headers)?;
    let items = {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        let workspace = scope.check(&conn, &access)?;
        crate::albums::low_quality(&conn, &workspace)?
    };
    Ok(Json(json!({ "items": gallery_items(&state, items, true) })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LowQualityBody {
    paths: Vec<String>,
    low_quality: bool,
}

/// Marks photos as low quality, or clears the mark. The files are not touched.
async fn set_gallery_low_quality(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<LowQualityBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_write(&state)?;
    let mut paths = Vec::new();
    for raw in &body.paths {
        let path = raw.trim().trim_start_matches('/').to_string();
        if body.low_quality {
            let target = files::resolve(&state.root, &path)?;
            if !target.full.is_file() || !matches!(files::kind_of(&target.rel), "image" | "video" | "svg") {
                return Err(ApiError::new(StatusCode::BAD_REQUEST, "Only photos and videos can be marked as low quality"));
            }
            paths.push(target.rel);
        } else {
            paths.push(path);
        }
    }
    let changed = {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        crate::albums::set_low_quality(&conn, &paths, body.low_quality, &user.username)?
    };
    record(&state, &user, if body.low_quality { "photos-low-quality" } else { "photos-good-quality" }, &format!("{changed} photos"));
    Ok(Json(json!({ "changed": changed })))
}

#[derive(Deserialize)]
struct DatesBody {
    paths: Vec<String>,
    /// The date and time to give them all, as the clock showed it: "2021-02-01T13:45[:02]".
    at: Option<String>,
    /// Seconds to move each one by, from the date it has now (negative: earlier).
    shift: Option<i64>,
    /// Back to their own dates (the camera's, the file name's, or the file's).
    #[serde(default)]
    automatic: bool,
    /// Undoing: the date each had set by hand before (`null`: its own), as a change answered.
    restore: Option<Vec<Option<i64>>>,
}

/// Sets the date of photos and videos by hand, moves them by an amount, or gives them back their
/// own. Kept in OwnNAS's database; the files are not touched (photo_dates.rs says why).
async fn set_gallery_dates(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<DatesBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_write(&state)?;
    let bad = |message: &str| ApiError::new(StatusCode::BAD_REQUEST, message);
    let change = match (body.at.as_deref(), body.shift, body.automatic, body.restore) {
        (Some(at), None, false, None) => {
            let at = at.trim();
            let parsed = chrono::NaiveDateTime::parse_from_str(at, "%Y-%m-%dT%H:%M:%S")
                .or_else(|_| chrono::NaiveDateTime::parse_from_str(at, "%Y-%m-%dT%H:%M"))
                .or_else(|_| chrono::NaiveDate::parse_from_str(at, "%Y-%m-%d").map(|day| day.and_time(chrono::NaiveTime::MIN)))
                .map_err(|_| bad("Give the date as 2021-02-01T13:45"))?;
            crate::photo_dates::Change::At(parsed.and_utc().timestamp())
        }
        (None, Some(0), false, None) => return Err(bad("Choose how much to move them by")),
        (None, Some(shift), false, None) => crate::photo_dates::Change::Shift(shift),
        (None, None, true, None) => crate::photo_dates::Change::Automatic,
        (None, None, false, Some(restore)) => crate::photo_dates::Change::Restore(restore),
        _ => return Err(bad("Choose one: a date, an amount to move them by, or their own dates")),
    };
    let mut paths = Vec::new();
    for raw in &body.paths {
        let target = files::resolve(&state.root, raw.trim().trim_start_matches('/'))?;
        if !target.full.is_file() || !matches!(files::kind_of(&target.rel), "image" | "video") {
            return Err(bad("Only photos and videos can have their dates changed"));
        }
        if !paths.contains(&target.rel) {
            paths.push(target.rel);
        }
    }
    let worker = state.clone();
    let by = user.username.clone();
    let (done, items) = tokio::task::spawn_blocking(move || -> Result<_, String> {
        let done = crate::photo_dates::change(&worker.db, &worker.root, &paths, &change, &by)?;
        let conn = worker.db.lock().unwrap_or_else(|err| err.into_inner());
        let items = crate::albums::media_items(&conn, &done.paths).map_err(|_| "Could not read the new dates".to_string())?;
        Ok((done, items))
    })
    .await
    .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not change the dates"))?
    .map_err(|err| bad(&err))?;
    record(&state, &user, "photos-date", &format!("{} photos", done.paths.len()));
    Ok(Json(json!({
        "changed": done.paths.len(),
        "items": gallery_items(&state, items, false),
        "undo": { "paths": done.paths, "restore": done.before },
    })))
}

async fn gallery_status(State(state): State<std::sync::Arc<AppState>>, headers: HeaderMap) -> Result<impl IntoResponse, ApiError> {
    require_user(&state, &headers)?;
    Ok(Json(state.media.status()))
}

async fn gallery_rescan(State(state): State<std::sync::Arc<AppState>>, headers: HeaderMap) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    require_user(&state, &headers)?;
    state.media.rescan();
    Ok(Json(state.media.status()))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TimelineQuery {
    before: Option<i64>,
    before_path: Option<String>,
    limit: Option<usize>,
    /// With `to`, the photos taken in `[from, to)` instead of a page.
    from: Option<i64>,
    to: Option<i64>,
}

async fn gallery_timeline(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<TimelineQuery>,
    Query(scope): Query<WorkspaceQuery>,
    Query(filter): Query<MediaFilterQuery>,
) -> Result<impl IntoResponse, ApiError> {
    let (_, access) = require_access(&state, &headers)?;
    let filter = filter.filter();
    let ranged = query.from.zip(query.to);
    let limit = query.limit.unwrap_or(200).clamp(1, if ranged.is_some() { 50_000 } else { 1000 });
    let before = query.before.map(|at| (at, query.before_path.unwrap_or_default()));
    let items = {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        let workspace = scope.check(&conn, &access)?;
        match ranged {
            Some((from, to)) => crate::albums::taken_between(&conn, from, to, limit, &workspace, &filter)?,
            None => crate::albums::timeline(&conn, before, limit, &workspace)?,
        }
    };
    let more = items.len() == limit;
    Ok(Json(json!({ "items": gallery_items(&state, items, false), "more": more, "status": state.media.status() })))
}

#[derive(Deserialize)]
struct AlbumQuery {
    id: Option<i64>,
}

async fn get_album(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<AlbumQuery>,
    Query(scope): Query<WorkspaceQuery>,
) -> Result<impl IntoResponse, ApiError> {
    let (_, access) = require_access(&state, &headers)?;
    let (album, breadcrumb, children, items) = {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        let workspace = scope.check(&conn, &access)?;
        match query.id {
            Some(id) => (
                Some(crate::albums::get_in(&conn, id, &workspace)?),
                crate::albums::breadcrumb(&conn, id)?,
                crate::albums::children(&conn, Some(id), &workspace)?,
                crate::albums::items(&conn, id, &workspace)?,
            ),
            None => (None, Vec::new(), crate::albums::children(&conn, None, &workspace)?, Vec::new()),
        }
    };
    Ok(Json(json!({
        "album": album,
        "breadcrumb": breadcrumb.into_iter().map(|(id, name)| json!({ "id": id, "name": name })).collect::<Vec<_>>(),
        "albums": children,
        "items": gallery_items(&state, items, true),
    })))
}

async fn album_tree(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(scope): Query<WorkspaceQuery>,
) -> Result<impl IntoResponse, ApiError> {
    let (_, access) = require_access(&state, &headers)?;
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    let workspace = scope.check(&conn, &access)?;
    let workspaces = crate::workspaces::list_seen(&conn, workspace.folders.as_deref())?;
    Ok(Json(json!({ "albums": crate::albums::all(&conn, &workspace)?, "workspaces": workspaces })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreateAlbumBody {
    name: String,
    parent_id: Option<i64>,
}

async fn create_album(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(scope): Query<WorkspaceQuery>,
    Json(body): Json<CreateAlbumBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, access) = require_access(&state, &headers)?;
    require_write(&state)?;
    let album = {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        let workspace = scope.check(&conn, &access)?;
        let id = crate::albums::create(&conn, body.parent_id, &body.name, workspace.workspace)?;
        crate::albums::get(&conn, id)?
    };
    record(&state, &user, "album-create", &album.name);
    Ok(Json(json!({ "album": album })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UpdateAlbumBody {
    id: i64,
    name: Option<String>,
    /// With `move: true`, the album goes inside `parentId` (or to the top when it is null).
    #[serde(rename = "move", default)]
    move_album: bool,
    parent_id: Option<i64>,
    /// With `setCover: true`, `cover` becomes the album's cover (null goes back to automatic).
    #[serde(default)]
    set_cover: bool,
    cover: Option<String>,
    /// With `setWorkspace: true`, the album (and those inside it) goes to the top of
    /// `workspaceId` (none: no workspace).
    #[serde(default)]
    set_workspace: bool,
    workspace_id: Option<i64>,
}

async fn update_album(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<UpdateAlbumBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_write(&state)?;
    let album = {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        if let Some(name) = &body.name {
            crate::albums::rename(&conn, body.id, name)?;
        }
        if body.move_album {
            crate::albums::move_to(&conn, body.id, body.parent_id)?;
        }
        if body.set_cover {
            let cover = body.cover.as_deref().map(|path| path.trim().trim_start_matches('/'));
            crate::albums::set_cover(&conn, body.id, cover)?;
        }
        if body.set_workspace {
            let workspace = crate::workspaces::check(&conn, body.workspace_id)?;
            crate::albums::set_workspace(&conn, body.id, workspace)?;
            // Its photos come along, so the album shows them in its new workspace's Photos too.
            if let Some(workspace) = workspace {
                let paths = crate::albums::subtree_paths(&conn, body.id)?;
                crate::workspaces::change_items(&conn, &[workspace], &paths, true, &user.username)?;
            }
        }
        crate::albums::get(&conn, body.id)?
    };
    record(&state, &user, "album-update", &album.name);
    Ok(Json(json!({ "album": album })))
}

async fn delete_album(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<AlbumQuery>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_write(&state)?;
    let id = query.id.ok_or_else(|| ApiError::new(StatusCode::BAD_REQUEST, "Choose an album"))?;
    let name = {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        let name = crate::albums::get(&conn, id)?.name;
        crate::albums::delete(&conn, id)?;
        name
    };
    record(&state, &user, "album-delete", &name);
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AlbumItemsBody {
    album_id: i64,
    paths: Vec<String>,
    action: Option<String>,
}

async fn album_items(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<AlbumItemsBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_write(&state)?;
    let add = body.action.as_deref() != Some("remove");
    let mut paths = Vec::new();
    for raw in &body.paths {
        let path = raw.trim().trim_start_matches('/').to_string();
        if add {
            // Only photos and videos that are really in the library go into albums.
            let target = files::resolve(&state.root, &path)?;
            let kind = files::kind_of(&target.rel);
            if !target.full.is_file() || !matches!(kind, "image" | "video" | "svg") {
                return Err(ApiError::new(StatusCode::BAD_REQUEST, "Only photos and videos can go in albums"));
            }
            paths.push(target.rel);
        } else {
            paths.push(path);
        }
    }
    let (changed, album, picked) = {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        let changed = crate::albums::change_items(&conn, body.album_id, &paths, add, &user.username)?;
        // An album's photos show in its workspace too, even those stored outside its folders.
        let picked = match crate::albums::workspace_id(&conn, body.album_id)? {
            Some(workspace) if add => crate::workspaces::change_items(&conn, &[workspace], &paths, true, &user.username)?,
            _ => 0,
        };
        (changed, crate::albums::get(&conn, body.album_id)?, picked)
    };
    record(&state, &user, if add { "album-add" } else { "album-remove" }, &format!("{} ({changed})", album.name));
    Ok(Json(json!({ "changed": changed, "album": album, "pickedIntoWorkspace": picked })))
}

async fn list_workspaces(State(state): State<std::sync::Arc<AppState>>, headers: HeaderMap) -> Result<impl IntoResponse, ApiError> {
    let (_, access) = require_access(&state, &headers)?;
    let limit = access.folder_paths();
    let conn = own_connection(&state)?;
    let workspaces = crate::workspaces::list_seen(&conn, limit.as_deref())?;
    // Worth counting only once there are workspaces to sort photos into.
    let unsorted = if workspaces.is_empty() { 0 } else { crate::workspaces::unsorted_seen(&conn, limit.as_deref())? };
    Ok(Json(json!({ "workspaces": workspaces, "unsorted": unsorted })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WorkspaceItemsBody {
    workspace_ids: Vec<i64>,
    paths: Vec<String>,
    /// "add" (the default) picks them into the workspaces; "remove" takes them out.
    action: Option<String>,
}

/// Picks photos and videos into workspaces one by one, wherever they are stored (or takes them
/// out). Nothing moves; it changes only where the Gallery shows them.
async fn workspace_items(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<WorkspaceItemsBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_write(&state)?;
    let add = body.action.as_deref() != Some("remove");
    if body.workspace_ids.is_empty() {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "Choose a workspace"));
    }
    let mut paths = Vec::with_capacity(body.paths.len());
    for raw in &body.paths {
        let path = raw.trim().trim_start_matches('/').to_string();
        if add {
            let target = files::resolve(&state.root, &path)?;
            if !target.full.is_file() || !matches!(files::kind_of(&target.rel), "image" | "video" | "svg") {
                return Err(ApiError::new(StatusCode::BAD_REQUEST, "Only photos and videos can be shown in workspaces"));
            }
            if files::is_under_trash(&target.rel) {
                return Err(ApiError::new(StatusCode::BAD_REQUEST, "Photos in the Trash cannot be shown in a workspace"));
            }
            paths.push(target.rel);
        } else {
            paths.push(path);
        }
    }
    let (changed, workspaces) = {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        let changed = crate::workspaces::change_items(&conn, &body.workspace_ids, &paths, add, &user.username)?;
        (changed, crate::workspaces::list(&conn)?)
    };
    let names: Vec<&str> = workspaces.iter().filter(|space| body.workspace_ids.contains(&space.id)).map(|space| space.name.as_str()).collect();
    record(&state, &user, if add { "workspace-add" } else { "workspace-remove" }, &format!("{} ({changed})", names.join(", ")));
    Ok(Json(json!({ "changed": changed, "workspaces": workspaces })))
}

#[derive(Deserialize)]
struct WorkspaceMembershipBody {
    paths: Vec<String>,
}

/// Where some photos stand in each workspace, for the Show in workspace dialog.
async fn workspace_membership(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<WorkspaceMembershipBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    require_user(&state, &headers)?;
    if body.paths.len() > crate::workspaces::MAX_ITEMS_PER_CHANGE {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, format!("Choose up to {} photos at a time", crate::workspaces::MAX_ITEMS_PER_CHANGE)));
    }
    let paths: Vec<String> = body.paths.iter().map(|path| path.trim().trim_start_matches('/').to_string()).collect();
    let conn = own_connection(&state)?;
    Ok(Json(json!({ "workspaces": crate::workspaces::membership(&conn, &paths)?, "total": paths.len() })))
}

// ---- Sorting a folder's files into sub-folders by date, kind, extension… (sort_folder.rs) ----

/// The dates photos and videos under `folder` were taken, as their own clock says (the camera's,
/// the file name's, or one set by hand; sorting uses the file's own date for the others).
pub(crate) fn taken_dates(state: &AppState, folder: &str) -> std::collections::HashMap<String, i64> {
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    let Ok(mut stmt) = conn.prepare("SELECT path, taken_at FROM media_index WHERE date_source IN ('exif', 'name', 'manual') AND (?1 = '' OR (path >= ?1 || '/' AND path < ?1 || '0'))") else {
        return Default::default();
    };
    let rows = stmt.query_map([folder], |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)));
    rows.map(|rows| rows.filter_map(Result::ok).collect()).unwrap_or_default()
}

#[derive(Deserialize)]
struct SortFolderBody {
    path: String,
    pattern: String,
    /// "taken" (photos' and videos' date taken, else modified), "modified" or "created".
    date: Option<String>,
    #[serde(default)]
    recursive: bool,
    /// Month names for {MMMM}, in the person's language.
    #[serde(default)]
    months: Vec<String>,
    /// Carry it out; otherwise only say what would happen.
    #[serde(default)]
    apply: bool,
}

/// How a folder's files would be sorted into sub-folders, or sorting them.
async fn sort_folder(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<SortFolderBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    if body.apply {
        require_write(&state)?;
    }
    crate::sort_folder::check_pattern(&body.pattern).map_err(|err| ApiError::new(StatusCode::BAD_REQUEST, err))?;
    let from = match body.date.as_deref() {
        Some("modified") => crate::sort_folder::DateFrom::Modified,
        Some("created") => crate::sort_folder::DateFrom::Created,
        Some("name") => crate::sort_folder::DateFrom::Name,
        _ => crate::sort_folder::DateFrom::Taken,
    };
    let folder = files::resolve(&state.root, &rel_of(&Some(body.path.clone())))?.rel;
    if files::is_under_trash(&folder) {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "Things in the Trash are not sorted"));
    }
    let taken = taken_dates(&state, &folder);
    let months: Vec<String> = body.months.iter().take(12).map(|name| name.chars().take(30).collect()).collect();
    let (root, base, pattern, recursive, apply) = (state.root.clone(), folder.clone(), body.pattern.clone(), body.recursive, body.apply);
    let outcome = tokio::task::spawn_blocking(move || -> Result<serde_json::Value, files::FileError> {
        let plan = crate::sort_folder::plan(&root, &base, &pattern, from, recursive, &months, &taken)?;
        if !apply {
            let shown: Vec<_> = plan.moves.iter().take(300).collect();
            return Ok(json!({ "moves": shown, "total": plan.moves.len(), "folders": plan.folders, "inPlace": plan.in_place, "lookedAt": plan.looked_at, "truncated": plan.truncated }));
        }
        let (made, failed) = crate::sort_folder::apply(&root, &plan.moves);
        let failed: Vec<_> = failed.into_iter().map(|(path, why)| json!({ "path": path, "why": why })).collect();
        Ok(json!({ "made": made, "failed": failed, "folders": plan.folders.len() }))
    })
    .await
    .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not sort the folder"))?
    .map_err(ApiError::from)?;
    if body.apply {
        for item in outcome["made"].as_array().into_iter().flatten() {
            if let (Some(from), Some(to)) = (item["from"].as_str(), item["to"].as_str()) {
                rewrite_meta(&state, from, to);
            }
        }
        invalidate_sizes(&state, &folder);
        let count = outcome["made"].as_array().map_or(0, Vec::len);
        record(&state, &user, "sort-folder", &format!("{} by {}: {count} file(s)", if folder.is_empty() { "/" } else { &folder }, body.pattern));
    }
    Ok(Json(outcome))
}

#[derive(Deserialize)]
struct RenameManyBody {
    paths: Vec<String>,
    #[serde(flatten)]
    rules: crate::rename_many::Rules,
    date: Option<String>,
    #[serde(default)]
    apply: bool,
}

/// What renaming many files by a pattern would do, or doing it. Undone with
/// /api/sort-folder/undo, given the renames made.
async fn rename_many(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<RenameManyBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    if body.apply {
        require_write(&state)?;
    }
    if body.paths.is_empty() {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "Choose some files"));
    }
    let from = match body.date.as_deref() {
        Some("modified") => crate::sort_folder::DateFrom::Modified,
        Some("created") => crate::sort_folder::DateFrom::Created,
        Some("name") => crate::sort_folder::DateFrom::Name,
        _ => crate::sort_folder::DateFrom::Taken,
    };
    let taken = taken_dates(&state, "");
    let (root, paths, rules, apply) = (state.root.clone(), body.paths.clone(), body.rules.clone(), body.apply);
    let outcome = tokio::task::spawn_blocking(move || -> Result<serde_json::Value, files::FileError> {
        let renames = crate::rename_many::plan(&root, &paths, &rules, from, &taken)?;
        if !apply {
            let shown: Vec<_> = renames.iter().take(500).collect();
            return Ok(json!({ "renames": shown, "total": renames.len(), "unchanged": paths.len() - renames.len() }));
        }
        let (made, failed) = crate::rename_many::apply(&root, &renames);
        let failed: Vec<_> = failed.into_iter().map(|(path, why)| json!({ "path": path, "why": why })).collect();
        Ok(json!({ "made": made, "failed": failed }))
    })
    .await
    .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not rename the files"))?
    .map_err(ApiError::from)?;
    if body.apply {
        for item in outcome["made"].as_array().into_iter().flatten() {
            if let (Some(from), Some(to)) = (item["from"].as_str(), item["to"].as_str()) {
                rewrite_meta(&state, from, to);
                relink_notes(&state, &Access::of(&user), &user.username, from, to).await;
            }
        }
        let count = outcome["made"].as_array().map_or(0, Vec::len);
        record(&state, &user, "rename-many", &format!("{count} file(s)"));
    }
    Ok(Json(outcome))
}

#[derive(Deserialize)]
struct SortUndoBody {
    moves: Vec<crate::sort_folder::Move>,
}

/// Puts back what a sort moved (the moves it answered with); folders it left empty go.
async fn sort_folder_undo(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<SortUndoBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_write(&state)?;
    let root = state.root.clone();
    let moves = body.moves.clone();
    let (back, failed) = tokio::task::spawn_blocking(move || crate::sort_folder::undo(&root, &moves))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not undo the sort"))?;
    let failed_paths: std::collections::HashSet<&str> = failed.iter().map(|(path, _)| path.as_str()).collect();
    for item in &body.moves {
        if !failed_paths.contains(item.to.as_str()) {
            rewrite_meta(&state, &item.to, &item.from);
            invalidate_sizes(&state, &parent_rel_path(&item.from));
        }
    }
    record(&state, &user, "sort-folder-undo", &format!("{back} file(s)"));
    let failed: Vec<_> = failed.into_iter().map(|(path, why)| json!({ "path": path, "why": why })).collect();
    Ok(Json(json!({ "back": back, "failed": failed })))
}

// ---- Notes: Markdown files in one folder, shown as cards (see notes.rs) ----

/// The library folder that holds the notes.
pub(crate) fn notes_folder(state: &AppState) -> String {
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    db::get_setting(&conn, crate::notes::SETTING).ok().flatten().filter(|folder| !folder.trim().is_empty()).unwrap_or_else(|| crate::notes::DEFAULT_FOLDER.to_string())
}

/// After a note or a page of the wiki was renamed or moved, the [[links]] to it in the others
/// follow (each changed note keeps its earlier version).
/// Only notes `access` may change are changed (an account limited to some folders).
pub(crate) async fn relink_notes(state: &std::sync::Arc<AppState>, access: &Access, by: &str, from: &str, to: &str) {
    wiki_routes::follow_moved(state, access, by, from, to).await;
    let stem = |path: &str| -> Option<String> {
        let name = path.rsplit('/').next()?;
        let (stem, extension) = name.rsplit_once('.')?;
        matches!(extension.to_ascii_lowercase().as_str(), "md" | "markdown").then(|| stem.to_string())
    };
    let (Some(old), Some(new)) = (stem(from), stem(to)) else { return };
    let folder = notes_folder(state);
    if !to.strip_prefix(&folder).is_some_and(|rest| rest.starts_with('/')) {
        return;
    }
    let Ok(found) = files::resolve(&state.root, &folder) else { return };
    let (db_path, store, by) = (state.db_path.clone(), state.versions.clone(), by.to_string());
    let (root, access) = (state.root.clone(), access.clone());
    let _ = tokio::task::spawn_blocking(move || {
        let keep = |full: &std::path::Path, rel: &str| {
            if let Ok(conn) = db::connect(&db_path) {
                crate::versions::keep(&conn, &store, full, rel, &by, "edit");
            }
        };
        let may_change = |rel: &str| access.check(&root, rel, Need::Write).is_ok();
        crate::notes::relink_folder(&found.full, &found.rel, &old, &new, &keep, &may_change)
    })
    .await;
}

/// The notes folder on disk, made when it is not there yet (with the folders above it).
fn notes_dir(state: &AppState, make: bool) -> Result<(String, std::path::PathBuf), ApiError> {
    let folder = notes_folder(state);
    if make {
        let mut at = String::new();
        for part in folder.split('/').filter(|part| !part.is_empty()) {
            let inside = at.clone();
            match files::make_dir(&state.root, &inside, part) {
                Ok(()) | Err(files::FileError::AlreadyExists) => {}
                Err(err) => return Err(ApiError::from(err)),
            }
            at = if at.is_empty() { part.to_string() } else { format!("{at}/{part}") };
        }
    }
    let found = files::resolve(&state.root, &folder)?;
    Ok((found.rel, found.full))
}

/// A note's place: a Markdown file inside the notes folder.
fn note_at(state: &AppState, path: &str) -> Result<files::Resolved, ApiError> {
    let (folder, _) = notes_dir(state, false)?;
    let found = files::resolve(&state.root, path.trim().trim_start_matches('/'))?;
    let inside = found.rel.strip_prefix(&folder).is_some_and(|rest| rest.starts_with('/'));
    if !inside || !found.rel.to_ascii_lowercase().ends_with(".md") || !found.full.is_file() {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "That note is no longer there"));
    }
    Ok(found)
}

fn read_note_text(full: &std::path::Path) -> Result<String, ApiError> {
    std::fs::read_to_string(full).map_err(|_| ApiError::new(StatusCode::BAD_REQUEST, "That note is not text OwnNAS can change"))
}

/// Saves a note's new text, keeping what it held in its history.
async fn save_note(state: &AppState, user: &User, rel: String, text: String) -> Result<(), ApiError> {
    let root = state.root.clone();
    let keep = keeper(state, user, "edit");
    tokio::task::spawn_blocking(move || {
        keep_at(&root, &rel, &keep);
        files::write_text_file(&root, &rel, &text)
    })
    .await
    .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not save the note"))?
    .map_err(ApiError::from)
}

async fn list_notes(State(state): State<std::sync::Arc<AppState>>, headers: HeaderMap) -> Result<impl IntoResponse, ApiError> {
    let (_, access) = require_access(&state, &headers)?;
    let folder = notes_folder(&state);
    let found = files::resolve(&state.root, &folder).ok().filter(|found| found.full.is_dir());
    let Some(found) = found else {
        return Ok(Json(json!({ "folder": folder, "exists": false, "notes": [], "colors": crate::notes::COLORS })));
    };
    let (rel, full) = (found.rel.clone(), found.full.clone());
    let notes = tokio::task::spawn_blocking(move || crate::notes::list(&full, &rel))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not read the notes"))?;
    let mut notes = notes;
    notes.retain(|note| access.holds(&note.path));
    let paths: Vec<String> = notes.iter().map(|note| note.path.clone()).collect();
    let tags = {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        db::tags_for_paths(&conn, &paths).unwrap_or_default()
    };
    let notes: Vec<serde_json::Value> = notes
        .into_iter()
        .map(|note| {
            let tags = tags.get(&note.path).cloned().unwrap_or_default();
            let mut value = json!(note);
            value["tags"] = json!(tags);
            value
        })
        .collect();
    Ok(Json(json!({ "folder": found.rel, "exists": true, "notes": notes, "colors": crate::notes::COLORS })))
}

#[derive(Deserialize)]
struct NewNoteBody {
    text: String,
    color: Option<String>,
    /// A sub-folder of the notes folder to make it in (made when not there yet).
    notebook: Option<String>,
}

async fn create_note(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<NewNoteBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, access) = require_access(&state, &headers)?;
    require_write(&state)?;
    // Before the notes folder (or the notebook) is made.
    let notebook = body.notebook.as_deref().map(str::trim).filter(|notebook| !notebook.is_empty()).unwrap_or_default();
    check_access(&state, &access, &format!("{}/{notebook}", notes_folder(&state)), Need::Write)?;
    if body.text.trim().is_empty() {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "Write something first"));
    }
    if body.text.len() > 1024 * 1024 {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "That note is too long (1 MB at most)"));
    }
    let (mut folder, mut full) = notes_dir(&state, true)?;
    if let Some(notebook) = body.notebook.as_deref().map(str::trim).filter(|notebook| !notebook.is_empty()) {
        if notebook.contains('/') || notebook.starts_with('.') || notebook == crate::notes::ATTACHMENTS || notebook == crate::notes::TEMPLATES {
            return Err(ApiError::new(StatusCode::BAD_REQUEST, "That cannot be a notebook"));
        }
        match files::make_dir(&state.root, &folder, notebook) {
            Ok(()) | Err(files::FileError::AlreadyExists) => {}
            Err(err) => return Err(ApiError::from(err)),
        }
        full = files::resolve(&state.root, &format!("{folder}/{notebook}"))?.full;
        folder = format!("{folder}/{notebook}");
    }
    let now = chrono::Local::now().format("%Y-%m-%d %H.%M").to_string();
    let name = crate::notes::name_for(&body.text, &now);
    let mut text = body.text.replace("\r\n", "\n");
    if !text.ends_with('\n') {
        text.push('\n');
    }
    if let Some(color) = body.color.as_deref().filter(|color| crate::notes::COLORS.contains(color)) {
        text = crate::notes::set_matter(&text, &[("color", Some(color))]);
    }
    let created = tokio::task::spawn_blocking(move || -> Result<String, ApiError> {
        let target = crate::notes::free_path(&full, &name);
        let file_name = target.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_default();
        use std::io::Write;
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&target).map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not save the note"))?;
        file.write_all(text.as_bytes()).map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not save the note"))?;
        Ok(format!("{folder}/{file_name}"))
    })
    .await
    .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not save the note"))??;
    invalidate_sizes(&state, &parent_rel_path(&created));
    record(&state, &user, "note-create", &created);
    Ok(Json(json!({ "path": created })))
}

#[derive(Deserialize)]
struct TickBody {
    path: String,
    line: usize,
    text: String,
    done: bool,
}

/// Ticks a checklist item on a note's card (or clears it).
async fn tick_note(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<TickBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_write(&state)?;
    let found = note_at(&state, &body.path)?;
    let text = read_note_text(&found.full)?;
    let ticked = crate::notes::tick(&text, body.line, &body.text, body.done).map_err(|why| ApiError::new(StatusCode::CONFLICT, why))?;
    save_note(&state, &user, found.rel.clone(), ticked).await?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct NoteMetaBody {
    path: String,
    /// A colour from `notes::COLORS`, or "" for none. Left out: unchanged.
    color: Option<String>,
    pinned: Option<bool>,
    /// "2026-11-08 09:00" (or with a T), or "" for no reminder. Left out: unchanged.
    remind: Option<String>,
}

/// A note's colour and pin, kept in its front matter.
async fn note_meta(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<NoteMetaBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_write(&state)?;
    let found = note_at(&state, &body.path)?;
    let text = read_note_text(&found.full)?;
    let mut changes: Vec<(&str, Option<&str>)> = Vec::new();
    if let Some(color) = body.color.as_deref() {
        if !color.is_empty() && !crate::notes::COLORS.contains(&color) {
            return Err(ApiError::new(StatusCode::BAD_REQUEST, "Choose one of the note colours"));
        }
        changes.push(("color", (!color.is_empty()).then_some(color)));
    }
    if let Some(pinned) = body.pinned {
        changes.push(("pinned", pinned.then_some("true")));
    }
    let remind = match body.remind.as_deref().map(str::trim) {
        Some("") => Some(None),
        Some(text) => Some(Some(crate::notes::reminder_time(text).ok_or_else(|| ApiError::new(StatusCode::BAD_REQUEST, "Give the reminder as a date and time"))?)),
        None => None,
    };
    if let Some(remind) = &remind {
        changes.push(("remind", remind.as_deref()));
    }
    let changed = crate::notes::set_matter(&text, &changes);
    if changed != text {
        save_note(&state, &user, found.rel.clone(), changed).await?;
    }
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct ArchiveNoteBody {
    path: String,
    archived: bool,
}

/// Moves a note into the notes folder's Archive, or back to the top of the notes folder.
async fn archive_note(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<ArchiveNoteBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_write(&state)?;
    let found = note_at(&state, &body.path)?;
    let (folder, _) = notes_dir(&state, false)?;
    let archive = format!("{folder}/{}", crate::notes::ARCHIVE);
    if body.archived {
        match files::make_dir(&state.root, &folder, crate::notes::ARCHIVE) {
            Ok(()) | Err(files::FileError::AlreadyExists) => {}
            Err(err) => return Err(ApiError::from(err)),
        }
    }
    let dest = if body.archived { archive } else { folder };
    let (root, from, into) = (state.root.clone(), found.rel.clone(), dest.clone());
    let moved = tokio::task::spawn_blocking(move || files::move_entry(&root, &from, &into))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not move the note"))?
        .map_err(ApiError::from)?;
    rewrite_meta(&state, &found.rel, &moved);
    record(&state, &user, if body.archived { "note-archive" } else { "note-unarchive" }, &moved);
    Ok(Json(json!({ "path": moved })))
}

/// Today's daily note (`Daily/2026-11-07.md`), made from `Templates/Daily.md` when there is
/// one ({{date}} becomes the day).
async fn daily_note(State(state): State<std::sync::Arc<AppState>>, headers: HeaderMap) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, access) = require_access(&state, &headers)?;
    require_write(&state)?;
    check_access(&state, &access, &format!("{}/{}", notes_folder(&state), crate::notes::DAILY), Need::Write)?;
    let (folder, full) = notes_dir(&state, true)?;
    match files::make_dir(&state.root, &folder, crate::notes::DAILY) {
        Ok(()) | Err(files::FileError::AlreadyExists) => {}
        Err(err) => return Err(ApiError::from(err)),
    }
    let day = chrono::Local::now().format("%Y-%m-%d").to_string();
    let rel = format!("{folder}/{}/{day}.md", crate::notes::DAILY);
    let target = full.join(crate::notes::DAILY).join(format!("{day}.md"));
    if !target.exists() {
        let template = std::fs::read_to_string(full.join(crate::notes::TEMPLATES).join("Daily.md")).ok();
        let text = template.map_or_else(|| format!("# {day}\n\n"), |template| template.replace("{{date}}", &day));
        use std::io::Write;
        if let Ok(mut file) = std::fs::OpenOptions::new().write(true).create_new(true).open(&target) {
            file.write_all(text.as_bytes()).map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not make the daily note"))?;
            record(&state, &user, "note-create", &rel);
        }
    }
    Ok(Json(json!({ "path": rel })))
}

#[derive(Deserialize)]
struct NotesFolderBody {
    folder: String,
}

/// Where the notes are kept (administrators).
async fn set_notes_folder(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<NotesFolderBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_admin(&user)?;
    let folder = body.folder.trim().trim_matches('/').to_string();
    let found = files::resolve(&state.root, &folder)?;
    if found.rel.is_empty() || !found.full.is_dir() || files::is_under_trash(&found.rel) {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "Choose a folder inside the library"));
    }
    {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        db::set_setting(&conn, crate::notes::SETTING, Some(&found.rel)).map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?;
    }
    record(&state, &user, "notes-folder", &found.rel);
    Ok(Json(json!({ "folder": found.rel })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WorkspaceFoldersBody {
    workspace_ids: Vec<i64>,
    folders: Vec<String>,
    action: Option<String>,
}

/// Shows everything in some folders (now and later) in workspaces, or stops, from the folders'
/// side. The same as editing each workspace's folders, so only administrators can.
async fn workspace_folders_change(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<WorkspaceFoldersBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_admin(&user)?;
    if body.workspace_ids.is_empty() || body.folders.is_empty() {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "Choose a workspace and a folder"));
    }
    let add = body.action.as_deref() != Some("remove");
    let folders = if add {
        workspace_folders(&state, &body.folders)?
    } else {
        body.folders.iter().map(|folder| folder.trim().trim_matches('/').to_string()).collect()
    };
    let (changed, workspaces) = {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        let changed = crate::workspaces::change_folders(&conn, &body.workspace_ids, &folders, add)?;
        (changed, crate::workspaces::list(&conn)?)
    };
    let names: Vec<&str> = workspaces.iter().filter(|space| body.workspace_ids.contains(&space.id)).map(|space| space.name.as_str()).collect();
    record(&state, &user, if add { "workspace-folder-add" } else { "workspace-folder-remove" }, &format!("{} → {}", folders.join(", "), names.join(", ")));
    Ok(Json(json!({ "changed": changed, "workspaces": workspaces })))
}

#[derive(Deserialize)]
struct WorkspaceFolderMembershipBody {
    folders: Vec<String>,
}

/// Where some folders stand in each workspace, for the folders' Show in workspace dialog.
async fn workspace_folder_membership(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<WorkspaceFolderMembershipBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    require_user(&state, &headers)?;
    let folders: Vec<String> = body.folders.iter().take(1000).map(|folder| folder.trim().trim_matches('/').to_string()).collect();
    let conn = own_connection(&state)?;
    Ok(Json(json!({ "workspaces": crate::workspaces::folder_membership(&conn, &folders)?, "total": folders.len() })))
}

#[derive(Deserialize)]
struct WorkspaceBody {
    id: Option<i64>,
    name: Option<String>,
    folders: Option<Vec<String>>,
}

/// A workspace's folders, checked to be folders in the library.
fn workspace_folders(state: &AppState, raw: &[String]) -> Result<Vec<String>, ApiError> {
    let folders = crate::workspaces::normalize_folders(raw)?;
    for folder in &folders {
        let not_folder = || ApiError::new(StatusCode::BAD_REQUEST, format!("“{folder}” is not a folder in the library"));
        let target = files::resolve(&state.root, folder).map_err(|_| not_folder())?;
        if !target.full.is_dir() {
            return Err(not_folder());
        }
        if files::is_under_trash(&target.rel) {
            return Err(ApiError::new(StatusCode::BAD_REQUEST, "Folders in the Trash cannot be in a workspace"));
        }
    }
    Ok(folders)
}

async fn create_workspace(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<WorkspaceBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_admin(&user)?;
    let folders = workspace_folders(&state, body.folders.as_deref().unwrap_or_default())?;
    let workspace = {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        let id = crate::workspaces::create(&conn, body.name.as_deref().unwrap_or_default(), &folders)?;
        crate::workspaces::get(&conn, id)?
    };
    record(&state, &user, "workspace-create", &workspace.name);
    Ok(Json(json!({ "workspace": workspace })))
}

async fn update_workspace(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<WorkspaceBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_admin(&user)?;
    let id = body.id.ok_or_else(|| ApiError::new(StatusCode::BAD_REQUEST, "Choose a workspace"))?;
    let folders = body.folders.as_deref().map(|raw| workspace_folders(&state, raw)).transpose()?;
    let workspace = {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        crate::workspaces::update(&conn, id, body.name.as_deref(), folders.as_deref())?;
        crate::workspaces::get(&conn, id)?
    };
    record(&state, &user, "workspace-update", &workspace.name);
    Ok(Json(json!({ "workspace": workspace })))
}

#[derive(Deserialize)]
struct WorkspaceIdQuery {
    id: i64,
}

async fn delete_workspace(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<WorkspaceIdQuery>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_admin(&user)?;
    let name = {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        let name = crate::workspaces::get(&conn, query.id)?.name;
        crate::workspaces::delete(&conn, query.id)?;
        name
    };
    record(&state, &user, "workspace-delete", &name);
    Ok(Json(json!({ "ok": true })))
}

async fn all_tags(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(scope): Query<WorkspaceQuery>,
) -> Result<impl IntoResponse, ApiError> {
    let (_, access) = require_access(&state, &headers)?;
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    let workspace = scope.check(&conn, &access)?;
    let tags = crate::albums::tags(&conn, &workspace)?;
    Ok(Json(json!({ "tags": tags.into_iter().map(|(tag, count)| json!({ "tag": tag, "count": count })).collect::<Vec<_>>() })))
}

#[derive(Deserialize)]
struct GalleryTagQuery {
    tag: String,
}

async fn gallery_tag(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<GalleryTagQuery>,
    Query(scope): Query<WorkspaceQuery>,
) -> Result<impl IntoResponse, ApiError> {
    let (_, access) = require_access(&state, &headers)?;
    let items = {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        let workspace = scope.check(&conn, &access)?;
        crate::albums::tagged(&conn, query.tag.trim(), &workspace)?
    };
    let items: Vec<_> = gallery_items(&state, items, true)
        .into_iter()
        .filter(|item| matches!(item["kind"].as_str(), Some("image" | "video" | "svg")))
        .collect();
    Ok(Json(json!({ "items": items })))
}

async fn raw(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<PathQuery>,
) -> Result<Response, ApiError> {
    require_user(&state, &headers)?;
    let root = state.root.clone();
    let rel = rel_of(&query.path);
    let download = flag(&query.download);
    let resolved = files::resolve(&root, &rel)?;
    if resolved.full.is_dir() {
        return Err(FileError::IsADirectory.into());
    }
    let name = resolved
        .full
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "file".to_string());
    send_file(&headers, &resolved.full, &name, download).await
}

/// Sends the file at `full` as `name` (whose extension picks its type), answering ranges.
pub(crate) async fn send_file(headers: &HeaderMap, full: &std::path::Path, name: &str, download: bool) -> Result<Response, ApiError> {
    let meta = tokio::fs::metadata(full)
        .await
        .map_err(|_| ApiError::from(FileError::NotFound))?;
    let total = meta.len();
    let mime = raw_media_type(std::path::Path::new(name), name);
    let sandbox = files::active_content(name);
    let range_header = headers
        .get(header::RANGE)
        .and_then(|value| value.to_str().ok())
        .map(|s| s.to_string());
    let span = match range_request(range_header.as_deref(), total) {
        RangeReq::Full => None,
        RangeReq::Partial(span) => Some(span),
        RangeReq::Unsatisfiable => {
            return Ok((
                StatusCode::RANGE_NOT_SATISFIABLE,
                [(header::CONTENT_RANGE, format!("bytes */{total}"))],
            )
                .into_response());
        }
    };
    let mut file = tokio::fs::File::open(full)
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not open the file"))?;
    let (status, start, len) = if let Some(span) = span {
        file.seek(std::io::SeekFrom::Start(span.start))
            .await
            .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not read the file"))?;
        (StatusCode::PARTIAL_CONTENT, span.start, span.len)
    } else {
        (StatusCode::OK, 0, total)
    };
    let stream = ReaderStream::new(file.take(len));
    let body = Body::from_stream(stream);
    let mut response = Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, &mime)
        .header(header::CONTENT_LENGTH, len)
        .header(header::ACCEPT_RANGES, "bytes")
        .header(
            header::CONTENT_DISPOSITION,
            files::content_disposition(name, download || mime == "application/octet-stream"),
        )
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(header::CACHE_CONTROL, "private, max-age=60");
    if status == StatusCode::PARTIAL_CONTENT {
        let end = start + len.saturating_sub(1);
        response = response.header(
            header::CONTENT_RANGE,
            format!("bytes {start}-{end}/{total}"),
        );
    }
    if sandbox {
        response = response.header(
            header::CONTENT_SECURITY_POLICY,
            "sandbox; default-src 'none'",
        );
    }
    response
        .body(body)
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not send the file"))
}

fn raw_media_type(path: &std::path::Path, name: &str) -> String {
    let kind = files::kind_of(name);
    if extension_of(name).as_str() == "dxf" {
        return "text/plain; charset=utf-8".to_string();
    }
    if kind == "text" || matches!(extension_of(name).as_str(), "html" | "htm" | "xhtml" | "xml" | "js" | "mjs")
    {
        return "text/plain; charset=utf-8".to_string();
    }
    if kind == "svg" {
        return "image/svg+xml".to_string();
    }
    if kind == "model3d" {
        return match extension_of(name).as_str() {
            "obj" => "model/obj".to_string(),
            "stl" => "model/stl".to_string(),
            "gltf" => "model/gltf+json".to_string(),
            "glb" => "model/gltf-binary".to_string(),
            "ply" => "model/ply".to_string(),
            "3mf" => "model/3mf".to_string(),
            _ => "application/octet-stream".to_string(),
        };
    }
    mime_guess::from_path(path)
        .first_raw()
        .unwrap_or(if matches!(kind, "image" | "video" | "audio" | "pdf") {
            match kind {
                "pdf" => "application/pdf",
                "image" => "application/octet-stream",
                "video" => "video/mp4",
                "audio" => "audio/mpeg",
                _ => "application/octet-stream",
            }
        } else {
            "application/octet-stream"
        })
        .to_string()
}

fn extension_of(name: &str) -> String {
    std::path::Path::new(&name.to_ascii_lowercase())
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or("")
        .to_string()
}

enum RangeReq {
    Full,
    Partial(ByteSpan),
    Unsatisfiable,
}

struct ByteSpan {
    start: u64,
    len: u64,
}

fn range_request(header: Option<&str>, total: u64) -> RangeReq {
    let Some(header) = header else {
        return RangeReq::Full;
    };
    let Some(spec) = header.trim().strip_prefix("bytes=") else {
        return RangeReq::Full;
    };
    if spec.contains(',') || total == 0 {
        return RangeReq::Full;
    }
    let Some((start, end)) = spec.split_once('-') else {
        return RangeReq::Full;
    };
    if start.is_empty() {
        let Ok(suffix) = end.parse::<u64>() else {
            return RangeReq::Full;
        };
        if suffix == 0 {
            return RangeReq::Unsatisfiable;
        }
        let len = suffix.min(total);
        return RangeReq::Partial(ByteSpan {
            start: total - len,
            len,
        });
    }
    let Ok(start) = start.parse::<u64>() else {
        return RangeReq::Full;
    };
    if start >= total {
        return RangeReq::Unsatisfiable;
    }
    let end_incl = if end.is_empty() {
        total - 1
    } else {
        match end.parse::<u64>() {
            Ok(value) => value.min(total - 1),
            Err(_) => return RangeReq::Full,
        }
    };
    if end_incl < start {
        return RangeReq::Unsatisfiable;
    }
    RangeReq::Partial(ByteSpan {
        start,
        len: end_incl - start + 1,
    })
}

async fn thumb(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<PathQuery>,
) -> Result<Response, ApiError> {
    require_user(&state, &headers)?;
    let root = state.root.clone();
    let cache = state.thumbs.clone();
    let rel = rel_of(&query.path);
    let ffmpeg = state.ffmpeg;
    let (content_type, image) = tokio::task::spawn_blocking(move || -> Result<(&'static str, Vec<u8>), String> {
        let resolved = files::resolve(&root, &rel).map_err(|_| "Not found".to_string())?;
        if resolved.full.is_dir() {
            return Err("Not found".into());
        }
        let name = resolved
            .full
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        if !files::can_thumb(&name, ffmpeg) {
            return Err("No thumbnail".into());
        }
        let video = files::kind_of(&name) == "video";
        let cached = thumbs::ensure(&resolved.full, &cache, video)?;
        Ok((thumbs::content_type(&cached), thumbs::read_cached(&cached)?))
    })
    .await
    .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not make a thumbnail"))?
    .map_err(|_| ApiError::new(StatusCode::NOT_FOUND, "No thumbnail"))?;
    Ok((
        [
            (header::CONTENT_TYPE, content_type),
            (header::CACHE_CONTROL, "private, max-age=86400"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        image,
    )
        .into_response())
}

/// A song's title, artist, album, length, and whether it has a cover picture.
async fn audio_info(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<PathQuery>,
) -> Result<impl IntoResponse, ApiError> {
    require_user(&state, &headers)?;
    let resolved = files::resolve(&state.root, &rel_of(&query.path))?;
    let dir = resolved.rel.rsplit_once('/').map_or(String::new(), |(dir, _)| format!("{dir}/"));
    let mut info = tokio::task::spawn_blocking(move || crate::audio_info::info(&resolved.full))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not read the song"))?;
    // The lyrics file as a library path, for the page to read.
    info.lrc = info.lrc.map(|name| format!("{dir}{name}"));
    Ok(Json(info))
}

/// Every song in a folder and its subfolders, in album order, for the music player.
async fn music_folder(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<PathQuery>,
) -> Result<impl IntoResponse, ApiError> {
    require_user(&state, &headers)?;
    let root = state.root.clone();
    let rel = rel_of(&query.path);
    let (songs, truncated) = tokio::task::spawn_blocking(move || crate::music::songs_in(&root, &rel))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not look through the folder"))?
        .map_err(ApiError::from)?;
    Ok(Json(json!({ "songs": songs, "truncated": truncated })))
}

/// A song's cover picture (its own, or the folder's).
async fn audio_cover(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<PathQuery>,
) -> Result<Response, ApiError> {
    require_user(&state, &headers)?;
    let resolved = files::resolve(&state.root, &rel_of(&query.path))?;
    let (bytes, mime) = tokio::task::spawn_blocking(move || crate::audio_info::cover(&resolved.full))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not read the song"))?
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "No cover picture"))?;
    // Only pictures: anything else claimed by the file is sent as plain bytes.
    let mime = if mime.starts_with("image/") && !mime.contains("svg") { mime } else { "application/octet-stream".to_string() };
    Ok((
        [
            (header::CONTENT_TYPE, mime),
            (header::CACHE_CONTROL, "private, max-age=3600".to_string()),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
        ],
        bytes,
    )
        .into_response())
}

/// A video's subtitle files beside it, and (with ffmpeg) its codecs, size, and length, for
/// playing it through the converter.
async fn video_probe(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<PathQuery>,
) -> Result<impl IntoResponse, ApiError> {
    require_user(&state, &headers)?;
    let resolved = files::resolve(&state.root, &rel_of(&query.path))?;
    let ffmpeg = state.ffmpeg;
    let (streams, subtitles) = tokio::task::spawn_blocking(move || {
        let streams = if ffmpeg { crate::media_stream::probe(&resolved.full) } else { None };
        (streams, crate::media_stream::subtitles_beside(&resolved.full, &resolved.rel))
    })
    .await
    .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not read the video"))?;
    Ok(Json(json!({ "ffmpeg": ffmpeg, "streams": streams, "subtitles": subtitles })))
}

#[derive(Deserialize)]
struct StreamQuery {
    path: Option<String>,
    start: Option<f64>,
}

/// `ffmpeg`'s output, ending it when the stream is dropped (the viewer moved on or closed it).
struct ChildOutput {
    _child: tokio::process::Child,
    out: tokio::process::ChildStdout,
}

impl AsyncRead for ChildOutput {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.out).poll_read(cx, buf)
    }
}

/// A video the browser cannot play, as a streaming MP4 from `start` seconds (see `media_stream`).
async fn video_stream(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<StreamQuery>,
) -> Result<Response, ApiError> {
    require_user(&state, &headers)?;
    if !state.ffmpeg {
        return Err(ApiError::new(StatusCode::NOT_IMPLEMENTED, "Install ffmpeg to play this video"));
    }
    let resolved = files::resolve(&state.root, &rel_of(&query.path))?;
    if resolved.full.is_dir() {
        return Err(FileError::IsADirectory.into());
    }
    let full = resolved.full.clone();
    let streams = tokio::task::spawn_blocking(move || crate::media_stream::probe(&full))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not read the video"))?
        .ok_or_else(|| ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "Could not read the video"))?;
    if streams.video.is_none() {
        return Err(ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "This file has no video"));
    }
    let start = query.start.unwrap_or(0.0).max(0.0);
    let mut child = tokio::process::Command::new("ffmpeg")
        .args(crate::media_stream::stream_arguments(&resolved.full, start, &streams))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not start ffmpeg"))?;
    let out = child.stdout.take().ok_or_else(|| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not start ffmpeg"))?;
    let body = Body::from_stream(ReaderStream::new(ChildOutput { _child: child, out }));
    Response::builder()
        .header(header::CONTENT_TYPE, "video/mp4")
        .header(header::CACHE_CONTROL, "no-store")
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .body(body)
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not send the video"))
}

#[derive(Deserialize)]
struct SubtitleQuery {
    path: Option<String>,
    shift: Option<f64>,
    /// A subtitle track inside the video at `path`.
    track: Option<usize>,
}

/// A subtitle file (.srt or .vtt) as WebVTT, moved earlier by `shift` seconds.
async fn subtitles(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<SubtitleQuery>,
) -> Result<Response, ApiError> {
    require_user(&state, &headers)?;
    let resolved = files::resolve(&state.root, &rel_of(&query.path))?;
    if let Some(track) = query.track {
        if !state.ffmpeg {
            return Err(ApiError::new(StatusCode::NOT_IMPLEMENTED, "Install ffmpeg to show subtitles kept inside videos"));
        }
        let output = tokio::time::timeout(
            Duration::from_secs(120),
            tokio::process::Command::new("ffmpeg")
                .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-i"])
                .arg(&resolved.full)
                .args(["-map", &format!("0:s:{track}"), "-f", "webvtt", "pipe:1"])
                .stdin(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .kill_on_drop(true)
                .output(),
        )
        .await
        .map_err(|_| ApiError::new(StatusCode::GATEWAY_TIMEOUT, "Reading the subtitles took too long"))?
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not start ffmpeg"))?;
        let text = crate::media_stream::to_webvtt(&output.stdout, query.shift.unwrap_or(0.0));
        return Ok(([(header::CONTENT_TYPE, "text/vtt; charset=utf-8"), (header::CACHE_CONTROL, "private, max-age=600"), (header::X_CONTENT_TYPE_OPTIONS, "nosniff")], text).into_response());
    }
    let extension = extension_of(&resolved.rel);
    if !matches!(extension.as_str(), "srt" | "vtt" | "ass" | "ssa") {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "Only .srt, .vtt, .ass, and .ssa subtitles are read"));
    }
    let meta = tokio::fs::metadata(&resolved.full).await.map_err(|_| ApiError::from(FileError::NotFound))?;
    if meta.len() > 10 * 1024 * 1024 {
        return Err(ApiError::new(StatusCode::PAYLOAD_TOO_LARGE, "This subtitle file is too large"));
    }
    let bytes = tokio::fs::read(&resolved.full).await.map_err(|_| ApiError::from(FileError::NotFound))?;
    let text = crate::media_stream::to_webvtt(&bytes, query.shift.unwrap_or(0.0));
    Ok((
        [
            (header::CONTENT_TYPE, "text/vtt; charset=utf-8"),
            (header::CACHE_CONTROL, "private, max-age=60"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        text,
    )
        .into_response())
}

/// An office document, presentation, or spreadsheet without a viewer of its own, as structure
/// for the page to draw (see `documents`).
async fn document_view(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<PathQuery>,
) -> Result<impl IntoResponse, ApiError> {
    require_user(&state, &headers)?;
    let resolved = files::resolve(&state.root, &rel_of(&query.path))?;
    let view = tokio::task::spawn_blocking(move || crate::documents::view(&resolved.full))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not read the document"))?
        .map_err(|err| ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, err))?;
    Ok(Json(view))
}

#[derive(Deserialize)]
struct IndexQuery {
    path: Option<String>,
    index: usize,
}

/// A picture from inside an older Word or PowerPoint file.
async fn document_picture(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<IndexQuery>,
) -> Result<Response, ApiError> {
    require_user(&state, &headers)?;
    let resolved = files::resolve(&state.root, &rel_of(&query.path))?;
    let index = query.index;
    let (bytes, media) = tokio::task::spawn_blocking(move || crate::documents::picture(&resolved.full, index))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not read the document"))?
        .map_err(|err| ApiError::new(StatusCode::NOT_FOUND, err))?;
    Ok(([(header::CONTENT_TYPE, media), (header::CACHE_CONTROL, "private, max-age=3600"), (header::X_CONTENT_TYPE_OPTIONS, "nosniff")], bytes).into_response())
}

/// An Illustrator file saved with PDF compatibility (most are), as the PDF it is inside.
async fn document_pdf(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<PathQuery>,
) -> Result<Response, ApiError> {
    require_user(&state, &headers)?;
    let resolved = files::resolve(&state.root, &rel_of(&query.path))?;
    let bytes = tokio::fs::read(&resolved.full).await.map_err(|_| ApiError::from(FileError::NotFound))?;
    // The PDF part may follow a short header; it runs to the end of the file.
    let start = bytes.windows(5).take(1024).position(|w| w == b"%PDF-").ok_or_else(|| ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "This file was not saved with PDF compatibility, so it cannot be shown"))?;
    Ok((
        [
            (header::CONTENT_TYPE, "application/pdf"),
            (header::CACHE_CONTROL, "private, max-age=300"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::CONTENT_SECURITY_POLICY, "default-src 'none'; frame-ancestors 'self'"),
        ],
        bytes[start..].to_vec(),
    )
        .into_response())
}

/// How many pages a DjVu book has.
async fn djvu_info(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<PathQuery>,
) -> Result<impl IntoResponse, ApiError> {
    require_user(&state, &headers)?;
    let resolved = files::resolve(&state.root, &rel_of(&query.path))?;
    let pages = tokio::task::spawn_blocking(move || crate::books::djvu_pages(&resolved.full))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not read the book"))?
        .map_err(|err| ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, err))?;
    Ok(Json(json!({ "pages": pages })))
}

#[derive(Deserialize)]
struct DjvuPageQuery {
    path: Option<String>,
    page: usize,
    width: Option<u32>,
}

/// One page of a DjVu book, drawn as a PNG.
async fn djvu_page(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<DjvuPageQuery>,
) -> Result<Response, ApiError> {
    require_user(&state, &headers)?;
    let resolved = files::resolve(&state.root, &rel_of(&query.path))?;
    let (page, width) = (query.page, query.width.unwrap_or(1200));
    let png = tokio::task::spawn_blocking(move || crate::books::djvu_page(&resolved.full, page, width))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not draw the page"))?
        .map_err(|err| ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, err))?;
    Ok(([(header::CONTENT_TYPE, "image/png"), (header::CACHE_CONTROL, "private, max-age=86400"), (header::X_CONTENT_TYPE_OPTIONS, "nosniff")], png).into_response())
}

#[derive(Deserialize)]
struct ArchiveEntryQuery {
    path: Option<String>,
    entry: String,
    download: Option<String>,
}

/// One file from inside an archive (or a document, comic, or e-book, which are archives
/// inside), shown in the browser or downloaded.
async fn archive_entry(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<ArchiveEntryQuery>,
) -> Result<Response, ApiError> {
    require_user(&state, &headers)?;
    let resolved = files::resolve(&state.root, &rel_of(&query.path))?;
    let archive_name = resolved.full.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let wanted = query.entry.clone();
    let bytes = tokio::task::spawn_blocking(move || crate::archives::read(&resolved.full, &archive_name, &wanted, 256 * 1024 * 1024))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not read the archive"))?
        .map_err(|err| ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, err))?;
    let name = query.entry.rsplit('/').next().unwrap_or(&query.entry).to_string();
    let mime = mime_guess::from_path(&name).first_raw().unwrap_or("application/octet-stream");
    let active = files::active_content(&name);
    // Pages, scripts, and the like are shown as text, never run.
    let mime = if active || mime.starts_with("text/") { "text/plain; charset=utf-8" } else { mime };
    // The browser's PDF viewer needs to run in its frame; anything else is sandboxed.
    let policy = if mime == "application/pdf" { "default-src 'none'; frame-ancestors 'self'" } else { "sandbox; default-src 'none'; img-src 'self' data:; style-src 'unsafe-inline'" };
    Response::builder()
        .header(header::CONTENT_TYPE, mime)
        .header(header::CONTENT_DISPOSITION, files::content_disposition(&name, flag(&query.download) || mime == "application/octet-stream"))
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(header::CACHE_CONTROL, "private, max-age=300")
        .header(header::CONTENT_SECURITY_POLICY, policy)
        .body(Body::from(bytes))
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not send the file"))
}

#[derive(Deserialize)]
struct MailQuery {
    path: Option<String>,
    /// A message of a mailbox (.mbox).
    message: Option<usize>,
}

/// A saved e-mail (.eml or .msg, or a message of a .mbox): its sender, recipients, date,
/// text, and attachments.
async fn mail_view(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<MailQuery>,
) -> Result<impl IntoResponse, ApiError> {
    require_user(&state, &headers)?;
    let resolved = files::resolve(&state.root, &rel_of(&query.path))?;
    let message = query.message;
    let mail = tokio::task::spawn_blocking(move || crate::mail::read(&resolved.full, message))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not read the mail"))?
        .map_err(|err| ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, err))?;
    Ok(Json(mail))
}

/// A mail's HTML body, for a sandboxed frame: no scripts, no forms, and no pictures from the
/// internet (only those sent with the mail).
async fn mail_html(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<MailQuery>,
) -> Result<Response, ApiError> {
    require_user(&state, &headers)?;
    let rel = rel_of(&query.path);
    let resolved = files::resolve(&state.root, &rel)?;
    let encoded: String = url_encode(&resolved.rel);
    let message = query.message;
    let in_mailbox = message.map(|m| format!("&message={m}")).unwrap_or_default();
    let html = tokio::task::spawn_blocking(move || crate::mail::html(&resolved.full, message, |index| format!("/api/mail/attachment?path={encoded}&index={index}{in_mailbox}")))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not read the mail"))?
        .map_err(|err| ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, err))?;
    Ok((
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (header::CACHE_CONTROL, "private, max-age=60"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (
                header::CONTENT_SECURITY_POLICY,
                "sandbox allow-same-origin allow-popups allow-popups-to-escape-sandbox; default-src 'none'; img-src 'self' data:; style-src 'unsafe-inline'; font-src data:; frame-ancestors 'self'; form-action 'none'",
            ),
        ],
        html,
    )
        .into_response())
}

#[derive(Deserialize)]
struct MailAttachmentQuery {
    path: Option<String>,
    index: usize,
    message: Option<usize>,
    download: Option<String>,
}

/// One attachment of a saved e-mail, shown (pictures, PDFs, text) or downloaded.
async fn mail_attachment(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<MailAttachmentQuery>,
) -> Result<Response, ApiError> {
    require_user(&state, &headers)?;
    let resolved = files::resolve(&state.root, &rel_of(&query.path))?;
    let (index, message) = (query.index, query.message);
    let (name, mime, bytes) = tokio::task::spawn_blocking(move || crate::mail::attachment(&resolved.full, message, index))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not read the mail"))?
        .map_err(|err| ApiError::new(StatusCode::NOT_FOUND, err))?;
    let safe = matches!(mime.as_str(), "image/png" | "image/jpeg" | "image/gif" | "image/webp" | "application/pdf" | "text/plain");
    let mime = if safe { mime } else { "application/octet-stream".to_string() };
    let policy = if mime == "application/pdf" { "default-src 'none'; frame-ancestors 'self'" } else { "sandbox; default-src 'none'" };
    Response::builder()
        .header(header::CONTENT_TYPE, &mime)
        .header(header::CONTENT_DISPOSITION, files::content_disposition(&name, flag(&query.download) || !safe))
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(header::CACHE_CONTROL, "private, max-age=300")
        .header(header::CONTENT_SECURITY_POLICY, policy)
        .body(Body::from(bytes))
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not send the attachment"))
}

/// A map tile for drawing GPS tracks on (see `map_tiles`): "/api/map/tile/z/x/y.png".
async fn map_tile(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    axum::extract::Path((z, x, y)): axum::extract::Path<(u32, u32, String)>,
) -> Result<Response, ApiError> {
    require_user(&state, &headers)?;
    let y: u32 = y.trim_end_matches(".png").parse().map_err(|_| ApiError::new(StatusCode::NOT_FOUND, "There is no such map tile"))?;
    let cache = state.db_path.parent().map(|dir| dir.join("map-tiles")).unwrap_or_else(|| PathBuf::from("map-tiles"));
    let bytes = tokio::task::spawn_blocking(move || crate::map_tiles::tile(&cache, z, x, y))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not get the map"))?
        .map_err(|err| ApiError::new(StatusCode::BAD_GATEWAY, err))?;
    Ok((
        [
            (header::CONTENT_TYPE, "image/png"),
            (header::CACHE_CONTROL, "private, max-age=604800"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        bytes,
    )
        .into_response())
}

#[derive(Deserialize)]
struct MailboxQuery {
    path: Option<String>,
    from: Option<usize>,
    count: Option<usize>,
}

/// A page of a mailbox's messages (sender, subject, date), and how many it holds.
async fn mailbox_view(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<MailboxQuery>,
) -> Result<impl IntoResponse, ApiError> {
    require_user(&state, &headers)?;
    let resolved = files::resolve(&state.root, &rel_of(&query.path))?;
    let (from, count) = (query.from.unwrap_or(0), query.count.unwrap_or(100).min(500));
    let (total, messages) = tokio::task::spawn_blocking(move || crate::mail::mailbox(&resolved.full, from, count))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not read the mailbox"))?
        .map_err(|err| ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, err))?;
    Ok(Json(json!({ "total": total, "messages": messages })))
}

/// An Apple property list (XML or binary) as JSON, for the page to show as a tree.
async fn plist_view(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<PathQuery>,
) -> Result<impl IntoResponse, ApiError> {
    require_user(&state, &headers)?;
    let resolved = files::resolve(&state.root, &rel_of(&query.path))?;
    let value = tokio::task::spawn_blocking(move || -> Result<serde_json::Value, String> {
        if std::fs::metadata(&resolved.full).map(|m| m.len()).unwrap_or(0) > 50 * 1024 * 1024 {
            return Err("This property list is too large to show".into());
        }
        let value = plist::Value::from_file(&resolved.full).map_err(|_| "This property list could not be read".to_string())?;
        Ok(plist_json(value))
    })
    .await
    .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not read the file"))?
    .map_err(|err| ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, err))?;
    Ok(Json(value))
}

/// A property list value as JSON: dates as text, data as its size and first bytes in hex.
fn plist_json(value: plist::Value) -> serde_json::Value {
    match value {
        plist::Value::Array(items) => serde_json::Value::Array(items.into_iter().map(plist_json).collect()),
        plist::Value::Dictionary(dict) => serde_json::Value::Object(dict.into_iter().map(|(k, v)| (k, plist_json(v))).collect()),
        plist::Value::Boolean(b) => json!(b),
        plist::Value::Data(bytes) => json!(format!("<{} bytes: {}{}>", bytes.len(), hex::encode(&bytes[..bytes.len().min(16)]), if bytes.len() > 16 { "…" } else { "" })),
        plist::Value::Date(date) => json!(date.to_xml_format()),
        plist::Value::Real(n) => json!(n),
        plist::Value::Integer(n) => n.as_signed().map(|n| json!(n)).or_else(|| n.as_unsigned().map(|n| json!(n))).unwrap_or(serde_json::Value::Null),
        plist::Value::String(s) => json!(s),
        plist::Value::Uid(uid) => json!(format!("UID {}", uid.get())),
        _ => serde_json::Value::Null,
    }
}

/// A font's family, style, version, and designer.
async fn font_info(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<PathQuery>,
) -> Result<impl IntoResponse, ApiError> {
    require_user(&state, &headers)?;
    let resolved = files::resolve(&state.root, &rel_of(&query.path))?;
    let info = tokio::task::spawn_blocking(move || crate::font_info::read(&resolved.full))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not read the font"))?
        .map_err(|err| ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, err))?;
    Ok(Json(info))
}

/// `text` for a URL's query: everything but letters, digits, and `-_.~` percent-encoded.
fn url_encode(text: &str) -> String {
    text.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { char::from(b).to_string() } else { format!("%{b:02X}") })
        .collect()
}

/// What an archive (or comic) holds.
async fn archive_list(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<PathQuery>,
) -> Result<impl IntoResponse, ApiError> {
    require_user(&state, &headers)?;
    let resolved = files::resolve(&state.root, &rel_of(&query.path))?;
    let name = resolved.full.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let (entries, more) = tokio::task::spawn_blocking(move || crate::archives::list(&resolved.full, &name, 20_000))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not read the archive"))?
        .map_err(|err| ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, err))?;
    Ok(Json(json!({ "entries": entries, "truncated": more })))
}

/// An EPUB book's title, author, chapters, and table of contents.
async fn book_info(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<PathQuery>,
) -> Result<impl IntoResponse, ApiError> {
    require_user(&state, &headers)?;
    let resolved = files::resolve(&state.root, &rel_of(&query.path))?;
    let book = tokio::task::spawn_blocking(move || crate::ebook::read(&resolved.full))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not read the book"))?
        .map_err(|err| ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, err))?;
    Ok(Json(book))
}

/// A page (or its picture, style sheet, or font) from inside an EPUB book. The path in the
/// address lets the page's own relative links work. Pages show in a sandbox: no scripts, no
/// forms, nothing loaded from elsewhere.
async fn book_part(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    axum::extract::Path((book, entry)): axum::extract::Path<(String, String)>,
) -> Result<Response, ApiError> {
    require_user(&state, &headers)?;
    if extension_of(&book) != "epub" {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "Only EPUB books are read this way"));
    }
    let resolved = files::resolve(&state.root, &book)?;
    let wanted = entry.clone();
    let bytes = tokio::task::spawn_blocking(move || crate::archives::read(&resolved.full, "book.epub", &wanted, 64 * 1024 * 1024))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not read the book"))?
        .map_err(|err| ApiError::new(StatusCode::NOT_FOUND, err))?;
    let mime = match extension_of(&entry).as_str() {
        "xhtml" | "xht" => "application/xhtml+xml; charset=utf-8".to_string(),
        "html" | "htm" => "text/html; charset=utf-8".to_string(),
        "css" => "text/css; charset=utf-8".to_string(),
        _ => mime_guess::from_path(&entry).first_raw().unwrap_or("application/octet-stream").to_string(),
    };
    // Scripts in books never run: an SVG or a script file is sent as plain text.
    let mime = if mime.contains("svg") || mime.contains("javascript") { "text/plain; charset=utf-8".to_string() } else { mime };
    Ok((
        [
            (header::CONTENT_TYPE, mime),
            (header::CACHE_CONTROL, "private, max-age=3600".to_string()),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
            (
                header::CONTENT_SECURITY_POLICY,
                "sandbox allow-same-origin; default-src 'none'; img-src 'self' data:; style-src 'self' 'unsafe-inline'; font-src 'self' data:; frame-ancestors 'self'; base-uri 'none'; form-action 'none'".to_string(),
            ),
        ],
        bytes,
    )
        .into_response())
}

/// Whether a photo moves (a Live Photo or a Motion Photo), and where its video plays from.
async fn photo_motion(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<PathQuery>,
) -> Result<impl IntoResponse, ApiError> {
    require_user(&state, &headers)?;
    let resolved = files::resolve(&state.root, &rel_of(&query.path))?;
    let rel = resolved.rel.clone();
    let found = tokio::task::spawn_blocking(move || crate::photo_formats::motion(&resolved.full))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not read the photo"))?;
    let dir = rel.rsplit_once('/').map_or(String::new(), |(dir, _)| format!("{dir}/"));
    Ok(Json(match found {
        Some(crate::photo_formats::Motion::Beside(video)) => {
            let name = video.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            json!({ "kind": "live", "url": format!("/api/raw?path={}", url_encode(&format!("{dir}{name}"))) })
        }
        Some(crate::photo_formats::Motion::Inside { .. }) => json!({ "kind": "motion", "url": format!("/api/photo/motion/video?path={}", url_encode(&rel)) }),
        None => json!({ "kind": null }),
    }))
}

/// Which of these photos move, as far as the photo index knows.
async fn photo_motion_known(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<PathsBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    require_user(&state, &headers)?;
    if body.paths.len() > files::MAX_LIST {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "Too many photos at once"));
    }
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    Ok(Json(json!({ "moving": db::moving_photos(&conn, &body.paths) })))
}

#[derive(Deserialize)]
struct UploadCheckBody {
    name: String,
    size: u64,
    sha256: String,
    /// Where it is going: it may have arrived there too recently to be indexed.
    #[serde(default)]
    folder: Option<String>,
    #[serde(default)]
    workspace: Option<i64>,
}

/// Whether the library already has a photo with these contents, before it is sent. Only files of
/// the same size are compared, each read once and its hash kept, so the whole library never has
/// to be read for this.
async fn gallery_upload_check(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<UploadCheckBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (_, access) = require_access(&state, &headers)?;
    if body.sha256.len() != 64 || !body.sha256.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "That is not a SHA-256"));
    }
    let worker = state.clone();
    let answer = tokio::task::spawn_blocking(move || {
        let state = worker;
        let sha256 = body.sha256.to_ascii_lowercase();
        let members = {
            let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
            let workspace = body.workspace.filter(|id| *id != crate::workspaces::UNSORTED);
            crate::workspaces::members(&conn, &crate::workspaces::View::of(workspace, &access)).unwrap_or_else(|_| crate::workspaces::Members::every())
        };
        let mut copies: Vec<String> = Vec::new();
        if let Some(folder) = body.folder.as_deref().map(|folder| folder.trim_matches('/')).filter(|folder| !folder.is_empty()) {
            let target = format!("{folder}/{}", safe_name(&body.name, "photo.jpg"));
            copies.extend(find_backup_copy(&state, &target, Some(body.size), Some(&sha256)));
        }
        for path in library_copies(&state, body.size, &sha256) {
            if !copies.contains(&path) && access.holds(&path) {
                copies.push(path);
            }
        }
        // The copy to mention: one in this workspace, when there is one.
        let inside = copies.iter().find(|path| members.has(path)).cloned();
        let in_workspace = inside.is_some();
        let copy = inside.or_else(|| copies.first().cloned());
        let resized = if copy.is_none() { find_resized_copy(&state, &sha256).filter(|path| access.holds(path)) } else { None };
        json!({
            "copy": copy,
            "inWorkspace": in_workspace,
            "resized": resized,
            "blocked": backup_blocked(&state, &sha256),
        })
    })
    .await
    .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not check the photo"))?;
    Ok(Json(answer))
}

#[derive(Deserialize)]
struct SizesBody {
    sizes: Vec<u64>,
}

/// Which of these sizes some file in the library (outside the Trash) has: only files of those
/// sizes can be copies, so only they need hashing before an upload.
async fn upload_same_size(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<SizesBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (_, access) = require_access(&state, &headers)?;
    if body.sizes.len() > files::MAX_LIST {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "Too many files at once"));
    }
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    let mut found: Vec<u64> = body
        .sizes
        .into_iter()
        .filter(|size| *size > 0 && db::paths_of_size(&conn, *size).iter().any(|path| !files::is_under_trash(path) && access.holds(path)))
        .collect();
    found.sort_unstable();
    found.dedup();
    Ok(Json(json!({ "sizes": found })))
}

#[derive(Deserialize)]
struct DuplicatesBody {
    files: Vec<DuplicateQuestion>,
}

#[derive(Deserialize)]
struct DuplicateQuestion {
    size: u64,
    sha256: String,
}

/// For each file about to be uploaded, a file in the library with exactly its contents, if any.
async fn upload_duplicates(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<DuplicatesBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (_, access) = require_access(&state, &headers)?;
    if body.files.len() > files::MAX_LIST {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "Too many files at once"));
    }
    if body.files.iter().any(|file| file.sha256.len() != 64 || !file.sha256.bytes().all(|byte| byte.is_ascii_hexdigit())) {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "That is not a SHA-256"));
    }
    let copies = tokio::task::spawn_blocking(move || {
        body.files.iter().map(|file| library_copies(&state, file.size, &file.sha256.to_ascii_lowercase()).into_iter().find(|path| access.holds(path))).collect::<Vec<_>>()
    })
    .await
    .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not check the files"))?;
    Ok(Json(json!({ "copies": copies })))
}

/// How many moving thumbnails are made at once, however many tiles are asked for.
static MOTION_CLIPS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);

/// The moving thumbnail of a Live or Motion Photo.
async fn photo_motion_clip(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<PathQuery>,
) -> Result<Response, ApiError> {
    require_user(&state, &headers)?;
    let none = || ApiError::new(StatusCode::NOT_FOUND, "No moving thumbnail");
    if !state.ffmpeg {
        return Err(none());
    }
    let resolved = files::resolve(&state.root, &rel_of(&query.path))?;
    let cache = state.thumbs.clone();
    let turn = MOTION_CLIPS.acquire().await.map_err(|_| none())?;
    let clip = tokio::task::spawn_blocking(move || thumbs::motion_clip(&resolved.full, &cache))
        .await
        .map_err(|_| none())?
        .map_err(|_| none())?;
    drop(turn);
    send_file(&headers, &clip, "motion.mp4", false).await
}

/// The video a Motion Photo keeps after its picture.
async fn photo_motion_video(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<PathQuery>,
) -> Result<Response, ApiError> {
    require_user(&state, &headers)?;
    let resolved = files::resolve(&state.root, &rel_of(&query.path))?;
    let bytes = tokio::task::spawn_blocking(move || -> Option<Vec<u8>> {
        let crate::photo_formats::Motion::Inside { start, end } = crate::photo_formats::motion(&resolved.full)? else { return None };
        let data = std::fs::read(&resolved.full).ok()?;
        data.get(start as usize..end as usize).map(<[u8]>::to_vec)
    })
    .await
    .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not read the photo"))?
    .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "This photo has no video inside"))?;
    Ok((
        [
            (header::CONTENT_TYPE, "video/mp4"),
            (header::CACHE_CONTROL, "private, max-age=3600"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        bytes,
    )
        .into_response())
}

/// A photo browsers cannot show on their own (RAW, JPEG XL, HEIC, AVIF) as a JPEG or PNG
/// they can, converted once and kept with the thumbnails.
async fn display_image(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<PathQuery>,
) -> Result<Response, ApiError> {
    require_user(&state, &headers)?;
    let root = state.root.clone();
    let cache = state.thumbs.clone();
    let rel = rel_of(&query.path);
    let (content_type, image) = tokio::task::spawn_blocking(move || -> Result<(&'static str, Vec<u8>), String> {
        let resolved = files::resolve(&root, &rel).map_err(|_| "Not found".to_string())?;
        let extension = extension_of(&resolved.full.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default());
        if resolved.full.is_dir() || !thumbs::needs_display(&extension) {
            return Err("This photo can be shown as it is".into());
        }
        let cached = thumbs::ensure_display(&resolved.full, &cache)?;
        Ok((thumbs::content_type(&cached), thumbs::read_cached(&cached)?))
    })
    .await
    .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not show the photo"))?
    .map_err(|err| ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, err))?;
    Ok((
        [
            (header::CONTENT_TYPE, content_type),
            (header::CACHE_CONTROL, "private, max-age=86400"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        image,
    )
        .into_response())
}

async fn mkdir(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<NameBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_write(&state)?;
    let root = state.root.clone();
    let parent = rel_of(&body.path);
    let name = body.name;
    let label = if parent.is_empty() { name.clone() } else { format!("{parent}/{name}") };
    let description = body.description.as_deref().map(str::trim).filter(|text| !text.is_empty()).map(String::from);
    if let Some(text) = &description {
        if text.chars().count() > crate::folder_notes::MAX_DESCRIPTION {
            return Err(ApiError::new(StatusCode::BAD_REQUEST, format!("Keep the description under {} characters", crate::folder_notes::MAX_DESCRIPTION)));
        }
    }
    tokio::task::spawn_blocking(move || files::make_dir(&root, &parent, &name))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not create the folder"))?
        .map_err(ApiError::from)?;
    invalidate_sizes(&state, &rel_of(&body.path));
    record(&state, &user, "create-folder", &label);
    if let Some(text) = description {
        let rel = files::resolve(&state.root, &label).map(|found| found.rel).unwrap_or(label.clone());
        ask_routes::save_description(&state, &user, &rel, Some(&text), None, None)?;
    }
    Ok(Json(json!({ "ok": true })))
}

async fn create_entry(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<CreateBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_write(&state)?;
    let root = state.root.clone();
    let parent = rel_of(&body.path);
    let name = body.name;
    let kind = body.kind;
    let created = tokio::task::spawn_blocking(move || files::create_file(&root, &parent, &name, &kind))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not create the file"))?
        .map_err(ApiError::from)?;
    invalidate_sizes(&state, &parent_rel_path(&created));
    record(&state, &user, "create-file", &created);
    Ok(Json(json!({ "ok": true, "path": created })))
}

/// Keeps a file as a version before it is saved over: give it the file's full path (blocking).
fn keeper(state: &AppState, user: &User, reason: &'static str) -> impl Fn(&std::path::Path) + Send + 'static {
    let (db_path, store, by) = (state.db_path.clone(), state.versions.clone(), user.username.clone());
    let root = state.root.canonicalize().unwrap_or_else(|_| state.root.clone());
    move |full: &std::path::Path| {
        let Some(rel) = full.strip_prefix(&root).ok().map(|rel| rel.to_string_lossy().replace('\\', "/")) else { return };
        let Ok(conn) = db::connect(&db_path) else { return };
        crate::versions::keep(&conn, &store, full, &rel, &by, reason);
    }
}

/// `keeper` for a library path.
fn keep_at(root: &std::path::Path, rel: &str, keep: &dyn Fn(&std::path::Path)) {
    if let Ok(found) = files::resolve(root, rel) {
        keep(&found.full);
    }
}

async fn write_entry(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<WriteBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_write(&state)?;
    let root = state.root.clone();
    let path = body.path.clone();
    let content = body.content;
    let encoding = match body.encoding.as_deref().filter(|name| !name.is_empty() && !name.eq_ignore_ascii_case("utf-8")) {
        Some(name) => Some(crate::text_encoding::by_name(name).ok_or_else(|| ApiError::new(StatusCode::BAD_REQUEST, "OwnNAS cannot save text in that character set"))?),
        None => None,
    };
    let keep = keeper(&state, &user, "edit");
    let expected = body.expected_hash.clone();
    let hash = tokio::task::spawn_blocking(move || {
        // Not kept in the history when the save is refused: nothing changes.
        if let Some(expected) = &expected {
            let now = files::sha256_file(&root, &path).unwrap_or_default();
            if !now.eq_ignore_ascii_case(expected) {
                return Err(FileError::Changed);
            }
        }
        keep_at(&root, &path, &keep);
        files::write_text_file_as(&root, &path, &content, encoding, expected.as_deref())
    })
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not save the file"))?
        .map_err(ApiError::from)?;
    invalidate_sizes(&state, &parent_rel_path(&body.path));
    record(&state, &user, "edit-file", &body.path);
    Ok(Json(json!({ "ok": true, "hash": hash })))
}

#[derive(Deserialize)]
struct WriteDocxBody {
    path: String,
    data: String,
    expected_hash: String,
}

async fn write_docx_entry(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<WriteDocxBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_write(&state)?;
    let bytes = base64_decode(&body.data)
        .map_err(|_| ApiError::new(StatusCode::BAD_REQUEST, "Invalid document data"))?;
    let root = state.root.clone();
    let path = body.path.clone();
    let keep = keeper(&state, &user, "edit");
    let hash = tokio::task::spawn_blocking(move || {
        keep_at(&root, &path, &keep);
        files::write_docx_bytes(&root, &path, &bytes, &body.expected_hash)
    })
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not save document"))?
        .map_err(ApiError::from)?;
    invalidate_sizes(&state, &parent_rel_path(&body.path));
    record(&state, &user, "edit-document", &body.path);
    Ok(Json(json!({ "ok": true, "hash": hash })))
}

#[derive(Deserialize)]
struct WriteOdtBody {
    path: String,
    data: String,
    expected_hash: String,
}

async fn write_odt_entry(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<WriteOdtBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_write(&state)?;
    let bytes = base64_decode(&body.data)
        .map_err(|_| ApiError::new(StatusCode::BAD_REQUEST, "Invalid document data"))?;
    let root = state.root.clone();
    let path = body.path.clone();
    let expected_hash = body.expected_hash.clone();
    let keep = keeper(&state, &user, "edit");
    let hash = tokio::task::spawn_blocking(move || {
        keep_at(&root, &path, &keep);
        files::write_odt_bytes(&root, &path, &bytes, &expected_hash)
    })
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not save document"))?
        .map_err(ApiError::from)?;
    invalidate_sizes(&state, &parent_rel_path(&body.path));
    record(&state, &user, "edit-document", &body.path);
    Ok(Json(json!({ "ok": true, "hash": hash })))
}

#[derive(Deserialize)]
struct WriteXlsxBody {
    path: String,
    data: String,
    expected_hash: String,
}

async fn write_xlsx_entry(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<WriteXlsxBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_write(&state)?;
    let bytes = base64_decode(&body.data)
        .map_err(|_| ApiError::new(StatusCode::BAD_REQUEST, "Invalid spreadsheet data"))?;
    let root = state.root.clone();
    let path = body.path.clone();
    let expected_hash = body.expected_hash.clone();
    let keep = keeper(&state, &user, "edit");
    let hash = tokio::task::spawn_blocking(move || {
        keep_at(&root, &path, &keep);
        files::write_xlsx_bytes(&root, &path, &bytes, &expected_hash)
    })
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not save spreadsheet"))?
        .map_err(ApiError::from)?;
    invalidate_sizes(&state, &parent_rel_path(&body.path));
    record(&state, &user, "edit-spreadsheet", &body.path);
    Ok(Json(json!({ "ok": true, "hash": hash })))
}

async fn write_image_entry(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<WriteImageBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_write(&state)?;
    let raw = body.data.trim();
    let b64 = raw
        .rsplit_once(',')
        .map(|(_, data)| data)
        .unwrap_or(raw);
    let bytes = base64_decode(b64)
        .map_err(|_| ApiError::new(StatusCode::BAD_REQUEST, "Image data is not valid base64"))?;
    let root = state.root.clone();
    let path = body.path.clone();
    let keep = keeper(&state, &user, "edit");
    tokio::task::spawn_blocking(move || {
        keep_at(&root, &path, &keep);
        files::write_image_bytes(&root, &path, &bytes)
    })
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not save the image"))?
        .map_err(ApiError::from)?;
    invalidate_sizes(&state, &parent_rel_path(&body.path));
    record(&state, &user, "edit-image", &body.path);
    Ok(Json(json!({ "ok": true })))
}

async fn convert_image_entry(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<ConvertImageBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_write(&state)?;
    let root = state.root.clone();
    let path = body.path.clone();
    let format = body.format.clone();
    let created = tokio::task::spawn_blocking(move || files::convert_image(&root, &path, &format))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not convert the image"))?
        .map_err(ApiError::from)?;
    invalidate_sizes(&state, &parent_rel_path(&created));
    record(
        &state,
        &user,
        "convert-image",
        &format!("{} → {created}", body.path),
    );
    Ok(Json(json!({ "ok": true, "path": created })))
}

async fn pdf_info(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<PathQuery>,
) -> Result<impl IntoResponse, ApiError> {
    let (_user, _) = require_user(&state, &headers)?;
    let root = state.root.clone();
    let path = rel_of(&query.path);
    let info = tokio::task::spawn_blocking(move || pdf_ops::pdf_info(&root, &path))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not read the PDF"))?
        .map_err(ApiError::from)?;
    Ok(Json(info))
}

async fn pdf_extract(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<PdfExtractBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_write(&state)?;
    let root = state.root.clone();
    let path = body.path.clone();
    let pages = body.pages.clone();
    let mode = body.mode.clone();
    let created = tokio::task::spawn_blocking(move || pdf_ops::pdf_extract(&root, &path, &pages, &mode))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not extract PDF pages"))?
        .map_err(ApiError::from)?;
    if let Some(first) = created.first() {
        invalidate_sizes(&state, &parent_rel_path(first));
    }
    record(
        &state,
        &user,
        "pdf-extract",
        &format!("{} → {} file(s)", body.path, created.len()),
    );
    Ok(Json(json!({ "ok": true, "paths": created })))
}

async fn pdf_split(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<PdfPathBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_write(&state)?;
    let root = state.root.clone();
    let path = body.path.clone();
    let created = tokio::task::spawn_blocking(move || pdf_ops::pdf_split_all(&root, &path))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not split the PDF"))?
        .map_err(ApiError::from)?;
    if let Some(first) = created.first() {
        invalidate_sizes(&state, &parent_rel_path(first));
    }
    record(
        &state,
        &user,
        "pdf-split",
        &format!("{} → {} page(s)", body.path, created.len()),
    );
    Ok(Json(json!({ "ok": true, "paths": created })))
}

async fn pdf_merge(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<PdfMergeBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_write(&state)?;
    if body.paths.len() < 2 {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "Select at least two PDFs"));
    }
    let root = state.root.clone();
    let paths = body.paths.clone();
    let created = tokio::task::spawn_blocking(move || pdf_ops::pdf_merge(&root, &paths))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not join the PDFs"))?
        .map_err(ApiError::from)?;
    invalidate_sizes(&state, &parent_rel_path(&created));
    record(
        &state,
        &user,
        "pdf-merge",
        &format!("{} PDFs → {created}", body.paths.len()),
    );
    Ok(Json(json!({ "ok": true, "path": created })))
}

async fn pdf_rotate(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<PdfRotateBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_write(&state)?;
    let root = state.root.clone();
    let path = body.path.clone();
    let pages = body.pages.clone().unwrap_or_default();
    let degrees = body.degrees;
    let created = tokio::task::spawn_blocking(move || pdf_ops::pdf_rotate(&root, &path, &pages, degrees))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not rotate the PDF"))?
        .map_err(ApiError::from)?;
    invalidate_sizes(&state, &parent_rel_path(&created));
    record(
        &state,
        &user,
        "pdf-rotate",
        &format!("{} → {created}", body.path),
    );
    Ok(Json(json!({ "ok": true, "path": created })))
}

pub(crate) fn base64_decode(input: &str) -> Result<Vec<u8>, ()> {
    const TABLE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let clean: Vec<u8> = input
        .bytes()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    if clean.is_empty() {
        return Ok(Vec::new());
    }
    let mut out = Vec::with_capacity(clean.len() * 3 / 4);
    let mut buf = 0u32;
    let mut bits = 0u32;
    for &c in &clean {
        if c == b'=' {
            break;
        }
        let val = TABLE.iter().position(|&x| x == c).ok_or(())? as u32;
        buf = (buf << 6) | val;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
            buf &= (1 << bits) - 1;
        }
    }
    Ok(out)
}

/// The drives mounted on this computer, to choose one for backups (administrators).
async fn list_drives(State(state): State<std::sync::Arc<AppState>>, headers: HeaderMap) -> Result<impl IntoResponse, ApiError> {
    let (user, _) = require_user(&state, &headers)?;
    require_admin(&user)?;
    let library = state.root.canonicalize().unwrap_or_else(|_| state.root.clone());
    let drives = tokio::task::spawn_blocking(move || crate::drives::list(&library))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not list the drives"))?;
    Ok(Json(json!({ "drives": drives })))
}

// ---- rclone's remotes (remotes.rs) ----

fn remote_settings_of(state: &AppState) -> crate::remotes::Settings {
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    crate::remotes::load_settings(&conn)
}

/// Whether this user may use the remote (administrators may use them all).
fn may_use_remote(state: &AppState, user: &User, remote: &str) -> Result<(), ApiError> {
    if !crate::remotes::valid_name(remote) {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "That is not a remote's name"));
    }
    if user.is_admin {
        return Ok(());
    }
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    if crate::remotes::shared_with(&conn, remote, user.id) {
        Ok(())
    } else {
        Err(ApiError::new(StatusCode::NOT_FOUND, "There is no such remote"))
    }
}

/// rclone's remotes this user may use; for administrators also rclone's settings and who
/// each remote is shared with.
async fn remotes_overview(State(state): State<std::sync::Arc<AppState>>, headers: HeaderMap) -> Result<impl IntoResponse, ApiError> {
    let (user, _) = require_user(&state, &headers)?;
    let settings = remote_settings_of(&state);
    let (access, users) = {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        (crate::remotes::access(&conn), if user.is_admin { db::list_user_infos(&conn).unwrap_or_default() } else { Vec::new() })
    };
    let is_admin = user.is_admin;
    let answer = tokio::task::spawn_blocking(move || {
        let program = crate::remotes::program(&settings);
        let mut out = json!({ "available": program.is_some(), "remotes": [] });
        if is_admin {
            out["settings"] = json!(settings);
            out["program"] = json!(program.as_ref().map(|path| path.display().to_string()));
            out["version"] = json!(program.as_deref().and_then(crate::remotes::version));
            out["config"] = json!(program.as_deref().and_then(|path| crate::remotes::config_file(path, &settings)));
        }
        if program.is_none() {
            return out;
        }
        match crate::remotes::rclone().endpoint(&settings).and_then(|endpoint| crate::remotes::remotes(&endpoint)) {
            Ok(remotes) => {
                let listed: Vec<serde_json::Value> = remotes
                    .into_iter()
                    .filter(|remote| is_admin || access.get(&remote.name).is_some_and(|ids| ids.contains(&user.id)))
                    .map(|remote| {
                        let mut item = json!(remote);
                        if is_admin {
                            item["users"] = json!(access.get(&remote.name).cloned().unwrap_or_default());
                        }
                        item
                    })
                    .collect();
                out["remotes"] = json!(listed);
            }
            Err(err) => out["error"] = json!(err),
        }
        out
    })
    .await
    .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not ask rclone"))?;
    if is_admin {
        let mut answer = answer;
        answer["users"] = json!(users.iter().filter(|other| !other.is_admin).map(|other| json!({ "id": other.id, "username": other.username })).collect::<Vec<_>>());
        return Ok(Json(answer));
    }
    Ok(Json(answer))
}

#[derive(Deserialize)]
struct RemotePathQuery {
    remote: String,
    #[serde(default)]
    path: String,
    #[serde(default)]
    download: Option<String>,
}

async fn remote_list(State(state): State<std::sync::Arc<AppState>>, headers: HeaderMap, Query(query): Query<RemotePathQuery>) -> Result<impl IntoResponse, ApiError> {
    let (user, _) = require_user(&state, &headers)?;
    may_use_remote(&state, &user, &query.remote)?;
    let path = crate::remotes::clean_path(&query.path).ok_or_else(|| ApiError::new(StatusCode::BAD_REQUEST, "That path leaves the remote"))?;
    let settings = remote_settings_of(&state);
    let remote = query.remote.clone();
    let entries = tokio::task::spawn_blocking(move || crate::remotes::rclone().endpoint(&settings).and_then(|endpoint| crate::remotes::list(&endpoint, &remote, &path)))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not ask rclone"))?
        .map_err(|err| ApiError::new(StatusCode::BAD_GATEWAY, err))?;
    Ok(Json(json!({ "entries": entries })))
}

/// A file of a remote, streamed through rclone (byte ranges too, for skipping through videos).
async fn remote_file(State(state): State<std::sync::Arc<AppState>>, headers: HeaderMap, Query(query): Query<RemotePathQuery>) -> Result<Response, ApiError> {
    let (user, _) = require_user(&state, &headers)?;
    may_use_remote(&state, &user, &query.remote)?;
    let path = crate::remotes::clean_path(&query.path).filter(|path| !path.is_empty()).ok_or_else(|| ApiError::new(StatusCode::BAD_REQUEST, "Choose a file"))?;
    let name = path.rsplit('/').next().unwrap_or_default().to_string();
    let range = headers.get(header::RANGE).and_then(|value| value.to_str().ok()).map(str::to_string);
    let settings = remote_settings_of(&state);
    let remote = query.remote.clone();
    let (sender, mut receiver) = tokio::sync::mpsc::channel::<Result<axum::body::Bytes, std::io::Error>>(8);
    let (head_sender, head_receiver) = tokio::sync::oneshot::channel::<Result<(u16, Vec<(String, String)>), String>>();
    // ureq reads in a thread of its own; the body comes over in chunks.
    tokio::task::spawn_blocking(move || {
        let response = match crate::remotes::rclone().endpoint(&settings).and_then(|endpoint| endpoint.open(&remote, &path, range.as_deref())) {
            Ok(response) => response,
            Err(err) => {
                let _ = head_sender.send(Err(err));
                return;
            }
        };
        let kept: Vec<(String, String)> = ["content-length", "content-range", "accept-ranges", "last-modified"]
            .iter()
            .filter_map(|name| response.header(name).map(|value| (name.to_string(), value.to_string())))
            .collect();
        if head_sender.send(Ok((response.status(), kept))).is_err() {
            return;
        }
        let mut reader = response.into_reader();
        let mut buffer = vec![0u8; 256 * 1024];
        loop {
            match std::io::Read::read(&mut reader, &mut buffer) {
                Ok(0) => break,
                Ok(read) => {
                    if sender.blocking_send(Ok(axum::body::Bytes::copy_from_slice(&buffer[..read]))).is_err() {
                        break;
                    }
                }
                Err(err) => {
                    let _ = sender.blocking_send(Err(err));
                    break;
                }
            }
        }
    });
    let (status, kept) = head_receiver
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not ask rclone"))?
        .map_err(|err| ApiError::new(StatusCode::BAD_GATEWAY, err))?;
    let download = query.download.is_some();
    let mime = raw_media_type(std::path::Path::new(&name), &name);
    let mut response = Response::builder()
        .status(StatusCode::from_u16(status).unwrap_or(StatusCode::OK))
        .header(header::CONTENT_TYPE, &mime)
        .header(header::CONTENT_DISPOSITION, files::content_disposition(&name, download || mime == "application/octet-stream"))
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(header::CACHE_CONTROL, "private, max-age=60");
    for (key, value) in kept {
        response = response.header(key, value);
    }
    if files::active_content(&name) {
        response = response.header(header::CONTENT_SECURITY_POLICY, "sandbox; default-src 'none'");
    }
    let body = futures_util::stream::poll_fn(move |cx| receiver.poll_recv(cx));
    response.body(Body::from_stream(body)).map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not send the file"))
}

#[derive(Deserialize)]
struct RemoteAccessBody {
    remote: String,
    users: Vec<i64>,
}

/// Who besides administrators may use a remote.
async fn remote_access(State(state): State<std::sync::Arc<AppState>>, headers: HeaderMap, Json(body): Json<RemoteAccessBody>) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_admin(&user)?;
    if !crate::remotes::valid_name(&body.remote) {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "That is not a remote's name"));
    }
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    crate::remotes::set_access(&conn, &body.remote, &body.users).map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not save who may use the remote"))?;
    Ok(Json(json!({ "ok": true })))
}

/// Where rclone and its config file are.
async fn remote_settings(State(state): State<std::sync::Arc<AppState>>, headers: HeaderMap, Json(body): Json<crate::remotes::Settings>) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_admin(&user)?;
    let settings = crate::remotes::Settings { program: body.program.trim().to_string(), config: body.config.trim().to_string() };
    if !settings.program.is_empty() {
        let program = std::path::PathBuf::from(&settings.program);
        let works = tokio::task::spawn_blocking(move || program.is_absolute() && crate::remotes::version(&program).is_some_and(|line| line.starts_with("rclone"))).await.unwrap_or(false);
        if !works {
            return Err(ApiError::new(StatusCode::BAD_REQUEST, "That is not rclone: give the full path of the rclone program"));
        }
    }
    if !settings.config.is_empty() && !std::path::Path::new(&settings.config).is_file() {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "There is no config file there"));
    }
    {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        crate::remotes::save_settings(&conn, &settings).map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not save the settings"))?;
    }
    tokio::task::spawn_blocking(|| crate::remotes::rclone().stop()).await.ok();
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GoogleDriveBody {
    name: String,
    /// What `rclone authorize "drive" …` printed on a computer with a browser.
    token: String,
    #[serde(default)]
    client_id: String,
    #[serde(default)]
    client_secret: String,
}

/// Connects a Google Drive account to rclone (or signs one in again), with the token `rclone
/// authorize` gave on a computer with a browser: a server has none to sign in with.
async fn connect_google_drive(State(state): State<std::sync::Arc<AppState>>, headers: HeaderMap, Json(body): Json<GoogleDriveBody>) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_admin(&user)?;
    let bad = |err: String| ApiError::new(StatusCode::BAD_REQUEST, err);
    let name = body.name.trim().to_string();
    let token = crate::remotes::drive_token(&body.token).map_err(bad)?;
    let (client_id, client_secret) = (body.client_id.trim().to_string(), body.client_secret.trim().to_string());
    if client_id.is_empty() != client_secret.is_empty() {
        return Err(bad("Give both the client ID and its secret, or neither".into()));
    }
    let settings = remote_settings_of(&state);
    let remote = name.clone();
    let created = tokio::task::spawn_blocking(move || {
        crate::remotes::program(&settings).ok_or_else(|| "rclone is not installed on the server".to_string())?;
        let endpoint = crate::remotes::rclone().endpoint(&settings)?;
        let client = (!client_id.is_empty()).then_some((client_id.as_str(), client_secret.as_str()));
        let created = crate::remotes::connect_drive(&endpoint, &remote, &token, client)?;
        // Signed in: Google answers for the account (an expired or wrong token fails here). A
        // remote made just now that does not work is not left behind.
        crate::remotes::list(&endpoint, &remote, "").map(|_| created).map_err(|err| {
            if created {
                let _ = endpoint.call("config/delete", json!({ "name": remote }));
            }
            format!("Google did not accept the sign-in: {err}")
        })
    })
    .await
    .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not ask rclone"))?
    .map_err(bad)?;
    record(&state, &user, if created { "remote-added" } else { "remote-reconnected" }, &format!("{name} (Google Drive)"));
    Ok(Json(json!({ "name": name, "created": created })))
}

// ---- Copying and moving between remotes and the library, renaming, deleting ----

/// Runs `work` with the running rclone, in a thread of its own (rclone is asked over blocking
/// HTTP).
async fn with_rclone<T: Send + 'static>(state: &AppState, work: impl FnOnce(crate::remotes::Endpoint) -> Result<T, ApiError> + Send + 'static) -> Result<T, ApiError> {
    let settings = remote_settings_of(state);
    tokio::task::spawn_blocking(move || {
        let endpoint = crate::remotes::rclone().endpoint(&settings).map_err(|err| ApiError::new(StatusCode::BAD_GATEWAY, err))?;
        work(endpoint)
    })
    .await
    .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not ask rclone"))?
}

fn gateway(err: String) -> ApiError {
    ApiError::new(StatusCode::BAD_GATEWAY, err)
}

fn join_path(folder: &str, name: &str) -> String {
    if folder.is_empty() { name.to_string() } else { format!("{folder}/{name}") }
}

/// A place in a copy: a remote's path, or (`remote` empty) the library's.
#[derive(Deserialize, Clone)]
struct RemotePlace {
    #[serde(default)]
    remote: String,
    #[serde(default)]
    path: String,
}

impl RemotePlace {
    fn label(&self) -> String {
        if self.remote.is_empty() { self.path.clone() } else { format!("{}:{}", self.remote, self.path) }
    }
}

#[derive(Deserialize)]
struct RemoteTransferBody {
    /// "copy" or "move".
    mode: String,
    items: Vec<RemotePlace>,
    /// The folder they go into.
    dest: RemotePlace,
}

struct PlannedCopy {
    from: crate::remotes::Place,
    to: crate::remotes::Place,
    dir: bool,
    name: String,
    label: String,
    /// The item in the library it comes from, or the new item in the library.
    library_from: Option<String>,
    library_to: Option<String>,
}

/// What each item becomes, checked before anything is copied: that it is there, that a folder
/// is not pasted inside itself, and a name free in the folder it goes into ("photo (2).jpg").
fn plan_transfer(root: &std::path::Path, endpoint: &crate::remotes::Endpoint, moving: bool, items: &[RemotePlace], dest: &RemotePlace) -> Result<Vec<PlannedCopy>, ApiError> {
    use crate::remotes::Place;
    let lower = |name: &str| name.to_lowercase();
    let not_there = || ApiError::new(StatusCode::NOT_FOUND, "That folder is not on the remote");
    let (dest_local, dest_path, mut taken) = if dest.remote.is_empty() {
        let found = files::resolve(root, &dest.path)?;
        if !found.full.is_dir() {
            return Err(FileError::NotADirectory.into());
        }
        let taken: std::collections::HashSet<String> = std::fs::read_dir(&found.full).map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not read the folder"))?.flatten().map(|item| lower(&item.file_name().to_string_lossy())).collect();
        (Some(found), String::new(), taken)
    } else {
        let path = crate::remotes::clean_path(&dest.path).ok_or_else(|| ApiError::new(StatusCode::BAD_REQUEST, "That path leaves the remote"))?;
        match crate::remotes::stat(endpoint, &dest.remote, &path).map_err(gateway)? {
            Some(entry) if entry.dir => {}
            _ => return Err(not_there()),
        }
        let taken = crate::remotes::list(endpoint, &dest.remote, &path).map_err(gateway)?.iter().map(|entry| lower(&entry.name)).collect();
        (None, path, taken)
    };
    let mut plan = Vec::new();
    for item in items {
        let (from, dir, name, library_from, already_there, inside) = if item.remote.is_empty() {
            let found = files::resolve(root, &item.path)?;
            if found.rel.is_empty() {
                return Err(FileError::Forbidden.into());
            }
            let name = found.rel.rsplit('/').next().unwrap_or_default().to_string();
            let dir = found.full.is_dir();
            let already_there = dest_local.as_ref().is_some_and(|dest| found.full.parent() == Some(dest.full.as_path()));
            let inside = dest_local.as_ref().is_some_and(|dest| dest.full.starts_with(&found.full));
            (Place::Local(found.full), dir, name, Some(found.rel), already_there, inside)
        } else {
            let path = crate::remotes::clean_path(&item.path).filter(|path| !path.is_empty()).ok_or_else(|| ApiError::new(StatusCode::BAD_REQUEST, "Choose a file or folder"))?;
            let name = path.rsplit('/').next().unwrap_or_default().to_string();
            let entry = crate::remotes::stat(endpoint, &item.remote, &path)
                .map_err(gateway)?
                .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, format!("“{name}” is no longer on {}", item.remote)))?;
            let same_remote = dest_local.is_none() && dest.remote == item.remote;
            let parent = path.rsplit_once('/').map(|(parent, _)| parent).unwrap_or("");
            let already_there = same_remote && parent == dest_path;
            let inside = same_remote && entry.dir && (dest_path == path || dest_path.starts_with(&format!("{path}/")));
            (Place::Remote { name: item.remote.clone(), path }, entry.dir, name, None, already_there, inside)
        };
        if inside {
            return Err(ApiError::new(StatusCode::BAD_REQUEST, format!("“{name}” cannot be pasted inside itself")));
        }
        if moving && already_there {
            continue;
        }
        let new_name = crate::remotes::free_name(&name, dir, &taken);
        taken.insert(lower(&new_name));
        let (to, library_to) = match &dest_local {
            Some(found) => (Place::Local(found.full.join(&new_name)), Some(join_path(&found.rel, &new_name))),
            None => (Place::Remote { name: dest.remote.clone(), path: join_path(&dest_path, &new_name) }, None),
        };
        let label = format!("{} → {}", item.label(), RemotePlace { remote: dest.remote.clone(), path: join_path(&dest.path, &new_name) }.label());
        plan.push(PlannedCopy { from, to, dir, name, label, library_from, library_to });
    }
    Ok(plan)
}

/// Copies or moves files and folders between remotes, or between a remote and the library, in
/// the background; the page follows it with `/api/remotes/transfers`.
async fn remote_transfer(State(state): State<std::sync::Arc<AppState>>, headers: HeaderMap, Json(body): Json<RemoteTransferBody>) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_write(&state)?;
    let moving = match body.mode.as_str() {
        "copy" => false,
        "move" => true,
        _ => return Err(ApiError::new(StatusCode::BAD_REQUEST, "Copy or move?")),
    };
    if body.items.is_empty() || body.items.len() > 10_000 {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "Choose what to paste"));
    }
    let mut names: Vec<&str> = body.items.iter().map(|item| item.remote.as_str()).chain([body.dest.remote.as_str()]).filter(|name| !name.is_empty()).collect();
    names.sort_unstable();
    names.dedup();
    if names.is_empty() {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "Both are in the library"));
    }
    for name in names {
        may_use_remote(&state, &user, name)?;
    }
    if moving {
        for item in body.items.iter().filter(|item| item.remote.is_empty()) {
            check_deletable(&state, &item.path)?;
        }
    }
    let root = state.root.clone();
    let (items, dest) = (body.items.clone(), body.dest.clone());
    let plan = with_rclone(&state, move |endpoint| plan_transfer(&root, &endpoint, moving, &items, &dest)).await?;
    if plan.is_empty() {
        return Ok(Json(json!({ "id": null, "message": "Already in this folder" })));
    }
    let (id, stop) = crate::remotes::begin_transfer(user.id, &body.mode, &body.dest.remote, &body.dest.path, plan.len());
    let settings = remote_settings_of(&state);
    let state = state.clone();
    tokio::task::spawn_blocking(move || {
        let _busy = crate::remotes::rclone().hold();
        for (index, step) in plan.iter().enumerate() {
            crate::remotes::update_transfer(id, |transfer| {
                transfer.current = step.name.clone();
                transfer.bytes = 0;
                transfer.total_bytes = 0;
                transfer.speed = 0.0;
                transfer.eta = None;
            });
            let result = crate::remotes::rclone().endpoint(&settings).and_then(|endpoint| {
                endpoint.transfer(&step.from, &step.to, step.dir, moving, Some(&stop), |progress| {
                    crate::remotes::update_transfer(id, |transfer| {
                        transfer.bytes = progress.bytes;
                        transfer.total_bytes = progress.total;
                        transfer.speed = progress.speed;
                        transfer.eta = progress.eta;
                    })
                })
            });
            // Also after a failure, something may have been copied or moved already.
            if let Some(rel) = &step.library_to {
                invalidate_sizes(&state, &parent_rel_path(rel));
            }
            if let (true, Some(rel)) = (moving, &step.library_from) {
                invalidate_sizes(&state, &parent_rel_path(rel));
            }
            match result {
                Ok(()) => {
                    if let (true, Some(rel)) = (moving, &step.library_from) {
                        delete_meta(&state, rel);
                    }
                    record(&state, &user, if moving { "move" } else { "copy" }, &step.label);
                    crate::remotes::update_transfer(id, |transfer| transfer.done = index + 1);
                }
                Err(err) => {
                    crate::remotes::update_transfer(id, |transfer| {
                        transfer.state = if err == crate::remotes::STOPPED { "stopped".into() } else { "failed".into() };
                        transfer.error = (err != crate::remotes::STOPPED).then_some(err);
                    });
                    return;
                }
            }
        }
        crate::remotes::update_transfer(id, |transfer| {
            transfer.state = "done".into();
            transfer.current.clear();
        });
    });
    Ok(Json(json!({ "id": id })))
}

/// This user's copies and moves, running or lately finished.
async fn remote_transfers(State(state): State<std::sync::Arc<AppState>>, headers: HeaderMap) -> Result<impl IntoResponse, ApiError> {
    let (user, _) = require_user(&state, &headers)?;
    Ok(Json(json!({ "transfers": crate::remotes::transfers_of(user.id) })))
}

#[derive(Deserialize)]
struct RemoteStopBody {
    id: u64,
}

async fn remote_transfer_stop(State(state): State<std::sync::Arc<AppState>>, headers: HeaderMap, Json(body): Json<RemoteStopBody>) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    if !crate::remotes::stop_transfer(user.id, body.id) {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "That copy is not running"));
    }
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct RemoteNameBody {
    remote: String,
    #[serde(default)]
    path: String,
    name: String,
}

fn remote_new_name(name: &str) -> Result<String, ApiError> {
    let name = name.trim().to_string();
    if files::valid_new_component(&name) {
        Ok(name)
    } else {
        Err(FileError::InvalidName.into())
    }
}

fn already_there() -> ApiError {
    ApiError::new(StatusCode::CONFLICT, "Something with that name is already there")
}

/// A new folder in a remote's folder `path`.
async fn remote_mkdir(State(state): State<std::sync::Arc<AppState>>, headers: HeaderMap, Json(body): Json<RemoteNameBody>) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_write(&state)?;
    may_use_remote(&state, &user, &body.remote)?;
    let folder = crate::remotes::clean_path(&body.path).ok_or_else(|| ApiError::new(StatusCode::BAD_REQUEST, "That path leaves the remote"))?;
    let name = remote_new_name(&body.name)?;
    let remote = body.remote.clone();
    let path = join_path(&folder, &name);
    let made = path.clone();
    with_rclone(&state, move |endpoint| {
        if !crate::remotes::stat(&endpoint, &remote, &folder).map_err(gateway)?.is_some_and(|entry| entry.dir) {
            return Err(ApiError::new(StatusCode::NOT_FOUND, "That folder is not on the remote"));
        }
        if crate::remotes::stat(&endpoint, &remote, &made).map_err(gateway)?.is_some() {
            return Err(already_there());
        }
        endpoint.mkdir(&remote, &made).map_err(gateway)
    })
    .await?;
    record(&state, &user, "create-folder", &format!("{}:{path}", body.remote));
    Ok(Json(json!({ "path": path })))
}

/// Renames a remote's file or folder (`path`) to `name`, in the same folder.
async fn remote_rename(State(state): State<std::sync::Arc<AppState>>, headers: HeaderMap, Json(body): Json<RemoteNameBody>) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_write(&state)?;
    may_use_remote(&state, &user, &body.remote)?;
    let path = crate::remotes::clean_path(&body.path).filter(|path| !path.is_empty()).ok_or_else(|| ApiError::new(StatusCode::BAD_REQUEST, "Choose a file or folder"))?;
    let name = remote_new_name(&body.name)?;
    let parent = path.rsplit_once('/').map(|(parent, _)| parent.to_string()).unwrap_or_default();
    let renamed = join_path(&parent, &name);
    if renamed == path {
        return Ok(Json(json!({ "path": path })));
    }
    let remote = body.remote.clone();
    let (from, to) = (path.clone(), renamed.clone());
    with_rclone(&state, move |endpoint| {
        let entry = crate::remotes::stat(&endpoint, &remote, &from).map_err(gateway)?.ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "That is no longer on the remote"))?;
        // Only the case changing ("a.txt" to "A.txt") finds itself on remotes that ignore it.
        if from.to_lowercase() != to.to_lowercase() && crate::remotes::stat(&endpoint, &remote, &to).map_err(gateway)?.is_some() {
            return Err(already_there());
        }
        let place = |path: &str| crate::remotes::Place::Remote { name: remote.clone(), path: path.to_string() };
        endpoint.transfer(&place(&from), &place(&to), entry.dir, true, None, |_| {}).map_err(gateway)
    })
    .await?;
    record(&state, &user, "rename", &format!("{}:{path} → {name}", body.remote));
    Ok(Json(json!({ "path": renamed })))
}

#[derive(Deserialize)]
struct RemoteDeleteBody {
    remote: String,
    paths: Vec<String>,
}

/// Deletes files and folders (with everything in them) of a remote, for good unless the remote
/// keeps a bin of its own.
async fn remote_delete(State(state): State<std::sync::Arc<AppState>>, headers: HeaderMap, Json(body): Json<RemoteDeleteBody>) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_write(&state)?;
    may_use_remote(&state, &user, &body.remote)?;
    let mut paths = Vec::new();
    for path in &body.paths {
        paths.push(crate::remotes::clean_path(path).filter(|path| !path.is_empty()).ok_or_else(|| ApiError::new(StatusCode::BAD_REQUEST, "Choose a file or folder"))?);
    }
    let remote = body.remote.clone();
    let deleted = with_rclone(&state, move |endpoint| {
        let mut deleted = Vec::new();
        for path in paths {
            let outcome = match crate::remotes::stat(&endpoint, &remote, &path) {
                Ok(Some(entry)) => endpoint.delete(&remote, &path, entry.dir),
                Ok(None) => Ok(()),
                Err(err) => Err(err),
            };
            if let Err(err) = outcome {
                return Ok((deleted, Some(err)));
            }
            deleted.push(path);
        }
        Ok((deleted, None))
    })
    .await?;
    let (deleted, failure) = deleted;
    for path in &deleted {
        record(&state, &user, "delete", &format!("{}:{path}", body.remote));
    }
    if let Some(err) = failure {
        return Err(ApiError::new(StatusCode::BAD_GATEWAY, if deleted.is_empty() { err } else { format!("Deleted {} of {}: {err}", deleted.len(), body.paths.len()) }));
    }
    Ok(Json(json!({ "deleted": deleted.len() })))
}

// ---- Signing MCP clients in with OAuth (oauth.rs) ----

/// This server's address as the client sees it (behind a proxy, as the proxy says).
pub(crate) fn public_origin(state: &AppState, headers: &HeaderMap) -> String {
    let header_text = |name: &str| headers.get(name).and_then(|value| value.to_str().ok()).map(|value| value.split(',').next().unwrap_or_default().trim().to_string()).filter(|value| !value.is_empty());
    let scheme = header_text("x-forwarded-proto").unwrap_or_else(|| if state.https { "https".into() } else { "http".into() });
    let host = header_text("x-forwarded-host").or_else(|| header_text("host")).unwrap_or_else(|| "localhost".into());
    format!("{scheme}://{host}")
}

/// Anyone may read these (MCP clients run in browsers too); nothing here uses cookies.
fn open_cors(mut response: Response) -> Response {
    let headers = response.headers_mut();
    headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, header::HeaderValue::from_static("*"));
    headers.insert(header::ACCESS_CONTROL_ALLOW_METHODS, header::HeaderValue::from_static("GET, POST, OPTIONS"));
    headers.insert(header::ACCESS_CONTROL_ALLOW_HEADERS, header::HeaderValue::from_static("content-type, authorization, mcp-protocol-version"));
    response
}

async fn oauth_preflight() -> Response {
    open_cors(StatusCode::NO_CONTENT.into_response())
}

/// RFC 9728: where /mcp's tokens come from.
async fn oauth_resource_metadata(State(state): State<std::sync::Arc<AppState>>, headers: HeaderMap) -> Response {
    let origin = public_origin(&state, &headers);
    open_cors(Json(json!({
        "resource": format!("{origin}/mcp"),
        "authorization_servers": [origin],
        "bearer_methods_supported": ["header"],
        "scopes_supported": ["mcp"],
        "resource_name": "OwnNAS",
    })).into_response())
}

/// RFC 8414: how to register, approve and get tokens.
async fn oauth_server_metadata(State(state): State<std::sync::Arc<AppState>>, headers: HeaderMap) -> Response {
    let origin = public_origin(&state, &headers);
    open_cors(Json(json!({
        "issuer": origin,
        "authorization_endpoint": format!("{origin}/oauth/authorize"),
        "token_endpoint": format!("{origin}/oauth/token"),
        "registration_endpoint": format!("{origin}/oauth/register"),
        "response_types_supported": ["code"],
        "grant_types_supported": ["authorization_code", "refresh_token"],
        "code_challenge_methods_supported": ["S256"],
        "token_endpoint_auth_methods_supported": ["none"],
        "scopes_supported": ["mcp"],
    })).into_response())
}

/// RFC 7591: a client registers itself (no account needed: approving needs an administrator).
async fn oauth_register(State(state): State<std::sync::Arc<AppState>>, Json(body): Json<crate::oauth::Registration>) -> Response {
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    let now = chrono::Utc::now().timestamp();
    let answer = match crate::oauth::register(&conn, &body, now) {
        Ok(client) => (StatusCode::CREATED, Json(json!({
            "client_id": client.client_id,
            "client_name": client.client_name,
            "redirect_uris": client.redirect_uris,
            "client_id_issued_at": now,
            "token_endpoint_auth_method": "none",
            "grant_types": ["authorization_code", "refresh_token"],
            "response_types": ["code"],
        }))).into_response(),
        Err(why) => (StatusCode::BAD_REQUEST, Json(json!({ "error": "invalid_client_metadata", "error_description": why }))).into_response(),
    };
    open_cors(answer)
}

/// Checks the request, then lets the web app ask an administrator (#oauth?…).
async fn oauth_authorize(State(state): State<std::sync::Arc<AppState>>, Query(request): Query<crate::oauth::Request>, uri: axum::http::Uri) -> Response {
    let checked = {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        crate::oauth::check_request(&conn, &request)
    };
    match checked {
        Ok(_) => (StatusCode::FOUND, [(header::LOCATION, format!("/#oauth?{}", uri.query().unwrap_or_default()))]).into_response(),
        Err(why) => (StatusCode::BAD_REQUEST, [(header::CONTENT_TYPE, "text/plain; charset=utf-8")], format!("This connection request cannot be used: {why}.")).into_response(),
    }
}

/// The client asking, for the approval screen.
async fn oauth_client_info(State(state): State<std::sync::Arc<AppState>>, headers: HeaderMap, Query(request): Query<crate::oauth::Request>) -> Result<impl IntoResponse, ApiError> {
    let (user, _) = require_user(&state, &headers)?;
    require_admin(&user)?;
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    let client = crate::oauth::check_request(&conn, &request).map_err(|why| ApiError::new(StatusCode::BAD_REQUEST, why))?;
    let back_to = request.redirect_uri.split("://").nth(1).and_then(|rest| rest.split(['/', '?']).next()).unwrap_or_default().to_string();
    Ok(Json(json!({ "name": client.client_name, "backTo": back_to })))
}

#[derive(Deserialize)]
struct OAuthApproveBody {
    #[serde(flatten)]
    request: crate::oauth::Request,
    #[serde(default)]
    deny: bool,
    #[serde(default)]
    folders: Vec<String>,
    #[serde(default = "read_level")]
    level: String,
    /// Files, Journal, Organise and Write, as when a key is made; `level` is for older pages.
    #[serde(default)]
    scopes: Option<crate::agent_keys::Scopes>,
    #[serde(default)]
    approve: bool,
}

fn with_params(base: &str, pairs: &[(&str, &str)]) -> String {
    let encode = |text: &str| text.bytes().map(|byte| if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) { (byte as char).to_string() } else { format!("%{byte:02X}") }).collect::<String>();
    let query: Vec<String> = pairs.iter().filter(|(_, value)| !value.is_empty()).map(|(name, value)| format!("{name}={}", encode(value))).collect();
    format!("{base}{}{}", if base.contains('?') { "&" } else { "?" }, query.join("&"))
}

/// The administrator's answer: a key for the client and a code for it, or a refusal; either
/// way, where to send the browser back.
async fn oauth_approve(State(state): State<std::sync::Arc<AppState>>, headers: HeaderMap, Json(body): Json<OAuthApproveBody>) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_admin(&user)?;
    let origin = public_origin(&state, &headers);
    let mut conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    let client = crate::oauth::check_request(&conn, &body.request).map_err(|why| ApiError::new(StatusCode::BAD_REQUEST, why))?;
    if body.deny {
        drop(conn);
        record(&state, &user, "oauth-deny", &client.client_name);
        return Ok(Json(json!({ "redirect": with_params(&body.request.redirect_uri, &[("error", "access_denied"), ("state", &body.request.state), ("iss", &origin)]) })));
    }
    let now = chrono::Utc::now().timestamp();
    let name = crate::oauth::key_name(&client);
    let made = match body.scopes {
        Some(scopes) => crate::agent_keys::create_scoped(&mut conn, &state.root, user.id, &name, scopes, body.approve, &body.folders, None, now),
        None => crate::agent_keys::create(&mut conn, &state.root, user.id, &name, &body.level, body.approve, &body.folders, None, now),
    };
    let (key_id, token) = made
        .map_err(|err| ApiError::new(StatusCode::BAD_REQUEST, err))?;
    let code = crate::oauth::approve(&conn, &body.request, key_id, &token, now).map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?;
    drop(conn);
    record(&state, &user, "oauth-approve", &client.client_name);
    Ok(Json(json!({ "redirect": with_params(&body.request.redirect_uri, &[("code", &code), ("state", &body.request.state), ("iss", &origin)]) })))
}

/// RFC 6749 §4.1.3 and §6: a code, or a refresh token, for an access token.
async fn oauth_token(State(state): State<std::sync::Arc<AppState>>, axum::Form(form): axum::Form<std::collections::HashMap<String, String>>) -> Response {
    let field = |name: &str| form.get(name).map(String::as_str).unwrap_or_default();
    let now = chrono::Utc::now().timestamp();
    let outcome = {
        let mut conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        match field("grant_type") {
            "authorization_code" => crate::oauth::exchange(&conn, field("code"), field("client_id"), field("redirect_uri"), field("code_verifier"), now),
            "refresh_token" => crate::oauth::refresh(&mut conn, field("refresh_token"), field("client_id"), now),
            _ => Err("unsupported_grant_type"),
        }
    };
    let answer = match outcome {
        Ok(tokens) => (StatusCode::OK, [(header::CACHE_CONTROL, "no-store")], Json(json!(tokens))).into_response(),
        Err(error) => (StatusCode::BAD_REQUEST, [(header::CACHE_CONTROL, "no-store")], Json(json!({ "error": error }))).into_response(),
    };
    open_cors(answer)
}

// ---- Tidy up a folder (cleanup.rs) ----

#[derive(Deserialize)]
struct CleanupQuery {
    path: Option<String>,
    limit: Option<usize>,
}

fn index_ready(state: &AppState) -> Result<(), ApiError> {
    if state.file_index.ready() {
        Ok(())
    } else {
        Err(ApiError::new(StatusCode::CONFLICT, "OwnNAS is still reading the library for the first time. Try again in a few minutes."))
    }
}

/// The largest files under a folder.
async fn cleanup_large(State(state): State<std::sync::Arc<AppState>>, headers: HeaderMap, Query(query): Query<CleanupQuery>) -> Result<impl IntoResponse, ApiError> {
    require_user(&state, &headers)?;
    index_ready(&state)?;
    let folder = files::resolve(&state.root, &rel_of(&query.path))?.rel;
    let conn = own_connection(&state)?;
    let limit = query.limit.unwrap_or(100).clamp(1, 1000);
    let found = tokio::task::spawn_blocking(move || crate::cleanup::large_files(&conn, &folder, limit))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not list the files"))?
        .map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?;
    Ok(Json(json!({ "files": found })))
}

/// The folders under a folder with nothing in them.
async fn cleanup_empty(State(state): State<std::sync::Arc<AppState>>, headers: HeaderMap, Query(query): Query<CleanupQuery>) -> Result<impl IntoResponse, ApiError> {
    require_user(&state, &headers)?;
    let (root, folder) = (state.root.clone(), rel_of(&query.path));
    let found = tokio::task::spawn_blocking(move || crate::cleanup::empty_folders(&root, &folder))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not look for empty folders"))?
        .map_err(ApiError::from)?;
    Ok(Json(json!({ "folders": found })))
}

/// Photos and videos whose date is wrong while their name says when they were taken.
async fn cleanup_dates(State(state): State<std::sync::Arc<AppState>>, headers: HeaderMap, Query(query): Query<CleanupQuery>) -> Result<impl IntoResponse, ApiError> {
    require_user(&state, &headers)?;
    index_ready(&state)?;
    let folder = files::resolve(&state.root, &rel_of(&query.path))?.rel;
    let (conn, root) = (own_connection(&state)?, state.root.clone());
    let fixes = tokio::task::spawn_blocking(move || crate::cleanup::date_fixes(&conn, &root, &folder))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not read the dates"))?
        .map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?;
    Ok(Json(json!({ "fixes": fixes })))
}

#[derive(Deserialize)]
struct FixDatesBody {
    paths: Vec<String>,
}

/// Gives files the date their names say (checked again, file by file).
async fn cleanup_fix_dates(State(state): State<std::sync::Arc<AppState>>, headers: HeaderMap, Json(body): Json<FixDatesBody>) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_write(&state)?;
    let root = state.root.clone();
    let paths = body.paths;
    let (fixed, failed) = tokio::task::spawn_blocking(move || {
        let (mut fixed, mut failed) = (0usize, Vec::new());
        for path in paths {
            let name = path.rsplit('/').next().unwrap_or_default().to_string();
            match crate::sort_folder::date_from_name(&name) {
                Some(when) => match crate::cleanup::set_date(&root, &path, when) {
                    Ok(()) => fixed += 1,
                    Err(err) => failed.push(json!({ "path": path, "why": crate::sort_folder::why(err) })),
                },
                None => failed.push(json!({ "path": path, "why": "Its name has no date" })),
            }
        }
        (fixed, failed)
    })
    .await
    .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not change the dates"))?;
    // The Gallery reads the new dates.
    state.media.rescan_soon();
    record(&state, &user, "fix-dates", &format!("{fixed} file(s)"));
    Ok(Json(json!({ "fixed": fixed, "failed": failed })))
}

#[derive(Deserialize)]
struct CompareQuery {
    first: String,
    second: String,
    #[serde(default)]
    contents: bool,
}

/// What differs between two folders.
async fn cleanup_compare(State(state): State<std::sync::Arc<AppState>>, headers: HeaderMap, Query(query): Query<CompareQuery>) -> Result<impl IntoResponse, ApiError> {
    require_user(&state, &headers)?;
    let root = state.root.clone();
    let cancel = files::CancelFlag::new();
    let _guard = CancelOnDrop(cancel.clone());
    let found = tokio::task::spawn_blocking(move || crate::cleanup::compare(&root, &query.first, &query.second, query.contents, &cancel))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not compare the folders"))?
        .map_err(ApiError::from)?;
    Ok(Json(found))
}

#[derive(Deserialize)]
struct NearDuplicatesQuery {
    path: Option<String>,
    /// "strict", "normal" or "loose".
    strength: Option<String>,
}

/// Photos that look alike under a folder (bursts, resized or re-saved copies).
async fn find_near_duplicates(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<NearDuplicatesQuery>,
) -> Result<impl IntoResponse, ApiError> {
    require_user(&state, &headers)?;
    if !state.file_index.ready() {
        return Err(ApiError::new(StatusCode::CONFLICT, "OwnNAS is still reading the library for the first time. Try again in a few minutes."));
    }
    let (root, thumbs) = (state.root.clone(), state.thumbs.clone());
    let path = rel_of(&query.path);
    let strength = query.strength.unwrap_or_default();
    let cancel = files::CancelFlag::new();
    let _guard = CancelOnDrop(cancel.clone());
    let conn = own_connection(&state)?;
    let report = tokio::task::spawn_blocking(move || crate::near_dupes::find(&conn, &root, &thumbs, &path, &strength, &cancel, &|_, _| {}))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not compare the photos"))?
        .map_err(ApiError::from)?;
    Ok(Json(report))
}

async fn find_duplicates(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<PathQuery>,
) -> Result<impl IntoResponse, ApiError> {
    let (_user, _) = require_user(&state, &headers)?;
    let root = state.root.clone();
    let path = rel_of(&query.path);
    let cancel = files::CancelFlag::new();
    let _guard = CancelOnDrop(cancel.clone());
    let indexed = state.file_index.ready() && !crate::file_index::inside_package(&path);
    let conn = own_connection(&state)?;
    let report = tokio::task::spawn_blocking(move || {
        if indexed {
            return crate::duplicates::find(&conn, &root, &path, &cancel);
        }
        // Until the search index is ready: walk the folder, as far as it goes.
        let groups = files::find_duplicates(&root, &path, &cancel)?;
        let modified = |rel: &str| {
            std::fs::metadata(root.join(rel)).ok().and_then(|meta| meta.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64)
        };
        let groups: Vec<crate::duplicates::Group> = groups
            .into_iter()
            .map(|group| crate::duplicates::Group {
                size: group.size,
                sha256: group.sha256,
                copies: group.paths.iter().map(|path| crate::duplicates::Copy { path: path.clone(), modified: modified(path) }).collect(),
            })
            .collect();
        let wasted = groups.iter().map(|group| group.size * (group.copies.len() as u64 - 1)).sum();
        Ok(crate::duplicates::Report { compared: 0, wasted, truncated: true, groups })
    })
    .await
    .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not scan for duplicates"))?
    .map_err(ApiError::from)?;
    Ok(Json(json!({ "groups": report.groups, "compared": report.compared, "wasted": report.wasted, "truncated": report.truncated, "indexed": indexed })))
}

#[derive(Deserialize)]
struct DuplicateChoice {
    sha256: String,
    keep: Vec<String>,
    remove: Vec<String>,
}

#[derive(Deserialize)]
struct TrashDuplicatesBody {
    groups: Vec<DuplicateChoice>,
}

/// Moves extra copies to the Trash. Each one is checked first: it must still have the group's
/// contents, and so must at least one copy being kept.
async fn trash_duplicates(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<TrashDuplicatesBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_write(&state)?;
    let conn = own_connection(&state)?;
    let worker = state.clone();
    let (trashed, freed, skipped) = tokio::task::spawn_blocking(move || {
        let state = worker;
        let cancel = files::CancelFlag::new();
        let same = |rel: &str, sha256: &str| -> bool {
            let Ok(found) = files::resolve(&state.root, rel) else { return false };
            let Ok(meta) = std::fs::metadata(&found.full) else { return false };
            meta.is_file() && crate::duplicates::sha256(&conn, &found.rel, &found.full, &meta, &cancel).ok().flatten().as_deref() == Some(sha256)
        };
        let (mut trashed, mut freed, mut skipped) = (0u64, 0u64, Vec::new());
        for group in body.groups {
            if !group.keep.iter().any(|rel| !group.remove.contains(rel) && same(rel, &group.sha256)) {
                skipped.extend(group.remove.into_iter().map(|path| json!({ "path": path, "reason": "No copy of it would be left" })));
                continue;
            }
            for rel in group.remove {
                if group.keep.contains(&rel) || files::is_under_trash(&rel) {
                    continue;
                }
                if !same(&rel, &group.sha256) {
                    skipped.push(json!({ "path": rel, "reason": "It changed since it was compared" }));
                    continue;
                }
                if check_deletable(&state, &rel).is_err() {
                    skipped.push(json!({ "path": rel, "reason": "It is protected from deletion" }));
                    continue;
                }
                let size = std::fs::metadata(state.root.join(&rel)).map(|meta| meta.len()).unwrap_or(0);
                match files::trash_or_delete(&state.root, &rel) {
                    Ok((_, Some(to))) => {
                        rewrite_meta(&state, &rel, &to);
                        trashed += 1;
                        freed += size;
                    }
                    Ok((_, None)) => delete_meta(&state, &rel),
                    Err(_) => skipped.push(json!({ "path": rel, "reason": "Could not move it to the Trash" })),
                }
            }
        }
        (trashed, freed, skipped)
    })
    .await
    .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not remove the duplicates"))?;
    invalidate_sizes(&state, "");
    state.file_index.changed();
    record(&state, &user, "trash-duplicates", &format!("{trashed} copies"));
    Ok(Json(json!({ "trashed": trashed, "freed": freed, "skipped": skipped })))
}

async fn rename(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<RenameBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_write(&state)?;
    let root = state.root.clone();
    let from = body.path.clone();
    let label = format!("{} → {}", body.path, body.name);
    let to = tokio::task::spawn_blocking(move || files::rename_entry(&root, &body.path, &body.name))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not rename the item"))?
        .map_err(ApiError::from)?;
    rewrite_meta(&state, &from, &to);
    relink_notes(&state, &Access::of(&user), &user.username, &from, &to).await;
    record(&state, &user, "rename", &label);
    Ok(Json(json!({ "ok": true, "path": to })))
}

async fn delete_entry(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<PathQuery>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_write(&state)?;
    let root = state.root.clone();
    let rel = rel_of(&query.path);
    check_deletable(&state, &rel)?;
    let label = rel.clone();
    let (action, new_path) = tokio::task::spawn_blocking(move || files::trash_or_delete(&root, &rel))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not delete the item"))?
        .map_err(ApiError::from)?;
    if let Some(ref to) = new_path {
        rewrite_meta(&state, &label, &to);
    } else {
        delete_meta(&state, &label);
    }
    record(&state, &user, action, &label);
    Ok(Json(json!({ "ok": true, "action": action, "path": new_path })))
}

async fn restore_item(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<PathBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_write(&state)?;
    let root = state.root.clone();
    let from = body.path.clone();
    let label = body.path.clone();
    let path = tokio::task::spawn_blocking(move || files::restore_entry(&root, &body.path))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not restore the item"))?
        .map_err(ApiError::from)?;
    rewrite_meta(&state, &from, &path);
    record(&state, &user, "restore", &label);
    Ok(Json(json!({ "path": path })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TrashQuery {
    /// Only what was moved to the Trash more than this many days ago.
    older_than_days: Option<u32>,
    /// For the summary: what counts as there a while (30 days if left out).
    days: Option<u32>,
}

fn days_ago(days: u32) -> i64 {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    now - i64::from(days) * 86_400
}

async fn empty_trash(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<TrashQuery>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, access) = require_access(&state, &headers)?;
    require_write(&state)?;
    if access.limited() {
        // Only what was deleted from its read-write folders, so read-only ones are left.
        let root = state.root.clone();
        let before = query.older_than_days.map_or(i64::MAX, days_ago);
        let check = access.clone();
        let paths = tokio::task::spawn_blocking(move || {
            files::empty_trash_matching(&root, before, &|original| check.check(&root, original, Need::Remove).is_ok())
        })
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not empty the Trash"))?
        .map_err(ApiError::from)?;
        for path in &paths {
            delete_meta(&state, path);
        }
        record(&state, &user, "empty-trash", &format!("{} item(s)", paths.len()));
        return Ok(Json(json!({ "removed": paths.len() as u32 })));
    }
    let root = state.root.clone();
    let failed = |_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not empty the Trash");
    let removed = match query.older_than_days {
        Some(days) => {
            let before = days_ago(days);
            let paths = tokio::task::spawn_blocking(move || files::empty_trash_before(&root, before))
                .await
                .map_err(failed)?
                .map_err(ApiError::from)?;
            for path in &paths {
                delete_meta(&state, path);
            }
            record(&state, &user, "empty-trash", &format!("{} item(s) deleted over {days} days ago", paths.len()));
            paths.len() as u32
        }
        None => {
            let removed = tokio::task::spawn_blocking(move || files::empty_trash(&root))
                .await
                .map_err(failed)?
                .map_err(ApiError::from)?;
            delete_meta(&state, files::TRASH_DIR);
            delete_meta(&state, "Trash");
            record(&state, &user, "empty-trash", &format!("{removed} item(s)"));
            removed
        }
    };
    Ok(Json(json!({ "removed": removed })))
}

/// How much of the Trash has been there a while, for the reminder to empty it.
async fn trash_summary(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<TrashQuery>,
) -> Result<impl IntoResponse, ApiError> {
    let (_, access) = require_access(&state, &headers)?;
    let root = state.root.clone();
    let before = days_ago(query.days.unwrap_or(30));
    let summary = tokio::task::spawn_blocking(move || files::trash_summary(&root, before, &|original| access.holds(original)))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not look in the Trash"))?
        .map_err(ApiError::from)?;
    Ok(Json(summary))
}

fn upload_choice(query: &UploadQuery) -> Result<Option<files::UploadChoice>, ApiError> {
    let Some(conflict) = query.conflict.as_deref() else {
        return Ok(None);
    };
    match conflict {
        "overwrite" => Ok(Some(files::UploadChoice::Overwrite)),
        "keep" => Ok(Some(files::UploadChoice::KeepBoth)),
        "archive-existing" => Ok(Some(files::UploadChoice::ArchiveExisting)),
        "ignore" => Ok(Some(files::UploadChoice::Ignore)),
        "keep-newer" => {
            let incoming_modified = query.modified.ok_or_else(|| {
                ApiError::new(StatusCode::BAD_REQUEST, "Keep newer needs the file date")
            })?;
            Ok(Some(files::UploadChoice::KeepNewer { incoming_modified }))
        }
        "archive-older" => {
            let incoming_modified = query.modified.ok_or_else(|| {
                ApiError::new(StatusCode::BAD_REQUEST, "Archive older needs the file date")
            })?;
            Ok(Some(files::UploadChoice::ArchiveOlder { incoming_modified }))
        }
        _ => Err(ApiError::new(StatusCode::BAD_REQUEST, "Unknown upload choice")),
    }
}

async fn upload_conflicts(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<ConflictBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (_, _) = require_user(&state, &headers)?;
    require_write(&state)?;
    if body.names.is_empty() {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "Choose at least one file"));
    }
    if body.names.len() > files::MAX_LIST {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "That upload contains too many files",
        ));
    }
    let root = state.root.clone();
    let dir = rel_of(&body.path);
    let names = body.names;
    let items = tokio::task::spawn_blocking(move || {
        names
            .iter()
            .map(|name| files::upload_status(&root, &dir, name))
            .collect::<Result<Vec<_>, _>>()
    })
    .await
    .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not check the upload"))?
    .map_err(ApiError::from)?;
    Ok(Json(json!({ "items": items })))
}

async fn upload_directories(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<UploadDirectoriesBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, access) = require_access(&state, &headers)?;
    require_write(&state)?;
    if access.limited() {
        for name in &body.names {
            check_access(&state, &access, &format!("{}/{name}", rel_of(&body.path)), Need::Write)?;
        }
    }
    if body.names.len() > files::MAX_LIST {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "That folder contains too many directories"));
    }
    let root = state.root.clone();
    let parent = rel_of(&body.path);
    let parent_for_create = parent.clone();
    let names = body.names;
    let count = names.len();
    tokio::task::spawn_blocking(move || files::ensure_upload_dirs(&root, &parent_for_create, &names))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not create uploaded folders"))?
        .map_err(ApiError::from)?;
    invalidate_sizes(&state, &parent);
    if count > 0 {
        record(&state, &user, "upload-folders", &format!("{count} folder(s)"));
    }
    Ok(Json(json!({ "ok": true })))
}

async fn upload(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<UploadQuery>,
    mut multipart: Multipart,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, access) = require_access(&state, &headers)?;
    require_write(&state)?;
    let choice = upload_choice(&query)?;
    let dir_rel = rel_of(&query.path);
    let mut saved = 0u32;
    let mut paths: Vec<String> = Vec::new();
    let mut skipped = 0u32;
    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|_| ApiError::new(StatusCode::BAD_REQUEST, "The upload was interrupted"))?
    {
        if field.name() != Some("file") {
            continue;
        }
        let filename = field
            .file_name()
            .map(|name| name.to_string())
            .filter(|name| !name.is_empty())
            .ok_or_else(|| ApiError::new(StatusCode::BAD_REQUEST, "The upload is missing a file name"))?;
        if access.limited() {
            // A name may go into folders ("Trip/IMG_1.jpg"), through a link or a read-only one.
            check_access(&state, &access, &format!("{dir_rel}/{filename}"), Need::Write)?;
        }
        let root = state.root.clone();
        let dir = dir_rel.clone();
        let prepared = tokio::task::spawn_blocking(move || files::prepare_upload(&root, &dir, &filename, choice))
            .await
            .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not store the upload"))?
            .map_err(ApiError::from)?;
        let (dest, archived_as) = match prepared {
            files::PreparedUpload::Skip => {
                skipped += 1;
                let mut field = field;
                while field
                    .chunk()
                    .await
                    .map_err(|_| ApiError::new(StatusCode::BAD_REQUEST, "The upload was interrupted"))?
                    .is_some()
                {}
                continue;
            }
            files::PreparedUpload::Ask(existing) => return Err(ApiError::conflict(existing)),
            files::PreparedUpload::Write(dest) => (dest, None),
            files::PreparedUpload::StoreInArchive { path, original_name } => (path, Some(original_name)),
        };
        let store_failed = || ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not store the upload");
        let temp = files::upload_temp(&dest);
        let mut field = field;
        let written = async {
            let mut out = tokio::fs::File::create(&temp).await.map_err(|_| store_failed())?;
            while let Some(chunk) = field
                .chunk()
                .await
                .map_err(|_| ApiError::new(StatusCode::BAD_REQUEST, "The upload was interrupted"))?
            {
                tokio::io::AsyncWriteExt::write_all(&mut out, &chunk).await.map_err(|_| store_failed())?;
            }
            // Written out before answering: a dropped tokio file may still be writing its last bytes.
            tokio::io::AsyncWriteExt::flush(&mut out).await.map_err(|_| store_failed())?;
            // And on the disk before saying it was saved.
            out.sync_all().await.map_err(|_| store_failed())?;
            // Keep the file's original modification time when the client sends it.
            if let Some(mtime) = query.mtime.filter(|mtime| *mtime > 0) {
                let file = out.into_std().await;
                let _ = file.set_modified(std::time::UNIX_EPOCH + Duration::from_millis(mtime as u64));
            }
            Ok::<(), ApiError>(())
        }
        .await;
        if let Err(err) = written {
            let _ = tokio::fs::remove_file(&temp).await;
            return Err(err);
        }
        if archived_as.is_none() && dest.is_file() {
            // Uploaded over a file: keep what was there.
            let keep = keeper(&state, &user, "upload");
            let replaced = dest.clone();
            let _ = tokio::task::spawn_blocking(move || keep(&replaced)).await;
        }
        if tokio::fs::rename(&temp, &dest).await.is_err() {
            let _ = tokio::fs::remove_file(&temp).await;
            return Err(store_failed());
        }
        if let Ok(root) = state.root.canonicalize() {
            if let Ok(rel) = dest.strip_prefix(&root) {
                paths.push(rel.to_string_lossy().replace('\\', "/"));
            }
        }
        if let Some(original_name) = archived_as {
            let root = state.root.clone();
            let saved_path = dest.clone();
            tokio::task::spawn_blocking(move || files::record_archived_file(&root, &saved_path, &original_name))
                .await
                .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not update the archive log"))?
                .map_err(ApiError::from)?;
        }
        saved += 1;
    }
    if saved == 0 && skipped == 0 {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "Choose at least one file"));
    }
    if saved > 0 {
        invalidate_sizes(&state, &dir_rel);
        record(&state, &user, "upload", &format!("{saved} file(s)"));
    }
    Ok(Json(json!({ "saved": saved, "skipped": skipped, "paths": paths })))
}

#[derive(Deserialize)]
struct SyncQuery {
    path: Option<String>,
    /// Expected current version: `none`, `dir`, or `<size>:<mtime-ms>`.
    base: Option<String>,
    /// Modification time (ms since the Unix epoch) to give an uploaded file.
    mtime: Option<i64>,
    /// `later`: the client asks for `/api/sync/flush` once it has sent all its files.
    flush: Option<String>,
}

/// More waiting than this and they are flushed without waiting to be asked.
const UNFLUSHED_LIMIT: usize = 100_000;

/// Makes sure of the files uploaded with `flush=later`, for every client.
async fn flush_uploads(state: &AppState) -> Result<usize, ApiError> {
    let _turn = state.flushing.lock().await;
    let files = std::mem::take(&mut *state.unflushed.lock().unwrap_or_else(|err| err.into_inner()));
    let count = files.len();
    if count == 0 {
        return Ok(0);
    }
    let (flushed, files) = tokio::task::spawn_blocking(move || (files::flush_files(&files), files))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not write the files to the disk"))?;
    if flushed.is_err() {
        state.unflushed.lock().unwrap_or_else(|err| err.into_inner()).extend(files);
        return Err(ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not write the files to the disk"));
    }
    Ok(count)
}

async fn sync_flush(State(state): State<std::sync::Arc<AppState>>, headers: HeaderMap) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    require_user(&state, &headers)?;
    require_write(&state)?;
    let files = flush_uploads(&state).await?;
    Ok(Json(json!({ "ok": true, "files": files })))
}

#[derive(Deserialize)]
struct SyncPathBody {
    path: String,
    base: Option<String>,
}

fn sync_conflict(current: Option<files::SyncEntry>) -> ApiError {
    ApiError {
        status: StatusCode::CONFLICT,
        body: json!({ "error": "The item changed on the server", "current": current }),
    }
}

async fn sync_tree(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<SyncQuery>,
) -> Result<impl IntoResponse, ApiError> {
    let (_, access) = require_access(&state, &headers)?;
    let root = state.root.clone();
    let rel = rel_of(&query.path);
    let entries = tokio::task::spawn_blocking(move || {
        files::sync_tree(&root, &rel).map(|mut entries| {
            entries.retain(|entry| access.sees(&root, &entry.path));
            entries
        })
    })
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not list the folder"))?
        .map_err(ApiError::from)?;
    Ok(Json(json!({ "readonly": state.readonly, "entries": entries })))
}

#[derive(Deserialize)]
struct ChangesQuery {
    /// Where the client got to; none to start from now.
    #[serde(default)]
    cursor: String,
    /// Seconds to wait for a change when there is none yet.
    #[serde(default)]
    wait: u64,
    /// Only changes under this folder.
    #[serde(default)]
    path: String,
}

/// What changed in the shared folder since the client's cursor: each path with what is there
/// now (or `deleted`), and the cursor to ask from next. `expired` means the client must list
/// everything again (the server restarted, or changes were missed). `watching` false means the
/// folder could not be watched; `scanning` then says the changes still come, found by the name
/// index: a few seconds after changes made through OwnNAS, minutes after ones made on the disk.
async fn sync_changes(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<ChangesQuery>,
) -> Result<impl IntoResponse, ApiError> {
    let (_, access) = require_access(&state, &headers)?;
    let cursor = (!query.cursor.is_empty()).then_some(query.cursor.as_str());
    let since = state.changes.wait(cursor, Duration::from_secs(query.wait.min(55))).await;
    let watching = state.changes.watching();
    // Without watching, the index's scans find the changes: once it is complete.
    let scanning = !watching && state.file_index.ready();
    let (cursor, paths) = match since {
        crate::changes::Since::Expired { cursor } => {
            return Ok(Json(json!({ "cursor": cursor, "expired": true, "watching": watching, "scanning": scanning, "changes": [] })));
        }
        crate::changes::Since::Changed { cursor, paths } => (cursor, paths),
    };
    let root = state.root.clone();
    let folder = query.path.trim_matches('/').to_string();
    let changes = tokio::task::spawn_blocking(move || {
        paths
            .into_iter()
            .filter(|path| folder.is_empty() || *path == folder || path.starts_with(&format!("{folder}/")))
            .filter(|path| access.sees(&root, path))
            .filter_map(|path| {
                files::sync_change(&root, &path).map(|now| match now {
                    Some(entry) => json!({ "path": entry.path, "dir": entry.dir, "size": entry.size, "mtime": entry.mtime }),
                    None => json!({ "path": path, "deleted": true }),
                })
            })
            .collect::<Vec<_>>()
    })
    .await
    .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not read the changes"))?;
    Ok(Json(json!({ "cursor": cursor, "expired": false, "watching": watching, "scanning": scanning, "changes": changes })))
}

async fn sync_download(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<SyncQuery>,
) -> Result<Response, ApiError> {
    require_user(&state, &headers)?;
    let resolved = files::resolve(&state.root, &rel_of(&query.path))?;
    if resolved.full.is_dir() {
        return Err(FileError::IsADirectory.into());
    }
    let mut file = tokio::fs::File::open(&resolved.full)
        .await
        .map_err(|_| ApiError::from(FileError::NotFound))?;
    // Stamp from the open handle so the version matches the bytes being sent.
    let meta = file
        .metadata()
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not read the file"))?;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0);
    let total = meta.len();
    // A part of the file, for a download going on from where it was cut off. The stamp is the
    // whole file's, so the client can tell if the file changed in between.
    let range = headers.get(header::RANGE).and_then(|value| value.to_str().ok());
    let (status, start, len) = match range_request(range, total) {
        RangeReq::Full => (StatusCode::OK, 0, total),
        RangeReq::Partial(span) => (StatusCode::PARTIAL_CONTENT, span.start, span.len),
        RangeReq::Unsatisfiable => {
            return Ok((StatusCode::RANGE_NOT_SATISFIABLE, [(header::CONTENT_RANGE, format!("bytes */{total}"))]).into_response());
        }
    };
    if start > 0 {
        file.seek(std::io::SeekFrom::Start(start))
            .await
            .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not read the file"))?;
    }
    let mut response = Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "application/octet-stream")
        .header(header::CONTENT_LENGTH, len)
        .header(header::ACCEPT_RANGES, "bytes")
        .header("x-ownnas-size", total)
        .header("x-ownnas-mtime", mtime)
        .header(header::CACHE_CONTROL, "no-store");
    if status == StatusCode::PARTIAL_CONTENT {
        response = response.header(header::CONTENT_RANGE, format!("bytes {start}-{}/{total}", start + len.saturating_sub(1)));
    }
    response
        .body(Body::from_stream(ReaderStream::new(file.take(len))))
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not send the file"))
}

async fn sync_upload(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<SyncQuery>,
    body: Body,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_write(&state)?;
    let base = files::SyncBase::parse(query.base.as_deref())?;
    let root = state.root.clone();
    let rel = rel_of(&query.path);
    let later = query.flush.as_deref() == Some("later");
    let (rel, dest, temp) = tokio::task::spawn_blocking(move || files::sync_prepare_write(&root, &rel))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not store the upload"))?
        .map_err(ApiError::from)?;
    let stored = async {
        let mut out = tokio::fs::File::create(&temp).await?;
        let mut stream = body.into_data_stream();
        while let Some(chunk) = futures_util::StreamExt::next(&mut stream).await {
            let chunk = chunk.map_err(|err| io::Error::new(io::ErrorKind::ConnectionAborted, err))?;
            tokio::io::AsyncWriteExt::write_all(&mut out, &chunk).await?;
        }
        tokio::io::AsyncWriteExt::flush(&mut out).await?;
        if later {
            Ok(())
        } else {
            out.sync_all().await
        }
    }
    .await;
    if let Err(err) = stored {
        let _ = tokio::fs::remove_file(&temp).await;
        return Err(if err.kind() == io::ErrorKind::ConnectionAborted {
            ApiError::new(StatusCode::BAD_REQUEST, "The upload was interrupted")
        } else {
            ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not store the upload")
        });
    }
    let mtime = query.mtime;
    let committed_rel = rel.clone();
    let keep = keeper(&state, &user, "sync");
    let saved_at = dest.clone();
    let outcome = tokio::task::spawn_blocking(move || files::sync_commit_write(&committed_rel, &dest, &temp, base, mtime, &keep))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not store the upload"))?
        .map_err(ApiError::from)?;
    match outcome {
        files::SyncOutcome::Done(entry) => {
            if later {
                let waiting = {
                    let mut unflushed = state.unflushed.lock().unwrap_or_else(|err| err.into_inner());
                    unflushed.push(saved_at);
                    unflushed.len()
                };
                if waiting >= UNFLUSHED_LIMIT {
                    flush_uploads(&state).await?;
                }
            }
            invalidate_sizes(&state, &rel);
            record(&state, &user, "sync-upload", &rel);
            Ok(Json(json!({ "entry": entry })))
        }
        files::SyncOutcome::Conflict(current) => Err(sync_conflict(current)),
    }
}

async fn sync_mkdir(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<SyncPathBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    require_user(&state, &headers)?;
    require_write(&state)?;
    let root = state.root.clone();
    let entry = tokio::task::spawn_blocking(move || files::sync_mkdir(&root, &body.path))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not create the folder"))?
        .map_err(ApiError::from)?;
    Ok(Json(json!({ "entry": entry })))
}

async fn sync_delete(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<SyncPathBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_write(&state)?;
    let base = files::SyncBase::parse(body.base.as_deref())?;
    check_deletable(&state, &body.path)?;
    let root = state.root.clone();
    let rel = body.path.clone();
    let outcome = tokio::task::spawn_blocking(move || files::sync_delete(&root, &rel, base))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not delete the item"))?
        .map_err(ApiError::from)?;
    match outcome {
        files::SyncOutcome::Done(trashed) => {
            match &trashed {
                Some(to) => rewrite_meta(&state, &body.path, to),
                None => delete_meta(&state, &body.path),
            }
            invalidate_sizes(&state, &body.path);
            record(&state, &user, "sync-delete", &body.path);
            Ok(Json(json!({ "ok": true, "trashed": trashed })))
        }
        files::SyncOutcome::Conflict(current) => Err(sync_conflict(current)),
    }
}

// ---------------------------------------------------------------------------
// Terminals
// ---------------------------------------------------------------------------

/// The client's socket address (absent only in tests without a listener).
struct Peer(Option<SocketAddr>);

impl<S: Send + Sync> axum::extract::FromRequestParts<S> for Peer {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut axum::http::request::Parts, _: &S) -> Result<Self, Self::Rejection> {
        Ok(Peer(
            parts
                .extensions
                .get::<axum::extract::ConnectInfo<SocketAddr>>()
                .map(|info| info.0),
        ))
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TerminalConfigBody {
    account_password: String,
    enabled: Option<bool>,
    /// New terminal password; empty removes it.
    password: Option<String>,
    /// Shell command; empty uses the default.
    shell: Option<String>,
}

#[derive(Deserialize)]
struct TerminalUnlockBody {
    password: String,
}

#[derive(Deserialize)]
struct TerminalOpenBody {
    path: Option<String>,
    /// Start this enabled agent (such as "claude") in the new terminal.
    agent: Option<String>,
    cols: Option<u16>,
    rows: Option<u16>,
}

#[derive(Deserialize)]
struct TerminalIdQuery {
    id: String,
}

fn setting(state: &AppState, key: &str) -> Option<String> {
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    db::get_setting(&conn, key).ok().flatten()
}

fn terminal_enabled(state: &AppState) -> bool {
    !state.readonly
        && crate::terminal::available()
        && setting(state, crate::terminal::SETTING_ENABLED).as_deref() == Some("1")
}

/// Loopback, private LAN, link-local, and CGNAT (Tailscale and similar VPNs) addresses.
fn local_network(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            v4.is_loopback() || v4.is_private() || v4.is_link_local() || (a == 100 && (64..128).contains(&b))
        }
        std::net::IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return local_network(std::net::IpAddr::V4(v4));
            }
            let first = v6.segments()[0];
            v6.is_loopback() || (first & 0xfe00) == 0xfc00 || (first & 0xffc0) == 0xfe80
        }
    }
}

/// Terminals are refused over plain HTTP from the open internet. A trusted reverse proxy
/// (this machine, or `--trusted-proxy`) reports the real client and scheme.
fn terminal_transport_ok(state: &AppState, headers: &HeaderMap, peer: &Peer) -> bool {
    over_https(state, headers, peer) || client_ip(state, headers, peer).is_some_and(local_network)
}

fn terminal_locked_error() -> ApiError {
    ApiError {
        status: StatusCode::FORBIDDEN,
        body: json!({ "error": "Enter the terminal password", "locked": true }),
    }
}

/// Checks everything needed to use terminals and returns the user and their token hash.
fn terminal_access(state: &AppState, headers: &HeaderMap, peer: &Peer) -> Result<(User, String), ApiError> {
    let (user, token) = require_user(state, headers)?;
    require_admin(&user)?;
    if !crate::terminal::available() {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "Terminals are not available on this platform"));
    }
    require_write(state)?;
    if !terminal_enabled(state) {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "Terminals are turned off. An administrator can turn them on in Settings.",
        ));
    }
    if !terminal_transport_ok(state, headers, peer) {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "Terminals need HTTPS when you connect from outside your network or VPN",
        ));
    }
    // A terminal is this computer's shell: from the internet, a password alone is not enough.
    let from_outside = !client_ip(state, headers, peer).is_some_and(local_network);
    if from_outside && db::two_factor(&state.db.lock().unwrap_or_else(|err| err.into_inner()), user.id).secret.is_none() {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "Turn on two-factor sign-in (the shield button at the top) to use terminals from outside your network or VPN",
        ));
    }
    let token_hash = auth::token_hash(&token);
    if setting(state, crate::terminal::SETTING_PASSWORD).is_some() && !state.terminals.is_unlocked(&token_hash) {
        return Err(terminal_locked_error());
    }
    Ok((user, token_hash))
}

async fn terminal_config(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    peer: Peer,
) -> Result<impl IntoResponse, ApiError> {
    let (user, token) = require_user(&state, &headers)?;
    require_admin(&user)?;
    Ok(Json(json!({
        "available": crate::terminal::available() && !state.readonly,
        "enabled": terminal_enabled(&state),
        "passwordSet": setting(&state, crate::terminal::SETTING_PASSWORD).is_some(),
        "unlocked": state.terminals.is_unlocked(&auth::token_hash(&token)),
        "secureTransport": terminal_transport_ok(&state, &headers, &peer),
        "shell": setting(&state, crate::terminal::SETTING_SHELL).unwrap_or_default(),
        "defaultShell": crate::terminal::default_shell(),
    })))
}

async fn set_terminal_config(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<TerminalConfigBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_admin(&user)?;
    if state.readonly || !crate::terminal::available() {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "Terminals are not available on this server"));
    }
    // A stolen session cookie must not be enough to turn on a shell or change its password.
    confirm_account_password(&state, &user, &body.account_password, "terminal-settings")?;
    let password_hash = match body.password.as_deref() {
        Some("") => Some(None),
        Some(password) => {
            auth::validate_password(password).map_err(|message| ApiError::new(StatusCode::BAD_REQUEST, message))?;
            Some(Some(auth::hash_password(password).map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?))
        }
        None => None,
    };
    {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        let save = |key: &str, value: Option<&str>| {
            db::set_setting(&conn, key, value).map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))
        };
        if let Some(enabled) = body.enabled {
            save(crate::terminal::SETTING_ENABLED, Some(if enabled { "1" } else { "0" }))?;
        }
        if let Some(hash) = &password_hash {
            save(crate::terminal::SETTING_PASSWORD, hash.as_deref())?;
        }
        if let Some(shell) = &body.shell {
            let shell = shell.trim();
            save(crate::terminal::SETTING_SHELL, (!shell.is_empty()).then_some(shell))?;
        }
    }
    if body.enabled == Some(false) {
        state.terminals.kill_all();
    }
    if password_hash.is_some() || body.enabled == Some(false) {
        state.terminals.lock(None);
    }
    record(&state, &user, "terminal-settings", if terminal_enabled(&state) { "on" } else { "off" });
    Ok(Json(json!({ "ok": true })))
}

async fn terminal_unlock(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<TerminalUnlockBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, token) = require_user(&state, &headers)?;
    require_admin(&user)?;
    let Some(hash) = setting(&state, crate::terminal::SETTING_PASSWORD) else {
        return Ok(Json(json!({ "ok": true })));
    };
    let gate_key = format!("terminal:{}", user.username);
    {
        let mut gate = state.attempts.lock().unwrap_or_else(|err| err.into_inner());
        if !login_allowed(&mut gate, &gate_key) {
            return Err(ApiError::new(StatusCode::TOO_MANY_REQUESTS, "Too many attempts. Wait a few minutes and try again."));
        }
    }
    if !auth::verify_password(&body.password, &hash) {
        let mut gate = state.attempts.lock().unwrap_or_else(|err| err.into_inner());
        login_failed(&mut gate, &gate_key);
        record(&state, &user, "terminal-unlock-failed", "");
        return Err(ApiError::new(StatusCode::FORBIDDEN, "That terminal password is not correct"));
    }
    login_succeeded(&mut state.attempts.lock().unwrap_or_else(|err| err.into_inner()), &gate_key);
    state.terminals.unlock(&auth::token_hash(&token));
    Ok(Json(json!({ "ok": true })))
}

async fn terminal_lock(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (_, token) = require_user(&state, &headers)?;
    state.terminals.lock(Some(&auth::token_hash(&token)));
    Ok(Json(json!({ "ok": true })))
}

async fn list_terminals(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    peer: Peer,
) -> Result<impl IntoResponse, ApiError> {
    terminal_access(&state, &headers, &peer)?;
    Ok(Json(json!({ "terminals": state.terminals.list() })))
}

async fn open_terminal(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    peer: Peer,
    Json(body): Json<TerminalOpenBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = terminal_access(&state, &headers, &peer)?;
    let resolved = files::resolve(&state.root, &rel_of(&body.path))?;
    if !resolved.full.is_dir() {
        return Err(FileError::NotADirectory.into());
    }
    let launcher = match body.agent.as_deref().filter(|agent| !agent.is_empty()) {
        Some(agent) => Some(
            crate::agents::launchers(setting(&state, crate::agents::SETTING_LAUNCHERS).as_deref())
                .into_iter()
                .find(|item| item.id == agent)
                .ok_or_else(|| ApiError::new(StatusCode::FORBIDDEN, "An administrator has not enabled that agent"))?,
        ),
        None => None,
    };
    let shell = setting(&state, crate::terminal::SETTING_SHELL);
    let agent_url = state.agent_url.get().cloned();
    let label = resolved.rel.clone();
    let username = user.username.clone();
    let worker = state.clone();
    let info = tokio::task::spawn_blocking(move || {
        worker.terminals.spawn(
            &resolved.full,
            &resolved.rel,
            shell.as_deref(),
            &username,
            body.cols.unwrap_or(100),
            body.rows.unwrap_or(30),
            agent_url.as_deref(),
        )
    })
    .await
    .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not open a terminal"))?
    .map_err(|err| ApiError::new(StatusCode::BAD_REQUEST, err))?;
    let where_ = if label.is_empty() { "/" } else { label.as_str() };
    let info = match &launcher {
        Some(launcher) => {
            if let Some(session) = state.terminals.get(&info.id) {
                session.rename(&launcher.label);
                session.type_when_ready(format!("{}\r", launcher.command));
                session.info()
            } else {
                info
            }
        }
        None => info,
    };
    match &launcher {
        Some(launcher) => record(&state, &user, "terminal-agent", &format!("{} in {where_}", launcher.label)),
        None => record(&state, &user, "terminal-open", where_),
    }
    Ok(Json(json!({ "terminal": info })))
}

async fn close_terminal(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    peer: Peer,
    Query(query): Query<TerminalIdQuery>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = terminal_access(&state, &headers, &peer)?;
    let session = state
        .terminals
        .remove(&query.id)
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "That terminal is already closed"))?;
    let path = session.info().path;
    record(&state, &user, "terminal-close", if path.is_empty() { "/" } else { &path });
    Ok(Json(json!({ "ok": true })))
}

/// Browsers send cookies on cross-site WebSocket requests, so the Origin must match.
pub(crate) fn same_origin(headers: &HeaderMap) -> bool {
    let Some(origin) = headers.get(header::ORIGIN).and_then(|value| value.to_str().ok()) else {
        return true;
    };
    let origin_host = origin.split_once("://").map(|(_, host)| host).unwrap_or(origin);
    ["x-forwarded-host", "host"].iter().any(|name| {
        headers
            .get(*name)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|host| host.eq_ignore_ascii_case(origin_host))
    })
}

async fn terminal_socket(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    peer: Peer,
    Query(query): Query<TerminalIdQuery>,
    upgrade: axum::extract::ws::WebSocketUpgrade,
) -> Result<Response, ApiError> {
    // A browser never attaches a bearer token by itself, so only cookie sign-ins need the Origin
    // check. Native apps send `Authorization: Bearer` on the handshake.
    if bearer_token(&headers).is_none() && !same_origin(&headers) {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "Cross-site terminal connections are not allowed"));
    }
    terminal_access(&state, &headers, &peer)?;
    let session = state
        .terminals
        .get(&query.id)
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "That terminal is closed"))?;
    Ok(upgrade.on_upgrade(move |socket| terminal_pump(socket, session)))
}

fn exit_message(code: Option<u32>) -> axum::extract::ws::Message {
    axum::extract::ws::Message::Text(json!({ "type": "exit", "code": code }).to_string().into())
}

async fn terminal_pump(mut socket: axum::extract::ws::WebSocket, session: std::sync::Arc<crate::terminal::Session>) {
    use axum::extract::ws::Message;
    use crate::terminal::Event;
    use tokio::sync::broadcast::error::RecvError;

    let (scrollback, exit, mut events) = session.attach();
    if socket.send(Message::Binary(scrollback.into())).await.is_err() {
        return;
    }
    if let Some(code) = exit {
        let _ = socket.send(exit_message(code)).await;
        return;
    }
    loop {
        tokio::select! {
            event = events.recv() => match event {
                Ok(Event::Output(bytes)) => {
                    if socket.send(Message::Binary(bytes.as_ref().clone().into())).await.is_err() {
                        break;
                    }
                }
                Ok(Event::Exit(code)) => {
                    let _ = socket.send(exit_message(code)).await;
                    break;
                }
                Err(RecvError::Lagged(_)) => {
                    // This browser fell behind: redraw it from the scrollback.
                    let (scrollback, _, fresh) = session.attach();
                    events = fresh;
                    let reset = Message::Text(json!({ "type": "reset" }).to_string().into());
                    if socket.send(reset).await.is_err() || socket.send(Message::Binary(scrollback.into())).await.is_err() {
                        break;
                    }
                }
                Err(RecvError::Closed) => break,
            },
            message = socket.recv() => match message {
                Some(Ok(Message::Binary(bytes))) => session.write(bytes.to_vec()),
                Some(Ok(Message::Text(text))) => {
                    let Ok(control) = serde_json::from_str::<serde_json::Value>(text.as_str()) else { continue };
                    match control["type"].as_str() {
                        Some("input") => {
                            if let Some(data) = control["data"].as_str() {
                                session.write(data.as_bytes().to_vec());
                            }
                        }
                        Some("resize") => {
                            let size = |key: &str| control[key].as_u64().map(|value| value.min(u16::MAX as u64) as u16);
                            if let (Some(cols), Some(rows)) = (size("cols"), size("rows")) {
                                session.resize(cols, rows);
                            }
                        }
                        _ => {}
                    }
                }
                Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                Some(Ok(_)) => {}
            },
        }
    }
}

/// Lets phones install OwnNAS as a home-screen app.
async fn manifest() -> impl IntoResponse {
    ([(header::CONTENT_TYPE, "application/manifest+json"), (header::CACHE_CONTROL, "no-cache")], MANIFEST)
}

fn png(bytes: &'static [u8]) -> impl IntoResponse {
    ([(header::CONTENT_TYPE, "image/png"), (header::CACHE_CONTROL, "public, max-age=86400")], bytes)
}

async fn terminal_page() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (header::CACHE_CONTROL, "no-cache"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::X_FRAME_OPTIONS, "SAMEORIGIN"),
            (
                header::CONTENT_SECURITY_POLICY,
                // xterm.js writes its colors and cell sizes into <style> elements. This page
                // shows only terminal output, so inline styles are allowed here and nowhere else.
                "default-src 'self'; img-src 'self' data:; style-src 'self' 'unsafe-inline'; script-src 'self'; connect-src 'self'; frame-ancestors 'self'; base-uri 'none'; form-action 'none'",
            ),
            (header::REFERRER_POLICY, "no-referrer"),
        ],
        TERMINAL_HTML,
    )
}

async fn terminal_javascript() -> impl IntoResponse {
    app_module_javascript(TERMINAL_JS)
}

async fn terminal_panel_javascript() -> impl IntoResponse {
    app_module_javascript(TERMINAL_PANEL_JS)
}

async fn terminal_css() -> impl IntoResponse {
    ([(header::CONTENT_TYPE, "text/css; charset=utf-8"), (header::CACHE_CONTROL, "no-cache")], TERMINAL_CSS)
}

async fn xterm_module() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/javascript; charset=utf-8"), (header::CACHE_CONTROL, "public, max-age=86400")],
        XTERM_JS,
    )
}

async fn xterm_fit_module() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/javascript; charset=utf-8"), (header::CACHE_CONTROL, "public, max-age=86400")],
        XTERM_FIT_JS,
    )
}

async fn xterm_css() -> impl IntoResponse {
    ([(header::CONTENT_TYPE, "text/css; charset=utf-8"), (header::CACHE_CONTROL, "public, max-age=86400")], XTERM_CSS)
}

// ---------------------------------------------------------------------------
// Coding agents in terminals
// ---------------------------------------------------------------------------

/// Starts the loopback-only listener that agent hooks report to, and the poller that
/// detects agents running in terminals. Hooks never see HTTPS or the network this way.
pub async fn start_agent_services(state: std::sync::Arc<AppState>) {
    if !crate::terminal::available() || state.agent_url.get().is_some() {
        return;
    }
    match tokio::net::TcpListener::bind("127.0.0.1:0").await {
        Ok(listener) => {
            if let Ok(addr) = listener.local_addr() {
                let _ = state.agent_url.set(format!("http://{addr}/agent-events"));
            }
            let app = Router::new()
                .route("/agent-events", post(agent_event))
                .layer(DefaultBodyLimit::max(2 * 1024 * 1024))
                .with_state(state.clone());
            tokio::spawn(async move {
                let _ = axum::serve(listener, app).await;
            });
        }
        Err(err) => eprintln!("Agent status in terminals is unavailable: {err}"),
    }
    let poller = state.clone();
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(1));
        loop {
            tick.tick().await;
            let state = poller.clone();
            let _ = tokio::task::spawn_blocking(move || state.terminals.poll_agents()).await;
        }
    });
}

/// Maps a path an agent reported to a path in the library, if it is inside it.
fn library_path(root: &std::path::Path, cwd: &std::path::Path, path: &str) -> Option<String> {
    let path = std::path::Path::new(path);
    let full = if path.is_absolute() { path.to_path_buf() } else { cwd.join(path) };
    // A deleted file cannot be canonicalized, but its folder usually can.
    let full = full.canonicalize().ok().or_else(|| {
        let parent = full.parent()?.canonicalize().ok()?;
        Some(parent.join(full.file_name()?))
    })?;
    let root = root.canonicalize().ok()?;
    let rel = full.strip_prefix(&root).ok()?;
    let parts: Vec<String> = rel.components().map(|part| part.as_os_str().to_string_lossy().to_string()).collect();
    (!parts.is_empty()).then(|| parts.join("/"))
}

async fn agent_event(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<serde_json::Value>,
) -> StatusCode {
    let Some(token) = headers.get("x-ownnas-agent-token").and_then(|value| value.to_str().ok()) else {
        return StatusCode::UNAUTHORIZED;
    };
    let Some(session) = state.terminals.by_hook_token(token) else {
        return StatusCode::UNAUTHORIZED;
    };
    let root = state.root.clone();
    let rel = |path: &str| library_path(&root, session.cwd(), path);
    let event = &body["event"];
    match body["agent"].as_str() {
        Some("claude") => session.update_agent(|agent| agent.apply_claude(event, &rel)),
        Some("opencode") => session.update_agent(|agent| agent.apply_opencode(event, &rel)),
        _ => return StatusCode::BAD_REQUEST,
    }
    StatusCode::NO_CONTENT
}

/// Server-sent events with the full terminal list whenever a terminal or its agent changes.
async fn agent_stream(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    peer: Peer,
) -> Result<impl IntoResponse, ApiError> {
    use axum::response::sse::{Event, KeepAlive, Sse};
    terminal_access(&state, &headers, &peer)?;
    let changes = state.terminals.subscribe();
    let stream = futures_util::stream::unfold((state, changes, true), |(state, mut changes, first)| async move {
        if !first {
            match changes.recv().await {
                Ok(()) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                Err(tokio::sync::broadcast::error::RecvError::Closed) => return None,
            }
            // Coalesce bursts (a tool call fires several hooks at once).
            tokio::time::sleep(Duration::from_millis(150)).await;
            while changes.try_recv().is_ok() {}
        }
        if !terminal_enabled(&state) {
            return None;
        }
        let payload = json!({ "terminals": state.terminals.list() }).to_string();
        Some((Ok::<_, std::convert::Infallible>(Event::default().event("terminals").data(payload)), (state, changes, false)))
    });
    Ok(([(header::CACHE_CONTROL, "no-store")], Sse::new(stream).keep_alive(KeepAlive::default())))
}

#[derive(Deserialize)]
struct TerminalIdBody {
    id: String,
}

async fn terminal_seen(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    peer: Peer,
    Json(body): Json<TerminalIdBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    terminal_access(&state, &headers, &peer)?;
    if let Some(session) = state.terminals.get(&body.id) {
        session.seen();
    }
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct TerminalRenameBody {
    id: String,
    name: String,
}

async fn rename_terminal(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    peer: Peer,
    Json(body): Json<TerminalRenameBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    terminal_access(&state, &headers, &peer)?;
    let session = state
        .terminals
        .get(&body.id)
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "That terminal is closed"))?;
    session.rename(&body.name);
    Ok(Json(json!({ "terminal": session.info() })))
}

/// The library folder a terminal is in now, for showing it in the file browser.
async fn terminal_cwd(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    peer: Peer,
    Query(query): Query<TerminalIdQuery>,
) -> Result<impl IntoResponse, ApiError> {
    terminal_access(&state, &headers, &peer)?;
    let session = state
        .terminals
        .get(&query.id)
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "That terminal is closed"))?;
    let root = state.root.clone();
    let (current, start) = tokio::task::spawn_blocking(move || {
        let current = session.current_dir();
        (current, session.cwd().to_path_buf())
    })
    .await
    .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not read the folder"))?;
    let inside = |dir: &std::path::Path| {
        let root_canon = root.canonicalize().ok()?;
        let dir = dir.canonicalize().ok()?;
        if dir == root_canon {
            return Some(String::new());
        }
        library_path(&root, &dir, &dir.to_string_lossy())
    };
    match inside(&current) {
        Some(path) => Ok(Json(json!({ "path": path, "outside": false }))),
        None => Ok(Json(json!({
            "path": inside(&start).unwrap_or_default(),
            "outside": true,
            "current": current.display().to_string(),
        }))),
    }
}

#[derive(Deserialize)]
struct TerminalPathsBody {
    paths: Vec<String>,
}

/// Turns library paths (files dragged from the file list) into paths to type in a terminal:
/// relative to the folder the shell is in when they are inside it, absolute otherwise.
async fn terminal_paths(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    peer: Peer,
    Query(query): Query<TerminalIdQuery>,
    Json(body): Json<TerminalPathsBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    terminal_access(&state, &headers, &peer)?;
    let session = state
        .terminals
        .get(&query.id)
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "That terminal is closed"))?;
    if body.paths.len() > 1000 {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "Too many files"));
    }
    let root = state.root.clone();
    let paths = tokio::task::spawn_blocking(move || -> Result<Vec<String>, FileError> {
        let here = session.current_dir().canonicalize().ok();
        body.paths
            .iter()
            .map(|rel| {
                let full = files::resolve(&root, rel)?.full;
                let relative = here.as_ref().and_then(|dir| full.strip_prefix(dir).ok());
                Ok(match relative {
                    Some(inside) if inside.as_os_str().is_empty() => ".".to_string(),
                    Some(inside) => inside.to_string_lossy().into_owned(),
                    None => full.to_string_lossy().into_owned(),
                })
            })
            .collect()
    })
    .await
    .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not find the files"))??;
    Ok(Json(json!({ "paths": paths })))
}

#[derive(Deserialize)]
struct TerminalUploadQuery {
    id: String,
    name: Option<String>,
}

/// File name safe to type into any shell without quoting.
fn pasted_file_name(name: &str) -> String {
    let name = name.rsplit(['/', '\\']).next().unwrap_or("");
    let clean: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') { c } else { '_' })
        .collect();
    let clean = clean.trim_matches('.').chars().take(120).collect::<String>();
    if clean.trim_matches('_').is_empty() { "pasted-file".to_string() } else { clean }
}

/// Folder, in the terminal's folder, that holds files pasted into it until the terminal closes.
const PASTED_DIR: &str = "pasted";

/// Stores a file pasted or dropped into a terminal and returns its path on the server.
async fn terminal_upload(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    peer: Peer,
    Query(query): Query<TerminalUploadQuery>,
    body: Body,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    terminal_access(&state, &headers, &peer)?;
    let session = state
        .terminals
        .get(&query.id)
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "That terminal is closed"))?;
    // A `pasted` folder where the terminal is, so agents running there can find and read the
    // files: many only look inside their own folder.
    let located = {
        let root = state.root.clone();
        let session = session.clone();
        tokio::task::spawn_blocking(move || {
            let root = root.canonicalize().ok()?;
            [session.current_dir(), session.cwd().to_path_buf()].into_iter().find_map(|candidate| {
                let dir = candidate.canonicalize().ok()?;
                let rel = dir.strip_prefix(&root).ok()?.to_string_lossy().replace('\\', "/");
                if files::is_under_trash(&rel) {
                    return None;
                }
                let rel = if rel.is_empty() { PASTED_DIR.to_string() } else { format!("{rel}/{PASTED_DIR}") };
                Some((dir.join(PASTED_DIR), rel))
            })
        })
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not store the pasted file"))?
    };
    // Outside the library (or in the Trash), fall back to the server's own folder.
    let (dir, library_dir) = match located {
        Some((dir, rel)) => (dir, Some(rel)),
        None => (state.terminal_uploads.join(&query.id), None),
    };
    tokio::fs::create_dir_all(&dir)
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not store the pasted file"))?;
    if library_dir.is_some() {
        // Keep pasted files out of `git status`, so agents do not commit them.
        let ignore = dir.join(".gitignore");
        if !tokio::fs::try_exists(&ignore).await.unwrap_or(true) {
            let _ = tokio::fs::write(&ignore, crate::terminal::PASTED_GITIGNORE).await;
        }
    }
    let name = pasted_file_name(query.name.as_deref().unwrap_or(""));
    let (stem, ext) = match name.rfind('.') {
        Some(index) if index > 0 => (&name[..index], &name[index..]),
        _ => (name.as_str(), ""),
    };
    let mut dest = dir.join(&name);
    let mut counter = 2;
    while tokio::fs::try_exists(&dest).await.unwrap_or(false) {
        dest = dir.join(format!("{stem}-{counter}{ext}"));
        counter += 1;
    }
    const MAX_BYTES: u64 = 2 * 1024 * 1024 * 1024;
    let stored = async {
        let mut out = tokio::fs::File::create(&dest).await?;
        let mut written = 0u64;
        let mut stream = body.into_data_stream();
        while let Some(chunk) = futures_util::StreamExt::next(&mut stream).await {
            let chunk = chunk.map_err(|err| io::Error::new(io::ErrorKind::ConnectionAborted, err))?;
            written += chunk.len() as u64;
            if written > MAX_BYTES {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "too large"));
            }
            tokio::io::AsyncWriteExt::write_all(&mut out, &chunk).await?;
        }
        tokio::io::AsyncWriteExt::flush(&mut out).await
    }
    .await;
    if let Err(err) = stored {
        let _ = tokio::fs::remove_file(&dest).await;
        return Err(match err.kind() {
            io::ErrorKind::InvalidData => ApiError::new(StatusCode::PAYLOAD_TOO_LARGE, "Files pasted into a terminal can be up to 2 GB"),
            io::ErrorKind::ConnectionAborted => ApiError::new(StatusCode::BAD_REQUEST, "The upload was interrupted"),
            _ => ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not store the pasted file"),
        });
    }
    session.track_upload(&dest);
    if let Some(rel) = library_dir {
        invalidate_sizes(&state, &rel);
    }
    Ok(Json(json!({ "path": dest.display().to_string() })))
}

/// `git status` for the repository a terminal's folder belongs to.
async fn terminal_changes(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    peer: Peer,
    Query(query): Query<TerminalIdQuery>,
) -> Result<impl IntoResponse, ApiError> {
    terminal_access(&state, &headers, &peer)?;
    let session = state
        .terminals
        .get(&query.id)
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "That terminal is closed"))?;
    let root = state.root.clone();
    // Where the terminal is now (after any `cd`), as Show folder does, not where it started.
    let changes = tokio::task::spawn_blocking(move || git_changes(&root, &session.current_dir()))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not read the changes"))?
        .map_err(|err| ApiError::new(StatusCode::BAD_REQUEST, err))?;
    Ok(Json(changes))
}

fn git_changes(root: &std::path::Path, cwd: &std::path::Path) -> Result<serde_json::Value, String> {
    let git = |dir: &std::path::Path, args: &[&str]| {
        std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .env("GIT_OPTIONAL_LOCKS", "0")
            .output()
            .map_err(|_| "Git is not installed on the server".to_string())
    };
    let top = git(cwd, &["rev-parse", "--show-toplevel"])?;
    if !top.status.success() {
        return Ok(json!({ "repo": false }));
    }
    let top = std::path::PathBuf::from(String::from_utf8_lossy(&top.stdout).trim().to_string());
    let branch = git(&top, &["rev-parse", "--abbrev-ref", "HEAD"])
        .ok()
        .filter(|out| out.status.success())
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string());
    let summary = git(&top, &["diff", "--shortstat", "HEAD"])
        .ok()
        .filter(|out| out.status.success())
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string())
        .filter(|text| !text.is_empty());
    let status = git(&top, &["status", "--porcelain=v1", "-z", "--untracked-files=all"])?;
    if !status.status.success() {
        return Err("Git could not read this repository".into());
    }
    // Lines added and removed per file, against the last commit (staged or not).
    let mut counts: std::collections::HashMap<String, (Option<u64>, Option<u64>)> = std::collections::HashMap::new();
    if let Ok(out) = git(&top, &["diff", "--numstat", "-z", "--no-renames", "HEAD"]) {
        if out.status.success() {
            for record in String::from_utf8_lossy(&out.stdout).split('\0').filter(|r| !r.is_empty()) {
                let mut fields = record.splitn(3, '\t');
                if let (Some(added), Some(deleted), Some(path)) = (fields.next(), fields.next(), fields.next()) {
                    // Binary files count as "-".
                    counts.insert(path.to_string(), (added.parse().ok(), deleted.parse().ok()));
                }
            }
        }
    }
    let raw = String::from_utf8_lossy(&status.stdout).to_string();
    let mut parts = raw.split('\0').filter(|part| !part.is_empty());
    let mut files = Vec::new();
    let mut total = 0usize;
    while let Some(entry) = parts.next() {
        if entry.len() < 4 {
            continue;
        }
        let code = entry[..2].trim().to_string();
        let path = entry[3..].to_string();
        if code.starts_with('R') || code.starts_with('C') {
            parts.next(); // the original name
        }
        total += 1;
        if files.len() < 300 {
            let full = top.join(&path);
            let (added, deleted) = match counts.get(&path) {
                Some(&(added, deleted)) => (added, deleted),
                // A new file: all its lines are added (if it is text and not huge).
                None if code == "??" => (
                    std::fs::metadata(&full)
                        .ok()
                        .filter(|meta| meta.is_file() && meta.len() <= 2 * 1024 * 1024)
                        .and_then(|_| std::fs::read(&full).ok())
                        .filter(|bytes| !bytes.contains(&0))
                        .map(|bytes| bytecount_lines(&bytes)),
                    Some(0),
                ),
                None => (None, None),
            };
            files.push(json!({
                "status": if code == "??" { "new".to_string() } else { code },
                "name": path,
                "path": library_path(root, &top, &full.to_string_lossy()),
                "added": added,
                "deleted": deleted,
            }));
        }
    }
    Ok(json!({
        "repo": true,
        "repoName": top.file_name().map(|name| name.to_string_lossy().into_owned()),
        "branch": branch,
        "summary": summary,
        "total": total,
        "files": files,
    }))
}

fn bytecount_lines(bytes: &[u8]) -> u64 {
    let breaks = bytes.iter().filter(|&&b| b == b'\n').count() as u64;
    breaks + u64::from(!bytes.is_empty() && !bytes.ends_with(b"\n"))
}

#[derive(Deserialize)]
struct TerminalDiffQuery {
    id: String,
    /// A path inside the repository, as the changes list gives it.
    file: String,
}

/// What changed in one file of the repository a terminal is in: `git diff` against the last
/// commit, or the whole file for one Git does not know yet.
async fn terminal_diff(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    peer: Peer,
    Query(query): Query<TerminalDiffQuery>,
) -> Result<impl IntoResponse, ApiError> {
    terminal_access(&state, &headers, &peer)?;
    let session = state
        .terminals
        .get(&query.id)
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "That terminal is closed"))?;
    let diff = tokio::task::spawn_blocking(move || git_diff(&session.current_dir(), &query.file))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not read the changes"))?
        .map_err(|err| ApiError::new(StatusCode::BAD_REQUEST, err))?;
    Ok(Json(diff))
}

fn git_diff(cwd: &std::path::Path, file: &str) -> Result<serde_json::Value, String> {
    const LIMIT: usize = 512 * 1024;
    let inside = !file.is_empty() && std::path::Path::new(file).components().all(|part| matches!(part, std::path::Component::Normal(_)));
    if !inside {
        return Err("Choose a file in the repository".into());
    }
    let git = |dir: &std::path::Path, args: &[&str]| {
        std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .env("GIT_OPTIONAL_LOCKS", "0")
            .output()
            .map_err(|_| "Git is not installed on the server".to_string())
    };
    let top = git(cwd, &["rev-parse", "--show-toplevel"])?;
    if !top.status.success() {
        return Err("The terminal is no longer in a Git repository".into());
    }
    let top = std::path::PathBuf::from(String::from_utf8_lossy(&top.stdout).trim().to_string());
    let mut out = git(&top, &["diff", "--no-color", "--no-ext-diff", "HEAD", "--", file])?.stdout;
    if out.is_empty() {
        // Not tracked yet (or no commit yet): the whole file, as added.
        out = git(&top, &["diff", "--no-color", "--no-ext-diff", "--no-index", "--", "/dev/null", file])?.stdout;
    }
    let truncated = out.len() > LIMIT;
    if truncated {
        let cut = out[..LIMIT].iter().rposition(|&b| b == b'\n').map_or(LIMIT, |at| at + 1);
        out.truncate(cut);
    }
    Ok(json!({ "diff": String::from_utf8_lossy(&out), "truncated": truncated }))
}

#[derive(Deserialize)]
struct IntegrationBody {
    agent: String,
    installed: bool,
}

/// The agents found on this computer, and which are enabled with what command (administrators
/// with terminal access).
async fn agents_found(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    peer: Peer,
) -> Result<impl IntoResponse, ApiError> {
    terminal_access(&state, &headers, &peer)?;
    let shell = setting(&state, crate::terminal::SETTING_SHELL)
        .filter(|shell| !shell.trim().is_empty())
        .unwrap_or_else(crate::terminal::default_shell);
    let found = tokio::task::spawn_blocking(move || crate::agents::detect(&shell))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not look for agents"))?;
    let enabled = crate::agents::launchers(setting(&state, crate::agents::SETTING_LAUNCHERS).as_deref());
    let agents: Vec<_> = found
        .into_iter()
        .map(|agent| {
            let on = enabled.iter().find(|item| item.id == agent.id);
            json!({
                "id": agent.id,
                "label": agent.label,
                "path": agent.path,
                "enabled": on.is_some(),
                "command": on.map(|item| item.command.clone()).unwrap_or_else(|| agent.id.clone()),
            })
        })
        .collect();
    Ok(Json(json!({ "agents": agents })))
}

/// The agents people may start in a folder. Empty unless terminals are on and this account may
/// use them, so apps can simply hide the choices.
async fn agent_launchers(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, ApiError> {
    let (user, _) = require_user(&state, &headers)?;
    if !user.is_admin || !terminal_enabled(&state) || !crate::terminal::available() {
        return Ok(Json(json!({ "launchers": [] })));
    }
    let list: Vec<_> = crate::agents::launchers(setting(&state, crate::agents::SETTING_LAUNCHERS).as_deref())
        .into_iter()
        .map(|item| json!({ "id": item.id, "label": item.label }))
        .collect();
    Ok(Json(json!({ "launchers": list })))
}

#[derive(Deserialize)]
struct LaunchersBody {
    launchers: Vec<crate::agents::Launcher>,
}

/// Chooses which agents may be started in a folder, and the command that starts each.
async fn set_agent_launchers(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    peer: Peer,
    Json(body): Json<LaunchersBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = terminal_access(&state, &headers, &peer)?;
    let clean = crate::agents::validate(&body.launchers).map_err(|err| ApiError::new(StatusCode::BAD_REQUEST, err))?;
    let text = serde_json::to_string(&clean).map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()))?;
    {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        db::set_setting(&conn, crate::agents::SETTING_LAUNCHERS, (!clean.is_empty()).then_some(text.as_str()))
            .map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?;
    }
    let names: Vec<_> = clean.iter().map(|item| crate::agents::display_name(&item.id).to_string()).collect();
    record(&state, &user, "agent-launchers", &if names.is_empty() { "none".to_string() } else { names.join(", ") });
    Ok(Json(json!({ "ok": true })))
}

async fn agent_integrations(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    peer: Peer,
) -> Result<impl IntoResponse, ApiError> {
    terminal_access(&state, &headers, &peer)?;
    let list = tokio::task::spawn_blocking(crate::agents::integrations)
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not read the agent settings"))?;
    Ok(Json(json!({ "integrations": list })))
}

async fn set_agent_integration(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    peer: Peer,
    Json(body): Json<IntegrationBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = terminal_access(&state, &headers, &peer)?;
    let exe = std::env::current_exe()
        .and_then(|exe| exe.canonicalize())
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not find the OwnNAS program"))?;
    let agent = body.agent.clone();
    tokio::task::spawn_blocking(move || {
        if body.installed {
            crate::agents::install(&body.agent, &exe)
        } else {
            crate::agents::uninstall(&body.agent)
        }
    })
    .await
    .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not change the agent settings"))?
    .map_err(|err| ApiError::new(StatusCode::BAD_REQUEST, err))?;
    record(&state, &user, if body.installed { "agent-integration-on" } else { "agent-integration-off" }, &agent);
    Ok(Json(json!({ "ok": true })))
}

/// Where a photo came from and the smaller copies made from it (by SHA-256), with where each copy
/// is now, for the preview.
fn versions_of(conn: &rusqlite::Connection, state: &AppState, path: &str) -> serde_json::Value {
    let Ok(hash) = conn.query_row("SELECT sha256 FROM file_hashes WHERE path = ?1", [path], |r| r.get::<_, String>(0)) else {
        return json!({ "earlier": [], "later": [] });
    };
    // Where a photo with that hash is now: where it was made, if it is still there, or else any
    // other file with the same contents.
    let here = |sha: &str, made_at: &str| -> Option<String> {
        let mut paths: Vec<String> = db::paths_with_hash(conn, sha).into_iter().map(|(p, _, _)| p).collect();
        paths.sort_by_key(|p| p != made_at);
        paths.into_iter().find(|p| !files::is_under_trash(p) && files::resolve(&state.root, p).is_ok_and(|f| f.full.is_file()))
    };
    let earlier: Vec<serde_json::Value> = db::earlier_versions(conn, &hash)
        .into_iter()
        .map(|v| {
            let now = here(&v.parent, &v.parent_path);
            json!({ "version": v, "parentNow": now })
        })
        .collect();
    let later: Vec<serde_json::Value> = db::later_versions(conn, &hash)
        .into_iter()
        .map(|v| {
            let now = here(&v.sha256, &v.path);
            json!({ "version": v, "now": now })
        })
        .collect();
    json!({ "sha256": hash, "earlier": earlier, "later": later })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ResizeBody {
    paths: Vec<String>,
    /// A share of the size (1–99), or a box to fit in (either side alone is fine).
    percent: Option<u32>,
    width: Option<u32>,
    height: Option<u32>,
    #[serde(default = "default_quality")]
    quality: u8,
    /// Put the smaller photo in place of the original (which goes to the Trash), instead of
    /// beside it. Albums, tags, and comments then stay with it.
    #[serde(default)]
    replace: bool,
}

fn default_quality() -> u8 {
    88
}

/// Makes photos smaller, and remembers which photo each one came from.
async fn resize_images(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<ResizeBody>,
) -> Result<impl IntoResponse, ApiError> {
    use crate::image_edit::{self, Size};
    use sha2::Digest;
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_write(&state)?;
    const ANY: u32 = 1_000_000;
    let size = match (body.percent, body.width, body.height) {
        (Some(percent), _, _) => Size::Percent(percent),
        (None, Some(width), height) => Size::Fit { width, height: height.unwrap_or(ANY) },
        (None, None, Some(height)) => Size::Fit { width: ANY, height },
        (None, None, None) => return Err(ApiError::new(StatusCode::BAD_REQUEST, "Choose a size")),
    };
    if body.paths.is_empty() {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "Choose photos to resize"));
    }
    let worker = state.clone();
    let (done, problems) = tokio::task::spawn_blocking(move || {
        let state = worker;
        let mut done = Vec::new();
        let mut problems = Vec::new();
        for raw in body.paths {
            let rel = rel_of(&Some(raw.clone()));
            let outcome = (|| -> Result<serde_json::Value, ApiError> {
                let found = files::resolve(&state.root, &rel)?;
                if files::is_under_trash(&found.rel) {
                    return Err(ApiError::new(StatusCode::BAD_REQUEST, "Restore it from the Trash first"));
                }
                let meta = std::fs::metadata(&found.full).map_err(|_| ApiError::from(FileError::NotFound))?;
                let name = found.full.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                if !meta.is_file() || !image_edit::resizable(&name) {
                    return Err(ApiError::new(StatusCode::BAD_REQUEST, "Only JPEG, PNG, WebP, BMP, and TIFF photos can be resized"));
                }
                let original = std::fs::read(&found.full).map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not read the photo"))?;
                let resized = image_edit::resize(&original, &name, size, body.quality).map_err(|err| ApiError::new(StatusCode::BAD_REQUEST, err))?;
                let parent_sha = hex::encode(sha2::Sha256::digest(&original));
                let sha = hex::encode(sha2::Sha256::digest(&resized.bytes));
                let modified = meta.modified().ok();
                let millis = |time: Option<std::time::SystemTime>| time.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as i64);
                let dir = found.full.parent().ok_or_else(|| ApiError::from(FileError::NotFound))?.to_path_buf();
                // Written beside it first, so a full disk or a crash never leaves half a photo.
                let partial = dir.join(format!(".{name}.resize.part"));
                let write = || -> Result<(), ApiError> {
                    std::fs::write(&partial, &resized.bytes).map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not save the smaller photo"))?;
                    // The original's time, so it sorts with it (photos without a camera date).
                    if let (Some(time), Ok(file)) = (modified, std::fs::File::options().write(true).open(&partial)) {
                        let _ = file.set_modified(time);
                    }
                    Ok(())
                };
                write()?;
                let (dest, dest_rel, trashed) = if body.replace {
                    let trashed = match files::trash_entry(&state.root, &found.rel) {
                        Ok(path) => path,
                        Err(err) => {
                            let _ = std::fs::remove_file(&partial);
                            return Err(err.into());
                        }
                    };
                    (found.full.clone(), found.rel.clone(), Some(trashed))
                } else {
                    let dest = files::unique_path(dir.join(image_edit::copy_name(&name, resized.to)));
                    let dest_name = dest.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    let parent = parent_rel_path(&found.rel);
                    (dest, if parent.is_empty() { dest_name } else { format!("{parent}/{dest_name}") }, None)
                };
                if std::fs::rename(&partial, &dest).is_err() {
                    let _ = std::fs::remove_file(&partial);
                    return Err(ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not save the smaller photo"));
                }
                let written = std::fs::metadata(&dest).ok();
                {
                    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
                    if let Some(trashed) = &trashed {
                        let _ = db::store_hash(&conn, trashed, meta.len(), millis(modified), &parent_sha);
                    } else {
                        let _ = db::store_hash(&conn, &found.rel, meta.len(), millis(modified), &parent_sha);
                    }
                    if let Some(written) = &written {
                        let _ = db::store_hash(&conn, &dest_rel, written.len(), millis(written.modified().ok()), &sha);
                    }
                    let version = db::ImageVersion {
                        sha256: sha.clone(),
                        parent: parent_sha.clone(),
                        operation: size.describe(),
                        width: Some(resized.to.0.into()),
                        height: Some(resized.to.1.into()),
                        parent_width: Some(resized.from.0.into()),
                        parent_height: Some(resized.from.1.into()),
                        path: dest_rel.clone(),
                        parent_path: found.rel.clone(),
                        created_at: db::now_secs(),
                        created_by: user.username.clone(),
                    };
                    db::record_version(&conn, &version).map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?;
                }
                if let Some(trashed) = &trashed {
                    record(&state, &user, "trashed", &found.rel);
                    let _ = trashed;
                }
                record(&state, &user, "resize", &dest_rel);
                invalidate_sizes(&state, &parent_rel_path(&found.rel));
                Ok(json!({
                    "path": found.rel,
                    "saved": dest_rel,
                    "trashed": trashed,
                    "width": resized.to.0,
                    "height": resized.to.1,
                    "fromWidth": resized.from.0,
                    "fromHeight": resized.from.1,
                    "size": resized.bytes.len(),
                    "fromSize": meta.len(),
                    "sha256": sha,
                }))
            })();
            match outcome {
                Ok(item) => done.push(item),
                Err(err) => problems.push(json!({ "path": raw, "error": err.body.get("error").cloned().unwrap_or_default() })),
            }
        }
        (done, problems)
    })
    .await
    .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not resize the photos"))?;
    if !done.is_empty() {
        state.media.rescan_soon();
    }
    Ok(Json(json!({ "resized": done, "problems": problems })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ConvertVideoBody {
    path: String,
    /// "same" keeps the format.
    #[serde(default = "same_format")]
    format: String,
    #[serde(default = "normal_speed")]
    speed: f64,
    height: Option<u32>,
    fps: Option<u32>,
    #[serde(default = "default_true")]
    audio: bool,
}

fn same_format() -> String {
    "same".into()
}

fn normal_speed() -> f64 {
    1.0
}

/// Starts converting a video (another format, smaller, faster or slower) into a new file beside
/// it; `/api/videos/job` follows it.
async fn convert_video(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<ConvertVideoBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_write(&state)?;
    if !state.ffmpeg {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "Converting videos needs ffmpeg on the server"));
    }
    let plan = crate::video_edit::Plan { format: body.format.to_ascii_lowercase(), speed: body.speed, height: body.height, fps: body.fps, audio: body.audio };
    plan.check().map_err(|err| ApiError::new(StatusCode::BAD_REQUEST, err))?;
    let found = files::resolve(&state.root, &rel_of(&Some(body.path.clone())))?;
    let name = found.full.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if !found.full.is_file() || files::kind_of(&name) != "video" {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "Choose a video"));
    }
    if files::is_under_trash(&found.rel) {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "Restore it from the Trash first"));
    }
    let (stem, original_ext) = name.rsplit_once('.').unwrap_or((&name, ""));
    let ext = plan.extension(original_ext);
    let tag = plan.tag();
    let wanted = if tag.is_empty() { format!("{stem}.{ext}") } else { format!("{stem} ({tag}).{ext}") };
    let dir = found.full.parent().ok_or_else(|| ApiError::from(FileError::NotFound))?;
    let output_full = files::unique_path(dir.join(wanted));
    let output_name = output_full.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let parent = parent_rel_path(&found.rel);
    let output = if parent.is_empty() { output_name } else { format!("{parent}/{output_name}") };
    let operation = plan.describe(&ext);
    let worker = state.clone();
    let (source, made) = (found.rel.clone(), output.clone());
    let source_full = found.full.clone();
    let job = crate::video_edit::start(found.rel.clone(), found.full.clone(), output.clone(), output_full, plan, move |written| {
        // Which video this one came from, by SHA-256, as for resized photos.
        let hash = |path: &std::path::Path| -> Option<(String, u64, i64)> {
            use sha2::Digest;
            let meta = std::fs::metadata(path).ok()?;
            let mut file = std::fs::File::open(path).ok()?;
            let mut hasher = sha2::Sha256::new();
            std::io::copy(&mut file, &mut hasher).ok()?;
            let mtime = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis() as i64;
            Some((hex::encode(hasher.finalize()), meta.len(), mtime))
        };
        if let (Some((parent_sha, parent_size, parent_mtime)), Some((sha, size, mtime))) = (hash(&source_full), hash(written)) {
            let conn = worker.db.lock().unwrap_or_else(|err| err.into_inner());
            let _ = db::store_hash(&conn, &source, parent_size, parent_mtime, &parent_sha);
            let _ = db::store_hash(&conn, &made, size, mtime, &sha);
            let _ = db::record_version(&conn, &db::ImageVersion {
                sha256: sha,
                parent: parent_sha,
                operation,
                width: None,
                height: None,
                parent_width: None,
                parent_height: None,
                path: made.clone(),
                parent_path: source.clone(),
                created_at: db::now_secs(),
                created_by: user.username.clone(),
            });
        }
        record(&worker, &user, "convert-video", &format!("{source} → {made}"));
        invalidate_sizes(&worker, &parent_rel_path(&made));
        worker.media.rescan_soon();
    });
    Ok(Json(json!({ "job": job.status() })))
}

#[derive(Deserialize)]
struct JobQuery {
    id: String,
}

async fn video_job(State(state): State<std::sync::Arc<AppState>>, headers: HeaderMap, Query(query): Query<JobQuery>) -> Result<impl IntoResponse, ApiError> {
    require_user(&state, &headers)?;
    let job = crate::video_edit::job(&query.id).ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "That conversion is over"))?;
    Ok(Json(json!({ "job": job.status() })))
}

async fn cancel_video_job(State(state): State<std::sync::Arc<AppState>>, headers: HeaderMap, Query(query): Query<JobQuery>) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    require_user(&state, &headers)?;
    if let Some(job) = crate::video_edit::job(&query.id) {
        job.cancel();
    }
    Ok(Json(json!({ "ok": true })))
}

// ---- Backups of the NAS (restic) ----

/// The destination a backup request is for (the first one when it names none).
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct DestinationBody {
    id: Option<String>,
}

fn nas_backup_context(state: &AppState, id: Option<&str>) -> Result<crate::nas_backup::Context, ApiError> {
    let restic = crate::nas_backup::find_restic()
        .ok_or_else(|| ApiError::new(StatusCode::CONFLICT, "restic is not installed on this computer"))?;
    let config = {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        crate::nas_backup::load_one(&conn, id)
    };
    let Some(config) = config else {
        return Err(match id {
            Some(_) => ApiError::new(StatusCode::NOT_FOUND, "That backup destination is not there any more"),
            None => ApiError::new(StatusCode::CONFLICT, "Choose where backups go first"),
        });
    };
    let secrets = crate::nas_backup::load_secrets(&state.data_dir()).keys(&config.id);
    if config.destination.kind.is_empty() || secrets.password.is_empty() {
        return Err(ApiError::new(StatusCode::CONFLICT, "Choose where backups go first"));
    }
    Ok(crate::nas_backup::Context { restic, root: state.root.clone(), data: state.data_dir(), db_path: state.db_path.clone(), config, secrets })
}

async fn nas_backup_status(State(state): State<std::sync::Arc<AppState>>, headers: HeaderMap) -> Result<impl IntoResponse, ApiError> {
    let (user, _) = require_user(&state, &headers)?;
    require_admin(&user)?;
    let all: Vec<(crate::nas_backup::Config, crate::nas_backup::State)> = {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        crate::nas_backup::load_all(&conn).into_iter().map(|config| {
            let backup = crate::nas_backup::load_state(&conn, &config.id);
            (config, backup)
        }).collect()
    };
    let data = state.data_dir();
    let secrets = crate::nas_backup::load_secrets(&data);
    let restic = tokio::task::spawn_blocking(|| {
        let path = crate::nas_backup::find_restic();
        let version = path.as_deref().and_then(crate::nas_backup::version);
        (path, version)
    })
    .await
    .unwrap_or((None, None));
    let now = db::now_secs();
    let install = if cfg!(target_os = "macos") { "brew install restic" } else if cfg!(windows) { "winget install restic.restic" } else { "sudo apt install restic" };
    let destinations: Vec<serde_json::Value> = all
        .into_iter()
        .map(|(config, backup)| {
            let keys = secrets.keys(&config.id);
            json!({
                "id": config.id,
                "name": config.name,
                "where": crate::nas_backup::describe(&config.destination),
                "configured": !config.destination.kind.is_empty() && !keys.password.is_empty(),
                "passwordSet": !keys.password.is_empty(),
                "s3SecretSet": !keys.s3_secret.is_empty(),
                // What is free where a drive backup goes.
                "space": (config.destination.kind == "local" && !config.destination.path.is_empty())
                    .then(|| crate::nas_backup::free_space(std::path::Path::new(&config.destination.path)))
                    .flatten()
                    .map(|(total, available)| json!({ "total": total, "available": available })),
                "next": if config.enabled { crate::nas_backup::next_slot(&config, now) } else { None },
                "alert": crate::nas_backup::alert(&config, &backup, now),
                "state": backup,
                "config": config,
            })
        })
        .collect();
    Ok(Json(json!({
        "restic": {
            "found": restic.0.is_some(),
            "path": restic.0.map(|p| p.display().to_string()),
            "version": restic.1.map(|(a, b, c)| format!("{a}.{b}.{c}")),
            "newEnough": restic.1.is_some_and(crate::nas_backup::new_enough),
            "install": install,
        },
        "destinations": destinations,
        "maxDestinations": crate::nas_backup::MAX_DESTINATIONS,
        "progress": state.nas_backup.progress(),
        "sshKey": crate::nas_backup::ssh_public_key(),
        "library": state.root.display().to_string(),
        "dataDir": data.display().to_string(),
        "restoreFolder": crate::nas_backup::RESTORE_FOLDER,
        // Schedules follow this computer's clock; the page says so when the browser's differs.
        "serverOffset": chrono::Local::now().offset().local_minus_utc() / 60,
    })))
}

/// Asks for the admin's own password again before a setting that a stolen session must not
/// be able to change (where backups go, terminals).
fn confirm_account_password(state: &AppState, user: &User, password: &str, scope: &str) -> Result<(), ApiError> {
    let gate_key = format!("{scope}:{}", user.username);
    {
        let mut gate = state.attempts.lock().unwrap_or_else(|err| err.into_inner());
        if !login_allowed(&mut gate, &gate_key) {
            return Err(ApiError::new(StatusCode::TOO_MANY_REQUESTS, "Too many attempts. Wait a few minutes and try again."));
        }
    }
    if !auth::verify_password(password, &user.password_hash) {
        let mut gate = state.attempts.lock().unwrap_or_else(|err| err.into_inner());
        login_failed(&mut gate, &gate_key);
        return Err(ApiError::new(StatusCode::FORBIDDEN, "Your account password is not correct"));
    }
    login_succeeded(&mut state.attempts.lock().unwrap_or_else(|err| err.into_inner()), &gate_key);
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NasBackupConfigBody {
    /// The destination to change; none: a new one.
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    account_password: String,
    config: crate::nas_backup::Config,
    /// The password of a backup made before (otherwise one is made up).
    password: Option<String>,
    s3_secret: Option<String>,
}

/// What rclone calls `remote`'s backend ("drive", "onedrive"…).
async fn rclone_remote_type(state: &AppState, remote: &str) -> Result<String, ApiError> {
    let settings = remote_settings_of(state);
    let wanted = remote.to_string();
    tokio::task::spawn_blocking(move || {
        crate::remotes::program(&settings).ok_or_else(|| "rclone is not installed on the server".to_string())?;
        let remotes = crate::remotes::rclone().endpoint(&settings).and_then(|endpoint| crate::remotes::remotes(&endpoint))?;
        remotes.into_iter().find(|r| r.name == wanted).map(|r| r.kind).ok_or_else(|| format!("rclone has no remote called “{wanted}”"))
    })
    .await
    .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not ask rclone"))?
    .map_err(|err| ApiError::new(StatusCode::BAD_REQUEST, err))
}

async fn set_nas_backup_config(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<NasBackupConfigBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_admin(&user)?;
    let data = state.data_dir();
    let all = {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        crate::nas_backup::load_all(&conn)
    };
    let id = body.id.clone().filter(|id| !id.is_empty());
    let old = match &id {
        Some(id) => Some(all.iter().find(|config| &config.id == id).cloned().ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "That backup destination is not there any more"))?),
        None if all.len() >= crate::nas_backup::MAX_DESTINATIONS => {
            return Err(ApiError::new(StatusCode::BAD_REQUEST, format!("Up to {} destinations", crate::nas_backup::MAX_DESTINATIONS)));
        }
        None => None,
    };
    let id = id.unwrap_or_else(|| if all.is_empty() { crate::nas_backup::MAIN.to_string() } else { crate::nas_backup::new_id(&all) });
    let mut config = body.config;
    config.id = id.clone();
    config.destination = crate::nas_backup::validate(&config.destination, &state.root, &data).map_err(|err| ApiError::new(StatusCode::BAD_REQUEST, err))?;
    if config.destination.kind == "rclone" {
        config.destination.remote_type = rclone_remote_type(&state, &config.destination.remote).await?;
    }
    let repository = crate::nas_backup::repository(&config.destination);
    if all.iter().any(|other| other.id != id && crate::nas_backup::repository(&other.destination) == repository) {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "Another backup goes there already. Choose a different folder."));
    }
    config.name = config.name.trim().chars().take(60).collect();
    if config.name.is_empty() {
        config.name = crate::nas_backup::default_name(&config.destination);
    }
    if !matches!(config.frequency.as_str(), "daily" | "weekly" | "manual") {
        config.frequency = "daily".into();
    }
    config.minute = config.minute.min(24 * 60 - 1);
    config.weekday %= 7;
    config.keep_daily = config.keep_daily.min(1000);
    config.keep_weekly = config.keep_weekly.min(1000);
    config.keep_monthly = config.keep_monthly.min(1000);
    config.excludes = config.excludes.iter().map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).take(200).collect();
    let password = body.password.map(|p| p.trim().to_string()).filter(|p| !p.is_empty());
    let s3_secret = body.s3_secret.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    // Where backups go, and their keys, decide who can read the whole library.
    let sensitive = old.as_ref().is_none_or(|old| config.destination != old.destination || (config.enabled && !old.enabled)) || password.is_some() || s3_secret.is_some();
    if sensitive {
        confirm_account_password(&state, &user, &body.account_password, "backup-settings")?;
    }
    let mut secrets = crate::nas_backup::load_secrets(&data);
    let mut keys = secrets.keys(&id);
    let s3_changed = s3_secret.is_some();
    if let Some(secret) = s3_secret {
        keys.s3_secret = secret;
    }
    if config.destination.kind == "s3" && keys.s3_secret.is_empty() {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "Enter the secret access key"));
    }
    let mut new_password = None;
    if let Some(password) = &password {
        keys.password = password.clone();
    } else if keys.password.is_empty() {
        keys.password = crate::nas_backup::new_password();
        new_password = Some(keys.password.clone());
    }
    let schedule_changed = old.as_ref().is_none_or(|old| config.enabled != old.enabled || config.frequency != old.frequency || config.minute != old.minute || config.weekday != old.weekday);
    config.saved_at = match &old {
        Some(old) if !schedule_changed && old.saved_at != 0 => old.saved_at,
        _ => db::now_secs(),
    };
    secrets.set_keys(&id, keys);
    crate::nas_backup::save_secrets(&data, &secrets).map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?;
    {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        // Read again under the lock, so a destination added meanwhile is kept.
        let mut all = crate::nas_backup::load_all(&conn);
        match all.iter_mut().find(|other| other.id == id) {
            Some(slot) => *slot = config.clone(),
            None => all.push(config.clone()),
        }
        crate::nas_backup::save_all(&conn, &all).map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?;
    }
    record(&state, &user, "backup-settings", &format!("{}: {}", config.name, crate::nas_backup::describe(&config.destination)));
    // A new destination or password is tried at once, so a mistake shows now and not tonight.
    let mut connected = json!(null);
    if old.as_ref().is_none_or(|old| config.destination != old.destination) || password.is_some() || new_password.is_some() || s3_changed {
        let ctx = nas_backup_context(&state, Some(&id))?;
        let worker = state.nas_backup.clone();
        connected = match tokio::task::spawn_blocking(move || worker.test(&ctx)).await {
            Ok(Ok(created)) => json!({ "ok": true, "created": created }),
            Ok(Err(err)) => json!({ "ok": false, "error": err }),
            Err(_) => json!({ "ok": false, "error": "Could not try the destination" }),
        };
    }
    Ok(Json(json!({ "saved": true, "id": id, "connected": connected, "newPassword": new_password })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AccountPasswordBody {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    account_password: String,
}

/// Takes a destination off the list. The backup there stays, and its password is shown once more
/// on the page before (it is needed to restore from it later).
async fn remove_nas_backup_destination(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<AccountPasswordBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_admin(&user)?;
    let id = body.id.clone().filter(|id| !id.is_empty()).ok_or_else(|| ApiError::new(StatusCode::BAD_REQUEST, "Choose the destination"))?;
    confirm_account_password(&state, &user, &body.account_password, "backup-settings")?;
    if state.nas_backup.progress().is_some_and(|running| running.destination == id) {
        return Err(ApiError::new(StatusCode::CONFLICT, "Stop what is running there first"));
    }
    let removed = {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        let mut all = crate::nas_backup::load_all(&conn);
        let Some(at) = all.iter().position(|config| config.id == id) else {
            return Err(ApiError::new(StatusCode::NOT_FOUND, "That backup destination is not there any more"));
        };
        let removed = all.remove(at);
        crate::nas_backup::save_all(&conn, &all).map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?;
        crate::nas_backup::forget_state(&conn, &id);
        removed
    };
    let data = state.data_dir();
    let mut secrets = crate::nas_backup::load_secrets(&data);
    secrets.forget(&id);
    crate::nas_backup::save_secrets(&data, &secrets).map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?;
    record(&state, &user, "backup-destination-removed", &format!("{}: {}", removed.name, crate::nas_backup::describe(&removed.destination)));
    Ok(Json(json!({ "removed": true })))
}

async fn reveal_nas_backup_password(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<AccountPasswordBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_admin(&user)?;
    confirm_account_password(&state, &user, &body.account_password, "backup-settings")?;
    let config = {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        crate::nas_backup::load_one(&conn, body.id.as_deref())
    }
    .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "That backup destination is not there any more"))?;
    record(&state, &user, "backup-password-shown", &config.name);
    Ok(Json(json!({ "password": crate::nas_backup::load_secrets(&state.data_dir()).keys(&config.id).password })))
}

/// Starts a backup (or a check of the backup) in the background.
async fn start_nas_backup(state: std::sync::Arc<AppState>, headers: HeaderMap, body: DestinationBody, what: &'static str) -> Result<Json<serde_json::Value>, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_admin(&user)?;
    let ctx = nas_backup_context(&state, body.id.as_deref())?;
    if let Some(running) = state.nas_backup.progress() {
        return Err(ApiError::new(StatusCode::CONFLICT, format!("A {} is already running", running.action)));
    }
    let name = ctx.config.name.clone();
    let worker = state.nas_backup.clone();
    let db_path = state.db_path.clone();
    std::thread::spawn(move || {
        let Ok(conn) = db::open(&db_path) else { return };
        let _ = match what {
            "verify" => worker.verify(&ctx, &conn, "5%"),
            "tidy" => worker.tidy(&ctx, &conn),
            _ => worker.backup(&ctx, &conn).map(|_| ()),
        };
    });
    // Let the worker claim itself, so the page sees it running.
    for _ in 0..20 {
        if state.nas_backup.busy() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    record(&state, &user, &format!("backup-{what}"), &name);
    Ok(Json(json!({ "started": true, "progress": state.nas_backup.progress() })))
}

async fn run_nas_backup(State(state): State<std::sync::Arc<AppState>>, headers: HeaderMap, body: Option<Json<DestinationBody>>) -> Result<impl IntoResponse, ApiError> {
    start_nas_backup(state, headers, body.map(|b| b.0).unwrap_or_default(), "run").await
}

async fn verify_nas_backup(State(state): State<std::sync::Arc<AppState>>, headers: HeaderMap, body: Option<Json<DestinationBody>>) -> Result<impl IntoResponse, ApiError> {
    start_nas_backup(state, headers, body.map(|b| b.0).unwrap_or_default(), "verify").await
}

/// Frees room at a full destination (see `NasBackup::tidy`).
async fn tidy_nas_backup(State(state): State<std::sync::Arc<AppState>>, headers: HeaderMap, body: Option<Json<DestinationBody>>) -> Result<impl IntoResponse, ApiError> {
    start_nas_backup(state, headers, body.map(|b| b.0).unwrap_or_default(), "tidy").await
}

async fn stop_nas_backup(State(state): State<std::sync::Arc<AppState>>, headers: HeaderMap) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_admin(&user)?;
    state.nas_backup.stop();
    Ok(Json(json!({ "stopping": true })))
}

#[derive(Deserialize)]
struct SnapshotsQuery {
    fresh: Option<String>,
    id: Option<String>,
}

async fn nas_backup_snapshots(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<SnapshotsQuery>,
) -> Result<impl IntoResponse, ApiError> {
    let (user, _) = require_user(&state, &headers)?;
    require_admin(&user)?;
    let ctx = nas_backup_context(&state, query.id.as_deref())?;
    let worker = state.nas_backup.clone();
    let fresh = query.fresh.is_some();
    let snapshots = tokio::task::spawn_blocking(move || worker.snapshots(&ctx, fresh))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not list the snapshots"))?
        .map_err(|err| ApiError::new(StatusCode::BAD_GATEWAY, err))?;
    Ok(Json(json!({ "snapshots": snapshots })))
}

/// Where a snapshot's library was, from the list of snapshots.
fn snapshot_library(state: &AppState, ctx: &crate::nas_backup::Context, id: &str) -> Result<String, ApiError> {
    let list = state.nas_backup.snapshots(ctx, false).map_err(|err| ApiError::new(StatusCode::BAD_GATEWAY, err))?;
    list.iter()
        .find(|s| s.id == id || s.short_id == id)
        .and_then(|s| s.library.clone())
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "That snapshot is not in the backup any more"))
}

#[derive(Deserialize)]
struct BrowseBackupQuery {
    id: Option<String>,
    snapshot: String,
    #[serde(default)]
    path: String,
}

async fn browse_nas_backup(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<BrowseBackupQuery>,
) -> Result<impl IntoResponse, ApiError> {
    let (user, _) = require_user(&state, &headers)?;
    require_admin(&user)?;
    let ctx = nas_backup_context(&state, query.id.as_deref())?;
    let worker = state.clone();
    let entries = tokio::task::spawn_blocking(move || {
        let library = snapshot_library(&worker, &ctx, &query.snapshot)?;
        worker.nas_backup.browse(&ctx, &query.snapshot, &library, &query.path).map_err(|err| ApiError::new(StatusCode::BAD_GATEWAY, err))
    })
    .await
    .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not look inside the snapshot"))??;
    Ok(Json(json!({ "entries": entries })))
}

#[derive(Deserialize)]
struct RestoreBackupBody {
    #[serde(default)]
    id: Option<String>,
    snapshot: String,
    #[serde(default)]
    path: String,
}

/// Restores a folder of a snapshot into a new folder of the library; nothing is overwritten.
async fn restore_nas_backup(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<RestoreBackupBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_admin(&user)?;
    require_write(&state)?;
    let ctx = nas_backup_context(&state, body.id.as_deref())?;
    if let Some(running) = state.nas_backup.progress() {
        return Err(ApiError::new(StatusCode::CONFLICT, format!("A {} is already running", running.action)));
    }
    let lookup = state.clone();
    let lookup_ctx = ctx.clone();
    let id = body.snapshot.clone();
    let (library, time) = tokio::task::spawn_blocking(move || {
        let library = snapshot_library(&lookup, &lookup_ctx, &id)?;
        let time = lookup.nas_backup.snapshots(&lookup_ctx, false).ok().and_then(|list| list.into_iter().find(|s| s.id == id).map(|s| s.time)).unwrap_or_default();
        Ok::<_, ApiError>((library, time))
    })
    .await
    .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not restore"))??;
    // "Restored from backup/2026-10-24 03.00 Docs"
    let when: String = time.chars().take(16).collect::<String>().replace('T', " ").replace(':', ".");
    let name = body.path.trim_matches('/').rsplit('/').next().filter(|n| !n.is_empty()).unwrap_or("Library").to_string();
    let base = format!("{when} {name}").trim().to_string();
    let parent = state.root.join(crate::nas_backup::RESTORE_FOLDER);
    let mut folder = base.clone();
    let mut n = 2;
    while parent.join(&folder).exists() {
        folder = format!("{base} ({n})");
        n += 1;
    }
    std::fs::create_dir_all(&parent).map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not create the folder to restore into"))?;
    let target = parent.join(&folder);
    let shown = format!("{}/{folder}", crate::nas_backup::RESTORE_FOLDER);
    let worker = state.nas_backup.clone();
    let db_path = state.db_path.clone();
    let snapshot = body.snapshot.clone();
    let rel = body.path.clone();
    let shown_as = shown.clone();
    std::thread::spawn(move || {
        let Ok(conn) = db::open(&db_path) else { return };
        let _ = worker.restore(&ctx, &conn, &snapshot, &library, &rel, &target, &shown_as);
    });
    for _ in 0..20 {
        if state.nas_backup.busy() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    record(&state, &user, "backup-restore", &format!("{} {} → {shown}", body.snapshot.chars().take(8).collect::<String>(), body.path));
    Ok(Json(json!({ "started": true, "to": shown })))
}

async fn create_nas_backup_ssh_key(State(state): State<std::sync::Arc<AppState>>, headers: HeaderMap) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_admin(&user)?;
    let key = tokio::task::spawn_blocking(crate::nas_backup::create_ssh_key)
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not make an SSH key"))?
        .map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?;
    Ok(Json(json!({ "sshKey": key })))
}

/// The library's disk (size, used, free) and what the library, its Trash, and OwnNAS's own data
/// take. Starts measuring again when the last measurement is old.
async fn storage_status(State(state): State<std::sync::Arc<AppState>>, headers: HeaderMap) -> Result<impl IntoResponse, ApiError> {
    require_user(&state, &headers)?;
    let root = state.root.clone();
    let disk = tokio::task::spawn_blocking(move || crate::storage::disk(&root)).await.ok().flatten();
    if state.storage.stale() {
        state.storage.measure(state.root.clone(), state.db_path.clone());
    }
    Ok(Json(storage_json(&state, disk)))
}

fn storage_json(state: &AppState, disk: Option<crate::storage::Disk>) -> serde_json::Value {
    json!({
        "disk": disk,
        "library": state.storage.last(),
        "measuring": state.storage.running(),
        "measuredSoFar": state.storage.running().then(|| state.storage.seen()),
    })
}

/// The search index: how much it holds and what it is doing, and the indexing speed.
#[derive(Deserialize)]
struct HealthQuery {
    fresh: Option<String>,
}

/// The computer's disks, drives, temperatures, memory, and processor.
async fn health_report(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<HealthQuery>,
) -> Result<impl IntoResponse, ApiError> {
    require_user(&state, &headers)?;
    let fresh = flag(&query.fresh);
    let worker = state.clone();
    let report = tokio::task::spawn_blocking(move || {
        let data = worker.db_path.parent().map(std::path::Path::to_path_buf).unwrap_or_default();
        let (drives, note) = worker.health.drives(fresh);
        json!({
            "volumes": crate::health::volumes(&worker.root, &data),
            "drives": drives,
            "drivesNote": note,
            "sensors": crate::health::sensors(),
            "system": crate::health::system(),
            "database": db::connect(&worker.db_path).map(|conn| db::file_report(&conn, &worker.db_path)).unwrap_or_default(),
            "watching": watch_report(&worker),
            "checkedAt": db::now_secs(),
        })
    })
    .await
    .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not check the computer's health"))?;
    Ok(Json(report))
}

/// Whether OwnNAS hears of changes in the shared folder as they happen (Settings › Health): if
/// not, why, and on Linux the limit on watched folders against how many the library has.
fn watch_report(state: &AppState) -> serde_json::Value {
    let unwatched = state.changes.unwatched();
    let limits = crate::health::watch_limits();
    let folders = db::connect(&state.db_path).ok().map(|conn| crate::file_index::folder_count(&conn)).filter(|_| state.file_index.ready());
    let near_limit = match (&limits, folders) {
        (Some(limits), Some(folders)) => folders.saturating_mul(10) >= limits.max_user_watches.saturating_mul(9),
        _ => false,
    };
    let level = match &unwatched {
        Some(crate::changes::Unwatched::Failed(_)) => "low",
        _ if near_limit => "low",
        _ => "ok",
    };
    json!({
        "watching": state.changes.watching(),
        "turnedOff": unwatched == Some(crate::changes::Unwatched::TurnedOff),
        "error": match unwatched { Some(crate::changes::Unwatched::Failed(reason)) => Some(reason), _ => None },
        "scanning": !state.changes.watching() && state.file_index.ready(),
        "folders": folders,
        "limits": limits,
        "suggested": limits.as_ref().map(|limits| crate::health::suggested_watches(folders.unwrap_or(0)).max(limits.max_user_watches)),
        "level": level,
    })
}

/// What needs attention now: a disk OwnNAS uses nearly full, or a drive reporting trouble (as
/// last asked; this never asks the drives itself).
async fn health_alerts(State(state): State<std::sync::Arc<AppState>>, headers: HeaderMap) -> Result<impl IntoResponse, ApiError> {
    let (user, _) = require_user(&state, &headers)?;
    let is_admin = user.is_admin;
    let worker = state.clone();
    let alerts = tokio::task::spawn_blocking(move || {
        let data = worker.db_path.parent().map(std::path::Path::to_path_buf).unwrap_or_default();
        let mut alerts = Vec::new();
        for volume in crate::health::volumes(&worker.root, &data).into_iter().filter(|volume| !volume.holds.is_empty()) {
            if volume.level == "ok" {
                continue;
            }
            let what = if volume.holds.contains(&"library") { "the library" } else { "OwnNAS's data" };
            alerts.push(json!({ "level": volume.level, "kind": "disk", "mount": volume.mount, "free": volume.free, "total": volume.total, "what": what }));
        }
        for file in db::file_sizes(&worker.db_path).into_iter().skip(1).step_by(2).filter(|(_, wal)| *wal > db::WAL_WARN) {
            let name = file.0.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            alerts.push(json!({ "level": if file.1 > 8 * db::WAL_WARN { "full" } else { "low" }, "kind": "database", "name": name, "size": file.1, "indexingHeld": crate::db_watch::indexing_held(), "holders": db::log_holders(&worker.db_path) }));
        }
        let (drives, _) = worker.health.drives(false);
        for drive in drives.into_iter().filter(|drive| drive.healthy == Some(false) || !drive.warnings.is_empty()) {
            alerts.push(json!({ "level": if drive.healthy == Some(false) { "full" } else { "low" }, "kind": "drive", "name": drive.name, "model": drive.model, "status": drive.status, "warnings": drive.warnings }));
        }
        let backups: Vec<_> = {
            let conn = worker.db.lock().unwrap_or_else(|err| err.into_inner());
            crate::nas_backup::load_all(&conn).into_iter().map(|config| {
                let backup = crate::nas_backup::load_state(&conn, &config.id);
                (config, backup)
            }).collect()
        };
        // Only administrators can do something about backups, or the system's limits.
        if is_admin {
            alerts.extend(backups.iter().filter_map(|(config, backup)| crate::nas_backup::alert(config, backup, db::now_secs())));
            if let Some(crate::changes::Unwatched::Failed(reason)) = worker.changes.unwatched() {
                alerts.push(json!({ "level": "low", "kind": "watch", "error": reason, "linux": cfg!(target_os = "linux") }));
            }
        }
        alerts
    })
    .await
    .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not check the computer's health"))?;
    Ok(Json(json!({ "alerts": alerts })))
}

/// Empties the databases' write-ahead logs now, with the indexers waiting.
async fn database_checkpoint(State(state): State<std::sync::Arc<AppState>>, headers: HeaderMap) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_admin(&user)?;
    let path = state.db_path.clone();
    let emptied = tokio::task::spawn_blocking(move || db::checkpoint_now(&path))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not empty the logs"))?;
    if emptied.is_none() {
        let holders = db::log_holders(&state.db_path);
        let message = if holders.is_empty() {
            "The database is busy: try again in a moment".to_string()
        } else {
            format!("Could not empty the logs: {} has the database open. Close it and try again.", holders.join(" and "))
        };
        return Err(ApiError::new(StatusCode::CONFLICT, message));
    }
    Ok(Json(json!({ "ok": true })))
}

/// Gives the unused space inside the database files back to the disk.
async fn database_compact(State(state): State<std::sync::Arc<AppState>>, headers: HeaderMap) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_admin(&user)?;
    require_write(&state)?;
    let path = state.db_path.clone();
    tokio::task::spawn_blocking(move || {
        let conn = db::connect(&path).map_err(|_| "Could not open the database".to_string())?;
        // Rewriting a large index waits for the writing in progress to finish.
        let _ = conn.busy_timeout(std::time::Duration::from_secs(120));
        db::compact(&conn, &path)
    })
    .await
    .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not compact the database"))?
    .map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?;
    record(&state, &user, "compact-database", "");
    Ok(Json(json!({ "ok": true })))
}

/// A connection for work that may take a while, so it does not hold up the shared one.
pub(crate) fn own_connection(state: &AppState) -> Result<rusqlite::Connection, ApiError> {
    db::connect(&state.db_path).map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not open the database"))
}

/// The earlier versions of a file, newest first, with how much room all versions take.
async fn list_versions(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<PathQuery>,
) -> Result<impl IntoResponse, ApiError> {
    require_user(&state, &headers)?;
    let rel = rel_of(&query.path);
    // A deleted file's versions are still listed under where it was.
    let rel = files::resolve(&state.root, &rel).map(|found| found.rel).unwrap_or(rel);
    let conn = own_connection(&state)?;
    let versions = crate::versions::list(&conn, &rel).map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?;
    let (count, bytes) = crate::versions::totals(&conn);
    Ok(Json(json!({
        "versions": versions,
        "total": { "count": count, "bytes": bytes },
        "limits": { "perFile": crate::versions::KEEP_PER_FILE, "days": crate::versions::KEEP_DAYS, "maxFile": crate::versions::MAX_FILE, "maxTotal": crate::versions::MAX_TOTAL },
    })))
}

#[derive(Deserialize)]
struct VersionQuery {
    id: i64,
    download: Option<String>,
}

/// One earlier version's contents, to look at or download.
async fn version_file(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<VersionQuery>,
) -> Result<Response, ApiError> {
    let (_, access) = require_access(&state, &headers)?;
    let version = crate::versions::get(&own_connection(&state)?, query.id).ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "That version is gone"))?;
    check_access(&state, &access, &version.path, Need::Read)?;
    let name = version.path.rsplit('/').next().unwrap_or("file").to_string();
    let download = flag(&query.download);
    let name = if download {
        // "report (version of 2026-10-19 12.30).docx"
        let stamp = chrono_stamp(version.saved_at);
        match name.rsplit_once('.') {
            Some((stem, ext)) if !stem.is_empty() => format!("{stem} (version of {stamp}).{ext}"),
            _ => format!("{name} (version of {stamp})"),
        }
    } else {
        name
    };
    send_file(&headers, &crate::versions::file(&state.versions, version.id), &name, download).await
}

#[derive(Deserialize)]
struct VersionCompareQuery {
    /// The older version.
    id: i64,
    /// The newer one: another version's id, or "current" for the file as it is now.
    with: String,
}

/// What changed between a version and a later one (or the file now), line by line.
async fn compare_versions(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<VersionCompareQuery>,
) -> Result<impl IntoResponse, ApiError> {
    let (_, access) = require_access(&state, &headers)?;
    let conn = own_connection(&state)?;
    let gone = || ApiError::new(StatusCode::NOT_FOUND, "That version is gone");
    let older = crate::versions::get(&conn, query.id).ok_or_else(gone)?;
    check_access(&state, &access, &older.path, Need::Read)?;
    let name = older.path.rsplit('/').next().unwrap_or("file").to_string();
    let newer = if query.with == "current" {
        let found = files::resolve(&state.root, &older.path).map_err(|_| ApiError::new(StatusCode::NOT_FOUND, "The file is not there any more"))?;
        if !found.full.is_file() {
            return Err(ApiError::new(StatusCode::NOT_FOUND, "The file is not there any more"));
        }
        found.full
    } else {
        let id: i64 = query.with.parse().map_err(|_| ApiError::new(StatusCode::BAD_REQUEST, "Choose what to compare with"))?;
        let version = crate::versions::get(&conn, id).ok_or_else(gone)?;
        check_access(&state, &access, &version.path, Need::Read)?;
        crate::versions::file(&state.versions, version.id)
    };
    let old_path = crate::versions::file(&state.versions, older.id);
    let scratch = state.data_dir().join("compare-tmp");
    let diff = tokio::task::spawn_blocking(move || -> Result<crate::text_diff::Diff, String> {
        let old = crate::text_diff::text_of(&old_path, &name, &scratch)?;
        let new = crate::text_diff::text_of(&newer, &name, &scratch)?;
        Ok(crate::text_diff::diff(&old, &new))
    })
    .await
    .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not compare the versions"))?
    .map_err(|err| ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, err))?;
    Ok(Json(diff))
}

/// "2026-10-19 12.30 UTC" for a time in seconds.
fn chrono_stamp(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let (hour, minute) = (secs.rem_euclid(86_400) / 3600, secs.rem_euclid(3600) / 60);
    // Days since 1970 to a date (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02} {hour:02}.{minute:02} UTC")
}

#[derive(Deserialize)]
struct VersionBody {
    id: i64,
}

/// Puts an earlier version back (what it replaces becomes a version too).
async fn restore_version(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<VersionBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, access) = require_access(&state, &headers)?;
    require_write(&state)?;
    let conn = own_connection(&state)?;
    let version = crate::versions::get(&conn, body.id).ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "That version is gone"))?;
    check_access(&state, &access, &version.path, Need::Write)?;
    let (store, root, by) = (state.versions.clone(), state.root.clone(), user.username.clone());
    let version = tokio::task::spawn_blocking(move || crate::versions::restore(&conn, &store, &root, body.id, &by))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not restore the version"))?
        .map_err(|err| ApiError::new(StatusCode::BAD_REQUEST, err))?;
    invalidate_sizes(&state, &parent_rel_path(&version.path));
    state.file_index.changed();
    record(&state, &user, "restore-version", &version.path);
    Ok(Json(json!({ "ok": true, "path": version.path })))
}

async fn delete_version(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<VersionBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, access) = require_access(&state, &headers)?;
    require_write(&state)?;
    let conn = own_connection(&state)?;
    let version = crate::versions::get(&conn, body.id).ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "That version is gone"))?;
    check_access(&state, &access, &version.path, Need::Write)?;
    crate::versions::delete(&conn, &state.versions, body.id).map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?;
    record(&state, &user, "delete-version", &version.path);
    Ok(Json(json!({ "ok": true })))
}

/// The outside programs OwnNAS can use, checked now. One installed after OwnNAS started is only
/// used after a restart.
async fn helper_programs(State(state): State<std::sync::Arc<AppState>>, headers: HeaderMap) -> Result<impl IntoResponse, ApiError> {
    require_user(&state, &headers)?;
    let tools = tokio::task::spawn_blocking(crate::helper_tools::check)
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not check the helper programs"))?;
    let in_use = |name: &str| match name {
        "tesseract" => state.ocr,
        "ffmpeg" => state.ffmpeg,
        "pdftotext" => crate::content_index::pdftotext_available(),
        "sips" | "heif-convert" => crate::thumbs::converter_available(),
        _ => true,
    };
    let tools: Vec<serde_json::Value> = tools
        .into_iter()
        .map(|tool| {
            let restart = tool.found && !in_use(tool.name);
            let mut value = serde_json::to_value(&tool).unwrap_or_default();
            value["restart"] = json!(restart);
            value
        })
        .collect();
    Ok(Json(json!({ "tools": tools })))
}

async fn index_status(State(state): State<std::sync::Arc<AppState>>, headers: HeaderMap) -> Result<impl IntoResponse, ApiError> {
    require_user(&state, &headers)?;
    Ok(Json(json!({ "speed": state.media.speed(), "files": state.file_index.status(), "text": state.text_index.status(), "media": state.media.status() })))
}

#[derive(Deserialize)]
struct ReindexBody {
    /// A folder, or none for the whole library.
    #[serde(default)]
    path: Option<String>,
}

/// Reads a folder (and everything in it) again for the search index, changed or not. The whole
/// library also has its photos and videos looked through again.
async fn reindex(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<ReindexBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    let rel = rel_of(&body.path);
    let rel = if rel.is_empty() {
        rel
    } else {
        let resolved = files::resolve(&state.root, &rel).map_err(ApiError::from)?;
        if !resolved.full.is_dir() {
            return Err(ApiError::new(StatusCode::BAD_REQUEST, "Choose a folder to reindex"));
        }
        resolved.rel
    };
    if crate::file_index::inside_package(&rel) {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "Photo libraries are searched directly, not indexed"));
    }
    state.file_index.reindex(&rel);
    state.text_index.reread(&state.db_path, &rel);
    if rel.is_empty() {
        state.media.rescan();
    }
    record(&state, &user, "reindex", if rel.is_empty() { "/" } else { &rel });
    Ok(Json(json!({ "speed": state.media.speed(), "files": state.file_index.status(), "text": state.text_index.status(), "media": state.media.status() })))
}

/// Measures the library again now.
async fn measure_storage(State(state): State<std::sync::Arc<AppState>>, headers: HeaderMap) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    require_user(&state, &headers)?;
    state.storage.measure(state.root.clone(), state.db_path.clone());
    let root = state.root.clone();
    let disk = tokio::task::spawn_blocking(move || crate::storage::disk(&root)).await.ok().flatten();
    Ok(Json(storage_json(&state, disk)))
}

fn record(state: &AppState, user: &User, action: &str, detail: &str) {
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    let _ = db::log_event(&conn, Some(user.id), &user.username, action, detail);
}

pub(crate) fn rewrite_meta(state: &AppState, from: &str, to: &str) {
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    let _ = db::rewrite_path_meta(&conn, from, to);
    // A history folder keeps its history wherever it goes.
    state.history.reload(&conn);
    drop(conn);
    state.media.descriptions.invalidate();
    // An account's folders may have moved with it.
    forget_sessions(state);
}

/// Refuses deleting `rel` (or moving it to the Trash) while it, something in it, or the folder
/// it is in is protected from deletion.
fn check_deletable(state: &AppState, rel: &str) -> Result<(), ApiError> {
    let rel = files::resolve(&state.root, rel).map(|found| found.rel).unwrap_or_else(|_| rel.trim_matches('/').to_string());
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    match db::deletion_blocker(&conn, &rel).map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))? {
        None => Ok(()),
        Some(blocker) if blocker == rel => Err(ApiError::new(StatusCode::LOCKED, format!("“{}” is protected from deletion", name_in(&rel)))),
        Some(blocker) if blocker.len() > rel.len() => Err(ApiError::new(
            StatusCode::LOCKED,
            format!("“{}” holds “{}”, which is protected from deletion", name_in(&rel), name_in(&blocker)),
        )),
        Some(blocker) => Err(ApiError::new(
            StatusCode::LOCKED,
            format!("Everything in “{}” is protected from deletion", name_in(&blocker)),
        )),
    }
}

fn name_in(rel: &str) -> &str {
    rel.rsplit('/').next().unwrap_or(rel)
}

fn delete_meta(state: &AppState, path: &str) {
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    let _ = db::delete_path_meta(&conn, path);
    drop(conn);
    state.media.descriptions.invalidate();
    // An account's folders may be gone with it.
    forget_sessions(state);
}

pub(crate) fn invalidate_sizes(state: &AppState, path: &str) {
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    let _ = db::invalidate_folder_sizes(&conn, path);
}

fn parent_rel_path(path: &str) -> String {
    match path.rfind('/') {
        Some(idx) => path[..idx].to_string(),
        None => String::new(),
    }
}

fn copy_meta(state: &AppState, from: &str, to: &str) {
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    let _ = db::copy_path_meta(&conn, from, to);
}

#[derive(Deserialize)]
struct SearchQuery {
    path: Option<String>,
    q: Option<String>,
    /// Sizes in bytes a file must be within (both ends included): set, folders are left out.
    min_size: Option<u64>,
    max_size: Option<u64>,
    /// Only files of these formats, by extension: `pdf`, or `jpg,png`. Set, folders are left out.
    ext: Option<String>,
}

#[derive(Deserialize)]
struct PathBody {
    path: String,
}

#[derive(Deserialize)]
struct PathsBody {
    paths: Vec<String>,
}

#[derive(Deserialize)]
struct CompressBody {
    paths: Vec<String>,
    format: String,
}

#[derive(Deserialize)]
struct MoveBody {
    path: String,
    dest: String,
}

#[derive(Deserialize)]
struct TagBody {
    path: String,
    tag: String,
}

#[derive(Deserialize)]
struct TagQuery {
    path: Option<String>,
    tag: Option<String>,
}

#[derive(Deserialize)]
struct CommentBody {
    path: String,
    body: String,
}

#[derive(Deserialize)]
struct CommentQuery {
    id: Option<i64>,
}

struct DeleteOnDrop<T> {
    inner: T,
    path: PathBuf,
}

impl<T> Drop for DeleteOnDrop<T> {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

impl<T: AsyncRead + Unpin> AsyncRead for DeleteOnDrop<T> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_read(cx, buf)
    }
}

async fn list_bookmarks(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, ApiError> {
    let (user, access) = require_access(&state, &headers)?;
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    let mut paths = db::list_bookmarks(&conn, user.id)
        .map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?;
    paths.retain(|path| access.holds(path));
    Ok(Json(json!({ "paths": paths })))
}

async fn add_bookmark(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<PathBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    let root = state.root.clone();
    let requested = body.path;
    let rel = tokio::task::spawn_blocking(move || -> Result<String, FileError> {
        let resolved = files::resolve(&root, &requested)?;
        if !resolved.full.is_dir() {
            return Err(FileError::NotADirectory);
        }
        Ok(resolved.rel)
    })
    .await
    .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not save the bookmark"))?
    .map_err(ApiError::from)?;
    {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        db::add_bookmark(&conn, user.id, &rel)
            .map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?;
    }
    record(&state, &user, "bookmark", &rel);
    Ok(Json(json!({ "ok": true })))
}

async fn remove_bookmark(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<PathQuery>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    let rel = rel_of(&query.path);
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    db::remove_bookmark(&conn, user.id, &rel)
        .map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?;
    Ok(Json(json!({ "ok": true })))
}

/// Deadlines in the records the account can reach that have passed or come within each kind's
/// notice (`records.rs`), soonest first.
async fn list_due(State(state): State<std::sync::Arc<AppState>>, headers: HeaderMap) -> Result<impl IntoResponse, ApiError> {
    let (_, access) = require_access(&state, &headers)?;
    let (files, more) = {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        crate::records::markdown_files(&conn, "").map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?
    };
    let root = state.root.clone();
    let due = tokio::task::spawn_blocking(move || {
        let library = crate::records::gather(&root, files, more, &|rel: &str| access.holds(rel));
        let today = chrono::Local::now().date_naive();
        let due: Vec<serde_json::Value> = library.due(today, None).iter().take(500).map(|due| due.to_json()).collect();
        json!({ "today": today.to_string(), "due": due })
    })
    .await
    .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not read the records"))?;
    Ok(Json(due))
}

/// The records that link to a folder or file, and what its own record links to, among the
/// records the account can reach (`records.rs`).
async fn list_related(State(state): State<std::sync::Arc<AppState>>, headers: HeaderMap, Query(query): Query<PathQuery>) -> Result<impl IntoResponse, ApiError> {
    let (_, access) = require_access(&state, &headers)?;
    let target = files::resolve(&state.root, &rel_of(&query.path))?.rel;
    check_access(&state, &access, &target, Need::Read)?;
    let (files, more) = {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        crate::records::markdown_files(&conn, "").map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?
    };
    let root = state.root.clone();
    let related = tokio::task::spawn_blocking(move || {
        let library = crate::records::gather(&root, files, more, &|rel: &str| access.holds(rel));
        let outgoing: Vec<serde_json::Value> = library.record_at(&target).map(|record| library.links_from(&root, record).iter().map(|link| link.outgoing_json(&library)).collect()).unwrap_or_default();
        let incoming: Vec<serde_json::Value> = library.links_to(&root, &target).iter().take(200).map(|link| link.incoming_json()).collect();
        json!({ "path": target, "linksTo": outgoing, "linkedFrom": incoming })
    })
    .await
    .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not read the records"))?;
    Ok(Json(related))
}

async fn list_recent(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, ApiError> {
    let (user, access) = require_access(&state, &headers)?;
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    let mut items = db::list_recent(&conn, user.id)
        .map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?;
    items.retain(|item| access.holds(&item.path));
    Ok(Json(json!({ "items": items })))
}

async fn touch_recent(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<PathBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    let root = state.root.clone();
    let requested = body.path;
    let (rel, name) = tokio::task::spawn_blocking(move || -> Result<(String, String), FileError> {
        let resolved = files::resolve(&root, &requested)?;
        if resolved.full.is_dir() {
            return Err(FileError::IsADirectory);
        }
        let name = resolved
            .full
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "file".to_string());
        Ok((resolved.rel, name))
    })
    .await
    .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not update recent files"))?
    .map_err(ApiError::from)?;
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    db::touch_recent(&conn, user.id, &rel, &name)
        .map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?;
    Ok(Json(json!({ "ok": true })))
}

async fn search(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<SearchQuery>,
) -> Result<impl IntoResponse, ApiError> {
    let (_, access) = require_access(&state, &headers)?;
    let size = SizeRange::new(query.min_size, query.max_size);
    let formats = match query.ext.as_deref().map(str::trim).filter(|ext| !ext.is_empty()) {
        Some(ext) => Formats::read(ext).map_err(|err| ApiError::new(StatusCode::BAD_REQUEST, err))?,
        None => Formats::default(),
    };
    let mut hits = search_hits(&state, rel_of(&query.path), query.q.unwrap_or_default(), Narrow { size, formats }).await?;
    if access.limited() {
        // The file index and the words in files cover the whole library, and a search that
        // walks the folders follows links.
        let root = state.root.clone();
        hits = tokio::task::spawn_blocking(move || {
            hits.retain(|hit| access.holds(&hit.path) && access.check(&root, &hit.path, Need::Read).is_ok());
            hits
        })
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not search"))?;
    }
    let mut payload = json!({ "hits": hits });
    decorate_folder_appearance(&state, &mut payload["hits"])?;
    ask_routes::decorate_descriptions(&state, &mut payload["hits"])?;
    decorate_protection(&state, &mut payload["hits"])?;
    Ok(Json(payload))
}

/// What a search finds under the folder `rel`: names, words inside files, and tags. `size:`
/// terms in `raw` (`size:>100MB`, `size:10MB..1GB`) narrow it to files within a size range, and
/// `ext:` terms (`ext:pdf`, `ext:jpg,png`) to file formats, as does `narrow`. Narrowed, folders
/// are left out; with a size range, the largest files come first.
pub(crate) async fn search_hits(state: &std::sync::Arc<AppState>, rel: String, raw: String, narrow: Narrow) -> Result<Vec<files::SearchHit>, ApiError> {
    let root = state.root.clone();
    let terms = crate::search_terms::parse(&raw).map_err(|err| ApiError::new(StatusCode::BAD_REQUEST, err))?;
    let narrow = terms.narrow.and(narrow);
    let size = narrow.size;
    if size.is_empty() {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "No file can be that size: the smallest size is above the largest."));
    }
    let trimmed = terms.words.as_str();
    let (tag_only, exact_tag, needle) = if let Some(rest) = trimmed
        .strip_prefix("tag:")
        .or_else(|| trimmed.strip_prefix("TAG:"))
        .or_else(|| trimmed.strip_prefix("Tag:"))
    {
        (true, true, rest.trim().to_string())
    } else {
        (false, false, trimmed.to_string())
    };
    if needle.is_empty() && (tag_only || !narrow.is_set()) {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "Enter a search"));
    }

    let mut hits = if tag_only {
        Vec::new()
    } else {
        let root = root.clone();
        let rel = rel.clone();
        let needle = needle.clone();
        let narrow = narrow.clone();
        let ocr = state.ocr;
        let cache_dir = state.text_cache.clone();
        let indexed = state.file_index.ready() && !crate::file_index::inside_package(&rel);
        let db_path = state.db_path.clone();
        tokio::task::spawn_blocking(move || {
            let options = files::SearchOptions { ocr, cache_dir };
            if !indexed {
                // Until the whole library is indexed (and inside photo-library packages), walk it.
                if needle.is_empty() {
                    return Err(FileError::Rejected("Searching by size or format alone needs the file index, which is not ready yet: add a name to look for, or try again once the library has been indexed"));
                }
                let mut hits = files::search(&root, &rel, &needle, &options)?;
                hits.retain(|hit| !narrow.is_set() || (!hit.dir && narrow.holds(&hit.name, hit.size)));
                return Ok(hits);
            }
            let start = files::resolve(&root, &rel)?;
            if !start.full.is_dir() {
                return Err(FileError::NotADirectory);
            }
            let lower = needle.trim().to_lowercase();
            let listed = db::open(&db_path).map_err(|_| FileError::Rejected("Could not open the search index")).and_then(|conn| {
                let names = crate::file_index::search_names(&conn, &start.rel, &lower, &narrow, 100)
                    .map_err(|_| FileError::Rejected("Could not read the search index"))?;
                // Only words read ahead of time: files the reader has not reached yet are not opened
                // here, since reading them (OCR above all) would keep every search waiting.
                let words = if lower.is_empty() { Vec::new() } else { crate::text_index::search(&conn, &start.rel, &lower, &narrow.formats, 100).unwrap_or_default() };
                Ok((names, words))
            });
            let (names, words) = listed?;
            files::search_listed(
                &root,
                &needle,
                &narrow,
                names.into_iter().map(|hit| (hit.path, hit.dir)).collect(),
                words.into_iter().map(|hit| (hit.path, hit.snippet)).collect(),
            )
        })
            .await
            .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Search failed"))?
            .map_err(ApiError::from)?
    };

    let tag_matches = if needle.is_empty() {
        Vec::new()
    } else {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        db::search_tags(&conn, &needle, &rel, exact_tag, &narrow.formats)
            .map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?
    };

    if !tag_matches.is_empty() {
        let root = state.root.clone();
        let existing: std::collections::HashSet<String> =
            hits.iter().map(|hit| hit.path.clone()).collect();
        let narrow = narrow.clone();
        let extras = tokio::task::spawn_blocking(move || {
            let mut out = Vec::new();
            for (path, tag) in tag_matches {
                if existing.contains(&path) {
                    continue;
                }
                let Ok(resolved) = files::resolve(&root, &path) else {
                    continue;
                };
                let name = resolved
                    .full
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_else(|| path.clone());
                let dir = resolved.full.is_dir();
                let Ok(meta) = resolved.full.metadata() else { continue };
                if narrow.is_set() && (dir || !narrow.holds(&name, meta.len())) {
                    continue;
                }
                out.push(files::SearchHit {
                    kind: if dir {
                        "folder".to_string()
                    } else {
                        files::kind_of(&name).to_string()
                    },
                    name,
                    path,
                    dir,
                    size: if dir { 0 } else { meta.len() },
                    modified: meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0),
                    matched_tag: Some(tag),
                    matched_content: None,
                    description: None,
                    matched_description: false,
                });
                if out.len() >= 100 {
                    break;
                }
            }
            out
        })
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Search failed"))?;

        // Mark name hits that also have the tag.
        {
            let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
            for hit in &mut hits {
                if hit.matched_tag.is_some() {
                    continue;
                }
                if let Ok(tags) = db::list_tags(&conn, &hit.path) {
                    if let Some(tag) = tags.into_iter().find(|tag| {
                        if exact_tag {
                            tag.eq_ignore_ascii_case(&needle)
                        } else {
                            tag.to_lowercase().contains(&needle.to_lowercase())
                        }
                    }) {
                        hit.matched_tag = Some(tag);
                    }
                }
            }
        }
        hits.extend(extras);
    }

    if size.is_set() {
        hits.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.path.cmp(&b.path)));
    } else if !narrow.is_set() && !needle.is_empty() && !tag_only {
        ask_routes::add_described_folders(state, &rel, &needle, &mut hits).await?;
    }
    Ok(hits)
}

async fn folder_usage(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<PathQuery>,
) -> Result<impl IntoResponse, ApiError> {
    require_user(&state, &headers)?;
    let root = state.root.clone();
    let rel = rel_of(&query.path);
    let slow = flag(&query.slow);
    if flag(&query.full) {
        // Asked for: every file, counted now, so changes the index has not seen yet count too.
        let cancel = files::CancelFlag::new();
        let _guard = CancelOnDrop(cancel.clone());
        let usage = tokio::task::spawn_blocking({
            let (root, rel) = (root.clone(), rel.clone());
            move || files::usage_capped(&root, &rel, slow, files::USAGE_FULL_LIMIT, &cancel)
        })
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not measure the folder"))?
        .map_err(ApiError::from)?;
        // Bring the index (and so the folder cards) up to date with what was found.
        state.file_index.reindex(&rel);
        return Ok(Json(serde_json::to_value(&usage).unwrap_or_default()));
    }
    let (usage, counts) = tokio::task::spawn_blocking({
        let state = state.clone();
        let rel = rel.clone();
        move || {
            let usage = folder_size(&state, &rel, slow)?;
            // Files and folders at every level, as Finder's Get Info counts them.
            let counts = if state.file_index.ready() { own_connection(&state).ok().and_then(|conn| crate::file_index::folder_counts(&conn, &rel).ok().flatten()) } else { None };
            Ok::<_, ApiError>((usage, counts))
        }
    })
    .await
    .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not measure the folder"))??;
    let mut answer = serde_json::to_value(&usage).map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not measure the folder"))?;
    if let Some((files, folders)) = counts {
        answer["allFiles"] = json!(files);
        answer["allFolders"] = json!(folders);
    }
    Ok(Json(answer))
}

/// A folder's size, everything inside counted. From the file index when it covers the folder
/// (every level, no limit, and up to date within seconds of changes made through OwnNAS);
/// otherwise measured on disk, up to `files::USAGE_QUICK_LIMIT` files, and cached.
fn folder_size(state: &AppState, rel: &str, slow: bool) -> Result<files::Usage, ApiError> {
    if state.file_index.ready() {
        if let Ok(conn) = own_connection(state) {
            if let Ok(Some((mut bytes, mut count, packages))) = crate::file_index::folder_total(&conn, rel) {
                drop(conn);
                // Photo-library packages are indexed by name only: measure what is inside them.
                let mut truncated = false;
                for package in packages {
                    if let Ok(inner) = measured_size(state, &package, slow) {
                        bytes += inner.bytes;
                        count += inner.files;
                        truncated |= inner.truncated;
                    }
                }
                return Ok(files::Usage { bytes, files: count, truncated, cached: true, fingerprint: String::new(), max_mtime: 0 });
            }
        }
    }
    measured_size(state, rel, slow)
}

/// A folder measured on disk, kept while the folder's own entries are unchanged.
fn measured_size(state: &AppState, rel: &str, slow: bool) -> Result<files::Usage, ApiError> {
    let stamp = files::folder_stamp(&state.root, rel).map_err(ApiError::from)?;
    {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        if let Ok(Some(row)) = db::get_folder_size(&conn, rel) {
            if row.fingerprint == stamp {
                return Ok(files::Usage {
                    bytes: row.bytes,
                    files: row.files,
                    truncated: row.truncated,
                    cached: true,
                    fingerprint: row.fingerprint,
                    max_mtime: row.max_mtime,
                });
            }
        }
    }
    let cancel = files::CancelFlag::new();
    let usage = files::usage_paced(&state.root, rel, slow, &cancel).map_err(ApiError::from)?;
    {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        let _ = db::invalidate_folder_size_ancestors(&conn, rel);
        let _ = db::upsert_folder_size(&conn, rel, usage.bytes, usage.files, usage.truncated, usage.max_mtime, &usage.fingerprint);
    }
    Ok(usage)
}

async fn file_hash(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<PathQuery>,
) -> Result<impl IntoResponse, ApiError> {
    require_user(&state, &headers)?;
    let root = state.root.clone();
    let rel = rel_of(&query.path);
    let sha256 = tokio::task::spawn_blocking(move || files::sha256_file(&root, &rel))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not hash the file"))?
        .map_err(ApiError::from)?;
    Ok(Json(json!({ "sha256": sha256 })))
}

async fn activity(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, ApiError> {
    let (user, access) = require_access(&state, &headers)?;
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    let mut events = db::list_events(&conn)
        .map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?;
    if access.limited() {
        // Its own, and others' about one thing in its folders: a move or rename names a second
        // place, which may be outside them.
        events.retain(|event| {
            let path = event.detail.split(" #").next().unwrap_or_default();
            event.username == user.username || (!path.is_empty() && !path.contains(" → ") && !path.contains(" as ") && access.holds(path))
        });
    }
    Ok(Json(json!({ "events": events })))
}

async fn undo_move_item(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<MoveBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_write(&state)?;
    let root = state.root.clone();
    let from = body.path.clone();
    let to = tokio::task::spawn_blocking(move || files::move_exact(&root, &body.path, &body.dest))
        .await.map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not undo the move"))?
        .map_err(ApiError::from)?;
    rewrite_meta(&state, &from, &to);
    relink_notes(&state, &Access::of(&user), &user.username, &from, &to).await;
    record(&state, &user, "undo", &from);
    Ok(Json(json!({"path": to})))
}

async fn move_item(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<MoveBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_write(&state)?;
    if files::resolve(&state.root, &body.dest).is_ok_and(|dest| files::is_under_trash(&dest.rel) || dest.rel == "Trash" || dest.rel.starts_with("Trash/")) {
        check_deletable(&state, &body.path)?;
    }
    let root = state.root.clone();
    let from = body.path.clone();
    let label = format!("{} → {}", body.path, body.dest);
    let path = tokio::task::spawn_blocking(move || files::move_entry(&root, &body.path, &body.dest))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not move the item"))?
        .map_err(ApiError::from)?;
    rewrite_meta(&state, &from, &path);
    relink_notes(&state, &Access::of(&user), &user.username, &from, &path).await;
    record(&state, &user, "move", &label);
    Ok(Json(json!({ "path": path })))
}

async fn copy_item(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<MoveBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_write(&state)?;
    let root = state.root.clone();
    let from = body.path.clone();
    let label = format!("{} → {}", body.path, body.dest);
    let path = tokio::task::spawn_blocking(move || files::copy_entry(&root, &body.path, &body.dest))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not copy the item"))?
        .map_err(ApiError::from)?;
    copy_meta(&state, &from, &path);
    invalidate_sizes(&state, &parent_rel_path(&path));
    record(&state, &user, "copy", &label);
    Ok(Json(json!({ "path": path })))
}

async fn duplicate_item(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<PathBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_write(&state)?;
    let root = state.root.clone();
    let from = body.path.clone();
    let label = body.path.clone();
    let path = tokio::task::spawn_blocking(move || files::duplicate(&root, &body.path))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not duplicate the item"))?
        .map_err(ApiError::from)?;
    copy_meta(&state, &from, &path);
    invalidate_sizes(&state, &parent_rel_path(&path));
    record(&state, &user, "duplicate", &label);
    Ok(Json(json!({ "path": path })))
}

/// Marks entries protected from deletion ("self", "contents", or "inside" a protected folder).
fn decorate_protection(state: &AppState, entries: &mut serde_json::Value) -> Result<(), ApiError> {
    let Some(entries) = entries.as_array_mut() else { return Ok(()); };
    let paths: Vec<String> = entries.iter().filter_map(|entry| entry["path"].as_str().map(String::from)).collect();
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    let protection = db::protection_for_paths(&conn, &paths).map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?;
    for entry in entries {
        if let Some(how) = entry["path"].as_str().and_then(|path| protection.get(path)) {
            entry["protected"] = json!(how);
        }
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProtectBody {
    paths: Vec<String>,
    protect: bool,
    /// For folders: everything in them too.
    #[serde(default)]
    contents: bool,
}

async fn set_protection(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<ProtectBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_write(&state)?;
    if body.paths.is_empty() || body.paths.len() > 1000 {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "Choose between 1 and 1,000 items"));
    }
    let mut paths = Vec::new();
    for path in &body.paths {
        let found = files::resolve(&state.root, path)?;
        if found.rel.is_empty() || files::is_under_trash(&found.rel) || found.rel == "Trash" || found.rel.starts_with("Trash/") {
            return Err(ApiError::new(StatusCode::BAD_REQUEST, "Choose items outside the Trash"));
        }
        let contents = body.contents && found.full.is_dir();
        paths.push((found.rel, contents));
    }
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    for contents in [false, true] {
        let group: Vec<String> = paths.iter().filter(|(_, c)| *c == contents).map(|(path, _)| path.clone()).collect();
        if !group.is_empty() {
            db::set_protection(&conn, &group, body.protect.then_some(contents), &user.username).map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?;
        }
    }
    drop(conn);
    let names: Vec<&str> = paths.iter().map(|(path, _)| path.as_str()).collect();
    record(&state, &user, if body.protect { "protect" } else { "unprotect" }, &names.join(", "));
    Ok(Json(json!({ "ok": true })))
}

fn decorate_folder_appearance(state: &AppState, entries: &mut serde_json::Value) -> Result<(), ApiError> {
    let Some(entries) = entries.as_array_mut() else { return Ok(()); };
    let paths: Vec<String> = entries.iter().filter(|entry| entry["dir"] == true).filter_map(|entry| entry["path"].as_str().map(String::from)).collect();
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    let appearances = db::folder_appearance_for_paths(&conn, &paths).map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?;
    for entry in entries {
        if let Some(appearance) = entry["path"].as_str().and_then(|path| appearances.get(path)) {
            entry["folderAppearance"] = json!(appearance);
        }
    }
    Ok(())
}

async fn get_folder_appearance(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<PathQuery>,
) -> Result<impl IntoResponse, ApiError> {
    require_user(&state, &headers)?;
    let folder = files::resolve(&state.root, &rel_of(&query.path))?;
    if !folder.full.is_dir() { return Err(FileError::NotADirectory.into()); }
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    let appearance = db::folder_appearance_for_paths(&conn, &[folder.rel.clone()])
        .map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?;
    Ok(Json(json!(appearance.get(&folder.rel))))
}

#[derive(Deserialize)]
struct FolderAppearanceBody { paths: Vec<String>, color: String, icon: String }

async fn set_folder_appearance(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<FolderAppearanceBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_write(&state)?;
    if body.paths.is_empty() || body.paths.len() > 200 { return Err(ApiError::new(StatusCode::BAD_REQUEST, "Choose between 1 and 200 folders")); }
    let mut paths = Vec::new();
    for path in &body.paths {
        let folder = files::resolve(&state.root, &path)?;
        if folder.rel.is_empty() || folder.rel == files::TRASH_DIR || folder.rel.starts_with(&format!("{}/", files::TRASH_DIR)) || folder.rel == "Trash" || folder.rel.starts_with("Trash/") || folder.rel == ".ownnas-archive" || folder.rel == "Archive" {
            return Err(ApiError::new(StatusCode::BAD_REQUEST, "Choose an ordinary folder outside Trash"));
        }
        if !folder.full.is_dir() { return Err(FileError::NotADirectory.into()); }
        paths.push(folder.rel);
    }
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    db::set_folder_appearance(&conn, &paths, &body.color, &body.icon)
        .map_err(|err| ApiError::new(StatusCode::BAD_REQUEST, err))?;
    drop(conn);
    record(&state, &user, "folder-appearance", &paths.join(", "));
    Ok(Json(json!({ "ok": true })))
}

/// Everything known about one photo or video (see `photo_details`).
async fn photo_details(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<PathQuery>,
) -> Result<impl IntoResponse, ApiError> {
    require_user(&state, &headers)?;
    let rel = rel_of(&query.path);
    let resolved = files::resolve(&state.root, &rel).map_err(ApiError::from)?;
    if !resolved.full.is_file() {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "That photo is not there any more"));
    }
    let payload = tokio::task::spawn_blocking(move || {
        crate::photo_details::details(&state.db, &resolved.rel, &resolved.full)
    })
    .await
    .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not read the photo"))?;
    Ok(Json(payload))
}

async fn get_annotations(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<PathQuery>,
) -> Result<impl IntoResponse, ApiError> {
    require_user(&state, &headers)?;
    let path = rel_of(&query.path);
    if path.is_empty() {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "Choose a file or folder"));
    }
    let (size, modified) = files::entry_stats(&state.root, &path).map_err(ApiError::from)?;
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    let notes = db::list_annotations(&conn, &path, size as i64, modified)
        .map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?;
    let mut notes = serde_json::to_value(notes).unwrap_or_default();
    // The albums this file is in, for the preview.
    notes["albums"] = json!(crate::albums::albums_for_path(&conn, &path)?
        .into_iter()
        .map(|(id, name)| json!({ "id": id, "name": name }))
        .collect::<Vec<_>>());
    notes["lowQuality"] = json!(crate::albums::is_low_quality(&conn, &path)?);
    notes["versions"] = versions_of(&conn, &state, &path);
    Ok(Json(notes))
}

async fn ack_annotations(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<PathBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_write(&state)?;
    let path = body.path.trim().trim_start_matches('/').to_string();
    if path.is_empty() {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "Choose a file or folder"));
    }
    let (size, modified) = files::entry_stats(&state.root, &path).map_err(ApiError::from)?;
    let notes = {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        db::touch_fingerprint(&conn, &path, size as i64, modified)
            .map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?;
        db::list_annotations(&conn, &path, size as i64, modified)
            .map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?
    };
    record(&state, &user, "ack-notes", &path);
    Ok(Json(notes))
}

async fn add_tag(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<TagBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_write(&state)?;
    let path = body.path.trim().trim_start_matches('/').to_string();
    if path.is_empty() {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "Choose a file or folder"));
    }
    let (size, modified) = files::entry_stats(&state.root, &path).map_err(ApiError::from)?;
    let tag = {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        let tag = db::add_tag(&conn, &path, &body.tag)
            .map_err(|err| ApiError::new(StatusCode::BAD_REQUEST, err))?;
        let _ = db::touch_fingerprint(&conn, &path, size as i64, modified);
        tag
    };
    record(&state, &user, "tag", &format!("{path} #{tag}"));
    Ok(Json(json!({ "tag": tag })))
}

async fn bulk_tags(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<BulkTagsBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_write(&state)?;
    let tag = body.tag.trim();
    if tag.is_empty() {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "Enter a tag"));
    }
    if body.paths.is_empty() {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "Select at least one item"));
    }
    let remove = matches!(body.action.as_deref(), Some("remove"));
    let mut applied = 0usize;
    {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        for raw in &body.paths {
            let path = raw.trim().trim_start_matches('/').to_string();
            if path.is_empty() {
                continue;
            }
            if remove {
                db::remove_tag(&conn, &path, tag)
                    .map_err(|err| ApiError::new(StatusCode::BAD_REQUEST, err))?;
            } else {
                let _ = db::add_tag(&conn, &path, tag)
                    .map_err(|err| ApiError::new(StatusCode::BAD_REQUEST, err))?;
                if let Ok((size, modified)) = files::entry_stats(&state.root, &path) {
                    let _ = db::touch_fingerprint(&conn, &path, size as i64, modified);
                }
            }
            applied += 1;
        }
    }
    let action = if remove { "untag-bulk" } else { "tag-bulk" };
    record(
        &state,
        &user,
        action,
        &format!("{applied} items #{tag}"),
    );
    Ok(Json(json!({ "ok": true, "count": applied })))
}

async fn remove_tag(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<TagQuery>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_write(&state)?;
    let path = rel_of(&query.path);
    let tag = query.tag.unwrap_or_default();
    if path.is_empty() || tag.trim().is_empty() {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "Choose a path and tag"));
    }
    {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        db::remove_tag(&conn, &path, &tag)
            .map_err(|err| ApiError::new(StatusCode::BAD_REQUEST, err))?;
    }
    record(&state, &user, "untag", &format!("{path} #{tag}"));
    Ok(Json(json!({ "ok": true })))
}

async fn add_comment(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<CommentBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_write(&state)?;
    let path = body.path.trim().trim_start_matches('/').to_string();
    if path.is_empty() {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "Choose a file or folder"));
    }
    let (size, modified) = files::entry_stats(&state.root, &path).map_err(ApiError::from)?;
    let comment = {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        let comment = db::add_comment(&conn, &path, user.id, &user.username, &body.body)
            .map_err(|err| ApiError::new(StatusCode::BAD_REQUEST, err))?;
        let _ = db::touch_fingerprint(&conn, &path, size as i64, modified);
        comment
    };
    record(&state, &user, "comment", &path);
    Ok(Json(comment))
}

async fn remove_comment(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<CommentQuery>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, access) = require_access(&state, &headers)?;
    require_write(&state)?;
    let id = query.id.ok_or_else(|| ApiError::new(StatusCode::BAD_REQUEST, "Choose a comment"))?;
    if access.limited() {
        let path = db::comment_path(&state.db.lock().unwrap_or_else(|err| err.into_inner()), id)
            .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "Comment not found"))?;
        check_access(&state, &access, &path, Need::Write)?;
    }
    {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        db::remove_comment(&conn, id)
            .map_err(|err| ApiError::new(StatusCode::BAD_REQUEST, err))?;
    }
    record(&state, &user, "uncomment", &id.to_string());
    Ok(Json(json!({ "ok": true })))
}

async fn zip_folder(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<PathQuery>,
) -> Result<Response, ApiError> {
    let (user, _) = require_user(&state, &headers)?;
    let root = state.root.clone();
    let rel = rel_of(&query.path);
    let tmp = std::env::temp_dir().join(format!(
        "ownnas-zip-{}-{}.zip",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let output = tmp.clone();
    let packed = rel.clone();
    let cancel = files::CancelFlag::new();
    let _guard = CancelOnDrop(cancel.clone());
    let name = tokio::task::spawn_blocking(move || files::write_zip(&root, &packed, &output, &cancel))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not build the zip"))?;
    let name = match name {
        Ok(name) => name,
        Err(err) => {
            let _ = std::fs::remove_file(&tmp);
            return Err(err.into());
        }
    };
    record(&state, &user, "zip", &rel);
    send_temp_zip(tmp, &name).await
}

async fn download_selection(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<PathsBody>,
) -> Result<Response, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    if body.paths.is_empty() {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "Choose at least one item"));
    }
    let root = state.root.clone();
    let paths = body.paths;
    let label = if paths.len() == 1 {
        paths[0].clone()
    } else {
        format!("{} items", paths.len())
    };
    let tmp = std::env::temp_dir().join(format!(
        "ownnas-dl-{}-{}.zip",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let output = tmp.clone();
    let cancel = files::CancelFlag::new();
    let _guard = CancelOnDrop(cancel.clone());
    let name = tokio::task::spawn_blocking(move || files::write_zip_selection(&root, &paths, &output, &cancel))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not build the download"))?;
    let name = match name {
        Ok(name) => name,
        Err(err) => {
            let _ = std::fs::remove_file(&tmp);
            return Err(err.into());
        }
    };
    record(&state, &user, "download", &label);
    send_temp_zip(tmp, &name).await
}

async fn compress_entries(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<CompressBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_write(&state)?;
    if body.paths.is_empty() {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "Choose at least one item"));
    }
    let root = state.root.clone();
    let paths = body.paths.clone();
    let format = body.format.clone();
    let cancel = files::CancelFlag::new();
    let _guard = CancelOnDrop(cancel.clone());
    let created = tokio::task::spawn_blocking(move || {
        files::compress_selection(&root, &paths, &format, &cancel)
    })
    .await
    .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not create the archive"))?
    .map_err(ApiError::from)?;
    invalidate_sizes(&state, &parent_rel_path(&created));
    record(
        &state,
        &user,
        "compress",
        &format!("{} → {created}", body.format),
    );
    Ok(Json(json!({ "ok": true, "path": created })))
}

#[derive(Deserialize)]
struct ExtractBody {
    path: String,
    /// Straight into the folder the archive is in, with no folder around what it holds.
    #[serde(default)]
    here: bool,
}

/// Unpacks an archive into the folder it is in.
async fn extract_archive(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<ExtractBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_write(&state)?;
    let root = state.root.clone();
    let requested = body.path;
    let here = body.here;
    let cancel = files::CancelFlag::new();
    let _guard = CancelOnDrop(cancel.clone());
    let created = tokio::task::spawn_blocking(move || -> Result<Vec<String>, FileError> {
        let resolved = files::resolve(&root, &requested)?;
        if resolved.full.is_dir() {
            return Err(FileError::IsADirectory);
        }
        if files::is_under_trash(&resolved.rel) {
            return Err(FileError::Rejected("Restore the archive from the Trash to unpack it"));
        }
        let made = if here {
            crate::archives::extract_here(&resolved.full, &cancel)?
        } else {
            vec![crate::archives::extract(&resolved.full, &cancel)?]
        };
        let parent = parent_rel_path(&resolved.rel);
        Ok(made
            .iter()
            .map(|item| {
                let name = item.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                if parent.is_empty() { name } else { format!("{parent}/{name}") }
            })
            .collect())
    })
    .await
    .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not unpack the archive"))?
    .map_err(ApiError::from)?;
    let first = created.first().cloned().unwrap_or_default();
    invalidate_sizes(&state, &parent_rel_path(&first));
    let detail = if created.len() == 1 { first.clone() } else { format!("{} items into {}", created.len(), parent_rel_path(&first)) };
    record(&state, &user, "extract", &detail);
    Ok(Json(json!({ "ok": true, "path": first, "paths": created })))
}

async fn send_temp_zip(tmp: PathBuf, name: &str) -> Result<Response, ApiError> {
    let file = tokio::fs::File::open(&tmp).await.map_err(|_| {
        let _ = std::fs::remove_file(&tmp);
        ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not open the zip")
    })?;
    let len = file.metadata().await.map(|meta| meta.len()).unwrap_or(0);
    let body = Body::from_stream(ReaderStream::new(DeleteOnDrop { inner: file, path: tmp }));
    Response::builder()
        .header(header::CONTENT_TYPE, "application/zip")
        .header(header::CONTENT_LENGTH, len)
        .header(header::CONTENT_DISPOSITION, files::content_disposition(name, true))
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .body(body)
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "Could not send the zip"))
}

/// The keys that let AI agents use `/mcp`. Only an administrator can see or make them.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AgentKeyBody {
    name: String,
    #[serde(default = "read_level")]
    level: String,
    /// What it may do, each on its own; when given, `level` is not used.
    #[serde(default)]
    scopes: Option<crate::agent_keys::Scopes>,
    folders: Vec<String>,
    expires_at: Option<i64>,
    #[serde(default)]
    approve: bool,
}

fn read_level() -> String {
    "read".to_string()
}

#[derive(Deserialize)]
struct AgentKeyId {
    id: i64,
}

#[derive(Deserialize)]
struct AgentKeyLogQuery {
    id: Option<i64>,
    limit: Option<i64>,
}

async fn list_agent_keys(State(state): State<std::sync::Arc<AppState>>, headers: HeaderMap) -> Result<impl IntoResponse, ApiError> {
    let (user, _) = require_user(&state, &headers)?;
    require_admin(&user)?;
    crate::mcp_offers::expire(&state);
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    let keys = crate::agent_keys::list(&conn).map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?;
    let pending = crate::agent_keys::changes(&conn, None, Some("pending"), 1000).map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?;
    let mut waiting: std::collections::HashMap<i64, usize> = std::collections::HashMap::new();
    for change in &pending {
        *waiting.entry(change.key_id).or_default() += 1;
    }
    let excluded = crate::agent_keys::excluded_for_every_key(&conn).map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?;
    Ok(Json(json!({ "keys": keys, "pending": waiting, "excludedForEveryKey": excluded })))
}

#[derive(Deserialize)]
struct AgentKeyAccessBody {
    paths: Vec<String>,
}

/// How each key that still works reaches some folders and files, for the file explorer.
async fn agent_key_access(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<AgentKeyAccessBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_admin(&user)?;
    if body.paths.len() > 1000 {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "Choose fewer items"));
    }
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    let items = crate::agent_keys::access(&conn, &state.root, &body.paths).map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?;
    Ok(Json(json!({ "items": items })))
}

/// Which folders and files are shared with or excluded from keys, for marks in the file explorer.
async fn agent_key_marks(State(state): State<std::sync::Arc<AppState>>, headers: HeaderMap) -> Result<impl IntoResponse, ApiError> {
    let (user, _) = require_user(&state, &headers)?;
    require_admin(&user)?;
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    let marks = crate::agent_keys::marks(&conn, chrono::Utc::now().timestamp()).map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?;
    Ok(Json(marks))
}

#[derive(Deserialize)]
struct AgentKeyRuleBody {
    paths: Vec<String>,
    /// The keys it is for; left out (or null) for every key.
    keys: Option<Vec<i64>>,
    /// "allow", "exclude", "clear" (both, on exactly these items) or "unexclude" (only exclusions).
    rule: String,
}

/// Allows or excludes folders and files for every key or chosen ones, from the file explorer.
async fn set_agent_key_rule(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<AgentKeyRuleBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_admin(&user)?;
    use crate::agent_keys::{Keys, Rule};
    let rule = match body.rule.as_str() {
        "allow" => Rule::Allow,
        "exclude" => Rule::Exclude,
        "clear" => Rule::Clear,
        "unexclude" => Rule::Unexclude,
        _ => return Err(ApiError::new(StatusCode::BAD_REQUEST, "Choose allow, exclude, clear or unexclude")),
    };
    if body.paths.len() > 1000 {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "Choose fewer items"));
    }
    let keys = match &body.keys {
        Some(ids) => Keys::Chosen(ids.clone()),
        None => Keys::Every,
    };
    let notes = {
        let mut conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        crate::agent_keys::set_rule(&mut conn, &state.root, &body.paths, &keys, rule).map_err(|err| ApiError::new(StatusCode::BAD_REQUEST, err))?
    };
    let whom = match &body.keys {
        Some(ids) => ids.iter().map(i64::to_string).collect::<Vec<_>>().join(", "),
        None => "every key".to_string(),
    };
    // The journal's tools come with reaching its folder, which a rule can change.
    crate::mcp::tools_changed(None);
    record(&state, &user, "agent-key-rule", &format!("{} for {whom}: {}", body.rule, body.paths.join(", ")));
    Ok(Json(json!({ "ok": true, "notes": notes })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AgentKeySettingsBody {
    id: i64,
    /// Leave out (or null) for every tool the key's level allows.
    tools: Option<Vec<String>>,
    calls_per_minute: Option<u32>,
    daily_changes: Option<i64>,
    /// The largest file it may upload, in MB; leave out (or null) for no limit.
    #[serde(default)]
    upload_mb: Option<u32>,
    #[serde(default)]
    read_only: Vec<String>,
    /// Of `read_only`, the folders the key may offer files to, for a person to accept.
    #[serde(default)]
    offers: Vec<String>,
    /// The only file extensions the key may use ("md", ".txt"…); empty or left out for all.
    #[serde(default)]
    extensions: Vec<String>,
}

#[derive(Deserialize)]
struct AgentKeyFoldersBody {
    id: i64,
    folders: Vec<String>,
}

/// Gives an existing key other folders (or single files), keeping its secret, so the agent
/// using it does not need setting up again.
async fn set_agent_key_folders(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<AgentKeyFoldersBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_admin(&user)?;
    let changed = {
        let mut conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        crate::agent_keys::set_folders(&mut conn, &state.root, body.id, &body.folders).map_err(|err| ApiError::new(StatusCode::BAD_REQUEST, err))?
    };
    if !changed {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "That key is no longer there"));
    }
    let shown: Vec<&str> = body.folders.iter().map(|folder| if folder.trim().trim_matches('/').is_empty() { "/" } else { folder.trim() }).collect();
    crate::mcp::tools_changed(Some(body.id));
    record(&state, &user, "agent-key-folders", &format!("{}: {}", body.id, shown.join(", ")));
    Ok(Json(json!({ "ok": true })))
}

/// A key's tools, limits, and folders it may only read.
async fn set_agent_key_settings(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<AgentKeySettingsBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_admin(&user)?;
    let known = crate::mcp::catalog();
    if let Some(tools) = &body.tools {
        let names: Vec<&str> = ["read", "journalRead", "journal", "organise", "write"].iter().flat_map(|level| known[level].as_array().into_iter().flatten()).filter_map(|tool| tool["name"].as_str()).collect();
        if let Some(stray) = tools.iter().find(|tool| !names.contains(&tool.as_str())) {
            return Err(ApiError::new(StatusCode::BAD_REQUEST, format!("There is no tool called {stray}")));
        }
    }
    let extensions = crate::agent_keys::clean_extensions(&body.extensions).map_err(|err| ApiError::new(StatusCode::BAD_REQUEST, err))?;
    let settings = crate::agent_keys::KeySettings { tools: body.tools, calls_per_minute: body.calls_per_minute, daily_changes: body.daily_changes, read_only: body.read_only, offers: body.offers, extensions, upload_mb: body.upload_mb };
    let changed = {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        crate::agent_keys::set_settings(&conn, body.id, &settings).map_err(|err| ApiError::new(StatusCode::BAD_REQUEST, err))?
    };
    if !changed {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "That key is no longer there"));
    }
    crate::mcp::tools_changed(Some(body.id));
    record(&state, &user, "agent-key-settings", &body.id.to_string());
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct AgentKeyScopesBody {
    id: i64,
    #[serde(flatten)]
    scopes: crate::agent_keys::Scopes,
}

/// Gives or takes away what a key may do (its files, the journal, organising, writing),
/// keeping its secret so the agent using it goes on working. Keys are made and managed by
/// administrators, so only they may change one; it applies from the agent's next request.
async fn set_agent_key_scopes(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<AgentKeyScopesBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_admin(&user)?;
    let scopes = body.scopes;
    {
        let mut conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        let before = crate::agent_keys::set_scopes(&mut conn, &state.root, body.id, scopes)
            .map_err(|err| ApiError::new(StatusCode::BAD_REQUEST, err))?
            .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "That key is no longer there"))?;
        // A key given only some tools gets those of what it was just given.
        let catalog = crate::mcp::catalog();
        let given = [
            (scopes.files && !before.files, "read"),
            (scopes.journal && !before.journal, "journalRead"),
            (scopes.journal && !before.journal, "journal"),
            ((scopes.organise || scopes.write) && !before.organise, "organise"),
            (scopes.write && !before.write, "write"),
        ];
        let names: Vec<String> = given
            .into_iter()
            .filter(|(new, _)| *new)
            .flat_map(|(_, group)| catalog[group].as_array().cloned().unwrap_or_default())
            .filter_map(|tool| tool["name"].as_str().map(str::to_string))
            .collect();
        if !names.is_empty() {
            crate::agent_keys::add_tools(&conn, body.id, &names).map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?;
        }
    }
    let named: Vec<&str> = [(scopes.files, "files"), (scopes.journal, "journal"), (scopes.organise || scopes.write, "organise"), (scopes.write, "write")]
        .into_iter()
        .filter_map(|(given, name)| given.then_some(name))
        .collect();
    crate::mcp::tools_changed(Some(body.id));
    record(&state, &user, "agent-key-scopes", &format!("{}: {}", body.id, named.join(", ")));
    Ok(Json(json!({ "ok": true })))
}

/// Refused this many times in the last hour, a key is shown as worth a look.
const AGENT_REFUSALS_ALERT: i64 = 20;

#[derive(Deserialize)]
struct AgentUsageQuery {
    id: i64,
    days: Option<i64>,
}

/// What a key did over the last days (30 unless asked).
async fn agent_key_usage(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<AgentUsageQuery>,
) -> Result<impl IntoResponse, ApiError> {
    let (user, _) = require_user(&state, &headers)?;
    require_admin(&user)?;
    let since = chrono::Utc::now().timestamp() - query.days.unwrap_or(30).clamp(1, 365) * 86_400;
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    let usage = crate::agent_keys::usage(&conn, query.id, since).map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?;
    Ok(Json(usage))
}

#[derive(Deserialize)]
struct AgentAttentionQuery {
    /// Only the changes waiting, without looking through the log for refused keys (the web app
    /// asks every few seconds).
    #[serde(default)]
    changes: bool,
}

/// What needs an administrator: changes waiting for approval (how many, and the newest of them),
/// and keys refused again and again in the last hour (looking for a way out of their folders, or
/// lost).
async fn agent_key_attention(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<AgentAttentionQuery>,
) -> Result<impl IntoResponse, ApiError> {
    let (user, _) = require_user(&state, &headers)?;
    require_admin(&user)?;
    let failed = |err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err);
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    let (pending, waiting) = crate::agent_keys::waiting(&conn, 20).map_err(failed)?;
    let probing = if query.changes {
        Vec::new()
    } else {
        crate::agent_keys::refused_since(&conn, chrono::Utc::now().timestamp() - 3600, AGENT_REFUSALS_ALERT).map_err(failed)?
    };
    let probing: Vec<serde_json::Value> = probing.into_iter().map(|(id, name, refused)| json!({ "id": id, "name": name, "refused": refused })).collect();
    Ok(Json(json!({ "pending": pending, "waiting": waiting, "probing": probing })))
}

/// Every tool by the level that brings it, to choose a key's tools.
async fn agent_key_tools(State(state): State<std::sync::Arc<AppState>>, headers: HeaderMap) -> Result<impl IntoResponse, ApiError> {
    let (user, _) = require_user(&state, &headers)?;
    require_admin(&user)?;
    Ok(Json(json!({ "tools": crate::mcp::catalog(), "defaults": { "callsPerMinute": crate::agent_keys::CALLS_PER_MINUTE, "dailyChanges": crate::agent_keys::DAILY_CHANGES } })))
}

#[derive(Deserialize)]
struct AgentApprovalBody {
    id: i64,
    approve: bool,
}

/// Whether an organising key's changes wait for approval from now on.
async fn set_agent_key_approval(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<AgentApprovalBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_admin(&user)?;
    let changed = {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        crate::agent_keys::set_approve(&conn, body.id, body.approve).map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?
    };
    if !changed {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "Only keys that can organise have changes to approve"));
    }
    record(&state, &user, "agent-key-approval", &format!("{} {}", body.id, if body.approve { "on" } else { "off" }));
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct AgentChangesQuery {
    id: Option<i64>,
    status: Option<String>,
    limit: Option<i64>,
}

async fn agent_key_changes(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<AgentChangesQuery>,
) -> Result<impl IntoResponse, ApiError> {
    let (user, _) = require_user(&state, &headers)?;
    require_admin(&user)?;
    crate::mcp_offers::expire(&state);
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    let changes = crate::agent_keys::changes(&conn, query.id, query.status.as_deref().filter(|status| !status.is_empty()), query.limit.unwrap_or(200))
        .map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?;
    Ok(Json(json!({ "changes": changes })))
}

#[derive(Deserialize)]
struct AgentDecisionBody {
    id: i64,
    approve: bool,
}

#[derive(Deserialize)]
struct AgentOfferQuery {
    id: i64,
    #[serde(default)]
    download: bool,
}

/// The file an agent offered, to look at before accepting or declining it.
async fn agent_offer_file(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<AgentOfferQuery>,
) -> Result<Response, ApiError> {
    let (user, _) = require_user(&state, &headers)?;
    require_admin(&user)?;
    let change = {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        crate::agent_keys::change(&conn, query.id).map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?
    };
    let found = change.as_ref().and_then(|change| crate::mcp_offers::file_of(&state, change).map(|path| (path, change.arguments["name"].as_str().unwrap_or("file").to_string())));
    let Some((path, name)) = found else {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "That offer is no longer waiting"));
    };
    send_file(&headers, &path, &name, query.download).await
}

/// Carries out a change an agent asked for, or declines it.
async fn decide_agent_change(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<AgentDecisionBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_admin(&user)?;
    let change = crate::mcp_organise::decide(&state, body.id, body.approve, &user.username).await.map_err(|err| ApiError::new(StatusCode::BAD_REQUEST, err))?;
    Ok(Json(json!({ "change": change })))
}

async fn undo_agent_change(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<AgentKeyId>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_admin(&user)?;
    require_write(&state)?;
    let change = crate::mcp_organise::undo(&state, body.id, &user.username).await.map_err(|err| ApiError::new(StatusCode::CONFLICT, err))?;
    Ok(Json(json!({ "change": change })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UndoSinceBody {
    key_id: i64,
    since: i64,
}

/// Undoes everything a key changed since a time, newest first. Ones that cannot be undone any
/// more are skipped and named.
async fn undo_agent_changes_since(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<UndoSinceBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_admin(&user)?;
    require_write(&state)?;
    let made = {
        let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
        crate::agent_keys::changes(&conn, Some(body.key_id), Some("done"), 1000).map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?
    };
    let (mut undone, mut skipped) = (0, Vec::new());
    for change in made.into_iter().filter(|change| change.at >= body.since && change.can_undo) {
        match crate::mcp_organise::undo(&state, change.id, &user.username).await {
            Ok(_) => undone += 1,
            Err(why) => skipped.push(json!({ "id": change.id, "change": change.summary, "why": why })),
        }
    }
    Ok(Json(json!({ "undone": undone, "skipped": skipped })))
}

/// Makes a key. The answer is the only time its secret is shown.
async fn create_agent_key(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<AgentKeyBody>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_admin(&user)?;
    let mut conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    let now = chrono::Utc::now().timestamp();
    let made = match body.scopes {
        Some(scopes) => crate::agent_keys::create_scoped(&mut conn, &state.root, user.id, &body.name, scopes, body.approve, &body.folders, body.expires_at, now),
        None => crate::agent_keys::create(&mut conn, &state.root, user.id, &body.name, &body.level, body.approve, &body.folders, body.expires_at, now),
    };
    let (id, token) = made.map_err(|err| ApiError::new(StatusCode::BAD_REQUEST, err))?;
    drop(conn);
    record(&state, &user, "agent-key-create", body.name.trim());
    Ok(Json(json!({ "id": id, "token": token })))
}

async fn revoke_agent_key(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<AgentKeyId>,
) -> Result<impl IntoResponse, ApiError> {
    check_csrf(&headers)?;
    let (user, _) = require_user(&state, &headers)?;
    require_admin(&user)?;
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    let revoked = crate::agent_keys::revoke(&conn, body.id, chrono::Utc::now().timestamp()).map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?;
    drop(conn);
    if revoked {
        crate::mcp::tools_changed(Some(body.id));
        record(&state, &user, "agent-key-revoke", &body.id.to_string());
    }
    Ok(Json(json!({ "ok": true, "revoked": revoked })))
}

async fn agent_key_log(
    State(state): State<std::sync::Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<AgentKeyLogQuery>,
) -> Result<impl IntoResponse, ApiError> {
    let (user, _) = require_user(&state, &headers)?;
    require_admin(&user)?;
    let conn = state.db.lock().unwrap_or_else(|err| err.into_inner());
    let entries = crate::agent_keys::read_log(&conn, query.id, query.limit.unwrap_or(200)).map_err(|err| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err))?;
    Ok(Json(json!({ "entries": entries })))
}

#[cfg(test)]
mod backup_name_tests {
    #[test]
    fn months_and_names() {
        assert_eq!(super::year_month(0), (1970, 1));
        assert_eq!(super::year_month(1_700_000_000), (2023, 11));
        assert_eq!(super::year_month(951_825_600), (2000, 2), "29 Feb 2000");
        if cfg!(windows) {
            assert_eq!(super::safe_name("Pixel: 8?", "Phone"), "Pixel_ 8_");
        } else {
            assert_eq!(super::safe_name("Pixel: 8?", "Phone"), "Pixel: 8?", "kept as it is");
        }
        assert_eq!(super::safe_name("../Pixel", "Phone"), ".._Pixel");
        assert_eq!(super::safe_name("..", "Phone"), "Phone");
        assert_eq!(super::safe_name("Zdjęcie  źródło .jpg", "x"), "Zdjęcie  źródło .jpg");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backup_copies_are_the_name_or_a_numbered_one() {
        assert!(same_or_numbered("IMG_1.jpg", "IMG_1.jpg"));
        assert!(same_or_numbered("IMG_1 (2).jpg", "IMG_1.jpg"));
        assert!(same_or_numbered("IMG_1 (12).jpg", "IMG_1.jpg"));
        assert!(!same_or_numbered("IMG_1 ().jpg", "IMG_1.jpg"));
        assert!(!same_or_numbered("IMG_1 (2).png", "IMG_1.jpg"));
        assert!(!same_or_numbered("IMG_12.jpg", "IMG_1.jpg"));
        assert!(!same_or_numbered("IMG_1 (x).jpg", "IMG_1.jpg"));
        assert!(same_or_numbered("notes (3)", "notes"));
    }
    use axum::body::Body;
    use axum::http::Request;
    use std::sync::Arc;
    use tower::ServiceExt;

    fn scratch() -> (PathBuf, PathBuf) {
        // The clock alone can repeat between tests running side by side (macOS has microseconds).
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let base = std::env::temp_dir().join(format!(
            "ownnas-http-{}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let root = base.join("root");
        let data = base.join("data");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(root.join("hello.txt"), b"hello ownnas").unwrap();
        // As the server is given it (macOS's temporary folder is behind a link).
        (root.canonicalize().unwrap(), data)
    }

    async fn app() -> (Router, PathBuf) {
        let (root, data) = scratch();
        let state = Arc::new(new_state(
            root.clone(),
            data,
            false,
            false,
            false,
            false,
            crate::update::UpdateConfig::default(),
        ).unwrap());
        {
            let conn = state.db.lock().unwrap();
            db::create_user(&conn, "ada", "longenough").unwrap();
        }
        (router(state), root)
    }

    async fn body_bytes(response: Response) -> Vec<u8> {
        axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap()
            .to_vec()
    }

    #[cfg(ownnas_ml)]
    #[tokio::test]
    async fn smart_counts_are_kept_and_never_waited_for() {
        let (root, data) = scratch();
        let state = Arc::new(new_state(root, data, false, false, false, false, crate::update::UpdateConfig::default()).unwrap());
        let add = |path: &str| {
            let conn = state.db.lock().unwrap();
            conn.execute(
                "INSERT INTO media_index(path, kind, size, mtime, taken_at, date_source, indexed_at) VALUES(?1, 'image', 1, 1, 1, 'file', 1)",
                [path],
            )
            .unwrap();
        };
        let counted = || async {
            for _ in 0..250 {
                if !state.ml_counting.load(std::sync::atomic::Ordering::SeqCst) {
                    return;
                }
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
            panic!("never counted");
        };
        add("a.jpg");
        // Not waited for, even with the shared connection held: none yet, counted behind.
        let held = state.db.lock().unwrap();
        assert_eq!(ml_progress(&state), None);
        counted().await;
        drop(held);
        assert_eq!(ml_progress(&state).map(|p| p.0), Some(1));
        // Kept: a photo added now shows once the counts are old, after one more count.
        add("b.jpg");
        assert_eq!(ml_progress(&state).map(|p| p.0), Some(1));
        let old = std::time::Instant::now().checked_sub(ML_PROGRESS_KEPT + std::time::Duration::from_secs(1)).unwrap();
        state.ml_progress.lock().unwrap().as_mut().unwrap().0 = old;
        assert_eq!(ml_progress(&state).map(|p| p.0), Some(1), "the old counts are shown while new ones are counted");
        counted().await;
        assert_eq!(ml_progress(&state).map(|p| p.0), Some(2));
    }

    #[tokio::test]
    async fn two_factor_can_be_required_from_outside() {
        let (root, data) = scratch();
        let state = Arc::new(new_state(root, data, false, false, false, false, crate::update::UpdateConfig::default()).unwrap());
        {
            let conn = state.db.lock().unwrap();
            db::create_user(&conn, "ada", "longenough").unwrap();
            db::create_user_with_admin(&conn, "carl", "longenough", true).unwrap();
            db::create_user(&conn, "bo", "longenough").unwrap();
        }
        let app = router(state.clone());
        let call = |method: &str, path: &str, body: Option<serde_json::Value>, cookie: &str, from: &str| {
            let mut request = Request::builder()
                .method(method)
                .uri(path)
                .header("content-type", "application/json")
                .header("x-ownnas", "1")
                .extension(axum::extract::ConnectInfo::<SocketAddr>(format!("{from}:40000").parse().unwrap()));
            if !cookie.is_empty() {
                request = request.header("cookie", cookie);
            }
            app.clone().oneshot(request.body(Body::from(body.map(|b| b.to_string()).unwrap_or_default())).unwrap())
        };
        let (lan, outside) = ("192.168.1.5", "203.0.113.5");
        let login = |user: &'static str, from: &'static str| {
            let call = &call;
            async move {
                let response = call("POST", "/api/login", Some(json!({ "username": user, "password": "longenough" })), "", from).await.unwrap();
                let status = response.status();
                let cookie = response.headers().get(header::SET_COOKIE).map(|c| c.to_str().unwrap().split(';').next().unwrap().to_string()).unwrap_or_default();
                (status, cookie)
            }
        };
        let (_, ada) = login("ada", lan).await;
        let rule = |cookie: &str, rule: &str| call("POST", "/api/users/two-factor-rule", Some(json!({ "rule": rule })), cookie, lan);
        assert_eq!(rule(&ada, "admins").await.unwrap().status(), StatusCode::CONFLICT, "not while the admin asking does not use it");
        {
            let conn = state.db.lock().unwrap();
            let id = db::find_user(&conn, "ada").unwrap().unwrap().id;
            db::set_two_factor_pending(&conn, id, Some(&crate::totp::new_secret())).unwrap();
            db::enable_two_factor(&conn, id, 0).unwrap();
        }
        forget_sessions(&state);
        assert_eq!(rule(&ada, "admins").await.unwrap().status(), StatusCode::OK);

        // An administrator without it: not from outside, but from inside (to turn it on).
        assert_eq!(login("carl", outside).await.0, StatusCode::FORBIDDEN);
        let (status, carl) = login("carl", lan).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(call("GET", "/api/list?path=", None, &carl, lan).await.unwrap().status(), StatusCode::OK);
        assert_eq!(call("GET", "/api/list?path=", None, &carl, outside).await.unwrap().status(), StatusCode::FORBIDDEN, "a session made inside does not work outside");
        let me = call("GET", "/api/me", None, &carl, outside).await.unwrap();
        assert_eq!(me.status(), StatusCode::OK, "but it can see why, and turn it on");
        assert_eq!(serde_json::from_slice::<serde_json::Value>(&body_bytes(me).await).unwrap()["twoFactorRequired"], true);
        assert_eq!(call("POST", "/api/two-factor/setup", Some(json!({ "accountPassword": "longenough" })), &carl, outside).await.unwrap().status(), StatusCode::OK);

        // Members are not covered by "admins"; they are by "everyone".
        assert_eq!(login("bo", outside).await.0, StatusCode::OK);
        assert_eq!(rule(&ada, "everyone").await.unwrap().status(), StatusCode::OK);
        assert_eq!(login("bo", outside).await.0, StatusCode::FORBIDDEN);
        // An account that uses it is asked for its code as before, and cannot turn it off.
        assert_eq!(login("ada", outside).await.0, StatusCode::UNAUTHORIZED);
        assert_eq!(call("POST", "/api/two-factor/disable", Some(json!({ "accountPassword": "longenough" })), &ada, lan).await.unwrap().status(), StatusCode::FORBIDDEN);
        // Only administrators set the rule, and the setting outlives a restart.
        let (_, bo) = login("bo", lan).await;
        assert_eq!(rule(&bo, "nobody").await.unwrap().status(), StatusCode::FORBIDDEN);
        assert_eq!(TwoFactorRule::saved(&state.db.lock().unwrap()), TwoFactorRule::Everyone);
        assert_eq!(rule(&ada, "nobody").await.unwrap().status(), StatusCode::OK);
        assert_eq!(login("carl", outside).await.0, StatusCode::OK);
    }

    #[tokio::test]
    async fn uploads_ask_on_conflict_and_keep_the_original_time() {
        let (app, root) = app().await;
        let login = Request::builder()
            .method("POST")
            .uri("/api/login")
            .header("content-type", "application/json")
            .header("x-ownnas", "1")
            .body(Body::from(r#"{"username":"ada","password":"longenough"}"#))
            .unwrap();
        let response = app.clone().oneshot(login).await.unwrap();
        let cookie = response.headers()[header::SET_COOKIE].to_str().unwrap().split(';').next().unwrap().to_string();
        let upload = |query: &str, bytes: &str| {
            let body = format!(
                "--B\r\nContent-Disposition: form-data; name=\"file\"; filename=\"photo.jpg\"\r\nContent-Type: application/octet-stream\r\n\r\n{bytes}\r\n--B--\r\n"
            );
            Request::builder()
                .method("POST")
                .uri(format!("/api/upload?path=&{query}"))
                .header("cookie", &cookie)
                .header("x-ownnas", "1")
                .header("content-type", "multipart/form-data; boundary=B")
                .body(Body::from(body))
                .unwrap()
        };
        let original = 1_600_000_000_123i64;
        let response = app.clone().oneshot(upload(&format!("mtime={original}"), "first")).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let saved = std::fs::metadata(root.join("photo.jpg")).unwrap().modified().unwrap();
        assert_eq!(saved.duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64, original);

        // A taken name is a question for the client, which then picks one of the web app's choices.
        let response = app.clone().oneshot(upload("", "second")).await.unwrap();
        assert_eq!(response.status(), StatusCode::CONFLICT);
        let response = app.clone().oneshot(upload("conflict=keep", "second")).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(std::fs::read_to_string(root.join("photo (2).jpg")).unwrap(), "second");
        assert_eq!(std::fs::read_to_string(root.join("photo.jpg")).unwrap(), "first");

        // Keep newer: an older upload is skipped, a newer one replaces the file.
        let seconds = original / 1000;
        let response = app.clone().oneshot(upload(&format!("conflict=keep-newer&modified={}", seconds - 10), "older")).await.unwrap();
        let answer: serde_json::Value = serde_json::from_slice(&body_bytes(response).await).unwrap();
        assert_eq!((answer["saved"].as_u64(), answer["skipped"].as_u64()), (Some(0), Some(1)));
        assert_eq!(std::fs::read_to_string(root.join("photo.jpg")).unwrap(), "first");
        let response = app.clone().oneshot(upload(&format!("conflict=keep-newer&modified={}", seconds + 10), "newer")).await.unwrap();
        let answer: serde_json::Value = serde_json::from_slice(&body_bytes(response).await).unwrap();
        assert_eq!(answer["paths"], json!(["photo.jpg"]), "the answer says where it went");
        assert_eq!(std::fs::read_to_string(root.join("photo.jpg")).unwrap(), "newer");
        let response = app.clone().oneshot(upload("conflict=keep-newer", "no date")).await.unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);

        // An upload cut off part way leaves the file it was replacing, and nothing else.
        let start = "--B\r\nContent-Disposition: form-data; name=\"file\"; filename=\"photo.jpg\"\r\nContent-Type: application/octet-stream\r\n\r\npartial bytes";
        let cut = futures_util::stream::iter(vec![
            Ok::<_, std::io::Error>(axum::body::Bytes::from_static(start.as_bytes())),
            Err(std::io::Error::new(std::io::ErrorKind::ConnectionReset, "connection lost")),
        ]);
        let request = Request::builder()
            .method("POST")
            .uri("/api/upload?path=&conflict=overwrite")
            .header("cookie", &cookie)
            .header("x-ownnas", "1")
            .header("content-type", "multipart/form-data; boundary=B")
            .body(Body::from_stream(cut))
            .unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        assert_eq!(std::fs::read_to_string(root.join("photo.jpg")).unwrap(), "newer");
        // Many files in a row: sent without flushing each, then flushed together.
        let send = |method: &str, uri: String, body: &'static str| {
            Request::builder().method(method).uri(uri).header("cookie", &cookie).header("x-ownnas", "1").body(Body::from(body)).unwrap()
        };
        for name in ["one", "two"] {
            let response = app.clone().oneshot(send("PUT", format!("/api/sync/file?path=batch/{name}&base=none&flush=later"), "x")).await.unwrap();
            assert_eq!(response.status(), StatusCode::OK);
        }
        // One is removed before the flush, which is no reason for it to fail.
        std::fs::remove_file(root.join("batch/two")).unwrap();
        let response = app.clone().oneshot(send("POST", "/api/sync/flush".to_string(), "")).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let answer: serde_json::Value = serde_json::from_slice(&body_bytes(response).await).unwrap();
        assert_eq!(answer["files"], 2);
        let response = app.clone().oneshot(send("POST", "/api/sync/flush".to_string(), "")).await.unwrap();
        let answer: serde_json::Value = serde_json::from_slice(&body_bytes(response).await).unwrap();
        assert_eq!(answer["files"], 0, "and nothing is left waiting");
        assert_eq!(std::fs::read_to_string(root.join("batch/one")).unwrap(), "x");

        let left: Vec<String> = std::fs::read_dir(&root).unwrap().flatten().map(|item| item.file_name().to_string_lossy().into_owned()).filter(|name| name.starts_with(".ownnas-part-")).collect();
        assert!(left.is_empty(), "{left:?}");
    }

    #[tokio::test]
    async fn a_backed_up_photo_moved_elsewhere_is_not_sent_again() {
        use sha2::Digest;
        let (app, root) = app().await;
        let login = Request::builder().method("POST").uri("/api/login").header("content-type", "application/json").header("x-ownnas", "1")
            .body(Body::from(r#"{"username":"ada","password":"longenough"}"#)).unwrap();
        let response = app.clone().oneshot(login).await.unwrap();
        let cookie = response.headers().get(header::SET_COOKIE).unwrap().to_str().unwrap().split(';').next().unwrap().to_string();
        let send = |method: &str, uri: &str, body: Body, json_body: bool| {
            let mut request = Request::builder().method(method).uri(uri).header("cookie", &cookie).header("x-ownnas", "1");
            if json_body {
                request = request.header("content-type", "application/json");
            }
            request.body(body).unwrap()
        };
        let answer = |response: Response| async move {
            assert_eq!(response.status(), StatusCode::OK);
            serde_json::from_slice::<serde_json::Value>(&body_bytes(response).await).unwrap()
        };
        answer(app.clone().oneshot(send("POST", "/api/backup", Body::from(r#"{"folder":"Phone"}"#), true)).await.unwrap()).await;
        let photo = b"\xff\xd8 a photo from the phone".to_vec();
        let sha = hex::encode(sha2::Sha256::digest(&photo));
        let query = |name: &str, hash: bool| {
            let hash = if hash { format!("&sha256={sha}") } else { String::new() };
            format!("device=Pixel&name={name}&mtime=1700000000000&size={}{hash}", photo.len())
        };

        let sent = answer(app.clone().oneshot(send("POST", &format!("/api/backup/upload?{}", query("IMG_1.jpg", true)), Body::from(photo.clone()), false)).await.unwrap()).await;
        assert_eq!(sent["skipped"], false);
        let month = sent["path"].as_str().unwrap().rsplit_once('/').unwrap().0.to_string();

        // Organised into a folder of its own.
        files::make_dir(&root, "", "Trips").unwrap();
        answer(app.clone().oneshot(send("POST", "/api/move", Body::from(json!({"path": sent["path"], "dest": "Trips"}).to_string()), true)).await.unwrap()).await;
        let has = answer(app.clone().oneshot(send("GET", &format!("/api/backup/has?{}", query("IMG_1.jpg", true)), Body::empty(), false)).await.unwrap()).await;
        assert_eq!(has["path"], "Trips/IMG_1.jpg");

        // Sent anyway (a phone that doesn't ask first, or one without the hash under another name): not kept twice.
        let again = answer(app.clone().oneshot(send("POST", &format!("/api/backup/upload?{}", query("IMG_1.jpg", true)), Body::from(photo.clone()), false)).await.unwrap()).await;
        assert_eq!((again["skipped"].as_bool(), again["path"].as_str()), (Some(true), Some("Trips/IMG_1.jpg")));
        let older = answer(app.clone().oneshot(send("POST", &format!("/api/backup/upload?{}", query("renamed.jpg", false)), Body::from(photo.clone()), false)).await.unwrap()).await;
        assert_eq!((older["skipped"].as_bool(), older["path"].as_str()), (Some(true), Some("Trips/IMG_1.jpg")));
        let left: Vec<_> = std::fs::read_dir(root.join(&month)).unwrap().flatten().map(|entry| entry.file_name()).collect();
        assert!(left.is_empty(), "{left:?}");

        // In the Trash it no longer counts.
        answer(app.clone().oneshot(send("DELETE", "/api/entry?path=Trips%2FIMG_1.jpg", Body::empty(), false)).await.unwrap()).await;
        let has = answer(app.clone().oneshot(send("GET", &format!("/api/backup/has?{}", query("IMG_1.jpg", true)), Body::empty(), false)).await.unwrap()).await;
        assert_eq!(has["path"], serde_json::Value::Null);
    }

    /// An account limited to some folders (`access.rs`) gets 404 for everything outside them,
    /// 403 for changes in its read-only ones, and lists of only what is inside them, area by area.
    #[tokio::test]
    async fn text_from_older_windows_programs_is_saved_as_it_came() {
        let (root, data) = scratch();
        let state = Arc::new(new_state(root.clone(), data, false, false, false, false, crate::update::UpdateConfig::default()).unwrap());
        db::create_user(&state.db.lock().unwrap(), "ada", "longenough").unwrap();
        let app = router(state.clone());
        std::fs::write(root.join("prices.csv"), b"Caf\xe9;2,50 \x80\r\nTh\xe9;1,80 \x80\r\n").unwrap();
        let login = Request::builder().method("POST").uri("/api/login").header("content-type", "application/json").header("x-ownnas", "1")
            .body(Body::from(json!({ "username": "ada", "password": "longenough" }).to_string())).unwrap();
        let response = app.clone().oneshot(login).await.unwrap();
        let cookie = response.headers()[header::SET_COOKIE].to_str().unwrap().split(';').next().unwrap().to_string();
        let send = |method: &str, uri: &str, body: Option<serde_json::Value>| {
            let request = Request::builder().method(method).uri(uri).header("cookie", &cookie).header("x-ownnas", "1").header("content-type", "application/json");
            app.clone().oneshot(request.body(body.map_or_else(Body::empty, |body| Body::from(body.to_string()))).unwrap())
        };
        let meta: serde_json::Value = serde_json::from_slice(&body_bytes(send("GET", "/api/meta?path=prices.csv", None).await.unwrap()).await).unwrap();
        assert_eq!(meta["text"]["content"], "Café;2,50 €\r\nThé;1,80 €\r\n", "{meta}");
        assert_eq!(meta["text"]["encoding"], "windows-1252");
        let saved = send("POST", "/api/write", Some(json!({ "path": "prices.csv", "content": "Café;2,90 €\r\nThé;1,80 €\r\n", "encoding": "windows-1252" }))).await.unwrap();
        assert_eq!(saved.status(), StatusCode::OK);
        assert_eq!(std::fs::read(root.join("prices.csv")).unwrap(), b"Caf\xe9;2,90 \x80\r\nTh\xe9;1,80 \x80\r\n");
        let refused = send("POST", "/api/write", Some(json!({ "path": "prices.csv", "content": "Café 😀", "encoding": "windows-1252" }))).await.unwrap();
        assert_eq!(refused.status(), StatusCode::BAD_REQUEST);
        assert!(String::from_utf8_lossy(&body_bytes(refused).await).contains("emoji"));
        assert_eq!(std::fs::read(root.join("prices.csv")).unwrap(), b"Caf\xe9;2,90 \x80\r\nTh\xe9;1,80 \x80\r\n", "left as it was");
    }

    #[tokio::test]
    async fn the_text_editor_does_not_save_over_a_newer_file() {
        let (root, data) = scratch();
        let state = Arc::new(new_state(root.clone(), data, false, false, false, false, crate::update::UpdateConfig::default()).unwrap());
        db::create_user(&state.db.lock().unwrap(), "ada", "longenough").unwrap();
        let app = router(state.clone());
        std::fs::write(root.join("plan.txt"), "first").unwrap();
        let login = Request::builder().method("POST").uri("/api/login").header("content-type", "application/json").header("x-ownnas", "1")
            .body(Body::from(json!({ "username": "ada", "password": "longenough" }).to_string())).unwrap();
        let response = app.clone().oneshot(login).await.unwrap();
        let cookie = response.headers()[header::SET_COOKIE].to_str().unwrap().split(';').next().unwrap().to_string();
        let send = |method: &str, uri: &str, body: Option<serde_json::Value>| {
            let request = Request::builder().method(method).uri(uri).header("cookie", &cookie).header("x-ownnas", "1").header("content-type", "application/json");
            app.clone().oneshot(request.body(body.map_or_else(Body::empty, |body| Body::from(body.to_string()))).unwrap())
        };
        let read = |response: Response| async move { serde_json::from_slice::<serde_json::Value>(&body_bytes(response).await).unwrap() };
        let opened = read(send("GET", "/api/meta?path=plan.txt", None).await.unwrap()).await;
        let hash = opened["text"]["hash"].as_str().expect("the editor is told which version it opened").to_string();
        let saved = send("POST", "/api/write", Some(json!({ "path": "plan.txt", "content": "second", "expected_hash": hash }))).await.unwrap();
        assert_eq!(saved.status(), StatusCode::OK);
        let next = read(saved).await["hash"].as_str().expect("and the version it saved").to_string();
        // Saved meanwhile from somewhere else: refused, and that save stays.
        std::fs::write(root.join("plan.txt"), "from an agent").unwrap();
        let refused = send("POST", "/api/write", Some(json!({ "path": "plan.txt", "content": "third", "expected_hash": next }))).await.unwrap();
        assert_eq!(refused.status(), StatusCode::CONFLICT);
        assert!(String::from_utf8_lossy(&body_bytes(refused).await).contains("changed somewhere else"));
        assert_eq!(std::fs::read_to_string(root.join("plan.txt")).unwrap(), "from an agent");
        // Without a version (an older page): saved as before.
        assert_eq!(send("POST", "/api/write", Some(json!({ "path": "plan.txt", "content": "fourth" }))).await.unwrap().status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn an_account_limited_to_folders_reaches_nothing_else() {
        let (root, data) = scratch();
        let state = Arc::new(new_state(root.clone(), data, false, false, false, false, crate::update::UpdateConfig::default()).unwrap());
        // The feed is to hold only what this test records: the watcher reports the files made
        // here whenever the system gets to it, also after the cursor was taken.
        state.changes.stop_watching();
        {
            let conn = state.db.lock().unwrap();
            db::create_user(&conn, "ada", "longenough").unwrap();
            db::create_user(&conn, "bo", "longenough2").unwrap();
        }
        let app = router(state.clone());
        for dir in ["Family/Photos/2024", "Family/Private", "Work", "Other", "Notes"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        }
        for (path, text) in [
            ("Family/Photos/a.jpg", "photo a"),
            ("Family/Photos/b.jpg", "photo b"),
            ("Family/Private/diary.txt", "private"),
            ("Work/plan.txt", "plan"),
            ("Other/secret.txt", "secret"),
            ("Other/secret.jpg", "photo a"),
            ("Notes/Shopping.md", "# Shopping\n"),
        ] {
            std::fs::write(root.join(path), text).unwrap();
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(root.join("Other"), root.join("Family/Photos/other")).unwrap();
        let sign_in = |username: &'static str, password: &'static str| {
            let app = app.clone();
            async move {
                let login = Request::builder().method("POST").uri("/api/login").header("content-type", "application/json").header("x-ownnas", "1")
                    .body(Body::from(json!({ "username": username, "password": password }).to_string())).unwrap();
                let response = app.oneshot(login).await.unwrap();
                assert_eq!(response.status(), StatusCode::OK, "{username} signs in");
                response.headers()[header::SET_COOKIE].to_str().unwrap().split(';').next().unwrap().to_string()
            }
        };
        let ada = sign_in("ada", "longenough").await;
        let bo = sign_in("bo", "longenough2").await;
        let send = |cookie: &str, method: &str, uri: &str, body: Option<serde_json::Value>| {
            let mut request = Request::builder().method(method).uri(uri).header("cookie", cookie).header("x-ownnas", "1");
            if body.is_some() {
                request = request.header("content-type", "application/json");
            }
            app.clone().oneshot(request.body(body.map_or_else(Body::empty, |body| Body::from(body.to_string()))).unwrap())
        };
        let json_of = |response: Response| async move {
            let status = response.status();
            let bytes = body_bytes(response).await;
            assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&bytes));
            serde_json::from_slice::<serde_json::Value>(&bytes).unwrap()
        };
        let q = |path: &str| path.replace('/', "%2F").replace(' ', "%20");

        // Only an administrator gives folders, and not to an administrator.
        let limit = json!({ "username": "bo", "folders": [{ "path": "Family/Photos" }, { "path": "Work", "readOnly": true }] });
        assert_eq!(send(&bo, "POST", "/api/users/folders", Some(limit.clone())).await.unwrap().status(), StatusCode::FORBIDDEN);
        assert_eq!(send(&ada, "POST", "/api/users/folders", Some(json!({ "username": "ada", "folders": [] }))).await.unwrap().status(), StatusCode::BAD_REQUEST);
        assert_eq!(send(&ada, "POST", "/api/users/folders", Some(json!({ "username": "bo", "folders": [{ "path": "Nowhere" }] }))).await.unwrap().status(), StatusCode::BAD_REQUEST);
        json_of(send(&ada, "POST", "/api/users/folders", Some(limit)).await.unwrap()).await;
        let me = json_of(send(&bo, "GET", "/api/me", None).await.unwrap()).await;
        assert_eq!(me["folders"], json!([{ "path": "Family/Photos", "readOnly": false }, { "path": "Work", "readOnly": true }]));
        // One id for the whole server, the same for every account and every call.
        let id = me["serverId"].as_str().unwrap().to_string();
        assert_eq!(id.len(), 32);
        assert_eq!(json_of(send(&ada, "GET", "/api/me", None).await.unwrap()).await["serverId"], json!(id));
        let users = json_of(send(&ada, "GET", "/api/users", None).await.unwrap()).await;
        assert_eq!(users["users"][1]["limited"], true);

        let status = |response: Response| response.status();
        let names = |listing: &serde_json::Value| listing["entries"].as_array().unwrap().iter().map(|entry| entry["path"].as_str().unwrap().to_string()).collect::<Vec<_>>();

        // The file browser: the folders above its own lead to them and show nothing else.
        let top = json_of(send(&bo, "GET", "/api/list?path=", None).await.unwrap()).await;
        assert_eq!(names(&top), ["Family", "Work"]);
        let family = json_of(send(&bo, "GET", "/api/list?path=Family", None).await.unwrap()).await;
        assert_eq!(names(&family), ["Family/Photos"]);
        for path in ["Other", "Family/Private", "Family/Photos/other", "Notes"] {
            assert_eq!(status(send(&bo, "GET", &format!("/api/list?path={}", q(path)), None).await.unwrap()), StatusCode::NOT_FOUND, "{path}");
        }
        for uri in ["/api/raw?path=Other%2Fsecret.txt", "/api/raw?path=Family%2FPrivate%2Fdiary.txt", "/api/meta?path=Other%2Fsecret.txt", "/api/raw?path=Family%2FPhotos%2F..%2FPrivate%2Fdiary.txt", "/api/thumb?path=Other%2Fsecret.jpg", "/api/hash?path=Other%2Fsecret.txt", "/api/usage?path=Other", "/api/usage?path=Family"] {
            assert_eq!(status(send(&bo, "GET", uri, None).await.unwrap()), StatusCode::NOT_FOUND, "{uri}");
        }
        #[cfg(unix)]
        assert_eq!(status(send(&bo, "GET", "/api/raw?path=Family%2FPhotos%2Fother%2Fsecret.txt", None).await.unwrap()), StatusCode::NOT_FOUND, "a link out of its folder");
        assert_eq!(status(send(&bo, "GET", "/api/raw?path=Family%2FPhotos%2Fa.jpg", None).await.unwrap()), StatusCode::OK);
        assert_eq!(status(send(&bo, "GET", "/api/raw?path=Work%2Fplan.txt", None).await.unwrap()), StatusCode::OK);
        // The archive viewer and books, downloads and ZIPs.
        for uri in ["/api/archive/list?path=Other%2Fsecret.zip", "/api/archive/entry?path=Other%2Fsecret.zip&entry=a", "/api/book/Other%2Fbook.epub/OEBPS/a.xhtml", "/api/zip?path=Other", "/api/zip?path=Family", "/api/versions?path=Other%2Fsecret.txt", "/api/duplicates?path=Other", "/api/duplicates?path=", "/api/cleanup/large?path=", "/api/sync/file?path=Other%2Fsecret.txt"] {
            assert_eq!(status(send(&bo, "GET", uri, None).await.unwrap()), StatusCode::NOT_FOUND, "{uri}");
        }
        assert_eq!(status(send(&bo, "GET", "/api/zip?path=Family%2FPhotos", None).await.unwrap()), StatusCode::OK);
        assert_eq!(status(send(&bo, "POST", "/api/download", Some(json!({ "paths": ["Family/Photos/a.jpg", "Other/secret.txt"] }))).await.unwrap()), StatusCode::NOT_FOUND, "one path outside is enough");
        assert_eq!(status(send(&bo, "POST", "/api/download", Some(json!({ "paths": ["Family/Photos/a.jpg"] }))).await.unwrap()), StatusCode::OK);
        // What is not for limited accounts at all.
        for (method, uri) in [("GET", "/api/storage"), ("GET", "/api/drives"), ("GET", "/api/remotes"), ("GET", "/api/terminals"), ("GET", "/api/system"), ("GET", "/api/agent-keys"), ("GET", "/api/backup"), ("GET", "/api/users"), ("POST", "/api/notes/folder"), ("POST", "/api/albums/items")] {
            assert_eq!(status(send(&bo, method, uri, None).await.unwrap()), StatusCode::FORBIDDEN, "{method} {uri}");
        }

        // Changes: in its read-write folder only, and never its folders themselves.
        assert_eq!(status(send(&bo, "POST", "/api/mkdir", Some(json!({ "path": "Family/Photos", "name": "Trip" }))).await.unwrap()), StatusCode::OK);
        assert_eq!(status(send(&bo, "POST", "/api/mkdir", Some(json!({ "path": "Work", "name": "Mine" }))).await.unwrap()), StatusCode::FORBIDDEN);
        assert_eq!(status(send(&bo, "POST", "/api/mkdir", Some(json!({ "path": "Other", "name": "Mine" }))).await.unwrap()), StatusCode::NOT_FOUND);
        assert_eq!(status(send(&bo, "POST", "/api/mkdir", Some(json!({ "name": "Mine" }))).await.unwrap()), StatusCode::NOT_FOUND, "a path left out is the top");
        assert_eq!(status(send(&bo, "POST", "/api/write", Some(json!({ "path": "Work/plan.txt", "content": "mine" }))).await.unwrap()), StatusCode::FORBIDDEN);
        assert_eq!(status(send(&bo, "POST", "/api/rename", Some(json!({ "path": "Family/Photos", "name": "Pics" }))).await.unwrap()), StatusCode::FORBIDDEN);
        assert_eq!(status(send(&bo, "DELETE", "/api/entry?path=Family%2FPhotos", None).await.unwrap()), StatusCode::FORBIDDEN);
        assert_eq!(status(send(&bo, "POST", "/api/move", Some(json!({ "path": "Family/Photos/b.jpg", "dest": "Other" }))).await.unwrap()), StatusCode::NOT_FOUND);
        assert_eq!(status(send(&bo, "POST", "/api/move", Some(json!({ "path": "Work/plan.txt", "dest": "Family/Photos" }))).await.unwrap()), StatusCode::FORBIDDEN);
        assert_eq!(status(send(&bo, "POST", "/api/copy", Some(json!({ "path": "Other/secret.txt", "dest": "Family/Photos" }))).await.unwrap()), StatusCode::NOT_FOUND);
        assert_eq!(status(send(&bo, "POST", "/api/copy", Some(json!({ "path": "Work/plan.txt", "dest": "Family/Photos/Trip" }))).await.unwrap()), StatusCode::OK);
        assert_eq!(status(send(&bo, "POST", "/api/sort-folder/undo", Some(json!({ "moves": [{ "from": "Other/secret.txt", "to": "Family/Photos" }] }))).await.unwrap()), StatusCode::NOT_FOUND);
        assert_eq!(status(send(&bo, "POST", "/api/duplicates/trash", Some(json!({ "groups": [{ "sha256": "x", "keep": ["Family/Photos/a.jpg"], "remove": ["Other/secret.jpg"] }] }))).await.unwrap()), StatusCode::NOT_FOUND);
        assert!(root.join("Other/secret.jpg").exists() && root.join("Work/plan.txt").exists());

        // Uploads, from the web app and from sync clients.
        let upload = |cookie: &str, path: &str, filename: &str| {
            let body = format!("--B\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{filename}\"\r\nContent-Type: application/octet-stream\r\n\r\nnew\r\n--B--\r\n");
            app.clone().oneshot(Request::builder().method("POST").uri(format!("/api/upload?path={}", q(path))).header("cookie", cookie).header("x-ownnas", "1")
                .header("content-type", "multipart/form-data; boundary=B").body(Body::from(body)).unwrap())
        };
        assert_eq!(status(upload(&bo, "Other", "x.jpg").await.unwrap()), StatusCode::NOT_FOUND);
        assert_eq!(status(upload(&bo, "Work", "x.jpg").await.unwrap()), StatusCode::FORBIDDEN);
        #[cfg(unix)]
        assert_eq!(status(upload(&bo, "Family/Photos", "other/x.jpg").await.unwrap()), StatusCode::NOT_FOUND, "a name through a link out");
        assert_eq!(status(upload(&bo, "Family/Photos", "Trip/x.jpg").await.unwrap()), StatusCode::OK);
        assert!(!root.join("Other/x.jpg").exists() && root.join("Family/Photos/Trip/x.jpg").exists());
        let put = |cookie: &str, path: &str| app.clone().oneshot(Request::builder().method("PUT").uri(format!("/api/sync/file?path={}", q(path))).header("cookie", cookie).header("x-ownnas", "1").body(Body::from("synced")).unwrap());
        assert_eq!(status(put(&bo, "Other/new.txt").await.unwrap()), StatusCode::NOT_FOUND);
        assert_eq!(status(put(&bo, "Work/new.txt").await.unwrap()), StatusCode::FORBIDDEN);
        assert_eq!(status(put(&bo, "Family/Photos/new.txt").await.unwrap()), StatusCode::OK);
        assert_eq!(status(send(&bo, "POST", "/api/sync/delete", Some(json!({ "path": "Other/secret.txt" }))).await.unwrap()), StatusCode::NOT_FOUND);
        assert_eq!(status(send(&bo, "POST", "/api/sync/mkdir", Some(json!({ "path": "Family/Private/x" }))).await.unwrap()), StatusCode::NOT_FOUND);
        let duplicates = json_of(send(&bo, "POST", "/api/upload/duplicates", Some(json!({ "files": [{ "size": 7, "sha256": hex::encode(<sha2::Sha256 as sha2::Digest>::digest(b"photo a")) }] }))).await.unwrap()).await;
        assert!(duplicates["copies"][0].is_null() || duplicates["copies"][0] == "Family/Photos/a.jpg", "never the copy in Other: {duplicates}");

        // The sync tree and its change feed.
        let tree = json_of(send(&bo, "GET", "/api/sync/tree?path=", None).await.unwrap()).await;
        let synced: Vec<&str> = tree["entries"].as_array().unwrap().iter().map(|entry| entry["path"].as_str().unwrap()).collect();
        assert!(synced.contains(&"Family") && synced.contains(&"Family/Photos/a.jpg") && synced.contains(&"Work/plan.txt"), "{synced:?}");
        assert!(synced.iter().all(|path| *path == "Family" || path.starts_with("Family/Photos") || path.starts_with("Work")), "{synced:?}");
        let start = json_of(send(&bo, "GET", "/api/sync/changes?cursor=&wait=0&path=", None).await.unwrap()).await;
        for path in ["Other/secret.txt", "Family/Private/diary.txt", "Family/Photos/a.jpg"] {
            state.changes.record(path.to_string());
        }
        let feed = json_of(send(&bo, "GET", &format!("/api/sync/changes?cursor={}&wait=0&path=", start["cursor"].as_str().unwrap()), None).await.unwrap()).await;
        assert_eq!(feed["changes"].as_array().unwrap().iter().map(|change| change["path"].as_str().unwrap()).collect::<Vec<_>>(), ["Family/Photos/a.jpg"]);

        // Search, by name and with only its hits.
        let hits = json_of(send(&bo, "GET", "/api/search?path=&q=secret", None).await.unwrap()).await;
        assert_eq!(hits["hits"], json!([]));
        let hits = json_of(send(&bo, "GET", "/api/search?path=&q=jpg", None).await.unwrap()).await;
        let found: Vec<&str> = hits["hits"].as_array().unwrap().iter().map(|hit| hit["path"].as_str().unwrap()).collect();
        assert!(found.contains(&"Family/Photos/a.jpg") && found.iter().all(|path| path.starts_with("Family/Photos/")), "{found:?}");
        assert_eq!(status(send(&bo, "GET", "/api/search?path=Other&q=secret", None).await.unwrap()), StatusCode::NOT_FOUND);

        // The Gallery: the timeline, days, tags, albums and workspaces show only its photos.
        {
            let conn = state.db.lock().unwrap();
            for (index, path) in ["Family/Photos/a.jpg", "Family/Photos/b.jpg", "Other/secret.jpg", "Family/Private/me.jpg"].iter().enumerate() {
                conn.execute("INSERT OR REPLACE INTO media_index(path, kind, size, mtime, taken_at, date_source, indexed_at) VALUES(?1, 'image', 10, 20, ?2, 'exif', 1)", rusqlite::params![path, 1_000 + index as i64]).unwrap();
                db::add_tag(&conn, path, "Beach").unwrap();
            }
            let mixed = crate::albums::create(&conn, None, "Mixed", None).unwrap();
            crate::albums::change_items(&conn, mixed, &["Family/Photos/a.jpg".into(), "Other/secret.jpg".into()], true, "ada").unwrap();
            crate::albums::set_cover(&conn, mixed, Some("Other/secret.jpg")).unwrap();
            let hidden = crate::albums::create(&conn, None, "Elsewhere", None).unwrap();
            crate::albums::change_items(&conn, hidden, &["Other/secret.jpg".into()], true, "ada").unwrap();
            crate::workspaces::create(&conn, "Everything", &["Family".into(), "Other".into()]).unwrap();
            crate::workspaces::create(&conn, "Others", &["Other".into()]).unwrap();
        }
        let paths_of = |items: &serde_json::Value| items.as_array().unwrap().iter().map(|item| item["path"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        let timeline = json_of(send(&bo, "GET", "/api/gallery/timeline", None).await.unwrap()).await;
        assert_eq!(paths_of(&timeline["items"]), ["Family/Photos/b.jpg", "Family/Photos/a.jpg"]);
        let all = json_of(send(&ada, "GET", "/api/gallery/timeline", None).await.unwrap()).await;
        assert_eq!(all["items"].as_array().unwrap().len(), 4, "the administrator sees every photo");
        let days = json_of(send(&bo, "GET", "/api/gallery/days", None).await.unwrap()).await;
        assert_eq!(days["days"][0]["count"], 2);
        let tags = json_of(send(&bo, "GET", "/api/tags/all", None).await.unwrap()).await;
        assert_eq!(tags["tags"], json!([{ "tag": "Beach", "count": 2 }]));
        let tagged = json_of(send(&bo, "GET", "/api/gallery/tag?tag=Beach", None).await.unwrap()).await;
        assert_eq!(paths_of(&tagged["items"]).len(), 2);
        let albums = json_of(send(&bo, "GET", "/api/albums", None).await.unwrap()).await;
        assert_eq!(albums["albums"].as_array().unwrap().len(), 1, "an album of only others' photos is not there: {albums}");
        assert_eq!((albums["albums"][0]["name"].as_str(), albums["albums"][0]["count"].as_i64()), (Some("Mixed"), Some(1)));
        assert_eq!(albums["albums"][0]["cover"], "Family/Photos/a.jpg", "a cover outside is not shown");
        let mixed = albums["albums"][0]["id"].as_i64().unwrap();
        let album = json_of(send(&bo, "GET", &format!("/api/albums?id={mixed}"), None).await.unwrap()).await;
        assert_eq!(paths_of(&album["items"]), ["Family/Photos/a.jpg"]);
        assert_eq!(status(send(&bo, "GET", &format!("/api/albums?id={}", mixed + 1), None).await.unwrap()), StatusCode::NOT_FOUND);
        let tree = json_of(send(&bo, "GET", "/api/albums/tree", None).await.unwrap()).await;
        assert_eq!(tree["albums"].as_array().unwrap().len(), 1);
        // The viewer's album badge: the albums a photo is in, and nothing for a photo outside.
        let notes = json_of(send(&bo, "GET", "/api/annotations?path=Family%2FPhotos%2Fa.jpg", None).await.unwrap()).await;
        assert_eq!(notes["albums"], json!([{ "id": mixed, "name": "Mixed" }]));
        let notes = json_of(send(&bo, "GET", "/api/annotations?path=Family%2FPhotos%2Fb.jpg", None).await.unwrap()).await;
        assert_eq!(notes["albums"], json!([]));
        assert_eq!(status(send(&bo, "GET", "/api/annotations?path=Other%2Fsecret.jpg", None).await.unwrap()), StatusCode::NOT_FOUND);
        let workspaces = json_of(send(&bo, "GET", "/api/workspaces", None).await.unwrap()).await;
        assert_eq!(workspaces["workspaces"].as_array().unwrap().len(), 1, "{workspaces}");
        assert_eq!((workspaces["workspaces"][0]["folders"].clone(), workspaces["workspaces"][0]["photos"].as_i64()), (json!(["Family/Photos"]), Some(2)));
        let everything = workspaces["workspaces"][0]["id"].as_i64().unwrap();
        let inside = json_of(send(&bo, "GET", &format!("/api/gallery/timeline?workspace={everything}"), None).await.unwrap()).await;
        assert_eq!(paths_of(&inside["items"]).len(), 2, "a workspace shows only its photos inside the folders");
        assert_eq!(status(send(&bo, "GET", "/api/gallery/details?path=Other%2Fsecret.jpg", None).await.unwrap()), StatusCode::NOT_FOUND);
        assert_eq!(status(send(&bo, "GET", "/api/gallery/similar?path=Other%2Fsecret.jpg", None).await.unwrap()), StatusCode::NOT_FOUND);
        assert_eq!(status(send(&bo, "POST", "/api/gallery/hidden", Some(json!({ "paths": ["Other/secret.jpg"], "hidden": true }))).await.unwrap()), StatusCode::NOT_FOUND);
        // Low quality: marked in its folders only, left out of Photos, listed only within them.
        let low = |path: &str, on: bool| json!({ "paths": [path], "lowQuality": on });
        assert_eq!(status(send(&bo, "POST", "/api/gallery/low-quality", Some(low("Other/secret.jpg", true))).await.unwrap()), StatusCode::NOT_FOUND);
        assert_eq!(status(send(&bo, "POST", "/api/gallery/low-quality", Some(low("Family/Photos/2024", true))).await.unwrap()), StatusCode::BAD_REQUEST);
        assert_eq!(json_of(send(&ada, "POST", "/api/gallery/low-quality", Some(low("Other/secret.jpg", true))).await.unwrap()).await["changed"], 1);
        assert_eq!(json_of(send(&bo, "POST", "/api/gallery/low-quality", Some(low("Family/Photos/b.jpg", true))).await.unwrap()).await["changed"], 1);
        let marked = json_of(send(&bo, "GET", "/api/gallery/low-quality", None).await.unwrap()).await;
        assert_eq!(paths_of(&marked["items"]), ["Family/Photos/b.jpg"]);
        assert_eq!(marked["items"][0]["lowQuality"], true);
        let timeline = json_of(send(&bo, "GET", "/api/gallery/timeline", None).await.unwrap()).await;
        assert_eq!(paths_of(&timeline["items"]), ["Family/Photos/a.jpg"]);
        assert_eq!(json_of(send(&bo, "GET", "/api/gallery/days", None).await.unwrap()).await["lowQuality"], 1);
        assert_eq!(json_of(send(&bo, "GET", "/api/annotations?path=Family%2FPhotos%2Fb.jpg", None).await.unwrap()).await["lowQuality"], true);
        assert_eq!(json_of(send(&ada, "GET", "/api/gallery/low-quality", None).await.unwrap()).await["items"].as_array().unwrap().len(), 2);
        assert_eq!(json_of(send(&bo, "POST", "/api/gallery/low-quality", Some(low("Family/Photos/b.jpg", false))).await.unwrap()).await["changed"], 1);
        assert_eq!(json_of(send(&bo, "GET", "/api/gallery/timeline", None).await.unwrap()).await["items"].as_array().unwrap().len(), 2);
        // Dates set by hand: in its read-write folders only.
        let date = |path: &str| json!({ "paths": [path], "at": "2021-02-01T13:45" });
        assert_eq!(status(send(&bo, "POST", "/api/gallery/dates", Some(date("Other/secret.jpg"))).await.unwrap()), StatusCode::NOT_FOUND);
        std::fs::write(root.join("Work/scan.jpg"), "photo w").unwrap();
        assert_eq!(status(send(&bo, "POST", "/api/gallery/dates", Some(date("Work/scan.jpg"))).await.unwrap()), StatusCode::FORBIDDEN);
        assert_eq!(status(send(&bo, "POST", "/api/gallery/dates", Some(date("Family/Photos/a.jpg"))).await.unwrap()), StatusCode::OK);
        assert_eq!(status(send(&bo, "POST", "/api/gallery/dates", Some(date("Family/Private/diary.txt"))).await.unwrap()), StatusCode::NOT_FOUND);
        let set = json_of(send(&ada, "POST", "/api/gallery/dates", Some(json!({ "paths": ["Family/Photos/a.jpg"], "shift": 3600 }))).await.unwrap()).await;
        assert_eq!(set["items"][0]["takenAt"], 1_612_187_100 + 3600, "{set}");
        assert_eq!(set["items"][0]["dateSource"], "manual");
        assert_eq!(set["undo"], json!({ "paths": ["Family/Photos/a.jpg"], "restore": [1_612_187_100] }));
        assert_eq!(status(send(&ada, "POST", "/api/gallery/dates", Some(json!({ "paths": ["Work/plan.txt"], "automatic": true }))).await.unwrap()), StatusCode::BAD_REQUEST, "not a photo");
        assert_eq!(status(send(&ada, "POST", "/api/gallery/dates", Some(json!({ "paths": ["Family/Photos/a.jpg"], "at": "1 Feb", "shift": 60 }))).await.unwrap()), StatusCode::BAD_REQUEST, "one change at a time");
        {
            let conn = state.db.lock().unwrap();
            db::create_user(&conn, "cy", "longenough3").unwrap();
            db::set_user_read_only(&conn, "cy", true).unwrap();
        }
        let cy = sign_in("cy", "longenough3").await;
        assert_eq!(status(send(&cy, "POST", "/api/gallery/dates", Some(json!({ "paths": ["Family/Photos/a.jpg"], "automatic": true }))).await.unwrap()), StatusCode::FORBIDDEN, "a read-only account");
        // Folder descriptions and Ask: only the account's folders, whether described, searched or asked.
        let note = |path: &str, text: &str| json!({ "path": path, "description": text });
        assert_eq!(status(send(&ada, "POST", "/api/folder-note", Some(note("Other", "Hidden plans for the harbour project"))).await.unwrap()), StatusCode::OK);
        assert_eq!(status(send(&ada, "POST", "/api/folder-note", Some(note("Family/Photos", "Holiday pictures from the harbour"))).await.unwrap()), StatusCode::OK);
        assert_eq!(status(send(&bo, "GET", "/api/folder-note?path=Other", None).await.unwrap()), StatusCode::NOT_FOUND);
        assert_eq!(status(send(&bo, "GET", "/api/folder-note/suggest?path=Other", None).await.unwrap()), StatusCode::NOT_FOUND);
        assert_eq!(status(send(&bo, "POST", "/api/folder-note", Some(note("Other", "mine now"))).await.unwrap()), StatusCode::NOT_FOUND);
        assert_eq!(status(send(&bo, "POST", "/api/folder-note", Some(note("Work", "read only here"))).await.unwrap()), StatusCode::FORBIDDEN);
        assert_eq!(status(send(&cy, "POST", "/api/folder-note", Some(note("Family/Photos", "read-only account"))).await.unwrap()), StatusCode::FORBIDDEN);
        let found = json_of(send(&bo, "GET", "/api/search?q=harbour", None).await.unwrap()).await;
        assert!(!found.to_string().contains("Other"), "a described folder outside its folders: {found}");
        assert!(found.to_string().contains("Family/Photos"), "its own described folder: {found}");
        let asked = json_of(send(&bo, "GET", "/api/ask?q=harbour%20plans", None).await.unwrap()).await;
        assert!(!asked.to_string().contains("Other") && !asked.to_string().contains("Hidden plans"), "{asked}");
        let asked = json_of(send(&ada, "GET", "/api/ask?q=harbour%20plans", None).await.unwrap()).await;
        assert!(asked.to_string().contains("Other"), "the whole library: {asked}");
        assert_eq!(status(send(&bo, "POST", "/api/ask/settings", Some(json!({ "enabled": true }))).await.unwrap()), StatusCode::FORBIDDEN, "admins only");

        // Versions, by path and by id.
        json_of(send(&ada, "POST", "/api/write", Some(json!({ "path": "Other/secret.txt", "content": "secret 2" }))).await.unwrap()).await;
        let versions = json_of(send(&ada, "GET", "/api/versions?path=Other%2Fsecret.txt", None).await.unwrap()).await;
        let id = versions["versions"][0]["id"].as_i64().expect("a version was kept");
        assert_eq!(status(send(&bo, "GET", &format!("/api/versions/file?id={id}"), None).await.unwrap()), StatusCode::NOT_FOUND);
        assert_eq!(status(send(&bo, "GET", &format!("/api/versions/compare?id={id}&with=current"), None).await.unwrap()), StatusCode::NOT_FOUND);
        assert_eq!(status(send(&bo, "POST", "/api/versions/restore", Some(json!({ "id": id }))).await.unwrap()), StatusCode::NOT_FOUND);
        assert_eq!(status(send(&bo, "POST", "/api/versions/delete", Some(json!({ "id": id }))).await.unwrap()), StatusCode::NOT_FOUND);
        assert_eq!(status(send(&ada, "GET", &format!("/api/versions/file?id={id}"), None).await.unwrap()), StatusCode::OK);

        // Notes: the notes folder is outside its folders.
        let notes = json_of(send(&bo, "GET", "/api/notes", None).await.unwrap()).await;
        assert_eq!(notes["notes"], json!([]));
        assert_eq!(status(send(&bo, "POST", "/api/notes", Some(json!({ "text": "hello" }))).await.unwrap()), StatusCode::NOT_FOUND);
        assert_eq!(status(send(&bo, "POST", "/api/notes/daily", None).await.unwrap()), StatusCode::NOT_FOUND);
        assert_eq!(status(send(&bo, "POST", "/api/notes/tick", Some(json!({ "path": "Notes/Shopping.md", "line": 1, "text": "x", "done": true }))).await.unwrap()), StatusCode::NOT_FOUND);
        let notes = json_of(send(&ada, "GET", "/api/notes", None).await.unwrap()).await;
        assert_eq!(notes["notes"].as_array().unwrap().len(), 1);

        // Bookmarks and recent files.
        assert_eq!(status(send(&bo, "POST", "/api/bookmarks", Some(json!({ "path": "Other" }))).await.unwrap()), StatusCode::NOT_FOUND);
        assert_eq!(status(send(&bo, "POST", "/api/recent", Some(json!({ "path": "Other/secret.txt" }))).await.unwrap()), StatusCode::NOT_FOUND);

        // The Trash: an item is where it was deleted from.
        json_of(send(&ada, "DELETE", "/api/entry?path=Other%2Fsecret.txt", None).await.unwrap()).await;
        json_of(send(&ada, "DELETE", "/api/entry?path=Family%2FPhotos%2Fb.jpg", None).await.unwrap()).await;
        let trash = json_of(send(&bo, "GET", &format!("/api/list?path={}", files::TRASH_DIR), None).await.unwrap()).await;
        let in_trash = names(&trash);
        assert_eq!(in_trash.len(), 1, "{in_trash:?}");
        assert_eq!(status(send(&bo, "GET", &format!("/api/raw?path={}", q(&in_trash[0])), None).await.unwrap()), StatusCode::OK);
        let everyone = names(&json_of(send(&ada, "GET", &format!("/api/list?path={}", files::TRASH_DIR), None).await.unwrap()).await);
        let theirs = everyone.iter().find(|path| **path != in_trash[0]).unwrap().clone();
        assert_eq!(status(send(&bo, "GET", &format!("/api/raw?path={}", q(&theirs)), None).await.unwrap()), StatusCode::NOT_FOUND);
        assert_eq!(status(send(&bo, "POST", "/api/restore", Some(json!({ "path": theirs }))).await.unwrap()), StatusCode::NOT_FOUND);
        assert_eq!(json_of(send(&bo, "GET", "/api/trash/summary", None).await.unwrap()).await["items"], 1);
        assert_eq!(json_of(send(&bo, "POST", "/api/trash/empty", None).await.unwrap()).await["removed"], 1);
        assert_eq!(names(&json_of(send(&ada, "GET", &format!("/api/list?path={}", files::TRASH_DIR), None).await.unwrap()).await), [theirs], "the other item stays");

        // The activity log: its own, and nothing about elsewhere.
        let events = json_of(send(&bo, "GET", "/api/activity", None).await.unwrap()).await;
        let details: Vec<String> = events["events"].as_array().unwrap().iter().map(|event| event["detail"].as_str().unwrap().to_string()).collect();
        assert!(!details.is_empty() && details.iter().all(|detail| !detail.contains("Other") && !detail.contains("Private")), "{details:?}");

        // Its folders follow a rename, and with them all gone it sees nothing at all.
        json_of(send(&ada, "POST", "/api/rename", Some(json!({ "path": "Work", "name": "Jobs" }))).await.unwrap()).await;
        assert_eq!(status(send(&bo, "GET", "/api/raw?path=Jobs%2Fplan.txt", None).await.unwrap()), StatusCode::OK);
        assert_eq!(status(send(&bo, "POST", "/api/write", Some(json!({ "path": "Jobs/plan.txt", "content": "mine" }))).await.unwrap()), StatusCode::FORBIDDEN, "still read-only");
        for path in ["Jobs", "Family"] {
            json_of(send(&ada, "DELETE", &format!("/api/entry?path={path}"), None).await.unwrap()).await;
        }
        json_of(send(&ada, "POST", "/api/trash/empty", None).await.unwrap()).await;
        assert_eq!(json_of(send(&bo, "GET", "/api/me", None).await.unwrap()).await["folders"], json!([]));
        assert_eq!(status(send(&bo, "GET", "/api/list?path=", None).await.unwrap()), StatusCode::NOT_FOUND);
        assert_eq!(status(send(&bo, "GET", "/api/raw?path=Other%2Fsecret.jpg", None).await.unwrap()), StatusCode::NOT_FOUND);
        // The whole library again.
        json_of(send(&ada, "POST", "/api/users/folders", Some(json!({ "username": "bo", "folders": null }))).await.unwrap()).await;
        assert_eq!(status(send(&bo, "GET", "/api/raw?path=Other%2Fsecret.jpg", None).await.unwrap()), StatusCode::OK);
    }

    /// Every request listed for limited accounts (`access::ROUTES`) is one the server answers,
    /// so a typo there cannot leave an area unreachable, or stand for one that is not checked.
    #[tokio::test]
    async fn every_route_for_limited_accounts_exists() {
        let (app, _) = app().await;
        let login = Request::builder().method("POST").uri("/api/login").header("content-type", "application/json").header("x-ownnas", "1")
            .body(Body::from(r#"{"username":"ada","password":"longenough"}"#)).unwrap();
        let response = app.clone().oneshot(login).await.unwrap();
        let cookie = response.headers()[header::SET_COOKIE].to_str().unwrap().split(';').next().unwrap().to_string();
        for (method, path, _) in crate::access::ROUTES {
            if path.ends_with('*') || ["/api/login", "/api/logout"].contains(path) {
                continue;
            }
            let request = Request::builder().method(*method).uri(*path).header("cookie", &cookie).header("x-ownnas", "1").body(Body::empty()).unwrap();
            let response = app.clone().oneshot(request).await.unwrap();
            let status = response.status();
            let body = body_bytes(response).await;
            assert!(status != StatusCode::METHOD_NOT_ALLOWED && !(status == StatusCode::NOT_FOUND && body.is_empty()), "{method} {path}: {status}");
        }
    }

    #[tokio::test]
    async fn protected_items_cannot_be_deleted() {
        let (app, root) = app().await;
        let login = Request::builder().method("POST").uri("/api/login").header("content-type", "application/json").header("x-ownnas", "1")
            .body(Body::from(r#"{"username":"ada","password":"longenough"}"#)).unwrap();
        let response = app.clone().oneshot(login).await.unwrap();
        let cookie = response.headers().get(header::SET_COOKIE).unwrap().to_str().unwrap().split(';').next().unwrap().to_string();
        let send = |method: &str, uri: &str, body: Option<serde_json::Value>| {
            let mut request = Request::builder().method(method).uri(uri).header("cookie", &cookie).header("x-ownnas", "1");
            if body.is_some() {
                request = request.header("content-type", "application/json");
            }
            request.body(body.map_or_else(Body::empty, |body| Body::from(body.to_string()))).unwrap()
        };
        files::make_dir(&root, "", "Docs").unwrap();
        files::make_dir(&root, "", "Photos").unwrap();
        std::fs::write(root.join("Docs/tax.txt"), "keep").unwrap();
        std::fs::write(root.join("Docs/draft.txt"), "x").unwrap();
        std::fs::write(root.join("Photos/a.txt"), "x").unwrap();
        for (paths, contents) in [(json!(["Docs/tax.txt"]), false), (json!(["Photos"]), true)] {
            let response = app.clone().oneshot(send("POST", "/api/protect", Some(json!({"paths": paths, "protect": true, "contents": contents})))).await.unwrap();
            assert_eq!(response.status(), StatusCode::OK);
        }
        let status = |response: axum::response::Response| response.status();
        for path in ["Docs/tax.txt", "Docs", "Photos", "Photos/a.txt"] {
            let response = app.clone().oneshot(send("DELETE", &format!("/api/entry?path={}", path.replace('/', "%2F")), None)).await.unwrap();
            assert_eq!(status(response), StatusCode::LOCKED, "{path}");
        }
        // What is not protected still goes (and makes the Trash).
        let response = app.clone().oneshot(send("DELETE", "/api/entry?path=Docs%2Fdraft.txt", None)).await.unwrap();
        assert_eq!(status(response), StatusCode::OK);
        let response = app.clone().oneshot(send("POST", "/api/move", Some(json!({"path": "Docs/tax.txt", "dest": files::TRASH_DIR})))).await.unwrap();
        assert_eq!(status(response), StatusCode::LOCKED);
        let response = app.clone().oneshot(send("POST", "/api/sync/delete", Some(json!({"path": "Photos/a.txt"})))).await.unwrap();
        assert_eq!(status(response), StatusCode::LOCKED);
        assert!(root.join("Docs/tax.txt").exists() && root.join("Photos/a.txt").exists());
        // A protected file keeps its protection when renamed.
        let response = app.clone().oneshot(send("POST", "/api/rename", Some(json!({"path": "Docs/tax.txt", "name": "tax 2026.txt"})))).await.unwrap();
        assert_eq!(status(response), StatusCode::OK);
        let response = app.clone().oneshot(send("GET", "/api/list?path=Docs", None)).await.unwrap();
        let listing: serde_json::Value = serde_json::from_slice(&body_bytes(response).await).unwrap();
        assert_eq!(listing["entries"][0]["protected"], "self");
        let response = app.clone().oneshot(send("GET", "/api/list?path=Photos", None)).await.unwrap();
        let listing: serde_json::Value = serde_json::from_slice(&body_bytes(response).await).unwrap();
        assert_eq!(listing["entries"][0]["protected"], "inside");
        // One item of the folder, and all of it.
        for (query, found) in [("all=1&name=a.txt", 1), ("name=b.txt", 0), ("all=1", 1)] {
            let response = app.clone().oneshot(send("GET", &format!("/api/list?path=Photos&{query}"), None)).await.unwrap();
            let listing: serde_json::Value = serde_json::from_slice(&body_bytes(response).await).unwrap();
            assert_eq!(listing["entries"].as_array().unwrap().len(), found, "{query}");
            assert_eq!(listing["truncated"], false);
        }
        // Allowed again, it can be deleted.
        let response = app.clone().oneshot(send("POST", "/api/protect", Some(json!({"paths": ["Docs/tax 2026.txt"], "protect": false})))).await.unwrap();
        assert_eq!(status(response), StatusCode::OK);
        let response = app.clone().oneshot(send("DELETE", "/api/entry?path=Docs", None)).await.unwrap();
        assert_eq!(status(response), StatusCode::OK);
    }

    #[tokio::test]
    async fn login_list_and_block_escape() {
        let (app, root) = app().await;
        let login = Request::builder()
            .method("POST")
            .uri("/api/login")
            .header("content-type", "application/json")
            .header("x-ownnas", "1")
            .body(Body::from(r#"{"username":"ada","password":"longenough"}"#))
            .unwrap();
        let response = app.clone().oneshot(login).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let cookie = response
            .headers()
            .get(header::SET_COOKIE)
            .unwrap()
            .to_str()
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .to_string();

        let list = Request::builder()
            .uri("/api/list")
            .header("cookie", &cookie)
            .body(Body::empty())
            .unwrap();
        let response = app.clone().oneshot(list).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let text = String::from_utf8(body_bytes(response).await).unwrap();
        assert!(text.contains("hello.txt"));

        files::make_dir(&root, "", "Projects").unwrap();
        let appearance = json!({"paths":["Projects"], "color":"#ABCDEF", "icon":"work"}).to_string();
        let response = app.clone().oneshot(Request::builder().method("POST")
            .uri("/api/folder-appearance").header("cookie", &cookie).header("content-type", "application/json")
            .body(Body::from(appearance.clone())).unwrap()).await.unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        let response = app.clone().oneshot(Request::builder().method("POST")
            .uri("/api/folder-appearance").header("cookie", &cookie).header("x-ownnas", "1")
            .header("content-type", "application/json").body(Body::from(appearance)).unwrap()).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let response = app.clone().oneshot(Request::builder().uri("/api/list").header("cookie", &cookie)
            .body(Body::empty()).unwrap()).await.unwrap();
        let listing: serde_json::Value = serde_json::from_slice(&body_bytes(response).await).unwrap();
        let folder = listing["entries"].as_array().unwrap().iter().find(|entry| entry["name"] == "Projects").unwrap();
        assert_eq!(folder["folderAppearance"]["color"], "#abcdef");
        assert_eq!(folder["folderAppearance"]["icon"], "work");
        for (paths, color, icon, status) in [
            (vec!["Projects"], "invalid", "work", StatusCode::BAD_REQUEST),
            (vec!["Projects"], "", "<script>", StatusCode::BAD_REQUEST),
            (vec!["hello.txt"], "", "folder", StatusCode::BAD_REQUEST),
            (vec!["../outside"], "", "folder", StatusCode::FORBIDDEN),
            (vec![""], "", "folder", StatusCode::BAD_REQUEST),
            (vec!["Projects", "missing"], "#123456", "folder", StatusCode::NOT_FOUND),
        ] {
            let response = app.clone().oneshot(Request::builder().method("POST")
                .uri("/api/folder-appearance").header("cookie", &cookie).header("x-ownnas", "1")
                .header("content-type", "application/json")
                .body(Body::from(json!({"paths":paths,"color":color,"icon":icon}).to_string())).unwrap()).await.unwrap();
            assert_eq!(response.status(), status);
        }
        let response = app.clone().oneshot(Request::builder().uri("/api/folder-appearance?path=Projects")
            .header("cookie", &cookie).body(Body::empty()).unwrap()).await.unwrap();
        let appearance: serde_json::Value = serde_json::from_slice(&body_bytes(response).await).unwrap();
        assert_eq!(appearance["color"], "#abcdef", "invalid batch must leave all folders untouched");

        let response = app.clone().oneshot(Request::builder().uri("/api/search?q=Projects")
            .header("cookie", &cookie).body(Body::empty()).unwrap()).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let search: serde_json::Value = serde_json::from_slice(&body_bytes(response).await).unwrap();
        assert_eq!(search["hits"][0]["folderAppearance"]["icon"], "work");

        // By size: typed in the search, or set apart; folders (named "clip" too) are left out.
        files::make_dir(&root, "Projects", "clip folder").unwrap();
        std::fs::write(root.join("big clip.bin"), vec![0u8; 5000]).unwrap();
        std::fs::write(root.join("Projects/small clip.bin"), vec![0u8; 100]).unwrap();
        std::fs::write(root.join("Projects/mid clip.bin"), vec![0u8; 3000]).unwrap();
        let search_for = |uri: &str| {
            let app = app.clone();
            let request = Request::builder().uri(uri).header("cookie", &cookie).body(Body::empty()).unwrap();
            async move {
                let response = app.oneshot(request).await.unwrap();
                let status = response.status();
                let body: serde_json::Value = serde_json::from_slice(&body_bytes(response).await).unwrap();
                let paths: Vec<String> = body["hits"].as_array().map_or_else(Vec::new, |hits| hits.iter().map(|hit| hit["path"].as_str().unwrap().to_string()).collect());
                (status, paths)
            }
        };
        assert_eq!(search_for("/api/search?q=clip%20size:%3E1KB").await, (StatusCode::OK, vec!["big clip.bin".to_string(), "Projects/mid clip.bin".to_string()]));
        assert_eq!(search_for("/api/search?q=clip&max_size=1024").await, (StatusCode::OK, vec!["Projects/small clip.bin".to_string()]));
        assert_eq!(search_for("/api/search?path=Projects&q=clip&min_size=1000").await, (StatusCode::OK, vec!["Projects/mid clip.bin".to_string()]));
        assert_eq!(search_for("/api/search?q=clip%20size:2KB..&max_size=4000").await, (StatusCode::OK, vec!["Projects/mid clip.bin".to_string()]), "both ranges count");
        // By format, typed or set apart, alone or with words and a size.
        std::fs::write(root.join("Projects/clip cover.JPEG"), b"jpeg").unwrap();
        assert_eq!(search_for("/api/search?q=clip%20ext:jpg").await, (StatusCode::OK, vec!["Projects/clip cover.JPEG".to_string()]));
        assert_eq!(search_for("/api/search?q=clip&ext=.jpg,png").await, (StatusCode::OK, vec!["Projects/clip cover.JPEG".to_string()]));
        assert_eq!(search_for("/api/search?q=clip&ext=bin&min_size=4000").await, (StatusCode::OK, vec!["big clip.bin".to_string()]));
        assert_eq!(search_for("/api/search?q=clip&ext=pdf").await, (StatusCode::OK, Vec::new()));
        assert_eq!(search_for("/api/search?q=clip&ext=a/b").await.0, StatusCode::BAD_REQUEST);
        assert_eq!(search_for("/api/search?q=clip%20ext:").await.0, StatusCode::BAD_REQUEST);
        assert_eq!(search_for("/api/search?q=clip%20size:100MB").await.0, StatusCode::BAD_REQUEST);
        assert_eq!(search_for("/api/search?q=clip&min_size=10&max_size=5").await.0, StatusCode::BAD_REQUEST);

        let readonly_app = router(Arc::new(new_state(root.clone(), root.parent().unwrap().join("data"), true, false, false, false, crate::update::UpdateConfig::default()).unwrap()));
        let response = readonly_app.oneshot(Request::builder().method("POST")
            .uri("/api/folder-appearance").header("cookie", &cookie).header("x-ownnas", "1")
            .header("content-type", "application/json")
            .body(Body::from(json!({"paths":["Projects"],"color":"","icon":"folder"}).to_string())).unwrap()).await.unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN);

        files::create_file(&root, "", "Document", "docx").unwrap();
        let response = app.clone().oneshot(Request::builder()
            .uri("/api/docx?path=Document.docx").body(Body::empty()).unwrap()).await.unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        let response = app.clone().oneshot(Request::builder()
            .uri("/api/docx?path=Document.docx").header("cookie", &cookie)
            .body(Body::empty()).unwrap()).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let hash = response.headers().get("x-docx-hash").unwrap().to_str().unwrap().to_string();
        let bytes = body_bytes(response).await;
        // Blank document compressed bytes remain unchanged when saved back.
        let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut encoded = String::new();
        for chunk in bytes.chunks(3) {
            let value = ((chunk[0] as u32) << 16) | ((chunk.get(1).copied().unwrap_or(0) as u32) << 8) | chunk.get(2).copied().unwrap_or(0) as u32;
            encoded.push(alphabet[((value >> 18) & 63) as usize] as char);
            encoded.push(alphabet[((value >> 12) & 63) as usize] as char);
            encoded.push(if chunk.len() > 1 { alphabet[((value >> 6) & 63) as usize] as char } else { '=' });
            encoded.push(if chunk.len() > 2 { alphabet[(value & 63) as usize] as char } else { '=' });
        }
        let payload = json!({"path": "Document.docx", "data": encoded, "expected_hash": hash}).to_string();
        let response = app.clone().oneshot(Request::builder().method("POST")
            .uri("/api/write-docx").header("cookie", &cookie).header("content-type", "application/json")
            .body(Body::from(payload.clone())).unwrap()).await.unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        let response = app.clone().oneshot(Request::builder().method("POST")
            .uri("/api/write-docx").header("cookie", &cookie).header("x-ownnas", "1")
            .header("content-type", "application/json").body(Body::from(payload)).unwrap()).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(std::fs::read(root.join("Document.docx")).unwrap(), bytes);

        files::create_file(&root, "", "Notes", "odt").unwrap();
        let response = app.clone().oneshot(Request::builder()
            .uri("/api/odt?path=Notes.odt").body(Body::empty()).unwrap()).await.unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        let response = app.clone().oneshot(Request::builder()
            .uri("/api/odt?path=Notes.odt").header("cookie", &cookie)
            .body(Body::empty()).unwrap()).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert!(response.headers().get("x-odt-hash").is_some());
        assert!(String::from_utf8_lossy(&body_bytes(response).await).starts_with("PK"));

        let escaped = Request::builder()
            .uri("/api/raw?path=../ownnas.db")
            .header("cookie", &cookie)
            .body(Body::empty())
            .unwrap();
        let response = app.clone().oneshot(escaped).await.unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN);

        let raw = Request::builder()
            .uri("/api/raw?path=hello.txt")
            .header("cookie", &cookie)
            .body(Body::empty())
            .unwrap();
        let response = app.oneshot(raw).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(body_bytes(response).await, b"hello ownnas");
        let _ = std::fs::remove_dir_all(root.parent().unwrap());
    }

    #[test]
    fn parses_ranges() {
        match range_request(Some("bytes=0-10"), 100) {
            RangeReq::Partial(span) => {
                assert_eq!(span.start, 0);
                assert_eq!(span.len, 11);
            }
            _ => panic!("expected partial"),
        }
        match range_request(Some("bytes=90-"), 100) {
            RangeReq::Partial(span) => {
                assert_eq!(span.start, 90);
                assert_eq!(span.len, 10);
            }
            _ => panic!("expected partial"),
        }
        match range_request(Some("bytes=-10"), 100) {
            RangeReq::Partial(span) => {
                assert_eq!(span.start, 90);
                assert_eq!(span.len, 10);
            }
            _ => panic!("expected suffix"),
        }
        assert!(matches!(
            range_request(Some("bytes=100-"), 100),
            RangeReq::Unsatisfiable
        ));
    }

    /// The Gallery passes its workspace with each lookup, and the server answers from inside it.
    #[tokio::test]
    async fn gallery_lookups_answer_from_the_workspace_asked_for() {
        let (root, data) = scratch();
        let state = Arc::new(new_state(root, data, false, false, false, false, crate::update::UpdateConfig::default()).unwrap());
        let (work, home) = {
            let conn = state.db.lock().unwrap();
            db::create_user(&conn, "ada", "longenough").unwrap();
            let mut people = crate::smart::PeopleIndex::load(&conn).unwrap();
            for path in ["Work/1.jpg", "Work/2.jpg", "Home/3.jpg", "Loose/4.jpg"] {
                conn.execute(
                    "INSERT INTO media_index(path, kind, size, mtime, taken_at, date_source, indexed_at) VALUES(?1, 'image', 10, 20, 30, 'exif', 1)",
                    [path],
                )
                .unwrap();
                let item = crate::smart::Pending { path: path.into(), kind: "image".into(), size: 10, mtime: 20 };
                let face = crate::smart::FoundFace { x: 0.1, y: 0.1, w: 0.2, h: 0.2, score: 0.9, vector: vec![1.0, 0.0, 0.0, 0.0] };
                crate::smart::store_faces(&conn, &item, &[face], &mut people).unwrap();
            }
            (crate::workspaces::create(&conn, "Work", &["Work".into()]).unwrap(), crate::workspaces::create(&conn, "Home", &["Home".into()]).unwrap())
        };
        let app = router(state);
        let login = Request::builder()
            .method("POST")
            .uri("/api/login")
            .header("content-type", "application/json")
            .header("x-ownnas", "1")
            .body(Body::from(r#"{"username":"ada","password":"longenough"}"#))
            .unwrap();
        let response = app.clone().oneshot(login).await.unwrap();
        let cookie = response.headers()[header::SET_COOKIE].to_str().unwrap().split(';').next().unwrap().to_string();
        let get = |uri: String| {
            let app = app.clone();
            let cookie = cookie.clone();
            async move {
                let response = app.oneshot(Request::builder().uri(uri).header("cookie", cookie).body(Body::empty()).unwrap()).await.unwrap();
                let status = response.status();
                (status, serde_json::from_slice::<serde_json::Value>(&body_bytes(response).await).unwrap_or_default())
            }
        };
        let photos_of = |data: &serde_json::Value| -> Vec<String> {
            let mut paths: Vec<String> = data["items"].as_array().unwrap().iter().map(|item| item["path"].as_str().unwrap().to_string()).collect();
            paths.sort();
            paths
        };

        let (_, every) = get("/api/people".into()).await;
        assert_eq!(every["people"][0]["photos"], 4);
        let person = every["people"][0]["id"].as_i64().unwrap();
        let (_, in_work) = get(format!("/api/people?workspace={work}")).await;
        assert_eq!(in_work["people"][0]["photos"], 2, "counted inside the workspace");
        let (_, photos) = get(format!("/api/people/photos?id={person}&workspace={work}")).await;
        assert_eq!(photos_of(&photos), ["Work/1.jpg", "Work/2.jpg"]);
        let (_, photos) = get(format!("/api/people/photos?id={person}&workspace={home}")).await;
        assert_eq!(photos_of(&photos), ["Home/3.jpg"]);
        let (_, photos) = get(format!("/api/people/photos?id={person}&workspace={}", crate::workspaces::UNSORTED)).await;
        assert_eq!(photos_of(&photos), ["Loose/4.jpg"], "Not in any workspace");
        let (_, photos) = get(format!("/api/people/photos?id={person}")).await;
        assert_eq!(photos_of(&photos).len(), 4, "no workspace: the whole library");
        let (_, timeline) = get(format!("/api/gallery/timeline?workspace={home}")).await;
        assert_eq!(photos_of(&timeline), ["Home/3.jpg"]);
        let (status, _) = get("/api/people?workspace=999".into()).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "a workspace that is gone is not every photo");
    }

    /// Folder descriptions written in New folder and later, found by search, shown in the
    /// folder, and Ask answering by words (no model in tests), within what an account may see.
    #[tokio::test]
    async fn agent_key_scopes_are_chosen_changed_and_take_effect_at_once() {
        let (root, data) = scratch();
        let state = Arc::new(new_state(root.clone(), data, false, false, false, false, crate::update::UpdateConfig::default()).unwrap());
        {
            let conn = state.db.lock().unwrap();
            db::create_user(&conn, "ada", "longenough").unwrap();
            db::create_user(&conn, "bo", "longenough2").unwrap();
        }
        let app = router(state.clone());
        std::fs::create_dir_all(root.join("Docs")).unwrap();
        std::fs::write(root.join("Docs/plan.txt"), "the plan").unwrap();
        let sign_in = |username: &'static str, password: &'static str| {
            let app = app.clone();
            async move {
                let login = Request::builder().method("POST").uri("/api/login").header("content-type", "application/json").header("x-ownnas", "1")
                    .body(Body::from(json!({ "username": username, "password": password }).to_string())).unwrap();
                let response = app.oneshot(login).await.unwrap();
                response.headers()[header::SET_COOKIE].to_str().unwrap().split(';').next().unwrap().to_string()
            }
        };
        let ada = sign_in("ada", "longenough").await;
        let bo = sign_in("bo", "longenough2").await;
        let call = |cookie: &str, uri: &'static str, body: Option<serde_json::Value>| {
            let request = Request::builder().method(if body.is_some() { "POST" } else { "GET" }).uri(uri).header("cookie", cookie).header("x-ownnas", "1").header("content-type", "application/json");
            let response = app.clone().oneshot(request.body(body.map_or_else(Body::empty, |body| Body::from(body.to_string()))).unwrap());
            async move {
                let response = response.await.unwrap();
                let status = response.status();
                (status, serde_json::from_slice::<serde_json::Value>(&body_bytes(response).await).unwrap_or_default())
            }
        };
        let mcp = |token: String, method: &'static str, params: serde_json::Value| {
            let request = Request::builder().method("POST").uri("/mcp").header("authorization", format!("Bearer {token}")).header("content-type", "application/json")
                .body(Body::from(json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }).to_string())).unwrap();
            let response = app.clone().oneshot(request);
            async move { serde_json::from_slice::<serde_json::Value>(&body_bytes(response.await.unwrap()).await).unwrap() }
        };
        let tool_names = |token: String| {
            let listed = mcp(token, "tools/list", json!({}));
            async move { listed.await["result"]["tools"].as_array().unwrap().iter().map(|tool| tool["name"].as_str().unwrap().to_string()).collect::<Vec<_>>() }
        };
        let use_tool = |token: String, name: &'static str, arguments: serde_json::Value| {
            let reply = mcp(token, "tools/call", json!({ "name": name, "arguments": arguments }));
            async move { reply.await["result"].clone() }
        };

        // Made with Files only: file tools, nothing of the journal.
        let (status, made) = call(&ada, "/api/agent-keys", Some(json!({ "name": "files", "scopes": { "files": true }, "folders": ["Docs"] }))).await;
        assert_eq!(status, StatusCode::OK, "{made}");
        let (files_id, files_token) = (made["id"].as_i64().unwrap(), made["token"].as_str().unwrap().to_string());
        let names = tool_names(files_token.clone()).await;
        assert!(names.contains(&"read_text".to_string()) && !names.iter().any(|name| name.starts_with("journal_")), "{names:?}");
        assert_eq!(use_tool(files_token.clone(), "read_text", json!({ "path": "Docs/plan.txt" })).await["isError"], false);

        // Made with the Journal only: given its folder, made for it, and no file tools.
        let (status, made) = call(&ada, "/api/agent-keys", Some(json!({ "name": "journal", "scopes": { "journal": true }, "folders": ["Docs"] }))).await;
        assert_eq!(status, StatusCode::OK, "{made}");
        let journal_token = made["token"].as_str().unwrap().to_string();
        let names = tool_names(journal_token.clone()).await;
        assert!(names.contains(&"journal_log".to_string()) && !names.contains(&"read_text".to_string()), "{names:?}");
        let refused = use_tool(journal_token.clone(), "read_text", json!({ "path": "Docs/plan.txt" })).await;
        assert_eq!(refused["isError"], true, "{refused}");
        let (_, listed) = call(&ada, "/api/agent-keys", None).await;
        let journal_key = listed["keys"].as_array().unwrap().iter().find(|key| key["name"] == "journal").unwrap().clone();
        assert_eq!(journal_key["scopes"], json!({ "files": false, "journal": true, "organise": false, "write": false }));
        assert_eq!(journal_key["folders"], json!(["Journal"]), "its folders are of no use without Files");
        assert!(root.join("Journal").is_dir());

        // Nothing at all, or organising without the files, is refused.
        let (status, _) = call(&ada, "/api/agent-keys", Some(json!({ "name": "none", "scopes": {}, "folders": ["Docs"] }))).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        let (status, _) = call(&ada, "/api/agent-keys", Some(json!({ "name": "odd", "scopes": { "journal": true, "organise": true }, "folders": ["Docs"] }))).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);

        // Changing a key is for administrators, who make and manage keys.
        let (status, _) = call(&bo, "/api/agent-keys/scopes", Some(json!({ "id": files_id, "files": true, "journal": true }))).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        let (status, _) = call(&ada, "/api/agent-keys/scopes", Some(json!({ "id": 9999, "files": true }))).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let (status, _) = call(&ada, "/api/agent-keys/scopes", Some(json!({ "id": files_id }))).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "it keeps at least Files or the Journal");

        // Given the journal later: the same secret now has its tools, and its folder.
        let (status, _) = call(&ada, "/api/agent-keys/scopes", Some(json!({ "id": files_id, "files": true, "journal": true }))).await;
        assert_eq!(status, StatusCode::OK);
        assert!(tool_names(files_token.clone()).await.contains(&"journal_log".to_string()));
        let logged = use_tool(files_token.clone(), "journal_log", json!({ "text": "Read the plan." })).await;
        assert_eq!(logged["isError"], false, "{logged}");
        let (_, listed) = call(&ada, "/api/agent-keys", None).await;
        let files_key = listed["keys"].as_array().unwrap().iter().find(|key| key["id"] == files_id).unwrap().clone();
        assert_eq!(files_key["folders"], json!(["Docs", "Journal"]));

        // Taken away again: refused from the very next request, and its folder goes with it.
        let (status, _) = call(&ada, "/api/agent-keys/scopes", Some(json!({ "id": files_id, "files": true, "journal": false }))).await;
        assert_eq!(status, StatusCode::OK);
        assert!(!tool_names(files_token.clone()).await.iter().any(|name| name.starts_with("journal_")));
        let refused = use_tool(files_token.clone(), "journal_log", json!({ "text": "Again." })).await;
        assert_eq!(refused["isError"], true, "{refused}");
        assert!(refused["content"][0]["text"].as_str().unwrap().contains("journal"), "{refused}");
        let (_, listed) = call(&ada, "/api/agent-keys", None).await;
        let files_key = listed["keys"].as_array().unwrap().iter().find(|key| key["id"] == files_id).unwrap().clone();
        assert_eq!(files_key["folders"], json!(["Docs"]));

        // Files taken away, the journal given: file tools are refused, the journal works.
        let (status, _) = call(&ada, "/api/agent-keys/scopes", Some(json!({ "id": files_id, "files": false, "journal": true }))).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(use_tool(files_token.clone(), "read_text", json!({ "path": "Docs/plan.txt" })).await["isError"], true);
        let resource = mcp(files_token.clone(), "resources/read", json!({ "uri": "ownnas:///Docs/plan.txt" })).await;
        assert!(resource.get("error").is_some(), "{resource}");

        // Organising given later, writing with it: its tools come, the secret stays.
        let (status, _) = call(&ada, "/api/agent-keys/scopes", Some(json!({ "id": files_id, "files": true, "journal": true, "write": true }))).await;
        assert_eq!(status, StatusCode::OK);
        let names = tool_names(files_token.clone()).await;
        assert!(names.contains(&"rename".to_string()) && names.contains(&"write_file".to_string()), "{names:?}");
        let (_, listed) = call(&ada, "/api/agent-keys", None).await;
        let files_key = listed["keys"].as_array().unwrap().iter().find(|key| key["id"] == files_id).unwrap().clone();
        assert_eq!(files_key["scopes"], json!({ "files": true, "journal": true, "organise": true, "write": true }), "writing comes with organising");
        assert_eq!(files_key["level"], "write");
    }

    #[tokio::test]
    async fn the_wiki_shows_the_journal_to_those_who_may_see_it() {
        let (root, data) = scratch();
        let state = Arc::new(new_state(root.clone(), data, false, false, false, false, crate::update::UpdateConfig::default()).unwrap());
        for folder in ["Journal/ABOX", "Journal/Private", "Journal/Log/2026", "Other"] {
            std::fs::create_dir_all(root.join(folder)).unwrap();
        }
        std::fs::write(root.join("Journal/ABOX/Kamery.md"), "---\nkind: project\nstatus: active\nlabels: [CCTV]\n---\n\n# Kamery\n\n## Summary\n\nCameras at the washes, see [[Panele]], [[Nowhere]] and [[Private/Keys]].\n").unwrap();
        std::fs::write(root.join("Journal/ABOX/Panele.md"), "# Panele\n\nPanels, with [[ABOX/Kamery|cameras]].\n").unwrap();
        std::fs::write(root.join("Journal/Private/Keys.md"), "# Keys\n\nHidden words about [[ABOX/Kamery]].\n").unwrap();
        std::fs::write(root.join("Journal/Log/2026/2026-12-25.md"), "# Friday\n\n## 10:00 · bot\n\nLooked at them.\n\nTopics: [[ABOX/Kamery]]\n").unwrap();
        std::fs::write(root.join("Other/outside.md"), "# Outside\n").unwrap();
        {
            let mut conn = state.db.lock().unwrap();
            db::create_user(&conn, "ada", "longenough").unwrap();
            db::create_user(&conn, "bo", "longenough").unwrap();
            db::set_user_folders(&mut conn, "bo", Some(&[db::UserFolder { path: "Journal/ABOX".into(), read_only: true }])).unwrap();
            db::log_event(&conn, None, "agent: Claude", "agent-journal", "Journal/ABOX/Panele.md").unwrap();
        }
        let app = router(state.clone());
        let sign_in = |name: &'static str| {
            let app = app.clone();
            async move {
                let login = Request::builder().method("POST").uri("/api/login").header("content-type", "application/json").header("x-ownnas", "1")
                    .body(Body::from(json!({ "username": name, "password": "longenough" }).to_string())).unwrap();
                let response = app.oneshot(login).await.unwrap();
                response.headers()[header::SET_COOKIE].to_str().unwrap().split(';').next().unwrap().to_string()
            }
        };
        let (ada, bo) = (sign_in("ada").await, sign_in("bo").await);
        let call = |cookie: &str, uri: &str, body: Option<serde_json::Value>| {
            let request = Request::builder().method(if body.is_some() { "POST" } else { "GET" }).uri(uri).header("cookie", cookie).header("x-ownnas", "1").header("content-type", "application/json");
            let answer = app.clone().oneshot(request.body(body.map_or_else(Body::empty, |body| Body::from(body.to_string()))).unwrap());
            async move {
                let response = answer.await.unwrap();
                (response.status(), serde_json::from_slice::<serde_json::Value>(&body_bytes(response).await).unwrap_or_default())
            }
        };
        let topics = |list: &serde_json::Value| {
            let mut topics: Vec<String> = list["pages"].as_array().unwrap().iter().map(|page| page["topic"].as_str().unwrap().to_string()).collect();
            topics.sort();
            topics
        };

        let (_, all) = call(&ada, "/api/wiki", None).await;
        assert_eq!(topics(&all), ["ABOX/Kamery", "ABOX/Panele", "Private/Keys"]);
        assert_eq!(all["days"], json!(["2026-12-25"]));
        let named = |topic: &str| all["pages"].as_array().unwrap().iter().find(|page| page["topic"] == topic).unwrap().clone();
        assert_eq!((named("ABOX/Kamery")["linkedFrom"].clone(), named("ABOX/Kamery")["kind"].clone()), (json!(2), json!("project")), "the log is not counted");
        assert_eq!(named("ABOX/Panele")["by"], "Claude");
        assert!(named("ABOX/Kamery")["by"].is_null(), "nobody known");

        let (_, page) = call(&ada, "/api/wiki/page?topic=ABOX%2FKamery", None).await;
        assert_eq!(page["links"], json!({ "Panele": "ABOX/Panele", "Nowhere": null, "Private/Keys": "Private/Keys" }));
        assert_eq!(page["linkedFrom"], json!([{ "title": "Keys", "topic": "Private/Keys" }, { "title": "Panele", "topic": "ABOX/Panele" }]));
        assert_eq!(page["days"], json!(["2026-12-25"]));
        assert_eq!(call(&ada, "/api/wiki/page?topic=2026-12-25", None).await.1["log"], true);
        for outside in ["Nowhere", "..%2FOther%2Foutside", "%2Fetc%2Fpasswd", ""] {
            assert_eq!(call(&ada, &format!("/api/wiki/page?topic={outside}"), None).await.0, StatusCode::NOT_FOUND, "{outside}");
        }
        let (_, found) = call(&ada, "/api/wiki/search?q=hidden", None).await;
        assert_eq!(found["found"][0]["topic"], "Private/Keys");

        // An account kept to one area sees nothing of the others, not even that they link to it.
        let (_, list) = call(&bo, "/api/wiki", None).await;
        assert_eq!((topics(&list), list["days"].clone()), (vec!["ABOX/Kamery".to_string(), "ABOX/Panele".to_string()], json!([])));
        let (_, page) = call(&bo, "/api/wiki/page?topic=ABOX%2FKamery", None).await;
        assert_eq!((page["linkedFrom"].as_array().unwrap().len(), page["days"].clone()), (1, json!([])));
        assert!(page["links"]["Private/Keys"].is_null());
        assert_eq!(call(&bo, "/api/wiki/page?topic=Private%2FKeys", None).await.0, StatusCode::NOT_FOUND);
        assert_eq!(call(&bo, "/api/wiki/search?q=hidden", None).await.1["found"], json!([]));
        assert_eq!(call(&bo, "/api/wiki", Some(json!({ "topic": "ABOX/New" }))).await.0, StatusCode::FORBIDDEN);
        assert_eq!(call(&bo, "/api/wiki", Some(json!({ "topic": "Private/New" }))).await.0, StatusCode::NOT_FOUND);
        assert!(!root.join("Journal/ABOX/New.md").exists() && !root.join("Journal/Private/New.md").exists());

        // Starting a page, in a new area too; never over one that is there, nor outside.
        let (status, made) = call(&ada, "/api/wiki", Some(json!({ "topic": "Projects/Garden" }))).await;
        assert_eq!((status, made["path"].as_str()), (StatusCode::OK, Some("Journal/Projects/Garden.md")));
        assert!(std::fs::read_to_string(root.join("Journal/Projects/Garden.md")).unwrap().starts_with("---\nkind: project\nstatus: active\n"));
        assert_eq!(call(&ada, "/api/wiki/page?topic=Garden", None).await.1["by"], "ada");
        let before = std::fs::read(root.join("Journal/ABOX/Kamery.md")).unwrap();
        assert_eq!(call(&ada, "/api/wiki", Some(json!({ "topic": "ABOX/Kamery" }))).await.0, StatusCode::CONFLICT);
        assert_eq!(std::fs::read(root.join("Journal/ABOX/Kamery.md")).unwrap(), before);
        for bad in ["", "../Other/x", "Log/2026/x", "a/b/c/d/e"] {
            assert_eq!(call(&ada, "/api/wiki", Some(json!({ "topic": bad }))).await.0, StatusCode::BAD_REQUEST, "{bad}");
        }
        assert_eq!(app.clone().oneshot(Request::builder().uri("/api/wiki").body(Body::empty()).unwrap()).await.unwrap().status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn agents_keep_the_wiki_without_losing_or_repeating_anything() {
        let (root, data) = scratch();
        let state = Arc::new(new_state(root.clone(), data, false, false, false, false, crate::update::UpdateConfig::default()).unwrap());
        for folder in ["Journal/ABOX", "Journal/Private", "Journal/Log/2026"] {
            std::fs::create_dir_all(root.join(folder)).unwrap();
        }
        let old = "---\nkind: project\nstatus: paused\nlabels: [cctv]\n---\n\n# Kamery\n\n## Summary\n\nCameras, see [[Panele]] and [[Nowhere]].\n\n## Progress\n\n- a\n- b\n";
        std::fs::write(root.join("Journal/ABOX/Kamery.md"), old).unwrap();
        std::fs::write(root.join("Journal/ABOX/Panele.md"), "# Panele sterujące\n\nPanels for [[ABOX/Kamery]].\n").unwrap();
        std::fs::write(root.join("Journal/Private/Keys.md"), "# Keys\n\nOf [[ABOX/Kamery]].\n").unwrap();
        std::fs::write(root.join("Journal/Log/2026/2026-12-25.md"), "# Friday\n\n## 10:00 · bot\n\nLooked.\n\nTopics: [[ABOX/Kamery]]\n").unwrap();
        let (token, asking) = {
            let mut conn = state.db.lock().unwrap();
            db::create_user(&conn, "ada", "longenough").unwrap();
            let ada: i64 = conn.query_row("SELECT id FROM users WHERE username = 'ada'", [], |row| row.get(0)).unwrap();
            let mut make = |name: &str, asks: bool| crate::agent_keys::create(&mut conn, &root, ada, name, "journal", asks, &["Journal".to_string()], None, chrono::Utc::now().timestamp()).unwrap().1;
            (make("bot", false), make("careful", true))
        };
        let app = router(state.clone());
        let tool = |token: &str, name: &str, arguments: serde_json::Value| {
            let body = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": name, "arguments": arguments } });
            let request = Request::builder().method("POST").uri("/mcp").header("authorization", format!("Bearer {token}")).header("content-type", "application/json").header("accept", "application/json, text/event-stream").body(Body::from(body.to_string())).unwrap();
            let answer = app.clone().oneshot(request);
            async move {
                let reply: serde_json::Value = serde_json::from_slice(&body_bytes(answer.await.unwrap()).await).unwrap();
                let result = &reply["result"];
                let text = result["content"][0]["text"].as_str().unwrap_or_default().to_string();
                let about = serde_json::from_str::<serde_json::Value>(&text).unwrap_or(json!(text));
                (result["isError"] == true, about, result["content"][1]["text"].as_str().unwrap_or_default().to_string())
            }
        };
        let kamery = || std::fs::read_to_string(root.join("Journal/ABOX/Kamery.md")).unwrap();

        // A page comes with what it is connected to, by its topic or only its name.
        let (error, about, text) = tool(&token, "journal_read", json!({ "topic": "kamery" })).await;
        assert!(!error, "{about}");
        assert_eq!((about["topic"].as_str(), text.as_str()), (Some("ABOX/Kamery"), old));
        assert_eq!(about["links"], json!({ "Panele": "ABOX/Panele", "Nowhere": null }));
        assert_eq!((about["linkedFrom"].clone(), about["days"].clone()), (json!(["Private/Keys", "ABOX/Panele"]), json!(["2026-12-25"])));
        let version = about["version"].as_str().unwrap().to_string();
        let (error, day, _) = tool(&token, "journal_read", json!({ "topic": "2026-12-25" })).await;
        assert!(!error && day["version"].is_null(), "{day}");
        assert!(tool(&token, "journal_read", json!({ "topic": "../secret" })).await.0);

        // Rewriting needs the version read, and refuses one the page has moved on from.
        let new = "# Kamery\n\n## Summary\n\nCameras at the washes, see [[Panele]].\n";
        let (error, why, _) = tool(&token, "journal_rewrite", json!({ "topic": "ABOX/Kamery", "text": new })).await;
        assert!(error && why.as_str().unwrap().contains("journal_read"), "{why}");
        let (_, added, _) = tool(&token, "journal_remember", json!({ "topic": "abox/kamery", "section": "Progress", "text": "c" })).await;
        assert_eq!(added["topic"], "ABOX/Kamery", "other letters, the same page");
        for token in [&token, &asking] {
            let (error, why, _) = tool(token, "journal_rewrite", json!({ "topic": "ABOX/Kamery", "text": new, "version": version })).await;
            assert!(error && why.as_str().unwrap().contains("changed since"), "{why}");
        }
        let before = kamery();
        assert!(before.contains("- b\n") && before.contains("): c\n"), "{before}");
        // With the version the last change gave, it is written, and says what is gone.
        let (error, made, _) = tool(&token, "journal_rewrite", json!({ "topic": "ABOX/Kamery", "text": new, "version": added["version"] })).await;
        assert!(!error, "{made}");
        assert_eq!(made["sectionsGone"], json!(["Progress"]));
        let after = kamery();
        assert!(after.starts_with("---\nkind: project\nstatus: paused\nlabels: [cctv]\nupdated: ") && after.ends_with(new), "{after}");
        let change: i64 = state.db.lock().unwrap().query_row("SELECT max(id) FROM agent_changes WHERE tool = 'journal_rewrite'", [], |row| row.get(0)).unwrap();
        crate::mcp_organise::undo(&state, change, "ada").await.unwrap();
        assert_eq!(kamery(), before, "undone, it says all it said");

        // A second page of the same name is refused, for a key that asks first too, unless meant.
        for (token, name) in [(&token, "journal_remember"), (&token, "journal_rewrite"), (&asking, "journal_remember")] {
            let (error, why, _) = tool(token, name, json!({ "topic": "Projects/Panele sterujace", "section": "Summary", "text": "Again" })).await;
            assert!(error && why.as_str().unwrap().contains("\"ABOX/Panele\""), "{why}");
        }
        assert!(!root.join("Journal/Projects").exists());
        assert_eq!(state.db.lock().unwrap().query_row("SELECT count(*) FROM agent_changes WHERE status = 'pending'", [], |row| row.get::<_, i64>(0)).unwrap(), 0);
        let (error, made, _) = tool(&token, "journal_remember", json!({ "topic": "Projects/Panele", "section": "Summary", "text": "Solar", "new": true })).await;
        assert!(!error && made["created"] == true && made["similar"] == json!(["ABOX/Panele"]), "{made}");
        let (_, made, _) = tool(&token, "journal_rewrite", json!({ "topic": "Projects/Garden", "text": "Roses." })).await;
        assert!(made["created"] == true && made["similar"].is_null(), "{made}");

        // Searching by words works as ever where nothing is read by meaning.
        let (error, found, _) = tool(&token, "journal_recall", json!({ "query": "roses" })).await;
        assert!(!error, "{found}");
        assert_eq!((found["found"].as_array().unwrap().len(), found["found"][0]["topic"].as_str()), (1, Some("Projects/Garden")));
    }

    #[tokio::test]
    async fn links_in_the_wiki_follow_pages_that_move() {
        let (root, data) = scratch();
        let state = Arc::new(new_state(root.clone(), data, false, false, false, false, crate::update::UpdateConfig::default()).unwrap());
        for folder in ["Journal/ABOX", "Journal/Projects", "Journal/Private", "Journal/Log/2026"] {
            std::fs::create_dir_all(root.join(folder)).unwrap();
        }
        let write = |path: &str, text: &str| std::fs::write(root.join("Journal").join(path), text).unwrap();
        let read = |path: &str| std::fs::read_to_string(root.join("Journal").join(path)).unwrap();
        write("ABOX/DisplayLED.md", "---\nkind: project\n---\n\n# DisplayLED\n\nPanels, with [[Kamery]].\n");
        write("ABOX/Kamery.md", "---\nsite: \"[[ABOX/DisplayLED]]\"\n---\n\n# Kamery\n\nSee [[DisplayLED|the panels]] and [[ABOX/DisplayLED#Wiring]].\n");
        write("Projects/DisplayLED.md", "# DisplayLED\n\nThe app, for [[ABOX/DisplayLED]].\n");
        write("Private/Keys.md", "# Keys\n\nOf [[ABOX/DisplayLED]].\n");
        let day = "# Friday\n\n## 10:00 \u{b7} bot\n\nLooked.\n\nTopics: [[ABOX/DisplayLED]]\n";
        write("Log/2026/2026-12-25.md", day);
        let (token, asking) = {
            let mut conn = state.db.lock().unwrap();
            db::create_user(&conn, "ada", "longenough").unwrap();
            db::create_user(&conn, "bo", "longenough").unwrap();
            db::set_user_folders(&mut conn, "bo", Some(&[db::UserFolder { path: "Journal/ABOX".into(), read_only: false }])).unwrap();
            let ada: i64 = conn.query_row("SELECT id FROM users WHERE username = 'ada'", [], |row| row.get(0)).unwrap();
            let mut make = |name: &str, asks: bool| crate::agent_keys::create(&mut conn, &root, ada, name, "journal", asks, &["Journal".to_string()], None, chrono::Utc::now().timestamp()).unwrap().1;
            (make("bot", false), make("careful", true))
        };
        let app = router(state.clone());
        let send = |cookie: String, uri: &str, body: serde_json::Value| {
            let request = Request::builder().method("POST").uri(uri).header("cookie", cookie).header("x-ownnas", "1").header("content-type", "application/json").body(Body::from(body.to_string())).unwrap();
            let answer = app.clone().oneshot(request);
            async move {
                let response = answer.await.unwrap();
                let cookie = response.headers().get(header::SET_COOKIE).map(|value| value.to_str().unwrap().split(';').next().unwrap().to_string()).unwrap_or_default();
                (response.status(), serde_json::from_slice::<serde_json::Value>(&body_bytes(response).await).unwrap_or_default(), cookie)
            }
        };
        let ada = send(String::new(), "/api/login", json!({ "username": "ada", "password": "longenough" })).await.2;
        let bo = send(String::new(), "/api/login", json!({ "username": "bo", "password": "longenough" })).await.2;
        let tool = |token: &str, name: &str, arguments: serde_json::Value| {
            let body = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": name, "arguments": arguments } });
            let request = Request::builder().method("POST").uri("/mcp").header("authorization", format!("Bearer {token}")).header("content-type", "application/json").header("accept", "application/json, text/event-stream").body(Body::from(body.to_string())).unwrap();
            let answer = app.clone().oneshot(request);
            async move {
                let reply: serde_json::Value = serde_json::from_slice(&body_bytes(answer.await.unwrap()).await).unwrap();
                let text = reply["result"]["content"][0]["text"].as_str().unwrap_or_default().to_string();
                (reply["result"]["isError"] == true, serde_json::from_str::<serde_json::Value>(&text).unwrap_or(json!(text)))
            }
        };
        let last = || state.db.lock().unwrap().query_row("SELECT max(id) FROM agent_changes", [], |row| row.get::<_, i64>(0)).unwrap();

        // In the web app: the heading and every link follow, the log's too, in a new area.
        let (status, moved, _) = send(ada.clone(), "/api/wiki/move", json!({ "topic": "ABOX/DisplayLED", "to": "Screens/Panele LED" })).await;
        assert_eq!((status, moved["topic"].as_str(), moved["links"].as_i64()), (StatusCode::OK, Some("Screens/Panele LED"), Some(4)), "{moved}");
        assert!(!root.join("Journal/ABOX/DisplayLED.md").exists());
        assert_eq!(read("Screens/Panele LED.md"), "---\nkind: project\n---\n\n# Panele LED\n\nPanels, with [[Kamery]].\n");
        assert_eq!(read("ABOX/Kamery.md"), "---\nsite: \"[[Screens/Panele LED]]\"\n---\n\n# Kamery\n\nSee [[Screens/Panele LED|the panels]] and [[Screens/Panele LED#Wiring]].\n");
        assert_eq!(read("Log/2026/2026-12-25.md"), day.replace("ABOX/DisplayLED", "Screens/Panele LED"));
        // Never over another page, nor outside the wiki.
        assert_eq!(send(ada.clone(), "/api/wiki/move", json!({ "topic": "Screens/Panele LED", "to": "Projects/DisplayLED" })).await.0, StatusCode::CONFLICT);
        assert_eq!(send(ada.clone(), "/api/wiki/move", json!({ "topic": "Screens/Panele LED", "to": "../x" })).await.0, StatusCode::BAD_REQUEST);
        assert_eq!(send(ada.clone(), "/api/wiki/move", json!({ "topic": "Nowhere", "to": "Projects/x" })).await.0, StatusCode::NOT_FOUND);
        // Renaming the folder in the file browser counts as well.
        let (status, _, _) = send(ada.clone(), "/api/rename", json!({ "path": "Journal/Screens", "name": "ABOX2" })).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(read("Private/Keys.md"), "# Keys\n\nOf [[ABOX2/Panele LED]].\n");
        let (status, _, _) = send(ada.clone(), "/api/move", json!({ "path": "Journal/ABOX2/Panele LED.md", "dest": "Journal/ABOX" })).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(read("Projects/DisplayLED.md"), "# DisplayLED\n\nThe app, for [[ABOX/Panele LED]].\n");

        // An account kept to one area moves pages there, and changes nothing outside it.
        assert_eq!(send(bo.clone(), "/api/wiki/move", json!({ "topic": "Private/Keys", "to": "ABOX/Keys" })).await.0, StatusCode::NOT_FOUND);
        assert_ne!(send(bo.clone(), "/api/wiki/move", json!({ "topic": "ABOX/Kamery", "to": "Private/Kamery" })).await.0, StatusCode::OK);
        let (status, moved, _) = send(bo.clone(), "/api/wiki/move", json!({ "topic": "ABOX/Panele LED", "to": "ABOX/DisplayLED" })).await;
        assert_eq!((status, moved["links"].as_i64()), (StatusCode::OK, Some(1)));
        assert_eq!(read("Private/Keys.md"), "# Keys\n\nOf [[ABOX/Panele LED]].\n");
        let (_, found) = tool(&token, "journal_check", json!({})).await;
        assert_eq!(found["same"], json!([["ABOX/DisplayLED", "Projects/DisplayLED"]]));
        assert_eq!(found["missing"][0]["link"], "ABOX/Panele LED");
        assert_eq!(found["missing"][0]["on"], json!(["Private/Keys", "Projects/DisplayLED"]));

        // An agent renames a page; undone, its name, heading and links are as they were.
        let before = read("ABOX/Kamery.md");
        let (error, made) = tool(&token, "journal_move", json!({ "topic": "abox/displayled", "new_topic": "ABOX/Screens" })).await;
        assert!(!error && made["linksChangedOn"] == 1, "{made}");
        assert!(read("ABOX/Screens.md").contains("# Screens\n") && read("ABOX/Kamery.md").contains("[[ABOX/Screens|the panels]]"));
        crate::mcp_organise::undo(&state, last(), "ada").await.unwrap();
        assert_eq!(read("ABOX/Kamery.md"), before);
        assert!(read("ABOX/DisplayLED.md").contains("# DisplayLED\n"));

        // Merging: only a page read as it is now goes, and only into one that is there.
        let (error, why) = tool(&token, "journal_move", json!({ "topic": "ABOX/DisplayLED", "new_topic": "Projects/DisplayLED" })).await;
        assert!(error && why.as_str().unwrap().contains("merged: true"), "{why}");
        for token in [&token, &asking] {
            let (error, why) = tool(token, "journal_move", json!({ "topic": "ABOX/DisplayLED", "new_topic": "Projects/DisplayLED", "merged": true, "version": "old" })).await;
            assert!(error && why.as_str().unwrap().contains("journal_read"), "{why}");
        }
        assert!(tool(&token, "journal_move", json!({ "topic": "ABOX/DisplayLED", "new_topic": "Projects/None", "merged": true })).await.0);
        assert!(tool(&token, "journal_move", json!({ "topic": "ABOX/DisplayLED", "new_topic": "Log/x" })).await.0);
        let (_, about) = tool(&token, "journal_read", json!({ "topic": "ABOX/DisplayLED" })).await;
        let merge = json!({ "topic": "ABOX/DisplayLED", "new_topic": "Projects/DisplayLED", "merged": true, "version": about["version"] });
        let (error, made) = tool(&asking, "journal_move", merge.clone()).await;
        assert!(!error && made["status"] == "pending" && root.join("Journal/ABOX/DisplayLED.md").exists(), "{made}");
        let (error, made) = tool(&token, "journal_move", merge).await;
        assert!(!error, "{made}");
        assert!(!root.join("Journal/ABOX/DisplayLED.md").exists());
        assert!(read("ABOX/Kamery.md").contains("[[Projects/DisplayLED#Wiring]]"), "{}", read("ABOX/Kamery.md"));
        crate::mcp_organise::undo(&state, last(), "ada").await.unwrap();
        assert!(read("ABOX/DisplayLED.md").contains("Panels, with"));
        assert_eq!(read("ABOX/Kamery.md"), before);
    }

    #[tokio::test]
    async fn stopping_does_not_wait_for_ever_for_an_open_connection() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let (root, data) = scratch();
        let state = Arc::new(new_state(root.clone(), data, false, false, false, false, crate::update::UpdateConfig::default()).unwrap());
        std::fs::create_dir_all(root.join("Bots")).unwrap();
        let token = {
            let mut conn = state.db.lock().unwrap();
            db::create_user(&conn, "ada", "longenough").unwrap();
            let ada: i64 = conn.query_row("SELECT id FROM users WHERE username = 'ada'", [], |row| row.get(0)).unwrap();
            crate::agent_keys::create(&mut conn, &root, ada, "bot", "read", false, &["Bots".to_string()], None, chrono::Utc::now().timestamp()).unwrap().1
        };
        for held in [false, true] {
            let (ready, bound) = std::sync::mpsc::channel();
            let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
            let serving = state.clone();
            let server = tokio::spawn(async move {
                serve_with_shutdown(serving, "127.0.0.1:0", false, Some(ready), async move {
                    let _ = stopped.await;
                }).await
            });
            let addr = tokio::task::spawn_blocking(move || bound.recv().unwrap().unwrap()).await.unwrap();
            // An agent listening on /mcp, which stays open for as long as it likes.
            let mut agent = None;
            if held {
                let mut socket = tokio::net::TcpStream::connect(addr).await.unwrap();
                socket.write_all(format!("GET /mcp HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer {token}\r\nAccept: text/event-stream\r\n\r\n").as_bytes()).await.unwrap();
                let mut reply = [0u8; 1024];
                let read = socket.read(&mut reply).await.unwrap();
                assert!(String::from_utf8_lossy(&reply[..read]).starts_with("HTTP/1.1 200"), "the agent is listening");
                agent = Some(socket);
            }
            let asked = Instant::now();
            stop.send(()).unwrap();
            let ended = tokio::time::timeout(CLOSING_TIME * 3, server).await;
            assert!(ended.expect("the server never stopped").unwrap().is_ok());
            if held {
                assert!(asked.elapsed() >= CLOSING_TIME, "what is open gets time to finish");
            } else {
                assert!(asked.elapsed() < CLOSING_TIME, "nothing to wait for");
            }
            drop(agent);
        }
    }

    #[tokio::test]
    async fn the_journal_is_a_scope_of_its_own_and_agents_hear_of_changes() {
        let (root, data) = scratch();
        let state = Arc::new(new_state(root.clone(), data, false, false, false, false, crate::update::UpdateConfig::default()).unwrap());
        std::fs::create_dir_all(root.join("Bots")).unwrap();
        // A key from before scopes, at the organise level, for one folder: it has the journal,
        // but not the journal's folder among its folders.
        let (id, token) = {
            let mut conn = state.db.lock().unwrap();
            db::create_user(&conn, "ada", "longenough").unwrap();
            let ada: i64 = conn.query_row("SELECT id FROM users WHERE username = 'ada'", [], |row| row.get(0)).unwrap();
            let made = crate::agent_keys::create(&mut conn, &root, ada, "bot", "organise", false, &["Bots".to_string()], None, chrono::Utc::now().timestamp()).unwrap();
            conn.execute("DELETE FROM agent_key_folders WHERE key_id = ?1 AND path = 'Journal'", [made.0]).unwrap();
            std::fs::remove_dir_all(root.join("Journal")).unwrap();
            made
        };
        let app = router(state.clone());
        let post = |body: serde_json::Value, origin: Option<&'static str>| {
            let mut request = Request::builder().method("POST").uri("/mcp").header("authorization", format!("Bearer {token}")).header("content-type", "application/json");
            if let Some(origin) = origin {
                request = request.header("origin", origin);
            }
            app.clone().oneshot(request.body(Body::from(body.to_string())).unwrap())
        };
        let reply = |method: &'static str, params: serde_json::Value| {
            let response = post(json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }), None);
            async move { serde_json::from_slice::<serde_json::Value>(&body_bytes(response.await.unwrap()).await).unwrap()["result"].clone() }
        };

        let started = reply("initialize", json!({ "protocolVersion": "2025-06-18" })).await;
        assert_eq!(started["capabilities"]["tools"]["listChanged"], true);
        // A notification is accepted, even with an Origin the server does not know: the key decides.
        let notified = post(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }), Some("https://proxy.example")).await.unwrap();
        assert_eq!(notified.status(), StatusCode::ACCEPTED);
        let without_key = app.clone().oneshot(Request::builder().method("POST").uri("/mcp").header("origin", "https://evil.example").header("content-type", "application/json")
            .body(Body::from(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }).to_string())).unwrap()).await.unwrap();
        assert_eq!(without_key.status(), StatusCode::FORBIDDEN, "a web page without a key is still turned away");

        let tools = reply("tools/list", json!({})).await;
        let names: Vec<&str> = tools["tools"].as_array().unwrap().iter().map(|tool| tool["name"].as_str().unwrap()).collect();
        assert!(names.contains(&"journal_log") && names.contains(&"journal_remember"), "{names:?}");
        let logged = reply("tools/call", json!({ "name": "journal_log", "arguments": { "text": "A short test entry." } })).await;
        assert_eq!(logged["isError"], false, "{logged}");
        assert!(root.join("Journal").is_dir(), "made on first use");
        let read = reply("tools/call", json!({ "name": "read_text", "arguments": { "path": "Journal" } })).await;
        assert_eq!(read["isError"], true, "the journal is not one of its folders for the file tools");

        // An agent listening on the event stream hears when its key's tools change.
        let listen = Request::builder().method("GET").uri("/mcp").header("authorization", format!("Bearer {token}")).header("accept", "text/event-stream").body(Body::empty()).unwrap();
        let stream = app.clone().oneshot(listen).await.unwrap();
        assert_eq!(stream.status(), StatusCode::OK);
        assert!(stream.headers()[header::CONTENT_TYPE].to_str().unwrap().starts_with("text/event-stream"));
        let mut frames = stream.into_body().into_data_stream();
        crate::mcp::tools_changed(Some(id + 1000));
        crate::mcp::tools_changed(Some(id));
        let frame = tokio::time::timeout(Duration::from_secs(5), futures_util::StreamExt::next(&mut frames)).await.unwrap().unwrap().unwrap();
        let text = String::from_utf8_lossy(&frame).to_string();
        assert!(text.contains("notifications/tools/list_changed"), "{text}");
        let plain = app.clone().oneshot(Request::builder().method("GET").uri("/mcp").header("authorization", format!("Bearer {token}")).body(Body::empty()).unwrap()).await.unwrap();
        assert_eq!(plain.status(), StatusCode::METHOD_NOT_ALLOWED, "only an event stream is offered on GET");
    }

    #[tokio::test]
    async fn folders_are_described_searched_and_asked_about() {
        let (root, data) = scratch();
        let state = Arc::new(new_state(root.clone(), data, false, false, false, false, crate::update::UpdateConfig::default()).unwrap());
        {
            let conn = state.db.lock().unwrap();
            db::create_user(&conn, "ada", "longenough").unwrap();
            db::create_user(&conn, "bo", "longenough2").unwrap();
        }
        let app = router(state.clone());
        std::fs::create_dir_all(root.join("Firma/Urząd")).unwrap();
        std::fs::create_dir_all(root.join("Firma/Kadry")).unwrap();
        let sign_in = |username: &'static str, password: &'static str| {
            let app = app.clone();
            async move {
                let login = Request::builder().method("POST").uri("/api/login").header("content-type", "application/json").header("x-ownnas", "1")
                    .body(Body::from(json!({ "username": username, "password": password }).to_string())).unwrap();
                let response = app.oneshot(login).await.unwrap();
                response.headers()[header::SET_COOKIE].to_str().unwrap().split(';').next().unwrap().to_string()
            }
        };
        let ada = sign_in("ada", "longenough").await;
        let bo = sign_in("bo", "longenough2").await;
        let send = |cookie: &str, method: &str, uri: &str, body: Option<serde_json::Value>| {
            let mut request = Request::builder().method(method).uri(uri).header("cookie", cookie).header("x-ownnas", "1");
            if body.is_some() {
                request = request.header("content-type", "application/json");
            }
            app.clone().oneshot(request.body(body.map_or_else(Body::empty, |body| Body::from(body.to_string()))).unwrap())
        };
        let call = |cookie: String, method: &'static str, uri: String, body: Option<serde_json::Value>| {
            let response = send(&cookie, method, &uri, body);
            async move {
                let response = response.await.unwrap();
                let status = response.status();
                let bytes = body_bytes(response).await;
                (status, serde_json::from_slice::<serde_json::Value>(&bytes).unwrap_or_default())
            }
        };

        // Described when it is made, and later from its menu.
        let (status, _) = call(ada.clone(), "POST", "/api/mkdir".into(), Some(json!({ "path": "Firma/Urząd", "name": "Myjnie", "description": "Analiza wydawanych pozwoleń na budowę myjni w okresie 2019-2025" }))).await;
        assert_eq!(status, StatusCode::OK);
        let (status, _) = call(ada.clone(), "POST", "/api/folder-note".into(), Some(json!({ "path": "Firma/Kadry", "description": "Umowy o pracę i aneksy" }))).await;
        assert_eq!(status, StatusCode::OK);
        std::fs::create_dir_all(root.join("Firma/Urząd/Myjnie/2021/Wnioski")).unwrap();
        std::fs::write(root.join("Firma/Urząd/Myjnie/2021/Wnioski/pozwolenie-krakow.txt"), "Decyzja").unwrap();
        let (status, _) = call(ada.clone(), "POST", "/api/folder-note".into(), Some(json!({ "path": "", "description": "x" }))).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "not the top of the library");

        // Plain search finds the folder by any part of its description, with it.
        let (status, found) = call(ada.clone(), "GET", "/api/search?q=pozwolen%20myjni".into(), None).await;
        assert_eq!(status, StatusCode::OK, "{found}");
        assert_eq!(found["hits"][0]["path"], "Firma/Urząd/Myjnie");
        assert_eq!(found["hits"][0]["matchedDescription"], true);
        assert!(found["hits"][0]["description"].as_str().unwrap().starts_with("Analiza"));

        // The folder shows its own description; a working folder inside shows the one it belongs to.
        let (_, listing) = call(ada.clone(), "GET", "/api/list?path=Firma%2FUrz%C4%85d%2FMyjnie".into(), None).await;
        assert!(listing["note"]["own"]["description"].as_str().unwrap().contains("myjni"));
        let (_, inner) = call(ada.clone(), "GET", "/api/list?path=Firma%2FUrz%C4%85d%2FMyjnie%2F2021%2FWnioski".into(), None).await;
        assert_eq!(inner["note"]["inherited"]["path"], "Firma/Urząd/Myjnie");
        let (_, parent) = call(ada.clone(), "GET", "/api/list?path=Firma".into(), None).await;
        let kadry = parent["entries"].as_array().unwrap().iter().find(|entry| entry["path"] == "Firma/Kadry").unwrap();
        assert_eq!(kadry["description"], "Umowy o pracę i aneksy", "listed folders carry their descriptions");

        // A suggested draft from what the folder holds.
        let (status, draft) = call(ada.clone(), "GET", "/api/folder-note/suggest?path=Firma%2FUrz%C4%85d%2FMyjnie".into(), None).await;
        assert_eq!(status, StatusCode::OK);
        assert!(draft["draft"].is_string());

        // Ask, by words while the model is off.
        let (status, answer) = call(ada.clone(), "GET", "/api/ask?q=Gdzie%20s%C4%85%20pozwolenia%20na%20myjnie%3F".into(), None).await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        assert_eq!(answer["byMeaning"], false);
        assert_eq!(answer["folders"][0]["path"], "Firma/Urząd/Myjnie");
        let (_, settings) = call(ada.clone(), "GET", "/api/ask/settings".into(), None).await;
        assert_eq!(settings["languages"], json!(["en"]));
        assert_eq!(settings["model"]["id"], "all-minilm-l6-v2");
        let (status, _) = call(bo.clone(), "POST", "/api/ask/settings".into(), Some(json!({ "languages": ["en", "pl", "es"] }))).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "administrators only");
        let (status, settings) = call(ada.clone(), "POST", "/api/ask/settings".into(), Some(json!({ "languages": ["en", "pl", "es", "zz"] }))).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(settings["languages"], json!(["en", "pl", "es"]));
        assert_eq!(settings["model"]["id"], "multilingual-e5-small", "another language needs the multilingual model");

        // Left out of Ask: still searchable by name, not answered.
        let (status, _) = call(ada.clone(), "POST", "/api/folder-note".into(), Some(json!({ "path": "Firma/Urząd/Myjnie", "leaveOut": true }))).await;
        assert_eq!(status, StatusCode::OK);
        let (_, answer) = call(ada.clone(), "GET", "/api/ask?q=pozwolenia%20myjnie".into(), None).await;
        assert!(answer["folders"].as_array().unwrap().is_empty(), "{answer}");
        call(ada.clone(), "POST", "/api/folder-note".into(), Some(json!({ "path": "Firma/Urząd/Myjnie", "leaveOut": false }))).await;

        // Moved, it keeps its description.
        let (status, _) = call(ada.clone(), "POST", "/api/move".into(), Some(json!({ "path": "Firma/Urząd/Myjnie", "dest": "Firma" }))).await;
        assert_eq!(status, StatusCode::OK);
        let (_, note) = call(ada.clone(), "GET", "/api/folder-note?path=Firma%2FMyjnie".into(), None).await;
        assert!(note["own"]["description"].as_str().unwrap().starts_with("Analiza"));

        // An account limited to Kadry, read-only: asks and searches there only, writes nothing.
        let limit = json!({ "username": "bo", "folders": [{ "path": "Firma/Kadry", "readOnly": true }] });
        let (status, _) = call(ada.clone(), "POST", "/api/users/folders".into(), Some(limit)).await;
        assert_eq!(status, StatusCode::OK);
        let (_, answer) = call(bo.clone(), "GET", "/api/ask?q=pozwolenia%20myjnie".into(), None).await;
        assert!(answer["folders"].as_array().unwrap().is_empty(), "{answer}");
        let (_, answer) = call(bo.clone(), "GET", "/api/ask?q=umowy".into(), None).await;
        assert_eq!(answer["folders"][0]["path"], "Firma/Kadry");
        let (_, found) = call(bo.clone(), "GET", "/api/search?q=myjni".into(), None).await;
        assert!(found["hits"].as_array().unwrap().is_empty(), "{found}");
        let (status, _) = call(bo.clone(), "GET", "/api/folder-note?path=Firma%2FMyjnie".into(), None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let (status, _) = call(bo.clone(), "POST", "/api/folder-note".into(), Some(json!({ "path": "Firma/Kadry", "description": "changed" }))).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "read-only there");
        let (_, note) = call(bo.clone(), "GET", "/api/folder-note?path=Firma%2FKadry".into(), None).await;
        assert_eq!(note["canEdit"], false);

        // AI agents: an agent key for Kadry only asks there and lists only its descriptions.
        let token = {
            let mut conn = state.db.lock().unwrap();
            let ada_id: i64 = conn.query_row("SELECT id FROM users WHERE username = 'ada'", [], |row| row.get(0)).unwrap();
            crate::agent_keys::create(&mut conn, &root, ada_id, "helper", "read", false, &["Firma/Kadry".to_string()], None, chrono::Utc::now().timestamp()).unwrap().1
        };
        let tool = |name: &'static str, arguments: serde_json::Value| {
            let request = Request::builder().method("POST").uri("/mcp").header("authorization", format!("Bearer {token}")).header("content-type", "application/json")
                .body(Body::from(json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": name, "arguments": arguments } }).to_string())).unwrap();
            let response = app.clone().oneshot(request);
            async move {
                let bytes = body_bytes(response.await.unwrap()).await;
                let reply: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
                reply["result"]["structuredContent"].clone()
            }
        };
        let answer = tool("ask_folders", json!({ "question": "umowy o pracę" })).await;
        assert_eq!(answer["folders"][0]["path"], "Firma/Kadry", "{answer}");
        let answer = tool("ask_folders", json!({ "question": "pozwolenia myjnie" })).await;
        assert!(answer["folders"].as_array().unwrap().is_empty(), "{answer}");
        let listed = tool("folder_descriptions", json!({})).await;
        assert_eq!(listed["folders"], json!([{ "path": "Firma/Kadry", "description": "Umowy o pracę i aneksy" }]));
    }

    #[tokio::test]
    async fn agent_uploads_have_no_limit_unless_the_key_sets_one() {
        let (root, data) = scratch();
        let state = Arc::new(new_state(root.clone(), data, false, false, false, false, crate::update::UpdateConfig::default()).unwrap());
        let (token, id) = {
            let mut conn = state.db.lock().unwrap();
            db::create_user(&conn, "ada", "longenough").unwrap();
            let ada_id: i64 = conn.query_row("SELECT id FROM users WHERE username = 'ada'", [], |row| row.get(0)).unwrap();
            let (id, token) = crate::agent_keys::create(&mut conn, &root, ada_id, "uploader", "write", false, &["/".to_string()], None, chrono::Utc::now().timestamp()).unwrap();
            (token, id)
        };
        let app = router(state.clone());
        // 3 MB: more than the 1 MB other requests may be.
        let encoded = crate::mcp::base64(&vec![7u8; 3 * 1024 * 1024]);
        let upload = |name: &'static str| {
            let request = Request::builder().method("POST").uri("/mcp").header("authorization", format!("Bearer {token}")).header("content-type", "application/json")
                .body(Body::from(json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "upload_file", "arguments": { "path": "", "name": name, "base64": encoded } } }).to_string())).unwrap();
            let response = app.clone().oneshot(request);
            async move {
                let response = response.await.unwrap();
                let status = response.status();
                let bytes = body_bytes(response).await;
                (status, serde_json::from_slice::<serde_json::Value>(&bytes).unwrap_or_default())
            }
        };
        let (status, reply) = upload("big.bin").await;
        assert_eq!(status, StatusCode::OK);
        assert_ne!(reply["result"]["isError"], true, "{reply}");
        assert_eq!(std::fs::metadata(root.join("big.bin")).unwrap().len(), 3 * 1024 * 1024);

        // A key with a 1 MB limit: the tool says why.
        state.db.lock().unwrap().execute("UPDATE agent_keys SET upload_mb = 1 WHERE id = ?1", [id]).unwrap();
        let request = Request::builder().method("POST").uri("/mcp").header("authorization", format!("Bearer {token}")).header("content-type", "application/json")
            .body(Body::from(json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "upload_file", "arguments": { "path": "", "name": "bigger.bin", "base64": encoded } } }).to_string())).unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
        assert!(String::from_utf8_lossy(&body_bytes(response).await).contains("1 MB at most"));
        assert!(!root.join("bigger.bin").exists());

        // A key that can't write may still send only small requests, and nothing is read
        // before the key is known.
        let request = Request::builder().method("POST").uri("/mcp").header("content-type", "application/json").body(Body::from(vec![b' '; 2 * 1024 * 1024])).unwrap();
        assert_eq!(app.clone().oneshot(request).await.unwrap().status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn folders_keep_their_history() {
        if crate::nas_backup::find_restic().is_none() {
            eprintln!("restic is not installed: skipped");
            return;
        }
        let (root, data) = scratch();
        let state = Arc::new(new_state(root.clone(), data, false, false, false, false, crate::update::UpdateConfig::default()).unwrap());
        std::fs::create_dir_all(root.join("Work/Project/src")).unwrap();
        std::fs::write(root.join("Work/Project/notes.txt"), "v1").unwrap();
        {
            let conn = state.db.lock().unwrap();
            db::create_user(&conn, "ada", "longenough").unwrap();
        }
        let app = router(state.clone());
        let login = Request::builder().method("POST").uri("/api/login").header("content-type", "application/json").header("x-ownnas", "1")
            .body(Body::from(json!({ "username": "ada", "password": "longenough" }).to_string())).unwrap();
        let cookie = app.clone().oneshot(login).await.unwrap().headers()[header::SET_COOKIE].to_str().unwrap().split(';').next().unwrap().to_string();
        let get = |uri: String| Request::builder().uri(uri).header("cookie", cookie.clone()).header("x-ownnas", "1").body(Body::empty()).unwrap();
        let post = |uri: &str, body: serde_json::Value| Request::builder().method("POST").uri(uri).header("cookie", cookie.clone()).header("x-ownnas", "1").header("content-type", "application/json").body(Body::from(body.to_string())).unwrap();
        let read = |response: Response| async move { serde_json::from_slice::<serde_json::Value>(&body_bytes(response).await).unwrap() };
        // Off, then on.
        let off = read(app.clone().oneshot(get("/api/history?path=Work/Project".into())).await.unwrap()).await;
        assert_eq!(off["on"], false, "{off}");
        let response = app.clone().oneshot(post("/api/history/settings", json!({ "path": "Work/Project", "on": true, "every": "changes", "months": 12, "excludes": ["*.tmp"] }))).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let refused = app.clone().oneshot(post("/api/history/settings", json!({ "path": "Work", "on": true }))).await.unwrap();
        assert_eq!(refused.status(), StatusCode::BAD_REQUEST, "a folder holding a history folder");
        // Shown in listings, and inside it.
        let listing = read(app.clone().oneshot(get("/api/list?path=Work".into())).await.unwrap()).await;
        assert_eq!(listing["entries"][0]["history"], true, "{listing}");
        let inside = read(app.clone().oneshot(get("/api/list?path=Work/Project/src".into())).await.unwrap()).await;
        assert_eq!(inside["historyOf"], "Work/Project");
        // Two snapshots, as the worker takes them.
        let setting = { let conn = state.db.lock().unwrap(); crate::folder_history::get(&conn, "Work/Project").unwrap() };
        let store = crate::folder_history::Store::open(&state.data_dir()).unwrap();
        store.snapshot(&root.join("Work/Project"), &setting, true).unwrap();
        std::fs::write(root.join("Work/Project/notes.txt"), "v2").unwrap();
        std::fs::write(root.join("Work/Project/src/main.c"), "int main;").unwrap();
        store.snapshot(&root.join("Work/Project"), &setting, false).unwrap();
        let history = read(app.clone().oneshot(get("/api/history?path=Work/Project".into())).await.unwrap()).await;
        let snapshots = history["snapshots"].as_array().unwrap().clone();
        assert_eq!(snapshots.len(), 2, "{history}");
        let (newest, oldest) = (snapshots[0]["id"].as_str().unwrap().to_string(), snapshots[1]["id"].as_str().unwrap().to_string());
        let changes = read(app.clone().oneshot(get(format!("/api/history/changes?path=Work/Project&id={newest}"))).await.unwrap()).await;
        let paths: Vec<&str> = changes["changes"].as_array().unwrap().iter().map(|c| c["path"].as_str().unwrap()).collect();
        assert_eq!(paths, ["notes.txt", "src/main.c"], "{changes}");
        let file = app.clone().oneshot(get(format!("/api/history/file?path=Work/Project&id={oldest}&inside=notes.txt"))).await.unwrap();
        assert_eq!(body_bytes(file).await, b"v1".as_slice());
        // A copy of the old file beside it, then the whole folder back in place.
        let copy = read(app.clone().oneshot(post("/api/history/restore", json!({ "path": "Work/Project", "id": oldest, "inside": "notes.txt" }))).await.unwrap()).await;
        let copy_path = copy["path"].as_str().unwrap().to_string();
        assert!(copy_path.starts_with("Work/Project/notes (as of "), "{copy}");
        assert_eq!(std::fs::read_to_string(root.join(&copy_path)).unwrap(), "v1");
        let back = app.clone().oneshot(post("/api/history/restore", json!({ "path": "Work/Project", "id": oldest, "replace": true }))).await.unwrap();
        assert_eq!(back.status(), StatusCode::OK);
        assert_eq!(std::fs::read_to_string(root.join("Work/Project/notes.txt")).unwrap(), "v1");
        assert!(!root.join("Work/Project/src/main.c").exists(), "as it was");
        let trash = std::fs::read_dir(root.join(crate::files::TRASH_DIR)).unwrap().count();
        assert!(trash >= 1, "what was there is in the Trash");
        assert!(state.db.lock().unwrap().query_row("SELECT 1 FROM folder_history WHERE path = 'Work/Project'", [], |_| Ok(())).is_ok(), "still keeps its history");
        // Off: its snapshots go.
        let response = app.clone().oneshot(post("/api/history/settings", json!({ "path": "Work/Project", "on": false }))).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert!(store.snapshots(&setting.id).unwrap().is_empty());
    }

    #[tokio::test]
    async fn folders_show_how_many_items_they_hold() {
        let (root, data) = scratch();
        let state = Arc::new(new_state(root.clone(), data, false, false, false, false, crate::update::UpdateConfig::default()).unwrap());
        for folder in ["Work/A/Deep", "Work/B", "Work/.cache"] {
            std::fs::create_dir_all(root.join(folder)).unwrap();
        }
        for file in ["Work/one.txt", "Work/A/two.txt", "Work/A/Deep/three.txt", "Work/.DS_Store", "Work/.cache/x"] {
            std::fs::write(root.join(file), b"12345").unwrap();
        }
        {
            let conn = state.db.lock().unwrap();
            db::create_user(&conn, "ada", "longenough").unwrap();
        }
        state.file_index.start(state.db_path.clone(), root.clone(), || crate::media_index::Speed::Fast);
        for _ in 0..200 {
            if state.file_index.ready() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        assert!(state.file_index.ready());
        let app = router(state.clone());
        let login = Request::builder().method("POST").uri("/api/login").header("content-type", "application/json").header("x-ownnas", "1")
            .body(Body::from(json!({ "username": "ada", "password": "longenough" }).to_string())).unwrap();
        let cookie = app.clone().oneshot(login).await.unwrap().headers()[header::SET_COOKIE].to_str().unwrap().split(';').next().unwrap().to_string();
        let get = |uri: &str| Request::builder().uri(uri).header("cookie", cookie.clone()).header("x-ownnas", "1").body(Body::empty()).unwrap();
        let listing: serde_json::Value = serde_json::from_slice(&body_bytes(app.clone().oneshot(get("/api/list?path=Work")).await.unwrap()).await).unwrap();
        let entry = |name: &str| listing["entries"].as_array().unwrap().iter().find(|entry| entry["name"] == name).cloned().unwrap_or_default();
        // Directly inside, hidden items left out, as Finder counts them.
        assert_eq!((entry("A")["itemFiles"].clone(), entry("A")["itemFolders"].clone()), (json!(1), json!(1)), "{listing}");
        assert_eq!((entry("B")["itemFiles"].clone(), entry("B")["itemFolders"].clone()), (json!(0), json!(0)));
        assert!(entry("one.txt").get("itemFiles").is_none());
        // Everything inside, at every level.
        let usage: serde_json::Value = serde_json::from_slice(&body_bytes(app.clone().oneshot(get("/api/usage?path=Work")).await.unwrap()).await).unwrap();
        assert_eq!((usage["allFiles"].clone(), usage["allFolders"].clone()), (json!(3), json!(3)), "{usage}");
    }

    #[tokio::test]
    async fn agents_find_and_fill_records_by_kind() {
        let (root, data) = scratch();
        let state = Arc::new(new_state(root.clone(), data, false, false, false, false, crate::update::UpdateConfig::default()).unwrap());
        for folder in ["Company/_kinds", "Company/Places/HQ/Licenses", "Company/Places/Rome", "Company/Places/Milan", "Secret"] {
            std::fs::create_dir_all(root.join(folder)).unwrap();
        }
        let files = [
            ("Company/_kinds/Location.md", "---\ndefines: Location\ndescription: A place we run\nfields:\n  status: active | planned | closed\n  opened: date\n  bays: number - wash bays\nrequired: status\nfolders: Licenses\n---\nOffices and car washes.\n"),
            ("Company/Places/HQ/README.md", "---\nkind: Location\nstatus: active\nopened: 2015-01-10\n---\n# Head office\n"),
            ("Company/Places/Rome/README.md", "---\nkind: Location\nstatus: active\nopened: 2021-04-01\nbays: 6\n---\n# Rome\n\nThe first car wash.\n"),
            ("Company/notes.md", "No front matter here.\n"),
            ("Secret/README.md", "---\nkind: Location\nstatus: closed\n---\n"),
        ];
        for (path, text) in files {
            std::fs::write(root.join(path), text).unwrap();
        }
        let token = {
            let mut conn = state.db.lock().unwrap();
            // As the name index would have them.
            for (path, _) in files {
                let name = path.rsplit('/').next().unwrap().to_lowercase();
                conn.execute("INSERT INTO file_index (path, parent, name_lower, dir, size, mtime, kind) VALUES (?1, '', ?2, 0, 1, 0, 'document')", rusqlite::params![path, name]).unwrap();
            }
            db::create_user(&conn, "ada", "longenough").unwrap();
            let ada_id: i64 = conn.query_row("SELECT id FROM users WHERE username = 'ada'", [], |row| row.get(0)).unwrap();
            crate::agent_keys::create(&mut conn, &root, ada_id, "records", "write", false, &["Company".to_string()], None, chrono::Utc::now().timestamp()).unwrap().1
        };
        let app = router(state.clone());
        let tool = |name: &'static str, arguments: serde_json::Value| {
            let request = Request::builder().method("POST").uri("/mcp").header("authorization", format!("Bearer {token}")).header("content-type", "application/json")
                .body(Body::from(json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": name, "arguments": arguments } }).to_string())).unwrap();
            let response = app.clone().oneshot(request);
            async move {
                let bytes = body_bytes(response.await.unwrap()).await;
                let reply: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
                let text = reply["result"]["content"][0]["text"].as_str().unwrap_or_default().to_string();
                (reply["result"]["isError"] == true, serde_json::from_str::<serde_json::Value>(&text).unwrap_or(json!(text)))
            }
        };

        // The kinds, with their fields and how many records each has (not the one out of reach).
        let (error, kinds) = tool("list_kinds", json!({})).await;
        assert!(!error, "{kinds}");
        let location = &kinds["kinds"][0];
        assert_eq!(location["name"], "Location");
        assert_eq!(location["records"], 2);
        assert_eq!(location["withProblems"], 1, "Rome has no Licenses folder");
        assert_eq!(location["fields"][0], json!({ "name": "status", "type": "choice", "choices": ["active", "planned", "closed"], "required": true }));

        // Found by their fields, sorted, with what is wrong.
        let (_, found) = tool("find_records", json!({ "kind": "location", "where": { "opened": { "after": "2020" } } })).await;
        assert_eq!(found["total"], 1);
        assert_eq!(found["records"][0]["path"], "Company/Places/Rome");
        assert_eq!(found["records"][0]["fields"]["bays"], "6");
        let (_, found) = tool("find_records", json!({ "sort": "-opened", "only_problems": true })).await;
        assert_eq!(found["records"].as_array().unwrap().iter().map(|record| record["path"].as_str().unwrap()).collect::<Vec<_>>(), ["Company/Places/Rome"]);
        assert_eq!(found["records"][0]["problems"], json!(["It has no Licenses folder."]));
        let (error, refused) = tool("find_records", json!({ "kind": "Vehicle" })).await;
        assert!(error && refused.as_str().unwrap().contains("The kinds are: Location"), "{refused}");
        let (error, _) = tool("find_records", json!({ "where": { "bays": { "near": 3 } } })).await;
        assert!(error);

        // Filled in: a folder without a README.md gets one; wrong values change nothing.
        let (error, refused) = tool("set_fields", json!({ "path": "Company/Places/Milan", "kind": "Location", "fields": { "status": "open", "bays": "many" } })).await;
        assert!(error, "{refused}");
        let refused = refused.as_str().unwrap();
        assert!(refused.contains("status should be one of active, planned, closed") && refused.contains("bays should be a number"), "{refused}");
        assert!(!root.join("Company/Places/Milan/README.md").exists());
        let (error, set) = tool("set_fields", json!({ "path": "Company/Places/Milan", "kind": "location", "fields": { "status": "Planned", "bays": 4 } })).await;
        assert!(!error, "{set}");
        assert_eq!(set["made"], true);
        assert_eq!(std::fs::read_to_string(root.join("Company/Places/Milan/README.md")).unwrap(), "---\nkind: Location\nstatus: planned\nbays: 4\n---\n# Milan\n");
        // Found at once, before the name index sees the new file.
        let (_, found) = tool("find_records", json!({ "where": { "status": "planned" } })).await;
        assert_eq!(found["records"][0]["path"], "Company/Places/Milan");
        // Changed: only the fields named, the rest of the README stays; the old text is kept.
        let (error, set) = tool("set_fields", json!({ "path": "Company/Places/Rome", "fields": { "bays": null, "opened": "2021-05-01" } })).await;
        assert!(!error, "{set}");
        assert_eq!(std::fs::read_to_string(root.join("Company/Places/Rome/README.md")).unwrap(), "---\nkind: Location\nstatus: active\nopened: 2021-05-01\n---\n# Rome\n\nThe first car wash.\n");
        let (_, versions) = tool("list_versions", json!({ "path": "Company/Places/Rome/README.md" })).await;
        assert!(!versions["versions"].as_array().unwrap().is_empty(), "{versions}");
        // A plain file, an unknown kind, and a place out of reach are refused.
        std::fs::write(root.join("Company/report.pdf"), "%PDF-").unwrap();
        let (error, _) = tool("set_fields", json!({ "path": "Company/report.pdf", "kind": "Location", "fields": { "status": "active" } })).await;
        assert!(error);
        let (error, _) = tool("set_fields", json!({ "path": "Company/notes.md", "kind": "Vehicle", "fields": {} })).await;
        assert!(error);
        let (error, _) = tool("set_fields", json!({ "path": "Secret", "fields": { "status": "active" } })).await;
        assert!(error);
        assert_eq!(std::fs::read_to_string(root.join("Secret/README.md")).unwrap(), "---\nkind: Location\nstatus: closed\n---\n");

        // Listing a record folder says what it is.
        let (_, listed) = tool("list_folder", json!({ "path": "Company/Places/HQ" })).await;
        assert_eq!(listed["folder"]["record"]["kind"], "Location");
        assert_eq!(listed["folder"]["record"]["fields"]["status"], "active");

        // Deadlines: none until a kind marks a field as due.
        let (_, due) = tool("due_dates", json!({})).await;
        assert_eq!(due["due"], json!([]));
        assert!(due["howTo"].is_string());
        let today = chrono::Local::now().date_naive();
        let day = |days: i64| (today + chrono::Duration::days(days)).to_string();
        std::fs::write(root.join("Company/_kinds/License.md"), "---\ndefines: License\nfields:\n  expires: date\n  status: valid | cancelled\ndue: expires\nnotice: 45\ndone when: status = cancelled\n---\n").unwrap();
        for (name, fields) in [("water.md", format!("expires: {}", day(10))), ("fire.md", format!("expires: {}", day(-3))), ("old.md", format!("expires: {}\nstatus: cancelled", day(-30))), ("later.md", format!("expires: {}", day(200)))] {
            std::fs::write(root.join("Company/Places/HQ/Licenses").join(name), format!("---\nkind: License\n{fields}\n---\n")).unwrap();
            crate::records::note_written(&format!("Company/Places/HQ/Licenses/{name}"));
        }
        crate::records::note_written("Company/_kinds/License.md");
        let (error, due) = tool("due_dates", json!({})).await;
        assert!(!error, "{due}");
        let listed: Vec<(String, i64)> = due["due"].as_array().unwrap().iter().map(|due| (due["title"].as_str().unwrap().to_string(), due["days"].as_i64().unwrap())).collect();
        assert_eq!(listed, [("fire".to_string(), -3), ("water".to_string(), 10)]);
        assert_eq!(due["due"][0]["overdue"], true);
        let (_, due) = tool("due_dates", json!({ "days": 365, "overdue": false })).await;
        assert_eq!(due["due"].as_array().unwrap().len(), 2);
        let (_, kinds) = tool("list_kinds", json!({})).await;
        assert_eq!(kinds["kinds"][0]["due"], json!(["expires"]));

        // The web app shows the same to people who can reach the records.
        let login = Request::builder().method("POST").uri("/api/login").header("content-type", "application/json").header("x-ownnas", "1")
            .body(Body::from(json!({ "username": "ada", "password": "longenough" }).to_string())).unwrap();
        let cookie = app.clone().oneshot(login).await.unwrap().headers()[header::SET_COOKIE].to_str().unwrap().split(';').next().unwrap().to_string();
        let request = Request::builder().method("GET").uri("/api/due").header("cookie", cookie).header("x-ownnas", "1").body(Body::empty()).unwrap();
        let reply: serde_json::Value = serde_json::from_slice(&body_bytes(app.clone().oneshot(request).await.unwrap()).await).unwrap();
        assert_eq!(reply["due"].as_array().unwrap().iter().map(|due| due["path"].as_str().unwrap()).collect::<Vec<_>>(), ["Company/Places/HQ/Licenses/fire.md", "Company/Places/HQ/Licenses/water.md"]);

        // Where a new file goes: the Licenses folder of the place it names.
        std::fs::create_dir_all(root.join("Company/Places/Rome/Licenses")).unwrap();
        let (error, places) = tool("suggest_place", json!({ "name": "Fire certificate Rome 2027.pdf", "kind": "License" })).await;
        assert!(!error, "{places}");
        assert_eq!(places["suggested"][0]["folder"], "Company/Places/Rome/Licenses", "{places}");
        assert_eq!(places["suggested"][0]["can"], "write");
        assert!(places["suggested"][0]["why"].to_string().contains("Licenses folder of Rome"), "{places}");
        // A short name (HQ) counts, and the kind is found in the words.
        let (_, places) = tool("suggest_place", json!({ "name": "HQ license renewal.pdf" })).await;
        assert_eq!(places["kind"], "License");
        assert_eq!(places["suggested"][0]["folder"], "Company/Places/HQ/Licenses", "{places}");
        assert_eq!(places["suggested"][0]["about"]["readme"], serde_json::Value::Null);
        // About a place, with no kind: the place's folder.
        let (_, places) = tool("suggest_place", json!({ "name": "Milan opening photos.zip" })).await;
        assert_eq!(places["suggested"][0]["folder"], "Company/Places/Milan", "{places}");
        assert_eq!(places["suggested"][0]["about"]["record"]["kind"], "Location");
        // Nothing to go on; an unknown kind; nothing given.
        let (_, places) = tool("suggest_place", json!({ "name": "zzqx.bin" })).await;
        assert!(places["note"].is_string(), "{places}");
        let (error, _) = tool("suggest_place", json!({ "name": "a.pdf", "kind": "Vehicle" })).await;
        assert!(error);
        let (error, _) = tool("suggest_place", json!({})).await;
        assert!(error);

        // Links: a machine at HQ, by name, and one by path; both ways.
        std::fs::write(root.join("Company/_kinds/Machine.md"), "---\ndefines: Machine\nfields:\n  site: link\n---\n").unwrap();
        std::fs::write(root.join("Company/Places/HQ/pump.md"), "---\nkind: Machine\nsite: \"[[HQ]]\"\n---\n").unwrap();
        std::fs::write(root.join("Company/Places/HQ/dryer.md"), "---\nkind: Machine\nsite: Company/Places/HQ/README.md\n---\n").unwrap();
        std::fs::write(root.join("Company/Places/HQ/old.md"), "---\nkind: Machine\nsite: \"[[Atlantis]]\"\n---\n").unwrap();
        for name in ["Company/_kinds/Machine.md", "Company/Places/HQ/pump.md", "Company/Places/HQ/dryer.md", "Company/Places/HQ/old.md"] {
            crate::records::note_written(name);
        }
        let (error, related) = tool("related", json!({ "path": "Company/Places/HQ" })).await;
        assert!(!error, "{related}");
        assert_eq!(related["record"]["kind"], "Location");
        let from: Vec<&str> = related["linkedFrom"].as_array().unwrap().iter().map(|link| link["path"].as_str().unwrap()).collect();
        assert_eq!(from, ["Company/Places/HQ/dryer.md", "Company/Places/HQ/pump.md"]);
        let (_, related) = tool("related", json!({ "path": "Company/Places/HQ/old.md" })).await;
        assert_eq!(related["linksTo"][0]["missing"], true, "{related}");
        let (_, related) = tool("related", json!({ "path": "Company/Places/HQ/pump.md" })).await;
        assert_eq!(related["linksTo"][0]["path"], "Company/Places/HQ");
        assert_eq!(related["linksTo"][0]["title"], "Head office", "the heading names it");
        let (_, found) = tool("find_records", json!({ "kind": "Machine", "links_to": "Company/Places/HQ", "problems": true })).await;
        assert_eq!(found["total"], 2, "{found}");
        let (_, found) = tool("find_records", json!({ "kind": "Machine", "only_problems": true })).await;
        assert_eq!(found["records"][0]["problems"][0], "site points to [[Atlantis]], which is not in the library.");
        let (error, _) = tool("related", json!({ "path": "Secret" })).await;
        assert!(error);
        let login = Request::builder().method("POST").uri("/api/login").header("content-type", "application/json").header("x-ownnas", "1")
            .body(Body::from(json!({ "username": "ada", "password": "longenough" }).to_string())).unwrap();
        let cookie = app.clone().oneshot(login).await.unwrap().headers()[header::SET_COOKIE].to_str().unwrap().split(';').next().unwrap().to_string();
        let request = Request::builder().method("GET").uri("/api/related?path=Company%2FPlaces%2FHQ").header("cookie", cookie).header("x-ownnas", "1").body(Body::empty()).unwrap();
        let reply: serde_json::Value = serde_json::from_slice(&body_bytes(app.clone().oneshot(request).await.unwrap()).await).unwrap();
        assert_eq!(reply["linkedFrom"].as_array().unwrap().len(), 2, "{reply}");

        // Documents by meaning, while it is off: agents are told how to turn it on, the page
        // hears it is off and stays quiet.
        let (error, off) = tool("search_meaning", json!({ "query": "pump maintenance" })).await;
        assert!(error && off.as_str().unwrap().contains("Settings → Indexing → Ask"), "{off}");
        let login = Request::builder().method("POST").uri("/api/login").header("content-type", "application/json").header("x-ownnas", "1")
            .body(Body::from(json!({ "username": "ada", "password": "longenough" }).to_string())).unwrap();
        let cookie = app.clone().oneshot(login).await.unwrap().headers()[header::SET_COOKIE].to_str().unwrap().split(';').next().unwrap().to_string();
        let request = Request::builder().method("GET").uri("/api/search/meaning?q=pump").header("cookie", cookie.clone()).header("x-ownnas", "1").body(Body::empty()).unwrap();
        let reply: serde_json::Value = serde_json::from_slice(&body_bytes(app.clone().oneshot(request).await.unwrap()).await).unwrap();
        assert!(reply["off"].is_string(), "{reply}");
        let request = Request::builder().method("POST").uri("/api/ask/settings").header("cookie", cookie).header("x-ownnas", "1").header("content-type", "application/json")
            .body(Body::from(json!({ "documents": true }).to_string())).unwrap();
        let reply: serde_json::Value = serde_json::from_slice(&body_bytes(app.clone().oneshot(request).await.unwrap()).await).unwrap();
        assert_eq!(reply["documents"]["enabled"], true, "{reply}");
    }

    #[tokio::test]
    async fn agents_offer_files_for_folders_they_may_only_read() {
        let (root, data) = scratch();
        let state = Arc::new(new_state(root.clone(), data, false, false, false, false, crate::update::UpdateConfig::default()).unwrap());
        for folder in ["Docs", "Signed", "Inbox"] {
            std::fs::create_dir_all(root.join(folder)).unwrap();
        }
        std::fs::write(root.join("Docs/old.txt"), "old").unwrap();
        let token = {
            let mut conn = state.db.lock().unwrap();
            db::create_user(&conn, "ada", "longenough").unwrap();
            let ada_id: i64 = conn.query_row("SELECT id FROM users WHERE username = 'ada'", [], |row| row.get(0)).unwrap();
            let folders = ["Docs".to_string(), "Signed".to_string(), "Inbox".to_string()];
            let (id, token) = crate::agent_keys::create(&mut conn, &root, ada_id, "offerer", "write", false, &folders, None, chrono::Utc::now().timestamp()).unwrap();
            let settings = crate::agent_keys::KeySettings {
                tools: None,
                calls_per_minute: None,
                daily_changes: None,
                read_only: vec!["Docs".into(), "Signed".into()],
                // Offers only count for a read-only folder: "Inbox" is writable anyway.
                offers: vec!["Docs".into(), "Inbox".into()],
                extensions: None,
                upload_mb: None,
            };
            crate::agent_keys::set_settings(&conn, id, &settings).unwrap();
            token
        };
        let app = router(state.clone());
        let tool = |name: &'static str, arguments: serde_json::Value| {
            let request = Request::builder().method("POST").uri("/mcp").header("host", "nas.example:8443").header("authorization", format!("Bearer {token}")).header("content-type", "application/json")
                .body(Body::from(json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": name, "arguments": arguments } }).to_string())).unwrap();
            let response = app.clone().oneshot(request);
            async move {
                let bytes = body_bytes(response.await.unwrap()).await;
                let reply: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
                let text = reply["result"]["content"][0]["text"].as_str().unwrap_or_default().to_string();
                (reply["result"]["isError"] == true, serde_json::from_str::<serde_json::Value>(&text).unwrap_or(json!(text)))
            }
        };
        let status_of = |request: i64| {
            let tool = &tool;
            async move {
                let (_, listed) = tool("pending_changes", json!({})).await;
                listed["changes"].as_array().unwrap().iter().find(|change| change["request"] == request).map(|change| change["status"].as_str().unwrap().to_string()).unwrap()
            }
        };
        let offers_dir = crate::mcp_offers::dir(&state);

        // Offered: the folder stays as it is, and the file waits apart.
        let (error, offered) = tool("upload_file", json!({ "path": "Docs", "name": "contract.pdf", "base64": "JVBERi0=" })).await;
        assert!(!error, "{offered}");
        assert_eq!(offered["status"], "pending");
        assert_eq!(offered["offer"], true);
        let first = offered["request"].as_i64().unwrap();
        assert!(!root.join("Docs/contract.pdf").exists());
        assert_eq!(std::fs::read(offers_dir.join(first.to_string())).unwrap(), b"%PDF-");
        assert_eq!(status_of(first).await, "pending");
        // What the web app's notification asks for: in short, without the file, and only for
        // an administrator.
        let login = Request::builder().method("POST").uri("/api/login").header("content-type", "application/json").header("x-ownnas", "1")
            .body(Body::from(json!({ "username": "ada", "password": "longenough" }).to_string())).unwrap();
        let cookie = app.clone().oneshot(login).await.unwrap().headers()[header::SET_COOKIE].to_str().unwrap().split(';').next().unwrap().to_string();
        let attention = |cookie: Option<String>| {
            let mut request = Request::builder().uri("/api/agent-keys/attention?changes=true");
            if let Some(cookie) = cookie {
                request = request.header("cookie", cookie);
            }
            app.clone().oneshot(request.body(Body::empty()).unwrap())
        };
        assert_eq!(attention(None).await.unwrap().status(), StatusCode::UNAUTHORIZED);
        let seen: serde_json::Value = serde_json::from_slice(&body_bytes(attention(Some(cookie.clone())).await.unwrap()).await).unwrap();
        assert_eq!(seen["pending"], 1);
        let waiting = &seen["waiting"][0];
        assert_eq!((&waiting["id"], &waiting["keyName"], &waiting["offer"]), (&json!(first), &json!("offerer"), &json!(true)));
        assert!(waiting["summary"].as_str().unwrap().contains("contract.pdf") && waiting.get("arguments").is_none(), "{waiting}");
        // Accepted: put in the folder, and the agent is told so.
        let accepted = crate::mcp_organise::decide(&state, first, true, "ada").await.unwrap();
        assert_eq!(accepted.status, "done");
        assert_eq!(std::fs::read(root.join("Docs/contract.pdf")).unwrap(), b"%PDF-");
        assert!(!offers_dir.join(first.to_string()).exists());
        assert_eq!(status_of(first).await, "accepted");
        let seen: serde_json::Value = serde_json::from_slice(&body_bytes(attention(Some(cookie)).await.unwrap()).await).unwrap();
        assert_eq!((&seen["pending"], &seen["waiting"]), (&json!(0), &json!([])));
        let (_, accepted) = tool("pending_changes", json!({ "status": "accepted" })).await;
        assert_eq!(accepted["changes"].as_array().unwrap().len(), 1);

        // A text file written there is offered too; replacing keeps the old text in its history.
        let (error, offered) = tool("write_file", json!({ "path": "Docs/old.txt", "text": "new", "replace": true })).await;
        assert!(!error, "{offered}");
        let second = offered["request"].as_i64().unwrap();
        assert_eq!(std::fs::read_to_string(root.join("Docs/old.txt")).unwrap(), "old");
        crate::mcp_organise::decide(&state, second, true, "ada").await.unwrap();
        assert_eq!(std::fs::read_to_string(root.join("Docs/old.txt")).unwrap(), "new");
        // It can be undone like any change.
        crate::mcp_organise::undo(&state, second, "ada").await.unwrap();
        assert_eq!(std::fs::read_to_string(root.join("Docs/old.txt")).unwrap(), "old");

        // Declined: its file is deleted.
        let (_, offered) = tool("upload_file", json!({ "path": "Docs", "name": "draft.pdf", "base64": "JVBERi0=" })).await;
        let third = offered["request"].as_i64().unwrap();
        crate::mcp_organise::decide(&state, third, false, "ada").await.unwrap();
        assert!(!root.join("Docs/draft.pdf").exists());
        assert!(!offers_dir.join(third.to_string()).exists());
        assert_eq!(status_of(third).await, "declined");

        // Left too long: expired, and its file deleted.
        let (_, offered) = tool("upload_file", json!({ "path": "Docs", "name": "late.pdf", "base64": "JVBERi0=" })).await;
        let fourth = offered["request"].as_i64().unwrap();
        let long_ago = chrono::Utc::now().timestamp() - (crate::mcp_offers::OFFER_DAYS + 1) * 86_400;
        state.db.lock().unwrap().execute("UPDATE agent_changes SET at = ?2 WHERE id = ?1", rusqlite::params![fourth, long_ago]).unwrap();
        assert_eq!(status_of(fourth).await, "expired");
        assert!(!offers_dir.join(fourth.to_string()).exists());
        assert!(crate::mcp_organise::decide(&state, fourth, true, "ada").await.is_err(), "too late to accept");

        // A big file offered by link waits the same way.
        let (error, link) = tool("upload_link", json!({ "path": "Docs", "name": "scan.bin" })).await;
        assert!(!error, "{link}");
        assert_eq!(link["offer"], true);
        let upload = link["url"].as_str().unwrap().strip_prefix("http://nas.example:8443").unwrap().to_string();
        let response = app.clone().oneshot(Request::builder().method("PUT").uri(upload).body(Body::from(vec![7u8; 4096])).unwrap()).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let answer: serde_json::Value = serde_json::from_slice(&body_bytes(response).await).unwrap();
        assert_eq!(answer["offer"], true);
        let fifth = answer["request"].as_i64().unwrap();
        assert!(!root.join("Docs/scan.bin").exists());
        crate::mcp_organise::decide(&state, fifth, true, "ada").await.unwrap();
        assert_eq!(std::fs::read(root.join("Docs/scan.bin")).unwrap(), vec![7u8; 4096]);

        // Read-only without offers is refused as before, and a writable folder is written at once.
        let (error, _) = tool("upload_file", json!({ "path": "Signed", "name": "x.pdf", "base64": "JVBERi0=" })).await;
        assert!(error);
        let (error, made) = tool("upload_file", json!({ "path": "Inbox", "name": "x.pdf", "base64": "JVBERi0=" })).await;
        assert!(!error, "{made}");
        assert!(root.join("Inbox/x.pdf").exists());
    }

    #[tokio::test]
    async fn agents_move_big_files_by_link() {
        let (root, data) = scratch();
        let state = Arc::new(new_state(root.clone(), data, false, false, false, false, crate::update::UpdateConfig::default()).unwrap());
        let (token, id) = {
            let mut conn = state.db.lock().unwrap();
            db::create_user(&conn, "ada", "longenough").unwrap();
            let ada_id: i64 = conn.query_row("SELECT id FROM users WHERE username = 'ada'", [], |row| row.get(0)).unwrap();
            let (id, token) = crate::agent_keys::create(&mut conn, &root, ada_id, "mover", "write", false, &["/".to_string()], None, chrono::Utc::now().timestamp()).unwrap();
            (token, id)
        };
        std::fs::create_dir_all(root.join("Inbox")).unwrap();
        let app = router(state.clone());
        let tool = |name: &'static str, arguments: serde_json::Value| {
            let request = Request::builder().method("POST").uri("/mcp").header("host", "nas.example:8443").header("authorization", format!("Bearer {token}")).header("content-type", "application/json")
                .body(Body::from(json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": name, "arguments": arguments } }).to_string())).unwrap();
            let response = app.clone().oneshot(request);
            async move {
                let bytes = body_bytes(response.await.unwrap()).await;
                let reply: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
                let text = reply["result"]["content"][0]["text"].as_str().unwrap_or_default().to_string();
                (reply["result"]["isError"] == true, serde_json::from_str::<serde_json::Value>(&text).unwrap_or(json!(text)))
            }
        };
        let path_of = |url: &serde_json::Value| url.as_str().unwrap().strip_prefix("http://nas.example:8443").expect("the address the agent used").to_string();
        let send = |method: &'static str, uri: String, body: Vec<u8>, range: Option<&'static str>| {
            let mut request = Request::builder().method(method).uri(uri);
            if let Some(range) = range {
                request = request.header("range", range);
            }
            let response = app.clone().oneshot(request.body(Body::from(body)).unwrap());
            async move {
                let response = response.await.unwrap();
                (response.status(), body_bytes(response).await.to_vec())
            }
        };

        // 5 MB, raw: well past what a message could carry.
        let file: Vec<u8> = (0..5 * 1024 * 1024u32).map(|n| (n % 251) as u8).collect();
        let (error, link) = tool("upload_link", json!({ "path": "Inbox", "name": "video.bin" })).await;
        assert!(!error, "{link}");
        let upload = path_of(&link["url"]);
        // With a command to copy, and the reminder about a proxy's headers.
        assert!(link["example"].as_str().unwrap().starts_with("curl -T 'video.bin' 'http://nas.example:8443/mcp/upload/"), "{link}");
        assert!(link["note"].as_str().unwrap().contains("same headers"), "{link}");
        let (status, answer) = send("PUT", upload.clone(), file.clone(), None).await;
        assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&answer));
        let answer: serde_json::Value = serde_json::from_slice(&answer).unwrap();
        assert_eq!(answer["path"], "Inbox/video.bin");
        assert_eq!(answer["size"], 5 * 1024 * 1024);
        assert_eq!(std::fs::read(root.join("Inbox/video.bin")).unwrap(), file);
        // Once only.
        assert_eq!(send("PUT", upload, b"again".to_vec(), None).await.0, StatusCode::NOT_FOUND);
        // The change is listed with the key's others, and can be undone like them.
        let listed: i64 = state.db.lock().unwrap().query_row("SELECT COUNT(*) FROM agent_changes WHERE key_id = ?1 AND tool = 'upload_file' AND status = 'done'", [id], |row| row.get(0)).unwrap();
        assert_eq!(listed, 1);

        // A taken name gets a number, unless it is replaced.
        let (_, link) = tool("upload_link", json!({ "path": "Inbox", "name": "video.bin" })).await;
        let (_, answer) = send("PUT", path_of(&link["url"]), b"second".to_vec(), None).await;
        assert_eq!(serde_json::from_slice::<serde_json::Value>(&answer).unwrap()["path"], "Inbox/video 2.bin");
        let (_, link) = tool("upload_link", json!({ "path": "Inbox", "name": "video 2.bin", "replace": true })).await;
        let (_, answer) = send("PUT", path_of(&link["url"]), b"third".to_vec(), None).await;
        assert_eq!(serde_json::from_slice::<serde_json::Value>(&answer).unwrap()["replaced"], true);
        assert_eq!(std::fs::read(root.join("Inbox/video 2.bin")).unwrap(), b"third");

        // Downloads: the whole file, or a part of it.
        let (error, link) = tool("download_link", json!({ "path": "Inbox/video.bin" })).await;
        assert!(!error, "{link}");
        assert_eq!(link["size"], 5 * 1024 * 1024);
        let download = path_of(&link["url"]);
        let (status, got) = send("GET", download.clone(), Vec::new(), None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(got, file);
        let (status, got) = send("GET", download.clone(), Vec::new(), Some("bytes=100-199")).await;
        assert_eq!(status, StatusCode::PARTIAL_CONTENT);
        assert_eq!(got, file[100..200]);
        assert_eq!(send("GET", "/mcp/download/nope".into(), Vec::new(), None).await.0, StatusCode::NOT_FOUND);
        let (error, _) = tool("download_link", json!({ "path": "Inbox" })).await;
        assert!(error, "not a folder");

        // A key's own upload limit holds, and nothing is left behind.
        state.db.lock().unwrap().execute("UPDATE agent_keys SET upload_mb = 1 WHERE id = ?1", [id]).unwrap();
        let (_, link) = tool("upload_link", json!({ "path": "Inbox", "name": "big.bin" })).await;
        assert_eq!(link["mostMegabytes"], 1);
        let (status, _) = send("PUT", path_of(&link["url"]), file.clone(), None).await;
        assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
        assert!(!root.join("Inbox/big.bin").exists());
        let names: Vec<String> = std::fs::read_dir(root.join("Inbox")).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().to_string()).collect();
        assert_eq!(names.len(), 2, "no part file left: {names:?}");

        // A link given before the key was revoked no longer works.
        let (_, link) = tool("upload_link", json!({ "path": "Inbox", "name": "late.bin" })).await;
        state.db.lock().unwrap().execute("UPDATE agent_keys SET revoked_at = 1 WHERE id = ?1", [id]).unwrap();
        assert_eq!(send("PUT", path_of(&link["url"]), b"x".to_vec(), None).await.0, StatusCode::FORBIDDEN);
        assert_eq!(send("GET", download, Vec::new(), None).await.0, StatusCode::FORBIDDEN);
        assert!(!root.join("Inbox/late.bin").exists());
    }

    #[tokio::test]
    async fn a_key_that_asks_first_cannot_upload_by_link() {
        let (root, data) = scratch();
        let state = Arc::new(new_state(root.clone(), data, false, false, false, false, crate::update::UpdateConfig::default()).unwrap());
        let token = {
            let mut conn = state.db.lock().unwrap();
            db::create_user(&conn, "ada", "longenough").unwrap();
            let ada_id: i64 = conn.query_row("SELECT id FROM users WHERE username = 'ada'", [], |row| row.get(0)).unwrap();
            crate::agent_keys::create(&mut conn, &root, ada_id, "careful", "write", true, &["/".to_string()], None, chrono::Utc::now().timestamp()).unwrap().1
        };
        let request = Request::builder().method("POST").uri("/mcp").header("authorization", format!("Bearer {token}")).header("content-type", "application/json")
            .body(Body::from(json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "upload_link", "arguments": { "path": "", "name": "a.bin" } } }).to_string())).unwrap();
        let reply: serde_json::Value = serde_json::from_slice(&body_bytes(router(state).oneshot(request).await.unwrap()).await).unwrap();
        assert_eq!(reply["result"]["isError"], true, "{reply}");
        assert!(reply.to_string().contains("approval"), "{reply}");
    }

    #[tokio::test]
    async fn agents_see_every_tool_and_use_the_new_ones() {
        let (root, data) = scratch();
        let mut state = new_state(root.clone(), data, false, false, false, false, crate::update::UpdateConfig::default()).unwrap();
        // The test's web server is on this machine, which agents may only reach when allowed.
        state.agent_import_allow = crate::mcp_import::Allowed::parse(&["127.0.0.1/32".to_string()]).unwrap();
        let state = Arc::new(state);
        std::fs::create_dir_all(root.join("Bots")).unwrap();
        let (token, id) = {
            let mut conn = state.db.lock().unwrap();
            db::create_user(&conn, "ada", "longenough").unwrap();
            let ada_id: i64 = conn.query_row("SELECT id FROM users WHERE username = 'ada'", [], |row| row.get(0)).unwrap();
            let (id, token) = crate::agent_keys::create(&mut conn, &root, ada_id, "bot", "write", false, &["Bots".to_string()], None, chrono::Utc::now().timestamp()).unwrap();
            (token, id)
        };
        let app = router(state.clone());
        let rpc = |method: &'static str, params: serde_json::Value| {
            let request = Request::builder().method("POST").uri("/mcp").header("authorization", format!("Bearer {token}")).header("content-type", "application/json")
                .body(Body::from(json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }).to_string())).unwrap();
            let response = app.clone().oneshot(request);
            async move { serde_json::from_slice::<serde_json::Value>(&body_bytes(response.await.unwrap()).await).unwrap() }
        };
        let tool = |name: &'static str, arguments: serde_json::Value| {
            let reply = rpc("tools/call", json!({ "name": name, "arguments": arguments }));
            async move {
                let reply = reply.await;
                let text = reply["result"]["content"][0]["text"].as_str().unwrap_or_default().to_string();
                (reply["result"]["isError"] == true, serde_json::from_str::<serde_json::Value>(&text).unwrap_or(json!(text)))
            }
        };

        // tools/list: every tool a write key may use, each with its description and schema.
        let listed = rpc("tools/list", json!({})).await;
        let listed = listed["result"]["tools"].as_array().unwrap().clone();
        let names: Vec<&str> = listed.iter().filter_map(|tool| tool["name"].as_str()).collect();
        let known = crate::mcp::catalog();
        for level in ["read", "organise", "write"] {
            for tool in known[level].as_array().unwrap() {
                assert!(names.contains(&tool["name"].as_str().unwrap()), "{} is not listed", tool["name"]);
            }
        }
        for name in ["upload_link", "download_link", "import_url", "set_cells", "edit_text", "add_paragraphs"] {
            let found = listed.iter().find(|tool| tool["name"] == name).unwrap_or_else(|| panic!("{name} is not listed"));
            assert!(found["description"].as_str().is_some_and(|text| text.len() > 40), "{name}");
            assert_eq!(found["inputSchema"]["type"], "object", "{name}");
        }
        let edit_schema = &listed.iter().find(|tool| tool["name"] == "edit_text").unwrap()["inputSchema"]["properties"];
        assert_eq!(edit_schema["all"]["type"], "boolean");

        // import_url: a small web server that redirects once, then sends the file.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let body: Vec<u8> = (0..300_000u32).map(|n| (n % 253) as u8).collect();
        let served = body.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else { break };
                let served = served.clone();
                tokio::spawn(async move {
                    use tokio::io::{AsyncReadExt, AsyncWriteExt};
                    let mut request = vec![0u8; 4096];
                    let read = socket.read(&mut request).await.unwrap_or(0);
                    let request = String::from_utf8_lossy(&request[..read]).to_string();
                    if request.starts_with("GET /old ") {
                        let _ = socket.write_all(b"HTTP/1.1 302 Found\r\nLocation: /files/invoice%202026.pdf\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
                    } else if request.starts_with("GET /files/invoice%202026.pdf ") && request.to_ascii_lowercase().contains("x-token: s3cret") {
                        let head = format!("HTTP/1.1 200 OK\r\nContent-Type: application/pdf\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", served.len());
                        let _ = socket.write_all(head.as_bytes()).await;
                        let _ = socket.write_all(&served).await;
                    } else {
                        let _ = socket.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
                    }
                });
            }
        });
        let url = format!("http://127.0.0.1:{port}/old");
        let (error, answer) = tool("import_url", json!({ "url": url, "path": "Bots", "headers": { "X-Token": "s3cret" } })).await;
        assert!(!error, "{answer}");
        assert_eq!(answer["path"], "Bots/invoice 2026.pdf");
        assert_eq!(answer["size"], 300_000);
        assert_eq!(answer["mime"], "application/pdf");
        assert_eq!(answer["sha256"], hex::encode(<sha2::Sha256 as sha2::Digest>::digest(&body)));
        assert_eq!(std::fs::read(root.join("Bots/invoice 2026.pdf")).unwrap(), body);
        // Again: a new name, not over the first; with replace, over it.
        let (_, answer) = tool("import_url", json!({ "url": url, "path": "Bots", "headers": { "X-Token": "s3cret" } })).await;
        assert_eq!(answer["path"], "Bots/invoice 2026 2.pdf");
        let (_, answer) = tool("import_url", json!({ "url": url, "path": "Bots", "name": "invoice 2026.pdf", "replace": true, "headers": { "X-Token": "s3cret" } })).await;
        assert_eq!(answer["replaced"], true);
        // Refused: the server says no, an address on this machine not allowed, a folder outside
        // the key's, an address that is not http.
        let (error, answer) = tool("import_url", json!({ "url": url, "path": "Bots" })).await;
        assert!(error && answer.to_string().contains("403"), "{answer}");
        let (error, answer) = tool("import_url", json!({ "url": format!("http://[::1]:{port}/old"), "path": "Bots" })).await;
        assert!(error && answer.to_string().contains("private network"), "{answer}");
        let (error, _) = tool("import_url", json!({ "url": url, "path": "Elsewhere" })).await;
        assert!(error);
        let (error, answer) = tool("import_url", json!({ "url": "file:///etc/passwd", "path": "Bots" })).await;
        assert!(error && answer.to_string().contains("http"), "{answer}");
        let logged: i64 = state.db.lock().unwrap().query_row("SELECT COUNT(*) FROM agent_changes WHERE key_id = ?1 AND tool = 'import_url' AND status = 'done'", [id], |row| row.get(0)).unwrap();
        assert_eq!(logged, 3, "each import is listed with the key's changes");

        // set_cells, edit_text with all, add_paragraphs with a style, on files made here.
        let zipped = |parts: &[(&str, &str)]| {
            use std::io::Write;
            let mut out = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
            for (name, text) in parts {
                out.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
                out.write_all(text.as_bytes()).unwrap();
            }
            out.finish().unwrap().into_inner()
        };
        std::fs::write(root.join("Bots/book.xlsx"), zipped(&[
            ("xl/workbook.xml", "<workbook xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><sheets><sheet name=\"Plan\" sheetId=\"1\" r:id=\"rId1\"/></sheets></workbook>"),
            ("xl/_rels/workbook.xml.rels", "<Relationships><Relationship Id=\"rId1\" Target=\"worksheets/sheet1.xml\"/></Relationships>"),
            ("xl/worksheets/sheet1.xml", "<worksheet><sheetData><row r=\"1\"><c r=\"A1\"><v>1</v></c></row></sheetData></worksheet>"),
            ("xl/styles.xml", "<styleSheet><cellXfs count=\"1\"><xf numFmtId=\"0\"/></cellXfs></styleSheet>"),
        ])).unwrap();
        let (error, answer) = tool("set_cells", json!({ "path": "Bots/book.xlsx", "cells": { "B4": 120, "C4": "2026-12-04" } })).await;
        assert!(!error, "{answer}");
        assert_eq!(answer["set"], 2);
        std::fs::write(root.join("Bots/letter.docx"), zipped(&[("word/document.xml", "<w:document><w:body><w:p><w:r><w:t>ACME and ACME</w:t></w:r></w:p></w:body></w:document>"), ("word/styles.xml", "<w:styles><w:style w:type=\"paragraph\" w:styleId=\"Title\"><w:name w:val=\"Title\"/></w:style></w:styles>")])).unwrap();
        let (error, answer) = tool("edit_text", json!({ "path": "Bots/letter.docx", "find": "ACME", "replace": "Bolt", "all": true })).await;
        assert!(!error, "{answer}");
        assert_eq!(answer["replaced"], 2);
        let (error, answer) = tool("add_paragraphs", json!({ "path": "Bots/letter.docx", "paragraphs": ["Hello"], "style": "title" })).await;
        assert!(!error, "{answer}");
        let changes: Vec<String> = {
            let conn = state.db.lock().unwrap();
            let mut statement = conn.prepare("SELECT tool FROM agent_changes WHERE key_id = ?1 ORDER BY id").unwrap();
            statement.query_map([id], |row| row.get(0)).unwrap().map(Result::unwrap).collect()
        };
        assert_eq!(&changes[3..], ["set_cells", "edit_text", "add_paragraphs"], "every change is recorded");
    }

    #[tokio::test]
    async fn agents_that_read_only_structured_answers_get_the_text() {
        let (root, data) = scratch();
        let state = Arc::new(new_state(root.clone(), data, false, false, false, false, crate::update::UpdateConfig::default()).unwrap());
        let notes = notes_folder(&state);
        for folder in ["Docs", "Journal/Projects", notes.as_str()] {
            std::fs::create_dir_all(root.join(folder)).unwrap();
        }
        let page = "# Garden\n\n## Summary\n\nBeds and paths.\n";
        std::fs::write(root.join("Docs/plan.txt"), "First plan").unwrap();
        std::fs::write(root.join("Docs/receipt.jpg"), b"a picture").unwrap();
        std::fs::write(root.join("Journal/Projects/Garden.md"), page).unwrap();
        std::fs::write(root.join(&notes).join("Shopping.md"), "# Shopping\n\n- [ ] Milk\n").unwrap();
        let (token, version) = {
            let mut conn = state.db.lock().unwrap();
            let version = crate::versions::keep_for_agent(&conn, &state.versions, &root.join("Docs/plan.txt"), "Docs/plan.txt", "ada").unwrap().unwrap();
            conn.execute("INSERT INTO idx.content_text (path, size, mtime, body, indexed_at) VALUES ('Docs/receipt.jpg', 9, 0, 'Total 12.50', 0)", []).unwrap();
            db::create_user(&conn, "ada", "longenough").unwrap();
            let ada: i64 = conn.query_row("SELECT id FROM users WHERE username = 'ada'", [], |row| row.get(0)).unwrap();
            (crate::agent_keys::create(&mut conn, &root, ada, "bot", "read", false, &["/".to_string()], None, chrono::Utc::now().timestamp()).unwrap().1, version)
        };
        std::fs::write(root.join("Docs/plan.txt"), "Second plan").unwrap();
        let app = router(state.clone());
        let ask = |method: &str, params: serde_json::Value| {
            let request = Request::builder().method("POST").uri("/mcp").header("authorization", format!("Bearer {token}")).header("content-type", "application/json")
                .body(Body::from(json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }).to_string())).unwrap();
            let response = app.clone().oneshot(request);
            async move { serde_json::from_slice::<serde_json::Value>(&body_bytes(response.await.unwrap()).await).unwrap()["result"].clone() }
        };
        let listed = ask("tools/list", json!({})).await;
        let note = format!("{notes}/Shopping.md");
        for (name, arguments, text) in [
            ("read_text", json!({ "path": "Docs/plan.txt" }), "Second plan"),
            ("read_text", json!({ "path": "Docs/receipt.jpg" }), "Total 12.50"),
            ("read_version", json!({ "path": "Docs/plan.txt", "version": version }), "First plan"),
            ("read_note", json!({ "path": note }), "# Shopping\n\n- [ ] Milk\n"),
            ("journal_read", json!({ "topic": "Projects/Garden" }), page),
        ] {
            let result = ask("tools/call", json!({ "name": name, "arguments": arguments })).await;
            assert_eq!(result["isError"], false, "{name}: {result}");
            assert_eq!(result["structuredContent"]["text"], text, "{name}: {result}");
            assert!(result["structuredContent"]["path"].is_string(), "{name}: {result}");
            // Clients that read the blocks get them as before.
            assert_eq!(result["content"][1]["text"], text, "{name}: {result}");
            let about: serde_json::Value = serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap();
            assert!(about["text"].is_null(), "{name}: {result}");
            let ocr = arguments["path"] == "Docs/receipt.jpg";
            assert_eq!(result["structuredContent"]["note"].as_str().is_some_and(|note| note.contains("OCR")), ocr, "{name}: {result}");
            let tool = listed["tools"].as_array().unwrap().iter().find(|tool| tool["name"] == name).unwrap();
            assert!(tool["outputSchema"].is_null() || tool["outputSchema"]["properties"]["text"]["type"] == "string", "{tool}");
        }
    }

    #[tokio::test]
    async fn agents_read_and_change_text_in_its_own_character_set() {
        let (root, data) = scratch();
        let state = Arc::new(new_state(root.clone(), data, false, false, false, false, crate::update::UpdateConfig::default()).unwrap());
        std::fs::create_dir_all(root.join("Bots")).unwrap();
        std::fs::write(root.join("Bots/prices.csv"), b"Caf\xe9;2,50 \x80\r\n").unwrap();
        std::fs::write(root.join("Bots/names.txt"), [0xFF, 0xFE, b'J', 0, 0xF6, 0, b'r', 0, b'g', 0]).unwrap();
        let token = {
            let mut conn = state.db.lock().unwrap();
            db::create_user(&conn, "ada", "longenough").unwrap();
            let ada_id: i64 = conn.query_row("SELECT id FROM users WHERE username = 'ada'", [], |row| row.get(0)).unwrap();
            crate::agent_keys::create(&mut conn, &root, ada_id, "bot", "write", false, &["Bots".to_string()], None, chrono::Utc::now().timestamp()).unwrap().1
        };
        let app = router(state.clone());
        let tool = |name: &'static str, arguments: serde_json::Value| {
            let request = Request::builder().method("POST").uri("/mcp").header("host", "nas.example:8443").header("authorization", format!("Bearer {token}")).header("content-type", "application/json")
                .body(Body::from(json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": name, "arguments": arguments } }).to_string())).unwrap();
            let response = app.clone().oneshot(request);
            async move {
                let reply: serde_json::Value = serde_json::from_slice(&body_bytes(response.await.unwrap()).await).unwrap();
                (reply["result"]["isError"] == true, reply["result"]["content"].clone())
            }
        };
        let (error, read) = tool("read_text", json!({ "path": "Bots/prices.csv" })).await;
        assert!(!error, "{read}");
        assert_eq!(read[1]["text"], "Café;2,50 €\r\n");
        let (_, read) = tool("read_text", json!({ "path": "Bots/names.txt" })).await;
        assert_eq!(read[1]["text"], "Jörg");
        let (error, answer) = tool("edit_text", json!({ "path": "Bots/prices.csv", "find": "2,50 €", "replace": "2,90 €" })).await;
        assert!(!error, "{answer}");
        assert_eq!(std::fs::read(root.join("Bots/prices.csv")).unwrap(), b"Caf\xe9;2,90 \x80\r\n", "in Windows-1252 still");
        let (error, answer) = tool("edit_text", json!({ "path": "Bots/names.txt", "find": "Jörg", "replace": "Jörg 😀" })).await;
        assert!(!error, "UTF-16 holds anything: {answer}");
        assert_eq!(std::fs::read(root.join("Bots/names.txt")).unwrap()[..2], [0xFF, 0xFE]);
        let (error, answer) = tool("edit_text", json!({ "path": "Bots/prices.csv", "find": "Café", "replace": "Café ☕" })).await;
        assert!(error && answer.to_string().contains("windows-1252"), "{answer}");
        assert_eq!(std::fs::read(root.join("Bots/prices.csv")).unwrap(), b"Caf\xe9;2,90 \x80\r\n", "left as it was");
    }

    #[tokio::test]
    async fn folders_tell_people_and_agents_about_themselves() {
        let (root, data) = scratch();
        let state = Arc::new(new_state(root.clone(), data, false, false, false, false, crate::update::UpdateConfig::default()).unwrap());
        std::fs::create_dir_all(root.join("Firma/Faktury/2026")).unwrap();
        std::fs::write(root.join("Firma/Faktury/Readme.md"), "# Faktury\n\nInvoices, one folder a year.\n").unwrap();
        let token = {
            let mut conn = state.db.lock().unwrap();
            db::create_user(&conn, "ada", "longenough").unwrap();
            db::create_user(&conn, "bo", "longenough2").unwrap();
            conn.execute("UPDATE users SET is_admin = 0 WHERE username = 'bo'", []).unwrap();
            let ada_id: i64 = conn.query_row("SELECT id FROM users WHERE username = 'ada'", [], |row| row.get(0)).unwrap();
            crate::agent_keys::create(&mut conn, &root, ada_id, "bot", "read", false, &["Firma/Faktury".to_string()], None, chrono::Utc::now().timestamp()).unwrap().1
        };
        let app = router(state.clone());
        let sign_in = |username: &'static str, password: &'static str| {
            let app = app.clone();
            async move {
                let login = Request::builder().method("POST").uri("/api/login").header("content-type", "application/json").header("x-ownnas", "1")
                    .body(Body::from(json!({ "username": username, "password": password }).to_string())).unwrap();
                app.oneshot(login).await.unwrap().headers()[header::SET_COOKIE].to_str().unwrap().split(';').next().unwrap().to_string()
            }
        };
        let (ada, bo) = (sign_in("ada", "longenough").await, sign_in("bo", "longenough2").await);
        let call = |cookie: String, method: &'static str, uri: String, body: Option<serde_json::Value>| {
            let mut request = Request::builder().method(method).uri(uri).header("cookie", cookie).header("x-ownnas", "1");
            if body.is_some() {
                request = request.header("content-type", "application/json");
            }
            let response = app.clone().oneshot(request.body(body.map_or_else(Body::empty, |body| Body::from(body.to_string()))).unwrap());
            async move {
                let response = response.await.unwrap();
                let status = response.status();
                (status, serde_json::from_slice::<serde_json::Value>(&body_bytes(response).await).unwrap_or_default())
            }
        };

        // Rules for agents: administrators only.
        let (status, _) = call(bo.clone(), "POST", "/api/folder-note".into(), Some(json!({ "path": "Firma", "agentRules": "Never delete anything." }))).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        let (_, note) = call(bo.clone(), "GET", "/api/folder-note?path=Firma".into(), None).await;
        assert_eq!((note["canEdit"].clone(), note["canEditRules"].clone()), (json!(true), json!(false)));
        let (status, note) = call(ada.clone(), "POST", "/api/folder-note".into(), Some(json!({ "path": "Firma", "agentRules": "Never delete anything." }))).await;
        assert_eq!(status, StatusCode::OK, "{note}");
        assert_eq!(note["canEditRules"], true);
        call(ada.clone(), "POST", "/api/folder-note".into(), Some(json!({ "path": "Firma/Faktury", "description": "Invoices", "agentRules": "Name files YYYY-MM Supplier.pdf." }))).await;
        // A description alone keeps the rules.
        call(bo.clone(), "POST", "/api/folder-note".into(), Some(json!({ "path": "Firma/Faktury", "description": "Invoices, by year" }))).await;
        // Everyone sees the rules that apply, the farthest first; and in a folder inside, both.
        let (_, listing) = call(bo.clone(), "GET", "/api/list?path=Firma%2FFaktury%2F2026".into(), None).await;
        let rules = &listing["note"]["rules"];
        assert_eq!(rules[0]["rules"], "Never delete anything.");
        assert_eq!(rules[1]["path"], "Firma/Faktury");
        assert_eq!(rules[1]["rules"], "Name files YYYY-MM Supplier.pdf.");
        assert_eq!(listing["note"]["inherited"]["description"], "Invoices, by year");
        // Rules alone keep a folder's row; with nothing left, it goes.
        call(ada.clone(), "POST", "/api/folder-note".into(), Some(json!({ "path": "Firma", "agentRules": "" }))).await;
        let (_, listing) = call(bo.clone(), "GET", "/api/list?path=Firma%2FFaktury".into(), None).await;
        assert_eq!(listing["note"]["rules"].as_array().unwrap().len(), 1);
        call(ada.clone(), "POST", "/api/folder-note".into(), Some(json!({ "path": "Firma", "agentRules": "Never delete anything." }))).await;

        // An agent listing its folder: the description, every rule that applies (one set above
        // its folders without saying where), and the README to read.
        let list = |path: &'static str| {
            let request = Request::builder().method("POST").uri("/mcp").header("authorization", format!("Bearer {token}")).header("content-type", "application/json")
                .body(Body::from(json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "list_folder", "arguments": { "path": path } } }).to_string())).unwrap();
            let response = app.clone().oneshot(request);
            async move {
                let reply: serde_json::Value = serde_json::from_slice(&body_bytes(response.await.unwrap()).await).unwrap();
                serde_json::from_str::<serde_json::Value>(reply["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
            }
        };
        let listed = list("Firma/Faktury").await;
        let about = &listed["folder"];
        assert_eq!(about["description"], "Invoices, by year", "{listed}");
        assert_eq!(about["rules"], json!([{ "rules": "Never delete anything." }, { "from": "Firma/Faktury", "rules": "Name files YYYY-MM Supplier.pdf." }]));
        assert_eq!(about["readme"], "Firma/Faktury/Readme.md");
        let inside = list("Firma/Faktury/2026").await;
        assert_eq!(inside["folder"]["partOf"]["path"], "Firma/Faktury");
        assert!(inside["folder"]["readme"].is_null());
        assert_eq!(inside["folder"]["rules"].as_array().unwrap().len(), 2);
        // The agent is told about them when it connects.
        let request = Request::builder().method("POST").uri("/mcp").header("authorization", format!("Bearer {token}")).header("content-type", "application/json")
            .body(Body::from(json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }).to_string())).unwrap();
        let reply: serde_json::Value = serde_json::from_slice(&body_bytes(app.clone().oneshot(request).await.unwrap()).await).unwrap();
        assert!(reply["result"]["instructions"].as_str().unwrap().contains("README.md"));
    }

    #[tokio::test]
    async fn mcp_clients_connect_with_oauth() {
        let (root, data) = scratch();
        let state = Arc::new(new_state(root.clone(), data, false, false, false, false, crate::update::UpdateConfig::default()).unwrap());
        std::fs::create_dir_all(root.join("Docs")).unwrap();
        std::fs::write(root.join("Docs/a.txt"), "hello").unwrap();
        {
            let conn = state.db.lock().unwrap();
            db::create_user(&conn, "ada", "longenough").unwrap();
            db::create_user(&conn, "bo", "longenough2").unwrap();
            conn.execute("UPDATE users SET is_admin = 0 WHERE username = 'bo'", []).unwrap();
        }
        let app = router(state.clone());
        let send = |request: Request<Body>| {
            let response = app.clone().oneshot(request);
            async move {
                let response = response.await.unwrap();
                let (status, headers) = (response.status(), response.headers().clone());
                (status, headers, serde_json::from_slice::<serde_json::Value>(&body_bytes(response).await).unwrap_or_default())
            }
        };
        let sign_in = |username: &'static str, password: &'static str| {
            let login = Request::builder().method("POST").uri("/api/login").header("content-type", "application/json").header("x-ownnas", "1")
                .body(Body::from(json!({ "username": username, "password": password }).to_string())).unwrap();
            let response = app.clone().oneshot(login);
            async move { response.await.unwrap().headers()[header::SET_COOKIE].to_str().unwrap().split(';').next().unwrap().to_string() }
        };
        let (ada, bo) = (sign_in("ada", "longenough").await, sign_in("bo", "longenough2").await);
        let mcp = |token: String, method: &'static str| Request::builder().method("POST").uri("/mcp").header("authorization", format!("Bearer {token}")).header("content-type", "application/json")
            .body(Body::from(json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": {} }).to_string())).unwrap();
        let form = |body: String| Request::builder().method("POST").uri("/oauth/token").header("content-type", "application/x-www-form-urlencoded").body(Body::from(body)).unwrap();
        let approve = |cookie: String, body: serde_json::Value| Request::builder().method("POST").uri("/api/oauth/approve").header("cookie", cookie).header("x-ownnas", "1")
            .header("content-type", "application/json").body(Body::from(body.to_string())).unwrap();

        // Without a key, /mcp says where to sign in, and the metadata says how.
        let (status, headers, _) = send(Request::builder().method("POST").uri("/mcp").header("content-type", "application/json").body(Body::from("{}")).unwrap()).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert!(headers[header::WWW_AUTHENTICATE].to_str().unwrap().contains("/.well-known/oauth-protected-resource"));
        let (_, _, resource) = send(Request::builder().uri("/.well-known/oauth-protected-resource").body(Body::empty()).unwrap()).await;
        assert!(resource["resource"].as_str().unwrap().ends_with("/mcp"));
        let (_, _, server) = send(Request::builder().uri("/.well-known/oauth-authorization-server").body(Body::empty()).unwrap()).await;
        assert_eq!(server["code_challenge_methods_supported"], json!(["S256"]));

        // The client registers itself, and the browser goes to the approval page.
        let redirect = "https://claude.ai/api/mcp/auth_callback";
        let (status, _, client) = send(Request::builder().method("POST").uri("/oauth/register").header("content-type", "application/json")
            .body(Body::from(json!({ "client_name": "Claude", "redirect_uris": [redirect] }).to_string())).unwrap()).await;
        assert_eq!(status, StatusCode::CREATED, "{client}");
        let client_id = client["client_id"].as_str().unwrap().to_string();
        let verifier = "a-verifier-long-enough-for-pkce-0123456789abcdef";
        let challenge = crate::oauth::base64url_for_tests(&<sha2::Sha256 as sha2::Digest>::digest(verifier.as_bytes()));
        let request = json!({ "client_id": client_id, "redirect_uri": redirect, "code_challenge": challenge, "code_challenge_method": "S256", "state": "xyz", "response_type": "code", "scope": "mcp" });
        let query = with_params("/oauth/authorize", &[("client_id", &client_id), ("redirect_uri", redirect), ("code_challenge", &challenge), ("code_challenge_method", "S256"), ("state", "xyz"), ("response_type", "code")]);
        let (status, headers, _) = send(Request::builder().uri(&query).body(Body::empty()).unwrap()).await;
        assert_eq!(status, StatusCode::FOUND);
        assert!(headers[header::LOCATION].to_str().unwrap().starts_with("/#oauth?"));

        // Only an administrator approves, choosing what its key may use as when a key is made.
        let mut answer = request.clone();
        answer["scopes"] = json!({ "files": true, "journal": true });
        answer["folders"] = json!(["Docs"]);
        let (status, _, _) = send(approve(bo.clone(), answer.clone())).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        let (status, _, approved) = send(approve(ada.clone(), answer)).await;
        assert_eq!(status, StatusCode::OK, "{approved}");
        let back = approved["redirect"].as_str().unwrap();
        assert!(back.starts_with(redirect) && back.contains("state=xyz"), "{back}");
        let code = back.split("code=").nth(1).unwrap().split('&').next().unwrap().to_string();

        // A wrong verifier gets nothing, and the code is then spent.
        let exchange = |code: &str, verifier: &str| form(format!("grant_type=authorization_code&code={code}&client_id={client_id}&redirect_uri={}&code_verifier={verifier}", with_params("", &[("u", redirect)]).trim_start_matches("?u=")));
        let (status, _, refused) = send(exchange(&code, "not-the-verifier")).await;
        assert_eq!((status, refused["error"].clone()), (StatusCode::BAD_REQUEST, json!("invalid_grant")));
        let (status, _, _) = send(exchange(&code, verifier)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);

        // Again, rightly: a token that works on /mcp with the tools of the scopes chosen.
        let (_, _, approved) = send(approve(ada.clone(), { let mut again = request.clone(); again["scopes"] = json!({ "files": true, "journal": true }); again["folders"] = json!(["Docs"]); again })).await;
        let code = approved["redirect"].as_str().unwrap().split("code=").nth(1).unwrap().split('&').next().unwrap().to_string();
        let (status, _, tokens) = send(exchange(&code, verifier)).await;
        assert_eq!(status, StatusCode::OK, "{tokens}");
        let access = tokens["access_token"].as_str().unwrap().to_string();
        let (status, _, tools) = send(mcp(access.clone(), "tools/list")).await;
        assert_eq!(status, StatusCode::OK);
        let names: Vec<&str> = tools["result"]["tools"].as_array().unwrap().iter().filter_map(|tool| tool["name"].as_str()).collect();
        assert!(names.contains(&"list_folder") && names.contains(&"journal_log"), "{names:?}");
        assert!(!names.contains(&"move"), "{names:?}");
        let keys = crate::agent_keys::list(&state.db.lock().unwrap()).unwrap();
        let key = keys.iter().find(|key| key.name == "Claude (connected)").unwrap();
        assert!(key.scopes.files && key.scopes.journal && !key.scopes.organise);

        // A refresh turns the secret over: the new token works, the old one no longer.
        let refresh = tokens["refresh_token"].as_str().unwrap();
        let (status, _, renewed) = send(form(format!("grant_type=refresh_token&refresh_token={refresh}&client_id={client_id}"))).await;
        assert_eq!(status, StatusCode::OK, "{renewed}");
        assert_eq!(send(mcp(access, "tools/list")).await.0, StatusCode::UNAUTHORIZED);
        assert_eq!(send(mcp(renewed["access_token"].as_str().unwrap().to_string(), "tools/list")).await.0, StatusCode::OK);

        // Don't allow: the client hears access_denied, and no key is made.
        let mut refusal = request.clone();
        refusal["deny"] = json!(true);
        let (_, _, denied) = send(approve(ada.clone(), refusal)).await;
        assert!(denied["redirect"].as_str().unwrap().contains("error=access_denied"));
        assert_eq!(crate::agent_keys::list(&state.db.lock().unwrap()).unwrap().len(), keys.len());
    }
}
