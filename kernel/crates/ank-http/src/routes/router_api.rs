use crate::{
    citadel::{CitadelAuthenticated, CitadelError},
    error::AegisHttpError,
    state::AppState,
};
use ank_core::router::key_pool::ApiKeyEntry;
use ank_core::router::syncer;
use axum::{
    extract::{Path, State},
    http::HeaderMap,
    routing::{delete, get, post, put},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use tracing::{info, warn};
use utoipa::ToSchema;

pub mod discovery_handlers;
pub mod modules_handlers;

pub use discovery_handlers::{probe_models, ProbeModelsRequest, ProbeModelsResponse};
pub use modules_handlers::{
    enable_module, execute_module_tool, list_modules, EnableModuleBody, ExecuteToolBody,
    ModuleUiResponse, ModulesListResponse,
};

use discovery_handlers::{auto_discover_models, is_keyless_provider};

fn notify_provider_keys_updated(state: &AppState, tenant_id: &str, scope: &str) {
    let _ = state
        .workspace_events
        .send(ank_core::pr_manager::WorkspaceWsEvent {
            tenant_id: tenant_id.to_string(),
            payload: serde_json::json!({
                "event": "provider_keys_updated",
                "data": { "scope": scope }
            }),
        });
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/keys/global", post(add_global_key))
        .route("/keys/global", get(list_global_keys))
        .route("/keys/global/:id", put(update_global_key))
        .route("/keys/global/:id", delete(delete_global_key))
        .route("/keys/tenant", post(add_tenant_key))
        .route("/keys/tenant", get(list_tenant_keys))
        .route("/keys/tenant/:id", put(update_tenant_key))
        .route("/keys/tenant/:id", delete(delete_tenant_key))
        // CORE-FIX: probe a provider's /models endpoint before the user commits
        // to a key, so the UI can show the actual available list instead of a
        // hand-curated (and inevitably stale) selection.
        .route("/keys/probe-models", post(probe_models))
        .route("/keys/export", post(export_keys))
        .route("/keys/import", post(import_keys))
        .route("/models", get(list_router_models))
        .route("/sync", post(sync_router_catalog))
        .route("/status", get(router_status))
        // CORE-322: routing telemetry — outcomes, open circuits, observed
        // latency and sticky decisions, so the UI can answer "why did the
        // router pick X?" instead of digging through server logs.
        .route("/stats", get(router_stats))
        .route("/v3/inspector", get(router_v3_inspector))
        .route("/v3/feedback", post(submit_router_feedback))
        .route("/v3/harnesses/:id/install", post(install_cli_harness_route))
        .route("/v3/harnesses/:id/login", post(login_cli_harness_route))
        .route("/v3/harnesses/:id/toggle", put(toggle_cli_harness_route))
        .route(
            "/inference-mode",
            get(get_inference_mode).put(set_inference_mode),
        )
        .route("/modules", get(list_modules))
        .route("/modules/:module_id/enable", post(enable_module))
        .route("/modules/:module_id/execute", post(execute_module_tool))
}

#[derive(Deserialize, ToSchema)]
pub struct KeyAddRequest {
    #[schema(example = "openrouter")]
    pub provider: Option<String>,
    /// La api_key es requerida al crear (POST). En edición (PUT), si se omite o
    /// viene vacía se preserva la key almacenada — evita sobrescribirla accidentalmente.
    #[serde(default)]
    #[schema(format = "password")]
    pub api_key: Option<String>,
    #[schema(example = "https://openrouter.ai/api/v1")]
    pub api_url: Option<String>,
    #[schema(example = "production-key-1")]
    pub label: Option<String>,
    #[schema(example = "[\"openai/gpt-4o\"]")]
    pub models: Option<Vec<String>>,
    /// Si true, esta clave usa el nivel gratuito — se usa antes que las claves pagas.
    #[serde(default)]
    pub is_free_tier: Option<bool>,
    /// Si false, esta clave se desactiva para el enrutamiento.
    #[serde(default)]
    pub is_active: Option<bool>,
}

#[derive(Serialize, ToSchema)]
pub struct RouterKeyResponse {
    pub key_id: String,
    pub provider: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub api_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub is_active: bool,
    pub is_free_tier: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_models: Option<Vec<String>>,
}

#[derive(Serialize, ToSchema)]
pub struct GlobalKeysResponse {
    pub keys: Vec<RouterKeyResponse>,
}

#[derive(Serialize, ToSchema)]
pub struct TenantKeysResponse {
    pub keys: Vec<RouterKeyResponse>,
}

#[derive(Serialize, ToSchema)]
pub struct RouterModelsResponse {
    pub models: Vec<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub synced_at: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct SyncResponse {
    pub success: bool,
    pub message: String,
}

#[derive(Serialize, ToSchema)]
pub struct RouterStatusResponse {
    pub status: String,
    pub catalog_syncer: String,
}

async fn require_master_auth(
    state: &AppState,
    headers: &HeaderMap,
) -> Result<String, AegisHttpError> {
    crate::citadel::authenticate_master_headers(state, headers)
        .await
        .map_err(AegisHttpError::Citadel)
}

/// Sincroniza inmediatamente los modelos asociados a una clave recién agregada o editada (CORE-356).
async fn sync_key_models_into_catalog(
    router: &ank_core::router::CognitiveRouter,
    entry: &ApiKeyEntry,
) {
    let catalog = router.catalog_ref();
    if entry.provider == "openrouter" {
        match syncer::sync_openrouter_free_models(&entry.api_key, &catalog).await {
            Ok(n) if n > 0 => info!("CatalogSyncer: added {} free OpenRouter models", n),
            Ok(_) => {}
            Err(e) => warn!(
                "CatalogSyncer: failed to sync OpenRouter free models: {}",
                e
            ),
        }
    } else if let Some(models) = &entry.active_models {
        let n = syncer::register_provider_models(&entry.provider, models, &catalog).await;
        if n > 0 {
            info!(
                "CatalogSyncer: registered {} {} models into catalog",
                n, entry.provider
            );
        }
    }
}

#[utoipa::path(
    post,
    path = "/api/router/keys/global",
    tag = "router",
    request_body = KeyAddRequest,
    responses(
        (status = 200, description = "Key added"),
        (status = 401, description = "Unauthorized")
    ),
    params(
        ("x-citadel-tenant" = String, Header, description = "Admin tenant ID"),
        ("x-citadel-key" = String, Header, description = "Admin session key (plaintext)")
    )
)]
async fn add_global_key(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<KeyAddRequest>,
) -> Result<Json<SyncResponse>, AegisHttpError> {
    require_master_auth(&state, &headers).await?;

    // Al crear (POST), la api_key es obligatoria — salvo para providers locales
    // (ollama, custom) que no necesitan autenticación.
    let provider_raw = req.provider.as_ref().ok_or_else(|| {
        AegisHttpError::BadRequest("provider is required when adding a new key".into())
    })?;

    let api_key = if is_keyless_provider(provider_raw) {
        req.api_key.unwrap_or_default()
    } else {
        req.api_key
            .filter(|k| !k.trim().is_empty())
            .ok_or_else(|| {
                AegisHttpError::BadRequest("api_key is required when adding a new key".into())
            })?
    };

    let active_models = match req.models {
        Some(ms) if !ms.is_empty() => Some(ms),
        _ => {
            let discovered =
                auto_discover_models(provider_raw, req.api_url.as_deref(), &api_key).await;
            if discovered.is_empty() {
                None
            } else {
                Some(discovered)
            }
        }
    };

    let normalized_provider = ank_core::router::normalize_provider_id(provider_raw);
    let detected_free = match req.is_free_tier {
        Some(v) => v,
        None if normalized_provider == "openrouter" => detect_openrouter_is_free_tier(&api_key)
            .await
            .unwrap_or(false),
        None => false,
    };

    let entry = ApiKeyEntry {
        key_id: uuid::Uuid::new_v4().to_string(),
        provider: normalized_provider,
        api_key,
        api_url: req.api_url,
        label: req.label,
        is_active: req.is_active.unwrap_or(true),
        rate_limited_until: None,
        active_models,
        is_free_tier: detected_free,
    };

    let router = state.router.read().await;
    router
        .add_global_key(entry.clone())
        .await
        .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!(e)))?;

    router.invalidate_all_sticky().await;
    sync_key_models_into_catalog(&router, &entry).await;
    notify_provider_keys_updated(&state, "*", "global_key_added");

    Ok(Json(SyncResponse {
        success: true,
        message: "Global key added".to_string(),
    }))
}

