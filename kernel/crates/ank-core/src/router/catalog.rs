use crate::pcb::TaskType;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tokio::sync::RwLock;

/// Soporte de tool use del modelo/proveedor (CORE-237).
/// Usado por el CognitiveHAL para activar/desactivar inyección de herramientas en Ollama.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ToolUseSupport {
    /// Estado inicial — aún no se ha probado si el modelo soporta tool use.
    #[default]
    Unknown,
    /// El modelo respondió correctamente a una llamada con tools.
    Supported,
    /// El modelo no soporta tool use (error 400 o respuesta de texto sin tool_calls).
    Degraded,
}

/// CORE-498: contrato first-class de capacidades de un modelo. El router lo
/// consume para selección/fallback y la capa CHAL lo usa para decidir si
/// serializa y envía tool definitions al proveedor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelCapabilities {
    /// Capacidad efectiva de tool-use (catálogo + probe runtime).
    pub supports_tools: bool,
    pub supports_json_mode: bool,
    pub supports_reasoning: bool,
    pub supports_vision: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TaskScores {
    #[serde(default)]
    pub chat: u8,
    #[serde(default)]
    pub coding: u8,
    #[serde(default)]
    pub planning: u8,
    #[serde(default)]
    pub analysis: u8,
    #[serde(default)]
    pub summarization: u8,
    #[serde(default)]
    pub extraction: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelEntry {
    pub model_id: String,
    pub provider: String,
    pub display_name: String,
    pub context_window: u32,
    pub cost_input_per_mtok: f64,
    pub cost_output_per_mtok: f64,
    #[serde(default)]
    pub supports_tools: bool,
    #[serde(default)]
    pub supports_json_mode: bool,
    /// Estado de soporte de tool use detectado en runtime (CORE-237).
    #[serde(default)]
    pub tool_use_support: ToolUseSupport,
    #[serde(default)]
    pub task_scores: TaskScores,
    #[serde(default)]
    pub is_local: bool,
    #[serde(default)]
    pub avg_latency_ms: Option<u32>,
    /// Free-tier requests-per-minute limit (None = no known limit / paid-only model).
    #[serde(default)]
    pub free_tier_rpm: Option<u32>,
    /// Free-tier requests-per-day limit (None = no known limit / paid-only model).
    #[serde(default)]
    pub free_tier_rpd: Option<u32>,
    /// Continuous PinchBench overall success rate (0.0..=100.0) used to break ties
    /// among models that share the same discrete 1..=5 `task_scores` bucket (CORE-409).
    #[serde(default)]
    pub benchmark_pct: Option<f64>,
    /// Whether the model exposes internal reasoning / extended thinking tokens.
    #[serde(default)]
    pub supports_reasoning: bool,
    /// CORE-438: Whether the model accepts image inputs (multimodal vision).
    #[serde(default)]
    pub supports_vision: bool,
    /// CORE-FIX (F): whether this model is usable AT ALL on the provider's free
    /// tier. Some models (e.g. gemini-2.5-pro, gemini-1.5-pro) return HTTP 429
    /// `RESOURCE_EXHAUSTED` with `limit: 0` for free-tier keys — they simply
    /// aren't on the free plan. When false and the tenant has only a free-tier
    /// key for this provider, the router excludes the model up front instead of
    /// burning a request to discover it can't be used. Defaults to true.
    #[serde(default = "default_free_tier_eligible")]
    pub free_tier_eligible: bool,
}

fn default_free_tier_eligible() -> bool {
    true
}

impl ModelEntry {
    /// CORE-422: capacidad real de tool-use para el turno. `supports_tools`
    /// viene del catálogo (YAML / sync) pero un probe en caliente puede haber
    /// marcado el modelo como `Degraded`; en ese caso NO debe ser elegido como
    /// fallback de un turno con herramientas activas.
    pub fn effective_supports_tools(&self) -> bool {
        self.supports_tools && self.tool_use_support != ToolUseSupport::Degraded
    }

    /// CORE-498: contrato único de capacidades para router y serialización de tools.
    pub fn capabilities(&self) -> ModelCapabilities {
        ModelCapabilities {
            supports_tools: self.effective_supports_tools(),
            supports_json_mode: self.supports_json_mode,
            supports_reasoning: self.supports_reasoning,
            supports_vision: self.supports_vision,
        }
    }

    pub fn score_for(&self, task: TaskType) -> u8 {
        match task {
            TaskType::Chat => self.task_scores.chat,
            TaskType::Code => self.task_scores.coding,
            TaskType::Planning => self.task_scores.planning,
            TaskType::Analysis => self.task_scores.analysis,
            TaskType::Summarization => self.task_scores.summarization,
            TaskType::Extraction => self.task_scores.extraction,
            TaskType::Creative => self.task_scores.analysis, // Creative usa el score de analysis como fallback
            TaskType::Local => 5, // Local type always scores max for local models
        }
    }

    /// Returns a normalized quality score in `[0.0, 1.0]` combining discrete
    /// `task_scores` with continuous `benchmark_pct` when available (CORE-409).
    pub fn normalized_quality_for(
        &self,
        task: TaskType,
        complexity: crate::pcb::ChatComplexity,
    ) -> f64 {
        let discrete_score = if matches!(task, TaskType::Chat)
            && matches!(complexity, crate::pcb::ChatComplexity::DeepReasoning)
        {
            self.task_scores
                .analysis
                .max(self.task_scores.planning)
                .max(self.task_scores.chat)
        } else {
            self.score_for(task)
        };
        let discrete_ratio = (discrete_score as f64 / 5.0).clamp(0.0, 1.0);
        match self.benchmark_pct {
            Some(pct) if pct > 0.0 => {
                let bench_ratio = (pct / 100.0).clamp(0.0, 1.0);
                (0.70 * discrete_ratio + 0.30 * bench_ratio).clamp(0.0, 1.0)
            }
            _ => discrete_ratio,
        }
    }
}

/// Perfil de inferencia — controla qué modelos están disponibles en el catálogo.
/// Se configura via variable de entorno `AEGIS_MODEL_PROFILE`.
#[derive(Debug, Clone, PartialEq)]
pub enum ModelProfile {
    /// Solo modelos cloud (is_local=false). Default para servidores sin GPU/Ollama.
    Cloud,
    /// Solo modelos locales (is_local=true). Para instancias air-gapped con Ollama.
    Local,
    /// Todos los modelos disponibles. El Router elige según scoring.
    Hybrid,
}

impl ModelProfile {
    /// Lee el perfil desde la variable de entorno `AEGIS_MODEL_PROFILE`.
    /// Valores válidos: "cloud", "local", "hybrid". Default: "cloud".
    pub fn from_env() -> Self {
        match std::env::var("AEGIS_MODEL_PROFILE")
            .unwrap_or_default()
            .to_lowercase()
            .as_str()
        {
            "local" => Self::Local,
            "hybrid" => Self::Hybrid,
            _ => Self::Cloud, // default seguro: cloud
        }
    }

    /// Filtra una lista de entries según el perfil.
    pub fn filter(&self, entries: Vec<ModelEntry>) -> Vec<ModelEntry> {
        match self {
            Self::Cloud => entries.into_iter().filter(|e| !e.is_local).collect(),
            Self::Local => entries.into_iter().filter(|e| e.is_local).collect(),
            Self::Hybrid => entries,
        }
    }
}

pub struct ModelCatalog {
    entries: Arc<RwLock<Vec<ModelEntry>>>,
    last_synced: Arc<RwLock<Option<DateTime<Utc>>>>,
}

static BUNDLED_YAML: &str = include_str!("models.yaml");

impl ModelCatalog {
    pub fn load_bundled() -> anyhow::Result<Self> {
        Self::load_bundled_with_profile(ModelProfile::from_env())
    }

    pub fn load_bundled_with_profile(profile: ModelProfile) -> anyhow::Result<Self> {
        let all_entries: Vec<ModelEntry> = serde_yaml::from_str(BUNDLED_YAML)
            .map_err(|e| anyhow::anyhow!("Failed to parse bundled models.yaml: {}", e))?;

        anyhow::ensure!(
            !all_entries.is_empty(),
            "models.yaml is empty — cannot start router"
        );

        let mut entries = profile.filter(all_entries);
        for e in &mut entries {
            if !e.supports_vision && crate::router::syncer::infer_vision_support(&e.model_id) {
                e.supports_vision = true;
            }
        }

        anyhow::ensure!(
            !entries.is_empty(),
            "No models available after applying profile {:?}. Check AEGIS_MODEL_PROFILE and models.yaml.",
            profile
        );

        tracing::info!(
            profile = ?profile,
            count = entries.len(),
            "ModelCatalog loaded with profile filter"
        );

        Ok(Self {
            entries: Arc::new(RwLock::new(entries)),
            last_synced: Arc::new(RwLock::new(None)),
        })
    }

    pub async fn get_candidates(&self, task: TaskType) -> Vec<ModelEntry> {
        let entries = self.entries.read().await;
        let mut candidates: Vec<ModelEntry> = entries
            .iter()
            .filter(|e| e.score_for(task) >= 3)
            .cloned()
            .collect();
        // CORE-319: graceful degradation — when the whole catalog scores < 3
        // for this task (e.g. Local profile with only small models, whose
        // planning/coding scores are 1–2), still route to the best available
        // model instead of failing ModelNotFound while healthy models sit idle.
        if candidates.is_empty() {
            candidates = entries.iter().cloned().collect();
        }
        candidates.sort_by_key(|b| std::cmp::Reverse(b.score_for(task)));
        candidates
    }

    pub async fn find(&self, model_id: &str) -> Option<ModelEntry> {
        let entries = self.entries.read().await;
        if let Some(exact) = entries.iter().find(|e| e.model_id == model_id).cloned() {
            return Some(exact);
        }
        entries
            .iter()
            .find(|e| crate::router::bare_model_id(&e.model_id, &e.provider) == model_id)
            .cloned()
    }

    pub async fn replace_all(&self, new_entries: Vec<ModelEntry>) {
        let mut entries = self.entries.write().await;
        *entries = new_entries;
        let mut last = self.last_synced.write().await;
        *last = Some(chrono::Utc::now());
    }

    pub async fn last_synced(&self) -> Option<DateTime<Utc>> {
        *self.last_synced.read().await
    }

    pub async fn all_entries(&self) -> Vec<ModelEntry> {
        self.entries.read().await.clone()
    }

    /// Appends a single entry to the catalog if it doesn't already exist (CORE-362).
    pub async fn add_entry(&self, entry: ModelEntry) {
        let mut entries = self.entries.write().await;
        if !entries.iter().any(|e| e.model_id == entry.model_id) {
            entries.push(entry);
        }
    }

    /// CORE-319 / CORE-362: updates a single entry's `tool_use_support` in place
    /// under the write lock, matching either the full catalog ID or the bare API ID.
    /// Returns false when the model is not in the catalog.
    pub async fn update_tool_support(&self, model_id: &str, support: ToolUseSupport) -> bool {
        let mut entries = self.entries.write().await;
        if let Some(entry) = entries.iter_mut().find(|e| e.model_id == model_id) {
            entry.tool_use_support = support;
            return true;
        }
        match entries
            .iter_mut()
            .find(|e| crate::router::bare_model_id(&e.model_id, &e.provider) == model_id)
        {
            Some(entry) => {
                entry.tool_use_support = support;
                true
            }
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_load_bundled_not_empty() -> anyhow::Result<()> {
        let catalog = ModelCatalog::load_bundled_with_profile(ModelProfile::Hybrid)?;
        let all = catalog.all_entries().await;
        assert!(!all.is_empty(), "Bundled catalog must not be empty");
        assert!(
            all.len() >= 15,
            "Bundled catalog must have at least 15 models"
        );
        Ok(())
    }

    #[tokio::test]
    async fn test_get_candidates_coding() -> anyhow::Result<()> {
        let catalog = ModelCatalog::load_bundled_with_profile(ModelProfile::Hybrid)?;
        let candidates = catalog.get_candidates(TaskType::Code).await;
        assert!(!candidates.is_empty());
        for c in &candidates {
            assert!(c.task_scores.coding >= 3);
        }
        for i in 1..candidates.len() {
            assert!(candidates[i - 1].task_scores.coding >= candidates[i].task_scores.coding);
        }
        Ok(())
    }

    #[tokio::test]
    async fn test_cloud_profile_excludes_local() -> anyhow::Result<()> {
        let catalog = ModelCatalog::load_bundled_with_profile(ModelProfile::Cloud)?;
        let all = catalog.all_entries().await;
        for entry in &all {
            assert!(
                !entry.is_local,
                "Cloud profile should not include local model: {}",
                entry.model_id
            );
        }
        Ok(())
    }

    #[tokio::test]
    async fn test_local_profile_excludes_cloud() -> anyhow::Result<()> {
        let catalog = ModelCatalog::load_bundled_with_profile(ModelProfile::Local)?;
        let all = catalog.all_entries().await;
        for entry in &all {
            assert!(
                entry.is_local,
                "Local profile should not include cloud model: {}",
                entry.model_id
            );
        }
        Ok(())
    }

    /// CORE-319: when no entry reaches score ≥ 3 for the task (Local profile
    /// only has small models with planning scores 1–2), get_candidates must
    /// degrade to the full ranked list instead of returning empty — otherwise
    /// decide() fails ModelNotFound while healthy models sit idle.
    #[tokio::test]
    async fn test_get_candidates_relaxed_fallback() -> anyhow::Result<()> {
        let catalog = ModelCatalog::load_bundled_with_profile(ModelProfile::Local)?;
        let candidates = catalog.get_candidates(TaskType::Planning).await;
        assert!(
            !candidates.is_empty(),
            "Local profile must still produce Planning candidates via relaxed fallback"
        );
        for i in 1..candidates.len() {
            assert!(
                candidates[i - 1].score_for(TaskType::Planning)
                    >= candidates[i].score_for(TaskType::Planning),
                "relaxed candidates must stay sorted by score"
            );
        }
        Ok(())
    }

    /// CORE-319: update_tool_support mutates one entry in place — no entry
    /// loss, no last_synced falsification (both were possible with the old
    /// all_entries + replace_all pattern).
    #[tokio::test]
    async fn test_update_tool_support_inplace() -> anyhow::Result<()> {
        let catalog = ModelCatalog::load_bundled_with_profile(ModelProfile::Hybrid)?;
        let before = catalog.all_entries().await.len();

        let updated = catalog
            .update_tool_support("gemini-2.5-flash", ToolUseSupport::Degraded)
            .await;
        assert!(updated, "existing model must report true");

        let entry = catalog.find("gemini-2.5-flash").await.unwrap();
        assert_eq!(entry.tool_use_support, ToolUseSupport::Degraded);
        assert_eq!(
            catalog.all_entries().await.len(),
            before,
            "no entries may be lost"
        );
        assert!(
            catalog.last_synced().await.is_none(),
            "a tool-support update is not a catalog sync"
        );

        let missing = catalog
            .update_tool_support("no-such-model", ToolUseSupport::Supported)
            .await;
        assert!(!missing, "unknown model must report false");
        Ok(())
    }

    /// CORE-422: the effective flag is what the router/scorer must trust —
    /// a curated `supports_tools: true` is not enough once runtime probing
    /// degraded the model.
    #[tokio::test]
    async fn test_effective_supports_tools() -> anyhow::Result<()> {
        let catalog = ModelCatalog::load_bundled_with_profile(ModelProfile::Hybrid)?;
        let mut entry = catalog.find("openai/gpt-oss-120b").await.unwrap();
        assert!(
            entry.supports_tools,
            "QA-2 model is curated as tool-capable"
        );
        assert!(entry.effective_supports_tools());

        entry.supports_tools = false;
        assert!(!entry.effective_supports_tools());

        entry.supports_tools = true;
        entry.tool_use_support = ToolUseSupport::Degraded;
        assert!(
            !entry.effective_supports_tools(),
            "a runtime-degraded model must not be treated as tool-capable"
        );
        assert!(
            !entry.capabilities().supports_tools,
            "the capability contract must expose the effective tool flag"
        );
        Ok(())
    }

    #[tokio::test]
    async fn test_capabilities_contract_exposes_effective_tool_support() -> anyhow::Result<()> {
        let catalog = ModelCatalog::load_bundled_with_profile(ModelProfile::Hybrid)?;
        let capable = catalog.find("openai/gpt-oss-120b").await.unwrap();
        assert!(capable.capabilities().supports_tools);

        let text_only = catalog
            .find("meta-llama/llama-3.1-8b-instruct")
            .await
            .unwrap();
        assert!(!text_only.capabilities().supports_tools);
        Ok(())
    }

    #[tokio::test]
    async fn test_hybrid_profile_includes_all() -> anyhow::Result<()> {
        let catalog_hybrid = ModelCatalog::load_bundled_with_profile(ModelProfile::Hybrid)?;
        let catalog_cloud = ModelCatalog::load_bundled_with_profile(ModelProfile::Cloud)?;
        let catalog_local = ModelCatalog::load_bundled_with_profile(ModelProfile::Local)?;

        let hybrid_count = catalog_hybrid.all_entries().await.len();
        let cloud_count = catalog_cloud.all_entries().await.len();
        let local_count = catalog_local.all_entries().await.len();

        assert_eq!(
            hybrid_count,
            cloud_count + local_count,
            "Hybrid should equal cloud + local"
        );
        Ok(())
    }
}
