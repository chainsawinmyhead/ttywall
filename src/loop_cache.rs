use std::collections::HashMap;
use std::mem::size_of;
use std::path::Path;
use std::time::Instant;

use crate::terminal::{Cell, DEFAULT_BG, TerminalBuffer};

const MAX_CACHE_BYTES: usize = 64 * 1024 * 1024;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LoopState {
    Disabled,
    Recording,
    Playing,
}

#[derive(Clone, Copy)]
pub struct LoopDelta {
    pub idx: u32,
    pub cell: u32,
}

pub struct LoopFrame {
    pub elapsed_ms: u32,
    pub deltas: Box<[LoopDelta]>,
}

pub struct RamLoopCache {
    pub state: LoopState,
    pub cols: usize,
    pub rows: usize,
    pub fps: u32,
    pub frames: Vec<LoopFrame>,
    pub base_cells: Vec<Cell>,
    pub palette: Vec<Cell>,
    palette_ids: HashMap<Cell, u32>,
    pub loop_duration_ms: u32,
    pub playback_idx: usize,
    playback_elapsed_ms: u32,

    last_snapshot: Vec<Cell>,
    last_tick_at: Option<Instant>,
    active_elapsed_ms: u32,
    target_duration_ms: u32,
    is_flower: bool,
    peak_non_blank: usize,
    total_bytes: usize,
}

fn loop_spec(path: &Path) -> Option<(u32, bool)> {
    let name = path.file_name()?.to_str()?.to_ascii_lowercase();
    match name.as_str() {
        "flower.bat" => Some((10_400, true)),
        "canal_breeze.bat" => Some((12_000, false)),
        "lofi_rain_room.bat" => Some((12_000, false)),
        _ => None,
    }
}

impl RamLoopCache {
    pub fn new() -> Self {
        Self {
            state: LoopState::Disabled,
            cols: 0,
            rows: 0,
            fps: 30,
            frames: Vec::new(),
            base_cells: Vec::new(),
            palette: Vec::new(),
            palette_ids: HashMap::new(),
            loop_duration_ms: 0,
            playback_idx: 0,
            playback_elapsed_ms: 0,
            last_snapshot: Vec::new(),
            last_tick_at: None,
            active_elapsed_ms: 0,
            target_duration_ms: 0,
            is_flower: false,
            peak_non_blank: 0,
            total_bytes: 0,
        }
    }

    pub fn disable(&mut self) {
        self.state = LoopState::Disabled;
        self.frames = Vec::new();
        self.base_cells = Vec::new();
        self.last_snapshot = Vec::new();
        self.palette = Vec::new();
        self.palette_ids = HashMap::new();
        self.last_tick_at = None;
        self.total_bytes = 0;
    }

    pub fn reset_for_script(&mut self, path: &Path, cols: usize, rows: usize, fps: u32) {
        self.disable();
        let Some((dur_ms, is_flower)) = loop_spec(path) else {
            return;
        };
        self.state = LoopState::Recording;
        self.cols = cols;
        self.rows = rows;
        self.fps = fps;
        self.target_duration_ms = dur_ms;
        self.is_flower = is_flower;
        self.active_elapsed_ms = 0;
        self.peak_non_blank = 0;
        self.loop_duration_ms = 0;
        self.playback_idx = 0;
        self.playback_elapsed_ms = 0;
    }

    pub fn set_paused(&mut self, paused: bool) {
        if self.state == LoopState::Disabled {
            return;
        }
        if paused {
            self.last_tick_at = None;
        } else if self.last_tick_at.is_none()
            && (self.state == LoopState::Playing || !self.base_cells.is_empty())
        {
            self.last_tick_at = Some(Instant::now());
        }
    }

