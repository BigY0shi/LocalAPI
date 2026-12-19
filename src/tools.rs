//! Tool calls for agents that only speak text: the calling app's tools are
//! described to the agent, which answers with `<tool_call>` blocks that are
//! turned back into OpenAI `tool_calls` or Anthropic `tool_use` blocks.
//! Also renders conversations into prompts and fingerprints them so a
//! follow-up message reaches the same live session.

use crate::protocol::{ChatRequest, Msg, Role, ToolCall, ToolDef};
use serde_json::Value;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

pub fn tool_preamble(tools: &[ToolDef], choice: Option<&str>) -> String {
    let mut s = String::from(
        "The app you are talking to through LocalAPI can run these tools for you. \
To use one, reply with one or more blocks exactly like this and nothing after them:\n\
<tool_call>{\"name\": \"TOOL_NAME\", \"arguments\": {ARGUMENTS AS JSON}}</tool_call>\n\
The app will run it and send you the result in the next message. \
Only call tools from this list (do not use your own built-in tools for these jobs):\n",
    );
    for t in tools {
        s.push_str(&format!(
            "- {}: {}\n  arguments schema: {}\n",
            t.name,
            if t.description.is_empty() { "(no description)" } else { &t.description },
            t.parameters
        ));
    }
    match choice {
        Some("none") => s.push_str("Do not call any tool this time.\n"),
        Some("required") | Some("any") => s.push_str("You must call at least one tool now.\n"),
        Some("auto") | None => {}
        Some(name) => s.push_str(&format!("You must call the tool `{name}` now.\n")),
    }
    s
}

pub fn tool_reminder(tools: &[ToolDef]) -> String {
    let names: Vec<&str> = tools.iter().map(|t| t.name.as_str()).collect();
    format!(
        "(Tools still available: {}. Call one with <tool_call>{{\"name\": ..., \"arguments\": {{...}}}}</tool_call>.)",
        names.join(", ")
    )
}

/// Pull `<tool_call>` blocks out of a reply. Returns the remaining text and the calls.
pub fn parse_tool_calls(text: &str, allowed: &[ToolDef]) -> (String, Vec<ToolCall>) {
    let mut calls = vec![];
    let mut rest = String::new();
    let mut cur = text;
    let open = "<tool_call>";
    let close = "</tool_call>";
    while let Some(i) = cur.find(open) {
        rest.push_str(&cur[..i]);
        let after = &cur[i + open.len()..];
        let (inner, next) = match after.find(close) {
            Some(j) => (&after[..j], &after[j + close.len()..]),
            None => (after, ""),
        };
        let inner = inner.trim().trim_start_matches("```json").trim_start_matches("```").trim_end_matches("```").trim();
        match serde_json::from_str::<Value>(inner) {
            Ok(v) => {
                let name = v
                    .get("name")
                    .or_else(|| v.get("tool"))
                    .and_then(|n| n.as_str())
                    .unwrap_or("")
                    .to_string();
                let args = v
                    .get("arguments")
                    .or_else(|| v.get("input"))
                    .or_else(|| v.get("parameters"))
                    .cloned()
                    .unwrap_or(serde_json::json!({}));
                let args = match args {
                    Value::String(s) => serde_json::from_str(&s).unwrap_or(Value::String(s)),
                    a => a,
                };
                if !name.is_empty() && (allowed.is_empty() || allowed.iter().any(|t| t.name == name)) {
                    calls.push(ToolCall { id: crate::short_id("call_"), name, arguments: args });
                } else {
                    rest.push_str(&format!("{open}{inner}{close}"));
                }
            }
            Err(_) => rest.push_str(&format!("{open}{inner}{close}")),
        }
        cur = next;
    }
    rest.push_str(cur);
    (rest.trim().to_string(), calls)
}

fn render_msg(m: &Msg, label_assistant: &str) -> String {
    match m.role {
        Role::System => format!("[Instructions]\n{}", m.text),
        Role::User => m.text.clone(),
        Role::Assistant => {
            let mut s = format!("{label_assistant}: {}", m.text);
            for c in &m.tool_calls {
                s.push_str(&format!("\n<tool_call>{{\"name\": \"{}\", \"arguments\": {}}}</tool_call>", c.name, c.arguments));
            }
            s
        }
        Role::Tool => format!(
            "[Tool result{}{}]\n{}",
            m.name.as_ref().map(|n| format!(" from {n}")).unwrap_or_default(),
            m.tool_call_id.as_ref().map(|n| format!(" for {n}")).unwrap_or_default(),
            m.text
        ),
    }
}

/// Everything a brand-new session needs: instructions, tools, the history and the new message.
pub fn render_full(req: &ChatRequest, assistant_label: &str) -> String {
    let convo: Vec<&Msg> = req.messages.iter().filter(|m| m.role != Role::System).collect();
    let system = req.system_text();
    let simple = system.is_empty() && req.tools.is_empty() && convo.len() == 1 && convo[0].role == Role::User;
    if simple {
        return convo[0].text.clone();
    }
    let mut s = String::new();
    if !system.is_empty() {
        s.push_str("[Instructions from the app]\n");
        s.push_str(&system);
        s.push_str("\n\n");
    }
    if !req.tools.is_empty() {
        s.push_str(&tool_preamble(&req.tools, req.tool_choice.as_deref()));
        s.push('\n');
    }
    let tail_start = tail_start(&req.messages);
    let history: Vec<&Msg> = req.messages[..tail_start].iter().filter(|m| m.role != Role::System).collect();
    if !history.is_empty() {
        s.push_str("[Conversation so far]\n");
        for m in history {
            let line = render_msg(m, assistant_label);
            if m.role == Role::User {
                s.push_str(&format!("User: {line}\n"));
            } else {
                s.push_str(&line);
                s.push('\n');
            }
        }
        s.push_str("\n[New message]\n");
    }
    s.push_str(&render_tail(req, false));
    s
}

/// Only the messages after the agent's last answer.
pub fn render_tail(req: &ChatRequest, remind_tools: bool) -> String {
    let start = tail_start(&req.messages);
    let parts: Vec<String> = req.messages[start..]
        .iter()
        .filter(|m| m.role != Role::System)
        .map(|m| render_msg(m, "Assistant"))
        .collect();
    let mut s = parts.join("\n\n");
    if remind_tools && !req.tools.is_empty() {
        s.push_str("\n\n");
        s.push_str(&tool_reminder(&req.tools));
    }
    s
}

/// Index of the first message after the last assistant message.
pub fn tail_start(msgs: &[Msg]) -> usize {
    msgs.iter().rposition(|m| m.role == Role::Assistant).map(|i| i + 1).unwrap_or(0)
}

fn norm(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn hash_msg(h: &mut DefaultHasher, m: &Msg) {
    (m.role as u8).hash(h);
    norm(&m.text).hash(h);
    for c in &m.tool_calls {
        c.name.hash(h);
        c.arguments.to_string().hash(h);
    }
}

/// Fingerprint of a conversation: the instructions, tool names and messages.
/// `users_only` ignores assistant messages (Mastermind, where the shared
/// answer differs from each model's own).
pub fn fingerprint(system: &str, tools: &[ToolDef], msgs: &[Msg], users_only: bool) -> u64 {
    let mut h = DefaultHasher::new();
    norm(system).hash(&mut h);
    for t in tools {
        t.name.hash(&mut h);
    }
    for m in msgs {
        if m.role == Role::System {
            continue;
        }
        if users_only && m.role == Role::Assistant {
            continue;
        }
        hash_msg(&mut h, m);
    }
    h.finish()
}
