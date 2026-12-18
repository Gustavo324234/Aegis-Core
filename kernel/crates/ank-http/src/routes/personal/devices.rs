use crate::citadel::CitadelAuthenticated;
use crate::error::AegisHttpError;
use crate::state::AppState;
use ank_core::enclave::TenantDB;
use axum::{
    extract::{Path, State},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Debug, Deserialize)]
pub struct RegisterPushTokenRequest {
    pub device_id: String,
    pub platform: String,
    pub push_token: String,
    #[serde(default)]
    pub app_version: String,
}

pub(super) async fn register_push_token(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
    Json(body): Json<RegisterPushTokenRequest>,
) -> Result<Json<Value>, AegisHttpError> {
    let device_id = body.device_id.trim().to_string();
    let platform = body.platform.trim().to_ascii_lowercase();
    let push_token = body.push_token.trim().to_string();
    let app_version = body.app_version.trim().to_string();

    if device_id.is_empty() || device_id.len() > 128 {
        return Err(AegisHttpError::BadRequest("Invalid device_id".into()));
    }
    if platform != "android" && platform != "ios" {
        return Err(AegisHttpError::BadRequest(
            "Unsupported push platform (expected android or ios)".into(),
        ));
    }
    if push_token.is_empty() || push_token.len() > 4096 {
        return Err(AegisHttpError::BadRequest("Invalid push_token".into()));
    }

    let dev_clone = device_id.clone();
    TenantDB::with_async(auth.tenant_id, auth.session_key_hash, move |db| {
        db.upsert_mobile_push_device(&dev_clone, &platform, &push_token, &app_version)
    })
    .await
    .map_err(|e| AegisHttpError::Kernel(e.to_string()))?;

    Ok(Json(json!({
        "registered": true,
        "device_id": device_id,
    })))
}

pub(super) async fn revoke_push_token(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
    Path(device_id): Path<String>,
) -> Result<Json<Value>, AegisHttpError> {
    let dev = device_id.trim().to_string();
    if dev.is_empty() {
        return Err(AegisHttpError::BadRequest("Missing device_id".into()));
    }

    let revoked = TenantDB::with_async(auth.tenant_id, auth.session_key_hash, move |db| {
        db.revoke_mobile_push_device(&dev)
    })
    .await
    .map_err(|e| AegisHttpError::Kernel(e.to_string()))?;

    Ok(Json(json!({
        "revoked": revoked,
        "device_id": device_id,
    })))
}
