//! Installing, switching and rolling back tool versions.
//!
//! Each version is installed into its own folder and prepared completely (download, unpack,
//! Python environment, post-install steps) before it becomes current. The previous version stays
//! on disk, so an update that misbehaves is one click from being undone. Results never live in
//! a version folder: `data_links` point into the tool's persistent data folder.

use crate::model::Tool;
use crate::paths;
use crate::settings::Settings;
use crate::sources::{self, Release};
use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Command;

pub const MANIFEST: &str = "rfam-tool.json";
/// Versions kept on disk besides the current and previous one.
const KEEP_EXTRA: usize = 1;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ToolState {
    pub current: Option<String>,
    pub previous: Option<String>,
    #[serde(default)]
    pub installed: Vec<String>,
}

impl ToolState {
    pub fn load(id: &str) -> ToolState {
        std::fs::read(paths::state_file(id))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }
    pub fn save(&self, id: &str) -> Result<()> {
        paths::write_atomic(&paths::state_file(id), &serde_json::to_vec_pretty(self)?)?;
        Ok(())
    }
}

pub type Log<'a> = &'a (dyn Fn(&str) + Sync);

/// Marks a log line as a progress-bar update, not text: `\u{1}<stage>\u{1}<fraction 0..1, or "-" when unknown>`.
/// The suite window draws a bar from it (src/progress.ts); lib.rs sends it on the same tool-progress event.
pub const PROGRESS_MARK: char = '\u{1}';
pub const STAGE_DOWNLOAD: &str = "download";
pub const STAGE_UNPACK: &str = "unpack";
pub const STAGE_ENV: &str = "env";
pub const STAGE_STEPS: &str = "steps";

pub fn progress_line(stage: &str, frac: Option<f64>) -> String {
    let f = frac
        .map(|f| format!("{:.3}", f.clamp(0.0, 1.0)))
        .unwrap_or_else(|| "-".into());
    format!("{PROGRESS_MARK}{stage}{PROGRESS_MARK}{f}")
}

/// Calls `log` with a progress line only when the whole percent changes (a download reads 64 KiB at a time).
pub struct Throttle(std::sync::Mutex<i64>);
impl Throttle {
    pub fn new() -> Self {
        Throttle(std::sync::Mutex::new(-1))
    }
    pub fn send(&self, log: Log, stage: &str, frac: Option<f64>) {
        let pct = frac
            .map(|f| (f.clamp(0.0, 1.0) * 100.0).floor() as i64)
            .unwrap_or(-2);
        let mut last = self.0.lock().unwrap();
        if *last != pct {
            *last = pct;
            log(&progress_line(stage, frac));
        }
    }
}

