use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::size_of;

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1_ROUNDED_RECT, D2D1CreateFactory, ID2D1DCRenderTarget,
    ID2D1Factory,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_MEASURING_MODE_NATURAL,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER, DWriteCreateFactory,
    IDWriteFactory, IDWriteTextFormat,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
    CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, HBITMAP,
    HDC, HGDIOBJ, ReleaseDC, SelectObject,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, HWND_TOPMOST, RegisterClassW, SW_HIDE,
    SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos, ShowWindow,
    ULW_ALPHA, UpdateLayeredWindow, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{PCWSTR, w};

use crate::model::config::OverlayAppearance;
use crate::model::geometry::{MonitorInfo, QuickDropBarGeometry, RectI};

const OVERLAY_CLASS: PCWSTR = w!("ZoneFlowOverlayClass");

// Strict RAII guards guarantee 0 leaked GDI handles even on error or unwind paths.
struct ScreenDcGuard(HDC);
impl Drop for ScreenDcGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                ReleaseDC(None, self.0);
            }
        }
    }
}

struct MemDcGuard(HDC);
impl Drop for MemDcGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = DeleteDC(self.0);
            }
        }
    }
}

struct DibSelectionGuard {
    mem_dc: HDC,
    old_obj: HGDIOBJ,
    dib: HBITMAP,
}
impl Drop for DibSelectionGuard {
    fn drop(&mut self) {
        unsafe {
            if !self.mem_dc.is_invalid() && !self.old_obj.is_invalid() {
                SelectObject(self.mem_dc, self.old_obj);
            }
            if !self.dib.is_invalid() {
                let _ = DeleteObject(self.dib.into());
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum OverlayRenderMode {
    Hidden,
    FullZones {
        zones: Vec<RectI>,
        active_indices: Vec<usize>,
        layout_name: String,
    },
    QuickDropBar {
        zones: Vec<RectI>,
        bar: QuickDropBarGeometry,
        hovered_index: Option<usize>,
        layout_name: String,
    },
}

struct MonitorOverlayWindow {
    monitor_id: String,
    bounds: RectI,
    dpi: u32,
    hwnd: HWND,
    visible: bool,
    last_signature: u64,
}

impl Drop for MonitorOverlayWindow {
    fn drop(&mut self) {
        if !self.hwnd.0.is_null() {
            unsafe {
                let _ = DestroyWindow(self.hwnd);
            }
        }
    }
}

/// Bounded DirectWrite text format cache (prevents per-frame COM churn, capped at 16 entries).
struct TextFormatCache {
    dwrite: IDWriteFactory,
    formats: HashMap<(u16, bool), IDWriteTextFormat>,
}

impl TextFormatCache {
    fn new(dwrite: IDWriteFactory) -> Self {
        Self {
            dwrite,
            formats: HashMap::new(),
        }
    }

    fn get(&mut self, size: f32, bold: bool) -> Option<IDWriteTextFormat> {
        let clamped = if size.is_finite() {
            size.clamp(8.0, 96.0)
        } else {
            14.0
        };
        let key = ((clamped * 10.0).round() as u16, bold);
        if let Some(existing) = self.formats.get(&key) {
            return Some(existing.clone());
        }
        if self.formats.len() >= 16 {
            self.formats.clear();
        }
        let weight = if bold {
            DWRITE_FONT_WEIGHT_BOLD
        } else {
            DWRITE_FONT_WEIGHT_SEMI_BOLD
        };
        let fmt = unsafe {
            self.dwrite.CreateTextFormat(
                w!("Segoe UI"),
                None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                clamped,
                w!("en-US"),
            )
        }
        .ok()?;
        unsafe {
            let _ = fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
            let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
        }
        self.formats.insert(key, fmt.clone());
        Some(fmt)
    }
}

pub struct OverlayManager {
    _d2d_factory: ID2D1Factory,
    d2d_target: ID2D1DCRenderTarget,
    text_cache: TextFormatCache,
    windows: Vec<MonitorOverlayWindow>,
}

impl OverlayManager {
    pub fn new() -> Result<Self, String> {
        register_overlay_class();

        let d2d_factory: ID2D1Factory =
            unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None) }
                .map_err(|e| format!("D2D1CreateFactory failed: {e}"))?;

        let rt_props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        };
        let d2d_target = unsafe { d2d_factory.CreateDCRenderTarget(&rt_props) }
            .map_err(|e| format!("CreateDCRenderTarget failed: {e}"))?;

        let dwrite_factory: IDWriteFactory =
            unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED) }
                .map_err(|e| format!("DWriteCreateFactory failed: {e}"))?;

