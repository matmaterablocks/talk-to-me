# Talk To Me installer. Start it by double-clicking "Install Talk To Me.cmd" in the extracted folder.
# Installs into %USERPROFILE%\TalkToMe (no admin needed), adds Startup, Start menu and Desktop
# shortcuts, and launches the app. Running it again updates an install and keeps config.json.
$ErrorActionPreference = "Continue"   # pip and the model download write progress to stderr
$env:PIP_DISABLE_PIP_VERSION_CHECK = "1"
$env:HF_HUB_DISABLE_PROGRESS_BARS = "1"
$env:HF_HUB_DISABLE_SYMLINKS_WARNING = "1"

$src = Split-Path -Parent $MyInvocation.MyCommand.Path
$dest = Join-Path $env:USERPROFILE "TalkToMe"
New-Item -ItemType Directory -Force -Path $dest | Out-Null
$logFile = Join-Path $dest "install.log"
try { Start-Transcript -Path $logFile -Force | Out-Null } catch {}

function Step($text) { Write-Host ""; Write-Host "==> $text" -ForegroundColor Cyan }
function Fail($text) {
    Write-Host ""
    Write-Host "Install stopped: $text" -ForegroundColor Red
    Write-Host "Details are in $logFile"
    try { Stop-Transcript | Out-Null } catch {}
    exit 1
}
# Runs a program, shows its output (and keeps it in install.log), returns its exit code.
function Run([string]$exe, [string[]]$argv) {
    & $exe @argv 2>&1 | ForEach-Object { Write-Host "    $_" }
    return $LASTEXITCODE
}
# Returns "3.x" if this Python is a version Talk To Me supports, otherwise $null.
function Test-Python([string]$exe, [string[]]$pre) {
    try {
        $v = & $exe @pre -c "import sys; print('%d.%d' % sys.version_info[:2])" 2>$null | Select-Object -Last 1
        if ($LASTEXITCODE -eq 0 -and "$v".Trim() -match '^3\.1[0-3]$') { return "$v".Trim() }
    } catch {}
    return $null
}
function Find-Python {
    $launchers = @("py", "$env:LOCALAPPDATA\Programs\Python\Launcher\py.exe", "$env:SystemRoot\py.exe")
    foreach ($ver in "3.12", "3.11", "3.13", "3.10") {
        foreach ($l in $launchers) {
            if ((Get-Command $l -ErrorAction SilentlyContinue) -and (Test-Python $l @("-$ver"))) {
                return @{ Exe = $l; Pre = @("-$ver"); Ver = $ver }
            }
        }
        $n = $ver.Replace(".", "")
        foreach ($exe in "$env:LOCALAPPDATA\Programs\Python\Python$n\python.exe", "$env:ProgramFiles\Python$n\python.exe") {
            if ((Test-Path $exe) -and (Test-Python $exe @())) { return @{ Exe = $exe; Pre = @(); Ver = $ver } }
        }
    }
    $v = Test-Python "python" @()
    if ($v) { return @{ Exe = "python"; Pre = @(); Ver = $v } }
    return $null
}

Write-Host "Installing Talk To Me into $dest"

# 1. Files ---------------------------------------------------------------------------------------
$files = "talktome.py", "read_aloud_scripts.py", "updater.py", "VERSION", "requirements.txt", "requirements-gpu.txt", "download_model.py", "talktome.ico"
foreach ($f in $files) {
    if (-not (Test-Path (Join-Path $src $f))) {
        Fail "$f is missing. Extract the whole zip first (right-click it > Extract All), then double-click Install Talk To Me in the extracted folder."
    }
}
Get-ChildItem -Path $src -File | Unblock-File -ErrorAction SilentlyContinue   # clear "downloaded from the internet" marks

# Stop a running copy so its files can be replaced.
Get-CimInstance Win32_Process -Filter "Name='pythonw.exe' OR Name='python.exe' OR Name='TalkToMe.exe'" -ErrorAction SilentlyContinue |
    Where-Object { $_.CommandLine -like "*talktome.py*" } |
    ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }
foreach ($f in $files) { Copy-Item -Force (Join-Path $src $f) $dest }
# TalkToMe.exe: small launcher so Windows shows "Talk To Me" (not "Python") using the microphone.
# Release zips include it; a plain copy of the source code doesn't, and then pythonw.exe is used as before.
$launcherSrc = Join-Path $src "TalkToMe.exe"
if (Test-Path $launcherSrc) { Copy-Item -Force $launcherSrc $dest }
Remove-Item -Recurse -Force (Join-Path $dest "update") -ErrorAction SilentlyContinue   # a half-finished self-update
if (Test-Path (Join-Path $dest "config.json")) { Write-Host "Keeping your existing settings (config.json)." }
else { Set-Content -Path (Join-Path $dest "config.json") -Value '{ "auto_update": false }' -Encoding ascii }  # new install: ask before updating

