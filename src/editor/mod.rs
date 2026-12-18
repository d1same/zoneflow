mod canvas_widget;
mod on_screen;
mod theme;
mod views;

pub use on_screen::run_on_screen_editor;

use std::io::Cursor;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

use egui::{ColorImage, CornerRadius, Frame, RichText, Stroke, TextureHandle, Vec2};

use crate::editor::theme::{
    Palette, apply_fluent_style, configure_fonts, secondary_button_full_width, sidebar_nav_item,
};
use crate::editor::views::{
    EditorTab, EditorUiState, render_appearance_tab, render_auto_snap_tab, render_layouts_tab,
    render_shortcuts_tab,
};
use crate::model::config::{
    ThemePreference, ZoneFlowConfig, default_config_path, load_config, save_config,
};
use crate::model::geometry::MonitorInfo;
use crate::platform::dpi::is_system_dark_mode;
use crate::platform::ipc::{
    EVENT_CONFIG_RELOAD, SingleInstanceGuard, focus_existing_editor_window, signal_named_event,
};
use crate::platform::monitors::enumerate_monitors;
use crate::platform::startup::is_startup_enabled;
use crate::platform::updater::CURRENT_VERSION;
use crate::platform::window_ops::list_eligible_windows;

const BRAND_LOGO_PNG: &[u8] = include_bytes!("../../assets/zoneflow-64.png");

pub fn run_editor() -> Result<(), String> {
    let _editor_lock = match SingleInstanceGuard::try_acquire_editor()? {
        Some(g) => g,
        None => {
            focus_existing_editor_window();
            return Ok(());
        }
    };

    let config_path = default_config_path();
    let mut config = load_config(&config_path);
    config.behavior.launch_at_startup = is_startup_enabled();
    let mut monitors = enumerate_monitors();
    if !crate::platform::startup::is_packaged_msix()
        && std::env::var("ZONEFLOW_DEMO_3MON").ok().as_deref() == Some("1")
    {
        use crate::model::geometry::RectI;
        monitors = vec![
            MonitorInfo {
                id: "DEMO_1".into(),
                friendly_name: "Landscape Display (2560×1440 @ 100%) • Primary".into(),
                bounds: RectI::new(0, 0, 2560, 1440),
                work_area: RectI::new(0, 0, 2560, 1400),
                dpi: 96,
                is_primary: true,
            },
            MonitorInfo {
                id: "DEMO_2".into(),
                friendly_name: "Landscape Display (2560×1440 @ 100%)".into(),
                bounds: RectI::new(2560, 0, 5120, 1440),
                work_area: RectI::new(2560, 0, 5120, 1400),
                dpi: 96,
                is_primary: false,
            },
            MonitorInfo {
                id: "DEMO_3".into(),
                friendly_name: "Portrait Display (1440×2560 @ 100%)".into(),
                bounds: RectI::new(5120, -480, 6560, 2080),
                work_area: RectI::new(5120, -480, 6560, 2040),
                dpi: 96,
                is_primary: false,
            },
        ];
    }
    let running_windows = list_eligible_windows(&config.behavior.excluded_apps);

    let (logo_rgba, logo_w, logo_h) = decode_brand_logo();
    let window_icon = egui::IconData {
        rgba: logo_rgba.clone(),
        width: logo_w,
        height: logo_h,
    };

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("ZoneFlow — Layout Editor & Settings")
            .with_icon(window_icon)
            .with_inner_size([1080.0, 780.0])
            .with_min_inner_size([860.0, 580.0]),
        ..Default::default()
    };

    eframe::run_native(
        "ZoneFlow",
        options,
        Box::new(move |cc| {
            configure_fonts(&cc.egui_ctx);
            let color_img =
                ColorImage::from_rgba_unmultiplied([logo_w as usize, logo_h as usize], &logo_rgba);
            let logo_tex = cc.egui_ctx.load_texture(
                "zoneflow_brand_logo",
                color_img,
                egui::TextureOptions::LINEAR,
            );
            let mut app = ZoneFlowEditorApp::new(
                config_path,
                config,
                monitors,
                running_windows,
                logo_tex,
            );
            if !crate::platform::startup::is_packaged_msix()
                && let Ok(tab_arg) = std::env::var("ZONEFLOW_QA_TAB")
            {
                app.ui_state.active_tab = match tab_arg.to_ascii_lowercase().as_str() {
                    "autosnap" => EditorTab::AutoSnap,
                    "shortcuts" => EditorTab::Shortcuts,
                    "appearance" => EditorTab::Appearance,
                    _ => EditorTab::Layouts,
                };
            }
            let palette = Palette::from_config(&app.config, resolve_dark(&app.config));
            apply_fluent_style(&cc.egui_ctx, palette);
            Ok(Box::new(app))
        }),
    )
    .map_err(|e| format!("Failed to launch editor UI: {e}"))
}

