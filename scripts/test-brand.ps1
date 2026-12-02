$ErrorActionPreference = 'Stop'
$workspacePath = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$appPath = Join-Path $workspacePath 'target/release/flydiff.exe'
$metadata = [Diagnostics.FileVersionInfo]::GetVersionInfo($appPath)
if ($metadata.ProductName -ne 'FlyDiff' -or $metadata.InternalName -ne 'flydiff' -or $metadata.OriginalFilename -ne 'flydiff.exe') {
    throw 'Windows executable metadata does not identify FlyDiff.'
}
Add-Type -AssemblyName System.Drawing
$icon = [Drawing.Icon]::ExtractAssociatedIcon($appPath)
if (!$icon) { throw 'The executable does not have a native icon.' }
try {
    $bitmap = $icon.ToBitmap()
    try {
        $hasGreen = $false
        for ($y = 0; $y -lt $bitmap.Height; $y++) {
            for ($x = 0; $x -lt $bitmap.Width; $x++) {
                $pixel = $bitmap.GetPixel($x, $y)
                if ($pixel.A -gt 200 -and $pixel.R -lt 60 -and $pixel.G -gt 90 -and $pixel.G -lt 150 -and $pixel.B -gt 50 -and $pixel.B -lt 110) { $hasGreen = $true }
            }
        }
        if (!$hasGreen) { throw 'The executable icon does not contain the FlyDiff theme green.' }
        $artifactPath = Join-Path $workspacePath 'artifacts'
        New-Item -ItemType Directory -Force -Path $artifactPath | Out-Null
        $bitmap.Save((Join-Path $artifactPath 'flydiff-executable-icon.png'), [Drawing.Imaging.ImageFormat]::Png)
    } finally { $bitmap.Dispose() }
} finally { $icon.Dispose() }
Write-Host 'FlyDiff executable name, Windows product metadata, and embedded green icon verified.'
