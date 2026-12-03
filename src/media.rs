use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::{size_of, transmute, zeroed};
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::sync::{Arc, Mutex, OnceLock};

use windows_sys::Win32::Foundation::HMODULE;
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS,
    DeleteDC, DeleteObject, GdiFlush, GetDC, ReleaseDC, SelectObject,
};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

use crate::terminal::{Cell, TerminalBuffer, rgb};

pub fn is_media_file(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "tif" | "tiff"
    )
}

pub struct MediaFrame {
    pub rgb: Vec<u8>, // width * height * 3
    pub delay_ms: u32,
}

pub struct DecodedMedia {
    pub width: usize,
    pub height: usize,
    pub frames: Vec<MediaFrame>,
    pub total_ms: u32,
}

impl DecodedMedia {
    pub fn frame_at(&self, t_sec: f32) -> &MediaFrame {
        if self.frames.len() <= 1 || self.total_ms == 0 {
            return &self.frames[0];
        }
        let ms = ((t_sec.max(0.0) * 1000.0) as u64 % self.total_ms as u64) as u32;
        let mut acc = 0u32;
        for f in &self.frames {
            acc = acc.saturating_add(f.delay_ms);
            if ms < acc {
                return f;
            }
        }
        &self.frames[0]
    }
}

#[repr(C)]
struct GdiplusStartupInput {
    gdiplus_version: u32,
    debug_event_callback: usize,
    suppress_background_thread: i32,
    suppress_external_codecs: i32,
}

#[repr(C)]
struct PropertyItem {
    id: u32,
    length: u32,
    prop_type: u16,
    value: *mut c_void,
}

struct GdiplusApi {
    _token: usize,
    load_image: unsafe extern "system" fn(*const u16, *mut *mut c_void) -> i32,
    dispose_image: unsafe extern "system" fn(*mut c_void) -> i32,
    get_width: unsafe extern "system" fn(*mut c_void, *mut u32) -> i32,
    get_height: unsafe extern "system" fn(*mut c_void, *mut u32) -> i32,
    get_dims_count: unsafe extern "system" fn(*mut c_void, *mut u32) -> i32,
    get_dims_list: unsafe extern "system" fn(*mut c_void, *mut [u8; 16], u32) -> i32,
    get_frame_count: unsafe extern "system" fn(*mut c_void, *const [u8; 16], *mut u32) -> i32,
    select_frame: unsafe extern "system" fn(*mut c_void, *const [u8; 16], u32) -> i32,
    get_prop_size: unsafe extern "system" fn(*mut c_void, u32, *mut u32) -> i32,
    get_prop_item: unsafe extern "system" fn(*mut c_void, u32, u32, *mut c_void) -> i32,
    create_from_hdc: unsafe extern "system" fn(isize, *mut *mut c_void) -> i32,
    delete_graphics: unsafe extern "system" fn(*mut c_void) -> i32,
    set_interp_mode: unsafe extern "system" fn(*mut c_void, i32) -> i32,
    draw_image_rect: unsafe extern "system" fn(*mut c_void, *mut c_void, i32, i32, i32, i32) -> i32,
}

static GDIP: OnceLock<Option<GdiplusApi>> = OnceLock::new();
static CACHE: OnceLock<Mutex<HashMap<PathBuf, Option<Arc<DecodedMedia>>>>> = OnceLock::new();

