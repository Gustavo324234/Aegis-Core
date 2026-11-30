use crate::{citadel::CitadelAuthenticated, error::AegisHttpError, state::AppState};
use ank_core::chal::drivers::siren::edge_tts::{
    is_valid_edge_voice_id, resolve_default_edge_voice, EdgeTtsClient, NEURAL_VOICES,
};
use ank_core::chal::drivers::siren::whisper_local::is_safe_whisper_model_id;
use ank_core::chal::drivers::ElevenLabsDriver;
use ank_core::enclave::TenantDB;
use ank_core::scheduler::persistence::VoiceProfile;
use ank_core::speaker_id::{
    match_and_strip_custom_wake_phrase, merge_enrollments, resample_pcm16_mono, verify_multi,
    EnrolledSpeakerProfile, DEFAULT_THRESHOLD,
};
use axum::{
    extract::{Path, State},
    http::{header, HeaderMap, HeaderName, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    routing::{delete, get, post},
    Json, Router,
};
use base64::Engine as _;
use dashmap::DashMap;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc, OnceLock, Weak,
};
use std::time::Duration;
use webrtc::api::media_engine::MediaEngine;
use webrtc::api::APIBuilder;
use webrtc::peer_connection::configuration::RTCConfiguration;
use webrtc::peer_connection::peer_connection_state::RTCPeerConnectionState;
use webrtc::peer_connection::sdp::session_description::RTCSessionDescription;
use webrtc::peer_connection::RTCPeerConnection;
use webrtc::rtp_transceiver::rtp_codec::RTCRtpCodecCapability;
use webrtc::track::track_local::track_local_static_sample::TrackLocalStaticSample;
use webrtc::track::track_local::TrackLocal;

const SECRET_MASK_PREFIX: &str = "••••••••";
const MAX_ENROLL_B64_BYTES: usize = 8 * 1024 * 1024;
const MAX_SDP_OFFER_BYTES: usize = 64 * 1024;
const MAX_WEBRTC_PCM_SAMPLES: usize = 16_000 * 120; // ~2 min @ 16kHz mono
const MAX_ACTIVE_WEBRTC_PER_TENANT: usize = 4;
const DAEMON_HEARTBEAT_TTL_SECS: u64 = 45;
const DESKTOP_VOICE_DAEMON_PY: &str =
    include_str!("../../../../../tools/desktop_voice/aegis_voice_daemon.py");

type ActivePeerRegistry = DashMap<String, Vec<(u64, Arc<RTCPeerConnection>)>>;

static NEXT_WEBRTC_CONN_ID: AtomicU64 = AtomicU64::new(1);
static ACTIVE_WEBRTC_PEERS: OnceLock<ActivePeerRegistry> = OnceLock::new();
static DAEMON_HEARTBEATS: OnceLock<DashMap<String, std::time::Instant>> = OnceLock::new();

fn active_webrtc_peers() -> &'static ActivePeerRegistry {
    ACTIVE_WEBRTC_PEERS.get_or_init(DashMap::new)
}

fn daemon_heartbeats() -> &'static DashMap<String, std::time::Instant> {
    DAEMON_HEARTBEATS.get_or_init(DashMap::new)
}

fn record_daemon_heartbeat(tenant_id: &str) {
    daemon_heartbeats().insert(tenant_id.to_string(), std::time::Instant::now());
}

fn is_daemon_connected(tenant_id: &str) -> bool {
    daemon_heartbeats()
        .get(tenant_id)
        .map(|ts| ts.elapsed().as_secs() <= DAEMON_HEARTBEAT_TTL_SECS)
        .unwrap_or(false)
}

fn is_daemon_request(headers: &HeaderMap) -> bool {
    headers
        .get("x-aegis-voice-client")
        .and_then(|v| v.to_str().ok())
        .map(|v| v.eq_ignore_ascii_case("daemon"))
        .unwrap_or(false)
}

fn unregister_webrtc_peer(tenant_id: &str, conn_id: u64) -> Option<Arc<RTCPeerConnection>> {
    let registry = active_webrtc_peers();
    let mut removed = None;
    let mut remove_entry = false;
    if let Some(mut list) = registry.get_mut(tenant_id) {
        if let Some(pos) = list.iter().position(|(id, _)| *id == conn_id) {
            removed = Some(list.remove(pos).1);
        }
        remove_entry = list.is_empty();
    }
    if remove_entry {
        registry.remove_if(tenant_id, |_, list| list.is_empty());
    }
    removed
}