pub fn hide_console(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Run a command to completion, sending its output to the log. Fails on a non-zero exit.
pub fn run_logged(cmd: &mut Command, log: Log) -> Result<()> {
    log(&format!("$ {:?}", cmd));
    let out = hide_console(cmd)
        .output()
        .with_context(|| format!("could not start {:?}", cmd.get_program()))?;
    for line in String::from_utf8_lossy(&out.stdout)
        .lines()
        .chain(String::from_utf8_lossy(&out.stderr).lines())
    {
        log(line);
    }
    if !out.status.success() {
        bail!("{:?} exited with {}", cmd.get_program(), out.status);
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// uv

fn uv_name() -> &'static str {
    if cfg!(windows) {
        "uv.exe"
    } else {
        "uv"
    }
}

fn uv_target() -> Option<(&'static str, &'static str)> {
    // (target triple, archive extension)
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => Some(("aarch64-apple-darwin", "tar.gz")),
        ("macos", "x86_64") => Some(("x86_64-apple-darwin", "tar.gz")),
        ("windows", "x86_64") => Some(("x86_64-pc-windows-msvc", "zip")),
        ("windows", "aarch64") => Some(("aarch64-pc-windows-msvc", "zip")),
        ("linux", "x86_64") => Some(("x86_64-unknown-linux-gnu", "tar.gz")),
        ("linux", "aarch64") => Some(("aarch64-unknown-linux-gnu", "tar.gz")),
        _ => None,
    }
}

/// The uv this computer already has (the suite's own copy first), without downloading one.
pub fn find_uv() -> Option<PathBuf> {
    let own = paths::bin_dir().join(uv_name());
    if own.is_file() {
        return Some(own);
    }
    let home = dirs::home_dir().unwrap_or_default();
    let mut candidates = vec![
        home.join(".local").join("bin").join(uv_name()),
        home.join(".cargo").join("bin").join(uv_name()),
        PathBuf::from("/opt/homebrew/bin/uv"),
        PathBuf::from("/usr/local/bin/uv"),
    ];
    if let Some(path) = std::env::var_os("PATH") {
        candidates.extend(std::env::split_paths(&path).map(|p| p.join(uv_name())));
    }
    candidates.into_iter().find(|p| p.is_file())
}

/// Path to `uv`: the suite's own copy, an installed one, or a fresh download from Astral's
/// GitHub releases (free, about 20 MB, once per computer).
pub fn ensure_uv(log: Log) -> Result<PathBuf> {
    if let Some(found) = find_uv() {
        return Ok(found);
    }
    let own = paths::bin_dir().join(uv_name());
    let (target, ext) = uv_target().ok_or_else(|| anyhow!("no uv build for this computer"))?;
    let url = format!("https://github.com/astral-sh/uv/releases/latest/download/uv-{target}.{ext}");
    log(&format!("Downloading uv from {url}"));
    let bytes = reqwest::blocking::Client::builder()
        .user_agent("rfam-suite")
        .build()?
        .get(&url)
        .send()?
        .error_for_status()?
        .bytes()?;
    std::fs::create_dir_all(paths::bin_dir())?;
    let tmp = paths::bin_dir().join(format!("uv-download.{ext}"));
    std::fs::write(&tmp, &bytes)?;
    let unpack = paths::bin_dir().join("uv-unpack");
    let _ = std::fs::remove_dir_all(&unpack);
    if ext == "zip" {
        extract_zip(&tmp, &unpack, false)?;
    } else {
        let gz = flate2::read::GzDecoder::new(std::fs::File::open(&tmp)?);
        tar::Archive::new(gz).unpack(&unpack)?;
    }
    let found = walk(&unpack)
        .into_iter()
        .find(|p| p.file_name().and_then(|n| n.to_str()) == Some(uv_name()))
        .ok_or_else(|| anyhow!("uv archive did not contain {}", uv_name()))?;
    std::fs::rename(&found, &own)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&own, std::fs::Permissions::from_mode(0o755))?;
    }
    let _ = std::fs::remove_dir_all(&unpack);
    let _ = std::fs::remove_file(&tmp);
    Ok(own)
}

fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                out.extend(walk(&p));
            } else {
                out.push(p);
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// archives

/// Unpack a zip. With `strip_single_root`, a lone top-level folder (as in GitHub's source zips)
/// is removed so the tool's files land directly in `dest`. Entries that would escape `dest`
/// are refused.
pub fn extract_zip(zip_path: &Path, dest: &Path, strip_single_root: bool) -> Result<()> {
    extract_zip_with(zip_path, dest, strip_single_root, &|_, _| {})
}

/// extract_zip, calling `on(entries done, entries total)` as it goes.
pub fn extract_zip_with(
    zip_path: &Path,
    dest: &Path,
    strip_single_root: bool,
    on: &dyn Fn(usize, usize),
) -> Result<()> {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(zip_path)?)
        .with_context(|| format!("{} is not a zip archive", zip_path.display()))?;
    let mut roots = std::collections::BTreeSet::new();
    for i in 0..zip.len() {
        let f = zip.by_index(i)?;
        let p = f
            .enclosed_name()
            .ok_or_else(|| anyhow!("unsafe path in archive: {}", f.name()))?;
        if let Some(first) = p.components().next() {
            roots.insert(first.as_os_str().to_owned());
        }
    }
    let strip = strip_single_root && roots.len() == 1 && {
        // Only strip when that single root is a folder, not a lone file.
        let mut any_nested = false;
        for i in 0..zip.len() {
            if zip
                .by_index(i)?
                .enclosed_name()
                .map(|p| p.components().count() > 1)
                == Some(true)
            {
                any_nested = true;
                break;
            }
        }
        any_nested
    };
    std::fs::create_dir_all(dest)?;
    let total = zip.len();
    for i in 0..total {
        on(i, total);
        let mut f = zip.by_index(i)?;
        let rel = f.enclosed_name().unwrap();
        let rel: PathBuf = if strip {
            rel.components().skip(1).collect()
        } else {
            rel
        };
        if rel.as_os_str().is_empty() {
            continue;
        }
        let out = dest.join(&rel);
        if f.is_dir() {
            std::fs::create_dir_all(&out)?;
            continue;
        }
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut w = std::fs::File::create(&out)?;
        std::io::copy(&mut f, &mut w)?;
        #[cfg(unix)]
        if let Some(mode) = f.unix_mode() {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&out, std::fs::Permissions::from_mode(mode & 0o777))?;
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// environments

pub fn venv_dir(tool: &Tool, root: &Path) -> PathBuf {
    let base = match &tool.setup.uv_project {
        Some(p) => root.join(p),
        None => root.to_path_buf(),
    };
    let standard = base.join(".venv");
    if venv_python(&standard).is_file() {
        return standard;
    }
    // A development checkout may keep its environment under another name (HEATR uses .venv312).
    let mut others: Vec<PathBuf> = std::fs::read_dir(&base)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .map(|n| n.starts_with(".venv") || n.starts_with("venv"))
                .unwrap_or(false)
                && venv_python(p).is_file()
        })
        .collect();
    others.sort();
    others.into_iter().next().unwrap_or(standard)
}

