use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ModelPreference {
    LocalOnly,
    CloudOnly,
    HybridSmart,
}

impl std::str::FromStr for ModelPreference {
    type Err = ();
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "LocalOnly" => Ok(ModelPreference::LocalOnly),
            "CloudOnly" => Ok(ModelPreference::CloudOnly),
            "HybridSmart" => Ok(ModelPreference::HybridSmart),
            _ => Ok(ModelPreference::HybridSmart),
        }
    }
}

impl ModelPreference {
    /// Determina si la tarea es lo suficientemente compleja como para requerir
    /// un Hardware Tier superior (> 1).
    pub fn is_complex(&self) -> bool {
        match self {
            ModelPreference::CloudOnly => true,
            ModelPreference::HybridSmart => true,
            ModelPreference::LocalOnly => false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum TaskType {
    #[default]
    Chat,
    Code,
    Planning,
    Analysis,
    Summarization,
    Extraction,
    Creative,
    Local,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum RoutingPolicy {
    #[default]
    Balanced,
    CostOptimized,
    QualityOptimized,
    LatencyOptimized,
}

/// Conversational depth classification for Chat Agent (Level 0) turns (CORE-409).
/// Allows CMR v4 to keep greetings/errands fast and cheap (`Quick`) while
/// escalating analytical, comparative, or strategic questions (`DeepReasoning`)
/// to high-capability models without losing `agent_id = None` chat flow.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum ChatComplexity {
    Quick,
    #[default]
    Standard,
    DeepReasoning,
}

/// Deterministically classifies the cognitive depth of a chat prompt (0 tokens).
pub fn infer_chat_complexity(prompt: &str) -> ChatComplexity {
    let trimmed = prompt.trim();
    if trimmed.is_empty() {
        return ChatComplexity::Quick;
    }

    let lower = trimmed.to_lowercase();
    let deep_signals: &[&str] = &[
        "analiza",
        "analizá",
        "analyze",
        "compara",
        "compará",
        "compare",
        "pros y contras",
        "trade-off",
        "tradeoff",
        "ventajas",
        "desventajas",
        "estrategia",
        "strategy",
        "arquitectura",
        "architecture",
        "planific",
        "roadmap",
        "explica en detalle",
        "explicá en detalle",
        "detailed explanation",
        "en profundidad",
        "paso a paso",
        "por qué",
        "¿por qué",
        "why ",
        "cómo funciona",
        "como funciona",
        "how does",
        "evaluá",
        "evalua",
        "optimiz",
        "diagnóstico",
        "diagnostico",
        "hipótesis",
        "hipotesis",
        "diseña",
        "diseñá",
        " vs ",
        "largo plazo",
        "inversi",
        "diferencia entre",
        "cuál conviene",
        "cual conviene",
    ];

    let has_deep_signal = deep_signals.iter().any(|s| lower.contains(s));
    let char_count = trimmed.chars().count();
    let multi_question = trimmed.matches('?').count() >= 2;
    let has_code_block = trimmed.contains("```");

    if has_deep_signal || char_count > 280 || multi_question || has_code_block {
        return ChatComplexity::DeepReasoning;
    }

    if char_count <= 60 {
        return ChatComplexity::Quick;
    }

    ChatComplexity::Standard
}

/// Heuristically infer the cognitive nature of a user prompt so the router
/// can pick a model whose `task_scores` actually match what's being asked.
///
/// Without this, every WebSocket-originated PCB defaults to `TaskType::Chat`
/// and the CMR ranks candidates only against `task_scores.chat` — so a
/// coding question can end up routed to a chat-tuned cheap model even when
/// a strong coding model is available.
pub fn infer_task_type(prompt: &str) -> TaskType {
    let lower = prompt.to_lowercase();

    let code_signals: &[&str] = &[
        "```",
        "fn ",
        "def ",
        "function ",
        "import ",
        "class ",
        "let ",
        "const ",
        "var ",
        "=>",
        "bug",
        "stack trace",
        "error:",
        "exception",
        "compilá",
        "compila",
        "compile",
        "implementá",
        "implementa",
        "implement",
        "refactor",
        "refactorizá",
        "código",
        "code",
        "función",
        "function",
        "method",
        "método",
        "endpoint",
        "api",
        "regex",
        "sql",
        "typescript",
        "javascript",
        "python",
        "rust",
        "golang",
        // CORE-FIX: smoke test had "clones este repositorio" classified as
        // Chat. Add vocabulary for repo / git operations and build/test verbs.
        "clone",
        "clonar",
        "clones",
        "clona",
        "cloná",
        "repo",
        "repositorio",
        "repository",
        "github",
        "gitlab",
        "bitbucket",
        "git ",
        "branch",
        "rama",
        "commit",
        "merge",
        "pull request",
        "cargo",
        "clippy",
        ".rs",
        ".ts",
        ".tsx",
        ".py",
        "build",
        "buildea",
        "test ",
        "testea",
        "testeá",
        "unit test",
        "integration test",
        "debug",
        "debugea",
        "debugeá",
        "trace",
    ];
    let analysis_signals: &[&str] = &[
        "analiza",
        "analizá",
        "analyze",
        "compare",
        "compará",
        "diferencia",
        "¿por qué",
        "por que",
        "why",
        "explica",
        "explicá",
        "explain",
        "cuál es mejor",
        "trade-off",
        "tradeoff",
        "pros y contras",
        // CORE-FIX: "what is X / how does X work" patterns.
        "qué hace",
        "que hace",
        "what does",
        "how does",
        "como funciona",
        "cómo funciona",
        "describe",
        "describí",
        "resumí",
        "summarise",
        "summarize",
    ];
    let planning_signals: &[&str] = &[
        "plan",
        "planeá",
        "planea",
        "roadmap",
        "pasos",
        "steps",
        "cómo hacer",
        "how to",
        "estrategia",
        "strategy",
        "prioridad",
        "priorities",
        "design ",
        "diseñá",
        "diseña",
        "arquitectura",
        "architecture",
        "decide entre",
        // CORE-FIX: "let's work on / project / next step" patterns and the
        // common "necesito que / ayudame" framings users actually type.
        "trabajemos",
        "trabajar con",
        "trabajar en",
        "let's work",
        "vamos a trabajar",
        "proyecto",
        "project ",
        "ayudame con",
        "ayudame a",
        "necesito que",
        "podés ayudarme",
        "qué sigue",
        "próximo paso",
        "siguiente paso",
        "next step",
    ];
    let creative_signals: &[&str] = &[
        "escribime",
        "escribí",
        "escribe",
        "redactá",
        "redacta",
        "write me",
        "compose",
        "compón",
        "poema",
        "poem",
        "historia",
        "story",
        "guión",
        "guion",
        "carta",
        "letter",
        "email para",
        "mail para",
        "ideas para",
        "creative",
        "brainstorm",
        "imaginá",
        "imagina",
    ];

    let score =
        |signals: &[&str]| -> usize { signals.iter().filter(|s| lower.contains(*s)).count() };

    let code = score(code_signals);
    let analysis = score(analysis_signals);
    let planning = score(planning_signals);
    let creative = score(creative_signals);

    let max = code.max(analysis).max(planning).max(creative);
    if max == 0 {
        return TaskType::Chat;
    }
    if max == code {
        TaskType::Code
    } else if max == planning {
        TaskType::Planning
    } else if max == analysis {
        TaskType::Analysis
    } else {
        TaskType::Creative
    }
}

/// CORE-154: Role of a process within the multi-agent hierarchy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ProcessRole {
    #[default]
    Standalone,
    Supervisor,
    Worker,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
pub enum ProcessState {
    New,
    Ready,
    Running,
    WaitingSyscall,
    /// CORE-154: Supervisor suspended until all spawned workers report back.
    WaitingWorkers,
    /// CORE-376: Suspended awaiting tool call execution or results.
    WaitingToolCall,
    Completed,
    Failed,
    Preempted,
}

/// CORE-376: Definición canónica de una herramienta para el router cognitivo y agentes.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ToolDefinition {
    pub name: String,
    pub description: String,
    pub parameters: serde_json::Value,
}

impl ToolDefinition {
    pub fn new(
        name: impl Into<String>,
        description: impl Into<String>,
        parameters: serde_json::Value,
    ) -> Self {
        Self {
            name: name.into(),
            description: description.into(),
            parameters,
        }
    }
}

/// CORE-376: Llamada estructurada a una herramienta emitida por un modelo cognitivo.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: serde_json::Value,
}

impl ToolCall {
    pub fn new(
        id: impl Into<String>,
        name: impl Into<String>,
        arguments: serde_json::Value,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            arguments,
        }
    }

