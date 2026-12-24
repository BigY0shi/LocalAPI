//! The engine: one backend per endpoint, each with a small pool of live
//! sessions (one per conversation), statistics, logs and the Mastermind chat.

use crate::backend::{Driver, TurnInput};
use crate::config::{Config, EndpointConfig};
use crate::protocol::{estimate_tokens, ChatReply, ChatRequest, Msg, Role, StopReason};
use crate::scanner::Detected;
use crate::gate::{self, Decision};
use crate::room::{self, advisory, DriverRecord, Envelope, Receipt, Workspace};
use crate::tools::{fingerprint, parse_tool_calls, render_full, render_tail, tail_start};
use std::collections::{BTreeMap, HashMap};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Instant;

pub type DriverFactory = Arc<dyn Fn(&EndpointConfig, bool) -> Result<Box<dyn Driver>, String> + Send + Sync>;

#[derive(Clone, Debug, Default)]
pub struct Stats {
    pub requests: u64,
    pub errors: u64,
    pub tokens_in: u64,
    pub tokens_out: u64,
    pub last_latency_ms: u64,
    pub latencies: VecDeque<f32>,
    pub last_used: u64,
    pub last_error: Option<String>,
    pub busy: usize,
    pub session_id: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Off,
    Sleeping,
    Live,
    Working,
    Trouble,
}

impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Status::Off => "Off",
            Status::Sleeping => "Ready",
            Status::Live => "Live session",
            Status::Working => "Answering",
            Status::Trouble => "Needs attention",
        }
    }
}

struct Pooled {
    driver: Box<dyn Driver>,
    key: u64,
    last_used: Instant,
}

pub struct Backend {
    pub cfg: EndpointConfig,
    pool: Mutex<Vec<Pooled>>,
    opened_any: AtomicBool,
    pub stats: Mutex<Stats>,
}

impl Backend {
    fn new(cfg: EndpointConfig) -> Backend {
        Backend { cfg, pool: Mutex::new(vec![]), opened_any: AtomicBool::new(false), stats: Mutex::new(Stats::default()) }
    }

    pub fn live_sessions(&self) -> usize {
        self.pool.lock().map(|p| p.len()).unwrap_or(0)
    }

    pub fn status(&self) -> Status {
        if !self.cfg.enabled {
            return Status::Off;
        }
        let s = self.stats.lock().unwrap();
        if s.busy > 0 {
            Status::Working
        } else if s.last_error.is_some() {
            Status::Trouble
        } else if self.live_sessions() > 0 {
            Status::Live
        } else {
            Status::Sleeping
        }
    }
}

#[derive(Clone, Debug)]
pub struct LogLine {
    pub time_ms: u128,
    pub level: String,
    pub source: String,
    pub text: String,
}

#[derive(Default, Clone)]
pub struct ChatOpts {
    /// Match conversations by user messages only (Mastermind).
    pub users_only: bool,
    /// Text put before the new message when an existing session continues.
    pub tail_prefix: Option<String>,
    /// Pass text pieces on as they arrive (off while tools are in play).
    pub stream: bool,
    /// Look for the session stored under this key instead of the computed one.
    pub lookup_key: Option<u64>,
    /// Store the session under this key afterwards.
    pub store_key: Option<u64>,
    /// Exactly what to type into an existing session.
    pub raw_prompt: Option<String>,
}

pub enum MmEvent<'a> {
    Started { slot: &'a str, backend: &'a str, kind: &'a str, to: &'a str },
    Delta { slot: &'a str, text: &'a str },
    Done { slot: &'a str, ok: bool },
}

pub struct MmAnswer {
    /// Unique per answer in a turn (backend id, or id#reply-n).
    pub slot: String,
    pub id: String,
    pub name: String,
    pub mention: String,
    pub color: String,
    /// answer, reply or review
    pub kind: String,
    /// Who it answers: "you" or another model's id.
    pub to: String,
    pub result: Result<ChatReply, String>,
    pub envelope: Option<Envelope>,
    pub record: Option<DriverRecord>,
    pub receipt: Option<Receipt>,
}

pub struct MmOutcome {
    pub workspace: String,
    pub answers: Vec<MmAnswer>,
    pub notices: Vec<String>,
}

struct MmJob {
    backend: Arc<Backend>,
    slot: String,
    kind: &'static str,
    to: String,
    parent: Option<String>,
    /// For replies: the advisory message to type into the session.
    prompt: Option<String>,
    cross: bool,
    gate: String,
}

pub struct Engine {
    config: RwLock<Config>,
    backends: RwLock<Vec<Arc<Backend>>>,
    logs: Mutex<VecDeque<LogLine>>,
    factory: DriverFactory,
    pub started: Instant,
    pub total_requests: AtomicU64,
    pub scan: Mutex<Vec<Detected>>,
    /// Where settings are saved (None: don't save, e.g. tests and screenshots).
    pub save_path: Mutex<Option<PathBuf>>,
    /// Bumped whenever settings change, so windows can refresh.
    pub config_version: AtomicU64,
    rooms: Mutex<BTreeMap<String, Workspace>>,
    last_req: Mutex<HashMap<String, ChatRequest>>,
    /// The running server's HTTPS certificate (None: plain HTTP only).
    pub https: Mutex<Option<crate::tls::HttpsInfo>>,
    /// A two-step secret being set up, waiting for its first code.
    pending_totp: Mutex<Option<String>>,
    /// Wrong admin keys or codes in a row, and when the last one came (ms).
    fails: Mutex<(u32, u64)>,
    /// The last two-step step used, so a code can't be used twice.
    last_totp_step: AtomicU64,
    /// When each API key was last used (saved to the settings now and then).
    key_used: Mutex<HashMap<String, u64>>,
    key_used_saved_ms: AtomicU64,
}

/// What proves the person may see API keys again or change two-step codes.
#[derive(Default, Clone, Debug)]
pub struct Proof {
    pub admin_key: String,
    pub code: String,
}

/// Wrong tries allowed before a minute's pause.
const MAX_FAILS: u32 = 5;
const LOCK_MS: u64 = 60_000;

impl Engine {
    pub fn new(config: Config) -> Arc<Engine> {
        Self::with_factory(config, Arc::new(|c: &EndpointConfig, first: bool| crate::drivers::make_driver(c, first)))
    }

