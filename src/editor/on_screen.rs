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
use crate::model::layout::{LayoutKind, SplitAxis, SplitNode, ZoneLayout};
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
                dragging_divider: None,
                dragging_canvas_move: None,
                dragging_canvas_resize: None,
                positioned_physically: false,
            }))
        }),
    )
    .map_err(|e| format!("Failed to launch on-screen editor: {e}"))
}

struct OnScreenEditorApp {
    config_path: PathBuf,
    config: ZoneFlowConfig,
    monitor: MonitorInfo,
    layout: ZoneLayout,
    editing_existing_id: Option<String>,
    split_axis: SplitAxis,
    undo_stack: Vec<LayoutKind>,
    dragging_divider: Option<Vec<bool>>,
    dragging_canvas_move: Option<(usize, Vec2)>,
    dragging_canvas_resize: Option<usize>,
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
                let response = ui.allocate_rect(screen_rect, Sense::click_and_drag());
                let painter = ui.painter();

                let zero_gap = self.config.behavior.zero_gap_mode || self.layout.spacing == 0;
                let gap_px = if zero_gap {
                    0.0
                } else {
                    (self.layout.spacing as f32).clamp(0.0, 32.0)
                };
                let half_gap = gap_px * 0.5;
                let outer_area = screen_rect.shrink(half_gap);

                let pixel_rects = self.layout.compute_screen_rects_ex(
                    self.monitor.work_area,
                    self.monitor.dpi,
                    self.config.behavior.zero_gap_mode,
                );
                let pointer_pos = ui.input(|i| i.pointer.hover_pos());
                let shift_held = ui.input(|i| i.modifiers.shift);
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

                if !response.dragged() {
                    self.dragging_divider = None;
                    self.dragging_canvas_move = None;
                    self.dragging_canvas_resize = None;
                }

