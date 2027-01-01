//! The demo/prospect funnel and product feedback.
//!
//! Three public surfaces, all refused once the database carries the
//! one-way production marker:
//!
//!  - `GET  /api/funnel-status` — what the UI may show (demo request form,
//!    feedback button),
//!  - `POST /api/demo-request` — a hospital asks for a hosted demo; the
//!    prospect is persisted first, then the tenant is provisioned, then the
//!    credential email and the team notification go out,
//!  - `POST /api/feedback` — a comment or improvement request from the login
//!    screen or the demo app.
//!
//! The admin half lives under `/api/admin` and is gated on `Role::Admin`: list,
//! change status, and CSV-export prospects and feedback. Credentials are never
//! in the registry, so an export cannot leak them.

use std::net::{IpAddr, SocketAddr};

use axum::extract::{ConnectInfo, Path, State};
use axum::http::{header, HeaderMap, StatusCode, Uri};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use uuid::Uuid;

use pm_core::rules::Role;

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::mail::{self, AccountLine, DemoEmail};
use crate::seed;
use crate::state::AppState;
use crate::tenant;

// ---------------------------------------------------------------------------
// Routing
// ---------------------------------------------------------------------------

/// Public routes on the main instance.
pub fn public_routes() -> Router<AppState> {
    Router::new()
        .route("/funnel-status", get(funnel_status))
        .route("/demo-request", post(demo_request))
        .route("/feedback", post(feedback))
}

/// Public routes on a hosted tenant: feedback only. A tenant is already a
/// provisioned demo, so there is nothing to request.
pub fn tenant_routes() -> Router<AppState> {
    Router::new()
        .route("/funnel-status", get(funnel_status))
        .route("/feedback", post(feedback))
}

/// Admin routes, mounted under `/api/admin`.
pub fn admin_routes() -> Router<AppState> {
    Router::new()
        .route("/prospects", get(list_prospects))
        .route("/prospects/{id}/status", put(set_prospect_status))
        .route("/prospects/{id}/resend", post(resend_prospect_email))
        .route("/prospects/export", get(export_prospects))
        .route("/feedback", get(list_feedback))
        .route("/feedback/{id}/status", put(set_feedback_status))
        .route("/feedback/export", get(export_feedback))
}

// ---------------------------------------------------------------------------
// Validation
// ---------------------------------------------------------------------------

/// Domains that are personal/free mail, not a hospital.
///
/// A demo request is a professional enquiry; a private address means the form
/// is being used for something else, and the blocklist keeps the registry
/// honest. Matched on the whole domain and on the common subdomain families.
const FREE_MAIL_DOMAINS: &[&str] = &[
    "gmail.com", "googlemail.com", "yahoo.com", "yahoo.fr", "yahoo.co.uk", "yahoo.es",
    "yahoo.it", "yahoo.de", "hotmail.com", "hotmail.fr", "hotmail.es", "hotmail.it",
    "outlook.com", "outlook.fr", "live.com", "live.fr", "msn.com", "icloud.com", "me.com",
    "mac.com", "aol.com", "protonmail.com", "proton.me", "pm.me", "mail.com", "gmx.com",
    "gmx.net", "gmx.fr", "gmx.de", "web.de", "freenet.de", "orange.fr", "wanadoo.fr",
    "free.fr", "laposte.net", "sfr.fr", "bbox.fr", "numericable.fr", "t-online.de",
    "arcor.de", "bluewin.ch", "sunrise.ch", "ptr.co.uk", "virginmedia.com", "sky.com",
];

fn is_free_mail(domain: &str) -> bool {
    let d = domain.to_lowercase();
    if FREE_MAIL_DOMAINS.contains(&d.as_str()) {
        return true;
    }
    // Subdomain families (e.g. fr.yahoo.com, mail.gmx.net).
    d.ends_with(".yahoo.com")
        || d.ends_with(".hotmail.com")
        || d.ends_with(".outlook.com")
        || d.ends_with(".gmx.net")
        || d.ends_with(".gmx.com")
}

/// Validate and normalise an email address. Returns the lowercased address.
fn validate_email(raw: &str) -> Result<String, ApiError> {
    let email = raw.trim().to_lowercase();
    if email.len() > 254 {
        return Err(ApiError::BadRequest("email address is too long".into()));
    }
    let (local, domain) = email
        .split_once('@')
        .ok_or_else(|| ApiError::BadRequest("a valid email address is required".into()))?;
    if local.is_empty() || local.len() > 64 || domain.is_empty() {
        return Err(ApiError::BadRequest("a valid email address is required".into()));
    }
    if local.contains('@') || !domain.contains('.') || domain.contains(' ') || email.contains(' ') {
        return Err(ApiError::BadRequest("a valid email address is required".into()));
    }
    if is_free_mail(domain) {
        return Err(ApiError::BadRequest(
            "a professional email address is required (no personal or free-mail domains)"
                .into(),
        ));
    }
    Ok(email)
}

