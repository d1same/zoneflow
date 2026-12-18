use std::ffi::c_void;
use std::mem::size_of;
use std::path::Path;

use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GWL_EXSTYLE, GWL_STYLE, GetClassNameW, GetForegroundWindow, GetWindow,
    GetWindowLongPtrW, GetWindowRect, GetWindowTextLengthW, GetWindowTextW,
    GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, IsZoomed, SW_RESTORE,
    SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOZORDER, SetWindowPos, ShowWindow, WS_CHILD,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_THICKFRAME, GW_OWNER,
};
use windows::core::{BOOL, PWSTR};

use crate::model::geometry::{RectI, compensate_dwm_borders};
use crate::model::rules::{WindowIdentity, is_excluded_process};

const SHELL_CLASSES: &[&str] = &[
    "Progman",
    "WorkerW",
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
    "Windows.UI.Core.CoreWindow",
    "ZoneFlowOverlayClass",
    "ZoneFlowDaemonClass",
];

pub fn hwnd_from_isize(raw: isize) -> HWND {
    HWND(raw as *mut c_void)
}

pub fn hwnd_to_isize(hwnd: HWND) -> isize {
    hwnd.0 as isize
}

pub fn is_window_alive(raw_hwnd: isize) -> bool {
    if raw_hwnd == 0 {
        return false;
    }
    unsafe { IsWindow(Some(hwnd_from_isize(raw_hwnd))).as_bool() }
}

pub fn get_foreground_window() -> Option<isize> {
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.0.is_null() {
        None
    } else {
        Some(hwnd_to_isize(hwnd))
    }
}

pub fn get_window_rect(raw_hwnd: isize) -> Option<RectI> {
    let mut r = RECT::default();
    unsafe { GetWindowRect(hwnd_from_isize(raw_hwnd), &mut r).ok()? };
    Some(RectI::new(r.left, r.top, r.right, r.bottom))
}

pub fn get_extended_frame_bounds(raw_hwnd: isize) -> Option<RectI> {
    let mut r = RECT::default();
    let res = unsafe {
        DwmGetWindowAttribute(
            hwnd_from_isize(raw_hwnd),
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&mut r as *mut RECT).cast(),
            size_of::<RECT>() as u32,
        )
    };
    if res.is_ok() {
        Some(RectI::new(r.left, r.top, r.right, r.bottom))
    } else {
        get_window_rect(raw_hwnd)
    }
}

pub fn is_window_cloaked(raw_hwnd: isize) -> bool {
    let mut cloaked: u32 = 0;
    let res = unsafe {
        DwmGetWindowAttribute(
            hwnd_from_isize(raw_hwnd),
            DWMWA_CLOAKED,
            (&mut cloaked as *mut u32).cast(),
            size_of::<u32>() as u32,
        )
    };
    res.is_ok() && cloaked != 0
}

pub fn get_window_class_name(raw_hwnd: isize) -> String {
    let mut buf = [0u16; 256];
    let len = unsafe { GetClassNameW(hwnd_from_isize(raw_hwnd), &mut buf) };
    if len <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..len as usize])
}

pub fn get_window_title(raw_hwnd: isize) -> String {
    let hwnd = hwnd_from_isize(raw_hwnd);
    let len = unsafe { GetWindowTextLengthW(hwnd) };
    if len <= 0 {
        return String::new();
    }
    let mut buf = vec![0u16; (len as usize) + 1];
    let actual = unsafe { GetWindowTextW(hwnd, &mut buf) };
    if actual <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..actual as usize])
}

pub fn get_window_process_name(raw_hwnd: isize) -> String {
    let mut pid: u32 = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd_from_isize(raw_hwnd), Some(&mut pid));
    }
    if pid == 0 {
        return String::new();
    }

    let handle = match unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) } {
        Ok(h) => h,
        Err(_) => return String::new(),
    };

    let mut buf = [0u16; 512];
    let mut size = buf.len() as u32;
    let ok = unsafe {
        QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut size,
        )
        .is_ok()
    };
    unsafe {
        let _ = CloseHandle(handle);
    }

    if !ok || size == 0 {
        return String::new();
    }
    let full = String::from_utf16_lossy(&buf[..size as usize]);
    Path::new(&full)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_string()
}

