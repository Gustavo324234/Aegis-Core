use super::config_voice::resolve_tenant_assistant_name;
use super::{is_daemon_request, record_daemon_heartbeat, MAX_ENROLL_B64_BYTES};
use crate::{citadel::CitadelAuthenticated, error::AegisHttpError, state::AppState};
use ank_core::enclave::TenantDB;
use ank_core::speaker_id::{
    match_and_strip_custom_wake_phrase, resample_pcm16_mono, verify_multi, DEFAULT_THRESHOLD,
};
use axum::{extract::State, http::HeaderMap, Json};
use base64::Engine as _;
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Deserialize)]
pub struct UtteranceBody {
    #[serde(default)]
    pub pcm_b64: Option<String>,
    #[serde(default)]
    pub audio_b64: Option<String>,
    #[serde(default)]
    pub mime_type: Option<String>,
    #[serde(default)]
    pub sample_rate: Option<u32>,
    #[serde(default)]
    pub mode: Option<String>,
    #[serde(default)]
    pub lang: Option<String>,
}

pub(super) async fn process_utterance(
    State(state): State<AppState>,
    headers: HeaderMap,
    auth: CitadelAuthenticated,
    Json(req): Json<UtteranceBody>,
) -> Result<Json<Value>, AegisHttpError> {
    if is_daemon_request(&headers) {
        record_daemon_heartbeat(&auth.tenant_id);
    }
    let mode = req.mode.as_deref().unwrap_or("direct");
    let pcm_16k = if let Some(ref b64) = req.pcm_b64 {
        if b64.len() > MAX_ENROLL_B64_BYTES {
            return Err(AegisHttpError::BadRequest(
                "PCM payload exceeds 8 MiB limit".to_string(),
            ));
        }
        let raw = base64::engine::general_purpose::STANDARD
            .decode(b64)
            .map_err(|e| AegisHttpError::BadRequest(format!("Invalid base64 PCM: {}", e)))?;
        let src_rate = req.sample_rate.unwrap_or(16_000).clamp(8_000, 96_000);
        Some(resample_pcm16_mono(&raw, src_rate, 16_000))
    } else {
        None
    };

    let encoded_audio = if let Some(ref b64) = req.audio_b64 {
        if b64.len() > MAX_ENROLL_B64_BYTES {
            return Err(AegisHttpError::BadRequest(
                "Audio payload exceeds 8 MiB limit".to_string(),
            ));
        }
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(b64)
            .map_err(|e| AegisHttpError::BadRequest(format!("Invalid base64 audio: {}", e)))?;
        let mime = req
            .mime_type
            .clone()
            .unwrap_or_else(|| "audio/m4a".to_string());
        let ext = if mime.contains("webm") {
            "audio.webm"
        } else if mime.contains("wav") {
            "audio.wav"
        } else if mime.contains("ogg") {
            "audio.ogg"
        } else {
            "audio.m4a"
        };
        Some((bytes, ext.to_string(), mime))
    } else {
        None
    };

    if pcm_16k.is_none() && encoded_audio.is_none() {
        return Err(AegisHttpError::BadRequest(
            "Se requiere pcm_b64 o audio_b64.".to_string(),
        ));
    }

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

    if mode == "wakeword" && !always_on_enabled {
        return Ok(Json(json!({
            "accepted": false,
            "reason": "always_on_disabled",
            "wake_only": false,
            "command": "",
            "transcript": "",
        })));
    }

    let agent_name = resolve_tenant_assistant_name(&auth.tenant_id, &auth.session_key_hash).await;

    // Step 1: Fast zero-token local speaker biometrics gate when PCM & profiles are present.
    let (matched_speaker, score, threshold) = if !profiles.is_empty() {
        if let Some(ref pcm) = pcm_16k {
            let (accepted, matched_label, score, thresh) = verify_multi(pcm, &profiles);
            let short_wake_clip = mode == "wakeword" && pcm.len() < 16_000 * 2 * 22 / 10;
            let allowed = if short_wake_clip {
                accepted || score >= (thresh - 0.14).max(0.55)
            } else {
                accepted
            };
            if gate_enabled && !allowed {
                return Ok(Json(json!({
                    "accepted": false,
                    "reason": "speaker_mismatch",
                    "matched_speaker": serde_json::Value::Null,
                    "score": score,
                    "threshold": thresh,
                    "wake_only": false,
                    "command": "",
                    "transcript": "",
                    "agent_name": agent_name,
                })));
            }
            (matched_label, score, thresh)
        } else if gate_enabled {
            return Ok(Json(json!({
                "accepted": false,
                "reason": "speaker_verification_required",
                "matched_speaker": serde_json::Value::Null,
                "score": 0.0,
                "threshold": DEFAULT_THRESHOLD,
                "wake_only": false,
                "command": "",
                "transcript": "",
                "agent_name": agent_name,
            })));
        } else {
            (None, 1.0, DEFAULT_THRESHOLD)
        }
    } else {
        (None, 1.0, DEFAULT_THRESHOLD)
    };

    // Step 2: Zero-config Groq Whisper Turbo (with multi-key rotation & 429 cooldown) + Whisper Local fallback.
    let keypool_groq_keys = {
        let router = state.router.read().await;
        router
            .key_pool_ref()
            .get_all_keys_for_provider("groq", &auth.tenant_id)
            .await
    };

    let (transcript, stt_engine) = match state
        .siren_router
        .transcribe_with_fallback_keys(
            &auth.tenant_id,
            pcm_16k,
            encoded_audio,
            keypool_groq_keys,
            req.lang.as_deref(),
        )
        .await
    {
        Ok(res) => res,
        Err(e) if e.to_string().contains("STT_RATE_LIMITED") => {
            return Ok(Json(json!({
                "accepted": false,
                "reason": "stt_rate_limited",
                "retry_after_secs": 300,
                "wake_only": false,
                "command": "",
                "transcript": "",
                "agent_name": agent_name,
            })));
        }
        Err(e) => return Err(AegisHttpError::BadRequest(e.to_string())),
    };

    tracing::info!(
        tenant = %auth.tenant_id,
        mode = %mode,
        engine = %stt_engine,
        transcript_len = transcript.len(),
        "Siren utterance transcribed"
    );

    if transcript.trim().is_empty() {
        return Ok(Json(json!({
            "accepted": false,
            "reason": "empty_speech",
            "matched_speaker": matched_speaker,
            "score": score,
            "threshold": threshold,
            "wake_only": false,
            "command": "",
            "transcript": "",
            "stt_engine": stt_engine,
            "agent_name": agent_name,
        })));
    }

    // Step 3: Dynamic wake-word check when in "wakeword" standby.
    if mode == "wakeword" {
        let wm =
            match_and_strip_custom_wake_phrase(&transcript, &agent_name, custom_wake.as_deref());
        return Ok(Json(json!({
            "accepted": wm.matched,
            "reason": if wm.matched { "ok" } else { "no_wake_phrase" },
            "wake_only": wm.wake_only,
            "command": wm.command,
            "matched_phrase": wm.matched_phrase,
            "transcript": transcript,
            "matched_speaker": matched_speaker,
            "score": score,
            "threshold": threshold,
            "stt_engine": stt_engine,
            "agent_name": agent_name,
        })));
    }

    Ok(Json(json!({
        "accepted": true,
        "reason": "ok",
        "wake_only": false,
        "command": transcript.clone(),
        "transcript": transcript,
        "matched_speaker": matched_speaker,
        "score": score,
        "threshold": threshold,
        "stt_engine": stt_engine,
        "agent_name": agent_name,
    })))
}
