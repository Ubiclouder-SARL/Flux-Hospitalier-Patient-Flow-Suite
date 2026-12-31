//! Hosted demo tenants: one PostgreSQL database and one router per hospital.
//!
//! A prospect asks for a demo; the funnel handler calls [`provision`], which
//! creates `demo_<slug>`, migrates and seeds it with the prospect's hospital
//! name and a generated account set, and caches a tenant router behind
//! `/t/<slug>/`. Each tenant gets its own WebSocket hub, its own session
//! cookie name and path, and its own pool, so two hospitals signed into the
//! same browser never see each other.
//!
//! Expiry is enforced twice: [`router_for`] refuses a tenant whose
//! `demo_expires_at` has passed, and [`cleanup_loop`] drops the database for
//! good on a timer, then purges prospect rows past the retention window.
//! Production refuses every tenant outright — the dispatcher never reaches
//! this module once the one-way marker is set.

use std::sync::Arc;

use axum::extract::Path;
use axum::http::{header, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Duration, Utc};
use sqlx::postgres::PgPoolOptions;
use sqlx::PgPool;
use uuid::Uuid;

use crate::api;
use crate::error::ApiError;
use crate::seed;
use crate::state::AppState;
use crate::ws::Hub;

/// What one successful provisioning produced, ready for the email.
pub struct Provisioned {
    pub slug: String,
    pub demo_url: String,
    pub expires_at: DateTime<Utc>,
    pub accounts: Vec<seed::TenantSeedAccount>,
}

/// Is this a slug we generated (and therefore safe in a database name and a
/// URL path)? Lowercase alphanumerics and single dashes, bounded length.
pub fn valid_slug(slug: &str) -> bool {
    !slug.is_empty()
        && slug.len() <= 48
        && !slug.starts_with('-')
        && !slug.ends_with('-')
        && slug
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !slug.contains("--")
}

