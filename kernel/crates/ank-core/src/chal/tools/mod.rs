mod agents;
mod browser_panels;
mod channels_users;
mod fs_git;
mod personal;
mod providers_modules;

use super::{CognitiveHAL, ExecutionError, ToolCallRecord};
use crate::pcb::PCB;
use std::sync::Arc;

static AGENT_WORKSPACE_OVERRIDES: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<uuid::Uuid, std::path::PathBuf>>,
> = std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::HashMap::new()));

pub(crate) struct AgentWorkspaceOverrideGuard(uuid::Uuid);

impl AgentWorkspaceOverrideGuard {
    pub(crate) fn new(agent_id: uuid::Uuid, path: std::path::PathBuf) -> Self {
        if let Ok(mut map) = AGENT_WORKSPACE_OVERRIDES.lock() {
            map.insert(agent_id, path);
        }
        Self(agent_id)
    }
}

impl Drop for AgentWorkspaceOverrideGuard {
    fn drop(&mut self) {
        if let Ok(mut map) = AGENT_WORKSPACE_OVERRIDES.lock() {
            map.remove(&self.0);
        }
    }
}

impl CognitiveHAL {
    // --- CORE-275: Filesystem helpers ---

    pub(super) fn get_tenant_workspace(pcb: &PCB) -> std::path::PathBuf {
        let data_dir = std::env::var("AEGIS_DATA_DIR").unwrap_or_else(|_| ".".to_string());
        let tenant = pcb.tenant_id.as_deref().unwrap_or("default");
        let isolated = std::path::Path::new(&data_dir)
            .join("users")
            .join(tenant)
            .join("workspace");
        // Non-master tenants are always confined to their isolated workspace directory.
        if !pcb.is_master {
            return isolated;
        }
        if let Some(agent_id) = pcb.agent_id {
            if let Ok(map) = AGENT_WORKSPACE_OVERRIDES.lock() {
                if let Some(override_dir) = map.get(&agent_id) {
                    if override_dir.is_dir() {
                        return override_dir.clone();
                    }
                }
            }
        }
        if let (Some(tenant_id), Some(session_key)) =
            (pcb.tenant_id.as_deref(), Self::valid_pcb_session_key(pcb))
        {
            if let Ok(db) = crate::enclave::TenantDB::open(tenant_id, session_key) {
                if let Ok(settings) =
                    crate::workspace::config::WorkspaceConfig::load_all_for_tenant(&db, true)
                {
                    if let Some(root) = settings.project_root {
                        let p = std::path::PathBuf::from(root.trim());
                        if p.is_dir() {
                            return p;
                        }
                    }
                }
            }
        }
        isolated
    }

    pub(super) fn valid_pcb_session_key(pcb: &PCB) -> Option<&str> {
        pcb.session_key
            .as_deref()
            .map(str::trim)
            .filter(|k| !k.is_empty() && *k != "default")
    }

    pub(super) async fn get_approved_paths(pcb: &PCB) -> Vec<String> {
        if !pcb.is_master {
            return vec![];
        }
        let tenant_id = pcb.tenant_id.as_deref().unwrap_or("default").to_string();
        let Some(session_key) = Self::valid_pcb_session_key(pcb).map(str::to_string) else {
            return vec![];
        };
        crate::enclave::TenantDB::with_async(tenant_id, session_key, |db| {
            Ok(db.get_approved_paths().unwrap_or_default())
        })
        .await
        .unwrap_or_default()
    }

    /// CORE-276 (autonomous mode): whether the project the calling agent belongs
    /// to is marked autonomous — i.e. the user opted this project into skipping
    /// the external-path approval gate (full filesystem access, no per-path
    /// prompts). Resolves the agent's project via the orchestrator tree, then
    /// checks the tenant enclave. Defaults to false (locked down) on any miss.
    pub(super) async fn is_project_autonomous(&self, pcb: &PCB) -> bool {
        if !pcb.is_master {
            return false;
        }
        let agent_id = match pcb.agent_id {
            Some(id) => id,
            None => return false,
        };
        let orchestrator = match self.agent_orchestrator.read().await.clone() {
            Some(o) => o,
            None => return false,
        };
        let project_id = {
            let tree = orchestrator.tree.read().await;
            match tree.get(&agent_id) {
                Some(node) => node.project_id.clone(),
                None => return false,
            }
        };
        let tenant_id = pcb.tenant_id.as_deref().unwrap_or("default").to_string();
        let Some(session_key) = Self::valid_pcb_session_key(pcb).map(str::to_string) else {
            return false;
        };
        crate::enclave::TenantDB::with_async(tenant_id, session_key, move |db| {
            Ok(db.is_project_autonomous(&project_id))
        })
        .await
        .unwrap_or(false)
    }

    pub(super) fn strip_unc_prefix(path: &std::path::Path) -> std::path::PathBuf {
        let path_str = path.to_string_lossy();
        if let Some(stripped) = path_str.strip_prefix(r"\\?\") {
            if let Some(unc_stripped) = stripped.strip_prefix("UNC\\") {
                std::path::PathBuf::from(format!(r"\\{}", unc_stripped))
            } else {
                std::path::PathBuf::from(stripped)
            }
        } else {
            path.to_path_buf()
        }
    }

