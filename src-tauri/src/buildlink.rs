//! Tools report their outputs to the tracked build here. Tools started while a build is tracked
//! get RFAM_BUILD_ID, RFAM_BUILD_LINK_URL and RFAM_BUILD_TOKEN, and POST to the URL:
//!
//! `Authorization: Bearer <token>`
//! `{"build":"B-1217-01","step":"simulate|slice|print|sinter|measure","label":"…","path":"/abs",
//!   "source":"rfam-slicer 0.1.11","state":"done|running|failed"}` (state optional)
//!
//! Answers: 200 {"ok":true,"build":{…}}, 401 bad token, 404 unknown build, 422 bad step, state
//! or path. Listens on 127.0.0.1 only; the token is new each time the suite starts.

use crate::builds;
use crate::settings::Settings;
use serde::Deserialize;
use std::io::Read;
use std::sync::OnceLock;

pub const PORTS: std::ops::RangeInclusive<u16> = 8791..=8799;

struct Server {
    port: u16,
    token: String,
}

static SERVER: OnceLock<Server> = OnceLock::new();

#[derive(Deserialize)]
pub struct LinkReq {
    pub build: String,
    pub step: String,
    #[serde(default)]
    pub label: String,
    pub path: String,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub state: Option<String>,
}

/// Env for a tool start: empty when no build is tracked or the server isn't running.
pub fn env_for(settings: &Settings) -> Vec<(String, String)> {
    let (Some(id), Some(srv)) = (settings.current_build.as_ref(), SERVER.get()) else {
        return vec![];
    };
    if builds::load_in(&builds::dir(), id).is_err() {
        return vec![];
    }
    vec![
        ("RFAM_BUILD_ID".into(), id.clone()),
        (
            "RFAM_BUILD_LINK_URL".into(),
            format!("http://127.0.0.1:{}/builds/link", srv.port),
        ),
        ("RFAM_BUILD_TOKEN".into(), srv.token.clone()),
    ]
}

/// Handle one request body; (status, JSON answer, the linked build).
pub fn handle(
    root: &std::path::Path,
    auth: Option<&str>,
    token: &str,
    body: &[u8],
) -> (u16, String, Option<builds::Build>) {
    let err = |code: u16, msg: &str| {
        (
            code,
            serde_json::json!({ "ok": false, "error": msg, "reason": msg }).to_string(),
            None,
        )
    };
    if auth.map(|a| a.trim().strip_prefix("Bearer ").unwrap_or("").trim()) != Some(token) {
        return err(401, "bad token");
    }
    let req: LinkReq = match serde_json::from_slice(body) {
        Ok(r) => r,
        Err(e) => return err(422, &format!("bad JSON: {e}")),
    };
    if builds::load_in(root, &req.build).is_err() {
        return err(404, &format!("no build {}", req.build));
    }
    if !builds::STEPS.contains(&req.step.as_str()) {
        return err(422, &format!("unknown step {}", req.step));
    }
    if !std::path::Path::new(&req.path).is_absolute() {
        return err(422, "path must be absolute");
    }
    match builds::link_in(
        root,
        &req.build,
        &req.step,
        &req.label,
        &req.path,
        Some(req.source.as_deref().unwrap_or("a tool")),
        req.state.as_deref(),
    ) {
        Ok(b) => (
            200,
            serde_json::json!({ "ok": true, "build": b }).to_string(),
            Some(b),
        ),
        Err(e) => err(422, &e.to_string()),
    }
}

fn token() -> String {
    let mut b = [0u8; 24];
    getrandom::getrandom(&mut b).expect("system random source");
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Start listening on the first free port in PORTS. `on_link` runs after each successful link.
pub fn start(on_link: impl Fn(&builds::Build) + Send + 'static) {
    let Some((server, port)) = PORTS.clone().find_map(|p| {
        tiny_http::Server::http(("127.0.0.1", p))
            .ok()
            .map(|s| (s, p))
    }) else {
        eprintln!("build links: no free port in {PORTS:?}");
        return;
    };
    let token = token();
    let _ = SERVER.set(Server {
        port,
        token: token.clone(),
    });
    std::thread::spawn(move || {
        for mut rq in server.incoming_requests() {
            let json = tiny_http::Header::from_bytes("Content-Type", "application/json").unwrap();
            if rq.method() != &tiny_http::Method::Post || rq.url() != "/builds/link" {
                let _ = rq.respond(
                    tiny_http::Response::from_string(r#"{"ok":false,"error":"POST /builds/link"}"#)
                        .with_status_code(404)
                        .with_header(json),
                );
                continue;
            }
            let auth = rq
                .headers()
                .iter()
                .find(|h| h.field.equiv("Authorization"))
                .map(|h| h.value.as_str().to_string());
            let mut body = Vec::new();
            let _ = rq.as_reader().take(1 << 16).read_to_end(&mut body);
            let (code, answer, linked) = handle(&builds::dir(), auth.as_deref(), &token, &body);
            if let Some(b) = linked {
                on_link(&b);
            }
            let _ = rq.respond(
                tiny_http::Response::from_string(answer)
                    .with_status_code(code)
                    .with_header(json),
            );
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_token_build_step_and_path() {
        let root = std::env::temp_dir().join(format!("rfam-buildlink-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let b = builds::create_in(&root, "Cube", None, "").unwrap();
        let run = root.join("run");
        std::fs::create_dir_all(&run).unwrap();
        let body = |build: &str, step: &str, path: &str, state: &str| {
            serde_json::json!({"build":build,"step":step,"label":"Solve","path":path,"source":"rfam-slicer 0.1.11","state":if state.is_empty(){serde_json::Value::Null}else{state.into()}}).to_string()
        };
        let p = run.to_str().unwrap();
        assert_eq!(
            handle(
                &root,
                Some("Bearer nope"),
                "tok",
                body(&b.id, "slice", p, "").as_bytes()
            )
            .0,
            401
        );
        assert_eq!(
            handle(&root, None, "tok", body(&b.id, "slice", p, "").as_bytes()).0,
            401
        );
        assert_eq!(
            handle(
                &root,
                Some("Bearer tok"),
                "tok",
                body("B-0000-01", "slice", p, "").as_bytes()
            )
            .0,
            404
        );
        assert_eq!(
            handle(
                &root,
                Some("Bearer tok"),
                "tok",
                body(&b.id, "bake", p, "").as_bytes()
            )
            .0,
            422
        );
        assert_eq!(
            handle(
                &root,
                Some("Bearer tok"),
                "tok",
                body(&b.id, "slice", "/no/such", "").as_bytes()
            )
            .0,
            422
        );
        assert_eq!(
            handle(
                &root,
                Some("Bearer tok"),
                "tok",
                body(&b.id, "slice", "relative/x", "").as_bytes()
            )
            .0,
            422
        );
        let (code, _, got) = handle(
            &root,
            Some("Bearer tok"),
            "tok",
            body(&b.id, "slice", p, "").as_bytes(),
        );
        assert_eq!(code, 200);
        assert_eq!(
            got.unwrap().steps[0].state,
            "empty",
            "no state: step unchanged"
        );
        let (code, _, got) = handle(
            &root,
            Some("Bearer tok"),
            "tok",
            body(&b.id, "slice", p, "done").as_bytes(),
        );
        assert_eq!(code, 200);
        assert_eq!(got.unwrap().steps[0].state, "done");
        let _ = std::fs::remove_dir_all(&root);
    }
}
