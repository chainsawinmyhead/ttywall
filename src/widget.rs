use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, HWND, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITORINFO, MONITOR_DEFAULTTONEAREST, MonitorFromPoint,
};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_ENUMERATE_SUB_KEYS, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_DWORD,
    RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
};
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION,
    NOTIFYICONDATAW, NOTIFYICONIDENTIFIER, NOTIFYICON_VERSION_4, Shell_NotifyIconGetRect,
    Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, GetCursorPos, GetSystemMetrics, HICON, SM_CXSMICON, WM_APP,
};

use crate::config::Lang;
use crate::desktop::MonitorInfo;
use crate::tray;

pub const WM_APP_TRAY: u32 = WM_APP + 2;
const TRAY_ICON_ID: u32 = 1;

/// Native Windows notification-area tray icon (`Shell_NotifyIconW` + `Shell_NotifyIconGetRect`).
pub struct TaskbarWidget {
    pub hwnd: HWND,
    pub paused: bool,
    lang: Lang,
    added: bool,
    last_paused: Option<bool>,
    last_lang: Option<Lang>,
    icon_active: HICON,
    owns_active: bool,
    icon_paused: HICON,
    owns_paused: bool,
    last_click: Instant,
}

impl TaskbarWidget {
    pub fn new() -> Self {
        Self {
            hwnd: 0,
            paused: false,
            lang: Lang::En,
            added: false,
            last_paused: None,
            last_lang: None,
            icon_active: 0,
            owns_active: false,
            icon_paused: 0,
            owns_paused: false,
            last_click: Instant::now() - Duration::from_secs(5),
        }
    }

    pub fn set_lang(&mut self, lang: Lang) {
        self.lang = lang;
    }

    pub fn is_added(&self) -> bool {
        self.added
    }

    fn ensure_icons(&mut self) {
        if self.icon_active != 0 && self.icon_paused != 0 {
            return;
        }
        let sz = unsafe { GetSystemMetrics(SM_CXSMICON) }.max(32);
        if self.icon_active == 0 {
            let (ic, owns) = tray::create_terminal_icon_state(sz, false);
            self.icon_active = ic;
            self.owns_active = owns;
        }
        if self.icon_paused == 0 {
            let (ic, owns) = tray::create_terminal_icon_state(sz, true);
            self.icon_paused = ic;
            self.owns_paused = owns;
        }
    }

    fn build_nid(&self) -> NOTIFYICONDATAW {
        let mut nid: NOTIFYICONDATAW = unsafe { zeroed() };
        nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = self.hwnd;
        nid.uID = TRAY_ICON_ID;
        nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
        nid.uCallbackMessage = WM_APP_TRAY;
        nid.hIcon = if self.paused {
            self.icon_paused
        } else {
            self.icon_active
        };
        let tip = if self.paused {
            match self.lang {
                Lang::Ru => "ttywall — пауза",
                Lang::En => "ttywall — paused",
            }
        } else {
            "ttywall"
        };
        for (i, ch) in tip.encode_utf16().take(nid.szTip.len() - 1).enumerate() {
            nid.szTip[i] = ch;
        }
        nid
    }

    pub fn attach(&mut self, hwnd: HWND) {
        if hwnd == 0 {
            return;
        }
        self.hwnd = hwnd;
        self.ensure_icons();
        let _ = promote_tray_icon_if_unset();
        let mut nid = self.build_nid();
        unsafe {
            if self.added {
                let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
                self.added = false;
            }
            if Shell_NotifyIconW(NIM_ADD, &nid) != 0 {
                if promote_tray_icon_if_unset() {
                    let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
                    let _ = Shell_NotifyIconW(NIM_ADD, &nid);
                }
                nid.Anonymous.uVersion = NOTIFYICON_VERSION_4;
                let _ = Shell_NotifyIconW(NIM_SETVERSION, &nid);
                self.added = true;
                self.last_paused = Some(self.paused);
                self.last_lang = Some(self.lang);
            }
        }
    }

    pub fn reattach(&mut self) {
        self.added = false;
        let hwnd = self.hwnd;
        if hwnd != 0 {
            self.attach(hwnd);
        }
    }

