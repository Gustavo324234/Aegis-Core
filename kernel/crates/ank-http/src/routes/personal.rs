use crate::citadel::CitadelAuthenticated;
use crate::error::AegisHttpError;
use crate::state::AppState;
use ank_core::enclave::TenantDB;
use ank_core::pcb::PCB;
use axum::{
    extract::{Path, Query, State},
    response::IntoResponse,
    routing::{delete, get, post, put},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use tokio_stream::StreamExt;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/summary", get(get_personal_summary))
        .route("/facts/:id", delete(delete_fact).put(update_fact))
        .route("/expenses/:id", delete(delete_expense))
        .route("/reminders/:id", delete(delete_reminder))
        .route("/reminders/:id/complete", post(complete_reminder))
        .route("/chronos/consolidate", post(consolidate_chronos))
        .route(
            "/proactive/settings",
            get(get_proactive_settings).put(update_proactive_settings),
        )
        .route("/proactive/cards", get(get_proactive_cards))
        .route("/proactive/:id/approve", post(approve_proactive_card))
        .route("/proactive/:id/snooze", post(snooze_proactive_card))
        .route("/proactive/:id/dismiss", post(dismiss_proactive_card))
        .route("/mobile-notifications", post(ingest_mobile_notification))
        .route("/panels", get(list_panels).post(create_panel))
        .route("/panels/:id", put(update_panel).delete(delete_panel))
        .route("/panels/:id/checklist", post(toggle_panel_checklist))
}

/// CORE-420: router del Directorio de Personas Unificado (`/api/people`).
pub fn people_router() -> Router<AppState> {
    Router::new()
        .route(
            "/",
            get(list_people)
                .post(create_person)
                .put(update_person)
                .delete(delete_person_route),
        )
        .route(
            "/:id",
            get(get_person_by_id)
                .put(update_person_by_id_route)
                .delete(delete_person_by_id_route),
        )
}

// ── CORE-440: Modo 24/7, Action Cards y ejecutor determinístico (0 tokens) ──

const DEFAULT_QUIET_START: &str = "23:00";
const DEFAULT_QUIET_END: &str = "08:00";
const DEFAULT_DAILY_LLM_BUDGET: u32 = 30;
const SUPPORTED_PROACTIVE_CHANNELS: &[&str] = &["web", "whatsapp", "telegram"];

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

