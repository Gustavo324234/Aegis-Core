use super::{build_http_client, resolve_provider_key, validate_local_endpoint_url};
use crate::router::KeyPool;
use crate::video_studio::runtime_deps::{ensure_helper_scripts, resolve_python_for_video};
use crate::video_studio::types::VideoModuleConfig;
use base64::Engine as _;
use serde_json::{json, Value};
use std::path::Path;
use std::sync::Arc;
use tokio::process::Command;
use tracing::warn;

/// Wraps raw signed 16-bit little-endian mono PCM audio bytes with a valid 44-byte RIFF/WAV header.
pub fn wrap_pcm16_to_wav(pcm_bytes: &[u8], sample_rate: u32, channels: u16) -> Vec<u8> {
    let byte_rate = sample_rate * (channels as u32) * 2;
    let block_align = channels * 2;
    let data_len = pcm_bytes.len() as u32;
    let riff_len = 36u32.saturating_add(data_len);

    let mut out = Vec::with_capacity(44 + pcm_bytes.len());
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_len.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    out.extend_from_slice(pcm_bytes);
    out
}

pub(super) fn parse_sample_rate_from_mime(mime: &str) -> u32 {
    for part in mime.split(';') {
        let trimmed = part.trim();
        if let Some(val) = trimmed.strip_prefix("rate=") {
            if let Ok(r) = val.trim().parse::<u32>() {
                if (8_000..=96_000).contains(&r) {
                    return r;
                }
            }
        }
    }
    24_000
}

fn edge_voice_prosody(voice: &str) -> (&'static str, &'static str) {
    match voice {
        "es-AR-TomasNeural" => ("+3%", "-4Hz"),
        "es-AR-ElenaNeural" => ("+2%", "-2Hz"),
        v if v.contains("MultilingualNeural") => ("+3%", "+0Hz"),
        _ => ("+2%", "-1Hz"),
    }
}

async fn synthesize_edge_tts_file(
    voice_id: &str,
    trimmed: &str,
    project_dir: &Path,
    scene_id: &str,
    data_dir: &Path,
) -> Result<Option<String>, String> {
    let (py_exe, _) = resolve_python_for_video(data_dir).await.ok_or_else(|| {
        "Entorno Python no encontrado; instalá el motor automático de Video Studio.".to_string()
    })?;
    let scripts = ensure_helper_scripts(data_dir).await?;
    let script = scripts.join("tts_edge.py");

    let out_name = format!("{}_voice.mp3", scene_id);
    let out_path = project_dir.join(&out_name);
    let words_path = project_dir.join(format!("{}_words.json", scene_id));
    let spec_path = project_dir.join(format!("{}_tts_spec.json", scene_id));

    let chosen_voice = if voice_id.contains("Neural") {
        voice_id
    } else {
        "en-US-AndrewMultilingualNeural"
    };
    let (rate, pitch) = edge_voice_prosody(chosen_voice);
    let spec = json!({
        "text": trimmed,
        "voice": chosen_voice,
        "rate": rate,
        "pitch": pitch,
        "out": out_path.to_string_lossy(),
        "words_out": words_path.to_string_lossy(),
    });
    tokio::fs::write(&spec_path, spec.to_string())
        .await
        .map_err(|e| format!("Failed writing TTS spec: {}", e))?;

    let mut cmd = if py_exe == "py -3" {
        let mut c = Command::new("py");
        c.arg("-3");
        c
    } else {
        Command::new(&py_exe)
    };
    let out = cmd
        .env("PYTHONIOENCODING", "utf-8")
        .arg(&script)
        .arg("--spec")
        .arg(&spec_path)
        .output()
        .await
        .map_err(|e| format!("Error ejecutando Edge TTS: {}", e))?;
    let _ = tokio::fs::remove_file(&spec_path).await;

    if !out.status.success() || !out_path.exists() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(format!(
            "Edge TTS falló (verificá conexión a internet o instalá el motor): {}",
            err
        ));
    }
    Ok(Some(out_name))
}

