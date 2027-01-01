use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum AegisHttpError {
    #[error("Citadel: {0}")]
    Citadel(#[from] crate::citadel::CitadelError),
    #[error("Kernel error: {0}")]
    Kernel(String),
    #[error("Bad request: {0}")]
    BadRequest(String),
    #[error("Not found: {0}")]
    NotFound(String),
    #[error("Forbidden: {0}")]
    Forbidden(String),
    #[error("Rate limit exceeded. Retry after {0} seconds")]
    RateLimitExceeded(u64),
    #[error("Payload too large: {0}")]
    PayloadTooLarge(String),
    /// 502 — an upstream provider (Anthropic, Gemini, OpenAI, …) rejected
    /// the request or was unreachable. Used by router probe / discovery so
    /// the UI can distinguish "your key is bad" from "our server crashed".
    #[error("Upstream provider error: {0}")]
    BadGateway(String),
    #[error(transparent)]
    Internal(#[from] anyhow::Error),
}

impl IntoResponse for AegisHttpError {
    fn into_response(self) -> Response {
        match self {
            AegisHttpError::Citadel(e) => {
                tracing::debug!(error = %e, "Citadel auth error");
                e.into_response()
            }
            AegisHttpError::BadRequest(m) => {
                tracing::warn!(status = 400, detail = %m, "HTTP 400 BadRequest");
                (StatusCode::BAD_REQUEST, Json(json!({ "error": m }))).into_response()
            }
            AegisHttpError::NotFound(m) => {
                tracing::warn!(status = 404, detail = %m, "HTTP 404 NotFound");
                (StatusCode::NOT_FOUND, Json(json!({ "error": m }))).into_response()
            }
            AegisHttpError::Forbidden(m) => {
                tracing::warn!(status = 403, detail = %m, "HTTP 403 Forbidden");
                (StatusCode::FORBIDDEN, Json(json!({ "error": m }))).into_response()
            }
            AegisHttpError::Kernel(m) => {
                tracing::error!(status = 500, detail = %m, "HTTP 500 KernelError");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({ "error": m })),
                )
                    .into_response()
            }
            AegisHttpError::RateLimitExceeded(retry_after) => {
                tracing::warn!(status = 429, retry_after, "HTTP 429 RateLimitExceeded");
                let mut response = Json(json!({ "error": format!("Rate limit exceeded. Retry after {} seconds", retry_after) })).into_response();
                response.headers_mut().insert(
                    axum::http::header::RETRY_AFTER,
                    axum::http::HeaderValue::from(retry_after),
                );
                (StatusCode::TOO_MANY_REQUESTS, response).into_response()
            }
            AegisHttpError::PayloadTooLarge(m) => {
                tracing::warn!(status = 413, detail = %m, "HTTP 413 PayloadTooLarge");
                (StatusCode::PAYLOAD_TOO_LARGE, Json(json!({ "error": m }))).into_response()
            }
            AegisHttpError::BadGateway(m) => {
                tracing::warn!(status = 502, detail = %m, "HTTP 502 BadGateway");
                (StatusCode::BAD_GATEWAY, Json(json!({ "error": m }))).into_response()
            }
            AegisHttpError::Internal(e) => {
                tracing::error!(status = 500, detail = ?e, "HTTP 500 InternalError");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({ "error": e.to_string() })),
                )
                    .into_response()
            }
        }
    }
}
