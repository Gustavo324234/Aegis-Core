pub mod benchmarks;
pub mod catalog;
pub mod discovery;
pub mod fair_share;
pub mod health;
pub mod key_pool;
pub mod module_runtime;
pub mod modules;
pub mod rate_tracker;
mod scoring;
pub mod siren;
mod stats;
pub mod syncer;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_scoring;
mod url_norm;

pub use siren::{SirenEngine, SirenRouter};

use crate::chal::SystemError;
use crate::pcb::ModelPreference;
use crate::pcb::{ChatComplexity, TaskType, PCB};
pub use catalog::{ModelCapabilities, ModelCatalog, ModelEntry, ToolUseSupport};
pub use key_pool::KeyPool;
pub use rate_tracker::{ModelOutcomes, ModelUsageTracker};
use scoring::{compute_model_score, task_weighted_cost, ScoreCtx};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::RwLock;
use tracing::{info, warn};

pub use stats::{
    KeyInspectorEntry, ModelOutcomeStat, RouterInspectorSnapshot, RouterStats, StickyDecisionStat,
};
pub(crate) use url_norm::normalize_chat_api_url;
use url_norm::provider_default_chat_url;
pub use url_norm::{bare_model_id, normalize_provider_id};

/// Router v3 Phase 3 (CORE-516): 4-minute Prompt-Cache continuity window
/// (inspired by NotDiamond). Healthy threads stay on the same `(key_id, model_id)`
/// to keep hot KV/prompt caches; failures, rate-limits, open circuits, or tool
/// capability mismatches still evict immediately.
const STICKY_DECISION_TTL: Duration = Duration::from_secs(240);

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
pub(in crate::router) struct StickyKey {
    pub(in crate::router) tenant_id: String,
    /// CORE-327: a WS chat connection id. Two parallel chats from the same
    /// tenant used to share one sticky slot and overwrite each other's
    /// model decision; keying by conversation isolates them.
    pub(in crate::router) conversation_id: Option<String>,
    pub(in crate::router) task_type: TaskType,
    pub(in crate::router) chat_complexity: ChatComplexity,
    pub(in crate::router) model_pref: ModelPreference,
}

pub struct CognitiveRouter {
    pub(in crate::router) catalog: Arc<ModelCatalog>,
    pub(in crate::router) key_pool: Arc<KeyPool>,
    pub(in crate::router) tracker: Arc<ModelUsageTracker>,
    /// Router v3 Phase 1: per-account (`key_id`) health, tier, TPM & in-flight state.
    pub health: Arc<health::KeyHealthMatrix>,
    /// Fair-share rate budget for non-master tenants using shared global keys.
    pub fair_share: Arc<fair_share::FairShareTracker>,
    /// CORE-FIX (B4): cache of the last routing decision per conversation
    /// intent. Keeps consecutive turns on the same model so the persona/style
    /// stays consistent. Invalidated on failure (see `invalidate_sticky`).
    pub(in crate::router) sticky: Arc<RwLock<HashMap<StickyKey, (Instant, RoutingDecision)>>>,
    pub modules: Arc<RwLock<HashMap<String, modules::ModuleManifest>>>,
}

