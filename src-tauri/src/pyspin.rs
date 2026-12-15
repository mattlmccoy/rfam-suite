//! Finds the PySpin wheel (Teledyne's `spinnaker_python`) for FLIR without the person pointing
//! at it. PySpin can't be redistributed, so the suite never ships it: it uses a copy that is
//! already on this computer.
//!
//! Order: the "PySpin wheel" setting, the suite's own kept copy, then Downloads, Desktop, the
//! Spinnaker install folder and the lab's Dropbox. A file found there (a `.whl`, or the `.zip` /
//! `.tar.gz` Teledyne ships it in) is copied, or its wheel extracted, into
//! `<suite>/vendor/pyspin/`, so later versions and updates keep finding it after the download is
//! cleaned up.

use std::collections::VecDeque;
use std::io::Read;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};

const MAX_DIRS: usize = 40_000;
/// Folders never worth searching (code checkouts, environments, build output).
const SKIP: &[&str] = &[
    "node_modules",
    "__pycache__",
    "site-packages",
    ".venv",
    "venv",
    "target",
    "dist",
    "build",
    "envs",
    "pkgs",
];

/// The wheel tag fragment this computer needs (FLIR runs Python 3.12).
pub fn platform_tag() -> &'static str {
    if cfg!(windows) {
        "win_amd64"
    } else if cfg!(target_os = "macos") {
        "macosx"
    } else if cfg!(target_arch = "aarch64") {
        "linux_aarch64"
    } else {
        "linux_x86_64"
    }
}

/// `spinnaker_python-<ver>-cp312-cp312-<tag>.whl`, or the archive Teledyne ships it in.
pub fn is_candidate(name: &str, tag: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.starts_with("spinnaker_python-")
        && n.contains("cp312")
        && n.contains(tag)
        && (n.ends_with(".whl") || n.ends_with(".zip") || n.ends_with(".tar.gz"))
}

fn is_wheel(p: &Path) -> bool {
    p.to_string_lossy().to_ascii_lowercase().ends_with(".whl")
}

/// The suite's kept copies.
pub fn vendor_dir() -> PathBuf {
    crate::paths::base().join("vendor").join("pyspin")
}

/// Folders to look in, each with how deep to go.
fn search_roots() -> Vec<(PathBuf, usize)> {
    let mut out = vec![];
    if let Some(d) = dirs::download_dir() {
        out.push((d, 2));
    }
    if let Some(d) = dirs::desktop_dir() {
        out.push((d, 2));
    }
    for p in [
        r"C:\Program Files\Teledyne\Spinnaker",
        r"C:\Program Files\FLIR Systems\Spinnaker",
        "/Applications/Spinnaker",
        "/opt/spinnaker",
    ] {
        out.push((PathBuf::from(p), 3));
    }
    // The lab keeps the SDK deep in a research tree (e.g. .../research/binderjet/code/sdk-4.4.0.246).
    out.extend(crate::labkey::dropbox_roots().into_iter().map(|d| (d, 8)));
    out
}

/// The best candidate under `roots`: a wheel before an archive, then the highest version.
pub fn search(roots: &[(PathBuf, usize)], tag: &str) -> Option<PathBuf> {
    let mut found = vec![];
    let mut queue: VecDeque<(PathBuf, usize)> = roots.iter().cloned().collect();
    let mut seen = 0;
    while let Some((dir, depth)) = queue.pop_front() {
        seen += 1;
        if seen > MAX_DIRS {
            break;
        }
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut subs = vec![];
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with('.') || SKIP.contains(&name.as_str()) {
                continue;
            }
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_dir() {
                subs.push(e.path());
            } else if is_candidate(&name, tag) {
                found.push(e.path());
            }
        }
        if depth > 0 {
            subs.sort();
            queue.extend(subs.into_iter().map(|p| (p, depth - 1)));
        }
    }
    found.sort_by_key(|p| {
        let name = p
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        (is_wheel(p), name)
    });
    found.pop()
}

