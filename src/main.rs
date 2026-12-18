#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod editor;
mod engine;
mod model;
mod platform;

use crate::platform::dpi::enable_per_monitor_dpi;
use crate::platform::ipc::{
    EVENT_ARRANGE_NOW, EVENT_QUIT_DAEMON, EVENT_RESTORE_NOW, signal_named_event,
};
use crate::platform::updater::cleanup_previous_update_backup;

fn main() {
    enable_per_monitor_dpi();
    cleanup_previous_update_backup();

    let args: Vec<String> = std::env::args().skip(1).collect();
    let mode = args.first().map(String::as_str);

    let result = match mode {
        Some("--editor") => editor::run_editor(),
        Some("--edit-layout") => {
            let monitor_id = args.get(1).cloned().filter(|s| !s.is_empty() && s != "_");
            let layout_id = args.get(2).cloned().filter(|s| !s.is_empty() && s != "_");
            editor::run_on_screen_editor(monitor_id, layout_id)
        }
        Some("--reopen-editor") => engine::daemon::run_daemon(true),
        Some("--arrange") => {
            if !signal_named_event(EVENT_ARRANGE_NOW) {
                eprintln!("ZoneFlow daemon is not running.");
            }
            Ok(())
        }
        Some("--restore") => {
            if !signal_named_event(EVENT_RESTORE_NOW) {
                eprintln!("ZoneFlow daemon is not running.");
            }
            Ok(())
        }
        Some("--quit") => {
            let _ = signal_named_event(EVENT_QUIT_DAEMON);
            Ok(())
        }
        Some("--preview-overlay") => run_overlay_preview(),
        Some("--help") | Some("-h") => {
            println!("ZoneFlow v{} — Ultra-lightweight Windows window zone manager", env!("CARGO_PKG_VERSION"));
            println!("Usage: zoneflow.exe [--editor | --arrange | --restore | --quit]");
            Ok(())
        }
        _ => engine::daemon::run_daemon(false),
    };

    if let Err(err) = result {
        eprintln!("ZoneFlow error: {err}");
        std::process::exit(1);
    }
}

/// Renders a brief 3-second visual preview of the Direct2D Full Zones overlay on the primary
/// monitor (useful for smoke verification and screenshot inspection without dragging).
fn run_overlay_preview() -> Result<(), String> {
    use crate::engine::overlay::{OverlayManager, OverlayRenderMode};
    use crate::model::config::{default_config_path, load_config};
    use crate::platform::monitors::enumerate_monitors;

    let cfg = load_config(&default_config_path());
    let monitors = enumerate_monitors();
    let mut overlay = OverlayManager::new()?;
    overlay.sync_monitors(&monitors);

    if let Some(mon) = monitors.first() {
        let layout = cfg.layout_for_monitor(&mon.id);
        let zones = layout.compute_screen_rects_ex(mon.work_area, mon.dpi, cfg.behavior.zero_gap_mode);
        overlay.render_monitor(
            &mon.id,
            &OverlayRenderMode::FullZones {
                zones,
                active_indices: vec![0],
                layout_name: layout.name.clone(),
            },
            &cfg.appearance,
        );
        std::thread::sleep(std::time::Duration::from_secs(3));
        overlay.hide_all();
    }
    Ok(())
}
