use crate::citadel::CitadelAuthenticated;
use crate::error::AegisHttpError;
use crate::state::AppState;
use ank_core::enclave::TenantDB;
use ank_core::pcb::PCB;
use axum::{
    extract::{Path, Query, State},
    response::IntoResponse,
    routing::{delete, get, post},
    Json, Router,
};
use serde::Deserialize;
use serde_json::json;
use tokio_stream::StreamExt;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/summary", get(get_personal_summary))
        .route("/facts/:id", delete(delete_fact).put(update_fact))
        .route("/expenses/:id", delete(delete_expense))
        .route("/reminders/:id", delete(delete_reminder))
        .route("/reminders/:id/complete", post(complete_reminder))
        .route("/chronos/consolidate", post(consolidate_chronos))
}

/// CORE-420: router del Directorio de Personas Unificado (`/api/people`).
pub fn people_router() -> Router<AppState> {
    Router::new()
        .route(
            "/",
            get(list_people)
                .post(create_person)
                .put(update_person)
                .delete(delete_person_route),
        )
        .route(
            "/:id",
            get(get_person_by_id)
                .put(update_person_by_id_route)
                .delete(delete_person_by_id_route),
        )
}

#[derive(Debug, Deserialize)]
pub struct ChronosEventsQuery {
    pub limit: Option<u32>,
}

pub async fn get_chronos_events(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
    Query(query): Query<ChronosEventsQuery>,
) -> Result<impl IntoResponse, AegisHttpError> {
    let limit = query.limit.unwrap_or(10).clamp(1, 50);
    let reminders = TenantDB::with_async(auth.tenant_id, auth.session_key_hash, move |db| {
        Ok(db.get_reminders(limit).unwrap_or_default())
    })
    .await
    .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!("Failed to open TenantDB: {}", e)))?;

    let now_naive = chrono::Local::now().naive_local();

    let events: Vec<serde_json::Value> = reminders
        .into_iter()
        .filter(|r| r.get("status").and_then(|s| s.as_str()) == Some("pending"))
        .map(|r| {
            let id = r.get("id").cloned().unwrap_or(json!(0));
            let title = r
                .get("description")
                .and_then(|s| s.as_str())
                .unwrap_or("")
                .to_string();
            let time = r
                .get("remind_at")
                .and_then(|s| s.as_str())
                .unwrap_or("")
                .to_string();
            let recurrence = r
                .get("recurrence")
                .and_then(|s| s.as_str())
                .unwrap_or("")
                .to_string();
            let urgency = ank_core::enclave::parse_reminder_datetime(&time)
                .map(|dt| {
                    let mins = (dt - now_naive).num_minutes();
                    if mins <= 120 {
                        "high"
                    } else {
                        "normal"
                    }
                })
                .unwrap_or("normal");
            json!({
                "id": id,
                "title": title,
                "time": time,
                "recurrence": recurrence,
                "urgency": urgency,
            })
        })
        .collect();

    Ok(Json(json!({ "events": events })))
}

async fn get_personal_summary(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
) -> Result<impl IntoResponse, AegisHttpError> {
    let (facts, ledger, reminders) =
        TenantDB::with_async(auth.tenant_id, auth.session_key_hash, |db| {
            let facts = db.get_personal_facts(50).unwrap_or_default();
            let ledger = db.query_expenses_summary(None).unwrap_or_else(|_| {
                json!({
                    "total": 0.0,
                    "totals_by_category": {},
                    "recent_entries": []
                })
            });
            let reminders = db.get_reminders(20).unwrap_or_default();
            Ok((facts, ledger, reminders))
        })
        .await
        .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!("Failed to open TenantDB: {}", e)))?;

    Ok(Json(json!({
        "facts": facts,
        "ledger": ledger,
        "reminders": reminders
    })))
}

async fn delete_fact(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
    Path(id): Path<i64>,
) -> Result<impl IntoResponse, AegisHttpError> {
    let deleted = TenantDB::with_async(auth.tenant_id, auth.session_key_hash, move |db| {
        db.delete_personal_fact(id)
    })
    .await
    .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!("Failed to delete fact: {}", e)))?;

    if deleted {
        Ok(Json(json!({ "success": true })))
    } else {
        Err(AegisHttpError::NotFound("Fact not found".to_string()))
    }
}

#[derive(Debug, Deserialize)]
pub struct UpdateFactRequest {
    pub category: Option<String>,
    pub fact: String,
}

