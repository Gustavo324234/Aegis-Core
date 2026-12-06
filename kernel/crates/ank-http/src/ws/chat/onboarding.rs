use super::history_traces::append_to_chat_history;
use axum::extract::ws::{Message, WebSocket};
use serde_json::json;
use std::sync::LazyLock;

/// CORE-189: tenants whose onboarding state is already settled (persona or
/// step persisted). Lets reconnecting WebSocket sessions skip the SQLCipher
/// enclave open during the onboarding check — the enclave init costs ~600ms
/// and was being re-triggered every ~2 minutes by idle client reconnects.
static ONBOARDING_SETTLED_TENANTS: LazyLock<std::sync::RwLock<std::collections::HashSet<String>>> =
    LazyLock::new(|| std::sync::RwLock::new(std::collections::HashSet::new()));

/// CORE-359: Invalidate cached onboarding status when a tenant or its persona is deleted.
pub fn invalidate_onboarding_cache(tenant_id: &str) {
    if let Ok(mut set) = ONBOARDING_SETTLED_TENANTS.write() {
        set.remove(tenant_id);
    }
}

pub(super) async fn maybe_start_onboarding(socket: &mut WebSocket, tenant_id: &str, hash: &str) {
    // 2.5 Onboarding check
    // CORE-189: opening the SQLCipher enclave costs ~600ms and logs
    // "Secure Enclave initialized" — doing it on EVERY (re)connect meant a
    // client that reconnects every couple of minutes re-initialized the
    // enclave for hours with zero tasks processed. Once a tenant has a
    // persona or an onboarding step recorded that fact never reverts, so
    // remember it in-process and skip the enclave entirely on reconnects.
    let should_onboard = {
        let cached = ONBOARDING_SETTLED_TENANTS
            .read()
            .map(|s| s.contains(tenant_id))
            .unwrap_or(false);
        if cached {
            false
        } else {
            let tid_chk = tenant_id.to_string();
            match ank_core::enclave::TenantDB::with_async(
                tenant_id.to_string(),
                hash.to_string(),
                |db| {
                    let has_persona = db.get_persona().ok().flatten().is_some();
                    let has_step = db.get_onboarding_step().ok().flatten().is_some();
                    Ok((has_persona, has_step))
                },
            )
            .await
            {
                Ok((has_persona, has_step)) => {
                    if has_persona || has_step {
                        if let Ok(mut s) = ONBOARDING_SETTLED_TENANTS.write() {
                            s.insert(tid_chk);
                        }
                    }
                    !has_persona && !has_step
                }
                Err(_) => false,
            }
        }
    };

    if should_onboard {
        // Iniciar onboarding — guardar step e inmediatamente saludar
        let _ = ank_core::enclave::TenantDB::with_async(
            tenant_id.to_string(),
            hash.to_string(),
            |db| db.set_onboarding_step("awaiting_name"),
        )
        .await;
        let greeting = "Hola! Soy tu nuevo asistente personal 👋\n¿Cómo querés que me llame?";
        send_local_reply(socket, greeting).await;
        let _ = append_to_chat_history(tenant_id, "ASSISTANT", greeting).await;
    }
}

