//! Zero-dependency cross-platform retro TUI front-end.
//! Works on Windows (Console API + VT100) and macOS (termios + ANSI + SGR mouse).
//! Patch logic stays in CLI mode: every action re-launches this executable with
//! matching flags and streams stdout/stderr into the live log area.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

// ============================================================================
// Palette & Brand
// ============================================================================

#[derive(Clone, Copy, PartialEq, Eq)]
struct Rgb(u8, u8, u8);

const BG_WINDOW: Rgb = Rgb(29, 29, 28);
const BG_PANEL: Rgb = Rgb(35, 35, 33);
const BG_LOG: Rgb = Rgb(20, 20, 19);
const BG_BTN_SEC: Rgb = Rgb(44, 44, 41);
const BG_BTN_SEC_FOCUS: Rgb = Rgb(62, 60, 55);
const BG_OPT_FOCUS: Rgb = Rgb(48, 45, 39);

const BORDER_SUBTLE: Rgb = Rgb(68, 68, 64);
const BORDER_BTN_SEC: Rgb = Rgb(96, 95, 90);

const TEXT_PRIMARY: Rgb = Rgb(225, 223, 216);
const TEXT_MUTED: Rgb = Rgb(148, 146, 140);
const TEXT_DIM: Rgb = Rgb(112, 110, 104);

const STATUS_OK: Rgb = Rgb(127, 184, 110);
const STATUS_ERR: Rgb = Rgb(214, 108, 94);
const STATUS_WARN: Rgb = Rgb(216, 168, 78);

const AMBER_FILL: Rgb = Rgb(220, 125, 22);
const AMBER_FOCUS: Rgb = Rgb(240, 150, 44);
const AMBER_DISABLED: Rgb = Rgb(92, 68, 40);
const AMBER_FRAME: Rgb = Rgb(216, 212, 203);
const AMBER_TEXT: Rgb = Rgb(22, 18, 14);

// 15x14 symmetric pixel-art turtle icon (rendered with half-blocks: 15x7 cells)
const TURTLE_SPRITE: &[&str] = &[
    "......###......",
    ".....#####.....",
    ".##...###...##.",
    "####.#####.####",
    ".###.#.#.#.###.",
    "..##.#####.##..",
    "..###.#.#.###..",
    "..#.##.#.##.#..",
    "..###.#.#.###..",
    "..##.#####.##..",
    ".###.#.#.#.###.",
    ".###.#####.###.",
    ".##...###...##.",
    ".......#.......",
];

// ============================================================================
// Patch Options — positive, recommended-enabled-by-default mental model
// ============================================================================

struct OptSpec {
    title: &'static str,
    desc: &'static str,
    default_on: bool,
    /// CLI flag emitted when the option is turned OFF (for `default_on: true`).
    flag_when_off: &'static str,
    /// CLI flag emitted when the option is turned ON (for `default_on: false`).
    flag_when_on: &'static str,
    recommended: bool,
    windows_only: bool,
}

impl OptSpec {
    const fn is_supported(&self) -> bool {
        !(self.windows_only && cfg!(target_os = "macos"))
    }
}

const OPTS: [OptSpec; 11] = [
    OptSpec {
        title: "Облегчить архив (Slim)",
        desc: "Вырезает неиспользуемые dev-пакеты и старые ES5-скрипты из app.asar (~217 → ~50 МБ). Ускоряет запуск.",
        default_on: true,
        flag_when_off: "--no-slim",
        flag_when_on: "",
        recommended: true,
        windows_only: false,
    },
    OptSpec {
        title: "Закрывать игру перед патчем",
        desc: "Если Tortuga Game Club запущен, патчер сам аккуратно закроет его, чтобы app.asar не был заблокирован.",
        default_on: true,
        flag_when_off: "--no-close-tgc",
        flag_when_on: "",
        recommended: true,
        windows_only: false,
    },
    OptSpec {
        title: "HTTP/2 для ассетов",
        desc: "Загружает ресурсы комнат и одежды по HTTP/2 в одном соединении (с автооткатом на HTTP/1.1). Быстрее загрузка.",
        default_on: true,
        flag_when_off: "--no-http2",
        flag_when_on: "",
        recommended: true,
        windows_only: false,
    },
    OptSpec {
        title: "Авто-приоритет Flash и GPU",
        desc: "Повышает приоритет процессов Flash (High) и GPU (AboveNormal). Удерживает игру на быстрых ядрах процессора.",
        default_on: true,
        flag_when_off: "--no-auto-priority",
        flag_when_on: "",
        recommended: true,
        windows_only: true,
    },
    OptSpec {
        title: "Скрывать лаунчер в игре",
        desc: "Прячет окно лаунчера во время игры, убирая анимацию баннеров и лишнюю нагрузку. При выходе окно возвращается.",
        default_on: true,
        flag_when_off: "--no-hide-launcher",
        flag_when_on: "",
        recommended: true,
        windows_only: false,
    },
    OptSpec {
        title: "Без фоновых проверок (6 мин)",
        desc: "Отключает только опрос обновлений каждые 6 минут. Проверка при запуске остаётся — обновления будут приходить.",
        default_on: true,
        flag_when_off: "--no-quiet-updater",
        flag_when_on: "",
        recommended: true,
        windows_only: false,
    },
    OptSpec {
        title: "Масштаб интерфейса 1:1",
        desc: "Задаёт force-device-scale-factor=1. Повышает FPS при масштабе Windows 125–200%. Отключите, если на 4K мелко.",
        default_on: true,
        flag_when_off: "--no-dpi",
        flag_when_on: "",
        recommended: true,
        windows_only: true,
    },
    OptSpec {
        title: "Фикс друзей VK (отд. токен)",
        desc: "Чинит загрузку друзей и соседей из VK: один раз запросит доп. вход (friends.get), основной вход не трогает.",
        default_on: true,
        flag_when_off: "--no-vk-friends-token",
        flag_when_on: "",
        recommended: true,
        windows_only: false,
    },
    OptSpec {
        title: "Облегчить дронов",
        desc: "Упрощает VipDrone.swf (4 МБ → 0.6 МБ): убирает blendMode=layer, замораживает циклы анимаций и включает cacheAsBitmap.",
        default_on: true,
        flag_when_off: "--no-lite-drones",
        flag_when_on: "",
        recommended: true,
        windows_only: false,
    },
    OptSpec {
        title: "Фикс утечек SWF и кэша",
        desc: "Чинит утечки setTimeout и форк-бомбы в SWF, вырезает лишние объекты со сцены библиотек /swf/ и ограничивает кэш скелетов (100 → 6).",
        default_on: true,
        flag_when_off: "--no-fix-swf-timers",
        flag_when_on: "",
        recommended: true,
        windows_only: false,
    },
    OptSpec {
        title: "Скрыть пустые уведомления",
        desc: "Отключает информационные пустышки без кнопок: вход друзей, «запрос на крафт создан», подарки/покупки, питомцы, аренда и т.п. Предупреждения, модерация и кнопки не затрагиваются.",
        default_on: false,
        flag_when_off: "",
        flag_when_on: "--hide-info-notifs",
        recommended: false,
        windows_only: false,
    },
];

// ============================================================================
// Events & Platform Terminal Abstraction
// ============================================================================

enum Event {
    Up,
    Down,
    Left,
    Right,
    Tab,
    BackTab,
    Enter,
    Space,
    Backspace,
    Esc,
    PageUp,
    PageDown,
    Char(char),
    Click { col: u16, row: u16 },
    WheelUp,
    WheelDown,
    Resize,
    Quit,
}

#[cfg(windows)]
mod term {
    use super::Event;
    use std::io::{self, Write};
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

    const ENABLE_VIRTUAL_TERMINAL_PROCESSING: u32 = 0x0004;
    const DISABLE_NEWLINE_AUTO_RETURN: u32 = 0x0008;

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
    struct Coord {
        x: i16,
        y: i16,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct SmallRect {
        left: i16,
        top: i16,
        right: i16,
        bottom: i16,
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
        fn WaitForSingleObject(h: isize, ms: u32) -> u32;
        fn GetConsoleOutputCP() -> u32;
        fn SetConsoleOutputCP(cp: u32) -> i32;
        fn GetConsoleCP() -> u32;
        fn SetConsoleCP(cp: u32) -> i32;
        fn GetConsoleProcessList(list: *mut u32, count: u32) -> u32;
        fn SetConsoleWindowInfo(h: isize, absolute: i32, rect: *const SmallRect) -> i32;
        fn SetConsoleScreenBufferSize(h: isize, size: Coord) -> i32;
    }

    /// Best-effort resize only when we own the console (double-clicked exe).
    /// Never shrinks an existing terminal session and ignores failures (e.g. Windows Terminal).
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
        let w = target_cols.min(info.max_window_size.x).max(40);
        let h = target_rows.min(info.max_window_size.y).max(16);
        if cur_w <= w && cur_h <= h {
            return;
        }
        let new_rect = SmallRect {
            left: 0,
            top: 0,
            right: w - 1,
            bottom: h - 1,
        };
        let new_buf = Coord { x: w, y: h };
        if cur_w > w || cur_h > h {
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
            if GetConsoleMode(hin, &mut mi) == 0 || GetConsoleMode(hout, &mut mo) == 0 {
                return false;
            }
            // Legacy Windows 7/8/8.1 conhost does not support VT100/ANSI output;
            // fall back cleanly to CLI mode instead of printing raw escape codes.
            if (mo & ENABLE_VIRTUAL_TERMINAL_PROCESSING) == 0 {
                if SetConsoleMode(hout, mo | ENABLE_VIRTUAL_TERMINAL_PROCESSING) == 0 {
                    return false;
                }
                let _ = SetConsoleMode(hout, mo);
            }
            true
        }
    }

