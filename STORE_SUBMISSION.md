# Publishing ZoneFlow to the Microsoft Store

ZoneFlow is structured from day one to pass Microsoft Store certification cleanly as a native full-trust Win32 MSIX package.

## 1. Reserve Your App in Microsoft Partner Center
1. Sign in to [Microsoft Partner Center](https://partner.microsoft.com/dashboard).
2. Create a new app and reserve the name **ZoneFlow** (or your chosen name).
3. Copy your assigned **Package Identity Name** and **Publisher** (`CN=...`) from **Product management → Product identity**.

## 2. Build the Store MSIX Package
Run from PowerShell (no commercial signing certificate is required—Microsoft signs Store MSIX uploads automatically):

```powershell
.\scripts\package-msix.ps1 -IdentityName "<YourPartnerCenterIdentityName>" -Publisher "CN=<YourPublisherGUID>" -Version "1.0.0.0"
```

To test sideloading locally before uploading, add `-DevSign` (install the generated dev certificate into Trusted People to install locally).

## 3. Required `runFullTrust` Justification (Partner Center → Submission Options)
Because ZoneFlow manages Win32 desktop windows across monitors, its `AppxManifest.xml` declares `rescap:Capability Name="runFullTrust"`. Paste this in **Submission options → Restricted capabilities**:

> ZoneFlow is a native Win32/Rust desktop window manager packaged as an MSIX. It requires `runFullTrust` (Medium Integrity Level) to enumerate connected displays, listen to standard window move/size events via `SetWinEventHook`, render translucent non-activating zone overlays, and reposition user application windows via `SetWindowPos` and `DwmGetWindowAttribute`. It collects no telemetry, requires no elevated/administrator privileges, and stores user layout preferences solely inside its local app data directory.

## 4. Store Compliance Notes Built Into ZoneFlow
- **Startup behavior:** Packaged builds do not modify `HKCU\...\Run`; Windows manages auto-start via the manifest's `desktop:StartupTask` (`Enabled="false"` by default per Store policy).
- **Local storage:** Config writes to `%LOCALAPPDATA%\ZoneFlow\config.json`, which MSIX automatically virtualizes and cleans up completely on uninstall.
- **No external runtime dependencies:** Self-contained single native binary (~4–6 MB).
- **Privacy policy URL:** Provide a simple static privacy policy URL in Partner Center stating ZoneFlow runs 100% locally offline with zero data collection.
