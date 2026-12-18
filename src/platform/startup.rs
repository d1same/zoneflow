use windows::ApplicationModel::{StartupTask, StartupTaskState};
use windows::Win32::Foundation::ERROR_INSUFFICIENT_BUFFER;
use windows::Win32::Storage::Packaging::Appx::GetCurrentPackageFullName;
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SZ, RegCloseKey,
    RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
};
use windows::core::{HSTRING, PCWSTR, w};

const RUN_SUBKEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const VALUE_NAME: PCWSTR = w!("ZoneFlow");
const MSIX_STARTUP_TASK_ID: &str = "ZoneFlowStartupTask";

/// Returns true when running inside a Microsoft Store / MSIX package identity.
pub fn is_packaged_msix() -> bool {
    let mut len: u32 = 0;
    let res = unsafe { GetCurrentPackageFullName(&mut len, None) };
    res == ERROR_INSUFFICIENT_BUFFER
}

/// Reads current launch-at-startup state for both standalone EXE and Microsoft Store MSIX builds.
pub fn is_startup_enabled() -> bool {
    if is_packaged_msix() {
        return get_msix_startup_state()
            .map(|s| s == StartupTaskState::Enabled || s == StartupTaskState::EnabledByPolicy)
            .unwrap_or(false);
    }
    is_unpacked_startup_enabled()
}

pub fn is_unpacked_startup_enabled() -> bool {
    let mut hkey = HKEY::default();
    let status = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            RUN_SUBKEY,
            Some(0),
            KEY_QUERY_VALUE,
            &mut hkey,
        )
    };
    if status.is_err() {
        return false;
    }
    let mut size: u32 = 0;
    let exists =
        unsafe { RegQueryValueExW(hkey, VALUE_NAME, None, None, None, Some(&mut size)).is_ok() };
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    exists
}

fn get_msix_startup_state() -> Result<StartupTaskState, String> {
    let task_id = HSTRING::from(MSIX_STARTUP_TASK_ID);
    let task = StartupTask::GetAsync(&task_id)
        .map_err(|e| format!("StartupTask::GetAsync failed: {e}"))?
        .get()
        .map_err(|e| format!("StartupTask wait failed: {e}"))?;
    task.State()
        .map_err(|e| format!("StartupTask::State failed: {e}"))
}

/// Configures launch-at-startup cleanly:
/// - Packaged MSIX (Microsoft Store): uses official WinRT `Windows.ApplicationModel.StartupTask`.
/// - Standalone EXE: writes/removes `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\ZoneFlow`.
pub fn set_startup_enabled(enabled: bool) -> Result<(), String> {
    if is_packaged_msix() {
        let task_id = HSTRING::from(MSIX_STARTUP_TASK_ID);
        let task = StartupTask::GetAsync(&task_id)
            .map_err(|e| format!("StartupTask::GetAsync failed: {e}"))?
            .get()
            .map_err(|e| format!("StartupTask wait failed: {e}"))?;
        if enabled {
            let new_state = task
                .RequestEnableAsync()
                .map_err(|e| format!("RequestEnableAsync failed: {e}"))?
                .get()
                .map_err(|e| format!("RequestEnableAsync wait failed: {e}"))?;
            if new_state == StartupTaskState::DisabledByUser {
                return Err(
                    "Disabled in Windows Startup Apps settings. Re-enable ZoneFlow in Settings → Apps → Startup."
                        .into(),
                );
            }
            if new_state == StartupTaskState::DisabledByPolicy {
                return Err("Startup apps are restricted by organization policy.".into());
            }
        } else {
            task.Disable()
                .map_err(|e| format!("StartupTask::Disable failed: {e}"))?;
        }
        return Ok(());
    }

    let mut hkey = HKEY::default();
    let status = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            RUN_SUBKEY,
            Some(0),
            KEY_SET_VALUE,
            &mut hkey,
        )
    };
    if status.is_err() {
        return Err(format!("Failed to open Run registry key: {status:?}"));
    }

    let result = if enabled {
        let exe = std::env::current_exe().map_err(|e| format!("current_exe failed: {e}"))?;
        let quoted = format!("\"{}\"", exe.display());
        let wide: Vec<u16> = quoted.encode_utf16().chain(std::iter::once(0)).collect();
        let bytes =
            unsafe { std::slice::from_raw_parts(wide.as_ptr().cast::<u8>(), wide.len() * 2) };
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
