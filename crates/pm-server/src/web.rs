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
            [
                (header::CONTENT_TYPE, HeaderValue::from_static(mime)),
                (
                    header::CACHE_CONTROL,
                    HeaderValue::from_static(cache_for(path)),
                ),
            ],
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

/// Cache policy per asset.
///
/// This was missing entirely, and the way it fails is easy to mistake for a
/// failed deploy: `index.html` is the file that names the JavaScript
/// bundle, so a browser holding an old copy of it keeps running the old
/// application quietly, with nothing telling anyone that anything was
/// deployed. With no `Cache-Control` and no `ETag` there was also nothing
/// for the browser to revalidate against, leaving a 420-byte file to
/// heuristic caching.
///
/// Vite hashes asset filenames with their contents, so `assets/index-DLta7.js`
/// cannot change without becoming a different URL: a year of freshness there
/// is correctness, not a gamble. The shell is the opposite — its whole job
/// is to point at whatever is current, so it must be re-fetched, and at 420
/// bytes that costs nothing.
///
/// The split is by directory rather than by filename pattern because Vite
/// puts nothing but content-hashed files under `assets/`; anything a human
/// named by hand lands at the root and gets the shell's policy, which is
/// the safe side to be on.
fn cache_for(path: &str) -> &'static str {
    if path.starts_with("assets/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    }
}

fn html_response(data: std::borrow::Cow<'static, [u8]>) -> Response {
    (
        StatusCode::OK,
        [(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"))],
        Html(String::from_utf8_lossy(&data).into_owned()),
    )
        .into_response()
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
