//! Phone companion: a small web app for phones on the lab network, served by the suite.
//!
//! Off by default. A phone pairs once with a short code shown at this computer and gets its own
//! token. Any paired phone can watch the rig and STOP it at any time. Everything that starts or
//! changes something (RF on, setpoint, pause, spit, clean, recording) also needs a control grant
//! that is given at this computer, for a set time, to one phone at a time.
//!
//! The phone never talks to a tool directly. The tools stay bound to 127.0.0.1; this gateway
//! forwards a fixed list of calls to the same endpoints their own UIs use, so every refusal,
//! limit and interlock in the tools (and in the hardware) still applies. It never moves an axis,
//! edits safety limits, or uses the by-eye spittoon override.
//!
//! RF turned on from a phone has a dead-man: if that phone stops checking in for `deadman_s`
//! seconds while RF is on, the gateway turns RF off.

use crate::{paths, runner};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::Read;
use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const INDEX_HTML: &str = include_str!("../companion/index.html");
const MANIFEST: &str = include_str!("../companion/manifest.webmanifest");
const SW_JS: &str = include_str!("../companion/sw.js");
const ICON_SVG: &str = include_str!("../companion/icon.svg");
/// Shown to a phone outside the lab-network ranges, so it gets an explanation instead of raw JSON.
const REFUSED_HTML: &str = r#"<!doctype html><meta name="viewport" content="width=device-width,initial-scale=1"><title>RFAM rig</title>
<body style="font:15px/1.5 -apple-system,system-ui,sans-serif;background:#1c1d1f;color:#e6e6e6;padding:24px;max-width:28em">
<h2 style="font-size:18px">Address not on the lab network</h2>
<p>The suite refused this phone's address (<code>{ip}</code>) because it is outside the lab-network ranges.</p>
<p>At the computer: RFAM Suite, Phone tab, Safety and network, turn on <b>Accept phones from any network</b>, then reload this page.</p></body>"#;

pub const DEFAULT_PORT: u16 = 8790;
pub const DEFAULT_DEADMAN_S: u64 = 15;
const PAIR_TTL: Duration = Duration::from_secs(300);
const PAIR_TRIES: u32 = 5;
const MAX_GRANT_MIN: u64 = 120;
const MAX_BODY: usize = 16 * 1024;
const LOG_ID: &str = "companion";

/// The tools the phone can reach, by catalog id.
pub const TC: &str = "tc";
pub const VPI: &str = "vpi";
pub const FLIR: &str = "flir";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Device {
    pub id: String,
    pub name: String,
    token_sha256: String,
    pub paired_at: String,
}

#[derive(Default, Serialize, Deserialize)]
struct Stored {
    #[serde(default)]
    devices: Vec<Device>,
}

struct Pairing {
    code: String,
    until: Instant,
    tries: u32,
}

struct Grant {
    device: String,
    until: Instant,
}

#[derive(Default)]
struct Inner {
    devices: Vec<Device>,
    pairing: Option<Pairing>,
    grant: Option<Grant>,
    /// Device that turned RF on, while RF is on.
    deadman: Option<String>,
    seen: HashMap<String, Instant>,
    last_act: HashMap<String, Instant>,
    ports: HashMap<String, u16>,
    jobs: Value,
    tc_fault: bool,
    /// Last phone address turned away as "not the lab network", and when.
    refused: Option<(IpAddr, Instant)>,
}

/// What the suite's Phone tab shows.
#[derive(Serialize)]
pub struct Status {
    pub enabled: bool,
    pub listening: bool,
    pub port: u16,
    pub error: Option<String>,
    pub urls: Vec<String>,
    pub devices: Vec<DeviceView>,
    pub grant: Option<GrantView>,
    pub pairing: Option<PairView>,
    pub deadman: Option<String>,
    pub deadman_s: u64,
    /// A phone address turned away as "not the lab network" in the last 10 minutes.
    pub refused: Option<String>,
}

#[derive(Serialize)]
pub struct DeviceView {
    pub id: String,
    pub name: String,
    pub paired_at: String,
    pub last_seen_s: Option<u64>,
}

#[derive(Serialize)]
pub struct GrantView {
    pub device: String,
    pub name: String,
    pub remaining_s: u64,
}

#[derive(Serialize, Clone)]
pub struct PairView {
    pub code: String,
    pub url: String,
    pub qr_svg: String,
    pub remaining_s: u64,
}

pub struct Companion {
    inner: Mutex<Inner>,
    server: Mutex<Option<(u16, Arc<tiny_http::Server>)>>,
    error: Mutex<Option<String>>,
    enabled: AtomicBool,
    any_network: AtomicBool,
    deadman_s: AtomicU64,
    ntfy: Mutex<Option<String>>,
    store: std::path::PathBuf,
}

fn store_file() -> std::path::PathBuf {
    paths::base().join("companion.json")
}

fn random_hex(n: usize) -> String {
    let mut b = vec![0u8; n];
    getrandom::getrandom(&mut b).expect("system random source");
    hex::encode(b)
}

fn random_code() -> String {
    let mut b = [0u8; 4];
    getrandom::getrandom(&mut b).expect("system random source");
    format!("{:06}", u32::from_le_bytes(b) % 1_000_000)
}

fn sha(s: &str) -> String {
    hex::encode(Sha256::digest(s.as_bytes()))
}

fn log(line: &str) {
    runner::append_log(LOG_ID, line);
}

/// The address phones on the lab network would use for this computer (no packet is sent).
pub fn lan_ip() -> Option<IpAddr> {
    let s = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("8.8.8.8:80").ok()?;
    let ip = s.local_addr().ok()?.ip();
    (!ip.is_unspecified() && !ip.is_loopback()).then_some(ip)
}

