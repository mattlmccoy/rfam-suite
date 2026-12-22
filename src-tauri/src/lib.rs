//! RFAM Suite: one desktop launcher that installs, runs and updates the RFAM lab tools.

mod appwin;
mod buildlink;
mod builds;
mod busy;
mod companion;
mod diag;
mod doctor;
mod external;
mod firewall;
mod health;
mod install;
mod labkey;
mod model;
mod paths;
mod pyspin;
mod runner;
mod settings;
mod sources;

use model::{Catalog, Kind, Setting, StepDef, Tool};
use parking_lot::Mutex;
use runner::{RunState, Supervisor};
use serde::{Deserialize, Serialize};
use settings::{Settings, ToolSettings};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tauri::{Emitter, Manager, WebviewUrl, WebviewWindowBuilder};

struct App {
    catalog: Catalog,
    settings: Mutex<Settings>,
    sup: Supervisor,
    /// Tools with an install, update or rollback in progress.
    busy_ops: Mutex<std::collections::HashSet<String>>,
    /// The phone companion (off unless turned on in the Phone tab).
    companion: Arc<companion::Companion>,
    /// The health monitor's last look at everything running.
    health: Mutex<HealthNow>,
}

#[derive(Default, Clone, Serialize)]
struct HealthNow {
    at: String,
    rows: Vec<health::Row>,
    events: Vec<health::Event>,
}

type AppState = Arc<App>;

impl App {
    fn catalog_tool(&self, id: &str) -> Result<Tool, String> {
        self.catalog
            .tools
            .iter()
            .find(|t| t.id == id)
            .cloned()
            .ok_or_else(|| format!("unknown tool {id}"))
    }
    fn tool(&self, id: &str) -> Result<Tool, String> {
        let t = self.catalog_tool(id)?;
        Ok(install::effective_tool(&t, &self.settings.lock()))
    }
    fn effective_tools(&self) -> HashMap<String, Tool> {
        let s = self.settings.lock().clone();
        self.catalog
            .tools
            .iter()
            .map(|t| (t.id.clone(), install::effective_tool(t, &s)))
            .collect()
    }
}

fn err<E: std::fmt::Display>(e: E) -> String {
    format!("{e:#}")
}

#[derive(Serialize)]
struct SettingView {
    #[serde(flatten)]
    def: Setting,
    value: String,
}

#[derive(Serialize)]
struct ToolView {
    id: String,
    name: String,
    step: String,
    kind: Kind,
    summary: String,
    note: Option<String>,
    url: Option<String>,
    supported: bool,
    pinned: bool,
    source: String,
    port: Option<u16>,
    state: RunState,
    crash: Option<String>,
    current: Option<String>,
    previous: Option<String>,
    data_dir: String,
    dev_path: Option<String>,
    hidden: bool,
    settings: Vec<SettingView>,
    has_prereqs: bool,
    working: bool,
}

#[derive(Serialize)]
struct Overview {
    steps: Vec<StepDef>,
    tools: Vec<ToolView>,
    platform: &'static str,
    home: String,
}

fn view(app: &App, t: &Tool, s: &Settings) -> ToolView {
    // A page tile shows its parent's install and run state (same install, same process).
    let parent = (t.kind == Kind::Page)
        .then(|| t.page_of.as_deref().and_then(|p| app.tool(p).ok()))
        .flatten();
    let host = parent.as_ref().unwrap_or(t);
    let st = install::ToolState::load(&host.id);
    let ts = s.tool(&host.id);
    let source = match (&t.source.github, &t.source.dropbox) {
        (_, Some(d)) => format!("Dropbox release folder / {d}"),
        (Some(g), _) => format!("github.com/{g}"),
        _ => t.url.clone().unwrap_or_default(),
    };
    ToolView {
        id: t.id.clone(),
        name: t.name.clone(),
        step: t.step.clone(),
        kind: t.kind.clone(),
        summary: t.summary.clone(),
        note: t.note.clone(),
        url: t.url.clone(),
        supported: host.supported_here(),
        pinned: t.pinned,
        source,
        port: host.run.as_ref().map(|r| r.port),
        state: app.sup.state(host, s),
        crash: app.sup.crash_reason(&host.id),
        current: if ts
            .dev_path
            .as_deref()
            .map(|d| !d.trim().is_empty())
            .unwrap_or(false)
        {
            Some("dev checkout".into())
        } else {
            st.current
        },
        previous: st.previous,
        data_dir: s.data_dir(&host.id).to_string_lossy().into_owned(),
        dev_path: ts.dev_path.clone(),
        hidden: ts.hidden,
        settings: t
            .settings
            .iter()
            .map(|d| SettingView {
                value: ts.values.get(&d.key).cloned().unwrap_or_default(),
                def: d.clone(),
            })
            .collect(),
        has_prereqs: !t.prereqs.is_empty(),
        working: app.busy_ops.lock().contains(&host.id),
    }
}

#[tauri::command]
async fn overview(state: tauri::State<'_, AppState>) -> Result<Overview, String> {
    let app = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let s = app.settings.lock().clone();
        let tools = app.effective_tools();
        let views = app
            .catalog
            .tools
            .iter()
            .map(|t| view(&app, tools.get(&t.id).unwrap_or(t), &s))
            .collect();
        Overview {
            steps: app.catalog.steps.clone(),
            tools: views,
            platform: model::current_platform(),
            home: paths::base().to_string_lossy().into_owned(),
        }
    })
    .await
    .map_err(err)
}

#[derive(Serialize)]
struct UpdateInfo {
    id: String,
    current: Option<String>,
    latest: Option<sources::Release>,
    newer: bool,
    error: Option<String>,
}

/// "Check for updates": the newest release of every installable tool.
#[tauri::command]
async fn check_updates(state: tauri::State<'_, AppState>) -> Result<Vec<UpdateInfo>, String> {
    let app = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let s = app.settings.lock().clone();
        let handles: Vec<_> = app
            .catalog
            .tools
            .iter()
            .filter(|t| t.kind == Kind::Operator && t.supported_here())
            .cloned()
            .map(|t| {
                let s = s.clone();
                std::thread::spawn(move || {
                    let current = install::ToolState::load(&t.id).current;
                    match sources::list_releases(&t, &s) {
                        Ok(rels) => {
                            let latest = rels.into_iter().next();
                            let newer = match (&latest, &current) {
                                (Some(l), Some(c)) => {
                                    sources::version_from_tag(&l.version)
                                        > sources::version_from_tag(c)
                                }
                                (Some(_), None) => false,
                                _ => false,
                            };
                            UpdateInfo {
                                id: t.id.clone(),
                                current,
                                latest,
                                newer,
                                error: None,
                            }
                        }
                        Err(e) => UpdateInfo {
                            id: t.id.clone(),
                            current,
                            latest: None,
                            newer: false,
                            error: Some(err(e)),
                        },
                    }
                })
            })
            .collect();
        handles.into_iter().filter_map(|h| h.join().ok()).collect()
    })
    .await
    .map_err(err)
}

