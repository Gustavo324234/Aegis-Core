pub mod correlation;
pub mod open_loops;
pub mod readonly_tools;
#[cfg(test)]
mod tests;
pub mod worker;

use crate::chal::CognitiveHAL;
use crate::chronos::lookahead::sha256_hex;
use crate::enclave::{format_db_datetime, NewOpportunity, NewProactiveSignal, TenantDB};
use crate::proactive_outbox::ProactiveOutboxRouter;
use anyhow::Result;
use chrono::{DateTime, Local, Timelike, Utc};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tokio::sync::Notify;
use tracing::info;

pub use correlation::{
    correlate, CorrelatedOpportunity, SignalRecord, CRITICAL_SINGLE_SOURCE_KINDS,
};

/// CORE-470: configuración del motor anticipatorio híbrido.
#[derive(Debug, Clone)]
pub struct AnticipatoryConfig {
    /// Micro-debounce reactivo por tenant (25s en producción, inyectable en tests).
    pub debounce: Duration,
    /// Barrido periódico (10–15 min).
    pub sweep_interval: Duration,
    pub max_signals_scanned: u32,
    pub max_opportunities_created: u32,
    pub max_dispatches: u32,
}

impl Default for AnticipatoryConfig {
    fn default() -> Self {
        Self {
            debounce: Duration::from_secs(25),
            sweep_interval: Duration::from_secs(12 * 60),
            max_signals_scanned: 20,
            max_opportunities_created: 5,
            max_dispatches: 3,
        }
    }
}

/// Handle de despertar reactivo: los productores llaman `notify_signal(tenant)`
/// y el `ChronosDaemon` coalesce la ráfaga con micro-debounce.
#[derive(Clone)]
pub struct AnticipatoryWakeHandle {
    notify: Arc<Notify>,
    pending: Arc<Mutex<HashSet<String>>>,
}

impl Default for AnticipatoryWakeHandle {
    fn default() -> Self {
        Self::new()
    }
}

impl AnticipatoryWakeHandle {
    pub fn new() -> Self {
        Self {
            notify: Arc::new(Notify::new()),
            pending: Arc::new(Mutex::new(HashSet::new())),
        }
    }

    pub fn notify_signal(&self, tenant_id: &str) {
        let tenant = tenant_id.trim();
        if tenant.is_empty() {
            return;
        }
        let mut guard = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        guard.insert(tenant.to_string());
        drop(guard);
        self.notify.notify_one();
    }

    pub async fn notified(&self) {
        self.notify.notified().await;
    }

    pub fn take_pending(&self) -> Vec<String> {
        let mut guard = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        let taken: Vec<String> = guard.drain().collect();
        taken
    }
}

static GLOBAL_WAKE: OnceLock<Mutex<Option<AnticipatoryWakeHandle>>> = OnceLock::new();

/// Registra el handle del daemon activo para que los productores de cualquier
/// crate puedan despertar el camino reactivo sin cambiar sus firmas.
pub fn register_global_wake(handle: AnticipatoryWakeHandle) {
    let slot = GLOBAL_WAKE.get_or_init(|| Mutex::new(None));
    let mut guard = slot.lock().unwrap_or_else(|e| e.into_inner());
    *guard = Some(handle);
}

/// Notifica una señal nueva para un tenant. Si no hay daemon registrado (tests
/// o modo sin Chronos), es un no-op seguro.
pub fn notify_signal(tenant_id: &str) {
    let Some(slot) = GLOBAL_WAKE.get() else {
        return;
    };
    let guard = slot.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(handle) = guard.as_ref() {
        handle.notify_signal(tenant_id);
    }
}

/// Guardia single-flight por tenant: evita ciclos concurrentes del mismo tenant.
#[derive(Clone, Default)]
pub struct SingleFlight {
    inflight: Arc<Mutex<HashSet<String>>>,
}

pub struct SingleFlightGuard {
    inflight: Arc<Mutex<HashSet<String>>>,
    tenant_id: String,
}

impl Drop for SingleFlightGuard {
    fn drop(&mut self) {
        let mut guard = self.inflight.lock().unwrap_or_else(|e| e.into_inner());
        guard.remove(&self.tenant_id);
    }
}

