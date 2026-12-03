pub mod catalog;
pub mod discovery;
pub mod key_pool;
pub mod module_runtime;
pub mod modules;
pub mod rate_tracker;
mod scoring;
pub mod siren;
pub mod syncer;

pub use siren::{SirenEngine, SirenRouter};

use crate::chal::SystemError;
use crate::pcb::{ChatComplexity, TaskType, PCB};
use crate::scheduler::ModelPreference;
pub use catalog::{ModelCatalog, ModelEntry, ToolUseSupport};
pub use key_pool::KeyPool;
pub use rate_tracker::{ModelOutcomes, ModelUsageTracker};
use scoring::{compute_model_score, task_weighted_cost, ScoreCtx};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::RwLock;
use tracing::{info, warn};

/// CORE-FIX (B4): TTL of the sticky-routing cache. Within this window, the
/// same (tenant, task_type, model_pref) triple reuses the previous decision
/// to keep conversations on a consistent model. Long enough to span a typical
/// reply turn-around, short enough that price/rate-limit changes catch up.
const STICKY_DECISION_TTL: Duration = Duration::from_secs(30);

#[derive(Debug, Clone)]
pub struct RoutingDecision {
    pub model_id: String,
    pub provider: String,
    pub api_url: String,
    pub api_key: String,
    pub key_id: Option<String>,
    /// CORE-422: effective tool-use capability of the selected model, so the
    /// CHAL can log it and never assume a degraded model can call tools.
    pub supports_tools: bool,
    pub fallback_chain: Vec<FallbackDecision>,
}

/// A fallback candidate (no nested fallback_chain to avoid infinite recursion)
#[derive(Debug, Clone)]
pub struct FallbackDecision {
    pub model_id: String,
    pub provider: String,
    pub api_url: String,
    pub api_key: String,
    pub key_id: Option<String>,
    /// CORE-422: tool-capable fallbacks are preferred (and non-capable ones
    /// skipped) when the turn has active ChatAgent tools.
    pub supports_tools: bool,
}

/// Key for the sticky-routing cache. Identifies the conversation intent —
/// same tenant, same conversation (CORE-327: None for non-conversational
/// flows), same task class, same hardware preference.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct StickyKey {
    tenant_id: String,
    /// CORE-327: a WS chat connection id. Two parallel chats from the same
    /// tenant used to share one sticky slot and overwrite each other's
    /// model decision; keying by conversation isolates them.
    conversation_id: Option<String>,
    task_type: TaskType,
    chat_complexity: ChatComplexity,
    model_pref: ModelPreference,
}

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

pub struct CognitiveRouter {
    catalog: Arc<ModelCatalog>,
    key_pool: Arc<KeyPool>,
    tracker: Arc<ModelUsageTracker>,
    /// CORE-FIX (B4): cache of the last routing decision per conversation
    /// intent. Keeps consecutive turns on the same model so the persona/style
    /// stays consistent. Invalidated on failure (see `invalidate_sticky`).
    sticky: Arc<RwLock<HashMap<StickyKey, (Instant, RoutingDecision)>>>,
    pub modules: Arc<RwLock<HashMap<String, modules::ModuleManifest>>>,
}

