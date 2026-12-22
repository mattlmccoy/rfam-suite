//! Health monitor: every 30 s, look at each running tool and note what changed. Read-only: it
//! sends GET requests to the tools' own status pages and reads process figures. It never
//! starts, stops, restarts or commands anything.
//!
//! `Tracker` is the part with the rules (no I/O, tested below); `sample_*` gather the figures.
//! Files under <suite>/health: events.jsonl (what changed) and samples-<date>.csv (every check).

use crate::busy::{self, base_url};
use crate::model::{Tool, Watch, WatchState};
use crate::paths;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::io::Write;
use std::path::PathBuf;
use std::time::Duration;

pub const PERIOD: Duration = Duration::from_secs(30);
/// Checks in a row that must be bad before it counts: one slow answer is not a problem.
const MISSES: u32 = 3;
/// The IDS page grew about 60 MB an hour for 11 hours before Chrome killed it (2026-12-18).
const GROWTH_MB_H: f64 = 40.0;
const TREND_S: f64 = 3600.0;
const KEEP_POINTS: usize = 720;
pub const KEEP_EVENTS: usize = 200;
const KEEP_DAYS: i64 = 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Ok,
    Info,
    Alert,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Event {
    pub when: String,
    pub level: Level,
    pub name: String,
    pub text: String,
}

/// One look at one program.
#[derive(Debug, Clone, Default)]
pub struct Sample {
    pub id: String,
    pub name: String,
    pub up: bool,
    /// Still has a process even though it doesn't answer.
    pub alive: bool,
    pub latency_ms: Option<u64>,
    pub pid: Option<u32>,
    pub uptime_s: Option<u64>,
    pub mem_mb: Option<f64>,
    /// Memory growth is worth an alert (off for solvers, which grow while they work).
    pub mem_alert: bool,
    /// What to follow and its value now, e.g. the print is "paused".
    pub states: Vec<(WatchState, String)>,
    pub problems: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Row {
    pub id: String,
    pub name: String,
    /// "ok" | "warn" | "fail"
    pub status: &'static str,
    pub states: Vec<String>,
    pub problems: Vec<String>,
    pub latency_ms: Option<u64>,
    pub uptime_s: Option<u64>,
    pub mem_mb: Option<f64>,
    pub mem_rate: Option<f64>,
}

#[derive(Default)]
struct Seen {
    pid: Option<u32>,
    states: HashMap<String, String>,
    bad: HashMap<String, u32>,
    mem: VecDeque<(f64, f64)>,
}

#[derive(Default)]
pub struct Tracker {
    seen: HashMap<String, Seen>,
}

/// MB per hour between the first and last quarter of the last hour (averages, so a single spike
/// doesn't count). None until there is an hour of figures.
pub fn growth(points: &VecDeque<(f64, f64)>) -> Option<f64> {
    let end = points.back()?.0;
    let win: Vec<_> = points
        .iter()
        .filter(|p| end - p.0 <= TREND_S * 1.05)
        .collect();
    let span = end - win.first()?.0;
    if span < TREND_S * 0.95 || win.len() < 8 {
        return None;
    }
    let q = win.len() / 4;
    let avg = |w: &[&(f64, f64)], f: fn(&(f64, f64)) -> f64| {
        w.iter().map(|p| f(p)).sum::<f64>() / w.len() as f64
    };
    let (old, new) = (&win[..q], &win[win.len() - q..]);
    let hours = (avg(new, |p| p.0) - avg(old, |p| p.0)) / 3600.0;
    Some((avg(new, |p| p.1) - avg(old, |p| p.1)) / hours)
}

impl Tracker {
    /// The suite stopped this tool because someone asked it to: not a problem.
    pub fn forget(&mut self, id: &str) {
        self.seen.remove(id);
    }

