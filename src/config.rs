use std::path::PathBuf;

use crate::desktop::SecondMonitorMode;
use crate::logger;
use crate::renderer::{DisplayMode, FontPreset, IslandContent, IslandSize, IslandStyle, IslandTheme};
use crate::taskbar_fx::TaskbarStyle;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    Ru,
    En,
}

/// Auto-detects default UI language on first launch based on Windows UI language.
pub fn detect_default_lang() -> Lang {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetUserDefaultUILanguage() -> u16;
    }
    let primary = unsafe { GetUserDefaultUILanguage() } & 0x03FF;
    match primary {
        0x19 | 0x22 | 0x23 | 0x28 | 0x2B | 0x2C | 0x37 | 0x3F | 0x40 | 0x42 | 0x43 => Lang::Ru,
        _ => Lang::En,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SleepMode {
    Off,
    Fullscreen,
    Maximized,
    AnyWindow,
}

pub struct AppConfig {
    pub lang: Lang,
    pub script0: Option<PathBuf>,
    pub script1: Option<PathBuf>,
    pub second_mode: SecondMonitorMode,
    pub mode0: DisplayMode,
    pub mode1: DisplayMode,
    pub quality0: FontPreset,
    pub quality1: FontPreset,
    pub fps_cap: u32,
    pub anim_speed: f32,
    pub audio_react: bool,
    pub clock_seconds: bool,
    pub clock_12h: bool,
    pub globe_city: u8,
    pub auto_rotate_mins: u32,
    pub island_smart: bool,
    pub taskbar_style: TaskbarStyle,
    pub sleep_mode0: SleepMode,
    pub sleep_mode1: SleepMode,
    pub inks: Vec<(String, u32)>,
    pub bg: Option<u32>,
    pub desk: Option<u32>,
    pub lyrics: bool,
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
    pub hide_icons: bool,
    pub media_ascii: bool,
    pub media_tint: Option<u32>,
    pub dismissed_update: String,
    pub dismissed_notice: String,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            lang: detect_default_lang(),
            script0: None,
            script1: None,
            second_mode: SecondMonitorMode::Off,
            mode0: DisplayMode::Fullscreen,
            mode1: DisplayMode::Fullscreen,
            quality0: FontPreset::Medium,
            quality1: FontPreset::Medium,
            fps_cap: 30,
            anim_speed: 1.0,
            audio_react: true,
            clock_seconds: false,
            clock_12h: false,
            globe_city: 0,
            auto_rotate_mins: 0,
            island_smart: true,
            taskbar_style: TaskbarStyle::Normal,
            sleep_mode0: SleepMode::Fullscreen,
            sleep_mode1: SleepMode::Fullscreen,
            inks: Vec::new(),
            bg: None,
            desk: None,
            lyrics: true,
            lyric_glow: 100,
            lyric_glow_color: None,
            island0: true,
            island1: true,
            island_size0: IslandSize::Medium,
            island_size1: IslandSize::Medium,
            island_style0: IslandStyle::Pill,
            island_style1: IslandStyle::Pill,
            island_theme0: IslandTheme::Dark,
            island_theme1: IslandTheme::Dark,
            island_content0: IslandContent::Eq,
            island_content1: IslandContent::Eq,
            island_bass0: true,
            island_bass1: true,
            island_auto_hide0: false,
            island_auto_hide1: false,
            hide_icons: false,
            media_ascii: false,
            media_tint: None,
            dismissed_update: String::new(),
            dismissed_notice: String::new(),
        }
    }
}

fn parse_island_size(v: &str) -> IslandSize {
    match v {
        "small" => IslandSize::Small,
        "large" => IslandSize::Large,
        "max" => IslandSize::Max,
        _ => IslandSize::Medium,
    }
}

fn serialize_island_size(s: IslandSize) -> &'static str {
    match s {
        IslandSize::Small => "small",
        IslandSize::Medium => "medium",
        IslandSize::Large => "large",
        IslandSize::Max => "max",
    }
}

fn parse_island_style(v: &str) -> IslandStyle {
    match v {
        "notch" => IslandStyle::Notch,
        _ => IslandStyle::Pill,
    }
}

