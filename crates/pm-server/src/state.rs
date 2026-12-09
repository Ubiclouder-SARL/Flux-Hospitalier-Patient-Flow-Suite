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
    /// The internal CA certificate, when this process serves TLS.
    ///
    /// Not a secret: these are the same bytes the handshake already sends to
    /// every client. It is nevertheless the one file each machine on the
    /// network needs in order to trust us, so it is offered at `GET /ca.pem`.
    /// `None` when the server runs plain http, where there is no authority to
    /// install and nothing to hand out.
    pub ca_pem: Option<Arc<str>>,
}

impl AppState {
    pub fn new(pool: PgPool, config: Arc<Config>, hub: Arc<Hub>, serving_tls: bool) -> Self {
        Self {
            pool,
            config,
            hub,
            login_throttle: Arc::new(LoginThrottle::new()),
            tickets: Arc::new(TicketStore::new()),
            serving_tls,
            ca_pem: None,
        }
    }

    /// Attach the internal CA certificate, which `/ca.pem` then hands out to
    /// any machine that needs to be taught to trust this server.
    #[must_use]
    pub fn with_ca_pem(mut self, pem: &str) -> Self {
        self.ca_pem = Some(Arc::from(pem));
        self
    }
}
