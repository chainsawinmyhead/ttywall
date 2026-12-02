use std::fmt::Write as _;

use crate::config::Lang;
use crate::terminal::TerminalBuffer;

const LOGO: &[&str] = &[
    "████████╗████████╗██╗   ██╗██╗    ██╗ █████╗ ██╗     ██╗     ",
    "╚══██╔══╝╚══██╔══╝╚██╗ ██╔╝██║    ██║██╔══██╗██║     ██║     ",
    "   ██║      ██║    ╚████╔╝ ██║ █╗ ██║███████║██║     ██║     ",
    "   ██║      ██║     ╚██╔╝  ██║███╗██║██╔══██║██║     ██║     ",
    "   ██║      ██║      ██║   ╚███╔███╔╝██║  ██║███████╗███████╗",
    "   ╚═╝      ╚═╝      ╚═╝    ╚══╝╚══╝ ╚═╝  ╚═╝╚══════╝╚══════╝",
];

pub const WELCOME_DURATION_SECS: f64 = 2.8;

pub fn render_welcome_frame(buf: &mut TerminalBuffer, elapsed: f64, lang: Lang) {
    let cols = buf.cols;
    let rows = buf.rows;
    let progress = (elapsed / WELCOME_DURATION_SECS).clamp(0.0, 1.0);

    let mut vt = String::with_capacity(4096);
    vt.push_str("\x1b[2J\x1b[H");

    let top_pad = rows.saturating_sub(20) / 2;

    // Animated gradient ASCII logo
    let logo_w = 61usize;
    let logo_left = cols.saturating_sub(logo_w) / 2;
    for (li, line) in LOGO.iter().enumerate() {
        let r_row = top_pad + li + 1;
        if r_row > rows {
            break;
        }
        let wave = ((elapsed * 3.2 - li as f64 * 0.35).sin() * 0.5 + 0.5).clamp(0.0, 1.0);
        let red = (210.0 + 45.0 * wave) as u8;
        let grn = (85.0 + 95.0 * (1.0 - wave)) as u8;
        let blu = (145.0 + 95.0 * wave) as u8;
        let _ = write!(
            vt,
            "\x1b[{};{}H\x1b[38;2;{};{};{}m{}",
            r_row,
            logo_left + 1,
            red,
            grn,
            blu,
            line
        );
    }

    let sub = "ANIMATED CPU TERMINAL WALLPAPER ENGINE  //  WIN32 GDI + CONPTY";
    let sub_row = top_pad + 8;
    let sub_left = cols.saturating_sub(sub.len()) / 2;
    if sub_row <= rows {
        let _ = write!(
            vt,
            "\x1b[{};{}H\x1b[38;2;140;180;235m{}",
            sub_row,
            sub_left + 1,
            sub
        );
    }

    // Boot checklist lines revealed sequentially
    let steps = match lang {
        Lang::Ru => [
            (0.05, "Инициализация CPU Win32 GDI рендерера (0% GPU)"),
            (0.24, "Подключение к слою обоев Windows (Progman / WorkerW)"),
            (0.45, "Сканирование мониторов и встроенных .bat-анимаций"),
            (0.68, "Привязка панели управления к Панели задач"),
        ],
        Lang::En => [
            (0.05, "Initializing CPU Win32 GDI renderer (0% GPU)"),
            (0.24, "Attaching to Windows wallpaper layer (Progman / WorkerW)"),
            (0.45, "Scanning monitors and built-in .bat animations"),
            (0.68, "Pinning control panel to the Taskbar"),
        ],
    };

    let list_left = cols.saturating_sub(58) / 2;
    for (idx, &(thresh, text)) in steps.iter().enumerate() {
        let row = top_pad + 10 + idx;
        if row > rows {
            break;
        }
        if progress >= thresh {
            let done = progress >= thresh + 0.14;
            if done {
                let _ = write!(
                    vt,
                    "\x1b[{};{}H\x1b[38;2;104;232;148m[ OK ]\x1b[38;2;220;224;234m {}",
                    row,
                    list_left + 1,
                    text
                );
            } else {
                let spin = ['|', '/', '-', '\\'][((elapsed * 12.0) as usize) % 4];
                let _ = write!(
                    vt,
                    "\x1b[{};{}H\x1b[38;2;250;204;110m[ {}  ]\x1b[38;2;220;224;234m {}",
                    row,
                    list_left + 1,
                    spin,
                    text
                );
            }
        }
    }

    // Smooth progress bar
    let bar_w = 46usize.min(cols.saturating_sub(12));
    let bar_left = cols.saturating_sub(bar_w + 8) / 2;
    let bar_row = top_pad + 16;
    if bar_row <= rows && bar_w >= 10 {
        let filled = ((progress * bar_w as f64).round() as usize).min(bar_w);
        let pct = (progress * 100.0).round() as usize;
        let _ = write!(vt, "\x1b[{};{}H\x1b[38;2;96;104;128m[", bar_row, bar_left + 1);
        for i in 0..bar_w {
            if i < filled {
                let t = i as f64 / bar_w.max(1) as f64;
                let r = (232.0 - 90.0 * t) as u8;
                let g = (88.0 + 130.0 * t) as u8;
                let b = (146.0 + 95.0 * t) as u8;
                let _ = write!(vt, "\x1b[38;2;{};{};{}m█", r, g, b);
            } else {
                vt.push_str("\x1b[38;2;46;50;64m░");
            }
        }
        let _ = write!(
            vt,
            "\x1b[38;2;96;104;128m] \x1b[38;2;235;240;248m{:>3}%",
            pct
        );
    }

    let hint = match (lang, progress > 0.78) {
        (Lang::Ru, true) => "Запуск выбранных обоев...",
        (Lang::Ru, false) => "Подготовка рабочего пространства...",
        (Lang::En, true) => "Launching selected wallpaper...",
        (Lang::En, false) => "Preparing workspace...",
    };
    let hint_row = top_pad + 18;
    let hint_left = cols.saturating_sub(hint.chars().count()) / 2;
    if hint_row <= rows {
        let _ = write!(
            vt,
            "\x1b[{};{}H\x1b[38;2;168;176;196m{}",
            hint_row,
            hint_left + 1,
            hint
        );
    }

    vt.push_str("\x1b[0m");
    let _ = buf.feed(vt.as_bytes());
}
