use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE};
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, EVENT_MODIFY_STATE, OpenEventW, SetEvent,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, SW_RESTORE, SetForegroundWindow, ShowWindow,
};
use windows::core::{PCWSTR, w};

pub const MUTEX_ENGINE_SINGLE_INSTANCE: PCWSTR = w!("Local\\ZoneFlow_Engine_SingleInstance_v1");
pub const MUTEX_EDITOR_SINGLE_INSTANCE: PCWSTR = w!("Local\\ZoneFlow_Editor_SingleInstance_v1");
pub const EVENT_CONFIG_RELOAD: PCWSTR = w!("Local\\ZoneFlow_Event_ConfigReload_v1");
pub const EVENT_OPEN_EDITOR: PCWSTR = w!("Local\\ZoneFlow_Event_OpenEditor_v1");
pub const EVENT_ARRANGE_NOW: PCWSTR = w!("Local\\ZoneFlow_Event_ArrangeNow_v1");
pub const EVENT_RESTORE_NOW: PCWSTR = w!("Local\\ZoneFlow_Event_RestoreNow_v1");
pub const EVENT_QUIT_DAEMON: PCWSTR = w!("Local\\ZoneFlow_Event_QuitDaemon_v1");
pub const EDITOR_WINDOW_TITLE: PCWSTR = w!("ZoneFlow — Layout Editor & Settings");

pub struct SingleInstanceGuard {
    handle: HANDLE,
}

impl SingleInstanceGuard {
    pub fn try_acquire() -> Result<Option<Self>, String> {
        Self::try_acquire_named(MUTEX_ENGINE_SINGLE_INSTANCE)
    }

    pub fn try_acquire_editor() -> Result<Option<Self>, String> {
        Self::try_acquire_named(MUTEX_EDITOR_SINGLE_INSTANCE)
    }

    fn try_acquire_named(name: PCWSTR) -> Result<Option<Self>, String> {
        let handle = unsafe { CreateMutexW(None, false, name) }
            .map_err(|e| format!("CreateMutexW failed: {e}"))?;
        let err = unsafe { GetLastError() };
        if err == ERROR_ALREADY_EXISTS {
            unsafe {
                let _ = CloseHandle(handle);
            }
            return Ok(None);
        }
        Ok(Some(Self { handle }))
    }
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        if !self.handle.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.handle);
            }
        }
    }
}

/// Brings an already-open Layout Editor window to the foreground instead of spawning duplicates.
pub fn focus_existing_editor_window() {
    if let Ok(hwnd) = unsafe { FindWindowW(PCWSTR::null(), EDITOR_WINDOW_TITLE) }
        && !hwnd.0.is_null() {
            unsafe {
                let _ = ShowWindow(hwnd, SW_RESTORE);
                let _ = SetForegroundWindow(hwnd);
            }
        }
}

/// Auto-reset named Windows event owned by the daemon.
pub struct NamedEvent {
    handle: HANDLE,
}

impl NamedEvent {
    pub fn create_auto_reset(name: PCWSTR) -> Result<Self, String> {
        let handle = unsafe { CreateEventW(None, false, false, name) }
            .map_err(|e| format!("CreateEventW failed: {e}"))?;
        Ok(Self { handle })
    }

    pub fn raw(&self) -> HANDLE {
        self.handle
    }
}

impl Drop for NamedEvent {
    fn drop(&mut self) {
        if !self.handle.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.handle);
            }
        }
    }
}

/// Signals an existing daemon event (e.g. from `--editor` after saving config).
pub fn signal_named_event(name: PCWSTR) -> bool {
    let handle = match unsafe { OpenEventW(EVENT_MODIFY_STATE, false, name) } {
        Ok(h) => h,
        Err(_) => return false,
    };
    let ok = unsafe { SetEvent(handle).is_ok() };
    unsafe {
        let _ = CloseHandle(handle);
    }
    ok
}
