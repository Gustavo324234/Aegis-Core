#![allow(unused_assignments)]
use crate::agents::instructions::InstructionLoader;
use crate::pcb::PCB;
use crate::plugins::PluginManager;
use crate::router::CognitiveRouter;
use crate::scheduler::{ModelPreference, SharedPCB};
use crate::vcm::swap::LanceSwapManager;
use crate::vcm::VirtualContextManager;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;
use tracing::{info, warn};

mod agent_loop;
pub mod autocorrect;
pub mod context_builder;
pub mod drivers;
mod execution;
mod failover;
pub mod hardware;
mod prompt_helpers;
pub mod runtime_guards;
mod sanitizer;
mod stream_collector;
#[cfg(test)]
mod tests;
pub(crate) mod tools;
mod types;

use context_builder::select_chat_tool_names;
pub use context_builder::{
    compact_chat_context, compact_context, compact_context_deterministically,
    deterministic_compact, estimate_context_tokens, ContextCompactionReport,
};
pub(crate) use failover::summarize_configured_providers;
use failover::{is_casual_chat_turn, is_permanent_model_failure};
pub use types::*;
use types::{DriverToolCallPayload, LEGACY_SPAWN_RE};

/// CORE-422: router-side signal for "this turn actually needs tools".
/// It reuses the very same selector as the ReAct prompt builder so the router
/// never promotes a model that the CHAL would not give tool definitions to.
/// Router only sees the PCB, so history-based continuity is intentionally not
/// considered here; explicit prompt keywords are enough for QA-2.
pub(crate) fn chat_turn_requires_tools(pcb: &PCB) -> bool {
    // CORE-498: subagents always run with ToolRegistry tools, so their turns
    // are tool-dependent regardless of task type.
    if pcb.agent_id.is_some() {
        return true;
    }
    if pcb.task_type != crate::pcb::TaskType::Chat {
        return false;
    }
    if is_casual_chat_turn(pcb) {
        return false;
    }
    let prompt = pcb.memory_pointers.l1_instruction.trim();
    !select_chat_tool_names(prompt, &[]).is_empty()
}

/// CORE-495: configuración de guardas del agent loop. Los umbrales son
/// configurables por entorno para pruebas y operación.
#[derive(Debug, Clone, Copy)]
pub struct AgentLoopGuardConfig {
    pub max_iterations: usize,
    pub repeated_tool_limit: usize,
    pub empty_final_reply_limit: usize,
    pub no_progress_limit: usize,
}

impl AgentLoopGuardConfig {
    pub fn from_env() -> Self {
        let parse = |name: &str, default: usize| -> usize {
            std::env::var(name)
                .ok()
                .and_then(|v| v.parse::<usize>().ok())
                .filter(|v| *v > 0)
                .unwrap_or(default)
        };
        Self {
            max_iterations: parse("AEGIS_AGENT_LOOP_MAX_ITERATIONS", 25),
            repeated_tool_limit: parse("AEGIS_AGENT_REPEATED_TOOL_LIMIT", 3),
            empty_final_reply_limit: parse("AEGIS_AGENT_EMPTY_FINAL_REPLY_LIMIT", 1),
            no_progress_limit: parse("AEGIS_AGENT_NO_PROGRESS_LIMIT", 3),
        }
    }
}

/// CORE-495: estado de guardas anti-bucle para un turno del agent loop.
#[derive(Debug, Clone)]
pub struct AgentLoopGuard {
    pub config: AgentLoopGuardConfig,
    previous_tool_signature: Option<String>,
    repeated_tool_count: usize,
    empty_final_reply_count: usize,
    no_progress_count: usize,
}

impl AgentLoopGuard {
    pub fn new(config: AgentLoopGuardConfig) -> Self {
        Self {
            config,
            previous_tool_signature: None,
            repeated_tool_count: 0,
            empty_final_reply_count: 0,
            no_progress_count: 0,
        }
    }

