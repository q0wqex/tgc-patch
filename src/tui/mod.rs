//! Zero-dependency cross-platform retro TUI front-end.
//! - Windows (7–11, 32/64-bit): universal 16-color `WriteConsoleOutputW` + `ReadConsoleInputW`
//!   (no VT100/ANSI dependency, works identically on legacy conhost and Windows Terminal).
//! - macOS / Unix: `termios` + ANSI (256-color / truecolor diff) + SGR mouse.
//! Patch logic stays in CLI mode: every action re-launches this executable with
//! matching flags and streams stdout/stderr into the live log area.

mod app;
mod canvas;
mod render;
#[cfg(windows)]
#[path = "term_win.rs"]
mod term;
#[cfg(unix)]
#[path = "term_unix.rs"]
mod term;
mod theme;

use self::canvas::Canvas;
use std::thread;
use std::time::{Duration, Instant};

pub(super) enum Event {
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


pub fn available() -> bool {
    term::is_available()
}

pub fn run() -> Result<(), String> {
    let mut term = term::Term::enter().map_err(|e| format!("Failed to initialize TUI: {e}"))?;
    #[cfg(unix)]
    let truecolor = term::supports_truecolor();
    #[cfg(windows)]
    let truecolor = false;
    let (cols, rows) = term.size();
    let mut canvas = canvas::Canvas::new(cols, rows, truecolor);
    let mut app = app::App::new();
    term.set_title(&format!("TGC Patch v{}", env!("CARGO_PKG_VERSION")));

    {
        let tx = app.tx.clone();
        thread::spawn(move || {
            if let Ok(Some(info)) = crate::updater::check_for_update() {
                let _ = tx.send(app::Msg::UpdateAvailable(info.version));
            }
        });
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
            let _ = canvas.flush(&term);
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

#[cfg(test)]
mod tests {
    use super::app::{App, PatchState};
    use super::canvas::{truncate_chars, wrap_chars, Canvas};
    use crate::options::{Tab, ALL_NOTIF_CATS, ALL_TABS, INFO_ONLY_NOTIF_CATS, OPTS};
    use super::term;
    use super::theme::*;


    #[test]
    fn default_args_enable_recommended_only() {
        let app = App::new();
        let expected_rec = OPTS
            .iter()
            .filter(|o| o.recommended && o.is_supported() && o.tab != Tab::Dev)
            .count();
        assert_eq!(app.recommended_counts(), (expected_rec, expected_rec));
        assert_eq!(app.optional_on_count(), 0);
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
            .filter(|o| o.recommended && o.is_supported() && o.tab != Tab::Dev)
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
    fn granular_notifs_and_editable_transfer_flags() {
        let mut app = App::new();
        let et_idx = OPTS.iter().position(|o| o.flag_when_on == "--editable-transfer").unwrap();
        let jp_idx = OPTS.iter().position(|o| o.notif_cat == "fortune_jackpot").unwrap();
        let ev_idx = OPTS.iter().position(|o| o.notif_cat == "events_created").unwrap();
        app.enabled[et_idx] = true;
        app.enabled[jp_idx] = true;
        app.enabled[ev_idx] = true;
        assert_eq!(
            app.patch_args(),
            vec!["--cli", "--editable-transfer", "--mute-notifs=fortune_jackpot,events_created"]
        );
        app.set_all_notifs(true);
        assert_eq!(app.selected_notif_cats().len(), ALL_NOTIF_CATS.len());
        app.set_info_notifs();
        assert_eq!(app.selected_notif_cats().len(), INFO_ONLY_NOTIF_CATS.len());
        app.set_all_notifs(false);
        assert_eq!(app.selected_notif_cats().len(), 0);
    }

    #[test]
    fn windows_only_options_match_platform_flags() {
        for (i, o) in OPTS.iter().enumerate() {
            let want_win_only = o.flag_when_off == "--no-dpi" || o.flag_when_off == "--no-auto-priority";
            assert_eq!(o.windows_only, want_win_only, "option {i} ({})", o.title);
        }
    }

    #[test]
    fn notif_cats_match_patcher_catalog() {
        let tui_cats: Vec<&str> = OPTS
            .iter()
            .filter(|o| !o.notif_cat.is_empty())
            .map(|o| o.notif_cat)
            .collect();
        for cat in ALL_NOTIF_CATS {
            assert!(tui_cats.contains(cat), "missing notif cat in TUI: {cat}");
        }
        assert_eq!(tui_cats.len(), ALL_NOTIF_CATS.len());
    }

    #[test]
    fn render_all_tabs_fit_80x24() {
        let mut app = App::new();
        app.tgc_version = Some("1.28.2".to_string());
        app.patch_state = PatchState::Patched;
        let mut cv = Canvas::new(80, 24, false);
        for tab in ALL_TABS {
            app.switch_tab(tab);
            app.render(&mut cv);
            for h in &app.hits {
                assert!(h.x + h.w <= 80 && h.y + h.h <= 24);
            }
        }
    }

    #[test]
    fn wrap_and_truncate_handle_cyrillic() {
        assert_eq!(truncate_chars("Привет мир", 6), "Приве…");
        let lines = wrap_chars("один два три четыре пять", 10, 4);
        assert!(lines.len() >= 2);
    }

    #[cfg(windows)]
    #[test]
    fn win16_contrast_never_collides() {
        for (fg, bg) in [
            (TEXT_PRIMARY, BG_WINDOW),
            (TEXT_MUTED, BG_WINDOW),
            (AMBER_TEXT, AMBER_FILL),
            (STATUS_OK, BG_WINDOW),
            (STATUS_ERR, BG_WINDOW),
            (AMBER_FOCUS, BG_TAB_ACTIVE),
        ] {
            let a = term::win_attr(fg, bg, false);
            assert_ne!(a & 0x0f, (a >> 4) & 0x0f);
        }
    }
}
