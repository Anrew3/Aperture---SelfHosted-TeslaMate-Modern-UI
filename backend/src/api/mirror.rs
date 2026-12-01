//! `/api/v1/mirror*`: the TeslaMateApi mirror data source (docs/API.md "Data source:
//! TeslaMateApi mirror"). The token is never returned (`token_last4` only).

use axum::{Json, extract::State, http::StatusCode, response::IntoResponse};

use crate::{
    error::{ApiResult, AppError},
    mirror::{self, MirrorStatus},
    state::AppState,
};

/// Data source and mirror sync status. Present in both modes; in `teslamate` mode only
/// `source` is meaningful.
#[utoipa::path(get, path = "/api/v1/mirror", tag = "mirror", responses((status = 200, description = "Mirror status", body = MirrorStatus)))]
pub async fn mirror_status(State(st): State<AppState>) -> Json<MirrorStatus> {
    Json(mirror::status(&st).await)
}

/// Starts a sync run now (in the background); 202 with the status. 409 `busy` while a run
/// is active; 404 `not_found` in `teslamate` mode.
#[utoipa::path(
    post,
    path = "/api/v1/mirror/sync",
    tag = "mirror",
    responses(
        (status = 202, description = "Started", body = MirrorStatus),
        (status = 404, description = "Not in teslamateapi mode", body = crate::error::ErrorBody),
        (status = 409, description = "A run is already active", body = crate::error::ErrorBody)
    )
)]
pub async fn mirror_sync(State(st): State<AppState>) -> ApiResult<impl IntoResponse> {
    if !st.mirror.enabled() {
        return Err(AppError::not_found("the TeslaMateApi mirror is not in use (APERTURE_SOURCE=teslamate)"));
    }
    st.pool()?;
    let Some(guard) = st.mirror.try_start() else {
        return Err(AppError::new(StatusCode::CONFLICT, "busy", "a mirror sync is already running"));
    };
    let st2 = st.clone();
    tokio::spawn(async move {
        let _ = mirror::run_locked(&st2, guard).await;
    });
    Ok((StatusCode::ACCEPTED, Json(mirror::status(&st).await)))
}
