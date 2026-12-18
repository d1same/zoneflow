use egui::{Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};

use crate::editor::theme::Palette;
use crate::model::config::OverlayAppearance;
use crate::model::geometry::{MonitorInfo, RectI};
use crate::model::layout::{LayoutKind, ZoneLayout};

/// Draws a sleek miniature preview thumbnail of a layout inside `rect`.
pub fn draw_layout_thumbnail(
    ui: &mut egui::Ui,
    rect: Rect,
    layout: &ZoneLayout,
    selected: bool,
    hovered: bool,
    p: Palette,
) {
    let painter = ui.painter();
    let bg = if selected {
        p.accent_soft
    } else if hovered {
        if p.dark {
            Color32::from_rgb(30, 38, 54)
        } else {
            Color32::from_rgb(233, 239, 249)
        }
    } else {
        p.bg_subtle
    };
    let border = if selected {
        p.accent
    } else if hovered {
        p.accent.gamma_multiply(0.6)
    } else {
        p.border
    };

    painter.rect_filled(rect, CornerRadius::same(10), bg);
    painter.rect_stroke(
        rect,
        CornerRadius::same(10),
        Stroke::new(if selected { 2.0_f32 } else { 1.0_f32 }, border),
        StrokeKind::Inside,
    );

    let inner = rect.shrink(8.0);
    let zones = layout.normalized_zones();
    let is_canvas = matches!(layout.kind, LayoutKind::Canvas(_));

    for (idx, z) in zones.iter().enumerate() {
        let r = Rect::from_min_size(
            Pos2::new(
                inner.left() + z.x * inner.width(),
                inner.top() + z.y * inner.height(),
            ),
            Vec2::new(z.w * inner.width(), z.h * inner.height()),
        )
        .shrink(1.5);

        let zone_fill = if selected {
            let mult = if is_canvas && idx == 0 {
                0.38
            } else if is_canvas {
                0.20
            } else if p.dark {
                0.36
            } else {
                0.25
            };
            p.accent.gamma_multiply(mult)
        } else if p.dark {
            if is_canvas && idx == 0 {
                Color32::from_rgba_unmultiplied(64, 78, 104, 215)
            } else {
                Color32::from_rgba_unmultiplied(47, 57, 77, 190)
            }
        } else if is_canvas && idx == 0 {
            Color32::from_rgba_unmultiplied(198, 210, 229, 225)
        } else {
            Color32::from_rgba_unmultiplied(216, 224, 237, 200)
        };
        let zone_stroke = if selected {
            p.accent.gamma_multiply(0.85)
        } else if p.dark {
            Color32::from_rgb(76, 90, 118)
        } else {
            Color32::from_rgb(172, 184, 206)
        };

        painter.rect_filled(r, CornerRadius::same(4), zone_fill);
        painter.rect_stroke(
            r,
            CornerRadius::same(4),
            Stroke::new(1.0_f32, zone_stroke),
            StrokeKind::Inside,
        );
    }
}

