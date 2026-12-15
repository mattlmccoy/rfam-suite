//! Where releases come from: GitHub Releases, or the private Dropbox release folder.
//!
//! Dropbox layout (written by `scripts/publish_dropbox.py`):
//!
//! ```text
//! <release folder>/<tool>/index.json   {"releases":[{"version","file","sha256","date","notes"}]}
//! <release folder>/<tool>/<file>.zip
//! ```

use crate::model::Tool;
use crate::settings::Settings;
use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

const UA: &str = "rfam-suite";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Download {
    GithubAsset {
        api_url: String,
        name: String,
        sha256: Option<String>,
    },
    GithubZipball {
        url: String,
    },
    DropboxFile {
        path: String,
        sha256: Option<String>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Release {
    pub version: String,
    pub tag: String,
    pub date: Option<String>,
    pub notes: String,
    /// Notes carry the `[physics]` marker: results may change. Needs a second confirmation.
    pub physics: bool,
    pub download: Download,
}

pub fn version_from_tag(tag: &str) -> Option<semver::Version> {
    let t = tag.trim().trim_start_matches(['v', 'V']);
    semver::Version::parse(t).ok()
}

fn is_physics(notes: &str) -> bool {
    notes.to_ascii_lowercase().contains("[physics]")
}

fn client() -> Result<reqwest::blocking::Client> {
    Ok(reqwest::blocking::Client::builder()
        .user_agent(UA)
        .connect_timeout(std::time::Duration::from_secs(15))
        .timeout(std::time::Duration::from_secs(60 * 30))
        .build()?)
}

/// Waits between tries when GitHub can't be reached at all (DNS or connect failure). A Mac that
/// just woke or switched networks often fails one lookup and succeeds a second later.
const RETRY_WAITS_MS: [u64; 2] = [1_000, 3_000];

/// Plain message for a request that never reached the server; the raw reqwest chain is kept for the log.
pub(crate) fn unreachable_message(err: &reqwest::Error) -> Option<String> {
    if !(err.is_connect() || err.is_timeout()) {
        return None;
    }
    let chain = format!("{err:?}").to_ascii_lowercase();
    let what = if chain.contains("dns") || chain.contains("lookup") || chain.contains("nodename") {
        "couldn't look up api.github.com (DNS)"
    } else if err.is_timeout() {
        "GitHub didn't answer in time"
    } else {
        "couldn't connect to GitHub"
    };
    Some(format!(
        "{what}. This computer seems to be offline or between networks. Check the connection, then press Check for updates again."
    ))
}

fn send_with_retry(req: reqwest::blocking::RequestBuilder) -> Result<reqwest::blocking::Response> {
    let mut waits = RETRY_WAITS_MS.iter();
    loop {
        let attempt = req
            .try_clone()
            .ok_or_else(|| anyhow::anyhow!("request can't be retried"))?;
        match attempt.send() {
            Ok(resp) => return Ok(resp),
            Err(e) => match (unreachable_message(&e), waits.next()) {
                (Some(_), Some(ms)) => std::thread::sleep(std::time::Duration::from_millis(*ms)),
                (Some(msg), None) => {
                    eprintln!("GitHub request failed after retries: {e:?}");
                    bail!(msg)
                }
                (None, _) => return Err(e.into()),
            },
        }
    }
}

fn gh_get(url: &str, token: Option<&str>, accept: &str) -> Result<reqwest::blocking::Response> {
    let token = token.filter(|t| !t.trim().is_empty());
    let mut req = client()?.get(url).header("Accept", accept);
    if let Some(t) = token {
        req = req.bearer_auth(t.trim());
    }
    let resp = send_with_retry(req)?;
    let status = resp.status();
    if status == reqwest::StatusCode::NOT_FOUND && token.is_none() {
        bail!("can't see its releases. Its GitHub repository is private: put the lab key on this computer (Settings, Private tools).");
    }
    if status == reqwest::StatusCode::NOT_FOUND
        || status == reqwest::StatusCode::UNAUTHORIZED
        || status == reqwest::StatusCode::FORBIDDEN
    {
        bail!("this computer's GitHub access can't read this private repository (HTTP {status}). Use the lab key (Settings, Private tools), or give your token Contents: Read on it.");
    }
    if !status.is_success() {
        bail!("{url}: HTTP {status}");
    }
    Ok(resp)
}

#[derive(Deserialize)]
struct GhAsset {
    name: String,
    url: String,
    #[serde(default)]
    digest: Option<String>,
}

#[derive(Deserialize)]
struct GhRelease {
    tag_name: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    zipball_url: Option<String>,
    #[serde(default)]
    assets: Vec<GhAsset>,
}

#[derive(Deserialize)]
struct DropboxIndex {
    releases: Vec<DropboxEntry>,
}

#[derive(Deserialize)]
struct DropboxEntry {
    version: String,
    file: String,
    #[serde(default)]
    sha256: Option<String>,
    #[serde(default)]
    date: Option<String>,
    #[serde(default)]
    notes: Option<String>,
}

/// Stable releases, newest first.
pub fn list_releases(tool: &Tool, settings: &Settings) -> Result<Vec<Release>> {
    let mut out = if let Some(folder) = &tool.source.dropbox {
        list_dropbox(folder, settings)?
    } else if let Some(repo) = &tool.source.github {
        list_github(repo, tool.source.asset.as_deref(), settings)?
    } else {
        bail!("{} has no release source", tool.name)
    };
    out.sort_by(|a, b| version_from_tag(&b.version).cmp(&version_from_tag(&a.version)));
    Ok(out)
}

/// The tool's changelog (Markdown) from its GitHub repo's default branch; `None` when the tool
/// has no GitHub source or no changelog file.
pub fn changelog(tool: &Tool, settings: &Settings) -> Result<Option<String>> {
    let Some(repo) = &tool.source.github else {
        return Ok(None);
    };
    let path = tool.source.changelog.as_deref().unwrap_or("CHANGELOG.md");
    let url = format!("https://api.github.com/repos/{repo}/contents/{path}");
    let token = settings
        .github_token
        .as_deref()
        .filter(|t| !t.trim().is_empty());
    let mut req = client()?
        .get(&url)
        .header("Accept", "application/vnd.github.raw");
    if let Some(t) = token {
        req = req.bearer_auth(t.trim());
    }
    let resp = req.send()?;
    if resp.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if !resp.status().is_success() {
        bail!("GitHub answered {} for {repo}/{path}", resp.status());
    }
    Ok(Some(resp.text()?))
}

fn list_github(repo: &str, asset: Option<&str>, settings: &Settings) -> Result<Vec<Release>> {
    let url = format!("https://api.github.com/repos/{repo}/releases?per_page=30");
    let token = settings.github_token.as_deref();
    let rels: Vec<GhRelease> = gh_get(&url, token, "application/vnd.github+json")?.json()?;
    let mut out = Vec::new();
    for r in rels.into_iter().filter(|r| !r.draft && !r.prerelease) {
        let Some(v) = version_from_tag(&r.tag_name) else {
            continue;
        };
        let version = v.to_string();
        let notes = r.body.unwrap_or_default();
        let want = asset.map(|a| a.replace("{version}", &version));
        let download = match want.and_then(|w| r.assets.iter().find(|a| a.name == w)) {
            Some(a) => Download::GithubAsset {
                api_url: a.url.clone(),
                name: a.name.clone(),
                sha256: a
                    .digest
                    .as_deref()
                    .and_then(|d| d.strip_prefix("sha256:"))
                    .map(str::to_string),
            },
            // A tool whose release workflow is not set up yet: its source as tagged.
            None => match (asset, r.zipball_url) {
                (None, Some(z)) => Download::GithubZipball { url: z },
                _ => continue,
            },
        };
        out.push(Release {
            physics: is_physics(&notes),
            version,
            tag: r.tag_name,
            date: r.published_at,
            notes,
            download,
        });
    }
    Ok(out)
}

fn list_dropbox(folder: &str, settings: &Settings) -> Result<Vec<Release>> {
    let root = settings.dropbox_dir().ok_or_else(|| {
        anyhow!("Set the Dropbox release folder in Settings to install this tool.")
    })?;
    let dir = root.join(folder);
    let index = dir.join("index.json");
    let bytes = std::fs::read(&index)
        .with_context(|| format!("no release index at {}", index.display()))?;
    let idx: DropboxIndex = serde_json::from_slice(&bytes)
        .with_context(|| format!("{} is not a valid release index", index.display()))?;
    Ok(idx
        .releases
        .into_iter()
        .filter(|e| version_from_tag(&e.version).is_some())
        .map(|e| {
            let notes = e.notes.unwrap_or_default();
            Release {
                physics: is_physics(&notes),
                tag: e.version.clone(),
                version: version_from_tag(&e.version).unwrap().to_string(),
                date: e.date,
                notes,
                download: Download::DropboxFile {
                    path: dir.join(&e.file).to_string_lossy().into_owned(),
                    sha256: e.sha256,
                },
            }
        })
        .collect())
}

/// Copy `r` into `w`, returning the SHA-256 of what passed through.
/// Bytes copied so far and the total when known (a progress bar's input).
pub type OnBytes<'a> = &'a dyn Fn(u64, Option<u64>);

fn copy_hashing(
    r: &mut dyn Read,
    w: &mut dyn Write,
    total: Option<u64>,
    on: OnBytes,
) -> Result<String> {
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    let mut done = 0u64;
    on(0, total);
    loop {
        let n = r.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        w.write_all(&buf[..n])?;
        done += n as u64;
        on(done, total);
    }
    Ok(hex::encode(h.finalize()))
}

/// Download (or copy) a release archive into `dest_dir`, verifying its SHA-256 when known.
pub fn fetch(
    release: &Release,
    settings: &Settings,
    dest_dir: &Path,
    on: OnBytes,
) -> Result<PathBuf> {
    std::fs::create_dir_all(dest_dir)?;
    let dest = dest_dir.join(format!("download-{}.zip", release.version));
    let mut file = std::fs::File::create(&dest)?;
    let token = settings.github_token.as_deref();
    let (got, expected) = match &release.download {
        Download::GithubAsset {
            api_url, sha256, ..
        } => {
            let mut resp = gh_get(api_url, token, "application/octet-stream")?;
            let total = resp.content_length();
            (
                copy_hashing(&mut resp, &mut file, total, on)?,
                sha256.clone(),
            )
        }
        Download::GithubZipball { url } => {
            let mut resp = gh_get(url, token, "application/vnd.github+json")?;
            let total = resp.content_length();
            (copy_hashing(&mut resp, &mut file, total, on)?, None)
        }
        Download::DropboxFile { path, sha256 } => {
            let mut src = std::fs::File::open(path)
                .with_context(|| format!("{path} is missing. Is Dropbox still syncing it?"))?;
            let total = src.metadata().ok().map(|m| m.len());
            (
                copy_hashing(&mut src, &mut file, total, on)?,
                sha256.clone(),
            )
        }
    };
    file.sync_all()?;
    if let Some(want) = expected {
        if !want.eq_ignore_ascii_case(&got) {
            let _ = std::fs::remove_file(&dest);
            bail!(
                "checksum mismatch for {} {}: the download is incomplete or changed",
                release.tag,
                release.version
            );
        }
    }
    Ok(dest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_parse() {
        assert_eq!(version_from_tag("v0.25.0").unwrap().to_string(), "0.25.0");
        assert_eq!(version_from_tag("2.0.0").unwrap().to_string(), "2.0.0");
        assert!(version_from_tag("sdk-4.4.0.246").is_none());
    }

    #[test]
    fn physics_marker() {
        assert!(is_physics("Fixes DEN-02 [physics] densification"));
        assert!(!is_physics("UI polish"));
    }

    #[test]
    fn dropbox_index_reads_and_verifies() {
        let tmp = std::env::temp_dir().join(format!("rfam-suite-test-{}", std::process::id()));
        let dir = tmp.join("rfam-slicer");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.zip"), b"hello").unwrap();
        let sha = hex::encode(Sha256::digest(b"hello"));
        std::fs::write(
            dir.join("index.json"),
            format!(r#"{{"releases":[{{"version":"0.1.0","file":"a.zip","sha256":"{sha}"}},{{"version":"0.2.0","file":"b.zip"}}]}}"#),
        )
        .unwrap();
        let mut s = Settings::default();
        s.dropbox_release_dir = Some(tmp.to_string_lossy().into());
        let mut tool = crate::model::builtin_catalog()
            .tools
            .into_iter()
            .find(|t| t.id == "rfam-slicer")
            .unwrap();
        tool.source.dropbox = Some("rfam-slicer".into());
        let rels = list_releases(&tool, &s).unwrap();
        assert_eq!(rels[0].version, "0.2.0");
        let seen = std::sync::Mutex::new(Vec::new());
        let got = fetch(&rels[1], &s, &tmp.join("dl"), &|d, t| {
            seen.lock().unwrap().push((d, t))
        })
        .unwrap();
        assert_eq!(std::fs::read(got).unwrap(), b"hello");
        // the bar's input: starts at 0 and ends at the file's size, which a Dropbox copy knows up front
        assert_eq!(seen.lock().unwrap().first(), Some(&(0, Some(5))));
        assert_eq!(seen.lock().unwrap().last(), Some(&(5, Some(5))));
        // A file that changed after publishing is refused.
        std::fs::write(dir.join("a.zip"), b"tampered").unwrap();
        assert!(fetch(&rels[1], &s, &tmp.join("dl"), &|_, _| {}).is_err());
        let _ = std::fs::remove_dir_all(&tmp);
    }
}

/// What this computer's GitHub access can see of `repo` ("owner/name"): the HTTP status of
/// GET /repos/{repo}, and the token's expiry as GitHub reports it (fine-grained tokens only).
pub struct RepoAccess {
    pub status: Option<u16>,
    pub error: Option<String>,
    pub token_expires: Option<String>,
}

pub fn probe_repo(repo: &str, token: Option<&str>) -> RepoAccess {
    let url = format!("https://api.github.com/repos/{repo}");
    let token = token.filter(|t| !t.trim().is_empty());
    let req = reqwest::blocking::Client::builder()
        .user_agent(UA)
        .connect_timeout(std::time::Duration::from_secs(10))
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .map(|c| {
            let r = c.get(&url).header("Accept", "application/vnd.github+json");
            match token {
                Some(t) => r.bearer_auth(t.trim()),
                None => r,
            }
        });
    match req.and_then(|r| r.send()) {
        Ok(resp) => RepoAccess {
            status: Some(resp.status().as_u16()),
            error: None,
            token_expires: resp
                .headers()
                .get("github-authentication-token-expiration")
                .and_then(|v| v.to_str().ok())
                .map(str::to_string),
        },
        Err(e) => RepoAccess {
            status: None,
            error: Some(format!("{e}")),
            token_expires: None,
        },
    }
}

#[cfg(test)]
mod unreachable_tests {
    use super::*;

    #[test]
    fn an_unresolvable_host_gives_the_plain_offline_message() {
        let e = reqwest::blocking::Client::new()
            .get("https://nonexistent.invalid/")
            .send()
            .unwrap_err();
        let msg = unreachable_message(&e).expect("connect error");
        assert!(msg.contains("seems to be offline"), "{msg}");
        assert!(!msg.contains("http"), "{msg}");
    }
}
