//! Scoped API keys, the show-once admin key, and showing API keys again with the admin key or a
//! two-step code.
mod common;
use common::*;
use localapi::config::{Config, MASTERMIND_SCOPE};
use localapi::engine::{Engine, Proof};
use localapi::http::{get, post_json};
use localapi::keys;
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;

const T: Duration = Duration::from_secs(30);

fn setup(tag: &str) -> (Arc<Engine>, localapi::server::ServerHandle, std::path::PathBuf) {
    let dir = temp_dir(tag);
    let log = dir.join("spawns.log");
    let mut cfg = Config {
        endpoints: vec![fake_endpoint("claude", "Claude", "claude", &log), fake_endpoint("gemini", "Gemini", "acp", &log)],
        ..Config::default()
    };
    cfg.endpoints[0].model = "claude-code".into();
    cfg.endpoints[1].model = "gemini-cli".into();
    let e = Engine::new(cfg);
    let path = dir.join("config.json");
    *e.save_path.lock().unwrap() = Some(path.clone());
    let s = localapi::server::start(e.clone(), "127.0.0.1", 0).unwrap();
    (e, s, path)
}

fn chat(s: &localapi::server::ServerHandle, path: &str, key: Option<&str>) -> u16 {
    let auth = key.map(|k| format!("Bearer {k}"));
    let headers: Vec<(&str, &str)> = auth.as_deref().map(|a| vec![("Authorization", a)]).unwrap_or_default();
    post_json(&format!("{}{path}", s.url()), &headers, &json!({"model":"claude-code","messages":[{"role":"user","content":"hi"}]}), T).unwrap().status
}

fn model_ids(s: &localapi::server::ServerHandle, key: &str) -> Vec<String> {
    let auth = format!("Bearer {key}");
    let v = get(&format!("{}/v1/models", s.url()), &[("Authorization", &auth)], T).unwrap().json().unwrap();
    v["data"].as_array().unwrap().iter().map(|m| m["id"].as_str().unwrap().to_string()).collect()
}

#[test]
fn keys_open_only_what_they_list() {
    let (e, s, _) = setup("scope");
    // No keys yet: open.
    assert_eq!(chat(&s, "/claude/v1/chat/completions", None), 200);

    let claude = e.create_key("Phone", false, &["claude".into()]).unwrap();
    let all = e.create_key("Laptop", true, &[]).unwrap();
    let room = e.create_key("Room only", false, &[MASTERMIND_SCOPE.into()]).unwrap();
    assert!(claude.key.starts_with("lapi-") && claude.key.len() > 30);
    assert_ne!(claude.key, all.key);

    assert_eq!(chat(&s, "/claude/v1/chat/completions", None), 401);
    assert_eq!(chat(&s, "/claude/v1/chat/completions", Some("lapi-not-a-key")), 401);
    assert_eq!(chat(&s, "/claude/v1/chat/completions", Some(&claude.key)), 200);
    assert_eq!(chat(&s, "/gemini/v1/chat/completions", Some(&claude.key)), 403);
    assert_eq!(chat(&s, "/gemini/v1/chat/completions", Some(&all.key)), 200);
    // The plain /v1 address checks the model the request names.
    assert_eq!(chat(&s, "/v1/chat/completions", Some(&claude.key)), 200);
    assert_eq!(chat(&s, "/v1/chat/completions", Some(&room.key)), 403);
    // Mastermind is its own choice.
    assert_eq!(chat(&s, "/mastermind/v1/chat/completions", Some(&claude.key)), 403);
    assert_eq!(chat(&s, "/mastermind/v1/chat/completions", Some(&room.key)), 200);
    assert_eq!(chat(&s, "/mastermind/v1/chat/completions", Some(&all.key)), 200);

    // Models lists only what the key opens.
    assert_eq!(model_ids(&s, &claude.key), vec!["claude-code"]);
    assert_eq!(model_ids(&s, &room.key), vec!["mastermind"]);
    assert_eq!(model_ids(&s, &all.key), vec!["claude-code", "gemini-cli", "mastermind"]);

    // Changing and deleting.
    e.update_key(&claude.id, Some("Phone 2"), None, Some(&["gemini".into()])).unwrap();
    assert_eq!(chat(&s, "/claude/v1/chat/completions", Some(&claude.key)), 403);
    assert_eq!(chat(&s, "/gemini/v1/chat/completions", Some(&claude.key)), 200);
    assert!(e.update_key(&claude.id, None, Some(false), Some(&[])).is_err(), "a key must open something");
    e.delete_key(&claude.id).unwrap();
    assert_eq!(chat(&s, "/gemini/v1/chat/completions", Some(&claude.key)), 401);
    // Use is noted.
    let laptop = e.keys_hidden().into_iter().find(|k| k.id == all.id).unwrap();
    assert!(laptop.last_used_ms > 0);
}

