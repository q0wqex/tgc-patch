mod asar;
mod json;
mod patcher;
mod platform;
mod tui;
mod updater;

use asar::AsarArchive;
use patcher::PatchOptions;
use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn print_help() {
    println!("tgc-patch v{VERSION} — Optimizations & fixes for Tortuga Game Club");
    println!();
    println!("USAGE:");
    println!("  tgc-patch [OPTIONS]");
    println!();
    println!("By default, --cli (-cli) applies ALL recommended optimizations.");
    println!("Pass --no-<feature> (or -no-<feature>) to exclude specific ones.");
    println!();
    println!("MODES:");
    println!("  --tui, --gui           Open interactive terminal interface (default with no args)");
    println!("  --cli, -cli            Apply recommended patch in terminal");
    println!("  --status               Show current patch status and cache stats");
    println!("  --restore              Restore original app.asar from app.asar.bak and revert tweaks");
    println!("  --clear-cache          Remove SwfFastCache folder");
    println!("  --shortcut             Create a direct Avataria desktop shortcut (app=1)");
    println!("  --check-update         Check GitHub Releases for a newer version");
    println!("  --update               Download and install the latest version from GitHub");
    println!("  --asar <PATH>          Custom path to Tortuga Game Club app.asar");
    println!("  -h, --help             Show this help");
    println!();
    println!("DISABLE OPTIONS (all enabled by default):");
    println!("  --no-slim              Do not strip unused dev node_modules & ES5 bundles");
    println!("  --no-close-tgc         Do not automatically close running Tortuga Game Club");
    println!("  --no-http2             Use HTTP/1.1 keep-alive instead of HTTP/2 multiplexing");
    println!("  --no-auto-priority     Disable automatic Flash / GPU process priority boost");
    println!("  --no-gc-tuning         Do not write Flash GCOption lines to mms.cfg (stock GC)");
    println!("  Developer (TUI: press ` or ё to open the Dev tab):");
    println!("  --dev-skip=ID1,ID2     Skip patch stages (mms,gpu-pref,gpu-switches,cache-v2,ipc,updater-js,bigbrother,");
    println!("                         http-service,logger,index-html,renderer-log,renderer-selfprofile,renderer-friends,");
    println!("                         breakpad-logging,gpu-raster,gpu-occlusion)");
    println!("  --dev-mms-drop=K1,K2   Omit these mms.cfg keys (e.g. CacheSizeBindings,CacheSizeMetadata,AS3OSR)");
    println!("  --dev-mms-set=K=V      Add/override an mms.cfg line (repeatable), e.g. GCOption=-memlimit=1500");
    println!("  --no-hide-launcher     Keep launcher window visible during gameplay");
    println!("  --no-quiet-updater     Keep 6-minute background auto-updater polling");
    println!("  --no-dpi               Do not force device-scale-factor=1");
    println!("  --no-vk-friends-token  Do not add separate VK friends token fix");
    println!("  --no-lite-drones       Keep full VipDrone.swf animations (disable lite drones)");
    println!("  --no-fix-swf-timers    Disable SWF setTimeout leak, fork-bomb & avatar cache (100->6) fixes");
    println!();
    println!("OPTIONAL (disabled by default):");
    println!("  --hide-info-notifs     Alias: hide info-only notification categories");
    println!("  --mute-notifs <LIST>   Comma-separated categories to mute (login,request_sent,invite_result,");
    println!("                         friend_help,gifts,shop,fortune_jackpot,events_created,vip,clan,");
    println!("                         social_status,mail_gifts,activities,fun_pranks,pets,rent,craft,");
    println!("                         fireworks,events_info,moderation,snowballs,rate_limit,misc)");
    println!("  --editable-transfer    Allow typing numbers directly in resource transfer fields");
    println!();
    println!("LEGACY ALIASES:");
    println!("  --slim, --close-tgc, --vk-friends-token, --keep-dpi, --keep-wmode,");
    println!("  --no-wmode (no-op, transparent is default), --keep-launcher, --keep-updater");
}

