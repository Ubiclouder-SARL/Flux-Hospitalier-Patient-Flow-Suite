//! Login, logout and the current-user endpoint.

use axum::extract::{ConnectInfo, State};
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{Duration, Utc};
use serde::{Deserialize, Serialize};
use std::net::{IpAddr, SocketAddr};
use std::time::Duration as StdDuration;
use uuid::Uuid;

use crate::auth::{self, AuthUser};
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

#[derive(Deserialize)]
pub struct LoginRequest {
    pub username: String,
    pub password: String,
}

#[derive(Serialize)]
pub struct LoginResponse {
    pub token: String,
    /// The CSRF token the browser must echo in `X-CSRF-Token` on every
    /// state-changing request made with the session cookie. Derived from the
    /// session token, not the session token itself, so storing it somewhere
    /// script can read costs nothing. See [`crate::auth::csrf_token`].
    pub csrf_token: String,
    pub user: CurrentUser,
}

#[derive(Serialize)]
pub struct CurrentUser {
    pub id: Uuid,
    pub username: String,
    pub display_name: String,
    pub role: String,
    pub locale: String,
    pub unit_scope: Vec<Uuid>,
    /// The module axis, as granted. Admins hold everything implicitly, which the
    /// registry applies at check time rather than by listing it here.
    pub module_access: Vec<crate::auth::ModuleGrant>,
    /// Whether this account may export at all. Reported so the UI can hide the
    /// export surface — but the server enforces it independently on every call;
    /// this field is a convenience, never the control.
    pub export_allowed: bool,
    /// The CSRF token for this session, returned by `/api/auth/me` so a page
    /// reload can re-acquire it without the login response. `None` where it is
    /// not being handed out (the login response carries it at the top level).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub csrf_token: Option<String>,
}

impl From<&AuthUser> for CurrentUser {
    fn from(u: &AuthUser) -> Self {
        Self {
            id: u.id,
            username: u.username.clone(),
            display_name: u.display_name.clone(),
            role: AuthUser::role_to_str(u.role).to_owned(),
            locale: u.locale.clone(),
            unit_scope: u.unit_scope.clone(),
            module_access: u.module_access.clone(),
            // The *effective* answer, not the raw column: an admin sees the
            // tab without needing a row switched on, which is what the gate
            // actually does.
            export_allowed: u.may_export(),
            csrf_token: None,
        }
    }
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/login", post(login))
        .route("/logout", post(logout))
        .route("/me", get(me))
        .route("/ws-ticket", post(ws_ticket))
}

