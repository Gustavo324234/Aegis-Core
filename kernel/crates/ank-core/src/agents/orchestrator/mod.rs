pub mod engineering_pipeline;
mod lifecycle;
mod runner;

use crate::agents::context::ContextBudget;
use crate::agents::event::AgentEvent;
use crate::agents::instructions::InstructionLoader;
use crate::agents::message::{AgentContext, AgentMessage, QueryId};
use crate::agents::node::{AgentId, AgentRole, AgentState, ProjectId};
use crate::agents::persistence::AgentPersistence;
use crate::agents::project_ledger::ProjectLedger;

use crate::agents::tree::AgentTree;
use crate::pcb::TaskType;
use crate::router::CognitiveRouter;
use crate::vcm::VirtualContextManager;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::{mpsc, RwLock};
use tracing::{info, warn};

/// Snapshot de un nodo para la UI y el Chat Agent (sin datos de runtime).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct AgentNodeSummary {
    pub agent_id: AgentId,
    pub role_label: String,
    pub state: String,
    pub project_id: ProjectId,
    pub parent_id: Option<AgentId>,
    pub model: String,
    pub task_type: String,
    pub is_restored: bool,
    pub last_report: Option<String>,
    /// true si el proveedor del agente no soporta tool use (CORE-237).
    pub degraded: bool,
    /// Tenant dueño de este agente — para filtrado cross-tenant (CORE-300).
    pub tenant_id: String,
}

/// CORE-287: Convierte un nombre de proyecto en un ID de filesystem válido.
/// "Aegis-Core" → "aegis-core"
/// "Mi Proyecto 2025!" → "mi-proyecto-2025"
fn sanitize_project_id(name: &str) -> String {
    name.to_lowercase()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' {
                c
            } else {
                '-'
            }
        })
        .collect::<String>()
        .split('-')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

/// Orquestador central del árbol de agentes cognitivos — Epic 45.
///
/// Responsabilidades:
/// - Ciclo de vida de nodos: spawn, dispatch, terminate
/// - Routing de mensajes entre nodos (Dispatch, Report, Query, QueryReply)
/// - Persistencia en cierre de sesión: state summaries + árbol
/// - Restauración al reactivar un proyecto
/// - CMR per-agent: selección de modelo según task_type y model_preference por nodo
pub struct AgentOrchestrator {
    pub tree: Arc<RwLock<AgentTree>>,
    pub router: Arc<RwLock<CognitiveRouter>>,
    pub vcm: Arc<VirtualContextManager>,
    /// Canales de entrada por agente.
    pub(super) channels: Arc<RwLock<HashMap<AgentId, mpsc::Sender<AgentMessage>>>>,
    pub(super) persistence: Arc<AgentPersistence>,
    pub(super) instruction_loader: Arc<RwLock<InstructionLoader>>,
    /// CORE-262: HAL para inferencia LLM real en run_agent_loop.
    pub hal: Arc<crate::chal::CognitiveHAL>,
    /// CORE-263: Canales oneshot para respuestas de usuario a supervisores pausados.
    pub(super) pending_user_replies:
        Arc<RwLock<HashMap<AgentId, tokio::sync::oneshot::Sender<String>>>>,
    /// Preguntas de supervisor que siguen sin responder, indexadas por agente.
    /// Guardamos el evento `SupervisorQuestion` completo para poder re-enviarlo
    /// cuando el usuario reconecta el WebSocket (replay) — el broadcast original
    /// se perdió mientras estaba desconectado.
    pub(super) pending_questions: Arc<RwLock<HashMap<AgentId, AgentEvent>>>,
    /// CORE-268: Canal de broadcast para emitir AgentEvents al WebSocket del tenant.
    pub(super) event_tx: std::sync::RwLock<Option<tokio::sync::broadcast::Sender<AgentEvent>>>,
    /// CORE-FIX (A1): tokens de cancelación por agente. Cuando el usuario cierra
    /// el WebSocket (o un endpoint admin lo pide), `cancel_tenant_agents`
    /// dispara los tokens de todos los agents del tenant para que sus
    /// `run_agent_loop`s salgan limpiamente en lugar de seguir quemando
    /// tokens en background hasta el AGENT_IDLE_TIMEOUT de 5 min.
    pub(super) cancel_tokens: Arc<RwLock<HashMap<AgentId, tokio_util::sync::CancellationToken>>>,
    /// CORE-384: Runner opcional que delega supervisores y subagentes al SDK oficial `google-antigravity`.
    pub agy_runner: Arc<crate::agents::antigravity_runner::AntigravityRunner>,
}