#[test]
fn panel_never_sees_full_keys_and_settings_saves_cannot_change_them() {
    let (e, s, path) = setup("redact");
    let k = e.create_key("Phone", true, &[]).unwrap();
    let admin = e.generate_admin_key().unwrap();
    assert!(admin.starts_with("lapi-admin-"));

    // The saved settings hold no plain admin key.
    let saved = std::fs::read_to_string(&path).unwrap();
    assert!(!saved.contains(&admin));
    assert!(saved.contains(&keys::sha256_hex(&admin)));

    let st = get(&format!("{}/admin/api/state", s.url()), &[("x-admin-token", &admin)], T).unwrap();
    assert_eq!(st.status, 200);
    let text = st.text();
    assert!(!text.contains(&k.key), "the full API key leaked into the panel");
    assert!(!text.contains(&keys::sha256_hex(&admin)));
    let v = st.json().unwrap();
    assert_eq!(v["security"]["admin_key_set"], true);
    assert_eq!(v["config"]["api_keys"][0]["key"], keys::hint(&k.key));

    // Sending the settings back (with cut-down keys) changes nothing about the keys.
    let mut cfg = v["config"].clone();
    cfg["port"] = json!(4999);
    cfg["api_keys"] = json!([]);
    cfg["admin_key_hash"] = json!("");
    let r = post_json(&format!("{}/admin/api/config", s.url()), &[("x-admin-token", &admin)], &cfg, T).unwrap();
    assert_eq!(r.status, 200, "{}", r.text());
    let now = e.config();
    assert_eq!(now.port, 4999);
    assert_eq!(now.api_keys.len(), 1);
    assert_eq!(now.api_keys[0].key, k.key);
    assert!(keys::admin_matches(&now.admin_key_hash, &admin));
}

#[test]
fn admin_key_is_shown_once_and_replacing_it_retires_the_old_one() {
    let (e, s, _) = setup("admin");
    let state = |key: &str| get(&format!("{}/admin/api/state", s.url()), &[("x-admin-token", key)], T).unwrap().status;
    let first = e.generate_admin_key().unwrap();
    assert_eq!(e.config().admin_key_hint, keys::hint(&first));
    assert_eq!(state(&first), 200);
    assert_eq!(state("wrong"), 401);
    // Made over the panel too: the reply carries it this once.
    let r = post_json(&format!("{}/admin/api/admin-key", s.url()), &[("x-admin-token", &first)], &json!({}), T).unwrap().json().unwrap();
    let second = r["admin_key"].as_str().unwrap().to_string();
    assert_ne!(first, second);
    assert_eq!(state(&first), 401);
    assert_eq!(state(&second), 200);
    // Nothing reads it back afterwards.
    let st = get(&format!("{}/admin/api/state", s.url()), &[("x-admin-token", &second)], T).unwrap().text();
    assert!(!st.contains(&second));
    e.remove_admin_key().unwrap();
    assert_eq!(get(&format!("{}/admin/api/state", s.url()), &[], T).unwrap().status, 200, "this computer opens it without a key");
}

#[test]
fn api_keys_show_again_with_the_admin_key() {
    let (e, s, _) = setup("reveal");
    let k = e.create_key("Phone", true, &[]).unwrap();
    // Neither an admin key nor two-step codes yet: no way to show it again.
    assert!(e.reveal_key(&k.id, &Proof { admin_key: "x".into(), ..Default::default() }).is_err());
    let admin = e.generate_admin_key().unwrap();
    let url = format!("{}/admin/api/keys/{}/reveal", s.url(), k.id);
    let h = [("x-admin-token", admin.as_str())];
    let r = post_json(&url, &h, &json!({}), T).unwrap();
    assert_eq!(r.status, 403, "the panel's own key alone isn't enough: it must be typed again");
    let r = post_json(&url, &h, &json!({"admin_key":"nope"}), T).unwrap();
    assert_eq!(r.status, 403);
    let r = post_json(&url, &h, &json!({"admin_key": admin}), T).unwrap();
    assert_eq!(r.status, 200);
    assert_eq!(r.json().unwrap()["key"], k.key);
}