async fn login(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Json(req): Json<LoginRequest>,
) -> ApiResult<axum::response::Response> {
    let ip: IpAddr = peer.ip();
    // Failures are counted per source before any hashing, so a spray or a
    // lockout-DoS is refused cheaply rather than burning an Argon2 hash per
    // guess. A genuine success clears the tally (see below).
    let throttle_max = state.config.max_failed_logins_per_ip;
    let throttle_window =
        StdDuration::from_secs(state.config.login_throttle_minutes.max(1) as u64 * 60);
    if state.login_throttle.is_throttled(ip, throttle_max) {
        crate::audit::record(
            &state.pool,
            None,
            "login.throttled",
            "ip",
            None,
            serde_json::json!({ "ip": ip.to_string() }),
        )
        .await;
        return Err(ApiError::TooManyRequests(
            "too_many_logins",
            "too many failed logins from this address; try again later".into(),
        ));
    }

    let username = req.username.trim().to_lowercase();
    if username.is_empty() || req.password.is_empty() {
        return Err(ApiError::Unauthorized(
            "username and password are required".into(),
        ));
    }

    // Production accepts only real accounts. A `demo-*` name is refused before
    // the lookup with the same generic answer as a bad password: the demo
    // accounts were deleted at promotion, and an old client or a stray request
    // must not be able to make them look present again.
    if state.in_production() && username.starts_with("demo-") {
        auth::dummy_verify(&req.password);
        state.login_throttle.record_failure(ip, throttle_window);
        crate::audit::record(
            &state.pool,
            None,
            "login.failed",
            "user",
            None,
            serde_json::json!({
                "username": username.chars().take(64).collect::<String>(),
                "reason": "demo_account_refused_in_production",
            }),
        )
        .await;
        return Err(ApiError::Unauthorized(
            "invalid username or password".into(),
        ));
    }

    let row: Option<UserRow> = sqlx::query_as(
        "SELECT id, username, display_name, password_hash, role, locale, unit_scope, is_active, export_allowed, failed_logins, locked_until
           FROM users WHERE lower(username) = $1",
    )
    .bind(&username)
    .fetch_optional(&state.pool)
    .await?;

    let Some(user) = row else {
        // Burn the same Argon2 cost as a real account would, then give the
        // same answer as a bad password. Without the dummy verify the missing-
        // user path returns in microseconds while a real account costs tens of
        // milliseconds, which is a reliable username oracle even with matched
        // text.
        auth::dummy_verify(&req.password);
        state.login_throttle.record_failure(ip, throttle_window);
        // Recorded the way a wrong password is, because at the terminal the two
        // are indistinguishable: a mistyped name earns this same 401, and an
        // operator asking "why can't they get in" is left with nothing at all
        // when the only answer we keep is silence. The tally above bounds how
        // many rows anyone can cause, and the name is truncated because it is
        // unauthenticated input — the log is not somewhere to store a payload.
        crate::audit::record(
            &state.pool,
            None,
            "login.failed",
            "user",
            None,
            serde_json::json!({
                "username": username.chars().take(64).collect::<String>(),
                "reason": "unknown_user",
            }),
        )
        .await;
        return Err(ApiError::Unauthorized(
            "invalid username or password".into(),
        ));
    };

    // Verify first, on every existing-account attempt, before any lock check:
    // the hash work is then identical whether the account is locked or not, so
    // neither timing nor the response distinguishes "exists but locked" from a
    // plain failed login (both are the same generic 401).
    let verified = auth::verify_password(&req.password, &user.password_hash);

    let locked = user.locked_until.map(|l| l > Utc::now()).unwrap_or(false);
    if locked {
        // Generic, identical to a bad password: do not confirm the account
        // exists or hand out the exact unlock time as a lockout oracle. Still a
        // failed attempt from this source, so it counts toward the IP tally.
        state.login_throttle.record_failure(ip, throttle_window);
        // Same reasoning as above: the response stays generic, the record is
        // ours alone, and without it a locked account that keeps being retried
        // looks identical to an account nobody ever tried.
        crate::audit::record(
            &state.pool,
            None,
            "login.failed",
            "user",
            Some(user.id),
            serde_json::json!({ "username": username, "reason": "locked" }),
        )
        .await;
        return Err(ApiError::Unauthorized(
            "invalid username or password".into(),
        ));
    }

    // A deactivated account gets the same generic answer, for the same reasons
    // as a locked one. The distinction is real — somebody switched the account
    // off — but it belongs in the audit trail, not in the response. Note what
    // is *not* touched: the account's own failure counter. Its door is already
    // shut by decision, not by suspicion, and failed tries against it must not
    // rewrite that state. This is the check that makes `is_active` mean
    // something; without it the column would be decoration and a deactivated
    // demo account would still log in.
    if !user.is_active {
        state.login_throttle.record_failure(ip, throttle_window);
        crate::audit::record(
            &state.pool,
            None,
            "login.failed",
            "user",
            Some(user.id),
            serde_json::json!({ "username": username, "reason": "inactive" }),
        )
        .await;
        return Err(ApiError::Unauthorized(
            "invalid username or password".into(),
        ));
    }

    if !verified {
        state.login_throttle.record_failure(ip, throttle_window);
        let failures = user.failed_logins + 1;
        let lock = if failures >= state.config.max_failed_logins as i32 {
            Some(Utc::now() + Duration::minutes(state.config.lockout_minutes))
        } else {
            None
        };
        sqlx::query("UPDATE users SET failed_logins = $1, locked_until = $2 WHERE id = $3")
            .bind(failures)
            .bind(lock)
            .bind(user.id)
            .execute(&state.pool)
            .await?;

        crate::audit::record(
            &state.pool,
            None,
            "login.failed",
            "user",
            Some(user.id),
            serde_json::json!({ "username": username, "failures": failures }),
        )
        .await;

        return Err(ApiError::Unauthorized(
            "invalid username or password".into(),
        ));
    }

    let (raw, hash) = auth::new_session_token();
    let expires = Utc::now() + Duration::hours(state.config.session_ttl_hours);

    sqlx::query(
        "INSERT INTO sessions (id, user_id, token_hash, expires_at) VALUES ($1, $2, $3, $4)",
    )
    .bind(Uuid::now_v7())
    .bind(user.id)
    .bind(&hash)
    .bind(expires)
    .execute(&state.pool)
    .await?;

    sqlx::query(
        "UPDATE users SET failed_logins = 0, locked_until = NULL, last_login_at = now() WHERE id = $1",
    )
    .bind(user.id)
    .execute(&state.pool)
    .await?;

    // A genuine login proves this source is not spraying: reset its tally so a
    // ward that fat-fingered a few passwords is not one mistake from being cut
    // off behind a shared NAT.
    state.login_throttle.record_success(ip);

    let authed = AuthUser {
        id: user.id,
        username: user.username.clone(),
        display_name: user.display_name.clone(),
        role: AuthUser::role_from_str(&user.role),
        locale: user.locale.clone(),
        unit_scope: user.unit_scope.clone(),
        module_access: AuthUser::load_module_access(&state.pool, user.id).await?,
        export_allowed: user.export_allowed,
    };

    crate::audit::record(
        &state.pool,
        Some(&authed),
        "login.success",
        "user",
        Some(user.id),
        serde_json::json!({ "username": username }),
    )
    .await;

    // The cookie carries the session; the response body still carries the token
    // so non-browser clients (and the existing tooling) keep working over
    // `Authorization: Bearer`. The browser ignores it and uses the cookie.
    let cookie = auth::session_cookie_named(
        &state.cookie_name,
        &state.cookie_path,
        &raw,
        state.config.session_ttl_hours.max(1) * 3600,
        cookie_secure(&state),
    );

    let csrf = auth::csrf_token(&raw);

    Ok((
        [(axum::http::header::SET_COOKIE, cookie)],
        Json(LoginResponse {
            token: raw,
            csrf_token: csrf,
            user: CurrentUser::from(&authed),
        }),
    )
        .into_response())
}

