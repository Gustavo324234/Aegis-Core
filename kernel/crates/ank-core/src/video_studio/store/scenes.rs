use super::scene_text::{
    chunk_narration_paragraphs, estimate_speech_secs, extract_brand_hint, extract_stock_keywords,
    find_numbered_scene_markers, shorten_overlay, split_scene_list_items, strip_scene_prefix_label,
    strip_video_command_boilerplate,
};
use super::state::{new_id, validate_safe_segment};
use crate::video_studio::types::VideoScene;
use serde_json::Value;

fn build_scene_from_raw_segment(
    idx: usize,
    total: usize,
    raw_seg: &str,
    title_hint: &str,
    brand_hint: &str,
) -> VideoScene {
    let (kind_hint, body_clean) = strip_scene_prefix_label(raw_seg);
    let lower = body_clean.to_lowercase();
    let raw_lower = raw_seg.to_lowercase();
    let words = body_clean.split_whitespace().count();

    let (scene_title, narration, on_screen) = if kind_hint == "cta"
        || raw_lower == "cta"
        || (words <= 2 && (lower == "final" || lower == "cta"))
    {
        (
            "Cierre / CTA".to_string(),
            format!(
                "Centralizá todo tu trabajo en un solo lugar. Probá {} hoy.",
                brand_hint
            ),
            format!("PROBÁ {} HOY", brand_hint.to_uppercase()),
        )
    } else if raw_lower.contains("10 apps")
        || lower.contains("10 apps")
        || lower.contains("diez apps")
    {
        let nar = if words <= 4 {
            "¿Seguís perdiendo tiempo saltando entre diez apps distintas todos los días?"
                .to_string()
        } else if lower.starts_with("dejar de ") {
            format!("Dejá de {}", &body_clean["dejar de ".len()..])
        } else {
            body_clean.clone()
        };
        (
            "Hook (0-3s)".to_string(),
            nar,
            "¿10 APPS DISPERSAS?".to_string(),
        )
    } else if lower.contains("módulo") || lower.contains("modulo") {
        let nar = if words <= 4 {
            format!(
                "En {}, activás solo los módulos a medida para programar, crear contenido o llevar tu negocio.",
                brand_hint
            )
        } else if lower.starts_with("módulos") || lower.starts_with("modulos") {
            format!("Activá {}", body_clean)
        } else {
            body_clean.clone()
        };
        (
            "Módulos a Medida".to_string(),
            nar,
            "MÓDULOS A MEDIDA".to_string(),
        )
    } else if lower.contains("privacidad") || lower.contains("enclave") || lower.contains("cifrad")
    {
        let nar = if words <= 5 {
            "Toda tu memoria y tus datos viven protegidos bajo un enclave local cifrado."
                .to_string()
        } else {
            body_clean.clone()
        };
        (
            "Privacidad Cifrada".to_string(),
            nar,
            "ENCLAVE CIFRADO".to_string(),
        )
    } else {
        let stitle = if idx == 0 {
            "Hook (0-3s)".to_string()
        } else if idx + 1 == total {
            "Cierre / CTA".to_string()
        } else {
            format!("Escena {}", idx + 1)
        };
        (stitle, body_clean.clone(), shorten_overlay(&body_clean, 40))
    };

    let motion = match idx % 3 {
        0 => "zoom_in",
        1 => "zoom_out",
        _ => "pan_left",
    };

    VideoScene {
        id: new_id("scn"),
        order: idx,
        title: scene_title,
        narration_text: narration.clone(),
        on_screen_text: on_screen,
        visual_prompt: format!(
            "High-contrast sleek dark-mode commercial visual representing '{}', futuristic cyber lighting, no embedded text",
            narration
        ),
        stock_keywords: extract_stock_keywords(&narration, title_hint),
        duration_hint_secs: estimate_speech_secs(&narration),
        motion_effect: motion.to_string(),
        voice_override: None,
        visual_override: None,
        audio_file: None,
        visual_file: None,
        visual_kind: None,
        actual_audio_secs: None,
        status: "pending".to_string(),
        error: None,
    }
}

