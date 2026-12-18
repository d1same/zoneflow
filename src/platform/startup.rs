use windows::Win32::Foundation::ERROR_INSUFFICIENT_BUFFER;
use windows::Win32::Storage::Packaging::Appx::GetCurrentPackageFullName;
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SZ, RegCloseKey,
    RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
};
use windows::core::{PCWSTR, w};

const RUN_SUBKEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const VALUE_NAME: PCWSTR = w!("ZoneFlow");

/// Returns true when running inside a Microsoft Store / MSIX package identity.
pub fn is_packaged_msix() -> bool {
    let mut len: u32 = 0;
    let res = unsafe { GetCurrentPackageFullName(&mut len, None) };
    res == ERROR_INSUFFICIENT_BUFFER
}

/// Reads current launch-at-startup state for unpacked builds (MSIX uses StartupTask in Settings).
pub fn is_unpacked_startup_enabled() -> bool {
    let mut hkey = HKEY::default();
    let status = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, RUN_SUBKEY, Some(0), KEY_QUERY_VALUE, &mut hkey) };
    if status.is_err() {
        return false;
    }
    let mut size: u32 = 0;
    let exists = unsafe {
        RegQueryValueExW(hkey, VALUE_NAME, None, None, None, Some(&mut size)).is_ok()
    };
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    exists
}

/// Configures startup registration safely:
/// - Unpacked EXE: writes/removes `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\ZoneFlow`.
/// - Packaged MSIX: never touches registry Run keys (managed by Store `uap5:StartupTask` manifest).
pub fn set_startup_enabled(enabled: bool) -> Result<(), String> {
    if is_packaged_msix() {
        return Ok(());
    }
    let mut hkey = HKEY::default();
    let status = unsafe {
        RegOpenKeyExW(HKEY_CURRENT_USER, RUN_SUBKEY, Some(0), KEY_SET_VALUE, &mut hkey)
    };
    if status.is_err() {
        return Err(format!("Failed to open Run registry key: {status:?}"));
    }

    let result = if enabled {
        let exe = std::env::current_exe()
            .map_err(|e| format!("current_exe failed: {e}"))?;
        let quoted = format!("\"{}\"", exe.display());
        let wide: Vec<u16> = quoted.encode_utf16().chain(std::iter::once(0)).collect();
        let bytes = unsafe {
            std::slice::from_raw_parts(wide.as_ptr().cast::<u8>(), wide.len() * 2)
        };
        let st = unsafe { RegSetValueExW(hkey, VALUE_NAME, Some(0), REG_SZ, Some(bytes)) };
        if st.is_ok() {
            Ok(())
        } else {
            Err(format!("RegSetValueExW failed: {st:?}"))
        }
    } else {
        let _ = unsafe { RegDeleteValueW(hkey, VALUE_NAME) };
        Ok(())
    };

    unsafe {
        let _ = RegCloseKey(hkey);
    }
    result
}
