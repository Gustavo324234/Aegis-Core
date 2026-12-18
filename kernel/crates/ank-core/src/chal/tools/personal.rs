use super::super::CognitiveHAL;
use crate::pcb::PCB;

impl CognitiveHAL {
    pub(super) async fn exec_personal_tool(
        &self,
        name: &str,
        args: serde_json::Value,
        _pid: &str,
        pcb: &PCB,
    ) -> String {
        match name {
            "log_expense_or_entry" => {
                let tenant_id = match &pcb.tenant_id {
                    Some(t) => t.clone(),
                    None => return "{\"error\":\"no_tenant_id\"}".to_string(),
                };
                let Some(session_key) = Self::valid_pcb_session_key(pcb) else {
                    return "{\"error\":\"missing_session_key\"}".to_string();
                };

                let raw_category = args["category"].as_str().unwrap_or("general");
                let description = args["description"].as_str().unwrap_or("");
                let amount = args["amount"].as_f64().unwrap_or(0.0);

                let norm_category =
                    crate::enclave::normalize_expense_category(raw_category, description);

                match crate::enclave::TenantDB::open(&tenant_id, session_key) {
                    Ok(db) => {
                        if let Err(e) = db.add_expense(amount, description, Some(&norm_category)) {
                            return format!(
                                "{{\"error\":\"add_expense_failed\",\"detail\":\"{}\"}}",
                                e
                            );
                        }
                        match db.query_expenses_summary(Some(&norm_category)) {
                            Ok(summary) => summary.to_string(),
                            Err(e) => {
                                format!("{{\"error\":\"summary_failed\",\"detail\":\"{}\"}}", e)
                            }
                        }
                    }
                    Err(e) => format!("{{\"error\":\"enclave_open_failed\",\"detail\":\"{}\"}}", e),
                }
            }

            "query_ledger" => {
                let tenant_id = match &pcb.tenant_id {
                    Some(t) => t.clone(),
                    None => return "{\"error\":\"no_tenant_id\"}".to_string(),
                };
                let Some(session_key) = Self::valid_pcb_session_key(pcb) else {
                    return "{\"error\":\"missing_session_key\"}".to_string();
                };

                let action = args["action"]
                    .as_str()
                    .unwrap_or("summary")
                    .trim()
                    .to_lowercase();

                if action == "delete" {
                    let id_opt = args.get("id").and_then(|v| {
                        v.as_i64().or_else(|| {
                            v.as_str()
                                .map(|s| s.trim().trim_start_matches('#').trim())
                                .and_then(|s| s.parse::<i64>().ok())
                        })
                    });
                    let Some(expense_id) = id_opt else {
                        return "{\"error\":\"missing_id\",\"detail\":\"Indicá el id del gasto a eliminar.\"}".to_string();
                    };
                    return match crate::enclave::TenantDB::open(&tenant_id, session_key) {
                        Ok(db) => match db.delete_expense(expense_id) {
                            Ok(true) => serde_json::json!({
                                "status": "deleted",
                                "id": expense_id
                            })
                            .to_string(),
                            Ok(false) => serde_json::json!({
                                "status": "not_found",
                                "id": expense_id
                            })
                            .to_string(),
                            Err(e) => {
                                format!("{{\"error\":\"delete_failed\",\"detail\":\"{}\"}}", e)
                            }
                        },
                        Err(e) => {
                            format!("{{\"error\":\"enclave_open_failed\",\"detail\":\"{}\"}}", e)
                        }
                    };
                }

                let category_opt = args["category"].as_str();

                match crate::enclave::TenantDB::open(&tenant_id, session_key) {
                    Ok(db) => match db.query_expenses_summary(category_opt) {
                        Ok(summary) => summary.to_string(),
                        Err(e) => format!("{{\"error\":\"summary_failed\",\"detail\":\"{}\"}}", e),
                    },
                    Err(e) => format!("{{\"error\":\"enclave_open_failed\",\"detail\":\"{}\"}}", e),
                }
            }

            "remember_fact" => {
                let tenant_id = match &pcb.tenant_id {
                    Some(t) => t.clone(),
                    None => return "{\"error\":\"no_tenant_id\"}".to_string(),
                };
                let Some(session_key) = Self::valid_pcb_session_key(pcb) else {
                    return "{\"error\":\"missing_session_key\"}".to_string();
                };

                let action = args["action"]
                    .as_str()
                    .unwrap_or("upsert")
                    .trim()
                    .to_lowercase();
                let id_opt = args.get("id").and_then(|v| {
                    v.as_i64().or_else(|| {
                        v.as_str()
                            .map(|s| s.trim().trim_start_matches('#').trim())
                            .and_then(|s| s.parse::<i64>().ok())
                    })
                });
                let category = args["category"].as_str().unwrap_or("general");
                let fact = args["fact"].as_str().unwrap_or("").trim();

                match crate::enclave::TenantDB::open(&tenant_id, session_key) {
                    Ok(db) => match action.as_str() {
                        "delete" => {
                            let Some(fid) = id_opt else {
                                return "{\"error\":\"missing_id\",\"detail\":\"Indicá el id de la nota a eliminar.\"}".to_string();
                            };
                            match db.delete_personal_fact(fid) {
                                Ok(true) => serde_json::json!({
                                    "status": "deleted",
                                    "id": fid
                                })
                                .to_string(),
                                Ok(false) => serde_json::json!({
                                    "status": "not_found",
                                    "id": fid
                                })
                                .to_string(),
                                Err(e) => format!(
                                    "{{\"error\":\"remember_fact_delete_failed\",\"detail\":\"{}\"}}",
                                    e
                                ),
                            }
                        }
                        _ => {
                            if fact.is_empty() {
                                return "{\"error\":\"empty_fact\",\"detail\":\"El hecho a guardar no puede estar vacío.\"}".to_string();
                            }
                            match db.upsert_personal_fact(id_opt, category, fact, "chat") {
                                Ok(crate::enclave::PersonalFactUpsertOutcome::Inserted { id }) => {
                                    serde_json::json!({
                                        "status": "remembered",
                                        "id": id,
                                        "fact": fact,
                                        "category": category
                                    })
                                    .to_string()
                                }
                                Ok(crate::enclave::PersonalFactUpsertOutcome::Updated {
                                    id,
                                    previous_fact,
                                }) => serde_json::json!({
                                    "status": "updated",
                                    "id": id,
                                    "fact": fact,
                                    "previous_fact": previous_fact,
                                    "category": category
                                })
                                .to_string(),
                                Ok(crate::enclave::PersonalFactUpsertOutcome::AlreadyKnown {
                                    id,
                                }) => serde_json::json!({
                                    "status": "already_known",
                                    "id": id,
                                    "fact": fact,
                                    "category": category
                                })
                                .to_string(),
                                Err(e) => format!(
                                    "{{\"error\":\"remember_fact_failed\",\"detail\":\"{}\"}}",
                                    e
                                ),
                            }
                        }
                    },
                    Err(e) => format!("{{\"error\":\"enclave_open_failed\",\"detail\":\"{}\"}}", e),
                }
            }

            // CORE-420: Directorio de Personas Unificado. Toda resolución
            // ambigua se devuelve como pregunta; nunca se adivina una ficha.
            "manage_people" => {
                let tenant_id = match &pcb.tenant_id {
                    Some(t) => t.clone(),
                    None => return "{\"error\":\"no_tenant_id\"}".to_string(),
                };
                let Some(session_key) = Self::valid_pcb_session_key(pcb) else {
                    return "{\"error\":\"missing_session_key\"}".to_string();
                };
                let action = args["action"]
                    .as_str()
                    .unwrap_or("list")
                    .trim()
                    .to_lowercase();

                let db = match crate::enclave::TenantDB::open(&tenant_id, session_key) {
                    Ok(db) => db,
                    Err(e) => {
                        return serde_json::json!({
                            "error": "enclave_open_failed",
                            "detail": e.to_string()
                        })
                        .to_string();
                    }
                };

                let query = args["alias"]
                    .as_str()
                    .or_else(|| args["name"].as_str())
                    .or_else(|| args["relationship"].as_str())
                    .unwrap_or("")
                    .trim();

                let resolve_or_question = || -> Result<i64, String> {
                    if query.is_empty() {
                        return Err(
                            "Decime el nombre, alias o vínculo de la persona (por ejemplo 'Ana' o 'mi hija')."
                                .to_string(),
                        );
                    }
                    match db.resolve_person(query) {
                        Ok(crate::enclave::PersonResolution::Found(id)) => Ok(id),
                        Ok(crate::enclave::PersonResolution::NotFound) => Err(format!(
                            "No tengo una ficha para '{}' en el directorio de personas.",
                            query
                        )),
                        Ok(crate::enclave::PersonResolution::Ambiguous(ids)) => {
                            Err(format!(
                            "Hay {} personas que podrían ser '{}' (ids: {}). ¿Cuál querés decir?",
                            ids.len(),
                            query,
                            ids.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(", ")
                        ))
                        }
                        Err(e) => Err(format!("No pude consultar el directorio: {}", e)),
                    }
                };

                let result: Result<serde_json::Value, String> = match action.as_str() {
                    "upsert" => {
                        let name = args["name"].as_str().unwrap_or("").trim();
                        let relationship = args["relationship"].as_str().map(str::trim);
                        let aliases: Vec<String> = match args.get("aliases") {
                            Some(serde_json::Value::Array(items)) => items
                                .iter()
                                .filter_map(|v| v.as_str())
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .map(str::to_string)
                                .collect(),
                            Some(serde_json::Value::String(s)) if !s.trim().is_empty() => {
                                vec![s.trim().to_string()]
                            }
                            _ => Vec::new(),
                        };
                        let fields = args.get("fields").cloned().unwrap_or(serde_json::json!({}));
                        let notes = args["notes"].as_str().map(str::trim);
                        let merge_by = args["merge_by"].as_str().map(str::trim);
                        db.upsert_person(name, relationship, &aliases, &fields, notes, merge_by, "chat")
                            .map(|p| serde_json::json!({ "status": "saved", "person": p.to_json() }))
                            .map_err(|e| e.to_string())
                    }
                    "get" => match resolve_or_question() {
                        Ok(id) => db
                            .get_person_by_id(id)
                            .map(|opt| match opt {
                                Some(p) => serde_json::json!({ "status": "ok", "person": p.to_json() }),
                                None => serde_json::json!({ "status": "not_found", "query": query }),
                            })
                            .map_err(|e| e.to_string()),
                        Err(msg) => Err(msg),
                    },
                    "list" => db
                        .list_people()
                        .map(|people| {
                            let items: Vec<serde_json::Value> =
                                people.iter().map(|p| p.to_json()).collect();
                            serde_json::json!({ "status": "ok", "count": items.len(), "people": items })
                        })
                        .map_err(|e| e.to_string()),
                    "set_field" => {
                        let field = args["field"].as_str().unwrap_or("").trim();
                        let value = args["value"]
                            .as_str()
                            .unwrap_or_else(|| args["field_value"].as_str().unwrap_or(""))
                            .trim();
                        if field.is_empty() || value.is_empty() {
                            Err("Indicá 'field' y 'value' para actualizar la ficha.".to_string())
                        } else {
                            db.set_person_field(query, field, value, "chat")
                                .map(|opt| match opt {
                                    Some(p) => serde_json::json!({
                                        "status": "updated",
                                        "field": field,
                                        "value": value,
                                        "person": p.to_json()
                                    }),
                                    None => serde_json::json!({ "status": "not_found", "query": query }),
                                })
                                .map_err(|e| e.to_string())
                        }
                    }
                    "link_fact" => {
                        let fact_id = args.get("fact_id").and_then(|v| {
                            v.as_i64().or_else(|| {
                                v.as_str()
                                    .map(|s| s.trim().trim_start_matches('#').trim())
                                    .and_then(|s| s.parse::<i64>().ok())
                            })
                        });
                        match fact_id {
                            Some(id) => db
                                .link_person_fact(query, id)
                                .map(|opt| match opt {
                                    Some(p) => serde_json::json!({
                                        "status": "linked",
                                        "fact_id": id,
                                        "person": p.to_json()
                                    }),
                                    None => serde_json::json!({ "status": "not_found", "query": query }),
                                })
                                .map_err(|e| e.to_string()),
                            None => Err("Indicá el 'fact_id' de la nota a vincular.".to_string()),
                        }
                    }
                    "delete" => {
                        if args["confirm"].as_bool() == Some(false) {
                            Err("Borrado cancelado: la confirmación fue explícitamente falsa.".to_string())
                        } else {
                            match resolve_or_question() {
                                Ok(id) => db.delete_person(&id.to_string())
                                    .map(|deleted| serde_json::json!({
                                        "status": if deleted { "deleted" } else { "not_found" },
                                        "id": id,
                                        "note": "Las notas originales se conservan sin vínculo."
                                    }))
                                    .map_err(|e| e.to_string()),
                                Err(msg) => Err(msg),
                            }
                        }
                    }
                    _ => Err(format!(
                        "Acción desconocida '{}'. Usá upsert, get, list, set_field, link_fact o delete.",
                        action
                    )),
                };

                match result {
                    Ok(value) => value.to_string(),
                    Err(message) => serde_json::json!({
                        "error": "manage_people_failed",
                        "detail": message,
                        "message": message
                    })
                    .to_string(),
                }
            }

            "manage_reminder" => {
                let tenant_id = match &pcb.tenant_id {
                    Some(t) => t.clone(),
                    None => return "{\"error\":\"no_tenant_id\"}".to_string(),
                };
                let Some(session_key) = Self::valid_pcb_session_key(pcb) else {
                    return "{\"error\":\"missing_session_key\"}".to_string();
                };

                let action = args["action"].as_str().unwrap_or("list").trim();
                let id_arg = args.get("id").and_then(|v| {
                    v.as_i64()
                        .map(|n| n.to_string())
                        .or_else(|| v.as_str().map(|s| s.trim().to_string()))
                        .filter(|s| !s.is_empty())
                });
                let text = args["text"].as_str().unwrap_or("").trim();
                let time_hint = args["time_hint"].as_str().unwrap_or("").trim();
                let raw_rec = args["recurrence"].as_str().unwrap_or("").trim();

                let mut norm_rec = crate::enclave::normalize_recurrence(raw_rec);
                let th_lc = time_hint.to_lowercase();
                if norm_rec.is_empty()
                    && (th_lc.contains("todos los")
                        || th_lc.contains("cada ")
                        || th_lc.contains("diari")
                        || th_lc.contains("semanal")
                        || th_lc.contains("mensual"))
                {
                    norm_rec = crate::enclave::normalize_recurrence(time_hint);
                }

                let now_local = chrono::Local::now();
                let remind_at =
                    crate::enclave::normalize_remind_at(time_hint, &norm_rec, now_local);

                match crate::enclave::TenantDB::open(&tenant_id, session_key) {
                    Ok(db) => match action {
                        "add" => {
                            if text.is_empty() {
                                return "{\"error\":\"missing_text\",\"detail\":\"Falta la descripción del recordatorio.\"}".to_string();
                            }
                            match db.add_reminder_with_recurrence(&remind_at, text, Some(&norm_rec))
                            {
                                Ok(new_id) => serde_json::json!({
                                    "status": "added",
                                    "id": new_id,
                                    "description": text,
                                    "remind_at": remind_at,
                                    "recurrence": norm_rec
                                })
                                .to_string(),
                                Err(e) => format!(
                                    "{{\"error\":\"add_reminder_failed\",\"detail\":\"{}\"}}",
                                    e
                                ),
                            }
                        }
                        "update" => {
                            let target = id_arg.as_deref().unwrap_or(text);
                            if target.is_empty() {
                                return "{\"error\":\"missing_target\",\"detail\":\"Indicá 'id' o 'text' para actualizar el recordatorio.\"}".to_string();
                            }
                            let new_remind_at =
                                (!time_hint.is_empty()).then_some(remind_at.as_str());
                            let new_desc = (id_arg.is_some() && !text.is_empty()).then_some(text);
                            let new_rec = args
                                .get("recurrence")
                                .is_some()
                                .then_some(norm_rec.as_str())
                                .or_else(|| (!norm_rec.is_empty()).then_some(norm_rec.as_str()));
                            match db.update_reminder(target, new_remind_at, new_desc, new_rec) {
                                Ok(count) => {
                                    let reminders = db.get_reminders(30).unwrap_or_default();
                                    serde_json::json!({
                                        "status": "updated",
                                        "updated_count": count,
                                        "target": target,
                                        "reminders": reminders
                                    })
                                    .to_string()
                                }
                                Err(e) => format!(
                                    "{{\"error\":\"update_reminder_failed\",\"detail\":\"{}\"}}",
                                    e
                                ),
                            }
                        }
                        "delete" | "remove" => {
                            let target = id_arg.as_deref().unwrap_or(text);
                            if target.is_empty() {
                                return "{\"error\":\"missing_target\",\"detail\":\"Indicá 'id' o 'text' del recordatorio a eliminar.\"}".to_string();
                            }
                            match db.delete_reminder(target) {
                                Ok(count) => serde_json::json!({
                                    "status": "deleted",
                                    "deleted_count": count,
                                    "target": target
                                })
                                .to_string(),
                                Err(e) => format!(
                                    "{{\"error\":\"delete_reminder_failed\",\"detail\":\"{}\"}}",
                                    e
                                ),
                            }
                        }
                        "complete" => {
                            let target = id_arg.as_deref().unwrap_or(text);
                            if target.is_empty() {
                                return "{\"error\":\"missing_target\",\"detail\":\"Indicá 'id' o 'text' del recordatorio a completar.\"}".to_string();
                            }
                            match db.complete_reminder(target) {
                                Ok(count) => serde_json::json!({
                                    "status": "completed",
                                    "matched_count": count,
                                    "target": target
                                })
                                .to_string(),
                                Err(e) => format!(
                                    "{{\"error\":\"complete_reminder_failed\",\"detail\":\"{}\"}}",
                                    e
                                ),
                            }
                        }
                        _ => match db.get_reminders(30) {
                            Ok(reminders) => serde_json::json!({
                                "status": "ok",
                                "reminders": reminders
                            })
                            .to_string(),
                            Err(e) => format!(
                                "{{\"error\":\"list_reminders_failed\",\"detail\":\"{}\"}}",
                                e
                            ),
                        },
                    },
                    Err(e) => format!("{{\"error\":\"enclave_open_failed\",\"detail\":\"{}\"}}", e),
                }
            }

            "manage_standing_order" => {
                let tenant_id = match &pcb.tenant_id {
                    Some(t) => t.clone(),
                    None => return "{\"error\":\"no_tenant_id\"}".to_string(),
                };
                let Some(session_key) = Self::valid_pcb_session_key(pcb) else {
                    return "{\"error\":\"missing_session_key\"}".to_string();
                };
                match crate::enclave::TenantDB::open(&tenant_id, session_key) {
                    Ok(db) => execute_manage_standing_order(&db, &args),
                    Err(e) => serde_json::json!({
                        "error": "enclave_open_failed",
                        "detail": e.to_string()
                    })
                    .to_string(),
                }
            }

            // CORE-385: Puente directo hacia Google Antigravity (SDK + IDE Outbox)
            _ => format!("{{\"error\":\"Unknown tool: {}\"}}", name),
        }
    }
}

