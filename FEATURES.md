# ZoneFlow — Feature Map

## Always-On Background Engine (`ZoneFlow.exe`)
- **Single-Instance Tray Daemon:** Runs silently in the Windows notification area (~2 MB Private RAM, 0% idle CPU) with automatic Windows 11 **monochrome light/dark taskbar icon switching** (`WM_SETTINGCHANGE`).
- **Drag-to-Zone Activation:** Hold configured modifier (`Shift`, `Ctrl`, `Alt`, `Right-Click while dragging`, `Middle-Click`, or `Always`) while dragging any eligible window to reveal per-monitor translucent Direct2D zone overlays.
- **Zero-Gap Edge-to-Edge Mode:** Per-layout `0 px` "No Gap" button, global **Zero-Gap Mode** setting, and tray menu quick toggle for completely flush edge-to-edge windows with zero seams.
- **Multi-Zone Spanning:** Hold `Ctrl` or hover shared borders to snap a window across the union of multiple zones.
- **Top-Edge Quick-Drop Bar:** Drag any window to the top-center strip of any monitor (no keyboard modifier required) to reveal a compact miniature zone picker bar and drop directly into any zone.
- **DWM Border-Accurate Snapping:** Compensates for Windows 10/11 invisible drop-shadow margins (`DWMWA_EXTENDED_FRAME_BOUNDS`) and mixed-DPI monitors (`PerMonitorV2`).
- **Smart Window Memory:** Restores original pre-snap size when dragged out of a zone; tracks snapped window assignments (pruned immediately on `EVENT_OBJECT_DESTROY` to prevent leaks or stale recycled HWNDs).
- **Monitor-Aware Profiles:** Fingerprints connected monitors (`DISPLAY_DEVICE` / hardware ID) and automatically switches workspace profiles on `WM_DISPLAYCHANGE`.
- **Auto-Snap Rules & 1-Click Arrange:** Matches windows by executable name or title substring to target monitor + zone(s); auto-snaps on launch or arranges all open windows via `Win+Alt+A`.
- **Keyboard Power Shortcuts:** `Win+Shift+~`, `Win+Alt+Arrows`, `Win+Alt+1..9`, `Win+Alt+Shift+Arrows`, `Win+Alt+A`, `Win+Alt+R`.

## On-Demand Layout Editor & Settings UI (`ZoneFlow.exe --editor`)
- **Single-Instance, Zero Idle Memory:** Launches as an on-demand child process (focusing existing window if already open), writes atomically via `MoveFileExW`, signals live daemon hot-reload, and exits back to 0 MB UI RAM.
- **Visual Multi-Monitor & Zone Editor:** Interactive monitor map, built-in templates, interactive split/merge Grid editor with draggable dividers, freeform Canvas editor, spacing slider + 1-click **No Gap (0 px)** toggle.
- **In-App GitHub Auto-Updater:** Checks GitHub Releases (`d1same/zoneflow`) over HTTPS via native WinHTTP (strict HTTPS-only redirect policy), verifies `SHA256SUMS.txt` via Windows CNG (`BCryptHash`), performs an atomic in-place binary swap preserving `%LOCALAPPDATA%\ZoneFlow\config.json`, and automatically defers to Microsoft Store when MSIX-packaged.

## Packaging & Distribution (`msix/`, `scripts/`, `.github/workflows/`)
- `Package.appxmanifest` (`runFullTrust` + `desktop:StartupTask`)
- Official custom ZoneFlow icons (multi-res color `.ico`, light/dark monochrome tray `.ico`, Store MSIX PNG tile set)
- Non-destructive local installer (`scripts/install-zoneflow.ps1`), MSIX packager (`scripts/package-msix.ps1`), strict verification (`scripts/verify.ps1`), and GitHub Releases workflow (`.github/workflows/release.yml`).
