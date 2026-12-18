use super::{find_item_index, new_short_id, now_iso, read_state, set_str_if_present, write_state};
use crate::enclave::TenantDB;
use serde_json::{json, Value};

// ── 2. Aegis Dev Studio (`aegis.domain.dev`) ──────────────────────────────────

fn dev_default_state() -> Value {
    json!({ "projects": [], "tasks": [], "snippets": [] })
}

fn dev_build_overview(state: &Value) -> Value {
    let projects = state
        .get("projects")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let tasks = state
        .get("tasks")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let snippets = state
        .get("snippets")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    let open_tasks = tasks
        .iter()
        .filter(|t| t.get("status").and_then(Value::as_str) != Some("done"))
        .count();
    let in_progress_tasks = tasks
        .iter()
        .filter(|t| t.get("status").and_then(Value::as_str) == Some("in_progress"))
        .count();
    let bugs_count = tasks
        .iter()
        .filter(|t| {
            t.get("kind").and_then(Value::as_str) == Some("bug")
                && t.get("status").and_then(Value::as_str) != Some("done")
        })
        .count();

    json!({
        "success": true,
        "projects": projects,
        "tasks": tasks,
        "snippets": snippets,
        "stats": {
            "total_projects": projects.len(),
            "open_tasks": open_tasks,
            "in_progress_tasks": in_progress_tasks,
            "bugs_count": bugs_count,
            "total_snippets": snippets.len(),
        }
    })
}

