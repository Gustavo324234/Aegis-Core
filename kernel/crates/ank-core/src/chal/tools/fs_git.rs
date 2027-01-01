use super::super::CognitiveHAL;
use crate::pcb::PCB;

impl CognitiveHAL {
    pub(super) async fn exec_fs_git_tool(
        &self,
        name: &str,
        args: serde_json::Value,
        _pid: &str,
        pcb: &PCB,
    ) -> String {
        match name {
            "call_plugin" => {
                let plugin_name = args["plugin_name"].as_str().unwrap_or("").to_string();
                let plugin_args = args["args"]
                    .as_object()
                    .map(|o| serde_json::Value::Object(o.clone()).to_string())
                    .unwrap_or_else(|| "{}".to_string());
                let tenant_id = pcb.tenant_id.as_deref().unwrap_or("default");
                let pm = self.plugin_manager.read().await;
                match pm
                    .execute_plugin(
                        tenant_id,
                        &plugin_name,
                        &plugin_args,
                        pcb.session_key.as_deref(),
                    )
                    .await
                {
                    Ok(result) => result,
                    // CORE-253: mensaje legible al usuario cuando el plugin no existe.
                    Err(crate::plugins::PluginError::FunctionNotFound(_)) => format!(
                        "El plugin '{}' no está instalado o no está activo en este tenant. \
                         Podés activarlo desde Configuración → Plugins.",
                        plugin_name
                    ),
                    Err(e) => format!("{{\"error\":\"{}\"}}", e),
                }
            }

            // CORE-263: supervisor pausa su ejecución esperando respuesta del usuario
            "approve_path" => {
                if !pcb.is_master {
                    return serde_json::json!({
                        "error": "forbidden",
                        "detail": "Only the server owner can approve external host paths."
                    })
                    .to_string();
                }
                let path = args["path"].as_str().unwrap_or("").to_string();

                if path.is_empty() {
                    return "{\"error\":\"empty_path\"}".to_string();
                }

                if !std::path::Path::new(&path).exists() {
                    return format!("{{\"error\":\"path_not_found\",\"path\":\"{}\"}}", path);
                }

                let tenant_id = match &pcb.tenant_id {
                    Some(t) => t.clone(),
                    None => return "{\"error\":\"no_tenant_id\"}".to_string(),
                };
                let Some(session_key) = Self::valid_pcb_session_key(pcb).map(str::to_string) else {
                    return "{\"error\":\"missing_session_key\"}".to_string();
                };

                let path_for_db = path.clone();
                match crate::enclave::TenantDB::with_async(tenant_id, session_key, move |db| {
                    db.add_approved_path(&path_for_db)
                })
                .await
                {
                    Ok(()) => serde_json::json!({
                        "status": "approved",
                        "path": path
                    })
                    .to_string(),
                    Err(e) => {
                        format!("{{\"error\":\"persist_failed\",\"detail\":\"{}\"}}", e)
                    }
                }
            }

            // CORE-277: búsqueda web para specialists
            "web_search" => {
                let query = args["query"].as_str().unwrap_or("").to_string();
                let max_results = args
                    .get("max_results")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(5)
                    .min(10) as usize;

                if query.is_empty() {
                    return "{\"error\":\"empty_query\"}".to_string();
                }

                let api_key = match std::env::var("BRAVE_SEARCH_API_KEY").ok() {
                    Some(k) if !k.is_empty() => k,
                    _ => {
                        return "{\"error\":\"web_search_not_configured\",\"detail\":\"BRAVE_SEARCH_API_KEY not set\"}".to_string();
                    }
                };

                match self
                    .http_client
                    .get("https://api.search.brave.com/res/v1/web/search")
                    .header("X-Subscription-Token", api_key)
                    .header("Accept", "application/json")
                    .query(&[("q", &query), ("count", &max_results.to_string())])
                    .send()
                    .await
                {
                    Ok(resp) => match resp.json::<serde_json::Value>().await {
                        Ok(data) => {
                            let empty = vec![];
                            let raw = data["web"]["results"].as_array().unwrap_or(&empty);
                            let results: Vec<serde_json::Value> = raw
                                .iter()
                                .take(max_results)
                                .map(|r| {
                                    serde_json::json!({
                                        "title": r["title"],
                                        "url": r["url"],
                                        "snippet": r["description"]
                                    })
                                })
                                .collect();
                            let count = results.len();
                            serde_json::json!({
                                "results": results,
                                "query": query,
                                "count": count
                            })
                            .to_string()
                        }
                        Err(e) => {
                            format!("{{\"error\":\"parse_failed\",\"detail\":\"{}\"}}", e)
                        }
                    },
                    Err(e) => format!("{{\"error\":\"search_failed\",\"detail\":\"{}\"}}", e),
                }
            }

            // CORE-436: Inspección read-only de repositorios GitHub vía HTTPS API (sin git clone)
            "inspect_github_repo" => {
                let raw_repo = args["repo"].as_str().unwrap_or("").trim();
                let Some((owner, repo)) = parse_github_repo_slug(raw_repo) else {
                    return "{\"error\":\"invalid_github_repo\",\"detail\":\"Se esperaba una URL https://github.com/owner/repo o slug owner/repo\"}".to_string();
                };

                let requested_paths: Vec<String> = args
                    .get("paths")
                    .and_then(|v| v.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|x| x.as_str().map(str::trim))
                            .filter(|s| !s.is_empty() && !s.contains(".."))
                            .take(5)
                            .map(String::from)
                            .collect()
                    })
                    .unwrap_or_default();

                let gh_token = std::env::var("GITHUB_TOKEN")
                    .ok()
                    .filter(|t| !t.trim().is_empty());

                let meta_url = format!("https://api.github.com/repos/{}/{}", owner, repo);
                let mut meta_req = self
                    .http_client
                    .get(&meta_url)
                    .header("User-Agent", "Aegis-Core/1.0")
                    .header("Accept", "application/vnd.github+json")
                    .timeout(std::time::Duration::from_secs(12));
                if let Some(ref tok) = gh_token {
                    meta_req = meta_req.bearer_auth(tok);
                }

                let meta_resp = match meta_req.send().await {
                    Ok(r) => r,
                    Err(e) => {
                        return serde_json::json!({
                            "error": "github_request_failed",
                            "detail": e.to_string()
                        })
                        .to_string();
                    }
                };
                if !meta_resp.status().is_success() {
                    let status = meta_resp.status().as_u16();
                    return serde_json::json!({
                        "error": "github_api_error",
                        "status": status,
                        "repo": format!("{}/{}", owner, repo)
                    })
                    .to_string();
                }

                let meta: serde_json::Value = match meta_resp.json().await {
                    Ok(v) => v,
                    Err(e) => {
                        return serde_json::json!({
                            "error": "github_parse_error",
                            "detail": e.to_string()
                        })
                        .to_string();
                    }
                };

                let default_branch = meta["default_branch"]
                    .as_str()
                    .unwrap_or("main")
                    .to_string();

                let tree_url = format!(
                    "https://api.github.com/repos/{}/{}/git/trees/{}?recursive=1",
                    owner, repo, default_branch
                );
                let mut tree_req = self
                    .http_client
                    .get(&tree_url)
                    .header("User-Agent", "Aegis-Core/1.0")
                    .header("Accept", "application/vnd.github+json")
                    .timeout(std::time::Duration::from_secs(12));
                if let Some(ref tok) = gh_token {
                    tree_req = tree_req.bearer_auth(tok);
                }

                let mut tree_sample: Vec<String> = Vec::new();
                let mut tree_truncated = false;
                if let Ok(tr) = tree_req.send().await {
                    if tr.status().is_success() {
                        if let Ok(tv) = tr.json::<serde_json::Value>().await {
                            tree_truncated = tv["truncated"].as_bool().unwrap_or(false);
                            if let Some(arr) = tv["tree"].as_array() {
                                if arr.len() > 180 {
                                    tree_truncated = true;
                                }
                                tree_sample = arr
                                    .iter()
                                    .take(180)
                                    .filter_map(|e| e["path"].as_str().map(String::from))
                                    .collect();
                            }
                        }
                    }
                }

                let paths_to_fetch = if requested_paths.is_empty() {
                    vec!["README.md".to_string()]
                } else {
                    requested_paths
                };

                let mut files = serde_json::Map::new();
                for path in paths_to_fetch {
                    let clean_path = path.trim_start_matches('/');
                    let raw_url = format!(
                        "https://raw.githubusercontent.com/{}/{}/{}/{}",
                        owner, repo, default_branch, clean_path
                    );
                    let mut raw_req = self
                        .http_client
                        .get(&raw_url)
                        .header("User-Agent", "Aegis-Core/1.0")
                        .timeout(std::time::Duration::from_secs(10));
                    if let Some(ref tok) = gh_token {
                        raw_req = raw_req.bearer_auth(tok);
                    }
                    if let Ok(resp) = raw_req.send().await {
                        if resp.status().is_success() {
                            if let Ok(text) = resp.text().await {
                                let preview: String = text.chars().take(4000).collect();
                                files.insert(
                                    clean_path.to_string(),
                                    serde_json::Value::String(preview),
                                );
                            }
                        }
                    }
                }

                serde_json::json!({
                    "repo": format!("{}/{}", owner, repo),
                    "description": meta["description"],
                    "language": meta["language"],
                    "stars": meta["stargazers_count"],
                    "forks": meta["forks_count"],
                    "default_branch": default_branch,
                    "topics": meta["topics"],
                    "tree_truncated": tree_truncated,
                    "tree_sample": tree_sample,
                    "files": files,
                    "read_only": true
                })
                .to_string()
            }

