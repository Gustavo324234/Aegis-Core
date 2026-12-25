use super::{are_scopes_similar, sanitize_role_label, AgentNodeSummary, AgentOrchestrator};
use crate::agents::event::AgentEvent;
use crate::agents::instructions::state_summary_template;
use crate::agents::message::{
    AgentMessage, AgentResult, AgentToolCall, ReportStatus, ToolCallReportStatus,
};
use crate::agents::node::{AgentId, AgentRole, AgentState, ProjectId};
use crate::agents::tool_registry::{ProviderKind, ToolRegistry};
use crate::agents::tree::AgentTree;
use crate::pcb::ModelPreference;
use chrono::Utc;
use std::sync::Arc;
use tokio::sync::{mpsc, RwLock};
use tracing::{info, warn};

impl AgentOrchestrator {
    // --- Tool Use Dispatch (EPIC 47 — CORE-234) ---

    /// Retorna el payload de herramientas para el agente indicado, serializado para su proveedor.
    /// Se inyecta en cada llamada de inferencia de agentes del árbol.
    pub async fn tools_payload_for(
        &self,
        agent_id: &AgentId,
        provider: &ProviderKind,
    ) -> Vec<serde_json::Value> {
        let tree = self.tree.read().await;
        match tree.get(agent_id) {
            Some(node) => ToolRegistry::tools_for(&node.role, provider),
            None => Vec::new(),
        }
    }

