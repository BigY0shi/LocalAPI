//! Tailscale sharing: reading `tailscale status/serve status` output and the commands used.
use localapi::tailscale::{parse_state, serve_args};

const STATUS: &str = r#"{"BackendState":"Running","Self":{"DNSName":"pc.tail-net.ts.net.","Online":true}}"#;

#[test]
fn off_when_only_another_app_is_shared_on_443() {
    let serve = r#"{"TCP":{"443":{"HTTPS":true}},"Web":{"pc.tail-net.ts.net:443":{"Handlers":{"/":{"Proxy":"http://127.0.0.1:7317"}}}}}"#;
    let st = parse_state(STATUS, serve, 4141, 8443);
    assert!(st.running && !st.serving);
    assert_eq!(st.dns_name, "pc.tail-net.ts.net");
    assert!(st.port_taken_by.is_none(), "443 belongs to another app but LocalAPI uses 8443");
    assert!(st.note.starts_with("Off."));
}

#[test]
fn on_when_localapi_is_shared() {
    let serve = r#"{"Web":{"pc.tail-net.ts.net:443":{"Handlers":{"/":{"Proxy":"http://127.0.0.1:7317"}}},
                    "pc.tail-net.ts.net:8443":{"Handlers":{"/":{"Proxy":"http://127.0.0.1:4141"}}}}}"#;
    let st = parse_state(STATUS, serve, 4141, 8443);
    assert!(st.serving);
    assert_eq!(st.url.as_deref(), Some("https://pc.tail-net.ts.net:8443"));
}

#[test]
fn port_taken_by_something_else_is_reported() {
    let serve = r#"{"Web":{"pc.tail-net.ts.net:8443":{"Handlers":{"/":{"Proxy":"http://127.0.0.1:9000"}}}}}"#;
    let st = parse_state(STATUS, serve, 4141, 8443);
    assert!(!st.serving);
    assert_eq!(st.port_taken_by.as_deref(), Some("http://127.0.0.1:9000"));
}

#[test]
fn not_connected_and_empty_serve() {
    let st = parse_state(r#"{"BackendState":"NeedsLogin"}"#, "{}", 4141, 8443);
    assert!(!st.running && !st.serving);
    assert!(st.note.contains("not connected"));
}

#[test]
fn commands_leave_the_main_address_alone() {
    assert_eq!(serve_args(4141, 8443, true), ["serve", "--bg", "--https=8443", "http://127.0.0.1:4141"]);
    assert_eq!(serve_args(4141, 8443, false), ["serve", "--https=8443", "off"]);
}

fn get(port: u16, extra: &str) -> String {
    use std::io::{Read, Write};
    let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    write!(s, "GET /admin/api/state HTTP/1.1\r\nHost: localhost\r\n{extra}Connection: close\r\n\r\n").unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    out
}

#[test]
fn requests_forwarded_by_tailscale_need_the_admin_key() {
    // Certificates for the test go to a test folder, never the real settings folder.
    std::env::set_var("LOCALAPI_TLS_DIR", std::env::temp_dir().join(format!("localapi-test-tls-{}", std::process::id())));
    let engine = localapi::engine::Engine::new(localapi::config::Config::default());
    let h = localapi::server::start(engine, "127.0.0.1", 0).unwrap();
    let port = h.addr.port();
    assert!(get(port, "").starts_with("HTTP/1.1 200"), "this computer opens the panel");
    let fwd = get(port, "Tailscale-User-Login: someone@example.com\r\nX-Forwarded-For: 100.64.0.2\r\n");
    assert!(fwd.starts_with("HTTP/1.1 401"), "a forwarded request must not count as this computer: {fwd}");
}