    pub fn supports_truecolor() -> bool {
        if let Ok(ct) = std::env::var("COLORTERM") {
            if ct.contains("truecolor") || ct.contains("24bit") {
                return true;
            }
        }
        // Windows 10/11 ConPTY & Windows Terminal support 24-bit color when VT is enabled.
        true
    }

    pub struct Term {
        hin: isize,
        hout: isize,
        orig_in_mode: u32,
        orig_out_mode: u32,
        orig_out_cp: u32,
        orig_in_cp: u32,
        last_left_down: bool,
        last_size: (u16, u16),
        pending_surrogate: Option<u16>,
    }

    impl Term {
        pub fn enter() -> io::Result<Self> {
            unsafe {
                let hin = GetStdHandle(STD_INPUT_HANDLE);
                let hout = GetStdHandle(STD_OUTPUT_HANDLE);
                if hin == 0
                    || hin == INVALID_HANDLE_VALUE
                    || hout == 0
                    || hout == INVALID_HANDLE_VALUE
                {
                    return Err(io::Error::new(
                        io::ErrorKind::Other,
                        "No console handles available",
                    ));
                }
                let (mut orig_in_mode, mut orig_out_mode) = (0u32, 0u32);
                if GetConsoleMode(hin, &mut orig_in_mode) == 0
                    || GetConsoleMode(hout, &mut orig_out_mode) == 0
                {
                    return Err(io::Error::new(
                        io::ErrorKind::Other,
                        "stdout/stdin is not a console",
                    ));
                }
                let orig_out_cp = GetConsoleOutputCP();
                let orig_in_cp = GetConsoleCP();
                let _ = SetConsoleOutputCP(65001);
                let _ = SetConsoleCP(65001);
                maybe_fit_console(hout, 78, 25);

                let new_out = orig_out_mode
                    | ENABLE_VIRTUAL_TERMINAL_PROCESSING
                    | DISABLE_NEWLINE_AUTO_RETURN;
                if SetConsoleMode(hout, new_out) == 0
                    && SetConsoleMode(hout, orig_out_mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING) == 0
                {
                    return Err(io::Error::new(
                        io::ErrorKind::Unsupported,
                        "Console does not support VT100/ANSI (use --cli mode on Windows 7/8.1)",
                    ));
                }

                let new_in = (orig_in_mode
                    & !(ENABLE_LINE_INPUT
                        | ENABLE_ECHO_INPUT
                        | ENABLE_PROCESSED_INPUT
                        | ENABLE_QUICK_EDIT_MODE))
                    | ENABLE_EXTENDED_FLAGS
                    | ENABLE_MOUSE_INPUT
                    | ENABLE_WINDOW_INPUT;
                let _ = SetConsoleMode(hin, new_in);

                let mut out = io::stdout();
                let _ = out.write_all(b"\x1b[?1049h\x1b[?25l\x1b[2J");
                let _ = out.flush();

                let mut term = Self {
                    hin,
                    hout,
                    orig_in_mode,
                    orig_out_mode,
                    orig_out_cp,
                    orig_in_cp,
                    last_left_down: false,
                    last_size: (80, 24),
                    pending_surrogate: None,
                };
                term.last_size = term.size();
                Ok(term)
            }
        }

        pub fn size(&self) -> (u16, u16) {
            unsafe {
                let mut info: ConsoleScreenBufferInfo = zeroed();
                if GetConsoleScreenBufferInfo(self.hout, &mut info) != 0 {
                    let cols = (info.window.right - info.window.left + 1).max(1) as u16;
                    let rows = (info.window.bottom - info.window.top + 1).max(1) as u16;
                    return (cols, rows);
                }
            }
            (80, 24)
        }

        fn window_origin(&self) -> (i16, i16) {
            unsafe {
                let mut info: ConsoleScreenBufferInfo = zeroed();
                if GetConsoleScreenBufferInfo(self.hout, &mut info) != 0 {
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
            let mut out = io::stdout();
            let _ = out.write_all(b"\x1b[0m\x1b[?25h\x1b[?1049l");
            let _ = out.flush();
            unsafe {
                let _ = SetConsoleMode(self.hin, self.orig_in_mode);
                let _ = SetConsoleMode(self.hout, self.orig_out_mode);
                if self.orig_out_cp != 0 {
                    let _ = SetConsoleOutputCP(self.orig_out_cp);
                }
                if self.orig_in_cp != 0 {
                    let _ = SetConsoleCP(self.orig_in_cp);
                }
            }
        }
    }
}

#[cfg(unix)]
mod term {
    use super::Event;
    use std::io::{self, Write};
    use std::time::Duration;

    const STDIN_FD: i32 = 0;
    const STDOUT_FD: i32 = 1;
    const TCSANOW: i32 = 0;
    const POLLIN: i16 = 1;

    const TIOCGWINSZ: usize = 0x4008_7468;

    /// Opaque 8-byte-aligned buffer large enough for `struct termios` on Linux/macOS/BSD.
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
                // Alt screen, hide cursor, enable SGR mouse reporting (clicks + wheel).
                let _ = out.write_all(b"\x1b[?1049h\x1b[?25l\x1b[?1000h\x1b[?1006h\x1b[2J");
                let _ = out.flush();
                let s = Self::query_size();
                Ok(Self { orig, last_size: s })
            }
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
                3 => Some(Event::Quit), // Ctrl+C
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
        // SGR mouse: `<btn;col;rowM` (press) or `m` (release)
        if seq.first() == Some(&b'<') {
            if last != b'M' {
                return None;
            }
            let body = std::str::from_utf8(&seq[1..seq.len() - 1]).ok()?;
            let mut parts = body.split(';');
            let btn: u16 = parts.next()?.parse().ok()?;
            let col: u16 = parts.next()?.parse().ok()?;
            let row: u16 = parts.next()?.parse().ok()?;
            return match btn {
                0 => Some(Event::Click {
                    col: col.saturating_sub(1),
                    row: row.saturating_sub(1),
                }),
                64 => Some(Event::WheelUp),
                65 => Some(Event::WheelDown),
                _ => None,
            };
        }
        match seq {
            [b'A'] => Some(Event::Up),
            [b'B'] => Some(Event::Down),
            [b'C'] => Some(Event::Right),
            [b'D'] => Some(Event::Left),
            [b'Z'] => Some(Event::BackTab),
            [b'5', b'~'] => Some(Event::PageUp),
            [b'6', b'~'] => Some(Event::PageDown),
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
}

pub fn available() -> bool {
    term::is_available()
}

// ============================================================================
// Cell-Buffered Diffing ANSI Renderer & Color Helpers
// ============================================================================

#[derive(Clone, Copy, PartialEq, Eq)]
struct Cell {
    ch: char,
    fg: Rgb,
    bg: Rgb,
    bold: bool,
}

struct Canvas {
    buf: String,
    cells: Vec<Cell>,
    prev_cells: Vec<Cell>,
    truecolor: bool,
    cols: u16,
    rows: u16,
}

impl Canvas {
    fn new(cols: u16, rows: u16, truecolor: bool) -> Self {
        let len = (cols as usize) * (rows as usize);
        let blank = Cell {
            ch: ' ',
            fg: TEXT_PRIMARY,
            bg: BG_WINDOW,
            bold: false,
        };
        Self {
            buf: String::with_capacity(len * 4),
            cells: vec![blank; len],
            prev_cells: Vec::new(),
            truecolor,
            cols,
            rows,
        }
    }

    fn begin(&mut self, bg: Rgb) {
        let blank = Cell {
            ch: ' ',
            fg: TEXT_PRIMARY,
            bg,
            bold: false,
        };
        self.cells.fill(blank);
    }

    fn goto(&mut self, col: u16, row: u16) {
        use std::fmt::Write;
        let _ = write!(self.buf, "\x1b[{};{}H", row + 1, col + 1);
    }

    fn set_fg(&mut self, c: Rgb) {
        use std::fmt::Write;
        if self.truecolor {
            let _ = write!(self.buf, "\x1b[38;2;{};{};{}m", c.0, c.1, c.2);
        } else {
            let _ = write!(self.buf, "\x1b[38;5;{}m", rgb_to_256(c));
        }
    }

    fn set_bg(&mut self, c: Rgb) {
        use std::fmt::Write;
        if self.truecolor {
            let _ = write!(self.buf, "\x1b[48;2;{};{};{}m", c.0, c.1, c.2);
        } else {
            let _ = write!(self.buf, "\x1b[48;5;{}m", rgb_to_256(c));
        }
    }

    fn bold(&mut self, on: bool) {
        self.buf.push_str(if on { "\x1b[1m" } else { "\x1b[22m" });
    }