    pub fn with_factory(mut config: Config, factory: DriverFactory) -> Arc<Engine> {
        config.normalize();
        let backends = config.endpoints.iter().cloned().map(|c| Arc::new(Backend::new(c))).collect();
        Arc::new(Engine {
            config: RwLock::new(config),
            backends: RwLock::new(backends),
            logs: Mutex::new(VecDeque::new()),
            factory,
            started: Instant::now(),
            total_requests: AtomicU64::new(0),
            scan: Mutex::new(vec![]),
            save_path: Mutex::new(None),
            config_version: AtomicU64::new(1),
            rooms: Mutex::new(BTreeMap::new()),
            last_req: Mutex::new(HashMap::new()),
            https: Mutex::new(None),
            pending_totp: Mutex::new(None),
            fails: Mutex::new((0, 0)),
            last_totp_step: AtomicU64::new(0),
            key_used: Mutex::new(HashMap::new()),
            key_used_saved_ms: AtomicU64::new(0),
        })
    }

    /// The main address: https:// while the server answers HTTPS, else http://.
    pub fn base_url(&self) -> String {
        let cfg = self.config();
        if cfg.https && self.https.lock().unwrap().is_some() {
            cfg.base_url()
        } else {
            cfg.http_url()
        }
    }

    pub fn config(&self) -> Config {
        self.config.read().unwrap().clone()
    }

    /// Apply ordinary settings. Keys, the admin key and two-step codes are left as they are:
    /// they change only through the key actions below.
    pub fn set_config(&self, mut new: Config) -> Result<(), String> {
        let old = self.config();
        new.keep_secrets_from(&old);
        self.commit_config(new, "Settings saved and applied")
    }

    fn commit_config(&self, mut new: Config, note: &str) -> Result<(), String> {
        new.normalize();
        {
            let mut bs = self.backends.write().unwrap();
            let old = std::mem::take(&mut *bs);
            for c in &new.endpoints {
                if let Some(b) = old.iter().find(|b| b.cfg == *c) {
                    bs.push(b.clone());
                } else {
                    bs.push(Arc::new(Backend::new(c.clone())));
                }
            }
        }
        *self.config.write().unwrap() = new.clone();
        self.config_version.fetch_add(1, Ordering::Relaxed);
        if let Some(p) = self.save_path.lock().unwrap().clone() {
            new.save_to(&p).map_err(|e| format!("Could not save settings: {e}"))?;
        }
        self.log("info", "settings", note);
        Ok(())
    }

    // ------------------------------------------------------------ API keys

    fn clean_scope(&self, endpoints: &[String]) -> Vec<String> {
        let cfg = self.config();
        let mut out: Vec<String> = vec![];
        for e in endpoints {
            let e = e.trim().to_ascii_lowercase();
            let known = e == crate::config::MASTERMIND_SCOPE || cfg.endpoint(&e).is_some();
            if known && !out.contains(&e) {
                out.push(e);
            }
        }
        out
    }

    /// Make a new API key. Returns its record with the full key (shown once in the window,
    /// and again later only with the admin key or a two-step code).
    pub fn create_key(&self, name: &str, all_endpoints: bool, endpoints: &[String]) -> Result<crate::config::ApiKey, String> {
        let scope = self.clean_scope(endpoints);
        if !all_endpoints && scope.is_empty() {
            return Err("Pick at least one endpoint (or All endpoints) for the key.".into());
        }
        let key = crate::config::ApiKey {
            id: crate::keys::new_id(),
            name: if name.trim().is_empty() { "API key".into() } else { name.trim().chars().take(60).collect() },
            key: crate::keys::new_api_key(),
            all_endpoints,
            endpoints: if all_endpoints { vec![] } else { scope },
            created_ms: crate::keys::now_ms(),
            last_used_ms: 0,
        };
        let mut cfg = self.config();
        cfg.api_keys.push(key.clone());
        self.commit_config(cfg, &format!("API key \"{}\" made", key.name))?;
        Ok(key)
    }

    /// Rename a key or change what it opens.
    pub fn update_key(&self, id: &str, name: Option<&str>, all_endpoints: Option<bool>, endpoints: Option<&[String]>) -> Result<(), String> {
        let scope = endpoints.map(|e| self.clean_scope(e));
        let mut cfg = self.config();
        let k = cfg.api_keys.iter_mut().find(|k| k.id == id).ok_or("No such key.")?;
        if let Some(n) = name {
            if !n.trim().is_empty() {
                k.name = n.trim().chars().take(60).collect();
            }
        }
        if let Some(a) = all_endpoints {
            k.all_endpoints = a;
        }
        if let Some(s) = scope {
            k.endpoints = s;
        }
        if k.all_endpoints {
            k.endpoints.clear();
        } else if k.endpoints.is_empty() {
            return Err("Pick at least one endpoint (or All endpoints) for the key.".into());
        }
        let note = format!("API key \"{}\" changed", k.name);
        self.commit_config(cfg, &note)
    }

    pub fn delete_key(&self, id: &str) -> Result<(), String> {
        let mut cfg = self.config();
        let before = cfg.api_keys.len();
        let name = cfg.api_keys.iter().find(|k| k.id == id).map(|k| k.name.clone()).unwrap_or_default();
        cfg.api_keys.retain(|k| k.id != id);
        if cfg.api_keys.len() == before {
            return Err("No such key.".into());
        }
        self.key_used.lock().unwrap().remove(id);
        self.commit_config(cfg, &format!("API key \"{name}\" deleted"))
    }

    /// The key a request sent, if it is one of ours; notes when it was used.
    pub fn key_for(&self, sent: &str) -> Option<crate::config::ApiKey> {
        let k = self.config.read().unwrap().api_key(sent).cloned()?;
        let now = crate::keys::now_ms();
        self.key_used.lock().unwrap().insert(k.id.clone(), now);
        // Save "last used" now and then, not on every call.
        let saved = self.key_used_saved_ms.load(Ordering::Relaxed);
        if now.saturating_sub(saved) > 10 * 60_000 {
            self.key_used_saved_ms.store(now, Ordering::Relaxed);
            self.save_last_used();
        }
        Some(k)
    }

    fn save_last_used(&self) {
        let used = self.key_used.lock().unwrap().clone();
        let mut cfg = self.config.write().unwrap();
        for k in &mut cfg.api_keys {
            if let Some(t) = used.get(&k.id) {
                k.last_used_ms = k.last_used_ms.max(*t);
            }
        }
        if let Some(p) = self.save_path.lock().unwrap().clone() {
            let _ = cfg.save_to(&p);
        }
    }

