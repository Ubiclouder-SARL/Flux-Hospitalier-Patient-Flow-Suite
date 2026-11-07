# Dot-source this to get a working Rust + MinGW toolchain for the current shell.
#   . .\scripts\env.ps1
#
# The Rust GNU toolchain ships a minimal dlltool but no assembler, so the WinLibs
# MinGW bin directory must come first on PATH for import-library generation.

# Keep this at Continue: cargo writes progress to stderr, and Stop would turn that
# into a terminating error in PowerShell 7.3+.
$ErrorActionPreference = 'Continue'
$PSNativeCommandUseErrorActionPreference = $false

$mingw = "C:\Users\herve\AppData\Local\Microsoft\WinGet\Packages\BrechtSanders.WinLibs.POSIX.UCRT_Microsoft.Winget.Source_8wekyb3d8bbwe\mingw64\bin"

if (-not (Test-Path $mingw)) {
    Write-Warning "WinLibs MinGW not found at $mingw - run: winget install BrechtSanders.WinLibs.POSIX.UCRT"
}

$env:Path = "$env:USERPROFILE\.cargo\bin;$mingw;$env:Path"
$env:CARGO_TERM_COLOR = 'never'

# Windows application control (Smart App Control / WDAC) blocks freshly written
# unsigned executables inside the Nextcloud-synced tree, which kills cargo build
# scripts with `os error 4551`. Keep all compiled output outside the sync folder.
# This also stops thousands of build artifacts from being uploaded and synced.
$env:CARGO_TARGET_DIR = "$env:LOCALAPPDATA\Temp\pm-target"

Write-Host "toolchain ready: $(rustc --version)"
Write-Host "target dir    : $env:CARGO_TARGET_DIR"
