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
    /// Optional extra key just for this endpoint.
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
            color: "#7c8cff".into(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Config {
    pub host: String,
    pub port: u16,
    /// Key every API call must send (empty = open).
    pub api_token: String,
    /// Key for the web control panel from other computers (empty = this computer only).
    pub admin_token: String,
    pub endpoints: Vec<EndpointConfig>,
    pub mastermind_enabled: bool,
    pub mastermind_style: ApiStyle,
    /// Let models see each other's previous answers in Mastermind.
    pub mastermind_shared_context: bool,
    pub start_server_on_launch: bool,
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
}

impl Default for Config {
    fn default() -> Self {
        Config {
            host: "127.0.0.1".into(),
            port: crate::DEFAULT_PORT,
            api_token: String::new(),
            admin_token: String::new(),
            endpoints: vec![],
            mastermind_enabled: true,
            mastermind_style: ApiStyle::OpenAI,
            mastermind_shared_context: true,
            start_server_on_launch: true,
            scanned_once: false,
            sharing_consent: Default::default(),
            mastermind_receipts_in_text: true,
            tailscale_https_port: 8443,
            offered_agents: vec![],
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

    pub fn base_url(&self) -> String {
        let host = if self.host == "0.0.0.0" { "127.0.0.1" } else { &self.host };
        format!("http://{}:{}", host, self.port)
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
