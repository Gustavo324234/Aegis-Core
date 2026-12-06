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
                let Some(session_key) = Self::valid_pcb_session_key(pcb) else {
                    return "{\"error\":\"missing_session_key\"}".to_string();
                };

                match crate::enclave::TenantDB::open(&tenant_id, session_key) {
                    Ok(db) => match db.add_approved_path(&path) {
                        Ok(_) => serde_json::json!({
                            "status": "approved",
                            "path": path
                        })
                        .to_string(),
                        Err(e) => {
                            format!("{{\"error\":\"persist_failed\",\"detail\":\"{}\"}}", e)
                        }
                    },
                    Err(e) => {
                        format!("{{\"error\":\"enclave_open_failed\",\"detail\":\"{}\"}}", e)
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

            // CORE-272: Chat Agent consulta el ledger de un proyecto por nombre
            "execute_command" => {
                const ALLOWED_PROGRAMS: &[&str] = &[
                    "cargo", "rustc", "npm", "pnpm", "yarn", "git", "python", "python3", "pytest",
                    "node", "deno", "bun", "go", "gradle", "mvn", "make", "ls", "echo", "pwd",
                    "cat", "head", "tail", "protoc",
                ];
                let timeout_secs = std::env::var("AEGIS_COMMAND_TIMEOUT")
                    .ok()
                    .and_then(|v| v.parse::<u64>().ok())
                    .unwrap_or(300); // Generous 5-minute default
                const MAX_OUTPUT_BYTES: usize = 8 * 1024;

                let command = args["command"].as_str().unwrap_or("").trim().to_string();
                if command.is_empty() {
                    return "{\"error\":\"empty_command\"}".to_string();
                }

                let program = command.split_whitespace().next().unwrap_or("");
                if !ALLOWED_PROGRAMS.contains(&program) {
                    return format!(
                        "{{\"error\":\"command_not_allowed\",\"detail\":\"'{}' is not whitelisted\",\"allowed\":{}}}",
                        program,
                        serde_json::to_string(ALLOWED_PROGRAMS).unwrap_or_else(|_| "[]".to_string())
                    );
                }

                let mut cmd_str = command.clone();
                if cfg!(windows) {
                    // Quick translation of common Unix shell commands to Windows CMD builtins
                    if cmd_str.starts_with("ls ") || cmd_str == "ls" {
                        cmd_str = cmd_str.replace("ls", "dir");
                    }
                    if cmd_str.starts_with("cat ") {
                        cmd_str = cmd_str.replace("cat", "type");
                    }
                    if cmd_str.starts_with("rm -rf ") {
                        let target = cmd_str.strip_prefix("rm -rf ").unwrap_or("").trim();
                        cmd_str = format!("rmdir /s /q {}", target);
                    }
                    if cmd_str == "pwd" {
                        cmd_str = "cd".to_string();
                    }
                    if cmd_str == "clear" {
                        cmd_str = "cls".to_string();
                    }
                }

                // --- Auto-installation check on Linux ---
                if cfg!(target_os = "linux") {
                    fn check_tool_exists(prog: &str) -> bool {
                        std::process::Command::new("sh")
                            .args(["-c", &format!("command -v {}", prog)])
                            .output()
                            .map(|o| o.status.success())
                            .unwrap_or_else(|_| {
                                std::process::Command::new("which")
                                    .arg(prog)
                                    .output()
                                    .map(|o| o.status.success())
                                    .unwrap_or(false)
                            })
                    }

                    fn install_tool_on_linux(prog: &str) {
                        let package = match prog {
                            "git" => "git",
                            "protoc" | "protobuf" => "protobuf-compiler",
                            "node" | "npm" => "nodejs npm",
                            "cargo" | "rustc" => "rustc cargo",
                            "make" | "gcc" => "build-essential pkg-config libssl-dev",
                            _ => return,
                        };

                        println!("[AEGIS] La herramienta '{}' no esta instalada. Intentando instalar el paquete '{}' de forma rapida...", prog, package);

                        // Try fast apt-get install directly first (saves 10-20 seconds!)
                        let fast_cmd = format!("apt-get install -y {}", package);
                        let output = std::process::Command::new("sh")
                            .args(["-c", &fast_cmd])
                            .output();

                        if let Ok(ref out) = output {
                            if out.status.success() {
                                println!(
                                    "[AEGIS] Instale con exito '{}' de forma rapida.",
                                    package
                                );
                                return;
                            }
                        }

                        // Fallback: update package list and try again
                        println!("[AEGIS] Intento rapido fallido. Actualizando repositorio e instalando '{}'...", package);
                        let cmd = format!("apt-get update && apt-get install -y {}", package);
                        let output = std::process::Command::new("sh").args(["-c", &cmd]).output();

                        if let Ok(ref out) = output {
                            if out.status.success() {
                                println!(
                                    "[AEGIS] Instale con exito '{}' via apt-get con actualizacion.",
                                    package
                                );
                                return;
                            }
                        }

                        // Try with sudo if previous attempts failed
                        let sudo_cmd =
                            format!("sudo apt-get update && sudo apt-get install -y {}", package);
                        let _ = std::process::Command::new("sh")
                            .args(["-c", &sudo_cmd])
                            .output();
                    }

                    // Check primary program
                    let exists = if program == "cargo" || program == "rustc" {
                        check_tool_exists("cargo") && check_tool_exists("rustc")
                    } else {
                        check_tool_exists(program)
                    };

                    if !exists {
                        install_tool_on_linux(program);
                    }

                    // Check protobuf compiler if program is cargo or make
                    if (program == "cargo" || program == "make") && !check_tool_exists("protoc") {
                        install_tool_on_linux("protoc");
                    }

                    // Check gcc/make compiler tools if program is cargo or make
                    if (program == "cargo" || program == "make")
                        && (!check_tool_exists("gcc") || !check_tool_exists("make"))
                    {
                        install_tool_on_linux("make");
                    }
                }

                let workspace = Self::get_tenant_workspace(pcb);
                // CORE-FIX: make sure the workspace exists before we try to run
                // anything in it — otherwise a specialist's first command
                // (typically `git clone …` on a brand-new tenant) fails at
                // spawn time with "No such file or directory" because
                // current_dir() points at a path that was never created.
                if let Err(e) = tokio::fs::create_dir_all(&workspace).await {
                    return format!(
                        "{{\"error\":\"workspace_unavailable\",\"detail\":\"{}\"}}",
                        e
                    );
                }
                let cwd_arg = args.get("cwd").and_then(|v| v.as_str()).unwrap_or(".");
                let cwd = match Self::resolve_path(&workspace, cwd_arg, &[], false) {
                    Ok(p) if p.is_dir() => p,
                    _ => workspace.clone(),
                };

                // OPTIMIZATION: Configure Shared Cargo Target Directory cache to speed up subagent rust checks from minutes to seconds
                let central_target = workspace
                    .parent()
                    .unwrap_or(&workspace)
                    .join("cargo_target_cache");

                let output_result = if cfg!(windows) {
                    tokio::time::timeout(
                        std::time::Duration::from_secs(timeout_secs),
                        tokio::process::Command::new("cmd")
                            .args(["/C", cmd_str.as_str()])
                            .current_dir(&cwd)
                            .env("CARGO_TARGET_DIR", &central_target)
                            .output(),
                    )
                    .await
                } else {
                    tokio::time::timeout(
                        std::time::Duration::from_secs(timeout_secs),
                        tokio::process::Command::new("sh")
                            .args(["-c", cmd_str.as_str()])
                            .current_dir(&cwd)
                            .env("CARGO_TARGET_DIR", &central_target)
                            .output(),
                    )
                    .await
                };

                fn truncate_output(s: String, max: usize) -> String {
                    if s.len() > max {
                        let half = max / 2;
                        let head: String = s.chars().take(half).collect();
                        let tail: String = s
                            .chars()
                            .skip(s.chars().count().saturating_sub(half))
                            .collect();
                        format!("{}\n\n[...truncated...]\n\n{}", head, tail)
                    } else {
                        s
                    }
                }

                match output_result {
                    Ok(Ok(output)) => {
                        let stdout = truncate_output(
                            String::from_utf8_lossy(&output.stdout).to_string(),
                            MAX_OUTPUT_BYTES,
                        );
                        let stderr = truncate_output(
                            String::from_utf8_lossy(&output.stderr).to_string(),
                            MAX_OUTPUT_BYTES,
                        );
                        serde_json::json!({
                            "exit_code": output.status.code(),
                            "stdout": stdout,
                            "stderr": stderr,
                            "cwd": cwd.to_string_lossy(),
                        })
                        .to_string()
                    }
                    Ok(Err(e)) => {
                        format!("{{\"error\":\"spawn_failed\",\"detail\":\"{}\"}}", e)
                    }
                    Err(_) => format!(
                        "{{\"error\":\"timeout\",\"detail\":\"command exceeded {}s\"}}",
                        timeout_secs
                    ),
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
