# Builds the NSIS installer without the Windows user name in the program, then checks it.
# Rust embeds source paths (for example C:\Users\<name>\.cargo\registry\...) in the
# program; --remap-path-prefix rewrites them (the profile and this project's folder).
# Then scripts/check-distribution.py searches the program, the bundled worker and the
# unpacked installer (needs 7-Zip); it fails if the name or the folder is still found.
# Rebuild the worker first when it changed: scripts/build-worker.ps1.
# Quit VoiceWeave before running this.
param([int]$Jobs = 2)
$ErrorActionPreference = 'Stop'
$projectRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
if (Get-Process voiceweave, VoiceWeave -ErrorAction SilentlyContinue) { throw 'VoiceWeave is running. Quit it from the tray first.' }

$previous = @{ RUSTFLAGS = $env:RUSTFLAGS; CARGO_BUILD_JOBS = $env:CARGO_BUILD_JOBS }
try {
    # RUSTFLAGS is split at spaces, so a path with one cannot be remapped this way.
    foreach ($path in @($env:USERPROFILE, $projectRoot)) {
        if ($path.Contains(' ')) { throw 'A path with a space cannot be remapped. Rename the folder or build by hand.' }
    }
    $remap = "--remap-path-prefix=$($env:USERPROFILE)=C:\Users\user --remap-path-prefix=$projectRoot=voiceweave"
    # Keep flags already set (review 2026-12, G-12).
    $env:RUSTFLAGS = (@($previous.RUSTFLAGS, $remap) | Where-Object { $_ }) -join ' '
    $env:CARGO_BUILD_JOBS = "$Jobs"
    Push-Location $projectRoot
    try { & npm.cmd run tauri -- build --bundles nsis } finally { Pop-Location }
    if ($LASTEXITCODE -ne 0) { throw 'Installer build failed' }
} finally {
    $env:RUSTFLAGS = $previous.RUSTFLAGS
    $env:CARGO_BUILD_JOBS = $previous.CARGO_BUILD_JOBS
}

$version = (Get-Content (Join-Path $projectRoot 'package.json') -Raw | ConvertFrom-Json).version
$installer = Join-Path $projectRoot "src-tauri\target\release\bundle\nsis\VoiceWeave_${version}_x64-setup.exe"
& python (Join-Path $projectRoot 'scripts\check-distribution.py') `
    (Join-Path $projectRoot 'src-tauri\target\release\voiceweave.exe') `
    (Join-Path $projectRoot 'src-tauri\resources\stt') `
    --installer $installer
if ($LASTEXITCODE -ne 0) { throw 'The user name or the development folder is in the build. Do not publish this installer.' }
Write-Output $installer
