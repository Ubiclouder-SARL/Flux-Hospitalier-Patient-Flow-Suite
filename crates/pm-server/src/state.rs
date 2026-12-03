//! Shared server state.

use std::sync::Arc;

use sqlx::PgPool;

use crate::config::Config;
use crate::throttle::LoginThrottle;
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
}

impl AppState {
    pub fn new(
        pool: PgPool,
        config: Arc<Config>,
        hub: Arc<Hub>,
        serving_tls: bool,
    ) -> Self {
        Self {
            pool,
            config,
            hub,
            login_throttle: Arc::new(LoginThrottle::new()),
            tickets: Arc::new(TicketStore::new()),
            serving_tls,
        }
    }
}