fn sanitize_channels(channels: Vec<String>) -> Result<Vec<String>, AegisHttpError> {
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

async fn get_proactive_settings(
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

async fn update_proactive_settings(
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

async fn get_proactive_cards(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
) -> Result<Json<Value>, AegisHttpError> {
    let (proposals, queued_outbox) =
        TenantDB::with_async(auth.tenant_id, auth.session_key_hash, |db| {
            let proposals = db.list_pending_proposals(50)?;
            let queued = db.list_queued_outbox(50)?;
            Ok((proposals, queued))
        })
        .await
        .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!("Failed to open TenantDB: {}", e)))?;

    Ok(Json(json!({
        "proposals": proposals,
        "queued_outbox": queued_outbox,
    })))
}

fn payload_str(payload: &Value, keys: &[&str]) -> Option<String> {
    for key in keys {
        if let Some(text) = payload.get(*key).and_then(|v| v.as_str()) {
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

async fn resolve_and_deliver(
    tenant_id: String,
    session_key: String,
    proposal_id: i64,
) -> Result<(), AegisHttpError> {
    TenantDB::with_async(tenant_id, session_key, move |db| {
        db.resolve_proposal(proposal_id, "approved", None)?;
        db.mark_outbox_delivered_for_proposal(proposal_id, "ui_approve")?;
        Ok(())
    })
    .await
    .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!("Failed to close proposal: {}", e)))
}

async fn approve_proactive_card(
    State(state): State<AppState>,
    auth: CitadelAuthenticated,
    Path(id): Path<i64>,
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

    match execute_claimed_proposal(&state, &auth, id, proposal).await {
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

pub(crate) async fn execute_claimed_proposal(
    state: &AppState,
    auth: &CitadelAuthenticated,
    id: i64,
    proposal: Value,
) -> Result<Value, AegisHttpError> {
    let kind = proposal
        .get("kind")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    let title = proposal
        .get("title")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    let payload = proposal
        .get("payload")
        .cloned()
        .unwrap_or_else(|| json!({}));

    let execution_result = match kind.as_str() {
        "log_expense" => {
            let amount = payload
                .get("amount")
                .and_then(|v| v.as_f64())
                .or_else(|| {
                    payload
                        .get("amount")
                        .and_then(|v| v.as_str())
                        .and_then(|s| s.parse().ok())
                })
                .ok_or_else(|| {
                    AegisHttpError::BadRequest("Falta 'amount' en la propuesta".to_string())
                })?;
            let description = payload_str(&payload, &["description", "title", "detail"])
                .unwrap_or_else(|| title.clone());
            let raw_category = payload_str(&payload, &["category"]).unwrap_or_default();
            let category =
                ank_core::enclave::normalize_expense_category(&raw_category, &description);

            TenantDB::with_async(
                auth.tenant_id.clone(),
                auth.session_key_hash.clone(),
                move |db| {
                    db.add_expense(amount, &description, Some(&category))?;
                    db.resolve_proposal(id, "approved", None)?;
                    db.mark_outbox_delivered_for_proposal(id, "ui_approve")?;
                    Ok(json!({
                        "kind": "log_expense",
                        "amount": amount,
                        "description": description,
                        "category": category,
                    }))
                },
            )
            .await
            .map_err(|e| {
                AegisHttpError::Internal(anyhow::anyhow!("Failed to log expense: {}", e))
            })?
        }
        "create_reminder" => {
            let remind_at = payload_str(
                &payload,
                &["remind_at", "when", "datetime", "start_at", "start"],
            )
            .ok_or_else(|| {
                AegisHttpError::BadRequest("Falta 'remind_at' en la propuesta".to_string())
            })?;
            let description =
                payload_str(&payload, &["description", "title"]).unwrap_or_else(|| title.clone());
            let recurrence = payload_str(&payload, &["recurrence"]);

            TenantDB::with_async(
                auth.tenant_id.clone(),
                auth.session_key_hash.clone(),
                move |db| {
                    let reminder_id = db.add_reminder_with_recurrence(
                        &remind_at,
                        &description,
                        recurrence.as_deref(),
                    )?;
                    db.resolve_proposal(id, "approved", None)?;
                    db.mark_outbox_delivered_for_proposal(id, "ui_approve")?;
                    Ok(json!({
                        "kind": "create_reminder",
                        "reminder_id": reminder_id,
                        "remind_at": remind_at,
                        "description": description,
                    }))
                },
            )
            .await
            .map_err(|e| {
                AegisHttpError::Internal(anyhow::anyhow!("Failed to create reminder: {}", e))
            })?
        }
        "reschedule_reminder" => {
            let reminder_id = payload
                .get("reminder_id")
                .or_else(|| payload.get("id"))
                .and_then(|v| {
                    v.as_i64()
                        .or_else(|| v.as_str().and_then(|s| s.parse::<i64>().ok()))
                })
                .ok_or_else(|| {
                    AegisHttpError::BadRequest("Falta 'reminder_id' en la propuesta".to_string())
                })?;
            let remind_at = payload_str(&payload, &["remind_at", "when", "datetime", "start_at"]);
            let description = payload_str(&payload, &["description", "title"]);
            let recurrence = payload_str(&payload, &["recurrence"]);

            TenantDB::with_async(
                auth.tenant_id.clone(),
                auth.session_key_hash.clone(),
                move |db| {
                    let updated = db.update_reminder(
                        &reminder_id.to_string(),
                        remind_at.as_deref(),
                        description.as_deref(),
                        recurrence.as_deref(),
                    )?;
                    if updated == 0 {
                        anyhow::bail!("Recordatorio #{} no encontrado", reminder_id);
                    }
                    db.resolve_proposal(id, "approved", None)?;
                    db.mark_outbox_delivered_for_proposal(id, "ui_approve")?;
                    Ok(json!({
                        "kind": "reschedule_reminder",
                        "reminder_id": reminder_id,
                        "remind_at": remind_at,
                    }))
                },
            )
            .await
            .map_err(|e| {
                AegisHttpError::Internal(anyhow::anyhow!("Failed to reschedule reminder: {}", e))
            })?
        }
        "send_whatsapp" => {
            let pending_id = payload_str(&payload, &["pending_wa_id", "pending_id"]);
            let to = payload_str(&payload, &["to_jid", "to", "recipient"]);
            let text = payload_str(&payload, &["text", "message", "body"]);

            let delivery = if let Some(pending) = pending_id {
                state
                    .whatsapp
                    .confirm_pending_and_send(
                        &auth.tenant_id,
                        &auth.session_key_hash,
                        Some(&pending),
                    )
                    .await
            } else {
                let to = to.ok_or_else(|| {
                    AegisHttpError::BadRequest("Falta 'to_jid' en la propuesta".to_string())
                })?;
                let text = text.ok_or_else(|| {
                    AegisHttpError::BadRequest("Falta 'text' en la propuesta".to_string())
                })?;
                state
                    .whatsapp
                    .send_or_queue_message(&auth.tenant_id, &auth.session_key_hash, &to, &text)
                    .await
            }
            .map_err(|e| AegisHttpError::BadGateway(format!("WhatsApp: {}", e)))?;

            resolve_and_deliver(auth.tenant_id.clone(), auth.session_key_hash.clone(), id).await?;

            json!({ "kind": "send_whatsapp", "delivery": delivery })
        }
        "create_calendar_event" => {
            let summary =
                payload_str(&payload, &["summary", "title"]).unwrap_or_else(|| title.clone());
            let start = payload_str(
                &payload,
                &["start", "start_at", "start_time", "start_date_time"],
            )
            .ok_or_else(|| {
                AegisHttpError::BadRequest("Falta 'start' en el evento de calendario".to_string())
            })?;
            let end = payload_str(&payload, &["end", "end_at", "end_time", "end_date_time"])
                .or_else(|| {
                    chrono::DateTime::parse_from_rfc3339(&start)
                        .ok()
                        .map(|dt| (dt + chrono::Duration::hours(1)).to_rfc3339())
                })
                .ok_or_else(|| {
                    AegisHttpError::BadRequest(
                        "Falta 'end' y no se pudo inferir desde 'start'".to_string(),
                    )
                })?;
            let description = payload_str(&payload, &["description", "rationale"]);

            let token = TenantDB::with_async(
                auth.tenant_id.clone(),
                auth.session_key_hash.clone(),
                |db| db.get_valid_access_token("google"),
            )
            .await
            .map_err(|e| {
                AegisHttpError::Internal(anyhow::anyhow!("Failed to read OAuth token: {}", e))
            })?;
            let Some(token) = token else {
                return Err(AegisHttpError::BadRequest(
                    "Google Calendar no está conectado o el token expiró".to_string(),
                ));
            };

            let event_body = json!({
                "summary": summary,
                "description": description,
                "start": { "dateTime": start },
                "end": { "dateTime": end },
            });
            let response = state
                .hal
                .http_client
                .post("https://www.googleapis.com/calendar/v3/calendars/primary/events")
                .timeout(std::time::Duration::from_secs(15))
                .bearer_auth(&token)
                .json(&event_body)
                .send()
                .await
                .map_err(|e| AegisHttpError::BadGateway(format!("Google Calendar: {}", e)))?;
            let status = response.status();
            let body: Value = response.json().await.unwrap_or_else(|_| json!({}));
            if !status.is_success() {
                return Err(AegisHttpError::BadGateway(format!(
                    "Google Calendar rechazó el evento ({}): {}",
                    status, body
                )));
            }

            resolve_and_deliver(auth.tenant_id.clone(), auth.session_key_hash.clone(), id).await?;

            json!({
                "kind": "create_calendar_event",
                "event_id": body.get("id").cloned().unwrap_or(Value::Null),
                "html_link": body.get("htmlLink").cloned().unwrap_or(Value::Null),
            })
        }
        "send_telegram" => {
            let text = payload_str(&payload, &["text", "message", "body"]).ok_or_else(|| {
                AegisHttpError::BadRequest("Falta 'text' en la propuesta de Telegram".to_string())
            })?;
            let override_chat_id = payload.get("chat_id").and_then(|v| {
                v.as_i64()
                    .or_else(|| v.as_str().and_then(|s| s.parse::<i64>().ok()))
            });
            let cfg = TenantDB::with_async(
                auth.tenant_id.clone(),
                auth.session_key_hash.clone(),
                ank_core::telegram::load_config,
            )
            .await
            .map_err(|e| {
                AegisHttpError::Internal(anyhow::anyhow!("Failed to read Telegram config: {}", e))
            })?;
            let Some(cfg) = cfg.filter(|c| c.enabled && !c.bot_token.trim().is_empty()) else {
                return Err(AegisHttpError::BadRequest(
                    "Telegram no está vinculado o habilitado".to_string(),
                ));
            };
            let target_chat_id = override_chat_id.or(cfg.linked_chat_id).ok_or_else(|| {
                AegisHttpError::BadRequest("Telegram aún no tiene un chat vinculado".to_string())
            })?;

            state
                .telegram
                .send_message(&cfg.bot_token, target_chat_id, &text, None)
                .await
                .map_err(|e| AegisHttpError::BadGateway(format!("Telegram: {}", e)))?;

            resolve_and_deliver(auth.tenant_id.clone(), auth.session_key_hash.clone(), id).await?;

            json!({
                "kind": "send_telegram",
                "chat_id": target_chat_id,
            })
        }
        "web_action" => {
            let action = payload_str(&payload, &["action"]).unwrap_or_else(|| "click".to_string());
            let ref_id = payload
                .get("ref_id")
                .and_then(|v| v.as_u64())
                .map(|n| n as usize);
            let selector = payload_str(&payload, &["selector"]);
            let key = payload_str(&payload, &["key"]);

            let snapshot = state
                .browser
                .execute_confirmed_action(
                    &auth.tenant_id,
                    &action,
                    ref_id,
                    selector.as_deref(),
                    key.as_deref(),
                )
                .await
                .map_err(|e| AegisHttpError::BadRequest(format!("Navegador: {}", e)))?;

            resolve_and_deliver(auth.tenant_id.clone(), auth.session_key_hash.clone(), id).await?;

            json!({
                "kind": "web_action",
                "action": action,
                "snapshot": snapshot,
            })
        }
        "whatsapp_inbound" => {
            let reply_text = payload_str(&payload, &["reply_text", "text"]);
            let to_jid = payload_str(&payload, &["chat_jid", "to_jid", "to"]);
            if let (Some(to), Some(reply)) = (to_jid, reply_text) {
                let delivery = state
                    .whatsapp
                    .send_or_queue_message(&auth.tenant_id, &auth.session_key_hash, &to, &reply)
                    .await
                    .map_err(|e| AegisHttpError::BadGateway(format!("WhatsApp: {}", e)))?;
                resolve_and_deliver(auth.tenant_id.clone(), auth.session_key_hash.clone(), id)
                    .await?;
                json!({
                    "kind": "whatsapp_inbound",
                    "delivery": delivery,
                })
            } else {
                resolve_and_deliver(auth.tenant_id.clone(), auth.session_key_hash.clone(), id)
                    .await?;
                json!({
                    "kind": "whatsapp_inbound",
                    "acknowledged": true,
                })
            }
        }
        "web_watcher_change" | "gmail_anticipation" | "pre_meeting_prep" | "calendar_conflict" => {
            resolve_and_deliver(auth.tenant_id.clone(), auth.session_key_hash.clone(), id).await?;
            json!({
                "kind": kind,
                "acknowledged": true,
            })
        }
        other => {
            return Err(AegisHttpError::BadRequest(format!(
                "Tipo de Action Card no soportado: {}",
                other
            )));
        }
    };

    Ok(execution_result)
}

#[derive(Debug, Deserialize)]
pub struct SnoozeRequest {
    #[serde(default)]
    pub minutes: Option<i64>,
}

async fn snooze_proactive_card(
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
        db.resolve_proposal(id, "pending", Some(&until_for_db))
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

async fn dismiss_proactive_card(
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

#[derive(Debug, Deserialize)]
pub struct ChronosEventsQuery {
    pub limit: Option<u32>,
}

pub async fn get_chronos_events(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
    Query(query): Query<ChronosEventsQuery>,
) -> Result<impl IntoResponse, AegisHttpError> {
    let limit = query.limit.unwrap_or(10).clamp(1, 50);
    let reminders = TenantDB::with_async(auth.tenant_id, auth.session_key_hash, move |db| {
        Ok(db.get_reminders(limit).unwrap_or_default())
    })
    .await
    .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!("Failed to open TenantDB: {}", e)))?;

    let now_naive = chrono::Local::now().naive_local();

    let events: Vec<serde_json::Value> = reminders
        .into_iter()
        .filter(|r| r.get("status").and_then(|s| s.as_str()) == Some("pending"))
        .map(|r| {
            let id = r.get("id").cloned().unwrap_or(json!(0));
            let title = r
                .get("description")
                .and_then(|s| s.as_str())
                .unwrap_or("")
                .to_string();
            let time = r
                .get("remind_at")
                .and_then(|s| s.as_str())
                .unwrap_or("")
                .to_string();
            let recurrence = r
                .get("recurrence")
                .and_then(|s| s.as_str())
                .unwrap_or("")
                .to_string();
            let urgency = ank_core::enclave::parse_reminder_datetime(&time)
                .map(|dt| {
                    let mins = (dt - now_naive).num_minutes();
                    if mins <= 120 {
                        "high"
                    } else {
                        "normal"
                    }
                })
                .unwrap_or("normal");
            json!({
                "id": id,
                "title": title,
                "time": time,
                "recurrence": recurrence,
                "urgency": urgency,
            })
        })
        .collect();

    Ok(Json(json!({ "events": events })))
}

async fn get_personal_summary(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
) -> Result<impl IntoResponse, AegisHttpError> {
    let (facts, ledger, reminders) =
        TenantDB::with_async(auth.tenant_id, auth.session_key_hash, |db| {
            let facts = db.get_personal_facts(50).unwrap_or_default();
            let ledger = db.query_expenses_summary(None).unwrap_or_else(|_| {
                json!({
                    "total": 0.0,
                    "totals_by_category": {},
                    "recent_entries": []
                })
            });
            let reminders = db.get_reminders(20).unwrap_or_default();
            Ok((facts, ledger, reminders))
        })
        .await
        .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!("Failed to open TenantDB: {}", e)))?;

    Ok(Json(json!({
        "facts": facts,
        "ledger": ledger,
        "reminders": reminders
    })))
}

async fn delete_fact(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
    Path(id): Path<i64>,
) -> Result<impl IntoResponse, AegisHttpError> {
    let deleted = TenantDB::with_async(auth.tenant_id, auth.session_key_hash, move |db| {
        db.delete_personal_fact(id)
    })
    .await
    .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!("Failed to delete fact: {}", e)))?;

    if deleted {
        Ok(Json(json!({ "success": true })))
    } else {
        Err(AegisHttpError::NotFound("Fact not found".to_string()))
    }
}

