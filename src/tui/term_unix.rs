use super::Event;
use std::io::{self, Write};
use std::time::Duration;

const STDIN_FD: i32 = 0;
const STDOUT_FD: i32 = 1;
const TCSANOW: i32 = 0;
const POLLIN: i16 = 1;
const TIOCGWINSZ: usize = 0x4008_7468;

#[repr(C, align(8))]
#[derive(Clone, Copy)]
struct Termios([u8; 128]);

#[repr(C)]
struct PollFd {
    fd: i32,
    events: i16,
    revents: i16,
}

#[repr(C)]
struct WinSize {
    ws_row: u16,
    ws_col: u16,
    ws_xpixel: u16,
    ws_ypixel: u16,
}

extern "C" {
    fn isatty(fd: i32) -> i32;
    fn tcgetattr(fd: i32, termios: *mut Termios) -> i32;
    fn tcsetattr(fd: i32, optional_actions: i32, termios: *const Termios) -> i32;
    fn cfmakeraw(termios: *mut Termios);
    fn poll(fds: *mut PollFd, nfds: usize, timeout: i32) -> i32;
    fn read(fd: i32, buf: *mut u8, count: usize) -> isize;
    fn ioctl(fd: i32, request: usize, ...) -> i32;
}

pub fn is_available() -> bool {
    unsafe { isatty(STDIN_FD) != 0 && isatty(STDOUT_FD) != 0 }
}

pub fn supports_truecolor() -> bool {
    if let Ok(ct) = std::env::var("COLORTERM") {
        if ct.contains("truecolor") || ct.contains("24bit") {
            return true;
        }
    }
    if let Ok(tp) = std::env::var("TERM_PROGRAM") {
        if tp == "Apple_Terminal" {
            return false;
        }
        if matches!(
            tp.as_str(),
            "iTerm.app" | "vscode" | "WezTerm" | "Hyper" | "ghostty"
        ) {
            return true;
        }
    }
    false
}

pub struct Term {
    orig: Termios,
    last_size: (u16, u16),
}

impl Term {
    pub fn enter() -> io::Result<Self> {
        unsafe {
            if isatty(STDIN_FD) == 0 || isatty(STDOUT_FD) == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::Other,
                    "stdin/stdout is not a tty",
                ));
            }
            let mut orig = Termios([0u8; 128]);
            if tcgetattr(STDIN_FD, &mut orig) != 0 {
                return Err(io::Error::last_os_error());
            }
            let mut raw = orig;
            cfmakeraw(&mut raw);
            if tcsetattr(STDIN_FD, TCSANOW, &raw) != 0 {
                return Err(io::Error::last_os_error());
            }
            let mut out = io::stdout();
            let _ = out.write_all(b"\x1b[?1049h\x1b[?25l\x1b[?1000h\x1b[?1006h\x1b[2J");
            let _ = out.flush();
            let s = Self::query_size();
            Ok(Self { orig, last_size: s })
        }
    }

    pub fn set_title(&self, title: &str) {
        let mut out = io::stdout();
        let _ = write!(out, "\x1b]0;{title}\x07");
        let _ = out.flush();
    }

    fn query_size() -> (u16, u16) {
        unsafe {
            let mut ws = WinSize {
                ws_row: 0,
                ws_col: 0,
                ws_xpixel: 0,
                ws_ypixel: 0,
            };
            if ioctl(STDOUT_FD, TIOCGWINSZ, &mut ws as *mut WinSize) == 0
                && ws.ws_col > 0
                && ws.ws_row > 0
            {
                return (ws.ws_col, ws.ws_row);
            }
        }
        (80, 24)
    }

    pub fn size(&self) -> (u16, u16) {
        Self::query_size()
    }

    fn read_byte_timeout(timeout_ms: i32) -> Option<u8> {
        unsafe {
            let mut pfd = PollFd {
                fd: STDIN_FD,
                events: POLLIN,
                revents: 0,
            };
            let r = poll(&mut pfd, 1, timeout_ms);
            if r <= 0 {
                return None;
            }
            let mut b = 0u8;
            if read(STDIN_FD, &mut b, 1) == 1 {
                Some(b)
            } else {
                None
            }
        }
    }

    pub fn poll_event(&mut self, timeout: Duration) -> Option<Event> {
        let ms = timeout.as_millis().min(i32::MAX as u128) as i32;
        let Some(b) = Self::read_byte_timeout(ms) else {
            let cur = Self::query_size();
            if cur != self.last_size {
                self.last_size = cur;
                return Some(Event::Resize);
            }
            return None;
        };
        match b {
            3 => Some(Event::Quit),
            b'\r' | b'\n' => Some(Event::Enter),
            b'\t' => Some(Event::Tab),
            b' ' => Some(Event::Space),
            0x7F | 0x08 => Some(Event::Backspace),
            0x1B => {
                let Some(next) = Self::read_byte_timeout(25) else {
                    return Some(Event::Esc);
                };
                if next != b'[' && next != b'O' {
                    return Some(Event::Esc);
                }
                let mut seq = Vec::with_capacity(24);
                while seq.len() < 32 {
                    let Some(c) = Self::read_byte_timeout(15) else {
                        break;
                    };
                    seq.push(c);
                    if (0x40..=0x7E).contains(&c) {
                        break;
                    }
                }
                parse_csi(&seq)
            }
            b if b < 0x20 => None,
            b if b < 0x80 => Some(Event::Char(b as char)),
            lead => {
                let needed = if lead & 0xE0 == 0xC0 {
                    1
                } else if lead & 0xF0 == 0xE0 {
                    2
                } else if lead & 0xF8 == 0xF0 {
                    3
                } else {
                    return None;
                };
                let mut bytes = vec![lead];
                for _ in 0..needed {
                    bytes.push(Self::read_byte_timeout(15)?);
                }
                std::str::from_utf8(&bytes)
                    .ok()
                    .and_then(|s| s.chars().next())
                    .map(Event::Char)
            }
        }
    }
}

fn parse_csi(seq: &[u8]) -> Option<Event> {
    let last = *seq.last()?;
    if seq.starts_with(b"<") {
        let body = std::str::from_utf8(&seq[1..seq.len() - 1]).ok()?;
        let mut parts = body.split(';');
        let btn: u32 = parts.next()?.parse().ok()?;
        let x: u16 = parts.next()?.parse().ok()?;
        let y: u16 = parts.next()?.parse().ok()?;
        if last != b'M' {
            return None;
        }
        return match btn {
            0 => Some(Event::Click {
                col: x.saturating_sub(1),
                row: y.saturating_sub(1),
            }),
            64 => Some(Event::WheelUp),
            65 => Some(Event::WheelDown),
            _ => None,
        };
    }
    match last {
        b'A' => Some(Event::Up),
        b'B' => Some(Event::Down),
        b'C' => Some(Event::Right),
        b'D' => Some(Event::Left),
        b'Z' => Some(Event::BackTab),
        b'~' => {
            let s = std::str::from_utf8(&seq[..seq.len() - 1]).ok()?;
            match s {
                "5" => Some(Event::PageUp),
                "6" => Some(Event::PageDown),
                _ => None,
            }
        }
        _ => None,
    }
}

impl Drop for Term {
    fn drop(&mut self) {
        let mut out = io::stdout();
        let _ = out.write_all(b"\x1b[0m\x1b[?25h\x1b[?1006l\x1b[?1000l\x1b[?1049l");
        let _ = out.flush();
        unsafe {
            let _ = tcsetattr(STDIN_FD, TCSANOW, &self.orig);
        }
    }
}
