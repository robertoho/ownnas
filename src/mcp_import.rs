//! `import_url`: the server fetches a file from the web into the library itself, so a big file
//! never passes through the agent. It is streamed to disk (never held in memory whole), with its
//! SHA-256 worked out on the way.
//!
//! Only public addresses may be fetched, also after each redirect, so an agent cannot make the
//! server reach into its own network (the router, other machines, NetBird peers, this machine).
//! `--agent-import-allow` lets some host names or networks through anyway.

use crate::agent_keys::AgentKey;
use crate::http::AppState;
use crate::mcp::{allowed, blocking, failed, Args, Stop};
use crate::mcp_organise::{done, Done};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
use std::sync::Arc;
use std::time::Duration;

/// The largest file fetched for a key with no upload limit of its own.
pub const MOST_MB: u64 = 2048;
const MOST_REDIRECTS: u32 = 5;
const MOST_HEADERS: usize = 20;

pub fn tool() -> Value {
    json!({
        "name": "import_url",
        "title": "Import a file from a web address",
        "description": "Fetches a file from an http or https address straight into a folder: the server downloads it, so nothing passes through this conversation, whatever its size. Answers with the saved path, size, sha256 and type. Redirects are followed. Only public addresses can be fetched (not the local network or this machine, unless the server allows some). The largest file is the key's upload limit, or 2 GB. A name already taken gets a number added, unless replace is true; what a replaced file held is kept in its history. A big file takes a while: if the call times out, the download goes on, so look for the file a little later.",
        "inputSchema": { "type": "object", "required": ["url", "path"], "properties": {
            "url": { "type": "string", "description": "The http or https address of the file." },
            "path": { "type": "string", "description": "The folder to save it in." },
            "name": { "type": "string", "description": "The file's name, with its extension. Leave out to take it from the address." },
            "headers": { "type": "object", "additionalProperties": { "type": "string" }, "description": "HTTP headers to send, such as {\"Authorization\": \"Bearer …\"} for a file that needs signing in." },
            "replace": { "type": "boolean", "description": "Replace a file with that name." },
        } },
        "annotations": { "readOnlyHint": false, "destructiveHint": false, "idempotentHint": false, "openWorldHint": true },
    })
}

/// Host names and networks that may be fetched though they are not public, from
/// `--agent-import-allow`.
#[derive(Clone, Debug, Default)]
pub struct Allowed {
    hosts: Vec<String>,
    nets: Vec<crate::guard::Net>,
}

impl Allowed {
    pub fn parse(list: &[String]) -> Result<Self, String> {
        let mut allowed = Self::default();
        for item in list.iter().map(|item| item.trim()).filter(|item| !item.is_empty()) {
            match crate::guard::Net::parse(item) {
                Ok(net) => allowed.nets.push(net),
                Err(_) if item.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-') => allowed.hosts.push(item.to_ascii_lowercase()),
                Err(err) => return Err(err),
            }
        }
        Ok(allowed)
    }

    fn host(&self, host: &str) -> bool {
        let host = host.trim_end_matches('.').to_ascii_lowercase();
        self.hosts.iter().any(|allowed| host == *allowed || host.ends_with(&format!(".{allowed}")))
    }

    fn address(&self, ip: IpAddr) -> bool {
        self.nets.iter().any(|net| net.contains(ip))
    }
}

/// Whether an address is on the public internet: not this machine, a private or shared network
/// (such as NetBird's 100.64.0.0/10), link-local, multicast or reserved.
pub fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, ..] = ip.octets();
            !(ip.is_loopback()
                || ip.is_private()
                || ip.is_link_local()
                || ip.is_unspecified()
                || ip.is_broadcast()
                || ip.is_multicast()
                || ip.is_documentation()
                || a == 0
                || (a == 100 && (64..128).contains(&b))
                || (a == 192 && b == 0 && ip.octets()[2] == 0)
                || (a == 198 && (b == 18 || b == 19))
                || a >= 240)
        }
        IpAddr::V6(ip) => {
            if let Some(v4) = ip.to_ipv4_mapped() {
                return public(IpAddr::V4(v4));
            }
            let first = ip.segments()[0];
            !(ip.is_loopback()
                || ip.is_unspecified()
                || ip.is_multicast()
                || (first & 0xfe00) == 0xfc00
                || (first & 0xffc0) == 0xfe80
                || first == 0x2001 && ip.segments()[1] == 0x0db8
                || first == 0x0064 && ip.segments()[1] == 0xff9b)
        }
    }
}

