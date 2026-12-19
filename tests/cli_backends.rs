//! Both live-session protocols against the fake agent binary.
mod common;
use common::*;
use localapi::config::SessionMode;
use localapi::engine::ChatOpts;
use localapi::protocol::{ChatRequest, Msg, Role, StopReason};

fn run_protocol_suite(protocol: &str) {
    let log = temp_dir(protocol).join("spawns.log");
    let e = engine_with(vec![fake_endpoint("bot", "Bot", protocol, &log)]);
    let b = e.backend("bot").unwrap();

    // First message opens one live session.
    let r1 = e.chat(&b, &user("hello there"), &ChatOpts::default(), &mut |_| {}).unwrap();
    assert_eq!(r1.text, "[Bot turn 1] hello there");
    assert_eq!(spawns(&log), 1);

    // The follow-up goes into the same process: turn 2, no new start.
    let follow = ChatRequest {
        messages: vec![Msg::user("hello there"), Msg::assistant(r1.text.clone()), Msg::user("and again")],
        ..Default::default()
    };
    let r2 = e.chat(&b, &follow, &ChatOpts::default(), &mut |_| {}).unwrap();
    assert_eq!(r2.text, "[Bot turn 2] and again");
    assert_eq!(spawns(&log), 1, "a follow-up must not start a new agent");

    // A different conversation gets its own session.
    let r3 = e.chat(&b, &user("separate chat"), &ChatOpts::default(), &mut |_| {}).unwrap();
    assert_eq!(r3.text, "[Bot turn 1] separate chat");
    assert_eq!(spawns(&log), 2);
    assert_eq!(b.live_sessions(), 2);

    // Streaming pieces add up to the final text.
    let mut streamed = String::new();
    let follow2 = ChatRequest {
        messages: vec![Msg::user("separate chat"), Msg::assistant(r3.text.clone()), Msg::user("stream me")],
        ..Default::default()
    };
    let r4 = e.chat(&b, &follow2, &ChatOpts { stream: true, ..Default::default() }, &mut |d| streamed.push_str(d)).unwrap();
    assert_eq!(streamed, r4.text);
    assert_eq!(r4.text, "[Bot turn 2] stream me");

    // Tool calls round trip, still in the same session.
    let mut treq = user("CALL_TOOL:get_weather");
    treq.tools = vec![weather_tool()];
    let t1 = e.chat(&b, &treq, &ChatOpts::default(), &mut |_| {}).unwrap();
    assert_eq!(t1.stop, StopReason::ToolUse);
    assert_eq!(t1.tool_calls.len(), 1);
    assert_eq!(t1.tool_calls[0].name, "get_weather");
    assert_eq!(t1.tool_calls[0].arguments["city"], "Paris");
    assert!(!t1.text.contains("<tool_call>"));
    let before = spawns(&log);
    let mut am = Msg::assistant(t1.text.clone());
    am.tool_calls = t1.tool_calls.clone();
    let mut tool_msg = Msg::new(Role::Tool, "Sunny, 21C");
    tool_msg.tool_call_id = Some(t1.tool_calls[0].id.clone());
    let mut treq2 = ChatRequest { messages: vec![Msg::user("CALL_TOOL:get_weather"), am, tool_msg], ..Default::default() };
    treq2.tools = vec![weather_tool()];
    let t2 = e.chat(&b, &treq2, &ChatOpts::default(), &mut |_| {}).unwrap();
    assert_eq!(t2.text, "The tool answered: Sunny, 21C");
    assert_eq!(t2.stop, StopReason::EndTurn);
    assert_eq!(spawns(&log), before, "tool results go to the same session");

    // Restart closes sessions.
    assert!(e.restart("bot"));
    assert_eq!(b.live_sessions(), 0);
    let s = b.stats.lock().unwrap();
    assert!(s.requests >= 6);
    assert_eq!(s.errors, 0);
}

#[test]
fn claude_stream_protocol() {
    run_protocol_suite("claude");
}

