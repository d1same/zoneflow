use std::cell::RefCell;
use std::collections::HashSet;
use std::path::PathBuf;
use std::process::Command;

use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, WAIT_OBJECT_0, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::INFINITE;
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_MBUTTON, VK_RBUTTON};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, MSG,
    MsgWaitForMultipleObjects, PM_REMOVE, PeekMessageW, PostQuitMessage, QS_ALLINPUT,
    RegisterClassW, TranslateMessage, WM_DESTROY, WM_DISPLAYCHANGE, WM_HOTKEY, WM_LBUTTONDBLCLK,
    WM_LBUTTONUP, WM_RBUTTONUP, WM_SETTINGCHANGE, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_POPUP,
};
use windows::core::{PCWSTR, w};

use crate::engine::hooks::{
    HookGuard, WM_APP_DRAG_END, WM_APP_DRAG_MOVE, WM_APP_DRAG_START, WM_APP_MODIFIER_CHANGED,
    WM_APP_MOUSE_TOGGLE, WM_APP_TRAY_ICON, WM_APP_WINDOW_DESTROYED, WM_APP_WINDOW_SHOWN,
    is_alt_down, is_ctrl_down, is_shift_down, last_cursor_pos, set_dragging_active,
};
use crate::engine::hotkeys::{HotkeyAction, HotkeyManager};
use crate::engine::overlay::{OverlayManager, OverlayRenderMode};
use crate::engine::tray::{
    CMD_ARRANGE_NOW, CMD_OPEN_EDITOR, CMD_PROFILE_BASE, CMD_QUIT, CMD_RESTORE_ZONES,
    CMD_TOGGLE_PAUSE, CMD_TOGGLE_STARTUP, CMD_TOGGLE_ZERO_GAP, TrayIcon, TrayMenuSnapshot,
    show_context_menu_standalone,
};
use crate::model::config::{
    ActivationTrigger, ZoneFlowConfig, default_config_path, load_config, save_config,
};
use crate::model::geometry::{
    Direction, MonitorInfo, QuickDropBarGeometry, RectI, find_neighbor_zone, hit_test_zones,
    topology_signature,
};
use crate::model::memory::WindowMemory;
use crate::model::rules::{WindowIdentity, match_rule};
use crate::platform::dpi::trim_working_set;
use crate::platform::ipc::{
    EVENT_ARRANGE_NOW, EVENT_CONFIG_RELOAD, EVENT_OPEN_EDITOR, EVENT_QUIT_DAEMON,
    EVENT_RESTORE_NOW, NamedEvent, SingleInstanceGuard, signal_named_event,
};
use crate::platform::monitors::{enumerate_monitors, monitor_at_point};
use crate::platform::startup::{is_startup_enabled, set_startup_enabled};
use crate::platform::window_ops::{
    get_foreground_window, get_window_process_name, get_window_rect, get_window_title,
    is_eligible_window, is_window_alive, list_eligible_windows, restore_unsnapped_size,
    snap_window_to_rect,
};

const DAEMON_CLASS: PCWSTR = w!("ZoneFlowDaemonClass");

#[derive(Debug, Default)]
struct DragSession {
    hwnd: isize,
    start_rect: RectI,
    mouse_toggled_active: bool,
    quick_drop_engaged_monitor: Option<String>,
    quick_drop_hovered_zone: Option<usize>,
    active_monitor_id: Option<String>,
    selected_zones: Vec<usize>,
    ctrl_span_zones: Vec<usize>,
    ctrl_span_monitor_id: Option<String>,
    unsnap_restored: bool,
}

struct DaemonState {
    config_path: PathBuf,
    config: ZoneFlowConfig,
    monitors: Vec<MonitorInfo>,
    memory: WindowMemory,
    auto_snapped_hwnds: HashSet<isize>,
    overlay: Option<OverlayManager>,
    hotkeys: HotkeyManager,
    tray: TrayIcon,
    drag: Option<DragSession>,
}

thread_local! {
    static DAEMON: RefCell<Option<DaemonState>> = const { RefCell::new(None) };
}