    /// Procesa un `AgentToolCall` recibido del LLM via tool use.
    /// Retorna el resultado como JSON string para incluir en el historial como `tool_result`.
    pub async fn handle_tool_call(
        &self,
        caller_id: AgentId,
        call: AgentToolCall,
    ) -> anyhow::Result<String> {
        match call {
            AgentToolCall::Spawn {
                role,
                name,
                scope,
                task_type,
            } => {
                // Verificar modo degradado: agente degradado no puede hacer spawn (CORE-237)
                if self.is_agent_degraded(&caller_id).await {
                    warn!(
                        agent = %caller_id,
                        "Degraded agent attempted spawn — returning BLOCKED"
                    );
                    return Ok(serde_json::json!({
                        "status": "blocked",
                        "reason": "Agent is in degraded mode — tool use not supported by provider"
                    })
                    .to_string());
                }

                let project_id = {
                    let tree = self.tree.read().await;
                    tree.get(&caller_id)
                        .map(|n| n.project_id.clone())
                        .unwrap_or_else(|| "default".to_string())
                };

                // Verificar que caller no es Specialist (ADR-CAA-007)
                {
                    let tree = self.tree.read().await;
                    if let Some(node) = tree.get(&caller_id) {
                        if node.role.is_specialist() {
                            anyhow::bail!(
                                "Specialist agents cannot spawn subordinates (ADR-CAA-007)"
                            );
                        }
                    }
                }

                // CORE-281: Deduplicación — si ya existe un ProjectSupervisor activo
                // para este proyecto, retornar su ID sin crear uno nuevo.
                // CORE-300: filtrar también por tenant_id del caller.
                if matches!(role, AgentRole::ProjectSupervisor { .. }) {
                    let project_name = name.as_deref().unwrap_or(&scope).to_string();
                    let caller_tenant_id = {
                        let tree = self.tree.read().await;
                        tree.get(&caller_id)
                            .map(|n| n.tenant_id.clone())
                            .unwrap_or_default()
                    };
                    let existing_id = {
                        let tree = self.tree.read().await;
                        tree.all_nodes()
                            .iter()
                            .find(|n| {
                                if let AgentRole::ProjectSupervisor { name: n_name, .. } = &n.role {
                                    n_name.to_lowercase() == project_name.to_lowercase()
                                        && n.tenant_id == caller_tenant_id
                                        && !matches!(
                                            n.state,
                                            AgentState::Complete | AgentState::Failed { .. }
                                        )
                                } else {
                                    false
                                }
                            })
                            .map(|n| n.agent_id)
                    };
                    if let Some(existing_agent_id) = existing_id {
                        return Ok(serde_json::json!({
                            "status": "already_active",
                            "agent_id": existing_agent_id.to_string(),
                            "message": format!("ProjectSupervisor for '{}' is already active.", project_name)
                        })
                        .to_string());
                    }
                }

                let agent_role = match role {
                    AgentRole::ProjectSupervisor { .. } | AgentRole::Supervisor { .. } => {
                        AgentRole::Supervisor {
                            name: name.clone().unwrap_or_else(|| scope.clone()),
                            scope: scope.clone(),
                        }
                    }
                    AgentRole::Specialist { .. } => AgentRole::Specialist {
                        scope: scope.clone(),
                    },
                    AgentRole::ChatAgent => AgentRole::Specialist {
                        scope: scope.clone(),
                    },
                };

                // Deduplicar sub-supervisores y especialistas del mismo llamador.
                // Si el llamador ya tiene un hijo activo con el mismo rol y scope similar,
                // devolvemos ese ID en vez de crear uno duplicado.
                let existing_child_id = {
                    let tree = self.tree.read().await;
                    if let Some(caller_node) = tree.get(&caller_id) {
                        caller_node.children.iter().find_map(|&child_id| {
                            if let Some(child_node) = tree.get(&child_id) {
                                let active = !matches!(
                                    child_node.state,
                                    AgentState::Complete | AgentState::Failed { .. }
                                );
                                if active {
                                    let matches = match (&child_node.role, &agent_role) {
                                        (
                                            AgentRole::Supervisor { scope: s1, .. },
                                            AgentRole::Supervisor { scope: s2, .. },
                                        ) => are_scopes_similar(s1, s2),
                                        (
                                            AgentRole::Specialist { scope: s1 },
                                            AgentRole::Specialist { scope: s2 },
                                        ) => are_scopes_similar(s1, s2),
                                        _ => false,
                                    };
                                    if matches {
                                        return Some(child_id);
                                    }
                                }
                            }
                            None
                        })
                    } else {
                        None
                    }
                };

                if let Some(child_id) = existing_child_id {
                    return Ok(serde_json::json!({
                        "status": "already_active",
                        "agent_id": child_id.to_string(),
                        "message": "Un agente idéntico o similar ya está activo para este scope."
                    })
                    .to_string());
                }

                let tt = task_type.unwrap_or(crate::pcb::TaskType::Code);
                let agent_id = self
                    .spawn_agent(agent_role, project_id, caller_id, None, tt)
                    .await?;

                // Inherit parent session_key in memory so subordinate agents can resolve
                // tenant workspace config without persisting secrets to disk.
                {
                    let mut tree = self.tree.write().await;
                    let parent_sk = tree.get(&caller_id).and_then(|n| n.session_key.clone());
                    if let (Some(sk), Some(child)) = (parent_sk, tree.get_mut(&agent_id)) {
                        child.session_key = Some(sk);
                    }
                }

                // CORE-FIX: Disparar de inmediato el Dispatch con el scope al nuevo agente
                // para que no quede congelado en rx.recv() esperando una tarea que nunca llega.
                if !scope.trim().is_empty() {
                    if let Err(e) = self.dispatch(agent_id, scope.clone(), vec![]).await {
                        tracing::warn!(agent = %agent_id, "Automatic post-spawn dispatch failed: {}", e);
                    } else {
                        tracing::info!(agent = %agent_id, "Automatic post-spawn dispatch sent successfully.");
                    }
                }

                Ok(serde_json::json!({
                    "agent_id": agent_id.to_string(),
                    "status": "spawned_and_dispatched"
                })
                .to_string())
            }

            AgentToolCall::Query { project, question } => {
                let target_id = {
                    let tree = self.tree.read().await;
                    tree.project_root(&project)
                        .map(|n| n.agent_id)
                        .ok_or_else(|| anyhow::anyhow!("Project '{}' not active", project))?
                };
                let _query_id = self.query(target_id, question, None, caller_id).await?;
                Ok(serde_json::json!({ "answer": "Query dispatched. Reply will arrive via QueryReply message." }).to_string())
            }

            AgentToolCall::Report {
                status,
                summary,
                observations,
            } => {
                let new_state = match status {
                    ToolCallReportStatus::Completed => AgentState::Complete,
                    ToolCallReportStatus::Error => AgentState::Failed {
                        reason: summary.clone(),
                    },
                    ToolCallReportStatus::Blocked => AgentState::Failed {
                        reason: format!("Blocked: {}", summary),
                    },
                };

                {
                    let mut tree = self.tree.write().await;
                    if let Some(node) = tree.get_mut(&caller_id) {
                        node.set_state(new_state);
                        let report_text = match &observations {
                            Some(obs) => format!("{}\n\nObservations: {}", summary, obs),
                            None => summary.clone(),
                        };
                        node.set_last_report(report_text);
                    }
                }

                Ok(serde_json::json!({ "acknowledged": true }).to_string())
            }
        }
    }