    /// Compare this look with the last ones. `now` is in seconds. A program that was never seen
    /// running gets no row and no alerts.
    pub fn observe(
        &mut self,
        samples: &[Sample],
        now: f64,
    ) -> (Vec<Row>, Vec<(Level, String, String)>) {
        let mut rows = Vec::new();
        let mut events = Vec::new();
        for s in samples {
            let first = !self.seen.contains_key(&s.id);
            if first && !s.up {
                continue;
            }
            let seen = self.seen.entry(s.id.clone()).or_default();
            let mut say = |l: Level, t: String| events.push((l, s.name.clone(), t));

            if let Some(pid) = s.pid {
                if seen.pid.is_some_and(|old| old != pid) {
                    say(Level::Alert, "was restarted: it has a new process".into());
                    seen.mem.clear();
                }
                seen.pid = Some(pid);
            }
            if s.up {
                for (w, v) in &s.states {
                    if let Some(old) = seen.states.insert(w.name.clone(), v.clone()) {
                        if old != *v {
                            let l = if w.enters.contains(v) || w.leaves.contains(&old) {
                                Level::Alert
                            } else {
                                Level::Info
                            };
                            say(l, format!("{}: {old} \u{2192} {v}", w.name));
                        }
                    }
                }
            }
            if let Some(mb) = s.mem_mb {
                seen.mem.push_back((now, mb));
                while seen.mem.len() > KEEP_POINTS {
                    seen.mem.pop_front();
                }
            }
            let rate = growth(&seen.mem);

            // Everything wrong right now, keyed so each problem alerts once and clears once.
            let mut now_bad: Vec<(String, String)> = Vec::new();
            if !s.up {
                let t = if s.alive {
                    "is running but not answering"
                } else {
                    "has stopped"
                };
                now_bad.push(("up".into(), t.into()));
            }
            for p in &s.problems {
                now_bad.push((p.clone(), p.clone()));
            }
            if let (true, Some(r), Some(mb)) = (s.mem_alert, rate, s.mem_mb) {
                if r >= GROWTH_MB_H {
                    now_bad.push((
                        "memory".into(),
                        format!("memory is climbing about {r:.0} MB an hour (now {mb:.0} MB)"),
                    ));
                }
            }
            let cleared: Vec<String> = seen
                .bad
                .keys()
                .filter(|k| !now_bad.iter().any(|(b, _)| b == *k))
                // While it doesn't answer, its other problems are unknown, not solved.
                .filter(|_| s.up)
                .cloned()
                .collect();
            for k in cleared {
                if seen.bad.remove(&k).unwrap_or(0) >= MISSES {
                    let t = match k.as_str() {
                        "up" => "is answering again".into(),
                        "memory" => "memory is steady again".into(),
                        _ => format!("cleared: {k}"),
                    };
                    say(Level::Ok, t);
                }
            }
            for (k, t) in &now_bad {
                let n = seen.bad.entry(k.clone()).or_default();
                *n += 1;
                if *n == MISSES {
                    say(Level::Alert, t.clone());
                }
            }

            let worst = |f: fn(u32) -> bool| now_bad.iter().any(|(k, _)| f(seen.bad[k]));
            rows.push(Row {
                id: s.id.clone(),
                name: s.name.clone(),
                status: if worst(|n| n >= MISSES) {
                    "fail"
                } else if !now_bad.is_empty() {
                    "warn"
                } else {
                    "ok"
                },
                states: s
                    .states
                    .iter()
                    .map(|(w, v)| format!("{}: {v}", w.name))
                    .collect(),
                problems: now_bad.into_iter().map(|(_, t)| t).collect(),
                latency_ms: s.latency_ms,
                uptime_s: s.uptime_s,
                mem_mb: s.mem_mb,
                mem_rate: rate,
            });
        }
        (rows, events)
    }
}

// ------------------------------------------------------------------------------- gathering

/// Process figures, refreshed once per look.
#[derive(Default)]
pub struct Procs {
    sys: sysinfo::System,
}

impl Procs {
    pub fn refresh(&mut self) {
        use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, UpdateKind};
        self.sys.refresh_memory();
        self.sys.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing()
                .with_memory()
                .with_cmd(UpdateKind::OnlyIfNotSet),
        );
    }

    fn mb(p: &sysinfo::Process) -> f64 {
        // Windows trims the working set of a minimised program; its private memory shows a leak.
        let b = if cfg!(windows) {
            p.virtual_memory()
        } else {
            p.memory()
        };
        b as f64 / (1024.0 * 1024.0)
    }

    fn get(&self, pid: u32) -> Option<&sysinfo::Process> {
        self.sys.process(sysinfo::Pid::from_u32(pid))
    }

    /// Pages of the suite's own browser window: (pid, uptime, MB).
    fn pages(&self, port: u16) -> Vec<(u32, u64, f64)> {
        let flag = format!("--remote-debugging-port={port}");
        let has =
            |p: &sysinfo::Process, f: &str| p.cmd().iter().any(|a| a.to_string_lossy().contains(f));
        let all = || {
            self.sys
                .processes()
                .values()
                .filter(|p| p.thread_kind().is_none())
        };
        let owners: Vec<_> = all()
            .filter(|p| has(p, &flag) && !has(p, "--type="))
            .map(|p| p.pid())
            .collect();
        all()
            .filter(|p| p.parent().is_some_and(|pp| owners.contains(&pp)))
            .filter(|p| has(p, "--type=renderer") && !has(p, "--extension-process"))
            .map(|p| (p.pid().as_u32(), p.run_time(), Self::mb(p)))
            .collect()
    }

    fn free_memory_pct(&self) -> Option<u64> {
        (self.sys.available_memory() * 100).checked_div(self.sys.total_memory())
    }
}

