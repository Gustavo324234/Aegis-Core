mod storyboard;
mod visual;
mod visual_backends;
mod voice;

pub use storyboard::{generate_storyboard_with_llm, transcribe_audio_word_timings};
pub use visual::generate_scene_visual;
pub use visual_backends::generate_with_local_ai;
pub use voice::{generate_scene_voice, wrap_pcm16_to_wav};

use super::types::{ProgressCallback, ProviderReadiness, VideoModuleConfig, VideoProgressEvent};
use crate::enclave::TenantDB;
use crate::router::KeyPool;
use reqwest::Client;
use std::net::IpAddr;
use std::path::Path;
use std::sync::Arc;

pub(super) const MAX_MEDIA_DOWNLOAD_BYTES: usize = 90 * 1024 * 1024;

pub fn build_http_client(timeout_secs: u64) -> Result<Client, String> {
    Client::builder()
        .timeout(std::time::Duration::from_secs(timeout_secs))
        .build()
        .map_err(|e| format!("HTTP client error: {}", e))
}

/// Validates user-supplied URLs for local AI engines, blocking cloud metadata IPs and embedded credentials.
pub fn validate_local_endpoint_url(raw_url: &str, allow_local: bool) -> Result<String, String> {
    let trimmed = raw_url.trim().trim_end_matches('/').to_string();
    if trimmed.is_empty() {
        return Err("La URL del endpoint no puede estar vacía".to_string());
    }
    let parsed =
        reqwest::Url::parse(&trimmed).map_err(|_| "Formato de URL inválido".to_string())?;
    let scheme = parsed.scheme();
    if allow_local {
        if scheme != "http" && scheme != "https" {
            return Err("La URL debe usar http:// o https://".to_string());
        }
    } else if scheme != "https" {
        return Err(
            "Solo el administrador puede configurar endpoints HTTP locales; usá https://"
                .to_string(),
        );
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("No se permiten credenciales embebidas en la URL".to_string());
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| "La URL no contiene host".to_string())?
        .trim_matches(['[', ']'])
        .to_ascii_lowercase();

    if matches!(
        host.as_str(),
        "metadata.google.internal" | "metadata" | "instance-data" | "kubernetes.default"
    ) || host.ends_with(".metadata.google.internal")
    {
        return Err("Endpoints de metadata cloud prohibidos".to_string());
    }
    if !allow_local
        && (host == "localhost"
            || host.ends_with(".localhost")
            || host.ends_with(".local")
            || host.ends_with(".internal"))
    {
        return Err("Hosts locales prohibidos para este tenant".to_string());
    }
    if let Ok(ip) = host.parse::<IpAddr>() {
        match ip {
            IpAddr::V4(v4) => {
                let oct = v4.octets();
                let is_meta = v4.is_unspecified()
                    || v4.is_link_local()
                    || v4.is_multicast()
                    || v4.is_broadcast()
                    || (oct[0] == 100 && (oct[1] & 0xC0) == 64);
                if is_meta || (!allow_local && (v4.is_loopback() || v4.is_private())) {
                    return Err("Dirección IP no permitida para endpoint".to_string());
                }
            }
            IpAddr::V6(v6) => {
                let segs = v6.segments();
                let is_link_local = (segs[0] & 0xffc0) == 0xfe80;
                if v6.is_unspecified()
                    || v6.is_multicast()
                    || is_link_local
                    || (!allow_local && v6.is_loopback())
                {
                    return Err("Dirección IPv6 no permitida para endpoint".to_string());
                }
            }
        }
    }
    Ok(trimmed)
}

pub async fn resolve_provider_key(
    provider: &str,
    tenant_id: &str,
    key_pool: Option<&Arc<KeyPool>>,
) -> Option<String> {
    let pool = key_pool?;
    pool.get_raw_key_for_provider(provider, Some(tenant_id))
        .await
        .map(|entry| entry.api_key)
}

pub fn resolve_elevenlabs_key(db: &TenantDB) -> Option<String> {
    db.get_kv("elevenlabs_api_key")
        .ok()
        .flatten()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

pub async fn probe_provider_readiness(
    has_elevenlabs_key: bool,
    cfg: &VideoModuleConfig,
    tenant_id: &str,
    data_dir: &Path,
    key_pool: Option<&Arc<KeyPool>>,
) -> ProviderReadiness {
    let has_gemini_key = resolve_provider_key("gemini", tenant_id, key_pool)
        .await
        .is_some();
    let has_openai_key = resolve_provider_key("openai", tenant_id, key_pool)
        .await
        .is_some();
    let has_groq_key = resolve_provider_key("groq", tenant_id, key_pool)
        .await
        .is_some();
    let has_pexels_key = cfg
        .pexels_api_key
        .as_deref()
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);

    let has_local_image_url = cfg
        .local_image_url
        .as_deref()
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
    let has_local_video_url = cfg
        .local_video_url
        .as_deref()
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
    let has_local_tts_url = cfg
        .local_tts_url
        .as_deref()
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);

    let models_dir = data_dir.join("models");
    let has_local_whisper = models_dir.exists()
        && std::fs::read_dir(&models_dir)
            .ok()
            .map(|rd| {
                rd.filter_map(Result::ok)
                    .any(|e| e.file_name().to_string_lossy().ends_with(".bin"))
            })
            .unwrap_or(false);

    ProviderReadiness {
        has_gemini_key,
        has_openai_key,
        has_groq_key,
        has_elevenlabs_key,
        has_pexels_key,
        has_local_image_url,
        has_local_video_url,
        has_local_tts_url,
        has_local_whisper,
    }
}

pub(super) fn emit_scene_progress(
    cb: &Option<ProgressCallback>,
    project_id: &str,
    scene_id: &str,
    progress: f32,
    message: &str,
) {
    if let Some(callback) = cb {
        callback(VideoProgressEvent {
            project_id: project_id.to_string(),
            stage: "generate_assets".to_string(),
            progress,
            message: message.to_string(),
            scene_id: Some(scene_id.to_string()),
            done: false,
            error: None,
        });
    }
}
