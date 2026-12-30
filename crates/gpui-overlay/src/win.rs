//! Win32 window positioning, click-through, topmost and global hotkey registration.
#[cfg(target_os = "windows")]
mod platform {

    use std::ffi::{c_void, OsStr};
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
        fn WaitForSingleObject(handle: *mut c_void, millis: u32) -> u32;
    }

    /// Keep a wait-only handle to the original process, even if its PID is reused.
    pub struct ServerProcess(OwnedHandle);

    impl ServerProcess {
        pub fn from_args(args: &[String]) -> std::io::Result<Option<Self>> {
            Self::for_option(args, "--server-pid")
        }
        fn for_option(args: &[String], flag: &str) -> std::io::Result<Option<Self>> {
            let Some(index) = args.iter().position(|arg| arg == flag) else {
                return Ok(None);
            };
            let pid = args
                .get(index + 1)
                .filter(|raw| raw.bytes().all(|b| b.is_ascii_digit()))
                .and_then(|raw| raw.parse::<u32>().ok())
                .filter(|pid| *pid != 0 && *pid != std::process::id())
                .filter(|_| !args[index + 1..].iter().any(|arg| arg == flag))
                .ok_or(std::io::ErrorKind::InvalidInput)?;
            const SYNCHRONIZE: u32 = 0x0010_0000;
            // SAFETY: OpenProcess returns either NULL or a new, owned handle.
            let handle = unsafe { OpenProcess(SYNCHRONIZE, 0, pid) };
            if handle.is_null() {
                return Err(std::io::Error::last_os_error());
            }
            // SAFETY: the non-null handle is transferred exactly once to OwnedHandle.
            let server = Self(unsafe { OwnedHandle::from_raw_handle(handle) });
            if !server.running() {
                return Err(std::io::ErrorKind::NotFound.into());
            }
            Ok(Some(server))
        }

        pub fn running(&self) -> bool {
            const WAIT_TIMEOUT: u32 = 258;
            // SAFETY: self owns the handle for the entire nonblocking check.
            unsafe { WaitForSingleObject(self.0.as_raw_handle(), 0) == WAIT_TIMEOUT }
        }
    }

    #[link(name = "user32")]
    extern "system" {
        fn FindWindowExW(
            parent: *mut c_void,
            after: *mut c_void,
            class: *const u16,
            title: *const u16,
        ) -> *mut c_void;
        fn GetWindowThreadProcessId(hwnd: *mut c_void, pid: *mut u32) -> u32;
        fn ShowWindow(hwnd: *mut c_void, cmd: i32) -> i32;
        fn SetWindowPos(
            hwnd: *mut c_void,
            after: *mut c_void,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            flags: u32,
        ) -> i32;
        fn GetSystemMetrics(n: i32) -> i32;
        fn GetClientRect(hwnd: *mut c_void, rect: *mut Rect) -> i32;
        fn GetDpiForWindow(hwnd: *mut c_void) -> u32;
        fn GetWindowRect(hwnd: *mut c_void, rect: *mut Rect) -> i32;
        fn RegisterHotKey(hwnd: *mut c_void, id: i32, mods: u32, vk: u32) -> i32;
        fn UnregisterHotKey(hwnd: *mut c_void, id: i32) -> i32;
        fn GetMessageW(msg: *mut Msg, hwnd: *mut c_void, min: u32, max: u32) -> i32;
        fn GetWindowLongPtrW(hwnd: *mut c_void, index: i32) -> isize;
        fn SetWindowLongPtrW(hwnd: *mut c_void, index: i32, value: isize) -> isize;
        fn IsWindowVisible(hwnd: *mut c_void) -> i32;
    }
    #[repr(C)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }
    #[repr(C)]
    struct Msg {
        hwnd: *mut c_void,
        message: u32,
        wparam: usize,
        lparam: isize,
        time: u32,
        pt_x: i32,
        pt_y: i32,
        private: u32,
    }
    use std::io::Write;
    use std::sync::atomic::{AtomicBool, Ordering};
    static HOTKEY_HIT: AtomicBool = AtomicBool::new(false);
    // Development previews and the standalone executable can run side by side.
    // Do not move, hide or set click-through on another process with the same title.
    fn hwnd() -> Option<*mut c_void> {
        use std::{ptr, sync::atomic::AtomicPtr};
        static WINDOW: AtomicPtr<c_void> = AtomicPtr::new(ptr::null_mut());
        static TITLE: std::sync::OnceLock<Vec<u16>> = std::sync::OnceLock::new();
        let owned = |h| {
            let mut pid = 0;
            unsafe { GetWindowThreadProcessId(h, &mut pid) };
            pid == std::process::id()
        };
        let cached = WINDOW.load(Ordering::Relaxed);
        if !cached.is_null() && owned(cached) {
            return Some(cached);
        }
        let title = TITLE.get_or_init(|| {
            OsStr::new(crate::WINDOW_TITLE)
                .encode_wide()
                .chain(std::iter::once(0))
                .collect()
        });
        let mut h = ptr::null_mut();
        loop {
            h = unsafe { FindWindowExW(ptr::null_mut(), h, ptr::null(), title.as_ptr()) };
            if h.is_null() {
                return None;
            }
            if owned(h) {
                WINDOW.store(h, Ordering::Relaxed);
                return Some(h);
            }
        }
    }
    pub fn show() {
        if let Some(h) = hwnd() {
            unsafe {
                ShowWindow(h, 4);
                SetWindowPos(h, usize::MAX as *mut c_void, 0, 0, 0, 0, 0x0053);
            }
        }
    }
    /// Use the current DPI, not the previous window width: repeated zoom and
    /// layout changes cannot compound rounding errors. Never steal input focus.
    pub fn place(layout: crate::Layout, logical_width: f32, logical_height: f32) {
        let Some(h) = hwnd() else { return };
        unsafe {
            let mut outer: Rect = std::mem::zeroed();
            let mut client: Rect = std::mem::zeroed();
            if GetWindowRect(h, &mut outer) == 0 || GetClientRect(h, &mut client) == 0 {
                return;
            }
            let scale = GetDpiForWindow(h).max(96) as f32 / 96. * layout.zoom;
            let outer_width = outer.right - outer.left;
            let outer_height = outer.bottom - outer.top;
            let pad = (crate::fx::BLEED * scale).round() as i32;
            let mut geometry = board_style::placement::Geometry::scaled_box(
                GetSystemMetrics(0),
                GetSystemMetrics(1),
                scale,
                logical_width,
                logical_height,
            );
            geometry.card_w += (outer_width - client.right).max(0);
            geometry.card_h += (outer_height - client.bottom).max(0);
            let w = geometry.card_w + 2 * pad;
            let height = geometry.card_h + 2 * pad;
            let (left, top) = geometry.origin(layout.position);
            let (x, y) = (left - pad, top - pad);
            if (outer.left, outer.top, outer_width, outer_height) != (x, y, w, height) {
                SetWindowPos(h, usize::MAX as *mut c_void, x, y, w, height, 0x0010);
            }
        }
    }
    pub fn hide() {
        if let Some(h) = hwnd() {
            unsafe {
                ShowWindow(h, 0);
            }
        }
    }
    /// Windows may give even a PopUp overlapped window a native caption frame. Strip every
    /// non-client border style so only rounded in-app skin and its transparent bleed remain.
    pub fn remove_native_frame() -> bool {
        let Some(h) = hwnd() else { return false };
        const GWL_STYLE: i32 = -16;
        const NON_CLIENT_FRAME: isize =
            0x00C0_0000 | 0x0004_0000 | 0x0008_0000 | 0x0002_0000 | 0x0001_0000;
        unsafe {
            let style = GetWindowLongPtrW(h, GWL_STYLE);
            let bare = style & !NON_CLIENT_FRAME;
            if bare != style {
                SetWindowLongPtrW(h, GWL_STYLE, bare);
            }
            SetWindowPos(h, std::ptr::null_mut(), 0, 0, 0, 0, 0x0037);
        }
        true
    }
    pub fn set_click_through(on: bool) -> bool {
        if let Some(h) = hwnd() {
            unsafe {
                let mut ex = GetWindowLongPtrW(h, -20);
                if on {
                    ex |= 0x20 | 0x80000;
                } else {
                    ex &= !0x20;
                }
                SetWindowLongPtrW(h, -20, ex);
                SetWindowPos(h, std::ptr::null_mut(), 0, 0, 0, 0, 0x0037);
            }
            true
        } else {
            false
        }
    }
    pub fn is_visible() -> bool {
        hwnd()
            .map(|h| unsafe { IsWindowVisible(h) != 0 })
            .unwrap_or(false)
    }
    pub fn take_hotkey() -> bool {
        HOTKEY_HIT.swap(false, Ordering::SeqCst)
    }
    fn parse_key(tok: &str) -> Option<(u32, String)> {
        let low = tok.trim().to_ascii_lowercase();
        if low.len() == 1 {
            let c = low.as_bytes()[0];
            if c.is_ascii_lowercase() {
                return Some((c.to_ascii_uppercase() as u32, low.to_ascii_uppercase()));
            }
            if c.is_ascii_digit() {
                return Some((c as u32, low));
            }
        }
        if let Some(n) = low.strip_prefix('f').and_then(|x| x.parse::<u32>().ok()) {
            if (1..=24).contains(&n) {
                return Some((0x70 + n - 1, format!("F{}", n)));
            }
        }
        None
    }
    fn parse_hotkey(raw: &str) -> Option<(u32, u32, String)> {
        let tokens: Vec<&str> = raw
            .split('+')
            .map(str::trim)
            .filter(|x| !x.is_empty())
            .collect();
        let (key_tok, mod_toks) = tokens.split_last()?;
        let mut mods = 0x4000u32;
        let mut labels: Vec<String> = Vec::new();
        for tok in mod_toks {
            match tok.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => {
                    mods |= 0x0002;
                    labels.push("Ctrl".into());
                }
                "alt" => {
                    mods |= 0x0001;
                    labels.push("Alt".into());
                }
                "shift" => {
                    mods |= 0x0004;
                    labels.push("Shift".into());
                }
                "win" | "meta" | "super" => {
                    mods |= 0x0008;
                    labels.push("Win".into());
                }
                _ => return None,
            }
        }
        if mods == 0x4000 {
            return None;
        }
        let (vk, key_label) = parse_key(key_tok)?;
        labels.push(key_label);
        Some((mods, vk, labels.join("+")))
    }
    pub fn spawn_hotkey_listener(args: &[String]) {
        let old = ServerProcess::for_option(args, "--handoff-pid")
            .ok()
            .flatten();
        std::thread::spawn(move || {
            // The old process can hold the preferred shortcut until its window closes.
            // Wait here only. Rendering and HTTP updates start immediately.
            if let Some(old) = old {
                // SAFETY: the process handle is wait-only and owned by this thread.
                unsafe {
                    WaitForSingleObject(old.0.as_raw_handle(), 15000);
                }
            }
            let none: *mut c_void = std::ptr::null_mut();
            let mut candidates: Vec<(u32, u32, String, bool)> = Vec::new();
            let configured = crate::overlay_hotkey();
            if let Some(raw) = configured.as_deref() {
                if let Some((mods, vk, label)) = parse_hotkey(raw) {
                    candidates.push((mods, vk, label, true));
                }
            }
            for (mods, vk, label) in [
                (0x4000 | 0x0002 | 0x0001 | 0x0004, 0x4F, "Ctrl+Alt+Shift+O"),
                (0x4000 | 0x0002 | 0x0001, 0x78, "Ctrl+Alt+F9"),
                (0x4000 | 0x0002 | 0x0001 | 0x0004, 0x78, "Ctrl+Alt+Shift+F9"),
            ] {
                if !candidates.iter().any(|c| c.0 == mods && c.1 == vk) {
                    candidates.push((mods, vk, label.to_string(), false));
                }
            }
            let mut chosen: Option<(String, bool)> = None;
            for (mods, vk, label, is_cfg) in &candidates {
                if unsafe { RegisterHotKey(none, 1, *mods, *vk) } != 0 {
                    chosen = Some((label.clone(), *is_cfg));
                    break;
                }
            }
            let line = match &chosen {
                Some((label, true)) => format!("hotkey registered: {} (overlay.ini)", label),
                Some((label, false)) => format!("hotkey registered: {} (fallback)", label),
                None => "hotkey registration failed (configured and fallback combinations busy)"
                    .to_string(),
            };
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(".runtime/gpui-overlay.log")
            {
                let _ = writeln!(f, "{}", line);
            }
            if chosen.is_none() {
                return;
            }
            unsafe {
                let mut msg: Msg = std::mem::zeroed();
                while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                    if msg.message == 0x0312 && msg.wparam == 1 {
                        HOTKEY_HIT.store(true, Ordering::SeqCst);
                    }
                }
                UnregisterHotKey(none, 1);
            }
        });
    }
    #[cfg(test)]
    mod tests {
        use super::parse_hotkey;
        #[test]
        fn server_binding_is_optional_and_rejects_malformed_pids() {
            use super::ServerProcess;
            assert!(ServerProcess::from_args(&[]).unwrap().is_none());
            let flag = "--server-pid".to_owned();
            assert!(ServerProcess::from_args(std::slice::from_ref(&flag)).is_err());
            for invalid in ["", "0", "-1", "abc", "4294967296", "--url"] {
                assert!(ServerProcess::from_args(&[flag.clone(), invalid.into()]).is_err());
            }
            assert!(ServerProcess::from_args(&[flag, std::process::id().to_string()]).is_err());
        }

        #[test]
        fn parses_configured_hotkeys() {
            assert_eq!(
                parse_hotkey("ctrl+alt+shift+o"),
                Some((0x4000 | 2 | 1 | 4, 0x4F, "Ctrl+Alt+Shift+O".into()))
            );
            assert_eq!(
                parse_hotkey("Ctrl + Alt + F9"),
                Some((0x4000 | 2 | 1, 0x78, "Ctrl+Alt+F9".into()))
            );
            assert_eq!(
                parse_hotkey("win+shift+1"),
                Some((0x4000 | 8 | 4, 0x31, "Win+Shift+1".into()))
            );
            assert_eq!(parse_hotkey("o"), None);
            assert_eq!(parse_hotkey("ctrl+alt+nope"), None);
            assert_eq!(parse_hotkey("ctrl+alt+f25"), None);
        }
    }
}
#[cfg(not(target_os = "windows"))]
mod platform {

    pub fn show() {}
    pub fn place(_layout: crate::Layout, _logical_width: f32, _logical_height: f32) {}
    pub fn hide() {}
    pub fn remove_native_frame() -> bool {
        true
    }
    pub fn set_click_through(_on: bool) -> bool {
        true
    }
    pub fn is_visible() -> bool {
        false
    }
    pub fn take_hotkey() -> bool {
        false
    }
    pub fn spawn_hotkey_listener(_args: &[String]) {}
}
pub use platform::*;