fn extract_structured_scenes_from_prompt(title: &str, body: &str) -> Option<Vec<VideoScene>> {
    let brand_hint = extract_brand_hint(&format!("{} {}", title, body));
    // 1. Numbered scenes: "1) ..., 2) ..., 3) ..., 4) ..." or "1. ... 2. ..."
    let markers = find_numbered_scene_markers(body);
    if markers.len() >= 2 {
        let mut raw_items = Vec::new();
        for i in 0..markers.len() {
            let content_start = markers[i].1;
            let content_end = if i + 1 < markers.len() {
                markers[i + 1].0
            } else {
                body.len()
            };
            let slice = strip_video_command_boilerplate(&body[content_start..content_end]);
            let clean = slice
                .trim()
                .trim_end_matches(&[',', ';', '.', ')'][..])
                .trim();
            let clean_lower = clean.to_lowercase();
            let final_item = if clean_lower.ends_with(" y") && clean.len() > 2 {
                clean[..clean.len() - 2].trim().trim_end_matches(',')
            } else {
                clean
            };
            if !final_item.is_empty() {
                raw_items.push(final_item.to_string());
            }
        }
        if raw_items.len() >= 2 {
            let total = raw_items.len();
            return Some(
                raw_items
                    .iter()
                    .enumerate()
                    .map(|(i, item)| {
                        build_scene_from_raw_segment(i, total, item, title, &brand_hint)
                    })
                    .collect(),
            );
        }
    }

    // 2. Parenthesized scene list near "escena"/"escenas" or containing scene items
    let mut best_group: Option<(i32, Vec<String>)> = None;
    let bytes = body.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'(' {
            if let Some(rel_end) = body[i + 1..].find(')') {
                let inner = body[i + 1..i + 1 + rel_end].trim();
                let inner_lower = inner.to_lowercase();
                let looks_like_config = (inner_lower.contains("preset ")
                    || inner_lower.contains("voz ")
                    || inner_lower.contains("free_builtin")
                    || inner_lower.contains("gemini_studio"))
                    && !inner_lower.contains("hook")
                    && !inner_lower.contains("cta");
                if !looks_like_config && inner.contains(',') {
                    let items = split_scene_list_items(inner);
                    if items.len() >= 2 {
                        let mut ctx_start = i.saturating_sub(64);
                        while ctx_start < i && !body.is_char_boundary(ctx_start) {
                            ctx_start += 1;
                        }
                        let context_before = body[ctx_start..i].to_lowercase();
                        let mut score = items.len() as i32;
                        if context_before.contains("escena") {
                            score += 10;
                        }
                        if inner_lower.contains("hook") || inner_lower.contains("cta") {
                            score += 5;
                        }
                        if best_group.as_ref().map(|(s, _)| score > *s).unwrap_or(true) {
                            best_group = Some((score, items));
                        }
                    }
                }
                i += rel_end + 2;
                continue;
            }
        }
        i += 1;
    }

    if let Some((_, items)) = best_group {
        let total = items.len();
        return Some(
            items
                .iter()
                .enumerate()
                .map(|(idx, item)| {
                    build_scene_from_raw_segment(idx, total, item, title, &brand_hint)
                })
                .collect(),
        );
    }

    // 3. Colon list after "escenas:" without parens
    let lower_body = body.to_lowercase();
    if let Some(es_pos) = lower_body.find("escena") {
        if let Some(rel_colon) = body[es_pos..].find(':') {
            let after_colon = strip_video_command_boilerplate(&body[es_pos + rel_colon + 1..]);
            let items = split_scene_list_items(&after_colon);
            if items.len() >= 2 {
                let total = items.len();
                return Some(
                    items
                        .iter()
                        .enumerate()
                        .map(|(idx, item)| {
                            build_scene_from_raw_segment(idx, total, item, title, &brand_hint)
                        })
                        .collect(),
                );
            }
        }
    }

    None
}

