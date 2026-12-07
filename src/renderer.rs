use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::time::Instant;

use windows_sys::Win32::Foundation::{HWND, RECT, SIZE, SYSTEMTIME};
use windows_sys::Win32::System::SystemInformation::GetLocalTime;
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS,
    COLORONCOLOR, CreateCompatibleDC, CreateDIBSection, CreateFontW, CreatePen, CreateSolidBrush,
    DEFAULT_CHARSET, DIB_RGB_COLORS, DeleteDC, DeleteObject, DrawTextW, DT_LEFT, DT_NOPREFIX,
    DT_SINGLELINE, DT_VCENTER, ETO_CLIPPED, ETO_OPAQUE, ExtTextOutW, FF_MODERN, FIXED_PITCH,
    FillRect, FrameRect, GdiFlush, GetDC, GetTextMetricsW, HBITMAP, HBRUSH, HDC, HFONT, HGDIOBJ,
    HPEN, IntersectClipRect, GetTextExtentPoint32W, LineTo, MoveToEx, OPAQUE, PS_SOLID, ReleaseDC, RestoreDC, SRCCOPY,
    SaveDC, SelectObject, SetBkColor, SetBkMode, SetStretchBltMode, SetTextColor, StretchBlt,
    TEXTMETRICW, TRANSPARENT,
};

