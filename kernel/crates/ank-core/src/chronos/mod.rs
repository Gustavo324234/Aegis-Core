pub mod anticipatory;
pub mod cascade;
pub mod lookahead;
pub mod night_shift;
pub mod sensors;

use chrono::{DateTime, Timelike, Utc};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use tokio::sync::{mpsc, RwLock};
use tokio::time::{sleep, Duration};
use tokio_stream::StreamExt;
use tracing::{error, info};

use crate::chal::CognitiveHAL;
use crate::enclave::{MasterEnclave, TenantDB};
use crate::pcb::PCB;
use crate::proactive_outbox::ProactiveOutboxRouter;
use crate::scheduler::{SchedulerEvent, SharedScheduler};
use crate::vcm::swap::LanceSwapManager;

pub const KV_CHRONOS_CONSOLIDATED_HASH: &str = "chronos_last_consolidated_hash";

#[derive(Clone)]
pub struct ChronosRuntimeDeps {
    pub master_enclave: Arc<MasterEnclave>,
    pub hal: Arc<CognitiveHAL>,
    pub http_client: Arc<reqwest::Client>,
    pub outbox_router: Arc<ProactiveOutboxRouter>,
    pub live_sessions: Arc<RwLock<HashMap<String, String>>>,
}

/// --- CHRONOS DAEMON ---
/// Responsable de la asimilación de memoria a largo plazo y consolidación semántica.
pub struct ChronosDaemon {
    /// Referencia al Scheduler para monitorear inactividad e inyectar tareas.
    scheduler: SharedScheduler,
    /// Referencia al Swap Manager para persistencia semántica (L3).
    #[allow(dead_code)]
    swap_manager: Arc<LanceSwapManager>,
    /// Canal de comunicación para enviar eventos al Scheduler.
    event_tx: mpsc::Sender<SchedulerEvent>,
    /// Tiempo de inactividad necesario para iniciar la consolidación.
    idle_threshold: chrono::Duration,
    /// Tiempo mínimo entre tareas de consolidación para evitar saturación.
    cooldown: chrono::Duration,
    /// Timestamp de la última consolidación ejecutada.
    last_consolidation: Arc<RwLock<DateTime<Utc>>>,
    /// Timestamp del último lookahead proactivo (cada 4 horas).
    last_lookahead: Arc<RwLock<DateTime<Utc>>>,
    /// Timestamp del último poll de sensores Google Calendar / Gmail (cada 15 min).
    last_sensor_poll: Arc<RwLock<DateTime<Utc>>>,
    /// Dependencias opcionales v2 para Server Tick 24/7, cascada y persistencia.
    runtime: Option<ChronosRuntimeDeps>,
    /// CORE-470: configuración, wake reactivo y guardia single-flight del motor anticipatorio.
    anticipatory_cfg: anticipatory::AnticipatoryConfig,
    anticipatory_wake: anticipatory::AnticipatoryWakeHandle,
    anticipatory_inflight: anticipatory::SingleFlight,
    last_anticipatory_sweep: Arc<RwLock<DateTime<Utc>>>,
    last_autodev_tick: Arc<RwLock<DateTime<Utc>>>,
}

impl ChronosDaemon {
    pub fn new(
        scheduler: SharedScheduler,
        swap_manager: Arc<LanceSwapManager>,
        event_tx: mpsc::Sender<SchedulerEvent>,
        idle_minutes: i64,
        cooldown_hours: i64,
    ) -> Self {
        Self {
            scheduler,
            swap_manager,
            event_tx,
            idle_threshold: chrono::Duration::minutes(idle_minutes),
            cooldown: chrono::Duration::hours(cooldown_hours),
            last_consolidation: Arc::new(RwLock::new(Utc::now() - chrono::Duration::days(1))), // Init in the past
            last_lookahead: Arc::new(RwLock::new(Utc::now() - chrono::Duration::hours(5))),
            last_sensor_poll: Arc::new(RwLock::new(Utc::now() - chrono::Duration::minutes(20))),
            runtime: None,
            anticipatory_cfg: anticipatory::AnticipatoryConfig::default(),
            anticipatory_wake: anticipatory::AnticipatoryWakeHandle::new(),
            anticipatory_inflight: anticipatory::SingleFlight::default(),
            last_anticipatory_sweep: Arc::new(RwLock::new(Utc::now() - chrono::Duration::hours(1))),
            last_autodev_tick: Arc::new(RwLock::new(Utc::now() - chrono::Duration::minutes(10))),
        }
    }

