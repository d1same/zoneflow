use std::collections::HashMap;
use std::process::Command;
use std::sync::mpsc::{self, Receiver};
use std::time::{SystemTime, UNIX_EPOCH};

use egui::{Align, Color32, Layout, Pos2, Rect, RichText, Sense, Vec2};

use crate::editor::canvas_widget::{
    draw_layout_thumbnail, draw_monitor_map, draw_overlay_live_preview,
};
use crate::editor::theme::{
    NavIcon, Palette, card, color_swatch, control_row, hairline, keycaps, page_header, pill_badge,
    primary_button, primary_button_enabled, secondary_button, secondary_button_enabled,
    segmented_control, styled_text_edit, toggle_row,
};
use crate::model::config::{
    ActivationTrigger, AutoSnapRule, ThemePreference, WorkspaceProfile, ZoneFlowConfig,
    parse_hex_rgb,
};
use crate::model::geometry::{MonitorInfo, topology_signature};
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
    AutoSnap,
    Shortcuts,
    Appearance,
}

impl EditorTab {
    pub const ALL: [Self; 4] = [
        Self::Layouts,
        Self::AutoSnap,
        Self::Shortcuts,
        Self::Appearance,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Layouts => "Layouts",
            Self::AutoSnap => "Auto-Snap",
            Self::Shortcuts => "Snapping & Keys",
            Self::Appearance => "Appearance",
        }
    }

    pub fn icon(self) -> NavIcon {
        match self {
            Self::Layouts => NavIcon::Layouts,
            Self::AutoSnap => NavIcon::AutoSnap,
            Self::Shortcuts => NavIcon::Shortcuts,
            Self::Appearance => NavIcon::Appearance,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutoSnapSubTab {
    Rules,
    Profiles,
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
    pub auto_snap_subtab: AutoSnapSubTab,
    pub selected_monitor_idx: usize,
    pub editing_layout_id: String,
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
    pub close_requested_for_update: bool,
}

impl EditorUiState {
    pub fn new(
        cfg: &ZoneFlowConfig,
        monitors: &[MonitorInfo],
        running_windows: Vec<WindowIdentity>,
    ) -> Self {
        let initial_layout_id = monitors
            .first()
            .map(|m| cfg.layout_for_monitor(&m.id).id.clone())
            .or_else(|| cfg.layouts.first().map(|l| l.id.clone()))
            .unwrap_or_default();

        Self {
            active_tab: EditorTab::Layouts,
            auto_snap_subtab: AutoSnapSubTab::Rules,
            selected_monitor_idx: 0,
            editing_layout_id: initial_layout_id,
            running_windows,
            new_profile_name: String::new(),
            new_rule_process: String::new(),
            new_rule_title: String::new(),
            new_rule_monitor_id: monitors.first().map(|m| m.id.clone()).unwrap_or_default(),
            new_rule_zones: vec![0],
            new_rule_auto_launch: true,
            new_excluded_app: String::new(),
            status_banner: "All changes synced live".into(),
            update_status: if is_packaged_msix() {
                UpdateUiStatus::StoreManaged
            } else {
                UpdateUiStatus::Idle
            },
            update_rx: None,
            close_requested_for_update: false,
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
                    self.close_requested_for_update = true;
                }
                UpdateWorkerMsg::Installed(Err(e)) => {
                    self.update_status = UpdateUiStatus::Error(e);
                }
            }
        }
    }
}

