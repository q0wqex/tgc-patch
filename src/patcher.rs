pub struct PatchOptions {
    pub keep_dpi: bool,
    pub keep_wmode: bool,
    pub keep_launcher: bool,
    pub keep_updater: bool,
    pub no_http2: bool,
    pub no_auto_priority: bool,
    pub vk_friends_token: bool,
    pub no_lite_drones: bool,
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

pub fn is_patched_main_js(src: &str) -> bool {
    src.contains(PATCH_MARKER_PREFIX)
}

pub fn patch_main_js(src: &str, opts: &PatchOptions) -> Result<String, String> {
    let mut out = src.to_string();

    // 1) Inject verified Chromium 85 / Electron 10 GPU & performance switches right after ppapi-flash-version.
    if !out.contains(GPU_MARKER) {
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
        out.insert_str(insert_at, &snippet);
    }

    // 2) Replace reimplementProtocols() with Cache Engine v2 + optional auto-priority booster.
    if !out.contains(PROTO_MARKER) {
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
        let wmode_val = if opts.keep_wmode {
            "transparent"
        } else {
            "direct"
        };
        let vk_tok_flag = if opts.vk_friends_token {
            "true"
        } else {
            "false"
        };

        let body = PATCHED_REIMPLEMENT_PROTOCOLS
            .replace("__TURBO_USE_HTTP2__", h2_flag)
            .replace("__TURBO_AUTO_PRIO__", prio_flag)
            .replace("__TURBO_LITE_DRONES__", lite_drones_flag)
            .replace("__TURBO_WMODE__", wmode_val)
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

    // 1b) Log window creation mode (game vs launcher).
    let win_log_anchor = "if (routerUrl === '') { this._launcherWin = win;";
    // (Logged after block 3 below to keep anchors clean.)

    // 2) Only initialize Firebase push receiver in the launcher window (not inside game windows).
    let push_target = "setupPushReceiver(win.webContents);";
    if out.contains(push_target) {
        out = out.replace(
            push_target,
            "if (routerUrl === '') { setupPushReceiver(win.webContents); log.info('[tgc-patch][ipc] launcher window (bgThrottling=true, spellcheck=false, FCM=on)'); } else { log.info('[tgc-patch][ipc] game window ' + routerUrl + ' (bgThrottling=false, spellcheck=false, FCM=skipped)'); }",
        );
        changes += 1;
    }

    let _ = win_log_anchor;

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
    if src.contains(BB_MARKER) {
        return (src.to_string(), false);
    }
    if !src.contains("class BigBrotherController") || !src.contains("new InfluxDB") {
        return (src.to_string(), false);
    }
    let stub = format!(
        r#"{BB_MARKER}
const uuid = require('uuid');
const Storage = require('../Storage');
const Settings = require('../Settings');
const log = require('../Logger');
const {{getUserLocale}} = require('get-user-locale');

class BigBrotherController {{
    static _instance = null;
    installInfo = {{}};

    static instance() {{
        if (this._instance === null) {{
            this._instance = new BigBrotherController();
        }}
        return this._instance;
    }}

    constructor() {{
        this.installInfo = this.getInstallInfo() || this.generateInstallInfo();
        log.info('[tgc-patch][telemetry] disabled dead InfluxDB endpoint (192.168.3.21:8086)');
    }}

    writePoint() {{
        // Disabled dead internal InfluxDB endpoint (192.168.3.21:8086).
    }}

    generateInstallInfo() {{
        const info = {{}};
        const date = new Date();
        info.uuid = uuid.v4();
        info.installationTimestamp = Math.floor(date.getTime() / 1000);
        info.language = getUserLocale();
        info.timezone = -(date.getTimezoneOffset() / 60);
        info.clientVersion = Settings.instance().version();
        Storage.instance().saveLocalJson('installInfo.json', info);
        return info;
    }}

    getInstallInfo() {{
        return Storage.instance().getLocalJson('installInfo.json');
    }}
}}

module.exports = BigBrotherController;
"#
    );
    (stub, true)
}

pub fn patch_http_service(src: &str) -> (String, bool) {
    if src.contains(HTTP_MARKER) {
        return (src.to_string(), false);
    }
    if !src.contains("class HttpService") {
        return (src.to_string(), false);
    }
    let patched = format!(
        r#"{HTTP_MARKER}
const https = require("https");
const http = require("http");
const URL = require("url");
const log = require('../Logger');

class HttpService {{
    static getRequest(url, params) {{
        return new Promise(function (resolve, reject) {{
            const paramsString = HttpService.toPostData(params || {{}});
            const urlInfo = URL.parse(url);
            const isHttps = urlInfo.protocol !== 'http:';
            const client = isHttps ? https : http;
            const sep = urlInfo.path && urlInfo.path.indexOf('?') >= 0 ? '&' : '?';
            const options = {{
                host: urlInfo.hostname,
                port: urlInfo.port,
                path: (urlInfo.path || '/') + (paramsString ? sep + paramsString : '')
            }};

            client.get(options, (resp) => {{
                const chunks = [];
                resp.on('data', (chunk) => chunks.push(chunk));
                resp.on('end', () => resolve(Buffer.concat(chunks)));
                resp.on('error', (err) => {{
                    log.info("http response error: " + err.message);
                    reject(err);
                }});
            }}).on("error", (err) => {{
                log.info("http request error: " + err.message);
                reject(new Error('Network Error ' + JSON.stringify(err)));
            }});
        }});
    }}

    static postRequest(url, params = {{}}, headers = {{}}) {{
        const paramsString = HttpService.toPostData(params || {{}});
        const allHeaders = {{
            ...(headers || {{}}),
            'content-type': 'application/x-www-form-urlencoded'
        }};
        return HttpService.postData(url, paramsString, allHeaders);
    }}

    static createPostRequest(url, headers = {{}}, callback) {{
        const urlInfo = URL.parse(url);
        const isHttps = urlInfo.protocol === 'https:';
        const client = isHttps ? https : http;
        const options = {{
            host: urlInfo.hostname,
            port: urlInfo.port,
            path: urlInfo.path,
            method: 'POST',
            headers: {{ ...(headers || {{}}) }}
        }};
        return client.request(options, callback);
    }}

    static postData(url, data = null, headers = {{}}) {{
        return new Promise((resolve, reject) => {{
            const req = HttpService.createPostRequest(url, headers, (resp) => {{
                const chunks = [];
                resp.on('data', (chunk) => chunks.push(chunk));
                resp.on('end', () => resolve(Buffer.concat(chunks)));
                resp.on('error', (err) => {{
                    log.info("http response error: " + err.message);
                    reject(err);
                }});
            }}).on("error", (err) => {{
                reject(err);
                log.info("http request error: " + err.message);
            }});

            if (data !== null && data !== undefined) {{
                req.write(data);
            }}
            req.end();
        }});
    }}

    static postStreamData(url, stream = null, headers = {{}}) {{
        return new Promise((resolve, reject) => {{
            const req = HttpService.createPostRequest(url, headers, (resp) => {{
                const chunks = [];
                resp.on('data', (chunk) => chunks.push(chunk));
                resp.on('end', () => resolve(Buffer.concat(chunks)));
                resp.on('error', (err) => {{
                    log.info("http response error: " + err.message);
                    reject(err);
                }});
            }}).on("error", (err) => {{
                reject(err);
                log.info("http request error: " + err.message);
            }});

            stream.pipe(req);
        }});
    }}

    static toPostData(params) {{
        return Object.keys(params).map((k) => encodeURIComponent(k) + "=" + encodeURIComponent(params[k])).join('&');
    }}
}}

module.exports = HttpService;
"#
    );
    (patched, true)
}

pub fn patch_logger(src: &str) -> (String, bool) {
    if src.contains(LOGGER_MARKER) {
        return (src.to_string(), false);
    }
    if !src.contains("class Logger") || !src.contains("electronLogger") {
        return (src.to_string(), false);
    }
    let patched = format!(
        r#"{LOGGER_MARKER}
const electronLogger = require('electron-log');
const isDev = require('electron-is-dev');

electronLogger.transports.ipc.level = false;
electronLogger.transports.file.level = 'info';
electronLogger.transports.file.maxSize = 100 * 1024;
if (!isDev) {{
    electronLogger.transports.file.file = 'system.log';
}}

function redactStr(s) {{
    return s
        .replace(/(access_token|refresh_token|auth_token|session_secret_key|sig)=[^&\s"']+/gi, '$1=[REDACTED]')
        .replace(/("(?:accessToken|refreshToken|authToken|sessionSecretKey|deviceId)"\s*:\s*")[^"]+"/gi, '$1[REDACTED]"')
        .replace(/\bvk2\.a\.[A-Za-z0-9._-]+/g, '[REDACTED_VK_TOKEN]')
        .replace(/\beyJ[A-Za-z0-9_-]{{10,}}\.eyJ[A-Za-z0-9_-]{{10,}}\.[A-Za-z0-9_-]{{10,}}/g, '[REDACTED_JWT]');
}}

function redactArg(a) {{
    if (typeof a === 'string') return redactStr(a);
    if (a && typeof a === 'object' && !(a instanceof Error)) {{
        try {{
            return JSON.parse(redactStr(JSON.stringify(a)));
        }} catch (_) {{
            return a;
        }}
    }}
    return a;
}}

function redactAll(args) {{
    return args.map(redactArg);
}}

class Logger {{
    silly(...args) {{ electronLogger.silly(...redactAll(args)); }}
    debug(...args) {{ electronLogger.debug(...redactAll(args)); }}
    info(...args) {{ electronLogger.info(...redactAll(args)); }}
    log(...args) {{ electronLogger.log(...redactAll(args)); }}
    warn(...args) {{ electronLogger.warn(...redactAll(args)); }}
    error(...args) {{ electronLogger.error(...redactAll(args)); }}
    getLogFileName() {{ return electronLogger.transports.file.file; }}
}}

module.exports = new Logger();
"#
    );
    (patched, true)
}

pub struct RendererPatchStats {
    pub wmode_hits: usize,
    pub log_muted: bool,
    pub self_profile_cached: bool,
    pub friends_cached: bool,
    pub vk_friends_token: bool,
}

pub fn patch_renderer_bundle(src: &str, opts: &PatchOptions) -> (String, RendererPatchStats) {
    let mut out = src.to_string();
    let mut stats = RendererPatchStats {
        wmode_hits: 0,
        log_muted: false,
        self_profile_cached: false,
        friends_cached: false,
        vk_friends_token: false,
    };

    // 1) Hardware Flash output: wmode -> direct
    if !opts.keep_wmode {
        let n1 = out.matches("wmode:\"transparent\"").count();
        if n1 > 0 {
            out = out.replace("wmode:\"transparent\"", "wmode:\"direct\"");
            stats.wmode_hits += n1;
        }
        let n2 = out.matches("wmode: \"transparent\"").count();
        if n2 > 0 {
            out = out.replace("wmode: \"transparent\"", "wmode: \"direct\"");
            stats.wmode_hits += n2;
        }
    }

    // 2) Silence low-level Flash TGC.log() calls (saves IPC + disk writes; keep warn/error).
    let log_es2015 = "logFromFlash(t,e){t<2?console.log(e):t<3?console.warn(e):console.error(e)}";
    if out.contains(log_es2015) {
        out = out.replace(
            log_es2015,
            "logFromFlash(t,e){t<2?0:t<3?console.warn(e):console.error(e)}",
        );
        stats.log_muted = true;
    }

    // 3) Avoid redundant blocking VK users.get HTTP call for the player's own profile at startup.
    let self_es2015 = "getUserProfiles(t){return this.ensureValidToken().then(()=>this.getUserProfilesData(t)).then(t=>this.parseUserProfiles(t))";
    if out.contains(self_es2015) {
        out = out.replace(
            self_es2015,
            "getUserProfiles(t){if(t&&1===t.length){const e=this.createSelfProfile(t);if(e)return Promise.resolve([e])}return this.ensureValidToken().then(()=>this.getUserProfilesData(t)).then(t=>this.parseUserProfiles(t))",
        );
        stats.self_profile_cached = true;
    }
    let self_es5 = "key:\"getUserProfiles\",value:function(t){var e=this;return this.ensureValidToken().then((function(){return e.getUserProfilesData(t)})).then((function(t){return e.parseUserProfiles(t)}))";
    if out.contains(self_es5) {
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
    } else if out.contains(fr_es2015) {
        out = out.replace(
            fr_es2015,
            "getFriendProfiles(){if(this._tgcFr&&Date.now()-this._tgcFrTs<12e4)return Promise.resolve(this._tgcFr);return this.ensureValidToken().then(()=>this.getFriendProfilesData()).then(t=>{const e=this.parseUserProfiles(t.items);return this._tgcFr=e,this._tgcFrTs=Date.now(),e})}",
        );
        stats.friends_cached = true;
    }
    let fr_es5 = "key:\"getFriendProfiles\",value:function(){var t=this;return this.ensureValidToken().then((function(){return t.getFriendProfilesData()})).then((function(e){return t.parseUserProfiles(e.items)}))}";
    if out.contains(fr_es5) {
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
    let mut out = src.to_string();
    let mut removed = 0usize;
    while let Some(pos) = out.find("<script ") {
        let Some(end_rel) = out[pos..].find("</script>") else {
            break;
        };
        let end = pos + end_rel + "</script>".len();
        let tag = &out[pos..end];
        if tag.contains(" nomodule") && tag.contains("-es5.") {
            out.replace_range(pos..end, "");
            removed += 1;
        } else {
            // Advance past non-matching script tags safely.
            let tail = out[end..].to_string();
            let head = out[..end].to_string();
            let (rest, n) = patch_index_html_slim(&tail);
            return (format!("{head}{rest}"), removed + n);
        }
    }
    (out, removed)
}

const PATCHED_REIMPLEMENT_PROTOCOLS: &str = r#"/* TGC_TURBO_PATCH_PROTO */
const turboOs = require('os');
if (!process.env.UV_THREADPOOL_SIZE) {
    process.env.UV_THREADPOOL_SIZE = '16';
}
let turboHttp2 = null;
try {
    turboHttp2 = require('http2');
} catch (_) {}
let turboZlib = null;
try {
    turboZlib = require('zlib');
} catch (_) {}

const TURBO_USE_HTTP2 = __TURBO_USE_HTTP2__;
const TURBO_AUTO_PRIO = __TURBO_AUTO_PRIO__;
const TURBO_LITE_DRONES = __TURBO_LITE_DRONES__;
const TURBO_WMODE = '__TURBO_WMODE__';
const TURBO_VK_FRIENDS_TOKEN = __TURBO_VK_FRIENDS_TOKEN__;
const turboLiteDroneCache = new Map();
const turboStats = {
    ram: 0,
    disk: 0,
    net: 0,
    dedup: 0,
    h2: 0,
    h1: 0,
    swrQueued: 0,
    swrUpdated: 0,
    dead404: 0,
    liteDroneHits: 0,
    errors: 0
};
let turboLastLoggedOps = 0;

function turboStatsTotalOps() {
    return (
        turboStats.ram +
        turboStats.disk +
        turboStats.net +
        turboStats.dedup +
        turboStats.swrUpdated +
        turboStats.dead404 +
        turboStats.liteDroneHits +
        turboStats.errors
    );
}

function turboLogStats(tag) {
    const total = turboStatsTotalOps();
    if (tag !== 'quit' && total === turboLastLoggedOps) return;
    turboLastLoggedOps = total;
    log.info(
        '[tgc-patch][stats][' + tag + '] ' +
        'ram=' + turboStats.ram +
        ' disk=' + turboStats.disk +
        ' net=' + turboStats.net +
        ' dedup=' + turboStats.dedup +
        ' h2=' + turboStats.h2 +
        ' h1=' + turboStats.h1 +
        ' swr=' + turboStats.swrQueued +
        ' upd=' + turboStats.swrUpdated +
        ' dead404=' + turboStats.dead404 +
        ' liteDroneHits=' + turboStats.liteDroneHits +
        ' ramMem=' + (turboRamBytes / 1048576).toFixed(1) + 'MB' +
        ' errors=' + turboStats.errors
    );
}
const TURBO_CDN_HOSTS = new Set(['cdn-sp.tortugasocial.com', 'cdn-s.tortuga.games']);
const TURBO_DEAD_URLS = new Set(['https://content.foto.my.mail.ru/crossdomain.xml']);
const TURBO_READ_HWM = 512 * 1024;
function turboHwmFor(size) {
    const n = Number(size);
    if (!(n > 0)) return 64 * 1024;
    return Math.max(4 * 1024, Math.min(TURBO_READ_HWM, n + 1));
}
const TURBO_SWR_CDN_MS = 24 * 60 * 60 * 1000;
const TURBO_SWR_AVATAR_MS = 7 * 24 * 60 * 60 * 1000;
const TURBO_MAX_BG_REVAL = 2;
const TURBO_MAX_ENGINE_VERSIONS = 2;

const TURBO_RAM_MAX_FILE = 64 * 1024;
const TURBO_RAM_MAX_TOTAL = 48 * 1024 * 1024;
const turboRam = new Map();
let turboRamBytes = 0;

function turboRamDrop(file) {
    const b = turboRam.get(file);
    if (b) {
        turboRamBytes -= b.length;
        turboRam.delete(file);
    }
}

function turboRamPut(file, buf) {
    turboRamDrop(file);
    turboRam.set(file, buf);
    turboRamBytes += buf.length;
    while (turboRamBytes > TURBO_RAM_MAX_TOTAL && turboRam.size > 0) {
        const oldest = turboRam.keys().next().value;
        turboRamDrop(oldest);
    }
}

const turboHttpsAgent = new https.Agent({ keepAlive: true, maxSockets: 16 });
const turboH2Sessions = new Map();
const turboH2DisabledOrigins = new Set();
const turboInFlight = new Map();
const turboRevalActive = new Set();
const turboRevalQueue = [];
let turboRevalRunning = 0;
const turboBoostedPids = new Set();
let turboTmpSeq = 0;
let turboCacheRoot = null;
let turboCacheIndex = null;
let turboMeta = {};
let turboMetaDirty = false;
let turboMetaTimer = null;
let turboCleanupScheduled = false;

function turboGetCacheRoot() {
    if (!turboCacheRoot) {
        turboCacheRoot = path.join(app.getPath('userData'), 'SwfFastCache');
    }
    return turboCacheRoot;
}

function turboMetaPath() {
    return path.join(turboGetCacheRoot(), '_meta.json');
}

function turboEnsureIndex() {
    if (turboCacheIndex !== null) return turboCacheIndex;
    turboCacheIndex = new Map();
    const root = turboGetCacheRoot();
    try {
        if (!fs.existsSync(root)) {
            fs.mkdirSync(root, { recursive: true });
        }
    } catch (_) {
        return turboCacheIndex;
    }

    try {
        const raw = fs.readFileSync(turboMetaPath(), 'utf8');
        const parsed = JSON.parse(raw);
        if (parsed && typeof parsed === 'object') {
            turboMeta = parsed;
        }
    } catch (_) {
        turboMeta = {};
    }

    let totalIndexedBytes = 0;
    function walk(dir) {
        let entries;
        try {
            entries = fs.readdirSync(dir, { withFileTypes: true });
        } catch (_) {
            return;
        }
        for (let i = 0; i < entries.length; i++) {
            const ent = entries[i];
            const full = path.join(dir, ent.name);
            if (ent.isDirectory()) {
                walk(full);
            } else if (ent.isFile()) {
                if (ent.name === '_meta.json' || ent.name.indexOf('.tmp.') >= 0) continue;
                try {
                    const st = fs.statSync(full);
                    if (st.size > 0) {
                        turboCacheIndex.set(full, st.size);
                        totalIndexedBytes += st.size;
                    }
                } catch (_) {}
            }
        }
    }
    walk(root);
    log.info('[tgc-patch][cache] indexed ' + turboCacheIndex.size + ' files (' + (totalIndexedBytes / 1048576).toFixed(1) + ' MB)');

    if (!turboCleanupScheduled) {
        turboCleanupScheduled = true;
        const t = setTimeout(turboMaintenanceCleanup, 15000);
        if (t.unref) t.unref();
        const st = setInterval(() => turboLogStats('60s'), 60000);
        if (st.unref) st.unref();
        app.on('before-quit', () => {
            turboFlushMetaSync();
            turboLogStats('quit');
        });
    }
    return turboCacheIndex;
}

function turboMarkMetaDirty() {
    turboMetaDirty = true;
    if (!turboMetaTimer) {
        turboMetaTimer = setTimeout(() => {
            turboMetaTimer = null;
            turboFlushMetaAsync();
        }, 10000);
        if (turboMetaTimer.unref) turboMetaTimer.unref();
    }
}

function turboFlushMetaAsync() {
    if (!turboMetaDirty) return;
    turboMetaDirty = false;
    try {
        const mp = turboMetaPath();
        const tmp = mp + '.tmp.' + process.pid;
        const data = JSON.stringify(turboMeta);
        fs.writeFile(tmp, data, 'utf8', (err) => {
            if (!err) {
                fs.rename(tmp, mp, () => {});
            }
        });
    } catch (_) {}
}

function turboFlushMetaSync() {
    if (!turboMetaDirty) return;
    turboMetaDirty = false;
    try {
        const mp = turboMetaPath();
        const tmp = mp + '.tmp.' + process.pid;
        fs.writeFileSync(tmp, JSON.stringify(turboMeta), 'utf8');
        fs.renameSync(tmp, mp);
    } catch (_) {}
}

function turboParseVerTuple(str) {
    return str.split('.').map((n) => parseInt(n, 10) || 0);
}

function turboCmpVer(a, b) {
    const va = turboParseVerTuple(a);
    const vb = turboParseVerTuple(b);
    const len = Math.max(va.length, vb.length);
    for (let i = 0; i < len; i++) {
        const da = va[i] || 0;
        const db = vb[i] || 0;
        if (da !== db) return da - db;
    }
    return 0;
}

function turboMaintenanceCleanup() {
    const root = turboGetCacheRoot();
    const families = new Map();
    const md5Families = new Map();
    let tmpDeleted = 0;
    let oldVerDeleted = 0;

    function walk(dir) {
        let entries;
        try {
            entries = fs.readdirSync(dir, { withFileTypes: true });
        } catch (_) {
            return;
        }
        for (let i = 0; i < entries.length; i++) {
            const ent = entries[i];
            const full = path.join(dir, ent.name);
            if (ent.isDirectory()) {
                walk(full);
            } else if (ent.isFile()) {
                if (ent.name.indexOf('.tmp.') >= 0) {
                    try { fs.unlinkSync(full); tmpDeleted += 1; } catch (_) {}
                    continue;
                }
                const m5 = ent.name.match(/^(.+)_([0-9a-f]{32})(\.[a-z0-9]+)$/i);
                if (m5) {
                    const key5 = path.join(dir, m5[1] + m5[3]).toLowerCase();
                    let l5 = md5Families.get(key5);
                    if (!l5) {
                        l5 = [];
                        md5Families.set(key5, l5);
                    }
                    let mt = 0;
                    try { mt = fs.statSync(full).mtimeMs; } catch (_) {}
                    l5.push({ mt: mt, full: full });
                    continue;
                }
                const m = ent.name.match(/^(.+?)_(\d+\.\d+\.\d+)(\.[a-z0-9]+)$/i);
                if (m) {
                    const key = path.join(dir, m[1] + m[3]).toLowerCase();
                    let list = families.get(key);
                    if (!list) {
                        list = [];
                        families.set(key, list);
                    }
                    list.push({ ver: m[2], full: full });
                }
            }
        }
    }
    walk(root);

    md5Families.forEach((list) => {
        if (list.length <= TURBO_MAX_ENGINE_VERSIONS) return;
        list.sort((a, b) => b.mt - a.mt);
        for (let i = TURBO_MAX_ENGINE_VERSIONS; i < list.length; i++) {
            const oldFile = list[i].full;
            try { fs.unlinkSync(oldFile); oldVerDeleted += 1; } catch (_) {}
            turboRamDrop(oldFile);
            if (turboCacheIndex) turboCacheIndex.delete(oldFile);
            const rel = path.relative(root, oldFile).replace(/\\/g, '/');
            if (turboMeta[rel]) {
                delete turboMeta[rel];
                turboMarkMetaDirty();
            }
        }
    });

    families.forEach((list) => {
        if (list.length <= TURBO_MAX_ENGINE_VERSIONS) return;
        list.sort((a, b) => turboCmpVer(b.ver, a.ver));
        for (let i = TURBO_MAX_ENGINE_VERSIONS; i < list.length; i++) {
            const oldFile = list[i].full;
            try { fs.unlinkSync(oldFile); oldVerDeleted += 1; } catch (_) {}
            if (turboCacheIndex) turboCacheIndex.delete(oldFile);
            const rel = path.relative(root, oldFile).replace(/\\/g, '/');
            if (turboMeta[rel]) {
                delete turboMeta[rel];
                turboMarkMetaDirty();
            }
        }
    });
    if (tmpDeleted > 0 || oldVerDeleted > 0) {
        log.info('[tgc-patch][cleanup] removed tmp=' + tmpDeleted + ', oldVersions=' + oldVerDeleted);
    }
}

function turboSchedulePriorityBoost() {
    if (process.platform !== 'win32') {
        return;
    }
    if (!TURBO_AUTO_PRIO || !turboOs || !turboOs.setPriority || !turboOs.constants || !turboOs.constants.priority) {
        return;
    }
    const PRIO_HIGH = turboOs.constants.priority.PRIORITY_HIGH;
    const PRIO_ABOVE = turboOs.constants.priority.PRIORITY_ABOVE_NORMAL;

    function boostNow() {
        try {
            const metrics = app.getAppMetrics();
            for (let i = 0; i < metrics.length; i++) {
                const m = metrics[i];
                if (!m || !m.pid || turboBoostedPids.has(m.pid)) continue;
                if (m.type === 'Pepper Plugin') {
                    try {
                        turboOs.setPriority(m.pid, PRIO_HIGH);
                        turboBoostedPids.add(m.pid);
                        log.info('[tgc-patch][prio] Pepper Plugin pid=' + m.pid + ' -> High');
                    } catch (err) {
                        turboBoostedPids.add(m.pid);
                        log.warn('[tgc-patch][prio] Pepper Plugin pid=' + m.pid + ' failed: ' + (err && err.message));
                    }
                } else if (m.type === 'GPU') {
                    try {
                        turboOs.setPriority(m.pid, PRIO_ABOVE);
                        turboBoostedPids.add(m.pid);
                        log.info('[tgc-patch][prio] GPU pid=' + m.pid + ' -> AboveNormal');
                    } catch (err) {
                        turboBoostedPids.add(m.pid);
                        log.warn('[tgc-patch][prio] GPU pid=' + m.pid + ' failed: ' + (err && err.message));
                    }
                }
            }
        } catch (_) {}
    }

    boostNow();
    [3000, 8000, 15000].forEach((ms) => {
        const t = setTimeout(boostNow, ms);
        if (t.unref) t.unref();
    });
    const iv = setInterval(boostNow, 20000);
    if (iv.unref) iv.unref();
}

function turboMimeFor(filePath) {
    const lower = filePath.toLowerCase();
    if (lower.endsWith('.swf')) return 'application/x-shockwave-flash';
    if (lower.endsWith('.abz')) return 'application/octet-stream';
    if (lower.endsWith('.zip')) return 'application/zip';
    if (lower.endsWith('.xml')) return 'application/xml; charset=utf-8';
    if (lower.endsWith('.json')) return 'application/json; charset=utf-8';
    if (lower.endsWith('.jpg') || lower.endsWith('.jpeg')) return 'image/jpeg';
    if (lower.endsWith('.png')) return 'image/png';
    if (lower.endsWith('.webp')) return 'image/webp';
    if (lower.endsWith('.gif')) return 'image/gif';
    if (lower.endsWith('.mp3')) return 'audio/mpeg';
    return 'application/octet-stream';
}

function turboIsAvatarHost(host) {
    return (
        host.endsWith('.userapi.com') ||
        host.endsWith('.vkuserphoto.ru') ||
        host.endsWith('.mycdn.me') ||
        host === 'filin.mail.ru' ||
        host.endsWith('.userapi.ru')
    );
}

function turboHashName(urlStr, ext) {
    const h = require('crypto').createHash('sha1').update(urlStr).digest('hex');
    return h.substr(0, 2) + '/' + h + (ext && /^\.[a-z0-9]{1,5}$/.test(ext) ? ext : '.jpg');
}

function turboIsQueryAvatar(host, lowerPath, search) {
    if (!search || search.length < 8) return false;
    if (host.endsWith('.mycdn.me') && lowerPath === '/i') return true;
    if (host === 'filin.mail.ru' && lowerPath === '/pic') return true;
    return false;
}

function turboHasSafeSegments(p) {
    const parts = p.split('/').filter(Boolean);
    if (parts.length === 0) return null;
    for (let i = 0; i < parts.length; i++) {
        if (parts[i] === '..' || parts[i] === '.') return null;
    }
    return parts;
}

function turboClassifyCache(urlStr) {
    try {
        const parsed = URL.parse(urlStr);
        if (!parsed || !parsed.hostname) return null;
        const host = parsed.hostname.toLowerCase();
        const p = parsed.pathname || '';
        const lower = p.toLowerCase();

        // CDN static assets (shared namespace between primary CDN and official mirror).
        if (TURBO_CDN_HOSTS.has(host)) {
            if (lower.indexOf('resourceversionstandalone.json') >= 0) return null;
            const okExt =
                lower.endsWith('.swf') ||
                lower.endsWith('.abz') ||
                lower.endsWith('.zip') ||
                lower.endsWith('.jpg') ||
                lower.endsWith('.jpeg') ||
                lower.endsWith('.png') ||
                lower.endsWith('.webp') ||
                lower.endsWith('.gif') ||
                lower.endsWith('.mp3') ||
                lower.endsWith('.xml') ||
                lower.endsWith('.json');
            if (!okExt) return null;
            const parts = turboHasSafeSegments(p);
            if (!parts) return null;
            const file = path.join(turboGetCacheRoot(), ...parts);
            const rel = parts.join('/');
            const base = parts[parts.length - 1];
            const isImmutable =
                /_[0-9a-fA-F]{32}\.[a-z0-9]+$/i.test(base) ||
                /_\d+\.\d+\.\d+\.[a-z0-9]+$/i.test(base);
            if (isImmutable) {
                return { file: file, rel: rel, tier: 'immutable', h2: true, swrMs: 0, host: host };
            }
            const baseLower = base.toLowerCase();
            const isEntryCfg =
                (baseLower.indexOf('appconfig') >= 0 && baseLower.endsWith('.xml')) ||
                baseLower === 'versions.json' ||
                baseLower === 'pnz-island.swf';
            if (isEntryCfg) {
                return { file: file, rel: rel, tier: 'revalidate', h2: true, swrMs: 0, host: host };
            }
            return { file: file, rel: rel, tier: 'swr', h2: true, swrMs: TURBO_SWR_CDN_MS, host: host };
        }

        // Social avatar thumbnails (cached to prevent re-downloading every time Friends opens).
        if (turboIsAvatarHost(host)) {
            const okImg =
                lower.endsWith('.jpg') ||
                lower.endsWith('.jpeg') ||
                lower.endsWith('.png') ||
                lower.endsWith('.webp') ||
                lower.endsWith('.gif');
            if (!okImg) {
                if (turboIsQueryAvatar(host, lower, parsed.search)) {
                    const hname = turboHashName(urlStr, '.jpg');
                    return {
                        file: path.join(turboGetCacheRoot(), '_avatars', hname),
                        rel: '_avatars/' + hname, tier: 'swr', h2: false, swrMs: TURBO_SWR_AVATAR_MS, host: host
                    };
                }
                return null;
            }
            const parts = turboHasSafeSegments(p);
            if (!parts) return null;
            const joined = parts.join('/');
            if (joined.length > 120) {
                const hname = turboHashName(urlStr, path.extname(lower));
                return {
                    file: path.join(turboGetCacheRoot(), '_avatars', hname),
                    rel: '_avatars/' + hname, tier: 'swr', h2: false, swrMs: TURBO_SWR_AVATAR_MS, host: host
                };
            }
            const rel = '_avatars/' + host + '/' + joined;
            const file = path.join(turboGetCacheRoot(), '_avatars', host, ...parts);
            return { file: file, rel: rel, tier: 'swr', h2: false, swrMs: TURBO_SWR_AVATAR_MS, host: host };
        }

        if (turboIsQueryAvatar(host, lower, parsed.search)) {
            const hname = turboHashName(urlStr, '.jpg');
            return {
                file: path.join(turboGetCacheRoot(), '_avatars', hname),
                rel: '_avatars/' + hname, tier: 'swr', h2: false, swrMs: TURBO_SWR_AVATAR_MS, host: host
            };
        }

        return null;
    } catch (_) {
        return null;
    }
}

function turboClearCacheNow() {
    turboRam.clear();
    turboRamBytes = 0;
    turboLiteDroneCache.clear();
    if (turboCacheIndex) turboCacheIndex.clear();
    turboMeta = {};
    turboMetaDirty = false;
    if (turboMetaTimer) {
        clearTimeout(turboMetaTimer);
        turboMetaTimer = null;
    }
    const root = turboGetCacheRoot();
    try {
        if (fs.existsSync(root)) {
            if (fs.rmdirSync) {
                try {
                    fs.rmdirSync(root, { recursive: true });
                } catch (_) {
                    const rmDir = (dir) => {
                        let ents = [];
                        try { ents = fs.readdirSync(dir, { withFileTypes: true }); } catch (_) { return; }
                        for (let i = 0; i < ents.length; i++) {
                            const full = path.join(dir, ents[i].name);
                            if (ents[i].isDirectory()) rmDir(full);
                            else { try { fs.unlinkSync(full); } catch (_) {} }
                        }
                        try { fs.rmdirSync(dir); } catch (_) {}
                    };
                    rmDir(root);
                }
            }
        }
    } catch (_) {}
    try { fs.mkdirSync(root, { recursive: true }); } catch (_) {}
    log.info('[tgc-patch][cache] cleared SwfFastCache + RAM + lite-drones');
}
global.__turboClearCache = turboClearCacheNow;

function turboMakeOnceCallback(callback) {
    let called = false;
    return (resp) => {
        if (called) return;
        called = true;
        callback(resp);
    };
}

function turboNetErrorCode(err) {
    const c = err && err.code;
    if (typeof c === 'number') return c;
    if (c === 'ENOENT') return -6;
    if (c === 'ENOTFOUND' || c === 'EAI_AGAIN') return -105;
    if (c === 'ECONNREFUSED') return -102;
    if (c === 'ECONNRESET' || c === 'EPIPE' || c === 'ECONNABORTED') return -101;
    if (c === 'ETIMEDOUT' || c === 'ESOCKETTIMEDOUT') return -118;
    if (c === 'CERT_HAS_EXPIRED' || c === 'UNABLE_TO_VERIFY_LEAF_SIGNATURE' || c === 'DEPTH_ZERO_SELF_SIGNED_CERT' || c === 'ERR_TLS_CERT_ALTNAME_INVALID') return -200;
    return -2;
}

function turboPipeToPassThrough(body) {
    const out = new PassThrough();
    let ended = false;
    body.on('end', () => { ended = true; });
    body.on('error', () => {
        ended = true;
        if (!out.destroyed) out.end();
    });
    out.on('close', () => {
        if (!ended && body && !body.destroyed && typeof body.destroy === 'function') {
            try { body.destroy(); } catch (_) {}
        }
    });
    body.pipe(out);
    return out;
}

const TURBO_HOP_BY_HOP = new Set([
    'connection', 'keep-alive', 'proxy-authenticate', 'proxy-authorization',
    'proxy-connection', 'te', 'trailers', 'transfer-encoding', 'upgrade'
]);
const TURBO_CONDITIONAL_REQ = new Set([
    'if-none-match', 'if-modified-since', 'if-range', 'range', 'cache-control', 'pragma'
]);

function turboFilterReqHeaders(srcHeaders, keepContentLength, forceIdentity, stripConditional) {
    const out = {};
    if (srcHeaders && typeof srcHeaders === 'object') {
        const keys = Object.keys(srcHeaders);
        for (let i = 0; i < keys.length; i++) {
            const k = keys[i];
            const lk = k.toLowerCase();
            if (lk.startsWith(':')) continue;
            if (lk === 'host' || lk === 'expect' || TURBO_HOP_BY_HOP.has(lk)) continue;
            if (!keepContentLength && lk === 'content-length') continue;
            if (stripConditional && TURBO_CONDITIONAL_REQ.has(lk)) continue;
            if (forceIdentity && lk === 'accept-encoding') continue;
            out[lk] = srcHeaders[k];
        }
    }
    if (forceIdentity) {
        out['accept-encoding'] = 'identity';
    }
    return out;
}

function turboCopyRespHeaders(headers) {
    const out = {};
    if (!headers) return out;
    const keys = Object.keys(headers);
    for (let i = 0; i < keys.length; i++) {
        const k = keys[i];
        const lk = k.toLowerCase();
        if (lk.startsWith(':') || TURBO_HOP_BY_HOP.has(lk)) continue;
        out[k] = headers[k];
    }
    return out;
}

function turboFallbackToNetwork(entry, urlStr, reqHeaders, safeCb) {
    turboRamDrop(entry.file);
    if (turboCacheIndex) turboCacheIndex.delete(entry.file);
    if (turboInFlight.has(entry.file)) {
        const fwdHeaders = turboFilterReqHeaders(reqHeaders, false, false, false);
        turboFetchHttps(urlStr, fwdHeaders, (code, headers, body) => {
            safeCb({ statusCode: code, headers: headers, data: turboPipeToPassThrough(body) });
        }, (err) => {
            safeCb({ error: turboNetErrorCode(err) });
        }, true);
        return;
    }
    turboStreamAndCache(entry, urlStr, reqHeaders, safeCb, 0);
}

function turboIsVipDroneEntry(entry) {
    return !!(
        TURBO_LITE_DRONES &&
        turboZlib &&
        entry &&
        entry.rel &&
        entry.rel.toLowerCase().endsWith('/swf/furniture/vip2/vipdrone.swf')
    );
}

function turboEncodeSwfTag(tc, payload) {
    const n = payload.length;
    if (n < 0x3f) {
        const hdr = Buffer.allocUnsafe(2);
        hdr.writeUInt16LE((tc << 6) | n, 0);
        return [hdr, payload];
    }
    const hdr = Buffer.allocUnsafe(6);
    hdr.writeUInt16LE((tc << 6) | 0x3f, 0);
    hdr.writeUInt32LE(n, 2);
    return [hdr, payload];
}

function turboOptimizeVipDroneSwf(rawBuf) {
    try {
        if (!turboZlib || !rawBuf || rawBuf.length < 16) return null;
        const sig = rawBuf.toString('ascii', 0, 3);
        const ver = rawBuf[3];
        if (ver < 8 || (sig !== 'CWS' && sig !== 'FWS')) return null;
        const body = sig === 'CWS' ? turboZlib.inflateSync(rawBuf.slice(8)) : rawBuf.slice(8);
        if (body.length < 12) return null;
        const nbits = body[0] >> 3;
        const hdrEnd = ((5 + 4 * nbits + 7) >> 3) + 4;
        if (hdrEnd > body.length) return null;

        // Pass 1: parse SymbolClass (tag 76) to preserve exported assets and locate Drone*F/B clips.
        const symbols = new Map();
        const tags = [];
        let pos = hdrEnd;
        while (pos + 2 <= body.length) {
            const th = body.readUInt16LE(pos);
            pos += 2;
            const tc = th >> 6;
            let tl = th & 0x3f;
            if (tl === 0x3f) {
                if (pos + 4 > body.length) return null;
                tl = body.readUInt32LE(pos);
                pos += 4;
            }
            if (pos + tl > body.length) return null;
            const payload = body.slice(pos, pos + tl);
            tags.push([tc, payload]);
            pos += tl;
            if (tc === 76 && payload.length >= 2) {
                const cnt = payload.readUInt16LE(0);
                let sp = 2;
                for (let i = 0; i < cnt && sp + 2 < payload.length; i++) {
                    const cid = payload.readUInt16LE(sp);
                    sp += 2;
                    const nul = payload.indexOf(0, sp);
                    if (nul < 0) break;
                    symbols.set(cid, payload.toString('utf8', sp, nul));
                    sp = nul + 1;
                }
            }
            if (tc === 0) break;
        }

        // Sanity check: confirm this really is VipDrone.swf before mutating.
        let hasDroneSym = false;
        const droneFbCids = new Set();
        symbols.forEach((name, cid) => {
            if (name.startsWith('VipDrone') || name.startsWith('DroneBase')) hasDroneSym = true;
            if (/^Drone(Base|Allie|SteamBoy)\d+[FB]$/.test(name)) droneFbCids.add(cid);
        });
        if (!hasDroneSym || droneFbCids.size === 0) return null;

        const outParts = [body.slice(0, hdrEnd)];
        const showFrameTag = Buffer.from([0x40, 0x00]); // tag 1, len 0
        const endTag = Buffer.from([0x00, 0x00]);       // tag 0, len 0

        for (let i = 0; i < tags.length; i++) {
            const tc = tags[i][0];
            const tb = tags[i][1];
            if (tc !== 39 || tb.length < 4) {
                const enc = turboEncodeSwfTag(tc, tb);
                outParts.push(enc[0], enc[1]);
                continue;
            }
            const cid = tb.readUInt16LE(0);
            const fc = tb.readUInt16LE(2);
            const sym = symbols.get(cid) || '';
            const freeze = fc > 1 && (!sym || sym.startsWith('VipDrone_fla'));
            const addCache = droneFbCids.has(cid);

            const subParts = [];
            let sp = 4;
            while (sp + 2 <= tb.length) {
                const sth = tb.readUInt16LE(sp);
                sp += 2;
                const stc = sth >> 6;
                let stl = sth & 0x3f;
                if (stl === 0x3f) {
                    if (sp + 4 > tb.length) return null;
                    stl = tb.readUInt32LE(sp);
                    sp += 4;
                }
                if (sp + stl > tb.length) return null;
                const stb = tb.slice(sp, sp + stl);
                sp += stl;

                if (freeze && stc === 1) {
                    subParts.push(showFrameTag, endTag);
                    break;
                }
                if (stc === 70 && stb.length >= 5) {
                    const f1 = stb[0];
                    const f2 = stb[1];
                    // Strip PlaceObject3 BlendMode-only (blendMode=layer) -> PlaceObject2.
                    if (f2 === 0x02 && !(f1 & 0x80)) {
                        const p2 = Buffer.allocUnsafe(stb.length - 2);
                        p2[0] = f1;
                        stb.copy(p2, 1, 2, stb.length - 1);
                        const enc = turboEncodeSwfTag(26, p2);
                        subParts.push(enc[0], enc[1]);
                        continue;
                    }
                } else if (stc === 26 && addCache && stb.length >= 3) {
                    const f1 = stb[0];
                    // Add cacheAsBitmap=1 via PlaceObject3 on Drone*F/B state placements.
                    if ((f1 & 0x02) && !(f1 & 0x80)) {
                        const p3 = Buffer.allocUnsafe(stb.length + 2);
                        p3[0] = f1;
                        p3[1] = 0x04;
                        stb.copy(p3, 2, 1);
                        p3[p3.length - 1] = 0x01;
                        const enc = turboEncodeSwfTag(70, p3);
                        subParts.push(enc[0], enc[1]);
                        continue;
                    }
                }
                const enc = turboEncodeSwfTag(stc, stb);
                subParts.push(enc[0], enc[1]);
                if (stc === 0) break;
            }
            const spriteHdr = Buffer.allocUnsafe(4);
            spriteHdr.writeUInt16LE(cid, 0);
            spriteHdr.writeUInt16LE(freeze ? 1 : fc, 2);
            const spritePayload = Buffer.concat([spriteHdr].concat(subParts));
            const enc = turboEncodeSwfTag(39, spritePayload);
            outParts.push(enc[0], enc[1]);
        }

        const newBody = Buffer.concat(outParts);
        const comp = turboZlib.deflateSync(newBody, { level: 6 });
        const swfHdr = Buffer.allocUnsafe(8);
        swfHdr.write('CWS', 0, 'ascii');
        swfHdr[3] = ver;
        swfHdr.writeUInt32LE(newBody.length + 8, 4);
        return Buffer.concat([swfHdr, comp]);
    } catch (_) {
        return null;
    }
}

function turboSetContentLengthHeader(headers, len) {
    const out = {};
    if (headers) {
        const keys = Object.keys(headers);
        for (let i = 0; i < keys.length; i++) {
            const k = keys[i];
            if (k.toLowerCase() === 'content-length') continue;
            out[k] = headers[k];
        }
    }
    out['content-length'] = String(len);
    return out;
}

function turboServeFromDisk(entry, size, safeCb, urlStr, reqHeaders) {
    if (turboIsVipDroneEntry(entry)) {
        const cached = turboLiteDroneCache.get(entry.file);
        if (cached && cached.origSize === size) {
            turboStats.liteDroneHits += 1;
            const mem = new PassThrough();
            mem.end(cached.buf);
            safeCb({
                statusCode: 200,
                headers: {
                    'content-type': turboMimeFor(entry.file),
                    'content-length': String(cached.buf.length),
                    'access-control-allow-origin': '*'
                },
                data: mem
            });
            return;
        }
        fs.readFile(entry.file, (err, rawBuf) => {
            if (err || rawBuf.length !== size) {
                if (urlStr) {
                    turboFallbackToNetwork(entry, urlStr, reqHeaders, safeCb);
                } else {
                    turboRamDrop(entry.file);
                    turboLiteDroneCache.delete(entry.file);
                    if (turboCacheIndex) turboCacheIndex.delete(entry.file);
                    safeCb({ error: -6 });
                }
                return;
            }
            const t0 = Date.now();
            const optBuf = turboOptimizeVipDroneSwf(rawBuf);
            const finalBuf = optBuf || rawBuf;
            if (optBuf) {
                turboLiteDroneCache.set(entry.file, { origSize: size, buf: optBuf });
                turboStats.liteDroneHits += 1;
                log.info(
                    '[tgc-patch][lite-drones] ' + entry.rel + ' ' +
                    Math.round(rawBuf.length / 1024) + ' KB -> ' +
                    Math.round(optBuf.length / 1024) + ' KB (' + (Date.now() - t0) + ' ms)'
                );
            } else {
                log.warn('[tgc-patch][lite-drones] optimization failed for ' + entry.rel + ', serving original');
            }
            const mem = new PassThrough();
            mem.end(finalBuf);
            safeCb({
                statusCode: 200,
                headers: {
                    'content-type': turboMimeFor(entry.file),
                    'content-length': String(finalBuf.length),
                    'access-control-allow-origin': '*'
                },
                data: mem
            });
        });
        return;
    }
    const hdrs = {
        'content-type': turboMimeFor(entry.file),
        'content-length': String(size),
        'access-control-allow-origin': '*'
    };
    const hot = turboRam.get(entry.file);
    if (hot && hot.length === size) {
        turboStats.ram += 1;
        turboRam.delete(entry.file);
        turboRam.set(entry.file, hot);
        const mem = new PassThrough();
        mem.end(hot);
        safeCb({ statusCode: 200, headers: hdrs, data: mem });
        return;
    }
    if (size > 0 && size <= TURBO_RAM_MAX_FILE) {
        fs.readFile(entry.file, (err, buf) => {
            if (err || buf.length !== size) {
                if (urlStr) {
                    turboFallbackToNetwork(entry, urlStr, reqHeaders, safeCb);
                } else {
                    turboRamDrop(entry.file);
                    if (turboCacheIndex) turboCacheIndex.delete(entry.file);
                    safeCb({ error: -6 });
                }
                return;
            }
            turboStats.disk += 1;
            turboRamPut(entry.file, buf);
            const mem = new PassThrough();
            mem.end(buf);
            safeCb({ statusCode: 200, headers: hdrs, data: mem });
        });
        return;
    }
    const stream = fs.createReadStream(entry.file, { highWaterMark: turboHwmFor(size) });
    let opened = false;
    stream.once('open', () => {
        opened = true;
        turboStats.disk += 1;
        safeCb({
            statusCode: 200,
            headers: hdrs,
            data: stream
        });
    });
    stream.once('error', () => {
        if (!opened) {
            if (urlStr) {
                turboFallbackToNetwork(entry, urlStr, reqHeaders, safeCb);
            } else {
                turboRamDrop(entry.file);
                if (turboCacheIndex) turboCacheIndex.delete(entry.file);
                safeCb({ error: -6 });
            }
        } else {
            if (turboCacheIndex) turboCacheIndex.delete(entry.file);
        }
    });
}

function turboUpdateMeta(entry, headers, size) {
    const prev = turboMeta[entry.rel] || {};
    turboMeta[entry.rel] = {
        e: (headers && headers['etag']) || prev.e || '',
        m: (headers && headers['last-modified']) || prev.m || '',
        c: Date.now(),
        s: size
    };
    turboMarkMetaDirty();
}

function turboGetH2Session(origin) {
    if (!TURBO_USE_HTTP2 || !turboHttp2 || turboH2DisabledOrigins.has(origin)) return null;
    let sess = turboH2Sessions.get(origin);
    if (sess && !sess.closed && !sess.destroyed) return sess;
    try {
        sess = turboHttp2.connect(origin);
        sess.unref();
        const drop = () => {
            if (turboH2Sessions.get(origin) === sess) {
                turboH2Sessions.delete(origin);
            }
        };
        sess.on('error', () => {
            turboH2DisabledOrigins.add(origin);
            log.warn('[tgc-patch][http2] disabled for ' + origin + ' (session error), using HTTP/1.1');
            drop();
        });
        sess.on('close', drop);
        sess.on('goaway', drop);
        turboH2Sessions.set(origin, sess);
        log.info('[tgc-patch][http2] connected ' + origin);
        return sess;
    } catch (_) {
        turboH2DisabledOrigins.add(origin);
        log.warn('[tgc-patch][http2] disabled for ' + origin + ' (connect error), using HTTP/1.1');
        return null;
    }
}

function turboFetchHttps(urlStr, reqHeaders, onResponse, onError, allowRetry) {
    const parsed = URL.parse(urlStr);
    const useAgent = allowRetry !== false ? turboHttpsAgent : false;
    const opts = {
        protocol: parsed.protocol,
        hostname: parsed.hostname,
        port: parsed.port,
        path: parsed.path,
        method: 'GET',
        headers: reqHeaders,
        agent: useAgent
    };
    let done = false;
    let responded = false;
    const req = https.request(opts, (resp) => {
        if (done) {
            resp.resume();
            return;
        }
        responded = true;
        done = true;
        req.setTimeout(0);
        onResponse(resp.statusCode, turboCopyRespHeaders(resp.headers), resp, () => resp.complete);
    });
    req.setTimeout(20000, () => {
        if (!responded) {
            const err = new Error('Request timeout');
            err.code = 'ETIMEDOUT';
            try { req.destroy(err); } catch (_) {}
        }
    });
    req.on('error', (err) => {
        if (done || responded) return;
        done = true;
        // Retry once on a fresh socket if a pooled keep-alive socket went stale.
        if (useAgent !== false) {
            turboFetchHttps(urlStr, reqHeaders, onResponse, onError, false);
            return;
        }
        onError(err);
    });
    req.end();
}

function turboFetchWithH2Fallback(urlStr, reqHeaders, useH2, onResponse, onError) {
    if (!useH2 || !TURBO_USE_HTTP2 || !turboHttp2) {
        turboStats.h1 += 1;
        turboFetchHttps(urlStr, reqHeaders, onResponse, onError, true);
        return;
    }
    const parsed = URL.parse(urlStr);
    const origin = parsed.protocol + '//' + parsed.host;
    if (turboH2DisabledOrigins.has(origin)) {
        turboStats.h1 += 1;
        turboFetchHttps(urlStr, reqHeaders, onResponse, onError, true);
        return;
    }
    const sess = turboGetH2Session(origin);
    if (!sess) {
        turboStats.h1 += 1;
        turboFetchHttps(urlStr, reqHeaders, onResponse, onError, true);
        return;
    }
    let responded = false;
    let fellBack = false;
    let timer = null;
    let h2Req;
    const fallback = () => {
        if (responded || fellBack) return;
        fellBack = true;
        if (timer) { clearTimeout(timer); timer = null; }
        turboH2DisabledOrigins.add(origin);
        log.warn('[tgc-patch][http2] fallback to HTTP/1.1 for ' + origin);
        try { if (h2Req && !h2Req.destroyed) h2Req.destroy(); } catch (_) {}
        turboStats.h1 += 1;
        turboFetchHttps(urlStr, reqHeaders, onResponse, onError, true);
    };
    try {
        const h2Headers = Object.assign(
            { ':path': parsed.path || '/', ':method': 'GET' },
            turboFilterReqHeaders(reqHeaders, false, false, false)
        );
        h2Req = sess.request(h2Headers);
    } catch (_) {
        fallback();
        return;
    }
    timer = setTimeout(fallback, 10000);
    if (timer.unref) timer.unref();

    h2Req.on('response', (headers) => {
        if (responded || fellBack) {
            try { h2Req.destroy(); } catch (_) {}
            return;
        }
        responded = true;
        turboStats.h2 += 1;
        if (timer) { clearTimeout(timer); timer = null; }
        const statusCode = headers[':status'] || 200;
        let endedClean = false;
        let aborted = false;
        h2Req.on('aborted', () => { aborted = true; });
        h2Req.on('end', () => { endedClean = true; });
        onResponse(statusCode, turboCopyRespHeaders(headers), h2Req, () => endedClean && !aborted);
    });
    h2Req.on('error', fallback);
    h2Req.on('close', () => {
        if (!responded && !fellBack) fallback();
    });
    h2Req.end();
}

function turboFinishInFlight(file, ok) {
    const waiters = turboInFlight.get(file);
    turboInFlight.delete(file);
    if (!waiters) return;
    for (let i = 0; i < waiters.length; i++) {
        try { waiters[i](ok); } catch (_) {}
    }
}

function turboEnqueueRevalidate(entry, urlStr) {
    if (!entry || turboRevalActive.has(entry.file)) return;
    const meta = turboMeta[entry.rel];
    if (meta && meta.c && Date.now() - meta.c < entry.swrMs) return;
    turboRevalActive.add(entry.file);
    turboStats.swrQueued += 1;
    turboRevalQueue.push({ entry: entry, urlStr: urlStr });
    turboPumpRevalQueue();
}

function turboPumpRevalQueue() {
    while (turboRevalQueue.length > 0 && turboRevalRunning < TURBO_MAX_BG_REVAL) {
        const job = turboRevalQueue.shift();
        turboRevalRunning += 1;
        turboRunBackgroundHead(job.entry, job.urlStr);
    }
}

function turboFinishReval(file) {
    turboRevalActive.delete(file);
    if (turboRevalRunning > 0) turboRevalRunning -= 1;
    turboPumpRevalQueue();
}

function turboRunBackgroundHead(entry, urlStr) {
    const prev = turboMeta[entry.rel] || {};
    const parsed = URL.parse(urlStr);
    const req = https.request({
        hostname: parsed.hostname,
        port: parsed.port,
        path: parsed.path,
        method: 'HEAD',
        agent: turboHttpsAgent,
        timeout: 8000,
        headers: { 'accept-encoding': 'identity' }
    }, (resp) => {
        resp.resume();
        const remoteEtag = resp.headers['etag'] || '';
        const remoteMod = resp.headers['last-modified'] || '';
        const remoteLen = parseInt(resp.headers['content-length'] || '0', 10) || 0;
        const localSize = (turboCacheIndex && turboCacheIndex.get(entry.file)) || 0;

        let changed = false;
        if (resp.statusCode === 200) {
            if (remoteEtag && prev.e) {
                changed = remoteEtag !== prev.e;
            } else if (remoteMod && prev.m) {
                changed = remoteMod !== prev.m;
            } else if (remoteLen > 0 && localSize > 0) {
                changed = remoteLen !== localSize;
            }
        }

        if (!changed) {
            turboUpdateMeta(entry, resp.headers, localSize);
            turboFinishReval(entry.file);
            return;
        }

        // Changed on CDN -> quietly download updated file atomically in background.
        turboFetchHttps(urlStr, { 'accept-encoding': 'identity' }, (code, headers, body, isClean) => {
            if (code !== 200 || headers['content-encoding']) {
                body.resume();
                turboFinishReval(entry.file);
                return;
            }
            const expectedLen = parseInt(headers['content-length'] || '0', 10) || 0;
            let tmpFile = null;
            let ws = null;
            let written = 0;
            try {
                fs.mkdirSync(path.dirname(entry.file), { recursive: true });
                turboTmpSeq += 1;
                tmpFile = entry.file + '.tmp.' + process.pid + '.' + turboTmpSeq;
                ws = fs.createWriteStream(tmpFile);
                ws.on('error', () => { ws = null; });
            } catch (_) {
                body.resume();
                turboFinishReval(entry.file);
                return;
            }
            body.on('data', (chunk) => {
                if (ws) {
                    written += chunk.length;
                    ws.write(chunk);
                }
            });
            body.on('end', () => {
                if (!ws) {
                    try { fs.unlinkSync(tmpFile); } catch (_) {}
                    turboFinishReval(entry.file);
                    return;
                }
                const ok = isClean() && written > 0 && (expectedLen === 0 || written === expectedLen);
                ws.end(() => {
                    if (ok) {
                        try {
                            fs.renameSync(tmpFile, entry.file);
                            turboRamDrop(entry.file);
                            turboLiteDroneCache.delete(entry.file);
                            if (turboCacheIndex) turboCacheIndex.set(entry.file, written);
                            turboUpdateMeta(entry, headers, written);
                            turboStats.swrUpdated += 1;
                            log.info('[tgc-patch][swr] updated ' + entry.rel + ' (' + written + ' B)');
                        } catch (_) {
                            try { fs.unlinkSync(tmpFile); } catch (__) {}
                        }
                    } else {
                        try { fs.unlinkSync(tmpFile); } catch (_) {}
                    }
                    turboFinishReval(entry.file);
                });
            });
            body.on('error', () => {
                if (ws) { try { ws.destroy(); } catch (_) {} }
                try { fs.unlinkSync(tmpFile); } catch (_) {}
                turboFinishReval(entry.file);
            });
        }, () => {
            turboFinishReval(entry.file);
        });
    });
    req.on('timeout', () => {
        try { req.destroy(); } catch (_) {}
    });
    req.on('error', () => {
        turboFinishReval(entry.file);
    });
    req.end();
}

function turboStreamAndCache(entry, urlStr, reqHeaders, callback, fallbackSize) {
    const safeCb = turboMakeOnceCallback(callback);
    turboStats.net += 1;
    turboInFlight.set(entry.file, []);
    const cleanHeaders = turboFilterReqHeaders(reqHeaders, false, true, true);
    if (entry.tier === 'revalidate' && fallbackSize > 0) {
        const prev = turboMeta[entry.rel];
        if (prev && prev.e) cleanHeaders['if-none-match'] = prev.e;
        if (prev && prev.m) cleanHeaders['if-modified-since'] = prev.m;
    }

    let responded = false;
    turboFetchWithH2Fallback(urlStr, cleanHeaders, entry.h2, (statusCode, respHeaders, body, isClean) => {
        if (statusCode === 304 && fallbackSize > 0) {
            body.resume();
            turboUpdateMeta(entry, respHeaders, fallbackSize);
            turboFinishInFlight(entry.file, true);
            responded = true;
            turboServeFromDisk(entry, fallbackSize, safeCb, urlStr, reqHeaders);
            return;
        }

        const data = new PassThrough();
        let tmpFile = null;
        let fileStream = null;
        let writtenBytes = 0;
        const expectedLen = parseInt(respHeaders['content-length'] || '0', 10) || 0;
        const canCache = statusCode === 200 && !respHeaders['content-encoding'];
        const optimizeDrone = canCache && turboIsVipDroneEntry(entry);
        const droneChunks = optimizeDrone ? [] : null;

        if (canCache) {
            try {
                fs.mkdirSync(path.dirname(entry.file), { recursive: true });
                turboTmpSeq += 1;
                tmpFile = entry.file + '.tmp.' + process.pid + '.' + turboTmpSeq;
                fileStream = fs.createWriteStream(tmpFile);
                fileStream.on('error', () => {
                    fileStream = null;
                });
            } catch (_) {
                tmpFile = null;
                fileStream = null;
            }
        }

        if (optimizeDrone) {
            body.on('data', (chunk) => {
                droneChunks.push(chunk);
                if (fileStream) {
                    writtenBytes += chunk.length;
                    fileStream.write(chunk);
                }
            });
            body.on('end', () => {
                const rawBuf = Buffer.concat(droneChunks);
                const ok = isClean() && rawBuf.length > 0 && (expectedLen === 0 || rawBuf.length === expectedLen);
                const sendBuf = () => {
                    let optBuf = null;
                    if (ok) {
                        const t0 = Date.now();
                        optBuf = turboOptimizeVipDroneSwf(rawBuf);
                        if (optBuf) {
                            turboLiteDroneCache.set(entry.file, { origSize: rawBuf.length, buf: optBuf });
                            turboStats.liteDroneHits += 1;
                            log.info(
                                '[tgc-patch][lite-drones] ' + entry.rel + ' ' +
                                Math.round(rawBuf.length / 1024) + ' KB -> ' +
                                Math.round(optBuf.length / 1024) + ' KB (' + (Date.now() - t0) + ' ms)'
                            );
                        } else {
                            log.warn('[tgc-patch][lite-drones] optimization failed for ' + entry.rel + ', serving original');
                        }
                    }
                    const finalBuf = optBuf || rawBuf;
                    responded = true;
                    const mem = new PassThrough();
                    mem.end(finalBuf);
                    safeCb({
                        statusCode: statusCode,
                        headers: turboSetContentLengthHeader(respHeaders, finalBuf.length),
                        data: mem
                    });
                };
                if (fileStream && tmpFile) {
                    const finalTmp = tmpFile;
                    fileStream.end(() => {
                        if (ok) {
                            try {
                                fs.renameSync(finalTmp, entry.file);
                                turboRamDrop(entry.file);
                                turboLiteDroneCache.delete(entry.file);
                                if (turboCacheIndex) turboCacheIndex.set(entry.file, rawBuf.length);
                                if (entry.tier !== 'immutable') {
                                    turboUpdateMeta(entry, respHeaders, rawBuf.length);
                                }
                                sendBuf();
                                turboFinishInFlight(entry.file, true);
                                return;
                            } catch (_) {
                                try { fs.unlinkSync(finalTmp); } catch (__) {}
                            }
                        } else {
                            try { fs.unlinkSync(finalTmp); } catch (_) {}
                        }
                        sendBuf();
                        turboFinishInFlight(entry.file, false);
                    });
                } else {
                    sendBuf();
                    turboFinishInFlight(entry.file, false);
                }
            });
            body.on('error', (err) => {
                if (fileStream && tmpFile) {
                    try { fileStream.destroy(); } catch (_) {}
                    try { fs.unlinkSync(tmpFile); } catch (_) {}
                }
                if (!responded) {
                    responded = true;
                    safeCb({ error: turboNetErrorCode(err) });
                }
                turboFinishInFlight(entry.file, false);
            });
            return;
        }

        body.on('data', (chunk) => {
            if (!data.destroyed) data.push(chunk);
            if (fileStream) {
                writtenBytes += chunk.length;
                fileStream.write(chunk);
            }
        });
        body.on('end', () => {
            if (!data.destroyed) data.push(null);
            if (fileStream && tmpFile) {
                const finalTmp = tmpFile;
                const ok = isClean() && writtenBytes > 0 && (expectedLen === 0 || writtenBytes === expectedLen);
                fileStream.end(() => {
                    if (ok) {
                        try {
                            fs.renameSync(finalTmp, entry.file);
                            turboRamDrop(entry.file);
                            turboLiteDroneCache.delete(entry.file);
                            if (turboCacheIndex) turboCacheIndex.set(entry.file, writtenBytes);
                            if (entry.tier !== 'immutable') {
                                turboUpdateMeta(entry, respHeaders, writtenBytes);
                            }
                            turboFinishInFlight(entry.file, true);
                            return;
                        } catch (_) {
                            try { fs.unlinkSync(finalTmp); } catch (__) {}
                        }
                    } else {
                        try { fs.unlinkSync(finalTmp); } catch (_) {}
                    }
                    turboFinishInFlight(entry.file, false);
                });
            } else {
                turboFinishInFlight(entry.file, false);
            }
        });
        body.on('error', () => {
            if (!data.destroyed) data.push(null);
            if (fileStream && tmpFile) {
                try { fileStream.destroy(); } catch (_) {}
                try { fs.unlinkSync(tmpFile); } catch (_) {}
            }
            turboFinishInFlight(entry.file, false);
        });

        responded = true;
        safeCb({
            statusCode: statusCode,
            headers: respHeaders,
            data: data
        });
        if (statusCode >= 400) {
            turboStats.errors += 1;
            log.error('GET | ' + urlStr + ' | Error: ' + statusCode);
        }
    }, (err) => {
        turboFinishInFlight(entry.file, false);
        if (responded) return;
        if (fallbackSize > 0) {
            turboServeFromDisk(entry, fallbackSize, safeCb, urlStr, reqHeaders);
            return;
        }
        turboStats.errors += 1;
        safeCb({ error: turboNetErrorCode(err) });
        log.error('GET | ' + urlStr + ' | Error: ' + err.code + ' ' + err.message);
    });
}

function reimplementProtocols() {
    const dpiVal = app.commandLine.hasSwitch('force-device-scale-factor')
        ? app.commandLine.getSwitchValue('force-device-scale-factor')
        : 'native';
    log.info(
        '[tgc-patch] Active: gpuFlags=' + (process.platform === 'darwin' ? 'macos-safe' : 'win-perf') +
        ', wmode=' + TURBO_WMODE +
        ', http2=' + TURBO_USE_HTTP2 +
        ', autoPrio=' + TURBO_AUTO_PRIO +
        ', liteDrones=' + TURBO_LITE_DRONES +
        ', dpi=' + dpiVal +
        ', vkFriendsToken=' + TURBO_VK_FRIENDS_TOKEN +
        ', threadpool=' + (process.env.UV_THREADPOOL_SIZE || 'default')
    );
    const cacheIndex = turboEnsureIndex();

    protocol.interceptStreamProtocol('https', (request, callback) => {
        const safeCb = turboMakeOnceCallback(callback);
        if (request.url.startsWith('https://tgc.el/closeBillingWindow')) {
            IpcController.instance().closeBillingWindow();
            return;
        }

        if (!request.url.startsWith('https://tgc.el/')) {
            if (request.method === 'GET') {
                if (TURBO_DEAD_URLS.has(request.url.split('?')[0])) {
                    turboStats.dead404 += 1;
                    const empty = new PassThrough();
                    empty.end();
                    safeCb({ statusCode: 404, headers: { 'content-length': '0' }, data: empty });
                    return;
                }

                const hasRange = request.headers && (request.headers['range'] || request.headers['Range']);
                const entry = hasRange ? null : turboClassifyCache(request.url);
                if (entry) {
                    const cachedSize = cacheIndex.get(entry.file) || 0;
                    if (cachedSize > 0 && entry.tier === 'immutable') {
                        turboServeFromDisk(entry, cachedSize, safeCb, request.url, request.headers);
                        return;
                    }
                    if (cachedSize > 0 && entry.tier === 'swr') {
                        turboServeFromDisk(entry, cachedSize, safeCb, request.url, request.headers);
                        turboEnqueueRevalidate(entry, request.url);
                        return;
                    }
                    if (turboInFlight.has(entry.file)) {
                        turboStats.dedup += 1;
                        turboInFlight.get(entry.file).push((ok) => {
                            const sz = ok ? (cacheIndex.get(entry.file) || 0) : 0;
                            if (sz > 0) {
                                turboServeFromDisk(entry, sz, safeCb, request.url, request.headers);
                            } else {
                                const fwdHeaders = turboFilterReqHeaders(request.headers, false, false, false);
                                turboFetchHttps(request.url, fwdHeaders, (code, headers, body) => {
                                    safeCb({ statusCode: code, headers: headers, data: turboPipeToPassThrough(body) });
                                }, (err) => safeCb({ error: turboNetErrorCode(err) }), true);
                            }
                        });
                        return;
                    }
                    turboStreamAndCache(entry, request.url, request.headers, safeCb, cachedSize);
                    return;
                }

                // Non-cached GET: strip hop-by-hop headers, wrap in PassThrough, retry stale sockets once.
                const fwdHeaders = turboFilterReqHeaders(request.headers, false, false, false);
                turboFetchHttps(request.url, fwdHeaders, (statusCode, respHeaders, body) => {
                    safeCb({
                        statusCode: statusCode,
                        headers: respHeaders,
                        data: turboPipeToPassThrough(body)
                    });
                    if (statusCode >= 400) {
                        log.error(request.method + ' | ' + request.url + ' | Error: ' + statusCode);
                    }
                }, (err) => {
                    safeCb({ error: turboNetErrorCode(err) });
                    log.error(request.method + ' | ' + request.url + ' | Error: ' + err.code + ' ' + err.message);
                }, true);
            } else {
                const urlInfo = URL.parse(request.url);
                const fwdHeaders = turboFilterReqHeaders(request.headers, true, false, false);
                const options = {
                    host: urlInfo.hostname,
                    port: urlInfo.port,
                    path: urlInfo.path,
                    method: request.method || 'POST',
                    headers: fwdHeaders
                };
                const req = https.request(options, (resp) => {
                    safeCb({
                        statusCode: resp.statusCode,
                        headers: turboCopyRespHeaders(resp.headers),
                        data: turboPipeToPassThrough(resp)
                    });
                    if (resp.statusCode >= 400) {
                        log.error(request.method + ' | ' + request.url + ' | Error: ' + resp.statusCode + ' ' + resp.statusMessage);
                    }
                }).on('error', (err) => {
                    safeCb({ error: turboNetErrorCode(err) });
                    log.error(request.method + ' | ' + request.url + ' | Error: ' + err.code + ' ' + err.message);
                });
                if (request && request.uploadData && request.uploadData.length > 0) {
                    for (let i = 0; i < request.uploadData.length; i++) {
                        const part = request.uploadData[i];
                        if (part && part.bytes) {
                            req.write(part.bytes);
                        }
                    }
                }
                req.end();
            }
            return;
        }

        let url = request.url.substr(15);

        if (url.indexOf('#') >= 0) {
            url = url.substr(0, url.indexOf('#'));
        }
        if (url.indexOf('?') >= 0) {
            url = url.substr(0, url.indexOf('?'));
        }
        if (url === '') {
            url = 'index.html';
        }

        let mime = 'text/html';
        if (url.endsWith('.js')) {
            mime = 'text/javascript';
        } else if (url.endsWith('.css')) {
            mime = 'text/css';
        }

        safeCb({
            headers: {
                'Content-Type': mime
            },
            data: fs.createReadStream(__dirname + '/dist/' + url)
        });
    });
}
"#;
