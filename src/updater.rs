//! Zero-dependency GitHub Releases self-updater for `q0wqex/tgc-patch`.
//! Uses the OS built-in `curl` (Schannel on Windows 10/11, LibreSSL on macOS),
//! parses the response with `crate::json`, verifies executable magic bytes and
//! optional SHA-256 `digest` from the GitHub API, and replaces the binary safely.

use crate::json::{self, Value};
use std::env;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const REPO: &str = "q0wqex/tgc-patch";
const LATEST_API_URL: &str = "https://api.github.com/repos/q0wqex/tgc-patch/releases/latest";
const JSDELIVR_MANIFEST_URL: &str = "https://cdn.jsdelivr.net/gh/q0wqex/tgc-patch@cdn/latest.json";
const ALLOWED_GITHUB_DL_PREFIX: &str = "https://github.com/q0wqex/tgc-patch/releases/download/";
const ALLOWED_JSDELIVR_DL_PREFIX: &str = "https://cdn.jsdelivr.net/gh/q0wqex/tgc-patch@cdn/";
const MIN_BINARY_BYTES: u64 = 50_000;

pub struct UpdateInfo {
    pub version: String,
    pub download_urls: Vec<String>,
    pub sha256: Option<String>,
}

/// Silently removes `<exe>.old` left behind after a Windows self-update.
pub fn cleanup_old_binary() {
    if let Ok(exe) = env::current_exe() {
        let old = old_path_for(&exe);
        if old.is_file() {
            let _ = fs::remove_file(old);
        }
    }
}

fn old_path_for(exe: &Path) -> PathBuf {
    let mut name = exe.file_name().unwrap_or_default().to_os_string();
    name.push(".old");
    exe.with_file_name(name)
}

fn tmp_path_for(exe: &Path) -> PathBuf {
    let mut name = exe.file_name().unwrap_or_default().to_os_string();
    name.push(".new");
    exe.with_file_name(name)
}

fn expected_asset_name() -> Option<&'static str> {
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    {
        Some("tgc-patch-windows-x86_64.exe")
    }
    #[cfg(all(target_os = "windows", target_arch = "x86"))]
    {
        Some("tgc-patch-windows-x86.exe")
    }
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        Some("tgc-patch-macos-aarch64")
    }
    #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
    {
        Some("tgc-patch-macos-x86_64")
    }
    #[cfg(not(any(
        all(target_os = "windows", target_arch = "x86_64"),
        all(target_os = "windows", target_arch = "x86"),
        all(target_os = "macos", target_arch = "aarch64"),
        all(target_os = "macos", target_arch = "x86_64"),
    )))]
    {
        None
    }
}

fn curl_bin() -> PathBuf {
    #[cfg(windows)]
    {
        if let Ok(root) = env::var("SystemRoot") {
            let p = PathBuf::from(root).join("System32").join("curl.exe");
            if p.is_file() {
                return p;
            }
        }
        PathBuf::from("curl.exe")
    }
    #[cfg(not(windows))]
    {
        let p = PathBuf::from("/usr/bin/curl");
        if p.is_file() {
            p
        } else {
            PathBuf::from("curl")
        }
    }
}

fn new_curl_cmd() -> Command {
    let mut cmd = Command::new(curl_bin());
    cmd.stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    cmd
}

fn parse_semver(s: &str) -> Option<(u64, u64, u64)> {
    let s = s.trim().trim_start_matches('v').trim_start_matches('V');
    let core = s.split('-').next()?;
    let mut parts = core.split('.');
    let maj: u64 = parts.next()?.parse().ok()?;
    let min: u64 = parts.next().unwrap_or("0").parse().ok()?;
    let pat: u64 = parts.next().unwrap_or("0").parse().ok()?;
    Some((maj, min, pat))
}

fn is_newer(remote: &str, current: &str) -> bool {
    match (parse_semver(remote), parse_semver(current)) {
        (Some(r), Some(c)) => r > c,
        _ => false,
    }
}

fn is_valid_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn jsdelivr_asset_url(tag: &str, asset_name: &str) -> String {
    format!("{ALLOWED_JSDELIVR_DL_PREFIX}{tag}/{asset_name}")
}