        Ok(Self {
            _d2d_factory: d2d_factory,
            d2d_target,
            text_cache: TextFormatCache::new(dwrite_factory),
            windows: Vec::new(),
        })
    }

    pub fn sync_monitors(&mut self, monitors: &[MonitorInfo]) {
        let same = self.windows.len() == monitors.len()
            && self.windows.iter().zip(monitors.iter()).all(|(w, m)| {
                w.monitor_id == m.id && w.bounds == m.bounds && w.dpi == m.dpi
            });
        if same {
            return;
        }
        self.windows.clear();
        for mon in monitors {
            if let Ok(hwnd) = create_overlay_hwnd(mon.bounds) {
                self.windows.push(MonitorOverlayWindow {
                    monitor_id: mon.id.clone(),
                    bounds: mon.bounds,
                    dpi: mon.dpi,
                    hwnd,
                    visible: false,
                    last_signature: 0,
                });
            }
        }
    }

    pub fn hide_all(&mut self) {
        for win in &mut self.windows {
            if win.visible {
                unsafe {
                    let _ = ShowWindow(win.hwnd, SW_HIDE);
                }
                win.visible = false;
                win.last_signature = 0;
            }
        }
    }

    pub fn render_monitor(
        &mut self,
        monitor_id: &str,
        mode: &OverlayRenderMode,
        appearance: &OverlayAppearance,
    ) {
        let Some(win) = self.windows.iter_mut().find(|w| w.monitor_id == monitor_id) else {
            return;
        };

        if matches!(mode, OverlayRenderMode::Hidden) {
            if win.visible {
                unsafe {
                    let _ = ShowWindow(win.hwnd, SW_HIDE);
                }
                win.visible = false;
                win.last_signature = 0;
            }
            return;
        }

        let sig = compute_render_signature(mode, appearance);
        if win.visible && win.last_signature == sig {
            return;
        }

        let _ = render_layered_window(
            &self.d2d_target,
            &mut self.text_cache,
            win,
            mode,
            appearance,
        );
        if !win.visible {
            unsafe {
                let _ = ShowWindow(win.hwnd, SW_SHOWNOACTIVATE);
                let _ = SetWindowPos(
                    win.hwnd,
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
            win.visible = true;
        }
        win.last_signature = sig;
    }
}

fn compute_render_signature(mode: &OverlayRenderMode, appearance: &OverlayAppearance) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    appearance.highlight_hex.hash(&mut h);
    appearance.inactive_opacity.to_bits().hash(&mut h);
    appearance.active_opacity.to_bits().hash(&mut h);
    appearance.corner_radius.to_bits().hash(&mut h);
    appearance.show_zone_numbers.hash(&mut h);
    appearance.show_zone_dimensions.hash(&mut h);
    match mode {
        OverlayRenderMode::Hidden => 0u8.hash(&mut h),
        OverlayRenderMode::FullZones {
            zones,
            active_indices,
            layout_name,
        } => {
            1u8.hash(&mut h);
            zones.hash(&mut h);
            active_indices.hash(&mut h);
            layout_name.hash(&mut h);
        }
        OverlayRenderMode::QuickDropBar {
            zones,
            bar,
            hovered_index,
            layout_name,
        } => {
            2u8.hash(&mut h);
            zones.hash(&mut h);
            bar.pill_rect.hash(&mut h);
            hovered_index.hash(&mut h);
            layout_name.hash(&mut h);
        }
    }
    h.finish()
}