pub fn render_layouts_tab(
    ui: &mut egui::Ui,
    cfg: &mut ZoneFlowConfig,
    monitors: &[MonitorInfo],
    st: &mut EditorUiState,
    p: Palette,
) -> bool {
    let mut dirty = false;

    if st.selected_monitor_idx >= monitors.len() && !monitors.is_empty() {
        st.selected_monitor_idx = 0;
    }

    // Header row with clean Display & Profile pills on right
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(
                RichText::new("Layouts")
                    .size(22.0)
                    .strong()
                    .color(p.text_primary),
            );
            ui.label(
                RichText::new("Pick a preset for each display, or edit any grid directly on your monitor.")
                    .size(13.0)
                    .color(p.text_secondary),
            );
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if let Some(prof) = cfg.active_profile() {
                pill_badge(
                    ui,
                    &format!("Profile: {}", prof.name),
                    p.accent_text,
                    p.accent_soft,
                );
            }
            if monitors.len() == 1
                && let Some(mon) = monitors.first()
            {
                let label = format!(
                    "Primary  •  {} × {}",
                    mon.bounds.width(),
                    mon.bounds.height()
                );
                pill_badge(ui, &label, p.text_secondary, p.bg_subtle);
            }
        });
    });

    ui.add_space(10.0);

    // 1. Multi-Monitor Selector (only shown when 2+ displays are connected)
    if monitors.len() > 1 {
        card(p).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Displays")
                        .size(14.5)
                        .strong()
                        .color(p.text_primary),
                );
                if let Some(mon) = monitors.get(st.selected_monitor_idx) {
                    let assigned_name = &cfg.layout_for_monitor(&mon.id).name;
                    ui.label(
                        RichText::new(format!("•  Active layout: {assigned_name}"))
                            .size(12.5)
                            .color(p.text_secondary),
                    );
                }
            });
            ui.add_space(6.0);
            if let Some(clicked_idx) = draw_monitor_map(ui, monitors, st.selected_monitor_idx, p) {
                st.selected_monitor_idx = clicked_idx;
                if let Some(mon) = monitors.get(clicked_idx) {
                    st.editing_layout_id = cfg.layout_for_monitor(&mon.id).id.clone();
                }
            }
        });
        ui.add_space(10.0);
    }

    // Always keep the active layout strictly synced to the currently selected display
    let selected_mon_id = monitors
        .get(st.selected_monitor_idx)
        .map(|m| m.id.clone())
        .unwrap_or_default();
    let assigned_id = if !selected_mon_id.is_empty() {
        cfg.layout_for_monitor(&selected_mon_id).id.clone()
    } else {
        st.editing_layout_id.clone()
    };
    st.editing_layout_id = assigned_id.clone();

    // 2. Clean, Spacious Layout Picker + On-Screen Editor Launch
    let mut delete_layout_id: Option<String> = None;

    card(p).show(ui, |ui| {
        let heading = if monitors.len() > 1 {
            format!("Layouts for Display {}", st.selected_monitor_idx + 1)
        } else {
            "Choose a Layout".to_string()
        };

        ui.horizontal(|ui| {
            ui.label(
                RichText::new(heading)
                    .size(15.0)
                    .strong()
                    .color(p.text_primary),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if primary_button(ui, "+ New Layout on Screen", p).clicked() {
                    spawn_on_screen_editor(&selected_mon_id, None);
                    st.status_banner = "Opened blank grid on screen".into();
                }
            });
        });

        ui.add_space(10.0);

        // Clean wrapped grid of big, legible layout cards (no awkward horizontal scrolling!)
        let layouts_snapshot = cfg.layouts.clone();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(10.0, 10.0);
            for layout in &layouts_snapshot {
                let is_assigned = layout.id == assigned_id;
                let card_size = Vec2::new(134.0, 90.0);
                let (rect, resp) = ui.allocate_exact_size(card_size, Sense::click());
                let thumb_rect =
                    Rect::from_min_max(rect.min, Pos2::new(rect.max.x, rect.max.y - 21.0));
                draw_layout_thumbnail(ui, thumb_rect, layout, is_assigned, resp.hovered(), p);

                // Clean label below thumbnail
                ui.painter().text(
                    Pos2::new(rect.center().x, rect.max.y - 9.0),
                    egui::Align2::CENTER_CENTER,
                    &layout.name,
                    egui::FontId::proportional(11.5),
                    if is_assigned {
                        p.accent_text
                    } else {
                        p.text_primary
                    },
                );

                if resp.clicked() {
                    st.editing_layout_id = layout.id.clone();
                    if !selected_mon_id.is_empty() {
                        cfg.set_monitor_layout(&selected_mon_id, &layout.id);
                        dirty = true;
                    }
                }
            }
        });

        ui.add_space(10.0);
        hairline(ui, p);
        ui.add_space(6.0);

        // Simple, logical footer bar for the currently selected layout
        if let Some(layout) = cfg.layouts.iter_mut().find(|l| l.id == assigned_id) {
            let layout_id_clone = layout.id.clone();
            let is_builtin = layout.is_builtin;
            let zone_count = layout.zone_count();

            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(format!("{}  •  {} zone(s)", layout.name, zone_count))
                            .size(13.5)
                            .strong()
                            .color(p.text_primary),
                    );
                    let desc = if is_builtin {
                        "Click Edit on Screen to customize a copy right on your monitor."
                    } else {
                        "Click Edit on Screen to split, drag dividers, or remove zones right on your monitor."
                    };
                    ui.label(RichText::new(desc).size(12.0).color(p.text_secondary));
                });

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if primary_button(ui, "Edit on Screen", p).clicked() {
                        spawn_on_screen_editor(&selected_mon_id, Some(&layout_id_clone));
                        st.status_banner = "Opened layout editor on monitor".into();
                    }

                    if !is_builtin && secondary_button(ui, "Delete", p).clicked() {
                        delete_layout_id = Some(layout_id_clone);
                    }

                    let is_zero = cfg.behavior.zero_gap_mode || layout.spacing == 0;
                    let mut gap_choice = is_zero;
                    if segmented_control(
                        ui,
                        &mut gap_choice,
                        &[(false, "Spaced"), (true, "No Gap")],
                        p,
                    ) {
                        if gap_choice {
                            layout.spacing = 0;
                        } else {
                            cfg.behavior.zero_gap_mode = false;
                            if layout.spacing == 0 {
                                layout.spacing = 8;
                            }
                        }
                        dirty = true;
                    }
                    if !is_zero {
                        ui.allocate_ui_with_layout(
                            Vec2::new(146.0, 32.0),
                            Layout::left_to_right(Align::Center),
                            |ui| {
                                ui.spacing_mut().slider_width = 86.0;
                                if ui
                                    .add(
                                        egui::Slider::new(&mut layout.spacing, 2..=32)
                                            .suffix(" px"),
                                    )
                                    .changed()
                                {
                                    dirty = true;
                                }
                            },
                        );
                    }
                });
            });
        }
    });

    if let Some(del_id) = delete_layout_id
        && cfg.layouts.len() > 1
    {
        cfg.layouts.retain(|l| l.id != del_id);
        cfg.sanitize();
        if !selected_mon_id.is_empty() {
            st.editing_layout_id = cfg.layout_for_monitor(&selected_mon_id).id.clone();
        }
        dirty = true;
    }

    dirty
}

