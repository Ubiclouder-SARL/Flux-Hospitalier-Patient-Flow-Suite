//! Bed blocks, read from the ward's side of the counter.
//!
//! The write side lived in `admin.rs`, which meant that to see what was
//! blocking a bed you opened the administration screen — a place nobody is
//! standing in at 07:40 when the cockpit shows a grey square and they want to
//! know who put it there and whether they are allowed to take it off. This is
//! that question, answered by the module that owns beds rather than by the one
//! that owns the policy engine.
//!
//! Two rules carried over from `admin.rs` unchanged, because they are the two
//! that matter:
//!
//! **A block is lifted by the person who placed it, or by an admin.** A
//! maintenance hold released by whoever is short of beds is not a hold.
//!
//! **The reason is a code, the note is prose.** `kind` is the closed technical
//! enum pm-core locks beds with; `reason_code` is the curated human half. The
//! ward reads the label, the report counts the code.

use std::collections::HashMap;

use axum::extract::{Path, Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use pm_core::rules::Role;

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/blocks", get(list).post(create))
        .route("/blocks/{id}/lift", post(lift))
        // The picker that feeds the create form. It sits here rather than
        // under `/api/admin` because the person filling the form in is a
        // coordinator, and a coordinator who cannot read the list of
        // reasons can only file a block with no reason at all.
        .route("/block-reasons", get(list_pickable_reasons))
}

/// What may be picked right now.
///
/// The registry endpoint under `/api/admin` answers "what does this hospital
/// have, and what is riding on it"; this answers "what goes in the select".
/// Retired reasons are left out on purpose — offering one is how a block ends
/// up filed under a reason the hospital stopped using, and the coordinator
/// had no way to know.
#[derive(Serialize)]
pub struct PickableReason {
    pub id: Uuid,
    pub code: String,
    pub color: String,
    pub label: String,
}

