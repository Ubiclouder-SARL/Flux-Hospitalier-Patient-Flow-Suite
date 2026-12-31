//! Shared server state.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use sqlx::PgPool;

use crate::config::Config;
use crate::throttle::{LoginThrottle, RequestThrottle};
use crate::tickets::TicketStore;
use crate::ws::Hub;

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    pub config: Arc<Config>,
    pub hub: Arc<Hub>,
    /// Per-source-IP login failure counter, independent of the per-account
    /// lockout. See [`crate::throttle`].
    pub login_throttle: Arc<LoginThrottle>,
    /// Single-use handshake tickets for `/ws`, so the session token never has to
    /// travel in a URL. See [`crate::tickets`].
    pub tickets: Arc<TicketStore>,
    /// Whether this process is actually serving TLS. `config.tls` is the
    /// operator's preference; `serve --http` overrides it, and the session
    /// cookie's `Secure` flag must follow the transport rather than the wish.
    pub serving_tls: bool,
    /// The internal CA certificate, when this process serves TLS.
    ///
    /// Not a secret: these are the same bytes the handshake already sends to
    /// every client. It is nevertheless the one file each machine on the
    /// network needs in order to trust us, so it is offered at `GET /ca.pem`.
    /// `None` when the server runs plain http, where there is no authority to
    /// install and nothing to hand out.
    pub ca_pem: Option<Arc<str>>,
    /// Main database holding prospects/feedback, when this state serves a demo
    /// tenant whose own `pool` is the tenant database. `None` on the main
    /// instance means `pool` is also the registry database.
    pub registry_pool: Option<PgPool>,
    /// Tenant slug when this state serves `/t/<slug>/`; `None` on the main app.
    pub tenant_slug: Option<String>,
    /// Session cookie name and path. Tenants get their own name and a path
    /// scoped to `/t/<slug>/` so sessions never bleed between hospitals.
    pub cookie_name: String,
    pub cookie_path: String,
    /// True once the database carries the irreversible production marker.
    /// Shared across every clone of this state and refreshed by a watcher loop,
    /// so `promote --production` takes effect on the running server within
    /// seconds without a restart. A tenant state gets its own flag (always
    /// false) — tenants are refused by the main state's gate, not theirs.
    pub production: Arc<AtomicBool>,
    /// Provisioned tenant routers, keyed by slug. The router owns the tenant's
    /// pool and WebSocket hub, so each hospital broadcasts to its own clients.
    /// The cache is bounded (see `tenant::MAX_CACHED_TENANTS`) and
    /// `tenant_order` records insertion order for eviction, because each cached
    /// router holds a connection pool: unbounded live tenants would exhaust
    /// Postgres's connection limit.
    pub tenants: Arc<Mutex<HashMap<String, axum::Router>>>,
    pub tenant_order: Arc<Mutex<VecDeque<String>>>,
    /// Per-IP limiters for the public funnel endpoints.
    pub demo_throttle: Arc<RequestThrottle>,
    pub feedback_throttle: Arc<RequestThrottle>,
}

impl AppState {
    /// Is this installation in production mode right now?
    pub fn in_production(&self) -> bool {
        self.production.load(Ordering::Relaxed)
    }

    /// The production marker as a database query, for callers that must not
    /// trust a cached flag. Used by the watcher loop only.
    pub async fn refresh_production(&self) {
        if let Ok(p) = crate::seed::production_mode(&self.pool).await {
            self.production.store(p, Ordering::Relaxed);
        }
    }

    pub fn new(pool: PgPool, config: Arc<Config>, hub: Arc<Hub>, serving_tls: bool) -> Self {
        Self {
            pool,
            config,
            hub,
            login_throttle: Arc::new(LoginThrottle::new()),
            tickets: Arc::new(TicketStore::new()),
            serving_tls,
            ca_pem: None,
            registry_pool: None,
            tenant_slug: None,
            cookie_name: crate::auth::SESSION_COOKIE.to_owned(),
            cookie_path: "/".to_owned(),
            production: Arc::new(AtomicBool::new(false)),
            tenants: Arc::new(Mutex::new(HashMap::new())),
            tenant_order: Arc::new(Mutex::new(VecDeque::new())),
            demo_throttle: Arc::new(RequestThrottle::new()),
            feedback_throttle: Arc::new(RequestThrottle::new()),
        }
    }

    /// The database that owns prospects and feedback: the tenant's main
    /// registry when serving a tenant, otherwise this state's own pool.
    pub fn registry(&self) -> &PgPool {
        self.registry_pool.as_ref().unwrap_or(&self.pool)
    }

    /// Attach the internal CA certificate, which `/ca.pem` then hands out to
    /// any machine that needs to be taught to trust this server.
    #[must_use]
    pub fn with_ca_pem(mut self, pem: &str) -> Self {
        self.ca_pem = Some(Arc::from(pem));
        self
    }
}