/// Lab-network addresses: private, Tailscale (100.64/10), link-local, loopback, or the same /16
/// as this computer (campus networks such as Georgia Tech's hand out public addresses).
pub fn lan_ok(ip: IpAddr, own: Option<IpAddr>) -> bool {
    let ip = match ip {
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => IpAddr::V4(v4),
            None => IpAddr::V6(v6),
        },
        x => x,
    };
    match ip {
        IpAddr::V4(a) => {
            let o = a.octets();
            let same16 = matches!(own, Some(IpAddr::V4(b)) if b.octets()[..2] == o[..2]);
            a.is_private()
                || a.is_loopback()
                || a.is_link_local()
                || (o[0] == 100 && (o[1] & 0xC0) == 64)
                || same16
        }
        IpAddr::V6(a) => {
            let s0 = a.segments()[0];
            a.is_loopback() || (s0 & 0xfe00) == 0xfc00 || (s0 & 0xffc0) == 0xfe80
        }
    }
}

fn client(timeout: Duration) -> reqwest::blocking::Client {
    reqwest::blocking::Client::builder()
        .timeout(timeout)
        .connect_timeout(Duration::from_millis(400))
        .no_proxy()
        .build()
        .expect("http client")
}

/// An answer to the phone: HTTP status and JSON body.
pub type Reply = (u16, Value);

fn fail(code: u16, msg: impl Into<String>) -> Reply {
    (code, json!({ "error": msg.into() }))
}

fn ptr(v: &Value, p: &str) -> Value {
    v.pointer(p).cloned().unwrap_or(Value::Null)
}

impl Companion {
    pub fn new() -> Arc<Companion> {
        Self::with_store(store_file())
    }

