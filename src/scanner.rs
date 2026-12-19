//! Finds the AI command-line agents and local model servers on this computer,
//! with their login state and the memory, skills and history they carry.

use crate::config::{ApiStyle, DriverKind, EndpointConfig, SessionMode};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// What LocalAPI knows about one kind of agent.
pub struct KnownAgent {
    pub id: &'static str,
    pub name: &'static str,
    pub vendor: &'static str,
    /// Program names to look for (without extension).
    pub exes: &'static [&'static str],
    pub driver: DriverKind,
    /// Arguments that start its persistent protocol.
    pub args: &'static [&'static str],
    /// Its folder inside your home folder.
    pub home_dir: &'static str,
    /// Files that exist once you have logged in.
    pub cred_files: &'static [&'static str],
    pub memory_files: &'static [&'static str],
    pub skills_dir: Option<&'static str>,
    pub sessions_dir: Option<&'static str>,
    /// File type of one saved session ("jsonl", "db"...).
    pub sessions_ext: &'static str,
    /// Arguments that start its login in a console window.
    pub login_args: &'static [&'static str],
    pub model: &'static str,
    pub color: &'static str,
}

pub const KNOWN_AGENTS: &[KnownAgent] = &[
    KnownAgent {
        id: "claude",
        name: "Claude Code",
        vendor: "Anthropic",
        exes: &["claude"],
        driver: DriverKind::ClaudeStream,
        args: &["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose"],
        home_dir: ".claude",
        cred_files: &[".credentials.json", "../.claude.json"],
        memory_files: &["CLAUDE.md"],
        skills_dir: Some("skills"),
        sessions_dir: Some("projects"),
        sessions_ext: "jsonl",
        login_args: &["/login"],
        model: "claude-code",
        color: "#CDBBFF",
    },
    KnownAgent {
        id: "codex",
        name: "Codex CLI",
        vendor: "OpenAI",
        exes: &["codex-acp", "codex"],
        driver: DriverKind::Acp,
        args: &[],
        home_dir: ".codex",
        cred_files: &["auth.json"],
        memory_files: &["AGENTS.md"],
        skills_dir: Some("skills"),
        sessions_dir: Some("sessions"),
        sessions_ext: "jsonl",
        login_args: &["login"],
        model: "codex",
        color: "#B5A3F2",
    },
    KnownAgent {
        id: "gemini",
        name: "Gemini CLI",
        vendor: "Google",
        exes: &["gemini"],
        driver: DriverKind::Acp,
        args: &["--experimental-acp"],
        home_dir: ".gemini",
        cred_files: &["oauth_creds.json", "google_accounts.json"],
        memory_files: &["GEMINI.md"],
        skills_dir: Some("extensions"),
        sessions_dir: Some("tmp"),
        sessions_ext: "jsonl",
        login_args: &[],
        model: "gemini-cli",
        color: "#DED3FF",
    },
    KnownAgent {
        id: "qwen",
        name: "Qwen Code",
        vendor: "Alibaba",
        exes: &["qwen"],
        driver: DriverKind::Acp,
        args: &["--experimental-acp"],
        home_dir: ".qwen",
        cred_files: &["oauth_creds.json"],
        memory_files: &["QWEN.md"],
        skills_dir: Some("extensions"),
        sessions_dir: Some("tmp"),
        sessions_ext: "jsonl",
        login_args: &[],
        model: "qwen-code",
        color: "#C2B0FA",
    },
    KnownAgent {
        id: "opencode",
        name: "OpenCode",
        vendor: "SST",
        exes: &["opencode"],
        driver: DriverKind::Acp,
        args: &["acp"],
        home_dir: ".local/share/opencode",
        cred_files: &["auth.json"],
        memory_files: &["../../../.config/opencode/AGENTS.md"],
        skills_dir: None,
        sessions_dir: Some("storage"),
        sessions_ext: "jsonl",
        login_args: &["auth", "login"],
        model: "opencode",
        color: "#9F8FDB",
    },
    KnownAgent {
        id: "copilot",
        name: "GitHub Copilot CLI",
        vendor: "GitHub",
        exes: &["copilot"],
        driver: DriverKind::Acp,
        args: &["--acp"],
        home_dir: ".copilot",
        cred_files: &["config.json"],
        memory_files: &[],
        skills_dir: None,
        sessions_dir: Some("session-state"),
        sessions_ext: "jsonl",
        login_args: &[],
        model: "copilot-cli",
        color: "#D6C9FF",
    },
    KnownAgent {
        id: "agy",
        name: "Antigravity",
        vendor: "Google",
        exes: &["agy"],
        driver: DriverKind::Acp,
        args: &["acp"],
        home_dir: ".gemini/antigravity",
        // Antigravity keeps its sign-in in the system keychain, so it can't be read from a file.
        cred_files: &[],
        memory_files: &["../GEMINI.md"],
        skills_dir: Some("../../.antigravity/skills"),
        sessions_dir: Some("conversations"),
        sessions_ext: "db",
        login_args: &["login"],
        model: "antigravity",
        color: "#A592E8",
    },
    KnownAgent {
        id: "hermes",
        name: "Hermes Agent",
        vendor: "Nous Research",
        exes: &["hermes"],
        driver: DriverKind::Acp,
        args: &["acp"],
        home_dir: "AppData/Local/hermes",
        cred_files: &["auth.json", "../../Roaming/hermes/native-oauth-tokens.json"],
        memory_files: &["SOUL.md", "memories/MEMORY.md", "memories/USER.md"],
        skills_dir: Some("skills"),
        sessions_dir: Some("sessions"),
        sessions_ext: "jsonl",
        login_args: &["acp", "--setup"],
        model: "hermes",
        color: "#E9E0FF",
    },
];

