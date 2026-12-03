use std::collections::HashSet;
use std::mem::{size_of, zeroed};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ,
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
};
use windows_sys::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateIconIndirect, HICON, ICONINFO, IDI_APPLICATION, LoadIconW, SW_SHOWNORMAL,
};

use crate::config::Lang;
use crate::logger;

const EMBEDDED_PRESETS: &[(&str, &[u8])] = &[
    ("flower.bat", include_bytes!("../wallpapers/flower.bat")),
    ("canal_breeze.bat", include_bytes!("../wallpapers/canal_breeze.bat")),
    ("lofi_rain_room.bat", include_bytes!("../wallpapers/lofi_rain_room.bat")),
];

const OBSOLETE_PRESETS: &[&str] = &[
    "retro_crt.bat",
    "night_city.bat",
    "sakura_fuji.bat",
    "rainy_fog_city.bat",
    "flower_meadow.bat",
];

const RUN_SUBKEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN_VALUE_NAME: &str = "ttywall";

pub fn friendly_script_label(file_name: &str, lang: Lang) -> String {
    match (file_name.to_ascii_lowercase().as_str(), lang) {
        ("canal_breeze.bat", Lang::Ru) => "Уютный канал и ива (canal_breeze.bat)".to_string(),
        ("canal_breeze.bat", Lang::En) => "Cozy Canal & Willow (canal_breeze.bat)".to_string(),
        ("lofi_rain_room.bat", Lang::Ru) => "Лофай-комната в дождь (lofi_rain_room.bat)".to_string(),
        ("lofi_rain_room.bat", Lang::En) => "Lofi Rain Room (lofi_rain_room.bat)".to_string(),
        ("flower.bat", Lang::Ru) => "3D Роза (flower.bat)".to_string(),
        ("flower.bat", Lang::En) => "3D Rose (flower.bat)".to_string(),
        _ => file_name.to_string(),
    }
}

pub fn init_wallpapers_dir() -> PathBuf {
    let dir = logger::app_data_dir().join("wallpapers");
    let _ = std::fs::create_dir_all(&dir);

    for &old_name in OBSOLETE_PRESETS {
        let old_path = dir.join(old_name);
        if old_path.exists() {
            let _ = std::fs::remove_file(&old_path);
        }
    }

    for &(file_name, bytes) in EMBEDDED_PRESETS {
        let dest = dir.join(file_name);
        let needs_write = std::fs::read(&dest).ok().as_deref() != Some(bytes);
        if needs_write {
            if let Err(e) = std::fs::write(&dest, bytes) {
                logger::error(&format!("Failed to extract embedded {}: {}", file_name, e));
            } else {
                logger::info(&format!(
                    "Extracted embedded {} to {}",
                    file_name,
                    dest.display()
                ));
            }
        }
    }
    dir
}

pub fn scan_bat_scripts(app_wallpapers_dir: &Path) -> Vec<PathBuf> {
    let mut list = Vec::new();
    let mut seen_names: HashSet<String> = HashSet::new();

    let mut search_dirs = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            let local_dir = parent.join("wallpapers");
            if local_dir != app_wallpapers_dir && local_dir.is_dir() {
                search_dirs.push(local_dir);
            }
        }
    }
    search_dirs.push(app_wallpapers_dir.to_path_buf());

    for dir in search_dirs {
        if let Ok(entries) = std::fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_file() {
                    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
                        if ext.eq_ignore_ascii_case("bat") || crate::media::is_media_file(&path) {
                            let key = path
                                .file_name()
                                .map(|s| s.to_string_lossy().to_lowercase())
                                .unwrap_or_default();
                            if seen_names.insert(key) {
                                list.push(path);
                            }
                        }
                    }
                }
            }
        }
    }

    list.sort_by(|a, b| {
        let na = a.file_name().map(|s| s.to_string_lossy().to_lowercase());
        let nb = b.file_name().map(|s| s.to_string_lossy().to_lowercase());
        na.cmp(&nb)
    });
    list
}