#[utoipa::path(
    get,
    path = "/api/router/keys/global",
    tag = "router",
    responses(
        (status = 200, description = "List of global keys", body = GlobalKeysResponse),
        (status = 401, description = "Unauthorized")
    ),
    params(
        ("x-citadel-tenant" = String, Header, description = "Tenant identifier"),
        ("x-citadel-key" = String, Header, description = "Session key (plaintext)")
    )
)]
async fn list_global_keys(
    State(state): State<AppState>,
    _auth: CitadelAuthenticated,
) -> Result<Json<GlobalKeysResponse>, AegisHttpError> {
    let router = state.router.read().await;
    let raw_keys = router.list_global_keys().await;
    let keys: Vec<RouterKeyResponse> = raw_keys
        .into_iter()
        .map(|k| RouterKeyResponse {
            key_id: k.key_id,
            provider: k.provider,
            api_url: k.api_url,
            label: k.label,
            is_active: k.is_active,
            is_free_tier: k.is_free_tier,
            active_models: k.active_models,
        })
        .collect();
    Ok(Json(GlobalKeysResponse { keys }))
}

#[utoipa::path(
    delete,
    path = "/api/router/keys/global/{id}",
    tag = "router",
    responses(
        (status = 200, description = "Key deleted"),
        (status = 401, description = "Unauthorized")
    ),
    params(
        ("id" = String, Path, description = "Key ID to delete"),
        ("x-citadel-tenant" = String, Header, description = "Admin tenant ID"),
        ("x-citadel-key" = String, Header, description = "Admin session key (plaintext)")
    )
)]
async fn delete_global_key(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<SyncResponse>, AegisHttpError> {
    require_master_auth(&state, &headers).await?;

    let router = state.router.read().await;
    router
        .delete_key(&id, None)
        .await
        .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!(e)))?;
    router.invalidate_all_sticky().await;

    Ok(Json(SyncResponse {
        success: true,
        message: "Key deleted".to_string(),
    }))
}

