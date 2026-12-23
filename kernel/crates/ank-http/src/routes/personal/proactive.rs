use super::proactive_exec::execute_claimed_proposal_with_override;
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

// ── CORE-440: Modo 24/7, Action Cards y ejecutor determinístico (0 tokens) ──

const DEFAULT_QUIET_START: &str = "23:00";
const DEFAULT_QUIET_END: &str = "08:00";
const DEFAULT_DAILY_LLM_BUDGET: u32 = 30;
const SUPPORTED_PROACTIVE_CHANNELS: &[&str] = &["web", "whatsapp", "telegram", "mobile_push"];

fn default_proactive_settings() -> Value {
    json!({
        "enabled": false,
        "quiet_hours_start": DEFAULT_QUIET_START,
        "quiet_hours_end": DEFAULT_QUIET_END,
        "daily_llm_budget": DEFAULT_DAILY_LLM_BUDGET,
        "preferred_channels": SUPPORTED_PROACTIVE_CHANNELS,
    })
}

fn is_valid_hhmm(value: &str) -> bool {
    let mut parts = value.split(':');
    let (Some(h), Some(m), None) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    let Ok(hour) = h.parse::<u32>() else {
        return false;
    };
    let Ok(minute) = m.parse::<u32>() else {
        return false;
    };
    h.len() == 2 && m.len() == 2 && hour < 24 && minute < 60
}

pub(super) fn sanitize_channels(channels: Vec<String>) -> Result<Vec<String>, AegisHttpError> {
    let mut normalized: Vec<String> = Vec::new();
    for channel in channels {
        let ch = channel.trim().to_lowercase();
        if ch.is_empty() {
            continue;
        }
        if !SUPPORTED_PROACTIVE_CHANNELS.contains(&ch.as_str()) {
            return Err(AegisHttpError::BadRequest(format!(
                "Canal proactivo no soportado: {}",
                ch
            )));
        }
        if !normalized.contains(&ch) {
            normalized.push(ch);
        }
    }
    Ok(normalized)
}

#[derive(Debug, Deserialize)]
pub struct ProactiveSettingsRequest {
    pub enabled: bool,
    #[serde(default)]
    pub quiet_hours_start: Option<String>,
    #[serde(default)]
    pub quiet_hours_end: Option<String>,
    #[serde(default)]
    pub daily_llm_budget: Option<u32>,
    #[serde(default)]
    pub preferred_channels: Option<Vec<String>>,
}

pub(super) async fn get_proactive_settings(
    State(state): State<AppState>,
    auth: CitadelAuthenticated,
) -> Result<Json<Value>, AegisHttpError> {
    let enclave = {
        let citadel = state.citadel.lock().await;
        citadel.enclave.clone()
    };
    let config = enclave
        .get_tenant_24_7_config(&auth.tenant_id)
        .await
        .map_err(|e| AegisHttpError::Kernel(e.to_string()))?;

    let payload = match config {
        Some(cfg) => json!({
            "enabled": true,
            "quiet_hours_start": cfg.quiet_hours_start,
            "quiet_hours_end": cfg.quiet_hours_end,
            "daily_llm_budget": cfg.daily_llm_budget,
            "preferred_channels": cfg.preferred_channels,
        }),
        None => default_proactive_settings(),
    };
    Ok(Json(payload))
}

