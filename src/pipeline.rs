use crate::asar::AsarArchive;
use crate::json;
use crate::options::PatchOptions;
use crate::{patcher, platform};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

pub struct StatusReport {
    pub asar_path: PathBuf,
    pub asar_size: Option<u64>,
    pub inspect_error: Option<String>,
    pub tgc_version: String,
    pub patched: bool,
    pub applied_args: Option<Vec<String>>,
    pub gpu_profile: &'static str,
    pub http2: bool,
    pub auto_priority: bool,
    pub scale_1: bool,
    pub lite_drones: bool,
    pub fix_swf_timers: bool,
    pub mute_notifs: Vec<String>,
    pub editable_transfer: bool,
    pub bak_path: PathBuf,
    pub bak_size: Option<u64>,
    pub mms_path: Option<PathBuf>,
    pub mms_exists: bool,
    pub cache_dir: Option<PathBuf>,
    pub cache_files: usize,
    pub cache_bytes: u64,
}

pub fn fmt_mb(bytes: u64) -> String {
    let hundredths = (bytes.saturating_mul(100).saturating_add(524_288)) / 1_048_576;
    format!("{}.{:02}", hundredths / 100, hundredths % 100)
}

pub fn dir_stats(dir: &Path) -> (usize, u64) {
    let mut files = 0usize;
    let mut bytes = 0u64;
    let Ok(entries) = fs::read_dir(dir) else {
        return (0, 0);
    };
    for ent in entries.flatten() {
        let p = ent.path();
        if p.is_dir() {
            let (f, b) = dir_stats(&p);
            files += f;
            bytes += b;
        } else if p.is_file() {
            files += 1;
            bytes += ent.metadata().map(|m| m.len()).unwrap_or(0);
        }
    }
    (files, bytes)
}

pub fn read_tgc_version(archive: &mut AsarArchive) -> String {
    if let Ok(Some(bytes)) = archive.read_file_if_exists("package.json") {
        if let Ok(val) = json::from_slice(&bytes) {
            if let Some(v) = val.get("version").and_then(|v| v.as_str()) {
                return v.to_string();
            }
        }
    }
    "unknown".to_string()
}