pub fn scripts_dir(venv: &Path) -> PathBuf {
    if cfg!(windows) {
        venv.join("Scripts")
    } else {
        venv.join("bin")
    }
}

pub fn venv_python(venv: &Path) -> PathBuf {
    if cfg!(windows) {
        scripts_dir(venv).join("python.exe")
    } else {
        scripts_dir(venv).join("python")
    }
}

/// Build the tool's Python environment inside `root`.
pub fn prepare_env(tool: &Tool, root: &Path, log: Log) -> Result<()> {
    let uv = ensure_uv(log)?;
    let py = tool.setup.python.clone();
    if let Some(p) = &tool.setup.uv_project {
        let proj = root.join(p);
        let mut cmd = Command::new(&uv);
        cmd.arg("sync").arg("--project").arg(&proj).arg("--no-dev");
        if proj.join("uv.lock").is_file() {
            cmd.arg("--frozen");
        }
        if let Some(py) = &py {
            cmd.arg("--python").arg(py);
        }
        run_logged(&mut cmd, log)?;
    } else if let Some(req) = &tool.setup.requirements {
        let venv = venv_dir(tool, root);
        let mut cmd = Command::new(&uv);
        cmd.arg("venv").arg(&venv);
        if let Some(py) = &py {
            cmd.arg("--python").arg(py);
        }
        run_logged(&mut cmd, log)?;
        let mut cmd = Command::new(&uv);
        cmd.arg("pip")
            .arg("install")
            .arg("--python")
            .arg(venv_python(&venv))
            .arg("-r")
            .arg(root.join(req));
        run_logged(&mut cmd, log)?;
    }
    for env in &tool.setup.extra_envs {
        let req = root.join(&env.requirements);
        if !req.is_file() {
            continue;
        }
        let venv = root.join(&env.dir);
        log(&format!(
            "Setting up {} (Python {})...",
            env.dir, env.python
        ));
        let mut cmd = Command::new(&uv);
        cmd.arg("venv").arg(&venv).arg("--python").arg(&env.python);
        run_logged(&mut cmd, log)?;
        let mut cmd = Command::new(&uv);
        cmd.arg("pip")
            .arg("install")
            .arg("--python")
            .arg(venv_python(&venv))
            .arg("-r")
            .arg(&req);
        run_logged(&mut cmd, log)?;
    }
    Ok(())
}

/// Replace `{port}`, `{data}`, `{install}`, `{uv}`, `{venv_python}`, `{setting:KEY}`.
pub fn expand(
    arg: &str,
    tool: &Tool,
    root: &Path,
    settings: &Settings,
    uv: Option<&Path>,
) -> String {
    let ts = settings.tool(&tool.id);
    let mut s = arg.to_string();
    if let Some(run) = &tool.run {
        s = s.replace("{port}", &run.port.to_string());
    }
    s = s.replace("{data}", &settings.data_dir(&tool.id).to_string_lossy());
    s = s.replace("{install}", &root.to_string_lossy());
    s = s.replace(
        "{venv_python}",
        &venv_python(&venv_dir(tool, root)).to_string_lossy(),
    );
    if let Some(uv) = uv {
        s = s.replace("{uv}", &uv.to_string_lossy());
    }
    while let Some(start) = s.find("{setting:") {
        let Some(end) = s[start..].find('}') else {
            break;
        };
        let key = &s[start + 9..start + end];
        let val = ts.values.get(key).cloned().unwrap_or_default();
        s.replace_range(start..start + end + 1, &val);
    }
    s
}

/// Resolve argv[0]: `python` is the environment's Python; a console script found in the
/// environment runs from there; anything else is used as given.
pub fn resolve_program(tool: &Tool, root: &Path, program: &str) -> PathBuf {
    let venv = venv_dir(tool, root);
    if program == "python" {
        return venv_python(&venv);
    }
    let scripts = scripts_dir(&venv);
    for name in [program.to_string(), format!("{program}.exe")] {
        let p = scripts.join(&name);
        if p.is_file() {
            return p;
        }
    }
    PathBuf::from(program)
}

