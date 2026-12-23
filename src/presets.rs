use std::f32::consts::{PI, TAU};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering};
use std::sync::OnceLock;

use crate::config::Lang;
use crate::terminal::{Cell, TerminalBuffer, rgb};

pub const PRESETS: &[(&str, &str, &str, (u8, u8, u8))] = &[
    ("creation", "Сотворение", "искры", (255, 205, 128)),
    ("crimsoneye", "Алый глаз", "радужки", (225, 28, 44)),
    ("eye", "Глаз", "капилляров", (230, 52, 62)),
    ("fogwalk", "Туманное поле", "тумана", (174, 176, 180)),
    ("mistboat", "Лодка в тумане", "тумана", (132, 146, 148)),
    ("blackhole", "Чёрная дыра", "диска", (255, 165, 85)),
    ("galaxy", "Галактика", "галактики", (110, 80, 230)),
    ("aurora", "Северное сияние", "сияния", (40, 240, 140)),
    ("stars", "Звёзды", "звёзд", (230, 235, 255)),
    ("bloodmoon", "Кровавая луна", "луны", (225, 48, 62)),
    ("sakura", "Сакура в ночи", "цветов", (255, 138, 185)),
    ("cyberrain", "Неоновый дождь", "неона", (85, 220, 255)),
    ("fire", "Огонь", "огня", (255, 115, 45)),
    ("lava", "Лава-лампа", "лавы", (255, 85, 155)),
    ("aquarium", "Аквариум", "воды", (85, 225, 255)),
    ("jellyfish", "Медузы", "медуз", (95, 235, 255)),
    ("snow", "Снегопад", "снега", (235, 240, 255)),
    ("bars", "Эквалайзер", "эквалайзера", (232, 232, 236)),
    ("wave", "Осциллограф", "волны", (95, 235, 195)),
    ("matrix", "Матрица", "матрицы", (40, 240, 90)),
    ("pipes", "Трубы", "труб", (210, 214, 222)),
    ("globe", "Глобус", "глобуса", (150, 205, 255)),
    ("donut", "Пончик", "пончика", (232, 232, 236)),
    ("cube", "Куб", "куба", (232, 232, 236)),
    ("radar", "Радар", "радара", (100, 255, 150)),
    ("clock", "Часы", "часов", (150, 190, 255)),
    ("sysmon", "Системный монитор", "монитора", (120, 210, 255)),
];

