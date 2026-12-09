//! Where the suite keeps things. Everything lives under one folder per user:
//!
//! ```text
//! <base>/settings.json
//! <base>/bin/uv[.exe]                    uv, downloaded once if not already installed
//! <base>/tools/<id>/state.json           current + previous version
//! <base>/tools/<id>/versions/<version>/  one folder per installed version (never edited)
//! <base>/data/<id>/                      results and recordings: survive updates and rollbacks
//! <base>/logs/<id>.log
//! <base>/run/<id>.pid
//! ```

use std::path::PathBuf;

pub fn base() -> PathBuf {
    if let Ok(p) = std::env::var("RFAM_SUITE_HOME") {
        return PathBuf::from(p);
    }
    dirs::data_dir()
        .unwrap_or_else(|| dirs::home_dir().unwrap_or_else(|| PathBuf::from(".")))
        .join("RFAM Suite")
}

pub fn settings_file() -> PathBuf {
    base().join("settings.json")
}
pub fn bin_dir() -> PathBuf {
    base().join("bin")
}
pub fn tool_dir(id: &str) -> PathBuf {
    base().join("tools").join(id)
}
pub fn versions_dir(id: &str) -> PathBuf {
    tool_dir(id).join("versions")
}
pub fn version_dir(id: &str, version: &str) -> PathBuf {
    versions_dir(id).join(version)
}
pub fn state_file(id: &str) -> PathBuf {
    tool_dir(id).join("state.json")
}
pub fn default_data_dir(id: &str) -> PathBuf {
    base().join("data").join(id)
}
pub fn log_file(id: &str) -> PathBuf {
    base().join("logs").join(format!("{id}.log"))
}
pub fn pid_file(id: &str) -> PathBuf {
    base().join("run").join(format!("{id}.pid"))
}
pub fn downloads_dir() -> PathBuf {
    base().join("downloads")
}

/// Write a file atomically: a temp file in the same folder, then a rename. Dropbox and a crash
/// mid-write both leave either the old or the new file, never half of one.
pub fn write_atomic(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension(format!(
        "{}.tmp-{}",
        path.extension().and_then(|e| e.to_str()).unwrap_or(""),
        std::process::id()
    ));
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}