fn api() -> Option<&'static GdiplusApi> {
    GDIP.get_or_init(|| unsafe {
        let dll: Vec<u16> = "gdiplus.dll\0".encode_utf16().collect();
        let hmod: HMODULE = LoadLibraryW(dll.as_ptr());
        if hmod == 0 {
            return None;
        }
        macro_rules! proc {
            ($name:literal) => {{
                let p = GetProcAddress(hmod, concat!($name, "\0").as_ptr());
                if p.is_none() {
                    return None;
                }
                transmute(p.unwrap())
            }};
        }
        let startup: unsafe extern "system" fn(*mut usize, *const GdiplusStartupInput, *mut c_void) -> i32 =
            proc!("GdiplusStartup");
        let input = GdiplusStartupInput {
            gdiplus_version: 1,
            debug_event_callback: 0,
            suppress_background_thread: 0,
            suppress_external_codecs: 0,
        };
        let mut token = 0usize;
        if startup(&mut token, &input, null_mut()) != 0 {
            return None;
        }
        Some(GdiplusApi {
            _token: token,
            load_image: proc!("GdipLoadImageFromFile"),
            dispose_image: proc!("GdipDisposeImage"),
            get_width: proc!("GdipGetImageWidth"),
            get_height: proc!("GdipGetImageHeight"),
            get_dims_count: proc!("GdipImageGetFrameDimensionsCount"),
            get_dims_list: proc!("GdipImageGetFrameDimensionsList"),
            get_frame_count: proc!("GdipImageGetFrameCount"),
            select_frame: proc!("GdipImageSelectActiveFrame"),
            get_prop_size: proc!("GdipGetPropertyItemSize"),
            get_prop_item: proc!("GdipGetPropertyItem"),
            create_from_hdc: proc!("GdipCreateFromHDC"),
            delete_graphics: proc!("GdipDeleteGraphics"),
            set_interp_mode: proc!("GdipSetInterpolationMode"),
            draw_image_rect: proc!("GdipDrawImageRectI"),
        })
    })
    .as_ref()
}

fn cache() -> &'static Mutex<HashMap<PathBuf, Option<Arc<DecodedMedia>>>> {
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn invalidate(path: &Path) {
    if let Ok(mut map) = cache().lock() {
        map.remove(path);
    }
}

pub fn get_or_load(path: &Path) -> Option<Arc<DecodedMedia>> {
    if let Ok(map) = cache().lock() {
        if let Some(hit) = map.get(path) {
            return hit.clone();
        }
    }
    let decoded = decode_file(path).map(Arc::new);
    if let Ok(mut map) = cache().lock() {
        if map.len() > 8 {
            map.clear();
        }
        map.insert(path.to_path_buf(), decoded.clone());
    }
    decoded
}