fn spawn_on_screen_editor(monitor_id: &str, layout_id: Option<&str>) {
    if let Ok(exe) = std::env::current_exe() {
        let mut cmd = Command::new(exe);
        cmd.arg("--edit-layout");
        cmd.arg(if monitor_id.is_empty() { "_" } else { monitor_id });
        if let Some(lid) = layout_id {
            cmd.arg(lid);
        }
        let _ = cmd.spawn();
    }
}

pub fn render_auto_snap_tab(
    ui: &mut egui::Ui,
    cfg: &mut ZoneFlowConfig,
    monitors: &[MonitorInfo],
    st: &mut EditorUiState,
    p: Palette,
) -> bool {
    let mut dirty = false;

    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(RichText::new("Auto-Snap").size(22.0).strong().color(p.text_primary));
            ui.label(
                RichText::new("Assign favorite apps to zones or switch multi-monitor profiles automatically.")
                    .size(13.0)
                    .color(p.text_secondary),
            );
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if primary_button(ui, "Arrange Windows", p).clicked() {
                let ok = signal_named_event(EVENT_ARRANGE_NOW);
                st.status_banner = if ok {
                    "Arranged open windows".into()
                } else {
                    "Start ZoneFlow tray app first".into()
                };
            }
            if secondary_button(ui, "Restore Zones", p).clicked() {
                let ok = signal_named_event(EVENT_RESTORE_NOW);
                st.status_banner = if ok {
                    "Restored remembered zones".into()
                } else {
                    "Start ZoneFlow tray app first".into()
                };
            }
        });
    });

    ui.add_space(12.0);
    segmented_control(
        ui,
        &mut st.auto_snap_subtab,
        &[
            (AutoSnapSubTab::Rules, "App Rules"),
            (AutoSnapSubTab::Profiles, "Workspace Profiles"),
        ],
        p,
    );
    ui.add_space(14.0);

    match st.auto_snap_subtab {
        AutoSnapSubTab::Rules => {
            dirty |= render_rules_section(ui, cfg, monitors, st, p);
        }
        AutoSnapSubTab::Profiles => {
            dirty |= render_profiles_section(ui, cfg, monitors, st, p);
        }
    }

    dirty
}

