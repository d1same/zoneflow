mod canvas_widget;
mod views;

use std::io::Cursor;
use std::path::PathBuf;

use egui::{Color32, ColorImage, CornerRadius, Frame, RichText, Stroke, TextureHandle, Vec2, Visuals};

use crate::editor::views::{
    EditorTab, EditorUiState, accent_color, accent_text_color, render_activation_tab,
    render_appearance_tab, render_layouts_tab, render_profiles_tab, render_rules_tab,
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
use crate::platform::startup::{is_packaged_msix, is_unpacked_startup_enabled};
use crate::platform::updater::CURRENT_VERSION;
use crate::platform::window_ops::list_eligible_windows;

const BRAND_LOGO_PNG: &[u8] = include_bytes!("../../assets/zoneflow-64.png");

pub fn run_editor() -> Result<(), String> {
    // Enforce single Editor window: if already open, focus it cleanly instead of spawning duplicates
    let _editor_lock = match SingleInstanceGuard::try_acquire_editor()? {
        Some(g) => g,
        None => {
            focus_existing_editor_window();
            return Ok(());
        }
    };

    let config_path = default_config_path();
    let mut config = load_config(&config_path);
    if !is_packaged_msix() {
        config.behavior.launch_at_startup = is_unpacked_startup_enabled();
    }
    let monitors = enumerate_monitors();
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
            .with_inner_size([1080.0, 760.0])
            .with_min_inner_size([840.0, 560.0]),
        ..Default::default()
    };

    eframe::run_native(
        "ZoneFlow",
        options,
        Box::new(move |cc| {
            let color_img =
                ColorImage::from_rgba_unmultiplied([logo_w as usize, logo_h as usize], &logo_rgba);
            let logo_tex = cc.egui_ctx.load_texture(
                "zoneflow_brand_logo",
                color_img,
                egui::TextureOptions::LINEAR,
            );
            let app = ZoneFlowEditorApp::new(
                config_path,
                config,
                monitors,
                running_windows,
                logo_tex,
            );
            apply_theme(&cc.egui_ctx, &app.config);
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
        Self {
            config_path,
            config,
            monitors,
            ui_state,
            logo_texture,
            last_dark,
        }
    }

    fn persist_and_notify(&mut self) {
        match save_config(&self.config_path, &self.config) {
            Ok(()) => {
                let synced = signal_named_event(EVENT_CONFIG_RELOAD);
                self.ui_state.status_banner = if synced {
                    "Saved & live-synced with ZoneFlow engine".into()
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
        self.ui_state.poll_update_worker();

        let dark = resolve_dark(&self.config);
        if dark != self.last_dark {
            apply_theme(ctx, &self.config);
            self.last_dark = dark;
        }

        let accent = accent_color(&self.config);
        let sidebar_bg = if dark {
            Color32::from_rgb(13, 18, 28)
        } else {
            Color32::from_rgb(238, 242, 249)
        };
        let panel_bg = if dark {
            Color32::from_rgb(16, 22, 34)
        } else {
            Color32::from_rgb(245, 247, 251)
        };

        egui::SidePanel::left("zoneflow_sidebar")
            .exact_width(214.0)
            .resizable(false)
            .frame(Frame::NONE.fill(sidebar_bg).inner_margin(14.0))
            .show(ctx, |ui| {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.add(
                        egui::Image::new(&self.logo_texture)
                            .fit_to_exact_size(Vec2::splat(30.0)),
                    );
                    ui.vertical(|ui| {
                        ui.label(RichText::new("ZoneFlow").strong().size(17.0));
                        ui.label(
                            RichText::new(format!("v{CURRENT_VERSION} • Ultra-Light"))
                                .small()
                                .weak(),
                        );
                    });
                });

                ui.add_space(18.0);

                for tab in EditorTab::ALL {
                    let active = self.ui_state.active_tab == tab;
                    let fill = if active {
                        accent.gamma_multiply(if dark { 0.22 } else { 0.16 })
                    } else {
                        Color32::TRANSPARENT
                    };
                    let text_color = if active {
                        accent_text_color(&self.config, dark)
                    } else if dark {
                        Color32::from_rgb(206, 216, 232)
                    } else {
                        Color32::from_rgb(40, 52, 72)
                    };
                    let btn = egui::Button::new(RichText::new(tab.label()).color(text_color).size(13.5))
                        .fill(fill)
                        .stroke(if active {
                            Stroke::new(1.0_f32, accent.gamma_multiply(0.55))
                        } else {
                            Stroke::NONE
                        })
                        .corner_radius(CornerRadius::same(8))
                        .min_size(Vec2::new(186.0, 34.0));
                    if ui.add(btn).clicked() {
                        self.ui_state.active_tab = tab;
                        if tab == EditorTab::Rules {
                            self.ui_state.running_windows =
                                list_eligible_windows(&self.config.behavior.excluded_apps);
                        }
                    }
                    ui.add_space(4.0);
                }

                ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                    ui.add_space(4.0);
                    ui.label(RichText::new(&self.ui_state.status_banner).small().weak());
                    ui.add_space(6.0);
                    if ui
                        .add(
                            egui::Button::new("Refresh Monitors")
                                .min_size(Vec2::new(186.0, 28.0)),
                        )
                        .clicked()
                    {
                        self.monitors = enumerate_monitors();
                        self.ui_state.status_banner =
                            format!("Detected {} monitor(s)", self.monitors.len());
                    }
                });
            });

        egui::CentralPanel::default()
            .frame(Frame::NONE.fill(panel_bg).inner_margin(18.0))
            .show(ctx, |ui| {
                let mut dirty = false;
                egui::ScrollArea::vertical().show(ui, |ui| {
                    dirty = match self.ui_state.active_tab {
                        EditorTab::Layouts => render_layouts_tab(
                            ui,
                            &mut self.config,
                            &self.monitors,
                            &mut self.ui_state,
                            dark,
                        ),
                        EditorTab::Profiles => render_profiles_tab(
                            ui,
                            &mut self.config,
                            &self.monitors,
                            &mut self.ui_state,
                            dark,
                        ),
                        EditorTab::Rules => render_rules_tab(
                            ui,
                            &mut self.config,
                            &self.monitors,
                            &mut self.ui_state,
                            dark,
                        ),
                        EditorTab::Activation => {
                            render_activation_tab(ui, &mut self.config, &mut self.ui_state, dark)
                        }
                        EditorTab::Appearance => {
                            render_appearance_tab(ui, &mut self.config, &mut self.ui_state, dark)
                        }
                    };
                });

                if dirty {
                    apply_theme(ctx, &self.config);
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

fn apply_theme(ctx: &egui::Context, cfg: &ZoneFlowConfig) {
    let dark = resolve_dark(cfg);
    let accent = accent_color(cfg);
    let mut visuals = if dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };

    visuals.selection.bg_fill = accent.gamma_multiply(0.35);
    visuals.selection.stroke = Stroke::new(1.5_f32, accent);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, accent.gamma_multiply(0.8));
    visuals.widgets.active.bg_stroke = Stroke::new(1.5_f32, accent);

    if dark {
        visuals.panel_fill = Color32::from_rgb(16, 22, 34);
        visuals.window_fill = Color32::from_rgb(21, 28, 43);
        visuals.extreme_bg_color = Color32::from_rgb(12, 16, 26);
        visuals.widgets.inactive.bg_fill = Color32::from_rgb(30, 40, 60);
        visuals.widgets.hovered.bg_fill = Color32::from_rgb(38, 51, 76);
    } else {
        visuals.panel_fill = Color32::from_rgb(245, 247, 251);
        visuals.window_fill = Color32::from_rgb(255, 255, 255);
        visuals.extreme_bg_color = Color32::from_rgb(236, 240, 248);
        visuals.widgets.inactive.bg_fill = Color32::from_rgb(233, 238, 247);
        visuals.widgets.hovered.bg_fill = Color32::from_rgb(220, 229, 244);
    }

    ctx.set_visuals(visuals);
}

/// Decodes the embedded official 64×64 ZoneFlow PNG logo into RGBA bytes.
fn decode_brand_logo() -> (Vec<u8>, u32, u32) {
    let mut decoder = png::Decoder::new(Cursor::new(BRAND_LOGO_PNG));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::ALPHA);
    if let Ok(mut reader) = decoder.read_info()
        && let Some(buf_size) = reader.output_buffer_size() {
            let mut buf = vec![0u8; buf_size];
            if let Ok(info) = reader.next_frame(&mut buf) {
                let bytes = &buf[..info.buffer_size()];
                let rgba = match info.color_type {
                    png::ColorType::Rgba => bytes.to_vec(),
                    png::ColorType::Rgb => bytes
                        .as_chunks::<3>().0.iter()
                        .flat_map(|c| [c[0], c[1], c[2], 255])
                        .collect(),
                    _ => Vec::new(),
                };
                if rgba.len() == (info.width * info.height * 4) as usize {
                    return (rgba, info.width, info.height);
                }
            }
        }
    // Safe fallback if PNG ever fails to decode
    ([6, 182, 212, 255].repeat(32 * 32), 32, 32)
}