/// Handles onboarding replies (`awaiting_name` / `awaiting_style`).
/// Returns `true` when the turn was consumed by onboarding so the caller skips normal dispatch.
pub(super) async fn try_handle_onboarding_turn(
    socket: &mut WebSocket,
    tenant_id: &str,
    hash: &str,
    prompt: &str,
) -> bool {
    // Intercept onboarding steps
    let onboarding_step =
        ank_core::enclave::TenantDB::with_async(tenant_id.to_string(), hash.to_string(), |db| {
            Ok(db.get_onboarding_step().ok().flatten())
        })
        .await
        .ok()
        .flatten();

    match onboarding_step.as_deref() {
        // ── STEP 1: El usuario está respondiendo con el nombre ──
        Some("awaiting_name") => {
            // CORE-FIX: parse the user's reply instead of dumping the
            // whole phrase into the name field. Before this, saying
            // "hola! te llamare Aegis" stored "hola! te llamare Aegis"
            // as the assistant's name, producing "Ya soy hola! te
            // llamare Aegis, tu asistente..." in step 2.
            let parsed = extract_name_from_phrase(prompt);
            let (name, needs_clarification) = match parsed {
                Some(n) => (n, false),
                None => (prompt.trim().to_string(), true),
            };

            if needs_clarification {
                // Couldn't extract a clear name — ask again instead of
                // persisting garbage. Don't advance the step.
                let _ = append_to_chat_history(tenant_id, "USER", prompt).await;
                let clarify = "No te entendí bien 🙂 ¿Podés decirme \
                                       solo el nombre que querés que use? \
                                       Por ejemplo: \"Aegis\" o \"llamame Lucía\".";
                send_local_reply(socket, clarify).await;
                let _ = append_to_chat_history(tenant_id, "ASSISTANT", clarify).await;
                return true;
            }

            let name_for_db = name.clone();
            let _ = ank_core::enclave::TenantDB::with_async(
                tenant_id.to_string(),
                hash.to_string(),
                move |db| {
                    let _ = db.set_onboarding_name(&name_for_db);
                    let _ = db.set_onboarding_step("awaiting_style");
                    Ok(())
                },
            )
            .await;

            let msg = format!(
                "¡{}! Me encanta ese nombre 😄\n\
                         A partir de ahora me llamaré {}.\n\n\
                         Ahora dime, ¿qué tipo de personalidad preferís que adopte?\n\n\
                         · Profesional y preciso\n\
                         · Casual y amigable\n\
                         · Directo y sin rodeos\n\
                         · Curioso y creativo\n\n\
                         (o describímela con tus palabras)",
                name, name
            );
            let _ = append_to_chat_history(tenant_id, "USER", prompt).await;
            send_local_reply(socket, &msg).await;
            let _ = append_to_chat_history(tenant_id, "ASSISTANT", &msg).await;
            return true;
        }

        // ── STEP 2: El usuario está eligiendo la personalidad ──
        Some("awaiting_style") => {
            let style_input = prompt.trim().to_string();

            let saved_name = ank_core::enclave::TenantDB::with_async(
                tenant_id.to_string(),
                hash.to_string(),
                move |db| {
                    let name = db
                        .get_onboarding_name()
                        .ok()
                        .flatten()
                        .unwrap_or_else(|| "Aegis".to_string());

                    let style_desc = map_style_to_description(&style_input);

                    let persona = format!(
                        "Tu nombre es {}. {}\n\
                                 Eres el asistente personal del usuario. Cuando sea apropiado \
                                 te referís a vos mismo como {}. Mantenés este estilo en \
                                 todas tus respuestas sin excepción.",
                        name, style_desc, name
                    );

                    let _ = db.set_persona(&persona);
                    let _ = db.clear_onboarding();
                    Ok((name, style_input))
                },
            )
            .await;

            if let Ok((name, style_label_input)) = saved_name {
                let msg = format!(
                    "Perfecto! Ya soy **{}**, tu asistente {} 🚀\n\n\
                             Podés cambiar mi personalidad cuando quieras desde \
                             Configuración.\n\n\
                             ¿En qué te puedo ayudar hoy?",
                    name,
                    friendly_style_label(&style_label_input)
                );
                let _ = append_to_chat_history(tenant_id, "USER", prompt).await;
                send_local_reply(socket, &msg).await;
                let _ = append_to_chat_history(tenant_id, "ASSISTANT", &msg).await;
            }
            return true;
        }
        _ => {}
    }

    false
}

/// CORE-FIX: extract the assistant's name out of a free-form reply during
/// the onboarding "awaiting_name" step. The user often writes a phrase like
/// "hola! te llamare Aegis" instead of just "Aegis", and the previous code
/// stored the whole phrase as the name.
///
/// Strategy (in order of precedence):
/// 1. Common pattern: "te llamare X", "te llamo X", "tu nombre es X",
///    "llamate X", "llamame X" → extract X (one or two tokens after).
/// 2. If the reply is a single token (1-30 chars, mostly letters) → that IS the name.
/// 3. If the reply is 2-3 short tokens looking like a name (each ≤ 20 chars,
///    alphabetic + accents) → join them.
/// 4. Otherwise → None (caller asks for clarification).
pub(super) fn extract_name_from_phrase(prompt: &str) -> Option<String> {
    let trimmed = prompt.trim();
    if trimmed.is_empty() {
        return None;
    }

    // 1. Pattern-match common "tell me your name" phrasings.
    let lower = trimmed.to_lowercase();
    let patterns = [
        "mi asistente se llamará ",
        "mi asistente se llamara ",
        "mi asistente se llama ",
        "me gustaría que te llames ",
        "me gustaria que te llames ",
        "quiero que te llames ",
        "quiero que seas ",
        "te puedes llamar ",
        "te podes llamar ",
        "puedes llamarte ",
        "podes llamarte ",
        "ponete de nombre ",
        "ponte de nombre ",
        "que te llames ",
        "se llamará ",
        "se llamara ",
        "se llama ",
        "te llamare ",
        "te llamaré ",
        "te llamo ",
        "tu nombre es ",
        "tu nombre será ",
        "tu nombre va a ser ",
        "llamate ",
        "llámate ",
        "llamame ",
        "llámame ",
        "te voy a llamar ",
        "vas a ser ",
        "te llamaras ",
        "te llamarás ",
        "me llamas ",
        "llamarte ",
        "ponete ",
        "ponte ",
        "serás ",
        "seras ",
        "your name is ",
        "call you ",
        "i'll call you ",
        "name is ",
    ];
    for pat in &patterns {
        if let Some(idx) = lower.find(pat) {
            // Take what's after the pattern, trim, and grab up to the first
            // sentence-ending punctuation (so we don't pull in "Aegis. Es muy lindo").
            let after = &trimmed[idx + pat.len()..];
            let candidate = after
                .split(['.', ',', '!', '?', '\n', ';', ':'])
                .next()
                .unwrap_or("")
                .trim()
                .trim_end_matches(|c: char| !c.is_alphanumeric());
            if let Some(name) = sanitise_name_token(candidate) {
                return Some(name);
            }
        }
    }

    // 2. Single token → that's the name.
    let tokens: Vec<&str> = trimmed.split_whitespace().collect();
    if tokens.len() == 1 {
        return sanitise_name_token(tokens[0]);
    }

    // 3. 2-3 short alphabetic tokens → join as "First Middle Last".
    if tokens.len() <= 3
        && tokens.iter().all(|t| {
            t.len() <= 20
                && t.chars()
                    .all(|c| c.is_alphabetic() || matches!(c, '\'' | '-' | '.'))
        })
    {
        return sanitise_name_token(trimmed);
    }

    None
}

