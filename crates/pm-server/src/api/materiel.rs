//! C2 · Matériel & Maintenance.
//!
//! The asset register, work orders, preventive plans and inspections.
//!
//! The one relationship that matters is bed → asset. A `beds` row is a *slot*:
//! architecture, permanent, what stays and blocks point at. An `asset` is the
//! physical thing standing in it. They are separate rows so that when a frame
//! breaks the slot survives — the frame goes to `in_repair`, another arrives,
//! and every historical stay keeps pointing at the bed it actually used.
//!
//! Location rule, the only one: an asset with a `bed_id` has no location of its
//! own. It is wherever the bed is, resolved on read. Only a loose asset stores
//! `unit_id` / `room_id`. Storing the same fact twice is two chances to be
//! wrong, and a bed moved to another ward with a copied location behind it is a
//! maintenance crew knocking on the wrong door.

use axum::extract::{Path, Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use uuid::Uuid;

use crate::api::parse_time;
use crate::api::rounds::publish;
use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::patterns::store;
use crate::state::AppState;
use crate::uploads;

const MODULE: &str = "materiel";
const VERROU_KIND: &str = "maintenance";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/assets", get(list_assets).post(create_asset))
        .route("/assets/{id}", get(get_asset).patch(update_asset))
        .route("/assets/for-bed/{bed_id}", get(for_bed))
        .route("/workorders", get(list_orders).post(create_order))
        .route("/workorders/{id}/status", post(order_status))
        .route("/workorders/{id}/assign", post(order_assign))
        .route(
            "/workorders/{id}/photos",
            get(list_photos).post(upload_photos),
        )
        // The default 2 MB body limit would reject a legitimate 5 MB photo
        // before the handler ever sees it, so this route carries its own
        // ceiling: four photos at the per-file cap plus multipart framing.
        .layer(axum::extract::DefaultBodyLimit::max(
            uploads::MAX_PHOTOS * uploads::MAX_UPLOAD_BYTES + 64 * 1024,
        ))
        .route("/photos/{stored}", get(get_photo))
        .route("/plans", get(list_plans).post(create_plan))
        .route("/plans/{id}/run", post(run_plan))
        .route("/plans/{id}/toggle", post(toggle_plan))
        .route("/inspections", post(record_inspection))
}

// ---------------------------------------------------------------------------
// Assets
// ---------------------------------------------------------------------------

#[derive(Serialize)]
pub struct AssetView {
    pub id: Uuid,
    pub kind: String,
    pub label: String,
    pub serial: Option<String>,
    pub vendor: Option<String>,
    pub model: Option<String>,
    pub purchase_date: Option<chrono::NaiveDate>,
    pub status: String,
    pub bed_id: Option<Uuid>,
    pub unit_id: Option<Uuid>,
    pub room_id: Option<Uuid>,
    /// Where it actually is, resolved through the bed when there is one.
    pub location: String,
    pub rentable: bool,
    pub notes: Option<String>,
    pub open_orders: i64,
}

/// The location string, with the bed taking precedence over stored columns.
fn resolve_location(bed_id: Option<Uuid>, unit: Option<&str>, room: Option<&str>) -> String {
    if bed_id.is_some() {
        // The join already resolved unit/room *through* the bed, so the same
        // columns read correctly either way — the point is we never wrote them.
        return [unit, room]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");
    }
    let s = [unit, room]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
    if s.is_empty() {
        "—".to_string()
    } else {
        s
    }
}

const ASSET_SELECT: &str =
    "SELECT a.id, a.kind, a.label, a.serial, a.vendor, a.model, a.purchase_date,
        a.status, a.bed_id,
        COALESCE(a.unit_id, br.unit_id) AS unit_id,
        COALESCE(a.room_id, br.id) AS room_id,
        bu.name AS unit_name, r.label AS room_label, a.rentable, a.notes,
        (SELECT count(*) FROM work_orders w
          WHERE w.asset_id = a.id AND w.status IN ('open','in_progress','blocked')) AS open_orders";

async fn list_assets(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<AssetQuery>,
) -> ApiResult<Json<Vec<AssetView>>> {
    crate::modules::require(&user, MODULE)?;
    let scope = user.module_units(MODULE);

    let rows = sqlx::query_as::<_, AssetRow>(sqlx::AssertSqlSafe(format!(
        "{ASSET_SELECT}
           FROM assets a
           LEFT JOIN beds b ON b.id = a.bed_id
           LEFT JOIN rooms br ON br.id = b.room_id
           LEFT JOIN units bu ON bu.id = COALESCE(a.unit_id, br.unit_id)
           LEFT JOIN rooms r ON r.id = COALESCE(a.room_id, br.id)
          WHERE ($1::text IS NULL OR a.kind = $1)
            AND ($2::text IS NULL OR a.status = $2)
            AND ($3::bool = true OR a.rentable)
            AND ($4::uuid[] IS NULL
                 OR COALESCE(a.unit_id, br.unit_id) = ANY($4)
                 OR a.unit_id IS NULL AND a.bed_id IS NULL)
            AND ($5::text IS NULL OR a.label ILIKE '%'||$5||'%' OR a.serial ILIKE '%'||$5||'%')
          ORDER BY a.kind, a.label
          LIMIT $6"
    )))
    .bind(q.kind)
    .bind(q.status)
    .bind(true)
    .bind(scope)
    .bind(q.q)
    .bind(q.limit.unwrap_or(300))
    .fetch_all(&state.pool)
    .await?;

    Ok(Json(rows.into_iter().map(to_view).collect()))
}

fn to_view(r: AssetRow) -> AssetView {
    AssetView {
        id: r.id,
        kind: r.kind,
        label: r.label,
        serial: r.serial,
        vendor: r.vendor,
        model: r.model,
        purchase_date: r.purchase_date,
        status: r.status,
        bed_id: r.bed_id,
        unit_id: r.unit_id,
        room_id: r.room_id,
        location: resolve_location(r.bed_id, r.unit_name.as_deref(), r.room_label.as_deref()),
        rentable: r.rentable,
        notes: r.notes,
        open_orders: r.open_orders,
    }
}

