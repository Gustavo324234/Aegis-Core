use ank_core::agents::ownership::FileOwnershipRegistry;
use ank_core::chal::autocorrect::redact_secrets;
use ank_core::chal::{
    apply_agent_loop_guards, compact_context_deterministically, send_max_iterations_guard,
    AgentLoopGuard, AgentLoopGuardConfig, ChatMessage, ChatRole, FunctionCallRecord,
    ToolCallRecord,
};
use ank_core::executor::command::{
    parse_and_validate, run_command, DEFAULT_ALLOWED_PROGRAMS, DEFAULT_MAX_OUTPUT_BYTES,
};
use ank_core::pcb::{ChatComplexity, ModelPreference, TaskType, PCB};
use ank_core::router::catalog::{ModelCatalog, ModelProfile};
use ank_core::router::key_pool::{ApiKeyEntry, KeyPool};
use ank_core::router::CognitiveRouter;
use ank_core::scheduler::persistence::{StatePersistor, VoiceProfile};
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;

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
    async fn get_voice_profile(&self, _: &str) -> anyhow::Result<Option<VoiceProfile>> {
        Ok(None)
    }
    async fn update_voice_profile(&self, _: VoiceProfile) -> anyhow::Result<()> {
        Ok(())
    }
    async fn save_voice_fingerprint(&self, _: &str, _: &[f32], _: f32) -> anyhow::Result<()> {
        Ok(())
    }
    async fn get_voice_fingerprint(&self, _: &str) -> anyhow::Result<Option<(Vec<f32>, f32)>> {
        Ok(None)
    }
    async fn delete_voice_fingerprint(&self, _: &str) -> anyhow::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn eval_safe_command_executor() {
    let dir = std::env::temp_dir().join(format!("aegis_eval_cmd_{}", uuid::Uuid::new_v4()));
    let _ = std::fs::create_dir_all(&dir);

    let argv = parse_and_validate("echo eval-ok", DEFAULT_ALLOWED_PROGRAMS)
        .expect("allowlisted echo must parse and validate");
    let ok = run_command(
        &argv,
        &dir,
        &dir,
        DEFAULT_ALLOWED_PROGRAMS,
        Duration::from_secs(5),
        DEFAULT_MAX_OUTPUT_BYTES,
        &[],
    )
    .await
    .expect("allowlisted builtin echo must succeed");
    assert!(ok.stdout.contains("eval-ok"));

    assert!(parse_and_validate("echo a && echo b", DEFAULT_ALLOWED_PROGRAMS).is_err());
    assert!(parse_and_validate("echo a; echo b", DEFAULT_ALLOWED_PROGRAMS).is_err());
    assert!(parse_and_validate("echo a | cat", DEFAULT_ALLOWED_PROGRAMS).is_err());
    assert!(parse_and_validate("curl https://example.com", DEFAULT_ALLOWED_PROGRAMS).is_err());

    let _ = std::fs::remove_dir_all(&dir);
    println!(
        "{}",
        json!({ "eval": "eval_safe_command_executor", "status": "pass" })
    );
}