fn text(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Bool(b) => if *b { "on" } else { "off" }.into(),
        other => other.to_string(),
    }
}

/// Read a tool's `watch` list: its states and what is wrong. A page the installed version
/// doesn't have (404) or a missing value is skipped, never a problem.
fn read_watch(
    c: &reqwest::blocking::Client,
    port: u16,
    w: &Watch,
) -> (Vec<(WatchState, String)>, Vec<String>) {
    let mut docs: HashMap<&str, Option<serde_json::Value>> = HashMap::new();
    let (mut states, mut problems) = (Vec::new(), Vec::new());
    let urls = w.states.iter().map(|s| s.url.as_str());
    for url in urls.chain(w.problems.iter().map(|p| p.check.url.as_str())) {
        docs.entry(url).or_insert_with(|| {
            c.get(format!("{}{url}", base_url(port)))
                .send()
                .ok()
                .filter(|r| r.status().is_success())
                .and_then(|r| r.json().ok())
        });
    }
    for s in &w.states {
        let Some(Some(d)) = docs.get(s.url.as_str()) else {
            continue;
        };
        if let Some(v) = busy::values_at(d, &s.path)
            .into_iter()
            .find(|v| !v.is_null())
        {
            states.push((s.clone(), text(v)));
        }
    }
    for p in &w.problems {
        let Some(Some(d)) = docs.get(p.check.url.as_str()) else {
            continue;
        };
        let excused = p.unless.as_ref().is_some_and(|u| {
            busy::values_at(d, &u.path)
                .iter()
                .any(|v| u.any_of.contains(v))
        }) || p.unless_ends.as_ref().is_some_and(|end| {
            busy::values_at(d, &p.check.path)
                .iter()
                .any(|v| v.as_str().is_some_and(|s| s.ends_with(end.as_str())))
        });
        let over = p.over.is_some_and(|max| {
            busy::values_at(d, &p.check.path)
                .iter()
                .any(|v| v.as_f64().is_some_and(|n| n > max))
        });
        if !excused && (over || busy::check_matches(&p.check, d)) {
            problems.push(p.check.label.clone());
        }
    }
    (states, problems)
}

