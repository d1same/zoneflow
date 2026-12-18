use std::mem::size_of;

use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
    Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, GetCursorPos, HICON, IDI_APPLICATION, IMAGE_ICON,
    LR_DEFAULTSIZE, LR_SHARED, LoadIconW, LoadImageW, MF_CHECKED, MF_POPUP, MF_SEPARATOR,
    MF_STRING, PostMessageW, SetForegroundWindow, SetMenuDefaultItem, TPM_BOTTOMALIGN,
    TPM_LEFTALIGN, TPM_RETURNCMD, TrackPopupMenu, WM_NULL,
};
use windows::core::PCWSTR;

use crate::engine::hooks::WM_APP_TRAY_ICON;
use crate::model::config::WorkspaceProfile;
use crate::platform::dpi::is_taskbar_light_mode;

const TRAY_UID: u32 = 1;
const ICON_RES_COLOR: usize = 1;
const ICON_RES_TRAY_WHITE: usize = 2;
const ICON_RES_TRAY_BLACK: usize = 3;

pub const CMD_OPEN_EDITOR: u32 = 1001;
pub const CMD_ARRANGE_NOW: u32 = 1002;
pub const CMD_RESTORE_ZONES: u32 = 1003;
pub const CMD_TOGGLE_ZERO_GAP: u32 = 1004;
pub const CMD_TOGGLE_STARTUP: u32 = 1005;
pub const CMD_TOGGLE_PAUSE: u32 = 1006;
pub const CMD_QUIT: u32 = 1099;
pub const CMD_PROFILE_BASE: u32 = 2000;

/// Snapshot of menu inputs so `show_context_menu_for_hwnd` can run completely outside any RefCell borrow.
pub struct TrayMenuSnapshot {
    pub hwnd: HWND,
    pub profiles: Vec<WorkspaceProfile>,
    pub active_profile_id: String,
    pub zero_gap_mode: bool,
    pub startup_enabled: bool,
    pub paused: bool,
}

pub struct TrayIcon {
    hwnd: HWND,
    added: bool,
}

