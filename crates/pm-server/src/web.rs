//! Serving the compiled UI out of the executable.
//!
//! The single-file deployment story depends on this: the React bundle is embedded
//! at compile time, so the shipped `.exe` carries the whole product and there is
//! nothing to install alongside it.
//!
//! During development the Vite dev server proxies `/api` here instead, and this
//! module is not used.

use axum::extract::State;
use axum::http::{header, HeaderValue, StatusCode, Uri};
use axum::response::{Html, IntoResponse, Response};
use rust_embed::Embed;

use crate::state::AppState;

#[derive(Embed)]
#[folder = "../../apps/ui/dist"]
#[prefix = ""]
struct Assets;

/// Serve an embedded asset, falling back to the SPA shell.
///
/// Any path that is not an API route belongs to the single-page app: unknown paths
/// return `index.html` so client-side routing works after a refresh.
pub async fn serve_frontend(State(state): State<AppState>, uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');

    // The root and any extension-less path is a client-side route.
    if path.is_empty() {
        return shell_response(&state);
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
    shell_response(&state)
}

/// The SPA shell, with the Google Tag Manager bootstrap injected when the
/// operator configured `gtm_id`. With no id configured — the shipped default
/// — the served HTML is exactly what Vite built, and nothing third-party is
/// loaded.
fn shell_response(state: &AppState) -> Response {
    match Assets::get("index.html") {
        Some(file) => {
            let html = String::from_utf8_lossy(&file.data).into_owned();
            let html = match state.config.gtm_id.as_deref() {
                Some(id) => inject_gtm(&html, id),
                None => html,
            };
            (
                StatusCode::OK,
                [(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"))],
                Html(html),
            )
                .into_response()
        }
        None => shell_missing(),
    }
}

/// Insert the Google Tag Manager bootstrap just before `</head>`.
///
/// `gtm_id` is validated at config load (`GTM-` plus uppercase alphanumerics),
/// so it goes into the URL without escaping. A shell without `</head>` is
/// returned untouched rather than appended somewhere unpredictable.
fn inject_gtm(html: &str, gtm_id: &str) -> String {
    let snippet = format!(
        r#"<script async src="https://www.googletagmanager.com/gtm.js?id={id}"></script>
<script>
  window.dataLayer = window.dataLayer || [];
  function gtag(){{dataLayer.push(arguments);}}
  gtag('js', new Date());
</script>
"#,
        id = gtm_id
    );
    match html.find("</head>") {
        Some(idx) => format!("{}{}{}", &html[..idx], snippet, &html[idx..]),
        None => html.to_owned(),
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

fn shell_missing() -> Response {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        Html(
            "<html lang=\"en\"><body style=\"font-family:system-ui;padding:3rem;max-width:40rem;margin:auto\">\
             <h1>The interface has not been built</h1>\n\
             <p>This server was compiled without the web UI embedded. Build it with\n\
             <code>npm --prefix apps/ui run build</code> and rebuild the server.</p>\n\
             <p>The API is still reachable under <code>/api</code>.</p>\n\
             </body></html>",
        ),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inject_gtm_lands_before_head_close() {
        let html = "<html><head><title>x</title></head><body></body></html>";
        let out = inject_gtm(html, "GTM-NP4GB99M");
        let tag = out.find("gtm.js").expect("gtm bootstrap present");
        let close = out.find("</head>").expect("head still closes");
        assert!(tag < close, "snippet must sit inside <head>");
        assert_eq!(out.matches("googletagmanager").count(), 1);
        assert!(out.ends_with("<body></body></html>"));
    }

    #[test]
    fn inject_gtm_without_head_is_unchanged() {
        let html = "<html><body>no head</body></html>";
        assert_eq!(inject_gtm(html, "GTM-ABC123"), html);
    }
}
