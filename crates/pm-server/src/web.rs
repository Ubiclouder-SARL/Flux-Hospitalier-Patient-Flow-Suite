//! Serving the compiled UI out of the executable.
//!
//! The single-file deployment story depends on this: the React bundle is embedded
//! at compile time, so the shipped `.exe` carries the whole product and there is
//! nothing to install alongside it.
//!
//! During development the Vite dev server proxies `/api` here instead, and this
//! module is not used.

use axum::http::{header, HeaderValue, StatusCode, Uri};
use axum::response::{Html, IntoResponse, Response};
use rust_embed::Embed;

#[derive(Embed)]
#[folder = "../../apps/ui/dist"]
#[prefix = ""]
struct Assets;

/// Serve an embedded asset, falling back to the SPA shell.
///
/// Any path that is not an API route belongs to the single-page app: unknown paths
/// return `index.html` so client-side routing works after a refresh.
pub async fn serve_frontend(uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');

    // The root and any extension-less path is a client-side route.
    if path.is_empty() {
        return match Assets::get("index.html") {
            Some(file) => html_response(file.data),
            None => shell_missing(),
        };
    }

    if let Some(file) = Assets::get(path) {
        let mime = mime_guess::from_path(path)
            .first_raw()
            .unwrap_or("application/octet-stream");
        return (
            StatusCode::OK,
            [(header::CONTENT_TYPE, HeaderValue::from_static(mime))],
            file.data,
        )
            .into_response();
    }

    // Not a file: hand the SPA shell over and let the router decide.
    match Assets::get("index.html") {
        Some(file) => html_response(file.data),
        None => shell_missing(),
    }
}

fn html_response(data: std::borrow::Cow<'static, [u8]>) -> Response {
    Html(String::from_utf8_lossy(&data).into_owned()).into_response()
}

fn shell_missing() -> Response {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        Html(
            "<html lang=\"en\"><body style=\"font-family:system-ui;padding:3rem;max-width:40rem;margin:auto\">\
             <h1>The interface has not been built</h1>\
             <p>This server was compiled without the web UI embedded. Build it with\n\
             <code>npm --prefix apps/ui run build</code> and rebuild the server.</p>\
             <p>The API is still reachable under <code>/api</code>.</p>\
             </body></html>",
        ),
    )
        .into_response()
}
