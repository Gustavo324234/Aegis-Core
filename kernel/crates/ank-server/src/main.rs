use ank_core::agents::orchestrator::AgentOrchestrator;
use ank_core::plugins::watcher::watch_plugins_dir;
use ank_core::plugins::PluginManager;
use ank_core::router::catalog::ModelProfile;
use ank_core::telemetry::{CompletedInference, TelemetryState};
use ank_core::vcm::VirtualContextManager;
use ank_core::{
    citadel::identity::Citadel, enclave::master::MasterEnclave, router::CognitiveRouter,
    router::SirenRouter, CognitiveHAL, CognitiveScheduler, SQLCipherPersistor, SchedulerEvent,
    StatePersistor, PCB,
};
use ank_http::{
    rate_limiter::{AuthRateLimiter, RateLimitConfig},
    AegisHttpServer, AppState, HttpConfig,
};
use ank_proto::v1::kernel_service_server::KernelServiceServer;
use anyhow::{Context, Result};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::{mpsc, Mutex, RwLock};
use tonic::transport::Server;
use tracing::{error, info, warn};

mod server;
use server::{auth_interceptor, AnkRpcServer};
/// Carga las variables de entorno desde un archivo `.env` o la ruta por defecto del sistema.
/// Nota: En entornos NixOS usando la configuración Kiosk o de entrenamiento local,
/// asegúrese de que las variables de entorno requeridas estén correctamente inicializadas.
fn load_env_file() {
    let mut candidates: Vec<std::path::PathBuf> = vec![];

    // 1. Override explícito via variable de entorno
    if let Ok(explicit) = std::env::var("AEGIS_ENV_FILE") {
        candidates.push(std::path::PathBuf::from(explicit));
    }

    // 2. Path por defecto según plataforma
    #[cfg(windows)]
    candidates.push(std::path::PathBuf::from(r"C:\ProgramData\Aegis\aegis.env"));

    #[cfg(not(windows))]
    candidates.push(std::path::PathBuf::from("/etc/aegis/aegis.env"));

    // 3. .env en el directorio de trabajo actual (dev convenience)
    candidates.push(std::path::PathBuf::from(".env"));

    for path in &candidates {
        if path.exists() {
            match dotenvy::from_path_override(path) {
                Ok(_) => return, // tracing no está inicializado aún, no logueamos
                Err(e) => eprintln!("[WARN] Failed to load env file {:?}: {}", path, e),
            }
        }
    }
    // Si no se encontró ningún env file, continuar normalmente.
    // Linux/Docker: las vars vienen del entorno del proceso vía systemd EnvironmentFile=
}

fn resolve_data_dir() -> std::path::PathBuf {
    if let Ok(dir) = std::env::var("AEGIS_DATA_DIR") {
        return std::path::PathBuf::from(dir);
    }
    let base = dirs::data_dir().unwrap_or_else(|| std::path::PathBuf::from("."));
    let data_dir = base.join("aegis");
    std::fs::create_dir_all(&data_dir).ok();
    data_dir
}

pub(crate) async fn run_server() -> Result<()> {
    let (shutdown_tx, _) = tokio::sync::watch::channel(false);
    run_server_with_shutdown(shutdown_tx).await
}

