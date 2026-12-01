//! HTTP routes.

mod ai;
mod cars;
mod charges;
#[cfg(feature = "car-control")]
mod commands;
mod dcfc;
mod drives;
mod fleet;
mod geofences;
mod heatmap;
mod insights;
mod misc;
mod notify;
mod parking;
mod range;
mod stream;
mod vehicle;

use axum::{
    Json, Router,
    extract::{FromRequest, FromRequestParts, Request, rejection::JsonRejection},
    http::{HeaderValue, header, request::Parts},
    middleware,
    routing::{get, post},
};
use serde::{Deserialize, de::DeserializeOwned};
use tower_http::{compression::{CompressionLayer, DefaultPredicate}, set_header::SetResponseHeaderLayer, trace::TraceLayer};

use crate::{
    auth, error::AppError, security, state::AppState, static_files, tiles, time::parse_iso,
};

/// JSON body extractor that maps rejections to the API error shape.
pub struct ApiJson<T>(pub T);

impl<S: Send + Sync, T: DeserializeOwned> FromRequest<S> for ApiJson<T> {
    type Rejection = AppError;
    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        match Json::<T>::from_request(req, state).await {
            Ok(Json(v)) => Ok(ApiJson(v)),
            Err(e) => Err(json_rejection(e)),
        }
    }
}

fn json_rejection(e: JsonRejection) -> AppError {
    AppError::new(e.status(), "bad_request", e.body_text())
}

/// Query extractor that maps rejections to the API error shape.
pub struct ApiQuery<T>(pub T);

impl<S: Send + Sync, T: DeserializeOwned> FromRequestParts<S> for ApiQuery<T> {
    type Rejection = AppError;
    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        axum::extract::Query::<T>::from_request_parts(parts, state)
            .await
            .map(|axum::extract::Query(v)| ApiQuery(v))
            .map_err(|e| AppError::bad_request(e.body_text()))
    }
}

/// Path id extractor with a JSON error.
pub struct Id(pub i64);

impl<S: Send + Sync> FromRequestParts<S> for Id {
    type Rejection = AppError;
    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let axum::extract::Path(id) = axum::extract::Path::<i64>::from_request_parts(parts, state)
            .await
            .map_err(|_| AppError::bad_request("id must be an integer"))?;
        Ok(Id(id))
    }
}

#[derive(Deserialize, Default, Debug)]
pub struct RangeQuery {
    pub from: Option<String>,
    pub to: Option<String>,
    pub limit: Option<i64>,
    pub cursor: Option<String>,
    pub geofence_id: Option<i64>,
    pub kind: Option<String>,
    pub bucket: Option<String>,
}

pub type Window = (Option<chrono::DateTime<chrono::Utc>>, Option<chrono::DateTime<chrono::Utc>>);

impl RangeQuery {
    pub fn window(&self) -> Result<Window, AppError> {
        let p = |v: &Option<String>, name: &str| -> Result<_, AppError> {
            v.as_deref()
                .filter(|s| !s.is_empty())
                .map(|s| parse_iso(s).ok_or_else(|| AppError::bad_request(format!("{name} must be ISO-8601"))))
                .transpose()
        };
        Ok((p(&self.from, "from")?, p(&self.to, "to")?))
    }
    pub fn limit(&self) -> Result<i64, AppError> {
        match self.limit {
            None => Ok(50),
            Some(l) if (1..=500).contains(&l) => Ok(l),
            Some(_) => Err(AppError::bad_request("limit must be 1..500")),
        }
    }
}

