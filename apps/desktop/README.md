# Patient Management — Desktop Kiosk (Tauri 2)

A native, chrome-less full-screen shell for the ward wall display. It is a thin
wrapper, **not** a second client: the window loads the running ward server, so the
UI's same-origin REST calls and its `/ws` WebSocket behave exactly as in a normal
browser tab. Live board updates need no special handling here.

This is the **optional** upgrade path over a plain browser. Until it is built, use
the zero-build launcher `scripts/kiosk.ps1`, which gives the same full-screen
experience with the already-installed Edge/Chrome and needs no toolchain.

## Why it is not built in this repo's build box

The repo cross-compiles the **server** in Docker (Linux → Windows). A Tauri
Windows app cannot follow that path:

- Tauri's Windows build needs the **MSVC** toolchain and Windows SDK (`wry` /
  `webview2-com` link against them). The build box has neither.
- Cross-compiling `webview2-com` from Linux is not supported by the Tauri CLI.
- **Smart App Control** on the target machine blocks freshly-built unsigned
  binaries, so even a built exe must be **code-signed** to run cleanly.

`npx @tauri-apps/cli info` on the target already confirms **WebView2 156 is
present** and that this `tauri.conf.json` parses — the only missing pieces are the
MSVC toolchain and a Rust toolchain, which live on a provisioned Windows build
machine, not here.

## Prerequisites (on the Windows build machine)

1. **Visual Studio Build Tools 2022** with the *Desktop development with C++*
   workload (MSVC + Windows 10/11 SDK). <https://aka.ms/vs/17/release/vs_BuildTools.exe>
2. **Rust** via rustup: <https://rustup.rs> (MSVC host toolchain, `stable`).
3. **Node.js** 18+ (already used to build the web UI).
4. **WebView2 runtime** — present on modern Windows (confirmed here).

## Build

From `apps/desktop`:

```bash
npm install          # installs @tauri-apps/cli
npm run icon         # generates src-tauri/icons/* from app-icon.png (one time)
npm run build        # tauri build -> src-tauri/target/release/bundle/
```

The bundle output is under `src-tauri/target/release/bundle/`:
- `nsis/Patient Management Kiosk_0.1.0_x64-setup.exe` — installer
- `win-x64/Patient Management Kiosk.exe` — the bare executable

## Point it at the ward server

The address is resolved at runtime, so one binary serves every ward PC. In
priority order:

1. `PM_KIOSK_URL` environment variable, e.g.
   `set PM_KIOSK_URL=https://wardserver:8443/#/cockpit`
2. `kiosk.json` beside the exe:
   ```json
   { "url": "https://wardserver:8443/#/cockpit" }
   ```
3. Default: `http://localhost:8443/#/cockpit`

Use the **same host the browser would use** so the TLS certificate matches. If the
server uses the internal CA, trust it on the kiosk PC first with
`install-trust.ps1` (see the server package README), or the WebView shows a
certificate warning a kiosk user cannot dismiss.

## Code signing (clears SmartScreen / Smart App Control)

An unsigned exe triggers SmartScreen on first run and is blocked outright by
Smart App Control. Sign the bundle with an Authenticode certificate:

- Easiest: let the Tauri bundler sign by setting the certificate in the build
  environment (see Tauri's Windows code-signing docs: `TAURI_SIGNING_*` /
  a `.pfx`), then `npm run build`.
- Or sign after the build:
  ```powershell
  signtool sign /fd SHA256 /tr http://timestamp.digicert.com /td SHA256 `
    /f your-cert.pfx /p <password> "Patient Management Kiosk.exe"
  ```

For an enterprise ward, an internal AD-CS or a public OV code-signing cert both
work. Signing is the operator's step — the cert is not part of this repo.

## Deploy to a ward PC

1. Copy `Patient Management Kiosk.exe` to the kiosk machine.
2. Drop a `kiosk.json` beside it with the ward server URL (or set `PM_KIOSK_URL`).
3. Trust the internal CA (if HTTPS) with `install-trust.ps1`.
4. Launch. Full-screen, no chrome. `Alt+F4` to exit.

To auto-start on logon, add a shortcut to the Startup folder or a scheduled task.

## Configuration reference

| Where | Key | Meaning |
|-------|-----|---------|
| env | `PM_KIOSK_URL` | Full URL of the ward board to display |
| `kiosk.json` | `url` | Same, file-based, travels with the exe |
| `tauri.conf.json` | `app.windows[]` | Window is created in code (`src/lib.rs`), so this stays empty |
| `tauri.conf.json` | `bundle.windows.webviewInstallMode` | `downloadBootstrapper` — fetches WebView2 if a PC lacks it |

## Files

- `src-tauri/tauri.conf.json` — Tauri 2 config (validated with `tauri info`)
- `src-tauri/src/lib.rs` — resolves the server URL, builds the full-screen window
- `src-tauri/src/main.rs` — entry point (no console in release)
- `src-tauri/capabilities/default.json` — `core:default` only (no privileged JS calls)
- `app-icon.png` — source icon for `npm run icon`
- `dist/index.html` — placeholder shown only if the server is unreachable