fn render_rules_section(
    ui: &mut egui::Ui,
    cfg: &mut ZoneFlowConfig,
    monitors: &[MonitorInfo],
    st: &mut EditorUiState,
    p: Palette,
) -> bool {
    let mut dirty = false;

    card(p).show(ui, |ui| {
        ui.label(
            RichText::new("Add App Rule")
                .size(14.5)
                .strong()
                .color(p.text_primary),
        );
        ui.add_space(8.0);

        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt("running_app_picker_v2")
                .selected_text(if st.new_rule_process.is_empty() {
                    "Pick open app..."
                } else {
                    st.new_rule_process.as_str()
                })
                .width(195.0)
                .show_ui(ui, |ui| {
                    let mut seen = std::collections::HashSet::new();
                    for w in &st.running_windows {
                        if seen.insert(w.process_name.to_ascii_lowercase()) {
                            let label = format!("{} — {}", w.process_name, truncate(&w.title, 26));
                            if ui.selectable_label(false, label).clicked() {
                                st.new_rule_process = w.process_name.clone();
                            }
                        }
                    }
                });

            ui.add(styled_text_edit(
                &mut st.new_rule_process,
                "Process (e.g. Code.exe)",
                175.0,
            ));
            ui.add(styled_text_edit(
                &mut st.new_rule_title,
                "Title filter (optional)",
                175.0,
            ));
        });

        ui.add_space(8.0);
        let zone_count = monitors
            .iter()
            .find(|m| m.id == st.new_rule_monitor_id)
            .or_else(|| monitors.first())
            .map(|m| cfg.layout_for_monitor(&m.id).zone_count())
            .unwrap_or(4);

        ui.horizontal(|ui| {
            let cur_mon_label = monitors
                .iter()
                .find(|m| m.id == st.new_rule_monitor_id)
                .map(|m| m.friendly_name.as_str())
                .unwrap_or("Primary Display");
            egui::ComboBox::from_id_salt("rule_mon_picker_v2")
                .selected_text(cur_mon_label)
                .width(195.0)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut st.new_rule_monitor_id, String::new(), "Primary Display");
                    for mon in monitors {
                        ui.selectable_value(
                            &mut st.new_rule_monitor_id,
                            mon.id.clone(),
                            &mon.friendly_name,
                        );
                    }
                });

            ui.label(RichText::new("Target Zones:").color(p.text_secondary));
            for z in 0..zone_count {
                let active = st.new_rule_zones.contains(&z);
                let (zr, zresp) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::click());
                let fill = if active { p.accent_soft } else { p.bg_subtle };
                let border = if active { p.accent } else { p.border };
                let txt = if active { p.accent_text } else { p.text_primary };
                ui.painter()
                    .rect_filled(zr, egui::CornerRadius::same(6), fill);
                ui.painter().rect_stroke(
                    zr,
                    egui::CornerRadius::same(6),
                    egui::Stroke::new(if active { 1.5_f32 } else { 1.0_f32 }, border),
                    egui::StrokeKind::Inside,
                );
                ui.painter().text(
                    zr.center(),
                    egui::Align2::CENTER_CENTER,
                    format!("{}", z + 1),
                    egui::FontId::proportional(12.5),
                    txt,
                );
                if zresp.clicked() {
                    if active {
                        st.new_rule_zones.retain(|&i| i != z);
                    } else {
                        st.new_rule_zones.push(z);
                        st.new_rule_zones.sort_unstable();
                    }
                }
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let can_add = (!st.new_rule_process.trim().is_empty()
                    || !st.new_rule_title.trim().is_empty())
                    && !st.new_rule_zones.is_empty();
                if primary_button_enabled(ui, can_add, "+ Add Rule", p).clicked() {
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
                ui.checkbox(&mut st.new_rule_auto_launch, "Snap on launch");
            });
        });
    });

    ui.add_space(12.0);

    if cfg.auto_snap_rules.is_empty() {
        card(p).show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(14.0);
                ui.label(
                    RichText::new("No app rules yet")
                        .size(14.0)
                        .strong()
                        .color(p.text_primary),
                );
                ui.label(
                    RichText::new("Add an app above (like Code.exe -> Zone 1) and click Arrange Windows anytime.")
                        .size(12.5)
                        .color(p.text_secondary),
                );
                ui.add_space(14.0);
            });
        });
    } else {
        let mut remove_idx: Option<usize> = None;
        card(p).show(ui, |ui| {
            let count = cfg.auto_snap_rules.len();
            for (idx, rule) in cfg.auto_snap_rules.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    if crate::editor::theme::toggle_switch(ui, &mut rule.enabled, p).changed() {
                        dirty = true;
                    }
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(&rule.process_name)
                            .size(13.5)
                            .strong()
                            .color(p.text_primary),
                    );
                    if !rule.title_contains.is_empty() {
                        pill_badge(
                            ui,
                            &format!("contains \"{}\"", rule.title_contains),
                            p.text_secondary,
                            p.bg_subtle,
                        );
                    }
                    let zones_label: Vec<String> =
                        rule.zone_indices.iter().map(|z| format!("{}", z + 1)).collect();
                    pill_badge(
                        ui,
                        &format!("Zone {}", zones_label.join(" + ")),
                        p.accent_text,
                        p.accent_soft,
                    );

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if secondary_button(ui, "Remove", p).clicked() {
                            remove_idx = Some(idx);
                        }
                        if ui.checkbox(&mut rule.auto_on_launch, "On launch").changed() {
                            dirty = true;
                        }
                    });
                });
                if idx + 1 < count {
                    hairline(ui, p);
                }
            }
        });
        if let Some(idx) = remove_idx {
            cfg.auto_snap_rules.remove(idx);
            dirty = true;
        }
    }

    dirty
}

