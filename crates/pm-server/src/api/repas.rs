//! C3 · Repas.
//!
//! Menus, orders and the kitchen queue.
//!
//! The load-bearing constraint is the unique key on `(stay, date, meal)`: a
//! patient gets one tray per meal. Every number the kitchen acts on is a count
//! over that table, not a tally someone keeps on paper, which is the difference
//! between a kitchen that knows how many lunches it owes and one that guesses.
//!
//! The companion tray is *derived*, not asked. The Accompagnant pattern already
//! says whether someone is sleeping in the room; re-asking the ward produces a
//! second answer that can disagree with the first.

use axum::extract::{Path, Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::api::rounds::publish;
use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::patterns::accompagnant::Companion;
use crate::state::AppState;

const MODULE: &str = "repas";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/menus", get(list_menus).post(create_menu))
        .route("/menus/{id}/toggle", post(toggle_menu))
        .route("/orders", get(list_orders).post(create_order))
        .route("/orders/bulk", post(create_orders_bulk))
        .route("/orders/{id}/status", post(order_status))
        .route("/kitchen", get(kitchen))
}

fn valid_meal(m: &str) -> bool {
    matches!(m, "breakfast" | "lunch" | "dinner" | "supper")
}

fn parse_date(raw: &str) -> ApiResult<NaiveDate> {
    NaiveDate::parse_from_str(raw, "%Y-%m-%d")
        .map_err(|_| ApiError::BadRequest(format!("`{raw}` is not a YYYY-MM-DD date")))
}

// ---------------------------------------------------------------------------
// Menus
// ---------------------------------------------------------------------------

#[derive(Serialize)]
pub struct MenuView {
    pub id: Uuid,
    pub menu_date: NaiveDate,
    pub meal: String,
    pub unit_id: Uuid,
    pub unit_name: String,
    pub title: String,
    pub options: serde_json::Value,
    /// Carried out so a screen showing retired menus can tell which is which
    /// and offer the right button.
    pub is_active: bool,
    pub ordered: i64,
}

#[derive(Deserialize)]
pub struct MenuQuery {
    pub date: Option<String>,
    pub unit: Option<Uuid>,
    pub meal: Option<String>,
    /// Bring back the retired ones too.
    ///
    /// Without this the retire button is a one-way door on the screen that
    /// pressed it: a retired menu drops out of the list, and the only way to
    /// put it back is to know the id of something that is no longer shown.
    /// Off by default, because the kitchen board wants today's menus, not a
    /// graveyard.
    pub include_retired: Option<bool>,
}

async fn list_menus(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<MenuQuery>,
) -> ApiResult<Json<Vec<MenuView>>> {
    crate::modules::require(&user, MODULE)?;
    let scope = user.module_units(MODULE);
    let day = q.date.as_deref().map(|s| parse_date(s)).transpose()?;
    let show_retired = q.include_retired.unwrap_or(false);

    let rows: Vec<(
        Uuid,
        NaiveDate,
        String,
        Uuid,
        String,
        String,
        serde_json::Value,
        bool,
        i64,
    )> = sqlx::query_as(
        "SELECT m.id, m.menu_date, m.meal, m.unit_id, u.name, m.title, m.options, m.is_active,
                    (SELECT count(*) FROM meal_orders o
                      WHERE o.menu_id = m.id AND o.status <> 'cancelled') AS ordered
               FROM meal_menus m
               JOIN units u ON u.id = m.unit_id
              WHERE ($1::date IS NULL OR m.menu_date = $1)
                AND ($2::uuid IS NULL OR m.unit_id = $2)
                AND ($3::text IS NULL OR m.meal = $3)
                AND ($4::uuid[] IS NULL OR m.unit_id = ANY($4))
                AND ($5::bool IS TRUE OR m.is_active)
              ORDER BY m.menu_date, m.meal, u.name",
    )
    .bind(day)
    .bind(q.unit)
    .bind(q.meal.clone())
    .bind(scope)
    .bind(show_retired)
    .fetch_all(&state.pool)
    .await?;

    Ok(Json(
        rows.into_iter()
            .map(
                |(id, d, meal, unit_id, unit_name, title, options, is_active, ordered)| MenuView {
                    id,
                    menu_date: d,
                    meal,
                    unit_id,
                    unit_name,
                    title,
                    options,
                    is_active,
                    ordered,
                },
            )
            .collect(),
    ))
}