                match &mut self.layout.kind {
                    LayoutKind::Grid(root) => {
                        let dividers = root.dividers();

                        // Check divider drag start
                        if response.drag_started()
                            && !pointer_over_toolbar
                            && let Some(pos) = response.interact_pointer_pos()
                        {
                            for div in &dividers {
                                let hit =
                                    divider_hit_rect(outer_area, div.parent_rect, div.axis, div.ratio);
                                if hit.contains(pos) {
                                    self.push_undo();
                                    self.dragging_divider = Some(div.path.clone());
                                    break;
                                }
                            }
                        }

                        // Apply active divider drag
                        if response.dragged()
                            && let (Some(path), Some(pos)) = (
                                self.dragging_divider.clone(),
                                response.interact_pointer_pos(),
                            )
                            && let Some(div) = dividers.iter().find(|d| d.path == path)
                        {
                            let parent_px = norm_to_rect(outer_area, div.parent_rect);
                            let new_ratio = match div.axis {
                                SplitAxis::Vertical => {
                                    ((pos.x - parent_px.left()) / parent_px.width().max(1.0))
                                        .clamp(0.10, 0.90)
                                }
                                SplitAxis::Horizontal => {
                                    ((pos.y - parent_px.top()) / parent_px.height().max(1.0))
                                        .clamp(0.10, 0.90)
                                }
                            };
                            let snapped = (new_ratio * 200.0).round() / 200.0;
                            if let LayoutKind::Grid(r_mut) = &mut self.layout.kind {
                                r_mut.set_divider_ratio(&path, snapped);
                            }
                        }

                        let fresh_zones = match &self.layout.kind {
                            LayoutKind::Grid(r) => r.to_norm_rects(),
                            _ => Vec::new(),
                        };
                        let fresh_dividers = match &self.layout.kind {
                            LayoutKind::Grid(r) => r.dividers(),
                            _ => Vec::new(),
                        };

                        let hovering_divider = !pointer_over_toolbar
                            && pointer_pos.is_some_and(|pt| {
                                fresh_dividers.iter().any(|d| {
                                    divider_hit_rect(outer_area, d.parent_rect, d.axis, d.ratio)
                                        .contains(pt)
                                })
                            });

                        // Handle click: either delete-badge `×` click or split right at cursor!
                        let mut merge_idx: Option<usize> = None;
                        let mut split_req: Option<(usize, SplitAxis, f32)> = None;

                        if response.secondary_clicked()
                            && !pointer_over_toolbar
                            && let Some(pos) = response.interact_pointer_pos()
                            && fresh_zones.len() > 1
                        {
                            for (idx, nr) in fresh_zones.iter().enumerate() {
                                if norm_to_rect(outer_area, *nr).contains(pos) {
                                    merge_idx = Some(idx);
                                    break;
                                }
                            }
                        } else if response.clicked()
                            && !pointer_over_toolbar
                            && !hovering_divider
                            && let Some(pos) = response.interact_pointer_pos()
                        {
                            for (idx, nr) in fresh_zones.iter().enumerate() {
                                let z_rect = norm_to_rect(outer_area, *nr).shrink(half_gap);
                                if z_rect.contains(pos) {
                                    // Check top-right close circle first
                                    let close_center = close_badge_center(z_rect);
                                    if fresh_zones.len() > 1 && close_center.distance(pos) <= 16.0 {
                                        merge_idx = Some(idx);
                                    } else {
                                        let axis = effective_axis;
                                        let ratio = match axis {
                                            SplitAxis::Vertical => {
                                                ((pos.x - z_rect.left()) / z_rect.width().max(1.0))
                                                    .clamp(0.15, 0.85)
                                            }
                                            SplitAxis::Horizontal => {
                                                ((pos.y - z_rect.top()) / z_rect.height().max(1.0))
                                                    .clamp(0.15, 0.85)
                                            }
                                        };
                                        split_req = Some((idx, axis, ratio));
                                    }
                                    break;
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

                        // Re-read final zones & dividers for painting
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
                            hovering_divider || self.dragging_divider.is_some(),
                            effective_axis == SplitAxis::Horizontal,
                            p,
                            false,
                        );

                        // Draw interactive divider handles
                        for div in &draw_dividers {
                            let hit =
                                divider_hit_rect(outer_area, div.parent_rect, div.axis, div.ratio);
                            let is_drag =
                                self.dragging_divider.as_deref() == Some(div.path.as_slice());
                            let is_hov =
                                !pointer_over_toolbar && pointer_pos.is_some_and(|pt| hit.contains(pt));
                            if is_hov || is_drag {
                                ctx.set_cursor_icon(match div.axis {
                                    SplitAxis::Vertical => egui::CursorIcon::ResizeHorizontal,
                                    SplitAxis::Horizontal => egui::CursorIcon::ResizeVertical,
                                });
                            }
                            let col = if is_drag {
                                p.accent
                            } else if is_hov {
                                Color32::WHITE
                            } else {
                                Color32::from_rgba_unmultiplied(210, 224, 246, 170)
                            };
                            let grip = match div.axis {
                                SplitAxis::Vertical => Rect::from_center_size(
                                    hit.center(),
                                    Vec2::new(if is_hov || is_drag { 8.0 } else { 5.0 }, 56.0),
                                ),
                                SplitAxis::Horizontal => Rect::from_center_size(
                                    hit.center(),
                                    Vec2::new(56.0, if is_hov || is_drag { 8.0 } else { 5.0 }),
                                ),
                            };
                            painter.rect_filled(grip, CornerRadius::same(4), col);
                        }
                    }
                    LayoutKind::Canvas(rects) => {
                        if response.secondary_clicked()
                            && !pointer_over_toolbar
                            && rects.len() > 1
                            && let Some(pos) = response.interact_pointer_pos()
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

                        if response.drag_started()
                            && !pointer_over_toolbar
                            && let Some(pos) = response.interact_pointer_pos()
                        {
                            let mut started = false;
                            for (idx, nr) in rects.iter().enumerate() {
                                let r = norm_to_rect(outer_area, *nr).shrink(half_gap);
                                let handle = Rect::from_min_max(
                                    Pos2::new(r.right() - 24.0, r.bottom() - 24.0),
                                    r.max,
                                );
                                if handle.contains(pos) {
                                    self.undo_stack.push(LayoutKind::Canvas(rects.clone()));
                                    self.dragging_canvas_resize = Some(idx);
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
                            }
                        }

                        if response.dragged()
                            && let Some(pos) = response.interact_pointer_pos()
                        {
                            if let Some(idx) = self.dragging_canvas_resize {
                                if let Some(nr) = rects.get_mut(idx) {
                                    nr.w = ((pos.x - outer_area.left()) / outer_area.width() - nr.x)
                                        .clamp(0.08, 1.0 - nr.x);
                                    nr.h = ((pos.y - outer_area.top()) / outer_area.height() - nr.y)
                                        .clamp(0.08, 1.0 - nr.y);
                                }
                            } else if let Some((idx, grab)) = self.dragging_canvas_move
                                && let Some(nr) = rects.get_mut(idx)
                            {
                                let new_min = pos - grab;
                                nr.x = ((new_min.x - outer_area.left()) / outer_area.width())
                                    .clamp(0.0, 1.0 - nr.w);
                                nr.y = ((new_min.y - outer_area.top()) / outer_area.height())
                                    .clamp(0.0, 1.0 - nr.h);
                            }
                        }

                        draw_fullscreen_zones(
                            painter,
                            outer_area,
                            rects,
                            &pixel_rects,
                            half_gap,
                            pointer_pos,
                            pointer_over_toolbar,
                            true,
                            false,
                            p,
                            true,
                        );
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
                "Click to split  |  Toggle Vertical/Horizontal (or hold Shift)  |  Drag dividers to resize  |  Click × or right-click to remove a zone  |  Clear resets to 1 zone"
            }
            LayoutKind::Canvas(_) => {
                "Drag a zone to move  |  Drag bottom-right corner to resize  |  Right-click to remove  |  Esc to cancel"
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

fn divider_hit_rect(outer: Rect, parent: NormRect, axis: SplitAxis, ratio: f32) -> Rect {
    let p = norm_to_rect(outer, parent);
    match axis {
        SplitAxis::Vertical => {
            let x = p.left() + p.width() * ratio;
            Rect::from_min_max(Pos2::new(x - 10.0, p.top()), Pos2::new(x + 10.0, p.bottom()))
        }
        SplitAxis::Horizontal => {
            let y = p.top() + p.height() * ratio;
            Rect::from_min_max(Pos2::new(p.left(), y - 10.0), Pos2::new(p.right(), y + 10.0))
        }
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