pub fn extract_js_array_items(src: &str, marker: &str) -> Vec<String> {
    let Some(pos) = src.find(marker) else {
        return Vec::new();
    };
    let rest = &src[pos + marker.len()..];
    let Some(start) = rest.find('[') else {
        return Vec::new();
    };
    let Some(end) = rest[start..].find(']') else {
        return Vec::new();
    };
    rest[start + 1..start + end]
        .split(',')
        .map(|s| s.trim().trim_matches('"').trim_matches('\'').to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

pub fn inspect_status(asar_path: &Path) -> StatusReport {
    let bak_path = asar_path.with_extension("asar.bak");
    let asar_size = fs::metadata(asar_path).map(|m| m.len()).ok();
    let bak_size = if bak_path.is_file() {
        fs::metadata(&bak_path).map(|m| m.len()).ok()
    } else {
        None
    };
    let mms_path = platform::mms_cfg_path();
    let mms_exists = mms_path.as_ref().is_some_and(|p| p.is_file());
    let cache_dir = platform::cache_dir();
    let (cache_files, cache_bytes) = match &cache_dir {
        Some(cdir) if cdir.is_dir() => dir_stats(cdir),
        _ => (0, 0),
    };

    let mut report = StatusReport {
        asar_path: asar_path.to_path_buf(),
        asar_size,
        inspect_error: None,
        tgc_version: "unknown".to_string(),
        patched: false,
        applied_args: None,
        gpu_profile: "GPU-perf",
        http2: false,
        auto_priority: false,
        scale_1: false,
        lite_drones: false,
        fix_swf_timers: false,
        mute_notifs: Vec::new(),
        editable_transfer: false,
        bak_path,
        bak_size,
        mms_path,
        mms_exists,
        cache_dir,
        cache_files,
        cache_bytes,
    };

    match AsarArchive::open(asar_path) {
        Ok(mut ar) => {
            report.tgc_version = read_tgc_version(&mut ar);
            let main_js = ar
                .read_file("main.js")
                .map(|b| String::from_utf8_lossy(&b).into_owned())
                .unwrap_or_default();
            report.patched = patcher::is_patched_main_js(&main_js);
            if report.patched {
                report.applied_args = patcher::extract_applied_args(&main_js);
                report.http2 = main_js.contains("TURBO_USE_HTTP2 = true");
                report.auto_priority =
                    !cfg!(target_os = "macos") && main_js.contains("TURBO_AUTO_PRIO = true");
                report.scale_1 =
                    !cfg!(target_os = "macos") && main_js.contains("force-device-scale-factor");
                report.lite_drones = main_js.contains("TURBO_LITE_DRONES = true");
                report.fix_swf_timers = main_js.contains("TURBO_FIX_SWF_TIMERS = true");
                report.mute_notifs =
                    extract_js_array_items(&main_js, "TURBO_MUTE_NOTIFS = new Set(");
                report.editable_transfer = main_js.contains("TURBO_EDITABLE_TRANSFER = true");
                report.gpu_profile = if cfg!(target_os = "macos")
                    && main_js.contains("process.platform !== 'darwin'")
                {
                    "macOS-safe"
                } else {
                    "GPU-perf"
                };
            }
        }
        Err(e) => {
            report.inspect_error = Some(e);
        }
    }

    report
}

pub fn clear_cache() -> Result<(), String> {
    if let Some(cdir) = platform::cache_dir() {
        if cdir.exists() {
            fs::remove_dir_all(&cdir).map_err(|e| format!("Failed to clear cache: {e}"))?;
            println!("[OK] Cleared cache: {}", cdir.display());
        } else {
            println!("[INFO] Cache folder does not exist: {}", cdir.display());
        }
    }
    Ok(())
}

pub fn restore_backup(asar_path: &Path, close_tgc: bool) -> Result<(), String> {
    let bak_path = asar_path.with_extension("asar.bak");
    if close_tgc {
        platform::close_tgc(asar_path);
    }
    if !bak_path.is_file() {
        return Err(format!("Backup not found: {}", bak_path.display()));
    }
    AsarArchive::check_writable(asar_path)?;
    fs::copy(&bak_path, asar_path).map_err(|e| format!("Failed to restore app.asar: {e}"))?;
    println!(
        "[OK] Restored {} from {}",
        asar_path.display(),
        bak_path.display()
    );
    platform::restore_mms_cfg();
    platform::restore_windows_gpu_pref(asar_path);
    platform::resign_macos_bundle(asar_path);
    println!("Done! Tortuga Game Club is back to original.");
    Ok(())
}

pub fn apply_patch(
    asar_path: &Path,
    opts: &PatchOptions,
    recorded_args: &[String],
    make_shortcut: bool,
) -> Result<(), String> {
    let bak_path = asar_path.with_extension("asar.bak");
    if opts.close_tgc {
        platform::close_tgc(asar_path);
    }

    println!("=== tgc-patch v{} ===", crate::VERSION);
    println!("Target: {}", asar_path.display());
    {
        let disabled = opts.disabled_recommended();
        let extras = opts.extra_summary();
        let extra = if extras.is_empty() {
            String::new()
        } else {
            format!(" + [{}]", extras.join(", "))
        };
        if disabled.is_empty() {
            if cfg!(target_os = "macos") {
                println!("[INFO] Preset: recommended (all 8 macOS optimizations enabled){extra}");
            } else {
                println!("[INFO] Preset: recommended (all 10 optimizations enabled){extra}");
            }
        } else {
            println!(
                "[INFO] Preset: recommended minus [{}]{extra}",
                disabled.join(", ")
            );
        }
    }

    // Pre-flight check: make sure Tortuga Game Club isn't locking app.asar before copying.
    AsarArchive::check_writable(asar_path)?;

    // Anti-downgrade backup check: if current app.asar is unpatched (e.g. after a TGC update),
    // refresh app.asar.bak from the current app.asar instead of rolling back to an older version!
    if !bak_path.is_file() {
        fs::copy(asar_path, &bak_path)
            .map_err(|e| format!("Failed to create backup {}: {e}", bak_path.display()))?;
        println!("[OK] Backup created: {}", bak_path.display());
    } else {
        let updated_ver = match AsarArchive::open(asar_path) {
            Ok(mut cur_ar) => match cur_ar.read_file("main.js") {
                Ok(b) if !patcher::is_patched_main_js(&String::from_utf8_lossy(&b)) => {
                    Some(read_tgc_version(&mut cur_ar))
                }
                _ => None,
            },
            Err(_) => None,
        };
        if let Some(cur_ver) = updated_ver {
            fs::copy(asar_path, &bak_path)
                .map_err(|e| format!("Failed to refresh backup {}: {e}", bak_path.display()))?;
            println!(
                "[INFO] Detected updated/unpatched app.asar (v{cur_ver}) — refreshed app.asar.bak"
            );
        } else {
            println!(
                "[INFO] Re-applying patch cleanly from backup: {}",
                bak_path.display()
            );
        }
    }

    let orig_size = fs::metadata(&bak_path).map(|m| m.len()).unwrap_or(0);
    let mut archive = AsarArchive::open(&bak_path)?;
    let tgc_ver = read_tgc_version(&mut archive);
    println!("[INFO] Tortuga Game Club version: {tgc_ver}");

    if !opts.dev_skip.is_empty() {
        println!("[DEV] skipping stages: {}", opts.dev_skip.join(", "));
    }

    let mut overrides: Vec<(String, Vec<u8>)> = Vec::new();

    // 1) Patch main.js
    let main_bytes = archive.read_file("main.js")?;
    let main_src = String::from_utf8_lossy(&main_bytes);
    let mut patched_main = patcher::patch_main_js(&main_src, opts)?;
    patched_main.push_str(&patcher::args_marker(recorded_args));
    overrides.push(("main.js".to_string(), patched_main.into_bytes()));
    println!(
        "[OK] Patched main.js (Cache v2 [swf/abz/zip/avatars/SWR/ETag]{}{}{}{}{}{} + {})",
        if opts.no_http2 { " + h1" } else { " + h2" },
        if opts.no_auto_priority || cfg!(target_os = "macos") {
            ""
        } else {
            " + auto-prio"
        },
        if opts.keep_dpi || cfg!(target_os = "macos") {
            ""
        } else {
            " + scale=1"
        },
        if opts.no_lite_drones {
            ""
        } else {
            " + lite-drones"
        },
        if opts.no_fix_swf_timers {
            ""
        } else {
            " + fix-swf-timers"
        },
        if !opts.mute_notifs.is_empty() {
            format!(" + mute-notifs({})", opts.mute_notifs.len())
        } else {
            String::new()
        },
        if cfg!(target_os = "macos") {
            "Chromium85 macOS-safe flags"
        } else {
            "Chromium85 GPU flags"
        }
    );

    // 2) Patch js/ipc/IpcController.js
    if let Some(bytes) = archive.read_file_if_exists("js/ipc/IpcController.js")? {
        let src = String::from_utf8_lossy(&bytes);
        let (patched, n) = patcher::patch_ipc_controller(&src, opts);
        if n > 0 {
            overrides.push(("js/ipc/IpcController.js".to_string(), patched.into_bytes()));
            println!(
                "[OK] Patched js/ipc/IpcController.js (game bgThrottling=false, skip game FCM, quiet IPC logs{})",
                if opts.keep_launcher {
                    ""
                } else {
                    ", auto-hide launcher"
                }
            );
        }
    }

    // 3) Patch js/system/updateHandler.js
    if let Some(bytes) = archive.read_file_if_exists("js/system/updateHandler.js")? {
        let src = String::from_utf8_lossy(&bytes);
        let (patched, changed) = patcher::patch_update_handler(&src, opts);
        if changed {
            overrides.push((
                "js/system/updateHandler.js".to_string(),
                patched.into_bytes(),
            ));
            println!("[OK] Patched js/system/updateHandler.js (disabled 6-min update polling)");
        }
    }

    // 4) Patch js/bigBrother/BigBrotherController.js
    if let Some(bytes) = archive.read_file_if_exists("js/bigBrother/BigBrotherController.js")? {
        let src = String::from_utf8_lossy(&bytes);
        let (patched, changed) = patcher::patch_big_brother(&src, opts);
        if changed {
            overrides.push((
                "js/bigBrother/BigBrotherController.js".to_string(),
                patched.into_bytes(),
            ));
            println!(
                "[OK] Patched js/bigBrother/BigBrotherController.js (disabled dead 192.168.3.21 telemetry)"
            );
        }
    }

    // 5) Patch js/net/HttpService.js
    if let Some(bytes) = archive.read_file_if_exists("js/net/HttpService.js")? {
        let src = String::from_utf8_lossy(&bytes);
        let (patched, changed) = patcher::patch_http_service(&src, opts);
        if changed {
            overrides.push(("js/net/HttpService.js".to_string(), patched.into_bytes()));
            println!("[OK] Patched js/net/HttpService.js (O(N) Buffer.concat + resp error handling)");
        }
    }

    // 6) Patch js/Logger.js (token redaction)
    if let Some(bytes) = archive.read_file_if_exists("js/Logger.js")? {
        let src = String::from_utf8_lossy(&bytes);
        let (patched, changed) = patcher::patch_logger(&src, opts);
        if changed {
            overrides.push(("js/Logger.js".to_string(), patched.into_bytes()));
            println!("[OK] Patched js/Logger.js (redact live tokens in system.log)");
        }
    }

    // 7) Compute optional --slim pruning list
    let pruned: BTreeSet<String> = if opts.slim {
        let p = archive.compute_slim_prune_list();
        if let Some(bytes) = archive.read_file_if_exists("dist/index.html")? {
            let src = String::from_utf8_lossy(&bytes);
            let (patched, n) = patcher::patch_index_html_slim(&src, opts);
            if n > 0 {
                overrides.push(("dist/index.html".to_string(), patched.into_bytes()));
                println!("[OK] Patched dist/index.html (removed {n} ES5 nomodule script tags)");
            }
        }
        p
    } else {
        BTreeSet::new()
    };

    // 8) Patch renderer bundles (mute TGC.log, self-profile & friends cache, VK dual-token)
    let bundles = archive.find_files_matching(|p| {
        p.starts_with("dist/main-es") && p.ends_with(".js") && !pruned.contains(p)
    });
    for bundle_path in bundles {
        if let Ok(b) = archive.read_file(&bundle_path) {
            let src = String::from_utf8_lossy(&b);
            let (patched, st) = patcher::patch_renderer_bundle(&src, opts);
            if st.log_muted
                || st.self_profile_cached
                || st.friends_cached
                || st.vk_friends_token
            {
                overrides.push((bundle_path.clone(), patched.into_bytes()));
                let mut tags = Vec::new();
                if st.log_muted {
                    tags.push("mute TGC.log".to_string());
                }
                if st.self_profile_cached {
                    tags.push("self-profile local".to_string());
                }
                if st.friends_cached {
                    tags.push("friends 2m cache".to_string());
                }
                if st.vk_friends_token {
                    tags.push("vk dual-token friends".to_string());
                }
                println!("[OK] Patched {bundle_path} ({})", tags.join(", "));
            }
        }
    }

    let stats = archive.repack_with_overrides_and_prune(&overrides, &pruned, asar_path)?;
    println!(
        "[OK] Wrote {} ({} MB -> {} MB | {} files kept, {} pruned | header {} MB)",
        asar_path.display(),
        fmt_mb(orig_size),
        fmt_mb(stats.bytes_written),
        stats.files_kept,
        stats.files_pruned,
        fmt_mb(stats.header_json_bytes as u64)
    );

    if !opts.dev_skip("mms") {
        platform::apply_mms_cfg(!opts.no_gc_tuning, &opts.dev_mms_drop, &opts.dev_mms_set);
    }
    if !opts.dev_skip("gpu-pref") {
        platform::apply_windows_gpu_pref(asar_path);
    }
    platform::resign_macos_bundle(asar_path);

    if make_shortcut {
        let p = platform::create_direct_shortcut(asar_path)?;
        println!("[OK] Created direct shortcut: {}", p.display());
    }

    println!();
    println!("Done! Launch Tortuga Game Club normally.");
    println!("Tips: --status (inspect), --slim (shrink app.asar), --shortcut (skip launcher), --restore (undo)");
    Ok(())
}
