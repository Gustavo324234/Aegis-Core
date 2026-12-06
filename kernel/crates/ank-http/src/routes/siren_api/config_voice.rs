use super::{
    is_daemon_connected, is_daemon_request, mask_secret, record_daemon_heartbeat,
    resolve_secret_input,
};
use crate::{citadel::CitadelAuthenticated, error::AegisHttpError, state::AppState};
use ank_core::chal::drivers::siren::whisper_local::is_safe_whisper_model_id;
use ank_core::enclave::TenantDB;
use ank_core::scheduler::persistence::VoiceProfile;
use axum::{extract::State, http::HeaderMap, Json};
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Deserialize)]
pub struct SirenConfigBody {
    pub provider: String,
    pub api_key: String,
    pub voice_id: String,
    #[serde(default)]
    pub stt_provider: String,
    #[serde(default)]
    pub stt_api_key: String,
}

pub(super) async fn get_siren_config(
    State(state): State<AppState>,
    auth: CitadelAuthenticated,
) -> Result<Json<Value>, AegisHttpError> {
    let (stt_available, active_model) = check_local_whisper_ready(&state.config.data_dir);

    let profile = state
        .persistence
        .get_voice_profile(&auth.tenant_id)
        .await
        .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!(e)))?;

    let keypool_groq_exists = {
        let router = state.router.read().await;
        router
            .key_pool_ref()
            .get_any_key_for_provider("groq", &auth.tenant_id)
            .await
            .is_some()
    };

    match profile {
        Some(p) => {
            let settings = serde_json::from_str::<serde_json::Value>(&p.settings_json).ok();
            let raw_api_key = settings
                .as_ref()
                .and_then(|v| v["api_key"].as_str())
                .unwrap_or_default();
            let stt_provider = settings
                .as_ref()
                .and_then(|v| v["stt_provider"].as_str().map(|s| s.to_string()))
                .unwrap_or_else(|| "browser".to_string());
            let raw_stt_api_key = settings
                .as_ref()
                .and_then(|v| v["stt_api_key"].as_str())
                .unwrap_or_default();
            let groq_key_detected = !raw_stt_api_key.is_empty() || keypool_groq_exists;
            Ok(Json(json!({
                "provider": p.engine_id,
                "voice_id": p.voice_id,
                "api_key": mask_secret(raw_api_key),
                "stt_provider": stt_provider,
                "stt_api_key": mask_secret(raw_stt_api_key),
                "configured": true,
                "stt_available": stt_available,
                "groq_key_detected": groq_key_detected,
                "stt_ready": stt_available || groq_key_detected,
                "active_model": active_model
            })))
        }
        None => Ok(Json(json!({
            "provider": "mock",
            "voice_id": "",
            "api_key": "",
            "stt_provider": "browser",
            "stt_api_key": "",
            "configured": false,
            "stt_available": stt_available,
            "groq_key_detected": keypool_groq_exists,
            "stt_ready": stt_available || keypool_groq_exists,
            "active_model": active_model
        }))),
    }
}

pub(super) async fn set_siren_config(
    State(state): State<AppState>,
    auth: CitadelAuthenticated,
    Json(req): Json<SirenConfigBody>,
) -> Result<Json<Value>, AegisHttpError> {
    let existing = state
        .persistence
        .get_voice_profile(&auth.tenant_id)
        .await
        .unwrap_or(None);

    let existing_settings = existing
        .as_ref()
        .and_then(|p| serde_json::from_str::<serde_json::Value>(&p.settings_json).ok());
    let existing_api_key = existing_settings
        .as_ref()
        .and_then(|v| v["api_key"].as_str())
        .unwrap_or_default();
    let existing_stt_api_key = existing_settings
        .as_ref()
        .and_then(|v| v["stt_api_key"].as_str())
        .unwrap_or_default();

    let resolved_api_key = resolve_secret_input(&req.api_key, existing_api_key);
    let resolved_stt_api_key = resolve_secret_input(&req.stt_api_key, existing_stt_api_key);

    let profile = VoiceProfile {
        tenant_id: auth.tenant_id.clone(),
        engine_id: req.provider,
        voice_id: req.voice_id,
        model_pref: existing
            .map(|p| p.model_pref)
            .unwrap_or_else(|| "HybridSmart".to_string()),
        settings_json: json!({
            "api_key": resolved_api_key,
            "stt_provider": req.stt_provider,
            "stt_api_key": resolved_stt_api_key
        })
        .to_string(),
    };

    state
        .persistence
        .update_voice_profile(profile)
        .await
        .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!(e)))?;

    Ok(Json(json!({
        "success": true,
        "message": "Siren config updated successfully."
    })))
}

