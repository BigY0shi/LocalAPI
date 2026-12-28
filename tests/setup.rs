//! The installer, run in a sandbox: LOCALAPI_SETUP_ROOT keeps the install folder, shortcuts
//! and the Settings → Apps entry in a temp folder, and LOCALAPI_STARTUP_FILE stands in for
//! the startup list, so the real PC is never changed.
#![cfg(windows)]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

fn setup_exe() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_localapi-setup"))
}

fn sandbox(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("la-setup-test-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn run(exe: &Path, args: &[&str], root: &Path) -> i32 {
    Command::new(exe)
        .args(args)
        .env("LOCALAPI_SETUP_ROOT", root.join("root"))
        .env("LOCALAPI_STARTUP_FILE", root.join("run.txt"))
        .status()
        .unwrap()
        .code()
        .unwrap_or(-1)
}

#[test]
fn installs_updates_and_uninstalls_in_a_sandbox() {
    let d = sandbox("full");
    // Any program will do as the packed app; the fake agent is small.
    let app = PathBuf::from(env!("CARGO_BIN_EXE_localapi-fake-agent"));
    let setup = d.join("LocalAPI-Setup.exe");
    assert_eq!(run(&setup_exe(), &["--pack", app.to_str().unwrap(), setup.to_str().unwrap()], &d), 0);
    assert!(std::fs::metadata(&setup).unwrap().len() > std::fs::metadata(setup_exe()).unwrap().len());

    std::fs::write(d.join("run.txt"), r#""D:\elsewhere\localapi.exe" --startup --tray"#).unwrap();
    assert_eq!(run(&setup, &["--quiet"], &d), 0);
    let dir = d.join("root").join("Programs").join("LocalAPI");
    let exe = dir.join("localapi.exe");
    assert_eq!(std::fs::read(&exe).unwrap(), std::fs::read(&app).unwrap(), "the packed app comes out unchanged");
    assert!(dir.join("uninstall.exe").exists());
    assert!(d.join("root/StartMenu/LocalAPI.lnk").exists());
    assert!(d.join("root/Desktop/LocalAPI.lnk").exists());
    let entry = std::fs::read_to_string(d.join("root/apps-entry.txt")).unwrap();
    assert!(entry.contains(&format!("DisplayVersion={}", env!("CARGO_PKG_VERSION"))));
    assert!(entry.contains("UninstallString=") && entry.contains("--uninstall"));
    let startup = std::fs::read_to_string(d.join("run.txt")).unwrap();
    assert!(startup.contains(&exe.display().to_string()) && startup.ends_with("--tray"), "starting with Windows follows the install: {startup}");

    // Installing again over it works (an update).
    assert_eq!(run(&setup, &["--quiet"], &d), 0);

    // A damaged setup file is refused before anything is written.
    let mut bad = std::fs::read(&setup).unwrap();
    let n = bad.len();
    bad[n - 100] ^= 0xFF;
    let bad_path = d.join("Damaged-Setup.exe");
    std::fs::write(&bad_path, bad).unwrap();
    assert_ne!(run(&bad_path, &["--quiet"], &d), 0);

    // The uninstaller hands off to a copy in the temp folder, which removes everything.
    assert_eq!(run(&dir.join("uninstall.exe"), &["--uninstall", "--quiet"], &d), 0);
    let deadline = Instant::now() + Duration::from_secs(20);
    while (dir.exists() || d.join("root/apps-entry.txt").exists()) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(200));
    }
    assert!(!dir.exists(), "install folder removed");
    assert!(!d.join("root/StartMenu/LocalAPI.lnk").exists());
    assert!(!d.join("root/Desktop/LocalAPI.lnk").exists());
    assert!(!d.join("root/apps-entry.txt").exists());
    assert!(!d.join("run.txt").exists(), "the startup entry pointing at the install is removed");
}

#[test]
fn the_setup_program_alone_carries_nothing_to_install() {
    let d = sandbox("empty");
    assert_ne!(run(&setup_exe(), &["--quiet"], &d), 0);
    assert!(!d.join("root/Programs/LocalAPI").exists());
}
