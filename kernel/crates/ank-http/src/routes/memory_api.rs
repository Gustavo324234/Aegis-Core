use crate::{citadel::CitadelAuthenticated, error::AegisHttpError, state::AppState};
use axum::{extract::State, routing::post, Json, Router};
use serde::{Deserialize, Serialize};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/search", post(search_memory))
        .route("/index", post(index_memory))
}

#[derive(Deserialize)]
pub struct SearchMemoryRequest {
    pub query: String,
    pub limit: Option<usize>,
}

#[derive(Serialize)]
pub struct SearchMemoryResponse {
    pub results: Vec<MemoryFragmentDto>,
    pub count: usize,
}

#[derive(Serialize)]
pub struct MemoryFragmentDto {
    pub id: String,
    pub text: String,
    pub timestamp: i64,
    pub tags: Vec<String>,
}

#[derive(Deserialize)]
pub struct IndexMemoryRequest {
    pub text: String,
    #[serde(default)]
    pub tags: Vec<String>,
}

#[derive(Serialize)]
pub struct IndexMemoryResponse {
    pub status: String,
    pub id: String,
}

const MAX_MEMORY_QUERY_LEN: usize = 2_000;
const MAX_MEMORY_TEXT_LEN: usize = 32_000;

/// POST /api/memory/search — Búsqueda semántica en la memoria neuronal L3 del tenant
async fn search_memory(
    State(state): State<AppState>,
    auth: CitadelAuthenticated,
    Json(payload): Json<SearchMemoryRequest>,
) -> Result<Json<SearchMemoryResponse>, AegisHttpError> {
    let query = payload.query.trim();
    if query.is_empty() || query.len() > MAX_MEMORY_QUERY_LEN {
        return Err(AegisHttpError::BadRequest(
            "query must be non-empty and within length limits".into(),
        ));
    }
    let tenant_id = auth.tenant_id;
    let limit = payload.limit.unwrap_or(5).clamp(1, 20);

    let fragments = state
        .hal
        .search_memory(&tenant_id, query, limit)
        .await
        .map_err(|e| {
            tracing::error!(tenant = %tenant_id, error = %e, "Semantic search failed");
            AegisHttpError::Kernel("Semantic search failed".into())
        })?;

    let dtos: Vec<MemoryFragmentDto> = fragments
        .into_iter()
        .map(|f| MemoryFragmentDto {
            id: f.id,
            text: f.text,
            timestamp: f.timestamp,
            tags: f.tags,
        })
        .collect();

    let count = dtos.len();
    Ok(Json(SearchMemoryResponse {
        results: dtos,
        count,
    }))
}

/// POST /api/memory/index — Indexa un nuevo fragmento en la memoria neuronal L3 del tenant
async fn index_memory(
    State(state): State<AppState>,
    auth: CitadelAuthenticated,
    Json(payload): Json<IndexMemoryRequest>,
) -> Result<Json<IndexMemoryResponse>, AegisHttpError> {
    let text = payload.text.trim();
    if text.is_empty() || text.len() > MAX_MEMORY_TEXT_LEN {
        return Err(AegisHttpError::BadRequest(
            "text must be non-empty and within length limits".into(),
        ));
    }
    let tenant_id = auth.tenant_id;

    let id = state
        .hal
        .store_memory(&tenant_id, text)
        .await
        .map_err(|e| {
            tracing::error!(tenant = %tenant_id, error = %e, "Memory indexing failed");
            AegisHttpError::Kernel("Memory indexing failed".into())
        })?;

    Ok(Json(IndexMemoryResponse {
        status: "indexed".to_string(),
        id,
    }))
}
