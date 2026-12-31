//! Branding and operating policy, global and per-unit.
//!
//! Two layers of storage, one resolver.
//!
//! Branding and the scalar policy knobs live in the `settings` key/value
//! table that has been sitting unused since the initial migration. They are
//! shapeless by nature and change with the hospital's taste, so a table per
//! knob would be a migration every time someone wants a new one.
//!
//! The compatibility overrides are **not** here. A unit softening a rule the
//! hospital put in place is a decision with an author and a reason, and it
//! lives in `unit_compatibility` where that survives, rather than as a
//! dotted path inside a JSON document nobody will think to look in.
//!
//! Resolution is always the same shape:
//!
//! ```text
//! effective(unit, key) = unit_override[key] ?? global[key] ?? built_in_default
//! ```
//!
//! A unit row stores only what differs from global. No row means "same as
//! global", which keeps the diff legible: three rows on Gériatrie reads as
//! three deliberate departures rather than as silence.

use axum::extract::{ConnectInfo, Path, State};
use axum::routing::{get, put};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use std::net::SocketAddr;
use uuid::Uuid;

use pm_core::profiles::Verdict;

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

pub const BRANDING_KEY: &str = "branding";

pub fn public_routes() -> Router<AppState> {
    Router::new()
        .route("/branding", get(get_branding_public))
        .route("/demo-accounts", get(get_demo_accounts_public))
}

pub fn admin_routes() -> Router<AppState> {
    Router::new()
        .route("/settings/branding", get(get_branding).put(put_branding))
        .route("/policy", get(get_policy))
        .route("/policy/global", put(put_global_policy))
        .route(
            "/policy/unit/{unit_id}",
            put(put_unit_policy).delete(reset_unit_policy),
        )
}

// ---------------------------------------------------------------------------
// Branding
// ---------------------------------------------------------------------------

/// What the hospital wants the app to look like.
///
/// Colours are CSS custom-property names, because the stylesheet is already
/// entirely token-based. Applying a saved theme is `setProperty` on the root
/// element, which means the wall displays pick it up for free and there is no
/// second theming path to keep in sync.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Branding {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name_override: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tagline_override: Option<String>,
    /// data: URL of the logo, small enough to ride in the settings row.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logo: Option<String>,
    #[serde(default)]
    pub colors: std::collections::BTreeMap<String, String>,
    /// Bumped on every write so the client can tell a new theme from a cached
    /// one without comparing the whole document.
    #[serde(default)]
    pub version: i64,
}

/// Branding is readable without a session.
///
/// The login screen has to be branded before anyone has a token. This read and
/// [`get_demo_accounts_public`] are the only settings reads that are not
/// admin-gated, and they are deliberately the only two: nothing in either is
/// secret — the hospital's own colours and name, and whether its sign-in page
/// advertises the demo logins.
async fn get_branding_public(State(state): State<AppState>) -> ApiResult<Json<Branding>> {
    Ok(Json(load_branding(&state.pool).await?))
}

/// Whether the sign-in page may still advertise the demo logins.
///
/// The seed flag is the switch, this is the read that honours it. Left
/// advertised after `--no-demo-accounts`, the login screen would keep printing
/// the passwords of accounts that no longer open anything — noise at best, and
/// at worst the habit of typing a shipped password into a box that used to work.
async fn get_demo_accounts_public(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
) -> ApiResult<Json<serde_json::Value>> {
    // Three gates, all required:
    //  - the seed flag says the shipped demo logins are still on;
    //  - this is the main instance, not a hosted demo tenant (a tenant's users
    //    are generated per hospital and never advertised on its login page);
    //  - the caller is on loopback, i.e. the local demo run only.
    // Production answers false unconditionally.
    let enabled = !state.in_production()
        && state.tenant_slug.is_none()
        && peer.ip().is_loopback()
        && crate::seed::demo_accounts_enabled(&state.pool)
            .await
            .map_err(|e| ApiError::Internal(e.to_string()))?;
    Ok(Json(serde_json::json!({ "demo_accounts_enabled": enabled })))
}