            // CORE-263: Chat Agent entrega la respuesta del usuario al supervisor pausado
            "read_file" => {
                let input_path = args["path"].as_str().unwrap_or("").to_string();
                let offset = args.get("offset").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                let length = args.get("length").and_then(|v| v.as_u64()).unwrap_or(200) as usize;

                let workspace = Self::get_tenant_workspace(pcb);
                let approved = Self::get_approved_paths(pcb).await;
                let autonomous = self.is_project_autonomous(pcb).await;

                let resolved =
                    match Self::resolve_path(&workspace, &input_path, &approved, autonomous) {
                        Ok(p) => p,
                        Err(e) => return e,
                    };

                match tokio::fs::read_to_string(&resolved).await {
                    Ok(content) => {
                        let lines: Vec<&str> = content.lines().collect();
                        let total = lines.len();
                        let start = offset.min(total);
                        let end = (offset + length).min(total);
                        let slice = &lines[start..end];
                        serde_json::json!({
                            "content": slice.join("\n"),
                            "total_lines": total,
                            "offset": offset,
                            "returned_lines": slice.len()
                        })
                        .to_string()
                    }
                    Err(e) => format!("{{\"error\":\"read_failed\",\"detail\":\"{}\"}}", e),
                }
            }

            "write_file" => {
                use tokio::io::AsyncWriteExt;

                let input_path = args["path"].as_str().unwrap_or("").to_string();
                let content = args["content"].as_str().unwrap_or("").to_string();
                let mode = args
                    .get("mode")
                    .and_then(|v| v.as_str())
                    .unwrap_or("rewrite");

                let workspace = Self::get_tenant_workspace(pcb);
                let autonomous = self.is_project_autonomous(pcb).await;

                // write_file stays inside the workspace — unless the project is
                // autonomous, in which case external writes are allowed too.
                let resolved = match Self::resolve_path(&workspace, &input_path, &[], autonomous) {
                    Ok(p) => p,
                    Err(_) => {
                        return "{\"error\":\"write_outside_workspace\",\"message\":\"write_file solo puede escribir dentro del workspace del tenant.\"}".to_string();
                    }
                };

                // CORE-500: enforce explicit per-agent file ownership before mutating disk.
                let owner_id = pcb.agent_id.map(|id| id.to_string()).unwrap_or_else(|| {
                    format!("tenant:{}", pcb.tenant_id.as_deref().unwrap_or("default"))
                });
                let normalized_target = resolved.to_string_lossy().to_string();
                if let Err(conflict) = self.file_ownership.claim(&owner_id, &normalized_target) {
                    return serde_json::json!({
                        "error": "file_ownership_conflict",
                        "path": conflict.path,
                        "owner": conflict.owner,
                        "requester": conflict.requester,
                        "suggested_action": "Esperá a que el agente propietario termine o coordiná mediante el supervisor antes de sobrescribir este archivo."
                    })
                    .to_string();
                }

                let existing_content = if mode != "append" && resolved.exists() {
                    tokio::fs::read_to_string(&resolved).await.ok()
                } else {
                    None
                };
                if mode != "append" {
                    if let Err(reason) = crate::chal::runtime_guards::check_truncated_write(
                        &resolved,
                        existing_content.as_deref(),
                        &content,
                    ) {
                        return serde_json::json!({
                            "error": "truncated_write_refused",
                            "path": resolved.to_string_lossy(),
                            "detail": reason,
                        })
                        .to_string();
                    }
                }

                // Crear directorios intermedios si es necesario
                if let Some(parent) = resolved.parent() {
                    if let Err(e) = tokio::fs::create_dir_all(parent).await {
                        return format!("{{\"error\":\"mkdir_failed\",\"detail\":\"{}\"}}", e);
                    }
                }

                let result = if mode == "append" {
                    match tokio::fs::OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(&resolved)
                        .await
                    {
                        Ok(mut f) => f.write_all(content.as_bytes()).await,
                        Err(e) => Err(e),
                    }
                } else {
                    tokio::fs::write(&resolved, content.as_bytes()).await
                };

                match result {
                    Ok(_) => serde_json::json!({
                        "status": "written",
                        "path": resolved.to_string_lossy()
                    })
                    .to_string(),
                    Err(e) => format!("{{\"error\":\"write_failed\",\"detail\":\"{}\"}}", e),
                }
            }

