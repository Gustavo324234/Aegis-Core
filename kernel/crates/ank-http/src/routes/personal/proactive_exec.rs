use crate::citadel::CitadelAuthenticated;
use crate::error::AegisHttpError;
use crate::state::AppState;
use ank_core::enclave::{NewUndoEntry, TenantDB};
use chrono::Utc;
use serde_json::{json, Map, Value};

// ── CORE-469 (EPIC 70): ejecutor determinístico de Action Cards ─────────────
//
// `0` tokens LLM al aprobar: cada paso se ejecuta en Rust con parámetros
// validados. Los planes compuestos (`composite_plan`) encadenan hasta 4 acciones
// determinísticas y abortan los pasos restantes ante el primer fallo. Las
// mutaciones locales reversibles registran su entrada en `proactive_undo_log`.

const MAX_COMPOSITE_STEPS: usize = 4;

/// Únicas acciones permitidas dentro de un `composite_plan`.
pub(super) const COMPOSITE_ACTIONS: &[&str] = &[
    "log_expense",
    "create_reminder",
    "reschedule_reminder",
    "create_calendar_event",
    "reschedule_calendar_event",
    "send_whatsapp",
    "send_telegram",
];

/// Campos de contenido editables por el usuario al aprobar. Nunca se aceptan
/// claves estructurales desconocidas.
const OVERRIDABLE_FIELDS: &[&str] = &[
    "text",
    "message",
    "body",
    "reply_text",
    "description",
    "summary",
    "title",
    "start",
    "end",
    "start_at",
    "end_at",
    "start_time",
    "end_time",
    "remind_at",
    "when",
    "datetime",
    "recurrence",
    "amount",
    "category",
    "to_jid",
    "to",
    "chat_id",
    "steps",
];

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

fn payload_i64(payload: &Value, keys: &[&str]) -> Option<i64> {
    for key in keys {
        if let Some(value) = payload.get(*key) {
            if let Some(n) = value.as_i64() {
                return Some(n);
            }
            if let Some(n) = value.as_str().and_then(|s| s.parse::<i64>().ok()) {
                return Some(n);
            }
        }
    }
    None
}

fn composite_steps(payload: &Value) -> Option<&Vec<Value>> {
    payload
        .get("composite_plan")
        .and_then(|plan| plan.get("steps"))
        .or_else(|| payload.get("steps"))
        .and_then(|steps| steps.as_array())
}

fn composite_steps_mut(payload: &mut Value) -> Option<&mut Vec<Value>> {
    if payload
        .get("composite_plan")
        .and_then(|plan| plan.get("steps"))
        .map(|steps| steps.is_array())
        .unwrap_or(false)
    {
        return payload
            .get_mut("composite_plan")
            .and_then(|plan| plan.get_mut("steps"))
            .and_then(|steps| steps.as_array_mut());
    }
    payload
        .get_mut("steps")
        .and_then(|steps| steps.as_array_mut())
}

fn merge_composite_steps(payload: &mut Value, overrides: &Value) {
    let Some(overrides) = overrides.as_array() else {
        return;
    };
    let Some(steps) = composite_steps_mut(payload) else {
        return;
    };
    for (position, patch) in overrides.iter().enumerate() {
        let Some(patch_obj) = patch.as_object() else {
            continue;
        };
        let index = patch_obj
            .get("index")
            .and_then(|v| v.as_u64())
            .map(|n| n as usize)
            .unwrap_or(position);
        let Some(target) = steps.get_mut(index) else {
            continue;
        };
        let patch_fields: Map<String, Value> = match patch_obj.get("payload") {
            Some(Value::Object(fields)) => fields.clone(),
            _ => {
                let mut cloned = patch_obj.clone();
                cloned.remove("index");
                cloned.remove("payload");
                cloned
            }
        };
        let Some(target_obj) = target.as_object_mut() else {
            continue;
        };
        let target_payload = target_obj.entry("payload").or_insert_with(|| json!({}));
        if !target_payload.is_object() {
            *target_payload = json!({});
        }
        if let Some(fields) = target_payload.as_object_mut() {
            for (key, value) in patch_fields {
                if OVERRIDABLE_FIELDS.contains(&key.as_str()) {
                    fields.insert(key, value);
                }
            }
        }
    }
}