/// A wheel inside `archive` (zip or tar.gz), written to `dest`.
pub fn extract_wheel(archive: &Path, dest: &Path) -> Result<PathBuf> {
    std::fs::create_dir_all(dest)?;
    let lower = archive.to_string_lossy().to_ascii_lowercase();
    let take = |name: &str, r: &mut dyn Read| -> Result<Option<PathBuf>> {
        let base = Path::new(name)
            .file_name()
            .map(|n| n.to_string_lossy().to_string());
        match base {
            Some(b)
                if b.to_ascii_lowercase().ends_with(".whl")
                    && b.starts_with("spinnaker_python") =>
            {
                let out = dest.join(&b);
                let tmp = dest.join(format!("{b}.part"));
                let mut f = std::fs::File::create(&tmp)?;
                std::io::copy(r, &mut f)?;
                drop(f);
                std::fs::rename(&tmp, &out)?;
                Ok(Some(out))
            }
            _ => Ok(None),
        }
    };
    if lower.ends_with(".zip") {
        let mut z = zip::ZipArchive::new(std::fs::File::open(archive)?)?;
        for i in 0..z.len() {
            let mut entry = z.by_index(i)?;
            let name = entry.name().to_string();
            if let Some(p) = take(&name, &mut entry)? {
                return Ok(p);
            }
        }
    } else if lower.ends_with(".tar.gz") {
        let gz = flate2::read::GzDecoder::new(std::fs::File::open(archive)?);
        let mut t = tar::Archive::new(gz);
        for entry in t.entries()? {
            let mut entry = entry?;
            let name = entry.path()?.to_string_lossy().to_string();
            if let Some(p) = take(&name, &mut entry)? {
                return Ok(p);
            }
        }
    }
    bail!("no spinnaker_python wheel inside {}", archive.display())
}

/// Put `src` (wheel or archive) into `dest` as a wheel; returns the kept wheel.
pub fn keep(src: &Path, dest: &Path) -> Result<PathBuf> {
    if !is_wheel(src) {
        return extract_wheel(src, dest);
    }
    std::fs::create_dir_all(dest)?;
    let out = dest.join(src.file_name().context("wheel has no file name")?);
    if out != src {
        std::fs::copy(src, &out).with_context(|| format!("copying {}", src.display()))?;
    }
    Ok(out)
}

/// The wheel to install: the setting if it names a file, else the kept copy, else a search.
/// Whatever is found is kept under `vendor_dir()`. `None` when nothing is on this computer.
pub fn resolve(setting: Option<&str>, log: &dyn Fn(&str)) -> Result<Option<PathBuf>> {
    resolve_in(setting, &vendor_dir(), &search_roots(), platform_tag(), log)
}

