use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::mem::{size_of, zeroed};
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::time::Instant;

use windows_sys::Win32::Foundation::{HWND, RECT, SIZE};
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS,
    CreateCompatibleDC, CreateDIBSection, CreateFontW, DEFAULT_CHARSET, DIB_RGB_COLORS, DT_CENTER,
    DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_RIGHT, DT_SINGLELINE, DT_VCENTER, DeleteDC,
    DeleteObject, DrawTextW, GdiFlush, GetDC, GetTextExtentPoint32W, GetTextFaceW, HBITMAP, HDC,
    HFONT, HGDIOBJ, IntersectClipRect, ReleaseDC, SRCCOPY, SelectClipRgn, SelectObject, SetBkMode,
    SetTextColor, TRANSPARENT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::GetClientRect;

use crate::config::{Lang, SleepMode};
use crate::desktop::SecondMonitorMode;
use crate::presets::{self, PRESETS};
use crate::renderer::{DisplayMode, FontPreset, IslandContent, IslandSize, IslandStyle, IslandTheme};
use crate::taskbar_fx::TaskbarStyle;
use crate::terminal::{Cell, rgb};
use crate::tray;
use crate::updates::{CheckStatus, CURRENT_VERSION, InstallState, REPO_URL, UpdateSnapshot};

#[derive(Clone)]
pub enum PanelCommand {
    SelectTab(usize),
    SelectMonitorTab(usize),
    SelectScript(PathBuf),
    DeleteScript(PathBuf),
    ToggleLang,
    SetSecondMonitor(SecondMonitorMode),
    SetDisplayMode(DisplayMode),
    SetFontPreset(FontPreset),
    SetFpsCap(u32),
    AnimSpeedStep(f32),
    ToggleAudioReact,
    SetAutoRotate(u32),
    ImportMedia,
    SetMediaAscii(bool),
    SetMediaTint(Option<u32>),
    ToggleClockSeconds,
    ToggleClock12h,
    GlobeCityStep(i32),
    SetTaskbarStyle(TaskbarStyle),
    SetSleepMode(SleepMode),
    TogglePicker(u8),
    SetInk(usize, Option<u32>),
    SetBg(Option<u32>),
    SetDesk(Option<u32>),
    ToggleLyrics,
    LyricGlowStep(i32),
    SetLyricGlowColor(Option<u32>),
    ToggleDynamicIsland,
    ToggleIslandBass,
    ToggleIslandAutoHide,
    ToggleIslandSmart,
    SetIslandContent(IslandContent),
    SetIslandSize(IslandSize),
    SetIslandStyle(IslandStyle),
    SetIslandTheme(IslandTheme),
    LyricsNudge(f32),
    ToggleDesktopIcons,
    ResetSettings,
    TogglePause,
    Restart,
    ToggleAutostart,
    OpenFolder,
    OpenLog,
    CheckUpdates,
    InstallUpdate,
    OpenUrl(String),
    DismissUpdate(String),
    DismissNotice(String),
    MinimizeToTaskbar,
    Exit,
}

pub struct PanelView<'a> {
    pub lang: Lang,
    pub scripts: &'a [PathBuf],
    pub active0: Option<&'a Path>,
    pub active1: Option<&'a Path>,
    pub monitor_count: usize,
    pub second_mode: SecondMonitorMode,
    pub mode0: DisplayMode,
    pub mode1: DisplayMode,
    pub font0: FontPreset,
    pub font1: FontPreset,
    pub fps_cap: u32,
    pub anim_speed: f32,
    pub audio_react: bool,
    pub auto_rotate_mins: u32,
    pub clock_seconds: bool,
    pub clock_12h: bool,
    pub globe_city: u8,
    pub island_smart: bool,
    pub taskbar_style: TaskbarStyle,
    pub sleep_mode0: SleepMode,
    pub sleep_mode1: SleepMode,
    pub bg: Option<u32>,
    pub desk: Option<u32>,
    pub lyrics_on: bool,
    pub lyric_glow: u32,
    pub lyric_glow_color: Option<u32>,
    pub island0: bool,
    pub island1: bool,
    pub island_size0: IslandSize,
    pub island_size1: IslandSize,
    pub island_style0: IslandStyle,
    pub island_style1: IslandStyle,
    pub island_theme0: IslandTheme,
    pub island_theme1: IslandTheme,
    pub island_content0: IslandContent,
    pub island_content1: IslandContent,
    pub island_bass0: bool,
    pub island_bass1: bool,
    pub island_auto_hide0: bool,
    pub island_auto_hide1: bool,
    pub lyrics_offset: Option<f32>,
    pub hide_icons: bool,
    pub media_ascii: bool,
    pub media_tint: Option<u32>,
    pub paused: bool,
    pub autostart: bool,
    pub update: &'a UpdateSnapshot,
    pub dismissed_update: &'a str,
    pub dismissed_notice: &'a str,
}

struct HitRect {

    rect: RECT,
    key: u64,
    cmd: PanelCommand,
}

const TW: usize = 80;
const TH: usize = 45;
const THUMB_T: f32 = 6.0;

const FEATURED_BATS: &[(&str, &str, &str)] = &[
    ("canal_breeze.bat", "уютный канал и ива", "cozy canal & willow"),
    ("lofi_rain_room.bat", "лофай-комната в дождь", "lofi rain room"),
    ("flower.bat", "3d роза", "3d rose"),
];

const CANAL_THUMB: &[u8] = include_bytes!("../wallpapers/canal_breeze.rgb");
const LOFI_THUMB: &[u8] = include_bytes!("../wallpapers/lofi_rain_room.rgb");

fn is_featured_bat(p: &Path) -> bool {
    let Some(name) = p.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    FEATURED_BATS.iter().any(|(f, _, _)| f.eq_ignore_ascii_case(name))
}

fn featured_bat_path(scripts: &[PathBuf], file_name: &str) -> PathBuf {
    scripts
        .iter()
        .find(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.eq_ignore_ascii_case(file_name)))
        .cloned()
        .unwrap_or_else(|| crate::logger::app_data_dir().join("wallpapers").join(file_name))
}
const PICKER_INK: u8 = 0;
const PICKER_BG: u8 = 1;
const PICKER_DESK: u8 = 2;
const PICKER_LYRIC: u8 = 3;
const PICKER_MEDIA_TINT: u8 = 4;
pub const DEFAULT_DESK: u32 = 0x0A0C10;
pub const DEFAULT_LYRIC_GLOW: u32 = 0xFF_FF_FF;

const BG: u32 = rgb(16, 17, 20);
const SURFACE: u32 = rgb(24, 25, 29);
const HAIR: u32 = rgb(36, 38, 44);
const SEG_ON: u32 = rgb(48, 50, 57);
const HOVER_BG: u32 = rgb(29, 31, 36);
const TEXT: u32 = rgb(232, 233, 236);
const SOFT: u32 = rgb(176, 179, 186);
const MUTED: u32 = rgb(116, 119, 128);
const DANGER: u32 = rgb(236, 110, 110);

struct Fonts {
    dpi: u32,
    title: HFONT,
    tab: HFONT,
    body: HFONT,
    small: HFONT,
}

struct Picker {
    target: u8,
    preset: usize,
    hsv: (f32, f32, f32),
    sv_rc: RECT,
    hue_rc: RECT,
    drag: Option<u8>,
    synced: bool,
}

pub struct ControlPanel {
    hit_rects: Vec<HitRect>,
    pub selected_monitor_tab: usize,
    pub tab: usize,
    pub drag_bar_bottom: i32,
    pub caret_on: bool,
    s: f32,
    hover_key: Option<u64>,
    hover_a: f32,
    prev_key: Option<u64>,
    prev_a: f32,
    hover_preset: bool,
    tab_anim: f32,
    anims: HashMap<u64, (f32, f32)>,
    scroll: [f32; 2],
    scroll_anim: [f32; 2],
    max_scroll: [f32; 2],
    last_tick: Option<Instant>,
    live_t: f32,
    reset_armed: Option<Instant>,
    picker: Option<Picker>,
    thumbs: Vec<Option<Vec<u32>>>,
    thumb_size: (i32, i32),
    fonts: Option<Fonts>,
    mem_dc: HDC,
    mem_bmp: HBITMAP,
    old_bmp: HGDIOBJ,
    bits: *mut u32,
    clip: RECT,
    buf_w: i32,
    buf_h: i32,
}

fn key_of(a: &str, b: &str) -> u64 {
    let mut h = DefaultHasher::new();
    a.hash(&mut h);
    b.hash(&mut h);
    h.finish()
}

fn lerp_rgb(a: u32, b: u32, t: f32) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let ch = |s: u32| -> u32 {
        let x = ((a >> s) & 0xff) as f32;
        let y = ((b >> s) & 0xff) as f32;
        ((x + (y - x) * t).round() as u32) << s
    };
    ch(0) | ch(8) | ch(16)
}

fn packed_to_colorref(c: u32) -> u32 {
    let (r, g, b) = presets::unpack(c);
    rgb(r, g, b)
}

fn ease(cur: &mut f32, target: f32, dt: f32) -> bool {
    let d = target - *cur;
    if d.abs() < 0.002 {
        *cur = target;
        return false;
    }
    *cur += d * (1.0 - (-dt * 16.0).exp());
    true
}

fn hsv_to_rgb(h: f32, s: f32, v: f32) -> (u8, u8, u8) {
    let f = |n: f32| {
        let k = (n + h * 6.0) % 6.0;
        v - v * s * k.min(4.0 - k).clamp(0.0, 1.0)
    };
    let c = |x: f32| (x * 255.0).round().clamp(0.0, 255.0) as u8;
    (c(f(5.0)), c(f(3.0)), c(f(1.0)))
}

fn rgb_to_hsv(c: (u8, u8, u8)) -> (f32, f32, f32) {
    let (r, g, b) = (c.0 as f32 / 255.0, c.1 as f32 / 255.0, c.2 as f32 / 255.0);
    let max = r.max(g).max(b);
    let d = max - r.min(g).min(b);
    let h = if d == 0.0 {
        0.0
    } else if max == r {
        ((g - b) / d).rem_euclid(6.0) / 6.0
    } else if max == g {
        ((b - r) / d + 2.0) / 6.0
    } else {
        ((r - g) / d + 4.0) / 6.0
    };
    (h, if max == 0.0 { 0.0 } else { d / max }, max)
}

fn cell_rgb(c: &Cell) -> [f32; 3] {
    let k = match c.ch {
        ' ' => 0.0,
        '░' => 0.25,
        '▒' | '▀' | '▄' => 0.5,
        '▓' => 0.75,
        '█' => 1.0,
        '.' | '·' | ',' | '-' | ':' => 0.3,
        _ => 0.6,
    };
    let m = lerp_rgb(c.bg, c.fg, k);
    [(m & 0xff) as f32, ((m >> 8) & 0xff) as f32, ((m >> 16) & 0xff) as f32]
}