#[derive(Deserialize)]
pub struct AssetQuery {
    pub kind: Option<String>,
    pub status: Option<String>,
    pub q: Option<String>,
    pub limit: Option<i64>,
}

#[derive(Deserialize)]
pub struct CreateAsset {
    pub kind: String,
    pub label: String,
    pub serial: Option<String>,
    pub vendor: Option<String>,
    pub model: Option<String>,
    pub purchase_date: Option<String>,
    pub bed_id: Option<Uuid>,
    pub unit_id: Option<Uuid>,
    pub room_id: Option<Uuid>,
    #[serde(default)]
    pub rentable: bool,
    pub notes: Option<String>,
}

async fn create_asset(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<CreateAsset>,
) -> ApiResult<Json<AssetView>> {
    crate::modules::require(&user, MODULE)?;
    ApiError::ensure(
        !body.label.trim().is_empty(),
        ApiError::BadRequest,
        "an asset needs a label",
    )?;

    let purchase = body
        .purchase_date
        .as_ref()
        .map(|s| s.parse::<chrono::NaiveDate>())
        .transpose()
        .map_err(|_| ApiError::BadRequest("purchase_date must be YYYY-MM-DD".into()))?;

    let unit = match (body.unit_id, body.bed_id) {
        (Some(u), _) => Some(u),
        (None, Some(bed)) => bed_unit(&state.pool, bed).await?,
        (None, None) => None,
    };
    if let Some(u) = unit {
        ApiError::ensure(
            user.can_access_unit_in(MODULE, u),
            ApiError::Forbidden,
            "that location is outside your assigned units",
        )?;
    }

    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO assets (id, kind, label, serial, vendor, model, purchase_date, status,
                           bed_id, unit_id, room_id, rentable, notes)
         VALUES ($1,$2,$3,$4,$5,$6,$7,'in_service',$8,$9,$10,$11,$12)",
    )
    .bind(id)
    .bind(&body.kind)
    .bind(body.label.trim())
    .bind(&body.serial)
    .bind(&body.vendor)
    .bind(&body.model)
    .bind(purchase)
    .bind(body.bed_id)
    .bind(unit)
    .bind(body.room_id)
    .bind(body.rentable)
    .bind(body.notes.clone())
    .execute(&state.pool)
    .await?;

    publish(&state, MODULE, "asset.created", id);
    Ok(Json(get_asset_row(&state.pool, id).await.map(to_view)?))
}

