//! `/api/v1/ai/*`: Ion settings, chat (SSE), conversations, proposals
//! (apply / dismiss / undo), audit log and MCP clients.
//! Provider API keys are write-only: no response ever contains them.

use std::{convert::Infallible, time::Duration};

use axum::{
    Extension, Json,
    extract::{Path, State},
    http::{HeaderValue, StatusCode, header},
    response::{
        IntoResponse, Response,
        sse::{Event, KeepAlive, Sse},
    },
};
use serde::{Deserialize, Serialize};
use tokio_stream::{StreamExt, wrappers::UnboundedReceiverStream};

use super::{ApiJson, ApiQuery};
use crate::{
    ai::{
        self, agent, mcp, proposals,
        providers::{self, ModelInfo, ProviderId},
        settings::{AiSettings, AiSettingsPatch},
        store,
    },
    auth::AuthUser,
    dcfc::KeySource,
    egress::{self, AiProvider, Purpose},
    error::{ApiResult, AppError},
    secrets_file::SecretsError,
    state::AppState,
};

// ------------------------------------------------------------ settings

#[derive(Serialize)]
pub struct KeyView {
    configured: bool,
    source: Option<KeySource>,
    last4: Option<String>,
}

#[derive(Serialize)]
pub struct ProviderView {
    id: ProviderId,
    label: &'static str,
    /// Fixed host (cloud providers); `null` for Local.
    host: Option<&'static str>,
    key_required: bool,
    key: KeyView,
    /// The model Ion uses with this provider.
    model: String,
    /// Curated models with prices (empty for Local).
    models: &'static [ModelInfo],
    /// Whether `model`'s price is known (else the spend cap cannot count it).
    priced: bool,
}

#[derive(Serialize)]
pub struct AiView {
    enabled: bool,
    provider: ProviderId,
    model: String,
    local_url: Option<String>,
    effort: ai::settings::Effort,
    monthly_cap_usd: f64,
    share_precise_locations: bool,
    mcp_enabled: bool,
    providers: Vec<ProviderView>,
    /// Keys can be saved from Settings (state dir writable).
    keys_writable: bool,
    state_dir: String,
    usage: store::MonthUsage,
}

async fn view(st: &AppState) -> ApiResult<AiView> {
    let s = AiSettings::load(&st.kv).await;
    let secrets = st.secrets.clone();
    let writable = tokio::task::spawn_blocking(move || secrets.is_writable()).await.unwrap_or(false);
    let usage = match &st.db {
        Some(pool) if st.ai.ensure_schema(pool, st.cfg.no_migrate).await => {
            store::month_usage(pool, s.monthly_cap_usd).await.unwrap_or_default()
        }
        _ => store::MonthUsage { month: store::month_of(chrono::Utc::now()), cap_usd: s.monthly_cap_usd, remaining_usd: s.monthly_cap_usd, ..Default::default() },
    };
    let providers = ProviderId::ALL
        .iter()
        .map(|&p| {
            let key = ai::resolve_key(&st.cfg, &st.secrets, p);
            let model = s.model_for(p);
            ProviderView {
                id: p,
                label: p.label(),
                host: p.egress().host(),
                key_required: p.key_required(),
                key: KeyView { configured: key.is_some(), source: key.as_ref().map(|k| k.1), last4: key.as_ref().map(|k| k.0.last4()) },
                priced: providers::price_of(p, &model).is_some(),
                model,
                models: providers::curated(p),
            }
        })
        .collect();
    Ok(AiView {
        enabled: s.enabled,
        provider: s.provider,
        model: s.model(),
        local_url: s.local_url.clone(),
        effort: s.effort,
        monthly_cap_usd: s.monthly_cap_usd,
        share_precise_locations: s.share_precise_locations,
        mcp_enabled: s.mcp_enabled,
        providers,
        keys_writable: writable,
        state_dir: st.cfg.state_dir.display().to_string(),
        usage,
    })
}

pub async fn get_settings(State(st): State<AppState>) -> ApiResult<Json<AiView>> {
    Ok(Json(view(&st).await?))
}

