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

/// Burn the same Argon2 work on a username that does not exist as on one that
/// does.
///
/// Without this the unknown-user branch of login returns before hashing while a
/// real account pays the full Argon2 cost — a reliable millisecond oracle that
/// enumerates valid usernames even though the error text is identical. The hash
/// is minted once (lazily) so this never diverges from the real cost parameters.
pub fn dummy_verify(password: &str) {
    use std::sync::OnceLock;
    static HASH: OnceLock<String> = OnceLock::new();
    let hash = HASH
        .get_or_init(|| hash_password("not-a-real-password-timing-equalizer").unwrap_or_default());
    if !hash.is_empty() {
        let _ = verify_password(password, hash);
    }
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

pub(crate) fn random_hex(len: usize) -> String {
    let mut buf = vec![0u8; len];
    // A session token from a weak source is worse than no session at all, so a
    // failing OS RNG is not a condition worth threading a result through for.
    getrandom::fill(&mut buf).expect("the operating system random source failed");
    hex::encode(buf)
}

/// The Bearer credential carried by a request, if any.
///
/// Shared by the [`AuthUser`] extractor and by the ticket endpoint, which needs
/// the raw token to bind a ticket to the session that minted it. Two parsers of
/// the same header is two chances to disagree about what authenticates, so there
/// is one.
pub fn bearer_token(headers: &axum::http::HeaderMap) -> Option<&str> {
    headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|h| {
            h.strip_prefix("Bearer ")
                .or_else(|| h.strip_prefix("bearer "))
        })
        .filter(|t| !t.is_empty())
}

// --- the cookie session, and the CSRF check that comes with it --------------
//
// The Bearer token in `localStorage` has one weakness a cookie does not: script
// can read it. An XSS — however unlikely behind the shipped CSP — walks away
// with a credential that is good for `session_ttl_hours`. An `HttpOnly` cookie
// closes that read path outright.
//
// What it opens in exchange is CSRF: the browser attaches the cookie by itself,
// to requests the page never scripted. That is handled in two layers —
// `SameSite=Strict` means a cross-site request does not carry the cookie at
// all, and every state-changing cookie request must additionally echo a token
// the attacker's origin cannot know.

/// Name of the session cookie.
///
/// Deliberately not `session` / `JSESSIONID` / `PHPSESSID`: those announce the
/// framework and the stack before a request has even been answered.
pub const SESSION_COOKIE: &str = "pm_session";

/// Header a cookie-authenticated caller must echo on state-changing requests.
pub const CSRF_HEADER: &str = "x-csrf-token";

/// The CSRF value bound to a session token.
///
/// Derived rather than stored. The domain-separated hash cannot be turned back
/// into the session token, so handing this to the browser costs nothing even
/// though it lives somewhere script can read — which is exactly what a CSRF
/// token is allowed to look like. The server recomputes it from the cookie it
/// just read and compares: no extra column, no second cookie, no state to drift.
pub fn csrf_token(raw_session: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"flux-hospitalier:csrf:v1:");
    hasher.update(raw_session.as_bytes());
    hex::encode(hasher.finalize())
}

/// Read a named cookie out of the request's `Cookie` header.
///
/// Hand-rolled rather than pulled from a crate: the header is a flat `k=v; k=v`
/// list and a parser that only ever looks for one name is less to get wrong than
/// a dependency. Values are trimmed; an empty value reads as absent so a cleared
/// cookie cannot be mistaken for a live one.
pub fn cookie_value<'h>(headers: &'h axum::http::HeaderMap, name: &str) -> Option<&'h str> {
    // A client may split one request's cookies across several `Cookie` header
    // lines. RFC 9110 §5.3 says a recipient must treat them as if they had been
    // joined with ", " — and real clients do split: a headless Chrome hitting
    // this server sends `cookie: c_full=1` and `cookie: pm_session=…` as two
    // separate header fields, one per cookie bucket. Reading only the first line
    // makes the session cookie simply not exist, which looks exactly like a
    // wrong password at the sign-in form and like an expired session on every
    // other page. So: walk every `Cookie` header, and within each, every pair.
    headers
        .get_all(axum::http::header::COOKIE)
        .into_iter()
        .filter_map(|v| v.to_str().ok())
        .find_map(|raw| {
            raw.split(';').find_map(|pair| {
                let (k, v) = pair.trim().split_once('=')?;
                let v = v.trim();
                (k.trim() == name && !v.is_empty()).then_some(v)
            })
        })
}

