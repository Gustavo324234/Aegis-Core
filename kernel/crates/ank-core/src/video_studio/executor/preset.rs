use crate::enclave::TenantDB;
use crate::video_studio::providers::{probe_provider_readiness, resolve_elevenlabs_key};
use crate::video_studio::store::load_config;

use super::VideoExecContext;

pub async fn resolve_auto_preset_and_voice(
    tenant_id: &str,
    session_key: &str,
    ctx: &VideoExecContext,
    prompt_lower: &str,
) -> (String, Option<String>) {
    if prompt_lower.contains("free_builtin") {
        return (
            "free_builtin".to_string(),
            Some("en-US-AndrewMultilingualNeural".to_string()),
        );
    }
    if prompt_lower.contains("gemini_studio") {
        return ("gemini_studio".to_string(), Some("Charon".to_string()));
    }
    if prompt_lower.contains("hybrid_pro") {
        return ("hybrid_pro".to_string(), None);
    }
    if prompt_lower.contains("local_ai") {
        return ("local_ai".to_string(), None);
    }
    if let Ok(db) = TenantDB::open(tenant_id, session_key) {
        let cfg = load_config(&db).unwrap_or_default();
        let has_el = resolve_elevenlabs_key(&db).is_some();
        let readiness = probe_provider_readiness(
            has_el,
            &cfg,
            tenant_id,
            &ctx.data_dir,
            ctx.key_pool.as_ref(),
        )
        .await;
        if readiness.has_gemini_key {
            return ("gemini_studio".to_string(), Some("Charon".to_string()));
        }
        if readiness.has_openai_key || readiness.has_elevenlabs_key || readiness.has_pexels_key {
            return ("hybrid_pro".to_string(), None);
        }
    }
    (
        "free_builtin".to_string(),
        Some("en-US-AndrewMultilingualNeural".to_string()),
    )
}

pub fn infer_voice_id_hint(raw_prompt: &str) -> Option<String> {
    let lower = raw_prompt.to_ascii_lowercase();
    for known in [
        "en-US-AndrewMultilingualNeural",
        "en-US-AvaMultilingualNeural",
        "en-US-BrianMultilingualNeural",
        "en-US-EmmaMultilingualNeural",
        "es-AR-ElenaNeural",
        "es-AR-TomasNeural",
        "es-MX-JorgeNeural",
        "es-MX-DaliaNeural",
        "es-ES-XimenaNeural",
        "es-ES-AlvaroNeural",
        "Charon",
        "Orus",
        "Fenrir",
        "Kore",
        "Aoede",
        "Puck",
    ] {
        if lower.contains(&known.to_ascii_lowercase()) {
            return Some(known.to_string());
        }
    }
    None
}