fn validate_hospital_name(raw: &str) -> Result<String, ApiError> {
    let name = raw.trim();
    if name.len() < 2 || name.chars().count() > 120 {
        return Err(ApiError::BadRequest(
            "the hospital name must be between 2 and 120 characters".into(),
        ));
    }
    Ok(name.to_owned())
}

fn validate_message(raw: &str) -> Result<String, ApiError> {
    let msg = raw.trim();
    if msg.is_empty() || msg.chars().count() > 2000 {
        return Err(ApiError::BadRequest(
            "the message must be between 1 and 2000 characters".into(),
        ));
    }
    Ok(msg.to_owned())
}

/// The base URL emails and responses point at.
/// The authority (host, optionally with port) the request was addressed to.
///
/// HTTP/1.1 clients spell it in `Host`; HTTP/2 clients (browsers and curl over
/// TLS) send it as the `:authority` pseudo-header, which Hyper stores on the
/// request URI instead of in `HeaderMap`. Reading only `Host` fell back to
/// `localhost`, dropping the port on the dev stack and making the emailed demo
/// link unreachable. A proxy's `X-Forwarded-Host` wins over both because that
/// is the public origin the prospect actually reaches.
fn request_authority<'a>(headers: &'a HeaderMap, uri: &'a Uri) -> Option<&'a str> {
    headers
        .get("x-forwarded-host")
        .or_else(|| headers.get(header::HOST))
        .and_then(|v| v.to_str().ok())
        .or_else(|| uri.authority().map(|a| a.as_str()))
}

fn base_url(state: &AppState, headers: &HeaderMap, uri: &Uri) -> String {
    if let Some(url) = &state.config.public_url {
        return url.clone();
    }
    // Behind a TLS-terminating proxy the process serves plain HTTP but the
    // browser is on HTTPS: the proxy's X-Forwarded-Proto is the scheme the
    // demo link must carry, or the emailed URL points at an http origin.
    let forwarded = headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().to_ascii_lowercase());
    let scheme = match forwarded.as_deref() {
        Some("https") => "https",
        Some("http") => "http",
        _ => {
            if state.serving_tls {
                "https"
            } else {
                "http"
            }
        }
    };
    let host = request_authority(headers, uri).unwrap_or("localhost");
    format!("{scheme}://{host}")
}

/// Count one accepted public submission against a persistent per-IP window.
///
/// The counter lives in the registry database so the limit survives a server
/// restart; an in-memory map handed the quota back every time the process
/// bounced. Returns false once the source is over `max` (and records nothing
/// once over the limit in the old map; here the upsert keeps counting, which
/// does not change the verdict). A non-positive `max` disables the limiter.
async fn rate_allow(
    registry: &PgPool,
    kind: &str,
    ip: IpAddr,
    max: u32,
    window_secs: i64,
) -> Result<bool, sqlx::Error> {
    if max == 0 {
        return Ok(true);
    }
    let count: Option<i32> = sqlx::query_scalar::<_, i32>(
        "INSERT INTO funnel_rate_windows (kind, ip, window_start, count)
         VALUES ($1, $2, now(), 1)
         ON CONFLICT (kind, ip) DO UPDATE SET
           window_start = CASE
             WHEN funnel_rate_windows.window_start <= now() - make_interval(secs => $3)
             THEN now() ELSE funnel_rate_windows.window_start END,
           count = CASE
             WHEN funnel_rate_windows.window_start <= now() - make_interval(secs => $3)
             THEN 1 ELSE funnel_rate_windows.count + 1 END
         RETURNING count",
    )
    .bind(kind)
    .bind(ip.to_string())
    .bind(window_secs)
    .fetch_optional(registry)
    .await?;
    Ok(count.map(|c| c <= max as i32).unwrap_or(true))
}

// ---------------------------------------------------------------------------
// Public: funnel status
// ---------------------------------------------------------------------------

#[derive(Serialize)]
struct FunnelStatus {
    demo_requests: bool,
    feedback: bool,
    production: bool,
    /// The hospital's registered name. On a hosted tenant this is the
    /// prospect's own name, so the login screen can show which hospital's demo
    /// it is and label it as a demonstration before anyone signs in.
    hospital_name: Option<String>,
}

