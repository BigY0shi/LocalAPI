//! One chat format inside, OpenAI and Anthropic formats outside.

use serde_json::{json, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    System,
    User,
    Assistant,
    Tool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToolDef {
    pub name: String,
    pub description: String,
    pub parameters: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Msg {
    pub role: Role,
    pub text: String,
    pub tool_calls: Vec<ToolCall>,
    /// For tool results: which call this answers.
    pub tool_call_id: Option<String>,
    /// For tool results: the tool's name when known.
    pub name: Option<String>,
}

impl Msg {
    pub fn new(role: Role, text: impl Into<String>) -> Msg {
        Msg { role, text: text.into(), tool_calls: vec![], tool_call_id: None, name: None }
    }
    pub fn user(text: impl Into<String>) -> Msg {
        Msg::new(Role::User, text)
    }
    pub fn assistant(text: impl Into<String>) -> Msg {
        Msg::new(Role::Assistant, text)
    }
}

#[derive(Debug, Clone, Default)]
pub struct ChatRequest {
    pub model: String,
    pub messages: Vec<Msg>,
    pub tools: Vec<ToolDef>,
    pub stream: bool,
    pub max_tokens: Option<u64>,
    /// "auto", "none", "required" or a tool name.
    pub tool_choice: Option<String>,
}

impl ChatRequest {
    pub fn system_text(&self) -> String {
        self.messages
            .iter()
            .filter(|m| m.role == Role::System)
            .map(|m| m.text.as_str())
            .collect::<Vec<_>>()
            .join("\n\n")
    }
    pub fn last_user_text(&self) -> String {
        self.messages
            .iter()
            .rev()
            .find(|m| m.role == Role::User)
            .map(|m| m.text.clone())
            .unwrap_or_default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopReason {
    EndTurn,
    ToolUse,
    MaxTokens,
}

#[derive(Debug, Clone)]
pub struct ChatReply {
    pub text: String,
    pub tool_calls: Vec<ToolCall>,
    pub model: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub stop: StopReason,
}

/// Rough token count (about four characters a token) when an agent doesn't say.
pub fn estimate_tokens(s: &str) -> u64 {
    ((s.chars().count() as f64) / 4.0).ceil() as u64
}

fn content_to_text(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        Value::Array(parts) => {
            let mut out = vec![];
            for p in parts {
                match p.get("type").and_then(|t| t.as_str()) {
                    Some("text") | Some("input_text") | Some("output_text") => {
                        out.push(p.get("text").and_then(|t| t.as_str()).unwrap_or("").to_string())
                    }
                    Some("image_url") | Some("image") | Some("input_image") => out.push("[image attached]".into()),
                    Some("tool_result") => out.push(content_to_text(p.get("content").unwrap_or(&Value::Null))),
                    _ => {
                        if let Some(s) = p.as_str() {
                            out.push(s.to_string())
                        } else if let Some(t) = p.get("text").and_then(|t| t.as_str()) {
                            out.push(t.to_string())
                        }
                    }
                }
            }
            out.join("\n")
        }
        other => other.to_string(),
    }
}

fn parse_args(v: Option<&Value>) -> Value {
    match v {
        Some(Value::String(s)) => serde_json::from_str(s).unwrap_or_else(|_| json!({ "input": s })),
        Some(v @ Value::Object(_)) => v.clone(),
        Some(Value::Null) | None => json!({}),
        Some(v) => v.clone(),
    }
}

// ------------------------------------------------------------------ OpenAI

pub fn parse_openai(v: &Value) -> Result<ChatRequest, String> {
    let msgs = v
        .get("messages")
        .and_then(|m| m.as_array())
        .ok_or("`messages` must be a list")?;
    let mut messages = vec![];
    for m in msgs {
        let role = match m.get("role").and_then(|r| r.as_str()).unwrap_or("user") {
            "system" | "developer" => Role::System,
            "assistant" => Role::Assistant,
            "tool" | "function" => Role::Tool,
            _ => Role::User,
        };
        let mut msg = Msg::new(role, content_to_text(m.get("content").unwrap_or(&Value::Null)));
        if let Some(calls) = m.get("tool_calls").and_then(|c| c.as_array()) {
            for c in calls {
                let f = c.get("function").cloned().unwrap_or(Value::Null);
                msg.tool_calls.push(ToolCall {
                    id: c.get("id").and_then(|i| i.as_str()).unwrap_or("").to_string(),
                    name: f.get("name").and_then(|n| n.as_str()).unwrap_or("").to_string(),
                    arguments: parse_args(f.get("arguments")),
                });
            }
        }
        msg.tool_call_id = m.get("tool_call_id").and_then(|i| i.as_str()).map(String::from);
        msg.name = m.get("name").and_then(|i| i.as_str()).map(String::from);
        messages.push(msg);
    }
    let mut tools = vec![];
    if let Some(ts) = v.get("tools").and_then(|t| t.as_array()) {
        for t in ts {
            let f = t.get("function").unwrap_or(t);
            if let Some(name) = f.get("name").and_then(|n| n.as_str()) {
                tools.push(ToolDef {
                    name: name.to_string(),
                    description: f.get("description").and_then(|d| d.as_str()).unwrap_or("").to_string(),
                    parameters: f.get("parameters").cloned().unwrap_or(json!({"type":"object"})),
                });
            }
        }
    }
    let tool_choice = match v.get("tool_choice") {
        Some(Value::String(s)) => Some(s.clone()),
        Some(Value::Object(o)) => o
            .get("function")
            .and_then(|f| f.get("name"))
            .and_then(|n| n.as_str())
            .map(String::from),
        _ => None,
    };
    Ok(ChatRequest {
        model: v.get("model").and_then(|m| m.as_str()).unwrap_or("").to_string(),
        messages,
        tools,
        stream: v.get("stream").and_then(|s| s.as_bool()).unwrap_or(false),
        max_tokens: v
            .get("max_tokens")
            .or_else(|| v.get("max_completion_tokens"))
            .and_then(|m| m.as_u64()),
        tool_choice,
    })
}

pub fn openai_tool_calls(calls: &[ToolCall]) -> Value {
    Value::Array(
        calls
            .iter()
            .map(|c| {
                json!({
                    "id": c.id,
                    "type": "function",
                    "function": { "name": c.name, "arguments": c.arguments.to_string() }
                })
            })
            .collect(),
    )
}

pub fn openai_response(r: &ChatReply, id: &str) -> Value {
    let mut message = json!({ "role": "assistant", "content": if r.text.is_empty() && !r.tool_calls.is_empty() { Value::Null } else { Value::String(r.text.clone()) } });
    if !r.tool_calls.is_empty() {
        message["tool_calls"] = openai_tool_calls(&r.tool_calls);
    }
    json!({
        "id": id,
        "object": "chat.completion",
        "created": crate::now_secs(),
        "model": r.model,
        "choices": [{
            "index": 0,
            "message": message,
            "finish_reason": match r.stop { StopReason::ToolUse => "tool_calls", StopReason::MaxTokens => "length", StopReason::EndTurn => "stop" }
        }],
        "usage": {
            "prompt_tokens": r.input_tokens,
            "completion_tokens": r.output_tokens,
            "total_tokens": r.input_tokens + r.output_tokens
        }
    })
}

pub fn openai_chunk(id: &str, model: &str, delta: Value, finish: Option<&str>) -> Value {
    json!({
        "id": id,
        "object": "chat.completion.chunk",
        "created": crate::now_secs(),
        "model": model,
        "choices": [{ "index": 0, "delta": delta, "finish_reason": finish }]
    })
}

pub fn openai_error(msg: &str, kind: &str) -> Value {
    json!({ "error": { "message": msg, "type": kind } })
}

// --------------------------------------------------------------- Anthropic

pub fn parse_anthropic(v: &Value) -> Result<ChatRequest, String> {
    let msgs = v
        .get("messages")
        .and_then(|m| m.as_array())
        .ok_or("`messages` must be a list")?;
    let mut messages = vec![];
    match v.get("system") {
        Some(Value::String(s)) if !s.is_empty() => messages.push(Msg::new(Role::System, s.clone())),
        Some(a @ Value::Array(_)) => messages.push(Msg::new(Role::System, content_to_text(a))),
        _ => {}
    }
    for m in msgs {
        let is_assistant = m.get("role").and_then(|r| r.as_str()) == Some("assistant");
        let content = m.get("content").cloned().unwrap_or(Value::Null);
        match &content {
            Value::Array(blocks) => {
                let mut text = vec![];
                let mut calls = vec![];
                for b in blocks {
                    match b.get("type").and_then(|t| t.as_str()) {
                        Some("tool_use") => calls.push(ToolCall {
                            id: b.get("id").and_then(|i| i.as_str()).unwrap_or("").to_string(),
                            name: b.get("name").and_then(|i| i.as_str()).unwrap_or("").to_string(),
                            arguments: b.get("input").cloned().unwrap_or(json!({})),
                        }),
                        Some("tool_result") => {
                            let mut tm = Msg::new(Role::Tool, content_to_text(b.get("content").unwrap_or(&Value::Null)));
                            tm.tool_call_id = b.get("tool_use_id").and_then(|i| i.as_str()).map(String::from);
                            if b.get("is_error").and_then(|e| e.as_bool()) == Some(true) {
                                tm.text = format!("ERROR: {}", tm.text);
                            }
                            messages.push(tm);
                        }
                        Some("thinking") | Some("redacted_thinking") => {}
                        _ => text.push(content_to_text(&Value::Array(vec![b.clone()]))),
                    }
                }
                let text = text.join("\n");
                if is_assistant {
                    let mut am = Msg::assistant(text);
                    am.tool_calls = calls;
                    messages.push(am);
                } else if !text.trim().is_empty() {
                    messages.push(Msg::user(text));
                }
            }
            other => messages.push(Msg::new(if is_assistant { Role::Assistant } else { Role::User }, content_to_text(other))),
        }
    }
    let mut tools = vec![];
    if let Some(ts) = v.get("tools").and_then(|t| t.as_array()) {
        for t in ts {
            if let Some(name) = t.get("name").and_then(|n| n.as_str()) {
                tools.push(ToolDef {
                    name: name.to_string(),
                    description: t.get("description").and_then(|d| d.as_str()).unwrap_or("").to_string(),
                    parameters: t.get("input_schema").cloned().unwrap_or(json!({"type":"object"})),
                });
            }
        }
    }
    let tool_choice = v.get("tool_choice").and_then(|tc| match tc.get("type").and_then(|t| t.as_str()) {
        Some("tool") => tc.get("name").and_then(|n| n.as_str()).map(String::from),
        Some("any") => Some("required".into()),
        Some(other) => Some(other.to_string()),
        None => None,
    });
    Ok(ChatRequest {
        model: v.get("model").and_then(|m| m.as_str()).unwrap_or("").to_string(),
        messages,
        tools,
        stream: v.get("stream").and_then(|s| s.as_bool()).unwrap_or(false),
        max_tokens: v.get("max_tokens").and_then(|m| m.as_u64()),
        tool_choice,
    })
}

pub fn anthropic_content(r: &ChatReply) -> Value {
    let mut blocks = vec![];
    if !r.text.is_empty() || r.tool_calls.is_empty() {
        blocks.push(json!({ "type": "text", "text": r.text }));
    }
    for c in &r.tool_calls {
        blocks.push(json!({ "type": "tool_use", "id": c.id, "name": c.name, "input": c.arguments }));
    }
    Value::Array(blocks)
}

pub fn anthropic_stop(r: &ChatReply) -> &'static str {
    match r.stop {
        StopReason::ToolUse => "tool_use",
        StopReason::MaxTokens => "max_tokens",
        StopReason::EndTurn => "end_turn",
    }
}

pub fn anthropic_response(r: &ChatReply, id: &str) -> Value {
    json!({
        "id": id,
        "type": "message",
        "role": "assistant",
        "model": r.model,
        "content": anthropic_content(r),
        "stop_reason": anthropic_stop(r),
        "stop_sequence": null,
        "usage": { "input_tokens": r.input_tokens, "output_tokens": r.output_tokens }
    })
}

pub fn anthropic_error(msg: &str, kind: &str) -> Value {
    json!({ "type": "error", "error": { "type": kind, "message": msg } })
}