async fn get_branding(State(state): State<AppState>, user: AuthUser) -> ApiResult<Json<Branding>> {
    user.require(pm_core::rules::Role::Admin)
        .map_err(|_| ApiError::Forbidden("admin only".into()))?;
    Ok(Json(load_branding(&state.pool).await?))
}

async fn put_branding(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<Branding>,
) -> ApiResult<Json<Branding>> {
    user.require(pm_core::rules::Role::Admin)
        .map_err(|_| ApiError::Forbidden("admin only".into()))?;

    // A logo is a data URL and a person can paste a 40 MB one. The whole
    // branding document rides in a settings row and is fetched on every
    // page load, so an unbounded logo would slow the app for everyone from
    // the reception desk to the wall TVs.
    if let Some(logo) = &body.logo {
        const MAX_LOGO: usize = 512 * 1024;
        ApiError::ensure(
            logo.len() <= MAX_LOGO,
            ApiError::BadRequest,
            "logo must be under 512 KB",
        )?;
        ApiError::ensure(
            logo.starts_with("data:image/"),
            ApiError::BadRequest,
            "logo must be an inline image data URL",
        )?;
    }

    let mut next = body;
    next.version = load_branding(&state.pool).await?.version + 1;

    sqlx::query(
        "INSERT INTO settings (key, value, updated_at) VALUES ($1, $2, now())
         ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value, updated_at = now()",
    )
    .bind(BRANDING_KEY)
    .bind(serde_json::to_value(&next).unwrap_or_default())
    .execute(&state.pool)
    .await?;

    crate::audit::record(
        &state.pool,
        Some(&user),
        "branding.updated",
        "settings",
        None,
        serde_json::json!({
            "version": next.version,
            "colors": next.colors.keys().collect::<Vec<_>>(),
            "has_logo": next.logo.is_some(),
        }),
    )
    .await;

    Ok(Json(next))
}

/// Reads the branding row.
///
/// A missing row is the default theme, which is a real answer. A database
/// error is not, and must not be dressed up as one: defaulting on error made
/// a broken install look like a healthy one with no customisation.
pub async fn load_branding(pool: &sqlx::PgPool) -> ApiResult<Branding> {
    let row: Option<(serde_json::Value,)> =
        sqlx::query_as("SELECT value FROM settings WHERE key = $1")
            .bind(BRANDING_KEY)
            .fetch_optional(pool)
            .await?;
    Ok(row
        .and_then(|(v,)| serde_json::from_value::<Branding>(v).ok())
        .unwrap_or_default())
}

// ---------------------------------------------------------------------------
// Operating policy
// ---------------------------------------------------------------------------

/// The scalar operating knobs.
///
/// Every field is `Option`. `None` means "not set at this layer", which is
/// what makes the two-layer resolver work: a unit that sets nothing inherits,
/// and a unit that sets one thing overrides exactly that one thing.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Policy {
    /// How long a bed is held for housekeeping after a discharge.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cleaning_minutes: Option<i64>,
    /// How late a visitor may arrive past the closing hour and still be waved in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visits_grace_minutes: Option<i64>,
    /// Grace before a loan reads as overdue.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rentals_overdue_grace_days: Option<i64>,
    /// What a pair absent from the compatibility matrix means.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unmapped_verdict: Option<String>,
    /// Whether overflow placements into a non-primary specialty are allowed here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overflow_allowed: Option<bool>,
}

/// One unit's standing: its overrides and what they resolve to.
#[derive(Debug, Clone, Serialize)]
pub struct UnitPolicyView {
    pub unit_id: Uuid,
    pub unit_name: String,
    /// Only what this unit actually changed.
    pub overrides: Policy,
    /// The effective values after layering.
    pub effective: EffectivePolicy,
    /// Compatibility overrides this unit holds, with author and reason.
    pub compat: Vec<CompatOverride>,
    /// Overrides that a hard floor refused to honour.
    pub clamped: Vec<ClampedNote>,
}

