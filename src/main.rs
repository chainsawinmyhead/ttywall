#![windows_subsystem = "windows"]

mod audio;
mod earth;
mod config;
mod lyrics;
mod media;
mod vsync;
mod conpty;
mod desktop;
mod logger;
mod loop_cache;
mod panel;
mod presets;
mod renderer;
mod taskbar_fx;
mod terminal;
mod tray;
mod updates;
mod welcome;
mod widget;

use std::cell::RefCell;
use std::mem::{size_of, zeroed};
use std::path::PathBuf;
use std::ptr::null;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use windows_sys::Win32::Foundation::{
    BOOL, CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HINSTANCE, HWND, LPARAM, LRESULT,
    POINT, RECT, WPARAM,
};
use windows_sys::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows_sys::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, ScreenToClient, PAINTSTRUCT};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::{CreateMutexW, GetCurrentProcess, SetProcessWorkingSetSize};
use windows_sys::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow, SetProcessDpiAwarenessContext,
};
use windows_sys::Win32::UI::Shell::{DragAcceptFiles, DragFinish, DragQueryFileW, HDROP};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyWindow, DispatchMessageW, EnumWindows, FindWindowW,
    BringWindowToTop, GetClassNameW, GetCursorPos, HWND_NOTOPMOST, HWND_TOPMOST, SWP_NOMOVE, GetWindowLongW, GWL_EXSTYLE, IsIconic, IsZoomed, GetMessageW, GetWindowRect, HICON, HTCAPTION,
    HTTRANSPARENT, ICON_BIG, ICON_SMALL, IDC_ARROW, IsWindow, IsWindowVisible, KillTimer,
    LoadCursorW, MA_NOACTIVATE, MSG, PostQuitMessage, RegisterClassExW, RegisterWindowMessageW,
    SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SW_HIDE, SW_SHOW, SendMessageW,
    SetForegroundWindow, SetTimer, SetWindowPos, ShowWindow, TranslateMessage, WM_CAPTURECHANGED, WM_CLOSE,
    WM_DESTROY, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_DROPFILES, WM_ERASEBKGND, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_NCHITTEST, WM_NCLBUTTONDOWN, WM_PAINT,
    WM_SETICON, WM_SETTINGCHANGE, WM_SIZE, WM_TIMER, WM_KEYDOWN, WM_MOUSEWHEEL, GetClientRect, SetLayeredWindowAttributes, LWA_ALPHA, WS_EX_LAYERED, WNDCLASSEXW, WS_CLIPCHILDREN,
    WS_EX_APPWINDOW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT, WS_POPUP,
};

use config::{AppConfig, Lang, SleepMode};
use conpty::{ConPtySession, WM_APP_SCRIPT_EXITED};
use desktop::{DesktopLayout, MonitorInfo, SecondMonitorMode, WorkerTarget};
use loop_cache::{LoopState, RamLoopCache};
use panel::{ControlPanel, PanelCommand, PanelView};
use renderer::{
    DisplayMode, FontPreset, GdiRenderer, IslandContent, IslandSize, IslandStyle, IslandTheme,
    LyricStyle, MonitorRenderSlot,
};
use taskbar_fx::TaskbarStyle;
use terminal::TerminalBuffer;
use updates::{UpdateSnapshot, Updater, WM_APP_UPDATE, WPARAM_UPDATE_RESTART};
use widget::{TaskbarWidget, WM_APP_TRAY};

const TIMER_FRAME: usize = 1;
const TIMER_WATCHDOG: usize = 2;
const TIMER_TASKBAR_FX: usize = 3;
const TIMER_CARET: usize = 5;
const TIMER_PANEL: usize = 6;
const WATCHDOG_INTERVAL_MS: u32 = 500;
const TASKBAR_FX_INTERVAL_MS: u32 = 5000;

fn frame_interval_for_fps(fps: u32) -> u32 {
    if fps >= 60 { 16 } else { 33 }
}

fn write_fps_file(fps: u32) {
    let path = logger::app_data_dir().join("fps.txt");
    let _ = std::fs::write(path, fps.to_string());
}

#[derive(Clone)]
enum NativeSource {
    Preset(usize),
    Media(PathBuf),
}

struct AppState {
    hinst: HINSTANCE,
    controller_hwnd: HWND,
    wallpaper_hwnd: HWND,
    icon_big: HICON,
    icon_small: HICON,
    owns_big: bool,
    owns_small: bool,

    monitors: Vec<MonitorInfo>,
    worker: Option<WorkerTarget>,
    layout: DesktopLayout,

    wallpapers_dir: PathBuf,
    scripts_cache: Vec<PathBuf>,
    script_mon0: Option<PathBuf>,
    script_mon1: Option<PathBuf>,

    second_mode: SecondMonitorMode,
    lang: Lang,
    mode0: DisplayMode,
    mode1: DisplayMode,
    font_preset0: FontPreset,
    font_preset1: FontPreset,
    fps_cap: u32,
    anim_speed: f32,
    audio_react: bool,
    clock_seconds: bool,
    clock_12h: bool,
    globe_city: u8,
    auto_rotate_mins: u32,
    auto_rotate_last: Instant,
    island_smart: bool,
    title_slot: u8,
    taskbar_style: TaskbarStyle,
    user_paused: bool,
    auto_paused0: bool,
    auto_paused1: bool,
    sleep_mode0: SleepMode,
    sleep_mode1: SleepMode,
    native0: Option<(NativeSource, Instant, f32)>,
    native1: Option<(NativeSource, Instant, f32)>,
    panel_fade: Option<(Instant, bool, u8)>,
    panel_alpha: u8,
    panel_timer_active: bool,
    sleep_cause: [HWND; 2],
    minimizing: Option<(HWND, Instant)>,
    last_sleep_check: Instant,
    pause_started: [Option<Instant>; 2],
    inks: Vec<(String, u32)>,
    bg: Option<u32>,
    desk: Option<u32>,
    lyrics: lyrics::Lyrics,
    lyrics_on: bool,
    lyric_glow: u32,
    lyric_glow_color: Option<u32>,
    island0: bool,
    island1: bool,
    island_size0: IslandSize,
    island_size1: IslandSize,
    island_style0: IslandStyle,
    island_style1: IslandStyle,
    island_theme0: IslandTheme,
    island_theme1: IslandTheme,
    island_content0: IslandContent,
    island_content1: IslandContent,
    island_bass0: bool,
    island_bass1: bool,
    island_auto_hide0: bool,
    island_auto_hide1: bool,
    lyric_line: Option<lyrics::LyricState>,
    track_label: Option<String>,
    media_playing: bool,
    track_progress: Option<f32>,
    vsync: Option<vsync::Vsync>,
    hide_icons: bool,
    media_ascii: bool,
    media_tint: Option<u32>,
    updater: Option<Updater>,
    update_snap: UpdateSnapshot,
    dismissed_update: String,
    dismissed_notice: String,
    eye_gaze: [(f32, f32); 2],
    audio: Option<audio::AudioMeter>,
    audio_bands: audio::AudioBands,

    buf0: Arc<Mutex<TerminalBuffer>>,
    buf1: Arc<Mutex<TerminalBuffer>>,
    sess0: Option<ConPtySession>,
    sess1: Option<ConPtySession>,
    loop0: RamLoopCache,
    loop1: RamLoopCache,

    renderer: GdiRenderer,
    panel: ControlPanel,
    widget: TaskbarWidget,
    welcome_started: Option<Instant>,
    force_redraw: bool,
    frame_timer_active: bool,
    msg_taskbar_created: u32,
}

thread_local! {
    static APP: RefCell<Option<AppState>> = const { RefCell::new(None) };
}

impl AppState {
    #[inline]
    fn effective_paused_mon(&self, mon_idx: usize) -> bool {
        if mon_idx == 1 {
            self.second_mode == SecondMonitorMode::Off
                || self.monitors.len() < 2
                || self.user_paused
                || self.auto_paused1
        } else {
            self.user_paused || self.auto_paused0
        }
    }

    #[inline]
    fn any_awake(&self) -> bool {
        self.welcome_started.is_some()
            || !self.effective_paused_mon(0)
            || (self.second_mode != SecondMonitorMode::Off
                && self.monitors.len() >= 2
                && !self.effective_paused_mon(1))
    }

    #[inline]
    fn effective_paused_gen(&self) -> (bool, bool) {
        let sync_split = self.second_mode == SecondMonitorMode::Sync && self.monitors.len() >= 2;
        let p0 = if sync_split {
            self.effective_paused_mon(0) && self.effective_paused_mon(1)
        } else {
            self.effective_paused_mon(0)
        };
        let p1 = self.effective_paused_mon(1);
        (p0, p1)
    }

    #[inline]
    fn any_island_on(&self) -> bool {
        (!self.effective_paused_mon(0) && self.island0)
            || (!self.effective_paused_mon(1) && self.island1)
    }

    #[inline]
    fn eff_font0(&self) -> FontPreset {
        if self.welcome_started.is_some() {
            FontPreset::Medium
        } else {
            self.font_preset0
        }
    }

    #[inline]
    fn island_visible0(&self) -> bool {
        self.island0 && (!self.island_auto_hide0 || (self.media_playing && self.track_label.is_some()))
    }

    #[inline]
    fn island_visible1(&self) -> bool {
        self.island1 && (!self.island_auto_hide1 || (self.media_playing && self.track_label.is_some()))
    }

    #[inline]
    fn eff_island_content(&self, raw: IslandContent) -> IslandContent {
        if self.island_smart
            && matches!(raw, IslandContent::Lyrics | IslandContent::Combo)
            && self.lyric_line.is_none()
        {
            return IslandContent::Eq;
        }
        raw
    }

    fn sync_lyrics_mode(&mut self) {
        let m0_awake = !self.effective_paused_mon(0);
        let m1_on = self.second_mode != SecondMonitorMode::Off && self.monitors.len() >= 2;
        let m1_awake = m1_on && !self.effective_paused_mon(1);
        let want_lyrics = (self.lyrics_on && (m0_awake || m1_awake))
            || (m0_awake && self.island0 && matches!(self.island_content0, IslandContent::Lyrics | IslandContent::Combo))
            || (m1_awake && self.island1 && matches!(self.island_content1, IslandContent::Lyrics | IslandContent::Combo));
        let want_media = want_lyrics
            || (m0_awake && self.mode0 == DisplayMode::CmdWindow)
            || (m1_awake && self.mode1 == DisplayMode::CmdWindow)
            || (m0_awake && self.island0 && (self.island_content0 != IslandContent::Eq || self.island_auto_hide0))
            || (m1_awake && self.island1 && (self.island_content1 != IslandContent::Eq || self.island_auto_hide1));
        self.lyrics.set_mode(want_media, want_lyrics);
        self.lyric_line = if want_lyrics && !self.user_paused { self.lyrics.current() } else { None };
        self.track_label = if want_media { self.lyrics.track_label() } else { None };
        let (mp, prog) = if want_media { self.lyrics.playback_progress() } else { (false, None) };
        self.media_playing = mp;
        self.track_progress = prog;
    }

    fn finish_welcome(&mut self) {
        if self.welcome_started.take().is_some() {
            self.sync_layout_and_resize();
        }
    }

    fn sync_session_pause(&mut self) {
        let (p0, p1) = self.effective_paused_gen();
        if p0 {
            self.pause_started[0].get_or_insert_with(Instant::now);
        } else if self.pause_started[0].take().is_some() {
            if let Some(n) = &mut self.native0 {
                n.1 = Instant::now();
            }
        }
        if p1 {
            self.pause_started[1].get_or_insert_with(Instant::now);
        } else if self.pause_started[1].take().is_some() {
            if let Some(n) = &mut self.native1 {
                n.1 = Instant::now();
            }
        }

        if let Some(s0) = &self.sess0 {
            s0.set_paused(p0);
        }
        if let Some(s1) = &self.sess1 {
            s1.set_paused(p1);
        }
        self.loop0.set_paused(p0);
        self.loop1.set_paused(p1);
        self.sync_lyrics_mode();
        self.update_frame_timer();
    }

    fn update_frame_timer(&mut self) {
        if self.controller_hwnd == 0 {
            return;
        }
        let should_run = self.any_awake();
        unsafe {
            if should_run && !self.frame_timer_active {
                SetTimer(
                    self.controller_hwnd,
                    TIMER_FRAME,
                    frame_interval_for_fps(self.fps_cap),
                    None,
                );
                self.frame_timer_active = true;
            } else if !should_run && self.frame_timer_active {
                KillTimer(self.controller_hwnd, TIMER_FRAME);
                self.frame_timer_active = false;
            }
        }
    }

