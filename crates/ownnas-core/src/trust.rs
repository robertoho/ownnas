//! Which HTTPS certificates a client accepts: the public roots, plus optionally a private CA
//! (the `ca.crt` from `ownnas tls generate`) and certificates the user pinned by fingerprint.
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::client::WebPkiServerVerifier;
use rustls::crypto::{verify_tls12_signature, verify_tls13_signature, CryptoProvider};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};
use sha2::{Digest, Sha256};

/// How a client reaches a server beyond its address: extra certificates to trust beyond the
/// public roots, and extra headers for a reverse proxy in front of it.
#[derive(Clone, Debug, Default)]
pub struct Trust {
    /// PEM certificates of private CAs.
    pub ca_pem: Option<Vec<u8>>,
    /// SHA-256 fingerprints of server certificates to accept even though no root vouches for
    /// them, as `AB:CD:…` (see [`fingerprint`]).
    pub pinned: Vec<String>,
    /// Headers sent with every request, terminals included, as (name, value): what a reverse
    /// proxy may ask for to let the app through (an access key, a client id). See
    /// [`check_header`].
    pub headers: Vec<(String, String)>,
}

/// Headers the app sets itself, or that belong to the connection: not sendable as extras.
const RESERVED_HEADERS: &[&str] = &[
    "authorization", "host", "content-length", "content-type", "transfer-encoding", "connection",
    "upgrade", "te", "trailer", "keep-alive", "proxy-connection", "expect", "range", "cookie",
    "x-ownnas", "origin",
];

/// Whether `name: value` can be sent as an extra header; the error says why not. An empty name
/// and value together mean "no header" and are accepted.
pub fn check_header(name: &str, value: &str) -> Result<(), String> {
    let (name, value) = (name.trim(), value.trim());
    if name.is_empty() {
        return if value.is_empty() { Ok(()) } else { Err("Give the header a name".into()) };
    }
    let token = |c: char| c.is_ascii_alphanumeric() || "!#$%&'*+-.^_`|~".contains(c);
    if !name.chars().all(token) {
        return Err("A header name has only letters, digits and - _ . (no spaces or colons)".into());
    }
    let lower = name.to_ascii_lowercase();
    if RESERVED_HEADERS.contains(&lower.as_str()) || lower.starts_with("sec-websocket-") {
        return Err(format!("{name} is set by the app itself; use another header name"));
    }
    if value.chars().any(|c| c.is_control() && c != '\t') || !value.is_ascii() {
        return Err("The header value can only have plain characters (no line breaks or accents)".into());
    }
    Ok(())
}

impl Trust {
    /// The extra headers worth sending: trimmed, without empty names.
    pub(crate) fn sent_headers(&self) -> Vec<(String, String)> {
        self.headers
            .iter()
            .map(|(name, value)| (name.trim().to_string(), value.trim().to_string()))
            .filter(|(name, _)| !name.is_empty())
            .collect()
    }
}

/// The SHA-256 of a certificate, as browsers and `ownnas serve` show it: `AB:CD:…`.
pub fn fingerprint(der: &[u8]) -> String {
    Sha256::digest(der).iter().map(|byte| format!("{byte:02X}")).collect::<Vec<_>>().join(":")
}

fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

pub(crate) fn client_config(trust: &Trust) -> Result<Arc<rustls::ClientConfig>, String> {
    for (name, value) in &trust.headers {
        check_header(name, value)?;
    }
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    if let Some(pem) = &trust.ca_pem {
        use rustls::pki_types::pem::PemObject;
        let mut added = 0;
        for cert in CertificateDer::pem_slice_iter(pem) {
            let cert = cert.map_err(|err| format!("Could not read the CA certificate: {err}"))?;
            roots.add(cert).map_err(|err| format!("Could not use the CA certificate: {err}"))?;
            added += 1;
        }
        if added == 0 {
            return Err("The CA certificate file has no PEM certificates".into());
        }
    }
    let provider = provider();
    let builder = rustls::ClientConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .map_err(|err| err.to_string())?;
    let config = if trust.pinned.is_empty() {
        builder.with_root_certificates(roots).with_no_client_auth()
    } else {
        let roots = WebPkiServerVerifier::builder_with_provider(Arc::new(roots), provider.clone())
            .build()
            .map_err(|err| err.to_string())?;
        let pinned = trust.pinned.iter().map(|pin| pin.to_ascii_uppercase()).collect();
        builder
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(Pinned { roots, pinned, provider }))
            .with_no_client_auth()
    };
    Ok(Arc::new(config))
}

/// Accepts what the roots accept, and also the exact certificates the user pinned.
#[derive(Debug)]
struct Pinned {
    roots: Arc<WebPkiServerVerifier>,
    pinned: Vec<String>,
    provider: Arc<CryptoProvider>,
}

impl ServerCertVerifier for Pinned {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        match self.roots.verify_server_cert(end_entity, intermediates, server_name, ocsp, now) {
            Ok(verified) => Ok(verified),
            // A pin names this exact certificate, so neither its issuer nor the name it was
            // reached by matter. The handshake signatures are still checked below.
            Err(_) if self.pinned.contains(&fingerprint(end_entity)) => Ok(ServerCertVerified::assertion()),
            Err(err) => Err(err),
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider.signature_verification_algorithms.supported_schemes()
    }
}

/// Records the certificate a server presents without judging it, to show the user.
#[derive(Debug)]
struct Recorder {
    seen: Mutex<Option<Vec<u8>>>,
    provider: Arc<CryptoProvider>,
}

