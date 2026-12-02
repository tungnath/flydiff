param([int]$Runs = 5, [int]$LargeLines = 1000000, [string]$Baseline = '')
$ErrorActionPreference = 'Stop'
$workspacePath = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
Set-Location -LiteralPath $workspacePath
$artifactPath = Join-Path $workspacePath 'artifacts'
New-Item -ItemType Directory -Force -Path $artifactPath | Out-Null
$appPath = Join-Path $workspacePath 'target\release\flydiff.exe'
$samples = @()

function Run-Ui {
    param([string]$Name, [string[]]$InputPaths, [string[]]$Flags = @(), [switch]$Edit)
    $reportPath = Join-Path $artifactPath "$Name.json"
    if (Test-Path -LiteralPath $reportPath) { Remove-Item -LiteralPath $reportPath }
    # These generated paths contain no quotes. Start-Process receives intentional quoted arguments.
    $smokeFlag = if ($Edit) { '--edit-smoke' } else { '--smoke' }
    $arguments = @($smokeFlag, ('"' + $reportPath + '"'), '--frames', '120') + $Flags
    foreach ($inputPath in $InputPaths) { $arguments += ('"' + $inputPath + '"') }
    $timer = [Diagnostics.Stopwatch]::StartNew()
    $process = Start-Process -FilePath $appPath -ArgumentList $arguments -WindowStyle Hidden -PassThru
    $peakPrivate = 0L
    $peakWorking = 0L
    while (!$process.HasExited -and $timer.Elapsed.TotalSeconds -lt 100) {
        $process.Refresh()
        if (!$process.HasExited) {
            $peakPrivate = [Math]::Max($peakPrivate, $process.PrivateMemorySize64)
            $peakWorking = [Math]::Max($peakWorking, $process.WorkingSet64)
        }
        Start-Sleep -Milliseconds 30
    }
    if (!$process.HasExited) { $process.Kill(); throw "$Name exceeded the UI smoke timeout." }
    if ($process.ExitCode -ne 0 -or !(Test-Path -LiteralPath $reportPath)) { throw "$Name failed or did not write a report. Exit: $($process.ExitCode)" }
    $report = Get-Content -LiteralPath $reportPath -Raw | ConvertFrom-Json
    if ($report.error -or $report.timed_out -or $report.frames -lt 120) { throw "$Name failed: $($report | ConvertTo-Json -Compress)" }
    if ($report.frame_p95_ms -gt 16.67) { throw "$Name exceeded the 60 FPS UI CPU budget: $($report.frame_p95_ms) ms" }
    if ($report.max_visible_rows -gt 100) { throw "$Name laid out too many rows: $($report.max_visible_rows)" }
    if ($report.selector_height -ne 88 -or $report.selector_overflow) { throw "$Name did not fit the shared 88 px selector area." }
    if ($Edit) {
        if (!$report.edit_verified -or $report.edit_events -ne 240) { throw "$Name lost or misrouted editor input." }
        if ($report.edit_frame_p95_ms -gt 16.67) { throw "$Name exceeded the editing frame CPU budget: $($report.edit_frame_p95_ms) ms" }
        if (($report.paste_frame_ms | Measure-Object -Maximum).Maximum -gt 100) { throw "$Name exceeded the 100 ms paste frame budget." }
        Write-Host ("{0}: 240 input events verified; editing frame p95 {1:N3} ms; paste frames {2} ms" -f $Name, $report.edit_frame_p95_ms, ($report.paste_frame_ms -join ', '))
    }
    if (!(Test-Path -LiteralPath ([IO.Path]::ChangeExtension($reportPath, 'png')))) { throw "$Name failed to capture a rendered screenshot." }
    $report | Add-Member -NotePropertyName peak_private_mb -NotePropertyValue ([Math]::Round($peakPrivate / 1MB, 2))
    $report | Add-Member -NotePropertyName peak_working_mb -NotePropertyValue ([Math]::Round($peakWorking / 1MB, 2))
    $report | Add-Member -NotePropertyName name -NotePropertyValue $Name
    $report | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $reportPath -Encoding UTF8
    Write-Host ("{0}: first frame {1:N1} ms; frame p95 {2:N3} ms; peak private {3:N1} MB" -f $Name, $report.first_frame_ms, $report.frame_p95_ms, $report.peak_private_mb)
    return $report
}

