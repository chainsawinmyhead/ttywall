use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

use windows_sys::Win32::Foundation::{BOOL, FreeLibrary, HWND, LPARAM, TRUE};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowExW, FindWindowW, GetClassNameW, GetWindowThreadProcessId, HWND_MESSAGE,
    PostMessageW, SendMessageTimeoutW, SMTO_ABORTIFHUNG, WM_APP,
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

const LEGACY_HELPERS: &[(&str, &str)] = &[
    ("TtyWallTaskbarTapMsgClass", "TtyWallTapMsgWnd"),
    ("TtyWallTapWnd_v3", "TtyWallTapMsg_v3"),
];

const WCA_ACCENT_POLICY: u32 = 19;
const ACCENT_DISABLED: u32 = 0;
const ACCENT_ENABLE_TRANSPARENTGRADIENT: u32 = 2;
const WM_THEMECHANGED_MSG: u32 = 0x031A;
const WM_TAP_APPLY_STYLE: u32 = WM_APP + 42;
const WM_TAP_DETACH: u32 = WM_APP + 43;
const WM_TAP_GET_SHAPE_COUNT: u32 = WM_APP + 44;

const E_NOT_SET: i32 = -2147023728; // HRESULT_FROM_WIN32(ERROR_NOT_FOUND) 0x80070490

static DESIRED_STYLE: AtomicI32 = AtomicI32::new(0);
static LAST_HINT_CODE: AtomicI32 = AtomicI32::new(-1);
static TAP_CONNECTING: AtomicBool = AtomicBool::new(false);

fn style_code(style: TaskbarStyle) -> i32 {
    match style {
        TaskbarStyle::Normal => 0,
        TaskbarStyle::Clear => 1,
    }
}

