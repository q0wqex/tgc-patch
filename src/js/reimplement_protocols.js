/* TGC_TURBO_PATCH_PROTO */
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
const TURBO_FIX_SWF_TIMERS = __TURBO_FIX_SWF_TIMERS__;
const TURBO_MUTE_NOTIFS = new Set(__TURBO_MUTE_NOTIFS__);
const TURBO_HIDE_INFO_NOTIFS = TURBO_MUTE_NOTIFS.size > 0;
const TURBO_EDITABLE_TRANSFER = __TURBO_EDITABLE_TRANSFER__;
const TURBO_AVATAR_CACHE_LIMIT = 6;
const TURBO_SWF_SANITIZE_VER = 2;
const TURBO_VK_FRIENDS_TOKEN = __TURBO_VK_FRIENDS_TOKEN__;
const turboLiteDroneCache = new Map();
const TURBO_TIMER_FIX_CACHE_MAX_FILE = 2 * 1024 * 1024;
const TURBO_TIMER_FIX_CACHE_MAX_TOTAL = 8 * 1024 * 1024;
const turboTimerFixCache = new Map();
let turboTimerFixCacheBytes = 0;

function turboTimerFixCacheDrop(file) {
    const c = turboTimerFixCache.get(file);
    if (c) {
        turboTimerFixCacheBytes -= c.buf.length;
        turboTimerFixCache.delete(file);
    }
}

function turboTimerFixCachePut(file, origSize, buf, metaInfo) {
    if (!buf || buf.length > TURBO_TIMER_FIX_CACHE_MAX_FILE) return;
    turboTimerFixCacheDrop(file);
    turboTimerFixCache.set(file, {
        origSize: origSize,
        buf: buf,
        hasTimers: !!(metaInfo && metaInfo.hasTimers),
        rootPlaces: (metaInfo && metaInfo.rootPlaces) || 0
    });
    turboTimerFixCacheBytes += buf.length;
    while (turboTimerFixCacheBytes > TURBO_TIMER_FIX_CACHE_MAX_TOTAL && turboTimerFixCache.size > 0) {
        const oldest = turboTimerFixCache.keys().next().value;
        turboTimerFixCacheDrop(oldest);
    }
}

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
    timerFixHits: 0,
    rootStripHits: 0,
    rootPlacesRemoved: 0,
    avatarCacheHits: 0,
    notifsMuted: 0,
    editableTransferHits: 0,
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
        turboStats.timerFixHits +
        turboStats.rootStripHits +
        turboStats.avatarCacheHits +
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
        ' timerFixHits=' + turboStats.timerFixHits +
        ' rootStripHits=' + turboStats.rootStripHits +
        ' rootPlaces=' + turboStats.rootPlacesRemoved +
        ' avatarCacheHits=' + turboStats.avatarCacheHits +
        ' notifsMuted=' + turboStats.notifsMuted +
        ' editableTransferHits=' + turboStats.editableTransferHits +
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
    turboTimerFixCache.clear();
    turboTimerFixCacheBytes = 0;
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

function turboIsTimerFixCandidate(entry) {
    if (!TURBO_FIX_SWF_TIMERS || !turboZlib || !entry || !entry.rel) return false;
    const rel = entry.rel.toLowerCase();
    return rel.endsWith('.swf') && rel.indexOf('/swf/') >= 0 && rel.indexOf('/app/') < 0 && !turboIsVipDroneEntry(entry);
}

function turboIsRootStripCandidate(entry) {
    if (!turboIsTimerFixCandidate(entry)) return false;
    const rel = entry.rel.toLowerCase();
    return rel.indexOf('preloader') < 0 && rel.indexOf('promo') < 0;
}

function turboIsAvatarCacheCandidate(entry) {
    if ((!TURBO_FIX_SWF_TIMERS && !TURBO_HIDE_INFO_NOTIFS) || !turboZlib || !entry || !entry.rel) return false;
    const rel = entry.rel.toLowerCase();
    return rel.indexOf('/app/pnz-city_') >= 0 && rel.endsWith('.swf');
}

function turboInflateSwfBodyAsync(rawBuf, cb) {
    try {
        if (!turboZlib || !rawBuf || rawBuf.length < 16) {
            cb(null, 0);
            return;
        }
        const sig = rawBuf.toString('ascii', 0, 3);
        const ver = rawBuf[3];
        if (ver < 8 || (sig !== 'CWS' && sig !== 'FWS')) {
            cb(null, 0);
            return;
        }
        if (sig === 'CWS') {
            turboZlib.inflate(rawBuf.slice(8), (err, body) => {
                if (err || !body || body.length < 12) {
                    cb(null, 0);
                } else {
                    cb(body, ver);
                }
            });
            return;
        }
        const body = rawBuf.slice(8);
        cb(body.length >= 12 ? body : null, ver);
    } catch (_) {
        cb(null, 0);
    }
}

function turboReadU30(buf, p) {
    let r = 0;
    let s = 0;
    for (let i = 0; i < 5; i++) {
        if (p >= buf.length) return null;
        const b = buf[p++];
        r |= (b & 0x7f) << s;
        if (!(b & 0x80)) return [r >>> 0, p];
        s += 7;
    }
    return null;
}

function turboWriteU30(v) {
    const out = [];
    v >>>= 0;
    do {
        let b = v & 0x7f;
        v >>>= 7;
        if (v) b |= 0x80;
        out.push(b);
    } while (v);
    return Buffer.from(out);
}

function turboSkipAbcTraits(buf, p) {
    const cr = turboReadU30(buf, p);
    if (!cr) return -1;
    const cnt = cr[0];
    p = cr[1];
    for (let i = 0; i < cnt; i++) {
        const nr = turboReadU30(buf, p);
        if (!nr || nr[1] >= buf.length) return -1;
        p = nr[1];
        const k = buf[p++];
        const tk = k & 0x0f;
        if (tk === 0 || tk === 6) {
            let r = turboReadU30(buf, p); if (!r) return -1; p = r[1];
            r = turboReadU30(buf, p); if (!r) return -1; p = r[1];
            r = turboReadU30(buf, p); if (!r) return -1; p = r[1];
            if (r[0]) {
                if (p >= buf.length) return -1;
                p++;
            }
        } else if (tk >= 1 && tk <= 5) {
            let r = turboReadU30(buf, p); if (!r) return -1; p = r[1];
            r = turboReadU30(buf, p); if (!r) return -1; p = r[1];
        } else {
            return -1;
        }
        if (k & 0x40) {
            const mr = turboReadU30(buf, p);
            if (!mr) return -1;
            const mc = mr[0];
            p = mr[1];
            for (let j = 0; j < mc; j++) {
                const xr = turboReadU30(buf, p);
                if (!xr) return -1;
                p = xr[1];
            }
        }
    }
    return p;
}

function turboWalkAbcOps(code) {
    const ops = [];
    let i = 0;
    while (i < code.length) {
        const pos = i;
        const op = code[i++];
        let arg1 = 0;
        let arg2 = 0;
        let r;
        if (op === 0x24 || op === 0x65) {
            if (i + 1 > code.length) return null;
            arg1 = code[i++];
        } else if (op >= 0x0c && op <= 0x1a) {
            if (i + 3 > code.length) return null;
            i += 3;
        } else if (
            op === 0x04 || op === 0x05 || op === 0x06 || op === 0x08 ||
            op === 0x25 || op === 0x2c || op === 0x2d || op === 0x2e || op === 0x2f || op === 0x31 ||
            op === 0x40 || op === 0x41 || op === 0x42 || op === 0x49 ||
            op === 0x53 || op === 0x55 || op === 0x56 ||
            op === 0x58 || op === 0x59 || op === 0x5a || op === 0x5d || op === 0x5e || op === 0x5f ||
            op === 0x60 || op === 0x61 || op === 0x62 || op === 0x63 ||
            op === 0x66 || op === 0x68 || op === 0x6a || op === 0x6c || op === 0x6d || op === 0x6e || op === 0x6f ||
            op === 0x80 || op === 0x86 ||
            op === 0x92 || op === 0x94 ||
            op === 0xc2 || op === 0xc3 ||
            op === 0xf0 || op === 0xf1 || op === 0xf2
        ) {
            r = turboReadU30(code, i);
            if (!r) return null;
            arg1 = r[0];
            i = r[1];
        } else if (
            op === 0x32 ||
            op === 0x43 || op === 0x44 || op === 0x45 || op === 0x46 ||
            op === 0x4a || op === 0x4c || op === 0x4e || op === 0x4f
        ) {
            r = turboReadU30(code, i);
            if (!r) return null;
            arg1 = r[0];
            i = r[1];
            r = turboReadU30(code, i);
            if (!r) return null;
            arg2 = r[0];
            i = r[1];
        } else if (op === 0xef) {
            if (i + 1 > code.length) return null;
            i++;
            r = turboReadU30(code, i);
            if (!r) return null;
            i = r[1];
            if (i + 1 > code.length) return null;
            i++;
            r = turboReadU30(code, i);
            if (!r) return null;
            i = r[1];
        } else if (
            op === 0x01 || op === 0x02 || op === 0x03 || op === 0x07 || op === 0x09 ||
            op === 0x1c || op === 0x1d || op === 0x1e || op === 0x1f ||
            op === 0x20 || op === 0x21 || op === 0x23 ||
            op === 0x26 || op === 0x27 || op === 0x28 || op === 0x29 || op === 0x2a || op === 0x2b ||
            op === 0x30 || op === 0x47 || op === 0x48 || op === 0x57 || op === 0x64 ||
            (op >= 0x70 && op <= 0x78) ||
            op === 0x82 || op === 0x85 || op === 0x87 ||
            op === 0x90 || op === 0x91 || op === 0x93 || op === 0x95 || op === 0x96 || op === 0x97 ||
            (op >= 0xa0 && op <= 0xb4) ||
            op === 0xc0 || op === 0xc1 ||
            (op >= 0xd0 && op <= 0xd7)
        ) {
            // 0-operand opcode
        } else {
            return null;
        }
        ops.push({ pos: pos, end: i, op: op, arg1: arg1, arg2: arg2 });
    }
    return i === code.length ? ops : null;
}