pub fn run_daemon(reopen_editor: bool) -> Result<(), String> {
    let _single_instance = match SingleInstanceGuard::try_acquire()? {
        Some(g) => g,
        None => {
            signal_named_event(EVENT_OPEN_EDITOR);
            return Ok(());
        }
    };

    let ev_reload = NamedEvent::create_auto_reset(EVENT_CONFIG_RELOAD)?;
    let ev_editor = NamedEvent::create_auto_reset(EVENT_OPEN_EDITOR)?;
    let ev_arrange = NamedEvent::create_auto_reset(EVENT_ARRANGE_NOW)?;
    let ev_restore = NamedEvent::create_auto_reset(EVENT_RESTORE_NOW)?;
    let ev_quit = NamedEvent::create_auto_reset(EVENT_QUIT_DAEMON)?;

    let hwnd = create_daemon_window()?;
    let config_path = default_config_path();
    let mut config = load_config(&config_path);
    let monitors = enumerate_monitors();

    let sig = topology_signature(&monitors);
    if config.auto_switch_profile_for_topology(&sig) {
        let _ = save_config(&config_path, &config);
    }

    // Lazy-init Direct2D/DirectWrite overlay on first drag to keep idle RAM minimal
    let mut hotkeys = HotkeyManager::new(hwnd);
    hotkeys.sync(config.behavior.enable_keyboard_shortcuts);

    let tray = TrayIcon::create(hwnd, config.behavior.paused);
    let _hooks = HookGuard::install(hwnd)?;

    let state = DaemonState {
        config_path,
        config,
        monitors,
        memory: WindowMemory::new(),
        auto_snapped_hwnds: HashSet::new(),
        overlay: None,
        hotkeys,
        tray,
        drag: None,
    };

    DAEMON.with(|cell| {
        *cell.borrow_mut() = Some(state);
    });

    // Release one-time startup pages so idle Working Set stays tiny
    trim_working_set();

    // After an in-app update swap, briefly wait for the previous Editor to close and reopen the updated UI
    if reopen_editor {
        std::thread::spawn(|| {
            std::thread::sleep(std::time::Duration::from_millis(550));
            spawn_editor_process();
        });
    }

    let wait_handles: [HANDLE; 5] = [
        ev_reload.raw(),
        ev_editor.raw(),
        ev_arrange.raw(),
        ev_restore.raw(),
        ev_quit.raw(),
    ];

    let mut msg = MSG::default();
    'main_loop: loop {
        while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
            if msg.message == windows::Win32::UI::WindowsAndMessaging::WM_QUIT {
                break 'main_loop;
            }
            unsafe {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }

        let wait =
            unsafe { MsgWaitForMultipleObjects(Some(&wait_handles), false, INFINITE, QS_ALLINPUT) };
        let idx = wait.0.wrapping_sub(WAIT_OBJECT_0.0);
        match idx {
            0 => with_daemon(|d| d.reload_config()),
            1 => spawn_editor_process(),
            2 => with_daemon(|d| d.arrange_workspace()),
            3 => with_daemon(|d| d.restore_all_zones()),
            4 => unsafe { PostQuitMessage(0) },
            _ => {}
        }
    }

    DAEMON.with(|cell| {
        *cell.borrow_mut() = None;
    });
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
    Ok(())
}

pub fn spawn_editor_process() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = Command::new(exe).arg("--editor").spawn();
    }
}

fn with_daemon<F: FnOnce(&mut DaemonState)>(f: F) {
    DAEMON.with(|cell| {
        // Use try_borrow_mut so nested Win32 modal loops or re-entrant messages can NEVER abort
        if let Ok(mut guard) = cell.try_borrow_mut()
            && let Some(d) = guard.as_mut()
        {
            f(d);
        }
    });
}

