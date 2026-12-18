use crate::enclave::TenantDB;
use crate::video_studio::providers::{
    generate_scene_visual, generate_scene_voice, resolve_elevenlabs_key,
};
use crate::video_studio::runtime_deps::{
    ensure_runtime_installed, inspect_runtime_status, resolve_python_for_video,
};
use crate::video_studio::store::{
    load_config, load_state, now_iso, project_media_dir, save_state, validate_safe_segment,
};
use crate::video_studio::types::{ProgressCallback, VideoProgressEvent, VideoProject};
use std::path::Path;

use super::VideoExecContext;

fn push_unique_fallback(list: &mut Vec<String>, note: String) {
    if !list.iter().any(|existing| existing == &note) {
        list.push(note);
    }
}

fn summarize_fallback_reason(err: &str) -> String {
    let lower = err.to_ascii_lowercase();
    if lower.contains("429") || lower.contains("quota") || lower.contains("resource_exhausted") {
        "límite de cuota / plan gratuito".to_string()
    } else if lower.contains("400")
        || lower.contains("403")
        || lower.contains("billing")
        || lower.contains("facturación")
    {
        "requiere plan Pago / Tier 1 en la API".to_string()
    } else if lower.contains("no tenés")
        || lower.contains("missing")
        || lower.contains("no está configurad")
        || lower.contains("falta")
    {
        "API key o endpoint no configurado".to_string()
    } else if lower.contains("127.0.0.1")
        || lower.contains("connection")
        || lower.contains("refused")
        || lower.contains("timed out")
    {
        "motor local o red no disponible".to_string()
    } else {
        "servicio no disponible".to_string()
    }
}

async fn ensure_python_edge_pillow_ready(
    data_dir: &Path,
    progress_cb: &Option<ProgressCallback>,
) -> Result<(), String> {
    if resolve_python_for_video(data_dir).await.is_none() {
        ensure_runtime_installed(data_dir, false, progress_cb.clone()).await?;
        return Ok(());
    }
    let status = inspect_runtime_status(data_dir).await;
    if !status.edge_tts_ready || !status.pillow_ready {
        ensure_runtime_installed(data_dir, false, progress_cb.clone()).await?;
    }
    Ok(())
}

