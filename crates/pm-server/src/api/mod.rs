//! HTTP routes.

pub mod admin;
pub mod auth_routes;
pub mod blocks;
pub mod board;
pub mod export;
pub mod forecast;
pub mod forms;
pub mod funnel;
pub mod hygiene;
pub mod import;
pub mod materiel;
pub mod patients;
pub mod plan_blanc;
pub mod providers;
pub mod repas;
pub mod requests;
pub mod rounds;
pub mod services;
pub mod settings;
pub mod stays;
pub mod structure;
pub mod transports;
pub mod victim;
pub mod visites;
pub mod vocab;

use axum::routing::get;
use axum::Router;
use serde::{Deserialize, Serialize};

use crate::state::AppState;

/// Parse an RFC-3339 timestamp query parameter into UTC.
pub fn parse_time(raw: &str) -> Result<chrono::DateTime<chrono::Utc>, crate::error::ApiError> {
    chrono::DateTime::parse_from_rfc3339(raw)
        .map(|dt| dt.with_timezone(&chrono::Utc))
        .or_else(|_| {
            // Also accept a bare date, read as midnight UTC.
            chrono::NaiveDate::parse_from_str(raw, "%Y-%m-%d")
                .map(|d| d.and_hms_opt(0, 0, 0).unwrap().and_utc())
        })
        .map_err(|_| {
            crate::error::ApiError::BadRequest(format!("`{raw}` is not a valid timestamp"))
        })
}

/// Deserialize an optional comma-separated list of UUIDs.
///
/// A scope filter arrives as `units=<id>,<id>,...`, the same shape the
/// status filters already use. An absent parameter stays `None` so that
/// "no filter" remains distinguishable from "a filter matching nothing":
/// collapsing the two would let a malformed scope quietly widen the view
/// to the whole hospital instead of failing.
pub fn csv_opt_uuids<'de, D>(d: D) -> Result<Option<Vec<uuid::Uuid>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    use serde::de::Error as _;
    let raw = Option::<String>::deserialize(d)?;
    let Some(raw) = raw else { return Ok(None) };
    let mut out = Vec::new();
    for part in raw.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        out.push(uuid::Uuid::parse_str(part).map_err(D::Error::custom)?);
    }
    Ok(Some(out))
}

/// Distinguish "field absent" from "field sent as `null`".
///
/// `Option<Option<T>>` looks like it already does this, and does not. serde
/// routes a JSON `null` through `visit_none` and hands back the *outer*
/// `None`, which is exactly what an absent field gives too. So a plain
/// double option cannot tell "leave that alone" from "clear it", and a
/// nullable column can never be emptied through the API — a grade override
/// put in by someone who has since left the building stays put forever, and
/// so does every phone number and note anybody once set and wanted gone.
///
/// With this: absent (paired with `#[serde(default)]`) is `None` = keep,
/// and `null` is `Some(None)` = clear.
pub fn clearable<'de, D, T>(d: D) -> Result<Option<Option<T>>, D::Error>
where
    T: serde::Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    use serde::de::Visitor;
    struct ClearableVisitor<T>(std::marker::PhantomData<T>);
    impl<'de, T> Visitor<'de> for ClearableVisitor<T>
    where
        T: serde::Deserialize<'de>,
    {
        type Value = Option<Option<T>>;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a value, or null to clear the field")
        }
        fn visit_none<E>(self) -> Result<Self::Value, E>
        where
            E: serde::de::Error,
        {
            Ok(Some(None))
        }
        fn visit_some<D2>(self, d: D2) -> Result<Self::Value, D2::Error>
        where
            D2: serde::Deserializer<'de>,
        {
            T::deserialize(d).map(|v| Some(Some(v)))
        }
    }
    d.deserialize_option(ClearableVisitor(std::marker::PhantomData))
}

/// Parse the upper bound of a time range.
///
/// A bare date means *through that day*, not up to its first instant. Reading
/// `to=2026-11-07` as midnight UTC makes a same-day query return nothing —
/// and that is exactly the query a day-screen makes. Worse than an error,
/// because an empty day screen looks identical to a quiet ward, so the bug
/// hides until somebody's 22:34 appointment is missing from the board.
///
/// An explicit RFC-3339 timestamp is still honoured exactly.
pub fn parse_time_end(raw: &str) -> Result<chrono::DateTime<chrono::Utc>, crate::error::ApiError> {
    if let Ok(d) = chrono::NaiveDate::parse_from_str(raw, "%Y-%m-%d") {
        return Ok(d
            .and_hms_nano_opt(23, 59, 59, 999_999_999)
            .unwrap()
            .and_utc());
    }
    parse_time(raw)
}

