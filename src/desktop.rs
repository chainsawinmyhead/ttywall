use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::null;

use windows_sys::Win32::Foundation::{BOOL, FALSE, HWND, LPARAM, POINT, RECT, TRUE};
use windows_sys::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, MapWindowPoints,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowExW, FindWindowW, IsWindowVisible, SW_HIDE, SW_SHOW, GWL_EXSTYLE, GWL_STYLE, GW_HWNDNEXT, GW_OWNER,
    GetParent, GetSystemMetrics, GetWindow, GetWindowLongW, GetWindowRect,
    GetWindowThreadProcessId, HWND_TOP, IsWindow, LWA_ALPHA, SMTO_NORMAL, SM_CXSCREEN, SM_CYSCREEN,
    SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SW_SHOWNOACTIVATE,
    SendMessageTimeoutW, SetLayeredWindowAttributes, SetParent, SetWindowLongW, SetWindowPos,
    ShowWindow, WS_CAPTION, WS_CHILD, WS_CLIPSIBLINGS, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT, WS_POPUP, WS_THICKFRAME, WS_VISIBLE,
};

use crate::logger;

const MONITORINFOF_PRIMARY_FLAG: u32 = 1;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SecondMonitorMode {
    Off,
    Sync,
    Independent,
}

#[derive(Clone, Copy)]
pub struct WorkerTarget {
    pub host: HWND,
    pub behind_sibling: HWND,
    pub needs_layered: bool,
}

#[derive(Clone, Copy)]
pub struct MonitorInfo {
    pub rect_screen: RECT,
    pub work_screen: RECT,
    pub is_primary: bool,
}

#[derive(Clone, Copy)]
pub struct MonitorLocalRect {
    pub monitor_rect: RECT,
    pub work_rect: RECT,
}

#[derive(Clone)]
pub struct DesktopLayout {
    pub host_x: i32,
    pub host_y: i32,
    pub width: i32,
    pub height: i32,
    pub monitors: Vec<MonitorLocalRect>,
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

unsafe extern "system" fn enum_monitors_proc(
    hmon: HMONITOR,
    _hdc: HDC,
    _lprc: *mut RECT,
    lparam: LPARAM,
) -> BOOL {
    let list = &mut *(lparam as *mut Vec<MonitorInfo>);
    let mut mi: MONITORINFO = zeroed();
    mi.cbSize = size_of::<MONITORINFO>() as u32;
    if GetMonitorInfoW(hmon, &mut mi) != 0 {
        list.push(MonitorInfo {
            rect_screen: mi.rcMonitor,
            work_screen: mi.rcWork,
            is_primary: (mi.dwFlags & MONITORINFOF_PRIMARY_FLAG) != 0,
        });
    }
    TRUE
}

pub fn enumerate_monitors() -> Vec<MonitorInfo> {
    let mut list = Vec::new();
    unsafe {
        EnumDisplayMonitors(
            0,
            null(),
            Some(enum_monitors_proc),
            (&mut list as *mut Vec<MonitorInfo>) as LPARAM,
        );
    }
    if list.is_empty() {
        let w = unsafe { GetSystemMetrics(SM_CXSCREEN).max(1280) };
        let h = unsafe { GetSystemMetrics(SM_CYSCREEN).max(720) };
        let rc = RECT {
            left: 0,
            top: 0,
            right: w,
            bottom: h,
        };
        list.push(MonitorInfo {
            rect_screen: rc,
            work_screen: rc,
            is_primary: true,
        });
    }
    list.sort_by(|a, b| {
        b.is_primary
            .cmp(&a.is_primary)
            .then_with(|| a.rect_screen.left.cmp(&b.rect_screen.left))
            .then_with(|| a.rect_screen.top.cmp(&b.rect_screen.top))
    });
    list
}

#[derive(Default)]
struct EnumState {
    defview_cls: Vec<u16>,
    defview_host: HWND,
    defview: HWND,
}

unsafe extern "system" fn enum_windows_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let state = &mut *(lparam as *mut EnumState);
    let child = FindWindowExW(hwnd, 0, state.defview_cls.as_ptr(), null());
    if child != 0 {
        state.defview_host = hwnd;
        state.defview = child;
        return FALSE;
    }
    TRUE
}

