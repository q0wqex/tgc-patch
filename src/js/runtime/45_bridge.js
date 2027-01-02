let turboBridgeHttp = null;
try {
    turboBridgeHttp = require('http');
} catch (_) {}
const turboBridgeAgent = (turboBridgeHttp && turboBridgeHttp.Agent)
    ? new turboBridgeHttp.Agent({ keepAlive: true, keepAliveMsecs: 15000, maxSockets: 4 })
    : null;

const TURBO_BRIDGE_CROSSDOMAIN = '<?xml version="1.0"?><!DOCTYPE cross-domain-policy SYSTEM "http://www.adobe.com/xml/dtds/cross-domain-policy.dtd"><cross-domain-policy><site-control permitted-cross-domain-policies="all"/><allow-access-from domain="*" to-ports="*" secure="false"/><allow-http-request-headers-from domain="*" headers="*" secure="false"/></cross-domain-policy>';
const TURBO_BRIDGE_CACHE_TTL_MS = 2000;
let turboBridgeCachedPort = 0;
let turboBridgeCheckedAt = 0;

function turboBridgeDestroyAgent() {
    if (turboBridgeAgent && typeof turboBridgeAgent.destroy === 'function') {
        try { turboBridgeAgent.destroy(); } catch (_) {}
    }
}

function turboBridgeDropCache() {
    turboBridgeCachedPort = 0;
    turboBridgeCheckedAt = 0;
    turboBridgeDestroyAgent();
}

function turboBridgeGetPort(forceFresh) {
    if (!TURBO_BRIDGE || !turboBridgeHttp) return 0;
    const now = Date.now();
    if (!forceFresh && turboBridgeCachedPort > 0 && now - turboBridgeCheckedAt < TURBO_BRIDGE_CACHE_TTL_MS) {
        return turboBridgeCachedPort;
    }
    const prevPort = turboBridgeCachedPort;
    turboBridgeCheckedAt = now;
    try {
        const manifestPath = path.join(app.getPath('userData'), 'tgc-bridge.json');
        if (!fs.existsSync(manifestPath)) {
            if (prevPort > 0) turboBridgeDestroyAgent();
            turboBridgeCachedPort = 0;
            return 0;
        }
        const raw = fs.readFileSync(manifestPath, 'utf8');
        const info = JSON.parse(raw);
        const port = info && typeof info.port === 'number' ? Math.floor(info.port) : 0;
        if (port < 1024 || port > 65535) {
            if (prevPort > 0) turboBridgeDestroyAgent();
            turboBridgeCachedPort = 0;
            return 0;
        }
        const pid = info && typeof info.pid === 'number' ? Math.floor(info.pid) : 0;
        if (pid > 0) {
            try {
                process.kill(pid, 0);
            } catch (e) {
                if (e && e.code === 'ESRCH') {
                    if (prevPort > 0) turboBridgeDestroyAgent();
                    turboBridgeCachedPort = 0;
                    return 0;
                }
            }
        }
        if (prevPort > 0 && port !== prevPort) {
            turboBridgeDestroyAgent();
        }
        turboBridgeCachedPort = port;
        return port;
    } catch (_) {
        if (prevPort > 0) turboBridgeDestroyAgent();
        turboBridgeCachedPort = 0;
        return 0;
    }
}

function turboBridgeIsProxyUrl(urlStr) {
    if (!TURBO_BRIDGE || !urlStr) return false;
    return (
        urlStr.indexOf('/__tgc_clicker__/') >= 0 ||
        urlStr.indexOf('/__tgc_bridge__/') >= 0 ||
        urlStr.startsWith('https://tgc-clicker.local/') ||
        urlStr.startsWith('https://tgc-bridge.local/')
    );
}

function turboBridgeReply(safeCb, statusCode, contentType, buf) {
    const mem = new PassThrough();
    mem.end(buf);
    safeCb({
        statusCode: statusCode,
        headers: {
            'content-type': contentType,
            'content-length': String(buf.length),
            'access-control-allow-origin': '*',
            'cache-control': 'no-store'
        },
        data: mem
    });
}