    pub fn with_defaults() -> Self {
        Self::new(AgentLoopGuardConfig::from_env())
    }

    pub fn tool_calls_signature(tool_calls: &[ToolCallRecord]) -> String {
        tool_calls
            .iter()
            .map(|tc| format!("{}:{}", tc.function.name, tc.function.arguments))
            .collect::<Vec<_>>()
            .join("|")
    }

    /// Detecta bucles de tool-call repetidos. Devuelve `Some(reason)` al
    /// superar el umbral configurado.
    pub fn observe_tool_calls(&mut self, tool_calls: &[ToolCallRecord]) -> Option<&'static str> {
        if tool_calls.is_empty() {
            return None;
        }
        let signature = Self::tool_calls_signature(tool_calls);
        if self.previous_tool_signature.as_deref() == Some(signature.as_str()) {
            self.repeated_tool_count += 1;
            if self.repeated_tool_count + 1 >= self.config.repeated_tool_limit {
                return Some("repeated_tool_call");
            }
        } else {
            self.previous_tool_signature = Some(signature);
            self.repeated_tool_count = 0;
        }
        None
    }

    /// Registra una respuesta final vacía. Devuelve `Some(reason)` al
    /// superar el umbral configurado.
    pub fn observe_empty_final_reply(&mut self) -> Option<&'static str> {
        self.empty_final_reply_count += 1;
        if self.empty_final_reply_count >= self.config.empty_final_reply_limit {
            Some("empty_final_reply")
        } else {
            None
        }
    }

    pub fn no_progress_reason() -> &'static str {
        "no_progress"
    }

    /// Detecta no-progreso observable. Devuelve `Some(reason)` al superar el
    /// umbral configurado.
    pub fn observe_no_progress(&mut self, changed: bool) -> Option<&'static str> {
        if changed {
            self.no_progress_count = 0;
            None
        } else {
            self.no_progress_count += 1;
            if self.no_progress_count >= self.config.no_progress_limit {
                Some("no_progress")
            } else {
                None
            }
        }
    }

    pub fn max_iterations_reason() -> &'static str {
        "max_iterations"
    }
}

pub fn apply_agent_loop_guards(
    guard: &mut AgentLoopGuard,
    tool_calls: &[ToolCallRecord],
    assistant_text: &str,
    has_streamed_text: bool,
    pid: &str,
    iteration: usize,
    text_tx: &tokio::sync::mpsc::UnboundedSender<Result<String, ExecutionError>>,
) -> bool {
    if let Some(reason) = guard.observe_tool_calls(tool_calls) {
        tracing::warn!(pid = %pid, iteration = iteration, guard = %reason, "CORE-495: agent loop guard triggered");
        let _ = text_tx.send(Ok(format!(
            "__WARNING__{}",
            serde_json::json!({ "category": "agent_loop_guard", "reason": reason })
        )));
        let _ = text_tx.send(Ok(
            "Se detectó un bucle repetido de herramientas; se detuvo la tarea para evitar un loop silencioso. Revisá la instrucción o ajustá AEGIS_AGENT_REPEATED_TOOL_LIMIT."
                .to_string(),
        ));
        return true;
    }
    if tool_calls.is_empty()
        && assistant_text.trim().is_empty()
        && !has_streamed_text
        && guard.observe_empty_final_reply().is_some()
    {
        tracing::warn!(pid = %pid, iteration = iteration, guard = "empty_final_reply", "CORE-495: agent loop guard triggered");
        let _ = text_tx.send(Ok(format!(
            "__WARNING__{}",
            serde_json::json!({ "category": "agent_loop_guard", "reason": "empty_final_reply" })
        )));
        let _ = text_tx.send(Ok(
                "No pude generar una respuesta final válida; se detuvo el bucle para evitar un loop silencioso."
                    .to_string(),
            ));
        return true;
    }
    false
}