async fn synthesize_gemini_tts_file(
    api_key: &str,
    voice_id: &str,
    trimmed: &str,
    project_dir: &Path,
    scene_id: &str,
) -> Result<String, (u16, String)> {
    let gemini_voice = if matches!(
        voice_id,
        "Charon" | "Orus" | "Fenrir" | "Kore" | "Aoede" | "Puck" | "Leda" | "Zephyr"
    ) {
        voice_id
    } else {
        "Charon"
    };
    let client = build_http_client(60).map_err(|e| (500u16, e))?;
    let url = "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.5-flash-preview-tts:generateContent";
    let spoken_prompt = format!(
        "Say the following Spanish script naturally in a warm, clear, energetic modern commercial voiceover tone:\n{}",
        trimmed
    );

    let mut last_status = 500u16;
    let mut last_msg = String::new();

    for attempt in 0..2 {
        if attempt > 0 {
            tokio::time::sleep(std::time::Duration::from_secs(3)).await;
        }
        let resp = client
            .post(url)
            .header("x-goog-api-key", api_key)
            .json(&json!({
                "contents": [{ "parts": [{ "text": spoken_prompt }] }],
                "generationConfig": {
                    "responseModalities": ["AUDIO"],
                    "speechConfig": {
                        "voiceConfig": {
                            "prebuiltVoiceConfig": {
                                "voiceName": gemini_voice
                            }
                        }
                    }
                }
            }))
            .send()
            .await
            .map_err(|e| (503u16, format!("Error de red Gemini TTS: {}", e)))?;

        let status = resp.status().as_u16();
        if !resp.status().is_success() {
            let body = resp.text().await.unwrap_or_default();
            last_status = status;
            last_msg = format!("Gemini TTS HTTP {}: {}", status, body);
            if status == 429 && attempt == 0 {
                continue;
            }
            return Err((last_status, last_msg));
        }

        let val: Value = resp
            .json()
            .await
            .map_err(|e| (502u16, format!("JSON inválido Gemini TTS: {}", e)))?;
        if let Some(parts) = val
            .pointer("/candidates/0/content/parts")
            .and_then(Value::as_array)
        {
            for part in parts {
                if let Some(inline) = part.get("inlineData") {
                    if let Some(b64) = inline.get("data").and_then(Value::as_str) {
                        let raw = base64::engine::general_purpose::STANDARD
                            .decode(b64)
                            .map_err(|e| (500u16, format!("Base64 inválido Gemini TTS: {}", e)))?;
                        let mime = inline
                            .get("mimeType")
                            .and_then(Value::as_str)
                            .unwrap_or("audio/L16;codec=pcm;rate=24000")
                            .to_ascii_lowercase();
                        let _ = tokio::fs::remove_file(
                            project_dir.join(format!("{}_words.json", scene_id)),
                        )
                        .await;

                        if mime.contains("mpeg") || mime.contains("mp3") {
                            let out_name = format!("{}_voice.mp3", scene_id);
                            tokio::fs::write(project_dir.join(&out_name), &raw)
                                .await
                                .map_err(|e| {
                                    (500u16, format!("Error guardando MP3 Gemini TTS: {}", e))
                                })?;
                            return Ok(out_name);
                        }
                        let wav_bytes = if mime.contains("wav") || raw.starts_with(b"RIFF") {
                            raw
                        } else {
                            let sr = parse_sample_rate_from_mime(&mime);
                            wrap_pcm16_to_wav(&raw, sr, 1)
                        };
                        let out_name = format!("{}_voice.wav", scene_id);
                        tokio::fs::write(project_dir.join(&out_name), &wav_bytes)
                            .await
                            .map_err(|e| {
                                (500u16, format!("Error guardando WAV Gemini TTS: {}", e))
                            })?;
                        return Ok(out_name);
                    }
                }
            }
        }
        return Err((
            502u16,
            "Gemini TTS no devolvió inlineData de audio".to_string(),
        ));
    }

    Err((last_status, last_msg))
}

