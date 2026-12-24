//! The HTTP side: OpenAI and Anthropic style endpoints (one per agent, plus
//! Mastermind), the web control panel and its admin API. One port answers both
//! HTTPS and plain HTTP (see `tls`).

use crate::config::{ApiStyle, Config};
use crate::engine::{Backend, ChatOpts, Engine, MmAnswer, MmEvent, MmOutcome};
use crate::http::{read_request, write_response, Request, Response, Sse};
use crate::protocol::{self, ChatReply, ChatRequest, Msg};
use crate::tls::{Conn, Tls};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufReader, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub struct ServerHandle {
    pub addr: SocketAddr,
    /// The certificate HTTPS uses; None when HTTPS is off or could not start.
    pub tls: Option<Arc<Tls>>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl ServerHandle {
    /// The main address: https:// when HTTPS is on.
    pub fn url(&self) -> String {
        if self.tls.is_some() {
            self.https_url()
        } else {
            self.http_url()
        }
    }
    pub fn http_url(&self) -> String {
        format!("http://{}", self.addr)
    }
    pub fn https_url(&self) -> String {
        format!("https://{}", self.addr)
    }
    pub fn stop(mut self) {
        self.shutdown();
    }
    fn shutdown(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for ServerHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

pub fn start(engine: Arc<Engine>, host: &str, port: u16) -> std::io::Result<ServerHandle> {
    let listener = TcpListener::bind((host, port))?;
    listener.set_nonblocking(true)?;
    let addr = listener.local_addr()?;
    let stop = Arc::new(AtomicBool::new(false));
    let stop2 = stop.clone();
    let cfg = engine.config();
    let tls = if cfg.https {
        match Tls::load(&cfg) {
            Ok(t) => Some(Arc::new(t)),
            Err(e) => {
                engine.log("error", "server", &format!("HTTPS is off for now: {e}"));
                None
            }
        }
    } else {
        None
    };
    if tls.is_some() {
        engine.log("info", "server", &format!("Listening on https://{addr} (plain http:// works on the same port)"));
    } else {
        engine.log("info", "server", &format!("Listening on http://{addr}"));
    }
    *engine.https.lock().unwrap() = tls.as_ref().map(|t| t.info());
    let tls2 = tls.clone();
    let thread = std::thread::spawn(move || {
        while !stop2.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((s, peer)) => {
                    let e = engine.clone();
                    let t = tls2.clone();
                    std::thread::spawn(move || {
                        let _ = s.set_nonblocking(false);
                        let _ = s.set_read_timeout(Some(Duration::from_secs(30)));
                        handle(e, s, peer.ip().is_loopback(), t);
                    });
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(15)),
                Err(_) => std::thread::sleep(Duration::from_millis(50)),
            }
        }
    });
    Ok(ServerHandle { addr, tls, stop, thread: Some(thread) })
}

fn handle(engine: Arc<Engine>, tcp: TcpStream, loopback: bool, tls: Option<Arc<Tls>>) {
    let Ok(conn) = Conn::accept(tcp, tls.as_deref()) else { return };
    let mut reader = BufReader::new(conn);
    let req = match read_request(&mut reader, loopback) {
        Ok(Some(r)) => r,
        Ok(None) => return,
        Err(e) => {
            let conn = reader.get_mut();
            // A failed TLS handshake (say, a program that doesn't trust the certificate) gets no reply.
            if !conn.is_tls() || e.kind() != std::io::ErrorKind::InvalidData {
                let _ = write_response(conn, &Response::json(400, &protocol::openai_error(&e.to_string(), "invalid_request_error")));
            }
            conn.close();
            return;
        }
    };
    // One request per connection (`Connection: close`), so nothing is left in the buffer.
    let mut conn = reader.into_inner();
    let _ = conn.tcp().set_read_timeout(None);
    if let Some(resp) = route(&engine, &req, &mut conn) {
        let _ = write_response(&mut conn, &resp);
    }
    // Close for real even if a started agent inherited a copy of the socket.
    conn.close();
}

enum Target {
    One(Arc<Backend>),
    Mastermind,
}

fn err(style: ApiStyle, status: u16, msg: &str) -> Response {
    let kind = match status {
        401 => "authentication_error",
        404 => "not_found_error",
        400 => "invalid_request_error",
        _ => "api_error",
    };
    match style {
        ApiStyle::OpenAI => Response::json(status, &protocol::openai_error(msg, kind)),
        ApiStyle::Anthropic => Response::json(status, &protocol::anthropic_error(msg, kind)),
    }
}

/// Returns None when the response was already streamed.
pub fn route(engine: &Arc<Engine>, req: &Request, stream: &mut (dyn Write + Send)) -> Option<Response> {
    if req.method == "OPTIONS" {
        return Some(Response::text(204, "text/plain", ""));
    }
    let segs: Vec<&str> = req.path.trim_matches('/').split('/').filter(|s| !s.is_empty()).collect();
    let cfg = engine.config();
    match (req.method.as_str(), segs.as_slice()) {
        ("GET", []) | ("GET", ["index.html"]) => Some(Response::text(200, "text/html; charset=utf-8", crate::INDEX_HTML)),
        ("GET", ["health"]) => Some(Response::json(200, &json!({ "ok": true, "app": "LocalAPI", "version": env!("CARGO_PKG_VERSION") }))),
        ("GET", ["v1", "models"]) => Some(models_route(engine, req, None)),
        ("POST", ["v1", "chat", "completions"]) => chat_route(engine, &cfg, req, stream, ApiStyle::OpenAI, None),
        ("POST", ["v1", "messages"]) => chat_route(engine, &cfg, req, stream, ApiStyle::Anthropic, None),
        ("POST", ["v1", "messages", "count_tokens"]) | ("POST", [_, "v1", "messages", "count_tokens"]) => {
            let n = req.json().ok().and_then(|v| protocol::parse_anthropic(&v).ok()).map(|r| {
                r.messages.iter().map(|m| protocol::estimate_tokens(&m.text)).sum::<u64>()
            });
            Some(Response::json(200, &json!({ "input_tokens": n.unwrap_or(0) })))
        }
        ("GET", [id, "v1", "models"]) if *id != "admin" => Some(models_route(engine, req, Some(id))),
        ("POST", [id, "v1", "chat", "completions"]) => chat_route(engine, &cfg, req, stream, ApiStyle::OpenAI, Some(id)),
        ("POST", [id, "v1", "messages"]) => chat_route(engine, &cfg, req, stream, ApiStyle::Anthropic, Some(id)),
        (_, ["admin", "api", rest @ ..]) => Some(admin(engine, &cfg, req, rest)),
        _ => Some(err(ApiStyle::OpenAI, 404, &format!("Nothing at {} {}", req.method, req.path))),
    }
}

/// Who may call: with no API keys made, everyone (Ok(None)); otherwise the key sent must exist
/// (401) and, when `endpoint` is given, open that endpoint (403).
fn auth_api(engine: &Engine, req: &Request, endpoint: Option<&str>) -> Result<Option<crate::config::ApiKey>, (u16, String)> {
    if engine.config().api_keys.is_empty() {
        return Ok(None);
    }
    let Some(k) = req.bearer().and_then(|t| engine.key_for(&t)) else {
        return Err((401, "Missing or wrong API key for LocalAPI".into()));
    };
    if let Some(ep) = endpoint {
        if !k.allows(ep) {
            let what = if ep.eq_ignore_ascii_case(crate::config::MASTERMIND_SCOPE) { "the Mastermind room".to_string() } else { format!("the {ep} endpoint") };
            return Err((403, format!("This API key (\"{}\") isn't allowed to use {what}. Change what it opens in LocalAPI's Settings → API keys.", k.name)));
        }
    }
    Ok(Some(k))
}

fn models_route(engine: &Engine, req: &Request, only: Option<&str>) -> Response {
    match auth_api(engine, req, only) {
        Ok(k) => models(engine, only, k.as_ref()),
        Err((code, msg)) => err(ApiStyle::OpenAI, code, &msg),
    }
}

fn models(engine: &Engine, only: Option<&str>, key: Option<&crate::config::ApiKey>) -> Response {
    let cfg = engine.config();
    let mut data = vec![];
    let allowed = |ep: &str| key.map_or(true, |k| k.allows(ep));
    let want_mm = only.map_or(true, |o| o.eq_ignore_ascii_case("mastermind")) && allowed(crate::config::MASTERMIND_SCOPE);
    for b in engine.backends() {
        if !b.cfg.enabled || only.map_or(false, |o| !o.eq_ignore_ascii_case(&b.cfg.id)) || !allowed(&b.cfg.id) {
            continue;
        }
        data.push(json!({
            "id": b.cfg.model, "object": "model", "created": 0, "owned_by": "localapi",
            "type": "model", "display_name": b.cfg.name, "localapi_endpoint": b.cfg.id
        }));
    }
    if want_mm && cfg.mastermind_enabled {
        data.push(json!({ "id": "mastermind", "object": "model", "created": 0, "owned_by": "localapi", "type": "model", "display_name": "Mastermind (all models)" }));
    }
    Response::json(200, &json!({ "object": "list", "data": data, "has_more": false }))
}

fn chat_route(
    engine: &Arc<Engine>,
    cfg: &Config,
    req: &Request,
    stream: &mut (dyn Write + Send),
    style: ApiStyle,
    endpoint: Option<&str>,
) -> Option<Response> {
    let body = match req.json() {
        Ok(v) => v,
        Err(e) => return Some(err(style, 400, &e)),
    };
    let parsed = match style {
        ApiStyle::OpenAI => protocol::parse_openai(&body),
        ApiStyle::Anthropic => protocol::parse_anthropic(&body),
    };
    let creq = match parsed {
        Ok(r) => r,
        Err(e) => return Some(err(style, 400, &e)),
    };
    // Which agent answers.
    let target = match endpoint {
        Some(id) if id.eq_ignore_ascii_case("mastermind") => Target::Mastermind,
        Some(id) => match engine.backend(id) {
            Some(b) => Target::One(b),
            None => return Some(err(style, 404, &format!("No endpoint called {id}"))),
        },
        None => {
            if creq.model.to_ascii_lowercase().starts_with("mastermind") {
                Target::Mastermind
            } else if let Some(b) = engine.resolve_model(&creq.model) {
                Target::One(b)
            } else {
                let enabled: Vec<_> = engine.backends().into_iter().filter(|b| b.cfg.enabled).collect();
                if enabled.len() == 1 {
                    Target::One(enabled[0].clone())
                } else {
                    let names: Vec<String> = enabled.iter().map(|b| b.cfg.model.clone()).collect();
                    return Some(err(style, 404, &format!("Unknown model `{}`. Use one of: {}, mastermind", creq.model, names.join(", "))));
                }
            }
        }
    };
    let auth_id = match &target {
        Target::One(b) => b.cfg.id.clone(),
        Target::Mastermind => crate::config::MASTERMIND_SCOPE.to_string(),
    };
    let _ = cfg;
    if let Err(r) = auth_api(engine, req, Some(&auth_id)) {
        return Some(err(style, r.0, &r.1));
    }
    let ws = req.header("x-localapi-workspace").unwrap_or("api").to_string();
    let id = match style {
        ApiStyle::OpenAI => crate::short_id("chatcmpl-"),
        ApiStyle::Anthropic => crate::short_id("msg_"),
    };

    if !creq.stream {
        let result = match &target {
            Target::One(b) => engine.chat(b, &creq, &ChatOpts::default(), &mut |_| {}).map(|r| (r, None)),
            Target::Mastermind => engine
                .mastermind(&creq, &ws, &|_| {})
                .map(|o| (Engine::combine(&o, cfg.mastermind_receipts_in_text), Some(o))),
        };
        return Some(match result {
            Ok((reply, outcome)) => {
                let mut v = match style {
                    ApiStyle::OpenAI => protocol::openai_response(&reply, &id),
                    ApiStyle::Anthropic => protocol::anthropic_response(&reply, &id),
                };
                if let Some(o) = outcome {
                    v["localapi"] = outcome_json(&o);
                }
                Response::json(200, &v)
            }
            Err(e) => err(style, 502, &e),
        });
    }

    // Streaming.
    let Ok(sse) = Sse::start(stream) else { return None };
    let model = match &target {
        Target::One(b) => b.cfg.model.clone(),
        Target::Mastermind => "mastermind".into(),
    };
    let out = Mutex::new(StreamOut::new(sse, style, id, model));
    out.lock().unwrap().begin();
    let result = match &target {
        Target::One(b) => {
            let opts = ChatOpts { stream: true, ..Default::default() };
            engine.chat(b, &creq, &opts, &mut |d| out.lock().unwrap().text(d))
        }
        Target::Mastermind => {
            let bufs: Mutex<HashMap<String, (String, String)>> = Mutex::new(HashMap::new());
            let names: HashMap<String, (String, String)> =
                engine.backends().iter().map(|b| (b.cfg.id.clone(), (b.cfg.name.clone(), b.cfg.mention.clone()))).collect();
            let first = AtomicBool::new(true);
            let on = |ev: MmEvent| match ev {
                MmEvent::Started { slot, backend, kind, to } => {
                    let (n, m) = names.get(backend).cloned().unwrap_or_default();
                    let head = if kind == "reply" { format!("**{n}** (@{m}) → @{to}:\n") } else { format!("**{n}** (@{m}):\n") };
                    bufs.lock().unwrap().insert(slot.to_string(), (head, String::new()));
                }
                MmEvent::Delta { slot, text } => {
                    if let Some(b) = bufs.lock().unwrap().get_mut(slot) {
                        b.1.push_str(text);
                    }
                }
                MmEvent::Done { slot, ok } => {
                    if let Some((head, body)) = bufs.lock().unwrap().remove(slot) {
                        let sep = if first.swap(false, Ordering::Relaxed) { "" } else { "\n\n" };
                        let body = if ok { body } else { "(could not answer)".into() };
                        out.lock().unwrap().text(&format!("{sep}{head}{body}"));
                    }
                }
            };
            engine.mastermind(&creq, &ws, &on).map(|o| {
                let mut tail = String::new();
                for n in &o.notices {
                    tail.push_str(&format!("\n\n> {n}"));
                }
                if cfg.mastermind_receipts_in_text {
                    let lines: Vec<String> = o.answers.iter().filter_map(|a| a.receipt.as_ref()).map(|r| format!("- {}", r.line())).collect();
                    if !lines.is_empty() {
                        tail.push_str(&format!("\n\n---\nReceipts:\n{}", lines.join("\n")));
                    }
                }
                if !tail.is_empty() {
                    out.lock().unwrap().text(&tail);
                }
                let mut r = Engine::combine(&o, false);
                r.text.clear();
                r
            })
        }
    };
    let mut o = out.lock().unwrap();
    match result {
        Ok(r) => o.finish(&r),
        Err(e) => o.error(&e),
    }
    None
}

/// Writes one answer as OpenAI chunks or Anthropic events.
struct StreamOut<'a> {
    sse: Sse<'a>,
    style: ApiStyle,
    id: String,
    model: String,
    text_open: bool,
    out_chars: usize,
}

