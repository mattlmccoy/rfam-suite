//! Suite and per-tool settings, kept in settings.json.

use crate::paths;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ToolSettings {
    /// Values for the tool's declared settings (by key).
    #[serde(default)]
    pub values: BTreeMap<String, String>,
    /// Persistent results folder. Empty = <base>/data/<id>.
    #[serde(default)]
    pub data_dir: Option<String>,
    /// Run from this local checkout instead of an installed version (development).
    #[serde(default)]
    pub dev_path: Option<String>,
    /// Hide this tool's card on this computer.
    #[serde(default)]
    pub hidden: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Settings {
    /// Optional GitHub token (read-only, fine-grained) for private repos such as heatr.
    #[serde(default)]
    pub github_token: Option<String>,
    /// The lab key file the token came from, if any (re-read on start so a new token reaches everyone).
    #[serde(default)]
    pub lab_key_path: Option<String>,
    /// The private release folder in Dropbox (holds rfam-slicer/ and friends).
    #[serde(default)]
    pub dropbox_release_dir: Option<String>,
    /// Where tools open: "chrome" (default: a Chrome/Edge app window), "suite" or "browser".
    #[serde(default)]
    pub window_mode: Option<String>,
    /// A Chrome-family browser to use instead of the one found automatically.
    #[serde(default)]
    pub browser_path: Option<String>,
    /// Stop a tool when its window has been closed for a little while (never while busy).
    /// Missing = yes.
    #[serde(default)]
    pub stop_on_close: Option<bool>,
    #[serde(default)]
    pub tools: BTreeMap<String, ToolSettings>,
    /// Phone companion: serve the phone web app on the lab network. Missing = off.
    #[serde(default)]
    pub companion_enabled: Option<bool>,
    #[serde(default)]
    pub companion_port: Option<u16>,
    /// Accept phones from any network, not only lab-network addresses. Missing = no.
    #[serde(default)]
    pub companion_any_network: Option<bool>,
    /// Seconds a phone that turned RF on may go silent before RF is turned off.
    #[serde(default)]
    pub companion_deadman_s: Option<u64>,
    /// The tracked build: tools started while it is set get its ID and report their outputs to it.
    #[serde(default)]
    pub current_build: Option<String>,
    /// Optional ntfy topic URL for short alerts (print done, RF tripped).
    #[serde(default)]
    pub companion_ntfy: Option<String>,
}

impl Settings {
    pub fn load() -> Settings {
        std::fs::read(paths::settings_file())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> anyhow::Result<()> {
        let bytes = serde_json::to_vec_pretty(self)?;
        paths::write_atomic(&paths::settings_file(), &bytes)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            // The file can hold a GitHub token: readable by this user only.
            let _ = std::fs::set_permissions(
                paths::settings_file(),
                std::fs::Permissions::from_mode(0o600),
            );
        }
        Ok(())
    }

    pub fn tool(&self, id: &str) -> ToolSettings {
        self.tools.get(id).cloned().unwrap_or_default()
    }

    pub fn data_dir(&self, id: &str) -> PathBuf {
        match self.tool(id).data_dir {
            Some(d) if !d.trim().is_empty() => PathBuf::from(d),
            _ => paths::default_data_dir(id),
        }
    }

    pub fn dropbox_dir(&self) -> Option<PathBuf> {
        self.dropbox_release_dir
            .as_ref()
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
    }
}