impl SingleFlight {
    pub fn try_acquire(&self, tenant_id: &str) -> Option<SingleFlightGuard> {
        let mut guard = self.inflight.lock().unwrap_or_else(|e| e.into_inner());
        if guard.insert(tenant_id.to_string()) {
            Some(SingleFlightGuard {
                inflight: Arc::clone(&self.inflight),
                tenant_id: tenant_id.to_string(),
            })
        } else {
            None
        }
    }

    pub fn is_inflight(&self, tenant_id: &str) -> bool {
        let guard = self.inflight.lock().unwrap_or_else(|e| e.into_inner());
        guard.contains(tenant_id)
    }
}

#[derive(Debug, Clone)]
pub struct NewOppRecord {
    pub opportunity_id: i64,
    pub proposal_id: Option<i64>,
    pub kind: String,
    pub title: String,
    pub rationale: String,
    pub payload: Value,
    pub confidence: f64,
    pub delivery_tier: String,
    pub single_critical: bool,
}

#[derive(Debug, Clone, Default)]
pub struct CycleSummary {
    pub skipped_single_flight: bool,
    pub open_loop_signals: usize,
    pub signals_scanned: usize,
    pub opportunities_created: usize,
    pub dispatches: usize,
}

impl CycleSummary {
    pub fn skipped() -> Self {
        Self {
            skipped_single_flight: true,
            ..Default::default()
        }
    }
}

struct DbCycleResult {
    open_loop_signals: usize,
    signals_scanned: usize,
    opportunities_created: usize,
    new_opportunities: Vec<NewOppRecord>,
}

fn sensor_for_opportunity(payload: &Value) -> String {
    payload
        .get("signals")
        .and_then(|v| v.as_array())
        .and_then(|a| a.first())
        .and_then(|s| s.get("source_sensor"))
        .and_then(|v| v.as_str())
        .unwrap_or("chronos_anticipatory")
        .to_string()
}

/// Paso determinístico Nivel 0 (`0` tokens): escanea open loops e inbox de
/// señales, correlaciona y persiste oportunidades + propuestas con `dedup_key`.
fn create_opportunities_from_signals(
    db: &TenantDB,
    tenant_id: &str,
    now: DateTime<Utc>,
    cfg: &AnticipatoryConfig,
) -> Result<DbCycleResult> {
    let open_loop_signals = open_loops::scan_due_open_loops(db, now)?;
    let raw_signals = db.list_unprocessed_signals(cfg.max_signals_scanned)?;
    let signals_scanned = raw_signals.len();
    let records: Vec<SignalRecord> = raw_signals
        .iter()
        .filter_map(SignalRecord::from_value)
        .collect();
    let correlated = correlate(tenant_id, &records, now);

    let mut opportunities_created = 0usize;
    let mut new_opportunities: Vec<NewOppRecord> = Vec::new();

    for opp in correlated {
        if opportunities_created >= cfg.max_opportunities_created as usize {
            break;
        }
        if db.get_opportunity_by_dedup(&opp.dedup_key)?.is_some() {
            for sig_id in &opp.signal_ids {
                let _ = db.mark_proactive_signal_processed(*sig_id, now);
            }
            continue;
        }
        let sensor = sensor_for_opportunity(&opp.payload);
        let proposal_id = db.create_proactive_proposal(
            &opp.kind,
            &opp.title,
            &opp.rationale,
            &opp.payload.to_string(),
            opp.confidence,
            &sensor,
        )?;
        let _ =
            db.mark_proactive_signal_processed_by_dedup(&format!("proposal:{}", proposal_id), now);
        let new_opp = NewOpportunity {
            kind: opp.kind.clone(),
            title: opp.title.clone(),
            rationale: opp.rationale.clone(),
            payload: opp.payload.clone(),
            confidence: opp.confidence,
            urgency: opp.urgency,
            impact: opp.impact,
            relevance: opp.relevance,
            fatigue_cost: opp.fatigue_cost,
            score: Some(opp.score),
            delivery_tier: opp.delivery_tier.clone(),
            not_before: None,
            expires_at: None,
            dedup_key: opp.dedup_key.clone(),
            correlation_id: Some(opp.correlation_id.clone()),
            proposal_id: Some(proposal_id),
        };
        let (opportunity_id, created) = db.create_opportunity(&new_opp, now)?;
        if created {
            let _ = db.transition_opportunity(opportunity_id, "predicted", "correlated", now);
            let _ = db.transition_opportunity(opportunity_id, "prepared", "prep_ready", now);
            opportunities_created += 1;
            new_opportunities.push(NewOppRecord {
                opportunity_id,
                proposal_id: Some(proposal_id),
                kind: opp.kind,
                title: opp.title,
                rationale: opp.rationale,
                payload: opp.payload,
                confidence: opp.confidence,
                delivery_tier: opp.delivery_tier,
                single_critical: opp.single_critical,
            });
        }
        for sig_id in &opp.signal_ids {
            let _ = db.mark_proactive_signal_processed(*sig_id, now);
        }
    }

    Ok(DbCycleResult {
        open_loop_signals,
        signals_scanned,
        opportunities_created,
        new_opportunities,
    })
}

