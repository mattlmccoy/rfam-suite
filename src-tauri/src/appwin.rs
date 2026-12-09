//! Tool windows. By default a tool opens as a Chrome (or Edge) "app" window: its own window
//! with no tabs or address bar, running on Chrome's engine, which the tools are built and
//! tested in, and which has Web Serial for the USB tools. A separate browser profile under the
//! suite's folder keeps these windows (and their serial-port permissions) apart from the
//! person's everyday browsing. Without Chrome or Edge the suite falls back to its own window.

use crate::paths;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Where tools open: "chrome" (default), "suite" (the suite's own window) or "browser".
pub fn mode(setting: Option<&str>) -> &'static str {
    match setting {
        Some("suite") => "suite",
        Some("browser") => "browser",
        _ => "chrome",
    }
}

fn candidates() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = Vec::new();
    if cfg!(target_os = "macos") {
        let apps = [
            ("Google Chrome", "Google Chrome"),
            ("Microsoft Edge", "Microsoft Edge"),
            ("Chromium", "Chromium"),
            ("Brave Browser", "Brave Browser"),
        ];
        let mut roots = vec![PathBuf::from("/Applications")];
        if let Some(h) = dirs::home_dir() {
            roots.push(h.join("Applications"));
        }
        for (app, bin) in apps {
            for r in &roots {
                v.push(r.join(format!("{app}.app")).join("Contents/MacOS").join(bin));
            }
        }
    } else if cfg!(windows) {
        let env = |k: &str| std::env::var_os(k).map(PathBuf::from);
        for base in [env("ProgramFiles"), env("ProgramFiles(x86)"), env("LOCALAPPDATA")].into_iter().flatten() {
            v.push(base.join(r"Google\Chrome\Application\chrome.exe"));
        }
        for base in [env("ProgramFiles(x86)"), env("ProgramFiles")].into_iter().flatten() {
            v.push(base.join(r"Microsoft\Edge\Application\msedge.exe"));
        }
    } else {
        for name in ["google-chrome", "google-chrome-stable", "chromium", "chromium-browser", "microsoft-edge", "brave-browser"] {
            if let Some(path) = std::env::var_os("PATH") {
                for dir in std::env::split_paths(&path) {
                    v.push(dir.join(name));
                }
            }
        }
    }
    v
}

/// The Chrome-family browser to use: the one set in Settings if it exists, else the first found.
pub fn find_browser(override_path: Option<&str>) -> Option<PathBuf> {
    if let Some(p) = override_path.filter(|p| !p.trim().is_empty()) {
        let p = PathBuf::from(p.trim());
        return p.exists().then_some(p);
    }
    candidates().into_iter().find(|p| p.is_file())
}

pub fn browser_name(p: &Path) -> String {
    let s = p.to_string_lossy().to_lowercase();
    if s.contains("edge") {
        "Microsoft Edge"
    } else if s.contains("brave") {
        "Brave"
    } else if s.contains("chromium") {
        "Chromium"
    } else {
        "Google Chrome"
    }
    .into()
}

pub fn app_args(url: &str, profile: &Path) -> Vec<String> {
    vec![
        format!("--app={url}"),
        format!("--user-data-dir={}", profile.display()),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--window-size=1440,900".into(),
    ]
}

/// Open `url` as a standalone app window. Returns once the browser has been started.
pub fn open_app_window(browser: &Path, url: &str) -> std::io::Result<()> {
    let profile = paths::base().join("browser-profile");
    std::fs::create_dir_all(&profile)?;
    let mut cmd = Command::new(browser);
    cmd.args(app_args(url, &profile))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // Its own process group: the windows stay open if the suite quits.
        cmd.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        cmd.creation_flags(DETACHED_PROCESS);
    }
    cmd.spawn().map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes() {
        assert_eq!(mode(None), "chrome");
        assert_eq!(mode(Some("suite")), "suite");
        assert_eq!(mode(Some("nonsense")), "chrome");
    }

    #[test]
    fn args_make_an_app_window_with_its_own_profile() {
        let a = app_args("http://127.0.0.1:8020/", Path::new("/x/profile"));
        assert_eq!(a[0], "--app=http://127.0.0.1:8020/");
        assert_eq!(a[1], "--user-data-dir=/x/profile");
    }

    #[test]
    fn override_must_exist() {
        assert!(find_browser(Some("/definitely/not/here")).is_none());
    }
}