/// Aplica `override_payload` con allowlist de campos sobre el payload original.
pub(super) fn apply_override_payload(payload: &mut Value, override_payload: &Value) {
    if !payload.is_object() {
        *payload = json!({});
    }
    let Some(overrides) = override_payload.as_object() else {
        return;
    };
    for (key, value) in overrides {
        if !OVERRIDABLE_FIELDS.contains(&key.as_str()) {
            continue;
        }
        if key == "steps" {
            merge_composite_steps(payload, value);
            continue;
        }
        if let Some(obj) = payload.as_object_mut() {
            obj.insert(key.clone(), value.clone());
        }
    }
}

pub(super) fn validate_composite_steps(payload: &Value) -> Result<Vec<Value>, AegisHttpError> {
    let steps = composite_steps(payload).cloned().unwrap_or_default();
    if steps.is_empty() || steps.len() > MAX_COMPOSITE_STEPS {
        return Err(AegisHttpError::BadRequest(format!(
            "composite_plan requiere entre 1 y {} pasos",
            MAX_COMPOSITE_STEPS
        )));
    }
    for (index, step) in steps.iter().enumerate() {
        let kind = step
            .get("kind")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .unwrap_or("");
        if !COMPOSITE_ACTIONS.contains(&kind) {
            return Err(AegisHttpError::BadRequest(format!(
                "Paso {} del composite_plan no soportado: {}",
                index, kind
            )));
        }
        if let Some(step_payload) = step.get("payload") {
            if !step_payload.is_object() {
                return Err(AegisHttpError::BadRequest(format!(
                    "El payload del paso {} debe ser un objeto JSON",
                    index
                )));
            }
        }
    }
    Ok(steps)
}

fn step_payload(step: &Value) -> Value {
    if let Some(payload) = step.get("payload") {
        return payload.clone();
    }
    let mut flat = step.clone();
    if let Some(obj) = flat.as_object_mut() {
        obj.remove("kind");
        obj.remove("index");
    }
    flat
}

pub(crate) async fn execute_claimed_proposal(
    state: &AppState,
    auth: &CitadelAuthenticated,
    id: i64,
    proposal: Value,
) -> Result<Value, AegisHttpError> {
    execute_claimed_proposal_with_override(state, auth, id, proposal, None).await
}

pub(crate) async fn execute_claimed_proposal_with_override(
    state: &AppState,
    auth: &CitadelAuthenticated,
    id: i64,
    proposal: Value,
    override_payload: Option<Value>,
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
    let mut payload = proposal
        .get("payload")
        .cloned()
        .unwrap_or_else(|| json!({}));
    if let Some(overrides) = override_payload.as_ref() {
        apply_override_payload(&mut payload, overrides);
    }

    let opportunity_id = TenantDB::with_async(
        auth.tenant_id.clone(),
        auth.session_key_hash.clone(),
        move |db| db.find_opportunity_id_for_proposal(id),
    )
    .await
    .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!("Failed to read opportunity: {}", e)))?;

    let execution_result = if kind == "composite_plan" {
        execute_composite_plan(state, auth, opportunity_id, &payload, &title).await?
    } else {
        run_action(state, auth, opportunity_id, &kind, &payload, &title).await?
    };

    finish_proposal_success(auth, id).await?;
    Ok(execution_result)
}

async fn execute_composite_plan(
    state: &AppState,
    auth: &CitadelAuthenticated,
    opportunity_id: Option<i64>,
    payload: &Value,
    title: &str,
) -> Result<Value, AegisHttpError> {
    let steps = validate_composite_steps(payload)?;
    let total = steps.len();
    let mut completed = 0usize;
    let mut results: Vec<Value> = Vec::with_capacity(total);

    for (index, step) in steps.iter().enumerate() {
        let kind = step
            .get("kind")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .trim()
            .to_string();
        let step_data = step_payload(step);
        match run_action(state, auth, opportunity_id, &kind, &step_data, title).await {
            Ok(value) => {
                completed += 1;
                results.push(json!({
                    "index": index,
                    "kind": kind,
                    "status": "success",
                    "result": value,
                }));
            }
            Err(err) => {
                results.push(json!({
                    "index": index,
                    "kind": kind,
                    "status": "failed",
                    "error": err.to_string(),
                }));
                // Si el primer paso falla no se mutó nada: devolver error para
                // que la propuesta siga pendiente y pueda reintentarse.
                if index == 0 {
                    return Err(err);
                }
                break;
            }
        }
    }

    Ok(json!({
        "kind": "composite_plan",
        "status": if completed == total { "executed" } else { "partial" },
        "completed": completed,
        "total": total,
        "steps": results,
    }))
}