async fn update_fact(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
    Path(id): Path<i64>,
    Json(body): Json<UpdateFactRequest>,
) -> Result<impl IntoResponse, AegisHttpError> {
    let trimmed = body.fact.trim().to_string();
    if trimmed.is_empty() {
        return Err(AegisHttpError::BadRequest(
            "El contenido de la nota no puede estar vacío".to_string(),
        ));
    }

    let trimmed_clone = trimmed.clone();
    let category = body.category;
    let updated = TenantDB::with_async(auth.tenant_id, auth.session_key_hash, move |db| {
        db.update_personal_fact(id, category.as_deref(), &trimmed_clone, "user_ui")
    })
    .await
    .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!("Failed to update fact: {}", e)))?;

    if updated {
        Ok(Json(json!({ "success": true, "id": id, "fact": trimmed })))
    } else {
        Err(AegisHttpError::NotFound("Fact not found".to_string()))
    }
}

async fn delete_expense(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
    Path(id): Path<i64>,
) -> Result<impl IntoResponse, AegisHttpError> {
    let deleted = TenantDB::with_async(auth.tenant_id, auth.session_key_hash, move |db| {
        db.delete_expense(id)
    })
    .await
    .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!("Failed to delete expense: {}", e)))?;

    if deleted {
        Ok(Json(json!({ "success": true, "id": id })))
    } else {
        Err(AegisHttpError::NotFound("Expense not found".to_string()))
    }
}

async fn delete_reminder(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
    Path(id): Path<i64>,
) -> Result<impl IntoResponse, AegisHttpError> {
    let count = TenantDB::with_async(auth.tenant_id, auth.session_key_hash, move |db| {
        db.delete_reminder(&id.to_string())
    })
    .await
    .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!("Failed to delete reminder: {}", e)))?;

    if count > 0 {
        Ok(Json(json!({ "success": true, "deleted_count": count })))
    } else {
        Err(AegisHttpError::NotFound("Reminder not found".to_string()))
    }
}

async fn complete_reminder(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
    Path(id): Path<i64>,
) -> Result<impl IntoResponse, AegisHttpError> {
    let count = TenantDB::with_async(auth.tenant_id, auth.session_key_hash, move |db| {
        db.complete_reminder(&id.to_string())
    })
    .await
    .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!("Failed to complete reminder: {}", e)))?;

    if count > 0 {
        Ok(Json(json!({ "success": true, "matched_count": count })))
    } else {
        Err(AegisHttpError::NotFound(
            "Pending reminder not found".to_string(),
        ))
    }
}

