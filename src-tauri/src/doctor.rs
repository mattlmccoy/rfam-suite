//! "Check this computer": one pass over everything an install or a start depends on, with a
//! plain answer per item. Unknown is never shown as OK.

use crate::install;
use crate::labkey;
use crate::model::{Kind, Tool};
use crate::paths;
use crate::settings::Settings;
use crate::sources;
use serde::Serialize;
use std::path::Path;
use std::process::Command;

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Ok,
    Warn,
    Fail,
    Unknown,
}

#[derive(Debug, Clone, Serialize)]
pub struct Check {
    pub group: String,
    pub label: String,
    pub status: Status,
    pub detail: String,
    /// What to do about it, in one sentence.
    pub fix: Option<String>,
}

fn check(
    group: &str,
    label: &str,
    status: Status,
    detail: impl Into<String>,
    fix: Option<&str>,
) -> Check {
    Check {
        group: group.into(),
        label: label.into(),
        status,
        detail: detail.into(),
        fix: fix.map(str::to_string),
    }
}

const GB: u64 = 1024 * 1024 * 1024;
/// Warn this many days before the GitHub token stops working.
pub const EXPIRY_WARN_DAYS: i64 = 30;

/// Days from `now` until a GitHub expiry header such as "2027-12-09 21:00:00 -0500".
pub fn days_left(header: &str, now: chrono::DateTime<chrono::FixedOffset>) -> Option<i64> {
    let t = chrono::DateTime::parse_from_str(header.trim(), "%Y-%m-%d %H:%M:%S %z").ok()?;
    Some((t - now).num_days())
}

pub fn token_expiry_check(
    header: Option<&str>,
    now: chrono::DateTime<chrono::FixedOffset>,
) -> Check {
    const G: &str = "GitHub access";
    let fix = Some("Regenerate the token on GitHub, paste it in Settings, then save the lab key again so every computer gets it.");
    match header.map(|h| (h, days_left(h, now))) {
        None => check(
            G,
            "Token expiry",
            Status::Ok,
            "GitHub reports no expiry date for this token.",
            None,
        ),
        Some((h, None)) => check(
            G,
            "Token expiry",
            Status::Unknown,
            format!("GitHub said \"{h}\", which the suite can't read."),
            None,
        ),
        Some((h, Some(d))) if d < 0 => check(
            G,
            "Token expiry",
            Status::Fail,
            format!("The token expired ({h})."),
            fix,
        ),
        Some((h, Some(d))) if d <= EXPIRY_WARN_DAYS => check(
            G,
            "Token expiry",
            Status::Warn,
            format!("The token expires in {d} days ({h})."),
            fix,
        ),
        Some((h, Some(d))) => check(
            G,
            "Token expiry",
            Status::Ok,
            format!("Expires in {d} days ({h})."),
            None,
        ),
    }
}

pub fn free_space(path: &Path) -> Option<u64> {
    let mut p = path.to_path_buf();
    while !p.exists() {
        p = p.parent()?.to_path_buf();
    }
    fs2::available_space(&p).ok()
}

