//! "Ask Aperture": an in-app assistant powered by Claude, plus an MCP server
//! that exposes the same tools (PLAN.md §5c, docs/API.md).
//!
//! * Egress: only the Rust backend talks to the AI provider
//!   (`https://api.anthropic.com/v1/messages`), only when the assistant is
//!   enabled and a key is configured. The address is not configurable.
//! * Safety: write tools only create proposals; the user applies them.
//! * Privacy: tool results pass through [`privacy::Privacy`].

pub mod agent;
pub mod anthropic;
pub mod mcp;
pub mod privacy;
pub mod proposals;
pub mod settings;
pub mod store;
pub mod tools;

#[cfg(test)]
mod tests;

use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant},
};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use ring::rand::{SecureRandom, SystemRandom};
use sqlx::PgPool;
use tokio::sync::OnceCell;

use crate::{
    config::Config,
    dcfc::KeySource,
    secrets_file::{ANTHROPIC_API_KEY, Secret, SecretsFile},
};

/// How long a verified MCP token is trusted without re-running argon2.
pub const TOKEN_CACHE_TTL: Duration = Duration::from_secs(300);

pub struct Ai {
    pub client: anthropic::Client,
    pub registry: tools::Registry,
    schema: OnceCell<bool>,
    /// sha256(token) → (client id, client name, verified at)
    token_cache: Mutex<HashMap<[u8; 32], (String, String, Instant)>>,
}

impl std::fmt::Debug for Ai {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ai").field("client", &self.client).finish_non_exhaustive()
    }
}

impl Default for Ai {
    fn default() -> Self {
        Self::with_client(anthropic::Client::new())
    }
}

impl Ai {
    pub fn with_client(client: anthropic::Client) -> Self {
        Self {
            client,
            registry: tools::Registry::build(tools::RegistryOptions::default()),
            schema: OnceCell::new(),
            token_cache: Mutex::new(HashMap::new()),
        }
    }

    /// Creates the AI tables once (unless `no_migrate`). Returns whether they are usable.
    pub async fn ensure_schema(&self, pool: &PgPool, no_migrate: bool) -> bool {
        *self
            .schema
            .get_or_init(|| async {
                if no_migrate {
                    return sqlx::query("SELECT 1 FROM aperture.ai_proposals LIMIT 1").execute(pool).await.is_ok();
                }
                match store::ensure_schema(pool).await {
                    Ok(()) => true,
                    Err(e) => {
                        tracing::warn!(error = %e, "could not create AI tables; Ask Aperture is unavailable");
                        false
                    }
                }
            })
            .await
    }

    pub fn cached_token(&self, digest: &[u8; 32]) -> Option<(String, String)> {
        let g = self.token_cache.lock().ok()?;
        g.get(digest).filter(|(_, _, at)| at.elapsed() < TOKEN_CACHE_TTL).map(|(id, name, _)| (id.clone(), name.clone()))
    }

    pub fn cache_token(&self, digest: [u8; 32], id: String, name: String) {
        if let Ok(mut g) = self.token_cache.lock() {
            g.retain(|_, (_, _, at)| at.elapsed() < TOKEN_CACHE_TTL);
            g.insert(digest, (id, name, Instant::now()));
        }
    }

    /// Drops cached verifications for a revoked client.
    pub fn forget_client(&self, id: &str) {
        if let Ok(mut g) = self.token_cache.lock() {
            g.retain(|_, (cid, _, _)| cid != id);
        }
    }
}

/// The effective Anthropic API key: real process env first, then `secrets.env`.
pub fn resolve_key(cfg: &Config, secrets: &SecretsFile) -> Option<(Secret, KeySource)> {
    if let Some(k) = &cfg.anthropic_api_key {
        return Some((k.clone(), KeySource::Env));
    }
    secrets.get(ANTHROPIC_API_KEY).map(|k| (k, KeySource::Settings))
}

/// `prefix_` + `n` random bytes, base64url.
pub fn random_id(prefix: &str, n: usize) -> String {
    let mut b = vec![0u8; n];
    SystemRandom::new().fill(&mut b).expect("system RNG");
    format!("{prefix}_{}", URL_SAFE_NO_PAD.encode(b))
}

pub fn random_hex(n: usize) -> String {
    let mut b = vec![0u8; n];
    SystemRandom::new().fill(&mut b).expect("system RNG");
    b.iter().map(|x| format!("{x:02x}")).collect()
}