pub(crate) async fn run_server_with_shutdown(
    shutdown_tx: tokio::sync::watch::Sender<bool>,
) -> Result<()> {
    // CORE-147: Initialize rustls crypto provider (required for rustls 0.23+)
    let _ = rustls::crypto::ring::default_provider().install_default();

    {
        let sig_tx = shutdown_tx.clone();
        tokio::spawn(async move {
            #[cfg(unix)]
            {
                let mut sigterm =
                    tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).ok();
                tokio::select! {
                    _ = tokio::signal::ctrl_c() => {}
                    _ = async {
                        if let Some(ref mut s) = sigterm {
                            let _ = s.recv().await;
                        } else {
                            std::future::pending::<()>().await;
                        }
                    } => {}
                }
            }
            #[cfg(not(unix))]
            {
                let _ = tokio::signal::ctrl_c().await;
            }
            info!("Shutdown signal received — initiating graceful shutdown");
            let _ = sig_tx.send(true);
        });
    }

    // 1. Inicializar tracing
    let data_dir = resolve_data_dir();
    let logs_dir = data_dir.join("logs");
    std::fs::create_dir_all(&logs_dir).ok();

    let file_appender = tracing_appender::rolling::daily(logs_dir, "ank.log");
    let (non_blocking, _guard) = tracing_appender::non_blocking(file_appender);

    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .with_writer(tracing_subscriber::fmt::writer::MakeWriterExt::and(
            std::io::stdout,
            non_blocking,
        ))
        .init();

    info!("Aegis Core — Unified Binary Starting...");

    // CORE-285 / CORE-418: Warn only when no AI provider key (default or pool env var) is configured
    let has_env_ai_provider = [
        "AEGIS_DEFAULT_API_KEY",
        "OPENROUTER_API_KEYS",
        "OPENROUTER_API_KEY",
        "GEMINI_API_KEYS",
        "GEMINI_API_KEY",
        "GROQ_API_KEYS",
        "GROQ_API_KEY",
        "OLLAMA_API_KEY",
    ]
    .iter()
    .any(|k| std::env::var(k).ok().is_some_and(|v| !v.trim().is_empty()));
    if !has_env_ai_provider {
        warn!(
            "⚠️  No AI provider configured. Agents will not work correctly. \
             Configure a provider via the UI (Settings → Engine) or reinstall."
        );
    }

    // 2. Leer AEGIS_ROOT_KEY
    let root_key = std::env::var("AEGIS_ROOT_KEY")
        .context("FATAL: AEGIS_ROOT_KEY environment variable is missing.")?;

    // 3. Data Dir
    info!("ANK data directory: {}", data_dir.display());

    // Citadel: Auto-generate plugin signing keys if not present
    let keys_dir = data_dir.join("keys");
    let pub_key_path = keys_dir.join("plugin_signer.pub");
    let priv_key_path = keys_dir.join("plugin_signer.key");

    let mut plugin_root_key = std::env::var("AEGIS_PLUGIN_ROOT_KEY")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    if plugin_root_key.is_none() {
        if pub_key_path.exists() {
            if let Ok(pub_hex) = std::fs::read_to_string(&pub_key_path) {
                let clean_hex = pub_hex.trim();
                if !clean_hex.is_empty() {
                    info!(
                        "Citadel: Loading existing local plugin root key from {}",
                        pub_key_path.display()
                    );
                    plugin_root_key = Some(clean_hex.to_string());
                }
            }
        } else {
            info!("Citadel: No plugin root key found. Auto-generating root of trust...");
            let _ = std::fs::create_dir_all(&keys_dir);

            use ed25519_dalek::SigningKey;
            use rand::RngCore;

            let mut secret_bytes = [0u8; 32];
            rand::rngs::OsRng.fill_bytes(&mut secret_bytes);
            let signing_key = SigningKey::from_bytes(&secret_bytes);
            let verifying_key = signing_key.verifying_key();

            let priv_hex = hex::encode(signing_key.to_bytes());
            let pub_hex = hex::encode(verifying_key.to_bytes());

            if ank_core::enclave::write_secret_file(&priv_key_path, priv_hex.as_bytes()).is_ok()
                && std::fs::write(&pub_key_path, &pub_hex).is_ok()
            {
                // Encontrar cuál env file cargamos
                let mut env_file_path = None;

                let mut candidates = vec![];
                if let Ok(explicit) = std::env::var("AEGIS_ENV_FILE") {
                    candidates.push(std::path::PathBuf::from(explicit));
                }
                #[cfg(windows)]
                candidates.push(std::path::PathBuf::from(r"C:\ProgramData\Aegis\aegis.env"));
                #[cfg(not(windows))]
                candidates.push(std::path::PathBuf::from("/etc/aegis/aegis.env"));
                candidates.push(std::path::PathBuf::from(".env"));

                for path in candidates {
                    if path.exists() {
                        env_file_path = Some(path);
                        break;
                    }
                }

                if let Some(env_path) = env_file_path {
                    if let Ok(mut file) = std::fs::OpenOptions::new().append(true).open(&env_path) {
                        use std::io::Write;
                        let _ = writeln!(file, "\nAEGIS_PLUGIN_ROOT_KEY={}", pub_hex);
                        info!(
                            "Citadel: Appended AEGIS_PLUGIN_ROOT_KEY to env file: {:?}",
                            env_path
                        );
                    }
                }

                plugin_root_key = Some(pub_hex.clone());
                info!(
                    "Citadel: Local root of trust initialized with key: {}",
                    pub_hex
                );
            } else {
                error!("Citadel: Failed to persist auto-generated key pair.");
            }
        }
    }

    // 4. Persistence
    let scheduler_db_path = data_dir.join("scheduler_state.db");
    info!(
        "Persistence: Initializing SQLCipher at {}",
        scheduler_db_path.display()
    );
    let persistence = Arc::new(SQLCipherPersistor::new(
        scheduler_db_path.to_str().context("Invalid db path")?,
        &root_key,
    )?);

    // 5. Master Enclave
    let admin_db_path = data_dir.join("admin.db");
    info!(
        "Identity: Initializing Master Enclave at {}",
        admin_db_path.display()
    );
    let master_enclave = MasterEnclave::open(
        admin_db_path.to_str().context("Invalid admin db path")?,
        &root_key,
    )
    .await?;
    let citadel = Arc::new(Mutex::new(Citadel {
        enclave: master_enclave,
    }));

    // 6. Setup Token
    let setup_http_port: u16 = std::env::var("AEGIS_HTTP_PORT")
        .or_else(|_| std::env::var("ANK_HTTP_PORT"))
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(8000);
    let setup_url_file = data_dir.join("setup_url.txt");
    {
        let c = citadel.lock().await;

        if !c.enclave.admin_exists().await? {
            let token = uuid::Uuid::new_v4().to_string().replace("-", "");
            c.enclave.store_setup_token(&token, 120).await?;
            let setup_url = format!("http://localhost:{}?setup_token={}", setup_http_port, token);
            let _ = ank_core::enclave::write_secret_file(&setup_url_file, setup_url.as_bytes());
            info!("╔══════════════════════════════════════════════════════════════╗");
            info!("║               AEGIS OS — FIRST TIME SETUP                    ║");
            info!("║  URL: {} ║", setup_url);
            info!("╚══════════════════════════════════════════════════════════════╝");
        } else {
            let _ = std::fs::remove_file(&setup_url_file);
        }
    }

    // 7. Scheduler
    let (scheduler_tx, scheduler_rx) = mpsc::channel(1024);
    let (execution_tx, mut execution_rx) = mpsc::channel::<Box<PCB>>(64);
    let mut scheduler =
        CognitiveScheduler::new(Arc::clone(&persistence) as Arc<dyn StatePersistor>);
    scheduler.execution_tx = Some(execution_tx);
    let chronos_scheduler = Arc::new(RwLock::new(CognitiveScheduler::new(
        Arc::clone(&persistence) as Arc<dyn StatePersistor>,
    )));
    let chronos_sched_runner = Arc::clone(&chronos_scheduler);
    let scheduler_tx_clone = scheduler_tx.clone();
    tokio::spawn(async move {
        if let Err(e) = scheduler.start(scheduler_rx, scheduler_tx_clone).await {
            error!("Scheduler crashed: {}", e);
        }
    });

    // 8. Plugin Manager (initial load + hot-reload watcher)
    let plugins_dir = data_dir.join("plugins");
    std::fs::create_dir_all(&plugins_dir).ok();
    let mut initial_pm = PluginManager::new_with_root_key(plugin_root_key.as_deref())?;
    if let Some(s) = plugins_dir.to_str() {
        if let Err(e) = initial_pm.load_all_from_dir(s).await {
            warn!("Plugins initial directory scan warning: {}", e);
        }
    }
    let plugin_manager = Arc::new(RwLock::new(initial_pm));
    let pm_clone = Arc::clone(&plugin_manager);
    let plugins_dir_clone = plugins_dir.clone();
    tokio::spawn(async move {
        if let Some(s) = plugins_dir_clone.to_str() {
            let _ = watch_plugins_dir(s.to_string(), pm_clone).await;
        }
    });

    // 9. Scribe (Git-backed filesystem)
    let scribe = Arc::new(ank_core::scribe::ScribeManager::new(
        data_dir.to_str().unwrap_or("."),
    ));

    // 10. HAL & MCP Bootstrap
    let hal = Arc::new(CognitiveHAL::new(Arc::clone(&plugin_manager))?);
    {
        let enclave = citadel.lock().await.enclave.clone();
        hal.set_master_enclave(enclave).await;
    }
    {
        let mcp_registry_boot = hal.mcp_registry.clone();
        let mcp_cfg_path = data_dir.join("mcp_servers.json");
        let aegis_yaml_data = data_dir.join("aegis.yaml");
        let aegis_yaml_cwd = std::path::PathBuf::from("aegis.yaml");
        tokio::spawn(async move {
            let mut count = mcp_registry_boot.load_from_config_file(&mcp_cfg_path).await;
            if aegis_yaml_data.exists() {
                count += mcp_registry_boot
                    .load_from_config_file(&aegis_yaml_data)
                    .await;
            } else if aegis_yaml_cwd.exists() {
                count += mcp_registry_boot
                    .load_from_config_file(&aegis_yaml_cwd)
                    .await;
            }
            if count > 0 {
                info!("MCP Bootstrap: {} external MCP tools registered", count);
            }
        });
    }

    // 10. Router & Catalog — filtrado por AEGIS_MODEL_PROFILE
    let model_profile = ModelProfile::from_env();
    info!("Model profile: {:?}", model_profile);

    let catalog = Arc::new(
        ank_core::router::catalog::ModelCatalog::load_bundled_with_profile(model_profile)?,
    );
    let key_pool = Arc::new(ank_core::router::key_pool::KeyPool::new(
        Arc::clone(&persistence) as Arc<dyn StatePersistor>,
    ));
    if let Err(e) = key_pool.load().await {
        tracing::error!("CORE-213: key_pool.load() falló al iniciar — las claves de API no están disponibles: {}", e);
    }

    // Seed keys from environment if present (preserves de-duplication)
    for (env_var, provider, default_url) in [
        (
            "OPENROUTER_API_KEYS",
            "openrouter",
            "https://openrouter.ai/api/v1",
        ),
        (
            "OPENROUTER_API_KEY",
            "openrouter",
            "https://openrouter.ai/api/v1",
        ),
        ("GROQ_API_KEYS", "groq", "https://api.groq.com/openai/v1"),
        ("GROQ_API_KEY", "groq", "https://api.groq.com/openai/v1"),
        (
            "GEMINI_API_KEYS",
            "gemini",
            "https://generativelanguage.googleapis.com/v1beta/openai",
        ),
        (
            "GEMINI_API_KEY",
            "gemini",
            "https://generativelanguage.googleapis.com/v1beta/openai",
        ),
    ] {
        if let Ok(val) = std::env::var(env_var) {
            for key_str in val.split(',').map(|s| s.trim()).filter(|s| !s.is_empty()) {
                let entry = ank_core::router::key_pool::ApiKeyEntry {
                    key_id: uuid::Uuid::new_v4().to_string(),
                    provider: provider.to_string(),
                    api_key: key_str.to_string(),
                    api_url: Some(default_url.to_string()),
                    label: Some(format!("Env ({})", provider)),
                    is_active: true,
                    rate_limited_until: None,
                    active_models: None,
                    is_free_tier: true,
                };
                let _ = key_pool.add_global_key(entry).await;
            }
        }
    }

    let router = Arc::new(RwLock::new(CognitiveRouter::new(
        catalog.clone(),
        key_pool.clone(),
    )));
    // CORE-322: restore free-tier daily counters + reliability outcomes and
    // keep persisting them so a restart doesn't reset the router's memory.
    router
        .read()
        .await
        .spawn_tracker_persistence(Arc::clone(&persistence) as Arc<dyn StatePersistor>);
    hal.set_router(router.clone()).await;
    hal.set_router_ref(router.clone()).await;

    // Discovery & Loading of Domain Modules (Microkernel)
    let modules_dir = {
        let mut resolved = std::env::var("AEGIS_MODULES_DIR")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .map(std::path::PathBuf::from);
        if resolved.as_ref().is_none_or(|p| !p.is_dir()) {
            let cwd_candidate = std::path::PathBuf::from("kernel/modules");
            if cwd_candidate.is_dir() {
                resolved = Some(cwd_candidate);
            } else if let Ok(exe_path) = std::env::current_exe() {
                let mut cur = exe_path.parent();
                while let Some(dir) = cur {
                    let cand1 = dir.join("kernel/modules");
                    if cand1.is_dir() {
                        resolved = Some(cand1);
                        break;
                    }
                    let cand2 = dir.join("modules");
                    if cand2.is_dir() {
                        resolved = Some(cand2);
                        break;
                    }
                    cur = dir.parent();
                }
            }
        }
        resolved.unwrap_or_else(|| std::path::PathBuf::from("kernel/modules"))
    };
    info!(
        "Microkernel: Discovering modules in {}",
        modules_dir.display()
    );
    match router.read().await.load_modules(&modules_dir).await {
        Ok(count) => {
            info!("Microkernel: Successfully registered {} modules.", count);
        }
        Err(e) => {
            error!("Microkernel Module Discovery failed: {}", e);
        }
    }

    let catalog_syncer = Arc::new(ank_core::router::syncer::CatalogSyncer::new(
        catalog, key_pool,
    ));
    catalog_syncer.clone().start_background_sync();

    let siren_router = Arc::new(SirenRouter::new(
        Arc::clone(&persistence) as Arc<dyn StatePersistor>
    ));

    // CORE-158 (Epic 43): AgentOrchestrator — inicializado con router, VCM, workspace_root y HAL (CORE-262)
    let agent_orchestrator = Arc::new(AgentOrchestrator::new(
        Arc::clone(&router),
        Arc::new(VirtualContextManager::new()),
        &resolve_data_dir(),
        Arc::clone(&hal),
    ));

    // CORE-261: Registrar el orchestrator en el HAL para el bucle ReAct interno.
    hal.set_orchestrator(Arc::clone(&agent_orchestrator)).await;

    // 11. AppState
    let event_broker = Arc::new(RwLock::new(HashMap::new()));
    let telemetry = TelemetryState::new();

    // 11.5. HAL Runner — Scheduler → CognitiveHAL → event_broker → WebSocket
    // CORE-092: Al cerrarse execution_rx, notifica al scheduler via HalRunnerDied
    // para que limpie current_running y evite un deadlock silencioso.
    {
        let hal_runner = hal.clone();
        let event_broker_runner = Arc::clone(&event_broker);
        let scheduler_tx_runner = scheduler_tx.clone();
        let telemetry_runner = telemetry.clone();
        let scribe_runner = Arc::clone(&scribe);
        let scheduler_tx_watchdog = scheduler_tx.clone();
        let agent_orchestrator_for_hal = Arc::clone(&agent_orchestrator);

        tokio::spawn(async move {
            while let Some(pcb) = execution_rx.recv().await {
                {
                    let mut guard = chronos_sched_runner.write().await;
                    guard.touch_activity();
                }
                let hal_runner = hal_runner.clone();
                let event_broker_runner = Arc::clone(&event_broker_runner);
                let scheduler_tx_runner = scheduler_tx_runner.clone();
                let telemetry_runner = telemetry_runner.clone();
                let scribe_runner = Arc::clone(&scribe_runner);
                let orchestrator_clone = Arc::clone(&agent_orchestrator_for_hal);

                tokio::spawn(async move {
                    let pid = pcb.pid.clone();
                    let shared_pcb = Arc::new(RwLock::new(*pcb));

                    let event_tx = {
                        let mut broker = event_broker_runner.write().await;
                        broker
                            .entry(pid.clone())
                            .or_insert_with(|| {
                                let (tx, _) = tokio::sync::broadcast::channel(2048);
                                tx
                            })
                            .clone()
                    };

                    let started_at = std::time::Instant::now();
                    let (tenant_id, session_key) = {
                        let p = shared_pcb.read().await;
                        (
                            p.tenant_id.clone().unwrap_or_default(),
                            p.session_key.clone().unwrap_or_default(),
                        )
                    };

                    let persona = if !tenant_id.is_empty()
                        && !session_key.trim().is_empty()
                        && session_key.trim() != "default"
                    {
                        ank_core::enclave::TenantDB::open(&tenant_id, &session_key)
                            .ok()
                            .and_then(|db| db.get_persona().unwrap_or(None))
                    } else {
                        None
                    };

                    let mcp_registry = hal_runner.mcp_registry.clone();
                    let http_client = hal_runner.http_client.clone();
                    let vcm = Arc::new(hal_runner.vcm);
                    let swap = hal_runner.swap_manager.clone();
                    let plugin_manager = hal_runner.plugin_manager.clone();

                    let router_opt = {
                        let r_lock = hal_runner.router.read().await;
                        r_lock.clone()
                    };

                    let mut executor = ank_core::syscalls::SyscallExecutor::new(
                        plugin_manager,
                        vcm,
                        scribe_runner,
                        swap,
                        mcp_registry,
                        http_client,
                        scheduler_tx_runner.clone(),
                    )
                    .with_orchestrator(orchestrator_clone);

                    if let Some(router_arc) = router_opt {
                        executor = executor.with_router(router_arc);
                    }

                    match hal_runner
                        .route_and_execute(Arc::clone(&shared_pcb), persona)
                        .await
                    {
                        Ok(stream) => {
                            use ank_core::syscalls::StreamInterceptor;
                            let mut interceptor = StreamInterceptor::new(stream);
                            let mut tokens_emitted = 0;
                            let mut tool_calls_detected = false;
                            let mut model_error_emitted = false;
                            let mut full_output = String::new();

                            while let Some(item) = interceptor.next_item().await {
                                match item {
                                    ank_core::syscalls::StreamItem::Token(token) => {
                                        // CORE-FIX: meta-tokens emitted by the HAL
                                        // (__MODEL_SELECTED__, __WARNING__, __MODEL_ERROR__)
                                        // are control events, NOT model output. The WS handler
                                        // intercepts them before showing them to the
                                        // user, but if we let them through here they
                                        // (a) get aggregated into `full_output` and
                                        //     end up persisted in chat_history.log,
                                        // (b) become the entire `ProcessCompleted.output`
                                        //     when the model returns 0 content tokens
                                        //     (the exact symptom from the smoke test
                                        //      with cogito-2.1:671b).
                                        // Forward them as Output events so the WS
                                        // handler can fan them out as `model_selected`
                                        // / `warning` / `error` events, but DO NOT count them
                                        // as tokens and DO NOT add them to full_output.
                                        if token.starts_with("__TOOL_CALL__") {
                                            tool_calls_detected = true;
                                        }
                                        if token.starts_with("__MODEL_ERROR__") {
                                            model_error_emitted = true;
                                        }
                                        let is_meta = token.starts_with("__MODEL_SELECTED__")
                                            || token.starts_with("__WARNING__")
                                            || token.starts_with("__MODEL_ERROR__")
                                            || token.starts_with("__TOOL_CALL__");
                                        if !is_meta {
                                            tokens_emitted += 1;
                                            full_output.push_str(&token);
                                        }
                                        // CORE-261: __TOOL_CALL__ tokens ya son consumidos
                                        // internamente por el bucle ReAct del HAL — el servidor
                                        // recibe solo texto limpio de text_rx.
                                        let _ = event_tx.send(ank_proto::v1::TaskEvent {
                                            pid: pid.clone(),
                                            timestamp: None,
                                            payload: Some(
                                                ank_proto::v1::task_event::Payload::Output(token),
                                            ),
                                        });
                                    }
                                    ank_core::syscalls::StreamItem::Syscall(syscall) => {
                                        let _ = event_tx.send(ank_proto::v1::TaskEvent {
                                            pid: pid.clone(),
                                            timestamp: None,
                                            payload: Some(
                                                ank_proto::v1::task_event::Payload::Syscall(
                                                    ank_proto::v1::Syscall {
                                                        name: format!("{:?}", syscall),
                                                        ..Default::default()
                                                    },
                                                ),
                                            ),
                                        });

                                        let pcb_snapshot = shared_pcb.read().await.clone();
                                        match executor.execute(&pcb_snapshot, syscall).await {
                                            Ok(result) => {
                                                info!(pid = %pid, "Syscall executed successfully.");
                                                // Inject result back into PCB context for next turns if needed,
                                                // or just send to UI.
                                                let _ = event_tx.send(ank_proto::v1::TaskEvent {
                                                    pid: pid.clone(),
                                                    timestamp: None,
                                                    payload: Some(
                                                        ank_proto::v1::task_event::Payload::Output(
                                                            format!("\n{}", result),
                                                        ),
                                                    ),
                                                });
                                                full_output.push_str(&result);
                                            }
                                            Err(e) => {
                                                error!(pid = %pid, "Syscall failed: {}", e);
                                                let _ = event_tx.send(ank_proto::v1::TaskEvent {
                                                    pid: pid.clone(),
                                                    timestamp: None,
                                                    payload: Some(
                                                        ank_proto::v1::task_event::Payload::Error(
                                                            e.to_string(),
                                                        ),
                                                    ),
                                                });
                                            }
                                        }
                                    }
                                }
                            }

                            // CORE-FIX: warn loudly when the stream completed
                            // without any actual content tokens. This is the
                            // smoke-test "model not responding" symptom — a 200
                            // OK from the upstream but zero usable output. We
                            // log empty/short output so the operator can tell
                            // upstream silently broke vs. the user really sent
                            // an empty request.
                            let output_is_empty = (full_output.trim().is_empty()
                                || tokens_emitted == 0)
                                && !tool_calls_detected;
                            if tokens_emitted == 0 {
                                tracing::warn!(
                                    pid = %pid,
                                    duration_ms = started_at.elapsed().as_millis() as u64,
                                    "model returned 0 content tokens — upstream likely returned \
                                     a 200 with empty body or an unsupported response shape. \
                                     Check provider/model compatibility."
                                );
                            } else if full_output.trim().is_empty() {
                                tracing::warn!(
                                    pid = %pid,
                                    tokens_emitted,
                                    "stream emitted {} tokens but final output is empty after trim \
                                     — all tokens were meta-tokens (__MODEL_SELECTED__ / __WARNING__)",
                                    tokens_emitted
                                );
                            }

                            // CORE-FIX (D): an empty/failed turn must never reach the
                            // user as a silent blank bubble. Emit an Error event so the
                            // shell surfaces a visible "intentá de nuevo" message and
                            // flips to the error state, instead of completing with
                            // output="" (the exact smoke-test symptom: 429 mid-ReAct
                            // loop → 0 tokens → blank chat). The StatusUpdate below still
                            // fires afterwards to clear activePid and return UI to idle.
                            if output_is_empty && !model_error_emitted {
                                let _ = event_tx.send(ank_proto::v1::TaskEvent {
                                    pid: pid.clone(),
                                    timestamp: None,
                                    payload: Some(ank_proto::v1::task_event::Payload::Error(
                                        "El modelo no devolvió respuesta (probablemente \
                                         saturado o con el límite de uso alcanzado). \
                                         Probá de nuevo en unos segundos."
                                            .to_string(),
                                    )),
                                });
                            }

                            // Telemetry & Finalization
                            let duration_ms = started_at.elapsed().as_millis() as u64;
                            telemetry_runner
                                .add_inference(CompletedInference {
                                    tokens_per_second: if duration_ms > 0 {
                                        tokens_emitted as f64 / (duration_ms as f64 / 1000.0)
                                    } else {
                                        0.0
                                    },
                                    tokens_emitted,
                                    model_id: "routed-model".to_string(),
                                    duration_ms,
                                    cost_usd: None,
                                })
                                .await;

                            let _ = scheduler_tx_runner
                                .send(SchedulerEvent::ProcessCompleted {
                                    pid: pid.clone(),
                                    output: full_output,
                                })
                                .await;

                            let _ = event_tx.send(ank_proto::v1::TaskEvent {
                                pid: pid.clone(),
                                timestamp: None,
                                payload: Some(ank_proto::v1::task_event::Payload::StatusUpdate(
                                    Box::new(ank_proto::v1::Pcb {
                                        state: 4,
                                        ..Default::default()
                                    }),
                                )),
                            });
                        }
                        Err(e) => {
                            error!(pid = %pid, "HAL Runner failed: {}", e);
                            let _ = scheduler_tx_runner
                                .send(SchedulerEvent::ProcessCompleted {
                                    pid: pid.clone(),
                                    output: format!("error: {}", e),
                                })
                                .await;

                            let _ = event_tx.send(ank_proto::v1::TaskEvent {
                                pid: pid.clone(),
                                timestamp: None,
                                payload: Some(ank_proto::v1::task_event::Payload::Output(
                                    "Lo siento, ocurrió un error al procesar tu mensaje."
                                        .to_string(),
                                )),
                            });

                            let _ = event_tx.send(ank_proto::v1::TaskEvent {
                                pid: pid.clone(),
                                timestamp: None,
                                payload: Some(ank_proto::v1::task_event::Payload::StatusUpdate(
                                    Box::new(ank_proto::v1::Pcb {
                                        state: 4,
                                        ..Default::default()
                                    }),
                                )),
                            });
                        }
                    }

                    // CORE-357: Evict completed PID channel from event_broker so non-WS tasks
                    // (Siren, Cron, Supervisors) never leak broadcast channels in RAM.
                    event_broker_runner.write().await.remove(&pid);
                });
            }

            // CORE-092: El canal execution_rx se cerró — el Scheduler debe saberlo
            // para limpiar current_running y evitar que quede bloqueado indefinidamente.
            warn!("HAL Runner: execution_rx channel closed. Notifying scheduler.");
            let _ = scheduler_tx_watchdog
                .send(SchedulerEvent::HalRunnerDied {
                    reason: "execution_rx channel closed unexpectedly".to_string(),
                })
                .await;
        });
    }

    let mut config = HttpConfig::from_env();
    // HTTP port: honour AEGIS_HTTP_PORT (preferred) or the legacy ANK_HTTP_PORT,
    // defaulting to 8000. Lets the installer pick a free port when 8000 is
    // already taken instead of failing to bind. (HttpConfig::from_env defaults
    // to 3000, so we set it explicitly here.)
    let http_port: u16 = std::env::var("AEGIS_HTTP_PORT")
        .or_else(|_| std::env::var("ANK_HTTP_PORT"))
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(8000);
    config.port = http_port;

    let auth_rate_limiter = AuthRateLimiter::new(RateLimitConfig::from_env());

    // CORE-175 (Epic 44): workspace event broadcast channel
    let (workspace_events_tx, _workspace_events_rx) =
        tokio::sync::broadcast::channel::<ank_core::pr_manager::WorkspaceWsEvent>(256);
    let workspace_events = Arc::new(workspace_events_tx);

    // CORE-200 (Epic 45): AgentEvent broadcast channel para ws/agents/{tenant_id}
    let (agent_event_tx, _agent_event_rx) =
        tokio::sync::broadcast::channel::<ank_core::agents::event::AgentEvent>(512);
    let agent_event_tx = Arc::new(agent_event_tx);

    let training_manager = Arc::new(ank_core::trainer::TrainingManager::new(data_dir.clone()));

    let whatsapp = Arc::new(ank_core::whatsapp::WhatsAppManager::new(
        Arc::clone(&hal.http_client),
        data_dir.clone(),
        http_port,
    ));
    hal.set_whatsapp(Arc::clone(&whatsapp)).await;
    {
        let wa_boot = Arc::clone(&whatsapp);
        tokio::spawn(async move {
            wa_boot.auto_start_if_paired().await;
        });
    }

    let citadel_shutdown = Arc::clone(&citadel);
    let orchestrator_shutdown = Arc::clone(&agent_orchestrator);
    let whatsapp_shutdown = Arc::clone(&whatsapp);
    let browser = ank_core::browser::BrowserManager::new(data_dir.clone());
    hal.set_browser(Arc::clone(&browser)).await;
    let browser_shutdown = Arc::clone(&browser);

    let master_enclave = {
        let guard = citadel.lock().await;
        Arc::new(guard.enclave.clone())
    };
    let telegram = Arc::new(ank_core::telegram::TelegramManager::new(Arc::clone(
        &hal.http_client,
    )));
    let (realtime_tx, _) =
        tokio::sync::broadcast::channel::<ank_core::proactive_outbox::TenantRealtimeEvent>(256);
    let outbox_router = Arc::new(ank_core::proactive_outbox::ProactiveOutboxRouter::new(
        realtime_tx,
        Arc::clone(&telegram),
        Arc::clone(&whatsapp),
        Arc::clone(&master_enclave),
    ));
    let live_sessions: Arc<RwLock<std::collections::HashMap<String, String>>> =
        Arc::new(RwLock::new(std::collections::HashMap::new()));

    // CORE-441: Start ChronosDaemon v2 (Server Tick + 3-level cascade + nocturnal consolidation).
    ank_core::ChronosDaemon::new(
        Arc::clone(&chronos_scheduler),
        Arc::clone(&hal.swap_manager),
        scheduler_tx.clone(),
        5,
        6,
    )
    .with_runtime(ank_core::chronos::ChronosRuntimeDeps {
        master_enclave: Arc::clone(&master_enclave),
        hal: Arc::clone(&hal),
        http_client: Arc::clone(&hal.http_client),
        outbox_router: Arc::clone(&outbox_router),
        live_sessions: Arc::clone(&live_sessions),
    })
    .start_with_shutdown(shutdown_tx.subscribe());

    let state = AppState {
        scheduler_tx: scheduler_tx.clone(),
        event_broker: Arc::clone(&event_broker),
        citadel: Arc::clone(&citadel),
        hal: hal.clone(),
        scribe: Arc::clone(&scribe),
        router: Arc::clone(&router),
        siren_router: Arc::clone(&siren_router),
        catalog_syncer: Some(catalog_syncer),
        persistence: Arc::clone(&persistence) as Arc<dyn StatePersistor>,
        config,
        auth_rate_limiter,
        telemetry,
        tunnel_url: Arc::new(RwLock::new(None)),
        agent_orchestrator: Arc::clone(&agent_orchestrator),
        workspace_events: Arc::clone(&workspace_events),
        agent_event_tx: Arc::clone(&agent_event_tx),
        training_manager,
        pending_oauth_flows: ank_http::routes::oauth_api::new_pending_oauth_store(),
        whatsapp,
        session_store: ank_http::citadel::CitadelSessionStore::default(),
        shutdown_tx: shutdown_tx.clone(),
        hw_profile: Arc::new(RwLock::new(
            std::env::var("HW_PROFILE").unwrap_or_else(|_| "1".to_string()),
        )),
        telegram,
        outbox_router,
        live_sessions,
        browser,
    };

    // CORE-442 / CORE-450: Boot Telegram pollers for active 24/7 tenants with live inbound handler.
    {
        let state_boot = state.clone();
        let enclave_boot = Arc::clone(&master_enclave);
        tokio::spawn(async move {
            if let Ok(tenants) = enclave_boot.list_active_24_7_tenants().await {
                for cfg in tenants {
                    let handler =
                        ank_http::routes::telegram_api::new_inbound_handler(state_boot.clone());
                    state_boot
                        .telegram
                        .ensure_poller_running(cfg.tenant_id, cfg.session_key_hash, Some(handler))
                        .await;
                }
            }
        });
    }

    // 12. Tonic Server
    let ank_rpc = AnkRpcServer::from_state(&state);
    let tonic_svc = KernelServiceServer::with_interceptor(ank_rpc, auth_interceptor);

    let grpc_port: u16 = std::env::var("AEGIS_GRPC_PORT")
        .or_else(|_| std::env::var("GRPC_PORT"))
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(50051);
    let grpc_bind_host = std::env::var("AEGIS_GRPC_BIND")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "127.0.0.1".to_string());
    let grpc_addr: std::net::SocketAddr = format!("{}:{}", grpc_bind_host, grpc_port).parse()?;
    let mut tonic_builder = Server::builder();

    if grpc_addr.ip().is_loopback() {
        info!("gRPC listening on loopback {} (h2c)", grpc_addr);
    } else {
        warn!(
            "gRPC running in INSECURE mode (h2c) on {} — restrict via firewall or set AEGIS_GRPC_BIND=127.0.0.1",
            grpc_addr
        );
    }

    let mut grpc_shutdown_rx = shutdown_tx.subscribe();
    let grpc_handle = tokio::spawn(async move {
        let shutdown_fut = async move {
            if !*grpc_shutdown_rx.borrow() {
                while grpc_shutdown_rx.changed().await.is_ok() {
                    if *grpc_shutdown_rx.borrow() {
                        break;
                    }
                }
            }
        };
        if let Err(e) = tonic_builder
            .add_service(tonic_svc)
            .serve_with_shutdown(grpc_addr, shutdown_fut)
            .await
        {
            error!("gRPC server failed: {}", e);
        }
    });

    // CORE-147: Log informative message for HTTP + Tunnel
    info!("🌐 Aegis serving HTTP on port {}", http_port);
    info!(
        "   For HTTPS access: cloudflared tunnel --url http://localhost:{}",
        http_port
    );
    info!("   Or run: sudo aegis tunnel");

    // 13. Axum Server
    info!("Starting Axum on port {}", http_port);

    // CORE-146: Cloudflare Tunnel Manager
    {
        let tunnel_url_state = Arc::clone(&state.tunnel_url);
        let mut cf_shutdown_rx = shutdown_tx.subscribe();
        tokio::spawn(async move {
            // CORE-257: verificar que cloudflared está instalado antes de entrar al loop.
            // Si no está, logear una sola vez y salir sin reintentar.
            let cloudflared_present = std::process::Command::new("cloudflared")
                .arg("--version")
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false);

            if !cloudflared_present {
                info!("TunnelManager: cloudflared not installed — tunnel disabled");
                return;
            }

            loop {
                if *cf_shutdown_rx.borrow() {
                    break;
                }
                info!("Tunnel Manager: Starting cloudflared...");
                tokio::select! {
                    res = run_tunnel_and_monitor(http_port, Arc::clone(&tunnel_url_state)) => {
                        match res {
                            Ok(_) => warn!("Tunnel Manager: cloudflared exited normally."),
                            Err(e) => warn!("Tunnel Manager: cloudflared error: {}", e),
                        }
                    }
                    _ = cf_shutdown_rx.changed() => {
                        if *cf_shutdown_rx.borrow() {
                            break;
                        }
                    }
                }

                {
                    let mut lock = tunnel_url_state.write().await;
                    *lock = None;
                }

                if *cf_shutdown_rx.borrow() {
                    break;
                }

                info!("Tunnel Manager: Restarting in 10 seconds...");
                tokio::select! {
                    _ = tokio::time::sleep(std::time::Duration::from_secs(10)) => {}
                    _ = cf_shutdown_rx.changed() => {
                        if *cf_shutdown_rx.borrow() {
                            break;
                        }
                    }
                }
            }
        });
    }

    // Aegis Connect (Epic 54) Persistent WebSocket Tunnel Manager via Orion ID
    {
        let tunnel_url_state = Arc::clone(&state.tunnel_url);
        let data_dir_clone = data_dir.clone();
        let mut connect_shutdown_rx = shutdown_tx.subscribe();
        tokio::spawn(async move {
            use serde::{Deserialize, Serialize};

            #[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
            struct ConnectConfig {
                token: String,
                tenant: String,
                node_id: Option<String>,
                relay_url: Option<String>,
                #[serde(default)]
                public_url: Option<String>,
            }

            // Sync environment variables to config file if present and file doesn't exist
            let env_token = std::env::var("ORION_ID_TOKEN")
                .or_else(|_| std::env::var("AEGIS_CONNECT_TOKEN"))
                .ok();
            let env_tenant = std::env::var("ORION_ID_TENANT")
                .or_else(|_| std::env::var("AEGIS_CONNECT_TENANT"))
                .ok();
            let config_path = data_dir_clone.join("aegis_connect.json");

            if let (Some(tok), Some(ten)) = (env_token, env_tenant) {
                if !config_path.exists() {
                    let default_relay = std::env::var("AEGIS_CONNECT_RELAY")
                        .unwrap_or_else(|_| "ws://127.0.0.1:8083/ws/connect".to_string());
                    let cfg = ConnectConfig {
                        token: tok,
                        tenant: ten,
                        node_id: None,
                        relay_url: Some(default_relay),
                        public_url: std::env::var("AEGIS_CONNECT_PUBLIC_URL").ok(),
                    };
                    if let Ok(content) = serde_json::to_string_pretty(&cfg) {
                        let _ = std::fs::write(&config_path, content);
                    }
                }
            }

            let mut active_task: Option<(tokio::task::JoinHandle<()>, ConnectConfig)> = None;

            loop {
                if *connect_shutdown_rx.borrow() {
                    if let Some((handle, _)) = active_task.take() {
                        handle.abort();
                    }
                    break;
                }

                // Read configuration
                let current_config: Option<ConnectConfig> = if config_path.exists() {
                    if let Ok(content) = std::fs::read_to_string(&config_path) {
                        serde_json::from_str::<ConnectConfig>(&content).ok()
                    } else {
                        None
                    }
                } else {
                    None
                };

                match (&active_task, &current_config) {
                    (Some((_, active_cfg)), Some(curr_cfg)) if active_cfg == curr_cfg => {
                        // Already running the correct tunnel. Do nothing.
                    }
                    (Some(_), _) => {
                        // Configuration changed or removed, stop current tunnel
                        info!("Aegis Connect: Configuration changed or removed. Stopping active tunnel.");
                        if let Some((handle, _)) = active_task.take() {
                            handle.abort();
                        }
                        let mut lock = tunnel_url_state.write().await;
                        *lock = None;
                    }
                    (None, Some(curr_cfg)) => {
                        if !curr_cfg.token.is_empty() && !curr_cfg.tenant.is_empty() {
                            info!(
                                "Aegis Connect: Spawning new tunnel for tenant '{}'",
                                curr_cfg.tenant
                            );
                            let relay = curr_cfg.relay_url.clone().unwrap_or_else(|| {
                                std::env::var("AEGIS_CONNECT_RELAY").unwrap_or_else(|_| {
                                    "ws://127.0.0.1:8083/ws/connect".to_string()
                                })
                            });

                            let client = ank_core::tunnel::TunnelClient::new(
                                relay.clone(),
                                curr_cfg.tenant.clone(),
                                curr_cfg.token.clone(),
                                format!("http://127.0.0.1:{}", http_port),
                            )
                            .with_node_id(curr_cfg.node_id.clone());

                            let handle = tokio::spawn(async move {
                                client.run().await;
                            });
                            let env_public = std::env::var("AEGIS_CONNECT_PUBLIC_URL").ok();
                            let public_override =
                                curr_cfg.public_url.as_deref().or(env_public.as_deref());
                            let relay_identity = curr_cfg
                                .node_id
                                .as_deref()
                                .map(str::trim)
                                .filter(|s| !s.is_empty());
                            let public_url = ank_core::tunnel::derive_public_tunnel_url(
                                &relay,
                                relay_identity.unwrap_or(curr_cfg.tenant.as_str()),
                                public_override,
                            );
                            {
                                let mut lock = tunnel_url_state.write().await;
                                *lock = public_url;
                            }

                            active_task = Some((handle, curr_cfg.clone()));
                        }
                    }
                    (None, None) => {
                        // No config and no tunnel running.
                    }
                }

                tokio::select! {
                    _ = tokio::time::sleep(std::time::Duration::from_secs(5)) => {}
                    _ = connect_shutdown_rx.changed() => {
                        if *connect_shutdown_rx.borrow() {
                            if let Some((handle, _)) = active_task.take() {
                                handle.abort();
                            }
                            break;
                        }
                    }
                }
            }
        });
    }

    let http_server = AegisHttpServer::new(state);
    let serve_res = http_server.serve().await;

    // Graceful shutdown draining sequence (CORE-403)
    let _ = shutdown_tx.send(true);
    let _ = tokio::time::timeout(std::time::Duration::from_secs(3), grpc_handle).await;
    orchestrator_shutdown.agy_runner.shutdown().await;
    whatsapp_shutdown.shutdown().await;
    browser_shutdown.shutdown().await;
    ank_core::enclave::TenantDB::evict_all();
    if let Err(e) = citadel_shutdown.lock().await.enclave.checkpoint().await {
        warn!("MasterEnclave WAL checkpoint on shutdown failed: {}", e);
    }
    info!("Aegis Core graceful shutdown complete.");

    serve_res?;

    Ok(())
}