# 2. Python --------------------------------------------------------------------------------------
$venv = Join-Path $dest "venv"
$py = Join-Path $venv "Scripts\python.exe"
$pyw = Join-Path $venv "Scripts\pythonw.exe"
if ((Test-Path $py) -and -not (Test-Python $py @())) {
    Write-Host "The old Python environment no longer works; rebuilding it."
    Remove-Item -Recurse -Force $venv -ErrorAction SilentlyContinue
}
if (-not (Test-Path $py)) {
    Step "Checking for Python"
    $found = Find-Python
    if (-not $found) {
        Write-Host "Talk To Me needs Python 3.12, which isn't installed."
        if (Get-Command winget -ErrorAction SilentlyContinue) {
            $answer = Read-Host "Install Python 3.12 now, for your account only (no admin needed)? [Y/n]"
            if ($answer -match '^\s*n') { Fail "Python 3.12 is needed. Install it from https://www.python.org/downloads/ and run the installer again." }
            Run "winget" @("install", "--id", "Python.Python.3.12", "-e", "--scope", "user", "--silent",
                "--accept-package-agreements", "--accept-source-agreements") | Out-Null
            $found = Find-Python
        }
        if (-not $found) {
            Start-Process "https://www.python.org/downloads/windows/"
            Fail "Couldn't install Python automatically. A download page has opened: install Python 3.12 (tick 'Add python.exe to PATH'), then run the installer again."
        }
    }
    Write-Host "Using Python $($found.Ver)."
    Step "Creating Talk To Me's own Python environment"
    $rc = Run $found.Exe ($found.Pre + @("-m", "venv", $venv))
    if ($rc -ne 0 -or -not (Test-Path $py)) { Fail "Couldn't create the Python environment in $venv." }
}

# 3. Packages ------------------------------------------------------------------------------------
$gpu = $false
$smi = Get-Command nvidia-smi -ErrorAction SilentlyContinue
if ($smi) { & $smi.Source -L 2>$null | Out-Null; $gpu = ($LASTEXITCODE -eq 0) }
if (-not $gpu) { $gpu = [bool](Get-CimInstance Win32_VideoController -ErrorAction SilentlyContinue | Where-Object { $_.Name -like "*NVIDIA*" }) }

Step "Installing packages (a few minutes the first time)"
Run $py @("-m", "pip", "install", "--upgrade", "pip", "-q") | Out-Null
$rc = Run $py @("-m", "pip", "install", "-r", (Join-Path $dest "requirements.txt"), "-q")
if ($rc -ne 0) { Fail "Couldn't download the Python packages. Check your internet connection. On a company network, a proxy or firewall may be blocking pypi.org." }
if ($gpu) {
    Write-Host "NVIDIA graphics found: installing GPU support (about 1 GB the first time)."
    $rc = Run $py @("-m", "pip", "install", "-r", (Join-Path $dest "requirements-gpu.txt"), "-q")
    if ($rc -ne 0) { Write-Host "GPU support didn't install, so Talk To Me will run on the CPU (slower)." -ForegroundColor Yellow; $gpu = $false }
} else {
    Write-Host "No NVIDIA graphics found: Talk To Me will run on the CPU with smaller, faster speech models." -ForegroundColor Yellow
}

# 4. Speech models -------------------------------------------------------------------------------
Step "Downloading the speech models (up to 2 GB the first time; this can take several minutes)"
$dlArgs = @((Join-Path $dest "download_model.py"))
if (-not $gpu) { $dlArgs += "--cpu" }
$rc = Run $py $dlArgs
if ($rc -ne 0) { Fail "Couldn't download the speech models. Check your internet connection (huggingface.co must be reachable)." }

# 5. Shortcuts: Startup (runs at sign-in), Start menu and Desktop. Opening one while the app runs restarts it.
Step "Adding shortcuts"
$run = $pyw
if (Test-Path (Join-Path $dest "TalkToMe.exe")) {
    # Lives beside python.exe so Python finds the venv by itself (see packaging/launcher/launcher.c).
    $run = Join-Path $venv "Scripts\TalkToMe.exe"
    Copy-Item -Force (Join-Path $dest "TalkToMe.exe") $run
}
$ws = New-Object -ComObject WScript.Shell
foreach ($folder in "Startup", "Programs", "Desktop") {
    $s = $ws.CreateShortcut((Join-Path ([Environment]::GetFolderPath($folder)) "Talk To Me.lnk"))
    $s.TargetPath = $run
    $s.Arguments = "`"$dest\talktome.py`""
    $s.WorkingDirectory = $dest
    $s.IconLocation = "$dest\talktome.ico,0"
    $s.Description = "Start or restart Talk To Me (push-to-talk dictation)"
    $s.Save()
}

# 6. Launch --------------------------------------------------------------------------------------
Start-Process -FilePath $run -ArgumentList "`"$dest\talktome.py`"" -WorkingDirectory $dest
Write-Host ""
Write-Host "Talk To Me is installed and starting (a mic icon appears in the system tray)." -ForegroundColor Green
Write-Host "Hold Ctrl+Win, speak, and let go: the text is typed where your cursor is."
Write-Host "Settings: $dest\config.json    Log: $dest\talktome.log"
try { Stop-Transcript | Out-Null } catch {}
exit 0
