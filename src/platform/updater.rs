use std::ffi::c_void;
use std::fs;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;
use windows::Win32::Networking::WinHttp::{
    INTERNET_DEFAULT_HTTPS_PORT, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE,
    WINHTTP_OPTION_REDIRECT_POLICY, WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP,
    WINHTTP_OPTION_URL, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE, WinHttpCloseHandle,
    WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
    WinHttpQueryHeaders, WinHttpQueryOption, WinHttpReadData, WinHttpReceiveResponse,
    WinHttpSendRequest, WinHttpSetOption,
};
use windows::Win32::Security::Cryptography::{
    BCRYPT_ALG_HANDLE, BCRYPT_SHA256_ALGORITHM, BCryptCloseAlgorithmProvider, BCryptHash,
    BCryptOpenAlgorithmProvider,
};
use windows::Win32::Storage::FileSystem::{
    MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
};
use windows::core::{PCWSTR, w};

use crate::platform::ipc::{EVENT_QUIT_DAEMON, signal_named_event};
use crate::platform::startup::is_packaged_msix;

pub const GITHUB_REPO: &str = "d1same/zoneflow";
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
const MAX_API_BYTES: usize = 512 * 1024; // 512 KB
const MAX_BINARY_BYTES: usize = 32 * 1024 * 1024; // 32 MB

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateInfo {
    pub version: String,
    pub tag_name: String,
    pub release_url: String,
    pub notes: String,
    pub exe_download_url: String,
    pub checksums_url: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateCheckOutcome {
    StoreManaged,
    UpToDate { current: String },
    Available(UpdateInfo),
}

#[derive(Debug, Deserialize)]
struct GithubRelease {
    tag_name: String,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    assets: Vec<GithubAsset>,
}

#[derive(Debug, Deserialize)]
struct GithubAsset {
    name: String,
    browser_download_url: String,
}

struct WinHttpHandle(*mut c_void);
impl Drop for WinHttpHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }
}

/// Cleans up any leftover `zoneflow.exe.old` binary from a previous seamless in-app update.
/// Never touches user config or data directories.
pub fn cleanup_previous_update_backup() {
    if is_packaged_msix() {
        return;
    }
    if let Ok(exe) = std::env::current_exe() {
        let old = old_backup_path(&exe);
        if let Ok(meta) = fs::symlink_metadata(&old)
            && meta.is_file() && !meta.file_type().is_symlink() {
                let _ = fs::remove_file(&old);
            }
    }
}

fn old_backup_path(exe: &Path) -> PathBuf {
    let mut name = exe.as_os_str().to_os_string();
    name.push(".old");
    PathBuf::from(name)
}

/// Parses a semver string like `"v1.2.3"` or `"1.2.3-beta"` into `(major, minor, patch)`.
pub fn parse_semver(raw: &str) -> Option<(u32, u32, u32)> {
    let clean = raw.trim().trim_start_matches(['v', 'V']);
    let core = clean.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u32>().ok()?;
    let minor = parts.next()?.parse::<u32>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u32>().ok()?;
    Some((major, minor, patch))
}

pub fn is_newer_version(current: &str, candidate: &str) -> bool {
    match (parse_semver(current), parse_semver(candidate)) {
        (Some(c), Some(n)) => n > c,
        _ => false,
    }
}

