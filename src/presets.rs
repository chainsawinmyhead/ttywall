use std::f32::consts::{PI, TAU};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering};

use crate::config::Lang;
use crate::terminal::{Cell, TerminalBuffer, rgb};

pub const PRESETS: &[(&str, &str, &str, (u8, u8, u8))] = &[
    ("donut", "Пончик", "пончика", (232, 232, 236)),
    ("skull", "Череп", "черепа", (232, 226, 214)),
    ("globe", "Глобус", "глобуса", (150, 205, 255)),
    ("cube", "Куб", "куба", (232, 232, 236)),
    ("pipes", "Трубы", "труб", (210, 214, 222)),
    ("matrix", "Матрица", "матрицы", (40, 240, 90)),
    ("bars", "Эквалайзер", "эквалайзера", (232, 232, 236)),
    ("aurora", "Северное сияние", "сияния", (40, 240, 140)),
    ("snow", "Снегопад", "снега", (235, 240, 255)),
    ("stars", "Звёзды", "звёзд", (230, 235, 255)),
    ("galaxy", "Галактика", "галактики", (110, 80, 230)),
    ("radar", "Радар", "радара", (100, 255, 150)),
    ("clock", "Часы", "часов", (150, 190, 255)),
    ("fire", "Огонь", "огня", (255, 115, 45)),
    ("lava", "Лава-лампа", "лавы", (255, 85, 155)),
    ("aquarium", "Аквариум", "воды", (85, 225, 255)),
    ("blackhole", "Чёрная дыра", "диска", (255, 165, 85)),
    ("wave", "Осциллограф", "волны", (95, 235, 195)),
    ("sysmon", "Системный монитор", "монитора", (120, 210, 255)),
];

const PRESETS_EN: &[(&str, &str)] = &[
    ("Donut", "donut"),
    ("Skull", "skull"),
    ("Globe", "globe"),
    ("Cube", "cube"),
    ("Pipes", "pipes"),
    ("Matrix", "matrix"),
    ("Equalizer", "equalizer"),
    ("Aurora", "aurora"),
    ("Snowfall", "snow"),
    ("Stars", "stars"),
    ("Galaxy", "galaxy"),
    ("Radar", "radar"),
    ("Clock", "clock"),
    ("Campfire", "fire"),
    ("Lava Lamp", "lava"),
    ("Aquarium", "water"),
    ("Black Hole", "disk"),
    ("Audio Wave", "wave"),
    ("System Monitor", "hud"),
];

pub const GLOBE_CITIES: &[(&str, &str, f32, f32)] = &[
    ("авто ( пояс )", "auto (tz)", 48.0, 0.0),
    ("Киев", "Kyiv", 50.45, 30.52),
    ("Лондон", "London", 51.51, -0.13),
    ("Нью-Йорк", "New York", 40.71, -74.01),
    ("Токио", "Tokyo", 35.68, 139.69),
    ("Берлин", "Berlin", 52.52, 13.40),
    ("Сидней", "Sydney", -33.87, 151.21),
];

pub fn globe_city_name(idx: u8, lang: Lang) -> &'static str {
    let e = &GLOBE_CITIES[(idx as usize).min(GLOBE_CITIES.len() - 1)];
    match lang {
        Lang::Ru => e.0,
        Lang::En => e.1,
    }
}

pub fn is_audio_reactive_preset(id: &str) -> bool {
    matches!(id, "bars" | "wave" | "fire" | "lava" | "blackhole" | "galaxy" | "aurora" | "stars")
}

const N: usize = PRESETS.len();
const NONE: u32 = u32::MAX;
const PREFIX: &str = "preset:";

#[allow(clippy::declare_interior_mutable_const)]
const UNSET: AtomicU32 = AtomicU32::new(NONE);
static INKS: [AtomicU32; N] = [UNSET; N];
static BG: AtomicU32 = AtomicU32::new(NONE);
static AUDIO_LEVEL: AtomicU32 = AtomicU32::new(0);
static AUDIO_BASS: AtomicU32 = AtomicU32::new(0);
static AUDIO_REACT: AtomicBool = AtomicBool::new(true);
static CLOCK_SECONDS: AtomicBool = AtomicBool::new(false);
static CLOCK_12H: AtomicBool = AtomicBool::new(false);
static GLOBE_CITY: AtomicU8 = AtomicU8::new(0);

pub const DEFAULT_BG: u32 = 0x0C0C0E;

pub fn path_for(i: usize) -> PathBuf {
    PathBuf::from(format!("{}{}", PREFIX, PRESETS[i].0))
}

pub fn index_of(p: &Path) -> Option<usize> {
    let id = p.to_str()?.strip_prefix(PREFIX)?;
    index_of_id(id)
}

pub fn index_of_id(id: &str) -> Option<usize> {
    PRESETS.iter().position(|p| p.0 == id)
}

pub fn name(i: usize, lang: Lang) -> &'static str {
    match lang {
        Lang::Ru => PRESETS[i].1,
        Lang::En => PRESETS_EN[i].0,
    }
}

pub fn color_label(i: usize, lang: Lang) -> String {
    match lang {
        Lang::Ru => format!("цвет {}", PRESETS[i].2),
        Lang::En => format!("{} color", PRESETS_EN[i].1),
    }
}

pub fn label(p: &Path, lang: Lang) -> String {
    if let Some(i) = index_of(p) {
        return name(i, lang).to_string();
    }
    let fname = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    crate::tray::friendly_script_label(&fname, lang)
}

pub fn pack(c: (u8, u8, u8)) -> u32 {
    ((c.0 as u32) << 16) | ((c.1 as u32) << 8) | c.2 as u32
}

pub fn unpack(c: u32) -> (u8, u8, u8) {
    ((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

pub fn set_ink(i: usize, c: Option<u32>) {
    INKS[i].store(c.unwrap_or(NONE), Ordering::Relaxed);
}

pub fn ink_of(i: usize) -> u32 {
    match INKS[i].load(Ordering::Relaxed) {
        NONE => pack(PRESETS[i].3),
        c => c,
    }
}

pub fn set_bg(c: Option<u32>) {
    BG.store(c.unwrap_or(NONE), Ordering::Relaxed);
}

pub fn set_audio_level(v: f32) {
    AUDIO_LEVEL.store(v.to_bits(), Ordering::Relaxed);
}

fn audio_level() -> f32 {
    f32::from_bits(AUDIO_LEVEL.load(Ordering::Relaxed))
}

pub fn set_audio_react(on: bool, bass: f32) {
    AUDIO_REACT.store(on, Ordering::Relaxed);
    AUDIO_BASS.store(if on { bass } else { 0.0f32 }.to_bits(), Ordering::Relaxed);
}

pub fn set_clock_opts(seconds: bool, h12: bool) {
    CLOCK_SECONDS.store(seconds, Ordering::Relaxed);
    CLOCK_12H.store(h12, Ordering::Relaxed);
}

pub fn set_globe_city(city: u8) {
    GLOBE_CITY.store(city.min((GLOBE_CITIES.len() - 1) as u8), Ordering::Relaxed);
}

pub struct Ctx {
    pub t: f32,
    pub cols: f32,
    pub rows: f32,
    pub hm: (u32, u32),
    pub sec: f32,
    pub utc_h: f32,
    pub tz_lon: f32,
    pub bass: f32,
    pub clock_sec: bool,
    pub clock_12h: bool,
    pub globe_city: u8,
    pub ink: Rgb,
    pub custom: bool,
}

pub fn local_hm_sec() -> ((u32, u32), f32) {
    let mut st = unsafe { std::mem::zeroed() };
    unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut st) };
    (
        (st.wHour as u32, st.wMinute as u32),
        st.wSecond as f32 + st.wMilliseconds as f32 / 1000.0,
    )
}

fn utc_hours_and_tz_lon() -> (f32, f32) {
    let mut loc = unsafe { std::mem::zeroed() };
    let mut utc = unsafe { std::mem::zeroed() };
    unsafe {
        windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut loc);
        windows_sys::Win32::System::SystemInformation::GetSystemTime(&mut utc);
    }
    let uh = utc.wHour as f32 + utc.wMinute as f32 / 60.0;
    let lh = loc.wHour as f32 + loc.wMinute as f32 / 60.0;
    let mut diff = lh - uh;
    if diff > 12.0 {
        diff -= 24.0;
    } else if diff < -12.0 {
        diff += 24.0;
    }
    (uh, diff * 15.0)
}

