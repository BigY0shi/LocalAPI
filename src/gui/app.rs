//! The native window: side bar, page transitions, background jobs, toasts
//! and the `--screenshot` mode.

use super::fx::{self, Icon};
use super::theme::{self, *};
use egui::{pos2, vec2, Align2, Color32, Rect, Sense, Stroke, UiBuilder};
use localapi::config::Config;
use localapi::engine::{Engine, MmEvent, MmOutcome};
use localapi::protocol::Msg;
use localapi::room::DriverRecord;
use localapi::server::ServerHandle;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Page {
    Overview,
    Agents,
    Endpoints,
    Mastermind,
    Logins,
    Status,
    Settings,
}

pub const PAGES: [(Page, Icon, &str, &str); 7] = [
    (Page::Overview, Icon::Overview, "Overview", "Everything at a glance"),
    (Page::Agents, Icon::Agents, "Agents", "Find AI tools on this PC"),
    (Page::Endpoints, Icon::Endpoints, "Endpoints", "Routing and API style"),
    (Page::Mastermind, Icon::Mastermind, "Mastermind", "All models in one chat"),
    (Page::Logins, Icon::Logins, "Logins", "Your subscriptions"),
    (Page::Status, Icon::Status, "Status", "Live health and logs"),
    (Page::Settings, Icon::Settings, "Settings", "Server, keys, remote"),
];

pub struct Toast {
    pub text: String,
    pub color: Color32,
    pub born: f64,
}

pub struct LiveSlot {
    pub slot: String,
    pub backend: String,
    pub kind: String,
    pub to: String,
    pub text: String,
    pub finished: bool,
    pub ok: bool,
}

#[derive(Default)]
pub struct MmLive {
    pub slots: Vec<LiveSlot>,
    pub done: Option<Result<MmOutcome, String>>,
}

pub enum ChatItem {
    User { text: String, born: f64 },
    Notice { text: String, born: f64 },
    Model {
        #[allow(dead_code)]
        id: String,
        name: String,
        color: Color32,
        kind: String,
        to: String,
        text: String,
        ok: bool,
        envelope: Option<String>,
        receipt: Option<String>,
        cross: bool,
        gate: String,
        checks: Vec<String>,
        verdict: Option<String>,
        reviewing: bool,
        born: f64,
    },
}

pub struct MmView {
    pub ws: String,
    pub new_ws: String,
    pub input: String,
    pub items: Vec<ChatItem>,
    pub history: Vec<Msg>,
    pub live: Option<Arc<Mutex<MmLive>>>,
    pub show_audit: bool,
}

/// Settings → API keys, admin key and two-step codes.
#[derive(Default)]
pub struct KeysView {
    /// The "New API key" form.
    pub new_open: bool,
    pub new_name: String,
    pub new_all: bool,
    pub new_scope: Vec<String>,
    /// A key just made: (name, full key), shown once.
    pub fresh: Option<(String, String)>,
    /// The admin key just made, shown once.
    pub fresh_admin: Option<String>,
    pub confirm_admin: bool,
    /// Editing one key: (id, name, all endpoints, endpoints).
    pub editing: Option<(String, String, bool, Vec<String>)>,
    pub confirm_delete: Option<String>,
    /// Asking for the admin key or a code to show this key again.
    pub reveal_for: Option<String>,
    pub proof: String,
    pub proof_error: String,
    /// Keys shown again: id → full key.
    pub revealed: HashMap<String, String>,
    /// Two-step setup: secret and QR squares while waiting for the first code.
    pub totp: Option<(String, Vec<Vec<bool>>)>,
    pub totp_code: String,
    pub totp_off_open: bool,
    /// When things happened, for their one-off motion (seconds, as `App::now`).
    pub fresh_at: Option<f64>,
    pub fresh_admin_at: Option<f64>,
    /// What was just copied from a show-once card, and when.
    pub copied: Option<(String, f64)>,
    pub revealed_at: HashMap<String, f64>,
    pub totp_on_at: Option<f64>,
    pub new_open_at: Option<f64>,
}