/// The addresses a host may be reached at: all of them for an allowed host, otherwise only
/// public ones (or allowed networks). Used for every connection, redirects included, and the
/// connection goes to an address checked here, so a name cannot change its answer in between.
fn resolve(allowed: &Allowed, host_port: &str) -> std::io::Result<Vec<SocketAddr>> {
    let host = host_port.rsplit_once(':').map_or(host_port, |(host, _)| host).trim_start_matches('[').trim_end_matches(']');
    let found: Vec<SocketAddr> = host_port.to_socket_addrs()?.collect();
    if allowed.host(host) {
        return Ok(found);
    }
    let usable: Vec<SocketAddr> = found.into_iter().filter(|addr| public(addr.ip()) || allowed.address(addr.ip())).collect();
    if usable.is_empty() {
        return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "not a public address"));
    }
    Ok(usable)
}

/// The file name an address ends in, decoded ("report%202026.pdf" is "report 2026.pdf").
fn name_from(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let path = rest.split(['?', '#']).next().unwrap_or_default();
    let last = path.split_once('/').map_or("", |(_, path)| path).trim_end_matches('/').rsplit('/').next().unwrap_or_default();
    let bytes = last.as_bytes();
    let mut decoded = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%' && at + 3 <= bytes.len() {
            if let Ok(byte) = u8::from_str_radix(&last[at + 1..at + 3], 16) {
                decoded.push(byte);
                at += 3;
                continue;
            }
        }
        decoded.push(bytes[at]);
        at += 1;
    }
    let name: String = String::from_utf8_lossy(&decoded).chars().filter(|c| !c.is_control() && *c != '/' && *c != '\\').collect();
    let name = name.trim().trim_start_matches('.').trim().to_string();
    if name.is_empty() { "download".to_string() } else { name }
}

/// The file name in a Content-Disposition header (`attachment; filename="a.pdf"`, or
/// `filename*=UTF-8''a%20b.pdf`), made safe to save under.
fn disposition_name(header: &str) -> Option<String> {
    let mut plain = None;
    for part in header.split(';').map(str::trim) {
        if let Some(encoded) = part.strip_prefix("filename*=") {
            let value = encoded.rsplit("''").next().unwrap_or(encoded).trim_matches('"');
            return Some(name_from(&format!("x://h/{value}"))).filter(|name| name != "download");
        }
        if let Some(value) = part.strip_prefix("filename=") {
            // Only the last part of a path, as a name for a file here.
            let value = value.trim_matches('"');
            plain = Some(value.rsplit(['/', '\\']).next().unwrap_or(value).replace('%', "%25"));
        }
    }
    plain.map(|value| name_from(&format!("x://h/{}", value.replace('/', "%2F")))).filter(|name| name != "download")
}

