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

fn resolve_dev_project_root(
    db: &TenantDB,
    override_path: Option<&str>,
) -> Option<std::path::PathBuf> {
    if let Some(raw) = override_path.map(str::trim).filter(|s| !s.is_empty()) {
        let p = std::path::PathBuf::from(raw);
        if p.is_dir() {
            return Some(p);
        }
    }
    if let Ok(env_root) = std::env::var("AEGIS_AUTODEV_REPO_PATH") {
        let p = std::path::PathBuf::from(env_root.trim());
        if p.is_dir() {
            return Some(p);
        }
    }
    if let Ok(settings) = crate::workspace::config::WorkspaceConfig::load_all(db) {
        if let Some(root) = settings.project_root.as_deref().map(str::trim) {
            let p = std::path::PathBuf::from(root);
            if p.is_dir() {
                return Some(p);
            }
        }
    }
    std::env::current_dir()
        .ok()
        .and_then(|d| crate::workspace::config::detect_git_repo_root(&d))
}

fn dev_build_overview_enriched(
    db: &TenantDB,
    tenant_id: &str,
    state: &mut Value,
    override_path: Option<&str>,
) -> Value {
    let project_root = resolve_dev_project_root(db, override_path);

    if let Some(ref root) = project_root {
        let should_seed = state
            .get("projects")
            .and_then(Value::as_array)
            .is_some_and(|arr| arr.is_empty());
        if should_seed {
            let repo_name = root
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("Aegis-Core")
                .to_string();
            let now = now_iso();
            let seeded = json!({
                "id": new_short_id("proj"),
                "name": repo_name,
                "repo_path": root.to_string_lossy().to_string(),
                "stack": "Rust + React + SQLCipher",
                "description": "Repositorio activo detectado automáticamente por Aegis Dev Studio.",
                "default_branch": "main",
                "build_cmd": "cargo build -p ank-server",
                "test_cmd": "cargo test -p ank-core --lib",
                "status": "active",
                "created_at": now,
                "updated_at": now,
            });
            if let Some(arr) = state.get_mut("projects").and_then(Value::as_array_mut) {
                arr.push(seeded);
                let _ = write_state(db, "aegis.domain.dev", state);
            }
        }
    }

    let mut overview = dev_build_overview(state);
    if let Some(ref root) = project_root {
        let project_id = crate::chronos::night_shift::project_id_for_root(root);
        let persistence = crate::agents::persistence::AgentPersistence::from_env();
        let ledger = persistence
            .load_or_create_ledger(tenant_id, &project_id, &project_id)
            .unwrap_or_else(|_| {
                crate::agents::project_ledger::ProjectLedger::new(
                    project_id.clone(),
                    project_id.clone(),
                )
            });
        let report = crate::workspace::scout::ProjectScout::scan(root, Some(&ledger));
        let branch = if ledger
            .night_shift_config
            .verification_branch
            .trim()
            .is_empty()
        {
            "aegis/autodev".to_string()
        } else {
            ledger.night_shift_config.verification_branch.clone()
        };
        let compare_url = report
            .github_repo
            .as_deref()
            .map(|repo| format!("https://github.com/{repo}/compare/main...{branch}?expand=1"));
        let briefings: Vec<Value> = ledger
            .morning_briefings
            .into_iter()
            .rev()
            .take(5)
            .map(|b| json!(b))
            .collect();

        if let Some(obj) = overview.as_object_mut() {
            obj.insert(
                "live_scout".to_string(),
                json!({
                    "repo_name": report.repo_name,
                    "project_root": report.project_root,
                    "github_repo": report.github_repo,
                    "current_branch": report.current_branch,
                    "source_file_count": report.source_file_count,
                    "test_file_count": report.test_file_count,
                    "options": report.options,
                }),
            );
            obj.insert("playbook_rules".to_string(), json!(ledger.playbook_rules));
            obj.insert(
                "autodev_config".to_string(),
                json!(ledger.night_shift_config),
            );
            obj.insert("morning_briefings".to_string(), json!(briefings));
            obj.insert("compare_url".to_string(), json!(compare_url));
        }
    }
    overview
}

pub(super) fn execute_dev_tool(
    db: &TenantDB,
    tenant_id: &str,
    tool_name: &str,
    args: &Value,
) -> Result<Value, String> {
    let mut state = read_state(db, "aegis.domain.dev", dev_default_state())?;

    match tool_name {
        "dev_get_overview" => Ok(dev_build_overview_enriched(db, tenant_id, &mut state, None)),
        "dev_sync_scout_issues" => {
            let override_path = args.get("repo_path").and_then(Value::as_str);
            let root = resolve_dev_project_root(db, override_path).ok_or_else(|| {
                "No se encontró un repositorio local activo para escanear.".to_string()
            })?;
            let project_id = crate::chronos::night_shift::project_id_for_root(&root);
            let persistence = crate::agents::persistence::AgentPersistence::from_env();
            let ledger = persistence
                .load_or_create_ledger(tenant_id, &project_id, &project_id)
                .ok();
            let report = crate::workspace::scout::ProjectScout::scan(&root, ledger.as_ref());

            let mut added_count = 0usize;
            if let Some(tasks) = state.get_mut("tasks").and_then(Value::as_array_mut) {
                for opt in &report.options {
                    let exists = tasks.iter().any(|t| {
                        t.get("title")
                            .and_then(Value::as_str)
                            .is_some_and(|s| s.eq_ignore_ascii_case(&opt.title))
                    });
                    if exists {
                        continue;
                    }
                    let now = now_iso();
                    let difficulty = if opt.effort.eq_ignore_ascii_case("S") {
                        "good_first_issue"
                    } else {
                        "medium"
                    };
                    let priority = if opt.impact.eq_ignore_ascii_case("high") {
                        "high"
                    } else {
                        "medium"
                    };
                    tasks.insert(
                        0,
                        json!({
                            "id": new_short_id("tsk"),
                            "project_id": project_id,
                            "title": opt.title,
                            "kind": opt.category,
                            "priority": priority,
                            "status": "backlog",
                            "difficulty": difficulty,
                            "file_refs": "",
                            "notes": opt.rationale,
                            "verification_cmd": opt.done_check.clone().unwrap_or_default(),
                            "execution_prompt": opt.execution_prompt,
                            "created_at": now,
                            "updated_at": now,
                        }),
                    );
                    added_count += 1;
                }
            }
            if added_count > 0 {
                write_state(db, "aegis.domain.dev", &state)?;
            }
            let mut overview =
                dev_build_overview_enriched(db, tenant_id, &mut state, override_path);
            if let Some(obj) = overview.as_object_mut() {
                obj.insert("synced_added".to_string(), json!(added_count));
            }
            Ok(overview)
        }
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
