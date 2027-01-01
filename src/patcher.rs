pub const ALL_NOTIF_CATS: &[&str] = &[
    "login",
    "request_sent",
    "invite_result",
    "friend_help",
    "gifts",
    "shop",
    "fortune_jackpot",
    "events_created",
    "vip",
    "clan",
    "social_status",
    "mail_gifts",
    "activities",
    "fun_pranks",
    "pets",
    "rent",
    "craft",
    "fireworks",
    "events_info",
    "moderation",
    "snowballs",
    "rate_limit",
    "misc",
];

pub const INFO_ONLY_NOTIF_CATS: &[&str] = &[
    "login",
    "request_sent",
    "invite_result",
    "friend_help",
    "gifts",
    "shop",
    "pets",
    "rent",
    "craft",
    "fireworks",
    "events_info",
    "misc",
];

pub struct PatchOptions {
    pub keep_dpi: bool,
    pub keep_launcher: bool,
    pub keep_updater: bool,
    pub no_http2: bool,
    pub no_auto_priority: bool,
    pub vk_friends_token: bool,
    pub no_lite_drones: bool,
    pub no_fix_swf_timers: bool,
    pub mute_notifs: Vec<String>,
    pub editable_transfer: bool,
}

pub const PATCH_MARKER_PREFIX: &str = "TGC_TURBO_PATCH_";
const GPU_MARKER: &str = "/* TGC_TURBO_PATCH_GPU */";
const PROTO_MARKER: &str = "/* TGC_TURBO_PATCH_PROTO */";
const PRIO_MARKER: &str = "/* TGC_TURBO_PATCH_PRIO */";
const IPC_MARKER: &str = "/* TGC_TURBO_PATCH_IPC */";
const UPDATER_MARKER: &str = "/* TGC_TURBO_PATCH_UPDATER */";
const BB_MARKER: &str = "/* TGC_TURBO_PATCH_BB */";
const HTTP_MARKER: &str = "/* TGC_TURBO_PATCH_HTTP */";
const LOGGER_MARKER: &str = "/* TGC_TURBO_PATCH_LOGGER */";


/// Dev-only: ids of patch stages to skip (`--dev-skip=id1,id2`). Empty in normal use.
static DEV_SKIP: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();

pub fn set_dev_skip(ids: Vec<String>) {
    let _ = DEV_SKIP.set(ids);
}

pub fn dev_skip(id: &str) -> bool {
    DEV_SKIP.get().is_some_and(|v| v.iter().any(|x| x == id))
}

/// Dev-only: drop individual Chromium switch lines from the injected GPU snippet.
fn filter_gpu_snippet(snippet: &str) -> String {
    const GROUPS: [(&str, &[&str]); 3] = [
        ("breakpad-logging", &["disable-breakpad", "disable-logging"]),
        (
            "gpu-raster",
            &[
                "ignore-gpu-blacklist",
                "enable-gpu-rasterization",
                "enable-oop-rasterization",
                "enable-zero-copy",
            ],
        ),
        ("gpu-occlusion", &["'disable-features'"]),
    ];
    snippet
        .split_inclusive('\n')
        .filter(|line| {
            !GROUPS
                .iter()
                .any(|(id, keys)| dev_skip(id) && keys.iter().any(|k| line.contains(k)))
        })
        .collect()
}
pub const ARGS_MARKER_START: &str = "/* TGC_TURBO_PATCH_ARGS:";

/// Marker appended to patched main.js with the patch options that were used.
pub fn args_marker(args: &[String]) -> String {
    let joined = args.join(" ").replace("*/", "* /");
    format!("\n{ARGS_MARKER_START}{joined} */\n")
}

/// Reads the patch options recorded in a patched main.js (`None` for patches without a marker).
pub fn extract_applied_args(main_js: &str) -> Option<Vec<String>> {
    let start = main_js.rfind(ARGS_MARKER_START)? + ARGS_MARKER_START.len();
    let end = main_js[start..].find("*/")? + start;
    Some(main_js[start..end].split_whitespace().map(String::from).collect())
}
pub fn is_patched_main_js(src: &str) -> bool {
    src.contains(PATCH_MARKER_PREFIX)
}

