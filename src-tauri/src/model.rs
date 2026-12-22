//! Tool manifests (`rfam-tool.json`) and the built-in catalog.
//!
//! The catalog says *where* each tool comes from. The manifest shipped inside an installed
//! version says *how to run that version*; when present it overrides the catalog entry, so a
//! tool's start command travels with the release that needs it.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// A local program the suite installs, starts and updates (a Python operator or app).
    Operator,
    /// A hosted web page the suite only links to (nothing to install or update).
    Link,
    /// Another page of an installed operator (`page_of`), at path `url` on its server: its own
    /// tile, the same install, version and process.
    Page,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Source {
    /// `owner/repo` on GitHub. Releases are read from its Releases page.
    #[serde(default)]
    pub github: Option<String>,
    /// Release asset to download; `{version}` is replaced. Without it the source zip is used.
    #[serde(default)]
    pub asset: Option<String>,
    /// Folder name under the private Dropbox release folder (Settings).
    #[serde(default)]
    pub dropbox: Option<String>,
    /// Changelog file in the GitHub repo (default CHANGELOG.md), shown in the tool's panel.
    #[serde(default)]
    pub changelog: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EnvSetup {
    /// Python version for `uv` to provide (e.g. "3.12").
    #[serde(default)]
    pub python: Option<String>,
    /// Folder (relative to the install) holding pyproject.toml: `uv sync` there.
    #[serde(default)]
    pub uv_project: Option<String>,
    /// Requirements file (relative to the install): `uv venv` + `uv pip install -r` it.
    #[serde(default)]
    pub requirements: Option<String>,
    /// More environments a tool runs helpers in (the slicer's bundled HEATR and stager).
    /// Each is created only when its requirements file is in the release.
    #[serde(default)]
    pub extra_envs: Vec<ExtraEnv>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ExtraEnv {
    /// Folder for the environment, relative to the install (e.g. "vendor/envs/heatr").
    pub dir: String,
    /// Python version for `uv` to provide.
    pub python: String,
    /// Requirements file, relative to the install.
    pub requirements: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Run {
    /// Program and arguments. `python` means the tool's own environment's Python; a name found
    /// in the environment's scripts folder (e.g. `vpi-serve`) runs from there. Placeholders:
    /// `{port}`, `{data}`, `{install}`, `{setting:KEY}`.
    pub argv: Vec<String>,
    /// "install" (the version folder) or "data" (the tool's persistent data folder, default).
    #[serde(default)]
    pub cwd: Option<String>,
    pub port: u16,
    /// Environment variable that also carries the port, for tools that read it from there.
    #[serde(default)]
    pub port_env: Option<String>,
    /// Path answered with HTTP 200 once the tool is ready.
    #[serde(default = "default_health")]
    pub health: String,
    /// Path of the tool's own UI, opened in a suite window.
    #[serde(default = "default_ui")]
    pub ui: String,
    #[serde(default = "default_ready_timeout")]
    pub ready_timeout_s: u64,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
}

fn default_health() -> String {
    "/".into()
}
fn default_ui() -> String {
    "/".into()
}
fn default_ready_timeout() -> u64 {
    60
}

/// "Is it safe to stop this tool now?" A GET on `url`; the tool is busy when any value found
/// at `path` is in `any_of`, or is truthy when `truthy` is set. `path` is dotted; `[]` walks
/// every element of an array (`jobs[].status`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BusyCheck {
    pub url: String,
    pub path: String,
    #[serde(default)]
    pub any_of: Vec<serde_json::Value>,
    #[serde(default)]
    pub truthy: bool,
    pub label: String,
}

/// What the health monitor reads from a running tool, all with GET requests (health.rs).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Watch {
    /// Alert when the tool's memory keeps climbing. Off for solvers, which grow while they work.
    #[serde(default)]
    pub memory: bool,
    #[serde(default)]
    pub states: Vec<WatchState>,
    #[serde(default)]
    pub problems: Vec<WatchProblem>,
}

/// A value worth showing and following, such as the print's state.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WatchState {
    pub url: String,
    pub path: String,
    pub name: String,
    /// Changing to one of `enters`, or away from one of `leaves`, is worth an alert. Any other
    /// change is only a line in the history.
    #[serde(default)]
    pub enters: Vec<String>,
    #[serde(default)]
    pub leaves: Vec<String>,
}

