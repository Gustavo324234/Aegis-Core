//! OpenAI-compatible stateless inference gateway (`/v1/*`) and scoped virtual
//! API key management (`/api/router/v3/virtual-keys`).
//!
//! Security boundary:
//! - Virtual keys (`sk-aegis-...`) are strictly scoped to `inference`.
//! - `/v1/chat/completions` performs stateless routing through Cognitive Router v3
//!   ONLY: no ReAct loop, no tool execution, no filesystem/git access, and no
//!   tenant memory injection.

use crate::citadel::CitadelAuthenticated;
use crate::error::AegisHttpError;
use crate::state::AppState;
use ank_core::enclave::master::VirtualKeyRecord;
use ank_core::pcb::{TaskType, PCB};
use axum::{
    extract::{Path, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{delete, get, post},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::time::Duration;

const MAX_FAILOVER_ATTEMPTS: usize = 3;
const REQUIRED_INFERENCE_SCOPE: &str = "inference";

pub fn management_router() -> Router<AppState> {
    Router::new()
        .route("/", get(list_virtual_keys).post(create_virtual_key))
        .route("/:key_id", delete(revoke_virtual_key))
}

pub fn v1_router() -> Router<AppState> {
    Router::new()
        .route("/models", get(list_models))
        .route("/chat/completions", post(chat_completions))
}

#[derive(Deserialize)]
struct CreateVirtualKeyRequest {
    #[serde(default)]
    label: String,
}

async fn list_virtual_keys(
    State(state): State<AppState>,
    auth: CitadelAuthenticated,
) -> Result<Json<Value>, AegisHttpError> {
    let enclave = {
        let citadel = state.citadel.lock().await;
        citadel.enclave.clone()
    };
    let keys = enclave
        .list_virtual_keys(&auth.tenant_id)
        .await
        .map_err(AegisHttpError::Internal)?;
    Ok(Json(json!({ "keys": keys })))
}

async fn create_virtual_key(
    State(state): State<AppState>,
    auth: CitadelAuthenticated,
    Json(body): Json<CreateVirtualKeyRequest>,
) -> Result<Json<Value>, AegisHttpError> {
    let enclave = {
        let citadel = state.citadel.lock().await;
        citadel.enclave.clone()
    };
    let created = enclave
        .create_virtual_key(&auth.tenant_id, &body.label, REQUIRED_INFERENCE_SCOPE)
        .await
        .map_err(AegisHttpError::Internal)?;
    Ok(Json(json!(created)))
}

async fn revoke_virtual_key(
    State(state): State<AppState>,
    auth: CitadelAuthenticated,
    Path(key_id): Path<String>,
) -> Result<Json<Value>, AegisHttpError> {
    let enclave = {
        let citadel = state.citadel.lock().await;
        citadel.enclave.clone()
    };
    let revoked = enclave
        .revoke_virtual_key(&auth.tenant_id, &key_id)
        .await
        .map_err(AegisHttpError::Internal)?;
    if !revoked {
        return Err(AegisHttpError::BadRequest(
            "Virtual key not found or already revoked".into(),
        ));
    }
    Ok(Json(json!({ "status": "revoked", "key_id": key_id })))
}

fn extract_bearer_token(headers: &HeaderMap) -> Option<String> {
    let raw = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let trimmed = raw.trim();
    let token = trimmed
        .strip_prefix("Bearer ")
        .or_else(|| trimmed.strip_prefix("bearer "))?
        .trim();
    if token.is_empty() {
        None
    } else {
        Some(token.to_string())
    }
}

async fn authenticate_virtual_key(
    state: &AppState,
    headers: &HeaderMap,
) -> Result<VirtualKeyRecord, Response> {
    let Some(token) = extract_bearer_token(headers) else {
        return Err((
            StatusCode::UNAUTHORIZED,
            Json(json!({
                "error": {
                    "message": "Missing Authorization: Bearer sk-aegis-... header",
                    "type": "invalid_request_error"
                }
            })),
        )
            .into_response());
    };
    let enclave = {
        let citadel = state.citadel.lock().await;
        citadel.enclave.clone()
    };
    match enclave.verify_virtual_key(&token).await {
        Ok(Some(record)) if record.scope == REQUIRED_INFERENCE_SCOPE => Ok(record),
        Ok(Some(_)) => Err((
            StatusCode::FORBIDDEN,
            Json(json!({
                "error": {
                    "message": "Virtual key lacks required 'inference' scope",
                    "type": "permission_error"
                }
            })),
        )
            .into_response()),
        Ok(None) => Err((
            StatusCode::UNAUTHORIZED,
            Json(json!({
                "error": {
                    "message": "Invalid or revoked virtual API key",
                    "type": "invalid_request_error"
                }
            })),
        )
            .into_response()),
        Err(e) => Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({
                "error": {
                    "message": format!("Authentication backend error: {e}"),
                    "type": "server_error"
                }
            })),
        )
            .into_response()),
    }
}