#[derive(Debug, Deserialize)]
pub struct UpdateFactRequest {
    pub category: Option<String>,
    pub fact: String,
}

async fn update_fact(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
    Path(id): Path<i64>,
    Json(body): Json<UpdateFactRequest>,
) -> Result<impl IntoResponse, AegisHttpError> {
    let trimmed = body.fact.trim().to_string();
    if trimmed.is_empty() {
        return Err(AegisHttpError::BadRequest(
            "El contenido de la nota no puede estar vacío".to_string(),
        ));
    }

    let trimmed_clone = trimmed.clone();
    let category = body.category;
    let updated = TenantDB::with_async(auth.tenant_id, auth.session_key_hash, move |db| {
        db.update_personal_fact(id, category.as_deref(), &trimmed_clone, "user_ui")
    })
    .await
    .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!("Failed to update fact: {}", e)))?;

    if updated {
        Ok(Json(json!({ "success": true, "id": id, "fact": trimmed })))
    } else {
        Err(AegisHttpError::NotFound("Fact not found".to_string()))
    }
}

async fn delete_expense(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
    Path(id): Path<i64>,
) -> Result<impl IntoResponse, AegisHttpError> {
    let deleted = TenantDB::with_async(auth.tenant_id, auth.session_key_hash, move |db| {
        db.delete_expense(id)
    })
    .await
    .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!("Failed to delete expense: {}", e)))?;

    if deleted {
        Ok(Json(json!({ "success": true, "id": id })))
    } else {
        Err(AegisHttpError::NotFound("Expense not found".to_string()))
    }
}