pub fn fill(i: usize, cols: usize, rows: usize, t: f32, out: &mut Vec<Cell>) {
    out.clear();
    let (hm, sec) = local_hm_sec();
    let (utc_h, tz_lon) = utc_hours_and_tz_lon();
    let bass = if AUDIO_REACT.load(Ordering::Relaxed) {
        f32::from_bits(AUDIO_BASS.load(Ordering::Relaxed)).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let ctx = Ctx {
        t,
        cols: cols as f32,
        rows: rows as f32,
        hm,
        sec,
        utc_h,
        tz_lon,
        bass,
        clock_sec: CLOCK_SECONDS.load(Ordering::Relaxed),
        clock_12h: CLOCK_12H.load(Ordering::Relaxed),
        globe_city: GLOBE_CITY.load(Ordering::Relaxed),
        ink: to_rgbf(unpack(ink_of(i))),
        custom: INKS[i].load(Ordering::Relaxed) != NONE,
    };
    if PRESETS[i].0 == "pipes" {
        pipes(cols, rows, &ctx, out);
        return;
    }
    if PRESETS[i].0 == "sysmon" {
        sysmon(cols, rows, &ctx, out);
        return;
    }
    for y in 0..rows {
        for x in 0..cols {
            out.push(sample(i, x as f32, y as f32, &ctx));
        }
    }
}

thread_local! {
    static SCRATCH: std::cell::RefCell<Vec<Cell>> = const { std::cell::RefCell::new(Vec::new()) };
}

pub fn render(i: usize, buf: &mut TerminalBuffer, t: f32) {
    let cols = buf.cols;
    SCRATCH.with_borrow_mut(|next| {
        fill(i, cols, buf.rows, t, next);
        for y in 0..buf.rows {
            let mut row_dirty = false;
            for x in 0..cols {
                let c = next[y * cols + x];
                let dst = &mut buf.cells[y * cols + x];
                if *dst != c {
                    *dst = c;
                    row_dirty = true;
                }
            }
            if row_dirty {
                buf.mark_row_dirty_pub(y);
            }
        }
    });
    buf.finish_external_mutation();
}

pub type Rgb = (f32, f32, f32);

fn to_rgbf(c: (u8, u8, u8)) -> Rgb {
    (c.0 as f32 / 255.0, c.1 as f32 / 255.0, c.2 as f32 / 255.0)
}

fn bg_override() -> Option<Rgb> {
    match BG.load(Ordering::Relaxed) {
        NONE => None,
        c => Some(to_rgbf(unpack(c))),
    }
}

fn bgo(default: Rgb) -> Rgb {
    bg_override().unwrap_or(default)
}

fn col(c: Rgb) -> u32 {
    let f = |v: f32| (v.clamp(0.0, 1.0) * 255.0) as u8;
    rgb(f(c.0), f(c.1), f(c.2))
}

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let t = t.clamp(0.0, 1.0);
    (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t, a.2 + (b.2 - a.2) * t)
}

fn scale(a: Rgb, k: f32) -> Rgb {
    (a.0 * k, a.1 * k, a.2 * k)
}

const WHITE: Rgb = (1.0, 1.0, 1.0);

fn cell(ch: char, fg: Rgb, bg: Rgb) -> Cell {
    Cell { ch, fg: col(fg), bg: col(bg) }
}

fn hash(x: i32, y: i32, s: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x8da6_b343) ^ (y as u32).wrapping_mul(0xd816_3841) ^ s.wrapping_mul(0xcb1a_b31f);
    h ^= h >> 13;
    h = h.wrapping_mul(0x5bd1_e995);
    h ^= h >> 15;
    (h & 0xffff) as f32 / 65536.0
}

fn noise(x: f32, y: f32, s: u32) -> f32 {
    let (xi, yi) = (x.floor() as i32, y.floor() as i32);
    let (fx, fy) = (x - x.floor(), y - y.floor());
    let (ux, uy) = (fx * fx * (3.0 - 2.0 * fx), fy * fy * (3.0 - 2.0 * fy));
    let a = hash(xi, yi, s);
    let b = hash(xi + 1, yi, s);
    let c = hash(xi, yi + 1, s);
    let d = hash(xi + 1, yi + 1, s);
    a + (b - a) * ux + (c - a) * uy + (a - b - c + d) * ux * uy
}

fn fbm(x: f32, y: f32, s: u32) -> f32 {
    noise(x, y, s) * 0.5 + noise(x * 2.0, y * 2.0, s + 1) * 0.3 + noise(x * 4.0, y * 4.0, s + 2) * 0.2
}

fn shade(v: f32) -> char {
    match (v.clamp(0.0, 1.0) * 4.0) as u32 {
        0 => ' ',
        1 => '░',
        2 => '▒',
        3 => '▓',
        _ => '█',
    }
}

fn night_sky(y: f32, rows: f32) -> Rgb {
    bgo(mix((0.02, 0.03, 0.08), (0.08, 0.06, 0.16), y / rows))
}

fn paper() -> Rgb {
    bgo((0.045, 0.045, 0.055))
}

fn plain() -> Cell {
    let p = paper();
    cell(' ', p, p)
}

fn inked(ch: char, k: f32, c: &Ctx) -> Cell {
    let p = paper();
    cell(ch, mix(p, c.ink, 0.22 + 0.78 * k), p)
}

