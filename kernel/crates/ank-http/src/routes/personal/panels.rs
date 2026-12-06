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
pub struct PanelUpsertRequest {
    pub title: Option<String>,
    pub icon: Option<String>,
    pub spec: Option<Value>,
}

#[derive(Debug, Deserialize)]
pub struct ChecklistToggleRequest {
    pub item_id: String,
    pub done: bool,
}

pub(super) async fn list_panels(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
) -> Result<Json<Value>, AegisHttpError> {
    let panels = TenantDB::with_async(auth.tenant_id, auth.session_key_hash, |db| {
        db.list_hydrated_dashboard_panels()
    })
    .await
    .map_err(AegisHttpError::Internal)?;
    Ok(Json(json!({ "panels": panels })))
}

pub(super) async fn create_panel(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
    Json(body): Json<PanelUpsertRequest>,
) -> Result<Json<Value>, AegisHttpError> {
    let title = body.title.unwrap_or_default();
    let icon = body.icon.unwrap_or_else(|| "Sparkles".to_string());
    let spec = body
        .spec
        .ok_or_else(|| AegisHttpError::BadRequest("Falta 'spec' en el panel".to_string()))?;
    let id = TenantDB::with_async(auth.tenant_id, auth.session_key_hash, move |db| {
        db.create_dashboard_panel(&title, &icon, &spec)
    })
    .await
    .map_err(|e| AegisHttpError::BadRequest(e.to_string()))?;
    Ok(Json(json!({ "success": true, "id": id })))
}

pub(super) async fn update_panel(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
    Path(id): Path<i64>,
    Json(body): Json<PanelUpsertRequest>,
) -> Result<Json<Value>, AegisHttpError> {
    let updated = TenantDB::with_async(auth.tenant_id, auth.session_key_hash, move |db| {
        db.update_dashboard_panel(
            id,
            body.title.as_deref(),
            body.icon.as_deref(),
            body.spec.as_ref(),
        )
    })
    .await
    .map_err(|e| AegisHttpError::BadRequest(e.to_string()))?;
    Ok(Json(json!({ "success": true, "updated": updated })))
}

pub(super) async fn delete_panel(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
    Path(id): Path<i64>,
) -> Result<Json<Value>, AegisHttpError> {
    let deleted = TenantDB::with_async(auth.tenant_id, auth.session_key_hash, move |db| {
        db.delete_dashboard_panel(id)
    })
    .await
    .map_err(AegisHttpError::Internal)?;
    Ok(Json(json!({ "success": true, "deleted": deleted })))
}

pub(super) async fn toggle_panel_checklist(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
    Path(id): Path<i64>,
    Json(body): Json<ChecklistToggleRequest>,
) -> Result<Json<Value>, AegisHttpError> {
    let updated = TenantDB::with_async(auth.tenant_id, auth.session_key_hash, move |db| {
        db.toggle_dashboard_panel_checklist(id, &body.item_id, body.done)
    })
    .await
    .map_err(AegisHttpError::Internal)?;
    Ok(Json(json!({ "success": true, "updated": updated })))
}
