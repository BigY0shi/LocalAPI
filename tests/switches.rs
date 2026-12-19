//! Switching endpoints on/off, models in/out of the Mastermind room, and the new agents
//! (Antigravity `agy`, Hermes `hermes`).
mod common;
use common::*;
use localapi::config::DriverKind;
use localapi::engine::Engine;
use std::sync::Arc;

fn room(tag: &str) -> (Arc<Engine>, std::path::PathBuf) {
    let log = temp_dir(tag).join("spawns.log");
    let e = engine_with(vec![fake_endpoint("claude", "Claude", "claude", &log), fake_endpoint("gemini", "Gemini", "acp", &log)]);
    (e, log)
}

#[test]
fn a_model_out_of_the_room_is_not_asked() {
    let (e, _) = room("sw-room");
    e.switch_endpoint("gemini", None, Some(false)).unwrap();
    let o = e.mastermind(&user("hello room"), "w", &|_| {}).unwrap();
    assert_eq!(o.answers.len(), 1);
    assert_eq!(o.answers[0].id, "claude");
    // Even an @mention doesn't bring it back; the chat says why.
    let o = e.mastermind(&user("@claude @gemini both of you"), "w", &|_| {}).unwrap();
    assert_eq!(o.answers.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), vec!["claude"]);
    assert!(o.notices.iter().any(|n| n.contains("Gemini is switched off for Mastermind")), "{:?}", o.notices);
    let err = e.mastermind(&user("@gemini only you"), "w", &|_| {}).err().unwrap();
    assert!(err.contains("switched off for Mastermind"), "{err}");
    // Back in the room, it answers again.
    e.switch_endpoint("gemini", None, Some(true)).unwrap();
    assert_eq!(e.mastermind(&user("hello again"), "w", &|_| {}).unwrap().answers.len(), 2);
}

#[test]
fn a_switched_off_endpoint_refuses_and_leaves_the_room() {
    let (e, log) = room("sw-off");
    let b = e.backend("gemini").unwrap();
    e.chat(&b, &user("warm up"), &Default::default(), &mut |_| {}).unwrap();
    assert_eq!(spawns(&log), 1);
    let cfg = e.switch_endpoint("gemini", Some(false), None).unwrap();
    assert!(!cfg.enabled);
    assert!(!e.config().endpoint("gemini").unwrap().enabled, "kept in the settings");
    let b = e.backend("gemini").unwrap();
    let err = e.chat(&b, &user("are you there?"), &Default::default(), &mut |_| {}).err().unwrap();
    assert!(err.contains("switched off"), "{err}");
    let o = e.mastermind(&user("hello room"), "w", &|_| {}).unwrap();
    assert_eq!(o.answers.len(), 1, "an endpoint that's off isn't in the room");
    // On again: it answers.
    e.switch_endpoint("gemini", Some(true), None).unwrap();
    let b = e.backend("gemini").unwrap();
    assert!(e.chat(&b, &user("back?"), &Default::default(), &mut |_| {}).is_ok());
    assert!(e.switch_endpoint("nobody", Some(true), None).is_err());
}

#[test]
fn switch_route_on_the_admin_api() {
    use std::io::{Read, Write};
    let (e, _) = room("sw-api");
    let h = localapi::server::start(e.clone(), "127.0.0.1", 0).unwrap();
    let body = r#"{"in_mastermind":false}"#;
    let mut s = std::net::TcpStream::connect(("127.0.0.1", h.addr.port())).unwrap();
    write!(
        s,
        "POST /admin/api/endpoints/gemini/switch HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    assert!(out.starts_with("HTTP/1.1 200"), "{out}");
    assert!(!e.config().endpoint("gemini").unwrap().in_mastermind);
}

#[test]
fn finds_antigravity_and_hermes_with_live_sessions() {
    let home = temp_dir("sw-scan");
    let exe = if cfg!(windows) { ".exe" } else { "" };
    let agy_bin = home.join("AppData/Local/agy/bin");
    let hermes_bin = home.join("AppData/Local/hermes/bin");
    std::fs::create_dir_all(&agy_bin).unwrap();
    std::fs::create_dir_all(&hermes_bin).unwrap();
    std::fs::write(agy_bin.join(format!("agy{exe}")), "").unwrap();
    std::fs::write(hermes_bin.join(format!("hermes{exe}")), "").unwrap();
    // Antigravity's data: conversations and skills.
    std::fs::create_dir_all(home.join(".gemini/antigravity/conversations")).unwrap();
    std::fs::write(home.join(".gemini/antigravity/conversations/a.db"), "").unwrap();
    std::fs::create_dir_all(home.join(".antigravity/skills/one")).unwrap();
    // Hermes: signed in, with a memory file and a skill.
    let hh = home.join("AppData/Local/hermes");
    std::fs::write(hh.join("auth.json"), "{}").unwrap();
    std::fs::write(hh.join("SOUL.md"), "memory").unwrap();
    std::fs::create_dir_all(hh.join("skills/s1")).unwrap();

    let dirs = vec![agy_bin.clone(), hermes_bin.clone()];
    let found = localapi::scanner::scan_with(&home, &dirs, false);
    let agy = found.iter().find(|d| d.id == "agy").expect("Antigravity is known");
    assert!(agy.found);
    assert_eq!(agy.name, "Antigravity");
    assert_eq!(agy.suggested.driver, DriverKind::Acp);
    assert_eq!(agy.suggested.args, vec!["acp".to_string()]);
    assert_eq!(agy.suggested.mention, "agy");
    assert_eq!(agy.sessions, 1);
    assert_eq!(agy.skills, 1);
    assert_eq!(agy.login, localapi::scanner::LoginState::Unknown, "its sign-in lives in the keychain");
    let hermes = found.iter().find(|d| d.id == "hermes").expect("Hermes is known");
    assert!(hermes.found);
    assert_eq!(hermes.suggested.args, vec!["acp".to_string()]);
    assert_eq!(hermes.login, localapi::scanner::LoginState::LoggedIn);
    assert_eq!(hermes.memory_files, vec!["SOUL.md".to_string()]);
    assert_eq!(hermes.skills, 1);
    // Both live in the default search folders too.
    let defaults = localapi::scanner::default_search_dirs(&home);
    assert!(defaults.contains(&agy_bin) && defaults.contains(&hermes_bin));
}

#[test]
fn acp_agents_like_antigravity_keep_one_live_session() {
    // Antigravity and Hermes use the ACP driver; the fake CLI speaks ACP like `agy acp`.
    let log = temp_dir("sw-acp").join("spawns.log");
    let mut ep = fake_endpoint("agy", "Antigravity", "acp", &log);
    ep.mention = "agy".into();
    let e = engine_with(vec![ep]);
    let b = e.backend("agy").unwrap();
    let r1 = e.chat(&b, &user("first"), &Default::default(), &mut |_| {}).unwrap();
    let req = localapi::protocol::ChatRequest {
        messages: vec![localapi::protocol::Msg::user("first"), localapi::protocol::Msg::assistant(r1.text), localapi::protocol::Msg::user("second")],
        ..Default::default()
    };
    let r2 = e.chat(&b, &req, &Default::default(), &mut |_| {}).unwrap();
    assert!(r2.text.contains("turn 2"), "{}", r2.text);
    assert_eq!(spawns(&log), 1, "the same live session answered both");
}
