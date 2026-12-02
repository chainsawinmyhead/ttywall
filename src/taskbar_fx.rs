use std::ffi::c_void;
use std::path::PathBuf;
use std::ptr::null;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

use windows_sys::Win32::Foundation::{BOOL, FreeLibrary, HWND, LPARAM, TRUE};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowExW, FindWindowW, GetClassNameW, GetWindowThreadProcessId, HWND_MESSAGE,
    PostMessageW, WM_APP,
};

use crate::{logger, tray};

const EMBEDDED_TAP_DLL: &[u8] = include_bytes!("ttywall_tap.dll.bin");

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TaskbarStyle {
    Normal,
    Clear,
}

#[repr(C)]
struct AccentPolicy {
    accent_state: u32,
    accent_flags: u32,
    gradient_color: u32,
    animation_id: u32,
}

#[repr(C)]
struct WindowCompositionAttribData {
    attrib: u32,
    pv_data: *mut c_void,
    cb_data: usize,
}

#[repr(C)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

type SetWindowCompositionAttributeFn =
    unsafe extern "system" fn(HWND, *mut WindowCompositionAttribData) -> BOOL;

type InitializeXamlDiagnosticsExFn = unsafe extern "system" fn(
    end_point_name: *const u16,
    pid: u32,
    wsz_dll_xaml_diagnostics: *const u16,
    wsz_tap_dll_name: *const u16,
    tap_clsid: *const Guid,
    wsz_init_data: *const u16,
) -> i32;

const CLSID_TTYWALL_TAP: Guid = Guid {
    data1: 0x7F3B2E91,
    data2: 0x4C8A,
    data3: 0x4D12,
    data4: [0x9A, 0x5E, 0x6B, 0x1C, 0x8D, 0x2E, 0x3F, 0x42],
};

const LEGACY_HELPER_CLASS: &str = "TtyWallTaskbarTapMsgClass";
const LEGACY_HELPER_TITLE: &str = "TtyWallTapMsgWnd";

const WCA_ACCENT_POLICY: u32 = 19;
const ACCENT_DISABLED: u32 = 0;
const ACCENT_ENABLE_TRANSPARENTGRADIENT: u32 = 2;
const WM_THEMECHANGED_MSG: u32 = 0x031A;
const WM_TAP_APPLY_STYLE: u32 = WM_APP + 42;
const WM_TAP_DETACH: u32 = WM_APP + 43;

const E_NOT_SET: i32 = -2147023728; // HRESULT_FROM_WIN32(ERROR_NOT_FOUND) 0x80070490

static DESIRED_STYLE: AtomicI32 = AtomicI32::new(0);
static TAP_CONNECTING: AtomicBool = AtomicBool::new(false);

fn style_code(style: TaskbarStyle) -> i32 {
    match style {
        TaskbarStyle::Normal => 0,
        TaskbarStyle::Clear => 1,
    }
}

