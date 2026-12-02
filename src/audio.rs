use std::f32::consts::TAU;
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::time::Instant;

use windows_sys::Win32::System::Com::{
    CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
};
use windows_sys::core::GUID;

const CLSID_MM_DEVICE_ENUMERATOR: GUID = GUID::from_u128(0xBCDE0395_E52F_467C_8E3D_C4579291692E);
const IID_IMM_DEVICE_ENUMERATOR: GUID = GUID::from_u128(0xA95664D2_9614_4F35_A746_DE8DB63617E6);
const IID_IAUDIO_METER_INFORMATION: GUID = GUID::from_u128(0xC02216F6_8C67_4B5B_9D00_D008E73E0064);
const IID_IAUDIO_CLIENT: GUID = GUID::from_u128(0x1CB9AD4C_DBFA_4C32_B178_C2F568A703B2);
const IID_IAUDIO_CAPTURE_CLIENT: GUID = GUID::from_u128(0xC8ADBD64_E71E_48A0_A4DE_185C395CD317);

const AUDCLNT_STREAMFLAGS_LOOPBACK: u32 = 0x0002_0000;
const AUDCLNT_BUFFERFLAGS_SILENT: u32 = 0x2;

#[repr(C, packed)]
#[derive(Copy, Clone)]
struct WaveFormatEx {
    w_format_tag: u16,
    n_channels: u16,
    n_samples_per_sec: u32,
    n_avg_bytes_per_sec: u32,
    n_block_align: u16,
    w_bits_per_sample: u16,
    cb_size: u16,
}

#[derive(Copy, Clone, Debug, Default)]
pub struct AudioBands {
    pub peak: f32,
    pub bass: f32,
    pub bass_punch: f32,
    pub mid: f32,
    pub high: f32,
}

#[derive(Copy, Clone, PartialEq, Eq)]
enum SampleKind {
    Float32,
    Pcm16,
    Pcm32,
}

type Vtbl = *const *const c_void;

unsafe fn method(obj: *mut c_void, idx: usize) -> *const c_void {
    *(*(obj as *const Vtbl)).add(idx)
}

unsafe fn release(obj: *mut c_void) {
    if !obj.is_null() {
        let f: unsafe extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(method(obj, 2));
        f(obj);
    }
}

pub struct AudioMeter {
    meter: *mut c_void,
    client: *mut c_void,
    capture: *mut c_void,
    sample_rate: f32,
    channels: usize,
    block_align: usize,
    kind: SampleKind,
    acquired: Option<Instant>,
    level: f32,
    bands: AudioBands,
    dc: f32,
    lp1: f32,
    lp2: f32,
    mid_lp: f32,
    bass_avg: f32,
    agc_peak: f32,
}

impl AudioMeter {
    pub fn new() -> Self {
        unsafe {
            CoInitializeEx(null_mut(), COINIT_APARTMENTTHREADED as u32);
        }
        Self {
            meter: null_mut(),
            client: null_mut(),
            capture: null_mut(),
            sample_rate: 48_000.0,
            channels: 2,
            block_align: 8,
            kind: SampleKind::Float32,
            acquired: None,
            level: 0.0,
            bands: AudioBands::default(),
            dc: 0.0,
            lp1: 0.0,
            lp2: 0.0,
            mid_lp: 0.0,
            bass_avg: 0.0,
            agc_peak: 0.02,
        }
    }

    unsafe fn release_audio(&mut self) {
        release(self.capture);
        self.capture = null_mut();
        if !self.client.is_null() {
            let stop: unsafe extern "system" fn(*mut c_void) -> i32 = std::mem::transmute(method(self.client, 11));
            stop(self.client);
            release(self.client);
            self.client = null_mut();
        }
        release(self.meter);
        self.meter = null_mut();
    }

