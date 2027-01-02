use std::env;
use std::fs;
use std::path::PathBuf;

fn lzss_encode(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() / 2);
    let n = data.len();
    let mut i = 0;
    while i < n {
        let flag_pos = out.len();
        out.push(0);
        let mut flags = 0u8;
        for bit in 0..8 {
            if i >= n {
                break;
            }
            let win_start = i.saturating_sub(4095);
            let max_len = (n - i).min(18);
            let mut best_len = 0usize;
            let mut best_dist = 0usize;
            if max_len >= 3 {
                let b0 = data[i];
                let b1 = data[i + 1];
                let b2 = data[i + 2];
                let mut pos = win_start;
                while pos < i {
                    if data[pos] == b0 && data[pos + 1] == b1 && data[pos + 2] == b2 {
                        let mut len = 3;
                        while len < max_len && data[pos + len] == data[i + len] {
                            len += 1;
                        }
                        if len > best_len {
                            best_len = len;
                            best_dist = i - pos;
                            if len == max_len {
                                break;
                            }
                        }
                    }
                    pos += 1;
                }
            }
            if best_len >= 3 {
                flags |= 1 << bit;
                let val = (((best_dist - 1) as u16) << 4) | ((best_len - 3) as u16);
                out.push((val & 0xFF) as u8);
                out.push((val >> 8) as u8);
                i += best_len;
            } else {
                out.push(data[i]);
                i += 1;
            }
        }
        out[flag_pos] = flags;
    }
    out
}

fn lzss_decode(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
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
                assert!(i + 1 < n, "truncated LZSS back-reference");
                let val = (data[i] as usize) | ((data[i + 1] as usize) << 8);
                i += 2;
                let dist = (val >> 4) + 1;
                let len = (val & 0x0F) + 3;
                assert!(dist <= out.len(), "LZSS distance out of range");
                let start = out.len() - dist;
                for k in 0..len {
                    let b = out[start + k];
                    out.push(b);
                }
            } else {
                out.push(data[i]);
                i += 1;
            }
        }
    }
    out
}

const RUNTIME_PARTS: &[&str] = &[
    "00_config.js",
    "10_cache_index.js",
    "20_priority.js",
    "30_swf_common.js",
    "30_abc_core.js",
    "31_abc_timers.js",
    "32_abc_avatar.js",
    "33_abc_notifs.js",
    "34_abc_transfer.js",
    "35_swf_pipeline.js",
    "40_net_cache.js",
    "45_bridge.js",
    "50_protocol.js",
];

fn compress_js_asset(name: &str, normalized: &str, out_dir: &PathBuf) {
    let bytes = normalized.as_bytes();
    let compressed = lzss_encode(bytes);
    let check = lzss_decode(&compressed);
    assert_eq!(check.as_slice(), bytes, "LZSS roundtrip failed for {name}");
    let dst_path = out_dir.join(format!("{name}.lzss"));
    fs::write(&dst_path, &compressed)
        .unwrap_or_else(|e| panic!("Failed to write {}: {e}", dst_path.display()));
}

fn compress_js_assets() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap_or_default());
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR not set"));

    // Bundle modular runtime parts in deterministic order for reimplement_protocols.
    let runtime_dir = manifest_dir.join("src").join("js").join("runtime");
    println!("cargo:rerun-if-changed={}", runtime_dir.display());
    let mut bundle = String::from(
        "/* TGC_TURBO_PATCH_PROTO */\nconst { reimplementProtocols, turboSchedulePriorityBoost } = (function () {\n'use strict';\n",
    );
    for part in RUNTIME_PARTS {
        let part_path = runtime_dir.join(part);
        println!("cargo:rerun-if-changed={}", part_path.display());
        let raw = fs::read_to_string(&part_path)
            .unwrap_or_else(|e| panic!("Failed to read {}: {e}", part_path.display()));
        let normalized = raw.replace("\r\n", "\n");
        if !bundle.ends_with('\n') {
            bundle.push('\n');
        }
        bundle.push_str(&normalized);
    }
    if !bundle.ends_with('\n') {
        bundle.push('\n');
    }
    bundle.push_str(
        "global.__turboClearCache = turboClearCacheNow;\nreturn {\n    reimplementProtocols: reimplementProtocols,\n    turboSchedulePriorityBoost: turboSchedulePriorityBoost\n};\n})();\n",
    );
    compress_js_asset("reimplement_protocols", &bundle, &out_dir);

    let assets = ["big_brother", "http_service", "logger"];
    for name in assets {
        let src_path = manifest_dir.join("src").join("js").join(format!("{name}.js"));
        println!("cargo:rerun-if-changed={}", src_path.display());
        let raw = fs::read_to_string(&src_path)
            .unwrap_or_else(|e| panic!("Failed to read {}: {e}", src_path.display()));
        let normalized = raw.replace("\r\n", "\n");
        compress_js_asset(name, &normalized, &out_dir);
    }
}

fn main() {
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if target_os == "windows" && target_env == "msvc" {
        let manifest_dir = env::var("CARGO_MANIFEST_DIR").unwrap_or_default();
        let manifest = PathBuf::from(manifest_dir).join("tgc-patch.exe.manifest");
        println!("cargo:rerun-if-changed={}", manifest.display());
        println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}", manifest.display());
        println!("cargo:rustc-link-arg-bins=/MANIFESTUAC:NO");
    }
    compress_js_assets();
}
