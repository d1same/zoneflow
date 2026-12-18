use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver};
use std::time::{SystemTime, UNIX_EPOCH};

use egui::{Color32, CornerRadius, Frame, RichText, Stroke, Vec2};

use crate::editor::canvas_widget::{
    ZoneCanvasState, draw_interactive_zone_editor, draw_layout_thumbnail, draw_monitor_map,
};
use crate::model::config::{
    ActivationTrigger, AutoSnapRule, ThemePreference, WorkspaceProfile, ZoneFlowConfig,
    parse_hex_rgb,
};
use crate::model::geometry::{MonitorInfo, NormRect, topology_signature};
use crate::model::layout::{LayoutKind, SplitAxis, SplitNode, ZoneLayout};
use crate::model::rules::WindowIdentity;
use crate::platform::ipc::{EVENT_ARRANGE_NOW, EVENT_RESTORE_NOW, signal_named_event};
use crate::platform::startup::{is_packaged_msix, set_startup_enabled};
use crate::platform::updater::{
    CURRENT_VERSION, GITHUB_REPO, UpdateCheckOutcome, UpdateInfo, check_for_updates,
    download_and_install_update,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditorTab {
    Layouts,
    Profiles,
    Rules,
    Activation,
    Appearance,
}

impl EditorTab {
    pub const ALL: [Self; 5] = [
        Self::Layouts,
        Self::Profiles,
        Self::Rules,
        Self::Activation,
        Self::Appearance,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Layouts => "Layouts & Monitors",
            Self::Profiles => "Workspace Profiles",
            Self::Rules => "Auto-Snap Rules",
            Self::Activation => "Activation & Shortcuts",
            Self::Appearance => "Appearance & System",
        }
    }
}

#[derive(Clone)]
pub enum UpdateUiStatus {
    Idle,
    Checking,
    StoreManaged,
    UpToDate,
    Available(UpdateInfo),
    Installing(String),
    Done(String),
    Error(String),
}

pub enum UpdateWorkerMsg {
    Checked(Result<UpdateCheckOutcome, String>),
    Installed(Result<String, String>),
}

pub struct EditorUiState {
    pub active_tab: EditorTab,
    pub selected_monitor_idx: usize,
    pub editing_layout_id: String,
    pub canvas_state: ZoneCanvasState,
    pub running_windows: Vec<WindowIdentity>,
    pub new_profile_name: String,
    pub new_rule_process: String,
    pub new_rule_title: String,
    pub new_rule_monitor_id: String,
    pub new_rule_zones: Vec<usize>,
    pub new_rule_auto_launch: bool,
    pub new_excluded_app: String,
    pub status_banner: String,
    pub update_status: UpdateUiStatus,
    pub update_rx: Option<Receiver<UpdateWorkerMsg>>,
}

impl EditorUiState {
    pub fn new(cfg: &ZoneFlowConfig, monitors: &[MonitorInfo], running_windows: Vec<WindowIdentity>) -> Self {
        let initial_layout_id = monitors
            .first()
            .map(|m| cfg.layout_for_monitor(&m.id).id.clone())
            .or_else(|| cfg.layouts.first().map(|l| l.id.clone()))
            .unwrap_or_default();

        Self {
            active_tab: EditorTab::Layouts,
            selected_monitor_idx: 0,
            editing_layout_id: initial_layout_id,
            canvas_state: ZoneCanvasState::default(),
            running_windows,
            new_profile_name: String::new(),
            new_rule_process: String::new(),
            new_rule_title: String::new(),
            new_rule_monitor_id: monitors.first().map(|m| m.id.clone()).unwrap_or_default(),
            new_rule_zones: vec![0],
            new_rule_auto_launch: true,
            new_excluded_app: String::new(),
            status_banner: "Live synced with ZoneFlow engine".into(),
            update_status: if is_packaged_msix() {
                UpdateUiStatus::StoreManaged
            } else {
                UpdateUiStatus::Idle
            },
            update_rx: None,
        }
    }

    pub fn poll_update_worker(&mut self) {
        let msg = self.update_rx.as_ref().and_then(|rx| rx.try_recv().ok());
        if let Some(m) = msg {
            self.update_rx = None;
            match m {
                UpdateWorkerMsg::Checked(Ok(UpdateCheckOutcome::StoreManaged)) => {
                    self.update_status = UpdateUiStatus::StoreManaged;
                }
                UpdateWorkerMsg::Checked(Ok(UpdateCheckOutcome::UpToDate { .. })) => {
                    self.update_status = UpdateUiStatus::UpToDate;
                }
                UpdateWorkerMsg::Checked(Ok(UpdateCheckOutcome::Available(info))) => {
                    self.update_status = UpdateUiStatus::Available(info);
                }
                UpdateWorkerMsg::Checked(Err(e)) => {
                    self.update_status = UpdateUiStatus::Error(e);
                }
                UpdateWorkerMsg::Installed(Ok(msg)) => {
                    self.status_banner = msg.clone();
                    self.update_status = UpdateUiStatus::Done(msg);
                }
                UpdateWorkerMsg::Installed(Err(e)) => {
                    self.update_status = UpdateUiStatus::Error(e);
                }
            }
        }
    }
}