impl AgentOrchestrator {
    pub fn new(
        router: Arc<RwLock<CognitiveRouter>>,
        vcm: Arc<VirtualContextManager>,
        workspace_root: &std::path::Path,
        hal: Arc<crate::chal::CognitiveHAL>,
    ) -> Self {
        let mut loader = InstructionLoader::default_from_workspace(workspace_root);
        if let Err(e) = loader.preload() {
            warn!(
                "[AgentOrchestrator] InstructionLoader preload failed: {}. Using fallbacks.",
                e
            );
        }
        Self {
            tree: Arc::new(RwLock::new(AgentTree::new())),
            router,
            vcm,
            channels: Arc::new(RwLock::new(HashMap::new())),
            persistence: Arc::new(AgentPersistence::from_env()),
            instruction_loader: Arc::new(RwLock::new(loader)),
            hal,
            pending_user_replies: Arc::new(RwLock::new(HashMap::new())),
            pending_questions: Arc::new(RwLock::new(HashMap::new())),
            event_tx: std::sync::RwLock::new(None),
            cancel_tokens: Arc::new(RwLock::new(HashMap::new())),
            agy_runner: Arc::new(crate::agents::antigravity_runner::AntigravityRunner::new(
                workspace_root,
            )),
        }
    }

    // --- Ciclo de vida ---

    /// Activa un proyecto:
    /// - Si tiene árbol guardado en disk: lo restaura y carga state summaries (CORE-193).
    /// - Si no tiene árbol: crea un ProjectSupervisor nuevo.
    pub async fn activate_project(
        &self,
        tenant_id: &str,
        project_id: &ProjectId,
        project_description: &str,
    ) -> anyhow::Result<AgentId> {
        self.activate_project_with_task_type(tenant_id, project_id, project_description, None)
            .await
    }

    pub async fn activate_project_with_task_type(
        &self,
        tenant_id: &str,
        project_id: &ProjectId,
        project_description: &str,
        task_type: Option<TaskType>,
    ) -> anyhow::Result<AgentId> {
        // Verificar si ya está activo en memoria
        let root_info = {
            let tree = self.tree.read().await;
            tree.project_root(project_id).map(|n| n.agent_id)
        };

        if let Some(root_id) = root_info {
            let has_channel = self.channels.read().await.contains_key(&root_id);
            if has_channel {
                info!(
                    project = %project_id,
                    "[PROJECT] Already active — reusing agent {}.",
                    root_id
                );
                return Ok(root_id);
            } else {
                info!(
                    project = %project_id,
                    "[PROJECT] Active in memory but channel missing (died on disconnect) — reviving tree starting at agent {}.",
                    root_id
                );
                self.revive_in_memory_tree(&root_id).await?;
                return Ok(root_id);
            }
        }

        // Intentar restaurar desde filesystem (ADR-CAA-005v2)
        if self.persistence.has_saved_tree(tenant_id, project_id) {
            return self.restore_project(tenant_id, project_id).await;
        }

        // Primera activación — crear ProjectSupervisor nuevo
        self.create_project_supervisor(tenant_id, project_id, project_description, task_type)
            .await
    }

