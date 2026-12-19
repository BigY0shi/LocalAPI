//! Share LocalAPI privately with your own devices through Tailscale (`tailscale serve`).
//!
//! LocalAPI is shared on its own HTTPS port (8443 by default) so anything else this
//! computer already shares on Tailscale's main address is left as it is.

use serde::Serialize;
use serde_json::Value;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct TsState {
    /// The Tailscale program was found on this computer.
    pub installed: bool,
    /// Tailscale is connected (signed in and running).
    pub running: bool,
    /// This computer's Tailscale name, e.g. `pc.tailnet.ts.net`.
    pub dns_name: String,
    /// LocalAPI is being shared right now.
    pub serving: bool,
    /// The address other devices use, when shared.
    pub url: Option<String>,
    /// The HTTPS port LocalAPI is (or would be) shared on.
    pub https_port: u16,
    /// What else already uses that port, if not LocalAPI.
    pub port_taken_by: Option<String>,
    /// A plain sentence about the state, for the screen.
    pub note: String,
}

pub fn find() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("LOCALAPI_TAILSCALE") {
        let p = PathBuf::from(p);
        return p.exists().then_some(p);
    }
    let home = dirs::home_dir().unwrap_or_default();
    if let Some(p) = crate::scanner::find_program("tailscale", &crate::scanner::default_search_dirs(&home)) {
        return Some(p);
    }
    let mut fixed = vec![PathBuf::from(r"C:\Program Files\Tailscale\tailscale.exe")];
    if let Some(pf) = std::env::var_os("ProgramFiles") {
        fixed.push(PathBuf::from(pf).join("Tailscale").join("tailscale.exe"));
    }
    fixed.push(PathBuf::from("/Applications/Tailscale.app/Contents/MacOS/Tailscale"));
    fixed.into_iter().find(|p| p.exists())
}

/// Run the Tailscale program with a time limit; returns (success, stdout, stderr).
fn run(prog: &PathBuf, args: &[String]) -> Result<(bool, String, String), String> {
    let mut cmd = Command::new(prog);
    cmd.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let mut child = cmd.spawn().map_err(|e| format!("Could not start Tailscale: {e}"))?;
    let out = child.stdout.take();
    let err = child.stderr.take();
    let read = |r: Option<std::process::ChildStdout>| {
        std::thread::spawn(move || {
            let mut s = String::new();
            if let Some(mut r) = r {
                let _ = std::io::Read::read_to_string(&mut r, &mut s);
            }
            s
        })
    };
    let ho = read(out);
    let he = std::thread::spawn(move || {
        let mut s = String::new();
        if let Some(mut r) = err {
            let _ = std::io::Read::read_to_string(&mut r, &mut s);
        }
        s
    });
    let deadline = Instant::now() + Duration::from_secs(25);
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                return Err("Tailscale did not answer in time".into());
            }
        }
    };
    Ok((status.success(), ho.join().unwrap_or_default(), he.join().unwrap_or_default()))
}

/// Read the state from `tailscale status --json` and `tailscale serve status --json` output.
pub fn parse_state(status_json: &str, serve_json: &str, local_port: u16, https_port: u16) -> TsState {
    let mut st = TsState { installed: true, https_port, ..Default::default() };
    let status: Value = serde_json::from_str(status_json).unwrap_or(Value::Null);
    st.running = status.get("BackendState").and_then(|v| v.as_str()) == Some("Running");
    st.dns_name = status
        .pointer("/Self/DNSName")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim_end_matches('.')
        .to_string();
    let serve: Value = serde_json::from_str(serve_json).unwrap_or(Value::Null);
    let ours = |proxy: &str| {
        let p = proxy.trim_end_matches('/');
        [format!("127.0.0.1:{local_port}"), format!("localhost:{local_port}"), format!("[::1]:{local_port}")]
            .iter()
            .any(|a| p == a || p.ends_with(&format!("//{a}")))
            || p == local_port.to_string()
    };
    if let Some(web) = serve.get("Web").and_then(|w| w.as_object()) {
        for (hostport, cfg) in web {
            let port: u16 = hostport.rsplit(':').next().and_then(|p| p.parse().ok()).unwrap_or(443);
            let Some(handlers) = cfg.get("Handlers").and_then(|h| h.as_object()) else { continue };
            for (path, h) in handlers {
                let proxy = h.get("Proxy").and_then(|p| p.as_str()).unwrap_or("");
                if path == "/" && ours(proxy) {
                    st.serving = true;
                    st.https_port = port;
                    let host = hostport.rsplit_once(':').map(|(h, _)| h).unwrap_or(hostport);
                    st.url = Some(if port == 443 { format!("https://{host}") } else { format!("https://{host}:{port}") });
                } else if port == https_port && !ours(proxy) {
                    let what = if proxy.is_empty() { "another shared app".to_string() } else { proxy.to_string() };
                    st.port_taken_by = Some(what);
                }
            }
        }
    }
    if st.serving {
        st.port_taken_by = None;
    }
    st.note = if !st.running {
        "Tailscale is installed but not connected. Open Tailscale and sign in first.".into()
    } else if st.serving {
        format!("Your other devices on Tailscale can reach LocalAPI at {}.", st.url.clone().unwrap_or_default())
    } else if let Some(t) = &st.port_taken_by {
        format!("Port {} on Tailscale is already used by {t}. Pick another port in Settings.", st.https_port)
    } else {
        "Off. Switch on to reach LocalAPI from your phone or laptop, privately over Tailscale.".into()
    };
    st
}

pub fn status(local_port: u16, https_port: u16) -> TsState {
    let Some(prog) = find() else {
        return TsState {
            https_port,
            note: "Tailscale isn't installed. Get it free from tailscale.com, sign in, then switch this on.".into(),
            ..Default::default()
        };
    };
    let s = run(&prog, &["status".into(), "--json".into()]).map(|r| r.1).unwrap_or_default();
    let v = run(&prog, &["serve".into(), "status".into(), "--json".into()]).map(|r| r.1).unwrap_or_default();
    parse_state(&s, &v, local_port, https_port)
}

/// The command that shares LocalAPI (shown to the person too).
pub fn serve_args(local_port: u16, https_port: u16, on: bool) -> Vec<String> {
    if on {
        vec!["serve".into(), "--bg".into(), format!("--https={https_port}"), format!("http://127.0.0.1:{local_port}")]
    } else {
        vec!["serve".into(), format!("--https={https_port}"), "off".into()]
    }
}

/// Switch sharing on or off, then report the new state.
pub fn set(on: bool, local_port: u16, https_port: u16) -> Result<TsState, String> {
    let prog = find().ok_or("Tailscale isn't installed. Get it free from tailscale.com, sign in, then try again.")?;
    let before = status(local_port, https_port);
    if !before.running {
        return Err(before.note);
    }
    if on && before.serving {
        return Ok(before);
    }
    if on {
        if let Some(t) = &before.port_taken_by {
            return Err(format!("Port {https_port} on Tailscale is already used by {t}. Pick another port in Settings."));
        }
    }
    let port = if !on && before.serving { before.https_port } else { https_port };
    let (ok, out, err) = run(&prog, &serve_args(local_port, port, on))?;
    let after = status(local_port, https_port);
    if after.serving == on {
        return Ok(after);
    }
    let msg = format!("{}{}", err.trim(), out.trim());
    if !ok || !msg.is_empty() {
        let first = msg.lines().find(|l| !l.trim().is_empty()).unwrap_or("Tailscale refused");
        return Err(format!("Tailscale said: {first}"));
    }
    Ok(after)
}