async fn funnel_status(State(state): State<AppState>) -> Json<FunnelStatus> {
    let production = state.in_production();
    let hospital_name: Option<String> =
        sqlx::query_scalar("SELECT name FROM hospitals ORDER BY id LIMIT 1")
            .fetch_optional(&state.pool)
            .await
            .ok()
            .flatten();
    Json(FunnelStatus {
        // A hosted tenant is already a demo: its login screen offers the
        // credentials form and feedback only, never a demo-request tab (the
        // tenant router has no demo-request endpoint behind it).
        demo_requests: !production && state.tenant_slug.is_none(),
        feedback: !production,
        production,
        hospital_name,
    })
}

// ---------------------------------------------------------------------------
// Public: demo request
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct DemoRequest {
    hospital_name: String,
    email: String,
    #[serde(default)]
    locale: Option<String>,
}

#[derive(Serialize)]
struct DemoRequestResponse {
    ok: bool,
    slug: String,
    demo_url: String,
    email_sent: bool,
    expires_at: DateTime<Utc>,
}

async fn demo_request(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    uri: Uri,
    Json(req): Json<DemoRequest>,
) -> ApiResult<Json<DemoRequestResponse>> {
    if state.in_production() {
        return Err(ApiError::Blocked(
            "funnel_disabled",
            "demo requests are disabled in production mode".into(),
        ));
    }

    let hospital_name = validate_hospital_name(&req.hospital_name)?;
    let email = validate_email(&req.email)?;
    let locale = req.locale.as_deref().unwrap_or("fr").to_lowercase();

    let registry = state.registry();

    // The slot is consumed only once the submission passed validation, so a
    // malformed request never eats a legitimate sender's quota. The counter is
    // persistent, so a restart does not hand the sender its quota back.
    let allowed = rate_allow(
        registry,
        "demo_request",
        peer.ip(),
        state.config.demo_request_limit_per_ip,
        3600,
    )
    .await
    .map_err(|e| ApiError::Internal(e.to_string()))?;
    if !allowed {
        return Err(ApiError::TooManyRequests(
            "too_many_demo_requests",
            "too many demo requests from this address; try again later".into(),
        ));
    }

    // Allocate the slug and persist the prospect in one retried step: a
    // concurrent request for the same hospital name collides on the unique
    // slug index, and the loser simply takes the next candidate instead of
    // failing the whole request. Persisting before provisioning means a failed
    // provision still leaves the lead in the registry, with the failure in
    // `notes`.
    let slug = tenant::reserve_slug(registry, &hospital_name, &email, &locale)
        .await
        .map_err(|e| ApiError::Internal(e.to_string()))?;

    let base = base_url(&state, &headers, &uri);
    let provisioned = match tenant::provision(&state, &slug, &hospital_name, &locale, &base).await
    {
        Ok(p) => p,
        Err(e) => {
            let _ = sqlx::query(
                "UPDATE prospects SET notes = $2, updated_at = now() WHERE slug = $1",
            )
            .bind(&slug)
            .bind(format!("provisioning failed: {e}"))
            .execute(registry)
            .await;
            tracing::error!(%slug, %e, "demo tenant provisioning failed");
            return Err(ApiError::Internal(
                "the demo could not be prepared; the team has been notified".into(),
            ));
        }
    };

    sqlx::query(
        "UPDATE prospects SET status = 'provisioned', demo_expires_at = $2, updated_at = now()
          WHERE slug = $1",
    )
    .bind(&slug)
    .bind(provisioned.expires_at)
    .execute(registry)
    .await
    .map_err(|e| ApiError::Internal(e.to_string()))?;

    // Build the email payload once; both messages share it.
    let accounts: Vec<AccountLine> = provisioned
        .accounts
        .iter()
        .map(|a| AccountLine {
            username: a.username.clone(),
            password: a.password.clone(),
            label: account_label(&a.role, a.grant.as_ref(), &locale),
        })
        .collect();
    let demo = DemoEmail {
        hospital_name: hospital_name.clone(),
        prospect_email: email.clone(),
        locale: locale.clone(),
        demo_url: provisioned.demo_url.clone(),
        expires_at: provisioned.expires_at,
        accounts,
        prospect_email_sent: false,
    };

    let email_sent = if mail::smtp_configured(&state.config) {
        match mail::send_prospect(&state.config, &demo).await {
            Ok(()) => {
                let updated = sqlx::query(
                    "UPDATE prospects SET email_sent = true, email_error = NULL,
                            status = 'emailed', updated_at = now()
                      WHERE slug = $1",
                )
                .bind(&slug)
                .execute(registry)
                .await;
                if let Err(e) = updated {
                    tracing::error!(%slug, %e, "prospect email sent but registry update failed");
                }
                true
            }
            Err(e) => {
                tracing::warn!(%slug, %e, "prospect email failed");
                let _ = sqlx::query(
                    "UPDATE prospects SET email_error = $2, status = 'provisioned',
                            updated_at = now() WHERE slug = $1",
                )
                .bind(&slug)
                .bind(&e)
                .execute(registry)
                .await;
                false
            }
        }
    } else {
        let _ = sqlx::query(
            "UPDATE prospects SET email_error = $2, status = 'provisioned',
                    updated_at = now() WHERE slug = $1",
        )
        .bind(&slug)
        .bind("SMTP is not configured on this server")
        .execute(registry)
        .await;
        false
    };

    // Team notification, best effort: a failure here is recorded, not fatal.
    let mut team = demo.clone();
    team.prospect_email_sent = email_sent;
    if mail::smtp_configured(&state.config) {
        match mail::send_team(&state.config, &team).await {
            Ok(()) => {
                let _ = sqlx::query(
                    "UPDATE prospects SET notify_sent = true, updated_at = now() WHERE slug = $1",
                )
                .bind(&slug)
                .execute(registry)
                .await;
            }
            Err(e) => {
                let _ = sqlx::query(
                    "UPDATE prospects SET notify_error = $2, updated_at = now() WHERE slug = $1",
                )
                .bind(&slug)
                .bind(&e)
                .execute(registry)
                .await;
            }
        }
    } else {
        // Recorded like a failed send: the team never got the notification, and
        // the registry has to say why rather than leaving notify_error empty.
        let _ = sqlx::query(
            "UPDATE prospects SET notify_error = $2, updated_at = now() WHERE slug = $1",
        )
        .bind(&slug)
        .bind("SMTP is not configured on this server")
        .execute(registry)
        .await;
    }

    Ok(Json(DemoRequestResponse {
        ok: true,
        slug: provisioned.slug,
        demo_url: provisioned.demo_url,
        email_sent,
        expires_at: provisioned.expires_at,
    }))
}

