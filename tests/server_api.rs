//! The HTTP API end to end: OpenAI and Anthropic styles, streaming, tools,
//! keys, Mastermind and the control panel's admin API.
mod common;
use common::*;
use localapi::config::Config;
use localapi::engine::Engine;
use localapi::http::{get, parse_sse, post_json};
use serde_json::{json, Value};
use std::time::Duration;

const T: Duration = Duration::from_secs(30);

fn setup(tag: &str, edit: impl FnOnce(&mut Config)) -> (std::sync::Arc<Engine>, localapi::server::ServerHandle) {
    let dir = temp_dir(tag);
    let log = dir.join("spawns.log");
    let mut cfg = Config {
        endpoints: vec![fake_endpoint("claude", "Claude", "claude", &log), fake_endpoint("gemini", "Gemini", "acp", &log)],
        ..Config::default()
    };
    cfg.endpoints[0].model = "claude-code".into();
    cfg.endpoints[1].model = "gemini-cli".into();
    edit(&mut cfg);
    let e = Engine::new(cfg);
    let s = localapi::server::start(e.clone(), "127.0.0.1", 0).unwrap();
    (e, s)
}

#[test]
fn models_and_web_panel() {
    let (_e, s) = setup("models", |_| {});
    let r = get(&format!("{}/v1/models", s.url()), &[], T).unwrap();
    let v = r.json().unwrap();
    let ids: Vec<&str> = v["data"].as_array().unwrap().iter().map(|m| m["id"].as_str().unwrap()).collect();
    assert_eq!(ids, vec!["claude-code", "gemini-cli", "mastermind"]);
    let r = get(&format!("{}/claude/v1/models", s.url()), &[], T).unwrap();
    assert_eq!(r.json().unwrap()["data"].as_array().unwrap().len(), 1);
    let html = get(&format!("{}/", s.url()), &[], T).unwrap();
    assert_eq!(html.status, 200);
    assert!(html.text().contains("LocalAPI"));
    assert_eq!(get(&format!("{}/health", s.url()), &[], T).unwrap().status, 200);
}

#[test]
fn openai_style_chat_and_follow_up() {
    let (_e, s) = setup("oa", |_| {});
    let url = format!("{}/claude/v1/chat/completions", s.url());
    let r = post_json(&url, &[], &json!({"model":"x","messages":[{"role":"user","content":"hi"}]}), T).unwrap();
    assert_eq!(r.status, 200, "{}", r.text());
    let v = r.json().unwrap();
    let text = v["choices"][0]["message"]["content"].as_str().unwrap().to_string();
    assert_eq!(text, "[Claude turn 1] hi");
    assert_eq!(v["object"], "chat.completion");
    assert_eq!(v["choices"][0]["finish_reason"], "stop");
    let r2 = post_json(&url, &[], &json!({"messages":[{"role":"user","content":"hi"},{"role":"assistant","content":text},{"role":"user","content":"more"}]}), T).unwrap();
    assert_eq!(r2.json().unwrap()["choices"][0]["message"]["content"], "[Claude turn 2] more");
}

#[test]
fn model_field_picks_the_endpoint() {
    let (_e, s) = setup("pick", |_| {});
    let r = post_json(&format!("{}/v1/chat/completions", s.url()), &[], &json!({"model":"gemini-cli","messages":[{"role":"user","content":"yo"}]}), T).unwrap();
    assert_eq!(r.json().unwrap()["choices"][0]["message"]["content"], "[Gemini turn 1] yo");
    let r = post_json(&format!("{}/v1/chat/completions", s.url()), &[], &json!({"model":"nope","messages":[{"role":"user","content":"yo"}]}), T).unwrap();
    assert_eq!(r.status, 404);
}

#[test]
fn anthropic_style_chat() {
    let (_e, s) = setup("an", |_| {});
    let r = post_json(
        &format!("{}/v1/messages", s.url()),
        &[],
        &json!({"model":"gemini-cli","max_tokens":100,"system":"Be brief.","messages":[{"role":"user","content":[{"type":"text","text":"hello"}]}]}),
        T,
    )
    .unwrap();
    let v = r.json().unwrap();
    assert_eq!(v["type"], "message");
    assert_eq!(v["content"][0]["type"], "text");
    assert!(v["content"][0]["text"].as_str().unwrap().starts_with("[Gemini turn 1]"));
    assert_eq!(v["stop_reason"], "end_turn");
}