fn write_style_hint(code: i32) {
    let p = logger::app_data_dir().join("taskbar_style.txt");
    let _ = std::fs::write(p, code.to_string());
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn ensure_tap_dll_on_disk() -> Option<PathBuf> {
    let bin_dir = logger::app_data_dir().join("bin");
    let _ = std::fs::create_dir_all(&bin_dir);
    let hash = fnv1a_64(EMBEDDED_TAP_DLL);
    let target_name = format!("ttywall_tap_{:08x}.dll", (hash & 0xFFFF_FFFF) as u32);
    let target_path = bin_dir.join(&target_name);

    // Best-effort cleanup of stale older DLL files not currently held by explorer.
    if let Ok(rd) = std::fs::read_dir(&bin_dir) {
        for entry in rd.flatten() {
            let p = entry.path();
            if let Some(n) = p.file_name().and_then(|x| x.to_str()) {
                if n.starts_with("ttywall_tap") && n.ends_with(".dll") && n != target_name {
                    let _ = std::fs::remove_file(&p);
                }
            }
        }
    }

    let valid_existing = std::fs::metadata(&target_path)
        .map(|m| m.len() == EMBEDDED_TAP_DLL.len() as u64)
        .unwrap_or(false);
    if !valid_existing {
        if let Err(e) = std::fs::write(&target_path, EMBEDDED_TAP_DLL) {
            logger::error(&format!(
                "Failed to extract embedded TAP DLL '{}': {}",
                target_path.display(),
                e
            ));
            return None;
        }
    }
    Some(target_path)
}

const HELPER_CLASS_W: &[u16] = &[
    b'T' as u16, b't' as u16, b'y' as u16, b'W' as u16, b'a' as u16, b'l' as u16, b'l' as u16,
    b'T' as u16, b'a' as u16, b'p' as u16, b'W' as u16, b'n' as u16, b'd' as u16, b'_' as u16,
    b'v' as u16, b'3' as u16, 0,
];
const HELPER_TITLE_W: &[u16] = &[
    b'T' as u16, b't' as u16, b'y' as u16, b'W' as u16, b'a' as u16, b'l' as u16, b'l' as u16,
    b'T' as u16, b'a' as u16, b'p' as u16, b'M' as u16, b's' as u16, b'g' as u16, b'_' as u16,
    b'v' as u16, b'3' as u16, 0,
];

fn find_tap_helper_hwnd() -> HWND {
    unsafe { FindWindowExW(HWND_MESSAGE, 0, HELPER_CLASS_W.as_ptr(), HELPER_TITLE_W.as_ptr()) }
}

fn detach_legacy_tap_if_present() {
    unsafe {
        let cls = tray::to_wide(LEGACY_HELPER_CLASS);
        let title = tray::to_wide(LEGACY_HELPER_TITLE);
        let legacy = FindWindowExW(HWND_MESSAGE, 0, cls.as_ptr(), title.as_ptr());
        if legacy != 0 {
            logger::info("Found legacy taskbar TAP in explorer.exe; requesting detach");
            PostMessageW(legacy, WM_TAP_DETACH, 0, 0);
            std::thread::sleep(std::time::Duration::from_millis(140));
        }
    }
}

fn find_explorer_pid() -> u32 {
    unsafe {
        let cls = tray::to_wide("Shell_TrayWnd");
        let tray = FindWindowW(cls.as_ptr(), null());
        if tray == 0 {
            return 0;
        }
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(tray, &mut pid);
        pid
    }
}

fn ensure_tap_injected_async() {
    if find_tap_helper_hwnd() != 0 {
        return;
    }
    if TAP_CONNECTING
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Relaxed)
        .is_err()
    {
        return;
    }

    std::thread::spawn(|| {
        detach_legacy_tap_if_present();

        let _guard = ResetFlag;
        let pid = find_explorer_pid();
        let Some(dll_path) = ensure_tap_dll_on_disk() else {
            return;
        };
        if pid == 0 {
            return;
        }

        unsafe {
            let xaml_mod_name = tray::to_wide("Windows.UI.Xaml.dll");
            let mut hmod = GetModuleHandleW(xaml_mod_name.as_ptr());
            let mut loaded_here = false;
            if hmod == 0 {
                hmod = LoadLibraryW(xaml_mod_name.as_ptr());
                loaded_here = hmod != 0;
            }
            if hmod == 0 {
                logger::warn("Could not load Windows.UI.Xaml.dll for taskbar TAP");
                return;
            }
            let Some(proc) = GetProcAddress(hmod, b"InitializeXamlDiagnosticsEx\0".as_ptr()) else {
                logger::warn("InitializeXamlDiagnosticsEx not exported by Windows.UI.Xaml.dll");
                if loaded_here {
                    FreeLibrary(hmod);
                }
                return;
            };
            let init_fn: InitializeXamlDiagnosticsExFn = std::mem::transmute(proc);

            let dll_w = tray::to_wide(&dll_path.to_string_lossy());
            let mut final_hr = E_NOT_SET;

            for idx in 1..=64 {
                let ep = tray::to_wide(&format!("VisualDiagConnection{}", idx));
                let hr = init_fn(
                    ep.as_ptr(),
                    pid,
                    null(),
                    dll_w.as_ptr(),
                    &CLSID_TTYWALL_TAP,
                    null(),
                );
                final_hr = hr;
                if hr != E_NOT_SET {
                    break;
                }
            }

            if final_hr >= 0 {
                logger::info(&format!(
                    "Taskbar XAML TAP attached cleanly (hr=0x{:08X}, dll={})",
                    final_hr as u32,
                    dll_path.display()
                ));
                // Wait briefly for detached AdviseVisualTreeChange thread to spin up helper window.
                for _ in 0..10 {
                    let tap_hwnd = find_tap_helper_hwnd();
                    if tap_hwnd != 0 {
                        let s = DESIRED_STYLE.load(Ordering::Acquire);
                        PostMessageW(tap_hwnd, WM_TAP_APPLY_STYLE, s as usize, 0);
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(40));
                }
            } else {
                logger::warn(&format!(
                    "InitializeXamlDiagnosticsEx returned hr=0x{:08X}",
                    final_hr as u32
                ));
            }

            if loaded_here {
                FreeLibrary(hmod);
            }
        }
    });
}

