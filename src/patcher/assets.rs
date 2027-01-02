use crate::options::PatchOptions;

const UPDATER_MARKER: &str = "/* TGC_TURBO_PATCH_UPDATER */";
const BB_MARKER: &str = "/* TGC_TURBO_PATCH_BB */";
const HTTP_MARKER: &str = "/* TGC_TURBO_PATCH_HTTP */";
const LOGGER_MARKER: &str = "/* TGC_TURBO_PATCH_LOGGER */";

pub(super) const REIMPLEMENT_PROTOCOLS_LZSS: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/reimplement_protocols.lzss"));
const BIG_BROTHER_LZSS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/big_brother.lzss"));
const HTTP_SERVICE_LZSS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/http_service.lzss"));
const LOGGER_LZSS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/logger.lzss"));

pub(super) fn decompress_lzss(data: &[u8]) -> String {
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

pub fn patch_update_handler(src: &str, opts: &PatchOptions) -> (String, bool) {
    if opts.dev_skip("updater-js") {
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

pub fn patch_big_brother(src: &str, opts: &PatchOptions) -> (String, bool) {
    if opts.dev_skip("bigbrother") {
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

pub fn patch_http_service(src: &str, opts: &PatchOptions) -> (String, bool) {
    if opts.dev_skip("http-service") {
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

pub fn patch_logger(src: &str, opts: &PatchOptions) -> (String, bool) {
    if opts.dev_skip("logger") {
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
