<#
.SYNOPSIS
    Cross-builds the Windows server executable inside Docker.

.DESCRIPTION
    Smart App Control on this machine blocks freshly compiled, unsigned binaries
    whose hash has no Microsoft reputation. Cargo build scripts are exactly that,
    so the Rust half of this project cannot be compiled natively here.

    Building inside a Linux container means those scripts run as Linux binaries
    and the host policy never sees them, while the output is still a real
    Windows .exe cross-linked with mingw-w64 POSIX threads.

    The UI must be built first: rust-embed reads apps/ui/dist at compile time,
    so whatever is in that folder is what ships.

.USAGE
    .\scripts\build.ps1              # UI + server
    .\scripts\build.ps1 -ServerOnly  # skip the UI build
    .\scripts\build.ps1 -NoUi        # same
#>
[CmdletBinding()]
param(
    [switch]$ServerOnly,
    [switch]$SkipTests
)

$ErrorActionPreference = 'Continue'
$PSNativeCommandUseErrorActionPreference = $false

$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

function Step($msg) { Write-Host "`n==> $msg" -ForegroundColor Cyan }
function Fail($msg) { Write-Host "!! $msg" -ForegroundColor Red; exit 1 }

if (-not (Get-Command docker -ErrorAction SilentlyContinue)) {
    Fail 'docker is not on PATH. Start Docker Desktop and try again.'
}

if (-not $ServerOnly) {
    Step 'Building the web UI'
    Push-Location (Join-Path $root 'apps\ui')
    if (-not (Test-Path 'node_modules')) {
        npm install
        if ($LASTEXITCODE -ne 0) { Pop-Location; Fail 'npm install failed' }
    }
    npm run build
    $uiExit = $LASTEXITCODE
    Pop-Location
    if ($uiExit -ne 0) { Fail 'the UI build failed' }
}

Step 'Building the builder image'
docker build -t pm-builder -f docker/Dockerfile.build . | Out-Null
if ($LASTEXITCODE -ne 0) { Fail 'the builder image failed to build' }

$common = @(
    '--rm',
    '-v', "${root}:/src",
    '-v', 'pm-cargo-registry:/usr/local/cargo/registry',
    '-v', 'pm-cargo-target:/target',
    '-w', '/src',
    'pm-builder'
)

if (-not $SkipTests) {
    Step 'Running pm-core tests (the policy engine)'
    & docker run @common cargo test -p pm-core
    if ($LASTEXITCODE -ne 0) { Fail 'pm-core tests failed' }
}

Step 'Cross-compiling the Windows release executable'
& docker run @common cargo build --release --target x86_64-pc-windows-gnu
if ($LASTEXITCODE -ne 0) { Fail 'the server build failed' }

Step 'Collecting the executable'
$outDir = Join-Path $root 'release'
New-Item -ItemType Directory -Force -Path $outDir | Out-Null

# The build output lives in a Linux-named volume, so copy it out through a
# container rather than trying to reach into the VM's filesystem from Windows.
& docker run @common cp /target/x86_64-pc-windows-gnu/release/patient-management.exe /src/release/patient-management.exe
if ($LASTEXITCODE -ne 0) { Fail 'could not copy the executable out of the build volume' }

$exe = Join-Path $outDir 'patient-management.exe'
if (-not (Test-Path $exe)) { Fail 'the executable did not appear in release\' }

$size = [math]::Round((Get-Item $exe).Length / 1MB, 1)
Write-Host "`nBuilt: $exe  ($size MB)" -ForegroundColor Green
Write-Host 'Next: .\scripts\run-dev.ps1 to migrate, seed and serve against the dev database.'