pub fn accent_text_color(cfg: &ZoneFlowConfig, dark: bool) -> Color32 {
    let (r, g, b) = cfg.appearance.highlight_rgb();
    if dark {
        Color32::from_rgb(r, g, b)
    } else {
        // Darken accent slightly on light surfaces for crisp WCAG AA text contrast
        Color32::from_rgb(
            ((r as f32) * 0.62) as u8,
            ((g as f32) * 0.62) as u8,
            ((b as f32) * 0.68) as u8,
        )
    }
}

pub fn accent_color(cfg: &ZoneFlowConfig) -> Color32 {
    let (r, g, b) = cfg.appearance.highlight_rgb();
    Color32::from_rgb(r, g, b)
}

pub fn card_frame(dark: bool) -> Frame {
    Frame::NONE
        .fill(if dark {
            Color32::from_rgb(21, 28, 43)
        } else {
            Color32::from_rgb(255, 255, 255)
        })
        .stroke(Stroke::new(
            1.0_f32,
            if dark {
                Color32::from_rgb(38, 50, 74)
            } else {
                Color32::from_rgb(218, 225, 238)
            },
        ))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(14.0)
}

pub fn render_layouts_tab(
    ui: &mut egui::Ui,
    cfg: &mut ZoneFlowConfig,
    monitors: &[MonitorInfo],
    st: &mut EditorUiState,
    dark: bool,
) -> bool {
    let mut dirty = false;
    let accent = accent_color(cfg);
    let accent_txt = accent_text_color(cfg, dark);

    if st.selected_monitor_idx >= monitors.len() && !monitors.is_empty() {
        st.selected_monitor_idx = 0;
    }

    // 1. Multi-Monitor Selector Card
    card_frame(dark).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Connected Monitors").strong().size(15.0));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some(prof) = cfg.active_profile() {
                    ui.label(
                        RichText::new(format!("Active Profile: {}", prof.name))
                            .color(accent_txt)
                            .strong(),
                    );
                }
            });
        });
        ui.add_space(6.0);
        if let Some(clicked_idx) = draw_monitor_map(ui, monitors, st.selected_monitor_idx, accent, dark) {
            st.selected_monitor_idx = clicked_idx;
            if let Some(mon) = monitors.get(clicked_idx) {
                st.editing_layout_id = cfg.layout_for_monitor(&mon.id).id.clone();
            }
        }
        if let Some(mon) = monitors.get(st.selected_monitor_idx) {
            ui.add_space(4.0);
            let assigned_name = cfg.layout_for_monitor(&mon.id).name.clone();
            ui.label(
                RichText::new(format!("Selected: {}  •  Assigned Layout: {}", mon.friendly_name, assigned_name))
                    .small()
                    .weak(),
            );
        }
    });

    ui.add_space(10.0);

    // 2. Layout Gallery Card
    card_frame(dark).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Zone Layouts").strong().size(15.0));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("+ New Canvas").clicked() {
                    let id = unique_id("custom-canvas");
                    cfg.layouts.push(ZoneLayout {
                        id: id.clone(),
                        name: format!("Custom Canvas {}", cfg.layouts.len() + 1),
                        kind: LayoutKind::Canvas(vec![
                            NormRect::new(0.0, 0.0, 0.55, 1.0),
                            NormRect::new(0.55, 0.0, 0.45, 0.5),
                            NormRect::new(0.55, 0.5, 0.45, 0.5),
                        ]),
                        spacing: 8,
                        is_builtin: false,
                    });
                    st.editing_layout_id = id.clone();
                    if let Some(mon) = monitors.get(st.selected_monitor_idx) {
                        cfg.set_monitor_layout(&mon.id, &id);
                    }
                    dirty = true;
                }
                if ui.button("+ New Grid").clicked() {
                    let id = unique_id("custom-grid");
                    cfg.layouts.push(ZoneLayout {
                        id: id.clone(),
                        name: format!("Custom Grid {}", cfg.layouts.len() + 1),
                        kind: LayoutKind::Grid(SplitNode::split_vertical(
                            0.5,
                            SplitNode::Leaf,
                            SplitNode::Leaf,
                        )),
                        spacing: 8,
                        is_builtin: false,
                    });
                    st.editing_layout_id = id.clone();
                    if let Some(mon) = monitors.get(st.selected_monitor_idx) {
                        cfg.set_monitor_layout(&mon.id, &id);
                    }
                    dirty = true;
                }
            });
        });

        ui.add_space(8.0);
        let assigned_id = monitors
            .get(st.selected_monitor_idx)
            .map(|m| cfg.layout_for_monitor(&m.id).id.clone())
            .unwrap_or_else(|| st.editing_layout_id.clone());

        egui::ScrollArea::horizontal().id_salt("layout_gallery").show(ui, |ui| {
            ui.horizontal(|ui| {
                let layouts_snapshot = cfg.layouts.clone();
                for layout in &layouts_snapshot {
                    let is_assigned = layout.id == assigned_id;
                    let is_editing = layout.id == st.editing_layout_id;
                    let card_size = Vec2::new(118.0, 86.0);
                    let (rect, resp) = ui.allocate_exact_size(card_size, egui::Sense::click());
                    let thumb_rect = egui::Rect::from_min_max(
                        rect.min,
                        egui::Pos2::new(rect.max.x, rect.max.y - 20.0),
                    );
                    draw_layout_thumbnail(ui, thumb_rect, layout, accent, is_assigned || is_editing, dark);
                    ui.painter().text(
                        egui::Pos2::new(rect.center().x, rect.max.y - 9.0),
                        egui::Align2::CENTER_CENTER,
                        layout.name.clone(),
                        egui::FontId::proportional(11.5),
                        if is_assigned {
                            accent_txt
                        } else {
                            ui.visuals().text_color()
                        },
                    );
                    if resp.clicked() {
                        st.editing_layout_id = layout.id.clone();
                        if let Some(mon) = monitors.get(st.selected_monitor_idx) {
                            cfg.set_monitor_layout(&mon.id, &layout.id);
                            dirty = true;
                        }
                    }
                    ui.add_space(6.0);
                }
            });
        });
    });

    ui.add_space(10.0);

    // 3. Interactive Visual Zone Editor Card
    let editing_idx = cfg
        .layouts
        .iter()
        .position(|l| l.id == st.editing_layout_id)
        .unwrap_or(0);

    let mut delete_layout = false;
    let mut duplicate_layout = false;

    card_frame(dark).show(ui, |ui| {
        if let Some(layout) = cfg.layouts.get_mut(editing_idx) {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Interactive Zone Editor").strong().size(15.0));
                ui.add_space(10.0);
                ui.label("Name:");
                if ui.add(egui::TextEdit::singleline(&mut layout.name).desired_width(150.0)).changed() {
                    dirty = true;
                }
                ui.add_space(8.0);
                ui.label("Spacing:");
                if ui
                    .add_enabled(
                        !cfg.behavior.zero_gap_mode,
                        egui::Slider::new(&mut layout.spacing, 0..=32).suffix(" px"),
                    )
                    .changed()
                {
                    dirty = true;
                }
                let no_gap_here = cfg.behavior.zero_gap_mode || layout.spacing == 0;
                if ui
                    .selectable_label(no_gap_here, "No Gap (0 px)")
                    .on_hover_text("Toggle flush edge-to-edge zones with zero gap between apps")
                    .clicked()
                {
                    if cfg.behavior.zero_gap_mode {
                        cfg.behavior.zero_gap_mode = false;
                        layout.spacing = 8;
                    } else if layout.spacing == 0 {
                        layout.spacing = 8;
                    } else {
                        layout.spacing = 0;
                    }
                    dirty = true;
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if !layout.is_builtin && ui.button("Delete").clicked() {
                        delete_layout = true;
                    }
                    if ui.button("Duplicate").clicked() {
                        duplicate_layout = true;
                    }
                });
            });

            ui.add_space(6.0);
            // Zone manipulation toolbar
            ui.horizontal_wrapped(|ui| {
                let sel = st.canvas_state.selected_zone;
                match &mut layout.kind {
                    LayoutKind::Grid(root) => {
                        if ui.button("| Split Vertical").clicked()
                            && root.split_leaf(sel, SplitAxis::Vertical) {
                                dirty = true;
                            }
                        if ui.button("— Split Horizontal").clicked()
                            && root.split_leaf(sel, SplitAxis::Horizontal) {
                                dirty = true;
                            }
                        if ui
                            .add_enabled(root.leaf_count() > 1, egui::Button::new("× Merge / Remove Zone"))
                            .clicked()
                            && root.remove_leaf(sel) {
                                st.canvas_state.selected_zone = sel.saturating_sub(1);
                                dirty = true;
                            }
                        if ui.button("Convert to Freeform Canvas").clicked() {
                            layout.convert_to_canvas();
                            dirty = true;
                        }
                        ui.label(
                            RichText::new("Tip: Click a zone to select • Drag dividers to resize")
                                .small()
                                .weak(),
                        );
                    }
                    LayoutKind::Canvas(rects) => {
                        if ui.button("+ Add Zone").clicked() {
                            rects.push(NormRect::new(0.20, 0.20, 0.45, 0.55));
                            st.canvas_state.selected_zone = rects.len() - 1;
                            dirty = true;
                        }
                        if ui
                            .add_enabled(rects.len() > 1, egui::Button::new("× Remove Zone"))
                            .clicked()
                            && sel < rects.len() {
                                rects.remove(sel);
                                st.canvas_state.selected_zone = sel.saturating_sub(1);
                                dirty = true;
                            }
                        ui.label(
                            RichText::new("Tip: Drag zone to move • Drag bottom-right corner to resize")
                                .small()
                                .weak(),
                        );
                    }
                }
            });

            ui.add_space(6.0);
            let mon_ref = monitors.get(st.selected_monitor_idx);
            if draw_interactive_zone_editor(
                ui,
                layout,
                mon_ref,
                cfg.behavior.zero_gap_mode,
                &mut st.canvas_state,
                accent,
                dark,
            ) {
                dirty = true;
            }
        }
    });

    if duplicate_layout {
        if let Some(orig) = cfg.layouts.get(editing_idx).cloned() {
            let id = unique_id("custom");
            let mut copy = orig;
            copy.id = id.clone();
            copy.name = format!("{} Copy", copy.name);
            copy.is_builtin = false;
            cfg.layouts.push(copy);
            st.editing_layout_id = id.clone();
            if let Some(mon) = monitors.get(st.selected_monitor_idx) {
                cfg.set_monitor_layout(&mon.id, &id);
            }
            dirty = true;
        }
    } else if delete_layout && cfg.layouts.len() > 1 {
        cfg.layouts.remove(editing_idx);
        cfg.sanitize();
        st.editing_layout_id = cfg.layouts[0].id.clone();
        dirty = true;
    }

    dirty
}