async fn get_asset(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<serde_json::Value>> {
    crate::modules::require(&user, MODULE)?;
    let asset = get_asset_row(&state.pool, id).await?;

    let orders: Vec<(Uuid, String, String, String, Option<DateTime<Utc>>)> = sqlx::query_as(
        "SELECT id, title, kind, status, due_at FROM work_orders
          WHERE asset_id = $1 ORDER BY closed_at NULLS FIRST, created_at DESC LIMIT 20",
    )
    .bind(id)
    .fetch_all(&state.pool)
    .await?;

    let inspections: Vec<(Uuid, bool, Option<String>, DateTime<Utc>)> = sqlx::query_as(
        "SELECT i.id, i.passed, u.display_name, i.checked_at FROM inspections i
          LEFT JOIN users u ON u.id = i.checked_by
          WHERE i.asset_id = $1 ORDER BY i.checked_at DESC LIMIT 10",
    )
    .bind(id)
    .fetch_all(&state.pool)
    .await?;

    Ok(Json(serde_json::json!({
        "asset": to_view(asset),
        "work_orders": orders.into_iter().map(|(i,t,k,s,d)| serde_json::json!({
            "id": i, "title": t, "kind": k, "status": s, "due_at": d })).collect::<Vec<_>>(),
        "inspections": inspections.into_iter().map(|(i,p,b,a)| serde_json::json!({
            "id": i, "passed": p, "checked_by": b, "checked_at": a })).collect::<Vec<_>>(),
    })))
}

/// Nullable columns go through `clearable`: absent keeps, `null` clears.
///
/// They were plain `Option<T>` before, which means a JSON `null` and an
/// absent field deserialised to the same thing, and `COALESCE` then kept
/// both. The practical result was that serial, vendor, model, the three
/// location columns and notes were write-once through this endpoint — you
/// could put a serial on an asset and never take it off, which is exactly
/// the thing the desk needs to do when a label wears off or a machine is
/// re-serialised under a new inventory number.
#[derive(Deserialize)]
pub struct UpdateAsset {
    pub label: Option<String>,
    #[serde(default, deserialize_with = "crate::api::clearable")]
    pub serial: Option<Option<String>>,
    #[serde(default, deserialize_with = "crate::api::clearable")]
    pub vendor: Option<Option<String>>,
    #[serde(default, deserialize_with = "crate::api::clearable")]
    pub model: Option<Option<String>>,
    pub status: Option<String>,
    #[serde(default, deserialize_with = "crate::api::clearable")]
    pub bed_id: Option<Option<Uuid>>,
    #[serde(default, deserialize_with = "crate::api::clearable")]
    pub unit_id: Option<Option<Uuid>>,
    #[serde(default, deserialize_with = "crate::api::clearable")]
    pub room_id: Option<Option<Uuid>>,
    pub rentable: Option<bool>,
    #[serde(default, deserialize_with = "crate::api::clearable")]
    pub notes: Option<Option<String>>,
}

async fn update_asset(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(body): Json<UpdateAsset>,
) -> ApiResult<Json<AssetView>> {
    crate::modules::require(&user, MODULE)?;
    let existing = get_asset_row(&state.pool, id).await?;

    if let Some(status) = &body.status {
        ApiError::ensure(
            matches!(
                status.as_str(),
                "in_service" | "out_of_service" | "in_repair" | "retired" | "loaned"
            ),
            ApiError::BadRequest,
            "unknown asset status",
        )?;
    }

    // The clearable fields are resolved against the stored row and then
    // written outright; COALESCE is left only on the NOT NULL columns,
    // where "keep" and "absent" are the same thing regardless.
    //
    // Resolving here rather than leaving it to SQL is the point. A COALESCE
    // collapses absent and null back into one state one layer downstream of
    // the deserializer, which is precisely how the patients endpoint ended
    // up wiping a phone number during an unrelated rename. `.flatten()`
    // would do the same thing here, so none of these use it.
    let serial = match body.serial {
        Some(v) => v,
        None => existing.serial.clone(),
    };
    let vendor = match body.vendor {
        Some(v) => v,
        None => existing.vendor.clone(),
    };
    let model = match body.model {
        Some(v) => v,
        None => existing.model.clone(),
    };
    let bed_id = match body.bed_id {
        Some(v) => v,
        None => existing.bed_id,
    };
    let unit_id = match body.unit_id {
        Some(v) => v,
        None => existing.unit_id,
    };
    let room_id = match body.room_id {
        Some(v) => v,
        None => existing.room_id,
    };
    let notes = match body.notes {
        Some(v) => v,
        None => existing.notes.clone(),
    };

    sqlx::query(
        "UPDATE assets SET
            label = COALESCE($2, label),
            serial = $3,
            vendor = $4,
            model = $5,
            status = COALESCE($6, status),
            bed_id = $7,
            unit_id = $8,
            room_id = $9,
            rentable = COALESCE($10, rentable),
            notes = $11,
            updated_at = now()
         WHERE id = $1",
    )
    .bind(id)
    .bind(body.label.as_deref())
    .bind(serial.as_deref())
    .bind(vendor.as_deref())
    .bind(model.as_deref())
    .bind(body.status.as_deref())
    .bind(bed_id)
    .bind(unit_id)
    .bind(room_id)
    .bind(body.rentable)
    .bind(notes.as_deref())
    .execute(&state.pool)
    .await?;

    // Retiring an asset must not leave a live work order pointing at it as if it
    // were still fixable.
    if body.status.as_deref() == Some("retired") {
        sqlx::query(
            "UPDATE work_orders SET status = 'cancelled', closed_at = now(), updated_at = now()
             WHERE asset_id = $1 AND status IN ('open','in_progress','blocked')",
        )
        .bind(id)
        .execute(&state.pool)
        .await?;
    }

    publish(&state, MODULE, "asset.updated", id);
    Ok(Json(get_asset_row(&state.pool, id).await.map(to_view)?))
}

async fn for_bed(
    State(state): State<AppState>,
    user: AuthUser,
    Path(bed_id): Path<Uuid>,
) -> ApiResult<Json<Vec<AssetView>>> {
    crate::modules::require(&user, MODULE)?;
    let rows = sqlx::query_as::<_, AssetRow>(sqlx::AssertSqlSafe(format!(
        "{ASSET_SELECT}
           FROM assets a
           LEFT JOIN beds b ON b.id = a.bed_id
           LEFT JOIN rooms br ON br.id = b.room_id
           LEFT JOIN units bu ON bu.id = COALESCE(a.unit_id, br.unit_id)
           LEFT JOIN rooms r ON r.id = COALESCE(a.room_id, br.id)
          WHERE a.bed_id = $1 ORDER BY a.kind",
    )))
    .bind(bed_id)
    .fetch_all(&state.pool)
    .await?;

    Ok(Json(rows.into_iter().map(to_view).collect()))
}

// ---------------------------------------------------------------------------
// Work orders
// ---------------------------------------------------------------------------

#[derive(Serialize)]
pub struct OrderView {
    pub id: Uuid,
    pub title: String,
    pub detail: Option<String>,
    pub kind: String,
    pub priority: String,
    pub status: String,
    pub asset_id: Option<Uuid>,
    pub asset_label: Option<String>,
    pub asset_kind: Option<String>,
    pub target_label: Option<String>,
    pub unit_id: Option<Uuid>,
    pub unit_name: Option<String>,
    pub bed_id: Option<Uuid>,
    pub bed_label: Option<String>,
    pub reported_by: Option<String>,
    pub assigned_to: Option<Uuid>,
    pub assigned_name: Option<String>,
    pub due_at: Option<DateTime<Utc>>,
    pub overdue: bool,
    pub started_at: Option<DateTime<Utc>>,
    pub closed_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

#[derive(Deserialize)]
pub struct OrderQuery {
    pub status: Option<String>,
    pub priority: Option<String>,
    pub unit: Option<Uuid>,
    /// The expanded unit set of a building or pole scope. Applied before the
    /// LIMIT, which is the whole reason it exists here: filtering the rows
    /// after the fact would quietly drop work orders that were never fetched.
    #[serde(default, deserialize_with = "crate::api::csv_opt_uuids")]
    pub units: Option<Vec<Uuid>>,
    pub mine: Option<bool>,
    pub limit: Option<i64>,
}

async fn list_orders(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<OrderQuery>,
) -> ApiResult<Json<Vec<OrderView>>> {
    crate::modules::require(&user, MODULE)?;
    let scope = user.module_units(MODULE);

    let statuses: Vec<&str> = q
        .status
        .as_deref()
        .map(|s| {
            s.split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_else(|| vec!["open", "in_progress", "blocked"]);

    let rows = sqlx::query_as::<_, OrderRow>(
        "SELECT w.id, w.title, w.detail, w.kind, w.priority, w.status, w.asset_id,
                a.label AS asset_label, a.kind AS asset_kind, w.target_label, w.unit_id,
                u.name AS unit_name, w.bed_id, b.label AS bed_label,
                ru.display_name AS reported_by, w.assigned_to,
                au.display_name AS assigned_name, w.due_at,
                w.started_at, w.closed_at, w.created_at
           FROM work_orders w
           LEFT JOIN assets a ON a.id = w.asset_id
           LEFT JOIN units u ON u.id = w.unit_id
           LEFT JOIN beds b ON b.id = w.bed_id
           LEFT JOIN users ru ON ru.id = w.reported_by
           LEFT JOIN users au ON au.id = w.assigned_to
          WHERE w.status = ANY($1)
            AND ($2::text IS NULL OR w.priority = $2)
            AND ($3::uuid IS NULL OR w.unit_id = $3)
            AND ($4::uuid[] IS NULL OR w.unit_id IS NULL OR w.unit_id = ANY($4))
            AND ($5::bool = false OR w.assigned_to = $6)
            AND ($7::uuid[] IS NULL OR w.unit_id = ANY($7))
          ORDER BY CASE w.priority WHEN 'urgent' THEN 0 WHEN 'high' THEN 1
                                 WHEN 'medium' THEN 2 ELSE 3 END,
                   w.due_at NULLS LAST
          LIMIT $8",
    )
    .bind(&statuses)
    .bind(&q.priority)
    .bind(q.unit)
    .bind(scope)
    .bind(q.mine.unwrap_or(false))
    .bind(user.id)
    .bind(&q.units)
    .bind(q.limit.unwrap_or(200))
    .fetch_all(&state.pool)
    .await?;

    let now = Utc::now();
    Ok(Json(
        rows.into_iter()
            .map(|r| OrderView {
                id: r.id,
                title: r.title,
                detail: r.detail,
                kind: r.kind,
                priority: r.priority,
                status: r.status,
                asset_id: r.asset_id,
                asset_label: r.asset_label,
                asset_kind: r.asset_kind,
                target_label: r.target_label,
                unit_id: r.unit_id,
                unit_name: r.unit_name,
                bed_id: r.bed_id,
                bed_label: r.bed_label,
                reported_by: r.reported_by,
                assigned_to: r.assigned_to,
                assigned_name: r.assigned_name,
                due_at: r.due_at,
                overdue: r.due_at.map(|d| d < now).unwrap_or(false),
                started_at: r.started_at,
                closed_at: r.closed_at,
                created_at: r.created_at,
            })
            .collect(),
    ))
}

#[derive(Deserialize)]
pub struct CreateOrder {
    pub title: String,
    pub detail: Option<String>,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub priority: Option<String>,
    pub asset_id: Option<Uuid>,
    pub unit_id: Option<Uuid>,
    pub room_id: Option<Uuid>,
    pub bed_id: Option<Uuid>,
    pub target_label: Option<String>,
    pub due_at: Option<String>,
    pub assigned_to: Option<Uuid>,
}

async fn create_order(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<CreateOrder>,
) -> ApiResult<Json<OrderView>> {
    crate::modules::require(&user, MODULE)?;
    ApiError::ensure(
        !body.title.trim().is_empty(),
        ApiError::BadRequest,
        "an order needs a title",
    )?;

    let kind = body.kind.unwrap_or_else(|| "corrective".into());
    let priority = body.priority.unwrap_or_else(|| "medium".into());
    ApiError::ensure(
        matches!(kind.as_str(), "corrective" | "preventive" | "inspection"),
        ApiError::BadRequest,
        "unknown order kind",
    )?;
    ApiError::ensure(
        matches!(priority.as_str(), "low" | "medium" | "high" | "urgent"),
        ApiError::BadRequest,
        "unknown priority",
    )?;

    let due = body.due_at.as_ref().map(|s| parse_time(s)).transpose()?;

    // A work order on an asset installed in a bed inherits that bed.
    //
    // `assets.bed_id` is nullable, and `fetch_optional` already spends its
    // `Option` on "is there a row", so the column's own nullability needs a
    // second one on the decode type. Reading the row-presence Option as if it
    // were the column's made every asset that is not bolted to a bed — a
    // fridge, a TV, a wheelchair in the storeroom — answer 500 with
    // "unexpected null", and the transaction rolled back so no order existed.
    let bed_id = match (body.bed_id, body.asset_id) {
        (Some(b), _) => Some(b),
        (None, Some(a)) => {
            sqlx::query_scalar::<_, Option<Uuid>>("SELECT bed_id FROM assets WHERE id = $1")
                .bind(a)
                .fetch_optional(&state.pool)
                .await?
                .flatten()
        }
        (None, None) => None,
    };
    // Where the thing actually is. A bed wins, because the bed is what the
    // ward sees; failing that, the asset's own recorded location stands.
    //
    // Falling through to `None` when there was no bed left the order with no
    // unit at all, and the guard below only fires on `Some`, so it was
    // skipped entirely: a technician scoped to Chirurgie could raise an
    // order on Cardiologie's fridge, and Cardiologie would never see that
    // order on their own board either.
    let asset_loc: Option<(Option<Uuid>, Option<Uuid>)> = match body.asset_id {
        Some(a) => {
            sqlx::query_as("SELECT unit_id, room_id FROM assets WHERE id = $1")
                .bind(a)
                .fetch_optional(&state.pool)
                .await?
        }
        None => None,
    };
    let from_bed = match bed_id {
        Some(b) => bed_unit(&state.pool, b).await?,
        None => None,
    };
    let unit_id = body
        .unit_id
        .or(from_bed)
        .or_else(|| asset_loc.as_ref().and_then(|l| l.0));
    let room_id = body
        .room_id
        .or_else(|| asset_loc.as_ref().and_then(|l| l.1));
    if let Some(u) = unit_id {
        ApiError::ensure(
            user.can_access_unit_in(MODULE, u),
            ApiError::Forbidden,
            "that target is outside your assigned units",
        )?;
    }

    let id = Uuid::now_v7();
    let mut tx = state.pool.begin().await?;

    sqlx::query(
        "INSERT INTO work_orders (id, asset_id, unit_id, room_id, bed_id, target_label, kind,
                                priority, title, detail, reported_by, assigned_to, status, due_at)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,'open',$13)",
    )
    .bind(id)
    .bind(body.asset_id)
    .bind(unit_id)
    .bind(room_id)
    .bind(bed_id)
    .bind(body.target_label.clone())
    .bind(&kind)
    .bind(&priority)
    .bind(body.title.trim())
    .bind(body.detail.clone())
    .bind(user.id)
    .bind(body.assigned_to)
    .bind(due)
    .execute(&mut *tx)
    .await?;

    // The Verrou: a bed with a live work order on it is not assignable.
    if let Some(bed) = bed_id {
        let block = store::lay_verrou(
            &mut *tx,
            bed,
            VERROU_KIND,
            Utc::now(),
            None,
            Some(&format!("work order: {}", body.title.trim())),
            user.id,
        )
        .await?;
        sqlx::query("UPDATE work_orders SET block_id = $1 WHERE id = $2")
            .bind(block)
            .bind(id)
            .execute(&mut *tx)
            .await?;
        state.hub.publish(crate::ws::WsEvent::new(
            crate::modules::topics::BED_CHANGED,
            serde_json::json!({ "bed_id": bed }),
        ));
    }

    tx.commit().await?;
    publish(&state, MODULE, "workorder.created", id);

    Ok(Json(load_order(&state.pool, id).await?))
}

// ---------------------------------------------------------------------------
// Work order photos
// ---------------------------------------------------------------------------

#[derive(Serialize)]
pub struct PhotoView {
    pub id: Uuid,
    pub stored_name: String,
    pub original_name: String,
    pub content_type: String,
    pub byte_size: i32,
    pub width: Option<i32>,
    pub height: Option<i32>,
    pub caption: Option<String>,
    pub uploaded_by: Option<String>,
    pub created_at: DateTime<Utc>,
}

async fn list_photos(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<Vec<PhotoView>>> {
    crate::modules::require(&user, MODULE)?;
    let order = load_order(&state.pool, id).await?;
    check_order_access(&user, order.unit_id)?;

    let rows = sqlx::query_as::<_, PhotoRow>(
        "SELECT p.id, p.stored_name, p.original_name, p.content_type, p.byte_size,
                p.width, p.height, p.caption, p.created_at, u.display_name AS uploaded_by
           FROM work_order_photos p
           LEFT JOIN users u ON u.id = p.uploaded_by
          WHERE p.work_order_id = $1
          ORDER BY p.created_at",
    )
    .bind(id)
    .fetch_all(&state.pool)
    .await?;

    Ok(Json(
        rows.into_iter()
            .map(|r| PhotoView {
                id: r.id,
                stored_name: r.stored_name,
                original_name: r.original_name,
                content_type: r.content_type,
                byte_size: r.byte_size,
                width: r.width,
                height: r.height,
                caption: r.caption,
                uploaded_by: r.uploaded_by,
                created_at: r.created_at,
            })
            .collect(),
    ))
}

/// Attach photos to an order.
///
/// The bytes are resized and re-encoded before they touch the disk, so what is
/// stored is never what the browser sent. The name recorded is minted here;
/// `original_name` is kept only as a caption-ish hint for whoever reads the
/// order, and is never used to build a path.
async fn upload_photos(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    mut multipart: axum::extract::Multipart,
) -> ApiResult<Json<Vec<PhotoView>>> {
    crate::modules::require(&user, MODULE)?;
    let order = load_order(&state.pool, id).await?;
    check_order_access(&user, order.unit_id)?;

    let existing: i64 =
        sqlx::query_scalar("SELECT count(*) FROM work_order_photos WHERE work_order_id = $1")
            .bind(id)
            .fetch_one(&state.pool)
            .await?;
    ApiError::ensure(
        (existing as usize) < uploads::MAX_PHOTOS,
        ApiError::BadRequest,
        "this order already has the maximum number of photos",
    )?;

    let mut saved: Vec<PhotoView> = Vec::new();
    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| ApiError::BadRequest(format!("could not read the upload: {e}")))?
    {
        // Only the `photos` field is read. Ignoring anything else keeps a
        // confused client from having its metadata rows treated as images.
        if field.name() != Some("photos") {
            continue;
        }
        if saved.len() + existing as usize >= uploads::MAX_PHOTOS {
            break;
        }

        let original_name = field.file_name().unwrap_or("photo").to_owned();
        let bytes = field
            .bytes()
            .await
            .map_err(|e| ApiError::BadRequest(format!("could not read the photo: {e}")))?;

        let stored = uploads::store(&state.config, &bytes)?;

        let pid = Uuid::now_v7();
        sqlx::query(
            "INSERT INTO work_order_photos (id, work_order_id, stored_name, original_name,
                    content_type, byte_size, width, height, uploaded_by)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)",
        )
        .bind(pid)
        .bind(id)
        .bind(&stored.stored_name)
        .bind(&original_name)
        .bind(&stored.content_type)
        .bind(stored.byte_size)
        .bind(stored.width)
        .bind(stored.height)
        .bind(user.id)
        .execute(&state.pool)
        .await?;

        saved.push(PhotoView {
            id: pid,
            stored_name: stored.stored_name,
            original_name,
            content_type: stored.content_type,
            byte_size: stored.byte_size,
            width: Some(stored.width),
            height: Some(stored.height),
            caption: None,
            uploaded_by: Some(user.display_name.clone()),
            created_at: Utc::now(),
        });
    }

    ApiError::ensure(
        !saved.is_empty(),
        ApiError::BadRequest,
        "no photo was received",
    )?;
    publish(&state, MODULE, "workorder.photos", id);

    Ok(Json(saved))
}

