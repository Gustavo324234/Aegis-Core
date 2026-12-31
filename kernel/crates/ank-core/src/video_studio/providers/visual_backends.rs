use super::{
    build_http_client, emit_scene_progress, validate_local_endpoint_url, MAX_MEDIA_DOWNLOAD_BYTES,
};
use crate::video_studio::types::ProgressCallback;
use base64::Engine as _;
use futures_util::StreamExt;
use reqwest::Client;
use serde_json::{json, Value};
use std::path::Path;
use tracing::{info, warn};

pub(super) async fn download_bounded_media(
    client: &Client,
    url: &str,
    google_api_key: Option<&str>,
) -> Result<Vec<u8>, String> {
    let mut req = client.get(url);
    if let Some(k) = google_api_key {
        req = req.header("x-goog-api-key", k);
    }
    let resp = req
        .send()
        .await
        .map_err(|e| format!("Error descargando media ({}): {}", url, e))?;
    if !resp.status().is_success() {
        return Err(format!("Error HTTP descargando media: {}", resp.status()));
    }
    let mut buf = Vec::new();
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let bytes = chunk.map_err(|e| format!("Error leyendo stream multimedia: {}", e))?;
        if buf.len() + bytes.len() > MAX_MEDIA_DOWNLOAD_BYTES {
            return Err("El archivo multimedia excede el límite de 90 MB".to_string());
        }
        buf.extend_from_slice(&bytes);
    }
    if buf.is_empty() {
        return Err("El servidor devolvió un archivo multimedia vacío".to_string());
    }
    Ok(buf)
}

pub(super) async fn generate_with_pollinations_ai(
    prompt_text: &str,
    aspect_ratio: &str,
    scene_idx: usize,
    project_dir: &Path,
    scene_id: &str,
) -> Result<(String, String), String> {
    let (req_w, req_h) = match aspect_ratio {
        "16:9" => (1280u32, 720u32),
        "1:1" => (1024u32, 1024u32),
        _ => (720u32, 1280u32),
    };
    let short_prompt: String = prompt_text.trim().chars().take(280).collect();
    let full_prompt = format!(
        "{}, sleek dark-mode commercial aesthetic, high contrast cinematic lighting, no text, no watermark",
        if short_prompt.is_empty() {
            "futuristic neon technology workspace"
        } else {
            short_prompt.as_str()
        }
    );
    let seed = 1000u32 + (scene_idx as u32) * 137;
    let encoded = urlencoding::encode(&full_prompt);
    let urls = [
        format!(
            "https://image.pollinations.ai/prompt/{}?width={}&height={}&nologo=true&seed={}&model=flux",
            encoded, req_w, req_h, seed
        ),
        format!(
            "https://image.pollinations.ai/prompt/{}?width={}&height={}&nologo=true&seed={}",
            encoded, req_w, req_h, seed
        ),
    ];

    let client = build_http_client(40)?;
    let mut last_err = String::from("Pollinations AI no respondió");

    for url in urls {
        match client.get(&url).send().await {
            Ok(resp) if resp.status().is_success() => {
                let ctype = resp
                    .headers()
                    .get(reqwest::header::CONTENT_TYPE)
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if !ctype.is_empty() && !ctype.starts_with("image/") {
                    last_err = format!("Pollinations devolvió tipo inesperado: {}", ctype);
                    continue;
                }
                match resp.bytes().await {
                    Ok(bytes) if bytes.len() >= 4096 => {
                        let out_name = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
                            format!("{}_visual.png", scene_id)
                        } else {
                            format!("{}_visual.jpg", scene_id)
                        };
                        tokio::fs::write(project_dir.join(&out_name), &bytes)
                            .await
                            .map_err(|e| {
                                format!("Error guardando imagen de Pollinations: {}", e)
                            })?;
                        return Ok((out_name, "image".to_string()));
                    }
                    Ok(bytes) => {
                        last_err = format!(
                            "Imagen Pollinations demasiado pequeña ({} bytes)",
                            bytes.len()
                        );
                    }
                    Err(e) => {
                        last_err = format!("Error leyendo imagen Pollinations: {}", e);
                    }
                }
            }
            Ok(resp) => {
                last_err = format!("Pollinations AI HTTP {}", resp.status());
            }
            Err(e) => {
                last_err = format!("Error conectando a Pollinations AI: {}", e);
            }
        }
    }

    Err(last_err)
}