/// Optional time filter used by several endpoints.
#[derive(Debug, Deserialize)]
pub struct AtParam {
    pub at: Option<String>,
}

impl AtParam {
    pub fn time(&self) -> Result<chrono::DateTime<chrono::Utc>, crate::error::ApiError> {
        match &self.at {
            Some(s) => parse_time(s),
            None => Ok(chrono::Utc::now()),
        }
    }
}

/// The hospital's own timezone.
///
/// Every "is the ward open", "what day is it", "what does 14:00 mean" question
/// has to be answered in the hospital's timezone, not the server's and not the
/// client's. A board that says Tuesday while the ward is on Wednesday is worse
/// than no board.
///
/// There is exactly one of these. The front end has `hospitalTime.ts` for the
/// same reason. Falling back to UTC rather than refusing is deliberate: a
/// misconfigured `hospitals.timezone` must not take the whole product down,
/// and UTC is at least a consistent answer — but it is a wrong one, so the
/// value is echoed back in every response that uses it and the UI can show it.
pub async fn hospital_tz(pool: &sqlx::PgPool) -> chrono_tz::Tz {
    let name: Option<String> =
        sqlx::query_scalar("SELECT timezone FROM hospitals ORDER BY id LIMIT 1")
            .fetch_optional(pool)
            .await
            .ok()
            .flatten();
    name.and_then(|n| n.parse::<chrono_tz::Tz>().ok())
        .unwrap_or(chrono_tz::UTC)
}

#[derive(Serialize)]
pub struct Health {
    pub status: &'static str,
    pub version: &'static str,
    pub connected_clients: usize,
}

async fn health(axum::extract::State(state): axum::extract::State<AppState>) -> axum::Json<Health> {
    axum::Json(Health {
        status: "ok",
        version: pm_core::VERSION,
        connected_clients: state.hub.sender_count(),
    })
}

/// Builds the `GET /ca.pem` response as plain data: status, headers, body.
///
/// Plain data rather than a `Response`, so the two promises this endpoint exists
/// to keep — the anchor arrives as a file a browser can save, and what goes out
/// is only ever the certificate — are checkable without a router, a pool or a
/// runtime.
fn ca_pem_payload(
    ca: Option<&str>,
) -> (
    axum::http::StatusCode,
    Vec<(
        axum::http::header::HeaderName,
        axum::http::header::HeaderValue,
    )>,
    String,
) {
    use axum::http::header::{CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_TYPE};
    match ca {
        Some(pem) => (
            axum::http::StatusCode::OK,
            vec![
                (
                    CONTENT_TYPE,
                    axum::http::HeaderValue::from_static("application/x-pem-file"),
                ),
                (
                    // Without this a browser paints the PEM as a page, and a
                    // page is not something the certificate importer accepts.
                    CONTENT_DISPOSITION,
                    axum::http::HeaderValue::from_static(
                        "attachment; filename=\"flux-hospitalier-ca.pem\"",
                    ),
                ),
                // The anchor outlives every leaf, but when it does rotate, a
                // cached copy would keep a workstation trusting the old one.
                (
                    CACHE_CONTROL,
                    axum::http::HeaderValue::from_static("no-store"),
                ),
            ],
            pem.to_owned(),
        ),
        // Plain http has no authority to install, and handing out an empty file
        // named `ca.pem` would read as a broken install rather than as nothing
        // to do.
        None => (
            axum::http::StatusCode::NOT_FOUND,
            vec![(
                CONTENT_TYPE,
                axum::http::HeaderValue::from_static("application/json"),
            )],
            "{\"code\":\"not_found\",\"message\":\"this server is not serving TLS\"}".to_owned(),
        ),
    }
}