async fn list_models(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(resp) = authenticate_virtual_key(&state, &headers).await {
        return resp;
    }
    let entries = state.router.read().await.catalog_entries().await;
    let data: Vec<Value> = entries
        .into_iter()
        .map(|entry| {
            json!({
                "id": entry.model_id,
                "object": "model",
                "owned_by": entry.provider,
                "free_tier_eligible": entry.free_tier_eligible,
                "is_local": entry.is_local,
            })
        })
        .collect();
    (
        StatusCode::OK,
        Json(json!({ "object": "list", "data": data })),
    )
        .into_response()
}

#[derive(Debug, Deserialize)]
struct ChatCompletionsRequest {
    #[serde(default)]
    model: Option<String>,
    messages: Vec<Value>,
    #[serde(default)]
    temperature: Option<f32>,
    #[serde(default)]
    max_tokens: Option<u32>,
    #[serde(default)]
    stream: Option<bool>,
}

fn validate_chat_request(req: &ChatCompletionsRequest) -> Result<(), &'static str> {
    if req.messages.is_empty() {
        return Err("'messages' must contain at least one item");
    }
    Ok(())
}

fn format_sse_chunk(model: &str, content: &str) -> String {
    let chunk = json!({
        "id": format!("chatcmpl-{}", uuid::Uuid::new_v4().simple()),
        "object": "chat.completion.chunk",
        "created": chrono::Utc::now().timestamp(),
        "model": model,
        "choices": [{
            "index": 0,
            "delta": { "role": "assistant", "content": content },
            "finish_reason": "stop"
        }]
    });
    format!("data: {chunk}\n\ndata: [DONE]\n\n")
}