fn main() -> Result<()> {
    load_env_file();

    let args: Vec<String> = std::env::args().collect();

    if args.contains(&"--version".to_string()) || args.contains(&"-v".to_string()) {
        // CORE-329: CI builds inject the PRODUCT version (the release tag,
        // e.g. "v0.2.0", or "nightly") so users can tell which release
        // they're running — the crate version alone confused the v0.2.0
        // launch ("aegis update said v0.1.89, not 0.2.0").
        match option_env!("AEGIS_PRODUCT_VERSION") {
            Some(product) if !product.is_empty() => {
                println!("Aegis Core v{} ({})", env!("CARGO_PKG_VERSION"), product)
            }
            _ => println!("Aegis Core v{}", env!("CARGO_PKG_VERSION")),
        }
        return Ok(());
    }

    #[cfg(windows)]
    {
        if args.contains(&"--service".to_string()) {
            if let Err(e) = windows_service_impl::run() {
                eprintln!("[ERROR] Failed to start Windows service: {}", e);
                std::process::exit(1);
            }
            return Ok(());
        }
        // CORE-326: services registered by pre-#331 installers have a bare
        // ImagePath (no --service). Under the SCM that used to boot console
        // mode, never complete the handshake, and get killed at 30s with
        // ERROR 1053. Try the dispatcher opportunistically: when the SCM
        // launched us it succeeds (and blocks until service stop); from a
        // real console it fails instantly with
        // ERROR_FAILED_SERVICE_CONTROLLER_CONNECT and we fall through.
        if std::env::var("AEGIS_DATA_DIR").is_err() && windows_service_impl::try_dispatch_legacy() {
            return Ok(());
        }
    }

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;

    rt.block_on(async { run_server().await })
}

