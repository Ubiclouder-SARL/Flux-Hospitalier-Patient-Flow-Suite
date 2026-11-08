//! The hospital's own shape: hôpital → bâtiment → pôle → unité, plus the
//! specialty list the units hang their identity on.
//!
//! Until now this lived only in the seed. That holds right up to the morning a
//! ward gets renamed, or a fifth building opens, and the only way to say so
//! is to edit Rust and rebuild the binary already running on the ward server
//! — which is the one thing the single-exe design promised would not happen.
//!
//! Two rules hold this together.
//!
//! **Names are free, codes are not.** A `name` is a label; it changes when
//! whoever is in charge changes their mind. A `code` is an identifier: it is
//! baked into room labels, into the `allowed_band_codes` arrays, and into
//! what the desk has memorised. So a code is chosen when the row is created
//! and never changes after that.
//!
//! **Nothing is deleted out from under something else.** Every node reports
//! what hangs off it — children, beds, live stays, the units that name a
//! specialty — and the delete is refused while any of those is non-zero. The
//! schema would happily have cascaded a building's whole subtree away; a
//! ward's beds are not something a stray click should be able to take.

use std::collections::HashMap;

use axum::extract::{Path, State};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use pm_core::rules::Role;

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/structure", get(get_tree))
        .route("/structure/hospital/{id}", put(update_hospital))
        .route("/structure/buildings", post(create_building))
        .route(
            "/structure/buildings/{id}",
            put(update_building).delete(delete_building),
        )
        .route("/structure/poles", post(create_pole))
        .route("/structure/poles/{id}", put(update_pole).delete(delete_pole))
        .route("/structure/units", post(create_unit))
        .route("/structure/units/{id}", put(update_unit).delete(delete_unit))
        .route("/structure/specialties", post(create_specialty))
        .route(
            "/structure/specialties/{id}",
            put(update_specialty).delete(delete_specialty),
        )
}

// ---------------------------------------------------------------------------
// The tree
// ---------------------------------------------------------------------------

/// What hangs off a node. The categories are returned rather than a single
/// "in use" flag so the UI can say *what* is in use in the viewer's own
/// language, instead of reading a sentence written by the server.
#[derive(Serialize, Default)]
pub struct NodeCounts {
    /// Direct children: poles under a building, units under a pole.
    pub children: i64,
    /// Beds reachable below this node.
    pub beds: i64,
    /// Planned or active stays attached to it.
    pub stays: i64,
    /// Units naming this specialty, as primary or as an allowed overflow.
    pub unit_links: i64,
}

impl NodeCounts {
    fn blocking(&self) -> bool {
        self.children + self.beds + self.stays + self.unit_links > 0
    }
}

#[derive(Serialize)]
pub struct StructureNode {
    pub id: Uuid,
    pub code: String,
    pub name: String,
    pub sort_order: i32,
    /// Only units and specialties have one; buildings and poles are removed
    /// outright, so this is always true for them.
    pub is_active: bool,
    pub counts: NodeCounts,
    /// False while anything hangs off the node. The UI disables the button on
    /// this; the server enforces it again on the way through.
    pub deletable: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<Uuid>,
    /// Unit-only: the placement identity the compatibility engine reads.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub primary_specialty_id: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allowed_overflow_specialty_ids: Option<Vec<Uuid>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allowed_band_codes: Option<Vec<String>>,
    /// Specialty-only: the translated names.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub labels: Option<HashMap<String, String>>,
    #[serde(default)]
    pub children_nodes: Vec<StructureNode>,
}

#[derive(Serialize)]
pub struct StructureTree {
    pub hospital: StructureNode,
    pub specialties: Vec<StructureNode>,
}

