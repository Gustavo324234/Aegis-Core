use crate::enclave::TenantDB;
use crate::video_studio::runtime_deps::ensure_runtime_installed;
use crate::video_studio::store::{load_state, new_id, now_iso, save_state};
use crate::video_studio::types::{RedactedVideoModuleConfig, VideoScene};
use serde_json::{json, Value};

use super::VideoExecContext;

pub async fn execute_video_tool(
    tool_name: &str,
    args_json: &str,
    tenant_id: &str,
    session_key: &str,
    ctx: &VideoExecContext,
) -> Result<String, String> {
    let args: Value = if args_json.trim().is_empty() {
        json!({})
    } else {
        serde_json::from_str(args_json)
            .map_err(|e| format!("Invalid tool arguments JSON: {}", e))?
    };

    match tool_name {
        "video_get_overview" => {
            let state = {
                let db = TenantDB::open(tenant_id, session_key)
                    .map_err(|e| format!("DB error: {}", e))?;
                load_state(&db)?
            };
            let mut status = super::build_status_response(tenant_id, session_key, ctx).await?;
            // Redact host filesystem path from chat tool payloads so weak LLMs don't instruct users to dig in OS directories.
            status.runtime.runtime_dir = "managed://video_studio/runtime".to_string();
            let pid = args.get("project_id").and_then(Value::as_str);
            let filtered: Vec<Value> = state
                .projects
                .into_iter()
                .filter(|p| pid.map(|target| p.id == target).unwrap_or(true))
                .map(|p| {
                    let mut v = serde_json::to_value(&p).unwrap_or(Value::Null);
                    if p.output_mp4.is_some() {
                        if let Some(obj) = v.as_object_mut() {
                            obj.insert(
                                "chat_card_token".to_string(),
                                json!(format!("[AEGIS_VIDEO_CARD:{}]", p.id)),
                            );
                            obj.insert(
                                "download_api".to_string(),
                                json!(format!("/api/video/media/{}/output.mp4", p.id)),
                            );
                        }
                    }
                    v
                })
                .collect();
            Ok(json!({
                "projects": filtered,
                "status": status,
                "ui_hint": "Si hay un proyecto renderizado, incluí su chat_card_token ([AEGIS_VIDEO_CARD:<id>]) en tu mensaje; nunca digas que no se puede descargar ni muestres rutas locales."
            })
            .to_string())
        }
        "video_install_runtime" => {
            let force = args.get("force").and_then(Value::as_bool).unwrap_or(false);
            let st =
                ensure_runtime_installed(&ctx.data_dir, force, ctx.progress_cb.clone()).await?;
            Ok(json!({ "ok": true, "runtime": st }).to_string())
        }
        "video_configure_engines" => {
            let db =
                TenantDB::open(tenant_id, session_key).map_err(|e| format!("DB error: {}", e))?;
            if let Some(pid) = args
                .get("project_id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                let mut state = load_state(&db)?;
                let pos = state
                    .projects
                    .iter()
                    .position(|p| p.id == pid)
                    .ok_or_else(|| format!("Proyecto '{}' no encontrado.", pid))?;
                super::config::apply_project_engine_fields(&mut state.projects[pos], &args);
                let updated = state.projects[pos].clone();
                save_state(&db, &state)?;
                return Ok(json!({ "ok": true, "project": updated }).to_string());
            }
            let allow_local = tenant_id == "root";
            let cfg = super::update_module_config(&db, &args, allow_local)?;
            Ok(json!({
                "ok": true,
                "config": RedactedVideoModuleConfig::from(&cfg)
            })
            .to_string())
        }
        "video_produce_auto" => {
            let out: Value = super::project::create_and_optionally_render_project(
                &args,
                true,
                true,
                tenant_id,
                session_key,
                ctx,
            )
            .await?;
            Ok(out.to_string())
        }
        "video_create_project" => {
            let out: Value = super::project::create_and_optionally_render_project(
                &args,
                false,
                false,
                tenant_id,
                session_key,
                ctx,
            )
            .await?;
            Ok(out.to_string())
        }
        "video_manage_scene" => {
            let action = args
                .get("action")
                .and_then(Value::as_str)
                .unwrap_or("update");
            let project_id = args
                .get("project_id")
                .and_then(Value::as_str)
                .ok_or_else(|| "'project_id' requerido".to_string())?;
            let db =
                TenantDB::open(tenant_id, session_key).map_err(|e| format!("DB error: {}", e))?;
            let mut state = load_state(&db)?;
            let pos = state
                .projects
                .iter()
                .position(|p| p.id == project_id)
                .ok_or_else(|| format!("Proyecto '{}' no encontrado.", project_id))?;
            let proj = &mut state.projects[pos];

            match action {
                "add" => {
                    let scn = VideoScene {
                        id: new_id("scn"),
                        order: proj.scenes.len(),
                        title: args
                            .get("title")
                            .and_then(Value::as_str)
                            .unwrap_or("Nueva Escena")
                            .trim()
                            .to_string(),
                        narration_text: args
                            .get("narration_text")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .trim()
                            .to_string(),
                        on_screen_text: args
                            .get("on_screen_text")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .trim()
                            .to_string(),
                        visual_prompt: args
                            .get("visual_prompt")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .trim()
                            .to_string(),
                        stock_keywords: args
                            .get("stock_keywords")
                            .and_then(Value::as_str)
                            .unwrap_or("technology minimal")
                            .trim()
                            .to_string(),
                        duration_hint_secs: args
                            .get("duration_hint_secs")
                            .and_then(Value::as_f64)
                            .unwrap_or(4.5),
                        motion_effect: args
                            .get("motion_effect")
                            .and_then(Value::as_str)
                            .unwrap_or("zoom_in")
                            .to_string(),
                        voice_override: args
                            .get("voice_override")
                            .and_then(Value::as_str)
                            .map(str::to_string),
                        visual_override: args
                            .get("visual_override")
                            .and_then(Value::as_str)
                            .map(str::to_string),
                        audio_file: None,
                        visual_file: None,
                        visual_kind: None,
                        actual_audio_secs: None,
                        status: "pending".to_string(),
                        error: None,
                    };
                    proj.scenes.push(scn);
                }
                "update" => {
                    let sid = args
                        .get("scene_id")
                        .and_then(Value::as_str)
                        .ok_or_else(|| "'scene_id' requerido para update".to_string())?;
                    let sidx = proj
                        .scenes
                        .iter()
                        .position(|s| s.id == sid)
                        .ok_or_else(|| format!("Escena '{}' no encontrada.", sid))?;
                    let sc = &mut proj.scenes[sidx];
                    if let Some(t) = args.get("title").and_then(Value::as_str) {
                        sc.title = t.trim().to_string();
                    }
                    if let Some(n) = args.get("narration_text").and_then(Value::as_str) {
                        sc.narration_text = n.trim().to_string();
                    }
                    if let Some(o) = args.get("on_screen_text").and_then(Value::as_str) {
                        sc.on_screen_text = o.trim().to_string();
                    }
                    if let Some(vp) = args.get("visual_prompt").and_then(Value::as_str) {
                        sc.visual_prompt = vp.trim().to_string();
                    }
                    if let Some(kw) = args.get("stock_keywords").and_then(Value::as_str) {
                        sc.stock_keywords = kw.trim().to_string();
                    }
                    if let Some(m) = args.get("motion_effect").and_then(Value::as_str) {
                        sc.motion_effect = m.to_string();
                    }
                    if let Some(d) = args.get("duration_hint_secs").and_then(Value::as_f64) {
                        sc.duration_hint_secs = d.clamp(2.0, 30.0);
                    }
                    if let Some(vo) = args.get("voice_override").and_then(Value::as_str) {
                        sc.voice_override = if vo == "inherit" || vo.is_empty() {
                            None
                        } else {
                            Some(vo.to_string())
                        };
                    }
                    if let Some(viso) = args.get("visual_override").and_then(Value::as_str) {
                        sc.visual_override = if viso == "inherit" || viso.is_empty() {
                            None
                        } else {
                            Some(viso.to_string())
                        };
                    }
                    sc.status = "pending".to_string();
                }
                "delete" => {
                    let sid = args
                        .get("scene_id")
                        .and_then(Value::as_str)
                        .ok_or_else(|| "'scene_id' requerido para delete".to_string())?;
                    proj.scenes.retain(|s| s.id != sid);
                }
                "move" => {
                    let sid = args
                        .get("scene_id")
                        .and_then(Value::as_str)
                        .ok_or_else(|| "'scene_id' requerido para move".to_string())?;
                    let new_idx =
                        args.get("new_index").and_then(Value::as_u64).unwrap_or(0) as usize;
                    if let Some(old_idx) = proj.scenes.iter().position(|s| s.id == sid) {
                        let item = proj.scenes.remove(old_idx);
                        let target = new_idx.min(proj.scenes.len());
                        proj.scenes.insert(target, item);
                    }
                }
                other => return Err(format!("Acción desconocida para scene: '{}'", other)),
            }

            for (i, s) in proj.scenes.iter_mut().enumerate() {
                s.order = i;
            }
            proj.updated_at = now_iso();
            let updated = proj.clone();
            save_state(&db, &state)?;
            Ok(json!({ "ok": true, "project": updated }).to_string())
        }
        "video_generate_assets" => {
            let project_id = args
                .get("project_id")
                .and_then(Value::as_str)
                .ok_or_else(|| "'project_id' requerido".to_string())?;
            let scene_id = args.get("scene_id").and_then(Value::as_str);
            let proj = super::generate_assets_for_project(
                tenant_id,
                session_key,
                project_id,
                scene_id,
                ctx,
            )
            .await?;
            Ok(json!({ "ok": proj.last_error.is_none(), "project": proj }).to_string())
        }
        "video_render_mp4" => {
            let project_id = args
                .get("project_id")
                .and_then(Value::as_str)
                .ok_or_else(|| "'project_id' requerido".to_string())?;
            let auto_gen = args
                .get("auto_generate_missing")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let proj =
                super::render_project_by_id(tenant_id, session_key, project_id, auto_gen, ctx)
                    .await?;
            let advisor =
                super::render::build_advisor_for_tenant(tenant_id, session_key, ctx).await;
            let token = format!("[AEGIS_VIDEO_CARD:{}]", proj.id);
            Ok(json!({
                "ok": true,
                "status": "rendered",
                "chat_card_token": token,
                "chat_embed_tag": token,
                "output_mp4_url": format!("/api/video/media/{}/output.mp4", proj.id),
                "download_api": format!("/api/video/media/{}/output.mp4", proj.id),
                "fallbacks_applied": proj.fallbacks_applied,
                "advisor": advisor,
                "ui_hint": format!("Incluí exactamente [AEGIS_VIDEO_CARD:{}] en tu respuesta para mostrar el reproductor y botón de descarga.", proj.id),
                "project": proj
            })
            .to_string())
        }
        other => Err(format!(
            "Tool '{}' no implementada en aegis.domain.video",
            other
        )),
    }
}
