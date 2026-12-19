//! The three ways LocalAPI keeps a live session with an agent.

use crate::backend::{Driver, Proc, TurnInput, TurnResult};
use crate::config::{DriverKind, EndpointConfig, SessionMode};
use crate::protocol::{openai_tool_calls, ChatRequest, Role, ToolCall};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

/// Start a driver for an endpoint. `attach_history` is true for the first
/// session an endpoint opens, which may continue or resume the agent's own history.
pub fn make_driver(cfg: &EndpointConfig, attach_history: bool) -> Result<Box<dyn Driver>, String> {
    match cfg.driver {
        DriverKind::ClaudeStream => Ok(Box::new(ClaudeStream::start(cfg, attach_history)?)),
        DriverKind::Acp => Ok(Box::new(Acp::start(cfg, attach_history)?)),
        DriverKind::OpenAiUpstream => Ok(Box::new(Upstream::new(cfg))),
    }
}

// ------------------------------------------------------------ Claude stream

/// One long-lived `claude -p --input-format stream-json --output-format stream-json`
/// process. Every message of a conversation goes into the same process, so the
/// session keeps its context, memory files, skills and appears in the agent's history.
pub struct ClaudeStream {
    proc: Proc,
    session: Option<String>,
    timeout: Duration,
}

impl ClaudeStream {
    pub fn start(cfg: &EndpointConfig, attach_history: bool) -> Result<ClaudeStream, String> {
        let mut extra = vec![];
        if attach_history {
            match cfg.session_mode {
                SessionMode::ContinueLast => extra.push("--continue".to_string()),
                SessionMode::Resume if !cfg.resume_id.trim().is_empty() => {
                    extra.push("--resume".into());
                    extra.push(cfg.resume_id.trim().into());
                }
                _ => {}
            }
        }
        let proc = Proc::spawn(cfg, &extra)?;
        Ok(ClaudeStream { proc, session: None, timeout: Duration::from_secs(cfg.timeout_secs.max(5)) })
    }
}

fn text_blocks(content: &Value) -> Vec<String> {
    match content {
        Value::String(s) => vec![s.clone()],
        Value::Array(a) => a
            .iter()
            .filter(|b| b.get("type").and_then(|t| t.as_str()) == Some("text"))
            .filter_map(|b| b.get("text").and_then(|t| t.as_str()).map(String::from))
            .collect(),
        _ => vec![],
    }
}

impl Driver for ClaudeStream {
    fn turn(&mut self, input: &TurnInput, on_delta: &mut dyn FnMut(&str)) -> Result<TurnResult, String> {
        let msg = json!({
            "type": "user",
            "message": { "role": "user", "content": [ { "type": "text", "text": input.prompt } ] }
        });
        self.proc.write_line(&msg.to_string())?;
        let deadline = Instant::now() + self.timeout;
        let mut parts: Vec<String> = vec![];
        loop {
            let line = self.proc.next_line(deadline)?;
            let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
            if let Some(s) = v.get("session_id").and_then(|s| s.as_str()) {
                self.session = Some(s.to_string());
            }
            match v.get("type").and_then(|t| t.as_str()) {
                Some("assistant") => {
                    let content = v.get("message").and_then(|m| m.get("content")).cloned().unwrap_or(Value::Null);
                    for t in text_blocks(&content) {
                        if t.is_empty() {
                            continue;
                        }
                        if !parts.is_empty() {
                            on_delta("\n\n");
                        }
                        on_delta(&t);
                        parts.push(t);
                    }
                }
                Some("result") => {
                    if v.get("is_error").and_then(|e| e.as_bool()) == Some(true) {
                        let r = v.get("result").and_then(|r| r.as_str()).unwrap_or("error");
                        return Err(format!("The agent reported an error: {r}"));
                    }
                    let mut text = parts.join("\n\n");
                    if text.trim().is_empty() {
                        text = v.get("result").and_then(|r| r.as_str()).unwrap_or("").to_string();
                        if !text.is_empty() {
                            on_delta(&text);
                        }
                    }
                    let usage = v.get("usage");
                    let it = usage.and_then(|u| u.get("input_tokens")).and_then(|x| x.as_u64());
                    let ot = usage.and_then(|u| u.get("output_tokens")).and_then(|x| x.as_u64());
                    return Ok(TurnResult { text, input_tokens: it, output_tokens: ot, native_tool_calls: vec![] });
                }
                _ => {}
            }
        }
    }

    fn alive(&mut self) -> bool {
        self.proc.alive()
    }

    fn session_id(&self) -> Option<String> {
        self.session.clone()
    }
}

// ---------------------------------------------------------------------- ACP

/// Agent Client Protocol: JSON-RPC 2.0 over the agent's stdin/stdout. Used by
/// Gemini CLI, Qwen Code, OpenCode, Copilot CLI and the codex-acp adapter.
pub struct Acp {
    proc: Proc,
    next_id: u64,
    session: String,
    timeout: Duration,
}

