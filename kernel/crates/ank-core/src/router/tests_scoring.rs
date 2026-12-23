#[cfg(test)]
mod tests {
    use super::super::scoring::ScoreCtx;
    use super::super::tests::tests::NoopPersistor;
    use super::super::*;
    use crate::pcb::{ChatComplexity, RoutingPolicy, PCB};
    use crate::router::catalog::{ModelCatalog, ModelProfile};
    use crate::router::key_pool::ApiKeyEntry;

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

    /// CORE-422/498: a tool-enabled 429 fallback chain must never contain a
    /// model whose effective tool support is missing or degraded. With no
    /// capable candidate the chain is empty and routing fails explicitly.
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
        assert!(
            degraded_chain.is_empty(),
            "CORE-498: a tool-dependent turn must never get a text-only fallback"
        );
        Ok(())
    }

    /// CORE-498: when every available candidate lacks effective tool-use
    /// support, a tool-dependent turn fails with an explicit, actionable
    /// error instead of answering with a false capability denial.
    #[tokio::test]
    async fn test_tool_dependent_turn_rejects_only_incapable_candidates() -> anyhow::Result<()> {
        let catalog = Arc::new(ModelCatalog::load_bundled_with_profile(
            ModelProfile::Hybrid,
        )?);
        let text_only = catalog
            .find("meta-llama/llama-3.1-8b-instruct")
            .await
            .unwrap();
        assert!(!text_only.effective_supports_tools());
        let mistral = catalog.find("ollama/mistral-7b").await.unwrap();
        assert!(!mistral.effective_supports_tools());
        catalog.replace_all(vec![text_only, mistral]).await;

        let router = CognitiveRouter::new(catalog, Arc::new(KeyPool::new(Arc::new(NoopPersistor))));
        let mut pcb = PCB::new(
            "tool-cap-test".to_string(),
            5,
            "Mandale un mensaje por WhatsApp a Ana diciéndole que llegué.".to_string(),
        );
        pcb.task_type = TaskType::Chat;
        pcb.model_pref = ModelPreference::LocalOnly;

        let err = router
            .decide(&pcb)
            .await
            .expect_err("tool-dependent turn must not route to text-only models");
        let msg = format!("{}", err).to_lowercase();
        assert!(
            msg.contains("herramientas") || msg.contains("tool-use"),
            "error must be explicit about missing tool-use capability, got: {msg}"
        );

        // CORE-498: subagent turns are tool-dependent too, even for TaskType::Code.
        let mut agent_pcb = pcb.clone();
        agent_pcb.task_type = TaskType::Code;
        agent_pcb.agent_id = Some(uuid::Uuid::new_v4());
        let agent_err = router
            .decide(&agent_pcb)
            .await
            .expect_err("agent turn must not route to text-only models");
        let agent_msg = format!("{}", agent_err).to_lowercase();
        assert!(
            agent_msg.contains("herramientas") || agent_msg.contains("tool-use"),
            "agent error must be explicit about missing tool-use capability, got: {agent_msg}"
        );
        Ok(())
    }

    /// CORE-498: after a 429 excludes the tool-capable primary, the router
    /// must pick a capable fallback or fail explicitly — never a text-only
    /// model. The static fallback chain keeps only capable models.
    #[tokio::test]
    async fn test_429_tool_dependent_fallback_only_capable() -> anyhow::Result<()> {
        let catalog = Arc::new(ModelCatalog::load_bundled_with_profile(
            ModelProfile::Hybrid,
        )?);
        let capable = catalog.find("openai/gpt-oss-120b").await.unwrap();
        assert!(capable.effective_supports_tools());
        let mut text_only = capable.clone();
        text_only.model_id = "fake/text-only".to_string();
        text_only.supports_tools = false;
        text_only.tool_use_support = ToolUseSupport::Degraded;
        let provider = capable.provider.clone();
        catalog
            .replace_all(vec![text_only.clone(), capable.clone()])
            .await;

        let key_pool = Arc::new(KeyPool::new(Arc::new(NoopPersistor)));
        key_pool
            .add_global_key(ApiKeyEntry {
                key_id: "core498-key".to_string(),
                provider: provider.clone(),
                api_key: "test-key".to_string(),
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
            "tool-fallback-test".to_string(),
            5,
            "Mandale un mensaje por WhatsApp a Ana.".to_string(),
        );
        pcb.task_type = TaskType::Chat;
        pcb.model_pref = ModelPreference::CloudOnly;
        assert!(crate::chal::chat_turn_requires_tools(&pcb));

        let decision = router.decide(&pcb).await?;
        assert_eq!(decision.model_id, capable.model_id);
        assert!(decision.supports_tools);
        assert!(
            decision.fallback_chain.iter().all(|f| f.supports_tools),
            "fallback chain must not contain text-only models"
        );

        // Simulate the 429 failure that excludes the only capable model.
        let mut excluded = std::collections::HashSet::new();
        excluded.insert(capable.model_id.clone());
        let err = router
            .decide_excluding(&pcb, &excluded)
            .await
            .expect_err("429 with no capable fallback must fail explicitly");
        let msg = format!("{}", err).to_lowercase();
        assert!(
            msg.contains("herramientas") || msg.contains("tool-use"),
            "expected explicit tool-capability error after 429 exclusion, got: {msg}"
        );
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

    #[tokio::test]
    async fn phase3_cost_band_and_frugal_escalation_helpers() -> anyhow::Result<()> {
        let catalog = ModelCatalog::load_bundled_with_profile(ModelProfile::Cloud)?;
        let cerebras = catalog
            .find("cerebras/llama-3.3-70b")
            .await
            .expect("cerebras model in catalog");
        let deepseek = catalog
            .find("deepseek/deepseek-chat")
            .await
            .expect("deepseek model in catalog");
        let opus = catalog
            .find("anthropic/claude-opus-4.6")
            .await
            .expect("opus model in catalog");

        assert_eq!(crate::router::scoring::cost_band(&cerebras), 0);
        assert_eq!(crate::router::scoring::cost_band(&deepseek), 1);
        assert_eq!(crate::router::scoring::cost_band(&opus), 2);

        assert!(!crate::router::scoring::should_escalate_frugal(
            false, false, false
        ));
        assert!(crate::router::scoring::should_escalate_frugal(
            true, false, false
        ));
        assert!(crate::router::scoring::should_escalate_frugal(
            false, true, false
        ));
        assert!(crate::router::scoring::should_escalate_frugal(
            false, false, true
        ));
        Ok(())
    }
}