pub(super) async fn fetch_pixabay_stock_media(
    api_key: &str,
    query: &str,
    aspect_ratio: &str,
    scene_idx: usize,
    project_dir: &Path,
    scene_id: &str,
) -> Result<(String, String), String> {
    let client = build_http_client(45)?;
    let orientation = match aspect_ratio {
        "16:9" => "horizontal",
        _ => "vertical",
    };

    let primary_q: String = query.trim().chars().take(80).collect();
    let mut queries = Vec::new();
    if !primary_q.is_empty() {
        queries.push(primary_q);
    }
    if queries
        .first()
        .map(|s| !s.eq_ignore_ascii_case("technology abstract"))
        .unwrap_or(true)
    {
        queries.push("technology abstract".to_string());
    }

    for q in &queries {
        let video_url = format!(
            "https://pixabay.com/api/videos/?key={}&q={}&per_page=5&safesearch=true",
            urlencoding::encode(api_key),
            urlencoding::encode(q)
        );
        let v_resp = client
            .get(&video_url)
            .send()
            .await
            .map_err(|e| format!("Error buscando video en Pixabay: {}", e))?;
        if !v_resp.status().is_success() {
            return Err(format!("Pixabay API HTTP {}", v_resp.status()));
        }
        let v_body: Value = v_resp
            .json()
            .await
            .map_err(|e| format!("Respuesta inválida de Pixabay: {}", e))?;
        if let Some(hits) = v_body.get("hits").and_then(Value::as_array) {
            if !hits.is_empty() {
                let chosen = &hits[scene_idx % hits.len()];
                let mp4_url = chosen
                    .get("videos")
                    .and_then(|v| {
                        v.get("medium")
                            .or_else(|| v.get("large"))
                            .or_else(|| v.get("small"))
                    })
                    .and_then(|tier| tier.get("url"))
                    .and_then(Value::as_str);
                if let Some(url_str) = mp4_url.filter(|s| !s.trim().is_empty()) {
                    let bytes = download_bounded_media(&client, url_str, None).await?;
                    let out_name = format!("{}_visual.mp4", scene_id);
                    let _ = tokio::fs::remove_file(
                        project_dir.join(format!("{}_overlay.png", scene_id)),
                    )
                    .await;
                    tokio::fs::write(project_dir.join(&out_name), &bytes)
                        .await
                        .map_err(|e| format!("Error guardando clip de Pixabay: {}", e))?;
                    return Ok((out_name, "video".to_string()));
                }
            }
        }

        // Photo fallback on Pixabay
        let photo_url = format!(
            "https://pixabay.com/api/?key={}&q={}&orientation={}&image_type=photo&per_page=5&safesearch=true",
            urlencoding::encode(api_key),
            urlencoding::encode(q),
            orientation
        );
        let p_resp = client
            .get(&photo_url)
            .send()
            .await
            .map_err(|e| format!("Error buscando foto en Pixabay: {}", e))?;
        if !p_resp.status().is_success() {
            return Err(format!("Pixabay API HTTP {}", p_resp.status()));
        }
        let p_body: Value = p_resp.json().await.unwrap_or(Value::Null);
        if let Some(hits) = p_body.get("hits").and_then(Value::as_array) {
            if !hits.is_empty() {
                let chosen = &hits[scene_idx % hits.len()];
                let img_url = chosen
                    .get("largeImageURL")
                    .or_else(|| chosen.get("webformatURL"))
                    .and_then(Value::as_str);
                if let Some(url_str) = img_url.filter(|s| !s.trim().is_empty()) {
                    let bytes = download_bounded_media(&client, url_str, None).await?;
                    let out_name = format!("{}_visual.jpg", scene_id);
                    tokio::fs::write(project_dir.join(&out_name), &bytes)
                        .await
                        .map_err(|e| format!("Error guardando foto de Pixabay: {}", e))?;
                    return Ok((out_name, "image".to_string()));
                }
            }
        }
    }

    Err(format!(
        "Pixabay no encontró clips ni fotos para '{}'; editá los keywords de la escena.",
        query
    ))
}

