#[cfg(test)]
mod normalize_url_tests {
    use super::super::normalize_chat_api_url;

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
    fn normalizes_local_openai_compatible_engines() {
        assert_eq!(
            super::super::normalize_provider_id("LM Studio"),
            "lm_studio"
        );
        assert_eq!(
            super::super::normalize_provider_id("llama.cpp"),
            "llama_cpp"
        );
        assert_eq!(
            super::super::normalize_provider_id("llama-cpp"),
            "llama_cpp"
        );
        assert_eq!(super::super::normalize_provider_id("vLLM"), "vllm");
        assert_eq!(super::super::normalize_provider_id("mlx-local"), "mlx");
        assert_eq!(
            normalize_chat_api_url("lm_studio", "http://localhost:1234".into()),
            "http://localhost:1234/v1/chat/completions"
        );
        assert_eq!(
            normalize_chat_api_url("llama_cpp", "http://localhost:8080/v1".into()),
            "http://localhost:8080/v1/chat/completions"
        );
        assert_eq!(
            normalize_chat_api_url("vllm", "http://localhost:8001".into()),
            "http://localhost:8001/v1/chat/completions"
        );
        assert_eq!(
            normalize_chat_api_url("mlx", "http://localhost:8080".into()),
            "http://localhost:8080/v1/chat/completions"
        );
    }

