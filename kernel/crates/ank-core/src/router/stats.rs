use super::rate_tracker::{self, ModelOutcomes, ModelUsageTracker};
use super::url_norm::bare_model_id;
use super::{CognitiveRouter, ModelEntry};
use crate::pcb::TaskType;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tracing::{info, warn};

/// CORE-322: pid of the synthetic PCB that stores the tracker's durable
/// state (same persistence channel the KeyPool uses for API keys).
const TRACKER_STATE_PID: &str = "router_tracker:global";

/// CORE-322: routing telemetry aggregate for the `/api/router/stats`
/// endpoint. Contains NO secrets — model/provider ids and counters only.
#[derive(Debug, serde::Serialize)]
pub struct RouterStats {
    pub outcomes: Vec<ModelOutcomeStat>,
    pub observed_latency_ms: HashMap<String, u32>,
    pub open_provider_circuits: HashMap<String, u64>,
    pub open_model_circuits: HashMap<String, u64>,
    pub sticky_decisions: Vec<StickyDecisionStat>,
    pub resilience: rate_tracker::ResilienceMetrics,
}

#[derive(Debug, serde::Serialize)]
pub struct ModelOutcomeStat {
    pub model_id: String,
    pub successes: u64,
    pub failures: u64,
    pub success_rate: Option<f64>,
}

#[derive(Debug, serde::Serialize)]
pub struct StickyDecisionStat {
    pub tenant_id: String,
    /// CORE-327: conversation the decision is pinned to (None = tenant-wide).
    pub conversation_id: Option<String>,
    pub task_type: String,
    pub model_pref: String,
    pub model_id: String,
    pub provider: String,
    pub age_secs: u64,
}

/// Router v3 Phase 5 (`CORE-519`): secrets-free per-account health view.
#[derive(Debug, serde::Serialize)]
pub struct KeyInspectorEntry {
    pub key_id: String,
    pub provider: String,
    pub label: Option<String>,
    pub is_active: bool,
    pub is_free_tier: bool,
    pub detected_tier: super::health::AccountTier,
    pub healthy: bool,
    pub in_flight: usize,
}

/// Router v3 Phase 5 (`CORE-519`): payload returned by `/api/router/v3/inspector`.
#[derive(Debug, serde::Serialize)]
pub struct RouterInspectorSnapshot {
    pub keys: Vec<KeyInspectorEntry>,
    pub cli_harnesses: Vec<crate::chal::drivers::cli_harness::CliHarnessStatus>,
    pub can_manage_cli_harnesses: bool,
    pub cli_installer_available: bool,
    pub stats: RouterStats,
}

impl CognitiveRouter {
    pub fn tracker_ref(&self) -> &Arc<ModelUsageTracker> {
        &self.tracker
    }