    unsafe fn acquire(&mut self) {
        self.release_audio();
        self.acquired = Some(Instant::now());
        let mut enumerator: *mut c_void = null_mut();
        if CoCreateInstance(&CLSID_MM_DEVICE_ENUMERATOR, null_mut(), CLSCTX_ALL, &IID_IMM_DEVICE_ENUMERATOR, &mut enumerator) < 0 {
            return;
        }
        let mut device: *mut c_void = null_mut();
        let get_default: unsafe extern "system" fn(*mut c_void, i32, i32, *mut *mut c_void) -> i32 =
            std::mem::transmute(method(enumerator, 4));
        if get_default(enumerator, 0, 0, &mut device) >= 0 {
            let activate: unsafe extern "system" fn(*mut c_void, *const GUID, u32, *mut c_void, *mut *mut c_void) -> i32 =
                std::mem::transmute(method(device, 3));

            let mut meter: *mut c_void = null_mut();
            if activate(device, &IID_IAUDIO_METER_INFORMATION, CLSCTX_ALL, null_mut(), &mut meter) >= 0 {
                self.meter = meter;
            }

            let mut client: *mut c_void = null_mut();
            if activate(device, &IID_IAUDIO_CLIENT, CLSCTX_ALL, null_mut(), &mut client) >= 0 && !client.is_null() {
                let get_mix_fmt: unsafe extern "system" fn(*mut c_void, *mut *mut WaveFormatEx) -> i32 =
                    std::mem::transmute(method(client, 8));
                let mut fmt_ptr: *mut WaveFormatEx = null_mut();
                if get_mix_fmt(client, &mut fmt_ptr) >= 0 && !fmt_ptr.is_null() {
                    let fmt = std::ptr::read_unaligned(fmt_ptr);
                    let tag = fmt.w_format_tag;
                    let bits = fmt.w_bits_per_sample;
                    let ch = (fmt.n_channels as usize).max(1);
                    let align = (fmt.n_block_align as usize).max(ch * (bits as usize / 8).max(1));
                    let sr = (fmt.n_samples_per_sec as f32).max(8000.0);
                    let kind = if tag == 3 && bits == 32 {
                        Some(SampleKind::Float32)
                    } else if tag == 1 && bits == 16 {
                        Some(SampleKind::Pcm16)
                    } else if tag == 1 && bits == 32 {
                        Some(SampleKind::Pcm32)
                    } else if tag == 0xFFFE && fmt.cb_size >= 22 {
                        let sub_data1 = std::ptr::read_unaligned((fmt_ptr as *const u8).add(24) as *const u32);
                        match (sub_data1, bits) {
                            (3, 32) => Some(SampleKind::Float32),
                            (1, 16) => Some(SampleKind::Pcm16),
                            (1, 32) => Some(SampleKind::Pcm32),
                            _ => None,
                        }
                    } else {
                        None
                    };

                    if let Some(sample_kind) = kind {
                        let init: unsafe extern "system" fn(*mut c_void, u32, u32, i64, i64, *const c_void, *const GUID) -> i32 =
                            std::mem::transmute(method(client, 3));
                        if init(client, 0, AUDCLNT_STREAMFLAGS_LOOPBACK, 500_000, 0, fmt_ptr.cast(), null()) >= 0 {
                            let get_svc: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> i32 =
                                std::mem::transmute(method(client, 14));
                            let mut cap: *mut c_void = null_mut();
                            if get_svc(client, &IID_IAUDIO_CAPTURE_CLIENT, &mut cap) >= 0 && !cap.is_null() {
                                let start: unsafe extern "system" fn(*mut c_void) -> i32 =
                                    std::mem::transmute(method(client, 10));
                                if start(client) >= 0 {
                                    self.client = client;
                                    self.capture = cap;
                                    self.sample_rate = sr;
                                    self.channels = ch;
                                    self.block_align = align;
                                    self.kind = sample_kind;
                                    self.dc = 0.0;
                                    self.lp1 = 0.0;
                                    self.lp2 = 0.0;
                                    self.mid_lp = 0.0;
                                    client = null_mut();
                                } else {
                                    release(cap);
                                }
                            }
                        }
                    }
                    CoTaskMemFree(fmt_ptr.cast());
                }
                if !client.is_null() {
                    release(client);
                }
            }
            release(device);
        }
        release(enumerator);
    }