async fn consolidate_chronos(
    State(state): State<AppState>,
    auth: CitadelAuthenticated,
) -> Result<impl IntoResponse, AegisHttpError> {
    let workspace_log_path = state
        .config
        .data_dir
        .join("users")
        .join(&auth.tenant_id)
        .join("workspace")
        .join("chat_history.log");
    let root_log_path = state
        .config
        .data_dir
        .join("users")
        .join(&auth.tenant_id)
        .join("chat_history.log");

    let content = match tokio::fs::read_to_string(&workspace_log_path).await {
        Ok(c) if !c.trim().is_empty() => c,
        _ => tokio::fs::read_to_string(&root_log_path)
            .await
            .unwrap_or_default(),
    };

    if content.trim().is_empty() {
        return Ok(Json(json!({
            "status": "ok",
            "message": "No recent chat history to consolidate",
            "new_facts": []
        })));
    }

    let lines: Vec<&str> = content.lines().rev().take(40).collect();
    let recent_text = lines.into_iter().rev().collect::<Vec<&str>>().join("\n");

    let existing_facts = TenantDB::with_async(
        auth.tenant_id.clone(),
        auth.session_key_hash.clone(),
        |db| Ok(db.get_personal_facts(50).unwrap_or_default()),
    )
    .await
    .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!("Failed to open TenantDB: {}", e)))?;

    let existing_block = if existing_facts.is_empty() {
        "(Ninguno todavía)".to_string()
    } else {
        existing_facts
            .iter()
            .map(|f| {
                format!(
                    "- [#{}] [{}] {}",
                    f.get("id").and_then(|v| v.as_i64()).unwrap_or(0),
                    f.get("category")
                        .and_then(|v| v.as_str())
                        .unwrap_or("general"),
                    f.get("fact").and_then(|v| v.as_str()).unwrap_or("")
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    };

    let prompt = format!(
        "Analizá los siguientes fragmentos recientes de conversación con el usuario y extraé hechos personales implícitos o explícitos que valga la pena recordar a largo plazo (gustos, horarios, familia, salud, proyectos, preferencias).\n\
        Reglas anti-duplicación:\n\
        1. Revisá la lista de HECHOS YA REGISTRADOS. No repitas hechos que ya existan ni guardes horarios puntuales/recordatorios como hechos.\n\
        2. Si un dato nuevo actualiza o amplía un hecho existente (por ejemplo un cambio de cantidad, estado o trabajo), incluí su \"id\" numérico para reemplazar esa nota en lugar de duplicarla.\n\
        Respondé estrictamente en formato JSON: {{\"summary\": \"...\", \"tags\": [\"...\"], \"facts\": [{{\"id\": null, \"category\": \"preferencias|rutina|salud|trabajo|general\", \"fact\": \"...\"}}]}}\n\n\
        HECHOS YA REGISTRADOS:\n{}\n\n\
        CONVERSATION:\n{}",
        existing_block,
        recent_text
    );

    let mut pcb = PCB::new("ChronosConsolidator".to_string(), 1, prompt);
    pcb.tenant_id = Some(auth.tenant_id.clone());
    pcb.session_key = Some(auth.session_key_hash.clone());

    let mut new_facts = Vec::new();
    let shared_pcb = std::sync::Arc::new(tokio::sync::RwLock::new(pcb));

    if let Ok(mut stream) = state.hal.clone().route_and_execute(shared_pcb, None).await {
        let mut full_resp = String::new();
        while let Some(chunk_res) = stream.next().await {
            if let Ok(chunk) = chunk_res {
                full_resp.push_str(&chunk);
            }
        }

        if let (Some(start), Some(end)) = (full_resp.find('{'), full_resp.rfind('}')) {
            if start < end {
                if let Ok(parsed) =
                    serde_json::from_str::<serde_json::Value>(&full_resp[start..=end])
                {
                    if let Some(facts_arr) = parsed.get("facts").and_then(|v| v.as_array()) {
                        let items: Vec<(Option<i64>, String, String)> = facts_arr
                            .iter()
                            .filter_map(|item| {
                                let target_id = item.get("id").and_then(|v| {
                                    v.as_i64().or_else(|| {
                                        v.as_str()
                                            .map(|s| s.trim().trim_start_matches('#').trim())
                                            .and_then(|s| s.parse::<i64>().ok())
                                    })
                                });
                                let cat = item
                                    .get("category")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("general")
                                    .to_string();
                                let fact = item
                                    .get("fact")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("")
                                    .to_string();
                                if fact.trim().is_empty() {
                                    None
                                } else {
                                    Some((target_id, cat, fact))
                                }
                            })
                            .collect();

                        if !items.is_empty() {
                            if let Ok(saved) = TenantDB::with_async(
                                auth.tenant_id,
                                auth.session_key_hash,
                                move |db| {
                                    let mut inserted_or_updated = Vec::new();
                                    for (target_id, cat, fact) in items {
                                        match db.upsert_personal_fact(
                                            target_id, &cat, &fact, "chronos",
                                        ) {
                                            Ok(
                                                ank_core::enclave::PersonalFactUpsertOutcome::Inserted {
                                                    id,
                                                },
                                            ) => {
                                                inserted_or_updated.push(json!({
                                                    "id": id,
                                                    "category": cat,
                                                    "fact": fact,
                                                    "action": "inserted",
                                                    "source": "chronos"
                                                }));
                                            }
                                            Ok(
                                                ank_core::enclave::PersonalFactUpsertOutcome::Updated {
                                                    id,
                                                    ..
                                                },
                                            ) => {
                                                inserted_or_updated.push(json!({
                                                    "id": id,
                                                    "category": cat,
                                                    "fact": fact,
                                                    "action": "updated",
                                                    "source": "chronos"
                                                }));
                                            }
                                            _ => {}
                                        }
                                    }
                                    Ok(inserted_or_updated)
                                },
                            )
                            .await
                            {
                                new_facts = saved;
                            }
                        }
                    }
                }
            }
        }
    }

    Ok(Json(json!({
        "status": "ok",
        "new_facts": new_facts
    })))
}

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

async fn list_people(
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

async fn get_person_by_id(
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

async fn create_person(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
    Json(body): Json<PersonWriteRequest>,
) -> Result<Json<serde_json::Value>, AegisHttpError> {
    apply_person_write(auth.tenant_id, auth.session_key_hash, body, None).await
}

async fn update_person(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
    Json(body): Json<PersonWriteRequest>,
) -> Result<Json<serde_json::Value>, AegisHttpError> {
    apply_person_write(auth.tenant_id, auth.session_key_hash, body, None).await
}

async fn update_person_by_id_route(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
    Path(id): Path<i64>,
    Json(body): Json<PersonWriteRequest>,
) -> Result<Json<serde_json::Value>, AegisHttpError> {
    apply_person_write(auth.tenant_id, auth.session_key_hash, body, Some(id)).await
}

async fn delete_person_route(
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

async fn delete_person_by_id_route(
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