pub(super) fn execute_dev_tool(
    db: &TenantDB,
    tool_name: &str,
    args: &Value,
) -> Result<Value, String> {
    let mut state = read_state(db, "aegis.domain.dev", dev_default_state())?;

    match tool_name {
        "dev_get_overview" => Ok(dev_build_overview(&state)),
        "dev_manage_project" => {
            let action = args
                .get("action")
                .and_then(Value::as_str)
                .unwrap_or("add")
                .trim()
                .to_lowercase();
            let projects = state["projects"]
                .as_array_mut()
                .ok_or_else(|| "Corrupt dev projects state".to_string())?;

            match action.as_str() {
                "list" => {
                    Ok(json!({ "success": true, "projects": projects, "count": projects.len() }))
                }
                "delete" => {
                    let idx = find_item_index(
                        projects,
                        args.get("id").and_then(Value::as_str),
                        &["name"],
                        args.get("name").and_then(Value::as_str),
                    )
                    .ok_or_else(|| "Proyecto no encontrado".to_string())?;
                    let removed = projects.remove(idx);
                    write_state(db, "aegis.domain.dev", &state)?;
                    Ok(json!({ "success": true, "deleted": removed }))
                }
                "add" | "update" => {
                    let name_opt = args.get("name").and_then(Value::as_str);
                    if let Some(idx) = find_item_index(
                        projects,
                        args.get("id").and_then(Value::as_str),
                        &["name"],
                        name_opt,
                    ) {
                        if let Some(obj) = projects[idx].as_object_mut() {
                            set_str_if_present(obj, args, "name");
                            set_str_if_present(obj, args, "repo_path");
                            set_str_if_present(obj, args, "stack");
                            set_str_if_present(obj, args, "description");
                            set_str_if_present(obj, args, "default_branch");
                            set_str_if_present(obj, args, "build_cmd");
                            set_str_if_present(obj, args, "test_cmd");
                            set_str_if_present(obj, args, "status");
                            obj.insert("updated_at".into(), json!(now_iso()));
                        }
                        let updated = projects[idx].clone();
                        write_state(db, "aegis.domain.dev", &state)?;
                        Ok(json!({ "success": true, "mode": "updated", "project": updated }))
                    } else {
                        if action == "update" {
                            return Err("Proyecto no encontrado para actualizar".into());
                        }
                        let name = name_opt
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .ok_or_else(|| {
                                "El campo 'name' es requerido para registrar un proyecto"
                                    .to_string()
                            })?;
                        let now = now_iso();
                        let proj = json!({
                            "id": new_short_id("proj"),
                            "name": name,
                            "repo_path": args.get("repo_path").and_then(Value::as_str).unwrap_or(""),
                            "stack": args.get("stack").and_then(Value::as_str).unwrap_or("Full-Stack"),
                            "description": args.get("description").and_then(Value::as_str).unwrap_or(""),
                            "default_branch": args.get("default_branch").and_then(Value::as_str).unwrap_or("main"),
                            "build_cmd": args.get("build_cmd").and_then(Value::as_str).unwrap_or(""),
                            "test_cmd": args.get("test_cmd").and_then(Value::as_str).unwrap_or(""),
                            "status": args.get("status").and_then(Value::as_str).unwrap_or("active"),
                            "created_at": now,
                            "updated_at": now,
                        });
                        projects.insert(0, proj.clone());
                        write_state(db, "aegis.domain.dev", &state)?;
                        Ok(json!({ "success": true, "mode": "created", "project": proj }))
                    }
                }
                _ => Err(format!(
                    "Acción desconocida en dev_manage_project: {}",
                    action
                )),
            }
        }
        "dev_manage_task" => {
            let action = args
                .get("action")
                .and_then(Value::as_str)
                .unwrap_or("add")
                .trim()
                .to_lowercase();
            let tasks = state["tasks"]
                .as_array_mut()
                .ok_or_else(|| "Corrupt dev tasks state".to_string())?;

            match action.as_str() {
                "list" => {
                    let status_f = args.get("status").and_then(Value::as_str);
                    let kind_f = args.get("kind").and_then(Value::as_str);
                    let filtered: Vec<Value> = tasks
                        .iter()
                        .filter(|t| {
                            status_f
                                .is_none_or(|s| t.get("status").and_then(Value::as_str) == Some(s))
                                && kind_f.is_none_or(|k| {
                                    t.get("kind").and_then(Value::as_str) == Some(k)
                                })
                        })
                        .cloned()
                        .collect();
                    Ok(json!({ "success": true, "tasks": filtered, "count": filtered.len() }))
                }
                "delete" => {
                    let idx = find_item_index(
                        tasks,
                        args.get("id").and_then(Value::as_str),
                        &["title"],
                        args.get("title").and_then(Value::as_str),
                    )
                    .ok_or_else(|| "Tarea técnica no encontrada".to_string())?;
                    let removed = tasks.remove(idx);
                    write_state(db, "aegis.domain.dev", &state)?;
                    Ok(json!({ "success": true, "deleted": removed }))
                }
                "add" | "update" => {
                    let title_opt = args.get("title").and_then(Value::as_str);
                    if let Some(idx) = find_item_index(
                        tasks,
                        args.get("id").and_then(Value::as_str),
                        &["title"],
                        title_opt,
                    ) {
                        if let Some(obj) = tasks[idx].as_object_mut() {
                            set_str_if_present(obj, args, "project_id");
                            set_str_if_present(obj, args, "title");
                            set_str_if_present(obj, args, "kind");
                            set_str_if_present(obj, args, "priority");
                            set_str_if_present(obj, args, "status");
                            set_str_if_present(obj, args, "file_refs");
                            set_str_if_present(obj, args, "notes");
                            obj.insert("updated_at".into(), json!(now_iso()));
                        }
                        let updated = tasks[idx].clone();
                        write_state(db, "aegis.domain.dev", &state)?;
                        Ok(json!({ "success": true, "mode": "updated", "task": updated }))
                    } else {
                        if action == "update" {
                            return Err("Tarea técnica no encontrada para actualizar".into());
                        }
                        let title = title_opt
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .ok_or_else(|| {
                                "El campo 'title' es requerido para crear una tarea".to_string()
                            })?;
                        let now = now_iso();
                        let task = json!({
                            "id": new_short_id("tsk"),
                            "project_id": args.get("project_id").and_then(Value::as_str).unwrap_or(""),
                            "title": title,
                            "kind": args.get("kind").and_then(Value::as_str).unwrap_or("feature"),
                            "priority": args.get("priority").and_then(Value::as_str).unwrap_or("medium"),
                            "status": args.get("status").and_then(Value::as_str).unwrap_or("backlog"),
                            "file_refs": args.get("file_refs").and_then(Value::as_str).unwrap_or(""),
                            "notes": args.get("notes").and_then(Value::as_str).unwrap_or(""),
                            "created_at": now,
                            "updated_at": now,
                        });
                        tasks.insert(0, task.clone());
                        write_state(db, "aegis.domain.dev", &state)?;
                        Ok(json!({ "success": true, "mode": "created", "task": task }))
                    }
                }
                _ => Err(format!("Acción desconocida en dev_manage_task: {}", action)),
            }
        }
        "dev_manage_snippet" => {
            let action = args
                .get("action")
                .and_then(Value::as_str)
                .unwrap_or("save")
                .trim()
                .to_lowercase();
            let snippets = state["snippets"]
                .as_array_mut()
                .ok_or_else(|| "Corrupt dev snippets state".to_string())?;

            match action.as_str() {
                "list" => {
                    Ok(json!({ "success": true, "snippets": snippets, "count": snippets.len() }))
                }
                "delete" => {
                    let idx = find_item_index(
                        snippets,
                        args.get("id").and_then(Value::as_str),
                        &["title"],
                        args.get("title").and_then(Value::as_str),
                    )
                    .ok_or_else(|| "Snippet no encontrado".to_string())?;
                    let removed = snippets.remove(idx);
                    write_state(db, "aegis.domain.dev", &state)?;
                    Ok(json!({ "success": true, "deleted": removed }))
                }
                "save" => {
                    let title_opt = args.get("title").and_then(Value::as_str);
                    if let Some(idx) = find_item_index(
                        snippets,
                        args.get("id").and_then(Value::as_str),
                        &["title"],
                        title_opt,
                    ) {
                        if let Some(obj) = snippets[idx].as_object_mut() {
                            set_str_if_present(obj, args, "title");
                            set_str_if_present(obj, args, "language");
                            set_str_if_present(obj, args, "code");
                            set_str_if_present(obj, args, "tags");
                            set_str_if_present(obj, args, "description");
                            obj.insert("updated_at".into(), json!(now_iso()));
                        }
                        let updated = snippets[idx].clone();
                        write_state(db, "aegis.domain.dev", &state)?;
                        Ok(json!({ "success": true, "mode": "updated", "snippet": updated }))
                    } else {
                        let title = title_opt
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .ok_or_else(|| {
                                "El campo 'title' es requerido para guardar un snippet".to_string()
                            })?;
                        let now = now_iso();
                        let snip = json!({
                            "id": new_short_id("snp"),
                            "title": title,
                            "language": args.get("language").and_then(Value::as_str).unwrap_or("bash"),
                            "code": args.get("code").and_then(Value::as_str).unwrap_or(""),
                            "tags": args.get("tags").and_then(Value::as_str).unwrap_or(""),
                            "description": args.get("description").and_then(Value::as_str).unwrap_or(""),
                            "created_at": now,
                            "updated_at": now,
                        });
                        snippets.insert(0, snip.clone());
                        write_state(db, "aegis.domain.dev", &state)?;
                        Ok(json!({ "success": true, "mode": "created", "snippet": snip }))
                    }
                }
                _ => Err(format!(
                    "Acción desconocida en dev_manage_snippet: {}",
                    action
                )),
            }
        }
        _ => Err(format!(
            "Herramienta desconocida en Aegis Dev Studio: {}",
            tool_name
        )),
    }
}
