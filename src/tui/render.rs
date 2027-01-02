use super::app::{App, Focus, Hit, PatchState};
use super::canvas::{truncate_chars, wrap_chars, Canvas};
use super::theme::*;
use crate::options::{tab_counts, tab_opt_indices, Tab, OPTS};

impl App {
    fn status_badge(&self) -> (&'static str, Rgb) {
        match self.patch_state {
            PatchState::Checking => ("[проверка…]", TEXT_DIM),
            PatchState::Patched => ("[пропатчен]", STATUS_OK),
            PatchState::Unpatched => ("[оригинал]", STATUS_WARN),
            PatchState::NotFound => ("[не найден]", STATUS_ERR),
            PatchState::Unknown => ("[неизвестно]", TEXT_DIM),
        }
    }

    pub(super) fn render(&mut self, cv: &mut Canvas) {
        self.hits.clear();
        let cols = cv.cols;
        let rows = cv.rows;
        cv.clear(BG_WINDOW);

        let card_w = cols.min(92).max(20);
        let card_h = rows.min(30).max(16);
        let card_x = cols.saturating_sub(card_w) / 2;
        let card_y = rows.saturating_sub(card_h) / 2;
        cv.draw_box(card_x, card_y, card_w, card_h, BORDER_SUBTLE, BG_WINDOW);

        let ix = card_x + 2;
        let iw = card_w.saturating_sub(4);
        let mut y = card_y + 1;

        // --- Header row 1: Title + status badge + [ ПРОПАТЧИТЬ ] ---
        let patch_w = 22u16.min(iw / 2);
        let patch_x = ix + iw.saturating_sub(patch_w);
        let title = match &self.tgc_version {
            Some(v) => format!("Tortuga Game Club {v}"),
            None => "Tortuga Game Club".to_string(),
        };
        let max_title = iw.saturating_sub(patch_w + 2) as usize;
        let t_str = truncate_chars(&title, max_title);
        cv.put(ix, y, TEXT_PRIMARY, BG_WINDOW, true, &t_str);
        let (badge, badge_col) = self.status_badge();
        let bx = ix + t_str.chars().count() as u16 + 1;
        if bx + badge.chars().count() as u16 <= patch_x.saturating_sub(1) {
            cv.put(bx, y, badge_col, BG_WINDOW, false, badge);
        }
        let patch_bg = if self.running {
            AMBER_DISABLED
        } else if self.focus == Focus::Patch {
            AMBER_FOCUS
        } else {
            AMBER_FILL
        };
        let patch_label = if self.running {
            "  выполняется…  "
        } else {
            "ПРОПАТЧИТЬ [⏎]"
        };
        cv.fill(patch_x, y, patch_w, patch_bg);
        cv.put_center(patch_x, y, patch_w, AMBER_TEXT, patch_bg, true, patch_label);
        self.hits.push(Hit {
            x: patch_x,
            y,
            w: patch_w,
            h: 1,
            target: Focus::Patch,
        });
        y += 1;

        // --- Header row 2: Summary / feedback / update notice ---
        let (rec_on, rec_total) = self.recommended_counts();
        let opt_on = self.optional_on_count();
        let info_max = iw.saturating_sub(1) as usize;
        if self.running && !self.silent {
            let msg = format!("Выполняется: {}…", self.active_task);
            cv.put(ix, y, STATUS_WARN, BG_WINDOW, false, &truncate_chars(&msg, info_max));
        } else if let Some((msg, col)) = &self.feedback {
            cv.put(ix, y, *col, BG_WINDOW, false, &truncate_chars(msg, info_max));
        } else if let Some(ver) = &self.updated_to {
            let msg = format!("Обновлено до v{ver} — перезапустите программу");
            cv.put(ix, y, STATUS_OK, BG_WINDOW, false, &truncate_chars(&msg, info_max));
        } else if let Some(ver) = &self.update_available {
            let msg = format!(
                "tgc-patch v{} → доступна v{ver} [Обновить (u)]",
                env!("CARGO_PKG_VERSION")
            );
            let disp = truncate_chars(&msg, info_max);
            cv.put(ix, y, AMBER_FOCUS, BG_WINDOW, true, &disp);
            self.hits.push(Hit {
                x: ix,
                y,
                w: disp.chars().count() as u16,
                h: 1,
                target: Focus::UpdateBtn,
            });
        } else {
            let msg = format!(
                "tgc-patch v{}{} • реком.: {rec_on}/{rec_total} • опц.: {opt_on}",
                env!("CARGO_PKG_VERSION"),
                if self.dev_unlocked { " DEV" } else { "" }
            );
            cv.put(ix, y, TEXT_DIM, BG_WINDOW, false, &truncate_chars(&msg, info_max));
        }
        y += 1;

        // --- Header row 3: Secondary action buttons ---
        let mut bx = ix;
        for (label, target) in [
            (" Откатить ", Focus::Restore),
            (" Очистить кэш ", Focus::ClearCache),
            (" Ярлык ", Focus::Shortcut),
        ] {
            let w = label.chars().count() as u16;
            if bx + w > ix + iw {
                break;
            }
            let focused = self.focus == target;
            let bg = if focused { BG_BTN_SEC_FOCUS } else { BG_BTN_SEC };
            let fg = if focused { TEXT_PRIMARY } else { TEXT_MUTED };
            cv.put(bx, y, fg, bg, focused, label);
            self.hits.push(Hit {
                x: bx,
                y,
                w,
                h: 1,
                target,
            });
            bx += w + 2;
        }
        y += 1;

        // Divider above tabs
        cv.hline(ix, y, iw, BORDER_SUBTLE, BG_WINDOW);
        y += 1;

        // --- Tab bar ---
        let mut tx = ix;
        for (i, tab) in self.visible_tabs().iter().enumerate() {
            let active = self.tab == *tab;
            let label = if *tab == Tab::System {
                format!(" {} {} ", i + 1, tab.label())
            } else {
                let (on, total) = tab_counts(&self.enabled, *tab);
                format!(" {} {} {on}/{total} ", i + 1, tab.label())
            };
            let w = label.chars().count() as u16;
            if tx + w > ix + iw {
                break;
            }
            let bg = if active { BG_TAB_ACTIVE } else { BG_BTN_SEC };
            let fg = if active { AMBER_FOCUS } else { TEXT_MUTED };
            cv.put(tx, y, fg, bg, active, &label);
            self.hits.push(Hit {
                x: tx,
                y,
                w,
                h: 1,
                target: Focus::TabBtn(*tab),
            });
            tx += w + 1;
        }
        y += 1;

        cv.hline(ix, y, iw, BORDER_SUBTLE, BG_WINDOW);
        y += 1;

        // Reserve bottom: divider (1) + desc title (1) + desc body (2) + footer (1) = 5 + border (1)
        let footer_y = card_y + card_h - 2;
        let desc_div_y = footer_y.saturating_sub(5);
        let list_h = desc_div_y.saturating_sub(y) as usize;

        if self.running && !self.silent || (!self.logs.is_empty() && !self.silent && matches!(self.active_task.as_str(), "Патч" | "Откат" | "Очистка кэша" | "Ярлык" | "Обновление" | "Статус")) {
            // Show live log if task running or user just finished a visible task
            self.render_log(cv, ix, y, iw, list_h);
        } else if self.tab == Tab::System {
            self.render_system_tab(cv, ix, y, iw, list_h);
        } else {
            self.render_opt_list(cv, ix, y, iw, list_h);
        }

        // --- Description panel ---
        cv.hline(ix, desc_div_y, iw, BORDER_SUBTLE, BG_WINDOW);
        let (dt, db) = self.description_text();
        cv.put(
            ix,
            desc_div_y + 1,
            AMBER_FOCUS,
            BG_WINDOW,
            true,
            &truncate_chars(&dt, iw as usize),
        );
        let wrapped = wrap_chars(db, iw as usize, 2);
        for (li, line) in wrapped.iter().enumerate() {
            cv.put(ix, desc_div_y + 2 + li as u16, TEXT_MUTED, BG_WINDOW, false, line);
        }

        // --- Footer hints ---
        cv.hline(ix, footer_y.saturating_sub(1), iw, BORDER_SUBTLE, BG_WINDOW);
        let hint = if self.editing_asar {
            "Введите путь к app.asar • Enter / Esc — завершить"
        } else if self.tab == Tab::Notifs {
            "↑↓ выбор  Space скр/показ  i инфо  a все  n снять  1–5  ⏎ патч  q"
        } else {
            "↑↓ выбор  Space вкл/выкл  1–5 вкладки  ⏎ патч  q выход"
        };
        cv.put(
            ix,
            footer_y,
            TEXT_DIM,
            BG_WINDOW,
            false,
            &truncate_chars(hint, iw as usize),
        );
    }

