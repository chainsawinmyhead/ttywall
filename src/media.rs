use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::{size_of, transmute, zeroed};
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::thread::JoinHandle;

use windows::core::PCWSTR;
use windows::Win32::Media::MediaFoundation::{
    IMFMediaType, IMFSample, IMFSourceReader, MFCreateAttributes, MFCreateMediaType,
    MFCreateSourceReaderFromURL, MFMediaType_Video, MFStartup, MFVideoFormat_RGB32,
    MFSTARTUP_NOSOCKET, MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE,
    MF_PD_DURATION, MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED, MF_SOURCE_READERF_ENDOFSTREAM,
    MF_SOURCE_READERF_ERROR, MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING,
    MF_SOURCE_READER_FIRST_VIDEO_STREAM, MF_SOURCE_READER_MEDIASOURCE, MF_VERSION,
};
use windows::Win32::System::Com::{
    CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
    COINIT_MULTITHREADED,
};
use windows_sys::Win32::Foundation::HMODULE;
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS,
    DeleteDC, DeleteObject, GdiFlush, GetDC, ReleaseDC, SelectObject,
};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

use crate::terminal::{Cell, TerminalBuffer, rgb};

pub fn is_image_file(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "tif" | "tiff"
    )
}

pub fn is_video_file(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "mp4" | "m4v" | "mov" | "mkv" | "webm" | "wmv" | "avi"
    )
}

pub fn is_media_file(path: &Path) -> bool {
    is_image_file(path) || is_video_file(path)
}

pub struct MediaFrame {
    pub rgb: Vec<u8>, // width * height * 3
    pub delay_ms: u32,
}

struct MediaFrames {
    frames: Vec<MediaFrame>,
    total_ms: u32,
    complete: bool,
}

pub struct DecodedMedia {
    pub width: usize,
    pub height: usize,
    state: RwLock<MediaFrames>,
    cancelled: Arc<AtomicBool>,
    worker: Mutex<Option<JoinHandle<()>>>,
}

impl DecodedMedia {
    fn from_static(width: usize, height: usize, frames: Vec<MediaFrame>, total_ms: u32) -> Self {
        Self {
            width,
            height,
            state: RwLock::new(MediaFrames {
                frames,
                total_ms,
                complete: true,
            }),
            cancelled: Arc::new(AtomicBool::new(false)),
            worker: Mutex::new(None),
        }
    }

    fn cancel_and_join(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
        if let Ok(mut w) = self.worker.lock() {
            if let Some(handle) = w.take() {
                let _ = handle.join();
            }
        }
    }
}

impl Drop for DecodedMedia {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

fn pick_frame(state: &MediaFrames, t_sec: f32) -> &MediaFrame {
    if state.frames.len() <= 1 || state.total_ms == 0 {
        return &state.frames[0];
    }
    let t_ms = (t_sec.max(0.0) * 1000.0) as u64;
    let ms = if state.complete {
        (t_ms % state.total_ms as u64) as u32
    } else {
        t_ms.min(state.total_ms.saturating_sub(1) as u64) as u32
    };
    let mut acc = 0u32;
    for f in &state.frames {
        acc = acc.saturating_add(f.delay_ms);
        if ms < acc {
            return f;
        }
    }
    &state.frames[0]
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
    load_image_stream: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> i32,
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
            load_image_stream: proc!("GdipLoadImageFromStream"),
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
    let removed = if let Ok(mut map) = cache().lock() {
        map.remove(path).flatten()
    } else {
        None
    };
    if let Some(m) = removed {
        m.cancel_and_join();
    }
}

pub fn get_or_load(path: &Path) -> Option<Arc<DecodedMedia>> {
    if let Ok(map) = cache().lock() {
        if let Some(hit) = map.get(path) {
            return hit.clone();
        }
    }
    let decoded = decode_file(path);
    let evicted: Vec<Arc<DecodedMedia>> = if let Ok(mut map) = cache().lock() {
        let mut old = Vec::new();
        if map.len() >= 4 {
            for (_, v) in map.drain() {
                if let Some(m) = v {
                    old.push(m);
                }
            }
        }
        map.insert(path.to_path_buf(), decoded.clone());
        old
    } else {
        Vec::new()
    };
    for m in evicted {
        m.cancel_and_join();
    }
    decoded
}

fn decode_file(path: &Path) -> Option<Arc<DecodedMedia>> {
    if is_video_file(path) {
        return decode_video(path);
    }
    decode_image(path).map(Arc::new)
}

fn decode_image(path: &Path) -> Option<DecodedMedia> {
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
        decode_image_handle(g, img, 768, 480)
    }
}

