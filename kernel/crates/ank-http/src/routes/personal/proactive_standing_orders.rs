use crate::citadel::CitadelAuthenticated;
use crate::error::AegisHttpError;
use crate::state::AppState;
use ank_core::enclave::{AnticipatoryMode, AnticipatoryThresholds, TenantDB};
use axum::{
    extract::{Path, State},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};

// ── CORE-471 (EPIC 70): Standing Orders, Radar y umbrales por tenant ───────

const ALLOWED_TRIGGER_KINDS: &[&str] = &[
    "log_expense",
    "create_reminder",
    "reschedule_reminder",
    "track_open_loop",
    "pre_meeting_prep",
    "vip_quiet_hours_override",
];

fn settings_json(mode: AnticipatoryMode, thresholds: &AnticipatoryThresholds) -> Value {
    json!({
        "mode": mode.as_str(),
        "thresholds": {
            "min_ambient_score": thresholds.min_ambient_score,
            "min_contextual_score": thresholds.min_contextual_score,
            "min_push_score": thresholds.min_push_score,
        }
    })
}

pub(super) async fn list_standing_orders(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
) -> Result<Json<Value>, AegisHttpError> {
    let (orders, settings) = TenantDB::with_async(auth.tenant_id, auth.session_key_hash, |db| {
        let orders = db.list_standing_orders(true)?;
        let settings = db.get_anticipatory_settings()?;
        Ok((orders, settings))
    })
    .await
    .map_err(|e| AegisHttpError::Kernel(e.to_string()))?;

    Ok(Json(json!({
        "standing_orders": orders,
        "settings": settings_json(settings.mode, &settings.thresholds),
    })))
}

#[derive(Debug, Deserialize)]
pub struct StandingOrderRequest {
    pub name: String,
    pub trigger_kind: String,
    #[serde(default)]
    pub conditions: Option<Value>,
    #[serde(default)]
    pub mode: Option<String>,
    #[serde(default)]
    pub enabled: Option<bool>,
}

pub(super) async fn create_standing_order(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
    Json(body): Json<StandingOrderRequest>,
) -> Result<Json<Value>, AegisHttpError> {
    let trigger = body.trigger_kind.trim().to_lowercase();
    if !ALLOWED_TRIGGER_KINDS.contains(&trigger.as_str()) {
        return Err(AegisHttpError::BadRequest(format!(
            "trigger_kind no soportado: {}",
            trigger
        )));
    }
    let name = body.name.trim().to_string();
    if name.is_empty() {
        return Err(AegisHttpError::BadRequest(
            "La orden permanente requiere un nombre".to_string(),
        ));
    }
    let mode = body
        .mode
        .unwrap_or_else(|| "auto_execute_with_undo".to_string())
        .trim()
        .to_lowercase();
    if !ank_core::enclave::STANDING_ORDER_MODES.contains(&mode.as_str()) {
        return Err(AegisHttpError::BadRequest(format!(
            "Modo de orden permanente inválido: {}",
            mode
        )));
    }
    let conditions = body.conditions.unwrap_or_else(|| json!({}));
    if !conditions.is_object() {
        return Err(AegisHttpError::BadRequest(
            "conditions debe ser un objeto JSON".to_string(),
        ));
    }
    let enabled = body.enabled.unwrap_or(true);
    let now = chrono::Utc::now();

    let order = TenantDB::with_async(auth.tenant_id, auth.session_key_hash, move |db| {
        let id = db.create_standing_order(&name, &trigger, &conditions, &mode, enabled, now)?;
        db.get_standing_order(id)
    })
    .await
    .map_err(|e| AegisHttpError::Kernel(e.to_string()))?;

    Ok(Json(json!({
        "success": true,
        "standing_order": order,
    })))
}

#[derive(Debug, Deserialize)]
pub struct StandingOrderToggleRequest {
    pub enabled: bool,
}

pub(super) async fn set_standing_order_enabled(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
    Path(id): Path<i64>,
    Json(body): Json<StandingOrderToggleRequest>,
) -> Result<Json<Value>, AegisHttpError> {
    let now = chrono::Utc::now();
    let order = TenantDB::with_async(auth.tenant_id, auth.session_key_hash, move |db| {
        if !db.set_standing_order_enabled(id, body.enabled, now)? {
            return Ok(None);
        }
        db.get_standing_order(id)
    })
    .await
    .map_err(|e| AegisHttpError::Kernel(e.to_string()))?;

    let Some(order) = order else {
        return Err(AegisHttpError::NotFound(
            "Orden permanente no encontrada".to_string(),
        ));
    };
    Ok(Json(json!({ "success": true, "standing_order": order })))
}