#[derive(Serialize, Clone, Debug, PartialEq)]
pub enum LoginState {
    LoggedIn,
    NotLoggedIn,
    NotNeeded,
    Unknown,
}

impl LoginState {
    pub fn label(&self) -> &'static str {
        match self {
            LoginState::LoggedIn => "Signed in",
            LoginState::NotLoggedIn => "Not signed in",
            LoginState::NotNeeded => "No sign-in needed",
            LoginState::Unknown => "Unknown",
        }
    }
}

#[derive(Serialize, Clone, Debug)]
pub struct Detected {
    pub id: String,
    pub name: String,
    pub vendor: String,
    pub path: Option<PathBuf>,
    pub found: bool,
    pub login: LoginState,
    pub config_dir: Option<PathBuf>,
    pub memory_files: Vec<String>,
    pub skills: usize,
    pub sessions: usize,
    pub notes: Vec<String>,
    pub login_args: Vec<String>,
    pub suggested: EndpointConfig,
}

/// Search folders: PATH plus the usual places npm, bun, cargo and pipx put programs.
pub fn default_search_dirs(home: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    let extra = [
        home.join("AppData").join("Roaming").join("npm"),
        home.join(".local").join("bin"),
        home.join(".bun").join("bin"),
        home.join(".cargo").join("bin"),
        home.join(".opencode").join("bin"),
        home.join("scoop").join("shims"),
        home.join("AppData").join("Local").join("agy").join("bin"),
        home.join("AppData").join("Local").join("hermes").join("bin"),
        home.join(".npm-global").join("bin"),
    ];
    for d in extra {
        if !dirs.contains(&d) {
            dirs.push(d);
        }
    }
    dirs
}

fn exe_names(base: &str) -> Vec<String> {
    if cfg!(windows) {
        vec![
            format!("{base}.exe"),
            format!("{base}.cmd"),
            format!("{base}.bat"),
            base.to_string(),
        ]
    } else {
        vec![base.to_string()]
    }
}

pub fn find_program(base: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    for d in dirs {
        for n in exe_names(base) {
            let p = d.join(&n);
            if p.is_file() {
                // Skip extension-less shell scripts on Windows when a runnable one exists.
                if cfg!(windows) && p.extension().is_none() {
                    continue;
                }
                return Some(p);
            }
        }
    }
    None
}

fn count_entries(dir: &Path, depth: usize, files_only_ext: Option<&str>, cap: usize) -> usize {
    let mut n = 0;
    let mut stack = vec![(dir.to_path_buf(), 0usize)];
    while let Some((d, lvl)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                if lvl + 1 < depth {
                    stack.push((p, lvl + 1));
                }
            } else if files_only_ext.map_or(true, |x| p.extension().map_or(false, |e| e == x)) {
                n += 1;
                if n >= cap {
                    return n;
                }
            }
        }
    }
    n
}

fn count_dirs(dir: &Path) -> usize {
    std::fs::read_dir(dir)
        .map(|rd| rd.flatten().filter(|e| e.path().is_dir()).count())
        .unwrap_or(0)
}