const STANDING_ORDER_TRIGGERS: &[&str] = &[
    "log_expense",
    "create_reminder",
    "reschedule_reminder",
    "track_open_loop",
    "pre_meeting_prep",
    "vip_quiet_hours_override",
];

/// CORE-471: ejecuta `manage_standing_order` (list | create | toggle | delete).
pub(crate) fn execute_manage_standing_order(
    db: &crate::enclave::TenantDB,
    args: &serde_json::Value,
) -> String {
    let action = args["action"]
        .as_str()
        .unwrap_or("list")
        .trim()
        .to_lowercase();
    let now = chrono::Utc::now();
    match action.as_str() {
        "list" => match db.list_standing_orders(true) {
            Ok(orders) => serde_json::json!({
                "status": "ok",
                "standing_orders": orders,
            })
            .to_string(),
            Err(e) => serde_json::json!({
                "error": "list_standing_orders_failed",
                "detail": e.to_string()
            })
            .to_string(),
        },
        "create" => {
            let name = args["name"].as_str().unwrap_or("").trim();
            let trigger = args["trigger_kind"]
                .as_str()
                .unwrap_or("")
                .trim()
                .to_lowercase();
            if name.is_empty() {
                return "{\"error\":\"missing_name\",\"detail\":\"Indicá un nombre para la orden permanente.\"}".to_string();
            }
            if !STANDING_ORDER_TRIGGERS.contains(&trigger.as_str()) {
                return serde_json::json!({
                    "error": "unsupported_trigger_kind",
                    "detail": format!("trigger_kind no soportado: {}", trigger),
                    "allowed": STANDING_ORDER_TRIGGERS,
                })
                .to_string();
            }
            let mode = args["mode"]
                .as_str()
                .unwrap_or("auto_execute_with_undo")
                .trim()
                .to_lowercase();
            if !crate::enclave::STANDING_ORDER_MODES.contains(&mode.as_str()) {
                return serde_json::json!({
                    "error": "unsupported_mode",
                    "detail": format!("mode no soportado: {}", mode),
                })
                .to_string();
            }
            let enabled = args["enabled"].as_bool().unwrap_or(true);
            let conditions = args
                .get("conditions")
                .cloned()
                .filter(|v| v.is_object())
                .unwrap_or_else(|| serde_json::json!({}));
            match db.create_standing_order(name, &trigger, &conditions, &mode, enabled, now) {
                Ok(id) => match db.get_standing_order(id) {
                    Ok(order) => serde_json::json!({
                        "status": "created",
                        "standing_order": order,
                    })
                    .to_string(),
                    Err(e) => format!(
                        "{{\"error\":\"read_standing_order_failed\",\"detail\":\"{}\"}}",
                        e
                    ),
                },
                Err(e) => format!(
                    "{{\"error\":\"create_standing_order_failed\",\"detail\":\"{}\"}}",
                    e
                ),
            }
        }
        "toggle" | "pause" | "resume" => {
            let Some(id) = args.get("id").and_then(|v| {
                v.as_i64()
                    .or_else(|| v.as_str().and_then(|s| s.trim().parse::<i64>().ok()))
            }) else {
                return "{\"error\":\"missing_id\",\"detail\":\"Indicá el id de la orden permanente.\"}".to_string();
            };
            let enabled = if action == "pause" {
                false
            } else if action == "resume" {
                true
            } else {
                args["enabled"].as_bool().unwrap_or(true)
            };
            match db.set_standing_order_enabled(id, enabled, now) {
                Ok(true) => match db.get_standing_order(id) {
                    Ok(order) => serde_json::json!({
                        "status": "updated",
                        "standing_order": order,
                    })
                    .to_string(),
                    Err(e) => format!(
                        "{{\"error\":\"read_standing_order_failed\",\"detail\":\"{}\"}}",
                        e
                    ),
                },
                Ok(false) => serde_json::json!({"error": "not_found", "id": id}).to_string(),
                Err(e) => format!(
                    "{{\"error\":\"update_standing_order_failed\",\"detail\":\"{}\"}}",
                    e
                ),
            }
        }
        "delete" => {
            let Some(id) = args.get("id").and_then(|v| {
                v.as_i64()
                    .or_else(|| v.as_str().and_then(|s| s.trim().parse::<i64>().ok()))
            }) else {
                return "{\"error\":\"missing_id\",\"detail\":\"Indicá el id de la orden permanente.\"}".to_string();
            };
            match db.delete_standing_order(id) {
                Ok(true) => serde_json::json!({"status": "deleted", "id": id}).to_string(),
                Ok(false) => serde_json::json!({"error": "not_found", "id": id}).to_string(),
                Err(e) => format!(
                    "{{\"error\":\"delete_standing_order_failed\",\"detail\":\"{}\"}}",
                    e
                ),
            }
        }
        other => serde_json::json!({
            "error": "unknown_action",
            "detail": format!("Acción desconocida '{}'. Usá list, create, toggle o delete.", other),
        })
        .to_string(),
    }
}
