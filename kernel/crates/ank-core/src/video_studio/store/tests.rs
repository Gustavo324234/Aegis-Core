use super::*;
use serde_json::json;

#[test]
fn test_parse_flexible_scenes_without_id_or_order() {
    let raw = json!([
        {
            "title": "Hook",
            "narration_text": "¿Seguís usando diez apps sueltas para trabajar?",
            "on_screen_text": "¿DIEZ APPS SUELTAS?"
        },
        {
            "name": "Módulos a medida",
            "voiceover": "Activá solo los módulos de código, video o negocio que necesitás.",
            "visual": "Modular dark neon architecture blocks"
        },
        {
            "scene": "Privacidad",
            "text": "Tu memoria y archivos viven en un enclave local cifrado."
        },
        {
            "title": "CTA",
            "script": "Probá Aegis OS hoy mismo."
        }
    ]);

    let parsed = parse_flexible_scenes(&raw, "Promo Aegis").expect("must parse 4 scenes");
    assert_eq!(parsed.len(), 4);
    assert!(parsed.iter().all(|s| s.id.starts_with("scn-")));
    assert_eq!(parsed[0].order, 0);
    assert_eq!(parsed[1].order, 1);
    assert_eq!(parsed[2].order, 2);
    assert_eq!(parsed[3].order, 3);
    assert_eq!(parsed[1].title, "Módulos a medida");
    assert!(parsed[1].narration_text.contains("Activá solo"));
    assert!(!parsed[2].visual_prompt.is_empty());
    assert!(!parsed[3].on_screen_text.is_empty());
}

#[test]
fn test_split_text_to_scenes_parenthesized_4_scenes_and_no_meta_boilerplate() {
    let prompt = "Creame un proyecto nuevo vertical 9:16 con preset free_builtin, voz en-US-AndrewMultilingualNeural y 4 escenas promocionando Aegis (Hook 10 apps, Módulos a medida, Privacidad cifrada y CTA). Generá recursos, exportá el MP4 y mostrame la tarjeta para descargarlo.";
    let scenes = split_text_to_scenes("Promo Aegis", None, prompt, None, None);
    assert_eq!(scenes.len(), 4, "Expected 4 scenes, got: {:?}", scenes);
    let joined: String = scenes
        .iter()
        .map(|s| s.narration_text.to_lowercase())
        .collect::<Vec<_>>()
        .join(" ");
    assert!(!joined.contains("creame un proyecto"));
    assert!(!joined.contains("exportá el mp4"));
    assert!(!joined.contains("video promocional vertical"));
    assert!(scenes[0]
        .narration_text
        .to_lowercase()
        .contains("diez apps"));
    assert!(scenes[1].narration_text.to_lowercase().contains("módulos"));
    assert!(scenes[2].narration_text.to_lowercase().contains("cifrado"));
    assert!(scenes[3].narration_text.to_lowercase().contains("aegis"));
}

#[test]
fn test_split_text_to_scenes_numbered_4_scenes() {
    let prompt = "Creame un proyecto nuevo vertical 9:16 con preset gemini_studio, voz Charon y 4 escenas promocionando Aegis: 1) Dejá de usar 10 apps dispersas, 2) Activá solo tus módulos de código, video o negocio, 3) Enclave cifrado local para tu privacidad, y 4) Probá Aegis OS hoy. Generá todo, exportalo a MP4 y pasame el reproductor.";
    let scenes = split_text_to_scenes("Aegis OS", None, prompt, None, None);
    assert_eq!(scenes.len(), 4, "Expected 4 scenes, got: {:?}", scenes);
    assert!(scenes[0].narration_text.contains("10 apps dispersas"));
    assert!(scenes[1].narration_text.contains("módulos de código"));
    assert!(scenes[2]
        .narration_text
        .to_lowercase()
        .contains("enclave cifrado"));
    assert!(scenes[3].narration_text.contains("Aegis OS"));
}
