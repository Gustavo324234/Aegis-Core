use super::scene_text::{extract_stock_keywords, shorten_overlay};
use super::scenes::split_text_to_scenes;
use super::scripts::find_creator_script;
use super::state::{load_config, new_id, now_iso};
use crate::enclave::TenantDB;
use crate::video_studio::types::{preset_engines, VideoProject, VideoScene};

#[allow(clippy::too_many_arguments)]
pub fn build_new_project(
    db: &TenantDB,
    title: String,
    prompt: String,
    source_script_id: Option<String>,
    platform: Option<String>,
    aspect_ratio: Option<String>,
    preset: Option<String>,
    voice_engine: Option<String>,
    voice_id: Option<String>,
    visual_engine: Option<String>,
    hook_video_engine: Option<String>,
    subtitle_engine: Option<String>,
    subtitle_style: Option<String>,
    bgm_style: Option<String>,
    explicit_scenes: Option<Vec<VideoScene>>,
) -> Result<VideoProject, String> {
    let cfg = load_config(db).unwrap_or_default();
    let chosen_preset = preset
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| cfg.default_preset.clone());

    let (p_voice, p_vis, p_hook, p_sub) = if chosen_preset == "custom" {
        (
            cfg.default_voice_engine.as_str(),
            cfg.default_visual_engine.as_str(),
            cfg.default_hook_video_engine.as_str(),
            cfg.default_subtitle_engine.as_str(),
        )
    } else {
        preset_engines(&chosen_preset)
    };

    let final_voice = voice_engine
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| p_voice.to_string());
    let final_visual = visual_engine
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| p_vis.to_string());
    let final_hook = hook_video_engine
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| p_hook.to_string());
    let final_sub = subtitle_engine
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| p_sub.to_string());
    let final_voice_id = voice_id
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| {
            if final_voice == "openai_tts" {
                "onyx".to_string()
            } else if final_voice == "gemini_tts" {
                "Charon".to_string()
            } else if final_voice == "elevenlabs" {
                "EXAVITQu4vr4xnSDxMaL".to_string()
            } else {
                cfg.default_voice_id.clone()
            }
        });

    let mut resolved_title = title.trim().to_string();
    let mut resolved_prompt = prompt.trim().to_string();
    let mut resolved_platform = platform
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "tiktok_reels".to_string());

    let scenes = if let Some(mut provided) = explicit_scenes {
        for (i, s) in provided.iter_mut().enumerate() {
            if s.id.trim().is_empty() {
                s.id = new_id("scn");
            }
            s.order = i;
            if s.title.trim().is_empty() {
                s.title = format!("Escena {}", i + 1);
            }
            if s.narration_text.trim().is_empty() {
                if !s.on_screen_text.trim().is_empty() {
                    s.narration_text = s.on_screen_text.clone();
                } else {
                    s.narration_text = s.title.clone();
                }
            }
            if s.on_screen_text.trim().is_empty() {
                s.on_screen_text = shorten_overlay(&s.narration_text, 44);
            }
            if s.visual_prompt.trim().is_empty() {
                s.visual_prompt = format!(
                    "Clean dark-mode futuristic editorial visual representing: '{}'",
                    s.narration_text
                );
            }
            if s.stock_keywords.trim().is_empty() {
                s.stock_keywords = extract_stock_keywords(&s.narration_text, &resolved_title);
            }
            if s.status.trim().is_empty() {
                s.status = "pending".to_string();
            }
        }
        provided
    } else if let Some(ref sid) = source_script_id {
        if let Some(script) = find_creator_script(db, sid) {
            if resolved_title.is_empty() {
                resolved_title = script.title.clone();
            }
            if resolved_prompt.is_empty() {
                resolved_prompt = script.body_script.clone();
            }
            resolved_platform = script.platform.clone();
            split_text_to_scenes(
                &resolved_title,
                Some(&script.hook_0_3s),
                &script.body_script,
                Some(&script.cta),
                Some(&script.b_roll_notes),
            )
        } else {
            split_text_to_scenes(&resolved_title, None, &resolved_prompt, None, None)
        }
    } else {
        split_text_to_scenes(&resolved_title, None, &resolved_prompt, None, None)
    };

    if resolved_title.is_empty() {
        resolved_title = "Video IA sin título".to_string();
    }

    let now = now_iso();
    Ok(VideoProject {
        id: new_id("vid"),
        title: resolved_title,
        prompt: resolved_prompt,
        source_script_id,
        platform: resolved_platform,
        aspect_ratio: aspect_ratio
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "9:16".to_string()),
        preset: chosen_preset,
        voice_engine: final_voice,
        voice_id: final_voice_id,
        visual_engine: final_visual,
        hook_video_engine: final_hook,
        subtitle_engine: final_sub,
        subtitle_style: subtitle_style
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| cfg.default_subtitle_style.clone()),
        bgm_style: bgm_style
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| cfg.default_bgm_style.clone()),
        scenes,
        output_mp4: None,
        output_srt: None,
        status: "draft".to_string(),
        last_error: None,
        fallbacks_applied: Vec::new(),
        created_at: now.clone(),
        updated_at: now,
    })
}
