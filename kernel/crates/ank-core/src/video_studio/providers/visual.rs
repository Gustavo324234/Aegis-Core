use super::visual_backends::{
    download_bounded_media, fetch_pixabay_stock_media, generate_with_gemini_imagen,
    generate_with_google_veo, generate_with_local_ai, generate_with_openai_image,
    generate_with_pollinations_ai,
};
use super::{
    build_http_client, emit_scene_progress, resolve_provider_key, validate_local_endpoint_url,
};
use crate::router::KeyPool;
use crate::video_studio::runtime_deps::{ensure_helper_scripts, resolve_python_for_video};
use crate::video_studio::types::{
    aspect_dimensions, ProgressCallback, VideoModuleConfig, VideoScene,
};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::Arc;
use tokio::process::Command;
use tracing::warn;

/// Generates or downloads visual media (image or video clip) for one scene.
/// Returns `(filename, "image" | "video")`.
#[allow(clippy::too_many_arguments)]
pub async fn generate_scene_visual(
    engine: &str,
    scene: &VideoScene,
    scene_idx: usize,
    total_scenes: usize,
    aspect_ratio: &str,
    project_id: &str,
    project_dir: &Path,
    data_dir: &Path,
    tenant_id: &str,
    cfg: &VideoModuleConfig,
    key_pool: Option<&Arc<KeyPool>>,
    progress_cb: &Option<ProgressCallback>,
) -> Result<(String, String), String> {
    tokio::fs::create_dir_all(project_dir)
        .await
        .map_err(|e| format!("Failed to create project dir: {}", e))?;

    let (w, h) = aspect_dimensions(aspect_ratio);
    let prompt_text = if scene.visual_prompt.trim().is_empty() {
        scene.title.clone()
    } else {
        scene.visual_prompt.clone()
    };

    #[allow(clippy::too_many_arguments)]
    async fn invoke_render_card_script(
        data_dir: &Path,
        project_dir: &Path,
        scene: &VideoScene,
        scene_idx: usize,
        total_scenes: usize,
        w: u32,
        h: u32,
        mode: &str,
        out_name: &str,
    ) -> Result<(), String> {
        let (py_exe, _) = resolve_python_for_video(data_dir).await.ok_or_else(|| {
            "Entorno Python no encontrado; ejecutá el instalador automático de Video Studio."
                .to_string()
        })?;
        let scripts = ensure_helper_scripts(data_dir).await?;
        let script = scripts.join("render_card.py");
        let out_path = project_dir.join(out_name);
        let spec_path = project_dir.join(format!("{}_{}_spec.json", scene.id, mode));

        let badge = if total_scenes > 1 {
            format!("{:02} / {:02} · AEGIS", scene_idx + 1, total_scenes)
        } else {
            "AEGIS STUDIO".to_string()
        };
        let headline = if scene.on_screen_text.trim().is_empty() {
            scene.title.trim()
        } else {
            scene.on_screen_text.trim()
        };
        let spec = json!({
            "width": w,
            "height": h,
            "mode": mode,
            "scene_idx": scene_idx,
            "total_scenes": total_scenes.max(1),
            "badge": badge,
            "title": scene.title,
            "text": headline,
            "visual_prompt": scene.visual_prompt,
            "out": out_path.to_string_lossy(),
        });
        tokio::fs::write(&spec_path, spec.to_string())
            .await
            .map_err(|e| format!("Failed writing card spec: {}", e))?;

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
            .map_err(|e| format!("Error generando placa animada: {}", e))?;
        let _ = tokio::fs::remove_file(&spec_path).await;

        if !out.status.success() || !out_path.exists() {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            return Err(format!("Fallo generando placa gráfica: {}", err));
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    async fn maybe_write_hud_overlay(
        result: (String, String),
        data_dir: &Path,
        project_dir: &Path,
        scene: &VideoScene,
        scene_idx: usize,
        total_scenes: usize,
        w: u32,
        h: u32,
    ) -> (String, String) {
        let overlay_path = project_dir.join(format!("{}_overlay.png", scene.id));
        if result.1 == "image" {
            let overlay_name = format!("{}_overlay.png", scene.id);
            let _ = invoke_render_card_script(
                data_dir,
                project_dir,
                scene,
                scene_idx,
                total_scenes,
                w,
                h,
                "overlay",
                &overlay_name,
            )
            .await;
        } else {
            let _ = tokio::fs::remove_file(&overlay_path).await;
        }
        result
    }

    match engine {
        "kinetic_card" => {
            let out_name = format!("{}_visual.png", scene.id);
            let _ =
                tokio::fs::remove_file(project_dir.join(format!("{}_overlay.png", scene.id))).await;
            invoke_render_card_script(
                data_dir,
                project_dir,
                scene,
                scene_idx,
                total_scenes,
                w,
                h,
                "full",
                &out_name,
            )
            .await?;
            Ok((out_name, "image".to_string()))
        }
        "pollinations_ai" => {
            let res = generate_with_pollinations_ai(
                &prompt_text,
                aspect_ratio,
                scene_idx,
                project_dir,
                &scene.id,
            )
            .await?;
            Ok(maybe_write_hud_overlay(
                res,
                data_dir,
                project_dir,
                scene,
                scene_idx,
                total_scenes,
                w,
                h,
            )
            .await)
        }
        "pexels_stock" | "pixabay_stock" => {
            let api_key = cfg
                .pexels_api_key
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    "Configurá tu API key gratuita de Pixabay (o Pexels) en Claves & IA Local de Video Studio para usar Stock HD."
                        .to_string()
                })?;
            let query = if scene.stock_keywords.trim().is_empty() {
                scene.title.trim()
            } else {
                scene.stock_keywords.trim()
            };
            let is_pixabay = engine == "pixabay_stock"
                || api_key
                    .split_once('-')
                    .map(|(l, r)| {
                        !l.is_empty() && l.chars().all(|c| c.is_ascii_digit()) && !r.is_empty()
                    })
                    .unwrap_or(false);
            if is_pixabay {
                let res = fetch_pixabay_stock_media(
                    api_key,
                    query,
                    aspect_ratio,
                    scene_idx,
                    project_dir,
                    &scene.id,
                )
                .await?;
                return Ok(maybe_write_hud_overlay(
                    res,
                    data_dir,
                    project_dir,
                    scene,
                    scene_idx,
                    total_scenes,
                    w,
                    h,
                )
                .await);
            }
            let orientation = match aspect_ratio {
                "16:9" => "landscape",
                "1:1" => "square",
                _ => "portrait",
            };
            let client = build_http_client(45)?;
            let search_url = format!(
                "https://api.pexels.com/videos/search?query={}&orientation={}&per_page=3",
                urlencoding::encode(query),
                orientation
            );
            let resp = client
                .get(&search_url)
                .header("Authorization", api_key)
                .send()
                .await
                .map_err(|e| format!("Error buscando stock en Pexels: {}", e))?;
            if !resp.status().is_success() {
                return Err(format!("Pexels API HTTP {}", resp.status()));
            }
            let body: Value = resp
                .json()
                .await
                .map_err(|e| format!("Respuesta inválida de Pexels: {}", e))?;

            let pick_idx = scene_idx % 3;
            let videos = body.get("videos").and_then(Value::as_array);
            let video_url = videos
                .and_then(|arr| arr.get(pick_idx).or_else(|| arr.first()))
                .and_then(|v| v.get("video_files").and_then(Value::as_array))
                .and_then(|files| {
                    files
                        .iter()
                        .find(|f| {
                            f.get("file_type").and_then(Value::as_str) == Some("video/mp4")
                                && f.get("width").and_then(Value::as_u64).unwrap_or(0) >= 720
                        })
                        .or_else(|| files.first())
                })
                .and_then(|f| f.get("link").and_then(Value::as_str))
                .map(str::to_string);

            if let Some(mp4_url) = video_url {
                let bytes = download_bounded_media(&client, &mp4_url, None).await?;
                let out_name = format!("{}_visual.mp4", scene.id);
                let _ =
                    tokio::fs::remove_file(project_dir.join(format!("{}_overlay.png", scene.id)))
                        .await;
                tokio::fs::write(project_dir.join(&out_name), &bytes)
                    .await
                    .map_err(|e| format!("Error guardando clip de Pexels: {}", e))?;
                return Ok((out_name, "video".to_string()));
            }

            // Photo fallback on Pexels
            let photo_url = format!(
                "https://api.pexels.com/v1/search?query={}&orientation={}&per_page=3",
                urlencoding::encode(query),
                orientation
            );
            let p_resp = client
                .get(&photo_url)
                .header("Authorization", api_key)
                .send()
                .await
                .map_err(|e| format!("Error buscando foto en Pexels: {}", e))?;
            let p_body: Value = p_resp.json().await.unwrap_or(Value::Null);
            let img_url = p_body
                .get("photos")
                .and_then(Value::as_array)
                .and_then(|arr| arr.get(pick_idx).or_else(|| arr.first()))
                .and_then(|p| p.get("src"))
                .and_then(|src| {
                    src.get("large2x")
                        .or_else(|| src.get("large"))
                        .and_then(Value::as_str)
                })
                .ok_or_else(|| {
                    format!(
                        "Pexels no encontró clips ni fotos para '{}'; editá los keywords de la escena.",
                        query
                    )
                })?;
            let bytes = download_bounded_media(&client, img_url, None).await?;
            let out_name = format!("{}_visual.jpg", scene.id);
            tokio::fs::write(project_dir.join(&out_name), &bytes)
                .await
                .map_err(|e| format!("Error guardando foto Pexels: {}", e))?;
            Ok(maybe_write_hud_overlay(
                (out_name, "image".to_string()),
                data_dir,
                project_dir,
                scene,
                scene_idx,
                total_scenes,
                w,
                h,
            )
            .await)
        }
        "gemini_imagen" => {
            let api_key = resolve_provider_key("gemini", tenant_id, key_pool)
                .await
                .ok_or_else(|| {
                    "No tenés una API key de Gemini cargada en Proveedores para generar imágenes."
                        .to_string()
                })?;
            let res = generate_with_gemini_imagen(
                &api_key,
                &prompt_text,
                aspect_ratio,
                project_dir,
                &scene.id,
            )
            .await?;
            Ok(maybe_write_hud_overlay(
                res,
                data_dir,
                project_dir,
                scene,
                scene_idx,
                total_scenes,
                w,
                h,
            )
            .await)
        }
        "openai_image" => {
            let api_key = resolve_provider_key("openai", tenant_id, key_pool)
                .await
                .ok_or_else(|| {
                    "No tenés una API key de OpenAI cargada en Proveedores para OpenAI Images."
                        .to_string()
                })?;
            let res = generate_with_openai_image(
                &api_key,
                &prompt_text,
                aspect_ratio,
                project_dir,
                &scene.id,
            )
            .await?;
            Ok(maybe_write_hud_overlay(
                res,
                data_dir,
                project_dir,
                scene,
                scene_idx,
                total_scenes,
                w,
                h,
            )
            .await)
        }
        "google_veo" => {
            let api_key = resolve_provider_key("gemini", tenant_id, key_pool)
                .await
                .ok_or_else(|| {
                    "No tenés una API key de Gemini cargada en Proveedores para usar Google Veo."
                        .to_string()
                })?;
            emit_scene_progress(
                progress_cb,
                project_id,
                &scene.id,
                0.25,
                &format!(
                    "Generando clip con Google Veo para '{}' (puede demorar 30-90s)...",
                    scene.title
                ),
            );
            match generate_with_google_veo(
                &api_key,
                &prompt_text,
                aspect_ratio,
                project_id,
                &scene.id,
                project_dir,
                progress_cb,
            )
            .await
            {
                Ok(res) => {
                    let _ = tokio::fs::remove_file(
                        project_dir.join(format!("{}_overlay.png", scene.id)),
                    )
                    .await;
                    Ok(res)
                }
                Err(veo_err) => {
                    if veo_err.contains("HTTP 400")
                        || veo_err.contains("HTTP 403")
                        || veo_err.contains("HTTP 404")
                    {
                        warn!(
                            "Google Veo unavailable for scene '{}' ({}); falling back to Gemini Imagen",
                            scene.id, veo_err
                        );
                        let res = generate_with_gemini_imagen(
                            &api_key,
                            &prompt_text,
                            aspect_ratio,
                            project_dir,
                            &scene.id,
                        )
                        .await?;
                        Ok(maybe_write_hud_overlay(
                            res,
                            data_dir,
                            project_dir,
                            scene,
                            scene_idx,
                            total_scenes,
                            w,
                            h,
                        )
                        .await)
                    } else {
                        Err(veo_err)
                    }
                }
            }
        }
        "local_ai" => {
            let local_url = cfg
                .local_image_url
                .as_deref()
                .or(cfg.local_video_url.as_deref())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    "No configuraste una URL de IA Local (ej. ComfyUI http://127.0.0.1:8188 o Automatic1111 http://127.0.0.1:7860) en Ajustes de Video Studio."
                        .to_string()
                })?;
            let validated = validate_local_endpoint_url(local_url, true)?;
            let mode = cfg.local_image_mode.as_deref().unwrap_or("auto");
            let res = generate_with_local_ai(
                &validated,
                mode,
                &prompt_text,
                w,
                h,
                project_dir,
                &scene.id,
            )
            .await?;
            Ok(maybe_write_hud_overlay(
                res,
                data_dir,
                project_dir,
                scene,
                scene_idx,
                total_scenes,
                w,
                h,
            )
            .await)
        }
        other => Err(format!("Motor visual desconocido: '{}'", other)),
    }
}
