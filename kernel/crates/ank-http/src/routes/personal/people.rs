use crate::citadel::CitadelAuthenticated;
use crate::error::AegisHttpError;
use crate::state::AppState;
use ank_core::enclave::TenantDB;
use axum::{
    extract::{Path, Query, State},
    Json,
};
use serde::Deserialize;
use serde_json::json;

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

pub(super) async fn list_people(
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

pub(super) async fn get_person_by_id(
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

pub(super) async fn create_person(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
    Json(body): Json<PersonWriteRequest>,
) -> Result<Json<serde_json::Value>, AegisHttpError> {
    apply_person_write(auth.tenant_id, auth.session_key_hash, body, None).await
}

pub(super) async fn update_person(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
    Json(body): Json<PersonWriteRequest>,
) -> Result<Json<serde_json::Value>, AegisHttpError> {
    apply_person_write(auth.tenant_id, auth.session_key_hash, body, None).await
}

pub(super) async fn update_person_by_id_route(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
    Path(id): Path<i64>,
    Json(body): Json<PersonWriteRequest>,
) -> Result<Json<serde_json::Value>, AegisHttpError> {
    apply_person_write(auth.tenant_id, auth.session_key_hash, body, Some(id)).await
}

pub(super) async fn delete_person_route(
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

pub(super) async fn delete_person_by_id_route(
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