struct ZoneFlowEditorApp {
    config_path: PathBuf,
    config: ZoneFlowConfig,
    monitors: Vec<MonitorInfo>,
    ui_state: EditorUiState,
    logo_texture: TextureHandle,
    last_dark: bool,
    last_accent_hex: String,
    last_config_mtime: Option<SystemTime>,
    last_mtime_poll: Instant,
}

impl ZoneFlowEditorApp {
    fn new(
        config_path: PathBuf,
        config: ZoneFlowConfig,
        monitors: Vec<MonitorInfo>,
        running_windows: Vec<crate::model::rules::WindowIdentity>,
        logo_texture: TextureHandle,
    ) -> Self {
        let ui_state = EditorUiState::new(&config, &monitors, running_windows);
        let last_dark = resolve_dark(&config);
        let last_accent_hex = config.appearance.highlight_hex.clone();
        let last_config_mtime = std::fs::metadata(&config_path)
            .and_then(|m| m.modified())
            .ok();
        Self {
            config_path,
            config,
            monitors,
            ui_state,
            logo_texture,
            last_dark,
            last_accent_hex,
            last_config_mtime,
            last_mtime_poll: Instant::now(),
        }
    }

    fn poll_external_config_updates(&mut self) {
        if self.last_mtime_poll.elapsed() < Duration::from_millis(500) {
            return;
        }
        self.last_mtime_poll = Instant::now();
        let mtime = std::fs::metadata(&self.config_path)
            .and_then(|m| m.modified())
            .ok();
        if mtime.is_some() && mtime != self.last_config_mtime {
            self.last_config_mtime = mtime;
            self.config = load_config(&self.config_path);
            if let Some(mon) = self.monitors.get(self.ui_state.selected_monitor_idx) {
                self.ui_state.editing_layout_id = self.config.layout_for_monitor(&mon.id).id.clone();
            }
            self.ui_state.status_banner = "Updated from on-screen editor".into();
        }
    }

    fn persist_and_notify(&mut self) {
        match save_config(&self.config_path, &self.config) {
            Ok(()) => {
                self.last_config_mtime = std::fs::metadata(&self.config_path)
                    .and_then(|m| m.modified())
                    .ok();
                let synced = signal_named_event(EVENT_CONFIG_RELOAD);
                self.ui_state.status_banner = if synced {
                    "Saved & synced live".into()
                } else {
                    "Saved to disk".into()
                };
            }
            Err(e) => {
                self.ui_state.status_banner = format!("Save error: {e}");
            }
        }
    }
}