pub fn pick_and_import_wallpaper(hwnd: HWND, wallpapers_dir: &Path, lang: Lang) -> Option<PathBuf> {
    let filter = to_wide("Images, GIF, MP4 & Scripts (*.png;*.jpg;*.gif;*.mp4;*.webm;*.bat)\0*.png;*.jpg;*.jpeg;*.gif;*.bmp;*.webp;*.tif;*.tiff;*.mp4;*.m4v;*.mov;*.mkv;*.webm;*.wmv;*.avi;*.bat\0All files (*.*)\0*.*\0");
    let title = to_wide(match lang {
        Lang::Ru => "Выберите картинку, GIF, MP4 или .bat обои",
        Lang::En => "Select image, GIF, MP4 or .bat wallpaper",
    });
    let mut file_buf = vec![0u16; 4096];

    unsafe {
        let mut ofn: OPENFILENAMEW = zeroed();
        ofn.lStructSize = size_of::<OPENFILENAMEW>() as u32;
        ofn.hwndOwner = hwnd;
        ofn.lpstrFilter = filter.as_ptr();
        ofn.lpstrFile = file_buf.as_mut_ptr();
        ofn.nMaxFile = file_buf.len() as u32;
        ofn.lpstrTitle = title.as_ptr();
        ofn.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;

        if GetOpenFileNameW(&mut ofn) == 0 {
            return None;
        }
    }

    let len = file_buf.iter().position(|&c| c == 0).unwrap_or(file_buf.len());
    let chosen = PathBuf::from(String::from_utf16_lossy(&file_buf[..len]));
    let file_name = chosen.file_name()?;
    let dest = wallpapers_dir.join(file_name);

    if chosen != dest {
        if let Err(e) = std::fs::copy(&chosen, &dest) {
            logger::error(&format!(
                "Failed to import '{}' -> '{}': {}",
                chosen.display(),
                dest.display(),
                e
            ));
            return Some(chosen);
        }
        logger::info(&format!(
            "Imported '{}' into '{}'",
            chosen.display(),
            dest.display()
        ));
    }
    Some(dest)
}

pub fn is_autostart_enabled() -> bool {
    let subkey = to_wide(RUN_SUBKEY);
    let val_name = to_wide(RUN_VALUE_NAME);
    unsafe {
        let mut hkey: HKEY = 0;
        if RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_QUERY_VALUE, &mut hkey) != 0 {
            return false;
        }
        let mut cb_data: u32 = 0;
        let res = RegQueryValueExW(
            hkey,
            val_name.as_ptr(),
            null(),
            null_mut(),
            null_mut(),
            &mut cb_data,
        );
        RegCloseKey(hkey);
        res == 0 && cb_data > 2
    }
}

pub fn set_autostart_enabled(enable: bool) {
    let subkey = to_wide(RUN_SUBKEY);
    let val_name = to_wide(RUN_VALUE_NAME);
    unsafe {
        let mut hkey: HKEY = 0;
        let mut disp: u32 = 0;
        if RegCreateKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            null_mut(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            null(),
            &mut hkey,
            &mut disp,
        ) != 0
        {
            logger::error("Failed to open HKCU Run registry key");
            return;
        }

        if enable {
            if let Ok(exe) = std::env::current_exe() {
                let cmd = format!("\"{}\"", exe.display());
                let wide = to_wide(&cmd);
                let byte_len = (wide.len() * 2) as u32;
                let res = RegSetValueExW(
                    hkey,
                    val_name.as_ptr(),
                    0,
                    REG_SZ,
                    wide.as_ptr().cast::<u8>(),
                    byte_len,
                );
                if res == 0 {
                    logger::info(&format!("Enabled Windows autostart: {}", cmd));
                } else {
                    logger::error(&format!("RegSetValueExW failed: {}", res));
                }
            }
        } else {
            let _ = RegDeleteValueW(hkey, val_name.as_ptr());
            logger::info("Disabled Windows autostart");
        }
        RegCloseKey(hkey);
    }
}