pub(super) async fn generate_with_gemini_imagen(
    api_key: &str,
    prompt: &str,
    aspect_ratio: &str,
    project_dir: &Path,
    scene_id: &str,
) -> Result<(String, String), String> {
    let client = build_http_client(65)?;
    let imagen_aspect = match aspect_ratio {
        "16:9" => "16:9",
        "1:1" => "1:1",
        _ => "9:16",
    };
    let clean_art_prompt = format!(
        "Cinematic dark-mode modern commercial 3D/editorial visual artwork, dramatic studio volumetric lighting, \
        clean dark negative space near top and bottom margins for crisp text overlay, strict NO TEXT, NO LETTERS, NO WORDS, NO WATERMARK: {}",
        prompt
    );

    for model in ["imagen-4.0-generate-001", "imagen-3.0-generate-002"] {
        let url = format!(
            "https://generativelanguage.googleapis.com/v1beta/models/{}:predict",
            model
        );
        let resp = client
            .post(&url)
            .header("x-goog-api-key", api_key)
            .json(&json!({
                "instances": [{ "prompt": clean_art_prompt }],
                "parameters": {
                    "sampleCount": 1,
                    "aspectRatio": imagen_aspect
                }
            }))
            .send()
            .await;

        if let Ok(r) = resp {
            if r.status().is_success() {
                if let Ok(val) = r.json::<Value>().await {
                    if let Some(b64) = val
                        .get("predictions")
                        .and_then(Value::as_array)
                        .and_then(|arr| arr.first())
                        .and_then(|p| p.get("bytesBase64Encoded"))
                        .and_then(Value::as_str)
                    {
                        let decoded = base64::engine::general_purpose::STANDARD
                            .decode(b64)
                            .map_err(|e| format!("Error decodificando Imagen Base64: {}", e))?;
                        let out_name = format!("{}_visual.png", scene_id);
                        tokio::fs::write(project_dir.join(&out_name), &decoded)
                            .await
                            .map_err(|e| format!("Error guardando imagen Gemini: {}", e))?;
                        return Ok((out_name, "image".to_string()));
                    }
                }
            } else {
                let code = r.status();
                let txt = r.text().await.unwrap_or_default();
                warn!("Gemini Imagen {} returned {}: {}", model, code, txt);
            }
        }
    }

    // Fallback to Gemini native image generation models with explicit aspectRatio
    let mut last_err = String::from("No se pudo generar imagen con los modelos Gemini disponibles");
    for model in [
        "gemini-2.5-flash-image",
        "gemini-3-pro-image-preview",
        "gemini-2.0-flash-exp-image-generation",
    ] {
        for attempt in 0..2 {
            if attempt > 0 {
                tokio::time::sleep(std::time::Duration::from_secs(3)).await;
            }
            let url = format!(
                "https://generativelanguage.googleapis.com/v1beta/models/{}:generateContent",
                model
            );
            let resp = client
                .post(&url)
                .header("x-goog-api-key", api_key)
                .json(&json!({
                    "contents": [{ "parts": [{ "text": clean_art_prompt }] }],
                    "generationConfig": {
                        "responseModalities": ["IMAGE", "TEXT"],
                        "imageConfig": { "aspectRatio": imagen_aspect }
                    }
                }))
                .send()
                .await;

            match resp {
                Ok(r) if r.status().is_success() => {
                    if let Ok(val) = r.json::<Value>().await {
                        if let Some(parts) = val
                            .get("candidates")
                            .and_then(Value::as_array)
                            .and_then(|c| c.first())
                            .and_then(|c| c.get("content"))
                            .and_then(|c| c.get("parts"))
                            .and_then(Value::as_array)
                        {
                            for part in parts {
                                if let Some(inline) = part.get("inlineData") {
                                    if let Some(b64) = inline.get("data").and_then(Value::as_str) {
                                        let mime = inline
                                            .get("mimeType")
                                            .and_then(Value::as_str)
                                            .unwrap_or("image/png");
                                        let ext = if mime.contains("jpeg") || mime.contains("jpg") {
                                            "jpg"
                                        } else {
                                            "png"
                                        };
                                        let decoded = base64::engine::general_purpose::STANDARD
                                            .decode(b64)
                                            .map_err(|e| {
                                                format!("Error base64 Gemini Image: {}", e)
                                            })?;
                                        let out_name = format!("{}_visual.{}", scene_id, ext);
                                        tokio::fs::write(project_dir.join(&out_name), &decoded)
                                            .await
                                            .map_err(|e| {
                                                format!("Error guardando imagen: {}", e)
                                            })?;
                                        return Ok((out_name, "image".to_string()));
                                    }
                                }
                            }
                        }
                    }
                    break;
                }
                Ok(r) => {
                    let code = r.status();
                    let txt = r.text().await.unwrap_or_default();
                    last_err = format!("Gemini Imagen/Image HTTP {}: {}", code, txt);
                    if code.as_u16() == 429 && attempt == 0 {
                        continue;
                    }
                    break;
                }
                Err(e) => {
                    last_err = format!("Error de red Gemini Imagen: {}", e);
                    break;
                }
            }
        }
    }

    Err(last_err)
}

