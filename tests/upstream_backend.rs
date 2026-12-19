//! The local model server backend against a mocked OpenAI-compatible upstream.
mod common;
use common::*;
use localapi::config::{DriverKind, EndpointConfig};
use localapi::engine::ChatOpts;
use localapi::protocol::StopReason;
use serde_json::{json, Value};
use std::io::BufReader;
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

/// A mock upstream: records each request and answers from `answer`.
fn mock(answer: impl Fn(&Value) -> (u16, Value) + Send + 'static) -> (String, Arc<Mutex<Vec<(Vec<(String, String)>, Value)>>>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(vec![]));
    let seen2 = seen.clone();
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let mut r = BufReader::new(s.try_clone().unwrap());
            let Ok(Some(req)) = localapi::http::read_request(&mut r, true) else { continue };
            assert_eq!(req.path, "/v1/chat/completions");
            let body = req.json().unwrap();
            let (status, v) = answer(&body);
            seen2.lock().unwrap().push((req.headers.clone(), body));
            let mut s = s;
            localapi::http::write_response(&mut s, &localapi::http::Response::json(status, &v)).unwrap();
        }
    });
    (url, seen)
}

fn upstream(url: &str) -> EndpointConfig {
    EndpointConfig {
        id: "local".into(),
        name: "Local".into(),
        driver: DriverKind::OpenAiUpstream,
        command: url.into(),
        model: "llama-test".into(),
        env: vec![("API_KEY".into(), "upkey".into())],
        ..EndpointConfig::default()
    }
}

#[test]
fn plain_chat_passes_through() {
    let (url, seen) = mock(|_| (200, json!({"choices":[{"message":{"role":"assistant","content":"mock says hi"}}],"usage":{"prompt_tokens":5,"completion_tokens":3}})));
    let e = engine_with(vec![upstream(&url)]);
    let b = e.backend("local").unwrap();
    let r = e.chat(&b, &user("hello"), &ChatOpts::default(), &mut |_| {}).unwrap();
    assert_eq!(r.text, "mock says hi");
    assert_eq!((r.input_tokens, r.output_tokens), (5, 3));
    let seen = seen.lock().unwrap();
    let (headers, body) = &seen[0];
    assert_eq!(body["model"], "llama-test");
    assert_eq!(body["messages"][0]["content"], "hello");
    assert!(headers.iter().any(|(k, v)| k == "authorization" && v == "Bearer upkey"));
}

#[test]
fn native_tools_pass_through() {
    let (url, seen) = mock(|body| {
        assert_eq!(body["tools"][0]["function"]["name"], "get_weather");
        (200, json!({"choices":[{"message":{"role":"assistant","content":null,"tool_calls":[{"id":"call_1","type":"function","function":{"name":"get_weather","arguments":"{\"city\":\"Oslo\"}"}}]}}]}))
    });
    let e = engine_with(vec![upstream(&url)]);
    let b = e.backend("local").unwrap();
    let mut req = user("weather?");
    req.tools = vec![weather_tool()];
    let r = e.chat(&b, &req, &ChatOpts::default(), &mut |_| {}).unwrap();
    assert_eq!(r.stop, StopReason::ToolUse);
    assert_eq!(r.tool_calls[0].id, "call_1");
    assert_eq!(r.tool_calls[0].arguments["city"], "Oslo");
    assert_eq!(seen.lock().unwrap().len(), 1);
}

#[test]
fn upstream_errors_are_reported() {
    let (url, _) = mock(|_| (500, json!({"error":"boom"})));
    let e = engine_with(vec![upstream(&url)]);
    let b = e.backend("local").unwrap();
    let err = e.chat(&b, &user("x"), &ChatOpts::default(), &mut |_| {}).unwrap_err();
    assert!(err.contains("500"), "{err}");
}

#[test]
fn unreachable_upstream_is_an_error() {
    let e = engine_with(vec![upstream("http://127.0.0.1:9")]);
    let b = e.backend("local").unwrap();
    assert!(e.chat(&b, &user("x"), &ChatOpts::default(), &mut |_| {}).is_err());
}