function turboPatchAbcTimers(abc) {
    if (!abc || abc.length < 16) return null;
    if (abc.indexOf('setTimeout') < 0 && abc.indexOf('setInterval') < 0) return null;
    let p = 4; // minor, major
    let r;

    // int pool
    r = turboReadU30(abc, p); if (!r) return null;
    const ic = r[0]; p = r[1];
    for (let i = 1; i < ic; i++) { r = turboReadU30(abc, p); if (!r) return null; p = r[1]; }
    // uint pool
    r = turboReadU30(abc, p); if (!r) return null;
    const uc = r[0]; p = r[1];
    for (let i = 1; i < uc; i++) { r = turboReadU30(abc, p); if (!r) return null; p = r[1]; }
    // double pool
    r = turboReadU30(abc, p); if (!r) return null;
    const dc = r[0]; p = r[1];
    if (dc > 1) {
        p += (dc - 1) * 8;
        if (p > abc.length) return null;
    }

    // string pool
    const strCountPos = p;
    r = turboReadU30(abc, p); if (!r) return null;
    const sc = r[0]; p = r[1];
    const strStart = p;
    const strs = [''];
    let stageStrIdx = -1;
    for (let i = 1; i < sc; i++) {
        r = turboReadU30(abc, p); if (!r) return null;
        const sl = r[0]; p = r[1];
        if (p + sl > abc.length) return null;
        const s = abc.toString('utf8', p, p + sl);
        strs.push(s);
        if (s === 'stage' && stageStrIdx < 0) stageStrIdx = i;
        p += sl;
    }
    const strEnd = p;

    // namespace pool
    r = turboReadU30(abc, p); if (!r) return null;
    const nsc = r[0]; p = r[1];
    const nss = [null];
    let pubEmptyNs = -1;
    for (let i = 1; i < nsc; i++) {
        if (p >= abc.length) return null;
        const k = abc[p++];
        r = turboReadU30(abc, p); if (!r) return null;
        const nm = r[0]; p = r[1];
        const nsName = strs[nm] || '';
        nss.push([k, nsName]);
        if (k === 0x16 && nsName === '' && pubEmptyNs < 0) pubEmptyNs = i;
    }
    if (pubEmptyNs < 0) return null;

    // ns_set pool
    r = turboReadU30(abc, p); if (!r) return null;
    const nssc = r[0]; p = r[1];
    for (let i = 1; i < nssc; i++) {
        r = turboReadU30(abc, p); if (!r) return null;
        const c2 = r[0]; p = r[1];
        for (let j = 0; j < c2; j++) { r = turboReadU30(abc, p); if (!r) return null; p = r[1]; }
    }

    // multiname pool
    const mnCountPos = p;
    r = turboReadU30(abc, p); if (!r) return null;
    const mnc = r[0]; p = r[1];
    const mnStart = p;
    const stMns = new Set();
    let stageMnIdx = -1;
    for (let i = 1; i < mnc; i++) {
        if (p >= abc.length) return null;
        const k = abc[p++];
        if (k === 7 || k === 13) {
            r = turboReadU30(abc, p); if (!r) return null;
            const ns = r[0]; p = r[1];
            r = turboReadU30(abc, p); if (!r) return null;
            const nm = r[0]; p = r[1];
            const nsName = (nss[ns] && nss[ns][1]) || '';
            const strName = strs[nm] || '';
            if (k === 7 && ns === pubEmptyNs && strName === 'stage' && stageMnIdx < 0) stageMnIdx = i;
            if ((strName === 'setTimeout' || strName === 'setInterval') && (nsName === 'flash.utils' || nsName === '')) {
                stMns.add(i);
            }
        } else if (k === 15 || k === 16 || k === 27 || k === 28) {
            r = turboReadU30(abc, p); if (!r) return null; p = r[1];
        } else if (k === 17 || k === 18) {
            // no extra bytes
        } else if (k === 9 || k === 14) {
            r = turboReadU30(abc, p); if (!r) return null;
            const nm = r[0]; p = r[1];
            r = turboReadU30(abc, p); if (!r) return null; p = r[1];
            const strName = strs[nm] || '';
            if (strName === 'setTimeout' || strName === 'setInterval') stMns.add(i);
        } else if (k === 29) {
            r = turboReadU30(abc, p); if (!r) return null; p = r[1];
            r = turboReadU30(abc, p); if (!r) return null;
            const cnt = r[0]; p = r[1];
            for (let j = 0; j < cnt; j++) { r = turboReadU30(abc, p); if (!r) return null; p = r[1]; }
        } else {
            return null;
        }
    }
    const mnEnd = p;
    if (stMns.size === 0) return null;

    // method_info
    r = turboReadU30(abc, p); if (!r) return null;
    const mc = r[0]; p = r[1];
    for (let i = 0; i < mc; i++) {
        r = turboReadU30(abc, p); if (!r) return null;
        const pc = r[0]; p = r[1];
        r = turboReadU30(abc, p); if (!r) return null; p = r[1];
        for (let j = 0; j < pc; j++) { r = turboReadU30(abc, p); if (!r) return null; p = r[1]; }
        r = turboReadU30(abc, p); if (!r) return null; p = r[1];
        if (p >= abc.length) return null;
        const fl = abc[p++];
        if (fl & 0x08) {
            r = turboReadU30(abc, p); if (!r) return null;
            const oc = r[0]; p = r[1];
            for (let j = 0; j < oc; j++) {
                r = turboReadU30(abc, p); if (!r) return null; p = r[1];
                if (p >= abc.length) return null;
                p++;
            }
        }
        if (fl & 0x80) {
            for (let j = 0; j < pc; j++) { r = turboReadU30(abc, p); if (!r) return null; p = r[1]; }
        }
    }

    // metadata
    r = turboReadU30(abc, p); if (!r) return null;
    const mdc = r[0]; p = r[1];
    for (let i = 0; i < mdc; i++) {
        r = turboReadU30(abc, p); if (!r) return null; p = r[1];
        r = turboReadU30(abc, p); if (!r) return null;
        const ic2 = r[0]; p = r[1];
        for (let j = 0; j < ic2 * 2; j++) { r = turboReadU30(abc, p); if (!r) return null; p = r[1]; }
    }

    // instances & classes
    r = turboReadU30(abc, p); if (!r) return null;
    const cc = r[0]; p = r[1];
    for (let i = 0; i < cc; i++) {
        r = turboReadU30(abc, p); if (!r) return null; p = r[1];
        r = turboReadU30(abc, p); if (!r) return null; p = r[1];
        if (p >= abc.length) return null;
        const fl = abc[p++];
        if (fl & 0x08) { r = turboReadU30(abc, p); if (!r) return null; p = r[1]; }
        r = turboReadU30(abc, p); if (!r) return null;
        const ifc = r[0]; p = r[1];
        for (let j = 0; j < ifc; j++) { r = turboReadU30(abc, p); if (!r) return null; p = r[1]; }
        r = turboReadU30(abc, p); if (!r) return null; p = r[1];
        p = turboSkipAbcTraits(abc, p);
        if (p < 0) return null;
    }
    for (let i = 0; i < cc; i++) {
        r = turboReadU30(abc, p); if (!r) return null; p = r[1];
        p = turboSkipAbcTraits(abc, p);
        if (p < 0) return null;
    }

    // scripts
    r = turboReadU30(abc, p); if (!r) return null;
    const scc = r[0]; p = r[1];
    for (let i = 0; i < scc; i++) {
        r = turboReadU30(abc, p); if (!r) return null; p = r[1];
        p = turboSkipAbcTraits(abc, p);
        if (p < 0) return null;
    }

    // method_bodies
    r = turboReadU30(abc, p); if (!r) return null;
    const mbc = r[0]; p = r[1];
    const bodies = [];
    for (let i = 0; i < mbc; i++) {
        r = turboReadU30(abc, p); if (!r) return null;
        const mi = r[0]; p = r[1];
        r = turboReadU30(abc, p); if (!r) return null;
        const ms = r[0]; p = r[1];
        r = turboReadU30(abc, p); if (!r) return null; p = r[1]; // local_count
        r = turboReadU30(abc, p); if (!r) return null; p = r[1]; // init_scope_depth
        r = turboReadU30(abc, p); if (!r) return null; p = r[1]; // max_scope_depth
        const clenPos = p;
        r = turboReadU30(abc, p); if (!r) return null;
        const clen = r[0]; p = r[1];
        const codeStart = p;
        const codeEnd = p + clen;
        if (codeEnd > abc.length) return null;
        p = codeEnd;
        r = turboReadU30(abc, p); if (!r) return null;
        const ec = r[0]; p = r[1];
        for (let j = 0; j < ec; j++) {
            for (let k = 0; k < 5; k++) { r = turboReadU30(abc, p); if (!r) return null; p = r[1]; }
        }
        p = turboSkipAbcTraits(abc, p);
        if (p < 0) return null;
        bodies.push({ mi: mi, ms: ms, clenPos: clenPos, codeStart: codeStart, codeEnd: codeEnd, ec: ec });
    }

    // Pass 1: find setTimeout/setInterval closures and unconditional duplicate fork-bombs.
    const closureTargets = new Set();
    const forkBombs = new Map();
    for (let bi = 0; bi < bodies.length; bi++) {
        const b = bodies[bi];
        if (b.ec > 0) continue;
        const ops = turboWalkAbcOps(abc.slice(b.codeStart, b.codeEnd));
        if (!ops) continue;
        const stFindIdx = [];
        const stCallIdx = [];
        const fnsInMethod = [];
        let hasBranch = false;
        for (let k = 0; k < ops.length; k++) {
            const o = ops[k];
            if (o.op >= 0x0c && o.op <= 0x1a) hasBranch = true;
            if (o.op === 0x40) fnsInMethod.push(o.arg1);
            if (o.op === 0x5d && stMns.has(o.arg1)) stFindIdx.push(k);
            if ((o.op === 0x4f || o.op === 0x46) && stMns.has(o.arg1)) stCallIdx.push(k);
        }
        if (stCallIdx.length > 0) {
            for (let f = 0; f < fnsInMethod.length; f++) {
                closureTargets.add(fnsInMethod[f]);
            }
            if (!hasBranch && stCallIdx.length >= 2 && stFindIdx.length === stCallIdx.length) {
                const ranges = [];
                for (let j = 1; j < stCallIdx.length; j++) {
                    const fs = stFindIdx[j];
                    const cs = stCallIdx[j];
                    if (fs <= stCallIdx[j - 1] || cs <= fs) continue;
                    if (ops[cs].op !== 0x4f || ops[cs].arg2 !== 2) continue;
                    let hasSideEffectWrite = false;
                    for (let m = fs; m <= cs; m++) {
                        const mop = ops[m].op;
                        if (mop === 0x61 || mop === 0x68 || mop === 0x63 || (mop >= 0xd4 && mop <= 0xd7)) {
                            hasSideEffectWrite = true;
                            break;
                        }
                    }
                    if (!hasSideEffectWrite) {
                        ranges.push([ops[fs].pos, ops[cs].end]);
                    }
                }
                if (ranges.length > 0) {
                    forkBombs.set(bi, ranges);
                }
            }
        }
    }

    // Pass 2: select unguarded closures to prepend `getlex :stage; iftrue +1; returnvoid`.
    const bodyPatch = new Map();
    let closuresFixed = 0;
    let forksFixed = 0;
    for (let bi = 0; bi < bodies.length; bi++) {
        const b = bodies[bi];
        if (!closureTargets.has(b.mi) || b.ec > 0 || b.ms < 1) continue;
        const ops = turboWalkAbcOps(abc.slice(b.codeStart, b.codeEnd));
        if (!ops) continue;
        // Idempotency check: skip if already guarded by our exact sequence.
        if (
            stageMnIdx >= 0 &&
            ops.length >= 3 &&
            ops[0].op === 0x60 && ops[0].arg1 === stageMnIdx &&
            ops[1].op === 0x11 &&
            ops[2].op === 0x47
        ) {
            continue;
        }
        let hasBranch = false;
        for (let k = 0; k < ops.length; k++) {
            if (ops[k].op >= 0x0c && ops[k].op <= 0x1a) {
                hasBranch = true;
                break;
            }
        }
        if (hasBranch) continue;
        bodyPatch.set(bi, 'guard');
        closuresFixed += 1;
    }

    forkBombs.forEach((ranges, bi) => {
        if (!bodyPatch.has(bi)) {
            bodyPatch.set(bi, ranges);
            forksFixed += ranges.length;
        }
    });

    if (closuresFixed === 0 && forksFixed === 0) return null;

    const needAddStr = stageStrIdx < 0 && closuresFixed > 0;
    const needAddMn = stageMnIdx < 0 && closuresFixed > 0;
    const finalStrIdx = needAddStr ? (sc === 0 ? 1 : sc) : stageStrIdx;
    const finalMnIdx = needAddMn ? (mnc === 0 ? 1 : mnc) : stageMnIdx;
    const guardBytes = Buffer.concat([
        Buffer.from([0x60]),
        turboWriteU30(finalMnIdx),
        Buffer.from([0x11, 0x01, 0x00, 0x00, 0x47])
    ]);

    const parts = [];
    parts.push(abc.slice(0, strCountPos));
    if (needAddStr) {
        parts.push(turboWriteU30(finalStrIdx + 1));
        parts.push(abc.slice(strStart, strEnd));
        parts.push(Buffer.from([5, 0x73, 0x74, 0x61, 0x67, 0x65]));
    } else {
        parts.push(abc.slice(strCountPos, strEnd));
    }
    parts.push(abc.slice(strEnd, mnCountPos));
    if (needAddMn) {
        parts.push(turboWriteU30(finalMnIdx + 1));
        parts.push(abc.slice(mnStart, mnEnd));
        parts.push(Buffer.from([0x07]), turboWriteU30(pubEmptyNs), turboWriteU30(finalStrIdx));
    } else {
        parts.push(abc.slice(mnCountPos, mnEnd));
    }

    let cur = mnEnd;
    for (let bi = 0; bi < bodies.length; bi++) {
        const act = bodyPatch.get(bi);
        if (!act) continue;
        const b = bodies[bi];
        if (act === 'guard') {
            parts.push(abc.slice(cur, b.clenPos));
            const origCode = abc.slice(b.codeStart, b.codeEnd);
            parts.push(turboWriteU30(guardBytes.length + origCode.length));
            parts.push(guardBytes, origCode);
            cur = b.codeEnd;
        } else {
            for (let ri = 0; ri < act.length; ri++) {
                const start = b.codeStart + act[ri][0];
                const end = b.codeStart + act[ri][1];
                parts.push(abc.slice(cur, start));
                parts.push(Buffer.alloc(end - start, 0x02)); // nop
                cur = end;
            }
        }
    }
    parts.push(abc.slice(cur));
    return { buf: Buffer.concat(parts), closuresFixed: closuresFixed, forksFixed: forksFixed };
}