#[derive(Deserialize)]
pub struct VoiceSettingsUpdateBody {
    #[serde(default)]
    pub wake_phrase: Option<String>,
    #[serde(default)]
    pub always_on_enabled: Option<bool>,
    #[serde(default)]
    pub gate_enabled: Option<bool>,
    #[serde(default)]
    pub groq_api_key: Option<String>,
}

fn check_local_whisper_ready(data_dir: &std::path::Path) -> (bool, Option<String>) {
    let models_dir = data_dir.join("models");
    let active_model_path = models_dir.join("active_model.txt");
    if let Ok(name) = std::fs::read_to_string(&active_model_path) {
        let name = name.trim().to_string();
        if is_safe_whisper_model_id(&name) {
            let model_file = models_dir.join(format!("ggml-{}.bin", name));
            return (model_file.exists(), Some(name));
        }
        return (false, None);
    }
    let legacy = models_dir.join("ggml-base.bin");
    if legacy.exists() {
        (true, Some("base".to_string()))
    } else {
        (false, None)
    }
}

pub(super) async fn resolve_tenant_assistant_name(
    tenant_id: &str,
    session_key_hash: &str,
) -> String {
    TenantDB::with_async(tenant_id.to_string(), session_key_hash.to_string(), |db| {
        let explicit = db.get_kv("assistant_name").ok().flatten();
        let persona = db.get_persona().ok().flatten();
        Ok((explicit, persona))
    })
    .await
    .ok()
    .and_then(|(explicit, persona)| {
        explicit
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .or_else(|| Some(crate::routes::persona_api::parse_agent_name(&persona)))
    })
    .unwrap_or_else(|| "Aegis".to_string())
}

pub(super) async fn build_voice_settings_payload(
    state: &AppState,
    auth: &CitadelAuthenticated,
) -> Result<Value, AegisHttpError> {
    let (profiles, gate_enabled, custom_wake, always_on_enabled) = TenantDB::with_async(
        auth.tenant_id.clone(),
        auth.session_key_hash.clone(),
        |db| {
            let voices = db.list_enrolled_voices()?;
            let gate = db.get_voice_gate_enabled()?;
            let wake = db.get_voice_wake_phrase()?;
            let always_on = db.get_voice_always_on_enabled()?;
            Ok((voices, gate, wake, always_on))
        },
    )
    .await
    .map_err(AegisHttpError::Internal)?;

    let agent_name = resolve_tenant_assistant_name(&auth.tenant_id, &auth.session_key_hash).await;
    let effective_wake_phrase = custom_wake
        .clone()
        .unwrap_or_else(|| format!("{} escuchame", agent_name));

    let (stt_available, _) = check_local_whisper_ready(&state.config.data_dir);
    let profile_groq_exists = state
        .persistence
        .get_voice_profile(&auth.tenant_id)
        .await
        .ok()
        .flatten()
        .and_then(|p| serde_json::from_str::<serde_json::Value>(&p.settings_json).ok())
        .and_then(|v| v["stt_api_key"].as_str().map(|s| !s.trim().is_empty()))
        .unwrap_or(false);
    let keypool_groq_exists = {
        let router = state.router.read().await;
        router
            .key_pool_ref()
            .get_any_key_for_provider("groq", &auth.tenant_id)
            .await
            .is_some()
    };
    let groq_key_detected = profile_groq_exists || keypool_groq_exists;

    let sanitized: Vec<Value> = profiles
        .into_iter()
        .map(|p| {
            json!({
                "id": p.id,
                "label": p.label,
                "threshold": p.threshold,
                "sample_count": p.sample_count,
                "created_at": p.created_at,
                "dims": p.fingerprint.len(),
            })
        })
        .collect();

    Ok(json!({
        "profiles": sanitized,
        "gate_enabled": gate_enabled,
        "agent_name": agent_name,
        "wake_phrase": effective_wake_phrase,
        "custom_wake_phrase": custom_wake.unwrap_or_default(),
        "always_on_enabled": always_on_enabled,
        "groq_key_detected": groq_key_detected,
        "stt_available": stt_available,
        "stt_ready": stt_available || groq_key_detected,
        "daemon_connected": is_daemon_connected(&auth.tenant_id),
    }))
}