    fn render_opt_list(&mut self, cv: &mut Canvas, x: u16, y: u16, w: u16, h: usize) {
        if h == 0 {
            return;
        }
        let items = tab_opt_indices(self.tab);
        let ti = self.tab.index();
        let focused_pos = match self.focus {
            Focus::Opt(fi) => items.iter().position(|&id| id == fi),
            _ => None,
        };
        if let Some(fp) = focused_pos {
            if fp < self.scroll[ti] {
                self.scroll[ti] = fp;
            } else if fp >= self.scroll[ti] + h {
                self.scroll[ti] = fp + 1 - h;
            }
        }
        let max_scroll = items.len().saturating_sub(h);
        if self.scroll[ti] > max_scroll {
            self.scroll[ti] = max_scroll;
        }
        let start = self.scroll[ti];
        for row in 0..h {
            let idx_in_list = start + row;
            if idx_in_list >= items.len() {
                break;
            }
            let opt_idx = items[idx_in_list];
            let spec = &OPTS[opt_idx];
            let ry = y + row as u16;
            let supported = spec.is_supported();
            let on = supported && self.enabled[opt_idx];
            let is_notif = !spec.notif_cat.is_empty();
            let focused = self.focus == Focus::Opt(opt_idx);
            let bg = if focused { BG_OPT_FOCUS } else { BG_WINDOW };
            cv.fill(x, ry, w, bg);
            let ptr = if focused { "▸" } else { " " };
            let mark = if !supported {
                "  —     "
            } else if is_notif {
                if on { "■ Скрыто" } else { "□ Показ " }
            } else if on {
                "■ Вкл   "
            } else {
                "□ Выкл  "
            };
            let mark_col = if !supported {
                TEXT_DIM
            } else if on {
                if is_notif { STATUS_WARN } else { STATUS_OK }
            } else {
                TEXT_MUTED
            };
            let tag = if !supported {
                "Win"
            } else if is_notif {
                ""
            } else if spec.recommended {
                "реком."
            } else {
                "опц."
            };
            let tag_col = if !supported {
                TEXT_DIM
            } else if spec.recommended {
                TEXT_MUTED
            } else {
                TEXT_DIM
            };
            let changed = self.applied.is_some_and(|a| supported && a[opt_idx] != self.enabled[opt_idx]);
            let (tag, tag_col) = if changed { ("изм.", STATUS_WARN) } else { (tag, tag_col) };
            cv.put(x, ry, AMBER_FOCUS, bg, focused, ptr);
            cv.put(x + 2, ry, mark_col, bg, on, mark);
            let tag_w = tag.chars().count() as u16;
            let max_title = w.saturating_sub(11 + tag_w + if tag_w > 0 { 1 } else { 0 }) as usize;
            let title_col = if !supported {
                TEXT_DIM
            } else if focused || on {
                TEXT_PRIMARY
            } else {
                TEXT_MUTED
            };
            cv.put(
                x + 11,
                ry,
                title_col,
                bg,
                focused,
                &truncate_chars(spec.title, max_title),
            );
            if tag_w > 0 && w > tag_w + 12 {
                cv.put(x + w - tag_w, ry, tag_col, bg, false, tag);
            }
            self.hits.push(Hit {
                x,
                y: ry,
                w,
                h: 1,
                target: Focus::Opt(opt_idx),
            });
        }
    }