fn render_layered_window(
    target: &ID2D1DCRenderTarget,
    text_cache: &mut TextFormatCache,
    win: &MonitorOverlayWindow,
    mode: &OverlayRenderMode,
    appearance: &OverlayAppearance,
) -> Result<(), String> {
    let w = win.bounds.width().clamp(1, 16384);
    let h = win.bounds.height().clamp(1, 16384);
    let scale = (win.dpi as f32 / 96.0).clamp(1.0, 4.0);
    let ox = win.bounds.left;
    let oy = win.bounds.top;

    unsafe {
        let screen_dc = ScreenDcGuard(GetDC(None));
        if screen_dc.0.is_invalid() {
            return Err("GetDC(None) failed".into());
        }
        let mem_dc = MemDcGuard(CreateCompatibleDC(Some(screen_dc.0)));
        if mem_dc.0.is_invalid() {
            return Err("CreateCompatibleDC failed".into());
        }

        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };

        let mut bits: *mut c_void = std::ptr::null_mut();
        let dib = CreateDIBSection(Some(mem_dc.0), &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
            .map_err(|e| format!("CreateDIBSection failed: {e}"))?;
        let old_obj = SelectObject(mem_dc.0, dib.into());
        let _dib_guard = DibSelectionGuard {
            mem_dc: mem_dc.0,
            old_obj,
            dib,
        };

        let bind_rect = RECT {
            left: 0,
            top: 0,
            right: w,
            bottom: h,
        };
        if target.BindDC(mem_dc.0, &bind_rect).is_ok() {
            target.BeginDraw();
            target.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }));

            match mode {
                OverlayRenderMode::FullZones {
                    zones,
                    active_indices,
                    layout_name,
                } => {
                    draw_full_zones(
                        target,
                        text_cache,
                        zones,
                        active_indices,
                        layout_name,
                        ox,
                        oy,
                        w,
                        scale,
                        appearance,
                    );
                }
                OverlayRenderMode::QuickDropBar {
                    zones,
                    bar,
                    hovered_index,
                    layout_name,
                } => {
                    draw_quick_drop_bar(
                        target,
                        text_cache,
                        zones,
                        bar,
                        *hovered_index,
                        layout_name,
                        ox,
                        oy,
                        scale,
                        appearance,
                    );
                }
                OverlayRenderMode::Hidden => {}
            }

            let _ = target.EndDraw(None, None);
        }

        let dst_pt = POINT { x: ox, y: oy };
        let size = SIZE { cx: w, cy: h };
        let src_pt = POINT { x: 0, y: 0 };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };

        let _ = UpdateLayeredWindow(
            win.hwnd,
            Some(screen_dc.0),
            Some(&dst_pt),
            Some(&size),
            Some(mem_dc.0),
            Some(&src_pt),
            COLORREF(0),
            Some(&blend),
            ULW_ALPHA,
        );
    }

    Ok(())
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_full_zones(
    target: &ID2D1DCRenderTarget,
    text_cache: &mut TextFormatCache,
    zones: &[RectI],
    active_indices: &[usize],
    layout_name: &str,
    ox: i32,
    oy: i32,
    mon_w: i32,
    scale: f32,
    appearance: &OverlayAppearance,
) {
    let (ar, ag, ab) = appearance.highlight_rgb();
    let accent = (ar as f32 / 255.0, ag as f32 / 255.0, ab as f32 / 255.0);
    let radius = if appearance.corner_radius.is_finite() {
        appearance.corner_radius.clamp(0.0, 32.0) * scale
    } else {
        12.0 * scale
    };

    let inactive_fill = color(0.09, 0.12, 0.18, appearance.inactive_opacity.clamp(0.08, 0.70));
    let inactive_border = color(0.75, 0.82, 0.94, 0.42);
    let active_fill = color(accent.0, accent.1, accent.2, appearance.active_opacity.clamp(0.18, 0.85));
    let active_border = color(accent.0, accent.1, accent.2, 0.96);
    let text_color = color(0.96, 0.98, 1.0, 0.95);
    let subtext_color = color(0.84, 0.90, 0.98, 0.78);

    let Ok(b_inactive_fill) = (unsafe { target.CreateSolidColorBrush(&inactive_fill, None) }) else {
        return;
    };
    let Ok(b_inactive_border) = (unsafe { target.CreateSolidColorBrush(&inactive_border, None) }) else {
        return;
    };
    let Ok(b_active_fill) = (unsafe { target.CreateSolidColorBrush(&active_fill, None) }) else {
        return;
    };
    let Ok(b_active_border) = (unsafe { target.CreateSolidColorBrush(&active_border, None) }) else {
        return;
    };
    let Ok(b_text) = (unsafe { target.CreateSolidColorBrush(&text_color, None) }) else {
        return;
    };
    let Ok(b_subtext) = (unsafe { target.CreateSolidColorBrush(&subtext_color, None) }) else {
        return;
    };

    let num_fmt = text_cache.get(36.0 * scale, true);
    let sub_fmt = text_cache.get(13.0 * scale, false);

    for (idx, z) in zones.iter().enumerate() {
        let local = z.offset(-ox, -oy);
        let d2d_rect = to_d2d_rect(local);
        let rr = D2D1_ROUNDED_RECT {
            rect: d2d_rect,
            radiusX: radius,
            radiusY: radius,
        };
        let is_active = active_indices.contains(&idx);
        unsafe {
            if is_active {
                target.FillRoundedRectangle(&rr, &b_active_fill);
                target.DrawRoundedRectangle(&rr, &b_active_border, 3.0 * scale, None);
            } else {
                target.FillRoundedRectangle(&rr, &b_inactive_fill);
                target.DrawRoundedRectangle(&rr, &b_inactive_border, 1.5 * scale, None);
            }

            if appearance.show_zone_numbers
                && let Some(fmt) = &num_fmt {
                    let label = format!("{}", idx + 1);
                    let wide: Vec<u16> = label.encode_utf16().collect();
                    let label_rect = D2D_RECT_F {
                        left: d2d_rect.left,
                        top: d2d_rect.top,
                        right: d2d_rect.right,
                        bottom: d2d_rect.bottom
                            - if appearance.show_zone_dimensions {
                                22.0 * scale
                            } else {
                                0.0
                            },
                    };
                    target.DrawText(
                        &wide,
                        fmt,
                        &label_rect,
                        &b_text,
                        D2D1_DRAW_TEXT_OPTIONS_NONE,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }

            if appearance.show_zone_dimensions
                && let Some(fmt) = &sub_fmt {
                    let dims = format!("{} × {}", z.width(), z.height());
                    let wide: Vec<u16> = dims.encode_utf16().collect();
                    let cy = (d2d_rect.top + d2d_rect.bottom) * 0.5;
                    let sub_rect = D2D_RECT_F {
                        left: d2d_rect.left,
                        top: cy + 16.0 * scale,
                        right: d2d_rect.right,
                        bottom: cy + 40.0 * scale,
                    };
                    target.DrawText(
                        &wide,
                        fmt,
                        &sub_rect,
                        &b_subtext,
                        D2D1_DRAW_TEXT_OPTIONS_NONE,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
        }
    }

    if active_indices.len() >= 2 {
        let active_rects: Vec<RectI> = active_indices
            .iter()
            .filter_map(|&i| zones.get(i).copied())
            .collect();
        if let Some(union_rect) = RectI::union_many(&active_rects) {
            let local = union_rect.offset(-ox, -oy);
            let rr = D2D1_ROUNDED_RECT {
                rect: to_d2d_rect(local),
                radiusX: radius,
                radiusY: radius,
            };
            unsafe {
                target.DrawRoundedRectangle(&rr, &b_active_border, 4.5 * scale, None);
            }
        }
    }

    if !layout_name.is_empty() {
        let pill_w = 240.0 * scale;
        let pill_h = 30.0 * scale;
        let mid_x = (mon_w as f32) * 0.5;
        let badge_rect = D2D_RECT_F {
            left: mid_x - pill_w * 0.5,
            top: 14.0 * scale,
            right: mid_x + pill_w * 0.5,
            bottom: 14.0 * scale + pill_h,
        };
        let badge_rr = D2D1_ROUNDED_RECT {
            rect: badge_rect,
            radiusX: 15.0 * scale,
            radiusY: 15.0 * scale,
        };
        let badge_bg = color(0.06, 0.09, 0.15, 0.84);
        if let Ok(b_badge) = unsafe { target.CreateSolidColorBrush(&badge_bg, None) } {
            unsafe {
                target.FillRoundedRectangle(&badge_rr, &b_badge);
                target.DrawRoundedRectangle(&badge_rr, &b_inactive_border, 1.0 * scale, None);
            }
            if let Some(fmt) = &sub_fmt {
                let caption = if active_indices.len() >= 2 {
                    format!("{} • Span {} zones", layout_name, active_indices.len())
                } else {
                    format!("{} • Ctrl to span", layout_name)
                };
                let wide: Vec<u16> = caption.encode_utf16().collect();
                unsafe {
                    target.DrawText(
                        &wide,
                        fmt,
                        &badge_rect,
                        &b_text,
                        D2D1_DRAW_TEXT_OPTIONS_NONE,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_quick_drop_bar(
    target: &ID2D1DCRenderTarget,
    text_cache: &mut TextFormatCache,
    zones: &[RectI],
    bar: &QuickDropBarGeometry,
    hovered_index: Option<usize>,
    layout_name: &str,
    ox: i32,
    oy: i32,
    scale: f32,
    appearance: &OverlayAppearance,
) {
    let (ar, ag, ab) = appearance.highlight_rgb();
    let accent = (ar as f32 / 255.0, ag as f32 / 255.0, ab as f32 / 255.0);

    if let Some(idx) = hovered_index
        && let Some(target_zone) = zones.get(idx) {
            let local = target_zone.offset(-ox, -oy);
            let rr = D2D1_ROUNDED_RECT {
                rect: to_d2d_rect(local),
                radiusX: appearance.corner_radius * scale,
                radiusY: appearance.corner_radius * scale,
            };
            let ghost_fill = color(accent.0, accent.1, accent.2, 0.22);
            let ghost_border = color(accent.0, accent.1, accent.2, 0.85);
            if let (Ok(bf), Ok(bb)) = (
                unsafe { target.CreateSolidColorBrush(&ghost_fill, None) },
                unsafe { target.CreateSolidColorBrush(&ghost_border, None) },
            ) {
                unsafe {
                    target.FillRoundedRectangle(&rr, &bf);
                    target.DrawRoundedRectangle(&rr, &bb, 2.5 * scale, None);
                }
            }
        }

    let pill_local = to_d2d_rect(bar.pill_rect.offset(-ox, -oy));
    let pill_rr = D2D1_ROUNDED_RECT {
        rect: pill_local,
        radiusX: 14.0 * scale,
        radiusY: 14.0 * scale,
    };

    let pill_bg = color(0.08, 0.10, 0.16, 0.90);
    let pill_border = color(0.65, 0.76, 0.94, 0.45);
    let mini_bg = color(0.18, 0.23, 0.34, 0.82);
    let mini_hover = color(accent.0, accent.1, accent.2, 0.88);
    let text_c = color(0.95, 0.97, 1.0, 0.95);

    let (Ok(b_bg), Ok(b_border), Ok(b_mini), Ok(b_hover), Ok(b_text)) = (
        unsafe { target.CreateSolidColorBrush(&pill_bg, None) },
        unsafe { target.CreateSolidColorBrush(&pill_border, None) },
        unsafe { target.CreateSolidColorBrush(&mini_bg, None) },
        unsafe { target.CreateSolidColorBrush(&mini_hover, None) },
        unsafe { target.CreateSolidColorBrush(&text_c, None) },
    ) else {
        return;
    };

    unsafe {
        target.FillRoundedRectangle(&pill_rr, &b_bg);
        target.DrawRoundedRectangle(&pill_rr, &b_border, 1.2 * scale, None);
    }

    if let Some(fmt) = text_cache.get(12.0 * scale, true) {
        let header_rect = D2D_RECT_F {
            left: pill_local.left + 8.0 * scale,
            top: pill_local.top + 4.0 * scale,
            right: pill_local.right - 8.0 * scale,
            bottom: pill_local.top + 26.0 * scale,
        };
        let caption = format!("Quick Drop • {}", layout_name);
        let wide: Vec<u16> = caption.encode_utf16().collect();
        unsafe {
            target.DrawText(
                &wide,
                &fmt,
                &header_rect,
                &b_text,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }

    let mini_num_fmt = text_cache.get(13.0 * scale, true);
    for (idx, mz) in bar.mini_zones.iter().enumerate() {
        let m_rect = to_d2d_rect(mz.offset(-ox, -oy));
        let m_rr = D2D1_ROUNDED_RECT {
            rect: m_rect,
            radiusX: 6.0 * scale,
            radiusY: 6.0 * scale,
        };
        let is_hot = hovered_index == Some(idx);
        unsafe {
            target.FillRoundedRectangle(&m_rr, if is_hot { &b_hover } else { &b_mini });
            target.DrawRoundedRectangle(
                &m_rr,
                &b_border,
                if is_hot { 1.8 * scale } else { 1.0 * scale },
                None,
            );
            if let Some(fmt) = &mini_num_fmt {
                let num = format!("{}", idx + 1);
                let wide: Vec<u16> = num.encode_utf16().collect();
                target.DrawText(
                    &wide,
                    fmt,
                    &m_rect,
                    &b_text,
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
        }
    }
}

#[inline]
fn color(r: f32, g: f32, b: f32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r, g, b, a }
}

#[inline]
fn to_d2d_rect(r: RectI) -> D2D_RECT_F {
    D2D_RECT_F {
        left: r.left as f32,
        top: r.top as f32,
        right: r.right as f32,
        bottom: r.bottom as f32,
    }
}

fn register_overlay_class() {
    let hinstance = unsafe { GetModuleHandleW(None).unwrap_or_default() };
    let wc = WNDCLASSW {
        lpfnWndProc: Some(overlay_wnd_proc),
        hInstance: hinstance.into(),
        lpszClassName: OVERLAY_CLASS,
        ..Default::default()
    };
    unsafe {
        let _ = RegisterClassW(&wc);
    }
}

fn create_overlay_hwnd(bounds: RectI) -> Result<HWND, String> {
    let hinstance = unsafe { GetModuleHandleW(None).unwrap_or_default() };
    let ex_style = WS_EX_LAYERED
        | WS_EX_TRANSPARENT
        | WS_EX_TOOLWINDOW
        | WS_EX_NOACTIVATE
        | WS_EX_TOPMOST;
    unsafe {
        CreateWindowExW(
            ex_style,
            OVERLAY_CLASS,
            w!("ZoneFlow Overlay"),
            WS_POPUP,
            bounds.left,
            bounds.top,
            bounds.width().max(1),
            bounds.height().max(1),
            None,
            None,
            Some(hinstance.into()),
            None,
        )
        .map_err(|e| format!("CreateWindowExW overlay failed: {e}"))
    }
}

unsafe extern "system" fn overlay_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::layout::builtin_layouts;
    use windows::Win32::System::Threading::{
        GR_GDIOBJECTS, GR_USEROBJECTS, GetCurrentProcess, GetGuiResources,
    };

    #[test]
    fn repeated_direct2d_overlay_renders_leak_zero_gdi_and_user_handles() {
        let mon = MonitorInfo {
            id: "TEST_MON".into(),
            friendly_name: "Test".into(),
            bounds: RectI::new(0, 0, 1280, 720),
            work_area: RectI::new(0, 0, 1280, 680),
            dpi: 96,
            is_primary: true,
        };
        let layout = &builtin_layouts()[3]; // Coding IDE
        let zones = layout.compute_screen_rects(mon.work_area, mon.dpi);
        let bar = QuickDropBarGeometry::compute(&mon, &layout.normalized_zones());
        let appearance = OverlayAppearance::default();

        let mut ov = OverlayManager::new().expect("OverlayManager::new");
        ov.sync_monitors(std::slice::from_ref(&mon));

        // Warm up once so COM/Direct2D internal one-time pools settle
        ov.render_monitor(
            &mon.id,
            &OverlayRenderMode::FullZones {
                zones: zones.clone(),
                active_indices: vec![0],
                layout_name: layout.name.clone(),
            },
            &appearance,
        );
        ov.hide_all();

        let proc = unsafe { GetCurrentProcess() };
        let gdi_before = unsafe { GetGuiResources(proc, GR_GDIOBJECTS) };
        let user_before = unsafe { GetGuiResources(proc, GR_USEROBJECTS) };

        // Stress 60 alternating renders across FullZones (single + multi-span) and QuickDropBar
        for i in 0..60 {
            let mode = match i % 3 {
                0 => OverlayRenderMode::FullZones {
                    zones: zones.clone(),
                    active_indices: vec![i % zones.len()],
                    layout_name: layout.name.clone(),
                },
                1 => OverlayRenderMode::FullZones {
                    zones: zones.clone(),
                    active_indices: vec![0, 1],
                    layout_name: layout.name.clone(),
                },
                _ => OverlayRenderMode::QuickDropBar {
                    zones: zones.clone(),
                    bar: bar.clone(),
                    hovered_index: Some(i % zones.len()),
                    layout_name: layout.name.clone(),
                },
            };
            ov.render_monitor(&mon.id, &mode, &appearance);
        }
        ov.hide_all();

        let gdi_after = unsafe { GetGuiResources(proc, GR_GDIOBJECTS) };
        let user_after = unsafe { GetGuiResources(proc, GR_USEROBJECTS) };

        assert_eq!(
            gdi_before, gdi_after,
            "GDI handle leak detected: before={gdi_before}, after={gdi_after}"
        );
        assert_eq!(
            user_before, user_after,
            "USER handle leak detected: before={user_before}, after={user_after}"
        );
    }
}
