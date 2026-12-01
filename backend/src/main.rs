// Outbound HTTP clients are built only in `aperture::egress` (see clippy.toml).
#![deny(clippy::disallowed_methods)]

use std::{net::SocketAddr, sync::Arc, time::Duration};

use anyhow::Context;
use aperture::{AppState, build_router, config::Config, mqtt, settings::KvStore};
use sqlx::postgres::PgPoolOptions;
use tracing_subscriber::{EnvFilter, fmt};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    fmt()
        .with_env_filter(EnvFilter::try_from_env("RUST_LOG").unwrap_or_else(|_| EnvFilter::new("info,tower_http=info,sqlx=warn")))
        .with_ansi(std::io::IsTerminal::is_terminal(&std::io::stderr()))
        .with_writer(std::io::stderr)
        .init();

    let cfg = Config::from_env()?;
    // Ultra Secure Mode (APERTURE_ULTRA_SECURE=on): internet off and locked, controls off.
    if aperture::egress::init_ultra_secure_from_env() {
        tracing::warn!("Ultra Secure Mode is on (APERTURE_ULTRA_SECURE): no vehicle controls, no internet access");
    }
    // Refuse to start if the compiled-in allowlist does not match the build fingerprint.
    let fingerprint = aperture::egress::verify_fingerprint()?;
    tracing::info!("egress policy fingerprint: {fingerprint}");
    aperture::egress::init_from_env()?;
    tracing::info!(
        bind = %cfg.bind,
        auth = cfg.auth.as_str(),
        db = %cfg.db_display,
        mqtt = cfg.mqtt.as_ref().map(|m| m.host.as_str()).unwrap_or("<disabled>"),
        "starting aperture {}",
        env!("CARGO_PKG_VERSION")
    );

    aperture::control::log_startup(&cfg);
    // Car control on: TESLAMATEAPI_URL must be a private Docker-network service.
    aperture::control::validate_startup(&cfg).await?;

    let pool = cfg.db.clone().map(|opts| {
        let opts = opts
            .application_name("aperture")
            .options([("statement_timeout", "60s")]);
        PgPoolOptions::new()
            .max_connections(5)
            .acquire_timeout(Duration::from_secs(5))
            .connect_lazy_with(opts)
    });
    if let Some(p) = &pool
        && let Err(e) = sqlx::query("SELECT 1").execute(p).await
    {
        tracing::warn!(error = %e, "database not reachable at startup; will retry on demand");
    }

    let kv = KvStore::init(pool.clone(), cfg.no_migrate).await;
    let live = Arc::new(mqtt::LiveHub::new());
    let mqtt_task = cfg.mqtt.clone().map(|m| tokio::spawn(mqtt::run(m, live.clone())));
    if mqtt_task.is_none() {
        tracing::warn!("MQTT_HOST not set; live state comes from the database only");
    }

    let bind = cfg.bind;
    let state = AppState::new(cfg, pool.clone(), live, kv);
    // Settings → Privacy & Security: Ultra Secure Mode, Internet Access, Vehicle Controls.
    aperture::ultra_secure::SecurityState::load_and_apply(&state.kv).await;
    // Only the AI provider selected for Ion (if it is enabled) may be contacted.
    aperture::ai::sync_egress(&aperture::ai::settings::AiSettings::load(&state.kv).await);
    // NHTSA lookups (opt-in): blocked by the guard unless enabled in Settings.
    aperture::vehicle::settings::VehicleSettings::load_synced(&state.kv).await;
    // EIA fuel prices / ECB exchange rates: reachable only while enabled in settings.
    aperture::fuel::sync_egress(&aperture::insights::InsightSettings::load(&state.kv).await);
    // Tesla Fleet connection: only the provider selected in Settings (none by default).
    aperture::fleet::settings::FleetSettings::load_synced(&state.kv).await;
    aperture::egress::log_startup(&state);
    if let Some(cf) = state.cf.clone() {
        // Warm the Cloudflare Access key cache (only in this mode).
        tokio::spawn(async move { cf.jwks.refresh().await });
    }
    let dcfc_task = tokio::spawn(aperture::dcfc::run_background(state.clone()));
    let fuel_task = tokio::spawn(aperture::fuel::run_background(state.clone()));
    // Notifications: watches live state; sends only when enabled and a URL is configured.
    let notify_task = tokio::spawn(aperture::notify::run_background(state.clone()));
    // Time-of-use schedules: prices new sessions in geofences with an enabled schedule (DB only, no network).
    let tariff_task = tokio::spawn(aperture::tariff::store::run_background(state.clone()));
    // Tesla Fleet: charging history + FSD history, and the FSD stream while a car is driving.
    let fleet_task = tokio::spawn(aperture::fleet::run_background(state.clone()));
    let fsd_task = tokio::spawn(aperture::fleet::run_fsd_stream(state.clone()));
    // Smart-charging automation: only exists with car control compiled in and enabled.
    #[cfg(feature = "car-control")]
    let smart_task = aperture::smart_charge::scheduler::spawn(state.clone());
    let app = build_router(state);
    let listener = tokio::net::TcpListener::bind(bind).await.with_context(|| format!("binding {bind}"))?;
    tracing::info!("listening on http://{bind}");
    // Connect info gives the auth layer the socket peer (trusted-proxy checks).
    axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>())
        .with_graceful_shutdown(shutdown())
        .await?;

    dcfc_task.abort();
    fuel_task.abort();
    notify_task.abort();
    tariff_task.abort();
    fleet_task.abort();
    fsd_task.abort();
    #[cfg(feature = "car-control")]
    if let Some(t) = smart_task {
        t.abort();
    }
    if let Some(t) = mqtt_task {
        t.abort();
    }
    if let Some(p) = pool {
        p.close().await;
    }
    tracing::info!("stopped");
    Ok(())
}

async fn shutdown() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let term = async {
        if let Ok(mut s) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            s.recv().await;
        }
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<()>();
    tokio::select! { _ = ctrl_c => {}, _ = term => {} }
}