#[cfg(windows)]
mod windows_service_impl {
    use super::*;
    use std::time::Duration;
    use windows_service::{
        define_windows_service,
        service::{
            ServiceControl, ServiceControlAccept, ServiceExitCode, ServiceState, ServiceStatus,
            ServiceType,
        },
        service_control_handler::{self, ServiceControlHandlerResult},
        service_dispatcher,
    };

    define_windows_service!(ffi_service_main, service_main);

    pub fn run() -> Result<()> {
        service_dispatcher::start("AegisOS", ffi_service_main)
            .map_err(|e| anyhow::anyhow!("SCM dispatcher error: {}", e))
    }

    /// CORE-326: opportunistic dispatch for legacy service registrations
    /// whose ImagePath lacks `--service`. Returns true when the process ran
    /// as a Windows service (the dispatcher blocks until service stop);
    /// false when not launched by the SCM, in which case the caller should
    /// proceed with console mode. Any dispatcher error is treated as "not
    /// under the SCM" — the failure mode is identical to the old behavior.
    pub fn try_dispatch_legacy() -> bool {
        service_dispatcher::start("AegisOS", ffi_service_main).is_ok()
    }

    fn service_main(_args: Vec<std::ffi::OsString>) {
        if let Err(e) = run_service() {
            eprintln!("[ERROR] Windows service failed: {}", e);
            std::process::exit(1);
        }
    }

