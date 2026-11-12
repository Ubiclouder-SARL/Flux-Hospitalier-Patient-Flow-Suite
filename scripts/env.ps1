# Dot-source this to get a working Rust + MinGW toolchain for the current shell.
#   . .\scripts\env.ps1
#
# The Rust GNU toolchain ships a minimal dlltool but no assembler, so the WinLibs
# MinGW bin directory must come first on PATH for import-library generation.

# Keep this at Continue: cargo writes progress to stderr, and Stop would turn that
# into a terminating error in PowerShell 7.3+.
$ErrorActionPreference = 'Continue'
$PSNativeCommandUseErrorActionPreference = $false

# The MinGW location is machine-specific, so it is never hardcoded here.
# Set PM_MINGW_BIN to point at it explicitly; otherwise the usual winget and
# standalone install roots are searched.
$mingw = $env:PM_MINGW_BIN

if (-not $mingw) {
    $candidates = @(
        "$env:LOCALAPPDATA\Microsoft\WinGet\Packages\BrechtSanders.WinLibs.POSIX.UCRT_*\mingw64\bin"
        "$env:ProgramFiles\mingw64\bin"
        "C:\mingw64\bin"
        "C:\msys64\mingw64\bin"
    )
    $mingw = $candidates |
        ForEach-Object { Get-Item $_ -ErrorAction SilentlyContinue } |
        Where-Object { Test-Path (Join-Path $_.FullName 'gcc.exe') } |
        Select-Object -First 1 -ExpandProperty FullName
}

if (-not $mingw) {
    Write-Warning "WinLibs MinGW not found - run: winget install BrechtSanders.WinLibs.POSIX.UCRT, or set PM_MINGW_BIN"
}

$env:Path = "$env:USERPROFILE\.cargo\bin;$mingw;$env:Path"
$env:CARGO_TERM_COLOR = 'never'

# Windows application control (Smart App Control / WDAC) blocks freshly written
# unsigned executables inside a cloud-synced working tree, which kills cargo build
# scripts with `os error 4551`. Keep all compiled output outside the sync folder.
# This also stops thousands of build artifacts from being uploaded and synced.
$env:CARGO_TARGET_DIR = "$env:LOCALAPPDATA\Temp\pm-target"

Write-Host "toolchain ready: $(rustc --version)"
Write-Host "target dir    : $env:CARGO_TARGET_DIR"
