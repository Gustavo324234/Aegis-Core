use crate::citadel::CitadelAuthenticated;
use crate::error::AegisHttpError;
use crate::state::AppState;
use ank_core::enclave::TenantDB;
use ank_core::whatsapp::{
    cancel_pending_messages, classify_inbound_whatsapp, get_rate_usage, get_require_confirmation,
    set_rate_config, set_require_confirmation, InboundWhatsappOutcome, WhatsAppRateConfig,
};
use axum::{
    extract::{Path, Query, State},
    http::HeaderMap,
    routing::{delete, get, post},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Deserialize, Default)]
pub struct DisconnectBody {
    #[serde(default)]
    logout: bool,
}

#[derive(Deserialize)]
pub struct SettingsBody {
    #[serde(default)]
    require_confirmation: Option<bool>,
    #[serde(default)]
    rate_config: Option<WhatsAppRateConfig>,
}

#[derive(Deserialize, Default)]
pub struct ChatsQuery {
    #[serde(default)]
    search: String,
    #[serde(default = "default_limit")]
    limit: usize,
}

fn default_limit() -> usize {
    20
}

async fn get_status(
    State(state): State<AppState>,
    auth: CitadelAuthenticated,
) -> Result<Json<Value>, AegisHttpError> {
    let snapshot = state
        .whatsapp
        .get_status(&auth.tenant_id, &auth.session_key_hash, true)
        .await
        .map_err(AegisHttpError::Internal)?;
    Ok(Json(snapshot))
}

async fn connect(
    State(state): State<AppState>,
    auth: CitadelAuthenticated,
) -> Result<Json<Value>, AegisHttpError> {
    let conn = state
        .whatsapp
        .connect(&auth.tenant_id)
        .await
        .map_err(|e| AegisHttpError::BadRequest(e.to_string()))?;
    Ok(Json(json!({ "connection": conn })))
}

async fn disconnect(
    State(state): State<AppState>,
    auth: CitadelAuthenticated,
    Json(body): Json<DisconnectBody>,
) -> Result<Json<Value>, AegisHttpError> {
    let conn = state
        .whatsapp
        .disconnect(&auth.tenant_id, body.logout)
        .await
        .map_err(AegisHttpError::Internal)?;
    Ok(Json(json!({ "connection": conn })))
}

async fn update_settings(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
    Json(body): Json<SettingsBody>,
) -> Result<Json<Value>, AegisHttpError> {
    let res = TenantDB::with_async(auth.tenant_id, auth.session_key_hash, move |db| {
        if let Some(enabled) = body.require_confirmation {
            set_require_confirmation(db, enabled)?;
        }
        if let Some(cfg) = body.rate_config {
            set_rate_config(db, cfg)?;
        }
        Ok(json!({
            "success": true,
            "require_confirmation": get_require_confirmation(db),
            "rate_usage": get_rate_usage(db),
        }))
    })
    .await
    .map_err(AegisHttpError::Internal)?;

    Ok(Json(res))
}

async fn list_chats(
    State(state): State<AppState>,
    auth: CitadelAuthenticated,
    Query(query): Query<ChatsQuery>,
) -> Result<Json<Value>, AegisHttpError> {
    let data = state
        .whatsapp
        .list_chats(&auth.tenant_id, Some(&query.search), query.limit)
        .await
        .map_err(|e| AegisHttpError::BadRequest(e.to_string()))?;
    Ok(Json(data))
}

async fn confirm_pending(
    State(state): State<AppState>,
    auth: CitadelAuthenticated,
    Path(pending_id): Path<String>,
) -> Result<Json<Value>, AegisHttpError> {
    let res = state
        .whatsapp
        .confirm_pending_and_send(&auth.tenant_id, &auth.session_key_hash, Some(&pending_id))
        .await
        .map_err(|e| AegisHttpError::BadRequest(e.to_string()))?;
    Ok(Json(res))
}

async fn cancel_pending(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
    Path(pending_id): Path<String>,
) -> Result<Json<Value>, AegisHttpError> {
    let removed = TenantDB::with_async(auth.tenant_id, auth.session_key_hash, move |db| {
        cancel_pending_messages(db, Some(&pending_id))
    })
    .await
    .map_err(AegisHttpError::Internal)?;
    Ok(Json(json!({ "success": true, "removed": removed })))
}