function turboFixSwfTimersFromBody(body, ver, canStripRoot) {
    try {
        if (!body || body.length < 12) return null;
        const hasTimerStrings = body.indexOf('setTimeout') >= 0 || body.indexOf('setInterval') >= 0;
        if (!hasTimerStrings && !canStripRoot) return null;
        const nbits = body[0] >> 3;
        const hdrEnd = ((5 + 4 * nbits + 7) >> 3) + 4;
        if (hdrEnd > body.length) return null;

        let doStripRoot = false;
        let showFrameCount = 0;
        if (canStripRoot) {
            let scanPos = hdrEnd;
            let rootDisplayTags = 0;
            let hasDocClass = false;
            let hasExportedSym = false;
            let hasRootScript = false;
            while (scanPos + 2 <= body.length) {
                const th = body.readUInt16LE(scanPos);
                scanPos += 2;
                const tc = th >> 6;
                let tl = th & 0x3f;
                if (tl === 0x3f) {
                    if (scanPos + 4 > body.length) return null;
                    tl = body.readUInt32LE(scanPos);
                    scanPos += 4;
                }
                if (scanPos + tl > body.length) return null;
                const tagBodyStart = scanPos;
                scanPos += tl;
                if (tc === 0) break;
                if (tc === 1) {
                    showFrameCount += 1;
                } else if (tc === 4 || tc === 5 || tc === 26 || tc === 28 || tc === 70) {
                    rootDisplayTags += 1;
                } else if (tc === 12 || tc === 59) {
                    hasRootScript = true;
                } else if (tc === 82 && tl > 5) {
                    const mt = body.indexOf('MainTimeline', tagBodyStart);
                    if (mt >= 0 && mt < tagBodyStart + tl) {
                        hasRootScript = true;
                    }
                } else if (tc === 76 && tl >= 2) {
                    const cnt = body.readUInt16LE(tagBodyStart);
                    let sp = tagBodyStart + 2;
                    for (let i = 0; i < cnt && sp + 2 < tagBodyStart + tl; i++) {
                        const cid = body.readUInt16LE(sp);
                        sp += 2;
                        const nul = body.indexOf(0, sp);
                        if (nul < 0 || nul >= tagBodyStart + tl) break;
                        if (cid === 0) hasDocClass = true;
                        else hasExportedSym = true;
                        sp = nul + 1;
                    }
                }
            }
            doStripRoot = !!(rootDisplayTags > 0 && hasExportedSym && !hasDocClass && !hasRootScript);
            if (!doStripRoot && !hasTimerStrings) return null;
        }

        const hdrBuf = Buffer.from(body.slice(0, hdrEnd));
        if (doStripRoot) {
            hdrBuf.writeUInt16LE(1, hdrEnd - 2);
        }
        let pos = hdrEnd;
        let totalClosures = 0;
        let totalForks = 0;
        let rootPlacesRemoved = 0;
        let rootFramesCollapsed = 0;
        let seenShowFrames = 0;
        const outParts = [hdrBuf];

        while (pos + 2 <= body.length) {
            const tagStart = pos;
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
            const tb = body.slice(pos, pos + tl);
            pos += tl;

            if (doStripRoot && (tc === 4 || tc === 5 || tc === 26 || tc === 28 || tc === 70)) {
                rootPlacesRemoved += 1;
                continue;
            }
            if (doStripRoot && tc === 1) {
                seenShowFrames += 1;
                if (seenShowFrames < showFrameCount) {
                    rootFramesCollapsed += 1;
                    continue;
                }
            }
            if (hasTimerStrings && tc === 82 && tl > 5) {
                const nul = tb.indexOf(0, 4);
                if (nul > 0 && nul + 1 < tb.length) {
                    const abc = tb.slice(nul + 1);
                    const res = turboPatchAbcTimers(abc);
                    if (res) {
                        const newPayload = Buffer.concat([tb.slice(0, nul + 1), res.buf]);
                        const enc = turboEncodeSwfTag(82, newPayload);
                        outParts.push(enc[0], enc[1]);
                        totalClosures += res.closuresFixed;
                        totalForks += res.forksFixed;
                        continue;
                    }
                }
            }
            outParts.push(body.slice(tagStart, pos));
            if (tc === 0) break;
        }
        if (totalClosures === 0 && totalForks === 0 && rootPlacesRemoved === 0 && rootFramesCollapsed === 0) {
            return null;
        }

        const newBody = Buffer.concat(outParts);
        const swfHdr = Buffer.allocUnsafe(8);
        swfHdr.write('FWS', 0, 'ascii');
        swfHdr[3] = ver;
        swfHdr.writeUInt32LE(newBody.length + 8, 4);
        return {
            buf: Buffer.concat([swfHdr, newBody]),
            closures: totalClosures,
            forks: totalForks,
            rootPlaces: rootPlacesRemoved,
            rootFramesCollapsed: rootFramesCollapsed
        };
    } catch (_) {
        return null;
    }
}

function turboFixSwfTimers(rawBuf, canStripRoot) {
    try {
        if (!turboZlib || !rawBuf || rawBuf.length < 16) return null;
        const sig = rawBuf.toString('ascii', 0, 3);
        const ver = rawBuf[3];
        if (ver < 8 || (sig !== 'CWS' && sig !== 'FWS')) return null;
        const body = sig === 'CWS' ? turboZlib.inflateSync(rawBuf.slice(8)) : rawBuf.slice(8);
        return turboFixSwfTimersFromBody(body, ver, canStripRoot);
    } catch (_) {
        return null;
    }
}

function turboFixSwfTimersAsync(rawBuf, canStripRoot, cb) {
    turboInflateSwfBodyAsync(rawBuf, (body, ver) => {
        cb(body ? turboFixSwfTimersFromBody(body, ver, canStripRoot) : null);
    });
}

function turboPatchAbcAvatarCache(abc, limit) {
    if (!abc || abc.length < 16) return null;
    if (abc.indexOf('removeSkeleton') < 0) return null;
    let p = 4;
    let r;

    // int pool
    r = turboReadU30(abc, p); if (!r) return null;
    const ic = r[0]; p = r[1];
    const ints = [0];
    for (let i = 1; i < ic; i++) {
        r = turboReadU30(abc, p); if (!r) return null;
        ints.push(r[0]);
        p = r[1];
    }
    // uint pool
    r = turboReadU30(abc, p); if (!r) return null;
    const uc = r[0]; p = r[1];
    for (let i = 1; i < uc; i++) { r = turboReadU30(abc, p); if (!r) return null; p = r[1]; }
    // double pool
    r = turboReadU30(abc, p); if (!r) return null;
    const dc = r[0]; p = r[1];
    if (dc > 1) {
        p += (dc - 1) * 8;
        if (p > abc.length) return null;
    }

    // string pool
    r = turboReadU30(abc, p); if (!r) return null;
    const sc = r[0]; p = r[1];
    let remSkelStrIdx = -1;
    let intStrIdx = -1;
    let lengthStrIdx = -1;
    for (let i = 1; i < sc; i++) {
        r = turboReadU30(abc, p); if (!r) return null;
        const sl = r[0]; p = r[1];
        if (p + sl > abc.length) return null;
        const s = abc.toString('utf8', p, p + sl);
        if (s === 'removeSkeleton' && remSkelStrIdx < 0) remSkelStrIdx = i;
        else if (s === 'int' && intStrIdx < 0) intStrIdx = i;
        else if (s === 'length' && lengthStrIdx < 0) lengthStrIdx = i;
        p += sl;
    }
    if (remSkelStrIdx < 0 || lengthStrIdx < 0) return null;

    // namespace pool
    r = turboReadU30(abc, p); if (!r) return null;
    const nsc = r[0]; p = r[1];
    for (let i = 1; i < nsc; i++) {
        if (p >= abc.length) return null;
        p++;
        r = turboReadU30(abc, p); if (!r) return null; p = r[1];
    }

    // ns_set pool
    r = turboReadU30(abc, p); if (!r) return null;
    const nssc = r[0]; p = r[1];
    for (let i = 1; i < nssc; i++) {
        r = turboReadU30(abc, p); if (!r) return null;
        const c2 = r[0]; p = r[1];
        for (let j = 0; j < c2; j++) { r = turboReadU30(abc, p); if (!r) return null; p = r[1]; }
    }

    // multiname pool
    r = turboReadU30(abc, p); if (!r) return null;
    const mnc = r[0]; p = r[1];
    const mnNameIdx = new Int32Array(mnc);
    for (let i = 1; i < mnc; i++) {
        if (p >= abc.length) return null;
        const k = abc[p++];
        if (k === 7 || k === 13) {
            r = turboReadU30(abc, p); if (!r) return null; p = r[1];
            r = turboReadU30(abc, p); if (!r) return null;
            mnNameIdx[i] = r[0];
            p = r[1];
        } else if (k === 15 || k === 16) {
            r = turboReadU30(abc, p); if (!r) return null;
            mnNameIdx[i] = r[0];
            p = r[1];
        } else if (k === 27 || k === 28) {
            r = turboReadU30(abc, p); if (!r) return null; p = r[1];
        } else if (k === 17 || k === 18) {
            // no extra bytes
        } else if (k === 9 || k === 14) {
            r = turboReadU30(abc, p); if (!r) return null;
            mnNameIdx[i] = r[0];
            p = r[1];
            r = turboReadU30(abc, p); if (!r) return null; p = r[1];
        } else if (k === 29) {
            r = turboReadU30(abc, p); if (!r) return null; p = r[1];
            r = turboReadU30(abc, p); if (!r) return null;
            const cnt = r[0]; p = r[1];
            for (let j = 0; j < cnt; j++) { r = turboReadU30(abc, p); if (!r) return null; p = r[1]; }
        } else {
            return null;
        }
    }

    // method_info
    r = turboReadU30(abc, p); if (!r) return null;
    const mc = r[0]; p = r[1];
    for (let i = 0; i < mc; i++) {
        r = turboReadU30(abc, p); if (!r) return null;
        const pc = r[0]; p = r[1];
        r = turboReadU30(abc, p); if (!r) return null; p = r[1];
        for (let j = 0; j < pc; j++) { r = turboReadU30(abc, p); if (!r) return null; p = r[1]; }
        r = turboReadU30(abc, p); if (!r) return null; p = r[1];
        if (p >= abc.length) return null;
        const fl = abc[p++];
        if (fl & 0x08) {
            r = turboReadU30(abc, p); if (!r) return null;
            const oc = r[0]; p = r[1];
            for (let j = 0; j < oc; j++) {
                r = turboReadU30(abc, p); if (!r) return null; p = r[1];
                if (p >= abc.length) return null;
                p++;
            }
        }
        if (fl & 0x80) {
            for (let j = 0; j < pc; j++) { r = turboReadU30(abc, p); if (!r) return null; p = r[1]; }
        }
    }

    // metadata
    r = turboReadU30(abc, p); if (!r) return null;
    const mdc = r[0]; p = r[1];
    for (let i = 0; i < mdc; i++) {
        r = turboReadU30(abc, p); if (!r) return null; p = r[1];
        r = turboReadU30(abc, p); if (!r) return null;
        const ic2 = r[0]; p = r[1];
        for (let j = 0; j < ic2 * 2; j++) { r = turboReadU30(abc, p); if (!r) return null; p = r[1]; }
    }

    // instances
    r = turboReadU30(abc, p); if (!r) return null;
    const cc = r[0]; p = r[1];
    for (let i = 0; i < cc; i++) {
        r = turboReadU30(abc, p); if (!r) return null; p = r[1];
        r = turboReadU30(abc, p); if (!r) return null; p = r[1];
        if (p >= abc.length) return null;
        const fl = abc[p++];
        if (fl & 0x08) { r = turboReadU30(abc, p); if (!r) return null; p = r[1]; }
        r = turboReadU30(abc, p); if (!r) return null;
        const ic2 = r[0]; p = r[1];
        for (let j = 0; j < ic2; j++) { r = turboReadU30(abc, p); if (!r) return null; p = r[1]; }
        r = turboReadU30(abc, p); if (!r) return null; p = r[1];
        p = turboSkipAbcTraits(abc, p); if (p < 0) return null;
    }

    // classes (static traits)
    let target = null;
    for (let i = 0; i < cc; i++) {
        r = turboReadU30(abc, p); if (!r) return null;
        const cinit = r[0]; p = r[1];
        r = turboReadU30(abc, p); if (!r) return null;
        const tc = r[0]; p = r[1];
        let hasRemoveSkeleton = false;
        const intConsts = [];
        const staticMethods = [];
        for (let t = 0; t < tc; t++) {
            r = turboReadU30(abc, p); if (!r) return null;
            const nameMn = r[0]; p = r[1];
            if (p >= abc.length) return null;
            const kb = abc[p++];
            const tk = kb & 0x0f;
            if (tk === 0 || tk === 6) {
                r = turboReadU30(abc, p); if (!r) return null; p = r[1];
                r = turboReadU30(abc, p); if (!r) return null;
                const typeMn = r[0]; p = r[1];
                r = turboReadU30(abc, p); if (!r) return null;
                const vindex = r[0]; p = r[1];
                let vkind = 0;
                if (vindex) {
                    if (p >= abc.length) return null;
                    vkind = abc[p++];
                }
                if (intStrIdx >= 0 && typeMn < mnNameIdx.length && mnNameIdx[typeMn] === intStrIdx) {
                    const val = (vkind === 3 && vindex < ints.length) ? ints[vindex] : -1;
                    intConsts.push({ mnIdx: nameMn, val: val });
                }
            } else if (tk >= 1 && tk <= 3) {
                r = turboReadU30(abc, p); if (!r) return null; p = r[1];
                r = turboReadU30(abc, p); if (!r) return null;
                const midx = r[0]; p = r[1];
                if (tk === 1) {
                    staticMethods.push(midx);
                    if (nameMn < mnNameIdx.length && mnNameIdx[nameMn] === remSkelStrIdx) {
                        hasRemoveSkeleton = true;
                    }
                }
            } else if (tk === 4 || tk === 5) {
                r = turboReadU30(abc, p); if (!r) return null; p = r[1];
                r = turboReadU30(abc, p); if (!r) return null; p = r[1];
            } else {
                return null;
            }
            if (kb & 0x40) {
                r = turboReadU30(abc, p); if (!r) return null;
                const mdc2 = r[0]; p = r[1];
                for (let j = 0; j < mdc2; j++) { r = turboReadU30(abc, p); if (!r) return null; p = r[1]; }
            }
        }
        if (hasRemoveSkeleton && intConsts.length >= 1 && staticMethods.length >= 3) {
            let chosen = null;
            for (let j = 0; j < intConsts.length; j++) {
                if (intConsts[j].val >= 20 && intConsts[j].val <= 1000) {
                    chosen = intConsts[j];
                    break;
                }
            }
            if (!chosen && intConsts.length === 1) chosen = intConsts[0];
            if (chosen) {
                target = {
                    cinit: cinit,
                    constMnIdx: chosen.mnIdx,
                    origLimit: chosen.val,
                    staticMethodSet: new Set(staticMethods)
                };
            }
        }
    }
    if (!target) return null;

    // scripts
    r = turboReadU30(abc, p); if (!r) return null;
    const scnt = r[0]; p = r[1];
    for (let i = 0; i < scnt; i++) {
        r = turboReadU30(abc, p); if (!r) return null; p = r[1];
        p = turboSkipAbcTraits(abc, p); if (p < 0) return null;
    }

    // method_bodies
    r = turboReadU30(abc, p); if (!r) return null;
    const bcnt = r[0]; p = r[1];
    const patches = [];
    let cinitPatched = false;
    let putPatched = false;
    let origLimit = target.origLimit > 0 ? target.origLimit : 100;

    for (let i = 0; i < bcnt; i++) {
        r = turboReadU30(abc, p); if (!r) return null;
        const midx = r[0]; p = r[1];
        for (let j = 0; j < 4; j++) { r = turboReadU30(abc, p); if (!r) return null; p = r[1]; }
        r = turboReadU30(abc, p); if (!r) return null;
        const clen = r[0]; p = r[1];
        const codeOff = p;
        p += clen;
        if (p > abc.length) return null;
        r = turboReadU30(abc, p); if (!r) return null;
        const ec = r[0]; p = r[1];
        for (let j = 0; j < ec * 5; j++) { r = turboReadU30(abc, p); if (!r) return null; p = r[1]; }
        p = turboSkipAbcTraits(abc, p); if (p < 0) return null;

        if (midx !== target.cinit && !target.staticMethodSet.has(midx)) continue;
        const code = abc.slice(codeOff, codeOff + clen);
        const ops = turboWalkAbcOps(code);
        if (!ops) continue;

        if (midx === target.cinit) {
            for (let k = 0; k <= ops.length - 3; k++) {
                if (
                    ops[k].op === 0x5e && ops[k].arg1 === target.constMnIdx &&
                    ops[k + 1].op === 0x24 && ops[k + 1].arg1 > limit &&
                    ops[k + 2].op === 0x68 && ops[k + 2].arg1 === target.constMnIdx
                ) {
                    origLimit = ops[k + 1].arg1;
                    patches.push({ absOff: codeOff + ops[k + 1].pos + 1, bytes: [limit] });
                    cinitPatched = true;
                }
            }
        }
        if (target.staticMethodSet.has(midx)) {
            for (let k = 0; k <= ops.length - 3; k++) {
                if (
                    ops[k].op === 0x66 && ops[k].arg1 < mnNameIdx.length && mnNameIdx[ops[k].arg1] === lengthStrIdx &&
                    ops[k + 1].op === 0x60 && ops[k + 1].arg1 === target.constMnIdx &&
                    (ops[k + 2].op === 0x0e || ops[k + 2].op === 0x16)
                ) {
                    const len = ops[k + 1].end - ops[k + 1].pos;
                    if (len >= 2) {
                        const rep = new Array(len);
                        rep[0] = 0x24;
                        rep[1] = limit;
                        for (let z = 2; z < len; z++) rep[z] = 0x02;
                        patches.push({ absOff: codeOff + ops[k + 1].pos, bytes: rep });
                        putPatched = true;
                    }
                }
            }
        }
    }

    if (!putPatched) return null;
    return { patches: patches, origLimit: origLimit, newLimit: limit, cinitPatched: cinitPatched };
}

