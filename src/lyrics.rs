use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows_sys::Win32::Networking::WinHttp::{
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_QUERY_FLAG_NUMBER,
    WINHTTP_QUERY_STATUS_CODE, WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest,
    WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
    WinHttpSetTimeouts,
};
use windows_sys::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows_sys::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime;

use crate::logger;
use crate::tray::to_wide;

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub t: f32,
    pub text: String,
    pub words: Vec<(f32, usize)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LyricState {
    pub track: String,
    pub text: String,
    pub sung_chars: f32,
    pub is_note: bool,
}

type Lines = Vec<Line>;

const WORD_LEAD: f32 = 0.25;
const MUSIC_APPS: &[&str] = &["spotify", "yandex", "music", "soundcloud", "aimp", "foobar", "vlc", "winamp", "musicbee", "deezer", "tidal"];
const CHAT_APPS: &[&str] = &["telegram", "discord", "zoom", "teams", "obs", "whatsapp", "skype"];
const BROWSERS: &[&str] = &["chrome", "msedge", "firefox", "opera", "brave", "vivaldi"];
const NOT_MUSIC: &[&str] = &["stream", "стрим", "обзор", "review", "podcast", "подкаст", "trailer", "трейлер", "shorts", "episode", "серия", "выпуск"];
const TEMPO: &[&str] = &["sped up", "speed up", "spedup", "slowed", "nightcore", "daycore"];
const VERSIONS: &[&str] = &["remix", "live", "acoustic", "instrumental"];
const CREDITS: &[&str] = &["written by", "composed by", "lyrics by", "produced by", "producer", "作词", "作曲", "编曲", "制作", "слова", "музыка:"];

struct Track {
    key: String,
    label: String,
    lines: Arc<Lines>,
    pos: f32,
    duration: f32,
    sampled: Instant,
    playing: bool,
    rate: f32,
    offset: f32,
}

pub struct Lyrics {
    state: Arc<Mutex<Option<Track>>>,
    enabled: Arc<AtomicBool>,
    want_lyrics: Arc<AtomicBool>,
    high: Mutex<(String, f32)>,
}

impl Lyrics {
    pub fn start(enabled: bool, want_lyrics: bool) -> Self {
        let state = Arc::new(Mutex::new(None));
        let on = Arc::new(AtomicBool::new(enabled));
        let wl = Arc::new(AtomicBool::new(want_lyrics));
        let (st, en, wlc) = (Arc::clone(&state), Arc::clone(&on), Arc::clone(&wl));
        thread::spawn(move || {
            unsafe {
                CoInitializeEx(std::ptr::null(), COINIT_MULTITHREADED as u32);
            }
            let mut cache: HashMap<String, Arc<Lines>> = HashMap::new();
            let mut last_app = String::new();
            loop {
                if en.load(Ordering::Relaxed) {
                    let fetch_lrc = wlc.load(Ordering::Relaxed);
                    let now = poll(&mut cache, &mut last_app, fetch_lrc);
                    if let Ok(mut g) = st.lock() {
                        let offset = g.as_ref().filter(|t: &&Track| now.as_ref().is_some_and(|n| n.key == t.key)).map(|t| t.offset);
                        *g = now.map(|mut n| {
                            n.offset = offset.unwrap_or_else(|| load_offset(&n.key));
                            n
                        });
                    }
                } else if let Ok(mut g) = st.lock() {
                    *g = None;
                }
                thread::sleep(Duration::from_millis(300));
            }
        });
        Self { state, enabled: on, want_lyrics: wl, high: Mutex::new((String::new(), 0.0)) }
    }

    pub fn set_mode(&self, enabled: bool, want_lyrics: bool) {
        self.enabled.store(enabled, Ordering::Relaxed);
        self.want_lyrics.store(want_lyrics, Ordering::Relaxed);
    }

    pub fn track_label(&self) -> Option<String> {
        let g = self.state.lock().ok()?;
        g.as_ref().map(|t| t.label.clone())
    }

    /// Returns `(is_playing, normalized_progress)` for active media session.
    pub fn playback_progress(&self) -> (bool, Option<f32>) {
        let Ok(g) = self.state.lock() else {
            return (false, None);
        };
        let Some(t) = g.as_ref() else {
            return (false, None);
        };
        let cur = t.pos + if t.playing { t.sampled.elapsed().as_secs_f32() * t.rate } else { 0.0 };
        let prog = if t.duration > 1.0 {
            Some((cur / t.duration).clamp(0.0, 1.0))
        } else {
            None
        };
        (t.playing, prog)
    }