impl eframe::App for ZoneFlowEditorApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_external_config_updates();
        self.ui_state.poll_update_worker();
        if self.ui_state.close_requested_for_update {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        // Keep light periodic repaint so saving from the on-screen editor refreshes the main window promptly
        ctx.request_repaint_after(Duration::from_millis(600));

        let dark = resolve_dark(&self.config);
        let palette = Palette::from_config(&self.config, dark);
        if dark != self.last_dark || self.config.appearance.highlight_hex != self.last_accent_hex {
            apply_fluent_style(ctx, palette);
            self.last_dark = dark;
            self.last_accent_hex = self.config.appearance.highlight_hex.clone();
        }

        // Clean airy navigation sidebar
        egui::SidePanel::left("zoneflow_sidebar_v2")
            .exact_width(226.0)
            .resizable(false)
            .frame(
                Frame::NONE
                    .fill(palette.bg_sidebar)
                    .stroke(Stroke::new(1.0_f32, palette.divider))
                    .inner_margin(egui::Margin::same(16)),
            )
            .show(ctx, |ui| {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.add(
                        egui::Image::new(&self.logo_texture)
                            .fit_to_exact_size(Vec2::splat(32.0)),
                    );
                    ui.add_space(4.0);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.label(
                            RichText::new("ZoneFlow")
                                .size(17.5)
                                .strong()
                                .color(palette.text_primary),
                        );
                        ui.label(
                            RichText::new(format!("v{CURRENT_VERSION}"))
                                .size(11.5)
                                .color(palette.text_muted),
                        );
                    });
                });

                ui.add_space(22.0);

                ui.spacing_mut().item_spacing.y = 5.0;
                for tab in EditorTab::ALL {
                    let active = self.ui_state.active_tab == tab;
                    if sidebar_nav_item(ui, tab.icon(), tab.label(), active, palette).clicked() {
                        self.ui_state.active_tab = tab;
                        if tab == EditorTab::AutoSnap {
                            self.ui_state.running_windows =
                                list_eligible_windows(&self.config.behavior.excluded_apps);
                        }
                    }
                }

                // Bottom engine status pill + Refresh Displays button
                ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                    ui.add_space(2.0);
                    if secondary_button_full_width(ui, "Refresh Displays", palette).clicked() {
                        self.monitors = enumerate_monitors();
                        self.ui_state.status_banner =
                            format!("Detected {} display(s)", self.monitors.len());
                    }

                    ui.add_space(8.0);

                    // Clean compact status card pinned neatly above Refresh Displays
                    Frame::NONE
                        .fill(palette.bg_card)
                        .stroke(Stroke::new(1.0_f32, palette.border))
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(egui::Margin::symmetric(12, 10))
                        .show(ui, |ui| {
                            let w = ui.available_width();
                            ui.allocate_ui_with_layout(
                                Vec2::new(w, 36.0),
                                egui::Layout::top_down(egui::Align::LEFT),
                                |ui| {
                                    ui.spacing_mut().item_spacing.y = 3.0;
                                    ui.horizontal(|ui| {
                                        let (dot_r, _) = ui.allocate_exact_size(
                                            Vec2::splat(8.0),
                                            egui::Sense::hover(),
                                        );
                                        let dot_col = if self.config.behavior.paused {
                                            palette.warning
                                        } else {
                                            palette.success
                                        };
                                        ui.painter().circle_filled(dot_r.center(), 4.0, dot_col);
                                        let state_txt = if self.config.behavior.paused {
                                            "Snapping Paused"
                                        } else {
                                            "Engine Active"
                                        };
                                        ui.label(
                                            RichText::new(state_txt)
                                                .size(12.5)
                                                .strong()
                                                .color(palette.text_primary),
                                        );
                                    });
                                    ui.label(
                                        RichText::new(&self.ui_state.status_banner)
                                            .size(11.0)
                                            .color(palette.text_muted),
                                    );
                                },
                            );
                        });
                });
            });

        // Spacious main content area
        egui::CentralPanel::default()
            .frame(
                Frame::NONE
                    .fill(palette.bg_canvas)
                    .inner_margin(egui::Margin::symmetric(26, 22)),
            )
            .show(ctx, |ui| {
                let mut dirty = false;
                egui::ScrollArea::vertical().show(ui, |ui| {
                    dirty = match self.ui_state.active_tab {
                        EditorTab::Layouts => render_layouts_tab(
                            ui,
                            &mut self.config,
                            &self.monitors,
                            &mut self.ui_state,
                            palette,
                        ),
                        EditorTab::AutoSnap => render_auto_snap_tab(
                            ui,
                            &mut self.config,
                            &self.monitors,
                            &mut self.ui_state,
                            palette,
                        ),
                        EditorTab::Shortcuts => {
                            render_shortcuts_tab(ui, &mut self.config, &mut self.ui_state, palette)
                        }
                        EditorTab::Appearance => {
                            render_appearance_tab(ui, &mut self.config, &mut self.ui_state, palette)
                        }
                    };
                });

                if dirty {
                    let fresh_p = Palette::from_config(&self.config, resolve_dark(&self.config));
                    apply_fluent_style(ctx, fresh_p);
                    self.persist_and_notify();
                }
            });
    }
}

fn resolve_dark(cfg: &ZoneFlowConfig) -> bool {
    match cfg.behavior.theme {
        ThemePreference::System => is_system_dark_mode(),
        ThemePreference::Dark => true,
        ThemePreference::Light => false,
    }
}

pub(crate) fn decode_brand_logo() -> (Vec<u8>, u32, u32) {
    let mut decoder = png::Decoder::new(Cursor::new(BRAND_LOGO_PNG));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::ALPHA);
    if let Ok(mut reader) = decoder.read_info()
        && let Some(buf_size) = reader.output_buffer_size()
    {
        let mut buf = vec![0u8; buf_size];
        if let Ok(info) = reader.next_frame(&mut buf) {
            let bytes = &buf[..info.buffer_size()];
            let rgba = match info.color_type {
                png::ColorType::Rgba => bytes.to_vec(),
                png::ColorType::Rgb => bytes
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .flat_map(|c| [c[0], c[1], c[2], 255])
                    .collect(),
                _ => Vec::new(),
            };
            if rgba.len() == (info.width * info.height * 4) as usize {
                return (rgba, info.width, info.height);
            }
        }
    }
    ([6, 182, 212, 255].repeat(32 * 32), 32, 32)
}