pub(super) async fn update_proactive_settings(
    State(state): State<AppState>,
    auth: CitadelAuthenticated,
    Json(body): Json<ProactiveSettingsRequest>,
) -> Result<Json<Value>, AegisHttpError> {
    let enclave = {
        let citadel = state.citadel.lock().await;
        citadel.enclave.clone()
    };

    if !body.enabled {
        enclave
            .set_tenant_24_7_mode(&auth.tenant_id, false, None)
            .await
            .map_err(|e| AegisHttpError::Kernel(e.to_string()))?;
        return Ok(Json(default_proactive_settings()));
    }

    let quiet_start = body
        .quiet_hours_start
        .unwrap_or_else(|| DEFAULT_QUIET_START.to_string());
    let quiet_end = body
        .quiet_hours_end
        .unwrap_or_else(|| DEFAULT_QUIET_END.to_string());
    if !is_valid_hhmm(&quiet_start) || !is_valid_hhmm(&quiet_end) {
        return Err(AegisHttpError::BadRequest(
            "Quiet hours deben tener formato HH:MM (00:00-23:59)".to_string(),
        ));
    }
    let budget = body
        .daily_llm_budget
        .unwrap_or(DEFAULT_DAILY_LLM_BUDGET)
        .min(500);
    let channels = sanitize_channels(body.preferred_channels.unwrap_or_else(|| {
        SUPPORTED_PROACTIVE_CHANNELS
            .iter()
            .map(|s| s.to_string())
            .collect()
    }))?;
    let channels_json = serde_json::to_string(&channels)
        .map_err(|e| AegisHttpError::Kernel(format!("Invalid channels: {}", e)))?;

    // Activar primero (upsert de la llave custodiada) y luego guardar prefs.
    enclave
        .set_tenant_24_7_mode(&auth.tenant_id, true, Some(&auth.session_key_hash))
        .await
        .map_err(|e| AegisHttpError::Kernel(e.to_string()))?;
    let updated = enclave
        .update_tenant_24_7_prefs(
            &auth.tenant_id,
            &quiet_start,
            &quiet_end,
            budget,
            &channels_json,
        )
        .await
        .map_err(|e| AegisHttpError::Kernel(e.to_string()))?;
    if !updated {
        return Err(AegisHttpError::Kernel(
            "No se pudo persistir la configuración 24/7".to_string(),
        ));
    }

    let tg_handler = crate::routes::telegram_api::new_inbound_handler(state.clone());
    state
        .telegram
        .ensure_poller_running(
            auth.tenant_id.clone(),
            auth.session_key_hash.clone(),
            Some(tg_handler),
        )
        .await;

    Ok(Json(json!({
        "enabled": true,
        "quiet_hours_start": quiet_start,
        "quiet_hours_end": quiet_end,
        "daily_llm_budget": budget,
        "preferred_channels": channels,
    })))
}

pub(super) async fn get_proactive_cards(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
) -> Result<Json<Value>, AegisHttpError> {
    let (proposals, queued_outbox, opportunities) =
        TenantDB::with_async(auth.tenant_id, auth.session_key_hash, |db| {
            let proposals = db.list_pending_proposals(50)?;
            let queued = db.list_queued_outbox(50)?;
            let opportunities = db.list_opportunities_since(0, 50)?;
            Ok((proposals, queued, opportunities))
        })
        .await
        .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!("Failed to open TenantDB: {}", e)))?;

    Ok(Json(json!({
        "proposals": proposals,
        "queued_outbox": queued_outbox,
        "opportunities": opportunities,
    })))
}

/// CORE-469: edición segura del borrador antes de aprobar. Sólo se permiten
/// campos de contenido conocidos; nunca se aceptan claves estructurales nuevas.
#[derive(Debug, Deserialize, Default)]
pub struct ApproveRequest {
    #[serde(default)]
    pub override_payload: Option<Value>,
}