fn serialize_island_style(s: IslandStyle) -> &'static str {
    match s {
        IslandStyle::Pill => "pill",
        IslandStyle::Notch => "notch",
    }
}

fn parse_island_theme(v: &str) -> IslandTheme {
    match v {
        "adaptive" => IslandTheme::Adaptive,
        "oled" => IslandTheme::Oled,
        _ => IslandTheme::Dark,
    }
}

fn serialize_island_theme(t: IslandTheme) -> &'static str {
    match t {
        IslandTheme::Dark => "dark",
        IslandTheme::Adaptive => "adaptive",
        IslandTheme::Oled => "oled",
    }
}

fn parse_island_content(v: &str) -> IslandContent {
    match v {
        "lyrics" => IslandContent::Lyrics,
        "track" => IslandContent::Track,
        "combo" => IslandContent::Combo,
        _ => IslandContent::Eq,
    }
}

fn serialize_island_content(c: IslandContent) -> &'static str {
    match c {
        IslandContent::Eq => "eq",
        IslandContent::Lyrics => "lyrics",
        IslandContent::Track => "track",
        IslandContent::Combo => "combo",
    }
}

fn parse_display_mode(v: &str) -> DisplayMode {
    match v {
        "cmd" => DisplayMode::CmdWindow,
        _ => DisplayMode::Fullscreen,
    }
}

fn serialize_display_mode(m: DisplayMode) -> &'static str {
    match m {
        DisplayMode::CmdWindow => "cmd",
        DisplayMode::Fullscreen => "fullscreen",
    }
}

fn parse_quality(v: &str) -> FontPreset {
    match v {
        "ultrahd" => FontPreset::UltraHd,
        "high" => FontPreset::Small,
        "base" => FontPreset::Large,
        _ => FontPreset::Medium,
    }
}

fn serialize_quality(q: FontPreset) -> &'static str {
    match q {
        FontPreset::UltraHd => "ultrahd",
        FontPreset::Small => "high",
        FontPreset::Medium => "medium",
        FontPreset::Large => "base",
    }
}

fn parse_sleep_mode(v: &str) -> SleepMode {
    match v {
        "off" => SleepMode::Off,
        "maximized" => SleepMode::Maximized,
        "any" => SleepMode::AnyWindow,
        _ => SleepMode::Fullscreen,
    }
}

fn serialize_sleep_mode(m: SleepMode) -> &'static str {
    match m {
        SleepMode::Off => "off",
        SleepMode::Fullscreen => "fullscreen",
        SleepMode::Maximized => "maximized",
        SleepMode::AnyWindow => "any",
    }
}

fn config_path() -> PathBuf {
    logger::app_data_dir().join("config.ini")
}