#[tauri::command]
async fn releases(
    state: tauri::State<'_, AppState>,
    id: String,
) -> Result<Vec<sources::Release>, String> {
    let app = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let t = app.catalog_tool(&id)?;
        let s = app.settings.lock().clone();
        sources::list_releases(&t, &s).map_err(err)
    })
    .await
    .map_err(err)?
}

/// A tool's changelog (Markdown), or the suite's own for id "suite". `None`: no changelog.
#[tauri::command]
async fn changelog(
    state: tauri::State<'_, AppState>,
    id: String,
) -> Result<Option<String>, String> {
    if id == "suite" {
        return Ok(Some(include_str!("../../CHANGELOG.md").to_string()));
    }
    let app = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let t = app.catalog_tool(&id)?;
        let s = app.settings.lock().clone();
        sources::changelog(&t, &s).map_err(err)
    })
    .await
    .map_err(err)?
}

/// Install `version` (newest when empty) and switch to it. A running tool is stopped and
/// restarted on the new version; if it will not start, the previous version is restored.
#[tauri::command]
async fn install_version(
    window: tauri::Window,
    state: tauri::State<'_, AppState>,
    id: String,
    version: Option<String>,
    confirm_physics: bool,
) -> Result<String, String> {
    let app = state.inner().clone();
    if !app.busy_ops.lock().insert(id.clone()) {
        return Err("Already working on this tool".into());
    }
    let w = window.clone();
    let id2 = id.clone();
    let res = tauri::async_runtime::spawn_blocking(move || -> Result<String, String> {
        let log = |line: &str| {
            let _ = w.emit("tool-progress", (id2.clone(), line.to_string()));
        };
        let cat = app.catalog_tool(&id2)?;
        let s = app.settings.lock().clone();
        let rels = sources::list_releases(&cat, &s).map_err(err)?;
        let rel = match &version {
            Some(v) => rels.into_iter().find(|r| &r.version == v),
            None => rels.into_iter().next(),
        }
        .ok_or("No matching release found")?;
        if cat.pinned && rel.physics && !confirm_physics {
            return Err(format!(
                "PHYSICS: {} {} is marked as a physics change and may change results. Confirm to install.",
                cat.name, rel.version
            ));
        }
        install::install_release(&cat, &rel, &s, &log).map_err(err)?;

        let before = install::ToolState::load(&id2);
        let running_tool = app.tool(&id2)?;
        let was_running = app.sup.managed(&id2);
        if was_running {
            log("Stopping the running version");
            app.sup.stop(&running_tool, false).map_err(err)?;
        }
        install::activate(&id2, &rel.version).map_err(err)?;
        if was_running {
            let t = app.tool(&id2)?;
            log("Starting the new version");
            let started = app.sup.start(&t, &s).and_then(|_| app.sup.wait_ready(&t));
            if let Err(e) = started {
                log("The new version did not start; going back to the previous one");
                let _ = app.sup.stop(&t, true);
                if let Some(prev) = before.current {
                    let _ = install::activate(&id2, &prev);
                    let t = app.tool(&id2)?;
                    let _ = app.sup.start(&t, &s);
                }
                return Err(err(e));
            }
        }
        Ok(rel.version)
    })
    .await
    .map_err(err)
    .and_then(|r| r);
    state.busy_ops.lock().remove(&id);
    let _ = window.emit("tools-changed", ());
    res
}

#[tauri::command]
async fn rollback(state: tauri::State<'_, AppState>, id: String) -> Result<String, String> {
    let app = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let s = app.settings.lock().clone();
        let t = app.tool(&id)?;
        let was_running = app.sup.managed(&id);
        if was_running {
            app.sup.stop(&t, false).map_err(err)?;
        }
        let v = install::rollback(&id).map_err(err)?;
        if was_running {
            let t = app.tool(&id)?;
            app.sup.start(&t, &s).map_err(err)?;
        }
        Ok(v)
    })
    .await
    .map_err(err)?
}

#[tauri::command]
async fn start_tool(state: tauri::State<'_, AppState>, id: String) -> Result<(), String> {
    let app = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let s = app.settings.lock().clone();
        let t = app.tool(&id)?;
        app.sup.clear_crash(&id);
        app.sup.start(&t, &s).map_err(err)?;
        app.sup.wait_ready(&t).map_err(err)
    })
    .await
    .map_err(err)?
}

#[tauri::command]
async fn stop_tool(
    state: tauri::State<'_, AppState>,
    id: String,
    force: bool,
) -> Result<String, String> {
    let app = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let t = app.tool(&id)?;
        if app.sup.managed(&id) {
            return app.sup.stop(&t, force).map(|_| String::new()).map_err(err);
        }
        // Running outside the suite (an old installer's service, or started by hand).
        let run = t.run.as_ref().ok_or("nothing to stop")?;
        if !force {
            let reasons = busy::busy_reasons(&t);
            if !reasons.is_empty() {
                return Err(format!(
                    "Not stopping {}: {}. Finish or stop it first.",
                    t.name,
                    reasons.join("; ")
                ));
            }
        }
        let done = external::stop_external(run.port).map_err(err)?;
        app.sup.note_stopped(&id);
        Ok(done)
    })
    .await
    .map_err(err)?
}