/// Human label for a generated account, in the prospect's language.
fn account_label(role: &str, grant: Option<&(String, String)>, locale: &str) -> String {
    let lang = match locale.trim().to_lowercase().as_str() {
        "fr" => "fr",
        "en" => "en",
        "de" => "de",
        "es" => "es",
        "it" => "it",
        "nl" => "nl",
        "pl" => "pl",
        _ => "en",
    };
    let (administration, bed_management, coordinator, read_only) = match lang {
        "fr" => ("Administration", "Gestion des lits", "Coordinateur d'unité", "Lecture seule"),
        "en" => ("Administration", "Bed management", "Unit coordinator", "Read-only"),
        "de" => ("Verwaltung", "Bettenverwaltung", "Stationskoordinator", "Nur Leserechte"),
        "es" => ("Administración", "Gestión de camas", "Coordinador de unidad", "Solo lectura"),
        "it" => ("Amministrazione", "Gestione dei letti", "Coordinatore di unità", "Sola lettura"),
        "nl" => ("Beheer", "Bedbeheer", "Afdelingscoördinator", "Alleen lezen"),
        "pl" => ("Administracja", "Zarządzanie łóżkami", "Koordynator oddziału", "Tylko odczyt"),
        _ => unreachable!("locale match only yields known languages"),
    };
    let base = match role {
        "admin" => administration,
        "bed_manager" => bed_management,
        "unit_coordinator" => coordinator,
        _ => read_only,
    };
    match grant {
        Some((module, module_role)) => format!("{base} · {module} ({module_role})"),
        None => base.to_owned(),
    }
}

// ---------------------------------------------------------------------------
// Public: feedback
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct FeedbackRequest {
    category: String,
    message: String,
    #[serde(default)]
    hospital_name: Option<String>,
    #[serde(default)]
    email: Option<String>,
    #[serde(default)]
    source: Option<String>,
}