fn run_post_install(tool: &Tool, root: &Path, settings: &Settings, log: Log) -> Result<()> {
    run_steps(tool, root, settings, Pick::All, log)
}

/// Before a start: run each step whose `repair_check` fails in this version's environment.
/// Each step is tried at most once per installed version per suite session, so a computer
/// without the file (e.g. no PySpin wheel) doesn't search again on every start. Never fails the
/// start: problems are logged and the tool's own Setup page reports what is missing.
pub fn repair_before_start(tool: &Tool, root: &Path, settings: &Settings, log: Log) {
    static TRIED: std::sync::OnceLock<parking_lot::Mutex<std::collections::HashSet<String>>> =
        std::sync::OnceLock::new();
    let tried = TRIED.get_or_init(Default::default);
    let mut labels = Vec::new();
    for step in &tool.post_install {
        let Some(check) = step.repair_check.as_ref().filter(|c| !c.is_empty()) else {
            continue;
        };
        let key = format!("{}|{}|{}", tool.id, root.display(), step.label);
        if tried.lock().contains(&key) {
            continue;
        }
        let argv: Vec<String> = check
            .iter()
            .map(|a| expand(a, tool, root, settings, None))
            .collect();
        let prog = resolve_program(tool, root, &argv[0]);
        let ok = hide_console(Command::new(prog).args(&argv[1..]).current_dir(root))
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        if ok {
            continue;
        }
        tried.lock().insert(key);
        labels.push(step.label.clone());
    }
    if labels.is_empty() {
        return;
    }
    log(&format!("Repairing before start: {}", labels.join(", ")));
    if let Err(e) = run_steps(tool, root, settings, Pick::Labels(&labels), log) {
        log(&format!("Repair failed: {e}"));
    }
}

