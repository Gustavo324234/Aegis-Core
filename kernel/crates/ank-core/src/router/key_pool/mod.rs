mod pool;
mod types;

pub use pool::KeyPool;
pub use types::{ApiKeyEntry, EncryptedKeysBackup};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pcb::PCB;
    use crate::scheduler::persistence::{StatePersistor, VoiceProfile};
    use anyhow::Result;
    use chrono::Utc;
    use std::sync::Arc;

    struct NoopPersistor;

    #[async_trait::async_trait]
    impl StatePersistor for NoopPersistor {
        async fn save_pcb(&self, _pcb: &PCB) -> Result<()> {
            Ok(())
        }
        async fn delete_pcb(&self, _pid: &str) -> Result<()> {
            Ok(())
        }
        async fn load_all_pcbs(&self) -> Result<Vec<PCB>> {
            Ok(vec![])
        }
        async fn flush(&self) -> Result<()> {
            Ok(())
        }
        async fn get_voice_profile(&self, _tenant_id: &str) -> Result<Option<VoiceProfile>> {
            Ok(None)
        }
        async fn update_voice_profile(&self, _profile: VoiceProfile) -> Result<()> {
            Ok(())
        }
        async fn save_voice_fingerprint(
            &self,
            _tenant_id: &str,
            _fingerprint: &[f32],
            _threshold: f32,
        ) -> Result<()> {
            Ok(())
        }
        async fn get_voice_fingerprint(&self, _tenant_id: &str) -> Result<Option<(Vec<f32>, f32)>> {
            Ok(None)
        }
        async fn delete_voice_fingerprint(&self, _tenant_id: &str) -> Result<()> {
            Ok(())
        }
    }

    #[tokio::test]
    async fn test_rate_limited_keys_not_returned() -> anyhow::Result<()> {
        let pool = KeyPool::new(Arc::new(NoopPersistor));

        // Add 3 keys for the same provider
        for i in 1..=3u8 {
            let entry = ApiKeyEntry {
                key_id: format!("key-{}", i),
                provider: "anthropic".to_string(),
                api_key: format!("sk-test-{}", i),
                api_url: None,
                label: Some(format!("Key {}", i)),
                is_active: true,
                rate_limited_until: None,
                active_models: None,
                is_free_tier: false,
            };
            pool.add_global_key(entry).await?;
        }

        // Mark keys 1 and 2 as rate limited
        let future = Utc::now() + chrono::Duration::hours(1);
        pool.mark_rate_limited("key-1", future).await;
        pool.mark_rate_limited("key-2", future).await;

        // Only key-3 should be returned
        let key = pool
            .get_available_key("anthropic", "any-model", "tenant-x")
            .await;
        assert!(key.is_some(), "Should return the available key");
        assert_eq!(key.map(|k| k.key_id), Some("key-3".to_string()));

        Ok(())
    }

    #[tokio::test]
    async fn test_tenant_override_priority() -> anyhow::Result<()> {
        let pool = KeyPool::new(Arc::new(NoopPersistor));

        // Global key
        pool.add_global_key(ApiKeyEntry {
            key_id: "global-1".to_string(),
            provider: "openai".to_string(),
            api_key: "sk-global".to_string(),
            api_url: None,
            label: None,
            is_active: true,
            rate_limited_until: None,
            active_models: None,
            is_free_tier: false,
        })
        .await?;

        // Tenant override
        pool.add_tenant_key(
            "tenant-a",
            ApiKeyEntry {
                key_id: "tenant-a-1".to_string(),
                provider: "openai".to_string(),
                api_key: "sk-tenant".to_string(),
                api_url: None,
                label: None,
                is_active: true,
                rate_limited_until: None,
                active_models: None,
                is_free_tier: false,
            },
        )
        .await?;

        let key = pool
            .get_available_key("openai", "any-model", "tenant-a")
            .await;
        assert!(key.is_some());
        assert_eq!(
            key.map(|k| k.key_id),
            Some("tenant-a-1".to_string()),
            "Tenant key should take priority"
        );

        Ok(())
    }

    #[tokio::test]
    async fn test_groq_prefix_mismatch_resolved() -> anyhow::Result<()> {
        // Reproduces the production bug: catalog model_id = "groq/llama-3.3-70b-versatile"
        // but Groq's /v1/models returns "llama-3.3-70b-versatile" (no prefix).
        // The stored active_models should still match via model_id_matches().
        let pool = KeyPool::new(Arc::new(NoopPersistor));

        pool.add_global_key(ApiKeyEntry {
            key_id: "groq-key".to_string(),
            provider: "groq".to_string(),
            api_key: "gsk_test".to_string(),
            api_url: None,
            label: None,
            is_active: true,
            rate_limited_until: None,
            // Groq API returns bare IDs without the "groq/" prefix
            active_models: Some(vec![
                "llama-3.3-70b-versatile".to_string(),
                "mixtral-8x7b-32768".to_string(),
            ]),
            is_free_tier: false,
        })
        .await?;

        // Catalog uses "groq/llama-3.3-70b-versatile" — must still find a key
        assert!(
            pool.has_key_for_model("groq", "groq/llama-3.3-70b-versatile")
                .await,
            "Prefixed catalog model_id should match bare stored active_model"
        );
        assert!(
            pool.get_available_key("groq", "groq/llama-3.3-70b-versatile", "default")
                .await
                .is_some(),
            "get_available_key should resolve the key despite prefix mismatch"
        );
        // A model NOT in the list should still be rejected
        assert!(
            !pool.has_key_for_model("groq", "groq/unknown-model").await,
            "Model not in active_models should be rejected"
        );

        Ok(())
    }

    #[tokio::test]
    async fn test_groq_2026_models_matching() -> anyhow::Result<()> {
        let pool = KeyPool::new(Arc::new(NoopPersistor));

        pool.add_global_key(ApiKeyEntry {
            key_id: "groq-key-2026".to_string(),
            provider: "groq".to_string(),
            api_key: "gsk_test".to_string(),
            api_url: None,
            label: None,
            is_active: true,
            rate_limited_until: None,
            active_models: Some(vec![
                "gpt-oss-120b".to_string(),
                "gpt-oss-20b".to_string(),
                "qwen/qwen3.8-27b".to_string(),
            ]),
            is_free_tier: true,
        })
        .await?;

        // 1. Matches groq/gpt-oss-120b
        assert!(pool.has_key_for_model("groq", "groq/gpt-oss-120b").await);
        // 2. Matches bare gpt-oss-120b
        assert!(pool.has_key_for_model("groq", "gpt-oss-120b").await);
        // 3. Matches groq/gpt-oss-20b
        assert!(pool.has_key_for_model("groq", "groq/gpt-oss-20b").await);
        // 4. Matches qwen/qwen3.8-27b verbatim
        assert!(pool.has_key_for_model("groq", "qwen/qwen3.8-27b").await);
        // 5. Matches nested groq/qwen/qwen3.8-27b
        assert!(
            pool.has_key_for_model("groq", "groq/qwen/qwen3.8-27b")
                .await
        );

        Ok(())
    }

    /// CORE-320: count_available_free_keys must count exactly the free-tier
    /// keys usable by the tenant (own + global), skipping paid, inactive and
    /// rate-limited ones — the router scales free-tier RPM/RPD by this count.
    #[tokio::test]
    async fn test_count_available_free_keys() -> anyhow::Result<()> {
        let pool = KeyPool::new(Arc::new(NoopPersistor));

        let make_key = |id: &str, free: bool| ApiKeyEntry {
            key_id: id.to_string(),
            provider: "gemini".to_string(),
            api_key: format!("AIza-{}", id),
            api_url: None,
            label: None,
            is_active: true,
            rate_limited_until: None,
            active_models: None,
            is_free_tier: free,
        };

        pool.add_global_key(make_key("free-1", true)).await?;
        pool.add_global_key(make_key("free-2", true)).await?;
        pool.add_global_key(make_key("paid-1", false)).await?;
        pool.add_tenant_key("tenant-a", make_key("tenant-free", true))
            .await?;

        assert_eq!(
            pool.count_available_free_keys("gemini", "gemini-2.5-flash", "tenant-a")
                .await,
            3,
            "tenant sees its own free key plus the two global ones"
        );
        assert_eq!(
            pool.count_available_free_keys("gemini", "gemini-2.5-flash", "default")
                .await,
            2,
            "other tenants only see the global free keys"
        );

        // A rate-limited free key must stop counting until the limit expires.
        pool.mark_rate_limited("free-1", Utc::now() + chrono::Duration::hours(1))
            .await;
        assert_eq!(
            pool.count_available_free_keys("gemini", "gemini-2.5-flash", "default")
                .await,
            1
        );

        // Different provider → zero.
        assert_eq!(
            pool.count_available_free_keys("openai", "gpt-4o", "default")
                .await,
            0
        );
        Ok(())
    }

    #[tokio::test]
    async fn test_export_import_encrypted() -> anyhow::Result<()> {
        let pool = KeyPool::new(Arc::new(NoopPersistor));

        pool.add_global_key(ApiKeyEntry {
            key_id: "global-1".to_string(),
            provider: "openai".to_string(),
            api_key: "sk-global".to_string(),
            api_url: None,
            label: Some("Global Key".to_string()),
            is_active: true,
            rate_limited_until: Some(Utc::now() + chrono::Duration::hours(1)),
            active_models: None,
            is_free_tier: false,
        })
        .await?;

        let password = "super_secure_password";
        let backup = pool.export_keys_encrypted(None, password).await?;

        // Verify the export format
        assert!(!backup.salt.is_empty());
        assert!(!backup.nonce.is_empty());
        assert!(!backup.ciphertext.is_empty());

        // Create a new empty pool
        let pool2 = KeyPool::new(Arc::new(NoopPersistor));

        // Decryption with incorrect password should fail
        let bad_import = pool2
            .import_keys_encrypted(None, "wrong_password", backup.clone())
            .await;
        assert!(
            bad_import.is_err(),
            "Decryption with wrong password must fail"
        );

        // Decryption with correct password should succeed
        let count = pool2.import_keys_encrypted(None, password, backup).await?;
        assert_eq!(count, 1);

        // Verify imported keys
        let imported = pool2.list_global_keys_unredacted().await;
        assert_eq!(imported.len(), 1);
        let key = &imported[0];
        assert_eq!(key.key_id, "global-1");
        assert_eq!(key.api_key, "sk-global");
        // State fields like cooldowns/rate limit until should be stripped (None)
        assert!(
            key.rate_limited_until.is_none(),
            "Rate limited until should be stripped in export"
        );

        Ok(())
    }

    #[tokio::test]
    async fn test_tenant_key_does_not_leak_to_other_tenant() -> anyhow::Result<()> {
        let pool = KeyPool::new(Arc::new(NoopPersistor));

        pool.add_tenant_key(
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

        assert!(
            pool.has_key_for_model_for_tenant("openai", "openai/gpt-4o", "alice")
                .await
        );
        assert!(
            pool.has_paid_key_for_tenant("openai", "openai/gpt-4o", "alice")
                .await
        );
        assert!(
            !pool
                .has_key_for_model_for_tenant("openai", "openai/gpt-4o", "bob")
                .await,
            "Alice's private key must not appear available to Bob"
        );
        assert!(
            !pool
                .has_paid_key_for_tenant("openai", "openai/gpt-4o", "bob")
                .await,
            "Alice's paid key must not promote paid-only models for Bob"
        );
        assert!(
            pool.is_key_available_for_tenant("alice-openai", "alice")
                .await
        );
        assert!(
            !pool
                .is_key_available_for_tenant("alice-openai", "bob")
                .await
        );
        Ok(())
    }

    #[tokio::test]
    async fn test_openrouter_fallback_for_prefixed_cloud_models() -> anyhow::Result<()> {
        let pool = KeyPool::new(Arc::new(NoopPersistor));

        pool.add_tenant_key(
            "alice",
            ApiKeyEntry {
                key_id: "alice-or".to_string(),
                provider: "openrouter".to_string(),
                api_key: "sk-or-v1-test".to_string(),
                api_url: None,
                label: None,
                is_active: true,
                rate_limited_until: None,
                active_models: None,
                is_free_tier: false,
            },
        )
        .await?;

        assert!(
            pool.has_key_for_model_for_tenant("anthropic", "anthropic/claude-sonnet-4-6", "alice")
                .await
        );
        let resolved = pool
            .get_available_key("anthropic", "anthropic/claude-sonnet-4-6", "alice")
            .await
            .expect("OpenRouter hub key must resolve for anthropic/claude-sonnet-4-6");
        assert_eq!(resolved.provider, "openrouter");
        assert_eq!(resolved.key_id, "alice-or");

        // Bare Gemini models without org/ prefix must NOT falsely route via OpenRouter
        assert!(
            !pool
                .has_key_for_model_for_tenant("gemini", "gemini-3.6-flash", "alice")
                .await
        );
        Ok(())
    }

    #[tokio::test]
    async fn test_purge_tenant_keys_isolates_other_tenants_and_global() -> anyhow::Result<()> {
        let pool = KeyPool::new(Arc::new(NoopPersistor));

        pool.add_global_key(ApiKeyEntry {
            key_id: "global-1".to_string(),
            provider: "openai".to_string(),
            api_key: "sk-global".to_string(),
            api_url: None,
            label: None,
            is_active: true,
            rate_limited_until: None,
            active_models: None,
            is_free_tier: false,
        })
        .await?;

        pool.add_tenant_key(
            "alice",
            ApiKeyEntry {
                key_id: "alice-1".to_string(),
                provider: "anthropic".to_string(),
                api_key: "sk-ant-alice".to_string(),
                api_url: None,
                label: None,
                is_active: true,
                rate_limited_until: None,
                active_models: None,
                is_free_tier: false,
            },
        )
        .await?;

        pool.add_tenant_key(
            "bob",
            ApiKeyEntry {
                key_id: "bob-1".to_string(),
                provider: "groq".to_string(),
                api_key: "gsk-bob".to_string(),
                api_url: None,
                label: None,
                is_active: true,
                rate_limited_until: None,
                active_models: None,
                is_free_tier: true,
            },
        )
        .await?;

        let removed = pool.purge_tenant_keys("alice").await?;
        assert_eq!(removed, 1);
        assert!(pool.list_tenant_keys("alice").await.is_empty());
        assert_eq!(pool.list_tenant_keys("bob").await.len(), 1);
        assert_eq!(pool.list_global_keys().await.len(), 1);
        Ok(())
    }

    #[tokio::test]
    async fn test_byok_tenant_isolation() {
        let pool = KeyPool::new(Arc::new(NoopPersistor));

        pool.add_tenant_key(
            "alice",
            ApiKeyEntry {
                key_id: "alice-key".to_string(),
                provider: "openai".to_string(),
                api_key: "sk-alice-secret".to_string(),
                api_url: None,
                label: Some("alice".to_string()),
                is_active: true,
                rate_limited_until: None,
                active_models: None,
                is_free_tier: true,
            },
        )
        .await
        .unwrap();

        assert!(pool.list_tenant_keys("bob").await.is_empty());
        assert!(pool
            .get_available_key("openai", "gpt-4o", "bob")
            .await
            .is_none());
        let key = pool
            .get_available_key("openai", "gpt-4o", "alice")
            .await
            .unwrap();
        assert_eq!(key.key_id, "alice-key");
        assert!(pool.list_global_keys().await.is_empty());
    }

    struct MemoryPersistor {
        pcbs: tokio::sync::Mutex<std::collections::HashMap<String, PCB>>,
    }

    #[async_trait::async_trait]
    impl StatePersistor for MemoryPersistor {
        async fn save_pcb(&self, pcb: &PCB) -> Result<()> {
            self.pcbs.lock().await.insert(pcb.pid.clone(), pcb.clone());
            Ok(())
        }
        async fn delete_pcb(&self, pid: &str) -> Result<()> {
            self.pcbs.lock().await.remove(pid);
            Ok(())
        }
        async fn load_all_pcbs(&self) -> Result<Vec<PCB>> {
            Ok(self.pcbs.lock().await.values().cloned().collect())
        }
        async fn flush(&self) -> Result<()> {
            Ok(())
        }
        async fn get_voice_profile(&self, _tenant_id: &str) -> Result<Option<VoiceProfile>> {
            Ok(None)
        }
        async fn update_voice_profile(&self, _profile: VoiceProfile) -> Result<()> {
            Ok(())
        }
        async fn save_voice_fingerprint(
            &self,
            _tenant_id: &str,
            _fingerprint: &[f32],
            _threshold: f32,
        ) -> Result<()> {
            Ok(())
        }
        async fn get_voice_fingerprint(&self, _tenant_id: &str) -> Result<Option<(Vec<f32>, f32)>> {
            Ok(None)
        }
        async fn delete_voice_fingerprint(&self, _tenant_id: &str) -> Result<()> {
            Ok(())
        }
    }

    #[tokio::test]
    async fn test_add_global_key_deduplicates_persisted_rows() -> anyhow::Result<()> {
        let store = Arc::new(MemoryPersistor {
            pcbs: tokio::sync::Mutex::new(std::collections::HashMap::new()),
        });
        let pool = KeyPool::new(store.clone());

        pool.add_global_key(ApiKeyEntry {
            key_id: "id-first".to_string(),
            provider: "openrouter".to_string(),
            api_key: "sk-or-same".to_string(),
            api_url: Some("https://openrouter.ai/api/v1".to_string()),
            label: Some("Env (openrouter) #1".to_string()),
            is_active: true,
            rate_limited_until: None,
            active_models: None,
            is_free_tier: true,
        })
        .await?;

        pool.add_global_key(ApiKeyEntry {
            key_id: "id-second".to_string(),
            provider: "openrouter".to_string(),
            api_key: "sk-or-same".to_string(),
            api_url: Some("https://openrouter.ai/api/v1".to_string()),
            label: Some("Env (openrouter) #1 updated".to_string()),
            is_active: true,
            rate_limited_until: None,
            active_models: None,
            is_free_tier: true,
        })
        .await?;

        let keys = pool.list_global_keys().await;
        assert_eq!(keys.len(), 1);
        assert_eq!(keys[0].key_id, "id-first");
        assert_eq!(store.pcbs.lock().await.len(), 1);

        // Simulate legacy duplicate rows already saved in SQLite and ensure load() prunes them.
        let mut dup_pcb = store
            .pcbs
            .lock()
            .await
            .get("keypool:global:id-first")
            .cloned()
            .expect("persisted row exists");
        dup_pcb.pid = "keypool:global:id-legacy-dup".to_string();
        store.save_pcb(&dup_pcb).await?;
        assert_eq!(store.pcbs.lock().await.len(), 2);

        let reloaded = KeyPool::new(store.clone());
        reloaded.load().await?;
        assert_eq!(reloaded.list_global_keys().await.len(), 1);
        assert_eq!(store.pcbs.lock().await.len(), 1);
        Ok(())
    }
}
