//! In-process XAML Diagnostics TAP DLL ported from TranslucentTB (`ExplorerTAP`).
//! Runs inside `explorer.exe` via `InitializeXamlDiagnosticsEx` to replace the
//! Win11 `BackgroundFill` / `BackgroundStroke` `IShape::Fill` brushes and subclass
//! `Shell_TrayWnd` / `Shell_SecondaryTrayWnd` `WM_PAINT` with `BLACK_BRUSH`.

#![allow(non_snake_case)]

use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicUsize, Ordering};
use std::sync::Mutex;

use windows_sys::Win32::Foundation::{BOOL, HMODULE, HWND, LPARAM, LRESULT, RECT, TRUE, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BLACK_BRUSH, DCX_CACHE, DCX_WINDOW, FillRect, GetDCEx, GetStockObject, InvalidateRect,
    ReleaseDC,
};
use windows_sys::Win32::System::LibraryLoader::{
    DisableThreadLibraryCalls, GetModuleHandleW, GetProcAddress, LoadLibraryW,
};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, EnumWindows, GetClassNameW, GetClientRect,
    GetWindowThreadProcessId, HWND_MESSAGE, PostMessageW, RegisterClassExW, WM_APP,
    WM_DPICHANGED, WM_DWMCOLORIZATIONCOLORCHANGED, WM_ERASEBKGND, WM_NCDESTROY, WM_PAINT,
    WM_SETTINGCHANGE, WM_THEMECHANGED, WNDCLASSEXW,
};

const S_OK: i32 = 0;
const S_FALSE: i32 = 1;
const E_FAIL: i32 = -2147467259; // 0x80004005
const E_NOINTERFACE: i32 = -2147467262; // 0x80004002
const E_POINTER: i32 = -2147467261; // 0x80004003
const CLASS_E_NOAGGREGATION: i32 = -2147221232; // 0x80040110
const CLASS_E_CLASSNOTAVAILABLE: i32 = -2147221231; // 0x80040111

pub const WM_TAP_APPLY_STYLE: u32 = WM_APP + 42;
pub const WM_TAP_DETACH: u32 = WM_APP + 43;
pub const WM_TAP_GET_SHAPE_COUNT: u32 = WM_APP + 44;
const SUBCLASS_ID: usize = 0x5454_5957;
const HELPER_CLASS_NAME: &str = "TtyWallTapWnd_v4";
const HELPER_WINDOW_TITLE: &str = "TtyWallTapMsg_v4";

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Guid {
    pub data1: u32,
    pub data2: u16,
    pub data3: u16,
    pub data4: [u8; 8],
}

const fn guid(d1: u32, d2: u16, d3: u16, d4: [u8; 8]) -> Guid {
    Guid {
        data1: d1,
        data2: d2,
        data3: d3,
        data4: d4,
    }
}

const IID_IUNKNOWN: Guid = guid(0x00000000, 0x0000, 0x0000, [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46]);
const IID_ICLASS_FACTORY: Guid = guid(0x00000001, 0x0000, 0x0000, [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46]);
const IID_IOBJECT_WITH_SITE: Guid = guid(0xFC4801A3, 0x2BA9, 0x11CF, [0xA2, 0x29, 0x00, 0xAA, 0x00, 0x3D, 0x73, 0x52]);
const IID_IXAML_DIAGNOSTICS: Guid = guid(0x18C9E2B6, 0x3F43, 0x4116, [0x9F, 0x2B, 0xFF, 0x93, 0x5D, 0x77, 0x70, 0xD2]);
const IID_IVISUAL_TREE_SERVICE: Guid = guid(0xA593B11A, 0xD17F, 0x48BB, [0x8F, 0x66, 0x83, 0x91, 0x07, 0x31, 0xC8, 0xA5]);
const IID_IVISUAL_TREE_SERVICE_CALLBACK: Guid = guid(0xAA7A8931, 0x80E4, 0x4FEC, [0x8F, 0x3B, 0x55, 0x3F, 0x87, 0xB4, 0x96, 0x6E]);
const IID_IVISUAL_TREE_SERVICE_CALLBACK2: Guid = guid(0xBAD9EB88, 0xAE77, 0x4397, [0xB9, 0x48, 0x5F, 0xA2, 0xDB, 0x0A, 0x19, 0xEA]);

// Verified against C:\Windows\System32\WinMetadata\Windows.UI.Xaml.winmd:
const IID_ISHAPE: Guid = guid(0x786F2B75, 0x9AA0, 0x454D, [0xAE, 0x06, 0xA2, 0x46, 0x6E, 0x37, 0xC8, 0x32]);
const IID_ISOLID_COLOR_BRUSH: Guid = guid(0x9D850850, 0x66F3, 0x48DF, [0x9A, 0x8F, 0x82, 0x4B, 0xD5, 0xE0, 0x70, 0xAF]);
const IID_IBRUSH: Guid = guid(0x8806A321, 0x1E06, 0x422C, [0xA1, 0xCC, 0x01, 0x69, 0x65, 0x59, 0xE0, 0x21]);

