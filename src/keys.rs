//! Keys: random API keys, the hashed admin key and two-step codes (TOTP, RFC 6238, the
//! 6-digit codes authenticator apps show).
//!
//! The admin key is stored only as a SHA-256 hash plus its first few characters, so after it
//! is made it can never be shown again. API keys are kept in the settings file (on this
//! computer only) so they can be shown again, but only to someone who gives the admin key or a
//! two-step code.

use ring::rand::SecureRandom;

/// How many characters of a key stay visible once it is hidden.
pub const VISIBLE: usize = 9;

fn random_bytes(n: usize) -> Vec<u8> {
    let mut b = vec![0u8; n];
    ring::rand::SystemRandom::new().fill(&mut b).expect("the system random number generator");
    b
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

pub fn now_secs() -> u64 {
    now_ms() / 1000
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// A new random key, e.g. `lapi-3f9a…` (128 bits of randomness).
pub fn new_key(prefix: &str) -> String {
    format!("{prefix}{}", hex(&random_bytes(16)))
}

pub fn new_api_key() -> String {
    new_key("lapi-")
}

pub fn new_admin_key() -> String {
    new_key("lapi-admin-")
}

/// A short random id for a key record.
pub fn new_id() -> String {
    new_key("key_")[..16].to_string()
}

pub fn sha256_hex(s: &str) -> String {
    hex(ring::digest::digest(&ring::digest::SHA256, s.as_bytes()).as_ref())
}

/// The first characters of a key followed by an ellipsis (never more than half of a short key).
pub fn hint(key: &str) -> String {
    let n = key.chars().count();
    let start: String = key.chars().take(VISIBLE.min(n / 2)).collect();
    format!("{start}…")
}

/// Compare without leaking where the first difference is.
pub fn same(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Whether `key` is the admin key whose hash is `hash`.
pub fn admin_matches(hash: &str, key: &str) -> bool {
    !hash.is_empty() && !key.trim().is_empty() && same(hash, &sha256_hex(key.trim()))
}

// ---------------------------------------------------------------- two-step codes

const B32: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

pub fn base32_encode(data: &[u8]) -> String {
    let mut out = String::new();
    let (mut buf, mut bits) = (0u32, 0u32);
    for &b in data {
        buf = (buf << 8) | b as u32;
        bits += 8;
        while bits >= 5 {
            out.push(B32[((buf >> (bits - 5)) & 31) as usize] as char);
            bits -= 5;
        }
    }
    if bits > 0 {
        out.push(B32[((buf << (5 - bits)) & 31) as usize] as char);
    }
    out
}

pub fn base32_decode(s: &str) -> Option<Vec<u8>> {
    let mut out = vec![];
    let (mut buf, mut bits) = (0u32, 0u32);
    for c in s.chars().filter(|c| !c.is_whitespace() && *c != '=' && *c != '-') {
        let v = B32.iter().position(|&x| x as char == c.to_ascii_uppercase())? as u32;
        buf = (buf << 5) | v;
        bits += 5;
        if bits >= 8 {
            out.push((buf >> (bits - 8)) as u8);
            bits -= 8;
        }
    }
    Some(out)
}

/// A new two-step secret (160 bits, base32 as authenticator apps expect).
pub fn new_totp_secret() -> String {
    base32_encode(&random_bytes(20))
}

/// The 6-digit code for `secret` at unix time `t` (30-second steps, SHA-1, as every app uses).
pub fn totp_code(secret: &str, t: u64) -> Option<String> {
    Some(hotp(&base32_decode(secret)?, t / 30))
}

fn hotp(key: &[u8], counter: u64) -> String {
    let k = ring::hmac::Key::new(ring::hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY, key);
    let mac = ring::hmac::sign(&k, &counter.to_be_bytes());
    let h = mac.as_ref();
    let o = (h[19] & 0x0f) as usize;
    let n = ((h[o] as u32 & 0x7f) << 24) | ((h[o + 1] as u32) << 16) | ((h[o + 2] as u32) << 8) | h[o + 3] as u32;
    format!("{:06}", n % 1_000_000)
}

/// The 30-second step a code matches (this one, or one either side for clock drift).
pub fn totp_step(secret: &str, code: &str, t: u64) -> Option<u64> {
    let code: String = code.chars().filter(|c| c.is_ascii_digit()).collect();
    if code.len() != 6 {
        return None;
    }
    let key = base32_decode(secret)?;
    let now = t / 30;
    [now.saturating_sub(1), now, now + 1].into_iter().find(|&s| same(&hotp(&key, s), &code))
}

/// The address authenticator apps read from the QR code.
pub fn otpauth_uri(secret: &str) -> String {
    format!("otpauth://totp/LocalAPI:Keys?secret={secret}&issuer=LocalAPI&algorithm=SHA1&digits=6&period=30")
}

/// The QR code for `text` as rows of dark (true) and light (false) squares.
pub fn qr_rows(text: &str) -> Vec<Vec<bool>> {
    let Ok(code) = qrcode::QrCode::new(text.as_bytes()) else { return vec![] };
    let w = code.width();
    let colors = code.to_colors();
    colors.chunks(w).map(|r| r.iter().map(|c| *c == qrcode::Color::Dark).collect()).collect()
}