    pub fn with_runtime(mut self, deps: ChronosRuntimeDeps) -> Self {
        self.runtime = Some(deps);
        self
    }

    pub fn with_anticipatory_config(mut self, cfg: anticipatory::AnticipatoryConfig) -> Self {
        self.anticipatory_cfg = cfg;
        self
    }

    pub fn anticipatory_wake_handle(&self) -> anticipatory::AnticipatoryWakeHandle {
        self.anticipatory_wake.clone()
    }

    /// Inicia el bucle infinito del demonio en un hilo de background.
    pub fn start(self) {
        let (_tx, rx) = tokio::sync::watch::channel(false);
        self.start_with_shutdown(rx);
    }

    /// Inicia ChronosDaemon v2 con apagado ordenado vía `shutdown_rx`.
    pub fn start_with_shutdown(self, mut shutdown_rx: tokio::sync::watch::Receiver<bool>) {
        anticipatory::register_global_wake(self.anticipatory_wake.clone());
        let wake = self.anticipatory_wake.clone();
        let debounce = self.anticipatory_cfg.debounce;
        tokio::spawn(async move {
            info!("Chronos Daemon v2 started. Monitoring 24/7 ticks & idle states...");

            loop {
                tokio::select! {
                    _ = sleep(Duration::from_secs(30)) => {}
                    _ = wake.notified() => {
                        // CORE-470: micro-debounce reactivo para coalescer ráfagas.
                        sleep(debounce).await;
                    }
                    _ = shutdown_rx.changed() => {
                        if *shutdown_rx.borrow() {
                            info!("Chronos Daemon v2 shutting down cleanly.");
                            break;
                        }
                    }
                }

                if *shutdown_rx.borrow() {
                    break;
                }

                if let Err(e) = self.run_server_tick().await {
                    error!("Chronos server tick failed: {}", e);
                }
                if let Err(e) = self.run_step().await {
                    error!("Chronos execution step failed: {}", e);
                }
                let pending = wake.take_pending();
                self.run_anticipatory_pass(pending).await;
            }
        });
    }

    /// CORE-470: camino reactivo (tenants despertados) + barrido periódico
    /// de 10-15 min para oportunidades basadas en el paso del tiempo.
    async fn run_anticipatory_pass(&self, pending: Vec<String>) {
        let Some(ref rt) = self.runtime else {
            return;
        };
        let tenants = self.resolve_active_tenants().await;
        let map = anticipatory::active_tenant_map(&tenants);
        let sweep_due = {
            let last = self.last_anticipatory_sweep.read().await;
            let interval = chrono::Duration::from_std(self.anticipatory_cfg.sweep_interval)
                .unwrap_or_else(|_| chrono::Duration::minutes(12));
            Utc::now() - *last >= interval
        };
        if sweep_due {
            let mut last = self.last_anticipatory_sweep.write().await;
            *last = Utc::now();
        }
        let mut targets: HashSet<String> = pending.into_iter().collect();
        if sweep_due {
            for (tenant_id, _, _) in &tenants {
                targets.insert(tenant_id.clone());
            }
        }
        if targets.is_empty() {
            return;
        }
        let now = Utc::now();
        for tenant_id in targets {
            let Some((session_key, budget)) = map.get(&tenant_id).cloned() else {
                continue;
            };
            if let Err(e) = anticipatory::run_anticipatory_cycle(
                &tenant_id,
                &session_key,
                budget,
                now,
                &self.anticipatory_cfg,
                &self.anticipatory_inflight,
                Some(rt.hal.clone()),
                Some(&rt.outbox_router),
            )
            .await
            {
                error!(tenant = %tenant_id, "Anticipatory cycle failed: {}", e);
            }
        }
    }