async fn get_tree(State(state): State<AppState>, user: AuthUser) -> ApiResult<Json<StructureTree>> {
    user.require(Role::Admin)?;

    let hospital = load_hospital(&state).await?;

    let buildings: Vec<(Uuid, String, String, i32)> = sqlx::query_as(
        "SELECT id, code, name, sort_order FROM buildings WHERE hospital_id = $1
          ORDER BY sort_order, name",
    )
    .bind(hospital.0)
    .fetch_all(&state.pool)
    .await?;

    let poles: Vec<(Uuid, Uuid, String, String, Option<String>, i32)> = sqlx::query_as(
        "SELECT p.id, p.building_id, p.code, p.name, p.color, p.sort_order FROM poles p
          JOIN buildings b ON b.id = p.building_id
         WHERE b.hospital_id = $1 ORDER BY p.sort_order, p.name",
    )
    .bind(hospital.0)
    .fetch_all(&state.pool)
    .await?;

    // One pass over the units carrying everything the editor needs, plus the
    // three counts that decide whether the row can be removed. Correlated
    // subqueries rather than joins: the unit count in a hospital is tens, and
    // a join across rooms, beds and stays would multiply rows we would then
    // have to deduplicate by hand.
    let units: Vec<UnitRow> = sqlx::query_as(
        "SELECT u.id, u.pole_id, u.code, u.name, u.is_active, u.sort_order,
                u.primary_specialty_id, u.allowed_overflow_specialty_ids, u.allowed_band_codes,
                (SELECT count(*) FROM rooms r WHERE r.unit_id = u.id) AS rooms,
                (SELECT count(*) FROM beds d JOIN rooms r ON r.id = d.room_id
                  WHERE r.unit_id = u.id) AS beds,
                (SELECT count(*) FROM stays s
                  WHERE s.unit_id = u.id AND s.status IN ('planned','active')) AS stays
           FROM units u ORDER BY u.sort_order, u.name",
    )
    .fetch_all(&state.pool)
    .await?;

    let specialties: Vec<(Uuid, String, String, i32, bool)> = sqlx::query_as(
        "SELECT id, code, color, sort_order, is_active FROM specialties
          ORDER BY sort_order, code",
    )
    .fetch_all(&state.pool)
    .await?;

    let translations: Vec<(Uuid, String, String)> = sqlx::query_as(
        "SELECT specialty_id, locale, name FROM specialty_translations",
    )
    .fetch_all(&state.pool)
    .await?;

    // Specialty usage: a specialty is claimed by a unit either as its primary
    // or inside the overflow array, and both count. A specialty that is only
    // in the overflow list is still load-bearing — removing it would silently
    // widen what those wards can accept.
    let mut specialty_links: HashMap<Uuid, i64> = HashMap::new();
    for u in &units {
        if let Some(p) = u.primary_specialty_id {
            *specialty_links.entry(p).or_default() += 1;
        }
        for o in &u.allowed_overflow {
            *specialty_links.entry(*o).or_default() += 1;
        }
    }
    let specialty_stays: Vec<(Uuid, i64)> = sqlx::query_as(
        "SELECT specialty_id, count(*) FROM stays
          WHERE specialty_id IS NOT NULL AND status IN ('planned','active')
          GROUP BY specialty_id",
    )
    .fetch_all(&state.pool)
    .await?;
    let specialty_patients: Vec<(Uuid, i64)> = sqlx::query_as(
        "SELECT specialty_id, count(*) FROM patients
          WHERE specialty_id IS NOT NULL AND is_active GROUP BY specialty_id",
    )
    .fetch_all(&state.pool)
    .await?;

    let units_by_pole = group(units.iter().map(|u| (u.pole_id, u)));

    let pole_nodes = poles.iter().map(|(id, building_id, code, name, color, sort)| {
        let mine = units_by_pole.get(id).cloned().unwrap_or_default();
        let mut counts = NodeCounts {
            children: mine.len() as i64,
            ..Default::default()
        };
        for u in &mine {
            counts.beds += u.beds;
            counts.stays += u.stays;
        }
        let deletable = !counts.blocking();
        StructureNode {
            id: *id,
            code: code.clone(),
            name: name.clone(),
            sort_order: *sort,
            is_active: true,
            counts,
            deletable,
            color: color.clone(),
            parent_id: Some(*building_id),
            primary_specialty_id: None,
            allowed_overflow_specialty_ids: None,
            allowed_band_codes: None,
            labels: None,
            children_nodes: mine.into_iter().map(unit_node).collect(),
        }
    });

    let mut poles_by_building: HashMap<Uuid, Vec<StructureNode>> = HashMap::new();
    for (node, pole) in pole_nodes.zip(poles.iter()) {
        poles_by_building.entry(pole.1).or_default().push(node);
    }

    // The hospital's own bed and stay totals are rolled up from the units, so
    // the top of the tree reports the same numbers the leaves add to.
    let mut hospital_counts = NodeCounts {
        children: buildings.len() as i64,
        ..Default::default()
    };
    for u in &units {
        hospital_counts.beds += u.beds;
        hospital_counts.stays += u.stays;
    }

    let building_nodes = buildings
        .into_iter()
        .map(|(id, code, name, sort)| {
            let kids = poles_by_building.remove(&id).unwrap_or_default();
            let mut counts = NodeCounts {
                children: kids.len() as i64,
                ..Default::default()
            };
            for k in &kids {
                counts.beds += k.counts.beds;
                counts.stays += k.counts.stays;
            }
            StructureNode {
                id,
                code,
                name,
                sort_order: sort,
                is_active: true,
                deletable: !counts.blocking(),
                counts,
                color: None,
                parent_id: Some(hospital.0),
                primary_specialty_id: None,
                allowed_overflow_specialty_ids: None,
                allowed_band_codes: None,
                labels: None,
                children_nodes: kids,
            }
        })
        .collect::<Vec<_>>();

    let specialty_nodes = specialties
        .into_iter()
        .map(|(id, code, color, sort, active)| {
            let mut labels: HashMap<String, String> = HashMap::new();
            for (_sid, locale, name) in translations.iter().filter(|t| t.0 == id) {
                labels.insert(locale.clone(), name.clone());
            }
            // A patient carrying the specialty is not a reason the row cannot
            // go — the column nulls out and nobody loses a bed — but it is a
            // reason to pause, so it is counted alongside the rest.
            let counts = NodeCounts {
                children: specialty_patients
                    .iter()
                    .filter(|s| s.0 == id)
                    .map(|s| s.1)
                    .sum(),
                unit_links: specialty_links.get(&id).copied().unwrap_or(0),
                stays: specialty_stays
                    .iter()
                    .filter(|s| s.0 == id)
                    .map(|s| s.1)
                    .sum(),
                ..Default::default()
            };
            StructureNode {
                id,
                code,
                name: labels
                    .get("fr")
                    .cloned()
                    .or_else(|| labels.get("en").cloned())
                    .unwrap_or_default(),
                sort_order: sort,
                is_active: active,
                deletable: !counts.blocking(),
                counts,
                color: Some(color),
                parent_id: None,
                primary_specialty_id: None,
                allowed_overflow_specialty_ids: None,
                allowed_band_codes: None,
                labels: Some(labels),
                children_nodes: Vec::new(),
            }
        })
        .collect();

    let mut hospital_children = building_nodes;
    // Poles whose building was somehow orphaned still belong in the tree;
    // dropping them would hide rows the admin cannot otherwise reach.
    for (_bid, orphans) in poles_by_building {
        hospital_children.extend(orphans);
    }

    Ok(Json(StructureTree {
        hospital: StructureNode {
            id: hospital.0,
            code: hospital.1,
            name: hospital.2,
            sort_order: 0,
            is_active: true,
            counts: hospital_counts,
            deletable: false,
            color: None,
            parent_id: None,
            primary_specialty_id: None,
            allowed_overflow_specialty_ids: None,
            allowed_band_codes: None,
            labels: None,
            children_nodes: hospital_children,
        },
        specialties: specialty_nodes,
    }))
}