    /// Revive los canales y loops de ejecución para todos los agentes activos en el árbol in-memory
    /// que se quedaron huérfanos/sin canal debido a una desconexión de WebSocket.
    async fn revive_in_memory_tree(&self, root_id: &AgentId) -> anyhow::Result<()> {
        let bfs_order: Vec<AgentId> = {
            let tree = self.tree.read().await;
            let mut order = vec![*root_id];
            let mut stack: Vec<AgentId> = vec![*root_id];
            while let Some(current) = stack.pop() {
                let children: Vec<AgentId> =
                    tree.children(&current).iter().map(|n| n.agent_id).collect();
                for child_id in children {
                    order.push(child_id);
                    stack.push(child_id);
                }
            }
            order
        };

        // Resetear los estados de los nodos que no estén completados a Idle para que puedan reanudar ejecución
        {
            let mut tree = self.tree.write().await;
            for id in &bfs_order {
                if let Some(n) = tree.get_mut(id) {
                    if n.state != AgentState::Complete {
                        n.set_state(AgentState::Idle);
                    }
                }
            }
        }

        for agent_id in bfs_order {
            let parent_id = {
                let tree = self.tree.read().await;
                tree.get(&agent_id).and_then(|n| n.parent_id)
            };
            let parent_tx = match parent_id {
                Some(pid) => self.channels.read().await.get(&pid).cloned(),
                None => None,
            };

            // Crear el canal de comunicación
            let (tx, rx) = mpsc::channel::<AgentMessage>(32);
            {
                let mut ch = self.channels.write().await;
                ch.insert(agent_id, tx);
            }

            // Crear y registrar el token de cancelación para este agente
            let cancel_token = tokio_util::sync::CancellationToken::new();
            self.cancel_tokens
                .write()
                .await
                .insert(agent_id, cancel_token.clone());

            self.spawn_loop(agent_id, rx, parent_tx, cancel_token);
        }

        info!(
            root_id = %root_id,
            "[PROJECT] Revived active memory tree for agent."
        );
        Ok(())
    }

    /// CORE-243: Alias simplificado para el Chat Agent.
    /// Permite crear un proyecto desde el contexto del Chat (sin agent_id).
    pub async fn create_project(
        &self,
        name: String,
        scope: String,
        task_type: Option<crate::pcb::TaskType>,
        tenant_id: Option<String>,
    ) -> anyhow::Result<crate::agents::node::AgentId> {
        // CORE-287: project_id es el nombre sanitizado, no el scope
        let project_id = sanitize_project_id(&name);
        self.activate_project_with_task_type(
            tenant_id.as_deref().unwrap_or("default"),
            &project_id,
            &scope,
            task_type,
        )
        .await
    }

    async fn create_project_supervisor(
        &self,
        tenant_id: &str,
        project_id: &ProjectId,
        description: &str,
        task_type: Option<TaskType>,
    ) -> anyhow::Result<AgentId> {
        let role = AgentRole::ProjectSupervisor {
            name: project_id.clone(),
            description: description.to_string(),
        };
        let system_prompt = {
            let mut loader = self.instruction_loader.write().await;
            loader.build_system_prompt(&role, project_id, None)
        };
        let effective_task_type = task_type.unwrap_or(TaskType::Planning);
        let budget = ContextBudget::for_role(&role, effective_task_type);
        let role_for_event = role.clone();
        let mut node = crate::agents::node::AgentNode::new(
            role,
            project_id.clone(),
            None,
            system_prompt,
            effective_task_type,
        )
        .with_tenant(tenant_id);
        node.context_budget = budget.max_tokens;

        let agent_id = node.agent_id;
        {
            let mut tree = self.tree.write().await;
            tree.insert(node)?;
        }

        // Crear canal y publicar tx antes de spawnear el loop (await async-safe).
        let (tx, rx) = mpsc::channel::<AgentMessage>(32);
        {
            let mut ch = self.channels.write().await;
            ch.insert(agent_id, tx);
        }
        // CORE-FIX (A1): create and register the cancel token so callers can
        // tear this agent down on demand.
        let cancel_token = tokio_util::sync::CancellationToken::new();
        self.cancel_tokens
            .write()
            .await
            .insert(agent_id, cancel_token.clone());
        self.spawn_loop(agent_id, rx, None, cancel_token);
        self.emit_event(AgentEvent::Spawned {
            agent_id,
            role: role_for_event,
            parent_id: None,
            project_id: project_id.clone(),
            model: "auto".to_string(),
            task_type: format!("{:?}", effective_task_type),
        });

        info!(
            project = %project_id,
            agent = %agent_id,
            "[PROJECT] ProjectSupervisor created."
        );
        Ok(agent_id)
    }