#[tauri::command]
async fn open_tool(
    handle: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    id: String,
) -> Result<String, String> {
    let t = state.tool(&id)?;
    if t.kind == Kind::Page {
        // Start the tool that serves the page if needed, then open the page in its own window.
        let parent_id = t.page_of.clone().ok_or("page has no parent tool")?;
        let app = state.inner().clone();
        let p = parent_id.clone();
        let parent = tauri::async_runtime::spawn_blocking(move || -> Result<Tool, String> {
            let s = app.settings.lock().clone();
            let pt = app.tool(&p)?;
            if !matches!(
                app.sup.state(&pt, &s),
                RunState::Running | RunState::External
            ) {
                if install::active_root(&pt.id, &s).is_none() {
                    return Err(format!(
                        "Install {} first: this page comes with it.",
                        pt.name
                    ));
                }
                app.sup.clear_crash(&pt.id);
                app.sup.start(&pt, &s).map_err(err)?;
                app.sup.wait_ready(&pt).map_err(err)?;
            }
            Ok(pt)
        })
        .await
        .map_err(err)??;
        let run = parent.run.clone().ok_or("the parent tool has no server")?;
        let url = format!(
            "{}{}",
            busy::base_url(run.port),
            t.url.clone().unwrap_or_default()
        );
        return show_tool(&handle, &state, &t, url, false).await;
    }
    let url = match &t.run {
        Some(run) => format!("{}{}", busy::base_url(run.port), run.ui),
        None => t.url.clone().ok_or("nothing to open")?,
    };
    show_tool(&handle, &state, &t, url, false).await
}

/// Tools whose pages open a handed-off file from `?open=<absolute path>` (RFAM Slicer 0.1.2+,
/// Printer 0.38.2+). An older version ignores the parameter; the suite also copies the path.
const OPENS_HANDOFF: [&str; 2] = ["rfam-slicer", "vpi"];

/// The tool's page with `?open=<path>`, or None when the tool doesn't take hand-offs.
fn handoff_url(base: &str, id: &str, path: &str) -> Option<String> {
    if !OPENS_HANDOFF.contains(&id) || path.is_empty() {
        return None;
    }
    let mut u = tauri::Url::parse(base).ok()?;
    u.query_pairs_mut().append_pair("open", path);
    Some(u.to_string())
}

/// Open the next tool of a build with the previous step's file (Builds tab, "Send to ...").
/// Answers "opened" when the tool takes the file itself, "copied" when only the tool was opened.
#[tauri::command]
async fn hand_off(
    handle: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    id: String,
    path: String,
) -> Result<String, String> {
    let t = state.tool(&id)?;
    let run = t
        .run
        .clone()
        .ok_or("this tool has no page to hand a file to")?;
    let base = format!("{}{}", busy::base_url(run.port), run.ui);
    match handoff_url(&base, &id, &path) {
        Some(url) => show_tool(&handle, &state, &t, url, true)
            .await
            .map(|_| "opened".into()),
        None => show_tool(&handle, &state, &t, base, false)
            .await
            .map(|_| "copied".into()),
    }
}

/// Show `url` in the tool's window. `fresh`: load this exact address even if the tool's window
/// is already open (a hand-off), instead of only bringing that window to the front.
async fn show_tool(
    handle: &tauri::AppHandle,
    state: &tauri::State<'_, AppState>,
    t: &Tool,
    url: String,
    fresh: bool,
) -> Result<String, String> {
    let id = t.id.clone();
    let (mode, browser) = {
        let s = state.settings.lock();
        (
            appwin::mode(s.window_mode.as_deref()),
            appwin::find_browser(s.browser_path.as_deref()),
        )
    };
    // Web-only tools (Web Serial) and the Chrome mode open as Chrome/Edge app windows.
    if mode == "chrome" || t.run.is_none() {
        if let Some(b) = browser.clone() {
            let u = url.clone();
            tauri::async_runtime::spawn_blocking(move || {
                if fresh {
                    appwin::open_app_window_at(&b, &u)
                } else {
                    appwin::open_app_window(&b, &u)
                }
            })
            .await
            .map_err(err)?
            .map_err(err)?;
            return Ok(appwin::browser_name(browser.as_ref().unwrap()));
        }
    }
    if mode == "browser" || t.run.is_none() {
        tauri_plugin_opener::open_url(&url, None::<&str>).map_err(err)?;
        return Ok("browser".into());
    }
    // The suite's own window (also the fallback when no Chrome-family browser is installed).
    let label = format!("tool-{id}");
    if let Some(w) = handle.get_webview_window(&label) {
        if fresh {
            w.navigate(url.parse().map_err(err)?).map_err(err)?;
        }
        let _ = w.unminimize();
        w.set_focus().map_err(err)?;
        return Ok("suite".into());
    }
    WebviewWindowBuilder::new(
        handle,
        label,
        WebviewUrl::External(url.parse().map_err(err)?),
    )
    .title(&t.name)
    .inner_size(1440.0, 900.0)
    .min_inner_size(800.0, 560.0)
    .build()
    .map_err(err)?;
    Ok("suite".into())
}

/// macOS runs a freshly downloaded app from a read-only temporary copy ("App Translocation")
/// until its download flag is cleared. The updater can't replace that copy, so the suite
/// offers to clear the flag once and reopen itself from /Applications.
fn translocated_app() -> Option<std::path::PathBuf> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let exe = std::env::current_exe().ok()?;
    if !exe.to_string_lossy().contains("/AppTranslocation/") {
        return None;
    }
    let bundle = exe
        .ancestors()
        .find(|p| p.extension().map(|e| e == "app").unwrap_or(false))?;
    let installed = std::path::Path::new("/Applications").join(bundle.file_name()?);
    Some(installed)
}

#[tauri::command]
fn needs_install_fix() -> Option<String> {
    translocated_app().map(|p| p.display().to_string())
}

#[tauri::command]
fn finish_install(handle: tauri::AppHandle) -> Result<(), String> {
    let app = translocated_app().ok_or("nothing to fix")?;
    if !app.exists() {
        return Err(
            "Drag RFAM Suite into the Applications folder first, then open it from there.".into(),
        );
    }
    let out = std::process::Command::new("xattr")
        .args(["-dr", "com.apple.quarantine"])
        .arg(&app)
        .output()
        .map_err(err)?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    std::process::Command::new("open")
        .arg("-n")
        .arg(&app)
        .spawn()
        .map_err(err)?;
    handle.exit(0);
    Ok(())
}

#[tauri::command]
fn tool_url(state: tauri::State<'_, AppState>, id: String) -> Result<String, String> {
    let t = state.tool(&id)?;
    if let Some(run) = &t.run {
        return Ok(format!("{}{}", busy::base_url(run.port), run.ui));
    }
    t.url.ok_or_else(|| "no address".into())
}