async fn finish_proposal_success(
    auth: &CitadelAuthenticated,
    proposal_id: i64,
) -> Result<(), AegisHttpError> {
    let now = Utc::now();
    TenantDB::with_async(
        auth.tenant_id.clone(),
        auth.session_key_hash.clone(),
        move |db| {
            db.resolve_proposal(proposal_id, "approved", None)?;
            db.mark_outbox_delivered_for_proposal(proposal_id, "ui_approve")?;
            if let Some(opportunity_id) = db.find_opportunity_id_for_proposal(proposal_id)? {
                advance_opportunity_to_executed(db, opportunity_id, now);
            }
            Ok(())
        },
    )
    .await
    .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!("Failed to close proposal: {}", e)))
}

fn advance_opportunity_to_executed(db: &TenantDB, opportunity_id: i64, now: chrono::DateTime<Utc>) {
    let Ok(Some(row)) = db.get_opportunity(opportunity_id) else {
        return;
    };
    let status = row
        .get("status")
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    let path: &[&str] = match status {
        "observing" => &["predicted", "prepared", "approved", "executed"],
        "predicted" => &["prepared", "approved", "executed"],
        "snoozed" => &["prepared", "approved", "executed"],
        "prepared" => &["approved", "executed"],
        "approved" => &["executed"],
        "auto_executed" => &["executed"],
        _ => &[],
    };
    for target in path {
        if let Err(err) =
            db.transition_opportunity(opportunity_id, target, "proposal_approved", now)
        {
            tracing::warn!(
                opportunity_id,
                target,
                error = %err,
                "CORE-469: opportunity transition deferred"
            );
            break;
        }
    }
}