    /// Restaura un proyecto desde el filesystem (CORE-193).
    /// Carga agent_tree.json + agent_contexts/*.md como contexto inicial de cada supervisor.
    async fn restore_project(
        &self,
        tenant_id: &str,
        project_id: &ProjectId,
    ) -> anyhow::Result<AgentId> {
        let restored_tree = self
            .persistence
            .load_tree(tenant_id, project_id)?
            .ok_or_else(|| anyhow::anyhow!("No saved tree for project {}", project_id))?;

        let summaries = self
            .persistence
            .load_all_summaries(tenant_id, &restored_tree)?;

        let root_id = restored_tree
            .project_root(project_id)
            .map(|n| n.agent_id)
            .ok_or_else(|| anyhow::anyhow!("No root found in restored tree for {}", project_id))?;

        let node_count = restored_tree.len();

        // Cargar el ledger del proyecto para inyectarlo al ProjectSupervisor (CORE-273)
        let ledger_context = match self.persistence.load_ledger(tenant_id, project_id) {
            Ok(Some(ledger)) => {
                let formatted = ledger.format_for_prompt();
                if formatted.is_empty() {
                    None
                } else {
                    Some(formatted)
                }
            }
            _ => None,
        };

        // Insertar nodos en el árbol activo y asignar state summaries como contexto
        {
            let mut tree = self.tree.write().await;
            let mut loader = self.instruction_loader.write().await;

            let snapshot = restored_tree.serialize()?;
            for mut node in snapshot.nodes {
                // CORE-300: propagar tenant_id en nodos restaurados sin él (backward compat).
                if node.tenant_id.is_empty() {
                    node.tenant_id = tenant_id.to_string();
                }
                let is_project_supervisor =
                    matches!(node.role, AgentRole::ProjectSupervisor { .. });

                // Construir contexto: state summary + ledger (solo para ProjectSupervisor)
                let extra_context = if is_project_supervisor {
                    let summary = summaries.get(&node.agent_id).map(|s| s.as_str());
                    let ledger_str = ledger_context.as_deref().unwrap_or("");
                    match (summary, ledger_str.is_empty()) {
                        (Some(s), false) => Some(format!("{}\n\n{}", s, ledger_str)),
                        (Some(s), true) => Some(s.to_string()),
                        (None, false) => Some(ledger_str.to_string()),
                        (None, true) => None,
                    }
                } else {
                    summaries.get(&node.agent_id).cloned()
                };

                if let Some(ctx) = extra_context {
                    let base_prompt =
                        loader.build_system_prompt(&node.role, project_id, Some(ctx.as_str()));
                    node.system_prompt = base_prompt;
                }

                let agent_id = node.agent_id;
                tree.nodes_mut_raw().insert(agent_id, node);
                if matches!(
                    tree.get(&agent_id).map(|n| &n.role),
                    Some(AgentRole::ProjectSupervisor { .. })
                ) {
                    tree.register_root(project_id.clone(), agent_id);
                }
            }
        }

        // CORE-FIX: Antes este bloque solo creaba canales descartando `_rx` y NO
        // arrancaba los loops, así que los nodos restaurados quedaban mudos. Peor:
        // también descartaba `parent_tx` (ver bloque comentado de líneas previas),
        // dejando huérfanos a los hijos restaurados — sus Reports caían al vacío.
        //
        // Ahora recorremos el árbol en BFS desde el root, así cuando spawneamos
        // cada nodo el canal de su padre ya está en `self.channels` y podemos
        // resolver el parent_tx correcto.
        let bfs_order: Vec<AgentId> = {
            let tree = self.tree.read().await;
            let mut order = vec![root_id];
            let mut stack: Vec<AgentId> = vec![root_id];
            while let Some(current) = stack.pop() {
                let children: Vec<AgentId> =
                    tree.children(&current).iter().map(|n| n.agent_id).collect();
                for child_id in children {
                    order.push(child_id);
                    stack.push(child_id);
                }
            }
            order
        };

        for agent_id in bfs_order {
            let parent_id = {
                let tree = self.tree.read().await;
                tree.get(&agent_id).and_then(|n| n.parent_id)
            };
            let parent_tx = match parent_id {
                Some(pid) => self.channels.read().await.get(&pid).cloned(),
                None => None,
            };
            // Crear canal y publicar tx antes de spawnear — así el siguiente
            // hijo en el BFS puede encontrar su parent_tx.
            let (tx, rx) = mpsc::channel::<AgentMessage>(32);
            {
                let mut ch = self.channels.write().await;
                ch.insert(agent_id, tx);
            }
            // CORE-FIX (A1): create cancel token for the restored agent.
            let cancel_token = tokio_util::sync::CancellationToken::new();
            self.cancel_tokens
                .write()
                .await
                .insert(agent_id, cancel_token.clone());
            self.spawn_loop(agent_id, rx, parent_tx, cancel_token);
        }

        info!(
            project = %project_id,
            nodes = node_count,
            "[PROJECT] Restored from filesystem ({} nodes).",
            node_count
        );
        Ok(root_id)
    }

