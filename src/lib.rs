//! LocalAPI core library: agent discovery, persistent CLI sessions, the
//! OpenAI / Anthropic compatible HTTP API and the Mastermind group chat.
//! The native window (src/main.rs) and the web panel (web/index.html) both
//! sit on top of this.

pub mod backend;
pub mod config;
pub mod drivers;
pub mod engine;
pub mod gate;
pub mod http;
pub mod keys;
pub mod protocol;
pub mod room;
pub mod scanner;
pub mod server;
pub mod startup;
pub mod tailscale;
pub mod tls;
pub mod tools;

/// The web control panel, served at `/`.
pub const INDEX_HTML: &str = include_str!("../web/index.html");

/// Default port the API listens on.
pub const DEFAULT_PORT: u16 = 4141;

/// Seconds since the unix epoch.
pub fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Milliseconds since the unix epoch.
pub fn now_millis() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

/// A short random-ish id (no extra crates needed).
pub fn short_id(prefix: &str) -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(1);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let t = now_millis() as u64;
    let mut x = t ^ (n.wrapping_mul(0x9E37_79B9_7F4A_7C15)) ^ (std::process::id() as u64) << 20;
    x ^= x >> 33;
    x = x.wrapping_mul(0xff51_afd7_ed55_8ccd);
    x ^= x >> 33;
    format!("{prefix}{:012x}", x & 0xffff_ffff_ffff)
}