#[tauri::command]
fn tool_log(id: String) -> String {
    runner::log_tail(&id, 400)
}

#[tauri::command]
fn log_path(id: String) -> String {
    paths::log_file(&id).to_string_lossy().into_owned()
}

#[derive(Serialize, Deserialize)]
struct SuiteSettingsView {
    github_token_set: bool,
    lab_key_path: Option<String>,
    dropbox_release_dir: Option<String>,
    window_mode: &'static str,
    browser_path: Option<String>,
    stop_on_close: bool,
    /// The Chrome-family browser tool windows will use, if any.
    browser_found: Option<String>,
    browser_found_path: Option<String>,
}

#[tauri::command]
fn suite_settings(state: tauri::State<'_, AppState>) -> SuiteSettingsView {
    let s = state.settings.lock();
    SuiteSettingsView {
        github_token_set: s
            .github_token
            .as_deref()
            .map(|t| !t.is_empty())
            .unwrap_or(false),
        lab_key_path: s.lab_key_path.clone(),
        dropbox_release_dir: s.dropbox_release_dir.clone(),
        window_mode: appwin::mode(s.window_mode.as_deref()),
        browser_path: s.browser_path.clone(),
        stop_on_close: s.stop_on_close.unwrap_or(true),
        browser_found: appwin::find_browser(s.browser_path.as_deref())
            .map(|p| appwin::browser_name(&p)),
        browser_found_path: appwin::find_browser(s.browser_path.as_deref())
            .map(|p| p.display().to_string()),
    }
}

#[tauri::command]
fn save_suite_settings(
    state: tauri::State<'_, AppState>,
    github_token: Option<String>,
    dropbox_release_dir: Option<String>,
    window_mode: Option<String>,
    browser_path: Option<String>,
    stop_on_close: Option<bool>,
) -> Result<(), String> {
    let mut s = state.settings.lock();
    if stop_on_close.is_some() {
        s.stop_on_close = stop_on_close;
    }
    if let Some(m) = window_mode {
        s.window_mode = Some(appwin::mode(Some(&m)).to_string());
    }
    s.browser_path = browser_path.filter(|p| !p.trim().is_empty());
    if let Some(t) = github_token {
        s.github_token = if t.trim().is_empty() {
            None
        } else {
            Some(t.trim().to_string())
        };
        s.lab_key_path = None; // typed in by hand from now on
    }
    s.dropbox_release_dir = dropbox_release_dir.filter(|d| !d.trim().is_empty());
    s.save().map_err(err)
}

/// A suite with no token looks for the lab key; one whose token came from a key file re-reads it.
fn refresh_lab_key(app: &AppState) {
    let (has_token, from) = {
        let s = app.settings.lock();
        (
            s.github_token
                .as_deref()
                .map(|t| !t.is_empty())
                .unwrap_or(false),
            s.lab_key_path.clone(),
        )
    };
    let path = match (has_token, from) {
        // The remembered key file moved: follow it if it is elsewhere in the Dropbox, else keep
        // the token already saved.
        (true, Some(p)) if !Path::new(&p).exists() => match labkey::find() {
            Some(found) => found,
            None => return,
        },
        (true, Some(p)) => PathBuf::from(p),
        (true, None) => return, // a token typed in by hand: leave it alone
        (false, _) => match labkey::find() {
            Some(p) => p,
            None => return,
        },
    };
    if let Ok(t) = labkey::read(&path) {
        let mut s = app.settings.lock();
        if s.github_token.as_deref() != Some(t.as_str()) || s.lab_key_path.is_none() {
            s.github_token = Some(t);
            s.lab_key_path = Some(path.to_string_lossy().into_owned());
            let _ = s.save();
        }
    }
}

/// Use a lab key file the person picked.
#[tauri::command]
fn use_lab_key(state: tauri::State<'_, AppState>, path: String) -> Result<(), String> {
    let t = labkey::read(Path::new(&path)).map_err(err)?;
    let mut s = state.settings.lock();
    s.github_token = Some(t);
    s.lab_key_path = Some(path);
    s.save().map_err(err)
}

/// Save the current token as a lab key file in `dir` (for the lab's shared Dropbox folder).
#[tauri::command]
fn make_lab_key(state: tauri::State<'_, AppState>, dir: String) -> Result<String, String> {
    let t = state
        .settings
        .lock()
        .github_token
        .clone()
        .filter(|t| !t.is_empty())
        .ok_or_else(|| "Save a GitHub token first.".to_string())?;
    labkey::write(Path::new(&dir), &t)
        .map(|p| p.display().to_string())
        .map_err(err)
}

/// Save a tool's settings. When a changed setting feeds a post-install step (FLIR's PySpin wheel),
/// that step runs now on the installed version instead of waiting for the next install.
/// Answers what ran, or None.
#[tauri::command]
async fn save_tool_settings(
    window: tauri::Window,
    state: tauri::State<'_, AppState>,
    id: String,
    settings: ToolSettings,
) -> Result<Option<String>, String> {
    let cat = state.catalog_tool(&id)?;
    let changed: Vec<String> = {
        let mut s = state.settings.lock();
        let before = s.tool(&id);
        let keys = settings
            .values
            .iter()
            .filter(|(k, v)| !v.trim().is_empty() && before.values.get(*k) != Some(*v))
            .map(|(k, _)| k.clone())
            .collect();
        s.tools.insert(id.clone(), settings);
        s.save().map_err(err)?;
        keys
    };
    let s = state.settings.lock().clone();
    let tool = install::effective_tool(&cat, &s);
    let labels = install::steps_for_settings(&tool, &changed);
    let root = match install::active_root(&id, &s) {
        Some(r) if !labels.is_empty() && r.is_dir() => r,
        _ => return Ok(None),
    };
    let app = state.inner().clone();
    if !app.busy_ops.lock().insert(id.clone()) {
        return Err(
            "Saved, but the tool is busy installing: the new setting applies when that finishes."
                .into(),
        );
    }
    let w = window.clone();
    let id2 = id.clone();
    let res = tauri::async_runtime::spawn_blocking(move || -> Result<(), String> {
        let log = |line: &str| {
            let _ = w.emit("tool-progress", (id2.clone(), line.to_string()));
        };
        install::run_setting_steps(&tool, &root, &s, &changed, &log).map_err(err)
    })
    .await
    .map_err(err)
    .and_then(|r| r);
    state.busy_ops.lock().remove(&id);
    res?;
    Ok(Some(format!(
        "{} done. Restart {} to use it.",
        labels.join(", "),
        cat.name
    )))
}

