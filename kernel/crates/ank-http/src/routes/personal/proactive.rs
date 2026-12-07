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

pub(super) async fn approve_proactive_card(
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