pub fn sample_tool(t: &Tool, watch: Option<&Watch>, procs: &Procs) -> Option<Sample> {
    let run = t.run.as_ref()?;
    let pid = crate::external::listeners(run.port).first().copied();
    let c = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(5))
        .no_proxy()
        .build()
        .ok()?;
    let start = std::time::Instant::now();
    let up = c
        .get(format!("{}{}", base_url(run.port), run.health))
        .send()
        .is_ok_and(|r| r.status().is_success());
    let latency = start.elapsed().as_millis() as u64;
    let (states, problems) = match watch {
        Some(w) if up => read_watch(&c, run.port, w),
        _ => Default::default(),
    };
    let p = pid.and_then(|p| procs.get(p));
    Some(Sample {
        id: t.id.clone(),
        name: t.name.clone(),
        up,
        alive: pid.is_some(),
        latency_ms: up.then_some(latency),
        pid,
        uptime_s: p.map(|p| p.run_time()),
        mem_mb: p.map(Procs::mb),
        mem_alert: watch.is_some_and(|w| w.memory),
        states,
        problems,
    })
}

/// The suite's browser windows. The IDS and other web apps have no program of their own, so a
/// leak in one shows only here.
pub fn sample_pages(procs: &Procs, port: u16) -> Vec<Sample> {
    let mut v = procs.pages(port);
    v.sort_by(|a, b| b.2.total_cmp(&a.2));
    v.into_iter()
        .map(|(pid, up_s, mb)| Sample {
            id: format!("page-{pid}"),
            name: format!("Browser page {pid}"),
            up: true,
            alive: true,
            pid: Some(pid),
            uptime_s: Some(up_s),
            mem_mb: Some(mb),
            mem_alert: true,
            ..Default::default()
        })
        .collect()
}

pub fn sample_computer(procs: &Procs, free_disk: Option<u64>, windows: &[String]) -> Sample {
    let mut problems = windows.to_vec();
    if free_disk.is_some_and(|b| b < 10 * 1024 * 1024 * 1024) {
        problems.push("less than 10 GB of disk space left".into());
    }
    if procs.free_memory_pct().is_some_and(|p| p < 8) {
        problems.push("less than 8 % of its memory is free".into());
    }
    Sample {
        id: "computer".into(),
        name: "This computer".into(),
        up: true,
        alive: true,
        uptime_s: Some(sysinfo::System::uptime()),
        problems,
        ..Default::default()
    }
}

/// Things about Windows that can end an overnight run. Reads settings only; empty elsewhere.
pub fn windows_risks() -> Vec<String> {
    #[cfg(not(windows))]
    {
        Vec::new()
    }
    #[cfg(windows)]
    {
        use crate::install::hide_console;
        use std::process::Command;
        let mut v = Vec::new();
        let key = |k: &str| {
            hide_console(Command::new("reg").args(["query", k]))
                .output()
                .is_ok_and(|o| o.status.success())
        };
        if key(
            r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update\RebootRequired",
        ) || key(
            r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Component Based Servicing\RebootPending",
        ) {
            v.push("Windows is waiting to restart for an update; pause updates before an overnight run".into());
        }
        let q = hide_console(Command::new("powercfg").args([
            "/query",
            "SCHEME_CURRENT",
            "SUB_SLEEP",
            "STANDBYIDLE",
        ]))
        .output();
        if let Some(min) = q
            .ok()
            .and_then(|o| sleep_minutes(&String::from_utf8_lossy(&o.stdout)))
        {
            if min > 0 {
                v.push(format!(
                    "set to sleep after {min} min; set Sleep to Never before an overnight run"
                ));
            }
        }
        v
    }
}

/// Mains-power sleep timeout from `powercfg /query`: the last two hex values are mains, battery.
#[cfg_attr(not(windows), allow(dead_code))]
fn sleep_minutes(out: &str) -> Option<u32> {
    let hex: Vec<u32> = out
        .split_whitespace()
        .filter_map(|w| w.strip_prefix("0x"))
        .filter_map(|h| u32::from_str_radix(h, 16).ok())
        .collect();
    (hex.len() >= 2).then(|| hex[hex.len() - 2] / 60)
}

// ------------------------------------------------------------------------------- history