fn github_asset_url(tag: &str, asset_name: &str) -> String {
    format!("{ALLOWED_GITHUB_DL_PREFIX}{tag}/{asset_name}")
}

fn parse_release_json(
    raw: &[u8],
    asset_name: &str,
    current_ver: &str,
) -> Result<Option<UpdateInfo>, String> {
    let val = json::from_slice(raw).map_err(|e| format!("Invalid GitHub API JSON: {e}"))?;
    let tag = val
        .get("tag_name")
        .and_then(Value::as_str)
        .ok_or_else(|| "Missing tag_name in release response".to_string())?;
    let clean_ver = tag.trim().trim_start_matches('v').trim_start_matches('V');
    if !is_newer(clean_ver, current_ver) {
        return Ok(None);
    }
    let assets = val
        .get("assets")
        .and_then(Value::as_array)
        .ok_or_else(|| "Missing assets in release response".to_string())?;
    for asset in assets {
        if asset.get("name").and_then(Value::as_str) == Some(asset_name) {
            let url = asset
                .get("browser_download_url")
                .and_then(Value::as_str)
                .ok_or_else(|| "Missing browser_download_url for asset".to_string())?;
            if !url.starts_with(ALLOWED_GITHUB_DL_PREFIX) {
                return Err(format!("Refusing unexpected download URL: {url}"));
            }
            let sha256 = asset
                .get("digest")
                .and_then(Value::as_str)
                .and_then(|d| d.strip_prefix("sha256:"))
                .map(|h| h.trim().to_ascii_lowercase())
                .filter(|h| is_valid_sha256_hex(h));
            let mut download_urls = vec![url.to_string()];
            // Only offer jsDelivr mirror fallback when we have a trusted SHA-256 to verify it.
            if sha256.is_some() {
                download_urls.push(jsdelivr_asset_url(tag.trim(), asset_name));
            }
            return Ok(Some(UpdateInfo {
                version: clean_ver.to_string(),
                download_urls,
                sha256,
            }));
        }
    }
    Err(format!(
        "Release v{clean_ver} does not contain asset {asset_name}"
    ))
}

fn parse_jsdelivr_manifest(
    raw: &[u8],
    asset_name: &str,
    current_ver: &str,
) -> Result<Option<UpdateInfo>, String> {
    let val = json::from_slice(raw).map_err(|e| format!("Invalid CDN manifest JSON: {e}"))?;
    let tag = val
        .get("tag")
        .and_then(Value::as_str)
        .ok_or_else(|| "Missing tag in CDN manifest".to_string())?;
    let clean_ver = val
        .get("version")
        .and_then(Value::as_str)
        .unwrap_or_else(|| tag.trim().trim_start_matches('v').trim_start_matches('V'));
    if !is_newer(clean_ver, current_ver) {
        return Ok(None);
    }
    let sha256 = val
        .get("assets")
        .and_then(|a| a.get(asset_name))
        .and_then(|e| e.get("sha256"))
        .and_then(Value::as_str)
        .map(|h| h.trim().to_ascii_lowercase())
        .filter(|h| is_valid_sha256_hex(h))
        .ok_or_else(|| format!("CDN manifest missing valid SHA-256 for {asset_name}"))?;

    let download_urls = vec![
        github_asset_url(tag.trim(), asset_name),
        jsdelivr_asset_url(tag.trim(), asset_name),
    ];
    Ok(Some(UpdateInfo {
        version: clean_ver.to_string(),
        download_urls,
        sha256: Some(sha256),
    }))
}

fn fetch_url(url: &str, timeout_secs: &str, accept_json: bool) -> Result<Vec<u8>, String> {
    let current = env!("CARGO_PKG_VERSION");
    let ua = format!("tgc-patch/{current}");
    let mut cmd = new_curl_cmd();
    cmd.args(["-fsSL", "--connect-timeout", "5", "--max-time", timeout_secs]);
    if accept_json {
        cmd.args(["-H", "Accept: application/vnd.github+json"]);
    }
    cmd.args(["-H", &format!("User-Agent: {ua}"), url]);
    let out = cmd.output().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            "curl.exe not found (built-in auto-update requires Windows 10+; download updates manually from GitHub Releases)".to_string()
        } else {
            format!("Failed to invoke curl: {e}")
        }
    })?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(out.stdout)
}

