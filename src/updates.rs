use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

use crate::logger;
use crate::lyrics::{https_get, parse_json, Json};

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const REPO_URL: &str = "https://github.com/chainsawinmyhead/ttywall";
pub const RELEASES_URL: &str = "https://github.com/chainsawinmyhead/ttywall/releases/latest";
pub const WM_APP_UPDATE: u32 = WM_APP + 31;

const API_HOST: &str = "api.github.com";
const API_PATH: &str = "/repos/chainsawinmyhead/ttywall/releases/latest";
const RAW_HOST: &str = "raw.githubusercontent.com";
const RAW_NOTICE_PATH: &str = "/chainsawinmyhead/ttywall/main/notice.txt";
const RECHECK_INTERVAL: Duration = Duration::from_secs(6 * 3600);

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum CheckStatus {
    #[default]
    Idle,
    Checking,
    Checked,
    Offline,
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct UpdateSnapshot {
    pub status: CheckStatus,
    pub latest_tag: Option<String>,
    pub release_url: Option<String>,
    pub notice_text: Option<String>,
    pub notice_url: Option<String>,
}

impl UpdateSnapshot {
    /// Returns the newest release `(tag, url)` when strictly newer than `CURRENT_VERSION`.
    pub fn available_update(&self) -> Option<(&str, &str)> {
        let tag = self.latest_tag.as_deref()?;
        if is_newer(CURRENT_VERSION, tag) {
            Some((tag, self.release_url.as_deref().unwrap_or(RELEASES_URL)))
        } else {
            None
        }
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

pub fn parse_release_json(body: &str) -> Option<(String, String)> {
    let json = parse_json(body)?;
    let tag = match json.get("tag_name")? {
        Json::Str(s) if !s.trim().is_empty() => s.trim().to_string(),
        _ => return None,
    };
    let url = match json.get("html_url") {
        Some(Json::Str(s)) if is_http_url(s.trim()) => s.trim().to_string(),
        _ => RELEASES_URL.to_string(),
    };
    Some((tag, url))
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

#[inline]
pub fn is_http_url(s: &str) -> bool {
    s.starts_with("https://") || s.starts_with("http://")
}

struct Wake {
    stop: bool,
    trigger: bool,
}

pub struct Updater {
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
        let h_raw = notify_hwnd as isize;
        let join = thread::spawn(move || worker_loop(h_raw, s2, w2));
        Self { snap, wake, join: Some(join) }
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

fn notify(hwnd_raw: isize) {
    if hwnd_raw != 0 {
        unsafe {
            PostMessageW(hwnd_raw as HWND, WM_APP_UPDATE, 0, 0);
        }
    }
}

fn fetch_all() -> (CheckStatus, Option<String>, Option<String>, Option<String>, Option<String>) {
    let rel_headers = [
        ("User-Agent", "ttywall"),
        ("Accept", "application/vnd.github+json"),
    ];
    let mut any_ok = false;
    let mut tag = None;
    let mut rel_url = None;
    if let Some((status, body)) = https_get(API_HOST, API_PATH, &rel_headers) {
        if status == 200 {
            any_ok = true;
            if let Some((t, u)) = parse_release_json(&body) {
                tag = Some(t);
                rel_url = Some(u);
            }
        } else if status == 404 {
            // Repository has no published release yet — reachable without an error.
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
    (st, tag, rel_url, notice_text, notice_url)
}

fn worker_loop(
    hwnd_raw: isize,
    snap: Arc<Mutex<UpdateSnapshot>>,
    wake: Arc<(Mutex<Wake>, Condvar)>,
) {
    // Wait briefly after startup so desktop wallpaper initialization has zero contention.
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
        notify(hwnd_raw);

        let (status, latest_tag, release_url, notice_text, notice_url) = fetch_all();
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
                s.notice_text = notice_text;
                s.notice_url = notice_url;
            }
        }
        notify(hwnd_raw);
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
        let j = r#"{"tag_name":"v0.2.0","html_url":"https://github.com/chainsawinmyhead/ttywall/releases/tag/v0.2.0"}"#;
        assert_eq!(
            parse_release_json(j),
            Some((
                "v0.2.0".to_string(),
                "https://github.com/chainsawinmyhead/ttywall/releases/tag/v0.2.0".to_string(),
            ))
        );
        let unsafe_j = r#"{"tag_name":"v0.2.0","html_url":"cmd://calc"}"#;
        assert_eq!(
            parse_release_json(unsafe_j),
            Some(("v0.2.0".to_string(), RELEASES_URL.to_string()))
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
