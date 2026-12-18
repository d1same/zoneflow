# Renders Microsoft Store MSIX visual assets from the official master logo (assets/zoneflow-1024-transparent.png)
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Drawing

$root = Split-Path -Parent $PSScriptRoot
$masterPng = Join-Path $root "assets\zoneflow-1024-transparent.png"
$msixAssetsDir = Join-Path $root "msix\Assets"

if (-not (Test-Path $masterPng)) {
    throw "Master logo not found at $masterPng"
}
New-Item -ItemType Directory -Force -Path $msixAssetsDir | Out-Null

$srcImg = [System.Drawing.Image]::FromFile($masterPng)
try {
    function Save-ResizedTile([string]$outPath, [int]$w, [int]$h, [bool]$wideBanner = $false, [bool]$darkBackdrop = $false) {
        $bmp = New-Object System.Drawing.Bitmap($w, $h, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
        $g = [System.Drawing.Graphics]::FromImage($bmp)
        $g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::HighQuality
        $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
        $g.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
        $g.CompositingQuality = [System.Drawing.Drawing2D.CompositingQuality]::HighQuality

        if ($darkBackdrop) {
            $g.Clear([System.Drawing.Color]::FromArgb(255, 16, 24, 42))
        } else {
            $g.Clear([System.Drawing.Color]::Transparent)
        }

        if ($wideBanner) {
            $iconSize = [int]([Math]::Round($h * 0.56))
            $ix = [int]([Math]::Round($w * 0.14))
            $iy = [int]([Math]::Round(($h - $iconSize) / 2.0))
            $g.DrawImage($srcImg, (New-Object System.Drawing.Rectangle($ix, $iy, $iconSize, $iconSize)))

            $g.TextRenderingHint = [System.Drawing.Text.TextRenderingHint]::AntiAliasGridFit
            $font = New-Object System.Drawing.Font("Segoe UI", [float]($h * 0.23), [System.Drawing.FontStyle]::Bold, [System.Drawing.GraphicsUnit]::Pixel)
            $brush = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::White)
            $tx = [float]($ix + $iconSize + $w * 0.045)
            $ty = [float]($h * 0.34)
            $g.DrawString("ZoneFlow", $font, $brush, $tx, $ty)
            $font.Dispose(); $brush.Dispose()
        } else {
            $pad = [int]([Math]::Round([Math]::Min($w, $h) * 0.08))
            $drawSize = [Math]::Min($w, $h) - ($pad * 2)
            $dx = [int]([Math]::Round(($w - $drawSize) / 2.0))
            $dy = [int]([Math]::Round(($h - $drawSize) / 2.0))
            $g.DrawImage($srcImg, (New-Object System.Drawing.Rectangle($dx, $dy, $drawSize, $drawSize)))
        }

        $bmp.Save($outPath, [System.Drawing.Imaging.ImageFormat]::Png)
        $g.Dispose(); $bmp.Dispose()
    }

    Save-ResizedTile (Join-Path $msixAssetsDir "StoreLogo.png") 50 50 $false $false
    Save-ResizedTile (Join-Path $msixAssetsDir "Square44x44Logo.png") 44 44 $false $false
    Save-ResizedTile (Join-Path $msixAssetsDir "Square44x44Logo.targetsize-48.png") 48 48 $false $false
    Save-ResizedTile (Join-Path $msixAssetsDir "Square44x44Logo.altform-unplated_targetsize-48.png") 48 48 $false $false
    Save-ResizedTile (Join-Path $msixAssetsDir "Square150x150Logo.png") 150 150 $false $false
    Save-ResizedTile (Join-Path $msixAssetsDir "Wide310x150Logo.png") 310 150 $true $true
    Save-ResizedTile (Join-Path $msixAssetsDir "SplashScreen.png") 620 300 $true $true
} finally {
    $srcImg.Dispose()
}

Write-Host "Generated Microsoft Store MSIX assets from master ZoneFlow logo."
