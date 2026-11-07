//! Shared server state.

use std::sync::Arc;

use sqlx::PgPool;

use crate::config::Config;
use crate::ws::Hub;

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    pub config: Arc<Config>,
    pub hub: Arc<Hub>,
}

impl AppState {
    pub fn new(pool: PgPool, config: Arc<Config>, hub: Arc<Hub>) -> Self {
        Self { pool, config, hub }
    }
}