/// Checks GitHub Releases first, falling back to jsDelivr (`@cdn/latest.json`) if unreachable.
/// Returns `Ok(None)` when already up to date.
pub fn check_for_update() -> Result<Option<UpdateInfo>, String> {
    let Some(asset_name) = expected_asset_name() else {
        return Ok(None);
    };
    let current = env!("CARGO_PKG_VERSION");
    match fetch_url(LATEST_API_URL, "6", true) {
        Ok(body) => parse_release_json(&body, asset_name, current),
        Err(gh_err) => {
            let body = fetch_url(JSDELIVR_MANIFEST_URL, "8", false).map_err(|cdn_err| {
                format!("Update check failed (GitHub: {gh_err}; jsDelivr: {cdn_err})")
            })?;
            parse_jsdelivr_manifest(&body, asset_name, current)
        }
    }
}

fn verify_executable_magic(path: &Path) -> Result<(), String> {
    let mut f = File::open(path).map_err(|e| format!("Failed to open downloaded file: {e}"))?;
    let meta = f
        .metadata()
        .map_err(|e| format!("Failed to stat downloaded file: {e}"))?;
    if meta.len() < MIN_BINARY_BYTES {
        return Err(format!(
            "Downloaded file is unexpectedly small ({} bytes)",
            meta.len()
        ));
    }
    let mut magic = [0u8; 4];
    f.read_exact(&mut magic)
        .map_err(|e| format!("Failed to read downloaded file header: {e}"))?;
    #[cfg(windows)]
    {
        if magic[0] != b'M' || magic[1] != b'Z' {
            return Err("Downloaded file is not a valid Windows executable".to_string());
        }
    }
    #[cfg(target_os = "macos")]
    {
        const MACHO_64_LE: [u8; 4] = [0xCF, 0xFA, 0xED, 0xFE];
        const MACHO_64_BE: [u8; 4] = [0xFE, 0xED, 0xFA, 0xCF];
        const MACHO_FAT: [u8; 4] = [0xCA, 0xFE, 0xBA, 0xBE];
        if magic != MACHO_64_LE && magic != MACHO_64_BE && magic != MACHO_FAT {
            return Err("Downloaded file is not a valid macOS Mach-O executable".to_string());
        }
    }
    Ok(())
}

/// Downloads and replaces the running executable with the latest GitHub release.
/// Returns `Ok(Some(new_version))` when updated, `Ok(None)` if already up to date.
pub fn perform_update() -> Result<Option<String>, String> {
    let Some(info) = check_for_update()? else {
        return Ok(None);
    };
    let current = env!("CARGO_PKG_VERSION");
    println!("[INFO] Updating tgc-patch v{current} -> v{} ...", info.version);

    let exe = env::current_exe().map_err(|e| format!("Cannot locate current executable: {e}"))?;
    let tmp = tmp_path_for(&exe);
    let _ = fs::remove_file(&tmp);

    let ua = format!("tgc-patch/{current}");
    let mut downloaded_from: Option<&str> = None;
    let mut last_err = String::new();
    for url in &info.download_urls {
        let is_mirror = url.starts_with(ALLOWED_JSDELIVR_DL_PREFIX);
        if !url.starts_with(ALLOWED_GITHUB_DL_PREFIX) && !is_mirror {
            last_err = format!("Refusing unexpected download URL: {url}");
            continue;
        }
        if is_mirror && info.sha256.is_none() {
            last_err = "Refusing mirror download without SHA-256 digest".to_string();
            continue;
        }
        let label = if is_mirror { "jsDelivr" } else { "GitHub" };
        println!("[INFO] Downloading via {label}...");
        let _ = fs::remove_file(&tmp);
        let status = new_curl_cmd()
            .args([
                "-fsSL",
                "--connect-timeout",
                "6",
                "--max-time",
                "45",
                "-H",
                &format!("User-Agent: {ua}"),
                "-o",
                &tmp.to_string_lossy(),
                url,
            ])
            .status();
        match status {
            Ok(s) if s.success() => {
                downloaded_from = Some(label);
                break;
            }
            Ok(_) => {
                last_err = format!("{label} download failed");
                println!("[WARN] {label} download failed, trying fallback...");
            }
            Err(e) => {
                last_err = if e.kind() == std::io::ErrorKind::NotFound {
                    "curl.exe not found (built-in auto-update requires Windows 10+; download updates manually from GitHub Releases)".to_string()
                } else {
                    format!("Failed to invoke curl for {label}: {e}")
                };
            }
        }
    }
    if downloaded_from.is_none() {
        let _ = fs::remove_file(&tmp);
        return Err(if last_err.is_empty() {
            format!("Failed to download update ({REPO})")
        } else {
            last_err
        });
    }

    if let Err(e) = verify_executable_magic(&tmp) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }

    if let Some(expected_hex) = &info.sha256 {
        let actual_hex = sha256_file_hex(&tmp)?;
        if actual_hex != *expected_hex {
            let _ = fs::remove_file(&tmp);
            return Err(format!(
                "SHA-256 mismatch! expected {expected_hex}, got {actual_hex}"
            ));
        }
        println!("[OK] SHA-256 verified.");
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o755))
            .map_err(|e| format!("Failed to chmod new binary: {e}"))?;
        fs::rename(&tmp, &exe).map_err(|e| {
            let _ = fs::remove_file(&tmp);
            format!("Failed to replace executable: {e}")
        })?;
    }

    #[cfg(windows)]
    {
        let old = old_path_for(&exe);
        let _ = fs::remove_file(&old);
        fs::rename(&exe, &old).map_err(|e| {
            let _ = fs::remove_file(&tmp);
            format!("Failed to move running executable aside: {e}")
        })?;
        if let Err(e) = fs::rename(&tmp, &exe) {
            let _ = fs::rename(&old, &exe);
            let _ = fs::remove_file(&tmp);
            return Err(format!("Failed to install new executable: {e}"));
        }
    }

    println!("[OK] Updated to v{}. Restart tgc-patch to use the new version.", info.version);
    Ok(Some(info.version))
}

