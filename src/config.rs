//! Settings: where LocalAPI listens, tokens, and one endpoint per agent.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApiStyle {
    OpenAI,
    Anthropic,
}

impl ApiStyle {
    pub fn label(self) -> &'static str {
        match self {
            ApiStyle::OpenAI => "OpenAI style",
            ApiStyle::Anthropic => "Anthropic style",
        }
    }
    /// The path a client should call for chats in this style.
    pub fn chat_path(self) -> &'static str {
        match self {
            ApiStyle::OpenAI => "/v1/chat/completions",
            ApiStyle::Anthropic => "/v1/messages",
        }
    }
}

/// How LocalAPI talks to an agent.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum DriverKind {
    /// Claude Code style: one long-lived process speaking stream-json on stdin/stdout.
    ClaudeStream,
    /// Agent Client Protocol (JSON-RPC over stdio): Gemini, Qwen, OpenCode, Copilot, codex-acp...
    Acp,
    /// A local OpenAI-compatible model server (Ollama, LM Studio...).
    OpenAiUpstream,
}

impl DriverKind {
    pub fn label(self) -> &'static str {
        match self {
            DriverKind::ClaudeStream => "Live stream session",
            DriverKind::Acp => "Agent Client Protocol",
            DriverKind::OpenAiUpstream => "Local model server",
        }
    }
}

/// Which history a new agent session starts from.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionMode {
    /// A new session (still with the agent's memory files and skills).
    New,
    /// Continue the most recent session from the agent's own history.
    ContinueLast,
    /// Resume a specific saved session id.
    Resume,
}

impl SessionMode {
    pub fn label(self) -> &'static str {
        match self {
            SessionMode::New => "New session",
            SessionMode::ContinueLast => "Continue last session",
            SessionMode::Resume => "Resume a session id",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct EndpointConfig {
    /// URL slug: `/claude/v1/chat/completions`.
    pub id: String,
    pub name: String,
    /// Name used with @ in Mastermind (without the @).
    pub mention: String,
    pub driver: DriverKind,
    /// Program to run (or base URL for a local model server).
    pub command: String,
    pub args: Vec<String>,
    /// Model name advertised on /v1/models (and passed upstream).
    pub model: String,
    pub style: ApiStyle,
    pub enabled: bool,
    pub in_mastermind: bool,
    pub session_mode: SessionMode,
    pub resume_id: String,
    /// Folder the agent runs in (empty = your home folder).
    pub workdir: String,
    /// Older versions' key just for this endpoint; moved into `Config::api_keys` on load.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub token: String,
    pub timeout_secs: u64,
    /// Most live sessions kept per endpoint (one per conversation).
    pub max_sessions: usize,
    pub env: Vec<(String, String)>,
    /// Accent colour (hex) used in the interface.
    pub color: String,
}

impl Default for EndpointConfig {
    fn default() -> Self {
        EndpointConfig {
            id: "agent".into(),
            name: "Agent".into(),
            mention: "agent".into(),
            driver: DriverKind::ClaudeStream,
            command: String::new(),
            args: vec![],
            model: "agent".into(),
            style: ApiStyle::OpenAI,
            enabled: true,
            in_mastermind: true,
            session_mode: SessionMode::New,
            resume_id: String::new(),
            workdir: String::new(),
            token: String::new(),
            timeout_secs: 600,
            max_sessions: 4,
            env: vec![],
            color: "#A592E8".into(),
        }
    }
}

/// The pseudo-endpoint an API key lists to use the Mastermind room.
pub const MASTERMIND_SCOPE: &str = "mastermind";

/// One API key and the endpoints it opens.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct ApiKey {
    pub id: String,
    /// What it's for, e.g. "Phone" or "Cursor on laptop".
    pub name: String,
    /// The secret itself (hidden in the windows until shown with the admin key or a two-step code).
    pub key: String,
    pub all_endpoints: bool,
    /// Endpoint ids it opens; `mastermind` for the Mastermind room.
    pub endpoints: Vec<String>,
    pub created_ms: u64,
    pub last_used_ms: u64,
}

impl ApiKey {
    pub fn allows(&self, endpoint: &str) -> bool {
        self.all_endpoints || self.endpoints.iter().any(|e| e.eq_ignore_ascii_case(endpoint))
    }

    pub fn hint(&self) -> String {
        crate::keys::hint(&self.key)
    }