async fn run_action(
    state: &AppState,
    auth: &CitadelAuthenticated,
    opportunity_id: Option<i64>,
    kind: &str,
    payload: &Value,
    title: &str,
) -> Result<Value, AegisHttpError> {
    match kind {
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
            if !amount.is_finite() || amount <= 0.0 {
                return Err(AegisHttpError::BadRequest(
                    "'amount' debe ser un número finito mayor a 0".to_string(),
                ));
            }
            let description = payload_str(payload, &["description", "title", "detail"])
                .unwrap_or_else(|| title.to_string());
            let raw_category = payload_str(payload, &["category"]).unwrap_or_default();
            let category =
                ank_core::enclave::normalize_expense_category(&raw_category, &description);
            let now = Utc::now();

            TenantDB::with_async(
                auth.tenant_id.clone(),
                auth.session_key_hash.clone(),
                move |db| {
                    let expense_id = db.add_expense(amount, &description, Some(&category))?;
                    let undo_id = db.create_undo_entry(
                        &NewUndoEntry {
                            opportunity_id,
                            action_kind: "log_expense".to_string(),
                            target_table: "expenses".to_string(),
                            target_record_id: expense_id.to_string(),
                            reverse_op: json!({
                                "op": "delete_expense",
                                "expense_id": expense_id,
                            }),
                            expires_at: None,
                        },
                        now,
                    )?;
                    if let Some(opportunity_id) = opportunity_id {
                        let _ = db.attach_undo_to_opportunity(opportunity_id, undo_id);
                    }
                    Ok(json!({
                        "kind": "log_expense",
                        "expense_id": expense_id,
                        "undo_id": undo_id,
                        "amount": amount,
                        "description": description,
                        "category": category,
                    }))
                },
            )
            .await
            .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!("Failed to log expense: {}", e)))
        }
        "create_reminder" => {
            let remind_at = payload_str(
                payload,
                &["remind_at", "when", "datetime", "start_at", "start"],
            )
            .ok_or_else(|| {
                AegisHttpError::BadRequest("Falta 'remind_at' en la propuesta".to_string())
            })?;
            let description = payload_str(payload, &["description", "title"])
                .unwrap_or_else(|| title.to_string());
            let recurrence = payload_str(payload, &["recurrence"]);
            let now = Utc::now();

            TenantDB::with_async(
                auth.tenant_id.clone(),
                auth.session_key_hash.clone(),
                move |db| {
                    let reminder_id = db.add_reminder_with_recurrence(
                        &remind_at,
                        &description,
                        recurrence.as_deref(),
                    )?;
                    let undo_id = db.create_undo_entry(
                        &NewUndoEntry {
                            opportunity_id,
                            action_kind: "create_reminder".to_string(),
                            target_table: "reminders".to_string(),
                            target_record_id: reminder_id.to_string(),
                            reverse_op: json!({
                                "op": "delete_reminder",
                                "reminder_id": reminder_id,
                            }),
                            expires_at: None,
                        },
                        now,
                    )?;
                    if let Some(opportunity_id) = opportunity_id {
                        let _ = db.attach_undo_to_opportunity(opportunity_id, undo_id);
                    }
                    Ok(json!({
                        "kind": "create_reminder",
                        "reminder_id": reminder_id,
                        "undo_id": undo_id,
                        "remind_at": remind_at,
                        "description": description,
                    }))
                },
            )
            .await
            .map_err(|e| {
                AegisHttpError::Internal(anyhow::anyhow!("Failed to create reminder: {}", e))
            })
        }
        "reschedule_reminder" => {
            let reminder_id = payload_i64(payload, &["reminder_id", "id"]).ok_or_else(|| {
                AegisHttpError::BadRequest("Falta 'reminder_id' en la propuesta".to_string())
            })?;
            let remind_at = payload_str(payload, &["remind_at", "when", "datetime", "start_at"]);
            let description = payload_str(payload, &["description", "title"]);
            let recurrence = payload_str(payload, &["recurrence"]);
            let now = Utc::now();

            TenantDB::with_async(
                auth.tenant_id.clone(),
                auth.session_key_hash.clone(),
                move |db| {
                    let snapshot = db.get_reminder_snapshot(reminder_id)?.ok_or_else(|| {
                        anyhow::anyhow!("Recordatorio #{} no encontrado", reminder_id)
                    })?;
                    let updated = db.update_reminder(
                        &reminder_id.to_string(),
                        remind_at.as_deref(),
                        description.as_deref(),
                        recurrence.as_deref(),
                    )?;
                    if updated == 0 {
                        anyhow::bail!("Recordatorio #{} no encontrado", reminder_id);
                    }
                    let undo_id = db.create_undo_entry(
                        &NewUndoEntry {
                            opportunity_id,
                            action_kind: "reschedule_reminder".to_string(),
                            target_table: "reminders".to_string(),
                            target_record_id: reminder_id.to_string(),
                            reverse_op: json!({
                                "op": "restore_reminder",
                                "reminder_id": reminder_id,
                                "snapshot": snapshot,
                            }),
                            expires_at: None,
                        },
                        now,
                    )?;
                    if let Some(opportunity_id) = opportunity_id {
                        let _ = db.attach_undo_to_opportunity(opportunity_id, undo_id);
                    }
                    Ok(json!({
                        "kind": "reschedule_reminder",
                        "reminder_id": reminder_id,
                        "undo_id": undo_id,
                        "remind_at": remind_at,
                    }))
                },
            )
            .await
            .map_err(|e| {
                AegisHttpError::Internal(anyhow::anyhow!("Failed to reschedule reminder: {}", e))
            })
        }
        "send_whatsapp" => {
            let pending_id = payload_str(payload, &["pending_wa_id", "pending_id"]);
            let to = payload_str(payload, &["to_jid", "to", "recipient"]);
            let text = payload_str(payload, &["text", "message", "body"]);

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

            Ok(json!({ "kind": "send_whatsapp", "delivery": delivery }))
        }
        "create_calendar_event" => {
            let summary =
                payload_str(payload, &["summary", "title"]).unwrap_or_else(|| title.to_string());
            let start = payload_str(
                payload,
                &["start", "start_at", "start_time", "start_date_time"],
            )
            .ok_or_else(|| {
                AegisHttpError::BadRequest("Falta 'start' en el evento de calendario".to_string())
            })?;
            let end = payload_str(payload, &["end", "end_at", "end_time", "end_date_time"])
                .or_else(|| infer_end_after_one_hour(&start))
                .ok_or_else(|| {
                    AegisHttpError::BadRequest(
                        "Falta 'end' y no se pudo inferir desde 'start'".to_string(),
                    )
                })?;
            let description = payload_str(payload, &["description", "rationale"]);
            let token = google_token(auth).await?;

            let event_body = json!({
                "summary": summary,
                "description": description,
                "start": { "dateTime": start },
                "end": { "dateTime": end },
            });
            let body = google_calendar_request(
                state,
                reqwest::Method::POST,
                "https://www.googleapis.com/calendar/v3/calendars/primary/events",
                &token,
                event_body,
            )
            .await?;

            Ok(json!({
                "kind": "create_calendar_event",
                "event_id": body.get("id").cloned().unwrap_or(Value::Null),
                "html_link": body.get("htmlLink").cloned().unwrap_or(Value::Null),
            }))
        }
        "reschedule_calendar_event" => {
            let event_id = payload_str(payload, &["event_id", "calendar_event_id", "event"])
                .ok_or_else(|| {
                    AegisHttpError::BadRequest(
                        "Falta 'event_id' para reprogramar el evento".to_string(),
                    )
                })?;
            let start = payload_str(
                payload,
                &["start", "start_at", "start_time", "start_date_time"],
            )
            .ok_or_else(|| {
                AegisHttpError::BadRequest("Falta 'start' en el evento de calendario".to_string())
            })?;
            let end = payload_str(payload, &["end", "end_at", "end_time", "end_date_time"])
                .or_else(|| infer_end_after_one_hour(&start))
                .ok_or_else(|| {
                    AegisHttpError::BadRequest(
                        "Falta 'end' y no se pudo inferir desde 'start'".to_string(),
                    )
                })?;
            let summary = payload_str(payload, &["summary", "title"]);
            let description = payload_str(payload, &["description", "rationale"]);
            let token = google_token(auth).await?;

            let mut event_body = json!({
                "start": { "dateTime": start },
                "end": { "dateTime": end },
            });
            if let Some(obj) = event_body.as_object_mut() {
                if let Some(summary) = summary {
                    obj.insert("summary".to_string(), Value::String(summary));
                }
                if let Some(description) = description {
                    obj.insert("description".to_string(), Value::String(description));
                }
            }
            if event_id.is_empty()
                || !event_id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
            {
                return Err(AegisHttpError::BadRequest(
                    "Invalid Google Calendar event_id".to_string(),
                ));
            }
            let url = format!(
                "https://www.googleapis.com/calendar/v3/calendars/primary/events/{}",
                event_id
            );
            let body =
                google_calendar_request(state, reqwest::Method::PATCH, &url, &token, event_body)
                    .await?;

            Ok(json!({
                "kind": "reschedule_calendar_event",
                "event_id": body.get("id").cloned().unwrap_or(Value::String(event_id)),
                "html_link": body.get("htmlLink").cloned().unwrap_or(Value::Null),
            }))
        }
        "send_telegram" => {
            let text = payload_str(payload, &["text", "message", "body"]).ok_or_else(|| {
                AegisHttpError::BadRequest("Falta 'text' en la propuesta de Telegram".to_string())
            })?;
            let override_chat_id = payload_i64(payload, &["chat_id"]);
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

            Ok(json!({
                "kind": "send_telegram",
                "chat_id": target_chat_id,
            }))
        }
        "web_action" => {
            let action = payload_str(payload, &["action"]).unwrap_or_else(|| "click".to_string());
            let ref_id = payload
                .get("ref_id")
                .and_then(|v| v.as_u64())
                .map(|n| n as usize);
            let selector = payload_str(payload, &["selector"]);
            let key = payload_str(payload, &["key"]);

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

            Ok(json!({
                "kind": "web_action",
                "action": action,
                "snapshot": snapshot,
            }))
        }
        "whatsapp_inbound" => {
            let reply_text = payload_str(payload, &["reply_text", "text"]);
            let to_jid = payload_str(payload, &["chat_jid", "to_jid", "to"]);
            if let (Some(to), Some(reply)) = (to_jid, reply_text) {
                let delivery = state
                    .whatsapp
                    .send_or_queue_message(&auth.tenant_id, &auth.session_key_hash, &to, &reply)
                    .await
                    .map_err(|e| AegisHttpError::BadGateway(format!("WhatsApp: {}", e)))?;
                Ok(json!({
                    "kind": "whatsapp_inbound",
                    "delivery": delivery,
                }))
            } else {
                Ok(json!({
                    "kind": "whatsapp_inbound",
                    "acknowledged": true,
                }))
            }
        }
        "web_watcher_change" | "gmail_anticipation" | "pre_meeting_prep" | "calendar_conflict" => {
            Ok(json!({
                "kind": kind,
                "acknowledged": true,
            }))
        }
        other => Err(AegisHttpError::BadRequest(format!(
            "Tipo de Action Card no soportado: {}",
            other
        ))),
    }
}