impl ServerCertVerifier for Recorder {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        *self.seen.lock().unwrap_or_else(|err| err.into_inner()) = Some(end_entity.to_vec());
        // Stop here: only the certificate was wanted.
        Err(rustls::Error::General("recorded".into()))
    }

    fn verify_tls12_signature(&self, _: &[u8], _: &CertificateDer<'_>, _: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        Err(rustls::Error::General("recorded".into()))
    }

    fn verify_tls13_signature(&self, _: &[u8], _: &CertificateDer<'_>, _: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        Err(rustls::Error::General("recorded".into()))
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider.signature_verification_algorithms.supported_schemes()
    }
}

/// The fingerprint of the certificate an `https://` server presents, to show before trusting it.
pub fn server_fingerprint(address: &str) -> Result<String, String> {
    let rest = address.strip_prefix("https://").ok_or("Only https:// addresses have certificates")?;
    let authority = rest.split('/').next().unwrap_or(rest);
    let (host, port) = if let Some(bracketed) = authority.strip_prefix('[') {
        let (host, after) = bracketed.split_once(']').ok_or("Not a server address")?;
        (host.to_string(), after.strip_prefix(':').and_then(|port| port.parse().ok()).unwrap_or(443))
    } else {
        match authority.rsplit_once(':') {
            Some((host, port)) => (host.to_string(), port.parse().map_err(|_| "Not a server address")?),
            None => (authority.to_string(), 443),
        }
    };
    let recorder = Arc::new(Recorder { seen: Mutex::new(None), provider: provider() });
    let config = rustls::ClientConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .map_err(|err| err.to_string())?
        .dangerous()
        .with_custom_certificate_verifier(recorder.clone())
        .with_no_client_auth();
    let name = ServerName::try_from(host.clone()).map_err(|err| err.to_string())?;
    let mut connection = rustls::ClientConnection::new(Arc::new(config), name).map_err(|err| err.to_string())?;
    let address = (host.as_str(), port)
        .to_socket_addrs()
        .map_err(|err| err.to_string())?
        .next()
        .ok_or_else(|| format!("Could not find {host}"))?;
    let mut tcp = TcpStream::connect_timeout(&address, Duration::from_secs(15)).map_err(|err| err.to_string())?;
    tcp.set_read_timeout(Some(Duration::from_secs(15))).ok();
    // The handshake fails on purpose once the certificate is recorded.
    let _ = rustls::Stream::new(&mut connection, &mut tcp).write_all(b"");
    let _ = rustls::Stream::new(&mut connection, &mut tcp).read(&mut [0u8; 1]);
    let seen = recorder.seen.lock().unwrap_or_else(|err| err.into_inner()).take();
    seen.map(|der| fingerprint(&der)).ok_or_else(|| "The server did not present a certificate".into())
}

/// Whether a failed request failed because the server's certificate is not trusted.
pub(crate) fn untrusted(err: &(dyn std::error::Error + 'static)) -> bool {
    let mut source = Some(err);
    while let Some(err) = source {
        if let Some(io) = err.downcast_ref::<std::io::Error>() {
            if let Some(inner) = io.get_ref() {
                if untrusted(inner) {
                    return true;
                }
            }
        }
        if matches!(err.downcast_ref::<rustls::Error>(), Some(rustls::Error::InvalidCertificate(_))) {
            return true;
        }
        source = err.source();
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fingerprints_look_like_browsers_show_them() {
        let print = fingerprint(b"hello");
        assert_eq!(print.len(), 32 * 3 - 1);
        assert!(print.starts_with("2C:F2:4D:BA"));
    }

    #[test]
    fn pins_switch_to_the_pinning_verifier() {
        assert!(client_config(&Trust::default()).is_ok());
        let pinned = Trust { ca_pem: None, pinned: vec!["ab:cd".into()], ..Trust::default() };
        assert!(client_config(&pinned).is_ok());
        let bad = Trust { ca_pem: Some(b"not a certificate".to_vec()), pinned: vec![], ..Trust::default() };
        assert!(client_config(&bad).is_err());
    }

    #[test]
    fn extra_headers_are_checked() {
        assert!(check_header("", "").is_ok());
        assert!(check_header("CF-Access-Client-Id", "abc.access").is_ok());
        assert!(check_header("X-Proxy-Key", "  s3cr3t  ").is_ok());
        assert!(check_header("", "value").is_err());
        assert!(check_header("Bad Name", "v").is_err());
        assert!(check_header("X-Key:", "v").is_err());
        assert!(check_header("authorization", "Basic x").is_err());
        assert!(check_header("Sec-WebSocket-Key", "x").is_err());
        assert!(check_header("X-Key", "a\r\nX-Evil: 1").is_err());
        let bad = Trust { headers: vec![("Host".into(), "x".into())], ..Trust::default() };
        assert!(client_config(&bad).is_err());
    }

    #[test]
    fn extra_headers_go_with_every_request() {
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let seen = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut buffer = [0u8; 1024];
            while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                let read = stream.read(&mut buffer).unwrap();
                if read == 0 {
                    break;
                }
                request.extend_from_slice(&buffer[..read]);
            }
            stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}").unwrap();
            String::from_utf8_lossy(&request).to_ascii_lowercase()
        });
        let trust = Trust { headers: vec![("X-Proxy-Key".into(), " s3cr3t ".into()), (" ".into(), "".into())], ..Trust::default() };
        let api = crate::api::Api::with_trust(&address, Some("token".into()), &trust).unwrap();
        let _ = api.request("GET", "/api/me").call();
        let request = seen.join().unwrap();
        assert!(request.contains("x-proxy-key: s3cr3t\r\n"), "{request}");
        assert!(request.contains("authorization: bearer token"), "{request}");
    }
}
