use crate::citadel::CitadelAuthenticated;
use crate::error::AegisHttpError;
use crate::state::AppState;
use ank_core::enclave::{parse_db_datetime, TenantDB};
use axum::{
    extract::{Path, State},
    Json,
};
use serde_json::{json, Value};

// ── CORE-469 (EPIC 70): Undo determinístico en 1 clic ─────────────────────
//
// Revierte únicamente mutaciones locales 100% reversibles registradas en
// `proactive_undo_log` (gastos, recordatorios creados y reprogramados). No
// intenta deshacer envíos externos ni eventos de calendario.

enum UndoOutcome {
    Done(Value),
    NotFound,
    AlreadyUndone,
    Unavailable(String),
    Expired,
    TargetMissing(&'static str),
    Unsupported(String),
}

fn reverse_i64(reverse_op: &Value, key: &str) -> Option<i64> {
    reverse_op.get(key).and_then(|value| {
        value
            .as_i64()
            .or_else(|| value.as_str().and_then(|s| s.parse::<i64>().ok()))
    })
}

pub(super) async fn undo_proactive_action(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
    Path(undo_id): Path<i64>,
) -> Result<Json<Value>, AegisHttpError> {
    let now = chrono::Utc::now();
    let outcome = TenantDB::with_async(auth.tenant_id, auth.session_key_hash, move |db| {
        apply_undo(db, undo_id, now)
    })
    .await
    .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!("Failed to apply undo: {}", e)))?;

    match outcome {
        UndoOutcome::Done(value) => Ok(Json(value)),
        UndoOutcome::NotFound => Err(AegisHttpError::NotFound(
            "Entrada de Undo no encontrada".to_string(),
        )),
        UndoOutcome::AlreadyUndone => Err(AegisHttpError::BadRequest(
            "La acción ya fue revertida".to_string(),
        )),
        UndoOutcome::Unavailable(status) => Err(AegisHttpError::BadRequest(format!(
            "La entrada de Undo no está disponible ({})",
            status
        ))),
        UndoOutcome::Expired => Err(AegisHttpError::BadRequest(
            "La ventana de Undo expiró".to_string(),
        )),
        UndoOutcome::TargetMissing(target) => Err(AegisHttpError::NotFound(format!(
            "El registro original ya no existe en {}",
            target
        ))),
        UndoOutcome::Unsupported(op) => Err(AegisHttpError::BadRequest(format!(
            "Operación de Undo no soportada: {}",
            op
        ))),
    }
}