#[derive(Clone, Copy)]
enum Pick<'a> {
    All,
    /// Steps whose `when_setting` is one of these keys (the person just changed them).
    Settings(&'a [String]),
    /// Steps by label (repair before start).
    Labels(&'a [String]),
}

/// The post-install steps that depend on one of `keys` (a setting the person just changed), run
/// against an already installed version, so e.g. a PySpin wheel picked after install takes effect
/// without reinstalling. Returns the labels of the steps that ran.
pub fn steps_for_settings(tool: &Tool, keys: &[String]) -> Vec<String> {
    tool.post_install
        .iter()
        .filter(|s| {
            s.when_setting
                .as_ref()
                .map(|k| keys.contains(k))
                .unwrap_or(false)
        })
        .map(|s| s.label.clone())
        .collect()
}

pub fn run_setting_steps(
    tool: &Tool,
    root: &Path,
    settings: &Settings,
    keys: &[String],
    log: Log,
) -> Result<()> {
    run_steps(tool, root, settings, Pick::Settings(keys), log)
}

fn run_steps(tool: &Tool, root: &Path, settings: &Settings, pick: Pick, log: Log) -> Result<()> {
    // Fetched only for a step that runs uv, so e.g. an offline repair of a plain step still runs.
    let mut uv: Option<PathBuf> = None;
    let ts = settings.tool(&tool.id);
    // Only a step the person asked for by changing its setting must report failure.
    let only = match pick {
        Pick::Settings(keys) => Some(keys),
        _ => None,
    };
    for step in &tool.post_install {
        let picked = match pick {
            Pick::All => true,
            Pick::Settings(keys) => step
                .when_setting
                .as_ref()
                .map(|k| keys.contains(k))
                .unwrap_or(false),
            Pick::Labels(labels) => labels.contains(&step.label),
        };
        if !picked {
            continue;
        }
        let mut found: Option<(String, String)> = None;
        if let Some(key) = &step.when_setting {
            let value = ts
                .values
                .get(key)
                .map(|v| v.trim().to_string())
                .unwrap_or_default();
            if step.find.as_deref() == Some("pyspin") {
                match crate::pyspin::resolve(Some(&value), &|m| log(m)) {
                    Ok(Some(p)) => found = Some((key.clone(), p.to_string_lossy().to_string())),
                    Ok(None) => {
                        log(&format!(
                            "Skipped: {} (no spinnaker_python wheel for Python 3.12 in the {} setting, \
                             Downloads, Desktop, the Spinnaker folder or the lab Dropbox)",
                            step.label,
                            key
                        ));
                        continue;
                    }
                    Err(e) if step.optional && only.is_none() => {
                        log(&format!("Optional step failed: {e}"));
                        continue;
                    }
                    Err(e) => return Err(e),
                }
            } else if value.is_empty() {
                log(&format!("Skipped: {} (no {key} set)", step.label));
                continue;
            }
        }
        if uv.is_none() && step.argv.iter().any(|a| a.contains("{uv}")) {
            uv = Some(ensure_uv(log)?);
        }
        log(&format!("{}...", step.label));
        let argv: Vec<String> = step
            .argv
            .iter()
            .map(|a| match &found {
                Some((key, path)) => a.replace(&format!("{{setting:{key}}}"), path),
                None => a.clone(),
            })
            .map(|a| expand(&a, tool, root, settings, uv.as_deref()))
            .collect();
        let mut cmd = Command::new(resolve_program(tool, root, &argv[0]));
        cmd.args(&argv[1..])
            .current_dir(root)
            .envs(crate::runner::PYTHON_ENV);
        match run_logged(&mut cmd, log) {
            Ok(()) => {}
            // A step the person asked for by changing its setting must say when it fails.
            Err(e) if step.optional && only.is_none() => log(&format!("Optional step failed: {e}")),
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// Point `root/<name>` at `<data>/<name>`, moving anything the release shipped there into the
/// data folder first without overwriting existing results.
pub fn ensure_data_links(tool: &Tool, root: &Path, settings: &Settings) -> Result<()> {
    let data = settings.data_dir(&tool.id);
    for name in &tool.data_links {
        let target = data.join(name);
        std::fs::create_dir_all(&target)?;
        let link = root.join(name);
        if let Ok(meta) = std::fs::symlink_metadata(&link) {
            if meta.file_type().is_symlink() || is_junction(&link) {
                if std::fs::read_link(&link).ok().as_deref() == Some(target.as_path()) {
                    continue;
                }
                remove_link(&link)?;
            } else if meta.is_dir() {
                merge_into(&link, &target)?;
                std::fs::remove_dir_all(&link)?;
            } else {
                bail!("{} exists and is not a folder", link.display());
            }
        }
        make_dir_link(&target, &link)?;
    }
    Ok(())
}

fn merge_into(src: &Path, dst: &Path) -> Result<()> {
    std::fs::create_dir_all(dst)?;
    for e in std::fs::read_dir(src)?.flatten() {
        let to = dst.join(e.file_name());
        if e.path().is_dir() {
            merge_into(&e.path(), &to)?;
        } else if !to.exists() {
            std::fs::copy(e.path(), &to)?;
        }
    }
    Ok(())
}

#[cfg(windows)]
fn is_junction(p: &Path) -> bool {
    junction::exists(p).unwrap_or(false)
}
#[cfg(not(windows))]
fn is_junction(_p: &Path) -> bool {
    false
}

#[cfg(windows)]
fn make_dir_link(target: &Path, link: &Path) -> Result<()> {
    // Junctions need no admin rights or Developer Mode, unlike symlinks.
    junction::create(target, link).context("creating folder junction")?;
    Ok(())
}
#[cfg(not(windows))]
fn make_dir_link(target: &Path, link: &Path) -> Result<()> {
    std::os::unix::fs::symlink(target, link).context("creating folder link")?;
    Ok(())
}

fn remove_link(link: &Path) -> Result<()> {
    #[cfg(windows)]
    {
        if is_junction(link) {
            junction::delete(link)?;
            return Ok(std::fs::remove_dir(link)?);
        }
    }
    Ok(std::fs::remove_file(link).or_else(|_| std::fs::remove_dir(link))?)
}

// ---------------------------------------------------------------------------------------------
// versions

pub fn read_manifest(root: &Path) -> Option<Tool> {
    let bytes = std::fs::read(root.join(MANIFEST)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// The folder the tool runs from on this computer, if any: a development checkout set in
/// Settings, else the current installed version.
pub fn active_root(id: &str, settings: &Settings) -> Option<PathBuf> {
    if let Some(dev) = settings.tool(id).dev_path.filter(|d| !d.trim().is_empty()) {
        return Some(PathBuf::from(dev));
    }
    let st = ToolState::load(id);
    st.current.map(|v| paths::version_dir(id, &v))
}

/// The tool as it should run here: the catalog entry with the active root's manifest over it.
pub fn effective_tool(catalog_tool: &Tool, settings: &Settings) -> Tool {
    match active_root(&catalog_tool.id, settings).and_then(|r| read_manifest(&r)) {
        Some(m) => catalog_tool.with_installed_manifest(&m),
        None => catalog_tool.clone(),
    }
}

/// Download and fully prepare `release` in its own folder. Does not make it current.
pub fn install_release(
    catalog_tool: &Tool,
    release: &Release,
    settings: &Settings,
    log: Log,
) -> Result<()> {
    let id = &catalog_tool.id;
    let final_dir = paths::version_dir(id, &release.version);
    let mut state = ToolState::load(id);
    if final_dir.is_dir() && state.installed.contains(&release.version) {
        log(&format!(
            "{} {} is already installed",
            catalog_tool.name, release.version
        ));
        return Ok(());
    }
    // Prepared in its final folder: until it is recorded in state.installed it is never run,
    // and a failed attempt is wiped here and on the next try.
    let _ = std::fs::remove_dir_all(&final_dir);

    log(&format!(
        "Downloading {} {}",
        catalog_tool.name, release.version
    ));
    let bar = Throttle::new();
    let zip = sources::fetch(
        release,
        settings,
        &paths::downloads_dir(),
        &|done, total| {
            bar.send(
                log,
                STAGE_DOWNLOAD,
                total.filter(|t| *t > 0).map(|t| done as f64 / t as f64),
            );
        },
    )?;
    log("Unpacking");
    let bar = Throttle::new();
    let res = extract_zip_with(&zip, &final_dir, true, &|i, n| {
        bar.send(log, STAGE_UNPACK, Some(i as f64 / n.max(1) as f64))
    });
    let _ = std::fs::remove_file(&zip);
    res?;

    let tool = match read_manifest(&final_dir) {
        Some(m) => catalog_tool.with_installed_manifest(&m),
        None => catalog_tool.clone(),
    };
    log(&progress_line(STAGE_ENV, None));
    log("Setting up the Python environment (the first time on a computer takes a few minutes)");
    let res = prepare_env(&tool, &final_dir, log)
        .and_then(|_| {
            if !tool.post_install.is_empty() {
                log(&progress_line(STAGE_STEPS, None));
            }
            run_post_install(&tool, &final_dir, settings, log)
        })
        .and_then(|_| ensure_data_links(&tool, &final_dir, settings));
    if let Err(e) = res {
        let _ = std::fs::remove_dir_all(&final_dir);
        return Err(e);
    }
    state.installed.retain(|v| v != &release.version);
    state.installed.push(release.version.clone());
    state.save(id)?;
    log(&format!(
        "{} {} installed",
        catalog_tool.name, release.version
    ));
    Ok(())
}

/// Make `version` current; the old current becomes the rollback target.
pub fn activate(id: &str, version: &str) -> Result<()> {
    let mut st = ToolState::load(id);
    if !st.installed.iter().any(|v| v == version) {
        bail!("{version} is not installed");
    }
    if st.current.as_deref() != Some(version) {
        st.previous = st.current.take();
        st.current = Some(version.to_string());
    }
    st.save(id)?;
    prune(id)?;
    Ok(())
}

pub fn rollback(id: &str) -> Result<String> {
    let mut st = ToolState::load(id);
    let prev = st
        .previous
        .clone()
        .ok_or_else(|| anyhow!("no earlier version to go back to"))?;
    st.previous = st.current.take();
    st.current = Some(prev.clone());
    st.save(id)?;
    Ok(prev)
}

/// Remove old versions, keeping current, previous and KEEP_EXTRA more (newest first).
fn prune(id: &str) -> Result<()> {
    let mut st = ToolState::load(id);
    let mut keep: Vec<String> = st
        .current
        .iter()
        .chain(st.previous.iter())
        .cloned()
        .collect();
    let mut others: Vec<String> = st
        .installed
        .iter()
        .filter(|v| !keep.contains(v))
        .cloned()
        .collect();
    others.sort_by(|a, b| sources::version_from_tag(b).cmp(&sources::version_from_tag(a)));
    keep.extend(others.iter().take(KEEP_EXTRA).cloned());
    for v in others.iter().skip(KEEP_EXTRA) {
        let _ = std::fs::remove_dir_all(paths::version_dir(id, v));
    }
    st.installed.retain(|v| keep.contains(v));
    st.save(id)
}

#[cfg(test)]
mod venv_tests {
    use super::*;

    #[test]
    fn finds_a_differently_named_venv_in_a_checkout() {
        let d = std::env::temp_dir().join(format!("rfam-venv-{}", std::process::id()));
        let py = venv_python(&d.join(".venv312"));
        std::fs::create_dir_all(py.parent().unwrap()).unwrap();
        std::fs::write(&py, "").unwrap();
        let t = crate::model::builtin_catalog()
            .tools
            .into_iter()
            .find(|t| t.id == "heatr")
            .unwrap();
        assert_eq!(venv_dir(&t, &d), d.join(".venv312"));
        std::fs::remove_dir_all(&d).unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn tmp(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("rfam-suite-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn zip_strips_single_root_and_refuses_escape() {
        let d = tmp("zip");
        let z = d.join("a.zip");
        {
            let mut w = zip::ZipWriter::new(std::fs::File::create(&z).unwrap());
            let o = zip::write::SimpleFileOptions::default();
            w.start_file("repo-abc123/backend/x.py", o).unwrap();
            w.write_all(b"print(1)").unwrap();
            w.start_file("repo-abc123/rfam-tool.json", o).unwrap();
            w.write_all(b"{}").unwrap();
            w.finish().unwrap();
        }
        extract_zip(&z, &d.join("out"), true).unwrap();
        assert!(d.join("out/backend/x.py").is_file());

        let evil = d.join("evil.zip");
        {
            let mut w = zip::ZipWriter::new(std::fs::File::create(&evil).unwrap());
            w.start_file("../escape.txt", zip::write::SimpleFileOptions::default())
                .unwrap();
            w.write_all(b"x").unwrap();
            w.finish().unwrap();
        }
        assert!(extract_zip(&evil, &d.join("out2"), true).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn data_links_keep_existing_results() {
        let base = tmp("links");
        std::env::set_var("RFAM_SUITE_HOME", &base);
        let mut tool = crate::model::builtin_catalog()
            .tools
            .into_iter()
            .find(|t| t.id == "heatr")
            .unwrap();
        tool.data_links = vec!["outputs_eqs".into()];
        let root = base.join("v1");
        std::fs::create_dir_all(root.join("outputs_eqs/sub")).unwrap();
        std::fs::write(root.join("outputs_eqs/sub/shipped.md"), b"from release").unwrap();
        let settings = Settings::default();
        let data = settings.data_dir("heatr").join("outputs_eqs");
        std::fs::create_dir_all(data.join("sub")).unwrap();
        std::fs::write(data.join("sub/shipped.md"), b"user edit").unwrap();
        std::fs::write(data.join("run1.npz"), b"result").unwrap();
        ensure_data_links(&tool, &root, &settings).unwrap();
        assert_eq!(
            std::fs::read(root.join("outputs_eqs/run1.npz")).unwrap(),
            b"result"
        );
        // An existing result is never overwritten by what the release shipped.
        assert_eq!(
            std::fs::read(data.join("sub/shipped.md")).unwrap(),
            b"user edit"
        );
        // Idempotent.
        ensure_data_links(&tool, &root, &settings).unwrap();
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn expand_placeholders() {
        let tool = crate::model::builtin_catalog()
            .tools
            .into_iter()
            .find(|t| t.id == "vpi")
            .unwrap();
        let mut s = Settings::default();
        s.tools
            .entry("vpi".into())
            .or_default()
            .values
            .insert("VPI_IP".into(), "192.168.0.2".into());
        let r = Path::new("/x");
        assert_eq!(expand("{port}", &tool, r, &s, None), "8020");
        assert_eq!(
            expand("--ip={setting:VPI_IP}", &tool, r, &s, None),
            "--ip=192.168.0.2"
        );
        assert_eq!(expand("{setting:MISSING}", &tool, r, &s, None), "");
    }
}

#[cfg(test)]
mod setting_steps_tests {
    use super::*;

    #[test]
    fn a_changed_wheel_setting_selects_only_its_step() {
        let t = crate::model::builtin_catalog()
            .tools
            .into_iter()
            .find(|t| t.id == "flir")
            .unwrap();
        let mut t = t;
        t.post_install = vec![
            crate::model::PostInstall {
                label: "Install PySpin".into(),
                argv: vec!["x".into()],
                optional: true,
                when_setting: Some("PYSPIN_WHEEL".into()),
                find: None,
                repair_check: None,
            },
            crate::model::PostInstall {
                label: "Always".into(),
                argv: vec!["y".into()],
                optional: false,
                when_setting: None,
                find: None,
                repair_check: None,
            },
        ];
        assert_eq!(
            steps_for_settings(&t, &["PYSPIN_WHEEL".into()]),
            vec!["Install PySpin".to_string()]
        );
        assert!(steps_for_settings(&t, &["FRI_EXPERIMENTS_ROOT".into()]).is_empty());
        assert!(steps_for_settings(&t, &[]).is_empty());
    }
}

#[cfg(all(test, unix))]
mod repair_tests {
    use super::*;

    #[test]
    fn a_failing_check_reruns_its_step_once_per_session() {
        let root = std::env::temp_dir().join(format!("rfam-suite-repair-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let mut t = crate::model::builtin_catalog()
            .tools
            .into_iter()
            .find(|t| t.id == "flir")
            .unwrap();
        t.id = format!("repair-test-{}", std::process::id());
        t.post_install = vec![
            crate::model::PostInstall {
                label: "Fix".into(),
                argv: vec!["sh".into(), "-c".into(), "echo x >> ran".into()],
                optional: true,
                when_setting: None,
                find: None,
                repair_check: Some(vec!["sh".into(), "-c".into(), "test -f ok".into()]),
            },
            crate::model::PostInstall {
                label: "Other".into(),
                argv: vec!["sh".into(), "-c".into(), "touch other".into()],
                optional: true,
                when_setting: None,
                find: None,
                repair_check: None,
            },
        ];
        let s = Settings::default();
        let seen = parking_lot::Mutex::new(Vec::<String>::new());
        let log = |m: &str| seen.lock().push(m.to_string());
        repair_before_start(&t, &root, &s, &log);
        let ran = std::fs::read_to_string(root.join("ran"))
            .unwrap_or_else(|e| panic!("step did not run ({e}); log: {:?}", seen.lock()));
        assert_eq!(ran.lines().count(), 1);
        assert!(
            !root.join("other").exists(),
            "steps without a check never run at start"
        );
        // Still failing: not retried in the same session (no search on every start).
        repair_before_start(&t, &root, &s, &log);
        assert_eq!(
            std::fs::read_to_string(root.join("ran"))
                .unwrap()
                .lines()
                .count(),
            1
        );
    }

    #[test]
    fn a_passing_check_runs_nothing() {
        let root =
            std::env::temp_dir().join(format!("rfam-suite-repair-ok-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("ok"), "").unwrap();
        let mut t = crate::model::builtin_catalog()
            .tools
            .into_iter()
            .find(|t| t.id == "flir")
            .unwrap();
        t.post_install = vec![crate::model::PostInstall {
            label: "Fix".into(),
            argv: vec!["sh".into(), "-c".into(), "touch ran".into()],
            optional: true,
            when_setting: None,
            find: None,
            repair_check: Some(vec!["sh".into(), "-c".into(), "test -f ok".into()]),
        }];
        repair_before_start(&t, &root, &Settings::default(), &|_: &str| {});
        assert!(!root.join("ran").exists());
    }

    #[test]
    fn flir_catalog_repairs_pyspin_on_start() {
        let t = crate::model::builtin_catalog()
            .tools
            .into_iter()
            .find(|t| t.id == "flir")
            .unwrap();
        let step = t
            .post_install
            .iter()
            .find(|s| s.find.as_deref() == Some("pyspin"))
            .unwrap();
        assert_eq!(
            step.repair_check.as_deref().unwrap().join(" "),
            "python -c import PySpin"
        );
    }
}

#[cfg(test)]
mod progress_tests {
    use super::*;

    #[test]
    fn progress_lines_carry_stage_and_fraction() {
        assert_eq!(
            progress_line(STAGE_DOWNLOAD, Some(0.4251)),
            "\u{1}download\u{1}0.425"
        );
        assert_eq!(progress_line(STAGE_ENV, None), "\u{1}env\u{1}-");
        assert_eq!(
            progress_line(STAGE_UNPACK, Some(2.0)),
            "\u{1}unpack\u{1}1.000"
        );
    }

    #[test]
    fn throttle_sends_once_per_whole_percent() {
        let got = std::sync::Mutex::new(Vec::<String>::new());
        let log = |l: &str| got.lock().unwrap().push(l.to_string());
        let t = Throttle::new();
        for i in 0..=1000 {
            t.send(&log, STAGE_DOWNLOAD, Some(i as f64 / 1000.0));
        }
        assert_eq!(got.lock().unwrap().len(), 101);
    }

    #[test]
    fn unzip_reports_every_entry() {
        let d =
            std::env::temp_dir().join(format!("rfam-suite-unzip-progress-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let z = d.join("a.zip");
        {
            use std::io::Write;
            let mut w = zip::ZipWriter::new(std::fs::File::create(&z).unwrap());
            for n in ["r/a.txt", "r/b.txt", "r/c.txt"] {
                w.start_file(n, zip::write::SimpleFileOptions::default())
                    .unwrap();
                w.write_all(b"x").unwrap();
            }
            w.finish().unwrap();
        }
        let seen = std::sync::Mutex::new(Vec::new());
        extract_zip_with(&z, &d.join("out"), true, &|i, n| {
            seen.lock().unwrap().push((i, n))
        })
        .unwrap();
        assert_eq!(*seen.lock().unwrap(), vec![(0, 3), (1, 3), (2, 3)]);
        assert!(d.join("out/c.txt").is_file());
    }
}