#[tauri::command]
fn tool_settings(state: tauri::State<'_, AppState>, id: String) -> ToolSettings {
    state.settings.lock().tool(&id)
}

#[derive(Serialize)]
struct PrereqResult {
    label: String,
    ok: bool,
    output: String,
    help_url: Option<String>,
}

#[derive(Serialize, Clone)]
struct RigRow {
    id: String,
    name: String,
    busy: Vec<String>,
}

#[tauri::command]
fn list_builds() -> Vec<builds::Build> {
    builds::list_in(&builds::dir())
}

#[tauri::command]
fn create_build(
    part: String,
    note: Option<String>,
    category: Option<String>,
) -> Result<builds::Build, String> {
    builds::create_in(
        &builds::dir(),
        &part,
        note,
        category.as_deref().unwrap_or(""),
    )
    .map_err(err)
}

#[tauri::command]
fn edit_build(
    id: String,
    part: String,
    note: String,
    category: String,
) -> Result<builds::Build, String> {
    builds::edit_in(&builds::dir(), &id, &part, &note, &category).map_err(err)
}

#[tauri::command]
fn duplicate_build(id: String) -> Result<builds::Build, String> {
    builds::duplicate_in(&builds::dir(), &id).map_err(err)
}

#[tauri::command]
fn archive_build(
    state: tauri::State<'_, AppState>,
    id: String,
    archived: bool,
) -> Result<builds::Build, String> {
    let b = builds::set_archived_in(&builds::dir(), &id, archived).map_err(err)?;
    if archived {
        untrack(&state, &id)?;
    }
    Ok(b)
}

/// Stop tracking `id` if it is the tracked build.
fn untrack(state: &AppState, id: &str) -> Result<(), String> {
    let mut s = state.settings.lock();
    if s.current_build.as_deref() == Some(id) {
        s.current_build = None;
        s.save().map_err(err)?;
    }
    Ok(())
}

#[tauri::command]
fn delete_build(state: tauri::State<'_, AppState>, id: String) -> Result<(), String> {
    builds::delete_in(&builds::dir(), &id).map_err(err)?;
    untrack(&state, &id)
}

#[tauri::command]
fn deleted_builds() -> Vec<builds::Build> {
    builds::list_deleted_in(&builds::dir())
}

#[tauri::command]
fn restore_build(id: String) -> Result<builds::Build, String> {
    builds::restore_in(&builds::dir(), &id).map_err(err)
}

#[tauri::command]
fn unlink_build_item(id: String, step: String, index: usize) -> Result<builds::Build, String> {
    builds::unlink_in(&builds::dir(), &id, &step, index).map_err(err)
}

/// The tracked build (None = not tracking). Tools started after this get its ID.
#[tauri::command]
fn current_build(state: tauri::State<'_, AppState>) -> Option<String> {
    let id = state.settings.lock().current_build.clone()?;
    builds::load_in(&builds::dir(), &id).ok().map(|_| id)
}

#[tauri::command]
fn set_current_build(state: tauri::State<'_, AppState>, id: Option<String>) -> Result<(), String> {
    if let Some(i) = &id {
        builds::load_in(&builds::dir(), i).map_err(err)?;
    }
    let mut s = state.settings.lock();
    s.current_build = id;
    s.save().map_err(err)
}

#[tauri::command]
fn link_build_item(
    id: String,
    step: String,
    label: String,
    path: String,
) -> Result<builds::Build, String> {
    builds::link_in(&builds::dir(), &id, &step, &label, &path, None, None).map_err(err)
}

#[tauri::command]
fn set_build_step(
    id: String,
    step: String,
    state: String,
    title: String,
) -> Result<builds::Build, String> {
    builds::set_step_in(&builds::dir(), &id, &step, &state, &title).map_err(err)
}

#[tauri::command]
fn export_build(id: String, dest: String) -> Result<String, String> {
    builds::export_in(&builds::dir(), &id, Path::new(&dest))
        .map(|p| p.display().to_string())
        .map_err(err)
}

#[tauri::command]
async fn save_diagnostics(
    state: tauri::State<'_, AppState>,
    dest: String,
) -> Result<String, String> {
    let checks = check_computer(state).await.unwrap_or_default();
    tauri::async_runtime::spawn_blocking(move || {
        diag::save(Path::new(&dest), &checks)
            .map(|p| p.display().to_string())
            .map_err(err)
    })
    .await
    .map_err(err)?
}

#[tauri::command]
async fn check_computer(state: tauri::State<'_, AppState>) -> Result<Vec<doctor::Check>, String> {
    let app = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let s = app.settings.lock().clone();
        let tools: Vec<Tool> = app
            .catalog
            .tools
            .iter()
            .map(|t| install::effective_tool(t, &s))
            .collect();
        let mut out = doctor::general(&tools, &s);
        for t in tools.iter().filter(|t| t.kind == Kind::Operator) {
            let running = matches!(app.sup.state(t, &s), RunState::Running | RunState::Starting);
            let listeners = t
                .run
                .as_ref()
                .map(|r| external::listeners(r.port))
                .unwrap_or_default();
            out.extend(doctor::tool_checks(t, &s, running, &listeners));
        }
        Ok(out)
    })
    .await
    .map_err(err)?
}

#[tauri::command]
async fn check_prereqs(
    state: tauri::State<'_, AppState>,
    id: String,
) -> Result<Vec<PrereqResult>, String> {
    let app = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let s = app.settings.lock().clone();
        let t = app.tool(&id)?;
        let root = install::active_root(&id, &s).ok_or("Install the tool first")?;
        Ok(t.prereqs
            .iter()
            .map(|p| {
                let prog = install::resolve_program(&t, &root, &p.check[0]);
                let out = install::hide_console(
                    std::process::Command::new(prog)
                        .args(&p.check[1..])
                        .current_dir(&root),
                )
                .output();
                match out {
                    Ok(o) => PrereqResult {
                        label: p.label.clone(),
                        ok: o.status.success(),
                        output: format!(
                            "{}{}",
                            String::from_utf8_lossy(&o.stdout),
                            String::from_utf8_lossy(&o.stderr)
                        ),
                        help_url: p.help_url.clone(),
                    },
                    Err(e) => PrereqResult {
                        label: p.label.clone(),
                        ok: false,
                        output: err(e),
                        help_url: p.help_url.clone(),
                    },
                }
            })
            .collect())
    })
    .await
    .map_err(err)?
}