impl Acp {
    pub fn start(cfg: &EndpointConfig, attach_history: bool) -> Result<Acp, String> {
        let proc = Proc::spawn(cfg, &[])?;
        let mut a = Acp { proc, next_id: 1, session: String::new(), timeout: Duration::from_secs(cfg.timeout_secs.max(5)) };
        let init = a.call(
            "initialize",
            json!({
                "protocolVersion": 1,
                "clientCapabilities": { "fs": { "readTextFile": false, "writeTextFile": false }, "terminal": false }
            }),
            Duration::from_secs(60),
            &mut |_| {},
        )?;
        let can_load = init
            .get("agentCapabilities")
            .and_then(|c| c.get("loadSession"))
            .and_then(|b| b.as_bool())
            .unwrap_or(false);
        let cwd = if cfg.workdir.trim().is_empty() {
            dirs::home_dir().map(|p| p.display().to_string()).unwrap_or_else(|| ".".into())
        } else {
            cfg.workdir.trim().to_string()
        };
        if attach_history && cfg.session_mode == SessionMode::Resume && can_load && !cfg.resume_id.trim().is_empty() {
            let id = cfg.resume_id.trim().to_string();
            a.call(
                "session/load",
                json!({ "sessionId": id, "cwd": cwd, "mcpServers": [] }),
                Duration::from_secs(120),
                &mut |_| {},
            )?;
            a.session = id;
        } else {
            let r = a.call("session/new", json!({ "cwd": cwd, "mcpServers": [] }), Duration::from_secs(120), &mut |_| {})?;
            a.session = r
                .get("sessionId")
                .and_then(|s| s.as_str())
                .ok_or("The agent did not return a session id")?
                .to_string();
        }
        Ok(a)
    }

    /// Send a request and pump messages until its response arrives.
    fn call(&mut self, method: &str, params: Value, timeout: Duration, on_delta: &mut dyn FnMut(&str)) -> Result<Value, String> {
        let id = self.next_id;
        self.next_id += 1;
        let req = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        self.proc.write_line(&req.to_string())?;
        let deadline = Instant::now() + timeout;
        loop {
            let line = self.proc.next_line(deadline)?;
            let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
            let has_method = v.get("method").and_then(|m| m.as_str());
            match (v.get("id"), has_method) {
                // A request from the agent.
                (Some(rid), Some(m)) => {
                    let reply = self.answer_agent(m, v.get("params").unwrap_or(&Value::Null));
                    let msg = match reply {
                        Ok(result) => json!({ "jsonrpc": "2.0", "id": rid, "result": result }),
                        Err((code, message)) => json!({ "jsonrpc": "2.0", "id": rid, "error": { "code": code, "message": message } }),
                    };
                    self.proc.write_line(&msg.to_string())?;
                }
                // A notification.
                (None, Some("session/update")) => {
                    let upd = v.get("params").and_then(|p| p.get("update")).cloned().unwrap_or(Value::Null);
                    if upd.get("sessionUpdate").and_then(|s| s.as_str()) == Some("agent_message_chunk") {
                        let c = upd.get("content").cloned().unwrap_or(Value::Null);
                        if let Some(t) = c.get("text").and_then(|t| t.as_str()) {
                            on_delta(t);
                        }
                    }
                }
                (None, Some(_)) => {}
                // Our response.
                (Some(rid), None) if rid.as_u64() == Some(id) => {
                    if let Some(e) = v.get("error") {
                        let m = e.get("message").and_then(|m| m.as_str()).unwrap_or("error");
                        return Err(format!("The agent refused `{method}`: {m}"));
                    }
                    return Ok(v.get("result").cloned().unwrap_or(Value::Null));
                }
                _ => {}
            }
        }
    }

    fn answer_agent(&self, method: &str, params: &Value) -> Result<Value, (i64, String)> {
        match method {
            "session/request_permission" => {
                let opts = params.get("options").and_then(|o| o.as_array()).cloned().unwrap_or_default();
                let pick = opts
                    .iter()
                    .find(|o| o.get("kind").and_then(|k| k.as_str()) == Some("allow_once"))
                    .or_else(|| opts.iter().find(|o| o.get("kind").and_then(|k| k.as_str()) == Some("allow_always")))
                    .or_else(|| opts.first());
                match pick.and_then(|o| o.get("optionId")).and_then(|i| i.as_str()) {
                    Some(id) => Ok(json!({ "outcome": { "outcome": "selected", "optionId": id } })),
                    None => Ok(json!({ "outcome": { "outcome": "cancelled" } })),
                }
            }
            _ => Err((-32601, format!("LocalAPI does not provide {method}"))),
        }
    }
}