/// Generates voice audio file for a single scene cleanly using the selected TTS engine.
#[allow(clippy::too_many_arguments)]
pub async fn generate_scene_voice(
    engine: &str,
    voice_id: &str,
    text: &str,
    project_dir: &Path,
    scene_id: &str,
    data_dir: &Path,
    tenant_id: &str,
    elevenlabs_key: Option<&str>,
    cfg: &VideoModuleConfig,
    key_pool: Option<&Arc<KeyPool>>,
) -> Result<Option<String>, String> {
    let trimmed = text.trim();
    if engine == "none" || trimmed.is_empty() {
        return Ok(None);
    }

    tokio::fs::create_dir_all(project_dir)
        .await
        .map_err(|e| format!("Failed to create project media dir: {}", e))?;

    match engine {
        "edge_tts" => {
            synthesize_edge_tts_file(voice_id, trimmed, project_dir, scene_id, data_dir).await
        }
        "gemini_tts" => {
            let api_key = resolve_provider_key("gemini", tenant_id, key_pool)
                .await
                .ok_or_else(|| {
                    "No tenés una API key de Gemini cargada en Proveedores para usar Gemini TTS Studio."
                        .to_string()
                })?;
            match synthesize_gemini_tts_file(&api_key, voice_id, trimmed, project_dir, scene_id)
                .await
            {
                Ok(fname) => Ok(Some(fname)),
                Err((status, err_msg)) => {
                    // Seamless resilience on free-tier quota or unavailable preview voice endpoints
                    if matches!(status, 400 | 403 | 404 | 429 | 503) {
                        warn!(
                            "Gemini TTS unavailable for scene '{}' ({}), falling back to Edge HD Multilingual",
                            scene_id, err_msg
                        );
                        synthesize_edge_tts_file(
                            "en-US-AndrewMultilingualNeural",
                            trimmed,
                            project_dir,
                            scene_id,
                            data_dir,
                        )
                        .await
                        .map_err(|e| {
                            format!("{} | Fallback Edge TTS también falló: {}", err_msg, e)
                        })
                    } else {
                        Err(err_msg)
                    }
                }
            }
        }
        "openai_tts" => {
            let api_key = resolve_provider_key("openai", tenant_id, key_pool)
                .await
                .ok_or_else(|| {
                    "No tenés una API key de OpenAI configurada en Proveedores para usar OpenAI TTS."
                        .to_string()
                })?;
            let client = build_http_client(45)?;
            let oai_voice = if matches!(
                voice_id,
                "alloy" | "echo" | "fable" | "onyx" | "nova" | "shimmer" | "ash" | "coral" | "sage"
            ) {
                voice_id
            } else {
                "onyx"
            };
            let _ =
                tokio::fs::remove_file(project_dir.join(format!("{}_words.json", scene_id))).await;
            let mut last_err = String::new();
            for model in ["gpt-4o-mini-tts", "tts-1-hd"] {
                let resp = client
                    .post("https://api.openai.com/v1/audio/speech")
                    .bearer_auth(&api_key)
                    .json(&json!({
                        "model": model,
                        "input": trimmed,
                        "voice": oai_voice,
                        "response_format": "mp3"
                    }))
                    .send()
                    .await;
                match resp {
                    Ok(r) if r.status().is_success() => {
                        let bytes = r
                            .bytes()
                            .await
                            .map_err(|e| format!("Error leyendo audio OpenAI TTS: {}", e))?;
                        let out_name = format!("{}_voice.mp3", scene_id);
                        tokio::fs::write(project_dir.join(&out_name), &bytes)
                            .await
                            .map_err(|e| format!("Error guardando audio OpenAI: {}", e))?;
                        return Ok(Some(out_name));
                    }
                    Ok(r) => {
                        let st = r.status();
                        let body = r.text().await.unwrap_or_default();
                        last_err = format!("OpenAI {} HTTP {}: {}", model, st, body);
                    }
                    Err(e) => {
                        last_err = format!("Error de red OpenAI TTS: {}", e);
                    }
                }
            }
            Err(last_err)
        }
        "elevenlabs" => {
            let api_key = elevenlabs_key
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    "No tenés API key de ElevenLabs cargada. Configurala en Ajustes de Voz / Video Studio."
                        .to_string()
                })?
                .to_string();
            let el_voice = if voice_id.trim().is_empty()
                || voice_id.contains("Neural")
                || voice_id == "onyx"
            {
                "EXAVITQu4vr4xnSDxMaL"
            } else {
                voice_id.trim()
            };
            let safe_vid: String = el_voice
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                .collect();
            let client = build_http_client(45)?;
            let url = format!("https://api.elevenlabs.io/v1/text-to-speech/{}", safe_vid);
            let resp = client
                .post(&url)
                .header("xi-api-key", &api_key)
                .header("Accept", "audio/mpeg")
                .json(&json!({
                    "text": trimmed,
                    "model_id": "eleven_multilingual_v2",
                    "voice_settings": { "stability": 0.5, "similarity_boost": 0.75 }
                }))
                .send()
                .await
                .map_err(|e| format!("Error de red con ElevenLabs: {}", e))?;
            if !resp.status().is_success() {
                let status = resp.status();
                let body = resp.text().await.unwrap_or_default();
                return Err(format!("ElevenLabs HTTP {}: {}", status, body));
            }
            let bytes = resp
                .bytes()
                .await
                .map_err(|e| format!("Error leyendo audio ElevenLabs: {}", e))?;
            let out_name = format!("{}_voice.mp3", scene_id);
            tokio::fs::write(project_dir.join(&out_name), &bytes)
                .await
                .map_err(|e| format!("Error guardando audio ElevenLabs: {}", e))?;
            Ok(Some(out_name))
        }
        "local_tts" => {
            if let Some(ref base_url) = cfg.local_tts_url {
                let url = validate_local_endpoint_url(base_url, true)?;
                let speech_url = if url.ends_with("/v1") {
                    format!("{}/audio/speech", url)
                } else if url.ends_with("/audio/speech") || url.ends_with("/api/tts") {
                    url
                } else {
                    format!("{}/v1/audio/speech", url)
                };
                let client = build_http_client(45)?;
                let resp = client
                    .post(&speech_url)
                    .json(&json!({
                        "model": "tts-1",
                        "input": trimmed,
                        "voice": voice_id,
                        "response_format": "mp3"
                    }))
                    .send()
                    .await
                    .map_err(|e| {
                        format!("Error conectando con TTS local ({}): {}", speech_url, e)
                    })?;
                if !resp.status().is_success() {
                    let status = resp.status();
                    let body = resp.text().await.unwrap_or_default();
                    return Err(format!("TTS local devolvió HTTP {}: {}", status, body));
                }
                let ext = resp
                    .headers()
                    .get("content-type")
                    .and_then(|v| v.to_str().ok())
                    .map(|ct| if ct.contains("wav") { "wav" } else { "mp3" })
                    .unwrap_or("mp3");
                let bytes = resp
                    .bytes()
                    .await
                    .map_err(|e| format!("Error leyendo bytes de TTS local: {}", e))?;
                let out_name = format!("{}_voice.{}", scene_id, ext);
                tokio::fs::write(project_dir.join(&out_name), &bytes)
                    .await
                    .map_err(|e| format!("Error guardando audio local: {}", e))?;
                return Ok(Some(out_name));
            }

            // Fallback to local espeak-ng / espeak CLI if installed
            let out_name = format!("{}_voice.wav", scene_id);
            let out_path = project_dir.join(&out_name);
            for bin in ["espeak-ng", "espeak"] {
                if let Ok(out) = Command::new(bin)
                    .args(["-v", "es", "-w"])
                    .arg(&out_path)
                    .arg(trimmed)
                    .output()
                    .await
                {
                    if out.status.success() && out_path.exists() {
                        return Ok(Some(out_name));
                    }
                }
            }
            Err("TTS local sin configurar: cargá la URL de tu servidor TTS local (Piper/Kokoro) en Ajustes de Video Studio o elegí Edge TTS (Gratis).".to_string())
        }
        other => Err(format!("Motor de voz desconocido: '{}'", other)),
    }
}