fn infer_end_after_one_hour(start: &str) -> Option<String> {
    chrono::DateTime::parse_from_rfc3339(start)
        .ok()
        .map(|dt| (dt + chrono::Duration::hours(1)).to_rfc3339())
}

async fn google_token(auth: &CitadelAuthenticated) -> Result<String, AegisHttpError> {
    let token = TenantDB::with_async(
        auth.tenant_id.clone(),
        auth.session_key_hash.clone(),
        |db| db.get_valid_access_token("google"),
    )
    .await
    .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!("Failed to read OAuth token: {}", e)))?;
    token.ok_or_else(|| {
        AegisHttpError::BadRequest(
            "Google Calendar no está conectado o el token expiró".to_string(),
        )
    })
}

async fn google_calendar_request(
    state: &AppState,
    method: reqwest::Method,
    url: &str,
    token: &str,
    body: Value,
) -> Result<Value, AegisHttpError> {
    let response = state
        .hal
        .http_client
        .request(method, url)
        .timeout(std::time::Duration::from_secs(15))
        .bearer_auth(token)
        .json(&body)
        .send()
        .await
        .map_err(|e| AegisHttpError::BadGateway(format!("Google Calendar: {}", e)))?;
    let status = response.status();
    let body: Value = response.json().await.unwrap_or_else(|_| json!({}));
    if !status.is_success() {
        return Err(AegisHttpError::BadGateway(format!(
            "Google Calendar rechazó la operación ({}): {}",
            status, body
        )));
    }
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_apply_override_payload_respects_allowlist() {
        let mut payload = json!({
            "text": "borrador original",
            "to_jid": "123",
            "unexpected": "keep",
        });
        let overrides = json!({
            "text": "borrador editado",
            "unexpected": "drop",
            "action": "delete",
        });
        apply_override_payload(&mut payload, &overrides);
        assert_eq!(payload["text"], "borrador editado");
        assert_eq!(payload["to_jid"], "123");
        assert_eq!(payload["unexpected"], "keep");
        assert!(payload.get("action").is_none());
    }

    #[test]
    fn test_composite_steps_validation_and_override() {
        let mut payload = json!({
            "composite_plan": {
                "steps": [
                    { "kind": "reschedule_calendar_event", "payload": { "event_id": "abc", "start": "2026-12-10T10:00:00Z" } },
                    { "kind": "send_whatsapp", "payload": { "to_jid": "123", "text": "aviso" } }
                ]
            }
        });
        let steps = validate_composite_steps(&payload).expect("valid plan");
        assert_eq!(steps.len(), 2);

        apply_override_payload(
            &mut payload,
            &json!({
                "steps": [{ "index": 1, "payload": { "text": "aviso editado" } }],
            }),
        );
        let steps = validate_composite_steps(&payload).expect("still valid");
        assert_eq!(steps[1]["payload"]["text"], "aviso editado");
        assert_eq!(steps[0]["payload"]["event_id"], "abc");
    }

    #[test]
    fn test_composite_rejects_unsupported_or_too_many_steps() {
        let too_many = json!({
            "steps": [
                { "kind": "log_expense" },
                { "kind": "log_expense" },
                { "kind": "log_expense" },
                { "kind": "log_expense" },
                { "kind": "log_expense" }
            ]
        });
        assert!(validate_composite_steps(&too_many).is_err());

        let unsupported = json!({ "steps": [{ "kind": "web_action" }] });
        assert!(validate_composite_steps(&unsupported).is_err());

        let empty = json!({ "steps": [] });
        assert!(validate_composite_steps(&empty).is_err());
    }
}