    /// CORE-322: restore the tracker's durable state (free-tier daily
    /// counters + reliability outcomes) from disk and keep persisting it in
    /// the background. Without this a restart silently reset the RPD
    /// counters — the router could blow a free tier's daily quota right
    /// after boot — and wiped the observed-reliability signal.
    pub fn spawn_tracker_persistence(
        &self,
        persistor: Arc<dyn crate::scheduler::persistence::StatePersistor>,
    ) {
        let tracker = Arc::clone(&self.tracker);
        tokio::spawn(async move {
            // Restore once at boot.
            match persistor.load_all_pcbs().await {
                Ok(pcbs) => {
                    if let Some(pcb) = pcbs.into_iter().find(|p| p.pid == TRACKER_STATE_PID) {
                        match serde_json::from_str::<rate_tracker::TrackerSnapshot>(
                            &pcb.memory_pointers.l1_instruction,
                        ) {
                            Ok(snap) => {
                                tracker.restore(snap).await;
                                info!("CORE-322: router tracker state restored from disk");
                            }
                            Err(e) => warn!(
                                error = %e,
                                "CORE-322: persisted tracker state is corrupt — starting fresh"
                            ),
                        }
                    }
                }
                Err(e) => warn!(error = %e, "CORE-322: could not load tracker state"),
            }

            // Persist on a fixed cadence, only when something changed.
            let mut tick = tokio::time::interval(Duration::from_secs(60));
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tick.tick().await;
                if !tracker.take_dirty() {
                    continue;
                }
                let snap = tracker.snapshot().await;
                match serde_json::to_string(&snap) {
                    Ok(json) => {
                        let mut pcb = crate::pcb::PCB::new(TRACKER_STATE_PID.to_string(), 0, json);
                        pcb.pid = TRACKER_STATE_PID.to_string();
                        if let Err(e) = persistor.save_pcb(&pcb).await {
                            warn!(error = %e, "CORE-322: failed to persist tracker state");
                        }
                    }
                    Err(e) => warn!(error = %e, "CORE-322: failed to serialize tracker state"),
                }
            }
        });
    }

    /// CORE-322: telemetry aggregate for `/api/router/stats`. Secrets-free.
    pub async fn stats(&self) -> RouterStats {
        let mut outcomes: Vec<ModelOutcomeStat> = self
            .tracker
            .all_outcomes()
            .await
            .into_iter()
            .map(|(model_id, o)| ModelOutcomeStat {
                success_rate: o.success_rate(),
                successes: o.successes,
                failures: o.failures,
                model_id,
            })
            .collect();
        outcomes.sort_by(|a, b| a.model_id.cmp(&b.model_id));

        let sticky_decisions: Vec<StickyDecisionStat> = {
            let sticky = self.sticky.read().await;
            sticky
                .iter()
                .map(|(k, (stamped_at, d))| StickyDecisionStat {
                    tenant_id: k.tenant_id.clone(),
                    conversation_id: k.conversation_id.clone(),
                    task_type: format!("{:?}", k.task_type),
                    model_pref: format!("{:?}", k.model_pref),
                    model_id: d.model_id.clone(),
                    provider: d.provider.clone(),
                    age_secs: stamped_at.elapsed().as_secs(),
                })
                .collect()
        };

        RouterStats {
            outcomes,
            observed_latency_ms: self.tracker.all_observed_latencies().await,
            open_provider_circuits: self.tracker.open_provider_circuits().await,
            open_model_circuits: self.tracker.open_model_circuits().await,
            sticky_decisions,
            resilience: self.tracker.resilience_metrics(),
        }
    }

    /// Router v3 Phase 5 (`CORE-519`): secrets-free snapshot combining per-key
    /// health/tiers, detected local CLI harnesses, and live router telemetry.
    pub async fn inspector_snapshot(
        &self,
        tenant_id: &str,
        is_master: bool,
    ) -> RouterInspectorSnapshot {
        let health_snap = self.health.snapshot().await;
        let global_keys = self.key_pool.list_global_keys().await;
        let tenant_keys = self.key_pool.list_tenant_keys(tenant_id).await;

        let mut keys: Vec<KeyInspectorEntry> = global_keys
            .into_iter()
            .map(|k| KeyInspectorEntry {
                healthy: k.is_available() && health_snap.is_key_model_healthy(&k.key_id, ""),
                detected_tier: health_snap.account_tier(&k.key_id),
                in_flight: health_snap.in_flight(&k.key_id),
                label: if is_master {
                    k.label
                } else {
                    k.label.map(|_| "shared".to_string())
                },
                key_id: k.key_id,
                provider: k.provider,
                is_active: k.is_active,
                is_free_tier: k.is_free_tier,
            })
            .collect();
        keys.extend(tenant_keys.into_iter().map(|k| KeyInspectorEntry {
            healthy: k.is_available() && health_snap.is_key_model_healthy(&k.key_id, ""),
            detected_tier: health_snap.account_tier(&k.key_id),
            in_flight: health_snap.in_flight(&k.key_id),
            key_id: k.key_id,
            provider: k.provider,
            label: k.label,
            is_active: k.is_active,
            is_free_tier: k.is_free_tier,
        }));

        let mut cli_harnesses = crate::chal::drivers::cli_harness::detect_installed_harnesses();
        if !is_master {
            cli_harnesses.retain(|h| h.installed && h.enabled);
        }
        let cli_installer_available =
            is_master && crate::chal::drivers::cli_harness::is_cli_installer_available();

        RouterInspectorSnapshot {
            keys,
            cli_harnesses,
            can_manage_cli_harnesses: is_master,
            cli_installer_available,
            stats: self.stats().await,
        }
    }

    // ─── CORE-319: dual id-space tracker queries ─────────────────────────
    //
    // The chal layer records runtime signals (latency, errors, outcomes,
    // per-model circuits) under the API model id it actually called —
    // `RoutingDecision::model_id`, i.e. WITHOUT the "provider/" prefix —
    // while the catalog and decide() work with the prefixed catalog id.
    // For every prefixed model (groq/…, anthropic/…, openai/…) the two ids
    // differ and a single-id query silently misses the recorded signals,
    // leaving the router blind to its own telemetry. These helpers query
    // both id spaces and merge.

    pub(super) async fn observed_latency_merged(&self, entry: &ModelEntry) -> Option<u32> {
        let api_id = bare_model_id(&entry.model_id, &entry.provider);
        // Router v3 Phase 2 (CORE-514): prefer real Time-to-First-Token EWMA
        // over full-response duration when samples exist.
        if let Some(ttft) = self.tracker.observed_ttft_ms(&entry.model_id).await {
            return Some(ttft);
        }
        if api_id != entry.model_id {
            if let Some(ttft) = self.tracker.observed_ttft_ms(&api_id).await {
                return Some(ttft);
            }
        }
        match self.tracker.observed_latency_ms(&entry.model_id).await {
            Some(v) => Some(v),
            None => {
                if api_id != entry.model_id {
                    self.tracker.observed_latency_ms(&api_id).await
                } else {
                    None
                }
            }
        }
    }

    pub(super) async fn recent_errors_merged(&self, entry: &ModelEntry) -> u32 {
        let mut errors = self.tracker.recent_errors(&entry.model_id).await;
        let api_id = bare_model_id(&entry.model_id, &entry.provider);
        if api_id != entry.model_id {
            errors += self.tracker.recent_errors(&api_id).await;
        }
        errors
    }

    pub(super) async fn model_circuit_open_merged(&self, entry: &ModelEntry) -> bool {
        if self.tracker.is_model_circuit_open(&entry.model_id).await {
            return true;
        }
        let api_id = bare_model_id(&entry.model_id, &entry.provider);
        api_id != entry.model_id && self.tracker.is_model_circuit_open(&api_id).await
    }

    pub(super) async fn outcomes_merged(&self, entry: &ModelEntry) -> ModelOutcomes {
        let mut merged = self
            .tracker
            .outcomes_for(&entry.model_id)
            .await
            .unwrap_or_default();
        let api_id = bare_model_id(&entry.model_id, &entry.provider);
        if api_id != entry.model_id {
            if let Some(o) = self.tracker.outcomes_for(&api_id).await {
                merged.successes += o.successes;
                merged.failures += o.failures;
            }
        }
        merged
    }

    /// CORE-328: task-aware reliability. Prefer the (model, task) outcome
    /// signal when it has enough samples (≥ 3, same threshold the scorer
    /// uses) — a model can be solid at Chat while consistently failing
    /// tool-heavy Code turns. Falls back to the global per-model outcomes
    /// when the task-specific entry is too thin to mean anything.
    pub(super) async fn outcomes_merged_for_task(
        &self,
        entry: &ModelEntry,
        task: TaskType,
    ) -> ModelOutcomes {
        let mut task_specific = self
            .tracker
            .outcomes_for(&ModelUsageTracker::task_outcome_key(&entry.model_id, task))
            .await
            .unwrap_or_default();
        let api_id = bare_model_id(&entry.model_id, &entry.provider);
        if api_id != entry.model_id {
            if let Some(o) = self
                .tracker
                .outcomes_for(&ModelUsageTracker::task_outcome_key(&api_id, task))
                .await
            {
                task_specific.successes += o.successes;
                task_specific.failures += o.failures;
            }
        }
        if task_specific.successes + task_specific.failures >= 3 {
            task_specific
        } else {
            self.outcomes_merged(entry).await
        }
    }
}