const TURBO_NOTIF_CATEGORY_KEYS = {
    login: ['buddyOnlineTitle', 'buddyOnlineMessage'],
    gifts: ['makeGiftNotificationMessage', 'makeOfflineGiftNotificationMessage', 'takeGiftMessage'],
    shop: ['buyCompleteMessage', 'specialOfferBuyMessage'],
    pets: ['newPetCongratulations', 'removePetNotificationMessage'],
    rent: ['iceRinkRentNotificationTitle', 'iceRinkHockeyRentNotificationTitle', 'snowboardRaceRentNotificationTitle'],
    craft: ['craftFriendRequestCreated'],
    fireworks: ['fireworkManyRequestTitle'],
    moderation: [
        'abuseSendComplete',
        'eventComplainComplete',
        'complaintSendSuccess',
        'complaintSendFail',
        'createTicketComplete',
        'addTicketReplyComplete',
        'cancelTicketComplete',
        'mailLeaveMessageSuccess',
        'moderatorBanComplete',
        'moderatorBanRequestComplete',
        'moderatorMessageComplete',
        'Chat banned succesfully',
        'Chat unbanned succesfully'
    ],
    misc: [
        'weddingCancelledMessage',
        'senderBirthdayNotifyMessage',
        'senderWeddingBeachNotifyMessage',
        'chatDecorSaveModelMessage',
        'transferGameItemsDescription',
        'transferGameResourcesDescription',
        'mobileAdPublic',
        'mobileSaveAppearanceMessage',
        'fd16GiveTrophyMessage',
        'fd24GiveTrophyMessage',
        'fd25GiveTrophyMessage'
    ]
};

// Fingerprint constructed notification panel classes by stable UI/lang strings
// so categorization survives SWF obfuscation changes across game updates.
const TURBO_NOTIF_CLASS_STR_MAP = {
    'JackpotNotificationBg@ui': 'fortune_jackpot',
    'jackpotNotificationButtonText': 'fortune_jackpot',
    'cityEventNotification': 'events_created',
    'clanCreateEventNotification': 'events_created',
    'buyVipNotification': 'vip',
    'presentedVipNotification': 'vip',
    'vipNewLevelNotificationMessage': 'vip',
    'vipNotificationTitle': 'vip',
    'NewVipDroneNotification': 'vip',
    'ClanNotificationsCloseIcon': 'clan',
    'newRelationsNotification': 'social_status',
    'achievementNotification': 'social_status',
    'ReputationNotificationSign@ui': 'social_status',
    'joinTopUserRatingAvatarTitle': 'social_status',
    'joinClanChallengeTopAvatarMessage': 'social_status',
    'respectBattleNotificationTitle': 'social_status',
    'viewMailMessage': 'mail_gifts',
    'senderBirthdayMessage': 'mail_gifts',
    'senderBottleMessage': 'mail_gifts',
    'makeGiftRequestNotificationPanelTitle': 'mail_gifts',
    'takeGiftWithSenderMessage': 'mail_gifts',
    'resourcesPresentedFromMessage': 'mail_gifts',
    'transferItemFromMessage': 'mail_gifts',
    'transferCompleteNotificationTitle': 'mail_gifts',
    'inventoryItemReceived': 'mail_gifts',
    'NewWorkSession': 'activities',
    'iceRinkLabel': 'activities',
    'skiResortLocationTitle': 'activities',
    'MeerkatHeadAsset@canyon': 'activities',
    'cafeTipsNotificationTitle': 'activities',
    'printer3dNotificationTitle': 'activities',
    'mfTreeAddedNotificationTitle': 'activities',
    'warningCakeTitle': 'fun_pranks',
    'holyNotifyTitle': 'fun_pranks',
    'paintBombTitle': 'fun_pranks',
    'paintBombResultTitle': 'fun_pranks',
    'enchantPlayerNotificationTitle': 'fun_pranks',
    'useJokeHintMessage': 'fun_pranks',
    'receiveIceCreamNotificationTitle': 'fun_pranks',
    'lostTrophyNotificationTitle': 'fun_pranks',
    'petNeedsHelpNotify': 'pets',
    'cityPetTravelNotification': 'pets',
    'greetNotificationTitle': 'events_info',
    'fa25NewSecretTitle': 'events_info',
    'mobileSelfieDoneTitle': 'misc'
};

const TURBO_EVENTS_INFO_SUFFIXES = [
    'ShopItemNotification',
    'BoughtNotification',
    'BuyCandyNotification',
    'BuySeedNotification',
    'BuyItemNotification',
    'BuyBoosterNotification',
    'BuyFurnitureNotification',
    'ReceivedNotification',
    'GreetNotification',
    'DailyBonusReceivedNotification',
    'SecretFoundedNotification',
    'BreakingNotification',
    'GiveAwardNotification',
    'BarbecueNotification',
    'TreatCocktailNotification',
    'TreatNotification',
    'TreatPancakeNotification',
    'TreatBarbecueNotification',
    'DropPancakeNotification',
    'CoalCollectedNotification',
    'ParkGiftNotification',
    'BonusPiastresNotification',
    'CurseTargetNotification',
    'KillEliteMonsterNotification',
    'RecueFromCocktailNotification',
    'RescueNotification',
    'TrickAddedNotification',
    'FirReceivingNotification',
    'TinselNotification',
    'CelebrateNotification',
    'ScrollNotification',
    'ShootingNotification',
    'ReceiveBouquetNotification',
    'EpaulettesResultNotification',
    'FuelNotificationPanel',
    'TrickNotificationPanel',
    'GetCheatNotificationPanel',
    'ConjureNotificationPanel',
    'FD16NotificationPanel',
    'FD24NotificationPanel',
    'FD25NotificationPanel'
];

function turboMatchesEventInfoClass(name) {
    for (let i = 0; i < TURBO_EVENTS_INFO_SUFFIXES.length; i++) {
        if (name.endsWith(TURBO_EVENTS_INFO_SUFFIXES[i])) return true;
    }
    return false;
}

function turboBuildMuteNotifKeySet() {
    const keys = new Set();
    for (const cat of Object.keys(TURBO_NOTIF_CATEGORY_KEYS)) {
        if (TURBO_MUTE_NOTIFS.has(cat)) {
            const list = TURBO_NOTIF_CATEGORY_KEYS[cat];
            for (let i = 0; i < list.length; i++) keys.add(list[i]);
        }
    }
    return keys;
}