pub(super) async fn generate_with_openai_image(
    api_key: &str,
    prompt: &str,
    aspect_ratio: &str,
    project_dir: &Path,
    scene_id: &str,
) -> Result<(String, String), String> {
    let client = build_http_client(75)?;
    let (gpt_size, dalle_size) = match aspect_ratio {
        "16:9" => ("1536x1024", "1792x1024"),
        "1:1" => ("1024x1024", "1024x1024"),
        _ => ("1024x1536", "1024x1792"),
    };

    let mut last_err = String::new();
    for (model, size) in [("gpt-image-1", gpt_size), ("dall-e-3", dalle_size)] {
        let resp = client
            .post("https://api.openai.com/v1/images/generations")
            .bearer_auth(api_key)
            .json(&json!({
                "model": model,
                "prompt": prompt,
                "n": 1,
                "size": size
            }))
            .send()
            .await;

        match resp {
            Ok(r) if r.status().is_success() => {
                let val: Value = r
                    .json()
                    .await
                    .map_err(|e| format!("Respuesta JSON inválida OpenAI Image: {}", e))?;
                if let Some(first) = val
                    .get("data")
                    .and_then(Value::as_array)
                    .and_then(|arr| arr.first())
                {
                    if let Some(b64) = first.get("b64_json").and_then(Value::as_str) {
                        let decoded = base64::engine::general_purpose::STANDARD
                            .decode(b64)
                            .map_err(|e| format!("Error decodificando imagen OpenAI: {}", e))?;
                        let out_name = format!("{}_visual.png", scene_id);
                        tokio::fs::write(project_dir.join(&out_name), &decoded)
                            .await
                            .map_err(|e| format!("Error guardando imagen OpenAI: {}", e))?;
                        return Ok((out_name, "image".to_string()));
                    }
                    if let Some(url) = first.get("url").and_then(Value::as_str) {
                        let bytes = download_bounded_media(&client, url, None).await?;
                        let out_name = format!("{}_visual.png", scene_id);
                        tokio::fs::write(project_dir.join(&out_name), &bytes)
                            .await
                            .map_err(|e| format!("Error guardando imagen OpenAI: {}", e))?;
                        return Ok((out_name, "image".to_string()));
                    }
                }
            }
            Ok(r) => {
                let st = r.status();
                let txt = r.text().await.unwrap_or_default();
                last_err = format!("OpenAI {} HTTP {}: {}", model, st, txt);
            }
            Err(e) => {
                last_err = format!("Error de red OpenAI Image: {}", e);
            }
        }
    }

    Err(last_err)
}