/// Wrong when the check matches (as in `BusyCheck`), or when the number at `path` is above `over`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WatchProblem {
    #[serde(flatten)]
    pub check: BusyCheck,
    #[serde(default)]
    pub over: Option<f64>,
    /// Not wrong when the value ends with this (the IDS says "RUN-NO_ERROR" when all is well).
    #[serde(default)]
    pub unless_ends: Option<String>,
    /// Not wrong while this other check of the same page matches.
    #[serde(default)]
    pub unless: Option<Unless>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Unless {
    pub path: String,
    pub any_of: Vec<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Setting {
    pub key: String,
    pub label: String,
    #[serde(default)]
    pub help: Option<String>,
    /// Passed as an environment variable of this name.
    #[serde(default)]
    pub env: Option<String>,
    /// Passed as this command-line flag followed by the value.
    #[serde(default)]
    pub arg: Option<String>,
    #[serde(default)]
    pub default: Option<String>,
    /// "text" | "folder" | "file"
    #[serde(default = "default_setting_kind")]
    pub kind: String,
}

fn default_setting_kind() -> String {
    "text".into()
}

/// A command run in the new version's environment right after install (and before it is
/// made current). Optional steps whose setting is empty are skipped.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PostInstall {
    pub label: String,
    pub argv: Vec<String>,
    #[serde(default)]
    pub optional: bool,
    /// Skip unless this setting has a value.
    #[serde(default)]
    pub when_setting: Option<String>,
    /// "pyspin": when `when_setting` is empty, look for the file on this computer instead
    /// (see pyspin.rs) and use what is found as the setting's value.
    #[serde(default)]
    pub find: Option<String>,
    /// Run in the installed version's environment before each start; when it fails (non-zero
    /// exit), the step runs again first. Repairs a copy installed by an older suite, or one whose
    /// step found nothing at install time (e.g. `python -c "import PySpin"`).
    #[serde(default)]
    pub repair_check: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Prereq {
    pub label: String,
    /// Run in the tool's environment; exit code 0 means satisfied.
    pub check: Vec<String>,
    #[serde(default)]
    pub help_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Tool {
    pub id: String,
    pub name: String,
    pub step: String,
    pub kind: Kind,
    pub summary: String,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    /// Kind::Page: the operator whose server serves this page.
    #[serde(default)]
    pub page_of: Option<String>,
    #[serde(default)]
    pub platforms: Vec<String>,
    #[serde(default)]
    pub source: Source,
    #[serde(default)]
    pub setup: EnvSetup,
    #[serde(default)]
    pub run: Option<Run>,
    /// Never offered as an automatic update; installing a release whose notes say
    /// "physics" needs a second confirmation.
    #[serde(default)]
    pub pinned: bool,
    /// Folders inside the install that hold results; each becomes a link to the persistent
    /// data folder, so results survive updates and rollbacks.
    #[serde(default)]
    pub data_links: Vec<String>,
    #[serde(default)]
    pub busy: Vec<BusyCheck>,
    #[serde(default)]
    pub watch: Option<Watch>,
    #[serde(default)]
    pub settings: Vec<Setting>,
    #[serde(default)]
    pub post_install: Vec<PostInstall>,
    #[serde(default)]
    pub prereqs: Vec<Prereq>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StepDef {
    pub id: String,
    pub name: String,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Catalog {
    pub steps: Vec<StepDef>,
    pub tools: Vec<Tool>,
}

pub fn builtin_catalog() -> Catalog {
    serde_json::from_str(include_str!("../../catalog/catalog.json"))
        .expect("catalog/catalog.json is valid (checked by tests)")
}

impl Tool {
    /// Merge the manifest shipped inside an installed version over the catalog entry. Identity
    /// (id, step, kind, source) always comes from the catalog.
    pub fn with_installed_manifest(&self, m: &Tool) -> Tool {
        let mut t = m.clone();
        t.id = self.id.clone();
        t.step = self.step.clone();
        t.kind = self.kind.clone();
        t.source = self.source.clone();
        t.pinned = self.pinned || m.pinned;
        // A release's manifest may predate suite-side behaviour (FLIR 0.4.74 lacks both), so a
        // step with the catalog's label keeps the catalog's wheel search and start-up repair.
        for step in &mut t.post_install {
            if let Some(c) = self.post_install.iter().find(|c| c.label == step.label) {
                if step.find.is_none() {
                    step.find = c.find.clone();
                }
                if step.repair_check.is_none() {
                    step.repair_check = c.repair_check.clone();
                }
            }
        }
        t
    }

    pub fn supported_here(&self) -> bool {
        self.platforms.is_empty() || self.platforms.iter().any(|p| p == current_platform())
    }
}

pub fn current_platform() -> &'static str {
    if cfg!(target_os = "macos") {
        "mac"
    } else if cfg!(windows) {
        "win"
    } else {
        "linux"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_parses_and_ids_are_unique() {
        let c = builtin_catalog();
        let mut ids: Vec<_> = c.tools.iter().map(|t| t.id.clone()).collect();
        ids.sort();
        let n = ids.len();
        ids.dedup();
        assert_eq!(n, ids.len());
        for t in &c.tools {
            assert!(
                c.steps.iter().any(|s| s.id == t.step),
                "{} has unknown step",
                t.id
            );
            match t.kind {
                Kind::Operator => assert!(t.run.is_some(), "{} needs run", t.id),
                Kind::Link => assert!(t.url.is_some(), "{} needs url", t.id),
                Kind::Page => {
                    let parent = c.tools.iter().find(|p| Some(&p.id) == t.page_of.as_ref());
                    assert!(
                        parent.map(|p| p.kind == Kind::Operator).unwrap_or(false),
                        "{} needs page_of an operator",
                        t.id
                    );
                    assert!(
                        t.url
                            .as_deref()
                            .map(|u| u.starts_with('/'))
                            .unwrap_or(false),
                        "{} needs a /path url",
                        t.id
                    );
                }
            }
        }
    }

    #[test]
    fn a_release_manifest_keeps_the_catalog_pyspin_search_and_repair() {
        // Captured from FLIR 0.4.74's release: its "Install PySpin" step has no `find` or
        // `repair_check`, so the suite never looked for the wheel nor repaired it on start.
        let m: Tool =
            serde_json::from_str(include_str!("../testdata/flir-0.4.74-rfam-tool.json")).unwrap();
        let cat = builtin_catalog()
            .tools
            .into_iter()
            .find(|t| t.id == "flir")
            .unwrap();
        let t = cat.with_installed_manifest(&m);
        let step = t
            .post_install
            .iter()
            .find(|s| s.label == "Install PySpin")
            .unwrap();
        assert_eq!(step.find.as_deref(), Some("pyspin"));
        assert!(step.repair_check.is_some());
    }

    #[test]
    fn heatr_is_pinned() {
        let c = builtin_catalog();
        assert!(c.tools.iter().find(|t| t.id == "heatr").unwrap().pinned);
    }
}
