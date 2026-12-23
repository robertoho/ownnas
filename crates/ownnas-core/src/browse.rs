//! Browsing a server: who is signed in, folder listings, and thumbnails.
use std::fs;
use std::io::{Read, Write};
use std::path::Path;

use serde::Deserialize;

use crate::api::{Api, ApiError, Fetch};
use crate::manage::{Counted, Progress};

/// Thumbnails are small PNGs; anything bigger than this is not one.
const THUMBNAIL_LIMIT: u64 = 8 * 1024 * 1024;

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    pub username: String,
    pub admin: bool,
    pub readonly: bool,
    pub version: String,
    pub root_name: String,
    /// Terminals are turned on and this account may open them.
    #[serde(default)]
    pub terminal: bool,
    /// The installation's own id, the same at any address (`None` from servers before it).
    #[serde(default)]
    pub server_id: Option<String>,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub name: String,
    /// Path relative to the server's shared folder.
    pub path: String,
    pub dir: bool,
    pub size: u64,
    /// Seconds since the Unix epoch.
    pub modified: i64,
    /// The same to the millisecond (0 from servers before it), the version sync compares.
    #[serde(default)]
    pub mtime_ms: i64,
    /// The server's file kind, such as "image", "video", "audio", "text", or "pdf".
    pub kind: String,
    /// The server can make a thumbnail for it.
    pub thumb: bool,
    /// Protected from deletion: "self", "contents" (a folder and everything in it), or
    /// "inside" a protected folder.
    #[serde(default)]
    pub protected: Option<String>,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Folder {
    pub path: String,
    pub parent: Option<String>,
    pub root_name: String,
    pub entries: Vec<Entry>,
    /// The server stopped listing at its limit; `entries` is not everything.
    pub truncated: bool,
}

fn io_err(err: std::io::Error) -> ApiError {
    ApiError::Other(err.to_string())
}

impl Api {
    pub fn account(&self) -> Result<Account, ApiError> {
        let response = self.asking("GET", "/api/me").fetch()?;
        response.into_json().map_err(io_err)
    }

    /// How large a file on the server is, to confirm an upload arrived whole.
    pub fn file_size(&self, path: &str) -> Result<u64, ApiError> {
        let response = self.asking("GET", "/api/meta").query("path", path).fetch()?;
        let meta: serde_json::Value = response.into_json().map_err(io_err)?;
        meta["size"].as_u64().ok_or_else(|| ApiError::Other("The server did not say how large the file is".into()))
    }

    /// Lists one folder (`""` for the shared folder itself).
    pub fn list(&self, path: &str) -> Result<Folder, ApiError> {
        self.list_with(path, false)
    }

    /// Lists one folder, with hidden files (names starting with a dot) when `hidden`.
    pub fn list_with(&self, path: &str, hidden: bool) -> Result<Folder, ApiError> {
        self.listing(path, hidden, &[])
    }

    /// Lists one folder whole, however much is in it. An older server still stops at
    /// its limit: then `truncated` says that something missing here may well be there.
    pub fn list_all(&self, path: &str, hidden: bool) -> Result<Folder, ApiError> {
        self.listing(path, hidden, &[("all", "1")])
    }

    /// Looks for one file or folder: the listing of `folder` with `name` in it if it is there
    /// (an older server lists the others too). Not in it means not there, unless
    /// `truncated`: then the server could not tell.
    pub fn list_one(&self, folder: &str, name: &str, hidden: bool) -> Result<Folder, ApiError> {
        let mut listing = self.listing(folder, hidden, &[("all", "1"), ("name", name)])?;
        if !listing.truncated || (!hidden && name.starts_with('.')) || listing.entries.iter().any(|entry| entry.name == name) {
            return Ok(listing);
        }
        // Past where an older server stops listing. It does tell the version of one file, along
        // with its contents, which are not read here. (Of a folder it does not.)
        let path = if folder.is_empty() { name.to_string() } else { format!("{folder}/{name}") };
        match self.download(&path) {
            Ok((_, stamp)) => listing.entries.push(Entry {
                name: name.to_string(),
                path,
                dir: false,
                size: stamp.size,
                modified: stamp.mtime / 1000,
                mtime_ms: stamp.mtime,
                kind: String::new(),
                thumb: false,
                protected: None,
            }),
            Err(ApiError::NotFound) => listing.truncated = false,
            Err(ApiError::Unauthorized) => return Err(ApiError::Unauthorized),
            Err(_) => {}
        }
        Ok(listing)
    }