/// The internal CA certificate, for a machine that has to be told to trust us.
///
/// Unauthenticated, and safe being so: these are the same bytes the TLS
/// handshake already sends to anyone who connects, which is how `openssl
/// s_client -showcerts` gets them today. What it fixes is the reach — the file
/// otherwise sits in the server's data folder, which a workstation on the LAN
/// has no way to read.
///
/// That matters most for Firefox, which keeps its own trust store and does not
/// read the Windows one: an anchor installed for the system leaves Firefox
/// rejecting the connection, and a browser that rejects the connection cannot
/// load a page explaining how to fix it. Downloading the anchor from a name that
/// already works, and importing it once, settles every name at once — where a
/// per-host security exception has to be repeated for each one.
async fn ca_pem(
    axum::extract::State(state): axum::extract::State<AppState>,
) -> axum::response::Response {
    let (status, headers, body) = ca_pem_payload(state.ca_pem.as_deref());
    let mut builder = axum::response::Response::builder().status(status);
    for (name, value) in headers {
        builder = builder.header(name, value);
    }
    builder
        .body(axum::body::Body::from(body))
        .expect("the certificate response is built from validated parts")
}

/// A mistyped API path must not answer 200 with the SPA shell.
///
/// Without this, `/api/materiel/work_orders` — a plural nobody wrote — returns
/// `index.html` and a 200, and the client's JSON parse fails somewhere far from
/// the actual typo. Registered after every real API route and before the SPA
/// fallback, so it only ever sees what nothing else claimed.
async fn api_not_found(
    axum::extract::Path(rest): axum::extract::Path<String>,
    method: axum::http::Method,
) -> (axum::http::StatusCode, axum::Json<serde_json::Value>) {
    (
        axum::http::StatusCode::NOT_FOUND,
        axum::Json(serde_json::json!({
            "code": "not_found",
            "message": format!("no API route for {method} /api/{rest}"),
        })),
    )
}

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/health", get(health))
        // Public, like /health: a machine that needs to be taught to trust us is
        // by definition not signed in yet.
        .route("/ca.pem", get(ca_pem))
        .route("/ws", get(crate::ws::upgrade_handler))
        .nest("/api/auth", auth_routes::routes())
        .nest("/api", board::routes())
        .nest("/api", forecast::routes())
        // Blocks are operational, not administrative: the ward reads and
        // places them without opening the admin screens.
        .nest("/api", blocks::routes())
        // Branding is readable without a session: the login screen has to be
        // branded before anyone has a token to ask with.
        .nest("/api", settings::public_routes())
        .nest("/api/patients", patients::routes())
        .nest("/api/stays", stays::routes())
        .nest("/api/requests", requests::routes())
        .nest("/api/rounds", rounds::routes())
        .nest("/api/hygiene", hygiene::routes())
        .nest("/api/materiel", materiel::routes())
        .nest("/api/repas", repas::routes())
        .nest("/api/transports", transports::routes())
        .nest("/api/services", services::routes())
        .nest("/api/visites", visites::routes())
        // The surge plan nests its own id into every route below `/activate`,
        // so nothing here can be a bare `/recalls/{id}` — that would collide
        // with `/{id}/lift` at the same depth.
        .nest("/api/plan-blanc", plan_blanc::routes())
        // The form engine is its own namespace: templates and responses are
        // not surge-specific even though a crisis fills them, so they sit at
        // /api/forms rather than under the plan-blanc module.
        .nest("/api", forms::routes())
        .nest("/api/admin", admin::routes())
        .nest("/api/admin", settings::admin_routes())
        // Both must sit above the /api/{*rest} catch-all below, or every
        // export and import request is swallowed by the JSON 404 before it
        // ever reaches these handlers.
        .nest("/api", export::routes())
        .nest("/api", import::routes())
        // The public demo/prospect funnel and product feedback. These sit above
        // the /api/{*rest} catch-all like every other real API route.
        .nest("/api", funnel::public_routes())
        // The admin half of the funnel: prospects and feedback lists, status
        // changes and CSV exports. Admin-only inside the handlers.
        .nest("/api/admin", funnel::admin_routes())
        // Hosted demo tenants, one router per hospital behind /t/<slug>/. The
        // dispatcher strips the prefix and forwards to the cached tenant
        // router; it refuses everything in production mode. The explicit
        // trailing-slash route matters: `{*rest}` does not match an empty
        // remainder, so without it `/t/<slug>/` would fall through to the SPA
        // shell and show the login screen of a demo that no longer exists.
        .route("/t/{slug}/", axum::routing::any(crate::tenant::dispatch_root))
        .route("/t/{slug}/{*rest}", axum::routing::any(crate::tenant::dispatch))
        .route("/t/{slug}", axum::routing::any(crate::tenant::root_redirect))
        .route("/api/{*rest}", axum::routing::any(api_not_found))
        .fallback(crate::web::serve_frontend)
        .with_state(state)
}