    pub fn with_store(store: std::path::PathBuf) -> Arc<Companion> {
        let stored: Stored = std::fs::read(&store)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let c = Arc::new(Companion {
            inner: Mutex::new(Inner {
                devices: stored.devices,
                jobs: json!([]),
                ..Default::default()
            }),
            server: Mutex::new(None),
            error: Mutex::new(None),
            enabled: AtomicBool::new(false),
            any_network: AtomicBool::new(false),
            deadman_s: AtomicU64::new(DEFAULT_DEADMAN_S),
            ntfy: Mutex::new(None),
            store,
        });
        let w = Arc::downgrade(&c);
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_secs(1));
            match w.upgrade() {
                Some(c) => c.watch(),
                None => break,
            }
        });
        c
    }

    fn save(&self, inner: &Inner) {
        let bytes = serde_json::to_vec_pretty(&Stored {
            devices: inner.devices.clone(),
        })
        .unwrap_or_default();
        let _ = paths::write_atomic(&self.store, &bytes);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&self.store, std::fs::Permissions::from_mode(0o600));
        }
    }

    /// Settings from the suite: turn the server on or off, move it, and the safety knobs.
    pub fn configure(
        self: &Arc<Self>,
        enabled: bool,
        port: u16,
        any_network: bool,
        deadman_s: u64,
        ntfy: Option<String>,
    ) {
        self.any_network.store(any_network, Ordering::SeqCst);
        self.deadman_s
            .store(deadman_s.clamp(5, 120), Ordering::SeqCst);
        *self.ntfy.lock() = ntfy.filter(|s| s.starts_with("https://") || s.starts_with("http://"));
        self.enabled.store(enabled, Ordering::SeqCst);
        let mut srv = self.server.lock();
        let same = matches!(&*srv, Some((p, _)) if *p == port);
        if !enabled || !same {
            if let Some((_, s)) = srv.take() {
                s.unblock();
                log("phone companion stopped");
            }
        }
        if enabled && srv.is_none() {
            match tiny_http::Server::http(("0.0.0.0", port)) {
                Ok(s) => {
                    let s = Arc::new(s);
                    *srv = Some((port, s.clone()));
                    *self.error.lock() = None;
                    log(&format!("phone companion listening on port {port}"));
                    let me = self.clone();
                    std::thread::spawn(move || {
                        for req in s.incoming_requests() {
                            let me = me.clone();
                            std::thread::spawn(move || me.serve(req));
                        }
                    });
                }
                Err(e) => {
                    *self.error.lock() = Some(format!("could not listen on port {port}: {e}"));
                    log(&format!(
                        "phone companion could not listen on port {port}: {e}"
                    ));
                }
            }
        }
    }

    pub fn set_ports(&self, ports: HashMap<String, u16>) {
        self.inner.lock().ports = ports;
    }

    pub fn set_jobs(&self, rows: Value) {
        self.inner.lock().jobs = rows;
    }

    /// A short, data-free alert to the phone's ntfy topic, if one is set.
    pub fn notify(&self, title: &str, body: &str) {
        let Some(url) = self.ntfy.lock().clone() else {
            return;
        };
        let (title, body) = (title.to_string(), body.to_string());
        std::thread::spawn(move || {
            let _ = reqwest::blocking::Client::builder()
                .timeout(Duration::from_secs(10))
                .build()
                .and_then(|c| c.post(url).header("Title", title).body(body).send());
        });
    }

    // ------------------------------------------------------------------ desk-side controls

    pub fn status(&self) -> Status {
        let port = self.server.lock().as_ref().map(|(p, _)| *p);
        let mut i = self.inner.lock();
        if i.pairing
            .as_ref()
            .map(|p| p.until <= Instant::now())
            .unwrap_or(false)
        {
            i.pairing = None;
        }
        expire_grant(&mut i);
        let names: HashMap<_, _> = i
            .devices
            .iter()
            .map(|d| (d.id.clone(), d.name.clone()))
            .collect();
        let base = self.base_url(port.unwrap_or(DEFAULT_PORT));
        Status {
            enabled: self.enabled.load(Ordering::SeqCst),
            listening: port.is_some(),
            port: port.unwrap_or(DEFAULT_PORT),
            error: self.error.lock().clone(),
            urls: base.into_iter().collect(),
            devices: i
                .devices
                .iter()
                .map(|d| DeviceView {
                    id: d.id.clone(),
                    name: d.name.clone(),
                    paired_at: d.paired_at.clone(),
                    last_seen_s: i.seen.get(&d.id).map(|t| t.elapsed().as_secs()),
                })
                .collect(),
            grant: i.grant.as_ref().map(|g| GrantView {
                device: g.device.clone(),
                name: names.get(&g.device).cloned().unwrap_or_default(),
                remaining_s: g.until.saturating_duration_since(Instant::now()).as_secs(),
            }),
            pairing: i.pairing.as_ref().map(|p| self.pair_view(p)),
            deadman: i
                .deadman
                .as_ref()
                .map(|d| names.get(d).cloned().unwrap_or_default()),
            deadman_s: self.deadman_s.load(Ordering::SeqCst),
            refused: i
                .refused
                .filter(|(_, t)| t.elapsed() < Duration::from_secs(600))
                .map(|(ip, _)| ip.to_string()),
        }
    }

    fn base_url(&self, port: u16) -> Option<String> {
        lan_ip().map(|ip| format!("http://{ip}:{port}/"))
    }

    fn pair_view(&self, p: &Pairing) -> PairView {
        let port = self
            .server
            .lock()
            .as_ref()
            .map(|(p, _)| *p)
            .unwrap_or(DEFAULT_PORT);
        let url = format!(
            "{}#pair={}",
            self.base_url(port)
                .unwrap_or_else(|| format!("http://localhost:{port}/")),
            p.code
        );
        let qr_svg = qrcode::QrCode::new(url.as_bytes())
            .map(|q| {
                q.render::<qrcode::render::svg::Color>()
                    .min_dimensions(200, 200)
                    .quiet_zone(true)
                    .build()
            })
            .unwrap_or_default();
        PairView {
            code: p.code.clone(),
            url,
            qr_svg,
            remaining_s: p.until.saturating_duration_since(Instant::now()).as_secs(),
        }
    }

    /// A one-time pairing code, good for five minutes.
    pub fn start_pairing(&self) -> PairView {
        let p = Pairing {
            code: random_code(),
            until: Instant::now() + PAIR_TTL,
            tries: 0,
        };
        let v = self.pair_view(&p);
        self.inner.lock().pairing = Some(p);
        log("pairing code shown at the desk");
        v
    }

    pub fn cancel_pairing(&self) {
        self.inner.lock().pairing = None;
    }

    /// Give one phone control for `minutes` (replaces any other grant).
    pub fn grant(&self, device: &str, minutes: u64) -> Result<(), String> {
        let mut i = self.inner.lock();
        let name = i
            .devices
            .iter()
            .find(|d| d.id == device)
            .map(|d| d.name.clone())
            .ok_or("unknown phone")?;
        let m = minutes.clamp(1, MAX_GRANT_MIN);
        i.grant = Some(Grant {
            device: device.to_string(),
            until: Instant::now() + Duration::from_secs(m * 60),
        });
        log(&format!(
            "control granted at the desk to \"{name}\" for {m} min"
        ));
        Ok(())
    }

    pub fn end_grant(&self) {
        let mut i = self.inner.lock();
        if i.grant.take().is_some() {
            log("phone control ended at the desk");
        }
    }

    pub fn forget(&self, device: &str) {
        let mut i = self.inner.lock();
        if let Some(d) = i.devices.iter().find(|d| d.id == device).cloned() {
            i.devices.retain(|x| x.id != device);
            if i.grant
                .as_ref()
                .map(|g| g.device == device)
                .unwrap_or(false)
            {
                i.grant = None;
            }
            i.seen.remove(device);
            self.save(&i);
            log(&format!("phone \"{}\" removed", d.name));
        }
    }

    // ------------------------------------------------------------------ background watch

    /// Once a second: the RF dead-man, and an alert when the generator trips.
    fn watch(&self) {
        let (dm, seen, tc_port) = {
            let i = self.inner.lock();
            let dm = i.deadman.clone();
            let seen = dm.as_ref().and_then(|d| i.seen.get(d).copied());
            (dm, seen, i.ports.get(TC).copied())
        };
        let watching = self.enabled.load(Ordering::SeqCst) && tc_port.is_some();
        if !watching && dm.is_none() {
            return;
        }
        let st = self.get(TC, "/api/status", Duration::from_millis(900)).ok();
        let rf_on = st
            .as_ref()
            .map(|s| ptr(s, "/controller/telemetry/rf_on") == Value::Bool(true));
        if let Some(dev) = dm {
            let limit = Duration::from_secs(self.deadman_s.load(Ordering::SeqCst));
            match rf_on {
                Some(false) => {
                    self.inner.lock().deadman = None;
                }
                _ if seen.map(|t| t.elapsed() > limit).unwrap_or(true) => {
                    let r = self.post(TC, "/api/rf/disable", json!({}));
                    let name = self.name_of(&dev);
                    log(&format!(
                        "dead-man: \"{name}\" silent for over {}s with RF on; RF off -> {}",
                        limit.as_secs(),
                        if r.0 < 300 { "done" } else { "FAILED" }
                    ));
                    self.notify(
                        "RF turned off",
                        &format!("{name} lost connection while RF was on."),
                    );
                    if r.0 < 300 {
                        self.inner.lock().deadman = None;
                    }
                }
                _ => {}
            }
        }
        if let Some(s) = st {
            let fault = ptr(&s, "/controller/state").as_str() == Some("fault");
            let was = std::mem::replace(&mut self.inner.lock().tc_fault, fault);
            if fault && !was {
                let why: Vec<String> = s
                    .pointer("/controller/fault_reasons")
                    .and_then(|v| v.as_array())
                    .map(|a| {
                        a.iter()
                            .filter_map(|x| x.as_str().map(String::from))
                            .collect()
                    })
                    .unwrap_or_default();
                self.notify("RF generator tripped", &why.join(", "));
            }
        }
    }

    fn name_of(&self, id: &str) -> String {
        self.inner
            .lock()
            .devices
            .iter()
            .find(|d| d.id == id)
            .map(|d| d.name.clone())
            .unwrap_or_else(|| id.into())
    }

    // ------------------------------------------------------------------ calls to the tools

    fn port(&self, tool: &str) -> Option<u16> {
        self.inner.lock().ports.get(tool).copied()
    }

    fn get(&self, tool: &str, path: &str, t: Duration) -> Result<Value, String> {
        let port = self.port(tool).ok_or("not set up in the suite")?;
        let r = client(t)
            .get(format!("http://127.0.0.1:{port}{path}"))
            .send()
            .map_err(|_| "not running".to_string())?;
        if !r.status().is_success() {
            return Err(format!("HTTP {}", r.status().as_u16()));
        }
        r.json::<Value>().map_err(|e| e.to_string())
    }

    /// POST to a tool. Answers the tool's own status and message, so its refusals reach the phone.
    fn post(&self, tool: &str, path: &str, body: Value) -> Reply {
        let Some(port) = self.port(tool) else {
            return fail(503, format!("{} isn't set up in the suite", label(tool)));
        };
        match client(Duration::from_secs(8))
            .post(format!("http://127.0.0.1:{port}{path}"))
            .json(&body)
            .send()
        {
            Err(_) => fail(503, format!("{} isn't running", label(tool))),
            Ok(r) => {
                let code = r.status().as_u16();
                let v: Value = r.json().unwrap_or(Value::Null);
                if code < 300 {
                    (200, json!({ "ok": true, "result": v }))
                } else {
                    let msg = v
                        .get("detail")
                        .map(|d| {
                            d.as_str()
                                .map(String::from)
                                .unwrap_or_else(|| d.to_string())
                        })
                        .unwrap_or_else(|| format!("HTTP {code}"));
                    (
                        if code == 502 { 502 } else { 409 },
                        json!({ "error": format!("{}: {msg}", label(tool)), "result": v }),
                    )
                }
            }
        }
    }

    /// Everything the phone screens show, trimmed to what they use.
    fn snapshot(&self) -> Value {
        let t = Duration::from_millis(1200);
        let (tc, vpi, met, roi, rec) = std::thread::scope(|s| {
            let a = s.spawn(|| self.get(TC, "/api/status", t));
            let b = s.spawn(|| self.get(VPI, "/api/status", t));
            let c = s.spawn(|| self.get(VPI, "/api/meteor/telemetry", t));
            let d = s.spawn(|| self.get(FLIR, "/api/live/roi-temps", t));
            let e = s.spawn(|| self.get(FLIR, "/api/recording/status", t));
            (
                a.join().unwrap(),
                b.join().unwrap(),
                c.join().unwrap(),
                d.join().unwrap(),
                e.join().unwrap(),
            )
        });
        let tc = match tc {
            Err(e) => json!({ "up": false, "why": e }),
            Ok(s) => json!({
                "up": true,
                "state": ptr(&s, "/controller/state"),
                "armed": ptr(&s, "/controller/armed"),
                "fault_reasons": ptr(&s, "/controller/fault_reasons"),
                "warnings": ptr(&s, "/controller/warnings"),
                "rf_on": ptr(&s, "/controller/telemetry/rf_on"),
                "forward_w": ptr(&s, "/controller/telemetry/forward_w"),
                "reverse_w": ptr(&s, "/controller/telemetry/reverse_w"),
                "reflected_fraction": ptr(&s, "/controller/telemetry/reflected_fraction"),
                "temperature_c": ptr(&s, "/controller/telemetry/temperature_c"),
                "setpoint_w": ptr(&s, "/controller/last_setpoint_w"),
                "frequency_hz": ptr(&s, "/device/frequency_hz"),
                "limits": ptr(&s, "/controller/limits"),
                "roi_temps": ptr(&s, "/thermal/roi_temps"),
                "control_max_c": ptr(&s, "/thermal/control_max_c"),
                "rf_clock": ptr(&s, "/rf_clock"),
                "run_clock": ptr(&s, "/run_clock"),
                "ramp": { "running": ptr(&s, "/ramp/running"), "output_w": ptr(&s, "/ramp/output_w"), "target_w": ptr(&s, "/ramp/target_w") },
                "timer": { "running": ptr(&s, "/timer/running"), "remaining_s": ptr(&s, "/timer/remaining_s") },
                "recording": ptr(&s, "/recording/active"),
            }),
        };
        let vpi = match vpi {
            Err(e) => json!({ "up": false, "why": e }),
            Ok(s) => {
                let met = met.unwrap_or(Value::Null);
                let errors: Vec<Value> = met
                    .get("errors")
                    .and_then(|e| e.as_array())
                    .map(|a| {
                        a.iter()
                            .filter(|x| x.get("benign") != Some(&Value::Bool(true)))
                            .rev()
                            .take(3)
                            .cloned()
                            .collect()
                    })
                    .unwrap_or_default();
                json!({
                    "up": true,
                    "state": ptr(&s, "/controller/state"),
                    "armed": ptr(&s, "/controller/armed"),
                    "estop": ptr(&s, "/device/estop_triggered"),
                    "fault_reasons": ptr(&s, "/controller/fault_reasons"),
                    "heater": ptr(&s, "/controller/heater"),
                    "print": {
                        "state": ptr(&s, "/print/state"),
                        "phase": ptr(&s, "/print/phase"),
                        "layer": ptr(&s, "/print/layer"),
                        "print_layer": ptr(&s, "/print/print_layer"),
                        "n_layers": ptr(&s, "/print/n_layers"),
                        "step_index": ptr(&s, "/print/step_index"),
                        "n_steps": ptr(&s, "/print/n_steps"),
                        "elapsed_s": ptr(&s, "/print/elapsed_s"),
                        "reason": ptr(&s, "/print/reason"),
                        "macro": ptr(&s, "/print/macro"),
                    },
                    "job": { "name": ptr(&s, "/job/name"), "layers": ptr(&s, "/job/layer_count") },
                    "meteor": {
                        "enabled": ptr(&met, "/enabled"),
                        "reachable": ptr(&met, "/reachable"),
                        "at_spittoon": ptr(&met, "/at_spittoon"),
                        "pending_spit": ptr(&met, "/pending_spit"),
                        "base_freq_hz": ptr(&met, "/base_freq_hz"),
                        "head_temp_c": ptr(&met, "/head_temp_c"),
                        "clean": ptr(&met, "/clean"),
                        "errors": errors,
                    },
                })
            }
        };
        let flir = match roi {
            Err(e) => json!({ "up": false, "why": e }),
            Ok(r) => {
                let rec = rec.unwrap_or(Value::Null);
                json!({
                    "up": true,
                    "live": ptr(&r, "/live"),
                    "stale": ptr(&r, "/stale"),
                    "rois": r.get("rois").and_then(|a| a.as_array()).map(|a| a.iter().map(|x| json!({
                        "name": ptr(x, "/name"), "max_c": ptr(x, "/max_c"), "mean_c": ptr(x, "/mean_c"), "valid": ptr(x, "/valid"),
                    })).collect::<Vec<_>>()).unwrap_or_default(),
                    "recording": ptr(&rec, "/state"),
                })
            }
        };
        json!({ "tc": tc, "vpi": vpi, "flir": flir })
    }

    // ------------------------------------------------------------------ the phone's API

    fn serve(&self, mut req: tiny_http::Request) {
        let remote = req.remote_addr().map(|a| a.ip());
        let ok_net = self.any_network.load(Ordering::SeqCst)
            || remote.map(|ip| lan_ok(ip, lan_ip())).unwrap_or(false);
        let url = req.url().split('?').next().unwrap_or("/").to_string();
        let method = req.method().as_str().to_uppercase();
        if !ok_net {
            log(&format!(
                "refused {method} {url} from {remote:?} (not the lab network)"
            ));
            if let Some(ip) = remote {
                self.inner.lock().refused = Some((ip, Instant::now()));
            }
            if url.starts_with("/api/") {
                return respond(req, 403, "application/json", json!({"error": "not from the lab network: turn on Accept phones from any network in the suite (Phone tab)"}).to_string());
            }
            return respond(
                req,
                403,
                "text/html; charset=utf-8",
                REFUSED_HTML.replace("{ip}", &remote.map(|i| i.to_string()).unwrap_or_default()),
            );
        }
        let page = |name: &str| -> Option<(&'static str, &'static str)> {
            match name {
                "/" | "/index.html" => Some(("text/html; charset=utf-8", INDEX_HTML)),
                "/manifest.webmanifest" => Some(("application/manifest+json", MANIFEST)),
                "/sw.js" => Some(("text/javascript", SW_JS)),
                "/icon.svg" => Some(("image/svg+xml", ICON_SVG)),
                _ => None,
            }
        };
        if method == "GET" {
            if let Some((ct, body)) = page(&url) {
                return respond(req, 200, ct, body.to_string());
            }
        }
        let auth = req
            .headers()
            .iter()
            .find(|h| h.field.equiv("Authorization"))
            .map(|h| {
                h.value
                    .as_str()
                    .trim()
                    .trim_start_matches("Bearer ")
                    .trim()
                    .to_string()
            });
        let mut body = Vec::new();
        let _ = req
            .as_reader()
            .take(MAX_BODY as u64 + 1)
            .read_to_end(&mut body);
        let (code, v) = if body.len() > MAX_BODY {
            fail(413, "too large")
        } else {
            self.api(&method, &url, auth.as_deref(), &body)
        };
        respond(req, code, "application/json", v.to_string());
    }

    /// The phone API, separate from the HTTP server so it can be tested directly.
    pub fn api(&self, method: &str, path: &str, token: Option<&str>, body: &[u8]) -> Reply {
        let b: Value = if body.is_empty() {
            json!({})
        } else {
            match serde_json::from_slice(body) {
                Ok(v) => v,
                Err(_) => return fail(400, "bad JSON"),
            }
        };
        if method == "POST" && path == "/api/pair" {
            return self.pair(&b);
        }
        let Some(dev) = token.and_then(|t| self.device_for(t)) else {
            return fail(
                401,
                "this phone isn't paired (or was removed): pair it again from the suite",
            );
        };
        match (method, path) {
            ("GET", "/api/state") => {
                let mut v = self.snapshot();
                let i = self.inner.lock();
                v["me"] = json!({ "id": dev.id, "name": dev.name });
                v["control"] = self.control_view(&i, &dev.id);
                v["deadman"] = json!({ "active": i.deadman.is_some(), "mine": i.deadman.as_deref() == Some(dev.id.as_str()), "seconds": self.deadman_s.load(Ordering::SeqCst) });
                v["jobs"] = i.jobs.clone();
                (200, v)
            }
            ("POST", "/api/stop") => self.stop(
                &dev,
                b.get("scope").and_then(|s| s.as_str()).unwrap_or("all"),
            ),
            ("POST", "/api/act") => self.act(&dev, &b),
            _ => fail(404, "no such call"),
        }
    }

    fn device_for(&self, token: &str) -> Option<Device> {
        let h = sha(token);
        let mut i = self.inner.lock();
        let d = i.devices.iter().find(|d| d.token_sha256 == h).cloned()?;
        i.seen.insert(d.id.clone(), Instant::now());
        Some(d)
    }

    fn control_view(&self, i: &Inner, me: &str) -> Value {
        let now = Instant::now();
        match &i.grant {
            Some(g) if g.until > now => {
                let holder = i
                    .devices
                    .iter()
                    .find(|d| d.id == g.device)
                    .map(|d| d.name.clone());
                json!({ "mine": g.device == me, "holder": holder, "remaining_s": g.until.duration_since(now).as_secs() })
            }
            _ => json!({ "mine": false, "holder": null, "remaining_s": 0 }),
        }
    }

    fn pair(&self, b: &Value) -> Reply {
        let code = b
            .get("code")
            .and_then(|c| c.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let name: String = b
            .get("name")
            .and_then(|c| c.as_str())
            .unwrap_or("Phone")
            .trim()
            .chars()
            .take(40)
            .collect();
        let name = if name.is_empty() {
            "Phone".to_string()
        } else {
            name
        };
        let mut i = self.inner.lock();
        let Some(p) = i.pairing.as_mut() else {
            return fail(
                403,
                "no pairing code is showing: click Pair a phone in the suite",
            );
        };
        if p.until <= Instant::now() {
            i.pairing = None;
            return fail(403, "that code expired: show a new one in the suite");
        }
        if p.code != code {
            p.tries += 1;
            if p.tries >= PAIR_TRIES {
                i.pairing = None;
                log("pairing code cancelled after too many wrong tries");
            }
            return fail(403, "wrong code");
        }
        i.pairing = None;
        let token = random_hex(32);
        let d = Device {
            id: random_hex(6),
            name: name.clone(),
            token_sha256: sha(&token),
            paired_at: chrono::Local::now().format("%Y-%m-%d %H:%M").to_string(),
        };
        i.devices.push(d.clone());
        i.seen.insert(d.id.clone(), Instant::now());
        self.save(&i);
        log(&format!("phone \"{name}\" paired"));
        (200, json!({ "token": token, "id": d.id, "name": name }))
    }

    /// STOP never needs control or confirmation. Each part is tried even if another fails.
    fn stop(&self, dev: &Device, scope: &str) -> Reply {
        let rf = matches!(scope, "all" | "rf");
        let pr = matches!(scope, "all" | "printer");
        if !rf && !pr {
            return fail(400, "scope is all, rf or printer");
        }
        let (a, b) = std::thread::scope(|s| {
            let a = s.spawn(|| rf.then(|| self.post(TC, "/api/estop", json!({}))));
            let b = s.spawn(|| pr.then(|| self.post(VPI, "/api/estop", json!({}))));
            (a.join().unwrap(), b.join().unwrap())
        });
        let mut out = serde_json::Map::new();
        let mut all_ok = true;
        for (k, r) in [("rf", a), ("printer", b)] {
            if let Some((code, v)) = r {
                // A tool that isn't running has nothing to stop.
                let ok = code < 300 || code == 503;
                all_ok &= ok;
                out.insert(k.into(), json!({ "ok": ok, "detail": v.get("error").cloned().unwrap_or(Value::Null), "not_running": code == 503 }));
            }
        }
        log(&format!(
            "STOP {scope} from \"{}\" -> {}",
            dev.name,
            if all_ok { "ok" } else { "SOME PART FAILED" }
        ));
        (
            if all_ok { 200 } else { 502 },
            json!({ "ok": all_ok, "parts": out }),
        )
    }

    fn act(&self, dev: &Device, b: &Value) -> Reply {
        let action = b.get("action").and_then(|a| a.as_str()).unwrap_or("");
        let confirmed = b.get("confirm") == Some(&Value::Bool(true));
        // Stop-direction actions: any paired phone, any time.
        let free = matches!(action, "rf_off" | "clean_cancel" | "flir_mark");
        if !free {
            let mut i = self.inner.lock();
            expire_grant(&mut i);
            let mine = i
                .grant
                .as_ref()
                .map(|g| g.device == dev.id)
                .unwrap_or(false);
            if !mine {
                return fail(
                    403,
                    "this phone is in monitor mode: give it control at the suite (Phone tab)",
                );
            }
            let now = Instant::now();
            if let Some(t) = i.last_act.get(&dev.id) {
                if now.duration_since(*t) < Duration::from_millis(400) {
                    return fail(429, "too fast: wait a moment");
                }
            }
            i.last_act.insert(dev.id.clone(), now);
        }
        let int = |k: &str| b.get(k).and_then(|v| v.as_i64());
        let r = match action {
            "rf_off" => self.post(TC, "/api/rf/disable", json!({})),
            "rf_on" => {
                if !confirmed {
                    return fail(400, "hold the button to confirm");
                }
                let s = match self.get(TC, "/api/status", Duration::from_secs(2)) {
                    Ok(s) => s,
                    Err(e) => return fail(503, format!("T&C generator: {e}")),
                };
                if ptr(&s, "/controller/armed") != Value::Bool(true) {
                    return fail(
                        409,
                        "arm the generator at the desk first; the phone can't arm it",
                    );
                }
                if ptr(&s, "/controller/state").as_str() == Some("fault") {
                    return fail(409, "the generator is in FAULT: clear it at the desk");
                }
                let r = self.post(TC, "/api/rf/enable", json!({}));
                if r.0 < 300 {
                    self.inner.lock().deadman = Some(dev.id.clone());
                }
                r
            }
            "setpoint" => {
                let Some(w) = int("watts") else {
                    return fail(400, "watts missing");
                };
                let max = self
                    .get(TC, "/api/status", Duration::from_secs(2))
                    .ok()
                    .and_then(|s| {
                        s.pointer("/controller/limits/max_forward_w")
                            .and_then(|v| v.as_f64())
                    })
                    .unwrap_or(0.0);
                if w < 0 || w as f64 > max {
                    return fail(
                        409,
                        format!("setpoint must be 0 to {max:.0} W (the generator's safety limit)"),
                    );
                }
                self.post(TC, "/api/setpoint", json!({ "watts": w }))
            }
            "print_pause" => self.post(VPI, "/api/print/pause", json!({})),
            "print_resume" => {
                if !confirmed {
                    return fail(400, "confirm to resume");
                }
                self.post(VPI, "/api/print/resume", json!({}))
            }
            "print_abort" => {
                if !confirmed {
                    return fail(400, "confirm to abort");
                }
                self.post(VPI, "/api/print/abort", json!({}))
            }
            "spit" => {
                let n = int("count").unwrap_or(200);
                if !(1..=5000).contains(&n) {
                    return fail(400, "count must be 1 to 5000");
                }
                // Never parks (the phone moves no axis) and never uses the by-eye override.
                self.post(VPI, "/api/meteor/spit", json!({ "count": n, "park": false, "confirm_during_print": confirmed, "operator_confirms_position": false }))
            }
            "clean" => {
                let secs = b.get("duration_s").and_then(|v| v.as_f64()).unwrap_or(5.0);
                if !(0.5..=30.0).contains(&secs) {
                    return fail(400, "clean time must be 0.5 to 30 s");
                }
                let base = self
                    .get(VPI, "/api/meteor/telemetry", Duration::from_secs(2))
                    .ok()
                    .and_then(|t| t.get("base_freq_hz").and_then(|v| v.as_i64()))
                    .unwrap_or(9000);
                self.post(VPI, "/api/meteor/clean", json!({ "duration_s": secs, "freq_hz": base, "park": false, "confirm_during_print": confirmed, "operator_confirms_position": false }))
            }
            "clean_cancel" => self.post(VPI, "/api/meteor/clean/cancel", json!({})),
            "flir_record_start" => {
                let name: String = b
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim()
                    .chars()
                    .take(80)
                    .collect();
                let name = if name.is_empty() {
                    format!("phone {}", chrono::Local::now().format("%Y-%m-%d %H%M"))
                } else {
                    name
                };
                self.post(FLIR, "/api/recording/start", json!({ "name": name }))
            }
            "flir_record_stop" => self.post(FLIR, "/api/recording/stop", json!({})),
            "flir_mark" => {
                let name: String = b
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("mark")
                    .trim()
                    .chars()
                    .take(60)
                    .collect();
                self.post(FLIR, "/api/recording/event", json!({ "name": if name.is_empty() { "mark".into() } else { name }, "note": format!("from {}", dev.name) }))
            }
            _ => return fail(404, "unknown action"),
        };
        log(&format!(
            "\"{}\": {action}{} -> {}",
            dev.name,
            match action {
                "setpoint" => format!(" {} W", int("watts").unwrap_or(0)),
                "spit" => format!(" x{}", int("count").unwrap_or(200)),
                _ => String::new(),
            },
            if r.0 < 300 {
                "ok".to_string()
            } else {
                r.1.get("error")
                    .and_then(|e| e.as_str())
                    .unwrap_or("failed")
                    .to_string()
            }
        ));
        r
    }
}