async fn delete_reminder(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
    Path(id): Path<i64>,
) -> Result<impl IntoResponse, AegisHttpError> {
    let count = TenantDB::with_async(auth.tenant_id, auth.session_key_hash, move |db| {
        db.delete_reminder(&id.to_string())
    })
    .await
    .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!("Failed to delete reminder: {}", e)))?;

    if count > 0 {
        Ok(Json(json!({ "success": true, "deleted_count": count })))
    } else {
        Err(AegisHttpError::NotFound("Reminder not found".to_string()))
    }
}

async fn complete_reminder(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
    Path(id): Path<i64>,
) -> Result<impl IntoResponse, AegisHttpError> {
    let count = TenantDB::with_async(auth.tenant_id, auth.session_key_hash, move |db| {
        db.complete_reminder(&id.to_string())
    })
    .await
    .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!("Failed to complete reminder: {}", e)))?;

    if count > 0 {
        Ok(Json(json!({ "success": true, "matched_count": count })))
    } else {
        Err(AegisHttpError::NotFound(
            "Pending reminder not found".to_string(),
        ))
    }
}

async fn consolidate_chronos(
    State(state): State<AppState>,
    auth: CitadelAuthenticated,
) -> Result<impl IntoResponse, AegisHttpError> {
    let workspace_log_path = state
        .config
        .data_dir
        .join("users")
        .join(&auth.tenant_id)
        .join("workspace")
        .join("chat_history.log");
    let root_log_path = state
        .config
        .data_dir
        .join("users")
        .join(&auth.tenant_id)
        .join("chat_history.log");

    let content = match tokio::fs::read_to_string(&workspace_log_path).await {
        Ok(c) if !c.trim().is_empty() => c,
        _ => tokio::fs::read_to_string(&root_log_path)
            .await
            .unwrap_or_default(),
    };

    if content.trim().is_empty() {
        return Ok(Json(json!({
            "status": "ok",
            "message": "No recent chat history to consolidate",
            "new_facts": []
        })));
    }

    let lines: Vec<&str> = content.lines().rev().take(40).collect();
    let recent_text = lines.into_iter().rev().collect::<Vec<&str>>().join("\n");

    let existing_facts = TenantDB::with_async(
        auth.tenant_id.clone(),
        auth.session_key_hash.clone(),
        |db| Ok(db.get_personal_facts(50).unwrap_or_default()),
    )
    .await
    .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!("Failed to open TenantDB: {}", e)))?;

    let existing_block = if existing_facts.is_empty() {
        "(Ninguno todavía)".to_string()
    } else {
        existing_facts
            .iter()
            .map(|f| {
                format!(
                    "- [#{}] [{}] {}",
                    f.get("id").and_then(|v| v.as_i64()).unwrap_or(0),
                    f.get("category")
                        .and_then(|v| v.as_str())
                        .unwrap_or("general"),
                    f.get("fact").and_then(|v| v.as_str()).unwrap_or("")
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    };

    let prompt = format!(
        "Analizá los siguientes fragmentos recientes de conversación con el usuario y extraé hechos personales implícitos o explícitos que valga la pena recordar a largo plazo (gustos, horarios, familia, salud, proyectos, preferencias).\n\
        Reglas anti-duplicación:\n\
        1. Revisá la lista de HECHOS YA REGISTRADOS. No repitas hechos que ya existan ni guardes horarios puntuales/recordatorios como hechos.\n\
        2. Si un dato nuevo actualiza o amplía un hecho existente (por ejemplo un cambio de cantidad, estado o trabajo), incluí su \"id\" numérico para reemplazar esa nota en lugar de duplicarla.\n\
        Respondé estrictamente en formato JSON: {{\"summary\": \"...\", \"tags\": [\"...\"], \"facts\": [{{\"id\": null, \"category\": \"preferencias|rutina|salud|trabajo|general\", \"fact\": \"...\"}}]}}\n\n\
        HECHOS YA REGISTRADOS:\n{}\n\n\
        CONVERSATION:\n{}",
        existing_block,
        recent_text
    );

    let mut pcb = PCB::new("ChronosConsolidator".to_string(), 1, prompt);
    pcb.tenant_id = Some(auth.tenant_id.clone());
    pcb.session_key = Some(auth.session_key_hash.clone());

    let mut new_facts = Vec::new();
    let shared_pcb = std::sync::Arc::new(tokio::sync::RwLock::new(pcb));

    if let Ok(mut stream) = state.hal.clone().route_and_execute(shared_pcb, None).await {
        let mut full_resp = String::new();
        while let Some(chunk_res) = stream.next().await {
            if let Ok(chunk) = chunk_res {
                full_resp.push_str(&chunk);
            }
        }

        if let (Some(start), Some(end)) = (full_resp.find('{'), full_resp.rfind('}')) {
            if start < end {
                if let Ok(parsed) =
                    serde_json::from_str::<serde_json::Value>(&full_resp[start..=end])
                {
                    if let Some(facts_arr) = parsed.get("facts").and_then(|v| v.as_array()) {
                        let items: Vec<(Option<i64>, String, String)> = facts_arr
                            .iter()
                            .filter_map(|item| {
                                let target_id = item.get("id").and_then(|v| {
                                    v.as_i64().or_else(|| {
                                        v.as_str()
                                            .map(|s| s.trim().trim_start_matches('#').trim())
                                            .and_then(|s| s.parse::<i64>().ok())
                                    })
                                });
                                let cat = item
                                    .get("category")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("general")
                                    .to_string();
                                let fact = item
                                    .get("fact")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("")
                                    .to_string();
                                if fact.trim().is_empty() {
                                    None
                                } else {
                                    Some((target_id, cat, fact))
                                }
                            })
                            .collect();

                        if !items.is_empty() {
                            if let Ok(saved) = TenantDB::with_async(
                                auth.tenant_id,
                                auth.session_key_hash,
                                move |db| {
                                    let mut inserted_or_updated = Vec::new();
                                    for (target_id, cat, fact) in items {
                                        match db.upsert_personal_fact(
                                            target_id, &cat, &fact, "chronos",
                                        ) {
                                            Ok(
                                                ank_core::enclave::PersonalFactUpsertOutcome::Inserted {
                                                    id,
                                                },
                                            ) => {
                                                inserted_or_updated.push(json!({
                                                    "id": id,
                                                    "category": cat,
                                                    "fact": fact,
                                                    "action": "inserted",
                                                    "source": "chronos"
                                                }));
                                            }
                                            Ok(
                                                ank_core::enclave::PersonalFactUpsertOutcome::Updated {
                                                    id,
                                                    ..
                                                },
                                            ) => {
                                                inserted_or_updated.push(json!({
                                                    "id": id,
                                                    "category": cat,
                                                    "fact": fact,
                                                    "action": "updated",
                                                    "source": "chronos"
                                                }));
                                            }
                                            _ => {}
                                        }
                                    }
                                    Ok(inserted_or_updated)
                                },
                            )
                            .await
                            {
                                new_facts = saved;
                            }
                        }
                    }
                }
            }
        }
    }

    Ok(Json(json!({
        "status": "ok",
        "new_facts": new_facts
    })))
}

// ── CORE-420: Directorio de Personas Unificado ────────────────────────────

#[derive(Debug, Deserialize, Default)]
pub struct PersonWriteRequest {
    pub name: Option<String>,
    pub alias: Option<String>,
    pub aliases: Option<Vec<String>>,
    pub relationship: Option<String>,
    pub fields: Option<serde_json::Value>,
    pub notes: Option<String>,
    pub merge_by: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
pub struct PersonDeleteQuery {
    pub id: Option<i64>,
    pub alias: Option<String>,
    pub name: Option<String>,
}

async fn list_people(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
) -> Result<Json<serde_json::Value>, AegisHttpError> {
    let people = TenantDB::with_async(auth.tenant_id, auth.session_key_hash, |db| {
        Ok(db
            .list_people()?
            .iter()
            .map(|p| p.to_json())
            .collect::<Vec<_>>())
    })
    .await
    .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!("Failed to list people: {}", e)))?;

    Ok(Json(json!({ "people": people, "count": people.len() })))
}

async fn get_person_by_id(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
    Path(id): Path<i64>,
) -> Result<Json<serde_json::Value>, AegisHttpError> {
    let person = TenantDB::with_async(auth.tenant_id, auth.session_key_hash, move |db| {
        Ok(db.get_person_by_id(id)?.map(|p| p.to_json()))
    })
    .await
    .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!("Failed to get person: {}", e)))?;

    person
        .map(Json)
        .ok_or_else(|| AegisHttpError::NotFound("Person not found".to_string()))
}