impl<'a> StreamOut<'a> {
    fn new(sse: Sse<'a>, style: ApiStyle, id: String, model: String) -> Self {
        StreamOut { sse, style, id, model, text_open: false, out_chars: 0 }
    }

    fn begin(&mut self) {
        match self.style {
            ApiStyle::OpenAI => {
                let c = protocol::openai_chunk(&self.id, &self.model, json!({ "role": "assistant", "content": "" }), None);
                self.sse.json(None, &c);
            }
            ApiStyle::Anthropic => {
                let m = json!({ "type": "message_start", "message": {
                    "id": self.id, "type": "message", "role": "assistant", "model": self.model, "content": [],
                    "stop_reason": null, "stop_sequence": null, "usage": { "input_tokens": 0, "output_tokens": 0 } } });
                self.sse.json(Some("message_start"), &m);
                self.sse.json(Some("ping"), &json!({ "type": "ping" }));
            }
        }
    }

    fn text(&mut self, t: &str) {
        if t.is_empty() {
            return;
        }
        self.out_chars += t.len();
        match self.style {
            ApiStyle::OpenAI => {
                let c = protocol::openai_chunk(&self.id, &self.model, json!({ "content": t }), None);
                self.sse.json(None, &c);
            }
            ApiStyle::Anthropic => {
                if !self.text_open {
                    self.text_open = true;
                    self.sse.json(Some("content_block_start"), &json!({ "type": "content_block_start", "index": 0, "content_block": { "type": "text", "text": "" } }));
                }
                self.sse.json(Some("content_block_delta"), &json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "text_delta", "text": t } }));
            }
        }
    }

    fn finish(&mut self, r: &ChatReply) {
        match self.style {
            ApiStyle::OpenAI => {
                if !r.tool_calls.is_empty() {
                    let calls: Vec<Value> = r
                        .tool_calls
                        .iter()
                        .enumerate()
                        .map(|(i, c)| json!({ "index": i, "id": c.id, "type": "function", "function": { "name": c.name, "arguments": c.arguments.to_string() } }))
                        .collect();
                    let c = protocol::openai_chunk(&self.id, &self.model, json!({ "tool_calls": calls }), None);
                    self.sse.json(None, &c);
                }
                let fin = if r.tool_calls.is_empty() { "stop" } else { "tool_calls" };
                let mut c = protocol::openai_chunk(&self.id, &self.model, json!({}), Some(fin));
                c["usage"] = json!({ "prompt_tokens": r.input_tokens, "completion_tokens": r.output_tokens, "total_tokens": r.input_tokens + r.output_tokens });
                self.sse.json(None, &c);
                self.sse.send(None, "[DONE]");
            }
            ApiStyle::Anthropic => {
                let mut idx = 0;
                if self.text_open {
                    self.sse.json(Some("content_block_stop"), &json!({ "type": "content_block_stop", "index": 0 }));
                    idx = 1;
                } else if r.tool_calls.is_empty() {
                    self.sse.json(Some("content_block_start"), &json!({ "type": "content_block_start", "index": 0, "content_block": { "type": "text", "text": "" } }));
                    self.sse.json(Some("content_block_stop"), &json!({ "type": "content_block_stop", "index": 0 }));
                    idx = 1;
                }
                for c in &r.tool_calls {
                    self.sse.json(Some("content_block_start"), &json!({ "type": "content_block_start", "index": idx, "content_block": { "type": "tool_use", "id": c.id, "name": c.name, "input": {} } }));
                    self.sse.json(Some("content_block_delta"), &json!({ "type": "content_block_delta", "index": idx, "delta": { "type": "input_json_delta", "partial_json": c.arguments.to_string() } }));
                    self.sse.json(Some("content_block_stop"), &json!({ "type": "content_block_stop", "index": idx }));
                    idx += 1;
                }
                self.sse.json(Some("message_delta"), &json!({ "type": "message_delta", "delta": { "stop_reason": protocol::anthropic_stop(r), "stop_sequence": null }, "usage": { "output_tokens": r.output_tokens } }));
                self.sse.json(Some("message_stop"), &json!({ "type": "message_stop" }));
            }
        }
    }

    fn error(&mut self, e: &str) {
        match self.style {
            ApiStyle::OpenAI => {
                self.sse.json(None, &protocol::openai_error(e, "api_error"));
                self.sse.send(None, "[DONE]");
            }
            ApiStyle::Anthropic => self.sse.json(Some("error"), &protocol::anthropic_error(e, "api_error")),
        }
    }
}