fn handle_tray_message(event: u32) {
    match event {
        WM_LBUTTONUP | WM_LBUTTONDBLCLK => {
            spawn_editor_process();
        }
        WM_RBUTTONUP => {
            // Take snapshot and DROP the RefCell borrow completely before TrackPopupMenu's nested modal loop
            let snapshot: Option<TrayMenuSnapshot> = DAEMON.with(|cell| {
                let guard = cell.try_borrow().ok()?;
                let d = guard.as_ref()?;
                Some(TrayMenuSnapshot {
                    hwnd: d.tray.hwnd(),
                    profiles: d.config.profiles.clone(),
                    active_profile_id: d.config.active_profile_id.clone(),
                    zero_gap_mode: d.config.behavior.zero_gap_mode,
                    startup_enabled: is_startup_enabled(),
                    paused: d.config.behavior.paused,
                })
            });
            if let Some(snap) = snapshot {
                let cmd = show_context_menu_standalone(&snap);
                if cmd != 0 {
                    with_daemon(|d| d.execute_tray_command(cmd));
                }
            }
        }
        _ => {}
    }
}

impl DaemonState {
    fn ensure_overlay(&mut self) -> Option<&mut OverlayManager> {
        if self.overlay.is_none()
            && let Ok(mut ov) = OverlayManager::new() {
                ov.sync_monitors(&self.monitors);
                self.overlay = Some(ov);
            }
        self.overlay.as_mut()
    }

    fn hide_overlays(&mut self) {
        if let Some(ov) = self.overlay.as_mut() {
            ov.hide_all();
        }
    }

    fn zone_rects_for_monitor(&self, mon: &MonitorInfo) -> Vec<RectI> {
        self.config
            .layout_for_monitor(&mon.id)
            .compute_screen_rects_ex(mon.work_area, mon.dpi, self.config.behavior.zero_gap_mode)
    }

    fn reload_config(&mut self) {
        self.config = load_config(&self.config_path);
        self.hotkeys.sync(self.config.behavior.enable_keyboard_shortcuts);
        self.tray.update_status(self.config.behavior.paused);
        if self.config.behavior.paused {
            self.cancel_drag();
        }
    }

    fn refresh_monitors_and_topology(&mut self) {
        self.monitors = enumerate_monitors();
        if let Some(ov) = self.overlay.as_mut() {
            ov.sync_monitors(&self.monitors);
        }

        let sig = topology_signature(&self.monitors);
        if self.config.auto_switch_profile_for_topology(&sig) {
            let _ = save_config(&self.config_path, &self.config);
        }

        if self.config.behavior.restore_zones_on_display_change {
            self.restore_all_zones();
        }
    }

    fn on_window_destroyed(&mut self, raw_hwnd: isize) {
        self.memory.forget(raw_hwnd);
        self.auto_snapped_hwnds.remove(&raw_hwnd);
    }

    fn on_drag_start(&mut self, raw_hwnd: isize) {
        if self.config.behavior.paused {
            return;
        }
        if !is_eligible_window(raw_hwnd, &self.config.behavior.excluded_apps) {
            return;
        }
        let start_rect = match get_window_rect(raw_hwnd) {
            Some(r) => r,
            None => return,
        };

        self.memory.prune(is_window_alive);
        self.monitors = enumerate_monitors();
        if let Some(ov) = self.overlay.as_mut() {
            ov.sync_monitors(&self.monitors);
        }
        set_dragging_active(true);

        self.drag = Some(DragSession {
            hwnd: raw_hwnd,
            start_rect,
            ..Default::default()
        });

        let (cx, cy) = last_cursor_pos();
        self.update_drag_visuals(cx, cy);
    }

    fn on_drag_move(&mut self, x: i32, y: i32) {
        if self.drag.is_none() || self.config.behavior.paused {
            return;
        }

        if self.config.behavior.restore_original_size_on_unsnap {
            let should_restore = self.drag.as_ref().map(|d| {
                !d.unsnap_restored
                    && self.memory.get(d.hwnd).is_some()
                    && !self.is_trigger_active(d)
            });
            if should_restore == Some(true)
                && let Some(d) = self.drag.as_mut()
                    && let Some(orig) = self.memory.take_original_rect(d.hwnd) {
                        restore_unsnapped_size(d.hwnd, orig, x);
                        d.start_rect = orig;
                        d.unsnap_restored = true;
                    }
        }

        self.update_drag_visuals(x, y);
    }