fn write_person_payload(
    body: PersonWriteRequest,
    id_hint: Option<i64>,
) -> (
    String,
    Option<String>,
    Vec<String>,
    serde_json::Value,
    Option<String>,
    String,
) {
    let name = body.name.unwrap_or_default();
    let target = body
        .alias
        .filter(|s| !s.trim().is_empty())
        .or_else(|| (!name.trim().is_empty()).then_some(name.clone()))
        .or_else(|| body.relationship.clone().filter(|s| !s.trim().is_empty()))
        .unwrap_or_default();
    let id_hint_text = id_hint.map(|id| format!("id:{}", id));
    let merge_by = id_hint_text
        .or(body.merge_by)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(target);
    let fields = body.fields.unwrap_or_else(|| json!({}));
    (
        name,
        body.relationship,
        body.aliases.unwrap_or_default(),
        fields,
        body.notes,
        merge_by,
    )
}

async fn apply_person_write(
    tenant_id: String,
    session_key: String,
    body: PersonWriteRequest,
    id_hint: Option<i64>,
) -> Result<Json<serde_json::Value>, AegisHttpError> {
    let (name, relationship, aliases, fields, notes, merge_by) =
        write_person_payload(body, id_hint);
    let person = TenantDB::with_async(tenant_id, session_key, move |db| {
        db.upsert_person(
            name.trim(),
            relationship.as_deref().map(str::trim),
            &aliases,
            &fields,
            notes.as_deref().map(str::trim),
            Some(merge_by.as_str()),
            "user_ui",
        )
        .map(|p| p.to_json())
    })
    .await
    .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!("Failed to save person: {}", e)))?;

    Ok(Json(json!({ "success": true, "person": person })))
}