async fn list_pickable_reasons(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Json<Vec<PickableReason>>> {
    user.require(Role::UnitCoordinator)?;

    let rows: Vec<PickableReasonRow> = sqlx::query_as(
        "SELECT r.id, r.code, r.color,
                (SELECT label FROM block_reason_translations WHERE reason_id = r.id AND locale = 'fr') AS fr,
                (SELECT label FROM block_reason_translations WHERE reason_id = r.id AND locale = 'en') AS en
           FROM block_reasons r
          WHERE r.is_active
          ORDER BY r.sort_order, r.code",
    )
    .fetch_all(&state.pool)
    .await?;

    Ok(Json(
        rows.into_iter()
            .map(|r| PickableReason {
                id: r.id,
                code: r.code.clone(),
                color: r.color,
                label: r.fr.or(r.en).unwrap_or(r.code),
            })
            .collect(),
    ))
}

#[derive(sqlx::FromRow)]
struct PickableReasonRow {
    id: Uuid,
    code: String,
    color: String,
    fr: Option<String>,
    en: Option<String>,
}

// ---------------------------------------------------------------------------
// Reading
// ---------------------------------------------------------------------------

#[derive(Serialize)]
pub struct BlockView {
    pub id: Uuid,
    pub bed_id: Uuid,
    pub bed_label: String,
    pub room_label: String,
    pub unit_id: Uuid,
    pub unit_name: String,
    /// `maintenance`, `cleaning`, `out_of_service` or `buffer`.
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason_code: Option<String>,
    /// The registry's French label, falling back to English, falling back to
    /// the code itself. The registry ships three locales and the row carries
    /// one string, so the cockpit has a stable thing to colour without a
    /// second round trip per row.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason_label: Option<String>,
    /// The free-text half, whatever the person typed alongside the code.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason_note: Option<String>,
    pub starts_at: DateTime<Utc>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ends_at: Option<DateTime<Utc>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_by: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_by_name: Option<String>,
    /// The block's own window has run out. It is still a row — history keeps
    /// every one — but it is no longer holding anything.
    pub lifted: bool,
    /// Whether *this caller* may lift it. Computed here rather than left to
    /// the UI to re-derive from `created_by` and a role string, because the
    /// moment the two disagree the button lies.
    pub can_lift: bool,
}

#[derive(Debug, Deserialize)]
pub struct BlockQuery {
    /// The expanded unit set of a building or pole scope, applied before any
    /// row is dropped so a narrowed view never silently loses blocks.
    #[serde(default, deserialize_with = "crate::api::csv_opt_uuids")]
    pub units: Option<Vec<Uuid>>,
    pub from: Option<String>,
    pub to: Option<String>,
    /// `active` (overlapping now), `upcoming` (starts in the future) or
    /// `all`. Default `active` — the cockpit wants what is on right now.
    pub state: Option<String>,
}

async fn list(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<BlockQuery>,
) -> ApiResult<Json<Vec<BlockView>>> {
    let state_filter = q.state.as_deref().unwrap_or("active");
    ApiError::ensure(
        matches!(state_filter, "active" | "upcoming" | "all"),
        ApiError::BadRequest,
        "state is `active`, `upcoming` or `all`",
    )?;

    let from = q.from.as_deref().map(crate::api::parse_time).transpose()?;
    let to = q.to.as_deref().map(crate::api::parse_time_end).transpose()?;
    let now = Utc::now();

    // The scope is the set form of `AuthUser::can_view_unit`: admins, bed
    // managers and viewers see the whole hospital, a coordinator sees the
    // units they were given. Pushed into SQL rather than filtered afterwards,
    // because a filter applied after a LIMIT throws away rows the caller was
    // entitled to and the board just looks quiet.
    let scope = match q.units {
        Some(u) => Some(u),
        None => match user.role {
            Role::UnitCoordinator if !user.unit_scope.is_empty() => Some(user.unit_scope.clone()),
            _ => None,
        },
    };

    // One static statement. The three states are branches inside it rather
    // than three queries, so there is exactly one place where "is this block
    // on right now" is written and it cannot drift between them.
    let rows: Vec<BlockRow> = sqlx::query_as(
        "SELECT k.id, k.bed_id, d.label AS bed_label, r.label AS room_label,
                r.unit_id, u.name AS unit_name, k.kind, k.reason_code, k.reason,
                k.starts_at, k.ends_at, k.created_by, cu.display_name AS created_by_name
           FROM bed_blocks k
           JOIN beds d ON d.id = k.bed_id
           JOIN rooms r ON r.id = d.room_id
           JOIN units u ON u.id = r.unit_id
           LEFT JOIN users cu ON cu.id = k.created_by
          WHERE ($1::uuid[] IS NULL OR r.unit_id = ANY($1))
            AND ($2::timestamptz IS NULL OR k.ends_at IS NULL OR k.ends_at >= $2)
            AND ($3::timestamptz IS NULL OR k.starts_at <= $3)
            AND (
                  $4 = 'all'
                  OR ($4 = 'active'   AND k.starts_at <= $5 AND (k.ends_at IS NULL OR k.ends_at > $5))
                  OR ($4 = 'upcoming' AND k.starts_at > $5)
                )
          ORDER BY k.starts_at",
    )
    .bind(&scope)
    .bind(from)
    .bind(to)
    .bind(state_filter)
    .bind(now)
    .fetch_all(&state.pool)
    .await?;

    let labels = reason_labels(&state).await?;

    Ok(Json(
        rows.into_iter()
            .map(|r| {
                let lifted = r.ends_at.map(|e| e <= now).unwrap_or(false);
                let can_lift = user.is_admin() || r.created_by == Some(user.id);
                BlockView {
                    id: r.id,
                    bed_id: r.bed_id,
                    bed_label: r.bed_label,
                    room_label: r.room_label,
                    unit_id: r.unit_id,
                    unit_name: r.unit_name,
                    kind: r.kind,
                    reason_label: r
                        .reason_code
                        .as_deref()
                        .map(|c| {
                            labels
                                .get(c)
                                .cloned()
                                .unwrap_or_else(|| c.to_owned())
                        }),
                    reason_code: r.reason_code,
                    reason_note: r.reason,
                    starts_at: r.starts_at,
                    ends_at: r.ends_at,
                    created_by: r.created_by,
                    created_by_name: r.created_by_name,
                    lifted,
                    can_lift,
                }
            })
            .collect(),
    ))
}

/// code → the label to show. French first, because the ward is French;
/// English next; the bare code rather than nothing, because a block that
/// cannot name its reason is worse than one that names it badly.
async fn reason_labels(state: &AppState) -> ApiResult<HashMap<String, String>> {
    let rows: Vec<(String, Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT r.code,
                (SELECT label FROM block_reason_translations WHERE reason_id = r.id AND locale = 'fr'),
                (SELECT label FROM block_reason_translations WHERE reason_id = r.id AND locale = 'en')
           FROM block_reasons r",
    )
    .fetch_all(&state.pool)
    .await?;

    Ok(rows
        .into_iter()
        .map(|(code, fr, en)| (code.clone(), fr.or(en).unwrap_or(code)))
        .collect())
}

#[derive(sqlx::FromRow)]
struct BlockRow {
    id: Uuid,
    bed_id: Uuid,
    bed_label: String,
    room_label: String,
    unit_id: Uuid,
    unit_name: String,
    kind: String,
    reason_code: Option<String>,
    reason: Option<String>,
    starts_at: DateTime<Utc>,
    ends_at: Option<DateTime<Utc>>,
    created_by: Option<Uuid>,
    created_by_name: Option<String>,
}

// ---------------------------------------------------------------------------
// Writing
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct BlockInput {
    pub bed_id: Uuid,
    /// `maintenance`, `cleaning`, `out_of_service` or `buffer`
    pub kind: String,
    /// A code from the block-reason registry. Optional: a block with no reason
    /// is a block nobody will be able to explain, but refusing it outright
    /// would stop the urgent case from being filed at all.
    pub reason_code: Option<String>,
    pub reason: Option<String>,
    pub starts_at: String,
    pub ends_at: Option<String>,
}

async fn create(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<BlockInput>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(Role::UnitCoordinator)?;
    ApiError::ensure(
        matches!(
            body.kind.as_str(),
            "maintenance" | "cleaning" | "out_of_service" | "buffer"
        ),
        ApiError::BadRequest,
        "unknown block kind",
    )?;

    let starts = crate::api::parse_time(&body.starts_at)?;
    let ends = body
        .ends_at
        .as_ref()
        .map(|s| crate::api::parse_time(s))
        .transpose()?;
    // A block that ends before it starts would pass every downstream check by
    // excluding nothing, and show up on the board as a hold that is somehow
    // already over. Refusing is cheaper than explaining it later.
    ApiError::ensure(
        ends.map(|e| e > starts).unwrap_or(true),
        ApiError::BadRequest,
        "the block has to end after it starts",
    )?;

    // The reason is checked against the registry rather than trusted because
    // it arrives as typed text. A retired code still resolves to a label, so
    // nothing downstream would complain — the block would simply be counted
    // under a reason the hospital decided to stop using, forever.
    let reason_code = body
        .reason_code
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_lowercase());
    if let Some(code) = &reason_code {
        let known: Option<bool> =
            sqlx::query_scalar("SELECT is_active FROM block_reasons WHERE code = $1")
                .bind(code)
                .fetch_optional(&state.pool)
                .await?;
        match known {
            Some(true) => {}
            Some(false) => {
                return Err(ApiError::BadRequest(format!(
                    "`{code}` is retired and cannot be filed against a new block"
                )))
            }
            None => {
                return Err(ApiError::BadRequest(format!(
                    "`{code}` is not a block reason this hospital knows"
                )))
            }
        }
    }

    let bed: Option<(String, Uuid)> = sqlx::query_as(
        "SELECT d.label, r.unit_id FROM beds d JOIN rooms r ON r.id = d.room_id WHERE d.id = $1",
    )
    .bind(body.bed_id)
    .fetch_optional(&state.pool)
    .await?;
    let (bed_label, unit_id) = ApiError::required(bed, "bed")?;

    // The base ladder's own unit rule, the same one `stays.rs` uses: a
    // coordinator lays blocks where they are responsible, a bed manager and
    // an admin anywhere. `lits` is open to every role by declaration, so it
    // is the ladder that scopes it here, not a module grant.
    ApiError::ensure(
        user.can_access_unit(unit_id),
        ApiError::Forbidden,
        "that bed is outside your assigned units",
    )?;

    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO bed_blocks (id, bed_id, kind, reason_code, starts_at, ends_at, reason, created_by)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8)",
    )
    .bind(id)
    .bind(body.bed_id)
    .bind(&body.kind)
    .bind(&reason_code)
    .bind(starts)
    .bind(ends)
    .bind(body.reason.clone())
    .bind(user.id)
    .execute(&state.pool)
    .await?;

    crate::audit::record(
        &state.pool,
        Some(&user),
        "block.created",
        "bed_block",
        Some(id),
        serde_json::json!({
            "bed_id": body.bed_id,
            "bed": bed_label,
            "kind": body.kind,
            "reason_code": reason_code,
        }),
    )
    .await;
    state.hub.publish(crate::ws::WsEvent::new(
        crate::modules::topics::BED_CHANGED,
        serde_json::json!({ "bed_id": body.bed_id }),
    ));

    Ok(Json(serde_json::json!({ "ok": true, "id": id })))
}

