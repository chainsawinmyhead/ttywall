# ttywall

Lightweight CPU-only Win32/GDI live terminal wallpaper engine for Windows. Renders built-in ASCII/ANSI animations and custom `.bat` scripts directly onto the desktop (`WorkerW`), with an interactive Dynamic Island overlay for Windows SMTC media playback and live karaoke-synced lyrics.

## Features

- **Minimal CPU & RAM footprint** — zero WebView, Chromium, or GPU overhead; static-CRT standalone `.exe`.
- **Built-in & Custom Wallpapers** — 10+ native procedural presets (`snow`, `matrix`, `galaxy`, `earth`, `sysmon`, `wave`, `clock`, `radar`, `cube`, `pipes`, `donut`, `aurora`, `stars`, `rain`, `lofi_rain_room`, `canal_breeze`) plus drag-and-drop `.bat` script support.
- **Display Modes & Multi-Monitor** — `CMD Window` (themed terminal frame) or `Fullscreen`, with independent, mirrored (`Copy`), or off modes for a second monitor.
- **Dynamic Island & Synced Lyrics** — pill or notch Dynamic Island with real-time WASAPI audio spectrum (`EQ`), `Track`, `Lyrics`, or `Combo` modes, optional bass scaling, and auto-hide on pause.
- **Smart Sleep Protection** — automatically pauses background rendering while fullscreen apps/games or maximized windows cover the desktop.
- **Taskbar & Color Customization** — configurable ink, background, desktop backdrop, lyric glow, and taskbar styling (`RU` / `EN` UI).

## Download

Grab the latest standalone `ttywall.exe` from [Releases](https://github.com/chainsawinmyhead/ttywall/releases).

## Build from Source

Requirements: Windows 10/11, [Rust](https://rustup.rs) (`stable-msvc`), and Visual Studio C++ Build Tools.

```bat
build.bat
```

Or using Cargo directly:

```powershell
cargo build --release
```