pub(super) async fn get_voice_settings(
    State(state): State<AppState>,
    headers: HeaderMap,
    auth: CitadelAuthenticated,
) -> Result<Json<Value>, AegisHttpError> {
    if is_daemon_request(&headers) {
        record_daemon_heartbeat(&auth.tenant_id);
    }
    Ok(Json(build_voice_settings_payload(&state, &auth).await?))
}

pub(super) async fn update_voice_settings(
    State(state): State<AppState>,
    auth: CitadelAuthenticated,
    Json(req): Json<VoiceSettingsUpdateBody>,
) -> Result<Json<Value>, AegisHttpError> {
    if let Some(ref phrase) = req.wake_phrase {
        if phrase.trim().chars().count() > 60 {
            return Err(AegisHttpError::BadRequest(
                "La frase de activación no puede superar los 60 caracteres.".to_string(),
            ));
        }
    }

    let wake_opt = req.wake_phrase.map(|s| s.trim().to_string());
    let always_on_opt = req.always_on_enabled;
    let gate_opt = req.gate_enabled;

    TenantDB::with_async(
        auth.tenant_id.clone(),
        auth.session_key_hash.clone(),
        move |db| {
            if let Some(ref phrase) = wake_opt {
                db.set_voice_wake_phrase(phrase)?;
            }
            if let Some(enabled) = always_on_opt {
                db.set_voice_always_on_enabled(enabled)?;
            }
            if let Some(gate) = gate_opt {
                db.set_voice_gate_enabled(gate)?;
            }
            Ok(())
        },
    )
    .await
    .map_err(AegisHttpError::Internal)?;

    if let Some(ref raw_key) = req.groq_api_key {
        let trimmed_key = raw_key.trim();
        if !trimmed_key.is_empty() && !trimmed_key.starts_with("••••") {
            let existing = state
                .persistence
                .get_voice_profile(&auth.tenant_id)
                .await
                .unwrap_or(None);
            let existing_settings = existing
                .as_ref()
                .and_then(|p| serde_json::from_str::<serde_json::Value>(&p.settings_json).ok());
            let existing_api_key = existing_settings
                .as_ref()
                .and_then(|v| v["api_key"].as_str())
                .unwrap_or_default()
                .to_string();

            let profile = VoiceProfile {
                tenant_id: auth.tenant_id.clone(),
                engine_id: existing
                    .as_ref()
                    .map(|p| p.engine_id.clone())
                    .unwrap_or_else(|| "browser".to_string()),
                voice_id: existing
                    .as_ref()
                    .map(|p| p.voice_id.clone())
                    .unwrap_or_default(),
                model_pref: existing
                    .as_ref()
                    .map(|p| p.model_pref.clone())
                    .unwrap_or_else(|| "HybridSmart".to_string()),
                settings_json: json!({
                    "api_key": existing_api_key,
                    "stt_provider": "groq",
                    "stt_api_key": trimmed_key,
                })
                .to_string(),
            };
            state
                .persistence
                .update_voice_profile(profile)
                .await
                .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!(e)))?;
        }
    }

    Ok(Json(build_voice_settings_payload(&state, &auth).await?))
}
