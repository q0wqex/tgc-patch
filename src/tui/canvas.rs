use super::term;
use super::theme::*;
use std::io;
#[cfg(unix)]
use std::io::Write;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Cell {
    ch: char,
    fg: Rgb,
    bg: Rgb,
    bold: bool,
}

impl Default for Cell {
    fn default() -> Self {
        Self {
            ch: ' ',
            fg: TEXT_PRIMARY,
            bg: BG_WINDOW,
            bold: false,
        }
    }
}

#[cfg(unix)]
fn rgb_to_256(c: Rgb) -> u8 {
    let r = c.0 as i32;
    let g = c.1 as i32;
    let b = c.2 as i32;
    let spread = r.max(g).max(b) - r.min(g).min(b);
    if spread <= 12 {
        let gray = (r + g + b) / 3;
        if gray < 6 {
            return 16;
        }
        if gray > 243 {
            return 231;
        }
        let step = ((gray - 8 + 5) / 10).clamp(0, 23);
        return (232 + step) as u8;
    }
    let to_cube = |v: i32| -> u8 {
        const LEVELS: [i32; 6] = [0, 95, 135, 175, 215, 255];
        let mut best = 0u8;
        let mut best_d = i32::MAX;
        for (i, lv) in LEVELS.iter().enumerate() {
            let d = (v - lv).abs();
            if d < best_d {
                best_d = d;
                best = i as u8;
            }
        }
        best
    };
    16 + 36 * to_cube(r) + 6 * to_cube(g) + to_cube(b)
}

pub(super) struct Canvas {
    pub(super) cols: u16,
    pub(super) rows: u16,
    cells: Vec<Cell>,
    #[cfg(unix)]
    prev: Vec<Cell>,
    #[cfg(unix)]
    truecolor: bool,
}

impl Canvas {
    pub(super) fn new(cols: u16, rows: u16, #[allow(unused_variables)] truecolor: bool) -> Self {
        let n = cols as usize * rows as usize;
        Self {
            cols,
            rows,
            cells: vec![Cell::default(); n],
            #[cfg(unix)]
            prev: vec![
                Cell {
                    ch: '\0',
                    fg: Rgb(0, 0, 0),
                    bg: Rgb(0, 0, 0),
                    bold: false,
                };
                n
            ],
            #[cfg(unix)]
            truecolor,
        }
    }

    pub(super) fn clear(&mut self, bg: Rgb) {
        self.cells.fill(Cell {
            ch: ' ',
            fg: TEXT_PRIMARY,
            bg,
            bold: false,
        });
    }

    pub(super) fn set(&mut self, x: u16, y: u16, ch: char, fg: Rgb, bg: Rgb, bold: bool) {
        if x < self.cols && y < self.rows {
            let i = y as usize * self.cols as usize + x as usize;
            self.cells[i] = Cell { ch, fg, bg, bold };
        }
    }

    pub(super) fn put(&mut self, x: u16, y: u16, fg: Rgb, bg: Rgb, bold: bool, text: &str) {
        let mut cx = x;
        for ch in text.chars() {
            if cx >= self.cols {
                break;
            }
            self.set(cx, y, ch, fg, bg, bold);
            cx += 1;
        }
    }

    pub(super) fn put_center(&mut self, x: u16, y: u16, w: u16, fg: Rgb, bg: Rgb, bold: bool, text: &str) {
        let len = text.chars().count() as u16;
        let sx = if len < w { x + (w - len) / 2 } else { x };
        self.put(sx, y, fg, bg, bold, &truncate_chars(text, w as usize));
    }

    pub(super) fn fill(&mut self, x: u16, y: u16, w: u16, bg: Rgb) {
        for dx in 0..w {
            self.set(x + dx, y, ' ', TEXT_PRIMARY, bg, false);
        }
    }

    pub(super) fn fill_rect(&mut self, x: u16, y: u16, w: u16, h: u16, bg: Rgb) {
        for dy in 0..h {
            self.fill(x, y + dy, w, bg);
        }
    }

    pub(super) fn hline(&mut self, x: u16, y: u16, w: u16, fg: Rgb, bg: Rgb) {
        for dx in 0..w {
            self.set(x + dx, y, '─', fg, bg, false);
        }
    }