    /// When a key was last used (this run's uses included).
    pub fn key_last_used(&self, k: &crate::config::ApiKey) -> u64 {
        self.key_used.lock().unwrap().get(&k.id).copied().unwrap_or(0).max(k.last_used_ms)
    }

    /// The key list safe to show: secrets cut short, this run's uses included.
    pub fn keys_hidden(&self) -> Vec<crate::config::ApiKey> {
        self.config().api_keys.iter().map(|k| crate::config::ApiKey { last_used_ms: self.key_last_used(k), ..k.hidden() }).collect()
    }

    // ------------------------------------------------------------ proving who is asking

    /// Seconds left of the pause after too many wrong tries (0 = not paused).
    pub fn locked_secs(&self) -> u64 {
        let (n, at) = *self.fails.lock().unwrap();
        let now = crate::keys::now_ms();
        if n >= MAX_FAILS && now < at + LOCK_MS {
            (at + LOCK_MS - now).div_ceil(1000)
        } else {
            0
        }
    }

    /// Whether `proof` holds the admin key or a fresh two-step code. Wrong tries are counted.
    pub fn check_proof(&self, proof: &Proof) -> Result<(), String> {
        let wait = self.locked_secs();
        if wait > 0 {
            return Err(format!("Too many wrong tries. Try again in {wait} seconds."));
        }
        let cfg = self.config();
        let ok = if !proof.admin_key.trim().is_empty() {
            crate::keys::admin_matches(&cfg.admin_key_hash, &proof.admin_key)
        } else if !proof.code.trim().is_empty() && cfg.totp_enabled {
            self.use_code(&cfg.totp_secret, &proof.code)
        } else {
            return Err(if cfg.admin_key_hash.is_empty() && !cfg.totp_enabled {
                "Make an admin key or set up two-step codes first, then use one to show keys again.".into()
            } else {
                "Type the admin key or a two-step code.".into()
            });
        };
        let mut f = self.fails.lock().unwrap();
        if ok {
            *f = (0, 0);
            Ok(())
        } else {
            let n = if f.0 >= MAX_FAILS { 1 } else { f.0 + 1 };
            *f = (n, crate::keys::now_ms());
            Err(if n >= MAX_FAILS { "That's not right. Too many wrong tries: wait a minute.".into() } else { "That's not right.".into() })
        }
    }

    /// Accept a code once (a code that already worked is refused).
    fn use_code(&self, secret: &str, code: &str) -> bool {
        match crate::keys::totp_step(secret, code, crate::keys::now_secs()) {
            Some(step) => {
                let last = self.last_totp_step.load(Ordering::Relaxed);
                if step <= last {
                    return false;
                }
                self.last_totp_step.store(step, Ordering::Relaxed);
                true
            }
            None => false,
        }
    }

    /// The full key, for someone who gave the admin key or a two-step code.
    pub fn reveal_key(&self, id: &str, proof: &Proof) -> Result<String, String> {
        if !self.config().api_keys.iter().any(|k| k.id == id) {
            return Err("No such key.".into());
        }
        self.check_proof(proof)?;
        let k = self.config().api_keys.into_iter().find(|k| k.id == id).ok_or("No such key.")?;
        self.log("info", "keys", &format!("API key \"{}\" shown again", k.name));
        Ok(k.key)
    }

    // ------------------------------------------------------------ admin key

    /// Make (or replace) the admin key. The full key is returned only this once.
    pub fn generate_admin_key(&self) -> Result<String, String> {
        let key = crate::keys::new_admin_key();
        let mut cfg = self.config();
        let replacing = !cfg.admin_key_hash.is_empty();
        cfg.admin_key_hash = crate::keys::sha256_hex(&key);
        cfg.admin_key_hint = crate::keys::hint(&key);
        self.commit_config(cfg, if replacing { "Admin key replaced" } else { "Admin key made" })?;
        Ok(key)
    }

    pub fn remove_admin_key(&self) -> Result<(), String> {
        let mut cfg = self.config();
        cfg.admin_key_hash.clear();
        cfg.admin_key_hint.clear();
        self.commit_config(cfg, "Admin key removed: the control panel opens from this computer only")
    }

    // ------------------------------------------------------------ two-step codes

    /// Start setting up two-step codes: a new secret, its address and QR code. Nothing changes
    /// until a code from the app is confirmed.
    pub fn totp_start(&self) -> Value {
        let secret = crate::keys::new_totp_secret();
        *self.pending_totp.lock().unwrap() = Some(secret.clone());
        let uri = crate::keys::otpauth_uri(&secret);
        json!({ "secret": secret, "uri": uri, "qr": crate::keys::qr_rows(&uri) })
    }

    /// The secret being set up, if any (for the window's QR code).
    pub fn totp_pending(&self) -> Option<String> {
        self.pending_totp.lock().unwrap().clone()
    }

    pub fn totp_cancel(&self) {
        *self.pending_totp.lock().unwrap() = None;
    }

    /// Finish setting up with the first code the app shows.
    pub fn totp_confirm(&self, code: &str) -> Result<(), String> {
        let secret = self.totp_pending().ok_or("Start setting up two-step codes first.")?;
        if crate::keys::totp_step(&secret, code, crate::keys::now_secs()).is_none() {
            return Err("That code doesn't match. Check the phone's clock and try the newest code.".into());
        }
        let mut cfg = self.config();
        cfg.totp_secret = secret;
        cfg.totp_enabled = true;
        self.pending_totp.lock().unwrap().take();
        self.last_totp_step.store(0, Ordering::Relaxed);
        self.commit_config(cfg, "Two-step codes turned on")
    }

    /// Turn two-step codes off (needs the admin key or a current code).
    pub fn totp_off(&self, proof: &Proof) -> Result<(), String> {
        let cfg = self.config();
        if !cfg.totp_enabled {
            return Ok(());
        }
        self.check_proof(proof)?;
        let mut cfg = self.config();
        cfg.totp_enabled = false;
        cfg.totp_secret.clear();
        self.commit_config(cfg, "Two-step codes turned off")
    }

    pub fn backends(&self) -> Vec<Arc<Backend>> {
        self.backends.read().unwrap().clone()
    }

    pub fn backend(&self, id: &str) -> Option<Arc<Backend>> {
        self.backends().into_iter().find(|b| b.cfg.id.eq_ignore_ascii_case(id))
    }