/// Derive a URL/database slug from a hospital name.
///
/// Accents fold to their ASCII base, anything that is not a letter or digit
/// becomes a dash, runs collapse, and the result is bounded so the database
/// name stays well inside Postgres's identifier limit. An empty result falls
/// back to `demo` rather than producing a name that cannot exist.
pub fn slug_from_hospital(name: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in name.chars() {
        for mapped in translit(ch.to_ascii_lowercase()) {
            if mapped.is_ascii_alphanumeric() {
                out.push(mapped);
                prev_dash = false;
            } else if !out.is_empty() && !prev_dash {
                out.push('-');
                prev_dash = true;
            }
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() {
        return "demo".to_owned();
    }
    out.chars().take(32).collect()
}

fn translit(c: char) -> Vec<char> {
    match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => vec!['a'],
        'è' | 'é' | 'ê' | 'ë' => vec!['e'],
        'ì' | 'í' | 'î' | 'ï' => vec!['i'],
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' => vec!['o'],
        'ù' | 'ú' | 'û' | 'ü' => vec!['u'],
        'ñ' => vec!['n'],
        'ç' => vec!['c'],
        'ß' => vec!['s', 's'],
        'æ' => vec!['a', 'e'],
        'œ' => vec!['o', 'e'],
        'ý' | 'ÿ' => vec!['y'],
        other => vec![other],
    }
}

/// Allocate a free slug and persist the prospect row in one retried step.
///
/// Two concurrent requests for the same hospital name both see the same free
/// candidate and race to insert it. The unique index on `prospects.slug`
/// settles the race: the loser gets a 23505 and retries the next candidate.
/// A candidate is also skipped while an orphan `demo_<slug>` database exists,
/// so provisioning never collides with a leftover database.
pub async fn reserve_slug(
    registry: &PgPool,
    hospital_name: &str,
    email: &str,
    locale: &str,
) -> Result<String, sqlx::Error> {
    let base = slug_from_hospital(hospital_name);
    for n in 1..1000 {
        let candidate = if n == 1 {
            base.clone()
        } else {
            format!("{base}-{n}")
        };
        let taken: Option<(i32,)> =
            sqlx::query_as("SELECT 1 FROM prospects WHERE slug = $1")
                .bind(&candidate)
                .fetch_optional(registry)
                .await?;
        let db_exists: Option<(i32,)> =
            sqlx::query_as("SELECT 1 FROM pg_database WHERE datname = $1")
                .bind(tenant_database_name(&candidate))
                .fetch_optional(registry)
                .await?;
        if taken.is_some() || db_exists.is_some() {
            continue;
        }
        let inserted = sqlx::query(
            "INSERT INTO prospects (id, hospital_name, email, slug, locale, status)
             VALUES ($1,$2,$3,$4,$5,'new')",
        )
        .bind(Uuid::new_v4())
        .bind(hospital_name)
        .bind(email)
        .bind(&candidate)
        .bind(locale)
        .execute(registry)
        .await;
        match inserted {
            Ok(_) => return Ok(candidate),
            Err(e) if is_unique_violation(&e) => continue,
            Err(e) => return Err(e),
        }
    }
    Err(sqlx::Error::Protocol(
        "could not find a free demo slug".into(),
    ))
}

fn is_unique_violation(e: &sqlx::Error) -> bool {
    matches!(e, sqlx::Error::Database(d) if d.code().as_deref() == Some("23505"))
}

/// The database name for a slug.
pub fn tenant_database_name(slug: &str) -> String {
    format!("demo_{slug}")
}

/// Swap the database name inside a connection string, keeping everything else.
fn tenant_database_url(base: &str, db: &str) -> Result<String, String> {
    let (head, query) = match base.split_once('?') {
        Some((h, q)) => (h, Some(q)),
        None => (base, None),
    };
    let (scheme, rest) = head
        .split_once("://")
        .ok_or_else(|| "database URL has no scheme".to_owned())?;
    let (authority, _old_db) = rest
        .split_once('/')
        .ok_or_else(|| "database URL has no database path".to_owned())?;
    let mut url = format!("{scheme}://{authority}/{db}");
    if let Some(q) = query {
        url.push('?');
        url.push_str(q);
    }
    Ok(url)
}

/// Connect to a tenant pool with the same sslmode defaulting as the main one.
/// How many tenant routers stay cached at once, and the pool size each one
/// holds. With Postgres's default 100 connections, 16 tenants × 4 connections
/// plus the main pool leaves headroom; beyond the cap the oldest router is
/// evicted and its pool closes (a later request rebuilds it on demand).
pub const MAX_CACHED_TENANTS: usize = 16;
const TENANT_POOL_CONNECTIONS: u32 = 4;

async fn connect_tenant_pool(url: &str) -> Result<PgPool, String> {
    let url = if url.contains("sslmode=") {
        url.to_owned()
    } else {
        let sep = if url.contains('?') { '&' } else { '?' };
        format!("{url}{sep}sslmode=disable")
    };
    PgPoolOptions::new()
        .max_connections(TENANT_POOL_CONNECTIONS)
        .min_connections(0)
        .acquire_timeout(std::time::Duration::from_secs(15))
        .connect(&url)
        .await
        .map_err(|e| format!("could not reach the tenant database: {e}"))
}

/// Open a pool on one tenant database, for an admin action that must touch the
/// tenant's own data (credential regeneration on a failed send).
pub async fn tenant_pool_for(state: &AppState, slug: &str) -> Result<PgPool, String> {
    let db = tenant_database_name(slug);
    let tenant_url = tenant_database_url(&state.config.database_url, &db)?;
    connect_tenant_pool(&tenant_url).await
}

/// Apply the shipped migrations to a tenant database.
async fn run_tenant_migrations(pool: &PgPool) -> Result<(), String> {
    sqlx::sqlx_macros::migrate!("./migrations")
        .run(pool)
        .await
        .map_err(|e| format!("tenant migration failed: {e}"))
}

/// Create, migrate and seed one tenant database, and cache its router.
///
/// The slug is allocated by the caller (the funnel persists the prospect row
/// first, so the slug must exist before provisioning starts).
pub async fn provision(
    state: &AppState,
    slug: &str,
    hospital_name: &str,
    locale: &str,
    base_url: &str,
) -> Result<Provisioned, String> {
    let registry = state.registry();
    let db = tenant_database_name(slug);

    // CREATE DATABASE cannot run inside a transaction; sqlx sends it as a
    // simple query, which is what Postgres requires. The name is a validated
    // slug (lowercase alphanumerics and dashes only), so the dynamic SQL is
    // safe; `AssertSqlSafe` records that audit.
    sqlx::query(sqlx::AssertSqlSafe(format!("CREATE DATABASE \"{db}\"")))
        .execute(registry)
        .await
        .map_err(|e| format!("could not create the tenant database: {e}"))?;

    let result = async {
        let tenant_url = tenant_database_url(&state.config.database_url, &db)?;
        let pool = connect_tenant_pool(&tenant_url).await?;
        run_tenant_migrations(&pool).await?;
        let accounts = seed::seed_tenant(&pool, hospital_name, &slug, locale).await?;
        let expires_at =
            Utc::now() + Duration::days(state.config.demo_ttl_days.max(1));

        let tenant_state = tenant_state(state, &slug, pool);
        let router = api::tenant_router(tenant_state);
        cache_tenant(state, &slug, router);

        Ok::<_, String>(Provisioned {
            slug: slug.to_owned(),
            demo_url: format!("{base_url}/t/{slug}/"),
            expires_at,
            accounts,
        })
    }
    .await;

    if result.is_err() {
        // Leave nothing half-built behind: a failed provision must not strand a
        // migrated-but-unseeded database that the next attempt would collide
        // with.
        let _ = drop_database(registry, &db).await;
    }
    result
}

/// Drop a tenant database, terminating whatever is still connected to it.
pub async fn drop_database(registry: &PgPool, db: &str) -> Result<(), String> {
    // `db` is always `demo_<validated slug>`, so the dynamic SQL is safe.
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "DROP DATABASE IF EXISTS \"{db}\" WITH (FORCE)"
    )))
    .execute(registry)
    .await
    .map_err(|e| format!("could not drop {db}: {e}"))?;
    Ok(())
}

