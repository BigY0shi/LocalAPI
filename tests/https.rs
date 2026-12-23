//! HTTPS: one port answers both https:// and http://, with a local certificate that is
//! reused across restarts and limited to local and private names, or your own certificate.
mod common;
use common::*;
use localapi::config::Config;
use localapi::engine::Engine;
use localapi::http::{get, parse_sse, post_json};
use localapi::tls;
use serde_json::json;
use std::time::Duration;

const T: Duration = Duration::from_secs(30);

fn server(tag: &str, edit: impl FnOnce(&mut Config)) -> localapi::server::ServerHandle {
    let log = temp_dir(tag).join("spawns.log");
    let mut cfg = Config { endpoints: vec![fake_endpoint("claude", "Claude", "claude", &log)], ..Config::default() };
    edit(&mut cfg);
    localapi::server::start(Engine::new(cfg), "127.0.0.1", 0).unwrap()
}

#[test]
fn https_and_http_on_the_same_port() {
    let s = server("tls-both", |_| {});
    assert!(s.url().starts_with("https://"), "HTTPS is the main address: {}", s.url());
    assert_eq!(s.https_url().replace("https://", ""), s.http_url().replace("http://", ""));
    let r = get(&format!("{}/health", s.https_url()), &[], T).unwrap();
    assert_eq!(r.status, 200);
    let r = get(&format!("{}/v1/models", s.http_url()), &[], T).unwrap();
    assert_eq!(r.status, 200, "plain HTTP still works for tools that can't use the certificate");
    let r = get(&format!("{}/v1/models", s.https_url()), &[], T).unwrap();
    assert!(r.json().unwrap()["data"].as_array().unwrap().iter().any(|m| m["id"] == "claude-model"));
    // By name too, as most programs connect.
    let byname = format!("https://localhost:{}/health", s.addr.port());
    assert_eq!(get(&byname, &[], T).unwrap().status, 200);
}

#[test]
fn chat_and_streaming_over_https() {
    let s = server("tls-chat", |_| {});
    let url = format!("{}/claude/v1/chat/completions", s.https_url());
    let v = post_json(&url, &[], &json!({"messages":[{"role":"user","content":"hello over tls"}]}), T).unwrap().json().unwrap();
    assert!(v["choices"][0]["message"]["content"].as_str().unwrap().contains("hello over tls"));
    let r = post_json(&url, &[], &json!({"stream":true,"messages":[{"role":"user","content":"streamy"}]}), T).unwrap();
    let events = parse_sse(&r.text());
    assert_eq!(events.last().unwrap().1, "[DONE]", "the stream ends cleanly over TLS");
    let r = post_json(
        &format!("{}/claude/v1/messages", s.https_url()),
        &[],
        &json!({"max_tokens":50,"messages":[{"role":"user","content":"anthropic style"}]}),
        T,
    )
    .unwrap();
    assert_eq!(r.status, 200);
}

#[test]
fn the_panel_shows_https_and_hands_out_the_certificate() {
    let s = server("tls-panel", |c| c.admin_token = "adm".into());
    let key = [("x-admin-token", "adm")];
    let v = get(&format!("{}/admin/api/state", s.https_url()), &key, T).unwrap().json().unwrap();
    assert!(v["base_url"].as_str().unwrap().starts_with("https://"));
    assert!(v["http_url"].as_str().unwrap().starts_with("http://"));
    assert!(v["https"]["ca_file"].as_str().unwrap().ends_with("localapi-ca.pem"));
    let r = get(&format!("{}/admin/api/certificate", s.https_url()), &key, T).unwrap();
    assert_eq!(r.status, 200);
    assert!(r.text().contains("BEGIN CERTIFICATE") && !r.text().contains("PRIVATE"));
    // Trusting changes this computer, so a request from another device is refused.
    let fwd = localapi::http::request(
        "POST",
        &format!("{}/admin/api/certificate/trust", s.https_url()),
        &[("X-Forwarded-For", "100.64.0.9"), ("x-admin-token", "adm")],
        Some(b"{}"),
        T,
    )
    .unwrap();
    assert_eq!(fwd.status, 403, "{}", fwd.text());
}

