use crate::enclave::TenantDB;
use crate::video_studio::providers::validate_local_endpoint_url;
use crate::video_studio::store::{load_config, now_iso, save_config};
use crate::video_studio::types::{preset_engines, VideoModuleConfig, VideoProject};
use serde_json::Value;

pub fn update_module_config(
    db: &TenantDB,
    args: &Value,
    allow_local_urls: bool,
) -> Result<VideoModuleConfig, String> {
    let mut cfg = load_config(db)?;

    if let Some(p) = args
        .get("preset")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        cfg.default_preset = p.to_string();
        if p != "custom" {
            let (v, vis, hook, sub) = preset_engines(p);
            cfg.default_voice_engine = v.to_string();
            cfg.default_visual_engine = vis.to_string();
            cfg.default_hook_video_engine = hook.to_string();
            cfg.default_subtitle_engine = sub.to_string();
        }
    }
    if let Some(v) = args
        .get("voice_engine")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        cfg.default_voice_engine = v.to_string();
    }
    if let Some(vid) = args
        .get("voice_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        cfg.default_voice_id = vid.to_string();
    }
    if let Some(vis) = args
        .get("visual_engine")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        cfg.default_visual_engine = vis.to_string();
    }
    if let Some(hv) = args
        .get("hook_video_engine")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        cfg.default_hook_video_engine = hv.to_string();
    }
    if let Some(se) = args
        .get("subtitle_engine")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        cfg.default_subtitle_engine = se.to_string();
    }
    if let Some(ss) = args
        .get("subtitle_style")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        cfg.default_subtitle_style = ss.to_string();
    }
    if let Some(bg) = args
        .get("bgm_style")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        cfg.default_bgm_style = bg.to_string();
    }
    if let Some(pk) = args.get("pexels_api_key").and_then(Value::as_str) {
        let trimmed = pk.trim();
        cfg.pexels_api_key = if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        };
    }
    if let Some(el) = args.get("elevenlabs_api_key").and_then(Value::as_str) {
        let trimmed = el.trim();
        if !trimmed.is_empty() {
            db.set_kv("elevenlabs_api_key", trimmed)
                .map_err(|e| format!("Failed saving ElevenLabs key: {}", e))?;
        }
    }
    if let Some(mode) = args
        .get("local_image_mode")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        cfg.local_image_mode = Some(mode.to_string());
    }

    for (field, target) in [
        ("local_image_url", &mut cfg.local_image_url),
        ("local_video_url", &mut cfg.local_video_url),
        ("local_tts_url", &mut cfg.local_tts_url),
        ("local_stt_url", &mut cfg.local_stt_url),
    ] {
        if let Some(raw) = args.get(field).and_then(Value::as_str) {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                *target = None;
            } else {
                let valid = validate_local_endpoint_url(trimmed, allow_local_urls)?;
                *target = Some(valid);
            }
        }
    }

    save_config(db, &cfg)?;
    Ok(cfg)
}

pub fn apply_project_engine_fields(proj: &mut VideoProject, args: &Value) {
    let mut voice_engine_changed = false;
    if let Some(p) = args
        .get("preset")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        proj.preset = p.to_string();
        if p != "custom" {
            let (v, vis, hook, sub) = preset_engines(p);
            if proj.voice_engine != v {
                voice_engine_changed = true;
            }
            proj.voice_engine = v.to_string();
            proj.visual_engine = vis.to_string();
            proj.hook_video_engine = hook.to_string();
            proj.subtitle_engine = sub.to_string();
        }
    }
    if let Some(v) = args
        .get("voice_engine")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if proj.voice_engine != v {
            voice_engine_changed = true;
        }
        proj.voice_engine = v.to_string();
    }
    if let Some(v) = args
        .get("voice_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        proj.voice_id = v.to_string();
    } else if voice_engine_changed {
        proj.voice_id = match proj.voice_engine.as_str() {
            "gemini_tts" => "Charon".to_string(),
            "openai_tts" => "onyx".to_string(),
            "elevenlabs" => "EXAVITQu4vr4xnSDxMaL".to_string(),
            "edge_tts" if !proj.voice_id.contains("Neural") => {
                "en-US-AndrewMultilingualNeural".to_string()
            }
            _ => proj.voice_id.clone(),
        };
    }
    if let Some(v) = args
        .get("visual_engine")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        proj.visual_engine = v.to_string();
    }
    if let Some(v) = args
        .get("hook_video_engine")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        proj.hook_video_engine = v.to_string();
    }
    if let Some(v) = args
        .get("subtitle_engine")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        proj.subtitle_engine = v.to_string();
    }
    if let Some(v) = args
        .get("subtitle_style")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        proj.subtitle_style = v.to_string();
    }
    if let Some(v) = args
        .get("bgm_style")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        proj.bgm_style = v.to_string();
    }
    if let Some(v) = args
        .get("aspect_ratio")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        proj.aspect_ratio = v.to_string();
    }
    if let Some(v) = args
        .get("title")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        proj.title = v.to_string();
    }
    if let Some(v) = args
        .get("platform")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        proj.platform = v.to_string();
    }
    proj.updated_at = now_iso();
}