function turboBridgeProxy(request, safeCb) {
    const port = turboBridgeGetPort(false);
    if (!port) {
        turboBridgeReply(safeCb, 200, 'application/json', Buffer.from('{"action":"noop"}'));
        return;
    }
    try {
        const u = URL.parse(request.url);
        let pathAndQuery = (u.pathname || '/') + (u.search || '');
        const clickerIdx = pathAndQuery.indexOf('/__tgc_clicker__/');
        const bridgeIdx = pathAndQuery.indexOf('/__tgc_bridge__/');
        if (clickerIdx >= 0) {
            pathAndQuery = '/' + pathAndQuery.slice(clickerIdx + '/__tgc_clicker__/'.length);
        } else if (bridgeIdx >= 0) {
            pathAndQuery = '/' + pathAndQuery.slice(bridgeIdx + '/__tgc_bridge__/'.length);
        }
        if (u.pathname === '/crossdomain.xml' || pathAndQuery.split('?')[0] === '/crossdomain.xml') {
            try {
                const ping = turboBridgeHttp.get({ host: '127.0.0.1', port: port, path: '/crossdomain.xml', agent: turboBridgeAgent || false, timeout: 1000 }, (r) => r.resume());
                ping.on('error', () => { turboBridgeDropCache(); });
                ping.on('timeout', () => { turboBridgeDropCache(); ping.destroy(); });
            } catch (_) {}
            turboBridgeReply(safeCb, 200, 'text/x-cross-domain-policy', Buffer.from(TURBO_BRIDGE_CROSSDOMAIN, 'utf8'));
            return;
        }
        const bodyBuf = (request.uploadData && request.uploadData.length)
            ? Buffer.concat(request.uploadData.map((d) => d.bytes || Buffer.alloc(0)))
            : Buffer.alloc(0);
        const method = request.method || 'GET';
        const headers = {};
        if (method === 'POST' && bodyBuf.length > 0) {
            const reqCt = request.headers && (request.headers['content-type'] || request.headers['Content-Type']);
            headers['content-type'] = reqCt || 'text/plain; charset=utf-8';
            headers['content-length'] = bodyBuf.length;
        }
        function sendReq(useAgent) {
            let responded = false;
            const req = turboBridgeHttp.request({
                host: '127.0.0.1',
                port: port,
                path: pathAndQuery,
                method: method,
                headers: headers,
                agent: useAgent ? turboBridgeAgent : false,
                timeout: 2500
            }, (resp) => {
                responded = true;
                const chunks = [];
                resp.on('data', (c) => chunks.push(c));
                resp.on('error', () => {
                    turboBridgeDropCache();
                    turboBridgeReply(safeCb, 200, 'application/json', Buffer.from('{"action":"noop"}'));
                });
                resp.on('end', () => {
                    const buf = Buffer.concat(chunks);
                    const ct = (resp.headers && resp.headers['content-type']) || 'application/json; charset=utf-8';
                    turboBridgeReply(safeCb, resp.statusCode || 200, ct, buf);
                });
            });
            req.on('error', () => {
                if (!responded && useAgent) {
                    sendReq(false);
                    return;
                }
                if (!responded) {
                    turboBridgeDropCache();
                    turboBridgeReply(safeCb, 200, 'application/json', Buffer.from('{"action":"noop"}'));
                }
            });
            req.on('timeout', () => {
                responded = true;
                turboBridgeDropCache();
                req.destroy();
                turboBridgeReply(safeCb, 200, 'application/json', Buffer.from('{"action":"noop"}'));
            });
            if (method === 'POST' && bodyBuf.length > 0) req.write(bodyBuf);
            req.end();
        }
        sendReq(!!turboBridgeAgent);
    } catch (_) {
        turboBridgeReply(safeCb, 200, 'application/json', Buffer.from('{"action":"noop"}'));
    }
}

function turboBridgeTransformSwf(rawBuf, rel, cb) {
    if (!TURBO_BRIDGE) {
        cb(rawBuf);
        return;
    }
    const port = turboBridgeGetPort(true);
    if (!port) {
        cb(rawBuf);
        return;
    }
    let done = false;
    function finish(buf) {
        if (done) return;
        done = true;
        cb(buf);
    }
    try {
        const req = turboBridgeHttp.request({
            host: '127.0.0.1',
            port: port,
            path: '/api/transform-swf?rel=' + encodeURIComponent(rel || ''),
            method: 'POST',
            headers: { 'content-type': 'application/octet-stream', 'content-length': rawBuf.length },
            agent: false,
            timeout: 10000
        }, (resp) => {
            if (resp.statusCode !== 200) {
                resp.resume();
                finish(rawBuf);
                return;
            }
            const chunks = [];
            resp.on('data', (c) => chunks.push(c));
            resp.on('error', () => {
                turboBridgeDropCache();
                finish(rawBuf);
            });
            resp.on('end', () => {
                const out = Buffer.concat(chunks);
                if (out.length > 16) {
                    log.info('[tgc-patch][bridge] transformed ' + (rel || 'swf') + ' via 127.0.0.1:' + port);
                    finish(out);
                } else {
                    finish(rawBuf);
                }
            });
        });
        req.on('error', () => {
            turboBridgeDropCache();
            finish(rawBuf);
        });
        req.on('timeout', () => {
            turboBridgeDropCache();
            req.destroy();
            finish(rawBuf);
        });
        req.write(rawBuf);
        req.end();
    } catch (_) {
        finish(rawBuf);
    }
}