fn render_profiles_section(
    ui: &mut egui::Ui,
    cfg: &mut ZoneFlowConfig,
    monitors: &[MonitorInfo],
    st: &mut EditorUiState,
    p: Palette,
) -> bool {
    let mut dirty = false;
    let current_topology = topology_signature(monitors);

    card(p).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.add(styled_text_edit(
                &mut st.new_profile_name,
                "New profile name (e.g. Coding Desk, Laptop Only)",
                300.0,
            ));
            if primary_button(ui, "+ Create Profile", p).clicked() {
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

    ui.add_space(12.0);

    let mut activate_id: Option<String> = None;
    let mut remove_idx: Option<usize> = None;
    let layouts_list: Vec<(String, String)> =
        cfg.layouts.iter().map(|l| (l.id.clone(), l.name.clone())).collect();
    let profile_count = cfg.profiles.len();

    for (idx, prof) in cfg.profiles.iter_mut().enumerate() {
        let is_active = prof.id == cfg.active_profile_id;
        let is_bound_here = prof.bound_topology.as_deref() == Some(current_topology.as_str());

        card(p).show(ui, |ui| {
            ui.horizontal(|ui| {
                if ui
                    .add(styled_text_edit(&mut prof.name, "Profile name", 190.0))
                    .changed()
                {
                    dirty = true;
                }
                if is_active {
                    pill_badge(ui, "Active", p.accent_text, p.accent_soft);
                } else if secondary_button(ui, "Switch to Profile", p).clicked() {
                    activate_id = Some(prof.id.clone());
                }

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if profile_count > 1 && secondary_button(ui, "Delete", p).clicked() {
                        remove_idx = Some(idx);
                    }
                    if is_bound_here {
                        if secondary_button(ui, "Unbind Displays", p).clicked() {
                            prof.bound_topology = None;
                            dirty = true;
                        }
                        pill_badge(ui, "Auto-switches for this setup", p.success, p.bg_subtle);
                    } else if secondary_button(ui, "Auto-bind to Current Displays", p).clicked() {
                        prof.bound_topology = Some(current_topology.clone());
                        dirty = true;
                    }
                });
            });

            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Default layout:").color(p.text_secondary));
                let cur_name = layouts_list
                    .iter()
                    .find(|(id, _)| *id == prof.default_layout_id)
                    .map(|(_, n)| n.as_str())
                    .unwrap_or("Default");
                egui::ComboBox::from_id_salt(format!("prof_fallback_v2_{}", prof.id))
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
                    RichText::new(format!("•  {} display override(s)", prof.monitor_layouts.len()))
                        .size(12.0)
                        .color(p.text_muted),
                );
            });
        });
        ui.add_space(10.0);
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