/// Validates that a download URL uses HTTPS and points strictly to an official GitHub release host.
pub fn parse_trusted_github_https_url(url: &str) -> Result<(String, String), String> {
    let rest = url
        .strip_prefix("https://")
        .ok_or_else(|| "Update URL must use HTTPS".to_string())?;
    let (host, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    let host_lower = host.to_ascii_lowercase();
    let trusted = host_lower == "api.github.com"
        || host_lower == "github.com"
        || host_lower == "objects.githubusercontent.com"
        || host_lower == "release-assets.githubusercontent.com";
    if !trusted {
        return Err(format!("Untrusted update host rejected: {host}"));
    }
    if path.contains('\r') || path.contains('\n') {
        return Err("Invalid characters in update URL path".into());
    }
    Ok((host.to_string(), path.to_string()))
}

/// Parses a standard `SHA256SUMS.txt` file and extracts the 64-hex SHA-256 for `target_filename`.
pub fn extract_expected_sha256(sums_text: &str, target_filename: &str) -> Option<String> {
    let want = target_filename.to_ascii_lowercase();
    for line in sums_text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let hash = parts.next()?;
        let file = parts.next()?.trim_start_matches('*');
        if hash.len() == 64
            && hash.bytes().all(|b| b.is_ascii_hexdigit())
            && file.to_ascii_lowercase().ends_with(&want)
        {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

/// Computes SHA-256 hex digest using Windows CNG (`BCryptHash`) — zero external crypto crates.
pub fn sha256_hex(data: &[u8]) -> Result<String, String> {
    let mut alg = BCRYPT_ALG_HANDLE::default();
    unsafe {
        BCryptOpenAlgorithmProvider(&mut alg, BCRYPT_SHA256_ALGORITHM, None, Default::default())
            .ok()
            .map_err(|e| format!("BCryptOpenAlgorithmProvider failed: {e}"))?;
    }
    let mut digest = [0u8; 32];
    let res = unsafe { BCryptHash(alg, None, data, &mut digest) };
    unsafe {
        let _ = BCryptCloseAlgorithmProvider(alg, 0);
    }
    res.ok().map_err(|e| format!("BCryptHash failed: {e}"))?;

    let mut hex = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{b:02x}");
    }
    Ok(hex)
}

/// Queries GitHub Releases (`d1same/zoneflow`) via native Windows WinHTTP (TLS 1.2/1.3).
pub fn check_for_updates() -> Result<UpdateCheckOutcome, String> {
    if is_packaged_msix() {
        return Ok(UpdateCheckOutcome::StoreManaged);
    }

    let api_url = format!("https://api.github.com/repos/{GITHUB_REPO}/releases/latest");
    let body = http_get_bytes(&api_url, MAX_API_BYTES, true)?;
    let release: GithubRelease =
        serde_json::from_slice(&body).map_err(|e| format!("Invalid GitHub release JSON: {e}"))?;

    if !is_newer_version(CURRENT_VERSION, &release.tag_name) {
        return Ok(UpdateCheckOutcome::UpToDate {
            current: CURRENT_VERSION.to_string(),
        });
    }

    let exe_asset = release
        .assets
        .iter()
        .find(|a| {
            let n = a.name.to_ascii_lowercase();
            n == "zoneflow.exe" || (n.starts_with("zoneflow") && n.ends_with(".exe"))
        })
        .ok_or_else(|| "Latest release has no Windows .exe asset yet".to_string())?;

    // Validate download URL upfront
    let _ = parse_trusted_github_https_url(&exe_asset.browser_download_url)?;

    let checksums_asset = release
        .assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case("SHA256SUMS.txt"))
        .ok_or_else(|| {
            "Release rejected: missing mandatory SHA256SUMS.txt integrity manifest".to_string()
        })?;
    let _ = parse_trusted_github_https_url(&checksums_asset.browser_download_url)?;

    let clean_ver = release.tag_name.trim_start_matches(['v', 'V']).to_string();
    Ok(UpdateCheckOutcome::Available(UpdateInfo {
        version: clean_ver,
        tag_name: release.tag_name,
        release_url: release.html_url,
        notes: release.body,
        exe_download_url: exe_asset.browser_download_url.clone(),
        checksums_url: checksums_asset.browser_download_url.clone(),
    }))
}

/// Verifies `exe_bytes` against `sums_text` in fail-closed mode (mandatory match required).
pub fn verify_update_integrity(exe_bytes: &[u8], sums_text: &str) -> Result<(), String> {
    let expected = extract_expected_sha256(sums_text, "zoneflow.exe")
        .ok_or_else(|| "SHA256SUMS.txt does not contain a valid ZoneFlow.exe hash".to_string())?;
    let actual = sha256_hex(exe_bytes)?;
    if actual != expected {
        return Err(format!(
            "SHA-256 integrity mismatch! Expected {expected}, got {actual}."
        ));
    }
    Ok(())
}

/// Downloads the verified update binary and performs a safe, non-destructive in-place swap.
/// Preserves `%LOCALAPPDATA%\ZoneFlow\config.json` and all layouts/profiles/rules untouched.
pub fn download_and_install_update(info: &UpdateInfo) -> Result<String, String> {
    if is_packaged_msix() {
        return Err("Microsoft Store installs update automatically via Microsoft Store.".into());
    }

    // Fail-closed: fetch and parse mandatory SHA256SUMS.txt before swapping anything
    let sums_bytes = http_get_bytes(&info.checksums_url, 64 * 1024, false)?;
    let sums_text = String::from_utf8_lossy(&sums_bytes);

    let exe_bytes = http_get_bytes(&info.exe_download_url, MAX_BINARY_BYTES, false)?;
    if exe_bytes.len() < 64 * 1024 || &exe_bytes[0..2] != b"MZ" {
        return Err("Downloaded update is not a valid Windows PE executable.".into());
    }
    verify_update_integrity(&exe_bytes, &sums_text)?;

    let current_exe =
        std::env::current_exe().map_err(|e| format!("Failed to locate current exe: {e}"))?;
    let parent = current_exe
        .parent()
        .ok_or_else(|| "Invalid executable directory".to_string())?;
    let staged = parent.join(format!("zoneflow.update.{}.tmp", std::process::id()));
    let backup = old_backup_path(&current_exe);

    if let Ok(meta) = fs::symlink_metadata(&staged)
        && meta.file_type().is_symlink() {
            return Err("Refusing to write update through a symlink".into());
        }

    fs::write(&staged, &exe_bytes).map_err(|e| {
        format!(
            "Cannot write to {} (try installing to a user-writable folder like %LOCALAPPDATA%\\Programs\\ZoneFlow): {e}",
            parent.display()
        )
    })?;

    // Ask running daemon to exit cleanly so all hooks/tray icons release before swap
    let daemon_was_running = signal_named_event(EVENT_QUIT_DAEMON);
    if daemon_was_running {
        std::thread::sleep(std::time::Duration::from_millis(350));
    }

    // Windows allows renaming a running EXE -> .old, then atomically moving the new EXE into place!
    let cur_w = to_wide(&current_exe);
    let bak_w = to_wide(&backup);
    let stg_w = to_wide(&staged);

    unsafe {
        if let Err(e) = MoveFileExW(
            PCWSTR(cur_w.as_ptr()),
            PCWSTR(bak_w.as_ptr()),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        ) {
            let _ = fs::remove_file(&staged);
            return Err(format!("Failed to stage previous binary backup: {e}"));
        }

        if let Err(e) = MoveFileExW(
            PCWSTR(stg_w.as_ptr()),
            PCWSTR(cur_w.as_ptr()),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        ) {
            // Roll back cleanly so the user is never left without a working binary
            let _ = MoveFileExW(
                PCWSTR(bak_w.as_ptr()),
                PCWSTR(cur_w.as_ptr()),
                MOVEFILE_REPLACE_EXISTING,
            );
            let _ = fs::remove_file(&staged);
            return Err(format!("Failed to swap new binary into place: {e}"));
        }
    }

    // Relaunch the updated ZoneFlow daemon and reopen the newly updated Editor automatically!
    let _ = Command::new(&current_exe).arg("--reopen-editor").spawn();
    Ok(format!(
        "Updated to v{} cleanly (all layouts & settings preserved). Relaunching...",
        info.version
    ))
}

fn to_wide(path: &Path) -> Vec<u16> {
    path.as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn http_get_bytes(url: &str, max_bytes: usize, github_api_accept: bool) -> Result<Vec<u8>, String> {
    let (host, path) = parse_trusted_github_https_url(url)?;
    let host_w: Vec<u16> = host.encode_utf16().chain(std::iter::once(0)).collect();
    let path_w: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
    let ua_w: Vec<u16> = format!("ZoneFlow/{CURRENT_VERSION}")
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();

    unsafe {
        let session = WinHttpHandle(WinHttpOpen(
            PCWSTR(ua_w.as_ptr()),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        ));
        if session.0.is_null() {
            return Err("WinHttpOpen failed".into());
        }

        // Allow GitHub's HTTPS CDN redirect while strictly blocking HTTPS -> HTTP downgrade
        let policy: u32 = WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP;
        let _ = WinHttpSetOption(
            Some(session.0),
            WINHTTP_OPTION_REDIRECT_POLICY,
            Some(std::slice::from_raw_parts(
                (&policy as *const u32).cast::<u8>(),
                std::mem::size_of::<u32>(),
            )),
        );

        let connect = WinHttpHandle(WinHttpConnect(
            session.0,
            PCWSTR(host_w.as_ptr()),
            INTERNET_DEFAULT_HTTPS_PORT,
            0,
        ));
        if connect.0.is_null() {
            return Err(format!("WinHttpConnect({host}) failed"));
        }

        let request = WinHttpHandle(WinHttpOpenRequest(
            connect.0,
            w!("GET"),
            PCWSTR(path_w.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        ));
        if request.0.is_null() {
            return Err("WinHttpOpenRequest failed".into());
        }

        
        let hdr_buf: Vec<u16>;
        let headers_slice: Option<&[u16]> = if github_api_accept {
            hdr_buf = "Accept: application/vnd.github+json\r\n"
                .encode_utf16()
                .collect();
            Some(&hdr_buf)
        } else {
            None
        };

        WinHttpSendRequest(request.0, headers_slice, None, 0, 0, 0)
            .map_err(|e| format!("Network request failed: {e}"))?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut())
            .map_err(|e| format!("No HTTP response: {e}"))?;

        // Re-verify the final post-redirect URL stays strictly on a trusted GitHub HTTPS host
        let final_url = query_final_request_url(request.0)?;
        let _ = parse_trusted_github_https_url(&final_url)?;

        let mut status_code: u32 = 0;
        let mut status_len = std::mem::size_of::<u32>() as u32;
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&mut status_code as *mut u32).cast()),
            &mut status_len,
            std::ptr::null_mut(),
        )
        .map_err(|e| format!("Failed reading HTTP status: {e}"))?;

        if status_code == 404 {
            return Err("No published GitHub releases found yet on d1same/zoneflow.".into());
        }
        if !(200..300).contains(&status_code) {
            return Err(format!("GitHub returned HTTP {status_code}"));
        }

        let mut out = Vec::new();
        loop {
            let mut avail: u32 = 0;
            WinHttpQueryDataAvailable(request.0, &mut avail)
                .map_err(|e| format!("WinHttpQueryDataAvailable failed: {e}"))?;
            if avail == 0 {
                break;
            }
            let chunk_len = avail as usize;
            if out.len().saturating_add(chunk_len) > max_bytes {
                return Err(format!("Update download exceeded safety cap ({max_bytes} bytes)"));
            }
            let start = out.len();
            out.resize(start + chunk_len, 0);
            let mut read: u32 = 0;
            WinHttpReadData(
                request.0,
                out[start..].as_mut_ptr().cast(),
                avail,
                &mut read,
            )
            .map_err(|e| format!("WinHttpReadData failed: {e}"))?;
            out.truncate(start + read as usize);
            if read == 0 {
                break;
            }
        }

        Ok(out)
    }
}