    pub fn current(&self) -> Option<LyricState> {
        if !self.want_lyrics.load(Ordering::Relaxed) {
            return None;
        }
        let g = self.state.lock().ok()?;
        let t = g.as_ref()?;
        if !t.playing || t.lines.is_empty() {
            return None;
        }
        let mut raw = t.pos + if t.playing { t.sampled.elapsed().as_secs_f32() * t.rate } else { 0.0 };
        if let Ok(mut h) = self.high.lock() {
            if h.0 != t.key {
                *h = (t.key.clone(), raw);
            } else if raw < h.1 && h.1 - raw < 1.0 {
                raw = h.1;
            } else {
                h.1 = raw;
            }
        }
        let pos = raw + t.offset;
        let idx = t.lines.partition_point(|l| l.t <= pos);
        let Some(line) = idx.checked_sub(1).map(|i| &t.lines[i]).filter(|l| !l.text.trim().is_empty()) else {
            return Some(LyricState { track: t.label.clone(), text: "♪".to_string(), sung_chars: 0.0, is_note: true });
        };
        let next_t = t.lines.get(idx).map(|l| l.t);
        let sung_chars = line_sung_chars(line, next_t, pos + WORD_LEAD);
        Some(LyricState { track: t.label.clone(), text: line.text.clone(), sung_chars, is_note: false })
    }

    pub fn offset(&self) -> Option<f32> {
        let g = self.state.lock().ok()?;
        g.as_ref().filter(|t| !t.lines.is_empty()).map(|t| t.offset)
    }

    pub fn nudge(&self, delta: f32) {
        if let Ok(mut g) = self.state.lock() {
            if let Some(t) = g.as_mut() {
                t.offset = ((t.offset + delta) * 100.0).round() / 100.0;
                let _ = std::fs::write(cache_path(&t.key, "off"), t.offset.to_string());
            }
        }
    }
}

fn line_sung_chars(line: &Line, next_line_t: Option<f32>, p: f32) -> f32 {
    if line.words.is_empty() {
        let total = line.text.chars().count() as f32;
        let span = next_line_t.map_or(3.0, |nt| nt - line.t).clamp(0.4, 8.0);
        return ((p - line.t) / span).clamp(0.0, 1.0) * total;
    }
    let k = line.words.partition_point(|(ws, _)| *ws <= p);
    if k == 0 {
        return 0.0;
    }
    let w = k - 1;
    let (w_start, w_end) = line.words[w];
    let prev_end = if w == 0 { 0 } else { line.words[w - 1].1 };
    let w_next_t = if let Some(&(nt, _)) = line.words.get(w + 1) {
        nt
    } else {
        let tail = next_line_t.map_or(0.45, |nt| (nt - w_start).clamp(0.22, 0.9));
        w_start + tail
    };
    let frac = ((p - w_start) / (w_next_t - w_start).max(0.06)).clamp(0.0, 1.0);
    prev_end as f32 + w_end.saturating_sub(prev_end) as f32 * frac
}

fn filetime_now() -> i64 {
    let mut ft = unsafe { std::mem::zeroed() };
    unsafe { GetSystemTimePreciseAsFileTime(&mut ft) };
    ((ft.dwHighDateTime as i64) << 32) | ft.dwLowDateTime as i64
}

fn pick_session(mgr: &Manager, last_app: &str) -> Option<(Session, String)> {
    let sessions = mgr.GetSessions().ok()?;
    let mut best: Option<(i32, Session, String)> = None;
    for i in 0..sessions.Size().ok()? {
        let Ok(s) = sessions.GetAt(i) else {
            continue;
        };
        let app = s.SourceAppUserModelId().map(|h| h.to_string().to_lowercase()).unwrap_or_default();
        let playing = s.GetPlaybackInfo().and_then(|p| p.PlaybackStatus()).is_ok_and(|st| st == Status::Playing);
        let mut score = if playing { 100 } else { 0 };
        if MUSIC_APPS.iter().any(|m| app.contains(m)) {
            score += 20;
        }
        if CHAT_APPS.iter().any(|m| app.contains(m)) {
            score -= 70;
        }
        if app == last_app {
            score += 15;
        }
        if best.as_ref().is_none_or(|(b, _, _)| score > *b) {
            best = Some((score, s, app));
        }
    }
    best.filter(|(score, _, _)| *score > -50).map(|(_, s, a)| (s, a))
}

fn looks_like_music(title: &str, duration: f32) -> bool {
    let t = title.to_lowercase();
    !NOT_MUSIC.iter().any(|w| t.contains(w)) && (duration <= 0.0 || (45.0..=600.0).contains(&duration))
}

