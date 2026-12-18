use egui::{Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};

use crate::editor::theme::Palette;
use crate::model::config::OverlayAppearance;
use crate::model::geometry::{MonitorInfo, NormRect, RectI};
use crate::model::layout::{LayoutKind, SplitAxis, ZoneLayout};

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

    let inner = rect.shrink(7.0);
    let zones = layout.normalized_zones();
    let zone_fill = if selected {
        p.accent.gamma_multiply(if p.dark { 0.36 } else { 0.25 })
    } else if p.dark {
        Color32::from_rgb(47, 57, 77)
    } else {
        Color32::from_rgb(212, 220, 234)
    };
    let zone_stroke = if selected {
        p.accent.gamma_multiply(0.85)
    } else if p.dark {
        Color32::from_rgb(76, 90, 118)
    } else {
        Color32::from_rgb(176, 188, 210)
    };

    for z in zones {
        let r = Rect::from_min_size(
            Pos2::new(
                inner.left() + z.x * inner.width(),
                inner.top() + z.y * inner.height(),
            ),
            Vec2::new(z.w * inner.width(), z.h * inner.height()),
        )
        .shrink(1.5);
        painter.rect_filled(r, CornerRadius::same(3), zone_fill);
        painter.rect_stroke(
            r,
            CornerRadius::same(3),
            Stroke::new(1.0_f32, zone_stroke),
            StrokeKind::Inside,
        );
    }
}

/// Interactive multi-monitor arrangement selector (rendered when 2+ monitors are connected).
pub fn draw_monitor_map(
    ui: &mut egui::Ui,
    monitors: &[MonitorInfo],
    selected_idx: usize,
    p: Palette,
) -> Option<usize> {
    if monitors.is_empty() {
        return None;
    }

    let desired = Vec2::new(ui.available_width(), 88.0);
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
    let inner = container.shrink2(Vec2::new(18.0, 10.0));
    let sx = inner.width() / (union.width().max(1) as f32);
    let sy = inner.height() / (union.height().max(1) as f32);
    let scale = sx.min(sy);
    let drawn_w = union.width() as f32 * scale;
    let drawn_h = union.height() as f32 * scale;
    let base_x = inner.left() + (inner.width() - drawn_w) * 0.5;
    let base_y = inner.top() + (inner.height() - drawn_h) * 0.5;

    let mut clicked = None;
    let click_pos = if response.clicked() {
        response.interact_pointer_pos()
    } else {
        None
    };

    for (idx, mon) in monitors.iter().enumerate() {
        let r = Rect::from_min_size(
            Pos2::new(
                base_x + (mon.bounds.left - union.left) as f32 * scale,
                base_y + (mon.bounds.top - union.top) as f32 * scale,
            ),
            Vec2::new(
                mon.bounds.width() as f32 * scale,
                mon.bounds.height() as f32 * scale,
            ),
        )
        .shrink(3.0);

        let is_sel = idx == selected_idx;
        let fill = if is_sel { p.accent_soft } else { p.bg_card };
        let stroke_c = if is_sel { p.accent } else { p.border };

        painter.rect_filled(r, CornerRadius::same(7), fill);
        painter.rect_stroke(
            r,
            CornerRadius::same(7),
            Stroke::new(if is_sel { 2.0_f32 } else { 1.0_f32 }, stroke_c),
            StrokeKind::Inside,
        );

        let title = if mon.is_primary {
            format!("Display {} (Primary)", idx + 1)
        } else {
            format!("Display {}", idx + 1)
        };
        painter.text(
            r.center() - Vec2::new(0.0, 7.0),
            egui::Align2::CENTER_CENTER,
            title,
            FontId::proportional(12.0),
            p.text_primary,
        );
        let res = format!("{} × {}", mon.bounds.width(), mon.bounds.height());
        painter.text(
            r.center() + Vec2::new(0.0, 9.0),
            egui::Align2::CENTER_CENTER,
            res,
            FontId::proportional(10.5),
            p.text_secondary,
        );

        if let Some(pos) = click_pos
            && r.contains(pos)
        {
            clicked = Some(idx);
        }
    }

    clicked
}

/// State tracked during interactive editing of a layout canvas.
#[derive(Default)]
pub struct ZoneCanvasState {
    pub selected_zone: usize,
    pub dragging_divider: Option<Vec<bool>>,
    pub dragging_canvas_move: Option<(usize, Vec2)>,
    pub dragging_canvas_resize: Option<usize>,
}

