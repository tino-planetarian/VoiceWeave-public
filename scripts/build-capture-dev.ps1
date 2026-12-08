$ErrorActionPreference = 'Stop'
$projectRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$targetRoot = Join-Path $projectRoot 'src-tauri\target\capture-dev'
if (Get-Process voiceweave, VoiceWeave -ErrorAction SilentlyContinue) { throw 'VoiceWeave is running. Quit it from the tray before building.' }
# Written only when the screen and the program were both built; run-capture-dev.ps1
# refuses to start a mismatched pair (review 2026-12, N-12).
$stamp = Join-Path $targetRoot 'dist-stamp.txt'
Remove-Item $stamp -ErrorAction SilentlyContinue
$previousJobs = $env:CARGO_BUILD_JOBS
try {
    # The debug build shows the UI from dist (run-capture-dev.ps1 serves it), so rebuild it too.
    Push-Location $projectRoot
    try { & npm.cmd run build } finally { Pop-Location }
    if ($LASTEXITCODE -ne 0) { throw 'Frontend build failed' }
    $env:CARGO_BUILD_JOBS = '1'
    & cargo build --offline --manifest-path (Join-Path $projectRoot 'src-tauri\Cargo.toml') `
        --features experimental-audio --bin voiceweave --target-dir $targetRoot
    if ($LASTEXITCODE -ne 0) { throw 'Capture development build failed' }
    (Get-FileHash -Algorithm SHA256 (Join-Path $projectRoot 'dist\index.html')).Hash |
        Set-Content -Encoding ascii $stamp
    Write-Output (Join-Path $targetRoot 'debug\voiceweave.exe')
} finally {
    $env:CARGO_BUILD_JOBS = $previousJobs
}