// ------------------------------------------------------------------ phone companion

fn companion_ports(tools: &HashMap<String, Tool>) -> HashMap<String, u16> {
    [companion::TC, companion::VPI, companion::FLIR]
        .iter()
        .filter_map(|id| {
            tools
                .get(*id)
                .and_then(|t| t.run.as_ref())
                .map(|r| (id.to_string(), r.port))
        })
        .collect()
}

fn apply_companion(app: &AppState) {
    let s = app.settings.lock().clone();
    app.companion
        .set_ports(companion_ports(&app.effective_tools()));
    app.companion.configure(
        s.companion_enabled.unwrap_or(false),
        s.companion_port.unwrap_or(companion::DEFAULT_PORT),
        s.companion_any_network.unwrap_or(false),
        s.companion_deadman_s
            .unwrap_or(companion::DEFAULT_DEADMAN_S),
        s.companion_ntfy.clone(),
    );
}

#[derive(Serialize, Deserialize)]
struct CompanionSettings {
    enabled: bool,
    port: u16,
    any_network: bool,
    deadman_s: u64,
    ntfy: Option<String>,
}

#[tauri::command]
fn companion_status(state: tauri::State<'_, AppState>) -> companion::Status {
    state.companion.status()
}

#[tauri::command]
fn companion_settings(state: tauri::State<'_, AppState>) -> CompanionSettings {
    let s = state.settings.lock();
    CompanionSettings {
        enabled: s.companion_enabled.unwrap_or(false),
        port: s.companion_port.unwrap_or(companion::DEFAULT_PORT),
        any_network: s.companion_any_network.unwrap_or(false),
        deadman_s: s
            .companion_deadman_s
            .unwrap_or(companion::DEFAULT_DEADMAN_S),
        ntfy: s.companion_ntfy.clone(),
    }
}

#[tauri::command]
fn save_companion_settings(
    state: tauri::State<'_, AppState>,
    settings: CompanionSettings,
) -> Result<companion::Status, String> {
    if settings.port < 1024 {
        return Err("pick a port from 1024 up".into());
    }
    {
        let mut s = state.settings.lock();
        s.companion_enabled = Some(settings.enabled);
        s.companion_port = Some(settings.port);
        s.companion_any_network = Some(settings.any_network);
        s.companion_deadman_s = Some(settings.deadman_s.clamp(5, 120));
        s.companion_ntfy = settings
            .ntfy
            .map(|x| x.trim().to_string())
            .filter(|x| !x.is_empty());
        s.save().map_err(err)?;
    }
    apply_companion(&state);
    Ok(state.companion.status())
}

#[tauri::command]
fn companion_pair(state: tauri::State<'_, AppState>) -> Result<companion::PairView, String> {
    if !state.companion.status().listening {
        return Err("turn the phone companion on first".into());
    }
    Ok(state.companion.start_pairing())
}

#[tauri::command]
fn companion_cancel_pair(state: tauri::State<'_, AppState>) {
    state.companion.cancel_pairing()
}

#[tauri::command]
fn companion_grant(
    state: tauri::State<'_, AppState>,
    device: String,
    minutes: u64,
) -> Result<(), String> {
    state.companion.grant(&device, minutes)
}

#[tauri::command]
fn companion_end_grant(state: tauri::State<'_, AppState>) {
    state.companion.end_grant()
}

#[tauri::command]
fn companion_forget(state: tauri::State<'_, AppState>, device: String) {
    state.companion.forget(&device)
}

/// Windows Firewall rules that would stop phones reaching the suite (nothing to check elsewhere).
#[tauri::command]
async fn companion_firewall() -> Result<firewall::Firewall, String> {
    tauri::async_runtime::spawn_blocking(firewall::check)
        .await
        .map_err(err)
}

/// Disable those block rules and allow the suite in (Windows asks for administrator approval).
#[tauri::command]
async fn companion_firewall_fix() -> Result<firewall::Firewall, String> {
    let fw = tauri::async_runtime::spawn_blocking(firewall::fix)
        .await
        .map_err(err)??;
    runner::append_log(
        "companion",
        &format!(
            "windows firewall fix run; still blocking: {:?}",
            fw.blocking
        ),
    );
    Ok(fw)
}

/// Grace period after a tool's window closes before the tool is stopped.
const CLOSE_GRACE: std::time::Duration = std::time::Duration::from_secs(15);

/// Stop tools whose window was open and has been closed for CLOSE_GRACE, unless they are busy.
/// Only tools the suite started, and only once their window has been seen, so a tool started
/// without a window (or adopted from before) is never stopped this way.
fn stop_closed_tools(
    handle: &tauri::AppHandle,
    app: &App,
    tools: &HashMap<String, Tool>,
    s: &Settings,
    seen: &mut HashMap<String, std::time::Instant>,
) -> Vec<String> {
    let mode = appwin::mode(s.window_mode.as_deref());
    if mode == "browser" {
        return Vec::new(); // a normal browser tab can't be watched
    }
    let mut stopped = Vec::new();
    for t in tools.values() {
        let Some(run) = &t.run else { continue };
        if !app.sup.managed(&t.id) {
            seen.remove(&t.id);
            continue;
        }
        let url = format!("{}{}", busy::base_url(run.port), run.ui);
        let open = handle
            .get_webview_window(&format!("tool-{}", t.id))
            .is_some()
            || (mode == "chrome" && appwin::window_open(&url));
        if open {
            seen.insert(t.id.clone(), std::time::Instant::now());
            continue;
        }
        let Some(last) = seen.get(&t.id) else {
            continue;
        };
        if last.elapsed() < CLOSE_GRACE || app.busy_ops.lock().contains(&t.id) {
            continue;
        }
        if busy::busy_reasons(t).is_empty() {
            runner::append_log(&t.id, "window closed; stopping");
            if app.sup.stop(t, false).is_ok() {
                stopped.push(t.id.clone());
            }
            seen.remove(&t.id);
        }
        // Busy: keep running; it is stopped once idle if the window is still closed.
    }
    stopped
}