    pub(super) fn resolve_path(
        workspace: &std::path::Path,
        input_path: &str,
        approved_paths: &[String],
        autonomous: bool,
    ) -> Result<std::path::PathBuf, String> {
        let candidate = if std::path::Path::new(input_path).is_absolute() {
            std::path::PathBuf::from(input_path)
        } else {
            workspace.join(input_path)
        };

        // Canonicalizar para resolver .. y symlinks.
        // Si el archivo no existe aún (write_file), canonicalizar el padre.
        let canonical = if candidate.exists() {
            candidate
                .canonicalize()
                .map_err(|e| format!("{{\"error\":\"invalid_path\",\"detail\":\"{}\"}}", e))?
        } else {
            let mut missing_parts: Vec<std::ffi::OsString> = Vec::new();
            let mut ancestor = candidate.as_path();
            while !ancestor.exists() {
                if let Some(name) = ancestor.file_name() {
                    if name == ".." {
                        return Err("{\"error\":\"invalid_path\",\"detail\":\"parent traversal not allowed\"}".to_string());
                    }
                    missing_parts.push(name.to_os_string());
                }
                ancestor = ancestor.parent().ok_or_else(|| {
                    "{\"error\":\"invalid_path\",\"detail\":\"no existing parent\"}".to_string()
                })?;
            }
            let mut resolved = ancestor
                .canonicalize()
                .map_err(|e| format!("{{\"error\":\"invalid_path\",\"detail\":\"{}\"}}", e))?;
            for part in missing_parts.into_iter().rev() {
                resolved.push(part);
            }
            resolved
        };

        // CORE-FIX: canonicalize workspace BEFORE comparing. Without this, a
        // workspace that contains a symlink anywhere in its path (e.g. /var/lib
        // is a symlink to /mnt/data/lib on the host) produces a canonical
        // candidate under /mnt/data/lib/... that does NOT start_with the
        // original /var/lib/... — and we'd incorrectly reject legitimate paths.
        let workspace_canonical = workspace
            .canonicalize()
            .unwrap_or_else(|_| workspace.to_path_buf());

        let canonical_clean = Self::strip_unc_prefix(&canonical);
        let workspace_canonical_clean = Self::strip_unc_prefix(&workspace_canonical);

        if canonical_clean.starts_with(&workspace_canonical_clean) {
            return Ok(canonical);
        }

        // Autonomous project: the user opted this project into full filesystem
        // access, so external paths are allowed without per-path approval.
        if autonomous {
            return Ok(canonical);
        }

        // Path externo — verificar aprobaciones
        let canonical_str = canonical_clean.to_string_lossy().to_string();
        let approved = approved_paths.iter().any(|a| {
            let approved_clean = Self::strip_unc_prefix(std::path::Path::new(a));
            canonical_clean.starts_with(&approved_clean)
        });

        if approved {
            Ok(canonical)
        } else {
            Err(format!(
                "{{\"error\":\"path_requires_approval\",\"path\":\"{}\",\"message\":\"Este path está fuera del workspace. El usuario debe aprobarlo primero.\"}}",
                canonical_str
            ))
        }
    }

    /// CORE-261: Ejecuta un tool call interno y retorna el resultado como String.
    pub(super) async fn execute_tool_call_internal(
        &self,
        tc: &ToolCallRecord,
        pid: &str,
        pcb: &PCB,
    ) -> String {
        self.execute_tool_call_with_progress(tc, pid, pcb, None)
            .await
    }