    fn run_service() -> Result<()> {
        let (shutdown_tx, _) = tokio::sync::watch::channel(false);
        let scm_shutdown_tx = shutdown_tx.clone();
        let event_handler = move |control_event| match control_event {
            ServiceControl::Stop | ServiceControl::Shutdown => {
                let _ = scm_shutdown_tx.send(true);
                ServiceControlHandlerResult::NoError
            }
            _ => ServiceControlHandlerResult::NotImplemented,
        };

        let status_handle = service_control_handler::register("AegisOS", event_handler)?;

        status_handle.set_service_status(ServiceStatus {
            service_type: ServiceType::OWN_PROCESS,
            current_state: ServiceState::StartPending,
            controls_accepted: ServiceControlAccept::empty(),
            exit_code: ServiceExitCode::Win32(0),
            checkpoint: 0,
            wait_hint: Duration::from_secs(30),
            process_id: None,
        })?;

        let rt = tokio::runtime::Runtime::new()?;
        let res = rt.block_on(async {
            status_handle.set_service_status(ServiceStatus {
                service_type: ServiceType::OWN_PROCESS,
                current_state: ServiceState::Running,
                controls_accepted: ServiceControlAccept::STOP,
                exit_code: ServiceExitCode::Win32(0),
                checkpoint: 0,
                wait_hint: Duration::from_secs(0),
                process_id: None,
            })?;

            super::run_server_with_shutdown(shutdown_tx).await
        });

        let _ = status_handle.set_service_status(ServiceStatus {
            service_type: ServiceType::OWN_PROCESS,
            current_state: ServiceState::Stopped,
            controls_accepted: ServiceControlAccept::empty(),
            exit_code: ServiceExitCode::Win32(if res.is_ok() { 0 } else { 1 }),
            checkpoint: 0,
            wait_hint: Duration::from_secs(0),
            process_id: None,
        });

        res
    }
}

