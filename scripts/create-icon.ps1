# Rasterize the repository's vector mark for native window and executable icons.
# No downloaded fonts, image assets, or build-time graphics dependencies are needed.
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
$assetPath = Join-Path (Split-Path -Parent $PSScriptRoot) 'assets'
[xml]$svg = Get-Content -LiteralPath (Join-Path $assetPath 'flydiff.svg') -Raw
$shape = $svg.svg.path
$tokens = [regex]::Matches($shape.d, '[MLHVCZ]|-?\d+(?:\.\d+)?') | ForEach-Object { $_.Value }
$outline = [Drawing.Drawing2D.GraphicsPath]::new([Drawing.Drawing2D.FillMode]::Alternate)
$index = 0
$point = [Drawing.PointF]::Empty
while ($index -lt $tokens.Count) {
    $command = $tokens[$index++]
    switch ($command) {
        'M' { $outline.StartFigure(); $point = [Drawing.PointF]::new([float]$tokens[$index++], [float]$tokens[$index++]) }
        'L' { $next = [Drawing.PointF]::new([float]$tokens[$index++], [float]$tokens[$index++]); $outline.AddLine($point, $next); $point = $next }
        'H' { $next = [Drawing.PointF]::new([float]$tokens[$index++], $point.Y); $outline.AddLine($point, $next); $point = $next }
        'V' { $next = [Drawing.PointF]::new($point.X, [float]$tokens[$index++]); $outline.AddLine($point, $next); $point = $next }
        'C' {
            $one = [Drawing.PointF]::new([float]$tokens[$index++], [float]$tokens[$index++])
            $two = [Drawing.PointF]::new([float]$tokens[$index++], [float]$tokens[$index++])
            $next = [Drawing.PointF]::new([float]$tokens[$index++], [float]$tokens[$index++])
            $outline.AddBezier($point, $one, $two, $next); $point = $next
        }
        'Z' { $outline.CloseFigure() }
        default { throw "Unsupported SVG path command: $command" }
    }
}
$back = [Drawing.Drawing2D.GraphicsPath]::new()
$back.AddArc(8, 8, 112, 112, 180, 90)
$back.AddArc(136, 8, 112, 112, 270, 90)
$back.AddArc(136, 136, 112, 112, 0, 90)
$back.AddArc(8, 136, 112, 112, 90, 90)
$back.CloseFigure()
$green = [Drawing.SolidBrush]::new([Drawing.ColorTranslator]::FromHtml($svg.svg.rect.fill))
$white = [Drawing.SolidBrush]::new([Drawing.ColorTranslator]::FromHtml($shape.fill))
$images = @()
try {
    foreach ($size in @(16, 24, 32, 48, 64, 128, 256)) {
        $large = [Drawing.Bitmap]::new($size * 4, $size * 4, [Drawing.Imaging.PixelFormat]::Format32bppArgb)
        $graphics = [Drawing.Graphics]::FromImage($large)
        $bitmap = [Drawing.Bitmap]::new($size, $size, [Drawing.Imaging.PixelFormat]::Format32bppArgb)
        $small = [Drawing.Graphics]::FromImage($bitmap)
        $stream = [IO.MemoryStream]::new()
        try {
            $graphics.SmoothingMode = [Drawing.Drawing2D.SmoothingMode]::AntiAlias
            $graphics.ScaleTransform($size / 64.0, $size / 64.0)
            $graphics.FillPath($green, $back)
            $graphics.FillPath($white, $outline)
            $small.InterpolationMode = [Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
            $small.DrawImage($large, 0, 0, $size, $size)
            $bitmap.Save($stream, [Drawing.Imaging.ImageFormat]::Png)
            $bytes = $stream.ToArray()
            $images += @{ Size = $size; Bytes = $bytes }
            if ($size -eq 256) { [IO.File]::WriteAllBytes((Join-Path $assetPath 'flydiff-256.png'), $bytes) }
        } finally { $stream.Dispose(); $graphics.Dispose(); $small.Dispose(); $large.Dispose(); $bitmap.Dispose() }
    }
    $file = [IO.File]::Create((Join-Path $assetPath 'flydiff.ico'))
    $writer = [IO.BinaryWriter]::new($file)
    try {
        $writer.Write([uint16]0); $writer.Write([uint16]1); $writer.Write([uint16]$images.Count)
        $offset = 6 + 16 * $images.Count
        foreach ($image in $images) {
            $dimension = if ($image.Size -eq 256) { 0 } else { $image.Size }
            $writer.Write([byte]$dimension); $writer.Write([byte]$dimension)
            $writer.Write([byte]0); $writer.Write([byte]0)
            $writer.Write([uint16]1); $writer.Write([uint16]32)
            $writer.Write([uint32]$image.Bytes.Length); $writer.Write([uint32]$offset)
            $offset += $image.Bytes.Length
        }
        foreach ($image in $images) { $writer.Write([byte[]]$image.Bytes) }
    } finally { $writer.Dispose(); $file.Dispose() }
} finally { $outline.Dispose(); $back.Dispose(); $green.Dispose(); $white.Dispose() }
Write-Host 'Generated FlyDiff PNG and multi-resolution ICO from assets/flydiff.svg.'
