//! HTTP client for the OwnNAS sync API.
use std::io::Read;
use std::sync::Arc;
use std::time::Duration;

use serde::Deserialize;
use serde_json::json;

use crate::model::{Node, Stamp};
use crate::trust::{client_config, untrusted, Trust};

pub struct Api {
    agent: ureq::Agent,
    pub(crate) server: String,
    pub(crate) token: Option<String>,
    /// Also used for terminal WebSockets, so they trust the same certificates.
    pub(crate) tls: Arc<rustls::ClientConfig>,
    /// Extra headers for a reverse proxy, sent with every request (terminals too).
    pub(crate) headers: Vec<(String, String)>,
}

#[derive(Deserialize)]
struct RemoteEntry {
    path: String,
    dir: bool,
    size: u64,
    mtime: i64,
}

#[derive(Deserialize)]
struct TreeResponse {
    readonly: bool,
    entries: Vec<RemoteEntry>,
}

#[derive(Deserialize)]
struct EntryResponse {
    entry: RemoteEntry,
}

pub struct Tree {
    pub readonly: bool,
    /// Paths relative to the synced remote folder.
    pub nodes: Vec<(String, Node)>,
}

#[derive(Debug)]
pub enum ApiError {
    /// The server no longer has what the client based its change on.
    Conflict,
    Unauthorized,
    NotFound,
    /// The server's HTTPS certificate is not trusted; offer to trust it (see `trust`).
    Untrusted,
    /// Terminals have their own password; unlock them with it first.
    Locked,
    /// The caller stopped the transfer.
    Cancelled,
    /// Sign-in needs a two-factor code (an authenticator code or a recovery code), or the one
    /// sent was wrong. Holds the server's message; ask for a code and call [`Api::login`] again.
    TwoFactor(String),
    Other(String),
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ApiError::Conflict => write!(f, "changed on the server"),
            ApiError::Unauthorized => write!(f, "the server rejected the sign-in token; run `ownnas-sync setup` again"),
            ApiError::NotFound => write!(f, "not found on the server"),
            ApiError::Locked => write!(f, "enter the terminal password"),
            ApiError::Untrusted => write!(f, "the server's certificate is not trusted"),
            ApiError::Cancelled => write!(f, "cancelled"),
            ApiError::TwoFactor(message) => write!(f, "{message}"),
            ApiError::Other(message) => write!(f, "{message}"),
        }
    }
}

pub(crate) fn map_err(err: ureq::Error) -> ApiError {
    match err {
        ureq::Error::Status(401, _) => ApiError::Unauthorized,
        ureq::Error::Status(404, _) => ApiError::NotFound,
        ureq::Error::Status(409, _) => ApiError::Conflict,
        ureq::Error::Status(code, response) => {
            let body = response.into_json::<serde_json::Value>().unwrap_or_default();
            if body["locked"] == true {
                return ApiError::Locked;
            }
            let message = body["error"].as_str().map(str::to_string).unwrap_or_else(|| format!("HTTP {code}"));
            ApiError::Other(message)
        }
        ureq::Error::Transport(transport) if untrusted(&transport) => ApiError::Untrusted,
        ureq::Error::Transport(transport) => ApiError::Other(transport.to_string()),
    }
}

fn base_param(base: Option<Stamp>) -> String {
    match base {
        Some(stamp) => format!("{}:{}", stamp.size, stamp.mtime),
        None => "none".to_string(),
    }
}

/// Sends a request without a body, once more on a fresh connection when a pooled one turns
/// out to be dead: phones and NATs drop idle connections, and ureq does not always notice.
pub trait Fetch {
    fn fetch(self) -> Result<ureq::Response, ApiError>;
}

impl Fetch for ureq::Request {
    fn fetch(self) -> Result<ureq::Response, ApiError> {
        match self.clone().call() {
            Err(ureq::Error::Transport(transport)) if transport.kind() == ureq::ErrorKind::Io => self.call().map_err(map_err),
            other => other.map_err(map_err),
        }
    }
}