fn dir_stats(dir: &Path) -> (usize, u64) {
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

fn read_tgc_version(archive: &mut AsarArchive) -> String {
    if let Ok(Some(bytes)) = archive.read_file_if_exists("package.json") {
        if let Ok(val) = json::from_slice(&bytes) {
            if let Some(v) = val.get("version").and_then(|v| v.as_str()) {
                return v.to_string();
            }
        }
    }
    "unknown".to_string()
}

fn fmt_mb(bytes: u64) -> String {
    let hundredths = (bytes.saturating_mul(100).saturating_add(524_288)) / 1_048_576;
    format!("{}.{:02}", hundredths / 100, hundredths % 100)
}

fn extract_js_array_items(src: &str, marker: &str) -> Vec<String> {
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

/// CLI options of this run that describe the applied patch set (stored in main.js).
fn recorded_args() -> Vec<String> {
    let mut out = Vec::new();
    let mut it = env::args().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--asar" | "-asar" => {
                it.next();
            }
            "--cli" | "-cli" | "--tui" | "-tui" | "--gui" | "-gui" | "--shortcut" | "-shortcut" => {}
            _ => out.push(a),
        }
    }
    out
}

fn print_status(asar_path: &Path) {    let bak_path = asar_path.with_extension("asar.bak");
    println!("=== tgc-patch v{VERSION} — Status ===");
    println!("app.asar: {}", asar_path.display());
    if let Ok(size) = fs::metadata(asar_path).map(|m| m.len()) {
        println!("ASAR size: {} MB", fmt_mb(size));
    }

    match AsarArchive::open(asar_path) {
        Ok(mut ar) => {
            let ver = read_tgc_version(&mut ar);
            let main_js = ar
                .read_file("main.js")
                .map(|b| String::from_utf8_lossy(&b).into_owned())
                .unwrap_or_default();
            let patched = patcher::is_patched_main_js(&main_js);
            println!("TGC version: {ver}");
            println!(
                "Patch state: {}",
                if patched {
                    "PATCHED"
                } else {
                    "ORIGINAL / UNPATCHED"
                }
            );
            if patched {
                match patcher::extract_applied_args(&main_js) {
                    Some(a) if a.is_empty() => println!("Applied args: (none)"),
                    Some(a) => println!("Applied args: {}", a.join(" ")),
                    None => println!("Applied args: unknown"),
                }
                let h2 = main_js.contains("TURBO_USE_HTTP2 = true");
                let prio = !cfg!(target_os = "macos") && main_js.contains("TURBO_AUTO_PRIO = true");
                let dpi = !cfg!(target_os = "macos") && main_js.contains("force-device-scale-factor");
                let lite_drones = main_js.contains("TURBO_LITE_DRONES = true");
                let fix_swf_timers = main_js.contains("TURBO_FIX_SWF_TIMERS = true");
                let mute_notifs = extract_js_array_items(&main_js, "TURBO_MUTE_NOTIFS = new Set(");
                let hide_info_notifs = !mute_notifs.is_empty();
                let editable_transfer = main_js.contains("TURBO_EDITABLE_TRANSFER = true");
                let gpu_profile =
                    if cfg!(target_os = "macos") && main_js.contains("process.platform !== 'darwin'")
                    {
                        "macOS-safe"
                    } else {
                        "GPU-perf"
                    };
                let notifs_str = if hide_info_notifs {
                    mute_notifs.join(",")
                } else {
                    "none".to_string()
                };
                println!(
                    "  Profile: {gpu_profile} | HTTP/2: {h2} | Auto-priority: {prio} | Scale=1: {dpi} | Lite drones: {lite_drones} | Fix SWF timers: {fix_swf_timers} | Mute notifs: {notifs_str} | Editable transfer: {editable_transfer}"
                );
            }
        }
        Err(e) => println!("Could not inspect app.asar: {e}"),
    }

    println!(
        "Backup: {}",
        if bak_path.is_file() {
            let sz = fs::metadata(&bak_path).map(|m| m.len()).unwrap_or(0);
            format!("{} ({} MB)", bak_path.display(), fmt_mb(sz))
        } else {
            "none".to_string()
        }
    );

    if let Some(mms) = platform::mms_cfg_path() {
        println!(
            "mms.cfg: {}",
            if mms.is_file() {
                mms.display().to_string()
            } else {
                "not present".to_string()
            }
        );
    }

    if let Some(cdir) = platform::cache_dir() {
        if cdir.is_dir() {
            let (f, b) = dir_stats(&cdir);
            println!(
                "SwfFastCache: {} ({f} files, {} MB)",
                cdir.display(),
                fmt_mb(b)
            );
        } else {
            println!("SwfFastCache: not created yet");
        }
    }
}