pub(crate) async fn import(state: &Arc<AppState>, key: &AgentKey, args: &Args<'_>) -> Result<Done, Stop> {
    let url = args.text("url").trim().to_string();
    let lower = url.to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return failed("Give an http or https address.");
    }
    let given = args.text("name").trim().to_string();
    if !given.is_empty() {
        crate::mcp_links::check_name(key, &given)?;
    }
    let mut headers = Vec::new();
    if let Some(given) = args.raw().get("headers") {
        let Some(given) = given.as_object() else { return failed("Give the headers as an object, such as {\"Authorization\": \"Bearer …\"}.") };
        if given.len() > MOST_HEADERS {
            return failed(&format!("Give at most {MOST_HEADERS} headers."));
        }
        for (header, value) in given {
            let Some(value) = value.as_str() else { return failed("Each header's value must be text.") };
            let valid = !header.is_empty() && header.bytes().all(|c| c.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&c));
            if !valid || value.contains(['\r', '\n']) || header.eq_ignore_ascii_case("host") || header.eq_ignore_ascii_case("content-length") {
                return failed(&format!("“{header}” cannot be sent."));
            }
            headers.push((header.clone(), value.to_string()));
        }
    }
    let place = allowed(state, key, &args.path()).await?;
    if !place.full.is_dir() {
        return failed("Save it into a folder.");
    }
    let replace = args.raw().get("replace").and_then(Value::as_bool).unwrap_or(false);
    let most = key.upload_mb.map_or(MOST_MB, u64::from) * 1024 * 1024;
    let (state, key) = (state.clone(), key.clone());
    let folder_rel = place.rel.clone();
    // All of it away from the async threads, and to the end even if the agent stops waiting.
    blocking(move || {
        let allowed = state.agent_import_allow.clone();
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(15))
            .timeout_read(Duration::from_secs(60))
            .timeout_write(Duration::from_secs(60))
            .redirects(MOST_REDIRECTS)
            .user_agent(concat!("OwnNAS/", env!("CARGO_PKG_VERSION")))
            .resolver(move |host_port: &str| resolve(&allowed, host_port))
            .build();
        let mut request = agent.get(&url);
        for (header, value) in &headers {
            request = request.set(header, value);
        }
        let response = match request.call() {
            Ok(response) => response,
            Err(ureq::Error::Status(code, _)) => return failed(&format!("The address answered {code}: the file was not fetched.")),
            Err(ureq::Error::Transport(err)) => {
                let text = err.to_string();
                return failed(if text.contains("not a public address") {
                    "That address is on a private network or this machine, which agents may not fetch from. The server's administrator can allow it with --agent-import-allow."
                } else if text.contains("redirect") {
                    "That address redirects too many times."
                } else {
                    "The address could not be reached."
                });
            }
        };
        if response.header("content-length").and_then(|length| length.parse::<u64>().ok()).is_some_and(|length| length > most) {
            return failed(&format!("That file is larger than this key may import ({} MB at most).", most / 1024 / 1024));
        }
        // The name given, or the one the server suggests, or the one the address ends in
        // (after any redirects).
        let name = if !given.is_empty() {
            given
        } else {
            response.header("content-disposition").and_then(disposition_name).unwrap_or_else(|| name_from(response.get_url()))
        };
        crate::mcp_links::check_name(&key, &name)?;
        let media = response.header("content-type").and_then(|value| value.split(';').next()).map(|value| value.trim().to_string()).filter(|value| !value.is_empty());
        let target = place.full.join(&name);
        let temp = crate::files::upload_temp(&target);
        let fetched = (|| {
            let mut out = std::fs::File::create(&temp).map_err(|_| Stop::Failed("Could not save the file.".to_string()))?;
            let mut reader = response.into_reader().take(most + 1);
            let mut hash = Sha256::new();
            let mut size: u64 = 0;
            let mut buffer = vec![0u8; 256 * 1024];
            loop {
                let read = reader.read(&mut buffer).map_err(|_| Stop::Failed("The download was interrupted.".to_string()))?;
                if read == 0 {
                    break;
                }
                size += read as u64;
                if size > most {
                    return failed(&format!("That file is larger than this key may import ({} MB at most).", most / 1024 / 1024));
                }
                hash.update(&buffer[..read]);
                out.write_all(&buffer[..read]).map_err(|_| Stop::Failed("Could not save the file.".to_string()))?;
            }
            out.sync_all().map_err(|_| Stop::Failed("Could not save the file.".to_string()))?;
            Ok((size, hex::encode(hash.finalize())))
        })();
        let (size, sha256) = match fetched {
            Ok(done) => done,
            Err(stop) => {
                let _ = std::fs::remove_file(&temp);
                return Err(stop);
            }
        };
        let rel_of = |file: &str| if folder_rel.is_empty() { file.to_string() } else { format!("{folder_rel}/{file}") };
        let (rel, undo, replaced) = if replace && target.is_file() {
            let rel = rel_of(&name);
            let version = match crate::mcp_write::keep(&state, &key, &target, &rel) {
                Ok(version) => version,
                Err(stop) => {
                    let _ = std::fs::remove_file(&temp);
                    return Err(stop);
                }
            };
            if std::fs::rename(&temp, &target).is_err() {
                let _ = std::fs::remove_file(&temp);
                return failed("Could not save the file.");
            }
            (rel.clone(), json!({ "kind": "version", "path": rel, "version": version }), true)
        } else {
            let saved = crate::mcp_links::place_new(&place.full, &name, &temp).map_err(|()| {
                let _ = std::fs::remove_file(&temp);
                Stop::Failed("Could not save the file.".to_string())
            })?;
            let rel = rel_of(&saved);
            (rel.clone(), json!({ "kind": "created", "path": rel }), false)
        };
        crate::mcp_write::after_write(&state, &key, "agent-import", &rel);
        let media = media.unwrap_or_else(|| mime_guess::from_path(&rel).first_or_octet_stream().essence_str().to_string());
        Ok((json!({ "path": rel, "size": size, "sha256": sha256, "mime": media, "replaced": replaced }), undo))
    })
    .await
    .and_then(|(answer, undo)| done(answer, undo))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_public_addresses_are_fetched() {
        for private in ["127.0.0.1", "10.1.2.3", "172.16.0.9", "192.168.1.1", "169.254.169.254", "100.64.0.5", "100.127.255.1", "0.0.0.0", "224.0.0.1", "::1", "fd00::1", "fe80::1", "::ffff:192.168.1.1", "::ffff:127.0.0.1"] {
            assert!(!public(private.parse().unwrap()), "{private}");
        }
        for open in ["1.1.1.1", "93.184.216.34", "100.128.0.1", "2606:4700:4700::1111"] {
            assert!(public(open.parse().unwrap()), "{open}");
        }
    }

    #[test]
    fn some_hosts_and_networks_can_be_allowed() {
        let allowed = Allowed::parse(&["files.lan".into(), "192.168.1.0/24".into()]).unwrap();
        assert!(allowed.host("files.lan") && allowed.host("a.files.lan") && !allowed.host("otherfiles.lan"));
        assert!(allowed.address("192.168.1.20".parse().unwrap()) && !allowed.address("192.168.2.20".parse().unwrap()));
        assert!(Allowed::parse(&["bad host!".into()]).is_err());
        // Names are checked by where they lead, on every connection.
        assert!(resolve(&Allowed::default(), "localhost:80").is_err());
        assert!(resolve(&Allowed::parse(&["localhost".into()]).unwrap(), "localhost:80").is_ok());
        assert!(resolve(&Allowed::parse(&["127.0.0.0/8".into()]).unwrap(), "127.0.0.1:80").is_ok());
    }

    #[test]
    fn names_come_from_the_address() {
        assert_eq!(name_from("https://example.com/files/report%202026.pdf?x=1"), "report 2026.pdf");
        assert_eq!(name_from("https://example.com/a/b.zip#part"), "b.zip");
        assert_eq!(name_from("https://example.com"), "download");
        assert_eq!(name_from("https://example.com/%2e%2e%2fpasswd"), "passwd");
        assert_eq!(disposition_name("attachment; filename=\"Q4 report.xlsx\"").as_deref(), Some("Q4 report.xlsx"));
        assert_eq!(disposition_name("attachment; filename*=UTF-8''faktura%20%C5%BC.pdf").as_deref(), Some("faktura ż.pdf"));
        assert_eq!(disposition_name("attachment; filename=\"../../etc/passwd\"").as_deref(), Some("passwd"));
        assert_eq!(disposition_name("inline"), None);
    }
}