pub(super) async fn delete_standing_order(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
    Path(id): Path<i64>,
) -> Result<Json<Value>, AegisHttpError> {
    let deleted = TenantDB::with_async(auth.tenant_id, auth.session_key_hash, move |db| {
        db.delete_standing_order(id)
    })
    .await
    .map_err(|e| AegisHttpError::Kernel(e.to_string()))?;

    if !deleted {
        return Err(AegisHttpError::NotFound(
            "Orden permanente no encontrada".to_string(),
        ));
    }
    Ok(Json(json!({ "success": true, "id": id })))
}

/// Radar Ambiental: oportunidades activas, Open Loops, órdenes y umbrales.
pub(super) async fn get_anticipatory_radar(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
) -> Result<Json<Value>, AegisHttpError> {
    let (opportunities, open_loops, orders, settings) =
        TenantDB::with_async(auth.tenant_id, auth.session_key_hash, |db| {
            let opportunities = db.list_opportunities_since(0, 100)?;
            let open_loops = db.list_open_loops(50)?;
            let orders = db.list_standing_orders(true)?;
            let settings = db.get_anticipatory_settings()?;
            Ok((opportunities, open_loops, orders, settings))
        })
        .await
        .map_err(|e| AegisHttpError::Kernel(e.to_string()))?;

    Ok(Json(json!({
        "opportunities": opportunities,
        "open_loops": open_loops,
        "standing_orders": orders,
        "settings": settings_json(settings.mode, &settings.thresholds),
    })))
}

#[derive(Debug, Deserialize)]
pub struct AnticipatorySettingsRequest {
    #[serde(default)]
    pub mode: Option<String>,
    #[serde(default)]
    pub min_ambient_score: Option<f64>,
    #[serde(default)]
    pub min_contextual_score: Option<f64>,
    #[serde(default)]
    pub min_push_score: Option<f64>,
}

pub(super) async fn get_anticipatory_settings(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
) -> Result<Json<Value>, AegisHttpError> {
    let settings = TenantDB::with_async(auth.tenant_id, auth.session_key_hash, |db| {
        db.get_anticipatory_settings()
    })
    .await
    .map_err(|e| AegisHttpError::Kernel(e.to_string()))?;
    Ok(Json(settings_json(settings.mode, &settings.thresholds)))
}

pub(super) async fn update_anticipatory_settings(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
    Json(body): Json<AnticipatorySettingsRequest>,
) -> Result<Json<Value>, AegisHttpError> {
    if let Some(raw_mode) = body.mode.as_deref() {
        let normalized = raw_mode.trim().to_lowercase();
        if !matches!(normalized.as_str(), "off" | "shadow" | "active") {
            return Err(AegisHttpError::BadRequest(format!(
                "anticipatory_mode inválido: {}",
                normalized
            )));
        }
    }
    let settings = TenantDB::with_async(auth.tenant_id, auth.session_key_hash, move |db| {
        let current = db.get_anticipatory_settings()?;
        let mode = body
            .mode
            .as_deref()
            .map(AnticipatoryMode::from_str_lossy)
            .unwrap_or(current.mode);
        let thresholds = AnticipatoryThresholds {
            min_ambient_score: body
                .min_ambient_score
                .unwrap_or(current.thresholds.min_ambient_score),
            min_contextual_score: body
                .min_contextual_score
                .unwrap_or(current.thresholds.min_contextual_score),
            min_push_score: body
                .min_push_score
                .unwrap_or(current.thresholds.min_push_score),
        }
        .with_safety_floors();
        db.set_anticipatory_settings(mode, &thresholds)?;
        Ok(ank_core::enclave::AnticipatorySettings { mode, thresholds })
    })
    .await
    .map_err(|e| AegisHttpError::Kernel(e.to_string()))?;

    Ok(Json(json!({
        "success": true,
        "settings": settings_json(settings.mode, &settings.thresholds),
    })))
}