/// Serve one stored photo.
///
/// The stored name is the only handle a caller brings here, and it is not a
/// capability: knowing the filename is not a right to the bytes. The name
/// is resolved to the order it belongs to and the order's unit decides, the
/// same way the list decides. A name with no row behind it is a 404 rather
/// than a read from disk, so the uploads directory is not somewhere a
/// logged-in user can browse by guessing at names.
async fn get_photo(
    State(state): State<AppState>,
    user: AuthUser,
    Path(stored): Path<String>,
) -> ApiResult<impl axum::response::IntoResponse> {
    crate::modules::require(&user, MODULE)?;

    let order_id: Option<Uuid> =
        sqlx::query_scalar("SELECT work_order_id FROM work_order_photos WHERE stored_name = $1")
            .bind(&stored)
            .fetch_optional(&state.pool)
            .await?;
    let order_id = ApiError::required(order_id, "photo")?;
    let order = load_order(&state.pool, order_id).await?;
    check_order_access(&user, order.unit_id)?;

    let bytes = uploads::read(&state.config, &stored)?;
    Ok((
        [
            (axum::http::header::CONTENT_TYPE, "image/jpeg".to_owned()),
            (
                axum::http::header::CACHE_CONTROL,
                "private, max-age=86400".to_owned(),
            ),
        ],
        bytes,
    ))
}

