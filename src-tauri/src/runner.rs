//! Starting, watching and stopping tools.
//!
//! Tools run as their own process group, so they outlive the suite window: closing the suite
//! never drops a print or a recording. The suite records each tool's PID and adopts it again
//! on its next start.

use crate::busy;
use crate::install;
#[cfg(windows)]
use crate::install::hide_console;
use crate::model::{Kind, Tool};
use crate::paths;
use crate::settings::Settings;
use anyhow::{anyhow, bail, Context, Result};
use parking_lot::Mutex;
use serde::Serialize;
use std::collections::HashMap;
use std::io::Write;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const MAX_AUTO_RESTARTS: u32 = 3;
const LOG_MAX_BYTES: u64 = 10 * 1024 * 1024;

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RunState {
    NotInstalled,
    Stopped,
    Starting,
    Running,
    /// Something else answers on the tool's port (e.g. its old background service).
    External,
    Crashed,
}

struct Proc {
    child: Option<Child>,
    pid: u32,
    started: Instant,
    restarts: u32,
    stopping: bool,
}

#[derive(Default)]
pub struct Supervisor {
    procs: Mutex<HashMap<String, Proc>>,
    crashed: Mutex<HashMap<String, String>>,
    /// What each tool was last seen busy with (the rig status loop fills this in).
    was_busy: Mutex<HashMap<String, Vec<String>>>,
    /// Tools stopped on purpose since the health monitor last asked.
    stopped: Mutex<Vec<String>>,
}

/// Environment every tool process gets before its own.
pub const PYTHON_ENV: [(&str, &str); 3] = [
    ("PYTHONUNBUFFERED", "1"),
    ("PYTHONUTF8", "1"),
    ("PYTHONIOENCODING", "utf-8"),
];

pub fn append_log(id: &str, line: &str) {
    let path = paths::log_file(id);
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if std::fs::metadata(&path)
        .map(|m| m.len() > LOG_MAX_BYTES)
        .unwrap_or(false)
    {
        let _ = std::fs::rename(&path, path.with_extension("log.1"));
    }
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    {
        let _ = writeln!(
            f,
            "[suite {}] {line}",
            chrono::Local::now().format("%Y-%m-%d %H:%M:%S")
        );
    }
}

pub fn log_tail(id: &str, max_lines: usize) -> String {
    let text = std::fs::read(paths::log_file(id)).unwrap_or_default();
    let text = String::from_utf8_lossy(&text);
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(max_lines)..].join("\n")
}

fn pid_alive(pid: u32) -> bool {
    #[cfg(unix)]
    unsafe {
        libc::kill(pid as i32, 0) == 0
    }
    #[cfg(windows)]
    {
        let out =
            hide_console(Command::new("tasklist").args(["/FI", &format!("PID eq {pid}"), "/NH"]))
                .output();
        out.map(|o| String::from_utf8_lossy(&o.stdout).contains(&pid.to_string()))
            .unwrap_or(false)
    }
}

/// Stop the whole process tree: politely, then firmly after `grace`.
fn kill_tree(pid: u32, grace: Duration) {
    #[cfg(unix)]
    unsafe {
        let pg = -(pid as i32);
        libc::kill(pg, libc::SIGTERM);
        let t = Instant::now();
        while t.elapsed() < grace && pid_alive(pid) {
            std::thread::sleep(Duration::from_millis(200));
        }
        if pid_alive(pid) {
            libc::kill(pg, libc::SIGKILL);
        }
    }
    #[cfg(windows)]
    {
        let _ =
            hide_console(Command::new("taskkill").args(["/PID", &pid.to_string(), "/T"])).output();
        let t = Instant::now();
        while t.elapsed() < grace && pid_alive(pid) {
            std::thread::sleep(Duration::from_millis(200));
        }
        if pid_alive(pid) {
            let _ =
                hide_console(Command::new("taskkill").args(["/PID", &pid.to_string(), "/T", "/F"]))
                    .output();
        }
    }
}