    fn save_config(&self) {
        let cfg = AppConfig {
            lang: self.lang,
            script0: self.script_mon0.clone(),
            script1: self.script_mon1.clone(),
            second_mode: self.second_mode,
            mode0: self.mode0,
            mode1: self.mode1,
            quality0: self.font_preset0,
            quality1: self.font_preset1,
            fps_cap: self.fps_cap,
            anim_speed: self.anim_speed,
            audio_react: self.audio_react,
            clock_seconds: self.clock_seconds,
            clock_12h: self.clock_12h,
            globe_city: self.globe_city,
            auto_rotate_mins: self.auto_rotate_mins,
            island_smart: self.island_smart,
            taskbar_style: self.taskbar_style,
            sleep_mode0: self.sleep_mode0,
            sleep_mode1: self.sleep_mode1,
            inks: self.inks.clone(),
            bg: self.bg,
            desk: self.desk,
            lyrics: self.lyrics_on,
            lyric_glow: self.lyric_glow,
            lyric_glow_color: self.lyric_glow_color,
            island0: self.island0,
            island1: self.island1,
            island_size0: self.island_size0,
            island_size1: self.island_size1,
            island_style0: self.island_style0,
            island_style1: self.island_style1,
            island_theme0: self.island_theme0,
            island_theme1: self.island_theme1,
            island_content0: self.island_content0,
            island_content1: self.island_content1,
            island_bass0: self.island_bass0,
            island_bass1: self.island_bass1,
            island_auto_hide0: self.island_auto_hide0,
            island_auto_hide1: self.island_auto_hide1,
            hide_icons: self.hide_icons,
            media_ascii: self.media_ascii,
            media_tint: self.media_tint,
            dismissed_update: self.dismissed_update.clone(),
            dismissed_notice: self.dismissed_notice.clone(),
        };
        config::save(&cfg);
    }

    fn update_eye_gaze(&mut self, mon_idx: usize, dt: f32) {
        let Some(m) = self.monitors.get(mon_idx) else { return };
        let mut pt: POINT = unsafe { zeroed() };
        if unsafe { GetCursorPos(&mut pt) } == 0 {
            return;
        }
        let r = m.rect_screen;
        let cx = (r.left + r.right) as f32 * 0.5;
        let cy = (r.top + r.bottom) as f32 * 0.5;
        let hw = ((r.right - r.left) as f32 * 0.5).max(1.0);
        let hh = ((r.bottom - r.top) as f32 * 0.5).max(1.0);
        let tx = ((pt.x as f32 - cx) / hw).clamp(-1.0, 1.0);
        let ty = ((pt.y as f32 - cy) / hh).clamp(-1.0, 1.0);
        let k = 1.0 - (-dt * 12.0).exp();
        let g = &mut self.eye_gaze[mon_idx.min(1)];
        g.0 += (tx - g.0) * k;
        g.1 += (ty - g.1) * k;
        presets::set_cursor(g.0, g.1);
    }

    fn refresh_scripts(&mut self) {
        self.scripts_cache = tray::scan_bat_scripts(&self.wallpapers_dir);
    }