impl Driver for Acp {
    fn turn(&mut self, input: &TurnInput, on_delta: &mut dyn FnMut(&str)) -> Result<TurnResult, String> {
        let mut text = String::new();
        let session = self.session.clone();
        let timeout = self.timeout;
        let r = self.call(
            "session/prompt",
            json!({ "sessionId": session, "prompt": [ { "type": "text", "text": input.prompt } ] }),
            timeout,
            &mut |d| {
                text.push_str(d);
                on_delta(d);
            },
        )?;
        if r.get("stopReason").and_then(|s| s.as_str()) == Some("refusal") && text.is_empty() {
            return Err("The agent refused to answer".into());
        }
        Ok(TurnResult { text, ..Default::default() })
    }

    fn alive(&mut self) -> bool {
        self.proc.alive()
    }

    fn session_id(&self) -> Option<String> {
        Some(self.session.clone())
    }
}

// ----------------------------------------------------------------- Upstream

/// A local OpenAI-compatible model server (Ollama, LM Studio, llama.cpp...).
pub struct Upstream {
    base: String,
    model: String,
    key: Option<String>,
    timeout: Duration,
}

impl Upstream {
    pub fn new(cfg: &EndpointConfig) -> Upstream {
        let key = cfg.env.iter().find(|(k, _)| k == "API_KEY").map(|(_, v)| v.clone());
        Upstream {
            base: cfg.command.trim().trim_end_matches('/').to_string(),
            model: cfg.model.clone(),
            key,
            timeout: Duration::from_secs(cfg.timeout_secs.max(5)),
        }
    }
}

pub fn to_openai_json(req: &ChatRequest, model: &str) -> Value {
    let mut msgs = vec![];
    for m in &req.messages {
        let mut o = json!({
            "role": match m.role { Role::System => "system", Role::User => "user", Role::Assistant => "assistant", Role::Tool => "tool" },
            "content": m.text,
        });
        if !m.tool_calls.is_empty() {
            o["tool_calls"] = openai_tool_calls(&m.tool_calls);
        }
        if let Some(id) = &m.tool_call_id {
            o["tool_call_id"] = json!(id);
        }
        msgs.push(o);
    }
    let mut body = json!({ "model": model, "messages": msgs, "stream": false });
    if !req.tools.is_empty() {
        body["tools"] = Value::Array(
            req.tools
                .iter()
                .map(|t| json!({ "type": "function", "function": { "name": t.name, "description": t.description, "parameters": t.parameters } }))
                .collect(),
        );
    }
    if let Some(m) = req.max_tokens {
        body["max_tokens"] = json!(m);
    }
    body
}

impl Driver for Upstream {
    fn turn(&mut self, input: &TurnInput, on_delta: &mut dyn FnMut(&str)) -> Result<TurnResult, String> {
        let base = if self.base.ends_with("/v1") { self.base.clone() } else { format!("{}/v1", self.base) };
        let url = format!("{base}/chat/completions");
        let body = to_openai_json(input.full, &self.model);
        let auth = self.key.as_ref().map(|k| format!("Bearer {k}"));
        let mut headers: Vec<(&str, &str)> = vec![];
        if let Some(a) = &auth {
            headers.push(("Authorization", a));
        }
        let r = crate::http::post_json(&url, &headers, &body, self.timeout)?;
        if r.status >= 400 {
            return Err(format!("The model server answered {}: {}", r.status, r.text()));
        }
        let v = r.json()?;
        let msg = v
            .get("choices")
            .and_then(|c| c.get(0))
            .and_then(|c| c.get("message"))
            .ok_or("The model server sent no answer")?;
        let text = msg.get("content").and_then(|c| c.as_str()).unwrap_or("").to_string();
        let mut calls = vec![];
        if let Some(tc) = msg.get("tool_calls").and_then(|t| t.as_array()) {
            for c in tc {
                let f = c.get("function").cloned().unwrap_or(Value::Null);
                let args = match f.get("arguments") {
                    Some(Value::String(s)) => serde_json::from_str(s).unwrap_or(json!({})),
                    Some(o) => o.clone(),
                    None => json!({}),
                };
                calls.push(ToolCall {
                    id: c.get("id").and_then(|i| i.as_str()).map(String::from).unwrap_or_else(|| crate::short_id("call_")),
                    name: f.get("name").and_then(|n| n.as_str()).unwrap_or("").to_string(),
                    arguments: args,
                });
            }
        }
        if !text.is_empty() {
            on_delta(&text);
        }
        let usage = v.get("usage");
        Ok(TurnResult {
            text,
            input_tokens: usage.and_then(|u| u.get("prompt_tokens")).and_then(|x| x.as_u64()),
            output_tokens: usage.and_then(|u| u.get("completion_tokens")).and_then(|x| x.as_u64()),
            native_tool_calls: calls,
        })
    }

    fn alive(&mut self) -> bool {
        true
    }

    fn stateless(&self) -> bool {
        true
    }
}
