use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, Thread};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Dwm::DwmFlush;
use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

pub const WM_APP_VSYNC: u32 = WM_APP + 21;

pub struct Vsync {
    active: Arc<AtomicBool>,
    pending: Arc<AtomicBool>,
    thread: Thread,
}

impl Vsync {
    pub fn start(hwnd: HWND) -> Self {
        let active = Arc::new(AtomicBool::new(false));
        let pending = Arc::new(AtomicBool::new(false));
        let (a, p) = (Arc::clone(&active), Arc::clone(&pending));
        let handle = thread::spawn(move || {
            let mut last_post = Instant::now();
            loop {
                if !a.load(Ordering::Acquire) {
                    p.store(false, Ordering::Release);
                    thread::park();
                    continue;
                }
                let start = Instant::now();
                let ok = unsafe { DwmFlush() } >= 0;
                if !ok || start.elapsed() < Duration::from_micros(500) {
                    thread::sleep(Duration::from_millis(4));
                }
                if p.load(Ordering::Acquire) && last_post.elapsed() > Duration::from_millis(120) {
                    p.store(false, Ordering::Release);
                }
                if a.load(Ordering::Acquire) && !p.swap(true, Ordering::AcqRel) {
                    last_post = Instant::now();
                    if unsafe { PostMessageW(hwnd, WM_APP_VSYNC, 0, 0) } == 0 {
                        p.store(false, Ordering::Release);
                    }
                }
            }
        });
        Self { active, pending, thread: handle.thread().clone() }
    }

    pub fn set_active(&self, on: bool) {
        if !on {
            self.pending.store(false, Ordering::Release);
        }
        if self.active.swap(on, Ordering::AcqRel) != on && on {
            self.pending.store(false, Ordering::Release);
            self.thread.unpark();
        }
    }

    pub fn ack(&self) {
        self.pending.store(false, Ordering::Release);
    }
}