#[derive(sqlx::FromRow)]
struct UnitRow {
    id: Uuid,
    pole_id: Uuid,
    code: String,
    name: String,
    is_active: bool,
    sort_order: i32,
    primary_specialty_id: Option<Uuid>,
    #[sqlx(rename = "allowed_overflow_specialty_ids")]
    allowed_overflow: Vec<Uuid>,
    #[sqlx(rename = "allowed_band_codes")]
    allowed_bands: Option<Vec<String>>,
    rooms: i64,
    beds: i64,
    stays: i64,
}

fn unit_node(u: &UnitRow) -> StructureNode {
    let counts = NodeCounts {
        children: u.rooms,
        beds: u.beds,
        stays: u.stays,
        unit_links: 0,
    };
    StructureNode {
        id: u.id,
        code: u.code.clone(),
        name: u.name.clone(),
        sort_order: u.sort_order,
        is_active: u.is_active,
        deletable: !counts.blocking(),
        counts,
        color: None,
        parent_id: Some(u.pole_id),
        primary_specialty_id: u.primary_specialty_id,
        allowed_overflow_specialty_ids: Some(u.allowed_overflow.clone()),
        allowed_band_codes: u.allowed_bands.clone(),
        labels: None,
        children_nodes: Vec::new(),
    }
}