impl Supervisor {
    /// Re-attach to tools a previous suite session left running.
    pub fn adopt(&self, tools: &[Tool]) {
        for t in tools.iter().filter(|t| t.kind == Kind::Operator) {
            let Ok(s) = std::fs::read_to_string(paths::pid_file(&t.id)) else {
                continue;
            };
            let Ok(pid) = s.trim().parse::<u32>() else {
                continue;
            };
            if pid_alive(pid) && busy::healthy(t) {
                self.procs.lock().insert(
                    t.id.clone(),
                    Proc {
                        child: None,
                        pid,
                        started: Instant::now(),
                        restarts: 0,
                        stopping: false,
                    },
                );
            } else {
                let _ = std::fs::remove_file(paths::pid_file(&t.id));
            }
        }
    }

    pub fn managed(&self, id: &str) -> bool {
        self.procs.lock().contains_key(id)
    }

    pub fn state(&self, tool: &Tool, settings: &Settings) -> RunState {
        if tool.kind != Kind::Operator {
            return RunState::Stopped;
        }
        if install::active_root(&tool.id, settings).is_none() {
            return RunState::NotInstalled;
        }
        let managed = self.procs.lock().get(&tool.id).map(|p| p.started);
        match managed {
            Some(started) => {
                if busy::healthy(tool) {
                    RunState::Running
                } else if started.elapsed()
                    < Duration::from_secs(
                        tool.run.as_ref().map(|r| r.ready_timeout_s).unwrap_or(60),
                    )
                {
                    RunState::Starting
                } else {
                    RunState::Crashed
                }
            }
            None => {
                if self.crashed.lock().contains_key(&tool.id) {
                    RunState::Crashed
                } else if tool
                    .run
                    .as_ref()
                    .map(|r| busy::port_in_use(r.port))
                    .unwrap_or(false)
                {
                    RunState::External
                } else {
                    RunState::Stopped
                }
            }
        }
    }

    pub fn crash_reason(&self, id: &str) -> Option<String> {
        self.crashed.lock().get(id).cloned()
    }