/// Decodes embedded static image bytes (e.g. JPEG/PNG) into RGB `[u8]` pixels via GDI+.
pub fn decode_image_from_bytes(bytes: &[u8], max_w: usize, max_h: usize) -> Option<(usize, usize, Vec<u8>)> {
    if bytes.is_empty() {
        return None;
    }
    let g = api()?;
    static SH_CREATE_MEM_STREAM: OnceLock<Option<unsafe extern "system" fn(*const u8, u32) -> *mut c_void>> =
        OnceLock::new();
    let create_stream = *SH_CREATE_MEM_STREAM.get_or_init(|| unsafe {
        let dll: Vec<u16> = "shlwapi.dll\0".encode_utf16().collect();
        let hmod: HMODULE = LoadLibraryW(dll.as_ptr());
        if hmod == 0 {
            return None;
        }
        GetProcAddress(hmod, b"SHCreateMemStream\0".as_ptr()).map(|p| transmute(p))
    });
    let create_stream = create_stream?;

    unsafe {
        let stream = create_stream(bytes.as_ptr(), bytes.len().min(u32::MAX as usize) as u32);
        if stream.is_null() {
            return None;
        }
        let mut img: *mut c_void = null_mut();
        let st = (g.load_image_stream)(stream, &mut img);
        // Release IStream (vtable slot 2 = IUnknown::Release).
        let vtbl = *(stream as *const *const usize);
        let release: unsafe extern "system" fn(*mut c_void) -> u32 = transmute(*vtbl.add(2));
        release(stream);
        if st != 0 || img.is_null() {
            return None;
        }
        let decoded = decode_image_handle(g, img, max_w, max_h)?;
        let (w, h) = (decoded.width, decoded.height);
        let mut st = decoded.state.write().ok()?;
        let frame = st.frames.first_mut()?;
        Some((w, h, std::mem::take(&mut frame.rgb)))
    }
}

unsafe fn decode_image_handle(
    g: &GdiplusApi,
    img: *mut c_void,
    max_static_w: usize,
    max_static_h: usize,
) -> Option<DecodedMedia> {
    {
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

        // Preserve original aspect ratio; static images up to max_static, animated GIFs up to 320x200.
        let (max_w, max_h) = if frame_count > 1 {
            (320.0f32, 200.0f32)
        } else {
            (max_static_w.max(1) as f32, max_static_h.max(1) as f32)
        };
        let scale = (max_w / src_w as f32).min(max_h / src_h as f32).min(1.0);
        let dst_w = ((src_w as f32 * scale).round() as usize).clamp(1, max_static_w.max(320));
        let dst_h = ((src_h as f32 * scale).round() as usize).clamp(1, max_static_h.max(200));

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
        Some(DecodedMedia::from_static(dst_w, dst_h, frames, total_ms))
    }
}

static MF_STARTED: OnceLock<bool> = OnceLock::new();

fn ensure_mf_started() -> bool {
    *MF_STARTED.get_or_init(|| unsafe { MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).is_ok() })
}

fn open_video_reader(path: &Path) -> Option<(IMFSourceReader, usize, usize, i32, u64)> {
    if !ensure_mf_started() {
        return None;
    }
    let wide: Vec<u16> = path
        .as_os_str()
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let mut attrs = None;
        MFCreateAttributes(&mut attrs, 1).ok()?;
        if let Some(ref a) = attrs {
            let _ = a.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1);
        }
        let reader = MFCreateSourceReaderFromURL(PCWSTR(wide.as_ptr()), attrs.as_ref()).ok()?;
        let out_type: IMFMediaType = MFCreateMediaType().ok()?;
        out_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).ok()?;
        out_type.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32).ok()?;
        let stream_idx = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
        reader.SetCurrentMediaType(stream_idx, None, &out_type).ok()?;

        let (src_w, src_h, stride) = query_video_format(&reader, stream_idx)?;
        let duration_ms = reader
            .GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION)
            .ok()
            .and_then(|pv| u64::try_from(&pv).ok())
            .map(|hns| hns / 10_000)
            .unwrap_or(0);
        Some((reader, src_w, src_h, stride, duration_ms))
    }
}