fn group<'a>(it: impl Iterator<Item = (Uuid, &'a UnitRow)>) -> HashMap<Uuid, Vec<&'a UnitRow>> {
    let mut m: HashMap<Uuid, Vec<&UnitRow>> = HashMap::new();
    for (k, v) in it {
        m.entry(k).or_default().push(v);
    }
    m
}

async fn load_hospital(state: &AppState) -> ApiResult<(Uuid, String, String, String)> {
    let h: Option<(Uuid, String, String, String)> =
        sqlx::query_as("SELECT id, code, name, timezone FROM hospitals ORDER BY id LIMIT 1")
            .fetch_optional(&state.pool)
            .await?;
    ApiError::required(h, "hospital")
}

// ---------------------------------------------------------------------------
// Writes
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct HospitalInput {
    pub name: String,
    pub timezone: String,
}

async fn update_hospital(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(body): Json<HospitalInput>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(Role::Admin)?;
    let name = clean(&body.name, "a hospital needs a name")?;
    // The timezone is the one setting here that changes what every other
    // screen means. A typo would not be cosmetic: it would move every
    // visiting window, every booking and every discharge hour by whatever
    // offset the wrong zone carries, and the operator would have no way to
    // see it. So it is parsed, not pattern-matched.
    let tz: chrono_tz::Tz = body
        .timezone
        .trim()
        .parse()
        .map_err(|_| ApiError::BadRequest(format!("`{}` is not a timezone I know", body.timezone)))?;

    sqlx::query("UPDATE hospitals SET name = $2, timezone = $3 WHERE id = $1")
        .bind(id)
        .bind(&name)
        .bind(tz.name())
        .execute(&state.pool)
        .await?;

    crate::audit::record(
        &state.pool,
        Some(&user),
        "hospital.updated",
        "hospital",
        Some(id),
        serde_json::json!({ "name": name, "timezone": tz.name() }),
    )
    .await;
    Ok(Json(serde_json::json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct NodeInput {
    /// Only read on create. After that the code is fixed.
    pub code: Option<String>,
    pub name: String,
    pub parent_id: Option<Uuid>,
    pub color: Option<String>,
    pub sort_order: Option<i32>,
    pub is_active: Option<bool>,
    pub primary_specialty_id: Option<Uuid>,
    pub allowed_overflow_specialty_ids: Option<Vec<Uuid>>,
    pub allowed_band_codes: Option<Vec<String>>,
    /// Specialty only: locale → name.
    pub labels: Option<HashMap<String, String>>,
}

fn clean(raw: &str, why: &str) -> Result<String, ApiError> {
    let t = raw.trim();
    ApiError::ensure(!t.is_empty(), ApiError::BadRequest, why)?;
    Ok(t.to_string())
}

/// The code is chosen once and then fixed. Everything downstream — room
/// labels, the band arrays, the way a ward refers to itself at the desk —
/// is written against it, so changing it later leaves the new code and the
/// old labels both true at once.
fn require_code(raw: &Option<String>) -> Result<String, ApiError> {
    let c = raw
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_uppercase());
    ApiError::ensure(
        c.is_some(),
        ApiError::BadRequest,
        "a code is required, and cannot be left blank",
    )?;
    Ok(c.unwrap())
}

/// Every write answers `{ ok, id }` and nothing more. The tree is small and
/// the caller is about to redraw all of it anyway; returning a half-populated
/// node would just give the UI a second, worse copy of the truth to get wrong.
async fn create_building(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<NodeInput>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(Role::Admin)?;
    let hospital = load_hospital(&state).await?;
    let code = require_code(&body.code)?;
    let name = clean(&body.name, "a building needs a name")?;
    let id = Uuid::now_v7();

    sqlx::query(
        "INSERT INTO buildings (id, hospital_id, code, name, sort_order)
         VALUES ($1,$2,$3,$4,$5)",
    )
    .bind(id)
    .bind(hospital.0)
    .bind(&code)
    .bind(&name)
    .bind(body.sort_order.unwrap_or(0))
    .execute(&state.pool)
    .await
    .map_err(unique_as_conflict("a building with that code already exists"))?;

    audit(&state, &user, "building.created", "building", id, &body).await;
    Ok(Json(serde_json::json!({ "ok": true, "id": id })))
}

async fn update_building(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(body): Json<NodeInput>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(Role::Admin)?;
    let name = clean(&body.name, "a building needs a name")?;
    let res = sqlx::query("UPDATE buildings SET name = $2, sort_order = $3 WHERE id = $1")
        .bind(id)
        .bind(&name)
        .bind(body.sort_order.unwrap_or(0))
        .execute(&state.pool)
        .await?;
    ApiError::ensure(
        res.rows_affected() > 0,
        ApiError::NotFound,
        "that building was not found",
    )?;
    audit(&state, &user, "building.updated", "building", id, &body).await;
    Ok(Json(serde_json::json!({ "ok": true, "id": id })))
}

async fn delete_building(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(Role::Admin)?;
    let kids: i64 = sqlx::query_scalar("SELECT count(*) FROM poles WHERE building_id = $1")
        .bind(id)
        .fetch_one(&state.pool)
        .await?;
    ApiError::ensure(
        kids == 0,
        ApiError::Conflict,
        format!("{kids} pôles still hang off that building"),
    )?;
    let res = sqlx::query("DELETE FROM buildings WHERE id = $1")
        .bind(id)
        .execute(&state.pool)
        .await?;
    ApiError::ensure(
        res.rows_affected() > 0,
        ApiError::NotFound,
        "that building was not found",
    )?;
    crate::audit::record(
        &state.pool,
        Some(&user),
        "building.deleted",
        "building",
        Some(id),
        serde_json::json!({}),
    )
    .await;
    Ok(Json(serde_json::json!({ "ok": true })))
}

async fn create_pole(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<NodeInput>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(Role::Admin)?;
    let building = ApiError::required(body.parent_id, "the building it belongs to")?;
    let code = require_code(&body.code)?;
    let name = clean(&body.name, "a pôle needs a name")?;
    let id = Uuid::now_v7();

    sqlx::query(
        "INSERT INTO poles (id, building_id, code, name, color, sort_order)
         VALUES ($1,$2,$3,$4,$5,$6)",
    )
    .bind(id)
    .bind(building)
    .bind(&code)
    .bind(&name)
    .bind(body.color.clone())
    .bind(body.sort_order.unwrap_or(0))
    .execute(&state.pool)
    .await
    .map_err(unique_as_conflict("a pôle with that code already exists in that building"))?;

    audit(&state, &user, "pole.created", "pole", id, &body).await;
    Ok(Json(serde_json::json!({ "ok": true, "id": id })))
}

async fn update_pole(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(body): Json<NodeInput>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(Role::Admin)?;
    let name = clean(&body.name, "a pôle needs a name")?;
    // Two static statements rather than one built up a clause at a time: a
    // moved pôle and a merely-renamed one are different writes, and spelling
    // both out beats a dynamic string somebody has to audit for injection.
    let res = match body.parent_id {
        Some(building) => {
            sqlx::query(
                "UPDATE poles SET name = $2, color = $3, sort_order = $4, building_id = $5
                  WHERE id = $1",
            )
            .bind(id)
            .bind(&name)
            .bind(body.color.clone())
            .bind(body.sort_order.unwrap_or(0))
            .bind(building)
            .execute(&state.pool)
            .await?
        }
        None => {
            sqlx::query("UPDATE poles SET name = $2, color = $3, sort_order = $4 WHERE id = $1")
                .bind(id)
                .bind(&name)
                .bind(body.color.clone())
                .bind(body.sort_order.unwrap_or(0))
                .execute(&state.pool)
                .await?
        }
    };
    ApiError::ensure(
        res.rows_affected() > 0,
        ApiError::NotFound,
        "that pôle was not found",
    )?;
    audit(&state, &user, "pole.updated", "pole", id, &body).await;
    Ok(Json(serde_json::json!({ "ok": true, "id": id })))
}

async fn delete_pole(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(Role::Admin)?;
    let kids: i64 = sqlx::query_scalar("SELECT count(*) FROM units WHERE pole_id = $1")
        .bind(id)
        .fetch_one(&state.pool)
        .await?;
    ApiError::ensure(
        kids == 0,
        ApiError::Conflict,
        format!("{kids} unités still hang off that pôle"),
    )?;
    let res = sqlx::query("DELETE FROM poles WHERE id = $1")
        .bind(id)
        .execute(&state.pool)
        .await?;
    ApiError::ensure(
        res.rows_affected() > 0,
        ApiError::NotFound,
        "that pôle was not found",
    )?;
    crate::audit::record(
        &state.pool,
        Some(&user),
        "pole.deleted",
        "pole",
        Some(id),
        serde_json::json!({}),
    )
    .await;
    Ok(Json(serde_json::json!({ "ok": true })))
}

async fn create_unit(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<NodeInput>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(Role::Admin)?;
    let pole = ApiError::required(body.parent_id, "the pôle it belongs to")?;
    let code = require_code(&body.code)?;
    let name = clean(&body.name, "an unité needs a name")?;
    let id = Uuid::now_v7();

    sqlx::query(
        "INSERT INTO units (id, pole_id, code, name, primary_specialty_id,
                          allowed_overflow_specialty_ids, allowed_band_codes, is_active, sort_order)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)",
    )
    .bind(id)
    .bind(pole)
    .bind(&code)
    .bind(&name)
    .bind(body.primary_specialty_id)
    .bind(body.allowed_overflow_specialty_ids.clone().unwrap_or_default())
    .bind(body.allowed_band_codes.clone())
    .bind(body.is_active.unwrap_or(true))
    .bind(body.sort_order.unwrap_or(0))
    .execute(&state.pool)
    .await
    .map_err(unique_as_conflict(
        "an unité with that code already exists in that pôle",
    ))?;

    audit(&state, &user, "unit.created", "unit", id, &body).await;
    Ok(Json(serde_json::json!({ "ok": true, "id": id })))
}