    /// Find the backend a `model` field points to (id, model name, mention or name).
    pub fn resolve_model(&self, model: &str) -> Option<Arc<Backend>> {
        let m = model.trim().trim_start_matches('@').to_ascii_lowercase();
        let m = m.split('/').next().unwrap_or("").to_string();
        let bs = self.backends();
        bs.iter()
            .find(|b| b.cfg.id.to_ascii_lowercase() == m)
            .or_else(|| bs.iter().find(|b| b.cfg.model.to_ascii_lowercase() == m))
            .or_else(|| bs.iter().find(|b| b.cfg.mention.to_ascii_lowercase() == m))
            .or_else(|| bs.iter().find(|b| crate::config::slug(&b.cfg.name) == m))
            .cloned()
    }

    pub fn log(&self, level: &str, source: &str, text: &str) {
        let mut l = self.logs.lock().unwrap();
        l.push_back(LogLine { time_ms: crate::now_millis(), level: level.into(), source: source.into(), text: text.into() });
        while l.len() > 500 {
            l.pop_front();
        }
    }

    pub fn logs(&self) -> Vec<LogLine> {
        self.logs.lock().unwrap().iter().cloned().collect()
    }

    /// Before quitting: save when keys were last used and close every live session.
    pub fn shutdown(&self) {
        self.save_last_used();
        for e in self.config().endpoints {
            if let Some(b) = self.backend(&e.id) {
                b.pool.lock().unwrap().clear();
            }
        }
    }

    /// Close every live session of an endpoint (the next message starts fresh).
    pub fn restart(&self, id: &str) -> bool {
        if let Some(b) = self.backend(id) {
            b.pool.lock().unwrap().clear();
            b.opened_any.store(false, Ordering::Relaxed);
            b.stats.lock().unwrap().last_error = None;
            self.log("info", &b.cfg.id, "Sessions closed");
            true
        } else {
            false
        }
    }

    /// Open a session ahead of time so the first message answers faster.
    pub fn warm(&self, id: &str) -> Result<(), String> {
        let b = self.backend(id).ok_or("No such endpoint")?;
        let first = !b.opened_any.swap(true, Ordering::Relaxed);
        let d = (self.factory)(&b.cfg, first)?;
        let key = fingerprint("", &[], &[], false);
        let mut p = b.pool.lock().unwrap();
        p.push(Pooled { driver: d, key, last_used: Instant::now() });
        self.log("info", &b.cfg.id, "Session opened");
        Ok(())
    }

    /// One chat turn with one backend.
    pub fn chat(
        &self,
        b: &Arc<Backend>,
        req: &ChatRequest,
        opts: &ChatOpts,
        on_delta: &mut dyn FnMut(&str),
    ) -> Result<ChatReply, String> {
        if !b.cfg.enabled {
            return Err(format!("{} is switched off in LocalAPI", b.cfg.name));
        }
        self.total_requests.fetch_add(1, Ordering::Relaxed);
        let t0 = Instant::now();
        {
            let mut s = b.stats.lock().unwrap();
            s.busy += 1;
            s.requests += 1;
            s.last_used = crate::now_secs();
        }
        let r = self.chat_inner(b, req, opts, on_delta);
        let ms = t0.elapsed().as_millis() as u64;
        let mut s = b.stats.lock().unwrap();
        s.busy = s.busy.saturating_sub(1);
        s.last_latency_ms = ms;
        s.latencies.push_back(ms as f32);
        while s.latencies.len() > 40 {
            s.latencies.pop_front();
        }
        match &r {
            Ok(rep) => {
                s.tokens_in += rep.input_tokens;
                s.tokens_out += rep.output_tokens;
                s.last_error = None;
                drop(s);
                let what = if rep.tool_calls.is_empty() {
                    format!("Answered in {:.1}s", ms as f64 / 1000.0)
                } else {
                    format!("Asked for {} tool call(s) in {:.1}s", rep.tool_calls.len(), ms as f64 / 1000.0)
                };
                self.log("info", &b.cfg.id, &what);
            }
            Err(e) => {
                s.errors += 1;
                s.last_error = Some(e.clone());
                drop(s);
                self.log("error", &b.cfg.id, e);
            }
        }
        r
    }

    fn chat_inner(
        &self,
        b: &Arc<Backend>,
        req: &ChatRequest,
        opts: &ChatOpts,
        on_delta: &mut dyn FnMut(&str),
    ) -> Result<ChatReply, String> {
        if req.messages.iter().all(|m| m.role == Role::System) {
            return Err("The conversation has no message to answer".into());
        }
        let cfg = &b.cfg;
        let system = req.system_text();
        let ti = tail_start(&req.messages);
        let key = opts
            .lookup_key
            .unwrap_or_else(|| fingerprint(&system, &req.tools, &req.messages[..ti], opts.users_only));

        // Reuse the live session that has seen exactly this conversation.
        let mut taken: Option<Pooled> = None;
        {
            let mut pool = b.pool.lock().unwrap();
            pool.retain_mut(|p| p.driver.alive());
            if let Some(i) = pool.iter().position(|p| p.key == key) {
                taken = Some(pool.remove(i));
            }
        }
        let (mut sess, prompt, reused) = match taken {
            Some(p) => {
                let mut prompt = String::new();
                if let Some(raw) = &opts.raw_prompt {
                    prompt.push_str(raw);
                } else {
                    if let Some(pre) = &opts.tail_prefix {
                        prompt.push_str(pre);
                        prompt.push_str("\n\n");
                    }
                    prompt.push_str(&render_tail(req, true));
                }
                (p, prompt, true)
            }
            None => {
                let first = !b.opened_any.swap(true, Ordering::Relaxed);
                let driver = (self.factory)(cfg, first)?;
                (Pooled { driver, key, last_used: Instant::now() }, render_full(req, "Assistant"), false)
            }
        };
        if !reused && !sess.driver.stateless() {
            self.log("info", &cfg.id, "Opened a live session for a new conversation");
        }
        let use_text_tools = !req.tools.is_empty() && !sess.driver.stateless();
        let stream = opts.stream && !use_text_tools;
        let input = TurnInput { prompt: prompt.clone(), full: req };
        let res = sess.driver.turn(&input, &mut |d| {
            if stream {
                on_delta(d)
            }
        })?;
        if let Some(id) = sess.driver.session_id() {
            b.stats.lock().unwrap().session_id = Some(id);
        }

        let (text, calls) = if use_text_tools && req.tool_choice.as_deref() != Some("none") {
            parse_tool_calls(&res.text, &req.tools)
        } else {
            (res.text.trim().to_string(), res.native_tool_calls.clone())
        };
        if !stream && !text.is_empty() {
            on_delta(&text);
        }

        // Remember what this session has now seen.
        if !sess.driver.stateless() {
            let mut seen: Vec<Msg> = req.messages.clone();
            let mut am = Msg::assistant(text.clone());
            am.tool_calls = calls.clone();
            seen.push(am);
            sess.key = opts
                .store_key
                .unwrap_or_else(|| fingerprint(&system, &req.tools, &seen, opts.users_only));
            sess.last_used = Instant::now();
            let mut pool = b.pool.lock().unwrap();
            pool.push(sess);
            while pool.len() > cfg.max_sessions.max(1) {
                if let Some(i) = pool.iter().enumerate().min_by_key(|(_, p)| p.last_used).map(|(i, _)| i) {
                    pool.remove(i);
                }
            }
        }

        let stop = if calls.is_empty() { StopReason::EndTurn } else { StopReason::ToolUse };
        Ok(ChatReply {
            input_tokens: res.input_tokens.unwrap_or_else(|| estimate_tokens(&prompt)),
            output_tokens: res.output_tokens.unwrap_or_else(|| estimate_tokens(&res.text)),
            text,
            tool_calls: calls,
            model: cfg.model.clone(),
            stop,
        })
    }