/// A photo belongs to an order, and an order belongs to a unit. The unit is
/// what the access check is actually about.
fn check_order_access(user: &AuthUser, unit_id: Option<Uuid>) -> Result<(), ApiError> {
    match unit_id {
        Some(u) => user
            .can_access_unit_in(MODULE, u)
            .then_some(())
            .ok_or_else(|| ApiError::Forbidden("that order is outside your assigned units".into())),
        None => Ok(()),
    }
}

#[derive(sqlx::FromRow)]
struct PhotoRow {
    id: Uuid,
    stored_name: String,
    original_name: String,
    content_type: String,
    byte_size: i32,
    width: Option<i32>,
    height: Option<i32>,
    caption: Option<String>,
    created_at: DateTime<Utc>,
    uploaded_by: Option<String>,
}

#[derive(Deserialize)]
pub struct OrderStatusBody {
    pub status: String,
    pub note: Option<String>,
}

/// Closing an order is what gives the bed back.
///
/// The Verrou is lifted on `done` and `cancelled` and on nothing else. A work
/// order parked at `blocked` keeps the bed out of service on purpose — that is
/// what "we cannot fix this yet" looks like on the board.
async fn order_status(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(body): Json<OrderStatusBody>,
) -> ApiResult<Json<serde_json::Value>> {
    crate::modules::require(&user, MODULE)?;
    let row: Option<(Uuid, Option<Uuid>, Option<Uuid>, String)> =
        sqlx::query_as("SELECT id, bed_id, block_id, status FROM work_orders WHERE id = $1")
            .bind(id)
            .fetch_optional(&state.pool)
            .await?;
    let (oid, bed_id, block_id, current) = ApiError::required(row, "work order")?;

    let next = body.status.as_str();
    ApiError::ensure(
        matches!(
            next,
            "open" | "in_progress" | "blocked" | "done" | "cancelled"
        ),
        ApiError::BadRequest,
        "unknown order status",
    )?;

    let closing = matches!(next, "done" | "cancelled");

    let mut tx = state.pool.begin().await?;
    sqlx::query(
        "UPDATE work_orders SET status = $1, updated_at = now(),
            started_at = COALESCE(started_at, CASE WHEN $1 = 'in_progress' THEN now() END),
            closed_at = CASE WHEN $1 IN ('done','cancelled') THEN now() ELSE closed_at END,
            detail = COALESCE($2, detail)
         WHERE id = $3",
    )
    .bind(next)
    .bind(body.note.as_deref())
    .bind(oid)
    .execute(&mut *tx)
    .await?;

    let mut freed = None;
    if closing {
        if let Some(block) = block_id {
            if let Some(bed) = store::lift_verrou(&mut *tx, block).await? {
                freed = Some(bed);
            }
        } else if let Some(bed) = bed_id {
            // No recorded lock id — fall back to lifting by kind so a bed is
            // never stranded by a bookkeeping gap.
            store::lift_verrous_of_kind(&mut *tx, bed, VERROU_KIND).await?;
            freed = Some(bed);
        }
        // The asset comes back too, unless it was explicitly retired.
        if next == "done" {
            sqlx::query(
                "UPDATE assets SET status = 'in_service', updated_at = now()
                 WHERE id = (SELECT asset_id FROM work_orders WHERE id = $1)
                   AND status = 'in_repair'",
            )
            .bind(oid)
            .execute(&mut *tx)
            .await?;
        }
    }
    tx.commit().await?;

    if let Some(bed) = freed {
        state.hub.publish(crate::ws::WsEvent::new(
            crate::modules::topics::BED_CHANGED,
            serde_json::json!({ "bed_id": bed }),
        ));
    }
    publish(&state, MODULE, "workorder.updated", id);

    Ok(Json(serde_json::json!({
        "ok": true, "previous": current, "status": next, "released_bed": freed
    })))
}