use crate::config::Lang;
use crate::desktop::{DesktopLayout, MonitorLocalRect, SecondMonitorMode};
use crate::terminal::{Cell, DEFAULT_BG, TerminalBuffer, rgb};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DisplayMode {
    CmdWindow,
    Fullscreen,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FontPreset {
    UltraHd,
    Small,
    Medium,
    Large,
}

impl FontPreset {
    pub fn base_px(self) -> i32 {
        match self {
            FontPreset::UltraHd => 8,
            FontPreset::Small => 10,
            FontPreset::Medium => 14,
            FontPreset::Large => 18,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum IslandSize {
    Small,
    Medium,
    Large,
    Max,
}

impl IslandSize {
    pub fn factor(self) -> f32 {
        match self {
            IslandSize::Small => 0.80,
            IslandSize::Medium => 1.00,
            IslandSize::Large => 1.28,
            IslandSize::Max => 1.58,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum IslandStyle {
    Pill,
    Notch,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum IslandTheme {
    #[default]
    Dark,
    Adaptive,
    Oled,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum IslandContent {
    Eq,
    Lyrics,
    Track,
    Combo,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct LyricStyle {
    pub glow_pct: u32,
    pub glow_color: Option<u32>,
}

impl Default for LyricStyle {
    fn default() -> Self {
        Self {
            glow_pct: 100,
            glow_color: None,
        }
    }
}

pub struct MonitorRenderSlot<'a> {
    pub buf: &'a TerminalBuffer,
    pub track_label: Option<&'a str>,
    pub track_progress: Option<f32>,
    pub lyric: Option<&'a str>,
    pub lyric_track: Option<&'a str>,
    pub lyric_sung: f32,
    pub lyric_note: bool,
    pub media_playing: bool,
    pub titlebar_lyrics: bool,
    pub island_on: bool,
    pub island_size: IslandSize,
    pub island_style: IslandStyle,
    pub island_theme: IslandTheme,
    pub island_content: IslandContent,
    pub island_bass: bool,
    pub bass: f32,
    pub bass_punch: f32,
    pub mid: f32,
    pub high: f32,
    pub paused: bool,
    pub mode: DisplayMode,
}

const TITLEBAR_BG: u32 = rgb(28, 29, 34);
const AMBIENT_CMD_TITLES: [&str; 8] = [
    "session: infinite loop",               // 00:00 - 02:59
    "root@desktop:~# daydreaming",          // 03:00 - 05:59
    "tty0 // live desktop stream",          // 06:00 - 08:59
    "kernel.idle — zero packets dropped",   // 09:00 - 11:59
    "ttywall // visual telemetry",          // 12:00 - 14:59
    "[SYS] calm state · frame locked",      // 15:00 - 17:59
    "daemon: keeping the vibes alive",      // 18:00 - 20:59
    "dev/urandom > atmosphere",             // 21:00 - 23:59
];

#[inline]
pub fn ambient_cmd_title_slot() -> u8 {
    let mut st: SYSTEMTIME = unsafe { zeroed() };
    unsafe { GetLocalTime(&mut st) };
    ((st.wHour / 3) % 8) as u8
}

#[inline]
pub fn ambient_cmd_title_for_slot(slot: u8) -> &'static str {
    AMBIENT_CMD_TITLES[(slot as usize) % AMBIENT_CMD_TITLES.len()]
}

#[inline]
pub fn ambient_cmd_title() -> &'static str {
    ambient_cmd_title_for_slot(ambient_cmd_title_slot())
}

#[inline]
fn ease(cur: &mut f32, target: f32, dt: f32, speed: f32) -> bool {
    let d = target - *cur;
    if d.abs() < 0.002 {
        *cur = target;
        return false;
    }
    *cur += d * (1.0 - (-dt * speed).exp());
    true
}

#[inline]
fn lerp_rgb(a: u32, b: u32, t: f32) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let ch = |s: u32| -> u32 {
        let x = ((a >> s) & 0xFF) as f32;
        let y = ((b >> s) & 0xFF) as f32;
        ((x + (y - x) * t).round() as u32) << s
    };
    ch(0) | ch(8) | ch(16)
}

#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0).max(0.001)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline(always)]
const fn colorref_to_bgra(c: u32) -> u32 {
    let r = c & 0xFF;
    let g = (c >> 8) & 0xFF;
    let b = (c >> 16) & 0xFF;
    0xFF00_0000 | (r << 16) | (g << 8) | b
}

#[inline(always)]
const fn blend_u8(bg: u32, fg: u32, alpha: u32) -> u32 {
    let t = bg * (255 - alpha) + fg * alpha;
    (t + 1 + (t >> 8)) >> 8
}

struct GlyphAtlas {
    scratch_dc: HDC,
    scratch_bmp: HBITMAP,
    scratch_old_bmp: HGDIOBJ,
    scratch_bits: *mut u32,
    cell_w: i32,
    cell_h: i32,
    ascii_lut: [u32; 256],
    unicode_map: HashMap<char, u32>,
    glyph_cov: Vec<[u8; 3]>,
    glyph_blank: Vec<bool>,
}

impl GlyphAtlas {
    fn new() -> Self {
        Self {
            scratch_dc: 0,
            scratch_bmp: 0,
            scratch_old_bmp: 0,
            scratch_bits: null_mut(),
            cell_w: 0,
            cell_h: 0,
            ascii_lut: [u32::MAX; 256],
            unicode_map: HashMap::with_capacity(128),
            glyph_cov: Vec::with_capacity(128 * 180),
            glyph_blank: Vec::with_capacity(128),
        }
    }

    unsafe fn reset(&mut self) {
        if self.scratch_dc != 0 {
            if self.scratch_old_bmp != 0 {
                SelectObject(self.scratch_dc, self.scratch_old_bmp);
                self.scratch_old_bmp = 0;
            }
            if self.scratch_bmp != 0 {
                DeleteObject(self.scratch_bmp);
                self.scratch_bmp = 0;
            }
            DeleteDC(self.scratch_dc);
            self.scratch_dc = 0;
        }
        self.scratch_bits = null_mut();
        self.cell_w = 0;
        self.cell_h = 0;
        self.ascii_lut.fill(u32::MAX);
        self.unicode_map.clear();
        self.glyph_cov.clear();
        self.glyph_blank.clear();
    }

    unsafe fn init_scratch(&mut self, ref_dc: HDC, font: HFONT, cw: i32, ch_h: i32) {
        self.reset();
        let cw = cw.max(1);
        let ch_h = ch_h.max(1);
        let dc = CreateCompatibleDC(ref_dc);
        if dc == 0 {
            return;
        }
        let mut bmi: BITMAPINFO = zeroed();
        bmi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = cw;
        bmi.bmiHeader.biHeight = -ch_h;
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB;

        let mut bits_ptr: *mut c_void = null_mut();
        let bmp = CreateDIBSection(dc, &bmi, DIB_RGB_COLORS, &mut bits_ptr, 0, 0);
        if bmp == 0 || bits_ptr.is_null() {
            if bmp != 0 {
                DeleteObject(bmp);
            }
            DeleteDC(dc);
            return;
        }
        self.scratch_old_bmp = SelectObject(dc, bmp);
        SelectObject(dc, font);
        SetBkMode(dc, OPAQUE as i32);
        SetBkColor(dc, 0x0000_0000);
        SetTextColor(dc, 0x00FF_FFFF);
        self.scratch_dc = dc;
        self.scratch_bmp = bmp;
        self.scratch_bits = bits_ptr.cast::<u32>();
        self.cell_w = cw;
        self.cell_h = ch_h;
    }

    #[inline]
    unsafe fn get_or_rasterize(&mut self, ch: char) -> Option<(usize, bool)> {
        let code = ch as u32;
        let existing = if code < 256 {
            let idx = self.ascii_lut[code as usize];
            if idx != u32::MAX {
                Some(idx as usize)
            } else {
                None
            }
        } else {
            self.unicode_map.get(&ch).map(|&v| v as usize)
        };

        if let Some(id) = existing {
            let stride = (self.cell_w * self.cell_h) as usize;
            return Some((id * stride, self.glyph_blank[id]));
        }

        if self.scratch_dc == 0 || self.scratch_bits.is_null() {
            return None;
        }

        let count = (self.cell_w * self.cell_h) as usize;
        std::slice::from_raw_parts_mut(self.scratch_bits, count).fill(0);

        let mut enc = [0u16; 2];
        let utf16 = ch.encode_utf16(&mut enc);
        let rc = RECT {
            left: 0,
            top: 0,
            right: self.cell_w,
            bottom: self.cell_h,
        };
        ExtTextOutW(
            self.scratch_dc,
            0,
            0,
            ETO_OPAQUE | ETO_CLIPPED,
            &rc,
            utf16.as_ptr(),
            utf16.len() as u32,
            null(),
        );
        GdiFlush();

        let pixels = std::slice::from_raw_parts(self.scratch_bits, count);
        let off = self.glyph_cov.len();
        let mut all_zero = true;
        self.glyph_cov.reserve(count);
        for &px in pixels {
            let cr = ((px >> 16) & 0xFF) as u8;
            let cg = ((px >> 8) & 0xFF) as u8;
            let cb = (px & 0xFF) as u8;
            if (cr | cg | cb) != 0 {
                all_zero = false;
            }
            self.glyph_cov.push([cr, cg, cb]);
        }

        let id = self.glyph_blank.len();
        self.glyph_blank.push(all_zero);
        if code < 256 {
            self.ascii_lut[code as usize] = id as u32;
        } else {
            self.unicode_map.insert(ch, id as u32);
        }
        Some((off, all_zero))
    }
}

struct SlotFonts {
    term_font: HFONT,
    ui_font: HFONT,
    ui_font_hi: HFONT,
    font_px: i32,
    dpi: u32,
    cell_w: i32,
    cell_h: i32,
    atlas: GlyphAtlas,
}

impl SlotFonts {
    fn new() -> Self {
        Self {
            term_font: 0,
            ui_font: 0,
            ui_font_hi: 0,
            font_px: 0,
            dpi: 0,
            cell_w: 8,
            cell_h: 14,
            atlas: GlyphAtlas::new(),
        }
    }

    fn titlebar_height(&self) -> i32 {
        ((28.0 * (self.dpi.max(96) as f32 / 96.0)).round() as i32).max(24)
    }

    unsafe fn release(&mut self) {
        self.atlas.reset();
        if self.term_font != 0 {
            DeleteObject(self.term_font);
            self.term_font = 0;
        }
        if self.ui_font != 0 {
            DeleteObject(self.ui_font);
            self.ui_font = 0;
        }
        if self.ui_font_hi != 0 {
            DeleteObject(self.ui_font_hi);
            self.ui_font_hi = 0;
        }
    }
}

struct LyricScratch {
    dc: HDC,
    bmp: HBITMAP,
    old_bmp: HGDIOBJ,
    bits: *mut u32,
    w: i32,
    h: i32,
    src_glow: Vec<f32>,
    blur_tmp: Vec<f32>,
    glow: Vec<f32>,
}

impl LyricScratch {
    fn new() -> Self {
        Self {
            dc: 0,
            bmp: 0,
            old_bmp: 0,
            bits: null_mut(),
            w: 0,
            h: 0,
            src_glow: Vec::new(),
            blur_tmp: Vec::new(),
            glow: Vec::new(),
        }
    }

    unsafe fn release(&mut self) {
        if self.dc != 0 {
            if self.old_bmp != 0 {
                SelectObject(self.dc, self.old_bmp);
                self.old_bmp = 0;
            }
            if self.bmp != 0 {
                DeleteObject(self.bmp);
                self.bmp = 0;
            }
            DeleteDC(self.dc);
            self.dc = 0;
        }
        self.bits = null_mut();
        self.w = 0;
        self.h = 0;
    }

    unsafe fn ensure(&mut self, ref_dc: HDC, need_w: i32, need_h: i32) -> bool {
        let need_w = need_w.max(1);
        let need_h = need_h.max(1);
        if self.dc != 0 && !self.bits.is_null() && self.w >= need_w && self.h >= need_h {
            return true;
        }
        let alloc_w = need_w.max(self.w).max(256);
        let alloc_h = need_h.max(self.h).max(32);
        self.release();
        let dc = CreateCompatibleDC(ref_dc);
        if dc == 0 {
            return false;
        }
        let mut bmi: BITMAPINFO = zeroed();
        bmi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = alloc_w;
        bmi.bmiHeader.biHeight = -alloc_h;
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB;
        let mut bits_ptr: *mut c_void = null_mut();
        let bmp = CreateDIBSection(dc, &bmi, DIB_RGB_COLORS, &mut bits_ptr, 0, 0);
        if bmp == 0 || bits_ptr.is_null() {
            if bmp != 0 {
                DeleteObject(bmp);
            }
            DeleteDC(dc);
            return false;
        }
        self.old_bmp = SelectObject(dc, bmp);
        self.dc = dc;
        self.bmp = bmp;
        self.bits = bits_ptr.cast::<u32>();
        self.w = alloc_w;
        self.h = alloc_h;
        true
    }
}

struct TitleAnim {
    cur_track: String,
    cur_text: String,
    cur_note: bool,
    cur_target_px: f32,
    cur_sung_px: f32,
    prev_track: String,
    prev_text: String,
    prev_note: bool,
    prev_sung_px: f32,
    line_fade: f32,
    glow_a: f32,
    note_phase: f32,
    last_sung_chars: f32,
    last_paused: bool,
    last_tick: Option<Instant>,
    has_lyric: bool,
    active_anim: bool,
}

impl TitleAnim {
    fn new() -> Self {
        Self {
            cur_track: String::new(),
            cur_text: String::new(),
            cur_note: false,
            cur_target_px: 0.0,
            cur_sung_px: 0.0,
            prev_track: String::new(),
            prev_text: String::new(),
            prev_note: false,
            prev_sung_px: 0.0,
            line_fade: 1.0,
            glow_a: 0.0,
            note_phase: 0.0,
            last_sung_chars: -1.0,
            last_paused: false,
            last_tick: None,
            has_lyric: false,
            active_anim: false,
        }
    }

    fn reset(&mut self) {
        self.line_fade = 1.0;
        self.prev_track.clear();
        self.prev_text.clear();
        self.active_anim = false;
        self.last_tick = None;
    }

    fn is_idle_plain(&self) -> bool {
        !self.has_lyric
            && self.prev_text.is_empty()
            && self.prev_track.is_empty()
            && self.line_fade >= 0.998
            && self.glow_a <= 0.002
    }
}

struct IslandAnim {
    on: bool,
    alpha: f32,
    size: IslandSize,
    style: IslandStyle,
    theme: IslandTheme,
    content: IslandContent,
    bass_move: bool,
    text_key: String,
    extra_w: f32,
    bass: f32,
    punch: f32,
    mid: f32,
    high: f32,
    wave: f32,
    prog_q: i32,
    body_rgb: [f32; 3],
    accent_rgb: [f32; 3],
    theme_init: bool,
    last_tick: Option<Instant>,
    active_anim: bool,
}

impl IslandAnim {
    fn new() -> Self {
        Self {
            on: false,
            alpha: 0.0,
            size: IslandSize::Medium,
            style: IslandStyle::Pill,
            theme: IslandTheme::Dark,
            content: IslandContent::Eq,
            bass_move: true,
            text_key: String::new(),
            extra_w: 0.0,
            bass: 0.0,
            punch: 0.0,
            mid: 0.0,
            high: 0.0,
            wave: 0.0,
            prog_q: -1,
            body_rgb: [15.0, 16.0, 19.0],
            accent_rgb: [208.0, 214.0, 226.0],
            theme_init: false,
            last_tick: None,
            active_anim: false,
        }
    }

    fn reset(&mut self) {
        self.extra_w = 0.0;
        self.last_tick = None;
        self.active_anim = false;
    }

    #[allow(clippy::too_many_arguments)]
    fn update(
        &mut self,
        on: bool,
        size: IslandSize,
        style: IslandStyle,
        theme: IslandTheme,
        content: IslandContent,
        bass_move: bool,
        text_key: &str,
        target_extra_w: f32,
        progress: Option<f32>,
        adaptive_palette: Option<([f32; 3], [f32; 3])>,
        bass_in: f32,
        punch_in: f32,
        mid_in: f32,
        high_in: f32,
    ) -> bool {
        let now = Instant::now();
        let dt = self
            .last_tick
            .map_or(1.0 / 60.0, |p| now.duration_since(p).as_secs_f32().clamp(0.001, 0.05));
        self.last_tick = Some(now);

        let pq = progress.map_or(-1, |p| (p.clamp(0.0, 1.0) * 240.0).round() as i32);
        let text_changed = content != IslandContent::Eq && (self.text_key != text_key || self.prog_q != pq);
        self.prog_q = if content == IslandContent::Eq { -1 } else { pq };
        let shape_changed = self.size != size
            || self.style != style
            || self.theme != theme
            || self.content != content
            || self.bass_move != bass_move
            || self.on != on
            || text_changed;
        self.size = size;
        self.style = style;
        self.theme = theme;
        self.content = content;
        self.bass_move = bass_move;
        if text_changed {
            self.text_key.clear();
            self.text_key.push_str(text_key);
        } else if content == IslandContent::Eq && !self.text_key.is_empty() {
            self.text_key.clear();
        }
        self.on = on;

        let mut busy = ease(&mut self.alpha, if on { 1.0 } else { 0.0 }, dt, 14.0);
        let tw = if on && content != IslandContent::Eq { target_extra_w.max(0.0) } else { 0.0 };
        busy |= ease(&mut self.extra_w, tw, dt, 10.0);
        let want_audio = on && (matches!(content, IslandContent::Eq | IslandContent::Combo) || bass_move);
        let (tb, tp, tm, th) = if want_audio {
            (bass_in.clamp(0.0, 1.0), punch_in.clamp(0.0, 1.0), mid_in.clamp(0.0, 1.0), high_in.clamp(0.0, 1.0))
        } else {
            (0.0, 0.0, 0.0, 0.0)
        };
        let atk = |cur: &mut f32, target: f32, sp_up: f32, sp_dn: f32| -> bool {
            let sp = if target > *cur { sp_up } else { sp_dn };
            ease(cur, target, dt, sp)
        };
        busy |= atk(&mut self.bass, tb, 32.0, 11.0);
        busy |= atk(&mut self.punch, tp, 38.0, 13.0);
        busy |= atk(&mut self.mid, tm, 24.0, 10.0);
        busy |= atk(&mut self.high, th, 24.0, 10.0);
        if self.alpha > 0.01 && want_audio && (self.bass > 0.01 || self.punch > 0.01) {
            self.wave = (self.wave + dt * (5.0 + 9.0 * self.punch)) % std::f32::consts::TAU;
            busy = true;
        }
        if let Some((target_body, target_acc)) = adaptive_palette {
            if !self.theme_init {
                self.body_rgb = target_body;
                self.accent_rgb = target_acc;
                self.theme_init = true;
            } else {
                let mut color_busy = false;
                for k in 0..3 {
                    let db = target_body[k] - self.body_rgb[k];
                    if db.abs() > 0.25 {
                        self.body_rgb[k] += db * (1.0 - (-dt * 5.5).exp());
                        color_busy = true;
                    } else {
                        self.body_rgb[k] = target_body[k];
                    }
                    let da = target_acc[k] - self.accent_rgb[k];
                    if da.abs() > 0.25 {
                        self.accent_rgb[k] += da * (1.0 - (-dt * 5.5).exp());
                        color_busy = true;
                    } else {
                        self.accent_rgb[k] = target_acc[k];
                    }
                }
                busy |= color_busy;
            }
        }
        self.active_anim = busy;
        busy || shape_changed
    }
}

/// Samples the active terminal wallpaper buffer into a `(dark_body_rgb, bright_accent_rgb)` pair
/// so `IslandTheme::Adaptive` matches any preset, `.bat`, photo, GIF, or MP4 wallpaper.
fn sample_wallpaper_palette(buf: &TerminalBuffer) -> ([f32; 3], [f32; 3]) {
    if buf.cols == 0 || buf.rows == 0 || buf.cells.is_empty() {
        return ([15.0, 16.0, 19.0], [208.0, 214.0, 226.0]);
    }
    let sx_cnt = 10usize.min(buf.cols);
    let sy_cnt = 6usize.min(buf.rows);
    let mut sum = [0.0f32; 3];
    let mut w_sum = 0.0f32;
    let mut acc_sum = [0.0f32; 3];
    let mut acc_w = 0.0f32;

    for iy in 0..sy_cnt {
        let y = ((iy * 2 + 1) * buf.rows) / (sy_cnt * 2);
        for ix in 0..sx_cnt {
            let x = ((ix * 2 + 1) * buf.cols) / (sx_cnt * 2);
            let c = buf.cells[y * buf.cols + x];
            let br = (c.bg & 0xff) as f32;
            let bg = ((c.bg >> 8) & 0xff) as f32;
            let bb = ((c.bg >> 16) & 0xff) as f32;
            let fr = (c.fg & 0xff) as f32;
            let fg = ((c.fg >> 8) & 0xff) as f32;
            let fb = ((c.fg >> 16) & 0xff) as f32;

            let k = match c.ch {
                ' ' => 0.0,
                '░' => 0.25,
                '▒' | '▀' | '▄' => 0.5,
                '▓' => 0.75,
                '█' => 1.0,
                _ => 0.45,
            };
            let r = br + (fr - br) * k;
            let g = bg + (fg - bg) * k;
            let b = bb + (fb - bb) * k;
            let lum = 0.299 * r + 0.587 * g + 0.114 * b;
            let w = 0.25 + (lum / 255.0).clamp(0.0, 1.0);
            sum[0] += r * w;
            sum[1] += g * w;
            sum[2] += b * w;
            w_sum += w;

            let max_c = r.max(g).max(b);
            let min_c = r.min(g).min(b);
            let sat = max_c - min_c;
            if max_c > 18.0 {
                let aw = (sat + 10.0) * (0.3 + lum / 255.0);
                acc_sum[0] += r * aw;
                acc_sum[1] += g * aw;
                acc_sum[2] += b * aw;
                acc_w += aw;
            }
        }
    }

    let avg = if w_sum > 0.0 {
        [sum[0] / w_sum, sum[1] / w_sum, sum[2] / w_sum]
    } else {
        [15.0, 16.0, 19.0]
    };
    let avg_lum = (0.299 * avg[0] + 0.587 * avg[1] + 0.114 * avg[2]).max(1.0);

    // Keep the island backdrop rich and dark (16..38 lum) so white track/lyrics always stay crisp,
    // while boosting color tint so it visibly tracks the wallpaper mood.
    let target_lum = if avg_lum < 12.0 {
        16.0
    } else {
        avg_lum.clamp(16.0, 38.0)
    };
    let lum_scale = target_lum / avg_lum;
    let body = std::array::from_fn(|k| {
        let scaled = avg[k] * lum_scale;
        (target_lum + (scaled - target_lum) * 1.38).clamp(8.0, 56.0)
    });

    let acc_raw = if acc_w > 0.0 {
        [acc_sum[0] / acc_w, acc_sum[1] / acc_w, acc_sum[2] / acc_w]
    } else {
        [208.0, 214.0, 226.0]
    };
    let acc_lum = (0.299 * acc_raw[0] + 0.587 * acc_raw[1] + 0.114 * acc_raw[2]).max(1.0);
    let acc_target = acc_lum.clamp(178.0, 228.0);
    let acc_scale = acc_target / acc_lum;
    let accent = std::array::from_fn(|k| {
        let s = acc_raw[k] * acc_scale;
        (acc_target + (s - acc_target) * 1.18).clamp(90.0, 252.0)
    });

    (body, accent)
}

pub struct GdiRenderer {
    mem_dc: HDC,
    mem_bmp: HBITMAP,
    old_bmp: HGDIOBJ,
    dib_bits: *mut u32,
    width: i32,
    height: i32,

    slots: [SlotFonts; 2],
    prev_cells: [Vec<Cell>; 2],
    prev_dims: [(usize, usize); 2],
    prev_cursor: [(bool, usize, usize); 2],
    prev_banner: [Option<String>; 2],
    prev_title: [String; 2],
    title_anim: [TitleAnim; 2],
    island_anim: [IslandAnim; 2],
    prev_island_rc: [Option<RECT>; 2],
    lyric_scratch: LyricScratch,
    title_txt_rc: [RECT; 2],

    brush_desktop: HBRUSH,
    brush_cmd_bg: HBRUSH,
    brush_black: HBRUSH,
    brush_titlebar: HBRUSH,
    brush_border: HBRUSH,
    brush_error: HBRUSH,
    brush_status: HBRUSH,
    pen_caption: HPEN,

    dirty_rects_buf: Vec<RECT>,
    slot_rects_buf: Vec<RECT>,

    last_gen_0: u64,
    last_gen_1: u64,
    last_mode_0: DisplayMode,
    last_mode_1: DisplayMode,
    last_second_mode: SecondMonitorMode,
    last_paused: bool,
    last_awake: [bool; 2],
    show_title_lyrics: [bool; 2],
    lyric_style: LyricStyle,
    last_lyric_style: LyricStyle,
    lang: Lang,
    last_font_px_0: i32,
    last_font_px_1: i32,
    last_dpi: u32,
    last_size: (i32, i32),
    last_mon_count: usize,
}

impl GdiRenderer {
    pub fn new() -> Self {
        unsafe {
            Self {
                mem_dc: 0,
                mem_bmp: 0,
                old_bmp: 0,
                dib_bits: null_mut(),
                width: 0,
                height: 0,
                slots: [SlotFonts::new(), SlotFonts::new()],
                prev_cells: [Vec::new(), Vec::new()],
                prev_dims: [(0, 0), (0, 0)],
                prev_cursor: [(false, 0, 0), (false, 0, 0)],
                prev_banner: [None, None],
                prev_title: [String::new(), String::new()],
                title_anim: [TitleAnim::new(), TitleAnim::new()],
                island_anim: [IslandAnim::new(), IslandAnim::new()],
                prev_island_rc: [None, None],
                lyric_scratch: LyricScratch::new(),
                title_txt_rc: [RECT { left: 0, top: 0, right: 0, bottom: 0 }; 2],
                brush_desktop: CreateSolidBrush(rgb(10, 12, 16)),
                brush_cmd_bg: CreateSolidBrush(DEFAULT_BG),
                brush_black: CreateSolidBrush(0x0000_0000),
                brush_titlebar: CreateSolidBrush(rgb(28, 29, 34)),
                brush_border: CreateSolidBrush(rgb(62, 64, 74)),
                brush_error: CreateSolidBrush(rgb(96, 22, 28)),
                brush_status: CreateSolidBrush(rgb(32, 36, 46)),
                pen_caption: CreatePen(PS_SOLID as i32, 1, rgb(185, 188, 196)),
                dirty_rects_buf: Vec::with_capacity(32),
                slot_rects_buf: Vec::with_capacity(16),
                last_gen_0: 0,
                last_gen_1: 0,
                last_mode_0: DisplayMode::CmdWindow,
                last_mode_1: DisplayMode::CmdWindow,
                last_second_mode: SecondMonitorMode::Off,
                last_paused: false,
                last_awake: [true, true],
                show_title_lyrics: [true, true],
                lyric_style: LyricStyle::default(),
                last_lyric_style: LyricStyle::default(),
                lang: Lang::En,
                last_font_px_0: 0,
                last_font_px_1: 0,
                last_dpi: 0,
                last_size: (0, 0),
                last_mon_count: 0,
            }
        }
    }

    pub fn set_lang(&mut self, lang: Lang) {
        if self.lang != lang {
            self.lang = lang;
            self.prev_island_rc = [None, None];
        }
    }

    pub fn invalidate_cache(&mut self) {
        self.last_gen_0 = 0;
        self.last_gen_1 = 0;
        self.prev_cells[0].clear();
        self.prev_cells[1].clear();
        self.prev_dims = [(0, 0), (0, 0)];
        self.title_anim[0].reset();
        self.title_anim[1].reset();
        self.island_anim[0].reset();
        self.island_anim[1].reset();
        self.prev_island_rc = [None, None];
    }

    pub fn has_active_title_anim(&self, awake: [bool; 2]) -> bool {
        (awake[0] && (self.title_anim[0].active_anim || self.island_anim[0].active_anim))
            || (awake[1] && (self.title_anim[1].active_anim || self.island_anim[1].active_anim))
    }

    pub fn ensure_fonts(&mut self, hwnd: HWND, preset0: FontPreset, preset1: FontPreset, dpi: u32) {
        let changed0 = self.ensure_slot_fonts(hwnd, 0, preset0, dpi);
        let changed1 = self.ensure_slot_fonts(hwnd, 1, preset1, dpi);
        if changed0 || changed1 {
            self.invalidate_cache();
        }
    }

    fn ensure_slot_fonts(
        &mut self,
        hwnd: HWND,
        slot_idx: usize,
        preset: FontPreset,
        dpi: u32,
    ) -> bool {
        let dpi = dpi.max(96);
        let scaled_px = if preset == FontPreset::UltraHd {
            ((preset.base_px() as f32) * (dpi as f32 / 96.0).min(1.25)).round() as i32
        } else {
            ((preset.base_px() as f32) * (dpi as f32 / 96.0)).round() as i32
        };
        let scaled_px = scaled_px.max(8);
        let slot = &mut self.slots[slot_idx.min(1)];
        if slot.term_font != 0 && slot.font_px == scaled_px && slot.dpi == dpi {
            return false;
        }

        unsafe {
            slot.release();

            let consolas: Vec<u16> = "Consolas\0".encode_utf16().collect();
            slot.term_font = CreateFontW(
                -scaled_px,
                0,
                0,
                0,
                400,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                0,
                CLIP_DEFAULT_PRECIS as u32,
                CLEARTYPE_QUALITY as u32,
                (FIXED_PITCH | FF_MODERN) as u32,
                consolas.as_ptr(),
            );

            let ui_px = ((12.0 * (dpi as f32 / 96.0)).round() as i32).max(11);
            let ui_hi_px = (ui_px * 2).max(22);
            slot.ui_font = crate::panel::make_font(&crate::panel::UI_MONO_FACES, ui_px, 400);
            slot.ui_font_hi = crate::panel::make_font(&crate::panel::UI_MONO_FACES, ui_hi_px, 400);

            let hdc = GetDC(hwnd);
            if hdc != 0 {
                let old = SelectObject(hdc, slot.term_font);
                let mut tm: TEXTMETRICW = zeroed();
                if GetTextMetricsW(hdc, &mut tm) != 0 {
                    slot.cell_w = tm.tmAveCharWidth.max(4);
                    slot.cell_h = (tm.tmHeight + tm.tmExternalLeading).max(8);
                }
                SelectObject(hdc, old);
                slot.atlas
                    .init_scratch(hdc, slot.term_font, slot.cell_w, slot.cell_h);
                ReleaseDC(hwnd, hdc);
            }

            slot.font_px = scaled_px;
            slot.dpi = dpi;
        }
        true
    }

    pub fn slot_aspect(&self, slot_idx: usize, cols: usize, rows: usize) -> f32 {
        let slot = &self.slots[slot_idx.min(1)];
        let w = (cols.max(1) as f32) * (slot.cell_w.max(1) as f32);
        let h = (rows.max(1) as f32) * (slot.cell_h.max(1) as f32);
        (w / h.max(1.0)).max(0.1)
    }

    pub fn compute_grid_for_monitor(
        &self,
        slot_idx: usize,
        mode: DisplayMode,
        mon: &MonitorLocalRect,
    ) -> (u16, u16) {
        let slot = &self.slots[slot_idx.min(1)];
        let area = match mode {
            DisplayMode::CmdWindow => &mon.work_rect,
            DisplayMode::Fullscreen => &mon.monitor_rect,
        };
        let avail_w = (area.right - area.left).max(320);
        let avail_h = (area.bottom - area.top).max(240);

        match mode {
            DisplayMode::CmdWindow => {
                let title_h = slot.titlebar_height();
                let max_cols = ((avail_w - 16) / slot.cell_w).max(40);
                let max_rows = ((avail_h - title_h - 16) / slot.cell_h).max(16);
                let target_cols = ((avail_w * 82) / 100 / slot.cell_w).max(60);
                let target_rows = (((avail_h - title_h) * 84) / 100 / slot.cell_h).max(24);
                let cols = target_cols.min(max_cols).min(720) as u16;
                let rows = target_rows.min(max_rows).min(360) as u16;
                (cols, rows)
            }
            DisplayMode::Fullscreen => {
                let cols = ((avail_w + slot.cell_w - 1) / slot.cell_w).clamp(40, 720) as u16;
                let rows = ((avail_h + slot.cell_h - 1) / slot.cell_h).clamp(16, 360) as u16;
                (cols, rows)
            }
        }
    }

    fn ensure_backbuffer(&mut self, hwnd: HWND, width: i32, height: i32) -> bool {
        let width = width.max(1);
        let height = height.max(1);
        if self.mem_dc != 0
            && !self.dib_bits.is_null()
            && self.width == width
            && self.height == height
        {
            return true;
        }
        unsafe {
            self.release_backbuffer();
            let hdc = GetDC(hwnd);
            if hdc == 0 {
                return false;
            }
            let dc = CreateCompatibleDC(hdc);
            if dc == 0 {
                ReleaseDC(hwnd, hdc);
                return false;
            }
            let mut bmi: BITMAPINFO = zeroed();
            bmi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            bmi.bmiHeader.biWidth = width;
            bmi.bmiHeader.biHeight = -height;
            bmi.bmiHeader.biPlanes = 1;
            bmi.bmiHeader.biBitCount = 32;
            bmi.bmiHeader.biCompression = BI_RGB;

            let mut bits_ptr: *mut c_void = null_mut();
            let bmp = CreateDIBSection(dc, &bmi, DIB_RGB_COLORS, &mut bits_ptr, 0, 0);
            ReleaseDC(hwnd, hdc);

            if bmp == 0 || bits_ptr.is_null() {
                if bmp != 0 {
                    DeleteObject(bmp);
                }
                DeleteDC(dc);
                return false;
            }

            let old = SelectObject(dc, bmp);
            self.mem_dc = dc;
            self.mem_bmp = bmp;
            self.old_bmp = old;
            self.dib_bits = bits_ptr.cast::<u32>();
            self.width = width;
            self.height = height;
            self.invalidate_cache();
            true
        }
    }

    fn release_backbuffer(&mut self) {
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
            self.dib_bits = null_mut();
            self.width = 0;
            self.height = 0;
        }
    }

    pub fn needs_redraw(
        &self,
        gen0: u64,
        gen1: u64,
        mode0: DisplayMode,
        mode1: DisplayMode,
        second_mode: SecondMonitorMode,
        paused: bool,
        awake: [bool; 2],
        lyric_style: LyricStyle,
        layout: &DesktopLayout,
    ) -> bool {
        self.last_gen_0 != gen0
            || self.last_gen_1 != gen1
            || self.last_mode_0 != mode0
            || self.last_mode_1 != mode1
            || self.last_second_mode != second_mode
            || self.last_paused != paused
            || self.last_awake != awake
            || self.last_lyric_style != lyric_style
            || self.last_font_px_0 != self.slots[0].font_px
            || self.last_font_px_1 != self.slots[1].font_px
            || self.last_dpi != self.slots[0].dpi
            || self.last_size != (layout.width, layout.height)
            || self.last_mon_count != layout.monitors.len()
            || self.has_active_title_anim(awake)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render_multi(
        &mut self,
        hwnd: HWND,
        layout: &DesktopLayout,
        second_mode: SecondMonitorMode,
        mode1: DisplayMode,
        island1: bool,
        island1_size: IslandSize,
        island1_style: IslandStyle,
        island1_theme: IslandTheme,
        island1_content: IslandContent,
        island1_bass: bool,
        lyric_style: LyricStyle,
        awake: [bool; 2],
        force_all: bool,
        slot0: &MonitorRenderSlot<'_>,
        slot1: Option<&MonitorRenderSlot<'_>>,
    ) -> &[RECT] {
        self.lyric_style = lyric_style;
        self.dirty_rects_buf.clear();
        if !self.ensure_backbuffer(hwnd, layout.width, layout.height) {
            return &self.dirty_rects_buf;
        }
        let dc = self.mem_dc;
        if dc == 0
            || self.dib_bits.is_null()
            || self.slots[0].term_font == 0
            || layout.monitors.is_empty()
        {
            return &self.dirty_rects_buf;
        }

        let force_full = self.last_gen_0 == 0
            || self.last_mode_0 != slot0.mode
            || self.last_mode_1 != mode1
            || self.last_second_mode != second_mode
            || self.last_paused != slot0.paused
            || self.last_font_px_0 != self.slots[0].font_px
            || self.last_font_px_1 != self.slots[1].font_px
            || self.last_dpi != self.slots[0].dpi
            || self.last_size != (layout.width, layout.height)
            || self.last_mon_count != layout.monitors.len();

        let full_rc = RECT {
            left: 0,
            top: 0,
            right: layout.width,
            bottom: layout.height,
        };

        let sync_split = second_mode == SecondMonitorMode::Sync && layout.monitors.len() >= 2;
        let woke0 = !self.last_awake[0] && awake[0];
        let woke1 = !self.last_awake[1] && awake[1];
        let m0_visible = force_full || force_all || awake[0] || woke0;
        let m1_visible = force_full || force_all || awake[1] || woke1;
        let m0_draw = m0_visible || (sync_split && m1_visible);

        unsafe {
            if force_full {
                self.fill_rect_dib(full_rc, colorref_to_bgra(desk_color()));
                let m0_bg = match slot0.mode {
                    DisplayMode::CmdWindow => desk_color(),
                    DisplayMode::Fullscreen => DEFAULT_BG,
                };
                self.fill_rect_dib(layout.monitors[0].monitor_rect, colorref_to_bgra(m0_bg));
                self.dirty_rects_buf.push(full_rc);
            }

            // Monitor 1
            let m0 = &layout.monitors[0];
            self.slot_rects_buf.clear();
            let sync_lyric = sync_split && island1 && matches!(island1_content, IslandContent::Lyrics | IslandContent::Combo);
            let (m0_full, m0_isl_dirty, m0_isl_under, m0_title_dirty) = if m0_draw {
                self.render_slot_in_monitor(
                    0,
                    dc,
                    m0,
                    slot0,
                    force_full || force_all || woke0 || slot0.buf.all_dirty,
                    sync_split,
                    sync_lyric,
                )
            } else {
                (false, false, false, false)
            };
            if !force_full && m0_visible {
                for &rc in &self.slot_rects_buf {
                    push_coalesced_rect(&mut self.dirty_rects_buf, rc, 24);
                }
            }

            // Monitor 2
            if layout.monitors.len() >= 2 {
                let m1 = &layout.monitors[1];
                match second_mode {
                    SecondMonitorMode::Off => {
                        if force_full {
                            self.fill_rect_dib(m1.monitor_rect, 0xFF00_0000);
                            push_coalesced_rect(&mut self.dirty_rects_buf, m1.monitor_rect, 24);
                        }
                        self.prev_island_rc[1] = None;
                        self.island_anim[1].reset();
                    }
                    SecondMonitorMode::Sync => {
                        if force_full {
                            let m1_bg = match mode1 {
                                DisplayMode::CmdWindow => desk_color(),
                                DisplayMode::Fullscreen => DEFAULT_BG,
                            };
                            self.fill_rect_dib(m1.monitor_rect, colorref_to_bgra(m1_bg));
                        }
                        if m1_visible {
                            let sync_full = force_full || force_all || woke1 || m0_full;
                            let sync_tkey = match island1_content {
                                IslandContent::Eq => "",
                                IslandContent::Lyrics | IslandContent::Combo => slot0.lyric.or(slot0.track_label).unwrap_or(""),
                                IslandContent::Track => slot0.track_label.unwrap_or(""),
                            };
                            let target_extra1 = self.measure_island_extra_w(
                                dc,
                                1,
                                m1,
                                island1,
                                island1_size,
                                island1_content,
                                sync_tkey,
                            );
                            let sync_palette = if island1_theme == IslandTheme::Adaptive {
                                Some(sample_wallpaper_palette(slot0.buf))
                            } else {
                                None
                            };
                            let mut isl1_dirty = self.island_anim[1].update(
                                island1,
                                island1_size,
                                island1_style,
                                island1_theme,
                                island1_content,
                                island1_bass,
                                sync_tkey,
                                target_extra1,
                                slot0.track_progress,
                                sync_palette,
                                slot0.bass,
                                slot0.bass_punch,
                                slot0.mid,
                                slot0.high,
                            );
                            if island1 && matches!(island1_content, IslandContent::Lyrics | IslandContent::Combo) && m0_title_dirty {
                                isl1_dirty = true;
                            }
                            if mode1 == slot0.mode {
                                let s0 = &m0.monitor_rect;
                                let d1 = &m1.monitor_rect;
                                let sw = s0.right - s0.left;
                                let sh = s0.bottom - s0.top;
                                let dw = d1.right - d1.left;
                                let dh = d1.bottom - d1.top;
                                if sw == dw && sh == dh {
                                    let dx_off = d1.left - s0.left;
                                    let dy_off = d1.top - s0.top;
                                    if !sync_full {
                                        if let Some(irc1) = self.prev_island_rc[1] {
                                            if isl1_dirty || !self.slot_rects_buf.is_empty() {
                                                push_coalesced_rect(
                                                    &mut self.slot_rects_buf,
                                                    RECT {
                                                        left: irc1.left - dx_off,
                                                        top: irc1.top - dy_off,
                                                        right: irc1.right - dx_off,
                                                        bottom: irc1.bottom - dy_off,
                                                    },
                                                    16,
                                                );
                                            }
                                        }
                                    }
                                    if sync_full {
                                        self.copy_rect_dib(s0.left, s0.top, sw, sh, d1.left, d1.top);
                                        if !force_full {
                                            push_coalesced_rect(&mut self.dirty_rects_buf, *d1, 24);
                                        }
                                    } else if !self.slot_rects_buf.is_empty() {
                                        for i in 0..self.slot_rects_buf.len() {
                                            let d_rc = self.slot_rects_buf[i];
                                            let bw = (d_rc.right - d_rc.left).max(0);
                                            let bh = (d_rc.bottom - d_rc.top).max(0);
                                            if bw > 0 && bh > 0 {
                                                self.copy_rect_dib(
                                                    d_rc.left,
                                                    d_rc.top,
                                                    bw,
                                                    bh,
                                                    d_rc.left + dx_off,
                                                    d_rc.top + dy_off,
                                                );
                                                push_coalesced_rect(
                                                    &mut self.dirty_rects_buf,
                                                    RECT {
                                                        left: d_rc.left + dx_off,
                                                        top: d_rc.top + dy_off,
                                                        right: d_rc.right + dx_off,
                                                        bottom: d_rc.bottom + dy_off,
                                                    },
                                                    24,
                                                );
                                            }
                                        }
                                    }
                                } else if sw > 0
                                    && sh > 0
                                    && dw > 0
                                    && dh > 0
                                    && (sync_full || !self.slot_rects_buf.is_empty() || isl1_dirty)
                                {
                                    SetStretchBltMode(dc, COLORONCOLOR as i32);
                                    StretchBlt(
                                        dc, d1.left, d1.top, dw, dh, dc, s0.left, s0.top, sw, sh,
                                        SRCCOPY,
                                    );
                                    GdiFlush();
                                    if !force_full {
                                        push_coalesced_rect(&mut self.dirty_rects_buf, *d1, 24);
                                    }
                                }
                            } else if sync_full || !self.slot_rects_buf.is_empty() || isl1_dirty || (self.prev_island_rc[1].is_some() && self.island_anim[1].alpha <= 0.01) {
                                if let Some(old_irc1) = self.prev_island_rc[1] {
                                    if !force_full && (sync_full || isl1_dirty || self.island_anim[1].alpha <= 0.01) {
                                        let bg1 = match mode1 {
                                            DisplayMode::CmdWindow => desk_color(),
                                            DisplayMode::Fullscreen => DEFAULT_BG,
                                        };
                                        self.fill_rect_dib(old_irc1, colorref_to_bgra(bg1));
                                        push_coalesced_rect(&mut self.dirty_rects_buf, old_irc1, 24);
                                    }
                                }
                                let (sx, sy) = self.slot_origin(0, m0, slot0.buf, slot0.mode);
                                let sw = (slot0.buf.cols as i32 * self.slots[0].cell_w).max(1);
                                let sh = (slot0.buf.rows as i32 * self.slots[0].cell_h).max(1);
                                let dst_area = match mode1 {
                                    DisplayMode::CmdWindow => {
                                        let wk = &m1.work_rect;
                                        let ww = wk.right - wk.left;
                                        let wh = wk.bottom - wk.top;
                                        let th = self.slots[1].titlebar_height();
                                        let cw = (ww * 82) / 100;
                                        let ch = ((wh - th) * 84) / 100;
                                        let wx = wk.left + (ww - cw) / 2;
                                        let wy = wk.top + (wh - (ch + th)) / 2;
                                        if force_full || force_all {
                                            let frame_rc = RECT {
                                                left: wx - 1,
                                                top: wy,
                                                right: wx + cw + 1,
                                                bottom: wy + th + ch + 1,
                                            };
                                            FillRect(dc, &frame_rc, self.brush_cmd_bg);
                                            let title_rc = RECT {
                                                left: wx,
                                                top: wy + 1,
                                                right: wx + cw,
                                                bottom: wy + th,
                                            };
                                            FillRect(dc, &title_rc, self.brush_titlebar);
                                            FrameRect(dc, &frame_rc, self.brush_border);
                                        }
                                        RECT {
                                            left: wx,
                                            top: wy + th,
                                            right: wx + cw,
                                            bottom: wy + th + ch,
                                        }
                                    }
                                    DisplayMode::Fullscreen => m1.monitor_rect,
                                };
                                let dw = (dst_area.right - dst_area.left).max(1);
                                let dh = (dst_area.bottom - dst_area.top).max(1);
                                SetStretchBltMode(dc, COLORONCOLOR as i32);
                                StretchBlt(
                                    dc,
                                    dst_area.left,
                                    dst_area.top,
                                    dw,
                                    dh,
                                    dc,
                                    sx,
                                    sy,
                                    sw,
                                    sh,
                                    SRCCOPY,
                                );
                                GdiFlush();
                                if !force_full {
                                    push_coalesced_rect(
                                        &mut self.dirty_rects_buf,
                                        m1.monitor_rect,
                                        24,
                                    );
                                }
                            }

                            if self.island_anim[1].alpha > 0.01 {
                                if let Some(cur_irc1) = self.draw_dynamic_island(dc, 1, 0, m1, slot0.track_label, slot0.track_progress) {
                                    if !force_full {
                                        push_coalesced_rect(&mut self.dirty_rects_buf, cur_irc1, 24);
                                    }
                                    self.prev_island_rc[1] = Some(cur_irc1);
                                }
                            } else if let Some(old_irc1) = self.prev_island_rc[1].take() {
                                if !force_full {
                                    push_coalesced_rect(&mut self.dirty_rects_buf, old_irc1, 24);
                                }
                            }
                        }

                        if m0_visible {
                            if self.island_anim[0].alpha > 0.01 {
                                if force_full || force_all || woke0 || m0_full || m0_isl_dirty || m0_isl_under {
                                    if let Some(cur_irc0) = self.draw_dynamic_island(dc, 0, 0, m0, slot0.track_label, slot0.track_progress) {
                                        if !force_full {
                                            push_coalesced_rect(&mut self.dirty_rects_buf, cur_irc0, 24);
                                        }
                                        self.prev_island_rc[0] = Some(cur_irc0);
                                    }
                                }
                            } else {
                                self.prev_island_rc[0] = None;
                            }
                        }
                    }
                    SecondMonitorMode::Independent => {
                        if force_full {
                            let m1_bg = match mode1 {
                                DisplayMode::CmdWindow => desk_color(),
                                DisplayMode::Fullscreen => DEFAULT_BG,
                            };
                            self.fill_rect_dib(m1.monitor_rect, colorref_to_bgra(m1_bg));
                        }
                        if m1_visible {
                            if let Some(s1) = slot1 {
                                self.slot_rects_buf.clear();
                                self.render_slot_in_monitor(
                                    1,
                                    dc,
                                    m1,
                                    s1,
                                    force_full || force_all || woke1 || s1.buf.all_dirty || self.last_gen_1 == 0,
                                    false,
                                    false,
                                );
                                if !force_full {
                                    for &rc in &self.slot_rects_buf {
                                        push_coalesced_rect(&mut self.dirty_rects_buf, rc, 24);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        if m0_draw {
            self.last_gen_0 = slot0.buf.generation;
        }
        if m1_visible {
            self.last_gen_1 = slot1.map_or(0, |s| s.buf.generation);
        }
        self.last_mode_0 = slot0.mode;
        self.last_mode_1 = mode1;
        self.last_second_mode = second_mode;
        self.last_paused = slot0.paused;
        self.last_awake = awake;
        self.last_lyric_style = lyric_style;
        self.last_font_px_0 = self.slots[0].font_px;
        self.last_font_px_1 = self.slots[1].font_px;
        self.last_dpi = self.slots[0].dpi;
        self.last_size = (layout.width, layout.height);
        self.last_mon_count = layout.monitors.len();
        &self.dirty_rects_buf
    }

    #[inline]
    unsafe fn fill_rect_dib(&mut self, rc: RECT, bgra: u32) {
        if self.dib_bits.is_null() {
            return;
        }
        let x0 = rc.left.max(0);
        let y0 = rc.top.max(0);
        let x1 = rc.right.min(self.width);
        let y1 = rc.bottom.min(self.height);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let stride = self.width as usize;
        let len = (self.width * self.height) as usize;
        let bits = std::slice::from_raw_parts_mut(self.dib_bits, len);
        for y in y0..y1 {
            let off = y as usize * stride;
            bits[off + x0 as usize..off + x1 as usize].fill(bgra);
        }
    }

    #[inline]
    unsafe fn copy_rect_dib(&mut self, sx: i32, sy: i32, w: i32, h: i32, dx: i32, dy: i32) {
        if self.dib_bits.is_null() || w <= 0 || h <= 0 {
            return;
        }
        let mut x_start = 0;
        let mut y_start = 0;
        let mut cw = w;
        let mut ch = h;
        if sx < 0 {
            x_start = x_start.max(-sx);
        }
        if dx < 0 {
            x_start = x_start.max(-dx);
        }
        if sy < 0 {
            y_start = y_start.max(-sy);
        }
        if dy < 0 {
            y_start = y_start.max(-dy);
        }
        cw = cw.min(self.width - sx).min(self.width - dx) - x_start;
        ch = ch.min(self.height - sy).min(self.height - dy) - y_start;
        if cw <= 0 || ch <= 0 {
            return;
        }
        let stride = self.width as usize;
        let len = (self.width * self.height) as usize;
        let bits = std::slice::from_raw_parts_mut(self.dib_bits, len);
        let copy_w = cw as usize;
        if dy <= sy {
            for row in y_start..(y_start + ch) {
                let s_off = (sy + row) as usize * stride + (sx + x_start) as usize;
                let d_off = (dy + row) as usize * stride + (dx + x_start) as usize;
                bits.copy_within(s_off..s_off + copy_w, d_off);
            }
        } else {
            for row in (y_start..(y_start + ch)).rev() {
                let s_off = (sy + row) as usize * stride + (sx + x_start) as usize;
                let d_off = (dy + row) as usize * stride + (dx + x_start) as usize;
                bits.copy_within(s_off..s_off + copy_w, d_off);
            }
        }
    }

    fn slot_origin(
        &self,
        slot_idx: usize,
        mon: &MonitorLocalRect,
        buf: &TerminalBuffer,
        mode: DisplayMode,
    ) -> (i32, i32) {
        let sf = &self.slots[slot_idx.min(1)];
        match mode {
            DisplayMode::CmdWindow => {
                let pad_x = 1;
                let pad_y = 1;
                let title_h = sf.titlebar_height();
                let grid_w = buf.cols as i32 * sf.cell_w;
                let grid_h = buf.rows as i32 * sf.cell_h;
                let win_w = grid_w + pad_x * 2;
                let win_h = title_h + grid_h + pad_y;
                let work = &mon.work_rect;
                let wx = work.left + (((work.right - work.left) - win_w) / 2).max(0);
                let wy = work.top + (((work.bottom - work.top) - win_h) / 2).max(0);
                (wx + pad_x, wy + title_h)
            }
            DisplayMode::Fullscreen => (mon.monitor_rect.left, mon.monitor_rect.top),
        }
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn render_slot_in_monitor(
        &mut self,
        slot_idx: usize,
        dc: HDC,
        mon: &MonitorLocalRect,
        slot: &MonitorRenderSlot<'_>,
        full_slot_in: bool,
        defer_island: bool,
        force_lyric_anim: bool,
    ) -> (bool, bool, bool, bool) {
        let sidx = slot_idx.min(1);
        self.show_title_lyrics[sidx] = slot.titlebar_lyrics;
        let buf = slot.buf;
        let snapshot_mismatch = self.prev_cells[sidx].len() != buf.cells.len()
            || self.prev_dims[sidx] != (buf.cols, buf.rows);
        let banner_changed = self.prev_banner[sidx] != buf.status_banner;
        let active_song = if slot.media_playing && !slot.paused {
            slot.track_label.filter(|s| !s.trim().is_empty())
        } else {
            None
        };
        let normal_title = active_song.unwrap_or_else(|| ambient_cmd_title());
        let normal_changed = self.prev_title[sidx] != normal_title;
        let need_lyric_anim = slot.mode == DisplayMode::CmdWindow
            || (slot.island_on && matches!(slot.island_content, IslandContent::Lyrics | IslandContent::Combo))
            || force_lyric_anim;
        let title_dirty = if need_lyric_anim {
            self.update_title_anim(sidx, dc, slot, normal_changed)
        } else {
            false
        };
        let tkey = match slot.island_content {
            IslandContent::Eq => "",
            IslandContent::Lyrics | IslandContent::Combo => slot.lyric.or(slot.track_label).unwrap_or(""),
            IslandContent::Track => slot.track_label.unwrap_or(""),
        };
        let target_extra_w = self.measure_island_extra_w(
            dc,
            sidx,
            mon,
            slot.island_on,
            slot.island_size,
            slot.island_content,
            tkey,
        );
        let palette = if slot.island_theme == IslandTheme::Adaptive {
            Some(sample_wallpaper_palette(slot.buf))
        } else {
            None
        };
        let mut island_dirty = self.island_anim[sidx].update(
            slot.island_on,
            slot.island_size,
            slot.island_style,
            slot.island_theme,
            slot.island_content,
            slot.island_bass,
            tkey,
            target_extra_w,
            slot.track_progress,
            palette,
            slot.bass,
            slot.bass_punch,
            slot.mid,
            slot.high,
        );
        if slot.island_on && matches!(slot.island_content, IslandContent::Lyrics | IslandContent::Combo) && title_dirty {
            island_dirty = true;
        }
        let full_slot = full_slot_in || snapshot_mismatch || banner_changed;

        let saved_dc = if full_slot || buf.status_banner.is_some() {
            let s = SaveDC(dc);
            IntersectClipRect(
                dc,
                mon.monitor_rect.left,
                mon.monitor_rect.top,
                mon.monitor_rect.right,
                mon.monitor_rect.bottom,
            );
            Some(s)
        } else {
            None
        };

        let cw = self.slots[sidx].cell_w;
        let ch_h = self.slots[sidx].cell_h;
        let ui_font = self.slots[sidx].ui_font;

        if full_slot {
            if let Some(irc) = self.prev_island_rc[sidx] {
                let bg = match slot.mode {
                    DisplayMode::CmdWindow => desk_color(),
                    DisplayMode::Fullscreen => DEFAULT_BG,
                };
                self.fill_rect_dib(irc, colorref_to_bgra(bg));
            }
        }

        let (origin_x, origin_y) = if full_slot {
            match slot.mode {
                DisplayMode::CmdWindow => {
                    let orig = self.draw_cmd_frame(
                        sidx,
                        dc,
                        buf,
                        &mon.work_rect,
                        normal_title,
                        slot.paused,
                    );
                    GdiFlush();
                    orig
                }
                DisplayMode::Fullscreen => self.slot_origin(sidx, mon, buf, slot.mode),
            }
        } else {
            self.slot_origin(sidx, mon, buf, slot.mode)
        };

        let cols = buf.cols;
        let rows = buf.rows;
        let grid_w = cols as i32 * cw;
        let prev_cur = self.prev_cursor[sidx];
        let cur_now = (buf.cursor_visible, buf.cursor_x, buf.cursor_y);

        let clip_l = mon.monitor_rect.left.max(0);
        let clip_t = mon.monitor_rect.top.max(0);
        let clip_r = mon.monitor_rect.right.min(self.width);
        let clip_b = mon.monitor_rect.bottom.min(self.height);
        let stride = self.width as usize;
        let dib_len = (self.width * self.height) as usize;
        let top_h = ch_h / 2;

        let mut banner_dirty = false;
        let bar_h = (ch_h + 8).max(22);
        let banner_top_row = if buf.status_banner.is_some() {
            rows.saturating_sub(((bar_h + ch_h - 1) / ch_h).max(1) as usize)
        } else {
            rows
        };

        if full_slot {
            self.prev_cells[sidx].resize(buf.cells.len(), Cell::default());
        }

        let mut island_under_dirty = full_slot;
        let prev_isl = self.prev_island_rc[sidx];
        let (isl_r0, isl_r1) = if let Some(irc) = prev_isl {
            let r0 = ((irc.top - origin_y).div_euclid(ch_h)).clamp(0, rows as i32) as usize;
            let r1 = (((irc.bottom - origin_y + ch_h - 1).div_euclid(ch_h)).max(0) as usize).min(rows);
            if !full_slot {
                let c0 = ((irc.left - origin_x).div_euclid(cw)).clamp(0, cols as i32) as usize;
                let c1 = (((irc.right - origin_x + cw - 1).div_euclid(cw)).max(0) as usize).min(cols);
                let cells_dirty = (r0..r1).any(|r| {
                    if !buf.dirty_rows.get(r).copied().unwrap_or(false) {
                        return false;
                    }
                    let row_off = r * cols;
                    let prev_row = &self.prev_cells[sidx][row_off..row_off + cols];
                    let cur_row = &buf.cells[row_off..row_off + cols];
                    let mut first_diff = None;
                    let mut last_diff = 0usize;
                    for c in 0..cols {
                        if cur_row[c] != prev_row[c] {
                            if first_diff.is_none() {
                                first_diff = Some(c);
                            }
                            last_diff = c + 1;
                        }
                    }
                    // The row draw loop below paints the full [first_diff..last_diff) span;
                    // if that span crosses [c0..c1), the island pixels will be overwritten and MUST redraw!
                    first_diff.is_some_and(|fd| fd < c1 && last_diff > c0)
                });
                if island_dirty || cells_dirty || self.island_anim[sidx].alpha <= 0.01 {
                    island_under_dirty = true;
                    let bg = match slot.mode {
                        DisplayMode::CmdWindow => desk_color(),
                        DisplayMode::Fullscreen => DEFAULT_BG,
                    };
                    self.fill_rect_dib(irc, colorref_to_bgra(bg));
                    if slot.mode == DisplayMode::CmdWindow {
                        let title_h = self.slots[sidx].titlebar_height();
                        let wy = origin_y - title_h;
                        if irc.bottom > wy {
                            let s = SaveDC(dc);
                            IntersectClipRect(dc, irc.left, irc.top, irc.right, irc.bottom);
                            self.draw_cmd_frame(sidx, dc, buf, &mon.work_rect, normal_title, slot.paused);
                            GdiFlush();
                            RestoreDC(dc, s);
                        }
                    }
                    for r in r0..r1 {
                        for c in c0..c1 {
                            self.prev_cells[sidx][r * cols + c].ch = '\u{FFFF}';
                        }
                    }
                    push_coalesced_rect(&mut self.slot_rects_buf, irc, 16);
                }
            }
            (r0, r1)
        } else {
            (rows, rows)
        };

        for r in 0..rows {
            let row_off = r * cols;
            let row_flagged = full_slot
                || (island_under_dirty && r >= isl_r0 && r < isl_r1)
                || buf.dirty_rows.get(r).copied().unwrap_or(true)
                || (prev_cur.0 && prev_cur.1 < cols && prev_cur.2 == r)
                || (cur_now.0 && cur_now.1 < cols && cur_now.2 == r);

            if !row_flagged {
                continue;
            }

            let mut c_start = 0usize;
            let mut c_end = cols;
            if !full_slot {
                let prev_row = &self.prev_cells[sidx][row_off..row_off + cols];
                let cur_row = &buf.cells[row_off..row_off + cols];
                let mut first_diff = None;
                let mut last_diff = 0usize;
                for c in 0..cols {
                    let cur_hit = (prev_cur.0 && prev_cur.2 == r && prev_cur.1 == c)
                        || (cur_now.0 && cur_now.2 == r && cur_now.1 == c);
                    if cur_hit || cur_row[c] != prev_row[c] {
                        if first_diff.is_none() {
                            first_diff = Some(c);
                        }
                        last_diff = c + 1;
                    }
                }
                let Some(fd) = first_diff else {
                    continue;
                };
                c_start = fd;
                c_end = last_diff;
            }

            let py = origin_y + (r as i32) * ch_h;
            let y0 = py.max(clip_t);
            let y1 = (py + ch_h).min(clip_b);
            if y0 < y1 {
                let mut c = c_start;
                while c < c_end {
                    let cell = buf.cells[row_off + c];
                    if cell.ch == ' '
                        || cell.ch == '\u{2580}'
                        || cell.ch == '\u{2584}'
                        || cell.ch == '\u{2588}'
                    {
                        let (top_col, bot_col) = match cell.ch {
                            '\u{2580}' => (cell.fg, cell.bg),
                            '\u{2584}' => (cell.bg, cell.fg),
                            '\u{2588}' => (cell.fg, cell.fg),
                            _ => (cell.bg, cell.bg),
                        };
                        let run_start = c;
                        c += 1;
                        while c < c_end {
                            let cur = buf.cells[row_off + c];
                            let cur_pair = match cur.ch {
                                '\u{2580}' => Some((cur.fg, cur.bg)),
                                '\u{2584}' => Some((cur.bg, cur.fg)),
                                '\u{2588}' => Some((cur.fg, cur.fg)),
                                ' ' => Some((cur.bg, cur.bg)),
                                _ => None,
                            };
                            if cur_pair == Some((top_col, bot_col)) {
                                c += 1;
                            } else {
                                break;
                            }
                        }

                        let px0 = (origin_x + (run_start as i32) * cw).max(clip_l);
                        let px1 = (origin_x + (c as i32) * cw).min(clip_r);
                        if px0 < px1 {
                            let bits = std::slice::from_raw_parts_mut(self.dib_bits, dib_len);
                            if top_col == bot_col {
                                let bgra = colorref_to_bgra(top_col);
                                for y in y0..y1 {
                                    let off = y as usize * stride;
                                    bits[off + px0 as usize..off + px1 as usize].fill(bgra);
                                }
                            } else {
                                let bot_y = (py + top_h).clamp(y0, y1);
                                if y0 < bot_y {
                                    let top_bgra = colorref_to_bgra(top_col);
                                    for y in y0..bot_y {
                                        let off = y as usize * stride;
                                        bits[off + px0 as usize..off + px1 as usize].fill(top_bgra);
                                    }
                                }
                                if bot_y < y1 {
                                    let bot_bgra = colorref_to_bgra(bot_col);
                                    for y in bot_y..y1 {
                                        let off = y as usize * stride;
                                        bits[off + px0 as usize..off + px1 as usize].fill(bot_bgra);
                                    }
                                }
                            }
                        }
                    } else {
                        let px = origin_x + (c as i32) * cw;
                        let fg_bgra = colorref_to_bgra(cell.fg);
                        let bg_bgra = colorref_to_bgra(cell.bg);
                        let glyph = self.slots[sidx].atlas.get_or_rasterize(cell.ch);

                        if let Some((cov_off, is_blank)) = glyph {
                            let bits = std::slice::from_raw_parts_mut(self.dib_bits, dib_len);
                            let px0 = px.max(clip_l);
                            let px1 = (px + cw).min(clip_r);
                            if px0 < px1 {
                                if is_blank {
                                    for y in y0..y1 {
                                        let off = y as usize * stride;
                                        bits[off + px0 as usize..off + px1 as usize].fill(bg_bgra);
                                    }
                                } else {
                                    let br = (bg_bgra >> 16) & 0xFF;
                                    let bg_g = (bg_bgra >> 8) & 0xFF;
                                    let bb = bg_bgra & 0xFF;
                                    let fr = (fg_bgra >> 16) & 0xFF;
                                    let fg_g = (fg_bgra >> 8) & 0xFF;
                                    let fb = fg_bgra & 0xFF;
                                    let cov = &self.slots[sidx].atlas.glyph_cov;

                                    for y in y0..y1 {
                                        let dy = (y - py) as usize;
                                        let dst_off = y as usize * stride;
                                        let g_row = cov_off + dy * cw as usize;
                                        for x in px0..px1 {
                                            let dx = (x - px) as usize;
                                            let [cr, cg, cb] = cov[g_row + dx];
                                            bits[dst_off + x as usize] = if (cr | cg | cb) == 0 {
                                                bg_bgra
                                            } else if (cr & cg & cb) == 255 {
                                                fg_bgra
                                            } else {
                                                let rr = blend_u8(br, fr, cr as u32);
                                                let gg = blend_u8(bg_g, fg_g, cg as u32);
                                                let bbb = blend_u8(bb, fb, cb as u32);
                                                0xFF00_0000 | (rr << 16) | (gg << 8) | bbb
                                            };
                                        }
                                    }
                                }
                            }
                        }
                        c += 1;
                    }
                }
            }

            if r >= banner_top_row {
                banner_dirty = true;
            }
            self.prev_cells[sidx][row_off + c_start..row_off + c_end]
                .copy_from_slice(&buf.cells[row_off + c_start..row_off + c_end]);

            if !full_slot {
                let rx0 = (origin_x + (c_start as i32) * cw).max(clip_l);
                let rx1 = (origin_x + (c_end as i32) * cw).min(clip_r);
                if rx0 < rx1 && y0 < y1 {
                    push_coalesced_rect(
                        &mut self.slot_rects_buf,
                        RECT {
                            left: rx0,
                            top: y0,
                            right: rx1,
                            bottom: y1,
                        },
                        16,
                    );
                }
            }
        }

        if cur_now.0 && cur_now.1 < cols && cur_now.2 < rows {
            let cx0 = (origin_x + (cur_now.1 as i32) * cw).max(clip_l);
            let cx1 = (cx0 + cw).min(clip_r);
            let cy0 = (origin_y + (cur_now.2 as i32) * ch_h + (ch_h - 2).max(0)).max(clip_t);
            let cy1 = (origin_y + (cur_now.2 as i32) * ch_h + ch_h).min(clip_b);
            if cx0 < cx1 && cy0 < cy1 {
                let border_bgra = colorref_to_bgra(rgb(62, 64, 74));
                let bits = std::slice::from_raw_parts_mut(self.dib_bits, dib_len);
                for y in cy0..cy1 {
                    let off = y as usize * stride;
                    bits[off + cx0 as usize..off + cx1 as usize].fill(border_bgra);
                }
            }
        }

        if let Some(banner) = &buf.status_banner {
            if full_slot || banner_dirty {
                let grid_h = rows as i32 * ch_h;
                let bar_rc = RECT {
                    left: origin_x,
                    top: origin_y + grid_h - bar_h,
                    right: origin_x + grid_w,
                    bottom: origin_y + grid_h,
                };
                let is_err = banner.contains("failed") || banner.contains("Error");
                FillRect(
                    dc,
                    &bar_rc,
                    if is_err {
                        self.brush_error
                    } else {
                        self.brush_status
                    },
                );
                let old_f = if ui_font != 0 {
                    SelectObject(dc, ui_font)
                } else {
                    0
                };
                SetBkMode(dc, TRANSPARENT as i32);
                SetTextColor(dc, rgb(245, 245, 248));
                let mut txt_rc = RECT {
                    left: bar_rc.left + 8,
                    top: bar_rc.top,
                    right: bar_rc.right - 8,
                    bottom: bar_rc.bottom,
                };
                let mut wide: Vec<u16> = banner.encode_utf16().collect();
                DrawTextW(
                    dc,
                    wide.as_mut_ptr(),
                    wide.len() as i32,
                    &mut txt_rc,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );
                if old_f != 0 {
                    SelectObject(dc, old_f);
                }
                GdiFlush();
                if !full_slot {
                    push_coalesced_rect(&mut self.slot_rects_buf, bar_rc, 16);
                }
            }
        }

        if let Some(s) = saved_dc {
            RestoreDC(dc, s);
        }

        if !full_slot && slot.mode == DisplayMode::CmdWindow && title_dirty {
            self.draw_title_text(sidx, dc, normal_title, slot.paused, true);
            GdiFlush();
            let rc = self.title_txt_rc[sidx];
            push_coalesced_rect(&mut self.slot_rects_buf, rc, 16);
        }

        if !defer_island {
            if self.island_anim[sidx].alpha > 0.01 {
                if full_slot || island_dirty || island_under_dirty {
                    if let Some(cur_irc) = self.draw_dynamic_island(dc, sidx, sidx, mon, slot.track_label, slot.track_progress) {
                        if !full_slot {
                            push_coalesced_rect(&mut self.slot_rects_buf, cur_irc, 16);
                        }
                        self.prev_island_rc[sidx] = Some(cur_irc);
                    }
                }
            } else {
                self.prev_island_rc[sidx] = None;
            }
        }

        self.prev_dims[sidx] = (cols, rows);
        self.prev_cursor[sidx] = cur_now;
        self.prev_banner[sidx] = buf.status_banner.clone();
        if self.prev_title[sidx] != normal_title {
            self.prev_title[sidx].clear();
            self.prev_title[sidx].push_str(normal_title);
        }

        if full_slot {
            self.slot_rects_buf.clear();
            self.slot_rects_buf.push(mon.monitor_rect);
        }
        (full_slot, island_dirty, island_under_dirty, title_dirty)
    }

    unsafe fn measure_text_w(dc: HDC, font: HFONT, s: &str) -> i32 {
        if s.is_empty() {
            return 0;
        }
        let old = if font != 0 { SelectObject(dc, font) } else { 0 };
        let wide: Vec<u16> = s.encode_utf16().collect();
        let mut sz: SIZE = zeroed();
        GetTextExtentPoint32W(dc, wide.as_ptr(), wide.len() as i32, &mut sz);
        if old != 0 {
            SelectObject(dc, old);
        }
        sz.cx
    }

    unsafe fn fit_track_prefix(dc: HDC, font: HFONT, track: &str, max_w: i32) -> String {
        let sep = "  •  ";
        let full = format!("{}{}", track, sep);
        if Self::measure_text_w(dc, font, &full) <= max_w {
            return full;
        }
        let chars: Vec<char> = track.chars().collect();
        let mut lo = 1usize;
        let mut hi = chars.len();
        let mut best = 1usize;
        while lo <= hi {
            let mid = (lo + hi) / 2;
            let cand: String = chars[..mid].iter().collect();
            let cand_s = format!("{}…{}", cand.trim_end(), sep);
            if Self::measure_text_w(dc, font, &cand_s) <= max_w {
                best = mid;
                lo = mid + 1;
            } else if mid == 0 {
                break;
            } else {
                hi = mid - 1;
            }
        }
        let clipped: String = chars[..best].iter().collect();
        format!("{}…{}", clipped.trim_end(), sep)
    }

    unsafe fn update_title_anim(
        &mut self,
        slot_idx: usize,
        dc: HDC,
        slot: &MonitorRenderSlot<'_>,
        normal_changed: bool,
    ) -> bool {
        let sidx = slot_idx.min(1);
        let font = self.slots[sidx].ui_font;
        let now = Instant::now();
        let dt = self.title_anim[sidx]
            .last_tick
            .map_or(1.0 / 60.0, |p| now.duration_since(p).as_secs_f32().clamp(0.001, 0.05));
        self.title_anim[sidx].last_tick = Some(now);

        let mut text_changed = false;
        let mut target_changed = false;
        let paused_changed = self.title_anim[sidx].last_paused != slot.paused;
        self.title_anim[sidx].last_paused = slot.paused;

        match slot.lyric {
            Some(txt) => {
                let st = &mut self.title_anim[sidx];
                let new_track = slot.lyric_track.unwrap_or("");
                if st.cur_track != new_track {
                    st.cur_track.clear();
                    st.cur_track.push_str(new_track);
                    text_changed = true;
                }
                if !st.has_lyric || st.cur_text != txt {
                    if st.has_lyric && !st.cur_text.is_empty() {
                        st.prev_text = std::mem::take(&mut st.cur_text);
                        st.prev_note = st.cur_note;
                        st.prev_sung_px = st.cur_sung_px;
                    } else {
                        st.prev_text.clear();
                    }
                    st.prev_track.clear();
                    st.cur_text.clear();
                    st.cur_text.push_str(txt);
                    st.cur_note = slot.lyric_note;
                    st.cur_sung_px = 0.0;
                    st.cur_target_px = 0.0;
                    st.line_fade = 0.0;
                    st.has_lyric = true;
                    st.last_sung_chars = -1.0;
                    text_changed = true;
                } else if st.cur_note != slot.lyric_note {
                    st.cur_note = slot.lyric_note;
                    text_changed = true;
                }

                if !self.title_anim[sidx].cur_note
                    && (text_changed || (self.title_anim[sidx].last_sung_chars - slot.lyric_sung).abs() > 0.002)
                {
                    let total_chars = txt.chars().count();
                    let clamped = slot.lyric_sung.clamp(0.0, total_chars as f32);
                    let whole = (clamped.floor() as usize).min(total_chars);
                    let frac = (clamped - whole as f32).clamp(0.0, 1.0);
                    let p0: String = txt.chars().take(whole).collect();
                    let w0 = Self::measure_text_w(dc, font, &p0) as f32;
                    let w1 = if whole < total_chars {
                        let p1: String = txt.chars().take(whole + 1).collect();
                        Self::measure_text_w(dc, font, &p1) as f32
                    } else {
                        w0
                    };
                    let new_target = w0 + (w1 - w0) * frac;
                    if (new_target - self.title_anim[sidx].cur_target_px).abs() > 0.05 {
                        self.title_anim[sidx].cur_target_px = new_target;
                        target_changed = true;
                    }
                    self.title_anim[sidx].last_sung_chars = slot.lyric_sung;
                }
            }
            None => {
                let st = &mut self.title_anim[sidx];
                if st.has_lyric {
                    st.prev_track = std::mem::take(&mut st.cur_track);
                    if !st.cur_text.is_empty() {
                        st.prev_text = std::mem::take(&mut st.cur_text);
                        st.prev_note = st.cur_note;
                        st.prev_sung_px = st.cur_sung_px;
                    }
                    st.has_lyric = false;
                    st.cur_note = false;
                    st.cur_target_px = 0.0;
                    st.cur_sung_px = 0.0;
                    st.line_fade = 0.0;
                    st.last_sung_chars = -1.0;
                    text_changed = true;
                }
            }
        }

        let st = &mut self.title_anim[sidx];
        let fade_speed = if st.has_lyric { 14.0 } else { 7.5 };
        let mut busy = ease(&mut st.line_fade, 1.0, dt, fade_speed);
        if st.line_fade >= 0.998 {
            st.line_fade = 1.0;
            st.prev_track.clear();
            st.prev_text.clear();
        }
        let target_glow = if st.has_lyric { if slot.paused { 0.42 } else { 1.0 } } else { 0.0 };
        busy |= ease(&mut st.glow_a, target_glow, dt, 12.0);
        if st.has_lyric && !st.cur_note {
            if (st.cur_target_px - st.cur_sung_px).abs() < 0.2 {
                if st.cur_sung_px != st.cur_target_px {
                    st.cur_sung_px = st.cur_target_px;
                    target_changed = true;
                }
            } else {
                ease(&mut st.cur_sung_px, st.cur_target_px, dt, 18.0);
                busy = true;
            }
        }
        let mut note_tick = false;
        if st.has_lyric && st.cur_note && !slot.paused {
            st.note_phase = (st.note_phase + dt * 2.6) % std::f32::consts::TAU;
            note_tick = true;
        }
        st.active_anim = busy;
        busy || text_changed || target_changed || normal_changed || paused_changed || note_tick
    }

    unsafe fn draw_title_text(&mut self, slot_idx: usize, dc: HDC, normal_title: &str, paused: bool, clear: bool) {
        let sidx = slot_idx.min(1);
        let rc = self.title_txt_rc[sidx];
        if rc.right <= rc.left || rc.bottom <= rc.top {
            return;
        }
        if clear {
            self.fill_rect_dib(rc, colorref_to_bgra(TITLEBAR_BG));
        }
        let font = self.slots[sidx].ui_font;

        if !self.show_title_lyrics[sidx] || self.title_anim[sidx].is_idle_plain() {
            let old_font = if font != 0 { SelectObject(dc, font) } else { 0 };
            SetBkMode(dc, TRANSPARENT as i32);
            let full = if paused {
                format!("{}  [PAUSED]", normal_title)
            } else {
                normal_title.to_string()
            };
            let mut wide: Vec<u16> = full.encode_utf16().collect();
            let mut r = rc;
            SetTextColor(dc, rgb(225, 228, 234));
            DrawTextW(dc, wide.as_mut_ptr(), wide.len() as i32, &mut r, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
            if old_font != 0 {
                SelectObject(dc, old_font);
            }
            return;
        }

        let has_lyric = self.title_anim[sidx].has_lyric;
        let max_prefix_w = ((rc.right - rc.left) * 42 / 100).max(80);
        let prefix_str = if has_lyric && !self.title_anim[sidx].cur_track.is_empty() {
            Self::fit_track_prefix(dc, font, &self.title_anim[sidx].cur_track, max_prefix_w)
        } else {
            String::new()
        };
        let prefix_w = if prefix_str.is_empty() {
            0
        } else {
            Self::measure_text_w(dc, font, &prefix_str)
        };
        let lx = (rc.left + prefix_w).min(rc.right);
        let scale = (self.slots[sidx].dpi.max(96) as f32) / 96.0;
        let line_fade = self.title_anim[sidx].line_fade;
        let glow_a = self.title_anim[sidx].glow_a;

        let exit_out_a = if has_lyric {
            1.0 - line_fade
        } else {
            (1.0 - line_fade * 1.45).clamp(0.0, 1.0)
        };
        let prev_lx = if !has_lyric && !self.title_anim[sidx].prev_track.is_empty() {
            let p_str = Self::fit_track_prefix(dc, font, &self.title_anim[sidx].prev_track, max_prefix_w);
            let p_w = Self::measure_text_w(dc, font, &p_str);
            if exit_out_a > 0.01 {
                let y_out = (-5.0 * scale * line_fade).round() as i32;
                let saved = SaveDC(dc);
                IntersectClipRect(dc, rc.left, rc.top, rc.right, rc.bottom);
                let old_font = if font != 0 { SelectObject(dc, font) } else { 0 };
                SetBkMode(dc, TRANSPARENT as i32);
                let mut pwide: Vec<u16> = p_str.encode_utf16().collect();
                let mut pr = RECT { top: rc.top + y_out, bottom: rc.bottom + y_out, ..rc };
                SetTextColor(dc, lerp_rgb(TITLEBAR_BG, rgb(156, 160, 170), exit_out_a));
                DrawTextW(dc, pwide.as_mut_ptr(), pwide.len() as i32, &mut pr, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
                if old_font != 0 {
                    SelectObject(dc, old_font);
                }
                RestoreDC(dc, saved);
                GdiFlush();
            }
            (rc.left + p_w).min(rc.right)
        } else {
            lx
        };

        {
            let saved = SaveDC(dc);
            IntersectClipRect(dc, rc.left, rc.top, rc.right, rc.bottom);
            let old_font = if font != 0 { SelectObject(dc, font) } else { 0 };
            SetBkMode(dc, TRANSPARENT as i32);
            if !prefix_str.is_empty() {
                let mut pwide: Vec<u16> = prefix_str.encode_utf16().collect();
                let mut r = rc;
                SetTextColor(dc, rgb(156, 160, 170));
                DrawTextW(dc, pwide.as_mut_ptr(), pwide.len() as i32, &mut r, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
            }

            if !has_lyric {
                let fade_in = ((line_fade - 0.28) / 0.72).clamp(0.0, 1.0);
                if fade_in > 0.01 {
                    let y_in = (5.0 * scale * (1.0 - fade_in)).round() as i32;
                    let tail = if paused { format!("{}  [PAUSED]", normal_title) } else { normal_title.to_string() };
                    let mut twide: Vec<u16> = tail.encode_utf16().collect();
                    let mut tr = RECT { top: rc.top + y_in, bottom: rc.bottom + y_in, ..rc };
                    SetTextColor(dc, lerp_rgb(TITLEBAR_BG, rgb(225, 228, 234), fade_in));
                    DrawTextW(dc, twide.as_mut_ptr(), twide.len() as i32, &mut tr, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
                }
            }
            if old_font != 0 {
                SelectObject(dc, old_font);
            }
            RestoreDC(dc, saved);
            GdiFlush();
        }

        if !self.title_anim[sidx].prev_text.is_empty() && exit_out_a > 0.01 {
            let prev = self.title_anim[sidx].prev_text.clone();
            let prev_note = self.title_anim[sidx].prev_note;
            let prev_sung = self.title_anim[sidx].prev_sung_px;
            let y_off = (-5.0 * scale * line_fade).round() as i32;
            self.draw_lyric_layer(
                sidx,
                dc,
                rc,
                prev_lx,
                &prev,
                prev_sung,
                prev_note,
                exit_out_a,
                glow_a.max(0.35) * exit_out_a,
                y_off,
                scale,
                0.0,
                None,
            );
        }

        if has_lyric && !self.title_anim[sidx].cur_text.is_empty() {
            let cur = self.title_anim[sidx].cur_text.clone();
            let cur_note = self.title_anim[sidx].cur_note;
            let cur_sung = self.title_anim[sidx].cur_sung_px;
            let y_off = (4.0 * scale * (1.0 - line_fade)).round() as i32;
            let cur_w = Self::measure_text_w(dc, font, &cur);
            self.draw_lyric_layer(
                sidx,
                dc,
                rc,
                lx,
                &cur,
                cur_sung,
                cur_note,
                line_fade,
                glow_a * line_fade,
                y_off,
                scale,
                0.0,
                None,
            );
            if paused {
                let px = lx + cur_w;
                if px < rc.right {
                    let old_font = if font != 0 { SelectObject(dc, font) } else { 0 };
                    SetBkMode(dc, TRANSPARENT as i32);
                    let mut pwide: Vec<u16> = "  [PAUSED]".encode_utf16().collect();
                    let mut pr = RECT { left: px, ..rc };
                    SetTextColor(dc, rgb(116, 119, 128));
                    DrawTextW(dc, pwide.as_mut_ptr(), pwide.len() as i32, &mut pr, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
                    if old_font != 0 {
                        SelectObject(dc, old_font);
                    }
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn draw_lyric_layer(
        &mut self,
        sidx: usize,
        dc: HDC,
        rc: RECT,
        lx: i32,
        text: &str,
        sung_px: f32,
        is_note: bool,
        alpha: f32,
        glow_strength: f32,
        y_off: i32,
        scale: f32,
        pan_x: f32,
        plain_color: Option<u32>,
    ) {
        if alpha <= 0.01 || self.dib_bits.is_null() {
            return;
        }
        let font = self.slots[sidx].ui_font;
        let pan_i = pan_x.round().max(0.0) as i32;
        let pad_l = if pan_i > 0 { 0 } else { (6.0 * scale).round() as i32 };
        let draw_left = (lx - pad_l).max(rc.left);
        let actual_pad_l = lx - draw_left;
        let avail_w = (rc.right - lx).max(0);
        if avail_w <= 0 {
            return;
        }
        let txt_w = Self::measure_text_w(dc, font, text);
        let max_sw = (rc.right - draw_left).max(1);
        let sw = if pan_i > 0 {
            max_sw
        } else {
            (actual_pad_l + txt_w + (10.0 * scale).round() as i32).clamp(1, max_sw)
        };
        let sh = (rc.bottom - rc.top).max(1);
        if !self.lyric_scratch.ensure(dc, sw, sh) {
            return;
        }

        let sc_w = self.lyric_scratch.w as usize;
        let sc_bits = std::slice::from_raw_parts_mut(self.lyric_scratch.bits, sc_w * sh as usize);
        for y in 0..sh as usize {
            sc_bits[y * sc_w..y * sc_w + sw as usize].fill(0);
        }

        let sdc = self.lyric_scratch.dc;
        let old_font = if font != 0 { SelectObject(sdc, font) } else { 0 };
        SetBkMode(sdc, TRANSPARENT as i32);
        SetTextColor(sdc, rgb(255, 255, 255));
        let mut wide: Vec<u16> = text.encode_utf16().collect();
        let mut s_rc = RECT {
            left: actual_pad_l - pan_i,
            top: y_off,
            right: sw,
            bottom: sh + y_off,
        };
        DrawTextW(sdc, wide.as_mut_ptr(), wide.len() as i32, &mut s_rc, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
        if old_font != 0 {
            SelectObject(sdc, old_font);
        }
        GdiFlush();

        let (uw, uh) = (sw as usize, sh as usize);
        let glow_mul = (self.lyric_style.glow_pct.min(200) as f32) / 100.0;
        let do_glow = plain_color.is_none() && glow_mul > 0.001 && glow_strength > 0.001;
        let note_pulse = 0.65 + 0.35 * self.title_anim[sidx].note_phase.sin();
        let feather = 10.0 * scale;
        let bloom_sigma = 16.0 * scale;
        let sung_local = sung_px - pan_i as f32;

        if do_glow {
            let rad = (3.0 * scale).round().clamp(2.0, 7.0) as i32;
            fill_lyric_glow_map(
                sc_bits,
                sc_w,
                uw,
                uh,
                actual_pad_l,
                sung_local,
                is_note,
                note_pulse,
                feather,
                bloom_sigma,
                rad,
                &mut self.lyric_scratch.src_glow,
                &mut self.lyric_scratch.blur_tmp,
                &mut self.lyric_scratch.glow,
            );
        }

        let (gl_r, gl_g, gl_b, head_col) = lyric_glow_colors(self.lyric_style.glow_color, glow_mul);
        let overflow_r = (txt_w - pan_i) > avail_w;
        let overflow_l = pan_i > 0;
        let fade_w = 14.0 * scale;
        let stride = self.width as usize;
        let dst_len = (self.width * self.height) as usize;
        let dib = std::slice::from_raw_parts_mut(self.dib_bits, dst_len);

        for y in 0..uh {
            let dy = rc.top + y as i32;
            if dy < 0 || dy >= self.height {
                continue;
            }
            let d_row = dy as usize * stride;
            let s_row = y * sc_w;
            let g_row = y * uw;
            for x in 0..uw {
                let dx = draw_left + x as i32;
                if dx < 0 || dx >= self.width || dx >= rc.right {
                    continue;
                }
                let px = sc_bits[s_row + x];
                let gv = if do_glow { self.lyric_scratch.glow[g_row + x] } else { 0.0 };
                if px == 0 && gv <= 0.002 {
                    continue;
                }
                let mut edge_fade = if overflow_r {
                    ((rc.right - dx) as f32 / fade_w).clamp(0.0, 1.0)
                } else {
                    1.0
                };
                if overflow_l {
                    edge_fade *= ((dx - rc.left) as f32 / fade_w).clamp(0.0, 1.0);
                }
                let a_eff = alpha * edge_fade;
                let cr = ((px >> 16) & 0xFF) as f32;
                let cg = ((px >> 8) & 0xFF) as f32;
                let cb = (px & 0xFF) as f32;
                let fx = (x as i32 - actual_pad_l) as f32;
                dib[d_row + dx as usize] = shade_lyric_pixel(
                    dib[d_row + dx as usize],
                    cr,
                    cg,
                    cb,
                    gv,
                    fx,
                    sung_local,
                    feather,
                    bloom_sigma,
                    is_note,
                    note_pulse,
                    plain_color,
                    head_col,
                    gl_r,
                    gl_g,
                    gl_b,
                    glow_strength,
                    glow_mul,
                    a_eff,
                    do_glow,
                );
            }
        }
    }

    /// Renders island text using the 2x UI font + bilinear downsampling so text size scales
    /// smoothly frame-by-frame alongside the island's bass pulse.
    #[allow(clippy::too_many_arguments)]
    unsafe fn draw_island_lyric_layer(
        &mut self,
        sidx: usize,
        aidx: usize,
        dc: HDC,
        text_rc: RECT,
        text: &str,
        sung_px: f32,
        is_note: bool,
        alpha: f32,
        glow_strength: f32,
        y_off_f: f32,
        dpi_scale: f32,
        text_scale: f32,
        plain_color: Option<u32>,
    ) {
        if alpha <= 0.01 || text.is_empty() || self.dib_bits.is_null() {
            return;
        }
        let font_1x = self.slots[sidx].ui_font;
        let font_hi = self.slots[sidx].ui_font_hi;
        if font_hi == 0 {
            return;
        }
        let txt_w_hi = Self::measure_text_w(dc, font_hi, text);
        if txt_w_hi <= 0 {
            return;
        }
        let txt_w_1x = if font_1x != 0 {
            Self::measure_text_w(dc, font_1x, text).max(1) as f32
        } else {
            (txt_w_hi as f32 * 0.5).max(1.0)
        };
        let hi_ratio = (txt_w_hi as f32 / txt_w_1x).max(0.5);
        let avail_w = (text_rc.right - text_rc.left).max(1) as f32;
        let raw_dest_w = txt_w_1x * text_scale;
        let fit_scale = if raw_dest_w > avail_w {
            (text_scale * (avail_w / raw_dest_w)).max(text_scale * 0.56)
        } else {
            text_scale
        };
        let step = hi_ratio / fit_scale.max(0.35);

        let pad_hi = (16.0 * dpi_scale).round().max(12.0) as i32;
        let sw = (txt_w_hi + pad_hi * 2).max(1);
        let sh = ((36.0 * dpi_scale).ceil() as i32 * 2).max(52);
        if !self.lyric_scratch.ensure(dc, sw, sh) {
            return;
        }

        let sc_w = self.lyric_scratch.w as usize;
        let sc_bits = std::slice::from_raw_parts_mut(self.lyric_scratch.bits, sc_w * sh as usize);
        for y in 0..sh as usize {
            sc_bits[y * sc_w..y * sc_w + sw as usize].fill(0);
        }

        let sdc = self.lyric_scratch.dc;
        let old_font = SelectObject(sdc, font_hi);
        SetBkMode(sdc, TRANSPARENT as i32);
        SetTextColor(sdc, rgb(255, 255, 255));
        let mut wide: Vec<u16> = text.encode_utf16().collect();
        let mut s_rc = RECT {
            left: pad_hi,
            top: 0,
            right: sw,
            bottom: sh,
        };
        DrawTextW(sdc, wide.as_mut_ptr(), wide.len() as i32, &mut s_rc, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
        if old_font != 0 {
            SelectObject(sdc, old_font);
        }
        GdiFlush();

        let (uw, uh) = (sw as usize, sh as usize);
        let glow_mul = (self.lyric_style.glow_pct.min(200) as f32) / 100.0;
        let do_glow = plain_color.is_none() && glow_mul > 0.001 && glow_strength > 0.001;
        let note_pulse = 0.65 + 0.35 * self.title_anim[aidx].note_phase.sin();
        let sung_hi = sung_px * hi_ratio;
        let feather_hi = 10.0 * dpi_scale * hi_ratio;
        let bloom_sigma_hi = 16.0 * dpi_scale * hi_ratio;

        if do_glow {
            let rad = (3.0 * dpi_scale * hi_ratio).round().clamp(3.0, 14.0) as i32;
            fill_lyric_glow_map(
                sc_bits,
                sc_w,
                uw,
                uh,
                pad_hi,
                sung_hi,
                is_note,
                note_pulse,
                feather_hi,
                bloom_sigma_hi,
                rad,
                &mut self.lyric_scratch.src_glow,
                &mut self.lyric_scratch.blur_tmp,
                &mut self.lyric_scratch.glow,
            );
        }

        let (gl_r, gl_g, gl_b, head_col) = lyric_glow_colors(self.lyric_style.glow_color, glow_mul);
        let dest_txt_w = txt_w_1x * fit_scale;
        let dest_start_x = if dest_txt_w > avail_w + 0.5 {
            text_rc.left as f32
        } else {
            text_rc.left as f32 + (avail_w - dest_txt_w) * 0.5
        };
        let dest_cy = (text_rc.top + text_rc.bottom) as f32 * 0.5 + y_off_f;
        let overflow_l = false;
        let overflow_r = dest_txt_w > avail_w + 0.5;
        let fade_w = 12.0 * dpi_scale * fit_scale.clamp(0.65, 1.3);

        let y0 = text_rc.top.max(0);
        let y1 = text_rc.bottom.min(self.height);
        let x0 = text_rc.left.max(0);
        let x1 = text_rc.right.min(self.width);
        let stride = self.width as usize;
        let dib = std::slice::from_raw_parts_mut(self.dib_bits, (self.width * self.height) as usize);

        for dy in y0..y1 {
            let sy = uh as f32 * 0.5 + ((dy as f32 + 0.5) - dest_cy) * step - 0.5;
            if sy <= -1.0 || sy >= uh as f32 {
                continue;
            }
            let d_row = dy as usize * stride;
            for dx in x0..x1 {
                let sx = pad_hi as f32 + ((dx as f32 + 0.5) - dest_start_x) * step - 0.5;
                let (cr, cg, cb, gv) = sample_bilinear_rgba_glow(
                    sc_bits,
                    sc_w,
                    &self.lyric_scratch.glow,
                    uw,
                    uh,
                    sx,
                    sy,
                    do_glow,
                );
                if cr <= 0.5 && cg <= 0.5 && cb <= 0.5 && gv <= 0.002 {
                    continue;
                }
                let mut edge_fade = if overflow_r {
                    ((text_rc.right - dx) as f32 / fade_w).clamp(0.0, 1.0)
                } else {
                    1.0
                };
                if overflow_l {
                    edge_fade *= ((dx - text_rc.left) as f32 / fade_w).clamp(0.0, 1.0);
                }
                let a_eff = alpha * edge_fade;
                let fx = sx - pad_hi as f32;
                dib[d_row + dx as usize] = shade_lyric_pixel(
                    dib[d_row + dx as usize],
                    cr,
                    cg,
                    cb,
                    gv,
                    fx,
                    sung_hi,
                    feather_hi,
                    bloom_sigma_hi,
                    is_note,
                    note_pulse,
                    plain_color,
                    head_col,
                    gl_r,
                    gl_g,
                    gl_b,
                    glow_strength,
                    glow_mul,
                    a_eff,
                    do_glow,
                );
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn measure_island_extra_w(
        &self,
        dc: HDC,
        sidx: usize,
        mon: &MonitorLocalRect,
        on: bool,
        size: IslandSize,
        content: IslandContent,
        tkey: &str,
    ) -> f32 {
        if !on || content == IslandContent::Eq || tkey.is_empty() {
            return 0.0;
        }
        let scale = (self.slots[sidx.min(1)].dpi.max(96) as f32) / 96.0;
        let sz = size.factor();
        let (base_w, chrome) = match content {
            IslandContent::Eq => (172.0, 0.0),
            IslandContent::Combo => (320.0, 75.0),
            IslandContent::Lyrics | IslandContent::Track => (276.0, 28.0),
        };
        let font_1x = self.slots[sidx.min(1)].ui_font;
        let txt_w_1x = if font_1x != 0 {
            Self::measure_text_w(dc, font_1x, tkey) as f32
        } else {
            0.0
        };
        let text_scale_nom = (sz * 0.90 + 0.12).clamp(0.84, 1.44);
        let desired_text_w = (txt_w_1x / scale.max(0.5)) * text_scale_nom;
        let needed_w = desired_text_w + chrome * sz + 14.0 * sz;
        let mon_w = (mon.work_rect.right - mon.work_rect.left).max(320) as f32;
        let max_w = ((mon_w / scale.max(0.5) / 1.14) * 0.62).clamp(base_w * sz, 660.0 * sz);
        (needed_w.clamp(base_w * sz, max_w) - base_w * sz).max(0.0)
    }

    unsafe fn draw_dynamic_island(
        &mut self,
        dc: HDC,
        sidx: usize,
        anim_idx: usize,
        mon: &MonitorLocalRect,
        track_label: Option<&str>,
        track_progress: Option<f32>,
    ) -> Option<RECT> {
        if self.dib_bits.is_null() {
            return None;
        }
        let st = &self.island_anim[sidx];
        let alpha = st.alpha.clamp(0.0, 1.0);
        if alpha <= 0.01 {
            return None;
        }
        let scale = (self.slots[sidx].dpi.max(96) as f32) / 96.0;
        let sz = st.size.factor();
        let notch = st.style == IslandStyle::Notch;
        let content = st.content;
        let bass = st.bass;
        let punch = st.punch;
        let mid = st.mid;
        let high = st.high;
        let (mb, mp) = if st.bass_move { (bass, punch) } else { (0.0, 0.0) };

        let (base_w, base_h) = match content {
            IslandContent::Eq => (172.0, 28.0),
            IslandContent::Combo => (320.0, 30.0),
            IslandContent::Lyrics | IslandContent::Track => (276.0, 29.0),
        };
        let bass_drive = (0.35 * mb + 0.65 * mp).clamp(0.0, 1.0);
        let bass_zoom = if content == IslandContent::Eq {
            1.0
        } else {
            1.0 + 0.14 * bass_drive
        };
        let (pill_w, pill_h) = if content == IslandContent::Eq {
            (
                (base_w * sz + 10.0 * sz * (0.5 * mb + 0.5 * mp)) * scale,
                (base_h * sz + 1.2 * sz * mp) * scale,
            )
        } else {
            (
                (base_w * sz + st.extra_w) * bass_zoom * scale,
                base_h * sz * bass_zoom * scale,
            )
        };
        let cx = (mon.work_rect.left + mon.work_rect.right) as f32 * 0.5;
        let top_f = if notch {
            mon.work_rect.top as f32
        } else {
            mon.work_rect.top as f32 + 8.0 * scale
        };
        let cy = top_f + pill_h * if notch { 0.52 } else { 0.50 };
        let hw = pill_w * 0.5;
        let hh = pill_h * 0.5;
        let rad = hh;
        let r_bot = (10.0 * sz * bass_zoom * scale).min(pill_h * 0.48);
        let ear_r = (6.0 * sz * bass_zoom * scale).min(pill_h * 0.35);
        let outer_hw = hw + if notch { ear_r } else { 0.0 };
        let pad = (2.0 * scale).ceil() as i32;

        let rc = RECT {
            left: ((cx - outer_hw).floor() as i32 - pad).max(mon.monitor_rect.left).max(0),
            top: (top_f.floor() as i32 - if notch { 0 } else { pad }).max(mon.monitor_rect.top).max(0),
            right: ((cx + outer_hw).ceil() as i32 + pad).min(mon.monitor_rect.right).min(self.width),
            bottom: ((top_f + pill_h).ceil() as i32 + pad).min(mon.monitor_rect.bottom).min(self.height),
        };
        if rc.right <= rc.left || rc.bottom <= rc.top {
            return None;
        }

        let u_scale = scale * sz * bass_zoom;
        let show_icon = content == IslandContent::Eq;
        let icon_cx = cx - hw + 17.0 * u_scale;
        let ik = u_scale;
        let chev = [
            ((icon_cx - 3.0 * ik, cy - 2.8 * ik), (icon_cx + 0.2 * ik, cy)),
            ((icon_cx + 0.2 * ik, cy), (icon_cx - 3.0 * ik, cy + 2.8 * ik)),
        ];
        let under = ((icon_cx + 1.3 * ik, cy + 2.8 * ik), (icon_cx + 4.8 * ik, cy + 2.8 * ik));
        let icon_half = 0.8 * u_scale;
        let icon_lum = 205.0 + 35.0 * mp.clamp(0.0, 1.0);

        const MAX_BARS: usize = 18;
        let n_bars = match content {
            IslandContent::Eq => 18,
            IslandContent::Combo => 6,
            _ => 0,
        };
        let eq_left = if show_icon {
            icon_cx + 12.0 * u_scale
        } else {
            cx - hw + 15.0 * u_scale
        };
        let eq_right = if content == IslandContent::Combo {
            eq_left + 38.0 * u_scale
        } else {
            cx + hw - 13.0 * u_scale
        };
        let eq_w = if n_bars > 0 {
            (eq_right - eq_left).max(16.0 * u_scale)
        } else {
            0.0
        };
        let pitch = if n_bars > 0 { eq_w / n_bars as f32 } else { 1.0 };
        let bar_w = (pitch * 0.54).max(1.4 * u_scale);
        let max_eq_h = (pill_h - 11.0 * u_scale).max(5.5 * u_scale);
        let min_eq_h = 2.0 * u_scale;
        let bot_y = cy + max_eq_h * 0.5;
        let mut bar_top = [0.0f32; MAX_BARS];
        let mut bar_en = [0.0f32; MAX_BARS];
        if n_bars > 0 {
            for i in 0..n_bars {
                let u = i as f32 / (n_bars - 1).max(1) as f32;
                let wave_mod = 0.86 + 0.14 * (st.wave - u * 4.5).sin();
                let band = if u < 0.38 {
                    let k = 1.0 - u / 0.38;
                    (0.55 * bass + 0.65 * punch) * (0.75 + 0.25 * k)
                } else if u < 0.72 {
                    let k = (u - 0.38) / 0.34;
                    (bass * 0.35 + mid * 0.85) * (0.95 - 0.15 * k)
                } else {
                    let k = (u - 0.72) / 0.28;
                    (mid * 0.40 + high * 0.85) * (0.90 - 0.20 * k)
                };
                let e = (band * wave_mod).clamp(0.0, 1.0);
                bar_en[i] = e;
                bar_top[i] = bot_y - (min_eq_h + e * (max_eq_h - min_eq_h));
            }
        }

        let rim_w = 1.0 * scale;
        let bass_glow = (0.3 * mb + 0.7 * mp).clamp(0.0, 1.0);
        let (body_rgb, rim_rgb, eq_tint, prog_bg_rgb, def_prog_rgb) = match st.theme {
            IslandTheme::Dark => {
                let rl = if notch { 40.0 + 20.0 * mp } else { 46.0 + 36.0 * bass_glow };
                let bd = if notch { (9.0, 10.0, 12.0) } else { (15.0, 16.0, 19.0) };
                (bd, (rl, rl + 1.0, rl + 3.0), (242.0, 244.0, 248.0), (34.0, 37.0, 46.0), (208.0, 214.0, 226.0))
            }
            IslandTheme::Oled => {
                let rl = if notch { 0.0 } else { 15.0 + 18.0 * bass_glow };
                ((0.0, 0.0, 0.0), (rl, rl, (rl + 1.0).min(255.0)), (248.0, 249.0, 252.0), (14.0, 14.0, 16.0), (236.0, 238.0, 244.0))
            }
            IslandTheme::Adaptive => {
                let k = if notch { 0.78 } else { 1.0 };
                let bd = (st.body_rgb[0] * k, st.body_rgb[1] * k, st.body_rgb[2] * k);
                let rm_mix = 0.34 + 0.22 * bass_glow;
                let rm = (
                    bd.0 + (st.accent_rgb[0] - bd.0) * rm_mix,
                    bd.1 + (st.accent_rgb[1] - bd.1) * rm_mix,
                    bd.2 + (st.accent_rgb[2] - bd.2) * rm_mix,
                );
                let eq = (
                    242.0 + (st.accent_rgb[0] - 242.0) * 0.58,
                    244.0 + (st.accent_rgb[1] - 244.0) * 0.58,
                    248.0 + (st.accent_rgb[2] - 248.0) * 0.58,
                );
                let pbg = ((bd.0 + 18.0).min(255.0), (bd.1 + 19.0).min(255.0), (bd.2 + 22.0).min(255.0));
                let ac = (st.accent_rgb[0], st.accent_rgb[1], st.accent_rgb[2]);
                (bd, rm, eq, pbg, ac)
            }
        };
        let prog_opt = if content != IslandContent::Eq { track_progress } else { None };
        let prog_y0 = top_f + pill_h - rim_w - 2.6 * scale;
        let prog_l = cx - hw + rim_w;
        let prog_r = cx + hw - rim_w;
        let (pr_r, pr_g, pr_b) = match self.lyric_style.glow_color {
            Some(c) => (
                ((c >> 16) & 0xFF) as f32,
                ((c >> 8) & 0xFF) as f32,
                (c & 0xFF) as f32,
            ),
            None => def_prog_rgb,
        };

        let stride = self.width as usize;
        let dib = std::slice::from_raw_parts_mut(self.dib_bits, (self.width * self.height) as usize);

        for y in rc.top..rc.bottom {
            let fy = y as f32 + 0.5;
            let row = y as usize * stride;
            for x in rc.left..rc.right {
                let fx = x as f32 + 0.5;
                let d = if notch {
                    notch_sdf((fx - cx).abs(), fy - top_f, hw, pill_h, r_bot, ear_r)
                } else {
                    pill_sdf(fx - cx, fy - cy, hw, hh, rad)
                };
                if d >= 0.5 {
                    continue;
                }

                let cov_pill = (0.5 - d).clamp(0.0, 1.0) * alpha;
                let inner = (0.5 - (d + rim_w)).clamp(0.0, 1.0);
                let mut r = rim_rgb.0 + (body_rgb.0 - rim_rgb.0) * inner;
                let mut gr = rim_rgb.1 + (body_rgb.1 - rim_rgb.1) * inner;
                let mut b = rim_rgb.2 + (body_rgb.2 - rim_rgb.2) * inner;

                if show_icon && fx < icon_cx + 7.5 * u_scale {
                    let gd = chev
                        .iter()
                        .map(|(a, pt)| seg_dist_2d(fx, fy, *a, *pt))
                        .fold(f32::MAX, f32::min)
                        .min(seg_dist_2d(fx, fy, under.0, under.1));
                    let cov = (icon_half + 0.5 - gd).clamp(0.0, 1.0);
                    if cov > 0.0 {
                        let il = icon_lum / 255.0;
                        r += (eq_tint.0 * il - r) * cov;
                        gr += (eq_tint.1 * il - gr) * cov;
                        b += ((eq_tint.2 * il).min(255.0) - b) * cov;
                    }
                } else if n_bars > 0 && fx >= eq_left && fx < eq_left + n_bars as f32 * pitch {
                    let bi = ((fx - eq_left) / pitch) as usize;
                    if bi < n_bars {
                        let local_x = (fx - eq_left) - bi as f32 * pitch;
                        if local_x <= bar_w && fy >= bar_top[bi] && fy <= bot_y {
                            let lum = (132.0 + 114.0 * bar_en[bi]) / 246.0;
                            r = (eq_tint.0 * lum).min(255.0);
                            gr = (eq_tint.1 * lum).min(255.0);
                            b = (eq_tint.2 * lum).min(255.0);
                        }
                    }
                }
                if let Some(p) = prog_opt {
                    if inner > 0.02 && fy >= prog_y0 {
                        let v_cov = (fy - prog_y0).clamp(0.0, 1.0) * inner;
                        let u = ((fx - prog_l) / (prog_r - prog_l).max(1.0)).clamp(0.0, 1.0);
                        let (tr, tg, tb) = if u <= p {
                            (pr_r, pr_g, pr_b)
                        } else {
                            prog_bg_rgb
                        };
                        r += (tr - r) * v_cov;
                        gr += (tg - gr) * v_cov;
                        b += (tb - b) * v_cov;
                    }
                }

                let dst = dib[row + x as usize];
                let dr = ((dst >> 16) & 0xFF) as f32;
                let dg = ((dst >> 8) & 0xFF) as f32;
                let db = (dst & 0xFF) as f32;
                let out_r = (dr + (r - dr) * cov_pill).clamp(0.0, 255.0);
                let out_g = (dg + (gr - dg) * cov_pill).clamp(0.0, 255.0);
                let out_b = (db + (b - db) * cov_pill).clamp(0.0, 255.0);
                dib[row + x as usize] = 0xFF00_0000
                    | ((out_r.round() as u32) << 16)
                    | ((out_g.round() as u32) << 8)
                    | (out_b.round() as u32);
            }
        }

        if content != IslandContent::Eq {
            let text_left = if content == IslandContent::Combo {
                (eq_right + 8.0 * u_scale).round() as i32
            } else {
                (cx - hw + 14.0 * u_scale).round() as i32
            };
            let text_right = (cx + hw - 14.0 * u_scale).round() as i32;
            let text_top = (top_f + 2.0 * scale).round() as i32;
            let text_bot = (top_f + pill_h - if prog_opt.is_some() { 3.6 } else { 2.0 } * scale).round() as i32;
            let text_rc = RECT {
                left: text_left.max(rc.left),
                top: text_top.max(rc.top),
                right: text_right.min(rc.right),
                bottom: text_bot.min(rc.bottom),
            };
            let avail_w = text_rc.right - text_rc.left;
            let font_slot = sidx.min(1);
            let font_hi = self.slots[font_slot].ui_font_hi;
            let text_scale = (sz * 0.90 + 0.12).clamp(0.84, 1.44) * bass_zoom;
            if avail_w > 12 && text_rc.bottom > text_rc.top && font_hi != 0 {
                let aidx = anim_idx.min(1);
                match content {
                    IslandContent::Track => {
                        let empty_txt = match self.lang {
                            Lang::Ru => "нет трека",
                            Lang::En => "no track",
                        };
                        let (txt, col) = match track_label {
                            Some(t) if !t.trim().is_empty() => (t, rgb(236, 238, 242)),
                            _ => (empty_txt, rgb(104, 108, 120)),
                        };
                        self.draw_island_lyric_layer(
                            font_slot,
                            aidx,
                            dc,
                            text_rc,
                            txt,
                            0.0,
                            false,
                            alpha,
                            0.0,
                            0.0,
                            scale,
                            text_scale,
                            Some(col),
                        );
                    }
                    IslandContent::Lyrics | IslandContent::Combo => {
                        let has_lyric = self.title_anim[aidx].has_lyric && !self.title_anim[aidx].cur_text.is_empty();
                        if has_lyric {
                            let line_fade = self.title_anim[aidx].line_fade;
                            let glow_a = self.title_anim[aidx].glow_a;
                            if !self.title_anim[aidx].prev_text.is_empty() && line_fade < 0.998 {
                                let prev = self.title_anim[aidx].prev_text.clone();
                                let prev_note = self.title_anim[aidx].prev_note;
                                let prev_sung = self.title_anim[aidx].prev_sung_px;
                                let y_off_f = -4.0 * scale * line_fade;
                                self.draw_island_lyric_layer(
                                    font_slot,
                                    aidx,
                                    dc,
                                    text_rc,
                                    &prev,
                                    prev_sung,
                                    prev_note,
                                    (1.0 - line_fade) * alpha,
                                    glow_a.max(0.35) * (1.0 - line_fade) * alpha,
                                    y_off_f,
                                    scale,
                                    text_scale,
                                    None,
                                );
                            }
                            let cur = self.title_anim[aidx].cur_text.clone();
                            let cur_note = self.title_anim[aidx].cur_note;
                            let cur_sung = self.title_anim[aidx].cur_sung_px;
                            let y_off_f = 4.0 * scale * (1.0 - line_fade);
                            self.draw_island_lyric_layer(
                                font_slot,
                                aidx,
                                dc,
                                text_rc,
                                &cur,
                                cur_sung,
                                cur_note,
                                line_fade * alpha,
                                glow_a * line_fade * alpha,
                                y_off_f,
                                scale,
                                text_scale,
                                None,
                            );
                        } else {
                            let (txt, col) = match track_label {
                                Some(t) if !t.trim().is_empty() => (t, rgb(156, 160, 170)),
                                _ => ("♪", rgb(156, 160, 170)),
                            };
                            self.draw_island_lyric_layer(
                                font_slot,
                                aidx,
                                dc,
                                text_rc,
                                txt,
                                0.0,
                                false,
                                alpha,
                                0.0,
                                0.0,
                                scale,
                                text_scale,
                                Some(col),
                            );
                        }
                    }
                    IslandContent::Eq => {}
                }
            }
        }
        Some(rc)
    }

    unsafe fn draw_cmd_frame(
        &mut self,
        slot_idx: usize,
        dc: HDC,
        buf: &TerminalBuffer,
        work: &RECT,
        normal_title: &str,
        paused: bool,
    ) -> (i32, i32) {
        let sf = &self.slots[slot_idx.min(1)];
        let pad_x = 1;
        let pad_y = 1;
        let title_h = sf.titlebar_height();
        let grid_w = buf.cols as i32 * sf.cell_w;
        let grid_h = buf.rows as i32 * sf.cell_h;
        let win_w = grid_w + pad_x * 2;
        let win_h = title_h + grid_h + pad_y;

        let work_w = work.right - work.left;
        let work_h = work.bottom - work.top;
        let wx = work.left + ((work_w - win_w) / 2).max(0);
        let wy = work.top + ((work_h - win_h) / 2).max(0);

        let win_rc = RECT {
            left: wx,
            top: wy,
            right: wx + win_w,
            bottom: wy + win_h,
        };
        FillRect(dc, &win_rc, self.brush_cmd_bg);

        let title_rc = RECT {
            left: wx + 1,
            top: wy + 1,
            right: wx + win_w - 1,
            bottom: wy + title_h,
        };
        FillRect(dc, &title_rc, self.brush_titlebar);
        FrameRect(dc, &win_rc, self.brush_border);

        let icon_sz = (title_h - 10).max(12);
        let icon_x = wx + 8;
        let icon_y = wy + (title_h - icon_sz) / 2;
        let icon_rc = RECT {
            left: icon_x,
            top: icon_y,
            right: icon_x + icon_sz,
            bottom: icon_y + icon_sz,
        };
        FillRect(dc, &icon_rc, self.brush_cmd_bg);
        FrameRect(dc, &icon_rc, self.brush_border);

        self.title_txt_rc[slot_idx.min(1)] = RECT {
            left: icon_x + icon_sz + 8,
            top: wy + 1,
            right: wx + win_w - 110,
            bottom: wy + title_h,
        };
        self.draw_title_text(slot_idx, dc, normal_title, paused, false);
        let old_font = 0;

        if old_font != 0 {

            SelectObject(dc, old_font);
        }

        let old_pen = SelectObject(dc, self.pen_caption);
        let cy = wy + title_h / 2;
        let btn_w = 32;
        let x_min = wx + win_w - btn_w * 3 + 11;
        MoveToEx(dc, x_min, cy, std::ptr::null_mut());
        LineTo(dc, x_min + 10, cy);

        let x_max = wx + win_w - btn_w * 2 + 11;
        let sq = RECT {
            left: x_max,
            top: cy - 4,
            right: x_max + 10,
            bottom: cy + 5,
        };
        FrameRect(dc, &sq, self.brush_border);

        let x_cls = wx + win_w - btn_w + 11;
        MoveToEx(dc, x_cls, cy - 4, std::ptr::null_mut());
        LineTo(dc, x_cls + 9, cy + 5);
        MoveToEx(dc, x_cls + 8, cy - 4, std::ptr::null_mut());
        LineTo(dc, x_cls - 1, cy + 5);
        SelectObject(dc, old_pen);

        (wx + pad_x, wy + title_h)
    }

    pub fn blit_to_dc(&self, hdc: HDC, ps_rc: &RECT) {
        if self.mem_dc == 0 {
            return;
        }
        let w = (ps_rc.right - ps_rc.left).max(0);
        let h = (ps_rc.bottom - ps_rc.top).max(0);
        if w == 0 || h == 0 {
            return;
        }
        unsafe {
            BitBlt(
                hdc,
                ps_rc.left,
                ps_rc.top,
                w,
                h,
                self.mem_dc,
                ps_rc.left,
                ps_rc.top,
                SRCCOPY,
            );
        }
    }
}

fn push_coalesced_rect(list: &mut Vec<RECT>, rc: RECT, max_rects: usize) {
    if rc.right <= rc.left || rc.bottom <= rc.top {
        return;
    }
    if let Some(last) = list.last_mut() {
        let gap_y = rc.top - last.bottom;
        let x_overlap = rc.left <= last.right && rc.right >= last.left;
        if gap_y >= -2 && gap_y <= 2 && x_overlap {
            last.left = last.left.min(rc.left);
            last.top = last.top.min(rc.top);
            last.right = last.right.max(rc.right);
            last.bottom = last.bottom.max(rc.bottom);
            return;
        }
    }
    list.push(rc);
    if list.len() > max_rects {
        let mut best_i = 0usize;
        let mut best_area = i64::MAX;
        for i in 0..list.len() - 1 {
            let a = list[i];
            let b = list[i + 1];
            let ux0 = a.left.min(b.left);
            let uy0 = a.top.min(b.top);
            let ux1 = a.right.max(b.right);
            let uy1 = a.bottom.max(b.bottom);
            let u_area = (ux1 - ux0) as i64 * (uy1 - uy0) as i64;
            let s_area = (a.right - a.left) as i64 * (a.bottom - a.top) as i64
                + (b.right - b.left) as i64 * (b.bottom - b.top) as i64;
            let waste = u_area - s_area;
            if waste < best_area {
                best_area = waste;
                best_i = i;
            }
        }
        let a = list[best_i];
        let b = list.remove(best_i + 1);
        list[best_i] = RECT {
            left: a.left.min(b.left),
            top: a.top.min(b.top),
            right: a.right.max(b.right),
            bottom: a.bottom.max(b.bottom),
        };
    }
}

#[inline]
fn pill_sdf(dx: f32, dy: f32, hw: f32, hh: f32, r: f32) -> f32 {
    let qx = dx.abs() - (hw - r);
    let qy = dy.abs() - (hh - r);
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
}

#[inline]
fn notch_sdf(dx: f32, dy: f32, hw: f32, h: f32, r_bot: f32, ear_r: f32) -> f32 {
    if dy < 0.0 {
        return 100.0;
    }
    if dy <= ear_r {
        if dx <= hw + ear_r {
            return ear_r - (dx - (hw + ear_r)).hypot(dy - ear_r);
        }
        return (dx - (hw + ear_r)).hypot(dy);
    }
    if dy <= h - r_bot {
        return dx - hw;
    }
    let qx = dx - (hw - r_bot);
    let qy = dy - (h - r_bot);
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r_bot
}

#[inline]
fn seg_dist_2d(px: f32, py: f32, a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    if len2 <= 1e-6 {
        return (px - a.0).hypot(py - a.1);
    }
    let t = (((px - a.0) * dx + (py - a.1) * dy) / len2).clamp(0.0, 1.0);
    (px - a.0 - dx * t).hypot(py - a.1 - dy * t)
}

fn box_blur_2d(src: &[f32], tmp: &mut Vec<f32>, dst: &mut Vec<f32>, w: usize, h: usize, r: i32) {
    let len = w * h;
    tmp.resize(len, 0.0);
    dst.resize(len, 0.0);
    if len == 0 {
        return;
    }
    let div = (r * 2 + 1) as f32;
    for y in 0..h {
        let row = y * w;
        let mut sum = 0.0f32;
        for k in 0..=r {
            if (k as usize) < w {
                sum += src[row + k as usize];
            }
        }
        tmp[row] = sum / div;
        for x in 1..w as i32 {
            let add = x + r;
            let sub = x - r - 1;
            if (add as usize) < w {
                sum += src[row + add as usize];
            }
            if sub >= 0 {
                sum -= src[row + sub as usize];
            }
            tmp[row + x as usize] = sum / div;
        }
    }
    for x in 0..w {
        let mut sum = 0.0f32;
        for k in 0..=r {
            if (k as usize) < h {
                sum += tmp[k as usize * w + x];
            }
        }
        dst[x] = sum / div;
        for y in 1..h as i32 {
            let add = y + r;
            let sub = y - r - 1;
            if (add as usize) < h {
                sum += tmp[add as usize * w + x];
            }
            if sub >= 0 {
                sum -= tmp[sub as usize * w + x];
            }
            dst[y as usize * w + x] = sum / div;
        }
    }
}

impl Drop for GdiRenderer {
    fn drop(&mut self) {
        self.release_backbuffer();
        unsafe {
            self.lyric_scratch.release();
            self.slots[0].release();
            self.slots[1].release();
            if self.brush_desktop != 0 {
                DeleteObject(self.brush_desktop);
            }
            if self.brush_cmd_bg != 0 {
                DeleteObject(self.brush_cmd_bg);
            }
            if self.brush_black != 0 {
                DeleteObject(self.brush_black);
            }
            if self.brush_titlebar != 0 {
                DeleteObject(self.brush_titlebar);
            }
            if self.brush_border != 0 {
                DeleteObject(self.brush_border);
            }
            if self.brush_error != 0 {
                DeleteObject(self.brush_error);
            }
            if self.brush_status != 0 {
                DeleteObject(self.brush_status);
            }
            if self.pen_caption != 0 {
                DeleteObject(self.pen_caption);
            }
        }
    }
}

/// Computes glow RGB channels (DIB 0xRRGGBB order) and tinted karaoke head COLORREF.
fn lyric_glow_colors(glow_color: Option<u32>, glow_mul: f32) -> (f32, f32, f32, u32) {
    let (gl_r, gl_g, gl_b) = match glow_color {
        Some(c) => (
            ((c >> 16) & 0xFF) as f32,
            ((c >> 8) & 0xFF) as f32,
            (c & 0xFF) as f32,
        ),
        None => (255.0f32, 255.0f32, 255.0f32),
    };
    let head_col = if glow_color.is_some() && glow_mul > 0.001 {
        let tint = rgb(gl_r as u8, gl_g as u8, gl_b as u8);
        lerp_rgb(rgb(255, 255, 255), tint, (0.35 * glow_mul).clamp(0.0, 0.55))
    } else {
        rgb(255, 255, 255)
    };
    (gl_r, gl_g, gl_b, head_col)
}

#[allow(clippy::too_many_arguments)]
fn fill_lyric_glow_map(
    sc_bits: &[u32],
    sc_w: usize,
    uw: usize,
    uh: usize,
    origin_x: i32,
    sung_local: f32,
    is_note: bool,
    note_pulse: f32,
    feather: f32,
    bloom_sigma: f32,
    rad: i32,
    src_glow: &mut Vec<f32>,
    blur_tmp: &mut Vec<f32>,
    glow: &mut Vec<f32>,
) {
    let len = uw * uh;
    src_glow.resize(len, 0.0);
    for y in 0..uh {
        let s_row = y * sc_w;
        let g_row = y * uw;
        for x in 0..uw {
            let px = sc_bits[s_row + x];
            let cr = ((px >> 16) & 0xFF) as f32;
            let cg = ((px >> 8) & 0xFF) as f32;
            let cb = (px & 0xFF) as f32;
            let lum = (cr * 77.0 + cg * 150.0 + cb * 29.0) * (1.0 / (255.0 * 256.0));
            let weight = if is_note {
                0.85 * note_pulse
            } else {
                let fx = (x as i32 - origin_x) as f32;
                let k_lit = 1.0 - smoothstep(sung_local - feather, sung_local + feather, fx);
                let d = (fx - sung_local) / bloom_sigma;
                let bloom = (-d * d).exp();
                0.36 * k_lit + 0.82 * bloom
            };
            src_glow[g_row + x] = lum * weight;
        }
    }
    box_blur_2d(src_glow, blur_tmp, glow, uw, uh, rad);
    src_glow.copy_from_slice(glow);
    box_blur_2d(src_glow, blur_tmp, glow, uw, uh, rad);
}

#[allow(clippy::too_many_arguments)]
#[inline]
fn sample_bilinear_rgba_glow(
    sc_bits: &[u32],
    sc_w: usize,
    glow: &[f32],
    uw: usize,
    uh: usize,
    sx: f32,
    sy: f32,
    do_glow: bool,
) -> (f32, f32, f32, f32) {
    if sx <= -1.0 || sy <= -1.0 || sx >= uw as f32 || sy >= uh as f32 {
        return (0.0, 0.0, 0.0, 0.0);
    }
    let x0 = sx.floor() as i32;
    let y0 = sy.floor() as i32;
    let tx = sx - x0 as f32;
    let ty = sy - y0 as f32;
    let x1 = x0 + 1;
    let y1 = y0 + 1;
    let mut r = 0.0f32;
    let mut g = 0.0f32;
    let mut b = 0.0f32;
    let mut gv = 0.0f32;
    for (yy, wy) in [(y0, 1.0 - ty), (y1, ty)] {
        if yy < 0 || yy >= uh as i32 {
            continue;
        }
        let yu = yy as usize;
        let s_row = yu * sc_w;
        let g_row = yu * uw;
        for (xx, wx) in [(x0, 1.0 - tx), (x1, tx)] {
            if xx < 0 || xx >= uw as i32 {
                continue;
            }
            let w = wx * wy;
            let xu = xx as usize;
            let px = sc_bits[s_row + xu];
            if px != 0 {
                r += ((px >> 16) & 0xFF) as f32 * w;
                g += ((px >> 8) & 0xFF) as f32 * w;
                b += (px & 0xFF) as f32 * w;
            }
            if do_glow {
                gv += glow[g_row + xu] * w;
            }
        }
    }
    (r, g, b, gv)
}

#[allow(clippy::too_many_arguments)]
#[inline]
fn shade_lyric_pixel(
    dst_px: u32,
    cov_r: f32,
    cov_g: f32,
    cov_b: f32,
    gv: f32,
    fx: f32,
    sung_local: f32,
    feather: f32,
    bloom_sigma: f32,
    is_note: bool,
    note_pulse: f32,
    plain_color: Option<u32>,
    head_col: u32,
    gl_r: f32,
    gl_g: f32,
    gl_b: f32,
    glow_strength: f32,
    glow_mul: f32,
    a_eff: f32,
    do_glow: bool,
) -> u32 {
    let mut r = ((dst_px >> 16) & 0xFF) as f32;
    let mut gr = ((dst_px >> 8) & 0xFF) as f32;
    let mut b = (dst_px & 0xFF) as f32;
    let max_g = if glow_mul > 1.0 { 0.98 } else { 0.92 };
    let g = if do_glow {
        (gv * glow_strength * glow_mul * a_eff * 1.35).clamp(0.0, max_g)
    } else {
        0.0
    };
    if g > 0.001 {
        r = (r + gl_r * g).min(255.0);
        gr = (gr + gl_g * g).min(255.0);
        b = (b + gl_b * g).min(255.0);
    }
    if cov_r > 0.5 || cov_g > 0.5 || cov_b > 0.5 {
        let unlit_col = rgb(104, 108, 120);
        let lit_col = rgb(242, 244, 248);
        let fg = if let Some(col) = plain_color {
            col
        } else if is_note {
            lerp_rgb(lit_col, head_col, note_pulse)
        } else {
            let k_lit = 1.0 - smoothstep(sung_local - feather, sung_local + feather, fx);
            let d = (fx - sung_local) / bloom_sigma;
            let bloom = (-d * d).exp();
            lerp_rgb(lerp_rgb(unlit_col, lit_col, k_lit), head_col, 0.62 * bloom)
        };
        let fr = (fg & 0xFF) as f32;
        let fg_g = ((fg >> 8) & 0xFF) as f32;
        let fb = ((fg >> 16) & 0xFF) as f32;
        let cr = (cov_r / 255.0) * a_eff;
        let cg = (cov_g / 255.0) * a_eff;
        let cb = (cov_b / 255.0) * a_eff;
        r += (fr - r) * cr;
        gr += (fg_g - gr) * cg;
        b += (fb - b) * cb;
    }
    0xFF00_0000
        | ((r.round() as u32).min(255) << 16)
        | ((gr.round() as u32).min(255) << 8)
        | (b.round() as u32).min(255)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colorref_conversion_and_blend_exact() {
        assert_eq!(colorref_to_bgra(rgb(0x12, 0x34, 0x56)), 0xFF12_3456);
        assert_eq!(blend_u8(10, 200, 0), 10);
        assert_eq!(blend_u8(10, 200, 255), 200);
        assert_eq!(blend_u8(0, 255, 128), 128);
    }

    #[test]
    fn coalesces_adjacent_dirty_bands_and_caps_count() {
        let mut rects = Vec::new();
        push_coalesced_rect(&mut rects, RECT { left: 10, top: 0, right: 100, bottom: 14 }, 4);
        push_coalesced_rect(&mut rects, RECT { left: 20, top: 14, right: 120, bottom: 28 }, 4);
        assert_eq!(rects.len(), 1);
        assert_eq!((rects[0].left, rects[0].top, rects[0].right, rects[0].bottom), (10, 0, 120, 28));

        for i in 1..=8 {
            push_coalesced_rect(
                &mut rects,
                RECT {
                    left: 0,
                    top: i * 100,
                    right: 50,
                    bottom: i * 100 + 10,
                },
                4,
            );
        }
        assert!(rects.len() <= 4);
    }

    #[test]
    fn lyric_glow_blur_preserves_bounds() {
        let mut src = vec![0.0f32; 9 * 5];
        src[2 * 9 + 4] = 1.0;
        let (mut tmp, mut dst) = (Vec::new(), Vec::new());
        box_blur_2d(&src, &mut tmp, &mut dst, 9, 5, 1);
        assert!(dst[2 * 9 + 4] > 0.05 && dst[2 * 9 + 3] > 0.0 && dst[0] == 0.0);
    }

    #[test]
    fn dynamic_island_sdf_and_anim_behave_cleanly() {
        assert!(pill_sdf(0.0, 0.0, 80.0, 14.0, 14.0) < -13.0);
        assert!(pill_sdf(82.0, 0.0, 80.0, 14.0, 14.0) > 1.0);
        assert!(notch_sdf(0.0, 10.0, 80.0, 28.0, 10.0, 6.0) < 0.0);
        assert!(notch_sdf(86.0, 0.5, 80.0, 28.0, 10.0, 6.0) > -2.0);
        let mut a = IslandAnim::new();
        assert!(a.update(true, IslandSize::Large, IslandStyle::Notch, IslandTheme::Dark, IslandContent::Eq, true, "", 0.0, None, None, 0.8, 0.9, 0.4, 0.2));
        assert!(a.alpha > 0.0 && a.bass > 0.0 && a.punch > 0.0);
        assert!(a.update(true, IslandSize::Medium, IslandStyle::Pill, IslandTheme::Adaptive, IslandContent::Combo, true, "Artist — Track", 40.0, Some(0.45), Some(([18.0, 36.0, 40.0], [130.0, 210.0, 220.0])), 0.5, 0.6, 0.0, 0.0));
        assert!(a.extra_w > 0.0);

        let mut buf = TerminalBuffer::new(20, 10);
        for c in &mut buf.cells {
            c.ch = '█';
            c.fg = rgb(30, 180, 120);
            c.bg = rgb(10, 45, 32);
        }
        let (bd, acc) = sample_wallpaper_palette(&buf);
        assert!(bd[1] > bd[0] && acc[1] > acc[0]);
    }

    #[test]
    fn island_lyric_bilinear_sampling_and_glow_scale_smoothly() {
        let mut sc_bits = vec![0u32; 8 * 4];
        sc_bits[1 * 8 + 3] = 0x00FF_FFFF;
        sc_bits[1 * 8 + 4] = 0x00FF_FFFF;
        let (mut src_glow, mut tmp, mut glow) = (Vec::new(), Vec::new(), Vec::new());
        fill_lyric_glow_map(
            &sc_bits,
            8,
            8,
            4,
            2,
            2.0,
            false,
            1.0,
            4.0,
            8.0,
            1,
            &mut src_glow,
            &mut tmp,
            &mut glow,
        );
        let (r0, g0, b0, gv0) = sample_bilinear_rgba_glow(&sc_bits, 8, &glow, 8, 4, 3.5, 1.0, true);
        let (_, _, _, _) = (g0, b0, 0, 0);
        assert!((r0 - 255.0).abs() < 0.01);
        assert!(gv0 > 0.01);
        let (r_half, _, _, gv_half) = sample_bilinear_rgba_glow(&sc_bits, 8, &glow, 8, 4, 2.5, 1.0, true);
        assert!(r_half > 120.0 && r_half < 135.0);
        assert!(gv_half > 0.0);
        let (r_out, _, _, gv_out) = sample_bilinear_rgba_glow(&sc_bits, 8, &glow, 8, 4, -2.0, 1.0, true);
        assert_eq!((r_out, gv_out), (0.0, 0.0));
    }

    #[test]
    fn ambient_cmd_titles_cover_all_8_slots_cleanly() {
        let mut uniq = std::collections::HashSet::new();
        for s in 0..8 {
            let t = super::ambient_cmd_title_for_slot(s);
            assert!(!t.is_empty());
            assert!(!t.contains("Command Prompt"));
            assert!(uniq.insert(t));
        }
        assert_eq!(uniq.len(), 8);
    }
}

static DESK_COLOR: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(rgb(10, 12, 16));

pub fn set_desk_color(c: u32) {
    DESK_COLOR.store(c, std::sync::atomic::Ordering::Relaxed);
}

fn desk_color() -> u32 {
    DESK_COLOR.load(std::sync::atomic::Ordering::Relaxed)
}
