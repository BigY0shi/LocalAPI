//! The Driver trait (one live session with an agent) and a helper that runs
//! an agent program in the background and reads its output line by line.

use crate::config::EndpointConfig;
use crate::protocol::{ChatRequest, ToolCall};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

pub struct TurnInput<'a> {
    /// What to type into the session (only the new part of the conversation).
    pub prompt: String,
    /// The whole request, for drivers that are stateless (local model servers).
    pub full: &'a ChatRequest,
}

#[derive(Debug, Clone, Default)]
pub struct TurnResult {
    pub text: String,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    /// Tool calls given natively by the driver (local model servers).
    pub native_tool_calls: Vec<ToolCall>,
}

pub trait Driver: Send {
    /// Send one message and wait for the answer, passing text pieces to `on_delta` as they come.
    fn turn(&mut self, input: &TurnInput, on_delta: &mut dyn FnMut(&str)) -> Result<TurnResult, String>;
    fn alive(&mut self) -> bool;
    fn session_id(&self) -> Option<String> {
        None
    }
    /// True when the driver understands tools itself and needs the whole request each time.
    fn stateless(&self) -> bool {
        false
    }
}

pub enum Line {
    Out(String),
    Err(String),
    Closed,
}

/// An agent program running in the background.
pub struct Proc {
    pub child: Child,
    pub stdin: ChildStdin,
    pub rx: Receiver<Line>,
    pub stderr_tail: Vec<String>,
}

impl Proc {
    pub fn spawn(cfg: &EndpointConfig, extra_args: &[String]) -> Result<Proc, String> {
        if cfg.command.trim().is_empty() {
            return Err(format!("No program set for {}", cfg.name));
        }
        // Recursion guard: an agent started by LocalAPI that itself runs LocalAPI
        // (through its own hooks or tools) may not start agents again and again.
        let depth: u32 = std::env::var("LOCALAPI_BRIDGE_DEPTH").ok().and_then(|d| d.parse().ok()).unwrap_or(0);
        if depth >= 2 {
            return Err("LocalAPI is already running inside an agent it started; not starting another one".into());
        }
        let mut cmd = Command::new(cfg.command.trim());
        cmd.args(&cfg.args).args(extra_args);
        cmd.env("LOCALAPI_BRIDGE_DEPTH", (depth + 1).to_string());
        let wd = if cfg.workdir.trim().is_empty() {
            dirs::home_dir().unwrap_or_else(|| std::path::PathBuf::from("."))
        } else {
            std::path::PathBuf::from(cfg.workdir.trim())
        };
        cmd.current_dir(wd);
        for (k, v) in &cfg.env {
            cmd.env(k, v);
        }
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = cmd.spawn().map_err(|e| format!("Could not start {}: {e}", cfg.command))?;
        let stdin = child.stdin.take().ok_or("no stdin")?;
        let stdout = child.stdout.take().ok_or("no stdout")?;
        let stderr = child.stderr.take().ok_or("no stderr")?;
        let (tx, rx) = mpsc::channel();
        let tx2 = tx.clone();
        std::thread::spawn(move || {
            let r = BufReader::new(stdout);
            for line in r.lines() {
                match line {
                    Ok(l) => {
                        if tx.send(Line::Out(l)).is_err() {
                            return;
                        }
                    }
                    Err(_) => break,
                }
            }
            let _ = tx.send(Line::Closed);
        });
        std::thread::spawn(move || {
            let r = BufReader::new(stderr);
            for l in r.lines().map_while(Result::ok) {
                if tx2.send(Line::Err(l)).is_err() {
                    return;
                }
            }
        });
        Ok(Proc { child, stdin, rx, stderr_tail: vec![] })
    }

    pub fn write_line(&mut self, s: &str) -> Result<(), String> {
        self.stdin
            .write_all(s.as_bytes())
            .and_then(|_| self.stdin.write_all(b"\n"))
            .and_then(|_| self.stdin.flush())
            .map_err(|e| format!("The agent stopped listening: {e}{}", self.err_hint()))
    }

    /// Next stdout line, or an error on timeout / exit.
    pub fn next_line(&mut self, deadline: Instant) -> Result<String, String> {
        loop {
            let now = Instant::now();
            if now >= deadline {
                return Err("The agent took too long to answer".into());
            }
            match self.rx.recv_timeout(deadline - now) {
                Ok(Line::Out(l)) => return Ok(l),
                Ok(Line::Err(e)) => {
                    self.stderr_tail.push(e);
                    if self.stderr_tail.len() > 20 {
                        self.stderr_tail.remove(0);
                    }
                }
                Ok(Line::Closed) | Err(RecvTimeoutError::Disconnected) => {
                    // Give stderr a moment to arrive.
                    std::thread::sleep(Duration::from_millis(50));
                    while let Ok(Line::Err(e)) = self.rx.try_recv() {
                        self.stderr_tail.push(e);
                    }
                    return Err(format!("The agent program exited{}", self.err_hint()));
                }
                Err(RecvTimeoutError::Timeout) => return Err("The agent took too long to answer".into()),
            }
        }
    }

    pub fn err_hint(&self) -> String {
        if self.stderr_tail.is_empty() {
            String::new()
        } else {
            format!(": {}", self.stderr_tail.iter().rev().take(3).rev().cloned().collect::<Vec<_>>().join(" | "))
        }
    }

    pub fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }
}

impl Drop for Proc {
    fn drop(&mut self) {
        #[cfg(windows)]
        if matches!(self.child.try_wait(), Ok(None)) {
            // Stop the whole tree (npm-installed agents run through cmd.exe and node).
            use std::os::windows::process::CommandExt;
            let _ = Command::new("taskkill")
                .args(["/PID", &self.child.id().to_string(), "/T", "/F"])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .creation_flags(0x0800_0000)
                .status();
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