for ($run = 0; $run -lt $Runs; $run++) { $samples += Run-Ui -Name "startup-$run" -InputPaths @() }
$startup = @($samples | ForEach-Object { $_.first_frame_ms } | Sort-Object)
$medianStartup = $startup[[int][Math]::Floor($startup.Count / 2)]
if ($medianStartup -gt 700) { throw "Median startup exceeded 700 ms: $medianStartup" }

$leftPath = Join-Path $artifactPath 'million-left.txt'
$rightPath = Join-Path $artifactPath 'million-right.txt'
$utf8 = New-Object System.Text.UTF8Encoding($false)
$leftWriter = New-Object System.IO.StreamWriter($leftPath, $false, $utf8)
$rightWriter = New-Object System.IO.StreamWriter($rightPath, $false, $utf8)
try {
    for ($line = 0; $line -lt $LargeLines; $line++) {
        $leftWriter.WriteLine(('let value_{0:D7} = {0}; // source' -f $line))
        $value = if ($line % 997 -eq 0) { $line + 1 } else { $line }
        $rightWriter.WriteLine(('let value_{0:D7} = {1}; // source' -f $line, $value))
    }
} finally { $leftWriter.Dispose(); $rightWriter.Dispose() }
$samples += Run-Ui -Name 'million-lines' -InputPaths @($leftPath, $rightPath)
$samples += Run-Ui -Name 'million-lines-light' -InputPaths @($leftPath, $rightPath) -Flags @('--light')
$samples += Run-Ui -Name 'edit-million-lines' -InputPaths @($leftPath, $rightPath) -Edit
$samples += Run-Ui -Name 'paste-variants-light' -InputPaths @() -Flags @('--light') -Edit
$folderLeft = Join-Path $artifactPath 'folder-left'
$folderRight = Join-Path $artifactPath 'folder-right'
New-Item -ItemType Directory -Force -Path $folderLeft, $folderRight | Out-Null
for ($entry = 0; $entry -lt 200; $entry++) {
    [IO.File]::WriteAllText((Join-Path $folderLeft "$entry.txt"), "left-$entry", $utf8)
    [IO.File]::WriteAllText((Join-Path $folderRight "$entry.txt"), "right-$entry", $utf8)
}
$folderReport = Run-Ui -Name 'folder-view' -InputPaths @($folderLeft, $folderRight) -Flags @('--folder')
if ($folderReport.view -ne 'folders') { throw 'Folder smoke opened the wrong view.' }
$samples += $folderReport
$samples += Run-Ui -Name 'folder-view-light' -InputPaths @($folderLeft, $folderRight) -Flags @('--folder', '--light')
$basePath = Join-Path $artifactPath 'merge-base.txt'
$localPath = Join-Path $artifactPath 'merge-local.txt'
$remotePath = Join-Path $artifactPath 'merge-remote.txt'
[IO.File]::WriteAllText($basePath, "a`nb`nc`n", $utf8)
[IO.File]::WriteAllText($localPath, "a`nLOCAL`nc`n", $utf8)
[IO.File]::WriteAllText($remotePath, "a`nREMOTE`nc`n", $utf8)
$mergeReport = Run-Ui -Name 'merge-view' -InputPaths @($basePath, $localPath, $remotePath) -Flags @('--merge')
if ($mergeReport.view -ne 'merge' -or $mergeReport.conflicts -ne 1) { throw 'Merge smoke did not render the expected conflict.' }
$samples += $mergeReport
$samples += Run-Ui -Name 'merge-view-light' -InputPaths @($basePath, $localPath, $remotePath) -Flags @('--merge', '--light')
$selectorBottoms = @($samples | ForEach-Object { $_.selector_bottom } | Sort-Object -Unique)
if ($selectorBottoms.Count -ne 1) { throw "Selector bottoms differ between native views: $($selectorBottoms -join ', ')" }
$samples | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $artifactPath 'ui-summary.json') -Encoding UTF8
$idleReportPath = Join-Path $artifactPath 'idle-native.json'
$readyPath = [IO.Path]::ChangeExtension($idleReportPath, 'ready')
if (Test-Path -LiteralPath $readyPath) { Remove-Item -LiteralPath $readyPath }
$idleProcess = Start-Process -FilePath $appPath -ArgumentList @('--idle-smoke', ('"' + $idleReportPath + '"')) -WindowStyle Hidden -PassThru
$idleTimeout = [Diagnostics.Stopwatch]::StartNew()
while (!(Test-Path -LiteralPath $readyPath) -and !$idleProcess.HasExited -and $idleTimeout.Elapsed.TotalSeconds -lt 20) { Start-Sleep -Milliseconds 30 }
if (!(Test-Path -LiteralPath $readyPath)) { if (!$idleProcess.HasExited) { $idleProcess.Kill() }; throw 'Idle measurement did not become ready.' }
Start-Sleep -Seconds 1
$idleProcess.Refresh()
$cpuBefore = $idleProcess.TotalProcessorTime.TotalMilliseconds
$idleTimer = [Diagnostics.Stopwatch]::StartNew()
Start-Sleep -Seconds 10
$idleProcess.Refresh()
$idleCpu = ($idleProcess.TotalProcessorTime.TotalMilliseconds - $cpuBefore) / $idleTimer.Elapsed.TotalMilliseconds * 100
$measuredIdleSeconds = $idleTimer.Elapsed.TotalSeconds
$idleMemory = $idleProcess.PrivateMemorySize64 / 1MB
if (!$idleProcess.WaitForExit(10000)) { $idleProcess.Kill(); throw 'Idle measurement did not finish.' }
$idle = @{ cpu_percent_one_core = $idleCpu; private_mb = $idleMemory; sample_seconds = $measuredIdleSeconds }
$idle | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $artifactPath 'idle-process.json') -Encoding UTF8
if ($idleCpu -gt 0.5) { throw "Idle CPU exceeded 0.5% of one logical core: $idleCpu" }
if ($idleMemory -gt 60) { throw "Idle private memory exceeded 60 MB: $idleMemory" }
if ($Baseline) {
    $previous = Get-Content -LiteralPath $Baseline -Raw | ConvertFrom-Json
    if ($previous.processor -ne $env:PROCESSOR_IDENTIFIER) { throw 'UI baseline CPU differs from this machine.' }
    $oldStartup = @($previous.runs | Where-Object { $_.name -like 'startup-*' } | ForEach-Object { $_.first_frame_ms } | Sort-Object)
    $oldMedian = $oldStartup[[int][Math]::Floor($oldStartup.Count / 2)]
    if ($medianStartup -gt $oldMedian * 1.25 + 50) { throw "Startup median regressed: $oldMedian -> $medianStartup ms" }
    foreach ($sample in $samples) {
        $old = $previous.runs | Where-Object { $_.name -eq $sample.name }
        if ($old -and $sample.frame_p95_ms -gt $old.frame_p95_ms * 1.5 + 1) {
            throw "UI frame p95 regressed in $($sample.name): $($old.frame_p95_ms) -> $($sample.frame_p95_ms) ms"
        }
    }
    if ($idleMemory -gt $previous.idle.private_mb + 10) { throw "Idle memory regressed: $($previous.idle.private_mb) -> $idleMemory MB" }
    Write-Host 'UI startup, frame time, and idle memory baseline regression gates passed.'
}
Write-Host ("Idle: {0:N3}% of one logical core; private memory {1:N1} MB" -f $idleCpu, $idleMemory)
if ((Get-Item -LiteralPath $appPath).Length -gt 20MB) { throw 'Executable exceeded the 20 MB size budget.' }
Write-Host 'Native UI startup, rendering, virtualization, and memory gates passed.'
