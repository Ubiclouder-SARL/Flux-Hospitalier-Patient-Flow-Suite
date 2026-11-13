<#
.SYNOPSIS
    Assembles the deployable folder for the Flux Hospitalier server.

.DESCRIPTION
    Produces a single folder you can copy to a ward server:

        release/
          flux-hospitalier.exe      the server (REST + WebSocket + embedded UI)
          runtime/postgres/bin/       a portable PostgreSQL 16 (see -PostgresBin)
          install-trust.ps1         run on each client to trust the internal CA
          update/                   drop a new exe here for an offline update
          README.txt                the operator's instructions

    The server finds the bundled Postgres automatically (it looks in
    runtime/postgres/bin beside the exe), so the copied folder needs no setup:
    first run does `initdb`, starts the cluster, migrates, and serves HTTPS.

    A portable PostgreSQL is NOT downloaded here (the build box may be
    air-gapped). Point -PostgresBin at a directory that already contains the
    Windows binaries: initdb.exe, pg_ctl.exe, postgres.exe, pg_dump.exe, psql.exe,
    and their DLLs. The EDB "zip" install or a copied bin\ directory both work.

.USAGE
    .\scripts\package.ps1 -PostgresBin C:\portable\pgsql\bin
    .\scripts\package.ps1 -PostgresBin C:\portable\pgsql\bin -OutDir D:\deploy
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [string]$PostgresBin,

    [string]$OutDir = "release",
    [switch]$SkipExe
)

$ErrorActionPreference = 'Continue'
$PSNativeCommandUseErrorActionPreference = $false

$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

$exeSrc = "target\x86_64-pc-windows-gnu\release\flux-hospitalier.exe"

if (-not (Test-Path $PostgresBin)) {
    Write-Error "Postgres bin directory not found: $PostgresBin"
    exit 1
}
foreach ($tool in @("initdb.exe", "pg_ctl.exe", "postgres.exe", "pg_dump.exe", "psql.exe")) {
    if (-not (Test-Path (Join-Path $PostgresBin $tool))) {
        Write-Error "Missing $tool in $PostgresBin - a full portable PostgreSQL bin is required."
        exit 1
    }
}

Write-Host "==> Assembling $OutDir"
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
New-Item -ItemType Directory -Force -Path (Join-Path $OutDir "runtime\postgres\bin") | Out-Null
New-Item -ItemType Directory -Force -Path (Join-Path $OutDir "update") | Out-Null

if (-not $SkipExe) {
    if (-not (Test-Path $exeSrc)) {
        Write-Error "Server exe not built. Run .\scripts\build.ps1 first."
        exit 1
    }
    Write-Host "    copying server exe"
    Copy-Item $exeSrc (Join-Path $OutDir "flux-hospitalier.exe") -Force
}

Write-Host "    copying portable PostgreSQL (this can take a moment)"
Copy-Item (Join-Path $PostgresBin "*") (Join-Path $OutDir "runtime\postgres\bin") -Recurse -Force

# --- install-trust.ps1 --------------------------------------------------------
# Client-side: import the internal CA into the current user's trust store so the
# browser stops warning. Run once per machine. No admin rights needed.
$trust = @'
# Trust the Flux Hospitalier internal CA on this machine (current user only).
# The CA file is created by the server on its first run at <data>\tls\ca.pem.
# Copy that file here, or point -Ca at it, then run this once.
param([string]$Ca = "$PSScriptRoot\ca.pem")
$ErrorActionPreference = 'Stop'
if (-not (Test-Path $Ca)) {
    Write-Error "CA certificate not found at $Ca. Start the server once to create it, then copy <data>\tls\ca.pem here."
    exit 1
}
$store = 'Cert:\CurrentUser\Root'
# Remove the pre-rename CA first: a machine that trusted it under the old product
# name would otherwise keep two trusted internal CAs side by side.
$legacy = Get-ChildItem $store | Where-Object { $_.Subject -like '*Patient Management Internal CA*' }
if ($legacy) {
    Write-Host "Removing the pre-rename CA (thumbprint $($legacy.Thumbprint)); the Flux Hospitalier CA replaces it."
    Remove-Item $legacy.PSPath -Recurse
}
$existing = Get-ChildItem $store | Where-Object { $_.Subject -like '*Flux Hospitalier Internal CA*' }
if ($existing) {
    Write-Host "Internal CA already trusted (thumbprint $($existing.Thumbprint))."
} else {
    Import-Certificate -FilePath $Ca -CertStoreLocation $store | Out-Null
    Write-Host "Installed Flux Hospitalier Internal CA into $store."
}
Write-Host "Restart your browser for the change to take effect."
'@
Set-Content -Path (Join-Path $OutDir "install-trust.ps1") -Value $trust -Encoding UTF8

# --- README -------------------------------------------------------------------
$readme = @'
FLUX HOSPITALIER - WARD DEPLOYMENT
===================================

This folder is the whole system. Copy it to the ward server and run it.

START THE SERVER
  flux-hospitalier.exe serve --embedded --host <lan-hostname-or-ip>

  --embedded  starts the bundled PostgreSQL (initialises it on first run),
              runs migrations, and serves the app over HTTPS.
  --host      the name/IP the ward PCs will use. Put it here so the TLS
              certificate matches what people type in the browser.

  The first run creates, beside this exe:
    postgres\        the database cluster (your data - back this up)
    tls\           the internal CA and server certificate
    db_password    the database password (generated)

  Default port is 8443. Open it on the server firewall for the ward subnet.

TRUST THE CERTIFICATE ON EACH CLIENT
  After the server has run once, copy tls\ca.pem to a client and run:
    powershell -ExecutionPolicy Bypass -File install-trust.ps1 -Ca .\ca.pem
  This adds the internal CA to that user's trusted store. One time per machine.

FIRST LOGIN
  If you seeded demo data, see the accounts printed by `seed`. Change them
  immediately. For a clean install, create an admin via the documented flow.

BACKUP
  flux-hospitalier.exe backup
  Writes a dated .sql dump into backups\. The bundled pg_dump is used, so no
  extra install is needed. Schedule this nightly.

RESTORE
  flux-hospitalier.exe restore --file backups\<dump>.sql --yes

UPDATE (offline)
  1. Copy the new flux-hospitalier.exe into the update\ folder here.
  2. The running server notices and says so at startup.
  3. When convenient:  flux-hospitalier.exe update apply
  4. Restart. The previous exe is kept as flux-hospitalier.exe.old (rollback).

STOPPING
  Ctrl+C in the console, or the service wrapper's stop. The database shuts down
  cleanly with the server.

NOTES
  - Data lives beside the exe. Move the folder, move the hospital.
  - TLS is on by default. Add --http only on a network you fully control.
  - This is a non-medical bed/flow tool. No clinical data is stored.
'@
Set-Content -Path (Join-Path $OutDir "README.txt") -Value $readme -Encoding UTF8

Write-Host ""
Write-Host "Packaged to: $((Resolve-Path $OutDir).Path)"
Write-Host "  flux-hospitalier.exe  runtime\postgres\bin  install-trust.ps1  update\  README.txt"