#[derive(Deserialize)]
pub struct AssignBody {
    pub assigned_to: Option<Uuid>,
}

async fn order_assign(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(body): Json<AssignBody>,
) -> ApiResult<Json<serde_json::Value>> {
    crate::modules::require(&user, MODULE)?;
    sqlx::query(
        "UPDATE work_orders SET assigned_to = $1, updated_at = now(),
            status = CASE WHEN $1 IS NOT NULL AND status = 'open' THEN 'in_progress' ELSE status END
         WHERE id = $2",
    )
    .bind(body.assigned_to)
    .bind(id)
    .execute(&state.pool)
    .await?;
    publish(&state, MODULE, "workorder.assigned", id);
    Ok(Json(serde_json::json!({ "ok": true })))
}

// ---------------------------------------------------------------------------
// Preventive plans
// ---------------------------------------------------------------------------

#[derive(Serialize)]
pub struct PlanView {
    pub id: Uuid,
    pub title: String,
    pub asset_kind: String,
    pub asset_id: Option<Uuid>,
    pub interval_days: i32,
    pub last_done_at: Option<DateTime<Utc>>,
    pub next_due_at: DateTime<Utc>,
    pub assign_role: Option<String>,
    pub is_active: bool,
    pub due_now: bool,
    /// How many assets this plan would generate work for.
    pub covers: i64,
}