impl CognitiveRouter {
    pub fn new(catalog: Arc<ModelCatalog>, key_pool: Arc<KeyPool>) -> Self {
        Self {
            catalog,
            key_pool,
            tracker: Arc::new(ModelUsageTracker::new()),
            health: Arc::new(health::KeyHealthMatrix::new()),
            fair_share: Arc::new(fair_share::FairShareTracker::from_env()),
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

    /// Enforces fair-share sliding-window quotas when a non-master tenant is routed
    /// onto a shared server-wide API key (BYOK tenant keys and masters are exempt).
    async fn enforce_fair_share(
        &self,
        pcb: &PCB,
        tenant_id: &str,
        key_id: &str,
    ) -> Result<(), SystemError> {
        if pcb.is_master {
            return Ok(());
        }
        let is_own_key = self
            .key_pool
            .list_tenant_keys(tenant_id)
            .await
            .iter()
            .any(|k| k.key_id == key_id);
        self.fair_share
            .check_and_record(tenant_id, pcb.is_master, is_own_key)
            .await
            .map_err(|e| SystemError::DecisionError(e.to_string()))
    }

    pub async fn decide(&self, pcb: &PCB) -> Result<RoutingDecision, SystemError> {
        self.decide_inner(pcb, None, None).await
    }

    /// Selects the best available model while skipping any model IDs already tried
    /// and failing during the current execution turn. Bypasses sticky caching so
    /// failover immediately rotates to another healthy model or provider.
    pub async fn decide_excluding(
        &self,
        pcb: &PCB,
        excluded_models: &std::collections::HashSet<String>,
    ) -> Result<RoutingDecision, SystemError> {
        self.decide_inner(pcb, Some(excluded_models), None).await
    }

    /// Router v3 Phase 2 (CORE-513): selects the best available model while
    /// excluding both failing models and providers experiencing infra outages
    /// (`5xx` / `TTFT timeout`), so failover jumps directly to a healthy provider.
    pub async fn decide_excluding_providers(
        &self,
        pcb: &PCB,
        excluded_models: &std::collections::HashSet<String>,
        excluded_providers: &std::collections::HashSet<String>,
    ) -> Result<RoutingDecision, SystemError> {
        self.decide_inner(pcb, Some(excluded_models), Some(excluded_providers))
            .await
    }

    async fn decide_inner(
        &self,
        pcb: &PCB,
        excluded_models: Option<&std::collections::HashSet<String>>,
        excluded_providers: Option<&std::collections::HashSet<String>>,
    ) -> Result<RoutingDecision, SystemError> {
        let task_type = pcb.task_type;
        let model_pref = pcb.model_pref;
        let tenant_id = pcb.tenant_id.as_deref().unwrap_or("default");
        let has_exclusions = excluded_models.is_some_and(|s| !s.is_empty())
            || excluded_providers.is_some_and(|s| !s.is_empty());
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
            // CORE-498: an override to a text-only model must not win a
            // tool-dependent turn; fall through to automatic selection.
            let override_incapable = needs_tools
                && self
                    .catalog
                    .find(model_id)
                    .await
                    .is_some_and(|e| !e.effective_supports_tools());
            if !override_excluded && override_incapable {
                warn!(
                    model_id = %model_id,
                    "model_override lacks tool-use capability for a tool-dependent turn — falling through to automatic CMR selection"
                );
            } else if !override_excluded {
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
                        self.enforce_fair_share(pcb, tenant_id, &key.key_id).await?;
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

        // CORE-498: a tool-dependent turn may only route to effective
        // tool-capable models. If none exists, fail with an explicit,
        // actionable error instead of letting a text-only model deny tools.
        let filtered = if needs_tools {
            let tool_capable: Vec<ModelEntry> = filtered
                .into_iter()
                .filter(|e| e.effective_supports_tools())
                .collect();
            if tool_capable.is_empty() {
                return Err(SystemError::ModelNotFound(
                    "Este pedido requiere herramientas (tool-use), pero no hay modelos con \
                     soporte de herramientas disponibles para tu cuenta. Activá una API key de \
                     un proveedor con tool-use (OpenAI, Anthropic, Gemini, Groq u OpenRouter) \
                     o elegí un modelo que soporte herramientas."
                        .to_string(),
                ));
            }
            tool_capable
        } else {
            filtered
        };

        if filtered.is_empty() {
            return Err(SystemError::ModelNotFound(format!(
                "No models available for task_type={:?} with model_pref={:?}",
                task_type, effective_pref
            )));
        }

        // Step 3: Take a single point-in-time health snapshot (Router v3 Phase 1)
        // so account-level cooldowns and in-flight load checks avoid lock churn.
        let health_snap = self.health.snapshot().await;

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
            if let Some(ex_prov) = excluded_providers {
                if ex_prov.contains(&entry.provider) {
                    continue;
                }
            }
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
            // CORE-498: if exclusions (e.g. a 429 on the capable primary),
            // cooldowns or missing keys leave no tool-capable candidate, fail
            // explicitly instead of reporting a false capability denial.
            if needs_tools {
                return Err(SystemError::ModelNotFound(
                    "Este pedido requiere herramientas (tool-use), pero no hay modelos con \
                     soporte de herramientas disponibles ahora para tu cuenta. Activá una API \
                     key de un proveedor con tool-use (OpenAI, Anthropic, Gemini, Groq u \
                     OpenRouter), esperá a que se libere el límite o reintentá en unos segundos."
                        .to_string(),
                ));
            }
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

        // CORE-490: explicit hybrid local/cloud policy. Keep all candidates so
        // fallbacks remain available, but bias scoring toward the chosen class.
        let local_candidates: Vec<&ModelEntry> = available.iter().filter(|e| e.is_local).collect();
        let cloud_candidates: Vec<&ModelEntry> = available.iter().filter(|e| !e.is_local).collect();
        let mut has_healthy_local = false;
        for e in &local_candidates {
            if (!needs_tools || e.effective_supports_tools())
                && !self.tracker.is_provider_circuit_open(&e.provider).await
                && !self.model_circuit_open_merged(e).await
            {
                has_healthy_local = true;
                break;
            }
        }
        let tools_ok_local = !needs_tools
            || local_candidates
                .iter()
                .any(|e| e.effective_supports_tools());
        let complex = matches!(pcb.chat_complexity, ChatComplexity::DeepReasoning);
        let prefer_local = effective_pref == ModelPreference::HybridSmart
            && !local_candidates.is_empty()
            && tools_ok_local
            && (cloud_candidates.is_empty() || (!complex && has_healthy_local));
        let hybrid_reason = if effective_pref != ModelPreference::HybridSmart {
            "not_hybrid"
        } else if prefer_local {
            "local_healthy"
        } else if local_candidates.is_empty() {
            "no_local_candidates"
        } else if needs_tools && !tools_ok_local {
            "local_no_tools"
        } else if !has_healthy_local {
            "local_unhealthy"
        } else if complex {
            "complexity_cloud"
        } else {
            "cloud_preferred"
        };
        if effective_pref == ModelPreference::HybridSmart {
            info!(
                prefer_local = %prefer_local,
                reason = %hybrid_reason,
                local_candidates = %local_candidates.len(),
                cloud_candidates = %cloud_candidates.len(),
                "CMR: hybrid policy decision"
            );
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
            // Router v3 Phase 1: mild Peak EWMA penalty when a provider key already
            // has active in-flight requests so parallel subagents spread load.
            if let Some(ref kid_entry) = self.resolve_key(&entry, tenant_id).await {
                if let Some(ex_prov) = excluded_providers {
                    let effective_provider = if entry.is_local {
                        entry.provider.as_str()
                    } else {
                        kid_entry.provider.as_str()
                    };
                    if ex_prov.contains(effective_provider) {
                        continue;
                    }
                }
                if !health_snap.is_key_model_healthy(&kid_entry.key_id, &entry.model_id) {
                    adjusted *= 0.25;
                }
                let in_flight = health_snap.in_flight(&kid_entry.key_id);
                if in_flight > 0 {
                    adjusted *= 1.0 / (1.0 + 0.35 * in_flight as f64);
                }
            }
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
            // CORE-490: hybrid policy bias.
            if effective_pref == ModelPreference::HybridSmart
                && ((prefer_local && entry.is_local) || (!prefer_local && !entry.is_local))
            {
                adjusted *= 10.0;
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

        // CORE-498: needs_tools already filtered the candidate set to effective
        // tool-capable models; keep tool-capable first as a stable safeguard.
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
            tool_use_support = ?primary.tool_use_support,
            capabilities = ?primary.capabilities(),
            candidates_considered = scored.len(),
            top3 = ?top_breakdown,
            fallback_chain = ?fallback_ids,
            fallback_supports_tools = ?fallback_tools,
            selection_reason = %hybrid_reason,
            "CognitiveRouter: routing decision"
        );

        self.enforce_fair_share(pcb, tenant_id, &primary_key.key_id)
            .await?;
        if has_exclusions {
            self.tracker.record_failover_rotation();
        }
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
        // CORE-498: on tool-dependent turns the fallback chain must never
        // contain a model without effective tool-use support.
        if requires_tools {
            let before = ordered.len();
            ordered.retain(|e| e.effective_supports_tools());
            if ordered.len() != before {
                info!(
                    primary_provider = %primary_provider,
                    skipped = before - ordered.len(),
                    "CORE-498: skipped tool-incapable fallback candidates"
                );
            }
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

    /// Router v3 Phase 1: shared handle to the per-account `KeyHealthMatrix`.
    pub fn health_arc(&self) -> Arc<health::KeyHealthMatrix> {
        Arc::clone(&self.health)
    }

    /// Router v3 Phase 1: classifies a failure and isolates account-scoped errors
    /// (`429`, `402`, `401`, `limit: 0`) to `key_id` without tripping the provider-wide
    /// circuit breaker for healthy sibling accounts.
    pub async fn record_classified_failure(
        &self,
        key_id: Option<&str>,
        model_id: &str,
        provider: &str,
        task: TaskType,
        err_msg: &str,
    ) {
        let class = health::FailureClass::classify(err_msg);
        self.tracker.record_classified_failure_metric(matches!(
            class,
            health::FailureClass::AccountRateLimit429 { .. }
        ));
        let trip_provider = self
            .health
            .record_failure(key_id, provider, model_id, class)
            .await;
        if trip_provider {
            self.tracker
                .record_failure_for_task(model_id, provider, task)
                .await;
        } else {
            self.tracker
                .record_model_failure_for_task(model_id, task)
                .await;
        }
    }

    fn compute_score(&self, entry: &ModelEntry, task_type: TaskType, ctx: &ScoreCtx<'_>) -> f64 {
        compute_model_score(entry, task_type, ctx)
    }

    /// Busca una entrada en el catálogo por model_id (CORE-237).
    pub async fn catalog_find(&self, model_id: &str) -> Option<ModelEntry> {
        self.catalog.find(model_id).await
    }

    /// Returns a snapshot of all models currently registered in the catalog.
    pub async fn catalog_entries(&self) -> Vec<ModelEntry> {
        self.catalog.all_entries().await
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
