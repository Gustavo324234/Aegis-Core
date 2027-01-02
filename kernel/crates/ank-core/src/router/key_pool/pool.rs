use super::types::*;
use crate::scheduler::persistence::StatePersistor;
use anyhow::Context;
use chrono::{DateTime, Utc};
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use tokio::sync::RwLock;

pub struct KeyPool {
    global_keys: Arc<RwLock<Vec<ApiKeyEntry>>>,
    tenant_keys: Arc<RwLock<HashMap<String, Vec<ApiKeyEntry>>>>,
    persistence: Arc<dyn StatePersistor>,
    // Round-robin index per provider (provider_string -> AtomicUsize)
    rr_index: Arc<RwLock<HashMap<String, Arc<AtomicUsize>>>>,
}

impl KeyPool {
    pub fn new(persistence: Arc<dyn StatePersistor>) -> Self {
        Self {
            global_keys: Arc::new(RwLock::new(Vec::new())),
            tenant_keys: Arc::new(RwLock::new(HashMap::new())),
            persistence,
            rr_index: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    /// Load persisted keys from the DB on startup.
    /// Keys are stored as synthetic PCBs with special PIDs — we reuse StatePersistor.
    pub async fn load(&self) -> anyhow::Result<()> {
        let all_pcbs = self.persistence.load_all_pcbs().await?;
        let mut duplicates_to_delete: Vec<String> = Vec::new();
        {
            let mut global = self.global_keys.write().await;
            let mut tenants = self.tenant_keys.write().await;
            let mut seen_global: std::collections::HashSet<(String, String)> =
                std::collections::HashSet::new();
            let mut seen_tenants: HashMap<String, std::collections::HashSet<(String, String)>> =
                HashMap::new();

            for pcb in all_pcbs {
                // We encode KeyPool entries as PCBs where:
                // - pid = "keypool:global:{key_id}" or "keypool:tenant:{tid}:{key_id}"
                // - l1_instruction = JSON of ApiKeyEntry
                if let Some(_rest) = pcb.pid.strip_prefix("keypool:global:") {
                    match serde_json::from_str::<ApiKeyEntry>(&pcb.memory_pointers.l1_instruction) {
                        Ok(entry) => {
                            let entry = sanitize_entry(entry);
                            let is_dup = !entry.api_key.trim().is_empty()
                                && !seen_global
                                    .insert((entry.provider.clone(), entry.api_key.clone()));
                            if is_dup {
                                duplicates_to_delete.push(pcb.pid.clone());
                            } else {
                                global.push(entry);
                            }
                        }
                        Err(e) => {
                            tracing::error!(
                                error = %e,
                                pid = %pcb.pid,
                                "CORE-213: Failed to deserialize global ApiKeyEntry from persisted PCB"
                            );
                        }
                    }
                } else if let Some(rest) = pcb.pid.strip_prefix("keypool:tenant:") {
                    let parts: Vec<&str> = rest.splitn(2, ':').collect();
                    if parts.len() == 2 {
                        let tid = parts[0].to_string();
                        match serde_json::from_str::<ApiKeyEntry>(
                            &pcb.memory_pointers.l1_instruction,
                        ) {
                            Ok(entry) => {
                                let entry = sanitize_entry(entry);
                                let seen = seen_tenants.entry(tid.clone()).or_default();
                                let is_dup = !entry.api_key.trim().is_empty()
                                    && !seen
                                        .insert((entry.provider.clone(), entry.api_key.clone()));
                                if is_dup {
                                    duplicates_to_delete.push(pcb.pid.clone());
                                } else {
                                    tenants.entry(tid).or_default().push(entry);
                                }
                            }
                            Err(e) => {
                                tracing::error!(
                                    error = %e,
                                    pid = %pcb.pid,
                                    tenant_id = %tid,
                                    "CORE-213: Failed to deserialize tenant ApiKeyEntry from persisted PCB"
                                );
                            }
                        }
                    } else {
                        tracing::error!(
                            pid = %pcb.pid,
                            "CORE-213: Persisted tenant key PCB has invalid pid format (expected 'keypool:tenant:{{tid}}:{{key_id}}')"
                        );
                    }
                }
            }
        }
        if !duplicates_to_delete.is_empty() {
            tracing::info!(
                count = duplicates_to_delete.len(),
                "Pruning duplicate persisted keypool entries during startup"
            );
            for pid in duplicates_to_delete {
                let _ = self.persistence.delete_pcb(&pid).await;
            }
        }
        Ok(())
    }

    /// Get an available key for a provider and model.
    /// Priority order:
    ///   1. Tenant free-tier keys  (gratuitas primero — se agotan antes de usar pagas)
    ///   2. Global free-tier keys
    ///   3. Tenant paid keys
    ///   4. Global paid keys
    pub async fn get_available_key(
        &self,
        provider: &str,
        model_id: &str,
        tenant_id: &str,
    ) -> Option<ApiKeyEntry> {
        let model_matches = |k: &&ApiKeyEntry| -> bool {
            k.provider == provider
                && k.is_available()
                && k.active_models
                    .as_ref()
                    .map(|m| m.iter().any(|s| model_id_matches(model_id, s)))
                    .unwrap_or(true)
        };

        let tenant_keys = self.tenant_keys.read().await;
        let global_keys = self.global_keys.read().await;

        let tenant = tenant_keys
            .get(tenant_id)
            .map(|v| v.as_slice())
            .unwrap_or(&[]);

        // Collect candidates in priority order: tenant-free, global-free, tenant-paid, global-paid
        let buckets: [Vec<&ApiKeyEntry>; 4] = [
            tenant
                .iter()
                .filter(|k| k.is_free_tier && model_matches(k))
                .collect(),
            global_keys
                .iter()
                .filter(|k| k.is_free_tier && model_matches(k))
                .collect(),
            tenant
                .iter()
                .filter(|k| !k.is_free_tier && model_matches(k))
                .collect(),
            global_keys
                .iter()
                .filter(|k| !k.is_free_tier && model_matches(k))
                .collect(),
        ];

        for bucket in &buckets {
            if !bucket.is_empty() {
                let idx = self.next_rr_index(provider).await;
                return Some(bucket[idx % bucket.len()].clone());
            }
        }

        // CORE-361: Universal OpenRouter hub fallback when no native key exists
        // for an OpenRouter-compatible `org/model` catalog entry.
        if provider != "openrouter" && can_route_via_openrouter(provider, model_id) {
            let or_matches = |k: &&ApiKeyEntry| -> bool {
                k.provider == "openrouter"
                    && k.is_available()
                    && k.active_models
                        .as_ref()
                        .map(|m| m.iter().any(|s| s == model_id))
                        .unwrap_or(true)
            };
            let or_buckets: [Vec<&ApiKeyEntry>; 4] = [
                tenant
                    .iter()
                    .filter(|k| k.is_free_tier && or_matches(k))
                    .collect(),
                global_keys
                    .iter()
                    .filter(|k| k.is_free_tier && or_matches(k))
                    .collect(),
                tenant
                    .iter()
                    .filter(|k| !k.is_free_tier && or_matches(k))
                    .collect(),
                global_keys
                    .iter()
                    .filter(|k| !k.is_free_tier && or_matches(k))
                    .collect(),
            ];
            for bucket in &or_buckets {
                if !bucket.is_empty() {
                    let idx = self.next_rr_index("openrouter").await;
                    return Some(bucket[idx % bucket.len()].clone());
                }
            }
        }

        None
    }

    /// CORE-412: Returns the first available plaintext API key for `provider` (ignoring `active_models`),
    /// prioritizing tenant keys before global keys and free-tier keys first.
    /// Useful for shared platform capabilities like Groq Whisper STT (`whisper-large-v3-turbo`).
    pub async fn get_any_key_for_provider(
        &self,
        provider: &str,
        tenant_id: &str,
    ) -> Option<String> {
        let target = crate::router::normalize_provider_id(provider);
        let tenant_keys = self.tenant_keys.read().await;
        let global_keys = self.global_keys.read().await;

        let matches = |k: &&ApiKeyEntry| -> bool {
            crate::router::normalize_provider_id(&k.provider) == target
                && k.is_available()
                && !k.api_key.trim().is_empty()
        };

        let tenant = tenant_keys
            .get(tenant_id)
            .map(|v| v.as_slice())
            .unwrap_or(&[]);

        tenant
            .iter()
            .filter(|k| k.is_free_tier && matches(k))
            .chain(global_keys.iter().filter(|k| k.is_free_tier && matches(k)))
            .chain(tenant.iter().filter(|k| !k.is_free_tier && matches(k)))
            .chain(global_keys.iter().filter(|k| !k.is_free_tier && matches(k)))
            .next()
            .map(|k| k.api_key.clone())
    }

    /// Returns all distinct available API keys for a provider in priority order
    /// (tenant free, global free, tenant paid, global paid) for rotation/fallback
    /// on endpoints like Groq Whisper STT.
    pub async fn get_all_keys_for_provider(&self, provider: &str, tenant_id: &str) -> Vec<String> {
        let target = crate::router::normalize_provider_id(provider);
        let tenant_keys = self.tenant_keys.read().await;
        let global_keys = self.global_keys.read().await;

        let matches = |k: &&ApiKeyEntry| -> bool {
            crate::router::normalize_provider_id(&k.provider) == target
                && k.is_available()
                && !k.api_key.trim().is_empty()
        };

        let tenant = tenant_keys
            .get(tenant_id)
            .map(|v| v.as_slice())
            .unwrap_or(&[]);

        let mut seen = std::collections::HashSet::new();
        let mut out = Vec::new();
        for key in tenant
            .iter()
            .filter(|k| k.is_free_tier && matches(k))
            .chain(global_keys.iter().filter(|k| k.is_free_tier && matches(k)))
            .chain(tenant.iter().filter(|k| !k.is_free_tier && matches(k)))
            .chain(global_keys.iter().filter(|k| !k.is_free_tier && matches(k)))
        {
            if seen.insert(key.api_key.clone()) {
                out.push(key.api_key.clone());
            }
        }
        out
    }

    async fn next_rr_index(&self, provider: &str) -> usize {
        let mut map = self.rr_index.write().await;
        let counter = map
            .entry(provider.to_string())
            .or_insert_with(|| Arc::new(AtomicUsize::new(0)));
        counter.fetch_add(1, Ordering::Relaxed)
    }

    /// CORE-FIX: like `get_available_key` but skips any key whose `key_id` is
    /// in `exclude_ids`. Used by the chal layer to rotate through alternate
    /// keys when the previous one returned an empty stream — empty responses
    /// don't (and shouldn't) mark the key globally rate-limited, so we need
    /// a way to ask for "any *other* available key" within a single request
    /// without polluting the global state.
    pub async fn get_available_key_excluding(
        &self,
        provider: &str,
        model_id: &str,
        tenant_id: &str,
        exclude_ids: &std::collections::HashSet<String>,
    ) -> Option<ApiKeyEntry> {
        let model_matches = |k: &&ApiKeyEntry| -> bool {
            k.provider == provider
                && k.is_available()
                && !exclude_ids.contains(&k.key_id)
                && k.active_models
                    .as_ref()
                    .map(|m| m.iter().any(|s| model_id_matches(model_id, s)))
                    .unwrap_or(true)
        };

        let tenant_keys = self.tenant_keys.read().await;
        let global_keys = self.global_keys.read().await;

        let tenant = tenant_keys
            .get(tenant_id)
            .map(|v| v.as_slice())
            .unwrap_or(&[]);

        // Priority order: tenant-free, global-free, tenant-paid, global-paid
        let buckets: [Vec<&ApiKeyEntry>; 4] = [
            tenant
                .iter()
                .filter(|k| k.is_free_tier && model_matches(k))
                .collect(),
            global_keys
                .iter()
                .filter(|k| k.is_free_tier && model_matches(k))
                .collect(),
            tenant
                .iter()
                .filter(|k| !k.is_free_tier && model_matches(k))
                .collect(),
            global_keys
                .iter()
                .filter(|k| !k.is_free_tier && model_matches(k))
                .collect(),
        ];

        for bucket in &buckets {
            if !bucket.is_empty() {
                let idx = self.next_rr_index(provider).await;
                return Some(bucket[idx % bucket.len()].clone());
            }
        }
        None
    }

    pub async fn mark_rate_limited(&self, key_id: &str, until: DateTime<Utc>) {
        {
            let mut global = self.global_keys.write().await;
            for k in global.iter_mut() {
                if k.key_id == key_id {
                    k.rate_limited_until = Some(until);
                    return;
                }
            }
        }
        let mut tenants = self.tenant_keys.write().await;
        for keys in tenants.values_mut() {
            for k in keys.iter_mut() {
                if k.key_id == key_id {
                    k.rate_limited_until = Some(until);
                    return;
                }
            }
        }
    }

    pub async fn add_global_key(&self, entry: ApiKeyEntry) -> anyhow::Result<()> {
        let mut entry = sanitize_entry(entry);
        let pcb = {
            let mut global = self.global_keys.write().await;
            // Replace if exists (by key_id or identical provider+api_key to de-duplicate),
            // reusing the existing key_id so repeated env seeding overwrites one PCB row.
            if let Some(existing) = global.iter_mut().find(|k| {
                k.key_id == entry.key_id
                    || (k.provider == entry.provider && k.api_key == entry.api_key)
            }) {
                let stable_id = existing.key_id.clone();
                entry.key_id = stable_id;
                *existing = entry.clone();
            } else {
                global.push(entry.clone());
            }
            let json = serde_json::to_string(&entry).context("Failed to serialize ApiKeyEntry")?;
            self.make_pcb(&format!("keypool:global:{}", entry.key_id), &json)
        };
        self.persistence.save_pcb(&pcb).await?;
        Ok(())
    }

    pub async fn add_tenant_key(&self, tenant_id: &str, entry: ApiKeyEntry) -> anyhow::Result<()> {
        let mut entry = sanitize_entry(entry);
        let pcb = {
            let mut tenants = self.tenant_keys.write().await;
            let keys = tenants.entry(tenant_id.to_string()).or_default();
            // Deduplicate by key_id or identical (provider, api_key), reusing the
            // existing key_id so SQLite persists a single PCB row instead of duplicating.
            if let Some(existing) = keys.iter_mut().find(|k| {
                k.key_id == entry.key_id
                    || (k.provider == entry.provider && k.api_key == entry.api_key)
            }) {
                entry.key_id = existing.key_id.clone();
                *existing = entry.clone();
            } else {
                keys.push(entry.clone());
            }
            let json = serde_json::to_string(&entry).context("Failed to serialize ApiKeyEntry")?;
            self.make_pcb(
                &format!("keypool:tenant:{}:{}", tenant_id, entry.key_id),
                &json,
            )
        };
        self.persistence.save_pcb(&pcb).await?;
        Ok(())
    }

    /// Update active_models for an existing key (both in memory and persistent storage)
    pub async fn update_key_active_models(&self, key_id: &str, models: Vec<String>) {
        let mut entry_to_save: Option<(String, ApiKeyEntry)> = None;
        {
            let mut global = self.global_keys.write().await;
            if let Some(k) = global.iter_mut().find(|k| k.key_id == key_id) {
                k.active_models = Some(models.clone());
                entry_to_save = Some((format!("keypool:global:{}", key_id), k.clone()));
            }
        }
        {
            let mut tenants = self.tenant_keys.write().await;
            for (tenant_id, keys) in tenants.iter_mut() {
                if let Some(k) = keys.iter_mut().find(|k| k.key_id == key_id) {
                    k.active_models = Some(models.clone());
                    entry_to_save = Some((
                        format!("keypool:tenant:{}:{}", tenant_id, key_id),
                        k.clone(),
                    ));
                    break;
                }
            }
        }
        if let Some((pcb_id, entry)) = entry_to_save {
            if let Ok(json) = serde_json::to_string(&entry) {
                let pcb = self.make_pcb(&pcb_id, &json);
                let _ = self.persistence.save_pcb(&pcb).await;
            }
        }
    }

    pub async fn list_global_keys(&self) -> Vec<ApiKeyEntry> {
        let global = self.global_keys.read().await;
        global.iter().map(|k| k.redacted()).collect()
    }

    /// Like `list_global_keys` but WITHOUT redacting `api_key`. Crate-internal
    /// only — used by the CatalogSyncer to run live discovery probes that need
    /// real credentials. MUST NOT be exposed through the HTTP layer.
    pub(crate) async fn list_global_keys_unredacted(&self) -> Vec<ApiKeyEntry> {
        self.global_keys.read().await.clone()
    }

    pub async fn list_tenant_keys(&self, tenant_id: &str) -> Vec<ApiKeyEntry> {
        let tenants = self.tenant_keys.read().await;
        tenants
            .get(tenant_id)
            .map(|keys| keys.iter().map(|k| k.redacted()).collect())
            .unwrap_or_default()
    }

    pub async fn delete_key(&self, key_id: &str, tenant_id: Option<&str>) -> anyhow::Result<()> {
        match tenant_id {
            None => {
                // Delete from global
                let mut global = self.global_keys.write().await;
                global.retain(|k| k.key_id != key_id);
                self.persistence
                    .delete_pcb(&format!("keypool:global:{}", key_id))
                    .await?;
            }
            Some(tid) => {
                let mut tenants = self.tenant_keys.write().await;
                if let Some(keys) = tenants.get_mut(tid) {
                    keys.retain(|k| k.key_id != key_id);
                }
                self.persistence
                    .delete_pcb(&format!("keypool:tenant:{}:{}", tid, key_id))
                    .await?;
            }
        }
        Ok(())
    }

    /// CORE-371: Remove all API keys belonging to `tenant_id` from both memory
    /// and persistent storage (`router_keys.db`), leaving global keys and other
    /// tenants untouched.
    pub async fn purge_tenant_keys(&self, tenant_id: &str) -> anyhow::Result<usize> {
        let removed_entries = {
            let mut tenants = self.tenant_keys.write().await;
            tenants.remove(tenant_id).unwrap_or_default()
        };
        let count = removed_entries.len();
        for entry in removed_entries {
            self.persistence
                .delete_pcb(&format!("keypool:tenant:{}:{}", tenant_id, entry.key_id))
                .await?;
        }
        Ok(count)
    }

    /// Returns true if at least one non-free-tier (paid) key is available for this provider+model.
    /// When a paid key exists, free-tier rate limits can be safely ignored.
    pub async fn has_paid_key(&self, provider: &str, model_id: &str) -> bool {
        let model_ok = |k: &ApiKeyEntry| -> bool {
            k.provider == provider
                && !k.is_free_tier
                && k.is_available()
                && k.active_models
                    .as_ref()
                    .map(|m| m.iter().any(|s| model_id_matches(model_id, s)))
                    .unwrap_or(true)
        };

        let global = self.global_keys.read().await;
        if global.iter().any(&model_ok) {
            return true;
        }
        drop(global);
        let tenants = self.tenant_keys.read().await;
        tenants.values().any(|keys| keys.iter().any(&model_ok))
    }

    /// CORE-360: Tenant-scoped check for at least one non-free-tier (paid) key
    /// usable by `tenant_id` (own keys + global pool, plus OpenRouter hub fallback).
    pub async fn has_paid_key_for_tenant(
        &self,
        provider: &str,
        model_id: &str,
        tenant_id: &str,
    ) -> bool {
        let model_ok = |k: &ApiKeyEntry| -> bool {
            k.provider == provider
                && !k.is_free_tier
                && k.is_available()
                && k.active_models
                    .as_ref()
                    .map(|m| m.iter().any(|s| model_id_matches(model_id, s)))
                    .unwrap_or(true)
        };

        let global = self.global_keys.read().await;
        if global.iter().any(&model_ok) {
            return true;
        }
        let tenants = self.tenant_keys.read().await;
        if tenants
            .get(tenant_id)
            .map(|keys| keys.iter().any(&model_ok))
            .unwrap_or(false)
        {
            return true;
        }

        if provider != "openrouter" && can_route_via_openrouter(provider, model_id) {
            let or_ok = |k: &ApiKeyEntry| -> bool {
                k.provider == "openrouter"
                    && !k.is_free_tier
                    && k.is_available()
                    && k.active_models
                        .as_ref()
                        .map(|m| m.iter().any(|s| s == model_id))
                        .unwrap_or(true)
            };
            if global.iter().any(&or_ok) {
                return true;
            }
            if tenants
                .get(tenant_id)
                .map(|keys| keys.iter().any(&or_ok))
                .unwrap_or(false)
            {
                return true;
            }
        }
        false
    }

    /// CORE-320: number of distinct free-tier keys currently usable for this
    /// (provider, model) by this tenant — its own keys plus the global pool.
    /// Each key carries its own provider-side quota and `get_available_key`
    /// rotates round-robin between them, so N usable free keys give N× the
    /// model's effective free-tier RPM/RPD. The router scales the limits it
    /// passes to `capacity_factor` by this count.
    pub async fn count_available_free_keys(
        &self,
        provider: &str,
        model_id: &str,
        tenant_id: &str,
    ) -> usize {
        let model_matches = |k: &ApiKeyEntry| -> bool {
            k.provider == provider
                && k.is_free_tier
                && k.is_available()
                && k.active_models
                    .as_ref()
                    .map(|m| m.iter().any(|s| model_id_matches(model_id, s)))
                    .unwrap_or(true)
        };

        let tenant_keys = self.tenant_keys.read().await;
        let global_keys = self.global_keys.read().await;

        let tenant_count = tenant_keys
            .get(tenant_id)
            .map(|keys| keys.iter().filter(|k| model_matches(k)).count())
            .unwrap_or(0);
        let global_count = global_keys.iter().filter(|k| model_matches(k)).count();
        let native_total = tenant_count + global_count;
        if native_total > 0 {
            return native_total;
        }

        if provider != "openrouter" && can_route_via_openrouter(provider, model_id) {
            let or_matches = |k: &ApiKeyEntry| -> bool {
                k.provider == "openrouter"
                    && k.is_free_tier
                    && k.is_available()
                    && k.active_models
                        .as_ref()
                        .map(|m| m.iter().any(|s| s == model_id))
                        .unwrap_or(true)
            };
            let or_tenant = tenant_keys
                .get(tenant_id)
                .map(|keys| keys.iter().filter(|k| or_matches(k)).count())
                .unwrap_or(0);
            let or_global = global_keys.iter().filter(|k| or_matches(k)).count();
            return or_tenant + or_global;
        }
        0
    }

    /// Check if at least one key is available globally or across any tenant
    /// (retained for diagnostics/tests; routing uses `has_key_for_model_for_tenant`).
    pub async fn has_key_for_model(&self, provider: &str, model_id: &str) -> bool {
        let global = self.global_keys.read().await;
        if global.iter().any(|k| {
            k.provider == provider
                && k.is_available()
                && k.active_models
                    .as_ref()
                    .map(|m| m.iter().any(|s| model_id_matches(model_id, s)))
                    .unwrap_or(true)
        }) {
            return true;
        }
        drop(global);
        let tenants = self.tenant_keys.read().await;
        tenants.values().any(|keys| {
            keys.iter().any(|k| {
                k.provider == provider
                    && k.is_available()
                    && k.active_models
                        .as_ref()
                        .map(|m| m.iter().any(|s| model_id_matches(model_id, s)))
                        .unwrap_or(true)
            })
        })
    }

    /// CORE-360 / CORE-361: Tenant-scoped key availability check (own keys + global pool,
    /// plus universal OpenRouter hub fallback for prefixed cloud models).
    pub async fn has_key_for_model_for_tenant(
        &self,
        provider: &str,
        model_id: &str,
        tenant_id: &str,
    ) -> bool {
        let model_ok = |k: &ApiKeyEntry| -> bool {
            k.provider == provider
                && k.is_available()
                && k.active_models
                    .as_ref()
                    .map(|m| m.iter().any(|s| model_id_matches(model_id, s)))
                    .unwrap_or(true)
        };

        let global = self.global_keys.read().await;
        if global.iter().any(&model_ok) {
            return true;
        }
        let tenants = self.tenant_keys.read().await;
        if tenants
            .get(tenant_id)
            .map(|keys| keys.iter().any(&model_ok))
            .unwrap_or(false)
        {
            return true;
        }

        if provider != "openrouter" && can_route_via_openrouter(provider, model_id) {
            let or_ok = |k: &ApiKeyEntry| -> bool {
                k.provider == "openrouter"
                    && k.is_available()
                    && k.active_models
                        .as_ref()
                        .map(|m| m.iter().any(|s| s == model_id))
                        .unwrap_or(true)
            };
            if global.iter().any(&or_ok) {
                return true;
            }
            if tenants
                .get(tenant_id)
                .map(|keys| keys.iter().any(&or_ok))
                .unwrap_or(false)
            {
                return true;
            }
        }
        false
    }

    /// CORE-360: Verify whether a previously resolved `key_id` is still active,
    /// unthrottled, and accessible to `tenant_id`. Used to validate sticky-cache hits.
    pub async fn is_key_available_for_tenant(&self, key_id: &str, tenant_id: &str) -> bool {
        if key_id == "local" {
            return true;
        }
        {
            let tenants = self.tenant_keys.read().await;
            if let Some(keys) = tenants.get(tenant_id) {
                if keys.iter().any(|k| k.key_id == key_id && k.is_available()) {
                    return true;
                }
            }
        }
        let global = self.global_keys.read().await;
        global
            .iter()
            .any(|k| k.key_id == key_id && k.is_available())
    }

    /// Returns the full (unredacted) entry for a given key_id.
    /// If tenant_id is Some, searches tenant keys first, then global.
    /// Used by update handlers to preserve the existing api_key when the caller omits it.
    pub async fn get_raw_key_by_id(
        &self,
        key_id: &str,
        tenant_id: Option<&str>,
    ) -> Option<ApiKeyEntry> {
        if let Some(tid) = tenant_id {
            let tenants = self.tenant_keys.read().await;
            if let Some(entry) = tenants
                .get(tid)
                .and_then(|keys| keys.iter().find(|k| k.key_id == key_id).cloned())
            {
                return Some(entry);
            }
        }
        let global = self.global_keys.read().await;
        global.iter().find(|k| k.key_id == key_id).cloned()
    }

    /// Returns an unredacted entry for the given provider.
    /// Prefers active/available keys; searches tenant keys first if tenant_id is Some,
    /// then falls back to global keys.
    pub async fn get_raw_key_for_provider(
        &self,
        provider: &str,
        tenant_id: Option<&str>,
    ) -> Option<ApiKeyEntry> {
        let canonical = crate::router::normalize_provider_id(provider);
        if let Some(tid) = tenant_id {
            let tenants = self.tenant_keys.read().await;
            if let Some(keys) = tenants.get(tid) {
                if let Some(entry) = keys
                    .iter()
                    .find(|k| k.provider == canonical && k.is_available())
                    .cloned()
                {
                    return Some(entry);
                }
                if let Some(entry) = keys.iter().find(|k| k.provider == canonical).cloned() {
                    return Some(entry);
                }
            }
        }
        let global = self.global_keys.read().await;
        if let Some(entry) = global
            .iter()
            .find(|k| k.provider == canonical && k.is_available())
            .cloned()
        {
            return Some(entry);
        }
        global.iter().find(|k| k.provider == canonical).cloned()
    }

    /// Check if there's an OpenRouter key available (used by CatalogSyncer)
    pub async fn has_openrouter_key(&self) -> bool {
        self.get_openrouter_key().await.is_some()
    }

    /// Retrieve an available OpenRouter API key from the global pool only.
    pub async fn get_openrouter_key(&self) -> Option<String> {
        let global = self.global_keys.read().await;
        global
            .iter()
            .find(|k| k.provider == "openrouter" && k.is_available())
            .map(|k| k.api_key.clone())
    }

    pub(crate) async fn list_tenant_keys_unredacted(&self, tenant_id: &str) -> Vec<ApiKeyEntry> {
        let tenants = self.tenant_keys.read().await;
        tenants.get(tenant_id).cloned().unwrap_or_default()
    }

    /// CORE-362: Returns all tenant keys across all tenants (unredacted) so
    /// `CatalogSyncer::sync_once` can re-register tenant `active_models` on boot.
    pub(crate) async fn list_all_tenant_keys_unredacted(&self) -> Vec<ApiKeyEntry> {
        let tenants = self.tenant_keys.read().await;
        tenants.values().flat_map(|v| v.iter().cloned()).collect()
    }

    pub async fn export_keys_encrypted(
        &self,
        tenant_id: Option<&str>,
        password: &str,
    ) -> anyhow::Result<EncryptedKeysBackup> {
        let keys = match tenant_id {
            Some(tid) => self.list_tenant_keys_unredacted(tid).await,
            None => self.list_global_keys_unredacted().await,
        };

        let mut export_keys = keys;
        for k in export_keys.iter_mut() {
            k.rate_limited_until = None;
        }

        let plaintext_json =
            serde_json::to_string(&export_keys).context("Failed to serialize keys for export")?;

        use aes_gcm::{
            aead::{Aead, KeyInit},
            Aes256Gcm, Nonce,
        };
        use argon2::password_hash::rand_core::{OsRng, RngCore};
        use base64::{prelude::BASE64_STANDARD, Engine};

        let mut salt_bytes = [0u8; 16];
        OsRng.fill_bytes(&mut salt_bytes);
        let mut nonce_bytes = [0u8; 12];
        OsRng.fill_bytes(&mut nonce_bytes);

        let mut key_bytes = [0u8; 32];
        let argon2 = argon2::Argon2::default();
        argon2
            .hash_password_into(password.as_bytes(), &salt_bytes, &mut key_bytes)
            .map_err(|e| anyhow::anyhow!("Argon2 derivation failed: {}", e))?;

        let cipher = Aes256Gcm::new_from_slice(&key_bytes)
            .map_err(|e| anyhow::anyhow!("AES-GCM key initialization failed: {}", e))?;
        let nonce = Nonce::from_slice(&nonce_bytes);
        let ciphertext_bytes = cipher
            .encrypt(nonce, plaintext_json.as_bytes())
            .map_err(|e| anyhow::anyhow!("AES-GCM encryption failed: {}", e))?;

        let salt = BASE64_STANDARD.encode(salt_bytes);
        let nonce = BASE64_STANDARD.encode(nonce_bytes);
        let ciphertext = BASE64_STANDARD.encode(ciphertext_bytes);

        Ok(EncryptedKeysBackup {
            salt,
            nonce,
            ciphertext,
        })
    }

    pub async fn import_keys_encrypted(
        &self,
        tenant_id: Option<&str>,
        password: &str,
        backup: EncryptedKeysBackup,
    ) -> anyhow::Result<usize> {
        use aes_gcm::{
            aead::{Aead, KeyInit},
            Aes256Gcm, Nonce,
        };
        use base64::{prelude::BASE64_STANDARD, Engine};

        let salt_bytes = BASE64_STANDARD
            .decode(&backup.salt)
            .context("Invalid base64 in salt")?;
        let nonce_bytes = BASE64_STANDARD
            .decode(&backup.nonce)
            .context("Invalid base64 in nonce")?;
        let ciphertext_bytes = BASE64_STANDARD
            .decode(&backup.ciphertext)
            .context("Invalid base64 in ciphertext")?;

        let mut key_bytes = [0u8; 32];
        let argon2 = argon2::Argon2::default();
        argon2
            .hash_password_into(password.as_bytes(), &salt_bytes, &mut key_bytes)
            .map_err(|e| anyhow::anyhow!("Argon2 derivation failed: {}", e))?;

        if nonce_bytes.len() != 12 {
            anyhow::bail!("Invalid nonce length in backup (expected 12 bytes)");
        }
        let cipher = Aes256Gcm::new_from_slice(&key_bytes)
            .map_err(|e| anyhow::anyhow!("AES-GCM key initialization failed: {}", e))?;
        let nonce = Nonce::from_slice(&nonce_bytes);
        let plaintext_bytes = cipher
            .decrypt(nonce, ciphertext_bytes.as_slice())
            .map_err(|_| anyhow::anyhow!("Decryption failed: check if the password is correct"))?;

        let plaintext_json =
            String::from_utf8(plaintext_bytes).context("Decrypted data is not valid UTF-8")?;

        let imported_keys: Vec<ApiKeyEntry> = serde_json::from_str(&plaintext_json)
            .context("Decrypted JSON is not a valid list of API keys")?;

        let count = imported_keys.len();

        for key in imported_keys {
            match tenant_id {
                Some(tid) => {
                    self.add_tenant_key(tid, key).await?;
                }
                None => {
                    self.add_global_key(key).await?;
                }
            }
        }

        Ok(count)
    }

    fn make_pcb(&self, pid: &str, json: &str) -> crate::pcb::PCB {
        let mut pcb = crate::pcb::PCB::new(pid.to_string(), 0, json.to_string());
        pcb.pid = pid.to_string();
        pcb
    }
}

#[cfg(test)]
mod dedup_tests {
    use super::*;
    use crate::scheduler::persistence::MockPersistor;
    use std::sync::Arc;

    #[tokio::test]
    async fn add_tenant_key_deduplicates_and_reuses_key_id() -> anyhow::Result<()> {
        let pool = KeyPool::new(Arc::new(MockPersistor));
        let first = ApiKeyEntry {
            key_id: "id-1".to_string(),
            provider: "gemini".to_string(),
            api_key: "AIzaSyTestDuplicateKey1234567890".to_string(),
            api_url: None,
            label: Some("First".to_string()),
            is_active: true,
            rate_limited_until: None,
            active_models: None,
            is_free_tier: true,
        };
        let second = ApiKeyEntry {
            key_id: "id-2".to_string(),
            provider: "gemini".to_string(),
            api_key: "AIzaSyTestDuplicateKey1234567890".to_string(),
            api_url: None,
            label: Some("Updated".to_string()),
            is_active: true,
            rate_limited_until: None,
            active_models: None,
            is_free_tier: true,
        };

        pool.add_tenant_key("tavo", first).await?;
        pool.add_tenant_key("tavo", second).await?;

        let keys = pool.list_tenant_keys("tavo").await;
        assert_eq!(keys.len(), 1);
        assert_eq!(keys[0].key_id, "id-1");
        assert_eq!(keys[0].label.as_deref(), Some("Updated"));
        Ok(())
    }
}