/// How a request proved who it is — and therefore what else it must prove.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Credential {
    /// `Authorization: Bearer …`. A browser will not attach this to a
    /// cross-site request on its own, so there is no CSRF exposure and no
    /// token is required.
    Bearer,
    /// The `pm_session` cookie. Attached automatically by the browser, which is
    /// the entire point and the entire danger: the CSRF check applies.
    Cookie,
}

/// The credential a request carries, preferring the explicit one.
///
/// Bearer wins when both are present: it is the deliberate act, and treating it
/// as the stronger claim means a stray cookie can never shadow or override what
/// the caller actually authenticated with.
pub fn present_credential(headers: &axum::http::HeaderMap) -> Option<(Credential, &str)> {
    present_credential_named(headers, SESSION_COOKIE)
}

/// Same as [`present_credential`] for a tenant that carries its own cookie name.
pub fn present_credential_named<'a>(
    headers: &'a axum::http::HeaderMap,
    cookie_name: &str,
) -> Option<(Credential, &'a str)> {
    if let Some(t) = bearer_token(headers) {
        return Some((Credential::Bearer, t));
    }
    cookie_value(headers, cookie_name).map(|t| (Credential::Cookie, t))
}

/// Does this method change state?
///
/// Safe methods are exempt from the CSRF check: the token exists to stop an
/// attacker *causing* something, and a read causes nothing.
pub fn is_state_changing(method: &axum::http::Method) -> bool {
    !(method == axum::http::Method::GET
        || method == axum::http::Method::HEAD
        || method == axum::http::Method::OPTIONS)
}

/// Length-independent, byte-order-independent string comparison.
///
/// The CSRF comparison must not return on the first mismatched byte: if a
/// request with a correct prefix is answered measurably sooner, that is an
/// oracle for a secret, one byte at a time. Length is checked first (it leaks
/// nothing the attacker does not already control) and then every byte is
/// examined regardless of where they differ.
fn constant_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Build the `Set-Cookie` value that establishes the session.
///
/// `HttpOnly` is the reason for this whole change: script cannot read the
/// credential, so an XSS can no longer carry it off. `SameSite=Strict` is the
/// first CSRF layer — a cross-site request does not carry the cookie at all.
/// `Path=/` because every route needs it, and `Max-Age` so the browser drops it
/// with the server's own TTL rather than keeping a dead credential around.
///
/// `Secure` is tied to the server actually serving TLS. Setting it on a plain
/// `serve --http` run would make the browser silently discard the cookie and
/// lock everybody out of the unencrypted dev path.
pub fn session_cookie(raw: &str, ttl_seconds: i64, secure: bool) -> String {
    session_cookie_named(SESSION_COOKIE, "/", raw, ttl_seconds, secure)
}

/// Build a session cookie under a caller-chosen name and path. The main
/// instance uses `pm_session` on `/`; a demo tenant uses `pm_session_<slug>` on
/// `/t/<slug>/`, so a browser signed into two hospitals never sends one
/// hospital's session to the other.
pub fn session_cookie_named(
    cookie_name: &str,
    cookie_path: &str,
    raw: &str,
    ttl_seconds: i64,
    secure: bool,
) -> String {
    let mut v = format!(
        "{cookie_name}={raw}; Path={cookie_path}; HttpOnly; SameSite=Strict; Max-Age={ttl_seconds}"
    );
    if secure {
        v.push_str("; Secure");
    }
    v
}

/// The matching `Set-Cookie` that removes the session on logout.
///
/// Same `Path` and `SameSite` as the one that set it: a cookie is identified by
/// that pair, so a mismatched clear silently removes nothing.
pub fn clear_session_cookie(secure: bool) -> String {
    clear_session_cookie_named(SESSION_COOKIE, "/", secure)
}