async fn chat_completions(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<ChatCompletionsRequest>,
) -> Response {
    let key_record = match authenticate_virtual_key(&state, &headers).await {
        Ok(rec) => rec,
        Err(resp) => return resp,
    };

    if let Err(msg) = validate_chat_request(&req) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": { "message": msg, "type": "invalid_request_error" } })),
        )
            .into_response();
    }

    let wants_stream = req.stream.unwrap_or(false);
    let mut pcb = PCB::new(key_record.tenant_id.clone(), 5, String::new());
    pcb.tenant_id = Some(key_record.tenant_id.clone());
    pcb.task_type = TaskType::Chat;
    pcb.is_master = false;
    if let Some(ref model_req) = req.model {
        let trimmed = model_req.trim();
        if !trimmed.is_empty() && !trimmed.eq_ignore_ascii_case("auto") {
            pcb.model_override = Some(trimmed.to_string());
        }
    }

    let http_client = match reqwest::Client::builder()
        .timeout(Duration::from_secs(90))
        .build()
    {
        Ok(c) => c,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({
                    "error": { "message": format!("HTTP client init failed: {e}"), "type": "server_error" }
                })),
            )
                .into_response();
        }
    };

    let mut excluded_models = HashSet::new();
    let mut excluded_providers = HashSet::new();
    let mut last_error = String::from("No eligible provider available");

    for _attempt in 0..MAX_FAILOVER_ATTEMPTS {
        let decision = {
            let router = state.router.read().await;
            router
                .decide_excluding_providers(&pcb, &excluded_models, &excluded_providers)
                .await
        };

        let decision = match decision {
            Ok(d) => d,
            Err(e) => {
                last_error = e.to_string();
                break;
            }
        };

        let mut payload = json!({
            "model": decision.model_id,
            "messages": req.messages,
            "stream": false,
        });
        if let Some(temp) = req.temperature {
            payload["temperature"] = json!(temp);
        }
        if let Some(max_tok) = req.max_tokens {
            payload["max_tokens"] = json!(max_tok);
        }

        let mut req_builder = http_client.post(&decision.api_url).json(&payload);
        if !decision.api_key.trim().is_empty() && decision.provider != "ollama" {
            req_builder = req_builder.bearer_auth(&decision.api_key);
        }

        match req_builder.send().await {
            Ok(upstream) if upstream.status().is_success() => {
                match upstream.json::<Value>().await {
                    Ok(body) => {
                        let is_free_or_local = decision.provider == "ollama"
                            || decision.model_id.contains(":free")
                            || decision.provider == "groq"
                            || decision.provider == "cerebras"
                            || decision.provider == "sambanova";
                        {
                            let router = state.router.read().await;
                            router.tracker_ref().record_turn_completed(is_free_or_local);
                            router
                                .tracker_ref()
                                .record_success_for_task(&decision.model_id, TaskType::Chat)
                                .await;
                        }
                        if wants_stream {
                            let content = body
                                .pointer("/choices/0/message/content")
                                .and_then(Value::as_str)
                                .unwrap_or("");
                            let sse = format_sse_chunk(&decision.model_id, content);
                            return (
                                StatusCode::OK,
                                [(header::CONTENT_TYPE, "text/event-stream")],
                                sse,
                            )
                                .into_response();
                        }
                        return (StatusCode::OK, Json(body)).into_response();
                    }
                    Err(e) => {
                        last_error = format!("Invalid upstream response: {e}");
                        excluded_models.insert(decision.model_id.clone());
                    }
                }
            }
            Ok(upstream) => {
                let status = upstream.status();
                let err_body = upstream.text().await.unwrap_or_default();
                let err_msg = format!("HTTP {}: {}", status.as_u16(), err_body);
                last_error = err_msg.clone();
                {
                    let router = state.router.read().await;
                    router
                        .record_classified_failure(
                            decision.key_id.as_deref(),
                            &decision.model_id,
                            &decision.provider,
                            TaskType::Chat,
                            &err_msg,
                        )
                        .await;
                }
                excluded_models.insert(decision.model_id.clone());
                if status.is_server_error() {
                    excluded_providers.insert(decision.provider.clone());
                }
            }
            Err(e) => {
                let err_msg = format!("Upstream request failed: {e}");
                last_error = err_msg.clone();
                {
                    let router = state.router.read().await;
                    router
                        .record_classified_failure(
                            decision.key_id.as_deref(),
                            &decision.model_id,
                            &decision.provider,
                            TaskType::Chat,
                            &err_msg,
                        )
                        .await;
                }
                excluded_models.insert(decision.model_id.clone());
                excluded_providers.insert(decision.provider.clone());
            }
        }
    }

    (
        StatusCode::BAD_GATEWAY,
        Json(json!({
            "error": {
                "message": last_error,
                "type": "upstream_error"
            }
        })),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    #[test]
    fn extracts_bearer_token_case_insensitively() {
        let mut h = HeaderMap::new();
        h.insert(
            header::AUTHORIZATION,
            HeaderValue::from_static("Bearer sk-aegis-abc123"),
        );
        assert_eq!(extract_bearer_token(&h).as_deref(), Some("sk-aegis-abc123"));

        let mut h_lower = HeaderMap::new();
        h_lower.insert(
            header::AUTHORIZATION,
            HeaderValue::from_static("bearer sk-aegis-xyz"),
        );
        assert_eq!(
            extract_bearer_token(&h_lower).as_deref(),
            Some("sk-aegis-xyz")
        );

        assert!(extract_bearer_token(&HeaderMap::new()).is_none());
    }

    #[test]
    fn validates_messages_and_formats_sse_chunk() {
        let empty = ChatCompletionsRequest {
            model: None,
            messages: Vec::new(),
            temperature: None,
            max_tokens: None,
            stream: None,
        };
        assert!(validate_chat_request(&empty).is_err());

        let sse = format_sse_chunk("llama-3.3-70b", "Hello");
        assert!(sse.contains("chat.completion.chunk"));
        assert!(sse.contains("Hello"));
        assert!(sse.ends_with("data: [DONE]\n\n"));
    }
}