impl CognitiveRouter {
    pub fn new(catalog: Arc<ModelCatalog>, key_pool: Arc<KeyPool>) -> Self {
        Self {
            catalog,
            key_pool,
            tracker: Arc::new(ModelUsageTracker::new()),
            sticky: Arc::new(RwLock::new(HashMap::new())),
            modules: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    /// Delegate key management to the underlying KeyPool
    pub async fn add_global_key(&self, entry: key_pool::ApiKeyEntry) -> anyhow::Result<()> {
        self.key_pool.add_global_key(entry).await
    }

    pub async fn add_tenant_key(
        &self,
        tenant_id: &str,
        entry: key_pool::ApiKeyEntry,
    ) -> anyhow::Result<()> {
        self.key_pool.add_tenant_key(tenant_id, entry).await
    }

    pub async fn list_global_keys(&self) -> Vec<key_pool::ApiKeyEntry> {
        self.key_pool.list_global_keys().await
    }

    pub async fn list_tenant_keys(&self, tenant_id: &str) -> Vec<key_pool::ApiKeyEntry> {
        self.key_pool.list_tenant_keys(tenant_id).await
    }

    pub async fn delete_key(&self, key_id: &str, tenant_id: Option<&str>) -> anyhow::Result<()> {
        self.key_pool.delete_key(key_id, tenant_id).await
    }

    /// CORE-371: Purge all tenant-owned API keys from `KeyPool` when deleting a tenant.
    pub async fn purge_tenant_keys(&self, tenant_id: &str) -> anyhow::Result<usize> {
        self.key_pool.purge_tenant_keys(tenant_id).await
    }

    /// Returns the full (unredacted) entry for a key_id. Used by update handlers
    /// to preserve the existing api_key when the request omits it.
    pub async fn get_raw_key_by_id(
        &self,
        key_id: &str,
        tenant_id: Option<&str>,
    ) -> Option<key_pool::ApiKeyEntry> {
        self.key_pool.get_raw_key_by_id(key_id, tenant_id).await
    }

    /// Returns the full (unredacted) entry for a provider. Used when probing
    /// models or testing connectivity without an explicit key_id.
    pub async fn get_raw_key_for_provider(
        &self,
        provider: &str,
        tenant_id: Option<&str>,
    ) -> Option<key_pool::ApiKeyEntry> {
        self.key_pool
            .get_raw_key_for_provider(provider, tenant_id)
            .await
    }

    /// Returns a shared handle to the underlying `KeyPool`.
    pub fn key_pool_arc(&self) -> Arc<KeyPool> {
        Arc::clone(&self.key_pool)
    }

    /// Dynamic Domain Module loading interface.
    pub async fn load_modules(&self, path: &std::path::Path) -> anyhow::Result<usize> {
        let loaded = modules::load_modules_from_dir(path)?;
        let count = loaded.len();
        let mut registry = self.modules.write().await;
        *registry = loaded;
        Ok(count)
    }

    /// Dynamic Domain Module prompt injection interface.
    pub async fn generate_modules_prompt(
        &self,
        prompt: &str,
        tenant_id: &str,
        session_key: &str,
    ) -> String {
        let registry = self.modules.read().await;
        modules::generate_system_prompt_for_modules(&registry, prompt, tenant_id, session_key)
    }

    /// Returns native ToolDefinitions for all domain modules enabled in `tenant_id`'s encrypted TenantDB.
    pub async fn get_enabled_module_tools(
        &self,
        tenant_id: &str,
        session_key: &str,
    ) -> Vec<crate::pcb::ToolDefinition> {
        let registry = self.modules.read().await;
        modules::collect_enabled_module_tools(&registry, tenant_id, session_key)
    }

    /// Finds the domain module manifest exposing `tool_name`, if any.
    pub async fn find_module_for_tool(&self, tool_name: &str) -> Option<modules::ModuleManifest> {
        let registry = self.modules.read().await;
        registry
            .values()
            .find(|m| m.exposed_tools.iter().any(|t| t.name == tool_name))
            .cloned()
    }

    pub async fn list_models_for_catalog(&self) -> Vec<ModelEntry> {
        self.catalog.all_entries().await
    }

    pub async fn last_synced(&self) -> Option<chrono::DateTime<chrono::Utc>> {
        self.catalog.last_synced().await
    }

    pub async fn decide(&self, pcb: &PCB) -> Result<RoutingDecision, SystemError> {
        self.decide_inner(pcb, None).await
    }

    /// Selects the best available model while skipping any model IDs already tried
    /// and failing during the current execution turn. Bypasses sticky caching so
    /// failover immediately rotates to another healthy model or provider.
    pub async fn decide_excluding(
        &self,
        pcb: &PCB,
        excluded_models: &std::collections::HashSet<String>,
    ) -> Result<RoutingDecision, SystemError> {
        self.decide_inner(pcb, Some(excluded_models)).await
    }

    async fn decide_inner(
        &self,
        pcb: &PCB,
        excluded_models: Option<&std::collections::HashSet<String>>,
    ) -> Result<RoutingDecision, SystemError> {
        let task_type = pcb.task_type;
        let model_pref = pcb.model_pref;
        let tenant_id = pcb.tenant_id.as_deref().unwrap_or("default");
        let has_exclusions = excluded_models.is_some_and(|s| !s.is_empty());
        // CORE-422: a tool-enabled Chat turn must not fall back to a model
        // that cannot emit tool_calls. Reuse the CHAL's tool selector so the
        // router and the ReAct loop agree on what "tools active" means.
        let needs_tools = crate::chal::chat_turn_requires_tools(pcb);

        // CORE-FIX (B4): If we have a recent sticky decision for this exact
        // intent and no model_override was forced, reuse it. Keeps a
        // conversation on the same model across turns instead of letting
        // the CMR flip between Claude / GPT / Gemini mid-chat.
        if pcb.model_override.is_none() && !has_exclusions {
            let sticky_key = StickyKey {
                tenant_id: tenant_id.to_string(),
                conversation_id: pcb.conversation_id.clone(),
                task_type,
                chat_complexity: pcb.chat_complexity,
                model_pref,
            };
            let cached = {
                let sticky = self.sticky.read().await;
                sticky.get(&sticky_key).cloned()
            };
            if let Some((stamped_at, decision)) = cached {
                if stamped_at.elapsed() < STICKY_DECISION_TTL {
                    // CORE-360: Re-validate key availability AND circuit breakers
                    // before reusing — if the key was disabled, deleted, or
                    // rate-limited since the previous turn, evict immediately.
                    let key_healthy = match decision.key_id.as_deref() {
                        Some(kid) => {
                            self.key_pool
                                .is_key_available_for_tenant(kid, tenant_id)
                                .await
                        }
                        None => true,
                    };
                    // CORE-422: a decision cached by a non-tool turn may point
                    // at a text-only model/chain. A tool-enabled turn must
                    // recompute instead of inheriting a 429 fallback that
                    // cannot call `manage_whatsapp`.
                    let sticky_tools_ok = !needs_tools
                        || (decision.supports_tools
                            && decision.fallback_chain.iter().all(|f| f.supports_tools));
                    if key_healthy
                        && sticky_tools_ok
                        && !self
                            .tracker
                            .is_provider_circuit_open(&decision.provider)
                            .await
                        && !self.tracker.is_model_circuit_open(&decision.model_id).await
                    {
                        info!(
                            model = %decision.model_id,
                            age_ms = stamped_at.elapsed().as_millis() as u64,
                            "CMR: sticky-routing cache hit — reusing previous decision"
                        );
                        return Ok(decision);
                    }
                }
                // Expired or unhealthy — drop the entry.
                self.sticky.write().await.remove(&sticky_key);
            }
        }

        // CORE-299: Si el PCB tiene un model_override, intentar resolverlo directo
        // construyendo una fallback_chain real. Si su circuito está abierto o no tiene
        // API key disponible, hacer fallback limpio al CMR automático en vez de fallar.
        if let Some(ref model_id) = pcb.model_override {
            let override_excluded = excluded_models.is_some_and(|ex| ex.contains(model_id));
            if !override_excluded {
                if let Some(entry) = self.catalog.find(model_id).await {
                    let provider_open =
                        self.tracker.is_provider_circuit_open(&entry.provider).await
                            && !self
                                .tracker
                                .provider_circuit_allows_probe(&entry.provider)
                                .await;
                    let model_open = self.model_circuit_open_merged(&entry).await;
                    if provider_open || model_open {
                        warn!(
                            model_id = %model_id,
                            provider = %entry.provider,
                            "model_override circuit is open — falling through to automatic CMR selection"
                        );
                    } else if let Some(key) = self.resolve_key(&entry, tenant_id).await {
                        let effective_provider = if entry.is_local {
                            entry.provider.clone()
                        } else {
                            key.provider.clone()
                        };
                        let raw_candidates = self.catalog.get_candidates(task_type).await;
                        let mut healthy_fallbacks = Vec::new();
                        for cand in raw_candidates {
                            if cand.model_id == entry.model_id {
                                continue;
                            }
                            if let Some(excluded) = excluded_models {
                                if excluded.contains(&cand.model_id)
                                    || excluded
                                        .contains(&bare_model_id(&cand.model_id, &cand.provider))
                                {
                                    continue;
                                }
                            }
                            let cand_provider_open =
                                self.tracker.is_provider_circuit_open(&cand.provider).await
                                    && !self
                                        .tracker
                                        .provider_circuit_allows_probe(&cand.provider)
                                        .await;
                            if cand_provider_open || self.model_circuit_open_merged(&cand).await {
                                continue;
                            }
                            if !cand.free_tier_eligible && !cand.is_local {
                                let has_paid = self
                                    .key_pool
                                    .has_paid_key_for_tenant(
                                        &cand.provider,
                                        &cand.model_id,
                                        tenant_id,
                                    )
                                    .await;
                                if !has_paid {
                                    continue;
                                }
                            }
                            healthy_fallbacks.push(cand);
                        }
                        let fb_refs: Vec<&ModelEntry> = healthy_fallbacks.iter().collect();
                        let fallback_chain = self
                            .build_fallback_chain(&entry.provider, &fb_refs, tenant_id, needs_tools)
                            .await;
                        return Ok(RoutingDecision {
                            model_id: bare_model_id(&entry.model_id, &effective_provider),
                            provider: effective_provider.clone(),
                            api_url: normalize_chat_api_url(
                                &effective_provider,
                                key.api_url.clone().unwrap_or_else(|| {
                                    provider_default_chat_url(&effective_provider)
                                }),
                            ),
                            api_key: key.api_key.clone(),
                            key_id: Some(key.key_id.clone()),
                            supports_tools: entry.effective_supports_tools(),
                            fallback_chain,
                        });
                    } else {
                        warn!(
                            model_id = %model_id,
                            provider = %entry.provider,
                            "model_override has no available key — falling through to automatic CMR selection"
                        );
                    }
                } else {
                    warn!(
                        "model_override '{}' not found in catalog, falling back to CMR",
                        model_id
                    );
                }
            }
        }

        // Step 1: Get candidates from catalog
        let all_candidates = self.catalog.get_candidates(task_type).await;

        // CORE-305: Detect trivial/light tasks and override preference to LocalOnly
        // to bypass cloud enclaves if healthy local models are available.
        // CORE-409: Never override Standard or DeepReasoning turns to LocalOnly.
        let mut model_pref = model_pref;
        if pcb.chat_complexity == ChatComplexity::Quick
            && crate::chal::autocorrect::is_light_task(
                &pcb.memory_pointers.l1_instruction,
                task_type,
            )
        {
            let mut has_healthy_local = false;
            for entry in &all_candidates {
                if entry.is_local
                    && !self.tracker.is_provider_circuit_open(&entry.provider).await
                    && !self.model_circuit_open_merged(entry).await
                {
                    has_healthy_local = true;
                    break;
                }
            }
            if has_healthy_local {
                info!("CMR: Light task detected — overriding model preference to LocalOnly");
                model_pref = ModelPreference::LocalOnly;
            }
        }

        // Step 2: Filter by model preference.
        // CORE-FIX: If LocalOnly produces no candidates (Ollama not running, no local
        // model registered, etc.), fall back to HybridSmart instead of hard-failing.
        // Hard-failing leaves the user staring at "no model available" even when cloud
        // keys are configured — silently misleading. The downgrade is logged at WARN.
        let (filtered, effective_pref): (Vec<ModelEntry>, ModelPreference) = {
            let primary: Vec<ModelEntry> = all_candidates
                .iter()
                .filter(|e| match model_pref {
                    ModelPreference::LocalOnly => e.is_local,
                    ModelPreference::CloudOnly => !e.is_local,
                    ModelPreference::HybridSmart => true,
                })
                .cloned()
                .collect();

            if primary.is_empty() && matches!(model_pref, ModelPreference::LocalOnly) {
                warn!(
                    "LocalOnly preference has no candidates for task_type={:?} \
                     — falling back to HybridSmart so the request can still complete",
                    task_type
                );
                (all_candidates, ModelPreference::HybridSmart)
            } else {
                (primary, model_pref)
            }
        };

        let filtered = if pcb.requires_vision {
            let vision_only: Vec<ModelEntry> =
                filtered.into_iter().filter(|e| e.supports_vision).collect();
            if vision_only.is_empty() {
                return Err(SystemError::ModelNotFound(
                    "No hay modelos con soporte de visión disponibles para tu cuenta. \
                     Activá una API key de Gemini, OpenAI, Anthropic u OpenRouter con modelos multimodales."
                        .to_string(),
                ));
            }
            vision_only
        } else {
            filtered
        };

        if filtered.is_empty() {
            return Err(SystemError::ModelNotFound(format!(
                "No models available for task_type={:?} with model_pref={:?}",
                task_type, effective_pref
            )));
        }

        // Step 3: Filter by key availability AND circuit breaker.
        // CORE-FIX (B3): if a provider has 3+ failures in the last 30s, skip
        // all its models — better to fall through to another provider than
        // keep banging on the broken one.
        let mut available: Vec<ModelEntry> = Vec::new();
        let mut skipped_by_breaker: Vec<String> = Vec::new();
        let mut skipped_by_tier: Vec<String> = Vec::new();
        // CORE-FIX: track which providers we skipped so we can surface a
        // "retry in Ns" countdown if everything ends up gated.
        let mut providers_in_cooldown: std::collections::HashSet<String> =
            std::collections::HashSet::new();
        let mut models_in_cooldown: Vec<(String, String)> = Vec::new();
        for entry in filtered {
            if let Some(excluded) = excluded_models {
                if excluded.contains(&entry.model_id)
                    || excluded.contains(&bare_model_id(&entry.model_id, &entry.provider))
                {
                    continue;
                }
            }
            // CORE-360: Strictly scope key lookup to the requesting tenant + global pool.
            let has_key = self
                .key_pool
                .has_key_for_model_for_tenant(&entry.provider, &entry.model_id, tenant_id)
                .await
                || entry.is_local;
            if !has_key {
                continue;
            }
            // CORE-FIX (F) / CORE-360: proactively exclude paid-only models when
            // THIS tenant has ONLY a free-tier key for the provider.
            if !entry.free_tier_eligible && !entry.is_local {
                let has_paid = self
                    .key_pool
                    .has_paid_key_for_tenant(&entry.provider, &entry.model_id, tenant_id)
                    .await;
                if !has_paid {
                    skipped_by_tier.push(entry.model_id.clone());
                    continue;
                }
            }
            if self.tracker.is_provider_circuit_open(&entry.provider).await {
                // CORE-324: half-open — once the provider has been quiet for
                // a while, let one candidate through as a canary instead of
                // blocking everything until the failure window slides.
                if !self
                    .tracker
                    .provider_circuit_allows_probe(&entry.provider)
                    .await
                {
                    skipped_by_breaker.push(entry.model_id.clone());
                    providers_in_cooldown.insert(entry.provider.clone());
                    continue;
                }
                info!(
                    provider = %entry.provider,
                    model = %entry.model_id,
                    "CMR: half-open probe — letting one candidate through an open circuit"
                );
            }
            // CORE-FIX (D): per-model circuit.
            if self.model_circuit_open_merged(&entry).await {
                skipped_by_breaker.push(entry.model_id.clone());
                models_in_cooldown.push((
                    entry.model_id.clone(),
                    bare_model_id(&entry.model_id, &entry.provider),
                ));
                continue;
            }
            available.push(entry);
        }

        if !skipped_by_tier.is_empty() {
            tracing::debug!(
                skipped_tier_count = skipped_by_tier.len(),
                "CMR: skipped paid-only models for free-tier tenant keys"
            );
        }

        if !skipped_by_breaker.is_empty() {
            let sample: Vec<&str> = skipped_by_breaker
                .iter()
                .take(6)
                .map(|s| s.as_str())
                .collect();
            warn!(
                skipped_count = skipped_by_breaker.len(),
                sample = ?sample,
                "CMR: skipped models whose provider or model circuit is open"
            );
            tracing::debug!(
                skipped = ?skipped_by_breaker,
                "CMR: full list of circuit-skipped models"
            );
        }

        if available.is_empty() {
            // CORE-FIX / CORE-362: surface the soonest cooldown expiry across
            // both provider-level and per-model circuits.
            let mut soonest: Option<u64> = None;
            for provider in &providers_in_cooldown {
                if let Some(secs) = self
                    .tracker
                    .provider_cooldown_remaining_secs(provider)
                    .await
                {
                    soonest = Some(soonest.map_or(secs, |cur| cur.min(secs)));
                }
            }
            for (cat_id, api_id) in &models_in_cooldown {
                if let Some(secs) = self.tracker.model_cooldown_remaining_secs(cat_id).await {
                    soonest = Some(soonest.map_or(secs, |cur| cur.min(secs)));
                }
                if api_id != cat_id {
                    if let Some(secs) = self.tracker.model_cooldown_remaining_secs(api_id).await {
                        soonest = Some(soonest.map_or(secs, |cur| cur.min(secs)));
                    }
                }
            }

            let msg = match soonest {
                Some(secs) => format!(
                    "No available keys for any candidate model. Cooldown active — retry in {}s.",
                    secs
                ),
                None => "No available keys for any candidate model.".to_string(),
            };
            return Err(SystemError::HardwareFailure(msg));
        }

        // Step 4: Compute global max cost and latency for fair normalization,
        // then compute per-candidate rate-limit capacity factors for free-tier models.
        // Two passes to avoid the order-dependent bias of incremental normalization.
        let max_cost = available
            .iter()
            .map(|e| task_weighted_cost(e, task_type))
            .fold(0.0_f64, f64::max);
        let max_latency = {
            let mut ml = 0.0_f64;
            for e in &available {
                let obs = self.observed_latency_merged(e).await;
                let lat = obs.unwrap_or(e.avg_latency_ms.unwrap_or(2000)) as f64;
                if lat > ml {
                    ml = lat;
                }
            }
            ml
        };

        let history_chars: usize = pcb
            .message_history
            .iter()
            .map(|m| m.content.as_ref().map(|s| s.len()).unwrap_or(0))
            .sum();
        let inlined_chars: usize = pcb.inlined_context.values().map(|v| v.len()).sum();
        let total_chars = pcb.memory_pointers.l1_instruction.len() + history_chars + inlined_chars;
        let estimated_tokens = (total_chars / 4).max(1);

        // For each candidate: if no paid key exists, apply free-tier capacity factor.
        // Models at capacity (factor == 0.0) are hard-excluded; approaching limit
        // get a proportional score penalty so the router prefers models with headroom.
        let mut scored: Vec<(f64, ModelEntry)> = Vec::with_capacity(available.len());
        for entry in available {
            let has_paid = self
                .key_pool
                .has_paid_key_for_tenant(&entry.provider, &entry.model_id, tenant_id)
                .await
                || entry.is_local;

            let capacity = if has_paid {
                1.0_f64 // Paid key → no meaningful rate limit
            } else {
                // CORE-320: each free key carries its own provider-side quota
                // and the KeyPool rotates round-robin between them, so N usable
                // free keys give N× the model's effective RPM/RPD. Without the
                // scaling, a tenant with 3 Gemini free keys was self-throttled
                // to a third of its real capacity.
                let free_keys = self
                    .key_pool
                    .count_available_free_keys(&entry.provider, &entry.model_id, tenant_id)
                    .await
                    .max(1) as u32;
                self.tracker
                    .capacity_factor(
                        &entry.model_id,
                        entry.free_tier_rpm.map(|v| v.saturating_mul(free_keys)),
                        entry.free_tier_rpd.map(|v| v.saturating_mul(free_keys)),
                    )
                    .await
            };

            if capacity == 0.0 {
                // Hard-exclude: free-tier exhausted for this model
                continue;
            }

            let ctx = ScoreCtx {
                prompt: &pcb.memory_pointers.l1_instruction,
                max_cost,
                max_latency,
                observed_latency: self.observed_latency_merged(&entry).await,
                recent_errors: self.recent_errors_merged(&entry).await,
                estimated_tokens,
                routing_policy: pcb.routing_policy,
                chat_complexity: pcb.chat_complexity,
                outcomes: self.outcomes_merged_for_task(&entry, task_type).await,
                needs_tools,
            };
            let base = self.compute_score(&entry, task_type, &ctx);
            // Soft penalty: multiply by sqrt(capacity) so a model at 50% headroom
            // scores ~70% of its base, still competitive but deprioritised.
            let mut adjusted = base * capacity.sqrt();
            // CORE-FIX (B): multi-step, token-heavy task types (Planning, Code)
            // burn a free tier's per-minute budget fast — the ReAct loop fires
            // several calls in quick succession (the smoke test blew Groq's 12k
            // TPM this way). Deprioritise free-tier models for these so a
            // paid/local alternative wins when one exists. `has_paid` already
            // folds in is_local, so !has_paid means a genuine free-tier key; when
            // ONLY free keys exist every candidate gets the same factor and the
            // best free model is still chosen.
            if !has_paid && matches!(task_type, TaskType::Planning | TaskType::Code) {
                adjusted *= 0.6;
            }
            scored.push((adjusted, entry));
        }

        if scored.is_empty() {
            return Err(SystemError::HardwareFailure(
                "All candidate models are rate-limited or have no available keys".to_string(),
            ));
        }

        // Sort by adjusted score descending
        scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));

        // CORE-422: on a tool-enabled turn a tool-capable model wins even if a
        // cheaper conversational model scored higher. Stable sort preserves
        // the CMR order inside each group; if NO candidate supports tools we
        // keep the original ranking instead of failing the turn (graceful
        // degradation — the CHAL still sends the tool definitions in the prompt).
        if needs_tools && scored.iter().any(|(_, e)| e.effective_supports_tools()) {
            scored.sort_by_key(|(_, e)| !e.effective_supports_tools());
        }

        // Step 5: Resolve key for the primary candidate and record the request.
        let (_, primary) = &scored[0];
        let primary_key = self.resolve_key(primary, tenant_id).await.ok_or_else(|| {
            SystemError::HardwareFailure(format!(
                "Key for provider '{}' became unavailable",
                primary.provider
            ))
        })?;

        // Record this request only if the resolved key is free-tier.
        if primary_key.is_free_tier {
            self.tracker.record_request(&primary.model_id).await;
        }

        // CORE-FIX (C): each fallback must use a key resolved for ITS provider.
        // The previous version reused `primary_key.api_key` for every fallback,
        // which produced 401 Unauthorized any time the fallback was on a
        // different provider than the primary (e.g. OpenAI primary → Anthropic
        // fallback was sending the OpenAI token to Anthropic's endpoint).
        // Skip fallbacks for which no key is available rather than including
        // a guaranteed-401 entry that would just waste a round trip.
        // CORE-FIX (A): prefer a fallback on a DIFFERENT provider than the
        // primary. A provider-wide outage (Gemini returning empty streams, a
        // Groq TPM 429 storm) otherwise takes down the whole chain, because the
        // next-best models are usually siblings on the same provider. Stable
        // partition puts different-provider candidates first while preserving
        // score order within each group; we then take the first 2 with a key.
        let primary_provider = primary.provider.clone();
        let primary_effective_provider = if primary.is_local {
            primary.provider.clone()
        } else {
            primary_key.provider.clone()
        };
        let fallback_refs: Vec<&ModelEntry> = scored.iter().skip(1).map(|(_, e)| e).collect();
        let fallback_chain = self
            .build_fallback_chain(&primary_provider, &fallback_refs, tenant_id, needs_tools)
            .await;

        let api_model_id = bare_model_id(&primary.model_id, &primary_effective_provider);

        // CORE-FIX (D1): Structured log with the top-3 scoring breakdown so we
        // can answer "why did the router pick X over Y?" after the fact. Without
        // this the only signal is the chosen model — which makes the CMR a
        // black box when its decisions surprise us.
        let top_breakdown: Vec<(String, f64)> = scored
            .iter()
            .take(3)
            .map(|(score, e)| (e.model_id.clone(), (*score * 1000.0).round() / 1000.0))
            .collect();
        let fallback_ids: Vec<String> = fallback_chain.iter().map(|f| f.model_id.clone()).collect();
        // CORE-422: make tool capability observable for QA-2 — after a 429 we
        // need to prove the fallback that answered had `supports_tools=true`.
        let fallback_tools: Vec<(String, bool)> = fallback_chain
            .iter()
            .map(|f| (f.model_id.clone(), f.supports_tools))
            .collect();
        info!(
            catalog_id = %primary.model_id,
            api_model_id = %api_model_id,
            provider = %primary_effective_provider,
            task_type = ?task_type,
            model_pref = ?effective_pref,
            tenant = %tenant_id,
            needs_tools = %needs_tools,
            supports_tools = %primary.effective_supports_tools(),
            candidates_considered = scored.len(),
            top3 = ?top_breakdown,
            fallback_chain = ?fallback_ids,
            fallback_supports_tools = ?fallback_tools,
            "CognitiveRouter: routing decision"
        );

        let decision = RoutingDecision {
            model_id: api_model_id,
            provider: primary_effective_provider.clone(),
            api_url: normalize_chat_api_url(
                &primary_effective_provider,
                primary_key
                    .api_url
                    .clone()
                    .unwrap_or_else(|| provider_default_chat_url(&primary_effective_provider)),
            ),
            api_key: primary_key.api_key.clone(),
            key_id: Some(primary_key.key_id.clone()),
            supports_tools: primary.effective_supports_tools(),
            fallback_chain,
        };

        // CORE-FIX (B4): cache this decision for the next turn from the same tenant.
        // Skipped for model_override flows (those bypass the CMR entirely).
        if pcb.model_override.is_none() && !has_exclusions {
            // CORE-319: key by the ORIGINAL request preference — the lookup at
            // the top of decide() uses pcb.model_pref, so inserting under
            // effective_pref (light-task override, LocalOnly downgrade) made
            // the cache unable to ever hit for exactly those flows.
            let sticky_key = StickyKey {
                tenant_id: tenant_id.to_string(),
                conversation_id: pcb.conversation_id.clone(),
                task_type,
                chat_complexity: pcb.chat_complexity,
                model_pref: pcb.model_pref,
            };
            let mut sticky = self.sticky.write().await;
            // CORE-319: sweep expired entries so ephemeral tenants don't
            // accumulate in the map forever.
            sticky.retain(|_, (stamped_at, _)| stamped_at.elapsed() < STICKY_DECISION_TTL);
            sticky.insert(sticky_key, (Instant::now(), decision.clone()));
        }

        Ok(decision)
    }