pub fn dir() -> PathBuf {
    paths::base().join("health")
}

fn append(file: &str, line: &str) {
    let d = dir();
    let _ = std::fs::create_dir_all(&d);
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(d.join(file))
    {
        let _ = writeln!(f, "{line}");
    }
}

pub fn record(rows: &[Row], events: &[Event]) {
    let now = chrono::Local::now();
    let file = format!("samples-{}.csv", now.format("%Y-%m-%d"));
    if !dir().join(&file).exists() {
        append(
            &file,
            "time,program,status,response_ms,memory_mb,state,problems",
        );
        prune(now.date_naive());
    }
    let q = |s: String| format!("\"{}\"", s.replace('"', "'"));
    let num = |n: Option<String>| n.unwrap_or_default();
    for r in rows {
        append(
            &file,
            &format!(
                "{},{},{},{},{},{},{}",
                now.format("%Y-%m-%d %H:%M:%S"),
                q(r.name.clone()),
                r.status,
                num(r.latency_ms.map(|n| n.to_string())),
                num(r.mem_mb.map(|n| format!("{n:.0}"))),
                q(r.states.join("; ")),
                q(r.problems.join("; "))
            ),
        );
    }
    for e in events {
        append(
            "events.jsonl",
            &serde_json::to_string(e).unwrap_or_default(),
        );
    }
}

