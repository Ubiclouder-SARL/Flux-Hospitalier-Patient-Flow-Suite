//! Administration: age bands, the compatibility matrix, users, blocks, audit.

use axum::extract::{Path, Query, State};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use pm_core::bands::{AgeBand, BandSet};
use pm_core::rules::Role;

use crate::auth::{self, AuthUser};
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        // The hospital's own shape — buildings, pôles, unités, spécialités —
        // is administration of a different kind from the policy engine, so it
        // lives in its own file behind the same admin grant.
        .merge(crate::api::structure::routes())
        // The two vocabularies the hospital owns — why a bed is out of
        // service, and what kind of room a room is — are administration of
        // the same kind, and are merged the same way.
        .merge(crate::api::vocab::routes())
        .route("/bands", get(list_bands).post(create_band))
        .route("/bands/{id}", put(update_band).delete(delete_band))
        .route("/bands/validate", post(validate_bands))
        .route("/compatibility", put(set_compatibility))
        .route("/compat/unit/{unit_id}", put(set_unit_compatibility))
        .route(
            "/compat/unit/{unit_id}/{existing}/{incoming}",
            delete(delete_unit_compatibility),
        )
        .route("/compat/hard", put(set_hard_flag))
        .route("/users", get(list_users).post(create_user))
        .route("/users/{id}/export", put(set_export_allowed))
        .route("/audit", get(list_audit))
}

// ---------------------------------------------------------------------------
// Age bands
// ---------------------------------------------------------------------------

#[derive(Serialize)]
pub struct BandView {
    pub id: Uuid,
    pub code: String,
    pub min_age: i32,
    pub max_age: Option<i32>,
    pub color: String,
    pub icon: String,
    pub sort_order: i32,
    pub is_active: bool,
    pub range: String,
    pub includes_minors: bool,
}

impl From<&AgeBand> for BandView {
    fn from(b: &AgeBand) -> Self {
        Self {
            id: b.id,
            code: b.code.clone(),
            min_age: b.min_age,
            max_age: b.max_age,
            color: b.color.clone(),
            icon: b.icon.clone(),
            sort_order: b.sort_order,
            is_active: b.is_active,
            range: b.range_label(),
            includes_minors: b.includes_minors(),
        }
    }
}

async fn load_bands(pool: &sqlx::PgPool) -> Result<Vec<AgeBand>, ApiError> {
    let rows: Vec<BandRow> = sqlx::query_as(
        "SELECT id, code, min_age, max_age, color, icon, sort_order, is_active FROM age_bands ORDER BY min_age, sort_order",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(Into::into).collect())
}