/// Parses heterogeneous LLM scene arrays (with omitted `id`/`order` or alternate field names like
/// `narration`/`voiceover`/`script`/`text`) into validated `VideoScene` structs.
pub fn parse_flexible_scenes(raw_val: &Value, fallback_title: &str) -> Option<Vec<VideoScene>> {
    let owned_val;
    let array_ref = match raw_val {
        Value::Array(arr) => arr,
        Value::Object(map) => map.get("scenes").and_then(Value::as_array)?,
        Value::String(s) => {
            owned_val = serde_json::from_str::<Value>(s).ok()?;
            match &owned_val {
                Value::Array(arr) => arr,
                Value::Object(map) => map.get("scenes").and_then(Value::as_array)?,
                _ => return None,
            }
        }
        _ => return None,
    };

    let get_first_str = |obj: &serde_json::Map<String, Value>, keys: &[&str]| -> Option<String> {
        for k in keys {
            if let Some(s) = obj.get(*k).and_then(Value::as_str) {
                let trimmed = s.trim();
                if !trimmed.is_empty() {
                    return Some(trimmed.to_string());
                }
            }
        }
        None
    };

    let mut out = Vec::new();
    for (idx, item) in array_ref.iter().enumerate() {
        if let Some(raw_str) = item.as_str() {
            let cleaned = raw_str.trim();
            if cleaned.is_empty() {
                continue;
            }
            let total = array_ref.len().max(1);
            let mut built = build_scene_from_raw_segment(
                idx,
                total,
                cleaned,
                fallback_title,
                &extract_brand_hint(fallback_title),
            );
            built.order = out.len();
            out.push(built);
            continue;
        }
        let Some(obj) = item.as_object() else {
            continue;
        };

        let title = get_first_str(obj, &["title", "name", "heading", "scene"])
            .unwrap_or_else(|| format!("Escena {}", idx + 1));
        let mut narration = get_first_str(
            obj,
            &[
                "narration_text",
                "narration",
                "voiceover",
                "voz",
                "script",
                "text",
                "guion",
                "description",
            ],
        )
        .unwrap_or_default();

        let overlay_raw = get_first_str(
            obj,
            &[
                "on_screen_text",
                "overlay_text",
                "headline",
                "caption",
                "overlay",
            ],
        );
        if narration.is_empty() {
            if let Some(ref ov) = overlay_raw {
                narration = ov.clone();
            } else if !title.starts_with("Escena ") {
                narration = title.clone();
            } else {
                continue;
            }
        }

        let on_screen_text = overlay_raw.unwrap_or_else(|| shorten_overlay(&narration, 44));
        let visual_prompt =
            get_first_str(obj, &["visual_prompt", "visual", "image_prompt", "b_roll"])
                .unwrap_or_else(|| {
                    format!(
                        "Clean dark-mode futuristic editorial visual representing: '{}'",
                        narration
                    )
                });
        let stock_keywords = get_first_str(obj, &["stock_keywords", "keywords"])
            .unwrap_or_else(|| extract_stock_keywords(&narration, fallback_title));
        let duration_hint_secs = obj
            .get("duration_hint_secs")
            .or_else(|| obj.get("duration"))
            .and_then(Value::as_f64)
            .unwrap_or_else(|| estimate_speech_secs(&narration))
            .clamp(2.5, 25.0);
        let motion_effect = obj
            .get("motion_effect")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|m| matches!(*m, "zoom_in" | "zoom_out" | "pan_left" | "static"))
            .unwrap_or(match idx % 3 {
                0 => "zoom_in",
                1 => "zoom_out",
                _ => "pan_left",
            })
            .to_string();

        let id = get_first_str(obj, &["id"])
            .filter(|s| validate_safe_segment(s).is_ok())
            .unwrap_or_else(|| new_id("scn"));

        out.push(VideoScene {
            id,
            order: out.len(),
            title,
            narration_text: narration,
            on_screen_text,
            visual_prompt,
            stock_keywords,
            duration_hint_secs,
            motion_effect,
            voice_override: get_first_str(obj, &["voice_override"]).filter(|v| v != "inherit"),
            visual_override: get_first_str(obj, &["visual_override"]).filter(|v| v != "inherit"),
            audio_file: None,
            visual_file: None,
            visual_kind: None,
            actual_audio_secs: None,
            status: "pending".to_string(),
            error: None,
        });
    }

    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

