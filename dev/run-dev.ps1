# Try the launcher with the development server list, without touching real user data.
#
#   pwsh -File dev/run-dev.ps1            # uses the last release build
#   pwsh -File dev/run-dev.ps1 -Build     # builds first (cargo build --release -p dl-app)
#
# - Copies the executable to a temporary folder (so the next build is not locked).
# - Keeps launcher data in a temporary folder (DL_DATA_DIR), never in the real one.
# - Points the launcher at dev/distribution.json (DL_DISTRIBUTION).
# - Starts dev/fake_status.py so the "도트 로컬" servers show online, player counts and MOTD.
param([switch]$Build)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot

if ($Build) { cargo build --release -p dl-app --manifest-path (Join-Path $repo 'Cargo.toml') }
$exe = Join-Path $repo 'target/release/dot-launcher.exe'
if (-not (Test-Path $exe)) { throw "No build at $exe. Run with -Build first." }

$work = Join-Path ([IO.Path]::GetTempPath()) 'dot-launcher-dev'
New-Item -ItemType Directory -Force -Path $work | Out-Null
Copy-Item $exe (Join-Path $work 'dot-launcher.exe') -Force

$fake = $null
$python = Get-Command python -ErrorAction SilentlyContinue
if ($python) {
    $fake = Start-Process $python.Source -ArgumentList '-I', (Join-Path $PSScriptRoot 'fake_status.py') -WindowStyle Hidden -PassThru
} else {
    Write-Host 'python not found: the local test servers will show as offline.'
}

$env:DL_DATA_DIR = Join-Path $work 'data'
$env:DL_DISTRIBUTION = Join-Path $PSScriptRoot 'distribution.json'
Write-Host "data folder: $env:DL_DATA_DIR"
try {
    Start-Process (Join-Path $work 'dot-launcher.exe') -Wait
} finally {
    if ($fake -and -not $fake.HasExited) { Stop-Process -Id $fake.Id -Force }
}