/// Drop every `demo_*` database. Used by `promote --production`, which removes
/// demo data permanently: the hosted tenants go with it.
pub async fn drop_all_tenant_databases(registry: &PgPool) -> Result<usize, String> {
    let rows: Vec<(String,)> = sqlx::query_as(
        "SELECT datname FROM pg_database WHERE datname LIKE 'demo\\_%'",
    )
    .fetch_all(registry)
    .await
    .map_err(|e| e.to_string())?;
    let mut count = 0;
    for (name,) in rows {
        // Only drop names that match the slug rule, so a hand-made database
        // that merely starts with `demo_` is never touched.
        let slug = name.strip_prefix("demo_").unwrap_or("");
        if valid_slug(slug) {
            drop_database(registry, &name).await?;
            count += 1;
        }
    }
    Ok(count)
}

/// Build the per-tenant state: own pool, own hub, own cookie, registry pointer.
fn tenant_state(state: &AppState, slug: &str, pool: PgPool) -> AppState {
    let mut ts = AppState::new(
        pool,
        state.config.clone(),
        Arc::new(Hub::new()),
        state.serving_tls,
    );
    ts.registry_pool = Some(state.pool.clone());
    ts.tenant_slug = Some(slug.to_owned());
    ts.cookie_name = format!("pm_session_{slug}");
    ts.cookie_path = format!("/t/{slug}/");
    ts.ca_pem = state.ca_pem.clone();
    ts
}

