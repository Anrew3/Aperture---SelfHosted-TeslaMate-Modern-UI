//! Configuration from environment variables. Secrets are never logged:
//! `Debug` on [`Config`] redacts them.

use std::{fmt, net::SocketAddr, path::PathBuf};

use anyhow::{Context, bail};
use sqlx::postgres::PgConnectOptions;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuthMode {
    Tailscale,
    Password,
    None,
}

impl AuthMode {
    pub fn as_str(self) -> &'static str {
        match self {
            AuthMode::Tailscale => "tailscale",
            AuthMode::Password => "password",
            AuthMode::None => "none",
        }
    }
}

#[derive(Clone)]
pub struct MqttConfig {
    pub host: String,
    pub port: u16,
    pub username: Option<String>,
    pub password: Option<String>,
    pub namespace: Option<String>,
}

impl fmt::Debug for MqttConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MqttConfig")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("username", &self.username.as_ref().map(|_| "<set>"))
            .field("password", &self.password.as_ref().map(|_| "<redacted>"))
            .field("namespace", &self.namespace)
            .finish()
    }
}

#[derive(Clone)]
pub struct Config {
    pub db: Option<PgConnectOptions>,
    /// Host/port/database only, for log lines (never the password).
    pub db_display: String,
    pub mqtt: Option<MqttConfig>,
    pub bind: SocketAddr,
    pub auth: AuthMode,
    pub allowed_users: Vec<String>,
    pub password_hash: Option<String>,
    pub session_secret: Option<Vec<u8>>,
    pub cookie_secure: bool,
    pub tiles_dir: PathBuf,
    /// Skip creating the `aperture` schema/table (in-memory app settings only).
    pub no_migrate: bool,
}

impl fmt::Debug for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Config")
            .field("db", &self.db_display)
            .field("mqtt", &self.mqtt)
            .field("bind", &self.bind)
            .field("auth", &self.auth)
            .field("allowed_users", &self.allowed_users.len())
            .field("password_hash", &self.password_hash.as_ref().map(|_| "<redacted>"))
            .field("session_secret", &self.session_secret.as_ref().map(|_| "<redacted>"))
            .field("cookie_secure", &self.cookie_secure)
            .field("tiles_dir", &self.tiles_dir)
            .field("no_migrate", &self.no_migrate)
            .finish()
    }
}

fn var(name: &str) -> Option<String> {
    std::env::var(name).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

fn parse_bool(name: &str, v: &str) -> anyhow::Result<bool> {
    match v.to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Ok(true),
        "0" | "false" | "no" | "off" => Ok(false),
        _ => bail!("{name} must be true or false"),
    }
}

impl Config {
    pub fn from_env() -> anyhow::Result<Self> {
        Self::from_lookup(var)
    }

    /// Builds the config from an arbitrary lookup (used by tests).
    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> anyhow::Result<Self> {
        let (db, db_display) = if let Some(url) = get("DATABASE_URL") {
            let opts: PgConnectOptions =
                url.parse().context("DATABASE_URL is not a valid postgres URL")?;
            let display = format!(
                "{}:{}/{}",
                opts.get_host(),
                opts.get_port(),
                opts.get_database().unwrap_or("")
            );
            (Some(opts), display)
        } else if let Some(host) = get("DATABASE_HOST") {
            let port: u16 = get("DATABASE_PORT")
                .map(|p| p.parse())
                .transpose()
                .context("DATABASE_PORT must be a port number")?
                .unwrap_or(5432);
            let name = get("DATABASE_NAME").unwrap_or_else(|| "teslamate".into());
            let mut opts = PgConnectOptions::new()
                .host(&host)
                .port(port)
                .database(&name)
                .username(&get("DATABASE_USER").unwrap_or_else(|| "teslamate".into()));
            if let Some(pass) = get("DATABASE_PASS") {
                opts = opts.password(&pass);
            }
            (Some(opts), format!("{host}:{port}/{name}"))
        } else {
            (None, "<not configured>".into())
        };

        let mqtt = match get("MQTT_HOST") {
            Some(host) => Some(MqttConfig {
                host,
                port: get("MQTT_PORT")
                    .map(|p| p.parse())
                    .transpose()
                    .context("MQTT_PORT must be a port number")?
                    .unwrap_or(1883),
                username: get("MQTT_USERNAME"),
                password: get("MQTT_PASSWORD"),
                namespace: get("MQTT_NAMESPACE"),
            }),
            None => None,
        };

        let bind: SocketAddr = get("APERTURE_BIND")
            .unwrap_or_else(|| "127.0.0.1:8080".into())
            .parse()
            .context("APERTURE_BIND must be ip:port")?;

        let auth = match get("APERTURE_AUTH").as_deref().unwrap_or("tailscale") {
            "tailscale" => AuthMode::Tailscale,
            "password" => AuthMode::Password,
            "none" => AuthMode::None,
            other => bail!("APERTURE_AUTH must be tailscale, password or none (got {other:?})"),
        };

        let allowed_users = get("APERTURE_ALLOWED_USERS")
            .map(|s| {
                s.split(',')
                    .map(|u| u.trim().to_ascii_lowercase())
                    .filter(|u| !u.is_empty())
                    .collect()
            })
            .unwrap_or_default();

        let password_hash = get("APERTURE_PASSWORD_HASH");
        let session_secret = get("APERTURE_SESSION_SECRET").map(|s| s.into_bytes());
        let cookie_secure = match get("APERTURE_COOKIE_SECURE") {
            Some(v) => parse_bool("APERTURE_COOKIE_SECURE", &v)?,
            None => true,
        };
        let tiles_dir = PathBuf::from(get("APERTURE_TILES_DIR").unwrap_or_else(|| "/data/tiles".into()));
        let allow_non_loopback = match get("APERTURE_ALLOW_NON_LOOPBACK") {
            Some(v) => parse_bool("APERTURE_ALLOW_NON_LOOPBACK", &v)?,
            None => false,
        };

        let no_migrate = match get("APERTURE_NO_MIGRATE") {
            Some(v) => parse_bool("APERTURE_NO_MIGRATE", &v)?,
            None => false,
        };

        match auth {
            AuthMode::None if !bind.ip().is_loopback() => {
                bail!("APERTURE_AUTH=none is only allowed when APERTURE_BIND is a loopback address")
            }
            AuthMode::Tailscale if !bind.ip().is_loopback() && !allow_non_loopback => {
                bail!(
                    "APERTURE_AUTH=tailscale trusts the Tailscale-User-Login header, so APERTURE_BIND \
                     must be loopback (set APERTURE_ALLOW_NON_LOOPBACK=true only if a trusted proxy \
                     is the sole client)"
                )
            }
            AuthMode::Password => {
                let Some(hash) = &password_hash else {
                    bail!("APERTURE_AUTH=password requires APERTURE_PASSWORD_HASH (argon2 PHC string)");
                };
                argon2::PasswordHash::new(hash)
                    .map_err(|_| anyhow::anyhow!("APERTURE_PASSWORD_HASH is not a valid PHC string"))?;
                match &session_secret {
                    Some(s) if s.len() >= 32 => {}
                    Some(_) => bail!("APERTURE_SESSION_SECRET must be at least 32 characters"),
                    None => bail!("APERTURE_AUTH=password requires APERTURE_SESSION_SECRET"),
                }
            }
            _ => {}
        }

        Ok(Config {
            db,
            db_display,
            mqtt,
            bind,
            auth,
            allowed_users,
            password_hash,
            session_secret,
            cookie_secure,
            tiles_dir,
            no_migrate,
        })
    }