    fn on_modifier_changed(&mut self) {
        if self.drag.is_none() {
            return;
        }
        if !is_ctrl_down()
            && let Some(d) = self.drag.as_mut() {
                d.ctrl_span_zones.clear();
                d.ctrl_span_monitor_id = None;
            }
        let (cx, cy) = last_cursor_pos();
        self.update_drag_visuals(cx, cy);
    }

    fn on_mouse_toggle(&mut self, vk: u16) {
        let Some(d) = self.drag.as_mut() else {
            return;
        };
        let matches = matches!(
            (self.config.behavior.activation_trigger, vk),
            (ActivationTrigger::RightClickWhileDragging, v) if v == VK_RBUTTON.0
        ) || matches!(
            (self.config.behavior.activation_trigger, vk),
            (ActivationTrigger::MiddleClickWhileDragging, v) if v == VK_MBUTTON.0
        );
        if matches {
            d.mouse_toggled_active = !d.mouse_toggled_active;
            let (cx, cy) = last_cursor_pos();
            self.update_drag_visuals(cx, cy);
        }
    }

    fn is_trigger_active(&self, drag: &DragSession) -> bool {
        match self.config.behavior.activation_trigger {
            ActivationTrigger::Shift => is_shift_down(),
            ActivationTrigger::Ctrl => is_ctrl_down(),
            ActivationTrigger::Alt => is_alt_down(),
            ActivationTrigger::RightClickWhileDragging
            | ActivationTrigger::MiddleClickWhileDragging => drag.mouse_toggled_active,
            ActivationTrigger::AlwaysWhileDragging => true,
        }
    }

    fn update_drag_visuals(&mut self, x: i32, y: i32) {
        let Some(mon_idx) = monitor_at_point(&self.monitors, x, y) else {
            self.hide_overlays();
            return;
        };
        let mon = self.monitors[mon_idx].clone();
        let layout = self.config.layout_for_monitor(&mon.id).clone();
        let zones = self.zone_rects_for_monitor(&mon);
        let norm_zones = layout.normalized_zones();

        let trigger_active = match self.drag.as_ref() {
            Some(d) => self.is_trigger_active(d),
            None => false,
        };

        if trigger_active {
            let mut active = hit_test_zones(
                &zones,
                x,
                y,
                self.config.behavior.allow_border_span,
                self.config.behavior.border_span_sensitivity_px,
            );

            let ctrl_span_allowed = self.config.behavior.allow_multi_zone_ctrl
                && self.config.behavior.activation_trigger != ActivationTrigger::Ctrl
                && is_ctrl_down();

            if let Some(d) = self.drag.as_mut() {
                d.quick_drop_engaged_monitor = None;
                d.quick_drop_hovered_zone = None;
                d.active_monitor_id = Some(mon.id.clone());

                if ctrl_span_allowed {
                    if d.ctrl_span_monitor_id.as_deref() != Some(mon.id.as_str()) {
                        d.ctrl_span_zones.clear();
                        d.ctrl_span_monitor_id = Some(mon.id.clone());
                    }
                    for &z_idx in &active {
                        if !d.ctrl_span_zones.contains(&z_idx) {
                            d.ctrl_span_zones.push(z_idx);
                        }
                    }
                    d.ctrl_span_zones.sort_unstable();
                    active = d.ctrl_span_zones.clone();
                } else {
                    d.ctrl_span_zones.clear();
                    d.ctrl_span_monitor_id = None;
                }
                d.selected_zones = active.clone();
            }

            let appearance = self.config.appearance.clone();
            let zero_gap = self.config.behavior.zero_gap_mode;
            let renders: Vec<(String, OverlayRenderMode)> = self
                .monitors
                .iter()
                .map(|other| {
                    let other_layout = self.config.layout_for_monitor(&other.id);
                    let other_zones =
                        other_layout.compute_screen_rects_ex(other.work_area, other.dpi, zero_gap);
                    let highlighted = if other.id == mon.id {
                        active.clone()
                    } else {
                        Vec::new()
                    };
                    (
                        other.id.clone(),
                        OverlayRenderMode::FullZones {
                            zones: other_zones,
                            active_indices: highlighted,
                            layout_name: other_layout.name.clone(),
                        },
                    )
                })
                .collect();
            if let Some(ov) = self.ensure_overlay() {
                for (id, mode) in &renders {
                    ov.render_monitor(id, mode, &appearance);
                }
            }
            return;
        }

        if self.config.behavior.enable_top_edge_quick_drop {
            let bar = QuickDropBarGeometry::compute(&mon, &norm_zones);
            let engaged_here = self
                .drag
                .as_ref()
                .and_then(|d| d.quick_drop_engaged_monitor.as_deref())
                == Some(mon.id.as_str());

            let keep_area = bar.pill_rect.inset(-24, -24);
            let should_show =
                bar.trigger_strip.contains(x, y) || (engaged_here && keep_area.contains(x, y));

            if should_show {
                let hovered = bar.hit_test_mini_zone(x, y);
                if let Some(d) = self.drag.as_mut() {
                    d.quick_drop_engaged_monitor = Some(mon.id.clone());
                    d.quick_drop_hovered_zone = hovered;
                    d.active_monitor_id = Some(mon.id.clone());
                    d.selected_zones = hovered.map(|i| vec![i]).unwrap_or_default();
                }
                let appearance = self.config.appearance.clone();
                let monitor_ids: Vec<String> = self.monitors.iter().map(|m| m.id.clone()).collect();
                let qd_mode = OverlayRenderMode::QuickDropBar {
                    zones: zones.clone(),
                    bar: bar.clone(),
                    hovered_index: hovered,
                    layout_name: layout.name.clone(),
                };
                if let Some(ov) = self.ensure_overlay() {
                    for id in &monitor_ids {
                        if *id == mon.id {
                            ov.render_monitor(id, &qd_mode, &appearance);
                        } else {
                            ov.render_monitor(id, &OverlayRenderMode::Hidden, &appearance);
                        }
                    }
                }
                return;
            }
        }

        if let Some(d) = self.drag.as_mut() {
            d.quick_drop_engaged_monitor = None;
            d.quick_drop_hovered_zone = None;
            d.selected_zones.clear();
        }
        self.hide_overlays();
    }