            "list_files" => {
                let input_path = args.get("path").and_then(|v| v.as_str()).unwrap_or(".");
                let depth = args
                    .get("depth")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(2)
                    .min(4) as usize;

                let workspace = Self::get_tenant_workspace(pcb);
                let approved = Self::get_approved_paths(pcb).await;
                let autonomous = self.is_project_autonomous(pcb).await;

                let resolved =
                    match Self::resolve_path(&workspace, input_path, &approved, autonomous) {
                        Ok(p) => p,
                        Err(e) => return e,
                    };

                fn walk(dir: &std::path::Path, max_depth: usize, current: usize) -> Vec<String> {
                    if current > max_depth {
                        return vec![];
                    }
                    let mut entries = vec![];
                    if let Ok(rd) = std::fs::read_dir(dir) {
                        let mut items: Vec<_> = rd.flatten().collect();
                        items.sort_by_key(|e| e.file_name());
                        for entry in items {
                            let path = entry.path();
                            let name = path
                                .file_name()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .to_string();
                            if name.starts_with('.') || name == "target" || name == "node_modules" {
                                continue;
                            }
                            if path.is_dir() {
                                entries.push(format!("[DIR]  {}", name));
                                for s in walk(&path, max_depth, current + 1) {
                                    entries.push(format!("  {}", s));
                                }
                            } else {
                                entries.push(format!("[FILE] {}", name));
                            }
                        }
                    }
                    entries
                }

                let listing = walk(&resolved, depth, 0);
                serde_json::json!({
                    "path": resolved.to_string_lossy(),
                    "entries": listing
                })
                .to_string()
            }