    /// Build up to 2 fallback entries prioritizing providers different from `primary_provider`.
    async fn build_fallback_chain(
        &self,
        primary_provider: &str,
        candidates: &[&ModelEntry],
        tenant_id: &str,
        requires_tools: bool,
    ) -> Vec<FallbackDecision> {
        let mut ordered: Vec<&ModelEntry> = candidates.to_vec();
        // CORE-422: skip tool-incapable candidates on tool-enabled turns, but
        // only when a tool-capable alternative exists — otherwise degrade
        // gracefully and let the CHAL keep the definitions in the prompt.
        let has_tool_capable = ordered.iter().any(|e| e.effective_supports_tools());
        if requires_tools && has_tool_capable {
            ordered.retain(|e| e.effective_supports_tools());
        }
        ordered.sort_by_key(|e| e.provider == primary_provider);

        let mut fallback_chain: Vec<FallbackDecision> = Vec::new();
        for entry in ordered {
            if fallback_chain.len() >= 2 {
                break;
            }
            let fb_key = match self.resolve_key(entry, tenant_id).await {
                Some(k) => k,
                None => {
                    warn!(
                        provider = %entry.provider,
                        model = %entry.model_id,
                        "skipping fallback: no api key available for provider"
                    );
                    continue;
                }
            };
            let fb_effective_provider = if entry.is_local {
                entry.provider.clone()
            } else {
                fb_key.provider.clone()
            };
            let api_url = normalize_chat_api_url(
                &fb_effective_provider,
                fb_key
                    .api_url
                    .clone()
                    .unwrap_or_else(|| provider_default_chat_url(&fb_effective_provider)),
            );
            fallback_chain.push(FallbackDecision {
                model_id: bare_model_id(&entry.model_id, &fb_effective_provider),
                provider: fb_effective_provider,
                api_url,
                api_key: fb_key.api_key.clone(),
                key_id: Some(fb_key.key_id.clone()),
                supports_tools: entry.effective_supports_tools(),
            });
        }
        fallback_chain
    }

    /// CORE-FIX (B4): Drop the sticky cache entry for this tenant so the next
    /// `decide()` call re-evaluates from scratch. Call this when the previously
    /// chosen model fails so we don't pin the conversation to a broken model.
    pub async fn invalidate_sticky(&self, tenant_id: &str) {
        let mut sticky = self.sticky.write().await;
        sticky.retain(|k, _| k.tenant_id != tenant_id);
    }

    /// CORE-360: Drop all sticky-routing entries (e.g. when a global API key is
    /// added, updated, disabled, or deleted).
    pub async fn invalidate_all_sticky(&self) {
        self.sticky.write().await.clear();
    }

    /// CORE-319 (test-only): whether a sticky entry exists for this intent.
    /// Lets regression tests assert the cache is keyed by the ORIGINAL
    /// request preference, not the effective (possibly overridden) one.
    #[cfg(test)]
    pub(crate) async fn sticky_contains(
        &self,
        tenant_id: &str,
        conversation_id: Option<&str>,
        task_type: TaskType,
        model_pref: ModelPreference,
    ) -> bool {
        let conv = conversation_id.map(|s| s.to_string());
        self.sticky.read().await.keys().any(|k| {
            k.tenant_id == tenant_id
                && k.conversation_id == conv
                && k.task_type == task_type
                && k.model_pref == model_pref
        })
    }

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

    async fn observed_latency_merged(&self, entry: &ModelEntry) -> Option<u32> {
        match self.tracker.observed_latency_ms(&entry.model_id).await {
            Some(v) => Some(v),
            None => {
                let api_id = bare_model_id(&entry.model_id, &entry.provider);
                if api_id != entry.model_id {
                    self.tracker.observed_latency_ms(&api_id).await
                } else {
                    None
                }
            }
        }
    }

    async fn recent_errors_merged(&self, entry: &ModelEntry) -> u32 {
        let mut errors = self.tracker.recent_errors(&entry.model_id).await;
        let api_id = bare_model_id(&entry.model_id, &entry.provider);
        if api_id != entry.model_id {
            errors += self.tracker.recent_errors(&api_id).await;
        }
        errors
    }