pub struct App {
    pub engine: Arc<Engine>,
    pub server: Option<ServerHandle>,
    pub server_error: Option<String>,
    pub page: Page,
    pub page_at: f64,
    pub edit: Config,
    pub edit_version: u64,
    pub dirty: bool,
    pub selected: usize,
    pub args_text: String,
    pub env_text: String,
    pub scanning: Arc<AtomicBool>,
    pub tests: Arc<Mutex<HashMap<String, (bool, String)>>>,
    pub testing: Arc<Mutex<Vec<String>>>,
    pub reviews: Arc<Mutex<Vec<(String, Result<DriverRecord, String>)>>>,
    pub toasts: Vec<Toast>,
    pub mm: MmView,
    pub keys: KeysView,
    /// The answer from "Trust on this PC", which waits on Windows' own confirmation.
    pub trust_job: Arc<std::sync::Mutex<Option<Result<String, String>>>>,
    pub trust_running: bool,
    /// The server card's last state, and when it changed (for its one-off burst).
    pub srv_was: bool,
    pub srv_flip_at: f64,
    /// When settings were last saved (the "All changes saved" pill ticks itself in).
    pub saved_at: f64,
    pub log_filter: String,
    pub screenshot: Option<PathBuf>,
    pub frame: u64,
    pub shot_sent: bool,
    pub persist: bool,
    pub now: f64,
    /// Tailscale sharing: last known state, a job running, its result to toast, last refresh time.
    pub ts: Arc<Mutex<Option<localapi::tailscale::TsState>>>,
    pub ts_busy: Arc<AtomicBool>,
    pub ts_result: Arc<Mutex<Option<Result<bool, String>>>>,
    pub ts_checked: f64,
    /// The system-tray icon is up (Windows), so the window can close or minimize into it.
    pub has_tray: bool,
    /// Starting with Windows: on, opening straight into the tray, and a refusal to show.
    pub startup_on: bool,
    pub startup_tray: bool,
    pub startup_error: Option<String>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, engine: Arc<Engine>, screenshot: Option<PathBuf>, persist: bool, start_in_tray: bool) -> App {
        theme::apply(&cc.egui_ctx);
        let cfg = engine.config();
        // The tray icon (not in --screenshot runs, which mustn't leave anything behind).
        let has_tray = screenshot.is_none() && {
            let e = engine.clone();
            super::tray::install(cc, &crate::icon().rgba, Box::new(move || e.shutdown()))
        };
        if has_tray {
            super::tray::set_options(cfg.close_to_tray, cfg.minimize_to_tray);
            if start_in_tray {
                // Starting with Windows: straight into the tray, before the window ever shows.
                super::tray::hide_quietly();
            }
        } else if start_in_tray {
            // No tray to wait in: show the window after all.
            cc.egui_ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        }
        let startup_on = screenshot.is_none() && localapi::startup::enabled();
        let startup_tray = startup_on && localapi::startup::opens_in_tray();
        let mut app = App {
            edit_version: engine.config_version.load(Ordering::Relaxed),
            edit: cfg.clone(),
            engine,
            server: None,
            server_error: None,
            page: Page::Overview,
            page_at: 0.0,
            dirty: false,
            selected: 0,
            args_text: String::new(),
            env_text: String::new(),
            scanning: Arc::new(AtomicBool::new(false)),
            tests: Default::default(),
            testing: Default::default(),
            reviews: Default::default(),
            toasts: vec![],
            mm: MmView {
                ws: "default".into(),
                new_ws: String::new(),
                input: String::new(),
                items: vec![],
                history: vec![],
                live: None,
                show_audit: true,
            },
            keys: KeysView::default(),
            trust_job: Default::default(),
            trust_running: false,
            srv_was: false,
            srv_flip_at: -100.0,
            saved_at: -100.0,
            log_filter: String::new(),
            screenshot,
            frame: 0,
            shot_sent: false,
            persist,
            now: 0.0,
            ts: Arc::new(Mutex::new(None)),
            ts_busy: Arc::new(AtomicBool::new(false)),
            ts_result: Arc::new(Mutex::new(None)),
            ts_checked: -100.0,
            has_tray,
            startup_on,
            startup_tray,
            startup_error: None,
        };
        app.load_selected();
        // `--page <name>` (any build): open on that page, handy with --screenshot.
        let args: Vec<String> = std::env::args().collect();
        if let Some(name) = args.iter().position(|a| a == "--page").and_then(|i| args.get(i + 1)) {
            if let Some((p, ..)) = PAGES.iter().find(|(_, _, n, _)| n.eq_ignore_ascii_case(name)) {
                app.page = *p;
            }
        }
        if cfg.start_server_on_launch || app.screenshot.is_some() {
            app.start_server();
        }
        app
    }

    pub fn toast(&mut self, text: impl Into<String>, color: Color32) {
        self.toasts.push(Toast { text: text.into(), color, born: self.now });
    }

    /// "All changes saved", with a tick that draws in and a soft mint pulse right after a save.
    pub fn saved_pill(&mut self, ui: &mut egui::Ui) {
        let age = (self.now - self.saved_at) as f32;
        let r = fx::pill(ui, "      All changes saved", MINT);
        let p = ui.painter();
        fx::check(p, pos2(r.rect.left() + 15.0,r.rect.center().y), 10.0, if age < 2.0 { (age - 0.05) / 0.3 } else { 1.0 }, MINT);
        if (0.0..0.6).contains(&age) {
            let k = fx::ease_out(age / 0.6);
            p.rect_stroke(r.rect.expand(k * 6.0), 12, Stroke::new(1.5f32, alpha(MINT, 0.6 * (1.0 - k))), egui::StrokeKind::Outside);
        }
    }

    pub fn go(&mut self, p: Page) {
        if self.page != p {
            self.page = p;
            self.page_at = self.now;
        }
    }

    pub fn start_server(&mut self) {
        let cfg = self.engine.config();
        match localapi::server::start(self.engine.clone(), &cfg.host, cfg.port) {
            Ok(h) => {
                self.server = Some(h);
                self.server_error = None;
            }
            Err(e) => {
                if self.screenshot.is_some() {
                    // A check run while the real app holds the port: use any free port.
                    if let Ok(h) = localapi::server::start(self.engine.clone(), &cfg.host, 0) {
                        self.server = Some(h);
                        return;
                    }
                }
                self.server_error = Some(format!("Port {} is busy or not allowed: {e}", cfg.port));
                self.engine.log("error", "server", self.server_error.as_deref().unwrap_or(""));
            }
        }
    }

    pub fn stop_server(&mut self) {
        if let Some(s) = self.server.take() {
            s.stop();
            *self.engine.https.lock().unwrap() = None;
            self.engine.log("info", "server", "Stopped");
        }
    }

    pub fn base_url(&self) -> String {
        match &self.server {
            Some(s) => {
                let host = if s.addr.ip().is_unspecified() { "127.0.0.1".to_string() } else { s.addr.ip().to_string() };
                let scheme = if s.tls.is_some() { "https" } else { "http" };
                format!("{scheme}://{}:{}", host, s.addr.port())
            }
            None => self.engine.config().base_url(),
        }
    }

    /// The plain http:// address, answered on the same port for tools that can't use HTTPS.
    pub fn http_url(&self) -> String {
        self.base_url().replacen("https://", "http://", 1)
    }

    pub fn load_selected(&mut self) {
        if let Some(e) = self.edit.endpoints.get(self.selected) {
            self.args_text = join_args(&e.args);
            self.env_text = e.env.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("\n");
        } else {
            self.args_text.clear();
            self.env_text.clear();
        }
    }

    pub fn save_settings(&mut self) {
        let before = self.engine.config();
        match self.engine.set_config(self.edit.clone()) {
            Ok(()) => {
                self.edit = self.engine.config();
                self.edit_version = self.engine.config_version.load(Ordering::Relaxed);
                self.dirty = false;
                self.load_selected();
                self.saved_at = self.now;
                self.toast("Saved and applied", MINT);
                let moved = before.host != self.edit.host || before.port != self.edit.port;
                let tls_changed = before.https != self.edit.https
                    || before.tls_cert_file != self.edit.tls_cert_file
                    || before.tls_key_file != self.edit.tls_key_file;
                if (moved || tls_changed) && self.server.is_some() {
                    self.stop_server();
                    self.start_server();
                    self.toast(format!("Server moved to {}", self.base_url()), CYAN);
                }
            }
            Err(e) => self.toast(e, RED),
        }
    }

    /// Close/minimize to the tray: saved and applied right away, like the endpoint switches.
    pub fn set_tray_option(&mut self, close: Option<bool>, minimize: Option<bool>) {
        let mut cfg = self.engine.config();
        if let Some(v) = close {
            cfg.close_to_tray = v;
            self.edit.close_to_tray = v;
        }
        if let Some(v) = minimize {
            cfg.minimize_to_tray = v;
            self.edit.minimize_to_tray = v;
        }
        if !self.persist {
            return;
        }
        match self.engine.set_config(cfg) {
            Ok(()) => {
                self.edit_version = self.engine.config_version.load(Ordering::Relaxed);
                super::tray::set_options(self.edit.close_to_tray, self.edit.minimize_to_tray);
                let msg = match (close, minimize) {
                    (Some(true), _) => "Closing the window now keeps LocalAPI running in the tray",
                    (Some(false), _) => "Closing the window now quits LocalAPI",
                    (_, Some(true)) => "Minimizing now tucks LocalAPI into the tray",
                    _ => "Minimizing now keeps LocalAPI on the taskbar",
                };
                let on = close.or(minimize).unwrap_or(false);
                self.toast(msg, if on { MINT } else { CYAN });
            }
            Err(e) => self.toast(e, RED),
        }
    }

    /// Start with Windows on or off (and whether it opens straight into the tray).
    pub fn set_startup(&mut self, on: bool, tray: bool) {
        if !self.persist {
            self.startup_on = on;
            self.startup_tray = tray;
            return;
        }
        match localapi::startup::set(on, tray) {
            Ok(()) => {
                self.startup_on = localapi::startup::enabled();
                self.startup_tray = self.startup_on && localapi::startup::opens_in_tray();
                self.startup_error = None;
                let msg = match (self.startup_on, self.startup_tray) {
                    (true, true) => "LocalAPI will start in the tray when you sign in",
                    (true, false) => "LocalAPI will open when you sign in to Windows",
                    _ => "LocalAPI won't start by itself any more",
                };
                self.toast(msg, if self.startup_on { MINT } else { CYAN });
            }
            Err(e) => {
                self.startup_error = Some(e.clone());
                self.toast(e, RED);
            }
        }
    }

    /// Flip an endpoint on/off or in/out of the Mastermind room right away.
    pub fn switch_endpoint(&mut self, id: &str, enabled: Option<bool>, in_mastermind: Option<bool>) {
        match self.engine.switch_endpoint(id, enabled, in_mastermind) {
            Ok(e) => {
                // Keep the editor in step without losing unsaved edits elsewhere.
                if let Some(x) = self.edit.endpoints.iter_mut().find(|x| x.id == id) {
                    x.enabled = e.enabled;
                    x.in_mastermind = e.in_mastermind;
                }
                if !self.dirty {
                    self.edit = self.engine.config();
                }
                self.edit_version = self.engine.config_version.load(Ordering::Relaxed);
                let msg = match (enabled, in_mastermind) {
                    (Some(true), _) => format!("{} is on", e.name),
                    (Some(false), _) => format!("{} is off; its sessions were closed", e.name),
                    (_, Some(true)) => format!("{} joined the Mastermind room", e.name),
                    _ => format!("{} left the Mastermind room", e.name),
                };
                let on = enabled.or(in_mastermind).unwrap_or(true);
                self.toast(msg, if on { MINT } else { AMBER });
            }
            Err(err) => self.toast(err, RED),
        }
    }

    pub fn rescan(&mut self) {
        if self.scanning.swap(true, Ordering::Relaxed) {
            return;
        }
        let e = self.engine.clone();
        let flag = self.scanning.clone();
        std::thread::spawn(move || {
            e.rescan();
            std::thread::sleep(std::time::Duration::from_millis(900));
            flag.store(false, Ordering::Relaxed);
        });
    }

    pub fn test_endpoint(&mut self, id: String) {
        let e = self.engine.clone();
        let tests = self.tests.clone();
        let testing = self.testing.clone();
        testing.lock().unwrap().push(id.clone());
        std::thread::spawn(move || {
            let r = match e.backend(&id) {
                Some(b) => {
                    let req = localapi::protocol::ChatRequest { messages: vec![Msg::user("Reply with just the word: pong")], ..Default::default() };
                    match e.chat(&b, &req, &Default::default(), &mut |_| {}) {
                        Ok(rep) => (true, rep.text.chars().take(80).collect()),
                        Err(er) => (false, er),
                    }
                }
                None => (false, "Save first".into()),
            };
            tests.lock().unwrap().insert(id.clone(), r);
            testing.lock().unwrap().retain(|x| x != &id);
        });
    }

    pub fn send_mastermind(&mut self) {
        let text = self.mm.input.trim().to_string();
        if text.is_empty() || self.mm.live.is_some() {
            return;
        }
        self.mm.input.clear();
        self.mm.items.push(ChatItem::User { text: text.clone(), born: self.now });
        self.mm.history.push(Msg::user(text));
        let live = Arc::new(Mutex::new(MmLive::default()));
        self.mm.live = Some(live.clone());
        let e = self.engine.clone();
        let req = localapi::protocol::ChatRequest { messages: self.mm.history.clone(), ..Default::default() };
        let ws = self.mm.ws.clone();
        std::thread::spawn(move || {
            let l2 = live.clone();
            let on = move |ev: MmEvent| {
                let mut l = l2.lock().unwrap();
                match ev {
                    MmEvent::Started { slot, backend, kind, to } => l.slots.push(LiveSlot {
                        slot: slot.into(),
                        backend: backend.into(),
                        kind: kind.into(),
                        to: to.into(),
                        text: String::new(),
                        finished: false,
                        ok: true,
                    }),
                    MmEvent::Delta { slot, text } => {
                        if let Some(s) = l.slots.iter_mut().find(|s| s.slot == slot) {
                            s.text.push_str(text);
                        }
                    }
                    MmEvent::Done { slot, ok } => {
                        if let Some(s) = l.slots.iter_mut().find(|s| s.slot == slot) {
                            s.finished = true;
                            s.ok = ok;
                        }
                    }
                }
            };
            let r = e.mastermind(&req, &ws, &on);
            live.lock().unwrap().done = Some(r);
        });
    }

    /// Read Tailscale's state in the background (it runs the tailscale program).
    pub fn ts_refresh(&mut self) {
        if self.ts_busy.swap(true, Ordering::SeqCst) {
            return;
        }
        self.ts_checked = self.now;
        let cfg = self.engine.config();
        let (ts, busy) = (self.ts.clone(), self.ts_busy.clone());
        std::thread::spawn(move || {
            let st = localapi::tailscale::status(cfg.port, cfg.tailscale_https_port);
            *ts.lock().unwrap() = Some(st);
            busy.store(false, Ordering::SeqCst);
        });
    }

    /// Switch sharing over Tailscale on or off.
    pub fn ts_set(&mut self, on: bool) {
        if self.ts_busy.swap(true, Ordering::SeqCst) {
            return;
        }
        let cfg = self.engine.config();
        let port = self.server.as_ref().map(|s| s.addr.port()).unwrap_or(cfg.port);
        let (ts, busy, res, e) = (self.ts.clone(), self.ts_busy.clone(), self.ts_result.clone(), self.engine.clone());
        std::thread::spawn(move || {
            let r = localapi::tailscale::set(on, port, cfg.tailscale_https_port);
            match &r {
                Ok(st) => {
                    e.log("info", "tailscale", if st.serving { &st.note } else { "Sharing over Tailscale switched off" });
                    *ts.lock().unwrap() = Some(st.clone());
                }
                Err(m) => e.log("warn", "tailscale", m),
            }
            *res.lock().unwrap() = Some(r.map(|st| st.serving));
            busy.store(false, Ordering::SeqCst);
        });
    }

    fn poll_jobs(&mut self) {
        // Tailscale: toast a finished switch, and re-read the state now and then.
        let ts_done = self.ts_result.lock().unwrap().take();
        if let Some(r) = ts_done {
            match r {
                Ok(true) => self.toast("Shared over Tailscale", MINT),
                Ok(false) => self.toast("No longer shared over Tailscale", AMBER),
                Err(e) => self.toast(e, RED),
            }
        }
        if self.now - self.ts_checked > 20.0 {
            self.ts_refresh();
        }
        // Mastermind turn finished?
        let finished = self.mm.live.as_ref().and_then(|l| l.lock().unwrap().done.take());
        if let Some(res) = finished {
            self.mm.live = None;
            match res {
                Ok(o) => {
                    for n in &o.notices {
                        self.mm.items.push(ChatItem::Notice { text: n.clone(), born: self.now });
                    }
                    for a in &o.answers {
                        let (text, ok) = match &a.result {
                            Ok(r) => (r.text.clone(), true),
                            Err(e) => (e.clone(), false),
                        };
                        self.mm.items.push(ChatItem::Model {
                            id: a.id.clone(),
                            name: a.name.clone(),
                            color: parse_hex(&a.color),
                            kind: a.kind.clone(),
                            to: a.to.clone(),
                            text,
                            ok,
                            envelope: a.envelope.as_ref().map(|e| e.id.clone()),
                            receipt: a.receipt.as_ref().map(|r| r.line()),
                            cross: a.receipt.as_ref().map(|r| r.cross_model).unwrap_or(false),
                            gate: a.record.as_ref().map(|r| r.gate.label().to_string()).unwrap_or_default(),
                            checks: a.record.as_ref().map(|r| r.checks.clone()).unwrap_or_default(),
                            verdict: None,
                            reviewing: false,
                            born: self.now,
                        });
                    }
                    let combined = Engine::combine(&o, false);
                    self.mm.history.push(Msg::assistant(combined.text));
                }
                Err(e) => {
                    self.mm.history.pop();
                    self.mm.items.push(ChatItem::Notice { text: e, born: self.now });
                }
            }
        }
        // Reviews.
        let done: Vec<(String, Result<DriverRecord, String>)> = std::mem::take(&mut *self.reviews.lock().unwrap());
        for (env, r) in done {
            for it in &mut self.mm.items {
                if let ChatItem::Model { envelope: Some(e), verdict, reviewing, .. } = it {
                    if *e == env {
                        *reviewing = false;
                        *verdict = Some(match &r {
                            Ok(rec) => format!(
                                "Reviewed by @{}: {}/10, {}{}",
                                rec.reviewer.clone().unwrap_or_default(),
                                rec.score.unwrap_or(0),
                                rec.verdict.clone().unwrap_or_default(),
                                if rec.note.is_empty() { String::new() } else { format!(" — {}", rec.note) }
                            ),
                            Err(er) => format!("Review not done: {er}"),
                        });
                    }
                }
            }
        }
        // Settings changed elsewhere (web panel, consent)?
        let v = self.engine.config_version.load(Ordering::Relaxed);
        if v != self.edit_version && !self.dirty {
            self.edit = self.engine.config();
            self.edit_version = v;
            if self.selected >= self.edit.endpoints.len() {
                self.selected = 0;
            }
            self.load_selected();
        }
    }

    pub fn request_review(&mut self, env: String) {
        for it in &mut self.mm.items {
            if let ChatItem::Model { envelope: Some(e), reviewing, .. } = it {
                if *e == env {
                    *reviewing = true;
                }
            }
        }
        let e = self.engine.clone();
        let ws = self.mm.ws.clone();
        let out = self.reviews.clone();
        std::thread::spawn(move || {
            let r = e.review(&ws, &env, None);
            out.lock().unwrap().push((env, r));
        });
    }

    fn nav(&mut self, ctx: &egui::Context, t: f32) {
        egui::SidePanel::left("nav")
            .exact_width(236.0)
            .resizable(false)
            .frame(egui::Frame::default().fill(BG2).inner_margin(egui::Margin::same(0)))
            .show(ctx, |ui| {
                let full = ui.max_rect();
                let p = ui.painter().clone();
                fx::gradient_rect(&p, full, BG2, BG2, theme::mix(BG2, INDIGO, 0.05), theme::mix(BG2, PURPLE, 0.06));
                p.line_segment([full.right_top(), full.right_bottom()], Stroke::new(1.0f32, LINE));

                // Brand.
                let brand = Rect::from_min_size(full.min + vec2(18.0, 18.0), vec2(200.0, 52.0));
                fx::orb(&p, pos2(brand.left() + 22.0, brand.center().y), 13.0, t * 1.3, 0.0);
                fx::text(&p, pos2(brand.left() + 50.0, brand.top() + 9.0), Align2::LEFT_TOP, "LocalAPI", 21.0, TEXT);
                fx::text(&p, pos2(brand.left() + 51.0, brand.top() + 34.0), Align2::LEFT_TOP, "subscriptions as an API", 11.5, MUTED);

                // Items.
                let top = full.top() + 96.0;
                let h = 50.0;
                let active_i = PAGES.iter().position(|(pg, ..)| *pg == self.page).unwrap_or(0);
                let sel_y = ui.ctx().animate_value_with_time(egui::Id::new("nav-sel"), top + active_i as f32 * h, 0.28);
                let sel = Rect::from_min_size(pos2(full.left() + 12.0, sel_y + 3.0), vec2(full.width() - 24.0, h - 6.0));
                p.rect_filled(sel, 12, alpha(INDIGO, 0.10));
                fx::gradient_rect(&p, sel.shrink2(vec2(10.0, 1.0)), alpha(BLUE, 0.06), alpha(MINT, 0.06), alpha(MINT, 0.06), alpha(BLUE, 0.06));
                p.rect_filled(Rect::from_min_size(pos2(sel.left() - 4.0, sel.top() + 10.0), vec2(3.0, sel.height() - 20.0)), 2, MINT);
                fx::glow(&p, pos2(sel.left() - 3.0, sel.center().y), 22.0, MINT, 0.35);

                for (i, (pg, ic, label, hint)) in PAGES.iter().enumerate() {
                    let r = Rect::from_min_size(pos2(full.left() + 12.0, top + i as f32 * h + 3.0), vec2(full.width() - 24.0, h - 6.0));
                    let resp = ui.interact(r, egui::Id::new(("nav", i)), Sense::click());
                    let hov = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.15);
                    let act = ui.ctx().animate_bool_with_time(egui::Id::new(("nav-act", i)), *pg == self.page, 0.3);
                    if hov > 0.0 && *pg != self.page {
                        p.rect_filled(r, 12, alpha(Color32::WHITE, 0.03 * hov));
                    }
                    let ir = Rect::from_center_size(pos2(r.left() + 24.0 + hov * 2.0, r.center().y), vec2(22.0, 22.0));
                    fx::icon(&p, ir, *ic, t, act.max(hov * 0.5));
                    fx::text(&p, pos2(r.left() + 46.0 + hov * 2.0, r.top() + 7.0), Align2::LEFT_TOP, label, 14.5, theme::mix(MUTED, TEXT, act.max(hov)));
                    fx::text(&p, pos2(r.left() + 46.0 + hov * 2.0, r.top() + 25.0), Align2::LEFT_TOP, hint, 11.0, theme::mix(FAINT, MUTED, act));
                    if resp.clicked() {
                        self.go(*pg);
                    }
                    if *pg == Page::Mastermind && self.mm.live.is_some() {
                        fx::spinner(&p, pos2(r.right() - 16.0, r.center().y), 6.0, t, CYAN);
                    }
                }

                // Server card.
                let card = Rect::from_min_size(pos2(full.left() + 14.0, full.bottom() - 112.0), vec2(full.width() - 28.0, 96.0));
                fx::panel(&p, card, if self.server.is_some() { GREEN } else { RED });
                let running = self.server.is_some();
                if running != self.srv_was {
                    self.srv_was = running;
                    self.srv_flip_at = self.now;
                }
                let dot = pos2(card.left() + 18.0, card.top() + 22.0);
                fx::status_dot(&p, dot, if running { GREEN } else { RED }, t, running);
                // A one-off burst when the server comes up (rare, and worth noticing).
                if running {
                    fx::burst(&p, dot, (self.now - self.srv_flip_at) as f32, MINT, 14.0);
                }
                fx::text(&p, pos2(card.left() + 32.0, card.top() + 13.0), Align2::LEFT_TOP, if running { "API is running" } else { "API is stopped" }, 13.5, TEXT);
                fx::text(&p, pos2(card.left() + 16.0, card.top() + 40.0), Align2::LEFT_TOP, &self.base_url(), 12.0, MINT);
                let live: usize = self.engine.backends().iter().map(|b| b.live_sessions()).sum();
                fx::text(
                    &p,
                    pos2(card.left() + 16.0, card.top() + 62.0),
                    Align2::LEFT_TOP,
                    &format!("{} endpoint(s) · {} live session(s)", self.engine.backends().iter().filter(|b| b.cfg.enabled).count(), live),
                    11.5,
                    MUTED,
                );
                let cr = ui.interact(card, egui::Id::new("srv-card"), Sense::click());
                if cr.clicked() {
                    self.go(Page::Settings);
                }
            });
    }

    fn draw_toasts(&mut self, ctx: &egui::Context) {
        let now = self.now;
        self.toasts.retain(|t| now - t.born < 4.0);
        let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("toasts")));
        let screen = ctx.screen_rect();
        for (i, t) in self.toasts.iter().enumerate() {
            let age = (now - t.born) as f32;
            // In from the right edge with a small overshoot (0.4 s), out the same edge (0.35 s).
            let (fade_in, _) = fx::pop_in(age * 0.7);
            let slide_in = 1.0 - fx::ease_out(age / 0.4);
            let back = (age / 0.4).clamp(0.0, 1.0);
            let overshoot = (back * std::f32::consts::PI).sin() * (1.0 - back) * 10.0;
            let out = fx::ease_in_out((age - 3.65) / 0.35).max(0.0);
            let k = fade_in * (1.0 - out);
            let w = 300.0;
            // Toasts below move up smoothly when one above leaves.
            let y = ctx.animate_value_with_time(egui::Id::new(("toast-y", t.born.to_bits())), screen.top() + 20.0 + i as f32 * 54.0, 0.22);
            let x = screen.right() - w - 20.0 + slide_in * (w + 30.0) - overshoot + out * (w + 30.0);
            let r = Rect::from_min_size(pos2(x, y), vec2(w, 44.0));
            p.rect_filled(r, 12, alpha(PANEL, 0.96 * k));
            p.rect_stroke(r, 12, Stroke::new(1.0f32, alpha(t.color, 0.6 * k)), egui::StrokeKind::Inside);
            let mark = pos2(r.left() + 18.0, r.center().y);
            if t.color == MINT {
                // Success: a tick draws itself in once the toast has landed.
                p.circle_filled(mark, 9.0, alpha(MINT, 0.16 * k));
                fx::check(&p, mark, 12.0, (age - 0.15) / 0.3, alpha(MINT, k));
            } else {
                p.circle_filled(mark, 4.0, alpha(t.color, k));
            }
            p.text(pos2(r.left() + 34.0, r.center().y), Align2::LEFT_CENTER, &t.text, egui::FontId::proportional(13.5), alpha(TEXT, k));
        }
    }

    fn handle_screenshot(&mut self, ctx: &egui::Context) {
        let Some(path) = self.screenshot.clone() else { return };
        self.frame += 1;
        if self.frame == 120 && !self.shot_sent {
            self.shot_sent = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
        }
        let mut image = None;
        ctx.input(|i| {
            for e in &i.raw.events {
                if let egui::Event::Screenshot { image: img, .. } = e {
                    image = Some(img.clone());
                }
            }
        });
        if let Some(img) = image {
            let [w, h] = img.size;
            let mut bytes = Vec::with_capacity(w * h * 4);
            for px in &img.pixels {
                bytes.extend_from_slice(&px.to_array());
            }
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            match image::RgbaImage::from_raw(w as u32, h as u32, bytes) {
                Some(buf) => {
                    if let Err(e) = buf.save(&path) {
                        eprintln!("Could not save screenshot: {e}");
                    }
                }
                None => eprintln!("Screenshot had an unexpected size"),
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.now = ctx.input(|i| i.time);
        let t = self.now as f32;
        self.poll_jobs();
        if self.has_tray {
            if super::tray::is_hidden() {
                // In the tray there's nothing to draw: look after background jobs now and then.
                let cfg = self.engine.config();
                super::tray::set_options(cfg.close_to_tray, cfg.minimize_to_tray);
                let url = self.base_url();
                let tip = if self.server.is_some() { format!("LocalAPI: serving at {url}") } else { "LocalAPI: the server is stopped".into() };
                super::tray::set_tip(&tip, &url);
                ctx.request_repaint_after(std::time::Duration::from_millis(750));
                return;
            }
        }
        self.nav(ctx, t);
        egui::CentralPanel::default().frame(egui::Frame::default().fill(BG)).show(ctx, |ui| {
            let full = ui.max_rect();
            fx::backdrop(ui.painter(), full, t);
            let k = fx::ease_out(((self.now - self.page_at) / 0.42) as f32);
            let content = full.shrink2(vec2(30.0, 22.0)).translate(vec2((1.0 - k) * 40.0, 0.0));
            ui.scope_builder(UiBuilder::new().max_rect(content), |ui| {
                ui.set_opacity(k);
                let mut area = egui::ScrollArea::vertical().id_salt(("page", self.page as u8)).auto_shrink([false, false]);
                // `--scroll <px>` with --screenshot: look further down a page.
                if self.screenshot.is_some() && self.frame < 100 {
                    let args: Vec<String> = std::env::args().collect();
                    if let Some(px) = args.iter().position(|a| a == "--scroll").and_then(|i| args.get(i + 1)).and_then(|v| v.parse::<f32>().ok()) {
                        area = area.vertical_scroll_offset(px);
                    }
                }
                area.show(ui, |ui| {
                        ui.set_width(content.width() - 14.0);
                        match self.page {
                            Page::Overview => self.page_overview(ui, t),
                            Page::Agents => self.page_agents(ui, t),
                            Page::Endpoints => self.page_endpoints(ui, t),
                            Page::Mastermind => self.page_mastermind(ui, t),
                            Page::Logins => self.page_logins(ui, t),
                            Page::Status => self.page_status(ui, t),
                            Page::Settings => self.page_settings(ui, t),
                        }
                        ui.add_space(20.0);
                    });
            });
        });
        self.draw_toasts(ctx);
        self.handle_screenshot(ctx);
        if self.has_tray {
            let cfg = self.engine.config();
            super::tray::set_options(cfg.close_to_tray, cfg.minimize_to_tray);
            let url = self.base_url();
            let tip = if self.server.is_some() { format!("LocalAPI: serving at {url}") } else { "LocalAPI: the server is stopped".into() };
            super::tray::set_tip(&tip, &url);
            // Back from the tray: this frame is drawn, so the window can appear now.
            super::tray::reveal_if_asked();
        }
        ctx.request_repaint();
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        super::tray::remove();
        if self.persist {
            self.engine.shutdown();
        }
    }
}

pub fn join_args(args: &[String]) -> String {
    args.iter()
        .map(|a| if a.contains(' ') || a.is_empty() { format!("\"{a}\"") } else { a.clone() })
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn split_args(s: &str) -> Vec<String> {
    let mut out = vec![];
    let mut cur = String::new();
    let mut quoted = false;
    let mut has = false;
    for c in s.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                has = true;
            }
            c if c.is_whitespace() && !quoted => {
                if has {
                    out.push(std::mem::take(&mut cur));
                    has = false;
                }
            }
            c => {
                cur.push(c);
                has = true;
            }
        }
    }
    if has {
        out.push(cur);
    }
    out
}

pub fn ago(secs: u64) -> String {
    let now = localapi::now_secs();
    if secs == 0 {
        return "never".into();
    }
    let d = now.saturating_sub(secs);
    if d < 5 {
        "just now".into()
    } else if d < 60 {
        format!("{d}s ago")
    } else if d < 3600 {
        format!("{}m ago", d / 60)
    } else {
        format!("{}h ago", d / 3600)
    }
}

pub fn uptime(secs: u64) -> String {
    if secs < 60 {
        format!("{secs}s")
    } else if secs < 3600 {
        format!("{}m {}s", secs / 60, secs % 60)
    } else {
        format!("{}h {}m", secs / 3600, (secs % 3600) / 60)
    }
}
