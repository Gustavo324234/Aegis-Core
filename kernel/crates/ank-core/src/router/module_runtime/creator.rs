use super::{find_item_index, new_short_id, now_iso, read_state, set_str_if_present, write_state};
use crate::enclave::TenantDB;
use serde_json::{json, Value};

// ── 1. Aegis Creator Studio (`aegis.domain.creator`) ──────────────────────────

fn creator_default_state() -> Value {
    json!({ "ideas": [], "scripts": [], "calendar": [] })
}

fn creator_build_overview(state: &Value) -> Value {
    let ideas = state
        .get("ideas")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let scripts = state
        .get("scripts")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let calendar = state
        .get("calendar")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    let ready_to_film = scripts
        .iter()
        .filter(|s| s.get("status").and_then(Value::as_str) == Some("ready_to_film"))
        .count();
    let scheduled_posts = calendar
        .iter()
        .filter(|c| c.get("status").and_then(Value::as_str) != Some("published"))
        .count();

    let mut by_platform: serde_json::Map<String, Value> = serde_json::Map::new();
    for item in ideas.iter().chain(scripts.iter()) {
        let p = item
            .get("platform")
            .and_then(Value::as_str)
            .unwrap_or("tiktok_reels")
            .to_string();
        let next = by_platform.get(&p).and_then(Value::as_u64).unwrap_or(0) + 1;
        by_platform.insert(p, json!(next));
    }

    json!({
        "success": true,
        "ideas": ideas,
        "scripts": scripts,
        "calendar": calendar,
        "stats": {
            "total_ideas": ideas.len(),
            "total_scripts": scripts.len(),
            "ready_to_film": ready_to_film,
            "scheduled_posts": scheduled_posts,
            "by_platform": Value::Object(by_platform),
        }
    })
}

