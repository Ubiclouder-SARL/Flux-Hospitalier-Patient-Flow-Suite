//! Serving the compiled UI out of the executable.
//!
//! The single-file deployment story depends on this: the React bundle is embedded
//! at compile time, so the shipped `.exe` carries the whole product and there is
//! nothing to install alongside it.
//!
//! During development the Vite dev server proxies `/api` here instead, and this
//! module is not used.

use axum::extract::State;
use axum::http::{header, HeaderName, HeaderValue, StatusCode, Uri};
use axum::response::{Html, IntoResponse, Response};
use rust_embed::Embed;

use crate::state::AppState;

/// Content-Security-Policy for the embedded shell.
///
/// The goal is to cut the two channels an injected script would use even if a
/// DOM sink ever appeared: it cannot talk to an attacker's host
/// (`default-src`/`connect-src 'self'`) and the page cannot be framed
/// (`frame-ancestors 'none'`, backed by `X-Frame-Options` for old clients).
///
/// With Google Tag Manager unset — the shipped default — there are **no inline
/// scripts or inline styles anywhere**: the shell is exactly what Vite built
/// (one external module, one external stylesheet) and React applies styles
/// through the CSSOM, which CSP does not gate. So `script-src`/`style-src` are
/// pinned to `'self'` with no `'unsafe-inline'`. This was verified against the
/// real built bundle in a browser: it boots with zero CSP violations.
///
/// When `gtm_id` is set, `script-src` regains `'unsafe-inline'` plus the GTM
/// origins — not by preference but by necessity: the GTM bootstrap is an inline
/// script and `gtm.js` injects further inline scripts at load. A nonce cannot
/// cover those (only `strict-dynamic` can, and that makes browsers ignore the
/// app's own host-based module script and breaks the bundle). `style-src` stays
/// `'self'` in both cases; GTM injects no inline style.
pub fn csp(gtm: bool) -> String {
    let script = if gtm {
        "script-src 'self' 'unsafe-inline' https://www.googletagmanager.com \
         https://www.google-analytics.com"
            .to_string()
    } else {
        "script-src 'self'".to_string()
    };
    let mut img = "img-src 'self' data: blob:".to_string();
    let mut connect = "connect-src 'self' ws: wss:".to_string();
    let mut frame = String::new();
    if gtm {
        img.push_str(" https://*.google-analytics.com https://stats.g.doubleclick.net");
        connect.push_str(" https://www.google-analytics.com https://*.google-analytics.com");
        frame = "frame-src https://www.googletagmanager.com; ".to_string();
    }
    format!(
        "default-src 'self'; {script}; style-src 'self'; {img}; \
         font-src 'self' data:; {connect}; object-src 'none'; base-uri 'self'; \
         form-action 'self'; {frame}frame-ancestors 'none'"
    )
}

/// A static header value. These are compile-time literals known to be valid,
/// so a parse failure is a programming error rather than input to survive.
fn hdr_value(value: &'static str) -> HeaderValue {
    HeaderValue::from_static(value)
}

/// The security response headers every response carries. The `content-security-policy`
/// value comes from [`csp`], so the caller decides whether GTM origins are allowed.
pub fn security_headers(gtm: bool) -> Vec<(HeaderName, HeaderValue)> {
    vec![
        (
            HeaderName::from_static("content-security-policy"),
            HeaderValue::from_str(&csp(gtm))
                .unwrap_or_else(|_| HeaderValue::from_static("default-src 'none'")),
        ),
        (header::X_FRAME_OPTIONS, hdr_value("DENY")),
        (header::X_CONTENT_TYPE_OPTIONS, hdr_value("nosniff")),
        (header::REFERRER_POLICY, hdr_value("no-referrer")),
        (
            HeaderName::from_static("permissions-policy"),
            hdr_value(
                "geolocation=(), camera=(), microphone=(), payment=(), usb=(), magnetometer=(), gyroscope=(), accelerometer=()",
            ),
        ),
        (
            header::STRICT_TRANSPORT_SECURITY,
            hdr_value("max-age=31536000; includeSubDomains"),
        ),
    ]
}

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

    #[test]
    fn csp_blocks_framing_and_foreign_origin_without_gtm() {
        let csp = csp(false);
        assert!(
            csp.contains("frame-ancestors 'none'"),
            "must stop clickjacking"
        );
        assert!(
            csp.contains("default-src 'self'"),
            "default must be same-origin"
        );
        // The shipped default has no inline script or style anywhere, so the
        // policy must NOT widen to 'unsafe-inline' — that is the whole point of
        // the hardening (verified against the real built bundle in a browser).
        assert!(
            !csp.contains("'unsafe-inline'"),
            "no 'unsafe-inline' may be granted when GTM is unset: {csp}"
        );
        assert!(
            csp.contains("script-src 'self'"),
            "scripts pinned to self: {csp}"
        );
        assert!(
            csp.contains("style-src 'self'"),
            "styles pinned to self: {csp}"
        );
        // No GTM configured: no third-party analytics origin may be allowed.
        assert!(
            !csp.contains("googletagmanager") && !csp.contains("google-analytics"),
            "no analytics origin may be granted when GTM is unset: {csp}"
        );
        assert!(
            csp.contains("connect-src 'self'"),
            "exfil channel must be pinned: {csp}"
        );
    }

    #[test]
    fn csp_allows_gtm_origins_only_when_configured() {
        let csp = csp(true);
        assert!(
            csp.contains("https://www.googletagmanager.com"),
            "GTM script must load"
        );
        assert!(
            csp.contains("'unsafe-inline'"),
            "GTM injects inline scripts; script-src must allow it"
        );
        // Even with GTM on, styles stay pinned: GTM injects no inline style.
        assert!(
            csp.contains("style-src 'self'"),
            "styles stay pinned with GTM on"
        );
        assert!(
            !csp.contains("style-src 'self' 'unsafe-inline'"),
            "style-src must not widen for GTM: {csp}"
        );
        assert!(
            csp.contains("frame-ancestors 'none'"),
            "framing stays blocked with GTM on"
        );
    }

    #[test]
    fn security_headers_carry_the_anti_xss_and_clickjack_set() {
        let hs = security_headers(false);
        let get = |n: &str| {
            hs.iter()
                .find(|(k, _)| k.as_str() == n)
                .map(|(_, v)| v.to_str().unwrap().to_owned())
        };
        assert_eq!(get("x-frame-options").as_deref(), Some("DENY"));
        assert_eq!(get("x-content-type-options").as_deref(), Some("nosniff"));
        assert_eq!(get("referrer-policy").as_deref(), Some("no-referrer"));
        assert!(get("strict-transport-security")
            .as_deref()
            .is_some_and(|v| v.starts_with("max-age=")));
        assert!(get("permissions-policy")
            .as_deref()
            .is_some_and(|v| v.contains("camera=()")));
        assert!(get("content-security-policy")
            .as_deref()
            .is_some_and(|v| v.contains("frame-ancestors 'none'")));
    }
}
