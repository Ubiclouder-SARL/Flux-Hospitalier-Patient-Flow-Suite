//! Authentication and the request-scoped user.
//!
//! Passwords use Argon2id. Sessions are opaque random tokens; only their SHA-256
//! hash is stored, so a database leak does not hand out working sessions.

use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use uuid::Uuid;

use pm_core::rules::Role;

use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

/// Memory cost in KiB — 19 MiB, the RFC 9106 recommended profile.
const ARGON2_M_KIB: u32 = 19 * 1024;
/// Passes over the memory.
const ARGON2_T: u32 = 2;
/// Parallelism. One, so a login storm at shift change cannot starve the ward
/// terminals sharing this box.
const ARGON2_P: u32 = 1;

/// Hash a password for storage.
///
/// The salt is generated inside argon2 (its `getrandom` feature). Picking our
/// own salt is only another way to get it wrong.
pub fn hash_password(password: &str) -> ApiResult<String> {
    use argon2::PasswordHasher;

    let params = argon2::Params::new(ARGON2_M_KIB, ARGON2_T, ARGON2_P, None)
        .map_err(|e| ApiError::Internal(format!("bad argon2 params: {e}")))?;
    let argon = argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, params);

    let hash = argon
        .hash_password(password.as_bytes())
        .map_err(|e| ApiError::Internal(format!("hashing failed: {e}")))?;

    Ok(hash.to_string())
}

/// Verify a password against a stored PHC string.
///
/// The stored string carries its own algorithm, version, parameters and salt,
/// so raising the cost above does not invalidate existing accounts: old hashes
/// keep verifying and get upgraded whenever that user next changes their password.
pub fn verify_password(password: &str, stored: &str) -> bool {
    use argon2::PasswordVerifier;

    argon2::Argon2::default()
        .verify_password(password.as_bytes(), stored)
        .is_ok()
}

/// Opaque session token, returned to the client once and never stored in clear.
pub fn new_session_token() -> (String, String) {
    let raw = random_hex(32);
    let hash = hash_token(&raw);
    (raw, hash)
}

pub fn hash_token(raw: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(raw.as_bytes());
    hex::encode(hasher.finalize())
}

fn random_hex(len: usize) -> String {
    let mut buf = vec![0u8; len];
    // A session token from a weak source is worse than no session at all, so a
    // failing OS RNG is not a condition worth threading a result through for.
    getrandom::fill(&mut buf).expect("the operating system random source failed");
    hex::encode(buf)
}

/// One row of the module axis: this user holds this role inside this module.
///
/// `role` is free text on purpose. Module roles are not a closed set — a site
/// adding a module must not need a migration, let alone a recompile of the core.
///
/// `unit_scope` narrows the grant the same way it narrows `unit_coordinator`:
/// a housekeeping crew cleans two units, not the whole hospital. Empty means
/// the grant is hospital-wide.
#[derive(Debug, Clone, serde::Serialize)]
pub struct ModuleGrant {
    pub module_id: String,
    pub role: String,
    pub unit_scope: Vec<Uuid>,
}

/// The authenticated caller, injected into handlers.
///
/// Carries both axes of authorisation: `role`, the linear ladder that decides
/// how far a person may push on a bed decision, and `module_access`, the flat
/// set that decides which modules they may open at all.
#[derive(Debug, Clone, serde::Serialize)]
pub struct AuthUser {
    pub id: Uuid,
    pub username: String,
    pub display_name: String,
    pub role: Role,
    pub locale: String,
    /// Units a coordinator may act in. Empty means unrestricted.
    pub unit_scope: Vec<Uuid>,
    /// The non-linear axis. Empty for a person who only has the base ladder.
    pub module_access: Vec<ModuleGrant>,
}

impl AuthUser {
    pub fn role_from_str(s: &str) -> Role {
        match s {
            "admin" => Role::Admin,
            "bed_manager" => Role::BedManager,
            "unit_coordinator" => Role::UnitCoordinator,
            _ => Role::Viewer,
        }
    }

