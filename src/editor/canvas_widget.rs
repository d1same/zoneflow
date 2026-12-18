use egui::{Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};

use crate::model::geometry::{MonitorInfo, NormRect, RectI};
use crate::model::layout::{LayoutKind, SplitAxis, ZoneLayout};

/// Draws a miniature preview thumbnail of a layout inside `rect`.
pub fn draw_layout_thumbnail(
    ui: &mut egui::Ui,
    rect: Rect,
    layout: &ZoneLayout,
    accent: Color32,
    selected: bool,
    dark: bool,
) {
    let painter = ui.painter();
    let bg = if dark {
        Color32::from_rgb(20, 26, 39)
    } else {
        Color32::from_rgb(236, 241, 248)
    };
    let border = if selected {
        accent
    } else if dark {
        Color32::from_rgb(52, 65, 89)
    } else {
        Color32::from_rgb(198, 208, 224)
    };

    painter.rect_filled(rect, CornerRadius::same(8), bg);
    painter.rect_stroke(
        rect,
        CornerRadius::same(8),
        Stroke::new(if selected { 2.0_f32 } else { 1.0_f32 }, border),
        StrokeKind::Inside,
    );

    let inner = rect.shrink(6.0);
    let zones = layout.normalized_zones();
    let zone_fill = if selected {
        accent.gamma_multiply(0.32)
    } else if dark {
        Color32::from_rgb(44, 56, 78)
    } else {
        Color32::from_rgb(207, 217, 232)
    };
    let zone_stroke = if selected {
        accent.gamma_multiply(0.85)
    } else if dark {
        Color32::from_rgb(77, 94, 124)
    } else {
        Color32::from_rgb(156, 171, 195)
    };

    for z in zones {
        let r = Rect::from_min_size(
            Pos2::new(inner.left() + z.x * inner.width(), inner.top() + z.y * inner.height()),
            Vec2::new(z.w * inner.width(), z.h * inner.height()),
        )
        .shrink(1.5);
        painter.rect_filled(r, CornerRadius::same(3), zone_fill);
        painter.rect_stroke(r, CornerRadius::same(3), Stroke::new(1.0_f32, zone_stroke), StrokeKind::Inside);
    }
}