fn decode_file(path: &Path) -> Option<DecodedMedia> {
    let g = api()?;
    let wide: Vec<u16> = path
        .as_os_str()
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();

    unsafe {
        let mut img: *mut c_void = null_mut();
        if (g.load_image)(wide.as_ptr(), &mut img) != 0 || img.is_null() {
            return None;
        }

        let mut src_w = 0u32;
        let mut src_h = 0u32;
        if (g.get_width)(img, &mut src_w) != 0
            || (g.get_height)(img, &mut src_h) != 0
            || src_w == 0
            || src_h == 0
        {
            (g.dispose_image)(img);
            return None;
        }

        // Check multi-frame GIF dimensions & per-frame delays (PropertyTagFrameDelay = 0x5100).
        let mut dim_count = 0u32;
        let _ = (g.get_dims_count)(img, &mut dim_count);
        let mut dim_guid = [0u8; 16];
        let mut frame_count = 1u32;
        if dim_count > 0 {
            let mut dims = vec![[0u8; 16]; dim_count as usize];
            if (g.get_dims_list)(img, dims.as_mut_ptr(), dim_count) == 0 {
                dim_guid = dims[0];
                let _ = (g.get_frame_count)(img, &dim_guid, &mut frame_count);
            }
        }
        let frame_count = frame_count.clamp(1, 180);

        let mut delays = vec![100u32; frame_count as usize];
        if frame_count > 1 {
            const PROP_FRAME_DELAY: u32 = 0x5100;
            let mut prop_sz = 0u32;
            if (g.get_prop_size)(img, PROP_FRAME_DELAY, &mut prop_sz) == 0 && prop_sz >= size_of::<PropertyItem>() as u32 {
                let mut prop_buf = vec![0u8; prop_sz as usize];
                if (g.get_prop_item)(img, PROP_FRAME_DELAY, prop_sz, prop_buf.as_mut_ptr().cast()) == 0 {
                    let item = &*(prop_buf.as_ptr().cast::<PropertyItem>());
                    let n = (item.length as usize / 4).min(frame_count as usize);
                    if !item.value.is_null() && n > 0 {
                        let raw_delays = std::slice::from_raw_parts(item.value.cast::<u32>(), n);
                        for i in 0..n {
                            // Delays are in centiseconds (1/100 s); browsers/players clamp <=10ms to 100ms.
                            let ms = raw_delays[i].saturating_mul(10);
                            delays[i] = if ms < 20 { 100 } else { ms };
                        }
                    }
                }
            }
        }

        // Preserve original aspect ratio; static images up to 480x300, animated GIFs up to 320x200.
        let (max_w, max_h) = if frame_count > 1 { (320.0f32, 200.0f32) } else { (480.0f32, 300.0f32) };
        let scale = (max_w / src_w as f32).min(max_h / src_h as f32).min(1.0);
        let dst_w = ((src_w as f32 * scale).round() as usize).clamp(1, 480);
        let dst_h = ((src_h as f32 * scale).round() as usize).clamp(1, 300);

        let screen_dc = GetDC(0);
        let hdc = CreateCompatibleDC(screen_dc);
        ReleaseDC(0, screen_dc);

        let mut bmi: BITMAPINFO = zeroed();
        bmi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = dst_w as i32;
        bmi.bmiHeader.biHeight = -(dst_h as i32); // top-down
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB;

        let mut bits: *mut c_void = null_mut();
        let hbmp = CreateDIBSection(hdc, &bmi, DIB_RGB_COLORS, &mut bits, 0, 0);
        if hbmp == 0 || bits.is_null() {
            DeleteDC(hdc);
            (g.dispose_image)(img);
            return None;
        }
        let old_bmp = SelectObject(hdc, hbmp);

        let mut frames = Vec::with_capacity(frame_count as usize);
        let mut total_ms = 0u32;
        let dib_pixels = dst_w * dst_h;
        let dib_slice = std::slice::from_raw_parts_mut(bits.cast::<u32>(), dib_pixels);

        for fi in 0..frame_count {
            if frame_count > 1 {
                let _ = (g.select_frame)(img, &dim_guid, fi);
            }
            dib_slice.fill(0xFF00_0000);
            let mut gfx: *mut c_void = null_mut();
            if (g.create_from_hdc)(hdc, &mut gfx) == 0 && !gfx.is_null() {
                let _ = (g.set_interp_mode)(gfx, 7); // HighQualityBicubic
                let _ = (g.draw_image_rect)(gfx, img, 0, 0, dst_w as i32, dst_h as i32);
                (g.delete_graphics)(gfx);
            }
            GdiFlush();

            let mut rgb_buf = vec![0u8; dib_pixels * 3];
            for (i, &px) in dib_slice.iter().enumerate() {
                rgb_buf[i * 3] = ((px >> 16) & 0xff) as u8;
                rgb_buf[i * 3 + 1] = ((px >> 8) & 0xff) as u8;
                rgb_buf[i * 3 + 2] = (px & 0xff) as u8;
            }
            let d = delays[fi as usize];
            total_ms = total_ms.saturating_add(d);
            frames.push(MediaFrame {
                rgb: rgb_buf,
                delay_ms: d,
            });
        }

        SelectObject(hdc, old_bmp);
        DeleteObject(hbmp);
        DeleteDC(hdc);
        (g.dispose_image)(img);

        if frames.is_empty() {
            return None;
        }
        Some(DecodedMedia {
            width: dst_w,
            height: dst_h,
            frames,
            total_ms,
        })
    }
}