// Minimal pure-Rust SHA-256 (FIPS 180-4) for verifying GitHub Release asset digests.
fn sha256_file_hex(path: &Path) -> Result<String, String> {
    let mut f = File::open(path).map_err(|e| format!("Failed to open file for SHA-256: {e}"))?;
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a,
        0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
    ];
    let mut block = [0u8; 64];
    let mut block_len = 0usize;
    let mut total_len = 0u64;
    let mut buf = [0u8; 8192];

    loop {
        let n = f
            .read(&mut buf)
            .map_err(|e| format!("Read error during SHA-256: {e}"))?;
        if n == 0 {
            break;
        }
        total_len += n as u64;
        let mut i = 0;
        while i < n {
            let take = (64 - block_len).min(n - i);
            block[block_len..block_len + take].copy_from_slice(&buf[i..i + take]);
            block_len += take;
            i += take;
            if block_len == 64 {
                sha256_compress(&mut h, &block);
                block_len = 0;
            }
        }
    }

    let bit_len = total_len * 8;
    block[block_len] = 0x80;
    block_len += 1;
    if block_len > 56 {
        block[block_len..64].fill(0);
        sha256_compress(&mut h, &block);
        block_len = 0;
    }
    block[block_len..56].fill(0);
    block[56..64].copy_from_slice(&bit_len.to_be_bytes());
    sha256_compress(&mut h, &block);

    let mut out = String::with_capacity(64);
    for word in h {
        use std::fmt::Write;
        let _ = write!(out, "{word:08x}");
    }
    Ok(out)
}