    pub fn poll_bands(&mut self) -> AudioBands {
        unsafe {
            if self.acquired.is_none_or(|t| t.elapsed().as_secs() >= 5) {
                self.acquire();
            }

            let mut peak = 0.0f32;
            if !self.meter.is_null() {
                let get_peak: unsafe extern "system" fn(*mut c_void, *mut f32) -> i32 =
                    std::mem::transmute(method(self.meter, 3));
                if get_peak(self.meter, &mut peak) < 0 {
                    peak = 0.0;
                }
            }
            self.level = if peak > self.level { peak } else { self.level * 0.9 + peak * 0.1 };

            let mut got_audio = false;
            if !self.capture.is_null() {
                let get_next: unsafe extern "system" fn(*mut c_void, *mut u32) -> i32 =
                    std::mem::transmute(method(self.capture, 5));
                let get_buf: unsafe extern "system" fn(*mut c_void, *mut *mut u8, *mut u32, *mut u32, *mut u64, *mut u64) -> i32 =
                    std::mem::transmute(method(self.capture, 3));
                let rel_buf: unsafe extern "system" fn(*mut c_void, u32) -> i32 =
                    std::mem::transmute(method(self.capture, 4));

                let alpha_dc = 1.0 - (-TAU * 22.0 / self.sample_rate).exp();
                let alpha_sub = 1.0 - (-TAU * 130.0 / self.sample_rate).exp();
                let alpha_mid = 1.0 - (-TAU * 480.0 / self.sample_rate).exp();

                let mut total_frames = 0usize;
                let mut sum_sub2 = 0.0f32;
                let mut sum_mid2 = 0.0f32;
                let mut sum_hi2 = 0.0f32;

                loop {
                    let mut pkt_frames = 0u32;
                    if get_next(self.capture, &mut pkt_frames) < 0 {
                        self.acquired = None;
                        break;
                    }
                    if pkt_frames == 0 {
                        break;
                    }
                    let mut data_ptr: *mut u8 = null_mut();
                    let mut num_frames = 0u32;
                    let mut flags = 0u32;
                    if get_buf(self.capture, &mut data_ptr, &mut num_frames, &mut flags, null_mut(), null_mut()) < 0 {
                        self.acquired = None;
                        break;
                    }
                    if num_frames > 0 && !data_ptr.is_null() && (flags & AUDCLNT_BUFFERFLAGS_SILENT) == 0 {
                        let ch_used = self.channels.min(2);
                        for f in 0..num_frames as usize {
                            let frame_ptr = data_ptr.add(f * self.block_align);
                            let mut mono = 0.0f32;
                            for c in 0..ch_used {
                                let s = match self.kind {
                                    SampleKind::Float32 => {
                                        std::ptr::read_unaligned((frame_ptr as *const f32).add(c))
                                    }
                                    SampleKind::Pcm16 => {
                                        std::ptr::read_unaligned((frame_ptr as *const i16).add(c)) as f32 / 32768.0
                                    }
                                    SampleKind::Pcm32 => {
                                        std::ptr::read_unaligned((frame_ptr as *const i32).add(c)) as f32 / 2_147_483_648.0
                                    }
                                };
                                mono += s;
                            }
                            mono = (mono / ch_used as f32).clamp(-1.0, 1.0);
                            self.dc += (mono - self.dc) * alpha_dc;
                            let ac = mono - self.dc;
                            self.lp1 += (ac - self.lp1) * alpha_sub;
                            self.lp2 += (self.lp1 - self.lp2) * alpha_sub;
                            self.mid_lp += (ac - self.mid_lp) * alpha_mid;

                            let sub = self.lp2;
                            let mid = self.mid_lp - sub;
                            let hi = ac - self.mid_lp;
                            sum_sub2 += sub * sub;
                            sum_mid2 += mid * mid;
                            sum_hi2 += hi * hi;
                            total_frames += 1;
                        }
                    }
                    rel_buf(self.capture, num_frames);
                }

                if total_frames > 0 {
                    got_audio = true;
                    let inv = 1.0 / total_frames as f32;
                    let rms_sub = (sum_sub2 * inv).sqrt();
                    let rms_mid = (sum_mid2 * inv).sqrt();
                    let rms_hi = (sum_hi2 * inv).sqrt();
                    let rms_total = (rms_sub * rms_sub + rms_mid * rms_mid + rms_hi * rms_hi).sqrt();

                    let (bass_now, punch_now, mid_now, hi_now) = if rms_total < 0.00025 {
                        self.agc_peak = (self.agc_peak * 0.99).max(0.005);
                        self.bass_avg *= 0.95;
                        (0.0, 0.0, 0.0, 0.0)
                    } else {
                        if rms_total > self.agc_peak {
                            self.agc_peak = self.agc_peak * 0.85 + rms_total * 0.15;
                        } else {
                            self.agc_peak = (self.agc_peak * 0.993).max(0.0045);
                        }
                        let ref_lvl = self.agc_peak.max(0.0045);
                        self.bass_avg = self.bass_avg * 0.94 + rms_sub * 0.06;
                        let transient = (rms_sub - self.bass_avg * 1.10).max(0.0);

                        let bass_n = (rms_sub / ref_lvl * 1.15).powf(0.58).clamp(0.0, 1.0);
                        let mid_n = (rms_mid / ref_lvl * 1.25).powf(0.58).clamp(0.0, 1.0);
                        let hi_n = (rms_hi / ref_lvl * 1.45).powf(0.58).clamp(0.0, 1.0);
                        let punch_n = (transient / ref_lvl * 1.7 + bass_n * 0.35).clamp(0.0, 1.0);
                        (bass_n, punch_n, mid_n, hi_n)
                    };

                    let atk_rel = |cur: f32, target: f32, atk: f32, rel: f32| {
                        let k = if target > cur { atk } else { rel };
                        cur + (target - cur) * k
                    };
                    self.bands.bass = atk_rel(self.bands.bass, bass_now, 0.48, 0.16);
                    self.bands.bass_punch = atk_rel(self.bands.bass_punch, punch_now, 0.55, 0.18);
                    self.bands.mid = atk_rel(self.bands.mid, mid_now, 0.45, 0.18);
                    self.bands.high = atk_rel(self.bands.high, hi_now, 0.45, 0.20);
                }
            }

            if !got_audio {
                if self.capture.is_null() {
                    let v = (self.level * 3.0).powf(0.58).clamp(0.0, 1.0);
                    self.bands.bass = v;
                    self.bands.bass_punch = v * 0.7;
                    self.bands.mid = v * 0.8;
                    self.bands.high = v * 0.65;
                } else {
                    self.bands.bass *= 0.88;
                    self.bands.bass_punch *= 0.82;
                    self.bands.mid *= 0.88;
                    self.bands.high *= 0.88;
                }
            }
            self.bands.peak = self.level;
            self.bands
        }
    }
}

impl Drop for AudioMeter {
    fn drop(&mut self) {
        unsafe { self.release_audio() };
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn meter_polls_without_crashing() {
        let mut m = super::AudioMeter::new();
        let b = m.poll_bands();
        eprintln!("peak={} bass={} punch={}", b.peak, b.bass, b.bass_punch);
        assert!(b.peak.is_finite() && (0.0..=1.0).contains(&b.peak));
        assert!(b.bass.is_finite() && (0.0..=1.0).contains(&b.bass));
        assert!(b.bass_punch.is_finite() && (0.0..=1.0).contains(&b.bass_punch));
    }
}
