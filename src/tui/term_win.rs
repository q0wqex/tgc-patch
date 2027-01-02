use super::theme::Rgb;
use super::Event;
use std::io;
use std::mem::zeroed;
use std::time::Duration;

const STD_INPUT_HANDLE: u32 = -10i32 as u32;
const STD_OUTPUT_HANDLE: u32 = -11i32 as u32;
const INVALID_HANDLE_VALUE: isize = -1;

const ENABLE_PROCESSED_INPUT: u32 = 0x0001;
const ENABLE_LINE_INPUT: u32 = 0x0002;
const ENABLE_ECHO_INPUT: u32 = 0x0004;
const ENABLE_WINDOW_INPUT: u32 = 0x0008;
const ENABLE_MOUSE_INPUT: u32 = 0x0010;
const ENABLE_QUICK_EDIT_MODE: u32 = 0x0040;
const ENABLE_EXTENDED_FLAGS: u32 = 0x0080;

const KEY_EVENT: u16 = 0x0001;
const MOUSE_EVENT: u16 = 0x0002;
const WINDOW_BUFFER_SIZE_EVENT: u16 = 0x0004;

const FROM_LEFT_1ST_BUTTON_PRESSED: u32 = 0x0001;
const MOUSE_WHEELED: u32 = 0x0004;

const LEFT_CTRL_PRESSED: u32 = 0x0008;
const RIGHT_CTRL_PRESSED: u32 = 0x0004;
const SHIFT_PRESSED: u32 = 0x0010;

