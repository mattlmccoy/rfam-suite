//! Lab key: a small file in the lab's shared Dropbox that holds the read-only GitHub token for
//! the private tools (HEATR, the RFAM Slicer). It never ships inside the (public) installers.
//!
//! On start, a suite with no token looks for `RFAM Suite lab key.json` in the Dropbox folders on
//! this computer and uses it; a suite whose token came from a key file re-reads that file, so
//! replacing the token in the shared file reaches every lab computer.

use anyhow::{anyhow, bail, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const FILE_NAME: &str = "RFAM Suite lab key.json";
const MAX_DEPTH: usize = 4;
const MAX_DIRS: usize = 4000;

#[derive(Serialize, Deserialize)]
struct KeyFile {
    rfam_suite_lab_key: u32,
    github_token: String,
    #[serde(default)]
    note: String,
}

/// The token in a key file.
pub fn read(path: &Path) -> Result<String> {
    let bytes = std::fs::read(path).map_err(|e| anyhow!("can't read {}: {e}", path.display()))?;
    let k: KeyFile = serde_json::from_slice(&bytes).map_err(|_| anyhow!("{} is not an RFAM Suite lab key. It must be plain JSON (TextEdit saves rich text): use Settings > \"Save a lab key for the lab…\" to write one", path.display()))?;
    let t = k.github_token.trim().to_string();
    if !(t.starts_with("github_pat_") || t.starts_with("ghp_")) {
        bail!("{} has no GitHub token in it", path.display());
    }
    Ok(t)
}

/// Write a key file holding `token` into `dir`. Answers the file's path.
pub fn write(dir: &Path, token: &str) -> Result<PathBuf> {
    let k = KeyFile {
        rfam_suite_lab_key: 1,
        github_token: token.to_string(),
        note: "Read-only access to the lab's private RFAM tools for RFAM Suite. Keep this file inside the lab's \
               shared Dropbox folder; don't email it or put it anywhere public."
            .into(),
    };
    let path = dir.join(FILE_NAME);
    std::fs::write(&path, serde_json::to_vec_pretty(&k)?)?;
    Ok(path)
}

/// Folders that are Dropbox roots on this computer (any name containing "Dropbox", in the home
/// folder or macOS's CloudStorage).
pub fn dropbox_roots() -> Vec<PathBuf> {
    let Some(home) = dirs::home_dir() else {
        return vec![];
    };
    let mut out = vec![];
    for parent in [home.clone(), home.join("Library").join("CloudStorage")] {
        for e in std::fs::read_dir(&parent).into_iter().flatten().flatten() {
            let n = e.file_name().to_string_lossy().to_lowercase();
            if n.contains("dropbox") && e.path().is_dir() {
                out.push(e.path());
            }
        }
    }
    out
}

/// Look for a key file under `roots`, breadth first, a few folders deep.
pub fn find_in(roots: &[PathBuf]) -> Option<PathBuf> {
    let mut queue: std::collections::VecDeque<(PathBuf, usize)> =
        roots.iter().map(|r| (r.clone(), 0)).collect();
    let mut seen = 0;
    while let Some((dir, depth)) = queue.pop_front() {
        seen += 1;
        if seen > MAX_DIRS {
            break;
        }
        let f = dir.join(FILE_NAME);
        if f.is_file() {
            return Some(f);
        }
        if depth >= MAX_DEPTH {
            continue;
        }
        let mut subs: Vec<PathBuf> = std::fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
            .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
            .map(|e| e.path())
            .collect();
        subs.sort();
        queue.extend(subs.into_iter().map(|p| (p, depth + 1)));
    }
    None
}

pub fn find() -> Option<PathBuf> {
    find_in(&dropbox_roots())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_reads_and_finds_a_key() {
        let tmp = std::env::temp_dir().join(format!("rfam-labkey-{}", std::process::id()));
        let shared = tmp
            .join("GaTech Dropbox")
            .join("Someone")
            .join("RFAM lab")
            .join("RFAM Suite");
        std::fs::create_dir_all(&shared).unwrap();
        std::fs::create_dir_all(tmp.join("GaTech Dropbox").join(".hidden")).unwrap();
        let p = write(&shared, "github_pat_ABC").unwrap();
        assert_eq!(read(&p).unwrap(), "github_pat_ABC");
        assert_eq!(find_in(&[tmp.join("GaTech Dropbox")]), Some(p));
        assert_eq!(find_in(&[tmp.join("nowhere")]), None);
        std::fs::write(
            shared.join(FILE_NAME),
            b"{\"rfam_suite_lab_key\":1,\"github_token\":\"oops\"}",
        )
        .unwrap();
        assert!(read(&shared.join(FILE_NAME)).is_err());
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