            // CORE-496: ejecuta herramientas por argv en el executor seguro compartido.
            "execute_command" => {
                use crate::executor::command::{
                    parse_command_line, run_command, validate_argv_for_tenant, CommandError,
                    DEFAULT_ALLOWED_PROGRAMS, DEFAULT_COMMAND_TIMEOUT_SECS,
                    DEFAULT_MAX_OUTPUT_BYTES, NON_MASTER_ALLOWED_PROGRAMS,
                };

                if !pcb.is_master
                    && std::env::var("AEGIS_ALLOW_NON_MASTER_EXEC").as_deref() != Ok("1")
                {
                    return serde_json::json!({
                        "error": "forbidden",
                        "detail": "Host command execution is restricted to the server owner."
                    })
                    .to_string();
                }

                let timeout_secs = std::env::var("AEGIS_COMMAND_TIMEOUT")
                    .ok()
                    .and_then(|v| v.parse::<u64>().ok())
                    .unwrap_or(DEFAULT_COMMAND_TIMEOUT_SECS)
                    .max(1);

                let command = args["command"].as_str().unwrap_or("").trim();
                if command.is_empty() {
                    return serde_json::json!({ "error": "empty_command" }).to_string();
                }

                let allowed_programs = if pcb.is_master {
                    DEFAULT_ALLOWED_PROGRAMS
                } else {
                    NON_MASTER_ALLOWED_PROGRAMS
                };

                let argv = match parse_command_line(command).and_then(|parsed| {
                    validate_argv_for_tenant(&parsed, allowed_programs, pcb.is_master)
                        .map(|_| parsed)
                }) {
                    Ok(argv) => argv,
                    Err(CommandError::ProgramNotAllowed(program)) => {
                        let detail = format!("'{}' is not whitelisted", program);
                        let hint =
                            crate::chal::runtime_guards::shell_mismatch_hint(command, &detail);
                        return serde_json::json!({
                            "error": "command_not_allowed",
                            "detail": detail,
                            "hint": hint,
                            "allowed": allowed_programs,
                        })
                        .to_string();
                    }
                    Err(e) => {
                        let error_code = match e {
                            CommandError::ForbiddenOperator(_) => "forbidden_shell_operator",
                            CommandError::PathTraversal => "path_traversal_not_allowed",
                            CommandError::AbsolutePathNotAllowed => "absolute_path_not_allowed",
                            CommandError::InvalidQuoting(_) | CommandError::EmptyCommand => {
                                "invalid_command"
                            }
                            _ => "command_rejected",
                        };
                        let detail = e.to_string();
                        let hint =
                            crate::chal::runtime_guards::shell_mismatch_hint(command, &detail);
                        return serde_json::json!({
                            "error": error_code,
                            "detail": detail,
                            "hint": hint,
                        })
                        .to_string();
                    }
                };

                let workspace = Self::get_tenant_workspace(pcb);
                if let Err(e) = tokio::fs::create_dir_all(&workspace).await {
                    return serde_json::json!({
                        "error": "workspace_unavailable",
                        "detail": e.to_string(),
                    })
                    .to_string();
                }
                let cwd_arg = args.get("cwd").and_then(|v| v.as_str()).unwrap_or(".");
                let cwd = match Self::resolve_path(&workspace, cwd_arg, &[], false) {
                    Ok(p) if p.is_dir() => p,
                    _ => workspace.clone(),
                };

                // Shared Cargo target cache to speed up sub-agent verification.
                let central_target = workspace
                    .parent()
                    .unwrap_or(&workspace)
                    .join("cargo_target_cache");
                let mut envs = vec![(
                    "CARGO_TARGET_DIR",
                    central_target.to_string_lossy().to_string(),
                )];
                if crate::chal::runtime_guards::has_sccache() {
                    envs.push(("RUSTC_WRAPPER", "sccache".to_string()));
                }

                match run_command(
                    &argv,
                    &cwd,
                    &workspace,
                    allowed_programs,
                    std::time::Duration::from_secs(timeout_secs),
                    DEFAULT_MAX_OUTPUT_BYTES,
                    &envs,
                )
                .await
                {
                    Ok(output) => {
                        let hint = if output.exit_code != 0 {
                            crate::chal::runtime_guards::shell_mismatch_hint(
                                command,
                                &output.stderr,
                            )
                        } else {
                            None
                        };
                        serde_json::json!({
                            "exit_code": output.exit_code,
                            "stdout": output.stdout,
                            "stderr": output.stderr,
                            "stdout_truncated": output.stdout_truncated,
                            "stderr_truncated": output.stderr_truncated,
                            "cwd": cwd.to_string_lossy(),
                            "hint": hint,
                        })
                        .to_string()
                    }
                    Err(CommandError::Timeout(secs)) => serde_json::json!({
                        "error": "timeout",
                        "detail": format!("command exceeded {}s", secs),
                    })
                    .to_string(),
                    Err(CommandError::SpawnFailed { program, detail }) => serde_json::json!({
                        "error": "spawn_failed",
                        "detail": format!(
                            "no se pudo ejecutar '{}': {}. Verificá que el programa esté instalado manualmente (Aegis no instala paquetes).",
                            program, detail
                        ),
                    })
                    .to_string(),
                    Err(e) => serde_json::json!({
                        "error": "command_rejected",
                        "detail": e.to_string(),
                    })
                    .to_string(),
                }
            }

