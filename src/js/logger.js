const electronLogger = require('electron-log');
const isDev = require('electron-is-dev');

electronLogger.transports.ipc.level = false;
electronLogger.transports.file.level = 'info';
electronLogger.transports.file.maxSize = 100 * 1024;
if (!isDev) {
    electronLogger.transports.file.file = 'system.log';
}

function redactStr(s) {
    return s
        .replace(/(access_token|refresh_token|auth_token|session_secret_key|sig)=[^&\s"']+/gi, '$1=[REDACTED]')
        .replace(/("(?:accessToken|refreshToken|authToken|sessionSecretKey|deviceId)"\s*:\s*")[^"]+"/gi, '$1[REDACTED]"')
        .replace(/\bvk2\.a\.[A-Za-z0-9._-]+/g, '[REDACTED_VK_TOKEN]')
        .replace(/\beyJ[A-Za-z0-9_-]{10,}\.eyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}/g, '[REDACTED_JWT]');
}

function redactArg(a) {
    if (typeof a === 'string') return redactStr(a);
    if (a && typeof a === 'object' && !(a instanceof Error)) {
        try {
            return JSON.parse(redactStr(JSON.stringify(a)));
        } catch (_) {
            return a;
        }
    }
    return a;
}

function redactAll(args) {
    return args.map(redactArg);
}

class Logger {
    silly(...args) { electronLogger.silly(...redactAll(args)); }
    debug(...args) { electronLogger.debug(...redactAll(args)); }
    info(...args) { electronLogger.info(...redactAll(args)); }
    log(...args) { electronLogger.log(...redactAll(args)); }
    warn(...args) { electronLogger.warn(...redactAll(args)); }
    error(...args) { electronLogger.error(...redactAll(args)); }
    getLogFileName() { return electronLogger.transports.file.file; }
}

module.exports = new Logger();
