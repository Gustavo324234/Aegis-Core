use super::onboarding::{extract_name_from_phrase, sanitise_name_token};
use super::{
    is_pure_thanks, CHAT_HISTORY_LIMIT, DEFAULT_CHAT_HISTORY_LIMIT, MAX_CHAT_HISTORY_LIMIT,
};

// CORE-423: el atajo kernel coincide con el de la UI.
#[test]
fn pure_thanks_detection_matches_ui() {
    for sample in [
        "gracias",
        "Gracias!",
        "  muchas gracias 😊  ",
        "muchísimas gracias",
        "gracias por tu ayuda",
        "thanks",
        "Thank you very much!!",
        "Mil gracias!!!",
        "[CONTEXT: Currently playing \"Aegis Theme\"]\ngracias",
    ] {
        assert!(is_pure_thanks(sample), "debió detectar: {sample}");
    }
    for sample in [
        "gracias, hacé tal cosa",
        "gracias por avisarme de la reunión de mañana",
        "no gracias",
        "gracioso",
        "",
    ] {
        assert!(!is_pure_thanks(sample), "no debió detectar: {sample}");
    }
}

// CORE-421: default y clamp de la ventana configurable.
#[test]
fn chat_history_window_defaults_and_bounds() {
    assert_eq!(DEFAULT_CHAT_HISTORY_LIMIT, 60);
    const {
        assert!(DEFAULT_CHAT_HISTORY_LIMIT < MAX_CHAT_HISTORY_LIMIT);
    }
    assert!(*CHAT_HISTORY_LIMIT >= 1 && *CHAT_HISTORY_LIMIT <= MAX_CHAT_HISTORY_LIMIT);
}

#[test]
fn extract_name_single_token() {
    assert_eq!(extract_name_from_phrase("Aegis"), Some("Aegis".to_string()));
    assert_eq!(
        extract_name_from_phrase("  aegis  "),
        Some("Aegis".to_string())
    );
    assert_eq!(extract_name_from_phrase("MARIA"), Some("Maria".to_string()));
}

#[test]
fn extract_name_from_te_llamare_phrase() {
    // The exact failure from the smoke test: "hola! te llamare Aegis"
    // used to persist as the entire string. Now must extract "Aegis".
    assert_eq!(
        extract_name_from_phrase("hola! te llamare Aegis"),
        Some("Aegis".to_string())
    );
    assert_eq!(
        extract_name_from_phrase("Te llamaré Lucía"),
        Some("Lucía".to_string())
    );
    assert_eq!(
        extract_name_from_phrase("llamame Eve"),
        Some("Eve".to_string())
    );
    assert_eq!(
        extract_name_from_phrase("tu nombre es Pepe"),
        Some("Pepe".to_string())
    );
    assert_eq!(
        extract_name_from_phrase("quiero que te llames Aegis"),
        Some("Aegis".to_string())
    );
    assert_eq!(
        extract_name_from_phrase("me gustaría que te llames Aegis"),
        Some("Aegis".to_string())
    );
    assert_eq!(
        extract_name_from_phrase("mi asistente se llamará Aegis"),
        Some("Aegis".to_string())
    );
    assert_eq!(
        extract_name_from_phrase("te podes llamar Aegis"),
        Some("Aegis".to_string())
    );
}

#[test]
fn extract_name_strips_trailing_punctuation() {
    assert_eq!(
        extract_name_from_phrase("te llamo Aegis."),
        Some("Aegis".to_string())
    );
    assert_eq!(
        extract_name_from_phrase("Tu nombre es Lucía, espero que te guste"),
        Some("Lucía".to_string())
    );
}

#[test]
fn extract_name_two_word_name() {
    assert_eq!(
        extract_name_from_phrase("María José"),
        Some("María José".to_string())
    );
}

#[test]
fn extract_name_rejects_garbage() {
    // Long rambling input with no clear name pattern → caller asks again
    assert_eq!(extract_name_from_phrase("ehh no se decime vos"), None);
    assert_eq!(extract_name_from_phrase(""), None);
    assert_eq!(extract_name_from_phrase("..."), None);
    assert_eq!(extract_name_from_phrase("123"), None);
}

#[test]
fn sanitise_name_drops_too_long() {
    // 31 chars → reject
    let long = "AbcdefghijklmnopqrstuvwxyzAbcde";
    assert_eq!(sanitise_name_token(long), None);
}