fn write_style_hint(code: i32) {
    if LAST_HINT_CODE.swap(code, Ordering::AcqRel) == code {
        return;
    }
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

/// Grants Read+Execute on the extracted TAP DLL directory & file to `ALL APPLICATION PACKAGES` (`S-1-15-2-1`)
/// and `Authenticated Users` (`S-1-5-11`) so `explorer.exe` / AppContainer XAML hosts never fail with `E_ACCESSDENIED`.
fn grant_tap_rx_acl(path: &Path) {
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct TrusteeW {
        multiple_trustee: *mut TrusteeW,
        multiple_op: i32,
        form: i32,
        kind: i32,
        name: *mut u16,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct ExplicitAccessW {
        access_permissions: u32,
        access_mode: i32,
        inheritance: u32,
        trustee: TrusteeW,
    }

    unsafe {
        let adv_w = tray::to_wide("advapi32.dll");
        let k32_w = tray::to_wide("kernel32.dll");
        let mut adv = GetModuleHandleW(adv_w.as_ptr());
        let mut free_adv = false;
        if adv == 0 {
            adv = LoadLibraryW(adv_w.as_ptr());
            free_adv = adv != 0;
        }
        let k32 = GetModuleHandleW(k32_w.as_ptr());
        if adv == 0 || k32 == 0 {
            return;
        }

        type ConvertSidFn = unsafe extern "system" fn(*const u16, *mut *mut c_void) -> BOOL;
        type GetSecFn = unsafe extern "system" fn(
            *const u16, i32, u32, *mut *mut c_void, *mut *mut c_void,
            *mut *mut c_void, *mut *mut c_void, *mut *mut c_void,
        ) -> u32;
        type SetEntriesFn = unsafe extern "system" fn(u32, *const ExplicitAccessW, *const c_void, *mut *mut c_void) -> u32;
        type SetSecFn = unsafe extern "system" fn(
            *const u16, i32, u32, *mut c_void, *mut c_void, *const c_void, *const c_void,
        ) -> u32;
        type LocalFreeFn = unsafe extern "system" fn(*mut c_void) -> *mut c_void;

        let (Some(p_conv), Some(p_get), Some(p_ent), Some(p_set), Some(p_free)) = (
            GetProcAddress(adv, b"ConvertStringSidToSidW\0".as_ptr()),
            GetProcAddress(adv, b"GetNamedSecurityInfoW\0".as_ptr()),
            GetProcAddress(adv, b"SetEntriesInAclW\0".as_ptr()),
            GetProcAddress(adv, b"SetNamedSecurityInfoW\0".as_ptr()),
            GetProcAddress(k32, b"LocalFree\0".as_ptr()),
        ) else {
            if free_adv {
                FreeLibrary(adv);
            }
            return;
        };

        let conv_sid: ConvertSidFn = std::mem::transmute(p_conv);
        let get_sec: GetSecFn = std::mem::transmute(p_get);
        let set_entries: SetEntriesFn = std::mem::transmute(p_ent);
        let set_sec: SetSecFn = std::mem::transmute(p_set);
        let local_free: LocalFreeFn = std::mem::transmute(p_free);

        let path_w = tray::to_wide(&path.to_string_lossy());
        let mut old_dacl: *mut c_void = null_mut();
        let mut sd: *mut c_void = null_mut();
        const SE_FILE_OBJECT: i32 = 1;
        const DACL_SECURITY_INFORMATION: u32 = 4;
        const GRANT_ACCESS: i32 = 1;
        const FILE_GENERIC_READ_EXEC: u32 = 0x0012_00A9;
        const SUB_INHERIT: u32 = 3; // OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE

        if get_sec(
            path_w.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            &mut old_dacl,
            null_mut(),
            &mut sd,
        ) == 0
        {
            let mut sids = Vec::new();
            for s in ["S-1-15-2-1", "S-1-5-11"] {
                let sw = tray::to_wide(s);
                let mut sid: *mut c_void = null_mut();
                if conv_sid(sw.as_ptr(), &mut sid) != 0 && !sid.is_null() {
                    sids.push(sid);
                }
            }
            if !sids.is_empty() {
                let eas: Vec<ExplicitAccessW> = sids
                    .iter()
                    .map(|&sid| ExplicitAccessW {
                        access_permissions: FILE_GENERIC_READ_EXEC,
                        access_mode: GRANT_ACCESS,
                        inheritance: SUB_INHERIT,
                        trustee: TrusteeW {
                            multiple_trustee: null_mut(),
                            multiple_op: 0,
                            form: 0, // TRUSTEE_IS_SID
                            kind: 5, // TRUSTEE_IS_WELL_KNOWN_GROUP
                            name: sid.cast(),
                        },
                    })
                    .collect();
                let mut new_dacl: *mut c_void = null_mut();
                if set_entries(eas.len() as u32, eas.as_ptr(), old_dacl, &mut new_dacl) == 0
                    && !new_dacl.is_null()
                {
                    let _ = set_sec(
                        path_w.as_ptr(),
                        SE_FILE_OBJECT,
                        DACL_SECURITY_INFORMATION,
                        null_mut(),
                        null_mut(),
                        new_dacl,
                        null_mut(),
                    );
                    local_free(new_dacl);
                }
                for sid in sids {
                    local_free(sid);
                }
            }
            if !sd.is_null() {
                local_free(sd);
            }
        }
        if free_adv {
            FreeLibrary(adv);
        }
    }
}

fn ensure_tap_dll_on_disk() -> Option<PathBuf> {
    let bin_dir = logger::app_data_dir().join("bin");
    let _ = std::fs::create_dir_all(&bin_dir);
    grant_tap_rx_acl(&bin_dir);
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
    grant_tap_rx_acl(&target_path);
    Some(target_path)
}

const HELPER_CLASS_W: &[u16] = &[
    b'T' as u16, b't' as u16, b'y' as u16, b'W' as u16, b'a' as u16, b'l' as u16, b'l' as u16,
    b'T' as u16, b'a' as u16, b'p' as u16, b'W' as u16, b'n' as u16, b'd' as u16, b'_' as u16,
    b'v' as u16, b'4' as u16, 0,
];
const HELPER_TITLE_W: &[u16] = &[
    b'T' as u16, b't' as u16, b'y' as u16, b'W' as u16, b'a' as u16, b'l' as u16, b'l' as u16,
    b'T' as u16, b'a' as u16, b'p' as u16, b'M' as u16, b's' as u16, b'g' as u16, b'_' as u16,
    b'v' as u16, b'4' as u16, 0,
];

fn find_tap_helper_hwnd() -> HWND {
    unsafe { FindWindowExW(HWND_MESSAGE, 0, HELPER_CLASS_W.as_ptr(), HELPER_TITLE_W.as_ptr()) }
}

fn detach_legacy_tap_if_present() {
    unsafe {
        let mut detached = false;
        for &(cls_s, title_s) in LEGACY_HELPERS {
            let cls = tray::to_wide(cls_s);
            let title = tray::to_wide(title_s);
            let legacy = FindWindowExW(HWND_MESSAGE, 0, cls.as_ptr(), title.as_ptr());
            if legacy != 0 {
                logger::info(&format!(
                    "Found legacy taskbar TAP ({}) in explorer.exe; requesting detach",
                    cls_s
                ));
                PostMessageW(legacy, WM_TAP_DETACH, 0, 0);
                detached = true;
            }
        }
        if detached {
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
            let mut last_hr = E_NOT_SET;
            let mut attached_ok = false;

            for idx in 1..=128 {
                let ep = tray::to_wide(&format!("VisualDiagConnection{}", idx));
                let hr = init_fn(
                    ep.as_ptr(),
                    pid,
                    null(),
                    dll_w.as_ptr(),
                    &CLSID_TTYWALL_TAP,
                    null(),
                );
                last_hr = hr;
                if hr < 0 {
                    continue;
                }

                // Wait for detached AdviseVisualTreeChange thread to create helper_hwnd and discover shapes.
                let mut found_hwnd = 0;
                let mut shape_cnt = 0usize;
                for _ in 0..12 {
                    found_hwnd = find_tap_helper_hwnd();
                    if found_hwnd != 0 {
                        let mut res: usize = 0;
                        let ok = SendMessageTimeoutW(
                            found_hwnd,
                            WM_TAP_GET_SHAPE_COUNT,
                            0,
                            0,
                            SMTO_ABORTIFHUNG,
                            200,
                            &mut res,
                        );
                        if ok != 0 && res > 0 {
                            shape_cnt = res;
                            break;
                        }
                    }
                    std::thread::sleep(std::time::Duration::from_millis(35));
                }

                if found_hwnd != 0 && shape_cnt > 0 {
                    logger::info(&format!(
                        "Taskbar XAML TAP attached cleanly (ep={}, shapes={}, dll={})",
                        idx,
                        shape_cnt,
                        dll_path.display()
                    ));
                    let s = DESIRED_STYLE.load(Ordering::Acquire);
                    PostMessageW(found_hwnd, WM_TAP_APPLY_STYLE, s as usize, 0);
                    attached_ok = true;
                    break;
                } else if found_hwnd != 0 {
                    // Attached to a non-taskbar XAML island in explorer.exe (e.g. SnapAssist/Desktop); detach & keep scanning.
                    PostMessageW(found_hwnd, WM_TAP_DETACH, 0, 0);
                    std::thread::sleep(std::time::Duration::from_millis(60));
                }
            }

            if !attached_ok {
                logger::warn(&format!(
                    "Taskbar XAML TAP unavailable (last hr=0x{:08X}); using Win32 accent transparency",
                    last_hr as u32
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

    // Always apply SWCA policy so both Win10/ExplorerPatcher and Win11 DWM blur layers match.
    apply_swca_fallback(style);

    let tap_hwnd = find_tap_helper_hwnd();
    if tap_hwnd != 0 {
        unsafe {
            PostMessageW(tap_hwnd, WM_TAP_APPLY_STYLE, code as usize, 0);
        }
    } else if style != TaskbarStyle::Normal {
        ensure_tap_injected_async();
    }
}

/// Lightweight watchdog check: re-attaches the XAML TAP if Explorer restarted and also
/// maintains SWCA transparency when running on Win10 / ExplorerPatcher / StartAllBack.
pub fn ensure_taskbar_style_alive(style: TaskbarStyle) {
    if style == TaskbarStyle::Normal {
        return;
    }
    let code = style_code(style);
    DESIRED_STYLE.store(code, Ordering::Release);
    apply_swca_fallback(style);
    let tap_hwnd = find_tap_helper_hwnd();
    if tap_hwnd == 0 {
        write_style_hint(code);
        ensure_tap_injected_async();
    } else {
        unsafe {
            PostMessageW(tap_hwnd, WM_TAP_APPLY_STYLE, code as usize, 0);
        }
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
    }
    apply_swca_fallback(TaskbarStyle::Normal);
}