    /// Determina si el sistema está en estado IDLE (Inactivo).
    /// El estado IDLE se alcanza si no hay tareas en ejecución, colas vacías,
    /// y ha pasado suficiente tiempo desde la última actividad.
    pub async fn check_idle_state(&self) -> bool {
        let scheduler = self.scheduler.read().await;

        // Reglas de Inactividad SRE:
        let alu_free = scheduler.current_running.is_empty();
        let ready_empty = scheduler.ready_queue.is_empty();
        let waiting_empty = scheduler.waiting_queue.is_empty();
        let time_since_activity = Utc::now() - scheduler.last_activity;
        let is_quiet = time_since_activity > self.idle_threshold;

        alu_free && ready_empty && waiting_empty && is_quiet
    }

    /// Construye un PCB de baja prioridad para la tarea de consolidación.
    /// Esta tarea instruye a la ALU a resumir y extraer entidades y hechos personales.
    pub fn build_consolidation_pcb(&self, tenant_id: &str, raw_text: &str) -> PCB {
        let l1_prompt = format!(
            "Analizá los siguientes fragmentos recientes de conversación con el usuario y extraé hechos personales implícitos o explícitos que valga la pena recordar a largo plazo (gustos, horarios, familia, salud, proyectos, preferencias).\n\
            Respondé estrictamente en formato JSON: {{\"summary\": \"...\", \"tags\": [\"...\"], \"facts\": [{{\"category\": \"preferencias|rutina|salud|trabajo|general\", \"fact\": \"...\"}}], \"open_loops\": [{{\"kind\": \"user_promised|waiting_on_person\", \"person_hint\": \"...\", \"topic\": \"...\", \"due_at\": \"YYYY-MM-DD HH:MM\"}}]}}\n\n\
            CONVERSATION / EVENTS:\n{}",
            raw_text
        );

        // Prioridad 1: Misión de background, se pausa si llega tráfico del usuario.
        let mut pcb = PCB::new("ChronosConsolidator".to_string(), 1, l1_prompt);
        pcb.tenant_id = Some(tenant_id.to_string());
        pcb
    }

    /// Resuelve sin duplicados la unión de tenants 24/7 y sesiones vivas en memoria.
    async fn resolve_active_tenants(&self) -> Vec<(String, String, u32)> {
        let Some(ref rt) = self.runtime else {
            return Vec::new();
        };
        let mut seen: HashSet<String> = HashSet::new();
        let mut out: Vec<(String, String, u32)> = Vec::new();

        if let Ok(list) = rt.master_enclave.list_active_24_7_tenants().await {
            for cfg in list {
                if seen.insert(cfg.tenant_id.clone()) {
                    out.push((cfg.tenant_id, cfg.session_key_hash, cfg.daily_llm_budget));
                }
            }
        }

        let live = rt.live_sessions.read().await;
        for (tid, sk) in live.iter() {
            if !sk.is_empty() && seen.insert(tid.clone()) {
                out.push((tid.clone(), sk.clone(), 30));
            }
        }
        out
    }