pub fn sample(i: usize, x: f32, y: f32, c: &Ctx) -> Cell {
    let t = c.t;
    let (w, h) = (c.cols, c.rows);
    let (cx, cy) = (w * 0.5, h * 0.5);
    match PRESETS[i].0 {
        "matrix" => {
            let xi = x as i32;
            let bg = bgo((0.0, 0.02, 0.01));
            if hash(xi, 0, 5) < 0.25 {
                return cell(' ', bg, bg);
            }
            let speed = 7.0 + hash(xi, 0, 1) * 16.0;
            let len = 6.0 + hash(xi, 0, 2) * 22.0;
            let period = h + len + hash(xi, 0, 3) * h;
            let head = (t * speed + hash(xi, 0, 4) * period) % period;
            let d = head - y;
            if !(0.0..len).contains(&d) {
                return cell(' ', bg, bg);
            }
            const GLYPHS: &[char] = &[
                '0', '1', '2', '5', '7', 'Z', 'X', 'K', '#', '$', '%', '&', '*', '+', '=', '<', '>', ':', '|', '¦',
                'Ξ', 'ψ', 'λ', 'Ж', 'Ф', 'Я',
            ];
            let gi = (hash(xi, y as i32, (t * 6.0 + hash(xi, 9, 9) * 7.0) as u32) * GLYPHS.len() as f32) as usize;
            let k = 1.0 - d / len;
            let fg = if d < 1.0 { mix(c.ink, WHITE, 0.75) } else { scale(c.ink, 0.25 + 0.75 * k) };
            cell(GLYPHS[gi % GLYPHS.len()], fg, bg)
        }
        "stars" => {
            let mut bg = night_sky(y, h);
            let neb = fbm(x * 0.03 + t * 0.02, y * 0.07, 40);
            let neb_boost = 0.8 + 0.55 * c.bass;
            bg = mix(bg, (0.2, 0.08, 0.3), (neb - 0.45).max(0.0) * neb_boost);
            for (l, (v, p, ch)) in [(4.0, 0.006, '✦'), (1.6, 0.01, '*'), (0.5, 0.02, '·')].into_iter().enumerate() {
                let sx = (x + t * v).floor() as i32;
                let r = hash(sx, y as i32, l as u32 + 10);
                if r < p {
                    let tw = (0.55 + 0.45 * (t * 3.0 + r * 900.0).sin() + 0.25 * c.bass).min(1.0);
                    return cell(ch, scale(c.ink, tw), bg);
                }
            }
            cell(' ', bg, bg)
        }
        "snow" => {
            let ground = h - 2.0 - noise(x * 0.08, 0.0, 21) * 3.0;
            let bg = bgo(mix((0.03, 0.05, 0.12), (0.15, 0.18, 0.28), y / h));
            if y > ground {
                return cell(' ', bg, scale(c.ink, 0.92));
            }
            for (l, (v, p, ch)) in [(7.0, 0.007, '❄'), (4.0, 0.012, '*'), (2.2, 0.02, '·')].into_iter().enumerate() {
                let sx = (x + (t * 0.7 + y * 0.15 + l as f32).sin() * 1.5).floor() as i32;
                let sy = (y - t * v).floor() as i32;
                if hash(sx, sy, l as u32 + 20) < p {
                    return cell(ch, scale(c.ink, 1.0 - l as f32 * 0.2), bg);
                }
            }
            cell(' ', bg, bg)
        }
        "aurora" => {
            let ridge = h * 0.78 - noise(x * 0.04, 0.0, 50) * h * 0.2;
            if y > ridge {
                return cell(' ', (0.0, 0.0, 0.0), scale(night_sky(h, h), 0.3));
            }
            let mut bg = night_sky(y, h);
            let yc = h * 0.3 + (x * 0.035 + t * 0.25).sin() * h * 0.09 + noise(x * 0.04, t * 0.15, 51) * h * 0.14;
            let band = (-((y - yc) / (h * 0.13)).powi(2)).exp();
            let streak = 0.5 + 0.5 * noise(x * 0.35, t * 0.6, 52);
            let k = (band * streak * (1.0 + 0.45 * c.bass)).min(1.0);
            let top = if c.custom { mix(c.ink, WHITE, 0.3) } else { (0.55, 0.3, 0.9) };
            let tint = mix(c.ink, top, ((yc - y) / (h * 0.2)).clamp(0.0, 1.0));
            bg = mix(bg, tint, k * 0.75);
            if k < 0.1 && hash(x as i32, y as i32, 53) < 0.01 {
                return cell('·', (0.8, 0.85, 1.0), bg);
            }
            cell(shade(k * 1.1), mix(tint, WHITE, 0.2), bg)
        }
        "skull" => skull(x, y, c),
        "globe" => globe(x, y, c),
        "donut" => donut(x, y, c),
        "cube" => cube(x, y, c),
        "bars" => bars(x, y, c),
        "radar" => {
            let dx = (x - cx) * 0.5;
            let dy = y - cy;
            let r = dx.hypot(dy);
            let rmax = h * 0.46;
            let bg = bgo((0.0, 0.03, 0.02));
            if r > rmax {
                return cell(' ', bg, bg);
            }
            let a = dy.atan2(dx);
            let sweep = (t * 1.2) % TAU - PI;
            let lag = (sweep - a).rem_euclid(TAU);
            let trail = (1.0 - lag / 1.6).max(0.0);
            let ring = ((r / rmax * 4.0).fract() < 0.06) || dx.abs() < 0.3 || dy.abs() < 0.5;
            let base = mix(bg, scale(c.ink, 0.35), trail * 0.6);
            let blip = hash((x / 3.0) as i32, (y / 2.0) as i32, 70) < 0.012;
            if blip && trail > 0.05 {
                return cell('●', scale(c.ink, 0.4 + trail), base);
            }
            if ring {
                return cell('·', scale(c.ink, 0.6), base);
            }
            cell(' ', base, base)
        }
        "galaxy" => {
            let dx = (x - cx) / w * 2.0;
            let dy = (y - cy) / h * 2.0 * 0.7;
            let r = dx.hypot(dy).max(0.001);
            let a = dy.atan2(dx);
            let arm = (2.0 * a - r.ln() * 4.0 + t * 0.25).sin() * 0.5 + 0.5;
            let core = (-r * (4.0 - 1.2 * c.bass)).exp();
            let dust = fbm(x * 0.06, y * 0.12, 80);
            let k = (arm.powf(3.0) * (-r * 1.6).exp() * (0.6 + dust * 0.6 + 0.35 * c.bass) + core).min(1.0);
            let cc = mix(bgo((0.03, 0.02, 0.08)), mix(c.ink, (1.0, 0.85, 0.7), core * 1.5), k);
            if hash(x as i32, y as i32, 81) < 0.01 {
                let tw = 0.6 + 0.4 * (t * 2.0 + x).sin();
                return cell('·', scale(WHITE, tw), cc);
            }
            cell(shade(k * 0.8), mix(cc, WHITE, 0.25), cc)
        }
        "fire" => fire(x, y, c),
        "lava" => lava(x, y, c),
        "aquarium" => aquarium(x, y, c),
        "blackhole" => blackhole(x, y, c),
        "wave" => wave_scope(x, y, c),
        _ => clock(x, y, c),
    }
}

fn pipes(cols: usize, rows: usize, c: &Ctx, out: &mut Vec<Cell>) {
    let bg = paper();
    out.resize(cols * rows, cell(' ', bg, bg));
    let period = 45.0;
    let generation = (c.t / period) as u32;
    let steps = ((c.t % period) * 30.0) as usize;
    for k in 0..5u32 {
        let color = mix(bg, c.ink, 1.0 - k as f32 * 0.12);
        let mut s = generation.wrapping_mul(7919) ^ (k + 1).wrapping_mul(104_729) | 1;
        let mut rnd = || {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            s
        };
        let (mut x, mut y, mut d) = (rnd() as usize % cols, rnd() as usize % rows, rnd() % 4);
        for _ in 0..steps {
            let r = rnd() % 100;
            let nd = if r < 9 { (d + 1) % 4 } else if r < 18 { (d + 3) % 4 } else { d };
            let ch = match (d, nd) {
                (0, 0) | (2, 2) => '│',
                (1, 1) | (3, 3) => '─',
                (0, 1) | (3, 2) => '┌',
                (0, 3) | (1, 2) => '┐',
                (2, 1) | (3, 0) => '└',
                _ => '┘',
            };
            out[y * cols + x] = cell(ch, color, bg);
            d = nd;
            match d {
                0 => y = (y + rows - 1) % rows,
                1 => x = (x + 1) % cols,
                2 => y = (y + 1) % rows,
                _ => x = (x + cols - 1) % cols,
            }
        }
    }
}

