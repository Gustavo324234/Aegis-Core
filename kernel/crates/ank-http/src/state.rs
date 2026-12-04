use crate::rate_limiter::AuthRateLimiter;
use ank_core::{
    agents::{event::AgentEvent, orchestrator::AgentOrchestrator},
    chal::CognitiveHAL,
    citadel::identity::Citadel,
    pr_manager::WorkspaceWsEvent,
    router::syncer::CatalogSyncer,
    telemetry::TelemetryState,
    SchedulerEvent, StatePersistor,
};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::{broadcast, mpsc, Mutex, RwLock};

#[derive(Clone)]
pub struct AppState {
    pub scheduler_tx: mpsc::Sender<SchedulerEvent>,
    pub event_broker: Arc<RwLock<HashMap<String, broadcast::Sender<ank_proto::v1::TaskEvent>>>>,
    pub citadel: Arc<Mutex<Citadel>>,
    pub hal: Arc<CognitiveHAL>,
    pub scribe: Arc<ank_core::scribe::ScribeManager>,
    pub router: Arc<RwLock<ank_core::router::CognitiveRouter>>,
    pub siren_router: Arc<ank_core::router::SirenRouter>,
    pub catalog_syncer: Option<Arc<CatalogSyncer>>,
    pub persistence: Arc<dyn StatePersistor>,
    pub config: crate::config::HttpConfig,
    pub auth_rate_limiter: AuthRateLimiter,
    pub telemetry: TelemetryState,
    pub tunnel_url: Arc<RwLock<Option<String>>>,
    /// CORE-158 (Epic 43): Orquestador del árbol de agentes jerárquico.
    pub agent_orchestrator: Arc<AgentOrchestrator>,
    /// CORE-175 (Epic 44): Broadcast channel para eventos del Developer Workspace.
    pub workspace_events: Arc<broadcast::Sender<WorkspaceWsEvent>>,
    /// CORE-200 (Epic 45): Broadcast channel para AgentEvent stream (ws/agents/{tenant_id}).
    pub agent_event_tx: Arc<broadcast::Sender<AgentEvent>>,
    /// Motor de Entrenamiento Nativo de Aegis OS.
    pub training_manager: Arc<ank_core::trainer::TrainingManager>,
    /// Single-use CSRF/PKCE state store for browser-based OAuth callbacks.
    pub pending_oauth_flows: crate::routes::oauth_api::PendingOAuthStore,
    /// Gestor de WhatsApp Web (Baileys sidecar + rate limiter + confirmación).
    pub whatsapp: Arc<ank_core::whatsapp::WhatsAppManager>,
    /// CORE-402: Store de tokens efímeros de sesión Citadel con TTL y revocación.
    pub session_store: crate::citadel::CitadelSessionStore,
    /// CORE-403: Señal de apagado ordenado compartida con HTTP, gRPC y workers.
    pub shutdown_tx: tokio::sync::watch::Sender<bool>,
    /// CORE-403: Perfil de hardware en memoria (evita mutar `std::env` tras iniciar Tokio).
    pub hw_profile: Arc<RwLock<String>>,
    /// CORE-442: Conector nativo de Telegram.
    pub telegram: Arc<ank_core::telegram::TelegramManager>,
    /// CORE-442: Enrutador multicanal de salida proactiva.
    pub outbox_router: Arc<ank_core::proactive_outbox::ProactiveOutboxRouter>,
    /// CORE-441: Mapa de sesiones activas (`tenant_id -> session_key_hash`) para Server Tick.
    pub live_sessions: Arc<RwLock<HashMap<String, String>>>,
    /// CORE-446: Motor del Navegador Integrado (Chromium CDP por tenant).
    pub browser: Arc<ank_core::browser::BrowserManager>,
}
