param(
    [string]$Baseline = '',
    [string]$UiBaseline = '',
    [switch]$UpdateBaseline,
    [switch]$SkipBuild,
    [switch]$SkipGui
)
$ErrorActionPreference = 'Stop'
$workspacePath = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
Set-Location -LiteralPath $workspacePath
$env:CARGO_HOME = Join-Path $workspacePath '.cargo-home'
$env:FLYDIFF_CONFIG_DIR = Join-Path $workspacePath 'artifacts\config'

function Invoke-Checked {
    param([string]$Program, [string[]]$Arguments)
    & $Program @Arguments
    if ($LASTEXITCODE -ne 0) { throw "$Program failed with exit code $LASTEXITCODE" }
}

if (!$SkipBuild) {
    Invoke-Checked -Program cargo -Arguments @('fmt', '--all', '--', '--check')
    Invoke-Checked -Program cargo -Arguments @('clippy', '--locked', '--offline', '--all-targets', '--', '-D', 'warnings')
    Invoke-Checked -Program cargo -Arguments @('test', '--locked', '--offline', '--all-targets')
    Invoke-Checked -Program cargo -Arguments @('build', '--locked', '--offline', '--release', '--bins')
}

& (Join-Path $PSScriptRoot 'test-brand.ps1')

# Editors can run Cargo checks independently. Do not benchmark while those builds
# compete for CPU, memory bandwidth, or the workspace artifact lock.
$quietTimer = [Diagnostics.Stopwatch]::StartNew()
$quietSamples = 0
while ($quietSamples -lt 3 -and $quietTimer.Elapsed.TotalSeconds -lt 90) {
    $backgroundBuilds = @(Get-Process cargo,rustc -ErrorAction SilentlyContinue)
    if ($backgroundBuilds.Count -eq 0) { $quietSamples++ } else { $quietSamples = 0 }
    Start-Sleep -Milliseconds 500
}
if ($quietSamples -lt 3) { throw 'Background Rust builds are still active. Run performance checks once those builds finish.' }
# Let newly generated artifact scanning settle before wall-clock measurements.
Start-Sleep -Seconds 10

New-Item -ItemType Directory -Force -Path artifacts | Out-Null
$performanceArguments = @('--out', 'artifacts\perf-current.json', '--repeats', '21')
if ($Baseline) { $performanceArguments += @('--baseline', $Baseline) }
if ($UpdateBaseline) {
    if (!$Baseline) { throw 'Specify -Baseline PATH together with -UpdateBaseline.' }
    # A baseline is an explicit, reviewed operation. Never update it following a failure.
    $performanceArguments = @('--out', 'artifacts\perf-current.json', '--repeats', '21', '--update-baseline', $Baseline)
}
Invoke-Checked -Program '.\target\release\perf.exe' -Arguments $performanceArguments
if (!$SkipGui) { & (Join-Path $PSScriptRoot 'test-ui.ps1') -Baseline $UiBaseline }
Write-Host 'All correctness, lint, and performance checks passed.'