fn ramp(l: f32) -> char {
    const R: &[char] = &['.', ':', '-', '=', '+', '*', '#', '%', '@'];
    R[((l.clamp(0.0, 0.999)) * R.len() as f32) as usize]
}

fn dot(a: Rgb, b: Rgb) -> f32 {
    a.0 * b.0 + a.1 * b.1 + a.2 * b.2
}

fn norm(a: Rgb) -> Rgb {
    scale(a, 1.0 / dot(a, a).sqrt().max(1e-6))
}

fn sd_box(p: Rgb, b: Rgb, r: f32) -> f32 {
    let q = (p.0.abs() - b.0, p.1.abs() - b.1, p.2.abs() - b.2);
    let o = (q.0.max(0.0), q.1.max(0.0), q.2.max(0.0));
    dot(o, o).sqrt() + q.0.max(q.1.max(q.2)).min(0.0) - r
}

fn ellipsoid(p: Rgb, r: Rgb) -> f32 {
    let k = (p.0 / r.0, p.1 / r.1, p.2 / r.2);
    (dot(k, k).sqrt() - 1.0) * r.0.min(r.1).min(r.2)
}

fn smin(a: f32, b: f32, k: f32) -> f32 {
    let h = (0.5 + 0.5 * (b - a) / k).clamp(0.0, 1.0);
    b + (a - b) * h - k * h * (1.0 - h)
}

fn smax(a: f32, b: f32, k: f32) -> f32 {
    -smin(-a, -b, k)
}

fn eye_socket(p: Rgb) -> f32 {
    ellipsoid((p.0.abs() - 0.27, p.1 + 0.02, p.2 - 0.6), (0.2, 0.17, 0.28))
}

fn nose_hole(p: Rgb) -> f32 {
    let widen = 1.0 + (-(p.1 + 0.22)).max(0.0) * 3.0;
    ellipsoid((p.0 / widen, p.1 + 0.28, p.2 - 0.62), (0.06, 0.12, 0.3))
}

fn skull_sdf(p: Rgb) -> f32 {
    let (x, y, z) = p;
    let cranium = ellipsoid((x, y - 0.24, z + 0.08), (0.8, 0.74, 0.92));
    let face = ellipsoid((x, y + 0.04, z - 0.26), (0.62, 0.52, 0.52));
    let cheeks = ellipsoid((x.abs() - 0.42, y + 0.2, z - 0.36), (0.2, 0.15, 0.2));
    let maxilla = sd_box((x, y + 0.44, z - 0.38), (0.27, 0.09, 0.2), 0.08);
    let jaw = sd_box((x, y + 0.7, z - 0.28), (0.3, 0.07, 0.26), 0.09);
    let chin = ellipsoid((x, y + 0.75, z - 0.5), (0.16, 0.1, 0.1));
    let mut d = smin(cranium, face, 0.22);
    d = smin(d, cheeks, 0.12);
    d = smin(d, maxilla, 0.12);
    d = smin(d, smin(jaw, chin, 0.08), 0.06);
    let temple = ellipsoid((x.abs() - 0.84, y - 0.02, z - 0.1), (0.2, 0.24, 0.3));
    d = smax(d, -temple, 0.12);
    d = smax(d, -eye_socket(p), 0.05);
    d = smax(d, -nose_hole(p), 0.02);
    d
}

fn march(u: f32, v: f32, bound: f32, f: &impl Fn(Rgb) -> f32) -> Option<(Rgb, Rgb)> {
    let r2 = u * u + v * v;
    if r2 > bound * bound {
        return None;
    }
    let mut z = (bound * bound - r2).sqrt();
    for _ in 0..56 {
        let p = (u, v, z);
        let d = f(p);
        if d < 0.003 {
            let e = 0.003;
            let mut n = (0.0, 0.0, 0.0);
            for k in [(1.0, -1.0, -1.0), (-1.0, -1.0, 1.0), (-1.0, 1.0, -1.0), (1.0, 1.0, 1.0)] {
                let d = f((p.0 + k.0 * e, p.1 + k.1 * e, p.2 + k.2 * e));
                n = (n.0 + k.0 * d, n.1 + k.1 * d, n.2 + k.2 * d);
            }
            return Some((p, norm(n)));
        }
        z -= d * 0.9;
        if z < -bound {
            break;
        }
    }
    None
}

fn view_uv(x: f32, y: f32, c: &Ctx, size: f32) -> (f32, f32) {
    let s = c.rows * size;
    ((x - c.cols * 0.5) * 0.5 / s, -(y - c.rows * 0.5) / s)
}

fn rot_y(p: Rgb, a: f32) -> Rgb {
    let (s, co) = a.sin_cos();
    (p.0 * co - p.2 * s, p.1, p.0 * s + p.2 * co)
}

fn rot_x(p: Rgb, a: f32) -> Rgb {
    let (s, co) = a.sin_cos();
    (p.0, p.1 * co - p.2 * s, p.1 * s + p.2 * co)
}

fn rot_z(p: Rgb, a: f32) -> Rgb {
    let (s, co) = a.sin_cos();
    (p.0 * co - p.1 * s, p.0 * s + p.1 * co, p.2)
}

fn lit(n: Rgb) -> f32 {
    dot(n, norm((-0.45, 0.55, 0.7))).max(0.0)
}

fn skull(x: f32, y: f32, c: &Ctx) -> Cell {
    let (u, v) = view_uv(x, y, c, 0.36);
    let yaw = (c.t * 0.3).sin() * 0.6;
    let pitch = (c.t * 0.21).sin() * 0.08;
    let obj = |p: Rgb| rot_x(rot_y(p, yaw), pitch);
    let f = |p: Rgb| skull_sdf(obj(p));
    let Some((p, n)) = march(u, v, 1.25, &f) else {
        return plain();
    };
    let o = obj(p);
    let ao = (f((p.0 + n.0 * 0.12, p.1 + n.1 * 0.12, p.2 + n.2 * 0.12)) / 0.12).clamp(0.0, 1.0);
    if eye_socket(o) < 0.04 || nose_hole(o) < 0.03 {
        return inked(' ', 0.0, c);
    }
    let key = lit(n);
    let fill = dot(n, norm((0.6, -0.1, 0.5))).max(0.0) * 0.25;
    let rim = (1.0 - n.2.max(0.0)).powi(2) * 0.25;
    let mut l = ((key * 0.85 + fill) * (0.3 + 0.7 * ao) + rim).min(1.0);
    let teeth = o.2 > 0.3 && o.0.abs() < 0.28 && (-0.64..-0.5).contains(&o.1);
    if teeth {
        let gap = ((o.0 + 0.28) / 0.07).fract() < 0.2 || (o.1 + 0.57).abs() < 0.012;
        if gap {
            return inked(' ', 0.0, c);
        }
        l = l.max(0.55);
    }
    inked(ramp(0.06 + 0.94 * l), l, c)
}