const WAIT_OBJECT_0: u32 = 0;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Coord {
    pub x: i16,
    pub y: i16,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct SmallRect {
    pub left: i16,
    pub top: i16,
    pub right: i16,
    pub bottom: i16,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct CharInfo {
    pub unicode_char: u16,
    pub attributes: u16,
}

#[repr(C)]
struct ConsoleScreenBufferInfo {
    size: Coord,
    cursor_pos: Coord,
    attrs: u16,
    window: SmallRect,
    max_window_size: Coord,
}

#[repr(C)]
struct ConsoleCursorInfo {
    size: u32,
    visible: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct KeyEventRecord {
    b_key_down: i32,
    repeat_count: u16,
    virtual_key_code: u16,
    virtual_scan_code: u16,
    unicode_char: u16,
    control_key_state: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MouseEventRecord {
    mouse_pos: Coord,
    button_state: u32,
    control_key_state: u32,
    event_flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct WindowBufferSizeRecord {
    size: Coord,
}

#[repr(C)]
#[derive(Clone, Copy)]
union EventUnion {
    key_event: KeyEventRecord,
    mouse_event: MouseEventRecord,
    window_buffer_size_event: WindowBufferSizeRecord,
    pad: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct InputRecord {
    event_type: u16,
    _pad: u16,
    event: EventUnion,
}

extern "system" {
    fn GetStdHandle(which: u32) -> isize;
    fn GetConsoleMode(h: isize, mode: *mut u32) -> i32;
    fn SetConsoleMode(h: isize, mode: u32) -> i32;
    fn GetConsoleScreenBufferInfo(h: isize, info: *mut ConsoleScreenBufferInfo) -> i32;
    fn ReadConsoleInputW(h: isize, buf: *mut InputRecord, len: u32, read: *mut u32) -> i32;
    fn WriteConsoleOutputW(
        h: isize,
        buf: *const CharInfo,
        buf_size: Coord,
        buf_coord: Coord,
        write_region: *mut SmallRect,
    ) -> i32;
    fn GetConsoleCursorInfo(h: isize, info: *mut ConsoleCursorInfo) -> i32;
    fn SetConsoleCursorInfo(h: isize, info: *const ConsoleCursorInfo) -> i32;
    fn SetConsoleTitleW(title: *const u16) -> i32;
    fn WaitForSingleObject(h: isize, ms: u32) -> u32;
    fn GetConsoleOutputCP() -> u32;
    fn SetConsoleOutputCP(cp: u32) -> i32;
    fn GetConsoleCP() -> u32;
    fn SetConsoleCP(cp: u32) -> i32;
    fn GetConsoleProcessList(list: *mut u32, count: u32) -> u32;
    fn SetConsoleWindowInfo(h: isize, absolute: i32, rect: *const SmallRect) -> i32;
    fn SetConsoleScreenBufferSize(h: isize, size: Coord) -> i32;
    fn CreateConsoleScreenBuffer(
        access: u32,
        share: u32,
        sec: *const u8,
        flags: u32,
        data: *const u8,
    ) -> isize;
    fn SetConsoleActiveScreenBuffer(h: isize) -> i32;
    fn CloseHandle(h: isize) -> i32;
}

const GENERIC_READ_WRITE: u32 = 0xC000_0000;
const FILE_SHARE_READ_WRITE: u32 = 0x0000_0003;
const CONSOLE_TEXTMODE_BUFFER: u32 = 1;

/// Best-effort resize only when we own the console (double-clicked exe).
unsafe fn maybe_fit_console(hout: isize, target_cols: i16, target_rows: i16) {
    let mut pids = [0u32; 4];
    if GetConsoleProcessList(pids.as_mut_ptr(), 4) != 1 {
        return;
    }
    let mut info: ConsoleScreenBufferInfo = zeroed();
    if GetConsoleScreenBufferInfo(hout, &mut info) == 0 {
        return;
    }
    let cur_w = info.window.right - info.window.left + 1;
    let cur_h = info.window.bottom - info.window.top + 1;
    let w = target_cols.min(info.max_window_size.x).max(80);
    let h = target_rows.min(info.max_window_size.y).max(24);
    if cur_w == w && cur_h == h {
        return;
    }
    let new_rect = SmallRect {
        left: 0,
        top: 0,
        right: w - 1,
        bottom: h - 1,
    };
    let new_buf = Coord { x: w, y: h };
    if cur_w < w || cur_h < h {
        let _ = SetConsoleScreenBufferSize(hout, new_buf);
        let _ = SetConsoleWindowInfo(hout, 1, &new_rect);
    } else {
        let _ = SetConsoleWindowInfo(hout, 1, &new_rect);
        let _ = SetConsoleScreenBufferSize(hout, new_buf);
    }
}

pub fn is_available() -> bool {
    unsafe {
        let hin = GetStdHandle(STD_INPUT_HANDLE);
        let hout = GetStdHandle(STD_OUTPUT_HANDLE);
        if hin == 0
            || hin == INVALID_HANDLE_VALUE
            || hout == 0
            || hout == INVALID_HANDLE_VALUE
        {
            return false;
        }
        let (mut mi, mut mo) = (0u32, 0u32);
        GetConsoleMode(hin, &mut mi) != 0 && GetConsoleMode(hout, &mut mo) != 0
    }
}

/// Windows 16-color palette matching standard Win32 conhost attributes (0..=15).
const WIN16: [Rgb; 16] = [
    Rgb(12, 12, 12),    // 0  black
    Rgb(0, 55, 218),    // 1  dark blue
    Rgb(19, 161, 14),   // 2  dark green
    Rgb(58, 150, 221),  // 3  dark cyan
    Rgb(197, 15, 31),   // 4  dark red
    Rgb(136, 23, 152),  // 5  dark magenta
    Rgb(193, 156, 0),   // 6  dark yellow / amber
    Rgb(204, 204, 204), // 7  gray
    Rgb(118, 118, 118), // 8  dark gray
    Rgb(59, 120, 255),  // 9  bright blue
    Rgb(22, 198, 12),   // 10 bright green
    Rgb(97, 214, 214),  // 11 bright cyan
    Rgb(231, 72, 86),   // 12 bright red
    Rgb(180, 0, 158),   // 13 bright magenta
    Rgb(249, 241, 165), // 14 bright yellow
    Rgb(242, 242, 242), // 15 bright white
];

pub fn rgb_to_win16(c: Rgb) -> u16 {
    // Explicit crisp mapping for our UI palette so Win7–Win11 look clean and legible.
    if c == super::theme::BG_LOG || c == super::theme::BG_WINDOW || c == super::theme::BG_PANEL {
        return 0; // black
    }
    if c == super::theme::BG_BTN_SEC || c == super::theme::BG_BTN_SEC_FOCUS || c == super::theme::BG_OPT_FOCUS {
        return 8; // dark gray
    }
    if c == super::theme::BG_TAB_ACTIVE || c == super::theme::AMBER_FILL || c == super::theme::AMBER_FOCUS {
        return 6; // amber / dark yellow
    }
    if c == super::theme::AMBER_DISABLED {
        return 8; // dark gray
    }
    if c == super::theme::AMBER_TEXT {
        return 0; // black text on amber button
    }
    if c == super::theme::TEXT_PRIMARY {
        return 15; // bright white
    }
    if c == super::theme::TEXT_MUTED || c == super::theme::BORDER_BTN_SEC {
        return 7; // gray
    }
    if c == super::theme::TEXT_DIM || c == super::theme::BORDER_SUBTLE {
        return 8; // dark gray
    }
    if c == super::theme::STATUS_OK {
        return 10; // bright green
    }
    if c == super::theme::STATUS_ERR {
        return 12; // bright red
    }
    if c == super::theme::STATUS_WARN {
        return 14; // bright yellow
    }
    let mut best = 0u16;
    let mut best_d = u32::MAX;
    for (i, p) in WIN16.iter().enumerate() {
        let dr = c.0 as i32 - p.0 as i32;
        let dg = c.1 as i32 - p.1 as i32;
        let db = c.2 as i32 - p.2 as i32;
        let d = (dr * dr + dg * dg + db * db) as u32;
        if d < best_d {
            best_d = d;
            best = i as u16;
        }
    }
    best
}

pub fn win_attr(fg: Rgb, bg: Rgb, bold: bool) -> u16 {
    let mut f = rgb_to_win16(fg);
    let b = rgb_to_win16(bg);
    if bold && f < 8 && b != f {
        // Brighten fg slightly when bold (e.g. dark yellow -> bright yellow on dark bg)
        if f == 6 && b == 0 {
            f = 14;
        } else if f == 7 {
            f = 15;
        }
    }
    if f == b {
        // Guarantee readability even if fg/bg collide on 16-color map.
        f = if b == 0 || b == 8 { 15 } else { 0 };
    }
    f | (b << 4)
}

pub struct Term {
    hin: isize,
    orig_hout: isize,
    alt_hout: isize,
    orig_in_mode: u32,
    orig_out_cp: u32,
    orig_in_cp: u32,
    orig_cursor: ConsoleCursorInfo,
    last_left_down: bool,
    last_size: (u16, u16),
    pending_surrogate: Option<u16>,
}

impl Term {
    pub fn enter() -> io::Result<Self> {
        unsafe {
            let hin = GetStdHandle(STD_INPUT_HANDLE);
            let orig_hout = GetStdHandle(STD_OUTPUT_HANDLE);
            if hin == 0
                || hin == INVALID_HANDLE_VALUE
                || orig_hout == 0
                || orig_hout == INVALID_HANDLE_VALUE
            {
                return Err(io::Error::new(
                    io::ErrorKind::Other,
                    "No console handles available",
                ));
            }
            let mut orig_in_mode = 0u32;
            if GetConsoleMode(hin, &mut orig_in_mode) == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::Other,
                    "stdin is not a console",
                ));
            }
            let orig_out_cp = GetConsoleOutputCP();
            let orig_in_cp = GetConsoleCP();
            let _ = SetConsoleOutputCP(65001);
            let _ = SetConsoleCP(65001);

            let alt_hout = CreateConsoleScreenBuffer(
                GENERIC_READ_WRITE,
                FILE_SHARE_READ_WRITE,
                std::ptr::null(),
                CONSOLE_TEXTMODE_BUFFER,
                std::ptr::null(),
            );
            if alt_hout == 0 || alt_hout == INVALID_HANDLE_VALUE {
                return Err(io::Error::new(
                    io::ErrorKind::Other,
                    "Failed to create alternate console buffer",
                ));
            }
            let _ = SetConsoleActiveScreenBuffer(alt_hout);
            maybe_fit_console(alt_hout, 80, 24);

            let mut orig_cursor = ConsoleCursorInfo { size: 25, visible: 1 };
            let _ = GetConsoleCursorInfo(alt_hout, &mut orig_cursor);
            let hidden = ConsoleCursorInfo {
                size: orig_cursor.size.max(1),
                visible: 0,
            };
            let _ = SetConsoleCursorInfo(alt_hout, &hidden);

            let new_in = (orig_in_mode
                & !(ENABLE_LINE_INPUT
                    | ENABLE_ECHO_INPUT
                    | ENABLE_PROCESSED_INPUT
                    | ENABLE_QUICK_EDIT_MODE))
                | ENABLE_EXTENDED_FLAGS
                | ENABLE_MOUSE_INPUT
                | ENABLE_WINDOW_INPUT;
            let _ = SetConsoleMode(hin, new_in);

            let mut term = Self {
                hin,
                orig_hout,
                alt_hout,
                orig_in_mode,
                orig_out_cp,
                orig_in_cp,
                orig_cursor,
                last_left_down: false,
                last_size: (80, 24),
                pending_surrogate: None,
            };
            term.last_size = term.size();
            Ok(term)
        }
    }

    pub fn set_title(&self, title: &str) {
        let mut wide: Vec<u16> = title.encode_utf16().collect();
        wide.push(0);
        unsafe {
            let _ = SetConsoleTitleW(wide.as_ptr());
        }
    }

    pub fn size(&self) -> (u16, u16) {
        unsafe {
            let mut info: ConsoleScreenBufferInfo = zeroed();
            if GetConsoleScreenBufferInfo(self.alt_hout, &mut info) != 0 {
                let cols = (info.window.right - info.window.left + 1).max(1) as u16;
                let rows = (info.window.bottom - info.window.top + 1).max(1) as u16;
                return (cols, rows);
            }
        }
        (80, 24)
    }

    pub fn write_cells(&self, cells: &[CharInfo], cols: u16, rows: u16) {
        if cols == 0 || rows == 0 {
            return;
        }
        unsafe {
            let mut rect = SmallRect {
                left: 0,
                top: 0,
                right: (cols - 1) as i16,
                bottom: (rows - 1) as i16,
            };
            let size = Coord {
                x: cols as i16,
                y: rows as i16,
            };
            let origin = Coord { x: 0, y: 0 };
            let _ = WriteConsoleOutputW(
                self.alt_hout,
                cells.as_ptr(),
                size,
                origin,
                &mut rect,
            );
        }
    }

    fn window_origin(&self) -> (i16, i16) {
        unsafe {
            let mut info: ConsoleScreenBufferInfo = zeroed();
            if GetConsoleScreenBufferInfo(self.alt_hout, &mut info) != 0 {
                return (info.window.left, info.window.top);
            }
        }
        (0, 0)
    }

    pub fn poll_event(&mut self, timeout: Duration) -> Option<Event> {
        let ms = timeout.as_millis().min(u32::MAX as u128) as u32;
        unsafe {
            if WaitForSingleObject(self.hin, ms) != WAIT_OBJECT_0 {
                return None;
            }
            let mut rec: InputRecord = zeroed();
            let mut read = 0u32;
            if ReadConsoleInputW(self.hin, &mut rec, 1, &mut read) == 0 || read == 0 {
                return None;
            }
            match rec.event_type {
                KEY_EVENT => {
                    let k = rec.event.key_event;
                    if k.b_key_down == 0 {
                        return None;
                    }
                    let ctrl = (k.control_key_state
                        & (LEFT_CTRL_PRESSED | RIGHT_CTRL_PRESSED))
                        != 0;
                    let shift = (k.control_key_state & SHIFT_PRESSED) != 0;
                    if ctrl && (k.virtual_key_code == b'C' as u16 || k.unicode_char == 3) {
                        return Some(Event::Quit);
                    }
                    match k.virtual_key_code {
                        0x26 => Some(Event::Up),
                        0x28 => Some(Event::Down),
                        0x25 => Some(Event::Left),
                        0x27 => Some(Event::Right),
                        0x09 => {
                            if shift {
                                Some(Event::BackTab)
                            } else {
                                Some(Event::Tab)
                            }
                        }
                        0x0D => Some(Event::Enter),
                        0x08 => Some(Event::Backspace),
                        0x1B => Some(Event::Esc),
                        0x21 => Some(Event::PageUp),
                        0x22 => Some(Event::PageDown),
                        0x20 => Some(Event::Space),
                        _ => {
                            let u = k.unicode_char;
                            if u == 0 {
                                return None;
                            }
                            if (0xD800..=0xDBFF).contains(&u) {
                                self.pending_surrogate = Some(u);
                                return None;
                            }
                            if let Some(hi) = self.pending_surrogate.take() {
                                if (0xDC00..=0xDFFF).contains(&u) {
                                    let code = 0x10000
                                        + (((hi as u32 - 0xD800) << 10)
                                            | (u as u32 - 0xDC00));
                                    return char::from_u32(code).map(Event::Char);
                                }
                            }
                            if u < 0x20 {
                                None
                            } else {
                                char::from_u32(u as u32).map(Event::Char)
                            }
                        }
                    }
                }
                MOUSE_EVENT => {
                    let m = rec.event.mouse_event;
                    if m.event_flags == MOUSE_WHEELED {
                        let delta = (m.button_state >> 16) as i16;
                        return if delta > 0 {
                            Some(Event::WheelUp)
                        } else if delta < 0 {
                            Some(Event::WheelDown)
                        } else {
                            None
                        };
                    }
                    if m.event_flags == 0 {
                        let down = (m.button_state & FROM_LEFT_1ST_BUTTON_PRESSED) != 0;
                        let pressed = down && !self.last_left_down;
                        self.last_left_down = down;
                        if pressed {
                            let (ox, oy) = self.window_origin();
                            let col = (m.mouse_pos.x - ox).max(0) as u16;
                            let row = (m.mouse_pos.y - oy).max(0) as u16;
                            return Some(Event::Click { col, row });
                        }
                    }
                    None
                }
                WINDOW_BUFFER_SIZE_EVENT => {
                    let cur = self.size();
                    if cur != self.last_size {
                        self.last_size = cur;
                        Some(Event::Resize)
                    } else {
                        None
                    }
                }
                _ => None,
            }
        }
    }
}

impl Drop for Term {
    fn drop(&mut self) {
        unsafe {
            let _ = SetConsoleCursorInfo(self.alt_hout, &self.orig_cursor);
            let _ = SetConsoleActiveScreenBuffer(self.orig_hout);
            let _ = CloseHandle(self.alt_hout);
            let _ = SetConsoleMode(self.hin, self.orig_in_mode);
            if self.orig_out_cp != 0 {
                let _ = SetConsoleOutputCP(self.orig_out_cp);
            }
            if self.orig_in_cp != 0 {
                let _ = SetConsoleCP(self.orig_in_cp);
            }
        }
    }
}
