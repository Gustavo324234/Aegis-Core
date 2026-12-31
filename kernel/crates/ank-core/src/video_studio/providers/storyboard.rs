use super::{build_http_client, resolve_provider_key};
use crate::chal::drivers::cloud::CloudProxyDriver;
use crate::chal::drivers::siren::whisper_local::is_safe_whisper_model_id;
use crate::chal::{ChatMessage, ChatRole, InferenceDriver};
use crate::router::{CognitiveRouter, KeyPool};
use crate::video_studio::store::{new_id, split_text_to_scenes};
use crate::video_studio::types::VideoScene;
use futures_util::StreamExt;
use reqwest::Client;
use serde_json::Value;
use std::path::Path;
use std::sync::Arc;
use tokio::process::Command;

/// Optional Whisper word-level timestamp transcription for a scene or full track.
pub async fn transcribe_audio_word_timings(
    subtitle_engine: &str,
    audio_path: &Path,
    data_dir: &Path,
    tenant_id: &str,
    key_pool: Option<&Arc<KeyPool>>,
) -> Result<Option<Vec<(f64, f64, String)>>, String> {
    if subtitle_engine == "scene_auto" || subtitle_engine == "disabled" {
        return Ok(None);
    }
    if subtitle_engine == "whisper_local" {
        // Check local whisper binary & model cleanly
        let models_dir = data_dir.join("models");
        let chosen_model = ["base", "tiny", "small", "medium", "large-v3"]
            .into_iter()
            .find(|id| {
                is_safe_whisper_model_id(id) && models_dir.join(format!("ggml-{}.bin", id)).exists()
            });
        let Some(model_id) = chosen_model else {
            return Ok(None);
        };
        let model_path = models_dir.join(format!("ggml-{}.bin", model_id));
        for bin in ["whisper-cli", "whisper"] {
            if let Ok(out) = Command::new(bin)
                .arg("-m")
                .arg(&model_path)
                .arg("-f")
                .arg(audio_path)
                .args(["-l", "auto", "-oj", "-np"])
                .output()
                .await
            {
                if out.status.success() {
                    let json_sidecar = audio_path.with_extension("wav.json");
                    let raw = if json_sidecar.exists() {
                        let txt = tokio::fs::read_to_string(&json_sidecar).await.ok();
                        let _ = tokio::fs::remove_file(&json_sidecar).await;
                        txt.unwrap_or_default()
                    } else {
                        String::from_utf8_lossy(&out.stdout).to_string()
                    };
                    if let Ok(parsed) = serde_json::from_str::<Value>(&raw) {
                        if let Some(segs) = parsed.get("transcription").and_then(Value::as_array) {
                            let mut words = Vec::new();
                            for seg in segs {
                                let start_ms = seg
                                    .pointer("/offsets/from")
                                    .and_then(Value::as_f64)
                                    .unwrap_or(0.0);
                                let end_ms = seg
                                    .pointer("/offsets/to")
                                    .and_then(Value::as_f64)
                                    .unwrap_or(start_ms + 500.0);
                                let txt =
                                    seg.get("text").and_then(Value::as_str).unwrap_or("").trim();
                                if !txt.is_empty() {
                                    words.push((
                                        start_ms / 1000.0,
                                        end_ms / 1000.0,
                                        txt.to_string(),
                                    ));
                                }
                            }
                            if !words.is_empty() {
                                return Ok(Some(words));
                            }
                        }
                    }
                }
            }
        }
        return Ok(None);
    }

    let (endpoint, model, api_key) = match subtitle_engine {
        "groq_whisper" => {
            let Some(k) = resolve_provider_key("groq", tenant_id, key_pool).await else {
                return Ok(None);
            };
            (
                "https://api.groq.com/openai/v1/audio/transcriptions",
                "whisper-large-v3-turbo",
                k,
            )
        }
        "openai_whisper" => {
            let Some(k) = resolve_provider_key("openai", tenant_id, key_pool).await else {
                return Ok(None);
            };
            (
                "https://api.openai.com/v1/audio/transcriptions",
                "whisper-1",
                k,
            )
        }
        _ => return Ok(None),
    };

    let bytes = tokio::fs::read(audio_path)
        .await
        .map_err(|e| format!("Error leyendo audio para Whisper: {}", e))?;
    let fname = audio_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("audio.mp3")
        .to_string();

    let part = reqwest::multipart::Part::bytes(bytes)
        .file_name(fname)
        .mime_str("audio/mpeg")
        .map_err(|e| format!("Multipart MIME error: {}", e))?;
    let form = reqwest::multipart::Form::new()
        .part("file", part)
        .text("model", model)
        .text("response_format", "verbose_json")
        .text("timestamp_granularities[]", "word")
        .text("timestamp_granularities[]", "segment");

    let client = build_http_client(45)?;
    let resp = client
        .post(endpoint)
        .bearer_auth(&api_key)
        .multipart(form)
        .send()
        .await
        .map_err(|e| format!("Error transcribiendo con Whisper: {}", e))?;

    if !resp.status().is_success() {
        return Ok(None);
    }
    let val: Value = resp.json().await.unwrap_or(Value::Null);
    if let Some(words_arr) = val.get("words").and_then(Value::as_array) {
        let mut out = Vec::new();
        for w in words_arr {
            let start = w.get("start").and_then(Value::as_f64).unwrap_or(0.0);
            let end = w.get("end").and_then(Value::as_f64).unwrap_or(start + 0.3);
            let word = w.get("word").and_then(Value::as_str).unwrap_or("").trim();
            if !word.is_empty() {
                out.push((start, end, word.to_string()));
            }
        }
        if !out.is_empty() {
            return Ok(Some(out));
        }
    }
    if let Some(segs) = val.get("segments").and_then(Value::as_array) {
        let mut out = Vec::new();
        for s in segs {
            let start = s.get("start").and_then(Value::as_f64).unwrap_or(0.0);
            let end = s.get("end").and_then(Value::as_f64).unwrap_or(start + 1.0);
            let text = s.get("text").and_then(Value::as_str).unwrap_or("").trim();
            if !text.is_empty() {
                out.push((start, end, text.to_string()));
            }
        }
        if !out.is_empty() {
            return Ok(Some(out));
        }
    }
    Ok(None)
}

