//! Cognitive Router v3 — Phase 4 (`CORE-517`):
//! Versioned live benchmark feed (`kernel/config/benchmarks_v3.json`) with
//! offline bundled fallback and Bayesian empirical quality blending per
//! `(model_id, task_type)`.

use crate::pcb::TaskType;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

const BUNDLED_BENCHMARKS_JSON: &str = include_str!("../../../../config/benchmarks_v3.json");

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ModelBenchmark {
    #[serde(default)]
    pub chat: f64,
    #[serde(default)]
    pub coding: f64,
    #[serde(default)]
    pub planning: f64,
    #[serde(default)]
    pub analysis: f64,
    #[serde(default)]
    pub tool_calling: f64,
    #[serde(default)]
    pub reasoning: f64,
    #[serde(default)]
    pub speed_tps: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BenchmarkFeed {
    #[serde(default)]
    pub schema_version: u32,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default)]
    pub models: HashMap<String, ModelBenchmark>,
}

impl BenchmarkFeed {
    /// Loads the bundled offline benchmark feed without ever panicking.
    pub fn load_bundled() -> Self {
        serde_json::from_str(BUNDLED_BENCHMARKS_JSON).unwrap_or_default()
    }

    /// Returns a normalized `[0.0, 1.0]` quality score for `(model_id, task)`.
    /// When `needs_tools` is true, blends in the model's `tool_calling` score.
    pub fn score_for_task(&self, model_id: &str, task: TaskType, needs_tools: bool) -> Option<f64> {
        let entry = self.models.get(model_id).or_else(|| {
            model_id
                .split_once('/')
                .and_then(|(_, bare)| self.models.get(bare))
        })?;
        let base_pct = match task {
            TaskType::Chat => entry.chat,
            TaskType::Code => entry.coding,
            TaskType::Planning => entry.planning,
            TaskType::Analysis => entry.analysis,
            _ => entry.chat,
        };
        if base_pct <= 0.0 {
            return None;
        }
        let effective_pct = if needs_tools && entry.tool_calling > 0.0 {
            0.65 * base_pct + 0.35 * entry.tool_calling
        } else {
            base_pct
        };
        Some((effective_pct / 100.0).clamp(0.0, 1.0))
    }
}

/// Blends an external benchmark prior with empirical local outcomes using a
/// Bayesian smoothed success rate `(successes + 2) / (total + 3)`.
///
/// Empirical weight grows with real observations and caps at `0.65` so the
/// router adapts quickly to local reality without discarding benchmark priors.
pub fn bayesian_blended_quality(feed_quality: f64, successes: u64, failures: u64) -> f64 {
    let total = successes.saturating_add(failures);
    // Match CORE-320's minimum sample threshold: fewer than 3 observations must
    // not perturb the benchmark prior on a brand-new model.
    if total < 3 {
        return feed_quality.clamp(0.0, 1.0);
    }
    let empirical = (successes as f64 + 2.0) / (total as f64 + 3.0);
    let w_emp = (total as f64 / (total as f64 + 8.0)).min(0.65);
    ((1.0 - w_emp) * feed_quality + w_emp * empirical).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_feed_loads_and_scores_known_models() {
        let feed = BenchmarkFeed::load_bundled();
        assert_eq!(feed.schema_version, 3);
        let ds = feed
            .score_for_task("deepseek/deepseek-v4-flash", TaskType::Code, false)
            .expect("deepseek code benchmark");
        let opus = feed
            .score_for_task("anthropic/claude-opus-4.6", TaskType::Code, false)
            .expect("opus code benchmark");
        assert!(opus > ds);
        assert!(feed
            .score_for_task("nonexistent/model", TaskType::Chat, false)
            .is_none());
    }

    #[test]
    fn bayesian_blend_starts_near_feed_and_shifts_to_empirical_with_samples() {
        assert!((bayesian_blended_quality(0.90, 0, 0) - 0.90).abs() < 1e-6);
        assert!((bayesian_blended_quality(0.90, 0, 2) - 0.90).abs() < 1e-6);
        let few_failures = bayesian_blended_quality(0.90, 0, 4);
        let many_failures = bayesian_blended_quality(0.90, 0, 20);
        assert!(few_failures < 0.90);
        assert!(many_failures < few_failures);
    }

    #[test]
    fn tool_calling_score_blends_when_needs_tools_is_true() {
        let feed = BenchmarkFeed::load_bundled();
        let plain = feed
            .score_for_task("mistral/codestral-latest", TaskType::Chat, false)
            .expect("codestral chat");
        let with_tools = feed
            .score_for_task("mistral/codestral-latest", TaskType::Chat, true)
            .expect("codestral chat+tools");
        assert!(with_tools > plain, "tool_calling=84 should lift chat=78");
    }
}
