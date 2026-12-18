<#
.SYNOPSIS
    Non-destructive local installer / upgrader for ZoneFlow.
    Installs to %LOCALAPPDATA%\Programs\ZoneFlow\ZoneFlow.exe, creates a Start Menu shortcut,
    and ALWAYS preserves %LOCALAPPDATA%\ZoneFlow\config.json (all user layouts, profiles, rules, and settings).
#>
param(
    [string]$SourceExe = ""
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
if ([string]::IsNullOrWhiteSpace($SourceExe)) {
    $distExe = Join-Path $root "dist\ZoneFlow.exe"
    $relExe = Join-Path $root "target\release\zoneflow.exe"
    if (Test-Path $distExe) { $SourceExe = $distExe }
    elseif (Test-Path $relExe) { $SourceExe = $relExe }
    else { throw "ZoneFlow.exe not found. Run .\scripts\package-msix.ps1 first." }
}

$installDir = Join-Path $env:LOCALAPPDATA "Programs\ZoneFlow"
$targetExe = Join-Path $installDir "ZoneFlow.exe"
$dataDir = Join-Path $env:LOCALAPPDATA "ZoneFlow"

New-Item -ItemType Directory -Force -Path $installDir | Out-Null

# Ask any running ZoneFlow engine to quit cleanly before replacing the binary
if (Test-Path $targetExe) {
    & $targetExe --quit 2>$null
    Start-Sleep -Milliseconds 400
}
Get-Process -Name "ZoneFlow", "zoneflow" -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
Start-Sleep -Milliseconds 200

Copy-Item -Path $SourceExe -Destination $targetExe -Force

# Create Start Menu shortcut
$startMenuDir = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs"
$lnkPath = Join-Path $startMenuDir "ZoneFlow.lnk"
$wsh = New-Object -ComObject WScript.Shell
$shortcut = $wsh.CreateShortcut($lnkPath)
$shortcut.TargetPath = $targetExe
$shortcut.WorkingDirectory = $installDir
$shortcut.IconLocation = "$targetExe,0"
$shortcut.Description = "ZoneFlow — Ultra-lightweight Windows Window Zone Manager"
$shortcut.Save()

Write-Host "Installed ZoneFlow to: $targetExe"
Write-Host "Start Menu shortcut  : $lnkPath"
Write-Host "User data preserved  : $dataDir (untouched)"
Start-Process -FilePath $targetExe
Write-Host "ZoneFlow started in system tray."