fn health_loop(handle: &tauri::AppHandle, app: &App) {
    use tauri_plugin_notification::NotificationExt;
    let started = std::time::Instant::now();
    let mut tracker = health::Tracker::default();
    let mut procs = health::Procs::default();
    let (mut risks, mut looks) = (Vec::new(), 0u32);
    app.health.lock().events = health::events();
    loop {
        // The Windows settings change rarely: read them every 10 minutes.
        if looks % 20 == 0 {
            risks = health::windows_risks();
        }
        looks += 1;
        procs.refresh();
        let tools = app.effective_tools();
        // A sleep timeout or a waiting update only matters while something is under way.
        let risks_now: &[String] = if app.sup.any_busy() { &risks } else { &[] };
        let mut samples = vec![health::sample_computer(
            &procs,
            doctor::free_space(&paths::base()),
            risks_now,
        )];
        // An installed release's manifest predates `watch`, so it always comes from the catalog.
        for t in &app.catalog.tools {
            let installed = tools.get(&t.id).unwrap_or(t);
            samples.extend(health::sample_tool(installed, t.watch.as_ref(), &procs));
        }
        samples.extend(health::sample_pages(&procs, appwin::DEBUG_PORT));
        for id in app.sup.take_stopped() {
            tracker.forget(&id);
        }
        let (rows, found) = tracker.observe(&samples, started.elapsed().as_secs_f64());
        let when = chrono::Local::now().to_rfc3339();
        let new: Vec<health::Event> = found
            .into_iter()
            .map(|(level, name, text)| health::Event {
                when: when.clone(),
                level,
                name,
                text,
            })
            .collect();
        health::record(&rows, &new);
        for e in new.iter().filter(|e| e.level != health::Level::Info) {
            let _ = handle
                .notification()
                .builder()
                .title(&e.name)
                .body(&e.text)
                .show();
            app.companion.notify(&e.name, &e.text);
        }
        let now = {
            let mut h = app.health.lock();
            h.at = when;
            h.rows = rows;
            h.events.splice(0..0, new.into_iter().rev());
            h.events.truncate(health::KEEP_EVENTS);
            h.clone()
        };
        let _ = handle.emit("health", now);
        std::thread::sleep(health::PERIOD);
    }
}

#[tauri::command]
fn health_now(state: tauri::State<'_, AppState>) -> HealthNow {
    state.health.lock().clone()
}