#[utoipa::path(
    post,
    path = "/api/router/keys/tenant",
    tag = "router",
    request_body = KeyAddRequest,
    responses(
        (status = 200, description = "Key added"),
        (status = 401, description = "Unauthorized")
    ),
    params(
        ("x-citadel-tenant" = String, Header, description = "Tenant identifier"),
        ("x-citadel-key" = String, Header, description = "Session key (plaintext)")
    )
)]
async fn add_tenant_key(
    State(state): State<AppState>,
    auth: CitadelAuthenticated,
    Json(req): Json<KeyAddRequest>,
) -> Result<Json<SyncResponse>, AegisHttpError> {
    let provider_raw = req.provider.as_ref().ok_or_else(|| {
        AegisHttpError::BadRequest("provider is required when adding a new key".into())
    })?;

    let api_key = if is_keyless_provider(provider_raw) {
        req.api_key.unwrap_or_default()
    } else {
        req.api_key
            .filter(|k| !k.trim().is_empty())
            .ok_or_else(|| {
                AegisHttpError::BadRequest("api_key is required when adding a new key".into())
            })?
    };

    let active_models = match req.models {
        Some(ms) if !ms.is_empty() => Some(ms),
        _ => {
            let discovered =
                auto_discover_models(provider_raw, req.api_url.as_deref(), &api_key).await;
            if discovered.is_empty() {
                None
            } else {
                Some(discovered)
            }
        }
    };

    let normalized_provider = ank_core::router::normalize_provider_id(provider_raw);
    let detected_free = match req.is_free_tier {
        Some(v) => v,
        None if normalized_provider == "openrouter" => detect_openrouter_is_free_tier(&api_key)
            .await
            .unwrap_or(false),
        None => false,
    };

    let entry = ApiKeyEntry {
        key_id: uuid::Uuid::new_v4().to_string(),
        provider: normalized_provider,
        api_key,
        api_url: req.api_url,
        label: req.label,
        is_active: req.is_active.unwrap_or(true),
        rate_limited_until: None,
        active_models,
        is_free_tier: detected_free,
    };

    let router = state.router.read().await;
    router
        .add_tenant_key(&auth.tenant_id, entry.clone())
        .await
        .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!(e)))?;

    router.invalidate_sticky(&auth.tenant_id).await;
    sync_key_models_into_catalog(&router, &entry).await;
    notify_provider_keys_updated(&state, &auth.tenant_id, "tenant_key_added");

    Ok(Json(SyncResponse {
        success: true,
        message: "Tenant key added".to_string(),
    }))
}

#[utoipa::path(
    get,
    path = "/api/router/keys/tenant",
    tag = "router",
    responses(
        (status = 200, description = "List of tenant keys", body = TenantKeysResponse),
        (status = 401, description = "Unauthorized")
    ),
    params(
        ("x-citadel-tenant" = String, Header, description = "Tenant identifier"),
        ("x-citadel-key" = String, Header, description = "Session key (plaintext)")
    )
)]
async fn list_tenant_keys(
    State(state): State<AppState>,
    auth: CitadelAuthenticated,
) -> Result<Json<TenantKeysResponse>, AegisHttpError> {
    let router = state.router.read().await;
    let raw_keys = router.list_tenant_keys(&auth.tenant_id).await;
    let keys: Vec<RouterKeyResponse> = raw_keys
        .into_iter()
        .map(|k| RouterKeyResponse {
            key_id: k.key_id,
            provider: k.provider,
            api_url: k.api_url,
            label: k.label,
            is_active: k.is_active,
            is_free_tier: k.is_free_tier,
            active_models: k.active_models,
        })
        .collect();
    Ok(Json(TenantKeysResponse { keys }))
}

