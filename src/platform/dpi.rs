use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::core::{PCWSTR, w};

const PERSONALIZE_KEY: PCWSTR =
    w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");

/// Enables Per-Monitor DPI Awareness V2 so all coordinates match physical screen pixels
/// across mixed-DPI monitor setups (e.g. 150% laptop + 100% 4K desktop display).
pub fn enable_per_monitor_dpi() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

fn read_personalize_dword(value_name: PCWSTR) -> Option<u32> {
    unsafe {
        let mut value: u32 = 1;
        let mut size: u32 = std::mem::size_of::<u32>() as u32;
        let status = RegGetValueW(
            HKEY_CURRENT_USER,
            PERSONALIZE_KEY,
            value_name,
            RRF_RT_REG_DWORD,
            None,
            Some((&mut value as *mut u32).cast()),
            Some(&mut size),
        );
        if status.is_ok() { Some(value) } else { None }
    }
}

/// Reads Windows 10/11 system app theme preference (true = dark mode).
pub fn is_system_dark_mode() -> bool {
    read_personalize_dword(w!("AppsUseLightTheme"))
        .map(|v| v == 0)
        .unwrap_or(true)
}

/// Reads Windows 10/11 taskbar/system chrome theme (true = light taskbar -> use black tray icon).
pub fn is_taskbar_light_mode() -> bool {
    read_personalize_dword(w!("SystemUsesLightTheme"))
        .map(|v| v != 0)
        .unwrap_or(false)
}

/// Hints Windows to trim idle pages from the process working set after startup or drag completion.
pub fn trim_working_set() {
    unsafe {
        let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}