    fn attach_wallpaper_window(&mut self) {
        unsafe {
            if self.wallpaper_hwnd != 0 && IsWindow(self.wallpaper_hwnd) != 0 {
                DestroyWindow(self.wallpaper_hwnd);
                self.wallpaper_hwnd = 0;
            }

            let cls = tray::to_wide("TtyWallCanvasClass");
            let title = tray::to_wide("ttywall-canvas");
            let hwnd = CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT,
                cls.as_ptr(),
                title.as_ptr(),
                WS_POPUP,
                0,
                0,
                800,
                600,
                0,
                0,
                self.hinst,
                null(),
            );
            if hwnd == 0 {
                logger::error("Failed to create wallpaper canvas window");
                return;
            }
            self.wallpaper_hwnd = hwnd;

            self.monitors = desktop::enumerate_monitors();
            self.worker = desktop::find_or_create_worker_w();
            if let Some(target) = self.worker {
                self.layout = desktop::attach_to_worker(hwnd, target, &self.monitors);
            } else {
                self.layout = desktop::compute_layout(0, &self.monitors);
                logger::warn("WorkerW unavailable; desktop layout computed without WorkerW parent");
            }

            let dpi = GetDpiForWindow(hwnd).max(96);
            self.renderer
                .ensure_fonts(hwnd, self.eff_font0(), self.font_preset1, dpi);
            self.renderer.invalidate_cache();
            self.resize_buffers_and_sessions();
            self.redraw_now();
        }
    }

    fn sync_layout_and_resize(&mut self) {
        if self.wallpaper_hwnd == 0 {
            return;
        }
        self.monitors = desktop::enumerate_monitors();
        let host = self.worker.map_or(0, |w| w.host);
        let new_layout = desktop::compute_layout(host, &self.monitors);
        let layout_changed = new_layout.host_x != self.layout.host_x
            || new_layout.host_y != self.layout.host_y
            || new_layout.width != self.layout.width
            || new_layout.height != self.layout.height
            || new_layout.monitors.len() != self.layout.monitors.len()
            || new_layout.monitors.iter().zip(self.layout.monitors.iter()).any(|(a, b)| {
                a.monitor_rect.left != b.monitor_rect.left
                    || a.monitor_rect.top != b.monitor_rect.top
                    || a.monitor_rect.right != b.monitor_rect.right
                    || a.monitor_rect.bottom != b.monitor_rect.bottom
                    || a.work_rect.left != b.work_rect.left
                    || a.work_rect.top != b.work_rect.top
                    || a.work_rect.right != b.work_rect.right
                    || a.work_rect.bottom != b.work_rect.bottom
            });
        self.layout = new_layout;

        unsafe {
            if layout_changed {
                SetWindowPos(
                    self.wallpaper_hwnd,
                    0,
                    self.layout.host_x,
                    self.layout.host_y,
                    self.layout.width,
                    self.layout.height,
                    SWP_NOACTIVATE | SWP_NOZORDER | SWP_ASYNCWINDOWPOS,
                );
            }
            let dpi = GetDpiForWindow(self.wallpaper_hwnd).max(96);
            self.renderer.ensure_fonts(
                self.wallpaper_hwnd,
                self.eff_font0(),
                self.font_preset1,
                dpi,
            );
        }

        self.resize_buffers_and_sessions();
        self.renderer.invalidate_cache();
        self.redraw_now();
        self.invalidate_panel();
    }

    fn resize_buffers_and_sessions(&mut self) {
        let mut relaunch0: Option<PathBuf> = None;
        let mut relaunch1: Option<PathBuf> = None;
        if let Some(m0) = self.layout.monitors.first() {
            let (c0, r0) = self.renderer.compute_grid_for_monitor(0, self.mode0, m0);
            if let Ok(mut b0) = self.buf0.lock() {
                b0.resize(c0 as usize, r0 as usize);
            }
            if let Some(s0) = &self.sess0 {
                s0.resize(c0, r0);
            }
            if self.loop0.state != LoopState::Disabled
                && (c0 as usize != self.loop0.cols || r0 as usize != self.loop0.rows)
            {
                if self.loop0.state == LoopState::Playing && self.welcome_started.is_none() {
                    relaunch0 = self.script_mon0.clone();
                } else if let Some(p0) = &self.script_mon0 {
                    self.loop0
                        .reset_for_script(p0, c0 as usize, r0 as usize, self.fps_cap);
                }
            }
        }
        if self.second_mode == SecondMonitorMode::Independent && self.layout.monitors.len() >= 2 {
            let m1 = &self.layout.monitors[1];
            let (c1, r1) = self.renderer.compute_grid_for_monitor(1, self.mode1, m1);
            if let Ok(mut b1) = self.buf1.lock() {
                b1.resize(c1 as usize, r1 as usize);
            }
            if let Some(s1) = &self.sess1 {
                s1.resize(c1, r1);
            }
            if self.loop1.state != LoopState::Disabled
                && (c1 as usize != self.loop1.cols || r1 as usize != self.loop1.rows)
            {
                if self.loop1.state == LoopState::Playing && self.welcome_started.is_none() {
                    relaunch1 = self.script_mon1.clone();
                } else if let Some(p1) = &self.script_mon1 {
                    self.loop1
                        .reset_for_script(p1, c1 as usize, r1 as usize, self.fps_cap);
                }
            }
        }
        if let Some(p0) = relaunch0 {
            self.launch_script_on_monitor(0, p0);
        }
        if let Some(p1) = relaunch1 {
            self.launch_script_on_monitor(1, p1);
        }
    }

    fn launch_script_on_monitor(&mut self, mon_idx: usize, path: PathBuf) {
        let (paused0, paused1) = self.effective_paused_gen();
        if mon_idx == 1 {
            if let Some(mut old) = self.sess1.take() {
                old.stop();
            }
            self.script_mon1 = Some(path.clone());
            let (cols, rows) = if let Some(m1) = self.layout.monitors.get(1) {
                self.renderer.compute_grid_for_monitor(1, self.mode1, m1)
            } else {
                (144, 62)
            };
            if let Ok(mut b1) = self.buf1.lock() {
                b1.reset_for_new_script(cols as usize, rows as usize);
            }
            self.native1 = if let Some(i) = presets::index_of(&path) {
                Some((NativeSource::Preset(i), Instant::now(), 0.0))
            } else if media::is_media_file(&path) {
                media::invalidate(&path);
                let _ = media::get_or_load(&path);
                Some((NativeSource::Media(path.clone()), Instant::now(), 0.0))
            } else {
                None
            };
            if self.native1.is_some() {
                self.loop1.disable();
            } else {
            self.loop1
                .reset_for_script(&path, cols as usize, rows as usize, self.fps_cap);
            match ConPtySession::spawn(
                &path,
                cols,
                rows,
                Arc::clone(&self.buf1),
                self.controller_hwnd,
            ) {
                Ok(s) => {
                    s.set_paused(paused1);
                    self.sess1 = Some(s);
                }
                Err(e) => {
                    self.loop1.disable();
                    logger::error(&format!("Failed mon2 script '{}': {}", path.display(), e));
                    if let Ok(mut b1) = self.buf1.lock() {
                        b1.set_status_banner(Some(format!("Error: {}", e)));
                    }
                }
            }
            }
        } else {
            if let Some(mut old) = self.sess0.take() {
                old.stop();
            }
            self.script_mon0 = Some(path.clone());
            let (cols, rows) = if let Some(m0) = self.layout.monitors.first() {
                self.renderer.compute_grid_for_monitor(0, self.mode0, m0)
            } else {
                (144, 62)
            };
            if let Ok(mut b0) = self.buf0.lock() {
                b0.reset_for_new_script(cols as usize, rows as usize);
            }
            self.native0 = if let Some(i) = presets::index_of(&path) {
                Some((NativeSource::Preset(i), Instant::now(), 0.0))
            } else if media::is_media_file(&path) {
                media::invalidate(&path);
                let _ = media::get_or_load(&path);
                Some((NativeSource::Media(path.clone()), Instant::now(), 0.0))
            } else {
                None
            };
            if self.native0.is_some() {
                self.loop0.disable();
            } else {
            self.loop0
                .reset_for_script(&path, cols as usize, rows as usize, self.fps_cap);
            match ConPtySession::spawn(
                &path,
                cols,
                rows,
                Arc::clone(&self.buf0),
                self.controller_hwnd,
            ) {
                Ok(s) => {
                    s.set_paused(paused0);
                    self.sess0 = Some(s);
                }
                Err(e) => {
                    self.loop0.disable();
                    logger::error(&format!("Failed mon1 script '{}': {}", path.display(), e));
                    if let Ok(mut b0) = self.buf0.lock() {
                        b0.set_status_banner(Some(format!("Error: {}", e)));
                    }
                }
            }
            }
        }

        self.renderer.invalidate_cache();
        self.force_redraw = true;
        self.redraw_now();
        self.invalidate_panel();
    }

    fn set_second_monitor_mode(&mut self, next: SecondMonitorMode) {
        if self.second_mode == next {
            return;
        }
        self.second_mode = next;
        if next != SecondMonitorMode::Independent {
            if let Some(mut s1) = self.sess1.take() {
                s1.stop();
            }
            self.loop1.disable();
        }
        self.sync_layout_and_resize();
        if next == SecondMonitorMode::Independent
            && self.layout.monitors.len() >= 2
            && self.welcome_started.is_none()
        {
            let p1 = self
                .script_mon1
                .clone()
                .or_else(|| self.script_mon0.clone())
                .or_else(|| pick_initial_script(&self.scripts_cache));
            if let Some(p) = p1 {
                self.launch_script_on_monitor(1, p);
            }
        }
        self.update_sleep();
        self.sync_lyrics_mode();
        self.save_config();
        self.invalidate_panel();
    }

    fn redraw_now(&mut self) {
        if self.wallpaper_hwnd == 0 {
            return;
        }
        self.force_redraw = false;
        let lyric = self.lyric_line.clone();
        let track_lbl = self.track_label.clone();
        let second_mode = self.second_mode;
        let paused = self.user_paused;
        let lyric_style = LyricStyle {
            glow_pct: self.lyric_glow,
            glow_color: self.lyric_glow_color,
        };

        let mut b0 = self.buf0.lock().unwrap();
        let mut b1_guard = if second_mode == SecondMonitorMode::Independent
            && self.layout.monitors.len() >= 2
        {
            Some(self.buf1.lock().unwrap())
        } else {
            None
        };

        let slot0 = MonitorRenderSlot {
            buf: &b0,
            track_label: track_lbl.as_deref(),
            track_progress: self.track_progress,
            lyric: lyric.as_ref().map(|l| l.text.as_str()),
            lyric_track: lyric.as_ref().map(|l| l.track.as_str()),
            lyric_sung: lyric.as_ref().map_or(0.0, |l| l.sung_chars),
            lyric_note: lyric.as_ref().is_some_and(|l| l.is_note),
            media_playing: self.media_playing,
            titlebar_lyrics: self.lyrics_on,
            island_on: self.island_visible0(),
            island_size: self.island_size0,
            island_style: self.island_style0,
            island_theme: self.island_theme0,
            island_content: self.eff_island_content(self.island_content0),
            island_bass: self.island_bass0,
            bass: self.audio_bands.bass,
            bass_punch: self.audio_bands.bass_punch,
            mid: self.audio_bands.mid,
            high: self.audio_bands.high,
            paused,
            mode: self.mode0,
        };
        let slot1_opt = b1_guard.as_ref().map(|b1| MonitorRenderSlot {
            buf: b1,
            track_label: track_lbl.as_deref(),
            track_progress: self.track_progress,
            lyric: lyric.as_ref().map(|l| l.text.as_str()),
            lyric_track: lyric.as_ref().map(|l| l.track.as_str()),
            lyric_sung: lyric.as_ref().map_or(0.0, |l| l.sung_chars),
            lyric_note: lyric.as_ref().is_some_and(|l| l.is_note),
            media_playing: self.media_playing,
            titlebar_lyrics: self.lyrics_on,
            island_on: self.island_visible1(),
            island_size: self.island_size1,
            island_style: self.island_style1,
            island_theme: self.island_theme1,
            island_content: self.eff_island_content(self.island_content1),
            island_bass: self.island_bass1,
            bass: self.audio_bands.bass,
            bass_punch: self.audio_bands.bass_punch,
            mid: self.audio_bands.mid,
            high: self.audio_bands.high,
            paused,
            mode: self.mode1,
        });

        let awake = [
            !self.effective_paused_mon(0),
            !self.effective_paused_mon(1),
        ];
        let dirty_rects = self.renderer.render_multi(
            self.wallpaper_hwnd,
            &self.layout,
            second_mode,
            self.mode1,
            self.island_visible1(),
            self.island_size1,
            self.island_style1,
            self.island_theme1,
            self.eff_island_content(self.island_content1),
            self.island_bass1,
            lyric_style,
            awake,
            true,
            &slot0,
            slot1_opt.as_ref(),
        );
        if !dirty_rects.is_empty() {
            b0.clear_dirty();
            if let Some(b1) = b1_guard.as_deref_mut() {
                b1.clear_dirty();
            }
            if let Some(s0) = &self.sess0 {
                s0.clear_pending_draw();
            }
            if let Some(s1) = &self.sess1 {
                s1.clear_pending_draw();
            }
            unsafe {
                for rc in dirty_rects {
                    InvalidateRect(self.wallpaper_hwnd, rc, 0);
                }
            }
        }
    }

    fn on_frame_tick(&mut self) {
        // 1. CMD Welcome Animation phase (runs on every launch)
        if let Some(start) = self.welcome_started {
            let elapsed = start.elapsed().as_secs_f64();
            if elapsed < welcome::WELCOME_DURATION_SECS {
                if let Ok(mut b0) = self.buf0.lock() {
                    welcome::render_welcome_frame(&mut b0, elapsed, self.lang);
                }
                self.redraw_now();
                return;
            } else {
                self.finish_welcome();
                if let Some(p0) = self
                    .script_mon0
                    .clone()
                    .or_else(|| pick_initial_script(&self.scripts_cache))
                {
                    self.launch_script_on_monitor(0, p0);
                }
                if self.second_mode == SecondMonitorMode::Independent
                    && self.layout.monitors.len() >= 2
                {
                    if let Some(p1) = self
                        .script_mon1
                        .clone()
                        .or_else(|| self.script_mon0.clone())
                        .or_else(|| pick_initial_script(&self.scripts_cache))
                    {
                        self.launch_script_on_monitor(1, p1);
                    }
                }
                self.update_frame_timer();
            }
        }

        // 2. Skip terminal rendering work when all active monitors are paused
        if !self.any_awake() || self.wallpaper_hwnd == 0 {
            return;
        }

        let second_mode = self.second_mode;
        let has_m1 = second_mode != SecondMonitorMode::Off && self.layout.monitors.len() >= 2;
        let has_indep_m1 =
            second_mode == SecondMonitorMode::Independent && self.layout.monitors.len() >= 2;
        let run0 = !self.effective_paused_mon(0);
        let run1 = has_m1 && !self.effective_paused_mon(1);
        let run_gen0 = run0 || (second_mode == SecondMonitorMode::Sync && run1);
        let run_gen1 = has_indep_m1 && run1;
        let awake = [run0, run1];

        let playing0 = run_gen0 && self.loop0.state == LoopState::Playing;
        let playing1 = run_gen1 && self.loop1.state == LoopState::Playing;
        let now = Instant::now();
        if !self.user_paused && self.welcome_started.is_none() && self.auto_rotate_mins > 0 && run0 {
            let interval = std::time::Duration::from_secs(self.auto_rotate_mins as u64 * 60);
            if now.duration_since(self.auto_rotate_last) >= interval {
                self.auto_rotate_last = now;
                let mut pool: Vec<PathBuf> = (0..presets::PRESETS.len()).map(presets::path_for).collect();
                pool.extend(self.scripts_cache.iter().cloned());
                if !pool.is_empty() {
                    let next_for = |cur: Option<&PathBuf>| -> PathBuf {
                        let idx = cur
                            .and_then(|c| pool.iter().position(|p| p == c))
                            .map_or(0, |i| (i + 1) % pool.len());
                        pool[idx].clone()
                    };
                    let n0 = next_for(self.script_mon0.as_ref());
                    self.launch_script_on_monitor(0, n0);
                    if has_indep_m1 {
                        let n1 = next_for(self.script_mon1.as_ref());
                        self.launch_script_on_monitor(1, n1);
                    }
                    self.save_config();
                    self.invalidate_panel();
                }
            }
        }
        let bars = |n: Option<&(NativeSource, Instant, f32)>| {
            n.is_some_and(|(src, _, _)| matches!(src, NativeSource::Preset(i) if matches!(presets::PRESETS[*i].0, "bars" | "wave")))
        };
        let reactive = |n: Option<&(NativeSource, Instant, f32)>| {
            n.is_some_and(|(src, _, _)| matches!(src, NativeSource::Preset(i) if presets::is_audio_reactive_preset(presets::PRESETS[*i].0)))
        };
        let need_bars = (run_gen0 && bars(self.native0.as_ref())) || (run_gen1 && bars(self.native1.as_ref()));
        let need_reactive = self.audio_react && ((run_gen0 && reactive(self.native0.as_ref())) || (run_gen1 && reactive(self.native1.as_ref())));
        let isl0_vis = self.island_visible0();
        let isl1_vis = self.island_visible1();
        let eff_ic0 = self.eff_island_content(self.island_content0);
        let eff_ic1 = self.eff_island_content(self.island_content1);
        let need_island_audio = (run0 && isl0_vis && (matches!(eff_ic0, IslandContent::Eq | IslandContent::Combo) || self.island_bass0))
            || (run1 && isl1_vis && (matches!(eff_ic1, IslandContent::Eq | IslandContent::Combo) || self.island_bass1));
        if need_bars || need_reactive || need_island_audio {
            let bands = self.audio.get_or_insert_with(audio::AudioMeter::new).poll_bands();
            presets::set_audio_level(bands.peak);
            presets::set_audio_react(self.audio_react, bands.bass_punch.max(bands.bass));
            self.audio_bands = bands;
            if need_island_audio && (bands.bass > 0.002 || bands.bass_punch > 0.002 || bands.mid > 0.002 || bands.high > 0.002) {
                self.force_redraw = true;
            }
        } else {
            self.audio = None;
            self.audio_bands = audio::AudioBands::default();
            presets::set_audio_react(self.audio_react, 0.0);
        }
        if run_gen0 {
            let step0 = if let Some((src, st, phase)) = &mut self.native0 {
                let dt = now.duration_since(*st).as_secs_f32().clamp(0.0, 0.1);
                *st = now;
                *phase += dt * self.anim_speed;
                Some((src.clone(), *phase, dt))
            } else {
                None
            };
            if let Some((src, ph, dt)) = step0 {
                match src {
                    NativeSource::Preset(pi) => {
                        if matches!(presets::PRESETS[pi].0, "eye" | "crimsoneye") {
                            self.update_eye_gaze(0, dt);
                        }
                        if let Ok(mut b0) = self.buf0.lock() {
                            let aspect = Some(self.renderer.slot_aspect(0, b0.cols, b0.rows));
                            presets::render_with_aspect(pi, &mut b0, ph, aspect);
                        }
                    }
                    NativeSource::Media(ref path) => {
                        if let Some(m) = media::get_or_load(path) {
                            if let Ok(mut b0) = self.buf0.lock() {
                                let aspect = Some(self.renderer.slot_aspect(0, b0.cols, b0.rows));
                                media::render_to_buffer(
                                    &m,
                                    &mut b0,
                                    ph,
                                    self.media_ascii,
                                    aspect,
                                    presets::bg_color_pack(),
                                    self.media_tint,
                                );
                            }
                        }
                    }
                }
            }
        }
        if run_gen1 {
            let step1 = if let Some((src, st, phase)) = &mut self.native1 {
                let dt = now.duration_since(*st).as_secs_f32().clamp(0.0, 0.1);
                *st = now;
                *phase += dt * self.anim_speed;
                Some((src.clone(), *phase, dt))
            } else {
                None
            };
            if let Some((src, ph, dt)) = step1 {
                match src {
                    NativeSource::Preset(pi) => {
                        if matches!(presets::PRESETS[pi].0, "eye" | "crimsoneye") {
                            self.update_eye_gaze(1, dt);
                        }
                        if let Ok(mut b1) = self.buf1.lock() {
                            let aspect = Some(self.renderer.slot_aspect(1, b1.cols, b1.rows));
                            presets::render_with_aspect(pi, &mut b1, ph, aspect);
                        }
                    }
                    NativeSource::Media(ref path) => {
                        if let Some(m) = media::get_or_load(path) {
                            if let Ok(mut b1) = self.buf1.lock() {
                                let aspect = Some(self.renderer.slot_aspect(1, b1.cols, b1.rows));
                                media::render_to_buffer(
                                    &m,
                                    &mut b1,
                                    ph,
                                    self.media_ascii,
                                    aspect,
                                    presets::bg_color_pack(),
                                    self.media_tint,
                                );
                            }
                        }
                    }
                }
            }
        }
        let pending0 = run_gen0
            && (playing0
                || self.native0.is_some()
                || self.sess0.as_ref().is_some_and(|s| s.has_pending_draw()));
        let pending1 = run_gen1
            && (playing1
                || self.native1.is_some()
                || self.sess1.as_ref().is_some_and(|s| s.has_pending_draw()));
        let want_lyrics = self.lyrics_on
            || (run0 && self.island0 && matches!(self.island_content0, IslandContent::Lyrics | IslandContent::Combo))
            || (run1 && self.island1 && matches!(self.island_content1, IslandContent::Lyrics | IslandContent::Combo));
        let want_track = want_lyrics
            || (run0 && self.mode0 == DisplayMode::CmdWindow)
            || (run1 && self.mode1 == DisplayMode::CmdWindow)
            || (run0 && self.island0 && (self.island_content0 != IslandContent::Eq || self.island_auto_hide0))
            || (run1 && self.island1 && (self.island_content1 != IslandContent::Eq || self.island_auto_hide1));
        let line = if want_lyrics && !self.user_paused { self.lyrics.current() } else { None };
        let trk = if want_track { self.lyrics.track_label() } else { None };
        let (mp, prog) = if want_track { self.lyrics.playback_progress() } else { (false, None) };
        let prog_changed = prog.map(|p| (p * 240.0).round() as i32)
            != self.track_progress.map(|p| (p * 240.0).round() as i32);
        if line != self.lyric_line || trk != self.track_label || mp != self.media_playing || prog_changed {
            self.lyric_line = line;
            self.track_label = trk;
            self.media_playing = mp;
            self.track_progress = prog;
            self.force_redraw = true;
        }
        let cur_title_slot = renderer::ambient_cmd_title_slot();
        if cur_title_slot != self.title_slot {
            self.title_slot = cur_title_slot;
            self.force_redraw = true;
        }
        if !self.force_redraw && !pending0 && !pending1 && !self.renderer.has_active_title_anim(awake) {
            return;
        }
        let forced = std::mem::take(&mut self.force_redraw);

        let lyric = self.lyric_line.clone();
        let track_lbl = self.track_label.clone();
        let paused = self.user_paused;
        let lyric_style = LyricStyle {
            glow_pct: self.lyric_glow,
            glow_color: self.lyric_glow_color,
        };

        let mut finished0 = false;
        let mut finished1 = false;
        {
            let mut b0 = self.buf0.lock().unwrap();
            let mut b1_guard = if has_indep_m1 {
                Some(self.buf1.lock().unwrap())
            } else {
                None
            };

            if playing0 {
                self.loop0.advance_playback(&mut b0);
            }
            if playing1 {
                if let Some(b1) = b1_guard.as_deref_mut() {
                    self.loop1.advance_playback(b1);
                }
            }

            let gen0 = b0.generation;
            let gen1 = b1_guard.as_ref().map_or(0, |b| b.generation);
            let ready0 = run_gen0 && b0.is_ready_to_present();
            let ready1 = run_gen1
                && b1_guard
                    .as_ref()
                    .is_some_and(|b| b.is_ready_to_present());

            if self.loop0.state == LoopState::Recording && ready0 {
                finished0 = self.loop0.record_frame(&b0);
            }
            if has_indep_m1 && self.loop1.state == LoopState::Recording && ready1 {
                if let Some(b1) = b1_guard.as_deref() {
                    finished1 = self.loop1.record_frame(b1);
                }
            }

            let needs = self.renderer.needs_redraw(
                gen0,
                gen1,
                self.mode0,
                self.mode1,
                second_mode,
                paused,
                awake,
                lyric_style,
                &self.layout,
            );

            if ready0 || ready1 || needs || forced {
                let slot0 = MonitorRenderSlot {
                    buf: &b0,
                    track_label: track_lbl.as_deref(),
                    track_progress: self.track_progress,
                    lyric: lyric.as_ref().map(|l| l.text.as_str()),
                    lyric_track: lyric.as_ref().map(|l| l.track.as_str()),
                    lyric_sung: lyric.as_ref().map_or(0.0, |l| l.sung_chars),
                    lyric_note: lyric.as_ref().is_some_and(|l| l.is_note),
                    media_playing: self.media_playing,
                    titlebar_lyrics: self.lyrics_on,
                    island_on: self.island_visible0(),
                    island_size: self.island_size0,
                    island_style: self.island_style0,
                    island_theme: self.island_theme0,
                    island_content: eff_ic0,
                    island_bass: self.island_bass0,
                    bass: self.audio_bands.bass,
                    bass_punch: self.audio_bands.bass_punch,
                    mid: self.audio_bands.mid,
                    high: self.audio_bands.high,
                    paused,
                    mode: self.mode0,
                };
                let slot1_opt = b1_guard.as_ref().map(|b1| MonitorRenderSlot {
                    buf: b1,
                    track_label: track_lbl.as_deref(),
                    track_progress: self.track_progress,
                    lyric: lyric.as_ref().map(|l| l.text.as_str()),
                    lyric_track: lyric.as_ref().map(|l| l.track.as_str()),
                    lyric_sung: lyric.as_ref().map_or(0.0, |l| l.sung_chars),
                    lyric_note: lyric.as_ref().is_some_and(|l| l.is_note),
                    media_playing: self.media_playing,
                    titlebar_lyrics: self.lyrics_on,
                    island_on: self.island_visible1(),
                    island_size: self.island_size1,
                    island_style: self.island_style1,
                    island_theme: self.island_theme1,
                    island_content: eff_ic1,
                    island_bass: self.island_bass1,
                    bass: self.audio_bands.bass,
                    bass_punch: self.audio_bands.bass_punch,
                    mid: self.audio_bands.mid,
                    high: self.audio_bands.high,
                    paused,
                    mode: self.mode1,
                });
                let dirty_rects = self.renderer.render_multi(
                    self.wallpaper_hwnd,
                    &self.layout,
                    second_mode,
                    self.mode1,
                    self.island_visible1(),
                    self.island_size1,
                    self.island_style1,
                    self.island_theme1,
                    eff_ic1,
                    self.island_bass1,
                    lyric_style,
                    awake,
                    false,
                    &slot0,
                    slot1_opt.as_ref(),
                );
                if run_gen0 {
                    b0.clear_dirty();
                    if let Some(s0) = &self.sess0 {
                        s0.clear_pending_draw();
                    }
                }
                if run_gen1 {
                    if let Some(b1) = b1_guard.as_deref_mut() {
                        b1.clear_dirty();
                    }
                    if let Some(s1) = &self.sess1 {
                        s1.clear_pending_draw();
                    }
                }
                if !dirty_rects.is_empty() {
                    unsafe {
                        for rc in dirty_rects {
                            InvalidateRect(self.wallpaper_hwnd, rc, 0);
                        }
                    }
                }
            }
        }

        if finished0 {
            if let Some(mut s0) = self.sess0.take() {
                s0.stop();
            }
            let n0 = self.script_mon0.as_deref().map(|p| presets::label(p, self.lang)).unwrap_or_default();
            logger::info(&format!(
                "RAM loop cached for Monitor 1 '{}' ({} frames, {} KB); stopped ConPTY/PowerShell",
                n0,
                self.loop0.frames.len(),
                self.loop0.cache_kb()
            ));
        }
        if finished1 {
            if let Some(mut s1) = self.sess1.take() {
                s1.stop();
            }
            let n1 = self.script_mon1.as_deref().map(|p| presets::label(p, self.lang)).unwrap_or_default();
            logger::info(&format!(
                "RAM loop cached for Monitor 2 '{}' ({} frames, {} KB); stopped ConPTY/PowerShell",
                n1,
                self.loop1.frames.len(),
                self.loop1.cache_kb()
            ));
        }
        if finished0 || finished1 {
            trim_ram();
        }
    }

    fn sleep_wanted(&self) -> (bool, bool, [HWND; 2]) {
        let m0_rect = self.monitors.first().map(|m| m.rect_screen);
        let m1_rect = if self.second_mode != SecondMonitorMode::Off {
            self.monitors.get(1).map(|m| m.rect_screen)
        } else {
            None
        };
        let want0 = self.sleep_mode0 != SleepMode::Off && m0_rect.is_some();
        let want1 = self.sleep_mode1 != SleepMode::Off && m1_rect.is_some();
        if !want0 && !want1 {
            return (false, false, [0, 0]);
        }
        let mut ctx = SleepEnumCtx {
            skip_hwnds: [self.wallpaper_hwnd, self.controller_hwnd, self.widget.hwnd],
            minimizing: self.minimizing,
            modes: [self.sleep_mode0, self.sleep_mode1],
            mon_rects: [m0_rect, m1_rect],
            causes: [0, 0],
        };
        unsafe {
            EnumWindows(Some(sleep_enum_proc), (&mut ctx as *mut SleepEnumCtx) as LPARAM);
        }
        (ctx.causes[0] != 0, ctx.causes[1] != 0, ctx.causes)
    }

    fn update_sleep(&mut self) {
        let (s0, s1, causes) = self.sleep_wanted();
        self.sleep_cause = causes;
        if s0 == self.auto_paused0 && s1 == self.auto_paused1 {
            return;
        }
        let woke_any = (!s0 && self.auto_paused0) || (!s1 && self.auto_paused1);
        let slept_any = (s0 && !self.auto_paused0) || (s1 && !self.auto_paused1);
        self.auto_paused0 = s0;
        self.auto_paused1 = s1;
        self.sync_session_pause();
        self.invalidate_panel();
        if slept_any {
            trim_ram();
        }
        if woke_any {
            self.force_redraw = true;
            self.on_frame_tick();
        }
    }

    fn on_window_event(&mut self, event: u32, hwnd: HWND) {
        const MINIMIZE_START: u32 = 0x16;
        if event == MINIMIZE_START {
            self.minimizing = Some((hwnd, Instant::now()));
        } else if self.last_sleep_check.elapsed().as_millis() < 80 {
            return;
        }
        self.last_sleep_check = Instant::now();
        self.update_sleep();
    }

    fn on_watchdog_tick(&mut self) {
        let worker_valid = self
            .worker
            .is_some_and(|w| desktop::is_worker_target_valid(self.wallpaper_hwnd, w));
        if !worker_valid {
            logger::warn("Desktop WorkerW lost (explorer restart?); reattaching wallpaper");
            self.attach_wallpaper_window();
            if self.hide_icons {
                desktop::set_desktop_icons_visible(false);
            }
        } else if let Some(worker) = self.worker {
            desktop::ensure_z_order(self.wallpaper_hwnd, worker);
        }

        self.last_sleep_check = Instant::now();
        self.update_sleep();

        if !self.widget.is_added() {
            self.widget.attach(self.controller_hwnd);
        }
    }

    fn open_panel_above_tray(&mut self) {
        let ctrl = self.controller_hwnd;
        let mut pr: RECT = unsafe { zeroed() };
        if unsafe { GetWindowRect(ctrl, &mut pr) } != 0 {
            let pw = pr.right - pr.left;
            let ph = pr.bottom - pr.top;
            let (px, py) = self.widget.panel_position(pw, ph, &self.monitors);
            unsafe {
                SetWindowPos(ctrl, 0, px, py, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
            }
        }
        self.show_panel(true);
    }

    fn toggle_panel_from_tray(&mut self) {
        if !self.widget.allow_click_toggle() {
            return;
        }
        if self.panel_shown() {
            self.show_panel(false);
        } else {
            self.open_panel_above_tray();
        }
    }

    fn colors_changed(&mut self, save: bool) {
        self.force_redraw = true;
        if save {
            self.save_config();
        }
        self.invalidate_panel();
    }

    fn panel_shown(&self) -> bool {
        let visible = unsafe { IsWindowVisible(self.controller_hwnd) != 0 };
        visible && !matches!(self.panel_fade, Some((_, false, _)))
    }

    fn start_panel_anim(&mut self) {
        if let Some(v) = &self.vsync {
            v.set_active(true);
        }
        if self.controller_hwnd != 0 && !self.panel_timer_active {
            unsafe {
                SetTimer(self.controller_hwnd, TIMER_PANEL, 16, None);
            }
            self.panel_timer_active = true;
        }
    }

    fn stop_panel_anim(&mut self) {
        if let Some(v) = &self.vsync {
            v.set_active(false);
        }
        if self.panel_timer_active && self.controller_hwnd != 0 {
            unsafe {
                KillTimer(self.controller_hwnd, TIMER_PANEL);
            }
            self.panel_timer_active = false;
        }
    }

    fn show_panel(&mut self, show: bool) {
        let h = self.controller_hwnd;
        if show {
            let visible_now = unsafe { IsWindowVisible(h) != 0 };
            let from_a = if visible_now { self.panel_alpha } else { 0 };
            let already = self.panel_shown();
            unsafe {
                if !visible_now {
                    self.panel_alpha = 0;
                    SetLayeredWindowAttributes(h, 0, 0, LWA_ALPHA);
                }
                ShowWindow(h, SW_SHOW);
                self.panel.caret_on = true;
                SetTimer(h, TIMER_CARET, 530, None);
                SetWindowPos(h, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                SetWindowPos(h, HWND_NOTOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                BringWindowToTop(h);
                SetForegroundWindow(h);
                InvalidateRect(h, null(), 0);
            }
            if already && self.panel_alpha == 255 {
                return;
            }
            self.panel_fade = Some((Instant::now(), true, from_a));
            self.start_panel_anim();
        } else if !self.panel_shown() {
            return;
        } else {
            unsafe {
                extern "system" {
                    fn ReleaseCapture() -> i32;
                }
                ReleaseCapture();
            }
            self.panel.pointer_up();
            self.panel_fade = Some((Instant::now(), false, self.panel_alpha));
            self.start_panel_anim();
        }
    }

    fn on_panel_tick(&mut self) {
        let h = self.controller_hwnd;
        let mut busy = false;
        if let Some((st, show, from_a)) = self.panel_fade {
            let k = (st.elapsed().as_secs_f32() / 0.16).min(1.0);
            let e = 1.0 - (1.0 - k).powi(3);
            let target_a = if show { 255.0 } else { 0.0 };
            let cur_a = (from_a as f32 + (target_a - from_a as f32) * e).round().clamp(0.0, 255.0) as u8;
            self.panel_alpha = cur_a;
            unsafe {
                SetLayeredWindowAttributes(h, 0, cur_a, LWA_ALPHA);
            }
            if k < 1.0 {
                busy = true;
            } else {
                self.panel_fade = None;
                if !show {
                    self.panel_alpha = 255;
                    unsafe {
                        ShowWindow(h, SW_HIDE);
                        SetLayeredWindowAttributes(h, 0, 255, LWA_ALPHA);
                        KillTimer(h, TIMER_CARET);
                    }
                    self.panel.release_buf();
                    trim_ram();
                }
            }
        }
        if unsafe { IsWindowVisible(h) } != 0 {
            unsafe {
                let mut pt = POINT { x: 0, y: 0 };
                let mut rc: RECT = zeroed();
                GetCursorPos(&mut pt);
                ScreenToClient(h, &mut pt);
                GetClientRect(h, &mut rc);
                if pt.x < 0 || pt.y < 0 || pt.x >= rc.right || pt.y >= rc.bottom {
                    self.panel.set_hover_at(-1, -1);
                }
            }
            if self.panel.tick() {
                busy = true;
                self.invalidate_panel();
            }
        }
        if !busy {
            self.stop_panel_anim();
        }
    }

    fn invalidate_panel(&self) {

        if self.controller_hwnd != 0 {
            unsafe {
                InvalidateRect(self.controller_hwnd, null(), 0);
            }
        }
    }

    fn execute_panel_command(&mut self, cmd: PanelCommand) {
        match cmd {
            PanelCommand::SelectMonitorTab(tab) => {
                self.panel.selected_monitor_tab = tab.min(1);
                self.invalidate_panel();
            }
            PanelCommand::SelectScript(path) => {
                let target_mon = if self.second_mode == SecondMonitorMode::Independent {
                    self.panel.selected_monitor_tab
                } else {
                    0
                };
                self.auto_rotate_last = Instant::now();
                self.finish_welcome();
                self.launch_script_on_monitor(target_mon, path);
                self.save_config();
            }
            PanelCommand::DeleteScript(path) => {
                let is_featured = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| matches!(n.to_ascii_lowercase().as_str(), "flower.bat" | "canal_breeze.bat" | "lofi_rain_room.bat"));
                if !is_featured && path.is_file() {
                    let fallback = presets::path_for(0);
                    if self.script_mon0.as_ref() == Some(&path) {
                        self.launch_script_on_monitor(0, fallback.clone());
                    }
                    if self.script_mon1.as_ref() == Some(&path) {
                        self.launch_script_on_monitor(1, fallback);
                    }
                    media::invalidate(&path);
                    let _ = std::fs::remove_file(&path);
                    self.refresh_scripts();
                    self.panel.clear_thumbs();
                    self.save_config();
                    self.invalidate_panel();
                }
            }
            PanelCommand::ImportMedia => {
                if let Some(path) =
                    tray::pick_and_import_wallpaper(self.controller_hwnd, &self.wallpapers_dir, self.lang)
                {
                    self.refresh_scripts();
                    let target_mon = if self.second_mode == SecondMonitorMode::Independent {
                        self.panel.selected_monitor_tab
                    } else {
                        0
                    };
                    self.finish_welcome();
                    self.launch_script_on_monitor(target_mon, path);
                    self.save_config();
                }
            }
            PanelCommand::SetMediaAscii(ascii) => {
                self.media_ascii = ascii;
                self.force_redraw = true;
                self.save_config();
                self.invalidate_panel();
            }
            PanelCommand::SetMediaTint(c) => {
                self.media_tint = c;
                if c.is_none() {
                    self.panel.resync_picker();
                }
                self.force_redraw = true;
                self.colors_changed(!self.panel.dragging());
            }
            PanelCommand::SetSecondMonitor(m) => {
                self.set_second_monitor_mode(m);
            }
            PanelCommand::SetDisplayMode(dm) => {
                let edit_m1 = self.second_mode != SecondMonitorMode::Off
                    && self.monitors.len() >= 2
                    && self.panel.selected_monitor_tab == 1;
                let changed = if edit_m1 {
                    if self.mode1 != dm {
                        self.mode1 = dm;
                        true
                    } else {
                        false
                    }
                } else if self.mode0 != dm {
                    self.mode0 = dm;
                    true
                } else {
                    false
                };
                if changed {
                    self.sync_lyrics_mode();
                    self.sync_layout_and_resize();
                    self.save_config();
                }
            }
            PanelCommand::SetFontPreset(fp) => {
                let edit_m1 = self.second_mode != SecondMonitorMode::Off
                    && self.monitors.len() >= 2
                    && self.panel.selected_monitor_tab == 1;
                let changed = if edit_m1 {
                    if self.font_preset1 != fp {
                        self.font_preset1 = fp;
                        true
                    } else {
                        false
                    }
                } else if self.font_preset0 != fp {
                    self.font_preset0 = fp;
                    true
                } else {
                    false
                };
                if changed {
                    self.sync_lyrics_mode();
                    self.sync_layout_and_resize();
                    self.save_config();
                }
            }
            PanelCommand::SetFpsCap(fps) => {
                let norm = if fps >= 60 { 60 } else { 30 };
                if self.fps_cap != norm {
                    self.fps_cap = norm;
                    write_fps_file(norm);
                    if self.frame_timer_active {
                        unsafe {
                            SetTimer(
                                self.controller_hwnd,
                                TIMER_FRAME,
                                frame_interval_for_fps(norm),
                                None,
                            );
                        }
                    }
                    if self.welcome_started.is_none() {
                        if self.loop0.state == LoopState::Playing {
                            if let Some(p0) = self.script_mon0.clone() {
                                self.launch_script_on_monitor(0, p0);
                            }
                        }
                        if self.second_mode == SecondMonitorMode::Independent
                            && self.loop1.state == LoopState::Playing
                        {
                            if let Some(p1) = self.script_mon1.clone() {
                                self.launch_script_on_monitor(1, p1);
                            }
                        }
                    }
                    self.save_config();
                    self.invalidate_panel();
                }
            }
            PanelCommand::AnimSpeedStep(d) => {
                self.anim_speed = (((self.anim_speed + d) * 100.0).round() / 100.0).clamp(0.25, 2.5);
                self.save_config();
                self.invalidate_panel();
            }
            PanelCommand::ToggleAudioReact => {
                self.audio_react = !self.audio_react;
                if !self.audio_react {
                    presets::set_audio_react(false, 0.0);
                }
                self.save_config();
                self.invalidate_panel();
            }
            PanelCommand::SetAutoRotate(mins) => {
                self.auto_rotate_mins = mins;
                self.auto_rotate_last = Instant::now();
                self.save_config();
                self.invalidate_panel();
            }
            PanelCommand::ToggleClockSeconds => {
                self.clock_seconds = !self.clock_seconds;
                presets::set_clock_opts(self.clock_seconds, self.clock_12h);
                self.force_redraw = true;
                self.save_config();
                self.invalidate_panel();
            }
            PanelCommand::ToggleClock12h => {
                self.clock_12h = !self.clock_12h;
                presets::set_clock_opts(self.clock_seconds, self.clock_12h);
                self.force_redraw = true;
                self.save_config();
                self.invalidate_panel();
            }
            PanelCommand::GlobeCityStep(d) => {
                let n = presets::GLOBE_CITIES.len() as i32;
                let next = (self.globe_city as i32 + d).rem_euclid(n) as u8;
                self.globe_city = next;
                presets::set_globe_city(next);
                self.force_redraw = true;
                self.save_config();
                self.invalidate_panel();
            }
            PanelCommand::SetTaskbarStyle(ts) => {
                if self.taskbar_style != ts {
                    self.taskbar_style = ts;
                    taskbar_fx::apply_taskbar_style(ts);
                    unsafe {
                        if ts == TaskbarStyle::Normal {
                            KillTimer(self.controller_hwnd, TIMER_TASKBAR_FX);
                        } else {
                            SetTimer(
                                self.controller_hwnd,
                                TIMER_TASKBAR_FX,
                                TASKBAR_FX_INTERVAL_MS,
                                None,
                            );
                        }
                    }
                    self.save_config();
                    self.invalidate_panel();
                }
            }
            PanelCommand::TogglePause => {
                self.user_paused = !self.user_paused;
                if self.user_paused {
                    self.lyric_line = None;
                }
                self.sync_session_pause();
                self.widget.paused = self.user_paused;
                self.widget.render();
                self.force_redraw = true;
                self.redraw_now();
                self.invalidate_panel();
            }
            PanelCommand::Restart => {
                self.finish_welcome();
                let restarted0 = if let Some(n) = self.native0.as_mut() {
                    n.1 = Instant::now();
                    n.2 = 0.0;
                    true
                } else if self.loop0.state == LoopState::Playing {
                    self.buf0
                        .lock()
                        .map(|mut b0| self.loop0.restart_playback(&mut b0))
                        .unwrap_or(false)
                } else {
                    false
                };
                if !restarted0 {
                    if let Some(p0) = self.script_mon0.clone() {
                        self.launch_script_on_monitor(0, p0);
                    }
                }
                if self.second_mode == SecondMonitorMode::Independent {
                    let restarted1 = if let Some(n) = self.native1.as_mut() {
                        n.1 = Instant::now();
                        n.2 = 0.0;
                        true
                    } else if self.loop1.state == LoopState::Playing {
                        self.buf1
                            .lock()
                            .map(|mut b1| self.loop1.restart_playback(&mut b1))
                            .unwrap_or(false)
                    } else {
                        false
                    };
                    if !restarted1 {
                        if let Some(p1) = self.script_mon1.clone() {
                            self.launch_script_on_monitor(1, p1);
                        }
                    }
                }
                self.force_redraw = true;
                self.redraw_now();
            }
            PanelCommand::ToggleAutostart => {
                let enabled = tray::is_autostart_enabled();
                tray::set_autostart_enabled(!enabled);
                self.invalidate_panel();
            }
            PanelCommand::OpenFolder => {
                tray::shell_open_path(self.controller_hwnd, &self.wallpapers_dir);
            }
            PanelCommand::OpenLog => {
                if let Some(log_p) = logger::log_path() {
                    tray::shell_open_path(self.controller_hwnd, log_p);
                }
            }
            PanelCommand::MinimizeToTaskbar => self.show_panel(false),
            PanelCommand::SelectTab(t) => {
                self.panel.select_tab(t);
                self.invalidate_panel();
            }
            PanelCommand::ToggleIslandSmart => {
                self.island_smart = !self.island_smart;
                self.force_redraw = true;
                self.redraw_now();
                self.save_config();
                self.invalidate_panel();
            }
            PanelCommand::ToggleLang => {
                self.lang = match self.lang {
                    Lang::Ru => Lang::En,
                    Lang::En => Lang::Ru,
                };
                self.renderer.set_lang(self.lang);
                self.widget.set_lang(self.lang);
                self.widget.render();
                self.renderer.invalidate_cache();
                self.colors_changed(false);
                self.save_config();
                self.invalidate_panel();
            }
            PanelCommand::TogglePicker(t) => {
                self.panel.toggle_picker(t);
                self.invalidate_panel();
            }
            PanelCommand::SetInk(i, c) => {
                presets::set_ink(i, c);
                let id = presets::PRESETS[i].0.to_string();
                self.inks.retain(|(k, _)| *k != id);
                if let Some(c) = c {
                    self.inks.push((id, c));
                }
                self.panel.clear_thumb(i);
                if c.is_none() {
                    self.panel.resync_picker();
                }
                self.colors_changed(!self.panel.dragging());
            }
            PanelCommand::ToggleLyrics => {
                self.lyrics_on = !self.lyrics_on;
                self.sync_lyrics_mode();
                self.force_redraw = true;
                self.redraw_now();
                self.save_config();
                self.invalidate_panel();
            }
            PanelCommand::LyricGlowStep(delta) => {
                self.lyric_glow = (self.lyric_glow as i32 + delta).clamp(0, 200) as u32;
                self.force_redraw = true;
                self.redraw_now();
                self.save_config();
                self.invalidate_panel();
            }
            PanelCommand::SetLyricGlowColor(c) => {
                self.lyric_glow_color = c;
                if c.is_none() {
                    self.panel.resync_picker();
                }
                self.redraw_now();
                self.colors_changed(!self.panel.dragging());
            }
            PanelCommand::ToggleDynamicIsland => {
                let edit_m1 = self.second_mode != SecondMonitorMode::Off
                    && self.monitors.len() >= 2
                    && self.panel.selected_monitor_tab == 1;
                if edit_m1 {
                    self.island1 = !self.island1;
                } else {
                    self.island0 = !self.island0;
                }
                if !self.any_island_on() {
                    self.audio_bands = audio::AudioBands::default();
                }
                self.sync_lyrics_mode();
                self.force_redraw = true;
                self.redraw_now();
                self.save_config();
                self.invalidate_panel();
            }
            PanelCommand::ToggleIslandBass => {
                let edit_m1 = self.second_mode != SecondMonitorMode::Off
                    && self.monitors.len() >= 2
                    && self.panel.selected_monitor_tab == 1;
                if edit_m1 {
                    self.island_bass1 = !self.island_bass1;
                } else {
                    self.island_bass0 = !self.island_bass0;
                }
                self.force_redraw = true;
                self.redraw_now();
                self.save_config();
                self.invalidate_panel();
            }
            PanelCommand::ToggleIslandAutoHide => {
                let edit_m1 = self.second_mode != SecondMonitorMode::Off
                    && self.monitors.len() >= 2
                    && self.panel.selected_monitor_tab == 1;
                if edit_m1 {
                    self.island_auto_hide1 = !self.island_auto_hide1;
                } else {
                    self.island_auto_hide0 = !self.island_auto_hide0;
                }
                self.sync_lyrics_mode();
                self.force_redraw = true;
                self.redraw_now();
                self.save_config();
                self.invalidate_panel();
            }
            PanelCommand::SetIslandContent(ic) => {
                let edit_m1 = self.second_mode != SecondMonitorMode::Off
                    && self.monitors.len() >= 2
                    && self.panel.selected_monitor_tab == 1;
                if edit_m1 {
                    self.island_content1 = ic;
                } else {
                    self.island_content0 = ic;
                }
                self.sync_lyrics_mode();
                self.force_redraw = true;
                self.redraw_now();
                self.save_config();
                self.invalidate_panel();
            }
            PanelCommand::SetIslandSize(sz) => {
                let edit_m1 = self.second_mode != SecondMonitorMode::Off
                    && self.monitors.len() >= 2
                    && self.panel.selected_monitor_tab == 1;
                if edit_m1 {
                    self.island_size1 = sz;
                } else {
                    self.island_size0 = sz;
                }
                self.force_redraw = true;
                self.redraw_now();
                self.save_config();
                self.invalidate_panel();
            }
            PanelCommand::SetIslandStyle(st) => {
                let edit_m1 = self.second_mode != SecondMonitorMode::Off
                    && self.monitors.len() >= 2
                    && self.panel.selected_monitor_tab == 1;
                if edit_m1 {
                    self.island_style1 = st;
                } else {
                    self.island_style0 = st;
                }
                self.force_redraw = true;
                self.redraw_now();
                self.save_config();
                self.invalidate_panel();
            }
            PanelCommand::SetIslandTheme(th) => {
                let edit_m1 = self.second_mode != SecondMonitorMode::Off
                    && self.monitors.len() >= 2
                    && self.panel.selected_monitor_tab == 1;
                if edit_m1 {
                    self.island_theme1 = th;
                } else {
                    self.island_theme0 = th;
                }
                self.force_redraw = true;
                self.redraw_now();
                self.save_config();
                self.invalidate_panel();
            }
            PanelCommand::LyricsNudge(d) => {
                self.lyrics.nudge(d);
                self.invalidate_panel();
            }
            PanelCommand::SetDesk(c) => {

                self.desk = c;
                renderer::set_desk_color(desk_colorref(c));
                if c.is_none() {
                    self.panel.resync_picker();
                }
                self.renderer.invalidate_cache();
                self.redraw_now();
                self.colors_changed(!self.panel.dragging());
            }
            PanelCommand::SetBg(c) => {
                presets::set_bg(c);
                self.bg = c;
                self.panel.clear_thumbs();
                if c.is_none() {
                    self.panel.resync_picker();
                }
                self.colors_changed(!self.panel.dragging());
            }
            PanelCommand::ToggleDesktopIcons => {
                self.hide_icons = !self.hide_icons;
                desktop::set_desktop_icons_visible(!self.hide_icons);
                self.save_config();
                self.invalidate_panel();
            }
            PanelCommand::ResetSettings => {
                if self.panel.confirm_reset() {
                    let d = AppConfig::default();
                    self.set_second_monitor_mode(d.second_mode);
                    self.execute_panel_command(PanelCommand::SetFpsCap(d.fps_cap));
                    self.execute_panel_command(PanelCommand::SetTaskbarStyle(d.taskbar_style));
                    self.mode0 = d.mode0;
                    self.mode1 = d.mode1;
                    self.font_preset0 = d.quality0;
                    self.font_preset1 = d.quality1;
                    self.sleep_mode0 = d.sleep_mode0;
                    self.sleep_mode1 = d.sleep_mode1;
                    if self.hide_icons {
                        self.hide_icons = false;
                        desktop::set_desktop_icons_visible(true);
                    }
                    for i in 0..presets::PRESETS.len() {
                        presets::set_ink(i, None);
                    }
                    self.inks.clear();
                    self.bg = None;
                    presets::set_bg(None);
                    self.desk = None;
                    renderer::set_desk_color(desk_colorref(None));
                    self.lyrics_on = d.lyrics;
                    self.lyric_glow = d.lyric_glow;
                    self.lyric_glow_color = d.lyric_glow_color;
                    self.island0 = d.island0;
                    self.island1 = d.island1;
                    self.island_size0 = d.island_size0;
                    self.island_size1 = d.island_size1;
                    self.island_style0 = d.island_style0;
                    self.island_style1 = d.island_style1;
                    self.island_theme0 = d.island_theme0;
                    self.island_theme1 = d.island_theme1;
                    self.island_content0 = d.island_content0;
                    self.island_content1 = d.island_content1;
                    self.island_bass0 = d.island_bass0;
                    self.island_bass1 = d.island_bass1;
                    self.island_auto_hide0 = d.island_auto_hide0;
                    self.island_auto_hide1 = d.island_auto_hide1;
                    self.anim_speed = d.anim_speed;
                    self.audio_react = d.audio_react;
                    self.auto_rotate_mins = d.auto_rotate_mins;
                    self.clock_seconds = d.clock_seconds;
                    self.clock_12h = d.clock_12h;
                    self.globe_city = d.globe_city;
                    self.island_smart = d.island_smart;
                    self.media_ascii = d.media_ascii;
                    self.media_tint = d.media_tint;
                    self.dismissed_update = d.dismissed_update;
                    self.dismissed_notice = d.dismissed_notice;
                    presets::set_clock_opts(self.clock_seconds, self.clock_12h);
                    presets::set_globe_city(self.globe_city);
                    presets::set_audio_react(self.audio_react, 0.0);
                    self.sync_lyrics_mode();
                    self.audio_bands = audio::AudioBands::default();
                    self.renderer.invalidate_cache();
                    self.panel.clear_thumbs();
                    self.panel.resync_picker();
                    self.colors_changed(true);
                    self.sync_layout_and_resize();
                }
                self.invalidate_panel();
            }
            PanelCommand::SetSleepMode(m) => {
                let edit_m1 = self.second_mode != SecondMonitorMode::Off
                    && self.monitors.len() >= 2
                    && self.panel.selected_monitor_tab == 1;
                if edit_m1 {
                    self.sleep_mode1 = m;
                } else {
                    self.sleep_mode0 = m;
                }
                self.update_sleep();
                self.save_config();
                self.invalidate_panel();
            }
            PanelCommand::CheckUpdates => {
                if let Some(u) = &self.updater {
                    u.check_now();
                    self.update_snap = u.snapshot();
                    self.invalidate_panel();
                }
            }
            PanelCommand::InstallUpdate => {
                if let Some(u) = &self.updater {
                    u.start_install();
                    self.update_snap = u.snapshot();
                    self.invalidate_panel();
                }
            }
            PanelCommand::OpenUrl(url) => tray::shell_open_url(self.controller_hwnd, &url),
            PanelCommand::DismissUpdate(tag) => {
                self.dismissed_update = tag;
                self.save_config();
                self.invalidate_panel();
            }
            PanelCommand::DismissNotice(msg) => {
                self.dismissed_notice = msg;
                self.save_config();
                self.invalidate_panel();
            }

            PanelCommand::Exit => unsafe {
                DestroyWindow(self.controller_hwnd);
            },
        }
    }

    fn shutdown(&mut self) {
        unsafe {
            KillTimer(self.controller_hwnd, TIMER_FRAME);
            KillTimer(self.controller_hwnd, TIMER_WATCHDOG);
            KillTimer(self.controller_hwnd, TIMER_TASKBAR_FX);
            KillTimer(self.controller_hwnd, TIMER_CARET);
            KillTimer(self.controller_hwnd, TIMER_PANEL);
        }
        taskbar_fx::detach_on_exit();
        self.updater = None;
        if self.hide_icons {
            desktop::set_desktop_icons_visible(true);
        }
        self.widget.destroy();
        if let Some(mut s0) = self.sess0.take() {
            s0.stop();
        }
        if let Some(mut s1) = self.sess1.take() {
            s1.stop();
        }
        unsafe {
            if self.wallpaper_hwnd != 0 && IsWindow(self.wallpaper_hwnd) != 0 {
                DestroyWindow(self.wallpaper_hwnd);
                self.wallpaper_hwnd = 0;
            }
            if self.owns_big && self.icon_big != 0 {
                DestroyIcon(self.icon_big);
                self.icon_big = 0;
            }
            if self.owns_small && self.icon_small != 0 {
                DestroyIcon(self.icon_small);
                self.icon_small = 0;
            }
        }
        logger::info("ttywall shut down cleanly");
    }
}

unsafe extern "system" fn canvas_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => 1,
        WM_NCHITTEST => HTTRANSPARENT as LRESULT,
        WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = zeroed();
            let hdc = BeginPaint(hwnd, &mut ps);
            APP.with(|cell| {
                if let Ok(guard) = cell.try_borrow() {
                    if let Some(app) = guard.as_ref() {
                        app.renderer.blit_to_dc(hdc, &ps.rcPaint);
                    }
                }
            });
            EndPaint(hwnd, &ps);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe extern "system" fn controller_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let is_taskbar_created = APP.with(|cell| {
        cell.try_borrow()
            .ok()
            .and_then(|g| g.as_ref().map(|a| a.msg_taskbar_created))
            .unwrap_or(0)
    });

    if is_taskbar_created != 0 && msg == is_taskbar_created {
        APP.with(|cell| {
            if let Ok(mut guard) = cell.try_borrow_mut() {
                if let Some(app) = guard.as_mut() {
                    logger::info("TaskbarCreated received; restoring WorkerW and Tray Icon");
                    app.attach_wallpaper_window();
                    if app.hide_icons {
                        desktop::set_desktop_icons_visible(false);
                    }
                    app.widget.reattach();
                    app.widget.render();
                    if app.taskbar_style != TaskbarStyle::Normal {
                        taskbar_fx::apply_taskbar_style(app.taskbar_style);
                    }
                }
            }
        });
        return 0;
    }

    match msg {
        WM_DROPFILES => {
            let hdrop = wparam as HDROP;
            let count = DragQueryFileW(hdrop, u32::MAX, std::ptr::null_mut(), 0);
            let mut imported: Option<PathBuf> = None;
            let dir_opt = APP.with(|cell| {
                cell.try_borrow()
                    .ok()
                    .and_then(|g| g.as_ref().map(|a| a.wallpapers_dir.clone()))
            });
            if let Some(dir) = dir_opt {
                for idx in 0..count {
                    let len = DragQueryFileW(hdrop, idx, std::ptr::null_mut(), 0);
                    if len == 0 {
                        continue;
                    }
                    let mut buf = vec![0u16; len as usize + 1];
                    DragQueryFileW(hdrop, idx, buf.as_mut_ptr(), len + 1);
                    let p = PathBuf::from(String::from_utf16_lossy(&buf[..len as usize]));
                    if p.extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| e.eq_ignore_ascii_case("bat"))
                        || media::is_media_file(&p)
                    {
                        if let Some(fname) = p.file_name() {
                            let dest = dir.join(fname);
                            if p == dest || std::fs::copy(&p, &dest).is_ok() {
                                imported = Some(dest);
                            }
                        }
                    }
                }
            }
            DragFinish(hdrop);
            if let Some(path) = imported {
                APP.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut() {
                        if let Some(app) = guard.as_mut() {
                            app.refresh_scripts();
                            let target_mon = if app.second_mode == SecondMonitorMode::Independent {
                                app.panel.selected_monitor_tab
                            } else {
                                0
                            };
                            app.finish_welcome();
                            app.launch_script_on_monitor(target_mon, path);
                            app.panel.clear_thumbs();
                            app.save_config();
                            app.invalidate_panel();
                        }
                    }
                });
            }
            0
        }
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = zeroed();
            let hdc = BeginPaint(hwnd, &mut ps);
            APP.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(app) = guard.as_mut() {
                        let dpi = GetDpiForWindow(hwnd).max(96);
                        let view = PanelView {
                            lang: app.lang,
                            scripts: &app.scripts_cache,
                            active0: app.script_mon0.as_deref(),
                            active1: app.script_mon1.as_deref(),
                            monitor_count: app.monitors.len(),
                            second_mode: app.second_mode,
                            mode0: app.mode0,
                            mode1: app.mode1,
                            font0: app.font_preset0,
                            font1: app.font_preset1,
                            fps_cap: app.fps_cap,
                            anim_speed: app.anim_speed,
                            audio_react: app.audio_react,
                            auto_rotate_mins: app.auto_rotate_mins,
                            clock_seconds: app.clock_seconds,
                            clock_12h: app.clock_12h,
                            globe_city: app.globe_city,
                            island_smart: app.island_smart,
                            taskbar_style: app.taskbar_style,
                            sleep_mode0: app.sleep_mode0,
                            sleep_mode1: app.sleep_mode1,
                            paused: app.user_paused,
                            autostart: tray::is_autostart_enabled(),
                            bg: app.bg,
                            desk: app.desk,
                            lyrics_on: app.lyrics_on,
                            lyric_glow: app.lyric_glow,
                            lyric_glow_color: app.lyric_glow_color,
                            island0: app.island0,
                            island1: app.island1,
                            island_size0: app.island_size0,
                            island_size1: app.island_size1,
                            island_style0: app.island_style0,
                            island_style1: app.island_style1,
                            island_theme0: app.island_theme0,
                            island_theme1: app.island_theme1,
                            island_content0: app.island_content0,
                            island_content1: app.island_content1,
                            island_bass0: app.island_bass0,
                            island_bass1: app.island_bass1,
                            island_auto_hide0: app.island_auto_hide0,
                            island_auto_hide1: app.island_auto_hide1,
                            lyrics_offset: app.lyrics.offset(),
                            hide_icons: app.hide_icons,
                            media_ascii: app.media_ascii,
                            media_tint: app.media_tint,
                            update: &app.update_snap,
                            dismissed_update: &app.dismissed_update,
                            dismissed_notice: &app.dismissed_notice,
                        };
                        app.panel.paint(hwnd, hdc, dpi, &view);
                    }
                }
            });
            EndPaint(hwnd, &ps);
            0
        }
        WM_MOUSEMOVE => {
            let x = (lparam & 0xFFFF) as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            APP.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(app) = guard.as_mut() {
                        if app.panel.dragging() {
                            if let Some(c) = app.panel.pointer_move(x, y) {
                                app.execute_panel_command(c);
                                app.start_panel_anim();
                            }
                        } else if app.panel.set_hover_at(x, y) {
                            app.start_panel_anim();
                        }

                    }
                }
            });
            0
        }
        WM_LBUTTONDOWN => {
            let x = (lparam & 0xFFFF) as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            let picked = APP.with(|cell| {
                let Ok(mut guard) = cell.try_borrow_mut() else {
                    return false;
                };
                let Some(app) = guard.as_mut() else {
                    return false;
                };
                let Some(c) = app.panel.pointer_down(x, y) else {
                    return false;
                };
                extern "system" {
                    fn SetCapture(hwnd: HWND) -> HWND;
                }
                SetCapture(hwnd);
                app.execute_panel_command(c);
                app.start_panel_anim();
                true
            });
            if picked {
                return 0;
            }
            let (cmd, drag_hdr) = APP.with(|cell| {
                cell.try_borrow()
                    .ok()
                    .and_then(|g| {
                        g.as_ref().map(|a| {
                            let c = a
                                .panel
                                .hit_test(x, y)
                                .and_then(|i| a.panel.command_at(i));
                            let drag = c.is_none() && y <= a.panel.drag_bar_bottom;
                            (c, drag)
                        })
                    })
                    .unwrap_or((None, false))
            });
            if let Some(c) = cmd {
                match c {
                    PanelCommand::ImportMedia => {
                        let dir_lang = APP.with(|cell| {
                            cell.try_borrow()
                                .ok()
                                .and_then(|g| g.as_ref().map(|a| (a.wallpapers_dir.clone(), a.lang)))
                        });
                        if let Some((dir, lang)) = dir_lang {
                            if let Some(path) = tray::pick_and_import_wallpaper(hwnd, &dir, lang) {
                                APP.with(|cell| {
                                    if let Ok(mut guard) = cell.try_borrow_mut() {
                                        if let Some(app) = guard.as_mut() {
                                            app.refresh_scripts();
                                            let target_mon = if app.second_mode == SecondMonitorMode::Independent {
                                                app.panel.selected_monitor_tab
                                            } else {
                                                0
                                            };
                                            app.finish_welcome();
                                            app.launch_script_on_monitor(target_mon, path);
                                            app.save_config();
                                            app.start_panel_anim();
                                        }
                                    }
                                });
                            }
                        }
                    }
                    PanelCommand::OpenFolder => {
                        let dir = APP.with(|cell| {
                            cell.try_borrow()
                                .ok()
                                .and_then(|g| g.as_ref().map(|a| a.wallpapers_dir.clone()))
                        });
                        if let Some(dir) = dir {
                            tray::shell_open_path(hwnd, &dir);
                        }
                    }
                    PanelCommand::OpenLog => {
                        if let Some(log_p) = logger::log_path() {
                            tray::shell_open_path(hwnd, log_p);
                        }
                    }
                    other => {
                        APP.with(|cell| {
                            if let Ok(mut guard) = cell.try_borrow_mut() {
                                if let Some(app) = guard.as_mut() {
                                    app.execute_panel_command(other);
                                    app.start_panel_anim();
                                }
                            }
                        });
                    }
                }
            } else if drag_hdr {
                // Allow dragging the borderless Control Panel by its top dark header bar.
                extern "system" {
                    fn ReleaseCapture() -> i32;
                }
                ReleaseCapture();
                SendMessageW(hwnd, WM_NCLBUTTONDOWN, HTCAPTION as usize, 0);
            }
            0
        }
        WM_CAPTURECHANGED => {
            APP.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(app) = guard.as_mut() {
                        if app.panel.pointer_up() {
                            app.save_config();
                        }
                    }
                }
            });
            0
        }
        WM_LBUTTONUP => {
            APP.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(app) = guard.as_mut() {
                        if app.panel.pointer_up() {
                            extern "system" {
                                fn ReleaseCapture() -> i32;
                            }
                            ReleaseCapture();
                            app.save_config();
                        }
                    }
                }
            });
            0
        }
        x if x == WM_APP_TRAY => {
            let ev = (lparam & 0xFFFF) as u32;
            const NIN_SELECT: u32 = 0x0400;
            const NIN_KEYSELECT: u32 = 0x0401;
            if ev == WM_LBUTTONUP || ev == NIN_SELECT || ev == NIN_KEYSELECT {
                APP.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut() {
                        if let Some(app) = guard.as_mut() {
                            app.toggle_panel_from_tray();
                        }
                    }
                });
            }
            0
        }
        x if x == vsync::WM_APP_VSYNC => {
            APP.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(app) = guard.as_mut() {
                        if let Some(v) = &app.vsync {
                            v.ack();
                        }
                        app.on_panel_tick();
                    }
                }
            });
            0
        }
        x if x == WM_APP_UPDATE => {
            if wparam == WPARAM_UPDATE_RESTART {
                DestroyWindow(hwnd);
                return 0;
            }
            APP.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(app) = guard.as_mut() {
                        if let Some(u) = &app.updater {
                            app.update_snap = u.snapshot();
                            app.invalidate_panel();
                        }
                    }
                }
            });
            0
        }
        WM_MOUSEWHEEL => {

            let delta = ((wparam >> 16) & 0xFFFF) as i16 as f32;
            APP.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(app) = guard.as_mut() {
                        let s = GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
                        app.panel.scroll_by(-delta / 120.0 * 90.0 * s);
                        app.start_panel_anim();
                    }
                }
            });
            0
        }
        WM_KEYDOWN if wparam == 0x1B => {
            APP.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(app) = guard.as_mut() {
                        app.show_panel(false);
                    }
                }
            });
            0
        }
        WM_SIZE => {

            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_TIMER => {
            APP.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(app) = guard.as_mut() {
                        if wparam == TIMER_FRAME {
                            app.on_frame_tick();
                        } else if wparam == TIMER_PANEL {
                            app.on_panel_tick();
                        } else if wparam == TIMER_CARET {
                            app.panel.caret_on = !app.panel.caret_on;
                            app.invalidate_panel();
                        } else if wparam == TIMER_WATCHDOG {
                            app.on_watchdog_tick();
                        } else if wparam == TIMER_TASKBAR_FX && app.taskbar_style != TaskbarStyle::Normal {
                            taskbar_fx::ensure_taskbar_style_alive(app.taskbar_style);
                        }
                    }
                }
            });
            0
        }
        WM_DISPLAYCHANGE | WM_SETTINGCHANGE | WM_DPICHANGED => {
            APP.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(app) = guard.as_mut() {
                        app.sync_layout_and_resize();
                        if app.taskbar_style != TaskbarStyle::Normal {
                            taskbar_fx::ensure_taskbar_style_alive(app.taskbar_style);
                        }
                    }
                }
            });
            0
        }
        WM_APP_SCRIPT_EXITED => {
            APP.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(app) = guard.as_mut() {
                        app.redraw_now();
                    }
                }
            });
            0
        }
        WM_CLOSE => {
            APP.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(app) = guard.as_mut() {
                        app.show_panel(false);
                    }
                }
            });
            0
        }

        WM_DESTROY => {
            APP.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(app) = guard.as_mut() {
                        app.shutdown();
                    }
                }
            });
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn desk_colorref(c: Option<u32>) -> u32 {
    let (r, g, b) = presets::unpack(c.unwrap_or(panel::DEFAULT_DESK));
    terminal::rgb(r, g, b)
}