unsafe fn query_video_format(reader: &IMFSourceReader, stream_idx: u32) -> Option<(usize, usize, i32)> {
    let cur = reader.GetCurrentMediaType(stream_idx).ok()?;
    let packed = cur.GetUINT64(&MF_MT_FRAME_SIZE).ok()?;
    let w = (packed >> 32) as usize;
    let h = (packed & 0xffff_ffff) as usize;
    if w == 0 || h == 0 {
        return None;
    }
    let stride = cur
        .GetUINT32(&MF_MT_DEFAULT_STRIDE)
        .map(|v| v as i32)
        .unwrap_or((w * 4) as i32);
    Some((w, h, stride))
}

fn downsample_rgb32_to_rgb(
    src: &[u8],
    src_w: usize,
    src_h: usize,
    raw_stride: i32,
    dst_w: usize,
    dst_h: usize,
) -> Option<Vec<u8>> {
    if src_w == 0 || src_h == 0 || dst_w == 0 || dst_h == 0 {
        return None;
    }
    let top_down = raw_stride >= 0;
    let abs_stride = (raw_stride.unsigned_abs() as usize).max(src_w * 4);
    let needed = abs_stride * (src_h - 1) + src_w * 4;
    if src.len() < needed {
        return None;
    }

    let mut out = vec![0u8; dst_w * dst_h * 3];
    for dy in 0..dst_h {
        let sy_a = ((dy * 4 + 1) * src_h / (dst_h * 4)).min(src_h - 1);
        let sy_b = ((dy * 4 + 3) * src_h / (dst_h * 4)).min(src_h - 1);
        let row_a = if top_down { sy_a } else { src_h - 1 - sy_a } * abs_stride;
        let row_b = if top_down { sy_b } else { src_h - 1 - sy_b } * abs_stride;

        for dx in 0..dst_w {
            let sx_a = ((dx * 4 + 1) * src_w / (dst_w * 4)).min(src_w - 1) * 4;
            let sx_b = ((dx * 4 + 3) * src_w / (dst_w * 4)).min(src_w - 1) * 4;

            let p0 = row_a + sx_a;
            let p1 = row_a + sx_b;
            let p2 = row_b + sx_a;
            let p3 = row_b + sx_b;

            let b = (src[p0] as u16 + src[p1] as u16 + src[p2] as u16 + src[p3] as u16 + 2) >> 2;
            let g = (src[p0 + 1] as u16 + src[p1 + 1] as u16 + src[p2 + 1] as u16 + src[p3 + 1] as u16 + 2) >> 2;
            let r = (src[p0 + 2] as u16 + src[p1 + 2] as u16 + src[p2 + 2] as u16 + src[p3 + 2] as u16 + 2) >> 2;

            let o = (dy * dst_w + dx) * 3;
            out[o] = r as u8;
            out[o + 1] = g as u8;
            out[o + 2] = b as u8;
        }
    }
    Some(out)
}

unsafe fn sample_to_rgb(
    sample: &IMFSample,
    src_w: usize,
    src_h: usize,
    stride: i32,
    dst_w: usize,
    dst_h: usize,
) -> Option<Vec<u8>> {
    let buf = sample.ConvertToContiguousBuffer().ok()?;
    let mut ptr: *mut u8 = null_mut();
    let mut cur_len: u32 = 0;
    buf.Lock(&mut ptr, None, Some(&mut cur_len)).ok()?;
    let res = if !ptr.is_null() && cur_len > 0 {
        let slice = std::slice::from_raw_parts(ptr, cur_len as usize);
        downsample_rgb32_to_rgb(slice, src_w, src_h, stride, dst_w, dst_h)
    } else {
        None
    };
    let _ = buf.Unlock();
    res
}