#[derive(Deserialize)]
pub struct CreateMenu {
    pub date: String,
    pub meal: String,
    pub unit_id: Uuid,
    pub title: String,
    #[serde(default)]
    pub options: serde_json::Value,
}

async fn create_menu(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<CreateMenu>,
) -> ApiResult<Json<serde_json::Value>> {
    crate::modules::require(&user, MODULE)?;
    ApiError::ensure(valid_meal(&body.meal), ApiError::BadRequest, "unknown meal")?;
    ApiError::ensure(
        user.can_access_unit_in(MODULE, body.unit_id),
        ApiError::Forbidden,
        "that unit is outside your assignment",
    )?;
    let day = parse_date(&body.date)?;

    let id = Uuid::now_v7();
    // `is_active = true` on the conflict path: publishing a menu is the act
    // of turning it on. Without it, a menu that had been retired and was
    // then republished kept its retired flag, so the kitchen wrote a menu
    // that never appeared anywhere — the list filtered it out and there was
    // no screen showing why.
    //
    // `RETURNING id` rather than the minted uuid, because on the conflict
    // path the minted one is thrown away and the existing row keeps its own.
    // Answering with the discarded id hands the caller an identifier that is
    // not in the table, so every later call against it — the retire toggle
    // among them — is a 404 about a menu that plainly exists on screen.
    let real_id: Uuid = sqlx::query_scalar(
        "INSERT INTO meal_menus (id, menu_date, meal, unit_id, title, options)
         VALUES ($1,$2,$3,$4,$5,$6)
         ON CONFLICT (menu_date, meal, unit_id)
         DO UPDATE SET title = EXCLUDED.title, options = EXCLUDED.options, is_active = true
         RETURNING id",
    )
    .bind(id)
    .bind(day)
    .bind(&body.meal)
    .bind(body.unit_id)
    .bind(&body.title)
    .bind(body.options.clone())
    .fetch_one(&state.pool)
    .await?;

    publish(&state, MODULE, "menu.changed", real_id);
    Ok(Json(serde_json::json!({ "id": real_id })))
}