    fn render_system_tab(&mut self, cv: &mut Canvas, x: u16, y: u16, w: u16, h: usize) {
        if h < 4 {
            return;
        }
        cv.put(x, y, TEXT_MUTED, BG_WINDOW, false, "Путь к app.asar (пусто = автопоиск):");
        let input_y = y + 1;
        let focused_in = self.focus == Focus::AsarInput || self.editing_asar;
        let bg = if focused_in { BG_OPT_FOCUS } else { BG_PANEL };
        cv.fill(x, input_y, w, bg);
        let disp = if self.asar.is_empty() {
            if self.editing_asar {
                "│".to_string()
            } else {
                "(автопоиск)".to_string()
            }
        } else if self.editing_asar {
            format!("{}│", self.asar)
        } else {
            self.asar.clone()
        };
        let fg = if self.asar.is_empty() && !self.editing_asar {
            TEXT_DIM
        } else {
            TEXT_PRIMARY
        };
        cv.put(
            x + 1,
            input_y,
            fg,
            bg,
            focused_in,
            &truncate_chars(&disp, w.saturating_sub(2) as usize),
        );
        self.hits.push(Hit {
            x,
            y: input_y,
            w,
            h: 1,
            target: Focus::AsarInput,
        });

        let btn_y = y + 3;
        let mut bx = x;
        for (label, target) in [
            (" Проверить статус ", Focus::StatusBtn),
            (" Сбросить к рекомендуемым ", Focus::ResetBtn),
        ] {
            let bw = label.chars().count() as u16;
            if bx + bw > x + w {
                break;
            }
            let focused = self.focus == target;
            let bbg = if focused { BG_BTN_SEC_FOCUS } else { BG_BTN_SEC };
            let bfg = if focused { TEXT_PRIMARY } else { TEXT_MUTED };
            cv.put(bx, btn_y, bfg, bbg, focused, label);
            self.hits.push(Hit {
                x: bx,
                y: btn_y,
                w: bw,
                h: 1,
                target,
            });
            bx += bw + 2;
        }

        if h >= 7 {
            let cats = self.selected_notif_cats();
            let notif_summary = if cats.is_empty() {
                "нет (все показываются)".to_string()
            } else {
                cats.join(", ")
            };
            let tip_lines = wrap_chars(
                &format!("Скрытые уведомления: {notif_summary}"),
                w as usize,
                3,
            );
            for (li, line) in tip_lines.iter().enumerate() {
                if 5 + li >= h {
                    break;
                }
                cv.put(x, y + 5 + li as u16, TEXT_DIM, BG_WINDOW, false, line);
            }
        }
    }