/// Interactive multi-monitor arrangement selector. Returns `Some(monitor_index)` if clicked.
pub fn draw_monitor_map(
    ui: &mut egui::Ui,
    monitors: &[MonitorInfo],
    selected_idx: usize,
    accent: Color32,
    dark: bool,
) -> Option<usize> {
    if monitors.is_empty() {
        return None;
    }

    let desired = Vec2::new(ui.available_width(), 94.0);
    let (response, painter) = ui.allocate_painter(desired, Sense::click());
    let container = response.rect;

    let bg = if dark {
        Color32::from_rgb(16, 21, 32)
    } else {
        Color32::from_rgb(238, 242, 249)
    };
    let border = if dark {
        Color32::from_rgb(38, 49, 71)
    } else {
        Color32::from_rgb(212, 220, 234)
    };
    painter.rect_filled(container, CornerRadius::same(10), bg);
    painter.rect_stroke(
        container,
        CornerRadius::same(10),
        Stroke::new(1.0_f32, border),
        StrokeKind::Inside,
    );

    // Compute union of all physical monitor bounds
    let union = RectI::union_many(&monitors.iter().map(|m| m.bounds).collect::<Vec<_>>())
        .unwrap_or(RectI::new(0, 0, 1920, 1080));
    let inner = container.shrink2(Vec2::new(18.0, 12.0));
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
        let fill = if is_sel {
            accent.gamma_multiply(0.28)
        } else if dark {
            Color32::from_rgb(30, 39, 58)
        } else {
            Color32::from_rgb(219, 227, 240)
        };
        let stroke_c = if is_sel {
            accent
        } else if dark {
            Color32::from_rgb(70, 86, 114)
        } else {
            Color32::from_rgb(156, 170, 194)
        };

        painter.rect_filled(r, CornerRadius::same(6), fill);
        painter.rect_stroke(
            r,
            CornerRadius::same(6),
            Stroke::new(if is_sel { 2.0_f32 } else { 1.0_f32 }, stroke_c),
            StrokeKind::Inside,
        );

        let text_c = if dark {
            Color32::from_rgb(236, 242, 252)
        } else {
            Color32::from_rgb(24, 34, 52)
        };
        let title = if mon.is_primary {
            format!("Monitor {} ★", idx + 1)
        } else {
            format!("Monitor {}", idx + 1)
        };
        painter.text(
            r.center() - Vec2::new(0.0, 7.0),
            egui::Align2::CENTER_CENTER,
            title,
            FontId::proportional(12.5),
            text_c,
        );
        let res = format!("{}×{}", mon.bounds.width(), mon.bounds.height());
        painter.text(
            r.center() + Vec2::new(0.0, 9.0),
            egui::Align2::CENTER_CENTER,
            res,
            FontId::proportional(10.5),
            text_c.gamma_multiply(0.75),
        );

        if let Some(pos) = click_pos
            && r.contains(pos) {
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

/// Interactive visual Zone Editor widget supporting:
/// - Grid mode: click zone to select, drag any shared internal divider directly to resize
/// - Canvas mode: click zone to select, drag body to move, drag bottom-right corner handle to resize
///
/// Returns `true` if `layout` was mutated.
pub fn draw_interactive_zone_editor(
    ui: &mut egui::Ui,
    layout: &mut ZoneLayout,
    monitor: Option<&MonitorInfo>,
    zero_gap_mode: bool,
    state: &mut ZoneCanvasState,
    accent: Color32,
    dark: bool,
) -> bool {
    let mut changed = false;

    let aspect = monitor
        .map(|m| (m.work_area.width() as f32 / m.work_area.height().max(1) as f32).clamp(0.6, 3.2))
        .unwrap_or(16.0 / 9.0);
    let avail_w = ui.available_width().max(300.0);
    let max_h = 250.0;
    let draw_w = (max_h * aspect).min(avail_w);
    let draw_h = (draw_w / aspect).min(max_h);

    let (response, painter) = ui.allocate_painter(Vec2::new(avail_w, draw_h + 12.0), Sense::click_and_drag());
    let outer = response.rect;
    let canvas = Rect::from_center_size(outer.center(), Vec2::new(draw_w, draw_h));

    // Monitor frame backdrop
    let frame_bg = if dark {
        Color32::from_rgb(13, 18, 28)
    } else {
        Color32::from_rgb(232, 238, 247)
    };
    let frame_stroke = if dark {
        Color32::from_rgb(51, 65, 92)
    } else {
        Color32::from_rgb(184, 196, 218)
    };
    painter.rect_filled(canvas, CornerRadius::same(10), frame_bg);
    painter.rect_stroke(
        canvas,
        CornerRadius::same(10),
        Stroke::new(1.5_f32, frame_stroke),
        StrokeKind::Inside,
    );

    let inner = canvas.shrink(8.0);
    let norm_zones = layout.normalized_zones();
    if state.selected_zone >= norm_zones.len() && !norm_zones.is_empty() {
        state.selected_zone = norm_zones.len() - 1;
    }

    let pixel_rects =
        monitor.map(|m| layout.compute_screen_rects_ex(m.work_area, m.dpi, zero_gap_mode));
    let pointer_pos = response.interact_pointer_pos();

    // Handle pointer release cleanly
    if !response.dragged() {
        state.dragging_divider = None;
        state.dragging_canvas_move = None;
        state.dragging_canvas_resize = None;
    }

    match &mut layout.kind {
        LayoutKind::Grid(root) => {
            let dividers = root.dividers();

            // Check divider drag start
            if response.drag_started()
                && let Some(pos) = pointer_pos {
                    for div in &dividers {
                        let div_rect = divider_hit_rect(inner, div.parent_rect, div.axis, div.ratio);
                        if div_rect.contains(pos) {
                            state.dragging_divider = Some(div.path.clone());
                            break;
                        }
                    }
                }

            // Apply active divider drag
            if response.dragged()
                && let (Some(path), Some(pos)) = (state.dragging_divider.clone(), pointer_pos)
                    && let Some(div) = dividers.iter().find(|d| d.path == path) {
                        let parent_px = norm_to_ui_rect(inner, div.parent_rect);
                        let new_ratio = match div.axis {
                            SplitAxis::Vertical => {
                                ((pos.x - parent_px.left()) / parent_px.width().max(1.0))
                                    .clamp(0.12, 0.88)
                            }
                            SplitAxis::Horizontal => {
                                ((pos.y - parent_px.top()) / parent_px.height().max(1.0))
                                    .clamp(0.12, 0.88)
                            }
                        };
                        // Snap gently to 5% increments if holding Shift, otherwise 1% precision
                        let snapped = (new_ratio * 100.0).round() / 100.0;
                        if root.set_divider_ratio(&path, snapped) {
                            changed = true;
                        }
                    }

            // Recompute after any drag mutation
            let fresh_zones = root.to_norm_rects();
            let fresh_dividers = root.dividers();

            // Click to select zone
            if response.clicked()
                && let Some(pos) = pointer_pos {
                    for (idx, nr) in fresh_zones.iter().enumerate() {
                        if norm_to_ui_rect(inner, *nr).contains(pos) {
                            state.selected_zone = idx;
                            break;
                        }
                    }
                }

            // Draw zones
            let show_gap = !zero_gap_mode && layout.spacing > 0;
            draw_zone_boxes(
                &painter,
                inner,
                &fresh_zones,
                pixel_rects.as_deref(),
                state.selected_zone,
                accent,
                dark,
                false,
                show_gap,
            );

            // Draw interactive draggable divider handles
            for div in &fresh_dividers {
                let hit = divider_hit_rect(inner, div.parent_rect, div.axis, div.ratio);
                let is_dragging = state.dragging_divider.as_deref() == Some(div.path.as_slice());
                let is_hovered = ui
                    .input(|i| i.pointer.hover_pos())
                    .is_some_and(|p| hit.contains(p));
                if is_hovered || is_dragging {
                    ui.ctx().set_cursor_icon(match div.axis {
                        SplitAxis::Vertical => egui::CursorIcon::ResizeHorizontal,
                        SplitAxis::Horizontal => egui::CursorIcon::ResizeVertical,
                    });
                }
                let handle_color = if is_dragging {
                    accent
                } else if is_hovered {
                    accent.gamma_multiply(0.85)
                } else if dark {
                    Color32::from_rgba_unmultiplied(180, 200, 230, 110)
                } else {
                    Color32::from_rgba_unmultiplied(80, 100, 130, 110)
                };

                let pill = match div.axis {
                    SplitAxis::Vertical => Rect::from_center_size(
                        hit.center(),
                        Vec2::new(if is_hovered || is_dragging { 6.0 } else { 4.0 }, (hit.height() * 0.34).clamp(18.0, 44.0)),
                    ),
                    SplitAxis::Horizontal => Rect::from_center_size(
                        hit.center(),
                        Vec2::new((hit.width() * 0.34).clamp(18.0, 44.0), if is_hovered || is_dragging { 6.0 } else { 4.0 }),
                    ),
                };
                painter.rect_filled(pill, CornerRadius::same(3), handle_color);
            }
        }
        LayoutKind::Canvas(rects) => {
            if response.clicked()
                && let Some(pos) = pointer_pos {
                    // Pick topmost/smallest matching canvas zone
                    if let Some((idx, _)) = rects
                        .iter()
                        .enumerate()
                        .filter(|(_, nr)| norm_to_ui_rect(inner, **nr).contains(pos))
                        .min_by(|(_, a), (_, b)| (a.w * a.h).total_cmp(&(b.w * b.h)))
                    {
                        state.selected_zone = idx;
                    }
                }

            if response.drag_started()
                && let Some(pos) = pointer_pos {
                    // Prefer resize handle on currently selected zone first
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
                && let Some(pos) = pointer_pos {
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
                        && let Some(nr) = rects.get_mut(idx) {
                            let new_min = pos - grab_offset;
                            let nx = ((new_min.x - inner.left()) / inner.width())
                                .clamp(0.0, 1.0 - nr.w);
                            let ny = ((new_min.y - inner.top()) / inner.height())
                                .clamp(0.0, 1.0 - nr.h);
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
                accent,
                dark,
                true,
                show_gap,
            );
        }
    }

    changed
}

#[allow(clippy::too_many_arguments)]
fn draw_zone_boxes(
    painter: &egui::Painter,
    inner: Rect,
    zones: &[NormRect],
    pixel_rects: Option<&[RectI]>,
    selected_zone: usize,
    accent: Color32,
    dark: bool,
    show_resize_handle: bool,
    show_gap: bool,
) {
    let shrink_px = if show_gap { 3.5 } else { 0.5 };
    for (idx, nr) in zones.iter().enumerate() {
        let r = norm_to_ui_rect(inner, *nr).shrink(shrink_px);
        let is_sel = idx == selected_zone;

        let fill = if is_sel {
            accent.gamma_multiply(if dark { 0.30 } else { 0.22 })
        } else if dark {
            Color32::from_rgba_unmultiplied(35, 46, 68, 200)
        } else {
            Color32::from_rgba_unmultiplied(212, 222, 238, 220)
        };
        let stroke_c = if is_sel {
            accent
        } else if dark {
            Color32::from_rgb(76, 94, 126)
        } else {
            Color32::from_rgb(154, 169, 194)
        };

        painter.rect_filled(r, CornerRadius::same(7), fill);
        painter.rect_stroke(
            r,
            CornerRadius::same(7),
            Stroke::new(if is_sel { 2.2_f32 } else { 1.2_f32 }, stroke_c),
            StrokeKind::Inside,
        );

        let text_c = if dark {
            Color32::from_rgb(242, 247, 255)
        } else {
            Color32::from_rgb(19, 29, 46)
        };
        painter.text(
            r.center() - Vec2::new(0.0, 9.0),
            egui::Align2::CENTER_CENTER,
            format!("{}", idx + 1),
            FontId::proportional(20.0),
            text_c,
        );

        let sub = if let Some(px) = pixel_rects.and_then(|v| v.get(idx)) {
            format!("{}×{}", px.width(), px.height())
        } else {
            format!("{}% × {}%", (nr.w * 100.0).round() as i32, (nr.h * 100.0).round() as i32)
        };
        painter.text(
            r.center() + Vec2::new(0.0, 12.0),
            egui::Align2::CENTER_CENTER,
            sub,
            FontId::proportional(11.0),
            text_c.gamma_multiply(0.72),
        );

        if show_resize_handle && is_sel {
            let handle = Rect::from_min_max(
                Pos2::new(r.right() - 12.0, r.bottom() - 12.0),
                Pos2::new(r.right() - 3.0, r.bottom() - 3.0),
            );
            painter.rect_filled(handle, CornerRadius::same(2), accent);
        }
    }
}

fn norm_to_ui_rect(inner: Rect, nr: NormRect) -> Rect {
    Rect::from_min_size(
        Pos2::new(inner.left() + nr.x * inner.width(), inner.top() + nr.y * inner.height()),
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