#[utoipa::path(
    delete,
    path = "/api/router/keys/tenant/{id}",
    tag = "router",
    responses(
        (status = 200, description = "Key deleted"),
        (status = 401, description = "Unauthorized")
    ),
    params(
        ("id" = String, Path, description = "Key ID to delete"),
        ("x-citadel-tenant" = String, Header, description = "Tenant identifier"),
        ("x-citadel-key" = String, Header, description = "Session key (plaintext)")
    )
)]
async fn delete_tenant_key(
    State(state): State<AppState>,
    auth: CitadelAuthenticated,
    Path(id): Path<String>,
) -> Result<Json<SyncResponse>, AegisHttpError> {
    let router = state.router.read().await;
    router
        .delete_key(&id, Some(&auth.tenant_id))
        .await
        .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!(e)))?;
    router.invalidate_sticky(&auth.tenant_id).await;

    Ok(Json(SyncResponse {
        success: true,
        message: "Key deleted".to_string(),
    }))
}

#[utoipa::path(
    get,
    path = "/api/router/models",
    tag = "router",
    responses(
        (status = 200, description = "List of router models", body = RouterModelsResponse),
        (status = 401, description = "Unauthorized")
    ),
    params(
        ("x-citadel-tenant" = String, Header, description = "Tenant identifier"),
        ("x-citadel-key" = String, Header, description = "Session key (plaintext)")
    )
)]
async fn list_router_models(
    State(state): State<AppState>,
    _auth: CitadelAuthenticated,
) -> Result<Json<RouterModelsResponse>, AegisHttpError> {
    let router = state.router.read().await;
    let raw_models = router.list_models_for_catalog().await;
    let synced_at = router.last_synced().await.map(|dt| dt.to_rfc3339());
    let models: Vec<serde_json::Value> = raw_models
        .into_iter()
        .map(|m| {
            serde_json::json!({
                "model_id": m.model_id,
                "display_name": m.display_name,
                "provider": m.provider,
                "context_window": m.context_window,
                "cost_input_per_mtok": m.cost_input_per_mtok,
                "cost_output_per_mtok": m.cost_output_per_mtok,
                "is_local": m.is_local,
                "benchmark_pct": m.benchmark_pct,
                "free_tier_eligible": m.free_tier_eligible,
                "task_scores": {
                    "chat": m.task_scores.chat,
                    "coding": m.task_scores.coding,
                    "planning": m.task_scores.planning,
                    "analysis": m.task_scores.analysis,
                    "summarization": m.task_scores.summarization,
                    "extraction": m.task_scores.extraction,
                },
            })
        })
        .collect();
    Ok(Json(RouterModelsResponse { models, synced_at }))
}

#[utoipa::path(
    post,
    path = "/api/router/sync",
    tag = "router",
    responses(
        (status = 200, description = "Sync triggered", body = SyncResponse),
        (status = 401, description = "Unauthorized")
    ),
    params(
        ("x-citadel-tenant" = String, Header, description = "Admin tenant ID"),
        ("x-citadel-key" = String, Header, description = "Admin session key (plaintext)")
    )
)]
async fn sync_router_catalog(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<SyncResponse>, AegisHttpError> {
    require_master_auth(&state, &headers).await?;
    if let Some(syncer) = &state.catalog_syncer {
        syncer
            .sync_now()
            .await
            .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!("Catalog sync failed: {}", e)))?;
    }
    Ok(Json(SyncResponse {
        success: true,
        message: "Catalog synchronization completed".to_string(),
    }))
}

