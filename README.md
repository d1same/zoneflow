# ZoneFlow

Ultra-lightweight Windows multi-monitor window zone manager inspired by PowerToys FancyZones — built in pure Rust + Win32 + Direct2D with an on-demand GPU Layout Editor, built-in GitHub auto-updater, and Microsoft Store MSIX packaging.

## Highlights
- **Ultra-Light Footprint:** Always-on background tray daemon (**~2 MB Private RAM**, **0% idle CPU**, **~3.4 MB** standalone EXE) + on-demand `--editor` child process (**0 MB UI RAM** when closed).
- **Shift+Drag & Multi-Zone Spanning:** Hold `Shift` (or `Ctrl` / `Alt` / Right-Click / Middle-Click / Always) while dragging to snap windows. Hold `Ctrl` or hover shared borders to span multiple zones.
- **Zero-Gap Edge-to-Edge Option:** Toggle `No Gap (0 px)` per layout, globally in Settings, or right from the system tray for completely flush side-by-side windows.
- **Top-Edge Quick-Drop Bar:** Drag any window to the top-center of any monitor for one-handed snapping without pressing Shift.
- **Pixel-Perfect Alignment:** Compensates for Windows 10/11 invisible DWM drop-shadow borders (`DWMWA_EXTENDED_FRAME_BOUNDS`) and mixed-DPI monitors (`PerMonitorV2`).
- **Auto-Snap Rules & 1-Click Arrange:** Assign apps/titles to monitors & zones; auto-snap on launch or arrange all windows via `Win+Alt+A`.
- **Monitor-Aware Profiles & Smart Window Memory:** Auto-switch profiles on dock/undock, restore original window size when unsnapping, and restore zones via `Win+Alt+R`.
- **Built-In GitHub Auto-Updater:** Checks `d1same/zoneflow` Releases over HTTPS (WinHTTP), verifies `SHA256SUMS.txt` (Windows CNG), and swaps the binary cleanly while preserving `%LOCALAPPDATA%\ZoneFlow\config.json` (automatically disabled in favor of Store updates when installed via MSIX).

## Quick Install / Usage
```powershell
# Non-destructive local install (creates Start Menu shortcut, preserves all settings on upgrades)
.\scripts\install-zoneflow.ps1

# Or run standalone directly
.\dist\ZoneFlow.exe
.\dist\ZoneFlow.exe --editor
```

## Build, Verify & Package
```powershell
# Run strict clippy, unit + security + GDI/USER leak tests, release build, and MSIX packaging
.\scripts\verify.ps1
```

See [STORE_SUBMISSION.md](STORE_SUBMISSION.md) for the Microsoft Partner Center upload checklist and `runFullTrust` justification.