pub fn render_profiles_tab(
    ui: &mut egui::Ui,
    cfg: &mut ZoneFlowConfig,
    monitors: &[MonitorInfo],
    st: &mut EditorUiState,
    dark: bool,
) -> bool {
    let mut dirty = false;
    let accent_txt = accent_text_color(cfg, dark);
    let current_topology = topology_signature(monitors);

    card_frame(dark).show(ui, |ui| {
        ui.label(RichText::new("Monitor-Aware Workspace Profiles").strong().size(15.0));
        ui.label(
            RichText::new(
                "Create named layout setups (e.g. Coding, Ultrawide, Laptop Only) and bind them to your connected monitors so ZoneFlow switches automatically when you dock or undock.",
            )
            .small()
            .weak(),
        );
        ui.add_space(8.0);

        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut st.new_profile_name)
                    .hint_text("New profile name (e.g. Desk Dual-Monitor)")
                    .desired_width(240.0),
            );
            if ui.button("+ Create Profile").clicked() {
                let name = if st.new_profile_name.trim().is_empty() {
                    format!("Profile {}", cfg.profiles.len() + 1)
                } else {
                    st.new_profile_name.trim().to_string()
                };
                let id = unique_id("profile");
                let default_layout_id = cfg
                    .layouts
                    .first()
                    .map(|l| l.id.clone())
                    .unwrap_or_default();
                cfg.profiles.push(WorkspaceProfile {
                    id: id.clone(),
                    name,
                    bound_topology: None,
                    monitor_layouts: HashMap::new(),
                    default_layout_id,
                });
                cfg.active_profile_id = id;
                st.new_profile_name.clear();
                dirty = true;
            }
        });
    });

    ui.add_space(10.0);

    let mut activate_id: Option<String> = None;
    let mut remove_idx: Option<usize> = None;
    let layouts_list: Vec<(String, String)> =
        cfg.layouts.iter().map(|l| (l.id.clone(), l.name.clone())).collect();

    let profile_count = cfg.profiles.len();
    for (idx, prof) in cfg.profiles.iter_mut().enumerate() {
        let is_active = prof.id == cfg.active_profile_id;
        let is_bound_here = prof.bound_topology.as_deref() == Some(current_topology.as_str());

        card_frame(dark).show(ui, |ui| {
            ui.horizontal(|ui| {
                if ui
                    .add(egui::TextEdit::singleline(&mut prof.name).desired_width(180.0))
                    .changed()
                {
                    dirty = true;
                }
                if is_active {
                    ui.label(RichText::new("ACTIVE").color(accent_txt).strong());
                } else if ui.button("Activate").clicked() {
                    activate_id = Some(prof.id.clone());
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if profile_count > 1 && ui.button("Delete").clicked() {
                        remove_idx = Some(idx);
                    }
                    if is_bound_here {
                        if ui.button("Unbind Monitors").clicked() {
                            prof.bound_topology = None;
                            dirty = true;
                        }
                        ui.label(RichText::new("Auto-Bound to Current Setup").color(accent_txt).small());
                    } else if ui.button("Bind to Current Monitors").clicked() {
                        prof.bound_topology = Some(current_topology.clone());
                        dirty = true;
                    }
                });
            });

            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label("Fallback layout:");
                let cur_name = layouts_list
                    .iter()
                    .find(|(id, _)| *id == prof.default_layout_id)
                    .map(|(_, n)| n.as_str())
                    .unwrap_or("Default");
                egui::ComboBox::from_id_salt(format!("prof_fallback_{}", prof.id))
                    .selected_text(cur_name)
                    .show_ui(ui, |ui| {
                        for (lid, lname) in &layouts_list {
                            if ui
                                .selectable_value(&mut prof.default_layout_id, lid.clone(), lname)
                                .changed()
                            {
                                dirty = true;
                            }
                        }
                    });
                ui.label(
                    RichText::new(format!("• {} monitor override(s)", prof.monitor_layouts.len()))
                        .small()
                        .weak(),
                );
            });
        });
        ui.add_space(8.0);
    }

    if let Some(id) = activate_id {
        cfg.active_profile_id = id;
        dirty = true;
    }
    if let Some(idx) = remove_idx {
        cfg.profiles.remove(idx);
        cfg.sanitize();
        dirty = true;
    }

    dirty
}