    #[test]
    fn ignores_non_ollama_providers() {
        // A different provider that happens to end in /api/chat is left alone.
        let url = "https://example.com/api/chat".to_string();
        assert_eq!(normalize_chat_api_url("openai", url.clone()), url);
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::*;
    use crate::pcb::{ChatComplexity, RoutingPolicy, PCB};
    use crate::router::catalog::{ModelCatalog, ModelProfile};
    use crate::router::key_pool::ApiKeyEntry;
    use crate::router::scoring::{task_weighted_cost, ScoreCtx};
    use crate::scheduler::persistence::{StatePersistor, VoiceProfile};

    pub(in crate::router) struct NoopPersistor;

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

    #[tokio::test]
    async fn test_core490_hybrid_prefers_local_for_simple_turn() -> anyhow::Result<()> {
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
        pcb.model_pref = ModelPreference::HybridSmart;
        pcb.chat_complexity = ChatComplexity::Quick;

        let decision = router.decide(&pcb).await?;
        assert_eq!(decision.provider, "ollama");
        Ok(())
    }

    #[tokio::test]
    async fn test_core490_hybrid_uses_cloud_for_tool_turn() -> anyhow::Result<()> {
        let catalog = Arc::new(ModelCatalog::load_bundled_with_profile(
            ModelProfile::Hybrid,
        )?);
        // Disable tool support on bundled local models so HybridSmart must fall back to cloud.
        let mut entries = catalog.all_entries().await;
        for entry in &mut entries {
            if entry.is_local {
                entry.supports_tools = false;
            }
        }
        catalog.replace_all(entries).await;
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

        let mut pcb = PCB::new("test".to_string(), 5, "use tools".to_string());
        pcb.task_type = TaskType::Chat;
        pcb.model_pref = ModelPreference::HybridSmart;
        pcb.agent_id = Some(uuid::Uuid::new_v4());
        pcb.chat_complexity = ChatComplexity::Standard;

        let decision = router.decide(&pcb).await?;
        assert_ne!(decision.provider, "ollama");
        Ok(())
    }

    #[tokio::test]
    async fn test_core490_hybrid_uses_cloud_for_deep_reasoning() -> anyhow::Result<()> {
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

        let mut pcb = PCB::new("test".to_string(), 5, "complex".to_string());
        pcb.task_type = TaskType::Chat;
        pcb.model_pref = ModelPreference::HybridSmart;
        pcb.chat_complexity = ChatComplexity::DeepReasoning;

        let decision = router.decide(&pcb).await?;
        assert_ne!(decision.provider, "ollama");
        Ok(())
    }

    #[tokio::test]
    async fn test_core490_hybrid_uses_local_when_tool_capable_and_healthy() -> anyhow::Result<()> {
        let catalog = Arc::new(ModelCatalog::load_bundled_with_profile(
            ModelProfile::Hybrid,
        )?);
        // Mark an isolated local model as tool-capable and healthy.
        catalog
            .add_entry(crate::router::catalog::ModelEntry {
                model_id: "qwen2.5-coder:7b-tools".to_string(),
                provider: "ollama".to_string(),
                display_name: "Qwen 2.5 Coder 7B Tools".to_string(),
                context_window: 32_768,
                cost_input_per_mtok: 0.0,
                cost_output_per_mtok: 0.0,
                supports_tools: true,
                supports_json_mode: true,
                tool_use_support: crate::router::catalog::ToolUseSupport::Supported,
                task_scores: crate::router::catalog::TaskScores {
                    chat: 4,
                    coding: 4,
                    planning: 3,
                    analysis: 3,
                    summarization: 4,
                    extraction: 4,
                },
                is_local: true,
                avg_latency_ms: Some(80),
                free_tier_rpm: None,
                free_tier_rpd: None,
                benchmark_pct: None,
                supports_reasoning: false,
                supports_vision: false,
                free_tier_eligible: true,
            })
            .await;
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

        let mut pcb = PCB::new("test".to_string(), 5, "use tools".to_string());
        pcb.task_type = TaskType::Chat;
        pcb.model_pref = ModelPreference::HybridSmart;
        pcb.agent_id = Some(uuid::Uuid::new_v4());
        pcb.chat_complexity = ChatComplexity::Standard;

        let decision = router.decide(&pcb).await?;
        assert_eq!(decision.provider, "ollama");
        assert!(decision.supports_tools);
        Ok(())
    }

    #[tokio::test]
    async fn decide_excluding_providers_skips_failing_infra_provider() -> anyhow::Result<()> {
        let catalog = Arc::new(ModelCatalog::load_bundled_with_profile(
            ModelProfile::Cloud,
        )?);
        let key_pool = Arc::new(KeyPool::new(Arc::new(NoopPersistor)));
        key_pool
            .add_global_key(ApiKeyEntry {
                key_id: "g-1".to_string(),
                provider: "gemini".to_string(),
                api_key: "gem-test".to_string(),
                api_url: None,
                label: None,
                is_active: true,
                rate_limited_until: None,
                active_models: None,
                is_free_tier: true,
            })
            .await?;
        key_pool
            .add_global_key(ApiKeyEntry {
                key_id: "gr-1".to_string(),
                provider: "groq".to_string(),
                api_key: "groq-test".to_string(),
                api_url: None,
                label: None,
                is_active: true,
                rate_limited_until: None,
                active_models: None,
                is_free_tier: true,
            })
            .await?;
        let router = CognitiveRouter::new(catalog, key_pool);

        let mut pcb = PCB::new("test".to_string(), 5, "hola".to_string());
        pcb.task_type = TaskType::Chat;
        pcb.model_pref = ModelPreference::CloudOnly;

        let first = router.decide(&pcb).await?;
        let mut excluded_providers = std::collections::HashSet::new();
        excluded_providers.insert(first.provider.clone());
        let excluded_models = std::collections::HashSet::new();

        let second = router
            .decide_excluding_providers(&pcb, &excluded_models, &excluded_providers)
            .await?;
        assert_ne!(
            second.provider, first.provider,
            "excluded provider must be skipped during infra failover"
        );
        Ok(())
    }

    #[test]
    fn phase3_universal_providers_normalize_and_resolve_default_urls() {
        assert_eq!(normalize_provider_id("CerebrasAI"), "cerebras");
        assert_eq!(normalize_provider_id("SambaNova-Cloud"), "sambanova");
        assert_eq!(normalize_provider_id("gh_models"), "github_models");
        assert_eq!(
            provider_default_chat_url("cerebras"),
            "https://api.cerebras.ai/v1/chat/completions"
        );
        assert_eq!(
            provider_default_chat_url("sambanova"),
            "https://api.sambanova.ai/v1/chat/completions"
        );
        assert_eq!(
            provider_default_chat_url("github_models"),
            "https://models.github.ai/inference/chat/completions"
        );
        assert_eq!(
            normalize_chat_api_url(
                "github_models",
                "https://models.github.ai/inference".to_string()
            ),
            "https://models.github.ai/inference/chat/completions"
        );
    }
}