/// Taking a menu off, or putting it back.
///
/// The column existed and the read filtered on it, but nothing could ever
/// write it: a menu published in error stayed in the list forever because
/// the only way to make it disappear was to delete a row nothing deletes.
///
/// The unit is read off the row before anything is touched, the same reason
/// the visiting-hours delete now does it — the module grant says which
/// kitchen you work in, not which menus you may switch off.
///
/// `RETURNING` rather than a bare update because the caller needs to know
/// which way it landed. `{ok: true}` on a row that was not there, or on a
/// row whose state the caller cannot see, is how a toggle button ends up
/// showing the opposite of what the database holds.
async fn toggle_menu(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<serde_json::Value>> {
    crate::modules::require(&user, MODULE)?;

    let unit_id: Option<Uuid> = sqlx::query_scalar("SELECT unit_id FROM meal_menus WHERE id = $1")
        .bind(id)
        .fetch_optional(&state.pool)
        .await?;
    let unit_id = ApiError::required(unit_id, "menu")?;
    ApiError::ensure(
        user.can_access_unit_in(MODULE, unit_id),
        ApiError::Forbidden,
        "that menu belongs to a unit outside your assignment",
    )?;

    let is_active: Option<bool> = sqlx::query_scalar(
        "UPDATE meal_menus SET is_active = NOT is_active WHERE id = $1 RETURNING is_active",
    )
    .bind(id)
    .fetch_optional(&state.pool)
    .await?;
    let is_active = ApiError::required(is_active, "menu")?;

    publish(&state, MODULE, "menu.changed", id);
    Ok(Json(
        serde_json::json!({ "id": id, "is_active": is_active }),
    ))
}

// ---------------------------------------------------------------------------
// Orders
// ---------------------------------------------------------------------------

#[derive(Serialize)]
pub struct OrderView {
    pub id: Uuid,
    pub stay_id: Uuid,
    pub patient_id: Uuid,
    pub patient_name: String,
    pub unit_id: Option<Uuid>,
    pub unit_name: Option<String>,
    pub room_label: Option<String>,
    pub bed_label: Option<String>,
    pub order_date: NaiveDate,
    pub meal: String,
    pub option_code: Option<String>,
    pub note: Option<String>,
    pub companion: bool,
    pub status: String,
}

#[derive(Deserialize)]
pub struct OrderQuery {
    pub date: Option<String>,
    pub meal: Option<String>,
    pub unit: Option<Uuid>,
    pub status: Option<String>,
}

async fn list_orders(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<OrderQuery>,
) -> ApiResult<Json<Vec<OrderView>>> {
    crate::modules::require(&user, MODULE)?;
    let scope = user.module_units(MODULE);
    let day = q.date.as_deref().map(|s| parse_date(s)).transpose()?;

    let statuses: Vec<&str> = q
        .status
        .as_deref()
        .map(|s| {
            s.split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_else(|| vec!["pending", "prepared"]);

    let rows = sqlx::query_as::<_, OrderRow>(
        "SELECT o.id, o.stay_id, o.patient_id,
                p.first_name || ' ' || p.last_name AS patient_name,
                o.unit_id, u.name AS unit_name, r.label AS room_label,
                b.label AS bed_label, o.order_date, o.meal,
                o.option_code, o.note, o.companion, o.status
           FROM meal_orders o
           JOIN patients p ON p.id = o.patient_id
           LEFT JOIN units u ON u.id = o.unit_id
           LEFT JOIN stays s ON s.id = o.stay_id
           LEFT JOIN beds b ON b.id = s.bed_id
           LEFT JOIN rooms r ON r.id = b.room_id
          WHERE ($1::date IS NULL OR o.order_date = $1)
            AND ($2::text IS NULL OR o.meal = $2)
            AND ($3::uuid IS NULL OR o.unit_id = $3)
            AND o.status = ANY($4)
            AND ($5::uuid[] IS NULL OR o.unit_id IS NULL OR o.unit_id = ANY($5))
          ORDER BY u.name, r.label, p.last_name
          LIMIT 500",
    )
    .bind(day)
    .bind(q.meal.clone())
    .bind(q.unit)
    .bind(&statuses)
    .bind(scope)
    .fetch_all(&state.pool)
    .await?;

    Ok(Json(rows.into_iter().map(to_order).collect()))
}

fn to_order(r: OrderRow) -> OrderView {
    OrderView {
        id: r.id,
        stay_id: r.stay_id,
        patient_id: r.patient_id,
        patient_name: r.patient_name,
        unit_id: r.unit_id,
        unit_name: r.unit_name,
        room_label: r.room_label,
        bed_label: r.bed_label,
        order_date: r.order_date,
        meal: r.meal,
        option_code: r.option_code,
        note: r.note,
        companion: r.companion,
        status: r.status,
    }
}

#[derive(Deserialize)]
pub struct CreateOrder {
    pub stay_id: Uuid,
    pub date: String,
    pub meal: String,
    /// Accepted on the wire so older clients keep parsing, but deliberately not
    /// read: the menu is resolved server-side in `create_order` (see the note
    /// there), so a caller can no longer pin an order to a menu it never
    /// offered. The field stays so "received and ignored" is explicit, not a
    /// silent serde drop.
    #[allow(dead_code)]
    pub menu_id: Option<Uuid>,
    pub option_code: Option<String>,
    pub note: Option<String>,
    /// Leave unset to derive from the stay's companion record.
    pub companion: Option<bool>,
}

// ---------------------------------------------------------------------------
// Menu resolution — shared by both order paths
// ---------------------------------------------------------------------------

/// What one unit actually serves for one day and one meal.
struct UnitMenu {
    id: Uuid,
    unit_name: String,
    options: Vec<String>,
}

/// The active menu for a unit/day/meal, with the regime codes on it.
///
/// Retired menus are excluded, matching `list_menus`: the screen that shows a
/// ward's menus and the check that guards its orders have to agree on what
/// counts, or a menu goes invisible on one side while still binding on the other.
async fn unit_menu(
    pool: &sqlx::PgPool,
    unit_id: Uuid,
    day: NaiveDate,
    meal: &str,
) -> ApiResult<Option<UnitMenu>> {
    let row: Option<(Uuid, String, serde_json::Value)> = sqlx::query_as(
        "SELECT m.id, u.name, m.options
           FROM meal_menus m
           JOIN units u ON u.id = m.unit_id
          WHERE m.unit_id = $1 AND m.menu_date = $2 AND m.meal = $3 AND m.is_active
          LIMIT 1",
    )
    .bind(unit_id)
    .bind(day)
    .bind(meal)
    .fetch_optional(pool)
    .await?;

    let Some((id, unit_name, options)) = row else {
        return Ok(None);
    };

    let codes: Vec<String> = options
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|o| o.get("code").and_then(|c| c.as_str()).map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();

    Ok(Some(UnitMenu {
        id,
        unit_name,
        options: codes,
    }))
}

/// Resolve which menu an order belongs to, and check the regime against it.
///
/// Both `create_order` and `create_orders_bulk` come through here. The client's
/// choice list is a convenience, not a guarantee: a batch spanning wards shows
/// the union of what each of them offers, and writing that union onto every row
/// would put a regime on a ward that does not serve it. The server resolves
/// against each row's own unit.
///
/// An absent or empty choice is not an error — it means "no explicit regime",
/// and the kitchen serves the menu's standard. That is what the per-row
/// "Pas de menu" chip already promises.
///
/// Returns the menu id to store. `None` means the ward has no menu for this
/// meal, which is legal only when no regime was asked for.
async fn resolve_order_menu(
    pool: &sqlx::PgPool,
    unit_id: Uuid,
    day: NaiveDate,
    meal: &str,
    option_code: Option<&str>,
) -> ApiResult<Option<Uuid>> {
    let menu = unit_menu(pool, unit_id, day, meal).await?;

    let Some(chosen) = option_code.filter(|c| !c.is_empty()) else {
        return Ok(menu.map(|m| m.id));
    };

    let Some(menu) = menu else {
        return Err(ApiError::Blocked(
            "menu_unavailable",
            format!("this unit has no menu for {meal} on {day}, so `{chosen}` cannot be ordered"),
        ));
    };

    if !menu.options.iter().any(|c| c == chosen) {
        let offered = menu.options.join(", ");
        let unit = &menu.unit_name;
        return Err(ApiError::Blocked(
            "menu_option_unavailable",
            format!("`{chosen}` is not on the {meal} menu for {unit}; it serves {offered}"),
        ));
    }

    Ok(Some(menu.id))
}

async fn create_order(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<CreateOrder>,
) -> ApiResult<Json<OrderView>> {
    crate::modules::require(&user, MODULE)?;
    ApiError::ensure(valid_meal(&body.meal), ApiError::BadRequest, "unknown meal")?;
    let day = parse_date(&body.date)?;

    let stay: Option<(
        Uuid,
        Uuid,
        Option<String>,
        Option<String>,
        Option<String>,
        bool,
    )> = sqlx::query_as(
        "SELECT s.patient_id, s.unit_id, b.label, r.label,
                s.companion_relation, s.companion_overnight
           FROM stays s
           LEFT JOIN beds b ON b.id = s.bed_id
           LEFT JOIN rooms r ON r.id = b.room_id
          WHERE s.id = $1",
    )
    .bind(body.stay_id)
    .fetch_optional(&state.pool)
    .await?;
    let (patient_id, unit_id, _bed, _room, companion_relation, companion_overnight) =
        ApiError::required(stay, "stay")?;

    // `stays.unit_id` is NOT NULL, so there is no unassigned case to handle
    // here — every order has a ward to be scoped against.
    ApiError::ensure(
        user.can_access_unit_in(MODULE, unit_id),
        ApiError::Forbidden,
        "that patient is outside your assigned units",
    )?;

    // Derived unless the caller overrides. The companion is whoever the stay
    // says sleeps there — the kitchen must not form its own opinion.
    let companion = body.companion.unwrap_or_else(|| {
        Companion::normalise(companion_relation.as_deref(), None, companion_overnight).present()
    });

    // The menu is resolved server-side, not taken from the request. The client
    // used to send `menu_id` from its own lookup, which meant an order could be
    // pinned to any menu in the hospital and carry a regime that menu never
    // offered. `body.menu_id` is still accepted on the wire so existing callers
    // keep working, but it no longer decides anything.
    let menu_id = resolve_order_menu(
        &state.pool,
        unit_id,
        day,
        &body.meal,
        body.option_code.as_deref(),
    )
    .await?;

    // Re-ordering the same patient/meal is an update, not an error: the ward
    // changes a regime, it does not delete and recreate. That makes the id a
    // moving target, because the conflict path keeps the row that was already
    // there — so the surviving id is read back rather than assumed. Assuming it
    // is what made a second order for the same slot 404 on its own success.
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO meal_orders (id, stay_id, patient_id, unit_id, order_date, meal, menu_id,
                                option_code, note, companion, status)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,'pending')
         ON CONFLICT (stay_id, order_date, meal)
         DO UPDATE SET option_code = EXCLUDED.option_code, note = EXCLUDED.note,
                       companion = EXCLUDED.companion, menu_id = EXCLUDED.menu_id
         RETURNING id",
    )
    .bind(Uuid::now_v7())
    .bind(body.stay_id)
    .bind(patient_id)
    .bind(unit_id)
    .bind(day)
    .bind(&body.meal)
    .bind(menu_id)
    .bind(body.option_code.clone())
    .bind(body.note.clone())
    .bind(companion)
    .fetch_one(&state.pool)
    .await?;

    publish(&state, MODULE, "order.changed", id);

    let row = sqlx::query_as::<_, OrderRow>(
        "SELECT o.id, o.stay_id, o.patient_id,
                p.first_name || ' ' || p.last_name AS patient_name,
                o.unit_id, u.name AS unit_name, r.label AS room_label,
                b.label AS bed_label, o.order_date, o.meal,
                o.option_code, o.note, o.companion, o.status
           FROM meal_orders o
           JOIN patients p ON p.id = o.patient_id
           LEFT JOIN units u ON u.id = o.unit_id
           LEFT JOIN stays s ON s.id = o.stay_id
           LEFT JOIN beds b ON b.id = s.bed_id
           LEFT JOIN rooms r ON r.id = b.room_id
          WHERE o.id = $1",
    )
    .bind(id)
    .fetch_one(&state.pool)
    .await?;

    Ok(Json(to_order(row)))
}

#[derive(Deserialize)]
pub struct BulkOrder {
    pub stay_ids: Vec<Uuid>,
    pub date: String,
    pub meal: String,
    /// "set" (default) places or updates the option for each stay;
    /// "cancel" cancels the matching orders.
    #[serde(default)]
    pub action: Option<String>,
    pub option_code: Option<String>,
}

/// Place, update or cancel the same option for many patients at once.
///
/// The ward does not want to click "place" forty times before lunch. The
/// same upsert as the single order runs per stay, so a patient who already
/// had an order gets it updated rather than duplicated — the unique key on
/// (stay, date, meal) holds the line exactly as it does for a single order.
///
/// Stays outside the caller's units are skipped rather than failing the whole
/// batch: a coordinator who selected the visible roster should not lose the
/// entire action because one row drifted out of scope. The count that comes
/// back is honest about what landed.
///
/// A stay whose own ward does not offer the chosen regime is *rejected*, not
/// skipped. Those are different failures, and folding one into the other would
/// hide a missing menu behind an access rule. The reasons come back de-duplicated
/// so the screen can name the ward and the regime rather than a bare count.
async fn create_orders_bulk(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<BulkOrder>,
) -> ApiResult<Json<serde_json::Value>> {
    crate::modules::require(&user, MODULE)?;
    ApiError::ensure(valid_meal(&body.meal), ApiError::BadRequest, "unknown meal")?;
    ApiError::ensure(
        !body.stay_ids.is_empty(),
        ApiError::BadRequest,
        "no patients selected",
    )?;
    ApiError::ensure(
        body.stay_ids.len() <= 500,
        ApiError::BadRequest,
        "too many patients at once (max 500)",
    )?;
    let day = parse_date(&body.date)?;
    let action = body.action.as_deref().unwrap_or("set");
    ApiError::ensure(
        matches!(action, "set" | "cancel"),
        ApiError::BadRequest,
        "bulk action is set or cancel",
    )?;

    let mut done = 0i64;
    let mut skipped = 0i64;
    let mut rejected: Vec<String> = Vec::new();
    for stay_id in &body.stay_ids {
        let stay: Option<(Uuid, Uuid, Option<String>, bool)> = sqlx::query_as(
            "SELECT s.patient_id, s.unit_id, s.companion_relation, s.companion_overnight
               FROM stays s WHERE s.id = $1",
        )
        .bind(stay_id)
        .fetch_optional(&state.pool)
        .await?;
        let Some((patient_id, unit_id, companion_relation, companion_overnight)) = stay else {
            skipped += 1;
            continue;
        };
        if !user.can_access_unit_in(MODULE, unit_id) {
            skipped += 1;
            continue;
        }

        if action == "cancel" {
            let res = sqlx::query(
                "UPDATE meal_orders SET status = 'cancelled'
                 WHERE stay_id = $1 AND order_date = $2 AND meal = $3 AND status <> 'cancelled'",
            )
            .bind(stay_id)
            .bind(day)
            .bind(&body.meal)
            .execute(&state.pool)
            .await?;
            if res.rows_affected() > 0 {
                done += 1;
            }
            continue;
        }

        // Same derived-companion rule as the single order: the kitchen must
        // not form its own opinion about who is sleeping in the room.
        let companion =
            Companion::normalise(companion_relation.as_deref(), None, companion_overnight)
                .present();

        // The menu is resolved per stay, against that stay's own unit — not
        // against the union of regimes the bulk box offered. A batch spanning
        // wards shows what any of them can serve; only what this ward serves
        // may be written here. A stay whose ward does not carry the regime is
        // rejected and named, rather than written with something the kitchen
        // will not recognise.
        let menu_id = match resolve_order_menu(
            &state.pool,
            unit_id,
            day,
            &body.meal,
            body.option_code.as_deref(),
        )
        .await
        {
            Ok(id) => id,
            Err(ApiError::Blocked(_, reason)) => {
                // One line per distinct reason: fifty stays in the same ward
                // refusing the same regime is one fact, not fifty.
                if !rejected.contains(&reason) {
                    rejected.push(reason);
                }
                continue;
            }
            Err(other) => return Err(other),
        };
        let id: Uuid = sqlx::query_scalar(
            "INSERT INTO meal_orders (id, stay_id, patient_id, unit_id, order_date, meal, menu_id,
                                    option_code, note, companion, status)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,NULL,$9,'pending')
             ON CONFLICT (stay_id, order_date, meal)
             DO UPDATE SET option_code = EXCLUDED.option_code,
                          companion = EXCLUDED.companion, menu_id = EXCLUDED.menu_id
             RETURNING id",
        )
        .bind(Uuid::now_v7())
        .bind(stay_id)
        .bind(patient_id)
        .bind(unit_id)
        .bind(day)
        .bind(&body.meal)
        .bind(menu_id)
        .bind(body.option_code.clone())
        .bind(companion)
        .fetch_one(&state.pool)
        .await?;
        publish(&state, MODULE, "order.changed", id);
        done += 1;
    }

    Ok(Json(serde_json::json!({
        "done": done,
        "skipped": skipped,
        "rejected": rejected.len() as i64,
        "rejected_reasons": rejected,
    })))
}