fn is_night_local(now_local: DateTime<Local>) -> bool {
    let hour = now_local.hour();
    !(7..22).contains(&hour)
}

fn night_bucket_day(now_local: DateTime<Local>) -> String {
    let date = if now_local.hour() < 8 {
        now_local.date_naive() - chrono::Duration::days(1)
    } else {
        now_local.date_naive()
    };
    date.format("%Y-%m-%d").to_string()
}

/// Ciclo anticipatorio completo para un tenant: correlación Nivel 0, worker
/// Nivel 2 read-only bajo presupuesto y despacho acotado con tope crítico nocturno.
#[allow(clippy::too_many_arguments)]
pub async fn run_anticipatory_cycle(
    tenant_id: &str,
    session_key: &str,
    daily_budget: u32,
    now: DateTime<Utc>,
    cfg: &AnticipatoryConfig,
    inflight: &SingleFlight,
    hal: Option<Arc<CognitiveHAL>>,
    outbox: Option<&Arc<ProactiveOutboxRouter>>,
) -> Result<CycleSummary> {
    let Some(_guard) = inflight.try_acquire(tenant_id) else {
        return Ok(CycleSummary::skipped());
    };

    let tid = tenant_id.to_string();
    let sk = session_key.to_string();
    let tid_db = tid.clone();
    let cfg_clone = cfg.clone();
    let db_result = TenantDB::with_async(tid.clone(), sk.clone(), move |db| {
        create_opportunities_from_signals(db, &tid_db, now, &cfg_clone)
    })
    .await?;

    let mut summary = CycleSummary {
        skipped_single_flight: false,
        open_loop_signals: db_result.open_loop_signals,
        signals_scanned: db_result.signals_scanned,
        opportunities_created: db_result.opportunities_created,
        dispatches: 0,
    };

    let mut prepared = db_result.new_opportunities;
    for rec in &mut prepared {
        let opp_value = json!({
            "id": rec.opportunity_id,
            "kind": rec.kind,
            "title": rec.title,
            "payload": rec.payload,
        });
        if let Ok(Some(plan)) = worker::AnticipatoryPrepWorker::prepare(
            tenant_id,
            session_key,
            daily_budget,
            &opp_value,
            hal.clone(),
        )
        .await
        {
            let mut next_payload = rec.payload.clone();
            if let Some(obj) = next_payload.as_object_mut() {
                obj.insert("composite_plan".to_string(), plan.composite_plan.clone());
                obj.insert(
                    "prep_summary".to_string(),
                    Value::String(plan.summary.clone()),
                );
                obj.insert("prep_used_llm".to_string(), Value::Bool(plan.used_llm));
                obj.insert(
                    "prep_tools".to_string(),
                    Value::String(plan.tools_used.join(",")),
                );
            }
            let payload_str = next_payload.to_string();
            let rationale = plan.summary.clone();
            if let Some(proposal_id) = rec.proposal_id {
                let pid_tid = tid.clone();
                let pid_sk = sk.clone();
                let payload_save = payload_str.clone();
                let rationale_save = rationale.clone();
                let _ = TenantDB::with_async(pid_tid, pid_sk, move |db| {
                    db.update_proposal_payload(proposal_id, &rationale_save, &payload_save)
                })
                .await;
            }
            let opp_tid = tid.clone();
            let opp_sk = sk.clone();
            let opp_payload = payload_str.clone();
            let opportunity_id = rec.opportunity_id;
            let _ = TenantDB::with_async(opp_tid, opp_sk, move |db| {
                db.update_opportunity_payload(opportunity_id, &opp_payload, now)
            })
            .await;
            rec.payload = next_payload;
            rec.rationale = rationale;
        }
    }

    if let Some(outbox) = outbox {
        let now_local: DateTime<Local> = now.with_timezone(&Local);
        let night = is_night_local(now_local);
        let night_day = night_bucket_day(now_local);
        for rec in &prepared {
            if summary.dispatches >= cfg.max_dispatches as usize {
                break;
            }
            if !matches!(
                rec.delivery_tier.as_str(),
                "active_push" | "contextual_chat"
            ) {
                continue;
            }
            if rec.single_critical && night {
                let check_tid = tid.clone();
                let check_sk = sk.clone();
                let day = night_day.clone();
                let used = TenantDB::with_async(check_tid, check_sk, move |db| {
                    db.get_attention_usage("critical_night_push", &day)
                })
                .await
                .unwrap_or(0);
                if used >= 1 {
                    info!(
                        tenant = %tenant_id,
                        opportunity_id = rec.opportunity_id,
                        "Critical night push cap reached; opportunity stays prepared"
                    );
                    continue;
                }
            }
            let priority = if rec.delivery_tier == "active_push" {
                "high"
            } else {
                "normal"
            };
            let msg = format!("{}: {}", rec.title, rec.rationale);
            let card = json!({
                "opportunity_id": rec.opportunity_id,
                "proposal_id": rec.proposal_id,
                "kind": rec.kind,
                "title": rec.title,
                "rationale": rec.rationale,
                "delivery_tier": rec.delivery_tier,
                "composite_plan": rec.payload.get("composite_plan").cloned().unwrap_or(Value::Null),
            });
            if outbox
                .dispatch(
                    tenant_id,
                    session_key,
                    rec.proposal_id,
                    &msg,
                    priority,
                    Some(card),
                )
                .await
                .is_ok()
            {
                summary.dispatches += 1;
                if rec.single_critical && night {
                    let bump_tid = tid.clone();
                    let bump_sk = sk.clone();
                    let day = night_day.clone();
                    let _ = TenantDB::with_async(bump_tid, bump_sk, move |db| {
                        db.bump_attention_budget("critical_night_push", &day, 1)
                    })
                    .await;
                }
            }
        }
    }

    Ok(summary)
}