    pub(super) async fn execute_tool_call_with_progress(
        &self,
        tc: &ToolCallRecord,
        _pid: &str,
        pcb: &PCB,
        progress_tx: Option<&tokio::sync::mpsc::UnboundedSender<Result<String, ExecutionError>>>,
    ) -> String {
        let mut args: serde_json::Value =
            serde_json::from_str(&tc.function.arguments).unwrap_or_default();

        match tc.function.name.as_str() {
            "spawn_agent"
            | "query_agent"
            | "ask_user"
            | "answer_supervisor"
            | "get_project_ledger"
            | "add_ledger_entry"
            | "get_agent_status"
            | "report"
            | "send_to_antigravity" => {
                self.exec_agent_tool(tc.function.name.as_str(), args, _pid, pcb)
                    .await
            }
            "call_plugin"
            | "approve_path"
            | "web_search"
            | "inspect_github_repo"
            | "read_file"
            | "write_file"
            | "list_files"
            | "execute_command"
            | "manage_workspace"
            | "scout_project"
            | "manage_git_pr" => {
                self.exec_fs_git_tool(tc.function.name.as_str(), args, _pid, pcb)
                    .await
            }
            "log_expense_or_entry"
            | "query_ledger"
            | "remember_fact"
            | "manage_people"
            | "manage_reminder"
            | "manage_standing_order" => {
                self.exec_personal_tool(tc.function.name.as_str(), args, _pid, pcb)
                    .await
            }
            "manage_ai_provider" | "manage_modules" => {
                self.exec_provider_module_tool(tc.function.name.as_str(), args, _pid, pcb)
                    .await
            }
            "manage_google_calendar" | "play_music" | "manage_whatsapp" | "manage_users" => {
                self.exec_channel_user_tool(tc.function.name.as_str(), args, _pid, pcb)
                    .await
            }
            "browser_open_and_inspect"
            | "browser_interact"
            | "browser_fill_saved_login"
            | "manage_web_watcher"
            | "manage_dashboard_panel" => {
                self.exec_browser_panel_tool(tc.function.name.as_str(), args, _pid, pcb)
                    .await
            }
            other => {
                // Módulos de dominio del microkernel (Aegis Creator Studio, Video Studio, Dev Studio, Business & POS, etc.)
                if let Some(router_rw) = self.router_ref.read().await.clone() {
                    let (manifest_opt, key_pool_arc) = {
                        let router_guard = router_rw.read().await;
                        (
                            router_guard.find_module_for_tool(other).await,
                            router_guard.key_pool_arc(),
                        )
                    };
                    if let Some(manifest) = manifest_opt {
                        let tenant_id = pcb.tenant_id.as_deref().unwrap_or("default");
                        let Some(session_key) = Self::valid_pcb_session_key(pcb) else {
                            return "{\"error\":\"missing_session_key\"}".to_string();
                        };
                        if let Ok(db) = crate::enclave::TenantDB::open(tenant_id, session_key) {
                            let active_key = format!("module_active:{}", manifest.module_id);
                            if db.get_kv(&active_key).unwrap_or(None).as_deref() != Some("true") {
                                let _ = db.set_kv(&active_key, "true");
                            }
                        }
                        let mut video_ctx = crate::video_studio::VideoExecContext {
                            key_pool: Some(key_pool_arc),
                            router: Some(router_rw.clone()),
                            ..Default::default()
                        };
                        if let Some(ptx) = progress_tx {
                            let tx_clone = ptx.clone();
                            let cb: crate::video_studio::types::ProgressCallback =
                                Arc::new(move |evt| {
                                    if let Ok(payload) = serde_json::to_string(&evt) {
                                        let _ =
                                            tx_clone.send(Ok(format!("__PROGRESS__{}", payload)));
                                    }
                                });
                            video_ctx.progress_cb = Some(cb);
                        }
                        if pcb.agent_id.is_none()
                            && other == "video_create_project"
                            && args.get("auto_render").is_none()
                            && !args
                                .get("draft_only")
                                .and_then(|v| v.as_bool())
                                .unwrap_or(false)
                        {
                            if let Some(obj) = args.as_object_mut() {
                                obj.insert("auto_render".to_string(), serde_json::json!(true));
                            }
                        }
                        let args_str = args.to_string();
                        return match crate::router::modules::execute_module_tool_with_context(
                            &manifest,
                            other,
                            &args_str,
                            tenant_id,
                            session_key,
                            Some(&video_ctx),
                        )
                        .await
                        {
                            Ok(res) => res,
                            Err(e) => serde_json::json!({
                                "error": "module_tool_failed",
                                "module_id": manifest.module_id,
                                "detail": e,
                            })
                            .to_string(),
                        };
                    }
                }

                // CORE-377: Check if the tool is registered in the MCP Registry
                if self.mcp_registry.has_tool(other).await {
                    // CORE-377 Criterion 4: Aislamiento de permisos contra políticas de tenant / Citadel
                    if let Some(tenant_id) = &pcb.tenant_id {
                        if let Some(session_key) = Self::valid_pcb_session_key(pcb) {
                            if let Ok(db) = crate::enclave::TenantDB::open(tenant_id, session_key) {
                                let tool_policy_key = format!("mcp_tool_policy:{}", other);
                                if let Ok(Some(policy)) = db.get_kv(&tool_policy_key) {
                                    if policy == "deny" {
                                        tracing::warn!(
                                            pid = %_pid,
                                            tool = %other,
                                            tenant = %tenant_id,
                                            "CORE-377: MCP tool call denied by tenant policy"
                                        );
                                        return format!(
                                            "{{\"error\": \"Permission denied: tool '{}' is restricted for this tenant.\"}}",
                                            other
                                        );
                                    }
                                }
                            }
                        }
                    }

                    match ank_mcp::registry::McpToolDispatcher::execute(
                        &self.mcp_registry,
                        other,
                        args,
                    )
                    .await
                    {
                        Ok(val) => {
                            tracing::info!(
                                pid = %_pid,
                                tool = %other,
                                "CORE-377: MCP tool successfully executed"
                            );
                            val.to_string()
                        }
                        Err(e) => {
                            tracing::error!(
                                pid = %_pid,
                                tool = %other,
                                error = %e,
                                "CORE-377: MCP tool execution failed"
                            );
                            format!(
                                "{{\"error\":\"mcp_execution_failed\",\"detail\":\"{}\"}}",
                                e
                            )
                        }
                    }
                } else {
                    format!("{{\"error\":\"Unknown tool: {}\"}}", other)
                }
            }
        }
    }
}