/// How long a short answer may take: more than the change feed's longest wait (55 s).
pub(crate) const ANSWER_DEADLINE: Duration = Duration::from_secs(120);

impl Api {
    /// `ca_pem` adds a private CA (such as the one `ownnas tls` generates) to the public roots.
    pub fn new(server: &str, token: Option<String>, ca_pem: Option<&[u8]>) -> Result<Self, String> {
        Self::with_trust(server, token, &Trust { ca_pem: ca_pem.map(<[u8]>::to_vec), ..Trust::default() })
    }

    /// Like [`Api::new`], also accepting server certificates pinned by fingerprint, and sending
    /// the trust's extra headers.
    pub fn with_trust(server: &str, token: Option<String>, trust: &Trust) -> Result<Self, String> {
        let tls = client_config(trust)?;
        let agent = ureq::AgentBuilder::new()
            .tls_config(tls.clone())
            .timeout_connect(Duration::from_secs(15))
            .timeout_read(Duration::from_secs(120))
            // Enough for transfers running side by side to reuse their connections.
            .max_idle_connections_per_host(64)
            .build();
        Ok(Self {
            agent,
            server: server.trim_end_matches('/').to_string(),
            token,
            tls,
            headers: trust.sent_headers(),
        })
    }

    fn url(&self, path: &str) -> String {
        format!("{}{}", self.server, path)
    }

    /// Sends a JSON POST. ureq retries GET and DELETE when a pooled connection turns out to be
    /// dead (phones and NATs drop idle ones), but not POST, so this does it here: the request
    /// never reached the server in that case, so sending it again is safe.
    pub(crate) fn post_json(&self, path: &str, body: serde_json::Value) -> Result<ureq::Response, ApiError> {
        self.post_json_raw(path, &body).map_err(map_err)
    }

    /// [`Api::post_json`] without turning the error into an [`ApiError`].
    fn post_json_raw(&self, path: &str, body: &serde_json::Value) -> Result<ureq::Response, ureq::Error> {
        match self.request("POST", path).send_json(body) {
            Err(ureq::Error::Transport(transport)) if transport.kind() == ureq::ErrorKind::Io => {
                self.request("POST", path).send_json(body)
            }
            other => other,
        }
    }

    /// [`Api::request`] for a short answer (JSON, a listing, the change feed): it gives up after
    /// [`ANSWER_DEADLINE`]. ureq drops `timeout_read` from a connection it takes from its pool,
    /// so without a deadline a reused connection that died quietly (the Mac slept, the network
    /// changed) waits for ever; this is what stopped the Mac app following the change feed.
    pub(crate) fn asking(&self, method: &str, path: &str) -> ureq::Request {
        self.request(method, path).timeout(ANSWER_DEADLINE)
    }

    pub(crate) fn request(&self, method: &str, path: &str) -> ureq::Request {
        let mut request = self.agent.request(method, &self.url(path));
        for (name, value) in &self.headers {
            request = request.set(name, value);
        }
        match &self.token {
            Some(token) => request.set("Authorization", &format!("Bearer {token}")),
            None => request.set("x-ownnas", "1"),
        }
    }

    /// Signs in and returns a session token. `code` is the two-factor code (6 digits from an
    /// authenticator app, or a recovery code like `k7dm-29xq`) for an account that has it on;
    /// without one, such an account answers [`ApiError::TwoFactor`]. A wrong password or code
    /// comes back with the server's own message.
    pub fn login(&self, username: &str, password: &str, code: Option<&str>) -> Result<String, ApiError> {
        let mut body = json!({ "username": username, "password": password, "token": true });
        if let Some(code) = code.map(str::trim).filter(|code| !code.is_empty()) {
            body["code"] = json!(code);
        }
        let response = match self.post_json_raw("/api/login", &body) {
            Ok(response) => response,
            Err(ureq::Error::Status(code @ (401 | 429), response)) => {
                let body = response.into_json::<serde_json::Value>().unwrap_or_default();
                let message = body["error"].as_str().map(str::to_string).unwrap_or_else(|| format!("HTTP {code}"));
                return Err(if body["twoFactor"] == true { ApiError::TwoFactor(message) } else { ApiError::Other(message) });
            }
            Err(err) => return Err(map_err(err)),
        };
        let body: serde_json::Value = response.into_json().map_err(|err| ApiError::Other(err.to_string()))?;
        body["token"]
            .as_str()
            .map(str::to_string)
            .ok_or_else(|| ApiError::Other("This OwnNAS server is too old for sync; update it first".into()))
    }