    /// Records the current presented buffer frame. Returns `true` when the loop
    /// has finished capturing and is ready to switch to RAM playback.
    pub fn record_frame(&mut self, buf: &TerminalBuffer) -> bool {
        if self.state != LoopState::Recording {
            return false;
        }
        if buf.cols != self.cols || buf.rows != self.rows {
            self.cols = buf.cols;
            self.rows = buf.rows;
            self.frames.clear();
            self.base_cells.clear();
            self.palette.clear();
            self.palette_ids.clear();
            self.last_snapshot.clear();
            self.last_tick_at = None;
            self.active_elapsed_ms = 0;
            self.peak_non_blank = 0;
            self.total_bytes = 0;
        }

        let non_blank = buf
            .cells
            .iter()
            .filter(|c| c.ch != ' ' || c.bg != DEFAULT_BG)
            .count();

        let now = Instant::now();
        if self.base_cells.is_empty() {
            if non_blank == 0 {
                return false;
            }
            self.base_cells = buf.cells.clone();
            self.last_snapshot = buf.cells.clone();
            self.peak_non_blank = non_blank;
            self.active_elapsed_ms = 0;
            self.last_tick_at = Some(now);
            self.frames.push(LoopFrame {
                elapsed_ms: 0,
                deltas: Box::new([]),
            });
            self.total_bytes = size_of::<LoopFrame>() + self.base_cells.len() * size_of::<Cell>();
            return false;
        }

        let dt = self
            .last_tick_at
            .map(|prev| now.duration_since(prev).as_millis().min(250) as u32)
            .unwrap_or(0);
        self.last_tick_at = Some(now);
        self.active_elapsed_ms = self.active_elapsed_ms.saturating_add(dt);
        self.peak_non_blank = self.peak_non_blank.max(non_blank);

        let flower_reset = self.is_flower
            && self.active_elapsed_ms >= 9_500
            && self.peak_non_blank >= 200
            && non_blank <= 45;
        if flower_reset || self.active_elapsed_ms >= self.target_duration_ms {
            return self.finalize();
        }

        let mut deltas = Vec::new();
        let mut new_cells = 0usize;
        for (i, (&cur, prev)) in buf.cells.iter().zip(self.last_snapshot.iter_mut()).enumerate() {
            if cur != *prev {
                let palette = &mut self.palette;
                let id = *self.palette_ids.entry(cur).or_insert_with(|| {
                    palette.push(cur);
                    new_cells += 1;
                    (palette.len() - 1) as u32
                });
                deltas.push(LoopDelta { idx: i as u32, cell: id });
                *prev = cur;
            }
        }

        let added = size_of::<LoopFrame>()
            + deltas.len() * size_of::<LoopDelta>()
            + new_cells * (size_of::<Cell>() * 2 + 8);
        if self.total_bytes + added > MAX_CACHE_BYTES {
            self.disable();
            return false;
        }
        self.total_bytes += added;
        self.frames.push(LoopFrame {
            elapsed_ms: self.active_elapsed_ms,
            deltas: deltas.into_boxed_slice(),
        });
        false
    }

    fn finalize(&mut self) -> bool {
        if self.frames.len() < 10 || self.base_cells.len() != self.last_snapshot.len() {
            self.disable();
            return false;
        }

        let mut wrap_deltas = Vec::new();
        for (i, (&base, &last)) in self
            .base_cells
            .iter()
            .zip(self.last_snapshot.iter())
            .enumerate()
        {
            if base != last {
                let palette = &mut self.palette;
                let id = *self.palette_ids.entry(base).or_insert_with(|| {
                    palette.push(base);
                    (palette.len() - 1) as u32
                });
                wrap_deltas.push(LoopDelta { idx: i as u32, cell: id });
            }
        }
        self.frames[0].deltas = wrap_deltas.into_boxed_slice();
        self.frames.shrink_to_fit();
        self.palette.shrink_to_fit();
        self.palette_ids = HashMap::new();
        self.last_snapshot = Vec::new();
        self.loop_duration_ms = self.active_elapsed_ms.max(1_000);
        self.playback_idx = self.frames.len() - 1;
        self.playback_elapsed_ms = self.loop_duration_ms.saturating_sub(1);
        self.last_tick_at = Some(Instant::now());
        self.state = LoopState::Playing;
        true
    }

