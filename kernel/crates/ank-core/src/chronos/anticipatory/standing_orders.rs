use crate::enclave::{normalize_expense_category, NewUndoEntry, TenantDB};
use anyhow::Result;
use chrono::{DateTime, Utc};
use serde_json::{json, Value};

// ── CORE-471 (EPIC 70): Autonomía Nivel 3 con frontera dura ────────────────
//
// Sólo `REVERSIBLE_LOCAL_ACTIONS` pueden auto-ejecutarse bajo una Standing
// Order, siempre con entrada en `proactive_undo_log`. Cualquier acción externa
// o irreversible queda fuera del enum y se degrada a confirmación manual.

/// Allowlist dura de acciones locales 100% reversibles en `TenantDB`.
pub const REVERSIBLE_LOCAL_ACTIONS: &[&str] = &[
    "log_expense",
    "create_reminder",
    "reschedule_reminder",
    "track_open_loop",
    "prepare_briefing",
];

/// Enum cerrado: una acción irreversible no puede construirse como Nivel 3.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReversibleLocalAction {
    LogExpense,
    CreateReminder,
    RescheduleReminder,
    TrackOpenLoop,
    PrepareBriefing,
}

impl ReversibleLocalAction {
    pub fn from_kind(raw: &str) -> Option<Self> {
        match raw.trim().to_lowercase().as_str() {
            "log_expense" => Some(Self::LogExpense),
            "create_reminder" => Some(Self::CreateReminder),
            "reschedule_reminder" => Some(Self::RescheduleReminder),
            "track_open_loop" => Some(Self::TrackOpenLoop),
            "prepare_briefing" => Some(Self::PrepareBriefing),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::LogExpense => "log_expense",
            Self::CreateReminder => "create_reminder",
            Self::RescheduleReminder => "reschedule_reminder",
            Self::TrackOpenLoop => "track_open_loop",
            Self::PrepareBriefing => "prepare_briefing",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AutoExecDecision {
    AutoExecute { order_id: i64, order_name: String },
    DegradeToPrepared { reason: &'static str },
}

/// Traduce el `kind` de una oportunidad consolidada a la acción local
/// reversible que puede auto-ejecutarse, junto con el `trigger_kind` de la
/// Standing Order que la habilita. Si no existe traducción segura, devuelve
/// `None` (la oportunidad queda en `prepared`).
pub fn action_for_opportunity(
    kind: &str,
    payload: &Value,
    now: DateTime<Utc>,
) -> Option<(ReversibleLocalAction, &'static str, Value)> {
    let signals = payload
        .get("signals")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let first_signal = signals.first();
    let entity_str = |key: &str| -> String {
        payload
            .get(key)
            .or_else(|| first_signal.and_then(|s| s.get(key)))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .unwrap_or("")
            .to_string()
    };
    let confirm_at = (now + chrono::Duration::hours(2))
        .format("%Y-%m-%d %H:%M")
        .to_string();
    let followup_at = (now + chrono::Duration::days(1) + chrono::Duration::hours(9))
        .format("%Y-%m-%d %H:%M")
        .to_string();

    match kind {
        "payment_reconciliation"
        | "payment_detected"
        | "payment_anomaly"
        | "log_expense"
        | "gmail_anticipation" => {
            let amount = payload.get("amount").and_then(|v| v.as_f64()).or_else(|| {
                payload
                    .get("composite_plan")
                    .and_then(|p| p.get("steps"))
                    .and_then(|s| s.as_array())
                    .and_then(|arr| {
                        arr.iter().find_map(|step| {
                            (step.get("action").and_then(|a| a.as_str()) == Some("log_expense"))
                                .then(|| {
                                    step.get("amount").and_then(|v| v.as_f64()).or_else(|| {
                                        step.get("payload")
                                            .and_then(|p| p.get("amount"))
                                            .and_then(|v| v.as_f64())
                                    })
                                })
                                .flatten()
                        })
                    })
            })?;
            if amount <= 0.0 {
                return None;
            }
            let description = {
                let d = entity_str("description");
                if d.is_empty() {
                    "Gasto detectado".to_string()
                } else {
                    d
                }
            };
            let raw_category = entity_str("category");
            let category = normalize_expense_category(&raw_category, &description);
            Some((
                ReversibleLocalAction::LogExpense,
                "log_expense",
                json!({
                    "amount": amount,
                    "description": description,
                    "category": category,
                }),
            ))
        }
        "reminder_reschedule" | "reminder_overdue" | "create_reminder" => {
            let reminder_id = payload
                .get("reminder_id")
                .or_else(|| first_signal.and_then(|s| s.get("reminder_id")))
                .and_then(|v| v.as_i64());
            if let Some(reminder_id) = reminder_id {
                let description = entity_str("description");
                let mut params = json!({
                    "reminder_id": reminder_id,
                    "remind_at": confirm_at,
                });
                if !description.is_empty() {
                    if let Some(obj) = params.as_object_mut() {
                        obj.insert("description".to_string(), Value::String(description));
                    }
                }
                return Some((
                    ReversibleLocalAction::RescheduleReminder,
                    "reschedule_reminder",
                    params,
                ));
            }
            let raw_desc = entity_str("description");
            let description = if !raw_desc.is_empty() {
                raw_desc
            } else {
                let raw_summary = entity_str("summary");
                if !raw_summary.is_empty() {
                    raw_summary
                } else {
                    "Recordatorio de seguimiento".to_string()
                }
            };
            Some((
                ReversibleLocalAction::CreateReminder,
                "create_reminder",
                json!({
                    "remind_at": confirm_at,
                    "description": description,
                }),
            ))
        }
        "open_loop_followup" | "open_loop_due" | "open_loop_waiting" => {
            let raw_topic = entity_str("topic");
            let topic = if raw_topic.is_empty() {
                "Seguimiento de compromiso".to_string()
            } else {
                raw_topic
            };
            Some((
                ReversibleLocalAction::TrackOpenLoop,
                "track_open_loop",
                json!({
                    "kind": "user_promised",
                    "person_hint": entity_str("person_hint"),
                    "topic": topic,
                    "due_at": followup_at,
                }),
            ))
        }
        "calendar_rearrange"
        | "calendar_conflict"
        | "calendar_conflict_imminent"
        | "pre_meeting_prep" => Some((
            ReversibleLocalAction::PrepareBriefing,
            "pre_meeting_prep",
            json!({
                "title": entity_str("title"),
                "text": format!("Briefing anticipatorio listo: {}", entity_str("kind")),
            }),
        )),
        _ => None,
    }
}

/// Extrae el importe relevante del payload/entidades para evaluar topes.
fn payload_amount(payload: &Value) -> Option<f64> {
    payload.get("amount").and_then(|v| v.as_f64()).or_else(|| {
        payload
            .get("signals")
            .and_then(|v| v.as_array())
            .and_then(|arr| {
                arr.iter()
                    .find_map(|s| s.get("amount").and_then(|v| v.as_f64()))
            })
    })
}

fn payload_person_ids(payload: &Value) -> Vec<i64> {
    let mut out = Vec::new();
    let collect = |value: Option<&Value>, out: &mut Vec<i64>| {
        if let Some(arr) = value.and_then(|v| v.as_array()) {
            for item in arr {
                if let Some(n) = item.as_i64() {
                    out.push(n);
                }
            }
        } else if let Some(n) = value.and_then(|v| v.as_i64()) {
            out.push(n);
        }
    };
    collect(payload.get("person_ids"), &mut out);
    collect(payload.get("person_id"), &mut out);
    if let Some(signals) = payload.get("signals").and_then(|v| v.as_array()) {
        for s in signals {
            collect(s.get("person_ids"), &mut out);
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// Evalúa `conditions_json` contra el payload/entidades de la oportunidad.
pub fn conditions_match(conditions: &Value, payload: &Value, params: &Value) -> bool {
    let Some(cond) = conditions.as_object() else {
        // Fail closed if standing order conditions are corrupted or not a JSON object.
        return false;
    };
    if let Some(max_amount) = cond.get("max_amount").and_then(|v| v.as_f64()) {
        match params
            .get("amount")
            .and_then(|v| v.as_f64())
            .or_else(|| payload_amount(payload))
        {
            Some(amount) if amount <= max_amount => {}
            _ => return false,
        }
    }
    if let Some(min_amount) = cond.get("min_amount").and_then(|v| v.as_f64()) {
        match params
            .get("amount")
            .and_then(|v| v.as_f64())
            .or_else(|| payload_amount(payload))
        {
            Some(amount) if amount >= min_amount => {}
            _ => return false,
        }
    }
    if let Some(expected) = cond.get("person_ids").and_then(|v| v.as_array()) {
        let expected_ids: Vec<i64> = expected.iter().filter_map(|v| v.as_i64()).collect();
        if !expected_ids.is_empty() {
            let actual = payload_person_ids(payload);
            if !actual.iter().any(|id| expected_ids.contains(id)) {
                return false;
            }
        }
    }
    if let Some(packages) = cond.get("trusted_packages").and_then(|v| v.as_array()) {
        let allowed: Vec<&str> = packages.iter().filter_map(|v| v.as_str()).collect();
        if !allowed.is_empty() {
            let package = payload
                .get("package")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if package.is_empty() || !allowed.contains(&package) {
                return false;
            }
        }
    }
    true
}

/// Decisión Nivel 3. El orden de las guardias es deliberado: primero la
/// allowlist dura, luego la inmunidad anti-prompt-injection y por último la
/// orden explícita del usuario.
pub fn evaluate_auto_execution(
    order: Option<&Value>,
    action_kind: &str,
    trusted_level0: bool,
    payload: &Value,
    params: &Value,
) -> AutoExecDecision {
    if ReversibleLocalAction::from_kind(action_kind).is_none() {
        return AutoExecDecision::DegradeToPrepared {
            reason: "irreversible_or_unknown_action",
        };
    }
    if !trusted_level0 {
        return AutoExecDecision::DegradeToPrepared {
            reason: "untrusted_external_signal",
        };
    }
    let Some(order) = order else {
        return AutoExecDecision::DegradeToPrepared {
            reason: "no_standing_order",
        };
    };
    let enabled = order
        .get("enabled")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if !enabled {
        return AutoExecDecision::DegradeToPrepared {
            reason: "standing_order_disabled",
        };
    }
    let mode = order
        .get("mode")
        .and_then(|v| v.as_str())
        .unwrap_or("always_prepare");
    if mode != "auto_execute_with_undo" {
        return AutoExecDecision::DegradeToPrepared {
            reason: "standing_order_requires_confirmation",
        };
    }
    let conditions = order
        .get("conditions")
        .cloned()
        .unwrap_or_else(|| json!({}));
    if !conditions_match(&conditions, payload, params) {
        return AutoExecDecision::DegradeToPrepared {
            reason: "conditions_not_met",
        };
    }
    let order_id = order.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
    let order_name = order
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    AutoExecDecision::AutoExecute {
        order_id,
        order_name,
    }
}

/// Ejecuta una acción local reversible y crea SIEMPRE su entrada de Undo.
/// Devuelve `Ok(Some(undo_id))` si hubo mutación, `Ok(None)` si no hacía falta.
pub fn execute_reversible_action(
    db: &TenantDB,
    opportunity_id: Option<i64>,
    action: ReversibleLocalAction,
    params: &Value,
    now: DateTime<Utc>,
) -> Result<Option<i64>> {
    let undo = match action {
        ReversibleLocalAction::LogExpense => {
            let amount = params
                .get("amount")
                .and_then(|v| v.as_f64())
                .filter(|a| *a > 0.0)
                .ok_or_else(|| anyhow::anyhow!("log_expense requires a positive amount"))?;
            let description = params
                .get("description")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("Gasto detectado");
            let raw_category = params
                .get("category")
                .and_then(|v| v.as_str())
                .unwrap_or("general");
            let category = normalize_expense_category(raw_category, description);
            let expense_id = db.add_expense(amount, description, Some(&category))?;
            Some((
                NewUndoEntry {
                    opportunity_id,
                    action_kind: "log_expense".to_string(),
                    target_table: "expenses".to_string(),
                    target_record_id: expense_id.to_string(),
                    reverse_op: json!({ "op": "delete_expense", "expense_id": expense_id }),
                    expires_at: None,
                },
                now,
            ))
        }
        ReversibleLocalAction::CreateReminder => {
            let remind_at = params
                .get("remind_at")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| anyhow::anyhow!("create_reminder requires remind_at"))?;
            let description = params
                .get("description")
                .or_else(|| params.get("summary"))
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("Recordatorio de seguimiento");
            let recurrence = params.get("recurrence").and_then(|v| v.as_str());
            let reminder_id =
                db.add_reminder_with_recurrence(remind_at, description, recurrence)?;
            Some((
                NewUndoEntry {
                    opportunity_id,
                    action_kind: "create_reminder".to_string(),
                    target_table: "reminders".to_string(),
                    target_record_id: reminder_id.to_string(),
                    reverse_op: json!({ "op": "delete_reminder", "reminder_id": reminder_id }),
                    expires_at: None,
                },
                now,
            ))
        }
        ReversibleLocalAction::RescheduleReminder => {
            let reminder_id = params
                .get("reminder_id")
                .and_then(|v| v.as_i64())
                .ok_or_else(|| anyhow::anyhow!("reschedule_reminder requires reminder_id"))?;
            let snapshot = db
                .get_reminder_snapshot(reminder_id)?
                .ok_or_else(|| anyhow::anyhow!("Reminder #{} not found", reminder_id))?;
            let remind_at = params.get("remind_at").and_then(|v| v.as_str());
            let description = params.get("description").and_then(|v| v.as_str());
            let recurrence = params.get("recurrence").and_then(|v| v.as_str());
            let updated =
                db.update_reminder(&reminder_id.to_string(), remind_at, description, recurrence)?;
            if updated == 0 {
                anyhow::bail!("Reminder #{} not found", reminder_id);
            }
            Some((
                NewUndoEntry {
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
            ))
        }
        ReversibleLocalAction::TrackOpenLoop => {
            let loop_kind = params
                .get("kind")
                .and_then(|v| v.as_str())
                .unwrap_or("user_promised");
            let person_hint = params
                .get("person_hint")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let topic = params
                .get("topic")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("Seguimiento de compromiso");
            let due_at = params.get("due_at").and_then(|v| v.as_str());
            let (loop_id, created) =
                db.upsert_open_loop(loop_kind, person_hint, topic, due_at, now)?;
            if created {
                Some((
                    NewUndoEntry {
                        opportunity_id,
                        action_kind: "track_open_loop".to_string(),
                        target_table: "open_loops".to_string(),
                        target_record_id: loop_id.to_string(),
                        reverse_op: json!({ "op": "delete_open_loop", "open_loop_id": loop_id }),
                        expires_at: None,
                    },
                    now,
                ))
            } else {
                None
            }
        }
        ReversibleLocalAction::PrepareBriefing => {
            let Some(opportunity_id) = opportunity_id else {
                return Ok(None);
            };
            let title = params
                .get("title")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("Briefing anticipatorio");
            let text = params
                .get("text")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(title);
            let key = format!("proactive_briefing:{}", opportunity_id);
            db.set_kv(&key, &json!({ "title": title, "text": text }).to_string())?;
            Some((
                NewUndoEntry {
                    opportunity_id: Some(opportunity_id),
                    action_kind: "prepare_briefing".to_string(),
                    target_table: "kv_store".to_string(),
                    target_record_id: key.clone(),
                    reverse_op: json!({ "op": "delete_briefing", "key": key }),
                    expires_at: None,
                },
                now,
            ))
        }
    };

    let Some((entry, created_at)) = undo else {
        return Ok(None);
    };
    let undo_id = db.create_undo_entry(&entry, created_at)?;
    if let Some(opportunity_id) = opportunity_id {
        let _ = db.attach_undo_to_opportunity(opportunity_id, undo_id);
    }
    Ok(Some(undo_id))
}