fn thumb_source(i: usize, t: f32) -> Vec<[f32; 3]> {
    let (cols, rows) = (TW * 2, TH);
    let mut cells = Vec::new();
    presets::fill(i, cols, rows, t, &mut cells);
    let mut px = Vec::with_capacity(TW * TH);
    for y in 0..TH {
        for x in 0..TW {
            let a = cell_rgb(&cells[y * cols + x * 2]);
            let b = cell_rgb(&cells[y * cols + x * 2 + 1]);
            px.push([(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5, (a[2] + b[2]) * 0.5]);
        }
    }
    px
}

fn rgb_thumb_source(raw: &[u8]) -> Vec<[f32; 3]> {
    let mut px = Vec::with_capacity(TW * TH);
    for i in 0..(TW * TH) {
        let o = i * 3;
        if o + 2 < raw.len() {
            px.push([raw[o] as f32, raw[o + 1] as f32, raw[o + 2] as f32]);
        } else {
            px.push([14.0, 15.0, 18.0]);
        }
    }
    px
}

fn featured_thumb_source(fi: usize, t: f32, animated: bool) -> Vec<[f32; 3]> {
    match FEATURED_BATS[fi].0 {
        "canal_breeze.bat" => {
            let mut px = rgb_thumb_source(CANAL_THUMB);
            if animated {
                for y in 38..TH {
                    let wave = (y as f32 * 1.15 - t * 2.8).sin() * 0.5 + 0.5;
                    for x in 0..TW {
                        let sh = ((x as f32 * 0.14 + t * 2.1).sin() * (y as f32 * 1.6 - t * 3.1).sin()).max(0.0);
                        let k = (sh * wave * 0.35).clamp(0.0, 0.35);
                        let p = &mut px[y * TW + x];
                        p[0] += (196.0 - p[0]) * k;
                        p[1] += (226.0 - p[1]) * k;
                        p[2] += (220.0 - p[2]) * k;
                    }
                }
            }
            px
        }
        "lofi_rain_room.bat" => {
            let mut px = rgb_thumb_source(LOFI_THUMB);
            if animated {
                for i in 0..14 {
                    let phase = (i as f32 * 0.17 + t * (0.65 + (i % 4) as f32 * 0.14)).fract();
                    let rx = (3.0 + ((i * 23) % 52) as f32 - phase * 6.0).round() as i32;
                    let ry = (4.0 + phase * 27.0).round() as i32;
                    for k in 0..2 {
                        let x = rx - k;
                        let y = ry + k;
                        if (2..56).contains(&x) && (4..31).contains(&y) {
                            let p = &mut px[y as usize * TW + x as usize];
                            if p[0] < 105.0 && p[2] < 120.0 {
                                p[0] += (204.0 - p[0]) * 0.65;
                                p[1] += (188.0 - p[1]) * 0.65;
                                p[2] += (224.0 - p[2]) * 0.65;
                            }
                        }
                    }
                }
                let beacon = 0.35 + 0.65 * (t * 3.14).sin().max(0.0);
                let b = &mut px[8 * TW + 14];
                b[0] += (255.0 - b[0]) * beacon;
                b[1] += (196.0 - b[1]) * beacon;
                b[2] += (132.0 - b[2]) * beacon;
            }
            px
        }
        _ => rose_thumb_source(t, animated),
    }
}

fn eval_rose_color(lum: f32) -> [f32; 3] {
    let lum = lum.clamp(0.02, 1.18);
    if lum < 0.30 {
        let u = lum / 0.30;
        [30.0 + 88.0 * u, 8.0 + 26.0 * u, 20.0 + 46.0 * u]
    } else if lum < 0.72 {
        let u = (lum - 0.30) / 0.42;
        [118.0 + 102.0 * u, 34.0 + 94.0 * u, 66.0 + 92.0 * u]
    } else {
        let u = (lum - 0.72) / 0.46;
        [220.0 + 35.0 * u, 128.0 + 120.0 * u, 158.0 + 94.0 * u]
    }
}

fn rose_hash3(a: i32, b: i32, c: i32) -> f32 {
    let v = (a as f32 * 12.9898 + b as f32 * 78.233 + c as f32 * 37.719).sin() * 43_758.545;
    v - v.floor()
}

fn rose_smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

fn rose_thumb_source(t: f32, animated: bool) -> Vec<[f32; 3]> {
    const SW: usize = TW * 2;
    const SH: usize = TH * 2;
    const SN: usize = 9;
    const WN: usize = 8;

    let mut sb = vec![[0.0f32; 3]; SW * SH];
    let mut zb = vec![-1e9f32; SW * SH];

    // Moody studio radial glow behind the bloom.
    for y in 0..SH {
        let dy = (y as f32 - SH as f32 * 0.52) / (SH as f32 * 0.6);
        for x in 0..SW {
            let dx = (x as f32 - SW as f32 * 0.50) / (SW as f32 * 0.48);
            let glow = (1.0 - (dx * dx + dy * dy)).clamp(0.0, 1.0).powf(2.0);
            sb[y * SW + x] = [9.0 + 18.0 * glow, 9.0 + 5.0 * glow, 13.0 + 12.0 * glow];
        }
    }

    let bloom = if animated {
        0.64 + 0.10 * (t * 1.1).sin()
    } else {
        0.66
    };
    let yaw = if animated { 2.68 + t * 0.65 } else { 2.68 };
    let cam_tilt = if animated { 0.88 + 0.06 * (t * 0.8).sin() } else { 0.89 };
    let roll = if animated { 0.05 * (t * 0.6).sin() } else { 0.02 };

    let (s_y, c_y) = yaw.sin_cos();
    let (s_t, c_t) = cam_tilt.sin_cos();
    let (s_r, c_r) = roll.sin_cos();

    let cx = SW as f32 * 0.50;
    let cy = SH as f32 * 0.46;
    let scale = SH as f32 * 0.35;
    let cam_dist = 4.4f32;

    let l_len = (0.32f32 * 0.32 + 0.54 * 0.54 + 0.78 * 0.78).sqrt();
    let (lx, ly, lz) = (-0.32 / l_len, 0.54 / l_len, 0.78 / l_len);

    // Subtle stem & calyx leaves below/behind the bloom for silhouette clarity.
    for sy_step in 0..24 {
        let f = sy_step as f32 / 23.0;
        let x0 = 0.03 * (f * 2.2).sin();
        let y0 = -0.22 - f * 0.58;
        let z0 = -0.02 * f;
        let x1 = x0 * c_y + z0 * s_y;
        let z1 = -x0 * s_y + z0 * c_y;
        let xr = x1 * c_r - y0 * s_r;
        let yr = x1 * s_r + y0 * c_r;
        let y2 = yr * c_t - z1 * s_t;
        let z2 = yr * s_t + z1 * c_t - 0.12;
        let persp = cam_dist / (cam_dist - z2);
        let px_c = cx + xr * persp * scale;
        let py_c = cy - y2 * persp * scale;
        let r_pix = (2.1 - f * 0.6).max(1.2);
        let rad = r_pix.ceil() as i32;
        for dy in -rad..=rad {
            for dx in -rad..=rad {
                let ix = px_c.round() as i32 + dx;
                let iy = py_c.round() as i32 + dy;
                if (0..SW as i32).contains(&ix) && (0..SH as i32).contains(&iy) && (dx * dx + dy * dy) as f32 <= r_pix * r_pix {
                    let idx = iy as usize * SW + ix as usize;
                    if z2 > zb[idx] {
                        zb[idx] = z2;
                        let shade = (1.0 - f * 0.35) * (0.75 - 0.25 * dx as f32 / r_pix);
                        sb[idx] = [26.0 * shade, 72.0 * shade, 40.0 * shade];
                    }
                }
            }
        }
    }

    const RING_CNT: [usize; 5] = [5, 6, 7, 6, 5];
    const RING_OFF: [f32; 5] = [0.20, 0.72, 0.15, 0.58, 0.05];
    const RING_LEN: [f32; 5] = [0.40, 0.56, 0.74, 0.92, 1.12];
    const RING_WID: [f32; 5] = [0.34, 0.48, 0.62, 0.78, 0.98];
    const RING_BASE_R: [f32; 5] = [0.02, 0.05, 0.09, 0.14, 0.18];
    const RING_BASE_Y: [f32; 5] = [-0.10, -0.14, -0.18, -0.22, -0.26];
    const RING_OPEN_A: [f32; 5] = [0.22, 0.50, 0.82, 1.14, 1.42];
    const RING_DELAY: [f32; 5] = [0.48, 0.36, 0.24, 0.12, 0.00];

    let mut vx = [0.0f32; SN * WN];
    let mut vy = [0.0f32; SN * WN];
    let mut vz = [0.0f32; SN * WN];
    let mut sx_arr = [0.0f32; SN * WN];
    let mut sy_arr = [0.0f32; SN * WN];
    let mut v_lum = [0.0f32; SN * WN];

    let mut s_vals = [0.0f32; SN];
    let mut s_prof = [0.0f32; SN];
    for i in 0..SN {
        let s = i as f32 / (SN - 1) as f32;
        s_vals[i] = s;
        let sp = (std::f32::consts::PI * s.powf(0.56)).sin();
        s_prof[i] = if sp > 0.0 { sp.powf(0.42) } else { 0.0 };
    }
    let mut w_vals = [0.0f32; WN];
    for i in 0..WN {
        w_vals[i] = -1.0 + 2.0 * i as f32 / (WN - 1) as f32;
    }

    let mut p_idx = 0i32;
    for rg in 0..5 {
        let cnt = RING_CNT[rg];
        let rf = rg as f32 / 4.0;
        let dly = RING_DELAY[rg];
        let pb = rose_smooth((bloom - dly) / (1.0 - dly));
        let (sin_o, cos_o) = RING_OPEN_A[rg].sin_cos();
        let curl_fac = 0.10 + 0.48 * pb * rf.powf(0.75);

        for k in 0..cnt {
            p_idx += 1;
            let phi = RING_OFF[rg] + k as f32 * (std::f32::consts::TAU / cnt as f32) + (rose_hash3(rg as i32, k as i32, 1) - 0.5) * 0.10;
            let jit = (rose_hash3(rg as i32, k as i32, 2) - 0.5) * 0.07;
            let (s_phi, c_phi) = phi.sin_cos();

            let p_len = RING_LEN[rg] * (1.0 + jit);
            let p_wid = RING_WID[rg] * (1.0 + jit * 0.6);
            let r_base = RING_BASE_R[rg] * (0.45 + 0.55 * pb);
            let y_base = RING_BASE_Y[rg];
            let p_tint = jit * 0.8;

            for is_i in 0..SN {
                let s = s_vals[is_i];
                let s2 = s * s;
                let s3 = s2 * s;
                let bud_r = r_base + p_len * (0.42 * (s * 2.25).sin() * (0.50 + 0.50 * rf));
                let bud_y = y_base + p_len * (0.86 * s.powf(0.84));
                let curl = curl_fac * s3;
                let open_r = r_base + p_len * (s * sin_o + curl * 0.52);
                let open_y = y_base + p_len * (s * cos_o - curl * 0.44);
                let sp_r = bud_r * (1.0 - pb) + open_r * pb;
                let sp_y = bud_y * (1.0 - pb) + open_y * pb;
                let half_w = p_wid * (0.52 + 0.48 * pb) * s_prof[is_i] * 0.55;
                let cup_d = half_w * (0.42 * (1.0 - pb) + 0.26 * pb * (1.0 - 0.58 * s2));
                let edge_l = half_w * 0.11 * (1.0 - 0.80 * s) * pb;

                for iw_i in 0..WN {
                    let w = w_vals[iw_i];
                    let ww = w * w;
                    let tan_c = w * half_w;
                    let ruffle = 0.022 * (w * std::f32::consts::PI + p_idx as f32 * 1.4).sin() * s2 * pb;
                    let rad_c = sp_r - cup_d * ww + ruffle;
                    let up_c = sp_y + edge_l * ww - 0.045 * half_w * ww * s2 * pb * rf;

                    let x0 = rad_c * c_phi - tan_c * s_phi;
                    let z0 = rad_c * s_phi + tan_c * c_phi;
                    let y0 = up_c;

                    let x1 = x0 * c_y + z0 * s_y;
                    let z1 = -x0 * s_y + z0 * c_y;
                    let xr = x1 * c_r - y0 * s_r;
                    let yr = x1 * s_r + y0 * c_r;
                    let y2 = yr * c_t - z1 * s_t;
                    let z2 = yr * s_t + z1 * c_t;

                    let vi = is_i * WN + iw_i;
                    vx[vi] = xr;
                    vy[vi] = y2;
                    vz[vi] = z2;
                    let persp = cam_dist / (cam_dist - z2);
                    sx_arr[vi] = cx + xr * persp * scale;
                    sy_arr[vi] = cy - y2 * persp * scale;
                }
            }

            for is_i in 0..SN {
                let s = s_vals[is_i];
                let base_ao = 0.10 + 0.78 * s.powf(0.85);
                let layer_ao = 0.34 + 0.62 * rf.powf(0.55);
                let tip_lip = s.powf(3.8) * 0.16;
                let ip = is_i.saturating_sub(1);
                let inxt = (is_i + 1).min(SN - 1);

                for iw_i in 0..WN {
                    let iwp = iw_i.saturating_sub(1);
                    let iwn = (iw_i + 1).min(WN - 1);
                    let vi = is_i * WN + iw_i;

                    let (vs0, vs1) = (ip * WN + iw_i, inxt * WN + iw_i);
                    let (vw0, vw1) = (is_i * WN + iwp, is_i * WN + iwn);

                    let (ux, uy, uz) = (vx[vs1] - vx[vs0], vy[vs1] - vy[vs0], vz[vs1] - vz[vs0]);
                    let (wx, wy, wz) = (vx[vw1] - vx[vw0], vy[vw1] - vy[vw0], vz[vw1] - vz[vw0]);
                    let (mut nx, mut ny, mut nz) = (uy * wz - uz * wy, uz * wx - ux * wz, ux * wy - uy * wx);
                    let n_len = (nx * nx + ny * ny + nz * nz).sqrt() + 1e-6;
                    nx /= n_len;
                    ny /= n_len;
                    nz /= n_len;
                    if nz < 0.0 {
                        nx = -nx;
                        ny = -ny;
                        nz = -nz;
                    }
                    let diff = (nx * lx + ny * ly + nz * lz).max(0.0);
                    let rim = (1.0 - nz).max(0.0).powf(2.1) * 0.28 * (0.28 + 0.72 * s);
                    let w_cur = w_vals[iw_i];
                    v_lum[vi] = base_ao * layer_ao * (0.16 + 0.70 * diff) + rim + tip_lip * (1.0 - 0.25 * w_cur * w_cur) + p_tint;
                }
            }

            let mut raster_tri = |i0: usize, i1: usize, i2: usize| {
                let (x0, y0, z0, l0) = (sx_arr[i0], sy_arr[i0], vz[i0], v_lum[i0]);
                let (x1, y1, z1, l1) = (sx_arr[i1], sy_arr[i1], vz[i1], v_lum[i1]);
                let (x2, y2, z2, l2) = (sx_arr[i2], sy_arr[i2], vz[i2], v_lum[i2]);
                let area = (x1 - x0) * (y2 - y0) - (x2 - x0) * (y1 - y0);
                if area.abs() < 0.04 {
                    return;
                }
                let min_x = x0.min(x1).min(x2).floor().max(0.0) as usize;
                let max_x = (x0.max(x1).max(x2).ceil() as usize).min(SW - 1);
                let min_y = y0.min(y1).min(y2).floor().max(0.0) as usize;
                let max_y = (y0.max(y1).max(y2).ceil() as usize).min(SH - 1);
                if min_x > max_x || min_y > max_y {
                    return;
                }
                let inv_area = 1.0 / area;
                for py in min_y..=max_y {
                    let fy = py as f32 + 0.5;
                    let row_off = py * SW;
                    for px_i in min_x..=max_x {
                        let fx = px_i as f32 + 0.5;
                        let w0 = ((x1 - fx) * (y2 - fy) - (x2 - fx) * (y1 - fy)) * inv_area;
                        if w0 < -0.02 {
                            continue;
                        }
                        let w1 = ((x2 - fx) * (y0 - fy) - (x0 - fx) * (y2 - fy)) * inv_area;
                        if w1 < -0.02 {
                            continue;
                        }
                        let w2 = 1.0 - w0 - w1;
                        if w2 < -0.02 {
                            continue;
                        }
                        let z = w0 * z0 + w1 * z1 + w2 * z2;
                        let idx = row_off + px_i;
                        if z > zb[idx] {
                            zb[idx] = z;
                            let lum = w0 * l0 + w1 * l1 + w2 * l2;
                            sb[idx] = eval_rose_color(lum);
                        }
                    }
                }
            };

            for is_i in 0..SN - 1 {
                for iw_i in 0..WN - 1 {
                    let i00 = is_i * WN + iw_i;
                    let i10 = (is_i + 1) * WN + iw_i;
                    let i01 = is_i * WN + (iw_i + 1);
                    let i11 = (is_i + 1) * WN + (iw_i + 1);
                    raster_tri(i00, i10, i11);
                    raster_tri(i00, i11, i01);
                }
            }
        }
    }

    // Soft floating rose ember motes drifting in the studio frame.
    let n_motes = if animated { 18 } else { 10 };
    for mi in 0..n_motes {
        let phase = if animated {
            (t * (0.28 + 0.14 * rose_hash3(mi, 1, 9)) + rose_hash3(mi, 2, 7)).fract()
        } else {
            rose_hash3(mi, 3, 5)
        };
        let mx = cx + (rose_hash3(mi, 4, 11) - 0.15) * (SW as f32 * 0.45) + phase * (SW as f32 * 0.28);
        let my = cy + (rose_hash3(mi, 5, 13) - 0.5) * (SH as f32 * 0.65) - phase * 6.0;
        let ix = mx.round() as i32;
        let iy = my.round() as i32;
        if (1..(SW as i32 - 1)).contains(&ix) && (1..(SH as i32 - 1)).contains(&iy) {
            let fade = if animated { (phase * std::f32::consts::PI).sin() } else { 0.65 };
            let c = [245.0 * fade, 130.0 * fade, 185.0 * fade];
            let p = &mut sb[iy as usize * SW + ix as usize];
            p[0] = (p[0] + c[0] * 0.7).min(255.0);
            p[1] = (p[1] + c[1] * 0.7).min(255.0);
            p[2] = (p[2] + c[2] * 0.7).min(255.0);
        }
    }

    // 2x2 downsample SSAA buffer -> TW x TH thumbnail grid.
    let mut out = Vec::with_capacity(TW * TH);
    for y in 0..TH {
        let sy0 = y * 2;
        let sy1 = sy0 + 1;
        for x in 0..TW {
            let sx0 = x * 2;
            let sx1 = sx0 + 1;
            let a = sb[sy0 * SW + sx0];
            let b = sb[sy0 * SW + sx1];
            let c = sb[sy1 * SW + sx0];
            let d = sb[sy1 * SW + sx1];
            out.push([
                (a[0] + b[0] + c[0] + d[0]) * 0.25,
                (a[1] + b[1] + c[1] + d[1]) * 0.25,
                (a[2] + b[2] + c[2] + d[2]) * 0.25,
            ]);
        }
    }
    out
}

fn upscale(src: &[[f32; 3]], w: i32, h: i32, radius: f32) -> Vec<u32> {
    let mut out = Vec::with_capacity((w * h) as usize);
    let rc = RECT { left: 0, top: 0, right: w, bottom: h };
    let bg = [(BG & 0xff) as f32, ((BG >> 8) & 0xff) as f32, ((BG >> 16) & 0xff) as f32];
    for y in 0..h {
        let fy = ((y as f32 + 0.5) * TH as f32 / h as f32 - 0.5).clamp(0.0, (TH - 1) as f32);
        let (y0, ty) = (fy.floor() as usize, fy.fract());
        let y1 = (y0 + 1).min(TH - 1);
        for x in 0..w {
            let fx = ((x as f32 + 0.5) * TW as f32 / w as f32 - 0.5).clamp(0.0, (TW - 1) as f32);
            let (x0, tx) = (fx.floor() as usize, fx.fract());
            let x1 = (x0 + 1).min(TW - 1);
            let cov = (0.5 - rounded_sdf(x as f32 + 0.5, y as f32 + 0.5, &rc, radius)).clamp(0.0, 1.0);
            let mut p = [0u32; 3];
            for k in 0..3 {
                let top = src[y0 * TW + x0][k] * (1.0 - tx) + src[y0 * TW + x1][k] * tx;
                let bot = src[y1 * TW + x0][k] * (1.0 - tx) + src[y1 * TW + x1][k] * tx;
                let v = top * (1.0 - ty) + bot * ty;
                p[k] = (bg[k] + (v - bg[k]) * cov).round() as u32;
            }
            out.push((p[0] << 16) | (p[1] << 8) | p[2]);
        }
    }
    out
}

fn intersect(a: &RECT, b: &RECT) -> Option<RECT> {
    let r = RECT {
        left: a.left.max(b.left),
        top: a.top.max(b.top),
        right: a.right.min(b.right),
        bottom: a.bottom.min(b.bottom),
    };
    (r.left < r.right && r.top < r.bottom).then_some(r)
}

fn contains(rc: &RECT, x: i32, y: i32) -> bool {
    x >= rc.left && x < rc.right && y >= rc.top && y < rc.bottom
}

fn rounded_sdf(x: f32, y: f32, rc: &RECT, r: f32) -> f32 {
    let (cx, cy) = ((rc.left + rc.right) as f32 * 0.5, (rc.top + rc.bottom) as f32 * 0.5);
    let (hw, hh) = ((rc.right - rc.left) as f32 * 0.5, (rc.bottom - rc.top) as f32 * 0.5);
    let r = r.min(hw).min(hh);
    let qx = (x - cx).abs() - (hw - r);
    let qy = (y - cy).abs() - (hh - r);
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
}

fn seg_dist(x: f32, y: f32, a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let t = (((x - a.0) * dx + (y - a.1) * dy) / (dx * dx + dy * dy).max(1e-6)).clamp(0.0, 1.0);
    (x - a.0 - dx * t).hypot(y - a.1 - dy * t)
}

unsafe fn text(dc: HDC, rc: RECT, s: &str, color: u32, font: HFONT, flags: u32) {
    SelectObject(dc, font);
    SetTextColor(dc, color);
    let mut r = rc;
    let mut w = tray::to_wide(s);
    DrawTextW(dc, w.as_mut_ptr(), (w.len() - 1) as i32, &mut r, flags | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX);
}

unsafe fn text_width(dc: HDC, s: &str, font: HFONT) -> i32 {
    SelectObject(dc, font);
    let w = tray::to_wide(s);
    let mut sz: SIZE = zeroed();
    GetTextExtentPoint32W(dc, w.as_ptr(), (w.len() - 1) as i32, &mut sz);
    sz.cx
}

pub(crate) const UI_MONO_FACES: [&str; 2] = ["Cascadia Mono", "Consolas"];

pub(crate) fn make_font(faces: &[&str], px: i32, weight: i32) -> HFONT {
    unsafe {
        let screen = GetDC(0);
        for (i, face) in faces.iter().enumerate() {
            let w = tray::to_wide(face);
            let f = CreateFontW(
                -px, 0, 0, 0, weight, 0, 0, 0,
                DEFAULT_CHARSET as u32, 0, CLIP_DEFAULT_PRECIS as u32, CLEARTYPE_QUALITY as u32, 0,
                w.as_ptr(),
            );
            let old = SelectObject(screen, f);
            let mut got = [0u16; 64];
            let n = GetTextFaceW(screen, got.len() as i32, got.as_mut_ptr()).max(1) as usize - 1;
            SelectObject(screen, old);
            if i + 1 == faces.len() || String::from_utf16_lossy(&got[..n]).eq_ignore_ascii_case(face) {
                ReleaseDC(0, screen);
                return f;
            }
            DeleteObject(f);
        }
        ReleaseDC(0, screen);
        0
    }
}

impl ControlPanel {
    pub fn new() -> Self {
        Self {
            hit_rects: Vec::new(),
            selected_monitor_tab: 0,
            tab: 0,
            drag_bar_bottom: 56,
            caret_on: true,
            s: 1.0,
            hover_key: None,
            hover_a: 0.0,
            prev_key: None,
            prev_a: 0.0,
            hover_preset: false,
            tab_anim: 0.0,
            anims: HashMap::new(),
            scroll: [0.0; 2],
            scroll_anim: [0.0; 2],
            max_scroll: [0.0; 2],
            last_tick: None,
            live_t: THUMB_T,
            reset_armed: None,
            picker: None,
            thumbs: Vec::new(),
            thumb_size: (0, 0),
            fonts: None,
            mem_dc: 0,
            mem_bmp: 0,
            old_bmp: 0,
            bits: null_mut(),
            clip: RECT { left: 0, top: 0, right: 0, bottom: 0 },
            buf_w: 0,
            buf_h: 0,
        }
    }

    fn px(&self, v: i32) -> i32 {
        ((v as f32) * self.s).round() as i32
    }

    fn pxf(&self, v: f32) -> f32 {
        v * self.s
    }

    pub fn hit_test(&self, x: i32, y: i32) -> Option<usize> {
        self.hit_rects.iter().position(|h| contains(&h.rect, x, y))
    }

    pub fn command_at(&self, idx: usize) -> Option<PanelCommand> {
        self.hit_rects.get(idx).map(|h| h.cmd.clone())
    }

    pub fn set_hover_at(&mut self, x: i32, y: i32) -> bool {
        let next = self.hit_test(x, y).map(|i| self.hit_rects[i].key);
        if next == self.hover_key {
            return false;
        }
        self.prev_key = self.hover_key;
        self.prev_a = self.hover_a;
        self.hover_key = next;
        self.hover_a = 0.0;
        self.live_t = THUMB_T;
        true
    }

    pub fn select_tab(&mut self, tab: usize) {
        self.tab = tab.min(1);
        self.hover_key = None;
        self.prev_key = None;
    }

    pub fn scroll_by(&mut self, delta: f32) {
        let t = self.tab;
        self.scroll[t] = (self.scroll[t] + delta).clamp(0.0, self.max_scroll[t]);
    }

    pub fn clear_thumbs(&mut self) {

        self.thumbs.clear();
    }

    pub fn clear_thumb(&mut self, i: usize) {
        let slot = if i < 5 { i } else { i + FEATURED_BATS.len() };
        if let Some(t) = self.thumbs.get_mut(slot) {
            *t = None;
        }
    }

    pub fn toggle_picker(&mut self, target: u8) {
        if self.picker.as_ref().is_some_and(|p| p.target == target) {
            self.picker = None;
        } else {
            let zero = RECT { left: 0, top: 0, right: 0, bottom: 0 };
            self.picker = Some(Picker { target, preset: usize::MAX, hsv: (0.0, 0.0, 1.0), sv_rc: zero, hue_rc: zero, drag: None, synced: false });
        }
    }

    pub fn resync_picker(&mut self) {
        if let Some(p) = self.picker.as_mut() {
            p.synced = false;
        }
    }

    pub fn dragging(&self) -> bool {
        self.picker.as_ref().is_some_and(|p| p.drag.is_some())
    }

    fn picker_color(&mut self, x: i32, y: i32) -> Option<PanelCommand> {
        let p = self.picker.as_mut()?;
        match p.drag? {
            0 => {
                let r = p.sv_rc;
                p.hsv.1 = ((x - r.left) as f32 / (r.right - r.left).max(1) as f32).clamp(0.0, 1.0);
                p.hsv.2 = 1.0 - ((y - r.top) as f32 / (r.bottom - r.top).max(1) as f32).clamp(0.0, 1.0);
            }
            _ => {
                let r = p.hue_rc;
                p.hsv.0 = ((x - r.left) as f32 / (r.right - r.left).max(1) as f32).clamp(0.0, 0.999);
            }
        }
        let c = presets::pack(hsv_to_rgb(p.hsv.0, p.hsv.1, p.hsv.2));
        Some(match p.target {
            PICKER_BG => PanelCommand::SetBg(Some(c)),
            PICKER_DESK => PanelCommand::SetDesk(Some(c)),
            PICKER_LYRIC => PanelCommand::SetLyricGlowColor(Some(c)),
            PICKER_MEDIA_TINT => PanelCommand::SetMediaTint(Some(c)),
            _ => PanelCommand::SetInk(p.preset, Some(c)),
        })
    }

    pub fn pointer_down(&mut self, x: i32, y: i32) -> Option<PanelCommand> {
        let p = self.picker.as_mut()?;
        if p.target == PICKER_INK && p.preset == usize::MAX {
            return None;
        }
        p.drag = if contains(&p.sv_rc, x, y) {
            Some(0)
        } else if contains(&p.hue_rc, x, y) {
            Some(1)
        } else {
            return None;
        };
        self.picker_color(x, y)
    }

    pub fn pointer_move(&mut self, x: i32, y: i32) -> Option<PanelCommand> {
        self.picker_color(x, y)
    }

    pub fn pointer_up(&mut self) -> bool {
        self.picker.as_mut().and_then(|p| p.drag.take()).is_some()
    }

    pub fn confirm_reset(&mut self) -> bool {
        if self.reset_armed.is_some_and(|t| t.elapsed().as_secs_f32() < 3.0) {
            self.reset_armed = None;
            true
        } else {
            self.reset_armed = Some(Instant::now());
            false
        }
    }

    pub fn tick(&mut self) -> bool {
        let now = Instant::now();
        let dt = self.last_tick.map_or(1.0 / 144.0, |p| now.duration_since(p).as_secs_f32().min(0.05));
        self.last_tick = Some(now);
        let mut busy = false;
        busy |= ease(&mut self.hover_a, if self.hover_key.is_some() { 1.0 } else { 0.0 }, dt);
        busy |= ease(&mut self.prev_a, 0.0, dt);
        busy |= ease(&mut self.tab_anim, self.tab as f32, dt);
        for t in 0..2 {
            busy |= ease(&mut self.scroll_anim[t], self.scroll[t], dt);
        }
        for (cur, target) in self.anims.values_mut() {
            busy |= ease(cur, *target, dt);
        }
        if self.hover_preset {
            self.live_t += dt;
            busy = true;
        }
        if let Some(t) = self.reset_armed {
            busy = true;
            if t.elapsed().as_secs_f32() >= 3.0 {
                self.reset_armed = None;
            }
        }
        if !busy {
            self.last_tick = None;
        }
        busy
    }

    fn hover_amount(&self, key: u64) -> f32 {
        if self.hover_key == Some(key) {
            self.hover_a
        } else if self.prev_key == Some(key) {
            self.prev_a
        } else {
            0.0
        }
    }

    fn anim(&mut self, key: u64, target: f32) -> f32 {
        let e = self.anims.entry(key).or_insert((target, target));
        e.1 = target;
        e.0
    }

    fn hit(&mut self, rect: RECT, key: u64, cmd: PanelCommand) {
        if let Some(r) = intersect(&rect, &self.clip) {
            self.hit_rects.push(HitRect { rect: r, key, cmd });
        }
    }

    fn shade(&mut self, bbox: RECT, color: u32, sdf: impl Fn(f32, f32) -> f32) {
        let Some(r) = intersect(&bbox, &self.clip) else {
            return;
        };
        unsafe { GdiFlush() };
        let (cr, cg, cb) = ((color & 0xff) as f32, ((color >> 8) & 0xff) as f32, ((color >> 16) & 0xff) as f32);
        let w = self.buf_w;
        for y in r.top..r.bottom {
            for x in r.left..r.right {
                let cov = (0.5 - sdf(x as f32 + 0.5, y as f32 + 0.5)).clamp(0.0, 1.0);
                if cov <= 0.0 {
                    continue;
                }
                let p = unsafe { &mut *self.bits.add((y * w + x) as usize) };
                if cov >= 1.0 {
                    *p = ((cr as u32) << 16) | ((cg as u32) << 8) | cb as u32;
                    continue;
                }
                let (dr, dg, db) = (((*p >> 16) & 0xff) as f32, ((*p >> 8) & 0xff) as f32, (*p & 0xff) as f32);
                let mixc = |d: f32, c: f32| (d + (c - d) * cov).round() as u32;
                *p = (mixc(dr, cr) << 16) | (mixc(dg, cg) << 8) | mixc(db, cb);
            }
        }
    }

    fn fill_rect(&mut self, rc: RECT, color: u32) {
        let Some(r) = intersect(&rc, &self.clip) else {
            return;
        };
        unsafe { GdiFlush() };
        let v = ((color & 0xff) << 16) | (color & 0xff00) | ((color >> 16) & 0xff);
        for y in r.top..r.bottom {
            let row = unsafe { std::slice::from_raw_parts_mut(self.bits.add((y * self.buf_w + r.left) as usize), (r.right - r.left) as usize) };
            row.fill(v);
        }
    }

    fn blit(&mut self, x0: i32, y0: i32, w: i32, h: i32, px: &[u32]) {
        let rc = RECT { left: x0, top: y0, right: x0 + w, bottom: y0 + h };
        let Some(r) = intersect(&rc, &self.clip) else {
            return;
        };
        unsafe { GdiFlush() };
        for y in r.top..r.bottom {
            let src = &px[((y - y0) * w + (r.left - x0)) as usize..][..(r.right - r.left) as usize];
            let dst = unsafe { std::slice::from_raw_parts_mut(self.bits.add((y * self.buf_w + r.left) as usize), src.len()) };
            dst.copy_from_slice(src);
        }
    }

    fn round(&mut self, rc: RECT, r: f32, color: u32) {
        self.shade(rc, color, |x, y| rounded_sdf(x, y, &rc, r));
    }

    fn round_stroke(&mut self, rc: RECT, r: f32, width: f32, color: u32) {
        let bb = RECT { left: rc.left - 1, top: rc.top - 1, right: rc.right + 1, bottom: rc.bottom + 1 };
        self.shade(bb, color, |x, y| (rounded_sdf(x, y, &rc, r) + width * 0.5).abs() - width * 0.5);
    }

    fn line(&mut self, a: (f32, f32), b: (f32, f32), width: f32, color: u32) {
        let pad = width as i32 + 2;
        let bb = RECT {
            left: a.0.min(b.0) as i32 - pad,
            top: a.1.min(b.1) as i32 - pad,
            right: a.0.max(b.0) as i32 + pad,
            bottom: a.1.max(b.1) as i32 + pad,
        };
        self.shade(bb, color, |x, y| seg_dist(x, y, a, b) - width * 0.5);
    }

    fn mask_outside(&mut self, rc: RECT, r: f32, bg: u32) {
        self.shade(rc, bg, |x, y| -rounded_sdf(x, y, &rc, r));
    }

    unsafe fn set_clip(&mut self, dc: HDC, rc: RECT) {
        self.clip = rc;
        SelectClipRgn(dc, 0);
        IntersectClipRect(dc, rc.left, rc.top, rc.right, rc.bottom);
    }

    pub fn release_buf(&mut self) {
        unsafe {
            if self.mem_dc != 0 {
                if self.old_bmp != 0 {
                    SelectObject(self.mem_dc, self.old_bmp);
                    self.old_bmp = 0;
                }
                if self.mem_bmp != 0 {
                    DeleteObject(self.mem_bmp);
                    self.mem_bmp = 0;
                }
                DeleteDC(self.mem_dc);
                self.mem_dc = 0;
            }
            self.bits = null_mut();
            self.buf_w = 0;
            self.buf_h = 0;
        }
    }

    fn release_fonts(&mut self) {
        if let Some(f) = self.fonts.take() {
            unsafe {
                for h in [f.title, f.tab, f.body, f.small] {
                    DeleteObject(h);
                }
            }
        }
    }

    unsafe fn text_button(&mut self, dc: HDC, rc: RECT, label: &str, font: HFONT, hot: u32, cmd: PanelCommand, flags: u32) {
        let key = key_of("tb", label);
        let a = self.hover_amount(key);
        text(dc, rc, label, lerp_rgb(MUTED, hot, a), font, flags);
        self.hit(rc, key, cmd);
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn stepper(
        &mut self,
        dc: HDC,
        ctrl: RECT,
        group: &str,
        value: &str,
        on_minus: PanelCommand,
        on_plus: PanelCommand,
        f_body: HFONT,
        f_small: HFONT,
    ) {
        let b = self.px(30);
        let val_w = self.px(108);
        let right = ctrl.right;
        let plus = RECT { left: right - b, top: ctrl.top, right, bottom: ctrl.bottom };
        let val = RECT { left: plus.left - val_w, right: plus.left, ..plus };
        let minus = RECT { left: val.left - b, right: val.left, ..plus };
        text(dc, val, value, TEXT, f_small, DT_CENTER);
        let k_m = key_of(group, "minus");
        let a_m = self.hover_amount(k_m);
        text(dc, minus, "−", lerp_rgb(MUTED, TEXT, a_m), f_body, DT_CENTER);
        self.hit(minus, k_m, on_minus);
        let k_p = key_of(group, "plus");
        let a_p = self.hover_amount(k_p);
        text(dc, plus, "+", lerp_rgb(MUTED, TEXT, a_p), f_body, DT_CENTER);
        self.hit(plus, k_p, on_plus);
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn segmented<T: Copy + PartialEq>(
        &mut self,
        dc: HDC,
        rc: RECT,
        group: &str,
        items: &[(&str, T)],
        current: T,
        font: HFONT,
        cmd: impl Fn(T) -> PanelCommand,
    ) {
        let r = self.pxf(9.0);
        self.round(rc, r, HAIR);
        self.round(RECT { left: rc.left + 1, top: rc.top + 1, right: rc.right - 1, bottom: rc.bottom - 1 }, r - 1.0, SURFACE);
        let inset = self.px(3);
        let n = items.len() as i32;
        let seg_w = (rc.right - rc.left - inset * 2) / n;
        let idx = items.iter().position(|(_, v)| *v == current).unwrap_or(0);
        let pos = self.anim(key_of("seg", group), idx as f32);
        let ix = rc.left + inset + (pos * seg_w as f32).round() as i32;
        self.round(RECT { left: ix, top: rc.top + inset, right: ix + seg_w, bottom: rc.bottom - inset }, r - 2.0, SEG_ON);
        for (i, (lbl, v)) in items.iter().enumerate() {
            let sx = rc.left + inset + i as i32 * seg_w;
            let cell = RECT { left: sx, top: rc.top, right: sx + seg_w, bottom: rc.bottom };
            let key = key_of(group, lbl);
            let on = 1.0 - (pos - i as f32).abs().min(1.0);
            let col = lerp_rgb(lerp_rgb(MUTED, SOFT, self.hover_amount(key)), TEXT, on);
            text(dc, cell, lbl, col, font, DT_CENTER);
            self.hit(cell, key, cmd(*v));
        }
    }

    fn switch(&mut self, row: RECT, right: i32, label: &str, on: bool, cmd: PanelCommand) {
        let (w, h) = (self.px(36), self.px(20));
        let cy = (row.top + row.bottom) / 2;
        let rc = RECT { left: right - w, top: cy - h / 2, right, bottom: cy - h / 2 + h };
        let key = key_of("sw", label);
        let pos = self.anim(key, if on { 1.0 } else { 0.0 });
        let a = self.hover_amount(key);
        let track = lerp_rgb(lerp_rgb(HAIR, rgb(54, 57, 65), a), TEXT, pos);
        self.round(rc, h as f32 * 0.5, track);
        let d = h - self.px(6);
        let kx = rc.left + self.px(3) + (pos * (w - d - self.px(6)) as f32).round() as i32;
        let knob = RECT { left: kx, top: rc.top + self.px(3), right: kx + d, bottom: rc.top + self.px(3) + d };
        self.round(knob, d as f32 * 0.5, lerp_rgb(SOFT, BG, pos));
        self.hit(row, key, cmd);
    }

    fn color_chip(&mut self, row: RECT, right: i32, label: &str, color: u32, open: bool, cmd: PanelCommand) {
        let d = self.px(22);
        let cy = (row.top + row.bottom) / 2;
        let rc = RECT { left: right - d, top: cy - d / 2, right, bottom: cy - d / 2 + d };
        let key = key_of("chip", label);
        let a = self.hover_amount(key).max(if open { 1.0 } else { 0.0 });
        self.round(rc, d as f32 * 0.5, packed_to_colorref(color));
        self.round_stroke(rc, d as f32 * 0.5, 1.0, rgb(60, 63, 72));
        let o = self.px(4);
        let ring = RECT { left: rc.left - o, top: rc.top - o, right: rc.right + o, bottom: rc.bottom + o };
        if a > 0.01 {
            self.round_stroke(ring, (d + 2 * o) as f32 * 0.5, self.pxf(1.5), lerp_rgb(BG, TEXT, a));
        }
        self.hit(row, key, cmd);
    }

    unsafe fn paint_picker(&mut self, dc: HDC, area: RECT, current: u32, default: u32, preset: usize, f_small: HFONT, lang: Lang) {
        let pad = self.px(10);
        let p = self.picker.as_mut().unwrap();
        if !p.synced || p.preset != preset {
            p.hsv = rgb_to_hsv(presets::unpack(current));
            p.preset = preset;
            p.synced = true;
        }
        let hsv = p.hsv;
        let target = p.target;
        let sv = RECT { left: area.left, top: area.top + pad, right: area.right, bottom: area.top + pad + self.px(96) };
        let hue = RECT { left: area.left, top: sv.bottom + self.px(12), right: area.right, bottom: sv.bottom + self.px(24) };
        let p = self.picker.as_mut().unwrap();
        p.sv_rc = sv;
        p.hue_rc = hue;

        let (sw, sh) = (sv.right - sv.left, sv.bottom - sv.top);
        let mut px = Vec::with_capacity((sw * sh) as usize);
        for y in 0..sh {
            let v = 1.0 - y as f32 / (sh - 1).max(1) as f32;
            for x in 0..sw {
                let (r, g, b) = hsv_to_rgb(hsv.0, x as f32 / (sw - 1).max(1) as f32, v);
                px.push(((r as u32) << 16) | ((g as u32) << 8) | b as u32);
            }
        }
        self.blit(sv.left, sv.top, sw, sh, &px);
        self.mask_outside(sv, self.pxf(8.0), BG);
        let (hw, hh) = (hue.right - hue.left, hue.bottom - hue.top);
        let row: Vec<u32> = (0..hw)
            .map(|x| {
                let (r, g, b) = hsv_to_rgb(x as f32 / hw as f32, 1.0, 1.0);
                ((r as u32) << 16) | ((g as u32) << 8) | b as u32
            })
            .collect();
        let hue_px: Vec<u32> = (0..hh).flat_map(|_| row.iter().copied()).collect();
        self.blit(hue.left, hue.top, hw, hh, &hue_px);
        self.mask_outside(hue, hh as f32 * 0.5, BG);

        let mx = sv.left as f32 + hsv.1 * sw as f32;
        let my = sv.top as f32 + (1.0 - hsv.2) * sh as f32;
        let k = self.px(7);
        let ring = RECT { left: mx as i32 - k, top: my as i32 - k, right: mx as i32 + k, bottom: my as i32 + k };
        self.round_stroke(ring, k as f32, self.pxf(2.5), rgb(10, 10, 12));
        self.round_stroke(ring, k as f32, self.pxf(1.5), rgb(255, 255, 255));
        let hx = hue.left + (hsv.0 * hw as f32) as i32;
        let hk = RECT { left: hx - self.px(4), top: hue.top - self.px(3), right: hx + self.px(4), bottom: hue.bottom + self.px(3) };
        self.round_stroke(hk, self.pxf(4.0), self.pxf(2.5), rgb(10, 10, 12));
        self.round_stroke(hk, self.pxf(4.0), self.pxf(1.5), rgb(255, 255, 255));

        let foot = RECT { left: area.left, top: hue.bottom + self.px(8), right: area.right, bottom: hue.bottom + self.px(36) };
        let (r, g, b) = presets::unpack(current);
        text(dc, foot, &format!("#{:02x}{:02x}{:02x}", r, g, b), MUTED, f_small, DT_LEFT);
        let lbl = match lang {
            Lang::Ru => "по умолчанию",
            Lang::En => "default",
        };
        let bw = text_width(dc, lbl, f_small);
        let reset = match target {
            PICKER_BG => PanelCommand::SetBg(None),
            PICKER_DESK => PanelCommand::SetDesk(None),
            PICKER_LYRIC => PanelCommand::SetLyricGlowColor(None),
            PICKER_MEDIA_TINT => PanelCommand::SetMediaTint(None),
            _ => PanelCommand::SetInk(preset, None),
        };
        let dim = current == default;
        let brc = RECT { left: foot.right - bw, ..foot };
        if dim {
            text(dc, brc, lbl, rgb(70, 72, 80), f_small, DT_RIGHT);
        } else {
            self.text_button(dc, brc, lbl, f_small, TEXT, reset, DT_RIGHT);
        }
    }

    pub fn paint(&mut self, hwnd: HWND, hdc_target: HDC, dpi: u32, v: &PanelView) {
        unsafe {
            let mut client: RECT = zeroed();
            GetClientRect(hwnd, &mut client);
            let w = (client.right - client.left).max(1);
            let h = (client.bottom - client.top).max(1);

            if self.mem_dc == 0 || self.buf_w != w || self.buf_h != h {
                self.release_buf();
                let ref_dc = GetDC(hwnd);
                let dc = CreateCompatibleDC(ref_dc);
                ReleaseDC(hwnd, ref_dc);
                let mut bmi: BITMAPINFO = zeroed();
                bmi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
                bmi.bmiHeader.biWidth = w;
                bmi.bmiHeader.biHeight = -h;
                bmi.bmiHeader.biPlanes = 1;
                bmi.bmiHeader.biBitCount = 32;
                bmi.bmiHeader.biCompression = BI_RGB;
                let mut bits: *mut std::ffi::c_void = null_mut();
                let bmp = CreateDIBSection(dc, &bmi, DIB_RGB_COLORS, &mut bits, 0, 0);
                if dc == 0 || bmp == 0 || bits.is_null() {
                    if bmp != 0 {
                        DeleteObject(bmp);
                    }
                    if dc != 0 {
                        DeleteDC(dc);
                    }
                    return;
                }
                self.old_bmp = SelectObject(dc, bmp);
                self.mem_dc = dc;
                self.mem_bmp = bmp;
                self.bits = bits.cast();
                self.buf_w = w;
                self.buf_h = h;
            }

            self.s = (dpi.max(96) as f32) / 96.0;
            if self.fonts.as_ref().map(|f| f.dpi) != Some(dpi) {
                self.release_fonts();
                self.fonts = Some(Fonts {
                    dpi,
                    title: make_font(&["Cascadia Mono SemiBold", "Cascadia Mono", "Consolas"], self.px(15), 600),
                    tab: make_font(&UI_MONO_FACES, self.px(13), 400),
                    body: make_font(&UI_MONO_FACES, self.px(13), 400),
                    small: make_font(&UI_MONO_FACES, self.px(12), 400),
                });
            }
            let f = self.fonts.as_ref().map(|f| (f.title, f.tab, f.body, f.small)).unwrap();
            let (f_title, f_tab, f_body, f_small) = f;

            let dc = self.mem_dc;
            self.hit_rects.clear();
            self.set_clip(dc, client);
            SetBkMode(dc, TRANSPARENT as i32);
            self.fill_rect(client, BG);

            let pad = self.px(24);
            let hdr_h = self.px(56);
            self.drag_bar_bottom = hdr_h;

            let dual = v.monitor_count >= 2 && v.second_mode != SecondMonitorMode::Off;
            if !dual {
                self.selected_monitor_tab = 0;
            }
            let cw = w - pad * 2;
            let view = RECT { left: 0, top: hdr_h, right: w, bottom: h };
            self.set_clip(dc, view);
            if self.tab == 0 {
                self.paint_library(dc, v, pad, hdr_h, cw, view, f_body, f_small, dual);
            } else {
                self.paint_settings(dc, v, pad, hdr_h, cw, view, f_body, f_small, dual);
            }
            self.set_clip(dc, client);

            self.fill_rect(RECT { left: 0, top: 0, right: w, bottom: hdr_h }, BG);
            text(dc, RECT { left: pad, top: 0, right: pad + self.px(120), bottom: hdr_h }, "ttywall", TEXT, f_title, DT_LEFT);
            let caret_x = pad + text_width(dc, "ttywall", f_title) + self.px(3);
            let cy = hdr_h / 2;
            if self.caret_on {
                self.fill_rect(RECT { left: caret_x, top: cy - self.px(7), right: caret_x + self.px(7), bottom: cy + self.px(8) }, TEXT);
            }

            let tabs = match v.lang {
                Lang::Ru => ["обои", "настройки"],
                Lang::En => ["wallpapers", "settings"],
            };
            let mut tx = caret_x + self.px(36);
            let mut spans = [(0, 0); 2];
            for (i, lbl) in tabs.iter().enumerate() {
                let tw = text_width(dc, lbl, f_tab);
                spans[i] = (tx, tw);
                let rc = RECT { left: tx - self.px(6), top: 0, right: tx + tw + self.px(6), bottom: hdr_h };
                let key = key_of("tabs", if i == 0 { "wallpapers" } else { "settings" });
                let on = 1.0 - (self.tab_anim - i as f32).abs().min(1.0);
                let col = lerp_rgb(lerp_rgb(MUTED, SOFT, self.hover_amount(key)), TEXT, on);
                text(dc, rc, lbl, col, f_tab, DT_CENTER);
                self.hit(rc, key, PanelCommand::SelectTab(i));
                tx += tw + self.px(24);
            }
            self.fill_rect(RECT { left: 0, top: hdr_h - 1, right: w, bottom: hdr_h }, HAIR);
            let k = self.tab_anim.clamp(0.0, 1.0);
            let ux = spans[0].0 as f32 + (spans[1].0 - spans[0].0) as f32 * k;
            let uw = spans[0].1 as f32 + (spans[1].1 - spans[0].1) as f32 * k;
            self.fill_rect(RECT { left: ux.round() as i32, top: hdr_h - self.px(2), right: (ux + uw).round() as i32, bottom: hdr_h }, TEXT);

            let b = self.px(32);
            let close_rc = RECT { left: w - pad - b + self.px(6), top: cy - b / 2, right: w - pad + self.px(6), bottom: cy - b / 2 + b };
            let pause_rc = RECT { left: close_rc.left - self.px(4) - b, right: close_rc.left - self.px(4), ..close_rc };
            let lang_lbl = match v.lang {
                Lang::Ru => "RU",
                Lang::En => "EN",
            };
            let lang_w = text_width(dc, lang_lbl, f_tab) + self.px(14);
            let lang_rc = RECT { left: pause_rc.left - self.px(4) - lang_w, right: pause_rc.left - self.px(4), ..close_rc };
            {
                let key = key_of("hdr", "lang");
                let a = self.hover_amount(key);
                self.round(lang_rc, self.pxf(8.0), lerp_rgb(BG, HOVER_BG, a));
                let col = lerp_rgb(MUTED, TEXT, a);
                text(dc, lang_rc, lang_lbl, col, f_tab, DT_CENTER);
                self.hit(lang_rc, key, PanelCommand::ToggleLang);
            }
            for (rc, name) in [(pause_rc, "pause"), (close_rc, "close")] {
                let key = key_of("hdr", name);
                let a = self.hover_amount(key);
                self.round(rc, self.pxf(8.0), lerp_rgb(BG, HOVER_BG, a));
                let col = lerp_rgb(MUTED, TEXT, a);
                let (cx, cyf) = ((rc.left + rc.right) as f32 * 0.5, (rc.top + rc.bottom) as f32 * 0.5);
                if name == "close" {
                    let k = self.pxf(5.0);
                    self.line((cx - k, cyf - k), (cx + k, cyf + k), self.pxf(1.6), col);
                    self.line((cx - k, cyf + k), (cx + k, cyf - k), self.pxf(1.6), col);
                    self.hit(rc, key, PanelCommand::MinimizeToTaskbar);
                } else {
                    if v.paused {
                        let (s, ox) = (self.pxf(6.0), self.pxf(1.5));
                        let p = [(cx - s * 0.75 + ox, cyf - s), (cx + s * 0.85 + ox, cyf), (cx - s * 0.75 + ox, cyf + s)];
                        self.shade(rc, col, |x, y| {
                            let mut d = f32::MIN;
                            for i in 0..3 {
                                let (a0, a1) = (p[i], p[(i + 1) % 3]);
                                let (ex, ey) = (a1.0 - a0.0, a1.1 - a0.1);
                                d = d.max(((x - a0.0) * ey - (y - a0.1) * ex) / ex.hypot(ey));
                            }
                            d
                        });
                    } else {
                        let (bw, bh, g) = (self.pxf(3.0), self.pxf(11.0), self.pxf(2.5));
                        for sx in [-1.0f32, 1.0] {
                            let bx = cx + sx * (g * 0.5 + bw * 0.5);
                            let bar = RECT {
                                left: (bx - bw * 0.5).round() as i32,
                                top: (cyf - bh * 0.5).round() as i32,
                                right: (bx + bw * 0.5).round() as i32,
                                bottom: (cyf + bh * 0.5).round() as i32,
                            };
                            self.round(bar, self.pxf(1.0), col);
                        }
                    }
                    self.hit(rc, key, PanelCommand::TogglePause);
                }
            }

            GdiFlush();
            BitBlt(hdc_target, 0, 0, w, h, dc, 0, 0, SRCCOPY);
        }
    }

    fn paint_scrollbar(
&mut self, view: RECT, content_h: i32, right: i32) {
        let t = self.tab;
        let view_h = view.bottom - view.top;
        self.max_scroll[t] = (content_h - view_h).max(0) as f32;
        self.scroll[t] = self.scroll[t].min(self.max_scroll[t]);
        if self.max_scroll[t] <= 0.0 {
            return;
        }
        let track = (view_h - self.px(16)) as f32;
        let bar = (track * view_h as f32 / content_h as f32).max(self.px(28) as f32);
        let by = view.top as f32 + self.px(8) as f32 + (track - bar) * (self.scroll_anim[t] / self.max_scroll[t]).clamp(0.0, 1.0);
        self.round(RECT { left: right, top: by as i32, right: right + self.px(3), bottom: (by + bar) as i32 }, self.pxf(1.5), HAIR);
    }

    unsafe fn paint_notice_banners(
        &mut self,
        dc: HDC,
        v: &PanelView,
        x0: i32,
        mut y: i32,
        right: i32,
        f_small: HFONT,
    ) -> i32 {
        let en = v.lang == Lang::En;
        let mut items: Vec<(&str, String, Option<PanelCommand>, u32, Option<PanelCommand>)> = Vec::new();
        if let Some((tag, url)) = v.update.available_update() {
            let busy = matches!(v.update.install_state, InstallState::Downloading(_) | InstallState::Installing);
            if v.dismissed_update != tag || busy {
                let (lbl, click_cmd, dismiss) = match v.update.install_state {
                    InstallState::Downloading(pct) => (
                        if en {
                            format!("updating to {}... {}%", tag, pct)
                        } else {
                            format!("обновление до {}... {}%", tag, pct)
                        },
                        None,
                        None,
                    ),
                    InstallState::Installing => (
                        if en {
                            "installing & restarting...".to_string()
                        } else {
                            "установка и перезапуск...".to_string()
                        },
                        None,
                        None,
                    ),
                    InstallState::Failed => (
                        if en {
                            format!("auto-update failed · open github ↗")
                        } else {
                            format!("ошибка обновления · открыть github ↗")
                        },
                        Some(PanelCommand::OpenUrl(url.to_string())),
                        Some(PanelCommand::DismissUpdate(tag.to_string())),
                    ),
                    InstallState::Idle => {
                        if v.update.can_one_click_install() {
                            (
                                if en {
                                    format!("update {} available · update now", tag)
                                } else {
                                    format!("доступно обновление {} · обновить", tag)
                                },
                                Some(PanelCommand::InstallUpdate),
                                Some(PanelCommand::DismissUpdate(tag.to_string())),
                            )
                        } else {
                            (
                                if en {
                                    format!("update {} available · download ↗", tag)
                                } else {
                                    format!("доступно обновление {} · скачать ↗", tag)
                                },
                                Some(PanelCommand::OpenUrl(url.to_string())),
                                Some(PanelCommand::DismissUpdate(tag.to_string())),
                            )
                        }
                    }
                };
                items.push(("upd", lbl, click_cmd, rgb(120, 180, 255), dismiss));
            }
        }
        if let Some(msg) = v.update.notice_text.as_deref() {
            if !msg.is_empty() && v.dismissed_notice != msg {
                let has_url = v.update.notice_url.is_some();
                let lbl = if has_url {
                    format!("{} ↗", msg)
                } else {
                    msg.to_string()
                };
                let url = v.update.notice_url.as_deref().unwrap_or(REPO_URL).to_string();
                items.push((
                    "not",
                    lbl,
                    Some(PanelCommand::OpenUrl(url)),
                    rgb(235, 195, 105),
                    Some(PanelCommand::DismissNotice(msg.to_string())),
                ));
            }
        }
        let bh = self.px(32);
        for (tag, lbl, click_cmd, accent, dismiss_cmd) in items {
            let rc = RECT { left: x0, top: y, right, bottom: y + bh };
            let k_open = key_of("banner_open", tag);
            let a = if click_cmd.is_some() { self.hover_amount(k_open) } else { 0.0 };
            self.round(rc, self.pxf(8.0), lerp_rgb(SURFACE, HOVER_BG, a));
            self.round_stroke(rc, self.pxf(8.0), 1.0, HAIR);
            let bar = RECT {
                left: rc.left + self.px(6),
                top: rc.top + self.px(7),
                right: rc.left + self.px(9),
                bottom: rc.bottom - self.px(7),
            };
            self.round(bar, self.pxf(1.5), accent);

            let close_w = if dismiss_cmd.is_some() { self.px(26) } else { self.px(8) };
            let close_rc = RECT { left: rc.right - close_w, ..rc };
            let body_rc = RECT {
                left: rc.left + self.px(16),
                right: close_rc.left - self.px(4),
                ..rc
            };
            text(dc, body_rc, &lbl, TEXT, f_small, DT_LEFT);
            if let Some(cmd) = click_cmd {
                self.hit(body_rc, k_open, cmd);
            }

            if let Some(d_cmd) = dismiss_cmd {
                let k_x = key_of("banner_x", tag);
                let col_x = lerp_rgb(MUTED, TEXT, self.hover_amount(k_x));
                text(dc, close_rc, "×", col_x, f_small, DT_CENTER);
                self.hit(close_rc, k_x, d_cmd);
            }
            y += bh + self.px(8);
        }
        y
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn paint_library(&mut self, dc: HDC, v: &PanelView, x0: i32, hdr_h: i32, cw: i32, view: RECT, f_body: HFONT, f_small: HFONT, dual: bool) {
        let off = self.scroll_anim[0].round() as i32;
        let top = hdr_h + self.px(14);
        let mut y = top - off;
        y = self.paint_notice_banners(dc, v, x0, y, x0 + cw, f_small);
        let en = v.lang == Lang::En;
        let bar_h = self.px(32);
        if dual && v.second_mode == SecondMonitorMode::Independent {
            let rc = RECT { left: x0, top: y, right: x0 + self.px(260), bottom: y + bar_h };
            let cur = self.selected_monitor_tab;
            let mon_items = if en {
                [("monitor 1", 0usize), ("monitor 2", 1usize)]
            } else {
                [("монитор 1", 0usize), ("монитор 2", 1usize)]
            };
            self.segmented(dc, rc, "montab", &mon_items, cur, f_small, PanelCommand::SelectMonitorTab);
            y += bar_h + self.px(14);
        }
        let edit_m1 = dual && self.selected_monitor_tab == 1;
        let active = if edit_m1 { v.active1 } else { v.active0 };
        let is_active = |p: &Path| {
            active.is_some_and(|cur| {
                cur == p
                    || cur.file_name().map(|n| n.to_string_lossy().to_lowercase())
                        == p.file_name().map(|n| n.to_string_lossy().to_lowercase())
            })
        };

        let split_at = 5usize.min(PRESETS.len());
        let total_cards = FEATURED_BATS.len() + PRESETS.len();
        let cols = 3;
        let gx = self.px(16);
        let gy = self.px(18);
        let tw = (cw - gx * (cols - 1)) / cols;
        let th = tw * 9 / 16;
        let lbl_h = self.px(30);
        let radius = self.pxf(10.0);
        if self.thumbs.len() != total_cards || self.thumb_size != (tw, th) {
            self.thumbs = vec![None; total_cards];
            self.thumb_size = (tw, th);
        }
        let mut hover_preset = false;

        for idx in 0..total_cards {
            let (c, r) = (idx as i32 % cols, idx as i32 / cols);
            let tx = x0 + c * (tw + gx);
            let ty = y + r * (th + lbl_h + gy);
            let is_bat = idx >= split_at && idx < split_at + FEATURED_BATS.len();
            let (path, label_text, key, fi_or_pi) = if is_bat {
                let fi = idx - split_at;
                let (file, title_ru, title_en) = FEATURED_BATS[fi];
                let title = if en { title_en } else { title_ru };
                (featured_bat_path(v.scripts, file), title.to_string(), key_of("card", file), fi)
            } else {
                let pi = if idx < split_at { idx } else { idx - FEATURED_BATS.len() };
                (presets::path_for(pi), presets::name(pi, v.lang).to_lowercase(), key_of("card", PRESETS[pi].0), pi)
            };
            let a = self.hover_amount(key);
            let act = is_active(&path);
            let thumb = RECT { left: tx, top: ty, right: tx + tw, bottom: ty + th };
            if intersect(&thumb, &self.clip).is_some() {
                if self.hover_key == Some(key) {
                    hover_preset = true;
                    let src = if is_bat {
                        featured_thumb_source(fi_or_pi, self.live_t, true)
                    } else {
                        thumb_source(fi_or_pi, self.live_t)
                    };
                    let live = upscale(&src, tw, th, radius);
                    self.blit(tx, ty, tw, th, &live);
                } else {
                    if self.thumbs[idx].is_none() {
                        let src = if is_bat {
                            featured_thumb_source(fi_or_pi, THUMB_T, false)
                        } else {
                            thumb_source(fi_or_pi, THUMB_T)
                        };
                        self.thumbs[idx] = Some(upscale(&src, tw, th, radius));
                    }
                    let px = self.thumbs[idx].take().unwrap();
                    self.blit(tx, ty, tw, th, &px);
                    self.thumbs[idx] = Some(px);
                }
                let o = self.px(4);
                let ringr = RECT { left: thumb.left - o, top: thumb.top - o, right: thumb.right + o, bottom: thumb.bottom + o };
                if act {
                    self.round_stroke(ringr, radius + o as f32, self.pxf(1.6), TEXT);
                } else if a > 0.01 {
                    self.round_stroke(ringr, radius + o as f32, 1.0, lerp_rgb(BG, MUTED, a));
                }
            }
            let lrc = RECT { left: tx + self.px(2), top: thumb.bottom + self.px(4), right: thumb.right, bottom: thumb.bottom + lbl_h };
            let col = if act { TEXT } else { lerp_rgb(MUTED, TEXT, a) };
            text(dc, lrc, &label_text, col, f_small, DT_LEFT | DT_END_ELLIPSIS);
            self.hit(RECT { left: tx, top: ty, right: tx + tw, bottom: lrc.bottom }, key, PanelCommand::SelectScript(path));
        }
        let rows = (total_cards as i32 + cols - 1) / cols;
        y += rows * (th + lbl_h + gy) + self.px(4);

        let imp_h = self.px(36);
        let gap = self.px(8);
        let fold_lbl = if en { "folder" } else { "папка" };
        let fold_w = (text_width(dc, fold_lbl, f_small) + self.px(32)).max(self.px(88));
        let imp_rc = RECT {
            left: x0 - self.px(6),
            top: y,
            right: x0 + cw + self.px(6) - fold_w - gap,
            bottom: y + imp_h,
        };
        let fold_rc = RECT {
            left: imp_rc.right + gap,
            top: y,
            right: x0 + cw + self.px(6),
            bottom: y + imp_h,
        };

        let imp_key = key_of("lib", "import_media");
        let imp_a = self.hover_amount(imp_key);
        self.round(imp_rc, self.pxf(9.0), lerp_rgb(SURFACE, HOVER_BG, imp_a));
        self.round_stroke(imp_rc, self.pxf(9.0), 1.0, lerp_rgb(HAIR, MUTED, imp_a * 0.65));
        let imp_lbl = if en {
            "+ import image / gif / mp4 / .bat"
        } else {
            "+ загрузить фото / gif / mp4 / .bat"
        };
        let drop_hint = if en { "or drop file here" } else { "или перетащи файл сюда" };
        text(dc, RECT { left: imp_rc.left + self.px(14), right: imp_rc.right - self.px(155), ..imp_rc }, imp_lbl, TEXT, f_small, DT_LEFT | DT_END_ELLIPSIS);
        text(dc, RECT { left: imp_rc.right - self.px(165), right: imp_rc.right - self.px(12), ..imp_rc }, drop_hint, MUTED, f_small, DT_RIGHT | DT_END_ELLIPSIS);
        self.hit(imp_rc, imp_key, PanelCommand::ImportMedia);

        let fold_key = key_of("lib", "open_folder");
        let fold_a = self.hover_amount(fold_key);
        self.round(fold_rc, self.pxf(9.0), lerp_rgb(SURFACE, HOVER_BG, fold_a));
        self.round_stroke(fold_rc, self.pxf(9.0), 1.0, lerp_rgb(HAIR, MUTED, fold_a * 0.65));
        text(dc, fold_rc, fold_lbl, TEXT, f_small, DT_CENTER);
        self.hit(fold_rc, fold_key, PanelCommand::OpenFolder);

        y += imp_h + self.px(8);

        let row_h = self.px(40);
        let del_w = self.px(26);
        for p in v.scripts.iter().filter(|p| !is_featured_bat(p)) {
            let rc = RECT { left: x0 - self.px(10), top: y, right: x0 + cw + self.px(10), bottom: y + row_h };
            let key = key_of("script", &p.to_string_lossy());
            let del_key = key_of("script_del", &p.to_string_lossy());
            let del_rc = RECT { left: x0 + cw - del_w, top: y, right: x0 + cw + self.px(6), bottom: y + row_h };
            let row_hit = RECT { left: rc.left, top: rc.top, right: del_rc.left, bottom: rc.bottom };
            let a = self.hover_amount(key).max(self.hover_amount(del_key));
            let da = self.hover_amount(del_key);
            let act = is_active(p);
            if a > 0.01 {
                self.round(rc, self.pxf(10.0), lerp_rgb(BG, HOVER_BG, a));
            }
            let is_img = crate::media::is_media_file(p);
            let (name, badge) = if is_img {
                let stem = p.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
                let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
                (stem, ext)
            } else {
                let label = presets::label(p, v.lang);
                match label.split_once(" (") {
                    Some((n, f)) => (n.to_lowercase(), f.trim_end_matches(')').to_string()),
                    None => (label.to_lowercase(), String::new()),
                }
            };
            if act {
                let d = self.px(6);
                let cy = (rc.top + rc.bottom) / 2;
                self.round(RECT { left: x0, top: cy - d / 2, right: x0 + d, bottom: cy - d / 2 + d }, d as f32 * 0.5, TEXT);
            }
            let nx = x0 + self.px(18);
            let col = if act { TEXT } else { lerp_rgb(SOFT, TEXT, a) };
            let fname_r = del_rc.left - self.px(6);
            text(dc, RECT { left: nx, right: fname_r - self.px(130), ..rc }, &name, col, f_body, DT_LEFT | DT_END_ELLIPSIS);
            text(dc, RECT { left: fname_r - self.px(130), right: fname_r, ..rc }, &badge, MUTED, f_small, DT_RIGHT | DT_END_ELLIPSIS);
            let del_col = lerp_rgb(rgb(82, 85, 95), DANGER, da);
            text(dc, del_rc, "×", del_col, f_body, DT_CENTER);
            self.hit(del_rc, del_key, PanelCommand::DeleteScript(p.clone()));
            self.hit(row_hit, key, PanelCommand::SelectScript(p.clone()));
            y += row_h;
        }
        y += self.px(16);
        self.hover_preset = hover_preset;
        self.paint_scrollbar(view, y + off - hdr_h, x0 + cw + self.px(9));
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn paint_settings(&mut self, dc: HDC, v: &PanelView, x0: i32, hdr_h: i32, cw: i32, view: RECT, f_body: HFONT, f_small: HFONT, dual: bool) {
        self.hover_preset = false;
        let off = self.scroll_anim[1].round() as i32;
        let row_h = self.px(46);
        let ctrl_h = self.px(30);
        let right = x0 + cw;
        let ctrl_w = (cw - self.px(180)).min(self.px(360));
        let mut y = hdr_h + self.px(4) - off;
        y = self.paint_notice_banners(dc, v, x0, y + self.px(6), right, f_small) - self.px(6);
        let edit_m1 = dual && self.selected_monitor_tab == 1;
        let (dm, fp, sm, isl, isz, ist, ith, ic, ib, ihide) = if edit_m1 {
            (v.mode1, v.font1, v.sleep_mode1, v.island1, v.island_size1, v.island_style1, v.island_theme1, v.island_content1, v.island_bass1, v.island_auto_hide1)
        } else {
            (v.mode0, v.font0, v.sleep_mode0, v.island0, v.island_size0, v.island_style0, v.island_theme0, v.island_content0, v.island_bass0, v.island_auto_hide0)
        };
        let active_path = if edit_m1 { v.active1 } else { v.active0 };
        let active_preset = active_path.and_then(presets::index_of);
        let active_media = active_path.is_some_and(crate::media::is_media_file);
        let any_island_lyrics = (v.island0 && matches!(v.island_content0, IslandContent::Lyrics | IslandContent::Combo))
            || (dual && v.island1 && matches!(v.island_content1, IslandContent::Lyrics | IslandContent::Combo));
        let show_lyric_opts = v.lyrics_on || any_island_lyrics;

        let en = v.lang == Lang::En;
        let t = |ru: &'static str, en_s: &'static str| if en { en_s } else { ru };
        let mut sections: Vec<(&str, Vec<(&'static str, String)>)> = Vec::new();

        let mut sec_screen = Vec::new();
        if v.monitor_count >= 2 {
            sec_screen.push(("second_mon", t("второй монитор", "second monitor").into()));
        }
        if dual {
            sec_screen.push(("mon_tab", t("настраивать", "configure").into()));
        }
        sec_screen.push(("view", t("вид", "view").into()));
        sec_screen.push(("quality", t("качество", "quality").into()));
        sec_screen.push(("fps", t("кадры в секунду", "frame rate").into()));
        sec_screen.push(("sleep", t("сон под окнами", "sleep under apps").into()));
        sections.push((t("экран", "screen"), sec_screen));

        let mut sec_wall = Vec::new();
        sec_wall.push(("anim_speed", t("скорость анимации", "animation speed").into()));
        sec_wall.push(("audio_react", t("реакция на звук", "audio reactive").into()));
        sec_wall.push(("auto_rotate", t("автосмена обоев", "auto switch").into()));
        if active_preset.is_some_and(|i| PRESETS[i].0 == "clock") {
            sec_wall.push(("clock_sec", t("секунды на часах", "clock seconds").into()));
            sec_wall.push(("clock_12h", t("формат 12 часов", "12-hour format").into()));
        }
        if active_preset.is_some_and(|i| PRESETS[i].0 == "globe") {
            sec_wall.push(("globe_city", t("город на глобусе", "globe city").into()));
        }
        if active_media {
            sec_wall.push(("media_style", t("стиль медиа", "media style").into()));
            sec_wall.push(("media_tint", t("оттенок медиа", "media tint").into()));
        }
        if let Some(i) = active_preset {
            sec_wall.push(("ink", presets::color_label(i, v.lang)));
        }
        sec_wall.push(("bg", t("цвет фона", "background color").into()));
        if dm == DisplayMode::CmdWindow {
            sec_wall.push(("desk", t("цвет вокруг окна", "frame color").into()));
        }
        sections.push((t("обои и цвета", "wallpaper & colors"), sec_wall));

        let mut sec_lyrics = vec![("lyrics", t("текст песен", "lyrics").into())];
        if show_lyric_opts {
            sec_lyrics.push(("glow_str", t("сила глоу", "glow strength").into()));
            sec_lyrics.push(("glow_col", t("цвет глоу", "glow color").into()));
            if v.lyrics_offset.is_some() {
                sec_lyrics.push(("lyrics_off", t("сдвиг текста", "lyrics offset").into()));
            }
        }
        sections.push((t("лирики", "lyrics"), sec_lyrics));

        let mut sec_island = vec![("island_on", t("включить", "enable").into())];
        if isl {
            sec_island.push(("island_in", t("внутри айланда", "inside island").into()));
            if matches!(ic, IslandContent::Lyrics | IslandContent::Combo) {
                sec_island.push(("island_smart", t("авто-эквалайзер", "smart eq fallback").into()));
            }
            sec_island.push(("island_bass", t("движение под басс", "react to bass").into()));
            sec_island.push(("island_hide", t("скрывать на паузе", "hide on pause").into()));
            sec_island.push(("island_style", t("вид айланда", "island style").into()));
            sec_island.push(("island_theme", t("тема айланда", "island theme").into()));
            sec_island.push(("island_size", t("размер айланда", "island size").into()));
        }
        sections.push((t("динамик айланд", "dynamic island"), sec_island));

        let sec_sys = vec![
            ("hide_icons", t("скрыть значки", "hide icons").into()),
            ("clear_tb", t("прозрачный таскбар", "clear taskbar").into()),
            ("autostart", t("автозапуск", "autostart").into()),
            ("updates", t("обновления", "updates").into()),
        ];
        sections.push((t("система", "system"), sec_sys));

        let sec_h = self.px(24);
        let sec_gap = self.px(14);
        let sec_col = lerp_rgb(MUTED, SOFT, 0.22);
        let picker_target = self.picker.as_ref().map(|p| p.target);
        let picker_full = self.px(160);

        for (si, (sec_title, rows)) in sections.iter().enumerate() {
            if si == 0 {
                y += self.px(6);
            } else {
                y += sec_gap;
            }
            let hrc = RECT { left: x0, top: y, right, bottom: y + sec_h };
            text(dc, hrc, sec_title, sec_col, f_small, DT_LEFT);
            let tw = text_width(dc, sec_title, f_small);
            let lx = x0 + tw + self.px(10);
            if lx < right {
                let ly = y + sec_h / 2;
                self.fill_rect(RECT { left: lx, top: ly, right, bottom: ly + 1 }, HAIR);
            }
            y += sec_h;

            let last = rows.len() - 1;
            for (ri, (id, label)) in rows.iter().enumerate() {
                let id = *id;
                let row = RECT { left: x0, top: y, right, bottom: y + row_h };
                text(dc, row, label, SOFT, f_body, DT_LEFT);
                let cy = y + row_h / 2;
                let ctrl = RECT { left: right - ctrl_w, top: cy - ctrl_h / 2, right, bottom: cy - ctrl_h / 2 + ctrl_h };
                let mut picker_here: Option<(u8, u32, u32, usize)> = None;
                match id {
                    "second_mon" => {
                        let opts = if en {
                            [("off", SecondMonitorMode::Off), ("sync", SecondMonitorMode::Sync), ("custom", SecondMonitorMode::Independent)]
                        } else {
                            [("выкл", SecondMonitorMode::Off), ("копия", SecondMonitorMode::Sync), ("свои", SecondMonitorMode::Independent)]
                        };
                        self.segmented(dc, ctrl, id, &opts, v.second_mode, f_small, PanelCommand::SetSecondMonitor);
                    }
                    "mon_tab" => {
                        let cur = self.selected_monitor_tab;
                        let opts = if en {
                            [("monitor 1", 0usize), ("monitor 2", 1usize)]
                        } else {
                            [("монитор 1", 0usize), ("монитор 2", 1usize)]
                        };
                        self.segmented(dc, ctrl, id, &opts, cur, f_small, PanelCommand::SelectMonitorTab);
                    }
                    "view" => {
                        let opts = if en {
                            [("window", DisplayMode::CmdWindow), ("fullscreen", DisplayMode::Fullscreen)]
                        } else {
                            [("окно", DisplayMode::CmdWindow), ("весь экран", DisplayMode::Fullscreen)]
                        };
                        self.segmented(dc, ctrl, id, &opts, dm, f_small, PanelCommand::SetDisplayMode);
                    }
                    "quality" => {
                        let opts = if en {
                            [("ultra", FontPreset::UltraHd), ("high", FontPreset::Small), ("medium", FontPreset::Medium), ("basic", FontPreset::Large)]
                        } else {
                            [("ультра", FontPreset::UltraHd), ("высокое", FontPreset::Small), ("среднее", FontPreset::Medium), ("базовое", FontPreset::Large)]
                        };
                        self.segmented(dc, ctrl, id, &opts, fp, f_small, PanelCommand::SetFontPreset);
                    }
                    "fps" => self.segmented(dc, ctrl, id, &[("30", 30u32), ("60", 60u32)], v.fps_cap, f_small, PanelCommand::SetFpsCap),
                    "anim_speed" => self.stepper(
                        dc,
                        ctrl,
                        id,
                        &format!("{:.2}×", v.anim_speed),
                        PanelCommand::AnimSpeedStep(-0.25),
                        PanelCommand::AnimSpeedStep(0.25),
                        f_body,
                        f_small,
                    ),
                    "audio_react" => self.switch(row, right, id, v.audio_react, PanelCommand::ToggleAudioReact),
                    "auto_rotate" => {
                        let opts = if en {
                            [("off", 0u32), ("15m", 15u32), ("30m", 30u32), ("1h", 60u32)]
                        } else {
                            [("выкл", 0u32), ("15м", 15u32), ("30м", 30u32), ("1ч", 60u32)]
                        };
                        self.segmented(dc, ctrl, id, &opts, v.auto_rotate_mins, f_small, PanelCommand::SetAutoRotate);
                    }
                    "clock_sec" => self.switch(row, right, id, v.clock_seconds, PanelCommand::ToggleClockSeconds),
                    "clock_12h" => self.switch(row, right, id, v.clock_12h, PanelCommand::ToggleClock12h),
                    "globe_city" => self.stepper(
                        dc,
                        ctrl,
                        id,
                        presets::globe_city_name(v.globe_city, v.lang),
                        PanelCommand::GlobeCityStep(-1),
                        PanelCommand::GlobeCityStep(1),
                        f_body,
                        f_small,
                    ),
                    "sleep" => {
                        let opts = if en {
                            [("off", SleepMode::Off), ("games", SleepMode::Fullscreen), ("maximized", SleepMode::Maximized), ("any", SleepMode::AnyWindow)]
                        } else {
                            [("выкл", SleepMode::Off), ("игры", SleepMode::Fullscreen), ("развёрнутые", SleepMode::Maximized), ("любые", SleepMode::AnyWindow)]
                        };
                        self.segmented(dc, ctrl, id, &opts, sm, f_small, PanelCommand::SetSleepMode);
                    }
                    "media_style" => {
                        let opts = if en {
                            [("pixel art", false), ("ascii art", true)]
                        } else {
                            [("пиксель-арт", false), ("ascii-арт", true)]
                        };
                        self.segmented(dc, ctrl, id, &opts, v.media_ascii, f_small, PanelCommand::SetMediaAscii);
                    }
                    "media_tint" => {
                        let cur = v.media_tint.unwrap_or(0xFFFFFF);
                        self.color_chip(row, right, id, cur, picker_target == Some(PICKER_MEDIA_TINT), PanelCommand::TogglePicker(PICKER_MEDIA_TINT));
                        picker_here = Some((PICKER_MEDIA_TINT, cur, 0xFFFFFF, usize::MAX));
                    }
                    "bg" => {
                        let cur = v.bg.unwrap_or(presets::DEFAULT_BG);
                        self.color_chip(row, right, id, cur, picker_target == Some(PICKER_BG), PanelCommand::TogglePicker(PICKER_BG));
                        picker_here = Some((PICKER_BG, cur, presets::DEFAULT_BG, usize::MAX));
                    }
                    "desk" => {
                        let cur = v.desk.unwrap_or(DEFAULT_DESK);
                        self.color_chip(row, right, id, cur, picker_target == Some(PICKER_DESK), PanelCommand::TogglePicker(PICKER_DESK));
                        picker_here = Some((PICKER_DESK, cur, DEFAULT_DESK, usize::MAX));
                    }
                    "lyrics" => self.switch(row, right, id, v.lyrics_on, PanelCommand::ToggleLyrics),
                    "glow_str" => self.stepper(
                        dc,
                        ctrl,
                        id,
                        &format!("{}%", v.lyric_glow),
                        PanelCommand::LyricGlowStep(-25),
                        PanelCommand::LyricGlowStep(25),
                        f_body,
                        f_small,
                    ),
                    "glow_col" => {
                        let cur = v.lyric_glow_color.unwrap_or(DEFAULT_LYRIC_GLOW);
                        self.color_chip(row, right, id, cur, picker_target == Some(PICKER_LYRIC), PanelCommand::TogglePicker(PICKER_LYRIC));
                        picker_here = Some((PICKER_LYRIC, cur, DEFAULT_LYRIC_GLOW, usize::MAX));
                    }
                    "island_on" => self.switch(row, right, id, isl, PanelCommand::ToggleDynamicIsland),
                    "island_in" => {
                        let opts = if en {
                            [("eq", IslandContent::Eq), ("lyrics", IslandContent::Lyrics), ("track", IslandContent::Track), ("combo", IslandContent::Combo)]
                        } else {
                            [("экв", IslandContent::Eq), ("лирики", IslandContent::Lyrics), ("трек", IslandContent::Track), ("комбо", IslandContent::Combo)]
                        };
                        self.segmented(dc, ctrl, id, &opts, ic, f_small, PanelCommand::SetIslandContent);
                    }
                    "island_bass" => self.switch(row, right, id, ib, PanelCommand::ToggleIslandBass),
                    "island_smart" => self.switch(row, right, id, v.island_smart, PanelCommand::ToggleIslandSmart),
                    "island_hide" => self.switch(row, right, id, ihide, PanelCommand::ToggleIslandAutoHide),
                    "island_style" => {
                        let opts = if en {
                            [("pill", IslandStyle::Pill), ("notch", IslandStyle::Notch)]
                        } else {
                            [("капсула", IslandStyle::Pill), ("чёлка", IslandStyle::Notch)]
                        };
                        self.segmented(dc, ctrl, id, &opts, ist, f_small, PanelCommand::SetIslandStyle);
                    }
                    "island_theme" => {
                        let opts = if en {
                            [("dark", IslandTheme::Dark), ("wallpaper", IslandTheme::Adaptive), ("oled", IslandTheme::Oled)]
                        } else {
                            [("тёмная", IslandTheme::Dark), ("под обои", IslandTheme::Adaptive), ("oled", IslandTheme::Oled)]
                        };
                        self.segmented(dc, ctrl, id, &opts, ith, f_small, PanelCommand::SetIslandTheme);
                    }
                    "island_size" => {
                        let opts = if en {
                            [("mini", IslandSize::Small), ("medium", IslandSize::Medium), ("large", IslandSize::Large), ("max", IslandSize::Max)]
                        } else {
                            [("мини", IslandSize::Small), ("средний", IslandSize::Medium), ("большой", IslandSize::Large), ("макс", IslandSize::Max)]
                        };
                        self.segmented(dc, ctrl, id, &opts, isz, f_small, PanelCommand::SetIslandSize);
                    }
                    "lyrics_off" => {
                        let off = v.lyrics_offset.unwrap_or(0.0);
                        let fmt = if en { format!("{:+.2} s", off) } else { format!("{:+.2} с", off) };
                        self.stepper(
                            dc,
                            ctrl,
                            id,
                            &fmt,
                            PanelCommand::LyricsNudge(-0.25),
                            PanelCommand::LyricsNudge(0.25),
                            f_body,
                            f_small,
                        );
                    }
                    "hide_icons" => self.switch(row, right, id, v.hide_icons, PanelCommand::ToggleDesktopIcons),
                    "clear_tb" => {
                        let on = v.taskbar_style == TaskbarStyle::Clear;
                        let next = if on { TaskbarStyle::Normal } else { TaskbarStyle::Clear };
                        self.switch(row, right, id, on, PanelCommand::SetTaskbarStyle(next));
                    }
                    "autostart" => self.switch(row, right, id, v.autostart, PanelCommand::ToggleAutostart),
                    "updates" => {
                        let (lbl, col, cmd_opt) = if let Some((tag, url)) = v.update.available_update() {
                            match v.update.install_state {
                                InstallState::Downloading(pct) => (
                                    if en {
                                        format!("updating... {}%", pct)
                                    } else {
                                        format!("обновление... {}%", pct)
                                    },
                                    rgb(120, 180, 255),
                                    None,
                                ),
                                InstallState::Installing => (
                                    t("перезапуск...", "restarting...").to_string(),
                                    rgb(120, 180, 255),
                                    None,
                                ),
                                InstallState::Failed => (
                                    t("ошибка · github ↗", "failed · github ↗").to_string(),
                                    DANGER,
                                    Some(PanelCommand::OpenUrl(url.to_string())),
                                ),
                                InstallState::Idle => {
                                    if v.update.can_one_click_install() {
                                        (
                                            if en {
                                                format!("{} · update now", tag)
                                            } else {
                                                format!("{} · обновить", tag)
                                            },
                                            rgb(120, 180, 255),
                                            Some(PanelCommand::InstallUpdate),
                                        )
                                    } else {
                                        (
                                            if en {
                                                format!("{} · download ↗", tag)
                                            } else {
                                                format!("{} · скачать ↗", tag)
                                            },
                                            rgb(120, 180, 255),
                                            Some(PanelCommand::OpenUrl(url.to_string())),
                                        )
                                    }
                                }
                            }
                        } else {
                            let s = match v.update.status {
                                CheckStatus::Checking => {
                                    t("проверка...", "checking...").to_string()
                                }
                                CheckStatus::Checked => {
                                    if en {
                                        format!("v{} · up to date", CURRENT_VERSION)
                                    } else {
                                        format!("v{} · актуально", CURRENT_VERSION)
                                    }
                                }
                                CheckStatus::Offline => {
                                    if en {
                                        format!("v{} · offline (retry)", CURRENT_VERSION)
                                    } else {
                                        format!("v{} · нет сети (повтор)", CURRENT_VERSION)
                                    }
                                }
                                CheckStatus::Idle => {
                                    if en {
                                        format!("v{} · check", CURRENT_VERSION)
                                    } else {
                                        format!("v{} · проверить", CURRENT_VERSION)
                                    }
                                }
                            };
                            (s, SOFT, Some(PanelCommand::CheckUpdates))
                        };
                        let bw = text_width(dc, &lbl, f_small).max(self.px(60));
                        let brc = RECT { left: right - bw, top: row.top, right, bottom: row.bottom };
                        if let Some(cmd) = cmd_opt {
                            self.text_button(dc, brc, &lbl, f_small, col, cmd, DT_RIGHT);
                        } else {
                            text(dc, brc, &lbl, col, f_small, DT_RIGHT);
                        }
                    }
                    _ => {
                        let i = active_preset.unwrap_or(0);
                        let cur = presets::ink_of(i);
                        self.color_chip(row, right, id, cur, picker_target == Some(PICKER_INK), PanelCommand::TogglePicker(PICKER_INK));
                        picker_here = Some((PICKER_INK, cur, presets::pack(PRESETS[i].3), i));
                    }
                }
                y += row_h;
                if let Some((target, cur, def, preset)) = picker_here {
                    let open = picker_target == Some(target);
                    let k = self.anim(key_of("picker", &target.to_string()), if open { 1.0 } else { 0.0 });
                    let ph = (picker_full as f32 * k).round() as i32;
                    if ph > 0 {
                        let area = RECT { left: x0, top: y, right, bottom: y + picker_full };
                        let saved = self.clip;
                        if let Some(c) = intersect(&RECT { bottom: y + ph, ..area }, &saved) {
                            self.set_clip(dc, c);
                            if open {
                                self.paint_picker(dc, area, cur, def, preset, f_small, v.lang);
                            }
                            self.set_clip(dc, saved);
                        }
                        y += ph;
                    }
                }
                if ri != last {
                    self.fill_rect(RECT { left: x0, top: y - 1, right, bottom: y }, HAIR);
                }
            }
        }

        y += self.px(16);
        let bh = self.px(28);
        let armed = self.reset_armed.is_some_and(|t| t.elapsed().as_secs_f32() < 3.0);
        let reset = if armed {
            t("точно сбросить?", "confirm reset?")
        } else {
            t("сбросить", "reset")
        };
        let mut bx = x0;
        for (lbl, cmd, hot) in [
            (t("перезапустить", "restart"), PanelCommand::Restart, TEXT),
            (t("лог", "log"), PanelCommand::OpenLog, TEXT),
            (reset, PanelCommand::ResetSettings, DANGER),
        ] {
            let bw = text_width(dc, lbl, f_small);
            let rc = RECT { left: bx, top: y, right: bx + bw, bottom: y + bh };
            if armed && hot == DANGER {
                text(dc, rc, lbl, DANGER, f_small, DT_LEFT);
                self.hit(rc, key_of("tb", "reset_confirm"), cmd);
            } else {
                self.text_button(dc, rc, lbl, f_small, hot, cmd, DT_LEFT);
            }
            bx += bw + self.px(24);
        }
        let quit_lbl = t("выйти", "quit");
        let ew = text_width(dc, quit_lbl, f_small);
        self.text_button(dc, RECT { left: right - ew, top: y, right, bottom: y + bh }, quit_lbl, f_small, DANGER, PanelCommand::Exit, DT_RIGHT);
        y += bh + self.px(16);
        self.paint_scrollbar(view, y + off - hdr_h, right + self.px(9));
    }
}

impl Drop for ControlPanel {
    fn drop(&mut self) {
        self.release_buf();
        self.release_fonts();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hsv_roundtrip() {
        for c in [(255u8, 0u8, 0u8), (12, 200, 90), (40, 40, 40), (255, 255, 255), (0, 0, 0), (150, 190, 255)] {
            let (h, s, v) = rgb_to_hsv(c);
            let back = hsv_to_rgb(h, s, v);
            assert!((back.0 as i32 - c.0 as i32).abs() <= 1 && (back.1 as i32 - c.1 as i32).abs() <= 1 && (back.2 as i32 - c.2 as i32).abs() <= 1, "{:?} {:?}", c, back);
        }
    }

    #[test]
    fn rose_thumb_renders_vivid_3d_petals() {
        let px = rose_thumb_source(6.0, false);
        assert_eq!(px.len(), TW * TH);
        let rose_pixels = px.iter().filter(|p| p[0] > 140.0 && p[0] > p[1] * 1.4).count();
        assert!(rose_pixels > 250, "expected rich 3D rose pixels, got {rose_pixels}");
    }
}