/// The cached router for a slug, connecting and caching on a miss.
///
/// `None` means "no such live tenant": unknown slug, expired demo, or a
/// database that no longer exists. Production refuses everything with an error
/// rather than a quiet 404, so the refusal is visible in the log.
pub async fn router_for(state: &AppState, slug: &str) -> Result<Option<axum::Router>, ApiError> {
    if !valid_slug(slug) {
        return Ok(None);
    }
    if state.in_production() {
        return Err(ApiError::Forbidden(
            "demo tenants are not available in production mode".into(),
        ));
    }

    if let Some(router) = state
        .tenants
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .get(slug)
    {
        return Ok(Some(router.clone()));
    }

    let expires: Option<(DateTime<Utc>,)> =
        sqlx::query_as("SELECT demo_expires_at FROM prospects WHERE slug = $1")
            .bind(slug)
            .fetch_optional(state.registry())
            .await
            .map_err(|e| ApiError::Internal(e.to_string()))?;
    let Some((expires_at,)) = expires else {
        return Ok(None);
    };
    if expires_at <= Utc::now() {
        return Ok(None);
    }

    let db = tenant_database_name(slug);
    let tenant_url =
        tenant_database_url(&state.config.database_url, &db).map_err(ApiError::Internal)?;
    let pool = connect_tenant_pool(&tenant_url)
        .await
        .map_err(|_| ApiError::NotFound("this demo is no longer available".into()))?;

    let tenant_state = tenant_state(state, slug, pool);
    let router = api::tenant_router(tenant_state);
    cache_tenant(state, slug, router.clone());
    Ok(Some(router))
}

/// Insert a tenant router into the bounded cache, evicting the oldest entry
/// when the cap is reached. Lock order is tenants → tenant_order everywhere
/// that touches both.
fn cache_tenant(state: &AppState, slug: &str, router: axum::Router) {
    let mut map = state.tenants.lock().unwrap_or_else(|p| p.into_inner());
    if map.len() >= MAX_CACHED_TENANTS && !map.contains_key(slug) {
        let mut order = state.tenant_order.lock().unwrap_or_else(|p| p.into_inner());
        // Oldest first, skipping entries already dropped (expired/cleanup).
        let mut victim = None;
        for candidate in order.iter() {
            if map.contains_key(candidate) && candidate != slug {
                victim = Some(candidate.clone());
                break;
            }
        }
        if let Some(victim) = victim {
            order.retain(|s| s != &victim);
            map.remove(&victim);
            tracing::info!(%victim, %slug, "evicted cached tenant router to stay within the connection cap");
        } else if let Some((k, _)) = map.iter().find(|(k, _)| k.as_str() != slug) {
            let k = k.clone();
            map.remove(&k);
        }
    }
    map.insert(slug.to_owned(), router);
    let mut order = state.tenant_order.lock().unwrap_or_else(|p| p.into_inner());
    if !order.iter().any(|s| s == slug) {
        order.push_back(slug.to_owned());
    }
}

/// `GET /t/<slug>/...` → the tenant's own router, prefix stripped.
///
/// The route captures two segments (`{slug}` and the `{*rest}` wildcard), and
/// axum only hands a `Path<String>` a single capture: with two it demands the
/// tuple form. The wildcard is bound and discarded — the prefix is rebuilt
/// from the slug, not from `rest`.
pub async fn dispatch(
    axum::extract::State(state): axum::extract::State<AppState>,
    Path((slug, _rest)): Path<(String, String)>,
    req: axum::extract::Request,
) -> Response {
    forward(&state, &slug, req).await
}

/// `GET /t/<slug>/` → the tenant root.
///
/// `{*rest}` does not match an empty remainder, so the trailing-slash form
/// needs its own route; the body is the same forward, and the prefix strip
/// below turns `/t/<slug>/` into `/`. A prospect who opens an expired or
/// mistyped demo link lands on a readable page instead of a raw JSON error.
pub async fn dispatch_root(
    axum::extract::State(state): axum::extract::State<AppState>,
    Path(slug): Path<String>,
    req: axum::extract::Request,
) -> Response {
    match router_for(&state, &slug).await {
        Ok(Some(_)) => forward(&state, &slug, req).await,
        Ok(None) => demo_gone_page(),
        Err(e) => e.into_response(),
    }
}