pub fn render_rules_tab(
    ui: &mut egui::Ui,
    cfg: &mut ZoneFlowConfig,
    monitors: &[MonitorInfo],
    st: &mut EditorUiState,
    dark: bool,
) -> bool {
    let mut dirty = false;
    let accent = accent_color(cfg);
    let accent_txt = accent_text_color(cfg, dark);

    card_frame(dark).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Auto-Snap Rules & Workspace Arrange").strong().size(15.0));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(
                        egui::Button::new(RichText::new("Arrange Workspace Now (Win+Alt+A)").strong())
                            .fill(accent.gamma_multiply(0.28)),
                    )
                    .clicked()
                {
                    let ok = signal_named_event(EVENT_ARRANGE_NOW);
                    st.status_banner = if ok {
                        "Workspace arranged!".into()
                    } else {
                        "Start ZoneFlow tray engine to run live Arrange.".into()
                    };
                }
                if ui.button("Restore Zones (Win+Alt+R)").clicked() {
                    let ok = signal_named_event(EVENT_RESTORE_NOW);
                    st.status_banner = if ok {
                        "Restored remembered window zones.".into()
                    } else {
                        "Start ZoneFlow tray engine to restore zones.".into()
                    };
                }
            });
        });

        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.label("Pick running app:");
            egui::ComboBox::from_id_salt("running_app_picker")
                .selected_text(if st.new_rule_process.is_empty() {
                    "Choose window..."
                } else {
                    st.new_rule_process.as_str()
                })
                .width(220.0)
                .show_ui(ui, |ui| {
                    let mut seen = std::collections::HashSet::new();
                    for w in &st.running_windows {
                        if seen.insert(w.process_name.to_ascii_lowercase()) {
                            let label = format!("{} — {}", w.process_name, truncate(&w.title, 28));
                            if ui.selectable_label(false, label).clicked() {
                                st.new_rule_process = w.process_name.clone();
                            }
                        }
                    }
                });

            ui.label("Process (.exe):");
            ui.add(
                egui::TextEdit::singleline(&mut st.new_rule_process)
                    .hint_text("Code.exe")
                    .desired_width(140.0),
            );
            ui.label("Title contains:");
            ui.add(
                egui::TextEdit::singleline(&mut st.new_rule_title)
                    .hint_text("(optional)")
                    .desired_width(120.0),
            );
        });

        ui.add_space(6.0);
        let zone_count = monitors
            .iter()
            .find(|m| m.id == st.new_rule_monitor_id)
            .or_else(|| monitors.first())
            .map(|m| cfg.layout_for_monitor(&m.id).zone_count())
            .unwrap_or(4);

        ui.horizontal_wrapped(|ui| {
            ui.label("Target Monitor:");
            let cur_mon_label = monitors
                .iter()
                .find(|m| m.id == st.new_rule_monitor_id)
                .map(|m| m.friendly_name.as_str())
                .unwrap_or("Primary Monitor");
            egui::ComboBox::from_id_salt("rule_mon_picker")
                .selected_text(cur_mon_label)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut st.new_rule_monitor_id, String::new(), "Primary Monitor");
                    for mon in monitors {
                        ui.selectable_value(
                            &mut st.new_rule_monitor_id,
                            mon.id.clone(),
                            &mon.friendly_name,
                        );
                    }
                });

            ui.add_space(8.0);
            ui.label("Zones:");
            for z in 0..zone_count {
                let active = st.new_rule_zones.contains(&z);
                if ui.selectable_label(active, format!("Zone {}", z + 1)).clicked() {
                    if active {
                        st.new_rule_zones.retain(|&i| i != z);
                    } else {
                        st.new_rule_zones.push(z);
                        st.new_rule_zones.sort_unstable();
                    }
                }
            }

            ui.checkbox(&mut st.new_rule_auto_launch, "Auto-snap on launch");
            if ui.button("+ Add Rule").clicked()
                && (!st.new_rule_process.trim().is_empty() || !st.new_rule_title.trim().is_empty())
                && !st.new_rule_zones.is_empty()
            {
                cfg.auto_snap_rules.push(AutoSnapRule {
                    id: unique_id("rule"),
                    enabled: true,
                    process_name: st.new_rule_process.trim().to_string(),
                    title_contains: st.new_rule_title.trim().to_string(),
                    monitor_id: st.new_rule_monitor_id.clone(),
                    zone_indices: st.new_rule_zones.clone(),
                    auto_on_launch: st.new_rule_auto_launch,
                });
                st.new_rule_process.clear();
                st.new_rule_title.clear();
                dirty = true;
            }
        });
    });

    ui.add_space(10.0);

    if cfg.auto_snap_rules.is_empty() {
        card_frame(dark).show(ui, |ui| {
            ui.label(
                RichText::new("No Auto-Snap rules yet. Add your favorite apps above (e.g. Code.exe -> Zone 1, WindowsTerminal.exe -> Zone 3) and press Win+Alt+A anytime.")
                    .weak(),
            );
        });
    } else {
        let mut remove_idx: Option<usize> = None;
        for (idx, rule) in cfg.auto_snap_rules.iter_mut().enumerate() {
            card_frame(dark).show(ui, |ui| {
                ui.horizontal(|ui| {
                    if ui.checkbox(&mut rule.enabled, "").changed() {
                        dirty = true;
                    }
                    ui.label(RichText::new(&rule.process_name).strong());
                    if !rule.title_contains.is_empty() {
                        ui.label(RichText::new(format!("title~\"{}\"", rule.title_contains)).weak());
                    }
                    let zones_label: Vec<String> =
                        rule.zone_indices.iter().map(|z| format!("{}", z + 1)).collect();
                    ui.label(
                        RichText::new(format!("→ Zone(s) {}", zones_label.join(" + ")))
                            .color(accent_txt)
                            .strong(),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Delete").clicked() {
                            remove_idx = Some(idx);
                        }
                        if ui.checkbox(&mut rule.auto_on_launch, "Auto on launch").changed() {
                            dirty = true;
                        }
                    });
                });
            });
            ui.add_space(6.0);
        }
        if let Some(idx) = remove_idx {
            cfg.auto_snap_rules.remove(idx);
            dirty = true;
        }
    }

    dirty
}