#[utoipa::path(
    put,
    path = "/api/router/keys/global/{id}",
    tag = "router",
    request_body = KeyAddRequest,
    responses(
        (status = 200, description = "Key updated"),
        (status = 401, description = "Unauthorized")
    ),
    params(
        ("id" = String, Path, description = "Key ID to update"),
        ("x-citadel-tenant" = String, Header, description = "Admin tenant ID"),
        ("x-citadel-key" = String, Header, description = "Admin session key (plaintext)")
    )
)]
async fn update_global_key(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(req): Json<KeyAddRequest>,
) -> Result<Json<SyncResponse>, AegisHttpError> {
    require_master_auth(&state, &headers).await?;

    let router = state.router.read().await;

    let existing_key = router.get_raw_key_by_id(&id, None).await;
    let existing = existing_key
        .as_ref()
        .ok_or_else(|| AegisHttpError::BadRequest(format!("Key '{}' not found", id)))?;

    let provider = match &req.provider {
        Some(p) => ank_core::router::normalize_provider_id(p),
        None => existing.provider.clone(),
    };

    let api_key = match req.api_key.filter(|k| !k.trim().is_empty()) {
        Some(k) => k,
        None => existing.api_key.clone(),
    };

    let entry = ApiKeyEntry {
        key_id: id,
        provider,
        api_key,
        api_url: req.api_url.or(existing.api_url.clone()),
        label: req.label.or(existing.label.clone()),
        is_active: req.is_active.unwrap_or(existing.is_active),
        rate_limited_until: existing.rate_limited_until,
        active_models: req.models.or(existing.active_models.clone()),
        is_free_tier: req.is_free_tier.unwrap_or(existing.is_free_tier),
    };

    router
        .add_global_key(entry.clone())
        .await
        .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!(e)))?;

    router.invalidate_all_sticky().await;
    sync_key_models_into_catalog(&router, &entry).await;
    notify_provider_keys_updated(&state, "*", "global_key_updated");

    Ok(Json(SyncResponse {
        success: true,
        message: "Global key updated".to_string(),
    }))
}

#[utoipa::path(
    put,
    path = "/api/router/keys/tenant/{id}",
    tag = "router",
    request_body = KeyAddRequest,
    responses(
        (status = 200, description = "Key updated"),
        (status = 401, description = "Unauthorized")
    ),
    params(
        ("id" = String, Path, description = "Key ID to update"),
        ("x-citadel-tenant" = String, Header, description = "Tenant identifier"),
        ("x-citadel-key" = String, Header, description = "Session key (plaintext)")
    )
)]
async fn update_tenant_key(
    State(state): State<AppState>,
    auth: CitadelAuthenticated,
    Path(id): Path<String>,
    Json(req): Json<KeyAddRequest>,
) -> Result<Json<SyncResponse>, AegisHttpError> {
    let router = state.router.read().await;

    let existing_key = router.get_raw_key_by_id(&id, Some(&auth.tenant_id)).await;
    let existing = existing_key
        .as_ref()
        .ok_or_else(|| AegisHttpError::BadRequest(format!("Key '{}' not found", id)))?;

    let provider = match &req.provider {
        Some(p) => ank_core::router::normalize_provider_id(p),
        None => existing.provider.clone(),
    };

    let api_key = match req.api_key.filter(|k| !k.trim().is_empty()) {
        Some(k) => k,
        None => existing.api_key.clone(),
    };

    let entry = ApiKeyEntry {
        key_id: id,
        provider,
        api_key,
        api_url: req.api_url.or(existing.api_url.clone()),
        label: req.label.or(existing.label.clone()),
        is_active: req.is_active.unwrap_or(existing.is_active),
        rate_limited_until: existing.rate_limited_until,
        active_models: req.models.or(existing.active_models.clone()),
        is_free_tier: req.is_free_tier.unwrap_or(existing.is_free_tier),
    };

    router
        .add_tenant_key(&auth.tenant_id, entry.clone())
        .await
        .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!(e)))?;

    router.invalidate_sticky(&auth.tenant_id).await;
    sync_key_models_into_catalog(&router, &entry).await;
    notify_provider_keys_updated(&state, &auth.tenant_id, "tenant_key_updated");

    Ok(Json(SyncResponse {
        success: true,
        message: "Tenant key updated".to_string(),
    }))
}

#[utoipa::path(
    get,
    path = "/api/router/status",
    tag = "router",
    responses(
        (status = 200, description = "Router status", body = RouterStatusResponse)
    )
)]
async fn router_status() -> Json<RouterStatusResponse> {
    Json(RouterStatusResponse {
        status: "operational".to_string(),
        catalog_syncer: "active".to_string(),
    })
}