fn computer(s: &Settings) -> Vec<Check> {
    const G: &str = "This computer";
    let mut v = Vec::new();
    v.push(check(
        G,
        "System",
        Status::Ok,
        format!(
            "{} {} · suite {}",
            std::env::consts::OS,
            std::env::consts::ARCH,
            env!("CARGO_PKG_VERSION")
        ),
        None,
    ));
    let base = paths::base();
    v.push(match free_space(&base) {
        Some(b) if b < GB => check(
            G,
            "Free disk space",
            Status::Fail,
            format!(
                "{:.1} GB free where tools are kept ({}).",
                b as f64 / GB as f64,
                base.display()
            ),
            Some("Free some space: a tool install needs a few GB."),
        ),
        Some(b) if b < 5 * GB => check(
            G,
            "Free disk space",
            Status::Warn,
            format!(
                "{:.1} GB free where tools are kept ({}).",
                b as f64 / GB as f64,
                base.display()
            ),
            Some("The slicer and HEATR together need about 3 GB."),
        ),
        Some(b) => check(
            G,
            "Free disk space",
            Status::Ok,
            format!("{:.0} GB free.", b as f64 / GB as f64),
            None,
        ),
        None => check(
            G,
            "Free disk space",
            Status::Unknown,
            format!("Couldn't read free space for {}.", base.display()),
            None,
        ),
    });
    v.push(match install::find_uv() {
        Some(p) => {
            let out = install::hide_console(Command::new(&p).arg("--version")).output();
            match out {
                Ok(o) if o.status.success() => check(
                    G,
                    "uv (Python installer)",
                    Status::Ok,
                    format!(
                        "{} ({})",
                        String::from_utf8_lossy(&o.stdout).trim(),
                        p.display()
                    ),
                    None,
                ),
                Ok(o) => check(
                    G,
                    "uv (Python installer)",
                    Status::Fail,
                    format!(
                        "{} did not run: {}",
                        p.display(),
                        String::from_utf8_lossy(&o.stderr).trim()
                    ),
                    Some("Delete it; the suite downloads a fresh copy on the next install."),
                ),
                Err(e) => check(
                    G,
                    "uv (Python installer)",
                    Status::Fail,
                    format!("{} did not run: {e}", p.display()),
                    Some("Delete it; the suite downloads a fresh copy on the next install."),
                ),
            }
        }
        None => check(
            G,
            "uv (Python installer)",
            Status::Ok,
            "Not here yet: the suite downloads it on the first install (about 20 MB).",
            None,
        ),
    });
    v.push(match crate::appwin::find_browser(s.browser_path.as_deref()) {
        Some(p) => check(G, "Chrome or Edge", Status::Ok, format!("{} ({})", crate::appwin::browser_name(&p), p.display()), None),
        None => check(G, "Chrome or Edge", Status::Warn, "Not found. Tools open in the suite's own window, and the IDS and NanoVNA pages need Chrome or Edge for USB.", Some("Install Google Chrome or Microsoft Edge.")),
    });
    v
}

/// The "Lab key" row. `find` looks for a key file in the lab Dropbox (a parameter for tests).
fn lab_key_check(
    lab_key_path: Option<&str>,
    token: Option<&str>,
    find: impl Fn() -> Option<std::path::PathBuf>,
) -> Check {
    const G: &str = "GitHub access";
    match (lab_key_path, token) {
        // The key file was moved or deleted after this computer read it: the token it held is
        // still saved here, so say that instead of a bare "file not found".
        (Some(p), Some(_)) if !Path::new(p).exists() => match find() {
            Some(found) => check(G, "Lab key", Status::Warn,
                format!("The lab key moved from {p} to {}. This computer still uses the token it read before.", found.display()),
                Some("Restart the suite to switch to the new location.")),
            None => check(G, "Lab key", Status::Warn,
                format!("The lab key file is no longer at {p} (moved or deleted). This computer still uses the token it read from it, so private tools keep working until that token expires."),
                Some("On a computer that has the token: Settings > Private tools > Save a lab key for the lab…, into the lab Dropbox.")),
        },
        (Some(p), _) => match labkey::read(Path::new(p)) {
            Ok(_) => check(G, "Lab key", Status::Ok, format!("Using {p}."), None),
            Err(e) => check(G, "Lab key", Status::Fail, format!("{e:#}"), Some("Settings > Private tools > Use lab key file…, or ask for the lab key.")),
        },
        (None, Some(_)) => check(G, "Lab key", Status::Ok, "A token typed in on this computer is used.", None),
        (None, None) => match find() {
            Some(p) => check(G, "Lab key", Status::Warn, format!("Found {} but it isn't in use yet.", p.display()), Some("Restart the suite, or Settings > Private tools > Use lab key file….")),
            None => check(G, "Lab key", Status::Fail, "No token and no lab key found, so HEATR and the RFAM Slicer can't be installed.", Some("Put the lab's Dropbox folder on this computer, or Settings > Private tools > Use lab key file….")),
        },
}
}