    fn on_drag_end(&mut self, raw_hwnd: isize) {
        set_dragging_active(false);
        self.hide_overlays();

        if let Some(drag) = self.drag.take()
            && drag.hwnd == raw_hwnd && !drag.selected_zones.is_empty()
                && let Some(mon_id) = drag.active_monitor_id.as_deref() {
                    self.snap_window_to_monitor_zones(
                        raw_hwnd,
                        drag.start_rect,
                        mon_id,
                        &drag.selected_zones,
                    );
                }
        trim_working_set();
    }

    fn cancel_drag(&mut self) {
        set_dragging_active(false);
        self.drag = None;
        self.hide_overlays();
        trim_working_set();
    }

    fn snap_window_to_monitor_zones(
        &mut self,
        raw_hwnd: isize,
        pre_snap_rect: RectI,
        monitor_id: &str,
        zone_indices: &[usize],
    ) -> bool {
        let Some(mon) = self.monitors.iter().find(|m| m.id == monitor_id).cloned() else {
            return false;
        };
        let layout = self.config.layout_for_monitor(&mon.id).clone();
        let zones =
            layout.compute_screen_rects_ex(mon.work_area, mon.dpi, self.config.behavior.zero_gap_mode);
        let chosen: Vec<RectI> = zone_indices
            .iter()
            .filter_map(|&i| zones.get(i).copied())
            .collect();
        let Some(target) = RectI::union_many(&chosen) else {
            return false;
        };

        if snap_window_to_rect(raw_hwnd, target) {
            self.memory.record_snap(
                raw_hwnd,
                pre_snap_rect,
                mon.id,
                layout.id,
                zone_indices.to_vec(),
                target,
            );
            true
        } else {
            false
        }
    }