pub fn load() -> AppConfig {
    let mut cfg = AppConfig::default();
    let Ok(text) = std::fs::read_to_string(config_path()) else {
        return cfg;
    };

    for line in text.lines() {
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let v = v.trim();
        match k.trim() {
            "lang" => {
                cfg.lang = if v.eq_ignore_ascii_case("en") {
                    Lang::En
                } else {
                    Lang::Ru
                };
            }
            "script0" if !v.is_empty() => {
                let p = PathBuf::from(v);
                if p.is_file() || crate::presets::index_of(&p).is_some() {
                    cfg.script0 = Some(p);
                }
            }
            "script1" if !v.is_empty() => {
                let p = PathBuf::from(v);
                if p.is_file() || crate::presets::index_of(&p).is_some() {
                    cfg.script1 = Some(p);
                }
            }
            "second_mode" => {
                cfg.second_mode = match v {
                    "sync" => SecondMonitorMode::Sync,
                    "independent" => SecondMonitorMode::Independent,
                    _ => SecondMonitorMode::Off,
                };
            }
            "display_mode" => {
                let dm = parse_display_mode(v);
                cfg.mode0 = dm;
                cfg.mode1 = dm;
            }
            "display_mode0" => {
                cfg.mode0 = parse_display_mode(v);
            }
            "display_mode1" => {
                cfg.mode1 = parse_display_mode(v);
            }
            "quality" => {
                let q = parse_quality(v);
                cfg.quality0 = q;
                cfg.quality1 = q;
            }
            "quality0" => {
                cfg.quality0 = parse_quality(v);
            }
            "quality1" => {
                cfg.quality1 = parse_quality(v);
            }
            "fps" => {
                cfg.fps_cap = if v == "60" { 60 } else { 30 };
            }
            "speed" => {
                if let Ok(sp) = v.parse::<f32>() {
                    cfg.anim_speed = sp.clamp(0.25, 2.5);
                }
            }
            "audio_react" => cfg.audio_react = v != "0",
            "clock_seconds" => cfg.clock_seconds = v == "1",
            "clock_12h" => cfg.clock_12h = v == "1",
            "globe_city" => {
                if let Ok(c) = v.parse::<u8>() {
                    cfg.globe_city = c.min(6);
                }
            }
            "auto_rotate" => {
                cfg.auto_rotate_mins = match v {
                    "15" => 15,
                    "30" => 30,
                    "60" => 60,
                    _ => 0,
                };
            }
            "island_smart" => cfg.island_smart = v != "0",
            "taskbar" => {
                cfg.taskbar_style = match v {
                    "clear" => TaskbarStyle::Clear,
                    _ => TaskbarStyle::Normal,
                };
            }
            "bg" => cfg.bg = u32::from_str_radix(v, 16).ok(),
            "lyrics" => cfg.lyrics = v != "0",
            "lyric_glow" => {
                if let Ok(n) = v.parse::<u32>() {
                    cfg.lyric_glow = n.min(200);
                }
            }
            "lyric_glow_color" => cfg.lyric_glow_color = u32::from_str_radix(v, 16).ok(),
            "dynamic_island" => {
                let on = v != "0";
                cfg.island0 = on;
                cfg.island1 = on;
            }
            "dynamic_island0" => cfg.island0 = v != "0",
            "dynamic_island1" => cfg.island1 = v != "0",
            "island_size0" => cfg.island_size0 = parse_island_size(v),
            "island_size1" => cfg.island_size1 = parse_island_size(v),
            "island_style0" => cfg.island_style0 = parse_island_style(v),
            "island_style1" => cfg.island_style1 = parse_island_style(v),
            "island_theme0" => cfg.island_theme0 = parse_island_theme(v),
            "island_theme1" => cfg.island_theme1 = parse_island_theme(v),
            "island_content0" => cfg.island_content0 = parse_island_content(v),
            "island_content1" => cfg.island_content1 = parse_island_content(v),
            "island_bass0" => cfg.island_bass0 = v != "0",
            "island_bass1" => cfg.island_bass1 = v != "0",
            "island_auto_hide0" => cfg.island_auto_hide0 = v == "1",
            "island_auto_hide1" => cfg.island_auto_hide1 = v == "1",
            "desk" => cfg.desk = u32::from_str_radix(v, 16).ok(),
            k if k.starts_with("ink.") => {
                if let Ok(c) = u32::from_str_radix(v, 16) {
                    cfg.inks.push((k[4..].to_string(), c));
                }
            }
            "hide_icons" => cfg.hide_icons = v == "1",
            "media_ascii" => cfg.media_ascii = v == "1",
            "media_tint" => cfg.media_tint = u32::from_str_radix(v, 16).ok(),
            "dismissed_update" => cfg.dismissed_update = v.to_string(),
            "dismissed_notice" => cfg.dismissed_notice = v.to_string(),
            "sleep" => {
                let sm = parse_sleep_mode(v);
                cfg.sleep_mode0 = sm;
                cfg.sleep_mode1 = sm;
            }
            "sleep0" => cfg.sleep_mode0 = parse_sleep_mode(v),
            "sleep1" => cfg.sleep_mode1 = parse_sleep_mode(v),
            _ => {}
        }
    }
    cfg
}