            "manage_workspace" => {
                let action = args
                    .get("action")
                    .and_then(|v| v.as_str())
                    .unwrap_or("get")
                    .trim();
                let tenant_id = pcb.tenant_id.as_deref().unwrap_or("default");
                let Some(session_key) = Self::valid_pcb_session_key(pcb) else {
                    return serde_json::json!({
                        "error": "missing_session_key",
                        "message": "No hay clave de sesión válida para abrir el enclave del tenant."
                    })
                    .to_string();
                };
                let db = match crate::enclave::TenantDB::open(tenant_id, session_key) {
                    Ok(db) => db,
                    Err(e) => {
                        return serde_json::json!({
                            "error": "enclave_open_failed",
                            "detail": e.to_string(),
                        })
                        .to_string();
                    }
                };
                match action {
                    "get" => match crate::workspace::config::WorkspaceConfig::load_all_for_tenant(
                        &db,
                        pcb.is_master,
                    ) {
                        Ok(s) => serde_json::json!({
                            "project_root": s.project_root,
                            "github_repo": s.github_repo,
                            "github_token_configured": s.github_token.is_some(),
                        })
                        .to_string(),
                        Err(e) => serde_json::json!({ "error": e.to_string() }).to_string(),
                    },
                    "set" => {
                        if !pcb.is_master {
                            return serde_json::json!({
                                "error": "forbidden",
                                "detail": "Only the server owner can bind external host directories as project_root."
                            })
                            .to_string();
                        }
                        let raw_root = args
                            .get("project_root")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .trim();
                        if raw_root.is_empty() {
                            return serde_json::json!({
                                "error": "missing_project_root",
                                "message": "Indicá la ruta de la carpeta en la que querés trabajar."
                            })
                            .to_string();
                        }
                        let root_path = std::path::Path::new(raw_root);
                        if !root_path.is_dir() {
                            return serde_json::json!({
                                "error": "directory_not_found",
                                "path": raw_root,
                                "message": format!("La carpeta '{raw_root}' no existe o no es accesible.")
                            })
                            .to_string();
                        }
                        let canonical = root_path
                            .canonicalize()
                            .map(|p| Self::strip_unc_prefix(&p))
                            .unwrap_or_else(|_| root_path.to_path_buf());
                        let canonical_str = canonical.to_string_lossy().to_string();
                        if let Err(e) = crate::workspace::config::WorkspaceConfig::set(
                            &db,
                            "project_root",
                            &canonical_str,
                        ) {
                            return serde_json::json!({ "error": e.to_string() }).to_string();
                        }
                        let detected_repo = args
                            .get("github_repo")
                            .and_then(|v| v.as_str())
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string)
                            .or_else(|| {
                                crate::workspace::config::detect_github_repo_from_git_config(
                                    &canonical,
                                )
                            });
                        if let Some(ref repo) = detected_repo {
                            let _ = crate::workspace::config::WorkspaceConfig::set(
                                &db,
                                "github_repo",
                                repo,
                            );
                        }
                        serde_json::json!({
                            "status": "workspace_updated",
                            "project_root": canonical_str,
                            "github_repo": detected_repo,
                        })
                        .to_string()
                    }
                    _ => serde_json::json!({ "error": format!("unknown_action: {action}") })
                        .to_string(),
                }
            }

            "scout_project" => {
                let action = args
                    .get("action")
                    .and_then(|v| v.as_str())
                    .unwrap_or("scan")
                    .trim();
                let tenant_id = pcb.tenant_id.as_deref().unwrap_or("default");
                let session_key_opt = Self::valid_pcb_session_key(pcb);

                let project_root = Self::get_tenant_workspace(pcb);
                let effective_root = if project_root.join(".git").exists() || !pcb.is_master {
                    project_root
                } else {
                    std::env::current_dir()
                        .ok()
                        .and_then(|d| crate::workspace::config::detect_git_repo_root(&d))
                        .unwrap_or(project_root)
                };
                let project_id = effective_root
                    .file_name()
                    .and_then(|s| s.to_str())
                    .map(|s| s.to_ascii_lowercase().replace(' ', "-"))
                    .unwrap_or_else(|| "default-project".to_string());

                let persistence = crate::agents::persistence::AgentPersistence::from_env();
                let mut ledger = persistence
                    .load_or_create_ledger(tenant_id, &project_id, &project_id)
                    .unwrap_or_else(|_| {
                        crate::agents::project_ledger::ProjectLedger::new(
                            project_id.clone(),
                            project_id.clone(),
                        )
                    });

                let _ = session_key_opt;
                match action {
                    "scan" => {
                        let report = crate::workspace::scout::ProjectScout::scan(
                            &effective_root,
                            Some(&ledger),
                        );
                        let summary_md =
                            crate::workspace::scout::ProjectScout::format_summary_markdown(&report);
                        let options_marker =
                            crate::workspace::scout::ProjectScout::encode_options_marker(&report);
                        let followups_marker =
                            crate::workspace::scout::ProjectScout::encode_followups_marker(
                                &report.followups,
                            );
                        serde_json::json!({
                            "status": "scanned",
                            "project_id": project_id,
                            "project_root": report.project_root,
                            "summary_markdown": summary_md,
                            "options_marker": options_marker,
                            "followups_marker": followups_marker,
                            "options_count": report.options.len(),
                            "options": report.options,
                            "playbook_rules_count": ledger.playbook_rules.len(),
                            "queued_night_count": ledger.backlog.iter().filter(|t| t.status == crate::agents::project_ledger::BacklogStatus::QueuedForNight).count(),
                            "night_shift_config": ledger.night_shift_config,
                        })
                        .to_string()
                    }
                    "backlog_list" => serde_json::json!({
                        "project_id": project_id,
                        "backlog": ledger.backlog,
                        "playbook_rules": ledger.playbook_rules,
                        "night_shift_config": ledger.night_shift_config,
                        "morning_briefings": ledger.morning_briefings,
                    })
                    .to_string(),
                    "backlog_add" | "queue_night" => {
                        let title = args
                            .get("title")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .trim()
                            .to_string();
                        if title.is_empty() {
                            return serde_json::json!({ "error": "missing_title" }).to_string();
                        }
                        let scope = args
                            .get("scope")
                            .and_then(|v| v.as_str())
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .unwrap_or(&title)
                            .to_string();
                        let category = args
                            .get("category")
                            .and_then(|v| v.as_str())
                            .unwrap_or("quality")
                            .to_string();
                        let priority = match args.get("priority").and_then(|v| v.as_str()) {
                            Some("critical") => {
                                crate::agents::project_ledger::BacklogPriority::Critical
                            }
                            Some("high") => crate::agents::project_ledger::BacklogPriority::High,
                            Some("low") => crate::agents::project_ledger::BacklogPriority::Low,
                            _ => crate::agents::project_ledger::BacklogPriority::Medium,
                        };
                        let status = if action == "queue_night" {
                            crate::agents::project_ledger::BacklogStatus::QueuedForNight
                        } else {
                            crate::agents::project_ledger::BacklogStatus::Proposed
                        };
                        let task = crate::agents::project_ledger::BacklogTask::new(
                            title.clone(),
                            scope,
                            category,
                            priority,
                            status,
                            crate::agents::project_ledger::BacklogSource::UserRequested,
                            action == "queue_night",
                        );
                        let id = ledger.enqueue_backlog_task(task);
                        let _ = persistence.save_ledger(tenant_id, &project_id, &ledger);
                        serde_json::json!({
                            "status": if action == "queue_night" { "queued_for_night" } else { "added" },
                            "task_id": id,
                            "project_id": project_id,
                            "title": title,
                        })
                        .to_string()
                    }
                    "configure_night_shift" => {
                        if let Some(enabled) = args.get("enabled").and_then(|v| v.as_bool()) {
                            ledger.night_shift_config.enabled = enabled;
                        }
                        if let Some(start) = args.get("start_hour_local").and_then(|v| v.as_u64()) {
                            ledger.night_shift_config.start_hour_local = (start as u8).min(23);
                        }
                        if let Some(end) = args.get("end_hour_local").and_then(|v| v.as_u64()) {
                            ledger.night_shift_config.end_hour_local = (end as u8).min(23);
                        }
                        if let Some(max) =
                            args.get("max_missions_per_night").and_then(|v| v.as_u64())
                        {
                            ledger.night_shift_config.max_missions_per_night =
                                (max as u32).clamp(1, 10);
                        }
                        if let Some(auto) = args.get("auto_discover").and_then(|v| v.as_bool()) {
                            ledger.night_shift_config.auto_discover = auto;
                        }
                        let _ = persistence.save_ledger(tenant_id, &project_id, &ledger);
                        serde_json::json!({
                            "status": "night_shift_configured",
                            "project_id": project_id,
                            "night_shift_config": ledger.night_shift_config,
                        })
                        .to_string()
                    }
                    "add_playbook_rule" => {
                        let rule = args
                            .get("rule")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .trim();
                        if rule.is_empty() {
                            return serde_json::json!({ "error": "missing_rule" }).to_string();
                        }
                        let category = args
                            .get("category")
                            .and_then(|v| v.as_str())
                            .unwrap_or("convention");
                        let added = ledger.upsert_playbook_rule(category, rule, "user");
                        if added {
                            let _ = persistence.save_ledger(tenant_id, &project_id, &ledger);
                        }
                        serde_json::json!({
                            "status": if added { "rule_added" } else { "rule_already_exists" },
                            "project_id": project_id,
                            "total_rules": ledger.playbook_rules.len(),
                        })
                        .to_string()
                    }
                    _ => serde_json::json!({ "error": format!("unknown_action: {action}") })
                        .to_string(),
                }
            }

            "manage_git_pr" => {
                let action = args
                    .get("action")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim();
                let tenant_id = pcb.tenant_id.as_deref().unwrap_or("default");
                let Some(session_key) = Self::valid_pcb_session_key(pcb).map(str::to_string) else {
                    return serde_json::json!({
                        "error": "missing_session_key",
                        "message": "No hay clave de sesión válida para abrir el enclave del tenant."
                    })
                    .to_string();
                };
                let is_master = pcb.is_master;
                let settings = match crate::enclave::TenantDB::with_async(
                    tenant_id.to_string(),
                    session_key,
                    move |db| {
                        crate::workspace::config::WorkspaceConfig::load_all_for_tenant(
                            db, is_master,
                        )
                    },
                )
                .await
                {
                    Ok(s) => s,
                    Err(e) => {
                        return serde_json::json!({
                            "error": "workspace_config_load_failed",
                            "detail": e.to_string(),
                        })
                        .to_string();
                    }
                };
                let project_root = if !pcb.is_master {
                    let isolated = Self::get_tenant_workspace(pcb);
                    if !isolated.is_dir() {
                        return serde_json::json!({
                            "error": "project_root_not_configured",
                            "message": "El workspace del tenant no existe todavía."
                        })
                        .to_string();
                    }
                    isolated.to_string_lossy().to_string()
                } else {
                    match settings.project_root.as_deref().map(str::trim) {
                        Some(r) if !r.is_empty() && std::path::Path::new(r).is_dir() => {
                            r.to_string()
                        }
                        _ => {
                            return serde_json::json!({
                                "error": "project_root_not_configured",
                                "message": "Configurá project_root en Ajustes -> Sistema -> Workspace y GitHub."
                            })
                            .to_string();
                        }
                    }
                };

                let local_git_out = |git_args: Vec<String>| {
                    let root = project_root.clone();
                    async move {
                        let out = tokio::process::Command::new("git")
                            .args(&git_args)
                            .current_dir(&root)
                            .output()
                            .await?;
                        if !out.status.success() {
                            let err = String::from_utf8_lossy(&out.stderr);
                            anyhow::bail!("git failed: {}", err.trim());
                        }
                        Ok::<String, anyhow::Error>(
                            String::from_utf8_lossy(&out.stdout).to_string(),
                        )
                    }
                };

                let needs_github_api = action == "pr_checks";
                if needs_github_api {
                    let bridge = match crate::git::bridge::GitHubBridge::new(&settings) {
                        Ok(b) => b,
                        Err(e) => {
                            return serde_json::json!({
                                "error": "github_not_configured",
                                "message": "Configurá github_token y github_repo en Ajustes -> Sistema -> Workspace y GitHub.",
                                "detail": e.to_string(),
                            })
                            .to_string();
                        }
                    };
                    let pr_number = match args.get("pr_number").and_then(|v| v.as_u64()) {
                        Some(n) => n,
                        None => {
                            return serde_json::json!({ "error": "missing_pr_number" }).to_string();
                        }
                    };
                    return match bridge.get_pr_checks(pr_number).await {
                        Ok(checks) => serde_json::json!({
                            "pr_number": pr_number,
                            "checks": checks,
                        })
                        .to_string(),
                        Err(e) => serde_json::json!({ "error": e.to_string() }).to_string(),
                    };
                }

                match action {
                    "push" => {
                        let branch = match args.get("branch_name").and_then(|v| v.as_str()) {
                            Some(b) if !b.trim().is_empty() => b.trim().to_string(),
                            _ => local_git_out(vec![
                                "rev-parse".into(),
                                "--abbrev-ref".into(),
                                "HEAD".into(),
                            ])
                            .await
                            .unwrap_or_default()
                            .trim()
                            .to_string(),
                        };
                        if crate::git::bridge::GitHubBridge::is_protected_branch(&branch) {
                            return serde_json::json!({
                                "error": "protected_branch",
                                "message": "No se puede pushear directo a main/master. Creá una rama primero."
                            })
                            .to_string();
                        }
                        if let Ok(bridge) = crate::git::bridge::GitHubBridge::new(&settings) {
                            return match bridge.push(&branch).await {
                                Ok(()) => serde_json::json!({
                                    "status": "pushed",
                                    "mode": "github_token",
                                    "branch": branch,
                                    "repo": format!("{}/{}", bridge.repo_owner, bridge.repo_name),
                                })
                                .to_string(),
                                Err(e) => serde_json::json!({ "error": e.to_string() }).to_string(),
                            };
                        }
                        match crate::git::bridge::GitHubBridge::push_local_origin(
                            std::path::Path::new(&project_root),
                            &branch,
                        )
                        .await
                        {
                            Ok(()) => serde_json::json!({
                                "status": "pushed",
                                "mode": "local_origin",
                                "branch": branch,
                            })
                            .to_string(),
                            Err(e) => serde_json::json!({ "error": e.to_string() }).to_string(),
                        }
                    }
                    "create_pr" => {
                        let title = args
                            .get("title")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .trim();
                        let body = args
                            .get("body")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .trim();
                        let base = args
                            .get("base_branch")
                            .and_then(|v| v.as_str())
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .unwrap_or("main");
                        let head = match args.get("branch_name").and_then(|v| v.as_str()) {
                            Some(b) if !b.trim().is_empty() => b.trim().to_string(),
                            _ => local_git_out(vec![
                                "rev-parse".into(),
                                "--abbrev-ref".into(),
                                "HEAD".into(),
                            ])
                            .await
                            .unwrap_or_default()
                            .trim()
                            .to_string(),
                        };
                        if title.is_empty() {
                            return serde_json::json!({ "error": "missing_title" }).to_string();
                        }
                        if crate::git::bridge::GitHubBridge::is_protected_branch(&head) {
                            return serde_json::json!({
                                "error": "protected_branch",
                                "message": "No se puede abrir un PR desde main/master. Creá una rama primero."
                            })
                            .to_string();
                        }
                        if let Ok(bridge) = crate::git::bridge::GitHubBridge::new(&settings) {
                            return match bridge.create_pr(title, body, &head, base).await {
                                Ok(pr) => serde_json::json!({
                                    "status": "pr_created",
                                    "mode": "github_token",
                                    "pr_number": pr.number,
                                    "pr_url": pr.url,
                                    "title": pr.title,
                                    "head": pr.head,
                                    "base": pr.base,
                                })
                                .to_string(),
                                Err(e) => serde_json::json!({ "error": e.to_string() }).to_string(),
                            };
                        }
                        match crate::git::bridge::GitHubBridge::create_pr_via_gh(
                            std::path::Path::new(&project_root),
                            title,
                            body,
                            &head,
                            base,
                        )
                        .await
                        {
                            Ok(url) => serde_json::json!({
                                "status": "pr_created",
                                "mode": "gh_cli",
                                "pr_url": url,
                                "title": title,
                                "head": head,
                                "base": base,
                            })
                            .to_string(),
                            Err(gh_err) => {
                                let repo_slug = settings
                                    .github_repo
                                    .clone()
                                    .and_then(|r| parse_github_repo_slug(&r));
                                let remote_slug = if repo_slug.is_none() {
                                    local_git_out(vec![
                                        "remote".into(),
                                        "get-url".into(),
                                        "origin".into(),
                                    ])
                                    .await
                                    .ok()
                                    .and_then(|u| parse_github_repo_slug(u.trim()))
                                } else {
                                    repo_slug
                                };
                                if let Some((owner, repo)) = remote_slug {
                                    let compare_url = format!(
                                        "https://github.com/{owner}/{repo}/compare/{base}...{head}?expand=1"
                                    );
                                    serde_json::json!({
                                        "status": "pr_link_ready",
                                        "branch": head,
                                        "base": base,
                                        "compare_url": compare_url,
                                        "detail": gh_err.to_string(),
                                    })
                                    .to_string()
                                } else {
                                    serde_json::json!({
                                        "error": "pr_create_failed",
                                        "detail": gh_err.to_string(),
                                    })
                                    .to_string()
                                }
                            }
                        }
                    }
                    "status" => {
                        let branch = local_git_out(vec![
                            "rev-parse".into(),
                            "--abbrev-ref".into(),
                            "HEAD".into(),
                        ])
                        .await
                        .unwrap_or_default();
                        match local_git_out(vec!["status".into(), "--short".into()]).await {
                            Ok(st) => serde_json::json!({
                                "branch": branch.trim(),
                                "project_root": project_root,
                                "status": st.trim(),
                            })
                            .to_string(),
                            Err(e) => serde_json::json!({ "error": e.to_string() }).to_string(),
                        }
                    }
                    "diff_stat" => {
                        let unstaged = local_git_out(vec!["diff".into(), "--stat".into()])
                            .await
                            .unwrap_or_default();
                        let cached =
                            local_git_out(vec!["diff".into(), "--cached".into(), "--stat".into()])
                                .await
                                .unwrap_or_default();
                        serde_json::json!({
                            "project_root": project_root,
                            "diff_stat": unstaged.trim(),
                            "diff_cached_stat": cached.trim(),
                        })
                        .to_string()
                    }
                    "create_branch" => {
                        let branch_name = match args.get("branch_name").and_then(|v| v.as_str()) {
                            Some(b) if !b.trim().is_empty() => b.trim().to_string(),
                            _ => {
                                return serde_json::json!({ "error": "missing_branch_name" })
                                    .to_string()
                            }
                        };
                        if crate::git::bridge::GitHubBridge::is_protected_branch(&branch_name) {
                            return serde_json::json!({
                                "error": "protected_branch",
                                "message": "No se puede crear ni pisar main/master."
                            })
                            .to_string();
                        }
                        let base = args
                            .get("base_branch")
                            .and_then(|v| v.as_str())
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .unwrap_or("main");
                        let _ =
                            local_git_out(vec!["fetch".into(), "origin".into(), base.into()]).await;
                        let origin_ref = format!("origin/{base}");
                        let res = if local_git_out(vec![
                            "checkout".into(),
                            "-b".into(),
                            branch_name.clone(),
                            origin_ref,
                        ])
                        .await
                        .is_ok()
                        {
                            Ok(())
                        } else {
                            let _ = local_git_out(vec!["checkout".into(), base.into()]).await;
                            local_git_out(vec!["checkout".into(), "-b".into(), branch_name.clone()])
                                .await
                                .map(|_| ())
                        };
                        match res {
                            Ok(()) => serde_json::json!({
                                "status": "branch_created",
                                "branch": branch_name,
                                "base": base,
                            })
                            .to_string(),
                            Err(e) => serde_json::json!({ "error": e.to_string() }).to_string(),
                        }
                    }
                    "commit" => {
                        let message = args
                            .get("message")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .trim();
                        if message.is_empty() {
                            return serde_json::json!({ "error": "missing_commit_message" })
                                .to_string();
                        }
                        let files: Vec<String> = args
                            .get("files")
                            .and_then(|v| v.as_array())
                            .map(|arr| {
                                arr.iter()
                                    .filter_map(|v| v.as_str().map(|s| s.trim().to_string()))
                                    .filter(|s| !s.is_empty())
                                    .collect()
                            })
                            .unwrap_or_default();
                        let file_refs: Vec<&str> = files.iter().map(String::as_str).collect();
                        match crate::git::bridge::GitHubBridge::commit_local(
                            std::path::Path::new(&project_root),
                            &file_refs,
                            message,
                        )
                        .await
                        {
                            Ok(sha) => {
                                let branch = local_git_out(vec![
                                    "rev-parse".into(),
                                    "--abbrev-ref".into(),
                                    "HEAD".into(),
                                ])
                                .await
                                .unwrap_or_default();
                                serde_json::json!({
                                    "status": "committed",
                                    "branch": branch.trim(),
                                    "commit_sha": sha,
                                })
                                .to_string()
                            }
                            Err(e) => serde_json::json!({ "error": e.to_string() }).to_string(),
                        }
                    }
                    _ => serde_json::json!({ "error": format!("unknown_action: {action}") })
                        .to_string(),
                }
            }

            // CORE-375: Herramientas personales instantáneas del Chat Agent
            _ => format!("{{\"error\":\"Unknown tool: {}\"}}", name),
        }
    }
}