unsafe fn is_valid_classic_worker(worker: HWND, progman_pid: u32) -> bool {
    if worker == 0 || IsWindow(worker) == 0 {
        return false;
    }
    let mut w_pid: u32 = 0;
    GetWindowThreadProcessId(worker, &mut w_pid);
    if progman_pid != 0 && w_pid != progman_pid {
        return false;
    }
    if GetWindow(worker, GW_OWNER) != 0 {
        return false;
    }
    let style = GetWindowLongW(worker, GWL_STYLE) as u32;
    if (style & (WS_CAPTION | WS_THICKFRAME)) != 0 {
        return false;
    }
    let mut rc: RECT = zeroed();
    if GetWindowRect(worker, &mut rc) == 0 {
        return false;
    }
    let w = rc.right - rc.left;
    let h = rc.bottom - rc.top;
    if w < 640 || h < 480 {
        return false;
    }
    let mut client_origin = POINT { x: 0, y: 0 };
    MapWindowPoints(worker, 0, &mut client_origin, 1);
    client_origin.x == rc.left && client_origin.y == rc.top
}

pub fn find_or_create_worker_w() -> Option<WorkerTarget> {
    unsafe {
        let progman_cls = to_wide("Progman");
        let worker_cls = to_wide("WorkerW");
        let defview_cls = to_wide("SHELLDLL_DefView");

        let progman = FindWindowW(progman_cls.as_ptr(), null());
        if progman == 0 {
            logger::warn("Progman window not found");
            return None;
        }
        let mut progman_pid: u32 = 0;
        GetWindowThreadProcessId(progman, &mut progman_pid);

        let mut result: usize = 0;
        SendMessageTimeoutW(
            progman,
            0x052C,
            0x0D,
            0x01,
            SMTO_NORMAL,
            1000,
            &mut result,
        );

        // Windows 11 24H2 / 25H2 (build 26100+): SHELLDLL_DefView stays a child of Progman.
        // Check this BEFORE scanning top-level WorkerW windows so we never grab an unrelated WorkerW.
        let child_defview = FindWindowExW(progman, 0, defview_cls.as_ptr(), null());
        if child_defview != 0 {
            logger::info(&format!(
                "Attached target: Win11 24H2+ layered child under Progman (0x{:X}) below SHELLDLL_DefView (0x{:X})",
                progman, child_defview
            ));
            return Some(WorkerTarget {
                host: progman,
                behind_sibling: child_defview,
                needs_layered: true,
            });
        }

        let mut enum_state = EnumState {
            defview_cls: defview_cls.clone(),
            defview_host: 0,
            defview: 0,
        };
        EnumWindows(
            Some(enum_windows_proc),
            (&mut enum_state as *mut EnumState) as LPARAM,
        );

        // Classic Windows 10 / Windows 11 (<= 23H2): SHELLDLL_DefView moved into a top-level WorkerW.
        if enum_state.defview_host != 0 && enum_state.defview_host != progman {
            let mut after = enum_state.defview_host;
            loop {
                let worker = FindWindowExW(0, after, worker_cls.as_ptr(), null());
                if worker == 0 {
                    break;
                }
                if is_valid_classic_worker(worker, progman_pid) {
                    ShowWindow(worker, SW_SHOWNOACTIVATE);
                    logger::info(&format!(
                        "Attached target: classic top-level WorkerW (0x{:X})",
                        worker
                    ));
                    return Some(WorkerTarget {
                        host: worker,
                        behind_sibling: 0,
                        needs_layered: false,
                    });
                }
                after = worker;
            }
        }

        if enum_state.defview_host != 0 && enum_state.defview != 0 {
            logger::info(&format!(
                "Attached target: fallback layered host (0x{:X}) behind SHELLDLL_DefView (0x{:X})",
                enum_state.defview_host, enum_state.defview
            ));
            return Some(WorkerTarget {
                host: enum_state.defview_host,
                behind_sibling: enum_state.defview,
                needs_layered: true,
            });
        }

        logger::warn("Could not locate WorkerW or SHELLDLL_DefView host");
        None
    }
}

pub fn is_worker_target_valid(wallpaper_hwnd: HWND, target: WorkerTarget) -> bool {
    if wallpaper_hwnd == 0 || target.host == 0 {
        return false;
    }
    unsafe {
        if IsWindow(wallpaper_hwnd) == 0 || IsWindow(target.host) == 0 {
            return false;
        }
        if GetParent(wallpaper_hwnd) != target.host {
            return false;
        }
        if target.behind_sibling != 0
            && (IsWindow(target.behind_sibling) == 0
                || GetParent(target.behind_sibling) != target.host)
        {
            return false;
        }
        true
    }
}