const PRESETS_EN: &[(&str, &str)] = &[
    ("Creation of Adam", "spark"),
    ("Crimson Eye", "iris"),
    ("Watching Eye", "veins"),
    ("Gray Field", "fog"),
    ("Misty Boat", "mist"),
    ("Black Hole", "disk"),
    ("Galaxy", "galaxy"),
    ("Aurora", "aurora"),
    ("Stars", "stars"),
    ("Blood Moon", "moon"),
    ("Night Sakura", "petals"),
    ("Neon Rain", "neon"),
    ("Campfire", "fire"),
    ("Lava Lamp", "lava"),
    ("Aquarium", "water"),
    ("Abyssal Jellyfish", "glow"),
    ("Snowfall", "snow"),
    ("Equalizer", "equalizer"),
    ("Audio Wave", "wave"),
    ("Matrix", "matrix"),
    ("Pipes", "pipes"),
    ("Globe", "globe"),
    ("Donut", "donut"),
    ("Cube", "cube"),
    ("Radar", "radar"),
    ("Clock", "clock"),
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
    matches!(
        id,
        "bars" | "wave" | "fire" | "lava" | "blackhole" | "galaxy" | "aurora" | "stars" | "eye" | "crimsoneye" | "creation"
    )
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
static CURSOR_X: AtomicU32 = AtomicU32::new(0);
static CURSOR_Y: AtomicU32 = AtomicU32::new(0);
static CURSOR_SET: AtomicBool = AtomicBool::new(false);

pub const DEFAULT_BG: u32 = 0x0C0C0E;

pub fn bg_color_pack() -> u32 {
    match BG.load(Ordering::Relaxed) {
        NONE => 0x040405,
        c => c,
    }
}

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

pub fn set_cursor(nx: f32, ny: f32) {
    CURSOR_X.store(nx.clamp(-1.0, 1.0).to_bits(), Ordering::Relaxed);
    CURSOR_Y.store(ny.clamp(-1.0, 1.0).to_bits(), Ordering::Relaxed);
    CURSOR_SET.store(true, Ordering::Relaxed);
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
    pub cursor_x: f32,
    pub cursor_y: f32,
    pub clock_sec: bool,
    pub clock_12h: bool,
    pub globe_city: u8,
    pub ink: Rgb,
    pub custom: bool,
    pub screen_aspect: Option<f32>,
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
    fill_with_aspect(i, cols, rows, t, None, out);
}

pub fn fill_with_aspect(
    i: usize,
    cols: usize,
    rows: usize,
    t: f32,
    screen_aspect: Option<f32>,
    out: &mut Vec<Cell>,
) {
    out.clear();
    let (hm, sec) = local_hm_sec();
    let (utc_h, tz_lon) = utc_hours_and_tz_lon();
    let bass = if AUDIO_REACT.load(Ordering::Relaxed) {
        f32::from_bits(AUDIO_BASS.load(Ordering::Relaxed)).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let (cursor_x, cursor_y) = if CURSOR_SET.load(Ordering::Relaxed) {
        (
            f32::from_bits(CURSOR_X.load(Ordering::Relaxed)).clamp(-1.0, 1.0),
            f32::from_bits(CURSOR_Y.load(Ordering::Relaxed)).clamp(-1.0, 1.0),
        )
    } else {
        (0.28, 0.14)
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
        cursor_x,
        cursor_y,
        clock_sec: CLOCK_SECONDS.load(Ordering::Relaxed),
        clock_12h: CLOCK_12H.load(Ordering::Relaxed),
        globe_city: GLOBE_CITY.load(Ordering::Relaxed),
        ink: to_rgbf(unpack(ink_of(i))),
        custom: INKS[i].load(Ordering::Relaxed) != NONE,
        screen_aspect,
    };
    if PRESETS[i].0 == "pipes" {
        pipes(cols, rows, &ctx, out);
        return;
    }
    if PRESETS[i].0 == "sysmon" {
        sysmon(cols, rows, &ctx, out);
        return;
    }
    if PRESETS[i].0 == "fogwalk" {
        fogwalk(cols, rows, &ctx, out);
        return;
    }
    if PRESETS[i].0 == "mistboat" {
        mistboat(cols, rows, &ctx, out);
        return;
    }
    if PRESETS[i].0 == "eye" {
        watching_eye_frame(cols, rows, &ctx, out);
        return;
    }
    if PRESETS[i].0 == "crimsoneye" {
        crimson_eye_frame(cols, rows, &ctx, out);
        return;
    }
    if PRESETS[i].0 == "creation" {
        creation_frame(cols, rows, &ctx, out);
        return;
    }
    if PRESETS[i].0 == "clock" {
        clock_frame(cols, rows, &ctx, out);
        return;
    }
    if PRESETS[i].0 == "bloodmoon" {
        blood_moon_frame(cols, rows, &ctx, out);
        return;
    }
    if PRESETS[i].0 == "sakura" {
        sakura_night_frame(cols, rows, &ctx, out);
        return;
    }
    if PRESETS[i].0 == "cyberrain" {
        neon_rain_frame(cols, rows, &ctx, out);
        return;
    }
    if PRESETS[i].0 == "jellyfish" {
        jellyfish_frame(cols, rows, &ctx, out);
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

#[cfg(test)]
pub fn render(i: usize, buf: &mut TerminalBuffer, t: f32) {
    render_with_aspect(i, buf, t, None);
}

pub fn render_with_aspect(i: usize, buf: &mut TerminalBuffer, t: f32, screen_aspect: Option<f32>) {
    let cols = buf.cols;
    SCRATCH.with_borrow_mut(|next| {
        fill_with_aspect(i, cols, buf.rows, t, screen_aspect, next);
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

fn clock_frame(cols: usize, rows: usize, c: &Ctx, out: &mut Vec<Cell>) {
    let (w, h) = (cols as f32, rows as f32);
    let k = 0.5 + 0.5 * (c.t * 0.05).sin();
    let top_bg = mix((0.05, 0.05, 0.12), (0.1, 0.04, 0.12), k);
    let show_sec = c.clock_sec;
    let total_cols = if show_sec { 31.0 } else { 19.0 };
    let total_cols_i = total_cols as i32;
    let s = ((w / if show_sec { 70.0 } else { 46.0 }).min(h / 9.0)).floor().max(1.0);
    let (cw, ch) = (2.0 * s, s);
    let text_w = total_cols * cw;
    let (ox, oy) = ((w - text_w) * 0.5, (h - 5.0 * ch) * 0.5);
    let (hh_raw, mm) = c.hm;
    let (hh, is_pm) = if c.clock_12h {
        (if hh_raw % 12 == 0 { 12 } else { hh_raw % 12 }, hh_raw >= 12)
    } else {
        (hh_raw, false)
    };
    let ss = (c.sec.floor() as u32).min(59);
    let glyphs = [hh / 10, hh % 10, 10, mm / 10, mm % 10, 10, ss / 10, ss % 10];
    let bar_y = (oy + 5.0 * ch + ch.max(2.0)).floor() as i32;
    let tag_w = if c.clock_12h { 3.0 } else { 0.0 };
    let bar_w = (text_w - tag_w).max(4.0);
    let prog = c.sec / 60.0;

    let x_start = ox.floor().max(0.0) as usize;
    let x_end = (ox + text_w).ceil().min(w).max(0.0) as usize;

    out.resize(cols * rows, Cell::default());
    for y in 0..rows {
        let yf = y as f32;
        let bg = bgo(mix(top_bg, (0.02, 0.06, 0.1), yf / h.max(1.0)));
        let bg_cell = cell(' ', bg, bg);
        let row = &mut out[y * cols..(y + 1) * cols];
        row.fill(bg_cell);

        let gy = ((yf - oy) / ch).floor() as i32;
        if (0..5).contains(&gy) {
            let fg = if c.custom { c.ink } else { mix((0.55, 0.75, 1.0), (1.0, 0.6, 0.85), yf / h.max(1.0)) };
            let fg_cell = cell('█', fg, bg);
            for x in x_start..x_end {
                let gx = ((x as f32 - ox) / cw).floor() as i32;
                if (0..total_cols_i).contains(&gx) && gx % 4 != 3 {
                    let glyph = glyphs[(gx / 4) as usize] as usize;
                    let bit = 14 - (gy * 3 + gx % 4);
                    if DIGITS[glyph] >> bit & 1 == 1 {
                        row[x] = fg_cell;
                    }
                }
            }
        } else if y as i32 == bar_y {
            let fg = if c.custom { c.ink } else { mix((0.55, 0.75, 1.0), (1.0, 0.6, 0.85), yf / h.max(1.0)) };
            let on_cell = cell('━', fg, bg);
            let off_cell = cell('─', scale(fg, 0.25), bg);
            let tag_fg = scale(fg, 0.8);
            let tag = if is_pm { ['P', 'M'] } else { ['A', 'M'] };
            for x in x_start..x_end {
                let xf = x as f32;
                if xf >= ox && xf < ox + text_w {
                    let rel = xf - ox;
                    if c.clock_12h && rel >= bar_w + 1.0 {
                        let idx = (rel - (bar_w + 1.0)).floor() as usize;
                        if idx < 2 {
                            row[x] = cell(tag[idx], tag_fg, bg);
                        }
                    } else if rel < bar_w {
                        row[x] = if rel / bar_w < prog { on_cell } else { off_cell };
                    }
                }
            }
        }
    }
}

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

#[inline]
fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

thread_local! {
    static EYE_ROW: std::cell::RefCell<Vec<(f32, f32, f32)>> = const { std::cell::RefCell::new(Vec::new()) };
    static EYE_GLITCH: std::cell::RefCell<Vec<f32>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn watching_eye_frame(cols: usize, rows: usize, c: &Ctx, out: &mut Vec<Cell>) {
    const RAMP: &[char] = &[
        ' ', '.', ':', '-', '=', '+', '*', '%', '&', 'W', 'M', '#', 'B', '8', 'S', '$',
    ];
    const GLITCH_CHARS: &[char] = &['W', '&', 'W', '&', 'M', 'W', '%', '#'];
    let (w, h, t) = (cols.max(1) as f32, rows.max(1) as f32, c.t);
    let bass = c.bass.clamp(0.0, 1.0);
    let base_bg = bgo((0.010, 0.006, 0.008));

    let rx_cells = (w * 0.42).max(4.0);
    let ry_scale = (rx_cells * 0.52).max(2.0);
    let inv_rx = 1.0 / rx_cells;
    let inv_ry = 1.0 / ry_scale;
    let cx = w * 0.50;
    let cy = h * 0.51;

    // Natural quick blink once every 6.2s (open at t=3.2, 3.7, 6.0, 12.0).
    let bt = t.rem_euclid(6.2);
    let blink = if (5.72..5.94).contains(&bt) {
        let p = (bt - 5.72) / 0.22;
        1.0 - (p * PI).sin().powf(1.4) * 0.94
    } else {
        1.0
    };

    // Smooth cursor tracking across full sclera without colliding with corners.
    let mut gx = c.cursor_x * 0.36 + 0.05;
    let mut gy = c.cursor_y * 0.17 + 0.04;
    let g_lim = (gx / 0.38).hypot(gy / 0.19);
    if g_lim > 1.0 {
        gx /= g_lim;
        gy /= g_lim;
    }

    let iris_r = 0.47 + 0.022 * bass;
    let iris_r2 = iris_r * iris_r;
    let g_tick = (t * 8.0) as u32;
    let t_row = (t * 1.5) as i32;

    let red_ink: Rgb = if c.custom { c.ink } else { (1.0, 0.13, 0.12) };
    let cyan_ink: Rgb = (0.12, 0.96, 0.94);

    // Chromatic shift in terminal cells — O(1) lookup into cached row buffer (2x faster than double-sampling!).
    let ca_cells = ((0.042 + 0.030 * bass) * rx_cells).round().clamp(1.0, 10.0) as usize;
    let ca_bg_cells = ((0.046 + 0.032 * bass) * rx_cells).round().clamp(1.0, 12.0) as usize;

    // Precompute capillary sharpness once per frame (not per cell!).
    let sharp_main = 12.0 - 5.0 * bass;
    let m_reach_max = 0.42 + 0.48 * bass;
    let l_reach_max = 0.40 + 0.46 * bass;
    let iris_halo_inv = 1.0 / (0.06 + 0.20 * bass);

    out.reserve(cols * rows);

    EYE_ROW.with_borrow_mut(|row_buf| {
        EYE_GLITCH.with_borrow_mut(|gl_buf| {
            row_buf.resize(cols, (0.0, 0.0, 0.0));
            gl_buf.resize(cols, 0.0);

            for y in 0..rows {
                let yi = y as i32;
                let band_id = yi / 2;
                let tear_shift = if hash(band_id, 11, g_tick) < 0.04 + 0.10 * bass {
                    (hash(band_id, 29, g_tick) - 0.5) * (0.055 + 0.13 * bass)
                } else {
                    0.0
                };
                let py = (y as f32 - cy) * inv_ry;
                let row_gate = hash(yi, t_row, 269) < 0.84;

                // Pass 1: evaluate eye anatomy & corner glitch ONCE per cell in this row.
                for x in 0..cols {
                    let px = (x as f32 - cx) * inv_rx + tear_shift;
                    let mut out_anat = (0.0f32, 0.0f32, 0.0f32);

                    if (-1.04..=1.02).contains(&px) {
                        let u = ((px + 1.02) / 2.00).clamp(0.0, 1.0);
                        let arch = (u * PI).sin().max(0.0);
                        let duct_pinch = smoothstep(0.0, 0.14, u);
                        let y_top = -0.54 * arch.powf(0.68) * (0.34 + 0.66 * duct_pinch) * (1.05 - 0.10 * u) * blink;
                        let y_bot = 0.51 * arch.powf(0.76) * (0.28 + 0.72 * duct_pinch) * (0.88 + 0.18 * u) * blink;

                        if (-1.02..=0.98).contains(&px) && y_bot > y_top + 0.006 && py >= y_top && py <= y_bot {
                            // Pupil/iris checked FIRST so it is NEVER occluded by any corner tissue!
                            let ix = px - gx;
                            let iy = py - gy;
                            let ir2 = ix * ix + iy * iy;
                            if ir2 < iris_r2 {
                                let gl_x = (ix + 0.03) / 0.062;
                                let gl_y = (iy + 0.01) / 0.038;
                                let glint = (-(gl_x * gl_x + gl_y * gl_y)).exp()
                                    * (0.52 + 0.48 * hash((px * 64.0) as i32, yi, 203));

                                let streak_band = ((iy + 0.32) * 15.0).floor() as i32;
                                let streak = if ix > 0.12 && (matches!(streak_band, 4 | 6 | 9) || hash(streak_band, 3, 207) > 0.82) {
                                    let y_sub = ((iy + 0.32) * 15.0).fract();
                                    let thin = smoothstep(0.0, 0.25, y_sub) * smoothstep(0.85, 0.45, y_sub);
                                    smoothstep(0.12, 0.42, ix) * thin * (0.68 + 0.28 * bass)
                                } else {
                                    0.0
                                };
                                let v = (glint * 0.78 + streak).clamp(0.0, 0.94);
                                out_anat = (v, 0.0, 0.0);
                            } else {
                                // Smooth continuous 3D eyeball shading across full width (NO hard vertical seam on left!).
                                let ball_r2 = (px * 0.84) * (px * 0.84) + (py * 1.18) * (py * 1.18);
                                let sphere = (1.06 - ball_r2 * 0.56).clamp(0.18, 1.0);
                                let top_lash_sh = smoothstep(0.0, 0.12, py - y_top);
                                let bot_rim_sh = smoothstep(0.0, 0.07, y_bot - py);
                                let inner_corner = smoothstep(-1.02, -0.68, px);
                                let outer_corner = smoothstep(0.98, 0.68, px);
                                let moist_tex = 0.84 + 0.22 * noise(px * 12.0, py * 13.0, 209);
                                let sclera = (sphere
                                    * (0.24 + 0.76 * top_lash_sh)
                                    * (0.45 + 0.55 * bot_rim_sh)
                                    * (0.36 + 0.64 * inner_corner)
                                    * (0.38 + 0.62 * outer_corner)
                                    * moist_tex)
                                    .clamp(0.0, 1.0);

                                // Fast radial branching capillaries (no atan2, no heavy 3-octave fbm!).
                                let mut v_branch = 0.0f32;
                                let mdx = (px + 0.96).max(0.02);
                                let m_dist = mdx.hypot(py - 0.02);
                                if m_dist < m_reach_max {
                                    let slope = (py - 0.02) / (mdx + 0.18);
                                    let warp = (noise(m_dist * 6.0, slope * 4.5 + 1.7, 211) - 0.5) * 0.55;
                                    let fil = (1.0 - ((slope * 9.5 + warp * 5.2).sin()).abs()).clamp(0.0, 1.0);
                                    let m_reach = smoothstep(m_reach_max, 0.02, m_dist);
                                    v_branch = v_branch.max(fil.powf(sharp_main) * m_reach);
                                }
                                let ldx = (0.96 - px).max(0.02);
                                let l_dist = ldx.hypot(py - 0.03);
                                if l_dist < l_reach_max {
                                    let slope = (py - 0.03) / (ldx + 0.18);
                                    let warp = (noise(l_dist * 6.0 + 3.1, slope * 4.5, 217) - 0.5) * 0.52;
                                    let fil = (1.0 - ((slope * 9.0 + warp * 5.2).sin()).abs()).clamp(0.0, 1.0);
                                    let l_reach = smoothstep(l_reach_max, 0.02, l_dist);
                                    v_branch = v_branch.max(fil.powf(sharp_main) * l_reach);
                                }
                                // Perilimbal bass capillaries flaring right around the dark iris edge.
                                let ir = ir2.sqrt();
                                let d_iris = (ir - iris_r) * iris_halo_inv;
                                if d_iris < 2.2 {
                                    let i_reach = (-(d_iris * d_iris)).exp() * (0.10 + 0.85 * bass);
                                    let i_slope = (iy / (ix.abs() + 0.22)) * ix.signum();
                                    let i_warp = (noise(ir * 9.0, i_slope * 4.5, 221) - 0.5) * 0.45;
                                    let i_fil = (1.0 - ((i_slope * 13.0 + i_warp * 6.5).sin()).abs()).clamp(0.0, 1.0);
                                    v_branch += i_fil.powf(sharp_main) * i_reach;
                                }
                                // Smooth natural pink/red corner tint (caruncle on far left + outer corner), zero hard edges!
                                let caruncle_tint = smoothstep(-0.74, -0.96, px) * 0.55;
                                let corner_flush = (smoothstep(-0.68, -0.92, px) + smoothstep(0.74, 0.95, px)) * (0.18 + 0.24 * bass);
                                let vein = (v_branch * (0.72 + 1.65 * bass) + corner_flush + caruncle_tint).clamp(0.0, 1.0);
                                let scl_out = (sclera * (1.0 - vein * (0.68 + 0.24 * bass))).clamp(0.0, 1.0);
                                out_anat = (scl_out, vein, 0.0);
                            }
                        } else {
                            // Organic upper & lower eyelid crease highlight (fast 1-octave noise, no geometric rings).
                            let d_up = y_top - py;
                            let brow_bias = smoothstep(0.82, 0.14, u);
                            let fold_w = 0.11 + 0.07 * brow_bias;
                            if d_up > 0.028 && d_up < 0.028 + fold_w {
                                let tex = noise(px * 9.5 + 0.8, py * 12.0 - 1.2, 223);
                                if tex > 0.34 {
                                    let prof = ((d_up - 0.028) / fold_w * PI).sin();
                                    let lum = (prof * arch.powf(0.45) * (0.28 + 0.72 * brow_bias) * ((tex - 0.22) * 1.25) * 0.90).clamp(0.0, 0.90);
                                    out_anat = (lum * 0.80, lum * 0.90, lum);
                                }
                            } else {
                                let d_dn = py - y_bot;
                                if (0.022..0.115).contains(&d_dn) {
                                    let tex = noise(px * 10.5 - 1.5, py * 12.0 + 0.6, 227);
                                    if tex > 0.36 {
                                        let prof = ((d_dn - 0.022) / 0.093 * PI).sin();
                                        let low_bias = smoothstep(0.80, 0.18, u);
                                        let lum = (prof * arch.powf(0.55) * (0.25 + 0.75 * low_bias) * tex * 0.76).clamp(0.0, 0.76);
                                        out_anat = (lum * 0.74, lum * 0.86, lum);
                                    }
                                }
                            }
                        }
                    }
                    row_buf[x] = out_anat;

                    // Corner VHS static mask cached once per cell in this row.
                    let socket_d = (px * 0.78).hypot(py * 1.02);
                    let outside_socket = smoothstep(0.76, 1.24, socket_d);
                    gl_buf[x] = if outside_socket > 0.02 && row_gate {
                        let qx = (px * 5.2).floor() as i32;
                        if hash(qx, yi, 271) < 0.70 {
                            let cluster = noise(px * 1.65 - 0.4, py * 2.5 + 0.6, 263) * 0.70
                                + noise(px * 3.8 + 1.2, py * 5.0, 265) * 0.30;
                            let bl_boost = smoothstep(0.05, -0.55, px) * smoothstep(-0.05, 0.48, py) * 0.24;
                            let r_boost = smoothstep(0.55, 0.98, px) * smoothstep(-0.35, 0.25, py) * 0.14;
                            let thresh = 0.51 - bl_boost - r_boost - outside_socket * 0.13 - bass * 0.07;
                            if cluster > thresh {
                                ((cluster - thresh) * 2.9).clamp(0.22, 0.95)
                            } else {
                                0.0
                            }
                        } else {
                            0.0
                        }
                    } else {
                        0.0
                    };
                }

                // Pass 2: compose pure 2-channel Red/Cyan cells via O(1) horizontal lookup!
                for x in 0..cols {
                    let xi = x as i32;
                    let (w_r, v_r, f_r) = row_buf[x.saturating_sub(ca_cells)];
                    let (w_c, _v_c, f_c) = row_buf[(x + ca_cells).min(cols - 1)];

                    let r_sig = (w_r * 0.98 + v_r * (0.92 + 0.38 * bass) + f_r * 0.30).clamp(0.0, 1.0);
                    let c_sig = (w_c * 0.96 + f_c * 0.14).clamp(0.0, 1.0);

                    let eye_r = (r_sig * red_ink.0 + c_sig * cyan_ink.0 * 0.25).clamp(0.0, 1.0);
                    let eye_g = (c_sig * cyan_ink.1 + r_sig * (if c.custom { red_ink.1 * 0.65 } else { 0.04 })).clamp(0.0, 1.0);
                    let eye_b = (c_sig * cyan_ink.2 + r_sig * (if c.custom { red_ink.2 * 0.65 } else { 0.04 })).clamp(0.0, 1.0);
                    let eye_peak = eye_r.max(eye_g).max(eye_b);

                    if eye_peak > 0.05 {
                        let dither = (hash(xi, yi, 251) - 0.5) * 0.11;
                        let lum_char = (r_sig.max(c_sig) * 0.94 + dither).clamp(0.04, 1.0);
                        let idx = ((lum_char * (RAMP.len() - 1) as f32).round() as usize).min(RAMP.len() - 1);
                        let fg = (eye_r, eye_g, eye_b);
                        let cell_bg = mix(base_bg, fg, 0.12 + 0.06 * bass);
                        out.push(cell(RAMP[idx], fg, cell_bg));
                        continue;
                    }

                    let gr = gl_buf[x.saturating_sub(ca_bg_cells)];
                    let gc = gl_buf[(x + ca_bg_cells).min(cols - 1)];
                    if gr > 0.05 || gc > 0.05 {
                        let fg = (
                            (gr * red_ink.0 * (0.90 + 0.25 * bass)).clamp(0.0, 1.0),
                            (gc * cyan_ink.1 * 0.88).clamp(0.0, 1.0),
                            (gc * cyan_ink.2 * 0.90).clamp(0.0, 1.0),
                        );
                        let ci = (hash(xi, yi, 277) * GLITCH_CHARS.len() as f32) as usize % GLITCH_CHARS.len();
                        let cell_bg = mix(base_bg, fg, 0.14);
                        out.push(cell(GLITCH_CHARS[ci], fg, cell_bg));
                        continue;
                    }

                    let px = (x as f32 - cx) * inv_rx + tear_shift;
                    let socket_d = (px * 0.78).hypot(py * 1.02);
                    if (0.55..1.18).contains(&socket_d) && hash(xi, yi, 259) < 0.45 {
                        let halo = (1.0 - ((socket_d - 0.82) / 0.36).abs()).clamp(0.0, 1.0)
                            * noise(px * 5.0, py * 6.5, 257);
                        if halo > 0.30 {
                            let dr = (halo * (0.22 + 0.15 * bass)).clamp(0.0, 0.40);
                            let fg = scale(red_ink, dr);
                            out.push(cell(':', fg, mix(base_bg, fg, 0.18)));
                            continue;
                        }
                    } else if socket_d > 1.05 && hash(xi, yi, 281) < 0.16 {
                        let dim_r = (0.12 + 0.09 * bass) * smoothstep(1.05, 1.30, socket_d);
                        out.push(cell(':', scale(red_ink, dim_r), mix(base_bg, scale(red_ink, 0.05), 0.6)));
                        continue;
                    }

                    out.push(cell(' ', base_bg, base_bg));
                }
            }
        });
    });
}

thread_local! {
    static CE_ROW: std::cell::RefCell<Vec<(f32, f32, f32, f32)>> = const { std::cell::RefCell::new(Vec::new()) };
    static CE_GLITCH: std::cell::RefCell<Vec<f32>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn crimson_eye_frame(cols: usize, rows: usize, c: &Ctx, out: &mut Vec<Cell>) {
    // Gothic 3D spherical crimson-black-white ASCII eye matching the reference video 1-in-1:
    // - Crisp bright white spherical sclera + rich blood-red branching capillaries
    // - Fiery radial-fibrous crimson iris + dark limbal ring + expanding pitch-black pupil on bass
    // - Clean white upper-left corneal catchlight + curved dark-gapped upper/lower eyelid creases
    // - Full 3D gaze tracking (`yaw`, `pitch` -> spherical iris foreshortening)
    // - Horizontal VHS glitch tears & cyan/crimson peripheral overdrive pulses on bass!
    const RAMP: &[char] = &[
        ' ', '.', ':', '-', '=', '+', '*', '%', 'W', 'M', '#', 'B', '8', 'S', '$',
    ];
    const GLITCH_CHARS: &[char] = &['W', '&', 'M', '%', '#', '8', '$', '='];
    let (w, h, t) = (cols.max(1) as f32, rows.max(1) as f32, c.t);
    let bass = c.bass.clamp(0.0, 1.0);
    let base_bg = bgo((0.008, 0.004, 0.006));

    // Wide dramatic almond eye spanning ~86% width, aspect-corrected (cells are ~1:2 w:h).
    let rx_cells = (w * 0.44).max(4.0);
    let ry_scale = (rx_cells * 0.50).max(2.0);
    let inv_rx = 1.0 / rx_cells;
    let inv_ry = 1.0 / ry_scale;
    let cx = w * 0.50;
    let cy = h * 0.50;

    // Occasional natural quick blink every 6.6s (wide open at t=3.2, 3.7, 4.1, 12.0).
    let bt = t.rem_euclid(6.6);
    let blink = if (5.92..6.14).contains(&bt) {
        let p = (bt - 5.92) / 0.22;
        1.0 - (p * PI).sin().powf(1.5) * 0.96
    } else {
        1.0
    };

    // Real mouse cursor tracking -> 3D yaw & pitch rotation across the whole eyeball!
    let mut gx = c.cursor_x * 0.34;
    let mut gy = c.cursor_y * 0.19;
    let g_lim = (gx / 0.36).hypot(gy / 0.21);
    if g_lim > 1.0 {
        gx /= g_lim;
        gy /= g_lim;
    }

    // Spherical foreshortening when gazing away from center (elliptical iris perspective!).
    let yaw_shrink = (1.0 - gx * gx * 0.52).clamp(0.76, 1.0);
    let pitch_shrink = (1.0 - gy * gy * 0.48).clamp(0.80, 1.0);
    let inv_ys = 1.0 / yaw_shrink;
    let inv_ps = 1.0 / pitch_shrink;

    // Iris radius ~0.41; Pupil dilates visibly on bass (`[OVERDRIVE]`)!
    let iris_r = 0.415 + 0.015 * bass;
    let limbal_in = iris_r - 0.055;
    let pupil_r = 0.165 + 0.095 * bass.powf(0.85);
    let iris_r2 = iris_r * iris_r;

    let g_tick = (t * 10.0) as u32;
    let t_row = (t * 2.2) as i32;

    let crimson_ink: Rgb = if c.custom { c.ink } else { (0.94, 0.09, 0.13) };
    let cyan_ink: Rgb = (0.14, 0.94, 0.95);

    // Subtle chromatic edge at idle (1 cell), widening on bass hits like the video's horizontal aberration!
    let ca_cells = ((0.012 + 0.036 * bass) * rx_cells).round().clamp(1.0, 9.0) as usize;
    let ca_bg_cells = ((0.020 + 0.042 * bass) * rx_cells).round().clamp(1.0, 11.0) as usize;

    let vein_sharp = 10.5 - 4.8 * bass;
    let m_reach_max = 0.68 + 0.42 * bass;
    let l_reach_max = 0.60 + 0.42 * bass;

    out.reserve(cols * rows);

    CE_ROW.with_borrow_mut(|row_buf| {
        CE_GLITCH.with_borrow_mut(|gl_buf| {
            // (white_sclera, crimson_iris_or_vein, dark_pupil_mask, catchlight)
            row_buf.resize(cols, (0.0, 0.0, 0.0, 0.0));
            gl_buf.resize(cols, 0.0);

            for y in 0..rows {
                let yi = y as i32;
                let band_id = yi / 2;
                let band_r = hash(band_id, 41, g_tick);
                // Crisp horizontal VHS tear slices cutting across eyeball rows on bass (exact match to video!).
                let tear_shift = if band_r < 0.03 + 0.22 * bass {
                    (hash(band_id, 53, g_tick) - 0.5) * (0.05 + 0.24 * bass)
                } else {
                    0.0
                };
                let py = (y as f32 - cy) * inv_ry;
                let row_gate = hash(yi, t_row, 419) < (0.68 + 0.28 * bass);

                for x in 0..cols {
                    let px = (x as f32 - cx) * inv_rx + tear_shift;
                    let mut scl_v = 0.0f32;
                    let mut crim_v = 0.0f32;
                    let mut pup_m = 0.0f32;
                    let mut glint_v = 0.0f32;

                    if (-1.04..=1.02).contains(&px) {
                        let u = ((px + 1.02) / 2.00).clamp(0.0, 1.0);
                        let arch = (u * PI).sin().max(0.0);
                        // Pointed left medial tear duct & sleek pointed right outer corner.
                        let duct_pinch = smoothstep(0.0, 0.14, u);
                        let y_top = -0.58 * arch.powf(0.68) * (0.28 + 0.72 * duct_pinch) * (1.03 - 0.08 * u) * blink;
                        let y_bot = 0.49 * arch.powf(0.76) * (0.26 + 0.74 * duct_pinch) * (0.90 + 0.16 * u) * blink;

                        if (-1.00..=0.98).contains(&px) && y_bot > y_top + 0.008 && py >= y_top && py <= y_bot {
                            // Eyelid lash-line shadow framing top & bottom aperture.
                            let top_lash_sh = smoothstep(0.0, 0.11, py - y_top);
                            let bot_rim_sh = smoothstep(0.0, 0.06, y_bot - py);
                            let lid_ao = (0.14 + 0.86 * top_lash_sh) * (0.38 + 0.62 * bot_rim_sh);

                            // 3D sphere normal & rotated gaze coordinates for iris/pupil.
                            let ix = (px - gx) * inv_ys;
                            let iy = (py - gy) * inv_ps;
                            let ir2 = ix * ix + iy * iy;

                            if ir2 < iris_r2 {
                                let ir = ir2.sqrt();
                                if ir < pupil_r {
                                    pup_m = 1.0;
                                    // Razor-sharp bright white catchlight sitting inside upper-left pupil/iris zone!
                                    let cx_gl = (ix + pupil_r * 0.34) / 0.044;
                                    let cy_gl = (iy + pupil_r * 0.34) / 0.028;
                                    let gd2 = cx_gl * cx_gl + cy_gl * cy_gl;
                                    if gd2 < 2.2 {
                                        glint_v = (-gd2 * 1.10).exp().clamp(0.0, 1.0);
                                    }
                                } else {
                                    // Deep fiery gothic crimson fibrous iris (pure crimson/black contrast + dark limbal ring):
                                    let ang = iy.atan2(ix);
                                    let rn = ((ir - pupil_r) / (limbal_in - pupil_r).max(0.04)).clamp(0.0, 1.0);
                                    let limbal = smoothstep(iris_r, limbal_in, ir);
                                    let inner_bevel = smoothstep(pupil_r, pupil_r + 0.022, ir);
                                    let (s1, c1) = (ang * 7.0).sin_cos();
                                    let (s2, c2) = (ang * 21.0).sin_cos();
                                    let f1 = 0.5 + 0.5 * noise(c1 * 3.8 + rn * 2.5, s1 * 3.8 + t * 0.14, 431);
                                    let f2 = 0.5 + 0.5 * (ang * 48.0 + noise(c2 * 4.2, s2 * 4.2, 433) * 4.5).sin();
                                    let collarette = (-((rn - 0.32) / 0.15).powi(2)).exp() * 0.28;
                                    let spokes = ((f1 * 0.62 + f2 * 0.38).powf(1.35) + collarette) * limbal * inner_bevel;

                                    let bot_light = 0.78 + 0.36 * (iy / iris_r).clamp(-0.6, 1.0);
                                    let fiber_base = 0.28 + 0.72 * spokes;
                                    let iris_crimson = (fiber_base * limbal * inner_bevel * bot_light * lid_ao * (1.18 + 0.38 * bass)).clamp(0.0, 1.0);

                                    let cx_gl = (ix + pupil_r * 0.44) / 0.050;
                                    let cy_gl = (iy + pupil_r * 0.44) / 0.032;
                                    let gd2 = cx_gl * cx_gl + cy_gl * cy_gl;
                                    glint_v = if gd2 < 1.8 { (-gd2 * 1.35).exp() * 0.90 } else { 0.0 };

                                    // Vivid ruby-crimson iris fibers, pure white catchlight!
                                    crim_v = iris_crimson;
                                    scl_v = ((spokes - 0.74).max(0.0) * 0.52 * lid_ao).max(glint_v);
                                }
                            } else {
                                // Crisp 3D white sclera with spherical falloff into corners & lids.
                                let ball_r2 = (px * 0.86) * (px * 0.86) + (py * 1.22) * (py * 1.22);
                                let sphere = (1.08 - ball_r2 * 0.52).clamp(0.22, 1.0);
                                let inner_fade = smoothstep(-1.00, -0.74, px);
                                let outer_fade = smoothstep(0.98, 0.70, px);
                                let iris_ao = smoothstep(iris_r, iris_r + 0.040, ir2.sqrt());
                                let tex = 0.89 + 0.15 * noise(px * 14.0, py * 14.0, 439);
                                let sclera = (sphere * lid_ao * (0.38 + 0.62 * inner_fade) * (0.42 + 0.58 * outer_fade) * (0.42 + 0.58 * iris_ao) * tex)
                                    .clamp(0.0, 1.0);

                                // Sharp 2-harmonic branching arterial capillaries from medial & lateral corners!
                                let mut vein = 0.0f32;
                                let mdx = (px + 0.96).max(0.02);
                                let m_dist = mdx.hypot(py - 0.01);
                                if m_dist < m_reach_max {
                                    let slope = (py - 0.01) / (mdx + 0.16);
                                    let warp = (noise(m_dist * 6.5, slope * 4.8 + 1.4, 443) - 0.5) * 0.58;
                                    let fil1 = (1.0 - ((slope * 10.5 + warp * 5.2).sin()).abs()).clamp(0.0, 1.0);
                                    let fil2 = (1.0 - ((slope * 21.0 - warp * 7.5 + m_dist * 4.0).sin()).abs()).clamp(0.0, 1.0);
                                    let mr = smoothstep(m_reach_max, 0.02, m_dist);
                                    vein = vein.max((fil1.powf(vein_sharp) + fil2.powf(vein_sharp + 3.0) * (0.45 + 0.55 * bass)) * mr);
                                }
                                let ldx = (0.96 - px).max(0.02);
                                let l_dist = ldx.hypot(py - 0.02);
                                if l_dist < l_reach_max {
                                    let slope = (py - 0.02) / (ldx + 0.16);
                                    let warp = (noise(l_dist * 6.5 + 2.7, slope * 4.8, 449) - 0.5) * 0.54;
                                    let fil1 = (1.0 - ((slope * 9.5 + warp * 5.2).sin()).abs()).clamp(0.0, 1.0);
                                    let fil2 = (1.0 - ((slope * 19.5 - warp * 7.5 + l_dist * 4.2).sin()).abs()).clamp(0.0, 1.0);
                                    let lr = smoothstep(l_reach_max, 0.02, l_dist);
                                    vein = vein.max((fil1.powf(vein_sharp) + fil2.powf(vein_sharp + 3.0) * (0.45 + 0.55 * bass)) * lr);
                                }
                                // Soft pink-red fleshy caruncle glow in far-left tear duct corner.
                                let caruncle = smoothstep(-0.72, -0.96, px) * 0.78;
                                let outer_flush = smoothstep(0.76, 0.96, px) * (0.34 + 0.28 * bass);
                                let vein_total = (vein * (0.95 + 1.65 * bass) + caruncle + outer_flush).clamp(0.0, 1.0);

                                crim_v = vein_total * lid_ao.sqrt();
                                scl_v = (sclera * (1.0 - vein_total * (0.86 + 0.12 * bass))).clamp(0.0, 1.0);
                            }
                        } else {
                            // Crisp silver-crimson upper eyelid brow ridge & lower lid crease (dark lash gap between!).
                            let d_up = y_top - py;
                            if (0.032..0.155).contains(&d_up) {
                                let prof = ((d_up - 0.032) / 0.123 * PI).sin();
                                let tex = 0.36 + 0.64 * noise(px * 9.5 + 0.8, py * 11.5 - 1.2, 457);
                                let arch_f = arch.powf(0.45);
                                let lum = (prof * arch_f * tex * 0.94).clamp(0.0, 0.94);
                                scl_v = lum * 0.86;
                                crim_v = lum * 0.56;
                            } else {
                                let d_dn = py - y_bot;
                                if (0.026..0.115).contains(&d_dn) {
                                    let prof = ((d_dn - 0.026) / 0.089 * PI).sin();
                                    let tex = 0.32 + 0.68 * noise(px * 10.5 - 1.5, py * 11.5 + 0.6, 461);
                                    let lum = (prof * arch.powf(0.55) * tex * 0.70).clamp(0.0, 0.70);
                                    scl_v = lum * 0.74;
                                    crim_v = lum * 0.62;
                                }
                            }
                        }
                    }

                    row_buf[x] = (scl_v, crim_v, pup_m, glint_v);

                    // Crisp peripheral glitch bursts (mostly crisp red & white ASCII static strips along edges).
                    let socket_d = (px * 0.76).hypot(py * 1.02);
                    let edge_mask = smoothstep(0.74, 1.15, socket_d);
                    gl_buf[x] = if edge_mask > 0.02 && row_gate {
                        let qx = (px * 4.4).floor() as i32;
                        if hash(qx, yi, 467) < 0.60 {
                            let band = noise(px * 1.8 - 0.3, py * 3.1 + 0.8, 471) * 0.68
                                + noise(px * 4.5 + 1.1, py * 6.0, 479) * 0.32;
                            let thresh = 0.56 - edge_mask * 0.15 - bass * 0.12;
                            if band > thresh {
                                ((band - thresh) * 3.2).clamp(0.24, 0.96)
                            } else {
                                0.0
                            }
                        } else {
                            0.0
                        }
                    } else {
                        0.0
                    };
                }

                // Pass 2: compose crisp crimson-black-white cells + subtle cyan/red aberration on edges!
                for x in 0..cols {
                    let xi = x as i32;
                    let (sw, cv, pm, gl) = row_buf[x];
                    let (sw_l, _cv_l, _, gl_l) = row_buf[x.saturating_sub(ca_cells)];
                    let (sw_r, _cv_r, _, gl_r) = row_buf[(x + ca_cells).min(cols - 1)];

                    if pm > 0.5 && gl < 0.08 && sw_l < 0.15 && sw_r < 0.15 {
                        out.push(cell(' ', base_bg, base_bg));
                        continue;
                    }

                    let peak = sw.max(cv).max(gl).max((sw_l - sw).abs() * 0.70).max((sw_r - sw).abs() * 0.70);
                    if peak > 0.055 {
                        let rim_r = (sw_l - sw).max(0.0) * 0.82;
                        let rim_c = (sw_r - sw).max(0.0) * 0.82;
                        let w_core = sw.max(gl).max(gl_l.max(gl_r) * 0.32);

                        let r = (w_core * 0.96 + cv * crimson_ink.0 + rim_r).clamp(0.0, 1.0);
                        let g = (w_core * 0.95 + cv * crimson_ink.1 * 0.38 + rim_c * cyan_ink.1).clamp(0.0, 1.0);
                        let b = (w_core * 0.97 + cv * crimson_ink.2 * 0.34 + rim_c * cyan_ink.2).clamp(0.0, 1.0);

                        let dither = (hash(xi, yi, 487) - 0.5) * 0.10;
                        let lum_c = (w_core.max(cv * 0.92).max(gl) + dither).clamp(0.04, 1.0);
                        let idx = ((lum_c * (RAMP.len() - 1) as f32).round() as usize).min(RAMP.len() - 1);
                        let fg = (r, g, b);
                        let cell_bg = mix(base_bg, fg, 0.10 + 0.05 * bass);
                        out.push(cell(RAMP[idx], fg, cell_bg));
                        continue;
                    }

                    let g_mid = gl_buf[x];
                    let g_l = gl_buf[x.saturating_sub(ca_bg_cells)];
                    let g_r = gl_buf[(x + ca_bg_cells).min(cols - 1)];
                    if g_mid > 0.05 || g_l > 0.05 || g_r > 0.05 {
                        let is_white_glitch = hash(xi / 4, yi, 491) > 0.64;
                        let fg = if is_white_glitch {
                            let v = g_mid.max(g_l * 0.55).max(g_r * 0.55).clamp(0.0, 1.0);
                            (
                                (v * 0.92 + g_l * 0.18).clamp(0.0, 1.0),
                                (v * 0.86 + g_r * cyan_ink.1 * 0.18).clamp(0.0, 1.0),
                                (v * 0.88 + g_r * cyan_ink.2 * 0.20).clamp(0.0, 1.0),
                            )
                        } else {
                            (
                                (g_l.max(g_mid) * crimson_ink.0 * (0.95 + 0.25 * bass)).clamp(0.0, 1.0),
                                (g_r * cyan_ink.1 * 0.42).clamp(0.0, 1.0),
                                (g_r * cyan_ink.2 * 0.48).clamp(0.0, 1.0),
                            )
                        };
                        let ci = (hash(xi, yi, 499) * GLITCH_CHARS.len() as f32) as usize % GLITCH_CHARS.len();
                        let cell_bg = mix(base_bg, fg, 0.11);
                        out.push(cell(GLITCH_CHARS[ci], fg, cell_bg));
                        continue;
                    }

                    out.push(cell(' ', base_bg, base_bg));
                }
            }
        });
    });
}

thread_local! {
    static FOG_PIX: std::cell::RefCell<Vec<Rgb>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn fogwalk(cols: usize, rows: usize, c: &Ctx, out: &mut Vec<Cell>) {
    // True native resolution matching every quality preset (Low/Medium/High/Ultra) just like all other wallpapers!
    let pw = cols.max(1);
    let ph = (rows * 2).max(2);
    let w = pw as f32;
    let h = ph as f32;
    let aspect = (w / h).max(0.5);
    let t = c.t;
    let horizon = 0.435f32;

    // Neutral cool-grey Silent Hill / PS1 palette; subtly tintable if user overrides color.
    let tint = |g: f32| -> Rgb {
        let g = g.clamp(0.0, 1.0);
        let base = (g * 0.985, g * 0.99, (g * 1.015).min(1.0));
        if c.custom {
            mix(base, (c.ink.0 * g, c.ink.1 * g, c.ink.2 * g), 0.32)
        } else {
            base
        }
    };
    let fog_lum = 0.715f32;
    let fog_col = tint(fog_lum);

    FOG_PIX.with_borrow_mut(|pix| {
        pix.resize(pw * ph, fog_col);

        // Zero-slip walking kinematics with natural stride depth (z_front=1.03 -> z_back=0.91, dz=0.12)
        // so boots keep rigid anatomical length without rubber stretching while locking 1:1 to the dirt!
        let cycle_sec = 1.20f32;
        let z_front = 1.03f32;
        let z_back = 0.91f32;
        let stance_frac = 0.55f32;
        let walk_speed = (z_front - z_back) / (stance_frac * cycle_sec);
        let walk_z = t * walk_speed;

        // 1. Overcast stratus sky, soft darker misty hills, horizon shack, and fine PS1 grey field.
        for py in 0..ph {
            let v = (py as f32 + 0.5) / h;
            let row_off = py * pw;
            if v < horizon {
                let sky_k = (v / horizon).clamp(0.0, 1.0);
                for px in 0..pw {
                    let x_norm = (px as f32 + 0.5) / w;
                    let u = (x_norm - 0.5) * 2.0 * aspect;
                    let u_norm = u / aspect;

                    // Overcast stratus clouds (fast 2-layer noise so High/Ultra stay silky fast).
                    let c1 = noise(u * 0.75 - v * 1.25 + t * 0.008, v * 4.2, 301);
                    let c2 = noise(u * 2.1 + v * 2.4 - t * 0.005, v * 8.5, 303);
                    let clouds = (c1 - 0.5) * 0.085 + (c2 - 0.5) * 0.032;
                    let right_storm = smoothstep(-0.35, 0.95, u_norm) * (1.0 - sky_k * 0.65) * 0.14;
                    let top_vig = (1.0 - sky_k).powi(2) * 0.08;
                    let mut g = 0.53 + 0.19 * sky_k.powf(1.25) - right_storm - top_vig + clouds;

                    // Soft distant mountain ridge: slightly darker than sky at crest, dissolving into fog.
                    let left_mtn = (-((u_norm + 0.76) / 0.46).powi(2)).exp() * 0.115;
                    let mid_hill = (-((u_norm + 0.28) / 0.30).powi(2)).exp() * 0.072;
                    let right_ridge = smoothstep(-0.05, 0.90, u_norm) * 0.036;
                    let ridge_noise = (noise(u * 2.4 + 4.0, 1.5, 307) - 0.5) * 0.016;
                    let hill_h = (0.018 + left_mtn + mid_hill + right_ridge + ridge_noise).max(0.012);
                    let hill_top = horizon - hill_h;
                    if v >= hill_top {
                        let edge_soft = smoothstep(hill_top, hill_top + 0.018, v);
                        let mist_down = smoothstep(hill_top, horizon, v);
                        let crest_g = (g - 0.048).max(0.46);
                        let hill_g = crest_g + (fog_lum - crest_g) * mist_down.powf(0.85);
                        g += (hill_g - g) * edge_soft;
                    }

                    // Faint misty rectangular cabin / shack near horizon center (just left of utility pole).
                    if (-0.005..0.068).contains(&u_norm) && (horizon - 0.044..horizon - 0.005).contains(&v) {
                        g = g * 0.88 + 0.54 * 0.12;
                        if (0.036..0.052).contains(&u_norm) && (horizon - 0.029..horizon - 0.019).contains(&v) {
                            g = 0.79;
                        }
                    }

                    // Soft horizon mist veil blending sky seamlessly into distant ground.
                    let mist_band = smoothstep(horizon - 0.042, horizon, v);
                    g += (fog_lum - g) * mist_band * 0.76;
                    pix[row_off + px] = tint(g);
                }
            } else {
                let dv = (v - horizon + 0.011).max(0.011);
                let z = 0.42 / dv;
                let fog = (1.0 - (-z * 0.165).exp()).clamp(0.0, 1.0);
                let wz = z + walk_z;
                let tex_z = (wz * 10.5).floor() as i32;
                let stone_cell_z = (wz * 1.55).floor() as i32;
                for px in 0..pw {
                    let u = ((px as f32 + 0.5) / w - 0.5) * 2.0 * aspect;
                    let wx = u * z * 1.35;
                    let tex_x = (wx * 10.5).floor() as i32;
                    let ps1_texel = (hash(tex_x, tex_z, 311) - 0.5) * 0.055;
                    let soil_streaks = (noise(wx * 1.9, wz * 1.15, 313) - 0.5) * 0.130;
                    let fine_soil = (noise(wx * 4.8, wz * 3.6, 315) - 0.5) * 0.060;

                    let path_center = wx + 0.16;
                    let rut1 = (-((path_center + 0.18) / 0.14).powi(2)).exp();
                    let rut2 = (-((path_center - 0.18) / 0.14).powi(2)).exp();
                    let path_wear = (rut1 + rut2) * 0.038 - smoothstep(0.65, 0.0, path_center.abs()) * 0.025;

                    let stone_cell_x = (wx * 1.55).floor() as i32;
                    let mut pebble = 0.0;
                    if hash(stone_cell_x, stone_cell_z, 317) > 0.85 {
                        let sx_c = (stone_cell_x as f32 + 0.25 + 0.5 * hash(stone_cell_x, stone_cell_z, 319)) / 1.55;
                        let sz_c = (stone_cell_z as f32 + 0.25 + 0.5 * hash(stone_cell_x, stone_cell_z, 323)) / 1.55;
                        let sd = ((wx - sx_c) / 0.095).hypot((wz - sz_c) / 0.095);
                        if sd < 1.0 {
                            pebble = (1.0 - sd * sd * 0.65) * 0.14;
                        }
                    }

                    let edge_vig = (1.0 - (u / aspect).powi(2) * 0.22).clamp(0.72, 1.0);
                    let ground_g = (0.395 + ps1_texel + soil_streaks + fine_soil + path_wear + pebble) * edge_vig;
                    let g = ground_g + (fog_lum - ground_g) * fog;
                    pix[row_off + px] = tint(g);
                }
            }
        }

        let blend_px = |pix: &mut [Rgb], ix: i32, iy: i32, col_rgb: Rgb, a: f32| {
            if ix >= 0 && iy >= 0 && (ix as usize) < pw && (iy as usize) < ph {
                let idx = iy as usize * pw + ix as usize;
                pix[idx] = mix(pix[idx], col_rgb, a.clamp(0.0, 1.0));
            }
        };

        let proj = |wx: f32, wy: f32, z: f32| -> (f32, f32) {
            let inv_z = 1.0 / z.max(0.08);
            let u = wx * inv_z / 1.35;
            let v = horizon + (0.42 - wy * 0.42) * inv_z - 0.011;
            let sx = (u / (2.0 * aspect) + 0.5) * w;
            let sy = v * h;
            (sx, sy)
        };

        // Clipped anti-aliased line drawer so off-screen endpoints (poles/fences exiting right edge)
        // never lose resolution or vanish early inside the viewport!
        let draw_line = |pix: &mut [Rgb], x0: f32, y0: f32, x1: f32, y1: f32, half_w: f32, col_rgb: Rgb, alpha: f32| {
            let margin = half_w + 2.0;
            let (mut t0, mut t1) = (0.0f32, 1.0f32);
            let dx_l = x1 - x0;
            let dy_l = y1 - y0;
            let clips = [
                (-dx_l, x0 + margin),
                (dx_l, w + margin - x0),
                (-dy_l, y0 + margin),
                (dy_l, h + margin - y0),
            ];
            for (p, q) in clips {
                if p.abs() < 1e-6 {
                    if q < 0.0 {
                        return;
                    }
                } else {
                    let r = q / p;
                    if p < 0.0 {
                        if r > t1 {
                            return;
                        }
                        if r > t0 {
                            t0 = r;
                        }
                    } else {
                        if r < t0 {
                            return;
                        }
                        if r < t1 {
                            t1 = r;
                        }
                    }
                }
            }
            let ax0 = x0 + dx_l * t0;
            let ay0 = y0 + dy_l * t0;
            let ax1 = x0 + dx_l * t1;
            let ay1 = y0 + dy_l * t1;
            let steps = ((ax1 - ax0).hypot(ay1 - ay0).ceil() as i32).clamp(1, 240);
            let r = half_w.ceil() as i32;
            for s in 0..=steps {
                let k = s as f32 / steps as f32;
                let cx = ax0 + (ax1 - ax0) * k;
                let cy = ay0 + (ay1 - ay0) * k;
                let bx = cx.round() as i32;
                let by = cy.round() as i32;
                for dy in -r..=r {
                    for dx in -r..=r {
                        let d = ((bx + dx) as f32 - cx).hypot((by + dy) as f32 - cy);
                        let cov = (half_w + 0.50 - d).clamp(0.0, 1.0);
                        if cov > 0.01 {
                            blend_px(pix, bx + dx, by + dy, col_rgb, alpha * cov);
                        }
                    }
                }
            }
        };

        // 2. Distant crooked poles / dead trees faintly visible on far right & left horizon.
        for &(dx_w, dz_w, dh_w) in &[(-3.2f32, 14.5f32, 1.3f32), (5.2, 12.0, 1.55), (8.6, 13.5, 1.65)] {
            let (bx, by) = proj(dx_w, 0.0, dz_w);
            let (tx, ty) = proj(dx_w + 0.12, dh_w, dz_w);
            draw_line(pix, bx, by, tx, ty, 0.38, tint(0.58), 0.55);
            let (c1x, c1y) = proj(dx_w - 0.12, dh_w * 0.82, dz_w);
            let (c2x, c2y) = proj(dx_w + 0.22, dh_w * 0.90, dz_w);
            draw_line(pix, c1x, c1y, c2x, c2y, 0.35, tint(0.59), 0.48);
        }

        // 3. Weathered wooden fence posts + low broken planks along the right side (wx = 3.25).
        // Continues all the way until fully past the right screen edge — NEVER pops out mid-frame!
        let fence_step = 1.05f32;
        let fence_off = walk_z.rem_euclid(fence_step);
        let fence_wx = 3.25f32;
        let mut prev_post_z: Option<f32> = None;
        for k in (0..22).rev() {
            let pid = ((walk_z / fence_step).floor() as i32) + k;
            let z = 0.25 + k as f32 * fence_step - fence_off;
            if !(0.22..=20.5).contains(&z) {
                continue;
            }
            let fog = (1.0 - (-z * 0.15).exp()).clamp(0.0, 1.0);
            let tilt = (hash(pid, 2, 329) - 0.5) * 0.11;
            let post_h = 0.44 + 0.10 * hash(pid, 3, 331);
            let col_f = mix(tint(0.20), fog_col, fog * 0.84);
            let a_f = (1.0 - fog * 0.65).clamp(0.0, 1.0);
            let (bx, by) = proj(fence_wx, 0.0, z);
            let (tx, ty) = proj(fence_wx + tilt, post_h, z);
            let rad = (1.35 / z).clamp(0.40, 2.2);

            // Draw plank connecting previous farther post to this post (even if this post just passed the right edge!).
            if let Some(z_prev) = prev_post_z {
                if z < 8.5 && hash(pid, 7, 337) > 0.30 {
                    let (p0x, p0y) = proj(fence_wx, 0.16, z_prev);
                    let (p1x, p1y) = proj(fence_wx, 0.17, z);
                    draw_line(pix, p0x, p0y, p1x, p1y, (rad * 1.35).clamp(0.42, 2.3), col_f, a_f * 0.92);
                }
            }
            if bx <= w + 16.0 {
                draw_line(pix, bx, by, tx, ty, rad, col_f, a_f);
            }
            prev_post_z = Some(z);
        }

        // 4. Tall wooden utility poles + T-crossbar + diagonal guy-wire + overhead catenary powerline!
        // Poles stay 100% solid until they naturally exit past the right screen edge (z ≈ 0.70 on 16:9).
        let pole_step = 11.2f32;
        let pole_off = (walk_z + 3.4).rem_euclid(pole_step);
        let pole_wx = 1.68f32;
        let pole_h = 4.65f32;
        let arm_y = pole_h - 0.22;
        let arm_hw = 0.44f32;
        let mut prev_wire_anchor: Option<(f32, f32, f32)> = None;

        for k in (0..4).rev() {
            let z = 0.20 + k as f32 * pole_step - pole_off;
            if z < 0.26 {
                // Closest wire sweeps smoothly from nearest visible pole up off the top-right screen edge!
                if let Some((wx0, wy0, z0)) = prev_wire_anchor {
                    let (edge_x, edge_y) = (w * 0.725, -h * 0.03);
                    let w_fog = (1.0 - (-z0 * 0.095).exp()).clamp(0.0, 1.0);
                    let wire_c = mix(tint(0.18), fog_col, w_fog * 0.62);
                    let segs = 18;
                    let mut lx = wx0;
                    let mut ly = wy0;
                    for si in 1..=segs {
                        let u = si as f32 / segs as f32;
                        let sag = 4.0 * u * (1.0 - u) * (h * 0.048);
                        let nx = wx0 + (edge_x - wx0) * u;
                        let ny = wy0 + (edge_y - wy0) * u + sag;
                        draw_line(pix, lx, ly, nx, ny, 0.44, wire_c, 0.90);
                        lx = nx;
                        ly = ny;
                    }
                }
                continue;
            }

            let fog = (1.0 - (-z * 0.105).exp()).clamp(0.0, 1.0);
            let pole_col = mix(tint(0.20), fog_col, fog * 0.78);
            let wire_col = mix(tint(0.19), fog_col, fog * 0.80);
            let alpha_p = (1.0 - fog * 0.50).clamp(0.0, 1.0);

            let (bx, by) = proj(pole_wx, 0.0, z);
            let (tx, ty) = proj(pole_wx - 0.05, pole_h, z);
            let (clx, cly) = proj(pole_wx - 0.05 - arm_hw, arm_y, z);
            let (crx, cry) = proj(pole_wx - 0.05 + arm_hw, arm_y, z);
            let rad = (2.8 / z).clamp(0.42, 2.4);

            // Catenary powerline connecting farther pole to this pole's right crossbar tip
            // (drawn even after this pole exits past the right edge so the overhead wire glides smoothly off-screen!).
            if let Some((px0, py0, z0)) = prev_wire_anchor {
                let z_mid = (z + z0) * 0.5;
                let wf = (1.0 - (-z_mid * 0.115).exp()).clamp(0.0, 1.0);
                let wc = mix(tint(0.19), fog_col, wf * 0.84);
                let segs = 16;
                let mut lx = px0;
                let mut ly = py0;
                for si in 1..=segs {
                    let u = si as f32 / segs as f32;
                    let sag_w = 4.0 * u * (1.0 - u) * 0.55;
                    let wz_i = z0 + (z - z0) * u;
                    let (nx, ny) = proj(pole_wx - 0.05 + arm_hw * 0.88, arm_y - sag_w, wz_i);
                    draw_line(pix, lx, ly, nx, ny, 0.42, wc, (1.0 - wf * 0.70).clamp(0.0, 1.0));
                    lx = nx;
                    ly = ny;
                }
            }

            if bx <= w + 24.0 {
                draw_line(pix, bx, by, tx, ty, rad, pole_col, alpha_p);
                draw_line(pix, clx, cly, crx, cry, (rad * 0.70).max(0.40), pole_col, alpha_p);
                let (gx0, gy0) = proj(pole_wx - 0.22, arm_y - 0.06, z);
                let (gx1, gy1) = proj(pole_wx - 0.66, 0.0, z);
                draw_line(pix, gx0, gy0, gx1, gy1, 0.38, wire_col, alpha_p * 0.80);
            }
            prev_wire_anchor = Some((crx, cry, z));
        }

        // Helper for tapered limbs & pointed grass blades.
        let draw_tapered = |pix: &mut [Rgb], x0: f32, y0: f32, x1: f32, y1: f32, r0: f32, r1: f32, c_in: Rgb, c_edge: Rgb, alpha: f32| {
            let pad = r0.max(r1) + 1.2;
            let min_x = (x0.min(x1) - pad).floor().max(0.0) as i32;
            let max_x = (x0.max(x1) + pad).ceil().min(w - 1.0) as i32;
            let min_y = (y0.min(y1) - pad).floor().max(0.0) as i32;
            let max_y = (y0.max(y1) + pad).ceil().min(h - 1.0) as i32;
            let dx = x1 - x0;
            let dy = y1 - y0;
            let len2 = (dx * dx + dy * dy).max(1e-5);
            for iy in min_y..=max_y {
                for ix in min_x..=max_x {
                    let px_f = ix as f32 + 0.5;
                    let py_f = iy as f32 + 0.5;
                    let k = (((px_f - x0) * dx + (py_f - y0) * dy) / len2).clamp(0.0, 1.0);
                    let cx_p = x0 + dx * k;
                    let cy_p = y0 + dy * k;
                    let rad = r0 + (r1 - r0) * k;
                    let dist = (px_f - cx_p).hypot(py_f - cy_p);
                    let cov = (rad + 0.45 - dist).clamp(0.0, 1.0);
                    if cov > 0.01 {
                        let edge = smoothstep(rad * 0.38, rad, dist);
                        let c_px = mix(c_in, c_edge, edge * 0.65);
                        blend_px(pix, ix, iy, c_px, cov * alpha);
                    }
                }
            }
        };

        // 5. Pointed 3D PS1 grass tufts scrolling completely past the bottom edge (z_min = 0.30).
        let z_period = 18.0f32;
        let mut tufts: [(f32, i32); 132] = [(0.0, 0); 132];
        for gi in 0..132i32 {
            let z0 = hash(gi, 2, 347) * z_period;
            let z = (z0 - walk_z).rem_euclid(z_period) + 0.30;
            tufts[gi as usize] = (z, gi);
        }
        tufts.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));

        for &(z, gi) in &tufts {
            if z > 16.8 {
                continue;
            }
            let side = if gi % 2 == 0 { -1.0 } else { 1.0 };
            let lane = 0.30 + hash(gi, 1, 349).powf(1.18) * 3.85;
            let wx = -0.16 + side * lane;
            let (gx, gy) = proj(wx, 0.0, z);
            let bh = (0.24 + 0.22 * hash(gi, 3, 353)) * (h * 0.26) / z;
            if gx < -14.0 || gx > w + 14.0 || gy < horizon * h || gy - bh > h + 4.0 {
                continue;
            }
            let fog = (1.0 - (-z * 0.165).exp()).clamp(0.0, 1.0);
            let a = (1.0 - fog * 0.80).clamp(0.0, 1.0);
            let dark_blade = mix(tint(0.18), fog_col, fog * 0.88);
            let mid_blade = mix(tint(0.39 + 0.07 * hash(gi, 4, 359)), fog_col, fog * 0.88);
            let base_r = (0.95 / z).clamp(0.34, 1.25);

            draw_line(pix, gx - base_r * 1.4, gy, gx + base_r * 1.4, gy, base_r * 0.65, dark_blade, a * 0.70);

            let n_blades = 4 + (gi % 2);
            for b in 0..n_blades {
                let u_b = (b as f32 / (n_blades - 1) as f32) - 0.5;
                let spread = u_b * 1.15 + (hash(gi, b + 10, 367) - 0.5) * 0.22;
                let tip_x = gx + spread * bh * 0.82;
                let tip_y = gy - bh * (0.65 + 0.38 * hash(gi, b + 20, 373));
                let (c_in, c_ed) = if (b + gi) % 2 == 0 {
                    (dark_blade, dark_blade)
                } else {
                    (mid_blade, dark_blade)
                };
                draw_tapered(pix, gx + u_b * base_r * 0.7, gy, tip_x, tip_y, base_r, 0.25, c_in, c_ed, a);
            }
        }

        // 6. Foreground walking girl ("типуха") — true zero-slip stance/swing gait locked 1:1 to ground!
        let cycle = (t / cycle_sec).fract();
        let ph_walk = cycle * 2.0 * PI;
        // Subtle natural vertical walk rhythm; minimal lateral sway so head & torso stay steady.
        let bob = -((ph_walk * 2.0 - 0.4).sin()) * 0.0040;
        let sway = (ph_walk - 0.2).sin() * 0.0010;
        let step_l = ph_walk.sin();
        let step_r = -step_l;

        // Evaluate (z_foot, wy_lift, knee_bend, heel_roll) for a calm, natural walk cycle in [0..1).
        // - Stance [0..stance_frac]: planted boot tracks ground at exact walk_speed (zero sliding).
        // - Swing  [stance_frac..1]: boot lifts gently (~8cm), knee flexes softly, stride moves forward naturally.
        let foot_state = |p: f32| -> (f32, f32, f32, f32) {
            if p < stance_frac {
                let u = p / stance_frac;
                let z_f = z_front - (z_front - z_back) * u;
                let cushion = (-((u - 0.20) / 0.16).powi(2)).exp() * 0.10;
                let toe_off = smoothstep(0.75, 1.0, u);
                let knee_bend = (cushion + toe_off * 0.18).clamp(0.0, 0.6);
                let heel_roll = toe_off * 0.28;
                let lift_wy = toe_off * 0.012;
                (z_f, lift_wy, knee_bend, heel_roll)
            } else {
                let u = (p - stance_frac) / (1.0 - stance_frac);
                let s = smoothstep(0.0, 1.0, u);
                let z_f = z_back + (z_front - z_back) * s;
                let flex_arc = (u * PI).sin().max(0.0);
                let knee_bend = (0.14 * (1.0 - u) + flex_arc * 0.28).clamp(0.0, 0.42);
                let lift_wy = flex_arc * 0.036;
                let heel_roll = (0.20 * (1.0 - smoothstep(0.0, 0.35, u)) + flex_arc * 0.35).clamp(0.0, 0.50);
                (z_f, lift_wy, knee_bend, heel_roll)
            }
        };

        let left_f = foot_state(cycle);
        let right_f = foot_state((cycle + 0.5).fract());

        let cx_n = 0.432 + sway;
        // Ground contact reference at mid-stance z = (z_front + z_back) * 0.5 = 0.97 -> v ≈ 0.857.
        let z_mid = (z_front + z_back) * 0.5;
        let feet_y = horizon + 0.42 / z_mid - 0.011;
        let fig_h = 0.440;
        let to_px = |nx: f32, ny: f32| -> (f32, f32) { (nx * w, ny * h) };
        let sc = h * fig_h;

        // Long soft cast shadow trailing from beneath her boots toward bottom-center-right.
        let (fcx, fcy) = to_px(cx_n, feet_y - 0.006);
        let sh_end_y = h + 2.0;
        for iy in (fcy.floor() as i32)..(sh_end_y as i32) {
            let py_f = iy as f32 + 0.5;
            let k = ((py_f - fcy) / (h - fcy).max(1.0)).clamp(0.0, 1.0);
            let scx = fcx + k * sc * 0.095;
            let sh_hw = sc * (0.078 + 0.064 * k);
            let a_row = (0.46 * (1.0 - k * 0.36)).clamp(0.0, 0.46);
            let x0_i = (scx - sh_hw - 1.0).floor() as i32;
            let x1_i = (scx + sh_hw + 1.0).ceil() as i32;
            for ix in x0_i..=x1_i {
                let d = ((ix as f32 + 0.5 - scx) / sh_hw).abs();
                if d < 1.0 {
                    let a = (1.0 - d * d) * a_row;
                    blend_px(pix, ix, iy, tint(0.15), a);
                }
            }
        }

        // Key vertical landmarks along the figure:
        let head_top = feet_y - fig_h + bob;
        let neck_y = head_top + fig_h * 0.155;
        let sh_y = head_top + fig_h * 0.195;
        let waist_y = head_top + fig_h * 0.345;
        let skirt_y = head_top + fig_h * 0.515;
        let knee_base_y = head_top + fig_h * 0.720;

        let hip_off = sc * 0.052 / w;
        let sh_off = sc * 0.080 / w;

        // Organic 3D-shaded limb helper with anatomical curve bulge, cylindrical overcast shading & subtle fabric/leather grain.
        let draw_limb = |pix: &mut [Rgb], x0: f32, y0: f32, x1: f32, y1: f32, r0: f32, r1: f32, bulge: f32, c_lit: Rgb, c_sh: Rgb, tex_amp: f32, sheen: f32| {
            let max_r = r0.max(r1) + bulge.max(0.0);
            let pad = max_r + 1.5;
            let min_x = (x0.min(x1) - pad).floor().max(0.0) as i32;
            let max_x = (x0.max(x1) + pad).ceil().min(w - 1.0) as i32;
            let min_y = (y0.min(y1) - pad).floor().max(0.0) as i32;
            let max_y = (y0.max(y1) + pad).ceil().min(h - 1.0) as i32;
            let dx = x1 - x0;
            let dy = y1 - y0;
            let len2 = (dx * dx + dy * dy).max(1e-5);
            for iy in min_y..=max_y {
                for ix in min_x..=max_x {
                    let px_f = ix as f32 + 0.5;
                    let py_f = iy as f32 + 0.5;
                    let k = (((px_f - x0) * dx + (py_f - y0) * dy) / len2).clamp(0.0, 1.0);
                    let cx_p = x0 + dx * k;
                    let cy_p = y0 + dy * k;
                    let rad = (r0 + (r1 - r0) * k + bulge * (k * PI).sin()).max(0.5);
                    let dist = (px_f - cx_p).hypot(py_f - cy_p);
                    let cov = (rad + 0.45 - dist).clamp(0.0, 1.0);
                    if cov > 0.01 {
                        // Cylindrical overcast light from upper-left + soft misty rim + fabric/leather texture.
                        let nx = ((px_f - cx_p) / rad).clamp(-1.0, 1.0);
                        let nz = (1.0 - nx * nx).max(0.0).sqrt();
                        let lit = (0.28 + 0.52 * nz - 0.24 * nx).clamp(0.0, 1.0);
                        let spec = if sheen > 0.0 {
                            (-((nx + 0.26) / 0.28).powi(2)).exp() * sheen
                        } else {
                            0.0
                        };
                        let grain = (noise(px_f * 0.55, py_f * 0.55, 389) - 0.5) * tex_amp;
                        let mut c_px = mix(c_sh, c_lit, (lit + grain).clamp(0.0, 1.0));
                        if spec > 0.005 {
                            c_px = mix(c_px, tint(0.42), spec.min(0.45));
                        }
                        blend_px(pix, ix, iy, c_px, cov);
                    }
                }
            }
        };

        // Legs drawn back-to-front by real world depth z_foot with subtle, natural knee flexion!
        let legs = [(-1.0f32, left_f), (1.0f32, right_f)];
        let order = if left_f.0 > right_f.0 { [0, 1] } else { [1, 0] };
        for li in order {
            let (side, (z_f, lift_wy, knee_bend, heel_roll)) = legs[li];
            let persp = (z_mid / z_f).clamp(0.88, 1.12);
            let _foot_v_ground = horizon + 0.42 / z_f - 0.011;
            let foot_v = horizon + (0.42 - lift_wy * 0.42) / z_f - 0.011;
            let shade = (0.86 + 0.16 * (1.0 - (z_f - z_back) / (z_front - z_back))).clamp(0.82, 1.04);
            let leg_light = tint(0.710 * shade);
            let leg_shadow = tint(0.455 * shade);
            let boot_lit = tint(0.155 * shade);
            let boot_dark = tint(0.055 * shade);

            // Rigid anatomical thigh/shin proportions: knee tracks midpoint of hip-to-foot smoothly
            // so boots never stretch/compress like rubber or appear reverse-bent!
            let hip_x_n = cx_n + side * hip_off;
            let foot_x_n = cx_n + side * (hip_off * 0.72);
            let knee_x_n = hip_x_n * 0.45 + foot_x_n * 0.55;
            let knee_v = knee_base_y + (foot_v - feet_y) * 0.52;

            let (hx, hy) = to_px(hip_x_n, skirt_y - 0.014);
            let (kx, ky) = to_px(knee_x_n, knee_v);
            let (ax, ay) = to_px(foot_x_n, foot_v - fig_h * 0.034 * persp);
            let (bx, by) = to_px(foot_x_n, foot_v);
            let _ = knee_bend;

            // Curved thigh with soft 3D tights shading.
            draw_limb(pix, hx, hy, kx, ky, sc * 0.040 * persp, sc * 0.028 * persp, sc * 0.004 * persp, leg_light, leg_shadow, 0.09, 0.0);
            // Soft skirt hem shadow cast across upper thigh.
            draw_line(pix, hx - sc * 0.035, hy + sc * 0.016, hx + sc * 0.035, hy + sc * 0.016, sc * 0.014, tint(0.28), 0.32);
            // Shaped knee-high leather boot with natural calf curve & matte leather sheen.
            draw_limb(pix, kx, ky - 0.4, ax, ay, sc * 0.029 * persp, sc * 0.021 * persp, sc * 0.004 * persp, boot_lit, boot_dark, 0.14, 0.22);
            // Subtle leather boot cuff rim right below knee.
            draw_line(pix, kx - sc * 0.025 * persp, ky, kx + sc * 0.025 * persp, ky, sc * 0.007 * persp, tint(0.19 * shade), 0.60);
            // Clean rounded boot heel & sole.
            let sole_c = mix(boot_dark, tint(0.038), heel_roll);
            draw_limb(pix, ax, ay, bx, by, sc * 0.021 * persp, sc * 0.026 * persp, sc * 0.003 * persp, boot_lit, sole_c, 0.10, 0.12);
        }

        // Calm, relaxed arms hanging naturally along the sides with rounded 3D wool sleeves & fabric grain.
        let coat_lit = tint(0.178);
        let coat_dark = tint(0.064);
        for (side, arm_st) in [(-1.0f32, step_r), (1.0f32, step_l)] {
            let (sx0, sy0) = to_px(cx_n + side * (sh_off * 0.94), sh_y + fig_h * 0.018);
            let elbow_x = cx_n + side * (sh_off * 1.24) + side * arm_st * 0.0012;
            let cuff_x = cx_n + side * (sh_off * 1.28) + side * arm_st * 0.0022;
            let elbow_y = head_top + fig_h * 0.345 - arm_st * 0.005 * fig_h;
            let cuff_y = head_top + fig_h * 0.482 - arm_st * 0.011 * fig_h;
            let (ex, ey) = to_px(elbow_x, elbow_y);
            let (cx_c, cy_c) = to_px(cuff_x, cuff_y);
            let (hx_h, hy_h) = to_px(cuff_x - side * 0.001, cuff_y + fig_h * 0.028);

            // Subtle pale hand peeking below cuff.
            let h_shade = 0.92 - arm_st * 0.08;
            draw_limb(pix, cx_c, cy_c + 0.3, hx_h, hy_h, sc * 0.012, sc * 0.009, sc * 0.002, tint(0.66 * h_shade), tint(0.44 * h_shade), 0.08, 0.0);
            // Organic rounded upper sleeve & forearm with subtle wool texture & elbow crease.
            draw_limb(pix, sx0, sy0, ex, ey, sc * 0.026, sc * 0.021, sc * 0.004, coat_lit, coat_dark, 0.22, 0.05);
            draw_limb(pix, ex, ey, cx_c, cy_c, sc * 0.021, sc * 0.019, sc * 0.003, coat_lit, coat_dark, 0.22, 0.05);
        }

        // Cinched black wool coat / pleated mini-dress with sloped shoulders, belt, soft pleats & fabric grain!
        let (tcx, sh_py) = to_px(cx_n, sh_y);
        let (_, wa_py) = to_px(cx_n, waist_y);
        let (_, sk_py) = to_px(cx_n, skirt_y);
        let top_i = (sh_py - sc * 0.026).floor() as i32;
        let bot_i = (sk_py + sc * 0.032).ceil() as i32;
        for iy in top_i..=bot_i {
            let py_f = iy as f32 + 0.5;
            let half_w = if py_f < wa_py {
                let u = ((py_f - sh_py) / (wa_py - sh_py).max(1.0)).clamp(0.0, 1.0);
                let curve = smoothstep(0.0, 1.0, u);
                sc * (0.090 * (1.0 - curve) + 0.055 * curve)
            } else {
                let u = ((py_f - wa_py) / (sk_py - wa_py).max(1.0)).clamp(0.0, 1.0);
                // Natural softly flared skirt silhouette (curved bell, not straight trapezoid).
                sc * (0.055 + 0.055 * smoothstep(0.0, 1.0, u).powf(0.82))
            };
            let x_min = (tcx - half_w - 2.0).floor() as i32;
            let x_max = (tcx + half_w + 2.0).ceil() as i32;
            for ix in x_min..=x_max {
                let dx_s = ix as f32 + 0.5 - tcx;
                let dx = dx_s.abs();
                let nx = (dx_s / half_w.max(1.0)).clamp(-1.0, 1.0);
                // Anatomically sloped rounded shoulders (no flat horizontal box top!).
                let shoulder_drop = nx * nx * sc * 0.038;
                // Soft wavy pleated skirt hem (no ruler-straight box bottom!).
                let pleat_phase = dx_s / (sc * 0.021);
                let hem_wave = pleat_phase.cos() * sc * 0.008;
                let hem_tilt = nx * (0.35 + step_l * 0.45);
                let top_cov = smoothstep(sh_py + shoulder_drop - sc * 0.018, sh_py + shoulder_drop + 0.9, py_f);
                let bot_cov = smoothstep(sk_py + hem_tilt + hem_wave + 0.9, sk_py + hem_tilt + hem_wave - 0.8, py_f);
                let x_cov = (half_w + 0.45 - dx).clamp(0.0, 1.0);
                let cov = x_cov * top_cov * bot_cov;
                if cov > 0.01 {
                    let y_norm = ((py_f - sh_py) / (sk_py - sh_py).max(1.0)).clamp(0.0, 1.0);
                    // Cylindrical 3D back shading (lighter on left/center-back, darker on right & sides).
                    let nz = (1.0 - nx * nx).max(0.0).sqrt();
                    let cyl_lit = 0.25 + 0.48 * nz - 0.18 * nx;
                    // Tailored waist belt band + soft shadow tucked right beneath belt.
                    let belt = (-((y_norm - 0.46) / 0.055).powi(2)).exp();
                    let under_belt_ao = (-((y_norm - 0.52) / 0.06).powi(2)).exp() * 0.28;
                    // Vertical skirt pleats strongest below the waist, plus subtle upper-back cloth folds.
                    let skirt_k = smoothstep(0.44, 0.82, y_norm);
                    let pleat = 0.5 + 0.5 * pleat_phase.cos();
                    let back_fold = (0.5 + 0.5 * (y_norm * 14.0 + nx * 3.0).sin()) * (1.0 - skirt_k) * 0.12;
                    // Subtle wool/cloth micro-texture so the coat reads as real fabric, not flat plastic.
                    let fabric = (noise(ix as f32 * 0.55, iy as f32 * 0.55, 397) - 0.5) * 0.22;
                    let shade_k = (cyl_lit * (0.72 + 0.38 * pleat * skirt_k) + back_fold - under_belt_ao - belt * 0.22 + fabric).clamp(0.0, 1.0);
                    let c_body = mix(coat_dark, coat_lit, shade_k);
                    blend_px(pix, ix, iy, c_body, cov);
                }
            }
        }

        // Soft rounded scarf / dark wool collar wrapping around the neck.
        let (ncx, ncy) = to_px(cx_n, neck_y + fig_h * 0.022);
        draw_limb(
            pix,
            ncx - sc * 0.044,
            ncy,
            ncx + sc * 0.044,
            ncy,
            sc * 0.024,
            sc * 0.024,
            sc * 0.005,
            tint(0.155),
            tint(0.058),
            0.24,
            0.0,
        );

        // Layered dark bob hair from behind: rounded crown, fuller cheeks/sides, jagged wispy hem,
        // subtle hair-strand sheen, and gentle sway on the tips (NO flat black circle or cheek rectangle!).
        let (hcx, hcy) = to_px(cx_n, head_top + fig_h * 0.084);
        let h_rx = sc * 0.072;
        let h_ry = sc * 0.090;
        let hair_sway = (ph_walk - 0.6).sin() * 0.035;
        let min_hy = (hcy - h_ry - 2.0).floor() as i32;
        let max_hy = (hcy + h_ry * 1.28 + 2.0).ceil() as i32;
        let min_hx = (hcx - h_rx * 1.18 - 2.0).floor() as i32;
        let max_hx = (hcx + h_rx * 1.18 + 2.0).ceil() as i32;
        for iy in min_hy..=max_hy {
            for ix in min_hx..=max_hx {
                let ny = (iy as f32 + 0.5 - hcy) / h_ry;
                // Gentle wind/walk sway only on the lower hanging tips of the bob.
                let tip_k = smoothstep(0.10, 1.15, ny);
                let nx = (ix as f32 + 0.5 - hcx) / h_rx - hair_sway * tip_k;

                // Crown is rounded; lower sides widen slightly like a real layered bob, then tuck in at the nape.
                let side_w = if ny < 0.0 {
                    (1.0 - ny * ny).max(0.0).sqrt()
                } else {
                    1.02 + 0.07 * (ny * 2.2).sin().max(0.0) - 0.24 * smoothstep(0.55, 1.18, ny)
                };
                // Uneven wispy hair-lock bottom contour (slightly longer side locks framing the neck!).
                let side_framing = smoothstep(0.35, 0.92, nx.abs()) * 0.22;
                let lock_wave = (nx * 9.5 + 0.7).sin() * 0.075 + (nx * 19.0 - 0.4).cos() * 0.04;
                let bot_edge = 0.88 + side_framing + lock_wave;

                let in_top = if ny < 0.0 {
                    (1.05 - nx.hypot(ny)).clamp(0.0, 1.0) / 0.08
                } else {
                    let x_cov = ((side_w + 0.06 - nx.abs()) / 0.09).clamp(0.0, 1.0);
                    let b_cov = ((bot_edge + 0.06 - ny) / 0.09).clamp(0.0, 1.0);
                    x_cov * b_cov
                };
                if in_top > 0.01 {
                    // Subtle vertical hair strands + soft matte crown sheen + darker underside near tips.
                    let strand = 0.5 + 0.5 * (nx * 15.0 + (ny * 2.6).sin() * 0.5).cos();
                    let halo = (-((ny + 0.26) / 0.24).powi(2)).exp() * (1.0 - nx * nx * 0.45).max(0.0);
                    let tip_ao = 1.0 - smoothstep(0.45, 1.10, ny) * 0.35;
                    let rim = smoothstep(0.75, 1.02, nx.abs()) * 0.14;
                    let luma = (0.058 + halo * (0.055 + 0.032 * strand) + strand * 0.022 + rim) * tip_ao;
                    blend_px(pix, ix, iy, tint(luma), in_top.min(1.0));
                }
            }
        }

        // 7. Pack 1-to-1 into 24-bit half-block terminal cells ('▀') at full native preset resolution!
        out.reserve(cols * rows);
        for ry in 0..rows {
            let r_top = (ry * 2) * pw;
            let r_bot = (ry * 2 + 1) * pw;
            for rx in 0..cols {
                out.push(cell('▀', pix[r_top + rx], pix[r_bot + rx]));
            }
        }
    });
}

thread_local! {
    static CR_PIX: std::cell::RefCell<Vec<Rgb>> = const { std::cell::RefCell::new(Vec::new()) };
}

const TLOU_ENDING_JPG: &[u8] = include_bytes!("../wallpapers/tlou_ending.jpg");

struct BakedImage {
    w: usize,
    h: usize,
    rgb: Vec<Rgb>,
}

fn tlou_ending_image() -> Option<&'static BakedImage> {
    static CACHE: OnceLock<Option<BakedImage>> = OnceLock::new();
    CACHE
        .get_or_init(|| {
            let (w, h, raw) = crate::media::decode_image_from_bytes(TLOU_ENDING_JPG, 960, 540)?;
            let mut rgb = Vec::with_capacity(w * h);
            for ch in raw.chunks_exact(3) {
                rgb.push((ch[0] as f32 / 255.0, ch[1] as f32 / 255.0, ch[2] as f32 / 255.0));
            }
            Some(BakedImage { w, h, rgb })
        })
        .as_ref()
}

#[inline]
fn sample_baked_bilinear(img: &BakedImage, u: f32, v: f32) -> Rgb {
    let fx = (u * (img.w.saturating_sub(1)) as f32).clamp(0.0, (img.w - 1) as f32);
    let fy = (v * (img.h.saturating_sub(1)) as f32).clamp(0.0, (img.h - 1) as f32);
    let x0 = fx.floor() as usize;
    let y0 = fy.floor() as usize;
    let x1 = (x0 + 1).min(img.w - 1);
    let y1 = (y0 + 1).min(img.h - 1);
    let tx = fx - x0 as f32;
    let ty = fy - y0 as f32;

    let p00 = img.rgb[y0 * img.w + x0];
    let p10 = img.rgb[y0 * img.w + x1];
    let p01 = img.rgb[y1 * img.w + x0];
    let p11 = img.rgb[y1 * img.w + x1];
    let top = mix(p00, p10, tx);
    let bot = mix(p01, p11, tx);
    mix(top, bot, ty)
}

thread_local! {
    static BOAT_PIX: std::cell::RefCell<Vec<Rgb>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn mistboat(cols: usize, rows: usize, c: &Ctx, out: &mut Vec<Cell>) {
    let Some(img) = tlou_ending_image() else {
        out.resize(cols * rows, cell(' ', (0.12, 0.14, 0.15), (0.12, 0.14, 0.15)));
        return;
    };

    let pw = cols.max(1);
    let ph = (rows * 2).max(2);
    let w = pw as f32;
    let h = ph as f32;
    let screen_aspect = c.screen_aspect.unwrap_or_else(|| (w / h).max(0.2));
    let img_aspect = (img.w as f32 / img.h.max(1) as f32).max(0.2);
    let (draw_w, draw_h) = if img_aspect > screen_aspect {
        (img_aspect / screen_aspect, 1.0f32)
    } else {
        (1.0f32, screen_aspect / img_aspect)
    };
    let x0 = (1.0 - draw_w) * 0.5;
    let y0 = (1.0 - draw_h) * 0.5;
    let t = c.t;
    let bass = c.bass;

    BOAT_PIX.with_borrow_mut(|pix| {
        pix.resize(pw * ph, (0.0, 0.0, 0.0));

        // Clean anti-aliased ocean swells, soft boat wake rings, and sweeping sea-mist banks
        // tuned to stay sharp and moire-free up to UltraHd (640x320+).
        let boat_bob = (t * 1.15).sin() * 0.0022;
        for py in 0..ph {
            let sy = (py as f32 + 0.5) / h;
            let base_v = ((sy - y0) / draw_h).clamp(0.0, 1.0);
            let water_zone = smoothstep(0.46, 0.58, base_v);
            let sky_fog_zone = smoothstep(0.04, 0.36, base_v) * (1.0 - smoothstep(0.46, 0.74, base_v));
            let row_off = py * pw;

            for px in 0..pw {
                let sx = (px as f32 + 0.5) / w;
                let base_u = ((sx - x0) / draw_w).clamp(0.0, 1.0);

                // Smooth wide mask shielding Ellie & boat hull so foreground ripples flow cleanly around them.
                let hd = ((base_u - 0.518) / 0.050).hypot((base_v - 0.590) / 0.095);
                let bd = ((base_u - 0.502) / 0.100).hypot((base_v - 0.750) / 0.150);
                let bt = ((base_u - 0.510) / 0.125).hypot((base_v - 0.825) / 0.075);
                let subj = (1.0 - smoothstep(0.70, 1.25, hd))
                    .max(1.0 - smoothstep(0.70, 1.25, bd))
                    .max(1.0 - smoothstep(0.70, 1.25, bt));
                let ripple_w = water_zone * (1.0 - subj);

                let mut u = base_u;
                let mut v = base_v;
                let mut lum_shift = 0.0f32;

                if ripple_w > 0.002 {
                    // Band-limited perspective depth prevents horizon Nyquist moire on UltraHd displays.
                    let p = (base_v - 0.44).max(0.0);
                    let smooth_depth = 0.42 / (p * p + 0.085 * 0.085).sqrt();
                    let w1 = (smooth_depth * 2.15 - t * 1.40 + (base_u * 4.2 + t * 0.30).sin() * 0.55).sin();
                    let w2 = (smooth_depth * 3.80 - t * 2.05 - base_u * 5.8).cos();
                    let near_amp = ripple_w * smoothstep(0.48, 0.70, base_v);
                    u += (w1 * 0.0022 + w2 * 0.0011) * near_amp;
                    v += (w1 * 0.0014 - w2 * 0.0007) * near_amp;
                    lum_shift += (w1 * 0.036 + w2 * 0.018) * ripple_w * (1.0 + bass * 0.50);

                    // Soft widening concentric ripples traveling outward around the boat waterline.
                    let dy_wl = base_v - 0.845;
                    if dy_wl > -0.04 && dy_wl < 0.15 {
                        let dr = (base_u - 0.508).hypot(dy_wl * 1.85);
                        if dr > 0.09 && dr < 0.28 {
                            let env = (1.0 - (dr - 0.09) / 0.19).clamp(0.0, 1.0).powi(2);
                            let rw = (dr * 36.0 - t * 2.3).sin();
                            lum_shift += rw * 0.028 * env * (1.0 - subj);
                        }
                    }
                }

                // Gentle unified buoyancy inside the boat figure + faint hair breeze shimmer.
                if subj > 0.35 {
                    let lift_k = smoothstep(0.35, 0.85, subj);
                    v += boat_bob * lift_k;
                    let hair_w = (1.0 - smoothstep(0.45, 0.90, hd)) * smoothstep(0.51, 0.63, base_v);
                    u += (t * 2.1 + base_v * 20.0).sin() * 0.0012 * hair_w;
                }

                // Broad silky drifting coastal fog veils gliding across sky & distant water.
                if sky_fog_zone > 0.005 || water_zone > 0.005 {
                    let mist1 = noise(base_u * 1.85 - t * 0.068, base_v * 3.4 + t * 0.010, 701) - 0.5;
                    let mist2 = noise(base_u * 3.40 - t * 0.095, base_v * 5.8, 719) - 0.5;
                    let wind_k = (sky_fog_zone * 0.90 + water_zone * 0.45) * (1.0 - subj * 0.70);
                    lum_shift += (mist1 * 0.052 + mist2 * 0.022) * wind_k * (1.0 + bass * 0.30);
                }

                let mut col = sample_baked_bilinear(img, u, v);
                if lum_shift >= 0.0 {
                    col = (
                        (col.0 + lum_shift * 0.88).clamp(0.0, 1.0),
                        (col.1 + lum_shift * 0.94).clamp(0.0, 1.0),
                        (col.2 + lum_shift * 0.95).clamp(0.0, 1.0),
                    );
                } else {
                    let k = (1.0 + lum_shift * 1.35).clamp(0.72, 1.0);
                    col = (col.0 * k, col.1 * k, col.2 * k);
                }
                if c.custom {
                    let l = (0.299 * col.0 + 0.587 * col.1 + 0.114 * col.2).clamp(0.0, 1.0);
                    col = mix(col, (c.ink.0 * l, c.ink.1 * l, c.ink.2 * l), 0.42);
                }
                pix[row_off + px] = col;
            }
        }

        pack_halfblocks(pw, cols, rows, pix, out);
    });
}

#[inline]
fn pack_halfblocks(pw: usize, cols: usize, rows: usize, pix: &[Rgb], out: &mut Vec<Cell>) {
    out.reserve(cols * rows);
    for ry in 0..rows {
        let r_top = (ry * 2) * pw;
        let r_bot = (ry * 2 + 1) * pw;
        for rx in 0..cols {
            out.push(cell('▀', pix[r_top + rx], pix[r_bot + rx]));
        }
    }
}

thread_local! {
    static SCENE_PIX: std::cell::RefCell<Vec<Rgb>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn blood_moon_frame(cols: usize, rows: usize, c: &Ctx, out: &mut Vec<Cell>) {
    let pw = cols.max(1);
    let ph = (rows * 2).max(2);
    let w = pw as f32;
    let h = ph as f32;
    let aspect = c.screen_aspect.unwrap_or_else(|| (w / h).max(0.5));
    let t = c.t;
    let bass = c.bass.clamp(0.0, 1.0);
    let horizon = 0.545f32;
    let accent = if c.custom { c.ink } else { (0.92, 0.17, 0.22) };
    let moon_hi = mix(accent, (1.0, 0.80, 0.62), 0.42 + 0.12 * bass);
    let sky_top = mix((0.02, 0.022, 0.055), accent, 0.05);
    let sky_hor = mix((0.12, 0.045, 0.08), accent, 0.24 + 0.08 * bass);

    SCENE_PIX.with_borrow_mut(|pix| {
        pix.resize(pw * ph, sky_top);
        let moon_cx = 0.0f32;
        let moon_cy = horizon - 0.175;
        let moon_r = 0.155f32;

        for py in 0..ph {
            let v = (py as f32 + 0.5) / h;
            let row_off = py * pw;
            for px in 0..pw {
                let u = ((px as f32 + 0.5) / w - 0.5) * aspect;
                if v < horizon {
                    let sky_k = (v / horizon).clamp(0.0, 1.0);
                    let mut col = mix(sky_top, sky_hor, sky_k.powf(1.35));

                    let st = hash((px / 2) as i32, (py / 2) as i32, 811);
                    if st > 0.992 && v < horizon - 0.09 {
                        let tw = (t * (1.8 + 2.5 * (st * 100.0).fract()) + st * 40.0).sin() * 0.5 + 0.5;
                        col = mix(col, (0.85, 0.88, 1.0), tw * 0.55 * (1.0 - sky_k));
                    }

                    let md = (u - moon_cx).hypot(v - moon_cy);
                    let halo = (-md * (5.2 - 1.1 * bass)).exp() * (0.48 + 0.22 * bass);
                    col = mix(col, accent, halo.clamp(0.0, 0.82));
                    if md < moon_r + 0.008 {
                        let rim = smoothstep(moon_r + 0.006, moon_r - 0.005, md);
                        let shade = (1.0 - (md / moon_r).powi(2) * 0.28).clamp(0.4, 1.0);
                        let crater = (noise(u * 18.0 + 2.1, v * 18.0 - 1.3, 821) - 0.5) * 0.16;
                        let mc = mix(accent, moon_hi, (shade + crater).clamp(0.0, 1.0));
                        col = mix(col, mc, rim);
                    }

                    let h1 = 0.042 + (u * 2.1 + 0.4).sin().abs() * 0.055 + noise(u * 4.5, 1.0, 827) * 0.045;
                    let h2 = 0.025 + (u * 3.8 - 1.1).cos().abs() * 0.036 + noise(u * 7.2, 3.0, 829) * 0.028;
                    if v > horizon - h1 {
                        let m_col1 = mix((0.035, 0.020, 0.038), sky_hor, 0.26);
                        col = mix(col, m_col1, smoothstep(horizon - h1, horizon - h1 + 0.008, v));
                    }
                    if v > horizon - h2 {
                        let m_col2 = mix((0.014, 0.010, 0.020), accent, 0.06);
                        col = mix(col, m_col2, smoothstep(horizon - h2, horizon - h2 + 0.006, v));
                    }

                    let wisp = (noise(u * 1.9 - t * 0.05, v * 6.5, 839) - 0.46).max(0.0)
                        * smoothstep(horizon - 0.08, horizon, v);
                    col = mix(col, sky_hor, (wisp * 0.85).clamp(0.0, 0.42));
                    pix[row_off + px] = col;
                } else {
                    let p = (v - horizon).max(0.004);
                    let depth = 0.28 / (p * p + 0.06 * 0.06).sqrt();
                    let w_x = (depth * 2.8 - t * 1.35 + (u * 6.0 + t * 0.5).sin() * 0.6).sin();
                    let w_y = (depth * 5.2 - t * 2.05 - u * 9.0).cos();
                    let ripple = w_x * 0.55 + w_y * 0.45;

                    let spread = 0.05 + p * 0.16 + 0.025 * bass;
                    let refl_u = u + ripple * (0.014 + 0.018 * p);
                    let pillar = (-(refl_u * refl_u) / (spread * spread)).exp();
                    let glints = (0.45 + 0.55 * (ripple * 0.5 + 0.5).powf(2.0)) * pillar;

                    let water_dark = mix((0.014, 0.014, 0.028), sky_hor, (-p * 9.0).exp() * 0.55);
                    let crest_col = mix(water_dark, sky_hor, ((ripple * 0.5 + 0.5).powi(3) * 0.28).clamp(0.0, 0.35));
                    let mut col = mix(crest_col, mix(accent, moon_hi, glints.powi(2)), (glints * (0.85 + 0.15 * bass)).clamp(0.0, 1.0));
                    let hor_mist = (-p * 14.0).exp();
                    col = mix(col, sky_hor, hor_mist * 0.48);
                    pix[row_off + px] = col;
                }
            }
        }
        pack_halfblocks(pw, cols, rows, pix, out);
    });
}

fn sakura_night_frame(cols: usize, rows: usize, c: &Ctx, out: &mut Vec<Cell>) {
    let pw = cols.max(1);
    let ph = (rows * 2).max(2);
    let w = pw as f32;
    let h = ph as f32;
    let aspect = c.screen_aspect.unwrap_or_else(|| (w / h).max(0.5));
    let t = c.t;
    let bass = c.bass.clamp(0.0, 1.0);

    let petal_col = if c.custom { c.ink } else { (0.98, 0.54, 0.73) };
    let petal_hi = mix(petal_col, (1.0, 0.93, 0.96), 0.65);
    let sky_top = mix((0.03, 0.03, 0.09), petal_col, 0.06);
    let sky_bot = mix((0.11, 0.07, 0.16), petal_col, 0.14 + 0.05 * bass);

    SCENE_PIX.with_borrow_mut(|pix| {
        pix.resize(pw * ph, sky_top);
        let moon_x = 0.28 * aspect;
        let moon_y = 0.28f32;

        for py in 0..ph {
            let v = (py as f32 + 0.5) / h;
            let row_off = py * pw;
            let sky_base = mix(sky_top, sky_bot, v.powf(1.2));
            for px in 0..pw {
                let x_n = (px as f32 + 0.5) / w;
                let u = (x_n - 0.5) * aspect;
                let mut col = sky_base;

                let st = hash((px / 2) as i32, (py / 2) as i32, 907);
                if st > 0.992 && v < 0.72 {
                    let tw = (t * 1.9 + st * 45.0).sin() * 0.5 + 0.5;
                    col = mix(col, (0.90, 0.92, 1.0), tw * 0.45 * (1.0 - v));
                }

                let md = (u - moon_x).hypot(v - moon_y);
                let halo = (-md * 5.0).exp() * (0.36 + 0.14 * bass);
                col = mix(col, mix((0.88, 0.90, 1.0), petal_hi, 0.25), halo.clamp(0.0, 0.65));
                if md < 0.11 {
                    let m_rim = smoothstep(0.11, 0.098, md);
                    let m_tex = 1.0 - (noise(u * 22.0, v * 22.0, 911) - 0.5) * 0.12;
                    let mc = ((0.96 * m_tex).min(1.0), (0.94 * m_tex).min(1.0), (0.98 * m_tex).min(1.0));
                    col = mix(col, mc, m_rim);
                }

                let hill = 0.89 - (u * 1.6 + 0.6).sin() * 0.025 - (u * 3.1).cos() * 0.014;
                if v > hill {
                    let hk = smoothstep(hill, hill + 0.015, v);
                    col = mix(col, mix((0.02, 0.015, 0.04), petal_col, 0.08), hk);
                }
                pix[row_off + px] = col;
            }
        }

        let sway = (t * 0.85).sin() * 0.012;
        let seg_d = |px: f32, py: f32, x0: f32, y0: f32, x1: f32, y1: f32| -> f32 {
            let (dx, dy) = (x1 - x0, y1 - y0);
            let l2 = (dx * dx + dy * dy).max(1e-6);
            let k = (((px - x0) * dx + (py - y0) * dy) / l2).clamp(0.0, 1.0);
            (px - (x0 + dx * k)).hypot(py - (y0 + dy * k))
        };

        let branches: &[(f32, f32, f32, f32, f32)] = &[
            (-0.55 * aspect, 0.08, -0.15 * aspect + sway * 0.5, 0.24, 0.018),
            (-0.15 * aspect + sway * 0.5, 0.24, 0.14 * aspect + sway, 0.34, 0.010),
            (-0.26 * aspect + sway * 0.4, 0.19, -0.04 * aspect + sway, 0.09, 0.009),
            (0.55 * aspect, 0.56, 0.22 * aspect - sway * 0.6, 0.48, 0.016),
            (0.22 * aspect - sway * 0.6, 0.48, 0.05 * aspect - sway, 0.55, 0.009),
        ];
        let bark: Rgb = (0.04, 0.025, 0.05);
        for &(ax, ay, bx, by, r) in branches {
            let min_x = (((ax.min(bx) - 0.03) / aspect + 0.5) * w).floor().max(0.0) as i32;
            let max_x = (((ax.max(bx) + 0.03) / aspect + 0.5) * w).ceil().min(w - 1.0) as i32;
            let min_y = ((ay.min(by) - 0.03) * h).floor().max(0.0) as i32;
            let max_y = ((ay.max(by) + 0.03) * h).ceil().min(h - 1.0) as i32;
            for iy in min_y..=max_y {
                let v = (iy as f32 + 0.5) / h;
                for ix in min_x..=max_x {
                    let u = ((ix as f32 + 0.5) / w - 0.5) * aspect;
                    let d = seg_d(u, v, ax, ay, bx, by);
                    let cov = ((r + 0.004 - d) / 0.008).clamp(0.0, 1.0);
                    if cov > 0.01 {
                        let idx = iy as usize * pw + ix as usize;
                        pix[idx] = mix(pix[idx], bark, cov);
                    }
                }
            }
        }

        // Crisp layered blossom clusters: small bright flowers over deeper canopy silhouettes
        let clusters: &[(f32, f32, f32)] = &[
            (-0.40, 0.12, 0.085), (-0.28, 0.17, 0.095), (-0.20, 0.08, 0.10), (-0.10, 0.19, 0.09),
            (-0.02, 0.28, 0.088), (0.10, 0.33, 0.078), (-0.06, 0.09, 0.075),
            (0.41, 0.51, 0.085), (0.28, 0.46, 0.082), (0.17, 0.50, 0.072), (0.06, 0.55, 0.065),
        ];
        for (pi, &(cx_n, cy_n, pr)) in clusters.iter().enumerate() {
            let sw = sway * (0.6 + 0.4 * (pi as f32 % 2.0));
            let cx_u = cx_n * aspect + if cx_n < 0.0 { sw } else { -sw };
            let min_x = (((cx_u - pr * 1.15) / aspect + 0.5) * w).floor().max(0.0) as i32;
            let max_x = (((cx_u + pr * 1.15) / aspect + 0.5) * w).ceil().min(w - 1.0) as i32;
            let min_y = ((cy_n - pr * 1.15) * h).floor().max(0.0) as i32;
            let max_y = ((cy_n + pr * 1.15) * h).ceil().min(h - 1.0) as i32;
            for iy in min_y..=max_y {
                let v = (iy as f32 + 0.5) / h;
                for ix in min_x..=max_x {
                    let u = ((ix as f32 + 0.5) / w - 0.5) * aspect;
                    let dx = u - cx_u;
                    let dy = v - cy_n;
                    let d = dx.hypot(dy) / pr;
                    // High-frequency floral detail + crisp silhouette edge
                    let cl = noise(u * 26.0 + pi as f32 * 3.1, v * 26.0, 919);
                    let florets = noise(u * 68.0 - sw * 30.0, v * 68.0 + pi as f32, 923);
                    let shape = (1.02 - d + (cl - 0.48) * 0.46) * 4.5;
                    let mask = shape.clamp(0.0, 1.0);
                    if mask > 0.05 {
                        let moon_dir = ((moon_x - u) * 0.5 + (moon_y - v) * 0.85).clamp(-0.5, 0.5);
                        let shade = (cl * 0.45 + florets * 0.48 + moon_dir * 0.35 + (1.0 - d).max(0.0) * 0.25 + bass * 0.16).clamp(0.0, 1.0);
                        let dark_blossom = mix(petal_col, bark, 0.45);
                        let mid_blossom = mix(dark_blossom, petal_col, smoothstep(0.22, 0.58, shade));
                        let bc = mix(mid_blossom, petal_hi, smoothstep(0.58, 0.92, shade));
                        let idx = iy as usize * pw + ix as usize;
                        pix[idx] = mix(pix[idx], bc, mask * 0.95);
                    }
                }
            }
        }

        // Larger 2px drifting petals + soft spark dust
        for ki in 0..48i32 {
            let speed = 0.07 + 0.06 * hash(ki, 1, 929);
            let phase = (t * speed + hash(ki, 2, 937)).fract();
            let px_f = ((hash(ki, 3, 941) + phase * 0.52 + (t * 1.1 + ki as f32).sin() * 0.035).fract()) * w;
            let py_f = ((hash(ki, 4, 947) + phase * 0.88).fract()) * h;
            let ix = px_f.round() as i32;
            let iy = py_f.round() as i32;
            let life = (phase * PI).sin();
            let flutter = 0.5 + 0.5 * (t * 3.2 + ki as f32 * 1.7).sin();
            let pc = mix(petal_col, petal_hi, 0.35 + 0.65 * flutter);
            let a = (0.55 + 0.40 * life).clamp(0.0, 0.96);
            for &(ox, oy, mul) in &[(0, 0, 1.0f32), (1, 0, 0.65), (0, 1, 0.45)] {
                let x2 = ix + ox;
                let y2 = iy + oy;
                if (ox == 0 && oy == 0 || ki % 3 == 0) && x2 >= 0 && y2 >= 0 && (x2 as usize) < pw && (y2 as usize) < ph {
                    let idx = y2 as usize * pw + x2 as usize;
                    pix[idx] = mix(pix[idx], pc, a * mul);
                }
            }
        }

        pack_halfblocks(pw, cols, rows, pix, out);
    });
}

fn neon_rain_frame(cols: usize, rows: usize, c: &Ctx, out: &mut Vec<Cell>) {
    let pw = cols.max(1);
    let ph = (rows * 2).max(2);
    let w = pw as f32;
    let h = ph as f32;
    let t = c.t;
    let bass = c.bass.clamp(0.0, 1.0);
    let street_y = 0.68f32;

    let cyan = if c.custom { c.ink } else { (0.24, 0.88, 1.0) };
    let magenta = if c.custom { mix(c.ink, (1.0, 0.35, 0.72), 0.45) } else { (0.98, 0.28, 0.66) };
    let sky_top = mix((0.02, 0.022, 0.07), cyan, 0.06);
    let sky_hor = mix((0.09, 0.055, 0.16), magenta, 0.22 + 0.12 * bass);

    SCENE_PIX.with_borrow_mut(|pix| {
        pix.resize(pw * ph, sky_top);

        for px in 0..pw {
            let x_n = (px as f32 + 0.5) / w;
            let b_idx = (x_n * 19.0).floor() as i32;
            let b_local = (x_n * 19.0).fract();
            let b_h = 0.16 + hash(b_idx, 1, 953) * 0.38;
            let roof_v = street_y - b_h;
            let col_tone = if b_idx % 2 == 0 { cyan } else { magenta };
            let sign_col = if b_idx % 3 == 0 { cyan } else { magenta };
            let has_roof_neon = hash(b_idx, 5, 967) > 0.42;
            let has_spire = hash(b_idx, 7, 967) > 0.68 && (b_local - 0.5).abs() < 0.08;
            let win_cell_x = ((x_n * 76.0).floor() as i32) & 1;

            for py in 0..ph {
                let v = (py as f32 + 0.5) / h;
                let row_off = py * pw;
                let mut col = if v < street_y {
                    let sky_k = (v / street_y).clamp(0.0, 1.0);
                    let mut bg = mix(sky_top, sky_hor, sky_k.powf(1.7));

                    if has_spire && v > roof_v - 0.06 && v <= roof_v {
                        bg = (0.04, 0.04, 0.07);
                        if v < roof_v - 0.045 {
                            let blink = 0.4 + 0.6 * (t * 3.0 + b_idx as f32).sin().max(0.0);
                            bg = mix(bg, magenta, blink);
                        }
                    } else if v > roof_v {
                        bg = (0.018, 0.018, 0.036);
                        if v < roof_v + 0.012 && has_roof_neon {
                            bg = mix(bg, col_tone, 0.80 + 0.20 * bass);
                        } else if b_local > 0.22 && b_local < 0.78 && v > roof_v + 0.08 && v < roof_v + 0.14 && hash(b_idx, 9, 967) > 0.55 {
                            // Vertical/horizontal glowing shopfront billboard bar
                            let flick = 0.82 + 0.18 * (t * 6.0 + b_idx as f32 * 2.0).sin();
                            bg = mix(bg, mix(sign_col, (1.0, 0.96, 1.0), 0.25), 0.75 * flick);
                        } else if win_cell_x == 1 && (py % 3) != 0 && v > roof_v + 0.03 {
                            let wh = hash((x_n * 76.0) as i32, py as i32 / 3, 971);
                            if wh > 0.76 {
                                let flick = 0.7 + 0.3 * (t * (1.2 + wh * 2.0) + wh * 20.0).sin();
                                bg = mix(bg, mix(col_tone, (1.0, 0.92, 0.75), 0.35), 0.55 * flick);
                            }
                        }
                    }
                    bg
                } else {
                    // Wet dark asphalt with localized broken neon puddle streaks + soft horizon glow
                    let dy = (v - street_y) / (1.0 - street_y);
                    let ripple_u = x_n + (dy * 55.0 - t * 3.4 + (x_n * 14.0).cos()).sin() * 0.008 * (0.4 + dy);
                    let r_b = (ripple_u * 19.0).floor() as i32;
                    let r_local = (ripple_u * 19.0).fract();
                    let r_tone = if r_b % 2 == 0 { cyan } else { magenta };
                    let puddle = smoothstep(0.42, 0.72, noise(x_n * 9.5, dy * 14.0 + 3.0, 977));
                    let edge_fade = (1.0 - (r_local - 0.5).abs() * 2.0).clamp(0.0, 1.0);
                    let streak = ((noise(ripple_u * 72.0, dy * 6.0 - t * 0.6, 989) - 0.32).max(0.0) * 1.8).clamp(0.0, 1.0);
                    let horiz_glow = (-dy * 7.5).exp() * (0.45 + 0.25 * bass);
                    let road = mix(mix((0.015, 0.014, 0.028), sky_hor, horiz_glow.clamp(0.0, 0.65)), (0.008, 0.008, 0.018), dy * 0.7);
                    let refl = puddle * edge_fade * streak * (1.0 - dy * 0.62) * (0.48 + 0.32 * bass);
                    mix(road, mix(r_tone, (0.92, 0.96, 1.0), 0.20), refl.clamp(0.0, 0.78))
                };

                if v > 0.24 && v < 0.74 {
                    let b_sh = ((noise(x_n * 4.5 + 1.2, v * 4.5, 983) - 0.58).max(0.0) * 1.2).clamp(0.0, 0.24);
                    col = mix(col, mix(cyan, magenta, (x_n * 3.1).sin() * 0.5 + 0.5), b_sh);
                }

                pix[row_off + px] = col;
            }
        }

        for ri in 0..95i32 {
            let spd = 1.15 + 0.75 * hash(ri, 1, 991);
            let phase = (t * spd + hash(ri, 2, 997)).fract();
            let rx0 = hash(ri, 3, 1009) * w + phase * (w * 0.14);
            let ry0 = phase * h * 1.05;
            let len = 4 + (hash(ri, 4, 1013) * 5.0) as i32;
            let r_col = if ri % 3 == 0 { magenta } else { cyan };
            let r_hi = mix(r_col, (0.95, 0.98, 1.0), 0.55);
            for k in 0..len {
                let ix = (rx0 - k as f32 * 0.35).round() as i32;
                let iy = (ry0 - k as f32).round() as i32;
                if ix >= 0 && iy >= 0 && (ix as usize) < pw && (iy as usize) < ph {
                    let idx = iy as usize * pw + ix as usize;
                    let a = (1.0 - k as f32 / len as f32) * 0.65;
                    pix[idx] = mix(pix[idx], r_hi, a);
                }
            }
        }

        pack_halfblocks(pw, cols, rows, pix, out);
    });
}

fn jellyfish_frame(cols: usize, rows: usize, c: &Ctx, out: &mut Vec<Cell>) {
    let pw = cols.max(1);
    let ph = (rows * 2).max(2);
    let w = pw as f32;
    let h = ph as f32;
    let aspect = c.screen_aspect.unwrap_or_else(|| (w / h).max(0.5));
    let t = c.t;
    let bass = c.bass.clamp(0.0, 1.0);

    let accent = if c.custom { c.ink } else { (0.28, 0.88, 1.0) };
    let secondary = if c.custom { mix(c.ink, (0.85, 0.35, 1.0), 0.45) } else { (0.88, 0.34, 0.92) };
    let abyss_top = mix((0.015, 0.065, 0.14), accent, 0.08);
    let abyss_bot = (0.008, 0.015, 0.045);

    SCENE_PIX.with_borrow_mut(|pix| {
        pix.resize(pw * ph, abyss_bot);

        for py in 0..ph {
            let v = (py as f32 + 0.5) / h;
            let row_off = py * pw;
            let base = mix(abyss_top, abyss_bot, v.powf(0.9));
            for px in 0..pw {
                let u = ((px as f32 + 0.5) / w - 0.5) * aspect;
                let rays = (((u * 3.8 + v * 1.4 - t * 0.25).sin() * 0.5 + 0.5).powi(3))
                    * (1.0 - v).powf(1.6)
                    * (0.14 + 0.08 * bass);
                pix[row_off + px] = mix(base, accent, rays.clamp(0.0, 0.32));
            }
        }

        let jellies: &[(f32, f32, f32, f32, bool)] = &[
            (0.0, 0.42, 0.14, 0.0, true),
            (-0.32 * aspect, 0.58, 0.085, 2.1, false),
            (0.30 * aspect, 0.34, 0.095, 4.2, true),
        ];

        for &(bx, by, sc, phase_off, is_primary) in jellies {
            let pulse = (t * 1.65 + phase_off).sin();
            let j_col = if is_primary { accent } else { secondary };
            let j_core = mix(j_col, (1.0, 0.96, 1.0), 0.65);

            let jx = bx + (t * 0.45 + phase_off).sin() * 0.05;
            let jy = by - (t * 0.18 + phase_off).sin() * 0.045 - pulse * 0.015;
            let bell_w = sc * (1.08 - 0.22 * pulse + 0.08 * bass);
            let bell_h = sc * (0.64 + 0.14 * pulse);

            let box_rx = bell_w * 3.0;
            let min_x = (((jx - box_rx) / aspect + 0.5) * w).floor().max(0.0) as i32;
            let max_x = (((jx + box_rx) / aspect + 0.5) * w).ceil().min(w - 1.0) as i32;
            let min_y = ((jy - sc * 2.6) * h).floor().max(0.0) as i32;
            let max_y = ((jy + sc * 3.1) * h).ceil().min(h - 1.0) as i32;

            for iy in min_y..=max_y {
                let v = (iy as f32 + 0.5) / h;
                for ix in min_x..=max_x {
                    let u = ((ix as f32 + 0.5) / w - 0.5) * aspect;
                    let dx = u - jx;
                    let dy = v - jy;
                    let idx = iy as usize * pw + ix as usize;

                    let box_norm = (dx / box_rx).abs().max((dy / (sc * 2.9)).abs());
                    let aura_d = (dx / (bell_w * 1.5)).hypot((dy - sc * 0.2) / (sc * 1.6));
                    let aura_fade = 1.0 - smoothstep(0.65, 1.0, box_norm);
                    let aura = (-aura_d * aura_d * 2.2).exp() * aura_fade * (0.24 + 0.18 * bass);
                    pix[idx] = mix(pix[idx], j_col, aura.clamp(0.0, 0.48));

                    let rim_wave = (dx / bell_w * 9.0 + phase_off).cos() * (0.04 * bell_h);
                    if dy <= rim_wave {
                        let nd = (dx / bell_w).hypot(dy / bell_h);
                        if nd < 1.05 {
                            let shell = smoothstep(1.04, 0.88, nd);
                            let edge_glow = smoothstep(0.35, 0.95, nd);
                            let organ = (-((dx / (bell_w * 0.35)).powi(2) + ((dy + bell_h * 0.32) / (bell_h * 0.28)).powi(2))).exp();
                            let bc = mix(j_col, j_core, (edge_glow * 0.55 + organ * 0.85).clamp(0.0, 1.0));
                            pix[idx] = mix(pix[idx], bc, shell * (0.55 + 0.35 * edge_glow + 0.10 * bass));
                        }
                    } else if dy > rim_wave && dy < sc * 2.55 {
                        let depth_k = (dy - rim_wave) / (sc * 2.55);
                        let mut tent_glow = 0.0f32;
                        for ti in -2..=2i32 {
                            let tx0 = (ti as f32 * 0.28) * bell_w
                                + (dy * 18.0 - t * 2.6 + ti as f32 * 1.3 + phase_off).sin()
                                    * (0.16 * sc * depth_k);
                            let td = (dx - tx0).abs();
                            let thick = 0.008 * (sc / 0.14).max(0.6) * (1.0 - depth_k * 0.45);
                            let g = smoothstep(thick * 2.2, 0.0, td) * (1.0 - depth_k).powf(0.8);
                            tent_glow = tent_glow.max(g);
                        }
                        if tent_glow > 0.01 {
                            let tc = mix(j_col, j_core, tent_glow * 0.55);
                            pix[idx] = mix(pix[idx], tc, (tent_glow * 0.85).clamp(0.0, 0.9));
                        }
                    }
                }
            }
        }

        for pi in 0..28i32 {
            let phase = (t * (0.09 + 0.08 * hash(pi, 1, 1021)) + hash(pi, 2, 1031)).fract();
            let ix = (((hash(pi, 3, 1033) + (t * 0.7 + pi as f32).sin() * 0.015).fract()) * w).round() as i32;
            let iy = (((1.0 - phase + hash(pi, 4, 1039)).fract()) * h).round() as i32;
            let life = (phase * PI).sin();
            if ix >= 0 && iy >= 0 && (ix as usize) < pw && (iy as usize) < ph {
                let idx = iy as usize * pw + ix as usize;
                let pc = if pi % 3 == 0 { secondary } else { accent };
                pix[idx] = mix(pix[idx], mix(pc, (1.0, 1.0, 1.0), 0.5), life * 0.55);
            }
        }

        pack_halfblocks(pw, cols, rows, pix, out);
    });
}

fn creation_frame(cols: usize, rows: usize, c: &Ctx, out: &mut Vec<Cell>) {
    // Creation of Adam chiaroscuro hands on pitch-black void with living animations:
    // 1. Slow breathing reach: both hands float gently & draw closer on a calm cycle.
    // 2. Micro-articulation: Adam's drooping fingers subtly lift/settle; God's reach stays poised.
    // 3. Divine spark arc + ambient golden dust motes jumping the gap at peak reach or on bass hits,
    //    casting warm inverse-square chiaroscuro rim light across both fingertips & knuckles!
    let pw = cols.max(1);
    let ph = (rows * 2).max(2);
    let w = pw as f32;
    let h = ph as f32;
    let aspect = (w / h).max(0.6);
    let t = c.t;
    let bass = c.bass.clamp(0.0, 1.0);
    let base_bg = bgo((0.004, 0.004, 0.005));

    // Calm cycle (~5.4s): reach approaches peak at u ~ 0.5, igniting a gentle spark; bass surges spark & glow!
    let cycle = (t * 1.15).sin(); // [-1..1]
    let reach = 0.5 + 0.5 * cycle; // [0..1]
    let idle_spark = smoothstep(0.72, 0.99, reach).powf(1.5) * 0.72;
    let spark_power = (idle_spark + bass * 0.95).clamp(0.0, 1.35);

    // Subtle floating motion + micro-reach toward center (keeps authentic wide gap at rest).
    let l_reach_x = (reach - 0.5) * 0.055 + bass * 0.025;
    let l_float_y = (t * 0.92).sin() * 0.018;
    let r_reach_x = -(reach - 0.5) * 0.052 - bass * 0.025;
    let r_float_y = (t * 0.92 + 0.55).sin() * 0.015;
    let flex_l = (t * 1.15 - 0.35).sin() * 0.012;

    // Spark theme color (warm Renaissance gold by default, tintable via custom ink!).
    let spark_col: Rgb = if c.custom { c.ink } else { (1.0, 0.78, 0.44) };
    let spark_core: Rgb = mix(spark_col, (1.0, 0.97, 0.88), 0.75);

    // Distance to tapered rounded capsule + closest normalized parameter `k` along bone.
    #[inline(always)]
    fn sd_taper_cap(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32, ra: f32, rb: f32) -> f32 {
        let abx = bx - ax;
        let aby = by - ay;
        let len2 = (abx * abx + aby * aby).max(1e-6);
        let k = (((px - ax) * abx + (py - ay) * aby) / len2).clamp(0.0, 1.0);
        let cx = ax + abx * k;
        let cy = ay + aby * k;
        let r = ra + (rb - ra) * k;
        (px - cx).hypot(py - cy) - r
    }

    // Smooth-union with depth tag: returns (sdf_dist, z_height_hint)
    #[inline(always)]
    fn smin_d(a: f32, b: f32, k: f32) -> f32 {
        let h = (0.5 + 0.5 * (b - a) / k).clamp(0.0, 1.0);
        b + (a - b) * h - k * h * (1.0 - h)
    }

    let edge_ext = aspect + 0.45;
    let tip_lx = -0.34 + l_reach_x;
    let tip_ly = 0.095 + l_float_y - flex_l * 0.8;
    let tip_rx = 0.33 + r_reach_x;
    let tip_ry = -0.026 + r_float_y;

    // Sculpted domed surface height profile from signed distance so arms, wrists, and fingers shade
    // smoothly in 3D instead of collapsing to flat cylindrical normals.
    #[inline(always)]
    fn limb_height(d: f32, max_r: f32) -> f32 {
        let pen = (-d).clamp(0.0, max_r) / max_r;
        (1.0 - (1.0 - pen).powi(2)).max(0.0).sqrt()
    }

    // Smooth single-piece anatomical forearm spline (zero joint-bulge creases).
    #[inline(always)]
    fn sd_left_forearm(ox: f32, oy: f32) -> f32 {
        let u = ox.min(-0.78);
        let t_edge = ((-0.86 - u) / 1.10).clamp(0.0, 1.0);
        let wrist_dip = (-((u + 0.95) / 0.14).powi(2)).exp();
        let cy = -0.010 + 0.068 * t_edge.powf(1.15) - 0.008 * (-((u + 0.86) / 0.14).powi(2)).exp();
        let rad = 0.064 + 0.026 * t_edge - 0.015 * wrist_dip;
        let dx = (ox - u).max(0.0);
        dx.hypot(oy - cy) - rad
    }

    #[inline(always)]
    fn sd_right_forearm(ox: f32, oy: f32) -> f32 {
        let u = ox.max(0.76);
        let t_edge = ((u - 0.84) / 1.10).clamp(0.0, 1.0);
        let wrist_dip = (-((u - 0.92) / 0.13).powi(2)).exp();
        let cy = -0.014 - 0.014 * t_edge.powf(1.2) + 0.011 * (-((u - 0.92) / 0.16).powi(2)).exp();
        let rad = 0.056 + 0.022 * t_edge - 0.013 * wrist_dip;
        let dx = (u - ox).max(0.0);
        dx.hypot(oy - cy) - rad
    }

    // Sculpted Left Hand (Adam): seamless anatomical forearm -> slender wrist -> arched hand crest.
    let eval_left = |px: f32, py: f32| -> (f32, f32) {
        let ox = px - l_reach_x;
        let oy = (py - l_float_y) * 0.82;
        let arm = sd_left_forearm(ox, oy);
        let palm = sd_taper_cap(ox, oy, -0.82, -0.016, -0.62, 0.008, 0.066, 0.050);

        // Top silhouette finger (furthest index/middle finger arched & lazily drooping).
        let f_top1 = sd_taper_cap(ox, oy, -0.65, -0.028, -0.50, -0.002 - flex_l * 0.4, 0.026, 0.019);
        let f_top2 = sd_taper_cap(ox, oy, -0.50, -0.002 - flex_l * 0.4, -0.34, 0.078 - flex_l * 0.7, 0.019, 0.011);
        let f_top = smin_d(f_top1, f_top2, 0.018);

        // Foreground drooping middle & ring fingers (staggered slightly below, warm shadows between).
        let f_mid1 = sd_taper_cap(ox, oy, -0.67, -0.005, -0.53, 0.028 - flex_l * 0.2, 0.024, 0.017);
        let f_mid2 = sd_taper_cap(ox, oy, -0.53, 0.028 - flex_l * 0.2, -0.43, 0.086 - flex_l * 0.4, 0.017, 0.010);
        let f_mid = smin_d(f_mid1, f_mid2, 0.016);

        let f_ring = sd_taper_cap(ox, oy, -0.70, 0.022, -0.51, 0.088, 0.021, 0.012);
        // Relaxed thumb curving forward & slightly downward beneath the palm.
        let thumb1 = sd_taper_cap(ox, oy, -0.86, 0.028, -0.69, 0.060, 0.030, 0.021);
        let thumb2 = sd_taper_cap(ox, oy, -0.69, 0.060, -0.57, 0.084, 0.020, 0.012);
        let thumb = smin_d(thumb1, thumb2, 0.015);

        let mut d = smin_d(arm, palm, 0.038);
        d = smin_d(d, f_top, 0.026);
        d = smin_d(d, f_mid, 0.022);
        d = smin_d(d, f_ring, 0.020);
        d = smin_d(d, thumb, 0.024);

        let crease_mid = (1.0 - (f_mid - f_top).abs() / 0.024).clamp(0.0, 1.0);
        let crease_th = (1.0 - (thumb - palm).abs() / 0.028).clamp(0.0, 1.0);
        let forearm_tendon = smoothstep(-1.55, -0.92, ox) * (-((oy - 0.025) / 0.022).powi(2)).exp() * 0.14;
        let ao = (1.0 - crease_mid * 0.48 - crease_th * 0.42 - forearm_tendon).clamp(0.32, 1.0);
        (d, ao)
    };

    // Sculpted Right Hand (God): seamless anatomical forearm -> slender wrist -> pointing index.
    let eval_right = |px: f32, py: f32| -> (f32, f32) {
        let ox = px - r_reach_x;
        let oy = (py - r_float_y) * 0.82;
        let arm = sd_right_forearm(ox, oy);
        let palm = sd_taper_cap(ox, oy, 0.78, -0.015, 0.62, -0.010, 0.055, 0.038);

        // Straight extended index finger pointing steadily across the void.
        let idx1 = sd_taper_cap(ox, oy, 0.72, -0.022, 0.52, -0.021, 0.025, 0.018);
        let idx2 = sd_taper_cap(ox, oy, 0.52, -0.021, 0.33, -0.021, 0.018, 0.011);
        let idx_f = smin_d(idx1, idx2, 0.016);

        let thumb = sd_taper_cap(ox, oy, 0.76, 0.0, 0.54, 0.012, 0.022, 0.014);

        let mid1 = sd_taper_cap(ox, oy, 0.72, 0.008, 0.60, 0.054, 0.022, 0.017);
        let mid2 = sd_taper_cap(ox, oy, 0.60, 0.054, 0.56, 0.102, 0.017, 0.012);
        let mid_f = smin_d(mid1, mid2, 0.014);

        let ring1 = sd_taper_cap(ox, oy, 0.80, 0.015, 0.70, 0.068, 0.022, 0.016);
        let ring2 = sd_taper_cap(ox, oy, 0.70, 0.068, 0.65, 0.110, 0.016, 0.011);
        let ring_f = smin_d(ring1, ring2, 0.013);

        let pinky = sd_taper_cap(ox, oy, 0.88, 0.018, 0.78, 0.090, 0.025, 0.014);

        let mut d = smin_d(arm, palm, 0.034);
        d = smin_d(d, idx_f, 0.020);
        d = smin_d(d, thumb, 0.015);
        d = smin_d(d, mid_f, 0.018);
        d = smin_d(d, ring_f, 0.016);
        d = smin_d(d, pinky, 0.018);

        let under_idx = (1.0 - (idx_f - mid_f).abs() / 0.032).clamp(0.0, 1.0);
        let curl_shadow = smoothstep(0.02, 0.10, oy);
        let forearm_tendon = smoothstep(1.50, 0.88, ox) * (-((oy + 0.018) / 0.020).powi(2)).exp() * 0.14;
        let ao = (1.0 - under_idx * 0.45 - curl_shadow * 0.25 - forearm_tendon).clamp(0.32, 1.0);
        (d, ao)
    };

    CR_PIX.with_borrow_mut(|pix| {
        pix.resize(pw * ph, base_bg);

        let px_aa = (2.4 / h).max(0.008);
        let eps = (1.6 / h).max(0.006);

        // Precompute jagged electric arc control points between the two fingertips when active!
        let mut arc_pts = [(0.0f32, 0.0f32); 13];
        let arc_tick = (t * 28.0) as u32;
        for ai in 0..=12 {
            let u = ai as f32 / 12.0;
            let env = (u * PI).sin();
            let jitter_x = (hash(ai as i32, 17, arc_tick) - 0.5) * 0.028 * env;
            let jitter_y = (hash(ai as i32, 31, arc_tick) - 0.5) * (0.065 + 0.075 * bass) * env
                + (u * 7.0 - t * 9.0).sin() * 0.014 * env;
            arc_pts[ai] = (
                tip_lx + (tip_rx - tip_lx) * u + jitter_x,
                tip_ly + (tip_ry - tip_ly) * u + jitter_y,
            );
        }

        for py in 0..ph {
            let sy = ((py as f32 + 0.5) / h - 0.5) * 2.0;
            let row_off = py * pw;
            let in_hand_y = (-0.28..=0.30).contains(&sy);

            for px in 0..pw {
                let sx = ((px as f32 + 0.5) / w - 0.5) * 2.0 * aspect;

                // Soft atmospheric divine glow & spark bounce-light centered between fingertips.
                let mx = (tip_lx + tip_rx) * 0.5;
                let my = (tip_ly + tip_ry) * 0.5;
                let center_d2 = (sx - mx) * (sx - mx) + (sy - my) * (sy - my);
                let aura_glow = (-center_d2 * (8.5 - 4.0 * spark_power.min(1.0))).exp()
                    * (0.045 + 0.22 * spark_power);
                let mut bg = mix(base_bg, spark_col, aura_glow);

                // Left hand (Adam) SDF + curved 3D chiaroscuro shading inside tight horizontal bounding box.
                if in_hand_y && sx < -0.26 {
                    let (d, ao) = eval_left(sx, sy);
                    if d < px_aa {
                        let cov = smoothstep(px_aa, -px_aa * 0.7, d);
                        let hc = limb_height(d, 0.072);
                        let hx = limb_height(eval_left(sx + eps, sy).0, 0.072);
                        let hy = limb_height(eval_left(sx, sy + eps).0, 0.072);
                        let gx = (hc - hx) / eps;
                        let gy = (hc - hy) / eps;
                        let n_len = (gx * gx + gy * gy + 2.25).sqrt();
                        let (nx, ny, nzz) = (gx / n_len, gy / n_len, 1.50 / n_len);

                        // Warm top-front studio key lighting with gradual depth wrap & dark outer falloff.
                        let key = (nx * -0.22 + ny * -0.74 + nzz * 0.64).clamp(0.0, 1.0);
                        let top_rim = smoothstep(0.18, -0.78, ny) * 0.22;
                        let studio_falloff = smoothstep(-edge_ext, -0.68, sx) * 0.55 + 0.45;
                        let skin_tex = 1.0 + (noise(sx * 24.0, sy * 24.0, 503) - 0.5) * 0.045;
                        let shade = ((key * 0.78 + top_rim + 0.07) * ao * studio_falloff * skin_tex).clamp(0.0, 1.0);

                        // Natural warm bronze-peach flesh tones (eliminates mustard yellow cast).
                        let c_shadow: Rgb = (0.14, 0.095, 0.078);
                        let c_mid: Rgb = (0.64, 0.48, 0.38);
                        let c_hi: Rgb = (0.93, 0.81, 0.71);
                        let mut skin = if shade < 0.48 {
                            mix(c_shadow, c_mid, shade / 0.48)
                        } else {
                            mix(c_mid, c_hi, (shade - 0.48) / 0.52)
                        };
                        // Dynamic spark rim-light illuminating Adam's fingertip & upper knuckles!
                        let d_tip = (sx - tip_lx).hypot(sy - tip_ly);
                        let tip_lit = (-d_tip * 5.2).exp() * (0.26 + 0.62 * spark_power) * (0.45 + 0.55 * nx.max(0.0));
                        skin = mix(skin, spark_core, tip_lit.clamp(0.0, 0.85));
                        bg = mix(bg, skin, cov);
                    }
                } else if in_hand_y && sx > 0.25 {
                    // Right hand (God) SDF + sculpted 3D alabaster chiaroscuro shading inside right bounding box.
                    let (d, ao) = eval_right(sx, sy);
                    if d < px_aa {
                        let cov = smoothstep(px_aa, -px_aa * 0.7, d);
                        let hc = limb_height(d, 0.064);
                        let hx = limb_height(eval_right(sx + eps, sy).0, 0.064);
                        let hy = limb_height(eval_right(sx, sy + eps).0, 0.064);
                        let gx = (hc - hx) / eps;
                        let gy = (hc - hy) / eps;
                        let n_len = (gx * gx + gy * gy + 2.25).sqrt();
                        let (nx, ny, nzz) = (gx / n_len, gy / n_len, 1.50 / n_len);

                        // Crisp pale ivory top-front studio light + soft chiaroscuro falloff toward outer edge.
                        let key = (nx * 0.20 + ny * -0.74 + nzz * 0.64).clamp(0.0, 1.0);
                        let top_rim = smoothstep(0.14, -0.80, ny) * 0.22;
                        let studio_falloff = smoothstep(edge_ext, 0.68, sx) * 0.52 + 0.48;
                        let skin_tex = 1.0 + (noise(sx * 24.0, sy * 24.0, 509) - 0.5) * 0.045;
                        let shade = ((key * 0.80 + top_rim + 0.08) * ao * studio_falloff * skin_tex).clamp(0.0, 1.0);

                        let c_shadow: Rgb = (0.14, 0.11, 0.095);
                        let c_mid: Rgb = (0.68, 0.58, 0.50);
                        let c_hi: Rgb = (0.98, 0.94, 0.89);
                        let mut skin = if shade < 0.46 {
                            mix(c_shadow, c_mid, shade / 0.46)
                        } else {
                            mix(c_mid, c_hi, (shade - 0.46) / 0.54)
                        };
                        let d_tip = (sx - tip_rx).hypot(sy - tip_ry);
                        let tip_lit = (-d_tip * 5.2).exp() * (0.28 + 0.65 * spark_power) * (0.45 + 0.55 * (-nx).max(0.0));
                        skin = mix(skin, spark_core, tip_lit.clamp(0.0, 0.85));
                        bg = mix(bg, skin, cov);
                    }
                }

                // Subtle electric spark filament arcing across the gap between fingertips!
                if spark_power > 0.08 && sx >= tip_lx - 0.18 && sx <= tip_rx + 0.18 && (-0.25..=0.28).contains(&sy) {
                    let mut min_arc_d = 10.0f32;
                    for si in 0..12 {
                        let (ax, ay) = arc_pts[si];
                        let (bx, by) = arc_pts[si + 1];
                        let abx = bx - ax;
                        let aby = by - ay;
                        let len2 = (abx * abx + aby * aby).max(1e-6);
                        let k = (((sx - ax) * abx + (sy - ay) * aby) / len2).clamp(0.0, 1.0);
                        let dist = (sx - (ax + abx * k)).hypot(sy - (ay + aby * k));
                        if dist < min_arc_d {
                            min_arc_d = dist;
                        }
                    }
                    let core = (-min_arc_d * min_arc_d * 9500.0).exp() * spark_power;
                    let halo = (-min_arc_d * 26.0).exp() * 0.42 * spark_power;
                    bg = mix(bg, spark_col, halo.clamp(0.0, 0.85));
                    bg = mix(bg, spark_core, core.clamp(0.0, 1.0));
                }

                pix[row_off + px] = bg;
            }
        }

        // Gentle floating chiaroscuro stardust / golden ember motes rising in & around the gap!
        let n_motes = 28;
        for mi in 0..n_motes {
            let phase = (t * (0.14 + 0.12 * hash(mi, 1, 521)) + hash(mi, 2, 523)).fract();
            let mx_s = (hash(mi, 3, 527) - 0.5) * 0.95 + (t * 0.9 + mi as f32).sin() * 0.04;
            let my_s = 0.28 - phase * 0.56;
            let sx_p = ((mx_s / (2.0 * aspect) + 0.5) * w).round() as i32;
            let sy_p = ((my_s * 0.5 + 0.5) * h).round() as i32;
            let life = (phase * PI).sin();
            let bright = (0.38 + 0.62 * spark_power) * life;
            if sx_p >= 0 && sy_p >= 0 && (sx_p as usize) < pw && (sy_p as usize) < ph {
                let idx = sy_p as usize * pw + sx_p as usize;
                pix[idx] = mix(pix[idx], spark_core, bright.clamp(0.0, 0.95));
            }
        }

        // Pack into 24-bit half-block terminal cells ('▀').
        out.reserve(cols * rows);
        for ry in 0..rows {
            let r_top = (ry * 2) * pw;
            let r_bot = (ry * 2 + 1) * pw;
            for rx in 0..cols {
                out.push(cell('▀', pix[r_top + rx], pix[r_bot + rx]));
            }
        }
    });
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
            "creation",
            "crimsoneye",
            "eye",
            "fogwalk",
            "mistboat",
            "bloodmoon",
            "sakura",
            "cyberrain",
            "jellyfish",
            "blackhole",
            "galaxy",
            "aurora",
            "stars",
            "fire",
            "lava",
            "aquarium",
            "bars",
            "wave",
            "pipes",
            "globe",
            "donut",
            "cube",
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

    #[test]
    fn mistboat_renders_mist_water_and_silhouette() {
        let i = index_of_id("mistboat").unwrap();
        let mut buf = TerminalBuffer::new(640, 160);
        render_with_aspect(i, &mut buf, 2.5, Some(16.0 / 9.0));
        // Upper sky should be lighter slate-mist than foreground lower water.
        let top_c = buf.cells[8 * 640 + 320].fg;
        let top_lum = (top_c & 0xff) + ((top_c >> 8) & 0xff) + ((top_c >> 16) & 0xff);
        let bot_c = buf.cells[150 * 640 + 80].fg;
        let bot_lum = (bot_c & 0xff) + ((bot_c >> 8) & 0xff) + ((bot_c >> 16) & 0xff);
        assert!(top_lum > bot_lum);
    }
}

