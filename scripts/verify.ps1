$ErrorActionPreference = 'Stop'
$projectRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
Set-Location -LiteralPath $projectRoot
# The diagnostics' TypeScript types are written from the Rust ones first, so the
# type check below sees a change on either side (src/shared/bindings, ts-rs).
& cargo test --manifest-path src-tauri/Cargo.toml --lib export_bindings
if ($LASTEXITCODE -ne 0) { throw 'TypeScript types from Rust could not be written' }
& npm.cmd run typecheck
if ($LASTEXITCODE -ne 0) { throw 'TypeScript check failed' }
& node --test scripts/test-diagnostics-ui.cjs scripts/test-gpu-ui.cjs scripts/test-model-ui.cjs scripts/test-microphone-ui.cjs scripts/test-dictionary-ui.cjs scripts/test-shortcut-ui.cjs scripts/test-polish-ui.cjs scripts/test-settings-merge.cjs
if ($LASTEXITCODE -ne 0) { throw 'Diagnostics UI tests failed' }
& npm.cmd run build
if ($LASTEXITCODE -ne 0) { throw 'Frontend build failed' }
& cargo fmt --manifest-path src-tauri/Cargo.toml -- --check
if ($LASTEXITCODE -ne 0) { throw 'Rust format check failed' }
& cargo test --manifest-path src-tauri/Cargo.toml
if ($LASTEXITCODE -ne 0) { throw 'Rust tests failed' }
# The build without the audio feature broke unnoticed once (review 2026-12, G-02).
& cargo test --manifest-path src-tauri/Cargo.toml --no-default-features --lib
if ($LASTEXITCODE -ne 0) { throw 'Rust tests without the audio feature failed' }
$python = Join-Path $projectRoot '.venv\Scripts\python.exe'
if (Test-Path -LiteralPath $python) {
    & $python -m pytest worker/tests
    if ($LASTEXITCODE -ne 0) { throw 'Worker tests failed' }
} else { Write-Output 'Worker tests skipped: .venv does not exist' }