async fn update_unit(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(body): Json<NodeInput>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(Role::Admin)?;
    let name = clean(&body.name, "an unité needs a name")?;
    let res = sqlx::query(
        "UPDATE units SET name = $2,
                primary_specialty_id = $3,
                allowed_overflow_specialty_ids = $4,
                allowed_band_codes = $5,
                is_active = $6,
                sort_order = $7
         WHERE id = $1",
    )
    .bind(id)
    .bind(&name)
    .bind(body.primary_specialty_id)
    .bind(body.allowed_overflow_specialty_ids.clone().unwrap_or_default())
    .bind(body.allowed_band_codes.clone())
    .bind(body.is_active.unwrap_or(true))
    .bind(body.sort_order.unwrap_or(0))
    .execute(&state.pool)
    .await?;
    ApiError::ensure(
        res.rows_affected() > 0,
        ApiError::NotFound,
        "that unité was not found",
    )?;
    audit(&state, &user, "unit.updated", "unit", id, &body).await;
    Ok(Json(serde_json::json!({ "ok": true, "id": id })))
}

async fn delete_unit(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(Role::Admin)?;

    // The schema would have cascaded the rooms and their beds away, and left
    // the stays pointing at a unit that no longer exists — `unit_id` is
    // NOT NULL with no cascade, so Postgres would have refused with an error
    // nobody could read. Checked here instead, with the numbers named.
    let rooms: i64 = sqlx::query_scalar("SELECT count(*) FROM rooms WHERE unit_id = $1")
        .bind(id)
        .fetch_one(&state.pool)
        .await?;
    let stays: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM stays WHERE unit_id = $1 AND status IN ('planned','active')",
    )
    .bind(id)
    .fetch_one(&state.pool)
    .await?;
    ApiError::ensure(
        rooms == 0,
        ApiError::Conflict,
        format!("{rooms} chambres sont encore dans cette unité"),
    )?;
    ApiError::ensure(
        stays == 0,
        ApiError::Conflict,
        format!("{stays} séjours en cours ou planifiés sont encore dans cette unité"),
    )?;

    let res = sqlx::query("DELETE FROM units WHERE id = $1")
        .bind(id)
        .execute(&state.pool)
        .await?;
    ApiError::ensure(
        res.rows_affected() > 0,
        ApiError::NotFound,
        "that unité was not found",
    )?;
    crate::audit::record(
        &state.pool,
        Some(&user),
        "unit.deleted",
        "unit",
        Some(id),
        serde_json::json!({}),
    )
    .await;
    Ok(Json(serde_json::json!({ "ok": true })))
}