fn globe(x: f32, y: f32, c: &Ctx) -> Cell {
    let (u, v) = view_uv(x, y, c, 0.42);
    let d2 = u * u + v * v;
    if d2 > 1.0 {
        return plain();
    }
    let n = (u, v, (1.0 - d2).sqrt());
    let p = rot_y(rot_x(n, -0.41), c.t * 0.2);
    let lat = p.1.asin().to_degrees();
    let lon = p.0.atan2(p.2).to_degrees();
    let l = lit(n);

    let (c_lat, c_lon) = if c.globe_city == 0 {
        (48.0, c.tz_lon)
    } else {
        let entry = GLOBE_CITIES[(c.globe_city as usize).min(GLOBE_CITIES.len() - 1)];
        (entry.2, entry.3)
    };
    let mut d_lon = (lon - c_lon).rem_euclid(360.0);
    if d_lon > 180.0 {
        d_lon -= 360.0;
    }
    let pin_d = (lat - c_lat).hypot(d_lon * lat.to_radians().cos().max(0.25));
    if pin_d < 5.2 {
        let pulse = 0.65 + 0.35 * (c.t * 3.4).sin();
        let pin_col = if c.custom {
            mix(c.ink, WHITE, 0.65 * pulse)
        } else {
            mix((1.0, 0.48, 0.32), (1.0, 0.92, 0.55), pulse)
        };
        return cell('★', pin_col, paper());
    }

    let sun_lon = (12.0 - c.utc_h) * 15.0;
    let day = lat.to_radians().cos() * (lon - sun_lon).to_radians().cos() * 0.94
        + lat.to_radians().sin() * 0.30;
    let sun_k = ((day + 0.14) / 0.34).clamp(0.22, 1.0);

    if crate::earth::is_land(lat, lon) {
        if day < -0.10 && hash(lat as i32, lon as i32, 65) < 0.08 {
            let light = if c.custom { scale(c.ink, 0.75) } else { (1.0, 0.80, 0.40) };
            return cell('·', light, paper());
        }
        let lit_k = (0.14 + 0.86 * l) * sun_k;
        inked(ramp(0.18 + 0.82 * lit_k), lit_k, c)
    } else if l * sun_k > 0.14 {
        inked('.', l * sun_k * 0.42, c)
    } else {
        plain()
    }
}

fn donut(x: f32, y: f32, c: &Ctx) -> Cell {
    let (u, v) = view_uv(x, y, c, 0.36);
    let (a, b) = (c.t * 0.9, c.t * 0.45);
    let f = |p: Rgb| {
        let q = rot_z(rot_x(p, a), b);
        let r = (q.0 * q.0 + q.2 * q.2).sqrt() - 0.68;
        (r * r + q.1 * q.1).sqrt() - 0.3
    };
    match march(u, v, 1.0, &f) {
        Some((_, n)) => {
            const R: &[char] = &['.', ',', '-', '~', ':', ';', '=', '!', '*', '#', '$', '@'];
            let l = lit(n);
            inked(R[((0.05 + 0.95 * l) * 11.99) as usize], l, c)
        }
        None => plain(),
    }
}

fn cube(x: f32, y: f32, c: &Ctx) -> Cell {
    let s = c.rows * 0.24;
    let (a, b) = (c.t * 0.6, c.t * 0.37);
    let proj = |i: usize| -> (f32, f32, f32) {
        let p = (
            if i & 1 == 0 { -1.0 } else { 1.0 },
            if i & 2 == 0 { -1.0 } else { 1.0 },
            if i & 4 == 0 { -1.0 } else { 1.0 },
        );
        let q = rot_x(rot_y(p, a), b);
        let k = 4.0 / (4.0 - q.2);
        (c.cols * 0.5 + q.0 * k * s * 2.0, c.rows * 0.5 - q.1 * k * s, q.2)
    };
    let pts: [(f32, f32, f32); 8] = std::array::from_fn(proj);
    let mut best = f32::MAX;
    let mut depth = 0.0;
    for i in 0..8usize {
        for bit in [1usize, 2, 4] {
            let j = i | bit;
            if j == i {
                continue;
            }
            let (p, q) = (pts[i], pts[j]);
            let (dx, dy) = ((q.0 - p.0) * 0.5, q.1 - p.1);
            let (px, py) = ((x - p.0) * 0.5, y - p.1);
            let tt = ((px * dx + py * dy) / (dx * dx + dy * dy).max(1e-6)).clamp(0.0, 1.0);
            let d = (px - dx * tt).hypot(py - dy * tt);
            if d < best {
                best = d;
                depth = p.2 + (q.2 - p.2) * tt;
            }
        }
    }
    if best < 0.5 {
        let k = 0.35 + 0.65 * (depth + 1.0) * 0.5;
        inked(if k > 0.6 { '#' } else { '+' }, k, c)
    } else {
        plain()
    }
}

fn bars(x: f32, y: f32, c: &Ctx) -> Cell {
    let i = (x / 3.0).floor();
    if x as i32 % 3 == 2 {
        return plain();
    }
    let nb = (c.cols / 3.0).max(1.0);
    let env = (PI * (i + 0.5) / nb).sin().max(0.0).sqrt();
    let pattern = noise(i * 0.35, c.t * 2.4, 3) * 0.65 + noise(i * 0.9, c.t * 4.2, 4) * 0.35;
    let level = (pattern * (0.15 + audio_level() * 1.3)).min(1.0) * env;
    let top = c.rows * (1.0 - level * 0.85);
    if y >= top {
        inked('█', 0.35 + 0.65 * (1.0 - (y - top) / c.rows.max(1.0)), c)
    } else {
        plain()
    }
}

const DIGITS: [u16; 11] = [
    0b111_101_101_101_111,
    0b010_110_010_010_111,
    0b111_001_111_100_111,
    0b111_001_111_001_111,
    0b101_101_111_001_001,
    0b111_100_111_001_111,
    0b111_100_111_101_111,
    0b111_001_010_010_010,
    0b111_101_111_101_111,
    0b111_101_111_001_111,
    0b000_010_000_010_000,
];

