use std::mem::size_of;

use windows::Win32::Foundation::{LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    DISPLAY_DEVICEW, EnumDisplayDevicesW, EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR,
    MONITORINFOEXW,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::core::{BOOL, PCWSTR};

use crate::model::geometry::{MonitorInfo, RectI};

const MONITORINFOF_PRIMARY: u32 = 1;

/// Enumerates all active monitors with hardware/EDID fingerprints, work areas, and effective DPI.
pub fn enumerate_monitors() -> Vec<MonitorInfo> {
    let mut monitors: Vec<MonitorInfo> = Vec::new();
    unsafe {
        let ptr = &mut monitors as *mut Vec<MonitorInfo>;
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(monitor_enum_proc),
            LPARAM(ptr as isize),
        );
    }

    // Sort left-to-right, then top-to-bottom for consistent UI ordering
    monitors.sort_by_key(|m| (m.bounds.left, m.bounds.top));

    // Guarantee unique IDs even if two identical displays share a generic fallback ID
    let mut counts = std::collections::HashMap::<String, usize>::new();
    for m in &mut monitors {
        let c = counts.entry(m.id.clone()).or_insert(0);
        *c += 1;
        if *c > 1 {
            m.id = format!("{}#{}", m.id, *c);
        }
    }

    monitors
}

unsafe extern "system" fn monitor_enum_proc(
    hmon: HMONITOR,
    _hdc: HDC,
    _rect: *mut RECT,
    data: LPARAM,
) -> BOOL {
    let list = unsafe { &mut *(data.0 as *mut Vec<MonitorInfo>) };

    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    if !unsafe { GetMonitorInfoW(hmon, &mut info.monitorInfo as *mut _ as *mut _) }.as_bool() {
        return BOOL(1);
    }

    let bounds = RectI::new(
        info.monitorInfo.rcMonitor.left,
        info.monitorInfo.rcMonitor.top,
        info.monitorInfo.rcMonitor.right,
        info.monitorInfo.rcMonitor.bottom,
    );
    let work_area = RectI::new(
        info.monitorInfo.rcWork.left,
        info.monitorInfo.rcWork.top,
        info.monitorInfo.rcWork.right,
        info.monitorInfo.rcWork.bottom,
    );
    let is_primary = (info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY) != 0;

    let mut dpi_x: u32 = 96;
    let mut dpi_y: u32 = 96;
    let dpi = if unsafe { GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) }.is_ok()
    {
        dpi_x.max(96)
    } else {
        96
    };

    let dev_name = utf16_cstr(&info.szDevice);
    let (hardware_id, model_name) = query_monitor_hardware_id(&info.szDevice, &dev_name);

    let id = if !hardware_id.is_empty() {
        hardware_id
    } else {
        format!("{}_{}x{}", dev_name, bounds.width(), bounds.height())
    };

    let trimmed_model = model_name.trim();
    let is_generic = trimmed_model.is_empty()
        || trimmed_model.eq_ignore_ascii_case("Generic PnP Monitor")
        || trimmed_model.eq_ignore_ascii_case("Generic Non-PnP Monitor");
    let orientation = if bounds.height() > bounds.width() {
        "Portrait"
    } else {
        "Landscape"
    };
    let label_base = if !is_generic {
        trimmed_model.to_string()
    } else {
        format!("{orientation} Display")
    };
    let primary_tag = if is_primary { " • Primary" } else { "" };
    let friendly_name = format!(
        "{} ({}×{} @ {}%){}",
        label_base,
        bounds.width(),
        bounds.height(),
        ((dpi as f32 / 96.0) * 100.0).round() as u32,
        primary_tag
    );

    list.push(MonitorInfo {
        id,
        friendly_name,
        bounds,
        work_area,
        dpi,
        is_primary,
    });

    BOOL(1)
}

fn query_monitor_hardware_id(device_buf: &[u16], fallback_name: &str) -> (String, String) {
    let mut dd = DISPLAY_DEVICEW {
        cb: size_of::<DISPLAY_DEVICEW>() as u32,
        ..Default::default()
    };
    let ok = unsafe {
        EnumDisplayDevicesW(PCWSTR(device_buf.as_ptr()), 0, &mut dd, 1) // EDD_GET_DEVICE_INTERFACE_NAME = 1
    }
    .as_bool();

    if ok {
        let dev_id = utf16_cstr(&dd.DeviceID);
        let dev_str = utf16_cstr(&dd.DeviceString);
        let clean_id = extract_stable_hardware_token(&dev_id);
        return (clean_id, dev_str);
    }
    (fallback_name.to_string(), String::new())
}

/// Extracts a clean, stable identifier from a Windows monitor device interface path
/// (e.g. `\\?\DISPLAY#DELA1B2#5&123456#...` -> `DELA1B2_5&123456`).
fn extract_stable_hardware_token(raw: &str) -> String {
    let parts: Vec<&str> = raw.split('#').collect();
    if parts.len() >= 3 {
        format!("{}_{}", parts[1], parts[2])
    } else {
        raw.trim().to_string()
    }
}

fn utf16_cstr(slice: &[u16]) -> String {
    let len = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
    String::from_utf16_lossy(&slice[..len])
}

/// Finds the monitor containing `(x, y)`, or the nearest monitor if outside bounds.
pub fn monitor_at_point(monitors: &[MonitorInfo], x: i32, y: i32) -> Option<usize> {
    if let Some((idx, _)) = monitors
        .iter()
        .enumerate()
        .find(|(_, m)| m.bounds.contains(x, y))
    {
        return Some(idx);
    }
    monitors
        .iter()
        .enumerate()
        .min_by_key(|(_, m)| m.bounds.dist_sq_to_point(x, y))
        .map(|(i, _)| i)
}