function turboPatchAbcHideInfoNotifs(abc) {
    if (!abc || abc.length < 32 || TURBO_MUTE_NOTIFS.size === 0) return null;
    if (abc.indexOf('buddyOnlineTitle') < 0 || abc.indexOf('buddyOnlineMessage') < 0) return null;
    const muteKeySet = turboBuildMuteNotifKeySet();
    const muteRequestSent = TURBO_MUTE_NOTIFS.has('request_sent');
    const muteFriendHelp = TURBO_MUTE_NOTIFS.has('friend_help');
    const muteInviteResult = TURBO_MUTE_NOTIFS.has('invite_result');
    const muteCraft = TURBO_MUTE_NOTIFS.has('craft');
    const muteFireworks = TURBO_MUTE_NOTIFS.has('fireworks');
    const muteEventsInfo = TURBO_MUTE_NOTIFS.has('events_info');
    const muteSnowballs = TURBO_MUTE_NOTIFS.has('snowballs');
    const muteRateLimit = TURBO_MUTE_NOTIFS.has('rate_limit');
    const wantClassFilter =
        muteCraft || muteFireworks || muteEventsInfo || muteSnowballs ||
        TURBO_MUTE_NOTIFS.has('fortune_jackpot') ||
        TURBO_MUTE_NOTIFS.has('events_created') ||
        TURBO_MUTE_NOTIFS.has('vip') ||
        TURBO_MUTE_NOTIFS.has('clan') ||
        TURBO_MUTE_NOTIFS.has('social_status') ||
        TURBO_MUTE_NOTIFS.has('mail_gifts') ||
        TURBO_MUTE_NOTIFS.has('activities') ||
        TURBO_MUTE_NOTIFS.has('fun_pranks') ||
        TURBO_MUTE_NOTIFS.has('pets') ||
        TURBO_MUTE_NOTIFS.has('misc');
    const wantQueueFilter = muteFriendHelp || muteInviteResult || wantClassFilter;
    if (muteKeySet.size === 0 && !muteRequestSent && !muteRateLimit && !wantQueueFilter) return null;
    try {
        let p = 4;
        let r;
        const u30 = () => {
            r = turboReadU30(abc, p);
            if (!r) throw new Error('eof');
            p = r[1];
            return r[0];
        };
        const nInt = u30();
        for (let i = 1; i < nInt; i++) u30();
        const nUint = u30();
        for (let i = 1; i < nUint; i++) u30();
        const nDbl = u30();
        if (nDbl > 1) p += (nDbl - 1) * 8;
        const nStr = u30();
        const strs = [''];
        const targetStrIds = new Set();
        const fpStrIdToCat = new Map();
        let strBuddyTitle = -1;
        let strBuddyMsg = -1;
        let strFriendHelp = -1;
        let strUserConfirm = -1;
        let strIconType = -1;
        let strCraftDone = -1;
        let strCraftCollect = -1;
        let strTooFreq = -1;
        for (let i = 1; i < nStr; i++) {
            const sl = u30();
            const s = abc.toString('utf8', p, p + sl);
            p += sl;
            strs.push(s);
            if (s === 'buddyOnlineTitle') strBuddyTitle = i;
            if (s === 'buddyOnlineMessage') strBuddyMsg = i;
            if (s === 'friendHelpRequestSendedMessage') strFriendHelp = i;
            if (s === 'userConfirm') strUserConfirm = i;
            if (s === 'iconType') strIconType = i;
            if (s === 'craftNotificationDone') strCraftDone = i;
            if (s === 'craftNotificationCollect') strCraftCollect = i;
            if (s === 'tooFrequentlyRequests') strTooFreq = i;
            if (muteKeySet.has(s)) targetStrIds.add(i);
            const fpCat = TURBO_NOTIF_CLASS_STR_MAP[s];
            if (fpCat && TURBO_MUTE_NOTIFS.has(fpCat)) fpStrIdToCat.set(i, fpCat);
        }
        if (strBuddyTitle < 0 || strBuddyMsg < 0) return null;
        const nNs = u30();
        for (let i = 1; i < nNs; i++) { p += 1; u30(); }
        const nNss = u30();
        for (let i = 1; i < nNss; i++) {
            const c = u30();
            for (let j = 0; j < c; j++) u30();
        }
        const mnNames = [''];
        const nMn = u30();
        for (let i = 1; i < nMn; i++) {
            const kind = abc[p++];
            let nmIdx = 0;
            if (kind === 7 || kind === 13) {
                u30(); nmIdx = u30();
            } else if (kind === 9 || kind === 14) {
                nmIdx = u30(); u30();
            } else if (kind === 15 || kind === 16) {
                nmIdx = u30();
            } else if (kind === 27 || kind === 28) {
                u30();
            } else if (kind === 29) {
                u30();
                const c = u30();
                for (let j = 0; j < c; j++) u30();
            }
            mnNames.push(nmIdx);
        }
        const userConfirmMns = new Set();
        for (let i = 1; i < mnNames.length; i++) {
            if (strUserConfirm >= 0 && mnNames[i] === strUserConfirm) userConfirmMns.add(i);
        }
        const nMeth = u30();
        for (let i = 0; i < nMeth; i++) {
            const pc = u30();
            u30();
            for (let j = 0; j < pc; j++) u30();
            u30();
            const fl = abc[p++];
            if (fl & 0x08) {
                const oc = u30();
                for (let j = 0; j < oc; j++) { u30(); p += 1; }
            }
            if (fl & 0x80) {
                for (let j = 0; j < pc; j++) u30();
            }
        }
        const nMd = u30();
        for (let i = 0; i < nMd; i++) {
            u30();
            const ic = u30();
            for (let j = 0; j < ic; j++) { u30(); u30(); }
        }
        const methodToClassName = new Map();
        const skipTraitsCapture = (ownerName) => {
            const tc = u30();
            for (let j = 0; j < tc; j++) {
                u30();
                const b = abc[p++];
                const tk = b & 0x0f;
                u30();
                const idx = u30();
                if (tk === 0 || tk === 6) {
                    const vi = u30();
                    if (vi !== 0) p += 1;
                } else if (ownerName && (tk === 1 || tk === 2 || tk === 3)) {
                    methodToClassName.set(idx, ownerName);
                }
                if (b & 0x40) {
                    const mc = u30();
                    for (let k = 0; k < mc; k++) u30();
                }
            }
        };
        const fireworkMns = new Set();
        const eventInfoMns = new Set();
        const snowballMns = new Set();
        for (let i = 1; i < mnNames.length; i++) {
            const nm = strs[mnNames[i]] || '';
            if (!nm) continue;
            if (nm === 'FireworkExplodeNotification') fireworkMns.add(i);
            else if (nm.endsWith('SnowballNotification')) snowballMns.add(i);
            else if (turboMatchesEventInfoClass(nm)) eventInfoMns.add(i);
        }
        const nCls = u30();
        for (let i = 0; i < nCls; i++) {
            const clsMnIdx = u30();
            u30();
            const fl = abc[p++];
            if (fl & 0x08) u30();
            const ic = u30();
            for (let j = 0; j < ic; j++) u30();
            const iinit = u30();
            const clsName = strs[mnNames[clsMnIdx]] || '';
            if (wantClassFilter && clsName) {
                methodToClassName.set(iinit, clsName);
                skipTraitsCapture(clsName);
            } else {
                p = turboSkipAbcTraits(abc, p);
                if (p < 0) return null;
            }
        }
        for (let i = 0; i < nCls; i++) {
            u30();
            p = turboSkipAbcTraits(abc, p);
            if (p < 0) return null;
        }
        const nScr = u30();
        for (let i = 0; i < nScr; i++) {
            u30();
            p = turboSkipAbcTraits(abc, p);
            if (p < 0) return null;
        }
        const nBody = u30();
        const candidates = [];
        const confirmCandidates = [];
        const friendHelpCandidates = [];
        const resultPanelCandidates = [];
        const queuePanelCandidates = [];
        const rateLimitCandidates = [];
        const craftPanelClassNames = new Set();
        const matchedClassNames = new Set();
        let notifyMn = -1;
        let addNotifMn = -1;
        const iconTypeMns = new Set();
        for (let i = 1; i < mnNames.length; i++) {
            if (strIconType >= 0 && mnNames[i] === strIconType) iconTypeMns.add(i);
        }
        for (let i = 0; i < nBody; i++) {
            const methIdx = u30();
            u30(); u30(); u30(); u30();
            const cl = u30();
            const codeStart = p;
            const code = abc.slice(codeStart, codeStart + cl);
            p += cl;
            const ec = u30();
            for (let j = 0; j < ec; j++) {
                u30(); u30(); u30(); u30(); u30();
            }
            p = turboSkipAbcTraits(abc, p);
            if (p < 0) return null;

            if (code.length < 3) continue;
            const hasCallVoid = code.indexOf(0x4f) >= 0;
            const hasPushStr = code.indexOf(0x2c) >= 0;
            const hasGetProp = code.indexOf(0x66) >= 0;
            const hasConstruct = code.indexOf(0x4a) >= 0;
            if (!hasCallVoid && !hasPushStr) continue;
            if (!hasPushStr && !hasGetProp && !hasConstruct) continue;
            const ops = turboWalkAbcOps(code);
            if (!ops) continue;

            if (notifyMn < 0 && hasPushStr && hasCallVoid && code.length <= 200) {
                let hasT = false;
                let hasM = false;
                for (let j = 0; j < ops.length; j++) {
                    if (ops[j].op === 0x2c) {
                        if (ops[j].arg1 === strBuddyTitle) hasT = true;
                        else if (ops[j].arg1 === strBuddyMsg) hasM = true;
                    }
                }
                if (hasT && hasM) {
                    for (let j = 0; j < ops.length; j++) {
                        if (ops[j].op === 0x4f && ops[j].arg2 === 2) {
                            notifyMn = ops[j].arg1;
                            break;
                        }
                    }
                }
            }

            let hasTargetStr = false;
            let hasFriendHelp = false;
            let hasUserConfirm = false;
            let hasIconType = false;
            let hasCraftDone = false;
            let hasCraftCollect = false;
            let hasTooFreq = false;
            let hasAnyEnqueue = false;
            for (let j = 0; j < ops.length; j++) {
                const o = ops[j];
                if (o.op === 0x2c) {
                    if (targetStrIds.has(o.arg1)) hasTargetStr = true;
                    if (strFriendHelp >= 0 && o.arg1 === strFriendHelp) hasFriendHelp = true;
                    if (strCraftDone >= 0 && o.arg1 === strCraftDone) hasCraftDone = true;
                    if (strCraftCollect >= 0 && o.arg1 === strCraftCollect) hasCraftCollect = true;
                    if (muteRateLimit && strTooFreq >= 0 && o.arg1 === strTooFreq) hasTooFreq = true;
                    if (wantClassFilter && fpStrIdToCat.has(o.arg1)) {
                        const cn = methodToClassName.get(methIdx);
                        if (cn) matchedClassNames.add(cn);
                    }
                } else if (o.op === 0x4f) {
                    if (o.arg2 === 3 && userConfirmMns.has(o.arg1)) hasUserConfirm = true;
                    if (o.arg2 === 1) hasAnyEnqueue = true;
                } else if (o.op === 0x66 && iconTypeMns.has(o.arg1)) {
                    hasIconType = true;
                }
            }
            if (hasTooFreq) {
                rateLimitCandidates.push({ codeStart: codeStart, ops: ops });
            }
            if (muteCraft && hasCraftDone && hasCraftCollect) {
                const cn = methodToClassName.get(methIdx);
                if (cn) craftPanelClassNames.add(cn);
            }
            if (hasTargetStr) {
                candidates.push({ codeStart: codeStart, ops: ops });
            }
            if (hasUserConfirm) {
                confirmCandidates.push({ codeStart: codeStart, ops: ops });
            }
            if (hasFriendHelp) {
                friendHelpCandidates.push({ codeStart: codeStart, ops: ops });
                if (addNotifMn < 0) {
                    for (let j = 0; j < ops.length; j++) {
                        if (ops[j].op === 0x2c && ops[j].arg1 === strFriendHelp) {
                            for (let k = j + 1; k < ops.length; k++) {
                                if (ops[k].op === 0x4f && ops[k].arg2 === 1) {
                                    addNotifMn = ops[k].arg1;
                                    break;
                                }
                            }
                            break;
                        }
                    }
                }
            }
            if (hasIconType && code.length <= 320) {
                resultPanelCandidates.push({ codeStart: codeStart, ops: ops });
            }
            if (wantClassFilter && hasAnyEnqueue && hasConstruct) {
                queuePanelCandidates.push({ codeStart: codeStart, ops: ops });
            }
        }
        if (notifyMn < 0) return null;

        const patches = [];
        const patchedOffs = new Set();
        const pushPopPatch = (codeStart, o, pops) => {
            const absOff = codeStart + o.pos;
            if (patchedOffs.has(absOff)) return;
            const len = o.end - o.pos;
            if (len < pops) return;
            const repl = new Array(len).fill(0x02);
            for (let k = 0; k < pops; k++) repl[k] = 0x29;
            patchedOffs.add(absOff);
            patches.push({ absOff: absOff, bytes: repl });
        };

        // 1) Info-only string-keyed calls to notifyMn(title, message)
        for (let i = 0; i < candidates.length; i++) {
            const c = candidates[i];
            const ops = c.ops;
            for (let j = 0; j < ops.length; j++) {
                const o = ops[j];
                if (o.op === 0x4f && o.arg1 === notifyMn && o.arg2 === 2) {
                    let matched = false;
                    const stopAt = Math.max(-1, j - 30);
                    for (let k = j - 1; k > stopAt; k--) {
                        const prev = ops[k];
                        if (prev.op === 0x4f || prev.op === 0x47 || prev.op === 0x48) break;
                        if (prev.op === 0x2c && targetStrIds.has(prev.arg1)) {
                            matched = true;
                            break;
                        }
                    }
                    if (matched) pushPopPatch(c.codeStart, o, 3);
                }
            }
        }

        // 2) "Request sent" popup inside confirm() (27+ action types: "...получит твой запрос через мгновение")
        if (muteRequestSent) {
            for (let i = 0; i < confirmCandidates.length; i++) {
                const c = confirmCandidates[i];
                const ops = c.ops;
                for (let j = 0; j < ops.length; j++) {
                    const o = ops[j];
                    if (o.op === 0x4f && o.arg1 === notifyMn && o.arg2 === 2) {
                        pushPopPatch(c.codeStart, o, 3);
                    }
                }
            }
        }

        // 3) friendHelpRequestSendedMessage direct enqueue calls
        if (addNotifMn >= 0) {
            if (muteFriendHelp) {
                for (let i = 0; i < friendHelpCandidates.length; i++) {
                    const c = friendHelpCandidates[i];
                    const ops = c.ops;
                    for (let j = 0; j < ops.length; j++) {
                        if (ops[j].op === 0x2c && ops[j].arg1 === strFriendHelp) {
                            for (let k = j + 1; k < ops.length; k++) {
                                if (ops[k].op === 0x4f && ops[k].arg1 === addNotifMn && ops[k].arg2 === 1) {
                                    pushPopPatch(c.codeStart, ops[k], 2);
                                    break;
                                }
                            }
                        }
                    }
                }
            }
            // 4) Custom result panel callback (e.g. NY27TeaInvitationResultPanel: "принял/приняла приглашение")
            if (muteInviteResult) {
                for (let i = 0; i < resultPanelCandidates.length; i++) {
                    const c = resultPanelCandidates[i];
                    const ops = c.ops;
                    for (let j = 1; j < ops.length - 1; j++) {
                        if (
                            ops[j - 1].op === 0x46 && ops[j - 1].arg2 === 3 &&
                            ops[j].op === 0x4f && ops[j].arg1 === addNotifMn && ops[j].arg2 === 1 &&
                            ops[j + 1].op === 0x47
                        ) {
                            pushPopPatch(c.codeStart, ops[j], 2);
                        }
                    }
                }
            }
            // 5) Constructed panel classes routed through addNotifMn (_-3kT).
            if (wantClassFilter) {
                const matchedClassMns = new Set();
                if (craftPanelClassNames.size > 0 || matchedClassNames.size > 0) {
                    for (let i = 1; i < mnNames.length; i++) {
                        const nm = strs[mnNames[i]] || '';
                        if ((muteCraft && craftPanelClassNames.has(nm)) || matchedClassNames.has(nm)) {
                            matchedClassMns.add(i);
                        }
                    }
                }
                for (let i = 0; i < queuePanelCandidates.length; i++) {
                    const c = queuePanelCandidates[i];
                    const ops = c.ops;
                    for (let j = 0; j < ops.length; j++) {
                        const o = ops[j];
                        if (o.op === 0x4f && o.arg1 === addNotifMn && o.arg2 === 1) {
                            const stopAt = Math.max(-1, j - 12);
                            for (let k = j - 1; k > stopAt; k--) {
                                if (ops[k].op === 0x4a) {
                                    const cm = ops[k].arg1;
                                    const match =
                                        matchedClassMns.has(cm) ||
                                        (muteFireworks && fireworkMns.has(cm)) ||
                                        (muteEventsInfo && eventInfoMns.has(cm)) ||
                                        (muteSnowballs && snowballMns.has(cm));
                                    if (match) pushPopPatch(c.codeStart, o, 2);
                                    break;
                                }
                            }
                        }
                    }
                }
            }
        }
        // 6) Global rate-limit popup: "tooFrequentlyRequests" (uses Alert._-A1h(title, msg), not notifyMn)
        if (muteRateLimit && strTooFreq >= 0) {
            for (let i = 0; i < rateLimitCandidates.length; i++) {
                const c = rateLimitCandidates[i];
                const ops = c.ops;
                for (let j = 0; j < ops.length; j++) {
                    if (ops[j].op === 0x2c && ops[j].arg1 === strTooFreq) {
                        const stopAt = Math.min(ops.length, j + 6);
                        for (let k = j + 1; k < stopAt; k++) {
                            if (ops[k].op === 0x4f && ops[k].arg2 === 2) {
                                pushPopPatch(c.codeStart, ops[k], 3);
                                break;
                            }
                            if (ops[k].op === 0x47 || ops[k].op === 0x48) break;
                        }
                    }
                }
            }
        }
        if (patches.length === 0) return null;
        return { patches: patches, mutedNotifs: patches.length };
    } catch (_) {
        return null;
    }
}

