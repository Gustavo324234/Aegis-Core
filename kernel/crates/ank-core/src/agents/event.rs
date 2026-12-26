use crate::agents::node::{AgentId, AgentRole, ProjectId};
use serde::{Deserialize, Serialize};

/// Eventos emitidos por el AgentOrchestrator hacia la UI via WebSocket.
/// Stream separado del chat para no afectar la latencia de respuesta (ADR-CAA-008).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AgentEvent {
    /// Un nuevo agente fue spaweado.
    Spawned {
        agent_id: AgentId,
        role: AgentRole,
        parent_id: Option<AgentId>,
        project_id: ProjectId,
        model: String,
        task_type: String,
    },

    /// El estado de un agente cambió.
    StateChanged { agent_id: AgentId, state: String },

    /// Actividad observable de un agente (descripción en lenguaje natural).
    Activity {
        agent_id: AgentId,
        description: String,
    },

    /// Un agente generó un reporte (hacia arriba o síntesis final).
    Reported { agent_id: AgentId, summary: String },

    /// Un agente fue eliminado del árbol.
    Pruned { agent_id: AgentId },

    /// Un proyecto fue restaurado desde el filesystem (CORE-207).
    Restored {
        project_id: ProjectId,
        node_count: usize,
    },

    /// Snapshot completo del árbol actual (enviado al conectarse o bajo demanda).
    TreeSnapshot {
        nodes: Vec<crate::agents::orchestrator::AgentNodeSummary>,
    },

    // --- EPIC 50: Agent Inbox events (CORE-274) ---
    /// Un supervisor pausó su ejecución y necesita respuesta del usuario.
    SupervisorQuestion {
        agent_id: AgentId,
        project_name: String,
        question: String,
        context: Option<String>,
        timestamp: chrono::DateTime<chrono::Utc>,
    },

    /// Un supervisor fue reactivado tras recibir respuesta del usuario.
    SupervisorResumed { agent_id: AgentId },

    /// Un supervisor completó su tarea satisfactoriamente.
    SupervisorCompleted {
        agent_id: AgentId,
        project_name: String,
        summary: String,
    },

    /// Un supervisor agotó el timeout esperando respuesta del usuario.
    SupervisorTimedOut {
        agent_id: AgentId,
        project_name: String,
    },

    /// Live progress update for the Supervisor -> Worker -> Verifier -> Reviewer pipeline.
    MissionProgress {
        agent_id: AgentId,
        project_id: ProjectId,
        stage: String,
        title: String,
        detail: String,
        worker_engine: Option<String>,
        attempt: u32,
        max_attempts: u32,
        pr_url: Option<String>,
    },
}
