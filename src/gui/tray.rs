//! The system-tray icon (Windows): left-click opens LocalAPI, right-click offers Open,
//! Open web panel and Quit. It also lets the window close or minimize into the tray.
//!
//! The window is hidden and shown with Windows' own calls, from Windows' own messages,
//! so it works even while egui isn't drawing (a hidden window gets no frames).

#[cfg(windows)]
pub use imp::*;

#[cfg(not(windows))]
mod none {
    pub fn install(_: &eframe::CreationContext<'_>, _: &[u8], _: Box<dyn Fn() + Send + Sync>) -> bool {
        false
    }
    pub fn set_options(_: bool, _: bool) {}
    pub fn set_tip(_: &str, _: &str) {}
    pub fn show_main() {}
    pub fn is_hidden() -> bool {
        false
    }
    pub fn hide_quietly() {}
    pub fn reveal_if_asked() {}
    pub fn remove() {}
    pub fn hand_off_to_running() -> bool {
        false
    }
}
#[cfg(not(windows))]
pub use none::*;

#[cfg(windows)]
mod imp {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
    use std::sync::{Mutex, OnceLock};
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Shell::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    const CLASS: &str = "LocalAPITrayWindow";
    const CALLBACK: u32 = WM_APP + 1;
    pub const CMD_OPEN: usize = 1;
    pub const CMD_WEB: usize = 2;
    pub const CMD_QUIT: usize = 3;

    struct Shared {
        main: isize,
        tray: AtomicIsize,
        icon: isize,
        old_proc: AtomicIsize,
        close_to_tray: AtomicBool,
        minimize_to_tray: AtomicBool,
        quitting: AtomicBool,
        told_still_running: AtomicBool,
        url: Mutex<String>,
        tip: Mutex<String>,
        taskbar_created: u32,
        ctx: egui::Context,
        on_quit: Box<dyn Fn() + Send + Sync>,
    }

    static S: OnceLock<Shared> = OnceLock::new();

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn fill<const N: usize>(dst: &mut [u16; N], s: &str) {
        let v: Vec<u16> = s.encode_utf16().take(N - 1).collect();
        dst[..v.len()].copy_from_slice(&v);
        dst[v.len()] = 0;
    }

    fn h(v: isize) -> HWND {
        v as HWND
    }