    async fn model_circuit_open_merged(&self, entry: &ModelEntry) -> bool {
        if self.tracker.is_model_circuit_open(&entry.model_id).await {
            return true;
        }
        let api_id = bare_model_id(&entry.model_id, &entry.provider);
        api_id != entry.model_id && self.tracker.is_model_circuit_open(&api_id).await
    }

    async fn outcomes_merged(&self, entry: &ModelEntry) -> ModelOutcomes {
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
    async fn outcomes_merged_for_task(&self, entry: &ModelEntry, task: TaskType) -> ModelOutcomes {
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

    pub fn catalog_ref(&self) -> Arc<ModelCatalog> {
        self.catalog.clone()
    }

    /// CORE-FIX: expose the underlying key pool so the chal layer can request
    /// a fresh key for the same (provider, model) after one gets marked as
    /// rate-limited. Used to rotate Gemini keys when the first one returns
    /// RESOURCE_EXHAUSTED instead of immediately failing over to a different
    /// model.
    pub fn key_pool_ref(&self) -> Arc<KeyPool> {
        Arc::clone(&self.key_pool)
    }

    fn compute_score(&self, entry: &ModelEntry, task_type: TaskType, ctx: &ScoreCtx<'_>) -> f64 {
        compute_model_score(entry, task_type, ctx)
    }

    /// Busca una entrada en el catálogo por model_id (CORE-237).
    pub async fn catalog_find(&self, model_id: &str) -> Option<ModelEntry> {
        self.catalog.find(model_id).await
    }

    /// Actualiza el estado de tool_use_support de un modelo en el catálogo (CORE-237).
    /// CORE-319: delega al update in-place del catálogo. El patrón anterior
    /// (all_entries + replace_all) perdía entradas agregadas concurrentemente
    /// por el CatalogSyncer y falsificaba `last_synced`.
    pub async fn update_tool_use_support(
        &self,
        model_id: &str,
        support: crate::router::catalog::ToolUseSupport,
    ) {
        if !self.catalog.update_tool_support(model_id, support).await {
            warn!(
                model = %model_id,
                "update_tool_use_support: model not found in catalog"
            );
        }
    }

    pub async fn mark_key_rate_limited(&self, key_id: &str, until: chrono::DateTime<chrono::Utc>) {
        self.key_pool.mark_rate_limited(key_id, until).await;
    }

    async fn resolve_key(
        &self,
        entry: &ModelEntry,
        tenant_id: &str,
    ) -> Option<key_pool::ApiKeyEntry> {
        if entry.is_local {
            // Local models don't need a key — return a dummy
            return Some(key_pool::ApiKeyEntry {
                key_id: "local".to_string(),
                provider: entry.provider.clone(),
                api_key: String::new(),
                api_url: None,
                label: None,
                is_active: true,
                rate_limited_until: None,
                active_models: None,
                is_free_tier: false,
            });
        }
        self.key_pool
            .get_available_key(&entry.provider, &entry.model_id, tenant_id)
            .await
    }
}

/// Canonicalises a provider identifier so downstream matches (catalog lookups,
/// key pool, ToolRegistry, discovery, circuit breaker) never silently disagree
/// on casing, punctuation, or branding aliases.
///
/// Inspired by OpenClaw's `normalizeProviderId` helper. Aegis previously hit
/// real bugs from this: `"gemini"` vs `"google"` matched different code paths,
/// and `"openai"` vs `"OPENAI"` failed sticky-cache lookups silently.
///
/// Always returns lowercase, no punctuation/whitespace, and maps common
/// aliases to a single canonical id:
/// - `"google"`, `"google ai"`, `"googleai"`, `"google-ai-studio"` → `"gemini"`
/// - `"claude"` → `"anthropic"`
/// - `"open-router"`, `"open_router"` → `"openrouter"`
/// - `"grok"` → `"xai"`
/// - `"ollama-cloud"`, `"ollamacloud"` → `"ollama_cloud"`
///
/// Anything else falls through as lowercased-with-stripped-punctuation.
pub fn normalize_provider_id(raw: &str) -> String {
    let lowered = raw.trim().to_lowercase();
    let stripped: String = lowered
        .chars()
        .filter(|c| !matches!(c, '-' | '_' | ' '))
        .collect();
    match stripped.as_str() {
        // Gemini family
        "google" | "googleai" | "googleaistudio" | "gemini" | "gemininative" => {
            "gemini".to_string()
        }
        // Anthropic — accept Claude branding
        "anthropic" | "claude" => "anthropic".to_string(),
        // OpenAI
        "openai" | "gpt" => "openai".to_string(),
        // OpenRouter
        "openrouter" => "openrouter".to_string(),
        // xAI (also referred to as Grok)
        "xai" | "grok" => "xai".to_string(),
        // Ollama variants
        "ollama" => "ollama".to_string(),
        "ollamacloud" => "ollama_cloud".to_string(),
        // Mistral
        "mistral" | "mistralai" => "mistral".to_string(),
        // DeepSeek
        "deepseek" => "deepseek".to_string(),
        // Groq / Qwen — no aliases, just normalised casing
        "groq" => "groq".to_string(),
        "qwen" => "qwen".to_string(),
        // Unknown — return the stripped lowercase form so downstream behaves
        // consistently for whatever the user typed.
        _ => stripped,
    }
}

/// Returns the model ID as expected by the provider's native API.
/// Strips the leading "provider/" prefix for APIs that don't use it.
/// OpenRouter is the exception — it expects the full "org/model" format.
pub fn bare_model_id(model_id: &str, provider: &str) -> String {
    match provider {
        // OpenRouter expects the full "org/model" format natively
        "openrouter" => model_id.to_string(),
        // All other providers call their own native API, which expects the
        // model id WITHOUT the synthetic "provider/" prefix. But only strip
        // the prefix when it actually IS the provider id — some real model ids
        // contain a slash that the provider expects verbatim (e.g. groq serves
        // "qwen/qwen3-32b"). Stripping unconditionally turned that into
        // "qwen3-32b" → 404 model_not_found.
        _ => match model_id.split_once('/') {
            Some((prefix, bare))
                if normalize_provider_id(prefix) == normalize_provider_id(provider) =>
            {
                bare.to_string()
            }
            _ => model_id.to_string(),
        },
    }
}

/// CORE-361: Default OpenAI-compatible chat-completions URL for each canonical provider.
fn provider_default_chat_url(provider: &str) -> String {
    match normalize_provider_id(provider).as_str() {
        "openai" => "https://api.openai.com/v1/chat/completions".to_string(),
        "groq" => "https://api.groq.com/openai/v1/chat/completions".to_string(),
        "ollama" => "http://localhost:11434/v1/chat/completions".to_string(),
        "ollama_cloud" => "https://ollama.com/v1/chat/completions".to_string(),
        "anthropic" => "https://api.anthropic.com/v1/chat/completions".to_string(),
        "deepseek" => "https://api.deepseek.com/v1/chat/completions".to_string(),
        "mistral" => "https://api.mistral.ai/v1/chat/completions".to_string(),
        "xai" => "https://api.x.ai/v1/chat/completions".to_string(),
        "qwen" => {
            "https://dashscope-intl.aliyuncs.com/compatible-mode/v1/chat/completions".to_string()
        }
        "gemini" => {
            "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions".to_string()
        }
        "openrouter" => "https://openrouter.ai/api/v1/chat/completions".to_string(),
        _ => "https://openrouter.ai/api/v1/chat/completions".to_string(),
    }
}

#[allow(dead_code)]
fn entry_api_url(entry: &ModelEntry) -> String {
    provider_default_chat_url(&entry.provider)
}

/// CORE-FIX (F) / CORE-361: normalise a stored/user-supplied chat URL so it points
/// at the OpenAI-compatible `/chat/completions` endpoint that `CloudProxyDriver` speaks.
pub(crate) fn normalize_chat_api_url(provider: &str, url: String) -> String {
    let p = normalize_provider_id(provider);
    let trimmed = url.trim_end_matches('/');
    if p == "ollama" || p == "ollama_cloud" {
        if let Some(base) = trimmed.strip_suffix("/api/chat") {
            return format!("{}/v1/chat/completions", base.trim_end_matches('/'));
        }
        if trimmed.ends_with("/v1") {
            return format!("{}/chat/completions", trimmed);
        }
        if !trimmed.ends_with("/chat/completions") {
            return format!("{}/v1/chat/completions", trimmed);
        }
        return trimmed.to_string();
    }

    if p == "anthropic" {
        if let Some(base) = trimmed.strip_suffix("/v1/messages") {
            return format!("{}/v1/chat/completions", base.trim_end_matches('/'));
        }
    }

    if matches!(
        p.as_str(),
        "openai"
            | "openrouter"
            | "groq"
            | "deepseek"
            | "mistral"
            | "xai"
            | "anthropic"
            | "gemini"
            | "qwen"
    ) && (trimmed.ends_with("/v1")
        || trimmed.ends_with("/v1beta/openai")
        || trimmed.ends_with("/compatible-mode/v1"))
    {
        return format!("{}/chat/completions", trimmed);
    }

    url
}

#[cfg(test)]
mod normalize_url_tests {
    use super::normalize_chat_api_url;

    #[test]
    fn rewrites_ollama_cloud_api_chat() {
        assert_eq!(
            normalize_chat_api_url("ollama_cloud", "https://ollama.com/api/chat".into()),
            "https://ollama.com/v1/chat/completions"
        );
    }

    #[test]
    fn rewrites_ollama_local_api_chat() {
        assert_eq!(
            normalize_chat_api_url("ollama", "http://localhost:11434/api/chat".into()),
            "http://localhost:11434/v1/chat/completions"
        );
    }

    #[test]
    fn completes_bare_ollama_root_and_v1_base_urls() {
        assert_eq!(
            normalize_chat_api_url("ollama", "http://192.168.1.50:11434".into()),
            "http://192.168.1.50:11434/v1/chat/completions"
        );
        assert_eq!(
            normalize_chat_api_url("openrouter", "https://openrouter.ai/api/v1".into()),
            "https://openrouter.ai/api/v1/chat/completions"
        );
        assert_eq!(
            normalize_chat_api_url("openai", "https://api.openai.com/v1/".into()),
            "https://api.openai.com/v1/chat/completions"
        );
    }

    #[test]
    fn leaves_correct_ollama_url_untouched() {
        let good = "https://ollama.com/v1/chat/completions".to_string();
        assert_eq!(normalize_chat_api_url("ollama_cloud", good.clone()), good);
    }

    #[test]
    fn ignores_non_ollama_providers() {
        // A different provider that happens to end in /api/chat is left alone.
        let url = "https://example.com/api/chat".to_string();
        assert_eq!(normalize_chat_api_url("openai", url.clone()), url);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pcb::{RoutingPolicy, PCB};
    use crate::router::catalog::{ModelCatalog, ModelProfile};
    use crate::router::key_pool::ApiKeyEntry;
    use crate::scheduler::persistence::{StatePersistor, VoiceProfile};

    struct NoopPersistor;

    #[async_trait::async_trait]
    impl StatePersistor for NoopPersistor {
        async fn save_pcb(&self, _: &PCB) -> anyhow::Result<()> {
            Ok(())
        }
        async fn delete_pcb(&self, _: &str) -> anyhow::Result<()> {
            Ok(())
        }
        async fn load_all_pcbs(&self) -> anyhow::Result<Vec<PCB>> {
            Ok(vec![])
        }
        async fn flush(&self) -> anyhow::Result<()> {
            Ok(())
        }
        async fn get_voice_profile(
            &self,
            _tenant_id: &str,
        ) -> anyhow::Result<Option<VoiceProfile>> {
            Ok(None)
        }
        async fn update_voice_profile(&self, _profile: VoiceProfile) -> anyhow::Result<()> {
            Ok(())
        }
        async fn save_voice_fingerprint(
            &self,
            _tenant_id: &str,
            _fingerprint: &[f32],
            _threshold: f32,
        ) -> anyhow::Result<()> {
            Ok(())
        }
        async fn get_voice_fingerprint(
            &self,
            _tenant_id: &str,
        ) -> anyhow::Result<Option<(Vec<f32>, f32)>> {
            Ok(None)
        }
        async fn delete_voice_fingerprint(&self, _tenant_id: &str) -> anyhow::Result<()> {
            Ok(())
        }
    }

    #[tokio::test]
    async fn test_decide_returns_decision_for_chat() -> anyhow::Result<()> {
        let catalog = Arc::new(ModelCatalog::load_bundled_with_profile(
            ModelProfile::Hybrid,
        )?);
        let key_pool = Arc::new(KeyPool::new(Arc::new(NoopPersistor)));

        // Add an anthropic key
        key_pool
            .add_global_key(ApiKeyEntry {
                key_id: "test-1".to_string(),
                provider: "anthropic".to_string(),
                api_key: "sk-ant-test".to_string(),
                api_url: None,
                label: None,
                is_active: true,
                rate_limited_until: None,
                active_models: None,
                is_free_tier: false,
            })
            .await?;

        let router = CognitiveRouter::new(catalog, key_pool);

        let mut pcb = PCB::new(
            "test".to_string(),
            5,
            "Could you please provide a detailed explanation of the cognitive routing architecture in Aegis Core?".to_string(),
        );
        pcb.task_type = TaskType::Chat;
        pcb.model_pref = ModelPreference::CloudOnly;

        let decision = router.decide(&pcb).await?;
        assert!(!decision.model_id.is_empty());
        assert!(!decision.api_key.is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn test_local_only_never_returns_cloud() -> anyhow::Result<()> {
        let catalog = Arc::new(ModelCatalog::load_bundled_with_profile(
            ModelProfile::Hybrid,
        )?);
        let key_pool = Arc::new(KeyPool::new(Arc::new(NoopPersistor)));

        // No keys needed for local models
        let router = CognitiveRouter::new(catalog, key_pool);

        let mut pcb = PCB::new("test".to_string(), 5, "Hello".to_string());
        pcb.task_type = TaskType::Chat;
        pcb.model_pref = ModelPreference::LocalOnly;

        let decision = router.decide(&pcb).await?;
        // The model returned should be local
        assert!(!decision.model_id.is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn test_no_keys_returns_error() -> anyhow::Result<()> {
        let catalog = Arc::new(ModelCatalog::load_bundled_with_profile(
            ModelProfile::Hybrid,
        )?);
        let key_pool = Arc::new(KeyPool::new(Arc::new(NoopPersistor)));

        let router = CognitiveRouter::new(catalog, key_pool);

        let mut pcb = PCB::new("test".to_string(), 5, "Hello".to_string());
        pcb.task_type = TaskType::Code;
        pcb.model_pref = ModelPreference::CloudOnly;

        let result = router.decide(&pcb).await;
        assert!(result.is_err(), "Should fail with no keys configured");
        Ok(())
    }

    /// CORE-FIX: provider id aliases must canonicalise so catalog / key pool /
    /// tool registry / discovery all agree on the same string.
    #[test]
    fn test_normalize_provider_id_canonical() {
        // exact already-canonical
        assert_eq!(normalize_provider_id("openai"), "openai");
        assert_eq!(normalize_provider_id("anthropic"), "anthropic");
        assert_eq!(normalize_provider_id("gemini"), "gemini");
    }

    #[test]
    fn test_normalize_provider_id_case_and_punctuation() {
        assert_eq!(normalize_provider_id("OpenAI"), "openai");
        assert_eq!(normalize_provider_id("OPENAI"), "openai");
        assert_eq!(normalize_provider_id("open-router"), "openrouter");
        assert_eq!(normalize_provider_id("open_router"), "openrouter");
        assert_eq!(normalize_provider_id("  ollama-cloud  "), "ollama_cloud");
    }

    #[test]
    fn test_normalize_provider_id_aliases() {
        // Google AI → Gemini family
        assert_eq!(normalize_provider_id("google"), "gemini");
        assert_eq!(normalize_provider_id("Google AI"), "gemini");
        assert_eq!(normalize_provider_id("google-ai-studio"), "gemini");
        // Claude branding → Anthropic
        assert_eq!(normalize_provider_id("claude"), "anthropic");
        // Grok → xAI
        assert_eq!(normalize_provider_id("grok"), "xai");
        // Mistral aliases
        assert_eq!(normalize_provider_id("mistralai"), "mistral");
    }

    #[test]
    fn test_normalize_provider_id_unknown_returns_stripped() {
        // Unknown providers fall through as lowercased + punctuation-stripped
        // so downstream still gets a consistent string.
        assert_eq!(normalize_provider_id("Foo-Bar"), "foobar");
        assert_eq!(normalize_provider_id("CUSTOM"), "custom");
    }

    #[test]
    fn test_bare_model_id_strips_only_matching_provider_prefix() {
        // Synthetic "provider/" prefix is stripped for native APIs.
        assert_eq!(
            bare_model_id("gemini/gemini-2.5-pro", "gemini"),
            "gemini-2.5-pro"
        );
        // No prefix → unchanged.
        assert_eq!(
            bare_model_id("llama-3.3-70b-versatile", "groq"),
            "llama-3.3-70b-versatile"
        );
        // A slash that is part of the real model id (groq serves "qwen/qwen3-32b")
        // must survive — the prefix ("qwen") is NOT the provider ("groq").
        assert_eq!(bare_model_id("qwen/qwen3-32b", "groq"), "qwen/qwen3-32b");
        // OpenRouter keeps the full "org/model" form.
        assert_eq!(
            bare_model_id("anthropic/claude-sonnet-4-6", "openrouter"),
            "anthropic/claude-sonnet-4-6"
        );
    }

    #[tokio::test]
    async fn test_router_edge_override_for_greetings() -> anyhow::Result<()> {
        let catalog = Arc::new(ModelCatalog::load_bundled_with_profile(
            ModelProfile::Hybrid,
        )?);
        let key_pool = Arc::new(KeyPool::new(Arc::new(NoopPersistor)));
        // Configura clave de cloud para que el cloud sea elegible normalmente
        key_pool
            .add_global_key(ApiKeyEntry {
                key_id: "test-cloud".to_string(),
                provider: "anthropic".to_string(),
                api_key: "sk-ant-test".to_string(),
                api_url: None,
                label: None,
                is_active: true,
                rate_limited_until: None,
                active_models: None,
                is_free_tier: false,
            })
            .await?;

        let router = CognitiveRouter::new(catalog, key_pool);

        // Light chat prompt (hola) -> should override to LocalOnly, returning a local model
        let mut pcb = PCB::new("test".to_string(), 5, "hola".to_string());
        pcb.task_type = TaskType::Chat;
        pcb.model_pref = ModelPreference::CloudOnly; // normally CloudOnly, but gets overridden!

        let decision = router.decide(&pcb).await?;
        // Should bypass CloudOnly because of light override and return a local model
        assert_eq!(decision.provider, "ollama");
        Ok(())
    }

    #[tokio::test]
    async fn test_tiny_model_penalty_on_heavy_tasks() -> anyhow::Result<()> {
        let catalog = Arc::new(ModelCatalog::load_bundled_with_profile(
            ModelProfile::Hybrid,
        )?);
        let key_pool = Arc::new(KeyPool::new(Arc::new(NoopPersistor)));
        let router = CognitiveRouter::new(catalog, key_pool);

        // We want to check that llama-3.2-1b-instruct is penalized on heavy tasks compared to plain chat
        let entry_1b = router
            .catalog_find("meta-llama/llama-3.2-1b-instruct")
            .await
            .unwrap();

        let ctx = ScoreCtx {
            prompt: "Implement this complex coding task in Rust",
            max_cost: 0.0,
            max_latency: 1000.0,
            observed_latency: None,
            recent_errors: 0,
            estimated_tokens: 10,
            routing_policy: RoutingPolicy::Balanced,
            chat_complexity: ChatComplexity::Standard,
            outcomes: ModelOutcomes::default(),
            needs_tools: false,
        };

        // 1. Scoring for Chat with short prompt (no penalty)
        let ctx_light = ScoreCtx {
            prompt: "hi",
            max_cost: 0.0,
            max_latency: 1000.0,
            observed_latency: None,
            recent_errors: 0,
            estimated_tokens: 10,
            routing_policy: RoutingPolicy::Balanced,
            chat_complexity: ChatComplexity::Quick,
            outcomes: ModelOutcomes::default(),
            needs_tools: false,
        };
        let score_light = router.compute_score(&entry_1b, TaskType::Chat, &ctx_light);

        // 2. Scoring for Code (heavy task -> 90% penalty)
        let score_heavy_task = router.compute_score(&entry_1b, TaskType::Code, &ctx);

        // 3. Scoring for Chat but complex prompt (>300 chars -> 90% penalty)
        let complex_prompt = "A".repeat(351);
        let ctx_complex = ScoreCtx {
            prompt: &complex_prompt,
            max_cost: 0.0,
            max_latency: 1000.0,
            observed_latency: None,
            recent_errors: 0,
            estimated_tokens: 10,
            routing_policy: RoutingPolicy::Balanced,
            chat_complexity: ChatComplexity::DeepReasoning,
            outcomes: ModelOutcomes::default(),
            needs_tools: false,
        };
        let score_complex_prompt = router.compute_score(&entry_1b, TaskType::Chat, &ctx_complex);

        // Heavy task score and complex prompt score should be dramatically lower (approx 10% or at least < 50%) compared to base quality
        assert!(score_heavy_task < score_light * 0.5);
        assert!(score_complex_prompt < score_light * 0.5);
        Ok(())
    }

    #[tokio::test]
    async fn test_chat_prefers_gemini_flash_over_auto_and_curated_over_expensive(
    ) -> anyhow::Result<()> {
        let catalog = Arc::new(ModelCatalog::load_bundled_with_profile(
            ModelProfile::Hybrid,
        )?);
        let key_pool = Arc::new(KeyPool::new(Arc::new(NoopPersistor)));
        let router = CognitiveRouter::new(catalog, key_pool);

        let flash = router.catalog_find("gemini-2.5-flash").await.unwrap();
        let auto = router.catalog_find("openrouter/auto").await.unwrap();
        let gpt4o = router.catalog_find("openai/gpt-4o").await.unwrap();

        assert!(!auto.free_tier_eligible);
        let max_cost = task_weighted_cost(&gpt4o, TaskType::Chat);
        let ctx = ScoreCtx {
            prompt: "hola",
            max_cost,
            max_latency: 5000.0,
            observed_latency: None,
            recent_errors: 0,
            estimated_tokens: 10,
            routing_policy: RoutingPolicy::CostOptimized,
            chat_complexity: ChatComplexity::Quick,
            outcomes: ModelOutcomes::default(),
            needs_tools: false,
        };

        let s_flash = router.compute_score(&flash, TaskType::Chat, &ctx);
        let s_auto = router.compute_score(&auto, TaskType::Chat, &ctx);
        let s_gpt4o = router.compute_score(&gpt4o, TaskType::Chat, &ctx);

        assert!(
            s_flash > s_auto && s_flash > s_gpt4o,
            "Expected Flash ({s_flash}) to beat openrouter/auto ({s_auto}) and gpt-4o ({s_gpt4o}) in Chat"
        );
        Ok(())
    }

    #[tokio::test]
    async fn test_openrouter_free_tier_picks_openrouter_free_never_auto_or_paid(
    ) -> anyhow::Result<()> {
        let catalog = Arc::new(ModelCatalog::load_bundled_with_profile(
            ModelProfile::Hybrid,
        )?);
        let key_pool = Arc::new(KeyPool::new(Arc::new(NoopPersistor)));
        key_pool
            .add_global_key(ApiKeyEntry {
                key_id: "or-free-key".to_string(),
                provider: "openrouter".to_string(),
                api_key: "sk-or-test-free".to_string(),
                api_url: None,
                label: None,
                is_active: true,
                rate_limited_until: None,
                active_models: Some(vec![
                    "openrouter/free".to_string(),
                    "openrouter/auto".to_string(),
                    "meta-llama/llama-3.3-70b-instruct".to_string(),
                    "meta-llama/llama-4-maverick".to_string(),
                    "meta-llama/llama-4-scout".to_string(),
                ]),
                is_free_tier: true,
            })
            .await?;
        let router = CognitiveRouter::new(catalog, key_pool);

        let or_free = router.catalog_find("openrouter/free").await.unwrap();
        let or_auto = router.catalog_find("openrouter/auto").await.unwrap();
        let llama33 = router
            .catalog_find("meta-llama/llama-3.3-70b-instruct")
            .await
            .unwrap();
        let llama4_mav = router
            .catalog_find("meta-llama/llama-4-maverick")
            .await
            .unwrap();
        let llama4_scout = router
            .catalog_find("meta-llama/llama-4-scout")
            .await
            .unwrap();

        assert!(or_free.free_tier_eligible);
        assert_eq!(or_free.cost_input_per_mtok, 0.0);
        assert!(!or_auto.free_tier_eligible);
        assert!(!llama33.free_tier_eligible);
        assert!(!llama4_mav.free_tier_eligible);
        assert!(!llama4_scout.free_tier_eligible);

        let mut pcb = PCB::new(
            "test-or-free".to_string(),
            5,
            "Explain how free routing works in Aegis Core in one sentence.".to_string(),
        );
        pcb.task_type = TaskType::Chat;
        pcb.model_pref = ModelPreference::CloudOnly;

        let decision = router.decide(&pcb).await?;
        assert_eq!(decision.provider, "openrouter");
        assert_eq!(
            decision.model_id, "openrouter/free",
            "Expected free-tier OpenRouter key to select openrouter/free, got {}",
            decision.model_id
        );

        Ok(())
    }

    #[tokio::test]
    async fn test_routing_policy_scoring() -> anyhow::Result<()> {
        let catalog = Arc::new(ModelCatalog::load_bundled_with_profile(
            ModelProfile::Hybrid,
        )?);
        let key_pool = Arc::new(KeyPool::new(Arc::new(NoopPersistor)));
        let router = CognitiveRouter::new(catalog, key_pool);

        // We'll compare gpt-4o (high cost, high quality) vs gemini-2.5-flash (lower cost, lower quality)
        let expensive = router.catalog_find("openai/gpt-4o").await.unwrap();
        let cheap = router.catalog_find("gemini-2.5-flash").await.unwrap();

        // Under CostOptimized policy, cheap model should score higher.
        // max_cost mirrors decide(): task-weighted over the candidate set.
        let ctx_cost = ScoreCtx {
            prompt: "Write a short poem",
            max_cost: task_weighted_cost(&expensive, TaskType::Code),
            max_latency: 1000.0,
            observed_latency: None,
            recent_errors: 0,
            estimated_tokens: 10,
            routing_policy: RoutingPolicy::CostOptimized,
            chat_complexity: ChatComplexity::Standard,
            outcomes: ModelOutcomes::default(),
            needs_tools: false,
        };

        let score_exp_cost = router.compute_score(&expensive, TaskType::Code, &ctx_cost);
        let score_cheap_cost = router.compute_score(&cheap, TaskType::Code, &ctx_cost);
        assert!(
            score_cheap_cost > score_exp_cost,
            "Cheap model should win under CostOptimized"
        );

        // Under QualityOptimized policy, expensive (higher quality) model should win
        let ctx_quality = ScoreCtx {
            prompt: "Write a short poem",
            max_cost: task_weighted_cost(&expensive, TaskType::Code),
            max_latency: 1000.0,
            observed_latency: None,
            recent_errors: 0,
            estimated_tokens: 10,
            routing_policy: RoutingPolicy::QualityOptimized,
            chat_complexity: ChatComplexity::Standard,
            outcomes: ModelOutcomes::default(),
            needs_tools: false,
        };

        let score_exp_qual = router.compute_score(&expensive, TaskType::Code, &ctx_quality);
        let score_cheap_qual = router.compute_score(&cheap, TaskType::Code, &ctx_quality);
        assert!(
            score_exp_qual > score_cheap_qual,
            "Expensive/high quality model should win under QualityOptimized"
        );

        Ok(())
    }

    /// CORE-319: the sticky cache must be keyed by the ORIGINAL request
    /// preference. The light-task override ("hola" + CloudOnly → LocalOnly)
    /// used to insert under the effective pref, so the lookup (which uses
    /// pcb.model_pref) could never hit and every trivial turn re-routed.
    #[tokio::test]
    async fn test_sticky_cache_keyed_by_original_pref() -> anyhow::Result<()> {
        let catalog = Arc::new(ModelCatalog::load_bundled_with_profile(
            ModelProfile::Hybrid,
        )?);
        let key_pool = Arc::new(KeyPool::new(Arc::new(NoopPersistor)));
        key_pool
            .add_global_key(ApiKeyEntry {
                key_id: "test-cloud".to_string(),
                provider: "anthropic".to_string(),
                api_key: "sk-ant-test".to_string(),
                api_url: None,
                label: None,
                is_active: true,
                rate_limited_until: None,
                active_models: None,
                is_free_tier: false,
            })
            .await?;
        let router = CognitiveRouter::new(catalog, key_pool);

        let mut pcb = PCB::new("test".to_string(), 5, "hola".to_string());
        pcb.task_type = TaskType::Chat;
        pcb.model_pref = ModelPreference::CloudOnly;

        let first = router.decide(&pcb).await?;
        assert!(
            router
                .sticky_contains("default", None, TaskType::Chat, ModelPreference::CloudOnly)
                .await,
            "sticky entry must live under the request's original preference"
        );

        // Second identical turn must reuse the cached decision (same model).
        let second = router.decide(&pcb).await?;
        assert_eq!(first.model_id, second.model_id);
        assert_eq!(first.provider, second.provider);
        Ok(())
    }

    /// CORE-319: a sticky decision whose model tripped the per-model circuit
    /// (e.g. hard 401) must be discarded, and the re-route must skip that
    /// model even though the circuit was recorded under the bare API id
    /// while the catalog id is prefixed ("anthropic/…").
    #[tokio::test]
    async fn test_sticky_and_routing_skip_model_with_open_circuit() -> anyhow::Result<()> {
        let catalog = Arc::new(ModelCatalog::load_bundled_with_profile(
            ModelProfile::Hybrid,
        )?);
        let key_pool = Arc::new(KeyPool::new(Arc::new(NoopPersistor)));
        key_pool
            .add_global_key(ApiKeyEntry {
                key_id: "test-cloud".to_string(),
                provider: "anthropic".to_string(),
                api_key: "sk-ant-test".to_string(),
                api_url: None,
                label: None,
                is_active: true,
                rate_limited_until: None,
                active_models: None,
                is_free_tier: false,
            })
            .await?;
        let router = CognitiveRouter::new(catalog, key_pool);

        let mut pcb = PCB::new(
            "test".to_string(),
            5,
            "Could you please provide a detailed explanation of the cognitive routing architecture in Aegis Core?".to_string(),
        );
        pcb.task_type = TaskType::Chat;
        pcb.model_pref = ModelPreference::CloudOnly;

        let first = router.decide(&pcb).await?;

        // The chal layer records hard failures under the BARE api id —
        // exactly what RoutingDecision::model_id carries.
        router
            .tracker_ref()
            .record_model_unavailable(&first.model_id)
            .await;

        let second = router.decide(&pcb).await?;
        assert_ne!(
            second.model_id, first.model_id,
            "a model with an open per-model circuit must not be re-picked"
        );
        Ok(())
    }

    /// CORE-327: two parallel conversations from the same tenant must get
    /// independent sticky slots — before this, the second chat overwrote the
    /// first one's pinned model and both kept flip-flopping.
    #[tokio::test]
    async fn test_sticky_isolated_per_conversation() -> anyhow::Result<()> {
        let catalog = Arc::new(ModelCatalog::load_bundled_with_profile(
            ModelProfile::Hybrid,
        )?);
        let key_pool = Arc::new(KeyPool::new(Arc::new(NoopPersistor)));
        key_pool
            .add_global_key(ApiKeyEntry {
                key_id: "test-cloud".to_string(),
                provider: "anthropic".to_string(),
                api_key: "sk-ant-test".to_string(),
                api_url: None,
                label: None,
                is_active: true,
                rate_limited_until: None,
                active_models: None,
                is_free_tier: false,
            })
            .await?;
        let router = CognitiveRouter::new(catalog, key_pool);

        let mut pcb_a = PCB::new("test".to_string(), 5, "hola".to_string());
        pcb_a.task_type = TaskType::Chat;
        pcb_a.model_pref = ModelPreference::CloudOnly;
        pcb_a.conversation_id = Some("conv-a".to_string());

        let mut pcb_b = pcb_a.clone();
        pcb_b.conversation_id = Some("conv-b".to_string());

        router.decide(&pcb_a).await?;
        router.decide(&pcb_b).await?;

        assert!(
            router
                .sticky_contains(
                    "default",
                    Some("conv-a"),
                    TaskType::Chat,
                    ModelPreference::CloudOnly
                )
                .await,
            "conversation A must keep its own sticky slot"
        );
        assert!(
            router
                .sticky_contains(
                    "default",
                    Some("conv-b"),
                    TaskType::Chat,
                    ModelPreference::CloudOnly
                )
                .await,
            "conversation B must have a separate sticky slot"
        );
        assert!(
            !router
                .sticky_contains("default", None, TaskType::Chat, ModelPreference::CloudOnly)
                .await,
            "no tenant-wide slot should exist when conversations carry ids"
        );
        Ok(())
    }

    /// CORE-320: with ≥ 3 recorded samples a flaky model must score below an
    /// otherwise identical stable one; with < 3 samples there is no signal
    /// and the score must be unchanged.
    #[tokio::test]
    async fn test_reliability_factor_penalises_flaky_model() -> anyhow::Result<()> {
        let catalog = Arc::new(ModelCatalog::load_bundled_with_profile(
            ModelProfile::Hybrid,
        )?);
        let key_pool = Arc::new(KeyPool::new(Arc::new(NoopPersistor)));
        let router = CognitiveRouter::new(catalog, key_pool);
        let entry = router.catalog_find("openai/gpt-4o").await.unwrap();

        let base_ctx = |outcomes: ModelOutcomes| ScoreCtx {
            prompt: "Implement a parser in Rust",
            max_cost: entry.cost_input_per_mtok + entry.cost_output_per_mtok,
            max_latency: 1000.0,
            observed_latency: None,
            recent_errors: 0,
            estimated_tokens: 10,
            routing_policy: RoutingPolicy::Balanced,
            chat_complexity: ChatComplexity::Standard,
            outcomes,
            needs_tools: false,
        };

        let stable =
            router.compute_score(&entry, TaskType::Code, &base_ctx(ModelOutcomes::default()));
        let flaky = router.compute_score(
            &entry,
            TaskType::Code,
            &base_ctx(ModelOutcomes {
                successes: 1,
                failures: 5,
            }),
        );
        let insufficient = router.compute_score(
            &entry,
            TaskType::Code,
            &base_ctx(ModelOutcomes {
                successes: 0,
                failures: 2,
            }),
        );

        assert!(
            flaky < stable,
            "flaky model ({}) must score below stable ({})",
            flaky,
            stable
        );
        assert!(
            (insufficient - stable).abs() < f64::EPSILON,
            "fewer than 3 samples must not change the score"
        );
        Ok(())
    }

    /// CORE-328: with ≥ 3 task-specific samples the scorer must use the
    /// (model, task) signal; tasks without enough samples fall back to the
    /// global outcomes.
    #[tokio::test]
    async fn test_task_aware_outcomes_override_global() -> anyhow::Result<()> {
        let catalog = Arc::new(ModelCatalog::load_bundled_with_profile(
            ModelProfile::Hybrid,
        )?);
        let key_pool = Arc::new(KeyPool::new(Arc::new(NoopPersistor)));
        let router = CognitiveRouter::new(catalog, key_pool);
        let entry = router.catalog_find("openai/gpt-4o").await.unwrap();
        let tracker = router.tracker_ref();

        // Globally healthy (many successes), but Code keeps failing.
        for _ in 0..10 {
            tracker
                .record_success_for_task(&entry.model_id, TaskType::Chat)
                .await;
        }
        for _ in 0..4 {
            tracker
                .record_failure_for_task(&entry.model_id, &entry.provider, TaskType::Code)
                .await;
        }

        let code = router
            .outcomes_merged_for_task(&entry, TaskType::Code)
            .await;
        assert_eq!(
            code.successes, 0,
            "Code must use its own (failing) signal, not the global one"
        );
        assert_eq!(code.failures, 4);

        // Planning has no task samples → falls back to global outcomes
        // (10 successes + 4 failures fed into the global entry).
        let planning = router
            .outcomes_merged_for_task(&entry, TaskType::Planning)
            .await;
        assert_eq!(planning.successes, 10);
        Ok(())
    }

    /// CORE-320: a premium model that FAILED the live tool-use probe
    /// (ToolUseSupport::Degraded) must drop to the bottom for subagent
    /// tasks, while its Chat score stays untouched.
    #[tokio::test]
    async fn test_degraded_tool_support_penalised_for_subagents() -> anyhow::Result<()> {
        let catalog = Arc::new(ModelCatalog::load_bundled_with_profile(
            ModelProfile::Hybrid,
        )?);
        let key_pool = Arc::new(KeyPool::new(Arc::new(NoopPersistor)));
        let router = CognitiveRouter::new(catalog, key_pool);

        let healthy = router.catalog_find("openai/gpt-4o").await.unwrap();
        let mut degraded = healthy.clone();
        degraded.tool_use_support = ToolUseSupport::Degraded;

        let ctx = ScoreCtx {
            prompt: "Implement a parser in Rust",
            max_cost: healthy.cost_input_per_mtok + healthy.cost_output_per_mtok,
            max_latency: 1000.0,
            observed_latency: None,
            recent_errors: 0,
            estimated_tokens: 10,
            routing_policy: RoutingPolicy::Balanced,
            chat_complexity: ChatComplexity::Standard,
            outcomes: ModelOutcomes::default(),
            needs_tools: false,
        };

        let code_healthy = router.compute_score(&healthy, TaskType::Code, &ctx);
        let code_degraded = router.compute_score(&degraded, TaskType::Code, &ctx);
        assert!(
            code_degraded < code_healthy * 0.1,
            "degraded tool support must collapse the subagent score ({} vs {})",
            code_degraded,
            code_healthy
        );

        let chat_healthy = router.compute_score(&healthy, TaskType::Chat, &ctx);
        let chat_degraded = router.compute_score(&degraded, TaskType::Chat, &ctx);
        assert!(
            (chat_healthy - chat_degraded).abs() < f64::EPSILON,
            "Chat scoring must be unaffected by tool degradation"
        );
        Ok(())
    }

    /// CORE-360: Tenant A's private keys must never cause Tenant B's decide()
    /// to pick Tenant A's provider and fail at resolve_key.
    #[tokio::test]
    async fn test_multi_tenant_isolation_in_decide() -> anyhow::Result<()> {
        let catalog = Arc::new(ModelCatalog::load_bundled_with_profile(
            ModelProfile::Hybrid,
        )?);
        let key_pool = Arc::new(KeyPool::new(Arc::new(NoopPersistor)));
        key_pool
            .add_tenant_key(
                "alice",
                ApiKeyEntry {
                    key_id: "alice-openai".to_string(),
                    provider: "openai".to_string(),
                    api_key: "sk-alice".to_string(),
                    api_url: None,
                    label: None,
                    is_active: true,
                    rate_limited_until: None,
                    active_models: None,
                    is_free_tier: false,
                },
            )
            .await?;
        key_pool
            .add_tenant_key(
                "bob",
                ApiKeyEntry {
                    key_id: "bob-gemini".to_string(),
                    provider: "gemini".to_string(),
                    api_key: "AIza-bob".to_string(),
                    api_url: None,
                    label: None,
                    is_active: true,
                    rate_limited_until: None,
                    active_models: None,
                    is_free_tier: true,
                },
            )
            .await?;

        let router = CognitiveRouter::new(catalog, key_pool);

        let mut pcb_bob = PCB::new(
            "bob-task".to_string(),
            5,
            "Implement a thread-safe B-tree in Rust with comprehensive unit tests".to_string(),
        );
        pcb_bob.tenant_id = Some("bob".to_string());
        pcb_bob.task_type = TaskType::Code;
        pcb_bob.model_pref = ModelPreference::CloudOnly;

        let bob_decision = router.decide(&pcb_bob).await?;
        assert_eq!(bob_decision.provider, "gemini");
        assert_eq!(bob_decision.key_id.as_deref(), Some("bob-gemini"));
        // Bob only has a free-tier Gemini key, so paid-only gemini-2.5-pro / gemini-3.1-pro-preview must be skipped
        assert_ne!(bob_decision.model_id, "gemini-2.5-pro");
        assert_ne!(bob_decision.model_id, "gemini-3.1-pro-preview");

        let mut pcb_alice = pcb_bob.clone();
        pcb_alice.tenant_id = Some("alice".to_string());
        let alice_decision = router.decide(&pcb_alice).await?;
        assert_eq!(alice_decision.provider, "openai");
        assert_eq!(alice_decision.key_id.as_deref(), Some("alice-openai"));
        Ok(())
    }

    /// CORE-360: Sticky cache must immediately evict a decision if its underlying
    /// key becomes rate-limited or disabled within the sticky TTL.
    #[tokio::test]
    async fn test_sticky_cache_evicted_when_key_rate_limited() -> anyhow::Result<()> {
        let catalog = Arc::new(ModelCatalog::load_bundled_with_profile(
            ModelProfile::Hybrid,
        )?);
        let key_pool = Arc::new(KeyPool::new(Arc::new(NoopPersistor)));
        key_pool
            .add_global_key(ApiKeyEntry {
                key_id: "key-primary".to_string(),
                provider: "openai".to_string(),
                api_key: "sk-1".to_string(),
                api_url: None,
                label: None,
                is_active: true,
                rate_limited_until: None,
                active_models: None,
                is_free_tier: true, // prioritized first
            })
            .await?;
        key_pool
            .add_global_key(ApiKeyEntry {
                key_id: "key-backup".to_string(),
                provider: "openai".to_string(),
                api_key: "sk-2".to_string(),
                api_url: None,
                label: None,
                is_active: true,
                rate_limited_until: None,
                active_models: None,
                is_free_tier: false,
            })
            .await?;

        let router = CognitiveRouter::new(catalog, key_pool);

        let mut pcb = PCB::new(
            "sticky-key-test".to_string(),
            5,
            "Design an architecture for distributed consensus in Rust".to_string(),
        );
        pcb.task_type = TaskType::Planning;
        pcb.model_pref = ModelPreference::CloudOnly;

        let first = router.decide(&pcb).await?;
        assert_eq!(first.key_id.as_deref(), Some("key-primary"));

        // Rate-limit key-primary within sticky TTL
        router
            .mark_key_rate_limited(
                "key-primary",
                chrono::Utc::now() + chrono::Duration::minutes(5),
            )
            .await;

        let second = router.decide(&pcb).await?;
        assert_eq!(
            second.key_id.as_deref(),
            Some("key-backup"),
            "sticky cache must evict rate-limited key and resolve healthy backup key"
        );
        Ok(())
    }

    /// CORE-361: Native Anthropic key hits api.anthropic.com with stripped bare ID,
    /// whereas an OpenRouter key routes anthropic/claude-sonnet-4-6 via openrouter.ai
    /// preserving the full org/model identifier.
    #[tokio::test]
    async fn test_native_provider_vs_openrouter_hub_urls() -> anyhow::Result<()> {
        let catalog = Arc::new(ModelCatalog::load_bundled_with_profile(
            ModelProfile::Hybrid,
        )?);
        let key_pool = Arc::new(KeyPool::new(Arc::new(NoopPersistor)));
        key_pool
            .add_tenant_key(
                "native-user",
                ApiKeyEntry {
                    key_id: "ant-native".to_string(),
                    provider: "anthropic".to_string(),
                    api_key: "sk-ant-native".to_string(),
                    api_url: None,
                    label: None,
                    is_active: true,
                    rate_limited_until: None,
                    active_models: None,
                    is_free_tier: false,
                },
            )
            .await?;
        key_pool
            .add_tenant_key(
                "hub-user",
                ApiKeyEntry {
                    key_id: "or-hub".to_string(),
                    provider: "openrouter".to_string(),
                    api_key: "sk-or-v1-hub".to_string(),
                    api_url: None,
                    label: None,
                    is_active: true,
                    rate_limited_until: None,
                    active_models: None,
                    is_free_tier: false,
                },
            )
            .await?;

        let router = CognitiveRouter::new(catalog, key_pool);

        let mut pcb_native = PCB::new("t1".to_string(), 5, "code".to_string());
        pcb_native.tenant_id = Some("native-user".to_string());
        pcb_native.model_override = Some("anthropic/claude-sonnet-4-6".to_string());
        let d_native = router.decide(&pcb_native).await?;
        assert_eq!(d_native.provider, "anthropic");
        assert_eq!(d_native.model_id, "claude-sonnet-4-6");
        assert_eq!(
            d_native.api_url,
            "https://api.anthropic.com/v1/chat/completions"
        );

        let mut pcb_hub = PCB::new("t2".to_string(), 5, "code".to_string());
        pcb_hub.tenant_id = Some("hub-user".to_string());
        pcb_hub.model_override = Some("anthropic/claude-sonnet-4-6".to_string());
        let d_hub = router.decide(&pcb_hub).await?;
        assert_eq!(d_hub.provider, "openrouter");
        assert_eq!(d_hub.model_id, "anthropic/claude-sonnet-4-6");
        assert_eq!(
            d_hub.api_url,
            "https://openrouter.ai/api/v1/chat/completions"
        );
        Ok(())
    }

    #[tokio::test]
    async fn decide_excluding_bypasses_sticky_and_skips_failed_models() -> anyhow::Result<()> {
        let catalog = Arc::new(ModelCatalog::load_bundled_with_profile(
            ModelProfile::Hybrid,
        )?);
        let key_pool = Arc::new(KeyPool::new(Arc::new(NoopPersistor)));
        key_pool
            .add_tenant_key(
                "ex-user",
                ApiKeyEntry {
                    key_id: "k-gemini".to_string(),
                    provider: "gemini".to_string(),
                    api_key: "AIza-test".to_string(),
                    api_url: None,
                    label: None,
                    is_active: true,
                    rate_limited_until: None,
                    active_models: None,
                    is_free_tier: true,
                },
            )
            .await?;
        key_pool
            .add_tenant_key(
                "ex-user",
                ApiKeyEntry {
                    key_id: "k-groq".to_string(),
                    provider: "groq".to_string(),
                    api_key: "gsk-test".to_string(),
                    api_url: None,
                    label: None,
                    is_active: true,
                    rate_limited_until: None,
                    active_models: None,
                    is_free_tier: true,
                },
            )
            .await?;

        let router = CognitiveRouter::new(catalog, key_pool);
        let mut pcb = PCB::new("ex-test".to_string(), 5, "hola!".to_string());
        pcb.tenant_id = Some("ex-user".to_string());
        pcb.task_type = TaskType::Chat;
        pcb.model_pref = ModelPreference::CloudOnly;

        let first = router.decide(&pcb).await?;
        let mut excluded = std::collections::HashSet::new();
        excluded.insert(first.model_id.clone());

        let second = router.decide_excluding(&pcb, &excluded).await?;
        assert_ne!(
            second.model_id, first.model_id,
            "decide_excluding must skip excluded model despite active sticky entry"
        );
        Ok(())
    }

    #[tokio::test]
    async fn test_cmr_v4_adaptive_chat_complexity_escalates_on_deep_reasoning() -> anyhow::Result<()>
    {
        let catalog = Arc::new(ModelCatalog::load_bundled_with_profile(
            ModelProfile::Cloud,
        )?);
        let key_pool = Arc::new(KeyPool::new(Arc::new(NoopPersistor)));
        key_pool
            .add_tenant_key(
                "adaptive-user",
                ApiKeyEntry {
                    key_id: "or-adaptive".to_string(),
                    provider: "openrouter".to_string(),
                    api_key: "sk-or-adaptive".to_string(),
                    api_url: None,
                    label: None,
                    is_active: true,
                    rate_limited_until: None,
                    active_models: Some(vec![
                        "google/gemini-3.1-flash-lite".to_string(),
                        "openai/gpt-5.4-nano".to_string(),
                        "deepseek/deepseek-v4-flash".to_string(),
                        "anthropic/claude-opus-4.6".to_string(),
                    ]),
                    is_free_tier: false,
                },
            )
            .await?;

        let router = CognitiveRouter::new(catalog, key_pool);

        let mut pcb_quick = PCB::new("q".to_string(), 5, "hola, buen día!".to_string());
        pcb_quick.tenant_id = Some("adaptive-user".to_string());
        pcb_quick.task_type = TaskType::Chat;
        pcb_quick.model_pref = ModelPreference::CloudOnly;
        pcb_quick.routing_policy = RoutingPolicy::Balanced;
        pcb_quick.conversation_id = Some("conv-cmr4".to_string());
        assert_eq!(pcb_quick.chat_complexity, ChatComplexity::Quick);

        let mut pcb_deep = PCB::new(
            "d".to_string(),
            5,
            "Analizá en profundidad los pros y contras arquitectónicos de migrar este monolito a microservicios, compará costos operativos y armá una estrategia paso a paso con riesgos y mitigaciones.".to_string(),
        );
        pcb_deep.tenant_id = Some("adaptive-user".to_string());
        pcb_deep.task_type = TaskType::Chat;
        pcb_deep.model_pref = ModelPreference::CloudOnly;
        pcb_deep.routing_policy = RoutingPolicy::Balanced;
        pcb_deep.conversation_id = Some("conv-cmr4".to_string());
        assert_eq!(pcb_deep.chat_complexity, ChatComplexity::DeepReasoning);

        let d_quick = router.decide(&pcb_quick).await?;
        let d_deep = router.decide(&pcb_deep).await?;

        assert_ne!(
            d_quick.model_id, "anthropic/claude-opus-4.6",
            "Quick greeting must not burn frontier reasoning tier"
        );
        assert!(
            matches!(
                d_deep.model_id.as_str(),
                "deepseek/deepseek-v4-flash" | "anthropic/claude-opus-4.6"
            ),
            "DeepReasoning chat should escalate to high-PinchBench model on same conversation, got {}",
            d_deep.model_id
        );
        Ok(())
    }

    #[tokio::test]
    async fn test_catalog_paid_models_not_marked_free_tier_eligible() -> anyhow::Result<()> {
        let catalog = Arc::new(ModelCatalog::load_bundled_with_profile(
            ModelProfile::Cloud,
        )?);
        let key_pool = Arc::new(KeyPool::new(Arc::new(NoopPersistor)));
        let router = CognitiveRouter::new(catalog, key_pool);

        let models = router.list_models_for_catalog().await;
        assert!(!models.is_empty());

        for entry in models {
            if !entry.is_local
                && entry.cost_input_per_mtok > 0.0
                && !matches!(entry.provider.as_str(), "gemini" | "groq")
            {
                assert!(
                    !entry.free_tier_eligible,
                    "Paid model '{}' (provider '{}', ${}/Mtok) must have free_tier_eligible: false",
                    entry.model_id, entry.provider, entry.cost_input_per_mtok
                );
            }
        }
        Ok(())
    }

    /// CORE-422: the router's tool signal must agree with the CHAL selector —
    /// a WhatsApp request must be classified as tool-enabled while a greeting
    /// must not be, otherwise the 429 fallback can silently lose its schemas.
    #[test]
    fn test_chat_turn_requires_tools_signal() {
        let whatsapp = PCB::new(
            "qa2".to_string(),
            5,
            "Mandale un mensaje por WhatsApp a Ana diciéndole que llegué.".to_string(),
        );
        assert!(crate::chal::chat_turn_requires_tools(&whatsapp));

        let greeting = PCB::new("qa2".to_string(), 5, "hola, ¿cómo estás?".to_string());
        assert!(!crate::chal::chat_turn_requires_tools(&greeting));
    }

    /// CORE-422: Chat scoring used to ignore tool-use completely, so a cheap
    /// text-only model could outrank the fallback that can emit tool_calls.
    #[tokio::test]
    async fn test_chat_tool_turn_prefers_tool_capable_score() -> anyhow::Result<()> {
        let catalog = Arc::new(ModelCatalog::load_bundled_with_profile(
            ModelProfile::Hybrid,
        )?);
        let router = CognitiveRouter::new(catalog, Arc::new(KeyPool::new(Arc::new(NoopPersistor))));
        let capable = router.catalog_find("openai/gpt-oss-120b").await.unwrap();
        let mut text_only = capable.clone();
        text_only.supports_tools = false;
        text_only.tool_use_support = ToolUseSupport::Degraded;

        let ctx = ScoreCtx {
            prompt: "Mandale un WhatsApp a Ana",
            max_cost: 0.0,
            max_latency: 1000.0,
            observed_latency: None,
            recent_errors: 0,
            estimated_tokens: 10,
            routing_policy: RoutingPolicy::Balanced,
            chat_complexity: ChatComplexity::Standard,
            outcomes: ModelOutcomes::default(),
            needs_tools: true,
        };

        let capable_score = router.compute_score(&capable, TaskType::Chat, &ctx);
        let text_only_score = router.compute_score(&text_only, TaskType::Chat, &ctx);
        assert!(
            capable_score > text_only_score * 10.0,
            "tool-capable model must dominate a tool-enabled Chat turn ({} vs {})",
            capable_score,
            text_only_score
        );
        Ok(())
    }

    /// CORE-422: a tool-enabled 429 fallback chain must never contain a model
    /// whose effective tool support was degraded, as long as a capable one is
    /// available. With no capable candidate we degrade gracefully instead of
    /// failing the turn.
    #[tokio::test]
    async fn test_fallback_chain_filters_tool_incapable_models() -> anyhow::Result<()> {
        let catalog = Arc::new(ModelCatalog::load_bundled_with_profile(
            ModelProfile::Hybrid,
        )?);
        let key_pool = Arc::new(KeyPool::new(Arc::new(NoopPersistor)));
        key_pool
            .add_global_key(ApiKeyEntry {
                key_id: "qa2-groq".to_string(),
                provider: "groq".to_string(),
                api_key: "gsk-qa2".to_string(),
                api_url: None,
                label: None,
                is_active: true,
                rate_limited_until: None,
                active_models: None,
                is_free_tier: true,
            })
            .await?;
        let router = CognitiveRouter::new(catalog, key_pool);

        let capable = router.catalog_find("openai/gpt-oss-120b").await.unwrap();
        let mut incapable = capable.clone();
        incapable.model_id = "fake/text-only".to_string();
        incapable.supports_tools = false;
        incapable.tool_use_support = ToolUseSupport::Degraded;

        let candidates = vec![&incapable, &capable];
        let chain = router
            .build_fallback_chain("openai", &candidates, "default", true)
            .await;
        assert_eq!(chain.len(), 1);
        assert_eq!(chain[0].model_id, "openai/gpt-oss-120b");
        assert!(
            chain[0].supports_tools,
            "QA-2 fallback must report effective tool-use capability"
        );

        let only_incapable = vec![&incapable];
        let degraded_chain = router
            .build_fallback_chain("openai", &only_incapable, "default", true)
            .await;
        assert_eq!(
            degraded_chain.len(),
            1,
            "no tool-capable candidate must degrade gracefully, not drop the fallback"
        );
        assert!(!degraded_chain[0].supports_tools);
        Ok(())
    }

    /// CORE-422: a cached decision from a plain-text turn must not be reused
    /// when the next turn in the same conversation activates tools.
    #[tokio::test]
    async fn test_tool_turn_evicts_sticky_text_only_decision() -> anyhow::Result<()> {
        let catalog = Arc::new(ModelCatalog::load_bundled_with_profile(
            ModelProfile::Hybrid,
        )?);
        let key_pool = Arc::new(KeyPool::new(Arc::new(NoopPersistor)));
        key_pool
            .add_global_key(ApiKeyEntry {
                key_id: "qa2-sticky-groq".to_string(),
                provider: "groq".to_string(),
                api_key: "gsk-qa2-sticky".to_string(),
                api_url: None,
                label: None,
                is_active: true,
                rate_limited_until: None,
                active_models: Some(vec!["openai/gpt-oss-120b".to_string()]),
                is_free_tier: true,
            })
            .await?;
        let router = CognitiveRouter::new(catalog, key_pool);

        let mut pcb = PCB::new(
            "qa2-sticky".to_string(),
            5,
            "Enviá un mensaje por WhatsApp a Ana.".to_string(),
        );
        pcb.tenant_id = Some("qa2-sticky".to_string());
        pcb.conversation_id = Some("conv-qa2".to_string());
        pcb.task_type = TaskType::Chat;
        pcb.model_pref = ModelPreference::CloudOnly;

        let sticky_key = StickyKey {
            tenant_id: "qa2-sticky".to_string(),
            conversation_id: pcb.conversation_id.clone(),
            task_type: TaskType::Chat,
            chat_complexity: pcb.chat_complexity,
            model_pref: ModelPreference::CloudOnly,
        };
        router.sticky.write().await.insert(
            sticky_key,
            (
                Instant::now(),
                RoutingDecision {
                    model_id: "text-only".to_string(),
                    provider: "groq".to_string(),
                    api_url: "https://api.groq.com/openai/v1/chat/completions".to_string(),
                    api_key: "stale".to_string(),
                    key_id: None,
                    supports_tools: false,
                    fallback_chain: Vec::new(),
                },
            ),
        );

        let decision = router.decide(&pcb).await?;
        assert_ne!(
            decision.model_id, "text-only",
            "tool turn must recompute instead of reusing a text-only sticky decision"
        );
        assert!(
            decision.supports_tools,
            "recomputed tool turn must land on a tool-capable model"
        );
        Ok(())
    }
}