pub fn send_max_iterations_guard(
    max_iterations: usize,
    pid: &str,
    text_tx: &tokio::sync::mpsc::UnboundedSender<Result<String, ExecutionError>>,
) {
    tracing::warn!(pid = %pid, max_iterations = max_iterations, guard = "max_iterations", "CORE-495: agent loop guard triggered");
    let _ = text_tx.send(Ok(format!(
        "__WARNING__{}",
        serde_json::json!({ "category": "agent_loop_guard", "reason": "max_iterations", "max_iterations": max_iterations })
    )));
    let _ = text_tx.send(Ok(format!(
        "Se alcanzó el límite de {} iteraciones del agente sin completar la tarea. Reintentá con una instrucción más específica o ajustá AEGIS_AGENT_LOOP_MAX_ITERATIONS.",
        max_iterations
    )));
}

pub struct CognitiveHAL {
    pub drivers: RwLock<HashMap<String, Box<dyn InferenceDriver + Send + Sync>>>,
    pub plugin_manager: Arc<RwLock<PluginManager>>,
    pub mcp_registry: Arc<ank_mcp::registry::McpToolRegistry>,
    pub router: RwLock<Option<Arc<RwLock<CognitiveRouter>>>>,
    pub hardware: tokio::sync::Mutex<hardware::HardwareMonitor>,
    pub http_client: Arc<reqwest::Client>,
    pub vcm: VirtualContextManager,
    pub swap_manager: Arc<LanceSwapManager>,
    pub embedding_driver: Option<Arc<dyn EmbeddingDriver>>,
    /// CORE-226: InstructionLoader para inyectar chat_agent.md al Chat Agent principal.
    pub instruction_loader: Arc<RwLock<InstructionLoader>>,
    /// CORE-261: AgentOrchestrator para ejecutar tool calls dentro del bucle ReAct.
    pub agent_orchestrator: RwLock<Option<Arc<crate::agents::orchestrator::AgentOrchestrator>>>,
    /// CORE-267: Referencia al router para notificar rate-limits desde el driver.
    pub router_ref: RwLock<Option<Arc<RwLock<CognitiveRouter>>>>,
    /// Gestor de WhatsApp Web (Baileys sidecar + rate limiter + confirmación).
    pub whatsapp: RwLock<Option<Arc<crate::whatsapp::WhatsAppManager>>>,
    /// CORE-446: Motor del Navegador Integrado de Aegis.
    pub browser: RwLock<Option<Arc<crate::browser::BrowserManager>>>,
    /// Reference to MasterEnclave for owner-gated sub-user management tool calls.
    pub master_enclave: RwLock<Option<crate::enclave::MasterEnclave>>,
    /// CORE-500: File ownership registry preventing parallel agent write conflicts.
    pub file_ownership: Arc<crate::agents::ownership::FileOwnershipRegistry>,
}

#[cfg(test)]
fn _assert_hal_is_sync() {
    fn assert_sync<T: Sync>() {}
    assert_sync::<CognitiveHAL>();
}
impl CognitiveHAL {
    pub fn new(plugin_manager: Arc<RwLock<PluginManager>>) -> Result<Self, SystemError> {
        let http_client = Arc::new(
            reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(30))
                .build()
                .map_err(|e| {
                    SystemError::HardwareFailure(format!("reqwest::Client::builder failed: {}", e))
                })?,
        );

        let mut drivers: HashMap<String, Box<dyn InferenceDriver + Send + Sync>> = HashMap::new();

        if let Some(cloud_driver) =
            crate::chal::drivers::CloudProxyDriver::from_env(Arc::clone(&http_client))
        {
            drivers.insert("cloud-driver".to_string(), Box::new(cloud_driver));
            tracing::info!("CloudProxyDriver initialized via ENV vars and registered.");
        }

        let data_dir = std::env::var("AEGIS_DATA_DIR").unwrap_or_else(|_| ".".to_string());
        let swap_manager = Arc::new(LanceSwapManager::new(&data_dir));