pub async fn generate_assets_for_project(
    tenant_id: &str,
    session_key: &str,
    project_id: &str,
    only_scene_id: Option<&str>,
    ctx: &VideoExecContext,
) -> Result<VideoProject, String> {
    let safe_pid = validate_safe_segment(project_id)?;

    // Ensure Python + edge-tts/pillow exist automatically if needed by this project (including fallback/HUD overlays)
    let needs_python_runtime = {
        let db = TenantDB::open(tenant_id, session_key).map_err(|e| format!("DB error: {}", e))?;
        let state = load_state(&db)?;
        let proj = state
            .projects
            .iter()
            .find(|p| p.id == safe_pid)
            .ok_or_else(|| format!("Proyecto '{}' no encontrado.", safe_pid))?;
        let uses_edge = matches!(proj.voice_engine.as_str(), "edge_tts" | "gemini_tts")
            || proj.scenes.iter().any(|s| {
                matches!(
                    s.voice_override.as_deref(),
                    Some("edge_tts") | Some("gemini_tts")
                )
            });
        let uses_card_or_hud = matches!(
            proj.visual_engine.as_str(),
            "kinetic_card" | "gemini_imagen" | "openai_image" | "google_veo"
        ) || proj.scenes.iter().any(|s| {
            matches!(
                s.visual_override.as_deref(),
                Some("kinetic_card")
                    | Some("gemini_imagen")
                    | Some("openai_image")
                    | Some("google_veo")
            )
        });
        uses_edge || uses_card_or_hud
    };

    if needs_python_runtime {
        ensure_python_edge_pillow_ready(&ctx.data_dir, &ctx.progress_cb).await?;
    }

    let (mut project, cfg, elevenlabs_key) = {
        let db = TenantDB::open(tenant_id, session_key).map_err(|e| format!("DB error: {}", e))?;
        let state = load_state(&db)?;
        let cfg = load_config(&db)?;
        let el_key = resolve_elevenlabs_key(&db);
        let proj = state
            .projects
            .into_iter()
            .find(|p| p.id == safe_pid)
            .ok_or_else(|| format!("Proyecto '{}' no encontrado.", safe_pid))?;
        (proj, cfg, el_key)
    };

    if only_scene_id.is_none() {
        project.fallbacks_applied.clear();
    }

    let media_dir = project_media_dir(&ctx.data_dir, tenant_id, &project.id)?;
    tokio::fs::create_dir_all(&media_dir)
        .await
        .map_err(|e| format!("Error creando carpeta de media: {}", e))?;

    let total = project.scenes.len();
    let mut had_errors = false;

    for idx in 0..total {
        let scene_id = project.scenes[idx].id.clone();
        if let Some(target_sid) = only_scene_id {
            if scene_id != target_sid.trim() {
                continue;
            }
        }

        let eff_voice = project.scenes[idx]
            .voice_override
            .as_deref()
            .filter(|s| !s.is_empty() && *s != "inherit")
            .unwrap_or(&project.voice_engine)
            .to_string();

        let eff_visual = project.scenes[idx]
            .visual_override
            .as_deref()
            .filter(|s| !s.is_empty() && *s != "inherit")
            .unwrap_or_else(|| {
                if idx == 0 && project.hook_video_engine != "inherit" {
                    &project.hook_video_engine
                } else {
                    &project.visual_engine
                }
            })
            .to_string();

        if let Some(ref cb) = ctx.progress_cb {
            cb(VideoProgressEvent {
                project_id: project.id.clone(),
                stage: "generate_assets".to_string(),
                progress: (idx as f32 / total.max(1) as f32) * 0.9,
                message: format!(
                    "Generando escena {}/{}: '{}'...",
                    idx + 1,
                    total,
                    project.scenes[idx].title
                ),
                scene_id: Some(scene_id.clone()),
                done: false,
                error: None,
            });
        }

        // 1. Voice (universal resilience: adapt to Edge HD Multilingual if cloud/local voice fails)
        let voice_res = if project.scenes[idx].voice_override.as_deref() == Some("custom_upload") {
            Ok(project.scenes[idx].audio_file.clone())
        } else {
            let primary_res = generate_scene_voice(
                &eff_voice,
                &project.voice_id,
                &project.scenes[idx].narration_text,
                &media_dir,
                &scene_id,
                &ctx.data_dir,
                tenant_id,
                elevenlabs_key.as_deref(),
                &cfg,
                ctx.key_pool.as_ref(),
            )
            .await;

            match primary_res {
                Ok(Some(ref fname)) if eff_voice == "gemini_tts" && fname.ends_with(".mp3") => {
                    push_unique_fallback(
                        &mut project.fallbacks_applied,
                        "Voz Gemini Studio (límite/cuota en Free Tier) -> adaptada automáticamente a Edge HD Multilingual.".to_string(),
                    );
                    primary_res
                }
                Ok(v) => Ok(v),
                Err(err_msg) if eff_voice != "edge_tts" && eff_voice != "none" => {
                    let reason = summarize_fallback_reason(&err_msg);
                    tracing::warn!(
                        "Voice engine '{}' failed for scene '{}' ({}), falling back to Edge HD Multilingual",
                        eff_voice,
                        scene_id,
                        err_msg
                    );
                    if let Err(rt_err) =
                        ensure_python_edge_pillow_ready(&ctx.data_dir, &ctx.progress_cb).await
                    {
                        Err(format!("{} | Runtime fallback falló: {}", err_msg, rt_err))
                    } else {
                        let fallback_voice = if project.voice_id.contains("Neural") {
                            project.voice_id.as_str()
                        } else {
                            "en-US-AndrewMultilingualNeural"
                        };
                        match generate_scene_voice(
                            "edge_tts",
                            fallback_voice,
                            &project.scenes[idx].narration_text,
                            &media_dir,
                            &scene_id,
                            &ctx.data_dir,
                            tenant_id,
                            None,
                            &cfg,
                            None,
                        )
                        .await
                        {
                            Ok(v) => {
                                push_unique_fallback(
                                    &mut project.fallbacks_applied,
                                    format!(
                                        "Voz '{}' no disponible ({}) -> adaptada automáticamente a Edge HD ({}).",
                                        eff_voice, reason, fallback_voice
                                    ),
                                );
                                Ok(v)
                            }
                            Err(fb_err) => {
                                Err(format!("{} | Fallback Edge TTS: {}", err_msg, fb_err))
                            }
                        }
                    }
                }
                Err(e) => Err(e),
            }
        };

        let mut scene_err: Option<String> = None;
        match voice_res {
            Ok(audio_opt) => {
                project.scenes[idx].audio_file = audio_opt;
            }
            Err(e) => {
                had_errors = true;
                scene_err = Some(e);
            }
        }

        // 2. Visual (skip regenerating if user explicitly uploaded custom media; universal fallback to Motion Compositor 2.0)
        let is_custom_upload = project.scenes[idx].visual_override.as_deref()
            == Some("custom_upload")
            && project.scenes[idx]
                .visual_file
                .as_ref()
                .map(|f| media_dir.join(f).exists())
                .unwrap_or(false);

        if !is_custom_upload {
            let scene_snapshot = project.scenes[idx].clone();
            let vis_res = match generate_scene_visual(
                &eff_visual,
                &scene_snapshot,
                idx,
                total,
                &project.aspect_ratio,
                &project.id,
                &media_dir,
                &ctx.data_dir,
                tenant_id,
                &cfg,
                ctx.key_pool.as_ref(),
                &ctx.progress_cb,
            )
            .await
            {
                Ok(ok) => Ok(ok),
                Err(e) if eff_visual != "kinetic_card" => {
                    let reason = summarize_fallback_reason(&e);
                    tracing::warn!(
                        "Visual engine '{}' failed for scene '{}' ({}), falling back gracefully",
                        eff_visual,
                        scene_id,
                        e
                    );
                    if let Err(rt_err) =
                        ensure_python_edge_pillow_ready(&ctx.data_dir, &ctx.progress_cb).await
                    {
                        Err(format!("{} | Runtime placa falló: {}", e, rt_err))
                    } else {
                        let mut stage1_res = None;
                        if eff_visual != "pollinations_ai" {
                            if let Ok(pol_ok) = generate_scene_visual(
                                "pollinations_ai",
                                &scene_snapshot,
                                idx,
                                total,
                                &project.aspect_ratio,
                                &project.id,
                                &media_dir,
                                &ctx.data_dir,
                                tenant_id,
                                &cfg,
                                ctx.key_pool.as_ref(),
                                &ctx.progress_cb,
                            )
                            .await
                            {
                                push_unique_fallback(
                                    &mut project.fallbacks_applied,
                                    format!(
                                        "Visual '{}' no disponible ({}) -> adaptado a Pollinations Flux IA (fondos generativos gratis sin API key).",
                                        eff_visual, reason
                                    ),
                                );
                                stage1_res = Some(pol_ok);
                            }
                        }

                        if let Some(ok) = stage1_res {
                            Ok(ok)
                        } else {
                            match generate_scene_visual(
                                "kinetic_card",
                                &scene_snapshot,
                                idx,
                                total,
                                &project.aspect_ratio,
                                &project.id,
                                &media_dir,
                                &ctx.data_dir,
                                tenant_id,
                                &cfg,
                                ctx.key_pool.as_ref(),
                                &ctx.progress_cb,
                            )
                            .await
                            {
                                Ok(ok) => {
                                    push_unique_fallback(
                                        &mut project.fallbacks_applied,
                                        format!(
                                            "Visual '{}' no disponible ({}) -> adaptado a Motion Compositor 2.0 integrado.",
                                            eff_visual, reason
                                        ),
                                    );
                                    Ok(ok)
                                }
                                Err(fallback_e) => {
                                    Err(format!("{} | Fallback placa: {}", e, fallback_e))
                                }
                            }
                        }
                    }
                }
                Err(e) => Err(e),
            };
            match vis_res {
                Ok((fname, kind)) => {
                    project.scenes[idx].visual_file = Some(fname);
                    project.scenes[idx].visual_kind = Some(kind);
                }
                Err(e) => {
                    had_errors = true;
                    scene_err = Some(match scene_err {
                        Some(prev) => format!("{} | {}", prev, e),
                        None => e,
                    });
                }
            }
        }

        if let Some(err_txt) = scene_err {
            project.scenes[idx].status = "error".to_string();
            project.scenes[idx].error = Some(err_txt);
        } else {
            project.scenes[idx].status = "ready".to_string();
            project.scenes[idx].error = None;
        }
    }

    let all_ready = project
        .scenes
        .iter()
        .all(|s| s.status == "ready" && s.visual_file.is_some());

    project.status = if all_ready && !had_errors {
        "assets_ready".to_string()
    } else if had_errors {
        "error".to_string()
    } else {
        "draft".to_string()
    };
    project.last_error = if had_errors {
        project.scenes.iter().find_map(|s| s.error.clone())
    } else {
        None
    };
    project.updated_at = now_iso();

    {
        let db = TenantDB::open(tenant_id, session_key).map_err(|e| format!("DB error: {}", e))?;
        let mut state = load_state(&db)?;
        if let Some(pos) = state.projects.iter().position(|p| p.id == project.id) {
            state.projects[pos] = project.clone();
        } else {
            state.projects.push(project.clone());
        }
        save_state(&db, &state)?;
    }

    if let Some(ref cb) = ctx.progress_cb {
        cb(VideoProgressEvent {
            project_id: project.id.clone(),
            stage: "generate_assets".to_string(),
            progress: 1.0,
            message: if had_errors {
                "Generación terminada con errores en alguna escena.".to_string()
            } else {
                "Todos los recursos de escenas están listos.".to_string()
            },
            scene_id: None,
            done: true,
            error: project.last_error.clone(),
        });
    }

    Ok(project)
}
