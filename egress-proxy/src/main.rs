//! aperture-egress [--config PATH] [--listen ADDR] [--health-listen ADDR]
//!                 [--check-config] [--healthcheck] [--version]

use std::{net::SocketAddr, path::PathBuf, process::ExitCode, sync::Arc};

use aperture_egress::{
    VERSION,
    config::Config,
    health,
    log::{self, V},
    proxy::{Proxy, SystemResolver, TcpConnector},
};

const DEFAULT_CONFIG: &str = "/etc/aperture-egress/allowlist.toml";
const DEFAULT_LISTEN: &str = "0.0.0.0:3128";
const DEFAULT_HEALTH: &str = "127.0.0.1:9091";

struct Args {
    config: PathBuf,
    listen: SocketAddr,
    health: SocketAddr,
    check_config: bool,
    healthcheck: bool,
}

fn parse_args() -> Result<Option<Args>, String> {
    let mut a = Args {
        config: DEFAULT_CONFIG.into(),
        listen: DEFAULT_LISTEN.parse().expect("valid default"),
        health: DEFAULT_HEALTH.parse().expect("valid default"),
        check_config: false,
        healthcheck: false,
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        let mut val = |name: &str| it.next().ok_or_else(|| format!("{name} needs a value"));
        match arg.as_str() {
            "--config" => a.config = val("--config")?.into(),
            "--listen" => a.listen = val("--listen")?.parse().map_err(|_| "--listen must be ip:port")?,
            "--health-listen" => {
                a.health = val("--health-listen")?.parse().map_err(|_| "--health-listen must be ip:port")?
            }
            "--check-config" => a.check_config = true,
            "--healthcheck" => a.healthcheck = true,
            "--version" => {
                println!("aperture-egress {VERSION}");
                return Ok(None);
            }
            "-h" | "--help" => {
                println!(
                    "aperture-egress {VERSION}: allowlist-only HTTPS CONNECT proxy\n\n\
                     --config PATH          allowlist file (default {DEFAULT_CONFIG})\n\
                     --listen ADDR          proxy listener (default {DEFAULT_LISTEN})\n\
                     --health-listen ADDR   /healthz listener (default {DEFAULT_HEALTH})\n\
                     --check-config         validate the allowlist and exit (0 ok, 2 invalid)\n\
                     --healthcheck          probe /healthz on --health-listen and exit (0 ok, 1 fail)\n\
                     --version"
                );
                return Ok(None);
            }
            other => return Err(format!("unknown argument {other:?} (see --help)")),
        }
    }
    Ok(Some(a))
}

fn main() -> ExitCode {
    let args = match parse_args() {
        Ok(Some(a)) => a,
        Ok(None) => return ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("aperture-egress: {e}");
            return ExitCode::from(2);
        }
    };
    let rt = match tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build() {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("aperture-egress: cannot start runtime: {e}");
            return ExitCode::FAILURE;
        }
    };
    if args.healthcheck {
        return if rt.block_on(health::probe(args.health)) { ExitCode::SUCCESS } else { ExitCode::FAILURE };
    }

    // Fail closed: no valid allowlist, no proxy.
    let cfg = match Config::load(&args.config) {
        Ok(c) => c,
        Err(e) => {
            log::emit(&[("event", "config_error".into()), ("version", V::S(VERSION)), ("error", V::S(&e))]);
            return ExitCode::from(2);
        }
    };
    let hosts = format!("{:?}", cfg.rules).replace(' ', "");
    let config_path = args.config.display().to_string();
    let sha = cfg.sha256.clone();
    let l = cfg.limits;
    let summary = [
        ("version", V::S(VERSION)),
        ("config", V::S(&config_path)),
        ("allowlist_sha256", V::S(&sha)),
        ("hosts", V::S(&hosts)),
        ("max_connections", V::N(l.max_connections as u64)),
        ("idle_s", V::N(l.idle.as_secs())),
        ("total_s", V::N(l.total.as_secs())),
    ];
    if args.check_config {
        let mut f = vec![("event", V::S("config_ok"))];
        f.extend(summary);
        log::emit(&f);
        return ExitCode::SUCCESS;
    }

    rt.block_on(async move {
        let listen_s = args.listen.to_string();
        let health_s = args.health.to_string();
        let listener = match tokio::net::TcpListener::bind(args.listen).await {
            Ok(l) => l,
            Err(e) => {
                log::emit(&[("event", "bind_error".into()), ("addr", V::S(&listen_s)), ("error", V::S(&e.to_string()))]);
                return ExitCode::FAILURE;
            }
        };
        let health_listener = match tokio::net::TcpListener::bind(args.health).await {
            Ok(l) => l,
            Err(e) => {
                log::emit(&[("event", "bind_error".into()), ("addr", V::S(&health_s)), ("error", V::S(&e.to_string()))]);
                return ExitCode::FAILURE;
            }
        };
        let mut f = vec![("event", V::S("start")), ("listen", V::S(&listen_s)), ("health", V::S(&health_s))];
        f.extend(summary);
        log::emit(&f);

        let proxy = Proxy::new(Arc::new(cfg), SystemResolver, TcpConnector);
        tokio::spawn(health::serve(health_listener));
        tokio::spawn(proxy.serve(listener));
        shutdown_signal().await;
        log::emit(&[("event", "stop".into())]);
        ExitCode::SUCCESS
    })
}

async fn shutdown_signal() {
    let ctrl_c = tokio::signal::ctrl_c();
    #[cfg(unix)]
    {
        let Ok(mut term) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) else {
            let _ = ctrl_c.await;
            return;
        };
        tokio::select! { _ = ctrl_c => {}, _ = term.recv() => {} }
    }
    #[cfg(not(unix))]
    let _ = ctrl_c.await;
}
