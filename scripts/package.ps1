param([switch]$SkipBuild)
$ErrorActionPreference = 'Stop'
$workspacePath = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
Set-Location -LiteralPath $workspacePath
$env:CARGO_HOME = Join-Path $workspacePath '.cargo-home'
if (!$SkipBuild) {
    cargo build --locked --offline --release --bin flydiff
    if ($LASTEXITCODE -ne 0) { throw 'Release build failed.' }
}
& (Join-Path $PSScriptRoot 'test-brand.ps1')
$packagePath = Join-Path $workspacePath 'artifacts\flydiff-windows-x86_64'
New-Item -ItemType Directory -Force -Path $packagePath | Out-Null
Copy-Item -LiteralPath target\release\flydiff.exe -Destination $packagePath
Copy-Item -LiteralPath README.md, LICENSE -Destination $packagePath
Copy-Item -LiteralPath docs -Destination $packagePath -Recurse -Force
Copy-Item -LiteralPath assets/flydiff.svg, assets/flydiff.ico -Destination $packagePath
$metadataText = cargo metadata --locked --offline --format-version 1
if ($LASTEXITCODE -ne 0) { throw 'Could not read dependency metadata.' }
$metadata = $metadataText | ConvertFrom-Json
$notices = New-Object System.Text.StringBuilder
[void]$notices.AppendLine('Third-party dependencies and license notices')
[void]$notices.AppendLine('Source packages are available at https://crates.io and their listed repositories.')
foreach ($dependency in ($metadata.packages | Sort-Object name,version)) {
    if ($dependency.name -eq 'flydiff') { continue }
    [void]$notices.AppendLine("`n--- $($dependency.name) $($dependency.version) ---")
    [void]$notices.AppendLine("License: $($dependency.license)")
    [void]$notices.AppendLine("Repository: $($dependency.repository)")
    $dependencyPath = Split-Path -Parent $dependency.manifest_path
    $licenseFiles = Get-ChildItem -LiteralPath $dependencyPath -File | Where-Object { $_.Name -match '^(LICENSE|LICENCE|COPYING|NOTICE)([.-].*)?$' }
    foreach ($licenseFile in $licenseFiles) {
        [void]$notices.AppendLine("`n$($licenseFile.Name):")
        [void]$notices.AppendLine([IO.File]::ReadAllText($licenseFile.FullName))
    }
}
[IO.File]::WriteAllText((Join-Path $packagePath 'THIRD_PARTY_NOTICES.txt'), $notices.ToString())
$zipPath = Join-Path $workspacePath 'artifacts\flydiff-windows-x86_64.zip'
Compress-Archive -Path (Join-Path $packagePath '*') -DestinationPath $zipPath -Force
Get-FileHash -Algorithm SHA256 -LiteralPath (Join-Path $packagePath 'flydiff.exe'), $zipPath | Format-Table -AutoSize
Write-Host "Portable package: $zipPath"
