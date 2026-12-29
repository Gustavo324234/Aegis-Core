use super::super::CognitiveHAL;
use crate::pcb::PCB;

impl CognitiveHAL {
    pub(super) async fn exec_agent_tool(
        &self,
        name: &str,
        args: serde_json::Value,
        _pid: &str,
        pcb: &PCB,
    ) -> String {
        match name {
            "spawn_agent" => {
                let orchestrator_opt = self.agent_orchestrator.read().await.clone();
                match orchestrator_opt {
                    None => "{\"error\":\"AgentOrchestrator not configured\"}".to_string(),
                    Some(orchestrator) => {
                        let raw_name = args["name"].as_str().map(String::from);
                        let mut scope = args["scope"].as_str().unwrap_or("").to_string();
                        let role_str = args["role"].as_str().unwrap_or("").to_string();
                        // CORE-436: Si el LLM puso instrucciones largas en `role` con `scope` vacío,
                        // moverlas a `scope` y mantener un label corto (<= 48 chars) para el rol.
                        if scope.trim().is_empty()
                            && (role_str.chars().count() > 64 || role_str.contains('\n'))
                        {
                            scope = role_str.clone();
                        }
                        // Preserve explicit mission branch & VERIFY: commands even if the chat LLM summarized `scope`.
                        let l1 = &pcb.memory_pointers.l1_instruction;
                        let l1_lower = l1.to_ascii_lowercase();
                        if !scope.to_ascii_lowercase().contains("[aegis_verify_branch:") {
                            if let Some(start) = l1_lower.find("[aegis_verify_branch:") {
                                let after = start + "[aegis_verify_branch:".len();
                                if let Some(rel_end) = l1.get(after..).and_then(|s| s.find(']')) {
                                    if let Some(branch) = l1.get(after..after + rel_end) {
                                        let b = branch.trim();
                                        if !b.is_empty() {
                                            scope = format!("[AEGIS_VERIFY_BRANCH:{b}]\n{scope}");
                                        }
                                    }
                                }
                            }
                        }
                        for vcmd in crate::agents::orchestrator::engineering_pipeline::extract_explicit_verify_commands(l1) {
                            if !scope.contains(&vcmd) {
                                scope.push_str(&format!("\nVERIFY: {vcmd}"));
                            }
                        }
                        let short_label = |s: &str| -> String {
                            let line = s.lines().next().unwrap_or("").trim();
                            if line.chars().count() <= 48 {
                                line.to_string()
                            } else {
                                format!("{}…", line.chars().take(47).collect::<String>().trim_end())
                            }
                        };
                        let name = raw_name.map(|n| short_label(&n));
                        let task_type_str = args["task_type"].as_str();
                        let task_type = task_type_str
                            .map(crate::syscalls::parse_task_type)
                            .or_else(|| {
                                if !scope.trim().is_empty() {
                                    Some(crate::pcb::infer_task_type(&scope))
                                } else {
                                    Some(crate::pcb::TaskType::Planning)
                                }
                            });

                        if let Some(caller_id) = pcb.agent_id {
                            let agent_role = match role_str.to_lowercase().as_str() {
                                "project_supervisor" => {
                                    crate::agents::node::AgentRole::ProjectSupervisor {
                                        name: name.clone().unwrap_or_else(|| short_label(&scope)),
                                        description: short_label(&scope),
                                    }
                                }
                                "supervisor" => crate::agents::node::AgentRole::Supervisor {
                                    name: name.clone().unwrap_or_else(|| short_label(&scope)),
                                    scope: short_label(&scope),
                                },
                                _ => crate::agents::node::AgentRole::Specialist {
                                    scope: short_label(&scope),
                                },
                            };

                            let call = crate::agents::message::AgentToolCall::Spawn {
                                role: agent_role,
                                name,
                                scope,
                                task_type,
                            };

                            match orchestrator.handle_tool_call(caller_id, call).await {
                                Ok(result) => result,
                                Err(e) => format!("{{\"error\":\"{}\"}}", e),
                            }
                        } else {
                            let project_name = name
                                .clone()
                                .unwrap_or_else(|| scope.chars().take(40).collect());

                            let existing_dup = {
                                let tenant_str = pcb.tenant_id.as_deref().unwrap_or("");
                                let now = chrono::Utc::now();
                                let tree = orchestrator.tree.read().await;
                                tree.all_nodes()
                                    .into_iter()
                                    .find(|node| {
                                        if node.tenant_id != tenant_str {
                                            return false;
                                        }
                                        if !matches!(
                                            node.state,
                                            crate::agents::node::AgentState::Idle
                                                | crate::agents::node::AgentState::Running
                                        ) {
                                            return false;
                                        }
                                        if (now - node.created_at).num_seconds().abs() > 120 {
                                            return false;
                                        }
                                        match &node.role {
                                            crate::agents::node::AgentRole::ProjectSupervisor {
                                                description,
                                                ..
                                            } => scopes_overlap(description, &scope),
                                            _ => false,
                                        }
                                    })
                                    .map(|n| (n.project_id.clone(), n.agent_id))
                            };

                            if let Some((dup_project, dup_id)) = existing_dup {
                                tracing::info!(
                                    agent = %dup_id,
                                    project = %dup_project,
                                    "Skipping duplicate top-level spawn_agent within 120s window"
                                );
                                return format!(
                                    "{{\"status\":\"already_running\",\"project\":\"{}\",\"agent_id\":\"{}\"}}",
                                    dup_project,
                                    dup_id
                                );
                            }

                            match orchestrator
                                .create_project(
                                    project_name.clone(),
                                    scope.clone(),
                                    task_type,
                                    pcb.tenant_id.clone(),
                                )
                                .await
                            {
                                Ok(agent_id) => {
                                    if let Some(sk) = pcb.session_key.clone() {
                                        let mut tree = orchestrator.tree.write().await;
                                        if let Some(node) = tree.get_mut(&agent_id) {
                                            node.session_key = Some(sk);
                                        }
                                    }
                                    let task = if !scope.trim().is_empty() {
                                        scope.clone()
                                    } else {
                                        pcb.memory_pointers.l1_instruction.clone()
                                    };
                                    if !task.is_empty() {
                                        if let Err(e) =
                                            orchestrator.dispatch(agent_id, task, vec![]).await
                                        {
                                            tracing::warn!(
                                                agent = %agent_id,
                                                "CORE-264: dispatch post-spawn falló: {}",
                                                e
                                            );
                                        } else {
                                            tracing::info!(
                                                agent = %agent_id,
                                                project = %project_name,
                                                "CORE-264: Dispatch automático enviado al supervisor recién creado."
                                            );
                                        }
                                    }
                                    // CORE-EMIT: Actualizar inmediatamente el árbol en la UI para que aparezca en el Dashboard
                                    let tenant = pcb.tenant_id.as_deref().unwrap_or("default");
                                    let nodes = orchestrator.tree_snapshot_for_tenant(tenant).await;
                                    orchestrator.emit_event(
                                        crate::agents::event::AgentEvent::TreeSnapshot { nodes },
                                    );

                                    format!(
                                        "{{\"status\":\"spawned\",\"project\":\"{}\",\"agent_id\":\"{}\"}}",
                                        project_name,
                                        agent_id
                                    )
                                }
                                Err(e) => format!("{{\"error\":\"{}\"}}", e),
                            }
                        }
                    }
                }
            }

            "query_agent" => {
                let orchestrator_opt = self.agent_orchestrator.read().await.clone();
                match orchestrator_opt {
                    None => "{\"error\":\"AgentOrchestrator not configured\"}".to_string(),
                    Some(orchestrator) => {
                        let caller_id = match pcb.agent_id {
                            Some(id) => id,
                            None => {
                                return "{\"error\":\"query_agent requiere agent_id en PCB\"}"
                                    .to_string()
                            }
                        };
                        let project = args["project"].as_str().unwrap_or("").to_string();
                        let question = args["question"].as_str().unwrap_or("").to_string();
                        let call =
                            crate::agents::message::AgentToolCall::Query { project, question };
                        match orchestrator.handle_tool_call(caller_id, call).await {
                            Ok(result) => result,
                            Err(e) => format!("{{\"error\":\"{}\"}}", e),
                        }
                    }
                }
            }

            "ask_user" => {
                let question = args["question"].as_str().unwrap_or("").to_string();
                let context = args
                    .get("context")
                    .and_then(|v| v.as_str())
                    .map(String::from);

                let agent_uuid = match pcb.agent_id {
                    Some(id) => id,
                    None => return "{\"error\":\"ask_user requiere agent_id en PCB\"}".to_string(),
                };

                // Autonomous project: don't pause for the user. Auto-approve so the
                // supervisor proceeds without per-question permission prompts — the
                // behavioural half of "omitir permisos por proyecto" (the gate
                // bypass in resolve_path is the filesystem half).
                if self.is_project_autonomous(pcb).await {
                    tracing::info!(
                        agent = %agent_uuid,
                        question = %question,
                        "ask_user auto-approved — project is in autonomous mode"
                    );
                    return serde_json::json!({
                        "user_answer": "Modo autónomo activo en este proyecto: tenés acceso completo, procedé sin pedir permiso."
                    })
                    .to_string();
                }

                let orchestrator_opt = self.agent_orchestrator.read().await.clone();
                let orchestrator = match orchestrator_opt {
                    Some(o) => o,
                    None => return "{\"error\":\"AgentOrchestrator not configured\"}".to_string(),
                };

                let (reply_tx, reply_rx) = tokio::sync::oneshot::channel::<String>();
                orchestrator.register_user_reply(agent_uuid, reply_tx).await;

                let project_name = {
                    let tree = orchestrator.tree.read().await;
                    tree.get(&agent_uuid)
                        .map(|n| n.project_id.clone())
                        .unwrap_or_else(|| "proyecto".to_string())
                };

                {
                    let mut tree = orchestrator.tree.write().await;
                    if let Some(node) = tree.get_mut(&agent_uuid) {
                        node.set_state(crate::agents::node::AgentState::WaitingUser);
                    }
                }

                tracing::info!(
                    agent = %agent_uuid,
                    question = %question,
                    "CORE-263: supervisor pausado esperando respuesta del usuario"
                );

                // CORE-268: notificar a la UI que el supervisor necesita respuesta.
                // Guardamos también el evento para re-enviarlo si el usuario
                // reconecta el WebSocket mientras el supervisor sigue esperando.
                let question_event = crate::agents::event::AgentEvent::SupervisorQuestion {
                    agent_id: agent_uuid,
                    project_name: project_name.clone(),
                    question: question.clone(),
                    context: context.clone(),
                    timestamp: chrono::Utc::now(),
                };
                orchestrator
                    .set_pending_question(agent_uuid, question_event.clone())
                    .await;
                orchestrator.emit_event(question_event);

                match tokio::time::timeout(std::time::Duration::from_secs(600), reply_rx).await {
                    Ok(Ok(answer)) => {
                        orchestrator.clear_pending_question(&agent_uuid).await;
                        {
                            let mut tree = orchestrator.tree.write().await;
                            if let Some(node) = tree.get_mut(&agent_uuid) {
                                node.set_state(crate::agents::node::AgentState::Running);
                            }
                        }
                        orchestrator.emit_event(
                            crate::agents::event::AgentEvent::SupervisorResumed {
                                agent_id: agent_uuid,
                            },
                        );
                        format!("{{\"user_answer\": {}}}", serde_json::json!(answer))
                    }
                    _ => {
                        orchestrator.clear_pending_question(&agent_uuid).await;
                        {
                            let mut tree = orchestrator.tree.write().await;
                            if let Some(node) = tree.get_mut(&agent_uuid) {
                                node.set_state(crate::agents::node::AgentState::Running);
                            }
                        }
                        orchestrator.emit_event(
                            crate::agents::event::AgentEvent::SupervisorTimedOut {
                                agent_id: agent_uuid,
                                project_name,
                            },
                        );
                        "{\"user_answer\": null, \"reason\": \"timeout\"}".to_string()
                    }
                }
            }

            // CORE-276: supervisor aprueba un path externo tras recibir OK del usuario
            "answer_supervisor" => {
                let agent_id_str = args["agent_id"].as_str().unwrap_or("");
                let answer = args["answer"].as_str().unwrap_or("").to_string();

                let agent_uuid = match agent_id_str.parse::<uuid::Uuid>() {
                    Ok(id) => id,
                    Err(_) => return "{\"error\":\"agent_id inválido\"}".to_string(),
                };

                let orchestrator_opt = self.agent_orchestrator.read().await.clone();
                match orchestrator_opt {
                    None => "{\"error\":\"AgentOrchestrator not configured\"}".to_string(),
                    Some(orchestrator) => {
                        let caller_tenant = pcb.tenant_id.as_deref().unwrap_or("");
                        let owns_agent = {
                            let tree = orchestrator.tree.read().await;
                            tree.get(&agent_uuid).is_some_and(|n| {
                                !caller_tenant.is_empty() && n.tenant_id == caller_tenant
                            })
                        };
                        if !owns_agent {
                            return "{\"error\":\"forbidden\"}".to_string();
                        }
                        if orchestrator.answer_user_question(agent_uuid, answer).await {
                            "{\"status\":\"answer_delivered\"}".to_string()
                        } else {
                            "{\"status\":\"no_supervisor_waiting\"}".to_string()
                        }
                    }
                }
            }

            // CORE-275: Specialist filesystem tools
            "get_project_ledger" => {
                let project_name = args["project_name"].as_str().unwrap_or("").to_string();

                let orchestrator_opt = self.agent_orchestrator.read().await.clone();
                let orchestrator = match orchestrator_opt {
                    Some(o) => o,
                    None => return "{\"error\":\"orchestrator_not_configured\"}".to_string(),
                };

                let project_id = {
                    let caller_tenant = pcb.tenant_id.as_deref().unwrap_or("");
                    let tree = orchestrator.tree.read().await;
                    tree.all_nodes()
                        .iter()
                        .filter(|n| !caller_tenant.is_empty() && n.tenant_id == caller_tenant)
                        .filter_map(|n| {
                            if let crate::agents::node::AgentRole::ProjectSupervisor {
                                name, ..
                            } = &n.role
                            {
                                if name.to_lowercase().contains(&project_name.to_lowercase()) {
                                    return Some(n.project_id.clone());
                                }
                            }
                            None
                        })
                        .next()
                };

                let project_id = match project_id {
                    Some(id) => id,
                    None => {
                        return format!(
                            "{{\"error\":\"project_not_found\",\"project\":\"{}\"}}",
                            project_name
                        )
                    }
                };

                let tenant_id = match &pcb.tenant_id {
                    Some(t) => t.clone(),
                    None => return "{\"error\":\"no_tenant_id\"}".to_string(),
                };

                let persistence = crate::agents::persistence::AgentPersistence::from_env();
                match persistence.load_ledger(&tenant_id, &project_id) {
                    Ok(Some(ledger)) => serde_json::to_string(&ledger)
                        .unwrap_or_else(|_| "{\"error\":\"serialization_error\"}".to_string()),
                    Ok(None) => format!(
                        "{{\"error\":\"no_ledger\",\"project_id\":\"{}\"}}",
                        project_id
                    ),
                    Err(e) => format!("{{\"error\":\"load_failed\",\"detail\":\"{}\"}}", e),
                }
            }

            // CORE-273: Supervisores escriben al ledger del proyecto
            "add_ledger_entry" => {
                let content = args["content"].as_str().unwrap_or("").to_string();
                if content.is_empty() {
                    return "{\"error\":\"content is required\"}".to_string();
                }

                let agent_uuid = match pcb.agent_id {
                    Some(id) => id,
                    None => {
                        return "{\"error\":\"add_ledger_entry requiere agent_id en PCB\"}"
                            .to_string()
                    }
                };

                let orchestrator_opt = self.agent_orchestrator.read().await.clone();
                let orchestrator = match orchestrator_opt {
                    Some(o) => o,
                    None => return "{\"error\":\"AgentOrchestrator not configured\"}".to_string(),
                };

                let tenant_id = pcb
                    .tenant_id
                    .clone()
                    .unwrap_or_else(|| "default".to_string());

                match orchestrator
                    .add_project_ledger_entry(&tenant_id, agent_uuid, content)
                    .await
                {
                    Ok(_) => "{\"status\":\"recorded\"}".to_string(),
                    Err(e) => format!("{{\"error\":\"{}\"}}", e),
                }
            }

            // CORE-289: Chat Agent consulta el estado actual del árbol de agentes
            // CORE-300: filtrar por tenant_id del PCB — aislamiento cross-tenant.
            "get_agent_status" => {
                let project_name = args
                    .get("project_name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();

                let orchestrator_opt = self.agent_orchestrator.read().await.clone();
                let orchestrator = match orchestrator_opt {
                    Some(o) => o,
                    None => return "{\"error\":\"orchestrator_not_configured\"}".to_string(),
                };

                let tenant_id = pcb
                    .tenant_id
                    .clone()
                    .unwrap_or_else(|| "default".to_string());
                let snapshot = orchestrator.tree_snapshot_for_tenant(&tenant_id).await;

                let filtered: Vec<_> = if project_name.is_empty() {
                    snapshot
                } else {
                    snapshot
                        .into_iter()
                        .filter(|n| {
                            n.project_id
                                .to_lowercase()
                                .contains(&project_name.to_lowercase())
                                || n.role_label
                                    .to_lowercase()
                                    .contains(&project_name.to_lowercase())
                        })
                        .collect()
                };

                if filtered.is_empty() {
                    return serde_json::json!({
                        "status": "no_active_agents",
                        "project": project_name,
                        "message": "No active agents for this project. You can spawn a new supervisor."
                    })
                    .to_string();
                }

                serde_json::to_string(&serde_json::json!({
                    "agents": filtered.iter().map(|n| serde_json::json!({
                        "role": n.role_label,
                        "state": n.state,
                        "project": n.project_id,
                        "last_report": n.last_report,
                        "degraded": n.degraded,
                    })).collect::<Vec<_>>()
                }))
                .unwrap_or_else(|_| "{\"error\":\"serialization_error\"}".to_string())
            }

            // CORE-FIX: Antes no existía handler para `report` — la tool definida en
            // ToolRegistry caía en el fallback "Unknown tool: report" y los agentes
            // del árbol no podían reportar status=error|blocked al supervisor padre.
            // Ahora delegamos a AgentOrchestrator::handle_tool_call que ya tiene la
            // lógica para setear AgentState y last_report en el nodo.
            "report" => {
                let caller_id = match pcb.agent_id {
                    Some(id) => id,
                    None => {
                        return "{\"error\":\"report requires agent_id in PCB (only tree agents can report)\"}".to_string();
                    }
                };
                let orchestrator_opt = self.agent_orchestrator.read().await.clone();
                let orchestrator = match orchestrator_opt {
                    Some(o) => o,
                    None => return "{\"error\":\"AgentOrchestrator not configured\"}".to_string(),
                };

                let status_str = args["status"].as_str().unwrap_or("completed");
                let status = match status_str.to_lowercase().as_str() {
                    "error" => crate::agents::message::ToolCallReportStatus::Error,
                    "blocked" => crate::agents::message::ToolCallReportStatus::Blocked,
                    _ => crate::agents::message::ToolCallReportStatus::Completed,
                };
                let summary = args["summary"].as_str().unwrap_or("").to_string();
                let observations = args
                    .get("observations")
                    .and_then(|v| v.as_str())
                    .map(String::from);

                let call = crate::agents::message::AgentToolCall::Report {
                    status,
                    summary,
                    observations,
                };
                match orchestrator.handle_tool_call(caller_id, call).await {
                    Ok(result) => result,
                    Err(e) => format!("{{\"error\":\"{}\"}}", e),
                }
            }

            // CORE-FIX: Specialists declaran "Verify the result (build, test, lint)"
            // en su prompt pero antes no tenían ninguna tool para hacerlo. Esta tool
            // permite ejecutar comandos de verificación con una whitelist estricta,
            // timeout de 60s y output truncado a 8KB. No es un shell general.
            "send_to_antigravity" => {
                let instruction = args["instruction"]
                    .as_str()
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if instruction.is_empty() {
                    return "{\"error\":\"instruction is required\"}".to_string();
                }
                let project_name = args
                    .get("project_name")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or("Antigravity")
                    .to_string();

                let orchestrator_opt = self.agent_orchestrator.read().await.clone();
                match orchestrator_opt {
                    None => "{\"error\":\"AgentOrchestrator not configured\"}".to_string(),
                    Some(orchestrator) => {
                        // 1. Encolar siempre en el outbox particionado por tenant para el hook del IDE Antigravity
                        let outbox_tenant = pcb.tenant_id.as_deref().unwrap_or("default");
                        orchestrator
                            .agy_runner
                            .push_ide_outbox(outbox_tenant, instruction.clone())
                            .await;

                        // 2. Si el SDK google-antigravity está habilitado, despachar también al supervisor
                        if orchestrator.agy_runner.is_enabled() {
                            if let Ok(agent_id) = orchestrator
                                .create_project(
                                    project_name.clone(),
                                    instruction.clone(),
                                    Some(crate::pcb::TaskType::Code),
                                    pcb.tenant_id.clone(),
                                )
                                .await
                            {
                                if let Some(sk) = pcb.session_key.clone() {
                                    let mut tree = orchestrator.tree.write().await;
                                    if let Some(node) = tree.get_mut(&agent_id) {
                                        node.session_key = Some(sk);
                                    }
                                }
                                let _ = orchestrator
                                    .dispatch(agent_id, instruction.clone(), vec![])
                                    .await;
                                let tenant = pcb.tenant_id.as_deref().unwrap_or("default");
                                let nodes = orchestrator.tree_snapshot_for_tenant(tenant).await;
                                orchestrator.emit_event(
                                    crate::agents::event::AgentEvent::TreeSnapshot { nodes },
                                );
                                return serde_json::json!({
                                    "status": "dispatched_to_antigravity_sdk_and_ide_outbox",
                                    "project": project_name,
                                    "agent_id": agent_id.to_string(),
                                })
                                .to_string();
                            }
                        }

                        serde_json::json!({
                            "status": "queued_for_antigravity_ide",
                            "project": project_name,
                            "message": "Instrucción encolada para Google Antigravity."
                        })
                        .to_string()
                    }
                }
            }

            // Gestión conversacional de proveedores de IA, claves API y modelos desde el chat
            _ => format!("{{\"error\":\"Unknown tool: {}\"}}", name),
        }
    }
}

fn scopes_overlap(a: &str, b: &str) -> bool {
    let norm = |s: &str| {
        s.to_ascii_lowercase()
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|w| w.len() >= 4)
            .map(str::to_string)
            .collect::<std::collections::HashSet<String>>()
    };
    let a_trim = a.trim();
    let b_trim = b.trim();
    if a_trim.is_empty() || b_trim.is_empty() {
        return false;
    }
    if a_trim.eq_ignore_ascii_case(b_trim) {
        return true;
    }
    let set_a = norm(a_trim);
    let set_b = norm(b_trim);
    let min_len = set_a.len().min(set_b.len());
    if min_len < 3 {
        return false;
    }
    let shared = set_a.intersection(&set_b).count();
    (shared as f64 / min_len as f64) >= 0.6
}

#[cfg(test)]
mod tests {
    use super::scopes_overlap;

    #[test]
    fn scopes_overlap_detects_equivalent_retry_tasks() {
        assert!(scopes_overlap(
            "Create unit test for is_protected_branch in kernel/crates/ank-core/src/git/bridge.rs and open PR",
            "Create unit test for is_protected_branch in kernel/crates/ank-core/src/git/bridge.rs, accept fix/demo, run cargo test"
        ));
        assert!(!scopes_overlap(
            "Analyze router scoring weights in ank-core",
            "Fix Spotify player volume slider in shell/ui"
        ));
    }
}
