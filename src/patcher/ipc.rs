use crate::options::PatchOptions;

const IPC_MARKER: &str = "/* TGC_TURBO_PATCH_IPC */";

pub fn patch_ipc_controller(src: &str, opts: &PatchOptions) -> (String, usize) {
    if opts.dev_skip("ipc") {
        return (src.to_string(), 0);
    }
    if src.contains(IPC_MARKER) {
        return (src.to_string(), 0);
    }
    let mut out = src.to_string();
    let mut changes = 0usize;

    // 1) Keep game window awake while letting the launcher window throttle normally.
    let web_prefs_target = "webPreferences: {";
    if let Some(pos) = out.find(web_prefs_target) {
        let insert_at = pos + web_prefs_target.len();
        out.insert_str(
            insert_at,
            "\n                backgroundThrottling: routerUrl === '',\n                spellcheck: false,",
        );
        changes += 1;
    }

    // 2) Only initialize Firebase push receiver in the launcher window (not inside game windows).
    let push_target = "setupPushReceiver(win.webContents);";
    if out.contains(push_target) {
        out = out.replace(
            push_target,
            "if (routerUrl === '') { setupPushReceiver(win.webContents); log.info('[tgc-patch][ipc] launcher window (bgThrottling=true, spellcheck=false, FCM=on)'); } else { log.info('[tgc-patch][ipc] game window ' + routerUrl + ' (bgThrottling=false, spellcheck=false, FCM=skipped)'); }",
        );
        changes += 1;
    }

    // 3) Auto-hide the launcher window (stops slick-carousel animations & GPU redraws) while playing.
    if !opts.keep_launcher {
        // Patch `createWindow`'s ready-to-show FIRST (before inserting a second ready-to-show below).
        let launcher_anchor = "win.once('ready-to-show', () => {";
        if let Some(pos) = out.find(launcher_anchor) {
            out.insert_str(
                pos,
                "if (routerUrl === '') { this._launcherWin = win; win.on('closed', () => { if (this._launcherWin === win) this._launcherWin = null; }); }\n        ",
            );
            changes += 1;
        }

        let close_target =
            "win = this.createWindow('app/' + appId + ((fromLink === true) ? '/startFromLink' : ''));";
        if let Some(pos) = out.find(close_target) {
            let end_block_target = "delete this._launchedApps[appId];";
            if let Some(rel_end) = out[pos..].find(end_block_target) {
                let abs_end = pos + rel_end + end_block_target.len();
                let hide_snippet = format!(
                    "{IPC_MARKER}\n            win = this.createWindow('app/' + appId + ((fromLink === true) ? '/startFromLink' : ''));\n            this._launchedApps[appId] = win;\n            win.once('ready-to-show', () => {{\n                if (this._launcherWin && !this._launcherWin.isDestroyed()) {{\n                    this._launcherWin.hide();\n                    log.info('[tgc-patch][ipc] hid launcher window (appId=' + appId + ')');\n                }}\n            }});\n            win.on('close', (e) => {{\n                delete this._launchedApps[appId];\n                if (Object.keys(this._launchedApps).length === 0 && this._launcherWin && !this._launcherWin.isDestroyed()) {{\n                    this._launcherWin.show();\n                    log.info('[tgc-patch][ipc] restored launcher window');\n                }}\n            }});"
                );
                // Match the full original block including `this._launchedApps[appId] = win; ... });`.
                if let Some(rel_close_end) = out[abs_end..].find("});") {
                    let full_end = abs_end + rel_close_end + 3;
                    out.replace_range(pos..full_end, &hide_snippet);
                    changes += 1;
                }
            }
        }
    }

    // 4) Drop noisy debug/log IPC messages from renderer to main process (keep warn/error).
    let log_anchor = "ipcMain.on(IpcConstants.LOG, (event, level, ...data) => {";
    if let Some(pos) = out.find(log_anchor) {
        let insert_at = pos + log_anchor.len();
        out.insert_str(
            insert_at,
            "\n            if (level === 'debug' || level === 'log') return;",
        );
        changes += 1;
    }

    // 5) Prevent GET_REQUEST / POST_REQUEST (OAuth/auth calls) from hanging forever on network error.
    let get_ipc_end = "                    event.sender.send(IpcConstants.GET_REQUEST, key, null);\n                    throw e;\n                }\n            });";
    let get_ipc_end_crlf = "                    event.sender.send(IpcConstants.GET_REQUEST, key, null);\r\n                    throw e;\r\n                }\r\n            });";
    if out.contains(get_ipc_end) {
        out = out.replace(
            get_ipc_end,
            "                    event.sender.send(IpcConstants.GET_REQUEST, key, null);\n                    throw e;\n                }\n            }).catch((err) => {\n                log.error('GET_REQUEST failed: ' + url + ' ' + (err && err.message));\n                if (!event.sender.isDestroyed()) event.sender.send(IpcConstants.GET_REQUEST, key, null);\n            });",
        );
        changes += 1;
    } else if out.contains(get_ipc_end_crlf) {
        out = out.replace(
            get_ipc_end_crlf,
            "                    event.sender.send(IpcConstants.GET_REQUEST, key, null);\r\n                    throw e;\r\n                }\r\n            }).catch((err) => {\r\n                log.error('GET_REQUEST failed: ' + url + ' ' + (err && err.message));\r\n                if (!event.sender.isDestroyed()) event.sender.send(IpcConstants.GET_REQUEST, key, null);\r\n            });",
        );
        changes += 1;
    }

    let post_ipc_end = "                    event.sender.send(IpcConstants.POST_REQUEST, key, null);\n                    throw e;\n                }\n            });";
    let post_ipc_end_crlf = "                    event.sender.send(IpcConstants.POST_REQUEST, key, null);\r\n                    throw e;\r\n                }\r\n            });";
    if out.contains(post_ipc_end) {
        out = out.replace(
            post_ipc_end,
            "                    event.sender.send(IpcConstants.POST_REQUEST, key, null);\n                    throw e;\n                }\n            }).catch((err) => {\n                log.error('POST_REQUEST failed: ' + url + ' ' + (err && err.message));\n                if (!event.sender.isDestroyed()) event.sender.send(IpcConstants.POST_REQUEST, key, null);\n            });",
        );
        changes += 1;
    } else if out.contains(post_ipc_end_crlf) {
        out = out.replace(
            post_ipc_end_crlf,
            "                    event.sender.send(IpcConstants.POST_REQUEST, key, null);\r\n                    throw e;\r\n                }\r\n            }).catch((err) => {\r\n                log.error('POST_REQUEST failed: ' + url + ' ' + (err && err.message));\r\n                if (!event.sender.isDestroyed()) event.sender.send(IpcConstants.POST_REQUEST, key, null);\r\n            });",
        );
        changes += 1;
    }

    // 6) Keep SwfFastCache in sync when user clicks "Clear cache" inside Tortuga Game Club.
    let clear_anchor = "win.webContents.session.clearCache().then(r => {";
    if let Some(pos) = out.find(clear_anchor) {
        let insert_at = pos + clear_anchor.len();
        out.insert_str(
            insert_at,
            "\n                    if (global.__turboClearCache) { try { global.__turboClearCache(); } catch (_) {} }",
        );
        changes += 1;
    }

    if changes > 0 && !out.contains(IPC_MARKER) {
        out = format!("{IPC_MARKER}\n{out}");
    }

    (out, changes)
}
