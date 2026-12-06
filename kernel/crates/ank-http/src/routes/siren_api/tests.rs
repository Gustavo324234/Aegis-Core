use super::neural_tts::{
    build_neural_voices_payload, normalize_edge_voice_override, validate_neural_tts_text,
    MAX_NEURAL_TTS_CHARS,
};
use super::webrtc::resample_linear;
use super::{mask_secret, resolve_secret_input};

#[test]
fn test_mask_and_resolve_secret_roundtrip() {
    assert_eq!(mask_secret(""), "");
    assert_eq!(mask_secret("abc"), "••••••••");
    assert_eq!(mask_secret("sk_live_1234567890abcd"), "••••••••abcd");

    let masked = mask_secret("sk_live_1234567890abcd");
    assert_eq!(
        resolve_secret_input(&masked, "sk_live_1234567890abcd"),
        "sk_live_1234567890abcd"
    );
    assert_eq!(
        resolve_secret_input("sk_new_secret_9999", "sk_live_1234567890abcd"),
        "sk_new_secret_9999"
    );
    assert_eq!(resolve_secret_input("", "sk_live_1234567890abcd"), "");
}

#[test]
fn test_resample_linear_16k_and_22k_to_48k() {
    let input_16k = vec![1000i16; 160]; // 10ms @ 16kHz
    let out_48k = resample_linear(&input_16k, 16000, 48000);
    assert_eq!(out_48k.len(), 480); // 10ms @ 48kHz
    assert!(out_48k.iter().all(|&s| (s - 1000).abs() <= 1));

    let input_22k = vec![-500i16; 2205]; // 100ms @ 22.05kHz
    let out_22_to_48 = resample_linear(&input_22k, 22050, 48000);
    assert_eq!(out_22_to_48.len(), 4800);
    assert_eq!(resample_linear(&[], 16000, 48000).len(), 0);
    assert_eq!(resample_linear(&input_16k, 0, 48000).len(), 0);
}

#[test]
fn test_neural_tts_validation_and_voice_catalog() {
    assert!(validate_neural_tts_text("").is_err());
    assert!(validate_neural_tts_text("   ").is_err());
    let too_long = "a".repeat(MAX_NEURAL_TTS_CHARS + 1);
    assert!(validate_neural_tts_text(&too_long).is_err());
    assert_eq!(
        validate_neural_tts_text("  Hola Aegis  ").unwrap(),
        "Hola Aegis"
    );

    assert_eq!(
        normalize_edge_voice_override(Some("neural:es-AR-ElenaNeural")),
        Some("es-AR-ElenaNeural".to_string())
    );
    assert_eq!(normalize_edge_voice_override(Some("browser:Sabina")), None);

    let payload = build_neural_voices_payload(false);
    assert_eq!(payload["engine"], "edge-neural");
    let list = payload["voices"].as_array().expect("voices array");
    assert!(list.iter().any(|v| v["id"] == "es-AR-ElenaNeural"));
    assert!(list.iter().any(|v| v["id"] == "es-AR-TomasNeural"));

    let el_payload = build_neural_voices_payload(true);
    assert_eq!(el_payload["engine"], "elevenlabs");
}