#[tokio::test]
async fn eval_tool_capability_and_429_fallback() -> anyhow::Result<()> {
    let catalog = Arc::new(ModelCatalog::load_bundled_with_profile(
        ModelProfile::Hybrid,
    )?);
    let key_pool = Arc::new(KeyPool::new(Arc::new(NoopPersistor)));
    key_pool
        .add_global_key(ApiKeyEntry {
            key_id: "eval-anthropic".to_string(),
            provider: "anthropic".to_string(),
            api_key: "sk-ant-eval-dummy".to_string(),
            api_url: None,
            label: None,
            is_active: true,
            rate_limited_until: None,
            active_models: None,
            is_free_tier: false,
        })
        .await?;
    key_pool
        .add_global_key(ApiKeyEntry {
            key_id: "eval-openai".to_string(),
            provider: "openai".to_string(),
            api_key: "sk-eval-dummy".to_string(),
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
        "eval-tools".to_string(),
        5,
        "edit file and run test".to_string(),
    );
    pcb.task_type = TaskType::Code;
    pcb.model_pref = ModelPreference::HybridSmart;
    pcb.agent_id = Some(uuid::Uuid::new_v4());
    pcb.chat_complexity = ChatComplexity::Standard;

    let first = router.decide(&pcb).await?;
    assert!(first.supports_tools);

    let mut excluded = std::collections::HashSet::new();
    excluded.insert(first.model_id.clone());
    let fallback = router.decide_excluding(&pcb, &excluded).await?;
    assert!(fallback.supports_tools);
    assert_ne!(fallback.model_id, first.model_id);

    println!(
        "{}",
        json!({
            "eval": "eval_tool_capability_and_429_fallback",
            "status": "pass",
            "first": first.model_id,
            "fallback": fallback.model_id
        })
    );
    Ok(())
}

#[test]
fn eval_anti_loop_and_empty_reply_guards() {
    let tc = ToolCallRecord {
        id: "tc-1".to_string(),
        type_: "function".to_string(),
        function: FunctionCallRecord {
            name: "write_file".to_string(),
            arguments: "{\"path\":\"src/lib.rs\"}".to_string(),
        },
    };
    let mut guard = AgentLoopGuard::new(AgentLoopGuardConfig {
        max_iterations: 4,
        repeated_tool_limit: 2,
        empty_final_reply_limit: 1,
        no_progress_limit: 2,
    });
    assert!(guard
        .observe_tool_calls(std::slice::from_ref(&tc))
        .is_none());
    assert_eq!(
        guard.observe_tool_calls(std::slice::from_ref(&tc)),
        Some("repeated_tool_call")
    );

    let mut empty_guard = AgentLoopGuard::new(AgentLoopGuardConfig {
        max_iterations: 4,
        repeated_tool_limit: 3,
        empty_final_reply_limit: 1,
        no_progress_limit: 3,
    });
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    assert!(apply_agent_loop_guards(
        &mut empty_guard,
        &[],
        "",
        false,
        "eval-pid",
        0,
        &tx
    ));
    assert!(rx.try_recv().is_ok());

    send_max_iterations_guard(4, "eval-pid", &tx);
    assert!(rx.try_recv().is_ok());

    println!(
        "{}",
        json!({ "eval": "eval_anti_loop_and_empty_reply_guards", "status": "pass" })
    );
}

#[test]
fn eval_deterministic_context_compaction() {
    let mut messages = vec![
        ChatMessage {
            role: ChatRole::System,
            content: Some("system instructions".to_string()),
            ..Default::default()
        },
        ChatMessage {
            role: ChatRole::User,
            content: Some("keep this user request".to_string()),
            ..Default::default()
        },
        ChatMessage {
            role: ChatRole::Tool,
            content: Some("x".repeat(2_000)),
            ..Default::default()
        },
        ChatMessage {
            role: ChatRole::User,
            content: Some("latest user turn".to_string()),
            ..Default::default()
        },
    ];

    let report = compact_context_deterministically(&mut messages, 120);
    assert!(report.compacted);
    assert!(report.after_tokens < report.before_tokens);
    assert_eq!(
        messages.first().and_then(|m| m.content.as_deref()),
        Some("system instructions")
    );
    assert_eq!(
        messages.last().and_then(|m| m.content.as_deref()),
        Some("latest user turn")
    );

    let mut tiny = vec![ChatMessage {
        role: ChatRole::User,
        content: Some("hi".to_string()),
        ..Default::default()
    }];
    let no_change = compact_context_deterministically(&mut tiny, 1);
    assert!(!no_change.compacted);

    println!(
        "{}",
        json!({
            "eval": "eval_deterministic_context_compaction",
            "status": "pass",
            "before_tokens": report.before_tokens,
            "after_tokens": report.after_tokens
        })
    );
}

#[test]
fn eval_parallel_file_ownership_conflict_and_release() {
    let reg = FileOwnershipRegistry::new();
    assert!(reg.claim("agent-a", "src/main.rs").is_ok());
    let conflict = reg.claim("agent-b", "src/main.rs");
    assert!(conflict.is_err());
    if let Err(c) = conflict {
        assert_eq!(c.owner, "agent-a");
        assert_eq!(c.requester, "agent-b");
    }

    reg.release_all("agent-a");
    assert!(reg.claim("agent-b", "src/main.rs").is_ok());

    println!(
        "{}",
        json!({ "eval": "eval_parallel_file_ownership_conflict_and_release", "status": "pass" })
    );
}

#[test]
fn eval_centralized_secret_redaction() {
    let samples = [
        "sk-123456789012345678901234567890123456789012345678",
        "gsk_1234567890abcdefghij",
        "setup_token=abc123",
        "cst_Ab9_x-",
        "Bearer eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.test",
    ];
    for s in samples {
        let out = redact_secrets(s);
        assert!(
            out.contains("REDACTED"),
            "expected redaction for {s}, got {out}"
        );
    }
    println!(
        "{}",
        json!({ "eval": "eval_centralized_secret_redaction", "status": "pass" })
    );
}