async fn create_person(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
    Json(body): Json<PersonWriteRequest>,
) -> Result<Json<serde_json::Value>, AegisHttpError> {
    apply_person_write(auth.tenant_id, auth.session_key_hash, body, None).await
}

async fn update_person(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
    Json(body): Json<PersonWriteRequest>,
) -> Result<Json<serde_json::Value>, AegisHttpError> {
    apply_person_write(auth.tenant_id, auth.session_key_hash, body, None).await
}

async fn update_person_by_id_route(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
    Path(id): Path<i64>,
    Json(body): Json<PersonWriteRequest>,
) -> Result<Json<serde_json::Value>, AegisHttpError> {
    apply_person_write(auth.tenant_id, auth.session_key_hash, body, Some(id)).await
}

async fn delete_person_route(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
    Query(query): Query<PersonDeleteQuery>,
) -> Result<Json<serde_json::Value>, AegisHttpError> {
    let target = query
        .alias
        .filter(|s| !s.trim().is_empty())
        .or_else(|| query.name.filter(|s| !s.trim().is_empty()))
        .or_else(|| query.id.map(|id| format!("id:{}", id)))
        .ok_or_else(|| {
            AegisHttpError::BadRequest(
                "Indicá 'id', 'alias' o 'name' de la persona a borrar.".to_string(),
            )
        })?;
    delete_person_common(auth.tenant_id, auth.session_key_hash, target).await
}