fn sleep_matches_rect(mode: SleepMode, m: RECT, rc: RECT, zoomed: bool) -> bool {
    if mode == SleepMode::Off {
        return false;
    }
    let full = rc.left <= m.left && rc.top <= m.top && rc.right >= m.right && rc.bottom >= m.bottom;
    if mode == SleepMode::Fullscreen {
        return full;
    }
    let ix = (rc.right.min(m.right) - rc.left.max(m.left)).max(0) as i64;
    let iy = (rc.bottom.min(m.bottom) - rc.top.max(m.top)).max(0) as i64;
    let area = ((m.right - m.left) as i64 * (m.bottom - m.top) as i64).max(1);
    let cover = (ix * iy) as f32 / area as f32;
    match mode {
        SleepMode::Off => false,
        SleepMode::Fullscreen => full,
        SleepMode::Maximized => full || (zoomed && cover > 0.5),
        SleepMode::AnyWindow => cover > 0.3,
    }
}

struct SleepEnumCtx {
    skip_hwnds: [HWND; 3],
    minimizing: Option<(HWND, Instant)>,
    modes: [SleepMode; 2],
    mon_rects: [Option<RECT>; 2],
    causes: [HWND; 2],
}

unsafe extern "system" fn sleep_enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let ctx = &mut *(lparam as *mut SleepEnumCtx);
    let want0 = ctx.modes[0] != SleepMode::Off && ctx.mon_rects[0].is_some() && ctx.causes[0] == 0;
    let want1 = ctx.modes[1] != SleepMode::Off && ctx.mon_rects[1].is_some() && ctx.causes[1] == 0;
    if !want0 && !want1 {
        return 0;
    }
    if hwnd == 0 || ctx.skip_hwnds.contains(&hwnd) || IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
        return 1;
    }
    if ctx.minimizing.is_some_and(|(m, t)| m == hwnd && t.elapsed().as_millis() < 1500) {
        return 1;
    }
    let mut cloaked: u32 = 0;
    if DwmGetWindowAttribute(
        hwnd,
        DWMWA_CLOAKED as u32,
        (&mut cloaked as *mut u32).cast(),
        size_of::<u32>() as u32,
    ) == 0
        && cloaked != 0
    {
        return 1;
    }
    let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
    if (ex & WS_EX_TRANSPARENT) != 0 || ((ex & WS_EX_TOOLWINDOW) != 0 && (ex & WS_EX_APPWINDOW) == 0) {
        return 1;
    }
    let mut cls = [0u16; 64];
    let n = GetClassNameW(hwnd, cls.as_mut_ptr(), cls.len() as i32).max(0) as usize;
    let class = String::from_utf16_lossy(&cls[..n]);
    if matches!(
        class.as_str(),
        "Progman"
            | "WorkerW"
            | "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "NotifyIconOverflowWindow"
            | "TopLevelWindowForOverflowXamlIsland"
            | "XamlExplorerHostIslandWindow"
            | "Windows.UI.Core.CoreWindow"
    ) {
        return 1;
    }
    let mut rc: RECT = zeroed();
    if GetWindowRect(hwnd, &mut rc) == 0 || rc.right <= rc.left || rc.bottom <= rc.top {
        return 1;
    }
    let zoomed = IsZoomed(hwnd) != 0;
    if want0 {
        if let Some(m0) = ctx.mon_rects[0] {
            if sleep_matches_rect(ctx.modes[0], m0, rc, zoomed) {
                ctx.causes[0] = hwnd;
            }
        }
    }
    if want1 {
        if let Some(m1) = ctx.mon_rects[1] {
            if sleep_matches_rect(ctx.modes[1], m1, rc, zoomed) {
                ctx.causes[1] = hwnd;
            }
        }
    }
    let done0 = ctx.modes[0] == SleepMode::Off || ctx.mon_rects[0].is_none() || ctx.causes[0] != 0;
    let done1 = ctx.modes[1] == SleepMode::Off || ctx.mon_rects[1].is_none() || ctx.causes[1] != 0;
    if done0 && done1 { 0 } else { 1 }
}

