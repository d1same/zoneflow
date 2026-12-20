use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use egui::{
    Align, Color32, CornerRadius, FontId, Frame, Key, Layout, Pos2, Rect, RichText, Sense, Stroke,
    StrokeKind, Vec2,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, HWND_TOPMOST, SWP_SHOWWINDOW, SetWindowPos,
};
use windows::core::{PCWSTR, w};

use crate::editor::theme::{
    Palette, apply_fluent_style, configure_fonts, primary_button, secondary_button,
    secondary_button_enabled, segmented_control, styled_text_edit,
};
use crate::model::config::{ZoneFlowConfig, default_config_path, load_config, save_config};
use crate::model::geometry::{MonitorInfo, NormRect, RectI};
use crate::model::layout::{LayoutKind, SplitAxis, SplitDivider, SplitNode, ZoneLayout};
use crate::platform::ipc::{EVENT_CONFIG_RELOAD, signal_named_event};
use crate::platform::monitors::enumerate_monitors;

const ON_SCREEN_TITLE: &str = "ZoneFlow — On-Screen Grid Editor";
const ON_SCREEN_TITLE_W: PCWSTR = w!("ZoneFlow — On-Screen Grid Editor");

/// Launches the full-screen translucent interactive grid editor directly on `monitor_id`!
/// - If `layout_id` is `None`: creates a fresh 2-column custom layout to edit on screen.
/// - If `layout_id` refers to a built-in template: edits a clean custom copy so templates stay intact.
/// - If `layout_id` refers to an existing custom layout: edits it directly in place.
pub fn run_on_screen_editor(
    monitor_id: Option<String>,
    layout_id: Option<String>,
) -> Result<(), String> {
    let config_path = default_config_path();
    let config = load_config(&config_path);
    let monitors = enumerate_monitors();
    let monitor = monitor_id
        .as_deref()
        .and_then(|id| monitors.iter().find(|m| m.id == id))
        .or_else(|| monitors.iter().find(|m| m.is_primary))
        .or_else(|| monitors.first())
        .cloned()
        .ok_or_else(|| "No active monitor found".to_string())?;

    let (working_layout, editing_existing_id) = match layout_id.as_deref() {
        Some(id) => {
            if let Some(existing) = config.layouts.iter().find(|l| l.id == id).cloned() {
                if existing.is_builtin {
                    // Fork built-in template cleanly so user never breaks original preset
                    let mut forked = existing;
                    forked.id = unique_layout_id();
                    forked.name = format!("{} (Custom)", forked.name);
                    forked.is_builtin = false;
                    (forked, None)
                } else {
                    let eid = existing.id.clone();
                    (existing, Some(eid))
                }
            } else {
                (fresh_custom_layout(&config), None)
            }
        }
        None => (fresh_custom_layout(&config), None),
    };

    let scale = monitor.scale_factor();
    let init_w = (monitor.work_area.width() as f32 / scale).max(640.0);
    let init_h = (monitor.work_area.height() as f32 / scale).max(480.0);
    let init_x = monitor.work_area.left as f32 / scale;
    let init_y = monitor.work_area.top as f32 / scale;

    let (logo_rgba, logo_w, logo_h) = crate::editor::decode_brand_logo();
    let window_icon = egui::IconData {
        rgba: logo_rgba,
        width: logo_w,
        height: logo_h,
    };

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(ON_SCREEN_TITLE)
            .with_icon(window_icon)
            .with_position([init_x, init_y])
            .with_inner_size([init_w, init_h])
            .with_decorations(false)
            .with_transparent(true)
            .with_always_on_top()
            .with_resizable(false),
        ..Default::default()
    };

    eframe::run_native(
        "ZoneFlowOnScreen",
        options,
        Box::new(move |cc| {
            configure_fonts(&cc.egui_ctx);
            let palette = Palette::from_config(&config, true);
            apply_fluent_style(&cc.egui_ctx, palette);
            Ok(Box::new(OnScreenEditorApp {
                config_path,
                config,
                monitor,
                layout: working_layout,
                editing_existing_id,
                split_axis: SplitAxis::Vertical,
                undo_stack: Vec::new(),
                dragging_dividers: Vec::new(),
                dragging_canvas_move: None,
                dragging_canvas_resize: None,
                consumed_press_for_drag: false,
                positioned_physically: false,
            }))
        }),
    )
    .map_err(|e| format!("Failed to launch on-screen editor: {e}"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CanvasResizeEdge {
    left: bool,
    right: bool,
    top: bool,
    bottom: bool,
}

impl CanvasResizeEdge {
    fn any(self) -> bool {
        self.left || self.right || self.top || self.bottom
    }

    fn is_single_edge(self) -> bool {
        (self.left as u8 + self.right as u8 + self.top as u8 + self.bottom as u8) == 1
    }

    fn cursor_icon(self) -> egui::CursorIcon {
        match (self.left, self.right, self.top, self.bottom) {
            (true, false, true, false) | (false, true, false, true) => {
                egui::CursorIcon::ResizeNwSe
            }
            (false, true, true, false) | (true, false, false, true) => {
                egui::CursorIcon::ResizeNeSw
            }
            (true, false, false, false) | (false, true, false, false) => {
                egui::CursorIcon::ResizeHorizontal
            }
            (false, false, true, false) | (false, false, false, true) => {
                egui::CursorIcon::ResizeVertical
            }
            _ => egui::CursorIcon::Grabbing,
        }
    }
}

#[derive(Debug, Clone)]
struct CanvasDragResize {
    primary_idx: usize,
    primary_edge: CanvasResizeEdge,
    linked: Vec<(usize, CanvasResizeEdge)>,
}

struct OnScreenEditorApp {
    config_path: PathBuf,
    config: ZoneFlowConfig,
    monitor: MonitorInfo,
    layout: ZoneLayout,
    editing_existing_id: Option<String>,
    split_axis: SplitAxis,
    undo_stack: Vec<LayoutKind>,
    dragging_dividers: Vec<Vec<bool>>,
    dragging_canvas_move: Option<(usize, Vec2)>,
    dragging_canvas_resize: Option<CanvasDragResize>,
    consumed_press_for_drag: bool,
    positioned_physically: bool,
}

impl OnScreenEditorApp {
    fn push_undo(&mut self) {
        if self.undo_stack.len() >= 40 {
            self.undo_stack.remove(0);
        }
        self.undo_stack.push(self.layout.kind.clone());
    }

    fn undo(&mut self) {
        if let Some(prev) = self.undo_stack.pop() {
            self.layout.kind = prev;
        }
    }

    fn save_and_close(&mut self, ctx: &egui::Context) {
        if self.layout.name.trim().is_empty() {
            self.layout.name = "Custom Layout".into();
        }
        self.layout.sanitize();
        let saved_id = self.layout.id.clone();

        if let Some(eid) = &self.editing_existing_id {
            if let Some(slot) = self.config.layouts.iter_mut().find(|l| l.id == *eid) {
                *slot = self.layout.clone();
            } else {
                self.config.layouts.push(self.layout.clone());
            }
        } else {
            self.config.layouts.push(self.layout.clone());
        }

        // Automatically assign the edited layout to this monitor!
        self.config.set_monitor_layout(&self.monitor.id, &saved_id);
        let _ = save_config(&self.config_path, &self.config);
        let _ = signal_named_event(EVENT_CONFIG_RELOAD);
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
}

impl eframe::App for OnScreenEditorApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Snap the borderless window to exact physical work_area coordinates on the target monitor
        if !self.positioned_physically
            && let Ok(hwnd) = unsafe { FindWindowW(PCWSTR::null(), ON_SCREEN_TITLE_W) }
            && !hwnd.0.is_null()
        {
            let wa = self.monitor.work_area;
            unsafe {
                let _ = SetWindowPos(
                    hwnd,
                    Some(HWND_TOPMOST),
                    wa.left,
                    wa.top,
                    wa.width(),
                    wa.height(),
                    SWP_SHOWWINDOW,
                );
            }
            self.positioned_physically = true;
        }

        // Keyboard shortcuts: Esc cancels, Ctrl+Z undoes
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if ctx.input(|i| i.modifiers.command && i.key_pressed(Key::Z)) {
            self.undo();
        }

        let p = Palette::from_config(&self.config, true);
        let screen_rect = ctx.screen_rect();

        // Reserve hit-exclusion rects for the floating top toolbar & bottom hint pill
        let mut toolbar_rect = Rect::NOTHING;

        // 1. Full-screen interactive zone layer (translucent dark glass over real desktop)
        egui::CentralPanel::default()
            .frame(Frame::NONE.fill(Color32::from_rgba_unmultiplied(8, 12, 22, 168)))
            .show(ctx, |ui| {
                let _bg_resp = ui.allocate_rect(screen_rect, Sense::click_and_drag());
                let painter = ui.painter();

                let zero_gap = self.config.behavior.zero_gap_mode || self.layout.spacing == 0;
                let gap_px = if zero_gap {
                    0.0
                } else {
                    (self.layout.spacing as f32).clamp(0.0, 32.0)
                };
                let half_gap = gap_px * 0.5;
                let outer_area = screen_rect.shrink(half_gap);

                // Read direct pointer state so divider grabs fire immediately on mouse-down (0ms latency)
                // instead of waiting for egui's drag threshold (which previously moved past the divider!).
                let (
                    pointer_pos,
                    press_origin,
                    primary_pressed,
                    primary_down,
                    primary_released,
                    secondary_clicked,
                    shift_held,
                    alt_held,
                ) = ctx.input(|i| {
                    (
                        i.pointer.latest_pos(),
                        i.pointer.press_origin(),
                        i.pointer.primary_pressed(),
                        i.pointer.primary_down(),
                        i.pointer.primary_released(),
                        i.pointer.secondary_clicked(),
                        i.modifiers.shift,
                        i.modifiers.alt,
                    )
                });
                let effective_axis = if shift_held {
                    match self.split_axis {
                        SplitAxis::Vertical => SplitAxis::Horizontal,
                        SplitAxis::Horizontal => SplitAxis::Vertical,
                    }
                } else {
                    self.split_axis
                };

                // Compute floating toolbar area first to prevent accidental clicks through toolbar
                let bar_w = (screen_rect.width() - 48.0).clamp(620.0, 920.0);
                toolbar_rect = Rect::from_center_size(
                    Pos2::new(screen_rect.center().x, screen_rect.top() + 38.0),
                    Vec2::new(bar_w, 54.0),
                );
                let pointer_over_toolbar =
                    pointer_pos.is_some_and(|pt| toolbar_rect.expand(8.0).contains(pt));
                let toolbar_has_focus = ctx.wants_keyboard_input();

                if !primary_down {
                    self.dragging_dividers.clear();
                    self.dragging_canvas_move = None;
                    self.dragging_canvas_resize = None;
                }

                match &mut self.layout.kind {
                    LayoutKind::Grid(root) => {
                        let dividers = root.dividers();

                        // 1a. Grab divider (and aligned collinear dividers across 2x2 / 4-zone grids
                        // unless Alt is held to move a single segment!) IMMEDIATELY on mouse-down
                        if primary_pressed
                            && !pointer_over_toolbar
                            && !toolbar_has_focus
                            && let Some(pos) = pointer_pos
                            && let Some(div_idx) = find_closest_divider(outer_area, &dividers, pos)
                        {
                            let paths =
                                collect_linked_divider_paths(&dividers, div_idx, !alt_held);
                            self.push_undo();
                            self.dragging_dividers = paths;
                            self.consumed_press_for_drag = true;
                        }

                        // 1b. Continuously resize all grabbed dividers while left mouse button stays down
                        if primary_down
                            && !self.dragging_dividers.is_empty()
                            && let Some(pos) = pointer_pos
                        {
                            let updates: Vec<(Vec<bool>, f32)> = self
                                .dragging_dividers
                                .iter()
                                .filter_map(|path| {
                                    let div = dividers.iter().find(|d| d.path == *path)?;
                                    let parent_px = norm_to_rect(outer_area, div.parent_rect);
                                    let new_ratio = match div.axis {
                                        SplitAxis::Vertical => {
                                            ((pos.x - parent_px.left())
                                                / parent_px.width().max(1.0))
                                            .clamp(0.10, 0.90)
                                        }
                                        SplitAxis::Horizontal => {
                                            ((pos.y - parent_px.top())
                                                / parent_px.height().max(1.0))
                                            .clamp(0.10, 0.90)
                                        }
                                    };
                                    let snapped = (new_ratio * 200.0).round() / 200.0;
                                    Some((path.clone(), snapped))
                                })
                                .collect();
                            if let LayoutKind::Grid(r_mut) = &mut self.layout.kind {
                                for (path, snapped) in updates {
                                    r_mut.set_divider_ratio(&path, snapped);
                                }
                            }
                            ctx.request_repaint();
                        }

                        let fresh_zones = match &self.layout.kind {
                            LayoutKind::Grid(r) => r.to_norm_rects(),
                            _ => Vec::new(),
                        };
                        let fresh_dividers = match &self.layout.kind {
                            LayoutKind::Grid(r) => r.dividers(),
                            _ => Vec::new(),
                        };

                        let hovered_divider_idx = if !pointer_over_toolbar {
                            pointer_pos.and_then(|pt| {
                                find_closest_divider(outer_area, &fresh_dividers, pt)
                            })
                        } else {
                            None
                        };
                        let hovered_paths: Vec<Vec<bool>> = hovered_divider_idx
                            .map(|idx| collect_linked_divider_paths(&fresh_dividers, idx, !alt_held))
                            .unwrap_or_default();
                        let hovering_divider = hovered_divider_idx.is_some();

                        // 1c. Handle click-to-split or remove (suppressed whenever press grabbed a divider)
                        let mut merge_idx: Option<usize> = None;
                        let mut split_req: Option<(usize, SplitAxis, f32)> = None;

                        if secondary_clicked
                            && !pointer_over_toolbar
                            && self.dragging_dividers.is_empty()
                            && let Some(pos) = pointer_pos
                            && fresh_zones.len() > 1
                        {
                            for (idx, nr) in fresh_zones.iter().enumerate() {
                                if norm_to_rect(outer_area, *nr).contains(pos) {
                                    merge_idx = Some(idx);
                                    break;
                                }
                            }
                        } else if primary_released {
                            let was_drag = self.consumed_press_for_drag;
                            self.consumed_press_for_drag = false;
                            let small_move = match (press_origin, pointer_pos) {
                                (Some(orig), Some(cur)) => orig.distance(cur) <= 12.0,
                                _ => true,
                            };
                            let started_in_toolbar =
                                press_origin.is_some_and(|pt| toolbar_rect.expand(8.0).contains(pt));

                            if !was_drag
                                && small_move
                                && !pointer_over_toolbar
                                && !started_in_toolbar
                                && !hovering_divider
                                && let Some(pos) = pointer_pos
                            {
                                for (idx, nr) in fresh_zones.iter().enumerate() {
                                    let z_rect = norm_to_rect(outer_area, *nr).shrink(half_gap);
                                    if z_rect.contains(pos) {
                                        let close_center = close_badge_center(z_rect);
                                        if fresh_zones.len() > 1
                                            && close_center.distance(pos) <= 18.0
                                        {
                                            merge_idx = Some(idx);
                                        } else {
                                            let axis = effective_axis;
                                            let ratio = match axis {
                                                SplitAxis::Vertical => {
                                                    ((pos.x - z_rect.left())
                                                        / z_rect.width().max(1.0))
                                                    .clamp(0.15, 0.85)
                                                }
                                                SplitAxis::Horizontal => {
                                                    ((pos.y - z_rect.top())
                                                        / z_rect.height().max(1.0))
                                                    .clamp(0.15, 0.85)
                                                }
                                            };
                                            split_req = Some((idx, axis, ratio));
                                        }
                                        break;
                                    }
                                }
                            }
                        }

                        if let Some(idx) = merge_idx {
                            self.push_undo();
                            if let LayoutKind::Grid(r_mut) = &mut self.layout.kind {
                                r_mut.remove_leaf(idx);
                            }
                        } else if let Some((idx, axis, ratio)) = split_req {
                            self.push_undo();
                            if let LayoutKind::Grid(r_mut) = &mut self.layout.kind {
                                r_mut.split_leaf_at_ratio(idx, axis, ratio);
                            }
                        }

                        // Re-read final zones, dividers, and live pixel rects AFTER drag/split updates!
                        let pixel_rects = self.layout.compute_screen_rects_ex(
                            self.monitor.work_area,
                            self.monitor.dpi,
                            self.config.behavior.zero_gap_mode,
                        );
                        let draw_zones = match &self.layout.kind {
                            LayoutKind::Grid(r) => r.to_norm_rects(),
                            _ => Vec::new(),
                        };
                        let draw_dividers = match &self.layout.kind {
                            LayoutKind::Grid(r) => r.dividers(),
                            _ => Vec::new(),
                        };

                        draw_fullscreen_zones(
                            painter,
                            outer_area,
                            &draw_zones,
                            &pixel_rects,
                            half_gap,
                            pointer_pos,
                            pointer_over_toolbar,
                            hovering_divider || !self.dragging_dividers.is_empty(),
                            effective_axis == SplitAxis::Horizontal,
                            p,
                            false,
                        );

                        // Draw unmistakable interactive divider seams + grip handles
                        let primary_drag_path = self.dragging_dividers.first();
                        for div in &draw_dividers {
                            let hit =
                                divider_hit_rect(outer_area, div.parent_rect, div.axis, div.ratio);
                            let is_drag = self.dragging_dividers.iter().any(|dp| dp == &div.path);
                            let is_primary_drag = primary_drag_path == Some(&div.path);
                            let is_hov = self.dragging_dividers.is_empty()
                                && hovered_paths.iter().any(|hp| hp == &div.path);

                            if is_hov || is_drag {
                                ctx.set_cursor_icon(match div.axis {
                                    SplitAxis::Vertical => egui::CursorIcon::ResizeHorizontal,
                                    SplitAxis::Horizontal => egui::CursorIcon::ResizeVertical,
                                });
                                // Highlight entire resizable seam so user sees exactly what moves
                                let seam_stroke = Stroke::new(
                                    if is_drag { 3.5_f32 } else { 2.5_f32 },
                                    p.accent,
                                );
                                match div.axis {
                                    SplitAxis::Vertical => {
                                        let cx = hit.center().x;
                                        painter.line_segment(
                                            [
                                                Pos2::new(cx, hit.top() + 4.0),
                                                Pos2::new(cx, hit.bottom() - 4.0),
                                            ],
                                            seam_stroke,
                                        );
                                    }
                                    SplitAxis::Horizontal => {
                                        let cy = hit.center().y;
                                        painter.line_segment(
                                            [
                                                Pos2::new(hit.left() + 4.0, cy),
                                                Pos2::new(hit.right() - 4.0, cy),
                                            ],
                                            seam_stroke,
                                        );
                                    }
                                }
                            }

                            let col = if is_drag {
                                p.accent
                            } else if is_hov {
                                Color32::WHITE
                            } else {
                                Color32::from_rgba_unmultiplied(214, 226, 246, 210)
                            };
                            let grip = match div.axis {
                                SplitAxis::Vertical => Rect::from_center_size(
                                    hit.center(),
                                    Vec2::new(if is_hov || is_drag { 10.0 } else { 6.0 }, 70.0),
                                ),
                                SplitAxis::Horizontal => Rect::from_center_size(
                                    hit.center(),
                                    Vec2::new(70.0, if is_hov || is_drag { 10.0 } else { 6.0 }),
                                ),
                            };
                            painter.rect_filled(grip, CornerRadius::same(5), col);
                            painter.rect_stroke(
                                grip,
                                CornerRadius::same(5),
                                Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(12, 18, 30, 190)),
                                StrokeKind::Outside,
                            );

                            // Live percentage badge on the primary dragged divider
                            if is_primary_drag {
                                let pct_a = (div.ratio * 100.0).round() as i32;
                                let pct_b = 100 - pct_a;
                                let badge_txt = format!("{pct_a}%  |  {pct_b}%");
                                let badge_pos = match div.axis {
                                    SplitAxis::Vertical => {
                                        Pos2::new(hit.center().x, hit.center().y - 52.0)
                                    }
                                    SplitAxis::Horizontal => {
                                        Pos2::new(hit.center().x, hit.center().y - 26.0)
                                    }
                                };
                                let badge_r = Rect::from_center_size(badge_pos, Vec2::new(92.0, 26.0));
                                painter.rect_filled(
                                    badge_r,
                                    CornerRadius::same(8),
                                    Color32::from_rgba_unmultiplied(12, 18, 30, 240),
                                );
                                painter.rect_stroke(
                                    badge_r,
                                    CornerRadius::same(8),
                                    Stroke::new(1.2_f32, p.accent),
                                    StrokeKind::Inside,
                                );
                                painter.text(
                                    badge_r.center(),
                                    egui::Align2::CENTER_CENTER,
                                    badge_txt,
                                    FontId::proportional(12.0),
                                    Color32::WHITE,
                                );
                            }
                        }
                    }
                    LayoutKind::Canvas(rects) => {
                        if secondary_clicked
                            && !pointer_over_toolbar
                            && rects.len() > 1
                            && let Some(pos) = pointer_pos
                            && let Some((idx, _)) = rects
                                .iter()
                                .enumerate()
                                .filter(|(_, nr)| norm_to_rect(outer_area, **nr).contains(pos))
                                .min_by(|(_, a), (_, b)| (a.w * a.h).total_cmp(&(b.w * b.h)))
                        {
                            let mut next = rects.clone();
                            next.remove(idx);
                            self.undo_stack.push(LayoutKind::Canvas(rects.clone()));
                            *rects = next;
                        }

                        // Hover cursor feedback on Canvas edges/corners
                        if !pointer_over_toolbar
                            && self.dragging_canvas_resize.is_none()
                            && self.dragging_canvas_move.is_none()
                            && let Some(pos) = pointer_pos
                        {
                            for nr in rects.iter().rev() {
                                let r = norm_to_rect(outer_area, *nr).shrink(half_gap);
                                let edge = hit_test_canvas_edge(r, pos);
                                if edge.any() {
                                    ctx.set_cursor_icon(edge.cursor_icon());
                                    break;
                                }
                                if r.contains(pos) {
                                    ctx.set_cursor_icon(egui::CursorIcon::Grab);
                                    break;
                                }
                            }
                        }

                        // Immediate press capture for Canvas edge/corner resize (with linked shared seams!) OR body move
                        if primary_pressed
                            && !pointer_over_toolbar
                            && !toolbar_has_focus
                            && let Some(pos) = pointer_pos
                        {
                            let mut started = false;
                            for (idx, nr) in rects.iter().enumerate().rev() {
                                let r = norm_to_rect(outer_area, *nr).shrink(half_gap);
                                let edge = hit_test_canvas_edge(r, pos);
                                if edge.any() {
                                    let linked = if !alt_held && edge.is_single_edge() {
                                        find_linked_canvas_edges(rects, idx, edge)
                                    } else {
                                        Vec::new()
                                    };
                                    self.undo_stack.push(LayoutKind::Canvas(rects.clone()));
                                    self.dragging_canvas_resize = Some(CanvasDragResize {
                                        primary_idx: idx,
                                        primary_edge: edge,
                                        linked,
                                    });
                                    self.consumed_press_for_drag = true;
                                    started = true;
                                    break;
                                }
                            }
                            if !started
                                && let Some((idx, nr)) = rects
                                    .iter()
                                    .enumerate()
                                    .filter(|(_, nr)| norm_to_rect(outer_area, **nr).contains(pos))
                                    .min_by(|(_, a), (_, b)| (a.w * a.h).total_cmp(&(b.w * b.h)))
                            {
                                self.undo_stack.push(LayoutKind::Canvas(rects.clone()));
                                let r = norm_to_rect(outer_area, *nr);
                                self.dragging_canvas_move = Some((idx, pos - r.min));
                                self.consumed_press_for_drag = true;
                            }
                        }

                        if primary_down && let Some(pos) = pointer_pos {
                            if let Some(drag) = self.dragging_canvas_resize.clone() {
                                ctx.set_cursor_icon(drag.primary_edge.cursor_icon());
                                let nx = ((pos.x - outer_area.left()) / outer_area.width().max(1.0))
                                    .clamp(0.0, 1.0);
                                let ny = ((pos.y - outer_area.top()) / outer_area.height().max(1.0))
                                    .clamp(0.0, 1.0);
                                apply_canvas_edge_resize(
                                    rects,
                                    drag.primary_idx,
                                    drag.primary_edge,
                                    nx,
                                    ny,
                                );
                                for (l_idx, l_edge) in drag.linked {
                                    apply_canvas_edge_resize(rects, l_idx, l_edge, nx, ny);
                                }
                                ctx.request_repaint();
                            } else if let Some((idx, grab)) = self.dragging_canvas_move
                                && let Some(nr) = rects.get_mut(idx)
                            {
                                ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
                                let new_min = pos - grab;
                                nr.x = ((new_min.x - outer_area.left()) / outer_area.width().max(1.0))
                                    .clamp(0.0, 1.0 - nr.w);
                                nr.y = ((new_min.y - outer_area.top()) / outer_area.height().max(1.0))
                                    .clamp(0.0, 1.0 - nr.h);
                                ctx.request_repaint();
                            }
                        }

                        if primary_released {
                            self.consumed_press_for_drag = false;
                        }

                        let draw_rects = rects.clone();
                        let pixel_rects = self.layout.compute_screen_rects_ex(
                            self.monitor.work_area,
                            self.monitor.dpi,
                            self.config.behavior.zero_gap_mode,
                        );
                        draw_fullscreen_zones(
                            painter,
                            outer_area,
                            &draw_rects,
                            &pixel_rects,
                            half_gap,
                            pointer_pos,
                            pointer_over_toolbar,
                            true,
                            false,
                            p,
                            true,
                        );

                        // Highlight active or hovered Canvas edge/shared seam so users see resize handles immediately
                        let active_edges: Vec<(usize, CanvasResizeEdge)> =
                            if let Some(drag) = &self.dragging_canvas_resize {
                                let mut v = vec![(drag.primary_idx, drag.primary_edge)];
                                v.extend(drag.linked.iter().copied());
                                v
                            } else if !pointer_over_toolbar
                                && self.dragging_canvas_move.is_none()
                                && let Some(pos) = pointer_pos
                            {
                                let mut v = Vec::new();
                                for (idx, nr) in draw_rects.iter().enumerate().rev() {
                                    let r = norm_to_rect(outer_area, *nr).shrink(half_gap);
                                    let edge = hit_test_canvas_edge(r, pos);
                                    if edge.any() {
                                        v.push((idx, edge));
                                        if !alt_held && edge.is_single_edge() {
                                            v.extend(find_linked_canvas_edges(
                                                &draw_rects,
                                                idx,
                                                edge,
                                            ));
                                        }
                                        break;
                                    }
                                }
                                v
                            } else {
                                Vec::new()
                            };

                        for (idx, edge) in active_edges {
                            if let Some(nr) = draw_rects.get(idx) {
                                let r = norm_to_rect(outer_area, *nr).shrink(half_gap);
                                let stroke = Stroke::new(3.5_f32, p.accent);
                                if edge.left {
                                    painter.line_segment([r.left_top(), r.left_bottom()], stroke);
                                }
                                if edge.right {
                                    painter.line_segment([r.right_top(), r.right_bottom()], stroke);
                                }
                                if edge.top {
                                    painter.line_segment([r.left_top(), r.right_top()], stroke);
                                }
                                if edge.bottom {
                                    painter.line_segment([r.left_bottom(), r.right_bottom()], stroke);
                                }
                            }
                        }
                    }
                }
            });

        // 2. Floating top-center control pill (clean, uncluttered, logical)
        let mut do_save = false;
        let mut do_cancel = false;
        let mut do_undo = false;
        let mut do_clear = false;
        let mut do_add_canvas_zone = false;

        egui::Area::new(egui::Id::new("on_screen_toolbar"))
            .fixed_pos(toolbar_rect.min)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                Frame::NONE
                    .fill(Color32::from_rgba_unmultiplied(15, 20, 32, 244))
                    .stroke(Stroke::new(1.2_f32, p.accent.gamma_multiply(0.75)))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(egui::Margin::symmetric(14, 9))
                    .show(ui, |ui| {
                        ui.set_min_width(toolbar_rect.width() - 28.0);
                        ui.set_min_height(32.0);
                        ui.horizontal_centered(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            ui.add(styled_text_edit(&mut self.layout.name, "Layout name", 142.0));

                            if matches!(self.layout.kind, LayoutKind::Grid(_)) {
                                segmented_control(
                                    ui,
                                    &mut self.split_axis,
                                    &[
                                        (SplitAxis::Vertical, "| Vertical"),
                                        (SplitAxis::Horizontal, "— Horizontal"),
                                    ],
                                    p,
                                );
                            }

                            let mut is_zero =
                                self.config.behavior.zero_gap_mode || self.layout.spacing == 0;
                            if segmented_control(
                                ui,
                                &mut is_zero,
                                &[(false, "Spaced"), (true, "No Gap")],
                                p,
                            ) {
                                if is_zero {
                                    self.layout.spacing = 0;
                                } else {
                                    self.config.behavior.zero_gap_mode = false;
                                    if self.layout.spacing == 0 {
                                        self.layout.spacing = 8;
                                    }
                                }
                            }

                            if matches!(self.layout.kind, LayoutKind::Canvas(_))
                                && secondary_button(ui, "+ Zone", p).clicked()
                            {
                                do_add_canvas_zone = true;
                            }

                            if secondary_button(ui, "Clear", p)
                                .on_hover_text("Reset to 1 blank full-screen zone")
                                .clicked()
                            {
                                do_clear = true;
                            }

                            if secondary_button_enabled(
                                ui,
                                !self.undo_stack.is_empty(),
                                "Undo",
                                p,
                            )
                            .clicked()
                            {
                                do_undo = true;
                            }

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if primary_button(ui, "Save & Apply", p).clicked() {
                                    do_save = true;
                                }
                                if secondary_button(ui, "Cancel", p).clicked() {
                                    do_cancel = true;
                                }
                            });
                        });
                    });
            });

        // 3. Subtle floating 1-line helper hint at bottom-center
        let hint_text = match self.layout.kind {
            LayoutKind::Grid(_) => {
                "Click to split (Shift flips axis)  |  Drag lines between zones to resize (Alt = single segment)  |  Click × or right-click to remove  |  Clear resets to 1 zone"
            }
            LayoutKind::Canvas(_) => {
                "Drag edges or shared lines between zones to resize (Alt = single edge)  |  Drag corners or body to move  |  Right-click to remove"
            }
        };
        let hint_w = (screen_rect.width() - 60.0).min(880.0);
        egui::Area::new(egui::Id::new("on_screen_hint"))
            .fixed_pos(Pos2::new(
                screen_rect.center().x - hint_w * 0.5,
                screen_rect.bottom() - 48.0,
            ))
            .order(egui::Order::Foreground)
            .interactable(false)
            .show(ctx, |ui| {
                Frame::NONE
                    .fill(Color32::from_rgba_unmultiplied(12, 16, 26, 224))
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(egui::Margin::symmetric(14, 7))
                    .show(ui, |ui| {
                        ui.set_min_width(hint_w - 28.0);
                        ui.vertical_centered(|ui| {
                            ui.label(
                                RichText::new(hint_text)
                                    .size(12.0)
                                    .color(Color32::from_rgb(206, 218, 236)),
                            );
                        });
                    });
            });

        if do_clear {
            self.push_undo();
            self.layout.kind = LayoutKind::Grid(SplitNode::Leaf);
        }
        if do_undo {
            self.undo();
        }
        if do_add_canvas_zone {
            self.push_undo();
            if let LayoutKind::Canvas(rects) = &mut self.layout.kind {
                rects.push(NormRect::new(0.20, 0.20, 0.45, 0.55));
            }
        }
        if do_cancel {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else if do_save {
            self.save_and_close(ctx);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_fullscreen_zones(
    painter: &egui::Painter,
    outer_area: Rect,
    zones: &[NormRect],
    pixel_rects: &[RectI],
    half_gap: f32,
    pointer_pos: Option<Pos2>,
    pointer_over_toolbar: bool,
    suppress_split_guide: bool,
    shift_held: bool,
    p: Palette,
    is_canvas: bool,
) {
    for (idx, nr) in zones.iter().enumerate() {
        let r = norm_to_rect(outer_area, *nr).shrink(half_gap);
        let is_hov = !pointer_over_toolbar && pointer_pos.is_some_and(|pt| r.contains(pt));

        let fill = if is_hov {
            p.accent.gamma_multiply(0.24)
        } else {
            Color32::from_rgba_unmultiplied(24, 34, 52, 185)
        };
        let stroke = if is_hov {
            Stroke::new(2.5_f32, p.accent)
        } else {
            Stroke::new(1.5_f32, Color32::from_rgba_unmultiplied(160, 182, 214, 150))
        };

        painter.rect_filled(r, CornerRadius::same(12), fill);
        painter.rect_stroke(r, CornerRadius::same(12), stroke, StrokeKind::Inside);

        // Live split guide line right under cursor!
        if is_hov
            && !suppress_split_guide
            && !is_canvas
            && let Some(pos) = pointer_pos
        {
            let close_c = close_badge_center(r);
            if zones.len() <= 1 || close_c.distance(pos) > 18.0 {
                let guide_stroke = Stroke::new(2.0_f32, p.accent);
                if shift_held {
                    painter.line_segment(
                        [Pos2::new(r.left() + 8.0, pos.y), Pos2::new(r.right() - 8.0, pos.y)],
                        guide_stroke,
                    );
                } else {
                    painter.line_segment(
                        [Pos2::new(pos.x, r.top() + 8.0), Pos2::new(pos.x, r.bottom() - 8.0)],
                        guide_stroke,
                    );
                }
            }
        }

        // Crisp circular zone number & pixel dimensions
        let badge_c = r.center() - Vec2::new(0.0, 12.0);
        painter.circle_filled(
            badge_c,
            22.0,
            if is_hov {
                p.accent
            } else {
                Color32::from_rgba_unmultiplied(44, 58, 84, 230)
            },
        );
        painter.text(
            badge_c,
            egui::Align2::CENTER_CENTER,
            format!("{}", idx + 1),
            FontId::proportional(20.0),
            Color32::WHITE,
        );
        if let Some(px) = pixel_rects.get(idx) {
            painter.text(
                r.center() + Vec2::new(0.0, 22.0),
                egui::Align2::CENTER_CENTER,
                format!("{} × {}", px.width(), px.height()),
                FontId::proportional(14.0),
                Color32::from_rgb(218, 228, 244),
            );
        }

        // Top-right merge/remove `×` circle on hover (when 2+ zones exist)
        if is_hov && zones.len() > 1 {
            let cc = close_badge_center(r);
            let close_hov = pointer_pos.is_some_and(|pt| cc.distance(pt) <= 16.0);
            painter.circle_filled(
                cc,
                14.0,
                if close_hov {
                    Color32::from_rgb(239, 68, 68)
                } else {
                    Color32::from_rgba_unmultiplied(30, 41, 59, 230)
                },
            );
            painter.text(
                cc,
                egui::Align2::CENTER_CENTER,
                "×",
                FontId::proportional(16.0),
                Color32::WHITE,
            );
        }

        if is_canvas {
            let handle = Rect::from_min_max(
                Pos2::new(r.right() - 18.0, r.bottom() - 18.0),
                Pos2::new(r.right() - 5.0, r.bottom() - 5.0),
            );
            painter.rect_filled(handle, CornerRadius::same(4), p.accent);
        }
    }
}

fn close_badge_center(r: Rect) -> Pos2 {
    Pos2::new(r.right() - 24.0, r.top() + 24.0)
}

fn norm_to_rect(outer: Rect, nr: NormRect) -> Rect {
    Rect::from_min_size(
        Pos2::new(
            outer.left() + nr.x * outer.width(),
            outer.top() + nr.y * outer.height(),
        ),
        Vec2::new(nr.w * outer.width(), nr.h * outer.height()),
    )
}

const DIVIDER_HIT_HALF_WIDTH: f32 = 18.0;

fn divider_hit_rect(outer: Rect, parent: NormRect, axis: SplitAxis, ratio: f32) -> Rect {
    let p = norm_to_rect(outer, parent);
    match axis {
        SplitAxis::Vertical => {
            let x = p.left() + p.width() * ratio;
            Rect::from_min_max(
                Pos2::new(x - DIVIDER_HIT_HALF_WIDTH, p.top()),
                Pos2::new(x + DIVIDER_HIT_HALF_WIDTH, p.bottom()),
            )
        }
        SplitAxis::Horizontal => {
            let y = p.top() + p.height() * ratio;
            Rect::from_min_max(
                Pos2::new(p.left(), y - DIVIDER_HIT_HALF_WIDTH),
                Pos2::new(p.right(), y + DIVIDER_HIT_HALF_WIDTH),
            )
        }
    }
}

fn find_closest_divider(
    outer: Rect,
    dividers: &[SplitDivider],
    pos: Pos2,
) -> Option<usize> {
    let mut best: Option<(usize, f32)> = None;
    for (idx, div) in dividers.iter().enumerate() {
        let hit = divider_hit_rect(outer, div.parent_rect, div.axis, div.ratio);
        if hit.contains(pos) {
            let p = norm_to_rect(outer, div.parent_rect);
            let dist = match div.axis {
                SplitAxis::Vertical => (pos.x - (p.left() + p.width() * div.ratio)).abs(),
                SplitAxis::Horizontal => (pos.y - (p.top() + p.height() * div.ratio)).abs(),
            };
            if best.is_none_or(|(_, d)| dist < d) {
                best = Some((idx, dist));
            }
        }
    }
    best.map(|(idx, _)| idx)
}

fn divider_world_coord(div: &SplitDivider) -> f32 {
    match div.axis {
        SplitAxis::Vertical => div.parent_rect.x + div.parent_rect.w * div.ratio,
        SplitAxis::Horizontal => div.parent_rect.y + div.parent_rect.h * div.ratio,
    }
}

/// Collects the grabbed divider plus any collinear aligned sibling dividers (e.g., left & right
/// horizontal bars in a 2x2 Grid) when `link_aligned` is true so users can resize 4+ sections in one drag.
fn collect_linked_divider_paths(
    dividers: &[SplitDivider],
    target_idx: usize,
    link_aligned: bool,
) -> Vec<Vec<bool>> {
    let Some(target) = dividers.get(target_idx) else {
        return Vec::new();
    };
    let mut paths = vec![target.path.clone()];
    if !link_aligned {
        return paths;
    }
    let target_coord = divider_world_coord(target);
    for (idx, div) in dividers.iter().enumerate() {
        if idx != target_idx
            && div.axis == target.axis
            && (divider_world_coord(div) - target_coord).abs() <= 0.015
        {
            paths.push(div.path.clone());
        }
    }
    paths
}

/// Finds adjacent touching Canvas zone edges along the same shared seam so dragging between
/// two Canvas zones resizes both together (while corners or Alt resize a single zone).
fn find_linked_canvas_edges(
    rects: &[NormRect],
    primary_idx: usize,
    edge: CanvasResizeEdge,
) -> Vec<(usize, CanvasResizeEdge)> {
    let Some(a) = rects.get(primary_idx) else {
        return Vec::new();
    };
    let tol = 0.045_f32;
    let mut linked = Vec::new();
    for (idx, b) in rects.iter().enumerate() {
        if idx == primary_idx {
            continue;
        }
        let y_overlap = a.y.max(b.y) < (a.y + a.h).min(b.y + b.h) - 0.01;
        let x_overlap = a.x.max(b.x) < (a.x + a.w).min(b.x + b.w) - 0.01;

        if edge.right && y_overlap && ((a.x + a.w) - b.x).abs() <= tol {
            linked.push((idx, CanvasResizeEdge { left: true, right: false, top: false, bottom: false }));
        } else if edge.left && y_overlap && (a.x - (b.x + b.w)).abs() <= tol {
            linked.push((idx, CanvasResizeEdge { left: false, right: true, top: false, bottom: false }));
        } else if edge.bottom && x_overlap && ((a.y + a.h) - b.y).abs() <= tol {
            linked.push((idx, CanvasResizeEdge { left: false, right: false, top: true, bottom: false }));
        } else if edge.top && x_overlap && (a.y - (b.y + b.h)).abs() <= tol {
            linked.push((idx, CanvasResizeEdge { left: false, right: false, top: false, bottom: true }));
        }
    }
    linked
}

fn apply_canvas_edge_resize(
    rects: &mut [NormRect],
    idx: usize,
    edge: CanvasResizeEdge,
    nx: f32,
    ny: f32,
) {
    let Some(nr) = rects.get_mut(idx) else {
        return;
    };
    let min_span = 0.08_f32;
    if edge.left {
        let right = nr.x + nr.w;
        let clamped_x = nx.min(right - min_span);
        nr.x = clamped_x;
        nr.w = (right - clamped_x).max(min_span);
    }
    if edge.right {
        nr.w = (nx - nr.x).clamp(min_span, 1.0 - nr.x);
    }
    if edge.top {
        let bottom = nr.y + nr.h;
        let clamped_y = ny.min(bottom - min_span);
        nr.y = clamped_y;
        nr.h = (bottom - clamped_y).max(min_span);
    }
    if edge.bottom {
        nr.h = (ny - nr.y).clamp(min_span, 1.0 - nr.y);
    }
}

fn hit_test_canvas_edge(r: Rect, pos: Pos2) -> CanvasResizeEdge {
    let m = 14.0_f32;
    if !r.expand(m).contains(pos) {
        return CanvasResizeEdge {
            left: false,
            right: false,
            top: false,
            bottom: false,
        };
    }
    CanvasResizeEdge {
        left: (pos.x - r.left()).abs() <= m && pos.y >= r.top() - m && pos.y <= r.bottom() + m,
        right: (pos.x - r.right()).abs() <= m && pos.y >= r.top() - m && pos.y <= r.bottom() + m,
        top: (pos.y - r.top()).abs() <= m && pos.x >= r.left() - m && pos.x <= r.right() + m,
        bottom: (pos.y - r.bottom()).abs() <= m && pos.x >= r.left() - m && pos.x <= r.right() + m,
    }
}

fn fresh_custom_layout(cfg: &ZoneFlowConfig) -> ZoneLayout {
    // Start from 1 clean blank full-screen zone so user can build Top/Bottom, Left/Right, or anything in 1 click!
    ZoneLayout {
        id: unique_layout_id(),
        name: format!("Custom Layout {}", cfg.layouts.len() + 1),
        kind: LayoutKind::Grid(SplitNode::Leaf),
        spacing: 8,
        is_builtin: false,
    }
}

fn unique_layout_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("custom-{nanos}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_closest_divider_grabs_vertical_and_horizontal_seams() {
        // Coding IDE: 62% left vertical split, right side split 58%/42% horizontally
        let root = SplitNode::split_vertical(
            0.62,
            SplitNode::Leaf,
            SplitNode::split_horizontal(0.58, SplitNode::Leaf, SplitNode::Leaf),
        );
        let divs = root.dividers();
        let outer = Rect::from_min_size(Pos2::ZERO, Vec2::new(2000.0, 1000.0));

        // Near vertical seam at x = 1240 (even 15px off-center!)
        let v_hit = find_closest_divider(outer, &divs, Pos2::new(1255.0, 300.0));
        assert_eq!(v_hit, Some(0));
        assert_eq!(divs[0].axis, SplitAxis::Vertical);

        // Near right-side horizontal seam at y = 580
        let h_hit = find_closest_divider(outer, &divs, Pos2::new(1600.0, 592.0));
        assert_eq!(h_hit, Some(1));
        assert_eq!(divs[1].axis, SplitAxis::Horizontal);

        // Left side at y = 580 has NO horizontal divider
        let miss = find_closest_divider(outer, &divs, Pos2::new(500.0, 580.0));
        assert_eq!(miss, None);
    }

    #[test]
    fn linked_dividers_resize_2x2_grid_crossbar_together_and_alt_unlinks() {
        let root = SplitNode::split_vertical(
            0.5,
            SplitNode::split_horizontal(0.5, SplitNode::Leaf, SplitNode::Leaf),
            SplitNode::split_horizontal(0.5, SplitNode::Leaf, SplitNode::Leaf),
        );
        let divs = root.dividers();
        // divs[0] = vertical root, divs[1] = left horizontal, divs[2] = right horizontal
        let linked = collect_linked_divider_paths(&divs, 1, true);
        assert_eq!(linked.len(), 2);
        assert!(linked.contains(&vec![false]));
        assert!(linked.contains(&vec![true]));

        let unlinked = collect_linked_divider_paths(&divs, 1, false);
        assert_eq!(unlinked, vec![vec![false]]);
    }

    #[test]
    fn linked_canvas_seam_resizes_both_adjacent_zones_together() {
        let mut rects = vec![
            NormRect::new(0.0, 0.0, 0.48, 1.0),
            NormRect::new(0.52, 0.0, 0.48, 1.0),
        ];
        let right_edge = CanvasResizeEdge {
            left: false,
            right: true,
            top: false,
            bottom: false,
        };
        let linked = find_linked_canvas_edges(&rects, 0, right_edge);
        assert_eq!(linked.len(), 1);
        assert_eq!(linked[0].0, 1);
        assert!(linked[0].1.left);

        apply_canvas_edge_resize(&mut rects, 0, right_edge, 0.65, 0.5);
        apply_canvas_edge_resize(&mut rects, linked[0].0, linked[0].1, 0.65, 0.5);
        assert!((rects[0].w - 0.65).abs() < 1e-4);
        assert!((rects[1].x - 0.65).abs() < 1e-4);
        assert!((rects[1].w - 0.35).abs() < 1e-4);
    }

    #[test]
    fn canvas_edge_hit_test_detects_all_edges_and_corners() {
        let r = Rect::from_min_max(Pos2::new(200.0, 100.0), Pos2::new(800.0, 600.0));
        let left = hit_test_canvas_edge(r, Pos2::new(204.0, 350.0));
        assert!(left.left && !left.right && !left.top && !left.bottom);

        let bottom_right = hit_test_canvas_edge(r, Pos2::new(796.0, 598.0));
        assert!(bottom_right.right && bottom_right.bottom && !bottom_right.left && !bottom_right.top);

        let center = hit_test_canvas_edge(r, Pos2::new(500.0, 350.0));
        assert!(!center.any());
    }
}