async fn create_specialty(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<NodeInput>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(Role::Admin)?;
    let code = require_code(&body.code)?;
    let id = Uuid::now_v7();
    let color = body.color.clone().unwrap_or_else(|| "#0f766e".into());

    sqlx::query(
        "INSERT INTO specialties (id, code, color, sort_order, is_active)
         VALUES ($1,$2,$3,$4,$5)",
    )
    .bind(id)
    .bind(&code)
    .bind(&color)
    .bind(body.sort_order.unwrap_or(0))
    .bind(body.is_active.unwrap_or(true))
    .execute(&state.pool)
    .await
    .map_err(unique_as_conflict("a specialty with that code already exists"))?;

    write_labels(&state, id, &body.labels).await?;
    audit(&state, &user, "specialty.created", "specialty", id, &body).await;
    Ok(Json(serde_json::json!({ "ok": true, "id": id })))
}

async fn update_specialty(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(body): Json<NodeInput>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(Role::Admin)?;
    let res = sqlx::query(
        "UPDATE specialties SET color = $2, sort_order = $3, is_active = $4 WHERE id = $1",
    )
    .bind(id)
    .bind(body.color.clone().unwrap_or_else(|| "#0f766e".into()))
    .bind(body.sort_order.unwrap_or(0))
    .bind(body.is_active.unwrap_or(true))
    .execute(&state.pool)
    .await?;
    ApiError::ensure(
        res.rows_affected() > 0,
        ApiError::NotFound,
        "that spécialité was not found",
    )?;
    write_labels(&state, id, &body.labels).await?;
    audit(&state, &user, "specialty.updated", "specialty", id, &body).await;
    Ok(Json(serde_json::json!({ "ok": true, "id": id })))
}