    /// Spawea un nuevo agente como hijo del padre indicado.
    pub async fn spawn_agent(
        &self,
        role: AgentRole,
        project_id: ProjectId,
        parent_id: AgentId,
        system_prompt_hint: Option<String>,
        task_type: TaskType,
    ) -> anyhow::Result<AgentId> {
        {
            let tree = self.tree.read().await;
            if tree.get(&parent_id).is_none() {
                anyhow::bail!("Parent agent {} not found in tree", parent_id);
            }
        }

        let budget = ContextBudget::for_role(&role, task_type);
        let system_prompt = {
            let mut loader = self.instruction_loader.write().await;
            loader.build_system_prompt(&role, &project_id, system_prompt_hint.as_deref())
        };

        // CORE-300: heredar tenant_id del nodo padre para propagar aislamiento.
        let parent_tenant_id = {
            let tree = self.tree.read().await;
            tree.get(&parent_id)
                .map(|n| n.tenant_id.clone())
                .unwrap_or_default()
        };

        let role_for_event = role.clone();
        let mut node = crate::agents::node::AgentNode::new(
            role,
            project_id.clone(),
            Some(parent_id),
            system_prompt,
            task_type,
        )
        .with_tenant(&parent_tenant_id);
        node.context_budget = budget.max_tokens;

        let agent_id = node.agent_id;
        {
            let mut tree = self.tree.write().await;
            tree.insert(node)?;
        }

        let parent_tx = {
            let ch = self.channels.read().await;
            ch.get(&parent_id).cloned()
        };

        // Crear canal y publicar tx antes de spawnear el loop.
        let (tx, rx) = mpsc::channel::<AgentMessage>(32);
        {
            let mut ch = self.channels.write().await;
            ch.insert(agent_id, tx);
        }
        // CORE-FIX (A1): per-agent cancel token.
        let cancel_token = tokio_util::sync::CancellationToken::new();
        self.cancel_tokens
            .write()
            .await
            .insert(agent_id, cancel_token.clone());
        self.spawn_loop(agent_id, rx, parent_tx, cancel_token);
        self.emit_event(AgentEvent::Spawned {
            agent_id,
            role: role_for_event,
            parent_id: Some(parent_id),
            project_id: project_id.clone(),
            model: "auto".to_string(),
            task_type: format!("{:?}", task_type),
        });

        info!(
            parent = %parent_id,
            agent = %agent_id,
            task_type = ?task_type,
            project = %project_id,
            "[SPAWN] Agent spawned."
        );
        Ok(agent_id)
    }