    pub fn render(&mut self) {
        if self.hwnd == 0 {
            return;
        }
        if !self.added {
            let hwnd = self.hwnd;
            self.attach(hwnd);
            return;
        }
        if self.last_paused == Some(self.paused) && self.last_lang == Some(self.lang) {
            return;
        }
        let nid = self.build_nid();
        unsafe {
            if Shell_NotifyIconW(NIM_MODIFY, &nid) != 0 {
                self.last_paused = Some(self.paused);
                self.last_lang = Some(self.lang);
            }
        }
    }

    pub fn allow_click_toggle(&mut self) -> bool {
        let now = Instant::now();
        if now.duration_since(self.last_click) < Duration::from_millis(160) {
            return false;
        }
        self.last_click = now;
        true
    }

    pub fn icon_bounds(&self, monitors: &[MonitorInfo]) -> RECT {
        unsafe {
            let id = NOTIFYICONIDENTIFIER {
                cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
                hWnd: self.hwnd,
                uID: TRAY_ICON_ID,
                guidItem: zeroed(),
            };
            let mut rc: RECT = zeroed();
            if Shell_NotifyIconGetRect(&id, &mut rc) == 0 && rc.right > rc.left && rc.bottom > rc.top
            {
                return rc;
            }
            let mut pt = POINT { x: 0, y: 0 };
            if GetCursorPos(&mut pt) != 0 && (pt.x != 0 || pt.y != 0) {
                return RECT {
                    left: pt.x - 16,
                    top: pt.y - 16,
                    right: pt.x + 16,
                    bottom: pt.y + 16,
                };
            }
        }
        let work = monitors.first().map(|m| m.work_screen).unwrap_or(RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        });
        RECT {
            left: work.right - 48,
            top: work.bottom,
            right: work.right - 16,
            bottom: work.bottom + 32,
        }
    }

    pub fn panel_position(&self, pw: i32, ph: i32, monitors: &[MonitorInfo]) -> (i32, i32) {
        let anchor = self.icon_bounds(monitors);
        let cx = (anchor.left + anchor.right) / 2;
        let cy = (anchor.top + anchor.bottom) / 2;
        let mut work = monitors.first().map(|m| m.work_screen).unwrap_or(RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        });
        unsafe {
            let hmon = MonitorFromPoint(POINT { x: cx, y: cy }, MONITOR_DEFAULTTONEAREST);
            let mut mi: MONITORINFO = zeroed();
            mi.cbSize = size_of::<MONITORINFO>() as u32;
            if hmon != 0 && GetMonitorInfoW(hmon, &mut mi) != 0 {
                work = mi.rcWork;
            }
        }
        place_flyout_above_anchor(anchor, work, pw, ph)
    }

    pub fn destroy(&mut self) {
        unsafe {
            if self.added && self.hwnd != 0 {
                let mut nid: NOTIFYICONDATAW = zeroed();
                nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
                nid.hWnd = self.hwnd;
                nid.uID = TRAY_ICON_ID;
                let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
                self.added = false;
            }
            if self.owns_active && self.icon_active != 0 {
                DestroyIcon(self.icon_active);
            }
            if self.owns_paused && self.icon_paused != 0 {
                DestroyIcon(self.icon_paused);
            }
        }
        self.icon_active = 0;
        self.icon_paused = 0;
        self.owns_active = false;
        self.owns_paused = false;
        self.last_paused = None;
    }
}

impl Drop for TaskbarWidget {
    fn drop(&mut self) {
        self.destroy();
    }
}

fn exe_matches_notify_entry(entry: &str, cur_exe: &str) -> bool {
    let e = entry.trim().to_ascii_lowercase();
    let c = cur_exe.trim().to_ascii_lowercase();
    if e.is_empty() || c.is_empty() {
        return false;
    }
    if e == c {
        return true;
    }
    if e.starts_with('{') {
        if let Some(name) = c.rsplit('\\').next() {
            return e.ends_with(&format!("\\{}", name));
        }
    }
    false
}