/// Interactive multi-monitor arrangement selector (rendered when 2+ monitors are connected).
/// Clean Windows 11 Display Settings-style numbered spatial map (strictly clipped so text
/// never overflows on portrait/mixed monitors) paired with crisp clickable display chips below.
pub fn draw_monitor_map(
    ui: &mut egui::Ui,
    monitors: &[MonitorInfo],
    selected_idx: usize,
    p: Palette,
) -> Option<usize> {
    if monitors.is_empty() {
        return None;
    }

    let mut clicked = None;

    let desired = Vec2::new(ui.available_width(), 78.0);
    let (response, painter) = ui.allocate_painter(desired, Sense::click());
    let container = response.rect;

    painter.rect_filled(container, CornerRadius::same(10), p.bg_subtle);
    painter.rect_stroke(
        container,
        CornerRadius::same(10),
        Stroke::new(1.0_f32, p.border),
        StrokeKind::Inside,
    );

    let union = RectI::union_many(&monitors.iter().map(|m| m.bounds).collect::<Vec<_>>())
        .unwrap_or(RectI::new(0, 0, 1920, 1080));
    let inner = container.shrink2(Vec2::new(16.0, 10.0));
    let sx = inner.width() / (union.width().max(1) as f32);
    let sy = inner.height() / (union.height().max(1) as f32);
    let scale = sx.min(sy);
    let drawn_w = union.width() as f32 * scale;
    let drawn_h = union.height() as f32 * scale;
    let base_x = inner.left() + (inner.width() - drawn_w) * 0.5;
    let base_y = inner.top() + (inner.height() - drawn_h) * 0.5;

    let click_pos = if response.clicked() {
        response.interact_pointer_pos()
    } else {
        None
    };
    let hover_pos = ui.input(|i| i.pointer.hover_pos());

    for (idx, mon) in monitors.iter().enumerate() {
        let r = Rect::from_min_size(
            Pos2::new(
                base_x + (mon.bounds.left - union.left) as f32 * scale,
                base_y + (mon.bounds.top - union.top) as f32 * scale,
            ),
            Vec2::new(
                (mon.bounds.width() as f32 * scale).max(28.0),
                (mon.bounds.height() as f32 * scale).max(28.0),
            ),
        )
        .shrink(2.5);

        let is_sel = idx == selected_idx;
        let is_hov = hover_pos.is_some_and(|pt| r.contains(pt));
        let fill = if is_sel {
            p.accent_soft
        } else if is_hov {
            if p.dark {
                Color32::from_rgb(36, 45, 64)
            } else {
                Color32::from_rgb(232, 238, 248)
            }
        } else {
            p.bg_card
        };
        let stroke_c = if is_sel {
            p.accent
        } else if is_hov {
            p.accent.gamma_multiply(0.65)
        } else {
            p.border
        };

        painter.rect_filled(r, CornerRadius::same(6), fill);
        painter.rect_stroke(
            r,
            CornerRadius::same(6),
            Stroke::new(if is_sel { 2.0_f32 } else { 1.0_f32 }, stroke_c),
            StrokeKind::Inside,
        );

        let clipped = painter.with_clip_rect(r.shrink(2.0));
        let show_res = r.width() >= 96.0 && r.height() >= 48.0;
        let num_center = if show_res {
            r.center() - Vec2::new(0.0, 7.0)
        } else {
            r.center()
        };
        clipped.text(
            num_center,
            egui::Align2::CENTER_CENTER,
            format!("{}", idx + 1),
            FontId::proportional(if show_res { 15.0 } else { 14.0 }),
            if is_sel { p.accent_text } else { p.text_primary },
        );
        if show_res {
            let res = format!("{}×{}", mon.bounds.width(), mon.bounds.height());
            clipped.text(
                r.center() + Vec2::new(0.0, 9.0),
                egui::Align2::CENTER_CENTER,
                res,
                FontId::proportional(10.0),
                p.text_secondary,
            );
        }

        if mon.is_primary {
            clipped.circle_filled(Pos2::new(r.right() - 7.0, r.top() + 7.0), 3.0, p.accent);
        }

        if let Some(pos) = click_pos
            && r.contains(pos)
        {
            clicked = Some(idx);
        }
    }

    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
        for (idx, mon) in monitors.iter().enumerate() {
            let is_sel = idx == selected_idx;
            let orient = if mon.bounds.height() > mon.bounds.width() {
                "Portrait"
            } else if mon.is_primary {
                "Primary"
            } else {
                "Landscape"
            };
            let label = format!(
                "Display {}  •  {}×{}  ({})",
                idx + 1,
                mon.bounds.width(),
                mon.bounds.height(),
                orient
            );
            let fill = if is_sel { p.accent_soft } else { p.bg_subtle };
            let stroke = if is_sel {
                Stroke::new(1.5_f32, p.accent)
            } else {
                Stroke::new(1.0_f32, p.border)
            };
            let txt_col = if is_sel {
                p.accent_text
            } else {
                p.text_primary
            };
            let font = FontId::proportional(12.0);
            let galley = ui
                .painter()
                .layout_no_wrap(label.clone(), font.clone(), txt_col);
            let desired = Vec2::new(galley.size().x + 24.0, 30.0);
            let (chip_rect, chip_resp) = ui.allocate_exact_size(desired, Sense::click());
            let chip_resp = if chip_resp.hovered() {
                chip_resp.on_hover_cursor(egui::CursorIcon::PointingHand)
            } else {
                chip_resp
            };
            let bg = if is_sel {
                fill
            } else if chip_resp.hovered() {
                if p.dark {
                    Color32::from_rgb(38, 47, 66)
                } else {
                    Color32::from_rgb(227, 233, 244)
                }
            } else {
                fill
            };
            let bd = if is_sel {
                stroke
            } else if chip_resp.hovered() {
                Stroke::new(1.0_f32, p.accent.gamma_multiply(0.7))
            } else {
                stroke
            };
            let chip_painter = ui.painter();
            chip_painter.rect_filled(chip_rect, CornerRadius::same(8), bg);
            chip_painter.rect_stroke(chip_rect, CornerRadius::same(8), bd, StrokeKind::Inside);
            chip_painter.text(
                chip_rect.center(),
                egui::Align2::CENTER_CENTER,
                label,
                font,
                txt_col,
            );
            if chip_resp.clicked() {
                clicked = Some(idx);
            }
        }
    });

    clicked
}

