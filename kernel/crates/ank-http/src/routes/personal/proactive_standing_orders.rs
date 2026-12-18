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

// ── CORE-472: Radar consolidado para la UI web y móvil ─────────────────────

pub(super) fn composite_plan_from_payload(payload: &Value) -> Option<Value> {
    if let Some(plan) = payload.get("composite_plan") {
        if plan
            .get("steps")
            .map(|steps| steps.is_array())
            .unwrap_or(false)
        {
            return Some(plan.clone());
        }
    }
    payload
        .get("steps")
        .and_then(|steps| steps.as_array())
        .map(|steps| json!({ "steps": steps }))
}

fn opportunity_title(opp: &Value, key: &str) -> String {
    opp.get(key)
        .and_then(|value| value.as_str())
        .unwrap_or_default()
        .to_string()
}

fn opportunity_expired(opp: &Value, now: chrono::DateTime<chrono::Utc>) -> bool {
    opp.get("expires_at")
        .and_then(|value| value.as_str())
        .and_then(ank_core::enclave::parse_db_datetime)
        .map(|expires| expires <= now)
        .unwrap_or(false)
}

pub(super) fn radar_action_item(opp: &Value, now: chrono::DateTime<chrono::Utc>) -> Value {
    let payload = opp.get("payload").cloned().unwrap_or_else(|| json!({}));
    let composite_plan = composite_plan_from_payload(&payload);
    let mut sources: Vec<Value> = Vec::new();
    if let Some(list) = payload.get("sources").and_then(|value| value.as_array()) {
        sources.extend(list.iter().cloned());
    }
    if sources.is_empty() {
        if let Some(sensor) = payload
            .get("source_sensor")
            .and_then(|value| value.as_str())
        {
            sources.push(json!(sensor));
        } else if let Some(corr) = opp.get("correlation_id").and_then(|value| value.as_str()) {
            sources.push(json!(corr));
        }
    }
    json!({
        "id": opp.get("id").cloned().unwrap_or(Value::Null),
        "kind": opportunity_title(opp, "kind"),
        "title": opportunity_title(opp, "title"),
        "rationale": opportunity_title(opp, "rationale"),
        "status": opportunity_title(opp, "status"),
        "score": opp.get("score").cloned().unwrap_or(json!(0.0)),
        "delivery_tier": opportunity_title(opp, "delivery_tier"),
        "expires_at": opp.get("expires_at").cloned().unwrap_or(Value::Null),
        "expired": opportunity_expired(opp, now),
        "proposal_id": opp.get("proposal_id").cloned().unwrap_or(Value::Null),
        "composite_plan": composite_plan,
        "payload": payload,
        "sources": sources,
    })
}

pub(super) fn radar_resolved_item(opp: &Value, undo: Option<&Value>) -> Value {
    let undo_id = opp.get("undo_id").cloned().unwrap_or(Value::Null);
    let undo_status = undo
        .and_then(|entry| entry.get("status"))
        .and_then(|value| value.as_str())
        .unwrap_or("none");
    let undo_expires_at = undo
        .and_then(|entry| entry.get("expires_at"))
        .cloned()
        .unwrap_or(Value::Null);
    json!({
        "id": opp.get("id").cloned().unwrap_or(Value::Null),
        "kind": opportunity_title(opp, "kind"),
        "title": opportunity_title(opp, "title"),
        "rationale": opportunity_title(opp, "rationale"),
        "status": opportunity_title(opp, "status"),
        "updated_at": opportunity_title(opp, "updated_at"),
        "undo_id": undo_id,
        "undo_status": undo_status,
        "undo_expires_at": undo_expires_at,
        "reversible": undo_status == "available",
    })
}

pub(super) fn standing_orders_summary(orders: &[Value]) -> Value {
    let total_count = orders.len();
    let active_count = orders
        .iter()
        .filter(|order| {
            order
                .get("enabled")
                .and_then(|value| value.as_bool())
                .unwrap_or(false)
        })
        .count();
    let paused: Vec<Value> = orders
        .iter()
        .filter(|order| {
            order
                .get("paused_reason")
                .and_then(|value| value.as_str())
                .is_some()
        })
        .map(|order| {
            json!({
                "id": order.get("id").cloned().unwrap_or(Value::Null),
                "name": opportunity_title(order, "name"),
                "paused_reason": order.get("paused_reason").cloned().unwrap_or(Value::Null),
            })
        })
        .collect();
    let paused_count = paused.len();
    json!({
        "active_count": active_count,
        "total_count": total_count,
        "paused_count": paused_count,
        "paused_by_undo": paused_count > 0,
        "paused_orders": paused,
    })
}