unsafe extern "system" fn win_event_proc(
    _hook: isize,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    _id_child: i32,
    _thread: u32,
    _time: u32,
) {
    if id_object != 0 {
        return;
    }
    APP.with(|cell| {
        if let Ok(mut guard) = cell.try_borrow_mut() {
            if let Some(app) = guard.as_mut() {
                app.on_window_event(event, hwnd);
            }
        }
    });
}

fn trim_ram() {

    unsafe {
        SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}

fn pick_initial_script(scripts: &[PathBuf]) -> Option<PathBuf> {
    if let Some(pi) = presets::index_of_id("creation") {
        return Some(presets::path_for(pi));
    }
    scripts.first().cloned()
}

fn main() {
    let mutex_name = tray::to_wide("Local\\TtyWallSingleInstanceMutex");
    let instance_mutex = unsafe { CreateMutexW(null(), 0, mutex_name.as_ptr()) };
    if instance_mutex != 0 && unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        unsafe {
            let cls = tray::to_wide("TtyWallControllerClass");
            let existing = FindWindowW(cls.as_ptr(), null());
            if existing != 0 {
                SetLayeredWindowAttributes(existing, 0, 255, LWA_ALPHA);
                ShowWindow(existing, SW_SHOW);
                SetForegroundWindow(existing);
            }
            CloseHandle(instance_mutex);
        }
        return;
    }

    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    logger::init();

    let wallpapers_dir = tray::init_wallpapers_dir();
    let scripts = tray::scan_bat_scripts(&wallpapers_dir);
    let saved_cfg = config::load();
    let valid_saved = |p: Option<PathBuf>| -> Option<PathBuf> {
        p.filter(|path| presets::index_of(path).is_some() || path.is_file())
    };
    let initial_script0 = valid_saved(saved_cfg.script0.clone())
        .or_else(|| pick_initial_script(&scripts));
    let initial_script1 = valid_saved(saved_cfg.script1.clone())
        .or_else(|| initial_script0.clone());
    let monitors = desktop::enumerate_monitors();

    write_fps_file(saved_cfg.fps_cap);

    unsafe {
        let hinst = GetModuleHandleW(null());
        let cursor = LoadCursorW(0, IDC_ARROW);

        let canvas_cls = tray::to_wide("TtyWallCanvasClass");
        let wc_canvas = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(canvas_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: 0,
            hCursor: cursor,
            hbrBackground: 0,
            lpszMenuName: null(),
            lpszClassName: canvas_cls.as_ptr(),
            hIconSm: 0,
        };
        RegisterClassExW(&wc_canvas);

        let (icon_big, owns_big) = tray::create_terminal_icon(32);
        let (icon_small, owns_small) = tray::create_terminal_icon(16);

        let ctrl_cls = tray::to_wide("TtyWallControllerClass");
        let wc_ctrl = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(controller_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: icon_big,
            hCursor: cursor,
            hbrBackground: 0,
            lpszMenuName: null(),
            lpszClassName: ctrl_cls.as_ptr(),
            hIconSm: icon_small,
        };
        RegisterClassExW(&wc_ctrl);

        let prim = &monitors[0].work_screen;
        let prim_w = (prim.right - prim.left).max(800);
        let prim_h = (prim.bottom - prim.top).max(600);
        // Borderless WS_POPUP with zero white Windows titlebar!
        let win_style = WS_POPUP | WS_CLIPCHILDREN;
        let win_ex = WS_EX_TOOLWINDOW | WS_EX_LAYERED;
        let base_w = 600;
        let base_h = 680;
        let cx = prim.left + (prim_w - base_w) / 2;
        let cy = prim.top + (prim_h - base_h) / 2;

        let ctrl_title = tray::to_wide("ttywall");
        let controller_hwnd = CreateWindowExW(
            win_ex,
            ctrl_cls.as_ptr(),
            ctrl_title.as_ptr(),
            win_style,
            cx,
            cy,
            base_w,
            base_h,
            0,
            0,
            hinst,
            null(),
        );
        if controller_hwnd == 0 {
            logger::error("Failed to create controller window");
            return;
        }
        SetLayeredWindowAttributes(controller_hwnd, 0, 255, LWA_ALPHA);
        DragAcceptFiles(controller_hwnd, 1);
        {
            use windows_sys::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND};
            let corner = DWMWCP_ROUND;
            let border: u32 = terminal::rgb(37, 39, 45);
            DwmSetWindowAttribute(controller_hwnd, DWMWA_WINDOW_CORNER_PREFERENCE as u32, (&corner as *const i32).cast(), 4);
            DwmSetWindowAttribute(controller_hwnd, DWMWA_BORDER_COLOR as u32, (&border as *const u32).cast(), 4);
        }

        let dpi = GetDpiForWindow(controller_hwnd).max(96);
        if dpi > 96 {
            let s = dpi as f32 / 96.0;
            let rw = (base_w as f32 * s).round() as i32;
            let rh = (base_h as f32 * s).round() as i32;
            let rx = prim.left + (prim_w - rw) / 2;
            let ry = prim.top + (prim_h - rh) / 2;
            SetWindowPos(controller_hwnd, 0, rx, ry, rw, rh, SWP_NOACTIVATE | SWP_NOZORDER);
        }

        SendMessageW(
            controller_hwnd,
            WM_SETICON,
            ICON_BIG as usize,
            icon_big as LPARAM,
        );
        SendMessageW(
            controller_hwnd,
            WM_SETICON,
            ICON_SMALL as usize,
            icon_small as LPARAM,
        );

        let taskbar_msg_name = tray::to_wide("TaskbarCreated");
        let msg_taskbar_created = RegisterWindowMessageW(taskbar_msg_name.as_ptr());

        let mut app = AppState {
            hinst,
            controller_hwnd,
            wallpaper_hwnd: 0,
            icon_big,
            icon_small,
            owns_big,
            owns_small,
            monitors,
            worker: None,
            layout: DesktopLayout {
                host_x: 0,
                host_y: 0,
                width: 1920,
                height: 1080,
                monitors: Vec::new(),
            },
            wallpapers_dir,
            scripts_cache: scripts,
            script_mon0: initial_script0,
            script_mon1: initial_script1,
            second_mode: saved_cfg.second_mode,
            lang: saved_cfg.lang,
            mode0: saved_cfg.mode0,
            mode1: saved_cfg.mode1,
            font_preset0: saved_cfg.quality0,
            font_preset1: saved_cfg.quality1,
            fps_cap: saved_cfg.fps_cap,
            anim_speed: saved_cfg.anim_speed,
            audio_react: saved_cfg.audio_react,
            clock_seconds: saved_cfg.clock_seconds,
            clock_12h: saved_cfg.clock_12h,
            globe_city: saved_cfg.globe_city,
            auto_rotate_mins: saved_cfg.auto_rotate_mins,
            auto_rotate_last: Instant::now(),
            island_smart: saved_cfg.island_smart,
            title_slot: renderer::ambient_cmd_title_slot(),
            taskbar_style: saved_cfg.taskbar_style,
            sleep_mode0: saved_cfg.sleep_mode0,
            sleep_mode1: saved_cfg.sleep_mode1,
            native0: None,
            native1: None,
            panel_fade: None,
            panel_alpha: 255,
            panel_timer_active: false,
            sleep_cause: [0, 0],
            minimizing: None,
            last_sleep_check: Instant::now(),
            pause_started: [None, None],
            inks: saved_cfg.inks.clone(),
            bg: saved_cfg.bg,
            desk: saved_cfg.desk,
            lyrics: lyrics::Lyrics::start(
                saved_cfg.lyrics
                    || saved_cfg.mode0 == DisplayMode::CmdWindow
                    || (saved_cfg.second_mode != SecondMonitorMode::Off && saved_cfg.mode1 == DisplayMode::CmdWindow)
                    || (saved_cfg.island0 && (saved_cfg.island_content0 != IslandContent::Eq || saved_cfg.island_auto_hide0))
                    || (saved_cfg.second_mode != SecondMonitorMode::Off
                        && saved_cfg.island1
                        && (saved_cfg.island_content1 != IslandContent::Eq || saved_cfg.island_auto_hide1)),
                saved_cfg.lyrics
                    || (saved_cfg.island0 && matches!(saved_cfg.island_content0, IslandContent::Lyrics | IslandContent::Combo))
                    || (saved_cfg.second_mode != SecondMonitorMode::Off
                        && saved_cfg.island1
                        && matches!(saved_cfg.island_content1, IslandContent::Lyrics | IslandContent::Combo)),
            ),
            lyrics_on: saved_cfg.lyrics,
            lyric_glow: saved_cfg.lyric_glow,
            lyric_glow_color: saved_cfg.lyric_glow_color,
            island0: saved_cfg.island0,
            island1: saved_cfg.island1,
            island_size0: saved_cfg.island_size0,
            island_size1: saved_cfg.island_size1,
            island_style0: saved_cfg.island_style0,
            island_style1: saved_cfg.island_style1,
            island_theme0: saved_cfg.island_theme0,
            island_theme1: saved_cfg.island_theme1,
            island_content0: saved_cfg.island_content0,
            island_content1: saved_cfg.island_content1,
            island_bass0: saved_cfg.island_bass0,
            island_bass1: saved_cfg.island_bass1,
            island_auto_hide0: saved_cfg.island_auto_hide0,
            island_auto_hide1: saved_cfg.island_auto_hide1,
            lyric_line: None,
            track_label: None,
            media_playing: false,
            track_progress: None,
            vsync: None,
            hide_icons: saved_cfg.hide_icons,
            media_ascii: saved_cfg.media_ascii,
            media_tint: saved_cfg.media_tint,
            updater: None,
            update_snap: UpdateSnapshot::default(),
            dismissed_update: saved_cfg.dismissed_update.clone(),
            dismissed_notice: saved_cfg.dismissed_notice.clone(),
            eye_gaze: [(0.0, 0.0); 2],
            audio: None,
            audio_bands: audio::AudioBands::default(),
            user_paused: false,
            auto_paused0: false,
            auto_paused1: false,
            buf0: Arc::new(Mutex::new(TerminalBuffer::new(144, 62))),
            buf1: Arc::new(Mutex::new(TerminalBuffer::new(144, 62))),
            sess0: None,
            sess1: None,
            loop0: RamLoopCache::new(),
            loop1: RamLoopCache::new(),
            renderer: GdiRenderer::new(),
            panel: ControlPanel::new(),
            widget: TaskbarWidget::new(),
            welcome_started: Some(Instant::now()),
            force_redraw: true,
            frame_timer_active: true,
            msg_taskbar_created,
        };

        for (id, c) in &app.inks {
            if let Some(i) = presets::index_of_id(id) {
                presets::set_ink(i, Some(*c));
            }
        }
        presets::set_bg(app.bg);
        presets::set_clock_opts(app.clock_seconds, app.clock_12h);
        presets::set_globe_city(app.globe_city);
        presets::set_audio_react(app.audio_react, 0.0);
        renderer::set_desk_color(desk_colorref(app.desk));
        app.vsync = Some(vsync::Vsync::start(controller_hwnd));
        if app.hide_icons {
            desktop::set_desktop_icons_visible(false);
        }
        app.renderer.set_lang(app.lang);
        app.widget.set_lang(app.lang);
        app.attach_wallpaper_window();
        app.widget.attach(controller_hwnd);
        app.updater = Some(Updater::start(controller_hwnd));

        if app.taskbar_style != TaskbarStyle::Normal {
            taskbar_fx::apply_taskbar_style(app.taskbar_style);
            SetTimer(
                controller_hwnd,
                TIMER_TASKBAR_FX,
                TASKBAR_FX_INTERVAL_MS,
                None,
            );
        }

        if let Ok(mut b0) = app.buf0.lock() {
            welcome::render_welcome_frame(&mut b0, 0.0, app.lang);
        }
        app.redraw_now();

        let fps_cap = app.fps_cap;
        APP.with(|cell| {
            *cell.borrow_mut() = Some(app);
        });

        SetTimer(
            controller_hwnd,
            TIMER_FRAME,
            frame_interval_for_fps(fps_cap),
            None,
        );
        SetTimer(controller_hwnd, TIMER_WATCHDOG, WATCHDOG_INTERVAL_MS, None);
        {
            use windows_sys::Win32::UI::Accessibility::SetWinEventHook;
            SetWinEventHook(0x3, 0x17, 0, Some(win_event_proc), 0, 0, 2);
        }


        let mut msg: MSG = zeroed();
        while GetMessageW(&mut msg, 0, 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        APP.with(|cell| {
            *cell.borrow_mut() = None;
        });

        if instance_mutex != 0 {
            CloseHandle(instance_mutex);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sleep_matches_rect_per_monitor_modes() {
        let m0 = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
        let m1 = RECT { left: 1920, top: 0, right: 3840, bottom: 1080 };
        // Fullscreen window on m0 only
        let fs_m0 = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
        assert!(sleep_matches_rect(SleepMode::Fullscreen, m0, fs_m0, false));
        assert!(!sleep_matches_rect(SleepMode::Fullscreen, m1, fs_m0, false));

        // Maximized window on m0 (with 7px DWM resize shadow overlapping m1 slightly)
        let max_m0 = RECT { left: -7, top: -7, right: 1927, bottom: 1047 };
        assert!(!sleep_matches_rect(SleepMode::Fullscreen, m0, max_m0, true));
        assert!(sleep_matches_rect(SleepMode::Maximized, m0, max_m0, true));
        assert!(!sleep_matches_rect(SleepMode::Maximized, m1, max_m0, true));
        assert!(!sleep_matches_rect(SleepMode::AnyWindow, m1, max_m0, true));

        // Medium window on m1 (~45% area): triggers AnyWindow on m1 only
        let win_m1 = RECT { left: 2000, top: 100, right: 3000, bottom: 1033 };
        assert!(sleep_matches_rect(SleepMode::AnyWindow, m1, win_m1, false));
        assert!(!sleep_matches_rect(SleepMode::AnyWindow, m0, win_m1, false));
        assert!(!sleep_matches_rect(SleepMode::Off, m1, win_m1, false));
    }
}