// ttywall TAP COM CLSID v3 {7F3B2E91-4C8A-4D12-9A5E-6B1C8D2E3F42}
const CLSID_TTYWALL_TAP: Guid = guid(0x7F3B2E91, 0x4C8A, 0x4D12, [0x9A, 0x5E, 0x6B, 0x1C, 0x8D, 0x2E, 0x3F, 0x42]);

#[repr(C)]
struct SourceInfo {
    file_name: *const u16,
    line_number: u32,
    column_number: u32,
    char_position: u32,
    hash: *const u16,
}

#[repr(C)]
struct VisualElement {
    handle: u64,
    src_info: SourceInfo,
    elem_type: *const u16,
    name: *const u16,
    num_children: u32,
}

#[repr(C)]
struct ParentChildRelation {
    parent: u64,
    child: u64,
    child_index: u32,
}

struct TrackedShape {
    handle: u64,
    original_fill: usize, // AddRef'd IBrush* from initial get_Fill
    applied_style: i32,   // -1 = unapplied, 0 = Normal, 1 = Clear
}

struct TapState {
    xaml_diag: usize,
    vts: usize,
    helper_hwnd: HWND,
    parents: HashMap<u64, u64>,
    types: HashMap<u64, String>,
    tracked: Vec<TrackedShape>,
    subclassed_hwnds: Vec<HWND>,
}

impl TapState {
    fn new() -> Self {
        Self {
            xaml_diag: 0,
            vts: 0,
            helper_hwnd: 0,
            parents: HashMap::new(),
            types: HashMap::new(),
            tracked: Vec::new(),
            subclassed_hwnds: Vec::new(),
        }
    }
}

static OBJECT_COUNT: AtomicU32 = AtomicU32::new(0);
static CURRENT_STYLE: AtomicI32 = AtomicI32::new(0);
static LAST_APPLIED_STYLE: AtomicI32 = AtomicI32::new(-1);
static APPLY_PENDING: AtomicBool = AtomicBool::new(false);
static TAP_STATE: Mutex<Option<TapState>> = Mutex::new(None);

static FN_SYS_FREE_STRING: AtomicUsize = AtomicUsize::new(0);
static FN_DEF_SUBCLASS_PROC: AtomicUsize = AtomicUsize::new(0);
static FN_SET_WINDOW_SUBCLASS: AtomicUsize = AtomicUsize::new(0);
static FN_REMOVE_WINDOW_SUBCLASS: AtomicUsize = AtomicUsize::new(0);
static FN_WIN_CREATE_STRING: AtomicUsize = AtomicUsize::new(0);
static FN_WIN_DELETE_STRING: AtomicUsize = AtomicUsize::new(0);
static FN_RO_ACTIVATE_INSTANCE: AtomicUsize = AtomicUsize::new(0);

unsafe fn get_cached_proc(slot: &AtomicUsize, dll: &str, name: &[u8]) -> Option<*const c_void> {
    let cached = slot.load(Ordering::Acquire);
    if cached != 0 {
        return Some(cached as *const c_void);
    }
    let ptr = get_proc(dll, name)?;
    slot.store(ptr as usize, Ordering::Release);
    Some(ptr)
}

fn to_wide(s: &str) -> Vec<u16> {
    let mut v: Vec<u16> = s.encode_utf16().collect();
    v.push(0);
    v
}

#[inline]
const fn winrt_color(a: u8, r: u8, g: u8, b: u8) -> u32 {
    (a as u32) | ((r as u32) << 8) | ((g as u32) << 16) | ((b as u32) << 24)
}

unsafe fn read_wstr(ptr: *const u16) -> String {
    if ptr.is_null() {
        return String::new();
    }
    let mut len = 0usize;
    while len < 512 && *ptr.add(len) != 0 {
        len += 1;
    }
    String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len))
}

unsafe fn get_proc(dll: &str, name: &[u8]) -> Option<*const c_void> {
    let w = to_wide(dll);
    let mut hmod = GetModuleHandleW(w.as_ptr());
    if hmod == 0 {
        hmod = LoadLibraryW(w.as_ptr());
    }
    if hmod == 0 {
        return None;
    }
    GetProcAddress(hmod, name.as_ptr()).map(|f| f as *const c_void)
}

unsafe fn sys_free_string(bstr: *const u16) {
    if bstr.is_null() {
        return;
    }
    if let Some(p) = get_cached_proc(&FN_SYS_FREE_STRING, "oleaut32.dll", b"SysFreeString\0") {
        let f: unsafe extern "system" fn(*const u16) = std::mem::transmute(p);
        f(bstr);
    }
}

fn read_style_hint() -> i32 {
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        let p = std::path::PathBuf::from(local).join("ttywall").join("taskbar_style.txt");
        if let Ok(txt) = std::fs::read_to_string(p) {
            return match txt.trim() {
                "1" | "clear" => 1,
                _ => 0,
            };
        }
    }
    0
}

fn tap_log(msg: &str) {
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        let p = std::path::PathBuf::from(local).join("ttywall").join("tap.log");
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(p) {
            use std::io::Write;
            let _ = writeln!(f, "{}", msg);
        }
    }
}

// ---------- COM & WinRT helpers ----------