fn clock(x: f32, y: f32, c: &Ctx) -> Cell {
    let (w, h) = (c.cols, c.rows);
    let k = 0.5 + 0.5 * (c.t * 0.05).sin();
    let bg = bgo(mix(mix((0.05, 0.05, 0.12), (0.1, 0.04, 0.12), k), (0.02, 0.06, 0.1), y / h));
    let show_sec = c.clock_sec;
    let total_cols = if show_sec { 31.0 } else { 19.0 };
    let s = ((w / if show_sec { 70.0 } else { 46.0 }).min(h / 9.0)).floor().max(1.0);
    let (cw, ch) = (2.0 * s, s);
    let text_w = total_cols * cw;
    let (ox, oy) = ((w - text_w) * 0.5, (h - 5.0 * ch) * 0.5);
    let gx = ((x - ox) / cw).floor() as i32;
    let gy = ((y - oy) / ch).floor() as i32;
    let fg = if c.custom { c.ink } else { mix((0.55, 0.75, 1.0), (1.0, 0.6, 0.85), y / h) };
    let (hh_raw, mm) = c.hm;
    let (hh, is_pm) = if c.clock_12h {
        (if hh_raw % 12 == 0 { 12 } else { hh_raw % 12 }, hh_raw >= 12)
    } else {
        (hh_raw, false)
    };
    let ss = (c.sec.floor() as u32).min(59);
    if (0..total_cols as i32).contains(&gx) && (0..5).contains(&gy) && gx % 4 != 3 {
        let glyphs = [hh / 10, hh % 10, 10, mm / 10, mm % 10, 10, ss / 10, ss % 10];
        let glyph = glyphs[(gx / 4) as usize] as usize;
        let bit = 14 - (gy * 3 + gx % 4);
        if DIGITS[glyph] >> bit & 1 == 1 {
            return cell('█', fg, bg);
        }
    }
    let bar_y = (oy + 5.0 * ch + ch.max(2.0)).floor();
    if y == bar_y && x >= ox && x < ox + text_w {
        let tag_w = if c.clock_12h { 3.0 } else { 0.0 };
        let bar_w = (text_w - tag_w).max(4.0);
        let rel = x - ox;
        if c.clock_12h && rel >= bar_w + 1.0 {
            let idx = (rel - (bar_w + 1.0)).floor() as usize;
            let tag = if is_pm { ['P', 'M'] } else { ['A', 'M'] };
            if idx < 2 {
                return cell(tag[idx], scale(fg, 0.8), bg);
            }
        } else if rel < bar_w {
            let p = c.sec / 60.0;
            let on = rel / bar_w < p;
            return cell(if on { '━' } else { '─' }, if on { fg } else { scale(fg, 0.25) }, bg);
        }
    }
    cell(' ', bg, bg)
}

fn fire(x: f32, y: f32, c: &Ctx) -> Cell {
    let (w, h, t) = (c.cols.max(1.0), c.rows.max(1.0), c.t);
    let bg = bgo((0.03, 0.012, 0.012));
    let ny = (1.0 - y / h).clamp(0.0, 1.0);
    let nx = (x / w - 0.5).abs();
    let base_width = 1.0 - nx * 0.42 * (1.0 - ny);
    let turb = fbm(x * 0.11, y * 0.21 + t * 3.1, 90);
    let tongue = fbm(x * 0.045 - t * 0.35, y * 0.09 + t * 1.9, 91);
    let lift = 0.28 * c.bass;
    let heat = (ny * (0.62 + lift + 0.72 * tongue) * base_width + turb * 0.54 - 0.34).clamp(0.0, 1.0);
    if heat <= 0.06 {
        let sx = (x + (t * 1.4 + y * 0.25).sin() * 1.2).floor() as i32;
        let sy = (y + t * 9.5).floor() as i32;
        if ny > 0.08 && ny < 0.85 && hash(sx, sy, 92) < (0.008 + 0.01 * c.bass) {
            return cell('*', mix(c.ink, (1.0, 0.92, 0.55), 0.55), bg);
        }
        return cell(' ', bg, bg);
    }
    let hot = mix(scale(c.ink, 0.45), c.ink, (heat * 1.9).min(1.0));
    let core = mix(hot, (1.0, 0.95, 0.68), ((heat - 0.55) / 0.45).max(0.0));
    let glow_bg = mix(bg, scale(c.ink, 0.36 + 0.12 * c.bass), heat);
    cell(shade(heat * 1.08), core, glow_bg)
}

fn lava(x: f32, y: f32, c: &Ctx) -> Cell {
    let (w, h, t) = (c.cols.max(1.0), c.rows.max(1.0), c.t);
    let bg = bgo((0.035, 0.018, 0.055));
    let r_scale = (h * (0.22 + 0.03 * c.bass)).max(2.0);
    const BALLS: [(f32, f32, f32, f32); 5] = [
        (0.0, 0.23, 0.31, 0.92),
        (1.7, 0.19, 0.27, 1.05),
        (3.1, 0.29, 0.21, 0.80),
        (4.6, 0.16, 0.34, 0.95),
        (5.4, 0.25, 0.18, 0.74),
    ];
    let mut field = 0.0f32;
    for &(ph, sx, sy, rm) in &BALLS {
        let bx = w * (0.5 + 0.34 * (t * sx + ph).sin());
        let by = h * (0.5 + 0.35 * (t * sy + ph * 1.3).cos());
        let dx = (x - bx) * 0.5 / r_scale;
        let dy = (y - by) / r_scale;
        field += (rm * rm) / (dx * dx + dy * dy + 0.055);
    }
    if field > 1.0 {
        let k = ((field - 1.0) / 1.4).clamp(0.0, 1.0);
        let tint = mix(c.ink, (1.0, 0.86, 0.78), k * 0.65);
        let cell_bg = mix(bg, tint, 0.22 + 0.28 * k + 0.10 * c.bass);
        cell(shade(0.32 + 0.68 * k), tint, cell_bg)
    } else {
        let halo = field.powi(3) * (0.24 + 0.18 * c.bass);
        cell(' ', bg, mix(bg, c.ink, halo))
    }
}

fn aquarium(x: f32, y: f32, c: &Ctx) -> Cell {
    let (w, h, t) = (c.cols.max(1.0), c.rows.max(1.0), c.t);
    let bg = bgo(mix((0.015, 0.095, 0.18), (0.008, 0.032, 0.08), y / h));
    let sand = h - 2.0 - noise(x * 0.09, 0.0, 101) * 1.6;
    if y >= sand {
        let ch = if (x as i32 + y as i32) % 3 == 0 { '.' } else { '~' };
        return cell(ch, (0.86, 0.78, 0.55), (0.28, 0.24, 0.14));
    }
    let surf = 1.8 + (x * 0.16 + t * 2.2).sin() * 0.55;
    if (y - surf).abs() < 0.55 {
        return cell('~', mix(c.ink, WHITE, 0.45), bg);
    }

    let xi = x.floor() as i32;
    let yi = y.floor() as i32;
    const FISH: &[(&str, f32, f32, bool, Rgb)] = &[
        ("><(((*>", 0.28, 12.0, true, (1.0, 0.58, 0.26)),
        ("<°)))><", 0.48, 9.5, false, (0.45, 0.88, 1.0)),
        ("><((°>", 0.66, 15.0, true, (1.0, 0.46, 0.78)),
        ("<><", 0.38, 18.0, false, (1.0, 0.90, 0.38)),
    ];
    for &(spr, yf, spd, right, col_rgb) in FISH {
        let row_y = (h * yf + (t * 1.4 + yf * 12.0).sin() * 1.2).round() as i32;
        if yi == row_y {
            let len = spr.chars().count() as f32;
            let span = w + len + 12.0;
            let head = if right {
                (t * spd + yf * 47.0).rem_euclid(span) - len
            } else {
                w - (t * spd + yf * 31.0).rem_euclid(span) + 4.0
            };
            let idx = (x - head).floor() as i32;
            if idx >= 0 && (idx as usize) < spr.chars().count() {
                if let Some(ch) = spr.chars().nth(idx as usize) {
                    let fg = if c.custom { mix(c.ink, col_rgb, 0.45) } else { col_rgb };
                    return cell(ch, fg, bg);
                }
            }
        }
    }

    let kcol = (x / 11.0).floor() as i32;
    if hash(kcol, 0, 102) < 0.62 {
        let kx = kcol as f32 * 11.0 + 5.0 + (y * 0.38 - t * 2.4 + kcol as f32).sin() * 1.1;
        let kh = h * (0.24 + 0.28 * hash(kcol, 1, 102));
        if y > sand - kh && (x - kx).abs() < 0.65 {
            let ch = if (yi + (t * 2.0) as i32) % 2 == 0 { '(' } else { ')' };
            return cell(ch, (0.22, 0.82, 0.50), bg);
        }
    }

    if hash(xi, 0, 105) < 0.10 {
        let bspd = 4.5 + hash(xi, 1, 105) * 4.0;
        let by = sand - ((t * bspd + hash(xi, 2, 105) * h).rem_euclid((sand - surf).max(2.0)));
        if (y - by).abs() < 0.55 {
            let ch = if hash(xi, 3, 105) > 0.5 { 'o' } else { '°' };
            return cell(ch, mix(c.ink, WHITE, 0.65), bg);
        }
    }
    cell(' ', bg, bg)
}

