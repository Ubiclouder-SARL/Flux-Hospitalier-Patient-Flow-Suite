//! Audit trail.
//!
//! With several people moving beds at once, "who did this and why" is not a nice
//! to have. Every mutation writes a row, including the reason recorded when a
//! warning or a downgrade was acknowledged.

use serde_json::json;
use sqlx::PgPool;
use uuid::Uuid;

use crate::auth::AuthUser;

/// Write one audit entry. Failures are logged but never break the caller's
/// transaction: losing an audit line is bad, losing the placement is worse.
pub async fn record(
    pool: &PgPool,
    actor: Option<&AuthUser>,
    action: &str,
    entity_type: &str,
    entity_id: Option<Uuid>,
    detail: serde_json::Value,
) {
    let id = Uuid::now_v7();
    let result = sqlx::query(
        "INSERT INTO audit_log (id, actor_id, actor_name, action, entity_type, entity_id, detail)
         VALUES ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(id)
    .bind(actor.map(|a| a.id))
    .bind(actor.map(|a| a.display_name.clone()))
    .bind(action)
    .bind(entity_type)
    .bind(entity_id)
    .bind(detail)
    .execute(pool)
    .await;

    if let Err(err) = result {
        tracing::error!(%err, action, entity_type, "failed to write audit entry");
    }
}

/// Convenience for the common "we acknowledged these checks" payload.
pub fn acknowledgement(
    checks: &[pm_core::rules::Check],
    reason: Option<&str>,
) -> serde_json::Value {
    json!({
        "acknowledged": checks.iter().map(|c| json!({
            "code": c.code,
            "severity": format!("{:?}", c.severity).to_lowercase(),
        })).collect::<Vec<_>>(),
        "reason": reason,
    })
}