/// CORE-322: routing telemetry for the UI — per-model success/failure
/// outcomes, observed latency, currently-open circuits (with retry
/// countdowns) and the active sticky decisions. Secrets-free by
/// construction (`CognitiveRouter::stats` exposes ids and counters only).
async fn router_stats(
    State(state): State<AppState>,
    _auth: CitadelAuthenticated,
) -> Result<Json<ank_core::router::RouterStats>, AegisHttpError> {
    let router = state.router.read().await;
    Ok(Json(router.stats().await))
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct InferenceModeStatusResponse {
    pub mode: String,
    pub model_pref: String,
    pub local_runtime_healthy: bool,
    pub local_models_count: usize,
    pub local_tool_capable_count: usize,
    pub cloud_models_count: usize,
    pub suggested_action: Option<String>,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct SetInferenceModeRequest {
    pub mode: String,
}

fn normalize_inference_mode_input(raw: &str) -> Option<(&'static str, &'static str)> {
    match raw.trim() {
        "LocalOnly" => Some(("LocalOnly", "LocalOnly")),
        "Hybrid" | "HybridSmart" => Some(("Hybrid", "HybridSmart")),
        "CloudOnly" => Some(("CloudOnly", "CloudOnly")),
        _ => None,
    }
}

async fn build_inference_mode_status(
    state: &AppState,
    model_pref: &str,
) -> InferenceModeStatusResponse {
    let mode = match model_pref {
        "LocalOnly" => "LocalOnly",
        "CloudOnly" => "CloudOnly",
        _ => "Hybrid",
    };

    let router = state.router.read().await;
    let models = router.list_models_for_catalog().await;
    let stats = router.stats().await;
    let open_providers = &stats.open_provider_circuits;

    let local_models: Vec<_> = models.iter().filter(|m| m.is_local).collect();
    let local_models_count = local_models.len();
    let local_tool_capable_count = local_models
        .iter()
        .filter(|m| m.effective_supports_tools())
        .count();
    let cloud_models_count = models.iter().filter(|m| !m.is_local).count();
    let local_runtime_healthy = local_models
        .iter()
        .any(|m| !open_providers.contains_key(m.provider.as_str()));

    let suggested_action = if mode == "LocalOnly" && !local_runtime_healthy {
        Some(
            "Iniciá Ollama o descargá un modelo local, o cambiá a modo Hybrid/CloudOnly."
                .to_string(),
        )
    } else if mode == "Hybrid" && !local_runtime_healthy {
        Some(
            "Runtime local no disponible; el sistema usará fallback automático a Cloud/BYOK."
                .to_string(),
        )
    } else if local_runtime_healthy && local_tool_capable_count == 0 {
        Some("Los modelos locales detectados no confirman soporte de herramientas; los turnos con tools usarán Cloud/BYOK.".to_string())
    } else {
        None
    };

    InferenceModeStatusResponse {
        mode: mode.to_string(),
        model_pref: model_pref.to_string(),
        local_runtime_healthy,
        local_models_count,
        local_tool_capable_count,
        cloud_models_count,
        suggested_action,
    }
}

/// CORE-493: returns the tenant's active inference mode plus live local runtime health.
async fn get_inference_mode(
    State(state): State<AppState>,
    auth: CitadelAuthenticated,
) -> Result<Json<InferenceModeStatusResponse>, AegisHttpError> {
    let model_pref = match state.persistence.get_voice_profile(&auth.tenant_id).await {
        Ok(Some(profile)) => profile.model_pref,
        _ => std::env::var("DEFAULT_MODEL_PREF").unwrap_or_else(|_| "HybridSmart".to_string()),
    };
    Ok(Json(build_inference_mode_status(&state, &model_pref).await))
}

/// CORE-493: persists the tenant's inference mode in VoiceProfile so WS/Router apply it immediately.
async fn set_inference_mode(
    State(state): State<AppState>,
    auth: CitadelAuthenticated,
    Json(req): Json<SetInferenceModeRequest>,
) -> Result<Json<InferenceModeStatusResponse>, AegisHttpError> {
    let Some((_ui_mode, model_pref)) = normalize_inference_mode_input(&req.mode) else {
        return Err(AegisHttpError::BadRequest(format!(
            "Invalid inference mode '{}'. Expected LocalOnly, Hybrid, HybridSmart, or CloudOnly.",
            req.mode
        )));
    };

    let existing = state
        .persistence
        .get_voice_profile(&auth.tenant_id)
        .await
        .unwrap_or(None);

    let profile = match existing {
        Some(mut p) => {
            p.model_pref = model_pref.to_string();
            p
        }
        None => ank_core::scheduler::persistence::VoiceProfile {
            tenant_id: auth.tenant_id.clone(),
            engine_id: "browser".to_string(),
            voice_id: "default".to_string(),
            model_pref: model_pref.to_string(),
            settings_json: "{}".to_string(),
        },
    };

    state
        .persistence
        .update_voice_profile(profile)
        .await
        .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!(e)))?;

    Ok(Json(build_inference_mode_status(&state, model_pref).await))
}