pub fn build_router(state: AppState) -> Router {
    let public = Router::new()
        .route("/api/v1/health", get(misc::health))
        .route("/api/v1/auth/login", post(auth::login))
        .route("/api/v1/auth/me", get(auth::me))
        .route("/api/v1/auth/logout", post(auth::logout));

    let protected = Router::new()
        .route("/api/v1/settings", get(misc::get_settings).put(misc::put_settings))
        .route("/api/v1/security", get(misc::get_security).put(misc::put_security))
        .route("/api/v1/map/config", get(misc::map_config))
        .route("/api/v1/cars", get(cars::list))
        .route("/api/v1/cars/{id}/state", get(cars::state))
        .route("/api/v1/cars/{id}/summary", get(cars::summary))
        .route("/api/v1/cars/{id}/departure", get(cars::get_departure).put(cars::put_departure))
        .route("/api/v1/cars/{id}/smart-charge", get(cars::get_smart_charge).put(cars::put_smart_charge))
        .route("/api/v1/cars/{id}/drives", get(drives::list))
        .route("/api/v1/cars/{id}/drives/stats", get(drives::stats))
        .route("/api/v1/drives/{id}", get(drives::detail))
        .route("/api/v1/cars/{id}/charges", get(charges::list))
        .route("/api/v1/cars/{id}/charges/stats", get(charges::stats))
        .route("/api/v1/charges/{id}", get(charges::detail).patch(charges::patch))
        .route("/api/v1/charges/{id}/price-suggestion", get(dcfc::get_suggestion))
        .route("/api/v1/charges/{id}/price-suggestion/accept", post(dcfc::accept))
        .route("/api/v1/charges/{id}/price-suggestion/reject", post(dcfc::reject))
        .route("/api/v1/charges/{id}/price-suggestion/undo", post(dcfc::undo))
        .route("/api/v1/integrations/dcfc", get(dcfc::get_settings).put(dcfc::put_settings))
        .route("/api/v1/integrations/dcfc/test", post(dcfc::test))
        .route("/api/v1/integrations/dcfc/status", get(dcfc::status))
        .route("/api/v1/integrations/dcfc/sync", post(dcfc::sync))
        .route("/api/v1/ai/settings", get(ai::get_settings).put(ai::put_settings))
        .route("/api/v1/ai/chat", post(ai::chat))
        .route("/api/v1/ai/conversations", get(ai::list_conversations))
        .route("/api/v1/ai/conversations/{id}", get(ai::get_conversation).delete(ai::delete_conversation))
        .route("/api/v1/ai/proposals", get(ai::list_proposals))
        .route("/api/v1/ai/proposals/{id}/apply", post(ai::apply_proposal))
        .route("/api/v1/ai/proposals/{id}/dismiss", post(ai::dismiss_proposal))
        .route("/api/v1/ai/proposals/{id}/undo", post(ai::undo_proposal))
        .route("/api/v1/ai/audit", get(ai::audit))
        .route("/api/v1/ai/mcp/clients", get(ai::list_clients).post(ai::create_client))
        .route("/api/v1/ai/mcp/clients/{id}", axum::routing::delete(ai::revoke_client))
        .route("/api/v1/geofences", get(geofences::list).post(geofences::create))
        .route("/api/v1/geofences/impact", post(geofences::impact))
        .route("/api/v1/geofences/{id}", axum::routing::put(geofences::update).delete(geofences::delete))
        .route("/api/v1/geofences/{id}/recalculate-costs", post(geofences::recalculate))
        .route(
            "/api/v1/geofences/{id}/tariff",
            get(geofences::get_tariff).put(geofences::put_tariff).delete(geofences::delete_tariff),
        )
        .route("/api/v1/tariffs/preview", post(geofences::preview_tariff))
        .route("/api/v1/cars/{id}/heatmap", get(heatmap::heatmap))
        .route("/api/v1/insights/settings", get(insights::get_settings).put(insights::put_settings))
        .route("/api/v1/insights/fuel", get(insights::get_fuel).put(insights::put_fuel))
        .route("/api/v1/insights/fuel/sync", post(insights::sync_fuel))
        .route("/api/v1/cars/{id}/insights/battery", get(insights::battery))
        .route("/api/v1/cars/{id}/insights/vampire", get(insights::vampire))
        .route("/api/v1/cars/{id}/insights/energy", get(insights::energy))
        .route("/api/v1/cars/{id}/insights/savings", get(insights::savings))
        .route("/api/v1/cars/{id}/insights/recap", get(insights::recap))
        .route("/api/v1/cars/{id}/trips", get(insights::trips))
        .route("/api/v1/trips/{id}", get(insights::trip))
        .route("/api/v1/cars/{id}/vehicle", get(vehicle::report).put(vehicle::put))
        .route("/api/v1/cars/{id}/vehicle/recalls", get(vehicle::recalls))
        .route("/api/v1/vehicle/settings", get(vehicle::get_settings).put(vehicle::put_settings))
        .route("/api/v1/cars/{id}/places/search", get(range::places))
        .route("/api/v1/cars/{id}/range", get(range::predict))
        .route("/api/v1/cars/{id}/parking/stays", get(parking::stays))
        .route("/api/v1/cars/{id}/parking/heatmap", get(parking::heatmap))
        .route("/api/v1/cars/{id}/parking/spots", get(parking::spots))
        .route("/api/v1/parking/settings", get(parking::get_settings).put(parking::put_settings))
        .route("/api/v1/integrations/notifications", get(notify::get_settings).put(notify::put_settings))
        .route("/api/v1/integrations/notifications/test", post(notify::test))
        .route("/api/v1/integrations/tesla", get(fleet::get_settings).put(fleet::put_settings))
        .route("/api/v1/integrations/tesla/test", post(fleet::test))
        .route("/api/v1/integrations/tesla/status", get(fleet::status))
        .route("/api/v1/integrations/tesla/sync", post(fleet::sync))
        .route("/api/v1/integrations/tesla/rematch", post(fleet::rematch))
        .route("/api/v1/integrations/tesla/sessions", get(fleet::sessions))
        .route("/api/v1/drives/{id}/fsd", get(fleet::drive_fsd))
        .route("/api/v1/cars/{id}/insights/fsd", get(fleet::insights_fsd))
        .route("/api/v1/stream", get(stream::stream));

    // Car commands exist only in `car-control` builds, and are only routed when
    // APERTURE_CAR_CONTROL=on built a client. Otherwise these paths are 404.
    #[cfg(feature = "car-control")]
    let protected = if state.control.is_some() {
        protected
            .route("/api/v1/cars/{id}/commands/{command}", post(commands::execute))
            .route("/api/v1/commands/log", get(commands::log))
    } else {
        protected
    };

    let protected = protected
        .route_layer(middleware::from_fn_with_state(state.clone(), auth::require_auth));

    let api = public
        .merge(protected)
        .layer(SetResponseHeaderLayer::if_not_present(header::CACHE_CONTROL, HeaderValue::from_static("no-store")))
        .fallback(static_files::spa)
        // DefaultPredicate never compresses `text/event-stream`, so SSE frames
        // are flushed immediately through Pangolin / Cloudflare.
        .layer(CompressionLayer::new().compress_when(DefaultPredicate::new()));

    // Tiles are not compressed (Range responses must stay byte-exact).
    let tiles = Router::new()
        .route("/tiles/{file}", get(tiles::serve))
        .route_layer(middleware::from_fn_with_state(state.clone(), auth::require_auth));

    // MCP (inbound only): its own guard (enabled? auth layer? bearer token?).
    let mcp = crate::ai::mcp::router(state.clone());
    let mut app = tiles.merge(api).with_state(state).merge(mcp);
    for l in security::header_layers() {
        app = app.layer(l);
    }
    app.layer(middleware::from_fn(security::csrf_guard)).layer(TraceLayer::new_for_http())
}