#[derive(Deserialize)]
pub struct StatusBody {
    pub status: String,
}

async fn order_status(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(body): Json<StatusBody>,
) -> ApiResult<Json<serde_json::Value>> {
    crate::modules::require(&user, MODULE)?;
    ApiError::ensure(
        matches!(
            body.status.as_str(),
            "pending" | "prepared" | "delivered" | "cancelled"
        ),
        ApiError::BadRequest,
        "unknown order status",
    )?;

    sqlx::query("UPDATE meal_orders SET status = $1 WHERE id = $2")
        .bind(&body.status)
        .bind(id)
        .execute(&state.pool)
        .await?;

    publish(&state, MODULE, "order.updated", id);
    Ok(Json(
        serde_json::json!({ "ok": true, "status": body.status }),
    ))
}

/// The kitchen's own view: what to cook, per unit, per option.
///
/// Aggregated server-side because a kitchen counting trays off a list of rows
/// is a kitchen that miscounts at 11:40.
async fn kitchen(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<OrderQuery>,
) -> ApiResult<Json<Vec<KitchenUnit>>> {
    crate::modules::require(&user, MODULE)?;
    let scope = user.module_units(MODULE);
    let day = q.date.as_deref().map(|s| parse_date(s)).transpose()?;

    // Everything on this screen is counted in *trays*, not in orders. A
    // companion is a second person sitting down, so an order carrying the
    // companion flag is two trays; counting rows here would leave the kitchen
    // short by exactly the number of parents who stayed overnight.
    //
    // The option is coalesced to 'standard' inside the GROUP BY, not after
    // it. A NULL option and an explicit 'standard' are the same tray for the
    // kitchen, but Postgres groups NULL into its own bucket, so coalescing
    // after the fact produced two `standard` lines with the count split
    // between them. Coalescing before grouping merges them.
    let rows: Vec<(Option<Uuid>, String, String, String, i64, i64)> = sqlx::query_as(
        "SELECT o.unit_id, u.name, o.meal, coalesce(o.option_code, 'standard') AS option_code,
                count(*) FILTER (WHERE o.status = 'pending')
                  + count(*) FILTER (WHERE o.status = 'pending' AND o.companion) AS pending,
                count(*) FILTER (WHERE o.status = 'prepared')
                  + count(*) FILTER (WHERE o.status = 'prepared' AND o.companion) AS prepared
           FROM meal_orders o
           LEFT JOIN units u ON u.id = o.unit_id
          WHERE ($1::date IS NULL OR o.order_date = $1)
            AND ($2::text IS NULL OR o.meal = $2)
            AND ($3::uuid[] IS NULL OR o.unit_id IS NULL OR o.unit_id = ANY($3))
            AND o.status <> 'cancelled'
          GROUP BY o.unit_id, u.name, o.meal, coalesce(o.option_code, 'standard')
          ORDER BY u.name, o.meal",
    )
    .bind(day)
    .bind(q.meal.clone())
    .bind(scope)
    .fetch_all(&state.pool)
    .await?;

    let mut units: Vec<KitchenUnit> = Vec::new();
    for (unit_id, name, meal, option, pending, prepared) in rows {
        let entry = match units
            .iter_mut()
            .find(|e| e.unit_id == unit_id && e.meal == meal)
        {
            Some(e) => e,
            None => {
                units.push(KitchenUnit {
                    unit_id,
                    name: name.clone(),
                    meal: meal.clone(),
                    trays: 0,
                    pending: 0,
                    prepared: 0,
                    options: Vec::new(),
                });
                units.last_mut().unwrap()
            }
        };
        entry.pending += pending;
        entry.prepared += prepared;
        // The companion tray counts toward the total: it is a tray.
        entry.trays += pending + prepared;
        entry.options.push(OptionCount {
            code: option,
            count: pending + prepared,
        });
    }

    Ok(Json(units))
}

#[derive(Serialize)]
pub struct OptionCount {
    pub code: String,
    pub count: i64,
}

#[derive(Serialize)]
pub struct KitchenUnit {
    pub unit_id: Option<Uuid>,
    pub name: String,
    pub meal: String,
    pub trays: i64,
    pub pending: i64,
    pub prepared: i64,
    pub options: Vec<OptionCount>,
}

#[derive(sqlx::FromRow)]
struct OrderRow {
    id: Uuid,
    stay_id: Uuid,
    patient_id: Uuid,
    patient_name: String,
    unit_id: Option<Uuid>,
    unit_name: Option<String>,
    room_label: Option<String>,
    bed_label: Option<String>,
    order_date: NaiveDate,
    meal: String,
    option_code: Option<String>,
    note: Option<String>,
    companion: bool,
    status: String,
}

/// Kept so the timestamp import stays honest across build configurations.
#[allow(dead_code)]
fn unused(_: DateTime<Utc>) {}