    fn render_log(&mut self, cv: &mut Canvas, x: u16, y: u16, w: u16, h: usize) {
        if h == 0 {
            return;
        }
        cv.fill_rect(x, y, w, h as u16, BG_LOG);
        let max_scroll = self.logs.len().saturating_sub(h);
        if self.log_scroll > max_scroll {
            self.log_scroll = max_scroll;
        }
        let end = self.logs.len().saturating_sub(self.log_scroll);
        let start = end.saturating_sub(h);
        for (row, line) in self.logs[start..end].iter().enumerate() {
            let col = if line.starts_with("[OK]") {
                STATUS_OK
            } else if line.starts_with("[ERR]") || line.starts_with("Error") {
                STATUS_ERR
            } else if line.starts_with("[WARN]") {
                STATUS_WARN
            } else if line.starts_with(">>>") {
                AMBER_FOCUS
            } else {
                TEXT_MUTED
            };
            cv.put(
                x + 1,
                y + row as u16,
                col,
                BG_LOG,
                false,
                &truncate_chars(line, w.saturating_sub(2) as usize),
            );
        }
        self.hits.push(Hit {
            x,
            y,
            w,
            h: h as u16,
            target: Focus::LogArea,
        });
    }

    fn description_text(&self) -> (String, &'static str) {
        match self.focus {
            Focus::Opt(i) if i < OPTS.len() => {
                let s = &OPTS[i];
                let state = if !s.is_supported() {
                    "только Windows"
                } else if !s.notif_cat.is_empty() {
                    if self.enabled[i] { "скрыто" } else { "показывается" }
                } else if self.enabled[i] {
                    "включено"
                } else {
                    "выключено"
                };
                (format!("{} ({state})", s.title), s.desc)
            }
            Focus::AsarInput => (
                "Путь к app.asar".to_string(),
                "Оставьте пустым для автопоиска. Нажмите Space/Enter или кликните, чтобы изменить вручную.",
            ),
            Focus::StatusBtn => (
                "Проверить статус".to_string(),
                "Запрашивает версию Tortuga Game Club, состояние патча и размер кэша SwfFastCache.",
            ),
            Focus::ResetBtn => (
                "Сбросить настройки".to_string(),
                "Включает все рекомендуемые оптимизации и отключает опциональные патчи.",
            ),
            Focus::Restore => (
                "Откатить".to_string(),
                "Восстанавливает оригинальный app.asar из app.asar.bak, mms.cfg и настройки GPU.",
            ),
            Focus::ClearCache => (
                "Очистить кэш".to_string(),
                "Удаляет папку SwfFastCache с кэшированными ресурсами и аватарками.",
            ),
            Focus::Shortcut => (
                "Ярлык прямого запуска".to_string(),
                "Создаёт ярлык запуска Аватарии (app=1) напрямую в обход окна лаунчера.",
            ),
            _ => (
                "Готово к патчу".to_string(),
                "Переключайте вкладки 1–5 или ←/→. Включите нужные опции и нажмите Enter.",
            ),
        }
    }
}