pub fn patch_main_js(src: &str, opts: &PatchOptions) -> Result<String, String> {
    let mut out = src.to_string();

    // 1) Inject verified Chromium 85 / Electron 10 GPU & performance switches right after ppapi-flash-version.
    if !dev_skip("gpu-switches") && !out.contains(GPU_MARKER) {
        let anchor = "app.commandLine.appendSwitch('ppapi-flash-version', version);";
        let pos = out
            .find(anchor)
            .ok_or_else(|| "Could not find ppapi-flash-version anchor in main.js".to_string())?;
        let insert_at = pos + anchor.len();

        let dpi_line = if opts.keep_dpi {
            ""
        } else {
            "\n        app.commandLine.appendSwitch('force-device-scale-factor', '1');"
        };

        // Note: Tortuga Game Club ships Electron 10.1.1 / Chromium 85.0.4183.93.
        // On macOS, avoid overriding Chromium's GPU blocklist, OOP rasterization, zero-copy
        // IOSurface uploads, Windows-only occlusion flags, and forced 1x Retina scaling.
        // Global background throttling overrides are intentionally omitted so the hidden launcher
        // window sleeps while the game window stays awake via `backgroundThrottling: false`.
        let snippet = format!(
            "\n    {GPU_MARKER}\n    app.commandLine.appendSwitch('disable-breakpad');\n    app.commandLine.appendSwitch('disable-logging');\n    if (process.platform !== 'darwin') {{\n        app.commandLine.appendSwitch('ignore-gpu-blacklist');\n        app.commandLine.appendSwitch('enable-gpu-rasterization');\n        app.commandLine.appendSwitch('enable-oop-rasterization');\n        app.commandLine.appendSwitch('enable-zero-copy');\n        app.commandLine.appendSwitch('disable-features', 'CalculateNativeWinOcclusion');{dpi_line}\n    }}"
        );
        out.insert_str(insert_at, &filter_gpu_snippet(&snippet));
    }

    // 2) Replace reimplementProtocols() with Cache Engine v2 + optional auto-priority booster.
    if !dev_skip("cache-v2") && !out.contains(PROTO_MARKER) {
        let proto_anchor = "function reimplementProtocols()";
        let proto_pos = out
            .find(proto_anchor)
            .ok_or_else(|| "Could not find reimplementProtocols() in main.js".to_string())?;
        out.truncate(proto_pos);

        let h2_flag = if opts.no_http2 { "false" } else { "true" };
        let prio_flag = if opts.no_auto_priority {
            "false"
        } else {
            "true"
        };
        let lite_drones_flag = if opts.no_lite_drones {
            "false"
        } else {
            "true"
        };
        let fix_timers_flag = if opts.no_fix_swf_timers {
            "false"
        } else {
            "true"
        };
        let mute_notifs_js = {
            let quoted: Vec<String> = opts
                .mute_notifs
                .iter()
                .filter(|c| ALL_NOTIF_CATS.contains(&c.as_str()))
                .map(|c| format!("\"{c}\""))
                .collect();
            format!("[{}]", quoted.join(","))
        };
        let editable_transfer_flag = if opts.editable_transfer {
            "true"
        } else {
            "false"
        };
        let vk_tok_flag = if opts.vk_friends_token {
            "true"
        } else {
            "false"
        };

        let body = decompress_lzss(REIMPLEMENT_PROTOCOLS_LZSS)
            .replace("__TURBO_USE_HTTP2__", h2_flag)
            .replace("__TURBO_AUTO_PRIO__", prio_flag)
            .replace("__TURBO_LITE_DRONES__", lite_drones_flag)
            .replace("__TURBO_FIX_SWF_TIMERS__", fix_timers_flag)
            .replace("__TURBO_MUTE_NOTIFS__", &mute_notifs_js)
            .replace("__TURBO_EDITABLE_TRANSFER__", editable_transfer_flag)
            .replace("__TURBO_VK_FRIENDS_TOKEN__", vk_tok_flag);
        out.push_str(&body);
    }

    // Trigger universal auto-priority booster on app ready when enabled.
    if !opts.no_auto_priority && !out.contains(PRIO_MARKER) {
        let ready_anchor = "reimplementProtocols();";
        if let Some(pos) = out.find(ready_anchor) {
            let insert_at = pos + ready_anchor.len();
            let call = format!("\n    {PRIO_MARKER}\n    turboSchedulePriorityBoost();");
            out.insert_str(insert_at, &call);
        }
    }

    Ok(out)
}