/// Promotes our tray icon onto the Windows 11 taskbar once (instead of hiding it under `^`),
/// without overriding an explicit user choice if `IsPromoted` already exists.
fn promote_tray_icon_if_unset() -> bool {
    let cur_exe = std::env::current_exe()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    if cur_exe.is_empty() {
        return false;
    }
    let root_w = tray::to_wide("Control Panel\\NotifyIconSettings");
    let val_exe_w = tray::to_wide("ExecutablePath");
    let val_prom_w = tray::to_wide("IsPromoted");
    let mut changed = false;

    unsafe {
        let mut root: HKEY = 0;
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            root_w.as_ptr(),
            0,
            KEY_ENUMERATE_SUB_KEYS | KEY_QUERY_VALUE,
            &mut root,
        ) != 0
        {
            return false;
        }

        let mut idx = 0u32;
        loop {
            let mut name_buf = [0u16; 128];
            let mut name_len = name_buf.len() as u32;
            let er = RegEnumKeyExW(
                root,
                idx,
                name_buf.as_mut_ptr(),
                &mut name_len,
                null(),
                null_mut(),
                null_mut(),
                null_mut(),
            );
            if er != 0 {
                break;
            }
            idx += 1;

            let mut sub: HKEY = 0;
            if RegOpenKeyExW(
                root,
                name_buf.as_ptr(),
                0,
                KEY_QUERY_VALUE | KEY_SET_VALUE,
                &mut sub,
            ) != 0
            {
                continue;
            }

            let mut exe_buf = [0u16; 520];
            let mut exe_bytes = (exe_buf.len() * 2) as u32;
            let mut ty = 0u32;
            if RegQueryValueExW(
                sub,
                val_exe_w.as_ptr(),
                null(),
                &mut ty,
                exe_buf.as_mut_ptr().cast::<u8>(),
                &mut exe_bytes,
            ) == 0
            {
                let u16_len = (exe_bytes as usize / 2).min(exe_buf.len());
                let raw = &exe_buf[..u16_len];
                let end = raw.iter().position(|&c| c == 0).unwrap_or(raw.len());
                let exe_str = String::from_utf16_lossy(&raw[..end]);
                if exe_matches_notify_entry(&exe_str, &cur_exe) {
                    let mut prom: u32 = 0;
                    let mut prom_sz = size_of::<u32>() as u32;
                    let qr = RegQueryValueExW(
                        sub,
                        val_prom_w.as_ptr(),
                        null(),
                        null_mut(),
                        (&mut prom as *mut u32).cast::<u8>(),
                        &mut prom_sz,
                    );
                    if qr == ERROR_FILE_NOT_FOUND {
                        let one: u32 = 1;
                        if RegSetValueExW(
                            sub,
                            val_prom_w.as_ptr(),
                            0,
                            REG_DWORD,
                            (&one as *const u32).cast::<u8>(),
                            size_of::<u32>() as u32,
                        ) == 0
                        {
                            changed = true;
                        }
                    }
                }
            }
            RegCloseKey(sub);
        }
        RegCloseKey(root);
    }

    changed
}

fn place_flyout_above_anchor(anchor: RECT, work: RECT, pw: i32, ph: i32) -> (i32, i32) {
    let cx = (anchor.left + anchor.right) / 2;
    let max_x = (work.right - pw - 8).max(work.left + 8);
    let max_y = (work.bottom - ph - 8).max(work.top + 8);
    let px = (cx - pw / 2).clamp(work.left + 8, max_x);
    let py = (anchor.top - ph - 8).clamp(work.top + 8, max_y);
    (px, py)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flyout_centers_above_tray_icon_and_clamps_to_work_area() {
        let work = RECT { left: 0, top: 0, right: 1920, bottom: 1040 };
        let anchor_mid = RECT { left: 1600, top: 1040, right: 1632, bottom: 1080 };
        let (x, y) = place_flyout_above_anchor(anchor_mid, work, 600, 680);
        assert_eq!(x, 1312);
        assert_eq!(y, 352);

        let anchor_edge = RECT { left: 1880, top: 1040, right: 1912, bottom: 1080 };
        let (cx, cy) = place_flyout_above_anchor(anchor_edge, work, 600, 680);
        assert_eq!(cx, 1312);
        assert_eq!(cy, 352);

        assert!(exe_matches_notify_entry(
            r"C:\Users\malisharik80\Downloads\ttywall\ttywall.exe",
            r"c:\users\malisharik80\downloads\ttywall\ttywall.exe"
        ));
        assert!(exe_matches_notify_entry(
            r"{F38BF404-1D43-42F2-9305-67DE0B28FC23}\ttywall.exe",
            r"C:\Users\malisharik80\Downloads\ttywall\ttywall.exe"
        ));
        assert!(!exe_matches_notify_entry(
            r"C:\Windows\explorer.exe",
            r"C:\Users\malisharik80\Downloads\ttywall\ttywall.exe"
        ));
    }
}