    /// [`Api::login`] for command-line tools. When the account wants a two-factor code and
    /// `code` (their `--code`) was not given, asks for one on the terminal, up to three times;
    /// without a terminal it says to pass `--code`.
    pub fn login_on_terminal(&self, username: &str, password: &str, code: Option<&str>) -> Result<String, ApiError> {
        use std::io::{BufRead, IsTerminal, Write};
        let mut message = match self.login(username, password, code) {
            Err(ApiError::TwoFactor(message)) if code.is_none() => message,
            other => return other,
        };
        if !std::io::stdin().is_terminal() {
            return Err(ApiError::TwoFactor(format!("{message}. Pass it with --code.")));
        }
        for _ in 0..3 {
            eprint!("{message}\nTwo-factor code (or a recovery code): ");
            let _ = std::io::stderr().flush();
            let mut line = String::new();
            std::io::stdin().lock().read_line(&mut line).map_err(|err| ApiError::Other(err.to_string()))?;
            if line.trim().is_empty() {
                break;
            }
            match self.login(username, password, Some(line.trim())) {
                Err(ApiError::TwoFactor(again)) => message = again,
                other => return other,
            }
        }
        Err(ApiError::TwoFactor(message))
    }

    pub fn logout(&self) -> Result<(), ApiError> {
        self.post_json("/api/logout", json!({}))?;
        Ok(())
    }

    /// Lists everything under `remote_root`, with paths made relative to it.
    pub fn tree(&self, remote_root: &str) -> Result<Tree, ApiError> {
        let response = self
            .request("GET", "/api/sync/tree")
            .query("path", remote_root)
            .fetch()?;
        let body: TreeResponse = response.into_json().map_err(|err| ApiError::Other(err.to_string()))?;
        let prefix = if remote_root.is_empty() { String::new() } else { format!("{remote_root}/") };
        let nodes = body
            .entries
            .into_iter()
            .filter_map(|entry| {
                let rel = entry.path.strip_prefix(&prefix)?.to_string();
                Some((rel, node_of(&entry)))
            })
            .collect();
        Ok(Tree { readonly: body.readonly, nodes })
    }

    /// Streams a file. Returns the reader and the server's stamp for those bytes.
    pub fn download(&self, path: &str) -> Result<(Box<dyn Read + Send + Sync>, Stamp), ApiError> {
        let response = self
            .request("GET", "/api/sync/file")
            .query("path", path)
            .fetch()?;
        let header = |name: &str| response.header(name).and_then(|value| value.parse::<i64>().ok());
        let stamp = match (header("x-ownnas-size"), header("x-ownnas-mtime")) {
            (Some(size), Some(mtime)) => Stamp { size: size as u64, mtime },
            _ => return Err(ApiError::Other("The server did not send a file version".into())),
        };
        Ok((response.into_reader(), stamp))
    }

    /// Streams a file from byte `from` on. Returns the reader, the server's stamp for the whole
    /// file, and where the bytes really start: 0 from a server that sends the file from the top.
    pub fn download_from(&self, path: &str, from: u64) -> Result<(Box<dyn Read + Send + Sync>, Stamp, u64), ApiError> {
        let mut request = self.request("GET", "/api/sync/file").query("path", path);
        if from > 0 {
            request = request.set("Range", &format!("bytes={from}-"));
        }
        let response = request.fetch()?;
        let header = |name: &str| response.header(name).and_then(|value| value.parse::<i64>().ok());
        let stamp = match (header("x-ownnas-size"), header("x-ownnas-mtime")) {
            (Some(size), Some(mtime)) => Stamp { size: size as u64, mtime },
            _ => return Err(ApiError::Other("The server did not send a file version".into())),
        };
        let start = if response.status() == 206 {
            response
                .header("content-range")
                .and_then(|range| range.strip_prefix("bytes "))
                .and_then(|range| range.split('-').next())
                .and_then(|start| start.parse().ok())
                .ok_or_else(|| ApiError::Other("The server sent a part of the file without saying which".into()))?
        } else {
            0
        };
        Ok((response.into_reader(), stamp, start))
    }