pub(super) fn execute_creator_tool(
    db: &TenantDB,
    tool_name: &str,
    args: &Value,
) -> Result<Value, String> {
    let mut state = read_state(db, "aegis.domain.creator", creator_default_state())?;

    match tool_name {
        "creator_get_overview" => Ok(creator_build_overview(&state)),
        "creator_manage_idea" => {
            let action = args
                .get("action")
                .and_then(Value::as_str)
                .unwrap_or("add")
                .trim()
                .to_lowercase();
            let ideas = state["ideas"]
                .as_array_mut()
                .ok_or_else(|| "Corrupt creator ideas state".to_string())?;

            match action.as_str() {
                "list" => {
                    let plat_f = args.get("platform").and_then(Value::as_str);
                    let status_f = args.get("status").and_then(Value::as_str);
                    let filtered: Vec<Value> = ideas
                        .iter()
                        .filter(|it| {
                            plat_f.is_none_or(|p| {
                                it.get("platform").and_then(Value::as_str) == Some(p)
                            }) && status_f
                                .is_none_or(|s| it.get("status").and_then(Value::as_str) == Some(s))
                        })
                        .cloned()
                        .collect();
                    Ok(json!({ "success": true, "ideas": filtered, "count": filtered.len() }))
                }
                "delete" => {
                    let idx = find_item_index(
                        ideas,
                        args.get("id").and_then(Value::as_str),
                        &["title"],
                        args.get("title").and_then(Value::as_str),
                    )
                    .ok_or_else(|| "No se encontró la idea a eliminar".to_string())?;
                    let removed = ideas.remove(idx);
                    write_state(db, "aegis.domain.creator", &state)?;
                    Ok(json!({ "success": true, "deleted": removed }))
                }
                "add" | "update" => {
                    let id_opt = args.get("id").and_then(Value::as_str);
                    let title_opt = args.get("title").and_then(Value::as_str);
                    if let Some(idx) = find_item_index(ideas, id_opt, &["title"], title_opt) {
                        if let Some(obj) = ideas[idx].as_object_mut() {
                            set_str_if_present(obj, args, "title");
                            set_str_if_present(obj, args, "platform");
                            set_str_if_present(obj, args, "hook");
                            set_str_if_present(obj, args, "pillar");
                            set_str_if_present(obj, args, "notes");
                            set_str_if_present(obj, args, "status");
                            set_str_if_present(obj, args, "priority");
                            obj.insert("updated_at".into(), json!(now_iso()));
                        }
                        let updated = ideas[idx].clone();
                        write_state(db, "aegis.domain.creator", &state)?;
                        Ok(json!({ "success": true, "mode": "updated", "idea": updated }))
                    } else {
                        if action == "update" {
                            return Err(
                                "No se encontró la idea especificada para actualizar".into()
                            );
                        }
                        let title = title_opt
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .ok_or_else(|| {
                                "El campo 'title' es requerido para agregar una idea".to_string()
                            })?;
                        let now = now_iso();
                        let item = json!({
                            "id": new_short_id("idea"),
                            "title": title,
                            "platform": args.get("platform").and_then(Value::as_str).unwrap_or("tiktok_reels"),
                            "hook": args.get("hook").and_then(Value::as_str).unwrap_or(""),
                            "pillar": args.get("pillar").and_then(Value::as_str).unwrap_or("General"),
                            "notes": args.get("notes").and_then(Value::as_str).unwrap_or(""),
                            "status": args.get("status").and_then(Value::as_str).unwrap_or("idea"),
                            "priority": args.get("priority").and_then(Value::as_str).unwrap_or("medium"),
                            "created_at": now,
                            "updated_at": now,
                        });
                        ideas.insert(0, item.clone());
                        write_state(db, "aegis.domain.creator", &state)?;
                        Ok(json!({ "success": true, "mode": "created", "idea": item }))
                    }
                }
                _ => Err(format!(
                    "Acción desconocida en creator_manage_idea: {}",
                    action
                )),
            }
        }
        "creator_manage_script" => {
            let action = args
                .get("action")
                .and_then(Value::as_str)
                .unwrap_or("save")
                .trim()
                .to_lowercase();
            let linked_idea_id = args
                .get("idea_id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);

            let scripts_res = {
                let scripts = state["scripts"]
                    .as_array_mut()
                    .ok_or_else(|| "Corrupt creator scripts state".to_string())?;
                match action.as_str() {
                    "list" => {
                        let plat_f = args.get("platform").and_then(Value::as_str);
                        let filtered: Vec<Value> = scripts
                            .iter()
                            .filter(|it| {
                                plat_f.is_none_or(|p| {
                                    it.get("platform").and_then(Value::as_str) == Some(p)
                                })
                            })
                            .cloned()
                            .collect();
                        return Ok(
                            json!({ "success": true, "scripts": filtered, "count": filtered.len() }),
                        );
                    }
                    "delete" => {
                        let idx = find_item_index(
                            scripts,
                            args.get("id").and_then(Value::as_str),
                            &["title"],
                            args.get("title").and_then(Value::as_str),
                        )
                        .ok_or_else(|| "No se encontró el guion a eliminar".to_string())?;
                        let removed = scripts.remove(idx);
                        write_state(db, "aegis.domain.creator", &state)?;
                        return Ok(json!({ "success": true, "deleted": removed }));
                    }
                    "save" | "update" => {
                        let id_opt = args.get("id").and_then(Value::as_str);
                        let title_opt = args.get("title").and_then(Value::as_str);
                        let existing_idx = find_item_index(scripts, id_opt, &["title"], title_opt);
                        if let Some(idx) = existing_idx {
                            if let Some(obj) = scripts[idx].as_object_mut() {
                                set_str_if_present(obj, args, "idea_id");
                                set_str_if_present(obj, args, "title");
                                set_str_if_present(obj, args, "platform");
                                set_str_if_present(obj, args, "hook_0_3s");
                                set_str_if_present(obj, args, "body_script");
                                set_str_if_present(obj, args, "b_roll_notes");
                                set_str_if_present(obj, args, "cta");
                                set_str_if_present(obj, args, "caption");
                                set_str_if_present(obj, args, "hashtags");
                                set_str_if_present(obj, args, "status");
                                if let Some(dur) =
                                    args.get("estimated_duration_secs").and_then(Value::as_u64)
                                {
                                    obj.insert("estimated_duration_secs".into(), json!(dur));
                                }
                                obj.insert("updated_at".into(), json!(now_iso()));
                            }
                            Ok(("updated", scripts[idx].clone()))
                        } else {
                            if action == "update" {
                                return Err("No se encontró el guion para actualizar".into());
                            }
                            let title = title_opt
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .ok_or_else(|| {
                                    "El campo 'title' es requerido para guardar un guion"
                                        .to_string()
                                })?;
                            let hook = args.get("hook_0_3s").and_then(Value::as_str).unwrap_or("");
                            let body = args
                                .get("body_script")
                                .and_then(Value::as_str)
                                .unwrap_or("");
                            let cta = args.get("cta").and_then(Value::as_str).unwrap_or("");
                            let est_secs = args
                                .get("estimated_duration_secs")
                                .and_then(Value::as_u64)
                                .unwrap_or_else(|| {
                                    let words = format!("{} {} {}", hook, body, cta)
                                        .split_whitespace()
                                        .count();
                                    ((words as f64 / 2.3).ceil() as u64).max(15)
                                });
                            let now = now_iso();
                            let script = json!({
                                "id": new_short_id("scr"),
                                "idea_id": linked_idea_id.clone().unwrap_or_default(),
                                "title": title,
                                "platform": args.get("platform").and_then(Value::as_str).unwrap_or("tiktok_reels"),
                                "hook_0_3s": hook,
                                "body_script": body,
                                "b_roll_notes": args.get("b_roll_notes").and_then(Value::as_str).unwrap_or(""),
                                "cta": cta,
                                "caption": args.get("caption").and_then(Value::as_str).unwrap_or(""),
                                "hashtags": args.get("hashtags").and_then(Value::as_str).unwrap_or(""),
                                "estimated_duration_secs": est_secs,
                                "status": args.get("status").and_then(Value::as_str).unwrap_or("ready_to_film"),
                                "created_at": now,
                                "updated_at": now,
                            });
                            scripts.insert(0, script.clone());
                            Ok(("created", script))
                        }
                    }
                    _ => Err(format!(
                        "Acción desconocida en creator_manage_script: {}",
                        action
                    )),
                }
            }?;

            if let Some(ref iid) = linked_idea_id {
                if let Some(ideas) = state.get_mut("ideas").and_then(Value::as_array_mut) {
                    if let Some(idea) = ideas
                        .iter_mut()
                        .find(|it| it.get("id").and_then(Value::as_str) == Some(iid.as_str()))
                    {
                        if idea.get("status").and_then(Value::as_str) == Some("idea") {
                            if let Some(obj) = idea.as_object_mut() {
                                obj.insert("status".into(), json!("scripting"));
                                obj.insert("updated_at".into(), json!(now_iso()));
                            }
                        }
                    }
                }
            }

            write_state(db, "aegis.domain.creator", &state)?;
            Ok(json!({ "success": true, "mode": scripts_res.0, "script": scripts_res.1 }))
        }
        "creator_schedule_post" => {
            let action = args
                .get("action")
                .and_then(Value::as_str)
                .unwrap_or("schedule")
                .trim()
                .to_lowercase();
            let calendar = state["calendar"]
                .as_array_mut()
                .ok_or_else(|| "Corrupt creator calendar state".to_string())?;

            match action.as_str() {
                "list" => {
                    Ok(json!({ "success": true, "calendar": calendar, "count": calendar.len() }))
                }
                "delete" => {
                    let idx = find_item_index(
                        calendar,
                        args.get("id").and_then(Value::as_str),
                        &["title"],
                        args.get("title").and_then(Value::as_str),
                    )
                    .ok_or_else(|| "No se encontró la publicación programada".to_string())?;
                    let removed = calendar.remove(idx);
                    write_state(db, "aegis.domain.creator", &state)?;
                    Ok(json!({ "success": true, "deleted": removed }))
                }
                "schedule" | "update" => {
                    if let Some(idx) = find_item_index(
                        calendar,
                        args.get("id").and_then(Value::as_str),
                        &["title"],
                        args.get("title").and_then(Value::as_str),
                    ) {
                        if let Some(obj) = calendar[idx].as_object_mut() {
                            set_str_if_present(obj, args, "title");
                            set_str_if_present(obj, args, "platform");
                            set_str_if_present(obj, args, "publish_at");
                            set_str_if_present(obj, args, "script_id");
                            set_str_if_present(obj, args, "caption");
                            set_str_if_present(obj, args, "hashtags");
                            set_str_if_present(obj, args, "status");
                            obj.insert("updated_at".into(), json!(now_iso()));
                        }
                        let updated = calendar[idx].clone();
                        write_state(db, "aegis.domain.creator", &state)?;
                        Ok(json!({ "success": true, "mode": "updated", "post": updated }))
                    } else {
                        if action == "update" {
                            return Err("No se encontró la publicación para actualizar".into());
                        }
                        let title = args
                            .get("title")
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .ok_or_else(|| "El campo 'title' es requerido".to_string())?;
                        let publish_at = args
                            .get("publish_at")
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .unwrap_or("Por definir");
                        let post = json!({
                            "id": new_short_id("post"),
                            "title": title,
                            "platform": args.get("platform").and_then(Value::as_str).unwrap_or("tiktok_reels"),
                            "publish_at": publish_at,
                            "script_id": args.get("script_id").and_then(Value::as_str).unwrap_or(""),
                            "caption": args.get("caption").and_then(Value::as_str).unwrap_or(""),
                            "hashtags": args.get("hashtags").and_then(Value::as_str).unwrap_or(""),
                            "status": args.get("status").and_then(Value::as_str).unwrap_or("scheduled"),
                            "created_at": now_iso(),
                        });
                        calendar.push(post.clone());
                        calendar.sort_by(|a, b| {
                            let da = a.get("publish_at").and_then(Value::as_str).unwrap_or("");
                            let db_s = b.get("publish_at").and_then(Value::as_str).unwrap_or("");
                            da.cmp(db_s)
                        });
                        write_state(db, "aegis.domain.creator", &state)?;
                        Ok(json!({ "success": true, "mode": "scheduled", "post": post }))
                    }
                }
                _ => Err(format!(
                    "Acción desconocida en creator_schedule_post: {}",
                    action
                )),
            }
        }
        _ => Err(format!(
            "Herramienta desconocida en Aegis Creator Studio: {}",
            tool_name
        )),
    }
}