    /// A copy safe to show: the secret cut to its first characters.
    pub fn hidden(&self) -> ApiKey {
        ApiKey { key: self.hint(), ..self.clone() }
    }
}

/// Endpoint colours offered in the interface: pastel purples of different depths, plus the pastel mint.
pub const LILAC_SWATCHES: [&str; 9] = ["#CDBBFF", "#B5A3F2", "#DED3FF", "#C2B0FA", "#9F8FDB", "#D6C9FF", "#A592E8", "#E9E0FF", "#A8DCC9"];

/// The colourful defaults older versions gave each agent, and the lilac shade that replaces each.
/// Colours someone picked themselves (anything not in this list) are kept.
const OLD_DEFAULT_COLORS: [(&str, &str); 19] = [
    ("#d4895f", "#CDBBFF"), ("#d9825b", "#CDBBFF"),
    ("#10a37f", "#B5A3F2"), ("#20a77f", "#B5A3F2"),
    ("#4f8cff", "#DED3FF"), ("#4f7dff", "#DED3FF"),
    ("#a78bfa", "#C2B0FA"), ("#a06cff", "#C2B0FA"),
    ("#f59e0b", "#9F8FDB"), ("#f5a524", "#9F8FDB"),
    ("#e5e7eb", "#D6C9FF"), ("#e6e6e6", "#D6C9FF"),
    ("#38bdf8", "#A592E8"), ("#38d3e8", "#A592E8"), ("#22d3ee", "#A592E8"),
    ("#f472b6", "#E9E0FF"), ("#f06292", "#E9E0FF"),
    ("#e2e8f0", "#8F80C4"), ("#60a5fa", "#B9AEE0"),
];

/// The lilac replacement for one of the old built-in colours, if it is one.
pub fn lilac_for_old_default(hex: &str) -> Option<&'static str> {
    let h = hex.trim();
    if h.eq_ignore_ascii_case("#7c8cff") {
        return Some("#A592E8");
    }
    OLD_DEFAULT_COLORS.iter().find(|(old, _)| old.eq_ignore_ascii_case(h)).map(|(_, new)| *new)
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Config {
    pub host: String,
    pub port: u16,
    /// API keys, each opening the endpoints it lists. None at all = every endpoint is open.
    pub api_keys: Vec<ApiKey>,
    /// SHA-256 of the admin key (the key itself is shown once, when it is made).
    pub admin_key_hash: String,
    /// The admin key's first characters, to recognise it.
    pub admin_key_hint: String,
    /// Two-step codes (an authenticator app) can show API keys again.
    pub totp_enabled: bool,
    pub totp_secret: String,
    /// Older versions' single API key; moved into `api_keys` on load.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub api_token: String,
    /// Older versions' plain admin key, or one set directly in a test; hashed on load.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub admin_token: String,
    pub endpoints: Vec<EndpointConfig>,
    pub mastermind_enabled: bool,
    pub mastermind_style: ApiStyle,
    /// Let models see each other's previous answers in Mastermind.
    pub mastermind_shared_context: bool,
    pub start_server_on_launch: bool,
    /// Closing the window keeps LocalAPI running in the system tray (by the clock).
    pub close_to_tray: bool,
    /// Minimizing the window tucks it into the system tray instead of the taskbar.
    pub minimize_to_tray: bool,
    pub scanned_once: bool,
    /// Per Mastermind workspace: may models see each other's messages?
    pub sharing_consent: std::collections::BTreeMap<String, crate::room::Consent>,
    /// End combined Mastermind answers with their receipts.
    pub mastermind_receipts_in_text: bool,
    /// The HTTPS port Tailscale shares LocalAPI on (kept off 443 so other shared apps stay as they are).
    pub tailscale_https_port: u16,
    /// Agents already offered an endpoint once, so newly supported ones are added automatically
    /// but ones you removed don't come back.
    pub offered_agents: Vec<String>,
    /// Answer HTTPS as well as plain HTTP on the same port (on by default).
    pub https: bool,
    /// Your own certificate and key (PEM files). Empty = LocalAPI's local certificate.
    pub tls_cert_file: String,
    pub tls_key_file: String,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            host: "127.0.0.1".into(),
            port: crate::DEFAULT_PORT,
            api_keys: vec![],
            admin_key_hash: String::new(),
            admin_key_hint: String::new(),
            totp_enabled: false,
            totp_secret: String::new(),
            api_token: String::new(),
            admin_token: String::new(),
            endpoints: vec![],
            mastermind_enabled: true,
            mastermind_style: ApiStyle::OpenAI,
            mastermind_shared_context: true,
            start_server_on_launch: true,
            close_to_tray: false,
            minimize_to_tray: false,
            scanned_once: false,
            sharing_consent: Default::default(),
            mastermind_receipts_in_text: true,
            tailscale_https_port: 8443,
            offered_agents: vec![],
            https: true,
            tls_cert_file: String::new(),
            tls_key_file: String::new(),
        }
    }
}

impl Config {
    pub fn path() -> PathBuf {
        if let Ok(p) = std::env::var("LOCALAPI_CONFIG") {
            return PathBuf::from(p);
        }
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("LocalAPI")
            .join("config.json")
    }

    pub fn load() -> Config {
        Self::load_from(&Self::path())
    }

    pub fn load_from(path: &std::path::Path) -> Config {
        match std::fs::read_to_string(path) {
            Ok(s) => serde_json::from_str(&s).unwrap_or_default(),
            Err(_) => Config::default(),
        }
    }

    pub fn save(&self) -> std::io::Result<()> {
        self.save_to(&Self::path())
    }