    fn put(&mut self, col: u16, row: u16, fg: Rgb, bg: Rgb, is_bold: bool, text: &str) {
        if row >= self.rows || col >= self.cols {
            return;
        }
        let max_chars = (self.cols - col) as usize;
        let base = (row as usize) * (self.cols as usize) + (col as usize);
        for (i, ch) in text.chars().enumerate() {
            if i >= max_chars {
                break;
            }
            self.cells[base + i] = Cell {
                ch,
                fg,
                bg,
                bold: is_bold,
            };
        }
    }

    fn fill(&mut self, col: u16, row: u16, w: u16, bg: Rgb) {
        if row >= self.rows || col >= self.cols || w == 0 {
            return;
        }
        let w = w.min(self.cols - col) as usize;
        let base = (row as usize) * (self.cols as usize) + (col as usize);
        for cell in &mut self.cells[base..base + w] {
            cell.ch = ' ';
            cell.bg = bg;
            cell.bold = false;
        }
    }

    fn draw_box(&mut self, x: u16, y: u16, w: u16, h: u16, fg: Rgb, bg: Rgb) {
        if w < 2 || h < 2 {
            return;
        }
        let mut top = String::with_capacity(w as usize * 3);
        top.push('┌');
        for _ in 0..w - 2 {
            top.push('─');
        }
        top.push('┐');
        self.put(x, y, fg, bg, false, &top);

        let mut bot = String::with_capacity(w as usize * 3);
        bot.push('└');
        for _ in 0..w - 2 {
            bot.push('─');
        }
        bot.push('┘');
        self.put(x, y + h - 1, fg, bg, false, &bot);

        for r in (y + 1)..(y + h - 1) {
            self.put(x, r, fg, bg, false, "│");
            self.fill(x + 1, r, w - 2, bg);
            self.put(x + w - 1, r, fg, bg, false, "│");
        }
    }

    fn hline(&mut self, x: u16, y: u16, w: u16, fg: Rgb, bg: Rgb) {
        let s: String = std::iter::repeat('─').take(w as usize).collect();
        self.put(x, y, fg, bg, false, &s);
    }

    /// Builds a minimal ANSI diff wrapped in DEC synchronized output (`?2026h`/`?2026l`).
    /// Returns true if anything changed since the previous frame.
    fn build_diff(&mut self) -> bool {
        let full = self.prev_cells.len() != self.cells.len();
        if !full && self.prev_cells == self.cells {
            return false;
        }
        self.buf.clear();
        // Synchronized update prevents mid-frame tearing in Windows Terminal / modern terminals.
        self.buf.push_str("\x1b[?2026h");

        let cols = self.cols as usize;
        let mut cur_fg: Option<Rgb> = None;
        let mut cur_bg: Option<Rgb> = None;
        let mut cur_bold: Option<bool> = None;
        let mut cur_pos: Option<(u16, u16)> = None;

        for r in 0..self.rows {
            let row_start = (r as usize) * cols;
            for c in 0..self.cols {
                let idx = row_start + (c as usize);
                let cell = self.cells[idx];
                if !full && self.prev_cells[idx] == cell {
                    continue;
                }
                if cur_pos != Some((c, r)) {
                    self.goto(c, r);
                }
                if cur_fg != Some(cell.fg) {
                    self.set_fg(cell.fg);
                    cur_fg = Some(cell.fg);
                }
                if cur_bg != Some(cell.bg) {
                    self.set_bg(cell.bg);
                    cur_bg = Some(cell.bg);
                }
                if cur_bold != Some(cell.bold) {
                    self.bold(cell.bold);
                    cur_bold = Some(cell.bold);
                }
                self.buf.push(cell.ch);
                cur_pos = Some((c + 1, r));
            }
        }

        self.buf.push_str("\x1b[?2026l");
        self.prev_cells.clone_from(&self.cells);
        true
    }