    /// Despacha una tarea al agente indicado.
    pub async fn dispatch(
        &self,
        agent_id: AgentId,
        task_description: String,
        scope_hints: Vec<String>,
    ) -> anyhow::Result<()> {
        let token_budget = {
            let tree = self.tree.read().await;
            tree.get(&agent_id)
                .map(|n| n.context_budget)
                .unwrap_or(8192)
        };

        let context = AgentContext {
            relevant_files: scope_hints,
            memory_snippets: Vec::new(),
            child_reports: Vec::new(),
            token_budget,
        };

        let msg = AgentMessage::Dispatch {
            task_description,
            context,
            reply_to: agent_id,
            deadline_ms: None,
        };

        self.send_to(agent_id, msg).await?;
        {
            let mut tree = self.tree.write().await;
            if let Some(n) = tree.get_mut(&agent_id) {
                n.set_state(AgentState::Running);
            }
        }
        self.emit_event(AgentEvent::StateChanged {
            agent_id,
            state: "Running".to_string(),
        });
        Ok(())
    }

    /// Envía una Query descendente (CORE-199).
    /// No genera trabajo — solo consulta información.
    pub async fn query(
        &self,
        target_id: AgentId,
        question: String,
        context_hint: Option<String>,
        reply_to: AgentId,
    ) -> anyhow::Result<QueryId> {
        let query_id = uuid::Uuid::new_v4();
        let msg = AgentMessage::Query {
            question,
            context_hint,
            reply_to,
            query_id,
        };
        self.send_to(target_id, msg).await?;
        Ok(query_id)
    }

    // --- Comunicación bottom-up: ask_user / answer_supervisor (CORE-263) ---

    /// Registra un oneshot channel para que el supervisor con `agent_id` pueda recibir
    /// la respuesta del usuario cuando éste responda via `answer_supervisor`.
    pub async fn register_user_reply(
        &self,
        agent_id: AgentId,
        tx: tokio::sync::oneshot::Sender<String>,
    ) {
        self.pending_user_replies.write().await.insert(agent_id, tx);
    }

    /// Recuerda el evento `SupervisorQuestion` de un agente para poder
    /// re-emitirlo (replay) cuando el usuario reconecte. Se limpia al responder,
    /// reanudar o expirar la pregunta.
    pub async fn set_pending_question(&self, agent_id: AgentId, question: AgentEvent) {
        self.pending_questions
            .write()
            .await
            .insert(agent_id, question);
    }

    /// Olvida la pregunta pendiente de un agente (respondida / reanudada / expirada).
    pub async fn clear_pending_question(&self, agent_id: &AgentId) {
        self.pending_questions.write().await.remove(agent_id);
    }

    /// Preguntas de supervisor sin responder que pertenecen al tenant dado.
    /// Usado por el WS de chat para re-mostrar el modal al reconectar.
    pub async fn pending_questions_for_tenant(&self, tenant_id: &str) -> Vec<AgentEvent> {
        let pending = self.pending_questions.read().await;
        if pending.is_empty() {
            return Vec::new();
        }
        let tree = self.tree.read().await;
        pending
            .iter()
            .filter_map(|(agent_id, evt)| {
                let same_tenant = tree
                    .get(agent_id)
                    .map(|n| n.tenant_id == tenant_id)
                    .unwrap_or(false);
                if same_tenant {
                    Some(evt.clone())
                } else {
                    None
                }
            })
            .collect()
    }