    pub fn restart_playback(&mut self, buf: &mut TerminalBuffer) -> bool {
        if self.state != LoopState::Playing || self.base_cells.len() != buf.cells.len() {
            return false;
        }
        buf.cells.copy_from_slice(&self.base_cells);
        buf.mark_row_dirty_pub(0);
        buf.all_dirty = true;
        buf.finish_external_mutation();
        self.playback_idx = 0;
        self.playback_elapsed_ms = 0;
        self.last_tick_at = Some(Instant::now());
        true
    }

    pub fn advance_playback(&mut self, buf: &mut TerminalBuffer) -> bool {
        if self.state != LoopState::Playing || self.frames.is_empty() || self.loop_duration_ms == 0 {
            return false;
        }
        if buf.cols != self.cols || buf.rows != self.rows {
            return false;
        }

        let now = Instant::now();
        let dt = self
            .last_tick_at
            .map(|prev| now.duration_since(prev).as_millis().min(100) as u32)
            .unwrap_or(0);
        self.last_tick_at = Some(now);
        if dt == 0 {
            return false;
        }

        self.playback_elapsed_ms = (self.playback_elapsed_ms + dt) % self.loop_duration_ms;
        let target_idx = self
            .frames
            .partition_point(|f| f.elapsed_ms <= self.playback_elapsed_ms)
            .saturating_sub(1);

        if target_idx == self.playback_idx {
            return false;
        }

        let cols = self.cols;
        let len = self.frames.len();
        let mut cur = self.playback_idx;
        let mut steps = 0usize;
        while cur != target_idx && steps < len {
            cur = (cur + 1) % len;
            for d in self.frames[cur].deltas.iter() {
                let idx = d.idx as usize;
                let src = self.palette[d.cell as usize];
                if let Some(cell) = buf.cells.get_mut(idx) {
                    if *cell != src {
                        *cell = src;
                        buf.mark_row_dirty_pub(idx / cols);
                    }
                }
            }
            steps += 1;
        }
        self.playback_idx = target_idx;
        buf.finish_external_mutation();
        true
    }

    pub fn cache_kb(&self) -> usize {
        self.total_bytes / 1024
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::rgb;

    #[test]
    fn records_and_replays_loop_from_ram() {
        let mut cache = RamLoopCache::new();
        let mut buf = TerminalBuffer::new(10, 4);
        cache.reset_for_script(Path::new("C:\\w\\canal_breeze.bat"), 10, 4, 30);
        assert_eq!(cache.state, LoopState::Recording);

        // Initial blank frame is skipped
        assert!(!cache.record_frame(&buf));
        assert!(cache.base_cells.is_empty());

        // Frame 0..9
        buf.feed(b"\x1b[1;1H\x1b[48;2;10;20;30mA");
        assert!(!cache.record_frame(&buf));
        for step in 1..=9 {
            buf.feed(format!("\x1b[1;2H\x1b[48;2;40;50;60m{}", step).as_bytes());
            cache.last_tick_at = Some(Instant::now() - std::time::Duration::from_millis(20));
            assert!(!cache.record_frame(&buf));
        }
        assert_eq!(cache.frames.len(), 10);

        // Simulate reaching 12s
        cache.active_elapsed_ms = 11_990;
        buf.feed(b"\x1b[1;2H\x1b[48;2;40;50;60mB");
        cache.last_tick_at = Some(Instant::now() - std::time::Duration::from_millis(20));
        assert!(cache.record_frame(&buf));
        assert_eq!(cache.state, LoopState::Playing);
        assert!(!cache.frames[0].deltas.is_empty());

        // Restart brings back frame 0 state
        assert!(cache.restart_playback(&mut buf));
        assert_eq!(buf.cells[0].ch, 'A');
        assert_eq!(buf.cells[0].bg, rgb(10, 20, 30));
        assert_eq!(buf.cells[1].ch, ' ');
    }
}