fn poll(cache: &mut HashMap<String, Arc<Lines>>, last_app: &mut String, fetch_lyrics: bool) -> Option<Track> {
    let mgr = Manager::RequestAsync().ok()?.get().ok()?;
    let (s, app) = pick_session(&mgr, last_app)?;
    *last_app = app.clone();
    let props = s.TryGetMediaPropertiesAsync().ok()?.get().ok()?;
    let title = props.Title().ok()?.to_string();
    if title.trim().is_empty() {
        return None;
    }
    let artist = props.Artist().map(|h| h.to_string()).unwrap_or_default();
    let album = props.AlbumTitle().map(|h| h.to_string()).unwrap_or_default();
    let tl = s.GetTimelineProperties().ok()?;
    let info = s.GetPlaybackInfo().ok()?;
    let playing = info.PlaybackStatus().ok()? == Status::Playing;
    let rate = info.PlaybackRate().and_then(|r| r.Value()).map(|v| v as f32).unwrap_or(1.0).clamp(0.25, 4.0);
    let duration = tl.EndTime().map(|t| t.Duration as f32 / 1e7).unwrap_or(0.0);
    if BROWSERS.iter().any(|b| app.contains(b)) && album.is_empty() && !looks_like_music(&title, duration) {
        return None;
    }
    let mut pos = tl.Position().map(|t| t.Duration as f32 / 1e7).unwrap_or(0.0);
    if playing {
        if let Ok(upd) = tl.LastUpdatedTime() {
            let lag = (filetime_now() - upd.UniversalTime) as f32 / 1e7;
            if (0.0..600.0).contains(&lag) {
                pos += lag * rate;
            }
        }
    }
    let key = format!("{}\u{1}{}", artist.to_lowercase(), title.to_lowercase());
    let (a_trim, t_trim) = (artist.trim(), title.trim());
    let label = if a_trim.is_empty() || t_trim.to_lowercase().starts_with(&a_trim.to_lowercase()) {
        t_trim.to_string()
    } else {
        format!("{} — {}", a_trim, t_trim)
    };
    let lines = if !fetch_lyrics {
        Arc::new(Vec::new())
    } else {
        match cache.get(&key) {
            Some(l) => Arc::clone(l),
            None => {
                let l = Arc::new(load_or_fetch(&key, &artist, &title, &album, duration));
                cache.insert(key.clone(), Arc::clone(&l));
                l
            }
        }
    };
    Some(Track { key, label, lines, pos, duration, sampled: Instant::now(), playing, rate, offset: 0.0 })
}

fn cache_path(key: &str, ext: &str) -> PathBuf {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in key.bytes() {
        h = (h ^ b as u64).wrapping_mul(0x100000001b3);
    }
    let dir = logger::app_data_dir().join("lyrics2");
    let _ = std::fs::create_dir_all(&dir);
    dir.join(format!("{:016x}.{}", h, ext))
}

fn load_offset(key: &str) -> f32 {
    std::fs::read_to_string(cache_path(key, "off")).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(0.0)
}

fn load_or_fetch(key: &str, artist: &str, title: &str, album: &str, duration: f32) -> Lines {
    let lrc = cache_path(key, "lrc");
    if let Ok(text) = std::fs::read_to_string(&lrc) {
        return finish(parse_lrc(&text));
    }
    let none = cache_path(key, "none");
    let fresh_miss = std::fs::metadata(&none)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .is_some_and(|age| age < Duration::from_secs(3 * 24 * 3600));
    if fresh_miss {
        return Vec::new();
    }
    let q = Query::new(artist, title);
    match fetch(&q, album, duration) {
        Some((lines, source)) => {
            let lines = finish(lines);
            let _ = std::fs::write(&lrc, to_lrc(&lines));
            logger::info(&format!("Lyrics found for '{} - {}' via {}", artist, title, source));
            lines
        }
        None => {
            let _ = std::fs::write(&none, "");
            Vec::new()
        }
    }
}

struct Query {
    artist: String,
    title: String,
    tempo: bool,
    version: Option<&'static str>,
}