/// Scan with explicit home folder and search folders (used by tests).
pub fn scan_with(home: &Path, dirs: &[PathBuf], probe_ports: bool) -> Vec<Detected> {
    let mut out = vec![];
    for a in KNOWN_AGENTS {
        let mut path = None;
        let mut via = "";
        for exe in a.exes {
            if let Some(p) = find_program(exe, dirs) {
                path = Some(p);
                via = exe;
                break;
            }
        }
        let cfg_dir = home.join(a.home_dir);
        let has_cfg = cfg_dir.is_dir();
        let mut notes = vec![];
        let login = if !has_cfg && path.is_none() {
            LoginState::Unknown
        } else if a.cred_files.is_empty() {
            LoginState::Unknown
        } else if a.cred_files.iter().any(|f| cfg_dir.join(f).exists()) {
            LoginState::LoggedIn
        } else if has_cfg {
            LoginState::NotLoggedIn
        } else {
            LoginState::Unknown
        };
        let memory_files: Vec<String> = a
            .memory_files
            .iter()
            .filter(|f| cfg_dir.join(f).is_file())
            .map(|f| f.rsplit('/').next().unwrap_or(f).to_string())
            .collect();
        let skills = a.skills_dir.map(|s| count_dirs(&cfg_dir.join(s))).unwrap_or(0);
        let sessions = a
            .sessions_dir
            .map(|s| count_entries(&cfg_dir.join(s), 4, Some(a.sessions_ext), 100_000))
            .unwrap_or(0);
        let mut args: Vec<String> = a.args.iter().map(|s| s.to_string()).collect();
        if a.id == "codex" && via == "codex" {
            notes.push("Codex keeps live sessions through the codex-acp adapter (npm i -g @zed-industries/codex-acp). Point this endpoint at it once installed.".into());
            args = vec![];
        }
        let suggested = EndpointConfig {
            id: a.id.into(),
            name: a.name.into(),
            mention: a.id.into(),
            driver: a.driver,
            command: path.as_ref().map(|p| p.display().to_string()).unwrap_or_default(),
            args,
            model: a.model.into(),
            style: if a.vendor == "Anthropic" { ApiStyle::Anthropic } else { ApiStyle::OpenAI },
            enabled: path.is_some(),
            in_mastermind: path.is_some(),
            session_mode: SessionMode::New,
            color: a.color.into(),
            ..EndpointConfig::default()
        };
        out.push(Detected {
            id: a.id.into(),
            name: a.name.into(),
            vendor: a.vendor.into(),
            found: path.is_some(),
            path,
            login,
            config_dir: has_cfg.then(|| cfg_dir.clone()),
            memory_files,
            skills,
            sessions,
            notes,
            login_args: a.login_args.iter().map(|s| s.to_string()).collect(),
            suggested,
        });
    }

    // Local model servers.
    let servers = [
        ("ollama", "Ollama", "ollama", 11434u16, "llama3.2", "#8F80C4"),
        ("lmstudio", "LM Studio", "lms", 1234u16, "local-model", "#B9AEE0"),
    ];
    for (id, name, exe, port, model, color) in servers {
        let path = find_program(exe, dirs);
        let up = probe_ports && port_open(port);
        if path.is_none() && !up {
            out.push(Detected {
                id: id.into(),
                name: name.into(),
                vendor: "Local".into(),
                path: None,
                found: false,
                login: LoginState::NotNeeded,
                config_dir: None,
                memory_files: vec![],
                skills: 0,
                sessions: 0,
                notes: vec![],
                login_args: vec![],
                suggested: upstream_suggestion(id, name, port, model, color, false),
            });
            continue;
        }
        let mut notes = vec![];
        if !up {
            notes.push(format!("Installed, but nothing answers on port {port} yet."));
        }
        out.push(Detected {
            id: id.into(),
            name: name.into(),
            vendor: "Local".into(),
            path,
            found: true,
            login: LoginState::NotNeeded,
            config_dir: None,
            memory_files: vec![],
            skills: 0,
            sessions: 0,
            notes,
            login_args: vec![],
            suggested: upstream_suggestion(id, name, port, model, color, true),
        });
    }
    out
}

fn upstream_suggestion(id: &str, name: &str, port: u16, model: &str, color: &str, on: bool) -> EndpointConfig {
    EndpointConfig {
        id: id.into(),
        name: name.into(),
        mention: id.into(),
        driver: DriverKind::OpenAiUpstream,
        command: format!("http://127.0.0.1:{port}"),
        args: vec![],
        model: model.into(),
        style: ApiStyle::OpenAI,
        enabled: on,
        in_mastermind: on,
        color: color.into(),
        ..EndpointConfig::default()
    }
}

pub fn port_open(port: u16) -> bool {
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    std::net::TcpStream::connect_timeout(&addr, Duration::from_millis(150)).is_ok()
}

/// Scan this computer.
pub fn scan() -> Vec<Detected> {
    let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
    scan_with(&home, &default_search_dirs(&home), true)
}

/// Login command for an agent: program and arguments.
pub fn login_command(d: &Detected) -> Option<(PathBuf, Vec<String>)> {
    d.path.clone().map(|p| (p, d.login_args.clone()))
}

/// Open the agent's own login in a new console window (Windows).
pub fn launch_login(d: &Detected) -> Result<(), String> {
    let (prog, args) = login_command(d).ok_or("This agent is not installed")?;
    #[cfg(windows)]
    {
        let mut cmd = std::process::Command::new("cmd");
        cmd.arg("/C").arg("start").arg(format!("{} sign-in", d.name)).arg(prog);
        for a in args {
            cmd.arg(a);
        }
        cmd.spawn().map(|_| ()).map_err(|e| e.to_string())
    }
    #[cfg(not(windows))]
    {
        std::process::Command::new(prog)
            .args(args)
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

/// Open a folder in the file manager.
pub fn open_folder(p: &Path) {
    #[cfg(windows)]
    let _ = std::process::Command::new("explorer").arg(p).spawn();
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(p).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let _ = std::process::Command::new("xdg-open").arg(p).spawn();
}

/// Open a web address in the default browser.
pub fn open_url(url: &str) {
    #[cfg(windows)]
    let _ = std::process::Command::new("cmd").args(["/C", "start", "", url]).spawn();
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(url).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let _ = std::process::Command::new("xdg-open").arg(url).spawn();
}