    /// Uploads a file if the server still has `base` (`None` = nothing) at `path`.
    pub fn upload(
        &self,
        path: &str,
        base: Option<Stamp>,
        mtime: i64,
        size: u64,
        body: impl Read,
    ) -> Result<Stamp, ApiError> {
        self.send_file(self.request("PUT", "/api/sync/file"), path, base, mtime, size, body)
    }

    /// Like [`Api::upload`], for many files in a row: the server does not make sure of each on its
    /// disk, which is what takes the time. [`Api::flush`] does that for all of them afterwards,
    /// and until it has answered they could be lost if the server loses power.
    pub fn upload_unflushed(&self, path: &str, base: Option<Stamp>, mtime: i64, size: u64, body: impl Read) -> Result<Stamp, ApiError> {
        self.send_file(self.request("PUT", "/api/sync/file").query("flush", "later"), path, base, mtime, size, body)
    }

    /// Asks the server to make sure of what [`Api::upload_unflushed`] sent. A server from before
    /// this made sure of each file as it arrived, so there is nothing to ask of it.
    pub fn flush(&self) -> Result<(), ApiError> {
        // It can take minutes after a lot of writing to a slow disk.
        let request = self.request("POST", "/api/sync/flush").timeout(Duration::from_secs(60 * 60));
        match request.send_json(json!({})).map_err(map_err) {
            Ok(_) | Err(ApiError::NotFound) => Ok(()),
            Err(err) => Err(err),
        }
    }

    fn send_file(&self, request: ureq::Request, path: &str, base: Option<Stamp>, mtime: i64, size: u64, body: impl Read) -> Result<Stamp, ApiError> {
        let response = request
            .query("path", path)
            .query("base", &base_param(base))
            .query("mtime", &mtime.to_string())
            .set("Content-Type", "application/octet-stream")
            .set("Content-Length", &size.to_string())
            .send(body)
            .map_err(map_err)?;
        let body: EntryResponse = response.into_json().map_err(|err| ApiError::Other(err.to_string()))?;
        Ok(node_of(&body.entry).stamp)
    }

    pub fn mkdir(&self, path: &str) -> Result<(), ApiError> {
        self.post_json("/api/sync/mkdir", json!({ "path": path }))?;
        Ok(())
    }

    /// Deletes a file (`Some(stamp)`) or an empty folder (`None`). Files go to the server's Trash.
    pub fn delete(&self, path: &str, base: Option<Stamp>) -> Result<(), ApiError> {
        let base = match base {
            Some(stamp) => base_param(Some(stamp)),
            None => "dir".to_string(),
        };
        self.post_json("/api/sync/delete", json!({ "path": path, "base": base }))?;
        Ok(())
    }

    pub fn sha256(&self, path: &str) -> Result<String, ApiError> {
        let response = self
            .request("GET", "/api/hash")
            .query("path", path)
            .fetch()?;
        let body: serde_json::Value = response.into_json().map_err(|err| ApiError::Other(err.to_string()))?;
        body["sha256"]
            .as_str()
            .map(str::to_string)
            .ok_or_else(|| ApiError::Other("The server did not return a hash".into()))
    }
}

fn node_of(entry: &RemoteEntry) -> Node {
    Node {
        dir: entry.dir,
        stamp: Stamp {
            size: if entry.dir { 0 } else { entry.size },
            mtime: if entry.dir { 0 } else { entry.mtime },
        },
    }
}