fn pause_if_double_clicked(no_args: bool) {
    if no_args && platform::should_pause_on_exit() {
        print!("\nPress Enter to exit...");
        let _ = io::stdout().flush();
        let mut line = String::new();
        let _ = io::stdin().lock().read_line(&mut line);
    }
}

fn run() -> Result<(), String> {
    let args: Vec<String> = env::args().collect();

    let mut asar_arg: Option<PathBuf> = None;
    let mut restore = false;
    let mut clear_cache = false;
    let mut show_status = false;
    let mut make_shortcut = false;
    let mut check_update = false;
    let mut do_update = false;
    // Recommended-by-default CLI model: all optimizations ON unless excluded with --no-* / -no-*.
    let mut slim = true;
    let mut close_tgc = true;
    let mut vk_friends_token = true;
    let mut keep_dpi = false;
    let mut keep_launcher = false;
    let mut keep_updater = false;
    let mut no_http2 = false;
    let mut no_auto_priority = false;
    let mut no_gc_tuning = false;
    let mut dev_mms_drop: Vec<String> = Vec::new();
    let mut dev_mms_set: Vec<String> = Vec::new();
    let mut dev_skip: Vec<String> = Vec::new();
    let mut no_lite_drones = false;
    let mut no_fix_swf_timers = false;
    let mut mute_notifs: BTreeSet<String> = BTreeSet::new();
    let mut editable_transfer = false;
    let mut patch_flag_seen = false;
    let mut i = 1;
    while i < args.len() {
        let raw = args[i].as_str();
        let norm = raw
            .strip_prefix("--")
            .or_else(|| raw.strip_prefix('-'))
            .unwrap_or(raw);
        match norm {
            "restore" => restore = true,
            "clear-cache" => clear_cache = true,
            "status" => show_status = true,
            "shortcut" => make_shortcut = true,
            "check-update" => check_update = true,
            "update" => do_update = true,
            "cli" => patch_flag_seen = true,
            "tui" | "gui" => {}
            // Opt-out flags (both `--no-*` and `-no-*`, plus legacy `--keep-*` aliases)
            "no-slim" => {
                slim = false;
                patch_flag_seen = true;
            }
            "no-close-tgc" => close_tgc = false,
            "no-dpi" | "keep-dpi" => {
                keep_dpi = true;
                patch_flag_seen = true;
            }
            "no-wmode" | "keep-wmode" => {
                // No-op: wmode="transparent" is now always preserved (wmode="direct" leaks GPU memory).
                patch_flag_seen = true;
            }
            "no-hide-launcher" | "keep-launcher" => {
                keep_launcher = true;
                patch_flag_seen = true;
            }
            "no-quiet-updater" | "keep-updater" => {
                keep_updater = true;
                patch_flag_seen = true;
            }
            "no-http2" => {
                no_http2 = true;
                patch_flag_seen = true;
            }
            "no-gc-tuning" => {
                no_gc_tuning = true;
                patch_flag_seen = true;
            }
            "no-auto-priority" => {
                no_auto_priority = true;
                patch_flag_seen = true;
            }
            "no-vk-friends-token" => {
                vk_friends_token = false;
                patch_flag_seen = true;
            }
            "no-lite-drones" => {
                no_lite_drones = true;
                patch_flag_seen = true;
            }
            "no-fix-swf-timers" => {
                no_fix_swf_timers = true;
                patch_flag_seen = true;
            }
            "hide-info-notifs" => {
                for cat in patcher::INFO_ONLY_NOTIF_CATS {
                    mute_notifs.insert((*cat).to_string());
                }
                patch_flag_seen = true;
            }
            "no-hide-info-notifs" => {
                mute_notifs.clear();
                patch_flag_seen = true;
            }
                        s if s.starts_with("dev-skip=") => {
                dev_skip.extend(
                    s["dev-skip=".len()..]
                        .split(',')
                        .map(|x| x.trim().to_string())
                        .filter(|x| !x.is_empty()),
                );
                patch_flag_seen = true;
            }
            s if s.starts_with("dev-mms-drop=") => {
                dev_mms_drop.extend(
                    s["dev-mms-drop=".len()..]
                        .split(',')
                        .map(|x| x.trim().to_string())
                        .filter(|x| !x.is_empty()),
                );
                patch_flag_seen = true;
            }
            s if s.starts_with("dev-mms-set=") => {
                let v = s["dev-mms-set=".len()..].trim();
                if v.contains('=') {
                    dev_mms_set.push(v.to_string());
                }
                patch_flag_seen = true;
            }
            s if s.starts_with("mute-notifs=") => {
                mute_notifs.clear();
                for part in s["mute-notifs=".len()..].split(',') {
                    let c = part.trim();
                    if patcher::ALL_NOTIF_CATS.contains(&c) {
                        mute_notifs.insert(c.to_string());
                    } else if !c.is_empty() {
                        eprintln!("[WARN] Unknown notification category ignored: {c}");
                    }
                }
                patch_flag_seen = true;
            }
            "mute-notifs" => {
                mute_notifs.clear();
                if let Some(val) = args.get(i + 1) {
                    for part in val.split(',') {
                        let c = part.trim();
                        if patcher::ALL_NOTIF_CATS.contains(&c) {
                            mute_notifs.insert(c.to_string());
                        } else if !c.is_empty() {
                            eprintln!("[WARN] Unknown notification category ignored: {c}");
                        }
                    }
                    i += 1;
                }
                patch_flag_seen = true;
            }
            "editable-transfer" => {
                editable_transfer = true;
                patch_flag_seen = true;
            }
            "no-editable-transfer" => {
                editable_transfer = false;
                patch_flag_seen = true;
            }
            // Legacy opt-in aliases (kept for backwards compatibility)
            "slim" => {
                slim = true;
                patch_flag_seen = true;
            }
            "close-tgc" => close_tgc = true,
            "vk-friends-token" => {
                vk_friends_token = true;
                patch_flag_seen = true;
            }
            "asar" => {
                if let Some(p) = args.get(i + 1) {
                    asar_arg = Some(PathBuf::from(p));
                    i += 1;
                }
            }
            "h" | "help" => {
                print_help();
                return Ok(());
            }
            _ => {
                eprintln!("[WARN] Unknown flag ignored: {raw}");
            }
        }
        i += 1;
    }

    if check_update {
        match updater::check_for_update()? {
            Some(info) => {
                println!(
                    "[UPDATE] Available: v{} (current: v{}). Run --update to install.",
                    info.version, VERSION
                );
            }
            None => {
                println!("[OK] Already up to date: v{VERSION}");
            }
        }
        return Ok(());
    }

    if do_update {
        match updater::perform_update()? {
            Some(_) => {}
            None => {
                println!("[OK] Already up to date: v{VERSION}");
            }
        }
        return Ok(());
    }

    if clear_cache {
        if let Some(cdir) = platform::cache_dir() {
            if cdir.exists() {
                fs::remove_dir_all(&cdir).map_err(|e| format!("Failed to clear cache: {e}"))?;
                println!("[OK] Cleared cache: {}", cdir.display());
            } else {
                println!("[INFO] Cache folder does not exist: {}", cdir.display());
            }
        }
        if !restore && !show_status && !make_shortcut && !patch_flag_seen {
            return Ok(());
        }
    }

    let asar_path = match asar_arg.or_else(platform::default_asar_path) {
        Some(p) if p.is_file() => p,
        Some(p) => return Err(format!("app.asar not found: {}", p.display())),
        None => {
            return Err(
                "Could not locate Tortuga Game Club app.asar. Pass --asar <PATH>.".to_string(),
            )
        }
    };

    if show_status {
        print_status(&asar_path);
        return Ok(());
    }

    if make_shortcut && !restore && !patch_flag_seen && !clear_cache {
        let p = platform::create_direct_shortcut(&asar_path)?;
        println!("[OK] Created direct shortcut: {}", p.display());
        return Ok(());
    }

    let bak_path = asar_path.with_extension("asar.bak");

    if close_tgc {
        platform::close_tgc(&asar_path);
    }

    if restore {
        if !bak_path.is_file() {
            return Err(format!("Backup not found: {}", bak_path.display()));
        }
        AsarArchive::check_writable(&asar_path)?;
        fs::copy(&bak_path, &asar_path).map_err(|e| format!("Failed to restore app.asar: {e}"))?;
        println!(
            "[OK] Restored {} from {}",
            asar_path.display(),
            bak_path.display()
        );
        platform::restore_mms_cfg();
        platform::restore_windows_gpu_pref(&asar_path);
        platform::resign_macos_bundle(&asar_path);
        println!("Done! Tortuga Game Club is back to original.");
        return Ok(());
    }

    println!("=== tgc-patch v{VERSION} ===");
    println!("Target: {}", asar_path.display());
    {
        let mut disabled = Vec::new();
        if !slim {
            disabled.push("slim");
        }
        if !close_tgc {
            disabled.push("close-tgc");
        }
        if no_http2 {
            disabled.push("http2");
        }
        if no_gc_tuning {
            disabled.push("gc-tuning");
        }
        if no_auto_priority && !cfg!(target_os = "macos") {
            disabled.push("auto-priority");
        }
        if keep_launcher {
            disabled.push("hide-launcher");
        }
        if keep_updater {
            disabled.push("quiet-updater");
        }
        if keep_dpi && !cfg!(target_os = "macos") {
            disabled.push("dpi");
        }
        if !vk_friends_token {
            disabled.push("vk-friends-token");
        }
        if no_lite_drones {
            disabled.push("lite-drones");
        }
        if no_fix_swf_timers {
            disabled.push("fix-swf-timers");
        }
        let mut extras: Vec<String> = Vec::new();
        if !mute_notifs.is_empty() {
            let list: Vec<&str> = mute_notifs.iter().map(|s| s.as_str()).collect();
            extras.push(format!("mute-notifs={}", list.join(",")));
        }
        if editable_transfer {
            extras.push("editable-transfer".to_string());
        }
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
    AsarArchive::check_writable(&asar_path)?;

    // Anti-downgrade backup check: if current app.asar is unpatched (e.g. after a TGC update),
    // refresh app.asar.bak from the current app.asar instead of rolling back to an older version!
    if !bak_path.is_file() {
        fs::copy(&asar_path, &bak_path)
            .map_err(|e| format!("Failed to create backup {}: {e}", bak_path.display()))?;
        println!("[OK] Backup created: {}", bak_path.display());
    } else {
        let updated_ver = match AsarArchive::open(&asar_path) {
            Ok(mut cur_ar) => match cur_ar.read_file("main.js") {
                Ok(b) if !patcher::is_patched_main_js(&String::from_utf8_lossy(&b)) => {
                    Some(read_tgc_version(&mut cur_ar))
                }
                _ => None,
            },
            Err(_) => None,
        };
        if let Some(cur_ver) = updated_ver {
            fs::copy(&asar_path, &bak_path)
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

    if !dev_skip.is_empty() {
        println!("[DEV] skipping stages: {}", dev_skip.join(", "));
    }
    patcher::set_dev_skip(dev_skip.clone());
    let opts = PatchOptions {
        keep_dpi,
        keep_launcher,
        keep_updater,
        no_http2,
        no_auto_priority,
        vk_friends_token,
        no_lite_drones,
        no_fix_swf_timers,
        mute_notifs: mute_notifs.iter().cloned().collect(),
        editable_transfer,
    };

    let mut overrides: Vec<(String, Vec<u8>)> = Vec::new();

    // 1) Patch main.js
    let main_bytes = archive.read_file("main.js")?;
    let main_src = String::from_utf8_lossy(&main_bytes);
    let mut patched_main = patcher::patch_main_js(&main_src, &opts)?;
    patched_main.push_str(&patcher::args_marker(&recorded_args()));
    overrides.push(("main.js".to_string(), patched_main.into_bytes()));
    println!(
        "[OK] Patched main.js (Cache v2 [swf/abz/zip/avatars/SWR/ETag]{}{}{}{}{}{} + {})",
        if no_http2 { " + h1" } else { " + h2" },
        if no_auto_priority || cfg!(target_os = "macos") {
            ""
        } else {
            " + auto-prio"
        },
        if keep_dpi || cfg!(target_os = "macos") {
            ""
        } else {
            " + scale=1"
        },
        if no_lite_drones { "" } else { " + lite-drones" },
        if no_fix_swf_timers { "" } else { " + fix-swf-timers" },
        if !mute_notifs.is_empty() {
            format!(" + mute-notifs({})", mute_notifs.len())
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
        let (patched, n) = patcher::patch_ipc_controller(&src, &opts);
        if n > 0 {
            overrides.push(("js/ipc/IpcController.js".to_string(), patched.into_bytes()));
            println!(
                "[OK] Patched js/ipc/IpcController.js (game bgThrottling=false, skip game FCM, quiet IPC logs{})",
                if keep_launcher {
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
        let (patched, changed) = patcher::patch_update_handler(&src, &opts);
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
        let (patched, changed) = patcher::patch_big_brother(&src);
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
        let (patched, changed) = patcher::patch_http_service(&src);
        if changed {
            overrides.push(("js/net/HttpService.js".to_string(), patched.into_bytes()));
            println!("[OK] Patched js/net/HttpService.js (O(N) Buffer.concat + resp error handling)");
        }
    }

    // 6) Patch js/Logger.js (token redaction)
    if let Some(bytes) = archive.read_file_if_exists("js/Logger.js")? {
        let src = String::from_utf8_lossy(&bytes);
        let (patched, changed) = patcher::patch_logger(&src);
        if changed {
            overrides.push(("js/Logger.js".to_string(), patched.into_bytes()));
            println!("[OK] Patched js/Logger.js (redact live tokens in system.log)");
        }
    }

    // 7) Compute optional --slim pruning list
    let pruned: BTreeSet<String> = if slim {
        let p = archive.compute_slim_prune_list();
        if let Some(bytes) = archive.read_file_if_exists("dist/index.html")? {
            let src = String::from_utf8_lossy(&bytes);
            let (patched, n) = patcher::patch_index_html_slim(&src);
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
            let (patched, st) = patcher::patch_renderer_bundle(&src, &opts);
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

    let stats = archive.repack_with_overrides_and_prune(&overrides, &pruned, &asar_path)?;
    println!(
        "[OK] Wrote {} ({} MB -> {} MB | {} files kept, {} pruned | header {} MB)",
        asar_path.display(),
        fmt_mb(orig_size),
        fmt_mb(stats.bytes_written),
        stats.files_kept,
        stats.files_pruned,
        fmt_mb(stats.header_json_bytes as u64)
    );

    if !patcher::dev_skip("mms") {
        platform::apply_mms_cfg(!no_gc_tuning, &dev_mms_drop, &dev_mms_set);
    }
    if !patcher::dev_skip("gpu-pref") {
        platform::apply_windows_gpu_pref(&asar_path);
    }
    platform::resign_macos_bundle(&asar_path);

    if make_shortcut {
        let p = platform::create_direct_shortcut(&asar_path)?;
        println!("[OK] Created direct shortcut: {}", p.display());
    }

    println!();
    println!("Done! Launch Tortuga Game Club normally.");
    println!("Tips: --status (inspect), --slim (shrink app.asar), --shortcut (skip launcher), --restore (undo)");
    Ok(())
}

fn main() {
    updater::cleanup_old_binary();
    let want_tui = env::args()
        .skip(1)
        .any(|a| matches!(a.as_str(), "--tui" | "-tui" | "--gui" | "-gui"))
        || (env::args().len() == 1 && tui::available());
    if want_tui {
        if let Err(e) = tui::run() {
            eprintln!("[ERR] {e}");
            std::process::exit(1);
        }
        return;
    }
    let no_args = env::args().len() == 1;
    let code = match run() {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("[ERR] {e}");
            1
        }
    };
    pause_if_double_clicked(no_args);
    if code != 0 {
        std::process::exit(code);
    }
}