pub fn answer_json(a: &MmAnswer) -> Value {
    json!({
        "slot": a.slot,
        "id": a.id,
        "name": a.name,
        "mention": a.mention,
        "color": a.color,
        "kind": a.kind,
        "to": a.to,
        "ok": a.result.is_ok(),
        "text": match &a.result { Ok(r) => r.text.clone(), Err(e) => e.clone() },
        "tool_calls": match &a.result { Ok(r) => protocol::openai_tool_calls(&r.tool_calls), Err(_) => json!([]) },
        "envelope": a.envelope,
        "record": a.record,
        "receipt": a.receipt,
        "receipt_line": a.receipt.as_ref().map(|r| r.line()),
    })
}

pub fn outcome_json(o: &MmOutcome) -> Value {
    json!({
        "workspace": o.workspace,
        "notices": o.notices,
        "answers": o.answers.iter().map(answer_json).collect::<Vec<_>>(),
    })
}

// ------------------------------------------------------------------- admin

fn admin_ok(cfg: &Config, req: &Request) -> bool {
    if cfg.admin_key_hash.is_empty() {
        return req.peer_loopback;
    }
    let t = req.header("x-admin-token").map(String::from).or_else(|| req.bearer());
    t.is_some_and(|t| crate::keys::admin_matches(&cfg.admin_key_hash, &t))
}