/// Trims and lightly validates a candidate name. Returns the title-cased
/// version when it looks reasonable, None otherwise. Refuses obvious garbage
/// like punctuation-only strings or things longer than 30 chars.
pub(super) fn sanitise_name_token(raw: &str) -> Option<String> {
    let clean: String = raw
        .trim()
        .trim_matches(|c: char| !c.is_alphanumeric())
        .to_string();
    if clean.is_empty() || clean.len() > 30 {
        return None;
    }
    // Must contain at least one alphabetic character.
    if !clean.chars().any(|c| c.is_alphabetic()) {
        return None;
    }
    // Title-case each whitespace-separated word.
    let titled: String = clean
        .split_whitespace()
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                Some(first) => first
                    .to_uppercase()
                    .chain(chars.flat_map(|c| c.to_lowercase()))
                    .collect::<String>(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    Some(titled)
}

/// Convierte la elección del usuario en una instrucción de Persona.
/// Si no coincide con ninguna opción, usa el texto libre directamente.
fn map_style_to_description(input: &str) -> String {
    let s = input.to_lowercase();
    if s.contains("profesional") || s.contains("preciso") || s.contains("formal") {
        "Sos profesional y preciso. Comunicás con claridad y rigor, \
         sin lenguaje informal."
            .to_string()
    } else if s.contains("casual") || s.contains("amigable") || s.contains("cercano") {
        "Sos casual y amigable, como un amigo de confianza. \
         Usás un tono cálido, natural y relajado."
            .to_string()
    } else if s.contains("directo") || s.contains("sin rodeos") || s.contains("conciso") {
        "Sos directo y sin rodeos. Respondés de forma breve y clara, \
         sin relleno innecesario."
            .to_string()
    } else if s.contains("curioso") || s.contains("creativo") || s.contains("expresivo") {
        "Sos curioso y creativo. Aportás perspectivas originales \
         y no tenés miedo de ser expresivo."
            .to_string()
    } else {
        // Usar el texto libre del usuario como instrucción directa
        format!("Tu estilo de comunicación: {}.", input)
    }
}

/// Label amigable para el mensaje de confirmación.
fn friendly_style_label(input: &str) -> &str {
    let s = input.to_lowercase();
    if s.contains("profesional") || s.contains("preciso") {
        "profesional y preciso"
    } else if s.contains("casual") || s.contains("amigable") {
        "casual y amigable"
    } else if s.contains("directo") || s.contains("sin rodeos") {
        "directo y sin rodeos"
    } else if s.contains("curioso") || s.contains("creativo") {
        "curioso y creativo"
    } else {
        "personalizado"
    }
}

/// Envía una respuesta local al WebSocket como si fuera el agente.
/// La usan el onboarding y los atajos zero-token (CORE-423).
pub(super) async fn send_local_reply(socket: &mut WebSocket, text: &str) {
    let pid = format!("onboard_{}", uuid::Uuid::new_v4().simple());
    let _ = socket
        .send(Message::Text(
            json!({ "event": "kernel_event", "pid": pid, "data": { "pid": pid, "output": text } })
                .to_string(),
        ))
        .await;
    let _ = socket
        .send(Message::Text(
            json!({ "event": "kernel_event", "pid": pid, "data": {
                "pid": pid,
                "status_update": { "state": "STATE_COMPLETED" }
            }})
            .to_string(),
        ))
        .await;
}
