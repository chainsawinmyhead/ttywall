use std::time::Instant;

/// Packed Win32 COLORREF (`0x00BBGGRR`).
#[inline]
pub const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    ((b as u32) << 16) | ((g as u32) << 8) | (r as u32)
}

pub const DEFAULT_FG: u32 = rgb(204, 204, 204);
pub const DEFAULT_BG: u32 = rgb(12, 12, 12);

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Cell {
    pub ch: char,
    pub fg: u32,
    pub bg: u32,
}

impl Default for Cell {
    fn default() -> Self {
        Self {
            ch: ' ',
            fg: DEFAULT_FG,
            bg: DEFAULT_BG,
        }
    }
}

#[derive(Clone, Copy)]
struct SavedCursor {
    x: usize,
    y: usize,
    fg: u32,
    bg: u32,
    bold: bool,
    reverse: bool,
}

impl Default for SavedCursor {
    fn default() -> Self {
        Self {
            x: 0,
            y: 0,
            fg: DEFAULT_FG,
            bg: DEFAULT_BG,
            bold: false,
            reverse: false,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ParseState {
    Ground,
    Escape,
    EscapeIntermediate,
    Csi,
    Osc,
    OscEsc,
    StringSkip,
    StringSkipEsc,
}

pub struct TerminalBuffer {
    pub cols: usize,
    pub rows: usize,
    pub cells: Vec<Cell>,
    alt_cells: Vec<Cell>,
    in_alt: bool,

    pub cursor_x: usize,
    pub cursor_y: usize,
    pending_wrap: bool,
    auto_wrap: bool,
    saved_main: SavedCursor,
    saved_alt: SavedCursor,

    scroll_top: usize,
    scroll_bottom: usize,

    fg: u32,
    bg: u32,
    bold: bool,
    reverse: bool,
    pub cursor_visible: bool,

    pub title: String,
    pub status_banner: Option<String>,

    state: ParseState,
    csi_buf: Vec<u8>,
    osc_buf: Vec<u8>,
    utf8_buf: [u8; 4],
    utf8_len: usize,
    utf8_expected: usize,

    sync_update: bool,
    sync_started: Option<Instant>,
    dirty: bool,
    pub all_dirty: bool,
    pub dirty_rows: Vec<bool>,
    pub generation: u64,
}

impl TerminalBuffer {
    pub fn new(cols: usize, rows: usize) -> Self {
        let cols = cols.max(1);
        let rows = rows.max(1);
        let len = cols * rows;
        Self {
            cols,
            rows,
            cells: vec![Cell::default(); len],
            alt_cells: vec![Cell::default(); len],
            in_alt: false,
            cursor_x: 0,
            cursor_y: 0,
            pending_wrap: false,
            auto_wrap: true,
            saved_main: SavedCursor::default(),
            saved_alt: SavedCursor::default(),
            scroll_top: 0,
            scroll_bottom: rows - 1,
            fg: DEFAULT_FG,
            bg: DEFAULT_BG,
            bold: false,
            reverse: false,
            cursor_visible: false,
            title: String::new(),
            status_banner: None,
            state: ParseState::Ground,
            csi_buf: Vec::with_capacity(64),
            osc_buf: Vec::with_capacity(128),
            utf8_buf: [0; 4],
            utf8_len: 0,
            utf8_expected: 0,
            sync_update: false,
            sync_started: None,
            dirty: true,
            all_dirty: true,
            dirty_rows: vec![true; rows],
            generation: 1,
        }
    }

    pub fn reset_for_new_script(&mut self, cols: usize, rows: usize) {
        let cols = cols.max(1);
        let rows = rows.max(1);
        self.cols = cols;
        self.rows = rows;
        self.cells = vec![Cell::default(); cols * rows];
        self.alt_cells = vec![Cell::default(); cols * rows];
        self.in_alt = false;
        self.cursor_x = 0;
        self.cursor_y = 0;
        self.pending_wrap = false;
        self.auto_wrap = true;
        self.saved_main = SavedCursor::default();
        self.saved_alt = SavedCursor::default();
        self.scroll_top = 0;
        self.scroll_bottom = rows - 1;
        self.fg = DEFAULT_FG;
        self.bg = DEFAULT_BG;
        self.bold = false;
        self.reverse = false;
        self.cursor_visible = false;
        self.title.clear();
        self.status_banner = None;
        self.state = ParseState::Ground;
        self.csi_buf.clear();
        self.osc_buf.clear();
        self.utf8_len = 0;
        self.utf8_expected = 0;
        self.sync_update = false;
        self.sync_started = None;
        self.dirty_rows = vec![true; rows];
        self.all_dirty = true;
        self.mark_dirty();
    }

    pub fn resize(&mut self, new_cols: usize, new_rows: usize) {
        let new_cols = new_cols.max(1);
        let new_rows = new_rows.max(1);
        if new_cols == self.cols && new_rows == self.rows {
            return;
        }
        let mut next_main = vec![Cell::default(); new_cols * new_rows];
        let mut next_alt = vec![Cell::default(); new_cols * new_rows];
        let copy_cols = self.cols.min(new_cols);
        let copy_rows = self.rows.min(new_rows);
        for r in 0..copy_rows {
            let src_off = r * self.cols;
            let dst_off = r * new_cols;
            next_main[dst_off..dst_off + copy_cols]
                .copy_from_slice(&self.cells[src_off..src_off + copy_cols]);
            next_alt[dst_off..dst_off + copy_cols]
                .copy_from_slice(&self.alt_cells[src_off..src_off + copy_cols]);
        }
        self.cells = next_main;
        self.alt_cells = next_alt;
        self.cols = new_cols;
        self.rows = new_rows;
        self.cursor_x = self.cursor_x.min(new_cols - 1);
        self.cursor_y = self.cursor_y.min(new_rows - 1);
        self.pending_wrap = false;
        self.scroll_top = 0;
        self.scroll_bottom = new_rows - 1;
        self.dirty_rows = vec![true; new_rows];
        self.all_dirty = true;
        self.mark_dirty();
    }

    pub fn set_status_banner(&mut self, msg: Option<String>) {
        self.status_banner = msg;
        self.all_dirty = true;
        self.mark_dirty();
    }

    pub fn is_ready_to_present(&self) -> bool {
        if !self.dirty {
            return false;
        }
        if self.sync_update {
            if let Some(t) = self.sync_started {
                if t.elapsed().as_millis() < 100 {
                    return false;
                }
            }
        }
        true
    }

    pub fn clear_dirty(&mut self) {
        self.dirty = false;
        self.all_dirty = false;
        self.dirty_rows.fill(false);
    }

    #[inline]
    fn mark_row_dirty(&mut self, r: usize) {
        if let Some(d) = self.dirty_rows.get_mut(r) {
            *d = true;
            self.dirty = true;
        }
    }

    #[inline]
    pub fn mark_row_dirty_pub(&mut self, r: usize) {
        self.mark_row_dirty(r);
    }

    #[inline]
    pub fn finish_external_mutation(&mut self) {
        if self.dirty || self.all_dirty {
            self.dirty = true;
            self.generation = self.generation.wrapping_add(1);
        }
    }

    #[inline]
    fn mark_all_dirty(&mut self) {
        self.all_dirty = true;
        self.dirty = true;
    }

    #[inline]
    fn mark_dirty(&mut self) {
        self.dirty = true;
        self.generation = self.generation.wrapping_add(1);
    }

    /// Feeds raw VT/UTF-8 bytes from ConPTY and returns any terminal responses (e.g. DSR).
    pub fn feed(&mut self, data: &[u8]) -> Vec<u8> {
        let mut replies = Vec::new();
        let was_dirty = self.dirty;
        let prev_cursor = (self.cursor_x, self.cursor_y, self.cursor_visible);
        self.dirty = false;
        for &b in data {
            self.process_byte(b, &mut replies);
        }
        if self.cursor_visible
            && (self.cursor_x != prev_cursor.0
                || self.cursor_y != prev_cursor.1
                || !prev_cursor.2)
        {
            self.mark_row_dirty(prev_cursor.1);
            self.mark_row_dirty(self.cursor_y);
        }
        if self.dirty || self.all_dirty {
            self.dirty = true;
            self.generation = self.generation.wrapping_add(1);
        } else {
            self.dirty = was_dirty;
        }
        replies
    }

    fn process_byte(&mut self, b: u8, replies: &mut Vec<u8>) {
        match self.state {
            ParseState::Ground => {
                if self.utf8_expected > 0 {
                    if (b & 0b1100_0000) == 0b1000_0000 {
                        self.utf8_buf[self.utf8_len] = b;
                        self.utf8_len += 1;
                        if self.utf8_len == self.utf8_expected {
                            if let Ok(s) = std::str::from_utf8(&self.utf8_buf[..self.utf8_len]) {
                                if let Some(ch) = s.chars().next() {
                                    self.put_char(ch);
                                }
                            }
                            self.utf8_len = 0;
                            self.utf8_expected = 0;
                        }
                        return;
                    } else {
                        // Broken UTF-8 sequence; drop buffered prefix and process current byte.
                        self.utf8_len = 0;
                        self.utf8_expected = 0;
                    }
                }

                if b < 0x20 {
                    self.handle_c0(b);
                } else if b == 0x7F {
                    // DEL: ignore
                } else if b < 0x80 {
                    self.put_char(b as char);
                } else if (b & 0b1110_0000) == 0b1100_0000 {
                    self.utf8_buf[0] = b;
                    self.utf8_len = 1;
                    self.utf8_expected = 2;
                } else if (b & 0b1111_0000) == 0b1110_0000 {
                    self.utf8_buf[0] = b;
                    self.utf8_len = 1;
                    self.utf8_expected = 3;
                } else if (b & 0b1111_1000) == 0b1111_0000 {
                    self.utf8_buf[0] = b;
                    self.utf8_len = 1;
                    self.utf8_expected = 4;
                }
            }
            ParseState::Escape => {
                self.utf8_len = 0;
                self.utf8_expected = 0;
                match b {
                    b'[' => {
                        self.csi_buf.clear();
                        self.state = ParseState::Csi;
                    }
                    b']' => {
                        self.osc_buf.clear();
                        self.state = ParseState::Osc;
                    }
                    b'P' | b'^' | b'_' | b'X' => {
                        self.state = ParseState::StringSkip;
                    }
                    b'(' | b')' | b'*' | b'+' | b'#' | b' ' => {
                        self.state = ParseState::EscapeIntermediate;
                    }
                    b'7' => {
                        self.save_cursor();
                        self.state = ParseState::Ground;
                    }
                    b'8' => {
                        self.restore_cursor();
                        self.state = ParseState::Ground;
                    }
                    b'D' => {
                        self.index_down();
                        self.state = ParseState::Ground;
                    }
                    b'E' => {
                        self.cursor_x = 0;
                        self.pending_wrap = false;
                        self.index_down();
                        self.state = ParseState::Ground;
                    }
                    b'M' => {
                        self.reverse_index();
                        self.state = ParseState::Ground;
                    }
                    b'c' => {
                        let (c, r) = (self.cols, self.rows);
                        self.reset_for_new_script(c, r);
                        self.state = ParseState::Ground;
                    }
                    b'\\' => {
                        self.state = ParseState::Ground;
                    }
                    0x1B => {
                        self.state = ParseState::Escape;
                    }
                    _ => {
                        self.state = ParseState::Ground;
                    }
                }
            }
            ParseState::EscapeIntermediate => {
                if b == 0x1B {
                    self.state = ParseState::Escape;
                } else if (0x30..=0x7E).contains(&b) {
                    self.state = ParseState::Ground;
                }
            }
            ParseState::Csi => {
                if b == 0x1B {
                    self.state = ParseState::Escape;
                } else if b == 0x18 || b == 0x1A {
                    self.csi_buf.clear();
                    self.state = ParseState::Ground;
                } else if b < 0x20 {
                    self.handle_c0(b);
                } else if (0x40..=0x7E).contains(&b) {
                    self.execute_csi(b, replies);
                    self.csi_buf.clear();
                    self.state = ParseState::Ground;
                } else if self.csi_buf.len() < 256 {
                    self.csi_buf.push(b);
                }
            }
            ParseState::Osc => {
                if b == 0x07 {
                    self.execute_osc();
                    self.osc_buf.clear();
                    self.state = ParseState::Ground;
                } else if b == 0x1B {
                    self.state = ParseState::OscEsc;
                } else if self.osc_buf.len() < 512 {
                    self.osc_buf.push(b);
                }
            }
            ParseState::OscEsc => {
                if b == b'\\' {
                    self.execute_osc();
                    self.osc_buf.clear();
                    self.state = ParseState::Ground;
                } else {
                    self.osc_buf.clear();
                    self.state = ParseState::Escape;
                    self.process_byte(b, replies);
                }
            }
            ParseState::StringSkip => {
                if b == 0x07 {
                    self.state = ParseState::Ground;
                } else if b == 0x1B {
                    self.state = ParseState::StringSkipEsc;
                }
            }
            ParseState::StringSkipEsc => {
                if b == b'\\' {
                    self.state = ParseState::Ground;
                } else if b != 0x1B {
                    self.state = ParseState::StringSkip;
                }
            }
        }
    }

    fn handle_c0(&mut self, b: u8) {
        match b {
            0x08 => {
                self.pending_wrap = false;
                if self.cursor_x > 0 {
                    self.cursor_x -= 1;
                }
            }
            0x09 => {
                self.pending_wrap = false;
                let next = ((self.cursor_x / 8) + 1) * 8;
                self.cursor_x = next.min(self.cols - 1);
            }
            0x0A | 0x0B | 0x0C => {
                self.pending_wrap = false;
                self.index_down();
            }
            0x0D => {
                self.pending_wrap = false;
                self.cursor_x = 0;
            }
            0x1B => {
                self.state = ParseState::Escape;
            }
            _ => {}
        }
    }

    #[inline]
    fn current_colors(&self) -> (u32, u32) {
        if self.reverse {
            (self.bg, self.fg)
        } else {
            (self.fg, self.bg)
        }
    }

    #[inline]
    fn blank_cell(&self) -> Cell {
        let (fg, bg) = self.current_colors();
        Cell { ch: ' ', fg, bg }
    }

    fn put_char(&mut self, ch: char) {
        if self.pending_wrap {
            self.pending_wrap = false;
            if self.auto_wrap {
                self.cursor_x = 0;
                self.index_down();
            }
        }
        let (fg, bg) = self.current_colors();
        let idx = self.cursor_y * self.cols + self.cursor_x;
        let new_cell = Cell { ch, fg, bg };
        if let Some(cell) = self.cells.get_mut(idx) {
            if *cell != new_cell {
                *cell = new_cell;
                self.mark_row_dirty(self.cursor_y);
            }
        }
        if self.cursor_x + 1 >= self.cols {
            if self.auto_wrap {
                self.pending_wrap = true;
            } else {
                self.cursor_x = self.cols - 1;
            }
        } else {
            self.cursor_x += 1;
        }
    }

    fn index_down(&mut self) {
        if self.cursor_y == self.scroll_bottom {
            self.scroll_up(self.scroll_top, self.scroll_bottom, 1);
        } else if self.cursor_y + 1 < self.rows {
            self.cursor_y += 1;
        }
    }

    fn reverse_index(&mut self) {
        if self.cursor_y == self.scroll_top {
            self.scroll_down(self.scroll_top, self.scroll_bottom, 1);
        } else if self.cursor_y > 0 {
            self.cursor_y -= 1;
        }
    }

    fn scroll_up(&mut self, top: usize, bottom: usize, count: usize) {
        if top > bottom || bottom >= self.rows || count == 0 {
            return;
        }
        let region_h = bottom - top + 1;
        let count = count.min(region_h);
        let blank = self.blank_cell();
        for r in top..=(bottom - count) {
            let dst = r * self.cols;
            let src = (r + count) * self.cols;
            self.cells.copy_within(src..src + self.cols, dst);
            self.mark_row_dirty(r);
        }
        for r in (bottom + 1 - count)..=bottom {
            let off = r * self.cols;
            self.cells[off..off + self.cols].fill(blank);
            self.mark_row_dirty(r);
        }
    }

    fn scroll_down(&mut self, top: usize, bottom: usize, count: usize) {
        if top > bottom || bottom >= self.rows || count == 0 {
            return;
        }
        let region_h = bottom - top + 1;
        let count = count.min(region_h);
        let blank = self.blank_cell();
        for r in ((top + count)..=bottom).rev() {
            let dst = r * self.cols;
            let src = (r - count) * self.cols;
            self.cells.copy_within(src..src + self.cols, dst);
            self.mark_row_dirty(r);
        }
        for r in top..(top + count) {
            let off = r * self.cols;
            self.cells[off..off + self.cols].fill(blank);
            self.mark_row_dirty(r);
        }
    }

    fn save_cursor(&mut self) {
        let saved = SavedCursor {
            x: self.cursor_x,
            y: self.cursor_y,
            fg: self.fg,
            bg: self.bg,
            bold: self.bold,
            reverse: self.reverse,
        };
        if self.in_alt {
            self.saved_alt = saved;
        } else {
            self.saved_main = saved;
        }
    }

    fn restore_cursor(&mut self) {
        let saved = if self.in_alt {
            self.saved_alt
        } else {
            self.saved_main
        };
        self.cursor_x = saved.x.min(self.cols - 1);
        self.cursor_y = saved.y.min(self.rows - 1);
        self.fg = saved.fg;
        self.bg = saved.bg;
        self.bold = saved.bold;
        self.reverse = saved.reverse;
        self.pending_wrap = false;
    }

    fn enter_alt_screen(&mut self, clear: bool) {
        if !self.in_alt {
            std::mem::swap(&mut self.cells, &mut self.alt_cells);
            self.in_alt = true;
            self.mark_all_dirty();
        }
        if clear {
            let blank = self.blank_cell();
            self.cells.fill(blank);
            self.cursor_x = 0;
            self.cursor_y = 0;
            self.pending_wrap = false;
            self.mark_all_dirty();
        }
    }

    fn exit_alt_screen(&mut self) {
        if self.in_alt {
            std::mem::swap(&mut self.cells, &mut self.alt_cells);
            self.in_alt = false;
            self.mark_all_dirty();
        }
    }

    fn execute_osc(&mut self) {
        let text = String::from_utf8_lossy(&self.osc_buf);
        if let Some(rest) = text.strip_prefix("0;").or_else(|| text.strip_prefix("2;")) {
            let clean: String = rest.chars().filter(|c| !c.is_control()).take(120).collect();
            if self.title != clean {
                self.title = clean;
                self.dirty = true;
            }
        }
    }

    fn execute_csi(&mut self, final_byte: u8, replies: &mut Vec<u8>) {
        // Strip intermediate bytes (0x20..=0x2F) from end of csi_buf.
        let mut end = self.csi_buf.len();
        while end > 0 && (0x20..=0x2F).contains(&self.csi_buf[end - 1]) {
            end -= 1;
        }
        let mut local = [0u8; 256];
        let len = end.min(local.len());
        local[..len].copy_from_slice(&self.csi_buf[..len]);
        let raw = &local[..len];
        let (prefix, param_bytes) = if let Some(&first) = raw.first() {
            if matches!(first, b'?' | b'>' | b'<' | b'=') {
                (Some(first), &raw[1..])
            } else {
                (None, raw)
            }
        } else {
            (None, raw)
        };

        if let Some(b'?') = prefix {
            let (params, plen) = parse_csi_params(param_bytes);
            match final_byte {
                b'h' => {
                    for &p in &params[..plen] {
                        match p {
                            7 => self.auto_wrap = true,
                            25 => {
                                if !self.cursor_visible {
                                    self.cursor_visible = true;
                                    self.mark_row_dirty(self.cursor_y);
                                }
                            }
                            47 | 1047 => self.enter_alt_screen(false),
                            1049 => {
                                self.save_cursor();
                                self.enter_alt_screen(true);
                            }
                            2026 => {
                                self.sync_update = true;
                                self.sync_started = Some(Instant::now());
                            }
                            _ => {}
                        }
                    }
                }
                b'l' => {
                    for &p in &params[..plen] {
                        match p {
                            7 => {
                                self.auto_wrap = false;
                                self.pending_wrap = false;
                            }
                            25 => {
                                if self.cursor_visible {
                                    self.cursor_visible = false;
                                    self.mark_row_dirty(self.cursor_y);
                                }
                            }
                            47 | 1047 => self.exit_alt_screen(),
                            1049 => {
                                self.exit_alt_screen();
                                self.restore_cursor();
                            }
                            2026 => {
                                self.sync_update = false;
                                self.sync_started = None;
                            }
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
            return;
        }

        if prefix.is_some() {
            return;
        }

        if final_byte == b'm' {
            self.execute_sgr(param_bytes);
            return;
        }

        let (params, plen) = parse_csi_params(param_bytes);
        let pslice = &params[..plen];
        let p0 = |default: usize| -> usize {
            pslice.first().copied().filter(|&v| v > 0).unwrap_or(default)
        };
        let p1 = |default: usize| -> usize {
            pslice.get(1).copied().filter(|&v| v > 0).unwrap_or(default)
        };

        match final_byte {
            b'H' | b'f' => {
                let row = p0(1).saturating_sub(1).min(self.rows - 1);
                let col = p1(1).saturating_sub(1).min(self.cols - 1);
                self.cursor_y = row;
                self.cursor_x = col;
                self.pending_wrap = false;
            }
            b'A' => {
                let n = p0(1);
                self.cursor_y = self.cursor_y.saturating_sub(n);
                self.pending_wrap = false;
            }
            b'B' => {
                let n = p0(1);
                self.cursor_y = (self.cursor_y + n).min(self.rows - 1);
                self.pending_wrap = false;
            }
            b'C' => {
                let n = p0(1);
                self.cursor_x = (self.cursor_x + n).min(self.cols - 1);
                self.pending_wrap = false;
            }
            b'D' => {
                let n = p0(1);
                self.cursor_x = self.cursor_x.saturating_sub(n);
                self.pending_wrap = false;
            }
            b'E' => {
                let n = p0(1);
                self.cursor_y = (self.cursor_y + n).min(self.rows - 1);
                self.cursor_x = 0;
                self.pending_wrap = false;
            }
            b'F' => {
                let n = p0(1);
                self.cursor_y = self.cursor_y.saturating_sub(n);
                self.cursor_x = 0;
                self.pending_wrap = false;
            }
            b'G' | b'`' => {
                let col = p0(1).saturating_sub(1).min(self.cols - 1);
                self.cursor_x = col;
                self.pending_wrap = false;
            }
            b'd' => {
                let row = p0(1).saturating_sub(1).min(self.rows - 1);
                self.cursor_y = row;
                self.pending_wrap = false;
            }
            b'J' => {
                let mode = pslice.first().copied().unwrap_or(0);
                let blank = self.blank_cell();
                match mode {
                    0 => {
                        let start = self.cursor_y * self.cols + self.cursor_x;
                        if start < self.cells.len() {
                            for r in self.cursor_y..self.rows {
                                let r_start = (r * self.cols).max(start);
                                let r_end = (r + 1) * self.cols;
                                if r_start < r_end && self.cells[r_start..r_end].iter().any(|c| *c != blank) {
                                    self.cells[r_start..r_end].fill(blank);
                                    self.mark_row_dirty(r);
                                }
                            }
                        }
                    }
                    1 => {
                        let end = (self.cursor_y * self.cols + self.cursor_x + 1).min(self.cells.len());
                        for r in 0..=self.cursor_y {
                            let r_start = r * self.cols;
                            let r_end = ((r + 1) * self.cols).min(end);
                            if r_start < r_end && self.cells[r_start..r_end].iter().any(|c| *c != blank) {
                                self.cells[r_start..r_end].fill(blank);
                                self.mark_row_dirty(r);
                            }
                        }
                    }
                    2 | 3 => {
                        if self.cells.iter().any(|c| *c != blank) {
                            self.cells.fill(blank);
                            self.mark_all_dirty();
                        }
                    }
                    _ => {}
                }
            }
            b'K' => {
                let mode = pslice.first().copied().unwrap_or(0);
                let blank = self.blank_cell();
                let row_start = self.cursor_y * self.cols;
                let row_end = row_start + self.cols;
                let (s, e) = match mode {
                    0 => (row_start + self.cursor_x, row_end),
                    1 => (row_start, (row_start + self.cursor_x + 1).min(row_end)),
                    2 => (row_start, row_end),
                    _ => (0, 0),
                };
                if s < e && self.cells[s..e].iter().any(|c| *c != blank) {
                    self.cells[s..e].fill(blank);
                    self.mark_row_dirty(self.cursor_y);
                }
            }
            b'X' => {
                let n = p0(1);
                let blank = self.blank_cell();
                let start = self.cursor_y * self.cols + self.cursor_x;
                let end = (start + n).min((self.cursor_y + 1) * self.cols);
                if start < end && self.cells[start..end].iter().any(|c| *c != blank) {
                    self.cells[start..end].fill(blank);
                    self.mark_row_dirty(self.cursor_y);
                }
            }
            b'@' => {
                let n = p0(1).min(self.cols - self.cursor_x);
                let row_start = self.cursor_y * self.cols;
                let row_end = row_start + self.cols;
                let cur = row_start + self.cursor_x;
                if n > 0 && cur + n <= row_end {
                    self.cells.copy_within(cur..(row_end - n), cur + n);
                    let blank = self.blank_cell();
                    self.cells[cur..cur + n].fill(blank);
                    self.mark_row_dirty(self.cursor_y);
                }
            }
            b'P' => {
                let n = p0(1).min(self.cols - self.cursor_x);
                let row_start = self.cursor_y * self.cols;
                let row_end = row_start + self.cols;
                let cur = row_start + self.cursor_x;
                if n > 0 && cur + n <= row_end {
                    self.cells.copy_within((cur + n)..row_end, cur);
                    let blank = self.blank_cell();
                    self.cells[(row_end - n)..row_end].fill(blank);
                    self.mark_row_dirty(self.cursor_y);
                }
            }
            b'L' => {
                let n = p0(1);
                if self.cursor_y >= self.scroll_top && self.cursor_y <= self.scroll_bottom {
                    self.scroll_down(self.cursor_y, self.scroll_bottom, n);
                }
            }
            b'M' => {
                let n = p0(1);
                if self.cursor_y >= self.scroll_top && self.cursor_y <= self.scroll_bottom {
                    self.scroll_up(self.cursor_y, self.scroll_bottom, n);
                }
            }
            b'S' => {
                let n = p0(1);
                self.scroll_up(self.scroll_top, self.scroll_bottom, n);
            }
            b'T' => {
                let n = p0(1);
                self.scroll_down(self.scroll_top, self.scroll_bottom, n);
            }
            b'r' => {
                let top = p0(1).saturating_sub(1).min(self.rows - 1);
                let bot = p1(self.rows).saturating_sub(1).min(self.rows - 1);
                if top < bot {
                    self.scroll_top = top;
                    self.scroll_bottom = bot;
                } else {
                    self.scroll_top = 0;
                    self.scroll_bottom = self.rows - 1;
                }
                self.cursor_x = 0;
                self.cursor_y = 0;
                self.pending_wrap = false;
            }
            b's' => self.save_cursor(),
            b'u' => self.restore_cursor(),
            b'n' => {
                let mode = pslice.first().copied().unwrap_or(0);
                if mode == 6 {
                    use std::io::Write as _;
                    let _ = write!(replies, "\x1b[{};{}R", self.cursor_y + 1, self.cursor_x + 1);
                } else if mode == 5 {
                    replies.extend_from_slice(b"\x1b[0n");
                }
            }
            b'c' => {
                if pslice.first().copied().unwrap_or(0) == 0 {
                    replies.extend_from_slice(b"\x1b[?1;0c");
                }
            }
            _ => {}
        }
    }

    fn execute_sgr(&mut self, param_bytes: &[u8]) {
        if param_bytes.is_empty() {
            self.fg = DEFAULT_FG;
            self.bg = DEFAULT_BG;
            self.bold = false;
            self.reverse = false;
            return;
        }

        let mut parts: [&[u8]; 16] = [&[]; 16];
        let mut count = 0usize;
        for seg in param_bytes.split(|&b| b == b';') {
            if count < parts.len() {
                parts[count] = seg;
                count += 1;
            }
        }
        let mut i = 0;
        while i < count {
            let part = parts[i];
            if part.contains(&b':') {
                self.apply_colon_sgr(part);
                i += 1;
                continue;
            }
            let code = parse_u16(part);
            match code {
                0 => {
                    self.fg = DEFAULT_FG;
                    self.bg = DEFAULT_BG;
                    self.bold = false;
                    self.reverse = false;
                }
                1 => self.bold = true,
                22 => self.bold = false,
                7 => self.reverse = true,
                27 => self.reverse = false,
                30..=37 => {
                    let idx = (code - 30) as u8 + if self.bold { 8 } else { 0 };
                    self.fg = ansi16(idx);
                }
                39 => self.fg = DEFAULT_FG,
                40..=47 => {
                    self.bg = ansi16((code - 40) as u8);
                }
                49 => self.bg = DEFAULT_BG,
                90..=97 => {
                    self.fg = ansi16((code - 90 + 8) as u8);
                }
                100..=107 => {
                    self.bg = ansi16((code - 100 + 8) as u8);
                }
                38 | 48 => {
                    let is_fg = code == 38;
                    if i + 1 < count {
                        let mode = parse_u16(parts[i + 1]);
                        if mode == 5 && i + 2 < count {
                            let idx = parse_u16(parts[i + 2]).min(255) as u8;
                            let c = ansi256(idx);
                            if is_fg {
                                self.fg = c;
                            } else {
                                self.bg = c;
                            }
                            i += 3;
                            continue;
                        } else if mode == 2 && i + 4 < count {
                            let r = parse_u16(parts[i + 2]).min(255) as u8;
                            let g = parse_u16(parts[i + 3]).min(255) as u8;
                            let b = parse_u16(parts[i + 4]).min(255) as u8;
                            let c = rgb(r, g, b);
                            if is_fg {
                                self.fg = c;
                            } else {
                                self.bg = c;
                            }
                            i += 5;
                            continue;
                        }
                    }
                }
                _ => {}
            }
            i += 1;
        }
    }

    fn apply_colon_sgr(&mut self, part: &[u8]) {
        let mut sub = [0u16; 8];
        let mut slen = 0usize;
        for seg in part.split(|&b| b == b':') {
            if slen < sub.len() {
                sub[slen] = parse_u16(seg);
                slen += 1;
            }
        }
        if slen < 2 {
            return;
        }
        let is_fg = match sub[0] {
            38 => true,
            48 => false,
            _ => return,
        };
        let color = match sub[1] {
            5 if slen >= 3 => ansi256(sub[2].min(255) as u8),
            2 if slen >= 6 => {
                // 38:2:colorspace:R:G:B
                rgb(
                    sub[3].min(255) as u8,
                    sub[4].min(255) as u8,
                    sub[5].min(255) as u8,
                )
            }
            2 if slen == 5 => {
                // 38:2:R:G:B
                rgb(
                    sub[2].min(255) as u8,
                    sub[3].min(255) as u8,
                    sub[4].min(255) as u8,
                )
            }
            _ => return,
        };
        if is_fg {
            self.fg = color;
        } else {
            self.bg = color;
        }
    }
}

#[inline]
fn parse_u16(bytes: &[u8]) -> u16 {
    let mut val: u16 = 0;
    for &b in bytes {
        if b.is_ascii_digit() {
            val = val.saturating_mul(10).saturating_add((b - b'0') as u16);
        }
    }
    val
}

fn parse_csi_params(bytes: &[u8]) -> ([usize; 16], usize) {
    let mut out = [0usize; 16];
    if bytes.is_empty() {
        return (out, 0);
    }
    let mut len = 0usize;
    for part in bytes.split(|&b| b == b';') {
        if len < out.len() {
            out[len] = parse_u16(part) as usize;
            len += 1;
        }
    }
    (out, len)
}

fn ansi16(idx: u8) -> u32 {
    match idx & 15 {
        0 => rgb(12, 12, 12),
        1 => rgb(197, 15, 31),
        2 => rgb(19, 161, 14),
        3 => rgb(193, 156, 0),
        4 => rgb(0, 55, 218),
        5 => rgb(136, 23, 152),
        6 => rgb(58, 150, 221),
        7 => rgb(204, 204, 204),
        8 => rgb(118, 118, 118),
        9 => rgb(231, 72, 86),
        10 => rgb(22, 198, 12),
        11 => rgb(249, 241, 165),
        12 => rgb(59, 120, 255),
        13 => rgb(180, 0, 158),
        14 => rgb(97, 214, 214),
        _ => rgb(242, 242, 242),
    }
}

fn ansi256(idx: u8) -> u32 {
    if idx < 16 {
        return ansi16(idx);
    }
    if idx < 232 {
        let n = idx - 16;
        let r = n / 36;
        let g = (n % 36) / 6;
        let b = n % 6;
        let to_u8 = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
        return rgb(to_u8(r), to_u8(g), to_u8(b));
    }
    let gray = 8 + (idx - 232) * 10;
    rgb(gray, gray, gray)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_op_feed_does_not_mark_dirty() {
        let mut buf = TerminalBuffer::new(40, 10);
        buf.feed(b"\x1b[2;3H\x1b[38;2;100;150;200mA");
        assert!(buf.is_ready_to_present());
        let gen1 = buf.generation;
        buf.clear_dirty();

        // Writing the exact same character/color at the same position must be a no-op
        buf.feed(b"\x1b[2;3H\x1b[38;2;100;150;200mA");
        assert!(!buf.is_ready_to_present());
        assert_eq!(buf.generation, gen1);
    }

    #[test]
    fn dirty_rows_track_only_changed_rows() {
        let mut buf = TerminalBuffer::new(20, 6);
        buf.clear_dirty();
        buf.feed(b"\x1b[4;5H\x1b[48;2;12;34;56mX");
        assert!(buf.is_ready_to_present());
        assert!(!buf.dirty_rows[0]);
        assert!(!buf.dirty_rows[2]);
        assert!(buf.dirty_rows[3]);
        assert!(!buf.dirty_rows[4]);
        let cell = buf.cells[3 * 20 + 4];
        assert_eq!(cell.ch, 'X');
        assert_eq!(cell.bg, rgb(12, 34, 56));
    }
}