    /// Server Tick central cada 30s: dispara recordatorios vencidos y ejecuta cascada periódica.
    pub async fn run_server_tick(&self) -> anyhow::Result<()> {
        let Some(ref rt) = self.runtime else {
            return Ok(());
        };
        let tenants = self.resolve_active_tenants().await;
        if tenants.is_empty() {
            return Ok(());
        }

        for (tenant_id, session_key, daily_budget) in &tenants {
            let tid = tenant_id.clone();
            let sk = session_key.clone();
            if let Ok(fired) = TenantDB::with_async(tid.clone(), sk.clone(), |db| {
                db.fire_due_reminders(chrono::Local::now())
            })
            .await
            {
                for rem in fired {
                    let desc = rem
                        .get("description")
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    let next = rem.get("next_remind_at").and_then(|v| v.as_str());
                    let hist_line = if let Some(n) = next {
                        format!("⏰ Recordatorio: {} (próximo: {})", desc, n)
                    } else {
                        format!("⏰ Recordatorio: {}", desc)
                    };
                    let _ =
                        Self::append_chat_history_line(tenant_id, "ASSISTANT", &hist_line).await;

                    let has_ws = rt.outbox_router.has_active_ws(tenant_id).await;
                    if has_ws {
                        rt.outbox_router
                            .emit_realtime(tenant_id, "reminder_due", rem.clone());
                    } else {
                        let _ = rt
                            .outbox_router
                            .dispatch(tenant_id, session_key, None, &hist_line, "high", Some(rem))
                            .await;
                    }
                }
            }

            // CORE-468: drenar reintentos vencidos del outbox proactivo.
            let _ = rt
                .outbox_router
                .drain_due_retries(tenant_id, session_key, Utc::now())
                .await;

            // Watchers vencidos: Nivel 0 SHA-256 diff, solo escala a Nivel 1/2 si hubo cambios.
            if let Ok(signals) =
                lookahead::check_due_web_watchers(tenant_id, session_key, &rt.http_client).await
            {
                for sig in signals {
                    let _ = cascade::evaluate_signal_cascade(
                        tenant_id,
                        session_key,
                        *daily_budget,
                        sig,
                        &rt.hal,
                        &rt.outbox_router,
                    )
                    .await;
                }
            }
        }

        // Lookahead determinístico cada 4 horas (cumpleaños + choques de agenda).
        let should_lookahead = {
            let last = self.last_lookahead.read().await;
            Utc::now() - *last >= chrono::Duration::hours(4)
        };
        if should_lookahead {
            {
                let mut last = self.last_lookahead.write().await;
                *last = Utc::now();
            }
            let today = chrono::Local::now().date_naive();
            for (tenant_id, session_key, _) in &tenants {
                let items_res =
                    TenantDB::with_async(tenant_id.clone(), session_key.clone(), move |db| {
                        let mut items = lookahead::scan_upcoming_birthdays(db, today)?;
                        let overlaps = lookahead::scan_reminder_overlaps(db, today)?;
                        items.extend(overlaps);
                        Ok(items)
                    })
                    .await;
                if let Ok(items) = items_res {
                    for (prop_id, summary) in items {
                        let _ = rt
                            .outbox_router
                            .dispatch(
                                tenant_id,
                                session_key,
                                Some(prop_id),
                                &summary,
                                "normal",
                                None,
                            )
                            .await;
                    }
                }
            }
        }

        // Sensores Google Calendar + Gmail (cada 15 min) + Morning Pulse diario.
        let should_poll_sensors = {
            let last = self.last_sensor_poll.read().await;
            Utc::now() - *last >= chrono::Duration::minutes(15)
        };
        if should_poll_sensors {
            {
                let mut last = self.last_sensor_poll.write().await;
                *last = Utc::now();
            }
            let now_local = chrono::Local::now();
            let today = now_local.date_naive();
            let now_hhmm = format!("{:02}:{:02}", now_local.hour(), now_local.minute());

            for (tenant_id, session_key, daily_budget) in &tenants {
                let _ = sensors::run_google_sensors_for_tenant(
                    tenant_id,
                    session_key,
                    *daily_budget,
                    &rt.http_client,
                    &rt.hal,
                    &rt.outbox_router,
                )
                .await;

                let pulse_hhmm = rt
                    .master_enclave
                    .get_tenant_24_7_config(tenant_id)
                    .await
                    .ok()
                    .flatten()
                    .map(|c| c.quiet_hours_end)
                    .unwrap_or_else(|| "08:30".to_string());
                let now_str = now_hhmm.clone();
                if let Ok(Some(pulse_msg)) =
                    TenantDB::with_async(tenant_id.clone(), session_key.clone(), move |db| {
                        sensors::build_morning_pulse_if_due(db, today, &now_str, &pulse_hhmm)
                    })
                    .await
                {
                    let _ = rt
                        .outbox_router
                        .dispatch(tenant_id, session_key, None, &pulse_msg, "normal", None)
                        .await;
                }
            }
        }

        // Autonomous 24/7 / Night Shift AutoDev tick (every 3 minutes, independent of chat activity).
        let should_run_autodev = {
            let last = self.last_autodev_tick.read().await;
            Utc::now() - *last >= chrono::Duration::minutes(3)
        };
        if should_run_autodev {
            {
                let mut last = self.last_autodev_tick.write().await;
                *last = Utc::now();
            }
            if let Some(orch) = rt.hal.agent_orchestrator.read().await.clone() {
                for (tenant_id, session_key, _) in &tenants {
                    let _ = night_shift::run_night_shift_for_tenant(
                        tenant_id,
                        session_key,
                        &orch,
                        Some(&rt.outbox_router),
                        false,
                    )
                    .await;
                }
            }
        }

        Ok(())
    }

