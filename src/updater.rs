//! Auto-update via GitHub Releases.
//!
//! On startup the app asks the GitHub API for the latest release of the repository it was built
//! from. If its tag (e.g. "v0.2.0") is newer than our version, the UI asks
//! "Neue Version verfügbar – updaten?". On "Ja" the installer asset is downloaded to %TEMP%
//! and started silently; it replaces the app and restarts it.

use crate::http;
use serde::Deserialize;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

/// Release-candidate builds (build-rc.ps1): the RC's name, e.g. "memmo" for 0.1.7-memmo.rc.
/// An RC installs next to the normal app, has its own data folder and never auto-updates.
pub const RC: Option<&str> = option_env!("POE2MT_RC");

/// "owner/repo" - set automatically by GitHub Actions (GITHUB_REPOSITORY) or by build.ps1 (POE2MT_REPO).
/// None for RC builds: the normal release would otherwise be offered and installed as an update.
pub const REPO: Option<&str> = if RC.is_some() {
    None
} else {
    match option_env!("POE2MT_REPO") {
        Some(r) => Some(r),
        None => option_env!("GITHUB_REPOSITORY"),
    }
};

/// Cargo.toml's version, or the RC version (e.g. "0.1.7-memmo.rc") set by build-rc.ps1.
pub const VERSION: &str = match option_env!("POE2MT_VERSION") {
    Some(v) => v,
    None => env!("CARGO_PKG_VERSION"),
};

#[derive(Clone, Debug)]
pub struct UpdateInfo {
    pub version: String,
    pub notes: String,
    pub download_url: String,
    pub size: u64,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
}

fn parse_version(v: &str) -> Option<(u32, u32, u32)> {
    let v = v.trim().trim_start_matches(['v', 'V']);
    let core = v.split(['-', '+']).next()?;
    let mut it = core.split('.').map(|p| p.parse::<u32>().ok());
    Some((it.next()??, it.next().flatten().unwrap_or(0), it.next().flatten().unwrap_or(0)))
}

pub fn is_newer(remote: &str, local: &str) -> bool {
    match (parse_version(remote), parse_version(local)) {
        (Some(r), Some(l)) => r > l,
        _ => false,
    }
}

/// Returns Some(update) if a newer release with an installer exists.
pub fn check() -> Result<Option<UpdateInfo>, String> {
    let Some(repo) = REPO else {
        return Ok(None); // local dev build without repo info
    };
    let rel: Release = http::agent()
        .get(&format!("https://api.github.com/repos/{repo}/releases/latest"))
        .set("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| match e {
            ureq::Error::Status(404, _) => "Noch kein Release veröffentlicht".to_string(),
            other => http::err_text(other),
        })?
        .into_json()
        .map_err(|e| e.to_string())?;
    if rel.draft || rel.prerelease || !is_newer(&rel.tag_name, VERSION) {
        return Ok(None);
    }
    let asset = rel
        .assets
        .iter()
        .find(|a| a.name.to_lowercase().ends_with(".exe") && a.name.to_lowercase().contains("setup"))
        .ok_or("Release hat keinen Installer (…Setup….exe)")?;
    Ok(Some(UpdateInfo {
        version: rel.tag_name.trim_start_matches(['v', 'V']).to_string(),
        notes: rel.body,
        download_url: asset.browser_download_url.clone(),
        size: asset.size,
    }))
}

/// Downloads the installer (progress in per-mille) and starts it. The caller should exit afterwards.
pub fn download_and_run(info: &UpdateInfo, progress: Arc<AtomicU32>) -> Result<(), String> {
    use std::io::{Read, Write};
    let path = std::env::temp_dir().join(format!("PoE2-MultiTool-Setup-{}.exe", info.version));
    let resp = http::agent().get(&info.download_url).call().map_err(http::err_text)?;
    let total = resp.header("Content-Length").and_then(|s| s.parse::<u64>().ok()).unwrap_or(info.size).max(1);
    let mut reader = resp.into_reader();
    let mut file = std::fs::File::create(&path).map_err(|e| e.to_string())?;
    let mut buf = vec![0u8; 64 * 1024];
    let mut done = 0u64;
    loop {
        let n = reader.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        done += n as u64;
        progress.store(((done * 1000) / total).min(1000) as u32, Ordering::Relaxed);
    }
    drop(file);
    if done < 100 * 1024 {
        return Err("Download unvollständig".into());
    }
    // /SILENT shows only a progress bar; the installer closes us (if still running) and restarts the app.
    std::process::Command::new(&path)
        .args(["/SILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/CLOSEAPPLICATIONS"])
        .spawn()
        .map_err(|e| format!("Installer konnte nicht gestartet werden: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn versions() {
        assert!(is_newer("v0.2.0", "0.1.9"));
        assert!(is_newer("1.0.0", "0.9.9"));
        assert!(!is_newer("v0.1.0", "0.1.0"));
        assert!(!is_newer("garbage", "0.1.0"));
        assert!(is_newer("v0.1.1", "0.1.0"));
    }
}