function turboPatchAbcEditableTransfer(abc) {
    if (!abc || abc.length < 32) return null;
    if (abc.indexOf('TransferResourceNumericStepperBg@ui') < 0) return null;
    try {
        let p = 4;
        let r;
        const u30Buf = (v) => Buffer.from(turboWriteU30(v));
        const u30 = () => {
            r = turboReadU30(abc, p);
            if (!r) throw new Error('eof');
            p = r[1];
            return r[0];
        };
        const skipTraits = () => {
            const tc = u30();
            const traits = [];
            for (let t = 0; t < tc; t++) {
                const nameIdx = u30();
                const kindByte = abc[p++];
                const kind = kindByte & 0x0f;
                if (kind === 0 || kind === 6) {
                    u30();
                    const typeIdx = u30();
                    const vidx = u30();
                    if (vidx !== 0) p += 1;
                    traits.push({ kind, nameIdx, typeIdx, val: 0 });
                } else if (kind === 1 || kind === 2 || kind === 3) {
                    u30();
                    const midx = u30();
                    traits.push({ kind, nameIdx, typeIdx: 0, val: midx });
                } else if (kind === 4 || kind === 5) {
                    u30();
                    const val = u30();
                    traits.push({ kind, nameIdx, typeIdx: 0, val });
                } else {
                    throw new Error('bad trait kind');
                }
                if ((kindByte >> 4) & 0x04) {
                    const mc = u30();
                    for (let m = 0; m < mc; m++) u30();
                }
            }
            return traits;
        };

        // Constant pool
        const nInt = u30();
        for (let i = 1; i < nInt; i++) u30();
        const nUint = u30();
        for (let i = 1; i < nUint; i++) u30();
        const nDbl = u30();
        if (nDbl > 1) p += (nDbl - 1) * 8;

        const nStr = u30();
        let strBg = -1;
        let strDigits = -1;
        let strEmpty = 0;
        for (let i = 1; i < nStr; i++) {
            const sl = u30();
            const s = abc.toString('utf8', p, p + sl);
            p += sl;
            if (s === 'TransferResourceNumericStepperBg@ui') strBg = i;
            else if (s === '0-9') strDigits = i;
            else if (s === '') strEmpty = i;
        }
        if (strBg < 0 || strDigits < 0) return null;

        const nNs = u30();
        const nsNames = [''];
        for (let i = 1; i < nNs; i++) {
            p += 1;
            const si = u30();
            // We only need public/package matching via multiname checks
            nsNames.push(si);
        }
        const nNss = u30();
        for (let i = 1; i < nNss; i++) {
            const c = u30();
            for (let j = 0; j < c; j++) u30();
        }

        // Re-read string table indices for multiname name resolution
        const strMap = new Map();
        {
            let sp = 4;
            const ru = () => {
                const rr = turboReadU30(abc, sp);
                if (!rr) throw new Error('eof');
                sp = rr[1];
                return rr[0];
            };
            const ni = ru(); for (let i = 1; i < ni; i++) ru();
            const nu = ru(); for (let i = 1; i < nu; i++) ru();
            const nd = ru(); if (nd > 1) sp += (nd - 1) * 8;
            const ns = ru();
            for (let i = 1; i < ns; i++) {
                const sl = ru();
                const s = abc.toString('utf8', sp, sp + sl);
                sp += sl;
                strMap.set(i, s);
            }
        }
        const nsStr = (nsIdx) => (nsIdx > 0 && nsIdx < nsNames.length ? (strMap.get(nsNames[nsIdx]) || '') : '');

        const mnFull = [''];
        const mnInfo = [{ kind: 0, ns: '', name: '' }];
        const nMn = u30();
        for (let i = 1; i < nMn; i++) {
            const kind = abc[p++];
            let ns = '';
            let nm = '';
            if (kind === 7 || kind === 13) {
                const nsi = u30();
                const nmi = u30();
                ns = nsStr(nsi);
                nm = strMap.get(nmi) || '';
            } else if (kind === 9 || kind === 14) {
                const nmi = u30();
                u30();
                nm = strMap.get(nmi) || '';
            } else if (kind === 15 || kind === 16) {
                const nmi = u30();
                nm = strMap.get(nmi) || '';
            } else if (kind === 17 || kind === 18) {
                nm = '*';
            } else if (kind === 27 || kind === 28) {
                u30();
                nm = '*';
            } else if (kind === 29) {
                u30();
                const pc = u30();
                for (let j = 0; j < pc; j++) u30();
            } else {
                throw new Error('bad mn kind');
            }
            mnInfo.push({ kind, ns, name: nm });
            mnFull.push(ns ? (ns + ':' + nm) : nm);
        }

        const findQName = (ns, nm) => {
            for (let i = 1; i < mnInfo.length; i++) {
                const m = mnInfo[i];
                if (m.kind === 7 && m.ns === ns && m.name === nm) return i;
            }
            return -1;
        };

        const mnTextField = findQName('flash.text', 'TextField');
        const mnTextFieldType = findQName('flash.text', 'TextFieldType');
        const mnINPUT = findQName('', 'INPUT');
        const mnTextFieldAutoSize = findQName('flash.text', 'TextFieldAutoSize');
        const mnNONE = findQName('', 'NONE');
        const mnEvent = findQName('flash.events', 'Event');
        const mnCHANGE = findQName('', 'CHANGE');
        const mnFocusEvent = findQName('flash.events', 'FocusEvent');
        const mnFOCUS_OUT = findQName('', 'FOCUS_OUT');
        const mnType = findQName('', 'type');
        const mnRestrict = findQName('', 'restrict');
        const mnMaxChars = findQName('', 'maxChars');
        const mnSelectable = findQName('', 'selectable');
        const mnMouseEnabled = findQName('', 'mouseEnabled');
        const mnMultiline = findQName('', 'multiline');
        const mnWordWrap = findQName('', 'wordWrap');
        const mnAutoSize = findQName('', 'autoSize');
        const mnWidth = findQName('', 'width');
        const mnHeight = findQName('', 'height');
        const mnAddEventListener = findQName('', 'addEventListener');
        const mnCurrentTarget = findQName('', 'currentTarget');
        const mnParent = findQName('', 'parent');
        const mnText = findQName('', 'text');
        const mnParseInt = findQName('', 'parseInt');
        const mnIsNaN = findQName('', 'isNaN');
        const mnMaxValue = findQName('', 'maxValue');
        const mnValue = findQName('', 'value');
        const mnVoid = findQName('', 'void');
        const mnObject = findQName('', 'Object');
        if (
            mnTextField < 0 || mnTextFieldType < 0 || mnINPUT < 0 ||
            mnTextFieldAutoSize < 0 || mnNONE < 0 || mnEvent < 0 || mnCHANGE < 0 ||
            mnFocusEvent < 0 || mnFOCUS_OUT < 0 || mnType < 0 || mnRestrict < 0 ||
            mnMaxChars < 0 || mnSelectable < 0 || mnMouseEnabled < 0 ||
            mnMultiline < 0 || mnWordWrap < 0 || mnAutoSize < 0 ||
            mnWidth < 0 || mnHeight < 0 || mnAddEventListener < 0 ||
            mnCurrentTarget < 0 || mnParent < 0 || mnText < 0 ||
            mnParseInt < 0 || mnIsNaN < 0 || mnMaxValue < 0 || mnValue < 0 ||
            mnVoid < 0 || mnObject < 0
        ) return null;

        // Methods section
        const methodsCountPos = p;
        const nMeth = u30();
        const methodsCountEnd = p;
        for (let i = 0; i < nMeth; i++) {
            const pc = u30();
            u30();
            for (let j = 0; j < pc; j++) u30();
            u30();
            const fl = abc[p++];
            if (fl & 0x08) {
                const oc = u30();
                for (let j = 0; j < oc; j++) { u30(); p += 1; }
            }
            if (fl & 0x80) {
                for (let j = 0; j < pc; j++) u30();
            }
        }
        const methodsEnd = p;

        // Metadata
        const nMeta = u30();
        for (let i = 0; i < nMeta; i++) {
            u30();
            const ic = u30();
            for (let j = 0; j < ic; j++) { u30(); u30(); }
        }

        // Instances
        const nCls = u30();
        const instances = [];
        for (let i = 0; i < nCls; i++) {
            const nameIdx = u30();
            const superIdx = u30();
            const fl = abc[p++];
            if (fl & 0x08) u30();
            const ifc = u30();
            for (let j = 0; j < ifc; j++) u30();
            u30();
            const traits = skipTraits();
            instances.push({ nameIdx, superIdx, traits });
        }

        // Classes
        for (let i = 0; i < nCls; i++) { u30(); skipTraits(); }

        // Scripts
        const nScr = u30();
        for (let i = 0; i < nScr; i++) { u30(); skipTraits(); }

        // Method bodies
        const bodiesCountPos = p;
        const nBodies = u30();
        const bodiesCountEnd = p;
        const bodies = new Map();
        for (let i = 0; i < nBodies; i++) {
            const bodyStart = p;
            const midx = u30();
            const maxStack = u30();
            const localCount = u30();
            const initScope = u30();
            const maxScope = u30();
            const codeLenPos = p;
            const codeLen = u30();
            const codeStart = p;
            p += codeLen;
            const codeEnd = p;
            const excCount = u30();
            for (let j = 0; j < excCount; j++) { u30(); u30(); u30(); u30(); u30(); }
            skipTraits();
            const bodyEnd = p;
            bodies.set(midx, {
                bodyStart, bodyEnd,
                maxStack, localCount, initScope, maxScope,
                codeLenPos, codeStart, codeEnd, excCount
            });
        }

        // Locate the class whose drawNumericStepperBg uses 'TransferResourceNumericStepperBg@ui'
        let targetInst = null;
        for (let i = 0; i < instances.length; i++) {
            const inst = instances[i];
            let hasDrawBg = false;
            let createLabelM = -1;
            for (let j = 0; j < inst.traits.length; j++) {
                const tr = inst.traits[j];
                if (tr.kind !== 1) continue;
                const tnm = mnInfo[tr.nameIdx] ? mnInfo[tr.nameIdx].name : '';
                if (tnm === 'createStepperLabel') {
                    createLabelM = tr.val;
                } else if (tnm === 'drawNumericStepperBg') {
                    const b = bodies.get(tr.val);
                    if (!b) continue;
                    // Scan for pushstring strBg
                    const needle = Buffer.concat([Buffer.from([0x2c]), u30Buf(strBg)]);
                    if (abc.slice(b.codeStart, b.codeEnd).indexOf(needle) >= 0) {
                        hasDrawBg = true;
                    }
                }
            }
            if (hasDrawBg && createLabelM >= 0) {
                targetInst = { inst, createLabelM };
                break;
            }
        }
        if (!targetInst) return null;

        // Find base class (superIdx) and read _value private multiname from `get value`
        const baseInst = instances.find((x) => x.nameIdx === targetInst.inst.superIdx);
        if (!baseInst) return null;
        let getValueM = -1;
        for (let j = 0; j < baseInst.traits.length; j++) {
            const tr = baseInst.traits[j];
            if (tr.kind === 2 && mnInfo[tr.nameIdx] && mnInfo[tr.nameIdx].name === 'value') {
                getValueM = tr.val;
                break;
            }
        }
        if (getValueM < 0) return null;
        const getValBody = bodies.get(getValueM);
        if (!getValBody) return null;
        // Pattern in `get value`: getlocal_0(d0) pushscope(30) getlocal_0(d0) getproperty(66) <_value> getproperty(66) <value> returnvalue(48)
        let mnValueObj = -1;
        {
            const code = abc.slice(getValBody.codeStart, getValBody.codeEnd);
            if (code.length >= 6 && code[0] === 0xd0 && code[1] === 0x30 && code[2] === 0xd0 && code[3] === 0x66) {
                const rr = turboReadU30(code, 4);
                if (rr) mnValueObj = rr[0];
            }
        }
        if (mnValueObj < 0) return null;

        const labelBody = bodies.get(targetInst.createLabelM);
        if (!labelBody || labelBody.excCount !== 0) return null;
        const origCode = abc.slice(labelBody.codeStart, labelBody.codeEnd);
        if (origCode.length < 2 || origCode[origCode.length - 1] !== 0x48 || origCode[origCode.length - 2] !== 0xd5) {
            // Expect `setlocal_1 (d5) ... returnvalue (48)`
            // Verify last two bytes: getlocal_1 (d1), returnvalue (48)
            if (origCode[origCode.length - 1] !== 0x48 || origCode[origCode.length - 2] !== 0xd1) {
                return null;
            }
        }
        if (origCode[origCode.length - 1] !== 0x48 || origCode[origCode.length - 2] !== 0xd1) {
            return null;
        }

        // Helper to emit AVM2 bytecode arrays
        const emit = () => {
            const parts = [];
            const b = (...xs) => parts.push(Buffer.from(xs));
            const u = (v) => parts.push(u30Buf(v));
            const opMn = (op, mn) => { b(op); u(mn); };
            const opMnU = (op, mn, argc) => { b(op); u(mn); u(argc); };
            const s24 = (val) => {
                const buf = Buffer.allocUnsafe(3);
                buf[0] = val & 0xff;
                buf[1] = (val >> 8) & 0xff;
                buf[2] = (val >> 16) & 0xff;
                parts.push(buf);
            };
            return { parts, b, u, opMn, opMnU, s24, build: () => Buffer.concat(parts) };
        };

        // New method indices appended at the end of methods[] (no index shifting!)
        const onChangeM = nMeth;
        const onFocusOutM = nMeth + 1;
        const baseClassMn = targetInst.inst.superIdx;
        const childInitScope = labelBody.initScope + 1;
        const childMaxScope = childInitScope + 1;

        const buildHandlerCode = (isFocusOut) => {
            const e = emit();
            // Prologue: getlocal_0, pushscope
            e.b(0xd0, 0x30);
            // var tf:TextField = e.currentTarget as TextField; if (!tf) return;
            e.b(0xd1); // getlocal_1 (e)
            e.opMn(0x66, mnCurrentTarget);
            e.opMn(0x86, mnTextField); // astype TextField
            e.opMn(0x80, mnTextField); // coerce TextField
            e.b(0xd6); // setlocal_2 (tf)
            e.b(0xd2, 0x20, 0x14); e.s24(1); // ifne +1
            e.b(0x47); // returnvoid
            // var st:Base = tf.parent as Base; if (!st) return;
            e.b(0xd2);
            e.opMn(0x66, mnParent);
            e.opMn(0x86, baseClassMn);
            e.opMn(0x80, baseClassMn);
            e.b(0xd7); // setlocal_3 (st)
            e.b(0xd3, 0x20, 0x14); e.s24(1); // ifne +1
            e.b(0x47); // returnvoid
            // var s:String = tf.text;
            e.b(0xd2);
            e.opMn(0x66, mnText);
            e.b(0x85); // coerce_s
            e.b(0x63, 4); // setlocal 4 (s)

            // If !isFocusOut and s == "": st._value.value = 0; return;
            let patchEmptyJmp = -1;
            let curLen = () => e.parts.reduce((a, x) => a + x.length, 0);
            if (!isFocusOut) {
                e.b(0x62, 4, 0x2c); e.u(strEmpty); // getlocal 4, pushstring ""
                e.b(0x14); // ifne
                patchEmptyJmp = curLen();
                e.s24(0);
                const emptyBodyStart = curLen();
                e.b(0xd3);
                e.opMn(0x66, mnValueObj);
                e.b(0x24, 0);
                e.opMn(0x61, mnValue);
                e.b(0x47); // returnvoid
                const emptyBodyEnd = curLen();
                const delta = emptyBodyEnd - emptyBodyStart;
                // Write delta into placeholder s24
                const pBuf = Buffer.allocUnsafe(3);
                pBuf[0] = delta & 0xff;
                pBuf[1] = (delta >> 8) & 0xff;
                pBuf[2] = (delta >> 16) & 0xff;
                let off = 0;
                for (let k = 0; k < e.parts.length; k++) {
                    if (off === patchEmptyJmp) {
                        e.parts[k] = pBuf;
                        break;
                    }
                    off += e.parts[k].length;
                }
            }

            // var d:Number = parseInt(s, 10);
            e.opMn(0x5d, mnParseInt);
            e.b(0x62, 4, 0x24, 10);
            e.opMnU(0x46, mnParseInt, 2);
            e.b(0x75); // convert_d
            e.b(0x63, 5); // setlocal 5 (d)

            // if (isNaN(d) || d < 0) d = 0;
            const e2 = emit();
            e2.b(0x24, 0, 0x75, 0x63, 5); // pushbyte 0, convert_d, setlocal 5
            const zeroBlock = e2.build();

            const e3 = emit();
            e3.b(0x62, 5, 0x73, 0x63, 6); // getlocal 5, convert_i, setlocal 6 (n)
            e3.b(0xd3); e3.opMn(0x66, mnMaxValue); e3.b(0x73, 0x63, 7); // m = st.maxValue
            const cmpTail = emit();
            if (isFocusOut) {
                // if (n > m) n = m; st.value = n; return;
                cmpTail.b(0x62, 6, 0x62, 7, 0x16); cmpTail.s24(4); // ifle +4 (skip getlocal 7; setlocal 6 = 4 bytes)
                cmpTail.b(0x62, 7, 0x63, 6);
                cmpTail.b(0xd3, 0x62, 6); cmpTail.opMn(0x61, mnValue);
                cmpTail.b(0x47);
            } else {
                // if (n > m) { st.value = m; return; } st._value.value = n; return;
                const setInner = emit();
                setInner.b(0xd3); setInner.opMn(0x66, mnValueObj); setInner.b(0x62, 6); setInner.opMn(0x61, mnValue); setInner.b(0x47);
                const setMax = emit();
                setMax.b(0xd3, 0x62, 7); setMax.opMn(0x61, mnValue); setMax.b(0x47);
                const setMaxBuf = setMax.build();
                cmpTail.b(0x62, 6, 0x62, 7, 0x16); cmpTail.s24(setMaxBuf.length); // ifle skip setMax
                cmpTail.parts.push(setMaxBuf);
                cmpTail.parts.push(setInner.build());
            }
            const afterZero = Buffer.concat([e3.build(), cmpTail.build()]);

            // isNaN(d) -> jump to zeroBlock
            const eJumpOverZero = emit();
            eJumpOverZero.b(0x10); eJumpOverZero.s24(zeroBlock.length); // jump over zeroBlock
            const jumpOverZeroBuf = eJumpOverZero.build();

            const eLtZero = emit();
            eLtZero.b(0x62, 5, 0x24, 0, 0x15); eLtZero.s24(jumpOverZeroBuf.length); // iflt -> zeroBlock
            const ltZeroBuf = eLtZero.build();

            e.opMn(0x5d, mnIsNaN);
            e.b(0x62, 5);
            e.opMnU(0x46, mnIsNaN, 1);
            e.b(0x11); e.s24(ltZeroBuf.length + jumpOverZeroBuf.length); // iftrue -> zeroBlock
            e.parts.push(ltZeroBuf);
            e.parts.push(jumpOverZeroBuf);
            e.parts.push(zeroBlock);
            e.parts.push(afterZero);
            return e.build();
        };

        const onChangeCode = buildHandlerCode(false);
        const onFocusOutCode = buildHandlerCode(true);

        // Build new createStepperLabel code: insert TextField setup right before `returnvalue` (last byte).
        const patchLabel = emit();
        // Stack has `tf` (local_1) on top right before returnvalue
        // Configure tf as single-line numeric input field positioned right of arrows (x=40..122)
        patchLabel.b(0xd1); patchLabel.opMn(0x60, mnTextFieldType); patchLabel.opMn(0x66, mnINPUT); patchLabel.opMn(0x61, mnType);
        patchLabel.b(0xd1, 0x2c); patchLabel.u(strDigits); patchLabel.opMn(0x61, mnRestrict);
        patchLabel.b(0xd1, 0x24, 9); patchLabel.opMn(0x61, mnMaxChars);
        patchLabel.b(0xd1, 0x26); patchLabel.opMn(0x61, mnSelectable);
        patchLabel.b(0xd1, 0x26); patchLabel.opMn(0x61, mnMouseEnabled);
        patchLabel.b(0xd1, 0x27); patchLabel.opMn(0x61, mnMultiline);
        patchLabel.b(0xd1, 0x27); patchLabel.opMn(0x61, mnWordWrap);
        patchLabel.b(0xd1); patchLabel.opMn(0x60, mnTextFieldAutoSize); patchLabel.opMn(0x66, mnNONE); patchLabel.opMn(0x61, mnAutoSize);
        patchLabel.b(0xd1, 0x24, 82); patchLabel.opMn(0x61, mnWidth);
        patchLabel.b(0xd1, 0x24, 28); patchLabel.opMn(0x61, mnHeight);
        // tf.addEventListener(Event.CHANGE, onChange);
        patchLabel.b(0xd1); patchLabel.opMn(0x60, mnEvent); patchLabel.opMn(0x66, mnCHANGE);
        patchLabel.b(0x40); patchLabel.u(onChangeM);
        patchLabel.opMnU(0x4f, mnAddEventListener, 2);
        // tf.addEventListener(FocusEvent.FOCUS_OUT, onFocusOut);
        patchLabel.b(0xd1); patchLabel.opMn(0x60, mnFocusEvent); patchLabel.opMn(0x66, mnFOCUS_OUT);
        patchLabel.b(0x40); patchLabel.u(onFocusOutM);
        patchLabel.opMnU(0x4f, mnAddEventListener, 2);
        const newLabelCode = Buffer.concat([origCode.slice(0, origCode.length - 1), patchLabel.build(), Buffer.from([0x48])]);

        // Helper to encode a method_info(e:Object):void with no name/flags
        const buildMethodInfo = () => Buffer.concat([
            u30Buf(1),
            u30Buf(mnVoid),
            u30Buf(mnObject),
            u30Buf(0),
            Buffer.from([0])
        ]);

        // Helper to encode a method_body
        const buildMethodBody = (midx, maxStack, localCount, initScope, maxScope, code) => Buffer.concat([
            u30Buf(midx),
            u30Buf(maxStack),
            u30Buf(localCount),
            u30Buf(initScope),
            u30Buf(maxScope),
            u30Buf(code.length),
            code,
            u30Buf(0), // exception_count
            u30Buf(0)  // trait_count
        ]);

        const newLabelBody = buildMethodBody(
            targetInst.createLabelM,
            Math.max(labelBody.maxStack, 4),
            Math.max(labelBody.localCount, 2),
            labelBody.initScope,
            Math.max(labelBody.maxScope, childInitScope),
            newLabelCode
        );
        const onChangeBody = buildMethodBody(onChangeM, 4, 8, childInitScope, childMaxScope, onChangeCode);
        const onFocusOutBody = buildMethodBody(onFocusOutM, 4, 8, childInitScope, childMaxScope, onFocusOutCode);

        // Rebuild ABC with:
        //  - method_count + 2 and 2 appended method_info entries
        //  - body_count + 2, replaced createStepperLabel body, and 2 appended method_body entries
        const outAbc = Buffer.concat([
            abc.slice(0, methodsCountPos),
            u30Buf(nMeth + 2),
            abc.slice(methodsCountEnd, methodsEnd),
            buildMethodInfo(),
            buildMethodInfo(),
            abc.slice(methodsEnd, bodiesCountPos),
            u30Buf(nBodies + 2),
            abc.slice(bodiesCountEnd, labelBody.bodyStart),
            newLabelBody,
            abc.slice(labelBody.bodyEnd),
            onChangeBody,
            onFocusOutBody
        ]);

        return { abc: outAbc };
    } catch (_) {
        return null;
    }
}