/// Uses active CognitiveRouter LLM (including fallback_chain) to break a topic/script into viral scenes,
/// falling back cleanly to deterministic structured scene extraction if unavailable.
pub async fn generate_storyboard_with_llm(
    router: Option<&Arc<tokio::sync::RwLock<CognitiveRouter>>>,
    tenant_id: &str,
    title: &str,
    source_text: &str,
    aspect_ratio: &str,
) -> Vec<VideoScene> {
    let deterministic = split_text_to_scenes(title, None, source_text, None, None);

    if let Some(router_lock) = router {
        let decision_opt = {
            let r = router_lock.read().await;
            let mut pcb =
                crate::pcb::PCB::new("storyboard-gen".to_string(), 10, source_text.to_string());
            pcb.tenant_id = Some(tenant_id.to_string());
            pcb.task_type = crate::pcb::TaskType::Planning;
            r.decide(&pcb).await.ok()
        };

        if let Some(decision) = decision_opt {
            let sys = ChatMessage {
                role: ChatRole::System,
                content: Some(
                    "Sos un director creativo experto en Reels/TikTok/Shorts publicitarios en español. Devolvé ÚNICAMENTE un JSON válido con un array llamado `scenes`: \
                    [{\"title\":\"título corto 1-3 palabras\",\"narration_text\":\"locución natural y directa en español de 9 a 16 palabras lista para decir en voz alta\",\"on_screen_text\":\"titular impacto 3 a 5 palabras SIN puntos suspensivos\",\"visual_prompt\":\"cinematic sleek dark-mode commercial 3D/tech visual description in English, clean composition, NO TEXT inside image\",\"stock_keywords\":\"2-3 English keywords for Pexels\",\"motion_effect\":\"zoom_in|zoom_out|pan_left\",\"duration_hint_secs\":4.0}]. \
                    REGLAS ESTRICTAS: 1) Respetá EXACTAMENTE la cantidad de escenas y cada tema enumerado por el usuario (si pidió 4 escenas o listó Hook/Módulos/Privacidad/CTA, generá las 4 escenas diferenciadas). \
                    2) NUNCA pongas meta-instrucciones como 'Video promocional vertical', 'Creame un proyecto', 'preset free_builtin' o 'Tono moderno' en narration_text. \
                    3) Sin markdown extra ni explicaciones fuera del JSON."
                        .to_string(),
                ),
                ..Default::default()
            };
            let usr = ChatMessage {
                role: ChatRole::User,
                content: Some(format!(
                    "Título: {}\nFormato: {}\nGuion/Pedido:\n{}",
                    title, aspect_ratio, source_text
                )),
                ..Default::default()
            };

            let mut candidates: Vec<(String, String, String)> = Vec::new();
            candidates.push((
                decision.api_url.clone(),
                decision.api_key.clone(),
                decision.model_id.clone(),
            ));
            for fb in decision.fallback_chain.iter().take(3) {
                candidates.push((fb.api_url.clone(), fb.api_key.clone(), fb.model_id.clone()));
            }

            let http_client = Arc::new(Client::new());
            for (api_url, api_key, model_id) in candidates {
                let driver =
                    CloudProxyDriver::new(Arc::clone(&http_client), api_url, api_key, model_id);
                if let Ok(mut stream) = driver
                    .generate_stream(vec![sys.clone(), usr.clone()], None, None)
                    .await
                {
                    let mut raw = String::new();
                    while let Some(chunk) = stream.next().await {
                        if let Ok(s) = chunk {
                            raw.push_str(&s);
                        }
                    }
                    if let Some(parsed) = parse_llm_storyboard_json(&raw) {
                        let has_meta = parsed.iter().any(|s| {
                            let l = s.narration_text.to_lowercase();
                            l.starts_with("video promocional")
                                || l.contains("free_builtin")
                                || l.contains("tono moderno")
                        });
                        let preserves_count =
                            deterministic.len() < 3 || parsed.len() >= deterministic.len();
                        if !parsed.is_empty() && !has_meta && preserves_count {
                            return parsed;
                        }
                    }
                }
            }
        }
    }

    deterministic
}