    pub fn start(&self, tool: &Tool, settings: &Settings) -> Result<()> {
        let run = tool
            .run
            .as_ref()
            .ok_or_else(|| anyhow!("{} has nothing to start", tool.name))?;
        if self.managed(&tool.id) {
            return Ok(());
        }
        if busy::port_in_use(run.port) {
            bail!(
                "Port {} is already in use. {} may still be running as a background service from its old installer; stop that service, or open it from here as it is.",
                run.port,
                tool.name
            );
        }
        let root = install::active_root(&tool.id, settings)
            .ok_or_else(|| anyhow!("{} is not installed on this computer", tool.name))?;
        let is_dev = settings
            .tool(&tool.id)
            .dev_path
            .map(|d| !d.trim().is_empty())
            .unwrap_or(false);
        if !is_dev {
            // A development checkout keeps its own results folders; only installed versions
            // are re-pointed at the data folder.
            install::ensure_data_links(tool, &root, settings)?;
            // A version installed by an older suite (or before its file was found) gets the
            // missing piece now, e.g. PySpin after a FLIR update.
            let id = tool.id.clone();
            install::repair_before_start(tool, &root, settings, &move |m| append_log(&id, m));
        }
        let data = settings.data_dir(&tool.id);
        std::fs::create_dir_all(&data)?;

        let mut argv: Vec<String> = run
            .argv
            .iter()
            .map(|a| install::expand(a, tool, &root, settings, None))
            .collect();
        let ts = settings.tool(&tool.id);
        let mut envs: Vec<(String, String)> = run
            .env
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        for s in &tool.settings {
            let val = ts
                .values
                .get(&s.key)
                .cloned()
                .or_else(|| s.default.clone())
                .unwrap_or_default();
            if val.trim().is_empty() {
                continue;
            }
            if let Some(flag) = &s.arg {
                argv.push(flag.clone());
                argv.push(val.clone());
            }
            if let Some(env) = &s.env {
                envs.push((env.clone(), val.clone()));
            }
        }
        if let Some(pe) = &run.port_env {
            envs.push((pe.clone(), run.port.to_string()));
        }
        // The tracked build, so the tool can link what it makes (see buildlink.rs).
        envs.extend(crate::buildlink::env_for(settings));
        let program = install::resolve_program(tool, &root, &argv[0]);
        let cwd = if run.cwd.as_deref() == Some("install") {
            root.clone()
        } else {
            data.clone()
        };

        append_log(
            &tool.id,
            &format!("starting {} from {}", tool.name, root.display()),
        );
        let log = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(paths::log_file(&tool.id))?;
        let mut cmd = Command::new(&program);
        cmd.args(&argv[1..])
            .current_dir(&cwd)
            // Python on Windows writes to a redirected log in the ANSI code page (cp1252), so a
            // tool printing a symbol like "\u{23fb}" crashes at start. UTF-8 everywhere; a tool's
            // own env (catalog run.env, settings) can still override.
            .envs(PYTHON_ENV)
            .envs(envs)
            .stdin(Stdio::null())
            .stdout(log.try_clone()?)
            .stderr(log);
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW);
        }
        let child = cmd
            .spawn()
            .with_context(|| format!("could not start {}", program.display()))?;
        let pid = child.id();
        paths::write_atomic(&paths::pid_file(&tool.id), pid.to_string().as_bytes())?;
        self.crashed.lock().remove(&tool.id);
        let restarts = 0;
        self.procs.lock().insert(
            tool.id.clone(),
            Proc {
                child: Some(child),
                pid,
                started: Instant::now(),
                restarts,
                stopping: false,
            },
        );
        Ok(())
    }

    /// Wait until the tool answers its health path, or fail with the end of its log.
    pub fn wait_ready(&self, tool: &Tool) -> Result<()> {
        let timeout =
            Duration::from_secs(tool.run.as_ref().map(|r| r.ready_timeout_s).unwrap_or(60));
        let t = Instant::now();
        while t.elapsed() < timeout {
            if busy::healthy(tool) {
                return Ok(());
            }
            if !self.managed(&tool.id) {
                break;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
        bail!(
            "{} did not come up. Last log lines:\n{}",
            tool.name,
            log_tail(&tool.id, 20)
        )
    }

    /// Stop a tool. Refuses while it reports work in progress unless `force`.
    pub fn stop(&self, tool: &Tool, force: bool) -> Result<()> {
        if !force {
            let reasons = busy::busy_reasons(tool);
            if !reasons.is_empty() {
                bail!(
                    "Not stopping {}: {}. Finish or stop it first.",
                    tool.name,
                    reasons.join("; ")
                );
            }
        }
        let pid = {
            let mut procs = self.procs.lock();
            match procs.get_mut(&tool.id) {
                Some(p) => {
                    p.stopping = true;
                    p.pid
                }
                None => bail!("{} was not started by the suite", tool.name),
            }
        };
        append_log(&tool.id, "stopping");
        kill_tree(pid, Duration::from_secs(10));
        if let Some(mut p) = self.procs.lock().remove(&tool.id) {
            if let Some(c) = p.child.as_mut() {
                let _ = c.wait();
            }
        }
        let _ = std::fs::remove_file(paths::pid_file(&tool.id));
        self.note_stopped(&tool.id);
        Ok(())
    }

    pub fn note_busy(&self, id: &str, reasons: &[String]) {
        self.was_busy.lock().insert(id.into(), reasons.to_vec());
    }

    pub fn any_busy(&self) -> bool {
        self.was_busy.lock().values().any(|b| !b.is_empty())
    }

    pub fn note_stopped(&self, id: &str) {
        self.was_busy.lock().remove(id);
        self.stopped.lock().push(id.into());
    }

    pub fn take_stopped(&self) -> Vec<String> {
        std::mem::take(&mut *self.stopped.lock())
    }

    /// Called every few seconds: notice tools that exited on their own, and restart them a few
    /// times. Returns the ids whose state changed.
    pub fn tick(&self, tools: &HashMap<String, Tool>, settings: &Settings) -> Vec<String> {
        let mut exited = Vec::new();
        {
            let mut procs = self.procs.lock();
            for (id, p) in procs.iter_mut() {
                let gone = match p.child.as_mut() {
                    Some(c) => matches!(c.try_wait(), Ok(Some(_))),
                    None => !pid_alive(p.pid),
                };
                if gone && !p.stopping {
                    exited.push((id.clone(), p.restarts, p.started.elapsed()));
                }
            }
            for (id, _, _) in &exited {
                procs.remove(id);
            }
        }
        let mut changed = Vec::new();
        for (id, restarts, uptime) in exited {
            changed.push(id.clone());
            let _ = std::fs::remove_file(paths::pid_file(&id));
            let Some(tool) = tools.get(&id) else { continue };
            // Mid-print or mid-recording, a fresh copy would come up without that work and could
            // reconnect to the machine: leave it stopped for a person to look at.
            let busy = self.was_busy.lock().remove(&id).unwrap_or_default();
            if !busy.is_empty() {
                append_log(
                    &id,
                    &format!(
                        "exited unexpectedly while busy ({}); left stopped",
                        busy.join(", ")
                    ),
                );
                self.crashed.lock().insert(id.clone(), log_tail(&id, 20));
                continue;
            }
            // A tool that keeps dying within a minute is left stopped, with its log shown.
            let restarts = if uptime > Duration::from_secs(300) {
                0
            } else {
                restarts
            };
            if restarts < MAX_AUTO_RESTARTS {
                append_log(
                    &id,
                    &format!(
                        "exited unexpectedly; restarting ({}/{})",
                        restarts + 1,
                        MAX_AUTO_RESTARTS
                    ),
                );
                std::thread::sleep(Duration::from_secs(2 * (restarts as u64 + 1)));
                if self.start(tool, settings).is_ok() {
                    if let Some(p) = self.procs.lock().get_mut(&id) {
                        p.restarts = restarts + 1;
                    }
                    continue;
                }
            }
            append_log(&id, "exited unexpectedly; left stopped");
            self.crashed.lock().insert(id.clone(), log_tail(&id, 20));
        }
        changed
    }

    /// On quitting the suite: stop idle tools, leave busy ones running (they are adopted again
    /// next time). Returns the names left running.
    pub fn shutdown(&self, tools: &HashMap<String, Tool>) -> Vec<String> {
        let ids: Vec<String> = self.procs.lock().keys().cloned().collect();
        let mut left = Vec::new();
        for id in ids {
            let Some(tool) = tools.get(&id) else { continue };
            if busy::busy_reasons(tool).is_empty() {
                let _ = self.stop(tool, true);
            } else {
                append_log(&id, "suite closed while busy; left running");
                left.push(tool.name.clone());
            }
        }
        left
    }

    pub fn clear_crash(&self, id: &str) {
        self.crashed.lock().remove(id);
    }
}

#[cfg(all(test, unix))]
mod crash_tests {
    use super::*;

    /// No printer is installed here, so a restart attempt would fail in `start` and be logged as
    /// "restarting"; a busy tool must not even get that far.
    #[test]
    fn a_tool_that_dies_while_busy_is_left_stopped() {
        let tool = crate::model::builtin_catalog()
            .tools
            .into_iter()
            .find(|t| t.id == "vpi")
            .unwrap();
        let sup = Supervisor::default();
        let mut child = Command::new("true").spawn().unwrap();
        let _ = child.wait();
        sup.procs.lock().insert(
            tool.id.clone(),
            Proc {
                pid: child.id(),
                child: Some(child),
                started: Instant::now(),
                restarts: 0,
                stopping: false,
            },
        );
        sup.note_busy(&tool.id, &["a print is paused".into()]);
        let t = Instant::now();
        let tools = HashMap::from([(tool.id.clone(), tool.clone())]);
        assert_eq!(sup.tick(&tools, &Settings::default()), ["vpi"]);
        assert!(t.elapsed() < Duration::from_secs(1), "it tried to restart");
        assert!(sup.crashed.lock()["vpi"].contains("while busy (a print is paused); left stopped"));
        assert!(!sup.managed("vpi"));
    }
}

#[cfg(test)]
mod python_env_tests {
    #[test]
    fn tools_get_utf8_output_so_windows_consoles_dont_crash_them() {
        let env: std::collections::HashMap<_, _> = super::PYTHON_ENV.into_iter().collect();
        assert_eq!(env["PYTHONUTF8"], "1");
        assert_eq!(env["PYTHONIOENCODING"], "utf-8");
        assert_eq!(env["PYTHONUNBUFFERED"], "1");
    }
}