fn strip_junk(s: &str) -> String {
    let mut out = String::new();
    let mut depth = 0;
    for c in s.chars() {
        match c {
            '(' | '[' | '【' | '「' => depth += 1,
            ')' | ']' | '】' | '」' => depth = (depth - 1).max(0),
            c if depth == 0 && !(c as u32 >= 0x1F000 || (0x2600..=0x27BF).contains(&(c as u32)) || c == '\u{FE0F}') => out.push(c),
            _ => {}
        }
    }
    let mut s = out;
    for cut in [" feat.", " feat ", " ft.", " ft ", " prod.", " prod ", " #"] {
        if let Some(i) = s.to_lowercase().find(cut) {
            s.truncate(i);
        }
    }
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn first_artist(a: &str) -> String {
    let a = a.trim().trim_end_matches(" - Topic").trim_end_matches("VEVO").trim();
    let low = a.to_lowercase();
    let mut cut = a.len();
    for sep in [",", " & ", " x ", " feat", " ft.", " и ", " and "] {
        if let Some(i) = low.find(sep) {
            cut = cut.min(i);
        }
    }
    a[..cut].trim().to_string()
}

impl Query {
    fn new(artist: &str, title: &str) -> Self {
        let low = title.to_lowercase();
        let tempo = TEMPO.iter().any(|m| low.contains(m));
        let version = VERSIONS.iter().copied().find(|m| low.contains(m));
        let channel = artist.trim().ends_with(" - Topic") || artist.contains("VEVO");
        let mut artist = first_artist(artist);
        let mut t = title.to_string();
        if let Some((a, b)) = t.split_once(" - ").map(|(a, b)| (a.trim().to_string(), b.trim().to_string())) {
            let bl = b.to_lowercase();
            if TEMPO.iter().chain(VERSIONS).any(|m| bl.contains(m)) {
                t = a;
            } else if artist.is_empty() || similarity(&first_artist(&a), &artist) >= 0.8 || channel {
                artist = first_artist(&a);
                t = b;
            }
        } else if let Some(i) = low.find(" by ") {
            if artist.is_empty() {
                artist = first_artist(&title[i + 4..]);
                t = title[..i].to_string();
            }
        }
        Self { artist, title: strip_junk(&t), tempo, version }
    }
}

fn translit(c: char) -> &'static str {
    match c {
        'а' => "a", 'б' => "b", 'в' => "v", 'г' => "g", 'д' => "d", 'е' | 'ё' | 'э' => "e", 'ж' => "zh", 'з' => "z",
        'и' | 'й' => "i", 'к' => "k", 'л' => "l", 'м' => "m", 'н' => "n", 'о' => "o", 'п' => "p", 'р' => "r",
        'с' => "s", 'т' => "t", 'у' => "u", 'ф' => "f", 'х' => "h", 'ц' => "c", 'ч' => "ch", 'ш' => "sh",
        'щ' => "sch", 'ы' => "y", 'ю' => "yu", 'я' => "ya", _ => "",
    }
}

fn fold(s: &str) -> String {
    let mut base = String::new();
    for c in s.to_lowercase().chars() {
        let tr = translit(c);
        if !tr.is_empty() {
            base.push_str(tr);
        } else if c.is_alphanumeric() {
            base.push(c);
        }
    }
    let base = base.replace("ph", "f").replace("ks", "x").replace(['y', 'j'], "i");
    let mut out = String::new();
    for c in base.chars() {
        if !out.ends_with(c) {
            out.push(c);
        }
    }
    out
}

fn similarity(a: &str, b: &str) -> f32 {
    let (a, b): (Vec<char>, Vec<char>) = (fold(a).chars().collect(), fold(b).chars().collect());
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut cur = vec![i; b.len() + 1];
        for j in 1..=b.len() {
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + (a[i - 1] != b[j - 1]) as usize);
        }
        prev = cur;
    }
    1.0 - prev[b.len()] as f32 / a.len().max(b.len()) as f32
}

fn matches(q: &Query, cand_artist: &str, cand_title: &str, cand_dur: f32, duration: f32) -> Option<f32> {
    let ct = cand_title.to_lowercase();
    if similarity(&strip_junk(cand_title), &q.title) < 0.8 {
        return None;
    }
    if !q.artist.is_empty() {
        let ca = fold(cand_artist);
        if similarity(&first_artist(cand_artist), &q.artist) < 0.8 && !ca.contains(&fold(&q.artist)) {
            return None;
        }
    }
    if VERSIONS.iter().any(|v| ct.contains(v) != (q.version == Some(*v))) {
        return None;
    }
    if duration <= 0.0 || cand_dur <= 0.0 || (cand_dur - duration).abs() <= 8.0 {
        return Some(1.0);
    }
    let ratio = duration / cand_dur;
    (q.tempo && !TEMPO.iter().any(|m| ct.contains(m)) && (0.6..=1.5).contains(&ratio)).then_some(ratio)
}

fn num(j: Option<&Json>) -> Option<f32> {
    match j? {
        Json::Num(n) => Some(*n as f32),
        _ => None,
    }
}

fn text_of<'a>(j: Option<&'a Json>) -> &'a str {
    match j {
        Some(Json::Str(s)) => s,
        _ => "",
    }
}

fn scaled(mut lines: Lines, k: f32) -> Lines {
    if (k - 1.0).abs() > 1e-3 {
        for l in &mut lines {
            l.t *= k;
            for w in &mut l.words {
                w.0 *= k;
            }
        }
    }
    lines
}

fn usable(lines: &Lines) -> bool {
    lines.iter().filter(|l| !l.text.trim().is_empty()).count() >= 3
}