impl TrayIcon {
    pub fn create(hwnd: HWND, paused: bool) -> Self {
        let mut tray = Self { hwnd, added: false };
        let icon = load_theme_tray_icon();
        let nid = build_nid(hwnd, icon, tooltip_text(paused));
        if unsafe { Shell_NotifyIconW(NIM_ADD, &nid) }.as_bool() {
            tray.added = true;
        }
        tray
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    pub fn update_status(&self, paused: bool) {
        if !self.added {
            return;
        }
        let icon = load_theme_tray_icon();
        let nid = build_nid(self.hwnd, icon, tooltip_text(paused));
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }
}

/// Displays the native tray context menu safely outside any mutable daemon borrow
/// (TrackPopupMenu runs a nested Win32 modal loop that can re-enter daemon_wnd_proc).
pub fn show_context_menu_standalone(snap: &TrayMenuSnapshot) -> u32 {
    let menu = match unsafe { CreatePopupMenu() } {
        Ok(m) => m,
        Err(_) => return 0,
    };

    unsafe {
        append_item(
            menu,
            MF_STRING,
            CMD_OPEN_EDITOR as usize,
            "Open Layout Editor\tWin+Shift+~",
        );
        let _ = SetMenuDefaultItem(menu, CMD_OPEN_EDITOR, 0);
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());

        append_item(
            menu,
            MF_STRING,
            CMD_ARRANGE_NOW as usize,
            "Arrange Workspace\tWin+Alt+A",
        );
        append_item(
            menu,
            MF_STRING,
            CMD_RESTORE_ZONES as usize,
            "Restore Zones\tWin+Alt+R",
        );

        if let Ok(sub) = CreatePopupMenu() {
            for (idx, prof) in snap.profiles.iter().enumerate() {
                let flags = if prof.id == snap.active_profile_id {
                    MF_STRING | MF_CHECKED
                } else {
                    MF_STRING
                };
                append_item(sub, flags, (CMD_PROFILE_BASE as usize) + idx, &prof.name);
            }
            append_item(menu, MF_POPUP, sub.0 as usize, "Workspace Profile");
        }

        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let zg_flags = if snap.zero_gap_mode {
            MF_STRING | MF_CHECKED
        } else {
            MF_STRING
        };
        append_item(
            menu,
            zg_flags,
            CMD_TOGGLE_ZERO_GAP as usize,
            "Zero-Gap Mode (No Gaps)",
        );

        let startup_flags = if snap.startup_enabled {
            MF_STRING | MF_CHECKED
        } else {
            MF_STRING
        };
        append_item(
            menu,
            startup_flags,
            CMD_TOGGLE_STARTUP as usize,
            "Start with Windows",
        );

        let pause_label = if snap.paused {
            "Resume Snapping"
        } else {
            "Pause Snapping"
        };
        append_item(menu, MF_STRING, CMD_TOGGLE_PAUSE as usize, pause_label);
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        append_item(menu, MF_STRING, CMD_QUIT as usize, "Quit ZoneFlow");

        let _ = SetForegroundWindow(snap.hwnd);
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let cmd = TrackPopupMenu(
            menu,
            TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RETURNCMD,
            pt.x,
            pt.y,
            Some(0),
            snap.hwnd,
            None,
        );
        // Standard Win32 requirement so clicking outside dismisses future tray menus reliably
        let _ = PostMessageW(Some(snap.hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        cmd.0 as u32
    }
}

impl Drop for TrayIcon {
    fn drop(&mut self) {
        if self.added {
            let nid = NOTIFYICONDATAW {
                cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: self.hwnd,
                uID: TRAY_UID,
                ..Default::default()
            };
            unsafe {
                let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            }
        }
    }
}

fn tooltip_text(paused: bool) -> &'static str {
    if paused {
        "ZoneFlow (Paused) — Click to open Editor"
    } else {
        "ZoneFlow — Active (Win+Shift+~ for Editor)"
    }
}

/// Loads the theme-appropriate monochrome tray icon (black on light taskbar, white on dark taskbar)
/// with `LR_SHARED` so Windows manages the shared handle with zero GDI/USER leaks.
fn load_theme_tray_icon() -> HICON {
    let preferred = if is_taskbar_light_mode() {
        ICON_RES_TRAY_BLACK
    } else {
        ICON_RES_TRAY_WHITE
    };

    unsafe {
        if let Ok(hmod) = GetModuleHandleW(None) {
            for res_id in [preferred, ICON_RES_COLOR] {
                if let Ok(handle) = LoadImageW(
                    Some(HINSTANCE(hmod.0)),
                    PCWSTR(res_id as *const u16),
                    IMAGE_ICON,
                    0,
                    0,
                    LR_DEFAULTSIZE | LR_SHARED,
                ) && !handle.is_invalid()
                {
                    return HICON(handle.0);
                }
            }
        }
        LoadIconW(None, IDI_APPLICATION).unwrap_or_default()
    }
}

fn build_nid(hwnd: HWND, icon: HICON, tip: &str) -> NOTIFYICONDATAW {
    let mut nid = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_UID,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: WM_APP_TRAY_ICON,
        hIcon: icon,
        ..Default::default()
    };
    let wide: Vec<u16> = tip.encode_utf16().collect();
    let max_len = nid.szTip.len().saturating_sub(1);
    let n = wide.len().min(max_len);
    nid.szTip[..n].copy_from_slice(&wide[..n]);
    nid
}

unsafe fn append_item(
    menu: windows::Win32::UI::WindowsAndMessaging::HMENU,
    flags: windows::Win32::UI::WindowsAndMessaging::MENU_ITEM_FLAGS,
    id: usize,
    text: &str,
) {
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let _ = unsafe { AppendMenuW(menu, flags, id, PCWSTR(wide.as_ptr())) };
}