/// Spacious, responsive interactive Zone Editor canvas.
/// Returns `true` if `layout` was mutated.
pub fn draw_interactive_zone_editor(
    ui: &mut egui::Ui,
    layout: &mut ZoneLayout,
    monitor: Option<&MonitorInfo>,
    zero_gap_mode: bool,
    state: &mut ZoneCanvasState,
    p: Palette,
) -> bool {
    let mut changed = false;

    let aspect = monitor
        .map(|m| (m.work_area.width() as f32 / m.work_area.height().max(1) as f32).clamp(0.7, 3.0))
        .unwrap_or(16.0 / 9.0);
    let avail_w = ui.available_width().max(320.0);
    let max_h = 285.0;
    let draw_w = (max_h * aspect).min(avail_w);
    let draw_h = (draw_w / aspect).min(max_h);

    let (response, painter) =
        ui.allocate_painter(Vec2::new(avail_w, draw_h + 8.0), Sense::click_and_drag());
    let outer = response.rect;
    let canvas = Rect::from_center_size(outer.center(), Vec2::new(draw_w, draw_h));

    // Clean monitor bezel frame
    let frame_bg = if p.dark {
        Color32::from_rgb(13, 17, 26)
    } else {
        Color32::from_rgb(233, 238, 247)
    };
    painter.rect_filled(canvas, CornerRadius::same(12), frame_bg);
    painter.rect_stroke(
        canvas,
        CornerRadius::same(12),
        Stroke::new(1.5_f32, p.border),
        StrokeKind::Inside,
    );

    let inner = canvas.shrink(10.0);
    let norm_zones = layout.normalized_zones();
    if state.selected_zone >= norm_zones.len() && !norm_zones.is_empty() {
        state.selected_zone = norm_zones.len() - 1;
    }

    let pixel_rects =
        monitor.map(|m| layout.compute_screen_rects_ex(m.work_area, m.dpi, zero_gap_mode));
    let pointer_pos = response.interact_pointer_pos();
    let hover_pos = ui.input(|i| i.pointer.hover_pos());

    if !response.dragged() {
        state.dragging_divider = None;
        state.dragging_canvas_move = None;
        state.dragging_canvas_resize = None;
    }

    match &mut layout.kind {
        LayoutKind::Grid(root) => {
            let dividers = root.dividers();

            if response.drag_started()
                && let Some(pos) = pointer_pos
            {
                for div in &dividers {
                    let div_rect = divider_hit_rect(inner, div.parent_rect, div.axis, div.ratio);
                    if div_rect.contains(pos) {
                        state.dragging_divider = Some(div.path.clone());
                        break;
                    }
                }
            }

            if response.dragged()
                && let (Some(path), Some(pos)) = (state.dragging_divider.clone(), pointer_pos)
                && let Some(div) = dividers.iter().find(|d| d.path == path)
            {
                let parent_px = norm_to_ui_rect(inner, div.parent_rect);
                let new_ratio = match div.axis {
                    SplitAxis::Vertical => {
                        ((pos.x - parent_px.left()) / parent_px.width().max(1.0)).clamp(0.12, 0.88)
                    }
                    SplitAxis::Horizontal => {
                        ((pos.y - parent_px.top()) / parent_px.height().max(1.0)).clamp(0.12, 0.88)
                    }
                };
                let snapped = (new_ratio * 100.0).round() / 100.0;
                if root.set_divider_ratio(&path, snapped) {
                    changed = true;
                }
            }

            let fresh_zones = root.to_norm_rects();
            let fresh_dividers = root.dividers();

            if response.clicked()
                && let Some(pos) = pointer_pos
            {
                for (idx, nr) in fresh_zones.iter().enumerate() {
                    if norm_to_ui_rect(inner, *nr).contains(pos) {
                        state.selected_zone = idx;
                        break;
                    }
                }
            }

            let show_gap = !zero_gap_mode && layout.spacing > 0;
            draw_zone_boxes(
                &painter,
                inner,
                &fresh_zones,
                pixel_rects.as_deref(),
                state.selected_zone,
                hover_pos,
                p,
                false,
                show_gap,
            );

            for div in &fresh_dividers {
                let hit = divider_hit_rect(inner, div.parent_rect, div.axis, div.ratio);
                let is_dragging = state.dragging_divider.as_deref() == Some(div.path.as_slice());
                let is_hovered = hover_pos.is_some_and(|pt| hit.contains(pt));
                if is_hovered || is_dragging {
                    ui.ctx().set_cursor_icon(match div.axis {
                        SplitAxis::Vertical => egui::CursorIcon::ResizeHorizontal,
                        SplitAxis::Horizontal => egui::CursorIcon::ResizeVertical,
                    });
                }
                let handle_color = if is_dragging {
                    p.accent
                } else if is_hovered {
                    p.accent.gamma_multiply(0.85)
                } else if p.dark {
                    Color32::from_rgba_unmultiplied(180, 196, 224, 120)
                } else {
                    Color32::from_rgba_unmultiplied(90, 108, 138, 120)
                };

                let pill = match div.axis {
                    SplitAxis::Vertical => Rect::from_center_size(
                        hit.center(),
                        Vec2::new(
                            if is_hovered || is_dragging { 6.0 } else { 4.0 },
                            (hit.height() * 0.30).clamp(20.0, 46.0),
                        ),
                    ),
                    SplitAxis::Horizontal => Rect::from_center_size(
                        hit.center(),
                        Vec2::new(
                            (hit.width() * 0.30).clamp(20.0, 46.0),
                            if is_hovered || is_dragging { 6.0 } else { 4.0 },
                        ),
                    ),
                };
                painter.rect_filled(pill, CornerRadius::same(3), handle_color);
            }
        }
        LayoutKind::Canvas(rects) => {
            if response.clicked()
                && let Some(pos) = pointer_pos
                && let Some((idx, _)) = rects
                    .iter()
                    .enumerate()
                    .filter(|(_, nr)| norm_to_ui_rect(inner, **nr).contains(pos))
                    .min_by(|(_, a), (_, b)| (a.w * a.h).total_cmp(&(b.w * b.h)))
            {
                state.selected_zone = idx;
            }

            if response.drag_started()
                && let Some(pos) = pointer_pos
            {
                let mut started = false;
                if let Some(sel_nr) = rects.get(state.selected_zone) {
                    let r = norm_to_ui_rect(inner, *sel_nr);
                    let handle = Rect::from_min_max(
                        Pos2::new(r.right() - 18.0, r.bottom() - 18.0),
                        r.max,
                    );
                    if handle.contains(pos) {
                        state.dragging_canvas_resize = Some(state.selected_zone);
                        started = true;
                    }
                }
                if !started
                    && let Some((idx, nr)) = rects
                        .iter()
                        .enumerate()
                        .filter(|(_, nr)| norm_to_ui_rect(inner, **nr).contains(pos))
                        .min_by(|(_, a), (_, b)| (a.w * a.h).total_cmp(&(b.w * b.h)))
                {
                    state.selected_zone = idx;
                    let r = norm_to_ui_rect(inner, *nr);
                    state.dragging_canvas_move = Some((idx, pos - r.min));
                }
            }

            if response.dragged()
                && let Some(pos) = pointer_pos
            {
                if let Some(idx) = state.dragging_canvas_resize {
                    if let Some(nr) = rects.get_mut(idx) {
                        let new_w = ((pos.x - inner.left()) / inner.width() - nr.x)
                            .clamp(0.10, 1.0 - nr.x);
                        let new_h = ((pos.y - inner.top()) / inner.height() - nr.y)
                            .clamp(0.10, 1.0 - nr.y);
                        nr.w = (new_w * 100.0).round() / 100.0;
                        nr.h = (new_h * 100.0).round() / 100.0;
                        changed = true;
                    }
                } else if let Some((idx, grab_offset)) = state.dragging_canvas_move
                    && let Some(nr) = rects.get_mut(idx)
                {
                    let new_min = pos - grab_offset;
                    let nx = ((new_min.x - inner.left()) / inner.width()).clamp(0.0, 1.0 - nr.w);
                    let ny = ((new_min.y - inner.top()) / inner.height()).clamp(0.0, 1.0 - nr.h);
                    nr.x = (nx * 100.0).round() / 100.0;
                    nr.y = (ny * 100.0).round() / 100.0;
                    changed = true;
                }
            }

            let show_gap = !zero_gap_mode && layout.spacing > 0;
            draw_zone_boxes(
                &painter,
                inner,
                rects,
                pixel_rects.as_deref(),
                state.selected_zone,
                hover_pos,
                p,
                true,
                show_gap,
            );
        }
    }

    changed
}