/// Drop our own sample files older than KEEP_DAYS.
fn prune(today: chrono::NaiveDate) {
    for e in std::fs::read_dir(dir()).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let day = name
            .strip_prefix("samples-")
            .and_then(|n| n.strip_suffix(".csv"))
            .and_then(|d| chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").ok());
        if day.is_some_and(|d| (today - d).num_days() > KEEP_DAYS) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// The last events, newest first, including those from before the suite was last opened.
pub fn events() -> Vec<Event> {
    let text = std::fs::read_to_string(dir().join("events.jsonl")).unwrap_or_default();
    text.lines()
        .rev()
        .filter_map(|l| serde_json::from_str(l).ok())
        .take(KEEP_EVENTS)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn tool(up: bool) -> Sample {
        Sample {
            id: "vpi".into(),
            name: "Printerface".into(),
            up,
            alive: up,
            pid: up.then_some(10),
            mem_alert: true,
            ..Default::default()
        }
    }

    #[test]
    fn a_tool_that_never_ran_is_ignored_and_one_that_stops_alerts_once() {
        let mut t = Tracker::default();
        let (rows, ev) = t.observe(&[tool(false)], 0.0);
        assert!(rows.is_empty() && ev.is_empty());
        t.observe(&[tool(true)], 30.0);
        let mut all = Vec::new();
        for i in 0..6 {
            let (rows, ev) = t.observe(&[tool(false)], 60.0 + 30.0 * i as f64);
            assert_eq!(rows[0].status, if i < 2 { "warn" } else { "fail" });
            all.extend(ev);
        }
        assert_eq!(all.len(), 1);
        assert_eq!((all[0].0, all[0].2.as_str()), (Level::Alert, "has stopped"));
        let (rows, ev) = t.observe(&[tool(true)], 300.0);
        assert_eq!((rows[0].status, ev[0].0), ("ok", Level::Ok));
    }

    #[test]
    fn one_slow_answer_says_nothing_and_a_wanted_stop_is_not_a_problem() {
        let mut t = Tracker::default();
        t.observe(&[tool(true)], 0.0);
        assert!(t.observe(&[tool(false)], 30.0).1.is_empty());
        assert!(t.observe(&[tool(true)], 60.0).1.is_empty());
        t.forget("vpi");
        let (rows, ev) = t.observe(&[tool(false)], 90.0);
        assert!(rows.is_empty() && ev.is_empty());
    }

    #[test]
    fn a_paused_print_that_changes_and_a_new_process_alert_at_once() {
        let mut t = Tracker::default();
        let s = |state: &str, pid| Sample {
            pid: Some(pid),
            states: vec![(
                WatchState {
                    url: String::new(),
                    path: String::new(),
                    name: "print".into(),
                    enters: vec!["fault".into()],
                    leaves: vec!["paused".into()],
                },
                state.into(),
            )],
            ..tool(true)
        };
        t.observe(&[s("running", 1)], -30.0);
        let ev = t.observe(&[s("paused", 1)], 0.0).1;
        assert_eq!(ev[0].0, Level::Info, "pausing on purpose is not an alert");
        assert!(t.observe(&[s("paused", 1)], 30.0).1.is_empty());
        let ev = t.observe(&[s("fault", 1)], 60.0).1;
        assert_eq!(ev[0].2, "print: paused \u{2192} fault");
        assert_eq!(ev[0].0, Level::Alert);
        let ev = t.observe(&[s("fault", 2)], 90.0).1;
        assert!(ev.len() == 1 && ev[0].2.contains("restarted"));
    }

    #[test]
    fn a_leak_like_the_ids_one_alerts_within_about_an_hour_and_steady_memory_never() {
        let run = |mb: fn(f64) -> f64| {
            let mut t = Tracker::default();
            let mut out = Vec::new();
            for i in 0..400 {
                let at = i as f64 * 30.0;
                let s = Sample {
                    mem_mb: Some(mb(at / 3600.0)),
                    ..tool(true)
                };
                out.extend(t.observe(&[s], at).1.into_iter().map(|e| (at / 3600.0, e)));
            }
            out
        };
        let leak = run(|h| 200.0 + 60.0 * h);
        assert_eq!(leak.len(), 1);
        assert!(
            leak[0].0 < 1.1 && leak[0].1 .2.contains("60 MB an hour"),
            "{leak:?}"
        );
        // Sawtooth garbage collection, 30 MB up and down every 10 minutes.
        assert!(run(|h| 200.0 + 30.0 * (h * 6.0).fract()).is_empty());
    }

    #[test]
    fn reads_states_and_problems_from_a_tool_and_skips_pages_it_lacks() {
        let srv = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let port = srv.server_addr().to_ip().unwrap().port();
        std::thread::spawn(move || {
            for r in srv.incoming_requests() {
                assert_eq!(r.method(), &tiny_http::Method::Get);
                let (code, body) = match r.url() {
                    "/api/health" => (200, "{}".to_string()),
                    "/api/status" => (200, json!({"print": {"state": "paused"}, "controller": {"state": "connected", "read_error": "timed out", "telemetry": null}}).to_string()),
                    "/api/ids/status" => (200, json!({"age_s": 45.0, "status": {"connection": "CONNECTED", "run": 1, "alarm": "RUN-NO_ERROR"}}).to_string()),
                    _ => (404, "{}".to_string()),
                };
                let _ = r.respond(tiny_http::Response::from_string(body).with_status_code(code));
            }
        });
        let mut vpi = crate::model::builtin_catalog()
            .tools
            .into_iter()
            .find(|t| t.id == "vpi")
            .unwrap();
        vpi.run.as_mut().unwrap().port = port;
        let mut procs = Procs::default();
        procs.refresh();
        let s = sample_tool(&vpi, vpi.watch.as_ref(), &procs).unwrap();
        assert!(s.up);
        assert!(
            s.states
                .iter()
                .any(|(w, v)| w.name == "print" && v == "paused"),
            "{s:?}"
        );
        // Can't read the controller, and the IDS stopped reporting; NO_ERROR is not an alarm.
        assert_eq!(s.problems.len(), 2, "{:?}", s.problems);
        assert_eq!(s.pid, Some(std::process::id()));
        assert!(s.mem_mb.unwrap() > 1.0);
    }

    #[test]
    fn sleep_setting_is_the_mains_value() {
        let out = "Possible Settings increment: 0x00000001\n Current AC Power Setting Index: 0x00000708\n Current DC Power Setting Index: 0x00000384\n";
        assert_eq!(sleep_minutes(out), Some(30));
        assert_eq!(sleep_minutes("nothing"), None);
    }
}