pub async fn put_settings(State(st): State<AppState>, ApiJson(p): ApiJson<AiSettingsPatch>) -> ApiResult<Json<AiView>> {
    AiSettings::validate(&p).map_err(AppError::bad_request)?;
    let clear = p.clear_key == Some(true);
    let mut s = AiSettings::load(&st.kv).await;
    let key_provider = p.provider.unwrap_or(s.provider);
    if let Some(u) = p.local_url.as_deref().map(str::trim).filter(|u| !u.is_empty()) {
        // The local model server must be on the internal network (egress policy).
        egress::validate_internal_url(Purpose::AiProvider(AiProvider::Local), u).await?;
    }
    if p.api_key.is_some() || clear {
        let var = key_provider.key_var();
        if st.cfg.ai_keys.contains_key(var) {
            return Err(AppError::new(StatusCode::CONFLICT, "key_set_via_env", format!("The API key is set via the {var} environment variable")));
        }
        let value = p.api_key.as_deref().map(str::trim).map(str::to_string);
        let secrets = st.secrets.clone();
        let res = tokio::task::spawn_blocking(move || secrets.set(var, value.as_deref()))
            .await
            .map_err(|_| AppError::internal("internal error"))?;
        match res {
            Ok(()) => {}
            Err(SecretsError::NotWritable) => {
                return Err(AppError::new(
                    StatusCode::CONFLICT,
                    "state_not_writable",
                    format!("Mount a volume at {} to save keys from Settings, or set {var}", st.cfg.state_dir.display()),
                ));
            }
            Err(SecretsError::Invalid(m)) => return Err(AppError::bad_request(m)),
            Err(e) => return Err(crate::secrets_file::encryption_error(&e).unwrap_or_else(|| AppError::internal("internal error"))),
        }
        tracing::info!(provider = key_provider.as_str(), action = if clear { "cleared" } else { "saved" }, "AI provider key updated in secrets.age");
    }
    s.apply(&p);
    s.save(&st.kv).await;
    ai::sync_egress(&s);
    Ok(Json(view(&st).await?))
}

// ------------------------------------------------------------ chat

async fn ready(st: &AppState) -> ApiResult<&sqlx::PgPool> {
    let pool = st.pool()?;
    if !st.ai.ensure_schema(pool, st.cfg.no_migrate).await {
        return Err(AppError::new(StatusCode::SERVICE_UNAVAILABLE, "ai_storage_unavailable", "AI tables are not available"));
    }
    Ok(pool)
}

pub async fn chat(State(st): State<AppState>, ApiJson(input): ApiJson<agent::ChatInput>) -> ApiResult<Response> {
    let prepared = agent::prepare(&st, input).await?;
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    // The loop keeps running (and storing) even if the browser goes away.
    tokio::spawn(agent::run(st.clone(), prepared, tx));
    let stream = UnboundedReceiverStream::new(rx).map(|e| {
        let data = serde_json::to_string(&e).unwrap_or_else(|_| "{}".into());
        Ok::<_, Infallible>(Event::default().event(e.name()).data(data))
    });
    let mut resp = Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(15))).into_response();
    resp.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    resp.headers_mut().insert("x-accel-buffering", HeaderValue::from_static("no"));
    Ok(resp)
}

// ------------------------------------------------------------ conversations

pub async fn list_conversations(State(st): State<AppState>) -> ApiResult<Json<Vec<store::Conversation>>> {
    let pool = ready(&st).await?;
    Ok(Json(crate::ai::history::History::of(&st, pool).list(50).await?))
}

#[derive(Serialize)]
pub struct ConversationDetail {
    conversation: store::Conversation,
    messages: Vec<agent::MessageView>,
}

pub async fn get_conversation(State(st): State<AppState>, Path(id): Path<String>) -> ApiResult<Json<ConversationDetail>> {
    let pool = ready(&st).await?;
    let hist = crate::ai::history::History::of(&st, pool);
    let conversation = hist.get(&id).await?.ok_or_else(|| AppError::not_found("no such conversation"))?;
    let msgs = hist.messages(&id).await?;
    let props = store::list_proposals(pool, None, Some(&id), 500).await?;
    Ok(Json(ConversationDetail { messages: agent::view_messages(&st, &msgs, &props), conversation }))
}

pub async fn delete_conversation(State(st): State<AppState>, Path(id): Path<String>) -> ApiResult<StatusCode> {
    let pool = ready(&st).await?;
    if crate::ai::history::History::of(&st, pool).delete(&id).await? { Ok(StatusCode::NO_CONTENT) } else { Err(AppError::not_found("no such conversation")) }
}

