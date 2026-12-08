# Starts the development capture build for a joint microphone test.
# -Cuda <dir>  directory holding cublas64_12.dll and cublasLt64_12.dll (enables GPU)
# -Cpu         force CPU for comparison
# -Cores <n>   run on only the first n logical processors, to imitate a slower PC
#              (with -Cpu and -Cores 4: roughly an older office laptop)
# Refuses to start while another VoiceWeave is running. Quit it from the tray first.
param([string]$Cuda, [switch]$Cpu, [int]$Cores = 0)
$ErrorActionPreference = 'Stop'
$projectRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$targetRoot = Join-Path $projectRoot 'src-tauri\target\capture-dev'
$exe = Join-Path $targetRoot 'debug\voiceweave.exe'
if (-not (Test-Path $exe)) { throw 'Build first: scripts/build-capture-dev.ps1' }
if (Get-Process voiceweave, VoiceWeave -ErrorAction SilentlyContinue) { throw 'VoiceWeave is already running. Quit it from the tray first.' }
if ($Cores -lt 0 -or $Cores -gt [Math]::Min([Environment]::ProcessorCount, 62)) {
    throw "-Cores must be between 1 and $([Math]::Min([Environment]::ProcessorCount, 62))"
}

# The screen and the program must come from the same build: build-capture-dev.ps1 writes
# the stamp only after both succeeded (review 2026-12, N-12).
$stamp = Join-Path $targetRoot 'dist-stamp.txt'
$index = Join-Path $projectRoot 'dist\index.html'
if (-not (Test-Path $stamp) -or -not (Test-Path $index) -or
    (Get-Content -Raw $stamp).Trim() -ne (Get-FileHash -Algorithm SHA256 $index).Hash) {
    throw 'The screen (dist) and the program are from different builds. Run scripts/build-capture-dev.ps1 again.'
}

# The debug build loads the UI from the Vite preview of dist on port 1420. A server already
# there is used only if it is this project's preview; another program is never stopped.
$listener = Get-NetTCPConnection -LocalPort 1420 -State Listen -ErrorAction SilentlyContinue | Select-Object -First 1
if ($listener) {
    $owner = Get-CimInstance Win32_Process -Filter "ProcessId = $($listener.OwningProcess)" -ErrorAction SilentlyContinue
    $ours = $owner -and $owner.CommandLine -and
        $owner.CommandLine.Contains($projectRoot) -and $owner.CommandLine.Contains('preview')
    if (-not $ours) {
        $name = if ($owner) { $owner.Name } else { 'unknown' }
        throw "Port 1420 is used by another program ($name, process $($listener.OwningProcess)), not this project's screen preview. Close it and run again."
    }
} else {
    # Minimized, not hidden: security software treats hidden PowerShell children as suspicious.
    Start-Process -WindowStyle Minimized -WorkingDirectory $projectRoot -FilePath 'npm.cmd' `
        -ArgumentList 'exec','--','vite','preview','--host','127.0.0.1','--port','1420','--strictPort'
}
# The hidden recording overlay loads its page once at startup. If the preview is not
# answering yet, the transparent overlay stays empty (invisible) for the whole session.
# Wait for the port to listen (no web request from PowerShell), then a moment for Vite.
$deadline = (Get-Date).AddSeconds(30)
while ($true) {
    if (Get-NetTCPConnection -LocalPort 1420 -State Listen -ErrorAction SilentlyContinue) {
        Start-Sleep -Milliseconds 500
        break
    }
    if ((Get-Date) -gt $deadline) { throw 'The UI preview on 127.0.0.1:1420 did not answer within 30 s' }
    Start-Sleep -Milliseconds 300
}

# What the app inherits is set only for its start and then put back, so the calling shell
# keeps its own environment and processors (review 2026-12, G-19).
$names = 'VOICEWEAVE_PYTHON', 'VOICEWEAVE_TEST_INPUT', 'VOICEWEAVE_TEST_INPUT_DELAY_MS', 'VOICEWEAVE_MODEL_DIR', 'VOICEWEAVE_CUDA_DIR', 'VOICEWEAVE_DEVICE'
$saved = @{}
foreach ($name in $names) { $saved[$name] = [Environment]::GetEnvironmentVariable($name, 'Process') }
$self = [System.Diagnostics.Process]::GetCurrentProcess()
$affinity = $self.ProcessorAffinity
try {
    $env:VOICEWEAVE_PYTHON = (Resolve-Path (Join-Path $projectRoot '.venv\Scripts\python.exe')).Path
    foreach ($name in $names | Where-Object { $_ -ne 'VOICEWEAVE_PYTHON' }) {
        Remove-Item "Env:$name" -ErrorAction SilentlyContinue
    }
    if ($Cpu) { $env:VOICEWEAVE_DEVICE = 'cpu' }
    elseif ($Cuda) { $env:VOICEWEAVE_CUDA_DIR = (Resolve-Path $Cuda).Path }
    if ($Cores -gt 0) {
        # Processes started from here inherit it: the app and its recognition worker.
        $self.ProcessorAffinity = [IntPtr]((1L -shl $Cores) - 1)
    }
    Start-Process -FilePath $exe -WorkingDirectory $projectRoot
} finally {
    $self.ProcessorAffinity = $affinity
    foreach ($name in $names) { [Environment]::SetEnvironmentVariable($name, $saved[$name], 'Process') }
}
Write-Output 'Started. Wait for the "prepared" notice / settings screen to show the device before pressing F8.'