/// Deterministic script-to-scenes splitter used both as instant default and offline fallback.
pub fn split_text_to_scenes(
    title: &str,
    hook: Option<&str>,
    body: &str,
    cta: Option<&str>,
    b_roll_notes: Option<&str>,
) -> Vec<VideoScene> {
    if hook.map(str::trim).filter(|s| !s.is_empty()).is_none()
        && cta.map(str::trim).filter(|s| !s.is_empty()).is_none()
    {
        if let Some(structured) = extract_structured_scenes_from_prompt(title, body) {
            return structured;
        }
    }

    let cleaned_body = strip_video_command_boilerplate(body);
    let effective_body = if cleaned_body.is_empty() {
        body
    } else {
        cleaned_body.as_str()
    };

    let mut scenes = Vec::new();
    let b_roll = b_roll_notes.unwrap_or("").trim();

    if let Some(h) = hook.map(str::trim).filter(|s| !s.is_empty()) {
        scenes.push(VideoScene {
            id: new_id("scn"),
            order: scenes.len(),
            title: "Hook (0-3s)".to_string(),
            narration_text: h.to_string(),
            on_screen_text: shorten_overlay(h, 52),
            visual_prompt: format!(
                "High-contrast cinematic vertical shot illustrating hook: '{}'. {}",
                h, b_roll
            )
            .trim()
            .to_string(),
            stock_keywords: extract_stock_keywords(h, title),
            duration_hint_secs: estimate_speech_secs(h),
            motion_effect: "zoom_in".to_string(),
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

    let chunks = chunk_narration_paragraphs(effective_body);
    let total_body = chunks.len();
    for (idx, chunk) in chunks.into_iter().enumerate() {
        let scene_num = idx + 1;
        let motion = match idx % 3 {
            0 => "zoom_in",
            1 => "zoom_out",
            _ => "pan_left",
        };
        scenes.push(VideoScene {
            id: new_id("scn"),
            order: scenes.len(),
            title: if total_body == 1 {
                "Idea Clave".to_string()
            } else {
                format!("Punto {}", scene_num)
            },
            narration_text: chunk.clone(),
            on_screen_text: shorten_overlay(&chunk, 42),
            visual_prompt: format!(
                "Clean dark-mode futuristic editorial visual representing: '{}'. {}",
                chunk, b_roll
            )
            .trim()
            .to_string(),
            stock_keywords: extract_stock_keywords(&chunk, title),
            duration_hint_secs: estimate_speech_secs(&chunk),
            motion_effect: motion.to_string(),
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

    if let Some(c) = cta.map(str::trim).filter(|s| !s.is_empty()) {
        scenes.push(VideoScene {
            id: new_id("scn"),
            order: scenes.len(),
            title: "Cierre / CTA".to_string(),
            narration_text: c.to_string(),
            on_screen_text: shorten_overlay(c, 40),
            visual_prompt: format!("Clean dynamic closing frame for CTA: '{}'", c),
            stock_keywords: "technology futuristic minimal".to_string(),
            duration_hint_secs: estimate_speech_secs(c),
            motion_effect: "zoom_out".to_string(),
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

    if scenes.is_empty() {
        let fallback_text = if title.trim().is_empty() {
            "Video creado con Aegis Video Studio"
        } else {
            title.trim()
        };
        scenes.push(VideoScene {
            id: new_id("scn"),
            order: 0,
            title: "Escena 1".to_string(),
            narration_text: fallback_text.to_string(),
            on_screen_text: shorten_overlay(fallback_text, 40),
            visual_prompt: format!("Visual minimalista y tecnológico sobre: {}", fallback_text),
            stock_keywords: extract_stock_keywords(fallback_text, title),
            duration_hint_secs: 4.5,
            motion_effect: "zoom_in".to_string(),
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

    scenes
}