fn github(tools: &[Tool], s: &Settings) -> Vec<Check> {
    const G: &str = "GitHub access";
    let mut v = Vec::new();
    let token = s.github_token.as_deref().filter(|t| !t.trim().is_empty());
    v.push(lab_key_check(
        s.lab_key_path.as_deref(),
        token,
        labkey::find,
    ));
    let mut expiry: Option<String> = None;
    for t in tools.iter().filter(|t| t.kind == Kind::Operator) {
        let Some(repo) = &t.source.github else {
            continue;
        };
        let a = sources::probe_repo(repo, token);
        if expiry.is_none() {
            expiry = a.token_expires.clone();
        }
        let label = format!("{} releases", t.name);
        v.push(match (a.status, &a.error) {
            (Some(200), _) => check(
                G,
                &label,
                Status::Ok,
                format!("github.com/{repo} is readable."),
                None,
            ),
            (Some(404), _) if token.is_none() => check(
                G,
                &label,
                Status::Fail,
                format!("github.com/{repo} is private and this computer has no access."),
                Some("Use the lab key (Settings > Private tools)."),
            ),
            (Some(401), _) => check(
                G,
                &label,
                Status::Fail,
                "GitHub rejected the token (expired or revoked).",
                Some("Regenerate the token, paste it in Settings, and save the lab key again."),
            ),
            (Some(st @ (403 | 404)), _) => check(
                G,
                &label,
                Status::Fail,
                format!("The token can't read github.com/{repo} (HTTP {st})."),
                Some("On GitHub, edit the token: add this repository with Contents: Read-only."),
            ),
            (Some(st), _) => check(
                G,
                &label,
                Status::Unknown,
                format!("GitHub answered HTTP {st} for github.com/{repo}."),
                None,
            ),
            (None, Some(e)) => check(
                G,
                &label,
                Status::Unknown,
                format!("Couldn't reach GitHub: {e}"),
                Some("Check the internet connection or proxy."),
            ),
            (None, None) => check(G, &label, Status::Unknown, "No answer from GitHub.", None),
        });
    }
    if token.is_some() {
        v.push(token_expiry_check(
            expiry.as_deref(),
            chrono::Local::now().fixed_offset(),
        ));
    }
    v
}

