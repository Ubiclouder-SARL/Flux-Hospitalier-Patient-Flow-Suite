<#
.SYNOPSIS
    Launch the Patient Management board as a full-screen ward kiosk.

.DESCRIPTION
    A zero-build desktop shell. It opens the ward server in a chrome-less,
    full-screen application window using the browser that is already installed
    on the machine (Microsoft Edge, which ships with every modern Windows, or
    Google Chrome). No Rust, no MSVC, no code-signing, and nothing for Smart
    App Control to block - we launch the vendor's own signed browser binary in
    app mode rather than shipping a new executable.

    This is the pragmatic kiosk for the ward wall display. The native Tauri
    shell under apps\desktop is the optional upgrade path once a Windows build
    box with MSVC and a signing certificate is available; until then this gives
    you the same experience.

    The window is pointed at the running server, so the UI's same-origin REST
    and WebSocket calls work unchanged - live board updates keep working.

.PARAMETER ServerUrl
    Base URL of the ward server, e.g. https://wardserver:8443 or http://192.168.1.20:8443.
    Defaults to http://localhost:8443.

.PARAMETER Route
    Hash route to open. Defaults to #/wall (the dark, auto-rotating wall
    display). Use #/cockpit for the interactive desk board. Pass '' for the
    app root.

.PARAMETER Browser
    Which browser to use: edge, chrome, or auto (default). auto prefers Edge,
    then Chrome.

.PARAMETER ProfileDir
    A dedicated browser profile directory so the kiosk never touches anyone's
    personal browser. Defaults to a folder beside this script.

.PARAMETER Pin
    Keep the window always on top (useful when the kiosk PC is also used for
    other things at the desk).

.PARAMETER NoRestart
    Launch once and return. By default the script relaunches the window if it
    closes, so a crash or an accidental close self-heals.

.EXAMPLE
    .\scripts\kiosk.ps1 -ServerUrl https://wardserver:8443

.EXAMPLE
    .\scripts\kiosk.ps1 -ServerUrl http://192.168.1.20:8443 -Route '#/wall' -Pin

.EXAMPLE
    .\scripts\kiosk.ps1 -ServerUrl https://wardserver:8443 -Route '#/cockpit'

.NOTES
    To exit a --kiosk window: Alt+F4, or Ctrl+W. If the restart loop is on,
    stop the PowerShell host to keep it from relaunching.
    If the server uses the internal CA (HTTPS), trust it on this machine first
    with install-trust.ps1, otherwise the browser shows a certificate warning
    that a kiosk user cannot dismiss.
#>
[CmdletBinding()]
param(
    [string]$ServerUrl = "http://localhost:8443",
    [string]$Route = "#/wall",
    [ValidateSet("edge", "chrome", "auto")]
    [string]$Browser = "auto",
    [string]$ProfileDir = "",
    [switch]$Pin,
    [switch]$NoRestart
)

$ErrorActionPreference = 'Continue'
$PSNativeCommandUseErrorActionPreference = $false

function Find-Browser([string]$which) {
    $candidates = @()
    if ($which -eq 'edge' -or $which -eq 'auto') {
        $candidates += @(
            "${env:ProgramFiles(x86)}\Microsoft\Edge\Application\msedge.exe",
            "${env:ProgramFiles}\Microsoft\Edge\Application\msedge.exe",
            "${env:LOCALAPPDATA}\Microsoft\Edge\Application\msedge.exe"
        )
    }
    if ($which -eq 'chrome' -or $which -eq 'auto') {
        $candidates += @(
            "${env:ProgramFiles}\Google\Chrome\Application\chrome.exe",
            "${env:ProgramFiles(x86)}\Google\Chrome\Application\chrome.exe",
            "${env:LOCALAPPDATA}\Google\Chrome\Application\chrome.exe"
        )
    }
    foreach ($c in $candidates) {
        if ($c -and (Test-Path $c)) { return $c }
    }
    return $null
}

$exe = Find-Browser $Browser
if (-not $exe) {
    Write-Error "No supported browser found (Edge or Chrome). Install Edge, or pass -Browser explicitly."
    exit 1
}

if ([string]::IsNullOrWhiteSpace($ProfileDir)) {
    $ProfileDir = Join-Path $PSScriptRoot ".kiosk-profile"
}
New-Item -ItemType Directory -Force -Path $ProfileDir | Out-Null

# Assemble the full URL: base + route. Avoid a double slash if the route is empty.
$url = $ServerUrl.TrimEnd('/')
if ($Route) { $url = $url + "/" + $Route.TrimStart('/') }

# App-mode + kiosk: no address bar, no tabs, full screen. A dedicated
# user-data-dir keeps this isolated from any personal browser profile.
$args = @(
    "--app=$url",
    "--user-data-dir=$ProfileDir",
    "--no-first-run",
    "--no-default-browser-check",
    "--disable-session-crashed-bubble",
    "--disable-infobars",
    "--start-fullscreen",
    "--kiosk"
)

Write-Host "==> Kiosk: $url"
Write-Host "    browser: $exe"
Write-Host "    profile: $ProfileDir"
if ($Pin) { Write-Host "    (pin/always-on-top requested)" }

do {
    $proc = Start-Process -FilePath $exe -ArgumentList $args -PassThru
    if ($Pin) {
        # Best-effort always-on-top; the browser owns the window so this is a nudge,
        # not a guarantee. The kiosk is full-screen regardless.
        Start-Sleep -Milliseconds 800
        try {
            $sig = @'
            [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr hWnd, IntPtr after, int x, int y, int cx, int cy, uint flags);
'@
            $type = Add-Type -MemberDefinition $sig -Name Win32Top -PassThru
            # HWND_TOPMOST = -1, SWP_NOMOVE|SWP_NOSIZE = 0x0003
            $null = $type::SetWindowPos($proc.Handle, [IntPtr](-1), 0, 0, 0, 0, 0x0003)
        } catch { }
    }
    $proc.WaitForExit()
    if (-not $NoRestart) {
        Write-Host "    window closed - relaunching in 3s (Ctrl+C here to stop)..."
        Start-Sleep -Seconds 3
    }
} while (-not $NoRestart)