/// CORE-436: Extrae `(owner, repo)` de URLs `https://github.com/owner/repo[.git][/...]`
/// o slugs `owner/repo` sin permitir traversal ni hosts externos.
pub(crate) fn parse_github_repo_slug(raw: &str) -> Option<(String, String)> {
    let trimmed = raw.trim().trim_end_matches('/');
    let rest = if let Some(after) = trimmed
        .strip_prefix("https://github.com/")
        .or_else(|| trimmed.strip_prefix("http://github.com/"))
        .or_else(|| trimmed.strip_prefix("github.com/"))
    {
        after
    } else if !trimmed.contains("://") && trimmed.contains('/') {
        trimmed
    } else {
        return None;
    };

    let mut parts = rest.split('/').filter(|p| !p.is_empty());
    let owner = parts.next()?.trim();
    let repo_raw = parts.next()?.trim();
    let repo = repo_raw.strip_suffix(".git").unwrap_or(repo_raw);

    let valid = |s: &str| {
        !s.is_empty()
            && s != "."
            && s != ".."
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
    };
    if valid(owner) && valid(repo) {
        Some((owner.to_string(), repo.to_string()))
    } else {
        None
    }
}

#[cfg(test)]
mod github_inspect_tests {
    use super::parse_github_repo_slug;

    #[test]
    fn parses_github_urls_and_slugs() {
        assert_eq!(
            parse_github_repo_slug("https://github.com/Gustavo324234/Aegis-Core"),
            Some(("Gustavo324234".into(), "Aegis-Core".into()))
        );
        assert_eq!(
            parse_github_repo_slug("https://github.com/owner/repo.git/"),
            Some(("owner".into(), "repo".into()))
        );
        assert_eq!(
            parse_github_repo_slug("owner/repo-1"),
            Some(("owner".into(), "repo-1".into()))
        );
        assert_eq!(parse_github_repo_slug("https://gitlab.com/a/b"), None);
        assert_eq!(parse_github_repo_slug("../etc/passwd"), None);
    }
}