/// Lift a block early. Only the person who placed it, or an admin, may remove
/// it: a maintenance hold should not be quietly released by whoever is short
/// of beds.
async fn lift(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<serde_json::Value>> {
    let row: Option<(Uuid, Uuid, String, Option<Uuid>)> = sqlx::query_as(
        "SELECT id, bed_id, kind, created_by FROM bed_blocks WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(&state.pool)
    .await?;

    let Some((_, bed_id, kind, created_by)) = row else {
        return Err(ApiError::NotFound("block not found".into()));
    };

    if !user.is_admin() && created_by != Some(user.id) {
        return Err(ApiError::Forbidden(
            "only the person who placed this block, or an administrator, can lift it".into(),
        ));
    }

    sqlx::query("DELETE FROM bed_blocks WHERE id = $1")
        .bind(id)
        .execute(&state.pool)
        .await?;

    crate::audit::record(
        &state.pool,
        Some(&user),
        "block.lifted",
        "bed_block",
        Some(id),
        serde_json::json!({ "bed_id": bed_id, "kind": kind }),
    )
    .await;
    state.hub.publish(crate::ws::WsEvent::new(
        crate::modules::topics::BED_CHANGED,
        serde_json::json!({ "bed_id": bed_id }),
    ));

    Ok(Json(serde_json::json!({ "ok": true })))
}