pub fn run() {
    let catalog = model::builtin_catalog();
    let app: AppState = Arc::new(App {
        catalog,
        settings: Mutex::new(Settings::load()),
        sup: Supervisor::default(),
        busy_ops: Mutex::new(Default::default()),
        companion: companion::Companion::new(),
        health: Mutex::new(Default::default()),
    });
    apply_companion(&app);
    {
        let tools: Vec<Tool> = app.effective_tools().into_values().collect();
        app.sup.adopt(&tools);
    }

    tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .manage(app.clone())
        .setup(move |a| {
            // Tools report what they make to the tracked build (buildlink.rs).
            {
                let handle = a.handle().clone();
                buildlink::start(move |b| {
                    let _ = handle.emit("build-linked", b.clone());
                });
            }
            // Private tools: pick up (or refresh) the lab key from the shared Dropbox.
            {
                let app = app.clone();
                std::thread::spawn(move || refresh_lab_key(&app));
            }
            // Rig status: what each running tool is busy with, for the strip under the app row,
            // and a desktop notification when a print, recording, sinter or job finishes.
            {
                let handle = a.handle().clone();
                let app = app.clone();
                std::thread::spawn(move || {
                    let mut prev: HashMap<String, Vec<String>> = HashMap::new();
                    loop {
                        std::thread::sleep(std::time::Duration::from_secs(8));
                        let s = app.settings.lock().clone();
                        let mut rows = Vec::new();
                        for t in app.effective_tools().values() {
                            if t.busy.is_empty() {
                                continue;
                            }
                            let st = app.sup.state(t, &s);
                            if !matches!(st, RunState::Running | RunState::External) {
                                prev.remove(&t.id);
                                continue;
                            }
                            let busy: Vec<String> = busy::busy_reasons(t)
                                .into_iter()
                                .filter(|r| !r.starts_with("could not check"))
                                .collect();
                            let before =
                                prev.insert(t.id.clone(), busy.clone()).unwrap_or_default();
                            app.sup.note_busy(&t.id, &busy);
                            if !before.is_empty() && busy.is_empty() {
                                use tauri_plugin_notification::NotificationExt;
                                let _ = handle
                                    .notification()
                                    .builder()
                                    .title(format!("{} is done", t.name))
                                    .body(format!("Finished: {}.", before.join(", ")))
                                    .show();
                                runner::append_log(
                                    &t.id,
                                    &format!("finished: {}", before.join(", ")),
                                );
                                app.companion.notify(
                                    &format!("{} is done", t.name),
                                    &format!("Finished: {}.", before.join(", ")),
                                );
                            }
                            rows.push(RigRow {
                                id: t.id.clone(),
                                name: t.name.clone(),
                                busy,
                            });
                        }
                        rows.sort_by(|a, b| a.name.cmp(&b.name));
                        app.companion
                            .set_jobs(serde_json::to_value(&rows).unwrap_or_default());
                        let _ = handle.emit("rig-status", rows);
                    }
                });
            }
            // Health monitor: read-only (health.rs).
            {
                let handle = a.handle().clone();
                let app = app.clone();
                std::thread::spawn(move || health_loop(&handle, &app));
            }
            // Watch the tools: restart a tool that exits on its own, tell the UI what changed.
            let handle = a.handle().clone();
            let app = app.clone();
            std::thread::spawn(move || {
                // When each tool's window was last seen open.
                let mut seen: HashMap<String, std::time::Instant> = HashMap::new();
                loop {
                    std::thread::sleep(std::time::Duration::from_secs(3));
                    let s = app.settings.lock().clone();
                    let tools = app.effective_tools();
                    app.companion.set_ports(companion_ports(&tools));
                    let mut changed = app.sup.tick(&tools, &s);
                    if s.stop_on_close.unwrap_or(true) {
                        changed.extend(stop_closed_tools(&handle, &app, &tools, &s, &mut seen));
                    }
                    if !changed.is_empty() {
                        let _ = handle.emit("tools-changed", ());
                    }
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            overview,
            check_updates,
            releases,
            changelog,
            install_version,
            rollback,
            start_tool,
            stop_tool,
            open_tool,
            needs_install_fix,
            finish_install,
            tool_url,
            hand_off,
            tool_log,
            log_path,
            suite_settings,
            save_suite_settings,
            save_tool_settings,
            tool_settings,
            check_prereqs,
            check_computer,
            health_now,
            save_diagnostics,
            list_builds,
            create_build,
            edit_build,
            duplicate_build,
            archive_build,
            delete_build,
            deleted_builds,
            restore_build,
            unlink_build_item,
            current_build,
            set_current_build,
            link_build_item,
            set_build_step,
            export_build,
            use_lab_key,
            make_lab_key,
            companion_status,
            companion_settings,
            save_companion_settings,
            companion_pair,
            companion_cancel_pair,
            companion_grant,
            companion_end_grant,
            companion_forget,
            companion_firewall,
            companion_firewall_fix
        ])
        .build(tauri::generate_context!())
        .expect("error while building RFAM Suite")
        .run(|handle, event| {
            if let tauri::RunEvent::ExitRequested { .. } = event {
                let app = handle.state::<AppState>();
                let left = app.sup.shutdown(&app.effective_tools());
                if !left.is_empty() {
                    eprintln!("left running because busy: {}", left.join(", "));
                }
            }
        });
}

/// End-to-end check against a real tool: publish a checkout to a fake Dropbox folder, install
/// it, start it, ask whether it is busy, stop it, update to a second version, roll back.
/// Needs network for `uv`. Run with:
/// `RFAM_E2E_REPO=/path/to/vention-printer-interface cargo test e2e -- --ignored --nocapture`
#[cfg(test)]
mod e2e {
    use super::*;
    use std::io::Write;
    use std::path::Path;

    fn zip_dir(src: &Path, out: &Path) {
        let files = std::process::Command::new("git")
            .args(["ls-files"])
            .current_dir(src)
            .output()
            .unwrap();
        let mut w = zip::ZipWriter::new(std::fs::File::create(out).unwrap());
        let o = zip::write::SimpleFileOptions::default();
        for f in String::from_utf8_lossy(&files.stdout).lines() {
            let p = src.join(f);
            if !p.is_file() {
                continue;
            }
            w.start_file(format!("pkg/{f}"), o).unwrap();
            w.write_all(&std::fs::read(p).unwrap()).unwrap();
        }
        w.finish().unwrap();
    }

    fn publish(root: &Path, zip: &Path, versions: &[&str]) {
        let dir = root.join("vpi");
        std::fs::create_dir_all(&dir).unwrap();
        let mut rels = Vec::new();
        for v in versions {
            let name = format!("vpi-{v}.zip");
            std::fs::copy(zip, dir.join(&name)).unwrap();
            rels.push(serde_json::json!({"version": v, "file": name}));
        }
        std::fs::write(
            dir.join("index.json"),
            serde_json::json!({"releases": rels}).to_string(),
        )
        .unwrap();
    }

    #[test]
    #[ignore]
    fn e2e_install_start_busy_stop_update_rollback() {
        let repo = std::env::var("RFAM_E2E_REPO").expect("set RFAM_E2E_REPO");
        let home = std::env::temp_dir().join(format!("rfam-e2e-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::env::set_var("RFAM_SUITE_HOME", home.join("suite"));
        let drop = home.join("dropbox");
        let zip = home.join("src.zip");
        std::fs::create_dir_all(&home).unwrap();
        zip_dir(Path::new(&repo), &zip);
        publish(&drop, &zip, &["0.25.0"]);

        let mut tool = model::builtin_catalog()
            .tools
            .into_iter()
            .find(|t| t.id == "vpi")
            .unwrap();
        tool.source = model::Source {
            github: None,
            asset: None,
            dropbox: Some("vpi".into()),
            changelog: None,
        };
        let mut s = Settings::default();
        s.dropbox_release_dir = Some(drop.to_string_lossy().into());
        let log = |l: &str| println!("  | {l}");

        let rels = sources::list_releases(&tool, &s).unwrap();
        install::install_release(&tool, &rels[0], &s, &log).unwrap();
        install::activate("vpi", "0.25.0").unwrap();

        let sup = Supervisor::default();
        let t = install::effective_tool(&tool, &s);
        assert_eq!(sup.state(&t, &s), RunState::Stopped);
        sup.start(&t, &s).unwrap();
        sup.wait_ready(&t).unwrap();
        assert_eq!(sup.state(&t, &s), RunState::Running);
        let reasons = busy::busy_reasons(&t);
        println!("busy reasons when idle: {reasons:?}");
        assert!(
            reasons.is_empty(),
            "an idle simulator must not read as busy: {reasons:?}"
        );

        // A second release appears: install it while the first keeps running, then switch.
        publish(&drop, &zip, &["0.25.0", "0.26.0"]);
        let rels = sources::list_releases(&tool, &s).unwrap();
        assert_eq!(rels[0].version, "0.26.0");
        install::install_release(&tool, &rels[0], &s, &log).unwrap();
        sup.stop(&t, false).unwrap();
        install::activate("vpi", "0.26.0").unwrap();
        sup.start(&t, &s).unwrap();
        sup.wait_ready(&t).unwrap();
        sup.stop(&t, false).unwrap();
        assert_eq!(install::rollback("vpi").unwrap(), "0.25.0");
        assert!(!busy::port_in_use(8020));
        let _ = std::fs::remove_dir_all(&home);
    }
}

#[cfg(test)]
mod handoff_tests {
    use super::handoff_url;

    #[test]
    fn handoff_url_adds_open_for_tools_that_take_it() {
        assert_eq!(
            handoff_url(
                "http://127.0.0.1:8765/",
                "rfam-slicer",
                "/Users/m/Hot Folder/cone&1.stl"
            )
            .as_deref(),
            Some("http://127.0.0.1:8765/?open=%2FUsers%2Fm%2FHot+Folder%2Fcone%261.stl")
        );
        assert_eq!(
            handoff_url("http://127.0.0.1:8020/", "vpi", "C:\\Hot Folder\\cone").as_deref(),
            Some("http://127.0.0.1:8020/?open=C%3A%5CHot+Folder%5Ccone")
        );
        assert_eq!(handoff_url("http://127.0.0.1:8030/", "tc", "/x"), None);
        assert_eq!(
            handoff_url("http://127.0.0.1:8765/", "rfam-slicer", ""),
            None
        );
    }
}