    /// Put the icon in the tray and take over closing/minimizing for the main window.
    /// `rgba` is a 64×64 picture. `on_quit` runs when Quit is chosen, before the program ends.
    pub fn install(cc: &eframe::CreationContext<'_>, rgba: &[u8], on_quit: Box<dyn Fn() + Send + Sync>) -> bool {
        let Ok(handle) = cc.window_handle() else { return false };
        let RawWindowHandle::Win32(w) = handle.as_raw() else { return false };
        let main = w.hwnd.get();
        unsafe {
            let inst = GetModuleHandleW(std::ptr::null());
            let class = wide(CLASS);
            let wc = WNDCLASSW {
                style: 0,
                lpfnWndProc: Some(tray_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: inst,
                hIcon: std::ptr::null_mut(),
                hCursor: std::ptr::null_mut(),
                hbrBackground: std::ptr::null_mut(),
                lpszMenuName: std::ptr::null(),
                lpszClassName: class.as_ptr(),
            };
            RegisterClassW(&wc);
            let icon = make_icon(rgba, 64);
            let msg = wide("TaskbarCreated");
            let shared = Shared {
                main,
                tray: AtomicIsize::new(0),
                icon: icon as isize,
                old_proc: AtomicIsize::new(0),
                close_to_tray: AtomicBool::new(false),
                minimize_to_tray: AtomicBool::new(false),
                quitting: AtomicBool::new(false),
                told_still_running: AtomicBool::new(false),
                url: Mutex::new(String::new()),
                tip: Mutex::new("LocalAPI".into()),
                taskbar_created: RegisterWindowMessageW(msg.as_ptr()),
                ctx: cc.egui_ctx.clone(),
                on_quit,
            };
            if S.set(shared).is_err() {
                return false;
            }
            let title = wide("LocalAPI tray");
            let tray = CreateWindowExW(0, class.as_ptr(), title.as_ptr(), 0, 0, 0, 0, 0, std::ptr::null_mut(), std::ptr::null_mut(), inst, std::ptr::null());
            if tray.is_null() {
                return false;
            }
            let s = S.get().unwrap();
            s.tray.store(tray as isize, Ordering::SeqCst);
            if !add_icon() {
                return false;
            }
            let old = SetWindowLongPtrW(h(main), GWLP_WNDPROC, main_proc as *const () as isize);
            s.old_proc.store(old, Ordering::SeqCst);
        }
        true
    }

    /// Whether closing and minimizing go to the tray (from the settings).
    pub fn set_options(close: bool, minimize: bool) {
        if let Some(s) = S.get() {
            s.close_to_tray.store(close, Ordering::Relaxed);
            s.minimize_to_tray.store(minimize, Ordering::Relaxed);
        }
    }

    /// The icon's tooltip, and the address "Open web panel" opens.
    pub fn set_tip(tip: &str, url: &str) {
        let Some(s) = S.get() else { return };
        *s.url.lock().unwrap() = url.to_string();
        let mut t = s.tip.lock().unwrap();
        if *t != tip {
            *t = tip.to_string();
            drop(t);
            let mut nid = base();
            nid.uFlags = NIF_TIP;
            fill(&mut nid.szTip, tip);
            unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid) };
        }
    }

    fn base() -> NOTIFYICONDATAW {
        let s = S.get().unwrap();
        let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = h(s.tray.load(Ordering::SeqCst));
        nid.uID = 1;
        nid
    }

    fn add_icon() -> bool {
        let s = S.get().unwrap();
        let mut nid = base();
        nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        nid.uCallbackMessage = CALLBACK;
        nid.hIcon = s.icon as HICON;
        fill(&mut nid.szTip, &s.tip.lock().unwrap());
        unsafe { Shell_NotifyIconW(NIM_ADD, &nid) != 0 }
    }

    /// Take the icon out of the tray (when LocalAPI ends).
    pub fn remove() {
        if S.get().is_some() {
            let nid = base();
            unsafe { Shell_NotifyIconW(NIM_DELETE, &nid) };
        }
    }

    fn balloon(title: &str, text: &str) {
        let mut nid = base();
        nid.uFlags = NIF_INFO;
        fill(&mut nid.szInfoTitle, title);
        fill(&mut nid.szInfo, text);
        nid.dwInfoFlags = NIIF_INFO | NIIF_NOSOUND;
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid) };
    }

    /// Bring the window back from the tray (or the taskbar) to the front. From the tray it
    /// draws one fresh frame first, then appears (`reveal_if_asked`, called after that frame).
    pub fn show_main() {
        let Some(s) = S.get() else { return };
        if IN_TRAY.load(Ordering::SeqCst) {
            WANT_SHOW.store(true, Ordering::SeqCst);
        } else {
            unsafe {
                let w = h(s.main);
                if IsIconic(w) != 0 {
                    ShowWindow(w, SW_RESTORE);
                }
                SetForegroundWindow(w);
            }
        }
        s.ctx.request_repaint();
    }

    /// Is the window tucked away in the tray (so there's nothing to draw)?
    pub fn is_hidden() -> bool {
        IN_TRAY.load(Ordering::SeqCst) && !WANT_SHOW.load(Ordering::SeqCst)
    }

    /// Into the tray without the "still running" notice (starting with Windows).
    pub fn hide_quietly() {
        tuck(true);
    }

    static IN_TRAY: AtomicBool = AtomicBool::new(false);
    static WANT_SHOW: AtomicBool = AtomicBool::new(false);

    fn cloak(w: HWND, on: bool) {
        use windows_sys::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_CLOAK};
        let v: i32 = on as i32;
        unsafe { DwmSetWindowAttribute(w, DWMWA_CLOAK as u32, (&v as *const i32).cast(), 4) };
    }

    /// Take the window off the screen, the taskbar and Alt+Tab (`true`), or put it back.
    ///
    /// It isn't hidden outright: a hidden window gets no frames, and the window library then
    /// spins waiting for one. Cloaked instead, it stays "shown" to Windows, draws a frame now
    /// and then, and nobody sees it.
    fn tuck(away: bool) {
        let Some(s) = S.get() else { return };
        let w = h(s.main);
        unsafe {
            if away {
                if IN_TRAY.swap(true, Ordering::SeqCst) {
                    return;
                }
                cloak(w, true);
                ShowWindow(w, SW_HIDE);
                let ex = GetWindowLongPtrW(w, GWL_EXSTYLE);
                SetWindowLongPtrW(w, GWL_EXSTYLE, (ex | WS_EX_TOOLWINDOW as isize) & !(WS_EX_APPWINDOW as isize));
                ShowWindow(w, SW_SHOWNOACTIVATE);
            } else {
                if !IN_TRAY.swap(false, Ordering::SeqCst) {
                    return;
                }
                ShowWindow(w, SW_HIDE);
                let ex = GetWindowLongPtrW(w, GWL_EXSTYLE);
                SetWindowLongPtrW(w, GWL_EXSTYLE, ex & !(WS_EX_TOOLWINDOW as isize));
                cloak(w, false);
                ShowWindow(w, SW_SHOW);
                SetForegroundWindow(w);
            }
        }
        s.ctx.request_repaint();
    }

    /// After a frame is drawn: if the window was asked back from the tray, show it now.
    pub fn reveal_if_asked() {
        if WANT_SHOW.swap(false, Ordering::SeqCst) {
            tuck(false);
        }
    }

    fn hide_main(why: &str) {
        let Some(s) = S.get() else { return };
        tuck(true);
        if !s.told_still_running.swap(true, Ordering::Relaxed) {
            balloon("LocalAPI is still running", &format!("{why} Click its icon here to open it again; right-click it to quit."));
        }
    }

    fn run(cmd: usize) {
        let Some(s) = S.get() else { return };
        match cmd {
            CMD_OPEN => show_main(),
            CMD_WEB => {
                let url = s.url.lock().unwrap().clone();
                if !url.is_empty() {
                    localapi::scanner::open_url(&url);
                }
            }
            CMD_QUIT => {
                if !s.quitting.swap(true, Ordering::SeqCst) {
                    (s.on_quit)();
                    remove();
                    std::process::exit(0);
                }
            }
            _ => {}
        }
    }

    fn menu(tray: HWND) {
        unsafe {
            let m = CreatePopupMenu();
            let open = wide("Open LocalAPI");
            let web = wide("Open web panel");
            let quit = wide("Quit LocalAPI");
            AppendMenuW(m, MF_STRING, CMD_OPEN, open.as_ptr());
            AppendMenuW(m, MF_STRING, CMD_WEB, web.as_ptr());
            AppendMenuW(m, MF_SEPARATOR, 0, std::ptr::null());
            AppendMenuW(m, MF_STRING, CMD_QUIT, quit.as_ptr());
            SetMenuDefaultItem(m, CMD_OPEN as u32, 0);
            let mut p = POINT { x: 0, y: 0 };
            GetCursorPos(&mut p);
            SetForegroundWindow(tray);
            let cmd = TrackPopupMenu(m, TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY, p.x, p.y, 0, tray, std::ptr::null());
            PostMessageW(tray, WM_NULL, 0, 0);
            DestroyMenu(m);
            if cmd > 0 {
                run(cmd as usize);
            }
        }
    }

    unsafe extern "system" fn tray_proc(w: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        if let Some(s) = S.get() {
            if msg == CALLBACK {
                match (lp as u32) & 0xFFFF {
                    WM_LBUTTONUP | WM_LBUTTONDBLCLK => show_main(),
                    WM_RBUTTONUP | WM_CONTEXTMENU => menu(w),
                    _ => {}
                }
                return 0;
            }
            if msg == WM_COMMAND {
                run(wp & 0xFFFF);
                return 0;
            }
            if s.taskbar_created != 0 && msg == s.taskbar_created {
                // Explorer restarted: put the icon back.
                add_icon();
                return 0;
            }
        }
        DefWindowProcW(w, msg, wp, lp)
    }

    unsafe extern "system" fn main_proc(w: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        let Some(s) = S.get() else { return DefWindowProcW(w, msg, wp, lp) };
        if !s.quitting.load(Ordering::Relaxed) {
            if msg == WM_CLOSE && s.close_to_tray.load(Ordering::Relaxed) {
                hide_main("Closing the window keeps it serving your apps in the background.");
                return 0;
            }
            if msg == WM_SYSCOMMAND && (wp & 0xFFF0) == SC_MINIMIZE as usize && s.minimize_to_tray.load(Ordering::Relaxed) {
                hide_main("It's tucked away here in the tray.");
                return 0;
            }
        }
        let old = s.old_proc.load(Ordering::SeqCst);
        if old == 0 {
            return DefWindowProcW(w, msg, wp, lp);
        }
        let old: WNDPROC = std::mem::transmute(old);
        CallWindowProcW(old, w, msg, wp, lp)
    }

    /// If LocalAPI is already running, bring its window forward and say so.
    pub fn hand_off_to_running() -> bool {
        let class = wide(CLASS);
        unsafe {
            let other = FindWindowW(class.as_ptr(), std::ptr::null());
            if other.is_null() {
                return false;
            }
            AllowSetForegroundWindow(ASFW_ANY);
            PostMessageW(other, WM_COMMAND, CMD_OPEN, 0) != 0
        }
    }

    /// A 32-bit icon from RGBA pixels (its alpha gives the shape).
    unsafe fn make_icon(rgba: &[u8], n: i32) -> HICON {
        let mut bgra = rgba.to_vec();
        for p in bgra.chunks_exact_mut(4) {
            p.swap(0, 2);
        }
        let mask = vec![0u8; ((n as usize + 15) / 16 * 2) * n as usize];
        CreateIcon(GetModuleHandleW(std::ptr::null()), n, n, 1, 32, mask.as_ptr(), bgra.as_ptr())
    }
}