// ------------------------------------------------------------ proposals

#[derive(Deserialize, Default)]
pub struct ProposalQuery {
    status: Option<String>,
    conversation_id: Option<String>,
}

pub async fn list_proposals(State(st): State<AppState>, ApiQuery(q): ApiQuery<ProposalQuery>) -> ApiResult<Json<Vec<store::ProposalView>>> {
    let pool = ready(&st).await?;
    store::expire_proposals(pool).await?;
    let status = q.status.as_deref().filter(|s| !s.is_empty() && *s != "all");
    if let Some(s) = status
        && !matches!(s, "pending" | "applied" | "dismissed" | "undone" | "expired")
    {
        return Err(AppError::bad_request("unknown status"));
    }
    let rows = store::list_proposals(pool, status, q.conversation_id.as_deref(), 100).await?;
    Ok(Json(rows.iter().map(|r| r.view()).collect()))
}

fn actor(u: &Option<Extension<AuthUser>>) -> Option<String> {
    Some(u.as_ref().and_then(|e| e.0.0.clone()).unwrap_or_else(|| "user".into()))
}

pub async fn apply_proposal(
    State(st): State<AppState>,
    user: Option<Extension<AuthUser>>,
    Path(id): Path<String>,
) -> ApiResult<Json<store::ProposalView>> {
    Ok(Json(proposals::apply(&st, &id, actor(&user).as_deref()).await?))
}

pub async fn dismiss_proposal(
    State(st): State<AppState>,
    user: Option<Extension<AuthUser>>,
    Path(id): Path<String>,
) -> ApiResult<Json<store::ProposalView>> {
    Ok(Json(proposals::dismiss(&st, &id, actor(&user).as_deref()).await?))
}

pub async fn undo_proposal(
    State(st): State<AppState>,
    user: Option<Extension<AuthUser>>,
    Path(id): Path<String>,
) -> ApiResult<Json<store::ProposalView>> {
    Ok(Json(proposals::undo(&st, &id, actor(&user).as_deref()).await?))
}

pub async fn audit(State(st): State<AppState>) -> ApiResult<Json<Vec<store::AuditEntry>>> {
    let pool = ready(&st).await?;
    Ok(Json(store::list_audit(pool, 200).await?))
}

// ------------------------------------------------------------ MCP clients

pub async fn list_clients(State(st): State<AppState>) -> ApiResult<Json<Vec<store::McpClient>>> {
    let pool = ready(&st).await?;
    Ok(Json(store::list_clients(pool).await?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewClient {
    name: String,
}

#[derive(Serialize)]
pub struct ClientCreated {
    client: store::McpClient,
    /// Shown once; only the argon2 hash is stored.
    token: String,
}

pub async fn create_client(State(st): State<AppState>, ApiJson(b): ApiJson<NewClient>) -> ApiResult<(StatusCode, Json<ClientCreated>)> {
    let name = b.name.trim().to_string();
    if name.is_empty() || name.chars().count() > 60 || name.chars().any(char::is_control) {
        return Err(AppError::bad_request("name must be 1..60 characters"));
    }
    let pool = ready(&st).await?;
    let (id, token) = mcp::new_token();
    let t = token.clone();
    let hash = tokio::task::spawn_blocking(move || mcp::hash_token(&t)).await.map_err(|_| AppError::internal("internal error"))?;
    if hash.is_empty() {
        return Err(AppError::internal("could not hash the token"));
    }
    let client = store::insert_client(pool, &id, &name, &hash, &format!("{}{id}", mcp::TOKEN_PREFIX)).await?;
    tracing::info!(client = %name, "MCP client created");
    Ok((StatusCode::CREATED, Json(ClientCreated { client, token })))
}

pub async fn revoke_client(State(st): State<AppState>, Path(id): Path<String>) -> ApiResult<StatusCode> {
    let pool = ready(&st).await?;
    if !store::revoke_client(pool, &id).await? {
        return Err(AppError::not_found("no such active MCP client"));
    }
    st.ai.forget_client(&id);
    tracing::info!(client_id = %id, "MCP client revoked");
    Ok(StatusCode::NO_CONTENT)
}