fn read_first_video_sample(
    reader: &IMFSourceReader,
    src_w: &mut usize,
    src_h: &mut usize,
    stride: &mut i32,
    dst_w: usize,
    dst_h: usize,
) -> Option<(Vec<u8>, u64)> {
    let stream_idx = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
    unsafe {
        for _ in 0..24 {
            let mut flags: u32 = 0;
            let mut ts_hns: i64 = 0;
            let mut sample: Option<IMFSample> = None;
            if reader
                .ReadSample(stream_idx, 0, None, Some(&mut flags), Some(&mut ts_hns), Some(&mut sample))
                .is_err()
            {
                return None;
            }
            if (flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32) != 0 {
                if let Some((w, h, s)) = query_video_format(reader, stream_idx) {
                    *src_w = w;
                    *src_h = h;
                    *stride = s;
                }
            }
            if (flags & (MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 | MF_SOURCE_READERF_ERROR.0 as u32)) != 0 {
                return None;
            }
            if let Some(smp) = sample {
                if let Some(rgb_buf) = sample_to_rgb(&smp, *src_w, *src_h, *stride, dst_w, dst_h) {
                    return Some((rgb_buf, (ts_hns.max(0) as u64) / 10_000));
                }
            }
        }
    }
    None
}

fn decode_video(path: &Path) -> Option<Arc<DecodedMedia>> {
    unsafe {
        let com_hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let need_uninit = com_hr.is_ok();
        let opened = open_video_reader(path);
        let (reader, mut src_w, mut src_h, mut stride, duration_ms) = match opened {
            Some(v) => v,
            None => {
                if need_uninit {
                    CoUninitialize();
                }
                return None;
            }
        };

        let scale = (320.0f32 / src_w as f32).min(200.0f32 / src_h as f32).min(1.0);
        let dst_w = ((src_w as f32 * scale).round() as usize).clamp(1, 320);
        let dst_h = ((src_h as f32 * scale).round() as usize).clamp(1, 200);

        let first = read_first_video_sample(&reader, &mut src_w, &mut src_h, &mut stride, dst_w, dst_h);
        drop(reader);
        if need_uninit {
            CoUninitialize();
        }
        let (first_rgb, first_ts_ms) = first?;

        // Keep per-video RAM under ~96 MB while keeping smooth motion.
        let bytes_per_frame = (dst_w * dst_h * 3).max(1);
        let max_frames = ((96 * 1024 * 1024) / bytes_per_frame).clamp(120, 600);
        let step_ms: u64 = if duration_ms == 0 || duration_ms <= 18_000 {
            33
        } else if duration_ms <= 36_000 {
            (duration_ms / max_frames as u64).max(33)
        } else {
            50
        };

        let media = Arc::new(DecodedMedia {
            width: dst_w,
            height: dst_h,
            state: RwLock::new(MediaFrames {
                frames: vec![MediaFrame {
                    rgb: first_rgb,
                    delay_ms: step_ms as u32,
                }],
                total_ms: step_ms as u32,
                complete: false,
            }),
            cancelled: Arc::new(AtomicBool::new(false)),
            worker: Mutex::new(None),
        });

        let bg_media = Arc::clone(&media);
        let bg_path = path.to_path_buf();
        let bg_cancel = Arc::clone(&media.cancelled);
        let handle = std::thread::spawn(move || {
            decode_video_worker(
                &bg_path,
                &bg_media,
                &bg_cancel,
                dst_w,
                dst_h,
                max_frames,
                step_ms,
                first_ts_ms,
            );
        });
        if let Ok(mut w) = media.worker.lock() {
            *w = Some(handle);
        }
        Some(media)
    }
}