#[test]
fn the_local_certificate_is_kept_across_restarts() {
    let a = server("tls-keep-a", |_| {});
    let t = a.tls.clone().unwrap();
    let ca = t.ca_file.clone().expect("a local certificate authority");
    let ca_text = std::fs::read_to_string(&ca).unwrap();
    let cert_text = std::fs::read_to_string(&t.cert_file).unwrap();
    assert!(ca_text.contains("BEGIN CERTIFICATE") && !ca_text.contains("PRIVATE KEY"), "the file to trust holds no key");
    for n in ["localhost", "127.0.0.1", "::1"] {
        assert!(t.names.iter().any(|x| x == n), "covers {n}: {:?}", t.names);
    }
    drop(a);
    let b = server("tls-keep-b", |_| {});
    let t2 = b.tls.clone().unwrap();
    assert_eq!(std::fs::read_to_string(t2.ca_file.as_ref().unwrap()).unwrap(), ca_text, "same authority, so trusting it once is enough");
    assert_eq!(std::fs::read_to_string(&t2.cert_file).unwrap(), cert_text, "same certificate while it is fresh");
}

#[test]
fn the_local_authority_only_vouches_for_private_names() {
    let permits = vec!["localhost".to_string(), "ts.net".into(), "127.0.0.0/8".into(), "192.168.0.0/16".into(), "fc00::/7".into()];
    for ok in ["localhost", "pc.tail-net.ts.net", "127.0.0.1", "192.168.1.20", "fd7a:115c:a1e0::1"] {
        assert!(tls::permitted(ok, &permits), "{ok} is local or private");
    }
    for bad in ["example.com", "api.openai.com", "notts.net", "8.8.8.8", "2001:4860::8888", "evil-localhost"] {
        assert!(!tls::permitted(bad, &permits), "{bad} is public");
    }
    // A wildcard listener's certificate also covers this computer's address on its network.
    assert!(tls::wanted_names("0.0.0.0").len() >= 3);
}

#[test]
fn your_own_certificate_can_be_used() {
    let dir = temp_dir("tls-own");
    let key = rcgen::KeyPair::generate().unwrap();
    let cert = rcgen::CertificateParams::new(vec!["localhost".to_string(), "127.0.0.1".to_string()])
        .unwrap()
        .self_signed(&key)
        .unwrap();
    std::fs::write(dir.join("own.pem"), cert.pem()).unwrap();
    std::fs::write(dir.join("own.key"), key.serialize_pem()).unwrap();
    tls::trust(cert.der().clone());
    let s = server("tls-own-srv", |c| {
        c.tls_cert_file = dir.join("own.pem").display().to_string();
        c.tls_key_file = dir.join("own.key").display().to_string();
    });
    let t = s.tls.clone().expect("HTTPS with the given certificate");
    assert!(t.ca_file.is_none());
    assert_eq!(get(&format!("{}/health", s.https_url()), &[], T).unwrap().status, 200);
}

#[test]
fn https_can_be_turned_off() {
    let s = server("tls-off", |c| c.https = false);
    assert!(s.tls.is_none());
    assert!(s.url().starts_with("http://"));
    assert_eq!(get(&format!("{}/health", s.url()), &[], T).unwrap().status, 200);
    assert!(get(&format!("{}/health", s.https_url()), &[], Duration::from_secs(5)).is_err(), "no TLS when it is off");
}

#[test]
fn a_broken_certificate_setting_falls_back_to_http() {
    let s = server("tls-bad", |c| {
        c.tls_cert_file = "Z:/nowhere/cert.pem".into();
        c.tls_key_file = "Z:/nowhere/key.pem".into();
    });
    assert!(s.tls.is_none(), "the server still starts");
    assert_eq!(get(&format!("{}/health", s.url()), &[], T).unwrap().status, 200);
}