    fn listing(&self, path: &str, hidden: bool, more: &[(&str, &str)]) -> Result<Folder, ApiError> {
        let mut request = self.asking("GET", "/api/list").query("path", path);
        if hidden {
            request = request.query("hidden", "1");
        }
        for (key, value) in more {
            request = request.query(key, value);
        }
        let response = request.fetch()?;
        response.into_json().map_err(io_err)
    }

    /// Downloads a folder as a ZIP the server makes, to `destination`. Returns its size.
    pub fn zip_to(&self, path: &str, destination: &Path, progress: Progress) -> Result<u64, ApiError> {
        let response = self.request("GET", "/api/zip").query("path", path).fetch()?;
        let temp = destination.with_extension("part");
        let cancelled = std::cell::Cell::new(false);
        let watch = |done: u64| {
            let go_on = progress(done);
            cancelled.set(!go_on);
            go_on
        };
        let written = (|| {
            let mut file = fs::File::create(&temp)?;
            let written = std::io::copy(&mut Counted::new(response.into_reader(), &watch), &mut file)?;
            file.flush()?;
            Ok::<u64, std::io::Error>(written)
        })()
        .map_err(|err| {
            let _ = fs::remove_file(&temp);
            if cancelled.get() { ApiError::Cancelled } else { ApiError::Other(format!("Could not save the zip: {err}")) }
        })?;
        fs::rename(&temp, destination).map_err(|err| ApiError::Other(format!("Could not save the zip: {err}")))?;
        Ok(written)
    }

    /// PNG bytes of a file's thumbnail.
    pub fn thumbnail(&self, path: &str) -> Result<Vec<u8>, ApiError> {
        let response = self
            .request("GET", "/api/thumb")
            .query("path", path)
            .fetch()?;
        let mut bytes = Vec::new();
        response
            .into_reader()
            .take(THUMBNAIL_LIMIT)
            .read_to_end(&mut bytes)
            .map_err(io_err)?;
        Ok(bytes)
    }

    /// Downloads a file to `destination`, replacing it only once every byte has arrived.
    /// Returns the number of bytes written.
    pub fn download_to(&self, path: &str, destination: &Path, progress: Progress) -> Result<u64, ApiError> {
        let (reader, stamp) = self.download(path)?;
        let temp = destination.with_extension("part");
        let cancelled = std::cell::Cell::new(false);
        let watch = |done: u64| {
            let go_on = progress(done);
            cancelled.set(!go_on);
            go_on
        };
        let written = (|| {
            let mut file = fs::File::create(&temp)?;
            let written = std::io::copy(&mut Counted::new(reader, &watch), &mut file)?;
            file.flush()?;
            Ok::<u64, std::io::Error>(written)
        })()
        .map_err(|err| {
            let _ = fs::remove_file(&temp);
            if cancelled.get() { ApiError::Cancelled } else { ApiError::Other(format!("Could not save the file: {err}")) }
        })?;
        if written != stamp.size {
            let _ = fs::remove_file(&temp);
            return Err(ApiError::Other("The download was cut short".into()));
        }
        fs::rename(&temp, destination).map_err(|err| ApiError::Other(format!("Could not save the file: {err}")))?;
        Ok(written)
    }
}