fn sha256_compress(state: &mut [u32; 8], block: &[u8; 64]) {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
        0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
        0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
        0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
        0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
        0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
        0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];
    let mut w = [0u32; 64];
    for i in 0..16 {
        w[i] = u32::from_be_bytes([
            block[i * 4],
            block[i * 4 + 1],
            block[i * 4 + 2],
            block[i * 4 + 3],
        ]);
    }
    for i in 16..64 {
        let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
        let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
        w[i] = w[i - 16]
            .wrapping_add(s0)
            .wrapping_add(w[i - 7])
            .wrapping_add(s1);
    }
    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = *state;
    for i in 0..64 {
        let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let ch = (e & f) ^ ((!e) & g);
        let temp1 = hh
            .wrapping_add(s1)
            .wrapping_add(ch)
            .wrapping_add(K[i])
            .wrapping_add(w[i]);
        let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let maj = (a & b) ^ (a & c) ^ (b & c);
        let temp2 = s0.wrapping_add(maj);
        hh = g;
        g = f;
        f = e;
        e = d.wrapping_add(temp1);
        d = c;
        c = b;
        b = a;
        a = temp1.wrapping_add(temp2);
    }
    state[0] = state[0].wrapping_add(a);
    state[1] = state[1].wrapping_add(b);
    state[2] = state[2].wrapping_add(c);
    state[3] = state[3].wrapping_add(d);
    state[4] = state[4].wrapping_add(e);
    state[5] = state[5].wrapping_add(f);
    state[6] = state[6].wrapping_add(g);
    state[7] = state[7].wrapping_add(hh);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_comparison() {
        assert!(is_newer("0.5.0", "0.4.0"));
        assert!(is_newer("v1.0.0", "0.9.9"));
        assert!(is_newer("0.4.1", "0.4.0"));
        assert!(!is_newer("0.4.0", "0.4.0"));
        assert!(!is_newer("0.3.9", "0.4.0"));
    }

    #[test]
    fn parses_github_release_payload() {
        let raw = br#"{
            "tag_name": "v0.5.0",
            "assets": [{
                "name": "tgc-patch-windows-x86_64.exe",
                "browser_download_url": "https://github.com/q0wqex/tgc-patch/releases/download/v0.5.0/tgc-patch-windows-x86_64.exe",
                "digest": "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
            }]
        }"#;
        let info = parse_release_json(raw, "tgc-patch-windows-x86_64.exe", "0.4.0")
            .expect("parse")
            .expect("newer");
        assert_eq!(info.version, "0.5.0");
        assert_eq!(
            info.download_urls,
            vec![
                "https://github.com/q0wqex/tgc-patch/releases/download/v0.5.0/tgc-patch-windows-x86_64.exe",
                "https://cdn.jsdelivr.net/gh/q0wqex/tgc-patch@cdn/v0.5.0/tgc-patch-windows-x86_64.exe",
            ]
        );
        assert_eq!(
            info.sha256.as_deref(),
            Some("0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef")
        );
        assert!(parse_release_json(raw, "tgc-patch-windows-x86_64.exe", "0.5.0")
            .expect("parse")
            .is_none());
    }

    #[test]
    fn parses_jsdelivr_manifest_requires_sha256() {
        let good = br#"{
            "tag": "v0.5.1",
            "version": "0.5.1",
            "assets": {
                "tgc-patch-windows-x86_64.exe": {
                    "sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
                }
            }
        }"#;
        let info = parse_jsdelivr_manifest(good, "tgc-patch-windows-x86_64.exe", "0.5.0")
            .expect("parse")
            .expect("newer");
        assert_eq!(info.version, "0.5.1");
        assert_eq!(info.download_urls.len(), 2);
        assert!(info.download_urls[1].starts_with(ALLOWED_JSDELIVR_DL_PREFIX));

        let missing_sha = br#"{"tag":"v0.5.1","version":"0.5.1","assets":{"tgc-patch-windows-x86_64.exe":{}}}"#;
        assert!(parse_jsdelivr_manifest(missing_sha, "tgc-patch-windows-x86_64.exe", "0.5.0").is_err());
    }

    #[test]
    fn rejects_unexpected_download_origin() {
        let raw = br#"{
            "tag_name": "v0.9.0",
            "assets": [{
                "name": "tgc-patch-windows-x86_64.exe",
                "browser_download_url": "https://evil.example/payload.exe"
            }]
        }"#;
        assert!(parse_release_json(raw, "tgc-patch-windows-x86_64.exe", "0.4.0").is_err());
    }

    #[test]
    fn sha256_known_vector_abc() {
        let mut h: [u32; 8] = [
            0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a,
            0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
        ];
        let mut block = [0u8; 64];
        block[0..3].copy_from_slice(b"abc");
        block[3] = 0x80;
        block[63] = 24;
        sha256_compress(&mut h, &block);
        let hex: String = h.iter().map(|w| format!("{w:08x}")).collect();
        assert_eq!(
            hex,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
