use crate::cli;
use crate::options::{
    args_from_enabled, enabled_from_args, tab_opt_indices, Tab, ALL_TABS, INFO_ONLY_NOTIF_CATS,
    OPTS,
};
use crate::pipeline::{self, StatusReport};
use crate::{platform, updater};
use super::theme::*;
use super::Event;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::thread;

pub(super) enum Msg {
    Line(String),
    Done(bool),
    StatusDone(Result<StatusReport, String>),
    UpdateAvailable(String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PatchState {
    Checking,
    Unpatched,
    Patched,
    NotFound,
    Unknown,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Focus {
    Patch,
    Restore,
    ClearCache,
    Shortcut,
    UpdateBtn,
    TabBtn(Tab),
    Opt(usize),
    AsarInput,
    StatusBtn,
    ResetBtn,
    LogArea,
}

#[derive(Clone, Copy)]
pub(super) struct Hit {
    pub(super) x: u16,
    pub(super) y: u16,
    pub(super) w: u16,
    pub(super) h: u16,
    pub(super) target: Focus,
}

impl Hit {
    fn contains(self, col: u16, row: u16) -> bool {
        col >= self.x && col < self.x + self.w && row >= self.y && row < self.y + self.h
    }
}

pub(super) struct App {
    pub(super) enabled: [bool; OPTS.len()],
    pub(super) tab: Tab,
    pub(super) scroll: [usize; 6],
    pub(super) dev_unlocked: bool,
    /// Options as recorded in the currently patched client (None: not patched / unknown).
    pub(super) applied: Option<[bool; OPTS.len()]>,
    /// Load toggles from the patched client on the next status result.
    pub(super) sync_from_applied: bool,
    pub(super) log_scroll: usize,
    pub(super) asar: String,
    pub(super) editing_asar: bool,
    pub(super) focus: Focus,
    pub(super) running: bool,
    pub(super) silent: bool,
    pub(super) active_task: String,
    pub(super) logs: Vec<String>,
    pub(super) tgc_version: Option<String>,
    pub(super) patch_state: PatchState,
    pub(super) feedback: Option<(String, Rgb)>,
    pub(super) update_available: Option<String>,
    pub(super) updated_to: Option<String>,
    pub(super) hits: Vec<Hit>,
    pub(super) tx: Sender<Msg>,
    pub(super) rx: Receiver<Msg>,
}

/// App state and event loop for the TUI front-end.

impl App {
    pub(super) fn new() -> Self {
        let mut enabled = [false; OPTS.len()];
        for (i, opt) in OPTS.iter().enumerate() {
            enabled[i] = opt.default_on && opt.is_supported();
        }
        let (tx, rx) = channel();
        let mut app = Self {
            enabled,
            tab: Tab::Main,
            scroll: [0; 6],
            dev_unlocked: false,
            applied: None,
            sync_from_applied: true,
            log_scroll: 0,
            asar: String::new(),
            editing_asar: false,
            focus: Focus::Patch,
            running: false,
            silent: false,
            active_task: String::new(),
            logs: Vec::new(),
            tgc_version: None,
            patch_state: PatchState::Checking,
            feedback: None,
            update_available: None,
            updated_to: None,
            hits: Vec::new(),
            tx,
            rx,
        };
        app.start_status_check(true);
        app
    }

    pub(super) fn visible_tabs(&self) -> &'static [Tab] {
        if self.dev_unlocked {
            &ALL_TABS[..]
        } else {
            &ALL_TABS[..5]
        }
    }

    /// Hidden developer tab: toggled with the backtick / `ё` key.
    fn toggle_dev(&mut self) {
        self.dev_unlocked = !self.dev_unlocked;
        if self.dev_unlocked {
            self.feedback = Some((
                "DEV-режим включён: вкладка 6 (` или ё — скрыть)".to_string(),
                STATUS_OK,
            ));
        } else {
            if self.tab == Tab::Dev {
                self.switch_tab(Tab::Main);
            }
            self.feedback = Some(("DEV-режим выключен".to_string(), TEXT_MUTED));
        }
    }

    fn reset_defaults(&mut self) {
        for (i, opt) in OPTS.iter().enumerate() {
            self.enabled[i] = opt.default_on && opt.is_supported();
        }
        self.feedback = Some(("настройки сброшены к рекомендуемым".to_string(), STATUS_OK));
    }

    pub(super) fn set_all_notifs(&mut self, value: bool) {
        for (i, opt) in OPTS.iter().enumerate() {
            if opt.tab == Tab::Notifs && opt.is_supported() {
                self.enabled[i] = value;
            }
        }
        let msg = if value {
            "скрыты все категории уведомлений"
        } else {
            "включены все категории уведомлений"
        };
        self.feedback = Some((msg.to_string(), TEXT_MUTED));
    }

    pub(super) fn set_info_notifs(&mut self) {
        for (i, opt) in OPTS.iter().enumerate() {
            if opt.tab == Tab::Notifs && opt.is_supported() {
                self.enabled[i] = INFO_ONLY_NOTIF_CATS.contains(&opt.notif_cat);
            }
        }
        self.feedback = Some(("скрыты инфо-уведомления".to_string(), TEXT_MUTED));
    }

    pub(super) fn recommended_counts(&self) -> (usize, usize) {
        let total = OPTS
            .iter()
            .filter(|o| o.recommended && o.is_supported() && o.tab != Tab::Dev)
            .count();
        let on = OPTS
            .iter()
            .enumerate()
            .filter(|(i, o)| o.recommended && o.is_supported() && o.tab != Tab::Dev && self.enabled[*i])
            .count();
        (on, total)
    }

    pub(super) fn optional_on_count(&self) -> usize {
        OPTS.iter()
            .enumerate()
            .filter(|(i, o)| !o.recommended && o.is_supported() && o.tab != Tab::Dev && self.enabled[*i])
            .count()
    }

    pub(super) fn selected_notif_cats(&self) -> Vec<&'static str> {
        OPTS.iter()
            .enumerate()
            .filter(|(i, o)| !o.notif_cat.is_empty() && o.is_supported() && self.enabled[*i])
            .map(|(_, o)| o.notif_cat)
            .collect()
    }

    pub(super) fn patch_args(&self) -> Vec<String> {
        args_from_enabled(&self.enabled, &self.asar)
    }

    fn custom_asar_path(&self) -> Option<PathBuf> {
        let s = self.asar.trim();
        if s.is_empty() {
            None
        } else {
            Some(PathBuf::from(s))
        }
    }

    fn start_status_check(&mut self, silent: bool) {
        if self.running {
            return;
        }
        self.running = true;
        self.silent = silent;
        self.active_task = "Статус".to_string();
        let asar_opt = self.custom_asar_path();
        if !silent {
            self.logs.clear();
            self.log_scroll = 0;
            self.feedback = None;
            let preview = match &asar_opt {
                Some(p) => format!(">>> tgc-patch --status --asar {}", p.display()),
                None => ">>> tgc-patch --status".to_string(),
            };
            self.logs.push(preview);
        }
        let tx = self.tx.clone();
        thread::spawn(move || match pipeline::resolve_asar_path(asar_opt.as_deref()) {
            Ok(asar_path) => {
                let report = pipeline::inspect_status(&asar_path);
                if !silent {
                    let mut sink = |line: &str| {
                        let _ = tx.send(Msg::Line(line.to_string()));
                    };
                    pipeline::emit_status(&report, &mut sink);
                }
                let _ = tx.send(Msg::StatusDone(Ok(report)));
            }
            Err(e) => {
                if !silent {
                    let _ = tx.send(Msg::Line(format!("[ERR] {e}")));
                }
                let _ = tx.send(Msg::StatusDone(Err(e)));
            }
        });
    }

    fn spawn_worker<F>(&mut self, label: &str, cmd_preview: String, work: F)
    where
        F: FnOnce(&mut dyn FnMut(&str)) -> Result<(), String> + Send + 'static,
    {
        if self.running {
            return;
        }
        self.running = true;
        self.silent = false;
        self.active_task = label.to_string();
        self.logs.clear();
        self.log_scroll = 0;
        self.feedback = None;
        self.logs.push(format!(">>> {cmd_preview}"));
        let tx = self.tx.clone();
        thread::spawn(move || {
            let mut sink = |line: &str| {
                let _ = tx.send(Msg::Line(line.to_string()));
            };
            let ok = match work(&mut sink) {
                Ok(()) => true,
                Err(err) => {
                    let _ = tx.send(Msg::Line(format!("[ERR] {err}")));
                    false
                }
            };
            let _ = tx.send(Msg::Done(ok));
        });
    }

    pub(super) fn apply_status_report(&mut self, res: Result<StatusReport, String>) -> bool {
        match res {
            Err(_) => {
                self.tgc_version = None;
                self.patch_state = PatchState::NotFound;
                self.applied = None;
                self.sync_from_applied = false;
                false
            }
            Ok(report) => {
                if report.inspect_error.is_some() {
                    self.tgc_version = None;
                    self.patch_state = PatchState::Unknown;
                    self.applied = None;
                } else {
                    self.tgc_version =
                        if !report.tgc_version.is_empty() && report.tgc_version != "unknown" {
                            Some(report.tgc_version)
                        } else {
                            None
                        };
                    self.patch_state = if report.patched {
                        PatchState::Patched
                    } else {
                        PatchState::Unpatched
                    };
                    self.applied = match (&self.patch_state, report.applied_args) {
                        (PatchState::Patched, Some(a)) => Some(enabled_from_args(&a)),
                        _ => None,
                    };
                }
                if self.sync_from_applied {
                    if let Some(a) = self.applied {
                        self.enabled = a;
                    }
                    self.sync_from_applied = false;
                }
                true
            }
        }
    }

    pub(super) fn drain_messages(&mut self) -> bool {
        let mut changed = false;
        while let Ok(msg) = self.rx.try_recv() {
            changed = true;
            match msg {
                Msg::UpdateAvailable(ver) => {
                    self.update_available = Some(ver);
                }
                Msg::Line(line) => {
                    self.logs.push(line);
                }
                Msg::StatusDone(res) => {
                    let was_silent = self.silent;
                    self.running = false;
                    self.silent = false;
                    let ok = self.apply_status_report(res);
                    if !was_silent {
                        self.feedback = Some((
                            if ok {
                                "статус обновлён".to_string()
                            } else {
                                "не удалось проверить статус".to_string()
                            },
                            if ok { STATUS_OK } else { STATUS_ERR },
                        ));
                    } else {
                        self.logs.clear();
                    }
                }
                Msg::Done(ok) => {
                    let task = self.active_task.clone();
                    self.running = false;
                    self.silent = false;
                    if ok && task == "Обновление" {
                        self.updated_to = self.update_available.take();
                    }
                    self.feedback = Some((
                        if ok {
                            format!("{task}: готово")
                        } else {
                            format!("{task}: ошибка")
                        },
                        if ok { STATUS_OK } else { STATUS_ERR },
                    ));
                    if matches!(task.as_str(), "Патч" | "Откат") {
                        self.sync_from_applied = true;
                        self.start_status_check(true);
                    }
                }
            }
        }
        changed
    }

    pub(super) fn switch_tab(&mut self, tab: Tab) {
        self.tab = tab;
        self.editing_asar = false;
        self.focus = match tab {
            Tab::System => Focus::AsarInput,
            _ => tab_opt_indices(tab)
                .first()
                .copied()
                .map(Focus::Opt)
                .unwrap_or(Focus::TabBtn(tab)),
        };
    }

    fn tab_focus_items(&self) -> Vec<Focus> {
        if self.tab == Tab::System {
            vec![Focus::AsarInput, Focus::StatusBtn, Focus::ResetBtn]
        } else {
            tab_opt_indices(self.tab)
                .into_iter()
                .map(Focus::Opt)
                .collect()
        }
    }

    fn activate(&mut self, target: Focus) {
        if self.running {
            return;
        }
        match target {
            Focus::Patch => {
                let patch_args = self.patch_args();
                let preview = format!("tgc-patch {}", patch_args.join(" "));
                let mut argv = Vec::with_capacity(patch_args.len() + 1);
                argv.push("tgc-patch".to_string());
                argv.extend(patch_args);
                let req = cli::parse_args(&argv);
                let rec = cli::recorded_args(&argv);
                self.spawn_worker("Патч", preview, move |log| {
                    let asar_path = pipeline::resolve_asar_path(req.asar_arg.as_deref())?;
                    pipeline::apply_patch(&asar_path, &req.opts, &rec, false, log)?;
                    Ok(())
                });
            }
            Focus::Restore => {
                let asar_opt = self.custom_asar_path();
                let preview = match &asar_opt {
                    Some(p) => format!("tgc-patch --restore --asar {}", p.display()),
                    None => "tgc-patch --restore".to_string(),
                };
                self.spawn_worker("Откат", preview, move |log| {
                    let asar_path = pipeline::resolve_asar_path(asar_opt.as_deref())?;
                    pipeline::restore_backup(&asar_path, true, log)
                });
            }
            Focus::ClearCache => {
                self.spawn_worker("Очистка кэша", "tgc-patch --clear-cache".to_string(), |log| {
                    pipeline::clear_cache(log)
                });
            }
            Focus::Shortcut => {
                let asar_opt = self.custom_asar_path();
                let preview = match &asar_opt {
                    Some(p) => format!("tgc-patch --shortcut --asar {}", p.display()),
                    None => "tgc-patch --shortcut".to_string(),
                };
                self.spawn_worker("Ярлык", preview, move |log| {
                    let asar_path = pipeline::resolve_asar_path(asar_opt.as_deref())?;
                    let p = platform::create_direct_shortcut(&asar_path)?;
                    log(&format!("[OK] Created direct shortcut: {}", p.display()));
                    Ok(())
                });
            }
            Focus::UpdateBtn => {
                if self.update_available.is_some() {
                    self.spawn_worker("Обновление", "tgc-patch --update".to_string(), |log| {
                        match updater::perform_update(log)? {
                            Some(_) => Ok(()),
                            None => {
                                log(&format!("[OK] Already up to date: v{}", crate::VERSION));
                                Ok(())
                            }
                        }
                    });
                }
            }
            Focus::TabBtn(t) => self.switch_tab(t),
            Focus::Opt(i) => {
                if let Some(spec) = OPTS.get(i) {
                    if spec.is_supported() {
                        self.enabled[i] = !self.enabled[i];
                    }
                }
            }
            Focus::AsarInput => self.editing_asar = !self.editing_asar,
            Focus::StatusBtn => self.start_status_check(false),
            Focus::ResetBtn => self.reset_defaults(),
            Focus::LogArea => {}
        }
    }

    fn move_vertical(&mut self, delta: isize) {
        let items = self.tab_focus_items();
        if items.is_empty() {
            return;
        }
        if let Some(pos) = items.iter().position(|f| *f == self.focus) {
            let next = (pos as isize + delta).clamp(0, items.len() as isize - 1) as usize;
            self.focus = items[next];
        } else {
            self.focus = if delta >= 0 {
                items[0]
            } else {
                *items.last().unwrap()
            };
        }
    }

    pub(super) fn handle_event(&mut self, ev: Event) -> bool {
        if self.editing_asar {
            match ev {
                Event::Esc | Event::Enter => {
                    self.editing_asar = false;
                    return false;
                }
                Event::Backspace => {
                    self.asar.pop();
                    return false;
                }
                Event::Char(c) => {
                    if self.asar.len() < 260 {
                        self.asar.push(c);
                    }
                    return false;
                }
                Event::Quit => return true,
                _ => return false,
            }
        }

        match ev {
            Event::Quit => return true,
            Event::Esc => return true,
            Event::Char('q') | Event::Char('Q') | Event::Char('й') | Event::Char('Й') => {
                return true
            }
            Event::Char('1') => self.switch_tab(Tab::Main),
            Event::Char('2') => self.switch_tab(Tab::Perf),
            Event::Char('3') => self.switch_tab(Tab::Misc),
            Event::Char('4') => self.switch_tab(Tab::Notifs),
            Event::Char('5') => self.switch_tab(Tab::System),
            Event::Char('6') if self.dev_unlocked => self.switch_tab(Tab::Dev),
            Event::Char('`') | Event::Char('~') | Event::Char('ё') | Event::Char('Ё') => self.toggle_dev(),
            Event::Char('u') | Event::Char('U') | Event::Char('г') | Event::Char('Г') => {
                self.activate(Focus::UpdateBtn);
            }
            Event::Char('i') | Event::Char('I') | Event::Char('ш') | Event::Char('Ш') => {
                if self.tab == Tab::Notifs {
                    self.set_info_notifs();
                }
            }
            Event::Char('a') | Event::Char('A') | Event::Char('ф') | Event::Char('Ф') => {
                if self.tab == Tab::Notifs {
                    self.set_all_notifs(true);
                }
            }
            Event::Char('n') | Event::Char('N') | Event::Char('т') | Event::Char('Т') => {
                if self.tab == Tab::Notifs {
                    self.set_all_notifs(false);
                }
            }
            Event::Tab => {
                let next = (self.tab.index() + 1) % self.visible_tabs().len();
                self.switch_tab(self.visible_tabs()[next]);
            }
            Event::BackTab => {
                let prev = (self.tab.index() + self.visible_tabs().len() - 1) % self.visible_tabs().len();
                self.switch_tab(self.visible_tabs()[prev]);
            }
            Event::Left => {
                let prev = (self.tab.index() + self.visible_tabs().len() - 1) % self.visible_tabs().len();
                self.switch_tab(self.visible_tabs()[prev]);
            }
            Event::Right => {
                let next = (self.tab.index() + 1) % self.visible_tabs().len();
                self.switch_tab(self.visible_tabs()[next]);
            }
            Event::Up | Event::WheelUp => {
                if self.running {
                    self.log_scroll = self.log_scroll.saturating_add(1);
                } else {
                    self.move_vertical(-1);
                }
            }
            Event::Down | Event::WheelDown => {
                if self.running {
                    self.log_scroll = self.log_scroll.saturating_sub(1);
                } else {
                    self.move_vertical(1);
                }
            }
            Event::PageUp => {
                if self.running {
                    self.log_scroll = self.log_scroll.saturating_add(6);
                } else {
                    self.move_vertical(-5);
                }
            }
            Event::PageDown => {
                if self.running {
                    self.log_scroll = self.log_scroll.saturating_sub(6);
                } else {
                    self.move_vertical(5);
                }
            }
            Event::Space => {
                if matches!(self.focus, Focus::Opt(_)) || self.focus == Focus::AsarInput {
                    self.activate(self.focus);
                }
            }
            Event::Enter => {
                if matches!(self.focus, Focus::Opt(_)) {
                    self.activate(Focus::Patch);
                } else {
                    self.activate(self.focus);
                }
            }
            Event::Click { col, row } => {
                if let Some(hit) = self.hits.iter().rev().find(|h| h.contains(col, row)).copied() {
                    self.focus = hit.target;
                    self.activate(hit.target);
                }
            }
            Event::Char(_) | Event::Resize | Event::Backspace => {}
        }
        false
    }
}