#[test]
fn openai_streaming() {
    let (_e, s) = setup("oas", |_| {});
    let r = post_json(&format!("{}/claude/v1/chat/completions", s.url()), &[], &json!({"stream":true,"messages":[{"role":"user","content":"streamy"}]}), T).unwrap();
    let events = parse_sse(&r.text());
    assert_eq!(events.last().unwrap().1, "[DONE]");
    let mut text = String::new();
    let mut finish = String::new();
    for (_, d) in &events {
        if d == "[DONE]" {
            continue;
        }
        let v: Value = serde_json::from_str(d).unwrap();
        if let Some(c) = v["choices"][0]["delta"]["content"].as_str() {
            text.push_str(c);
        }
        if let Some(f) = v["choices"][0]["finish_reason"].as_str() {
            finish = f.into();
        }
    }
    assert_eq!(text, "[Claude turn 1] streamy");
    assert_eq!(finish, "stop");
}

#[test]
fn anthropic_streaming_with_tool_use() {
    let (_e, s) = setup("ans", |_| {});
    let body = json!({"model":"claude-code","stream":true,"max_tokens":50,
        "tools":[{"name":"get_weather","description":"w","input_schema":{"type":"object"}}],
        "messages":[{"role":"user","content":"CALL_TOOL:get_weather"}]});
    let r = post_json(&format!("{}/v1/messages", s.url()), &[], &body, T).unwrap();
    let events = parse_sse(&r.text());
    let names: Vec<String> = events.iter().filter_map(|(e, _)| e.clone()).collect();
    assert_eq!(names.first().unwrap(), "message_start");
    assert_eq!(names.last().unwrap(), "message_stop");
    let tool_start = events.iter().find(|(e, d)| e.as_deref() == Some("content_block_start") && d.contains("tool_use")).unwrap();
    let v: Value = serde_json::from_str(&tool_start.1).unwrap();
    assert_eq!(v["content_block"]["name"], "get_weather");
    let delta = events.iter().find(|(_, d)| d.contains("input_json_delta")).unwrap();
    assert!(delta.1.contains("Paris"));
    assert!(events.iter().any(|(_, d)| d.contains("\"stop_reason\":\"tool_use\"")));
}

#[test]
fn openai_tool_calls_non_streaming() {
    let (_e, s) = setup("oat", |_| {});
    let body = json!({"model":"claude-code","tools":[{"type":"function","function":{"name":"get_weather","parameters":{"type":"object"}}}],
        "messages":[{"role":"user","content":"CALL_TOOL:get_weather"}]});
    let v = post_json(&format!("{}/v1/chat/completions", s.url()), &[], &body, T).unwrap().json().unwrap();
    assert_eq!(v["choices"][0]["finish_reason"], "tool_calls");
    let call = &v["choices"][0]["message"]["tool_calls"][0];
    assert_eq!(call["function"]["name"], "get_weather");
    let args: Value = serde_json::from_str(call["function"]["arguments"].as_str().unwrap()).unwrap();
    assert_eq!(args["city"], "Paris");
    // Send the tool result back.
    let body2 = json!({"model":"claude-code","tools":[{"type":"function","function":{"name":"get_weather","parameters":{"type":"object"}}}],
        "messages":[{"role":"user","content":"CALL_TOOL:get_weather"}, v["choices"][0]["message"].clone(),
            {"role":"tool","tool_call_id":call["id"],"content":"Rainy 12C"}]});
    let v2 = post_json(&format!("{}/v1/chat/completions", s.url()), &[], &body2, T).unwrap().json().unwrap();
    assert_eq!(v2["choices"][0]["message"]["content"], "The tool answered: Rainy 12C");
}

#[test]
fn api_key_is_enforced() {
    // Older settings: one shared key plus a key of Gemini's own (moved into named keys on load).
    let (_e, s) = setup("key", |c| {
        c.api_token = "secret".into();
        c.endpoints[1].token = "gem-only".into();
    });
    let url = format!("{}/claude/v1/chat/completions", s.url());
    let body = json!({"messages":[{"role":"user","content":"hi"}]});
    assert_eq!(post_json(&url, &[], &body, T).unwrap().status, 401);
    assert_eq!(post_json(&url, &[("Authorization", "Bearer wrong")], &body, T).unwrap().status, 401);
    assert_eq!(post_json(&url, &[("Authorization", "Bearer secret")], &body, T).unwrap().status, 200);
    let gurl = format!("{}/gemini/v1/messages", s.url());
    let abody = json!({"max_tokens":10,"messages":[{"role":"user","content":"hi"}]});
    assert_eq!(post_json(&gurl, &[("x-api-key", "gem-only")], &abody, T).unwrap().status, 200);
    // A real key, but not one that opens Claude.
    assert_eq!(post_json(&url, &[("x-api-key", "gem-only")], &body, T).unwrap().status, 403);
}