unsafe fn query_final_request_url(request: *mut c_void) -> Result<String, String> {
    let mut byte_len: u32 = 0;
    let _ = unsafe { WinHttpQueryOption(request, WINHTTP_OPTION_URL, None, &mut byte_len) };
    if byte_len == 0 || byte_len > 16384 {
        return Err("Failed to verify final redirect URL".into());
    }
    let mut buf = vec![0u8; byte_len as usize];
    unsafe { WinHttpQueryOption(request, WINHTTP_OPTION_URL, Some(buf.as_mut_ptr().cast()), &mut byte_len) }
        .map_err(|e| format!("WinHttpQueryOption(URL) failed: {e}"))?;
    let u16_count = (byte_len as usize) / 2;
    let wide: Vec<u16> = buf[..u16_count * 2]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&c| u16::from_le_bytes(c))
        .take_while(|&ch| ch != 0)
        .collect();
    Ok(String::from_utf16_lossy(&wide))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_comparison_handles_prefixes_and_prereleases() {
        assert!(is_newer_version("1.0.0", "v1.0.1"));
        assert!(is_newer_version("1.0.0", "1.2.0"));
        assert!(!is_newer_version("1.2.0", "v1.2.0"));
        assert!(!is_newer_version("1.2.0", "v1.1.9"));
        assert!(!is_newer_version("1.0.0", "not-a-version"));
    }

    #[test]
    fn trusted_github_url_rejects_http_and_untrusted_hosts() {
        assert!(parse_trusted_github_https_url(
            "https://github.com/d1same/zoneflow/releases/download/v1.1.0/ZoneFlow.exe"
        )
        .is_ok());
        assert!(parse_trusted_github_https_url(
            "https://objects.githubusercontent.com/github-production-release-asset/foo"
        )
        .is_ok());
        assert!(parse_trusted_github_https_url("http://github.com/d1same/zoneflow").is_err());
        assert!(parse_trusted_github_https_url("https://evil.example.com/ZoneFlow.exe").is_err());
        assert!(
            parse_trusted_github_https_url("https://github.com.evil.com/ZoneFlow.exe").is_err()
        );
    }

    #[test]
    fn cng_sha256_matches_standard_test_vector() {
        // Standard NIST SHA-256("abc")
        let digest = sha256_hex(b"abc").unwrap();
        assert_eq!(
            digest,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn checksum_parser_matches_case_insensitively() {
        let txt = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad  ZoneFlow.exe\n";
        assert_eq!(
            extract_expected_sha256(txt, "zoneflow.exe").as_deref(),
            Some("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
        );
    }

    #[test]
    fn integrity_verification_is_strictly_fail_closed() {
        let valid_sums =
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad  ZoneFlow.exe\n";
        assert!(verify_update_integrity(b"abc", valid_sums).is_ok());
        // Tampered payload rejected
        assert!(verify_update_integrity(b"abd", valid_sums).is_err());
        // Missing ZoneFlow.exe entry rejected (fail-closed)
        assert!(verify_update_integrity(b"abc", "deadbeef  other.exe\n").is_err());
        assert!(verify_update_integrity(b"abc", "").is_err());
    }
}
