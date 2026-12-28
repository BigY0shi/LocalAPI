//! Start LocalAPI when you sign in to Windows.
//!
//! The entry lives under the current user's Run key
//! (`HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, value `LocalAPI`), so it needs no
//! administrator rights and only affects this user. Setting `LOCALAPI_STARTUP_FILE` keeps the
//! entry in that file instead, which is how the tests check it without touching the PC.

use std::path::Path;

/// The value name under the Run key.
pub const VALUE_NAME: &str = "LocalAPI";

/// The command Windows runs at sign-in: this program, marked as a startup launch, and
/// optionally straight into the tray.
pub fn command(exe: &Path, tray: bool) -> String {
    let mut c = format!("\"{}\" --startup", exe.display());
    if tray {
        c.push_str(" --tray");
    }
    c
}

/// The command for the program that's running now.
pub fn this_command(tray: bool) -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|e| format!("Couldn't find LocalAPI's own program: {e}"))?;
    Ok(command(&exe, tray))
}

/// What Windows runs at sign-in for LocalAPI, if anything.
pub fn current() -> Option<String> {
    if let Ok(f) = std::env::var("LOCALAPI_STARTUP_FILE") {
        return std::fs::read_to_string(f).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    }
    reg::get()
}

/// Is LocalAPI set to start with Windows?
pub fn enabled() -> bool {
    current().is_some()
}

/// Does the entry open straight into the tray?
pub fn opens_in_tray() -> bool {
    current().map(|c| c.contains("--tray")).unwrap_or(false)
}

/// Turn starting with Windows on (for this program, optionally into the tray) or off.
pub fn set(on: bool, tray: bool) -> Result<(), String> {
    let cmd = if on { Some(this_command(tray)?) } else { None };
    write(cmd.as_deref())
}

/// At launch: if starting with Windows is on but points at another copy of LocalAPI (it was
/// moved or rebuilt elsewhere), point it at this one. Returns true when it changed anything.
pub fn refresh() -> bool {
    let Some(old) = current() else { return false };
    let Ok(new) = this_command(old.contains("--tray")) else { return false };
    if old != new {
        return write(Some(&new)).is_ok();
    }
    false
}

/// Set the exact command Windows runs at sign-in (None removes it). Used by the installer.
pub fn set_command(cmd: Option<&str>) -> Result<(), String> {
    write(cmd)
}

fn write(cmd: Option<&str>) -> Result<(), String> {
    if let Ok(f) = std::env::var("LOCALAPI_STARTUP_FILE") {
        return match cmd {
            Some(c) => std::fs::write(&f, c).map_err(|e| e.to_string()),
            None => match std::fs::remove_file(&f) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
                _ => Ok(()),
            },
        };
    }
    reg::put(cmd)
}

#[cfg(windows)]
mod reg {
    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows_sys::Win32::System::Registry::*;

    const RUN: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn get() -> Option<String> {
        let key = wide(RUN);
        let name = wide(super::VALUE_NAME);
        let mut buf = vec![0u16; 2048];
        let mut size = (buf.len() * 2) as u32;
        let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), buf.as_mut_ptr().cast(), &mut size) };
        if r != ERROR_SUCCESS {
            return None;
        }
        let n = (size as usize / 2).saturating_sub(1).min(buf.len());
        let s = String::from_utf16_lossy(&buf[..n]).trim_end_matches('\0').trim().to_string();
        (!s.is_empty()).then_some(s)
    }

    pub fn put(cmd: Option<&str>) -> Result<(), String> {
        let key = wide(RUN);
        let name = wide(super::VALUE_NAME);
        let mut h: HKEY = std::ptr::null_mut();
        // Opens the user's Run key (making it if a fresh account has none yet).
        let r = unsafe { RegCreateKeyW(HKEY_CURRENT_USER, key.as_ptr(), &mut h) };
        if r != ERROR_SUCCESS {
            return Err(format!("Windows didn't let LocalAPI change its startup list (error {r})"));
        }
        let r = unsafe {
            match cmd {
                Some(c) => {
                    let v = wide(c);
                    RegSetValueExW(h, name.as_ptr(), 0, REG_SZ, v.as_ptr().cast(), (v.len() * 2) as u32)
                }
                None => match RegDeleteValueW(h, name.as_ptr()) {
                    ERROR_FILE_NOT_FOUND => ERROR_SUCCESS,
                    e => e,
                },
            }
        };
        unsafe { RegCloseKey(h) };
        if r == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(format!("Windows didn't let LocalAPI change its startup list (error {r})"))
        }
    }
}

#[cfg(not(windows))]
mod reg {
    pub fn get() -> Option<String> {
        None
    }
    pub fn put(_: Option<&str>) -> Result<(), String> {
        Err("Starting with the computer is only set up on Windows for now".into())
    }
}
