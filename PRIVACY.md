# ZoneFlow Privacy Policy

**Effective Date:** December 17, 2026

ZoneFlow is a local Windows desktop window-management utility designed with privacy by default.

## Data Collection
- **Zero telemetry or analytics:** ZoneFlow does not collect, track, or transmit usage analytics, crash dumps, window titles, application lists, or personal information to any server.
- **No accounts required:** ZoneFlow works 100% offline with no sign-in or cloud account.

## Local Storage
- All user preferences—including custom zone layouts, monitor assignments, workspace profiles, auto-snap rules, and theme choices—are stored strictly on your device in `%LOCALAPPDATA%\ZoneFlow\config.json` (virtualized inside the app's MSIX package container when installed from the Microsoft Store).
- Uninstalling the Microsoft Store app removes its containerized local data cleanly.

## Network Access
- **Microsoft Store builds (MSIX):** ZoneFlow makes **zero** network connections. All app updates are delivered automatically by the Microsoft Store.
- **Standalone GitHub builds:** Only when you manually click **Check for Updates**, ZoneFlow connects over HTTPS to `api.github.com/repos/d1same/zoneflow/releases/latest` to check for a newer release and verify its SHA-256 checksum. No personal or device data is sent.

## Contact
For questions or support, please open an issue at https://github.com/d1same/zoneflow/issues.