pub(super) async fn generate_with_google_veo(
    api_key: &str,
    prompt: &str,
    aspect_ratio: &str,
    project_id: &str,
    scene_id: &str,
    project_dir: &Path,
    progress_cb: &Option<ProgressCallback>,
) -> Result<(String, String), String> {
    let client = build_http_client(60)?;
    let veo_aspect = match aspect_ratio {
        "16:9" => "16:9",
        _ => "9:16",
    };

    let mut op_name: Option<String> = None;
    let mut start_err = String::new();

    for model in ["veo-2.0-generate-001", "veo-3.0-generate-preview"] {
        let url = format!(
            "https://generativelanguage.googleapis.com/v1beta/models/{}:predictLongRunning",
            model
        );
        let resp = client
            .post(&url)
            .header("x-goog-api-key", api_key)
            .json(&json!({
                "instances": [{ "prompt": prompt }],
                "parameters": {
                    "aspectRatio": veo_aspect,
                    "personGeneration": "allow_adult"
                }
            }))
            .send()
            .await;

        match resp {
            Ok(r) if r.status().is_success() => {
                let val: Value = r.json().await.unwrap_or(Value::Null);
                if let Some(name) = val.get("name").and_then(Value::as_str) {
                    op_name = Some(name.to_string());
                    info!("Started Google Veo job '{}' using model {}", name, model);
                    break;
                }
            }
            Ok(r) => {
                let st = r.status();
                let body = r.text().await.unwrap_or_default();
                start_err = format!(
                    "Google Veo ({}) devolvió HTTP {}. Verificá que tu clave Gemini tenga facturación/acceso a Veo habilitado (si no, podés usar Gemini Imagen, Stock o Placas Animadas). Detalle: {}",
                    model, st, body
                );
            }
            Err(e) => {
                start_err = format!("Error iniciando Google Veo: {}", e);
            }
        }
    }

    let op = op_name.ok_or(start_err)?;
    let poll_url = format!("https://generativelanguage.googleapis.com/v1beta/{}", op);

    for attempt in 0..45 {
        tokio::time::sleep(std::time::Duration::from_secs(4)).await;
        let pct = 0.25 + ((attempt as f32 / 45.0) * 0.55);
        emit_scene_progress(
            progress_cb,
            project_id,
            scene_id,
            pct,
            &format!("Renderizando video en Google Veo ({}/45)...", attempt + 1),
        );

        let r = client
            .get(&poll_url)
            .header("x-goog-api-key", api_key)
            .send()
            .await
            .map_err(|e| format!("Error consultando estado de Google Veo: {}", e))?;
        let val: Value = r
            .json()
            .await
            .map_err(|e| format!("Respuesta inválida al consultar Google Veo: {}", e))?;

        if val.get("done").and_then(Value::as_bool) == Some(true) {
            if let Some(err) = val.get("error") {
                return Err(format!("Google Veo falló: {}", err));
            }
            let uri = val
                .pointer("/response/generateVideoResponse/generatedSamples/0/video/uri")
                .or_else(|| val.pointer("/response/generatedVideos/0/video/uri"))
                .and_then(Value::as_str)
                .ok_or_else(|| format!("Google Veo completó sin URI de video: {}", val))?;

            let bytes = download_bounded_media(&client, uri, Some(api_key)).await?;
            let out_name = format!("{}_visual.mp4", scene_id);
            tokio::fs::write(project_dir.join(&out_name), &bytes)
                .await
                .map_err(|e| format!("Error guardando MP4 de Google Veo: {}", e))?;
            return Ok((out_name, "video".to_string()));
        }
    }

    Err("Timeout esperando respuesta de Google Veo (>3 minutos).".to_string())
}

