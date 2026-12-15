//! Tools running outside the suite: an older installer's background service (a macOS
//! LaunchAgent, which macOS restarts if it is only killed) or a copy started by hand.
//! The suite can stop them so it can run the tool itself.

use anyhow::{bail, Result};
use std::process::Command;
use std::time::{Duration, Instant};

#[cfg(windows)]
use crate::install::hide_console;

/// Processes listening on 127.0.0.1/any on `port`.
pub fn listeners(port: u16) -> Vec<u32> {
    #[cfg(unix)]
    {
        let out = Command::new("lsof")
            .args(["-nP", "-t", &format!("-iTCP:{port}"), "-sTCP:LISTEN"])
            .output();
        let mut v: Vec<u32> = out
            .map(|o| {
                String::from_utf8_lossy(&o.stdout)
                    .lines()
                    .filter_map(|l| l.trim().parse().ok())
                    .collect()
            })
            .unwrap_or_default();
        v.sort();
        v.dedup();
        v
    }
    #[cfg(windows)]
    {
        let out = hide_console(Command::new("netstat").args(["-ano", "-p", "TCP"])).output();
        let mut v: Vec<u32> = out
            .map(|o| parse_netstat(&String::from_utf8_lossy(&o.stdout), port))
            .unwrap_or_default();
        v.sort();
        v.dedup();
        v
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
fn parse_netstat(text: &str, port: u16) -> Vec<u32> {
    text.lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            (f.len() >= 5
                && f[3] == "LISTENING"
                && f[1].rsplit(':').next() == Some(&port.to_string()))
            .then(|| f[4].parse().ok())
            .flatten()
        })
        .collect()
}

/// The LaunchAgent label that owns `pid`, if any (macOS).
/// The LaunchAgent that owns `pid`: the process itself, or the ancestor launchd started (a
/// service usually runs a wrapper such as a shell script or `uv run`, and the server listening
/// on the port is its child; killing only the child makes launchd restart the wrapper).
/// Answers the agent label and the pid launchd knows.
pub fn launch_agent(pid: u32) -> Option<(String, u32)> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let out = Command::new("launchctl").arg("list").output().ok()?;
    let list = String::from_utf8_lossy(&out.stdout).to_string();
    let mut p = pid;
    for _ in 0..16 {
        if let Some(label) = parse_launchctl_list(&list, p) {
            return Some((label, p));
        }
        match parent(p) {
            Some(pp) if pp > 1 => p = pp,
            _ => break,
        }
    }
    None
}

/// The parent of `pid`, from `ps`.
fn parent(pid: u32) -> Option<u32> {
    #[cfg(unix)]
    {
        let out = Command::new("ps")
            .args(["-o", "ppid=", "-p", &pid.to_string()])
            .output()
            .ok()?;
        String::from_utf8_lossy(&out.stdout).trim().parse().ok()
    }
    #[cfg(not(unix))]
    {
        let _ = pid;
        None
    }
}

fn parse_launchctl_list(text: &str, pid: u32) -> Option<String> {
    text.lines().find_map(|l| {
        let f: Vec<&str> = l.split('\t').collect();
        (f.len() == 3 && f[0].trim() == pid.to_string()).then(|| f[2].trim().to_string())
    })
}

fn alive(pid: u32) -> bool {
    #[cfg(unix)]
    unsafe {
        libc::kill(pid as i32, 0) == 0
    }
    #[cfg(windows)]
    {
        hide_console(Command::new("tasklist").args(["/FI", &format!("PID eq {pid}"), "/NH"]))
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).contains(&pid.to_string()))
            .unwrap_or(false)
    }
}

fn kill(pid: u32, grace: Duration) {
    #[cfg(unix)]
    unsafe {
        libc::kill(pid as i32, libc::SIGTERM);
    }
    #[cfg(windows)]
    {
        let _ =
            hide_console(Command::new("taskkill").args(["/PID", &pid.to_string(), "/T"])).output();
    }
    let t = Instant::now();
    while t.elapsed() < grace && alive(pid) {
        std::thread::sleep(Duration::from_millis(200));
    }
    if alive(pid) {
        #[cfg(unix)]
        unsafe {
            libc::kill(pid as i32, libc::SIGKILL);
        }
        #[cfg(windows)]
        {
            let _ =
                hide_console(Command::new("taskkill").args(["/PID", &pid.to_string(), "/T", "/F"]))
                    .output();
        }
    }
}

