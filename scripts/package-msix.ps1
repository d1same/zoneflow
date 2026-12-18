<#
.SYNOPSIS
    Builds release ZoneFlow.exe, generates SHA256SUMS.txt, and packages a Microsoft Store-ready MSIX.
#>
param(
    [string]$IdentityName = "Disame.ZoneFlow",
    [string]$Publisher = "CN=CC350014-1964-4C3C-BCF7-6D4262F0EC93",
    [string]$PublisherDisplayName = "Disame",
    [string]$DisplayName = "ZoneFlow",
    [string]$Version = "1.0.3.0",
    [switch]$DevSign
)

$ErrorActionPreference = "Stop"

# Strict parameter validation (prevents manifest XML injection)
if ($Version -notmatch '^\d+\.\d+\.\d+\.\d+$') {
    throw "Version must be 4-part numeric (e.g. 1.0.0.0). Got: '$Version'"
}
if ($IdentityName -notmatch '^[A-Za-z0-9.\-]{3,50}$') {
    throw "IdentityName contains invalid characters: '$IdentityName'"
}
if ($Publisher -notmatch '^CN=[^<>\"&]+$') {
    throw "Publisher must be a valid distinguished name starting with CN=. Got: '$Publisher'"
}

$root = Split-Path -Parent $PSScriptRoot
$distDir = Join-Path $root "dist"
$stageDir = Join-Path $distDir "msix_stage"
$outExe = Join-Path $distDir "ZoneFlow.exe"
$outMsix = Join-Path $distDir "ZoneFlow_${Version}_x64.msix"
$outSums = Join-Path $distDir "SHA256SUMS.txt"

$kitsBin = "C:\Program Files (x86)\Windows Kits\10\bin"
$makeappx = Get-ChildItem $kitsBin -Directory -ErrorAction SilentlyContinue |
    Sort-Object Name -Descending |
    ForEach-Object { Join-Path $_.FullName "x64\makeappx.exe" } |
    Where-Object { Test-Path $_ } |
    Select-Object -First 1

if (-not $makeappx) {
    throw "makeappx.exe not found under '$kitsBin'. Install the Windows 10/11 SDK."
}

Write-Host "==> Ensuring Microsoft Store MSIX assets are up to date..."
& (Join-Path $PSScriptRoot "generate-assets.ps1")

Write-Host "==> Building release binary (cargo build --release)..."
Push-Location $root
$prevRustFlags = $env:RUSTFLAGS
try {
    $remapArgs = @("--remap-path-prefix=$root=/zoneflow")
    if ($env:CARGO_HOME) { $remapArgs += "--remap-path-prefix=$($env:CARGO_HOME)=/cargo" }
    if ($env:USERPROFILE) {
        $remapArgs += "--remap-path-prefix=$(Join-Path $env:USERPROFILE '.cargo')=/cargo"
        $remapArgs += "--remap-path-prefix=$($env:USERPROFILE)=/user"
    }
    $remapStr = $remapArgs -join " "
    $env:RUSTFLAGS = if ($prevRustFlags) { "$prevRustFlags $remapStr" } else { $remapStr }
    cargo build --release
    if ($LASTEXITCODE -ne 0) { throw "cargo build --release failed." }
} finally {
    if ($null -eq $prevRustFlags) {
        Remove-Item Env:\RUSTFLAGS -ErrorAction SilentlyContinue
    } else {
        $env:RUSTFLAGS = $prevRustFlags
    }
    Pop-Location
}

$exePath = Join-Path $root "target\release\zoneflow.exe"
if (-not (Test-Path $exePath)) { throw "Release binary not found at $exePath" }

if (Test-Path $stageDir) { Remove-Item $stageDir -Recurse -Force }
New-Item -ItemType Directory -Force -Path $distDir, $stageDir, (Join-Path $stageDir "Assets") | Out-Null

Copy-Item $exePath $outExe -Force
Copy-Item $exePath (Join-Path $stageDir "zoneflow.exe") -Force
Copy-Item (Join-Path $root "msix\Assets\*") (Join-Path $stageDir "Assets") -Force

