use super::config_voice::build_voice_settings_payload;
use super::MAX_ENROLL_B64_BYTES;
use crate::{citadel::CitadelAuthenticated, error::AegisHttpError, state::AppState};
use ank_core::enclave::TenantDB;
use ank_core::speaker_id::{
    merge_enrollments, resample_pcm16_mono, verify_multi, EnrolledSpeakerProfile, DEFAULT_THRESHOLD,
};
use axum::{
    extract::{Path, State},
    Json,
};
use base64::Engine as _;
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Deserialize)]
pub struct EnrollBody {
    pub pcm_b64: String,
    #[serde(default)]
    pub threshold: Option<f32>,
}

pub(super) async fn enroll_speaker(
    State(state): State<AppState>,
    auth: CitadelAuthenticated,
    Json(req): Json<EnrollBody>,
) -> Result<Json<Value>, AegisHttpError> {
    if req.pcm_b64.len() > MAX_ENROLL_B64_BYTES {
        return Err(AegisHttpError::BadRequest(
            "Enrollment audio payload exceeds 8 MiB limit".to_string(),
        ));
    }

    let threshold = req
        .threshold
        .unwrap_or(ank_core::speaker_id::DEFAULT_THRESHOLD);
    if !threshold.is_finite() || !(0.1..=0.99).contains(&threshold) {
        return Err(AegisHttpError::BadRequest(
            "Invalid verification threshold (expected 0.10..=0.99)".to_string(),
        ));
    }

    let pcm_bytes = base64::engine::general_purpose::STANDARD
        .decode(&req.pcm_b64)
        .map_err(|e| AegisHttpError::BadRequest(format!("Invalid base64 PCM: {}", e)))?;

    let fingerprint = ank_core::speaker_id::extract_fingerprint(&pcm_bytes).ok_or_else(|| {
        AegisHttpError::BadRequest(
            "Audio demasiado corto para enrollment (mínimo 25ms)".to_string(),
        )
    })?;

    state
        .persistence
        .save_voice_fingerprint(&auth.tenant_id, &fingerprint, threshold)
        .await
        .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!(e)))?;

    Ok(Json(json!({
        "success": true,
        "message": "Voice fingerprint enrolled successfully.",
        "threshold": threshold
    })))
}

pub(super) async fn delete_enrollment(
    State(state): State<AppState>,
    auth: CitadelAuthenticated,
) -> Result<Json<Value>, AegisHttpError> {
    state
        .persistence
        .delete_voice_fingerprint(&auth.tenant_id)
        .await
        .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!(e)))?;

    Ok(Json(json!({
        "success": true,
        "message": "Voice enrollment deleted."
    })))
}

pub(super) async fn enrollment_status(
    State(state): State<AppState>,
    auth: CitadelAuthenticated,
) -> Result<Json<Value>, AegisHttpError> {
    let enrolled = state
        .persistence
        .get_voice_fingerprint(&auth.tenant_id)
        .await
        .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!(e)))?
        .is_some();

    Ok(Json(json!({ "enrolled": enrolled })))
}

// ── EPIC 63 (CORE-412): Multi-Speaker Biometrics & Utterance Endpoint ───────

#[derive(Deserialize)]
pub struct MultiEnrollBody {
    pub label: String,
    pub samples_pcm_b64: Vec<String>,
    #[serde(default)]
    pub sample_rate: Option<u32>,
    #[serde(default)]
    pub threshold: Option<f32>,
}

#[derive(Deserialize)]
pub struct VoiceGateBody {
    pub enabled: bool,
}

#[derive(Deserialize)]
pub struct VerifyTestBody {
    pub pcm_b64: String,
    #[serde(default)]
    pub sample_rate: Option<u32>,
}

pub(super) async fn list_enrolled_voices(
    State(state): State<AppState>,
    auth: CitadelAuthenticated,
) -> Result<Json<Value>, AegisHttpError> {
    Ok(Json(build_voice_settings_payload(&state, &auth).await?))
}