async fn list_plans(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Json<Vec<PlanView>>> {
    crate::modules::require(&user, MODULE)?;
    let rows: Vec<PlanRow> = sqlx::query_as(
        "SELECT p.id, p.title, p.asset_kind, p.asset_id, p.interval_days, p.last_done_at,
                p.next_due_at, p.assign_role, p.is_active,
                (SELECT count(*) FROM assets a
                  WHERE (p.asset_id IS NOT NULL AND a.id = p.asset_id)
                     OR (p.asset_id IS NULL AND a.kind = p.asset_kind AND a.status <> 'retired')) AS covers
           FROM maintenance_plans p ORDER BY p.next_due_at",
    )
    .fetch_all(&state.pool)
    .await?;

    let now = Utc::now();
    Ok(Json(
        rows.into_iter()
            .map(|r| PlanView {
                id: r.id,
                title: r.title,
                asset_kind: r.asset_kind,
                asset_id: r.asset_id,
                interval_days: r.interval_days,
                last_done_at: r.last_done_at,
                next_due_at: r.next_due_at,
                assign_role: r.assign_role,
                is_active: r.is_active,
                due_now: r.next_due_at <= now,
                covers: r.covers,
            })
            .collect(),
    ))
}

#[derive(Deserialize)]
pub struct CreatePlan {
    pub title: String,
    pub asset_kind: String,
    pub asset_id: Option<Uuid>,
    pub interval_days: i32,
    pub assign_role: Option<String>,
    pub first_due_at: Option<String>,
}

async fn create_plan(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<CreatePlan>,
) -> ApiResult<Json<serde_json::Value>> {
    crate::modules::require(&user, MODULE)?;
    ApiError::ensure(
        body.interval_days > 0,
        ApiError::BadRequest,
        "the interval must be at least one day",
    )?;

    let first = match body
        .first_due_at
        .as_ref()
        .map(|s| parse_time(s))
        .transpose()?
    {
        Some(t) => t,
        None => Utc::now() + chrono::Duration::days(body.interval_days as i64),
    };

    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO maintenance_plans (id, title, asset_kind, asset_id, interval_days,
                                      next_due_at, assign_role, is_active)
         VALUES ($1,$2,$3,$4,$5,$6,$7,true)",
    )
    .bind(id)
    .bind(&body.title)
    .bind(&body.asset_kind)
    .bind(body.asset_id)
    .bind(body.interval_days)
    .bind(first)
    .bind(body.assign_role.clone())
    .execute(&state.pool)
    .await?;

    publish(&state, MODULE, "plan.created", id);
    Ok(Json(serde_json::json!({ "id": id, "next_due_at": first })))
}

/// Run a plan now: raise one work order per covered asset.
///
/// Returns how many were raised rather than silently skipping duplicates, so a
/// scheduler that fires twice is visible instead of quietly idempotent.
async fn run_plan(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<serde_json::Value>> {
    crate::modules::require(&user, MODULE)?;
    let plan: Option<(String, String, Option<Uuid>, i32, Option<String>)> = sqlx::query_as(
        "SELECT title, asset_kind, asset_id, interval_days, assign_role
           FROM maintenance_plans WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(&state.pool)
    .await?;
    let (title, asset_kind, asset_id, interval, assign_role) =
        ApiError::required(plan, "maintenance plan")?;

    let assets: Vec<(Uuid, String, Option<Uuid>)> = if let Some(a) = asset_id {
        sqlx::query_as("SELECT id, label, bed_id FROM assets WHERE id = $1")
            .bind(a)
            .fetch_all(&state.pool)
            .await?
    } else {
        sqlx::query_as(
            "SELECT id, label, bed_id FROM assets
              WHERE kind = $1 AND status <> 'retired' ORDER BY label",
        )
        .bind(&asset_kind)
        .fetch_all(&state.pool)
        .await?
    };

    // Routing a generated order to a *roster* rather than to whoever pressed
    // the button needs a technician schedule this module does not have yet. Until
    // it does, the runner takes the work: an order nobody owns is an order
    // nobody does.
    let assignee: Option<Uuid> = Some(user.id);
    let _ = &assign_role;

    let mut raised = 0usize;
    let mut tx = state.pool.begin().await?;
    for (aid, label, bed_id) in &assets {
        // Skip an asset that already has this kind of order open: a plan that
        // doubles up every time someone presses the button is a plan nobody runs.
        let open: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM work_orders
              WHERE asset_id = $1 AND kind = 'preventive' AND status IN ('open','in_progress','blocked')",
        )
        .bind(aid)
        .fetch_one(&mut *tx)
        .await?;
        if open > 0 {
            continue;
        }

        let wid = Uuid::now_v7();
        sqlx::query(
            "INSERT INTO work_orders (id, asset_id, bed_id, kind, priority, title, reported_by,
                                    assigned_to, status, due_at)
             VALUES ($1,$2,$3,'preventive','medium',$4,$5,$6,'open',$7)",
        )
        .bind(wid)
        .bind(aid)
        .bind(*bed_id)
        .bind(format!("{title} — {label}"))
        .bind(user.id)
        .bind(assignee)
        .bind(Utc::now() + chrono::Duration::days(interval as i64))
        .execute(&mut *tx)
        .await?;
        raised += 1;
    }

    sqlx::query(
        "UPDATE maintenance_plans SET last_done_at = now(),
            next_due_at = now() + ($1 || ' days')::interval WHERE id = $2",
    )
    .bind(interval.to_string())
    .bind(id)
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;
    publish(&state, MODULE, "plan.ran", id);
    Ok(Json(
        serde_json::json!({ "raised": raised, "covered": assets.len() }),
    ))
}

/// Retiring a maintenance plan, or bringing it back.
///
/// Plans are hospital-wide, so there is no unit to check here — but there
/// is an id, and the old shape answered `{ok: true}` whether or not the
/// plan existed. `RETURNING` makes the response mean something: the
/// caller sees which way the flag landed, and a plan that is not there is
/// a 404 rather than a success.
async fn toggle_plan(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<serde_json::Value>> {
    crate::modules::require(&user, MODULE)?;
    let is_active: Option<bool> = sqlx::query_scalar(
        "UPDATE maintenance_plans SET is_active = NOT is_active WHERE id = $1 RETURNING is_active",
    )
    .bind(id)
    .fetch_optional(&state.pool)
    .await?;
    let is_active = ApiError::required(is_active, "maintenance plan")?;
    publish(&state, MODULE, "plan.changed", id);
    Ok(Json(
        serde_json::json!({ "id": id, "is_active": is_active }),
    ))
}

// ---------------------------------------------------------------------------
// Inspections
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct InspectionBody {
    pub asset_id: Uuid,
    pub work_order_id: Option<Uuid>,
    pub plan_id: Option<Uuid>,
    pub passed: bool,
    #[serde(default)]
    pub items: serde_json::Value,
    pub note: Option<String>,
}

async fn record_inspection(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<InspectionBody>,
) -> ApiResult<Json<serde_json::Value>> {
    crate::modules::require(&user, MODULE)?;
    // The COALESCE is allowed to come back empty — an asset with neither a
    // unit of its own nor a bed has no location to authorise against, and
    // `required` below is what should say so. That only happens if the
    // decode admits the column can be null; otherwise the missing location
    // surfaces as a 500 instead of the refusal it is.
    let unit: Option<Uuid> = sqlx::query_scalar::<_, Option<Uuid>>(
        "SELECT COALESCE(a.unit_id, br.unit_id) FROM assets a
           LEFT JOIN beds b ON b.id = a.bed_id
           LEFT JOIN rooms br ON br.id = b.room_id
          WHERE a.id = $1",
    )
    .bind(body.asset_id)
    .fetch_optional(&state.pool)
    .await?
    .flatten();
    let unit = ApiError::required(unit, "asset location")?;
    ApiError::ensure(
        user.can_access_unit_in(MODULE, unit),
        ApiError::Forbidden,
        "that asset is outside your assigned units",
    )?;

    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO inspections (id, work_order_id, asset_id, plan_id, passed, checked_by, items, note)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8)",
    )
    .bind(id)
    .bind(body.work_order_id)
    .bind(body.asset_id)
    .bind(body.plan_id)
    .bind(body.passed)
    .bind(user.id)
    .bind(body.items.clone())
    .bind(body.note.clone())
    .execute(&state.pool)
    .await?;

    // A failed inspection puts the asset back on the list rather than letting
    // the pass-and-forget pattern end the conversation.
    if !body.passed {
        sqlx::query("UPDATE assets SET status = 'in_repair', updated_at = now() WHERE id = $1")
            .bind(body.asset_id)
            .execute(&state.pool)
            .await?;
    }

    publish(&state, MODULE, "inspection.recorded", id);
    Ok(Json(serde_json::json!({ "id": id, "passed": body.passed })))
}

