use std::fs::File;
use std::io::Write;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Networking::WinHttp::{
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_QUERY_CONTENT_LENGTH,
    WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE, WinHttpCloseHandle, WinHttpConnect,
    WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
    WinHttpSendRequest, WinHttpSetTimeouts,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

use crate::logger;
use crate::lyrics::{https_get, parse_json, Json};
use crate::tray::to_wide;

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const REPO_URL: &str = "https://github.com/chainsawinmyhead/ttywall";
pub const RELEASES_URL: &str = "https://github.com/chainsawinmyhead/ttywall/releases/latest";
pub const WM_APP_UPDATE: u32 = WM_APP + 31;
pub const WPARAM_UPDATE_RESTART: usize = 1;

const API_HOST: &str = "api.github.com";
const API_PATH: &str = "/repos/chainsawinmyhead/ttywall/releases/latest";
const RAW_HOST: &str = "raw.githubusercontent.com";
const RAW_NOTICE_PATH: &str = "/chainsawinmyhead/ttywall/main/notice.txt";
const RECHECK_INTERVAL: Duration = Duration::from_secs(6 * 3600);
const MAX_DOWNLOAD_BYTES: usize = 50 << 20;
const MIN_EXE_BYTES: usize = 100_000;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum CheckStatus {
    #[default]
    Idle,
    Checking,
    Checked,
    Offline,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum InstallState {
    #[default]
    Idle,
    Downloading(u8),
    Installing,
    Failed,
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct UpdateSnapshot {
    pub status: CheckStatus,
    pub install_state: InstallState,
    pub latest_tag: Option<String>,
    pub release_url: Option<String>,
    pub download_url: Option<String>,
    pub notice_text: Option<String>,
    pub notice_url: Option<String>,
}

impl UpdateSnapshot {
    /// Returns the newest release `(tag, page_url)` when strictly newer than `CURRENT_VERSION`.
    pub fn available_update(&self) -> Option<(&str, &str)> {
        let tag = self.latest_tag.as_deref()?;
        if is_newer(CURRENT_VERSION, tag) {
            Some((tag, self.release_url.as_deref().unwrap_or(RELEASES_URL)))
        } else {
            None
        }
    }

    pub fn can_one_click_install(&self) -> bool {
        self.available_update().is_some() && self.download_url.is_some()
    }
}

pub fn parse_semver(s: &str) -> Option<(u32, u32, u32)> {
    let trimmed = s.trim().trim_start_matches(['v', 'V']);
    let core = trimmed.split(['-', '+']).next()?.trim();
    let mut parts = core.split('.');
    let maj: u32 = parts.next()?.parse().ok()?;
    let min: u32 = parts.next().unwrap_or("0").parse().ok()?;
    let pat: u32 = parts.next().unwrap_or("0").parse().ok()?;
    Some((maj, min, pat))
}

pub fn is_newer(current: &str, candidate: &str) -> bool {
    matches!((parse_semver(current), parse_semver(candidate)), (Some(a), Some(b)) if b > a)
}

#[inline]
pub fn is_http_url(s: &str) -> bool {
    s.starts_with("https://") || s.starts_with("http://")
}

pub fn split_https_url(url: &str) -> Option<(&str, &str)> {
    let rest = url.strip_prefix("https://")?;
    let (host, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    if host.is_empty() || host.contains(['\\', ' ', '@']) {
        return None;
    }
    Some((host, path))
}

pub fn is_trusted_download_url(url: &str) -> bool {
    let Some((host, _)) = split_https_url(url) else {
        return false;
    };
    let h = host.to_ascii_lowercase();
    h == "github.com"
        || h.ends_with(".github.com")
        || h == "githubusercontent.com"
        || h.ends_with(".githubusercontent.com")
}

pub fn parse_release_json(body: &str) -> Option<(String, String, Option<String>)> {
    let json = parse_json(body)?;
    let tag = match json.get("tag_name")? {
        Json::Str(s) if !s.trim().is_empty() => s.trim().to_string(),
        _ => return None,
    };
    let url = match json.get("html_url") {
        Some(Json::Str(s)) if is_http_url(s.trim()) => s.trim().to_string(),
        _ => RELEASES_URL.to_string(),
    };
    let mut dl = None;
    if let Some(Json::Arr(assets)) = json.get("assets") {
        for a in assets {
            let name_ok = matches!(a.get("name"), Some(Json::Str(n)) if n.trim().eq_ignore_ascii_case("ttywall.exe"));
            if name_ok {
                if let Some(Json::Str(u)) = a.get("browser_download_url") {
                    let u = u.trim();
                    if is_trusted_download_url(u) {
                        dl = Some(u.to_string());
                        break;
                    }
                }
            }
        }
    }
    Some((tag, url, dl))
}

pub fn parse_notice_txt(body: &str) -> Option<(String, Option<String>)> {
    let mut lines = body
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'));
    let first = lines.next()?;
    let msg: String = first.split_whitespace().collect::<Vec<_>>().join(" ");
    if msg.is_empty() {
        return None;
    }
    let url = lines.find(|l| is_http_url(l)).map(str::to_string);
    Some((msg, url))
}

struct Wake {
    stop: bool,
    trigger: bool,
}

pub struct Updater {
    hwnd_raw: isize,
    snap: Arc<Mutex<UpdateSnapshot>>,
    wake: Arc<(Mutex<Wake>, Condvar)>,
    join: Option<JoinHandle<()>>,
}

impl Updater {
    pub fn start(notify_hwnd: HWND) -> Self {
        let snap = Arc::new(Mutex::new(UpdateSnapshot::default()));
        let wake = Arc::new((Mutex::new(Wake { stop: false, trigger: true }), Condvar::new()));
        let s2 = snap.clone();
        let w2 = wake.clone();
        let hwnd_raw = notify_hwnd as isize;
        let join = thread::spawn(move || worker_loop(hwnd_raw, s2, w2));
        Self { hwnd_raw, snap, wake, join: Some(join) }
    }

    pub fn snapshot(&self) -> UpdateSnapshot {
        self.snap.lock().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn check_now(&self) {
        if let Ok(mut w) = self.wake.0.lock() {
            w.trigger = true;
            self.wake.1.notify_one();
        }
    }

    pub fn start_install(&self) {
        let (dl_url, tag) = {
            let Ok(mut s) = self.snap.lock() else { return };
            if matches!(s.install_state, InstallState::Downloading(_) | InstallState::Installing) {
                return;
            }
            let Some((tag_ref, _)) = s.available_update() else { return };
            let tag = tag_ref.to_string();
            let Some(dl) = s.download_url.clone() else {
                s.install_state = InstallState::Failed;
                notify(self.hwnd_raw, 0);
                return;
            };
            s.install_state = InstallState::Downloading(0);
            (dl, tag)
        };
        notify(self.hwnd_raw, 0);

        let snap = self.snap.clone();
        let hwnd_raw = self.hwnd_raw;
        thread::spawn(move || {
            logger::info(&format!("Downloading update {} from {}", tag, dl_url));
            let staged = logger::app_data_dir().join("ttywall_update.exe");
            let mut last_pct: u8 = 255;
            let ok = https_download_binary(&dl_url, &staged, |pct| {
                if pct != last_pct {
                    last_pct = pct;
                    if let Ok(mut s) = snap.lock() {
                        s.install_state = InstallState::Downloading(pct);
                    }
                    notify(hwnd_raw, 0);
                }
            });
            if !ok {
                logger::error("Failed to download or verify update binary");
                if let Ok(mut s) = snap.lock() {
                    s.install_state = InstallState::Failed;
                }
                notify(hwnd_raw, 0);
                return;
            }
            if let Ok(mut s) = snap.lock() {
                s.install_state = InstallState::Installing;
            }
            notify(hwnd_raw, 0);

            if spawn_replace_and_relaunch(&staged) {
                logger::info("Updater script spawned; closing app to apply update");
                notify(hwnd_raw, WPARAM_UPDATE_RESTART);
            } else {
                logger::error("Failed to spawn updater script");
                let _ = std::fs::remove_file(&staged);
                if let Ok(mut s) = snap.lock() {
                    s.install_state = InstallState::Failed;
                }
                notify(hwnd_raw, 0);
            }
        });
    }
}

impl Drop for Updater {
    fn drop(&mut self) {
        if let Ok(mut w) = self.wake.0.lock() {
            w.stop = true;
            self.wake.1.notify_one();
        }
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

fn notify(hwnd_raw: isize, wparam: usize) {
    if hwnd_raw != 0 {
        unsafe {
            PostMessageW(hwnd_raw as HWND, WM_APP_UPDATE, wparam, 0);
        }
    }
}

fn https_download_binary(url: &str, dest: &Path, mut on_progress: impl FnMut(u8)) -> bool {
    if !is_trusted_download_url(url) {
        return false;
    }
    let Some((host, path)) = split_https_url(url) else {
        return false;
    };
    let part = PathBuf::from(format!("{}.part", dest.to_string_lossy()));
    let _ = std::fs::remove_file(&part);

    let ok = unsafe {
        let agent = to_wide("ttywall/updater");
        let session = WinHttpOpen(
            agent.as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            std::ptr::null(),
            std::ptr::null(),
            0,
        );
        if session.is_null() {
            return false;
        }
        WinHttpSetTimeouts(session, 8000, 8000, 10000, 30000);
        let host_w = to_wide(host);
        let conn = WinHttpConnect(session, host_w.as_ptr(), 443, 0);
        let verb = to_wide("GET");
        let obj = to_wide(path);
        let req = if conn.is_null() {
            std::ptr::null_mut()
        } else {
            WinHttpOpenRequest(
                conn,
                verb.as_ptr(),
                obj.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                WINHTTP_FLAG_SECURE,
            )
        };

        let mut downloaded_ok = false;
        if !req.is_null()
            && WinHttpSendRequest(req, std::ptr::null(), 0, std::ptr::null(), 0, 0, 0) != 0
            && WinHttpReceiveResponse(req, std::ptr::null_mut()) != 0
        {
            let mut status: u32 = 0;
            let mut slen = 4u32;
            WinHttpQueryHeaders(
                req,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                std::ptr::null(),
                (&mut status as *mut u32).cast(),
                &mut slen,
                std::ptr::null_mut(),
            );
            let mut total: u32 = 0;
            let mut clen = 4u32;
            WinHttpQueryHeaders(
                req,
                WINHTTP_QUERY_CONTENT_LENGTH | WINHTTP_QUERY_FLAG_NUMBER,
                std::ptr::null(),
                (&mut total as *mut u32).cast(),
                &mut clen,
                std::ptr::null_mut(),
            );

            if status == 200 {
                if let Ok(mut file) = File::create(&part) {
                    let mut buf = vec![0u8; 32768];
                    let mut got: usize = 0;
                    let mut head = [0u8; 2];
                    let mut head_n = 0usize;
                    let mut write_err = false;
                    loop {
                        let mut read: u32 = 0;
                        if WinHttpReadData(req, buf.as_mut_ptr().cast(), buf.len() as u32, &mut read) == 0 {
                            write_err = true;
                            break;
                        }
                        if read == 0 {
                            break;
                        }
                        let slice = &buf[..read as usize];
                        if head_n < 2 {
                            let take = (2 - head_n).min(slice.len());
                            head[head_n..head_n + take].copy_from_slice(&slice[..take]);
                            head_n += take;
                        }
                        got = got.saturating_add(slice.len());
                        if got > MAX_DOWNLOAD_BYTES || file.write_all(slice).is_err() {
                            write_err = true;
                            break;
                        }
                        let pct = if total > 0 {
                            ((got as u64 * 100) / total as u64).min(99) as u8
                        } else {
                            ((got / 32768).min(95)) as u8
                        };
                        on_progress(pct);
                    }
                    let _ = file.flush();
                    let size_ok = got >= MIN_EXE_BYTES && (total == 0 || got == total as usize);
                    if !write_err && size_ok && head == *b"MZ" {
                        on_progress(100);
                        downloaded_ok = true;
                    }
                }
            }
        }

        for h in [req, conn, session] {
            if !h.is_null() {
                WinHttpCloseHandle(h);
            }
        }
        downloaded_ok
    };

    if !ok {
        let _ = std::fs::remove_file(&part);
        return false;
    }
    let _ = std::fs::remove_file(dest);
    if std::fs::rename(&part, dest).is_err() {
        let _ = std::fs::remove_file(&part);
        return false;
    }
    true
}

fn spawn_replace_and_relaunch(staged_exe: &Path) -> bool {
    let Ok(cur_exe) = std::env::current_exe() else {
        return false;
    };
    let src = staged_exe.to_string_lossy();
    let dst = cur_exe.to_string_lossy();
    if src.contains(['"', '\r', '\n']) || dst.contains(['"', '\r', '\n']) {
        return false;
    }
    let script_path = logger::app_data_dir().join("apply_update.cmd");
    let script = format!(
        "@echo off\r\n\
         setlocal\r\n\
         set \"SRC={}\"\r\n\
         set \"DST={}\"\r\n\
         for /L %%i in (1,1,40) do (\r\n\
           copy /y \"%SRC%\" \"%DST%\" >nul 2>nul\r\n\
           if not errorlevel 1 goto ok\r\n\
           ping -n 1 -w 250 127.0.0.1 >nul\r\n\
         )\r\n\
         exit /b 1\r\n\
         :ok\r\n\
         del /f /q \"%SRC%\" >nul 2>nul\r\n\
         start \"\" \"%DST%\"\r\n\
         del /f /q \"%~f0\" >nul 2>nul\r\n",
        src, dst
    );
    if std::fs::write(&script_path, script).is_err() {
        return false;
    }
    Command::new("cmd.exe")
        .args(["/C", &script_path.to_string_lossy()])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .is_ok()
}

fn fetch_all() -> (
    CheckStatus,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
) {
    let rel_headers = [
        ("User-Agent", "ttywall"),
        ("Accept", "application/vnd.github+json"),
    ];
    let mut any_ok = false;
    let mut tag = None;
    let mut rel_url = None;
    let mut dl_url = None;
    if let Some((status, body)) = https_get(API_HOST, API_PATH, &rel_headers) {
        if status == 200 {
            any_ok = true;
            if let Some((t, u, d)) = parse_release_json(&body) {
                tag = Some(t);
                rel_url = Some(u);
                dl_url = d;
            }
        } else if status == 404 {
            any_ok = true;
        }
    }

    let raw_headers = [("User-Agent", "ttywall"), ("Cache-Control", "no-cache")];
    let mut notice_text = None;
    let mut notice_url = None;
    if let Some((status, body)) = https_get(RAW_HOST, RAW_NOTICE_PATH, &raw_headers) {
        if status == 200 {
            any_ok = true;
            if let Some((msg, url)) = parse_notice_txt(&body) {
                notice_text = Some(msg);
                notice_url = url;
            }
        } else if status == 404 {
            any_ok = true;
        }
    }

    let st = if any_ok { CheckStatus::Checked } else { CheckStatus::Offline };
    (st, tag, rel_url, dl_url, notice_text, notice_url)
}

fn worker_loop(
    hwnd_raw: isize,
    snap: Arc<Mutex<UpdateSnapshot>>,
    wake: Arc<(Mutex<Wake>, Condvar)>,
) {
    {
        let Ok(mut w) = wake.0.lock() else { return };
        let res = wake.1.wait_timeout_while(w, Duration::from_millis(1600), |st| !st.stop).ok();
        let Some((guard, _)) = res else { return };
        w = guard;
        if w.stop {
            return;
        }
    }

    let mut last_check = Instant::now() - RECHECK_INTERVAL;
    loop {
        {
            let Ok(mut w) = wake.0.lock() else { break };
            loop {
                if w.stop {
                    return;
                }
                if w.trigger || last_check.elapsed() >= RECHECK_INTERVAL {
                    w.trigger = false;
                    break;
                }
                let wait_for = RECHECK_INTERVAL.saturating_sub(last_check.elapsed());
                let Ok((g, _)) = wake.1.wait_timeout(w, wait_for) else { return };
                w = g;
            }
        }
        if let Ok(mut s) = snap.lock() {
            s.status = CheckStatus::Checking;
        }
        notify(hwnd_raw, 0);

        let (status, latest_tag, release_url, download_url, notice_text, notice_url) = fetch_all();
        last_check = Instant::now();
        if let Some(t) = &latest_tag {
            if is_newer(CURRENT_VERSION, t) {
                logger::info(&format!("GitHub update available: {} (current v{})", t, CURRENT_VERSION));
            }
        }
        if let Some(n) = &notice_text {
            logger::info(&format!("GitHub announcement loaded: {}", n));
        }

        if let Ok(mut s) = snap.lock() {
            s.status = status;
            if status == CheckStatus::Checked {
                s.latest_tag = latest_tag;
                s.release_url = release_url;
                s.download_url = download_url;
                s.notice_text = notice_text;
                s.notice_url = notice_url;
                if matches!(s.install_state, InstallState::Failed) {
                    s.install_state = InstallState::Idle;
                }
            }
        }
        notify(hwnd_raw, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_parsing_and_comparison_work() {
        assert_eq!(parse_semver("0.1.0"), Some((0, 1, 0)));
        assert_eq!(parse_semver("v0.2.1-beta"), Some((0, 2, 1)));
        assert!(is_newer("0.1.0", "v0.1.1"));
        assert!(is_newer("0.1.0", "v0.2.0"));
        assert!(is_newer("0.1.9", "1.0.0"));
        assert!(!is_newer("0.1.0", "v0.1.0"));
        assert!(!is_newer("0.2.0", "v0.1.9"));
    }

    #[test]
    fn release_json_and_notice_parse_cleanly() {
        let j = r#"{"tag_name":"v0.2.0","html_url":"https://github.com/chainsawinmyhead/ttywall/releases/tag/v0.2.0","assets":[{"name":"ttywall.exe","browser_download_url":"https://github.com/chainsawinmyhead/ttywall/releases/download/v0.2.0/ttywall.exe"}]}"#;
        assert_eq!(
            parse_release_json(j),
            Some((
                "v0.2.0".to_string(),
                "https://github.com/chainsawinmyhead/ttywall/releases/tag/v0.2.0".to_string(),
                Some("https://github.com/chainsawinmyhead/ttywall/releases/download/v0.2.0/ttywall.exe".to_string()),
            ))
        );
        let unsafe_j = r#"{"tag_name":"v0.2.0","html_url":"cmd://calc","assets":[{"name":"ttywall.exe","browser_download_url":"https://evil.example/ttywall.exe"}]}"#;
        assert_eq!(
            parse_release_json(unsafe_j),
            Some(("v0.2.0".to_string(), RELEASES_URL.to_string(), None))
        );

        let n = "# comment\n\n  New wallpaper pack released!  \nhttps://github.com/chainsawinmyhead/ttywall\n";
        assert_eq!(
            parse_notice_txt(n),
            Some((
                "New wallpaper pack released!".to_string(),
                Some("https://github.com/chainsawinmyhead/ttywall".to_string()),
            ))
        );
        assert_eq!(parse_notice_txt("# empty notice\n   \n"), None);
    }
}
