//! A fake AI command-line agent for LocalAPI's automated tests. It speaks the
//! same live-session protocols as the real agents (Claude stream-json and the
//! Agent Client Protocol) and answers predictably:
//!   - "[<name> turn N] <last line>"       echo, counting turns in this process
//!   - "CALL_TOOL:<name>"                    answers with a <tool_call> block
//!   - "[Tool result"                        reports the tool result back
//!   - "Answer ONLY with JSON"               a review verdict as JSON
//!   - "PING_OTHER:<mention>"                addresses another model with @mention
//!   - "LEAK_SECRET"                         answers with something that looks like a key
//!   - "what do you remember"                reads MEMORY.md from FAKE_AGENT_HOME
//!   - "NEEDS_PERMISSION" (ACP)              asks the client for permission first
//! Every start is appended to the file in FAKE_AGENT_SPAWNLOG, so tests can
//! prove sessions are reused instead of started per request.

use serde_json::{json, Value};
use std::io::{BufRead, Write};

struct Opts {
    protocol: String,
    name: String,
    resumed: Option<String>,
    delay_ms: u64,
}

fn parse() -> Opts {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut o = Opts {
        protocol: std::env::var("FAKE_PROTOCOL").unwrap_or_else(|_| "claude".into()),
        name: "Fake".into(),
        resumed: None,
        delay_ms: 0,
    };
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--protocol" => {
                i += 1;
                o.protocol = args.get(i).cloned().unwrap_or_default();
            }
            "--name" => {
                i += 1;
                o.name = args.get(i).cloned().unwrap_or_default();
            }
            "--continue" => o.resumed = Some("last".into()),
            "--resume" => {
                i += 1;
                o.resumed = args.get(i).cloned();
            }
            "--delay-ms" => {
                i += 1;
                o.delay_ms = args.get(i).and_then(|d| d.parse().ok()).unwrap_or(0);
            }
            "--fail-start" => {
                eprintln!("fake agent: failing on purpose");
                std::process::exit(3);
            }
            _ => {}
        }
        i += 1;
    }
    o
}