function turboFixAvatarCacheFromBody(body, ver) {
    try {
        if (!body || body.length < 12) return null;
        const wantAvatar = TURBO_FIX_SWF_TIMERS && body.indexOf('removeSkeleton') >= 0;
        const wantNotifs = TURBO_HIDE_INFO_NOTIFS && body.indexOf('buddyOnlineTitle') >= 0;
        const wantTransfer = TURBO_EDITABLE_TRANSFER && body.indexOf('TransferResourceNumericStepperBg@ui') >= 0;
        if (!wantAvatar && !wantNotifs && !wantTransfer) return null;
        const nbits = body[0] >> 3;
        const hdrEnd = ((5 + 4 * nbits + 7) >> 3) + 4;
        if (hdrEnd > body.length) return null;

        let pos = hdrEnd;
        while (pos + 2 <= body.length) {
            const tagStart = pos;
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
            const tbStart = pos;
            pos += tl;

            if (tc === 82 && tl > 5) {
                const tb = body.slice(tbStart, tbStart + tl);
                const nul = tb.indexOf(0, 4);
                if (nul > 0 && nul + 1 < tb.length) {
                    const abcOrig = tb.slice(nul + 1);
                    const resAv = wantAvatar ? turboPatchAbcAvatarCache(abcOrig, TURBO_AVATAR_CACHE_LIMIT) : null;
                    const resNf = wantNotifs ? turboPatchAbcHideInfoNotifs(abcOrig) : null;
                    let abcWork = abcOrig;
                    if (resAv || resNf) {
                        abcWork = Buffer.from(abcOrig);
                        const apply = (patches) => {
                            for (let i = 0; i < patches.length; i++) {
                                const patch = patches[i];
                                const dst = patch.absOff;
                                for (let j = 0; j < patch.bytes.length; j++) {
                                    abcWork[dst + j] = patch.bytes[j];
                                }
                            }
                        };
                        if (resAv) apply(resAv.patches);
                        if (resNf) apply(resNf.patches);
                    }
                    const resTr = wantTransfer ? turboPatchAbcEditableTransfer(abcWork) : null;
                    if (resAv || resNf || resTr) {
                        let outBody;
                        if (resTr) {
                            const newTagPayload = Buffer.concat([tb.slice(0, nul + 1), resTr.abc]);
                            const newTag = turboEncodeSwfTag(82, newTagPayload);
                            outBody = Buffer.concat([body.slice(0, tagStart), newTag[0], newTag[1], body.slice(pos)]);
                        } else {
                            const tagAbcOffset = tbStart + nul + 1;
                            outBody = Buffer.from(body);
                            abcWork.copy(outBody, tagAbcOffset);
                        }
                        const swfHdr = Buffer.allocUnsafe(8);
                        swfHdr.write('FWS', 0, 'ascii');
                        swfHdr[3] = ver;
                        swfHdr.writeUInt32LE(outBody.length + 8, 4);
                        return {
                            buf: Buffer.concat([swfHdr, outBody]),
                            origLimit: resAv ? resAv.origLimit : 0,
                            newLimit: resAv ? resAv.newLimit : 0,
                            mutedNotifs: resNf ? resNf.mutedNotifs : 0,
                            editableTransfer: resTr ? 1 : 0
                        };
                    }
                }
            }
        }
        return null;
    } catch (_) {
        return null;
    }
}