fn run_ok(cmd: &mut Command) -> Result<String, String> {
    match install::hide_console(cmd).output() {
        Ok(o) if o.status.success() => Ok(String::from_utf8_lossy(&o.stdout).trim().to_string()),
        Ok(o) => Err(format!(
            "{}{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        )
        .trim()
        .chars()
        .take(400)
        .collect()),
        Err(e) => Err(e.to_string()),
    }
}

/// `running`: the suite's view of whether this tool is up. `listeners`: pids on its port.
pub fn tool_checks(t: &Tool, s: &Settings, running: bool, listeners: &[u32]) -> Vec<Check> {
    let g = t.name.as_str();
    let mut v = Vec::new();
    if !t.supported_here() {
        return vec![check(
            g,
            "Available here",
            Status::Ok,
            "Not made for this kind of computer; nothing to check.",
            None,
        )];
    }
    let Some(root) = install::active_root(&t.id, s) else {
        return vec![check(
            g,
            "Installed",
            Status::Ok,
            "Not installed on this computer.",
            None,
        )];
    };
    let st = install::ToolState::load(&t.id);
    v.push(check(
        g,
        "Installed",
        Status::Ok,
        format!(
            "{} at {}",
            st.current.as_deref().unwrap_or("dev checkout"),
            root.display()
        ),
        None,
    ));
    if t.setup.python.is_some() || t.setup.uv_project.is_some() {
        let py = install::venv_python(&install::venv_dir(t, &root));
        v.push(if !py.is_file() {
            check(
                g,
                "Python environment",
                Status::Fail,
                format!("{} is missing.", py.display()),
                Some("Reinstall this version (Versions > Install)."),
            )
        } else {
            match run_ok(
                Command::new(&py).args(["-c", "import sys; print(sys.version.split()[0])"]),
            ) {
                Ok(ver) => check(
                    g,
                    "Python environment",
                    Status::Ok,
                    format!("Python {ver}"),
                    None,
                ),
                Err(e) => check(
                    g,
                    "Python environment",
                    Status::Fail,
                    format!("Python did not start: {e}"),
                    Some("Reinstall this version (Versions > Install)."),
                ),
            }
        });
        for x in &t.setup.extra_envs {
            let py = install::venv_python(&root.join(&x.dir));
            let label = format!("Bundled environment {}", x.dir);
            v.push(if !py.is_file() {
                check(
                    g,
                    &label,
                    Status::Fail,
                    format!("{} is missing.", py.display()),
                    Some("Reinstall this version (Versions > Install)."),
                )
            } else {
                match run_ok(
                    Command::new(&py).args(["-c", "import sys; print(sys.version.split()[0])"]),
                ) {
                    Ok(ver) => check(g, &label, Status::Ok, format!("Python {ver}"), None),
                    Err(e) => check(
                        g,
                        &label,
                        Status::Fail,
                        format!("Python did not start: {e}"),
                        Some("Reinstall this version (Versions > Install)."),
                    ),
                }
            });
        }
    }
    let ts = s.tool(&t.id);
    for d in t
        .settings
        .iter()
        .filter(|d| d.kind == "folder" || d.kind == "file")
    {
        let val = ts
            .values
            .get(&d.key)
            .cloned()
            .filter(|x| !x.trim().is_empty())
            .or_else(|| d.default.clone());
        v.push(match val {
            Some(p) if Path::new(&p).exists() => check(g, &d.label, Status::Ok, p, None),
            Some(p) => check(
                g,
                &d.label,
                Status::Warn,
                format!("{p} doesn't exist on this computer."),
                Some("Set it in this tool's Settings."),
            ),
            None => check(
                g,
                &d.label,
                Status::Warn,
                "Not set.",
                Some("Set it in this tool's Settings."),
            ),
        });
    }
    if let Some(run) = &t.run {
        v.push(match (running, listeners.is_empty()) {
            (true, _) => check(g, &format!("Port {}", run.port), Status::Ok, "In use by this tool.", None),
            (false, true) => check(g, &format!("Port {}", run.port), Status::Ok, "Free.", None),
            (false, false) => check(
                g,
                &format!("Port {}", run.port),
                Status::Warn,
                format!("Held by another program (pid {}), so this tool can't start here.", listeners.iter().map(u32::to_string).collect::<Vec<_>>().join(", ")),
                Some("Stop the other copy (often the tool's standalone background server). Start offers to do it."),
            ),
        });
    }
    v
}

/// Every check except the per-tool ones (which need the supervisor).
pub fn general(tools: &[Tool], s: &Settings) -> Vec<Check> {
    let mut v = computer(s);
    v.extend(github(tools, s));
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> chrono::DateTime<chrono::FixedOffset> {
        chrono::DateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S %z").unwrap()
    }

    #[test]
    fn a_deleted_key_file_warns_and_says_the_saved_token_still_works() {
        let gone = "/nowhere/RFAM Suite lab key.json";
        let c = lab_key_check(Some(gone), Some("tok"), || None);
        assert_eq!(c.status, Status::Warn);
        assert!(
            c.detail.contains("no longer at") && c.detail.contains("still uses the token"),
            "{}",
            c.detail
        );
        let moved = lab_key_check(Some(gone), Some("tok"), || {
            Some("/dropbox/new/key.json".into())
        });
        assert_eq!(moved.status, Status::Warn);
        assert!(moved.detail.contains("moved"), "{}", moved.detail);
        // No token at all and the file gone is still a failure.
        assert_eq!(
            lab_key_check(Some(gone), None, || None).status,
            Status::Fail
        );
    }

    #[test]
    fn expiry_warns_inside_thirty_days_and_fails_after() {
        let now = at("2026-12-09 21:00:00 -0500");
        assert_eq!(
            token_expiry_check(Some("2027-12-09 21:00:00 -0500"), now).status,
            Status::Ok
        );
        assert_eq!(
            token_expiry_check(Some("2026-12-30 21:00:00 -0500"), now).status,
            Status::Warn
        );
        assert_eq!(
            token_expiry_check(Some("2026-12-01 21:00:00 -0500"), now).status,
            Status::Fail
        );
        assert_eq!(
            token_expiry_check(Some("next tuesday"), now).status,
            Status::Unknown
        );
        assert_eq!(token_expiry_check(None, now).status, Status::Ok);
    }
}