/// Turns what someone typed ("nas.local:8787", "https://nas.example/") into a server address.
/// Plain HTTP is assumed without a scheme, since that is how a fresh OwnNAS listens.
pub fn normalize_address(input: &str) -> Result<String, String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err("Enter the server's address".into());
    }
    let (scheme, rest) = match trimmed.split_once("://") {
        Some((scheme, rest)) => (scheme.to_ascii_lowercase(), rest),
        None => ("http".to_string(), trimmed),
    };
    if scheme != "http" && scheme != "https" {
        return Err("The address must start with http:// or https://".into());
    }
    let rest = rest.trim_end_matches('/');
    if rest.is_empty() || rest.contains(char::is_whitespace) {
        return Err("That is not a server address".into());
    }
    Ok(format!("{scheme}://{rest}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_get_a_scheme_and_lose_trailing_slashes() {
        assert_eq!(normalize_address(" nas.local:8787/ ").unwrap(), "http://nas.local:8787");
        assert_eq!(normalize_address("https://nas.example/").unwrap(), "https://nas.example");
        assert!(normalize_address("").is_err());
        assert!(normalize_address("ftp://nas").is_err());
        assert!(normalize_address("http://").is_err());
        assert!(normalize_address("nas local").is_err());
    }

    #[test]
    fn listings_parse_and_ignore_extra_fields() {
        let folder: Folder = serde_json::from_str(
            r#"{"path":"Photos","parent":"","rootName":"media","truncated":false,"total":1,
                "entries":[{"name":"a.jpg","path":"Photos/a.jpg","dir":false,"size":3,"modified":5,
                "created":1,"kind":"image","thumb":true,"tags":["x"]}]}"#,
        )
        .unwrap();
        assert_eq!(folder.parent.as_deref(), Some(""));
        assert_eq!(folder.entries[0].kind, "image");
        assert!(folder.entries[0].thumb);
    }

    /// A server that lists only `a.txt` of a bigger folder, whatever it is asked, as those
    /// before `all` and `name` do. It knows the version of `Big/z.txt`; `Big/sub` is a folder.
    fn older_server() -> Api {
        use std::io::{BufRead, BufReader};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut lines = BufReader::new(stream.try_clone().unwrap()).lines().map_while(Result::ok);
                let asked = lines.next().unwrap_or_default();
                while lines.next().is_some_and(|line| !line.is_empty()) {}
                let (status, more, body) = if asked.starts_with("GET /api/list?") {
                    ("200 OK", "", r#"{"path":"Big","parent":"","rootName":"media","truncated":true,"total":6000,"entries":[{"name":"a.txt","path":"Big/a.txt","dir":false,"size":3,"modified":5,"mtimeMs":5001,"kind":"text","thumb":false}]}"#)
                } else if asked.contains("z.txt") {
                    ("200 OK", "x-ownnas-size: 4\r\nx-ownnas-mtime: 7008\r\n", "zzzz")
                } else if asked.contains("sub") {
                    ("400 Bad Request", "", r#"{"error":"That path is a folder"}"#)
                } else {
                    ("404 Not Found", "", "{}")
                };
                let _ = write!(stream, "HTTP/1.1 {status}\r\n{more}Content-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            }
        });
        Api::new(&format!("http://{address}"), Some("token".into()), None).unwrap()
    }

    #[test]
    fn one_item_of_a_listing_an_older_server_cut_short() {
        let api = older_server();
        assert!(api.list_all("Big", true).unwrap().truncated);
        let find = |name: &str, hidden: bool| {
            let listing = api.list_one("Big", name, hidden).unwrap();
            (listing.entries.into_iter().find(|entry| entry.path == format!("Big/{name}")).map(|entry| (entry.size, entry.mtime_ms)), listing.truncated)
        };
        assert_eq!(find("a.txt", true), (Some((3, 5001)), true));
        assert_eq!(find("z.txt", true), (Some((4, 7008)), true), "past the limit, asked for by itself");
        assert_eq!(find("gone.txt", true), (None, false), "known not to be there");
        assert_eq!(find("sub", true), (None, true), "a folder: it may be there");
        assert_eq!(find(".z.txt", false), (None, true), "hidden files were not asked for");
    }
}