fn mask_secret(secret: &str) -> String {
    if secret.is_empty() {
        return String::new();
    }
    let char_count = secret.chars().count();
    if char_count <= 4 {
        return SECRET_MASK_PREFIX.to_string();
    }
    let tail: String = secret
        .chars()
        .rev()
        .take(4)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    format!("{}{}", SECRET_MASK_PREFIX, tail)
}

fn resolve_secret_input(incoming: &str, existing: &str) -> String {
    if incoming.starts_with("••••") {
        existing.to_string()
    } else {
        incoming.to_string()
    }
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/config", get(get_siren_config))
        .route("/config", post(set_siren_config))
        .route("/voice-settings", get(get_voice_settings))
        .route("/voice-settings", post(update_voice_settings))
        .route(
            "/desktop-daemon/script",
            get(download_desktop_daemon_script),
        )
        .route(
            "/desktop-daemon/installer",
            post(generate_desktop_daemon_installer),
        )
        .route("/voices", get(list_siren_voices))
        .route("/neural-voices", get(list_neural_voices))
        .route("/tts", post(synthesize_neural_tts))
        .route("/enroll", post(enroll_speaker))
        .route("/enroll", delete(delete_enrollment))
        .route("/enroll/status", get(enrollment_status))
        .route("/voices/enrolled", get(list_enrolled_voices))
        .route("/voices/enroll", post(enroll_multi_speaker))
        .route("/voices/enrolled/:id", delete(delete_enrolled_voice))
        .route("/voices/gate", post(set_voice_gate))
        .route("/voices/verify-test", post(verify_speaker_test))
        .route("/utterance", post(process_utterance))
        .route("/webrtc/offer/:tenant_id", post(webrtc_offer_handler))
}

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