/// Router v3 Phase 5 (`CORE-519`): secrets-free inspector endpoint exposing
/// per-key health/tiers, detected CLI harnesses, and live router telemetry.
async fn router_v3_inspector(
    State(state): State<AppState>,
    auth: CitadelAuthenticated,
) -> Result<Json<ank_core::router::RouterInspectorSnapshot>, AegisHttpError> {
    let router = state.router.read().await;
    Ok(Json(
        router
            .inspector_snapshot(&auth.tenant_id, auth.is_master)
            .await,
    ))
}

#[derive(Deserialize, ToSchema)]
pub struct RouterFeedbackRequest {
    pub model_id: String,
    #[serde(default)]
    pub task_type: Option<String>,
    pub helpful: bool,
}

/// Record explicit user feedback (`👍`/`👎`) for a `(model, task)` decision.
/// Negative feedback penalizes the model's short-term error window and evicts
/// the caller's sticky routing decision so the next turn rotates cleanly.
async fn submit_router_feedback(
    State(state): State<AppState>,
    auth: CitadelAuthenticated,
    Json(req): Json<RouterFeedbackRequest>,
) -> Result<Json<serde_json::Value>, AegisHttpError> {
    let trimmed_model = req.model_id.trim();
    if trimmed_model.is_empty() || trimmed_model.len() > 160 {
        return Err(AegisHttpError::BadRequest(
            "model_id must be 1..=160 characters".to_string(),
        ));
    }

    let task = match req
        .task_type
        .as_deref()
        .map(|s| s.trim().to_ascii_lowercase())
        .as_deref()
    {
        Some("coding") | Some("code") => ank_core::pcb::TaskType::Code,
        Some("planning") => ank_core::pcb::TaskType::Planning,
        Some("analysis") => ank_core::pcb::TaskType::Analysis,
        Some("summarization") => ank_core::pcb::TaskType::Summarization,
        _ => ank_core::pcb::TaskType::Chat,
    };

    let router = state.router.read().await;
    router
        .tracker_ref()
        .record_user_feedback(trimmed_model, task, req.helpful)
        .await;
    if !req.helpful {
        router.invalidate_sticky(&auth.tenant_id).await;
    }

    Ok(Json(serde_json::json!({
        "ok": true,
        "evicted_sticky": !req.helpful
    })))
}

async fn install_cli_harness_route(
    Path(id): Path<String>,
    auth: CitadelAuthenticated,
) -> Result<Json<ank_core::chal::drivers::cli_harness::CliHarnessInstallResult>, AegisHttpError> {
    if !auth.is_master {
        return Err(AegisHttpError::Citadel(
            crate::citadel::CitadelError::Unauthorized,
        ));
    }
    let result = ank_core::chal::drivers::cli_harness::install_cli_harness(&id)
        .await
        .map_err(|msg| {
            if msg.starts_with("Unknown CLI harness") {
                AegisHttpError::BadRequest(msg)
            } else {
                AegisHttpError::Internal(anyhow::anyhow!(msg))
            }
        })?;
    Ok(Json(result))
}

#[derive(Deserialize)]
pub struct ToggleHarnessRequest {
    pub enabled: bool,
}

#[derive(Serialize)]
pub struct ToggleHarnessResponse {
    pub id: String,
    pub enabled: bool,
}

async fn login_cli_harness_route(
    Path(id): Path<String>,
    auth: CitadelAuthenticated,
) -> Result<Json<ank_core::chal::drivers::cli_harness::CliHarnessLoginResult>, AegisHttpError> {
    if !auth.is_master {
        return Err(AegisHttpError::Citadel(
            crate::citadel::CitadelError::Unauthorized,
        ));
    }
    let result = ank_core::chal::drivers::cli_harness::start_cli_harness_login(&id)
        .await
        .map_err(|msg| {
            if msg.starts_with("Unknown CLI harness") || msg.contains("is not installed") {
                AegisHttpError::BadRequest(msg)
            } else {
                AegisHttpError::Internal(anyhow::anyhow!(msg))
            }
        })?;
    Ok(Json(result))
}

async fn toggle_cli_harness_route(
    Path(id): Path<String>,
    auth: CitadelAuthenticated,
    Json(req): Json<ToggleHarnessRequest>,
) -> Result<Json<ToggleHarnessResponse>, AegisHttpError> {
    if !auth.is_master {
        return Err(AegisHttpError::Citadel(
            crate::citadel::CitadelError::Unauthorized,
        ));
    }
    let enabled = ank_core::chal::drivers::cli_harness::set_harness_enabled(&id, req.enabled)
        .map_err(AegisHttpError::BadRequest)?;
    Ok(Json(ToggleHarnessResponse { id, enabled }))
}