pub(super) async fn approve_proactive_card(
    State(state): State<AppState>,
    auth: CitadelAuthenticated,
    Path(id): Path<i64>,
    body: Option<Json<ApproveRequest>>,
) -> Result<Json<Value>, AegisHttpError> {
    let proposal = TenantDB::with_async(
        auth.tenant_id.clone(),
        auth.session_key_hash.clone(),
        move |db| {
            let existing = db.get_proposal(id)?;
            if existing.is_none() {
                return Ok(Err(AegisHttpError::NotFound(
                    "Proposal not found".to_string(),
                )));
            }
            match db.claim_pending_proposal(id)? {
                Some(claimed) => Ok(Ok(claimed)),
                None => Ok(Err(AegisHttpError::BadRequest(
                    "La propuesta ya fue resuelta o no está pendiente".to_string(),
                ))),
            }
        },
    )
    .await
    .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!("Failed to claim proposal: {}", e)))??;

    let override_payload = body.and_then(|Json(req)| req.override_payload);
    match execute_claimed_proposal_with_override(&state, &auth, id, proposal, override_payload)
        .await
    {
        Ok(execution_result) => Ok(Json(json!({
            "success": true,
            "execution_result": execution_result,
        }))),
        Err(err) => {
            let _ = TenantDB::with_async(
                auth.tenant_id.clone(),
                auth.session_key_hash.clone(),
                move |db| {
                    let _ = db.release_processing_proposal(id)?;
                    Ok(())
                },
            )
            .await;
            Err(err)
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct SnoozeRequest {
    #[serde(default)]
    pub minutes: Option<i64>,
}

pub(super) async fn snooze_proactive_card(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
    Path(id): Path<i64>,
    Json(body): Json<SnoozeRequest>,
) -> Result<Json<Value>, AegisHttpError> {
    let minutes = body.minutes.unwrap_or(60).clamp(1, 10_080);
    // `snoozed_until`/`expires_at` se comparan contra `CURRENT_TIMESTAMP` (UTC)
    // en SQLite; persistir en UTC evita desfasajes por zona horaria local.
    let until = (chrono::Utc::now() + chrono::Duration::minutes(minutes))
        .format("%Y-%m-%d %H:%M:%S")
        .to_string();

    let until_for_db = until.clone();
    let resolved = TenantDB::with_async(auth.tenant_id, auth.session_key_hash, move |db| {
        let resolved = db.resolve_proposal(id, "pending", Some(&until_for_db))?;
        if let Some(proposal) = resolved.as_ref() {
            // CORE-471: evento de utilidad `snoozed` sin PII.
            if let Some(kind) = proposal.get("kind").and_then(|v| v.as_str()) {
                let _ = db.record_feedback_event(kind, "snoozed", chrono::Utc::now());
            }
        }
        Ok(resolved)
    })
    .await
    .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!("Failed to snooze proposal: {}", e)))?
    .ok_or_else(|| AegisHttpError::NotFound("Proposal not found".to_string()))?;

    Ok(Json(json!({
        "success": true,
        "snoozed_until": until,
        "proposal": resolved,
    })))
}

pub(super) async fn dismiss_proactive_card(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
    Path(id): Path<i64>,
) -> Result<Json<Value>, AegisHttpError> {
    let resolved = TenantDB::with_async(auth.tenant_id, auth.session_key_hash, move |db| {
        db.resolve_proposal(id, "dismissed", None)
    })
    .await
    .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!("Failed to dismiss proposal: {}", e)))?
    .ok_or_else(|| AegisHttpError::NotFound("Proposal not found".to_string()))?;

    Ok(Json(json!({ "success": true, "proposal": resolved })))
}

/// QA-V3-11: Manual immediate scan trigger for the Radar de Aegis.
pub(super) async fn scan_proactive_radar(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
) -> Result<Json<Value>, AegisHttpError> {
    let cfg = ank_core::chronos::anticipatory::AnticipatoryConfig::default();
    let inflight = ank_core::chronos::anticipatory::SingleFlight::default();
    let summary = ank_core::chronos::anticipatory::run_anticipatory_cycle(
        &auth.tenant_id,
        &auth.session_key_hash,
        0,
        chrono::Utc::now(),
        &cfg,
        &inflight,
        None,
        None,
    )
    .await
    .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!("Radar scan failed: {}", e)))?;

    Ok(Json(json!({
        "signals_scanned": summary.signals_scanned,
        "opportunities_created": summary.opportunities_created,
        "open_loop_signals": summary.open_loop_signals,
    })))
}
