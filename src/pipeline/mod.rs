pub mod steps;

pub use steps::{run_phase, PatchContext, StepPhase, StepReport, ALL_STEPS};

use crate::asar::AsarArchive;
use crate::json;
use crate::options::PatchOptions;
use crate::{patcher, platform, VERSION};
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
    pub bridge: bool,
    pub bak_path: PathBuf,
    pub bak_size: Option<u64>,
    pub mms_path: Option<PathBuf>,
    pub mms_exists: bool,
    pub cache_dir: Option<PathBuf>,
    pub cache_files: usize,
    pub cache_bytes: u64,
}

pub fn stdout_log(line: &str) {
    println!("{line}");
}

pub fn resolve_asar_path(custom: Option<&Path>) -> Result<PathBuf, String> {
    match custom.map(Path::to_path_buf).or_else(platform::default_asar_path) {
        Some(p) if p.is_file() => Ok(p),
        Some(p) => Err(format!("app.asar not found: {}", p.display())),
        None => Err(
            "Could not locate Tortuga Game Club app.asar. Pass --asar <PATH>.".to_string(),
        ),
    }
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
        bridge: false,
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
                report.bridge = main_js.contains("TURBO_BRIDGE = true");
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

pub fn emit_status(report: &StatusReport, log: &mut dyn FnMut(&str)) {
    log(&format!("=== tgc-patch v{VERSION} — Status ==="));
    log(&format!("app.asar: {}", report.asar_path.display()));
    if let Some(size) = report.asar_size {
        log(&format!("ASAR size: {} MB", fmt_mb(size)));
    }

    if let Some(e) = &report.inspect_error {
        log(&format!("Could not inspect app.asar: {e}"));
    } else {
        log(&format!("TGC version: {}", report.tgc_version));
        log(&format!(
            "Patch state: {}",
            if report.patched {
                "PATCHED"
            } else {
                "ORIGINAL / UNPATCHED"
            }
        ));
        if report.patched {
            match &report.applied_args {
                Some(a) if a.is_empty() => log("Applied args: (none)"),
                Some(a) => log(&format!("Applied args: {}", a.join(" "))),
                None => log("Applied args: unknown"),
            }
            let notifs_str = if !report.mute_notifs.is_empty() {
                report.mute_notifs.join(",")
            } else {
                "none".to_string()
            };
            log(&format!(
                "  Profile: {} | HTTP/2: {} | Auto-priority: {} | Scale=1: {} | Lite drones: {} | Fix SWF timers: {} | Mute notifs: {} | Editable transfer: {} | Bridge: {}",
                report.gpu_profile,
                report.http2,
                report.auto_priority,
                report.scale_1,
                report.lite_drones,
                report.fix_swf_timers,
                notifs_str,
                report.editable_transfer,
                report.bridge
            ));
        }
    }

    log(&format!(
        "Backup: {}",
        match report.bak_size {
            Some(sz) => format!("{} ({} MB)", report.bak_path.display(), fmt_mb(sz)),
            None => "none".to_string(),
        }
    ));

    if let Some(mms) = &report.mms_path {
        log(&format!(
            "mms.cfg: {}",
            if report.mms_exists {
                mms.display().to_string()
            } else {
                "not present".to_string()
            }
        ));
    }

    if let Some(cdir) = &report.cache_dir {
        if cdir.is_dir() {
            log(&format!(
                "SwfFastCache: {} ({} files, {} MB)",
                cdir.display(),
                report.cache_files,
                fmt_mb(report.cache_bytes)
            ));
        } else {
            log("SwfFastCache: not created yet");
        }
    }
}

pub fn clear_cache(log: &mut dyn FnMut(&str)) -> Result<(), String> {
    if let Some(cdir) = platform::cache_dir() {
        if cdir.exists() {
            fs::remove_dir_all(&cdir).map_err(|e| format!("Failed to clear cache: {e}"))?;
            log(&format!("[OK] Cleared cache: {}", cdir.display()));
        } else {
            log(&format!(
                "[INFO] Cache folder does not exist: {}",
                cdir.display()
            ));
        }
    }
    Ok(())
}

pub fn restore_backup(
    asar_path: &Path,
    close_tgc: bool,
    log: &mut dyn FnMut(&str),
) -> Result<(), String> {
    let bak_path = asar_path.with_extension("asar.bak");
    if close_tgc {
        platform::close_tgc(asar_path, log);
    }
    if !bak_path.is_file() {
        return Err(format!("Backup not found: {}", bak_path.display()));
    }
    AsarArchive::check_writable(asar_path)?;
    fs::copy(&bak_path, asar_path).map_err(|e| format!("Failed to restore app.asar: {e}"))?;
    log(&format!(
        "[OK] Restored {} from {}",
        asar_path.display(),
        bak_path.display()
    ));
    platform::restore_mms_cfg(log);
    platform::restore_windows_gpu_pref(asar_path, log);
    platform::resign_macos_bundle(asar_path, log);
    log("Done! Tortuga Game Club is back to original.");
    Ok(())
}

pub fn apply_patch(
    asar_path: &Path,
    opts: &PatchOptions,
    recorded_args: &[String],
    make_shortcut: bool,
    log: &mut dyn FnMut(&str),
) -> Result<Vec<StepReport>, String> {
    let bak_path = asar_path.with_extension("asar.bak");
    if opts.close_tgc {
        platform::close_tgc(asar_path, log);
    }

    log(&format!("=== tgc-patch v{} ===", VERSION));
    log(&format!("Target: {}", asar_path.display()));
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
                log(&format!(
                    "[INFO] Preset: recommended (all 8 macOS optimizations enabled){extra}"
                ));
            } else {
                log(&format!(
                    "[INFO] Preset: recommended (all 10 optimizations enabled){extra}"
                ));
            }
        } else {
            log(&format!(
                "[INFO] Preset: recommended minus [{}]{extra}",
                disabled.join(", ")
            ));
        }
    }

    // Pre-flight check: make sure Tortuga Game Club isn't locking app.asar before copying.
    AsarArchive::check_writable(asar_path)?;

    // Anti-downgrade backup check: if current app.asar is unpatched (e.g. after a TGC update),
    // refresh app.asar.bak from the current app.asar instead of rolling back to an older version!
    if !bak_path.is_file() {
        fs::copy(asar_path, &bak_path)
            .map_err(|e| format!("Failed to create backup {}: {e}", bak_path.display()))?;
        log(&format!("[OK] Backup created: {}", bak_path.display()));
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
            log(&format!(
                "[INFO] Detected updated/unpatched app.asar (v{cur_ver}) — refreshed app.asar.bak"
            ));
        } else {
            log(&format!(
                "[INFO] Re-applying patch cleanly from backup: {}",
                bak_path.display()
            ));
        }
    }

    let orig_size = fs::metadata(&bak_path).map(|m| m.len()).unwrap_or(0);
    let mut archive = AsarArchive::open(&bak_path)?;
    let tgc_ver = read_tgc_version(&mut archive);
    log(&format!("[INFO] Tortuga Game Club version: {tgc_ver}"));

    if !opts.dev_skip.is_empty() {
        log(&format!(
            "[DEV] skipping stages: {}",
            opts.dev_skip.join(", ")
        ));
    }

    let mut ctx = PatchContext {
        asar_path,
        archive: Some(&mut archive),
        opts,
        recorded_args,
        make_shortcut,
        overrides: Vec::new(),
        pruned: BTreeSet::new(),
    };

    let mut reports = run_phase(ALL_STEPS, StepPhase::Asar, &mut ctx, log)?;
    let overrides = ctx.overrides;
    let pruned = ctx.pruned;

    let stats = archive.repack_with_overrides_and_prune(&overrides, &pruned, asar_path)?;
    log(&format!(
        "[OK] Wrote {} ({} MB -> {} MB | {} files kept, {} pruned | header {} MB)",
        asar_path.display(),
        fmt_mb(orig_size),
        fmt_mb(stats.bytes_written),
        stats.files_kept,
        stats.files_pruned,
        fmt_mb(stats.header_json_bytes as u64)
    ));

    let mut sys_ctx = PatchContext {
        asar_path,
        archive: None,
        opts,
        recorded_args,
        make_shortcut,
        overrides,
        pruned,
    };
    reports.extend(run_phase(ALL_STEPS, StepPhase::System, &mut sys_ctx, log)?);

    log("");
    log("Done! Launch Tortuga Game Club normally.");
    log("Tips: --status (inspect), --slim (shrink app.asar), --shortcut (skip launcher), --restore (undo)");
    Ok(reports)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emit_status_formats_patched_and_unpatched_reports() {
        let mut patched = StatusReport {
            asar_path: PathBuf::from("app.asar"),
            asar_size: Some(2 * 1_048_576),
            inspect_error: None,
            tgc_version: "1.28.2".to_string(),
            patched: true,
            applied_args: Some(vec!["--no-slim".to_string()]),
            gpu_profile: "GPU-perf",
            http2: true,
            auto_priority: true,
            scale_1: true,
            lite_drones: true,
            fix_swf_timers: true,
            mute_notifs: vec!["login".to_string()],
            editable_transfer: false,
            bridge: false,
            bak_path: PathBuf::from("app.asar.bak"),
            bak_size: Some(1_048_576),
            mms_path: None,
            mms_exists: false,
            cache_dir: None,
            cache_files: 0,
            cache_bytes: 0,
        };
        let mut lines = Vec::new();
        emit_status(&patched, &mut |l| lines.push(l.to_string()));
        assert!(lines.iter().any(|l| l == "TGC version: 1.28.2"));
        assert!(lines.iter().any(|l| l == "Patch state: PATCHED"));
        assert!(lines.iter().any(|l| l == "Applied args: --no-slim"));
        assert!(lines.iter().any(|l| l.contains("Mute notifs: login")));

        patched.patched = false;
        patched.applied_args = None;
        lines.clear();
        emit_status(&patched, &mut |l| lines.push(l.to_string()));
        assert!(lines.iter().any(|l| l == "Patch state: ORIGINAL / UNPATCHED"));
        assert!(!lines.iter().any(|l| l.starts_with("Applied args:")));
    }
}