/// Live miniature preview of the Direct2D drag overlay on the Appearance page.
pub fn draw_overlay_live_preview(ui: &mut egui::Ui, appearance: &OverlayAppearance, p: Palette) {
    let desired = Vec2::new(ui.available_width(), 146.0);
    let (rect, _) = ui.allocate_exact_size(desired, Sense::hover());
    let painter = ui.painter();

    let backdrop = Color32::from_rgb(20, 29, 46);
    painter.rect_filled(rect, CornerRadius::same(12), backdrop);
    painter.rect_stroke(
        rect,
        CornerRadius::same(12),
        Stroke::new(1.0_f32, p.border),
        StrokeKind::Inside,
    );

    let (ar, ag, ab) = appearance.highlight_rgb();
    let radius = (appearance.corner_radius * 0.65).clamp(0.0, 16.0) as u8;
    let inactive_a = (appearance.inactive_opacity.clamp(0.05, 0.70) * 255.0) as u8;
    let active_a = (appearance.active_opacity.clamp(0.15, 0.85) * 255.0) as u8;

    let inner = rect.shrink(12.0);
    let left_r = Rect::from_min_max(
        inner.min,
        Pos2::new(inner.left() + inner.width() * 0.58 - 4.0, inner.max.y),
    );
    let tr = Rect::from_min_max(
        Pos2::new(inner.left() + inner.width() * 0.58 + 4.0, inner.min.y),
        Pos2::new(inner.max.x, inner.center().y - 4.0),
    );
    let br = Rect::from_min_max(
        Pos2::new(inner.left() + inner.width() * 0.58 + 4.0, inner.center().y + 4.0),
        inner.max,
    );

    let zones = [
        (left_r, true, "1", "1180 × 1020"),
        (tr, false, "2", "720 × 586"),
        (br, false, "3", "720 × 422"),
    ];
    for (r, is_active, num, dims) in zones {
        let fill = if is_active {
            Color32::from_rgba_unmultiplied(ar, ag, ab, active_a)
        } else {
            Color32::from_rgba_unmultiplied(24, 32, 48, inactive_a.max(40))
        };
        let stroke = if is_active {
            Stroke::new(2.0_f32, Color32::from_rgb(ar, ag, ab))
        } else {
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(190, 208, 236, 110))
        };
        painter.rect_filled(r, CornerRadius::same(radius), fill);
        painter.rect_stroke(r, CornerRadius::same(radius), stroke, StrokeKind::Inside);

        if appearance.show_zone_numbers {
            let y_off = if appearance.show_zone_dimensions { -7.0 } else { 0.0 };
            painter.text(
                r.center() + Vec2::new(0.0, y_off),
                egui::Align2::CENTER_CENTER,
                num,
                FontId::proportional(18.0),
                Color32::WHITE,
            );
        }
        if appearance.show_zone_dimensions {
            let y_off = if appearance.show_zone_numbers { 10.0 } else { 0.0 };
            painter.text(
                r.center() + Vec2::new(0.0, y_off),
                egui::Align2::CENTER_CENTER,
                dims,
                FontId::proportional(10.0),
                Color32::from_rgba_unmultiplied(226, 236, 250, 205),
            );
        }
    }
}
