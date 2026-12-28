# One-run setup for NEXUS OS from source on Windows.
# Installs Rust, the C++ build tools (for SQLite), Node.js if missing,
# builds the dashboard and the program, then starts NEXUS.
# Run from PowerShell:  powershell -ExecutionPolicy Bypass -File scripts\setup-windows.ps1
# Optional: -NoStart  (install and build only)  -Port 7871  (default 7871, avoids an installed NEXUS on 7870)

param(
    [switch]$NoStart,
    [int]$Port = 7871
)

$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
Set-Location $repo

function Write-Step($text) { Write-Host "`n==> $text" -ForegroundColor Cyan }

function Refresh-Path {
    $env:Path = [Environment]::GetEnvironmentVariable('Path', 'Machine') + ';' + [Environment]::GetEnvironmentVariable('Path', 'User') + ';' + "$env:USERPROFILE\.cargo\bin"
}

function Has-Command($name) { [bool](Get-Command $name -ErrorAction SilentlyContinue) }

if (-not (Has-Command winget)) { throw 'winget is required (Windows 10 1809+ / App Installer). Install it from the Microsoft Store and run again.' }

# 1. Visual Studio Build Tools with the C++ workload (needed to link Rust and compile SQLite)
Write-Step 'Checking C++ build tools'
$vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
$hasVc = (Test-Path $vswhere) -and (& $vswhere -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath)
if (-not $hasVc) {
    winget install --id Microsoft.VisualStudio.2022.BuildTools -e --silent --accept-package-agreements --accept-source-agreements `
        --override '--quiet --wait --norestart --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended'
} else { Write-Host 'already installed' }

# 2. Rust (rustup, stable toolchain)
Write-Step 'Checking Rust'
Refresh-Path
if (-not (Has-Command rustup)) {
    winget install --id Rustlang.Rustup -e --silent --accept-package-agreements --accept-source-agreements
    Refresh-Path
}
if (-not (Has-Command rustup)) { throw 'rustup was installed but is not on PATH yet. Open a new PowerShell window and run this script again.' }
rustup toolchain install stable --profile minimal -c rustfmt -c clippy
rustup default stable

# 3. Node.js 22+
Write-Step 'Checking Node.js'
$nodeOk = (Has-Command node) -and ([int]((node -p 'process.versions.node').Split('.')[0]) -ge 22)
if (-not $nodeOk) {
    winget install --id OpenJS.NodeJS.LTS -e --silent --accept-package-agreements --accept-source-agreements
    Refresh-Path
}

# 4. Dashboard (embedded into the program)
Write-Step 'Installing and building the dashboard'
Push-Location (Join-Path $repo 'apps\dashboard')
npm ci
npm run build
Pop-Location

# 5. The program
Write-Step 'Building NEXUS (release)'
cargo build --release -p nexus-cli
$exe = Join-Path $repo 'target\release\nexus.exe'
if (-not (Test-Path $exe)) { throw "Build finished but $exe is missing." }
Write-Host "Built: $exe" -ForegroundColor Green

if ($NoStart) { Write-Host 'Done. Start later with the command below.'; exit 0 }

# 6. Start with a separate data folder, so the installed app's data is untouched.
# The port is set in config.toml of that folder (created once, if missing).
Write-Step "Starting NEXUS on port $Port"
$data = Join-Path $repo 'data'
New-Item -ItemType Directory -Force -Path $data | Out-Null
$config = Join-Path $data 'config.toml'
if (-not (Test-Path $config)) {
    "[server]`nhost = `"127.0.0.1`"`nport = $Port`n" | Set-Content -Encoding utf8 $config
}
Write-Host "Data folder: $data"
Write-Host "Dashboard:   http://127.0.0.1:$Port  (the setup link with the one-time code is printed below)"
Write-Host 'Keep this window open. Ctrl+C stops NEXUS.'
& $exe --data-dir $data serve --no-open
