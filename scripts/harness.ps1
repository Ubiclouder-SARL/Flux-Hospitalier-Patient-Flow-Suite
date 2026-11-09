<#
.SYNOPSIS
    Recreates the throwaway world the CRUD harness runs against, then runs it.

.DESCRIPTION
    The harness (scripts/crud-test.mjs) writes: discharges leave cleaning jobs
    behind, work orders lay verrous on beds, retired menus stop appearing in
    lists. None of it has a delete endpoint, so it must never run against the
    demo database. This builds a fresh one, seeds it, serves it on 8446 and
    leaves it standing so you can poke at it afterwards.

    It is a separate script rather than a comment block because the world keeps
    getting torn down and rebuilding it by hand from the header comment is how
    you end up running the harness against the wrong database.

    The Linux debug binary is used, not the Windows release exe: the container
    is Linux, and building debug is fast enough that this is a two-minute loop.

.USAGE
    .\scripts\harness.ps1              # recreate the world and run the harness
    .\scripts\harness.ps1 -NoSeed      # reuse the seeded database as it stands
    .\scripts\harness.ps1 -Down        # tear the world down and stop
#>
[CmdletBinding()]
param(
    [switch]$NoSeed,
    [switch]$Down
)

$ErrorActionPreference = 'Continue'
$PSNativeCommandUseErrorActionPreference = $false

$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

function Step($msg) { Write-Host "`n==> $msg" -ForegroundColor Cyan }
function Fail($msg) { Write-Host "!! $msg" -ForegroundColor Red; exit 1 }

$dbName = 'pm_crud_test'
$dbUrl = "postgres://pm:pm-dev@host.docker.internal:5433/$dbName"
$bin = '/target/x86_64-unknown-linux-gnu/debug/patient-management'
$ctr = 'pm-crud-test'

function Down {
    Step "Stopping $ctr"
    docker rm -f $ctr 2>&1 | Out-Null
}

if ($Down) {
    Down
    Step "Dropping $dbName"
    docker exec pm-dev-db psql -U pm -d postgres -c "DROP DATABASE IF EXISTS $dbName;"
    Write-Host 'Harness world removed.' -ForegroundColor Green
    exit 0
}

if (-not (Get-Command docker -ErrorAction SilentlyContinue)) {
    Fail 'docker is not on PATH. Start Docker Desktop and try again.'
}
if (-not (docker ps --format '{{.Names}}' | Select-String -Quiet 'pm-dev-db')) {
    Fail 'pm-dev-db is not running - the harness needs it on 5433.'
}

Down

if (-not $NoSeed) {
    Step "Recreating $dbName"
    # A fresh database every run: the harness asserts on counts and on states
    # that only a clean seed produces, and a leftover stay from the last run
    # reads as a regression that never happened.
    docker exec pm-dev-db psql -U pm -d postgres `
        -c "DROP DATABASE IF EXISTS $dbName;" `
        -c "CREATE DATABASE $dbName OWNER pm;" | Out-Null
    if ($LASTEXITCODE -ne 0) { Fail 'could not recreate the harness database' }

    Step 'Seeding the demo world (also exercises the migration path)'
    docker run --rm -v pm-cargo-target:/target pm-builder $bin --database-url $dbUrl seed --demo --force
    if ($LASTEXITCODE -ne 0) { Fail 'the seed failed' }
}

Step 'Serving the harness world on 8446'
docker run -d --name $ctr -p 8446:8446 `
    -v pm-cargo-target:/target pm-builder `
    $bin --database-url $dbUrl --bind 0.0.0.0:8446 serve --no-migrate --http | Out-Null
if ($LASTEXITCODE -ne 0) { Fail 'the harness server did not start' }

# The server takes a moment to bind; a harness that starts early reports a wall
# of connection refused and every case fails for a reason that is not the code.
$ready = $false
for ($i = 0; $i -lt 40; $i++) {
    Start-Sleep -Milliseconds 500
    try {
        $null = Invoke-WebRequest -Uri 'http://127.0.0.1:8446/health' -UseBasicParsing -TimeoutSec 2
        $ready = $true
        break
    } catch { }
}
if (-not $ready) { Fail 'the harness server never answered on 8446' }

Step 'Running the CRUD harness'
node scripts/crud-test.mjs
$harnessExit = $LASTEXITCODE

Write-Host ''
if ($harnessExit -eq 0) {
    Write-Host 'Harness passed. The world is still up on 8446 if you want it.' -ForegroundColor Green
} else {
    Write-Host "Harness reported failures (exit $harnessExit). The world is left up to investigate." -ForegroundColor Yellow
}
exit $harnessExit