async fn feedback(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Json(req): Json<FeedbackRequest>,
) -> ApiResult<Json<serde_json::Value>> {
    if state.in_production() {
        return Err(ApiError::Blocked(
            "funnel_disabled",
            "feedback is disabled in production mode".into(),
        ));
    }

    if req.category != "comment" && req.category != "improvement" {
        return Err(ApiError::BadRequest(
            "category must be `comment` or `improvement`".into(),
        ));
    }
    let message = validate_message(&req.message)?;
    let email = match req.email.as_deref() {
        Some(e) if !e.trim().is_empty() => Some(validate_email(e)?),
        _ => None,
    };
    let hospital_name = req
        .hospital_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(120).collect::<String>());

    let registry = state.registry();
    let allowed = rate_allow(
        registry,
        "feedback",
        peer.ip(),
        state.config.feedback_limit_per_ip,
        3600,
    )
    .await
    .map_err(|e| ApiError::Internal(e.to_string()))?;
    if !allowed {
        return Err(ApiError::TooManyRequests(
            "too_many_feedback",
            "too many messages from this address; try again later".into(),
        ));
    }

    // A tenant's feedback is always tagged as demo, whichever screen sent it:
    // a signed-in tenant app posts `source: "app"`, but the message came from
    // a hosted demonstration, and the admin registry has to say so. The main
    // instance records whatever source the client sent, clamped to the known
    // set.
    let source = if state.tenant_slug.is_some() {
        "demo".to_owned()
    } else {
        match req.source.as_deref() {
            Some("login") | Some("app") | Some("demo") => req.source.clone().unwrap(),
            _ => "login".to_owned(),
        }
    };

    sqlx::query(
        "INSERT INTO feedback (id, category, message, hospital_name, email, source, tenant_slug)
         VALUES ($1,$2,$3,$4,$5,$6,$7)",
    )
    .bind(Uuid::new_v4())
    .bind(&req.category)
    .bind(&message)
    .bind(hospital_name)
    .bind(email)
    .bind(&source)
    .bind(state.tenant_slug.as_deref())
    .execute(registry)
    .await
    .map_err(|e| ApiError::Internal(e.to_string()))?;

    Ok(Json(serde_json::json!({ "ok": true })))
}

// ---------------------------------------------------------------------------
// Admin: prospects
// ---------------------------------------------------------------------------

