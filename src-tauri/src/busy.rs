//! Health and "is it safe to stop?" checks against a running tool's own HTTP API.

use crate::model::{BusyCheck, Tool};
use serde_json::Value;
use std::collections::HashMap;
use std::time::Duration;

fn client(timeout: Duration) -> Option<reqwest::blocking::Client> {
    reqwest::blocking::Client::builder()
        .timeout(timeout)
        .no_proxy()
        .build()
        .ok()
}

pub fn base_url(port: u16) -> String {
    format!("http://127.0.0.1:{port}")
}

/// True when the tool answers its health path with a success status.
pub fn healthy(tool: &Tool) -> bool {
    let Some(run) = &tool.run else { return false };
    let Some(c) = client(Duration::from_millis(1500)) else {
        return false;
    };
    c.get(format!("{}{}", base_url(run.port), run.health))
        .send()
        .map(|r| r.status().is_success())
        .unwrap_or(false)
}

/// Is anything listening on the port at all (even a program that is not this tool)?
pub fn port_in_use(port: u16) -> bool {
    std::net::TcpStream::connect_timeout(
        &std::net::SocketAddr::from(([127, 0, 0, 1], port)),
        Duration::from_millis(300),
    )
    .is_ok()
}

/// Every value found at a dotted path; `[]` walks all elements of an array.
pub fn values_at<'a>(v: &'a Value, path: &str) -> Vec<&'a Value> {
    let mut cur = vec![v];
    for part in path.split('.').filter(|p| !p.is_empty()) {
        let (key, each) = match part.strip_suffix("[]") {
            Some(k) => (k, true),
            None => (part, false),
        };
        let mut next = Vec::new();
        for c in cur {
            let child = if key.is_empty() { Some(c) } else { c.get(key) };
            if let Some(child) = child {
                if each {
                    if let Some(arr) = child.as_array() {
                        next.extend(arr.iter());
                    }
                } else {
                    next.push(child);
                }
            }
        }
        cur = next;
    }
    cur
}

fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().map(|f| f != 0.0).unwrap_or(false),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

pub fn check_matches(check: &BusyCheck, doc: &Value) -> bool {
    values_at(doc, &check.path)
        .into_iter()
        .any(|v| (check.truthy && truthy(v)) || check.any_of.iter().any(|want| want == v))
}

/// Reasons the tool should not be stopped right now (empty = safe). A tool that cannot be
/// asked is reported busy too: stopping blind could drop a print or a recording.
pub fn busy_reasons(tool: &Tool) -> Vec<String> {
    let Some(run) = &tool.run else { return vec![] };
    if tool.busy.is_empty() {
        return vec![];
    }
    let Some(c) = client(Duration::from_secs(5)) else {
        return vec!["could not check whether it is busy".into()];
    };
    let mut docs: HashMap<&str, Option<Value>> = HashMap::new();
    let mut out = Vec::new();
    for check in &tool.busy {
        let doc = docs.entry(check.url.as_str()).or_insert_with(|| {
            c.get(format!("{}{}", base_url(run.port), check.url))
                .send()
                .ok()
                .filter(|r| r.status().is_success())
                .and_then(|r| r.json::<Value>().ok())
        });
        match doc {
            Some(d) => {
                if check_matches(check, d) && !out.contains(&check.label) {
                    out.push(check.label.clone());
                }
            }
            None => {
                let msg = format!("could not read {} to check whether it is busy", check.url);
                if !out.contains(&msg) {
                    out.push(msg);
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn chk(path: &str, any_of: Vec<Value>, truthy: bool) -> BusyCheck {
        BusyCheck {
            url: "/x".into(),
            path: path.into(),
            any_of,
            truthy,
            label: "busy".into(),
        }
    }

    #[test]
    fn printer_status_rules() {
        let idle = json!({"print": {"state": "idle", "macro": null}, "controller": {"heater": {"on": false}, "homing": false}, "recording": {"active": false}});
        let printing = json!({"print": {"state": "running", "macro": null}, "controller": {"heater": {"on": true}}});
        let c = chk(
            "print.state",
            vec![json!("running"), json!("paused")],
            false,
        );
        assert!(!check_matches(&c, &idle));
        assert!(check_matches(&c, &printing));
        let h = chk("controller.heater.on", vec![], true);
        assert!(!check_matches(&h, &idle));
        assert!(check_matches(&h, &printing));
        let m = chk("print.macro", vec![], true);
        assert!(!check_matches(&m, &idle));
    }

    #[test]
    fn heatr_job_list() {
        let jobs = json!([{"status": "completed"}, {"status": "queued"}]);
        let c = chk("[].status", vec![json!("running"), json!("queued")], false);
        assert!(check_matches(&c, &jobs));
        let done = json!([{"status": "completed"}]);
        assert!(!check_matches(&c, &done));
        assert!(!check_matches(&c, &json!([])));
    }
}