/// The page an expired or unknown demo URL shows.
fn demo_gone_page() -> Response {
    let body = "<!doctype html><html lang=\"fr\"><head><meta charset=\"utf-8\">\
<meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
<title>Démonstration expirée — Flux Hospitalier</title>\
<style>body{margin:0;font:16px/1.5 system-ui,sans-serif;background:#134e4a;color:#fff;\
display:flex;align-items:center;justify-content:center;min-height:100vh}\
main{background:#fff;color:#134e4a;border-radius:12px;padding:2rem;max-width:34rem;\
box-shadow:0 24px 48px rgba(0,0,0,.35)}a{color:#0f766e}</style></head><body><main>\
<h1 style=\"margin-top:0\">Cette démonstration n'est plus disponible</h1>\
<p>La démonstration hébergée a expiré ou le lien est incomplet. Les données de démo sont \
effacées automatiquement à l'expiration.</p>\
<p lang=\"en\">This demo is no longer available — it has expired or the link is incomplete. \
Demo data is erased automatically on expiry.</p>\
<p><a href=\"/\">Demander une nouvelle démonstration / Request a new demo</a></p>\
</main></body></html>";
    (
        StatusCode::NOT_FOUND,
        [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
        body,
    )
        .into_response()
}

async fn forward(state: &AppState, slug: &str, req: axum::extract::Request) -> Response {
    let router = match router_for(state, slug).await {
        Ok(Some(r)) => r,
        Ok(None) => {
            return (
                StatusCode::NOT_FOUND,
                axum::Json(serde_json::json!({
                    "code": "not_found",
                    "message": "this demo is not available",
                })),
            )
                .into_response();
        }
        // Production refuses tenants with an error, not a quiet 404, so the
        // refusal is visible rather than indistinguishable from an expired demo.
        Err(e) => return e.into_response(),
    };

    // Strip `/t/<slug>` so the tenant router sees the paths it was built for
    // (`/api/...`, `/ws`, `/assets/...`), and rebuild the URI with the query
    // string intact.
    let (mut parts, body) = req.into_parts();
    let prefix = format!("/t/{slug}");
    let path = parts.uri.path();
    let rest = path.strip_prefix(&prefix).unwrap_or(path);
    let rest = if rest.is_empty() { "/" } else { rest };
    let path_and_query = match parts.uri.query() {
        Some(q) => format!("{rest}?{q}"),
        None => rest.to_owned(),
    };
    if let Ok(uri) = Uri::builder().path_and_query(path_and_query).build() {
        parts.uri = uri;
    }

    // axum 0.8 *extends* the path parameters already in the request's
    // extensions instead of replacing them: the outer `/t/{slug}/{*rest}`
    // match would leak two parameters into every `Path<>` extraction inside
    // the tenant router, breaking each one that expects a single value. The
    // extensions are therefore rebuilt from scratch, keeping only what the
    // tenant's own handlers genuinely need: the peer address it throttles with,
    // and hyper's `OnUpgrade` for the WebSocket handshake — dropping that turns
    // every tenant `/ws` into a 426 and leaves the demo without live updates.
    // axum re-inserts its own parameters when the tenant router matches.
    let peer = parts
        .extensions
        .get::<axum::extract::ConnectInfo<std::net::SocketAddr>>()
        .cloned();
    let upgrade = parts.extensions.remove::<hyper::upgrade::OnUpgrade>();
    let mut fresh = axum::http::Extensions::new();
    if let Some(p) = peer {
        fresh.insert(p);
    }
    if let Some(u) = upgrade {
        fresh.insert(u);
    }
    parts.extensions = fresh;

    let req = axum::extract::Request::from_parts(parts, body);

    let mut router = router;
    match tower_service::Service::call(&mut router, req).await {
        Ok(response) => response,
        // The router service is infallible; this arm exists only because the
        // trait demands it.
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

/// `GET /t/<slug>` → redirect to the trailing-slash form.
pub async fn root_redirect(Path(slug): Path<String>) -> Response {
    if !valid_slug(&slug) {
        return StatusCode::NOT_FOUND.into_response();
    }
    (
        StatusCode::PERMANENT_REDIRECT,
        [(header::LOCATION, format!("/t/{slug}/"))],
    )
        .into_response()
}

/// Expire tenants past their deadline, drop their databases, and purge prospect
/// rows beyond the retention window.
pub async fn cleanup_once(state: &AppState) {
    let registry = state.registry();
    let now = Utc::now();

    // Expired demos: drop the database, forget the cached router, and move the
    // prospect to `expired` unless an operator already moved it somewhere
    // meaningful (converted / declined).
    let expired: Vec<(String, String)> = sqlx::query_as(
        "SELECT slug, status FROM prospects
          WHERE demo_expires_at IS NOT NULL AND demo_expires_at <= $1",
    )
    .bind(now)
    .fetch_all(registry)
    .await
    .unwrap_or_default();

    for (slug, status) in expired {
        state
            .tenants
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(&slug);
        state
            .tenant_order
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .retain(|s| s != &slug);
        if valid_slug(&slug) {
            if let Err(e) = drop_database(registry, &tenant_database_name(&slug)).await {
                tracing::warn!(%slug, %e, "could not drop expired tenant database");
            }
        }
        if matches!(status.as_str(), "new" | "qualified" | "provisioned" | "emailed" | "contacted")
        {
            let _ = sqlx::query(
                "UPDATE prospects SET status = 'expired', updated_at = now() WHERE slug = $1",
            )
            .bind(&slug)
            .execute(registry)
            .await;
        }
    }

    // Retention: a prospect whose demo expired (or was never provisioned) more
    // than `prospect_retention_days` ago leaves the registry.
    let retention = Duration::days(state.config.prospect_retention_days.max(0));
    let cutoff = now - retention;
    let purged = sqlx::query(
        "DELETE FROM prospects
          WHERE (demo_expires_at IS NOT NULL AND demo_expires_at <= $1)
             OR (demo_expires_at IS NULL AND created_at <= $1)",
    )
    .bind(cutoff)
    .execute(registry)
    .await;
    if let Ok(r) = purged {
        if r.rows_affected() > 0 {
            tracing::info!(rows = r.rows_affected(), "purged expired prospects");
        }
    }

    // Funnel throttle rows: prune windows older than a day, so a restart does
    // not resurrect an ancient window and the table stays bounded.
    let _ = sqlx::query(
        "DELETE FROM funnel_rate_windows WHERE window_start <= now() - interval '1 day'",
    )
    .execute(registry)
    .await;

    // Orphan databases: a `demo_*` database with no prospect row behind it.
    // This catches databases left by purged rows or by a failed provision.
    if let Ok(rows) =
        sqlx::query_as::<_, (String,)>("SELECT datname FROM pg_database WHERE datname LIKE 'demo\\_%'")
            .fetch_all(registry)
            .await
    {
        let known: Vec<String> = sqlx::query_scalar("SELECT slug FROM prospects")
            .fetch_all(registry)
            .await
            .unwrap_or_default();
        for (name,) in rows {
            let slug = name.strip_prefix("demo_").unwrap_or("");
            if valid_slug(slug) && !known.iter().any(|k| k == slug) {
                if let Err(e) = drop_database(registry, &name).await {
                    tracing::warn!(%name, %e, "could not drop orphan tenant database");
                }
            }
        }
    }
}

/// The background loop: run [`cleanup_once`] on the configured interval.
pub async fn cleanup_loop(state: AppState) {
    let interval = std::time::Duration::from_secs(
        state.config.cleanup_interval_minutes.max(1) as u64 * 60,
    );
    loop {
        tokio::time::sleep(interval).await;
        cleanup_once(&state).await;
    }
}