pub fn attach_to_worker(
    wallpaper_hwnd: HWND,
    target: WorkerTarget,
    monitors: &[MonitorInfo],
) -> DesktopLayout {
    unsafe {
        let style = GetWindowLongW(wallpaper_hwnd, GWL_STYLE);
        let new_style =
            (style & !(WS_POPUP as i32)) | ((WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS) as i32);
        SetWindowLongW(wallpaper_hwnd, GWL_STYLE, new_style);

        let ex_style = GetWindowLongW(wallpaper_hwnd, GWL_EXSTYLE);
        let mut new_ex =
            ex_style | ((WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT) as i32);
        if target.needs_layered {
            new_ex |= WS_EX_LAYERED as i32;
        }
        SetWindowLongW(wallpaper_hwnd, GWL_EXSTYLE, new_ex);

        if target.needs_layered {
            SetLayeredWindowAttributes(wallpaper_hwnd, 0, 255, LWA_ALPHA);
        }

        SetParent(wallpaper_hwnd, target.host);

        let layout = compute_layout(target.host, monitors);
        let insert_after = if target.behind_sibling != 0 {
            target.behind_sibling
        } else {
            HWND_TOP
        };

        SetWindowPos(
            wallpaper_hwnd,
            insert_after,
            layout.host_x,
            layout.host_y,
            layout.width,
            layout.height,
            SWP_FRAMECHANGED | SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );

        logger::info(&format!(
            "Wallpaper bounding rect: pos=({}, {}) size={}x{} active_monitors={}",
            layout.host_x,
            layout.host_y,
            layout.width,
            layout.height,
            layout.monitors.len()
        ));

        layout
    }
}

pub fn ensure_z_order(wallpaper_hwnd: HWND, target: WorkerTarget) {
    if target.behind_sibling == 0 || wallpaper_hwnd == 0 {
        return;
    }
    unsafe {
        if GetWindow(target.behind_sibling, GW_HWNDNEXT) != wallpaper_hwnd {
            SetWindowPos(
                wallpaper_hwnd,
                target.behind_sibling,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }
}

pub fn compute_layout(host: HWND, all_monitors: &[MonitorInfo]) -> DesktopLayout {
    let active_count = all_monitors.len().min(2);
    let active = &all_monitors[..active_count];
    let mut min_x = i32::MAX;
    let mut min_y = i32::MAX;
    let mut max_x = i32::MIN;
    let mut max_y = i32::MIN;

    for m in active {
        min_x = min_x.min(m.rect_screen.left);
        min_y = min_y.min(m.rect_screen.top);
        max_x = max_x.max(m.rect_screen.right);
        max_y = max_y.max(m.rect_screen.bottom);
    }

    if active.is_empty() {
        min_x = 0;
        min_y = 0;
        max_x = 1920;
        max_y = 1080;
    }

    let width = (max_x - min_x).max(320);
    let height = (max_y - min_y).max(240);

    let mut host_rc = RECT {
        left: min_x,
        top: min_y,
        right: max_x,
        bottom: max_y,
    };

    unsafe {
        if host != 0 && IsWindow(host) != 0 {
            MapWindowPoints(0, host, (&mut host_rc as *mut RECT).cast::<POINT>(), 2);
        }
    }

    let monitors = active
        .iter()
        .map(|m| MonitorLocalRect {
            monitor_rect: RECT {
                left: m.rect_screen.left - min_x,
                top: m.rect_screen.top - min_y,
                right: m.rect_screen.right - min_x,
                bottom: m.rect_screen.bottom - min_y,
            },
            work_rect: RECT {
                left: m.work_screen.left - min_x,
                top: m.work_screen.top - min_y,
                right: m.work_screen.right - min_x,
                bottom: m.work_screen.bottom - min_y,
            },
        })
        .collect();

    DesktopLayout {
        host_x: host_rc.left,
        host_y: host_rc.top,
        width,
        height,
        monitors,
    }
}

#[allow(dead_code)]
const _ASSERT_VOID: *const c_void = null();

pub fn set_desktop_icons_visible(visible: bool) {
    unsafe {
        let mut state = EnumState {
            defview_cls: to_wide("SHELLDLL_DefView"),
            defview_host: 0,
            defview: 0,
        };
        EnumWindows(Some(enum_windows_proc), (&mut state as *mut EnumState) as LPARAM);
        if state.defview == 0 {
            return;
        }
        let list_cls = to_wide("SysListView32");
        let list = FindWindowExW(state.defview, 0, list_cls.as_ptr(), null());
        if list != 0 && (IsWindowVisible(list) != 0) != visible {
            ShowWindow(list, if visible { SW_SHOW } else { SW_HIDE });
        }
    }
}