async fn logout(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<axum::response::Response> {
    sqlx::query("UPDATE sessions SET revoked_at = now() WHERE user_id = $1 AND revoked_at IS NULL")
        .bind(user.id)
        .execute(&state.pool)
        .await?;
    crate::audit::record(
        &state.pool,
        Some(&user),
        "logout",
        "user",
        Some(user.id),
        serde_json::json!({}),
    )
    .await;
    // Clear the cookie with the same Path and SameSite it was set with: a cookie
    // is identified by that pair, so a mismatched clear silently removes
    // nothing and the browser keeps sending a session the server already
    // revoked. (Revoked still beats live, but the terminal should not be
    // carrying a credential it believes is still good.)
    Ok((
        [(
            axum::http::header::SET_COOKIE,
            auth::clear_session_cookie_named(
                &state.cookie_name,
                &state.cookie_path,
                cookie_secure(&state),
            ),
        )],
        Json(serde_json::json!({ "ok": true })),
    )
        .into_response())
}

async fn me(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    user: AuthUser,
) -> Json<CurrentUser> {
    let mut current = CurrentUser::from(&user);
    // Hand the CSRF token back on reload. A GET, so it needs no token to call —
    // which is why this is where a page that lost its copy can get one back.
    if let Some((_, raw)) = auth::present_credential_named(&headers, &state.cookie_name) {
        current.csrf_token = Some(auth::csrf_token(raw));
    }
    Json(current)
}

#[derive(Serialize)]
pub struct WsTicketResponse {
    pub ticket: String,
    /// Seconds until the ticket dies, so the client knows whether it can afford a
    /// retry before asking for another.
    pub expires_in: i64,
}

/// Mint a single-use ticket for the WebSocket handshake.
///
/// The browser cannot send an `Authorization` header when it dials `/ws`, so
/// something has to go in the query string. It must not be the session token:
/// URLs are logged in full by every proxy between here and the ward terminal,
/// and kept in browser history. A ticket is the disposable stand-in — random,
/// valid for a few seconds, spendable once, and tied to the session that minted
/// it, so what leaks from a log is a credential that is already dead.
///
/// See [`crate::tickets`].
async fn ws_ticket(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    user: AuthUser,
) -> ApiResult<Json<WsTicketResponse>> {
    // The ticket is bound to the session that asked for it, so the handshake can
    // re-check that session is still alive. Without that binding, a ticket minted
    // just before a logout would still open a socket afterwards. Whichever
    // transport the caller used, that is the session the ticket inherits.
    let (_kind, raw) = auth::present_credential_named(&headers, &state.cookie_name)
        .ok_or_else(|| ApiError::Unauthorized("a session is required".into()))?;
    let session_hash = auth::hash_token(raw);

    let ttl = state.config.ws_ticket_ttl_seconds.max(1);
    let ticket = state
        .tickets
        .mint(user.id, session_hash, StdDuration::from_secs(ttl as u64));

    crate::audit::record(
        &state.pool,
        Some(&user),
        "ws.ticket.minted",
        "user",
        Some(user.id),
        serde_json::json!({}),
    )
    .await;

    Ok(Json(WsTicketResponse {
        ticket,
        expires_in: ttl,
    }))
}

/// Whether session cookies should carry the `Secure` flag. True when TLS is
/// served directly, and also when TLS ends at a proxy in front of a plain-HTTP
/// process (`serve --http`, Coolify): the browser is on HTTPS there, and a
/// cookie without `Secure` would be accepted over an accidental http path.
fn cookie_secure(state: &AppState) -> bool {
    state.serving_tls
        || state
            .config
            .public_url
            .as_deref()
            .is_some_and(|u| u.trim().to_ascii_lowercase().starts_with("https://"))
}

#[derive(sqlx::FromRow)]
struct UserRow {
    id: Uuid,
    username: String,
    display_name: String,
    password_hash: String,
    role: String,
    locale: String,
    unit_scope: Vec<Uuid>,
    is_active: bool,
    export_allowed: bool,
    failed_logins: i32,
    locked_until: Option<chrono::DateTime<Utc>>,
}