    pub(super) fn draw_box(&mut self, x: u16, y: u16, w: u16, h: u16, fg: Rgb, bg: Rgb) {
        if w < 2 || h < 2 {
            return;
        }
        self.set(x, y, '┌', fg, bg, false);
        self.set(x + w - 1, y, '┐', fg, bg, false);
        self.set(x, y + h - 1, '└', fg, bg, false);
        self.set(x + w - 1, y + h - 1, '┘', fg, bg, false);
        for dx in 1..w - 1 {
            self.set(x + dx, y, '─', fg, bg, false);
            self.set(x + dx, y + h - 1, '─', fg, bg, false);
        }
        for dy in 1..h - 1 {
            self.set(x, y + dy, '│', fg, bg, false);
            self.set(x + w - 1, y + dy, '│', fg, bg, false);
            for dx in 1..w - 1 {
                self.set(x + dx, y + dy, ' ', TEXT_PRIMARY, bg, false);
            }
        }
    }

    #[cfg(windows)]
    pub(super) fn flush(&mut self, t: &term::Term) -> io::Result<()> {
        let mut buf = Vec::with_capacity(self.cells.len());
        for c in &self.cells {
            let mut u = [0u16; 2];
            let encoded = c.ch.encode_utf16(&mut u);
            let ch = if encoded.len() == 1 { encoded[0] } else { b'?' as u16 };
            buf.push(term::CharInfo {
                unicode_char: ch,
                attributes: term::win_attr(c.fg, c.bg, c.bold),
            });
        }
        t.write_cells(&buf, self.cols, self.rows);
        Ok(())
    }

    #[cfg(unix)]
    pub(super) fn flush(&mut self, _t: &term::Term) -> io::Result<()> {
        use std::fmt::Write as _;
        let mut out = String::with_capacity(self.cols as usize * 8);
        let mut last_fg: Option<Rgb> = None;
        let mut last_bg: Option<Rgb> = None;
        let mut last_bold: Option<bool> = None;
        let mut cursor_next: Option<(u16, u16)> = None;

        for y in 0..self.rows {
            for x in 0..self.cols {
                let i = y as usize * self.cols as usize + x as usize;
                let c = self.cells[i];
                if c == self.prev[i] {
                    continue;
                }
                self.prev[i] = c;
                if cursor_next != Some((x, y)) {
                    let _ = write!(out, "\x1b[{};{}H", y + 1, x + 1);
                }
                if last_bold != Some(c.bold) {
                    if c.bold {
                        out.push_str("\x1b[1m");
                    } else {
                        out.push_str("\x1b[22m");
                    }
                    last_bold = Some(c.bold);
                }
                if last_fg != Some(c.fg) {
                    if self.truecolor {
                        let _ = write!(out, "\x1b[38;2;{};{};{}m", c.fg.0, c.fg.1, c.fg.2);
                    } else {
                        let _ = write!(out, "\x1b[38;5;{}m", rgb_to_256(c.fg));
                    }
                    last_fg = Some(c.fg);
                }
                if last_bg != Some(c.bg) {
                    if self.truecolor {
                        let _ = write!(out, "\x1b[48;2;{};{};{}m", c.bg.0, c.bg.1, c.bg.2);
                    } else {
                        let _ = write!(out, "\x1b[48;5;{}m", rgb_to_256(c.bg));
                    }
                    last_bg = Some(c.bg);
                }
                out.push(c.ch);
                cursor_next = Some((x + 1, y));
            }
        }
        if !out.is_empty() {
            let mut stdout = io::stdout().lock();
            stdout.write_all(out.as_bytes())?;
            stdout.flush()?;
        }
        Ok(())
    }
}

// ============================================================================
// Text Helpers
// ============================================================================

pub(super) fn truncate_chars(s: &str, max: usize) -> String {
    if max == 0 {
        return String::new();
    }
    let count = s.chars().count();
    if count <= max {
        return s.to_string();
    }
    if max == 1 {
        return "…".to_string();
    }
    let mut out: String = s.chars().take(max - 1).collect();
    out.push('…');
    out
}

pub(super) fn wrap_chars(s: &str, max_w: usize, max_lines: usize) -> Vec<String> {
    if max_w == 0 || max_lines == 0 {
        return Vec::new();
    }
    let mut lines = Vec::new();
    let mut cur = String::new();
    let mut cur_len = 0usize;
    for word in s.split_whitespace() {
        let wl = word.chars().count();
        if cur_len == 0 {
            if wl <= max_w {
                cur.push_str(word);
                cur_len = wl;
            } else {
                cur = truncate_chars(word, max_w);
                cur_len = cur.chars().count();
            }
        } else if cur_len + 1 + wl <= max_w {
            cur.push(' ');
            cur.push_str(word);
            cur_len += 1 + wl;
        } else {
            lines.push(cur);
            if lines.len() >= max_lines {
                return lines;
            }
            cur = if wl <= max_w {
                word.to_string()
            } else {
                truncate_chars(word, max_w)
            };
            cur_len = cur.chars().count();
        }
    }
    if !cur.is_empty() && lines.len() < max_lines {
        lines.push(cur);
    }
    lines
}
