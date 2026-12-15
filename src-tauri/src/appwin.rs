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
                v.push(
                    r.join(format!("{app}.app"))
                        .join("Contents/MacOS")
                        .join(bin),
                );
            }
        }
    } else if cfg!(windows) {
        let env = |k: &str| std::env::var_os(k).map(PathBuf::from);
        for base in [
            env("ProgramFiles"),
            env("ProgramFiles(x86)"),
            env("LOCALAPPDATA"),
        ]
        .into_iter()
        .flatten()
        {
            v.push(base.join(r"Google\Chrome\Application\chrome.exe"));
        }
        for base in [env("ProgramFiles(x86)"), env("ProgramFiles")]
            .into_iter()
            .flatten()
        {
            v.push(base.join(r"Microsoft\Edge\Application\msedge.exe"));
        }
    } else {
        for name in [
            "google-chrome",
            "google-chrome-stable",
            "chromium",
            "chromium-browser",
            "microsoft-edge",
            "brave-browser",
        ] {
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

/// Local port of the suite's Chrome profile's DevTools endpoint. It lets the suite find a
/// tool's window that is already open and bring it to the front instead of opening another.
/// It only listens on 127.0.0.1 and only for the suite's own profile.
pub const DEBUG_PORT: u16 = 39222;

#[derive(serde::Deserialize)]
struct Target {
    id: String,
    #[serde(rename = "type")]
    kind: String,
    url: String,
}

/// The part of a tool's address that all its pages share: scheme, host, port and the
/// folder of its start page (so two web apps on the same host stay apart).
pub fn url_scope(url: &str) -> String {
    let u = url.split(['#', '?']).next().unwrap_or(url);
    match u.rfind('/') {
        Some(i) if i > u.find("://").map(|j| j + 2).unwrap_or(0) => u[..=i].to_string(),
        _ => format!("{u}/"),
    }
}

fn client() -> reqwest::blocking::Client {
    reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_millis(600))
        .no_proxy()
        .build()
        .expect("http client")
}

/// Does a window at `target` show the page asked for at `url`? Any page of the tool counts
/// when `strict` is off. With it on, a tool's start page and its other pages (a separate tile,
/// such as the slicer's rip.html) are told apart, so each tile brings up its own window.
pub fn same_page(url: &str, target: &str, strict: bool) -> bool {
    let scope = url_scope(url);
    if !(target.starts_with(&scope) || format!("{target}/") == scope) {
        return false;
    }
    if !strict {
        return true;
    }
    let page = |u: &str| -> String {
        let u = u.split(['#', '?']).next().unwrap_or(u);
        let rest = u.get(scope.len()..).unwrap_or("");
        if rest.is_empty() || rest == "index.html" {
            String::new()
        } else {
            rest.to_string()
        }
    };
    page(url) == page(target)
}

/// Ok(Some(id)): a window showing this tool (strict: this page) is open. Ok(None): the browser
/// is running without one. Err: the suite's browser isn't running.
fn find_window(url: &str, strict: bool) -> Result<Option<String>, ()> {
    let list: Vec<Target> = client()
        .get(format!("http://127.0.0.1:{DEBUG_PORT}/json/list"))
        .send()
        .and_then(|r| r.json())
        .map_err(|_| ())?;
    Ok(list
        .into_iter()
        .find(|t| (t.kind == "page" || t.kind == "app") && same_page(url, &t.url, strict))
        .map(|t| t.id))
}

/// Is a window showing this address open in the suite's browser profile?
pub fn window_open(url: &str) -> bool {
    matches!(find_window(url, false), Ok(Some(_)))
}

fn activate(id: &str) -> bool {
    client()
        .get(format!("http://127.0.0.1:{DEBUG_PORT}/json/activate/{id}"))
        .send()
        .map(|r| r.status().is_success())
        .unwrap_or(false)
}

fn close(id: &str) -> bool {
    client()
        .get(format!("http://127.0.0.1:{DEBUG_PORT}/json/close/{id}"))
        .send()
        .map(|r| r.status().is_success())
        .unwrap_or(false)
}

/// Bring the tool's window to the front if it is open, otherwise open it as a standalone app
/// window. Answers true when an existing window was reused. Blocking: call off the UI thread.
pub fn open_app_window(browser: &Path, url: &str) -> std::io::Result<bool> {
    if let Ok(Some(id)) = find_window(url, true) {
        if activate(&id) {
            return Ok(true);
        }
    }
    spawn_app_window(browser, url)
}

/// Open this exact address (a hand-off: the tool's page with ?open=...): an open window of the
/// tool is closed first, so the tool shows the handed-off file in one window, not two.
pub fn open_app_window_at(browser: &Path, url: &str) -> std::io::Result<bool> {
    if let Ok(Some(id)) = find_window(url, true) {
        if close(&id) {
            std::thread::sleep(std::time::Duration::from_millis(300));
        }
    }
    spawn_app_window(browser, url)
}

fn spawn_app_window(browser: &Path, url: &str) -> std::io::Result<bool> {
    let profile = paths::base().join("browser-profile");
    std::fs::create_dir_all(&profile)?;
    let mut cmd = Command::new(browser);
    cmd.args(app_args(url, &profile))
        .arg(format!("--remote-debugging-port={DEBUG_PORT}"))
        // Extra flags for testing (e.g. --no-sandbox when running as root in a container).
        .args(
            std::env::var("RFAM_SUITE_CHROME_ARGS")
                .unwrap_or_default()
                .split_whitespace(),
        )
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
    cmd.spawn().map(|_| false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tools_pages_are_told_apart_only_when_strict() {
        let slicer = "http://127.0.0.1:8765/";
        let rip = "http://127.0.0.1:8765/rip.html";
        assert!(same_page(slicer, "http://127.0.0.1:8765/", true));
        assert!(same_page(
            slicer,
            "http://127.0.0.1:8765/index.html#x",
            true
        ));
        assert!(same_page(
            slicer,
            "http://127.0.0.1:8765/?open=%2Fa.stl",
            true
        ));
        assert!(!same_page(slicer, rip, true));
        assert!(!same_page(rip, "http://127.0.0.1:8765/", true));
        assert!(same_page(
            rip,
            "http://127.0.0.1:8765/rip.html?open=x",
            true
        ));
        assert!(same_page(slicer, rip, false));
        assert!(!same_page(slicer, "http://127.0.0.1:8020/", false));
    }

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
    fn scopes_keep_tools_apart() {
        assert_eq!(
            url_scope("http://127.0.0.1:8020/"),
            "http://127.0.0.1:8020/"
        );
        assert_eq!(url_scope("http://127.0.0.1:8020"), "http://127.0.0.1:8020/");
        assert_eq!(
            url_scope("https://mattlmccoy.github.io/ids-gui/"),
            "https://mattlmccoy.github.io/ids-gui/"
        );
        assert_eq!(
            url_scope("https://mattlmccoy.github.io/nanovna-web/#/sweep"),
            "https://mattlmccoy.github.io/nanovna-web/"
        );
        assert_ne!(
            url_scope("https://mattlmccoy.github.io/ids-gui/"),
            url_scope("https://mattlmccoy.github.io/nanovna-web/")
        );
    }

    #[test]
    fn override_must_exist() {
        assert!(find_browser(Some("/definitely/not/here")).is_none());
    }
}

#[cfg(test)]
mod live {
    //! RFAM_TEST_CHROME=/path/to/chrome cargo test appwin_live -- --ignored (needs a display).
    use super::*;

    #[test]
    #[ignore]
    fn appwin_live_second_launch_reuses_the_window() {
        let chrome = PathBuf::from(std::env::var("RFAM_TEST_CHROME").expect("RFAM_TEST_CHROME"));
        let url = std::env::var("RFAM_TEST_URL").unwrap_or("http://127.0.0.1:8799/".into());
        let pages = || -> usize {
            let l: Vec<Target> = client()
                .get(format!("http://127.0.0.1:{DEBUG_PORT}/json/list"))
                .send()
                .unwrap()
                .json()
                .unwrap();
            l.iter()
                .filter(|t| t.kind == "page" || t.kind == "app")
                .count()
        };
        assert!(
            !open_app_window(&chrome, &url).unwrap(),
            "first launch opens a window"
        );
        for _ in 0..50 {
            if find_window(&url, false).ok().flatten().is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        assert_eq!(pages(), 1);
        assert!(
            open_app_window(&chrome, &url).unwrap(),
            "second launch reuses it"
        );
        std::thread::sleep(std::time::Duration::from_millis(800));
        assert_eq!(pages(), 1, "still one window");
        let other = url.replace("8799", "8798");
        assert!(
            !open_app_window(&chrome, &other).unwrap(),
            "another tool gets its own window"
        );
        std::thread::sleep(std::time::Duration::from_millis(1500));
        assert_eq!(pages(), 2);
    }
}