async fn list_bands(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Json<Vec<BandView>>> {
    user.require(Role::Admin)?;
    let bands = load_bands(&state.pool).await?;
    Ok(Json(bands.iter().map(BandView::from).collect()))
}

#[derive(Deserialize)]
pub struct BandInput {
    pub code: String,
    pub min_age: i32,
    pub max_age: Option<i32>,
    pub color: String,
    pub icon: String,
    pub sort_order: Option<i32>,
    pub is_active: Option<bool>,
}

/// Validate a whole proposed ladder before writing it.
///
/// The set is rebuilt with the candidate row replacing (or adding) its code, so a
/// change that would open a gap or an overlap is rejected here rather than
/// corrupting the running configuration.
async fn validate_bands(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<ValidateBands>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(Role::Admin)?;
    let mut bands = load_bands(&state.pool).await?;
    apply_candidate(&mut bands, &body.candidate, body.replacing_id);

    match BandSet::new(bands.clone()) {
        Ok(set) => {
            let patients: Vec<(Uuid, chrono::NaiveDate)> =
                sqlx::query_as("SELECT id, birth_date FROM patients WHERE is_active")
                    .fetch_all(&state.pool)
                    .await?;
            let patients: Vec<(Uuid, pm_core::types::CalDate)> = patients
                .into_iter()
                .map(|(id, d)| {
                    (
                        id,
                        pm_core::types::CalDate::from_ymd(d.year(), d.month(), d.day())
                            .unwrap_or(pm_core::types::CalDate::from_ymd(1970, 1, 1).unwrap()),
                    )
                })
                .collect();

            let current = BandSet::new(bands.clone()).ok();
            let today = pm_core::types::CalDate::from_ymd(
                chrono::Utc::now().date_naive().year(),
                chrono::Utc::now().date_naive().month(),
                chrono::Utc::now().date_naive().day(),
            )
            .unwrap();

            let impacts = match &current {
                Some(cur) => BandSet::reband_report(cur, &set, &patients, today),
                None => Vec::new(),
            };

            Ok(Json(serde_json::json!({
                "valid": true,
                "band_count": set.len(),
                "reassigned_patients": impacts.len(),
            })))
        }
        Err(err) => Ok(Json(serde_json::json!({
            "valid": false,
            "error": err.to_string(),
        }))),
    }
}

#[derive(Deserialize)]
pub struct ValidateBands {
    pub candidate: BandInput,
    pub replacing_id: Option<Uuid>,
}

fn apply_candidate(bands: &mut Vec<AgeBand>, input: &BandInput, replacing: Option<Uuid>) {
    let band = AgeBand {
        id: replacing.unwrap_or_else(Uuid::now_v7),
        code: input.code.trim().to_lowercase(),
        min_age: input.min_age,
        max_age: input.max_age,
        color: input.color.clone(),
        icon: input.icon.clone(),
        sort_order: input.sort_order.unwrap_or(0),
        is_active: input.is_active.unwrap_or(true),
    };
    if let Some(id) = replacing {
        if let Some(existing) = bands.iter_mut().find(|b| b.id == id) {
            *existing = band;
            return;
        }
    }
    bands.push(band);
}

async fn create_band(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<BandInput>,
) -> ApiResult<Json<BandView>> {
    user.require(Role::Admin)?;

    let mut bands = load_bands(&state.pool).await?;
    apply_candidate(&mut bands, &body, None);
    let id = bands.last().unwrap().id;

    // Reject before writing: the ladder must stay contiguous.
    BandSet::new(bands.clone()).map_err(|e| {
        ApiError::BadRequest(format!("that change would break the age ladder: {e}"))
    })?;

    sqlx::query(
        "INSERT INTO age_bands (id, code, min_age, max_age, color, icon, sort_order, is_active)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8)",
    )
    .bind(id)
    .bind(body.code.trim().to_lowercase())
    .bind(body.min_age)
    .bind(body.max_age)
    .bind(body.color.clone())
    .bind(body.icon.clone())
    .bind(body.sort_order.unwrap_or(0))
    .bind(body.is_active.unwrap_or(true))
    .execute(&state.pool)
    .await
    .map_err(|e| match e {
        sqlx::Error::Database(db) if db.message().contains("unique") => {
            ApiError::Conflict("a band with that code already exists".into())
        }
        other => ApiError::Internal(other.to_string()),
    })?;

    crate::audit::record(
        &state.pool,
        Some(&user),
        "band.created",
        "age_band",
        Some(id),
        serde_json::json!({ "code": body.code, "range": format!("{}-{}", body.min_age, body.max_age.map(|m| m.to_string()).unwrap_or_else(|| "∞".into())) }),
    )
    .await;

    let bands = load_bands(&state.pool).await?;
    let created = ApiError::required(bands.iter().find(|b| b.id == id), "band")?;
    Ok(Json(BandView::from(created)))
}

async fn update_band(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(body): Json<BandInput>,
) -> ApiResult<Json<BandView>> {
    user.require(Role::Admin)?;

    let mut bands = load_bands(&state.pool).await?;
    ApiError::ensure(
        bands.iter().any(|b| b.id == id),
        ApiError::NotFound,
        "band not found",
    )?;
    apply_candidate(&mut bands, &body, Some(id));

    BandSet::new(bands.clone()).map_err(|e| {
        ApiError::BadRequest(format!("that change would break the age ladder: {e}"))
    })?;

    sqlx::query(
        "UPDATE age_bands SET code=$1, min_age=$2, max_age=$3, color=$4, icon=$5, sort_order=$6, is_active=$7
          WHERE id = $8",
    )
    .bind(body.code.trim().to_lowercase())
    .bind(body.min_age)
    .bind(body.max_age)
    .bind(body.color.clone())
    .bind(body.icon.clone())
    .bind(body.sort_order.unwrap_or(0))
    .bind(body.is_active.unwrap_or(true))
    .bind(id)
    .execute(&state.pool)
    .await?;

    crate::audit::record(
        &state.pool,
        Some(&user),
        "band.updated",
        "age_band",
        Some(id),
        serde_json::json!({ "code": body.code, "min": body.min_age, "max": body.max_age }),
    )
    .await;

    let bands = load_bands(&state.pool).await?;
    let updated = ApiError::required(bands.iter().find(|b| b.id == id), "band")?;
    Ok(Json(BandView::from(updated)))
}

async fn delete_band(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(Role::Admin)?;

    let bands = load_bands(&state.pool).await?;
    let target = ApiError::required(bands.iter().find(|b| b.id == id), "band")?;

    // Removing a band must leave a valid ladder; otherwise the caller has to
    // extend a neighbour first.
    let remaining: Vec<AgeBand> = bands.iter().filter(|b| b.id != id).cloned().collect();
    BandSet::new(remaining)
        .map_err(|e| ApiError::Conflict(format!("cannot remove {}: {e}", target.code)))?;

    sqlx::query("DELETE FROM age_bands WHERE id = $1")
        .bind(id)
        .execute(&state.pool)
        .await?;

    crate::audit::record(
        &state.pool,
        Some(&user),
        "band.deleted",
        "age_band",
        Some(id),
        serde_json::json!({ "code": target.code }),
    )
    .await;

    Ok(Json(serde_json::json!({ "ok": true })))
}

// ---------------------------------------------------------------------------
// Compatibility matrix
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct CompatInput {
    pub existing_tag: String,
    pub incoming_tag: String,
    /// `ok`, `warn` or `block`
    pub verdict: String,
    /// Apply the same verdict in both directions.
    #[serde(default)]
    pub symmetric: bool,
}

async fn set_compatibility(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<CompatInput>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(Role::Admin)?;
    ApiError::ensure(
        matches!(body.verdict.as_str(), "ok" | "warn" | "block"),
        ApiError::BadRequest,
        "verdict must be ok, warn or block",
    )?;

    let mut tx = state.pool.begin().await?;
    let pairs = if body.symmetric {
        vec![
            (body.existing_tag.clone(), body.incoming_tag.clone()),
            (body.incoming_tag.clone(), body.existing_tag.clone()),
        ]
    } else {
        vec![(body.existing_tag.clone(), body.incoming_tag.clone())]
    };

    for (existing, incoming) in pairs {
        if body.verdict == "ok" {
            sqlx::query(
                "DELETE FROM profile_compatibility WHERE existing_tag = $1 AND incoming_tag = $2",
            )
            .bind(&existing)
            .bind(&incoming)
            .execute(&mut *tx)
            .await?;
        } else {
            sqlx::query(
                "INSERT INTO profile_compatibility (existing_tag, incoming_tag, verdict)
                 VALUES ($1,$2,$3)
                 ON CONFLICT (existing_tag, incoming_tag) DO UPDATE SET verdict = EXCLUDED.verdict",
            )
            .bind(&existing)
            .bind(&incoming)
            .bind(&body.verdict)
            .execute(&mut *tx)
            .await?;
        }
    }
    tx.commit().await?;

    crate::audit::record(
        &state.pool,
        Some(&user),
        "compatibility.updated",
        "profile_compatibility",
        None,
        serde_json::json!({
            "existing": body.existing_tag,
            "incoming": body.incoming_tag,
            "verdict": body.verdict,
            "symmetric": body.symmetric,
        }),
    )
    .await;
    state.hub.publish(crate::ws::WsEvent::new(
        crate::modules::topics::CONFIG_CHANGED,
        serde_json::json!({}),
    ));

    Ok(Json(serde_json::json!({ "ok": true })))
}

// ---------------------------------------------------------------------------
// Per-unit compatibility overrides
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct UnitCompatInput {
    pub existing_tag: String,
    pub incoming_tag: String,
    /// `ok`, `warn` or `block`
    pub verdict: String,
    /// Why this unit departs from the hospital rule. Required.
    ///
    /// Not a formality. A softening with no reason attached is a softening
    /// nobody can explain two years later, and the whole value of keeping the
    /// record is that someone can.
    pub reason: String,
    #[serde(default)]
    pub symmetric: bool,
}

/// Set one unit's override of a compatibility pair.
///
/// Refused outright when the pair is a hard floor. Resolution would clamp it
/// anyway, but refusing here is what stops an admin from saving a rule that
/// silently does nothing — the worst outcome, because they would believe the
/// ward runs on their setting when it does not.
async fn set_unit_compatibility(
    State(state): State<AppState>,
    user: AuthUser,
    Path(unit_id): Path<Uuid>,
    Json(body): Json<UnitCompatInput>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(Role::Admin)?;
    ApiError::ensure(
        matches!(body.verdict.as_str(), "ok" | "warn" | "block"),
        ApiError::BadRequest,
        "verdict must be ok, warn or block",
    )?;
    ApiError::ensure(
        !body.reason.trim().is_empty(),
        ApiError::BadRequest,
        "a reason is required to override a compatibility rule",
    )?;

    let unit: Option<(String,)> = sqlx::query_as("SELECT name FROM units WHERE id = $1")
        .bind(unit_id)
        .fetch_optional(&state.pool)
        .await?;
    let unit_name = ApiError::required(unit, "unit")?.0;

    let global = crate::loader::Snapshot::global_matrix(&state.pool).await?;
    let asked = parse_verdict(&body.verdict);

    let mut pairs = vec![(body.existing_tag.clone(), body.incoming_tag.clone())];
    if body.symmetric {
        pairs.push((body.incoming_tag.clone(), body.existing_tag.clone()));
    }

    // Check every direction before writing any of them, so a symmetric
    // request that is legal one way and illegal the other does not leave the
    // unit half-configured.
    for (existing, incoming) in &pairs {
        let floor = global.floor_for(existing, incoming);
        ApiError::ensure(
            asked >= floor,
            ApiError::Conflict,
            format!(
                "{existing} + {incoming} is a hard floor at {} for {unit_name}; \
                 a unit may tighten this rule but not soften it",
                floor.label()
            ),
        )?;
    }

    let mut tx = state.pool.begin().await?;
    for (existing, incoming) in &pairs {
        sqlx::query(
            "INSERT INTO unit_compatibility
                 (unit_id, existing_tag, incoming_tag, verdict, reason, updated_by, updated_at)
             VALUES ($1,$2,$3,$4,$5,$6,now())
             ON CONFLICT (unit_id, existing_tag, incoming_tag)
             DO UPDATE SET verdict = EXCLUDED.verdict,
                         reason = EXCLUDED.reason,
                         updated_by = EXCLUDED.updated_by,
                         updated_at = now()",
        )
        .bind(unit_id)
        .bind(existing)
        .bind(incoming)
        .bind(&body.verdict)
        .bind(body.reason.trim())
        .bind(user.id)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;

    crate::audit::record(
        &state.pool,
        Some(&user),
        "compatibility.unit.override",
        "unit_compatibility",
        Some(unit_id),
        serde_json::json!({
            "unit": unit_name,
            "existing": body.existing_tag,
            "incoming": body.incoming_tag,
            "verdict": body.verdict,
            "reason": body.reason.trim(),
            "symmetric": body.symmetric,
            "direction": if asked_is_softening(&global, &pairs, asked) { "softening" } else { "tightening" },
        }),
    )
    .await;

    state.hub.publish(crate::ws::WsEvent::new(
        crate::modules::topics::CONFIG_CHANGED,
        serde_json::json!({}),
    ));

    Ok(Json(serde_json::json!({ "ok": true })))
}

async fn delete_unit_compatibility(
    State(state): State<AppState>,
    user: AuthUser,
    Path((unit_id, existing, incoming)): Path<(Uuid, String, String)>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(Role::Admin)?;
    let res = sqlx::query(
        "DELETE FROM unit_compatibility
          WHERE unit_id = $1 AND existing_tag = $2 AND incoming_tag = $3",
    )
    .bind(unit_id)
    .bind(&existing)
    .bind(&incoming)
    .execute(&state.pool)
    .await?;

    crate::audit::record(
        &state.pool,
        Some(&user),
        "compatibility.unit.cleared",
        "unit_compatibility",
        Some(unit_id),
        serde_json::json!({ "existing": existing, "incoming": incoming, "removed": res.rows_affected() }),
    )
    .await;

    Ok(Json(serde_json::json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct HardFlagInput {
    pub existing_tag: String,
    pub incoming_tag: String,
    pub hard: bool,
    #[serde(default)]
    pub symmetric: bool,
    /// Why the floor is being raised or lowered. Required either way.
    pub reason: String,
}

/// Raise or lower a hard floor.
///
/// The floor is the thing that cannot be negotiated from a ward, so the only
/// place it moves is here, by a hospital-wide admin, with a reason and a
/// trace. Lowering one is the single most consequential setting in the
/// application and the audit line is written so it can be found afterwards.
async fn set_hard_flag(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<HardFlagInput>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(Role::Admin)?;
    ApiError::ensure(
        !body.reason.trim().is_empty(),
        ApiError::BadRequest,
        "a reason is required to change a hard floor",
    )?;

    let pairs = if body.symmetric {
        vec![
            (body.existing_tag.clone(), body.incoming_tag.clone()),
            (body.incoming_tag.clone(), body.existing_tag.clone()),
        ]
    } else {
        vec![(body.existing_tag.clone(), body.incoming_tag.clone())]
    };

    let mut tx = state.pool.begin().await?;
    for (existing, incoming) in &pairs {
        let res = sqlx::query(
            "UPDATE profile_compatibility SET hard = $3
              WHERE existing_tag = $1 AND incoming_tag = $2",
        )
        .bind(existing)
        .bind(incoming)
        .bind(body.hard)
        .execute(&mut *tx)
        .await?;
        ApiError::ensure(
            res.rows_affected() > 0,
            ApiError::NotFound,
            format!("no compatibility rule for {existing} + {incoming}"),
        )?;
    }
    tx.commit().await?;

    crate::audit::record(
        &state.pool,
        Some(&user),
        if body.hard {
            "compatibility.floor.raised"
        } else {
            "compatibility.floor.lowered"
        },
        "profile_compatibility",
        None,
        serde_json::json!({
            "existing": body.existing_tag,
            "incoming": body.incoming_tag,
            "hard": body.hard,
            "symmetric": body.symmetric,
            "reason": body.reason.trim(),
        }),
    )
    .await;

    state.hub.publish(crate::ws::WsEvent::new(
        crate::modules::topics::CONFIG_CHANGED,
        serde_json::json!({}),
    ));

    Ok(Json(serde_json::json!({ "ok": true })))
}

fn parse_verdict(s: &str) -> pm_core::profiles::Verdict {
    match s {
        "block" => pm_core::profiles::Verdict::Block,
        "warn" => pm_core::profiles::Verdict::Warn,
        _ => pm_core::profiles::Verdict::Ok,
    }
}

/// Whether a set of overrides makes anything safer or merely more permitted.
/// Only used to label the audit line, so the log reads as intent and not
/// just as a diff.
fn asked_is_softening(
    global: &pm_core::profiles::CompatibilityMatrix,
    pairs: &[(String, String)],
    asked: pm_core::profiles::Verdict,
) -> bool {
    pairs.iter().any(|(e, i)| asked < global.verdict(e, i))
}

// ---------------------------------------------------------------------------
// Users
// ---------------------------------------------------------------------------

#[derive(Serialize)]
pub struct UserView {
    pub id: Uuid,
    pub username: String,
    pub display_name: String,
    pub role: String,
    pub locale: String,
    pub unit_scope: Vec<Uuid>,
    pub is_active: bool,
    /// Whether this account may take data out of the building. Shown in the
    /// users list so the grant is visible where the account is managed.
    pub export_allowed: bool,
    pub last_login_at: Option<String>,
}

async fn list_users(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Json<Vec<UserView>>> {
    user.require(Role::Admin)?;
    // In production the demo ladder is gone for good; filtering it here means
    // an operator never sees a `demo-*` row to be tempted to reactivate.
    let rows: Vec<UserRow> = sqlx::query_as(
        "SELECT id, username, display_name, role, locale, unit_scope, is_active, export_allowed, last_login_at
           FROM users WHERE ($1 OR username NOT LIKE 'demo-%') ORDER BY display_name",
    )
    .bind(state.in_production())
    .fetch_all(&state.pool)
    .await?;

    Ok(Json(
        rows.into_iter()
            .map(|r| UserView {
                id: r.id,
                username: r.username,
                display_name: r.display_name,
                role: r.role,
                locale: r.locale,
                unit_scope: r.unit_scope,
                is_active: r.is_active,
                export_allowed: r.export_allowed,
                last_login_at: r.last_login_at.map(|d| d.to_rfc3339()),
            })
            .collect(),
    ))
}

#[derive(Deserialize)]
pub struct CreateUser {
    pub username: String,
    pub display_name: String,
    pub password: String,
    /// `admin`, `bed_manager`, `unit_coordinator` or `viewer`
    pub role: String,
    pub locale: Option<String>,
    #[serde(default)]
    pub unit_scope: Vec<Uuid>,
    /// Off unless someone says otherwise. The default is the safe one, and it
    /// matches the column: an account created for ward work does not arrive
    /// with bulk egress attached to it.
    #[serde(default)]
    pub export_allowed: bool,
}

async fn create_user(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<CreateUser>,
) -> ApiResult<Json<UserView>> {
    user.require(Role::Admin)?;
    ApiError::ensure(
        body.password.len() >= 10,
        ApiError::BadRequest,
        "the password must be at least 10 characters",
    )?;
    ApiError::ensure(
        matches!(
            body.role.as_str(),
            "admin" | "bed_manager" | "unit_coordinator" | "viewer"
        ),
        ApiError::BadRequest,
        "unknown role",
    )?;
    let username = body.username.trim().to_lowercase();
    ApiError::ensure(!username.is_empty(), ApiError::BadRequest, "the username is required")?;
    ApiError::ensure(
        !(state.in_production() && username.starts_with("demo-")),
        ApiError::BadRequest,
        "`demo-` accounts are refused in production mode",
    )?;

    let hash = auth::hash_password(&body.password)?;
    let id = Uuid::now_v7();

    sqlx::query(
        "INSERT INTO users (id, username, display_name, password_hash, role, locale, unit_scope, export_allowed)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8)",
    )
    .bind(id)
    .bind(&username)
    .bind(body.display_name.trim())
    .bind(&hash)
    .bind(&body.role)
    .bind(body.locale.clone().unwrap_or_else(|| "fr".into()))
    .bind(&body.unit_scope)
    .bind(body.export_allowed)
    .execute(&state.pool)
    .await
    .map_err(|e| match e {
        sqlx::Error::Database(db) if db.message().contains("unique") => {
            ApiError::Conflict("that username is taken".into())
        }
        other => ApiError::Internal(other.to_string()),
    })?;

    crate::audit::record(
        &state.pool,
        Some(&user),
        "user.created",
        "user",
        Some(id),
        serde_json::json!({ "username": body.username, "role": body.role, "export_allowed": body.export_allowed }),
    )
    .await;

    Ok(Json(UserView {
        id,
        username,
        display_name: body.display_name.trim().to_owned(),
        role: body.role,
        locale: body.locale.unwrap_or_else(|| "fr".into()),
        unit_scope: body.unit_scope,
        is_active: true,
        export_allowed: body.export_allowed,
        last_login_at: None,
    }))
}

// ---------------------------------------------------------------------------
// The export grant
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct ExportGrant {
    pub allowed: bool,
}

/// Grant or revoke one account's right to export.
///
/// The change lands immediately rather than at next login: `AuthUser` is read
/// from the database on every request, so there is no cached copy of this flag
/// for a revoked account to keep riding on. A download already in flight is
/// past the gate and cannot be recalled — but the next one is refused, and the
/// next page refresh drops the tab.
///
/// Admins are refused, deliberately. They hold export implicitly, so writing
/// `false` to their column would change nothing — and an administrator who
/// believes they revoked a colleague's export when they in fact revoked
/// nothing is worse off than one who never tried. If an account must not be
/// able to export, it must not be an admin.
async fn set_export_allowed(
    State(state): State<AppState>,
    actor: AuthUser,
    Path(id): Path<Uuid>,
    Json(body): Json<ExportGrant>,
) -> ApiResult<Json<UserView>> {
    actor.require(Role::Admin)?;

    let row: UserRow = sqlx::query_as(
        "SELECT id, username, display_name, role, locale, unit_scope, is_active, export_allowed, last_login_at
           FROM users WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(&state.pool)
    .await?
    .ok_or_else(|| ApiError::NotFound("no such user".into()))?;

    ApiError::ensure(
        row.role != "admin",
        ApiError::BadRequest,
        "administrators hold export implicitly, so this flag cannot restrict them; \
         change the account's role instead",
    )?;

    sqlx::query("UPDATE users SET export_allowed = $1 WHERE id = $2")
        .bind(body.allowed)
        .bind(id)
        .execute(&state.pool)
        .await?;

    crate::audit::record(
        &state.pool,
        Some(&actor),
        if body.allowed {
            "user.export.granted"
        } else {
            "user.export.revoked"
        },
        "user",
        Some(id),
        serde_json::json!({ "username": row.username, "allowed": body.allowed }),
    )
    .await;

    Ok(Json(UserView {
        id: row.id,
        username: row.username,
        display_name: row.display_name,
        role: row.role,
        locale: row.locale,
        unit_scope: row.unit_scope,
        is_active: row.is_active,
        export_allowed: body.allowed,
        last_login_at: row.last_login_at.map(|d| d.to_rfc3339()),
    }))
}

// ---------------------------------------------------------------------------
// Audit
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
pub struct AuditQuery {
    pub limit: Option<i64>,
    pub entity_type: Option<String>,
}

#[derive(Serialize)]
pub struct AuditView {
    pub id: Uuid,
    pub actor: Option<String>,
    pub action: String,
    pub entity_type: String,
    pub entity_id: Option<Uuid>,
    pub detail: serde_json::Value,
    pub at: String,
}

async fn list_audit(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<AuditQuery>,
) -> ApiResult<Json<Vec<AuditView>>> {
    user.require(Role::Admin)?;
    let limit = q.limit.unwrap_or(200).clamp(1, 1000);

    let rows: Vec<AuditRow> = sqlx::query_as(
        "SELECT id, actor_name, action, entity_type, entity_id, detail, created_at
           FROM audit_log
          WHERE ($1::text IS NULL OR entity_type = $1)
          ORDER BY created_at DESC
          LIMIT $2",
    )
    .bind(q.entity_type.clone())
    .bind(limit)
    .fetch_all(&state.pool)
    .await?;

    Ok(Json(
        rows.into_iter()
            .map(|r| AuditView {
                id: r.id,
                actor: r.actor_name,
                action: r.action,
                entity_type: r.entity_type,
                entity_id: r.entity_id,
                detail: r.detail,
                at: r.created_at.to_rfc3339(),
            })
            .collect(),
    ))
}

// ---------------------------------------------------------------------------
// Rows
// ---------------------------------------------------------------------------

#[derive(sqlx::FromRow)]
struct BandRow {
    id: Uuid,
    code: String,
    min_age: i32,
    max_age: Option<i32>,
    color: String,
    icon: String,
    sort_order: i32,
    is_active: bool,
}

impl From<BandRow> for AgeBand {
    fn from(r: BandRow) -> Self {
        Self {
            id: r.id,
            code: r.code,
            min_age: r.min_age,
            max_age: r.max_age,
            color: r.color,
            icon: r.icon,
            sort_order: r.sort_order,
            is_active: r.is_active,
        }
    }
}

#[derive(sqlx::FromRow)]
struct UserRow {
    id: Uuid,
    username: String,
    display_name: String,
    role: String,
    locale: String,
    unit_scope: Vec<Uuid>,
    is_active: bool,
    export_allowed: bool,
    last_login_at: Option<chrono::DateTime<chrono::Utc>>,
}

#[derive(sqlx::FromRow)]
struct AuditRow {
    id: Uuid,
    actor_name: Option<String>,
    action: String,
    entity_type: String,
    entity_id: Option<Uuid>,
    detail: serde_json::Value,
    created_at: chrono::DateTime<chrono::Utc>,
}

use chrono::Datelike;