async fn get_siren_config(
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

async fn set_siren_config(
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
pub struct EnrollBody {
    pub pcm_b64: String,
    #[serde(default)]
    pub threshold: Option<f32>,
}

async fn enroll_speaker(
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

async fn delete_enrollment(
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

async fn enrollment_status(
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

#[derive(Deserialize)]
pub struct DaemonInstallerBody {
    #[serde(default)]
    pub base_url: Option<String>,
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

async fn resolve_tenant_assistant_name(tenant_id: &str, session_key_hash: &str) -> String {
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

async fn build_voice_settings_payload(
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

async fn list_enrolled_voices(
    State(state): State<AppState>,
    auth: CitadelAuthenticated,
) -> Result<Json<Value>, AegisHttpError> {
    Ok(Json(build_voice_settings_payload(&state, &auth).await?))
}

async fn get_voice_settings(
    State(state): State<AppState>,
    headers: HeaderMap,
    auth: CitadelAuthenticated,
) -> Result<Json<Value>, AegisHttpError> {
    if is_daemon_request(&headers) {
        record_daemon_heartbeat(&auth.tenant_id);
    }
    Ok(Json(build_voice_settings_payload(&state, &auth).await?))
}

async fn update_voice_settings(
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

async fn download_desktop_daemon_script() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/x-python; charset=utf-8")],
        DESKTOP_VOICE_DAEMON_PY,
    )
}

fn sanitize_installer_base_url(raw: Option<&str>, fallback_port: u16) -> String {
    if let Some(candidate) = raw.map(str::trim).filter(|s| !s.is_empty()) {
        let clean = candidate.trim_end_matches('/');
        let valid_scheme = clean.starts_with("http://") || clean.starts_with("https://");
        let safe_chars = clean
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, ':' | '/' | '.' | '-' | '_'));
        if valid_scheme && safe_chars && clean.len() <= 200 {
            return clean.to_string();
        }
    }
    format!("http://127.0.0.1:{}", fallback_port)
}

async fn generate_desktop_daemon_installer(
    State(state): State<AppState>,
    auth: CitadelAuthenticated,
    Json(req): Json<DaemonInstallerBody>,
) -> Result<Json<Value>, AegisHttpError> {
    let base_url = sanitize_installer_base_url(req.base_url.as_deref(), state.config.port);
    let (token, _) = state.session_store.issue_with_ttl(
        &auth.tenant_id,
        &auth.session_key_hash,
        auth.is_master,
        7 * 86_400,
    );

    let cfg_json = json!({
        "url": base_url,
        "tenant": auth.tenant_id,
        "token": token,
    })
    .to_string();
    let cfg_b64 = base64::engine::general_purpose::STANDARD.encode(cfg_json.as_bytes());

    let ps_cmd = "$ErrorActionPreference = 'Stop'; \
$cfgJson = [System.Text.Encoding]::UTF8.GetString([System.Convert]::FromBase64String($env:AEGIS_CFG_B64)); \
$cfg = $cfgJson | ConvertFrom-Json; \
if (-not (Get-Command python -ErrorAction SilentlyContinue)) { Write-Host '[ERROR] Python 3 no esta instalado.' -ForegroundColor Red; exit 1 }; \
Write-Host 'Instalando dependencias de audio (sounddevice, websockets)...' -ForegroundColor Cyan; \
python -m pip install --quiet sounddevice websockets; \
$dir = Join-Path $env:LOCALAPPDATA 'AegisVoice'; \
New-Item -ItemType Directory -Force -Path $dir | Out-Null; \
Write-Host 'Descargando asistente desde Aegis...' -ForegroundColor Cyan; \
Invoke-WebRequest -UseBasicParsing -Uri ($cfg.url + '/api/siren/desktop-daemon/script') -OutFile (Join-Path $dir 'aegis_voice_daemon.py'); \
$sec = Read-Host 'Opcional - Clave de tu usuario Aegis para reconectar tras reiniciar Windows (Enter para activar ahora)' -AsSecureString; \
$pw = [System.Net.NetworkCredential]::new('', $sec).Password; \
if (-not [string]::IsNullOrWhiteSpace($pw)) { $cfg | Add-Member -Force -NotePropertyName passphrase -NotePropertyValue $pw }; \
[System.IO.File]::WriteAllText((Join-Path $dir 'config.json'), ($cfg | ConvertTo-Json -Compress), [System.Text.UTF8Encoding]::new($false)); \
Get-CimInstance Win32_Process | Where-Object { $_.CommandLine -like '*aegis_voice_daemon.py*' } | ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }; \
python (Join-Path $dir 'aegis_voice_daemon.py') --config (Join-Path $dir 'config.json') --install-startup; \
$pyw = (Get-Command pythonw -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Source -First 1); \
if ($pyw) { Start-Process -FilePath $pyw -ArgumentList @((Join-Path $dir 'aegis_voice_daemon.py'), '--config', (Join-Path $dir 'config.json')) -WindowStyle Hidden } else { Start-Process -FilePath 'python' -ArgumentList @((Join-Path $dir 'aegis_voice_daemon.py'), '--config', (Join-Path $dir 'config.json')) -WindowStyle Hidden }; \
Start-Sleep -Seconds 2; \
Write-Host 'Listo! Aegis ya te escucha en segundo plano (podes cerrar esta ventana).' -ForegroundColor Green";

    let bat_script = format!(
        "@echo off\r\nsetlocal\r\nset \"AEGIS_CFG_B64={}\"\r\npowershell -NoProfile -ExecutionPolicy Bypass -Command \"{}\"\r\necho.\r\npause\r\n",
        cfg_b64, ps_cmd
    );

    let safe_tenant: String = auth
        .tenant_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let filename = format!("activar-voz-aegis-{}.bat", safe_tenant);

    Ok(Json(json!({
        "filename": filename,
        "script": bat_script,
    })))
}

async fn enroll_multi_speaker(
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

async fn delete_enrolled_voice(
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

async fn set_voice_gate(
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

async fn verify_speaker_test(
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

async fn process_utterance(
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
            if gate_enabled && !accepted {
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
        } else {
            (None, 1.0, DEFAULT_THRESHOLD)
        }
    } else {
        (None, 1.0, DEFAULT_THRESHOLD)
    };

    // Step 2: Zero-config Groq Whisper Turbo (from VoiceProfile or KeyPool) with Whisper Local fallback.
    let keypool_groq_key = {
        let router = state.router.read().await;
        router
            .key_pool_ref()
            .get_any_key_for_provider("groq", &auth.tenant_id)
            .await
    };

    let (transcript, stt_engine) = state
        .siren_router
        .transcribe_with_fallback(
            &auth.tenant_id,
            pcm_16k,
            encoded_audio,
            keypool_groq_key,
            req.lang.as_deref(),
        )
        .await
        .map_err(|e| AegisHttpError::BadRequest(e.to_string()))?;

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

async fn list_siren_voices(_auth: CitadelAuthenticated) -> Json<Value> {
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

const MAX_NEURAL_TTS_CHARS: usize = 2500;

fn validate_neural_tts_text(raw: &str) -> Result<String, AegisHttpError> {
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

fn normalize_edge_voice_override(raw: Option<&str>) -> Option<String> {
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

fn build_neural_voices_payload(has_elevenlabs: bool) -> Value {
    json!({
        "engine": if has_elevenlabs { "elevenlabs" } else { "edge-neural" },
        "voices": NEURAL_VOICES,
    })
}

async fn list_neural_voices(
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

async fn synthesize_neural_tts(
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

// ── WebRTC Signaling Structs ────────────────────────────────────────────────
#[derive(Deserialize)]
pub struct WebRtcOffer {
    pub sdp: String,
}

#[derive(Serialize)]
pub struct WebRtcAnswer {
    pub sdp: String,
}

// ── Audio Resampling Helper ──────────────────────────────────────────────────
fn resample_linear(input: &[i16], from_rate: u32, to_rate: u32) -> Vec<i16> {
    if from_rate == 0 || to_rate == 0 || input.is_empty() {
        return Vec::new();
    }
    if from_rate == to_rate {
        return input.to_vec();
    }
    let ratio = from_rate as f64 / to_rate as f64;
    let new_len = (input.len() as f64 * (to_rate as f64 / from_rate as f64)) as usize;
    let mut output = Vec::with_capacity(new_len);
    for i in 0..new_len {
        let pos = i as f64 * ratio;
        let idx = pos.floor() as usize;
        let frac = pos - idx as f64;
        if idx + 1 < input.len() {
            let sample = (input[idx] as f64 * (1.0 - frac) + input[idx + 1] as f64 * frac) as i16;
            output.push(sample);
        } else if idx < input.len() {
            output.push(input[idx]);
        }
    }
    output
}

// ── WebRTC Offer Handler ─────────────────────────────────────────────────────
async fn webrtc_offer_handler(
    State(state): State<AppState>,
    auth: CitadelAuthenticated,
    Path(tenant_id): Path<String>,
    Json(req): Json<WebRtcOffer>,
) -> Result<Json<WebRtcAnswer>, AegisHttpError> {
    if !auth.is_master && auth.tenant_id != tenant_id {
        return Err(AegisHttpError::Forbidden(
            "Cross-tenant WebRTC signaling denied".to_string(),
        ));
    }

    if req.sdp.is_empty() || req.sdp.len() > MAX_SDP_OFFER_BYTES {
        return Err(AegisHttpError::BadRequest(
            "Invalid or oversized SDP offer".to_string(),
        ));
    }

    let session_key = auth.session_key_hash.clone();

    tracing::info!(
        "Siren WebRTC: Iniciando negociacion SDP para tenant={}",
        tenant_id
    );

    // 1. Configurar MediaEngine y APIBuilder
    let mut m = MediaEngine::default();
    m.register_default_codecs().map_err(|e| {
        AegisHttpError::Internal(anyhow::anyhow!("MediaEngine setup failed: {}", e))
    })?;

    let api = APIBuilder::new().with_media_engine(m).build();

    let config = RTCConfiguration {
        ice_servers: vec![webrtc::ice_transport::ice_server::RTCIceServer {
            urls: vec!["stun:stun.l.google.com:19302".to_owned()],
            ..Default::default()
        }],
        ..Default::default()
    };

    let peer_connection = Arc::new(api.new_peer_connection(config).await.map_err(|e| {
        AegisHttpError::Internal(anyhow::anyhow!("Failed to create PeerConnection: {}", e))
    })?);

    // 1b. Acotar sesiones WebRTC activas por tenant y cerrar conexiones obsoletas si exceden el límite
    let conn_id = NEXT_WEBRTC_CONN_ID.fetch_add(1, Ordering::Relaxed);
    let mut evicted_peers: Vec<Arc<RTCPeerConnection>> = Vec::new();
    {
        let mut entry = active_webrtc_peers().entry(tenant_id.clone()).or_default();
        while entry.len() >= MAX_ACTIVE_WEBRTC_PER_TENANT {
            let (_, old_pc) = entry.remove(0);
            evicted_peers.push(old_pc);
        }
        entry.push((conn_id, Arc::clone(&peer_connection)));
    }
    for old_pc in evicted_peers {
        tracing::info!(
            tenant = %tenant_id,
            "Siren WebRTC: Closing oldest PeerConnection (per-tenant cap reached)."
        );
        let _ = old_pc.close().await;
    }

    // 2. Configurar Track de Salida (TTS Opus)
    let local_track = Arc::new(TrackLocalStaticSample::new(
        RTCRtpCodecCapability {
            mime_type: "audio/opus".to_owned(),
            ..Default::default()
        },
        "audio".to_owned(),
        "webrtc-rs".to_owned(),
    ));

    if let Err(e) = peer_connection
        .add_track(Arc::clone(&local_track) as Arc<dyn TrackLocal + Send + Sync>)
        .await
    {
        let _ = unregister_webrtc_peer(&tenant_id, conn_id);
        let _ = peer_connection.close().await;
        return Err(AegisHttpError::Internal(anyhow::anyhow!(
            "Failed to add WebRTC audio track: {}",
            e
        )));
    }

    // 3. Crear buffer de audio compartido (acotado a MAX_WEBRTC_PCM_SAMPLES)
    let shared_audio = Arc::new(tokio::sync::Mutex::new(Vec::<i16>::new()));

    // 3b. Cerrar PeerConnection y liberar memoria ante desconexión/fallo ICE (sin ciclo Arc)
    let pc_weak: Weak<RTCPeerConnection> = Arc::downgrade(&peer_connection);
    let shared_audio_cleanup = Arc::clone(&shared_audio);
    let tenant_cleanup = tenant_id.clone();
    peer_connection.on_peer_connection_state_change(Box::new(
        move |conn_state: RTCPeerConnectionState| {
            let pc_weak = pc_weak.clone();
            let audio_ref = Arc::clone(&shared_audio_cleanup);
            let tenant_ref = tenant_cleanup.clone();
            Box::pin(async move {
                if matches!(
                    conn_state,
                    RTCPeerConnectionState::Failed
                        | RTCPeerConnectionState::Disconnected
                        | RTCPeerConnectionState::Closed
                ) {
                    tracing::info!(
                        tenant = %tenant_ref,
                        state = ?conn_state,
                        "Siren WebRTC: PeerConnection state terminal; releasing resources."
                    );
                    {
                        let mut buf = audio_ref.lock().await;
                        buf.clear();
                        buf.shrink_to_fit();
                    }
                    let removed = unregister_webrtc_peer(&tenant_ref, conn_id);
                    if conn_state != RTCPeerConnectionState::Closed {
                        if let Some(pc) = removed.or_else(|| pc_weak.upgrade()) {
                            let _ = pc.close().await;
                        }
                    }
                }
            })
        },
    ));

    // 4. Configurar handler para el Track de entrada remoto (Microfono Opus RTP)
    let shared_audio_clone = Arc::clone(&shared_audio);
    peer_connection.on_track(Box::new(move |track, _receiver, _| {
        let shared_audio_track = Arc::clone(&shared_audio_clone);
        Box::pin(async move {
            tracing::info!("Siren WebRTC: Track de audio remoto detectado.");
            tokio::spawn(async move {
                let mut decoder = match opus::Decoder::new(16000, opus::Channels::Mono) {
                    Ok(d) => d,
                    Err(e) => {
                        tracing::error!("Siren WebRTC: Failed to create Opus Decoder: {}", e);
                        return;
                    }
                };
                let mut pcm_buf = vec![0i16; 1920];

                while let Ok((rtp_packet, _)) = track.read_rtp().await {
                    let payload = rtp_packet.payload;
                    match decoder.decode(&payload, &mut pcm_buf, false) {
                        Ok(len) => {
                            let mut buf = shared_audio_track.lock().await;
                            if buf.len().saturating_add(len) > MAX_WEBRTC_PCM_SAMPLES {
                                let excess = (buf.len() + len) - MAX_WEBRTC_PCM_SAMPLES;
                                let drain_cnt = excess.min(buf.len());
                                buf.drain(..drain_cnt);
                            }
                            buf.extend_from_slice(&pcm_buf[..len]);
                        }
                        Err(e) => {
                            tracing::warn!("Siren WebRTC: Opus decode error: {}", e);
                        }
                    }
                }
                tracing::info!("Siren WebRTC: Track de audio remoto cerrado.");
            });
        })
    }));

    // 5. Configurar handler de DataChannel para recepcion de control (VAD_END_SIGNAL)
    let shared_audio_dc = Arc::clone(&shared_audio);
    let local_track_dc = Arc::clone(&local_track);
    let state_dc = state.clone();
    let tenant_id_dc = tenant_id.clone();
    let session_key_dc = session_key.clone();

    peer_connection.on_data_channel(Box::new(move |d| {
        let shared_audio_dc = Arc::clone(&shared_audio_dc);
        let local_track_dc = Arc::clone(&local_track_dc);
        let state_dc = state_dc.clone();
        let tenant_id_dc = tenant_id_dc.clone();
        let session_key_dc = session_key_dc.clone();

        Box::pin(async move {
            tracing::info!("Siren WebRTC: DataChannel establecido.");

            let d_clone = Arc::clone(&d);
            d.on_message(Box::new(move |msg| {
                let shared_audio_dc = Arc::clone(&shared_audio_dc);
                let local_track_dc = Arc::clone(&local_track_dc);
                let state_dc = state_dc.clone();
                let tenant_id_dc = tenant_id_dc.clone();
                let session_key_dc = session_key_dc.clone();
                let d_inner = Arc::clone(&d_clone);

                Box::pin(async move {
                    let text = String::from_utf8_lossy(&msg.data);
                    if text.contains("VAD_END_SIGNAL") {
                        tracing::info!("Siren WebRTC: VAD_END_SIGNAL recibido.");

                        // Evento VAD_START
                        let _ = d_inner
                            .send_text(
                                json!({
                                    "event": "siren_event",
                                    "data": { "event_type": "VAD_START" }
                                })
                                .to_string(),
                            )
                            .await;

                        // Evento STT_START
                        let _ = d_inner
                            .send_text(
                                json!({
                                    "event": "siren_event",
                                    "data": { "event_type": "STT_START" }
                                })
                                .to_string(),
                            )
                            .await;

                        // Obtener muestras y vaciar buffer
                        let pcm_samples = {
                            let mut buf = shared_audio_dc.lock().await;
                            std::mem::take(&mut *buf)
                        };

                        if pcm_samples.is_empty() {
                            let _ = d_inner
                                .send_text(
                                    json!({
                                        "event": "siren_event",
                                        "data": { "event_type": "STT_EMPTY" }
                                    })
                                    .to_string(),
                                )
                                .await;
                            return;
                        }

                        // Convertir a bytes Little-Endian
                        let mut pcm_bytes = Vec::with_capacity(pcm_samples.len() * 2);
                        for sample in pcm_samples {
                            pcm_bytes.extend_from_slice(&sample.to_le_bytes());
                        }

                        // Procesar STT
                        let transcript = match state_dc
                            .siren_router
                            .process_audio(&tenant_id_dc, pcm_bytes)
                            .await
                        {
                            Ok(t) => t,
                            Err(e) => {
                                tracing::error!("Siren WebRTC: STT Processing failed: {}", e);
                                let _ = d_inner
                                    .send_text(
                                        json!({
                                            "event": "siren_event",
                                            "data": { "event_type": "STT_ERROR", "message": e.to_string() }
                                        })
                                        .to_string(),
                                    )
                                    .await;
                                return;
                            }
                        };

                        if transcript.trim().is_empty() {
                            tracing::info!(
                                "Siren WebRTC: Empty STT transcript; skipping LLM task."
                            );
                            let _ = d_inner
                                .send_text(
                                    json!({
                                        "event": "siren_event",
                                        "data": { "event_type": "STT_EMPTY" }
                                    })
                                    .to_string(),
                                )
                                .await;
                            return;
                        }

                        // Agendar tarea en el Scheduler
                        let mut pcb =
                            ank_core::PCB::new("Voice Task".to_string(), 5, transcript.clone());
                        pcb.tenant_id = Some(tenant_id_dc.clone());
                        pcb.session_key = Some(session_key_dc.clone());
                        pcb.task_type = ank_core::pcb::TaskType::Chat;
                        let pid = pcb.pid.clone();

                        let (output_tx, output_rx) = tokio::sync::oneshot::channel::<String>();

                        if let Err(e) = state_dc
                            .scheduler_tx
                            .send(ank_core::SchedulerEvent::ScheduleTaskConfirmed(
                                Box::new(pcb),
                                output_tx,
                            ))
                            .await
                        {
                            tracing::error!(
                                "Siren WebRTC: Failed to schedule STT transcript: {}",
                                e
                            );
                            return;
                        }

                        // Enviar STT_DONE
                        let payload = json!({ "transcript": transcript, "pid": pid }).to_string();
                        let _ = d_inner
                            .send_text(
                                json!({
                                    "event": "siren_event",
                                    "data": { "event_type": "STT_DONE", "message": payload }
                                })
                                .to_string(),
                            )
                            .await;

                        // Esperar respuesta LLM
                        let llm_output =
                            match tokio::time::timeout(Duration::from_secs(60), output_rx).await {
                                Ok(Ok(output)) => output,
                                _ => {
                                    tracing::warn!(
                                        "Siren WebRTC: LLM response channel error or timeout."
                                    );
                                    return;
                                }
                            };

                        // Sintetizar TTS
                        let engine = match state_dc.siren_router.resolve(&tenant_id_dc).await {
                            Ok(e) => e,
                            Err(e) => {
                                tracing::warn!("Siren WebRTC: No TTS engine available: {}", e);
                                return;
                            }
                        };

                        let tts_bytes = match engine.synthesize(llm_output).await {
                            Ok(bytes) => bytes,
                            Err(e) => {
                                tracing::warn!("Siren WebRTC: TTS synthesis failed: {}", e);
                                return;
                            }
                        };

                        // Remuestrear TTS PCM a 48kHz según el sample_rate real del motor
                        let src_rate = engine.sample_rate();
                        let count = tts_bytes.len() / 2;
                        let mut samples_src = Vec::with_capacity(count);
                        for i in 0..count {
                            samples_src.push(i16::from_le_bytes([tts_bytes[2 * i], tts_bytes[2 * i + 1]]));
                        }

                        let samples_48000 = resample_linear(&samples_src, src_rate, 48000);

                        // Codificar Opus a 48kHz mono con cadencia RTP real de 20ms por frame
                        let mut encoder = match opus::Encoder::new(
                            48000,
                            opus::Channels::Mono,
                            opus::Application::Voip,
                        ) {
                            Ok(enc) => enc,
                            Err(e) => {
                                tracing::error!(
                                    "Siren WebRTC: Failed to create Opus Encoder: {}",
                                    e
                                );
                                return;
                            }
                        };

                        const OPUS_FRAME_SIZE: usize = 960;
                        let mut opus_buf = vec![0u8; 2048];
                        let mut frame_ticker = tokio::time::interval(Duration::from_millis(20));
                        frame_ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

                        for chunk in samples_48000.chunks(OPUS_FRAME_SIZE) {
                            frame_ticker.tick().await;
                            let mut padded_chunk = vec![0i16; OPUS_FRAME_SIZE];
                            padded_chunk[..chunk.len()].copy_from_slice(chunk);

                            match encoder.encode(&padded_chunk, &mut opus_buf) {
                                Ok(len) => {
                                    let sample = webrtc::media::Sample {
                                        data: bytes::Bytes::copy_from_slice(&opus_buf[..len]),
                                        duration: Duration::from_millis(20),
                                        ..Default::default()
                                    };
                                    if let Err(e) = local_track_dc.write_sample(&sample).await {
                                        tracing::error!(
                                            "Siren WebRTC: Failed to write sample: {}",
                                            e
                                        );
                                        break;
                                    }
                                }
                                Err(e) => {
                                    tracing::warn!("Siren WebRTC: Opus encode error: {}", e);
                                }
                            }
                        }

                        // Enviar TTS_DONE
                        let _ = d_inner
                            .send_text(
                                json!({
                                    "event": "siren_event",
                                    "data": { "event_type": "TTS_DONE" }
                                })
                                .to_string(),
                            )
                            .await;
                    }
                })
            }));
        })
    }));

    // 6. Aplicar la oferta y generar la respuesta SDP
    let offer = match RTCSessionDescription::offer(req.sdp) {
        Ok(o) => o,
        Err(e) => {
            unregister_webrtc_peer(&tenant_id, conn_id);
            let _ = peer_connection.close().await;
            return Err(AegisHttpError::BadRequest(format!(
                "Failed to parse SDP offer: {}",
                e
            )));
        }
    };

    if let Err(e) = peer_connection.set_remote_description(offer).await {
        unregister_webrtc_peer(&tenant_id, conn_id);
        let _ = peer_connection.close().await;
        return Err(AegisHttpError::BadRequest(format!(
            "Failed to set remote description: {}",
            e
        )));
    }

    let answer = match peer_connection.create_answer(None).await {
        Ok(a) => a,
        Err(e) => {
            unregister_webrtc_peer(&tenant_id, conn_id);
            let _ = peer_connection.close().await;
            return Err(AegisHttpError::Internal(anyhow::anyhow!(
                "Failed to create answer: {}",
                e
            )));
        }
    };

    let mut gather_complete = peer_connection.gathering_complete_promise().await;

    if let Err(e) = peer_connection.set_local_description(answer).await {
        unregister_webrtc_peer(&tenant_id, conn_id);
        let _ = peer_connection.close().await;
        return Err(AegisHttpError::Internal(anyhow::anyhow!(
            "Failed to set local description: {}",
            e
        )));
    }

    // Esperar recoleccion de ICE locales con timeout acotado (evita colgar ante STUN caído)
    if tokio::time::timeout(Duration::from_secs(10), gather_complete.recv())
        .await
        .is_err()
    {
        tracing::warn!(
            tenant = %tenant_id,
            "Siren WebRTC: ICE gathering timed out after 10s; returning partial local SDP."
        );
    }

    let local_desc = match peer_connection.local_description().await {
        Some(desc) => desc,
        None => {
            unregister_webrtc_peer(&tenant_id, conn_id);
            let _ = peer_connection.close().await;
            return Err(AegisHttpError::Internal(anyhow::anyhow!(
                "Failed to extract local SDP answer"
            )));
        }
    };

    tracing::info!("Siren WebRTC: SDP Answer generada y enviada.");

    Ok(Json(WebRtcAnswer {
        sdp: local_desc.sdp,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_mask_and_resolve_secret_roundtrip() {
        assert_eq!(mask_secret(""), "");
        assert_eq!(mask_secret("abc"), "••••••••");
        assert_eq!(mask_secret("sk_live_1234567890abcd"), "••••••••abcd");

        let masked = mask_secret("sk_live_1234567890abcd");
        assert_eq!(
            resolve_secret_input(&masked, "sk_live_1234567890abcd"),
            "sk_live_1234567890abcd"
        );
        assert_eq!(
            resolve_secret_input("sk_new_secret_9999", "sk_live_1234567890abcd"),
            "sk_new_secret_9999"
        );
        assert_eq!(resolve_secret_input("", "sk_live_1234567890abcd"), "");
    }

    #[test]
    fn test_resample_linear_16k_and_22k_to_48k() {
        let input_16k = vec![1000i16; 160]; // 10ms @ 16kHz
        let out_48k = resample_linear(&input_16k, 16000, 48000);
        assert_eq!(out_48k.len(), 480); // 10ms @ 48kHz
        assert!(out_48k.iter().all(|&s| (s - 1000).abs() <= 1));

        let input_22k = vec![-500i16; 2205]; // 100ms @ 22.05kHz
        let out_22_to_48 = resample_linear(&input_22k, 22050, 48000);
        assert_eq!(out_22_to_48.len(), 4800);
        assert_eq!(resample_linear(&[], 16000, 48000).len(), 0);
        assert_eq!(resample_linear(&input_16k, 0, 48000).len(), 0);
    }

    #[test]
    fn test_neural_tts_validation_and_voice_catalog() {
        assert!(validate_neural_tts_text("").is_err());
        assert!(validate_neural_tts_text("   ").is_err());
        let too_long = "a".repeat(MAX_NEURAL_TTS_CHARS + 1);
        assert!(validate_neural_tts_text(&too_long).is_err());
        assert_eq!(
            validate_neural_tts_text("  Hola Aegis  ").unwrap(),
            "Hola Aegis"
        );

        assert_eq!(
            normalize_edge_voice_override(Some("neural:es-AR-ElenaNeural")),
            Some("es-AR-ElenaNeural".to_string())
        );
        assert_eq!(normalize_edge_voice_override(Some("browser:Sabina")), None);

        let payload = build_neural_voices_payload(false);
        assert_eq!(payload["engine"], "edge-neural");
        let list = payload["voices"].as_array().expect("voices array");
        assert!(list.iter().any(|v| v["id"] == "es-AR-ElenaNeural"));
        assert!(list.iter().any(|v| v["id"] == "es-AR-TomasNeural"));

        let el_payload = build_neural_voices_payload(true);
        assert_eq!(el_payload["engine"], "elevenlabs");
    }
}
