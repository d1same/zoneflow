use std::collections::HashMap;
use std::fs;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use windows::Win32::Storage::FileSystem::{
    MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
};
use windows::core::PCWSTR;

use crate::model::layout::{ZoneLayout, builtin_layouts};
use crate::platform::startup::is_packaged_msix;

/// Hard security limits against malformed or adversarial config files.
pub const MAX_CONFIG_BYTES: u64 = 2 * 1024 * 1024; // 2 MB
pub const MAX_LAYOUTS: usize = 128;
pub const MAX_PROFILES: usize = 64;
pub const MAX_RULES: usize = 256;
pub const MAX_EXCLUDED_APPS: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ActivationTrigger {
    Shift,
    Ctrl,
    Alt,
    RightClickWhileDragging,
    MiddleClickWhileDragging,
    AlwaysWhileDragging,
}

impl ActivationTrigger {
    pub fn label(self) -> &'static str {
        match self {
            Self::Shift => "Hold Shift while dragging",
            Self::Ctrl => "Hold Ctrl while dragging",
            Self::Alt => "Hold Alt while dragging",
            Self::RightClickWhileDragging => "Right-Click while dragging",
            Self::MiddleClickWhileDragging => "Middle-Click while dragging",
            Self::AlwaysWhileDragging => "Always show zones on drag",
        }
    }

    pub const ALL: [Self; 6] = [
        Self::Shift,
        Self::Ctrl,
        Self::Alt,
        Self::RightClickWhileDragging,
        Self::MiddleClickWhileDragging,
        Self::AlwaysWhileDragging,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThemePreference {
    System,
    Dark,
    Light,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OverlayAppearance {
    pub highlight_hex: String,
    pub inactive_opacity: f32,
    pub active_opacity: f32,
    pub corner_radius: f32,
    pub show_zone_numbers: bool,
    pub show_zone_dimensions: bool,
}

impl Default for OverlayAppearance {
    fn default() -> Self {
        Self {
            highlight_hex: "#06B6D4".into(),
            inactive_opacity: 0.24,
            active_opacity: 0.48,
            corner_radius: 12.0,
            show_zone_numbers: true,
            show_zone_dimensions: true,
        }
    }
}

impl OverlayAppearance {
    pub fn sanitize(&mut self) {
        if parse_hex_rgb(&self.highlight_hex).is_none() {
            self.highlight_hex = "#06B6D4".into();
        }
        self.inactive_opacity = if self.inactive_opacity.is_finite() {
            self.inactive_opacity.clamp(0.05, 0.70)
        } else {
            0.24
        };
        self.active_opacity = if self.active_opacity.is_finite() {
            self.active_opacity.clamp(0.15, 0.85)
        } else {
            0.48
        };
        self.corner_radius = if self.corner_radius.is_finite() {
            self.corner_radius.clamp(0.0, 32.0)
        } else {
            12.0
        };
    }

    pub fn highlight_rgb(&self) -> (u8, u8, u8) {
        parse_hex_rgb(&self.highlight_hex).unwrap_or((6, 182, 212))
    }
}

pub fn parse_hex_rgb(hex: &str) -> Option<(u8, u8, u8)> {
    let clean = hex.trim().trim_start_matches('#');
    if clean.len() != 6 || !clean.is_ascii() {
        return None;
    }
    let r = u8::from_str_radix(&clean[0..2], 16).ok()?;
    let g = u8::from_str_radix(&clean[2..4], 16).ok()?;
    let b = u8::from_str_radix(&clean[4..6], 16).ok()?;
    Some((r, g, b))
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkspaceProfile {
    pub id: String,
    pub name: String,
    pub bound_topology: Option<String>,
    pub monitor_layouts: HashMap<String, String>,
    pub default_layout_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AutoSnapRule {
    pub id: String,
    pub enabled: bool,
    pub process_name: String,
    pub title_contains: String,
    pub monitor_id: String,
    pub zone_indices: Vec<usize>,
    pub auto_on_launch: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BehaviorSettings {
    pub activation_trigger: ActivationTrigger,
    pub allow_multi_zone_ctrl: bool,
    pub allow_border_span: bool,
    pub border_span_sensitivity_px: i32,
    pub enable_top_edge_quick_drop: bool,
    /// Global edge-to-edge zero-gap override (0 px between all apps/zones & screen edges).
    #[serde(default)]
    pub zero_gap_mode: bool,
    pub restore_original_size_on_unsnap: bool,
    pub restore_zones_on_display_change: bool,
    pub enable_keyboard_shortcuts: bool,
    pub enable_auto_snap_on_launch: bool,
    pub auto_switch_profile_on_topology_change: bool,
    pub launch_at_startup: bool,
    pub paused: bool,
    pub theme: ThemePreference,
    pub excluded_apps: Vec<String>,
}

impl Default for BehaviorSettings {
    fn default() -> Self {
        Self {
            activation_trigger: ActivationTrigger::Shift,
            allow_multi_zone_ctrl: true,
            allow_border_span: true,
            border_span_sensitivity_px: 22,
            enable_top_edge_quick_drop: true,
            zero_gap_mode: false,
            restore_original_size_on_unsnap: true,
            restore_zones_on_display_change: true,
            enable_keyboard_shortcuts: true,
            enable_auto_snap_on_launch: true,
            auto_switch_profile_on_topology_change: true,
            launch_at_startup: false,
            paused: false,
            theme: ThemePreference::System,
            excluded_apps: vec![
                "searchhost.exe".into(),
                "startmenuexperiencehost.exe".into(),
                "shellexperiencehost.exe".into(),
                "lockapp.exe".into(),
                "snippingtool.exe".into(),
                "zoneflow.exe".into(),
            ],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ZoneFlowConfig {
    pub version: u32,
    pub active_profile_id: String,
    pub layouts: Vec<ZoneLayout>,
    pub profiles: Vec<WorkspaceProfile>,
    pub auto_snap_rules: Vec<AutoSnapRule>,
    pub appearance: OverlayAppearance,
    pub behavior: BehaviorSettings,
}

impl Default for ZoneFlowConfig {
    fn default() -> Self {
        let layouts = builtin_layouts();
        let default_profile = WorkspaceProfile {
            id: "profile-default".into(),
            name: "Default".into(),
            bound_topology: None,
            monitor_layouts: HashMap::new(),
            default_layout_id: "builtin-coding-ide".into(),
        };
        let focus_profile = WorkspaceProfile {
            id: "profile-focus".into(),
            name: "Focus".into(),
            bound_topology: None,
            monitor_layouts: HashMap::new(),
            default_layout_id: "builtin-focus-canvas".into(),
        };
        Self {
            version: 1,
            active_profile_id: default_profile.id.clone(),
            layouts,
            profiles: vec![default_profile, focus_profile],
            auto_snap_rules: Vec::new(),
            appearance: OverlayAppearance::default(),
            behavior: BehaviorSettings::default(),
        }
    }
}

impl ZoneFlowConfig {
    pub fn active_profile(&self) -> Option<&WorkspaceProfile> {
        self.profiles
            .iter()
            .find(|p| p.id == self.active_profile_id)
            .or_else(|| self.profiles.first())
    }

    pub fn active_profile_mut(&mut self) -> Option<&mut WorkspaceProfile> {
        let active_id = self.active_profile_id.clone();
        if let Some(idx) = self.profiles.iter().position(|p| p.id == active_id) {
            return self.profiles.get_mut(idx);
        }
        self.profiles.first_mut()
    }

    pub fn layout_for_monitor(&self, monitor_id: &str) -> &ZoneLayout {
        let layout_id = self
            .active_profile()
            .and_then(|p| {
                p.monitor_layouts
                    .get(monitor_id)
                    .map(String::as_str)
                    .or(Some(p.default_layout_id.as_str()))
            })
            .unwrap_or("builtin-coding-ide");

        self.layouts
            .iter()
            .find(|l| l.id == layout_id)
            .or_else(|| self.layouts.first())
            .expect("ZoneFlowConfig always has at least one layout")
    }

    pub fn set_monitor_layout(&mut self, monitor_id: &str, layout_id: &str) {
        if let Some(profile) = self.active_profile_mut() {
            profile
                .monitor_layouts
                .insert(monitor_id.to_string(), layout_id.to_string());
        }
    }

    pub fn auto_switch_profile_for_topology(&mut self, topology_sig: &str) -> bool {
        if !self.behavior.auto_switch_profile_on_topology_change || topology_sig.is_empty() {
            return false;
        }
        if let Some(matched) = self
            .profiles
            .iter()
            .find(|p| p.bound_topology.as_deref() == Some(topology_sig))
            && matched.id != self.active_profile_id {
                self.active_profile_id = matched.id.clone();
                return true;
            }
        false
    }

    /// Enforces all structural invariants, cardinality caps, and finite float bounds.
    pub fn sanitize(&mut self) {
        self.layouts.truncate(MAX_LAYOUTS);
        if self.layouts.is_empty() {
            self.layouts = builtin_layouts();
        }
        for layout in &mut self.layouts {
            layout.sanitize();
        }

        self.profiles.truncate(MAX_PROFILES);
        if self.profiles.is_empty() {
            self.profiles = Self::default().profiles;
        }
        if !self.profiles.iter().any(|p| p.id == self.active_profile_id) {
            self.active_profile_id = self.profiles[0].id.clone();
        }
        let fallback_id = self.layouts[0].id.clone();
        let layout_ids: Vec<String> = self.layouts.iter().map(|l| l.id.clone()).collect();
        for profile in &mut self.profiles {
            if !layout_ids.contains(&profile.default_layout_id) {
                profile.default_layout_id = fallback_id.clone();
            }
            profile
                .monitor_layouts
                .retain(|_, lid| layout_ids.contains(lid));
        }

        self.auto_snap_rules.truncate(MAX_RULES);
        for rule in &mut self.auto_snap_rules {
            rule.zone_indices.truncate(64);
        }

        self.behavior.excluded_apps.truncate(MAX_EXCLUDED_APPS);
        self.behavior.border_span_sensitivity_px =
            self.behavior.border_span_sensitivity_px.clamp(0, 64);
        self.appearance.sanitize();
    }
}

/// Returns `%LOCALAPPDATA%\ZoneFlow\config.json`.
/// `ZONEFLOW_CONFIG_PATH` override is only honored in non-packaged builds for isolated testing.
pub fn default_config_path() -> PathBuf {
    if !is_packaged_msix()
        && let Ok(custom) = std::env::var("ZONEFLOW_CONFIG_PATH") {
            let trimmed = custom.trim();
            if !trimmed.is_empty() {
                return PathBuf::from(trimmed);
            }
        }
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("ZoneFlow").join("config.json")
}

/// Loads config with symlink rejection and strict max-size cap to prevent DoS/memory exhaustion.
pub fn load_config(path: &Path) -> ZoneFlowConfig {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return ZoneFlowConfig::default();
    };
    if meta.file_type().is_symlink() || !meta.is_file() || meta.len() > MAX_CONFIG_BYTES {
        return ZoneFlowConfig::default();
    }
    match fs::read_to_string(path) {
        Ok(text) => match serde_json::from_str::<ZoneFlowConfig>(&text) {
            Ok(mut cfg) => {
                cfg.sanitize();
                cfg
            }
            Err(_) => ZoneFlowConfig::default(),
        },
        Err(_) => ZoneFlowConfig::default(),
    }
}

/// Atomically writes configuration using `MoveFileExW(MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH)`,
/// refusing symlink targets so the daemon never reads partial JSON or follows untrusted links.
pub fn save_config(path: &Path, cfg: &ZoneFlowConfig) -> Result<(), String> {
    if let Ok(meta) = fs::symlink_metadata(path)
        && meta.file_type().is_symlink() {
            return Err("Refusing to write config through a symlink".into());
        }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("create config dir failed: {e}"))?;
    }

    let mut clean = cfg.clone();
    clean.sanitize();
    let json = serde_json::to_string_pretty(&clean)
        .map_err(|e| format!("serialize config failed: {e}"))?;

    let tmp_name = format!(
        "{}.{}.tmp",
        path.file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("config.json"),
        std::process::id()
    );
    let tmp = path.with_file_name(tmp_name);
    if let Ok(meta) = fs::symlink_metadata(&tmp)
        && meta.file_type().is_symlink() {
            return Err("Refusing to write temp config through a symlink".into());
        }

    fs::write(&tmp, json).map_err(|e| format!("write tmp config failed: {e}"))?;

    let src_w: Vec<u16> = tmp.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let dst_w: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let moved = unsafe {
        MoveFileExW(
            PCWSTR(src_w.as_ptr()),
            PCWSTR(dst_w.as_ptr()),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    if let Err(e) = moved {
        let _ = fs::remove_file(&tmp);
        return Err(format!("atomic MoveFileExW failed: {e}"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_roundtrip_and_topology_switch() {
        let mut cfg = ZoneFlowConfig::default();
        cfg.behavior.zero_gap_mode = true;
        cfg.profiles[1].bound_topology = Some("MON_A|MON_B".into());
        assert!(cfg.auto_switch_profile_for_topology("MON_A|MON_B"));
        assert_eq!(cfg.active_profile_id, "profile-focus");
        assert!(!cfg.auto_switch_profile_for_topology("MON_A|MON_B"));

        let tmp_dir = std::env::temp_dir().join(format!("zoneflow_test_{}", std::process::id()));
        let path = tmp_dir.join("config.json");
        save_config(&path, &cfg).unwrap();
        let loaded = load_config(&path);
        assert_eq!(loaded, cfg);
        assert!(loaded.behavior.zero_gap_mode);
        let _ = fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn oversized_config_file_is_safely_rejected() {
        let tmp_dir = std::env::temp_dir().join(format!("zoneflow_big_{}", std::process::id()));
        let _ = fs::create_dir_all(&tmp_dir);
        let path = tmp_dir.join("config.json");
        let giant = vec![b' '; (MAX_CONFIG_BYTES as usize) + 1024];
        fs::write(&path, giant).unwrap();
        let loaded = load_config(&path);
        assert_eq!(loaded, ZoneFlowConfig::default());
        let _ = fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn hex_rgb_parser_validates_ascii_and_length() {
        assert_eq!(parse_hex_rgb("#06B6D4"), Some((6, 182, 212)));
        assert_eq!(parse_hex_rgb("FF00AA"), Some((255, 0, 170)));
        assert_eq!(parse_hex_rgb("bad"), None);
        assert_eq!(parse_hex_rgb("🚀1234"), None);
    }
}
