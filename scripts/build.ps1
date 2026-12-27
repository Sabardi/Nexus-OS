# Build the dashboard and the nexus program. Changes nothing outside this folder.
$ErrorActionPreference = 'Stop'
function Invoke-Checked([scriptblock]$Command) {
    & $Command
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}
Push-Location (Join-Path $PSScriptRoot '..')
try {
    Push-Location apps/dashboard
    try {
        Invoke-Checked { npm ci }
        Invoke-Checked { npm run build }
    } finally { Pop-Location }
    Invoke-Checked { cargo build --release --locked }
    Write-Host 'Done: target\release\nexus.exe'
} finally { Pop-Location }