/// Checks if a top-level window is eligible for ZoneFlow snapping.
pub fn is_eligible_window(raw_hwnd: isize, excluded_apps: &[String]) -> bool {
    if raw_hwnd == 0 {
        return false;
    }
    let hwnd = hwnd_from_isize(raw_hwnd);
    unsafe {
        if !IsWindow(Some(hwnd)).as_bool() || !IsWindowVisible(hwnd).as_bool() {
            return false;
        }
        if IsIconic(hwnd).as_bool() {
            return false;
        }
    }
    if is_window_cloaked(raw_hwnd) {
        return false;
    }

    let style = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) } as u32;
    let ex_style = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;

    if (style & WS_CHILD.0) != 0 {
        return false;
    }
    // Must be resizable (thick frame) — excludes fixed dialogs, tooltips, and splash popups
    if (style & WS_THICKFRAME.0) == 0 {
        return false;
    }
    if (ex_style & WS_EX_TOOLWINDOW.0) != 0 || (ex_style & WS_EX_NOACTIVATE.0) != 0 {
        return false;
    }
    // Skip owned transient modal/popup windows
    if let Ok(owner) = unsafe { GetWindow(hwnd, GW_OWNER) }
        && !owner.0.is_null() {
            return false;
        }

    let class_name = get_window_class_name(raw_hwnd);
    if SHELL_CLASSES.iter().any(|&c| c.eq_ignore_ascii_case(&class_name)) {
        return false;
    }

    let proc_name = get_window_process_name(raw_hwnd);
    !is_excluded_process(&proc_name, excluded_apps)
}

/// Snaps a window to `target_visual` with DWM invisible-border compensation and
/// cross-monitor DPI recalculation. Returns true on success (false on UIPI/elevated denial).
pub fn snap_window_to_rect(raw_hwnd: isize, target_visual: RectI) -> bool {
    if raw_hwnd == 0 || target_visual.is_empty() {
        return false;
    }
    let hwnd = hwnd_from_isize(raw_hwnd);

    unsafe {
        if IsZoomed(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
    }

    let dpi_before = unsafe { GetDpiForWindow(hwnd) };
    let ok = apply_compensated_pos(raw_hwnd, target_visual);
    if !ok {
        return false;
    }

    // If moving to a monitor with a different DPI changed non-client metrics, run one precision pass
    let dpi_after = unsafe { GetDpiForWindow(hwnd) };
    if dpi_after != dpi_before {
        let _ = apply_compensated_pos(raw_hwnd, target_visual);
    }

    true
}

fn apply_compensated_pos(raw_hwnd: isize, target_visual: RectI) -> bool {
    let win_rect = match get_window_rect(raw_hwnd) {
        Some(r) => r,
        None => return false,
    };
    let ext_rect = get_extended_frame_bounds(raw_hwnd).unwrap_or(win_rect);
    let adjusted = compensate_dwm_borders(target_visual, win_rect, ext_rect);

    unsafe {
        SetWindowPos(
            hwnd_from_isize(raw_hwnd),
            None,
            adjusted.left,
            adjusted.top,
            adjusted.width(),
            adjusted.height(),
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        )
        .is_ok()
    }
}

/// Restores a window's width and height to `orig_rect` while keeping its top bar anchored
/// under the dragged position so unsnapping feels natural and never jumps away from the mouse.
pub fn restore_unsnapped_size(raw_hwnd: isize, orig_rect: RectI, cursor_x: i32) {
    let current = match get_window_rect(raw_hwnd) {
        Some(r) => r,
        None => return,
    };
    let target_w = orig_rect.width().max(320);
    let target_h = orig_rect.height().max(240);
    // Keep cursor proportionally aligned horizontally inside the restored titlebar
    let new_left = cursor_x - target_w / 2;
    let new_top = current.top;

    unsafe {
        let _ = SetWindowPos(
            hwnd_from_isize(raw_hwnd),
            None,
            new_left,
            new_top,
            target_w,
            target_h,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

/// Lists all currently visible eligible top-level windows with process name and title.
pub fn list_eligible_windows(excluded_apps: &[String]) -> Vec<WindowIdentity> {
    struct Ctx<'a> {
        excluded: &'a [String],
        out: Vec<WindowIdentity>,
    }

    unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = unsafe { &mut *(lparam.0 as *mut Ctx<'_>) };
        let raw = hwnd_to_isize(hwnd);
        if is_eligible_window(raw, ctx.excluded) {
            let process_name = get_window_process_name(raw);
            let title = get_window_title(raw);
            if !process_name.is_empty() {
                ctx.out.push(WindowIdentity {
                    hwnd: raw,
                    process_name,
                    title,
                });
            }
        }
        BOOL(1)
    }

    let mut ctx = Ctx {
        excluded: excluded_apps,
        out: Vec::new(),
    };
    unsafe {
        let _ = EnumWindows(Some(enum_cb), LPARAM((&mut ctx as *mut Ctx<'_>) as isize));
    }
    ctx.out
}
