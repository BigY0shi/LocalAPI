//! Starting with Windows, checked against a stand-in file (LOCALAPI_STARTUP_FILE) so the
//! tests never change this PC's real startup list.

use localapi::startup;
use std::path::Path;

#[test]
fn the_startup_command_quotes_the_program_and_can_open_in_the_tray() {
    let exe = Path::new(r"C:\Program Files\LocalAPI\localapi.exe");
    assert_eq!(startup::command(exe, false), r#""C:\Program Files\LocalAPI\localapi.exe" --startup"#);
    assert_eq!(startup::command(exe, true), r#""C:\Program Files\LocalAPI\localapi.exe" --startup --tray"#);
}

#[test]
fn starting_with_windows_turns_on_and_off() {
    let dir = std::env::temp_dir().join(format!("la-startup-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("run.txt");
    std::env::set_var("LOCALAPI_STARTUP_FILE", &file);

    assert!(!startup::enabled(), "off to begin with");
    startup::set(true, true).unwrap();
    assert!(startup::enabled());
    assert!(startup::opens_in_tray());
    let cmd = startup::current().unwrap();
    let me = std::env::current_exe().unwrap();
    assert!(cmd.starts_with(&format!("\"{}\"", me.display())), "points at this program: {cmd}");

    // Switching the tray part off keeps it starting, now with its window.
    startup::set(true, false).unwrap();
    assert!(startup::enabled());
    assert!(!startup::opens_in_tray());

    // An entry left by a copy elsewhere is pointed at this one, keeping its tray choice.
    std::fs::write(&file, r#""D:\old\localapi.exe" --startup --tray"#).unwrap();
    assert!(startup::refresh());
    assert_eq!(startup::current().unwrap(), startup::this_command(true).unwrap());
    assert!(!startup::refresh(), "nothing left to change");

    startup::set(false, false).unwrap();
    assert!(!startup::enabled());
    startup::set(false, false).unwrap();
    assert!(!startup::refresh(), "nothing to follow when it's off");
}

#[test]
fn tray_settings_default_off_and_load_from_older_files() {
    let c: localapi::config::Config = serde_json::from_str(r#"{"port": 4141}"#).unwrap();
    assert!(!c.close_to_tray && !c.minimize_to_tray);
    let c: localapi::config::Config = serde_json::from_str(r#"{"close_to_tray": true, "minimize_to_tray": true}"#).unwrap();
    assert!(c.close_to_tray && c.minimize_to_tray);
}