/// Live miniature preview of the Direct2D drag overlay on the Appearance page.
pub fn draw_overlay_live_preview(ui: &mut egui::Ui, appearance: &OverlayAppearance, p: Palette) {
    let desired = Vec2::new(ui.available_width(), 146.0);
    let (rect, _) = ui.allocate_exact_size(desired, Sense::hover());
    let painter = ui.painter();

    // Simulated wallpaper backdrop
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

    let zones = [(left_r, true, "1", "1180 × 1020"), (tr, false, "2", "720 × 586"), (br, false, "3", "720 × 422")];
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

#[allow(clippy::too_many_arguments)]
fn draw_zone_boxes(
    painter: &egui::Painter,
    inner: Rect,
    zones: &[NormRect],
    pixel_rects: Option<&[RectI]>,
    selected_zone: usize,
    hover_pos: Option<Pos2>,
    p: Palette,
    show_resize_handle: bool,
    show_gap: bool,
) {
    let shrink_px = if show_gap { 4.0 } else { 0.5 };
    for (idx, nr) in zones.iter().enumerate() {
        let r = norm_to_ui_rect(inner, *nr).shrink(shrink_px);
        let is_sel = idx == selected_zone;
        let is_hov = hover_pos.is_some_and(|pt| r.contains(pt));

        let fill = if is_sel {
            p.accent.gamma_multiply(if p.dark { 0.28 } else { 0.20 })
        } else if is_hov {
            if p.dark {
                Color32::from_rgb(36, 46, 66)
            } else {
                Color32::from_rgb(220, 229, 244)
            }
        } else if p.dark {
            Color32::from_rgb(27, 35, 51)
        } else {
            Color32::from_rgb(248, 250, 253)
        };
        let stroke_c = if is_sel {
            p.accent
        } else if is_hov {
            p.accent.gamma_multiply(0.55)
        } else {
            p.border
        };

        painter.rect_filled(r, CornerRadius::same(8), fill);
        painter.rect_stroke(
            r,
            CornerRadius::same(8),
            Stroke::new(if is_sel { 2.0_f32 } else { 1.2_f32 }, stroke_c),
            StrokeKind::Inside,
        );

        // Crisp circular zone number badge
        let badge_center = r.center() - Vec2::new(0.0, 9.0);
        let badge_bg = if is_sel {
            p.accent
        } else if p.dark {
            Color32::from_rgb(44, 55, 78)
        } else {
            Color32::from_rgb(224, 232, 245)
        };
        let badge_fg = if is_sel { Color32::WHITE } else { p.text_primary };
        painter.circle_filled(badge_center, 14.0, badge_bg);
        painter.text(
            badge_center,
            egui::Align2::CENTER_CENTER,
            format!("{}", idx + 1),
            FontId::proportional(14.0),
            badge_fg,
        );

        let sub = if let Some(px) = pixel_rects.and_then(|v| v.get(idx)) {
            format!("{} × {}", px.width(), px.height())
        } else {
            format!(
                "{}% × {}%",
                (nr.w * 100.0).round() as i32,
                (nr.h * 100.0).round() as i32
            )
        };
        painter.text(
            r.center() + Vec2::new(0.0, 15.0),
            egui::Align2::CENTER_CENTER,
            sub,
            FontId::proportional(11.0),
            p.text_secondary,
        );

        if show_resize_handle && is_sel {
            let handle = Rect::from_min_max(
                Pos2::new(r.right() - 12.0, r.bottom() - 12.0),
                Pos2::new(r.right() - 3.0, r.bottom() - 3.0),
            );
            painter.rect_filled(handle, CornerRadius::same(3), p.accent);
        }
    }
}

fn norm_to_ui_rect(inner: Rect, nr: NormRect) -> Rect {
    Rect::from_min_size(
        Pos2::new(
            inner.left() + nr.x * inner.width(),
            inner.top() + nr.y * inner.height(),
        ),
        Vec2::new(nr.w * inner.width(), nr.h * inner.height()),
    )
}

fn divider_hit_rect(inner: Rect, parent: NormRect, axis: SplitAxis, ratio: f32) -> Rect {
    let p = norm_to_ui_rect(inner, parent);
    match axis {
        SplitAxis::Vertical => {
            let x = p.left() + p.width() * ratio;
            Rect::from_min_max(Pos2::new(x - 8.0, p.top()), Pos2::new(x + 8.0, p.bottom()))
        }
        SplitAxis::Horizontal => {
            let y = p.top() + p.height() * ratio;
            Rect::from_min_max(Pos2::new(p.left(), y - 8.0), Pos2::new(p.right(), y + 8.0))
        }
    }
}