    /// CORE-FIX (security): whether a broadcast `AgentEvent` belongs to
    /// `tenant_id`, resolved by looking its agent up in the tree. The live
    /// AgentEvent broadcast is a single global channel shared by every WS
    /// connection, so without this check one tenant receives another tenant's
    /// supervisor questions, project names and report summaries. Events that
    /// can't be attributed to one agent (Restored / TreeSnapshot — not emitted
    /// on the live channel today) fail closed.
    pub async fn agent_event_belongs_to_tenant(&self, event: &AgentEvent, tenant_id: &str) -> bool {
        let agent_id = match event {
            AgentEvent::Spawned { agent_id, .. }
            | AgentEvent::StateChanged { agent_id, .. }
            | AgentEvent::Activity { agent_id, .. }
            | AgentEvent::Reported { agent_id, .. }
            | AgentEvent::Pruned { agent_id, .. }
            | AgentEvent::SupervisorQuestion { agent_id, .. }
            | AgentEvent::SupervisorResumed { agent_id, .. }
            | AgentEvent::SupervisorCompleted { agent_id, .. }
            | AgentEvent::SupervisorTimedOut { agent_id, .. }
            | AgentEvent::MissionProgress { agent_id, .. } => agent_id,
            AgentEvent::Restored { .. } | AgentEvent::TreeSnapshot { .. } => return false,
        };
        let tree = self.tree.read().await;
        tree.get(agent_id)
            .map(|n| n.tenant_id == tenant_id)
            .unwrap_or(false)
    }

    /// Entrega la respuesta del usuario al supervisor pausado. Retorna `true` si había
    /// un supervisor esperando, `false` si no hay ninguno registrado para ese agent_id.
    pub async fn answer_user_question(&self, agent_id: AgentId, answer: String) -> bool {
        // La pregunta ya no está pendiente — limpiamos el replay store.
        self.clear_pending_question(&agent_id).await;
        match self.pending_user_replies.write().await.remove(&agent_id) {
            Some(tx) => tx.send(answer).is_ok(),
            None => false,
        }
    }

    // --- CORE-FIX (A1): cancellation API ---

    /// Cancel a single agent by id. Wakes its `run_agent_loop` immediately so
    /// it exits the `tokio::select!` instead of waiting for AGENT_IDLE_TIMEOUT.
    /// Returns `true` if a token was found and cancelled, `false` if the
    /// agent doesn't exist or has already exited.
    pub async fn cancel_agent(&self, agent_id: &AgentId) -> bool {
        let tokens = self.cancel_tokens.read().await;
        match tokens.get(agent_id) {
            Some(token) => {
                token.cancel();
                true
            }
            None => false,
        }
    }

    /// Cancel every agent that belongs to `tenant_id`. Called by the WS chat
    /// handler when the user disconnects so we stop burning provider tokens
    /// on work the user is no longer watching. Returns how many agents were
    /// signalled.
    ///
    /// Filters by `AgentNode.tenant_id` (CORE-300). Agents created before
    /// tenant_id was tracked (i.e. with an empty tenant_id) are NOT touched
    /// unless `tenant_id` is also empty — protects against accidentally
    /// nuking legacy state on upgrade.
    pub async fn cancel_tenant_agents(&self, tenant_id: &str) -> usize {
        let target_ids: Vec<AgentId> = {
            let tree = self.tree.read().await;
            tree.all_nodes()
                .iter()
                .filter(|n| n.tenant_id == tenant_id)
                .map(|n| n.agent_id)
                .collect()
        };

        if target_ids.is_empty() {
            return 0;
        }

        let tokens = self.cancel_tokens.read().await;
        let mut cancelled = 0usize;
        for id in &target_ids {
            if let Some(token) = tokens.get(id) {
                token.cancel();
                cancelled += 1;
            }
        }
        if cancelled > 0 {
            info!(
                tenant = %tenant_id,
                count = cancelled,
                "AgentOrchestrator: cancelled tenant agents on disconnect"
            );
        }
        cancelled
    }

    // --- CORE-268: AgentEvent broadcast channel ---

    /// Registra el broadcast sender para emitir AgentEvents al WebSocket del tenant.
    pub fn set_event_channel(&self, tx: tokio::sync::broadcast::Sender<AgentEvent>) {
        if let Ok(mut guard) = self.event_tx.write() {
            *guard = Some(tx);
        }
    }

    /// Emite un AgentEvent al canal registrado. No-op si no hay canal configurado.
    pub fn emit_event(&self, event: AgentEvent) {
        if let Ok(guard) = self.event_tx.read() {
            if let Some(tx) = &*guard {
                let _ = tx.send(event);
            }
        }
    }

