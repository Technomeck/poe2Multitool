//! Shared HTTP client (Windows SChannel TLS, no bundled crypto library) + small disk cache helpers.

use std::sync::{Arc, OnceLock};
use std::time::Duration;

pub const USER_AGENT: &str = concat!("PoE2-MultiTool/", env!("CARGO_PKG_VERSION"), " (private overlay tool)");

pub fn agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        let tls = native_tls::TlsConnector::new().expect("TLS init");
        ureq::AgentBuilder::new()
            .tls_connector(Arc::new(tls))
            .user_agent(USER_AGENT)
            .timeout_connect(Duration::from_secs(8))
            .timeout_read(Duration::from_secs(30))
            .build()
    })
}

pub fn err_text(e: ureq::Error) -> String {
    match e {
        ureq::Error::Status(429, r) => {
            let wait = r.header("Retry-After").unwrap_or("60").to_string();
            format!("Rate-Limit erreicht, bitte {wait}s warten")
        }
        ureq::Error::Status(code, r) => format!("HTTP {code} ({})", r.get_url()),
        ureq::Error::Transport(t) => format!("Netzwerkfehler: {t}"),
    }
}

pub fn get_json<T: serde::de::DeserializeOwned>(url: &str) -> Result<T, String> {
    agent()
        .get(url)
        .set("Accept", "application/json")
        .call()
        .map_err(err_text)?
        .into_json::<T>()
        .map_err(|e| format!("Ungültige Antwort von {url}: {e}"))
}

pub fn get_string(url: &str) -> Result<String, String> {
    agent().get(url).call().map_err(err_text)?.into_string().map_err(|e| e.to_string())
}

pub fn get_bytes(url: &str, limit: u64) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let resp = agent().get(url).call().map_err(err_text)?;
    let mut buf = Vec::new();
    resp.into_reader().take(limit).read_to_end(&mut buf).map_err(|e| e.to_string())?;
    Ok(buf)
}

pub fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Reads a JSON cache file if it is younger than `max_age`.
pub fn read_cache<T: serde::de::DeserializeOwned>(name: &str, max_age: Duration) -> Option<T> {
    let path = crate::settings::cache_dir().join(name);
    let meta = std::fs::metadata(&path).ok()?;
    let age = meta.modified().ok()?.elapsed().unwrap_or(Duration::MAX);
    if age > max_age {
        return None;
    }
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

/// Reads a cache file regardless of age (offline fallback).
pub fn read_cache_any<T: serde::de::DeserializeOwned>(name: &str) -> Option<T> {
    read_cache(name, Duration::MAX)
}

pub fn write_cache<T: serde::Serialize>(name: &str, value: &T) {
    let path = crate::settings::cache_dir().join(name);
    if let Ok(bytes) = serde_json::to_vec(value) {
        let tmp = path.with_extension("tmp");
        if std::fs::write(&tmp, bytes).is_ok() {
            let _ = std::fs::rename(tmp, path);
        }
    }
}

pub fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}