    fn flush(&mut self) -> io::Result<()> {
        if !self.build_diff() {
            return Ok(());
        }
        let mut out = io::stdout().lock();
        out.write_all(self.buf.as_bytes())?;
        out.flush()
    }
}

fn rgb_to_256(c: Rgb) -> u8 {
    // Check near-grayscale first for clean dark retro backgrounds.
    let (r, g, b) = (c.0 as i32, c.1 as i32, c.2 as i32);
    if (r - g).abs() <= 10 && (g - b).abs() <= 10 {
        if r < 8 {
            return 16;
        }
        if r > 248 {
            return 231;
        }
        return (232 + ((r - 8) * 24 / 247).clamp(0, 23)) as u8;
    }
    let to_cube = |v: i32| -> u8 {
        if v < 48 {
            0
        } else if v < 115 {
            1
        } else {
            ((v - 35) / 40).min(5) as u8
        }
    };
    16 + 36 * to_cube(r) + 6 * to_cube(g) + to_cube(b)
}

fn center_text(text: &str, width: usize) -> String {
    let len = text.chars().count();
    if len >= width {
        return text.chars().take(width).collect();
    }
    let pad = (width - len) / 2;
    let rpad = width - len - pad;
    let mut s = String::with_capacity(text.len() + pad + rpad);
    for _ in 0..pad {
        s.push(' ');
    }
    s.push_str(text);
    for _ in 0..rpad {
        s.push(' ');
    }
    s
}

fn truncate_chars(text: &str, max_w: usize) -> String {
    let count = text.chars().count();
    if count <= max_w {
        return text.to_string();
    }
    if max_w <= 1 {
        return "…".to_string();
    }
    let mut s: String = text.chars().take(max_w - 1).collect();
    s.push('…');
    s
}

fn wrap_lines(text: &str, width: usize) -> Vec<String> {
    if width == 0 {
        return vec![];
    }
    let mut out = Vec::new();
    for para in text.split('\n') {
        let mut cur = String::new();
        let mut cur_len = 0usize;
        for word in para.split_whitespace() {
            let wl = word.chars().count();
            if cur_len == 0 {
                if wl <= width {
                    cur.push_str(word);
                    cur_len = wl;
                } else {
                    let chars: Vec<char> = word.chars().collect();
                    for chunk in chars.chunks(width) {
                        out.push(chunk.iter().collect());
                    }
                }
            } else if cur_len + 1 + wl <= width {
                cur.push(' ');
                cur.push_str(word);
                cur_len += 1 + wl;
            } else {
                out.push(cur);
                cur = String::new();
                cur_len = 0;
                if wl <= width {
                    cur.push_str(word);
                    cur_len = wl;
                } else {
                    let chars: Vec<char> = word.chars().collect();
                    for chunk in chars.chunks(width) {
                        out.push(chunk.iter().collect());
                    }
                }
            }
        }
        out.push(cur);
    }
    if out.is_empty() {
        out.push(String::new());
    }
    out
}

fn turtle_half_block_rows() -> Vec<String> {
    let mut rows = Vec::with_capacity(TURTLE_SPRITE.len() / 2);
    for pair in TURTLE_SPRITE.chunks(2) {
        let top = pair[0].as_bytes();
        let bot = pair.get(1).map(|s| s.as_bytes()).unwrap_or(&[]);
        let mut line = String::with_capacity(top.len() * 3);
        for x in 0..top.len() {
            let t = top.get(x) == Some(&b'#');
            let b = bot.get(x) == Some(&b'#');
            line.push(match (t, b) {
                (true, true) => '█',
                (true, false) => '▀',
                (false, true) => '▄',
                (false, false) => ' ',
            });
        }
        rows.push(line);
    }
    rows
}

// ============================================================================
// Application State & Logic
// ============================================================================

fn task_lower(name: &str) -> &str {
    match name {
        "Патч" => "патч",
        "Откат" => "откат",
        "Очистка кэша" => "очистка кэша",
        "Ярлык" => "ярлык",
        "Обновление" => "обновление",
        _ => name,
    }
}

enum Msg {
    Line(String),
    Done(bool),
    UpdateAvailable(String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PatchState {
    Checking,
    Unpatched,
    Patched,
    NotFound,
    Unknown,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Focus {
    Patch,
    Restore,
    ClearCache,
    Shortcut,
    ToggleAdv,
    UpdateBtn,
    Opt(usize),
    AsarInput,
    StatusBtn,
}

#[derive(Clone, Copy)]
struct Hit {
    x: u16,
    y: u16,
    w: u16,
    h: u16,
    target: Focus,
}

impl Hit {
    fn contains(self, col: u16, row: u16) -> bool {
        col >= self.x && col < self.x + self.w && row >= self.y && row < self.y + self.h
    }
}

struct App {
    enabled: [bool; OPTS.len()],
    asar: String,
    editing_asar: bool,
    expanded: bool,
    focus: Focus,
    log: Vec<String>,
    log_scroll: usize,
    follow_log: bool,
    log_box_rect: (u16, u16, u16, u16),
    running: bool,
    silent: bool,
    active_task: String,
    feedback: Option<(String, Rgb)>,
    tgc_version: Option<String>,
    patch_state: PatchState,
    update_available: Option<String>,
    updated_to: Option<String>,
    status_buf: String,
    refresh_status: bool,
    hits: Vec<Hit>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
}

impl App {
    fn new() -> Self {
        let mut enabled = [false; OPTS.len()];
        for (i, opt) in OPTS.iter().enumerate() {
            enabled[i] = opt.default_on && opt.is_supported();
        }
        let (tx, rx) = channel();
        Self {
            enabled,
            asar: String::new(),
            editing_asar: false,
            expanded: false,
            focus: Focus::Patch,
            log: vec!["Готово. Нажмите «ПРОПАТЧИТЬ» для применения оптимизаций.".to_string()],
            log_scroll: 0,
            follow_log: true,
            log_box_rect: (0, 0, 0, 0),
            running: false,
            silent: false,
            active_task: String::new(),
            feedback: None,
            tgc_version: None,
            patch_state: PatchState::Checking,
            update_available: None,
            updated_to: None,
            status_buf: String::new(),
            refresh_status: true,
            hits: Vec::with_capacity(24),
            tx,
            rx,
        }
    }

    fn recommended_counts(&self) -> (usize, usize) {
        let total = OPTS
            .iter()
            .filter(|o| o.recommended && o.is_supported())
            .count();
        let on = OPTS
            .iter()
            .enumerate()
            .filter(|(i, o)| o.recommended && o.is_supported() && self.enabled[*i])
            .count();
        (on, total)
    }

    fn patch_args(&self) -> Vec<String> {
        let mut args = vec!["--cli".to_string()];
        for (i, spec) in OPTS.iter().enumerate() {
            if !spec.is_supported() {
                continue;
            }
            if !self.enabled[i] && !spec.flag_when_off.is_empty() {
                args.push(spec.flag_when_off.to_string());
            } else if self.enabled[i] && !spec.flag_when_on.is_empty() {
                args.push(spec.flag_when_on.to_string());
            }
        }
        args
    }

    fn parse_status(&mut self, raw: &str, ok: bool) {
        if !ok {
            self.tgc_version = None;
            self.patch_state = PatchState::NotFound;
            return;
        }
        let mut found_ver = None;
        let mut found_state = PatchState::Unknown;
        for line in raw.lines() {
            let l = line.trim();
            if let Some(v) = l.strip_prefix("TGC version:") {
                let v = v.trim();
                if !v.is_empty() && v != "unknown" {
                    found_ver = Some(v.to_string());
                }
            } else if let Some(s) = l.strip_prefix("Patch state:") {
                let s = s.trim();
                found_state = if s.starts_with("PATCHED") {
                    PatchState::Patched
                } else if s.contains("UNPATCHED") || s.contains("ORIGINAL") {
                    PatchState::Unpatched
                } else {
                    PatchState::Unknown
                };
            }
        }
        self.tgc_version = found_ver;
        self.patch_state = found_state;
    }

    fn push_log(&mut self, line: String) {
        self.log.push(line);
        if self.log.len() > 500 {
            let drop_n = self.log.len() - 500;
            self.log.drain(0..drop_n);
        }
        if self.follow_log {
            self.log_scroll = usize::MAX;
        }
    }

    fn run_task(&mut self, title: &str, mut args: Vec<String>) {
        if self.running {
            return;
        }
        if !self.asar.trim().is_empty() {
            args.push("--asar".to_string());
            args.push(self.asar.trim().to_string());
        }
        self.running = true;
        self.silent = title == "__status__";
        if !self.silent {
            self.active_task = title.to_string();
            self.feedback = None;
            self.follow_log = true;
            self.push_log(format!(">>> {title}"));
        } else {
            self.status_buf.clear();
            self.patch_state = PatchState::Checking;
        }

        let tx = self.tx.clone();
        thread::spawn(move || {
            let exe = match std::env::current_exe() {
                Ok(e) => e,
                Err(e) => {
                    let _ = tx.send(Msg::Line(format!("[ERR] {e}")));
                    let _ = tx.send(Msg::Done(false));
                    return;
                }
            };
            let mut cmd = Command::new(exe);
            cmd.args(&args)
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .stdin(Stdio::null());
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
            }
            let mut child = match cmd.spawn() {
                Ok(c) => c,
                Err(e) => {
                    let _ = tx.send(Msg::Line(format!("[ERR] {e}")));
                    let _ = tx.send(Msg::Done(false));
                    return;
                }
            };
            let mut readers = Vec::new();
            if let Some(out) = child.stdout.take() {
                let tx = tx.clone();
                readers.push(thread::spawn(move || {
                    for line in lossy_lines(out) {
                        let _ = tx.send(Msg::Line(line));
                    }
                }));
            }
            if let Some(err) = child.stderr.take() {
                let tx = tx.clone();
                readers.push(thread::spawn(move || {
                    for line in lossy_lines(err) {
                        let _ = tx.send(Msg::Line(line));
                    }
                }));
            }
            for r in readers {
                let _ = r.join();
            }
            let ok = child.wait().map(|s| s.success()).unwrap_or(false);
            let _ = tx.send(Msg::Done(ok));
        });
    }

    fn drain_messages(&mut self) -> bool {
        let mut dirty = false;
        while let Ok(m) = self.rx.try_recv() {
            dirty = true;
            match m {
                Msg::Line(l) => {
                    if self.silent {
                        self.status_buf.push_str(&l);
                        self.status_buf.push('\n');
                    } else {
                        self.push_log(l);
                    }
                }
                Msg::UpdateAvailable(ver) => {
                    self.update_available = Some(ver);
                }
                Msg::Done(ok) => {
                    self.running = false;
                    if self.silent {
                        let raw = std::mem::take(&mut self.status_buf);
                        self.parse_status(&raw, ok);
                        self.silent = false;
                    } else {
                        let was_update = self.active_task == "Обновление";
                        if ok {
                            self.push_log("<<< Готово".to_string());
                            if was_update {
                                if let Some(v) = self.update_available.clone() {
                                    self.updated_to = Some(v.clone());
                                    self.feedback = Some((
                                        format!("обновлено до v{v} — перезапустите"),
                                        STATUS_OK,
                                    ));
                                } else {
                                    self.feedback =
                                        Some(("обновление завершено".to_string(), STATUS_OK));
                                }
                            } else {
                                self.feedback = Some((
                                    format!("{}: готово", task_lower(&self.active_task)),
                                    STATUS_OK,
                                ));
                            }
                        } else {
                            self.push_log("<<< Завершено с ошибкой".to_string());
                            self.feedback = Some((
                                format!(
                                    "{}: ошибка (см. журнал ниже)",
                                    task_lower(&self.active_task)
                                ),
                                STATUS_ERR,
                            ));
                        }
                        self.active_task.clear();
                        if !was_update {
                            self.refresh_status = true;
                        }
                    }
                }
            }
        }
        if self.refresh_status && !self.running {
            self.refresh_status = false;
            self.run_task("__status__", vec!["--status".into()]);
            dirty = true;
        }
        dirty
    }

    fn focus_order(&self) -> Vec<Focus> {
        let mut v = vec![
            Focus::Patch,
            Focus::Restore,
            Focus::ClearCache,
            Focus::Shortcut,
            Focus::ToggleAdv,
        ];
        if self.expanded {
            for i in 0..OPTS.len() {
                v.push(Focus::Opt(i));
            }
            v.push(Focus::AsarInput);
            v.push(Focus::StatusBtn);
        }
        v
    }

    fn move_focus(&mut self, delta: isize) {
        let order = self.focus_order();
        let idx = order.iter().position(|f| *f == self.focus).unwrap_or(0) as isize;
        let len = order.len() as isize;
        let next = ((idx + delta) % len + len) % len;
        self.focus = order[next as usize];
    }

    fn move_vertical(&mut self, down: bool) {
        if !self.expanded {
            match (self.focus, down) {
                (Focus::Patch, true) => self.focus = Focus::Restore,
                (Focus::Restore | Focus::ClearCache | Focus::Shortcut, true) => {
                    self.focus = Focus::ToggleAdv
                }
                (Focus::ToggleAdv, false) => self.focus = Focus::Restore,
                (Focus::Restore | Focus::ClearCache | Focus::Shortcut, false) => {
                    self.focus = Focus::Patch
                }
                _ => self.move_focus(if down { 1 } else { -1 }),
            }
            return;
        }
        // Expanded 2-column grid (Opt 0..4 left, Opt 4..8 right; Row 5: Opt 8 left, Opt 9 right)
        match (self.focus, down) {
            (Focus::Patch, true) => self.focus = Focus::Restore,
            (Focus::Restore | Focus::ClearCache | Focus::Shortcut, true) => {
                self.focus = Focus::ToggleAdv
            }
            (Focus::ToggleAdv, true) => self.focus = Focus::Opt(0),
            (Focus::Opt(i), true) if i <= 2 => self.focus = Focus::Opt(i + 1),
            (Focus::Opt(3), true) => self.focus = Focus::Opt(8),
            (Focus::Opt(i), true) if (4..=6).contains(&i) => self.focus = Focus::Opt(i + 1),
            (Focus::Opt(7), true) => self.focus = Focus::Opt(9),
            (Focus::Opt(8) | Focus::Opt(9), true) => self.focus = Focus::AsarInput,
            (Focus::AsarInput | Focus::StatusBtn, true) => self.focus = Focus::Patch,
            (Focus::Patch, false) => self.focus = Focus::AsarInput,
            (Focus::Restore | Focus::ClearCache | Focus::Shortcut, false) => {
                self.focus = Focus::Patch
            }
            (Focus::ToggleAdv, false) => self.focus = Focus::Restore,
            (Focus::Opt(0) | Focus::Opt(4), false) => self.focus = Focus::ToggleAdv,
            (Focus::Opt(i), false) if (1..=3).contains(&i) || (5..=7).contains(&i) => {
                self.focus = Focus::Opt(i - 1)
            }
            (Focus::Opt(8), false) => self.focus = Focus::Opt(3),
            (Focus::Opt(9), false) => self.focus = Focus::Opt(7),
            (Focus::AsarInput | Focus::StatusBtn, false) => self.focus = Focus::Opt(8),
            _ => self.move_focus(if down { 1 } else { -1 }),
        }
    }

    fn move_horizontal(&mut self, right: bool) {
        match self.focus {
            Focus::Restore => {
                self.focus = if right {
                    Focus::ClearCache
                } else {
                    Focus::Shortcut
                }
            }
            Focus::ClearCache => {
                self.focus = if right {
                    Focus::Shortcut
                } else {
                    Focus::Restore
                }
            }
            Focus::Shortcut => {
                self.focus = if right {
                    Focus::Restore
                } else {
                    Focus::ClearCache
                }
            }
            Focus::Opt(i) if i < 4 => self.focus = Focus::Opt(i + 4),
            Focus::Opt(i) if (4..8).contains(&i) => self.focus = Focus::Opt(i - 4),
            Focus::Opt(8) => self.focus = Focus::Opt(9),
            Focus::Opt(9) => self.focus = Focus::Opt(8),
            Focus::AsarInput => self.focus = Focus::StatusBtn,
            Focus::StatusBtn => self.focus = Focus::AsarInput,
            _ => self.move_focus(if right { 1 } else { -1 }),
        }
    }

    fn trigger(&mut self, target: Focus) {
        match target {
            Focus::Patch => {
                let args = self.patch_args();
                self.run_task("Патч", args);
            }
            Focus::Restore => {
                let mut a = vec!["--restore".to_string()];
                // Respect the "Автозакрытие" toggle (OPTS[1]).
                if !self.enabled[1] {
                    a.push("--no-close-tgc".to_string());
                }
                self.run_task("Откат", a);
            }
            Focus::ClearCache => {
                self.run_task("Очистка кэша", vec!["--clear-cache".into()]);
            }
            Focus::Shortcut => {
                self.run_task("Ярлык", vec!["--shortcut".into()]);
            }
            Focus::ToggleAdv => {
                self.expanded = !self.expanded;
                if !self.expanded {
                    self.editing_asar = false;
                    if matches!(
                        self.focus,
                        Focus::Opt(_) | Focus::AsarInput | Focus::StatusBtn
                    ) {
                        self.focus = Focus::ToggleAdv;
                    }
                }
            }
            Focus::UpdateBtn => {
                if self.update_available.is_some() && self.updated_to.is_none() {
                    self.run_task("Обновление", vec!["--update".into()]);
                }
            }
            Focus::Opt(i) => {
                if i < OPTS.len() && OPTS[i].is_supported() {
                    self.enabled[i] = !self.enabled[i];
                }
            }
            Focus::AsarInput => {
                self.editing_asar = true;
            }
            Focus::StatusBtn => {
                self.refresh_status = true;
            }
        }
    }

    fn scroll_log(&mut self, delta: isize) {
        let (_, _, lw, lh) = self.log_box_rect;
        if lw == 0 || lh == 0 {
            return;
        }
        let wrapped = self.wrapped_log_lines(lw as usize);
        let max_scroll = wrapped.len().saturating_sub(lh as usize);
        let cur = if self.follow_log {
            max_scroll
        } else {
            self.log_scroll.min(max_scroll)
        };
        let next = (cur as isize + delta).clamp(0, max_scroll as isize) as usize;
        self.log_scroll = next;
        self.follow_log = next >= max_scroll;
    }

    fn wrapped_log_lines(&self, width: usize) -> Vec<String> {
        let mut out = Vec::with_capacity(self.log.len());
        for line in &self.log {
            out.extend(wrap_lines(line, width));
        }
        out
    }

    fn handle_event(&mut self, ev: Event) -> bool {
        if self.editing_asar {
            match ev {
                Event::Enter | Event::Esc => {
                    self.editing_asar = false;
                    self.refresh_status = true;
                }
                Event::Tab => {
                    self.editing_asar = false;
                    self.move_focus(1);
                }
                Event::BackTab => {
                    self.editing_asar = false;
                    self.move_focus(-1);
                }
                Event::Backspace => {
                    self.asar.pop();
                }
                Event::Space => {
                    self.asar.push(' ');
                }
                Event::Char(c) => {
                    if !c.is_control() {
                        self.asar.push(c);
                    }
                }
                Event::Click { col, row } => {
                    self.editing_asar = false;
                    if let Some(hit) = self.hits.iter().copied().find(|h| h.contains(col, row)) {
                        self.focus = hit.target;
                        self.trigger(hit.target);
                    }
                }
                Event::Quit => return true,
                _ => {}
            }
            return false;
        }

        match ev {
            Event::Quit => return true,
            Event::Esc => {
                if self.expanded {
                    self.expanded = false;
                    self.focus = Focus::ToggleAdv;
                } else {
                    return true;
                }
            }
            Event::Tab => self.move_focus(1),
            Event::BackTab => self.move_focus(-1),
            Event::Up => self.move_vertical(false),
            Event::Down => self.move_vertical(true),
            Event::Left => self.move_horizontal(false),
            Event::Right => self.move_horizontal(true),
            Event::Enter | Event::Space => self.trigger(self.focus),
            Event::PageUp | Event::WheelUp => self.scroll_log(-3),
            Event::PageDown | Event::WheelDown => self.scroll_log(3),
            Event::Char(c) => match c {
                'q' | 'Q' | 'й' | 'Й' => return true,
                'a' | 'A' | 'ф' | 'Ф' => self.trigger(Focus::ToggleAdv),
                'r' | 'R' | 'к' | 'К' => self.trigger(Focus::Restore),
                'c' | 'C' | 'с' | 'С' => self.trigger(Focus::ClearCache),
                's' | 'S' | 'ы' | 'Ы' => self.trigger(Focus::Shortcut),
                'l' | 'L' | 'д' | 'Д' => self.trigger(Focus::StatusBtn),
                'u' | 'U' | 'г' | 'Г' => self.trigger(Focus::UpdateBtn),
                _ => {}
            },
            Event::Click { col, row } => {
                if let Some(hit) = self.hits.iter().copied().find(|h| h.contains(col, row)) {
                    self.focus = hit.target;
                    self.trigger(hit.target);
                }
            }
            Event::Backspace | Event::Resize => {}
        }
        false
    }

    // ========================================================================
    // Rendering
    // ========================================================================

    fn render(&mut self, cv: &mut Canvas) {
        self.hits.clear();
        self.log_box_rect = (0, 0, 0, 0);
        cv.begin(BG_WINDOW);

        let cols = cv.cols;
        let rows = cv.rows;
        if !self.expanded {
            let card_w = cols.min(68).max(40);
            let card_x = cols.saturating_sub(card_w) / 2;
            let inner_x = card_x + 2;
            let inner_w = card_w.saturating_sub(4);
            self.render_collapsed(cv, card_x, card_w, inner_x, inner_w, rows);
        } else {
            let card_w = cols.min(76).max(40);
            let card_x = cols.saturating_sub(card_w) / 2;
            let inner_x = card_x + 2;
            let inner_w = card_w.saturating_sub(4);
            self.render_expanded(cv, card_x, card_w, inner_x, inner_w, rows);
        }
    }

    fn status_badge(&self) -> (&'static str, Rgb) {
        match self.patch_state {
            PatchState::Checking => ("[проверка...]", STATUS_WARN),
            PatchState::Unpatched => ("[не пропатчен]", TEXT_MUTED),
            PatchState::Patched => ("[пропатчен]", STATUS_OK),
            PatchState::NotFound => ("[не найден]", STATUS_ERR),
            PatchState::Unknown => ("[неизвестно]", TEXT_MUTED),
        }
    }

    fn render_collapsed(
        &mut self,
        cv: &mut Canvas,
        card_x: u16,
        card_w: u16,
        inner_x: u16,
        inner_w: u16,
        rows: u16,
    ) {
        let card_h = 14u16.min(rows);
        let card_y = rows.saturating_sub(card_h) / 2;
        cv.draw_box(card_x, card_y, card_w, card_h, BORDER_SUBTLE, BG_WINDOW);

        let mut y = card_y + 1;

        // Top section: turtle icon (left) + title/status & main button (right)
        let turtle = turtle_half_block_rows();
        for (i, line) in turtle.iter().enumerate() {
            if y + (i as u16) < card_y + card_h - 1 {
                cv.put(inner_x + 1, y + i as u16, TEXT_PRIMARY, BG_WINDOW, false, line);
            }
        }

        let rx = inner_x + 18;
        let rw = inner_w.saturating_sub(18);
        let title = match &self.tgc_version {
            Some(v) => format!("Tortuga Game Club {v}"),
            None => "Tortuga Game Club".to_string(),
        };
        let (badge, badge_col) = self.status_badge();
        cv.put(
            rx,
            y,
            TEXT_PRIMARY,
            BG_WINDOW,
            true,
            &truncate_chars(&title, rw as usize),
        );
        let badge_x = rx + title.chars().count() as u16 + 1;
        if badge_x + badge.chars().count() as u16 <= inner_x + inner_w {
            cv.put(badge_x, y, badge_col, BG_WINDOW, false, badge);
        } else {
            cv.put(rx, y + 1, badge_col, BG_WINDOW, false, badge);
        }
        if let Some(ver) = &self.updated_to {
            let msg = format!("tgc-patch v{ver} установлен — перезапустите");
            cv.put(
                rx,
                y + 1,
                STATUS_OK,
                BG_WINDOW,
                false,
                &truncate_chars(&msg, rw as usize),
            );
        } else if let Some(ver) = &self.update_available {
            let msg = format!("v{} → v{ver} [Обновить (u)]", env!("CARGO_PKG_VERSION"));
            let disp = truncate_chars(&msg, rw as usize);
            cv.put(rx, y + 1, AMBER_FOCUS, BG_WINDOW, true, &disp);
            self.hits.push(Hit {
                x: rx,
                y: y + 1,
                w: disp.chars().count() as u16,
                h: 1,
                target: Focus::UpdateBtn,
            });
        } else {
            let ver_line = format!("tgc-patch v{}", env!("CARGO_PKG_VERSION"));
            cv.put(rx, y + 1, TEXT_DIM, BG_WINDOW, false, &ver_line);
        }

        // Big amber double-bordered primary button
        let btn_w = rw.min(34).max(20);
        let btn_y = y + 2;
        self.draw_patch_button(cv, rx, btn_y, btn_w);

        let (sub_text, sub_col) = if self.running && !self.silent {
            (
                format!("выполняется: {}...", task_lower(&self.active_task)),
                STATUS_WARN,
            )
        } else if let Some((msg, col)) = &self.feedback {
            (msg.clone(), *col)
        } else {
            let (on, total) = self.recommended_counts();
            if on == total {
                ("рекомендуемые оптимизации включены".to_string(), TEXT_MUTED)
            } else {
                (format!("включено рекомендуемых: {on} из {total}"), STATUS_WARN)
            }
        };
        cv.put(
            rx,
            btn_y + 3,
            sub_col,
            BG_WINDOW,
            false,
            &truncate_chars(&sub_text, rw as usize),
        );

        y += 7;
        if y + 3 >= card_y + card_h {
            return;
        }

        // Divider + compact secondary buttons
        cv.hline(inner_x, y, inner_w, BORDER_SUBTLE, BG_WINDOW);
        y += 1;
        self.draw_compact_secondary_row(cv, inner_x, y, inner_w);
        y += 1;

        // Toggle link for advanced settings
        let (on, total) = self.recommended_counts();
        let adv_label = format!("▸ + Расширенные настройки ({on}/{total} вкл.)");
        let adv_focused = self.focus == Focus::ToggleAdv;
        let adv_fg = if adv_focused {
            AMBER_FOCUS
        } else {
            TEXT_MUTED
        };
        let adv_bg = if adv_focused { BG_OPT_FOCUS } else { BG_WINDOW };
        cv.put(inner_x, y, adv_fg, adv_bg, adv_focused, &adv_label);
        self.hits.push(Hit {
            x: inner_x,
            y,
            w: adv_label.chars().count() as u16,
            h: 1,
            target: Focus::ToggleAdv,
        });

        // Footer hints
        let fy = card_y + card_h - 3;
        if fy > y {
            cv.hline(inner_x, fy, inner_w, BORDER_SUBTLE, BG_WINDOW);
            let hint = "↑↓/Tab выбор · Enter пуск · a настройки · Мышь OK · q выход";
            cv.put(
                inner_x,
                fy + 1,
                TEXT_DIM,
                BG_WINDOW,
                false,
                &truncate_chars(hint, inner_w as usize),
            );
        }
    }

    fn render_expanded(
        &mut self,
        cv: &mut Canvas,
        card_x: u16,
        card_w: u16,
        inner_x: u16,
        inner_w: u16,
        rows: u16,
    ) {
        let card_h = rows.min(24);
        let card_y = rows.saturating_sub(card_h) / 2;
        cv.draw_box(card_x, card_y, card_w, card_h, BORDER_SUBTLE, BG_WINDOW);

        let mut y = card_y + 1;

        // Compact top bar: Title + patch state + [ ПРОПАТЧИТЬ ]
        let title = match &self.tgc_version {
            Some(v) => format!("Tortuga Game Club {v}"),
            None => "Tortuga Game Club".to_string(),
        };
        let (badge, badge_col) = self.status_badge();
        let patch_w = 22u16;
        let patch_x = inner_x + inner_w.saturating_sub(patch_w);
        let max_hdr = inner_w.saturating_sub(patch_w + 2);
        let title_str = truncate_chars(&title, max_hdr as usize);
        cv.put(inner_x, y, TEXT_PRIMARY, BG_WINDOW, true, &title_str);
        let bx = inner_x + title_str.chars().count() as u16 + 1;
        if bx + badge.chars().count() as u16 <= patch_x.saturating_sub(1) {
            cv.put(bx, y, badge_col, BG_WINDOW, false, badge);
        }
        self.draw_compact_patch_button(cv, patch_x, y, patch_w);

        y += 1;
        if self.running && !self.silent {
            let msg = format!("выполняется: {}...", task_lower(&self.active_task));
            cv.put(inner_x, y, STATUS_WARN, BG_WINDOW, false, &msg);
        } else if let Some((msg, col)) = &self.feedback {
            cv.put(
                inner_x,
                y,
                *col,
                BG_WINDOW,
                false,
                &truncate_chars(msg, inner_w as usize - patch_w as usize - 1),
            );
        } else if let Some(ver) = &self.updated_to {
            let msg = format!("обновлено до v{ver} — перезапустите программу");
            cv.put(inner_x, y, STATUS_OK, BG_WINDOW, false, &msg);
        } else if let Some(ver) = &self.update_available {
            let msg = format!(
                "tgc-patch v{} → доступно v{ver}  [Обновить (u)]",
                env!("CARGO_PKG_VERSION")
            );
            let max_u = inner_w.saturating_sub(patch_w + 1) as usize;
            let disp = truncate_chars(&msg, max_u);
            cv.put(inner_x, y, AMBER_FOCUS, BG_WINDOW, true, &disp);
            self.hits.push(Hit {
                x: inner_x,
                y,
                w: disp.chars().count() as u16,
                h: 1,
                target: Focus::UpdateBtn,
            });
        } else {
            let ver = format!("tgc-patch v{}", env!("CARGO_PKG_VERSION"));
            cv.put(inner_x, y, TEXT_DIM, BG_WINDOW, false, &ver);
        }

        y += 1;
        // Compact secondary button row
        self.draw_compact_secondary_row(cv, inner_x, y, inner_w);
        y += 1;

        // Toggle link + quick hint
        let (on, total) = self.recommended_counts();
        let adv_label = format!("▾ - Расширенные настройки ({on}/{total} рек. вкл.)");
        let adv_focused = self.focus == Focus::ToggleAdv;
        cv.put(
            inner_x,
            y,
            if adv_focused {
                AMBER_FOCUS
            } else {
                TEXT_PRIMARY
            },
            if adv_focused { BG_OPT_FOCUS } else { BG_WINDOW },
            adv_focused,
            &adv_label,
        );
        self.hits.push(Hit {
            x: inner_x,
            y,
            w: adv_label.chars().count() as u16,
            h: 1,
            target: Focus::ToggleAdv,
        });
        let tip = "Space — вкл/выкл";
        let tip_len = tip.chars().count() as u16;
        if inner_w > adv_label.chars().count() as u16 + tip_len + 2 {
            cv.put(
                inner_x + inner_w - tip_len,
                y,
                TEXT_DIM,
                BG_WINDOW,
                false,
                tip,
            );
        }
        y += 1;

        cv.hline(inner_x, y, inner_w, BORDER_SUBTLE, BG_WINDOW);
        y += 1;

        // Recommended 2-column checkboxes (indices 0..4 left, 4..8 right)
        let gap = 2u16;
        let col_w = (inner_w.saturating_sub(gap)) / 2;
        for row_i in 0..4usize {
            self.draw_opt_row(cv, inner_x, y + row_i as u16, col_w, row_i);
            self.draw_opt_row(cv, inner_x + col_w + gap, y + row_i as u16, col_w, row_i + 4);
        }
        y += 4;

        // Row 5: lite drones (8) and SWF timer leak sanitizer (9)
        self.draw_opt_row(cv, inner_x, y, col_w, 8);
        self.draw_opt_row(cv, inner_x + col_w + gap, y, col_w, 9);
        y += 1;

        // Row 6: optional (default-off) info-only notifications filter (10)
        self.draw_opt_row(cv, inner_x, y, inner_w, 10);
        y += 1;

        // Human-readable explanation box for focused option
        let (desc_title, desc_body) = match self.focus {
            Focus::Opt(i) if i < OPTS.len() => (
                format!(
                    "{} ({})",
                    OPTS[i].title,
                    if !OPTS[i].is_supported() {
                        "отключено, только Windows"
                    } else if self.enabled[i] {
                        "включено"
                    } else {
                        "выключено"
                    }
                ),
                OPTS[i].desc,
            ),
            Focus::AsarInput => (
                "Путь к app.asar".to_string(),
                "Оставьте пустым для автопоиска. Нажмите Enter или кликните, чтобы ввести путь вручную.",
            ),
            Focus::StatusBtn => (
                "Проверить статус".to_string(),
                "Повторно проверяет версию Tortuga Game Club, состояние патча и размер кэша SwfFastCache.",
            ),
            _ => (
                "Рекомендуемые настройки".to_string(),
                "Всё нужное уже включено по умолчанию. Выберите любой пункт стрелками или мышью, чтобы прочитать пояснение или отключить.",
            ),
        };
        let max_desc_w = inner_w.saturating_sub(4) as usize;
        let full_desc = format!("{desc_title}: {desc_body}");
        let desc_lines = wrap_lines(&full_desc, max_desc_w);
        let box_h = if rows >= 26 && desc_lines.len() > 1 {
            4u16
        } else {
            3u16
        };
        cv.draw_box(inner_x, y, inner_w, box_h, BORDER_SUBTLE, BG_PANEL);
        if box_h == 4 {
            let l0 = &desc_lines[0];
            if let Some(pos) = l0.find(':') {
                let head = &l0[..=pos];
                let rest = &l0[pos + 1..];
                cv.put(inner_x + 2, y + 1, AMBER_FOCUS, BG_PANEL, true, head);
                cv.put(
                    inner_x + 2 + head.chars().count() as u16,
                    y + 1,
                    TEXT_PRIMARY,
                    BG_PANEL,
                    false,
                    rest,
                );
            } else {
                cv.put(inner_x + 2, y + 1, TEXT_PRIMARY, BG_PANEL, false, l0);
            }
            cv.put(
                inner_x + 2,
                y + 2,
                TEXT_MUTED,
                BG_PANEL,
                false,
                &truncate_chars(&desc_lines[1], max_desc_w),
            );
        } else {
            let one_line = truncate_chars(&full_desc, max_desc_w);
            if let Some(pos) = one_line.find(':') {
                let head = &one_line[..=pos];
                let rest = &one_line[pos + 1..];
                cv.put(inner_x + 2, y + 1, AMBER_FOCUS, BG_PANEL, true, head);
                cv.put(
                    inner_x + 2 + head.chars().count() as u16,
                    y + 1,
                    TEXT_PRIMARY,
                    BG_PANEL,
                    false,
                    rest,
                );
            } else {
                cv.put(inner_x + 2, y + 1, TEXT_PRIMARY, BG_PANEL, false, &one_line);
            }
        }
        y += box_h;

        // app.asar path input + [ Статус ]
        let label = "app.asar: ";
        let status_w = 10u16;
        let input_x = inner_x + label.chars().count() as u16;
        let input_w = inner_w.saturating_sub(label.chars().count() as u16 + status_w + 1);
        cv.put(inner_x, y, TEXT_MUTED, BG_WINDOW, false, label);

        let inp_focused = self.focus == Focus::AsarInput || self.editing_asar;
        let inp_bg = if self.editing_asar {
            Rgb(40, 38, 32)
        } else {
            BG_LOG
        };
        let inp_fg = if self.asar.is_empty() && !self.editing_asar {
            TEXT_DIM
        } else if inp_focused {
            TEXT_PRIMARY
        } else {
            TEXT_MUTED
        };
        let disp = if self.asar.is_empty() && !self.editing_asar {
            "пусто = автоопределение".to_string()
        } else {
            let mut s = self.asar.clone();
            if self.editing_asar {
                s.push('_');
            }
            let len = s.chars().count();
            let max_c = input_w.saturating_sub(2) as usize;
            if len > max_c {
                s.chars().skip(len - max_c).collect()
            } else {
                s
            }
        };
        cv.fill(input_x, y, input_w, inp_bg);
        cv.put(
            input_x + 1,
            y,
            if self.editing_asar {
                AMBER_FOCUS
            } else {
                inp_fg
            },
            inp_bg,
            false,
            &disp,
        );
        self.hits.push(Hit {
            x: input_x,
            y,
            w: input_w,
            h: 1,
            target: Focus::AsarInput,
        });

        let sx = inner_x + inner_w - status_w;
        let sf = self.focus == Focus::StatusBtn;
        cv.put(
            sx,
            y,
            if sf { AMBER_TEXT } else { TEXT_PRIMARY },
            if sf { AMBER_FOCUS } else { BG_BTN_SEC },
            sf,
            &center_text("Статус", status_w as usize),
        );
        self.hits.push(Hit {
            x: sx,
            y,
            w: status_w,
            h: 1,
            target: Focus::StatusBtn,
        });
        y += 1;

        // Log area fills remaining height down to footer
        let footer_y = card_y + card_h - 2;
        if footer_y > y + 2 {
            let log_h = footer_y - y;
            cv.draw_box(inner_x, y, inner_w, log_h, BORDER_SUBTLE, BG_LOG);
            let lx = inner_x + 2;
            let ly = y + 1;
            let lw = inner_w.saturating_sub(4);
            let lh = log_h.saturating_sub(2);
            self.log_box_rect = (lx, ly, lw, lh);
            if lh > 0 && lw > 0 {
                let wrapped = self.wrapped_log_lines(lw as usize);
                let max_scroll = wrapped.len().saturating_sub(lh as usize);
                let start = if self.follow_log {
                    max_scroll
                } else {
                    self.log_scroll.min(max_scroll)
                };
                self.log_scroll = start;
                for (i, line) in wrapped.iter().skip(start).take(lh as usize).enumerate() {
                    let fg = if line.contains("[ERR]") || line.contains("ошибк") {
                        STATUS_ERR
                    } else if line.contains("[OK]") || line.contains("<<< Готово") {
                        STATUS_OK
                    } else if line.contains("[WARN]") {
                        STATUS_WARN
                    } else if line.starts_with(">>>") {
                        AMBER_FOCUS
                    } else {
                        TEXT_MUTED
                    };
                    cv.put(lx, ly + i as u16, fg, BG_LOG, false, line);
                }
                if wrapped.len() > lh as usize {
                    let ind = if self.follow_log {
                        " ▼ "
                    } else {
                        " ▲ "
                    };
                    cv.put(
                        inner_x + inner_w - 5,
                        y,
                        TEXT_DIM,
                        BG_LOG,
                        false,
                        ind,
                    );
                }
            }
        }

        // Footer hint line
        let hint = if self.editing_asar {
            "Введите путь к app.asar · Enter/Esc сохранить · Backspace удалить"
        } else {
            "↑↓←→/Tab выбор · Space вкл/выкл · Enter пуск · PgUp/Dn лог · q выход"
        };
        cv.put(
            inner_x,
            footer_y,
            TEXT_DIM,
            BG_WINDOW,
            false,
            &truncate_chars(hint, inner_w as usize),
        );
    }

    fn draw_patch_button(&mut self, cv: &mut Canvas, x: u16, y: u16, w: u16) {
        let focused = self.focus == Focus::Patch;
        let enabled = !self.running;
        let label = if self.running && !self.silent {
            "[ ВЫПОЛНЯЕТСЯ ]"
        } else {
            "[ ПРОПАТЧИТЬ ]"
        };
        let (fill, frame) = if !enabled {
            (AMBER_DISABLED, BORDER_BTN_SEC)
        } else if focused {
            (AMBER_FOCUS, AMBER_FRAME)
        } else {
            (AMBER_FILL, BORDER_BTN_SEC)
        };
        let fg = if enabled { AMBER_TEXT } else { TEXT_MUTED };
        cv.draw_box(x, y, w, 3, frame, fill);
        cv.put(
            x + 1,
            y + 1,
            fg,
            fill,
            true,
            &center_text(label, w.saturating_sub(2) as usize),
        );
        self.hits.push(Hit {
            x,
            y,
            w,
            h: 3,
            target: Focus::Patch,
        });
    }

    fn draw_compact_patch_button(&mut self, cv: &mut Canvas, x: u16, y: u16, w: u16) {
        let focused = self.focus == Focus::Patch;
        let enabled = !self.running;
        let label = if self.running && !self.silent {
            "[ РАБОТАЕТ... ]"
        } else {
            "[ ПРОПАТЧИТЬ ]"
        };
        let bg = if !enabled {
            AMBER_DISABLED
        } else if focused {
            AMBER_FOCUS
        } else {
            AMBER_FILL
        };
        let fg = if enabled { AMBER_TEXT } else { TEXT_MUTED };
        cv.put(x, y, fg, bg, true, &center_text(label, w as usize));
        self.hits.push(Hit {
            x,
            y,
            w,
            h: 1,
            target: Focus::Patch,
        });
    }

    fn draw_compact_secondary_row(&mut self, cv: &mut Canvas, x: u16, y: u16, total_w: u16) {
        let gap = 2u16;
        let bw = (total_w.saturating_sub(gap * 2)) / 3;
        let items = [
            (Focus::Restore, "[ Откатить ]"),
            (Focus::ClearCache, "[ Очистить кэш ]"),
            (Focus::Shortcut, "[ Ярлык ]"),
        ];
        for (i, (target, label)) in items.iter().enumerate() {
            let bx = x + (i as u16) * (bw + gap);
            let focused = self.focus == *target;
            let bg = if focused {
                BG_BTN_SEC_FOCUS
            } else {
                BG_BTN_SEC
            };
            let fg = if self.running {
                TEXT_DIM
            } else if focused {
                AMBER_FOCUS
            } else {
                TEXT_PRIMARY
            };
            cv.put(
                bx,
                y,
                fg,
                bg,
                focused,
                &center_text(label, bw as usize),
            );
            self.hits.push(Hit {
                x: bx,
                y,
                w: bw,
                h: 1,
                target: *target,
            });
        }
    }

    fn draw_opt_row(&mut self, cv: &mut Canvas, x: u16, y: u16, w: u16, idx: usize) {
        let spec = &OPTS[idx];
        let supported = spec.is_supported();
        let on = supported && self.enabled[idx];
        let focused = self.focus == Focus::Opt(idx);
        let bg = if focused { BG_OPT_FOCUS } else { BG_WINDOW };
        let prefix = if focused { "▸" } else { " " };
        let mark = if on { "[x]" } else { "[ ]" };
        let mark_col = if on { STATUS_OK } else { TEXT_DIM };
        let title_col = if !supported {
            if focused {
                TEXT_MUTED
            } else {
                TEXT_DIM
            }
        } else if focused || on {
            TEXT_PRIMARY
        } else {
            TEXT_MUTED
        };
        cv.fill(x, y, w, bg);
        cv.put(x, y, AMBER_FOCUS, bg, false, prefix);
        cv.put(x + 1, y, mark_col, bg, on, mark);
        let max_t = w.saturating_sub(5) as usize;
        let label = if !spec.recommended {
            format!("{} (опц.)", spec.title)
        } else {
            spec.title.to_string()
        };
        cv.put(
            x + 5,
            y,
            title_col,
            bg,
            focused,
            &truncate_chars(&label, max_t),
        );
        self.hits.push(Hit {
            x,
            y,
            w,
            h: 1,
            target: Focus::Opt(idx),
        });
    }
}

pub fn run() -> Result<(), String> {
    let mut term = term::Term::enter().map_err(|e| format!("Failed to initialize TUI: {e}"))?;
    let truecolor = term::supports_truecolor();
    let (cols, rows) = term.size();
    let mut canvas = Canvas::new(cols, rows, truecolor);
    let mut app = App::new();

    // Check GitHub Releases in background without blocking startup.
    {
        let tx = app.tx.clone();
        thread::spawn(move || {
            if let Ok(Some(info)) = crate::updater::check_for_update() {
                let _ = tx.send(Msg::UpdateAvailable(info.version));
            }
        });
    }

    // Set window title nicely (supported by Windows Terminal, conhost, xterm, iTerm2, etc.)
    {
        let mut out = io::stdout();
        let _ = write!(out, "\x1b]0;TGC Patch v{}\x07", env!("CARGO_PKG_VERSION"));
        let _ = out.flush();
    }

    let mut dirty = true;
    let mut last_draw = Instant::now() - Duration::from_secs(1);

    loop {
        if app.drain_messages() {
            dirty = true;
        }
        let (cols, rows) = term.size();
        if cols != canvas.cols || rows != canvas.rows {
            canvas = Canvas::new(cols, rows, truecolor);
            dirty = true;
        }
        if dirty && last_draw.elapsed() >= Duration::from_millis(16) {
            app.render(&mut canvas);
            let _ = canvas.flush();
            dirty = false;
            last_draw = Instant::now();
        }
        let wait = if app.running || dirty {
            Duration::from_millis(30)
        } else {
            Duration::from_millis(120)
        };
        if let Some(ev) = term.poll_event(wait) {
            if app.handle_event(ev) {
                break;
            }
            dirty = true;
        }
    }
    Ok(())
}

/// Reads a stream line by line, never stopping early on invalid UTF-8.
fn lossy_lines<R: Read>(r: R) -> impl Iterator<Item = String> {
    let mut rd = BufReader::new(r);
    std::iter::from_fn(move || {
        let mut buf = Vec::new();
        match rd.read_until(b'\n', &mut buf) {
            Ok(0) | Err(_) => None,
            Ok(_) => Some(String::from_utf8_lossy(&buf).trim_end().to_string()),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_args_enable_recommended_only() {
        let app = App::new();
        let expected_rec = OPTS
            .iter()
            .filter(|o| o.recommended && o.is_supported())
            .count();
        assert_eq!(app.recommended_counts(), (expected_rec, expected_rec));
        assert_eq!(app.patch_args(), vec!["--cli"]);
    }

    #[test]
    fn disabling_recommended_emits_opt_out_flags() {
        let mut app = App::new();
        for i in 0..OPTS.len() {
            app.enabled[i] = false;
        }
        let expected_rec = OPTS
            .iter()
            .filter(|o| o.recommended && o.is_supported())
            .count();
        assert_eq!(app.recommended_counts(), (0, expected_rec));
        let mut expected = vec!["--cli"];
        for o in &OPTS {
            if o.is_supported() && !o.flag_when_off.is_empty() {
                expected.push(o.flag_when_off);
            }
        }
        assert_eq!(app.patch_args(), expected);
    }

    #[test]
    fn enabling_optional_emits_opt_in_flag() {
        let mut app = App::new();
        app.enabled[10] = true;
        assert_eq!(app.patch_args(), vec!["--cli", "--hide-info-notifs"]);
    }

    #[test]
    fn windows_only_options_match_platform_flags() {
        for (i, o) in OPTS.iter().enumerate() {
            let want_win_only = matches!(i, 3 | 6);
            assert_eq!(o.windows_only, want_win_only, "option {i} ({})", o.flag_when_off);
        }
    }

    #[test]
    fn render_collapsed_and_expanded_fit_80x24() {
        let mut app = App::new();
        app.tgc_version = Some("1.28.2".to_string());
        app.patch_state = PatchState::Unpatched;

        let mut cv = Canvas::new(80, 24, true);
        app.render(&mut cv);
        assert!(app.hits.iter().any(|h| h.target == Focus::Patch));
        assert!(app.hits.iter().any(|h| h.target == Focus::ToggleAdv));
        for h in &app.hits {
            assert!(h.x + h.w <= 80 && h.y + h.h <= 24);
        }

        app.expanded = true;
        app.focus = Focus::Opt(2);
        app.render(&mut cv);
        for i in 0..OPTS.len() {
            assert!(app.hits.iter().any(|h| h.target == Focus::Opt(i)));
        }
        assert!(app.hits.iter().any(|h| h.target == Focus::AsarInput));
        assert!(app.hits.iter().any(|h| h.target == Focus::StatusBtn));
        for h in &app.hits {
            assert!(h.x + h.w <= 80 && h.y + h.h <= 24);
        }
        assert!(app.log_box_rect.2 >= 60 && app.log_box_rect.3 >= 3);
    }

    #[test]
    fn keyboard_nav_never_targets_invalid_opt() {
        let mut app = App::new();
        app.expanded = true;
        let mut cv = Canvas::new(80, 24, true);

        app.focus = Focus::Opt(7);
        app.move_vertical(true);
        assert!(matches!(app.focus, Focus::Opt(9)));
        app.move_vertical(false);
        assert!(matches!(app.focus, Focus::Opt(7)));
        app.render(&mut cv);

        app.focus = Focus::Opt(8);
        app.move_horizontal(true);
        assert!(matches!(app.focus, Focus::Opt(9)));
        app.move_horizontal(false);
        assert!(matches!(app.focus, Focus::Opt(8)));
        app.move_vertical(true);
        assert!(matches!(app.focus, Focus::AsarInput));
        app.move_vertical(false);
        assert!(matches!(app.focus, Focus::Opt(8)));
        app.render(&mut cv);
    }

    #[test]
    fn wrap_and_truncate_handle_cyrillic() {
        let wrapped = wrap_lines("Проверка переноса длинных русских строк без паники", 16);
        assert!(wrapped.len() >= 3);
        for line in wrapped {
            assert!(line.chars().count() <= 16);
        }
        let trunc = truncate_chars("Очень длинная строка", 10);
        assert_eq!(trunc.chars().count(), 10);
        assert!(trunc.ends_with('…'));
    }

    #[test]
    fn rgb_to_256_valid_range() {
        assert_eq!(rgb_to_256(BG_WINDOW), 234); // #1c1c1c in xterm-256 grayscale ramp
        assert!(rgb_to_256(AMBER_FILL) >= 16);
    }

    #[test]
    fn canvas_diff_skips_identical_and_emits_only_changes() {
        let mut cv = Canvas::new(10, 3, true);
        cv.begin(BG_WINDOW);
        cv.put(1, 1, TEXT_PRIMARY, BG_WINDOW, false, "OK");
        assert!(cv.build_diff());
        assert!(cv.buf.starts_with("\x1b[?2026h"));
        assert!(cv.buf.ends_with("\x1b[?2026l"));
        // Second identical frame emits nothing.
        cv.begin(BG_WINDOW);
        cv.put(1, 1, TEXT_PRIMARY, BG_WINDOW, false, "OK");
        assert!(!cv.build_diff());
        // Single changed char emits only that cell.
        cv.begin(BG_WINDOW);
        cv.put(1, 1, TEXT_PRIMARY, BG_WINDOW, false, "OX");
        assert!(cv.build_diff());
        assert!(cv.buf.contains("X"));
        assert!(!cv.buf.contains("OK"));
    }
}