pub fn render_activation_tab(
    ui: &mut egui::Ui,
    cfg: &mut ZoneFlowConfig,
    st: &mut EditorUiState,
    dark: bool,
) -> bool {
    let mut dirty = false;
    let accent_txt = accent_text_color(cfg, dark);

    card_frame(dark).show(ui, |ui| {
        ui.label(RichText::new("Drag Activation & Spanning").strong().size(15.0));
        ui.add_space(6.0);

        ui.horizontal(|ui| {
            ui.label("Zone overlay trigger:");
            egui::ComboBox::from_id_salt("trigger_combo")
                .selected_text(cfg.behavior.activation_trigger.label())
                .width(240.0)
                .show_ui(ui, |ui| {
                    for trig in ActivationTrigger::ALL {
                        if ui
                            .selectable_value(&mut cfg.behavior.activation_trigger, trig, trig.label())
                            .changed()
                        {
                            dirty = true;
                        }
                    }
                });
        });

        ui.add_space(6.0);
        if ui
            .checkbox(
                &mut cfg.behavior.zero_gap_mode,
                "Zero-gap edge-to-edge mode (remove all gaps between snapped apps and screen edges across every layout)",
            )
            .changed()
        {
            dirty = true;
        }
        if ui
            .checkbox(
                &mut cfg.behavior.enable_top_edge_quick_drop,
                "Top-Edge Quick-Drop Bar (drag any window to top-center of monitor to snap 1-handed without Shift)",
            )
            .changed()
        {
            dirty = true;
        }
        if ui
            .checkbox(
                &mut cfg.behavior.allow_multi_zone_ctrl,
                "Multi-zone spanning while holding Ctrl during drag",
            )
            .changed()
        {
            dirty = true;
        }
        if ui
            .checkbox(
                &mut cfg.behavior.allow_border_span,
                "Span adjacent zones when hovering near their shared border",
            )
            .changed()
        {
            dirty = true;
        }
        if cfg.behavior.allow_border_span {
            ui.horizontal(|ui| {
                ui.add_space(22.0);
                ui.label("Border sensitivity:");
                if ui
                    .add(
                        egui::Slider::new(&mut cfg.behavior.border_span_sensitivity_px, 8..=48)
                            .suffix(" px"),
                    )
                    .changed()
                {
                    dirty = true;
                }
            });
        }
    });

    ui.add_space(10.0);

    card_frame(dark).show(ui, |ui| {
        ui.label(RichText::new("Smart Window Memory & Profiles").strong().size(15.0));
        ui.add_space(6.0);
        if ui
            .checkbox(
                &mut cfg.behavior.restore_original_size_on_unsnap,
                "Restore window's original size when dragging out of a zone",
            )
            .changed()
        {
            dirty = true;
        }
        if ui
            .checkbox(
                &mut cfg.behavior.restore_zones_on_display_change,
                "Automatically restore remembered windows after monitor sleep / replug",
            )
            .changed()
        {
            dirty = true;
        }
        if ui
            .checkbox(
                &mut cfg.behavior.auto_switch_profile_on_topology_change,
                "Auto-switch workspace profile when monitors connect or disconnect",
            )
            .changed()
        {
            dirty = true;
        }
        if ui
            .checkbox(
                &mut cfg.behavior.enable_auto_snap_on_launch,
                "Enable Auto-Snap rules for newly launched app windows",
            )
            .changed()
        {
            dirty = true;
        }
    });

    ui.add_space(10.0);

    card_frame(dark).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Keyboard Power Shortcuts").strong().size(15.0));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .checkbox(&mut cfg.behavior.enable_keyboard_shortcuts, "Enabled")
                    .changed()
                {
                    dirty = true;
                }
            });
        });
        ui.add_space(6.0);
        egui::Grid::new("shortcuts_table")
            .num_columns(2)
            .spacing([24.0, 6.0])
            .show(ui, |ui| {
                let rows = [
                    ("Win + Shift + ~", "Open ZoneFlow Layout Editor"),
                    ("Win + Alt + Arrows", "Move active window to adjacent zone (wraps across monitors)"),
                    ("Win + Alt + 1..9", "Jump active window directly to Zone 1–9"),
                    ("Win + Alt + Shift + Arrows", "Expand/span active window into adjacent zone"),
                    ("Win + Alt + A", "Arrange all open apps via Auto-Snap Rules"),
                    ("Win + Alt + R", "Restore all remembered windows to their zones"),
                ];
                for (keys, desc) in rows {
                    ui.label(RichText::new(keys).monospace().color(accent_txt).strong());
                    ui.label(desc);
                    ui.end_row();
                }
            });
    });

    ui.add_space(10.0);

    card_frame(dark).show(ui, |ui| {
        ui.label(RichText::new("Excluded Apps").strong().size(15.0));
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut st.new_excluded_app)
                    .hint_text("e.g. obs64.exe")
                    .desired_width(180.0),
            );
            if ui.button("+ Exclude").clicked() && !st.new_excluded_app.trim().is_empty() {
                cfg.behavior
                    .excluded_apps
                    .push(st.new_excluded_app.trim().to_ascii_lowercase());
                st.new_excluded_app.clear();
                dirty = true;
            }
        });
        ui.add_space(6.0);
        let mut remove_ex: Option<usize> = None;
        ui.horizontal_wrapped(|ui| {
            for (idx, app) in cfg.behavior.excluded_apps.iter().enumerate() {
                if ui.small_button(format!("{app}  ×")).clicked() {
                    remove_ex = Some(idx);
                }
            }
        });
        if let Some(i) = remove_ex {
            cfg.behavior.excluded_apps.remove(i);
            dirty = true;
        }
    });

    dirty
}