fn proof_from(body: &Value) -> crate::engine::Proof {
    let s = |k: &str| body.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
    crate::engine::Proof { admin_key: s("admin_key"), code: s("code") }
}

fn scope_from(body: &Value) -> Option<Vec<String>> {
    body.get("endpoints").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
}

fn admin(engine: &Arc<Engine>, cfg: &Config, req: &Request, rest: &[&str]) -> Response {
    if !admin_ok(cfg, req) {
        let msg = if cfg.admin_key_hash.is_empty() {
            "The control panel only opens on this computer until you make an admin key in Settings."
        } else {
            "Enter the admin key to open the control panel."
        };
        return Response::json(401, &json!({ "error": msg, "needs_key": !cfg.admin_key_hash.is_empty() }));
    }
    let body = req.json().unwrap_or(Value::Null);
    let ok = |v: Value| Response::json(200, &v);
    let bad = |m: &str| Response::json(400, &json!({ "error": m }));
    let done = |r: Result<(), String>| match r {
        Ok(()) => Response::json(200, &json!({ "ok": true })),
        Err(e) => Response::json(400, &json!({ "error": e })),
    };
    match (req.method.as_str(), rest) {
        ("GET", ["keys"]) => ok(json!({ "keys": engine.keys_hidden() })),
        ("POST", ["keys"]) => {
            let name = body.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let all = body.get("all_endpoints").and_then(|v| v.as_bool()).unwrap_or(false);
            match engine.create_key(name, all, &scope_from(&body).unwrap_or_default()) {
                Ok(k) => ok(json!({ "ok": true, "key": k })),
                Err(e) => bad(&e),
            }
        }
        ("POST", ["keys", id]) => {
            let name = body.get("name").and_then(|v| v.as_str());
            let all = body.get("all_endpoints").and_then(|v| v.as_bool());
            let scope = scope_from(&body);
            done(engine.update_key(id, name, all, scope.as_deref()))
        }
        ("DELETE", ["keys", id]) | ("POST", ["keys", id, "delete"]) => done(engine.delete_key(id)),
        ("POST", ["keys", id, "reveal"]) => match engine.reveal_key(id, &proof_from(&body)) {
            Ok(k) => ok(json!({ "ok": true, "key": k })),
            Err(e) => Response::json(403, &json!({ "error": e, "locked_secs": engine.locked_secs() })),
        },
        ("POST", ["admin-key"]) => match engine.generate_admin_key() {
            Ok(k) => ok(json!({ "ok": true, "admin_key": k, "hint": crate::keys::hint(&k) })),
            Err(e) => bad(&e),
        },
        ("DELETE", ["admin-key"]) | ("POST", ["admin-key", "remove"]) => done(engine.remove_admin_key()),
        ("POST", ["2fa", "start"]) => ok(engine.totp_start()),
        ("POST", ["2fa", "confirm"]) => done(engine.totp_confirm(body.get("code").and_then(|v| v.as_str()).unwrap_or(""))),
        ("POST", ["2fa", "cancel"]) => {
            engine.totp_cancel();
            ok(json!({ "ok": true }))
        }
        ("POST", ["2fa", "off"]) => match engine.totp_off(&proof_from(&body)) {
            Ok(()) => ok(json!({ "ok": true })),
            Err(e) => Response::json(403, &json!({ "error": e })),
        },
        ("GET", ["state"]) => {
            let mut s = engine.state_json();
            s["workspaces"] = json!(engine.workspace_ids());
            ok(s)
        }
        ("POST", ["config"]) => match serde_json::from_value::<Config>(body) {
            Ok(c) => match engine.set_config(c) {
                Ok(()) => ok(json!({ "ok": true })),
                Err(e) => bad(&e),
            },
            Err(e) => bad(&format!("Settings not understood: {e}")),
        },
        ("POST", ["scan"]) => ok(json!({ "scan": engine.rescan() })),
        ("POST", ["endpoints", id, "switch"]) => {
            let enabled = body.get("enabled").and_then(|v| v.as_bool());
            let in_mm = body.get("in_mastermind").and_then(|v| v.as_bool());
            match engine.switch_endpoint(id, enabled, in_mm) {
                Ok(e) => ok(json!({ "ok": true, "endpoint": e })),
                Err(e) => bad(&e),
            }
        }
        ("POST", ["endpoints", id, "restart"]) => ok(json!({ "ok": engine.restart(id) })),
        ("POST", ["endpoints", id, "warm"]) => match engine.warm(id) {
            Ok(()) => ok(json!({ "ok": true })),
            Err(e) => bad(&e),
        },
        ("POST", ["endpoints", id, "test"]) => {
            let Some(b) = engine.backend(id) else { return bad("No such endpoint") };
            let r = ChatRequest { messages: vec![Msg::user("Reply with just the word: pong")], ..Default::default() };
            match engine.chat(&b, &r, &ChatOpts::default(), &mut |_| {}) {
                Ok(rep) => ok(json!({ "ok": true, "text": rep.text, "latency_ms": b.stats.lock().unwrap().last_latency_ms })),
                Err(e) => ok(json!({ "ok": false, "error": e })),
            }
        }
        ("POST", ["import", id]) => {
            let found = engine.scan.lock().unwrap().iter().find(|d| d.id == *id).cloned();
            let Some(d) = found else { return bad("Scan first: that agent was not found") };
            let mut c = engine.config();
            if c.endpoint(id).is_none() {
                c.endpoints.push(d.suggested.clone());
            }
            match engine.set_config(c) {
                Ok(()) => ok(json!({ "ok": true })),
                Err(e) => bad(&e),
            }
        }
        ("POST", ["login", id]) => {
            let found = engine.scan.lock().unwrap().iter().find(|d| d.id == *id).cloned();
            match found {
                Some(d) => match crate::scanner::launch_login(&d) {
                    Ok(()) => ok(json!({ "ok": true, "note": "A sign-in window opened on the computer running LocalAPI." })),
                    Err(e) => bad(&e),
                },
                None => bad("Scan first: that agent was not found"),
            }
        }
        ("POST", ["mastermind"]) => {
            let ws = body.get("workspace").and_then(|w| w.as_str()).unwrap_or("default").to_string();
            let creq = match protocol::parse_openai(&body) {
                Ok(r) => r,
                Err(e) => return bad(&e),
            };
            match engine.mastermind(&creq, &ws, &|_| {}) {
                Ok(o) => ok(outcome_json(&o)),
                Err(e) => bad(&e),
            }
        }
        ("GET", ["workspace"]) => {
            let id = req.query.split('&').find_map(|kv| kv.strip_prefix("id=")).unwrap_or("default");
            ok(serde_json::to_value(engine.workspace(id)).unwrap_or(Value::Null))
        }
        ("POST", ["consent"]) => {
            let ws = body.get("workspace").and_then(|w| w.as_str()).unwrap_or("default");
            let granted = body.get("granted").and_then(|g| g.as_bool()).unwrap_or(false);
            engine.set_consent(ws, granted, if req.peer_loopback { "you (this computer)" } else { "you (web panel)" });
            ok(json!({ "ok": true }))
        }
        ("POST", ["review"]) => {
            let ws = body.get("workspace").and_then(|w| w.as_str()).unwrap_or("default");
            let Some(env) = body.get("envelope").and_then(|w| w.as_str()) else { return bad("Which message?") };
            let reviewer = body.get("reviewer").and_then(|w| w.as_str());
            match engine.review(ws, env, reviewer) {
                Ok(r) => ok(json!({ "ok": true, "record": r })),
                Err(e) => bad(&e),
            }
        }
        ("GET", ["tailscale"]) => ok(json!(crate::tailscale::status(cfg.port, cfg.tailscale_https_port))),
        ("POST", ["tailscale"]) => {
            let on = body.get("on").and_then(|v| v.as_bool()).unwrap_or(false);
            match crate::tailscale::set(on, cfg.port, cfg.tailscale_https_port) {
                Ok(st) => {
                    engine.log("info", "tailscale", if st.serving { &st.note } else { "Sharing over Tailscale switched off" });
                    ok(json!(st))
                }
                Err(e) => {
                    engine.log("warn", "tailscale", &e);
                    bad(&e)
                }
            }
        }
        ("GET", ["certificate"]) => {
            let ca = engine.https.lock().unwrap().as_ref().and_then(|h| h.ca_file.clone());
            match ca.and_then(|p| std::fs::read(p).ok()) {
                Some(pem) => {
                    let mut r = Response::text(200, "application/x-pem-file", pem);
                    r.headers.push(("Content-Disposition".into(), "attachment; filename=\"localapi-ca.pem\"".into()));
                    r
                }
                None => Response::json(404, &json!({ "error": "HTTPS uses your own certificate, or is off" })),
            }
        }
        ("POST", ["certificate", "trust"]) => {
            // Changes what this computer trusts, so only from this computer, and Windows asks first.
            if !req.peer_loopback {
                return Response::json(403, &json!({ "error": "Trust the certificate from the computer running LocalAPI" }));
            }
            let ca = engine.https.lock().unwrap().as_ref().and_then(|h| h.ca_file.clone());
            let Some(ca) = ca else { return bad("HTTPS uses your own certificate, or is off") };
            match crate::tls::trust_on_this_pc(std::path::Path::new(&ca)) {
                Ok(note) => {
                    engine.log("info", "server", &note);
                    ok(json!({ "ok": true, "note": note }))
                }
                Err(e) => bad(&e),
            }
        }
        _ => Response::json(404, &json!({ "error": "Unknown admin call" })),
    }
}