fn apply_undo(
    db: &TenantDB,
    undo_id: i64,
    now: chrono::DateTime<chrono::Utc>,
) -> anyhow::Result<UndoOutcome> {
    let Some(entry) = db.get_undo_entry(undo_id)? else {
        return Ok(UndoOutcome::NotFound);
    };
    let status = entry
        .get("status")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    match status.as_str() {
        "available" => {}
        "undone" => return Ok(UndoOutcome::AlreadyUndone),
        other => return Ok(UndoOutcome::Unavailable(other.to_string())),
    }

    let expires_at = entry
        .get("expires_at")
        .and_then(|v| v.as_str())
        .and_then(parse_db_datetime);
    if expires_at.map(|expires| expires <= now).unwrap_or(true) {
        let _ = db.mark_undo_status(undo_id, "expired", now);
        return Ok(UndoOutcome::Expired);
    }

    let action_kind = entry
        .get("action_kind")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    let reverse_op = entry
        .get("reverse_op")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let op = reverse_op
        .get("op")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();

    match op.as_str() {
        "delete_expense" => {
            let Some(expense_id) = reverse_i64(&reverse_op, "expense_id") else {
                return Ok(UndoOutcome::Unsupported(op));
            };
            if !db.delete_expense(expense_id)? {
                return Ok(UndoOutcome::TargetMissing("expenses"));
            }
        }
        "delete_reminder" => {
            let Some(reminder_id) = reverse_i64(&reverse_op, "reminder_id") else {
                return Ok(UndoOutcome::Unsupported(op));
            };
            if !db.delete_reminder_by_id(reminder_id)? {
                return Ok(UndoOutcome::TargetMissing("reminders"));
            }
        }
        "restore_reminder" => {
            let Some(reminder_id) = reverse_i64(&reverse_op, "reminder_id") else {
                return Ok(UndoOutcome::Unsupported(op));
            };
            let Some(snapshot) = reverse_op.get("snapshot") else {
                return Ok(UndoOutcome::Unsupported(op));
            };
            let remind_at = snapshot
                .get("remind_at")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            let description = snapshot
                .get("description")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            let reminder_status = snapshot
                .get("status")
                .and_then(|v| v.as_str())
                .unwrap_or("pending");
            let recurrence = snapshot
                .get("recurrence")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            if !db.restore_reminder_snapshot(
                reminder_id,
                remind_at,
                description,
                reminder_status,
                recurrence,
            )? {
                return Ok(UndoOutcome::TargetMissing("reminders"));
            }
        }
        "delete_open_loop" => {
            let Some(open_loop_id) = reverse_i64(&reverse_op, "open_loop_id") else {
                return Ok(UndoOutcome::Unsupported(op));
            };
            if !db.delete_open_loop(open_loop_id)? {
                return Ok(UndoOutcome::TargetMissing("open_loops"));
            }
        }
        "delete_briefing" => {
            let Some(key) = reverse_op.get("key").and_then(|v| v.as_str()) else {
                return Ok(UndoOutcome::Unsupported(op));
            };
            if key.trim().is_empty() {
                return Ok(UndoOutcome::Unsupported(op));
            }
            let _ = db.delete_kv_key(key)?;
        }
        _ => return Ok(UndoOutcome::Unsupported(op)),
    }

    db.mark_undo_status(undo_id, "undone", now)?;

    let opportunity_id = entry.get("opportunity_id").and_then(|v| v.as_i64());
    if let Some(opportunity_id) = opportunity_id {
        let opportunity = db.get_opportunity(opportunity_id)?;
        if let Some(opportunity) = opportunity {
            let current = opportunity
                .get("status")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            if current != "undone" {
                if let Err(err) =
                    db.transition_opportunity(opportunity_id, "undone", "user_undo", now)
                {
                    tracing::warn!(
                        opportunity_id,
                        status = %current,
                        error = %err,
                        "CORE-469: opportunity undo transition skipped"
                    );
                }
            }
            let kind = opportunity
                .get("kind")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            let _ = db.bump_proactive_feedback(kind, "anticipatory_undo", 0, 1);
        }
        // CORE-471: dos Undo consecutivos pausan la Standing Order y el evento
        // de utilidad queda registrado sin PII.
        if let Ok(Some(paused_order)) =
            db.record_standing_order_undo_for_opportunity(opportunity_id, now)
        {
            tracing::info!(
                standing_order_id = paused_order,
                "CORE-471: standing order auto-paused after consecutive undos"
            );
        }
    } else {
        // Sin oportunidad asociada, igual queda el evento agregado por kind.
        let kind = entry
            .get("action_kind")
            .and_then(|v| v.as_str())
            .unwrap_or("generic");
        let _ = db.record_feedback_event(kind, "undone", now);
    }

    Ok(UndoOutcome::Done(json!({
        "success": true,
        "undo_id": undo_id,
        "action_kind": action_kind,
        "opportunity_id": opportunity_id,
        "status": "undone",
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_reverse_i64_accepts_numbers_and_strings() {
        let op = json!({ "expense_id": 42, "reminder_id": "7" });
        assert_eq!(reverse_i64(&op, "expense_id"), Some(42));
        assert_eq!(reverse_i64(&op, "reminder_id"), Some(7));
        assert_eq!(reverse_i64(&op, "missing"), None);
    }
}
