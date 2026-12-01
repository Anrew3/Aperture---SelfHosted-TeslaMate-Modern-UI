//! Shared application state.

use std::sync::Arc;

use sqlx::PgPool;

use crate::{
    auth::LoginLimiter,
    cf_access::CfVerifier,
    config::Config,
    dcfc::{Dcfc, client::DEFAULT_BASE_URL},
    error::AppError,
    mqtt::LiveHub,
    secrets_file::SecretsFile,
    settings::KvStore,
};

#[derive(Clone)]
pub struct AppState {
    pub cfg: Arc<Config>,
    pub db: Option<PgPool>,
    pub live: Arc<LiveHub>,
    pub kv: Arc<KvStore>,
    pub login_limiter: Arc<LoginLimiter>,
    /// Cloudflare Access verifier (with its key cache), only in that mode.
    pub cf: Option<Arc<CfVerifier>>,
    /// `$APERTURE_STATE_DIR/secrets.env` overlay (UI-entered secrets).
    pub secrets: Arc<SecretsFile>,
    /// DCFC Tracker integration (talks to dcfctracker.com only when a key is configured).
    pub dcfc: Arc<Dcfc>,
}

impl AppState {
    pub fn new(cfg: Config, db: Option<PgPool>, live: Arc<LiveHub>, kv: KvStore) -> Self {
        let cf = cfg.cf.clone().map(|c| Arc::new(CfVerifier::new(c)));
        let secrets = Arc::new(SecretsFile::open(&cfg.state_dir));
        Self {
            cf,
            cfg: Arc::new(cfg),
            db,
            live,
            kv: Arc::new(kv),
            login_limiter: Arc::new(LoginLimiter::default()),
            secrets,
            dcfc: Arc::new(Dcfc::new(DEFAULT_BASE_URL)),
        }
    }

    /// Points the DCFC client at another base URL (integration tests' local mock).
    pub fn with_dcfc_base_url(mut self, url: impl Into<String>) -> Self {
        self.dcfc = Arc::new(Dcfc::new(url));
        self
    }

    pub fn pool(&self) -> Result<&PgPool, AppError> {
        self.db.as_ref().ok_or_else(AppError::db_unavailable)
    }
}