async fn delete_specialty(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(Role::Admin)?;
    let links: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM units
          WHERE primary_specialty_id = $1
             OR $1 = ANY(allowed_overflow_specialty_ids)",
    )
    .bind(id)
    .fetch_one(&state.pool)
    .await?;
    ApiError::ensure(
        links == 0,
        ApiError::Conflict,
        format!("{links} unités nomment cette spécialité, en principale ou en débordement"),
    )?;
    let res = sqlx::query("DELETE FROM specialties WHERE id = $1")
        .bind(id)
        .execute(&state.pool)
        .await?;
    ApiError::ensure(
        res.rows_affected() > 0,
        ApiError::NotFound,
        "that spécialité was not found",
    )?;
    crate::audit::record(
        &state.pool,
        Some(&user),
        "specialty.deleted",
        "specialty",
        Some(id),
        serde_json::json!({}),
    )
    .await;
    Ok(Json(serde_json::json!({ "ok": true })))
}

/// The translated names are replaced whole rather than merged. The editor
/// shows every locale it was given, so a name the admin unticked should
/// actually disappear rather than linger because the save only added.
async fn write_labels(
    state: &AppState,
    id: Uuid,
    labels: &Option<HashMap<String, String>>,
) -> ApiResult<()> {
    let Some(map) = labels else {
        return Ok(());
    };
    sqlx::query("DELETE FROM specialty_translations WHERE specialty_id = $1")
        .bind(id)
        .execute(&state.pool)
        .await?;
    for (locale, name) in map {
        let name = name.trim();
        if name.is_empty() {
            continue;
        }
        sqlx::query(
            "INSERT INTO specialty_translations (specialty_id, locale, name)
             VALUES ($1,$2,$3)
             ON CONFLICT (specialty_id, locale) DO UPDATE SET name = EXCLUDED.name",
        )
        .bind(id)
        .bind(locale.trim().to_lowercase())
        .bind(name)
        .execute(&state.pool)
        .await?;
    }
    Ok(())
}

fn unique_as_conflict(msg: &'static str) -> impl Fn(sqlx::Error) -> ApiError {
    move |e| match &e {
        sqlx::Error::Database(db) if db.message().contains("unique") => ApiError::Conflict(msg.into()),
        other => ApiError::Internal(other.to_string()),
    }
}

async fn audit(
    state: &AppState,
    user: &AuthUser,
    action: &str,
    kind: &str,
    id: Uuid,
    body: &NodeInput,
) {
    crate::audit::record(
        &state.pool,
        Some(user),
        action,
        kind,
        Some(id),
        serde_json::json!({
            "code": body.code,
            "name": body.name,
            "parent": body.parent_id,
            "specialty": body.primary_specialty_id,
        }),
    )
    .await;
}