function turboFixAvatarCacheAsync(rawBuf, cb) {
    turboInflateSwfBodyAsync(rawBuf, (body, ver) => {
        cb(body ? turboFixAvatarCacheFromBody(body, ver) : null);
    });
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

function turboOptimizeVipDroneSwfBody(body) {
    try {
        if (!body || body.length < 12) return null;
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
        return newBody;
    } catch (_) {
        return null;
    }
}

function turboOptimizeVipDroneSwfAsync(rawBuf, cb) {
    turboInflateSwfBodyAsync(rawBuf, (body, ver) => {
        if (!body) {
            cb(null);
            return;
        }
        const newBody = turboOptimizeVipDroneSwfBody(body);
        if (!newBody) {
            cb(null);
            return;
        }
        turboZlib.deflate(newBody, { level: 6 }, (err, comp) => {
            if (err || !comp) {
                cb(null);
                return;
            }
            const swfHdr = Buffer.allocUnsafe(8);
            swfHdr.write('CWS', 0, 'ascii');
            swfHdr[3] = ver;
            swfHdr.writeUInt32LE(newBody.length + 8, 4);
            cb(Buffer.concat([swfHdr, comp]));
        });
    });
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
            turboOptimizeVipDroneSwfAsync(rawBuf, (optBuf) => {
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
        });
        return;
    }
    if (turboIsAvatarCacheCandidate(entry)) {
        fs.readFile(entry.file, (err, rawBuf) => {
            if (err || rawBuf.length !== size) {
                if (urlStr) {
                    turboFallbackToNetwork(entry, urlStr, reqHeaders, safeCb);
                } else {
                    turboRamDrop(entry.file);
                    if (turboCacheIndex) turboCacheIndex.delete(entry.file);
                    safeCb({ error: -6 });
                }
                return;
            }
            const t0 = Date.now();
            turboFixAvatarCacheAsync(rawBuf, (res) => {
                const finalBuf = res ? res.buf : rawBuf;
                if (res) {
                    if (res.newLimit > 0) turboStats.avatarCacheHits += 1;
                    if (res.mutedNotifs > 0) turboStats.notifsMuted += res.mutedNotifs;
                    if (res.editableTransfer > 0) turboStats.editableTransferHits += 1;
                    log.info(
                        '[tgc-patch][pnz-city] ' + entry.rel +
                        (res.newLimit > 0 ? ' maxSkeletons ' + res.origLimit + ' -> ' + res.newLimit : '') +
                        (res.mutedNotifs > 0 ? ' mutedNotifs=' + res.mutedNotifs : '') +
                        (res.editableTransfer > 0 ? ' editableTransfer=1' : '') +
                        ' (' + (Date.now() - t0) + ' ms)'
                    );
                } else {
                    turboStats.disk += 1;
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
        });
        return;
    }
    if (turboIsTimerFixCandidate(entry)) {
        const meta = turboMeta[entry.rel];
        if (!meta || meta.ts !== size || meta.tv !== TURBO_SWF_SANITIZE_VER || meta.tf !== 0) {
            const cached = turboTimerFixCache.get(entry.file);
            if (cached && cached.origSize === size) {
                turboTimerFixCache.delete(entry.file);
                turboTimerFixCache.set(entry.file, cached);
                if (cached.hasTimers) turboStats.timerFixHits += 1;
                if (cached.rootPlaces > 0) {
                    turboStats.rootStripHits += 1;
                    turboStats.rootPlacesRemoved += cached.rootPlaces;
                }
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
                        turboTimerFixCacheDrop(entry.file);
                        if (turboCacheIndex) turboCacheIndex.delete(entry.file);
                        safeCb({ error: -6 });
                    }
                    return;
                }
                const t0 = Date.now();
                const canStripRoot = turboIsRootStripCandidate(entry);
                turboFixSwfTimersAsync(rawBuf, canStripRoot, (res) => {
                    const prev = turboMeta[entry.rel] || {};
                    turboMeta[entry.rel] = Object.assign({}, prev, { ts: size, tf: res ? 1 : 0, tv: TURBO_SWF_SANITIZE_VER });
                    turboMarkMetaDirty();
                    if (res) {
                        const hasTimers = res.closures > 0 || res.forks > 0;
                        turboTimerFixCachePut(entry.file, size, res.buf, { hasTimers: hasTimers, rootPlaces: res.rootPlaces });
                        if (hasTimers) turboStats.timerFixHits += 1;
                        if (res.rootPlaces > 0 || res.rootFramesCollapsed > 0) {
                            turboStats.rootStripHits += 1;
                            turboStats.rootPlacesRemoved += res.rootPlaces;
                        }
                        if (hasTimers || res.rootFramesCollapsed > 0) {
                            log.info(
                                '[tgc-patch][fix-timers] ' + entry.rel +
                                ' closures=' + res.closures +
                                ' forks=' + res.forks +
                                ' rootPlaces=' + res.rootPlaces +
                                ' framesCollapsed=' + res.rootFramesCollapsed +
                                ' (' + (Date.now() - t0) + ' ms)'
                            );
                        }
                        const mem = new PassThrough();
                        mem.end(res.buf);
                        safeCb({
                            statusCode: 200,
                            headers: {
                                'content-type': turboMimeFor(entry.file),
                                'content-length': String(res.buf.length),
                                'access-control-allow-origin': '*'
                            },
                            data: mem
                        });
                        return;
                    }
                    turboStats.disk += 1;
                    if (size > 0 && size <= TURBO_RAM_MAX_FILE) {
                        turboRamPut(entry.file, rawBuf);
                    }
                    const mem = new PassThrough();
                    mem.end(rawBuf);
                    safeCb({
                        statusCode: 200,
                        headers: {
                            'content-type': turboMimeFor(entry.file),
                            'content-length': String(rawBuf.length),
                            'access-control-allow-origin': '*'
                        },
                        data: mem
                    });
                });
            });
            return;
        }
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
                            turboTimerFixCacheDrop(entry.file);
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
        const fixAvatarCache = canCache && !optimizeDrone && turboIsAvatarCacheCandidate(entry) && (expectedLen === 0 || expectedLen <= 32 * 1024 * 1024);
        const fixTimers = canCache && !optimizeDrone && !fixAvatarCache && turboIsTimerFixCandidate(entry) && (expectedLen === 0 || expectedLen <= 24 * 1024 * 1024);
        const transformMode = optimizeDrone ? 'drone' : (fixAvatarCache ? 'avatar-cache' : (fixTimers ? 'timers' : null));
        const transformChunks = transformMode ? [] : null;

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

        if (transformMode) {
            body.on('data', (chunk) => {
                transformChunks.push(chunk);
                if (fileStream) {
                    writtenBytes += chunk.length;
                    fileStream.write(chunk);
                }
            });
            body.on('end', () => {
                const rawBuf = Buffer.concat(transformChunks);
                const ok = isClean() && rawBuf.length > 0 && (expectedLen === 0 || rawBuf.length === expectedLen);
                const sendBuf = () => {
                    const deliver = (finalBuf) => {
                        responded = true;
                        const mem = new PassThrough();
                        mem.end(finalBuf);
                        safeCb({
                            statusCode: statusCode,
                            headers: turboSetContentLengthHeader(respHeaders, finalBuf.length),
                            data: mem
                        });
                    };
                    if (!ok) {
                        deliver(rawBuf);
                        return;
                    }
                    const t0 = Date.now();
                    if (transformMode === 'drone') {
                        turboOptimizeVipDroneSwfAsync(rawBuf, (optBuf) => {
                            if (optBuf) {
                                turboLiteDroneCache.set(entry.file, { origSize: rawBuf.length, buf: optBuf });
                                turboStats.liteDroneHits += 1;
                                log.info(
                                    '[tgc-patch][lite-drones] ' + entry.rel + ' ' +
                                    Math.round(rawBuf.length / 1024) + ' KB -> ' +
                                    Math.round(optBuf.length / 1024) + ' KB (' + (Date.now() - t0) + ' ms)'
                                );
                                deliver(optBuf);
                            } else {
                                log.warn('[tgc-patch][lite-drones] optimization failed for ' + entry.rel + ', serving original');
                                deliver(rawBuf);
                            }
                        });
                        return;
                    }
                    if (transformMode === 'avatar-cache') {
                        turboFixAvatarCacheAsync(rawBuf, (res) => {
                            if (res) {
                                if (res.newLimit > 0) turboStats.avatarCacheHits += 1;
                                if (res.mutedNotifs > 0) turboStats.notifsMuted += res.mutedNotifs;
                                if (res.editableTransfer > 0) turboStats.editableTransferHits += 1;
                                log.info(
                                    '[tgc-patch][pnz-city] ' + entry.rel +
                                    (res.newLimit > 0 ? ' maxSkeletons ' + res.origLimit + ' -> ' + res.newLimit : '') +
                                    (res.mutedNotifs > 0 ? ' mutedNotifs=' + res.mutedNotifs : '') +
                                    (res.editableTransfer > 0 ? ' editableTransfer=1' : '') +
                                    ' (' + (Date.now() - t0) + ' ms)'
                                );
                                deliver(res.buf);
                            } else {
                                deliver(rawBuf);
                            }
                        });
                        return;
                    }
                    if (transformMode === 'timers') {
                        const canStripRoot = turboIsRootStripCandidate(entry);
                        turboFixSwfTimersAsync(rawBuf, canStripRoot, (res) => {
                            const prev = turboMeta[entry.rel] || {};
                            turboMeta[entry.rel] = Object.assign({}, prev, { ts: rawBuf.length, tf: res ? 1 : 0, tv: TURBO_SWF_SANITIZE_VER });
                            turboMarkMetaDirty();
                            if (res) {
                                const hasTimers = res.closures > 0 || res.forks > 0;
                                turboTimerFixCachePut(entry.file, rawBuf.length, res.buf, { hasTimers: hasTimers, rootPlaces: res.rootPlaces });
                                if (hasTimers) turboStats.timerFixHits += 1;
                                if (res.rootPlaces > 0 || res.rootFramesCollapsed > 0) {
                                    turboStats.rootStripHits += 1;
                                    turboStats.rootPlacesRemoved += res.rootPlaces;
                                }
                                if (hasTimers || res.rootFramesCollapsed > 0) {
                                    log.info(
                                        '[tgc-patch][fix-timers] ' + entry.rel +
                                        ' closures=' + res.closures +
                                        ' forks=' + res.forks +
                                        ' rootPlaces=' + res.rootPlaces +
                                        ' framesCollapsed=' + res.rootFramesCollapsed +
                                        ' (' + (Date.now() - t0) + ' ms)'
                                    );
                                }
                                deliver(res.buf);
                            } else {
                                deliver(rawBuf);
                            }
                        });
                        return;
                    }
                    deliver(rawBuf);
                };
                if (fileStream && tmpFile) {
                    const finalTmp = tmpFile;
                    fileStream.end(() => {
                        if (ok) {
                            try {
                                fs.renameSync(finalTmp, entry.file);
                                turboRamDrop(entry.file);
                                turboLiteDroneCache.delete(entry.file);
                                turboTimerFixCacheDrop(entry.file);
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
                            turboTimerFixCacheDrop(entry.file);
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
        ', wmode=transparent' +
        ', http2=' + TURBO_USE_HTTP2 +
        ', autoPrio=' + TURBO_AUTO_PRIO +
        ', liteDrones=' + TURBO_LITE_DRONES +
        ', fixSwfTimers=' + TURBO_FIX_SWF_TIMERS +
        ', muteNotifs=' + Array.from(TURBO_MUTE_NOTIFS).join(',') +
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
