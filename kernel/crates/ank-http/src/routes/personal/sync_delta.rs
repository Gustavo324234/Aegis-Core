use crate::citadel::CitadelAuthenticated;
use crate::error::AegisHttpError;
use crate::routes::chat_history::{parse_all_chat_history, ChatMessage};
use crate::state::AppState;
use ank_core::enclave::TenantDB;
use axum::{
    extract::{Query, State},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Deserialize)]
pub struct SyncDeltaQuery {
    #[serde(default)]
    pub since: Option<i64>,
    #[serde(default)]
    pub limit: Option<usize>,
}

fn parse_rfc3339_epoch_ms(ts: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(ts.trim())
        .ok()
        .map(|dt| dt.timestamp_millis())
}

pub(super) fn filter_messages_since(
    messages: Vec<ChatMessage>,
    since_ms: i64,
    limit: usize,
) -> Vec<Value> {
    let mut filtered: Vec<Value> = messages
        .into_iter()
        .filter_map(|m| {
            let ts_ms = parse_rfc3339_epoch_ms(&m.timestamp)?;
            if ts_ms > since_ms {
                Some(json!({
                    "role": m.role,
                    "content": m.content,
                    "timestamp": m.timestamp,
                    "timestamp_ms": ts_ms,
                }))
            } else {
                None
            }
        })
        .collect();
    if filtered.len() > limit {
        filtered = filtered.split_off(filtered.len() - limit);
    }
    filtered
}

pub(super) async fn get_sync_delta(
    State(state): State<AppState>,
    auth: CitadelAuthenticated,
    Query(query): Query<SyncDeltaQuery>,
) -> Result<Json<Value>, AegisHttpError> {
    let since_ms = query.since.unwrap_or(0).max(0);
    let limit = query.limit.unwrap_or(50).clamp(1, 200);

    let log_path = state
        .config
        .data_dir
        .join("users")
        .join(&auth.tenant_id)
        .join("workspace")
        .join("chat_history.log");

    let raw_log = tokio::fs::read_to_string(&log_path)
        .await
        .unwrap_or_default();
    let parsed_msgs = parse_all_chat_history(&raw_log);
    let messages = filter_messages_since(parsed_msgs, since_ms, limit);

    let (proactive_cards, opportunities, proactive_undo_log, standing_orders, settings) =
        TenantDB::with_async(auth.tenant_id, auth.session_key_hash, move |db| {
            let cards = db.list_proposals_since(since_ms, limit as u32)?;
            let opportunities = db.list_opportunities_since(since_ms, limit as u32)?;
            let undo_log = db.list_undo_since(since_ms, limit as u32)?;
            // CORE-471: claves aditivas para la app móvil.
            let standing_orders = db.list_standing_orders(true)?;
            let settings = db.get_anticipatory_settings()?;
            Ok((cards, opportunities, undo_log, standing_orders, settings))
        })
        .await
        .map_err(|e| AegisHttpError::Kernel(e.to_string()))?;

    let server_cursor_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(since_ms);

    Ok(Json(json!({
        "server_cursor_ms": server_cursor_ms,
        "messages": messages,
        "proactive_cards": proactive_cards,
        // CORE-469: dominio anticipatorio para la app móvil. Claves nuevas y
        // aditivas: los clientes existentes siguen leyendo `proactive_cards`.
        "opportunities": opportunities,
        "proactive_undo_log": proactive_undo_log,
        "standing_orders": standing_orders,
        "anticipatory_mode": settings.mode.as_str(),
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_filter_messages_since_respects_cursor_and_limit() {
        let msgs = vec![
            ChatMessage {
                role: "user".into(),
                content: "old".into(),
                timestamp: "2026-12-06T10:00:00+00:00".into(),
            },
            ChatMessage {
                role: "assistant".into(),
                content: "new1".into(),
                timestamp: "2026-12-06T10:05:00+00:00".into(),
            },
            ChatMessage {
                role: "user".into(),
                content: "new2".into(),
                timestamp: "2026-12-06T10:06:00+00:00".into(),
            },
        ];
        let cutoff = parse_rfc3339_epoch_ms("2026-12-06T10:01:00+00:00").unwrap_or(0);
        let out = filter_messages_since(msgs, cutoff, 1);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0]["content"], "new2");
    }
}