#[derive(Debug, Clone, Serialize)]
pub struct EffectivePolicy {
    pub cleaning_minutes: i64,
    pub visits_grace_minutes: i64,
    pub rentals_overdue_grace_days: i64,
    pub unmapped_verdict: String,
    pub overflow_allowed: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct CompatOverride {
    pub existing_tag: String,
    pub incoming_tag: String,
    pub verdict: String,
    pub reason: String,
    pub updated_by: Option<String>,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ClampedNote {
    pub existing_tag: String,
    pub incoming_tag: String,
    pub asked: String,
    pub floor: String,
}

/// Built-in defaults, the last layer under everything.
fn defaults() -> EffectivePolicy {
    EffectivePolicy {
        cleaning_minutes: 90,
        visits_grace_minutes: 15,
        rentals_overdue_grace_days: 0,
        unmapped_verdict: "ok".into(),
        overflow_allowed: true,
    }
}

fn layer(base: EffectivePolicy, over: &Policy) -> EffectivePolicy {
    EffectivePolicy {
        cleaning_minutes: over.cleaning_minutes.unwrap_or(base.cleaning_minutes),
        visits_grace_minutes: over
            .visits_grace_minutes
            .unwrap_or(base.visits_grace_minutes),
        rentals_overdue_grace_days: over
            .rentals_overdue_grace_days
            .unwrap_or(base.rentals_overdue_grace_days),
        unmapped_verdict: over
            .unmapped_verdict
            .clone()
            .unwrap_or(base.unmapped_verdict),
        overflow_allowed: over.overflow_allowed.unwrap_or(base.overflow_allowed),
    }
}

async fn load_policy(pool: &sqlx::PgPool, key: &str) -> ApiResult<Policy> {
    let row: Option<(serde_json::Value,)> =
        sqlx::query_as("SELECT value FROM settings WHERE key = $1")
            .bind(key)
            .fetch_optional(pool)
            .await?;
    Ok(row
        .and_then(|(v,)| serde_json::from_value::<Policy>(v).ok())
        .unwrap_or_default())
}

async fn save_policy(pool: &sqlx::PgPool, key: &str, p: &Policy) -> ApiResult<()> {
    sqlx::query(
        "INSERT INTO settings (key, value, updated_at) VALUES ($1, $2, now())
         ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value, updated_at = now()",
    )
    .bind(key)
    .bind(serde_json::to_value(p).unwrap_or_default())
    .execute(pool)
    .await?;
    Ok(())
}

pub fn unit_policy_key(unit_id: Uuid) -> String {
    format!("policy:unit:{unit_id}")
}

/// The placement policy as flat CSV rows: one per (scope, knob), carrying
/// the **effective** value and which layer it came from.
///
/// This is built in Rust rather than as a SQL dataset because the bottom
/// layer of the policy is [`defaults()`], a Rust function. Rebuilding the
/// same defaults in SQL would put the cleaning time in two places, and the
/// first person to change one of them leaves the export and the screen
/// disagreeing about the rule a ward runs on.
///
/// The stored-override-only version of this export was worse than useless:
/// a hospital that had changed nothing got an empty file back and could not
/// tell that from a broken export, while the screen above it showed five
/// knobs per unit.
pub async fn export_rows(pool: &sqlx::PgPool) -> ApiResult<Vec<Vec<String>>> {
    let defaults = defaults();
    let global = load_policy(pool, "policy:global").await?;

    let units: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT code, name, id::text FROM units WHERE is_active ORDER BY sort_order, code",
    )
    .fetch_all(pool)
    .await?;

    let mut out: Vec<Vec<String>> = Vec::new();

    // The built-in floor, spelled out so a reader can see what a unit
    // inherits instead of having to ask.
    for (knob, value, source) in knob_sources(&defaults, &Policy::default(), &Policy::default()) {
        out.push(vec![
            "default".into(),
            String::new(),
            String::new(),
            knob,
            value,
            source,
        ]);
    }
    for (knob, value, source) in knob_sources(&defaults, &global, &Policy::default()) {
        out.push(vec![
            "global".into(),
            String::new(),
            String::new(),
            knob,
            value,
            source,
        ]);
    }

    for (code, name, id) in &units {
        let unit_id = Uuid::parse_str(id).map_err(|_| {
            ApiError::Internal("a unit id came back malformed from the database".into())
        })?;
        let over = load_policy(pool, &unit_policy_key(unit_id)).await?;
        for (knob, value, source) in knob_sources(&defaults, &global, &over) {
            out.push(vec![
                "unit".into(),
                code.clone(),
                name.clone(),
                knob,
                value,
                source,
            ]);
        }
    }

    Ok(out)
}

/// For every knob: the effective value, and which layer actually set it.
///
/// Walking the layers rather than reading the resolved struct is the whole
/// point. The resolved number alone cannot answer « why is Gériatrie at 120
/// minutes » — and that question is the reason anyone opens this file.
///
/// `defaults` is the built-in floor; `global` and `unit` are the two
/// override layers. Pass a default `Policy` for a layer that is not in
/// play, which is how the `default` and `global` scope rows are produced.
fn knob_sources(
    defaults: &EffectivePolicy,
    global: &Policy,
    unit: &Policy,
) -> Vec<(String, String, String)> {
    let effective =
        serde_json::to_value(layer(layer(defaults.clone(), global), unit)).unwrap_or_default();
    let g = serde_json::to_value(global).unwrap_or_default();
    let u = serde_json::to_value(unit).unwrap_or_default();

    effective
        .as_object()
        .map(|obj| {
            obj.iter()
                .map(|(knob, value)| {
                    // `Policy` skips unset fields when serialised, so a key
                    // being present is exactly the same thing as that layer
                    // having set it.
                    let source = if u.get(knob).is_some() {
                        "unit"
                    } else if g.get(knob).is_some() {
                        "global"
                    } else {
                        "default"
                    };
                    let text = value
                        .as_str()
                        .map(str::to_string)
                        .unwrap_or_else(|| value.to_string());
                    (knob.clone(), text, source.to_string())
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The effective policy for a unit, resolved through both layers.
pub async fn effective_for(pool: &sqlx::PgPool, unit_id: Uuid) -> ApiResult<EffectivePolicy> {
    let global = load_policy(pool, "policy:global").await?;
    let unit = load_policy(pool, &unit_policy_key(unit_id)).await?;
    Ok(layer(layer(defaults(), &global), &unit))
}

#[derive(Debug, Serialize)]
pub struct PolicyView {
    pub defaults: EffectivePolicy,
    pub global: Policy,
    pub global_effective: EffectivePolicy,
    pub units: Vec<UnitPolicyView>,
}

async fn get_policy(State(state): State<AppState>, user: AuthUser) -> ApiResult<Json<PolicyView>> {
    user.require(pm_core::rules::Role::Admin)
        .map_err(|_| ApiError::Forbidden("admin only".into()))?;

    let global = load_policy(&state.pool, "policy:global").await?;
    let global_effective = layer(defaults(), &global);

    let units: Vec<(Uuid, String)> =
        sqlx::query_as("SELECT id, name FROM units WHERE is_active ORDER BY sort_order")
            .fetch_all(&state.pool)
            .await?;

    let mut out = Vec::with_capacity(units.len());
    for (uid, name) in units {
        let over = load_policy(&state.pool, &unit_policy_key(uid)).await?;
        let effective = layer(global_effective.clone(), &over);
        let (compat, clamped) = load_unit_compat(&state.pool, uid).await?;
        out.push(UnitPolicyView {
            unit_id: uid,
            unit_name: name,
            overrides: over,
            effective,
            compat,
            clamped,
        });
    }

    Ok(Json(PolicyView {
        defaults: defaults(),
        global,
        global_effective,
        units: out,
    }))
}

async fn put_global_policy(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<Policy>,
) -> ApiResult<Json<EffectivePolicy>> {
    user.require(pm_core::rules::Role::Admin)
        .map_err(|_| ApiError::Forbidden("admin only".into()))?;
    save_policy(&state.pool, "policy:global", &body).await?;
    let effective = layer(defaults(), &body);

    crate::audit::record(
        &state.pool,
        Some(&user),
        "policy.global.updated",
        "settings",
        None,
        serde_json::to_value(&body).unwrap_or_default(),
    )
    .await;

    Ok(Json(effective))
}

async fn put_unit_policy(
    State(state): State<AppState>,
    user: AuthUser,
    Path(unit_id): Path<Uuid>,
    Json(body): Json<Policy>,
) -> ApiResult<Json<EffectivePolicy>> {
    user.require(pm_core::rules::Role::Admin)
        .map_err(|_| ApiError::Forbidden("admin only".into()))?;
    save_policy(&state.pool, &unit_policy_key(unit_id), &body).await?;

    // Re-read through the same layering the rest of the module uses, rather
    // than re-deriving it here: the effective policy is one function's job.
    let effective = effective_for(&state.pool, unit_id).await?;

    crate::audit::record(
        &state.pool,
        Some(&user),
        "policy.unit.updated",
        "units",
        Some(unit_id),
        serde_json::to_value(&body).unwrap_or_default(),
    )
    .await;

    Ok(Json(effective))
}

async fn reset_unit_policy(
    State(state): State<AppState>,
    user: AuthUser,
    Path(unit_id): Path<Uuid>,
) -> ApiResult<Json<serde_json::Value>> {
    user.require(pm_core::rules::Role::Admin)
        .map_err(|_| ApiError::Forbidden("admin only".into()))?;
    sqlx::query("DELETE FROM settings WHERE key = $1")
        .bind(unit_policy_key(unit_id))
        .execute(&state.pool)
        .await?;

    crate::audit::record(
        &state.pool,
        Some(&user),
        "policy.unit.reset",
        "units",
        Some(unit_id),
        serde_json::json!({}),
    )
    .await;

    Ok(Json(serde_json::json!({ "ok": true })))
}

// ---------------------------------------------------------------------------
// Per-unit compatibility overrides
// ---------------------------------------------------------------------------

/// Read a unit's compatibility overrides and report which ones a hard floor
/// refused.
///
/// The clamping is surfaced rather than swallowed on purpose. If an override
/// silently does nothing, the person who set it believes the ward is running
/// on their rule and it is not. That is the worst of both worlds, and it is
/// exactly how a safety setting becomes fiction.
///
/// A database error propagates rather than reading as "no overrides". An
/// earlier version defaulted on error, and when the table had not been
/// created the admin screen reported eight healthy units with nothing wrong
/// — a broken install wearing the face of a clean one.
pub async fn load_unit_compat(
    pool: &sqlx::PgPool,
    unit_id: Uuid,
) -> ApiResult<(Vec<CompatOverride>, Vec<ClampedNote>)> {
    let rows: Vec<(
        String,
        String,
        String,
        String,
        Option<String>,
        chrono::DateTime<chrono::Utc>,
    )> = sqlx::query_as(
        "SELECT uc.existing_tag, uc.incoming_tag, uc.verdict, uc.reason,
                    u.display_name, uc.updated_at
               FROM unit_compatibility uc
               LEFT JOIN users u ON u.id = uc.updated_by
              WHERE uc.unit_id = $1
              ORDER BY uc.existing_tag, uc.incoming_tag",
    )
    .bind(unit_id)
    .fetch_all(pool)
    .await?;

    let global = crate::loader::Snapshot::global_matrix(pool).await?;

    let mut overrides = Vec::new();
    let mut clamped = Vec::new();
    for (existing, incoming, verdict, reason, who, at) in rows {
        let asked = parse_verdict(&verdict);
        let floor = global.floor_for(&existing, &incoming);
        let effective = asked.max(floor);
        overrides.push(CompatOverride {
            existing_tag: existing.clone(),
            incoming_tag: incoming.clone(),
            verdict: effective.label().to_string(),
            reason,
            updated_by: who,
            updated_at: at.to_rfc3339(),
        });
        if effective != asked {
            clamped.push(ClampedNote {
                existing_tag: existing,
                incoming_tag: incoming,
                asked: verdict,
                floor: floor.label().to_string(),
            });
        }
    }
    Ok((overrides, clamped))
}

fn parse_verdict(s: &str) -> Verdict {
    match s {
        "block" => Verdict::Block,
        "warn" => Verdict::Warn,
        _ => Verdict::Ok,
    }
}