#[test]
fn mastermind_everyone_and_mentions() {
    let (_e, s) = setup("mm", |_| {});
    let url = format!("{}/mastermind/v1/chat/completions", s.url());
    let v = post_json(&url, &[], &json!({"messages":[{"role":"user","content":"hello all"}]}), T).unwrap().json().unwrap();
    let text = v["choices"][0]["message"]["content"].as_str().unwrap();
    assert!(text.contains("**Claude** (@claude)"), "{text}");
    assert!(text.contains("**Gemini** (@gemini)"), "{text}");
    assert!(text.contains("Receipts:"), "{text}");
    assert_eq!(v["localapi"]["answers"].as_array().unwrap().len(), 2);

    let v = post_json(&format!("{}/v1/chat/completions", s.url()), &[], &json!({"model":"mastermind","messages":[{"role":"user","content":"@gemini just you"}]}), T)
        .unwrap()
        .json()
        .unwrap();
    let text = v["choices"][0]["message"]["content"].as_str().unwrap();
    assert!(text.contains("Gemini"));
    assert!(!text.contains("**Claude**"), "{text}");
}

#[test]
fn mastermind_streaming() {
    let (_e, s) = setup("mms", |_| {});
    let body = json!({"stream":true,"max_tokens":10,"messages":[{"role":"user","content":"hey"}]});
    let r = post_json(&format!("{}/mastermind/v1/messages", s.url()), &[], &body, T).unwrap();
    let events = parse_sse(&r.text());
    let mut text = String::new();
    for (_, d) in &events {
        if let Ok(v) = serde_json::from_str::<Value>(d) {
            if let Some(t) = v["delta"]["text"].as_str() {
                text.push_str(t);
            }
        }
    }
    assert!(text.contains("**Claude**") && text.contains("**Gemini**"), "{text}");
    assert_eq!(events.last().unwrap().0.as_deref(), Some("message_stop"));
}

#[test]
fn admin_api_is_local_or_keyed() {
    let (_e, s) = setup("admin", |_| {});
    let r = get(&format!("{}/admin/api/state", s.url()), &[], T).unwrap();
    assert_eq!(r.status, 200);
    let v = r.json().unwrap();
    assert_eq!(v["app"], "LocalAPI");
    assert_eq!(v["backends"].as_array().unwrap().len(), 2);

    let (_e2, s2) = setup("admin2", |c| c.admin_token = "adm".into());
    assert_eq!(get(&format!("{}/admin/api/state", s2.url()), &[], T).unwrap().status, 401);
    assert_eq!(get(&format!("{}/admin/api/state", s2.url()), &[("x-admin-token", "adm")], T).unwrap().status, 200);
}

#[test]
fn admin_consent_and_mastermind_chat() {
    let (e, s) = setup("adminmm", |_| {});
    let r = post_json(&format!("{}/admin/api/consent", s.url()), &[], &json!({"workspace":"w1","granted":true}), T).unwrap();
    assert_eq!(r.status, 200);
    assert!(e.workspace("w1").sharing_allowed());
    let v = post_json(&format!("{}/admin/api/mastermind", s.url()), &[], &json!({"workspace":"w1","messages":[{"role":"user","content":"@claude PING_OTHER:gemini"}]}), T)
        .unwrap()
        .json()
        .unwrap();
    let answers = v["answers"].as_array().unwrap();
    assert!(answers.iter().any(|a| a["kind"] == "reply" && a["id"] == "gemini"), "{v}");
    let env = answers[0]["envelope"]["id"].as_str().unwrap();
    let rv = post_json(&format!("{}/admin/api/review", s.url()), &[], &json!({"workspace":"w1","envelope":env}), T).unwrap().json().unwrap();
    assert_eq!(rv["record"]["verdict"], "pass");
    assert_eq!(rv["record"]["reviewer"], "gemini");
    let ws = get(&format!("{}/admin/api/workspace?id=w1", s.url()), &[], T).unwrap().json().unwrap();
    assert!(!ws["audit"].as_array().unwrap().is_empty());
}