pub fn patch_ipc_controller(src: &str, opts: &PatchOptions) -> (String, usize) {
    if dev_skip("ipc") {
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

pub fn patch_update_handler(src: &str, opts: &PatchOptions) -> (String, bool) {
    if dev_skip("updater-js") {
        return (src.to_string(), false);
    }
    if opts.keep_updater || src.contains(UPDATER_MARKER) {
        return (src.to_string(), false);
    }
    let target = "setInterval(() => {\n    autoUpdater.checkForUpdatesAndNotify();\n}, 360000);";
    let target_crlf =
        "setInterval(() => {\r\n    autoUpdater.checkForUpdatesAndNotify();\r\n}, 360000);";

    if src.contains(target) {
        let patched = format!(
            "{UPDATER_MARKER}\n{}",
            src.replace(
                target,
                "// Disabled 6-minute polling (startup check remains enabled).\nlog.info('[tgc-patch][updater] disabled 6-min background polling (startup check kept)');"
            )
        );
        return (patched, true);
    }
    if src.contains(target_crlf) {
        let patched = format!(
            "{UPDATER_MARKER}\n{}",
            src.replace(
                target_crlf,
                "// Disabled 6-minute polling (startup check remains enabled).\nlog.info('[tgc-patch][updater] disabled 6-min background polling (startup check kept)');"
            )
        );
        return (patched, true);
    }
    (src.to_string(), false)
}

pub fn patch_big_brother(src: &str) -> (String, bool) {
    if dev_skip("bigbrother") {
        return (src.to_string(), false);
    }
    if src.contains(BB_MARKER) {
        return (src.to_string(), false);
    }
    if !src.contains("class BigBrotherController") || !src.contains("new InfluxDB") {
        return (src.to_string(), false);
    }
    let body = decompress_lzss(BIG_BROTHER_LZSS);
    (format!("{BB_MARKER}\n{body}"), true)
}

pub fn patch_http_service(src: &str) -> (String, bool) {
    if dev_skip("http-service") {
        return (src.to_string(), false);
    }
    if src.contains(HTTP_MARKER) {
        return (src.to_string(), false);
    }
    if !src.contains("class HttpService") {
        return (src.to_string(), false);
    }
    let body = decompress_lzss(HTTP_SERVICE_LZSS);
    (format!("{HTTP_MARKER}\n{body}"), true)
}

pub fn patch_logger(src: &str) -> (String, bool) {
    if dev_skip("logger") {
        return (src.to_string(), false);
    }
    if src.contains(LOGGER_MARKER) {
        return (src.to_string(), false);
    }
    if !src.contains("class Logger") || !src.contains("electronLogger") {
        return (src.to_string(), false);
    }
    let body = decompress_lzss(LOGGER_LZSS);
    (format!("{LOGGER_MARKER}\n{body}"), true)
}

pub struct RendererPatchStats {
    pub log_muted: bool,
    pub self_profile_cached: bool,
    pub friends_cached: bool,
    pub vk_friends_token: bool,
}

pub fn patch_renderer_bundle(src: &str, opts: &PatchOptions) -> (String, RendererPatchStats) {
    let mut out = src.to_string();
    let mut stats = RendererPatchStats {
        log_muted: false,
        self_profile_cached: false,
        friends_cached: false,
        vk_friends_token: false,
    };

    // Note: wmode is intentionally left as "transparent". Switching to "direct" triggers
    // a severe Chromium 85 / Pepper Flash 32 gpu-process memory leak (~3+ GB on scrolling scenes).

    // 1) Silence low-level Flash TGC.log() calls (saves IPC + disk writes; keep warn/error).
    let log_es2015 = "logFromFlash(t,e){t<2?console.log(e):t<3?console.warn(e):console.error(e)}";
    if !dev_skip("renderer-log") && out.contains(log_es2015) {
        out = out.replace(
            log_es2015,
            "logFromFlash(t,e){t<2?0:t<3?console.warn(e):console.error(e)}",
        );
        stats.log_muted = true;
    }

    // 3) Avoid redundant blocking VK users.get HTTP call for the player's own profile at startup.
    let self_es2015 = "getUserProfiles(t){return this.ensureValidToken().then(()=>this.getUserProfilesData(t)).then(t=>this.parseUserProfiles(t))";
    if !dev_skip("renderer-selfprofile") && out.contains(self_es2015) {
        out = out.replace(
            self_es2015,
            "getUserProfiles(t){if(t&&1===t.length){const e=this.createSelfProfile(t);if(e)return Promise.resolve([e])}return this.ensureValidToken().then(()=>this.getUserProfilesData(t)).then(t=>this.parseUserProfiles(t))",
        );
        stats.self_profile_cached = true;
    }
    let self_es5 = "key:\"getUserProfiles\",value:function(t){var e=this;return this.ensureValidToken().then((function(){return e.getUserProfilesData(t)})).then((function(t){return e.parseUserProfiles(t)}))";
    if !dev_skip("renderer-selfprofile") && out.contains(self_es5) {
        out = out.replace(
            self_es5,
            "key:\"getUserProfiles\",value:function(t){var e=this;if(t&&1===t.length){var n=this.createSelfProfile(t);if(n)return Promise.resolve([n])}return this.ensureValidToken().then((function(){return e.getUserProfilesData(t)})).then((function(t){return e.parseUserProfiles(t)}))",
        );
        stats.self_profile_cached = true;
    }

    // 4) Dual-token mode (`--vk-friends-token`): keep official VK ID (54440519) for TGC login,
    //    and fetch friends.get / users.get with a separate legacy offline token (7577599).
    let fr_es2015 = "getFriendProfiles(){return this.ensureValidToken().then(()=>this.getFriendProfilesData()).then(t=>this.parseUserProfiles(t.items))}";
    let usr_es2015 = "getUserProfilesData(t){const e=this._apiUrl+\"users.get\",n={user_ids:t.join(\",\"),v:this._apiVersion,access_token:this.getAccessToken(),fields:\"sex,bdate,city,country,nickname,photo_100,email\"};return this.callSocialApi(e,n)}";
    if opts.vk_friends_token && out.contains(fr_es2015) && out.contains(usr_es2015) {
        let fr_dual = "getFriendProfiles(){const k=\"tgc_vk_friends_token\";if(this._tgcFr&&Date.now()-this._tgcFrTs<12e4)return Promise.resolve(this._tgcFr);const g=()=>{try{const v=localStorage.getItem(k);if(v)return Promise.resolve(v)}catch(a){}if(this._tgcFrTokP)return this._tgcFrTokP;const u=\"https://oauth.vk.ru/authorize?\"+lm.stringify({state:Math.floor(1e4*Math.random()),response_type:\"token\",client_id:\"7577599\",scope:\"friends,offline\",display:\"popup\",revoke:0,redirect_uri:this._authRedirectUrl});return this._tgcFrTokP=this._ipcService.applyExternalOauth(\"vkOauth\",u).then(r=>{this._tgcFrTokP=null;const e=r&&r[0];if(!e||!e.access_token)throw new Error(\"No friends access_token\");try{localStorage.setItem(k,e.access_token)}catch(a){}return e.access_token},err=>{throw this._tgcFrTokP=null,err}),this._tgcFrTokP};return g().then(tok=>(this._tgcFrTok=tok,this.callSocialApi(this._apiUrl+\"friends.get\",{v:this._apiVersion,access_token:tok,fields:\"sex,bdate,city,country,nickname,photo_100,email\"}).catch(err=>{try{localStorage.removeItem(k)}catch(a){}throw this._tgcFrTok=null,err}))).then(t=>{const e=this.parseUserProfiles(t.items||[]);return this._tgcFr=e,this._tgcFrTs=Date.now(),e})}";
        let usr_dual = "getUserProfilesData(t){let tok=this._tgcFrTok;if(!tok)try{tok=localStorage.getItem(\"tgc_vk_friends_token\")}catch(a){}const e=this._apiUrl+\"users.get\",n={user_ids:t.join(\",\"),v:this._apiVersion,access_token:tok||this.getAccessToken(),fields:\"sex,bdate,city,country,nickname,photo_100,email\"};return this.callSocialApi(e,n)}";
        let old_ext = "e.push(\"access_token=\"+t.socialUser.accessToken),e.push(\"auth_token=\"+t.tokenPair.accessToken),e.push(\"auth_token_expire_in=\"+t.tokenPair.accessExpiresIn),e.push(\"auth_token_time_delta=\"+t.timeDelta),e.push(\"tgc_id=\"+t.userId),e.push(\"session_secret_key=\"+t.socialUser.sessionSecretKey),e.push(\"cc=ru\"),e.push(\"locale=ru\"),e.push(\"app_id=\"+t.socialUser.appId)";
        let new_ext = "e.push(\"access_token=\"+((()=>{try{return localStorage.getItem(\"tgc_vk_friends_token\")}catch(a){return null}})()||t.socialUser.accessToken)),e.push(\"auth_token=\"+t.tokenPair.accessToken),e.push(\"auth_token_expire_in=\"+t.tokenPair.accessExpiresIn),e.push(\"auth_token_time_delta=\"+t.timeDelta),e.push(\"tgc_id=\"+t.userId),e.push(\"session_secret_key=\"+t.socialUser.sessionSecretKey),e.push(\"cc=ru\"),e.push(\"locale=ru\"),e.push(\"app_id=\"+((()=>{try{return localStorage.getItem(\"tgc_vk_friends_token\")}catch(a){return null}})()?\"7577599\":t.socialUser.appId))";
        let old_bdate = "parseBdate(t){var e=t.split(\".\");";
        let new_bdate = "parseBdate(t){var e=(t||\"\").split(\".\");";
        out = out
            .replace(fr_es2015, fr_dual)
            .replace(usr_es2015, usr_dual)
            .replace(old_ext, new_ext)
            .replace(old_bdate, new_bdate);
        stats.vk_friends_token = true;
        stats.friends_cached = true;
    } else if !dev_skip("renderer-friends") && out.contains(fr_es2015) {
        out = out.replace(
            fr_es2015,
            "getFriendProfiles(){if(this._tgcFr&&Date.now()-this._tgcFrTs<12e4)return Promise.resolve(this._tgcFr);return this.ensureValidToken().then(()=>this.getFriendProfilesData()).then(t=>{const e=this.parseUserProfiles(t.items);return this._tgcFr=e,this._tgcFrTs=Date.now(),e})}",
        );
        stats.friends_cached = true;
    }
    let fr_es5 = "key:\"getFriendProfiles\",value:function(){var t=this;return this.ensureValidToken().then((function(){return t.getFriendProfilesData()})).then((function(e){return t.parseUserProfiles(e.items)}))}";
    if !dev_skip("renderer-friends") && out.contains(fr_es5) {
        out = out.replace(
            fr_es5,
            "key:\"getFriendProfiles\",value:function(){var t=this;if(this._tgcFr&&Date.now()-this._tgcFrTs<12e4)return Promise.resolve(this._tgcFr);return this.ensureValidToken().then((function(){return t.getFriendProfilesData()})).then((function(e){var n=t.parseUserProfiles(e.items);return t._tgcFr=n,t._tgcFrTs=Date.now(),n}))}",
        );
        stats.friends_cached = true;
    }

    (out, stats)
}

/// Removes `<script ... nomodule ...></script>` tags pointing at pruned ES5 bundles in `--slim` mode.
pub fn patch_index_html_slim(src: &str) -> (String, usize) {
    if dev_skip("index-html") {
        return (src.to_string(), 0);
    }
    let mut out = String::with_capacity(src.len());
    let mut removed = 0usize;
    let mut cursor = 0usize;
    while let Some(rel_pos) = src[cursor..].find("<script ") {
        let pos = cursor + rel_pos;
        out.push_str(&src[cursor..pos]);
        let Some(end_rel) = src[pos..].find("</script>") else {
            cursor = pos;
            break;
        };
        let end = pos + end_rel + "</script>".len();
        let tag = &src[pos..end];
        if tag.contains(" nomodule") && tag.contains("-es5.") {
            removed += 1;
        } else {
            out.push_str(tag);
        }
        cursor = end;
    }
    out.push_str(&src[cursor..]);
    (out, removed)
}

const REIMPLEMENT_PROTOCOLS_LZSS: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/reimplement_protocols.lzss"));
const BIG_BROTHER_LZSS: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/big_brother.lzss"));
const HTTP_SERVICE_LZSS: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/http_service.lzss"));
const LOGGER_LZSS: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/logger.lzss"));

fn decompress_lzss(data: &[u8]) -> String {
    let mut out = Vec::with_capacity(data.len() * 3);
    let mut i = 0;
    let n = data.len();
    while i < n {
        let flags = data[i];
        i += 1;
        for bit in 0..8 {
            if i >= n {
                break;
            }
            if (flags & (1 << bit)) != 0 {
                if i + 1 >= n {
                    break;
                }
                let val = (data[i] as usize) | ((data[i + 1] as usize) << 8);
                i += 2;
                let dist = (val >> 4) + 1;
                let len = (val & 0x0F) + 3;
                if dist <= out.len() {
                    let start = out.len() - dist;
                    for k in 0..len {
                        let b = out[start + k];
                        out.push(b);
                    }
                }
            } else {
                out.push(data[i]);
                i += 1;
            }
        }
    }
    String::from_utf8(out).expect("embedded JS asset must be valid UTF-8")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compressed_js_templates_decompress_cleanly() {
        let rp = decompress_lzss(REIMPLEMENT_PROTOCOLS_LZSS);
        assert!(rp.starts_with("/* TGC_TURBO_PATCH_PROTO */"));
        assert!(rp.contains("__TURBO_USE_HTTP2__"));
        assert!(rp.contains("__TURBO_FIX_SWF_TIMERS__"));
        assert!(rp.contains("__TURBO_MUTE_NOTIFS__"));
        assert!(rp.contains("turboPatchAbcHideInfoNotifs"));
        assert!(rp.contains("turboFixSwfTimers"));
        assert!(rp.contains("function reimplementProtocols()"));

        let (bb, bb_ok) = patch_big_brother("class BigBrotherController { constructor() { new InfluxDB(); } }");
        assert!(bb_ok);
        assert!(bb.starts_with(BB_MARKER));
        assert!(bb.contains("class BigBrotherController {"));

        let (hs, hs_ok) = patch_http_service("class HttpService {}");
        assert!(hs_ok);
        assert!(hs.starts_with(HTTP_MARKER));
        assert!(hs.contains("Buffer.concat(chunks)"));

        let (lg, lg_ok) = patch_logger("class Logger { info() { electronLogger.info(); } }");
        assert!(lg_ok);
        assert!(lg.starts_with(LOGGER_MARKER));
        assert!(lg.contains("{10,}"));
    }

    #[test]
    fn index_html_slim_removes_only_es5_nomodule_scripts() {
        let html = r#"<html><body><script src="runtime-es2015.js" type="module"></script><script src="runtime-es5.js" nomodule defer></script><script src="main-es2015.js" type="module"></script><script src="main-es5.js" nomodule defer></script></body></html>"#;
        let (out, n) = patch_index_html_slim(html);
        assert_eq!(n, 2);
        assert!(out.contains("runtime-es2015.js"));
        assert!(out.contains("main-es2015.js"));
        assert!(!out.contains("-es5.js"));
    }
}