    /// The MQTT topic prefix up to and including `cars/`.
    pub fn mqtt_prefix(namespace: Option<&str>) -> String {
        match namespace {
            Some(ns) => format!("teslamate/{ns}/cars/"),
            None => "teslamate/cars/".to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn cfg(pairs: &[(&str, &str)]) -> anyhow::Result<Config> {
        let m: HashMap<String, String> =
            pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        Config::from_lookup(|k| m.get(k).cloned())
    }

    #[test]
    fn defaults() {
        let c = cfg(&[]).unwrap();
        assert_eq!(c.auth, AuthMode::Tailscale);
        assert_eq!(c.bind.to_string(), "127.0.0.1:8080");
        assert!(c.cookie_secure);
        assert!(c.db.is_none());
        assert_eq!(c.tiles_dir, PathBuf::from("/data/tiles"));
    }

    #[test]
    fn none_requires_loopback() {
        assert!(cfg(&[("APERTURE_AUTH", "none"), ("APERTURE_BIND", "0.0.0.0:8080")]).is_err());
        assert!(cfg(&[("APERTURE_AUTH", "none"), ("APERTURE_BIND", "127.0.0.1:9000")]).is_ok());
        assert!(cfg(&[("APERTURE_AUTH", "none"), ("APERTURE_BIND", "[::1]:9000")]).is_ok());
    }

    #[test]
    fn password_requires_hash_and_secret() {
        assert!(cfg(&[("APERTURE_AUTH", "password")]).is_err());
        use argon2::{Argon2, PasswordHasher};
        let hash = Argon2::default().hash_password(b"test-only").unwrap().to_string();
        let hash = hash.as_str();
        assert!(cfg(&[("APERTURE_AUTH", "password"), ("APERTURE_PASSWORD_HASH", hash)]).is_err());
        assert!(
            cfg(&[
                ("APERTURE_AUTH", "password"),
                ("APERTURE_PASSWORD_HASH", hash),
                ("APERTURE_SESSION_SECRET", "0123456789abcdef0123456789abcdef"), // gitleaks:allow (test literal)
            ])
            .is_ok()
        );
    }

    #[test]
    fn db_from_parts_and_redaction() {
        let c = cfg(&[
            ("DATABASE_HOST", "database"),
            ("DATABASE_PASS", "aperture_test"),
            ("DATABASE_USER", "teslamate"),
        ])
        .unwrap();
        assert_eq!(c.db_display, "database:5432/teslamate");
        let dbg = format!("{c:?}");
        assert!(!dbg.contains("aperture_test"));
    }

    #[test]
    fn allowlist_and_prefix() {
        let c = cfg(&[("APERTURE_ALLOWED_USERS", " Alice@Example.com , bob@example.com,")]).unwrap();
        assert_eq!(c.allowed_users, vec!["alice@example.com", "bob@example.com"]);
        assert_eq!(Config::mqtt_prefix(None), "teslamate/cars/");
        assert_eq!(Config::mqtt_prefix(Some("ns")), "teslamate/ns/cars/");
    }
}