    /// Procesa múltiples `spawn_agent` tool calls en paralelo via tokio::spawn (CORE-234).
    pub async fn handle_parallel_spawns(
        &self,
        _caller_id: AgentId,
        spawns: Vec<AgentToolCall>,
    ) -> Vec<anyhow::Result<String>> {
        let mut handles = Vec::new();

        for call in spawns {
            // Clonar el Arc del árbol para mover al task
            let tree_ref = Arc::clone(&self.tree);
            let router_ref = Arc::clone(&self.router);
            let vcm_ref = Arc::clone(&self.vcm);
            let loader_ref = Arc::clone(&self.instruction_loader);
            let channels_ref = Arc::clone(&self.channels);
            let persistence_ref = Arc::clone(&self.persistence);

            let handle = tokio::spawn(async move {
                // Recrear un mini-orchestrator para el spawn paralelo no es viable
                // directamente; en su lugar retornamos la llamada estructurada para
                // que el caller las procese. Este punto de integración se completará
                // cuando el Orchestrator sea instanciado con Arc<Self>.
                let _ = (
                    tree_ref,
                    router_ref,
                    vcm_ref,
                    loader_ref,
                    channels_ref,
                    persistence_ref,
                );
                match call {
                    AgentToolCall::Spawn {
                        role,
                        name,
                        scope,
                        task_type,
                    } => Ok(serde_json::json!({
                        "queued_spawn": {
                            "role": format!("{:?}", role),
                            "name": name,
                            "scope": scope,
                            "task_type": format!("{:?}", task_type),
                        }
                    })
                    .to_string()),
                    _ => Err(anyhow::anyhow!(
                        "handle_parallel_spawns only accepts Spawn calls"
                    )),
                }
            });
            handles.push(handle);
        }

        let mut results = Vec::new();
        for handle in handles {
            results.push(
                handle
                    .await
                    .unwrap_or_else(|e| Err(anyhow::anyhow!("Task join error: {}", e))),
            );
        }
        results
    }

    // --- Persistencia al cerrar sesión (CORE-207) ---

    /// Cierra un proyecto: genera state summaries, serializa el árbol, destruye nodos de memoria.
    pub async fn close_project(
        &self,
        tenant_id: &str,
        project_id: &ProjectId,
    ) -> anyhow::Result<()> {
        let root_id = {
            let tree = self.tree.read().await;
            tree.project_root(project_id).map(|n| n.agent_id)
        };

        let Some(root_id) = root_id else {
            return Ok(()); // Ya no está activo
        };

        // Notificar a todos los supervisores para que generen state summary
        self.generate_state_summaries(tenant_id, project_id).await?;

        // Serializar el árbol
        {
            let tree = self.tree.read().await;
            self.persistence.save_tree(tenant_id, project_id, &tree)?;
        }

        // Destruir nodos de memoria
        self.terminate(&root_id).await?;

        info!(
            project = %project_id,
            "[PROJECT] Closed and persisted."
        );
        Ok(())
    }