async fn delete_person_by_id_route(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
    Path(id): Path<i64>,
) -> Result<Json<serde_json::Value>, AegisHttpError> {
    delete_person_common(auth.tenant_id, auth.session_key_hash, format!("id:{}", id)).await
}

async fn delete_person_common(
    tenant_id: String,
    session_key: String,
    target: String,
) -> Result<Json<serde_json::Value>, AegisHttpError> {
    let deleted = TenantDB::with_async(tenant_id, session_key, move |db| {
        match db.resolve_person(&target)? {
            ank_core::enclave::PersonResolution::Found(id) => {
                db.delete_person(&format!("id:{}", id))
            }
            ank_core::enclave::PersonResolution::NotFound
            | ank_core::enclave::PersonResolution::Ambiguous(_) => Ok(false),
        }
    })
    .await
    .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!("Failed to delete person: {}", e)))?;

    if deleted {
        Ok(Json(
            json!({ "success": true, "note": "Las notas originales se conservan." }),
        ))
    } else {
        Err(AegisHttpError::NotFound("Person not found".to_string()))
    }
}

#[derive(Debug, Deserialize)]
pub struct MobileNotificationRequest {
    pub package_name: String,
    #[serde(default)]
    pub app_label: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub posted_at_ms: i64,
    pub dedup_key: String,
}

fn extract_amount_from_text(text: &str) -> Option<f64> {
    for token in text.split_whitespace() {
        let cleaned = token
            .trim_start_matches('$')
            .trim_start_matches("ARS")
            .trim_start_matches("USD")
            .trim_matches(|c: char| !c.is_ascii_digit() && c != '.' && c != ',');
        if cleaned.is_empty() || !cleaned.chars().any(|c| c.is_ascii_digit()) {
            continue;
        }
        // Normalize Argentine/comma decimal or thousands separator heuristically
        let normalized = if cleaned.contains('.') && cleaned.contains(',') {
            cleaned.replace('.', "").replace(',', ".")
        } else if cleaned.contains(',') && !cleaned.contains('.') {
            cleaned.replace(',', ".")
        } else {
            cleaned.to_string()
        };
        if let Ok(val) = normalized.parse::<f64>() {
            if val > 0.0 {
                return Some(val);
            }
        }
    }
    None
}