/// The router for one hosted demo tenant.
///
/// Same application surface as the main router, minus the pieces that only make
/// sense on the main instance: the `/t/` dispatcher (a tenant is not a tenant
/// of a tenant), the demo-request endpoint (a tenant is already provisioned),
/// and the admin funnel routes (a tenant admin must never read another
/// hospital's prospects). It keeps its own `/api`, its own `/ws` and the SPA
/// fallback, all bound to the tenant's own state.
pub fn tenant_router(state: AppState) -> Router {
    Router::new()
        .route("/ws", get(crate::ws::upgrade_handler))
        .nest("/api/auth", auth_routes::routes())
        .nest("/api", board::routes())
        .nest("/api", forecast::routes())
        .nest("/api", blocks::routes())
        .nest("/api", settings::public_routes())
        .nest("/api/patients", patients::routes())
        .nest("/api/stays", stays::routes())
        .nest("/api/requests", requests::routes())
        .nest("/api/rounds", rounds::routes())
        .nest("/api/hygiene", hygiene::routes())
        .nest("/api/materiel", materiel::routes())
        .nest("/api/repas", repas::routes())
        .nest("/api/transports", transports::routes())
        .nest("/api/services", services::routes())
        .nest("/api/visites", visites::routes())
        .nest("/api/plan-blanc", plan_blanc::routes())
        .nest("/api", forms::routes())
        // Feedback only: a tenant has nothing to request and no business with
        // the prospect registry.
        .nest("/api", funnel::tenant_routes())
        .nest("/api/admin", admin::routes())
        .nest("/api/admin", settings::admin_routes())
        .nest("/api", export::routes())
        .nest("/api", import::routes())
        .route("/api/{*rest}", axum::routing::any(api_not_found))
        .fallback(crate::web::serve_frontend)
        .with_state(state)
}

#[cfg(test)]
mod ca_pem_tests {
    use super::ca_pem_payload;
    use axum::http::header::{CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_TYPE};
    use axum::http::{HeaderName, HeaderValue, StatusCode};

    const PEM: &str = "-----BEGIN CERTIFICATE-----\nMIIBplaceholder\n-----END CERTIFICATE-----\n";

    fn header<'a>(headers: &'a [(HeaderName, HeaderValue)], name: &HeaderName) -> Option<&'a str> {
        headers
            .iter()
            .find(|(k, _)| k == name)
            .and_then(|(_, v)| v.to_str().ok())
    }

    #[test]
    fn the_anchor_arrives_as_a_file_a_browser_can_save() {
        let (status, headers, body) = ca_pem_payload(Some(PEM));
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            header(&headers, &CONTENT_TYPE),
            Some("application/x-pem-file")
        );
        // Rendered as a page instead, the certificate importer has nothing to
        // take, and the operator is left with text on screen.
        assert_eq!(
            header(&headers, &CONTENT_DISPOSITION),
            Some("attachment; filename=\"flux-hospitalier-ca.pem\"")
        );
        assert_eq!(header(&headers, &CACHE_CONTROL), Some("no-store"));
        assert_eq!(body, PEM);
    }

    #[test]
    fn only_the_public_half_is_ever_offered() {
        // The route is unauthenticated on purpose: a handshake already gives
        // these bytes away. That stays acceptable only while what leaves is a
        // certificate, so a key anywhere in the payload is what this refuses.
        let (_status, _headers, body) = ca_pem_payload(Some(PEM));
        assert!(body.contains("BEGIN CERTIFICATE"));
        assert!(!body.contains("PRIVATE KEY"));
    }

    #[test]
    fn a_server_without_tls_says_so_rather_than_handing_out_nothing() {
        let (status, headers, body) = ca_pem_payload(None);
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(header(&headers, &CONTENT_TYPE), Some("application/json"));
        assert!(body.contains("not serving TLS"));
    }
}