fn blackhole(x: f32, y: f32, c: &Ctx) -> Cell {
    let (w, h, t) = (c.cols.max(1.0), c.rows.max(1.0), c.t);
    let bg = bgo((0.015, 0.014, 0.025));
    let s = (h * 0.36).max(2.0);
    let dx = (x - w * 0.5) * 0.5 / s;
    let dy = (y - h * 0.5) / s;
    let r = dx.hypot(dy);
    let ty = dy * 3.1;
    let r_disk = dx.hypot(ty);

    let front_disk = dy > 0.03 && (0.38..2.25).contains(&r_disk);
    if r < 0.35 && !front_disk {
        return cell(' ', (0.0, 0.0, 0.0), (0.0, 0.0, 0.0));
    }
    let photon = (-((r - 0.38) / (0.055 + 0.025 * c.bass)).powi(2)).exp();
    let disk_band = if (0.36..2.35).contains(&r_disk) {
        let ang = ty.atan2(dx);
        let swirl = 0.55 + 0.45 * (r_disk * 11.0 - ang * 2.0 - t * 3.6).sin();
        let radial = (-((r_disk - 0.95) / (0.72 + 0.18 * c.bass)).powi(2)).exp();
        let doppler = (0.78 - dx * 0.28 + 0.22 * c.bass).clamp(0.35, 1.35);
        (radial * swirl * doppler).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let k = (photon + disk_band).clamp(0.0, 1.0);
    if k > 0.08 {
        let fg = mix(c.ink, WHITE, (k - 0.45).max(0.0) * 1.4);
        let cbg = mix(bg, scale(c.ink, 0.35), k);
        return cell(shade(k), fg, cbg);
    }
    if hash(x as i32, y as i32, 120) < 0.01 {
        return cell('·', (0.75, 0.8, 0.95), bg);
    }
    cell(' ', bg, bg)
}

fn wave_scope(x: f32, y: f32, c: &Ctx) -> Cell {
    let (h, t) = (c.rows.max(1.0), c.t);
    let cy = h * 0.5;
    let bg = bgo((0.022, 0.028, 0.04));
    let lvl = audio_level().max(c.bass).clamp(0.0, 1.0);
    let amp = h * (0.09 + 0.30 * lvl);
    let env = ((x / c.cols.max(1.0)) * PI).sin().powf(0.45);
    let w = (x * 0.11 - t * 4.4).sin() * 0.62
        + (x * 0.23 + t * 6.8).sin() * (0.22 + 0.25 * lvl)
        + (x * 0.055 - t * 1.9).cos() * 0.20;
    let wy = cy + w * amp * env;
    let dy = (y - wy).abs();
    if dy < 0.72 {
        return cell('━', mix(c.ink, WHITE, 0.55), mix(bg, c.ink, 0.22));
    }
    if dy < 3.6 {
        let g = (1.0 - (dy - 0.72) / 2.88).powi(2);
        let ch = if g > 0.65 { '▓' } else if g > 0.3 { '▒' } else { '░' };
        return cell(ch, scale(c.ink, 0.25 + 0.75 * g), mix(bg, scale(c.ink, 0.28), g));
    }
    if (y - cy).abs() < 0.5 && x as i32 % 4 == 0 {
        return cell('·', scale(c.ink, 0.30), bg);
    }
    cell(' ', bg, bg)
}

struct SysmonCache {
    last_poll: Option<std::time::Instant>,
    prev_idle: u64,
    prev_tot: u64,
    cpu_pct: u32,
    ram_used_gb: f32,
    ram_tot_gb: f32,
    ram_pct: u32,
    uptime_s: u64,
    hist: [u8; 32],
}

fn sysmon_snapshot() -> (u32, f32, f32, u32, u64, [u8; 32]) {
    use std::sync::Mutex;
    static SNAP: Mutex<SysmonCache> = Mutex::new(SysmonCache {
        last_poll: None,
        prev_idle: 0,
        prev_tot: 0,
        cpu_pct: 12,
        ram_used_gb: 8.0,
        ram_tot_gb: 16.0,
        ram_pct: 50,
        uptime_s: 0,
        hist: [12; 32],
    });
    let Ok(mut s) = SNAP.lock() else {
        return (12, 8.0, 16.0, 50, 0, [12; 32]);
    };
    let should_poll = s
        .last_poll
        .is_none_or(|p| p.elapsed().as_millis() >= 750);
    if should_poll {
        s.last_poll = Some(std::time::Instant::now());
        #[link(name = "kernel32")]
        extern "system" {
            fn GetSystemTimes(idle: *mut u64, kernel: *mut u64, user: *mut u64) -> i32;
        }
        let (mut idle, mut kern, mut user) = (0u64, 0u64, 0u64);
        unsafe {
            if GetSystemTimes(&mut idle, &mut kern, &mut user) != 0 {
                let tot = kern.wrapping_add(user);
                if s.prev_tot != 0 && tot > s.prev_tot {
                    let dt = tot - s.prev_tot;
                    let di = idle.saturating_sub(s.prev_idle);
                    let busy = dt.saturating_sub(di);
                    s.cpu_pct = ((busy * 100) / dt).min(100) as u32;
                    s.hist.copy_within(1.., 0);
                    s.hist[31] = s.cpu_pct as u8;
                }
                s.prev_idle = idle;
                s.prev_tot = tot;
            }
            let mut mem: windows_sys::Win32::System::SystemInformation::MEMORYSTATUSEX =
                std::mem::zeroed();
            mem.dwLength = std::mem::size_of::<
                windows_sys::Win32::System::SystemInformation::MEMORYSTATUSEX,
            >() as u32;
            if windows_sys::Win32::System::SystemInformation::GlobalMemoryStatusEx(&mut mem) != 0 {
                let tot_gb = mem.ullTotalPhys as f32 / (1024.0 * 1024.0 * 1024.0);
                let avail_gb = mem.ullAvailPhys as f32 / (1024.0 * 1024.0 * 1024.0);
                s.ram_tot_gb = tot_gb.max(1.0);
                s.ram_used_gb = (tot_gb - avail_gb).max(0.0);
                s.ram_pct = mem.dwMemoryLoad.min(100);
            }
            s.uptime_s = windows_sys::Win32::System::SystemInformation::GetTickCount64() / 1000;
        }
    }
    (s.cpu_pct, s.ram_used_gb, s.ram_tot_gb, s.ram_pct, s.uptime_s, s.hist)
}

fn sysmon(cols: usize, rows: usize, c: &Ctx, out: &mut Vec<Cell>) {
    let bg = bgo((0.024, 0.026, 0.036));
    out.resize(cols * rows, cell(' ', bg, bg));
    let (cpu, ram_u, ram_t, ram_p, up_s, hist) = sysmon_snapshot();

    let box_w = cols.saturating_sub(6).max(24);
    let box_h = rows.saturating_sub(4).max(11);
    let x0 = (cols - box_w) / 2;
    let y0 = (rows - box_h) / 2;
    let dim = mix(bg, c.ink, 0.38);
    let bright = mix(c.ink, WHITE, 0.45);
    let put = |out: &mut [Cell], x: usize, y: usize, ch: char, fg: Rgb| {
        if x < cols && y < rows {
            out[y * cols + x] = cell(ch, fg, bg);
        }
    };
    let text_at = |out: &mut [Cell], x: usize, y: usize, s: &str, fg: Rgb| {
        for (i, ch) in s.chars().enumerate() {
            if x + i < x0 + box_w.saturating_sub(1) {
                put(out, x + i, y, ch, fg);
            }
        }
    };

    for dy in 0..box_h {
        let y = y0 + dy;
        for dx in 0..box_w {
            let x = x0 + dx;
            let ch = if dy == 0 && dx == 0 {
                '╭'
            } else if dy == 0 && dx + 1 == box_w {
                '╮'
            } else if dy + 1 == box_h && dx == 0 {
                '╰'
            } else if dy + 1 == box_h && dx + 1 == box_w {
                '╯'
            } else if dy == 0 || dy + 1 == box_h {
                '─'
            } else if dx == 0 || dx + 1 == box_w {
                '│'
            } else {
                ' '
            };
            if ch != ' ' {
                put(out, x, y, ch, dim);
            }
        }
    }

    let uh = up_s / 3600;
    let um = (up_s / 60) % 60;
    let us = up_s % 60;
    let hdr = "ttywall :: sysmon";
    let up = format!("up {:02}:{:02}:{:02}   {:02}:{:02}", uh, um, us, c.hm.0, c.hm.1);
    text_at(out, x0 + 2, y0 + 1, hdr, bright);
    if box_w > up.len() + hdr.len() + 6 {
        text_at(out, x0 + box_w - up.len() - 2, y0 + 1, &up, c.ink);
    }
    for dx in 1..box_w.saturating_sub(1) {
        put(out, x0 + dx, y0 + 2, '─', dim);
    }

    let inner_w = box_w.saturating_sub(6);
    let bar_len = box_w.saturating_sub(24).max(8);
    let draw_bar = |out: &mut [Cell], row_y: usize, label: &str, pct: u32, tail: &str| {
        for (i, ch) in label.chars().enumerate() {
            put(out, x0 + 2 + i, row_y, ch, bright);
        }
        let bx = x0 + 8;
        put(out, bx, row_y, '[', dim);
        let fill_n = ((pct as usize * bar_len) / 100).min(bar_len);
        for i in 0..bar_len {
            let (ch, col_b) = if i < fill_n { ('█', c.ink) } else { ('░', dim) };
            put(out, bx + 1 + i, row_y, ch, col_b);
        }
        put(out, bx + 1 + bar_len, row_y, ']', dim);
        for (i, ch) in tail.chars().enumerate() {
            if bx + 3 + bar_len + i < x0 + box_w - 1 {
                put(out, bx + 3 + bar_len + i, row_y, ch, c.ink);
            }
        }
    };

    const SPARK: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
    let draw_chart = |out: &mut [Cell], top_y: usize, height: usize, val_fn: &dyn Fn(usize, usize) -> f32| {
        let cw = inner_w.max(1);
        for gx in 0..cw {
            let norm = val_fn(gx, cw).clamp(0.0, 1.0);
            let total_eights = (norm * (height * 8) as f32).round() as usize;
            for r in 0..height {
                let row_from_bot = height - 1 - r;
                let row_base = row_from_bot * 8;
                if total_eights > row_base {
                    let rem = (total_eights - row_base).min(8);
                    let ch = SPARK[rem - 1];
                    let k = (row_from_bot as f32 + 0.5) / height as f32;
                    put(out, x0 + 3 + gx, top_y + r, ch, mix(dim, bright, k));
                }
            }
        }
    };

    let cpu_str = format!("{:>3}%", cpu);
    draw_bar(out, y0 + 3, "CPU", cpu, &cpu_str);

    let avail_h = box_h.saturating_sub(10);
    let cpu_h = ((avail_h * 3) / 5).max(2);
    let live_h = avail_h.saturating_sub(cpu_h).saturating_sub(1).max(2);

    draw_chart(out, y0 + 4, cpu_h, &|gx, cw| {
        let pos = (gx as f32 / cw.max(1) as f32) * 31.0;
        let i0 = (pos.floor() as usize).min(31);
        let i1 = (i0 + 1).min(31);
        let t = pos.fract();
        let v = hist[i0] as f32 * (1.0 - t) + hist[i1] as f32 * t;
        (v / 100.0).max(0.04)
    });

    let ram_row = y0 + 5 + cpu_h;
    if ram_row + 2 < y0 + box_h {
        let ram_str = format!("{:.1}/{:.0}G ({}%)", ram_u, ram_t, ram_p);
        draw_bar(out, ram_row, "RAM", ram_p, &ram_str);
    }

    let live_lbl_row = ram_row + 2;
    let live_top = live_lbl_row + 1;
    if live_top + live_h < y0 + box_h {
        text_at(out, x0 + 2, live_lbl_row, "SIGNAL", bright);
        draw_chart(out, live_top, live_h, &|gx, _cw| {
            let phase = gx as f32 * 0.22 - c.t * 4.2;
            0.5 + 0.42 * phase.sin() * (gx as f32 * 0.08 + c.t * 1.3).cos()
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_preset_renders_and_roundtrips_path() {
        let mut buf = TerminalBuffer::new(80, 30);
        for i in 0..PRESETS.len() {
            assert_eq!(index_of(&path_for(i)), Some(i));
            render(i, &mut buf, 3.7);
            assert!(buf.cells.iter().any(|c| c.bg != buf.cells[0].bg || c.ch != ' '), "{}", PRESETS[i].0);
        }
        assert_eq!(index_of(Path::new("C:\\x\\flower.bat")), None);
    }

    #[test]
    fn ink_override_recolors_and_resets() {
        let i = index_of_id("pipes").unwrap();
        set_ink(i, Some(0xFF0000));
        assert_eq!(ink_of(i), 0xFF0000);
        set_ink(i, None);
        assert_eq!(ink_of(i), pack(PRESETS[i].3));
    }

    #[test]
    fn shapes_hit_and_stay_fast() {
        let mut buf = TerminalBuffer::new(144, 62);
        for id in [
            "donut",
            "skull",
            "globe",
            "cube",
            "pipes",
            "bars",
            "fire",
            "lava",
            "aquarium",
            "blackhole",
            "wave",
            "sysmon",
        ] {
            let i = index_of_id(id).unwrap();
            let start = std::time::Instant::now();
            render(i, &mut buf, 12.0);
            let ms = start.elapsed().as_millis();
            let ink = buf.cells.iter().filter(|c| c.ch != ' ').count();
            eprintln!("{} {} cells in {} ms", id, ink, ms);
            assert!(ink > 20 && ms < 30, "{}", id);
        }
    }
}