    /// Backends singled out with @mentions in a message (empty: none named).
    pub fn mentioned(&self, text: &str) -> Vec<Arc<Backend>> {
        let bs = self.backends();
        let mut out: Vec<Arc<Backend>> = vec![];
        let chars: Vec<char> = text.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            if chars[i] == '@' && (i == 0 || !chars[i - 1].is_ascii_alphanumeric()) {
                let w: String = chars[i + 1..]
                    .iter()
                    .take_while(|c| c.is_ascii_alphanumeric() || **c == '-' || **c == '_')
                    .collect::<String>()
                    .to_ascii_lowercase();
                let w = w.trim_end_matches(['-', '_']).to_string();
                if w == "all" || w == "everyone" {
                    return vec![];
                }
                if let Some(b) = bs.iter().find(|b| b.cfg.enabled && (b.cfg.mention == w || b.cfg.id == w)) {
                    if !out.iter().any(|o| o.cfg.id == b.cfg.id) {
                        out.push(b.clone());
                    }
                }
                i += w.len().max(1);
            }
            i += 1;
        }
        out
    }

    fn audit_file(&self) -> Option<PathBuf> {
        self.save_path.lock().unwrap().as_ref().and_then(|p| p.parent().map(|d| d.join("audit.jsonl")))
    }

    fn with_ws<R>(&self, ws: &str, f: impl FnOnce(&mut Workspace, Option<&PathBuf>) -> R) -> R {
        let file = self.audit_file();
        let consent = self.config().sharing_consent.get(ws).cloned();
        let mut rooms = self.rooms.lock().unwrap();
        let w = rooms.entry(ws.to_string()).or_insert_with(|| {
            let mut w = Workspace::new(ws);
            w.consent = consent;
            w
        });
        f(w, file.as_ref())
    }

    /// A copy of a workspace: consent, audit trail, envelopes, records, receipts.
    pub fn workspace(&self, ws: &str) -> Workspace {
        self.with_ws(ws, |w, _| w.clone())
    }

    pub fn workspace_ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.rooms.lock().unwrap().keys().cloned().collect();
        for k in self.config().sharing_consent.keys() {
            if !ids.contains(k) {
                ids.push(k.clone());
            }
        }
        ids
    }

    /// Allow or stop models in a workspace seeing each other's messages. Audited and saved.
    pub fn set_consent(&self, ws: &str, granted: bool, by: &str) {
        let c = room::Consent { granted, by: by.into(), at: crate::now_secs() };
        self.with_ws(ws, |w, file| {
            w.consent = Some(c.clone());
            let what = if granted { "Sharing between models allowed" } else { "Sharing between models stopped" };
            w.audit("consent", by, "workspace", None, what, file);
        });
        let mut cfg = self.config();
        cfg.sharing_consent.insert(ws.to_string(), c);
        let _ = self.set_config(cfg);
    }

    fn room_request(&self, b: &Backend, req: &ChatRequest, room: &[String]) -> ChatRequest {
        let mut r = req.clone();
        let intro = format!(
            "You are {} (@{}) in LocalAPI's Mastermind group chat with: {}. Answer as yourself and keep it focused. \
You can address another model with its @name; it will see your message and may answer you. \
Never grade or score your own answers: only other models review them.",
            b.cfg.name,
            b.cfg.mention,
            room.join(", ")
        );
        r.messages.insert(0, Msg::new(Role::System, intro));
        r
    }

    /// Switch an endpoint on/off, or in/out of the Mastermind room, and apply it at once.
    /// Switching an endpoint off closes its live sessions.
    pub fn switch_endpoint(&self, id: &str, enabled: Option<bool>, in_mastermind: Option<bool>) -> Result<EndpointConfig, String> {
        let mut cfg = self.config();
        let e = cfg.endpoints.iter_mut().find(|e| e.id == id).ok_or_else(|| format!("No endpoint called {id}"))?;
        if let Some(v) = enabled {
            e.enabled = v;
        }
        if let Some(v) = in_mastermind {
            e.in_mastermind = v;
        }
        let (name, out) = (e.name.clone(), e.clone());
        self.set_config(cfg)?;
        let mut what = vec![];
        if let Some(v) = enabled {
            what.push(if v { "switched on" } else { "switched off" });
        }
        if let Some(v) = in_mastermind {
            what.push(if v { "joined the Mastermind room" } else { "left the Mastermind room" });
        }
        self.log("info", "settings", &format!("{name} {}", what.join(" and ")));
        Ok(out)
    }

    /// Mastermind: every model in the room answers (or only the @mentioned ones),
    /// then models answer each other when they @mention one another.
    pub fn mastermind(&self, req: &ChatRequest, ws: &str, on_event: &(dyn Fn(MmEvent) + Sync)) -> Result<MmOutcome, String> {
        let cfg = self.config();
        if !cfg.mastermind_enabled {
            return Err("Mastermind is switched off".into());
        }
        let last = req.last_user_text();
        let named = self.mentioned(&last);
        // Models switched off for the room don't answer, even when @mentioned.
        let (named_in, named_out): (Vec<Arc<Backend>>, Vec<Arc<Backend>>) = named.into_iter().partition(|b| b.cfg.in_mastermind);
        let off_notices: Vec<String> = named_out
            .iter()
            .map(|b| format!("{} is switched off for Mastermind, so it wasn't asked. Switch it on in the room to include it.", b.cfg.name))
            .collect();
        let targets: Vec<Arc<Backend>> = if named_in.is_empty() && named_out.is_empty() {
            self.backends().into_iter().filter(|b| b.cfg.enabled && b.cfg.in_mastermind).collect()
        } else {
            named_in
        };
        if targets.is_empty() {
            if let Some(n) = off_notices.first() {
                return Err(n.clone());
            }
            return Err("No models are in the Mastermind room yet. Switch some on in the room.".into());
        }
        // The whole room (not only who is named now), so each model's session stays the same.
        let room_list: Vec<String> = self
            .backends()
            .iter()
            .filter(|b| b.cfg.enabled && b.cfg.in_mastermind)
            .map(|b| format!("@{} ({})", b.cfg.mention, b.cfg.name))
            .collect();
        self.last_req.lock().unwrap().insert(ws.to_string(), req.clone());
        let (round, sharing) = self.with_ws(ws, |w, _| {
            w.round += 1;
            (w.round, w.sharing_allowed())
        });
        let mut notices: Vec<String> = off_notices;

        // The group's previous answers, if this workspace allows sharing.
        let ti = tail_start(&req.messages);
        let previous = if cfg.mastermind_shared_context && ti > 0 {
            req.messages.get(ti - 1).filter(|m| m.role == Role::Assistant && !m.text.trim().is_empty()).map(|m| m.text.clone())
        } else {
            None
        };
        let mut prefix: Option<String> = None;
        let mut prefix_gate = String::new();
        if let Some(prev) = previous {
            if !sharing {
                notices.push("Models did not see each other's last answers: sharing isn't allowed in this workspace yet.".into());
                self.with_ws(ws, |w, f| w.audit("withheld", "group", "room", None, "No consent: previous answers not shared", f));
            } else {
                let g = gate::assess(&prev);
                self.with_ws(ws, |w, f| w.audit("intent", "group", "room", None, &format!("Share previous answers ({} chars)", prev.len()), f));
                if g.decision == Decision::Block {
                    let why: Vec<String> = g.findings.iter().filter(|f| f.decision == Decision::Block).map(|f| f.rule.clone()).collect();
                    notices.push(format!("The risk gate kept the previous answers private ({}).", why.join(", ")));
                    self.with_ws(ws, |w, f| w.audit("blocked", "group", "room", None, &why.join(", "), f));
                } else {
                    prefix = Some(advisory("the group", "all", &g.text));
                    prefix_gate = g.decision.label().to_string();
                    self.with_ws(ws, |w, f| w.audit("transmitted", "group", "room", None, &format!("Gate: {} ({})", g.decision.label(), g.rules), f));
                }
            }
        }

        let jobs: Vec<MmJob> = targets
            .iter()
            .map(|b| MmJob {
                backend: b.clone(),
                slot: b.cfg.id.clone(),
                kind: "answer",
                to: "you".into(),
                parent: None,
                prompt: None,
                cross: prefix.is_some(),
                gate: prefix_gate.clone(),
            })
            .collect();
        let mut answers = self.run_jobs(jobs, req, &room_list, ws, round, prefix.as_deref(), on_event);

        // Models answering each other.
        let mut frontier: Vec<usize> = (0..answers.len()).collect();
        let mut cross_calls = 0usize;
        let mut hop = 0u32;
        let mut tripped = false;
        while hop < room::MAX_HOPS {
            let mut jobs = vec![];
            for &i in &frontier {
                let a = &answers[i];
                let Ok(rep) = &a.result else { continue };
                for m in self.mentioned(&rep.text) {
                    if m.cfg.id == a.id || !(m.cfg.in_mastermind || targets.iter().any(|t| t.cfg.id == m.cfg.id)) {
                        continue;
                    }
                    if !sharing {
                        let n = format!("{} mentioned @{}, but models can't message each other here until you allow sharing.", a.name, m.cfg.mention);
                        if !notices.contains(&n) {
                            notices.push(n);
                        }
                        continue;
                    }
                    if cross_calls >= room::MAX_CROSS_CALLS {
                        tripped = true;
                        continue;
                    }
                    let env_id = a.envelope.as_ref().map(|e| e.id.clone());
                    let g = gate::assess(&rep.text);
                    self.with_ws(ws, |w, f| {
                        w.audit("intent", &a.id, &m.cfg.id, env_id.as_deref(), &format!("Reply request ({} chars)", rep.text.len()), f)
                    });
                    if g.decision == Decision::Block {
                        let why: Vec<String> = g.findings.iter().filter(|f| f.decision == Decision::Block).map(|f| f.rule.clone()).collect();
                        notices.push(format!("The risk gate stopped {}'s message to @{} ({}).", a.name, m.cfg.mention, why.join(", ")));
                        self.with_ws(ws, |w, f| w.audit("blocked", &a.id, &m.cfg.id, env_id.as_deref(), &why.join(", "), f));
                        continue;
                    }
                    self.with_ws(ws, |w, f| {
                        w.audit("transmitted", &a.id, &m.cfg.id, env_id.as_deref(), &format!("Gate: {} ({})", g.decision.label(), g.rules), f)
                    });
                    cross_calls += 1;
                    let prompt = format!(
                        "{}\n\nReply to {} directly and briefly. Mention @{} only if you need them to answer you again.",
                        advisory(&a.name, &a.mention, &g.text),
                        a.name,
                        a.mention
                    );
                    jobs.push(MmJob {
                        backend: m.clone(),
                        slot: format!("{}#reply{}-{}", m.cfg.id, hop + 1, cross_calls),
                        kind: "reply",
                        to: a.id.clone(),
                        parent: env_id,
                        prompt: Some(prompt),
                        cross: true,
                        gate: g.decision.label().to_string(),
                    });
                }
            }
            if jobs.is_empty() {
                break;
            }
            let start = answers.len();
            let more = self.run_jobs(jobs, req, &room_list, ws, round, None, on_event);
            answers.extend(more);
            frontier = (start..answers.len()).collect();
            hop += 1;
        }
        if tripped {
            notices.push(format!("Circuit breaker: stopped after {} model-to-model messages this turn.", room::MAX_CROSS_CALLS));
        }
        Ok(MmOutcome { workspace: ws.to_string(), answers, notices })
    }

    #[allow(clippy::too_many_arguments)]
    fn run_jobs(
        &self,
        jobs: Vec<MmJob>,
        req: &ChatRequest,
        room_list: &[String],
        ws: &str,
        round: u32,
        prefix: Option<&str>,
        on_event: &(dyn Fn(MmEvent) + Sync),
    ) -> Vec<MmAnswer> {
        let mut out = vec![];
        std::thread::scope(|s| {
            let handles: Vec<_> = jobs
                .into_iter()
                .map(|job| {
                    s.spawn(move || {
                        let b = job.backend.clone();
                        on_event(MmEvent::Started { slot: &job.slot, backend: &b.cfg.id, kind: job.kind, to: &job.to });
                        let r = self.room_request(&b, req, room_list);
                        let t0 = Instant::now();
                        let slot = job.slot.clone();
                        let result = match &job.prompt {
                            None => {
                                let opts = ChatOpts {
                                    users_only: true,
                                    tail_prefix: prefix.map(String::from),
                                    stream: true,
                                    ..Default::default()
                                };
                                self.chat(&b, &r, &opts, &mut |d| on_event(MmEvent::Delta { slot: &slot, text: d }))
                            }
                            Some(p) => {
                                let key = fingerprint(&r.system_text(), &r.tools, &r.messages, true);
                                let mut r2 = r.clone();
                                r2.messages.push(Msg::user(p.clone()));
                                let opts = ChatOpts {
                                    users_only: true,
                                    stream: true,
                                    lookup_key: Some(key),
                                    store_key: Some(key),
                                    raw_prompt: Some(p.clone()),
                                    ..Default::default()
                                };
                                self.chat(&b, &r2, &opts, &mut |d| on_event(MmEvent::Delta { slot: &slot, text: d }))
                            }
                        };
                        let ms = t0.elapsed().as_millis() as u64;
                        on_event(MmEvent::Done { slot: &job.slot, ok: result.is_ok() });
                        self.seal(job, &b, ws, round, ms, result)
                    })
                })
                .collect();
            for h in handles {
                if let Ok(a) = h.join() {
                    out.push(a);
                }
            }
        });
        out
    }

    /// Envelope, driver record, receipt and audit line for one finished call.
    fn seal(&self, job: MmJob, b: &Backend, ws: &str, round: u32, ms: u64, result: Result<ChatReply, String>) -> MmAnswer {
        let (envelope, record, receipt) = match &result {
            Ok(rep) => {
                let env = Envelope::new(ws, round, &b.cfg.id, vec![job.to.clone()], job.kind, job.parent.clone(), &rep.text);
                let g = gate::assess(&rep.text);
                let checks: Vec<String> = g.findings.iter().map(|f| format!("{}: {}", f.rule, f.detail)).collect();
                let rec = DriverRecord::new(&env, g.decision, checks);
                let est = room::estimate_cost(&format!("{} {}", b.cfg.id, b.cfg.model), rep.input_tokens, rep.output_tokens);
                let rc = Receipt {
                    id: crate::short_id("rcpt_"),
                    t: crate::now_secs(),
                    workspace: ws.into(),
                    from: if job.kind == "reply" { job.to.clone() } else { "you".into() },
                    to: b.cfg.id.clone(),
                    envelope: Some(env.id.clone()),
                    cross_model: job.cross,
                    input_tokens: rep.input_tokens,
                    output_tokens: rep.output_tokens,
                    latency_ms: ms,
                    est_cost_usd: est,
                    billed_usd: 0.0,
                    gate: job.gate.clone(),
                };
                (Some(env), Some(rec), Some(rc))
            }
            Err(_) => (None, None, None),
        };
        self.with_ws(ws, |w, f| {
            let detail = match (&result, &receipt) {
                (Ok(_), Some(rc)) => rc.line(),
                (Err(e), _) => format!("Failed: {e}"),
                _ => String::new(),
            };
            w.audit("call", &job.to, &b.cfg.id, envelope.as_ref().map(|e| e.id.as_str()), &detail, f);
            if let Some(e) = &envelope {
                w.envelopes.push(e.clone());
            }
            if let Some(r) = &record {
                w.records.push(r.clone());
            }
            if let Some(r) = &receipt {
                w.receipts.push(r.clone());
            }
        });
        MmAnswer {
            slot: job.slot,
            id: b.cfg.id.clone(),
            name: b.cfg.name.clone(),
            mention: b.cfg.mention.clone(),
            color: b.cfg.color.clone(),
            kind: job.kind.into(),
            to: job.to,
            result,
            envelope,
            record,
            receipt,
        }
    }

    /// Ask a different model to review an envelope. The verdict goes into
    /// LocalAPI's driver record, never into the author's envelope.
    pub fn review(&self, ws: &str, envelope_id: &str, reviewer: Option<&str>) -> Result<DriverRecord, String> {
        let (env, sharing) = self.with_ws(ws, |w, _| (w.envelope(envelope_id).cloned(), w.sharing_allowed()));
        let env = env.ok_or("That message is not in this workspace")?;
        env.validate()?;
        let reviewer = match reviewer {
            Some(r) => self.backend(r).ok_or("No such reviewer")?,
            None => self
                .backends()
                .into_iter()
                .find(|b| b.cfg.enabled && b.cfg.in_mastermind && b.cfg.id != env.from)
                .ok_or("No other model is available to review this")?,
        };
        if reviewer.cfg.id.eq_ignore_ascii_case(&env.from) {
            self.with_ws(ws, |w, f| w.audit("verdict-refused", &reviewer.cfg.id, &env.from, Some(&env.id), "A model cannot grade its own work", f));
            return Err(format!("{} cannot review its own message", reviewer.cfg.name));
        }
        if !sharing {
            return Err("Allow sharing in this workspace first: a review sends one model's message to another.".into());
        }
        let g = gate::assess(&env.body);
        self.with_ws(ws, |w, f| w.audit("intent", &env.from, &reviewer.cfg.id, Some(&env.id), "Review request", f));
        if g.decision == Decision::Block {
            self.with_ws(ws, |w, f| w.audit("blocked", &env.from, &reviewer.cfg.id, Some(&env.id), "Risk gate", f));
            return Err("The risk gate kept this message private".into());
        }
        self.with_ws(ws, |w, f| w.audit("transmitted", &env.from, &reviewer.cfg.id, Some(&env.id), &format!("Gate: {}", g.decision.label()), f));
        let author = self.backend(&env.from).map(|b| (b.cfg.name.clone(), b.cfg.mention.clone())).unwrap_or((env.from.clone(), env.from.clone()));
        let prompt = format!(
            "{}\n\nReview that message for correctness and usefulness. Answer ONLY with JSON like {{\"score\": 0-10, \"verdict\": \"pass\" | \"revise\" | \"fail\", \"note\": \"one sentence\"}}.",
            advisory(&author.0, &author.1, &g.text)
        );
        let base = self.last_req.lock().unwrap().get(ws).cloned().unwrap_or_else(|| ChatRequest {
            messages: vec![Msg::user("(Mastermind review)")],
            ..Default::default()
        });
        let room_list: Vec<String> = self
            .backends()
            .iter()
            .filter(|b| b.cfg.enabled && b.cfg.in_mastermind)
            .map(|b| format!("@{} ({})", b.cfg.mention, b.cfg.name))
            .collect();
        let job = MmJob {
            backend: reviewer.clone(),
            slot: format!("{}#review", reviewer.cfg.id),
            kind: "review",
            to: env.from.clone(),
            parent: Some(env.id.clone()),
            prompt: Some(prompt),
            cross: true,
            gate: g.decision.label().to_string(),
        };
        let round = self.with_ws(ws, |w, _| w.round);
        let ans = self.run_jobs(vec![job], &base, &room_list, ws, round, None, &|_| {});
        let ans = ans.into_iter().next().ok_or("The review did not run")?;
        let rep = ans.result?;
        let (score, verdict, note) = room::parse_grade(&rep.text)?;
        let rid = reviewer.cfg.id.clone();
        self.with_ws(ws, |w, f| {
            let res = match w.record_mut(&env.id) {
                Some(rec) => rec.set_verdict(&rid, score, &verdict, &note).map(|_| rec.clone()),
                None => Err("No record for that message".into()),
            };
            match &res {
                Ok(_) => w.audit("verdict", &rid, &env.from, Some(&env.id), &format!("{score}/10, {verdict}"), f),
                Err(e) => w.audit("verdict-refused", &rid, &env.from, Some(&env.id), e, f),
            }
            res
        })
    }

    /// The combined Mastermind answer as one reply (with receipts at the end).
    pub fn combine(out: &MmOutcome, receipts_in_text: bool) -> ChatReply {
        let mut text = String::new();
        for n in &out.notices {
            text.push_str(&format!("> {n}\n\n"));
        }
        let mut calls = vec![];
        let (mut it, mut ot) = (0, 0);
        let mut first = true;
        for a in &out.answers {
            if !first {
                text.push_str("\n\n");
            }
            first = false;
            let who = if a.kind == "reply" {
                format!("**{}** (@{}) → @{}", a.name, a.mention, a.to)
            } else {
                format!("**{}** (@{})", a.name, a.mention)
            };
            match &a.result {
                Ok(r) => {
                    text.push_str(&format!("{who}:\n{}", r.text));
                    calls.extend(r.tool_calls.iter().cloned());
                    it += r.input_tokens;
                    ot += r.output_tokens;
                }
                Err(e) => text.push_str(&format!("{who} could not answer: {e}")),
            }
        }
        if receipts_in_text {
            let lines: Vec<String> = out.answers.iter().filter_map(|a| a.receipt.as_ref()).map(|r| format!("- {}", r.line())).collect();
            if !lines.is_empty() {
                text.push_str("\n\n---\nReceipts:\n");
                text.push_str(&lines.join("\n"));
            }
        }
        ChatReply {
            text,
            stop: if calls.is_empty() { StopReason::EndTurn } else { StopReason::ToolUse },
            tool_calls: calls,
            model: "mastermind".into(),
            input_tokens: it,
            output_tokens: ot,
        }
    }

    pub fn rescan(&self) -> Vec<Detected> {
        let found = crate::scanner::scan();
        *self.scan.lock().unwrap() = found.clone();
        let n = found.iter().filter(|d| d.found).count();
        self.log("info", "scanner", &format!("Scan finished: {n} agent(s) and model servers found"));
        found
    }

    pub fn uptime_secs(&self) -> u64 {
        self.started.elapsed().as_secs()
    }

    /// Everything the web panel shows.
    pub fn state_json(&self) -> Value {
        let cfg = self.config();
        let backends: Vec<Value> = self
            .backends()
            .iter()
            .map(|b| {
                let s = b.stats.lock().unwrap().clone();
                json!({
                    "id": b.cfg.id,
                    "status": b.status().label(),
                    "live_sessions": b.live_sessions(),
                    "requests": s.requests,
                    "errors": s.errors,
                    "tokens_in": s.tokens_in,
                    "tokens_out": s.tokens_out,
                    "last_latency_ms": s.last_latency_ms,
                    "latencies": s.latencies.iter().cloned().collect::<Vec<f32>>(),
                    "last_error": s.last_error,
                    "session_id": s.session_id,
                    "busy": s.busy,
                })
            })
            .collect();
        let scan: Vec<Value> = self.scan.lock().unwrap().iter().map(|d| serde_json::to_value(d).unwrap_or(Value::Null)).collect();
        let logs: Vec<Value> = self
            .logs()
            .iter()
            .rev()
            .take(200)
            .map(|l| json!({ "t": l.time_ms as u64, "level": l.level, "source": l.source, "text": l.text }))
            .collect();
        json!({
            "app": "LocalAPI",
            "version": env!("CARGO_PKG_VERSION"),
            "uptime_secs": self.uptime_secs(),
            "total_requests": self.total_requests.load(Ordering::Relaxed),
            "base_url": self.base_url(),
            "http_url": cfg.http_url(),
            "https": self.https.lock().unwrap().clone(),
            "config": Config { api_keys: self.keys_hidden(), ..cfg.redacted() },
            "security": {
                "admin_key_set": !cfg.admin_key_hash.is_empty(),
                "admin_key_hint": cfg.admin_key_hint,
                "totp_enabled": cfg.totp_enabled,
                "keys_open": cfg.api_keys.is_empty(),
                "locked_secs": self.locked_secs(),
            },
            "backends": backends,
            "scan": scan,
            "logs": logs,
        })
    }
}