// ---------------------------------------------------------------------------
// Rows
// ---------------------------------------------------------------------------

async fn bed_unit(pool: &PgPool, bed_id: Uuid) -> ApiResult<Option<Uuid>> {
    let u: Option<Uuid> = sqlx::query_scalar(
        "SELECT r.unit_id FROM beds b JOIN rooms r ON r.id = b.room_id WHERE b.id = $1",
    )
    .bind(bed_id)
    .fetch_optional(pool)
    .await?;
    Ok(u)
}

#[derive(sqlx::FromRow)]
struct AssetRow {
    id: Uuid,
    kind: String,
    label: String,
    serial: Option<String>,
    vendor: Option<String>,
    model: Option<String>,
    purchase_date: Option<chrono::NaiveDate>,
    status: String,
    bed_id: Option<Uuid>,
    unit_id: Option<Uuid>,
    room_id: Option<Uuid>,
    unit_name: Option<String>,
    room_label: Option<String>,
    rentable: bool,
    notes: Option<String>,
    open_orders: i64,
}

async fn get_asset_row(pool: &PgPool, id: Uuid) -> ApiResult<AssetRow> {
    let row = sqlx::query_as::<_, AssetRow>(sqlx::AssertSqlSafe(format!(
        "{ASSET_SELECT}
           FROM assets a
           LEFT JOIN beds b ON b.id = a.bed_id
           LEFT JOIN rooms br ON br.id = b.room_id
           LEFT JOIN units bu ON bu.id = COALESCE(a.unit_id, br.unit_id)
           LEFT JOIN rooms r ON r.id = COALESCE(a.room_id, br.id)
          WHERE a.id = $1",
    )))
    .bind(id)
    .fetch_optional(pool)
    .await?;
    ApiError::required(row, "asset")
}

#[derive(sqlx::FromRow)]
struct OrderRow {
    id: Uuid,
    title: String,
    detail: Option<String>,
    kind: String,
    priority: String,
    status: String,
    asset_id: Option<Uuid>,
    asset_label: Option<String>,
    asset_kind: Option<String>,
    target_label: Option<String>,
    unit_id: Option<Uuid>,
    unit_name: Option<String>,
    bed_id: Option<Uuid>,
    bed_label: Option<String>,
    reported_by: Option<String>,
    assigned_to: Option<Uuid>,
    assigned_name: Option<String>,
    due_at: Option<DateTime<Utc>>,
    started_at: Option<DateTime<Utc>>,
    closed_at: Option<DateTime<Utc>>,
    created_at: DateTime<Utc>,
}

async fn load_order(pool: &PgPool, id: Uuid) -> ApiResult<OrderView> {
    let r = sqlx::query_as::<_, OrderRow>(
        "SELECT w.id, w.title, w.detail, w.kind, w.priority, w.status, w.asset_id,
                a.label AS asset_label, a.kind AS asset_kind, w.target_label, w.unit_id,
                u.name AS unit_name, w.bed_id, b.label AS bed_label,
                ru.display_name AS reported_by, w.assigned_to,
                au.display_name AS assigned_name, w.due_at,
                w.started_at, w.closed_at, w.created_at
           FROM work_orders w
           LEFT JOIN assets a ON a.id = w.asset_id
           LEFT JOIN units u ON u.id = w.unit_id
           LEFT JOIN beds b ON b.id = w.bed_id
           LEFT JOIN users ru ON ru.id = w.reported_by
           LEFT JOIN users au ON au.id = w.assigned_to
          WHERE w.id = $1",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    let r = ApiError::required(r, "work order")?;
    let now = Utc::now();
    Ok(OrderView {
        id: r.id,
        title: r.title,
        detail: r.detail,
        kind: r.kind,
        priority: r.priority,
        status: r.status,
        asset_id: r.asset_id,
        asset_label: r.asset_label,
        asset_kind: r.asset_kind,
        target_label: r.target_label,
        unit_id: r.unit_id,
        unit_name: r.unit_name,
        bed_id: r.bed_id,
        bed_label: r.bed_label,
        reported_by: r.reported_by,
        assigned_to: r.assigned_to,
        assigned_name: r.assigned_name,
        due_at: r.due_at,
        overdue: r.due_at.map(|d| d < now).unwrap_or(false),
        started_at: r.started_at,
        closed_at: r.closed_at,
        created_at: r.created_at,
    })
}

#[derive(sqlx::FromRow)]
struct PlanRow {
    id: Uuid,
    title: String,
    asset_kind: String,
    asset_id: Option<Uuid>,
    interval_days: i32,
    last_done_at: Option<DateTime<Utc>>,
    next_due_at: DateTime<Utc>,
    assign_role: Option<String>,
    is_active: bool,
    covers: i64,
}