#[derive(sqlx::FromRow, Serialize)]
struct ProspectRow {
    id: Uuid,
    hospital_name: String,
    email: String,
    slug: String,
    locale: String,
    status: String,
    demo_expires_at: Option<DateTime<Utc>>,
    email_sent: bool,
    email_error: Option<String>,
    notify_sent: bool,
    notify_error: Option<String>,
    notes: Option<String>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

const PROSPECT_STATUSES: &[&str] = &[
    "new",
    "qualified",
    "provisioned",
    "emailed",
    "contacted",
    "converted",
    "declined",
    "expired",
];

async fn list_prospects(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Json<Vec<ProspectRow>>> {
    user.require(Role::Admin)?;
    if state.in_production() {
        return Err(ApiError::Blocked(
            "funnel_disabled",
            "prospect collection is disabled in production mode".into(),
        ));
    }
    let rows = sqlx::query_as::<_, ProspectRow>(
        "SELECT id, hospital_name, email, slug, locale, status, demo_expires_at,
                email_sent, email_error, notify_sent, notify_error, notes,
                created_at, updated_at
           FROM prospects ORDER BY created_at DESC LIMIT 500",
    )
    .fetch_all(state.registry())
    .await?;
    Ok(Json(rows))
}

#[derive(Deserialize)]
struct ProspectStatusUpdate {
    status: String,
    #[serde(default)]
    notes: Option<String>,
}

async fn set_prospect_status(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(body): Json<ProspectStatusUpdate>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(Role::Admin)?;
    if state.in_production() {
        return Err(ApiError::Blocked(
            "funnel_disabled",
            "prospect collection is disabled in production mode".into(),
        ));
    }
    if !PROSPECT_STATUSES.contains(&body.status.as_str()) {
        return Err(ApiError::BadRequest(format!(
            "status must be one of: {}",
            PROSPECT_STATUSES.join(", ")
        )));
    }
    sqlx::query("UPDATE prospects SET status = $2, notes = COALESCE($3, notes), updated_at = now() WHERE id = $1")
        .bind(id)
        .bind(&body.status)
        .bind(body.notes.as_deref())
        .execute(state.registry())
        .await?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

#[derive(sqlx::FromRow)]
struct ResendProspect {
    hospital_name: String,
    email: String,
    slug: String,
    locale: String,
    demo_expires_at: Option<DateTime<Utc>>,
    email_sent: bool,
}

/// Send fresh demo credentials to a prospect whose credential email failed.
///
/// Credentials are never stored on the server, so a resend cannot repeat the
/// original passwords: it rotates every tenant account password (only the new
/// hashes are written to the tenant database) and emails the new plaintext
/// credentials to the prospect. It is refused once an email was already sent,
/// because rotating passwords and then failing to deliver would break the
/// credentials the prospect already holds. The fresh credentials never travel
/// back over HTTP; only the email carries them.
async fn resend_prospect_email(
    State(state): State<AppState>,
    user: AuthUser,
    headers: HeaderMap,
    uri: Uri,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(Role::Admin)?;
    if state.in_production() {
        return Err(ApiError::Blocked(
            "funnel_disabled",
            "prospect collection is disabled in production mode".into(),
        ));
    }
    let registry = state.registry();
    // Serialise resends for one prospect: the row lock makes a second caller
    // wait, then see the outcome of the first instead of rotating passwords
    // underneath the credentials it is about to email.
    let mut tx = registry
        .begin()
        .await
        .map_err(|e| ApiError::Internal(format!("could not begin resend transaction: {e}")))?;
    let prospect = sqlx::query_as::<_, ResendProspect>(
        "SELECT hospital_name, email, slug, locale, demo_expires_at, email_sent
           FROM prospects WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(prospect) = prospect else {
        return Err(ApiError::NotFound("no such prospect".into()));
    };
    if prospect.email_sent {
        return Err(ApiError::BadRequest(
            "credentials were already emailed; resend only repairs a failed send".into(),
        ));
    }
    if !tenant::valid_slug(&prospect.slug) {
        return Err(ApiError::BadRequest(
            "this prospect has no valid demo slug".into(),
        ));
    }
    let Some(expires_at) = prospect.demo_expires_at else {
        return Err(ApiError::BadRequest(
            "the demo was never provisioned, so there are no credentials to send".into(),
        ));
    };
    if expires_at <= Utc::now() {
        return Err(ApiError::BadRequest(
            "the demo has expired; ask for a new demonstration instead".into(),
        ));
    }

    let tenant_pool = tenant::tenant_pool_for(&state, &prospect.slug)
        .await
        .map_err(|e| ApiError::NotFound(format!("tenant database unavailable: {e}")))?;
    let accounts = seed::regenerate_tenant_credentials(&tenant_pool, &prospect.slug)
        .await
        .map_err(ApiError::Internal)?;

    let base = base_url(&state, &headers, &uri);
    let demo = DemoEmail {
        hospital_name: prospect.hospital_name.clone(),
        prospect_email: prospect.email.clone(),
        locale: prospect.locale.clone(),
        demo_url: format!("{base}/t/{}/", prospect.slug),
        expires_at,
        accounts: accounts
            .iter()
            .map(|a| AccountLine {
                username: a.username.clone(),
                password: a.password.clone(),
                label: account_label(&a.role, a.grant.as_ref(), &prospect.locale),
            })
            .collect(),
        prospect_email_sent: false,
    };

    let mut failure: Option<String> = None;
    let email_sent = if mail::smtp_configured(&state.config) {
        match mail::send_prospect(&state.config, &demo).await {
            Ok(()) => true,
            Err(e) => {
                failure = Some(e);
                false
            }
        }
    } else {
        failure = Some("SMTP is not configured on this server".into());
        false
    };

    if email_sent {
        sqlx::query(
            "UPDATE prospects SET email_sent = true, email_error = NULL,
                    status = CASE WHEN status IN ('new','qualified','provisioned')
                                  THEN 'emailed' ELSE status END,
                    updated_at = now()
              WHERE id = $1",
        )
        .bind(id)
        .execute(&mut *tx)
        .await?;
    } else {
        let err = failure.clone().unwrap_or_else(|| "email send failed".into());
        sqlx::query(
            "UPDATE prospects SET email_sent = false, email_error = $2, updated_at = now()
              WHERE id = $1",
        )
        .bind(id)
        .bind(&err)
        .execute(&mut *tx)
        .await?;
        tracing::warn!(%id, %err, "resend of prospect credentials failed");
    }

    tx.commit()
        .await
        .map_err(|e| ApiError::Internal(format!("could not commit resend transaction: {e}")))?;

    Ok(Json(serde_json::json!({
        "ok": true,
        "email_sent": email_sent,
        "error": failure,
    })))
}

async fn export_prospects(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Response> {
    user.require(Role::Admin)?;
    if state.in_production() {
        return Err(ApiError::Blocked(
            "funnel_disabled",
            "prospect collection is disabled in production mode".into(),
        ));
    }
    let rows = sqlx::query_as::<_, ProspectRow>(
        "SELECT id, hospital_name, email, slug, locale, status, demo_expires_at,
                email_sent, email_error, notify_sent, notify_error, notes,
                created_at, updated_at
           FROM prospects ORDER BY created_at DESC",
    )
    .fetch_all(state.registry())
    .await?;

    let mut out = String::from(
        "hospital_name,email,slug,locale,status,demo_expires_at,email_sent,email_error,notify_sent,notify_error,notes,created_at,updated_at\n",
    );
    for r in rows {
        out.push_str(&format!(
            "{},{},{},{},{},{},{},{},{},{},{},{},{}\n",
            csv(&r.hospital_name),
            csv(&r.email),
            csv(&r.slug),
            csv(&r.locale),
            csv(&r.status),
            csv(&r.demo_expires_at.map(|d| d.to_rfc3339()).unwrap_or_default()),
            r.email_sent,
            csv(&r.email_error.unwrap_or_default()),
            r.notify_sent,
            csv(&r.notify_error.unwrap_or_default()),
            csv(&r.notes.unwrap_or_default()),
            csv(&r.created_at.to_rfc3339()),
            csv(&r.updated_at.to_rfc3339()),
        ));
    }
    Ok(csv_response("prospects", out))
}

// ---------------------------------------------------------------------------
// Admin: feedback
// ---------------------------------------------------------------------------

#[derive(sqlx::FromRow, Serialize)]
struct FeedbackRow {
    id: Uuid,
    category: String,
    message: String,
    hospital_name: Option<String>,
    email: Option<String>,
    source: String,
    tenant_slug: Option<String>,
    status: String,
    note: Option<String>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

const FEEDBACK_STATUSES: &[&str] = &["new", "reviewed", "planned", "done", "archived"];

async fn list_feedback(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Json<Vec<FeedbackRow>>> {
    user.require(Role::Admin)?;
    if state.in_production() {
        return Err(ApiError::Blocked(
            "funnel_disabled",
            "feedback collection is disabled in production mode".into(),
        ));
    }
    let rows = sqlx::query_as::<_, FeedbackRow>(
        "SELECT id, category, message, hospital_name, email, source, tenant_slug,
                status, note, created_at, updated_at
           FROM feedback ORDER BY created_at DESC LIMIT 500",
    )
    .fetch_all(state.registry())
    .await?;
    Ok(Json(rows))
}

#[derive(Deserialize)]
struct FeedbackStatusUpdate {
    status: String,
    #[serde(default)]
    note: Option<String>,
}

async fn set_feedback_status(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(body): Json<FeedbackStatusUpdate>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(Role::Admin)?;
    if state.in_production() {
        return Err(ApiError::Blocked(
            "funnel_disabled",
            "feedback collection is disabled in production mode".into(),
        ));
    }
    if !FEEDBACK_STATUSES.contains(&body.status.as_str()) {
        return Err(ApiError::BadRequest(format!(
            "status must be one of: {}",
            FEEDBACK_STATUSES.join(", ")
        )));
    }
    sqlx::query("UPDATE feedback SET status = $2, note = COALESCE($3, note), updated_at = now() WHERE id = $1")
        .bind(id)
        .bind(&body.status)
        .bind(body.note.as_deref())
        .execute(state.registry())
        .await?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

async fn export_feedback(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Response> {
    user.require(Role::Admin)?;
    if state.in_production() {
        return Err(ApiError::Blocked(
            "funnel_disabled",
            "feedback collection is disabled in production mode".into(),
        ));
    }
    let rows = sqlx::query_as::<_, FeedbackRow>(
        "SELECT id, category, message, hospital_name, email, source, tenant_slug,
                status, note, created_at, updated_at
           FROM feedback ORDER BY created_at DESC",
    )
    .fetch_all(state.registry())
    .await?;

    let mut out = String::from(
        "category,message,hospital_name,email,source,tenant_slug,status,note,created_at,updated_at\n",
    );
    for r in rows {
        out.push_str(&format!(
            "{},{},{},{},{},{},{},{},{},{}\n",
            csv(&r.category),
            csv(&r.message),
            csv(&r.hospital_name.as_deref().unwrap_or("")),
            csv(&r.email.as_deref().unwrap_or("")),
            csv(&r.source),
            csv(&r.tenant_slug.as_deref().unwrap_or("")),
            csv(&r.status),
            csv(&r.note.as_deref().unwrap_or("")),
            csv(&r.created_at.to_rfc3339()),
            csv(&r.updated_at.to_rfc3339()),
        ));
    }
    Ok(csv_response("feedback", out))
}

// ---------------------------------------------------------------------------
// CSV helpers
// ---------------------------------------------------------------------------

type Response = axum::response::Response;

/// RFC-4180 quoting: wrap in quotes when the value contains a comma, quote or
/// newline, doubling any embedded quote.
fn csv(value: &str) -> String {
    if value.contains(',') || value.contains('"') || value.contains('\n') || value.contains('\r') {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_owned()
    }
}

/// A UTF-8 CSV download. The BOM is what makes Excel read it as UTF-8 instead
/// of mangling accented hospital names.
fn csv_response(name: &str, body: String) -> Response {
    use axum::response::IntoResponse;
    let stamp = Utc::now().format("%Y%m%d");
    let filename = format!("{name}-{stamp}.csv");
    let disposition = axum::http::HeaderValue::from_str(&format!(
        "attachment; filename=\"{filename}\""
    ))
    .unwrap_or_else(|_| axum::http::HeaderValue::from_static("attachment"));
    (
        StatusCode::OK,
        [
            (
                header::CONTENT_TYPE,
                axum::http::HeaderValue::from_static("text/csv; charset=utf-8"),
            ),
            (header::CONTENT_DISPOSITION, disposition),
        ],
        format!("\u{FEFF}{body}"),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_labels_follow_the_prospect_locale() {
        let cases = [
            ("fr", "Administration", "Gestion des lits", "Coordinateur d'unité", "Lecture seule"),
            ("en", "Administration", "Bed management", "Unit coordinator", "Read-only"),
            ("de", "Verwaltung", "Bettenverwaltung", "Stationskoordinator", "Nur Leserechte"),
            ("es", "Administración", "Gestión de camas", "Coordinador de unidad", "Solo lectura"),
            ("it", "Amministrazione", "Gestione dei letti", "Coordinatore di unità", "Sola lettura"),
            ("nl", "Beheer", "Bedbeheer", "Afdelingscoördinator", "Alleen lezen"),
            ("pl", "Administracja", "Zarządzanie łóżkami", "Koordynator oddziału", "Tylko odczyt"),
        ];
        for (locale, admin, beds, coordinator, viewer) in cases {
            assert_eq!(account_label("admin", None, locale), admin);
            assert_eq!(account_label("bed_manager", None, locale), beds);
            assert_eq!(account_label("unit_coordinator", None, locale), coordinator);
            assert_eq!(account_label("viewer", None, locale), viewer);
        }
        // Unknown locales fall back to English, matching the email bodies.
        assert_eq!(account_label("admin", None, "xx"), "Administration");
        assert_eq!(account_label("bed_manager", None, "pt"), "Bed management");
        assert_eq!(account_label("viewer", None, "fr-FR"), "Read-only");
        // Case and surrounding whitespace are tolerated.
        assert_eq!(account_label("admin", None, " DE "), "Verwaltung");
    }

    #[test]
    fn account_labels_append_module_role_grants() {
        let grant = Some(("crisis".to_owned(), "coordinator".to_owned()));
        assert_eq!(
            account_label("admin", grant.as_ref(), "fr"),
            "Administration · crisis (coordinator)"
        );
        assert_eq!(
            account_label("bed_manager", grant.as_ref(), "en"),
            "Bed management · crisis (coordinator)"
        );
        assert_eq!(
            account_label("unit_coordinator", None, "es"),
            "Coordinador de unidad"
        );
        assert_eq!(account_label("viewer", None, "nl"), "Alleen lezen");
        assert_eq!(account_label("viewer", None, "pl"), "Tylko odczyt");
    }

    #[test]
    fn request_authority_reads_host_forwarded_host_and_http2_authority() {
        let mut headers = HeaderMap::new();
        headers.insert(header::HOST, "localhost:8443".parse().unwrap());
        let relative = Uri::from_static("/api/demo-request");
        assert_eq!(request_authority(&headers, &relative), Some("localhost:8443"));

        headers.insert("x-forwarded-host", "demo.example.com".parse().unwrap());
        assert_eq!(
            request_authority(&headers, &relative),
            Some("demo.example.com"),
            "the proxy's public origin wins over the upstream Host"
        );

        // HTTP/2 clients send :authority on the request URI and no Host header;
        // this is what the dev browser did, and losing the port made the emailed
        // link unreachable.
        let h2 = Uri::from_static("https://localhost:8443/t/demo/");
        assert_eq!(
            request_authority(&HeaderMap::new(), &h2),
            Some("localhost:8443")
        );
    }
}
