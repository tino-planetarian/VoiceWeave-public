$ErrorActionPreference = 'Stop'
$projectRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$targetRoot = Join-Path $projectRoot 'src-tauri\target\capture-dev'
if (Get-Process voiceweave, VoiceWeave -ErrorAction SilentlyContinue) { throw 'VoiceWeave is running. Quit it from the tray before building.' }
# Written only when the screen and the program were both built; run-capture-dev.ps1
# refuses to start a mismatched pair (review 2026-12, N-12).
$stamp = Join-Path $targetRoot 'dist-stamp.txt'
Remove-Item $stamp -ErrorAction SilentlyContinue
# One hash over every file of dist (path and content), not only its entry page (review
# 2026-12-09, C2-08). The same function is in run-capture-dev.ps1.
function Get-DistStamp([string]$dist) {
    $root = (Resolve-Path $dist).Path.TrimEnd('\') + '\'
    $lines = Get-ChildItem -LiteralPath $dist -Recurse -File | Sort-Object FullName | ForEach-Object {
        $_.FullName.Substring($root.Length).Replace('\', '/') + ' ' + (Get-FileHash -Algorithm SHA256 -LiteralPath $_.FullName).Hash
    }
    $bytes = [Text.Encoding]::UTF8.GetBytes(($lines -join "`n"))
    $sha = [Security.Cryptography.SHA256]::Create()
    try { return ([BitConverter]::ToString($sha.ComputeHash($bytes))).Replace('-', '') } finally { $sha.Dispose() }
}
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
    Get-DistStamp (Join-Path $projectRoot 'dist') | Set-Content -Encoding ascii $stamp
    Write-Output (Join-Path $targetRoot 'debug\voiceweave.exe')
} finally {
    $env:CARGO_BUILD_JOBS = $previousJobs
}