async fn run_tunnel_and_monitor(
    port: u16,
    tunnel_url_state: Arc<RwLock<Option<String>>>,
) -> Result<()> {
    use std::process::Stdio;
    use tokio::io::{AsyncBufReadExt, BufReader};
    use tokio::process::Command;

    // CORE-147: Support both Linux and Windows binary paths
    let bin = if cfg!(windows) {
        "cloudflared.exe"
    } else if std::path::Path::new("/usr/bin/cloudflared").exists() {
        "/usr/bin/cloudflared"
    } else if std::path::Path::new("/usr/local/bin/cloudflared").exists() {
        "/usr/local/bin/cloudflared"
    } else {
        "cloudflared"
    };

    let mut child = Command::new(bin)
        .args(["tunnel", "--url", &format!("http://localhost:{}", port)])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| anyhow::anyhow!("Failed to spawn {}: {}. Is it installed?", bin, e))?;

    let stderr = child
        .stderr
        .take()
        .context("Failed to capture cloudflared stderr")?;

    let mut lines = BufReader::new(stderr).lines();
    let mut url_found = false;

    // Monitor stderr for the URL and keeps reading to prevent buffer fill
    while let Ok(Some(line)) = lines.next_line().await {
        if !url_found {
            if let Some(url) = extract_tunnel_url(&line) {
                info!("Cloudflare tunnel active: {}", url);
                {
                    let mut lock = tunnel_url_state.write().await;
                    *lock = Some(url);
                }
                url_found = true;
            }
        }
        // Log tunnel output for debugging (optional, keep it quiet for now)
        // tracing::debug!("cloudflared: {}", line);
    }

    let status = child.wait().await?;
    if !status.success() {
        anyhow::bail!("cloudflared exited with status: {}", status);
    }

    Ok(())
}

fn extract_tunnel_url(line: &str) -> Option<String> {
    if line.contains("trycloudflare.com") {
        line.split_whitespace()
            .find(|s| s.starts_with("https://") && s.contains("trycloudflare.com"))
            .map(|s| s.to_string())
    } else {
        None
    }
}