    pub fn role_to_str(role: Role) -> &'static str {
        match role {
            Role::Admin => "admin",
            Role::BedManager => "bed_manager",
            Role::UnitCoordinator => "unit_coordinator",
            Role::Viewer => "viewer",
        }
    }

    pub fn is_admin(&self) -> bool {
        self.role == Role::Admin
    }

    /// Reject anyone below `minimum`.
    pub fn require(&self, minimum: Role) -> ApiResult<()> {
        if self.role >= minimum {
            Ok(())
        } else {
            Err(ApiError::Forbidden(format!(
                "this action requires the {} role",
                Self::role_to_str(minimum)
            )))
        }
    }

    /// Coordinators only touch their own units; managers and admins touch all.
    pub fn can_access_unit(&self, unit_id: uuid::Uuid) -> bool {
        match self.role {
            Role::Admin | Role::BedManager => true,
            Role::UnitCoordinator => self.unit_scope.contains(&unit_id),
            Role::Viewer => false,
        }
    }

    pub fn can_view_unit(&self, unit_id: uuid::Uuid) -> bool {
        match self.role {
            Role::Admin | Role::BedManager => true,
            Role::UnitCoordinator => {
                self.unit_scope.is_empty() || self.unit_scope.contains(&unit_id)
            }
            Role::Viewer => true,
        }
    }

    // --- the module axis -----------------------------------------------------
    //
    // Deliberately dumb: these look things up in the loaded grants and answer.
    // Whether a grant is *required* is the module's business, not the user's,
    // and lives in `crate::modules`.

    pub fn module_grant(&self, module_id: &str) -> Option<&ModuleGrant> {
        self.module_access.iter().find(|g| g.module_id == module_id)
    }

    pub fn has_module(&self, module_id: &str) -> bool {
        self.is_admin() || self.module_grant(module_id).is_some()
    }

    pub fn module_role(&self, module_id: &str) -> Option<String> {
        if self.is_admin() {
            return Some("admin".to_owned());
        }
        self.module_grant(module_id).map(|g| g.role.clone())
    }

    /// Units this grant reaches. `None` means unrestricted — either the grant is
    /// hospital-wide or the caller is an admin.
    pub fn module_units(&self, module_id: &str) -> Option<Vec<Uuid>> {
        if self.is_admin() {
            return None;
        }
        match self.module_grant(module_id) {
            Some(g) if g.unit_scope.is_empty() => None,
            Some(g) => Some(g.unit_scope.clone()),
            None => Some(Vec::new()),
        }
    }

    /// May this user act on `unit_id` inside `module_id`?
    ///
    /// A grant that says nothing about units reaches everywhere in the module;
    /// one that names units reaches only those. This is the same rule that makes
    /// `unit_coordinator` work, reused rather than reinvented.
    ///
    /// No caller yet — it is the gate every Phase-C handler uses — so the lint
    /// is quiet here and the behaviour is pinned by the tests at the bottom.
    #[allow(dead_code)]
    pub fn can_access_unit_in(&self, module_id: &str, unit_id: uuid::Uuid) -> bool {
        match self.module_units(module_id) {
            None => true,
            Some(units) => units.contains(&unit_id),
        }
    }

    /// Load the module axis for a user. Admins need no rows: the registry
    /// treats them as holding everything.
    pub async fn load_module_access(pool: &PgPool, user_id: Uuid) -> ApiResult<Vec<ModuleGrant>> {
        let rows: Vec<(String, String, Vec<Uuid>)> = sqlx::query_as(
            "SELECT module_id, role, unit_scope
               FROM user_module_access
              WHERE user_id = $1
              ORDER BY module_id",
        )
        .bind(user_id)
        .fetch_all(pool)
        .await?;

        Ok(rows
            .into_iter()
            .map(|(module_id, role, unit_scope)| ModuleGrant {
                module_id,
                role,
                unit_scope,
            })
            .collect())
    }

    pub fn load_by_token<'a>(
        pool: &'a PgPool,
        raw_token: &str,
    ) -> impl std::future::Future<Output = ApiResult<AuthUser>> + Send + 'a {
        let hash = hash_token(raw_token);
        async move {
            let row = sqlx::query_as::<_, SessionRow>(
                "SELECT u.id, u.username, u.display_name, u.role, u.locale, u.unit_scope, s.expires_at, s.revoked_at
                   FROM sessions s
                   JOIN users u ON u.id = s.user_id
                  WHERE s.token_hash = $1",
            )
            .bind(&hash)
            .fetch_optional(pool)
            .await?;

            let row = ApiError::required(row, "session")?;

            if row.revoked_at.is_some() {
                return Err(ApiError::Unauthorized("this session was revoked".into()));
            }
            if row.expires_at <= chrono::Utc::now() {
                return Err(ApiError::Unauthorized("this session has expired".into()));
            }

            Ok(AuthUser {
                id: row.id,
                username: row.username,
                display_name: row.display_name,
                role: Self::role_from_str(&row.role),
                locale: row.locale,
                unit_scope: row.unit_scope,
                module_access: Self::load_module_access(pool, row.id).await?,
            })
        }
    }
}