    fn on_window_shown(&mut self, raw_hwnd: isize) {
        if self.config.behavior.paused
            || !self.config.behavior.enable_auto_snap_on_launch
            || self.config.auto_snap_rules.is_empty()
        {
            return;
        }
        // Keep tracked set strictly bounded by pruning any destroyed windows
        if self.auto_snapped_hwnds.len() > 32 {
            self.auto_snapped_hwnds.retain(|&h| is_window_alive(h));
        }
        if self.auto_snapped_hwnds.contains(&raw_hwnd) {
            return;
        }
        if !is_eligible_window(raw_hwnd, &self.config.behavior.excluded_apps) {
            return;
        }
        let identity = WindowIdentity {
            hwnd: raw_hwnd,
            process_name: get_window_process_name(raw_hwnd),
            title: get_window_title(raw_hwnd),
        };
        if let Some(rule) = match_rule(&identity, &self.config.auto_snap_rules, true).cloned() {
            self.auto_snapped_hwnds.insert(raw_hwnd);
            self.apply_rule_to_window(raw_hwnd, &rule.monitor_id, &rule.zone_indices);
        }
    }

    fn apply_rule_to_window(&mut self, raw_hwnd: isize, rule_mon_id: &str, zone_indices: &[usize]) {
        let cur_rect = get_window_rect(raw_hwnd).unwrap_or_default();
        let target_mon_id = if !rule_mon_id.is_empty()
            && self.monitors.iter().any(|m| m.id == rule_mon_id)
        {
            rule_mon_id.to_string()
        } else if let Some(primary) = self.monitors.iter().find(|m| m.is_primary) {
            primary.id.clone()
        } else if let Some(first) = self.monitors.first() {
            first.id.clone()
        } else {
            return;
        };
        self.snap_window_to_monitor_zones(raw_hwnd, cur_rect, &target_mon_id, zone_indices);
    }

    fn arrange_workspace(&mut self) {
        self.monitors = enumerate_monitors();
        if let Some(ov) = self.overlay.as_mut() {
            ov.sync_monitors(&self.monitors);
        }
        let windows = list_eligible_windows(&self.config.behavior.excluded_apps);
        let rules = self.config.auto_snap_rules.clone();
        for win in windows {
            if let Some(rule) = match_rule(&win, &rules, false) {
                self.apply_rule_to_window(win.hwnd, &rule.monitor_id, &rule.zone_indices);
            }
        }
    }

    fn restore_all_zones(&mut self) {
        self.memory.prune(is_window_alive);
        let records = self.memory.all_records();
        for rec in records {
            if self.monitors.iter().any(|m| m.id == rec.monitor_id) {
                self.snap_window_to_monitor_zones(
                    rec.hwnd,
                    rec.original_rect,
                    &rec.monitor_id,
                    &rec.zone_indices,
                );
            }
        }
    }

    fn on_hotkey(&mut self, action: HotkeyAction) {
        match action {
            HotkeyAction::OpenEditor => spawn_editor_process(),
            HotkeyAction::ArrangeWorkspace => self.arrange_workspace(),
            HotkeyAction::RestoreZones => self.restore_all_zones(),
            HotkeyAction::JumpToZone(zone_idx) => self.hotkey_jump_to_zone(zone_idx),
            HotkeyAction::MoveZone(dir) => self.hotkey_move_or_span(dir, false),
            HotkeyAction::SpanZone(dir) => self.hotkey_move_or_span(dir, true),
        }
    }

    fn hotkey_jump_to_zone(&mut self, zone_idx: usize) {
        if self.config.behavior.paused {
            return;
        }
        let Some(hwnd) = get_foreground_window() else {
            return;
        };
        if !is_eligible_window(hwnd, &self.config.behavior.excluded_apps) {
            return;
        }
        let Some(rect) = get_window_rect(hwnd) else {
            return;
        };
        self.monitors = enumerate_monitors();
        let (cx, cy) = rect.center();
        let Some(mon_idx) = monitor_at_point(&self.monitors, cx, cy) else {
            return;
        };
        let mon_id = self.monitors[mon_idx].id.clone();
        let count = self.config.layout_for_monitor(&mon_id).zone_count();
        if zone_idx < count {
            self.snap_window_to_monitor_zones(hwnd, rect, &mon_id, &[zone_idx]);
        }
    }

