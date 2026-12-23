#![allow(dead_code)]
use localapi::config::{Config, DriverKind, EndpointConfig, SessionMode};
use localapi::engine::Engine;
use localapi::protocol::{ChatRequest, Msg, ToolDef};
use std::path::PathBuf;
use std::sync::Arc;

pub fn fake_bin() -> String {
    env!("CARGO_BIN_EXE_localapi-fake-agent").to_string()
}

/// Keep test certificates in a test folder, never the real settings folder.
pub fn isolate_tls() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let d = std::env::temp_dir().join(format!("localapi-test-tls-{}", std::process::id()));
        std::env::set_var("LOCALAPI_TLS_DIR", d);
    });
}

pub fn temp_dir(tag: &str) -> PathBuf {
    isolate_tls();
    let d = std::env::temp_dir().join(format!("localapi-test-{tag}-{}", localapi::short_id("")));
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// An endpoint backed by the fake agent. `protocol` is "claude" or "acp".
pub fn fake_endpoint(id: &str, name: &str, protocol: &str, spawnlog: &PathBuf) -> EndpointConfig {
    EndpointConfig {
        id: id.into(),
        name: name.into(),
        mention: id.into(),
        driver: if protocol == "acp" { DriverKind::Acp } else { DriverKind::ClaudeStream },
        command: fake_bin(),
        args: vec!["--protocol".into(), protocol.into(), "--name".into(), name.into()],
        model: format!("{id}-model"),
        timeout_secs: 20,
        session_mode: SessionMode::New,
        env: vec![("FAKE_AGENT_SPAWNLOG".into(), spawnlog.display().to_string())],
        ..EndpointConfig::default()
    }
}

pub fn engine_with(endpoints: Vec<EndpointConfig>) -> Arc<Engine> {
    isolate_tls();
    let cfg = Config { endpoints, ..Config::default() };
    Engine::new(cfg)
}

pub fn spawns(log: &PathBuf) -> usize {
    std::fs::read_to_string(log).map(|s| s.lines().count()).unwrap_or(0)
}

pub fn user(text: &str) -> ChatRequest {
    ChatRequest { messages: vec![Msg::user(text)], ..Default::default() }
}

pub fn weather_tool() -> ToolDef {
    ToolDef {
        name: "get_weather".into(),
        description: "Weather for a city".into(),
        parameters: serde_json::json!({"type":"object","properties":{"city":{"type":"string"}}}),
    }
}