/// Construye una señal estructurada de Open Loop para el inbox unificado.
pub fn open_loop_signal(
    open_loop_id: i64,
    kind: &str,
    person_hint: &str,
    topic: &str,
    due_at: Option<&str>,
    urgency: &str,
    now: DateTime<Utc>,
) -> NewProactiveSignal {
    let signal_kind = if kind == "waiting_on_person" {
        "open_loop_waiting"
    } else {
        "open_loop_due"
    };
    let recipient = if person_hint.trim().is_empty() {
        "vos"
    } else {
        person_hint.trim()
    };
    NewProactiveSignal {
        source_sensor: "chronos_open_loops".to_string(),
        signal_kind: signal_kind.to_string(),
        signal_ref: format!("open_loop:{}", open_loop_id),
        entities: json!({
            "open_loop_id": open_loop_id,
            "person_hint": person_hint,
            "topic": topic,
            "due_at": due_at,
            "loop_kind": kind,
        }),
        summary_sandboxed: format!("Compromiso abierto con {}: {}", recipient, topic),
        urgency_hint: urgency.to_string(),
        trusted_level0: true,
        dedup_key: sha256_hex(&format!("open_loop:{}:{}", open_loop_id, signal_kind)),
        observed_at: Some(format_db_datetime(now)),
    }
}

pub fn active_tenant_map(tenants: &[(String, String, u32)]) -> HashMap<String, (String, u32)> {
    tenants
        .iter()
        .map(|(t, sk, budget)| (t.clone(), (sk.clone(), *budget)))
        .collect()
}