#[derive(Deserialize)]
pub struct InboundWebhookBody {
    pub tenant: String,
    #[serde(rename = "chatJid")]
    pub chat_jid: String,
    #[serde(rename = "isGroup", default)]
    pub is_group: bool,
    #[serde(rename = "senderName", default)]
    pub sender_name: String,
    #[serde(rename = "senderPhone", default)]
    pub sender_phone: String,
    pub text: String,
    #[serde(default)]
    pub timestamp: u64,
}

async fn handle_internal_inbound(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<InboundWebhookBody>,
) -> Result<Json<Value>, AegisHttpError> {
    let auth_header = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if !state.whatsapp.verify_bridge_secret(auth_header) {
        return Err(AegisHttpError::Forbidden(
            "Invalid bridge secret".to_string(),
        ));
    }

    let session_key = {
        let live = state.live_sessions.read().await;
        live.get(&body.tenant).cloned()
    };
    let session_key = match session_key {
        Some(sk) if !sk.is_empty() => sk,
        _ => {
            let enclave = {
                let citadel = state.citadel.lock().await;
                citadel.enclave.clone()
            };
            enclave
                .get_tenant_24_7_config(&body.tenant)
                .await
                .ok()
                .flatten()
                .map(|c| c.session_key_hash)
                .unwrap_or_default()
        }
    };
    if session_key.is_empty() {
        return Ok(Json(json!({ "status": "ignored_no_session" })));
    }

    let chat_jid = body.chat_jid.clone();
    let is_group = body.is_group;
    let sender_phone = body.sender_phone.clone();
    let sender_name = body.sender_name.clone();
    let text = body.text.clone();

    let outcome = TenantDB::with_async(body.tenant.clone(), session_key.clone(), move |db| {
        classify_inbound_whatsapp(db, is_group, &chat_jid, &sender_phone, &sender_name, &text)
    })
    .await
    .map_err(AegisHttpError::Internal)?;

    match outcome {
        InboundWhatsappOutcome::ProposalCreated {
            proposal_id,
            priority,
            summary,
        } => {
            let _ = state
                .outbox_router
                .dispatch(
                    &body.tenant,
                    &session_key,
                    Some(proposal_id),
                    &summary,
                    &priority,
                    Some(json!({
                        "id": proposal_id,
                        "kind": "whatsapp_inbound",
                        "title": summary,
                        "priority": priority,
                    })),
                )
                .await;
            Ok(Json(
                json!({ "status": "proposal_created", "proposal_id": proposal_id }),
            ))
        }
        InboundWhatsappOutcome::QuickReplyHandled(msg) => {
            if !body.chat_jid.trim().is_empty() {
                let _ = state
                    .whatsapp
                    .send_or_queue_message(&body.tenant, &session_key, &body.chat_jid, &msg)
                    .await;
            }
            Ok(Json(
                json!({ "status": "quick_reply_handled", "summary": msg }),
            ))
        }
        InboundWhatsappOutcome::Ignored => Ok(Json(json!({ "status": "ignored" }))),
    }
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/status", get(get_status))
        .route("/connect", post(connect))
        .route("/disconnect", post(disconnect))
        .route("/settings", post(update_settings))
        .route("/chats", get(list_chats))
        .route("/pending/:id/confirm", post(confirm_pending))
        .route("/pending/:id", delete(cancel_pending))
        .route("/internal/inbound", post(handle_internal_inbound))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_whatsapp_request_body_deserialization() {
        let d_default: DisconnectBody = serde_json::from_str("{}").unwrap();
        assert!(!d_default.logout);

        let d_logout: DisconnectBody = serde_json::from_str(r#"{"logout":true}"#).unwrap();
        assert!(d_logout.logout);

        let q: ChatsQuery = serde_json::from_str("{}").unwrap();
        assert_eq!(q.search, "");
        assert_eq!(q.limit, 20);

        let s: SettingsBody = serde_json::from_str(r#"{"require_confirmation":false}"#).unwrap();
        assert_eq!(s.require_confirmation, Some(false));
        assert!(s.rate_config.is_none());
    }
}