#[derive(Deserialize, ToSchema)]
pub struct KeyExportRequest {
    pub password: String,
}

#[derive(Deserialize, ToSchema)]
pub struct KeyImportRequest {
    pub password: String,
    pub salt: String,
    pub nonce: String,
    pub ciphertext: String,
}

#[derive(Serialize, ToSchema)]
pub struct ImportResponse {
    pub success: bool,
    pub count: usize,
}

/// Resuelve si las credenciales en headers corresponden al Master Admin (`Ok(None)`)
/// o a un tenant autenticado (`Ok(Some(tenant_id))`) para operaciones de backup (CORE-356).
async fn resolve_backup_tenant_scope(
    state: &AppState,
    headers: &HeaderMap,
) -> Result<Option<String>, AegisHttpError> {
    let auth = crate::citadel::authenticate_headers(state, headers)
        .await
        .map_err(|e| match e {
            CitadelError::PasswordMustChange => {
                AegisHttpError::Citadel(CitadelError::PasswordMustChange)
            }
            _ => AegisHttpError::Citadel(CitadelError::Unauthorized),
        })?;
    if auth.is_master {
        Ok(None)
    } else {
        Ok(Some(auth.tenant_id))
    }
}

#[utoipa::path(
    post,
    path = "/api/router/keys/export",
    tag = "router",
    request_body = KeyExportRequest,
    responses(
        (status = 200, description = "Keys exported successfully"),
        (status = 401, description = "Unauthorized")
    ),
    params(
        ("x-citadel-tenant" = String, Header, description = "Tenant identifier"),
        ("x-citadel-key" = String, Header, description = "Session key (plaintext)")
    )
)]
async fn export_keys(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<KeyExportRequest>,
) -> Result<Json<ank_core::router::key_pool::EncryptedKeysBackup>, AegisHttpError> {
    let tenant_scope = resolve_backup_tenant_scope(&state, &headers).await?;

    let router = state.router.read().await;
    let backup = router
        .key_pool_ref()
        .export_keys_encrypted(tenant_scope.as_deref(), &req.password)
        .await
        .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!("Export failed: {}", e)))?;

    Ok(Json(backup))
}

#[utoipa::path(
    post,
    path = "/api/router/keys/import",
    tag = "router",
    request_body = KeyImportRequest,
    responses(
        (status = 200, description = "Keys imported successfully"),
        (status = 401, description = "Unauthorized")
    ),
    params(
        ("x-citadel-tenant" = String, Header, description = "Tenant identifier"),
        ("x-citadel-key" = String, Header, description = "Session key (plaintext)")
    )
)]
async fn import_keys(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<KeyImportRequest>,
) -> Result<Json<ImportResponse>, AegisHttpError> {
    let tenant_scope = resolve_backup_tenant_scope(&state, &headers).await?;

    let backup = ank_core::router::key_pool::EncryptedKeysBackup {
        salt: req.salt,
        nonce: req.nonce,
        ciphertext: req.ciphertext,
    };

    let router = state.router.read().await;
    let count = router
        .key_pool_ref()
        .import_keys_encrypted(tenant_scope.as_deref(), &req.password, backup)
        .await
        .map_err(|e| AegisHttpError::BadRequest(format!("Import failed: {}", e)))?;

    match tenant_scope.as_deref() {
        Some(tid) => router.invalidate_sticky(tid).await,
        None => router.invalidate_all_sticky().await,
    }

    if let Some(syncer) = &state.catalog_syncer {
        if let Err(e) = syncer.sync_now().await {
            warn!("Import: catalog sync failed after key import: {}", e);
        }
    }

    notify_provider_keys_updated(
        &state,
        tenant_scope.as_deref().unwrap_or("*"),
        "keys_imported",
    );

    Ok(Json(ImportResponse {
        success: true,
        count,
    }))
}

/// CORE-438: Consulta `/api/v1/auth/key` de OpenRouter para autodetectar si una
/// clave pertenece al tier gratuito (`is_free_tier`) o tiene créditos/billing activo.
async fn detect_openrouter_is_free_tier(api_key: &str) -> Option<bool> {
    if api_key.trim().is_empty() {
        return None;
    }
    let client = reqwest::Client::new();
    let resp = client
        .get("https://openrouter.ai/api/v1/auth/key")
        .bearer_auth(api_key)
        .timeout(std::time::Duration::from_secs(4))
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let body: serde_json::Value = resp.json().await.ok()?;
    body.get("data")
        .and_then(|d| d.get("is_free_tier"))
        .and_then(|v| v.as_bool())
}