/// Supports local GPU inference backends cleanly:
/// - `comfyui` (or port 8188): /object_info/CheckpointLoaderSimple + /prompt + /history + /view
/// - `a1111` (or port 7860): /sdapi/v1/txt2img
/// - `openai_image`: /v1/images/generations
pub async fn generate_with_local_ai(
    base_url: &str,
    mode: &str,
    prompt: &str,
    width: u32,
    height: u32,
    project_dir: &Path,
    scene_id: &str,
) -> Result<(String, String), String> {
    let clean_base = base_url.trim_end_matches('/');
    let resolved_mode = if mode == "auto" {
        if clean_base.contains(":8188") || clean_base.contains("comfy") {
            "comfyui"
        } else if clean_base.contains(":7860") || clean_base.contains("sdapi") {
            "a1111"
        } else {
            "openai_image"
        }
    } else {
        mode
    };

    let client = build_http_client(120)?;
    let snap_w = ((width.min(1024) / 64).max(8)) * 64;
    let snap_h = ((height.min(1024) / 64).max(8)) * 64;

    match resolved_mode {
        "a1111" => {
            let resp = client
                .post(format!("{}/sdapi/v1/txt2img", clean_base))
                .json(&json!({
                    "prompt": prompt,
                    "negative_prompt": "blurry, watermark, low quality, deformed text",
                    "width": snap_w,
                    "height": snap_h,
                    "steps": 20,
                    "cfg_scale": 7.0
                }))
                .send()
                .await
                .map_err(|e| {
                    format!(
                        "No se pudo conectar con IA local Automatic1111 ({}): {}",
                        clean_base, e
                    )
                })?;
            if !resp.status().is_success() {
                return Err(format!("Automatic1111 devolvió HTTP {}", resp.status()));
            }
            let val: Value = resp
                .json()
                .await
                .map_err(|e| format!("JSON inválido desde Automatic1111: {}", e))?;
            let b64 = val
                .get("images")
                .and_then(Value::as_array)
                .and_then(|arr| arr.first())
                .and_then(Value::as_str)
                .ok_or_else(|| "Automatic1111 no devolvió imágenes".to_string())?;
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(b64)
                .map_err(|e| format!("Error decodificando imagen local: {}", e))?;
            let out_name = format!("{}_visual.png", scene_id);
            tokio::fs::write(project_dir.join(&out_name), &bytes)
                .await
                .map_err(|e| format!("Error guardando imagen local: {}", e))?;
            Ok((out_name, "image".to_string()))
        }
        "comfyui" => {
            // Auto-discover first checkpoint loaded in ComfyUI
            let ckpt_resp = client
                .get(format!("{}/object_info/CheckpointLoaderSimple", clean_base))
                .send()
                .await
                .map_err(|e| format!("No se pudo conectar con ComfyUI en {}: {}", clean_base, e))?;
            if !ckpt_resp.status().is_success() {
                return Err(format!("ComfyUI devolvió HTTP {}", ckpt_resp.status()));
            }
            let ckpt_json: Value = ckpt_resp.json().await.unwrap_or(Value::Null);
            let ckpt_name = ckpt_json
                .pointer("/CheckpointLoaderSimple/input/required/ckpt_name/0/0")
                .and_then(Value::as_str)
                .unwrap_or("v1-5-pruned-emaonly.safetensors")
                .to_string();

            let seed = (uuid::Uuid::new_v4().as_u128() & 0x7FFF_FFFF) as u64;
            let workflow = json!({
                "3": {
                    "inputs": {
                        "seed": seed,
                        "steps": 20,
                        "cfg": 7.5,
                        "sampler_name": "euler",
                        "scheduler": "normal",
                        "denoise": 1,
                        "model": ["4", 0],
                        "positive": ["6", 0],
                        "negative": ["7", 0],
                        "latent_image": ["5", 0]
                    },
                    "class_type": "KSampler"
                },
                "4": {
                    "inputs": { "ckpt_name": ckpt_name },
                    "class_type": "CheckpointLoaderSimple"
                },
                "5": {
                    "inputs": { "width": snap_w, "height": snap_h, "batch_size": 1 },
                    "class_type": "EmptyLatentImage"
                },
                "6": {
                    "inputs": { "text": prompt, "clip": ["4", 1] },
                    "class_type": "CLIPTextEncode"
                },
                "7": {
                    "inputs": { "text": "blurry, lowres, watermark, ugly text", "clip": ["4", 1] },
                    "class_type": "CLIPTextEncode"
                },
                "8": {
                    "inputs": { "samples": ["3", 0], "vae": ["4", 2] },
                    "class_type": "VAEDecode"
                },
                "9": {
                    "inputs": { "filename_prefix": format!("aegis_{}", scene_id), "images": ["8", 0] },
                    "class_type": "SaveImage"
                }
            });

            let submit = client
                .post(format!("{}/prompt", clean_base))
                .json(&json!({ "prompt": workflow }))
                .send()
                .await
                .map_err(|e| format!("Error enviando workflow a ComfyUI: {}", e))?;
            if !submit.status().is_success() {
                return Err(format!("ComfyUI /prompt HTTP {}", submit.status()));
            }
            let submit_json: Value = submit
                .json()
                .await
                .map_err(|e| format!("JSON inválido de ComfyUI /prompt: {}", e))?;
            let prompt_id = submit_json
                .get("prompt_id")
                .and_then(Value::as_str)
                .ok_or_else(|| "ComfyUI no devolvió prompt_id".to_string())?
                .to_string();

            for _ in 0..45 {
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                let hist_r = client
                    .get(format!("{}/history/{}", clean_base, prompt_id))
                    .send()
                    .await
                    .map_err(|e| format!("Error consultando historial ComfyUI: {}", e))?;
                let hist_val: Value = hist_r.json().await.unwrap_or(Value::Null);
                if let Some(images) = hist_val
                    .pointer(&format!("/{}/outputs/9/images", prompt_id))
                    .and_then(Value::as_array)
                {
                    if let Some(first) = images.first() {
                        let filename = first.get("filename").and_then(Value::as_str).unwrap_or("");
                        let subfolder =
                            first.get("subfolder").and_then(Value::as_str).unwrap_or("");
                        let img_type = first
                            .get("type")
                            .and_then(Value::as_str)
                            .unwrap_or("output");
                        if !filename.is_empty() {
                            let view_url = format!(
                                "{}/view?filename={}&subfolder={}&type={}",
                                clean_base,
                                urlencoding::encode(filename),
                                urlencoding::encode(subfolder),
                                urlencoding::encode(img_type)
                            );
                            let bytes = download_bounded_media(&client, &view_url, None).await?;
                            let out_name = format!("{}_visual.png", scene_id);
                            tokio::fs::write(project_dir.join(&out_name), &bytes)
                                .await
                                .map_err(|e| format!("Error guardando imagen ComfyUI: {}", e))?;
                            return Ok((out_name, "image".to_string()));
                        }
                    }
                }
            }
            Err("Timeout esperando imagen de ComfyUI local".to_string())
        }
        _ => {
            // OpenAI-compatible local image endpoint
            let endpoint = if clean_base.ends_with("/v1") {
                format!("{}/images/generations", clean_base)
            } else if clean_base.ends_with("/images/generations") {
                clean_base.to_string()
            } else {
                format!("{}/v1/images/generations", clean_base)
            };
            let resp = client
                .post(&endpoint)
                .json(&json!({
                    "prompt": prompt,
                    "n": 1,
                    "size": format!("{}x{}", snap_w, snap_h)
                }))
                .send()
                .await
                .map_err(|e| {
                    format!(
                        "No se pudo conectar con endpoint local ({}): {}",
                        endpoint, e
                    )
                })?;
            if !resp.status().is_success() {
                return Err(format!("Endpoint local devolvió HTTP {}", resp.status()));
            }
            let val: Value = resp
                .json()
                .await
                .map_err(|e| format!("JSON inválido desde endpoint local: {}", e))?;
            if let Some(first) = val
                .get("data")
                .and_then(Value::as_array)
                .and_then(|arr| arr.first())
            {
                if let Some(b64) = first.get("b64_json").and_then(Value::as_str) {
                    let bytes = base64::engine::general_purpose::STANDARD
                        .decode(b64)
                        .map_err(|e| format!("Base64 inválido desde endpoint local: {}", e))?;
                    let out_name = format!("{}_visual.png", scene_id);
                    tokio::fs::write(project_dir.join(&out_name), &bytes)
                        .await
                        .map_err(|e| format!("Error guardando imagen local: {}", e))?;
                    return Ok((out_name, "image".to_string()));
                }
                if let Some(url) = first.get("url").and_then(Value::as_str) {
                    let validated_img_url = validate_local_endpoint_url(url, false)?;
                    let bytes = download_bounded_media(&client, &validated_img_url, None).await?;
                    let out_name = format!("{}_visual.png", scene_id);
                    tokio::fs::write(project_dir.join(&out_name), &bytes)
                        .await
                        .map_err(|e| format!("Error guardando imagen local: {}", e))?;
                    return Ok((out_name, "image".to_string()));
                }
            }
            Err(
                "El endpoint local no devolvió ninguna imagen en formato OpenAI `data[0]`"
                    .to_string(),
            )
        }
    }
}
