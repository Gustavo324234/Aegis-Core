use crate::citadel::CitadelAuthenticated;
use crate::error::AegisHttpError;
use crate::state::AppState;
use ank_core::enclave::TenantDB;
use axum::{
    extract::{Path, State},
    routing::{delete, get, post},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/policies", get(list_policies).post(upsert_policy))
        .route(
            "/credentials",
            get(list_credentials).post(upsert_credential),
        )
        .route("/credentials/:domain", delete(delete_credential))
        .route("/watchers", get(list_watchers))
        .route("/watchers/:id", delete(delete_watcher))
        .route("/navigate", post(navigate_as_user))
}

#[derive(Deserialize)]
pub struct PolicyBody {
    pub domain: String,
    pub trust_level: String,
}

#[derive(Deserialize)]
pub struct CredentialBody {
    pub domain: String,
    pub username: String,
    pub secret: String,
}

#[derive(Deserialize)]
pub struct NavigateBody {
    pub url: String,
}

async fn list_policies(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
) -> Result<Json<Value>, AegisHttpError> {
    let policies = TenantDB::with_async(auth.tenant_id, auth.session_key_hash, |db| {
        db.list_browser_domain_policies()
    })
    .await
    .map_err(AegisHttpError::Internal)?;
    Ok(Json(json!({ "policies": policies })))
}

async fn upsert_policy(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
    Json(body): Json<PolicyBody>,
) -> Result<Json<Value>, AegisHttpError> {
    TenantDB::with_async(auth.tenant_id, auth.session_key_hash, move |db| {
        db.set_browser_domain_policy(&body.domain, &body.trust_level)
    })
    .await
    .map_err(|e| AegisHttpError::BadRequest(e.to_string()))?;
    Ok(Json(json!({ "success": true })))
}

/// Never returns plaintext secrets — only `domain`, `username`, `updated_at`.
async fn list_credentials(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
) -> Result<Json<Value>, AegisHttpError> {
    let credentials = TenantDB::with_async(auth.tenant_id, auth.session_key_hash, |db| {
        db.list_site_credentials()
    })
    .await
    .map_err(AegisHttpError::Internal)?;
    Ok(Json(json!({ "credentials": credentials })))
}

async fn upsert_credential(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
    Json(body): Json<CredentialBody>,
) -> Result<Json<Value>, AegisHttpError> {
    TenantDB::with_async(auth.tenant_id, auth.session_key_hash, move |db| {
        db.upsert_site_credential(&body.domain, &body.username, &body.secret)
    })
    .await
    .map_err(|e| AegisHttpError::BadRequest(e.to_string()))?;
    Ok(Json(json!({ "success": true })))
}

async fn delete_credential(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
    Path(domain): Path<String>,
) -> Result<Json<Value>, AegisHttpError> {
    let removed = TenantDB::with_async(auth.tenant_id, auth.session_key_hash, move |db| {
        db.delete_site_credential(&domain)
    })
    .await
    .map_err(AegisHttpError::Internal)?;
    Ok(Json(json!({ "success": true, "removed": removed })))
}

async fn list_watchers(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
) -> Result<Json<Value>, AegisHttpError> {
    let watchers = TenantDB::with_async(auth.tenant_id, auth.session_key_hash, |db| {
        db.list_web_watchers(50)
    })
    .await
    .map_err(AegisHttpError::Internal)?;
    Ok(Json(json!({ "watchers": watchers })))
}

async fn delete_watcher(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
    Path(id): Path<i64>,
) -> Result<Json<Value>, AegisHttpError> {
    let removed = TenantDB::with_async(auth.tenant_id, auth.session_key_hash, move |db| {
        db.delete_web_watcher(id)
    })
    .await
    .map_err(AegisHttpError::Internal)?;
    Ok(Json(json!({ "success": true, "removed": removed })))
}

async fn navigate_as_user(
    State(state): State<AppState>,
    auth: CitadelAuthenticated,
    Json(body): Json<NavigateBody>,
) -> Result<Json<Value>, AegisHttpError> {
    crate::routes::engine::validate_engine_api_url(&body.url, auth.is_master)?;
    let snapshot = state
        .browser
        .open_and_inspect(&auth.tenant_id, &body.url, None, true)
        .await
        .map_err(|e| AegisHttpError::BadRequest(e.to_string()))?;
    state
        .browser
        .start_screencast_if_needed(&auth.tenant_id)
        .await;
    Ok(Json(json!({ "success": true, "snapshot": snapshot })))
}
