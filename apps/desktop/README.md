# Flux Hospitalier — Desktop Kiosk (Tauri 2)

Native full-screen shell for the ward wall display. A thin wrapper, **not** a second client: the window
loads the running ward server, so the UI's same-origin REST calls and its `/ws` WebSocket behave as in a
browser tab.

Optional. Without it, `scripts/kiosk.ps1` gives the same full-screen display with the already-installed
Edge or Chrome and needs no toolchain.

This app cannot be built in the repo's Docker build box: a Tauri Windows build needs the MSVC toolchain,
the Windows SDK and a code-signing certificate. Build it on a provisioned Windows machine.

## Prerequisites (Windows build machine)

1. **Visual Studio Build Tools 2022**, *Desktop development with C++* workload (MSVC + Windows 10/11
   SDK): <https://aka.ms/vs/17/release/vs_BuildTools.exe>
2. **Rust** via rustup (<https://rustup.rs>), MSVC host toolchain, `stable`
3. **Node.js** 18+
4. **WebView2 runtime** — present on modern Windows

## Build

From `apps/desktop`:

```bash
npm install          # installs @tauri-apps/cli
npm run icon         # generates src-tauri/icons/* from app-icon.png (one time)
npm run build        # tauri build -> src-tauri/target/release/bundle/
```

Output under `src-tauri/target/release/bundle/`:

- `nsis/Flux Hospitalier Kiosk_0.1.0_x64-setup.exe` — installer
- `win-x64/Flux Hospitalier Kiosk.exe` — bare executable

## Point it at the ward server

Resolved at runtime, so one binary serves every ward PC. In priority order:

1. `PM_KIOSK_URL`, e.g. `set PM_KIOSK_URL=https://wardserver:8443/#/cockpit`
2. `kiosk.json` beside the exe: `{ "url": "https://wardserver:8443/#/cockpit" }`
3. Default: `http://localhost:8443/#/cockpit`

Use the **same host the browser would use**, so the TLS certificate matches. If the server uses the
internal CA, trust it on the kiosk PC first (`ca trust-script` on the server, then run the generated
`install-trust.ps1`), otherwise the WebView shows a certificate warning a kiosk user cannot dismiss.

## Code signing

An unsigned exe triggers SmartScreen on first run and is blocked outright by Smart App Control. Sign
with an Authenticode certificate — either let the bundler sign (`TAURI_SIGNING_*` / a `.pfx` in the build
environment, then `npm run build`), or sign after the build:

```powershell
signtool sign /fd SHA256 /tr http://timestamp.digicert.com /td SHA256 `
  /f your-cert.pfx /p <password> "Flux Hospitalier Kiosk.exe"
```

An internal AD-CS or a public OV code-signing certificate both work. The certificate is not part of this
repository.

## Deploy to a ward PC

1. Copy `Flux Hospitalier Kiosk.exe` to the kiosk machine.
2. Put a `kiosk.json` beside it with the ward server URL (or set `PM_KIOSK_URL`).
3. Trust the internal CA (if HTTPS) with `install-trust.ps1`.
4. Launch. Full screen, no chrome. `Alt+F4` to exit.

Auto-start on logon: add a shortcut to the Startup folder, or a scheduled task.

## Configuration reference

| Where | Key | Meaning |
|-------|-----|---------|
| env | `PM_KIOSK_URL` | Full URL of the ward board to display |
| `kiosk.json` | `url` | Same, file-based, travels with the exe |
| `tauri.conf.json` | `app.windows[]` | Window is created in code (`src/lib.rs`), so this stays empty |
| `tauri.conf.json` | `bundle.windows.webviewInstallMode` | `downloadBootstrapper` — fetches WebView2 if a PC lacks it |

## Files

- `src-tauri/tauri.conf.json` — Tauri 2 config
- `src-tauri/src/lib.rs` — resolves the server URL, builds the full-screen window
- `src-tauri/src/main.rs` — entry point (no console in release)
- `src-tauri/capabilities/default.json` — `core:default` only (no privileged JS calls)
- `app-icon.png` — source icon for `npm run icon`
- `dist/index.html` — placeholder shown only if the server is unreachable