fn from_lrclib(q: &Query, album: &str, duration: f32) -> Option<Lines> {
    let mut paths = Vec::new();
    if !q.artist.is_empty() && !q.tempo {
        paths.push(format!(
            "/api/get?artist_name={}&track_name={}&album_name={}&duration={}",
            enc(&q.artist),
            enc(&q.title),
            enc(album),
            duration.round() as i64
        ));
    }
    if !q.artist.is_empty() {
        paths.push(format!("/api/search?track_name={}&artist_name={}", enc(&q.title), enc(&q.artist)));
    }
    paths.push(format!("/api/search?q={}", enc(format!("{} {}", q.artist, q.title).trim())));
    for p in paths {
        let Some(j) = http_get("lrclib.net", &p).and_then(|b| parse_json(&b)) else {
            continue;
        };
        let items: Vec<&Json> = match &j {
            Json::Arr(a) => a.iter().collect(),
            o => vec![o],
        };
        let mut best: Option<(f32, f32, String)> = None;
        for it in items {
            let Some(Json::Str(lrc)) = it.get("syncedLyrics") else {
                continue;
            };
            let d = num(it.get("duration")).unwrap_or(0.0);
            if let Some(k) = matches(q, text_of(it.get("artistName")), text_of(it.get("trackName")), d, duration) {
                let diff = (d * k - duration).abs();
                if best.as_ref().is_none_or(|(b, _, _)| diff < *b) {
                    best = Some((diff, k, lrc.clone()));
                }
            }
        }
        if let Some((_, k, lrc)) = best {
            let lines = parse_lrc(&lrc);
            if usable(&lines) {
                return Some(scaled(lines, k));
            }
        }
    }
    None
}

fn from_netease(q: &Query, duration: f32) -> Option<Lines> {
    let hdr = [("Referer", "https://music.163.com/"), ("User-Agent", "Mozilla/5.0")];
    let path = format!("/api/cloudsearch/pc?s={}&type=1&limit=10", enc(format!("{} {}", q.artist, q.title).trim()));
    let (_, body) = https_get("music.163.com", &path, &hdr)?;
    let j = parse_json(&body)?;
    let Some(Json::Arr(songs)) = j.get("result").and_then(|r| r.get("songs")) else {
        return None;
    };
    for s in songs {
        let artist = match s.get("ar") {
            Some(Json::Arr(a)) => a.iter().map(|x| text_of(x.get("name"))).collect::<Vec<_>>().join(", "),
            _ => String::new(),
        };
        let d = num(s.get("dt")).unwrap_or(0.0) / 1000.0;
        let Some(k) = matches(q, &artist, text_of(s.get("name")), d, duration) else {
            continue;
        };
        let Some(id) = num(s.get("id")) else {
            continue;
        };
        let lp = format!("/api/song/lyric?id={}&lv=1&yv=1&tv=-1", id as u64);
        let Some(lj) = https_get("music.163.com", &lp, &hdr).and_then(|(_, b)| parse_json(&b)) else {
            continue;
        };
        let yrc = parse_yrc(text_of(lj.get("yrc").and_then(|y| y.get("lyric"))));
        let lines = if usable(&yrc) { yrc } else { parse_lrc(text_of(lj.get("lrc").and_then(|y| y.get("lyric")))) };
        if usable(&lines) {
            return Some(scaled(lines, k));
        }
    }
    None
}

fn from_lrccx(q: &Query, duration: f32) -> Option<Lines> {
    if q.tempo || q.artist.is_empty() {
        return None;
    }
    let path = format!("/lyrics?title={}&artist={}", enc(&q.title), enc(&q.artist));
    let (st, body) = https_get("api.lrc.cx", &path, &[("User-Agent", "Mozilla/5.0")])?;
    if st != 200 {
        return None;
    }
    let lines = parse_lrc(&body);
    let fits = duration <= 0.0 || lines.last().is_some_and(|l| l.t <= duration + 15.0);
    (usable(&lines) && fits).then_some(lines)
}

fn fetch(q: &Query, album: &str, duration: f32) -> Option<(Lines, &'static str)> {
    if q.title.is_empty() {
        return None;
    }
    from_lrclib(q, album, duration)
        .map(|l| (l, "lrclib"))
        .or_else(|| from_netease(q, duration).map(|l| (l, "netease")))
        .or_else(|| from_lrccx(q, duration).map(|l| (l, "lrc.cx")))
}