    /// Genera el state summary de todos los supervisores del proyecto (CORE-207).
    async fn generate_state_summaries(
        &self,
        tenant_id: &str,
        project_id: &ProjectId,
    ) -> anyhow::Result<()> {
        let fecha = Utc::now().format("%Y-%m-%d").to_string();
        let supervisor_ids: Vec<AgentId> = {
            let tree = self.tree.read().await;
            tree.all_supervisors()
                .iter()
                .filter(|n| n.project_id == *project_id)
                .map(|n| n.agent_id)
                .collect()
        };

        for agent_id in supervisor_ids {
            let summary = {
                let tree = self.tree.read().await;
                if let Some(node) = tree.get(&agent_id) {
                    // Usar el último reporte si existe; si no, el template vacío
                    node.last_report
                        .clone()
                        .unwrap_or_else(|| state_summary_template(&fecha))
                } else {
                    continue;
                }
            };

            let path = self
                .persistence
                .save_state_summary(tenant_id, project_id, &agent_id, &summary)?;

            // Guardar el path en el nodo
            {
                let mut tree = self.tree.write().await;
                if let Some(node) = tree.get_mut(&agent_id) {
                    node.set_persisted_context_path(path);
                }
            }
        }
        Ok(())
    }

    /// Termina un agente y toda su subárea.
    pub async fn terminate(&self, agent_id: &AgentId) -> anyhow::Result<()> {
        {
            let ch = self.channels.read().await;
            if let Some(tx) = ch.get(agent_id) {
                let _ = tx
                    .send(AgentMessage::Cancel {
                        reason: "Terminated by orchestrator".to_string(),
                    })
                    .await;
            }
        }

        let descendants: Vec<AgentId> = {
            let tree = self.tree.read().await;
            tree.descendants(agent_id)
                .iter()
                .map(|n| n.agent_id)
                .collect()
        };

        {
            let mut ch = self.channels.write().await;
            ch.remove(agent_id);
            for d in &descendants {
                ch.remove(d);
            }
        }

        // CORE-286: Marcar todos los nodos terminados como Failed si no estaban Complete
        {
            let mut tree = self.tree.write().await;
            let all_ids: Vec<AgentId> = std::iter::once(*agent_id)
                .chain(descendants.iter().copied())
                .collect();
            for id in all_ids {
                if let Some(n) = tree.get_mut(&id) {
                    if !matches!(n.state, AgentState::Complete) {
                        n.set_state(AgentState::Failed {
                            reason: "Terminated by orchestrator".to_string(),
                        });
                    }
                }
            }
        }

        // CORE-500: liberar locks de archivos de todos los agentes terminados.
        self.hal.file_ownership.release_all(&agent_id.to_string());
        for d in &descendants {
            self.hal.file_ownership.release_all(&d.to_string());
        }

        {
            let mut tree = self.tree.write().await;
            tree.prune(agent_id)?;
        }
        Ok(())
    }

    // --- UI / snapshot ---

    pub async fn tree_snapshot(&self) -> Vec<AgentNodeSummary> {
        self.tree_snapshot_filtered(None).await
    }

    /// CORE-300: Retorna solo los nodos del tenant indicado — aislamiento cross-tenant.
    pub async fn tree_snapshot_for_tenant(&self, tenant_id: &str) -> Vec<AgentNodeSummary> {
        self.tree_snapshot_filtered(Some(tenant_id)).await
    }

    async fn tree_snapshot_filtered(&self, tenant_filter: Option<&str>) -> Vec<AgentNodeSummary> {
        let tree = self.tree.read().await;
        tree.all_nodes()
            .iter()
            .filter(|n| tenant_filter.map(|t| n.tenant_id == t).unwrap_or(true))
            .map(|n| {
                let degraded_suffix = if n.is_degraded { " [degraded]" } else { "" };
                let (role_label, task_type_str) = match &n.role {
                    AgentRole::ChatAgent => {
                        (format!("Chat Agent{}", degraded_suffix), "chat".to_string())
                    }
                    AgentRole::ProjectSupervisor { name, .. } => (
                        format!("Project Supervisor — {}{}", name, degraded_suffix),
                        "planning".to_string(),
                    ),
                    AgentRole::Supervisor { name, .. } => (
                        format!(
                            "Supervisor — {}{}",
                            sanitize_role_label(name, 48),
                            degraded_suffix
                        ),
                        "analysis".to_string(),
                    ),
                    AgentRole::Specialist { scope } => (
                        format!(
                            "Specialist — {}{}",
                            sanitize_role_label(scope, 48),
                            degraded_suffix
                        ),
                        "code".to_string(),
                    ),
                };
                let model = match n.model_preference {
                    ModelPreference::CloudOnly => "cloud",
                    ModelPreference::HybridSmart => "hybrid",
                    ModelPreference::LocalOnly => "local",
                };
                AgentNodeSummary {
                    agent_id: n.agent_id,
                    role_label,
                    state: format!("{:?}", n.state),
                    project_id: n.project_id.clone(),
                    parent_id: n.parent_id,
                    model: model.to_string(),
                    task_type: task_type_str,
                    is_restored: n.is_restored,
                    last_report: n.last_report.clone(),
                    degraded: n.is_degraded,
                    tenant_id: n.tenant_id.clone(),
                }
            })
            .collect()
    }