    async fn append_chat_history_line(
        tenant_id: &str,
        role: &str,
        text: &str,
    ) -> anyhow::Result<()> {
        crate::enclave::validate_tenant_id(tenant_id)?;
        let base_dir = std::env::var("AEGIS_DATA_DIR").unwrap_or_else(|_| ".".to_string());
        let path = std::path::Path::new(&base_dir)
            .join("users")
            .join(tenant_id)
            .join("workspace")
            .join("chat_history.log");
        if let Some(parent) = path.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        let ts = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
        let line = format!("[{}] {}: {}\n", ts, role, text.replace('\n', " "));
        use tokio::io::AsyncWriteExt;
        let mut file = tokio::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .await?;
        file.write_all(line.as_bytes()).await?;
        Ok(())
    }

    fn load_tenant_recent_chat_lines(tenant_id: &str) -> Option<String> {
        crate::enclave::validate_tenant_id(tenant_id).ok()?;
        let base_dir = std::env::var("AEGIS_DATA_DIR").unwrap_or_else(|_| ".".to_string());
        let path = std::path::Path::new(&base_dir)
            .join("users")
            .join(tenant_id)
            .join("workspace")
            .join("chat_history.log");
        let content = std::fs::read_to_string(path).ok()?;
        let lines: Vec<&str> = content.lines().rev().take(40).collect();
        let recent = lines.into_iter().rev().collect::<Vec<&str>>().join("\n");
        if recent.trim().is_empty() {
            None
        } else {
            Some(recent)
        }
    }

    /// Punto de entrada para la ejecución del demonio (Loop lógico).
    pub async fn run_step(&self) -> anyhow::Result<()> {
        // 1. Verificar Cooldown (Prevenir saturación)
        {
            let last = self.last_consolidation.read().await;
            if Utc::now() - *last < self.cooldown {
                return Ok(()); // En periodo de enfriamiento
            }
        }

        // 2. Verificar estado IDLE
        if self.check_idle_state().await {
            info!("Kernel Idle & Cooldown expired. Chronos inyecting consolidation task...");

            // Actualizar timestamp de consolidación antes de inyectar
            {
                let mut last = self.last_consolidation.write().await;
                *last = Utc::now();
            }

            if let Some(ref rt) = self.runtime {
                let tenants = self.resolve_active_tenants().await;
                for (tenant_id, session_key, daily_budget) in tenants {
                    let Some(recent) = Self::load_tenant_recent_chat_lines(&tenant_id) else {
                        continue;
                    };
                    let chat_hash = lookahead::sha256_hex(&recent);
                    let hash_clone = chat_hash.clone();
                    let should_run =
                        TenantDB::with_async(tenant_id.clone(), session_key.clone(), move |db| {
                            let prev = db.get_kv(KV_CHRONOS_CONSOLIDATED_HASH)?;
                            if prev.as_deref() == Some(hash_clone.as_str()) {
                                return Ok(false);
                            }
                            cascade::try_consume_daily_llm_budget(db, daily_budget)
                        })
                        .await
                        .unwrap_or(false);

                    if !should_run {
                        continue;
                    }

                    let mut pcb = self.build_consolidation_pcb(&tenant_id, &recent);
                    pcb.session_key = Some(session_key.clone());
                    let shared_pcb = Arc::new(RwLock::new(pcb));
                    if let Ok(mut stream) = rt.hal.clone().route_and_execute(shared_pcb, None).await
                    {
                        let mut full_resp = String::new();
                        while let Some(chunk_res) = stream.next().await {
                            if let Ok(chunk) = chunk_res {
                                full_resp.push_str(&chunk);
                            }
                        }
                        let resp_clone = full_resp.clone();
                        let hash_save = chat_hash.clone();
                        if let Ok(saved) = TenantDB::with_async(
                            tenant_id.clone(),
                            session_key.clone(),
                            move |db| {
                                let count = cascade::persist_consolidated_facts(db, &resp_clone)?;
                                db.set_kv(KV_CHRONOS_CONSOLIDATED_HASH, &hash_save)?;
                                Ok(count)
                            },
                        )
                        .await
                        {
                            info!(tenant = %tenant_id, saved, "Chronos nocturnal consolidation persisted facts");
                        }
                    }
                    if let Some(orch) = rt.hal.agent_orchestrator.read().await.clone() {
                        let _ = night_shift::run_night_shift_for_tenant(
                            &tenant_id,
                            &session_key,
                            &orch,
                            Some(&rt.outbox_router),
                            false,
                        )
                        .await;
                    }
                    if let Some(ws_root) = night_shift::resolve_project_root_for_tenant(
                        &tenant_id,
                        &session_key,
                        false,
                    ) {
                        let prewarm_root = ws_root.clone();
                        tokio::spawn(async move {
                            let _ = night_shift::maybe_prewarm_worktree(&prewarm_root).await;
                        });
                    }
                }
                return Ok(());
            }

            let (tenant_id, raw_text) = Self::load_latest_tenant_chat_log();
            let pcb = self.build_consolidation_pcb(&tenant_id, &raw_text);

            self.event_tx
                .send(SchedulerEvent::ScheduleTask(Box::new(pcb)))
                .await
                .map_err(|e| anyhow::anyhow!("Failed to send consolidation task: {}", e))?;
        }
        Ok(())
    }