fn finish(mut lines: Lines) -> Lines {
    lines.sort_by(|a, b| a.t.total_cmp(&b.t));
    let mut skipped = 0;
    lines.retain(|l| {
        let low = l.text.to_lowercase();
        let credit = skipped < 8 && (CREDITS.iter().any(|c| low.contains(c)) || low.contains(" : ") || low.contains('：'));
        skipped += 1;
        !credit
    });
    if !usable(&lines) {
        return Vec::new();
    }
    for i in 0..lines.len() {
        if !lines[i].words.is_empty() || lines[i].text.trim().is_empty() {
            continue;
        }
        let t = lines[i].t;
        let next = lines.get(i + 1).map_or(t + 4.0, |l| l.t);
        let span = ((next - t) * 0.85).max(0.1);
        let chars: Vec<char> = lines[i].text.chars().collect();
        let mut words = Vec::new();
        let mut start = None;
        for (ci, c) in chars.iter().enumerate().chain(std::iter::once((chars.len(), &' '))) {
            match (c.is_whitespace(), start) {
                (false, None) => start = Some(ci),
                (true, Some(s)) => {
                    let syl = chars[s..ci].iter().filter(|c| "аеёиоуыэюяaeiouy".contains(c.to_lowercase().next().unwrap_or(' '))).count().max(1);
                    words.push((syl, ci));
                    start = None;
                }
                _ => {}
            }
        }
        let total: usize = words.iter().map(|w| w.0).sum::<usize>().max(1);
        let per = (span / total as f32).min(0.3);
        let mut acc = 0;
        lines[i].words = words
            .into_iter()
            .map(|(syl, end)| {
                let w = (t + acc as f32 * per, end);
                acc += syl;
                w
            })
            .collect();
    }
    lines
}

fn stamp(t: f32) -> String {
    let t = t.max(0.0);
    format!("{:02}:{:05.2}", (t / 60.0) as u32, t % 60.0)
}

fn to_lrc(lines: &Lines) -> String {
    let mut out = String::new();
    for l in lines {
        out.push_str(&format!("[{}]", stamp(l.t)));
        let chars: Vec<char> = l.text.chars().collect();
        let mut from = 0;
        for (ws, end) in &l.words {
            let begin = chars[from..*end].iter().position(|c| !c.is_whitespace()).map_or(*end, |p| from + p);
            out.extend(chars[from..begin].iter());
            out.push_str(&format!("<{}>", stamp(*ws)));
            out.extend(chars[begin..*end].iter());
            from = *end;
        }
        out.extend(chars[from..].iter());
        out.push('\n');
    }
    out
}

fn parse_time(tag: &str) -> Option<f32> {
    let (m, s) = tag.split_once(':')?;
    Some(m.trim().parse::<f32>().ok()? * 60.0 + s.trim().parse::<f32>().ok()?)
}

pub fn parse_lrc(text: &str) -> Lines {
    let mut out = Vec::new();
    for raw in text.lines() {
        let mut rest = raw.trim();
        let mut stamps = Vec::new();
        while let Some(r) = rest.strip_prefix('[') {
            let Some(end) = r.find(']') else {
                break;
            };
            if let Some(t) = parse_time(&r[..end]) {
                stamps.push(t);
            }
            rest = &r[end + 1..];
        }
        if stamps.is_empty() {
            continue;
        }
        let mut textv = String::new();
        let mut words = Vec::new();
        let mut s = rest;
        while !s.is_empty() {
            if let Some(r) = s.strip_prefix('<') {
                if let Some(end) = r.find('>') {
                    if let Some(t) = parse_time(&r[..end]) {
                        if let Some(last) = words.last_mut() {
                            let (_, e): &mut (f32, usize) = last;
                            *e = textv.trim_end().chars().count();
                        }
                        words.push((t, 0));
                        s = &r[end + 1..];
                        continue;
                    }
                }
            }
            let c = s.chars().next().unwrap();
            textv.push(c);
            s = &s[c.len_utf8()..];
        }
        if let Some(last) = words.last_mut() {
            last.1 = textv.trim_end().chars().count();
        }
        let lead = textv.chars().take_while(|c| c.is_whitespace()).count();
        let text = textv.trim().to_string();
        for w in &mut words {
            w.1 = w.1.saturating_sub(lead);
        }
        for t in stamps {
            out.push(Line { t, text: text.clone(), words: words.clone() });
        }
    }
    out.sort_by(|a, b| a.t.total_cmp(&b.t));
    out
}

pub fn parse_yrc(text: &str) -> Lines {
    let mut out = Vec::new();
    for raw in text.lines() {
        let Some(r) = raw.trim().strip_prefix('[') else {
            continue;
        };
        let Some(end) = r.find(']') else {
            continue;
        };
        let Some(start) = r[..end].split(',').next().and_then(|v| v.parse::<f32>().ok()) else {
            continue;
        };
        let mut s = &r[end + 1..];
        let mut text = String::new();
        let mut words = Vec::new();
        while let Some(r2) = s.strip_prefix('(') {
            let Some(e) = r2.find(')') else {
                break;
            };
            let ws = r2[..e].split(',').next().and_then(|v| v.parse::<f32>().ok()).unwrap_or(start);
            let rest = &r2[e + 1..];
            let wend = rest.find('(').unwrap_or(rest.len());
            text.push_str(&rest[..wend]);
            words.push((ws / 1000.0, text.trim_end().chars().count()));
            s = &rest[wend..];
        }
        if !text.trim().is_empty() {
            out.push(Line { t: start / 1000.0, text: text.trim().to_string(), words });
        }
    }
    out
}

