//! The Patient Management kiosk shell.
//!
//! This is deliberately a thin native wrapper, not a second client. It opens a
//! chrome-less, full-screen window pointed at the running ward server. Because
//! the window loads the server's own origin, the UI's relative REST calls and
//! its `/ws` WebSocket keep working exactly as they do in a normal browser tab -
//! live board updates need no special handling here.
//!
//! The server address is resolved at runtime so one built binary can be dropped
//! onto any ward PC:
//!
//!   1. `PM_KIOSK_URL` environment variable, if set.
//!   2. `kiosk.json` beside the exe: `{ "url": "https://wardserver:8443/#/cockpit" }`.
//!   3. A localhost default, for a server running on the same machine.

use tauri::{Manager, WebviewUrl, WebviewWindowBuilder};

const DEFAULT_URL: &str = "http://localhost:8443/#/cockpit";

/// Resolve which ward server this kiosk should point at, without rebuilding.
fn resolve_url() -> String {
    if let Ok(u) = std::env::var("PM_KIOSK_URL") {
        if !u.trim().is_empty() {
            return u.trim().to_string();
        }
    }

    if let Ok(exe) = std::env::current_exe() {
        let cfg = exe.with_file_name("kiosk.json");
        if let Ok(text) = std::fs::read_to_string(&cfg) {
            if let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) {
                if let Some(u) = value.get("url").and_then(|v| v.as_str()) {
                    if !u.trim().is_empty() {
                        return u.trim().to_string();
                    }
                }
            }
        }
    }

    DEFAULT_URL.to_string()
}

pub fn run() {
    let url_str = resolve_url();
    let url: url::Url = url_str
        .parse()
        .unwrap_or_else(|e| panic!("invalid kiosk URL '{url_str}': {e}"));

    tauri::Builder::default()
        .setup(move |app| {
            // A single full-screen, undecorated window is the whole kiosk. No
            // address bar, no resize grips - this is a wall display.
            WebviewWindowBuilder::new(app, "kiosk", WebviewUrl::External(url.clone()))
                .title("Patient Management")
                .fullscreen(true)
                .decorations(false)
                .resizable(false)
                .maximized(true)
                .build()?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running the Patient Management kiosk");
}