    pub fn to_record(&self) -> crate::chal::ToolCallRecord {
        crate::chal::ToolCallRecord {
            id: self.id.clone(),
            type_: "function".to_string(),
            function: crate::chal::FunctionCallRecord {
                name: self.name.clone(),
                arguments: if self.arguments.is_string() {
                    self.arguments.as_str().unwrap_or_default().to_string()
                } else {
                    self.arguments.to_string()
                },
            },
        }
    }

    pub fn from_record(record: &crate::chal::ToolCallRecord) -> Self {
        let args = serde_json::from_str(&record.function.arguments)
            .unwrap_or_else(|_| serde_json::Value::String(record.function.arguments.clone()));
        Self {
            id: record.id.clone(),
            name: record.function.name.clone(),
            arguments: args,
        }
    }
}

/// CORE-376: Resultado de la ejecución de una herramienta.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ToolResult {
    pub call_id: String,
    pub content: String,
    pub is_error: bool,
}

impl ToolResult {
    pub fn success(call_id: impl Into<String>, content: impl Into<String>) -> Self {
        Self {
            call_id: call_id.into(),
            content: content.into(),
            is_error: false,
        }
    }

    pub fn error(call_id: impl Into<String>, error_message: impl Into<String>) -> Self {
        Self {
            call_id: call_id.into(),
            content: error_message.into(),
            is_error: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProgramCounter {
    pub dag_id: String,
    pub current_node: String,
    pub total_nodes: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MemoryPointers {
    pub l1_instruction: String,
    pub l2_context_refs: Vec<String>,
    pub swap_refs: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Registers {
    pub accumulator: String,
    pub temp_vars: HashMap<String, String>,
    pub sys_error_traceback: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ExecutionMetrics {
    pub tokens_consumed: u64,
    pub cycles_executed: u32,
    pub max_cycles_allowed: u32,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct PCB {
    pub pid: String,
    pub parent_pid: Option<String>,
    pub process_name: String,
    pub created_at: DateTime<Utc>,
    pub state: ProcessState,
    pub priority: u32,
    pub program_counter: ProgramCounter,
    pub memory_pointers: MemoryPointers,
    pub registers: Registers,
    pub execution_metrics: ExecutionMetrics,
    pub model_pref: ModelPreference,
    #[serde(default)]
    pub task_type: TaskType,
    #[serde(default)]
    pub chat_complexity: ChatComplexity,
    #[serde(default)]
    pub routing_policy: RoutingPolicy,
    /// Archivos o contenido empaquetado para migración (Teleportación)
    #[serde(default)]
    pub inlined_context: HashMap<String, String>,
    /// CORE-154: Supervisor, Worker, or Standalone.
    #[serde(default)]
    pub role: ProcessRole,
    // --- Multi-Tenant & Zero-Knowledge ---
    #[serde(default)]
    pub tenant_id: Option<String>,
    #[serde(default)]
    pub public_id: Option<String>, // Added for secure logging (ANK-2410)
    #[serde(default)]
    pub session_key: Option<String>, // Sensitive: Avoid logging this!
    #[serde(default)]
    pub teleport_token: Option<String>, // OTP for secure node-to-node migration

    #[serde(skip)]
    pub cancel_token: CancellationToken,

    /// CORE-160 (Epic 43): Si este PCB corresponde a un agente en el árbol jerárquico,
    /// aquí está su AgentId (= uuid::Uuid). None para procesos cognitivos normales.
    #[serde(default)]
    pub agent_id: Option<uuid::Uuid>,

    /// CORE-260: Historial de mensajes de la sesión actual (máx. 20).
    #[serde(default)]
    pub message_history: Vec<crate::chal::ChatMessage>,

    /// CORE-299: Override directo del modelo, bypasea el CMR si está presente.
    #[serde(default)]
    pub model_override: Option<String>,

    /// CORE-327: identidad estable de la conversación que originó este PCB
    /// (un UUID por conexión WebSocket de chat). El sticky cache del CMR la
    /// usa para que dos conversaciones paralelas del mismo tenant no se
    /// pisen la decisión de modelo. None para procesos no conversacionales
    /// (agentes, tareas internas) — esos siguen con la clave por tenant.
    #[serde(default)]
    pub conversation_id: Option<String>,

    /// CORE-376: Llamadas a herramientas pendientes de ejecución.
    #[serde(default)]
    pub pending_tool_calls: Vec<ToolCall>,

    /// CORE-439: Indica que el turno actual contiene imágenes y requiere un modelo con `supports_vision`.
    #[serde(default)]
    pub requires_vision: bool,

    /// CORE-439: Imágenes adjuntas del turno actual para inyectar en `ChatMessage` al construir el prompt.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending_images: Vec<crate::chal::ImageAttachment>,

    /// Whether the originating authenticated principal is a server master/owner.
    /// Defaults to `false` (fail-closed) so non-master tenants stay confined to
    /// their isolated workspace and restricted command policy.
    #[serde(default)]
    pub is_master: bool,
}

use std::cmp::Ordering;

/// Wrapper para usar PCB en BinaryHeap con ordering por prioridad.
/// PCB en sí no implementa Ord/PartialOrd porque CancellationToken no lo hace.
#[derive(Clone)]
pub struct PcbByPriority(pub PCB);

impl Ord for PcbByPriority {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0
            .priority
            .cmp(&other.0.priority)
            .then_with(|| self.0.created_at.cmp(&other.0.created_at).reverse())
    }
}

impl PartialOrd for PcbByPriority {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(Ord::cmp(self, other))
    }
}

impl PartialEq for PcbByPriority {
    fn eq(&self, other: &Self) -> bool {
        self.0.priority == other.0.priority && self.0.created_at == other.0.created_at
    }
}

impl Eq for PcbByPriority {}

impl std::fmt::Debug for PCB {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PCB")
            .field("pid", &self.pid)
            .field("tenant_id", &"***REDACTED***")
            .field("public_id", &self.public_id)
            .field(
                "session_key",
                &self.session_key.as_ref().map(|_| "***REDACTED***"),
            )
            .field(
                "teleport_token",
                &self.teleport_token.as_ref().map(|_| "***REDACTED***"),
            )
            .field("state", &self.state)
            .field("priority", &self.priority)
            .field("process_name", &self.process_name)
            .finish()
    }
}

impl PCB {
    pub fn new(name: String, priority: u32, l1_prompt: String) -> Self {
        let chat_complexity = infer_chat_complexity(&l1_prompt);
        Self {
            pid: format!("proc_{}", &Uuid::new_v4().to_string()[..8]),
            parent_pid: None,
            process_name: name,
            created_at: Utc::now(),
            state: ProcessState::New,
            priority,
            program_counter: ProgramCounter {
                dag_id: "pending".to_string(),
                current_node: "start".to_string(),
                total_nodes: 0,
            },
            memory_pointers: MemoryPointers {
                l1_instruction: l1_prompt,
                l2_context_refs: Vec::new(),
                swap_refs: Vec::new(),
            },
            registers: Registers {
                accumulator: String::new(),
                temp_vars: HashMap::new(),
                sys_error_traceback: None,
            },
            execution_metrics: ExecutionMetrics {
                tokens_consumed: 0,
                cycles_executed: 0,
                max_cycles_allowed: 15,
            },
            model_pref: ModelPreference::HybridSmart,
            task_type: TaskType::default(),
            chat_complexity,
            routing_policy: RoutingPolicy::default(),
            inlined_context: HashMap::new(),
            role: ProcessRole::Standalone,
            tenant_id: None,
            public_id: None,
            session_key: None,
            teleport_token: None,
            cancel_token: CancellationToken::new(),
            agent_id: None,
            message_history: Vec::new(),
            model_override: None,
            conversation_id: None,
            pending_tool_calls: Vec::new(),
            requires_vision: false,
            pending_images: Vec::new(),
            is_master: false,
        }
    }

    /// CORE-376: Pausa el proceso esperando la resolución de llamadas a herramientas.
    pub fn pause_for_tool_calls(&mut self, calls: Vec<ToolCall>) {
        self.pending_tool_calls = calls;
        self.state = ProcessState::WaitingToolCall;
    }

    /// CORE-376: Reanuda el proceso tras recibir los resultados de las herramientas.
    pub fn resume_with_tool_results(&mut self, results: &[ToolResult]) {
        for res in results {
            self.registers
                .temp_vars
                .insert(format!("tool_result_{}", res.call_id), res.content.clone());
        }
        self.pending_tool_calls.clear();
        self.state = ProcessState::Ready;
    }

    pub fn to_json(&self) -> anyhow::Result<String> {
        Ok(serde_json::to_string(self)?)
    }

    pub fn from_json(json: &str) -> anyhow::Result<Self> {
        Ok(serde_json::from_str(json)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::Context;

    #[test]
    fn test_pcb_creation_and_state_change() {
        let name = "TestProcess".to_string();
        let mut pcb = PCB::new(name.clone(), 5, "Prompt".to_string());

        assert_eq!(pcb.process_name, name);
        assert_eq!(pcb.state, ProcessState::New);
        assert_eq!(pcb.priority, 5);
        assert!(pcb.pid.starts_with("proc_"));

        pcb.state = ProcessState::WaitingSyscall;
        assert_eq!(pcb.state, ProcessState::WaitingSyscall);

        assert_eq!(pcb.priority, 5);
        assert_eq!(pcb.process_name, name);
    }

    #[test]
    fn test_pcb_serialization() -> anyhow::Result<()> {
        let pcb = PCB::new("SerializeTest".to_string(), 10, "prompt".to_string());
        let json = pcb.to_json().context("Failed to serialize")?;

        let deserialized: PCB = PCB::from_json(&json).context("Failed to deserialize")?;
        assert_eq!(pcb.pid, deserialized.pid);
        assert_eq!(pcb.priority, deserialized.priority);
        assert_eq!(
            pcb.memory_pointers.l1_instruction,
            deserialized.memory_pointers.l1_instruction
        );
        Ok(())
    }

    #[test]
    fn test_pcb_ordering() {
        let pcb_low = PCB::new("Low".to_string(), 1, "low".to_string());
        let pcb_high = PCB::new("High".to_string(), 10, "high".to_string());

        // PcbByPriority implementa Ord para BinaryHeap — prioridad 10 > prioridad 1.
        assert!(PcbByPriority(pcb_high) > PcbByPriority(pcb_low));
    }

    #[test]
    fn test_infer_task_type_code() {
        assert_eq!(
            infer_task_type("hay un bug en mi función fn foo()"),
            TaskType::Code
        );
        assert_eq!(
            infer_task_type("implementá un endpoint de login"),
            TaskType::Code
        );
        assert_eq!(infer_task_type("```rust\nfn main(){}\n```"), TaskType::Code);
    }

    #[test]
    fn test_infer_task_type_analysis() {
        assert_eq!(infer_task_type("¿por qué falla esto?"), TaskType::Analysis);
        assert_eq!(infer_task_type("compará A vs B"), TaskType::Analysis);
    }

    #[test]
    fn test_infer_task_type_planning() {
        assert_eq!(
            infer_task_type("hacé un roadmap para migrar la base de datos"),
            TaskType::Planning
        );
        assert_eq!(
            infer_task_type("design un sistema de cola"),
            TaskType::Planning
        );
    }

    #[test]
    fn test_infer_task_type_creative() {
        assert_eq!(
            infer_task_type("escribime una historia corta"),
            TaskType::Creative
        );
    }

    #[test]
    fn test_infer_task_type_chat_default() {
        assert_eq!(infer_task_type("hola"), TaskType::Chat);
        assert_eq!(infer_task_type("qué hora es"), TaskType::Chat);
        assert_eq!(infer_task_type(""), TaskType::Chat);
    }

    /// CORE-FIX: the smoke test caught these specific phrases classifying as
    /// Chat when they should have been a real task type. Lock them in.
    /// (Note: "clones este repositorio" has many code signals — clone, repo,
    /// repositorio, github — so Code is the correct call; the user is asking
    /// for a git operation. The follow-up "¿cómo va el estado del proyecto?"
    /// IS planning and tests that case.)
    #[test]
    fn test_infer_task_type_smoke_test_regressions() {
        // git clone request → Code (clone IS a code/git verb).
        assert_eq!(
            infer_task_type(
                "necesito que clones este repositorio y trabajemos con el: \
                 https://github.com/Gustavo324234/Aegis-Core"
            ),
            TaskType::Code,
            "git clone phrase must be Code, not Chat"
        );
        // Asking about project status → planning (current state of project).
        assert_eq!(
            infer_task_type("¿Cómo va el estado del proyecto?"),
            TaskType::Planning,
            "project status questions must be Planning, not Chat"
        );
        // "Necesito que" requests without code/git verbs → planning.
        assert_eq!(
            infer_task_type("necesito que me ayudes con esto"),
            TaskType::Planning
        );
        // Generic "describe X" → analysis.
        assert_eq!(
            infer_task_type("describe cómo funciona el router"),
            TaskType::Analysis
        );
        // Build / test verbs → code.
        assert_eq!(
            infer_task_type("buildea el proyecto y corré los tests"),
            TaskType::Code
        );
        // Sanity: short conversational stays Chat.
        assert_eq!(infer_task_type("dale, gracias!"), TaskType::Chat);
    }

    #[test]
    fn test_pcb_deserialization_compatibility() -> anyhow::Result<()> {
        let json = r#"{
            "pid": "proc_old",
            "process_name": "OldProc",
            "created_at": "2026-03-27T00:00:00Z",
            "state": "New",
            "priority": 5,
            "program_counter": {
                "dag_id": "dag-1",
                "current_node": "start",
                "total_nodes": 10
            },
            "memory_pointers": {
                "l1_instruction": "prompt",
                "l2_context_refs": [],
                "swap_refs": []
            },
            "registers": {
                "accumulator": "",
                "temp_vars": {}
            },
            "execution_metrics": {
                "tokens_consumed": 0,
                "cycles_executed": 0,
                "max_cycles_allowed": 15
            },
            "model_pref": "HybridSmart",
            "inlined_context": {}
        }"#;

        let pcb: PCB = serde_json::from_str(json).context("Failed to deserialize old PCB")?;
        assert_eq!(pcb.pid, "proc_old");
        assert_eq!(pcb.task_type, TaskType::Chat);
        assert_eq!(pcb.public_id, None);
        assert!(pcb.pending_tool_calls.is_empty());
        Ok(())
    }

    #[test]
    fn test_core_376_tool_call_lifecycle() {
        let mut pcb = PCB::new("ToolProc".to_string(), 10, "Run tools".to_string());
        assert_eq!(pcb.state, ProcessState::New);

        let call = ToolCall::new(
            "call_001",
            "read_file",
            serde_json::json!({"path": "src/main.rs"}),
        );
        let record = call.to_record();
        assert_eq!(record.id, "call_001");
        assert_eq!(record.function.name, "read_file");

        let from_rec = ToolCall::from_record(&record);
        assert_eq!(from_rec.id, call.id);
        assert_eq!(from_rec.name, call.name);

        // Pause for tools
        pcb.pause_for_tool_calls(vec![call]);
        assert_eq!(pcb.state, ProcessState::WaitingToolCall);
        assert_eq!(pcb.pending_tool_calls.len(), 1);

        // Resume with tool results
        let results = vec![ToolResult::success("call_001", "fn main() {}")];
        pcb.resume_with_tool_results(&results);
        assert_eq!(pcb.state, ProcessState::Ready);
        assert!(pcb.pending_tool_calls.is_empty());
        assert_eq!(
            pcb.registers.temp_vars.get("tool_result_call_001"),
            Some(&"fn main() {}".to_string())
        );
    }
}