#[test]
fn api_keys_show_again_with_a_two_step_code() {
    let (e, _s, _) = setup("totp");
    let k = e.create_key("Phone", true, &[]).unwrap();
    let start = e.totp_start();
    let secret = start["secret"].as_str().unwrap().to_string();
    assert!(start["uri"].as_str().unwrap().starts_with("otpauth://totp/"));
    assert!(!start["qr"].as_array().unwrap().is_empty());
    assert!(!e.config().totp_enabled, "nothing changes until a code is confirmed");
    assert!(e.totp_confirm("12345").is_err(), "codes are 6 digits");
    let now = keys::now_secs();
    e.totp_confirm(&keys::totp_code(&secret, now).unwrap()).unwrap();
    assert!(e.config().totp_enabled);
    assert!(!serde_json::to_string(&e.state_json()).unwrap().contains(&secret), "the secret never reaches the panel");

    // The code for the next 30 seconds works once; using it twice is refused.
    let code = keys::totp_code(&secret, now + 30).unwrap();
    let full = e.reveal_key(&k.id, &Proof { code: code.clone(), ..Default::default() }).unwrap();
    assert_eq!(full, k.key);
    assert!(e.reveal_key(&k.id, &Proof { code, ..Default::default() }).is_err());

    // Turning it off needs proof too.
    assert!(e.totp_off(&Proof::default()).is_err());
    let admin = e.generate_admin_key().unwrap();
    e.totp_off(&Proof { admin_key: admin, ..Default::default() }).unwrap();
    assert!(!e.config().totp_enabled);
    assert!(e.config().totp_secret.is_empty());
}

#[test]
fn wrong_tries_pause_showing_keys() {
    let (e, _s, _) = setup("lock");
    let k = e.create_key("Phone", true, &[]).unwrap();
    let admin = e.generate_admin_key().unwrap();
    for _ in 0..5 {
        assert!(e.reveal_key(&k.id, &Proof { admin_key: "wrong".into(), ..Default::default() }).is_err());
    }
    assert!(e.locked_secs() > 0);
    let err = e.reveal_key(&k.id, &Proof { admin_key: admin, ..Default::default() }).unwrap_err();
    assert!(err.contains("Too many"), "{err}");
}

#[test]
fn older_settings_move_into_named_keys() {
    let mut cfg = Config::default();
    let log = temp_dir("migrate").join("spawns.log");
    cfg.endpoints = vec![fake_endpoint("gemini", "Gemini", "acp", &log)];
    cfg.api_token = "shared-old".into();
    cfg.admin_token = "admin-old".into();
    cfg.endpoints[0].token = "gem-old".into();
    cfg.normalize();
    assert!(cfg.api_token.is_empty() && cfg.admin_token.is_empty() && cfg.endpoints[0].token.is_empty());
    assert_eq!(cfg.api_keys.len(), 2);
    let main = cfg.api_key("shared-old").unwrap();
    assert!(main.all_endpoints);
    assert_eq!(main.name, "Main key");
    let gem = cfg.api_key("gem-old").unwrap();
    assert_eq!(gem.endpoints, vec!["gemini".to_string()]);
    assert_eq!(gem.name, "Gemini key");
    assert!(keys::admin_matches(&cfg.admin_key_hash, "admin-old"));
    // Running it again adds nothing.
    cfg.normalize();
    assert_eq!(cfg.api_keys.len(), 2);
    let saved = serde_json::to_string(&cfg).unwrap();
    assert!(!saved.contains("admin-old"));
    assert!(!saved.contains("\"api_token\""));
}

#[test]
fn two_step_codes_match_the_published_examples() {
    // RFC 6238's SHA-1 test secret ("12345678901234567890") and its 8-digit answers, cut to 6.
    let secret = keys::base32_encode(b"12345678901234567890");
    assert_eq!(keys::totp_code(&secret, 59).unwrap(), "287082");
    assert_eq!(keys::totp_code(&secret, 1111111109).unwrap(), "081804");
    assert_eq!(keys::totp_code(&secret, 1234567890).unwrap(), "005924");
    assert_eq!(keys::base32_decode(&secret).unwrap(), b"12345678901234567890");
    assert_eq!(keys::totp_step(&secret, "287 082", 59), Some(1));
    assert_eq!(keys::totp_step(&secret, "287082", 59 + 90), None);
    assert!(keys::same("abc", "abc") && !keys::same("abc", "abd") && !keys::same("abc", "ab"));
}