fn reply(o: &Opts, turn: u32, text: &str) -> String {
    if let Some(i) = text.find("CALL_TOOL:") {
        let tool: String = text[i + 10..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
        return format!("Let me check.\n<tool_call>{{\"name\": \"{tool}\", \"arguments\": {{\"city\": \"Paris\"}}}}</tool_call>");
    }
    if let Some(i) = text.find("[Tool result") {
        let after = &text[i..];
        let body = after.lines().nth(1).unwrap_or("").trim();
        return format!("The tool answered: {body}");
    }
    if text.contains("Answer ONLY with JSON") {
        return "{\"score\": 8, \"verdict\": \"pass\", \"note\": \"Clear and correct.\"}".into();
    }
    if let Some(i) = text.find("PING_OTHER:") {
        let who: String = text[i + 11..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
        return format!("[{} turn {turn}] Hey @{who}, what do you think?", o.name);
    }
    if text.contains("LEAK_SECRET") {
        return "Here it is: sk-ant-api03-abcdefghijklmnopqrstuvwxyz0123456789".into();
    }
    if text.to_ascii_lowercase().contains("what do you remember") {
        let home = std::env::var("FAKE_AGENT_HOME").unwrap_or_default();
        let mem = std::fs::read_to_string(std::path::Path::new(&home).join("MEMORY.md")).unwrap_or_else(|_| "nothing".into());
        return format!("I remember: {}", mem.trim());
    }
    let last = text.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").trim();
    let resumed = o.resumed.as_ref().map(|r| format!(" resumed:{r}")).unwrap_or_default();
    format!("[{} turn {turn}{resumed}] {last}", o.name)
}

fn out(v: &Value) {
    let mut s = std::io::stdout().lock();
    let _ = writeln!(s, "{v}");
    let _ = s.flush();
}

fn main() {
    let o = parse();
    if let Ok(p) = std::env::var("FAKE_AGENT_SPAWNLOG") {
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(p) {
            let _ = writeln!(f, "start {} {}", o.name, std::process::id());
        }
    }
    let session = format!("fake-{}", std::process::id());
    let stdin = std::io::stdin();
    let mut turn = 0u32;
    let mut lines = stdin.lock().lines();
    if o.protocol == "claude" {
        out(&json!({ "type": "system", "subtype": "init", "session_id": session, "model": "fake" }));
        while let Some(Ok(line)) = lines.next() {
            let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
            if v.get("type").and_then(|t| t.as_str()) != Some("user") {
                continue;
            }
            let content = v.get("message").and_then(|m| m.get("content")).cloned().unwrap_or(Value::Null);
            let text = match &content {
                Value::String(s) => s.clone(),
                Value::Array(a) => a.iter().filter_map(|b| b.get("text").and_then(|t| t.as_str())).collect::<Vec<_>>().join("\n"),
                _ => String::new(),
            };
            turn += 1;
            if o.delay_ms > 0 {
                std::thread::sleep(std::time::Duration::from_millis(o.delay_ms));
            }
            let r = reply(&o, turn, &text);
            out(&json!({ "type": "assistant", "session_id": session, "message": { "role": "assistant", "content": [ { "type": "text", "text": r } ] } }));
            out(&json!({ "type": "result", "subtype": "success", "is_error": false, "result": r, "session_id": session,
                "usage": { "input_tokens": text.len() / 4 + 1, "output_tokens": r.len() / 4 + 1 } }));
        }
        return;
    }

    // Agent Client Protocol.
    let mut sid = session.clone();
    while let Some(Ok(line)) = lines.next() {
        let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
        let id = v.get("id").cloned().unwrap_or(Value::Null);
        let method = v.get("method").and_then(|m| m.as_str()).unwrap_or("");
        let params = v.get("params").cloned().unwrap_or(Value::Null);
        match method {
            "initialize" => out(&json!({ "jsonrpc": "2.0", "id": id, "result": {
                "protocolVersion": 1, "agentCapabilities": { "loadSession": true }, "authMethods": [] } })),
            "session/new" => out(&json!({ "jsonrpc": "2.0", "id": id, "result": { "sessionId": sid } })),
            "session/load" => {
                sid = params.get("sessionId").and_then(|s| s.as_str()).unwrap_or("").to_string();
                out(&json!({ "jsonrpc": "2.0", "id": id, "result": null }));
                // Remember it was resumed for the echo text.
                RESUMED.with(|r| *r.borrow_mut() = Some(sid.clone()));
            }
            "session/prompt" => {
                let text = params
                    .get("prompt")
                    .and_then(|p| p.as_array())
                    .map(|a| a.iter().filter_map(|b| b.get("text").and_then(|t| t.as_str())).collect::<Vec<_>>().join("\n"))
                    .unwrap_or_default();
                turn += 1;
                if text.contains("NEEDS_PERMISSION") {
                    out(&json!({ "jsonrpc": "2.0", "id": 900 + turn, "method": "session/request_permission", "params": {
                        "sessionId": sid, "toolCall": { "toolCallId": "t1", "title": "Read a file" },
                        "options": [ { "optionId": "no", "name": "Reject", "kind": "reject_once" }, { "optionId": "yes", "name": "Allow", "kind": "allow_once" } ] } }));
                    // Wait for the answer.
                    let mut allowed = false;
                    for l in lines.by_ref() {
                        let Ok(l) = l else { break };
                        if let Ok(a) = serde_json::from_str::<Value>(&l) {
                            if a.get("result").is_some() {
                                allowed = a["result"]["outcome"]["optionId"] == "yes";
                                break;
                            }
                        }
                    }
                    let msg = if allowed { "Permission granted, file read." } else { "Permission refused." };
                    out(&json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": sid,
                        "update": { "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": msg } } } }));
                    out(&json!({ "jsonrpc": "2.0", "id": id, "result": { "stopReason": "end_turn" } }));
                    continue;
                }
                let mut opts = Opts { protocol: o.protocol.clone(), name: o.name.clone(), resumed: o.resumed.clone(), delay_ms: 0 };
                RESUMED.with(|r| {
                    if let Some(s) = r.borrow().clone() {
                        opts.resumed = Some(s);
                    }
                });
                if o.delay_ms > 0 {
                    std::thread::sleep(std::time::Duration::from_millis(o.delay_ms));
                }
                let r = reply(&opts, turn, &text);
                // Send it in two chunks, like a real streaming agent.
                let mid = r.char_indices().nth(r.chars().count() / 2).map(|(i, _)| i).unwrap_or(0);
                for part in [&r[..mid], &r[mid..]] {
                    out(&json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": sid,
                        "update": { "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": part } } } }));
                }
                out(&json!({ "jsonrpc": "2.0", "id": id, "result": { "stopReason": "end_turn" } }));
            }
            _ => {
                if !id.is_null() {
                    out(&json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": "unknown method" } }));
                }
            }
        }
    }
}

thread_local! {
    static RESUMED: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}