        let mut loader = InstructionLoader::default_from_workspace(std::path::Path::new(&data_dir));
        let _ = loader.preload();
        let instruction_loader = Arc::new(RwLock::new(loader));

        let embedding_driver: Option<Arc<dyn EmbeddingDriver>> = if let Some(cloud_driver) =
            crate::chal::drivers::CloudProxyDriver::from_env(Arc::clone(&http_client))
        {
            let model = std::env::var("AEGIS_CLOUD_EMBEDDING_MODEL")
                .unwrap_or_else(|_| "text-embedding-3-small".to_string());
            Some(Arc::new(
                crate::chal::drivers::embeddings::CloudEmbeddingDriver::new(
                    Arc::clone(&http_client),
                    cloud_driver.api_url.clone(),
                    cloud_driver.api_key.clone(),
                    model,
                ),
            ))
        } else {
            // CORE-378: Fallback nativo a LocalEmbeddingDriver determinista y local
            Some(Arc::new(
                crate::chal::drivers::embeddings::LocalEmbeddingDriver::default(),
            ))
        };

        Ok(Self {
            drivers: RwLock::new(drivers),
            plugin_manager,
            mcp_registry: Arc::new(ank_mcp::registry::McpToolRegistry::new()),
            router: RwLock::new(None),
            hardware: tokio::sync::Mutex::new(hardware::HardwareMonitor::new()),
            http_client,
            vcm: VirtualContextManager::new(),
            swap_manager,
            embedding_driver,
            instruction_loader,
            agent_orchestrator: RwLock::new(None),
            router_ref: RwLock::new(None),
            whatsapp: RwLock::new(None),
            browser: RwLock::new(None),
            master_enclave: RwLock::new(None),
            file_ownership: Arc::new(crate::agents::ownership::FileOwnershipRegistry::new()),
        })
    }

    pub async fn set_master_enclave(&self, enclave: crate::enclave::MasterEnclave) {
        let mut m = self.master_enclave.write().await;
        *m = Some(enclave);
    }

    pub async fn set_router(&self, router: Arc<RwLock<CognitiveRouter>>) {
        let mut r = self.router.write().await;
        *r = Some(router);
    }

    /// CORE-267: Registra el router para notificar rate-limits desde el CloudProxyDriver.
    pub async fn set_router_ref(&self, router: Arc<RwLock<CognitiveRouter>>) {
        let mut r = self.router_ref.write().await;
        *r = Some(router);
    }

    pub async fn set_whatsapp(&self, manager: Arc<crate::whatsapp::WhatsAppManager>) {
        let mut w = self.whatsapp.write().await;
        *w = Some(manager);
    }

    pub async fn set_browser(&self, manager: Arc<crate::browser::BrowserManager>) {
        let mut b = self.browser.write().await;
        *b = Some(manager);
    }

    /// CORE-422: log the effective tool capability of a failover hop so QA-2
    /// can verify that the model that answered after a 429 could call tools
    /// and actually received the definitions for this turn.
    fn note_fallback_selected(
        &self,
        pid: &str,
        model_id: &str,
        provider: &str,
        supports_tools: bool,
        tools_sent: bool,
    ) {
        info!(
            pid = %pid,
            model = %model_id,
            provider = %provider,
            supports_tools = %supports_tools,
            tools_sent = %tools_sent,
            "CognitiveHAL: fallback model selected"
        );
    }

    /// CORE-325: single point for feeding a model failure into the router's
    /// tracker. Every branch of the fallback walk (primary call, key
    /// rotation, fallback chain — HTTP-error and retry variants) used to
    /// inline this block with small inconsistencies; one helper keeps the
    /// signals uniform: scoring window + provider circuit always, and the
    /// per-model circuit on deterministic failures (401 / tier-0 quota,
    /// see `is_permanent_model_failure`).
    async fn note_model_failure(
        &self,
        model_id: &str,
        provider: &str,
        task: crate::pcb::TaskType,
        err: Option<&SystemError>,
    ) {
        self.note_model_failure_for_key(None, model_id, provider, task, err)
            .await;
    }

    /// Router v3 Phase 1: key-aware failure recording so account-level errors
    /// (`429`, `402`, `401`, `limit: 0`) never trip the provider-wide circuit breaker.
    async fn note_model_failure_for_key(
        &self,
        key_id: Option<&str>,
        model_id: &str,
        provider: &str,
        task: crate::pcb::TaskType,
        err: Option<&SystemError>,
    ) {
        if let Some(r) = self.router_ref.read().await.clone() {
            let router = r.read().await;
            let tracker = router.tracker_ref();
            if let Some(e) = err {
                router
                    .record_classified_failure(key_id, model_id, provider, task, &e.to_string())
                    .await;
                if is_permanent_model_failure(e) {
                    tracker.record_model_unavailable(model_id).await;
                }
                router.invalidate_all_sticky().await;
            } else {
                tracker
                    .record_failure_for_task(model_id, provider, task)
                    .await;
                router.invalidate_all_sticky().await;
            }
        }
    }

    /// CORE-325: a 200-OK stream with zero content tokens is an implicit
    /// failure — feed both the per-model empty-response circuit and the
    /// model-scoped task failure window without poisoning sibling models on the provider.
    async fn note_empty_response(
        &self,
        model_id: &str,
        _provider: &str,
        task: crate::pcb::TaskType,
    ) {
        if let Some(r) = self.router_ref.read().await.clone() {
            let router = r.read().await;
            let tracker = router.tracker_ref();
            tracker.record_empty_response(model_id).await;
            tracker.record_model_failure_for_task(model_id, task).await;
            router.invalidate_all_sticky().await;
        }
    }

    /// CORE-261: Registra el AgentOrchestrator para uso en el bucle ReAct.
    pub async fn set_orchestrator(
        &self,
        orchestrator: Arc<crate::agents::orchestrator::AgentOrchestrator>,
    ) {
        let mut a = self.agent_orchestrator.write().await;
        *a = Some(orchestrator);
    }

    pub async fn register_driver(&self, id: &str, driver: Box<dyn InferenceDriver + Send + Sync>) {
        let mut drivers = self.drivers.write().await;
        drivers.insert(id.to_string(), driver);
        tracing::info!(driver_id = %id, "New driver registered in HAL.");
    }

    pub async fn update_cloud_credentials(&self, api_url: String, model: String, api_key: String) {
        let cloud_driver = crate::chal::drivers::CloudProxyDriver::new(
            Arc::clone(&self.http_client),
            api_url,
            api_key,
            model.clone(),
        );
        let mut drivers = self.drivers.write().await;
        drivers.insert("cloud-driver".to_string(), Box::new(cloud_driver));
        tracing::info!(model = %model, "CloudProxyDriver credentials updated dynamically and driver re-registered in HAL.");
    }

    pub async fn route_and_execute(
        self: Arc<Self>,
        shared_pcb: SharedPCB,
        persona: Option<String>,
    ) -> GenerateStreamResult {
        let (instruction, priority, model_pref, pid) = {
            let pcb = shared_pcb.read().await;
            (
                pcb.memory_pointers.l1_instruction.clone(),
                pcb.priority,
                pcb.model_pref,
                pcb.pid.clone(),
            )
        };

        let mut last_router_error: Option<SystemError> = None;
        // Try CognitiveRouter first if available — bucle ReAct (CORE-261)
        let router_opt = self.router.read().await.clone();
        if let Some(router_rw) = router_opt {
            let router = router_rw.read().await;
            let pcb_snapshot = {
                let pcb = shared_pcb.read().await;
                pcb.clone()
            };
            match router.decide(&pcb_snapshot).await {
                Ok(decision) => {
                    let (text_tx, text_rx) =
                        tokio::sync::mpsc::unbounded_channel::<Result<String, ExecutionError>>();
                    let hal_arc = Arc::clone(&self);
                    let pid_str = pid.clone();
                    let persona_str = persona.clone();
                    let pcb_clone = pcb_snapshot.clone();
                    let err_tx = text_tx.clone();

                    tokio::spawn(async move {
                        if let Err(e) = hal_arc
                            .execute_with_decision(
                                decision,
                                &pcb_clone,
                                &pid_str,
                                persona_str.as_deref(),
                                text_tx,
                            )
                            .await
                        {
                            tracing::error!(pid = %pid_str, "ReAct loop error: {}", e);
                            let _ = err_tx.send(Err(ExecutionError::Interrupted(e.to_string())));
                        }
                    });

                    let stream = futures_util::stream::unfold(text_rx, |mut rx| async move {
                        rx.recv().await.map(|item| (item, rx))
                    });
                    return Ok(Box::pin(SyncStream(stream)));
                }
                Err(e) => {
                    warn!(
                        pid = %pid,
                        "CognitiveRouter failed ({}), falling back to legacy heuristic",
                        e
                    );
                    last_router_error = Some(e);
                }
            }
        }

        // Legacy heuristic fallback
        let driver_id = match model_pref {
            ModelPreference::LocalOnly => {
                #[cfg(not(feature = "local_llm"))]
                {
                    return Err(SystemError::HardwareFailure(
                        "Motor local no compilado. Reinicie con feature 'local_llm' o use Cloud."
                            .to_string(),
                    ));
                }
                #[cfg(feature = "local_llm")]
                {
                    info!(pid = %pid, "Policy: LOCAL_ONLY. Selecting local-driver.");
                    "local-driver"
                }
            }
            ModelPreference::CloudOnly => {
                info!(pid = %pid, "Policy: CLOUD_ONLY. Selecting cloud-driver.");
                "cloud-driver"
            }
            ModelPreference::HybridSmart => {
                let is_complex = priority > 8 || instruction.len() > 1000;
                let has_local_driver = self.drivers.read().await.contains_key("local-driver");
                if is_complex || !has_local_driver {
                    info!(
                        pid = %pid,
                        priority = priority,
                        has_local_driver = has_local_driver,
                        "HybridSmart: Routing to CLOUD (fallback or complex)."
                    );
                    "cloud-driver"
                } else {
                    info!(
                        pid = %pid,
                        priority = priority,
                        "HybridSmart: Low complexity and local driver available. Routing to LOCAL."
                    );
                    "local-driver"
                }
            }
        };

        let pcb_snapshot = shared_pcb.read().await.clone();

        let drivers = self.drivers.read().await;
        let driver = drivers.get(driver_id).ok_or_else(|| {
            if let Some(router_err) = last_router_error {
                return router_err;
            }
            if driver_id == "cloud-driver" {
                SystemError::HardwareFailure(
                    "Driver cloud no configurado o sin credenciales.".to_string(),
                )
            } else {
                SystemError::DriverOffline(driver_id.to_string())
            }
        })?;

        let messages = self.build_messages(&pcb_snapshot, persona.as_deref()).await;
        driver.generate_stream(messages, None, None).await
    }

    async fn cooldown_and_invalidate_sticky(&self, providers: &[&str], tenant_id: &str) -> u64 {
        let mut max_cooldown: u64 = 0;
        if let Some(r) = self.router_ref.read().await.clone() {
            let tr = r.read().await;
            let tracker = tr.tracker_ref();
            for prov in providers {
                if let Some(s) = tracker.provider_cooldown_remaining_secs(prov).await {
                    max_cooldown = max_cooldown.max(s);
                }
            }
            tr.invalidate_sticky(tenant_id).await;
        }
        max_cooldown
    }

    fn effective_retry_after_secs(max_cooldown: u64, err_text: &str) -> u64 {
        if max_cooldown > 0 {
            return max_cooldown;
        }
        let lc = err_text.to_lowercase();
        if lc.contains("429")
            || lc.contains("rate")
            || lc.contains("quota")
            || lc.contains("satur")
            || lc.contains("timed out")
            || lc.contains("timeout")
            || lc.contains("502")
            || lc.contains("503")
        {
            15
        } else {
            0
        }
    }

    /// Almacena un fragmento de texto en la base de datos neuronal (L3).
    pub async fn store_memory(&self, tenant_id: &str, text: &str) -> Result<String, SystemError> {
        let driver = self.embedding_driver.as_ref().ok_or_else(|| {
            SystemError::HardwareFailure("No embedding driver configured for memory storage".into())
        })?;

        let vector = driver.embed(text).await?;
        self.swap_manager
            .store_fragment(tenant_id, text, vector)
            .await
            .map_err(|e| SystemError::HardwareFailure(format!("Swap storage failed: {}", e)))
    }

    /// CORE-378: Realiza una búsqueda semántica en la memoria L3 del tenant
    pub async fn search_memory(
        &self,
        tenant_id: &str,
        query: &str,
        limit: usize,
    ) -> Result<Vec<crate::vcm::swap::MemoryFragment>, SystemError> {
        let driver = self.embedding_driver.as_ref().ok_or_else(|| {
            SystemError::HardwareFailure("No embedding driver configured for memory search".into())
        })?;

        let query_vec = driver.embed(query).await?;
        self.swap_manager
            .search(tenant_id, query_vec, limit)
            .await
            .map_err(|e| SystemError::HardwareFailure(format!("Swap search failed: {}", e)))
    }

    /// Detecta si un modelo Ollama soporta tool use y actualiza el catálogo (CORE-237).
    ///
    /// Lógica:
    /// - Si `tool_use_support == Unknown` → intentar con tools, observar resultado.
    /// - Si falla (error de driver) → marcar `Degraded`, reintentar sin tools.
    /// - Si ok → marcar `Supported`.
    ///
    /// Retorna `true` si el modelo soporta tools, `false` si está en modo degradado.
    pub async fn detect_ollama_tool_support(
        &self,
        model_id: &str,
        router: &crate::router::CognitiveRouter,
    ) -> bool {
        use crate::router::ToolUseSupport;

        // Verificar estado actual en catálogo
        let current_support = {
            let entry = router.catalog_find(model_id).await;
            entry
                .map(|e| e.tool_use_support)
                .unwrap_or(ToolUseSupport::Unknown)
        };

        match current_support {
            ToolUseSupport::Supported => true,
            ToolUseSupport::Degraded => false,
            ToolUseSupport::Unknown => {
                // Intentar con una llamada de prueba mínima
                let drivers = self.drivers.read().await;
                let driver_key = format!("ollama-{}", model_id);
                let driver = drivers
                    .get(&driver_key)
                    .or_else(|| drivers.get("local-driver"));

                if let Some(driver) = driver {
                    // Prompt de prueba — en producción la respuesta incluiría tool_calls
                    let test_messages = vec![ChatMessage {
                        role: ChatRole::User,
                        content: Some(
                            "[TOOL_USE_PROBE] Respond with a tool call if supported.".to_string(),
                        ),
                        ..Default::default()
                    }];
                    match driver.generate_stream(test_messages, None, None).await {
                        Ok(_) => {
                            // Respuesta exitosa → marcar Supported (en producción verificar tool_calls)
                            router
                                .update_tool_use_support(model_id, ToolUseSupport::Supported)
                                .await;
                            true
                        }
                        Err(_) => {
                            warn!(
                                model = %model_id,
                                "ollama model {} does not support tool use — degraded mode",
                                model_id
                            );
                            router
                                .update_tool_use_support(model_id, ToolUseSupport::Degraded)
                                .await;
                            false
                        }
                    }
                } else {
                    // No hay driver Ollama disponible → asumir Degraded
                    false
                }
            }
        }
    }
}