$escIdentity = [System.Security.SecurityElement]::Escape($IdentityName)
$escPublisher = [System.Security.SecurityElement]::Escape($Publisher)
$escPubDisplay = [System.Security.SecurityElement]::Escape($PublisherDisplayName)
$escDisplay = [System.Security.SecurityElement]::Escape($DisplayName)
$escVersion = [System.Security.SecurityElement]::Escape($Version)

$manifestText = Get-Content (Join-Path $root "msix\Package.appxmanifest") -Raw
$manifestText = $manifestText -replace 'Name="[^"]+"(\s+Publisher=)', "Name=`"$escIdentity`"`$1"
$manifestText = $manifestText -replace 'Publisher="[^"]+"', "Publisher=`"$escPublisher`""
$manifestText = $manifestText -replace '<PublisherDisplayName>[^<]+</PublisherDisplayName>', "<PublisherDisplayName>$escPubDisplay</PublisherDisplayName>"
$manifestText = $manifestText -replace '<DisplayName>[^<]+</DisplayName>', "<DisplayName>$escDisplay</DisplayName>"
$manifestText = $manifestText -replace 'DisplayName="ZoneFlow"', "DisplayName=`"$escDisplay`""
$manifestText = $manifestText -replace '\bVersion="\d+\.\d+\.\d+\.\d+"', "Version=`"$escVersion`""
if ($manifestText -notmatch 'MinVersion="10\.0\.19041\.0"') {
    throw "Sanity check failed: TargetDeviceFamily MinVersion was corrupted in AppxManifest.xml!"
}
[System.IO.File]::WriteAllText((Join-Path $stageDir "AppxManifest.xml"), $manifestText, [System.Text.UTF8Encoding]::new($false))

if (Test-Path $outMsix) { Remove-Item $outMsix -Force }
Write-Host "==> Packing MSIX via $makeappx ..."
& $makeappx pack /d $stageDir /p $outMsix /o
if ($LASTEXITCODE -ne 0) { throw "makeappx pack failed with code $LASTEXITCODE" }

if ($DevSign) {
    $signtool = Join-Path (Split-Path -Parent $makeappx) "signtool.exe"
    $cert = Get-ChildItem Cert:\CurrentUser\My | Where-Object { $_.Subject -eq $Publisher -and $_.HasPrivateKey } | Select-Object -First 1
    if (-not $cert) {
        Write-Host "==> Creating self-signed dev cert for $Publisher ..."
        $cert = New-SelfSignedCertificate -Type Custom -Subject $Publisher -KeyUsage DigitalSignature `
            -FriendlyName "ZoneFlow Local Dev Cert" -CertStoreLocation "Cert:\CurrentUser\My" `
            -TextExtension @("2.5.29.37={text}1.3.6.1.5.5.7.3.3", "2.5.29.19={text}")
    }
    Write-Host "==> Signing MSIX for local sideloading..."
    & $signtool sign /fd SHA256 /sha1 $cert.Thumbprint $outMsix
    if ($LASTEXITCODE -ne 0) { throw "signtool failed with code $LASTEXITCODE" }
}

# Generate SHA256SUMS.txt for verified GitHub Releases & in-app auto-updater
$exeHash = (Get-FileHash $outExe -Algorithm SHA256).Hash.ToLowerInvariant()
$msixHash = (Get-FileHash $outMsix -Algorithm SHA256).Hash.ToLowerInvariant()
$sumsContent = "$exeHash  ZoneFlow.exe`n$msixHash  $(Split-Path -Leaf $outMsix)`n"
[System.IO.File]::WriteAllText($outSums, $sumsContent, [System.Text.UTF8Encoding]::new($false))

$exeMb = [Math]::Round((Get-Item $outExe).Length / 1MB, 2)
$msixMb = [Math]::Round((Get-Item $outMsix).Length / 1MB, 2)
Write-Host ""
Write-Host "SUCCESS!"
Write-Host "  Standalone EXE : $outExe ($exeMb MB)"
Write-Host "  MSIX Package   : $outMsix ($msixMb MB)"
Write-Host "  SHA256SUMS     : $outSums"