    fn hotkey_move_or_span(&mut self, dir: Direction, span: bool) {
        if self.config.behavior.paused {
            return;
        }
        let Some(hwnd) = get_foreground_window() else {
            return;
        };
        if !is_eligible_window(hwnd, &self.config.behavior.excluded_apps) {
            return;
        }
        let Some(rect) = get_window_rect(hwnd) else {
            return;
        };
        self.monitors = enumerate_monitors();
        let (cx, cy) = rect.center();
        let Some(mon_idx) = monitor_at_point(&self.monitors, cx, cy) else {
            return;
        };
        let mon = self.monitors[mon_idx].clone();
        let zones = self.zone_rects_for_monitor(&mon);
        if zones.is_empty() {
            return;
        }

        let current_indices: Vec<usize> = self
            .memory
            .get(hwnd)
            .filter(|r| r.monitor_id == mon.id)
            .map(|r| r.zone_indices.clone())
            .unwrap_or_default();

        let anchor_rect = if !current_indices.is_empty() {
            let rects: Vec<RectI> = current_indices
                .iter()
                .filter_map(|&i| zones.get(i).copied())
                .collect();
            RectI::union_many(&rects).unwrap_or(rect)
        } else {
            let start = match dir {
                Direction::Left | Direction::Up => 0,
                Direction::Right | Direction::Down => zones.len().saturating_sub(1),
            };
            self.snap_window_to_monitor_zones(hwnd, rect, &mon.id, &[start]);
            return;
        };

        if let Some(next_idx) = find_neighbor_zone(&zones, anchor_rect, dir) {
            if span {
                let mut next_set = current_indices;
                if !next_set.contains(&next_idx) {
                    next_set.push(next_idx);
                    next_set.sort_unstable();
                }
                self.snap_window_to_monitor_zones(hwnd, rect, &mon.id, &next_set);
            } else {
                self.snap_window_to_monitor_zones(hwnd, rect, &mon.id, &[next_idx]);
            }
            return;
        }

        if !span && self.monitors.len() > 1 {
            let mon_rects: Vec<RectI> = self.monitors.iter().map(|m| m.work_area).collect();
            if let Some(next_mon_idx) = find_neighbor_zone(&mon_rects, mon.work_area, dir) {
                let next_mon = self.monitors[next_mon_idx].clone();
                let next_zones = self.zone_rects_for_monitor(&next_mon);
                if !next_zones.is_empty() {
                    let entry_zone = match dir {
                        Direction::Right => next_zones
                            .iter()
                            .enumerate()
                            .min_by_key(|(_, z)| z.left)
                            .map(|(i, _)| i)
                            .unwrap_or(0),
                        Direction::Left => next_zones
                            .iter()
                            .enumerate()
                            .max_by_key(|(_, z)| z.right)
                            .map(|(i, _)| i)
                            .unwrap_or(0),
                        Direction::Down => next_zones
                            .iter()
                            .enumerate()
                            .min_by_key(|(_, z)| z.top)
                            .map(|(i, _)| i)
                            .unwrap_or(0),
                        Direction::Up => next_zones
                            .iter()
                            .enumerate()
                            .max_by_key(|(_, z)| z.bottom)
                            .map(|(i, _)| i)
                            .unwrap_or(0),
                    };
                    self.snap_window_to_monitor_zones(hwnd, rect, &next_mon.id, &[entry_zone]);
                }
            }
        }
    }