pub fn render_appearance_tab(
    ui: &mut egui::Ui,
    cfg: &mut ZoneFlowConfig,
    st: &mut EditorUiState,
    dark: bool,
) -> bool {
    let mut dirty = false;

    card_frame(dark).show(ui, |ui| {
        ui.label(RichText::new("Overlay Visuals").strong().size(15.0));
        ui.add_space(8.0);

        ui.horizontal(|ui| {
            ui.label("Accent Color:");
            let swatches = [
                ("Teal", "#06B6D4"),
                ("Sky", "#38BDF8"),
                ("Cobalt", "#3B82F6"),
                ("Indigo", "#818CF8"),
                ("Emerald", "#10B981"),
                ("Amber", "#F59E0B"),
                ("Rose", "#F43F5E"),
            ];
            for (name, hex) in swatches {
                let (r, g, b) = parse_hex_rgb(hex).unwrap_or((56, 189, 248));
                let col = Color32::from_rgb(r, g, b);
                let selected = cfg.appearance.highlight_hex.eq_ignore_ascii_case(hex);
                let btn = egui::Button::new(RichText::new(name).color(Color32::WHITE).small())
                    .fill(col)
                    .stroke(if selected {
                        Stroke::new(2.0_f32, Color32::WHITE)
                    } else {
                        Stroke::NONE
                    });
                if ui.add(btn).clicked() {
                    cfg.appearance.highlight_hex = hex.to_string();
                    dirty = true;
                }
            }
            if ui
                .add(egui::TextEdit::singleline(&mut cfg.appearance.highlight_hex).desired_width(82.0))
                .changed()
            {
                dirty = true;
            }
        });

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label("Inactive opacity:");
            if ui
                .add(egui::Slider::new(&mut cfg.appearance.inactive_opacity, 0.08..=0.60))
                .changed()
            {
                dirty = true;
            }
        });
        ui.horizontal(|ui| {
            ui.label("Active hover opacity:");
            if ui
                .add(egui::Slider::new(&mut cfg.appearance.active_opacity, 0.20..=0.85))
                .changed()
            {
                dirty = true;
            }
        });
        ui.horizontal(|ui| {
            ui.label("Corner radius:");
            if ui
                .add(egui::Slider::new(&mut cfg.appearance.corner_radius, 0.0..=24.0).suffix(" px"))
                .changed()
            {
                dirty = true;
            }
        });
        if ui
            .checkbox(&mut cfg.appearance.show_zone_numbers, "Show large zone numbers")
            .changed()
        {
            dirty = true;
        }
        if ui
            .checkbox(
                &mut cfg.appearance.show_zone_dimensions,
                "Show pixel dimensions inside zones",
            )
            .changed()
        {
            dirty = true;
        }
    });

    ui.add_space(10.0);

    card_frame(dark).show(ui, |ui| {
        ui.label(RichText::new("System & Microsoft Store Readiness").strong().size(15.0));
        ui.add_space(8.0);

        ui.horizontal(|ui| {
            ui.label("Editor Theme:");
            for (pref, label) in [
                (ThemePreference::System, "Follow Windows"),
                (ThemePreference::Dark, "Dark"),
                (ThemePreference::Light, "Light"),
            ] {
                if ui
                    .selectable_value(&mut cfg.behavior.theme, pref, label)
                    .changed()
                {
                    dirty = true;
                }
            }
        });

        ui.add_space(6.0);
        let packaged = is_packaged_msix();
        if packaged {
            ui.label("Launch at Windows startup: Managed via Windows Settings → Apps → Startup (MSIX StartupTask).");
        } else if ui
            .checkbox(&mut cfg.behavior.launch_at_startup, "Start ZoneFlow automatically when Windows signs in")
            .changed()
        {
            match set_startup_enabled(cfg.behavior.launch_at_startup) {
                Ok(()) => dirty = true,
                Err(e) => st.status_banner = format!("Startup update failed: {e}"),
            }
        }

        if ui
            .checkbox(&mut cfg.behavior.paused, "Pause window snapping temporarily")
            .changed()
        {
            dirty = true;
        }

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui.button("Copy Config JSON").clicked()
                && let Ok(json) = serde_json::to_string_pretty(cfg) {
                    ui.ctx().copy_text(json);
                    st.status_banner = "Copied full config JSON to clipboard.".into();
                }
            if ui.button("Reset to Defaults").clicked() {
                *cfg = ZoneFlowConfig::default();
                st.status_banner = "Reset configuration to defaults.".into();
                dirty = true;
            }
        });

        ui.add_space(8.0);
        let pkg_badge = if packaged {
            "Runtime Mode: Packaged MSIX (Microsoft Store Ready)"
        } else {
            "Runtime Mode: Standalone Native Binary (MSIX packaging supported via scripts/package-msix.ps1)"
        };
        ui.label(RichText::new(pkg_badge).small().weak());
    });

    ui.add_space(10.0);

    // In-App GitHub Auto-Updater Card (automatically defers to Microsoft Store when MSIX-packaged)
    let packaged = is_packaged_msix();
    card_frame(dark).show(ui, |ui| {
        let accent_txt = accent_text_color(cfg, dark);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Updates").strong().size(15.0));
            ui.label(RichText::new(format!("v{CURRENT_VERSION}")).small().weak());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if !packaged {
                    let busy = matches!(
                        st.update_status,
                        UpdateUiStatus::Checking | UpdateUiStatus::Installing(_)
                    );
                    if ui
                        .add_enabled(!busy, egui::Button::new("Check for Updates"))
                        .clicked()
                    {
                        st.update_status = UpdateUiStatus::Checking;
                        let (tx, rx) = mpsc::channel();
                        st.update_rx = Some(rx);
                        let ctx = ui.ctx().clone();
                        std::thread::spawn(move || {
                            let _ = tx.send(UpdateWorkerMsg::Checked(check_for_updates()));
                            ctx.request_repaint();
                        });
                    }
                }
            });
        });

        ui.add_space(6.0);
        match st.update_status.clone() {
            UpdateUiStatus::StoreManaged => {
                ui.label("Updates are managed automatically by the Microsoft Store.");
            }
            UpdateUiStatus::Idle => {
                ui.label(
                    RichText::new(format!(
                        "Checks GitHub Releases ({GITHUB_REPO}) over HTTPS with SHA-256 verification. Upgrading preserves all layouts, profiles, rules, and settings."
                    ))
                    .small()
                    .weak(),
                );
            }
            UpdateUiStatus::Checking => {
                ui.label("Checking GitHub Releases for updates...");
            }
            UpdateUiStatus::UpToDate => {
                ui.label(
                    RichText::new(format!("You're up to date (v{CURRENT_VERSION})."))
                        .color(accent_txt)
                        .strong(),
                );
            }
            UpdateUiStatus::Available(info) => {
                ui.label(
                    RichText::new(format!("Update available: v{}", info.version))
                        .color(accent_txt)
                        .strong(),
                );
                if !info.notes.trim().is_empty() {
                    ui.add_space(4.0);
                    ui.label(RichText::new(truncate(info.notes.trim(), 240)).small().weak());
                }
                ui.add_space(6.0);
                if ui
                    .button(format!(
                        "Download & Install v{} (Preserves All Settings)",
                        info.version
                    ))
                    .clicked()
                {
                    st.update_status = UpdateUiStatus::Installing(info.version.clone());
                    let (tx, rx) = mpsc::channel();
                    st.update_rx = Some(rx);
                    let ctx = ui.ctx().clone();
                    std::thread::spawn(move || {
                        let _ = tx.send(UpdateWorkerMsg::Installed(download_and_install_update(
                            &info,
                        )));
                        ctx.request_repaint();
                    });
                }
            }
            UpdateUiStatus::Installing(ver) => {
                ui.label(format!("Downloading & verifying v{ver} (SHA-256)..."));
            }
            UpdateUiStatus::Done(msg) => {
                ui.label(RichText::new(msg).color(accent_txt).strong());
            }
            UpdateUiStatus::Error(err) => {
                ui.label(RichText::new(format!("Update check: {err}")).small().weak());
            }
        }
    });

    dirty
}

fn unique_id(prefix: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{prefix}-{nanos}")
}

fn truncate(s: &str, max_chars: usize) -> String {
    let mut out: String = s.chars().take(max_chars).collect();
    if s.chars().count() > max_chars {
        out.push('…');
    }
    out
}
