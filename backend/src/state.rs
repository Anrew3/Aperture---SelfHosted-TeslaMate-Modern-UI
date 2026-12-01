//! Shared application state.

use std::sync::Arc;

use sqlx::PgPool;

use crate::{
    auth::LoginLimiter,
    config::Config,
    error::AppError,
    mqtt::LiveHub,
    settings::KvStore,
};

#[derive(Clone)]
pub struct AppState {
    pub cfg: Arc<Config>,
    pub db: Option<PgPool>,
    pub live: Arc<LiveHub>,
    pub kv: Arc<KvStore>,
    pub login_limiter: Arc<LoginLimiter>,
}

impl AppState {
    pub fn new(cfg: Config, db: Option<PgPool>, live: Arc<LiveHub>, kv: KvStore) -> Self {
        Self {
            cfg: Arc::new(cfg),
            db,
            live,
            kv: Arc::new(kv),
            login_limiter: Arc::new(LoginLimiter::default()),
        }
    }

    pub fn pool(&self) -> Result<&PgPool, AppError> {
        self.db.as_ref().ok_or_else(AppError::db_unavailable)
    }
}
