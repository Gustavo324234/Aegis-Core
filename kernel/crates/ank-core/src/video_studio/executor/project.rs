use crate::enclave::TenantDB;
use crate::video_studio::providers::generate_storyboard_with_llm;
use crate::video_studio::runtime_deps::ensure_runtime_installed;
use crate::video_studio::store::{
    build_new_project, load_state, parse_flexible_scenes, save_state,
};
use serde_json::{json, Value};

use super::VideoExecContext;

pub async fn create_and_optionally_render_project(
    args: &Value,
    default_auto_render: bool,
    default_auto_preset: bool,
    tenant_id: &str,
    session_key: &str,
    ctx: &VideoExecContext,
) -> Result<Value, String> {
    let raw_prompt = args
        .get("prompt")
        .or_else(|| args.get("script_or_prompt"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let mut title = args
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if title.is_empty() && !raw_prompt.trim().is_empty() {
        title = raw_prompt
            .trim()
            .chars()
            .take(56)
            .collect::<String>()
            .trim_end_matches(&['.', ',', ':', ';'][..])
            .to_string();
    }
    let creator_script_id = args
        .get("creator_script_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let explicit_scenes = args
        .get("scenes")
        .and_then(|v| parse_flexible_scenes(v, &title))
        .filter(|v| !v.is_empty());

    let prompt_lower = raw_prompt.to_ascii_lowercase();
    let mut preset_arg = args
        .get("preset")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let mut voice_id_arg = args
        .get("voice_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| super::preset::infer_voice_id_hint(&raw_prompt));

    if matches!(preset_arg.as_deref(), None | Some("auto")) && default_auto_preset {
        let (auto_preset, auto_voice) =
            super::resolve_auto_preset_and_voice(tenant_id, session_key, ctx, &prompt_lower).await;
        preset_arg = Some(auto_preset);
        if voice_id_arg.is_none() {
            voice_id_arg = auto_voice;
        }
    }

    let aspect_ratio_arg = args
        .get("aspect_ratio")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| {
            if prompt_lower.contains("16:9") || prompt_lower.contains("horizontal") {
                Some("16:9".to_string())
            } else if prompt_lower.contains("1:1") || prompt_lower.contains("cuadrado") {
                Some("1:1".to_string())
            } else {
                None
            }
        });

    let use_llm_storyboard = explicit_scenes.is_none()
        && creator_script_id.is_none()
        && args
            .get("use_ai_storyboard")
            .and_then(Value::as_bool)
            .unwrap_or(true);

    let mut project = {
        let db = TenantDB::open(tenant_id, session_key).map_err(|e| format!("DB error: {}", e))?;
        build_new_project(
            &db,
            title,
            raw_prompt,
            creator_script_id,
            args.get("platform")
                .and_then(Value::as_str)
                .map(str::to_string),
            aspect_ratio_arg,
            preset_arg,
            args.get("voice_engine")
                .and_then(Value::as_str)
                .map(str::to_string),
            voice_id_arg,
            args.get("visual_engine")
                .and_then(Value::as_str)
                .map(str::to_string),
            args.get("hook_video_engine")
                .and_then(Value::as_str)
                .map(str::to_string),
            args.get("subtitle_engine")
                .and_then(Value::as_str)
                .map(str::to_string),
            args.get("subtitle_style")
                .and_then(Value::as_str)
                .map(str::to_string),
            args.get("bgm_style")
                .and_then(Value::as_str)
                .map(str::to_string),
            explicit_scenes,
        )?
    };

    if use_llm_storyboard {
        let source = if project.prompt.trim().is_empty() {
            project.title.clone()
        } else {
            project.prompt.clone()
        };
        project.scenes = generate_storyboard_with_llm(
            ctx.router.as_ref(),
            tenant_id,
            &project.title,
            &source,
            &project.aspect_ratio,
        )
        .await;
    }

    {
        let db = TenantDB::open(tenant_id, session_key).map_err(|e| format!("DB error: {}", e))?;
        let mut state = load_state(&db)?;
        state.projects.insert(0, project.clone());
        save_state(&db, &state)?;
    }

    let auto_render = args
        .get("auto_render")
        .and_then(Value::as_bool)
        .unwrap_or(default_auto_render);

    if !auto_render {
        return Ok(json!({ "ok": true, "project": project }));
    }

    ensure_runtime_installed(&ctx.data_dir, false, ctx.progress_cb.clone()).await?;
    let assets_proj =
        super::generate_assets_for_project(tenant_id, session_key, &project.id, None, ctx).await?;
    if let Some(err) = assets_proj.last_error {
        return Err(err);
    }
    let rendered =
        super::render_project_by_id(tenant_id, session_key, &project.id, false, ctx).await?;
    let advisor = super::render::build_advisor_for_tenant(tenant_id, session_key, ctx).await;
    let token = format!("[AEGIS_VIDEO_CARD:{}]", rendered.id);

    Ok(json!({
        "ok": true,
        "status": "rendered",
        "chat_card_token": token,
        "chat_embed_tag": token,
        "output_mp4_url": format!("/api/video/media/{}/output.mp4", rendered.id),
        "download_api": format!("/api/video/media/{}/output.mp4", rendered.id),
        "subtitles_srt_url": rendered.output_srt.as_ref().map(|_| format!("/api/video/media/{}/subtitles.srt", rendered.id)),
        "fallbacks_applied": rendered.fallbacks_applied,
        "advisor": advisor,
        "ui_hint": format!("Incluí exactamente [AEGIS_VIDEO_CARD:{}] en tu respuesta para mostrar el reproductor y botón de descarga.", rendered.id),
        "project": rendered
    }))
}