fn process_mobile_notification_db(
    db: &TenantDB,
    req: &MobileNotificationRequest,
    now_secs: i64,
) -> anyhow::Result<Option<(i64, String)>> {
    let dedup_hash = ank_core::chronos::lookahead::sha256_hex(req.dedup_key.trim());
    let kv_key = format!("mobile_notif_dedup_{}", dedup_hash);
    if let Some(prev_str) = db.get_kv(&kv_key)? {
        if let Ok(prev_secs) = prev_str.trim().parse::<i64>() {
            if now_secs.saturating_sub(prev_secs) < 86_400 {
                return Ok(None);
            }
        }
    }
    db.set_kv(&kv_key, &now_secs.to_string())?;

    let combined = format!("{} {}", req.title, req.body);
    let lower = combined.to_lowercase();
    let is_payment = [
        "$",
        "pagaste",
        "transferiste",
        "compra aprobada",
        "pago",
        "débito",
        "debito",
    ]
    .iter()
    .any(|kw| lower.contains(kw));
    if !is_payment {
        return Ok(None);
    }

    let Some(amount) = extract_amount_from_text(&combined) else {
        return Ok(None);
    };
    let app = if req.app_label.trim().is_empty() {
        req.package_name.trim()
    } else {
        req.app_label.trim()
    };
    let description = format!("{} ({})", req.title.trim(), app);
    let category = ank_core::enclave::normalize_expense_category("", &combined);
    let title = format!("Registrar gasto ${:.2} ({})", amount, app);
    let prop_id = db.create_proactive_proposal(
        "log_expense",
        &title,
        &format!("Detectado en notificación de {}", app),
        &json!({
            "amount": amount,
            "description": description,
            "category": category,
            "package_name": req.package_name,
        })
        .to_string(),
        0.88,
        "android_notification",
    )?;
    Ok(Some((prop_id, title)))
}

async fn ingest_mobile_notification(
    State(state): State<AppState>,
    auth: CitadelAuthenticated,
    Json(body): Json<MobileNotificationRequest>,
) -> Result<Json<Value>, AegisHttpError> {
    if body.dedup_key.trim().is_empty() || body.package_name.trim().is_empty() {
        return Err(AegisHttpError::BadRequest(
            "package_name y dedup_key son obligatorios".to_string(),
        ));
    }

    let now_secs = chrono::Utc::now().timestamp();
    let req_clone = MobileNotificationRequest {
        package_name: body.package_name.clone(),
        app_label: body.app_label.clone(),
        title: body.title.clone(),
        body: body.body.clone(),
        posted_at_ms: body.posted_at_ms,
        dedup_key: body.dedup_key.clone(),
    };

    let created = TenantDB::with_async(
        auth.tenant_id.clone(),
        auth.session_key_hash.clone(),
        move |db| process_mobile_notification_db(db, &req_clone, now_secs),
    )
    .await
    .map_err(AegisHttpError::Internal)?;

    if let Some((prop_id, title)) = created {
        let _ = state
            .outbox_router
            .dispatch(
                &auth.tenant_id,
                &auth.session_key_hash,
                Some(prop_id),
                &title,
                "normal",
                Some(json!({
                    "id": prop_id,
                    "kind": "log_expense",
                    "title": title,
                })),
            )
            .await;
        return Ok(Json(
            json!({ "status": "proposal_created", "proposal_id": prop_id }),
        ));
    }

    Ok(Json(json!({ "status": "ignored_or_deduplicated" })))
}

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

async fn list_panels(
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

async fn create_panel(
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

async fn update_panel(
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

async fn delete_panel(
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

async fn toggle_panel_checklist(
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sanitize_channels_allows_empty_for_queue_only_mode() {
        let channels = sanitize_channels(vec![]).expect("empty channel list should be allowed");
        assert!(channels.is_empty());

        let whitespace_only =
            sanitize_channels(vec!["  ".to_string()]).expect("whitespace-only normalizes to empty");
        assert!(whitespace_only.is_empty());

        let deduped = sanitize_channels(vec![
            "Web".to_string(),
            "telegram".to_string(),
            "web".to_string(),
        ])
        .expect("valid channels should normalize and deduplicate");
        assert_eq!(deduped, vec!["web", "telegram"]);
    }

    #[test]
    fn test_mobile_notification_dedup_and_expense_proposal() {
        let dir = std::env::temp_dir().join(format!("aegis_mob_notif_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        std::env::set_var("AEGIS_DATA_DIR", &dir);
        let db = TenantDB::open("test_mob_notif", "test_key_mob").unwrap();

        let req = MobileNotificationRequest {
            package_name: "com.mercadopago.wallet".to_string(),
            app_label: "Mercado Pago".to_string(),
            title: "Pagaste $4500 en Supermercado".to_string(),
            body: "Compra aprobada".to_string(),
            posted_at_ms: 1733300000000,
            dedup_key: "com.mercadopago.wallet:101:1733300000000".to_string(),
        };

        let first = process_mobile_notification_db(&db, &req, 1_733_300_000).unwrap();
        assert!(first.is_some());

        // Duplicate within 24h returns None
        let dup = process_mobile_notification_db(&db, &req, 1_733_300_100).unwrap();
        assert!(dup.is_none());

        let _ = std::fs::remove_dir_all(dir);
    }
}