fn radar_delivery_tier(opp: &Value) -> &str {
    opp.get("delivery_tier")
        .and_then(|value| value.as_str())
        .unwrap_or_default()
}

fn radar_status(opp: &Value) -> &str {
    opp.get("status")
        .and_then(|value| value.as_str())
        .unwrap_or_default()
}

/// Radar consolidado: acción requerida, resuelto por Aegis, briefings
/// ambientales y resumen de Standing Orders, todo aislado por tenant.
pub(super) async fn get_anticipatory_radar(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
) -> Result<Json<Value>, AegisHttpError> {
    let now = chrono::Utc::now();
    let radar_start = std::time::Instant::now();
    let (
        opportunities,
        open_loops,
        orders,
        settings,
        resolved,
        action_required,
        briefings,
        watching,
    ) = TenantDB::with_async(auth.tenant_id, auth.session_key_hash, move |db| {
        let opportunities = db.list_opportunities_since(0, 200)?;
        let open_loops = db.list_open_loops(100)?;
        let orders = db.list_standing_orders(true)?;
        let settings = db.get_anticipatory_settings()?;

        // Carga en lote las entradas de undo (evita N+1).
        let undo_ids: Vec<i64> = opportunities
            .iter()
            .filter(|opp| matches!(radar_status(opp), "auto_executed" | "executed"))
            .filter_map(|opp| opp.get("undo_id").and_then(|value| value.as_i64()))
            .collect();
        let undo_entries = db.get_undo_entries(&undo_ids)?;
        let mut undo_by_id: std::collections::HashMap<i64, Value> =
            std::collections::HashMap::new();
        for entry in undo_entries {
            if let Some(id) = entry.get("id").and_then(|value| value.as_i64()) {
                undo_by_id.insert(id, entry);
            }
        }

        let mut action_required: Vec<Value> = Vec::new();
        let mut resolved: Vec<Value> = Vec::new();
        let mut briefings: Vec<Value> = Vec::new();
        let mut watching: Vec<Value> = Vec::new();

        for opp in &opportunities {
            let status = radar_status(opp);
            let tier = radar_delivery_tier(opp);
            let kind = opportunity_title(opp, "kind");

            if status == "prepared"
                && matches!(tier, "active_push" | "contextual_chat")
                && !opportunity_expired(opp, now)
                && action_required.len() < 30
            {
                action_required.push(radar_action_item(opp, now));
            }

            if matches!(status, "auto_executed" | "executed") && resolved.len() < 30 {
                let undo = opp
                    .get("undo_id")
                    .and_then(|value| value.as_i64())
                    .and_then(|id| undo_by_id.get(&id));
                resolved.push(radar_resolved_item(opp, undo));
            }

            let ambient_tier = tier == "ambient_radar";
            let is_prep = kind == "pre_meeting_prep";
            let active_status = !matches!(status, "executed" | "undone" | "dismissed" | "expired");
            if active_status
                && (ambient_tier || is_prep)
                && !opportunity_expired(opp, now)
                && briefings.len() < 30
            {
                briefings.push(radar_action_item(opp, now));
            } else if status == "observing" && watching.len() < 20 {
                let relevance = opp
                    .get("relevance")
                    .and_then(|value| value.as_f64())
                    .unwrap_or(0.0);
                if relevance >= 0.5 {
                    watching.push(radar_action_item(opp, now));
                }
            }
        }

        Ok((
            opportunities,
            open_loops,
            orders,
            settings,
            resolved,
            action_required,
            briefings,
            watching,
        ))
    })
    .await
    .map_err(|e| {
        tracing::warn!(target = "aegis_radar", error = %e, "radar generation failed");
        AegisHttpError::Kernel(e.to_string())
    })?;

    tracing::info!(
        target = "aegis_radar",
        latency_ms = radar_start.elapsed().as_millis() as u64,
        action_required = action_required.len(),
        resolved = resolved.len(),
        briefings = briefings.len(),
        watching = watching.len(),
        "radar generated"
    );

    let summary = standing_orders_summary(&orders);
    Ok(Json(json!({
        "action_required": action_required,
        "resolved_by_aegis": resolved,
        "ambient_briefings": {
            "briefings": briefings,
            "open_loops": open_loops,
            "watching": watching,
        },
        "standing_orders_summary": summary,
        // Claves previas conservadas para compatibilidad con clientes CORE-471.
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