    /// Lee el historial real más reciente (`users/<tenant>/workspace/chat_history.log`)
    /// para alimentar la consolidación nocturna de Chronos (`CORE-376`).
    fn load_latest_tenant_chat_log() -> (String, String) {
        let base_dir = std::env::var("AEGIS_DATA_DIR").unwrap_or_else(|_| ".".to_string());
        let users_dir = std::path::Path::new(&base_dir).join("users");
        let mut newest: Option<(std::time::SystemTime, String, std::path::PathBuf)> = None;

        if let Ok(entries) = std::fs::read_dir(&users_dir) {
            for entry in entries.flatten() {
                let tenant = entry.file_name().to_string_lossy().to_string();
                if tenant.starts_with("test_") {
                    continue;
                }
                let candidate = entry.path().join("workspace").join("chat_history.log");
                if let Ok(meta) = std::fs::metadata(&candidate) {
                    if meta.len() > 0 {
                        let mtime = meta.modified().unwrap_or(std::time::SystemTime::UNIX_EPOCH);
                        if newest.as_ref().map(|(t, _, _)| mtime > *t).unwrap_or(true) {
                            newest = Some((mtime, tenant, candidate));
                        }
                    }
                }
            }
        }

        if let Some((_, tenant, path)) = newest {
            if let Ok(content) = std::fs::read_to_string(&path) {
                let lines: Vec<&str> = content.lines().rev().take(40).collect();
                let recent = lines.into_iter().rev().collect::<Vec<&str>>().join("\n");
                if !recent.trim().is_empty() {
                    return (tenant, recent);
                }
            }
        }

        (
            "default".to_string(),
            "ACTIVITY LOG: No recent user conversation turns pending consolidation.".to_string(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scheduler::{persistence, CognitiveScheduler};
    use anyhow::Context;
    use tokio::sync::RwLock;

    #[tokio::test]
    async fn test_idle_detection_logic() {
        let scheduler = Arc::new(RwLock::new(CognitiveScheduler::new(Arc::new(
            persistence::MockPersistor,
        ))));
        let swap = Arc::new(LanceSwapManager::new("./tmp/test_swap"));
        let (tx, _rx) = mpsc::channel(32);

        // Umbral de 1 minuto, cooldown 1 hora
        let chronos = ChronosDaemon::new(scheduler.clone(), swap, tx, 1, 1);

        // Caso 1: Nuevo scheduler (recién creado, last_activity es now())
        // No debería ser idle porque 0 mins < 1 min umbral
        assert!(!chronos.check_idle_state().await);

        // Caso 2: Forzamos la inactividad moviendo el reloj hacia atrás
        {
            let mut sched_w = scheduler.write().await;
            sched_w.last_activity = Utc::now() - chrono::Duration::minutes(2);
        }
        assert!(chronos.check_idle_state().await);

        // Caso 3: Inyectamos una tarea (deja de ser idle)
        {
            let mut sched_w = scheduler.write().await;
            sched_w.current_running.push("proc_1".to_string());
        }
        assert!(!chronos.check_idle_state().await);
    }

    #[tokio::test]
    async fn test_chronos_scheduling_injection() -> anyhow::Result<()> {
        let scheduler = Arc::new(RwLock::new(CognitiveScheduler::new(Arc::new(
            persistence::MockPersistor,
        ))));
        let swap = Arc::new(LanceSwapManager::new("./tmp/test_swap_inj"));
        let (tx, mut rx) = mpsc::channel(32);

        let chronos = ChronosDaemon::new(scheduler.clone(), swap, tx, 0, 0); // 0 threshold for immediate action

        // Obligamos a last_activity a estar un poco en el pasado para asegurar IDLE
        {
            let mut sched_w = scheduler.write().await;
            sched_w.last_activity = Utc::now() - chrono::Duration::seconds(1);
        }

        chronos
            .run_step()
            .await
            .context("Run step should succeed")?;

        // Verificamos que se envió el evento de ScheduleTask
        let event = rx.try_recv().context("Should have received an event")?;
        if let SchedulerEvent::ScheduleTask(pcb) = event {
            assert_eq!(pcb.process_name, "ChronosConsolidator");
            assert_eq!(pcb.priority, 1);
            assert_eq!(pcb.tenant_id.as_deref(), Some("default"));
        } else {
            anyhow::bail!("Received wrong event type");
        }
        Ok(())
    }

    #[test]
    fn test_core_376_build_consolidation_pcb_with_tenant() {
        let scheduler = Arc::new(RwLock::new(CognitiveScheduler::new(Arc::new(
            persistence::MockPersistor,
        ))));
        let swap = Arc::new(LanceSwapManager::new("./tmp/test_swap_pcb"));
        let (tx, _rx) = mpsc::channel(32);
        let chronos = ChronosDaemon::new(scheduler, swap, tx, 1, 1);

        let pcb = chronos.build_consolidation_pcb("alex", "Usuario dijo que le gusta el café.");
        assert_eq!(pcb.tenant_id.as_deref(), Some("alex"));
        assert!(pcb.memory_pointers.l1_instruction.contains("facts"));
        assert!(pcb
            .memory_pointers
            .l1_instruction
            .contains("Usuario dijo que le gusta el café."));
    }

    #[test]
    fn test_chronos_budget_and_level0_dedup() -> anyhow::Result<()> {
        // CORE-471: aislamiento con lock para no pisar AEGIS_DATA_DIR de
        // tests concurrentes que también abren TenantDB.
        let _env = crate::enclave::ScopedTestDataDir::new()?;
        let db = TenantDB::open("test_chronos_v2", "test_key_chronos")?;

        // Daily LLM budget enforcement
        assert!(cascade::try_consume_daily_llm_budget(&db, 2)?);
        assert!(cascade::try_consume_daily_llm_budget(&db, 2)?);
        assert!(!cascade::try_consume_daily_llm_budget(&db, 2)?);

        // Feedback threshold elevation when dismissed >= 5 and approved == 0
        assert!((cascade::confidence_threshold_for_feedback(0, 5) - 0.95).abs() < f64::EPSILON);
        assert!((cascade::confidence_threshold_for_feedback(1, 5) - 0.70).abs() < f64::EPSILON);

        // Level 0 web_text normalization + SHA-256 dedup
        let h1 = lookahead::sha256_hex(&lookahead::normalize_web_text("Hola   mundo\n\t2026"));
        let h2 = lookahead::sha256_hex(&lookahead::normalize_web_text("Hola mundo 2026"));
        assert_eq!(h1, h2);

        // Nocturnal consolidation fact persistence
        let saved = cascade::persist_consolidated_facts(
            &db,
            r#"{"summary":"ok","facts":[{"category":"rutina","fact":"Toma café a las 8am"}]}"#,
        )?;
        assert_eq!(saved, 1);

        // Morning pulse deduplication (max 1 per local calendar date)
        let today = chrono::NaiveDate::from_ymd_opt(2026, 12, 4).unwrap();
        let pulse1 = sensors::build_morning_pulse_if_due(&db, today, "08:35", "08:30")?;
        assert!(pulse1.is_some());
        let pulse2 = sensors::build_morning_pulse_if_due(&db, today, "09:00", "08:30")?;
        assert!(pulse2.is_none());

        // Gmail Level 0 keyword triage
        assert!(sensors::classify_gmail_level0(
            "Confirmación de reserva de vuelo",
            "Check-in abierto"
        ));
        assert!(!sensors::classify_gmail_level0(
            "Newsletter semanal",
            "Ofertas de verano"
        ));

        Ok(())
    }
}
