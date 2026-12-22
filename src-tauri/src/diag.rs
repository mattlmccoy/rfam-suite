//! "Save diagnostics": one zip a labmate can send when something breaks. Logs, versions,
//! settings and the computer check, with every GitHub token removed.

use crate::doctor::Check;
use crate::paths;
use anyhow::Result;
use std::io::Write;
use std::path::{Path, PathBuf};

const MAX_LOG: usize = 2 * 1024 * 1024;

/// Replace anything that looks like a GitHub token with [redacted].
pub fn redact(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    loop {
        let hit = ["github_pat_", "ghp_", "gho_", "ghs_", "ghu_"]
            .iter()
            .filter_map(|p| rest.find(p).map(|i| (i, p.len())))
            .min();
        let Some((i, plen)) = hit else {
            out.push_str(rest);
            return out;
        };
        out.push_str(&rest[..i]);
        let tail = &rest[i + plen..];
        let n = tail
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(tail.len());
        out.push_str("[redacted]");
        rest = &tail[n..];
    }
}

fn tail(bytes: &[u8]) -> &[u8] {
    if bytes.len() > MAX_LOG {
        &bytes[bytes.len() - MAX_LOG..]
    } else {
        bytes
    }
}

pub fn save(dest_dir: &Path, checks: &[Check]) -> Result<PathBuf> {
    let name = format!(
        "RFAM Suite diagnostics {}.zip",
        chrono::Local::now().format("%Y-%m-%d %H%M")
    );
    let path = dest_dir.join(name);
    let mut z = zip::ZipWriter::new(std::fs::File::create(&path)?);
    let opt = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    let mut add = |name: &str, text: String| -> Result<()> {
        z.start_file(name, opt)?;
        z.write_all(redact(&text).as_bytes())?;
        Ok(())
    };
    add(
        "about.txt",
        format!(
            "RFAM Suite {}\n{} {}\nsaved {}\nTokens are removed from every file in this zip.\n",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            std::env::consts::ARCH,
            chrono::Local::now().to_rfc3339()
        ),
    )?;
    let mut report = String::new();
    for c in checks {
        report += &format!(
            "[{:?}] {} / {}: {}{}\n",
            c.status,
            c.group,
            c.label,
            c.detail,
            c.fix
                .as_ref()
                .map(|f| format!("  -> {f}"))
                .unwrap_or_default()
        );
    }
    add("check-computer.txt", report)?;
    if let Ok(b) = std::fs::read(paths::settings_file()) {
        let mut v: serde_json::Value = serde_json::from_slice(&b).unwrap_or_default();
        if let Some(o) = v.as_object_mut() {
            if o.get("github_token").map(|t| !t.is_null()).unwrap_or(false) {
                o.insert("github_token".into(), "[redacted]".into());
            }
        }
        add("settings.json", serde_json::to_string_pretty(&v)?)?;
    }
    for dir in ["logs", "health"] {
        for e in std::fs::read_dir(paths::base().join(dir))
            .into_iter()
            .flatten()
            .flatten()
        {
            if let Ok(b) = std::fs::read(e.path()) {
                add(
                    &format!("{dir}/{}", e.file_name().to_string_lossy()),
                    String::from_utf8_lossy(tail(&b)).into_owned(),
                )?;
            }
        }
    }
    for e in std::fs::read_dir(paths::base().join("tools"))
        .into_iter()
        .flatten()
        .flatten()
    {
        if let Ok(b) = std::fs::read(e.path().join("state.json")) {
            add(
                &format!("tools/{}/state.json", e.file_name().to_string_lossy()),
                String::from_utf8_lossy(&b).into_owned(),
            )?;
        }
    }
    z.finish()?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::redact;

    #[test]
    fn tokens_are_removed() {
        assert_eq!(
            redact("token github_pat_11ABC_def123 ok"),
            "token [redacted] ok"
        );
        assert_eq!(redact("a ghp_XYZ9\nb"), "a [redacted]\nb");
        assert_eq!(redact("nothing here"), "nothing here");
        assert_eq!(redact("ghp_a ghp_b"), "[redacted] [redacted]");
    }
}
