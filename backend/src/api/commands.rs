//! Car command routes (only compiled with `car-control`, only routed when
//! `APERTURE_CAR_CONTROL=on`).

use std::sync::Arc;

use axum::{
    Extension, Json,
    extract::{Path, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::Value;

use super::{ApiJson, ApiQuery, cars::check_car};
use crate::{
    auth::AuthUser,
    control::{CarCommand, CarControl, CommandError, CommandLogEntry, CommandName, CommandResult, ConfirmedBy, UpstreamError},
    error::AppError,
    security,
    state::AppState,
};

fn control(st: &AppState) -> Result<&Arc<CarControl>, AppError> {
    // Unreachable in practice: the routes are only registered when this is Some.
    st.control.as_ref().ok_or_else(|| AppError::not_found("no such endpoint"))
}

#[derive(Deserialize)]
pub struct CommandBody {
    #[serde(default)]
    confirm: Value,
    #[serde(default)]
    params: Option<Value>,
}

fn map_error(e: CommandError) -> Response {
    match e {
        CommandError::NotAllowed(n) => {
            AppError::forbidden("command_not_allowed", format!("{} is not in APERTURE_CAR_COMMANDS", n.as_str())).into_response()
        }
        CommandError::RateLimited { retry_after } => {
            let secs = retry_after.as_secs_f64().ceil().max(1.0) as u64;
            let mut r = AppError::new(
                StatusCode::TOO_MANY_REQUESTS,
                "rate_limited",
                format!("one command per car every 3 s; retry in {secs} s"),
            )
            .into_response();
            r.headers_mut().insert(header::RETRY_AFTER, HeaderValue::from(secs));
            r
        }
        CommandError::AuditUnavailable => AppError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "audit_unavailable",
            "the command audit log could not be written, so nothing was sent",
        )
        .into_response(),
        CommandError::Blocked(b) => AppError::new(StatusCode::CONFLICT, "vehicle_controls_blocked", b.message()).into_response(),
        CommandError::Upstream(u) => {
            let status = if u == UpstreamError::Timeout { StatusCode::GATEWAY_TIMEOUT } else { StatusCode::BAD_GATEWAY };
            AppError::new(status, u.code(), u.to_string()).into_response()
        }
    }
}

#[allow(clippy::result_large_err)] // axum handler: the error is the HTTP response
pub async fn execute(
    State(st): State<AppState>,
    Extension(user): Extension<AuthUser>,
    headers: HeaderMap,
    Path((id, command)): Path<(String, String)>,
    ApiJson(body): ApiJson<CommandBody>,
) -> Result<Json<CommandResult>, Response> {
    // Defence in depth: the global CSRF guard already enforces this.
    if !security::csrf_ok(&axum::http::Method::POST, &headers) {
        return Err(AppError::forbidden("csrf", "missing X-Aperture: 1 header").into_response());
    }
    let cc = control(&st).map_err(IntoResponse::into_response)?;
    // Ultra Secure Mode / Vehicle Controls switch: refuse before anything else is looked at.
    crate::control::check_runtime().map_err(|b| map_error(CommandError::Blocked(b)))?;
    let car_id: i64 = id.parse().map_err(|_| AppError::bad_request("id must be an integer").into_response())?;
    let name = CommandName::parse(&command)
        .ok_or_else(|| AppError::new(StatusCode::NOT_FOUND, "unknown_command", format!("unknown command {command:?}")).into_response())?;
    if !cc.allows(name) {
        return Err(map_error(CommandError::NotAllowed(name)));
    }
    if body.confirm != Value::Bool(true) {
        return Err(AppError::new(
            StatusCode::BAD_REQUEST,
            "confirmation_required",
            "car commands need an explicit \"confirm\": true",
        )
        .into_response());
    }
    let cmd = CarCommand::from_params(name, body.params.as_ref()).map_err(|m| AppError::bad_request(m).into_response())?;
    check_car(&st, car_id).await.map_err(IntoResponse::into_response)?;
    let by = ConfirmedBy { user: user.0, via: "ui" };
    cc.execute(car_id, cmd, by).await.map(Json).map_err(map_error)
}

#[derive(Deserialize, Default)]
pub struct LogQuery {
    limit: Option<i64>,
    car_id: Option<i64>,
}

pub async fn log(State(st): State<AppState>, ApiQuery(q): ApiQuery<LogQuery>) -> Result<Json<Vec<CommandLogEntry>>, AppError> {
    let cc = control(&st)?;
    let limit = match q.limit {
        None => 50,
        Some(l) if (1..=500).contains(&l) => l,
        Some(_) => return Err(AppError::bad_request("limit must be 1..500")),
    };
    Ok(Json(cc.history(q.car_id, limit).await?))
}