#[inline]
unsafe fn com_query_interface(obj: *mut c_void, iid: &Guid, out: *mut *mut c_void) -> i32 {
    if obj.is_null() || out.is_null() {
        return E_POINTER;
    }
    *out = null_mut();
    let vtbl = *(obj as *const *const usize);
    let qi: unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32 =
        std::mem::transmute(*vtbl.add(0));
    qi(obj, iid as *const Guid, out)
}

#[inline]
unsafe fn com_add_ref(obj: *mut c_void) -> u32 {
    if obj.is_null() {
        return 0;
    }
    let vtbl = *(obj as *const *const usize);
    let f: unsafe extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(*vtbl.add(1));
    f(obj)
}

#[inline]
unsafe fn com_release(obj: *mut c_void) -> u32 {
    if obj.is_null() {
        return 0;
    }
    let vtbl = *(obj as *const *const usize);
    let f: unsafe extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(*vtbl.add(2));
    f(obj)
}

#[inline]
unsafe fn xaml_diag_get_inspectable(
    diag: *mut c_void,
    handle: u64,
    out: *mut *mut c_void,
) -> i32 {
    let vtbl = *(diag as *const *const usize);
    let f: unsafe extern "system" fn(*mut c_void, u64, *mut *mut c_void) -> i32 =
        std::mem::transmute(*vtbl.add(6));
    f(diag, handle, out)
}

#[inline]
unsafe fn vts_advise(vts: *mut c_void, cb: *mut c_void) -> i32 {
    let vtbl = *(vts as *const *const usize);
    let f: unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32 =
        std::mem::transmute(*vtbl.add(3));
    f(vts, cb)
}

#[inline]
unsafe fn vts_unadvise(vts: *mut c_void, cb: *mut c_void) -> i32 {
    let vtbl = *(vts as *const *const usize);
    let f: unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32 =
        std::mem::transmute(*vtbl.add(4));
    f(vts, cb)
}

// IShape: get_Fill = slot 6, put_Fill = slot 7
#[inline]
unsafe fn shape_get_fill(shape: *mut c_void, out_brush: *mut *mut c_void) -> i32 {
    let vtbl = *(shape as *const *const usize);
    let f: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> i32 =
        std::mem::transmute(*vtbl.add(6));
    f(shape, out_brush)
}

#[inline]
unsafe fn shape_put_fill(shape: *mut c_void, brush: *mut c_void) -> i32 {
    let vtbl = *(shape as *const *const usize);
    let f: unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32 =
        std::mem::transmute(*vtbl.add(7));
    f(shape, brush)
}

unsafe fn activate_winrt_class(class_name: &str) -> *mut c_void {
    let Some(p_wcs) = get_cached_proc(&FN_WIN_CREATE_STRING, "combase.dll", b"WindowsCreateString\0") else {
        return null_mut();
    };
    let Some(p_wds) = get_cached_proc(&FN_WIN_DELETE_STRING, "combase.dll", b"WindowsDeleteString\0") else {
        return null_mut();
    };
    let Some(p_roa) = get_cached_proc(&FN_RO_ACTIVATE_INSTANCE, "combase.dll", b"RoActivateInstance\0") else {
        return null_mut();
    };

    let wcs: unsafe extern "system" fn(*const u16, u32, *mut usize) -> i32 =
        std::mem::transmute(p_wcs);
    let wds: unsafe extern "system" fn(usize) -> i32 = std::mem::transmute(p_wds);
    let roa: unsafe extern "system" fn(usize, *mut *mut c_void) -> i32 =
        std::mem::transmute(p_roa);

    let wide: Vec<u16> = class_name.encode_utf16().collect();
    let mut hs: usize = 0;
    if wcs(wide.as_ptr(), wide.len() as u32, &mut hs) < 0 || hs == 0 {
        return null_mut();
    }
    let mut inst: *mut c_void = null_mut();
    let hr = roa(hs, &mut inst);
    let _ = wds(hs);
    if hr < 0 {
        return null_mut();
    }
    inst
}

/// Creates a WinRT `Windows.UI.Xaml.Media.SolidColorBrush` with the given ABGR color.
unsafe fn create_solid_brush(color: u32) -> *mut c_void {
    let insp = activate_winrt_class("Windows.UI.Xaml.Media.SolidColorBrush");
    if insp.is_null() {
        return null_mut();
    }
    let mut scb: *mut c_void = null_mut();
    let hr = com_query_interface(insp, &IID_ISOLID_COLOR_BRUSH, &mut scb);
    if hr >= 0 && !scb.is_null() {
        let vtbl = *(scb as *const *const usize);
        let put_color: unsafe extern "system" fn(*mut c_void, u32) -> i32 =
            std::mem::transmute(*vtbl.add(7));
        let _ = put_color(scb, color);
        com_release(scb);
    }
    let mut brush: *mut c_void = null_mut();
    let _ = com_query_interface(insp, &IID_IBRUSH, &mut brush);
    com_release(insp);
    brush
}

// ---------- Shell_TrayWnd Subclassing (TranslucentTB WM_PAINT BLACK_BRUSH clear) ----------

type SubclassProc =
    unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM, usize, usize) -> LRESULT;

