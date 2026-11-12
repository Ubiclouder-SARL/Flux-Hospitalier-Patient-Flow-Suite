//! Login, logout and the current-user endpoint.

use axum::extract::State;
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{Duration, Utc};
use serde::{Deserialize, Serialize};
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
        }
    }
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/login", post(login))
        .route("/logout", post(logout))
        .route("/me", get(me))
}

async fn login(
    State(state): State<AppState>,
    Json(req): Json<LoginRequest>,
) -> ApiResult<Json<LoginResponse>> {
    let username = req.username.trim().to_lowercase();
    if username.is_empty() || req.password.is_empty() {
        return Err(ApiError::Unauthorized(
            "username and password are required".into(),
        ));
    }

    let row: Option<UserRow> = sqlx::query_as(
        "SELECT id, username, display_name, password_hash, role, locale, unit_scope, failed_logins, locked_until
           FROM users WHERE lower(username) = $1",
    )
    .bind(&username)
    .fetch_optional(&state.pool)
    .await?;

    let Some(user) = row else {
        // Same message as a bad password: do not reveal which accounts exist.
        return Err(ApiError::Unauthorized(
            "invalid username or password".into(),
        ));
    };

    if let Some(locked) = user.locked_until {
        if locked > Utc::now() {
            return Err(ApiError::Forbidden(format!(
                "account is locked until {}",
                locked.to_rfc3339()
            )));
        }
    }

    if !auth::verify_password(&req.password, &user.password_hash) {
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

    let authed = AuthUser {
        id: user.id,
        username: user.username.clone(),
        display_name: user.display_name.clone(),
        role: AuthUser::role_from_str(&user.role),
        locale: user.locale.clone(),
        unit_scope: user.unit_scope.clone(),
        module_access: AuthUser::load_module_access(&state.pool, user.id).await?,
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

    Ok(Json(LoginResponse {
        token: raw,
        user: CurrentUser::from(&authed),
    }))
}

async fn logout(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Json<serde_json::Value>> {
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
    Ok(Json(serde_json::json!({ "ok": true })))
}

async fn me(user: AuthUser) -> Json<CurrentUser> {
    Json(CurrentUser::from(&user))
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
    failed_logins: i32,
    locked_until: Option<chrono::DateTime<Utc>>,
}
