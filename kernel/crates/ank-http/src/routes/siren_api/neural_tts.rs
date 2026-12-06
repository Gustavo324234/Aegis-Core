use crate::{citadel::CitadelAuthenticated, error::AegisHttpError, state::AppState};
use ank_core::chal::drivers::siren::edge_tts::{
    is_valid_edge_voice_id, resolve_default_edge_voice, EdgeTtsClient, NEURAL_VOICES,
};
use ank_core::chal::drivers::ElevenLabsDriver;
use axum::{
    extract::State,
    http::{header, HeaderName, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};

pub(super) async fn list_siren_voices(_auth: CitadelAuthenticated) -> Json<Value> {
    Json(json!({
        "voices": [
            { "id": "aura-asteria-en", "name": "Asteria (EN)", "provider": "voxtral" },
            { "id": "aura-luna-en", "name": "Luna (EN)", "provider": "voxtral" },
            { "id": "mock-voice", "name": "Mock Voice", "provider": "mock" },
            { "id": "21m00Tcm4TlvDq8ikWAM", "name": "Rachel (EN)", "provider": "elevenlabs" },
            { "id": "AZnzlk1XvdvUeBnXmlld", "name": "Domi (EN)", "provider": "elevenlabs" },
            { "id": "EXAVITQu4vr4xnSDxMaL", "name": "Bella (EN)", "provider": "elevenlabs" },
            { "id": "ErXwobaYiN019PkySvjV", "name": "Antoni (EN)", "provider": "elevenlabs" },
            { "id": "MF3mGyEYCl7XYWbV9V6O", "name": "Elli (EN)", "provider": "elevenlabs" },
            { "id": "TxGEqnHWrfWFTfGW9XjX", "name": "Josh (EN)", "provider": "elevenlabs" },
            { "id": "pNInz6obpgDQGcFmaJgB", "name": "Adam (EN)", "provider": "elevenlabs" }
        ]
    }))
}

#[derive(Deserialize)]
pub struct NeuralTtsBody {
    pub text: String,
    #[serde(default)]
    pub voice: Option<String>,
    #[serde(default)]
    pub gender: Option<String>,
    #[serde(default)]
    pub lang: Option<String>,
    #[serde(default)]
    pub rate: Option<f32>,
    #[serde(default)]
    pub pitch: Option<f32>,
}

pub(super) const MAX_NEURAL_TTS_CHARS: usize = 2500;

pub(super) fn validate_neural_tts_text(raw: &str) -> Result<String, AegisHttpError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(AegisHttpError::BadRequest(
            "El texto para sintetizar no puede estar vacío.".to_string(),
        ));
    }
    if trimmed.chars().count() > MAX_NEURAL_TTS_CHARS {
        return Err(AegisHttpError::BadRequest(format!(
            "El texto supera el límite de {} caracteres.",
            MAX_NEURAL_TTS_CHARS
        )));
    }
    Ok(trimmed.to_string())
}

pub(super) fn normalize_edge_voice_override(raw: Option<&str>) -> Option<String> {
    let candidate = raw
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.strip_prefix("neural:").unwrap_or(s).trim())?;
    if is_valid_edge_voice_id(candidate) {
        Some(candidate.to_string())
    } else {
        None
    }
}

pub(super) fn build_neural_voices_payload(has_elevenlabs: bool) -> Value {
    json!({
        "engine": if has_elevenlabs { "elevenlabs" } else { "edge-neural" },
        "voices": NEURAL_VOICES,
    })
}

pub(super) async fn list_neural_voices(
    State(state): State<AppState>,
    auth: CitadelAuthenticated,
) -> Json<Value> {
    let profile = state
        .persistence
        .get_voice_profile(&auth.tenant_id)
        .await
        .ok()
        .flatten();
    let has_elevenlabs = profile
        .as_ref()
        .filter(|p| p.engine_id == "elevenlabs")
        .and_then(|p| serde_json::from_str::<Value>(&p.settings_json).ok())
        .and_then(|v| v["api_key"].as_str().map(|s| !s.trim().is_empty()))
        .unwrap_or(false);
    Json(build_neural_voices_payload(has_elevenlabs))
}

pub(super) async fn synthesize_neural_tts(
    State(state): State<AppState>,
    auth: CitadelAuthenticated,
    Json(req): Json<NeuralTtsBody>,
) -> Result<Response, AegisHttpError> {
    let text = validate_neural_tts_text(&req.text)?;
    let explicit_edge_voice = normalize_edge_voice_override(req.voice.as_deref());

    if explicit_edge_voice.is_none() {
        if let Ok(Some(profile)) = state.persistence.get_voice_profile(&auth.tenant_id).await {
            if profile.engine_id == "elevenlabs" {
                let api_key = serde_json::from_str::<Value>(&profile.settings_json)
                    .ok()
                    .and_then(|v| v["api_key"].as_str().map(|s| s.trim().to_string()))
                    .unwrap_or_default();
                if !api_key.is_empty() {
                    if let Ok(driver) = ElevenLabsDriver::new(api_key, profile.voice_id.clone()) {
                        match driver.synthesize_mp3(&text).await {
                            Ok(mp3) if !mp3.is_empty() => {
                                return Ok((
                                    StatusCode::OK,
                                    [
                                        (
                                            header::CONTENT_TYPE,
                                            HeaderValue::from_static("audio/mpeg"),
                                        ),
                                        (
                                            header::CACHE_CONTROL,
                                            HeaderValue::from_static("no-store"),
                                        ),
                                        (
                                            HeaderName::from_static("x-aegis-tts-engine"),
                                            HeaderValue::from_static("elevenlabs"),
                                        ),
                                    ],
                                    mp3,
                                )
                                    .into_response());
                            }
                            Ok(_) => {
                                tracing::warn!("ElevenLabs returned empty MP3; falling back to Edge Neural TTS.");
                            }
                            Err(e) => {
                                tracing::warn!(
                                    "ElevenLabs MP3 failed ({}); falling back to Edge Neural TTS.",
                                    e
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    let resolved_voice = explicit_edge_voice.unwrap_or_else(|| {
        resolve_default_edge_voice(
            req.lang.as_deref().unwrap_or("es-AR"),
            req.gender.as_deref().unwrap_or("female"),
        )
        .to_string()
    });
    let rate = req.rate.unwrap_or(1.0);
    let pitch = req.pitch.unwrap_or(1.0);

    let mp3 = EdgeTtsClient::synthesize_mp3(&text, &resolved_voice, rate, pitch)
        .await
        .map_err(|e| AegisHttpError::BadGateway(format!("Neural TTS error: {}", e)))?;

    let voice_hdr = HeaderValue::from_str(&resolved_voice)
        .unwrap_or_else(|_| HeaderValue::from_static("edge-neural"));
    Ok((
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, HeaderValue::from_static("audio/mpeg")),
            (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
            (
                HeaderName::from_static("x-aegis-tts-engine"),
                HeaderValue::from_static("edge-neural"),
            ),
            (HeaderName::from_static("x-aegis-tts-voice"), voice_hdr),
        ],
        mp3,
    )
        .into_response())
}