pub(super) async fn enroll_multi_speaker(
    State(state): State<AppState>,
    auth: CitadelAuthenticated,
    Json(req): Json<MultiEnrollBody>,
) -> Result<Json<Value>, AegisHttpError> {
    let label = req.label.trim().to_string();
    if label.is_empty() || label.chars().count() > 40 {
        return Err(AegisHttpError::BadRequest(
            "La etiqueta de voz debe tener entre 1 y 40 caracteres.".to_string(),
        ));
    }
    if req.samples_pcm_b64.is_empty() || req.samples_pcm_b64.len() > 6 {
        return Err(AegisHttpError::BadRequest(
            "Se requieren entre 1 y 6 muestras de audio para registrar la voz.".to_string(),
        ));
    }

    let threshold = req.threshold.unwrap_or(DEFAULT_THRESHOLD);
    if !threshold.is_finite() || !(0.4..=0.98).contains(&threshold) {
        return Err(AegisHttpError::BadRequest(
            "Umbral inválido (debe estar entre 0.40 y 0.98)".to_string(),
        ));
    }

    let src_rate = req.sample_rate.unwrap_or(16_000).clamp(8_000, 96_000);
    let mut pcm_samples = Vec::with_capacity(req.samples_pcm_b64.len());
    for b64 in &req.samples_pcm_b64 {
        if b64.len() > MAX_ENROLL_B64_BYTES {
            return Err(AegisHttpError::BadRequest(
                "Una de las muestras excede el límite de 8 MiB.".to_string(),
            ));
        }
        let raw = base64::engine::general_purpose::STANDARD
            .decode(b64)
            .map_err(|e| AegisHttpError::BadRequest(format!("Base64 PCM inválido: {}", e)))?;
        pcm_samples.push(resample_pcm16_mono(&raw, src_rate, 16_000));
    }

    let centroid = merge_enrollments(&pcm_samples).ok_or_else(|| {
        AegisHttpError::BadRequest(
            "No se detectó voz suficiente en las muestras grabadas.".to_string(),
        )
    })?;

    let profile = EnrolledSpeakerProfile {
        id: format!("voice_{}", &uuid::Uuid::new_v4().simple().to_string()[..12]),
        label: label.clone(),
        fingerprint: centroid.clone(),
        threshold,
        sample_count: pcm_samples.len(),
        created_at: chrono::Utc::now().to_rfc3339(),
    };

    let profile_clone = profile.clone();
    TenantDB::with_async(
        auth.tenant_id.clone(),
        auth.session_key_hash.clone(),
        move |db| db.upsert_enrolled_voice(&profile_clone),
    )
    .await
    .map_err(AegisHttpError::Internal)?;

    // Keep persistence primary fingerprint aligned for WebRTC path as well.
    let _ = state
        .persistence
        .save_voice_fingerprint(&auth.tenant_id, &centroid, threshold)
        .await;

    Ok(Json(json!({
        "success": true,
        "profile": {
            "id": profile.id,
            "label": profile.label,
            "threshold": profile.threshold,
            "sample_count": profile.sample_count,
            "dims": profile.fingerprint.len(),
        }
    })))
}

pub(super) async fn delete_enrolled_voice(
    State(state): State<AppState>,
    auth: CitadelAuthenticated,
    Path(id): Path<String>,
) -> Result<Json<Value>, AegisHttpError> {
    let tid = auth.tenant_id.clone();
    let (deleted, remaining) = TenantDB::with_async(
        auth.tenant_id.clone(),
        auth.session_key_hash.clone(),
        move |db| {
            let removed = db.delete_enrolled_voice(&id)?;
            let left = db.list_enrolled_voices()?;
            Ok((removed, left))
        },
    )
    .await
    .map_err(AegisHttpError::Internal)?;

    if let Some(first) = remaining.first() {
        let _ = state
            .persistence
            .save_voice_fingerprint(&tid, &first.fingerprint, first.threshold)
            .await;
    } else {
        let _ = state.persistence.delete_voice_fingerprint(&tid).await;
    }

    Ok(Json(json!({
        "success": deleted,
        "remaining_count": remaining.len(),
    })))
}

pub(super) async fn set_voice_gate(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
    Json(req): Json<VoiceGateBody>,
) -> Result<Json<Value>, AegisHttpError> {
    let enabled = req.enabled;
    TenantDB::with_async(auth.tenant_id, auth.session_key_hash, move |db| {
        db.set_voice_gate_enabled(enabled)
    })
    .await
    .map_err(AegisHttpError::Internal)?;

    Ok(Json(json!({
        "success": true,
        "gate_enabled": enabled,
    })))
}

pub(super) async fn verify_speaker_test(
    State(_state): State<AppState>,
    auth: CitadelAuthenticated,
    Json(req): Json<VerifyTestBody>,
) -> Result<Json<Value>, AegisHttpError> {
    if req.pcm_b64.len() > MAX_ENROLL_B64_BYTES {
        return Err(AegisHttpError::BadRequest(
            "Audio payload exceeds 8 MiB limit".to_string(),
        ));
    }
    let raw = base64::engine::general_purpose::STANDARD
        .decode(&req.pcm_b64)
        .map_err(|e| AegisHttpError::BadRequest(format!("Invalid base64 PCM: {}", e)))?;
    let src_rate = req.sample_rate.unwrap_or(16_000).clamp(8_000, 96_000);
    let pcm_16k = resample_pcm16_mono(&raw, src_rate, 16_000);

    let profiles = TenantDB::with_async(auth.tenant_id, auth.session_key_hash, |db| {
        db.list_enrolled_voices()
    })
    .await
    .map_err(AegisHttpError::Internal)?;

    if profiles.is_empty() {
        return Ok(Json(json!({
            "accepted": true,
            "matched_label": serde_json::Value::Null,
            "score": 1.0,
            "threshold": DEFAULT_THRESHOLD,
            "enrolled_count": 0,
        })));
    }

    let count = profiles.len();
    let (accepted, matched_label, score, threshold) = verify_multi(&pcm_16k, &profiles);
    Ok(Json(json!({
        "accepted": accepted,
        "matched_label": matched_label,
        "score": score,
        "threshold": threshold,
        "enrolled_count": count,
    })))
}