pub fn render_shortcuts_tab(
    ui: &mut egui::Ui,
    cfg: &mut ZoneFlowConfig,
    st: &mut EditorUiState,
    p: Palette,
) -> bool {
    let mut dirty = false;

    page_header(
        ui,
        "Snapping & Keys",
        "Control how zones activate while dragging and customize keyboard workflows.",
        p,
    );

    // Card 1: Dragging & Zones
    card(p).show(ui, |ui| {
        control_row(
            ui,
            "Drag Activation Trigger",
            "Action required while dragging a window to reveal zone overlays.",
            p,
            |ui| {
                egui::ComboBox::from_id_salt("trigger_combo_v2")
                    .selected_text(cfg.behavior.activation_trigger.label())
                    .width(230.0)
                    .show_ui(ui, |ui| {
                        for trig in ActivationTrigger::ALL {
                            if ui
                                .selectable_value(
                                    &mut cfg.behavior.activation_trigger,
                                    trig,
                                    trig.label(),
                                )
                                .changed()
                            {
                                dirty = true;
                            }
                        }
                    });
            },
        );
        hairline(ui, p);

        if toggle_row(
            ui,
            "Zero-Gap Edge-to-Edge Mode",
            "Remove all spacing between snapped windows and screen edges across every layout.",
            &mut cfg.behavior.zero_gap_mode,
            p,
        ) {
            dirty = true;
        }
        hairline(ui, p);

        if toggle_row(
            ui,
            "Top-Edge Quick-Drop Bar",
            "Drag any window to the top center of a display to snap one-handed without Shift.",
            &mut cfg.behavior.enable_top_edge_quick_drop,
            p,
        ) {
            dirty = true;
        }
        hairline(ui, p);

        if toggle_row(
            ui,
            "Multi-Zone Spanning (Ctrl)",
            "Hold Ctrl while dragging across multiple zones to span a window across them.",
            &mut cfg.behavior.allow_multi_zone_ctrl,
            p,
        ) {
            dirty = true;
        }
        hairline(ui, p);

        if toggle_row(
            ui,
            "Span Across Shared Borders",
            "Hover near the boundary between two zones to automatically span both.",
            &mut cfg.behavior.allow_border_span,
            p,
        ) {
            dirty = true;
        }
        if cfg.behavior.allow_border_span {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Border sensitivity:")
                        .size(12.5)
                        .color(p.text_secondary),
                );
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

    ui.add_space(14.0);

    // Card 2: Smart Window Memory & Automation
    card(p).show(ui, |ui| {
        if toggle_row(
            ui,
            "Restore Original Size on Unsnap",
            "Dragging a window out of its zone restores the width and height it had before snapping.",
            &mut cfg.behavior.restore_original_size_on_unsnap,
            p,
        ) {
            dirty = true;
        }
        hairline(ui, p);

        if toggle_row(
            ui,
            "Restore Zones After Sleep / Replug",
            "Automatically put snapped windows back in their zones when displays reconnect.",
            &mut cfg.behavior.restore_zones_on_display_change,
            p,
        ) {
            dirty = true;
        }
        hairline(ui, p);

        if toggle_row(
            ui,
            "Auto-Switch Profiles on Monitor Change",
            "Switch to the matching workspace profile automatically when docking or undocking.",
            &mut cfg.behavior.auto_switch_profile_on_topology_change,
            p,
        ) {
            dirty = true;
        }
        hairline(ui, p);

        if toggle_row(
            ui,
            "Auto-Snap New Windows",
            "Apply matching Auto-Snap rules automatically when an app opens.",
            &mut cfg.behavior.enable_auto_snap_on_launch,
            p,
        ) {
            dirty = true;
        }
    });

    ui.add_space(14.0);

    // Card 3: Keyboard Shortcuts
    card(p).show(ui, |ui| {
        if toggle_row(
            ui,
            "Keyboard Shortcuts",
            "Snap, cycle, and span windows without touching the mouse.",
            &mut cfg.behavior.enable_keyboard_shortcuts,
            p,
        ) {
            dirty = true;
        }
        hairline(ui, p);

        let shortcuts: &[(&[&str], &str)] = &[
            (&["Win", "Shift", "~"], "Open ZoneFlow Editor"),
            (&["Win", "Alt", "Arrows"], "Move active window to adjacent zone"),
            (&["Win", "Alt", "1..9"], "Jump active window directly to Zone 1–9"),
            (&["Win", "Alt", "Shift", "Arrows"], "Expand window across adjacent zone"),
            (&["Win", "Alt", "A"], "Arrange open apps using Auto-Snap Rules"),
            (&["Win", "Alt", "R"], "Restore remembered windows to their zones"),
        ];

        egui::Grid::new("shortcuts_grid_v2")
            .num_columns(2)
            .spacing([28.0, 10.0])
            .show(ui, |ui| {
                for (keys, desc) in shortcuts {
                    keycaps(ui, keys, p);
                    ui.label(RichText::new(*desc).size(13.0).color(p.text_secondary));
                    ui.end_row();
                }
            });
    });

    ui.add_space(14.0);

    // Card 4: Excluded Apps
    card(p).show(ui, |ui| {
        ui.label(
            RichText::new("Excluded Apps")
                .size(14.5)
                .strong()
                .color(p.text_primary),
        );
        ui.label(
            RichText::new("ZoneFlow will ignore these apps when dragging or auto-snapping.")
                .size(12.0)
                .color(p.text_secondary),
        );
        ui.add_space(8.0);

        ui.horizontal(|ui| {
            ui.add(styled_text_edit(
                &mut st.new_excluded_app,
                "Process name (e.g. obs64.exe)",
                220.0,
            ));
            if secondary_button(ui, "+ Exclude", p).clicked()
                && !st.new_excluded_app.trim().is_empty()
            {
                cfg.behavior
                    .excluded_apps
                    .push(st.new_excluded_app.trim().to_ascii_lowercase());
                st.new_excluded_app.clear();
                dirty = true;
            }
        });
        ui.add_space(8.0);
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
    p: Palette,
) -> bool {
    let mut dirty = false;

    page_header(
        ui,
        "Appearance & System",
        "Tune overlay look, theme, startup behavior, and check for updates.",
        p,
    );

    // Card 1: Overlay Look + Live Preview
    card(p).show(ui, |ui| {
        ui.label(
            RichText::new("Overlay Style")
                .size(14.5)
                .strong()
                .color(p.text_primary),
        );
        ui.add_space(8.0);
        draw_overlay_live_preview(ui, &cfg.appearance, p);
        ui.add_space(12.0);

        control_row(
            ui,
            "Accent Color",
            "Highlight color used on active zones and UI accents.",
            p,
            |ui| {
                ui.allocate_ui_with_layout(
                    Vec2::new(316.0, 32.0),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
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
                            let (r, g, b) = parse_hex_rgb(hex).unwrap_or((6, 182, 212));
                            let selected = cfg.appearance.highlight_hex.eq_ignore_ascii_case(hex);
                            if color_swatch(ui, Color32::from_rgb(r, g, b), name, selected, p) {
                                cfg.appearance.highlight_hex = hex.to_string();
                                dirty = true;
                            }
                        }
                        if ui
                            .add(styled_text_edit(
                                &mut cfg.appearance.highlight_hex,
                                "#06B6D4",
                                80.0,
                            ))
                            .changed()
                        {
                            dirty = true;
                        }
                    },
                );
            },
        );
        hairline(ui, p);

        control_row(
            ui,
            "Active Zone Opacity",
            "Opacity of the highlighted zone under your cursor.",
            p,
            |ui| {
                ui.allocate_ui_with_layout(
                    Vec2::new(210.0, 32.0),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        if ui
                            .add(egui::Slider::new(
                                &mut cfg.appearance.active_opacity,
                                0.20..=0.85,
                            ))
                            .changed()
                        {
                            dirty = true;
                        }
                    },
                );
            },
        );
        hairline(ui, p);

        control_row(
            ui,
            "Inactive Zone Opacity",
            "Background translucency for non-hovered zones.",
            p,
            |ui| {
                ui.allocate_ui_with_layout(
                    Vec2::new(210.0, 32.0),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        if ui
                            .add(egui::Slider::new(
                                &mut cfg.appearance.inactive_opacity,
                                0.08..=0.60,
                            ))
                            .changed()
                        {
                            dirty = true;
                        }
                    },
                );
            },
        );
        hairline(ui, p);

        control_row(
            ui,
            "Corner Roundness",
            "Rounded corner radius on zone overlays.",
            p,
            |ui| {
                ui.allocate_ui_with_layout(
                    Vec2::new(210.0, 32.0),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        if ui
                            .add(
                                egui::Slider::new(
                                    &mut cfg.appearance.corner_radius,
                                    0.0..=24.0,
                                )
                                .suffix(" px"),
                            )
                            .changed()
                        {
                            dirty = true;
                        }
                    },
                );
            },
        );
        hairline(ui, p);

        if toggle_row(
            ui,
            "Show Zone Numbers",
            "Display bold zone numbers (1, 2, 3...) inside overlays.",
            &mut cfg.appearance.show_zone_numbers,
            p,
        ) {
            dirty = true;
        }
        hairline(ui, p);

        if toggle_row(
            ui,
            "Show Pixel Dimensions",
            "Display exact width × height below each zone number.",
            &mut cfg.appearance.show_zone_dimensions,
            p,
        ) {
            dirty = true;
        }
    });

    ui.add_space(14.0);

    // Card 2: App Theme & System
    let packaged = is_packaged_msix();
    card(p).show(ui, |ui| {
        control_row(
            ui,
            "Editor Theme",
            "Match Windows automatically or lock Dark / Light appearance.",
            p,
            |ui| {
                if segmented_control(
                    ui,
                    &mut cfg.behavior.theme,
                    &[
                        (ThemePreference::System, "System"),
                        (ThemePreference::Dark, "Dark"),
                        (ThemePreference::Light, "Light"),
                    ],
                    p,
                ) {
                    dirty = true;
                }
            },
        );
        hairline(ui, p);

        if toggle_row(
            ui,
            "Start with Windows",
            if packaged {
                "Launch ZoneFlow automatically at sign-in (managed via Windows StartupTask)."
            } else {
                "Launch ZoneFlow automatically in the system tray when you sign in."
            },
            &mut cfg.behavior.launch_at_startup,
            p,
        ) {
            match set_startup_enabled(cfg.behavior.launch_at_startup) {
                Ok(()) => dirty = true,
                Err(e) => {
                    cfg.behavior.launch_at_startup = crate::platform::startup::is_startup_enabled();
                    st.status_banner = e;
                }
            }
        }
        hairline(ui, p);

        if toggle_row(
            ui,
            "Pause Snapping",
            "Temporarily disable drag overlays and keyboard shortcuts without quitting.",
            &mut cfg.behavior.paused,
            p,
        ) {
            dirty = true;
        }
        hairline(ui, p);

        ui.horizontal(|ui| {
            if secondary_button(ui, "Copy Config JSON", p).clicked()
                && let Ok(json) = serde_json::to_string_pretty(cfg)
            {
                ui.ctx().copy_text(json);
                st.status_banner = "Copied config JSON to clipboard".into();
            }
            if secondary_button(ui, "Reset to Defaults", p).clicked() {
                *cfg = ZoneFlowConfig::default();
                st.status_banner = "Reset configuration to defaults".into();
                dirty = true;
            }
        });
    });

    ui.add_space(14.0);

    // Card 3: Updates
    card(p).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Updates")
                            .size(14.5)
                            .strong()
                            .color(p.text_primary),
                    );
                    pill_badge(ui, &format!("v{CURRENT_VERSION}"), p.text_secondary, p.bg_subtle);
                });
                let sub = if packaged {
                    "Updates are delivered automatically through the Microsoft Store.".to_string()
                } else {
                    format!(
                        "Verified HTTPS updates from {GITHUB_REPO} (SHA-256 checked, preserves all settings)."
                    )
                };
                ui.label(RichText::new(sub).size(12.0).color(p.text_secondary));
            });

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if !packaged {
                    let busy = matches!(
                        st.update_status,
                        UpdateUiStatus::Checking | UpdateUiStatus::Installing(_)
                    );
                    if secondary_button_enabled(ui, !busy, "Check for Updates", p).clicked() {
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

        match st.update_status.clone() {
            UpdateUiStatus::Idle | UpdateUiStatus::StoreManaged => {}
            UpdateUiStatus::Checking => {
                ui.add_space(8.0);
                ui.label(RichText::new("Checking GitHub Releases...").color(p.text_secondary));
            }
            UpdateUiStatus::UpToDate => {
                ui.add_space(8.0);
                ui.label(
                    RichText::new(format!("You're up to date (v{CURRENT_VERSION})."))
                        .color(p.success)
                        .strong(),
                );
            }
            UpdateUiStatus::Available(info) => {
                ui.add_space(10.0);
                ui.label(
                    RichText::new(format!("New version available: v{}", info.version))
                        .color(p.accent_text)
                        .strong(),
                );
                if !info.notes.trim().is_empty() {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(truncate(info.notes.trim(), 220))
                            .size(12.0)
                            .color(p.text_secondary),
                    );
                }
                ui.add_space(8.0);
                if primary_button(
                    ui,
                    &format!("Download & Install v{} (Keeps All Settings)", info.version),
                    p,
                )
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
                ui.add_space(8.0);
                ui.label(
                    RichText::new(format!("Downloading & verifying v{ver} (SHA-256)..."))
                        .color(p.text_secondary),
                );
            }
            UpdateUiStatus::Done(msg) => {
                ui.add_space(8.0);
                ui.label(RichText::new(msg).color(p.success).strong());
            }
            UpdateUiStatus::Error(err) => {
                ui.add_space(8.0);
                ui.label(RichText::new(err).size(12.5).color(p.warning));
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