    // --- Helpers internos ---

    pub(super) async fn send_to(&self, agent_id: AgentId, msg: AgentMessage) -> anyhow::Result<()> {
        let ch = self.channels.read().await;
        let tx = ch
            .get(&agent_id)
            .ok_or_else(|| anyhow::anyhow!("No channel for agent {}", agent_id))?;
        tx.send(msg)
            .await
            .map_err(|e| anyhow::anyhow!("Send failed to agent {}: {}", agent_id, e))?;
        Ok(())
    }

    pub(super) async fn fail_agent(
        agent_id: AgentId,
        reason: &str,
        tree: &Arc<RwLock<AgentTree>>,
        parent_tx: &Option<mpsc::Sender<AgentMessage>>,
        hal: &Arc<crate::chal::CognitiveHAL>,
    ) {
        let (is_supervisor, project_name, cascade_children) = {
            let mut t = tree.write().await;
            let (sup, proj) = if let Some(n) = t.get_mut(&agent_id) {
                n.set_state(AgentState::Failed {
                    reason: reason.to_string(),
                });
                let sup = matches!(
                    n.role,
                    AgentRole::ProjectSupervisor { .. } | AgentRole::Supervisor { .. }
                );
                (sup, n.project_id.clone())
            } else {
                (false, "proyecto".to_string())
            };

            // CORE-435: Cancelar en cascada todos los descendientes no terminales
            // para evitar subagentes huérfanos esperando 900s de Idle timeout.
            let mut descendants = Vec::new();
            let mut stack = vec![agent_id];
            while let Some(cur) = stack.pop() {
                let kids: Vec<AgentId> = t.children(&cur).iter().map(|c| c.agent_id).collect();
                for kid in kids {
                    stack.push(kid);
                    descendants.push(kid);
                }
            }
            let mut cancelled_kids = Vec::new();
            for kid in descendants {
                if let Some(child_node) = t.get_mut(&kid) {
                    if !matches!(
                        child_node.state,
                        AgentState::Complete | AgentState::Failed { .. }
                    ) {
                        child_node.set_state(AgentState::Failed {
                            reason: "Parent supervisor terminated".to_string(),
                        });
                        cancelled_kids.push(kid);
                    }
                }
            }
            (sup, proj, cancelled_kids)
        };
        if let Some(orch) = hal.agent_orchestrator.read().await.clone() {
            orch.emit_event(AgentEvent::StateChanged {
                agent_id,
                state: format!("Failed: {}", reason),
            });
            for kid in &cascade_children {
                orch.emit_event(AgentEvent::StateChanged {
                    agent_id: *kid,
                    state: "Failed: Parent supervisor terminated".to_string(),
                });
                let _ = orch.cancel_agent(kid).await;
            }
            if is_supervisor {
                orch.emit_event(AgentEvent::SupervisorCompleted {
                    agent_id,
                    project_name,
                    summary: format!(
                        "❌ No se pudo completar la tarea en segundo plano ({}).",
                        reason
                    ),
                });
            }
        }
        if let Some(ptx) = parent_tx {
            let _ = ptx
                .send(AgentMessage::Report {
                    from: agent_id,
                    result: AgentResult {
                        agent_id,
                        role_description: "unknown".to_string(),
                        summary: format!("Agent failed: {}", reason),
                        artifacts: Vec::new(),
                        metadata: serde_json::Value::Null,
                    },
                    status: ReportStatus::Failure {
                        reason: reason.to_string(),
                    },
                })
                .await;
        }
    }
}