unsafe extern "system" fn taskbar_subclass_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => {
            if CURRENT_STYLE.load(Ordering::Acquire) != 0 {
                let mut rc: RECT = std::mem::zeroed();
                if GetClientRect(hwnd, &mut rc) != 0 {
                    FillRect(wparam as isize, &rc, GetStockObject(BLACK_BRUSH));
                }
                return 1;
            }
        }
        WM_PAINT => {
            if CURRENT_STYLE.load(Ordering::Acquire) != 0 {
                let mut rc: RECT = std::mem::zeroed();
                if GetClientRect(hwnd, &mut rc) != 0 {
                    let dc = GetDCEx(hwnd, 0, DCX_WINDOW | DCX_CACHE);
                    if dc != 0 {
                        FillRect(dc, &rc, GetStockObject(BLACK_BRUSH));
                        ReleaseDC(hwnd, dc);
                    }
                }
            }
        }
        WM_THEMECHANGED | WM_DWMCOLORIZATIONCOLORCHANGED | WM_SETTINGCHANGE | WM_DPICHANGED => {
            let cur = CURRENT_STYLE.load(Ordering::Acquire);
            if cur != 0 {
                let notify = if let Ok(mut guard) = TAP_STATE.lock() {
                    if let Some(st) = guard.as_mut() {
                        for item in &mut st.tracked {
                            item.applied_style = -1;
                        }
                        st.helper_hwnd
                    } else {
                        0
                    }
                } else {
                    0
                };
                LAST_APPLIED_STYLE.store(-1, Ordering::Release);
                if notify != 0 {
                    PostMessageW(notify, WM_TAP_APPLY_STYLE, cur as usize, 0);
                }
            }
        }
        WM_NCDESTROY => {
            if let Ok(mut guard) = TAP_STATE.lock() {
                if let Some(st) = guard.as_mut() {
                    st.subclassed_hwnds.retain(|&h| h != hwnd);
                }
            }
        }
        _ => {}
    }

    if let Some(p) = get_cached_proc(&FN_DEF_SUBCLASS_PROC, "comctl32.dll", b"DefSubclassProc\0") {
        let f: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT =
            std::mem::transmute(p);
        f(hwnd, msg, wparam, lparam)
    } else {
        0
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

unsafe fn ensure_taskbar_subclasses(refresh_paint: bool) {
    let cur_tid = GetCurrentThreadId();
    let mut hwnds: Vec<HWND> = Vec::new();
    EnumWindows(
        Some(enum_taskbars_proc),
        (&mut hwnds as *mut Vec<HWND>) as LPARAM,
    );

    let set_sub = get_cached_proc(&FN_SET_WINDOW_SUBCLASS, "comctl32.dll", b"SetWindowSubclass\0");
    for hwnd in hwnds {
        // SetWindowSubclass is only valid on windows owned by the calling thread.
        let win_tid = GetWindowThreadProcessId(hwnd, null_mut());
        if win_tid != cur_tid {
            continue;
        }
        let mut added = false;
        let need_add = TAP_STATE
            .lock()
            .ok()
            .and_then(|g| g.as_ref().map(|s| !s.subclassed_hwnds.contains(&hwnd)))
            .unwrap_or(false);
        if need_add {
            if let Some(p) = set_sub {
                let f: unsafe extern "system" fn(HWND, SubclassProc, usize, usize) -> i32 =
                    std::mem::transmute(p);
                if f(hwnd, taskbar_subclass_proc, SUBCLASS_ID, 0) != 0 {
                    added = true;
                    if let Ok(mut guard) = TAP_STATE.lock() {
                        if let Some(st) = guard.as_mut() {
                            st.subclassed_hwnds.push(hwnd);
                        }
                    }
                }
            }
        }
        if refresh_paint || added {
            InvalidateRect(hwnd, null(), 1);
        }
    }
}

unsafe fn remove_taskbar_subclasses() {
    let hwnds = TAP_STATE
        .lock()
        .ok()
        .and_then(|mut g| g.as_mut().map(|s| std::mem::take(&mut s.subclassed_hwnds)))
        .unwrap_or_default();

    let cur_tid = GetCurrentThreadId();
    let rem_sub = get_cached_proc(&FN_REMOVE_WINDOW_SUBCLASS, "comctl32.dll", b"RemoveWindowSubclass\0");
    for hwnd in hwnds {
        if GetWindowThreadProcessId(hwnd, null_mut()) == cur_tid {
            if let Some(p) = rem_sub {
                let f: unsafe extern "system" fn(HWND, SubclassProc, usize) -> i32 =
                    std::mem::transmute(p);
                let _ = f(hwnd, taskbar_subclass_proc, SUBCLASS_ID);
            }
        }
        InvalidateRect(hwnd, null(), 1);
    }
}

unsafe fn apply_brush_to_shape(
    diag: *mut c_void,
    item: &mut TrackedShape,
    clear_brush: *mut c_void,
    style: i32,
) -> bool {
    if diag.is_null() {
        return false;
    }
    if item.applied_style == style {
        return true;
    }
    let mut insp: *mut c_void = null_mut();
    if xaml_diag_get_inspectable(diag, item.handle, &mut insp) < 0 || insp.is_null() {
        return false;
    }
    let mut shape: *mut c_void = null_mut();
    let qi_hr = com_query_interface(insp, &IID_ISHAPE, &mut shape);
    if qi_hr >= 0 && !shape.is_null() {
        if item.original_fill == 0 {
            let mut orig: *mut c_void = null_mut();
            if shape_get_fill(shape, &mut orig) >= 0 && !orig.is_null() {
                item.original_fill = orig as usize;
            }
        }
        if style == 0 {
            if item.original_fill != 0 {
                let _ = shape_put_fill(shape, item.original_fill as *mut c_void);
            }
            item.applied_style = 0;
        } else if !clear_brush.is_null() {
            let _ = shape_put_fill(shape, clear_brush);
            item.applied_style = style;
        }
        com_release(shape);
    }
    com_release(insp);
    qi_hr >= 0
}

unsafe fn apply_style_on_ui_thread(style: i32) {
    APPLY_PENDING.store(false, Ordering::Release);
    let prev_style = LAST_APPLIED_STYLE.swap(style, Ordering::AcqRel);
    let style_changed = prev_style != style;

    let (diag, mut items, need_subclasses) = {
        let Ok(mut guard) = TAP_STATE.lock() else {
            return;
        };
        let Some(st) = guard.as_mut() else {
            return;
        };
        let any_dirty = st.tracked.iter().any(|x| x.applied_style != style);
        let need_sub = style_changed || st.subclassed_hwnds.is_empty();
        if !any_dirty && !need_sub {
            return;
        }
        let taken = if any_dirty {
            std::mem::take(&mut st.tracked)
        } else {
            Vec::new()
        };
        (st.xaml_diag as *mut c_void, taken, need_sub)
    };

    if need_subclasses {
        ensure_taskbar_subclasses(style_changed);
    }

    if diag.is_null() || items.is_empty() {
        return;
    }

    let clear_brush = if style != 0 {
        create_solid_brush(winrt_color(0, 0, 0, 0))
    } else {
        null_mut()
    };

    let mut kept = Vec::with_capacity(items.len());
    for mut item in items.drain(..) {
        if apply_brush_to_shape(diag, &mut item, clear_brush, style) {
            kept.push(item);
        } else if item.original_fill != 0 {
            com_release(item.original_fill as *mut c_void);
        }
    }

    if !clear_brush.is_null() {
        com_release(clear_brush);
    }

    if let Ok(mut guard) = TAP_STATE.lock() {
        if let Some(st) = guard.as_mut() {
            // Merge back preserving newly added shapes if any appeared reentrantly
            for k in kept {
                if !st.tracked.iter().any(|x| x.handle == k.handle) {
                    st.tracked.push(k);
                } else if k.original_fill != 0 {
                    com_release(k.original_fill as *mut c_void);
                }
            }
        }
    }
}

unsafe extern "system" fn helper_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_TAP_APPLY_STYLE => {
            let s = wparam as i32;
            CURRENT_STYLE.store(s, Ordering::Release);
            apply_style_on_ui_thread(s);
            0
        }
        WM_TAP_GET_SHAPE_COUNT => {
            TAP_STATE
                .lock()
                .ok()
                .and_then(|g| g.as_ref().map(|s| s.tracked.len() as isize))
                .unwrap_or(0)
        }
        WM_TAP_DETACH => {
            CURRENT_STYLE.store(0, Ordering::Release);
            apply_style_on_ui_thread(0);
            remove_taskbar_subclasses();
            cleanup_diagnostics();
            LAST_APPLIED_STYLE.store(-1, Ordering::Release);
            DestroyWindow(hwnd);
            0
        }
        WM_NCDESTROY => {
            if let Ok(mut guard) = TAP_STATE.lock() {
                if let Some(st) = guard.as_mut() {
                    if st.helper_hwnd == hwnd {
                        st.helper_hwnd = 0;
                    }
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn ensure_helper_window_on_ui_thread() {
    let already = TAP_STATE
        .lock()
        .ok()
        .and_then(|g| g.as_ref().map(|s| s.helper_hwnd))
        .unwrap_or(0);
    if already != 0 {
        return;
    }

    let cls = to_wide(HELPER_CLASS_NAME);
    let title = to_wide(HELPER_WINDOW_TITLE);
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: 0,
        lpfnWndProc: Some(helper_wnd_proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: 0,
        hIcon: 0,
        hCursor: 0,
        hbrBackground: 0,
        lpszMenuName: null(),
        lpszClassName: cls.as_ptr(),
        hIconSm: 0,
    };
    RegisterClassExW(&wc);

    let hwnd = CreateWindowExW(
        0,
        cls.as_ptr(),
        title.as_ptr(),
        0,
        0,
        0,
        0,
        0,
        HWND_MESSAGE,
        0,
        0,
        null(),
    );
    if hwnd != 0 {
        if let Ok(mut guard) = TAP_STATE.lock() {
            if let Some(st) = guard.as_mut() {
                st.helper_hwnd = hwnd;
            }
        }
    }
}

unsafe fn cleanup_diagnostics() {
    let (diag, vts, tracked) = {
        let Ok(mut guard) = TAP_STATE.lock() else {
            return;
        };
        let Some(mut st) = guard.take() else {
            return;
        };
        st.parents.clear();
        st.types.clear();
        (
            st.xaml_diag as *mut c_void,
            st.vts as *mut c_void,
            std::mem::take(&mut st.tracked),
        )
    };

    for t in tracked {
        if t.original_fill != 0 {
            com_release(t.original_fill as *mut c_void);
        }
    }
    if !vts.is_null() {
        let cb = std::ptr::addr_of_mut!(CALLBACK_OBJ).cast::<c_void>();
        let _ = vts_unadvise(vts, cb);
        com_release(vts);
    }
    if !diag.is_null() {
        com_release(diag);
    }
}

// ---------- IVisualTreeServiceCallback(2) singleton ----------

#[repr(C)]
struct CallbackVtbl {
    query_interface: unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    on_visual_tree_change:
        unsafe extern "system" fn(*mut c_void, *const ParentChildRelation, *const VisualElement, i32) -> i32,
    on_element_state_changed:
        unsafe extern "system" fn(*mut c_void, u64, i32, *const u16) -> i32,
}

#[repr(C)]
struct CallbackObj {
    vtbl: *const CallbackVtbl,
}

static CALLBACK_VTBL: CallbackVtbl = CallbackVtbl {
    query_interface: cb_query_interface,
    add_ref: cb_add_ref,
    release: cb_release,
    on_visual_tree_change: cb_on_visual_tree_change,
    on_element_state_changed: cb_on_element_state_changed,
};

static mut CALLBACK_OBJ: CallbackObj = CallbackObj {
    vtbl: &CALLBACK_VTBL,
};

unsafe extern "system" fn cb_query_interface(
    this: *mut c_void,
    riid: *const Guid,
    ppv: *mut *mut c_void,
) -> i32 {
    if ppv.is_null() {
        return E_POINTER;
    }
    *ppv = null_mut();
    if riid.is_null() {
        return E_NOINTERFACE;
    }
    let id = *riid;
    if id == IID_IUNKNOWN
        || id == IID_IVISUAL_TREE_SERVICE_CALLBACK
        || id == IID_IVISUAL_TREE_SERVICE_CALLBACK2
    {
        *ppv = this;
        cb_add_ref(this);
        return S_OK;
    }
    E_NOINTERFACE
}

unsafe extern "system" fn cb_add_ref(_this: *mut c_void) -> u32 {
    2
}

unsafe extern "system" fn cb_release(_this: *mut c_void) -> u32 {
    1
}

unsafe extern "system" fn cb_on_element_state_changed(
    _this: *mut c_void,
    _element: u64,
    _state: i32,
    _context: *const u16,
) -> i32 {
    S_OK
}

unsafe extern "system" fn cb_on_visual_tree_change(
    _this: *mut c_void,
    relation: *const ParentChildRelation,
    element: *const VisualElement,
    mutation_type: i32,
) -> i32 {
    if relation.is_null() || element.is_null() {
        return S_OK;
    }

    ensure_helper_window_on_ui_thread();

    let rel = &*relation;
    let el = &*element;

    let elem_type = read_wstr(el.elem_type);
    let elem_name = read_wstr(el.name);
    // Ownership of all BSTRs on VisualElement is transferred to OnVisualTreeChange.
    sys_free_string(el.src_info.file_name);
    sys_free_string(el.src_info.hash);
    sys_free_string(el.elem_type);
    sys_free_string(el.name);

    if mutation_type == 1 {
        let mut released_fill = 0usize;
        if let Ok(mut guard) = TAP_STATE.lock() {
            if let Some(st) = guard.as_mut() {
                st.parents.remove(&el.handle);
                st.types.remove(&el.handle);
                let mut i = 0;
                while i < st.tracked.len() {
                    if st.tracked[i].handle == el.handle {
                        let rem = st.tracked.remove(i);
                        released_fill = rem.original_fill;
                    } else {
                        i += 1;
                    }
                }
            }
        }
        if released_fill != 0 {
            com_release(released_fill as *mut c_void);
        }
        return S_OK;
    }

    let mut notify_hwnd: HWND = 0;

    if let Ok(mut guard) = TAP_STATE.lock() {
        if let Some(st) = guard.as_mut() {
            // Keep parent/type maps up to a generous cap and prune only non-taskbar leaves so
            // TaskbarFrame / TaskbarBackground ancestor links never disappear after heavy desktop activity.
            if st.parents.len() > 32768 {
                let keep_types = &st.types;
                st.parents.retain(|h, _| {
                    keep_types
                        .get(h)
                        .is_some_and(|t| t.contains("Taskbar") || t.contains("Rectangle"))
                });
            }
            if st.types.len() > 32768 {
                st.types.retain(|_, t| t.contains("Taskbar") || t.contains("Rectangle"));
            }
            if rel.parent != 0 {
                st.parents.insert(el.handle, rel.parent);
            }
            if !elem_type.is_empty() {
                st.types.insert(el.handle, elem_type.clone());
            }

            let is_bg_fill = elem_name == "BackgroundFill";
            let is_bg_stroke = elem_name == "BackgroundStroke";
            if (is_bg_fill || is_bg_stroke) && elem_type.contains("Rectangle") {
                let mut cur = rel.parent;
                let mut in_taskbar = false;
                for _ in 0..32 {
                    if cur == 0 {
                        break;
                    }
                    if let Some(t) = st.types.get(&cur) {
                        if t.contains("TaskbarBackground") || t.contains("TaskbarFrame") {
                            in_taskbar = true;
                            break;
                        }
                        if t.contains("Flyout") || t.contains("ToolTip") {
                            break;
                        }
                    }
                    cur = st.parents.get(&cur).copied().unwrap_or(0);
                }
                if in_taskbar && st.xaml_diag != 0 {
                    if !st.tracked.iter().any(|x| x.handle == el.handle) {
                        st.tracked.push(TrackedShape {
                            handle: el.handle,
                            original_fill: 0,
                            applied_style: -1,
                        });
                    }
                    notify_hwnd = st.helper_hwnd;
                }
            }
        }
    }

    // Defer brush mutation & subclassing out of OnVisualTreeChange to avoid re-entrant XAML deadlocks.
    if notify_hwnd != 0 && !APPLY_PENDING.swap(true, Ordering::AcqRel) {
        let cur_style = CURRENT_STYLE.load(Ordering::Acquire);
        if PostMessageW(notify_hwnd, WM_TAP_APPLY_STYLE, cur_style as usize, 0) == 0 {
            APPLY_PENDING.store(false, Ordering::Release);
        }
    }

    S_OK
}

// ---------- IObjectWithSite instance ----------

#[repr(C)]
struct TapVtbl {
    query_interface: unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    set_site: unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32,
    get_site: unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32,
}

#[repr(C)]
struct TapObject {
    vtbl: *const TapVtbl,
    refs: AtomicU32,
    site: *mut c_void,
}

static TAP_VTBL: TapVtbl = TapVtbl {
    query_interface: tap_query_interface,
    add_ref: tap_add_ref,
    release: tap_release,
    set_site: tap_set_site,
    get_site: tap_get_site,
};

unsafe extern "system" fn tap_query_interface(
    this: *mut c_void,
    riid: *const Guid,
    ppv: *mut *mut c_void,
) -> i32 {
    if ppv.is_null() {
        return E_POINTER;
    }
    *ppv = null_mut();
    if riid.is_null() {
        return E_NOINTERFACE;
    }
    let id = *riid;
    if id == IID_IUNKNOWN || id == IID_IOBJECT_WITH_SITE {
        *ppv = this;
        tap_add_ref(this);
        return S_OK;
    }
    E_NOINTERFACE
}

unsafe extern "system" fn tap_add_ref(this: *mut c_void) -> u32 {
    let obj = &*(this as *const TapObject);
    obj.refs.fetch_add(1, Ordering::Relaxed) + 1
}

unsafe extern "system" fn tap_release(this: *mut c_void) -> u32 {
    let obj = &mut *(this as *mut TapObject);
    let prev = obj.refs.fetch_sub(1, Ordering::Release);
    if prev == 1 {
        std::sync::atomic::fence(Ordering::Acquire);
        if !obj.site.is_null() {
            com_release(obj.site);
            obj.site = null_mut();
        }
        drop(Box::from_raw(this as *mut TapObject));
        OBJECT_COUNT.fetch_sub(1, Ordering::Relaxed);
        return 0;
    }
    prev - 1
}

unsafe extern "system" fn tap_set_site(this: *mut c_void, p_unk_site: *mut c_void) -> i32 {
    let obj = &mut *(this as *mut TapObject);
    if !obj.site.is_null() {
        com_release(obj.site);
        obj.site = null_mut();
    }

    if p_unk_site.is_null() {
        tap_log("tap_set_site(null) -> detaching");
        let helper = TAP_STATE
            .lock()
            .ok()
            .and_then(|g| g.as_ref().map(|s| s.helper_hwnd))
            .unwrap_or(0);
        if helper != 0 {
            PostMessageW(helper, WM_TAP_DETACH, 0, 0);
        }
        return S_OK;
    }
    tap_log("tap_set_site(site) v4 attached");

    com_add_ref(p_unk_site);
    obj.site = p_unk_site;

    let mut diag: *mut c_void = null_mut();
    let mut vts: *mut c_void = null_mut();
    if com_query_interface(p_unk_site, &IID_IXAML_DIAGNOSTICS, &mut diag) < 0 || diag.is_null() {
        tap_log("QI IID_IXamlDiagnostics failed");
        return E_FAIL;
    }
    if com_query_interface(p_unk_site, &IID_IVISUAL_TREE_SERVICE, &mut vts) < 0 || vts.is_null() {
        com_release(diag);
        tap_log("QI IID_IVisualTreeService failed");
        return E_FAIL;
    }

    // Clean up any previous diagnostics state before replacing it.
    cleanup_diagnostics();
    LAST_APPLIED_STYLE.store(-1, Ordering::Release);
    APPLY_PENDING.store(false, Ordering::Release);

    CURRENT_STYLE.store(read_style_hint(), Ordering::Release);
    if let Ok(mut guard) = TAP_STATE.lock() {
        let mut st = TapState::new();
        st.xaml_diag = diag as usize;
        st.vts = vts as usize;
        *guard = Some(st);
    }

    // Matching TranslucentTB: AdviseVisualTreeChange from a detached thread avoids hangs inside SetSite.
    let vts_addr = vts as usize;
    com_add_ref(vts);
    std::thread::spawn(move || {
        if let Some(p_co) = get_proc("ole32.dll", b"CoInitializeEx\0") {
            let f: unsafe extern "system" fn(*mut c_void, u32) -> i32 = std::mem::transmute(p_co);
            let _ = f(null_mut(), 0);
        }
        let vts_p = vts_addr as *mut c_void;
        let cb = std::ptr::addr_of_mut!(CALLBACK_OBJ).cast::<c_void>();
        let hr = vts_advise(vts_p, cb);
        tap_log(&format!("AdviseVisualTreeChange -> hr=0x{:08X}", hr as u32));
        com_release(vts_p);
    });

    S_OK
}

unsafe extern "system" fn tap_get_site(
    this: *mut c_void,
    riid: *const Guid,
    ppv: *mut *mut c_void,
) -> i32 {
    if ppv.is_null() {
        return E_POINTER;
    }
    *ppv = null_mut();
    let obj = &*(this as *const TapObject);
    if obj.site.is_null() {
        return E_FAIL;
    }
    com_query_interface(obj.site, &*riid, ppv)
}

// ---------- IClassFactory singleton ----------

#[repr(C)]
struct FactoryVtbl {
    query_interface: unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    create_instance: unsafe extern "system" fn(*mut c_void, *mut c_void, *const Guid, *mut *mut c_void) -> i32,
    lock_server: unsafe extern "system" fn(*mut c_void, i32) -> i32,
}

#[repr(C)]
struct FactoryObj {
    vtbl: *const FactoryVtbl,
}

static FACTORY_VTBL: FactoryVtbl = FactoryVtbl {
    query_interface: cf_query_interface,
    add_ref: cf_add_ref,
    release: cf_release,
    create_instance: cf_create_instance,
    lock_server: cf_lock_server,
};

static mut FACTORY_OBJ: FactoryObj = FactoryObj {
    vtbl: &FACTORY_VTBL,
};

unsafe extern "system" fn cf_query_interface(
    this: *mut c_void,
    riid: *const Guid,
    ppv: *mut *mut c_void,
) -> i32 {
    if ppv.is_null() {
        return E_POINTER;
    }
    *ppv = null_mut();
    if riid.is_null() {
        return E_NOINTERFACE;
    }
    let id = *riid;
    if id == IID_IUNKNOWN || id == IID_ICLASS_FACTORY {
        *ppv = this;
        cf_add_ref(this);
        return S_OK;
    }
    E_NOINTERFACE
}

unsafe extern "system" fn cf_add_ref(_this: *mut c_void) -> u32 {
    2
}

unsafe extern "system" fn cf_release(_this: *mut c_void) -> u32 {
    1
}

unsafe extern "system" fn cf_create_instance(
    _this: *mut c_void,
    p_unk_outer: *mut c_void,
    riid: *const Guid,
    ppv: *mut *mut c_void,
) -> i32 {
    if ppv.is_null() {
        return E_POINTER;
    }
    *ppv = null_mut();
    if !p_unk_outer.is_null() {
        return CLASS_E_NOAGGREGATION;
    }
    let raw = Box::into_raw(Box::new(TapObject {
        vtbl: &TAP_VTBL,
        refs: AtomicU32::new(1),
        site: null_mut(),
    }))
    .cast::<c_void>();
    OBJECT_COUNT.fetch_add(1, Ordering::Relaxed);
    let hr = tap_query_interface(raw, riid, ppv);
    tap_release(raw);
    hr
}

unsafe extern "system" fn cf_lock_server(_this: *mut c_void, _lock: i32) -> i32 {
    S_OK
}

// ---------- DLL Exports ----------

#[no_mangle]
pub unsafe extern "system" fn DllMain(inst: HMODULE, reason: u32, _reserved: *mut c_void) -> i32 {
    if reason == 1 {
        DisableThreadLibraryCalls(inst);
    }
    1
}

#[no_mangle]
pub unsafe extern "system" fn DllGetClassObject(
    rclsid: *const Guid,
    riid: *const Guid,
    ppv: *mut *mut c_void,
) -> i32 {
    if ppv.is_null() {
        return E_POINTER;
    }
    *ppv = null_mut();
    if rclsid.is_null() || *rclsid != CLSID_TTYWALL_TAP {
        return CLASS_E_CLASSNOTAVAILABLE;
    }
    let fptr = std::ptr::addr_of_mut!(FACTORY_OBJ).cast::<c_void>();
    cf_query_interface(fptr, riid, ppv)
}

#[no_mangle]
pub unsafe extern "system" fn DllCanUnloadNow() -> i32 {
    if OBJECT_COUNT.load(Ordering::Relaxed) == 0 {
        S_OK
    } else {
        S_FALSE
    }
}