/// Stop whatever serves `port`. A LaunchAgent is unloaded and turned off at login (so macOS
/// doesn't restart it and the suite runs the tool from now on); anything else is ended.
/// Returns a sentence saying what was done.
pub fn stop_external(port: u16) -> Result<String> {
    let pids = listeners(port);
    if pids.is_empty() {
        bail!("nothing is listening on port {port} any more");
    }
    let mut done = Vec::new();
    for pid in pids {
        if let Some((label, agent_pid)) = launch_agent(pid) {
            #[cfg(unix)]
            let uid = unsafe { libc::getuid() };
            #[cfg(not(unix))]
            let uid = 0;
            let target = format!("gui/{uid}/{label}");
            let _ = Command::new("launchctl")
                .args(["disable", &target])
                .output();
            let out = Command::new("launchctl")
                .args(["bootout", &target])
                .output()?;
            // bootout ends the whole service; make sure the server itself is gone too.
            let t = Instant::now();
            while t.elapsed() < Duration::from_secs(8) && (alive(agent_pid) || alive(pid)) {
                std::thread::sleep(Duration::from_millis(200));
            }
            if alive(pid) {
                kill(pid, Duration::from_secs(5));
            }
            if !out.status.success() && alive(pid) {
                bail!(
                    "could not stop the background service {label}: {}",
                    String::from_utf8_lossy(&out.stderr).trim()
                );
            }
            done.push(format!(
                "turned off the background service {label} (it no longer starts at login; the suite runs this tool now)"
            ));
        } else {
            kill(pid, Duration::from_secs(8));
            done.push(format!("ended process {pid}"));
        }
    }
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(10) && !listeners(port).is_empty() {
        std::thread::sleep(Duration::from_millis(300));
    }
    if !listeners(port).is_empty() {
        bail!("port {port} is still in use after stopping; something restarted it");
    }
    Ok(done.join("; "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_launch_agent_for_a_pid() {
        let list = "PID\tStatus\tLabel\n-\t0\tcom.apple.x\n812\t0\tio.github.mattlmccoy.flir-research-interface\n";
        assert_eq!(
            parse_launchctl_list(list, 812).as_deref(),
            Some("io.github.mattlmccoy.flir-research-interface")
        );
        assert_eq!(parse_launchctl_list(list, 81), None);
    }

    #[cfg(unix)]
    #[test]
    fn finds_the_parent_process() {
        assert_eq!(
            parent(std::process::id()),
            Some(unsafe { libc::getppid() } as u32)
        );
    }

    #[test]
    fn parses_windows_netstat() {
        let t = "  TCP    0.0.0.0:8020   0.0.0.0:0   LISTENING   4412\n  TCP    127.0.0.1:8000  0.0.0.0:0  LISTENING  77\n  TCP  127.0.0.1:50000  127.0.0.1:8020  ESTABLISHED  9\n";
        assert_eq!(parse_netstat(t, 8020), vec![4412]);
        assert_eq!(parse_netstat(t, 8000), vec![77]);
    }
}

#[cfg(test)]
mod live {
    //! cargo test external_live -- --ignored (needs lsof and python3).
    use super::*;

    #[test]
    #[ignore]
    fn external_live_stops_a_server_started_by_hand() {
        let mut child = Command::new("python3")
            .args(["-m", "http.server", "8796", "--bind", "127.0.0.1"])
            .spawn()
            .unwrap();
        let t = Instant::now();
        while listeners(8796).is_empty() && t.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(200));
        }
        assert_eq!(listeners(8796), vec![child.id()]);
        let what = stop_external(8796).unwrap();
        assert!(what.starts_with("ended process"), "{what}");
        assert!(listeners(8796).is_empty());
        let _ = child.wait();
    }
}