fn parse_llm_storyboard_json(raw: &str) -> Option<Vec<VideoScene>> {
    let trimmed = raw
        .trim()
        .trim_start_matches("```json")
        .trim_start_matches("```")
        .trim_end_matches("```")
        .trim();

    let val = serde_json::from_str::<Value>(trimmed).ok().or_else(|| {
        let start = trimmed.find('{').or_else(|| trimmed.find('['))?;
        let end = trimmed.rfind('}').or_else(|| trimmed.rfind(']'))?;
        if start > end {
            return None;
        }
        serde_json::from_str::<Value>(trimmed.get(start..=end)?).ok()
    })?;

    let arr = if let Some(a) = val.as_array() {
        a
    } else {
        val.get("scenes")?.as_array()?
    };

    let mut out = Vec::new();
    for (idx, item) in arr.iter().enumerate() {
        let narration = item
            .get("narration_text")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let title = item
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or("Escena")
            .trim()
            .to_string();
        if narration.is_empty() && title.is_empty() {
            continue;
        }
        out.push(VideoScene {
            id: new_id("scn"),
            order: idx,
            title,
            narration_text: narration.clone(),
            on_screen_text: item
                .get("on_screen_text")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string(),
            visual_prompt: item
                .get("visual_prompt")
                .and_then(Value::as_str)
                .unwrap_or(&narration)
                .trim()
                .to_string(),
            stock_keywords: item
                .get("stock_keywords")
                .and_then(Value::as_str)
                .unwrap_or("technology abstract minimal")
                .trim()
                .to_string(),
            duration_hint_secs: item
                .get("duration_hint_secs")
                .and_then(Value::as_f64)
                .unwrap_or(4.5)
                .clamp(2.5, 25.0),
            motion_effect: item
                .get("motion_effect")
                .and_then(Value::as_str)
                .unwrap_or("zoom_in")
                .to_string(),
            voice_override: None,
            visual_override: None,
            audio_file: None,
            visual_file: None,
            visual_kind: None,
            actual_audio_secs: None,
            status: "pending".to_string(),
            error: None,
        });
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::super::voice::{parse_sample_rate_from_mime, wrap_pcm16_to_wav};
    use super::super::{generate_with_local_ai, validate_local_endpoint_url};
    use tempfile::tempdir;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn test_wrap_pcm16_to_wav_and_sample_rate_parser() {
        assert_eq!(
            parse_sample_rate_from_mime("audio/L16;codec=pcm;rate=24000"),
            24_000
        );
        assert_eq!(parse_sample_rate_from_mime("audio/pcm; rate=48000"), 48_000);
        assert_eq!(parse_sample_rate_from_mime("audio/pcm"), 24_000);

        let wav = wrap_pcm16_to_wav(&[0x01, 0x02, 0x03, 0x04], 24_000, 1);
        assert_eq!(wav.len(), 48);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(&wav[36..40], b"data");
        assert_eq!(u32::from_le_bytes([wav[40], wav[41], wav[42], wav[43]]), 4);
    }

    #[test]
    fn test_validate_local_endpoint_url_policy() {
        assert!(validate_local_endpoint_url("http://127.0.0.1:8188/", true).is_ok());
        assert!(validate_local_endpoint_url("http://127.0.0.1:8188", false).is_err());
        assert!(validate_local_endpoint_url("https://api.example.com", false).is_ok());
        assert!(validate_local_endpoint_url("http://169.254.169.254/latest", true).is_err());
        assert!(validate_local_endpoint_url("http://user:pass@127.0.0.1:8188", true).is_err());
    }

    #[tokio::test]
    async fn test_local_ai_a1111_contract_mock_server() -> anyhow::Result<()> {
        let dir = tempdir()?;
        let tiny_png_b64 = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
        let payload = format!("{{\"images\":[\"{}\"]}}", tiny_png_b64);

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        let srv = tokio::spawn(async move {
            if let Ok((mut stream, _)) = listener.accept().await {
                let mut buf = [0u8; 2048];
                let _ = stream.read(&mut buf).await;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    payload.len(),
                    payload
                );
                let _ = stream.write_all(resp.as_bytes()).await;
                let _ = stream.shutdown().await;
            }
        });

        let base_url = format!("http://127.0.0.1:{}", addr.port());
        let (fname, kind) = generate_with_local_ai(
            &base_url,
            "a1111",
            "cyberpunk studio",
            1080,
            1920,
            dir.path(),
            "scn-test",
        )
        .await
        .map_err(|e| anyhow::anyhow!(e))?;

        assert_eq!(kind, "image");
        assert!(dir.path().join(&fname).exists());
        srv.abort();
        Ok(())
    }
}