#[inline]
fn sample_bilinear(frame: &MediaFrame, w: usize, h: usize, u: f32, v: f32) -> (u8, u8, u8) {
    let fx = (u * (w.saturating_sub(1)) as f32).clamp(0.0, (w - 1) as f32);
    let fy = (v * (h.saturating_sub(1)) as f32).clamp(0.0, (h - 1) as f32);
    let x0 = fx.floor() as usize;
    let y0 = fy.floor() as usize;
    let x1 = (x0 + 1).min(w - 1);
    let y1 = (y0 + 1).min(h - 1);
    let tx = fx - x0 as f32;
    let ty = fy - y0 as f32;

    let get = |x: usize, y: usize, ch: usize| frame.rgb[(y * w + x) * 3 + ch] as f32;
    let mix4 = |ch: usize| -> u8 {
        let a = get(x0, y0, ch);
        let b = get(x1, y0, ch);
        let c = get(x0, y1, ch);
        let d = get(x1, y1, ch);
        let top = a + (b - a) * tx;
        let bot = c + (d - c) * tx;
        (top + (bot - top) * ty).round().clamp(0.0, 255.0) as u8
    };
    (mix4(0), mix4(1), mix4(2))
}

/// Renders an aspect-preserved Pixel-Art ('▀') or ASCII representation of a loaded image / GIF,
/// including subtle interactive desktop-click ripples!
#[allow(clippy::too_many_arguments)]
pub fn render_media(
    media: &DecodedMedia,
    cols: usize,
    rows: usize,
    t: f32,
    ascii: bool,
    bg_color: u32,
    tint_color: Option<u32>,
    click_x: f32,
    click_y: f32,
    click_pulse: f32,
    click_t: f32,
    out: &mut Vec<Cell>,
) {
    const RAMP: &[char] = &[
        ' ', '.', ':', '-', '=', '+', '*', '%', '&', 'W', 'M', '#', 'B', '8', 'S', '$',
    ];
    out.clear();
    out.reserve(cols * rows);
    let frame = media.frame_at(t);
    let iw = media.width as f32;
    let ih = media.height as f32;
    let cw = cols.max(1) as f32;
    let ch_half = (rows * 2).max(2) as f32;

    // Aspect-preserving contain rect in normalized [0..1] screen coordinates
    // (1 col ~ 1 half-block vertically because terminal cells are ~1:2 w:h).
    let screen_aspect = cw / ch_half;
    let img_aspect = (iw / ih.max(1.0)).max(0.1);
    let (draw_w, draw_h) = if img_aspect > screen_aspect {
        (1.0f32, screen_aspect / img_aspect)
    } else {
        (img_aspect / screen_aspect, 1.0f32)
    };
    let x0 = (1.0 - draw_w) * 0.5;
    let y0 = (1.0 - draw_h) * 0.5;

    let tint_rgb = tint_color.map(|c| {
        (
            ((c >> 16) & 0xff) as f32 / 255.0,
            ((c >> 8) & 0xff) as f32 / 255.0,
            (c & 0xff) as f32 / 255.0,
        )
    });
    let bg_bgr = rgb(
        ((bg_color >> 16) & 0xff) as u8,
        ((bg_color >> 8) & 0xff) as u8,
        (bg_color & 0xff) as u8,
    );

    let ripple_on = click_pulse > 0.01 && click_t < 1.25;
    let ripple_r = click_t * 0.95;

    let sample_screen = |sx: f32, sy: f32| -> u32 {
        let mut sx_s = sx;
        let mut sy_s = sy;
        let mut boost = 0.0f32;
        if ripple_on {
            let dx = (sx - (click_x * 0.5 + 0.5)) * screen_aspect;
            let dy = sy - (click_y * 0.5 + 0.5);
            let dist = dx.hypot(dy).max(0.001);
            let ring = (-((dist - ripple_r) / 0.055).powi(2)).exp() * click_pulse;
            if ring > 0.01 {
                let push = (ring * 0.018) / dist;
                sx_s -= dx * push / screen_aspect;
                sy_s -= dy * push;
                boost = ring * 0.35;
            }
        }
        let u = (sx_s - x0) / draw_w;
        let v = (sy_s - y0) / draw_h;
        if !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) {
            return bg_bgr;
        }
        let (mut r, mut g, mut b) = sample_bilinear(frame, media.width, media.height, u, v);
        if let Some(tr) = tint_rgb {
            let lum = r as f32 * 0.299 + g as f32 * 0.587 + b as f32 * 0.114;
            r = (r as f32 * 0.45 + lum * tr.0 * 0.55).round().clamp(0.0, 255.0) as u8;
            g = (g as f32 * 0.45 + lum * tr.1 * 0.55).round().clamp(0.0, 255.0) as u8;
            b = (b as f32 * 0.45 + lum * tr.2 * 0.55).round().clamp(0.0, 255.0) as u8;
        }
        if boost > 0.005 {
            r = (r as f32 + (255.0 - r as f32) * boost).round().clamp(0.0, 255.0) as u8;
            g = (g as f32 + (255.0 - g as f32) * boost).round().clamp(0.0, 255.0) as u8;
            b = (b as f32 + (255.0 - b as f32) * boost).round().clamp(0.0, 255.0) as u8;
        }
        rgb(r, g, b)
    };

    if ascii {
        let ch_rows = rows.max(1) as f32;
        for ry in 0..rows {
            let sy = (ry as f32 + 0.5) / ch_rows;
            for rx in 0..cols {
                let sx = (rx as f32 + 0.5) / cw;
                let c = sample_screen(sx, sy);
                if c == bg_bgr && ((sx - x0) / draw_w < 0.0 || (sx - x0) / draw_w > 1.0 || (sy - y0) / draw_h < 0.0 || (sy - y0) / draw_h > 1.0) {
                    out.push(Cell { ch: ' ', fg: bg_bgr, bg: bg_bgr });
                    continue;
                }
                let r = (c & 0xff) as f32 / 255.0;
                let g = ((c >> 8) & 0xff) as f32 / 255.0;
                let b = ((c >> 16) & 0xff) as f32 / 255.0;
                let lum = (r * 0.299 + g * 0.587 + b * 0.114).clamp(0.0, 1.0);
                let idx = ((lum * (RAMP.len() - 1) as f32).round() as usize).min(RAMP.len() - 1);
                let bg_dark = rgb(
                    ((r * 0.16) * 255.0) as u8,
                    ((g * 0.16) * 255.0) as u8,
                    ((b * 0.16) * 255.0) as u8,
                );
                out.push(Cell { ch: RAMP[idx], fg: c, bg: bg_dark });
            }
        }
    } else {
        for ry in 0..rows {
            let sy_top = (ry as f32 * 2.0 + 0.5) / ch_half;
            let sy_bot = (ry as f32 * 2.0 + 1.5) / ch_half;
            for rx in 0..cols {
                let sx = (rx as f32 + 0.5) / cw;
                let top = sample_screen(sx, sy_top);
                let bot = sample_screen(sx, sy_bot);
                out.push(Cell { ch: '▀', fg: top, bg: bot });
            }
        }
    }
}

/// Renders media into `buf`, marking only rows that actually changed dirty!
#[allow(clippy::too_many_arguments)]
pub fn render_to_buffer(
    media: &DecodedMedia,
    buf: &mut TerminalBuffer,
    t: f32,
    ascii: bool,
    bg_color: u32,
    tint_color: Option<u32>,
    click_x: f32,
    click_y: f32,
    click_pulse: f32,
    click_t: f32,
) {
    thread_local! {
        static SCRATCH: std::cell::RefCell<Vec<Cell>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    let cols = buf.cols;
    let rows = buf.rows;
    SCRATCH.with_borrow_mut(|next| {
        render_media(
            media,
            cols,
            rows,
            t,
            ascii,
            bg_color,
            tint_color,
            click_x,
            click_y,
            click_pulse,
            click_t,
            next,
        );
        for y in 0..rows {
            let mut dirty = false;
            for x in 0..cols {
                let c = next[y * cols + x];
                let dst = &mut buf.cells[y * cols + x];
                if *dst != c {
                    *dst = c;
                    dirty = true;
                }
            }
            if dirty {
                buf.mark_row_dirty_pub(y);
            }
        }
    });
    buf.finish_external_mutation();
}