#[allow(clippy::too_many_arguments)]
fn decode_video_worker(
    path: &Path,
    media: &DecodedMedia,
    cancelled: &AtomicBool,
    dst_w: usize,
    dst_h: usize,
    max_frames: usize,
    step_ms: u64,
    first_ts_ms: u64,
) {
    unsafe {
        let com_hr = CoInitializeEx(None, COINIT_MULTITHREADED);
        let need_uninit = com_hr.is_ok();
        let stream_idx = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

        if let Some((reader, mut src_w, mut src_h, mut stride, _)) = open_video_reader(path) {
            let mut next_target_ms = first_ts_ms.saturating_add(step_ms);
            let mut prev_ts_ms = first_ts_ms;
            let mut count = 1usize;
            let mut batch: Vec<MediaFrame> = Vec::with_capacity(8);

            while count + batch.len() < max_frames && !cancelled.load(Ordering::Relaxed) {
                let mut flags: u32 = 0;
                let mut ts_hns: i64 = 0;
                let mut sample: Option<IMFSample> = None;
                if reader
                    .ReadSample(stream_idx, 0, None, Some(&mut flags), Some(&mut ts_hns), Some(&mut sample))
                    .is_err()
                {
                    break;
                }
                if (flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32) != 0 {
                    if let Some((w, h, s)) = query_video_format(&reader, stream_idx) {
                        src_w = w;
                        src_h = h;
                        stride = s;
                    }
                }
                if (flags & (MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 | MF_SOURCE_READERF_ERROR.0 as u32)) != 0 {
                    break;
                }
                let Some(smp) = sample else {
                    continue;
                };
                let ts_ms = (ts_hns.max(0) as u64) / 10_000;
                if ts_ms < next_target_ms {
                    continue;
                }
                if let Some(rgb_buf) = sample_to_rgb(&smp, src_w, src_h, stride, dst_w, dst_h) {
                    let delay = ts_ms.saturating_sub(prev_ts_ms).clamp(20, 500) as u32;
                    prev_ts_ms = ts_ms;
                    next_target_ms = ts_ms.saturating_add(step_ms);
                    batch.push(MediaFrame {
                        rgb: rgb_buf,
                        delay_ms: delay,
                    });
                    if batch.len() >= 8 {
                        if let Ok(mut st) = media.state.write() {
                            for f in batch.drain(..) {
                                st.total_ms = st.total_ms.saturating_add(f.delay_ms);
                                st.frames.push(f);
                                count += 1;
                            }
                        }
                    }
                }
            }

            if let Ok(mut st) = media.state.write() {
                for f in batch.drain(..) {
                    st.total_ms = st.total_ms.saturating_add(f.delay_ms);
                    st.frames.push(f);
                }
                st.complete = true;
            }
            drop(reader);
        } else if let Ok(mut st) = media.state.write() {
            st.complete = true;
        }

        if need_uninit {
            CoUninitialize();
        }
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

/// Renders an edge-to-edge cover-filled Pixel-Art ('▀') or ASCII representation of a loaded image / GIF / video.
#[allow(clippy::too_many_arguments)]
pub fn render_media(
    media: &DecodedMedia,
    cols: usize,
    rows: usize,
    t: f32,
    ascii: bool,
    screen_aspect: Option<f32>,
    _bg_color: u32,
    tint_color: Option<u32>,
    out: &mut Vec<Cell>,
) {
    const RAMP: &[char] = &[
        ' ', '.', ':', '-', '=', '+', '*', '%', '&', 'W', 'M', '#', 'B', '8', 'S', '$',
    ];
    out.clear();
    out.reserve(cols * rows);
    let Ok(guard) = media.state.read() else {
        return;
    };
    if guard.frames.is_empty() {
        return;
    }
    let frame = pick_frame(&guard, t);
    let iw = media.width as f32;
    let ih = media.height as f32;
    let cw = cols.max(1) as f32;
    let ch_half = (rows * 2).max(2) as f32;

    // Aspect-preserving cover rect in normalized [0..1] screen coordinates
    // so media fills every monitor edge-to-edge with no black bars.
    let screen_aspect = screen_aspect.unwrap_or_else(|| (cw / ch_half).max(0.1));
    let img_aspect = (iw / ih.max(1.0)).max(0.1);
    let (draw_w, draw_h) = if img_aspect > screen_aspect {
        (img_aspect / screen_aspect, 1.0f32)
    } else {
        (1.0f32, screen_aspect / img_aspect)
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

    let sample_screen = |sx: f32, sy: f32| -> u32 {
        let u = ((sx - x0) / draw_w).clamp(0.0, 1.0);
        let v = ((sy - y0) / draw_h).clamp(0.0, 1.0);
        let (mut r, mut g, mut b) = sample_bilinear(frame, media.width, media.height, u, v);
        if let Some(tr) = tint_rgb {
            let lum = r as f32 * 0.299 + g as f32 * 0.587 + b as f32 * 0.114;
            r = (r as f32 * 0.45 + lum * tr.0 * 0.55).round().clamp(0.0, 255.0) as u8;
            g = (g as f32 * 0.45 + lum * tr.1 * 0.55).round().clamp(0.0, 255.0) as u8;
            b = (b as f32 * 0.45 + lum * tr.2 * 0.55).round().clamp(0.0, 255.0) as u8;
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
    screen_aspect: Option<f32>,
    bg_color: u32,
    tint_color: Option<u32>,
) {
    thread_local! {
        static SCRATCH: std::cell::RefCell<Vec<Cell>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    let cols = buf.cols;
    let rows = buf.rows;
    SCRATCH.with_borrow_mut(|next| {
        render_media(media, cols, rows, t, ascii, screen_aspect, bg_color, tint_color, next);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_video_and_image_extensions() {
        assert!(is_video_file(Path::new("clip.mp4")));
        assert!(is_video_file(Path::new("MOVIE.MOV")));
        assert!(is_media_file(Path::new("loop.MP4")));
        assert!(is_media_file(Path::new("art.png")));
        assert!(is_media_file(Path::new("anim.gif")));
        assert!(!is_video_file(Path::new("anim.gif")));
        assert!(!is_media_file(Path::new("matrix.bat")));
    }

    #[test]
    fn downsample_converts_bgra_top_down_and_bottom_up() {
        // 2x2 BGRA pixels: top-left red (B=10,G=20,R=200), bottom-left blue (B=210,G=30,R=40)
        let src = vec![
            10, 20, 200, 255, 10, 20, 200, 255, // row 0
            210, 30, 40, 255, 210, 30, 40, 255, // row 1
        ];
        let top = downsample_rgb32_to_rgb(&src, 2, 2, 8, 1, 2).expect("top-down");
        assert_eq!(top, vec![200, 20, 10, 40, 30, 210]);

        let bot = downsample_rgb32_to_rgb(&src, 2, 2, -8, 1, 2).expect("bottom-up");
        assert_eq!(bot, vec![40, 30, 210, 200, 20, 10]);
    }

    #[test]
    fn decodes_real_mp4_when_env_provided() {
        let Some(p) = std::env::var_os("TTYWALL_TEST_MP4") else {
            return;
        };
        let path = PathBuf::from(p);
        let media = get_or_load(&path).expect("failed to open MP4 via Media Foundation");
        assert!(media.width > 0 && media.height > 0);
        let mut completed = false;
        for _ in 0..100 {
            if let Ok(st) = media.state.read() {
                if st.complete {
                    assert!(st.frames.len() > 1, "expected multiple MP4 frames, got {}", st.frames.len());
                    assert!(st.total_ms > 0);
                    let non_black = st.frames[0].rgb.iter().any(|&v| v > 0);
                    assert!(non_black, "first frame is all black");
                    completed = true;
                    break;
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert!(completed, "MP4 background worker did not complete in time");
        let mut buf = TerminalBuffer::new(80, 25);
        render_to_buffer(&media, &mut buf, 0.25, false, Some(16.0 / 9.0), 0x050506, None);
        assert!(buf.cells.iter().any(|c| c.ch == '▀'));
        invalidate(&path);
    }

    #[test]
    fn cover_fill_leaves_no_black_bars_across_aspects() {
        let media = DecodedMedia::from_static(
            4,
            4,
            vec![MediaFrame {
                rgb: vec![220u8; 4 * 4 * 3],
                delay_ms: 100,
            }],
            100,
        );
        let mut buf = TerminalBuffer::new(40, 12);
        render_to_buffer(&media, &mut buf, 0.0, false, Some(21.0 / 9.0), 0x000000, None);
        assert!(buf.cells.iter().all(|c| c.fg != 0 && c.bg != 0));
    }
}
