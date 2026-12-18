# Full ZoneFlow verification: clippy strict lints, unit + GDI/USER leak tests, release build, and MSIX packaging
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot

Push-Location $root
try {
    Write-Host "==> [1/4] Running strict clippy lints..."
    cargo clippy --all-targets -- -D warnings
    if ($LASTEXITCODE -ne 0) { throw "cargo clippy failed" }

    Write-Host "==> [2/4] Running unit, security, zero-gap & GDI/USER leak tests..."
    cargo test
    if ($LASTEXITCODE -ne 0) { throw "cargo test failed" }

    Write-Host "==> [3/4] Packaging standalone EXE, SHA256SUMS & Microsoft Store MSIX..."
    & (Join-Path $PSScriptRoot "package-msix.ps1")
    if ($LASTEXITCODE -ne 0) { throw "package-msix.ps1 failed" }

    Write-Host "==> [4/4] Reporting binary & package footprint..."
    $exe = Get-Item (Join-Path $root "dist\ZoneFlow.exe")
    $msix = Get-ChildItem (Join-Path $root "dist\ZoneFlow_*_x64.msix") | Sort-Object LastWriteTime -Descending | Select-Object -First 1
    Write-Host ("  dist\ZoneFlow.exe : {0:N2} MB" -f ($exe.Length / 1MB))
    Write-Host ("  MSIX package      : {0:N2} MB" -f ($msix.Length / 1MB))
    Write-Host "ALL CHECKS PASSED."
} finally {
    Pop-Location
}