#[test]
fn agent_client_protocol() {
    run_protocol_suite("acp");
}

#[test]
fn claude_continue_last_session_on_first_open() {
    let log = temp_dir("cont").join("spawns.log");
    let mut ep = fake_endpoint("c", "C", "claude", &log);
    ep.session_mode = SessionMode::ContinueLast;
    let e = engine_with(vec![ep]);
    let b = e.backend("c").unwrap();
    let r = e.chat(&b, &user("hi"), &ChatOpts::default(), &mut |_| {}).unwrap();
    assert_eq!(r.text, "[C turn 1 resumed:last] hi");
    // Later conversations are new sessions.
    let r2 = e.chat(&b, &user("other"), &ChatOpts::default(), &mut |_| {}).unwrap();
    assert_eq!(r2.text, "[C turn 1] other");
}

#[test]
fn acp_resume_and_permission() {
    let log = temp_dir("acpres").join("spawns.log");
    let mut ep = fake_endpoint("g", "G", "acp", &log);
    ep.session_mode = SessionMode::Resume;
    ep.resume_id = "abc123".into();
    let e = engine_with(vec![ep]);
    let b = e.backend("g").unwrap();
    let r = e.chat(&b, &user("hi"), &ChatOpts::default(), &mut |_| {}).unwrap();
    assert_eq!(r.text, "[G turn 1 resumed:abc123] hi");
    let r2 = e.chat(&b, &user("NEEDS_PERMISSION please"), &ChatOpts::default(), &mut |_| {}).unwrap();
    assert_eq!(r2.text, "Permission granted, file read.");
}

#[test]
fn memory_files_carry_over_from_the_agent_home() {
    let dir = temp_dir("mem");
    std::fs::write(dir.join("MEMORY.md"), "the user likes dark mode").unwrap();
    let log = dir.join("spawns.log");
    let mut ep = fake_endpoint("m", "M", "claude", &log);
    ep.env.push(("FAKE_AGENT_HOME".into(), dir.display().to_string()));
    let e = engine_with(vec![ep]);
    let b = e.backend("m").unwrap();
    let r = e.chat(&b, &user("What do you remember?"), &ChatOpts::default(), &mut |_| {}).unwrap();
    assert_eq!(r.text, "I remember: the user likes dark mode");
}

#[test]
fn failing_agent_reports_an_error() {
    let log = temp_dir("fail").join("spawns.log");
    let mut ep = fake_endpoint("f", "F", "claude", &log);
    ep.args.push("--fail-start".into());
    let e = engine_with(vec![ep]);
    let b = e.backend("f").unwrap();
    let r = e.chat(&b, &user("hi"), &ChatOpts::default(), &mut |_| {});
    let msg = r.unwrap_err();
    assert!(msg.contains("exited") || msg.contains("stopped listening"), "{msg}");
    assert_eq!(b.stats.lock().unwrap().errors, 1);
    assert_eq!(b.status(), localapi::engine::Status::Trouble);
}

#[test]
fn missing_program_is_a_clear_error() {
    let log = temp_dir("missing").join("spawns.log");
    let mut ep = fake_endpoint("x", "X", "claude", &log);
    ep.command = "C:/definitely/not/here/agent.exe".into();
    let e = engine_with(vec![ep]);
    let b = e.backend("x").unwrap();
    let r = e.chat(&b, &user("hi"), &ChatOpts::default(), &mut |_| {});
    assert!(r.unwrap_err().contains("Could not start"));
}

#[test]
fn switched_off_endpoint_refuses() {
    let log = temp_dir("off").join("spawns.log");
    let mut ep = fake_endpoint("o", "O", "claude", &log);
    ep.enabled = false;
    let e = engine_with(vec![ep]);
    let b = e.backend("o").unwrap();
    assert!(e.chat(&b, &user("hi"), &ChatOpts::default(), &mut |_| {}).is_err());
    assert_eq!(spawns(&log), 0);
}