pub fn shell_open_path(hwnd: HWND, path: &Path) {
    let op = to_wide("open");
    let target = to_wide(&path.to_string_lossy());
    unsafe {
        ShellExecuteW(hwnd, op.as_ptr(), target.as_ptr(), null(), null(), SW_SHOWNORMAL);
    }
}

pub fn shell_open_url(hwnd: HWND, url: &str) {
    if !crate::updates::is_http_url(url) {
        return;
    }
    let op = to_wide("open");
    let target = to_wide(url);
    unsafe {
        ShellExecuteW(hwnd, op.as_ptr(), target.as_ptr(), null(), null(), SW_SHOWNORMAL);
    }
}

pub fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn create_terminal_icon(size: i32) -> (HICON, bool) {
    create_terminal_icon_state(size, false)
}

pub fn create_terminal_icon_state(size: i32, paused: bool) -> (HICON, bool) {
    let sz = size.max(16);
    let mut pixels = vec![0u32; (sz * sz) as usize];
    let k = sz as f32 / 16.0;
    let seg = |x: f32, y: f32, a: (f32, f32), b: (f32, f32)| -> f32 {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let t = (((x - a.0) * dx + (y - a.1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
        (x - a.0 - dx * t).hypot(y - a.1 - dy * t)
    };
    let p = |x: f32, y: f32| (x * k, y * k);
    let chevron = [(p(4.0, 5.0), p(7.0, 8.0)), (p(7.0, 8.0), p(4.0, 11.0))];
    let under = (p(8.5, 11.0), p(12.0, 11.0));
    let half = 0.75 * k;
    let (c, r) = (sz as f32 * 0.5, 3.5 * k);
    let accent = if paused {
        (116.0, 119.0, 128.0)
    } else {
        (232.0, 233.0, 236.0)
    };
    for y in 0..sz {
        for x in 0..sz {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let qx = (fx - c).abs() - (c - r);
            let qy = (fy - c).abs() - (c - r);
            let d = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r;
            let alpha = (0.5 - d).clamp(0.0, 1.0);
            if alpha <= 0.0 {
                continue;
            }
            let mut col = [22.0f32, 23.0, 27.0];
            let ch = chevron.iter().map(|(a, b)| seg(fx, fy, *a, *b)).fold(f32::MAX, f32::min);
            let cov_ch = (half + 0.5 - ch).clamp(0.0, 1.0);
            let cov_un = (half + 0.5 - seg(fx, fy, under.0, under.1)).clamp(0.0, 1.0);
            for (i, (ink, acc)) in [(232.0, accent.0), (233.0, accent.1), (236.0, accent.2)]
                .into_iter()
                .enumerate()
            {
                col[i] += (ink - col[i]) * cov_ch;
                col[i] += (acc - col[i]) * cov_un;
            }
            let a = (alpha * 255.0).round() as u32;
            pixels[(y * sz + x) as usize] = (a << 24) | ((col[0] as u32) << 16) | ((col[1] as u32) << 8) | col[2] as u32;
        }
    }

    let mask_bytes
 = (((sz + 15) / 16) * 2 * sz) as usize;
    let mask = vec![0u8; mask_bytes];
    unsafe {
        let hbm_color = CreateBitmap(sz, sz, 1, 32, pixels.as_ptr().cast());
        let hbm_mask = CreateBitmap(sz, sz, 1, 1, mask.as_ptr().cast());
        if hbm_color != 0 && hbm_mask != 0 {
            let info = ICONINFO {
                fIcon: 1,
                xHotspot: 0,
                yHotspot: 0,
                hbmMask: hbm_mask,
                hbmColor: hbm_color,
            };
            let icon = CreateIconIndirect(&info);
            DeleteObject(hbm_color);
            DeleteObject(hbm_mask);
            if icon != 0 {
                return (icon, true);
            }
        } else {
            if hbm_color != 0 {
                DeleteObject(hbm_color);
            }
            if hbm_mask != 0 {
                DeleteObject(hbm_mask);
            }
        }
        (LoadIconW(0, IDI_APPLICATION), false)
    }
}