struct ResetFlag;
impl Drop for ResetFlag {
    fn drop(&mut self) {
        TAP_CONNECTING.store(false, Ordering::Release);
    }
}

fn get_swca() -> Option<SetWindowCompositionAttributeFn> {
    unsafe {
        let user32 = tray::to_wide("user32.dll");
        let hmod = GetModuleHandleW(user32.as_ptr());
        if hmod == 0 {
            return None;
        }
        let proc = GetProcAddress(hmod, b"SetWindowCompositionAttribute\0".as_ptr())?;
        Some(std::mem::transmute(proc))
    }
}

unsafe extern "system" fn enum_taskbars_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let mut cls = [0u16; 64];
    let len = GetClassNameW(hwnd, cls.as_mut_ptr(), cls.len() as i32);
    if len > 0 {
        let name = String::from_utf16_lossy(&cls[..len as usize]);
        if name == "Shell_TrayWnd" || name == "Shell_SecondaryTrayWnd" {
            let list = &mut *(lparam as *mut Vec<HWND>);
            list.push(hwnd);
        }
    }
    TRUE
}

fn collect_taskbar_hwnds() -> Vec<HWND> {
    let mut list = Vec::new();
    unsafe {
        EnumWindows(
            Some(enum_taskbars_proc),
            (&mut list as *mut Vec<HWND>) as LPARAM,
        );
    }
    list
}

fn apply_swca_fallback(style: TaskbarStyle) {
    let Some(swca) = get_swca() else {
        return;
    };

    let hwnds = collect_taskbar_hwnds();
    for hwnd in hwnds {
        let mut policy = match style {
            TaskbarStyle::Normal => AccentPolicy {
                accent_state: ACCENT_DISABLED,
                accent_flags: 0,
                gradient_color: 0,
                animation_id: 0,
            },
            TaskbarStyle::Clear => AccentPolicy {
                accent_state: ACCENT_ENABLE_TRANSPARENTGRADIENT,
                accent_flags: 2,
                gradient_color: 0x0000_0000,
                animation_id: 0,
            },
        };

        let mut data = WindowCompositionAttribData {
            attrib: WCA_ACCENT_POLICY,
            pv_data: (&mut policy as *mut AccentPolicy).cast::<c_void>(),
            cb_data: std::mem::size_of::<AccentPolicy>(),
        };

        unsafe {
            swca(hwnd, &mut data);
            if style == TaskbarStyle::Normal {
                PostMessageW(hwnd, WM_THEMECHANGED_MSG, 0, 0);
            }
        }
    }
}

pub fn apply_taskbar_style(style: TaskbarStyle) {
    let code = style_code(style);
    DESIRED_STYLE.store(code, Ordering::Release);
    write_style_hint(code);

    let tap_hwnd = find_tap_helper_hwnd();
    if tap_hwnd != 0 {
        unsafe {
            PostMessageW(tap_hwnd, WM_TAP_APPLY_STYLE, code as usize, 0);
        }
    } else if style != TaskbarStyle::Normal {
        ensure_tap_injected_async();
        // Fallback for non-XAML/Win10 taskbars while XAML TAP attaches
        apply_swca_fallback(style);
    } else {
        apply_swca_fallback(TaskbarStyle::Normal);
    }
}

pub fn detach_on_exit() {
    DESIRED_STYLE.store(0, Ordering::Release);
    write_style_hint(0);
    let tap_hwnd = find_tap_helper_hwnd();
    if tap_hwnd != 0 {
        unsafe {
            PostMessageW(tap_hwnd, WM_TAP_DETACH, 0, 0);
        }
        std::thread::sleep(std::time::Duration::from_millis(80));
    } else {
        apply_swca_fallback(TaskbarStyle::Normal);
    }
}