/// Matching clear for [`session_cookie_named`].
pub fn clear_session_cookie_named(cookie_name: &str, cookie_path: &str, secure: bool) -> String {
    let mut v = format!(
        "{cookie_name}=; Path={cookie_path}; HttpOnly; SameSite=Strict; Max-Age=0; \
         Expires=Thu, 01 Jan 1970 00:00:00 GMT"
    );
    if secure {
        v.push_str("; Secure");
    }
    v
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
    /// Whether this account may take data out of the building at all.
    ///
    /// Separate from `role` on purpose. A ward coordinator may need a CSV of
    /// their own ward's admissions without that meaning the whole hospital is
    /// exportable, and a senior user with broad read access should not get bulk
    /// egress for free just because they can see a screen. Read scope says what
    /// you may look at; this says whether you may carry it out.
    pub export_allowed: bool,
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

    /// May this account export anything at all?
    ///
    /// Admins hold it implicitly, the same way they hold every module: they are
    /// the ones who grant it, so requiring the flag on an admin protects nothing
    /// and risks locking the operator out of their own box. Everyone else needs
    /// the column switched on.
    ///
    /// This is the *gate*. It says nothing about *how much* — that is
    /// `visible_units`, applied on top by the export layer. Both must pass:
    /// the flag to be allowed out at all, the scope to decide what "out" holds.
    pub fn may_export(&self) -> bool {
        self.is_admin() || self.export_allowed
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
        async move { Self::load_by_hash(pool, &hash).await }
    }

    /// Load the user behind an already-hashed session token.
    ///
    /// The WebSocket handshake needs this: it authenticates with a ticket that
    /// carries the session *hash* rather than the token, so the token itself
    /// never has to appear in a URL to be checked.
    pub fn load_by_hash<'a>(
        pool: &'a PgPool,
        hash: &str,
    ) -> impl std::future::Future<Output = ApiResult<AuthUser>> + Send + 'a {
        let hash = hash.to_owned();
        async move {
            let row = sqlx::query_as::<_, SessionRow>(
                "SELECT u.id, u.username, u.display_name, u.role, u.locale, u.unit_scope, \
                        u.is_active, u.export_allowed, s.expires_at, s.revoked_at \
                   FROM sessions s \
                   JOIN users u ON u.id = s.user_id \
                  WHERE s.token_hash = $1",
            )
            .bind(&hash)
            .fetch_optional(pool)
            .await?;

            let Some(row) = row else {
                // An authentication failure, not a missing resource. `required`
                // would answer 404, and the client only drops a dead token on
                // 401 — so a token whose session row was purged, or one simply
                // forged, would leave the UI holding a credential that fails
                // every call with "not found" instead of bouncing to login.
                return Err(ApiError::Unauthorized("this session is not valid".into()));
            };

            if row.revoked_at.is_some() {
                return Err(ApiError::Unauthorized("this session was revoked".into()));
            }
            if row.expires_at <= chrono::Utc::now() {
                return Err(ApiError::Unauthorized("this session has expired".into()));
            }
            // The account behind the session was switched off after the session
            // was minted. The session dies now rather than at its TTL, the same
            // way a revoked export right lands immediately: `AuthUser` is read
            // from the database on every request precisely so that there is no
            // cached copy of a person's standing for a stale session to ride.
            if !row.is_active {
                return Err(ApiError::Unauthorized(
                    "this account has been deactivated".into(),
                ));
            }

            Ok(AuthUser {
                id: row.id,
                username: row.username,
                display_name: row.display_name,
                role: Self::role_from_str(&row.role),
                locale: row.locale,
                unit_scope: row.unit_scope,
                module_access: Self::load_module_access(pool, row.id).await?,
                export_allowed: row.export_allowed,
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
    is_active: bool,
    export_allowed: bool,
    expires_at: chrono::DateTime<chrono::Utc>,
    revoked_at: Option<chrono::DateTime<chrono::Utc>>,
}

impl FromRequestParts<AppState> for AuthUser {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let method = parts.method.clone();
        let (kind, raw) = present_credential_named(&parts.headers, &state.cookie_name)
            .ok_or_else(|| ApiError::Unauthorized("a session is required".into()))?;

        // A cookie writes must prove they were meant. The browser attaches the
        // cookie without being asked, so an attacker's page can aim it at us;
        // the echoed token is what says the request came from this app. Bearer
        // requests are exempt — a browser will not attach an Authorization
        // header cross-site on its own, so that transport has no CSRF exposure.
        if kind == Credential::Cookie && is_state_changing(&method) {
            let expected = csrf_token(raw);
            let got = parts
                .headers
                .get(CSRF_HEADER)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("");
            if !constant_eq(&expected, got) {
                return Err(ApiError::Forbidden(if got.is_empty() {
                    "the CSRF token is missing; send it in the X-CSRF-Token header".into()
                } else {
                    "the CSRF token does not match this session".into()
                }));
            }
        }

        AuthUser::load_by_token(&state.pool, raw).await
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
            export_allowed: false,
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
            export_allowed: false,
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
            export_allowed: false,
        };
        assert!(admin.has_module("repas"));
        assert_eq!(admin.module_role("repas").as_deref(), Some("admin"));
        assert!(admin.can_access_unit_in("repas", Uuid::new_v4()));
        assert!(admin.module_units("repas").is_none());
    }

    // --- cookie session + CSRF ---------------------------------------------

    fn headers_with(pairs: &[(&'static str, &'static str)]) -> axum::http::HeaderMap {
        let mut h = axum::http::HeaderMap::new();
        for (k, v) in pairs {
            h.insert(
                axum::http::HeaderName::from_static(k),
                axum::http::HeaderValue::from_str(v).unwrap(),
            );
        }
        h
    }

    #[test]
    fn export_needs_the_flag_unless_you_are_an_admin() {
        let base = AuthUser {
            id: Uuid::new_v4(),
            username: "u".into(),
            display_name: "U".into(),
            role: Role::Viewer,
            locale: "fr".into(),
            unit_scope: vec![],
            module_access: vec![],
            export_allowed: false,
        };
        // Deny by default, for every non-admin role.
        assert!(!base.may_export());
        assert!(!AuthUser {
            role: Role::UnitCoordinator,
            ..base.clone()
        }
        .may_export());
        // A bed manager reads the whole hospital, which is not the same thing
        // as being allowed to carry it out.
        assert!(!AuthUser {
            role: Role::BedManager,
            ..base.clone()
        }
        .may_export());

        // Switch the flag on and the coordinator may export — the unit scope
        // still decides how much of it they get.
        assert!(AuthUser {
            export_allowed: true,
            ..base.clone()
        }
        .may_export());

        // Admins hold it implicitly, with the column still false.
        assert!(AuthUser {
            role: Role::Admin,
            ..base
        }
        .may_export());
    }

    #[test]
    fn the_csrf_token_is_derived_and_not_the_session_token() {
        let session = "abc123-session-token";
        let csrf = csrf_token(session);
        // It must be stable (the server recomputes it per request) and must not
        // be the session token, or handing it to the browser would be handing
        // over the credential itself.
        assert_eq!(csrf, csrf_token(session));
        assert_ne!(csrf, session);
        assert_ne!(csrf, hash_token(session), "must be domain-separated");
        assert_ne!(csrf_token("other"), csrf, "must vary with the session");
    }

    #[test]
    fn cookie_value_finds_one_cookie_among_many() {
        let h = headers_with(&[("cookie", "theme=dark; pm_session=  tok-1 ; lang=fr")]);
        assert_eq!(cookie_value(&h, SESSION_COOKIE), Some("tok-1"));
        assert_eq!(cookie_value(&h, "theme"), Some("dark"));
        assert_eq!(cookie_value(&h, "absent"), None);
    }

    #[test]
    fn a_cleared_cookie_reads_as_absent() {
        // A logout writes an empty value. If an empty value authenticated, a
        // cookie the browser has not yet dropped would be a live session.
        let h = headers_with(&[("cookie", "pm_session=")]);
        assert_eq!(cookie_value(&h, SESSION_COOKIE), None);
    }

    #[test]
    fn cookie_value_survives_split_cookie_headers() {
        // A client may split its cookies over several `Cookie` header lines
        // (a headless Chrome does exactly this against this server). The
        // recipient must consider all of them; reading only the first line
        // silently loses the session and turns every request into a 401 that
        // reads to the user like a wrong password.
        let mut h = headers_with(&[("cookie", "_ga=GA1.1.69907064.1798036371")]);
        h.append(
            axum::http::header::COOKIE,
            axum::http::HeaderValue::from_str("pm_session=tok-split").unwrap(),
        );
        assert_eq!(cookie_value(&h, SESSION_COOKIE), Some("tok-split"));
        assert_eq!(cookie_value(&h, "_ga"), Some("GA1.1.69907064.1798036371"));
    }

    #[test]
    fn bearer_is_preferred_over_a_stray_cookie() {
        // A cookie must never shadow or override the credential the caller
        // actually presented: the explicit act wins over the ambient one.
        let h = headers_with(&[
            ("authorization", "Bearer bearer-tok"),
            ("cookie", "pm_session=cookie-tok"),
        ]);
        let (kind, raw) = present_credential(&h).unwrap();
        assert_eq!(kind, Credential::Bearer);
        assert_eq!(raw, "bearer-tok");

        let h = headers_with(&[("cookie", "pm_session=cookie-tok")]);
        let (kind, raw) = present_credential(&h).unwrap();
        assert_eq!(kind, Credential::Cookie);
        assert_eq!(raw, "cookie-tok");

        let h = headers_with(&[]);
        assert!(present_credential(&h).is_none());
    }

    #[test]
    fn only_state_changing_methods_need_the_csrf_token() {
        assert!(!is_state_changing(&axum::http::Method::GET));
        assert!(!is_state_changing(&axum::http::Method::HEAD));
        assert!(!is_state_changing(&axum::http::Method::OPTIONS));
        assert!(is_state_changing(&axum::http::Method::POST));
        assert!(is_state_changing(&axum::http::Method::PUT));
        assert!(is_state_changing(&axum::http::Method::PATCH));
        assert!(is_state_changing(&axum::http::Method::DELETE));
    }

    #[test]
    fn constant_eq_agrees_with_equality() {
        assert!(constant_eq("", ""));
        assert!(constant_eq("abc", "abc"));
        assert!(!constant_eq("abc", "abd"));
        assert!(!constant_eq("abc", "abcd"));
        assert!(!constant_eq("", "a"));
        // Differing only in the last byte must still compare unequal — the case a
        // short-circuiting compare would get wrong in a way that leaks.
        assert!(!constant_eq(
            "aaaaaaaaaaaaaaaaaaaaaaax",
            "aaaaaaaaaaaaaaaaaaaaaaay"
        ));
    }

    #[test]
    fn the_session_cookie_carries_every_flag_that_matters() {
        let c = session_cookie("tok-1", 43200, true);
        assert!(c.starts_with("pm_session=tok-1; "), "{c}");
        assert!(c.contains("HttpOnly"), "script must not read it: {c}");
        assert!(c.contains("SameSite=Strict"), "the primary CSRF layer: {c}");
        assert!(c.contains("Path=/"), "{c}");
        assert!(c.contains("Max-Age=43200"), "{c}");
        assert!(c.contains("Secure"), "TLS run must set Secure: {c}");

        // On the plain-HTTP dev path Secure must be absent, or the browser drops
        // the cookie silently and nobody can log in at all.
        let plain = session_cookie("tok-1", 43200, false);
        assert!(!plain.contains("Secure"), "{plain}");
    }

    #[test]
    fn the_clear_cookie_matches_the_set_cookie_identity() {
        // A cookie is identified by name + Path + SameSite. Clearing with a
        // different pair removes nothing, so the two must agree.
        let set = session_cookie("tok", 10, true);
        let clear = clear_session_cookie(true);
        for flag in ["Path=/", "SameSite=Strict", "Secure"] {
            assert!(set.contains(flag), "set is missing {flag}");
            assert!(clear.contains(flag), "clear is missing {flag}");
        }
        assert!(clear.contains("Max-Age=0"), "{clear}");
        assert!(clear.starts_with("pm_session=; "), "{clear}");
    }
}
