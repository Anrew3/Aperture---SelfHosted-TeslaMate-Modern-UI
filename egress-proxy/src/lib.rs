//! `aperture-egress`: an allowlist-only HTTPS CONNECT proxy.
//!
//! Aperture sits on a Docker network with no internet route. This proxy is the
//! only container on that network that also has an internet route, and it only
//! opens TLS tunnels to the exact hosts in a read-only allowlist file. See
//! `deploy/hardened/README.md`.

pub mod config;
pub mod health;
pub mod log;
pub mod policy;
pub mod proxy;
pub mod tls;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
