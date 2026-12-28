//! LocalAPI Setup: installs LocalAPI for the current Windows user, the way regular programs
//! are installed, without administrator rights.
//!
//! - Installs into `%LOCALAPPDATA%\Programs\LocalAPI`, adds Start menu and desktop shortcuts,
//!   and lists LocalAPI in Settings → Apps (with an uninstaller).
//! - Updating closes a LocalAPI running from that folder first. Settings in
//!   `%APPDATA%\LocalAPI` are never touched, by installing or by removing.
//!
//! The setup file is this small program with the app appended (compressed, with its SHA-256):
//! `localapi-setup --pack <localapi.exe> <LocalAPI-Setup.exe>` makes one.
//!
//! Options: `--quiet` (no questions), `--uninstall`. For tests, `LOCALAPI_SETUP_ROOT` keeps
//! every folder, shortcut and the Apps entry under that folder instead of the real ones.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(not(windows))]
fn main() {
    eprintln!("LocalAPI Setup runs on Windows.");
    std::process::exit(1);
}

#[cfg(windows)]
fn main() {
    std::process::exit(win::run());
}

#[cfg(windows)]
mod win {
    use std::ffi::c_void;
    use std::io::{Read, Seek, SeekFrom};
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};
    use windows_sys::core::GUID;
    use windows_sys::Win32::Foundation::*;
    use windows_sys::Win32::System::Com::*;
    use windows_sys::Win32::System::Registry::*;
    use windows_sys::Win32::System::Threading::*;
    use windows_sys::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    const MAGIC: &[u8; 8] = b"LAPISETU";
    const VERSION: &str = env!("CARGO_PKG_VERSION");
    const APP_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\LocalAPI";
    const TITLE: &str = "LocalAPI Setup";

    struct Opts {
        quiet: bool,
    }

    pub fn run() -> i32 {
        let args: Vec<String> = std::env::args().skip(1).collect();
        let opts = Opts { quiet: args.iter().any(|a| a == "--quiet") };
        let arg = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
        if args.first().map(|a| a == "--pack").unwrap_or(false) {
            return match (args.get(1), args.get(2)) {
                (Some(app), Some(out)) => match pack(Path::new(app), Path::new(out)) {
                    Ok(()) => 0,
                    Err(e) => {
                        eprintln!("{e}");
                        2
                    }
                },
                _ => 2,
            };
        }
        let result = if let Some(dir) = arg("--uninstall-now") {
            uninstall_now(&PathBuf::from(dir), &opts)
        } else if args.iter().any(|a| a == "--uninstall") {
            uninstall_start(&opts)
        } else {
            install(&opts)
        };
        match result {
            Ok(()) => 0,
            Err(e) if e.is_empty() => 1,
            Err(e) => {
                if !opts.quiet {
                    say(&e, MB_ICONERROR);
                }
                eprintln!("{e}");
                3
            }
        }
    }

    // ----- where things go --------------------------------------------------------------

    fn test_root() -> Option<PathBuf> {
        std::env::var_os("LOCALAPI_SETUP_ROOT").map(PathBuf::from)
    }

    fn install_dir() -> PathBuf {
        match test_root() {
            Some(r) => r.join("Programs").join("LocalAPI"),
            None => dirs::data_local_dir().unwrap_or_else(|| PathBuf::from(".")).join("Programs").join("LocalAPI"),
        }
    }

    fn start_menu_link() -> PathBuf {
        match test_root() {
            Some(r) => r.join("StartMenu").join("LocalAPI.lnk"),
            None => dirs::data_dir()
                .unwrap_or_else(|| PathBuf::from("."))
                .join("Microsoft\\Windows\\Start Menu\\Programs\\LocalAPI.lnk"),
        }
    }

    fn desktop_link() -> Option<PathBuf> {
        match test_root() {
            Some(r) => Some(r.join("Desktop").join("LocalAPI.lnk")),
            None => dirs::desktop_dir().map(|d| d.join("LocalAPI.lnk")),
        }
    }

    // ----- the setup file ---------------------------------------------------------------

    /// This program followed by the compressed app, its SHA-256, its length and a marker.
    fn pack(app: &Path, out: &Path) -> Result<(), String> {
        let me = std::env::current_exe().map_err(|e| e.to_string())?;
        let mut stub = std::fs::read(&me).map_err(|e| e.to_string())?;
        if let Ok(Some(n)) = payload_start(&me) {
            stub.truncate(n as usize);
        }
        let exe = std::fs::read(app).map_err(|e| format!("Can't read {}: {e}", app.display()))?;
        let packed = miniz_oxide::deflate::compress_to_vec(&exe, 9);
        let sum = ring::digest::digest(&ring::digest::SHA256, &packed);
        let mut f = stub;
        f.extend(&packed);
        f.extend(sum.as_ref());
        f.extend((packed.len() as u64).to_le_bytes());
        f.extend(MAGIC);
        std::fs::write(out, f).map_err(|e| format!("Can't write {}: {e}", out.display()))
    }

    /// Where the appended app starts in a setup file, if there is one.
    fn payload_start(file: &Path) -> std::io::Result<Option<u64>> {
        let mut f = std::fs::File::open(file)?;
        let len = f.metadata()?.len();
        if len < 48 {
            return Ok(None);
        }
        f.seek(SeekFrom::End(-16))?;
        let mut tail = [0u8; 16];
        f.read_exact(&mut tail)?;
        if &tail[8..] != MAGIC {
            return Ok(None);
        }
        let n = u64::from_le_bytes(tail[..8].try_into().unwrap());
        Ok(len.checked_sub(16 + 32 + n))
    }

    /// The app carried in this setup file, checked against its SHA-256.
    fn payload() -> Result<Vec<u8>, String> {
        let me = std::env::current_exe().map_err(|e| e.to_string())?;
        let start = payload_start(&me)
            .map_err(|e| e.to_string())?
            .ok_or("This setup file doesn't carry LocalAPI. Download LocalAPI-Setup again from the Releases page.")?;
        let all = std::fs::read(&me).map_err(|e| e.to_string())?;
        let end = all.len() - 16;
        let packed = &all[start as usize..end - 32];
        let sum = ring::digest::digest(&ring::digest::SHA256, packed);
        if sum.as_ref() != &all[end - 32..end] {
            return Err("This setup file is damaged (its contents don't match their checksum). Download it again.".into());
        }
        miniz_oxide::inflate::decompress_to_vec_with_limit(packed, 512 << 20).map_err(|_| "This setup file is damaged. Download it again.".to_string())
    }

    /// Just this program, without the app (kept as the uninstaller).
    fn stub() -> Result<Vec<u8>, String> {
        let me = std::env::current_exe().map_err(|e| e.to_string())?;
        let mut b = std::fs::read(&me).map_err(|e| e.to_string())?;
        if let Ok(Some(n)) = payload_start(&me) {
            b.truncate(n as usize);
        }
        Ok(b)
    }

    // ----- install ----------------------------------------------------------------------

    fn install(o: &Opts) -> Result<(), String> {
        let app = payload()?;
        let dir = install_dir();
        let before = installed_version();
        if !o.quiet {
            let q = match &before {
                Some(v) if v == VERSION => format!("Reinstall LocalAPI {VERSION}?"),
                Some(v) => format!("Update LocalAPI from {v} to {VERSION}?"),
                None => format!("Install LocalAPI {VERSION}?"),
            };
            let text = format!(
                "{q}\n\nIt installs for your Windows account only (no administrator rights needed), with shortcuts in the Start menu and on the desktop. Your settings, keys and endpoints are kept.\n\nFolder: {}",
                dir.display()
            );
            if ask(&text) != IDYES {
                return Err(String::new());
            }
        }
        std::fs::create_dir_all(&dir).map_err(|e| format!("Couldn't make {}: {e}", dir.display()))?;
        let exe = dir.join("localapi.exe");
        if running_from(&dir) {
            if !o.quiet && ask("LocalAPI is running. Close it so it can be updated? It starts again when setup finishes.") != IDYES {
                return Err(String::new());
            }
            close_running(&dir);
        }
        write_retrying(&exe, &app).map_err(|e| {
            format!("Couldn't write {}: {e}\n\nIf LocalAPI is still open, quit it (right-click its tray icon → Quit LocalAPI) and run setup again.", exe.display())
        })?;
        let un = dir.join("uninstall.exe");
        write_retrying(&un, &stub()?).map_err(|e| format!("Couldn't write {}: {e}", un.display()))?;

        let _ = shortcut(&start_menu_link(), &exe, &dir);
        if let Some(d) = desktop_link() {
            let _ = shortcut(&d, &exe, &dir);
        }
        register(&dir, &exe, &un, app.len() as u64 + 400_000)?;
        // Starting with Windows (if it was on) follows the installed copy.
        if let Some(cmd) = localapi::startup::current() {
            let tray = cmd.contains("--tray");
            let _ = localapi::startup::set_command(Some(&localapi::startup::command(&exe, tray)));
        }
        unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED as i32, SHCNF_IDLIST, std::ptr::null(), std::ptr::null()) };

        if !o.quiet && ask(&format!("LocalAPI {VERSION} is installed.\n\nFind it in the Start menu, or on your desktop. Open it now?")) == IDYES {
            launch(&exe, &dir);
        }
        Ok(())
    }

    fn write_retrying(path: &Path, data: &[u8]) -> std::io::Result<()> {
        let tmp = path.with_extension("new");
        std::fs::write(&tmp, data)?;
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            match std::fs::rename(&tmp, path) {
                Ok(()) => return Ok(()),
                Err(e) if Instant::now() < deadline => {
                    let _ = e;
                    std::thread::sleep(Duration::from_millis(250));
                }
                Err(e) => {
                    let _ = std::fs::remove_file(&tmp);
                    return Err(e);
                }
            }
        }
    }

    fn launch(exe: &Path, dir: &Path) {
        let _ = std::process::Command::new(exe).current_dir(dir).spawn();
    }

    // ----- uninstall --------------------------------------------------------------------

    /// From the installed uninstall.exe: ask, then run a copy from the temp folder (a program
    /// can't delete itself while it runs) that does the removing.
    fn uninstall_start(o: &Opts) -> Result<(), String> {
        let me = std::env::current_exe().map_err(|e| e.to_string())?;
        let dir = me.parent().map(Path::to_path_buf).unwrap_or_else(install_dir);
        if !dir.join("localapi.exe").exists() && !o.quiet {
            say("LocalAPI isn't installed in this folder.", MB_ICONINFORMATION);
            return Err(String::new());
        }
        if !o.quiet
            && ask("Remove LocalAPI from this computer?\n\nYour settings, keys and endpoints (in your AppData\\Roaming\\LocalAPI folder) are kept, so reinstalling picks up where you left off.") != IDYES
        {
            return Err(String::new());
        }
        let tmp = std::env::temp_dir().join(format!("localapi-uninstall-{}", std::process::id()));
        std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
        let copy = tmp.join("localapi-uninstall.exe");
        std::fs::copy(&me, &copy).map_err(|e| e.to_string())?;
        let mut c = std::process::Command::new(&copy);
        c.arg("--uninstall-now").arg(&dir);
        if o.quiet {
            c.arg("--quiet");
        }
        c.spawn().map_err(|e| e.to_string())?;
        Ok(())
    }

    fn uninstall_now(dir: &Path, o: &Opts) -> Result<(), String> {
        // Only a folder that holds LocalAPI is removed, and only LocalAPI's own files in it.
        if !dir.join("localapi.exe").exists() && !dir.join("uninstall.exe").exists() {
            return Err(format!("LocalAPI isn't installed in {}.", dir.display()));
        }
        close_running(dir);
        if let Some(cmd) = localapi::startup::current() {
            if contains_ci(&cmd, &dir.display().to_string()) {
                let _ = localapi::startup::set_command(None);
            }
        }
        let _ = std::fs::remove_file(start_menu_link());
        if let Some(d) = desktop_link() {
            let _ = std::fs::remove_file(d);
        }
        let deadline = Instant::now() + Duration::from_secs(10);
        for name in ["localapi.exe", "uninstall.exe", "localapi.new", "uninstall.new"] {
            let p = dir.join(name);
            while p.exists() && std::fs::remove_file(&p).is_err() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(250));
            }
        }
        let _ = std::fs::remove_dir(dir);
        unregister();
        if !o.quiet {
            say("LocalAPI was removed. Your settings are still in AppData\\Roaming\\LocalAPI if you reinstall it.", MB_ICONINFORMATION);
        }
        Ok(())
    }

    fn contains_ci(hay: &str, needle: &str) -> bool {
        hay.to_lowercase().contains(&needle.to_lowercase())
    }

    // ----- a LocalAPI that's running ----------------------------------------------------

    /// The tray windows of LocalAPIs running from `dir` (others are left alone).
    fn running_in(dir: &Path) -> Vec<HWND> {
        let class = wide("LocalAPITrayWindow");
        let want = dir.join("localapi.exe").display().to_string().to_lowercase();
        let mut found = vec![];
        let mut after: HWND = std::ptr::null_mut();
        loop {
            let w = unsafe { FindWindowExW(std::ptr::null_mut(), after, class.as_ptr(), std::ptr::null()) };
            if w.is_null() {
                break;
            }
            after = w;
            if process_path(w).map(|p| p.to_lowercase() == want).unwrap_or(false) {
                found.push(w);
            }
        }
        found
    }

    fn running_from(dir: &Path) -> bool {
        !running_in(dir).is_empty()
    }

    fn process_path(w: HWND) -> Option<String> {
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(w, &mut pid) };
        if pid == 0 {
            return None;
        }
        let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if h.is_null() {
            return None;
        }
        let mut buf = vec![0u16; 1024];
        let mut n = buf.len() as u32;
        let ok = unsafe { QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut n) };
        unsafe { CloseHandle(h) };
        (ok != 0).then(|| String::from_utf16_lossy(&buf[..n as usize]))
    }

    /// Ask LocalAPIs running from `dir` to quit (their tray's Quit), and wait for them.
    fn close_running(dir: &Path) {
        for w in running_in(dir) {
            unsafe { PostMessageW(w, WM_COMMAND, 3, 0) };
        }
        let deadline = Instant::now() + Duration::from_secs(10);
        while running_from(dir) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(200));
        }
        std::thread::sleep(Duration::from_millis(300));
    }

    // ----- Settings → Apps --------------------------------------------------------------

    fn registry_file() -> Option<PathBuf> {
        test_root().map(|r| r.join("apps-entry.txt"))
    }

    fn installed_version() -> Option<String> {
        if let Some(f) = registry_file() {
            let s = std::fs::read_to_string(f).ok()?;
            return s.lines().find_map(|l| l.strip_prefix("DisplayVersion=").map(str::to_string));
        }
        reg_get(APP_KEY, "DisplayVersion")
    }

    fn register(dir: &Path, exe: &Path, un: &Path, size: u64) -> Result<(), String> {
        let d = dir.display().to_string();
        let uninstall = format!("\"{}\" --uninstall", un.display());
        let strings = [
            ("DisplayName", "LocalAPI".to_string()),
            ("DisplayVersion", VERSION.to_string()),
            ("Publisher", "LocalAPI".to_string()),
            ("DisplayIcon", format!("{},0", exe.display())),
            ("InstallLocation", d),
            ("UninstallString", uninstall.clone()),
            ("QuietUninstallString", format!("{uninstall} --quiet")),
            ("URLInfoAbout", "https://github.com/BigY0shi/LocalAPI".to_string()),
            ("HelpLink", "https://github.com/BigY0shi/LocalAPI#readme".to_string()),
        ];
        let numbers = [("NoModify", 1u32), ("NoRepair", 1), ("EstimatedSize", (size / 1024) as u32)];
        if let Some(f) = registry_file() {
            let mut s = String::new();
            for (k, v) in &strings {
                s.push_str(&format!("{k}={v}\n"));
            }
            for (k, v) in &numbers {
                s.push_str(&format!("{k}={v}\n"));
            }
            return std::fs::write(f, s).map_err(|e| e.to_string());
        }
        let key = wide(APP_KEY);
        let mut h: HKEY = std::ptr::null_mut();
        if unsafe { RegCreateKeyW(HKEY_CURRENT_USER, key.as_ptr(), &mut h) } != ERROR_SUCCESS {
            return Err("Windows didn't let setup add LocalAPI to Settings → Apps.".into());
        }
        for (k, v) in &strings {
            let (k, v) = (wide(k), wide(v));
            unsafe { RegSetValueExW(h, k.as_ptr(), 0, REG_SZ, v.as_ptr().cast(), (v.len() * 2) as u32) };
        }
        for (k, v) in &numbers {
            let k = wide(k);
            unsafe { RegSetValueExW(h, k.as_ptr(), 0, REG_DWORD, (v as *const u32).cast(), 4) };
        }
        unsafe { RegCloseKey(h) };
        Ok(())
    }

    fn unregister() {
        if let Some(f) = registry_file() {
            let _ = std::fs::remove_file(f);
            return;
        }
        let key = wide(APP_KEY);
        unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, key.as_ptr()) };
    }

    fn reg_get(key: &str, name: &str) -> Option<String> {
        let (key, name) = (wide(key), wide(name));
        let mut buf = vec![0u16; 512];
        let mut size = (buf.len() * 2) as u32;
        let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), buf.as_mut_ptr().cast(), &mut size) };
        if r != ERROR_SUCCESS {
            return None;
        }
        let n = (size as usize / 2).saturating_sub(1).min(buf.len());
        Some(String::from_utf16_lossy(&buf[..n]))
    }

    // ----- shortcuts (the shell's own ShellLink object) ---------------------------------

    const CLSID_SHELL_LINK: GUID = GUID::from_u128(0x00021401_0000_0000_c000_000000000046);
    const IID_ISHELL_LINK_W: GUID = GUID::from_u128(0x000214f9_0000_0000_c000_000000000046);
    const IID_IPERSIST_FILE: GUID = GUID::from_u128(0x0000010b_0000_0000_c000_000000000046);

    type Unk = *mut c_void;

    unsafe fn method(obj: Unk, index: usize) -> usize {
        let vtbl = *(obj as *const *const usize);
        *vtbl.add(index)
    }

    unsafe fn release(obj: Unk) {
        let f: extern "system" fn(Unk) -> u32 = std::mem::transmute(method(obj, 2));
        f(obj);
    }

    fn shortcut(link: &Path, target: &Path, dir: &Path) -> Result<(), String> {
        if let Some(p) = link.parent() {
            let _ = std::fs::create_dir_all(p);
        }
        unsafe {
            CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
            let mut sl: Unk = std::ptr::null_mut();
            let hr = CoCreateInstance(&CLSID_SHELL_LINK, std::ptr::null_mut(), CLSCTX_INPROC_SERVER, &IID_ISHELL_LINK_W, &mut sl);
            if hr < 0 || sl.is_null() {
                return Err(format!("Couldn't make a shortcut (0x{hr:08x})"));
            }
            type SetStr = extern "system" fn(Unk, *const u16) -> i32;
            type SetIcon = extern "system" fn(Unk, *const u16, i32) -> i32;
            let t = wide(&target.display().to_string());
            let d = wide(&dir.display().to_string());
            let desc = wide("Your AI subscriptions, served as an API");
            std::mem::transmute::<usize, SetStr>(method(sl, 20))(sl, t.as_ptr());
            std::mem::transmute::<usize, SetStr>(method(sl, 9))(sl, d.as_ptr());
            std::mem::transmute::<usize, SetStr>(method(sl, 7))(sl, desc.as_ptr());
            std::mem::transmute::<usize, SetIcon>(method(sl, 17))(sl, t.as_ptr(), 0);
            let mut pf: Unk = std::ptr::null_mut();
            type Qi = extern "system" fn(Unk, *const GUID, *mut Unk) -> i32;
            let hr = std::mem::transmute::<usize, Qi>(method(sl, 0))(sl, &IID_IPERSIST_FILE, &mut pf);
            let mut result = Err(format!("Couldn't save the shortcut (0x{hr:08x})"));
            if hr >= 0 && !pf.is_null() {
                type Save = extern "system" fn(Unk, *const u16, i32) -> i32;
                let l = wide(&link.display().to_string());
                let hr = std::mem::transmute::<usize, Save>(method(pf, 6))(pf, l.as_ptr(), 1);
                result = if hr >= 0 { Ok(()) } else { Err(format!("Couldn't save the shortcut (0x{hr:08x})")) };
                release(pf);
            }
            release(sl);
            result
        }
    }

    // ----- messages ---------------------------------------------------------------------

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn ask(text: &str) -> i32 {
        let (t, c) = (wide(text), wide(TITLE));
        unsafe { MessageBoxW(std::ptr::null_mut(), t.as_ptr(), c.as_ptr(), MB_YESNO | MB_ICONQUESTION | MB_SETFOREGROUND) }
    }

    fn say(text: &str, icon: u32) {
        let (t, c) = (wide(text), wide(TITLE));
        unsafe { MessageBoxW(std::ptr::null_mut(), t.as_ptr(), c.as_ptr(), MB_OK | icon | MB_SETFOREGROUND) };
    }
}