#[derive(sqlx::FromRow)]
struct SessionRow {
    id: Uuid,
    username: String,
    display_name: String,
    role: String,
    locale: String,
    unit_scope: Vec<Uuid>,
    expires_at: chrono::DateTime<chrono::Utc>,
    revoked_at: Option<chrono::DateTime<chrono::Utc>>,
}

impl FromRequestParts<AppState> for AuthUser {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let header = parts
            .headers
            .get(axum::http::header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .ok_or_else(|| ApiError::Unauthorized("missing authorization header".into()))?;

        let token = header
            .strip_prefix("Bearer ")
            .or_else(|| header.strip_prefix("bearer "))
            .ok_or_else(|| ApiError::Unauthorized("expected a Bearer token".into()))?;

        AuthUser::load_by_token(&state.pool, token).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_round_trip() {
        let hash = hash_password("lit-libre-2026").unwrap();
        assert!(hash.starts_with("$argon2id$"));
        assert!(verify_password("lit-libre-2026", &hash));
        assert!(!verify_password("wrong", &hash));
    }

    #[test]
    fn distinct_salts_produce_distinct_hashes() {
        let a = hash_password("same").unwrap();
        let b = hash_password("same").unwrap();
        assert_ne!(a, b);
    }

    #[test]
    fn token_hash_is_stable_and_not_the_token() {
        let (raw, hash) = new_session_token();
        assert_eq!(hash, hash_token(&raw));
        assert_ne!(hash, raw);
        assert_eq!(hash.len(), 64);
    }

    #[test]
    fn role_mapping_is_total() {
        assert_eq!(AuthUser::role_from_str("admin"), Role::Admin);
        assert_eq!(AuthUser::role_from_str("bed_manager"), Role::BedManager);
        assert_eq!(
            AuthUser::role_from_str("unit_coordinator"),
            Role::UnitCoordinator
        );
        assert_eq!(AuthUser::role_from_str("???"), Role::Viewer);
    }

    #[test]
    fn coordinator_scope_limits_unit_access() {
        let unit = Uuid::new_v4();
        let other = Uuid::new_v4();
        let coord = AuthUser {
            id: Uuid::new_v4(),
            username: "c".into(),
            display_name: "C".into(),
            role: Role::UnitCoordinator,
            locale: "fr".into(),
            unit_scope: vec![unit],
            module_access: vec![],
        };
        assert!(coord.can_access_unit(unit));
        assert!(!coord.can_access_unit(other));

        let manager = AuthUser {
            unit_scope: vec![unit],
            ..AuthUser {
                role: Role::BedManager,
                ..coord.clone()
            }
        };
        assert!(manager.can_access_unit(other));
    }

    #[test]
    fn a_module_grant_carries_its_own_unit_scope() {
        let unit = Uuid::new_v4();
        let other = Uuid::new_v4();
        let mut u = AuthUser {
            id: Uuid::new_v4(),
            username: "hk".into(),
            display_name: "Housekeeping".into(),
            role: Role::Viewer,
            locale: "fr".into(),
            unit_scope: vec![],
            module_access: vec![ModuleGrant {
                module_id: "hygiene".into(),
                role: "housekeeping".into(),
                unit_scope: vec![unit],
            }],
        };

        assert!(u.has_module("hygiene"));
        assert!(!u.has_module("repas"));
        assert!(u.can_access_unit_in("hygiene", unit));
        assert!(!u.can_access_unit_in("hygiene", other));
        // Ungranted modules reach nothing, whatever the base role says.
        assert!(!u.can_access_unit_in("repas", unit));

        // An empty scope on the grant means the whole hospital.
        u.module_access[0].unit_scope.clear();
        assert!(u.can_access_unit_in("hygiene", other));
    }

    #[test]
    fn admin_holds_every_module_without_a_row() {
        let admin = AuthUser {
            id: Uuid::new_v4(),
            username: "a".into(),
            display_name: "Admin".into(),
            role: Role::Admin,
            locale: "fr".into(),
            unit_scope: vec![],
            module_access: vec![],
        };
        assert!(admin.has_module("repas"));
        assert_eq!(admin.module_role("repas").as_deref(), Some("admin"));
        assert!(admin.can_access_unit_in("repas", Uuid::new_v4()));
        assert!(admin.module_units("repas").is_none());
    }
}