pub fn resolve_in(
    setting: Option<&str>,
    vendor: &Path,
    roots: &[(PathBuf, usize)],
    tag: &str,
    log: &dyn Fn(&str),
) -> Result<Option<PathBuf>> {
    if let Some(s) = setting.map(str::trim).filter(|s| !s.is_empty()) {
        let p = PathBuf::from(s);
        if p.is_file() {
            return keep(&p, vendor).map(Some);
        }
        log(&format!(
            "PySpin wheel setting points at a missing file: {s}. Looking elsewhere."
        ));
    }
    if let Some(kept) = search(&[(vendor.to_path_buf(), 0)], tag).filter(|p| is_wheel(p)) {
        return Ok(Some(kept));
    }
    match search(roots, tag) {
        Some(p) => {
            log(&format!("Found PySpin: {}", p.display()));
            keep(&p, vendor).map(Some)
        }
        None => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    const WHL: &str = "spinnaker_python-4.4.0.246-cp312-cp312-win_amd64.whl";

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("rfam-pyspin-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn candidates_match_the_platform_and_python() {
        assert!(is_candidate(WHL, "win_amd64"));
        assert!(is_candidate(
            "spinnaker_python-4.4.0.246-cp312-cp312-win_amd64.zip",
            "win_amd64"
        ));
        assert!(is_candidate(
            "spinnaker_python-4.4.0.246-cp312-cp312-macosx_14_0_arm64.tar.gz",
            "macosx"
        ));
        assert!(!is_candidate(
            "spinnaker_python-4.4.0.246-cp310-cp310-win_amd64.whl",
            "win_amd64"
        ));
        assert!(!is_candidate(WHL, "macosx"));
        assert!(!is_candidate(
            "SpinnakerSDK_FULL_4.4.0.246_x64.exe",
            "win_amd64"
        ));
    }

    #[test]
    fn finds_a_wheel_in_an_unpacked_download_and_keeps_a_copy() {
        let d = tmp("unpacked");
        let downloads = d.join("Downloads");
        let inner = downloads.join("spinnaker_python-4.4.0.246-cp312-cp312-win_amd64");
        std::fs::create_dir_all(&inner).unwrap();
        std::fs::write(inner.join(WHL), b"wheel").unwrap();
        let vendor = d.join("vendor");
        let got = resolve_in(None, &vendor, &[(downloads, 1)], "win_amd64", &|_| {})
            .unwrap()
            .unwrap();
        assert_eq!(got, vendor.join(WHL));
        assert_eq!(std::fs::read(&got).unwrap(), b"wheel");
        // the kept copy wins next time, even with nothing left in Downloads
        let again = resolve_in(None, &vendor, &[], "win_amd64", &|_| {})
            .unwrap()
            .unwrap();
        assert_eq!(again, vendor.join(WHL));
    }

    #[test]
    fn extracts_the_wheel_from_a_zip() {
        let d = tmp("zip");
        let zp = d.join("spinnaker_python-4.4.0.246-cp312-cp312-win_amd64.zip");
        let mut z = zip::ZipWriter::new(std::fs::File::create(&zp).unwrap());
        let opts: zip::write::SimpleFileOptions = Default::default();
        z.start_file("README.txt", opts).unwrap();
        z.write_all(b"x").unwrap();
        z.start_file(
            format!("spinnaker_python-4.4.0.246-cp312-cp312-win_amd64/{WHL}"),
            opts,
        )
        .unwrap();
        z.write_all(b"wheel-in-zip").unwrap();
        z.finish().unwrap();
        let vendor = d.join("vendor");
        let got = resolve_in(
            Some(zp.to_str().unwrap()),
            &vendor,
            &[],
            "win_amd64",
            &|_| {},
        )
        .unwrap()
        .unwrap();
        assert_eq!(got, vendor.join(WHL));
        assert_eq!(std::fs::read(&got).unwrap(), b"wheel-in-zip");
    }

    #[test]
    fn finds_the_lab_sdk_folder_deep_in_dropbox_and_skips_environments() {
        let d = tmp("deep");
        let sdk =
            d.join("GaTech Dropbox/Matthew/research-root/research/binderjet/code/sdk-4.4.0.246");
        std::fs::create_dir_all(&sdk).unwrap();
        let zip = "spinnaker_python-4.4.0.246-cp312-cp312-win_amd64.zip";
        std::fs::write(sdk.join(zip), b"z").unwrap();
        let venv = d.join("GaTech Dropbox/.venv/x");
        std::fs::create_dir_all(&venv).unwrap();
        std::fs::write(venv.join(WHL), b"w").unwrap();
        let found = search(&[(d.join("GaTech Dropbox"), 8)], "win_amd64").unwrap();
        assert_eq!(found, sdk.join(zip));
    }

    #[test]
    fn prefers_a_wheel_over_an_archive_and_reports_nothing_when_absent() {
        let d = tmp("prefer");
        std::fs::write(
            d.join("spinnaker_python-4.4.0.246-cp312-cp312-win_amd64.zip"),
            b"z",
        )
        .unwrap();
        std::fs::write(d.join(WHL), b"w").unwrap();
        assert_eq!(search(&[(d.clone(), 0)], "win_amd64"), Some(d.join(WHL)));
        let empty = tmp("empty");
        assert!(resolve_in(
            None,
            &empty.join("v"),
            &[(empty.clone(), 2)],
            "win_amd64",
            &|_| {}
        )
        .unwrap()
        .is_none());
    }
}