pub fn enc(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

fn http_get(host: &str, path: &str) -> Option<String> {
    match https_get(host, path, &[]) {
        Some((200, body)) => Some(body),
        _ => None,
    }
}

pub fn https_get(host: &str, path: &str, headers: &[(&str, &str)]) -> Option<(u32, String)> {
    unsafe {
        let agent = to_wide("ttywall/0.1");
        let session = WinHttpOpen(agent.as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, std::ptr::null(), std::ptr::null(), 0);
        if session.is_null() {
            return None;
        }
        WinHttpSetTimeouts(session, 4000, 4000, 4000, 6000);
        let host = to_wide(host);
        let conn = WinHttpConnect(session, host.as_ptr(), 443, 0);
        let verb = to_wide("GET");
        let obj = to_wide(path);
        let req = if conn.is_null() {
            std::ptr::null_mut()
        } else {
            WinHttpOpenRequest(conn, verb.as_ptr(), obj.as_ptr(), std::ptr::null(), std::ptr::null(), std::ptr::null(), WINHTTP_FLAG_SECURE)
        };
        let mut body = Vec::new();
        let mut status: u32 = 0;
        let mut ok = false;
        if !req.is_null()
            && {
                let hdr: String = headers.iter().map(|(k, v)| format!("{}: {}\r\n", k, v)).collect();
                let hw: Vec<u16> = hdr.encode_utf16().collect();
                let (hp, hl) = if hw.is_empty() { (std::ptr::null(), 0) } else { (hw.as_ptr(), hw.len() as u32) };
                WinHttpSendRequest(req, hp, hl, std::ptr::null(), 0, 0, 0) != 0
            }
            && WinHttpReceiveResponse(req, std::ptr::null_mut()) != 0
        {
            let mut len = 4u32;
            WinHttpQueryHeaders(
                req,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                std::ptr::null(),
                (&mut status as *mut u32).cast(),
                &mut len,
                std::ptr::null_mut(),
            );
            {
                let mut chunk = vec![0u8; 16384];
                loop {
                    let mut read = 0u32;
                    if WinHttpReadData(req, chunk.as_mut_ptr().cast(), chunk.len() as u32, &mut read) == 0 || read == 0 {
                        break;
                    }
                    body.extend_from_slice(&chunk[..read as usize]);
                    if body.len() > 4 << 20 {
                        break;
                    }
                }
                ok = true;
            }
        }
        for h in [req, conn, session] {
            if !h.is_null() {
                WinHttpCloseHandle(h);
            }
        }
        ok.then(|| (status, String::from_utf8_lossy(&body).into_owned()))
    }
}

#[derive(Debug)]
pub enum Json {
    Null,
    Bool,
    Num(f64),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

impl Json {
    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Obj(kv) => kv.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
}

pub fn parse_json(s: &str) -> Option<Json> {
    let mut p = s.char_indices().peekable();
    let v = value(s, &mut p)?;
    Some(v)
}

type It<'a> = std::iter::Peekable<std::str::CharIndices<'a>>;

fn ws(p: &mut It) {
    while p.peek().is_some_and(|(_, c)| c.is_whitespace()) {
        p.next();
    }
}

fn value(s: &str, p: &mut It) -> Option<Json> {
    ws(p);
    let &(i, c) = p.peek()?;
    match c {
        '{' => {
            p.next();
            let mut kv = Vec::new();
            loop {
                ws(p);
                if p.peek()?.1 == '}' {
                    p.next();
                    return Some(Json::Obj(kv));
                }
                let Json::Str(k) = value(s, p)? else {
                    return None;
                };
                ws(p);
                if p.next()?.1 != ':' {
                    return None;
                }
                kv.push((k, value(s, p)?));
                ws(p);
                match p.next()?.1 {
                    ',' => continue,
                    '}' => return Some(Json::Obj(kv)),
                    _ => return None,
                }
            }
        }
        '[' => {
            p.next();
            let mut a = Vec::new();
            loop {
                ws(p);
                if p.peek()?.1 == ']' {
                    p.next();
                    return Some(Json::Arr(a));
                }
                a.push(value(s, p)?);
                ws(p);
                match p.next()?.1 {
                    ',' => continue,
                    ']' => return Some(Json::Arr(a)),
                    _ => return None,
                }
            }
        }
        '"' => {
            p.next();
            let mut out = String::new();
            loop {
                let (_, c) = p.next()?;
                match c {
                    '"' => return Some(Json::Str(out)),
                    '\\' => match p.next()?.1 {
                        'n' => out.push('\n'),
                        't' => out.push('\t'),
                        'r' => out.push('\r'),
                        'b' | 'f' => {}
                        'u' => {
                            let hex: String = (0..4).filter_map(|_| p.next().map(|x| x.1)).collect();
                            let mut code = u32::from_str_radix(&hex, 16).ok()?;
                            if (0xD800..0xDC00).contains(&code) {
                                let (_, a) = p.next()?;
                                let (_, b) = p.next()?;
                                if a == '\\' && b == 'u' {
                                    let lo: String = (0..4).filter_map(|_| p.next().map(|x| x.1)).collect();
                                    let lo = u32::from_str_radix(&lo, 16).ok()?;
                                    code = 0x10000 + ((code - 0xD800) << 10) + (lo - 0xDC00);
                                }
                            }
                            out.push(char::from_u32(code).unwrap_or('\u{FFFD}'));
                        }
                        other => out.push(other),
                    },
                    c => out.push(c),
                }
            }
        }
        't' | 'f' | 'n' => {
            let word: String = std::iter::from_fn(|| p.next_if(|(_, c)| c.is_ascii_alphabetic()).map(|x| x.1)).collect();
            Some(if word == "null" { Json::Null } else { Json::Bool })
        }
        _ => {
            let mut end = i;
            while let Some(&(j, c)) = p.peek() {
                if c.is_ascii_digit() || "+-.eE".contains(c) {
                    end = j + c.len_utf8();
                    p.next();
                } else {
                    break;
                }
            }
            s[i..end].parse().ok().map(Json::Num)
        }
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_lrc_enhanced_and_yrc() {
        let lines = parse_lrc("[00:01.50] Привет \"мир\"\n[ar:x]\n[01:02.25][00:02.00] двойной\n[00:05.00]<00:05.00>раз <00:05.40>два");
        assert_eq!(lines.len(), 4);
        assert_eq!(lines[0].text, "Привет \"мир\"");
        assert_eq!(lines[1].t, 2.0);
        assert_eq!(lines[2].words, vec![(5.0, 3), (5.4, 7)]);
        let y = parse_yrc("{\"t\":0}\n[1000,2000](1000,300,0)Hello (1300,400,0)world");
        assert_eq!(y, vec![Line { t: 1.0, text: "Hello world".into(), words: vec![(1.0, 5), (1.3, 11)] }]);
        let round = parse_lrc(&to_lrc(&lines));
        assert_eq!(round[2].words, lines[2].words);
    }

    #[test]
    fn query_cleanup_and_matching() {
        let q = Query::new("3g0th2002", "omnitrix swag (Slowed) [Official Video] 🔥");
        assert!(q.tempo);
        assert_eq!(q.title, "omnitrix swag");
        assert_eq!(matches(&q, "3g0th2002", "omnitrix swag", 138.0, 157.0).map(|k| (k * 100.0).round()), Some(114.0));
        let q = Query::new("Some Channel - Topic", "Scally Milano - Похуй ft. X");
        assert_eq!((q.artist.as_str(), q.title.as_str()), ("Scally Milano", "Похуй"));
        assert!(matches(&q, "Scally Milano, 3g0th2002", "Похуй", 102.0, 101.0).is_some());
        assert!(matches(&q, "Scally Milano", "Похуй (Remix)", 102.0, 101.0).is_none());
        assert!(matches(&q, "Scally Milano", "Похуй", 160.0, 101.0).is_none());
        assert!(similarity("Похуй", "pohui") >= 0.8);
        assert_eq!(enc("a b/ё"), "a%20b%2F%D1%91");
    }

    #[test]
    fn finish_strips_credits_and_estimates_words() {
        let raw = parse_lrc("[00:00.00]作词 : кто-то\n[00:01.00]один два\n[00:03.00]три\n[00:05.00]четыре пять");
        let l = finish(raw);
        assert_eq!(l.len(), 3);
        assert_eq!(l[0].words.len(), 2);
        assert_eq!(l[0].words[1].1, 8);
        assert!(l[0].words[1].0 > 1.0 && l[0].words[1].0 < 2.0);
    }

    #[test]
    fn subword_sung_progress_interpolates_smoothly() {
        let line = Line { t: 1.0, text: "Hello world".into(), words: vec![(1.0, 5), (2.0, 11)] };
        assert!((line_sung_chars(&line, Some(3.0), 0.9)).abs() < 1e-4);
        let mid1 = line_sung_chars(&line, Some(3.0), 1.5);
        assert!((mid1 - 2.5).abs() < 1e-4, "mid1={}", mid1);
        let mid2 = line_sung_chars(&line, Some(3.0), 2.45);
        assert!(mid2 > 5.0 && mid2 < 11.0, "mid2={}", mid2);
    }
}