    pub fn save_to(&self, path: &std::path::Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(self).unwrap_or_default())?;
        std::fs::rename(&tmp, path)
    }

    pub fn endpoint(&self, id: &str) -> Option<&EndpointConfig> {
        self.endpoints.iter().find(|e| e.id.eq_ignore_ascii_case(id))
    }

    /// The main address: https:// when HTTPS is on.
    pub fn base_url(&self) -> String {
        if self.https {
            self.url_with("https")
        } else {
            self.http_url()
        }
    }

    /// The plain http:// address (always answered on the same port).
    pub fn http_url(&self) -> String {
        self.url_with("http")
    }

    fn url_with(&self, scheme: &str) -> String {
        let host = if self.host == "0.0.0.0" || self.host.is_empty() { "127.0.0.1" } else { &self.host };
        format!("{scheme}://{}:{}", host, self.port)
    }

    /// Give every endpoint a unique, URL-safe id.
    pub fn normalize(&mut self) {
        let mut seen: Vec<String> = vec!["v1".into(), "mastermind".into(), "admin".into(), "health".into()];
        for e in &mut self.endpoints {
            let mut id = slug(&e.id);
            if id.is_empty() {
                id = slug(&e.name);
            }
            if id.is_empty() {
                id = "agent".into();
            }
            let base = id.clone();
            let mut n = 2;
            while seen.contains(&id) {
                id = format!("{base}-{n}");
                n += 1;
            }
            seen.push(id.clone());
            e.id = id;
            if e.mention.trim().is_empty() {
                e.mention = e.id.clone();
            }
            e.mention = slug(&e.mention);
            if e.max_sessions == 0 {
                e.max_sessions = 1;
            }
            if e.timeout_secs == 0 {
                e.timeout_secs = 600;
            }
            if let Some(new) = lilac_for_old_default(&e.color) {
                e.color = new.into();
            }
        }
        self.migrate_keys();
    }

    /// Move older versions' keys into the new places: the shared key and each endpoint's own key
    /// become named API keys, and a plain admin key is replaced by its hash.
    fn migrate_keys(&mut self) {
        let now = crate::keys::now_ms();
        let old = std::mem::take(&mut self.api_token);
        if !old.trim().is_empty() && !self.api_keys.iter().any(|k| k.key == old.trim()) {
            self.api_keys.push(ApiKey {
                id: crate::keys::new_id(),
                name: "Main key".into(),
                key: old.trim().into(),
                all_endpoints: true,
                endpoints: vec![],
                created_ms: now,
                last_used_ms: 0,
            });
        }
        for e in &mut self.endpoints {
            let old = std::mem::take(&mut e.token);
            if !old.trim().is_empty() && !self.api_keys.iter().any(|k| k.key == old.trim()) {
                self.api_keys.push(ApiKey {
                    id: crate::keys::new_id(),
                    name: format!("{} key", e.name),
                    key: old.trim().into(),
                    all_endpoints: false,
                    endpoints: vec![e.id.clone()],
                    created_ms: now,
                    last_used_ms: 0,
                });
            }
        }
        let old = std::mem::take(&mut self.admin_token);
        if !old.trim().is_empty() {
            self.admin_key_hash = crate::keys::sha256_hex(old.trim());
            self.admin_key_hint = crate::keys::hint(old.trim());
        }
        for k in &mut self.api_keys {
            if k.id.is_empty() {
                k.id = crate::keys::new_id();
            }
            k.name = k.name.trim().to_string();
            if k.name.is_empty() {
                k.name = "API key".into();
            }
        }
        if self.totp_secret.is_empty() {
            self.totp_enabled = false;
        }
    }

    /// The API key that is exactly `key`, if any.
    pub fn api_key(&self, key: &str) -> Option<&ApiKey> {
        let key = key.trim();
        if key.is_empty() {
            return None;
        }
        self.api_keys.iter().find(|k| crate::keys::same(&k.key, key))
    }

    /// A copy safe to show or send to the web panel: API keys cut to their first characters,
    /// and no admin hash or two-step secret.
    pub fn redacted(&self) -> Config {
        let mut c = self.clone();
        c.api_keys = self.api_keys.iter().map(ApiKey::hidden).collect();
        c.admin_key_hash = String::new();
        c.totp_secret = String::new();
        c.api_token = String::new();
        c.admin_token = String::new();
        for e in &mut c.endpoints {
            e.token = String::new();
        }
        c
    }

    /// Keep the keys, admin key and two-step setup of `old`: ordinary settings saves never
    /// change them (they change only through the key actions, which check who is asking).
    pub fn keep_secrets_from(&mut self, old: &Config) {
        self.api_keys = old.api_keys.clone();
        self.admin_key_hash = old.admin_key_hash.clone();
        self.admin_key_hint = old.admin_key_hint.clone();
        self.totp_enabled = old.totp_enabled;
        self.totp_secret = old.totp_secret.clone();
        self.api_token = String::new();
        self.admin_token = String::new();
        for e in &mut self.endpoints {
            e.token = String::new();
        }
    }
}

pub fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.trim().trim_start_matches('@').chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if (c == '-' || c == '_' || c == ' ' || c == '.') && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_string()
}