fn expire_grant(i: &mut Inner) {
    if i.grant
        .as_ref()
        .map(|g| g.until <= Instant::now())
        .unwrap_or(false)
    {
        i.grant = None;
        log("phone control time ran out");
    }
}

fn label(tool: &str) -> &'static str {
    match tool {
        TC => "T&C generator",
        VPI => "Printerface",
        FLIR => "FLIR",
        _ => "tool",
    }
}

fn respond(req: tiny_http::Request, code: u16, ct: &str, body: String) {
    let h = |k: &str, v: &str| tiny_http::Header::from_bytes(k.as_bytes(), v.as_bytes()).unwrap();
    let mut r = tiny_http::Response::from_string(body)
        .with_status_code(code)
        .with_header(h("Content-Type", ct))
        .with_header(h("Cache-Control", "no-store"))
        .with_header(h("X-Content-Type-Options", "nosniff"))
        .with_header(h("Referrer-Policy", "no-referrer"))
        .with_header(h("X-Frame-Options", "DENY"));
    if ct.starts_with("text/html") {
        r = r.with_header(h(
            "Content-Security-Policy",
            "default-src 'self'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self'; frame-ancestors 'none'",
        ));
    }
    let _ = req.respond(r);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, Ipv6Addr};

    /// A fake tool operator: records every call, answers `/api/status` with `status`.
    fn fake_tool(status: Value) -> (u16, Arc<Mutex<Vec<String>>>) {
        let s = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let port = s.server_addr().to_ip().unwrap().port();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let c2 = calls.clone();
        let status = Arc::new(Mutex::new(status));
        std::thread::spawn(move || {
            for mut req in s.incoming_requests() {
                let mut body = String::new();
                let _ = req.as_reader().read_to_string(&mut body);
                c2.lock()
                    .push(format!("{} {} {}", req.method(), req.url(), body));
                let out = if req.url() == "/api/status" {
                    status.lock().to_string()
                } else {
                    "{}".into()
                };
                let _ = req.respond(tiny_http::Response::from_string(out));
            }
        });
        (port, calls)
    }

    fn setup() -> (Arc<Companion>, String, String) {
        let dir = std::env::temp_dir().join(format!("rfam-companion-test-{}", random_hex(4)));
        std::fs::create_dir_all(&dir).unwrap();
        std::env::set_var("RFAM_SUITE_HOME", &dir);
        let c = Companion::with_store(dir.join("companion.json"));
        let code = c.start_pairing().code;
        let (st, v) = c.api(
            "POST",
            "/api/pair",
            None,
            json!({"code": code, "name": "Test phone"})
                .to_string()
                .as_bytes(),
        );
        assert_eq!(st, 200);
        (
            c,
            v["token"].as_str().unwrap().to_string(),
            v["id"].as_str().unwrap().to_string(),
        )
    }

    fn act(c: &Companion, tok: &str, b: Value) -> Reply {
        std::thread::sleep(Duration::from_millis(420)); // stay under the action rate limit
        c.api("POST", "/api/act", Some(tok), b.to_string().as_bytes())
    }

    /// Serve the phone app against tools already running on their usual ports, for a hands-on
    /// check: `RFAM_COMPANION_SECS=600 cargo test serve_for_manual_check -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn serve_for_manual_check() {
        let c = Companion::with_store(std::env::temp_dir().join("rfam-companion-manual.json"));
        c.set_ports(HashMap::from([
            (TC.into(), 8010),
            (VPI.into(), 8020),
            (FLIR.into(), 8000),
        ]));
        c.configure(true, DEFAULT_PORT, false, DEFAULT_DEADMAN_S, None);
        let p = c.start_pairing();
        println!("PAIR {}", p.code);
        let secs: u64 = std::env::var("RFAM_COMPANION_SECS")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(60);
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_secs(secs) {
            // Give control to every phone that pairs, so the controls can be tried.
            let ids: Vec<String> = c
                .inner
                .lock()
                .devices
                .iter()
                .map(|d| d.id.clone())
                .collect();
            if let Some(id) = ids.last() {
                if c.status().grant.is_none() && std::path::Path::new("/tmp/rfam-grant").exists() {
                    c.grant(id, 30).unwrap();
                }
            }
            std::thread::sleep(Duration::from_millis(300));
        }
    }

    #[test]
    fn lab_network_only() {
        let own = Some(IpAddr::V4(Ipv4Addr::new(128, 61, 20, 5)));
        assert!(lan_ok(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 9)), own));
        assert!(lan_ok(IpAddr::V4(Ipv4Addr::new(100, 101, 2, 3)), own)); // Tailscale
        assert!(lan_ok(IpAddr::V4(Ipv4Addr::new(128, 61, 99, 7)), own)); // same campus /16
        assert!(!lan_ok(IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8)), own));
        assert!(!lan_ok(IpAddr::V4(Ipv4Addr::new(100, 1, 2, 3)), own));
        assert!(lan_ok(
            IpAddr::V6(Ipv4Addr::new(10, 0, 0, 2).to_ipv6_mapped()),
            own
        ));
        assert!(!lan_ok(
            IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 1)),
            own
        ));
    }

    #[test]
    fn pairing_is_one_time_and_tokens_work() {
        let (c, tok, _) = setup();
        assert_eq!(c.api("GET", "/api/state", Some("nope"), b"").0, 401);
        assert_eq!(c.api("GET", "/api/state", None, b"").0, 401);
        let (st, v) = c.api("GET", "/api/state", Some(&tok), b"");
        assert_eq!(st, 200);
        assert_eq!(v["me"]["name"], "Test phone");
        assert_eq!(v["control"]["mine"], false);
        // The code was used up.
        assert_eq!(
            c.api("POST", "/api/pair", None, br#"{"code":"000000"}"#).0,
            403
        );
        // Wrong codes cancel the pairing after a few tries.
        let code = c.start_pairing().code;
        let wrong = if code == "111111" { "222222" } else { "111111" };
        for _ in 0..PAIR_TRIES {
            assert_eq!(
                c.api(
                    "POST",
                    "/api/pair",
                    None,
                    json!({"code": wrong}).to_string().as_bytes()
                )
                .0,
                403
            );
        }
        assert_eq!(
            c.api(
                "POST",
                "/api/pair",
                None,
                json!({"code": code}).to_string().as_bytes()
            )
            .0,
            403
        );
        // The token is only stored hashed.
        let saved = std::fs::read_to_string(&c.store).unwrap();
        assert!(!saved.contains(&tok));
    }

    #[test]
    fn monitor_mode_can_stop_but_not_start() {
        let (c, tok, id) = setup();
        let (tc, tc_calls) = fake_tool(
            json!({"controller": {"armed": true, "state": "connected", "telemetry": {"rf_on": false}, "limits": {"max_forward_w": 300}}}),
        );
        let (vpi, vpi_calls) = fake_tool(json!({}));
        c.set_ports(HashMap::from([(TC.into(), tc), (VPI.into(), vpi)]));
        // No control: RF on and pause are refused before reaching the tools.
        assert_eq!(
            act(&c, &tok, json!({"action": "rf_on", "confirm": true})).0,
            403
        );
        assert_eq!(act(&c, &tok, json!({"action": "print_pause"})).0, 403);
        assert!(!tc_calls.lock().iter().any(|l| l.contains("/api/rf/enable")));
        // STOP and RF off always work.
        assert_eq!(
            c.api("POST", "/api/stop", Some(&tok), br#"{"scope":"all"}"#)
                .0,
            200
        );
        assert!(tc_calls
            .lock()
            .iter()
            .any(|l| l.starts_with("POST /api/estop")));
        assert!(vpi_calls
            .lock()
            .iter()
            .any(|l| l.starts_with("POST /api/estop")));
        assert_eq!(act(&c, &tok, json!({"action": "rf_off"})).0, 200);
        // With a grant from the desk, RF on goes through (with the hold confirm) and arms the dead-man.
        c.grant(&id, 30).unwrap();
        assert_eq!(act(&c, &tok, json!({"action": "rf_on"})).0, 400);
        assert_eq!(
            act(&c, &tok, json!({"action": "rf_on", "confirm": true})).0,
            200
        );
        assert!(tc_calls.lock().iter().any(|l| l.contains("/api/rf/enable")));
        assert!(c.status().deadman.is_some());
        // Setpoints stay inside the generator's own limit.
        assert_eq!(
            act(&c, &tok, json!({"action": "setpoint", "watts": 900})).0,
            409
        );
        assert_eq!(
            act(&c, &tok, json!({"action": "setpoint", "watts": 120})).0,
            200
        );
        assert!(tc_calls
            .lock()
            .iter()
            .any(|l| l.contains("/api/setpoint") && l.contains("120")));
        // Spit never parks or uses the by-eye override.
        assert_eq!(act(&c, &tok, json!({"action": "spit", "count": 50})).0, 200);
        let spit = vpi_calls
            .lock()
            .iter()
            .find(|l| l.contains("/api/meteor/spit"))
            .cloned()
            .unwrap();
        assert!(
            spit.contains("\"park\":false")
                && spit.contains("\"operator_confirms_position\":false")
        );
        c.end_grant();
        assert_eq!(
            act(&c, &tok, json!({"action": "setpoint", "watts": 100})).0,
            403
        );
    }

    #[test]
    fn rf_on_needs_desk_arm() {
        let (c, tok, id) = setup();
        let (tc, calls) = fake_tool(
            json!({"controller": {"armed": false, "state": "connected", "telemetry": {"rf_on": false}}}),
        );
        c.set_ports(HashMap::from([(TC.into(), tc)]));
        c.grant(&id, 10).unwrap();
        let (st, v) = act(&c, &tok, json!({"action": "rf_on", "confirm": true}));
        assert_eq!(st, 409, "{v}");
        assert!(!calls.lock().iter().any(|l| l.contains("/api/rf/enable")));
    }

    #[test]
    fn deadman_turns_rf_off_when_the_phone_goes_quiet() {
        let (c, tok, id) = setup();
        let (tc, calls) = fake_tool(
            json!({"controller": {"armed": true, "state": "connected", "telemetry": {"rf_on": true}}}),
        );
        c.set_ports(HashMap::from([(TC.into(), tc)]));
        c.configure(false, DEFAULT_PORT, false, 5, None);
        c.grant(&id, 10).unwrap();
        assert_eq!(
            act(&c, &tok, json!({"action": "rf_on", "confirm": true})).0,
            200
        );
        // Pretend the phone was last seen long ago.
        c.inner
            .lock()
            .seen
            .insert(id.clone(), Instant::now() - Duration::from_secs(30));
        c.watch();
        assert!(calls
            .lock()
            .iter()
            .any(|l| l.starts_with("POST /api/rf/disable")));
        assert!(c.status().deadman.is_none());
    }

    #[test]
    fn stop_reports_a_tool_that_is_not_running_as_nothing_to_stop() {
        let (c, tok, _) = setup();
        c.set_ports(HashMap::from([(TC.into(), 1u16), (VPI.into(), 2u16)]));
        let (st, v) = c.api("POST", "/api/stop", Some(&tok), br#"{"scope":"all"}"#);
        assert_eq!(st, 200, "{v}");
        assert_eq!(v["parts"]["rf"]["not_running"], true);
    }
}
