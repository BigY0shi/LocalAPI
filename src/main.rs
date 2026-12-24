//! LocalAPI: the native Windows app (and a headless `--serve` mode).
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod gui;

use localapi::config::Config;
use localapi::engine::Engine;
use std::path::PathBuf;
use std::sync::Arc;

struct Args {
    screenshot: Option<PathBuf>,
    serve: bool,
    port: Option<u16>,
    /// Start tucked away in the system tray (used when starting with Windows).
    tray: bool,
}

fn parse_args() -> Args {
    let mut a = Args { screenshot: None, serve: false, port: None, tray: false };
    let v: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < v.len() {
        match v[i].as_str() {
            "--screenshot" => {
                i += 1;
                a.screenshot = v.get(i).map(PathBuf::from);
            }
            "--serve" => a.serve = true,
            "--tray" => a.tray = true,
            "--port" => {
                i += 1;
                a.port = v.get(i).and_then(|p| p.parse().ok());
            }
            _ => {}
        }
        i += 1;
    }
    a
}

/// On first launch, find the agents on this PC and give each one an endpoint.
/// Later, agents LocalAPI newly supports get an endpoint once when found; removed ones stay removed.
fn first_run(engine: &Arc<Engine>) {
    let found = engine.rescan();
    let mut cfg = engine.config();
    let mut changed = false;
    if cfg.scanned_once && cfg.offered_agents.is_empty() {
        // Settings from version 1 had already been offered these.
        cfg.offered_agents = ["claude", "codex", "gemini", "qwen", "opencode", "copilot", "ollama", "lmstudio"].map(String::from).to_vec();
        changed = true;
    }
    let fresh = !cfg.scanned_once || cfg.endpoints.is_empty();
    for d in found.iter().filter(|d| d.found) {
        if fresh || !cfg.offered_agents.contains(&d.id) {
            if cfg.endpoint(&d.id).is_none() {
                cfg.endpoints.push(d.suggested.clone());
                engine.log("info", "scan", &format!("Found {} and gave it an endpoint", d.name));
            }
            if !cfg.offered_agents.contains(&d.id) {
                cfg.offered_agents.push(d.id.clone());
            }
            changed = true;
        }
    }
    if !cfg.scanned_once {
        cfg.scanned_once = true;
        changed = true;
    }
    if changed {
        let _ = engine.set_config(cfg);
    }
}

pub fn icon() -> egui::IconData {
    let n = 64usize;
    let mut rgba = vec![0u8; n * n * 4];
    for y in 0..n {
        for x in 0..n {
            let dx = x as f32 - 31.5;
            let dy = y as f32 - 31.5;
            let d = (dx * dx + dy * dy).sqrt();
            let i = (y * n + x) * 4;
            if d < 30.0 {
                let t = (x + y) as f32 / (2.0 * n as f32);
                let ring = ((d - 18.0).abs() < 2.5) as u8 as f32;
                rgba[i] = (86.0 + t * 64.0 + ring * 80.0).min(255.0) as u8;
                rgba[i + 1] = (110.0 - t * 30.0 + ring * 100.0).min(255.0) as u8;
                rgba[i + 2] = (250.0 - t * 10.0) as u8;
                rgba[i + 3] = if d > 28.0 { ((30.0 - d) / 2.0 * 255.0) as u8 } else { 255 };
                if d < 7.0 {
                    rgba[i] = 255;
                    rgba[i + 1] = 255;
                    rgba[i + 2] = 255;
                }
            }
        }
    }
    egui::IconData { rgba, width: n as u32, height: n as u32 }
}

fn main() -> eframe::Result<()> {
    let args = parse_args();
    let persist = args.screenshot.is_none();
    // Opening LocalAPI while it already runs (say, in the tray) brings that one forward.
    if persist && !args.serve && gui::tray::hand_off_to_running() {
        return Ok(());
    }
    if persist && !args.serve && !cfg!(debug_assertions) {
        // Starting with Windows follows this copy of LocalAPI if it was moved or rebuilt.
        localapi::startup::refresh();
    }
    let mut cfg = Config::load();
    if let Some(p) = args.port {
        cfg.port = p;
    }
    let engine = Engine::new(cfg);
    if persist {
        *engine.save_path.lock().unwrap() = Some(Config::path());
    }
    first_run(&engine);

    if args.serve {
        let c = engine.config();
        let h = localapi::server::start(engine.clone(), &c.host, c.port).expect("could not start the API server");
        println!("LocalAPI is serving at {} (web panel at {}/)", h.url(), h.url());
        loop {
            std::thread::sleep(std::time::Duration::from_secs(3600));
        }
    }

    let shot = args.screenshot.clone();
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("LocalAPI")
        .with_inner_size([1340.0, 860.0])
        .with_min_inner_size([1040.0, 680.0])
        .with_icon(Arc::new(icon()));
    if args.tray && shot.is_none() {
        viewport = viewport.with_visible(false);
    }
    if shot.is_some() {
        viewport = viewport.with_active(false);
        #[cfg(windows)]
        {
            viewport = viewport.with_window_level(egui::WindowLevel::AlwaysOnBottom);
        }
    }
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    eframe::run_native("LocalAPI", options, Box::new(move |cc| Ok(Box::new(gui::App::new(cc, engine, shot, persist, args.tray)))))
}