    // --- ProjectLedger (CORE-273) ---

    /// Agrega una entrada al ledger del proyecto al que pertenece el agente.
    /// Crea el ledger si no existe. Guarda inmediatamente en disco.
    pub async fn add_project_ledger_entry(
        &self,
        tenant_id: &str,
        agent_id: AgentId,
        content: String,
    ) -> anyhow::Result<()> {
        let (project_id, role_label) = {
            let tree = self.tree.read().await;
            let node = tree
                .get(&agent_id)
                .ok_or_else(|| anyhow::anyhow!("Agent {} not found in tree", agent_id))?;
            (
                node.project_id.clone(),
                node.role.display_name().to_string(),
            )
        };

        let mut ledger = self
            .persistence
            .load_ledger(tenant_id, &project_id)
            .unwrap_or(None)
            .unwrap_or_else(|| ProjectLedger::new(project_id.clone(), project_id.clone()));

        ledger.add_entry(content, agent_id.to_string(), role_label);
        self.persistence
            .save_ledger(tenant_id, &project_id, &ledger)?;
        Ok(())
    }

    // --- Modo degradado (CORE-237) ---

    /// Marca un agente como degradado (sin soporte de tool use).
    /// Loguea WARN y actualiza el nodo en el árbol.
    pub async fn mark_agent_degraded(&self, agent_id: &AgentId, model_name: &str) {
        warn!(
            agent = %agent_id,
            model = %model_name,
            "ollama model {} does not support tool use — degraded mode",
            model_name
        );
        let mut tree = self.tree.write().await;
        if let Some(node) = tree.get_mut(agent_id) {
            node.is_degraded = true;
        }
    }

    /// Retorna true si el agente está en modo degradado.
    pub async fn is_agent_degraded(&self, agent_id: &AgentId) -> bool {
        let tree = self.tree.read().await;
        tree.get(agent_id).map(|n| n.is_degraded).unwrap_or(false)
    }
}

pub(super) fn sanitize_role_label(raw: &str, max_chars: usize) -> String {
    let first_line = raw.lines().next().unwrap_or("").trim();
    let count = first_line.chars().count();
    if count <= max_chars {
        first_line.to_string()
    } else {
        let truncated: String = first_line
            .chars()
            .take(max_chars.saturating_sub(1))
            .collect();
        format!("{}…", truncated.trim_end())
    }
}

pub(super) fn are_scopes_similar(s1: &str, s2: &str) -> bool {
    let s1_clean = s1.to_lowercase();
    let s2_clean = s2.to_lowercase();
    if s1_clean == s2_clean || s1_clean.contains(&s2_clean) || s2_clean.contains(&s1_clean) {
        return true;
    }
    let w1: std::collections::HashSet<&str> = s1_clean
        .split_whitespace()
        .filter(|w| w.len() > 3)
        .collect();
    let w2: std::collections::HashSet<&str> = s2_clean
        .split_whitespace()
        .filter(|w| w.len() > 3)
        .collect();
    if !w1.is_empty() && !w2.is_empty() {
        let common = w1.intersection(&w2).count();
        let union = w1.union(&w2).count();
        let similarity = (common as f32) / (union as f32);
        similarity > 0.5
    } else {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sanitize_project_id_normal() {
        assert_eq!(sanitize_project_id("Aegis-Core"), "aegis-core");
    }

    #[test]
    fn test_sanitize_project_id_spaces() {
        assert_eq!(sanitize_project_id("Mi Proyecto"), "mi-proyecto");
    }

    #[test]
    fn test_sanitize_project_id_special_chars() {
        assert_eq!(sanitize_project_id("Proyecto 2025!"), "proyecto-2025");
    }

    #[test]
    fn test_sanitize_project_id_empty() {
        assert_eq!(sanitize_project_id(""), "");
    }

    #[test]
    fn test_sanitize_project_id_multiple_separators() {
        assert_eq!(sanitize_project_id("My  --  Project"), "my-project");
    }
}