pub fn save(cfg: &AppConfig) {
    let s0 = cfg
        .script0
        .as_ref()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let s1 = cfg
        .script1
        .as_ref()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let second = match cfg.second_mode {
        SecondMonitorMode::Off => "off",
        SecondMonitorMode::Sync => "sync",
        SecondMonitorMode::Independent => "independent",
    };
    let disp0 = serialize_display_mode(cfg.mode0);
    let disp1 = serialize_display_mode(cfg.mode1);
    let qual0 = serialize_quality(cfg.quality0);
    let qual1 = serialize_quality(cfg.quality1);
    let tb = match cfg.taskbar_style {
        TaskbarStyle::Normal => "normal",
        TaskbarStyle::Clear => "clear",
    };

    let sleep0 = serialize_sleep_mode(cfg.sleep_mode0);
    let sleep1 = serialize_sleep_mode(cfg.sleep_mode1);

    let lang = match cfg.lang {
        Lang::Ru => "ru",
        Lang::En => "en",
    };

    let mut body = format!(
        "lang={}\nscript0={}\nscript1={}\nsecond_mode={}\ndisplay_mode0={}\ndisplay_mode1={}\nquality0={}\nquality1={}\nfps={}\nspeed={:.2}\naudio_react={}\nclock_seconds={}\nclock_12h={}\nglobe_city={}\nauto_rotate={}\nisland_smart={}\ntaskbar={}\nsleep0={}\nsleep1={}\nhide_icons={}\n",
        lang, s0, s1, second, disp0, disp1, qual0, qual1, cfg.fps_cap,
        cfg.anim_speed.clamp(0.25, 2.5),
        cfg.audio_react as u8,
        cfg.clock_seconds as u8,
        cfg.clock_12h as u8,
        cfg.globe_city.min(6),
        cfg.auto_rotate_mins,
        cfg.island_smart as u8,
        tb, sleep0, sleep1,
        cfg.hide_icons as u8
    );
    if let Some(c) = cfg.bg {
        body.push_str(&format!("bg={:06x}\n", c));
    }
    body.push_str(if cfg.lyrics { "lyrics=1\n" } else { "lyrics=0\n" });
    body.push_str(&format!("lyric_glow={}\n", cfg.lyric_glow.min(200)));
    if let Some(c) = cfg.lyric_glow_color {
        body.push_str(&format!("lyric_glow_color={:06x}\n", c));
    }
    body.push_str(if cfg.island0 { "dynamic_island0=1\n" } else { "dynamic_island0=0\n" });
    body.push_str(if cfg.island1 { "dynamic_island1=1\n" } else { "dynamic_island1=0\n" });
    body.push_str(&format!(
        "island_size0={}\nisland_size1={}\nisland_style0={}\nisland_style1={}\nisland_theme0={}\nisland_theme1={}\nisland_content0={}\nisland_content1={}\nisland_bass0={}\nisland_bass1={}\nisland_auto_hide0={}\nisland_auto_hide1={}\n",
        serialize_island_size(cfg.island_size0),
        serialize_island_size(cfg.island_size1),
        serialize_island_style(cfg.island_style0),
        serialize_island_style(cfg.island_style1),
        serialize_island_theme(cfg.island_theme0),
        serialize_island_theme(cfg.island_theme1),
        serialize_island_content(cfg.island_content0),
        serialize_island_content(cfg.island_content1),
        cfg.island_bass0 as u8,
        cfg.island_bass1 as u8,
        cfg.island_auto_hide0 as u8,
        cfg.island_auto_hide1 as u8,
    ));
    if cfg.media_ascii {
        body.push_str("media_ascii=1\n");
    }
    if let Some(c) = cfg.media_tint {
        body.push_str(&format!("media_tint={:06x}\n", c));
    }
    if !cfg.dismissed_update.is_empty() {
        body.push_str(&format!("dismissed_update={}\n", cfg.dismissed_update));
    }
    if !cfg.dismissed_notice.is_empty() {
        body.push_str(&format!("dismissed_notice={}\n", cfg.dismissed_notice));
    }
    if let Some(c) = cfg.desk {
        body.push_str(&format!("desk={:06x}
", c));
    }
    for (id, c) in &cfg.inks {
        body.push_str(&format!("ink.{}={:06x}\n", id, c));
    }
    let _ = std::fs::write(config_path(), body);
}