    fn execute_tray_command(&mut self, cmd: u32) {
        match cmd {
            CMD_OPEN_EDITOR => spawn_editor_process(),
            CMD_ARRANGE_NOW => self.arrange_workspace(),
            CMD_RESTORE_ZONES => self.restore_all_zones(),
            CMD_TOGGLE_ZERO_GAP => {
                self.config.behavior.zero_gap_mode = !self.config.behavior.zero_gap_mode;
                let _ = save_config(&self.config_path, &self.config);
            }
            CMD_TOGGLE_STARTUP => {
                let next = !is_startup_enabled();
                if set_startup_enabled(next).is_ok() {
                    self.config.behavior.launch_at_startup = next;
                    let _ = save_config(&self.config_path, &self.config);
                }
            }
            CMD_TOGGLE_PAUSE => {
                self.config.behavior.paused = !self.config.behavior.paused;
                if self.config.behavior.paused {
                    self.cancel_drag();
                }
                self.tray.update_status(self.config.behavior.paused);
                let _ = save_config(&self.config_path, &self.config);
            }
            CMD_QUIT => unsafe { PostQuitMessage(0) },
            c if c >= CMD_PROFILE_BASE => {
                let idx = (c - CMD_PROFILE_BASE) as usize;
                if let Some(p) = self.config.profiles.get(idx) {
                    self.config.active_profile_id = p.id.clone();
                    let _ = save_config(&self.config_path, &self.config);
                }
            }
            _ => {}
        }
    }
}

fn create_daemon_window() -> Result<HWND, String> {
    let hinstance = unsafe { GetModuleHandleW(None).unwrap_or_default() };
    let wc = WNDCLASSW {
        lpfnWndProc: Some(daemon_wnd_proc),
        hInstance: hinstance.into(),
        lpszClassName: DAEMON_CLASS,
        ..Default::default()
    };
    unsafe {
        let _ = RegisterClassW(&wc);
        // Hidden top-level WS_POPUP (not HWND_MESSAGE) so broadcast WM_DISPLAYCHANGE & WM_SETTINGCHANGE arrive
        CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            DAEMON_CLASS,
            w!("ZoneFlow Daemon"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(hinstance.into()),
            None,
        )
        .map_err(|e| format!("CreateWindowExW daemon failed: {e}"))
    }
}

unsafe extern "system" fn daemon_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_APP_DRAG_START => {
            with_daemon(|d| d.on_drag_start(lparam.0));
            return LRESULT(0);
        }
        WM_APP_DRAG_END => {
            with_daemon(|d| d.on_drag_end(lparam.0));
            return LRESULT(0);
        }
        WM_APP_DRAG_MOVE => {
            let x = wparam.0 as u32 as i32;
            let y = lparam.0 as i32;
            with_daemon(|d| d.on_drag_move(x, y));
            return LRESULT(0);
        }
        WM_APP_MODIFIER_CHANGED => {
            with_daemon(|d| d.on_modifier_changed());
            return LRESULT(0);
        }
        WM_APP_MOUSE_TOGGLE => {
            with_daemon(|d| d.on_mouse_toggle(wparam.0 as u16));
            return LRESULT(0);
        }
        WM_APP_WINDOW_SHOWN => {
            with_daemon(|d| d.on_window_shown(lparam.0));
            return LRESULT(0);
        }
        WM_APP_WINDOW_DESTROYED => {
            with_daemon(|d| d.on_window_destroyed(lparam.0));
            return LRESULT(0);
        }
        WM_HOTKEY => {
            if let Some(action) = HotkeyManager::decode(wparam.0 as i32) {
                with_daemon(|d| d.on_hotkey(action));
            }
            return LRESULT(0);
        }
        WM_DISPLAYCHANGE => {
            with_daemon(|d| d.refresh_monitors_and_topology());
            return LRESULT(0);
        }
        WM_SETTINGCHANGE => {
            with_daemon(|d| d.tray.update_status(d.config.behavior.paused));
            return LRESULT(0);
        }
        WM_APP_TRAY_ICON => {
            handle_tray_message(lparam.0 as u32);
            return LRESULT(0);
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            return LRESULT(0);
        }
        _ => {}
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn with_daemon_never_panics_on_nested_reentrancy() {
        // Simulate nested Win32 modal callback attempting re-entrant borrow of DAEMON
        DAEMON.with(|cell| {
            let _held = cell.borrow_mut();
            with_daemon(|_| {});
        });
    }
}
