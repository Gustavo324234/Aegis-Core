use crate::state::AppState;
use ank_core::{
    agents::orchestrator::AgentOrchestrator,
    chal::{ChatMessage, ChatRole},
    pcb::{TaskType, PCB},
    scheduler::SchedulerEvent,
};
use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        Path, State,
    },
    http::HeaderMap,
    response::Response,
    routing::get,
    Router,
};
use chrono;
use futures::StreamExt;
use regex::Regex;
use serde::Deserialize;
use serde_json::json;
use std::sync::LazyLock;
use tokio::sync::broadcast;
use tokio_stream::wrappers::BroadcastStream;
use tracing::warn;

#[allow(clippy::expect_used)]
static MUSIC_PLAY_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\[MUSIC_PLAY:(spotify|youtube):([A-Za-z0-9_:%-]{5,50})\]")
        .unwrap_or_else(|_| panic!("FATAL: music play regex is invalid"))
});

#[allow(clippy::expect_used)]
static MUSIC_CTRL_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\[(MUSIC_PAUSE|MUSIC_RESUME|MUSIC_STOP|MUSIC_VOLUME:(\d{1,3}))\]")
        .unwrap_or_else(|_| panic!("FATAL: music control regex is invalid"))
});

/// CORE-421 (QA-1): cuántos mensajes se inyectan al PCB. Antes era un `12`
/// fijo que hacía perder referencias dichas al principio de la conversación.
/// El historial persistido NUNCA se recorta; solo la ventana del prompt.
const DEFAULT_CHAT_HISTORY_LIMIT: usize = 60;
const MAX_CHAT_HISTORY_LIMIT: usize = 200;

static CHAT_HISTORY_LIMIT: LazyLock<usize> = LazyLock::new(|| {
    std::env::var("AEGIS_CHAT_HISTORY_LIMIT")
        .ok()
        .and_then(|v| v.trim().parse::<usize>().ok())
        .unwrap_or(DEFAULT_CHAT_HISTORY_LIMIT)
        .clamp(1, MAX_CHAT_HISTORY_LIMIT)
});

/// CORE-423 (QA-5): agradecimientos sueltos se responden en el kernel, sin
/// llamar al router. Espejo de `shell/ui/src/utils/thanksReply.ts`; cualquier
/// contenido adicional ("gracias, hacé tal cosa") sigue el flujo normal.
#[allow(clippy::expect_used)]
static PURE_THANKS_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^(?:(?:muchas|muchisimas|muy|mil|un monton de|un millon de)\s+)*gracias(?:\s+por\s+(?:todo|todos|tu ayuda|la ayuda|la info|la informacion|el dato|los datos|ayudarme|avisarme|eso|ello|venir|contestar))?$",
    )
    .unwrap_or_else(|_| panic!("FATAL: pure thanks regex is invalid"))
});

#[allow(clippy::expect_used)]
static PURE_THANKS_EN_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^(?:thanks|thank you|thx|ty|cheers|many thanks|thanks a lot|thank you very much|thanks heaps|i appreciate it|appreciate it)$",
    )
    .unwrap_or_else(|_| panic!("FATAL: english thanks regex is invalid"))
});

fn normalize_thanks_text(raw: &str) -> String {
    // Sin unicode-normalization: plegamos los acentos del español directamente.
    let folded: String = raw
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'ä' | 'â' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            _ => c,
        })
        .collect();
    folded
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// `chatSlice.ts` antepone `[CONTEXT: Currently playing "..."]` cuando hay
/// música; ese prefijo no debe convertir un "gracias" en un gasto de tokens.
#[allow(clippy::expect_used)]
static CONTEXT_PREFIX_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^\[CONTEXT:[^\]\n]*\]\s*")
        .unwrap_or_else(|_| panic!("FATAL: context prefix regex is invalid"))
});

fn is_pure_thanks(raw: &str) -> bool {
    let normalized = normalize_thanks_text(CONTEXT_PREFIX_RE.replace(raw, "").as_ref());
    !normalized.is_empty()
        && (PURE_THANKS_RE.is_match(&normalized) || PURE_THANKS_EN_RE.is_match(&normalized))
}

fn thanks_reply(ui_lang: Option<&str>) -> &'static str {
    const ES: [&str; 4] = [
        "De nada 😊",
        "Con gusto",
        "No hay de qué",
        "Encantado de ayudarte",
    ];
    const EN: [&str; 4] = [
        "You're welcome 😊",
        "Happy to help",
        "No problem",
        "Anytime",
    ];
    let is_en = ui_lang
        .map(|l| l.trim().eq_ignore_ascii_case("en"))
        .unwrap_or(false);
    let replies = if is_en { &EN } else { &ES };
    let now = chrono::Local::now().timestamp_millis().max(0) as usize;
    replies[now % replies.len()]
}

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

pub fn router() -> Router<AppState> {
    Router::new().route("/:tenant_id", get(ws_chat_handler))
}

pub async fn ws_chat_handler(
    ws: WebSocketUpgrade,
    Path(tenant_id): Path<String>,
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Response {
    let (session_key_hash, protocol_header) =
        match crate::citadel::authenticate_ws_upgrade(&state, &tenant_id, &headers, "ChatWS").await
        {
            Ok(res) => res,
            Err(resp) => return resp,
        };

    let ws = if let Some(proto) = protocol_header {
        ws.protocols([proto])
    } else {
        ws
    };

    ws.on_upgrade(move |socket| handle_chat(socket, tenant_id, session_key_hash, state))
}

#[derive(Deserialize, Clone)]
struct IncomingImage {
    mime_type: String,
    data_base64: String,
}

#[derive(Deserialize)]
struct ChatAction {
    #[serde(default = "default_action")]
    action: String,
    prompt: Option<String>,
    pid: Option<String>,
    #[serde(default)]
    model_override: Option<String>,
    #[serde(default)]
    ui_lang: Option<String>,
    #[serde(default)]
    images: Vec<IncomingImage>,
}

fn default_action() -> String {
    "submit".to_string()
}

const MAX_CHAT_IMAGES_PER_TURN: usize = 4;
const MAX_CHAT_IMAGE_BYTES: usize = 4 * 1024 * 1024;

/// CORE-439: Valida magic bytes reales de PNG/JPEG/WebP/GIF y normaliza el MIME type.
fn validate_and_decode_image(
    img: &IncomingImage,
) -> Result<(&'static str, &'static str, Vec<u8>), &'static str> {
    use base64::Engine as _;
    let raw_b64 = img
        .data_base64
        .trim()
        .split_once("base64,")
        .map(|(_, rest)| rest)
        .unwrap_or(img.data_base64.trim());

    let bytes = base64::engine::general_purpose::STANDARD
        .decode(raw_b64)
        .map_err(|_| "Imagen base64 inválida")?;
    if bytes.is_empty() || bytes.len() > MAX_CHAT_IMAGE_BYTES {
        return Err("La imagen supera el límite de 4 MB o está vacía");
    }

    let detected = if bytes.starts_with(&[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]) {
        ("image/png", "png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        ("image/jpeg", "jpg")
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        ("image/webp", "webp")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        ("image/gif", "gif")
    } else {
        return Err("Formato de imagen no soportado (usá PNG, JPEG, WebP o GIF)");
    };

    let claimed = img.mime_type.trim().to_ascii_lowercase();
    if !claimed.is_empty()
        && claimed != detected.0
        && !(claimed == "image/jpg" && detected.0 == "image/jpeg")
    {
        return Err("El tipo MIME de la imagen no coincide con su contenido");
    }

    Ok((detected.0, detected.1, bytes))
}

/// CORE-FIX (A4): structured error event for the client. `code` is a stable
/// machine-readable identifier the UI can match on; `message` is in Spanish
/// and meant for end-users; `detail` is an optional technical detail kept
/// out of the user-facing message but available for debugging panels.
fn error_event(code: &str, message: &str, detail: Option<&str>) -> String {
    json!({
        "event": "error",
        "data": {
            "code": code,
            "message": message,
            "detail": detail,
        }
    })
    .to_string()
}

async fn handle_chat(
    mut socket: WebSocket,
    tenant_id: String,
    session_key_hash: String,
    state: AppState,
) {
    let hash = session_key_hash;

    // 2. Welcome Syslog
    let _ = socket
        .send(Message::Text(
            json!({
                "event": "syslog",
                "data": format!("Aegis Shell established secure bridge for tenant: {}", tenant_id)
            })
            .to_string(),
        ))
        .await;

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
            .map(|s| s.contains(&tenant_id))
            .unwrap_or(false);
        if cached {
            false
        } else {
            let tid_chk = tenant_id.clone();
            match ank_core::enclave::TenantDB::with_async(tenant_id.clone(), hash.clone(), |db| {
                let has_persona = db.get_persona().ok().flatten().is_some();
                let has_step = db.get_onboarding_step().ok().flatten().is_some();
                Ok((has_persona, has_step))
            })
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
        let _ = ank_core::enclave::TenantDB::with_async(tenant_id.clone(), hash.clone(), |db| {
            db.set_onboarding_step("awaiting_name")
        })
        .await;
        let greeting = "Hola! Soy tu nuevo asistente personal 👋\n¿Cómo querés que me llame?";
        send_local_reply(&mut socket, greeting).await;
        let _ = append_to_chat_history(&tenant_id, "ASSISTANT", greeting).await;
    }

    // CORE-260 + CORE-421: Cache de historial de la sesión WebSocket.
    // Al conectar/reconectar precarga los últimos turnos reales desde chat_history.log
    // (omitiendo recordatorios automáticos) para no perder el hilo si hubo F5 o sleep.
    let history_window = *CHAT_HISTORY_LIMIT;
    let initial_history = crate::routes::chat_history::load_recent_session_messages(
        &state.config.data_dir,
        &tenant_id,
        history_window,
    )
    .await;
    let session_history: std::sync::Arc<
        tokio::sync::Mutex<std::collections::VecDeque<ChatMessage>>,
    > = std::sync::Arc::new(tokio::sync::Mutex::new(
        initial_history.into_iter().collect(),
    ));

    // CORE-327: una conversación = una conexión WebSocket. Cada PCB que
    // origine este socket lleva este id para que el sticky cache del CMR
    // mantenga el mismo modelo dentro del hilo sin mezclar chats paralelos.
    let conversation_id = uuid::Uuid::new_v4().to_string();

    // 3. Subscribe to workspace events (CORE-175)
    let mut workspace_rx = state.workspace_events.subscribe();

    // CORE-268: Registrar canal de AgentEvents en el orchestrator y suscribirse.
    state
        .agent_orchestrator
        .set_event_channel((*state.agent_event_tx).clone());
    let mut agent_event_rx = state.agent_event_tx.subscribe();

    // Re-attach: a reconnecting client missed every AgentEvent broadcast while it
    // was away. Replay the current tree snapshot and any unanswered supervisor
    // questions so the dashboard repopulates and the question modal re-appears,
    // instead of leaving the user blind to work that's still running.
    {
        let nodes = state
            .agent_orchestrator
            .tree_snapshot_for_tenant(&tenant_id)
            .await;
        if !nodes.is_empty() {
            let snapshot = ank_core::agents::event::AgentEvent::TreeSnapshot { nodes };
            if let Ok(data) = serde_json::to_value(&snapshot) {
                let frame = json!({ "event": "agent_event", "data": data });
                let _ = socket.send(Message::Text(frame.to_string())).await;
            }
        }
        for question in state
            .agent_orchestrator
            .pending_questions_for_tenant(&tenant_id)
            .await
        {
            if let Ok(data) = serde_json::to_value(&question) {
                let frame = json!({ "event": "agent_event", "data": data });
                let _ = socket.send(Message::Text(frame.to_string())).await;
            }
        }
    }

    // CORE-279: Ticker de keepalive — ping cada 30s para mantener la conexión viva
    // a través de proxies (Cloudflare, nginx, etc.) que cierran conexiones idle.
    let mut ping_interval = tokio::time::interval(std::time::Duration::from_secs(30));
    ping_interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    // CORE-441 / CORE-442: Suscripción al canal central de eventos proactivos y recordatorios.
    state.outbox_router.register_ws_client(&tenant_id).await;
    if !hash.is_empty() {
        state
            .live_sessions
            .write()
            .await
            .insert(tenant_id.clone(), hash.clone());
    }
    let mut realtime_rx = state.outbox_router.subscribe();

    // 4. Loop
    let mut last_failed_prompt: Option<String> = None;
    let mut last_ui_lang = String::new();
    loop {
        // Forward pending workspace events for this tenant before waiting
        loop {
            match workspace_rx.try_recv() {
                Ok(event) if event.tenant_id == tenant_id || event.tenant_id == "*" => {
                    let _ = socket.send(Message::Text(event.payload.to_string())).await;
                }
                Ok(_) => {}
                Err(_) => break,
            }
        }

        let msg = tokio::select! {
            ws_next = socket.recv() => {
                match ws_next {
                    Some(Ok(m)) => m,
                    _ => break,
                }
            }
            ws_ev = workspace_rx.recv() => {
                match ws_ev {
                    Ok(event) if event.tenant_id == tenant_id || event.tenant_id == "*" => {
                        let _ = socket.send(Message::Text(event.payload.to_string())).await;
                    }
                    Err(broadcast::error::RecvError::Lagged(n)) => {
                        warn!("[ChatWS] tenant={} workspace_rx lagged by {} events", tenant_id, n);
                    }
                    _ => {}
                }
                continue;
            }
            event_result = agent_event_rx.recv() => {
                // CORE-274: envelope estándar { "event": "agent_event", "data": {...} }
                match event_result {
                    Ok(event) => {
                        // CORE-FIX (security): the AgentEvent broadcast is global —
                        // only forward events that belong to THIS tenant.
                        if state
                            .agent_orchestrator
                            .agent_event_belongs_to_tenant(&event, &tenant_id)
                            .await
                        {
                            let _ = append_to_agent_traces(&tenant_id, &event).await;

                            if let Ok(data) = serde_json::to_value(&event) {
                                let frame = json!({ "event": "agent_event", "data": data });
                                let _ = socket.send(Message::Text(frame.to_string())).await;
                            }
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(n)) => {
                        warn!("[ChatWS] tenant={} agent_event_rx lagged by {} events", tenant_id, n);
                    }
                    Err(_) => {}
                }
                continue;
            }
            // CORE-279: ping keepalive
            _ = ping_interval.tick() => {
                if socket.send(Message::Ping(vec![])).await.is_err() {
                    break;
                }
                continue;
            }
            rt_ev = realtime_rx.recv() => {
                match rt_ev {
                    Ok(ev) if ev.tenant_id == tenant_id => {
                        let frame = json!({ "event": ev.event_type, "data": ev.payload });
                        let _ = socket.send(Message::Text(frame.to_string())).await;
                    }
                    Err(broadcast::error::RecvError::Lagged(n)) => {
                        warn!("[ChatWS] tenant={} realtime_rx lagged by {} events", tenant_id, n);
                    }
                    _ => {}
                }
                continue;
            }
        };

        let msg_text = match msg {
            Message::Text(t) => t,
            Message::Pong(_) => continue, // CORE-279: el browser responde automáticamente
            Message::Close(_) => break,
            _ => continue,
        };

        let action: ChatAction = match serde_json::from_str(&msg_text) {
            Ok(a) => a,
            Err(e) => {
                let _ = socket
                    .send(Message::Text(error_event(
                        "invalid_payload",
                        "El mensaje no tiene el formato esperado. Reintentá.",
                        Some(&e.to_string()),
                    )))
                    .await;
                continue;
            }
        };

        if let Some(ref lang_raw) = action.ui_lang {
            let norm_lang = lang_raw.trim().to_ascii_lowercase();
            if matches!(norm_lang.as_str(), "es" | "en") && norm_lang != last_ui_lang {
                last_ui_lang = norm_lang.clone();
                let _ = ank_core::enclave::TenantDB::with_async(
                    tenant_id.clone(),
                    hash.clone(),
                    move |db| db.set_kv("ui_lang", &norm_lang),
                )
                .await;
            }
        }

        if action.action == "clear_history" {
            let mut history = session_history.lock().await;
            history.clear();
            let _ = socket
                .send(Message::Text(
                    json!({
                        "event": "syslog",
                        "data": "Historial de sesión en memoria limpiado con éxito."
                    })
                    .to_string(),
                ))
                .await;
            continue;
        } else if action.action == "watch" {
            if let Some(pid) = action.pid {
                let _ = socket
                    .send(Message::Text(
                        json!({
                            "event": "status",
                            "data": format!("Watching Task PID: {}", pid),
                            "pid": pid
                        })
                        .to_string(),
                    ))
                    .await;
                stream_task_events(&mut socket, &pid, &state, &mut agent_event_rx, &tenant_id)
                    .await;
            } else {
                let _ = socket
                    .send(Message::Text(error_event(
                        "missing_pid",
                        "Falta el ID de la tarea a observar.",
                        None,
                    )))
                    .await;
            }
        } else {
            // submit
            let prompt = match action.prompt {
                Some(p) if !p.trim().is_empty() || !action.images.is_empty() => {
                    if p.trim().is_empty() {
                        "Analizá esta imagen.".to_string()
                    } else {
                        p
                    }
                }
                _ => {
                    let _ = socket
                        .send(Message::Text(error_event(
                            "empty_prompt",
                            "Mandaste un mensaje vacío.",
                            None,
                        )))
                        .await;
                    continue;
                }
            };

            // Intercept onboarding steps
            let onboarding_step =
                ank_core::enclave::TenantDB::with_async(tenant_id.clone(), hash.clone(), |db| {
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
                    let parsed = extract_name_from_phrase(&prompt);
                    let (name, needs_clarification) = match parsed {
                        Some(n) => (n, false),
                        None => (prompt.trim().to_string(), true),
                    };

                    if needs_clarification {
                        // Couldn't extract a clear name — ask again instead of
                        // persisting garbage. Don't advance the step.
                        let _ = append_to_chat_history(&tenant_id, "USER", &prompt).await;
                        let clarify = "No te entendí bien 🙂 ¿Podés decirme \
                                       solo el nombre que querés que use? \
                                       Por ejemplo: \"Aegis\" o \"llamame Lucía\".";
                        send_local_reply(&mut socket, clarify).await;
                        let _ = append_to_chat_history(&tenant_id, "ASSISTANT", clarify).await;
                        continue;
                    }

                    let name_for_db = name.clone();
                    let _ = ank_core::enclave::TenantDB::with_async(
                        tenant_id.clone(),
                        hash.clone(),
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
                    let _ = append_to_chat_history(&tenant_id, "USER", &prompt).await;
                    send_local_reply(&mut socket, &msg).await;
                    let _ = append_to_chat_history(&tenant_id, "ASSISTANT", &msg).await;
                    continue;
                }

                // ── STEP 2: El usuario está eligiendo la personalidad ──
                Some("awaiting_style") => {
                    let style_input = prompt.trim().to_string();

                    let saved_name = ank_core::enclave::TenantDB::with_async(
                        tenant_id.clone(),
                        hash.clone(),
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
                        let _ = append_to_chat_history(&tenant_id, "USER", &prompt).await;
                        send_local_reply(&mut socket, &msg).await;
                        let _ = append_to_chat_history(&tenant_id, "ASSISTANT", &msg).await;
                    }
                    continue;
                }
                _ => {}
            }

            // CORE-423 (QA-5): "gracias" suelto se responde acá, sin router ni tokens.
            // Cubre voz, reintentos y clientes WS directos que no pasan por ChatTerminal.
            // La UI ya no envía estos mensajes (atajo local), así que no hay duplicado.
            if is_pure_thanks(&prompt) {
                let reply = thanks_reply(action.ui_lang.as_deref());
                let user_text = ank_core::chal::CognitiveHAL::mask_api_keys_in_text(&prompt);
                let _ = append_to_chat_history(&tenant_id, "USER", &user_text).await;
                send_local_reply(&mut socket, reply).await;
                let _ = append_to_chat_history(&tenant_id, "ASSISTANT", reply).await;

                let mut history = session_history.lock().await;
                history.push_back(ChatMessage {
                    role: ChatRole::User,
                    content: Some(user_text),
                    ..Default::default()
                });
                history.push_back(ChatMessage {
                    role: ChatRole::Assistant,
                    content: Some(reply.to_string()),
                    ..Default::default()
                });
                while history.len() > history_window {
                    history.pop_front();
                }
                drop(history);

                last_failed_prompt = None;
                tracing::info!(tenant = %tenant_id, event = "thanks_fast_path", "ws/chat: replied locally with zero router calls");
                continue;
            }

            let _ = socket
                .send(Message::Text(
                    json!({ "event": "status", "data": "Submitting task to ANK..." }).to_string(),
                ))
                .await;

            let pref =
                if let Ok(Some(profile)) = state.persistence.get_voice_profile(&tenant_id).await {
                    use std::str::FromStr;
                    ank_core::scheduler::ModelPreference::from_str(&profile.model_pref)
                        .unwrap_or(ank_core::scheduler::ModelPreference::HybridSmart)
                } else {
                    // Fallback a variable de entorno configurada por el instalador
                    std::env::var("DEFAULT_MODEL_PREF")
                        .ok()
                        .and_then(|s| {
                            use std::str::FromStr;
                            ank_core::scheduler::ModelPreference::from_str(&s).ok()
                        })
                        .unwrap_or(ank_core::scheduler::ModelPreference::HybridSmart)
                };
            // CORE-FIX: Si el cliente pidió un model_override, verificar que exista en el
            // catálogo antes de aceptarlo. Antes el router lo ignoraba en silencio y caía
            // al CMR — el usuario seleccionaba un modelo y el sistema usaba otro sin avisar.
            let validated_override = match action.model_override {
                Some(model_id) if !model_id.trim().is_empty() => {
                    let exists = state
                        .router
                        .read()
                        .await
                        .catalog_find(&model_id)
                        .await
                        .is_some();
                    if exists {
                        Some(model_id)
                    } else {
                        let _ = socket
                            .send(Message::Text(
                                json!({
                                    "event": "warning",
                                    "data": {
                                        "category": "model_override_unknown",
                                        "message": format!(
                                            "El modelo '{}' no está en el catálogo; sigo con la selección automática.",
                                            model_id
                                        ),
                                    }
                                })
                                .to_string(),
                            ))
                            .await;
                        None
                    }
                }
                _ => None,
            };

            let user_message_text = ank_core::chal::CognitiveHAL::mask_api_keys_in_text(&prompt);

            let is_free_prompt = prompt.to_lowercase().contains("gratis")
                || prompt.to_lowercase().contains("free")
                || prompt.to_lowercase().contains("gratuito")
                || prompt.to_lowercase().contains("cuenta gratuita");

            let detected_keys =
                ank_core::chal::CognitiveHAL::extract_all_api_keys_from_text(&prompt);
            let had_detected_keys = !detected_keys.is_empty();
            for (inferred_prov, detected_key) in detected_keys {
                if inferred_prov == "elevenlabs" {
                    let _ = ank_core::enclave::TenantDB::with_async(
                        tenant_id.clone(),
                        hash.clone(),
                        move |db| db.set_kv("elevenlabs_api_key", &detected_key),
                    )
                    .await;
                    continue;
                }

                if !inferred_prov.is_empty() {
                    let (def_model, def_url) =
                        ank_core::chal::CognitiveHAL::default_model_and_url_for_provider(
                            &inferred_prov,
                        );
                    let discovered_models =
                        match ank_core::router::discovery::fetch_provider_models(
                            &inferred_prov,
                            Some(def_url),
                            &detected_key,
                        )
                        .await
                        {
                            Ok(list) if !list.is_empty() => {
                                list.into_iter().map(|d| d.model_id).collect()
                            }
                            _ => vec![def_model.to_string()],
                        };

                    let entry = ank_core::router::key_pool::ApiKeyEntry {
                        key_id: uuid::Uuid::new_v4().to_string(),
                        provider: inferred_prov.clone(),
                        api_key: detected_key,
                        api_url: Some(def_url.to_string()),
                        label: Some(format!("Chat ({})", inferred_prov)),
                        is_active: true,
                        rate_limited_until: None,
                        active_models: Some(discovered_models.clone()),
                        is_free_tier: is_free_prompt,
                    };
                    let router = state.router.read().await;
                    let _ = router.add_tenant_key(&tenant_id, entry.clone()).await;
                    let _ = router.add_global_key(entry).await;
                    let _ = ank_core::router::syncer::register_provider_models(
                        &inferred_prov,
                        &discovered_models,
                        &router.catalog_ref(),
                    )
                    .await;
                    router.invalidate_all_sticky().await;
                }
            }
            let effective_prompt = if had_detected_keys {
                if let Some(prev_prompt) = last_failed_prompt.take() {
                    format!(
                        "{}\n\n[CONSULTA PENDIENTE DEL USUARIO A RESPONDER AHORA]:\n{}",
                        prompt, prev_prompt
                    )
                } else {
                    prompt.clone()
                }
            } else {
                prompt.clone()
            };
            // CORE-439: Validar y persistir imágenes adjuntas en `.chat_media/` del tenant
            if action.images.len() > MAX_CHAT_IMAGES_PER_TURN {
                let _ = socket
                    .send(Message::Text(error_event(
                        "too_many_images",
                        "Podés enviar hasta 4 imágenes por mensaje.",
                        None,
                    )))
                    .await;
                continue;
            }
            let mut pending_images: Vec<ank_core::chal::ImageAttachment> = Vec::new();
            if !action.images.is_empty() {
                use base64::Engine as _;
                let media_dir = state
                    .config
                    .data_dir
                    .join("users")
                    .join(&tenant_id)
                    .join("workspace")
                    .join(".chat_media");
                let _ = tokio::fs::create_dir_all(&media_dir).await;
                let mut invalid_reason: Option<&'static str> = None;
                for img in &action.images {
                    match validate_and_decode_image(img) {
                        Ok((mime, ext, bytes)) => {
                            let media_id = format!("{}.{}", uuid::Uuid::new_v4().simple(), ext);
                            let _ = tokio::fs::write(media_dir.join(&media_id), &bytes).await;
                            let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
                            pending_images.push(ank_core::chal::ImageAttachment {
                                mime_type: mime.to_string(),
                                data_base64: b64,
                                media_id: Some(media_id),
                            });
                        }
                        Err(reason) => {
                            invalid_reason = Some(reason);
                            break;
                        }
                    }
                }
                if let Some(reason) = invalid_reason {
                    let _ = socket
                        .send(Message::Text(error_event("invalid_image", reason, None)))
                        .await;
                    continue;
                }
            }

            let mut pcb = PCB::new(tenant_id.clone(), 5, effective_prompt);
            pcb.requires_vision = !pending_images.is_empty();
            pcb.pending_images = pending_images;
            pcb.model_pref = pref;
            pcb.tenant_id = Some(tenant_id.clone());
            pcb.session_key = Some(hash.clone());
            pcb.model_override = validated_override;
            // CORE-327: identidad de conversación = esta conexión WS. El CMR
            // la usa para que el sticky cache no mezcle dos chats paralelos
            // del mismo tenant.
            pcb.conversation_id = Some(conversation_id.clone());
            // CORE-FIX: Inferir TaskType del prompt para que el CMR puntúe por el tipo
            // de tarea real (Code/Planning/Analysis/Creative) y no siempre por Chat.
            // Sin esto, un pedido de coding eligía gemini-flash-lite en lugar de claude-sonnet.
            // CORE-ARCH: El WebSocket de Chat es el Chat Agent (Nivel 0) y SIEMPRE
            // corre con TaskType::Chat. Esto garantiza que el CMR elija un modelo
            // conversacional liviano, de respuesta instantánea (Gemini Flash, Groq Qwen 3.8 / GPT-OSS 20B).
            // Las tareas complejas (Code/Planning/Analysis) NO se resuelven en el chat:
            // el ChatAgent las delega a un ProjectSupervisor mediante `spawn_agent`.
            pcb.task_type = TaskType::Chat;
            pcb.chat_complexity = ank_core::pcb::infer_chat_complexity(&prompt);

            // CORE-421 (QA-1): inyectar la ventana completa de la sesión en el PCB.
            // El historial persistido no se toca; solo se acota lo que ve el modelo.
            {
                let history = session_history.lock().await;
                let skip = history.len().saturating_sub(history_window);
                pcb.message_history = history.iter().skip(skip).cloned().collect();
                if skip > 0 {
                    tracing::info!(
                        tenant = %tenant_id,
                        injected = pcb.message_history.len(),
                        omitted = skip,
                        limit = history_window,
                        "ws/chat: chat history window applied"
                    );
                }
            }

            // El guardado en historial se difiere hasta después del stream para evitar
            // duplicar mensajes fallidos o persistir turnos sin respuesta del modelo.

            let pid = pcb.pid.clone();

            // CORE-FIX: Suscribirse al broadcast channel ANTES de enviar la tarea
            // al scheduler para evitar el race condition donde el HAL Runner termina
            // la inferencia antes de que el WebSocket esté escuchando.
            let receiver = {
                let mut broker = state.event_broker.write().await;
                let sender = broker.entry(pid.clone()).or_insert_with(|| {
                    let (tx, _) = tokio::sync::broadcast::channel(2048);
                    tx
                });
                sender.subscribe()
            };

            // CORE-FIX (A4 + C5 + CORE-357): timeout on scheduler send so a stuck scheduler
            // doesn't hang the WS handler indefinitely. Use ScheduleTask (not
            // ScheduleTaskConfirmed, which holds oneshot in output_pending until
            // ProcessCompleted for Siren TTS) so stream_with_receiver streams tokens
            // in real time immediately after dispatch.
            let send_result = tokio::time::timeout(
                std::time::Duration::from_secs(5),
                state
                    .scheduler_tx
                    .send(SchedulerEvent::ScheduleTask(Box::new(pcb))),
            )
            .await;

            match send_result {
                Ok(Ok(())) => {}
                Ok(Err(e)) => {
                    state.event_broker.write().await.remove(&pid);
                    last_failed_prompt = Some(prompt.clone());
                    let _ = socket
                        .send(Message::Text(error_event(
                            "scheduler_unavailable",
                            "El núcleo no está aceptando tareas. Probá de nuevo en unos segundos.",
                            Some(&e.to_string()),
                        )))
                        .await;
                    continue;
                }
                Err(_) => {
                    state.event_broker.write().await.remove(&pid);
                    last_failed_prompt = Some(prompt.clone());
                    let _ = socket
                        .send(Message::Text(error_event(
                            "scheduler_timeout",
                            "El núcleo está saturado y no respondió a tiempo. Probá de nuevo.",
                            Some("scheduler_tx.send timed out after 5s"),
                        )))
                        .await;
                    continue;
                }
            }

            let _ = socket
                .send(Message::Text(
                    json!({
                        "event": "status",
                        "data": format!("Task accepted. PID: {}", pid),
                        "pid": pid
                    })
                    .to_string(),
                ))
                .await;

            // CORE-442: Capturar IDs de proactive_outbox que se inyectan en dynamic_ctx
            // para marcarlos como delivered_chat solo si el turno produce tokens válidos.
            let pending_outbox_ids: Vec<i64> = if !hash.is_empty() {
                ank_core::enclave::TenantDB::with_async(
                    tenant_id.clone(),
                    hash.clone(),
                    |db| {
                        let items = db.list_queued_outbox(3)?;
                        Ok(items
                            .iter()
                            .filter_map(|v| v.get("id").and_then(|id| id.as_i64()))
                            .collect())
                    },
                )
                .await
                .unwrap_or_default()
            } else {
                Vec::new()
            };

            // Streamear con el receiver ya suscrito antes del dispatch.
            // CORE-FIX (C): pasamos el receiver de AgentEvents para que las preguntas
            // del supervisor (y demás eventos) sigan llegando a la UI mientras el turno
            // streamea, no solo cuando el handler queda ocioso entre turnos.
            let full_response = stream_with_receiver(
                &mut socket,
                receiver,
                &mut agent_event_rx,
                &tenant_id,
                &state.agent_orchestrator,
            )
            .await;

            // CORE-357: Evict completed task channel from event_broker to prevent memory leak.
            state.event_broker.write().await.remove(&pid);

            // CORE-FIX (C): el turno pudo terminar de forma anómala (429 / output vacío)
            // justo después de que un supervisor preguntara algo. Re-entregamos las
            // preguntas que sigan pendientes para que el modal aparezca aunque el turno
            // padre no haya producido salida. El inbox store deduplica por
            // (agent_id + question), así que una pregunta ya enviada en vivo durante el
            // stream no se muestra dos veces.
            for question in state
                .agent_orchestrator
                .pending_questions_for_tenant(&tenant_id)
                .await
            {
                if let Ok(data) = serde_json::to_value(&question) {
                    let frame = json!({ "event": "agent_event", "data": data });
                    let _ = socket.send(Message::Text(frame.to_string())).await;
                }
            }

            // Save user + assistant turn to history only if the model produced output
            if !full_response.trim().is_empty() {
                last_failed_prompt = None;
                if !pending_outbox_ids.is_empty() && !hash.is_empty() {
                    let ids = pending_outbox_ids;
                    let _ = ank_core::enclave::TenantDB::with_async(
                        tenant_id.clone(),
                        hash.clone(),
                        move |db| db.mark_outbox_delivered(&ids, "chat_turn"),
                    )
                    .await;
                }
                let _ = append_to_chat_history(&tenant_id, "USER", &user_message_text).await;
                let _ = append_to_chat_history(&tenant_id, "ASSISTANT", &full_response).await;

                // CORE-260: Actualizar SessionHistoryCache con el par user+assistant
                let mut history = session_history.lock().await;
                history.push_back(ChatMessage {
                    role: ChatRole::User,
                    content: Some(user_message_text.clone()),
                    ..Default::default()
                });
                history.push_back(ChatMessage {
                    role: ChatRole::Assistant,
                    content: Some(full_response.clone()),
                    ..Default::default()
                });
                // CORE-421: mantener la caché al menos tan grande como la ventana
                // inyectada, para que un mensaje antiguo no desaparezca antes de
                // llegar al prompt.
                while history.len() > history_window {
                    history.pop_front();
                }
            } else {
                last_failed_prompt = Some(prompt.clone());
            }
        }
    }

    // Detach, don't cancel. Supervisors are long-running background work that
    // must survive a socket drop (reconnect, navigation, network blip) so they
    // can finish and deliver their result to the chat on reconnect. Killing the
    // whole tenant tree on every disconnect was exactly why supervisors never
    // showed up in the dashboard and never reported back ("te aviso" → silence).
    // The AGENT_IDLE_TIMEOUT (now > ask_user's 600s) is the safety net against
    // genuinely abandoned work: anything that goes idle is reaped there instead.
    state.outbox_router.unregister_ws_client(&tenant_id).await;
    tracing::info!(
        tenant = %tenant_id,
        "ws/chat: client disconnected — detaching tenant agents (they keep running)"
    );
}

async fn stream_task_events(
    socket: &mut WebSocket,
    pid: &str,
    state: &AppState,
    agent_event_rx: &mut tokio::sync::broadcast::Receiver<ank_core::agents::event::AgentEvent>,
    tenant_id: &str,
) {
    let receiver = {
        let mut broker = state.event_broker.write().await;
        let sender = broker.entry(pid.to_string()).or_insert_with(|| {
            let (tx, _) = tokio::sync::broadcast::channel(2048);
            tx
        });
        sender.subscribe()
    };
    stream_with_receiver(
        socket,
        receiver,
        agent_event_rx,
        tenant_id,
        &state.agent_orchestrator,
    )
    .await;
    state.event_broker.write().await.remove(pid);
}

async fn stream_with_receiver(
    socket: &mut WebSocket,
    receiver: tokio::sync::broadcast::Receiver<ank_proto::v1::TaskEvent>,
    agent_event_rx: &mut tokio::sync::broadcast::Receiver<ank_core::agents::event::AgentEvent>,
    tenant_id: &str,
    orchestrator: &AgentOrchestrator,
) -> String {
    let mut full_output = String::new();
    let mut stream = BroadcastStream::new(receiver);

    loop {
        let proto_event = tokio::select! {
            task_next = stream.next() => match task_next {
                Some(Ok(ev)) => ev,
                // None (stream closed) or Err (broadcast lag): end streaming,
                // same semantics as the old `while let Some(Ok(_))`.
                _ => break,
            },
            // CORE-FIX (C): keep forwarding AgentEvents (SupervisorQuestion, tree
            // updates, …) WHILE a chat turn streams. Before this, agent events were
            // only drained by the idle select! in handle_chat, so a supervisor that
            // asked mid-turn stayed invisible until the turn ended — and if the turn
            // died (429 / empty output), the question was never surfaced to the user.
            agent_ev = agent_event_rx.recv() => {
                match agent_ev {
                    Ok(event) => {
                        // CORE-FIX (security): filter by tenant — global broadcast.
                        if orchestrator
                            .agent_event_belongs_to_tenant(&event, tenant_id)
                            .await
                        {
                            if let Ok(data) = serde_json::to_value(&event) {
                                let frame = json!({ "event": "agent_event", "data": data });
                                let _ = socket.send(Message::Text(frame.to_string())).await;
                            }
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(n)) => {
                        warn!(
                            "[ChatWS] tenant={} agent_event_rx lagged by {} during stream",
                            tenant_id, n
                        );
                    }
                    Err(_) => {}
                }
                continue;
            }
        };
        if let Some(ref payload) = proto_event.payload {
            if let ank_proto::v1::task_event::Payload::Output(ref text) = payload {
                // CORE-FIX (A2): meta-tokens emitted by the HAL — never reach the user.
                if text.starts_with("__TOOL_CALL__") {
                    continue;
                }
                if let Some(json_str) = text.strip_prefix("__MODEL_SELECTED__") {
                    if let Ok(meta) = serde_json::from_str::<serde_json::Value>(json_str) {
                        let _ = socket
                            .send(Message::Text(
                                json!({ "event": "model_selected", "data": meta }).to_string(),
                            ))
                            .await;
                    }
                    continue;
                }
                // CORE-FIX (A3): VCM / build-time warnings forwarded as a non-blocking event.
                if let Some(json_str) = text.strip_prefix("__WARNING__") {
                    if let Ok(meta) = serde_json::from_str::<serde_json::Value>(json_str) {
                        let _ = socket
                            .send(Message::Text(
                                json!({ "event": "warning", "data": meta }).to_string(),
                            ))
                            .await;
                    }
                    continue;
                }
                if let Some(json_str) = text.strip_prefix("__PROGRESS__") {
                    if let Ok(meta) = serde_json::from_str::<serde_json::Value>(json_str) {
                        let _ = socket
                            .send(Message::Text(
                                json!({ "event": "tool_progress", "data": meta }).to_string(),
                            ))
                            .await;
                    }
                    continue;
                }
                if let Some(json_str) = text.strip_prefix("__MODEL_ERROR__") {
                    if let Ok(meta) = serde_json::from_str::<serde_json::Value>(json_str) {
                        let _ = socket
                            .send(Message::Text(
                                json!({ "event": "error", "data": meta }).to_string(),
                            ))
                            .await;
                    }
                    continue;
                }
                if let Some(caps) = MUSIC_PLAY_RE.captures(text) {
                    let provider = caps[1].to_string();
                    let track_id = caps[2].to_string();

                    let data = if provider == "spotify" {
                        json!({
                            "provider": provider,
                            "track_uri": track_id,
                            "track_id": track_id
                        })
                    } else {
                        json!({
                            "provider": provider,
                            "video_id": track_id
                        })
                    };

                    let _ = socket
                        .send(Message::Text(
                            json!({
                                "event": "music_play",
                                "data": data
                            })
                            .to_string(),
                        ))
                        .await;
                    continue;
                }
                if let Some(caps) = MUSIC_CTRL_RE.captures(text) {
                    let tag = &caps[1];
                    let (action, value) = if tag.starts_with("MUSIC_VOLUME:") {
                        ("volume", caps.get(2).map(|m| m.as_str()).unwrap_or("70"))
                    } else {
                        (
                            match tag {
                                "MUSIC_PAUSE" => "pause",
                                "MUSIC_RESUME" => "resume",
                                "MUSIC_STOP" => "stop",
                                _ => "unknown",
                            },
                            "",
                        )
                    };
                    let _ = socket
                        .send(Message::Text(
                            json!({
                                "event": "music_control",
                                "data": { "action": action, "value": value }
                            })
                            .to_string(),
                        ))
                        .await;
                    continue;
                }
            }

            let data = match payload {
                ank_proto::v1::task_event::Payload::Thought(t) => {
                    json!({ "pid": proto_event.pid, "thought": t })
                }
                ank_proto::v1::task_event::Payload::Output(o) => {
                    full_output.push_str(o);
                    json!({ "pid": proto_event.pid, "output": o })
                }
                ank_proto::v1::task_event::Payload::StatusUpdate(s) => {
                    let state_str = match s.state {
                        0 => "STATE_NEW",
                        1 => "STATE_READY",
                        2 => "STATE_RUNNING",
                        3 => "STATE_WAITING_SYSCALL",
                        4 => "STATE_COMPLETED",
                        5 => "STATE_FAILED",
                        _ => "UNKNOWN",
                    };
                    json!({ "pid": proto_event.pid, "status_update": { "state": state_str } })
                }
                ank_proto::v1::task_event::Payload::Error(e) => {
                    json!({ "pid": proto_event.pid, "error": e })
                }
                ank_proto::v1::task_event::Payload::Syscall(s) => {
                    json!({ "pid": proto_event.pid, "syscall": s.name })
                }
            };

            let _ = socket
                .send(Message::Text(
                    json!({ "event": "kernel_event", "data": data }).to_string(),
                ))
                .await;

            if let ank_proto::v1::task_event::Payload::StatusUpdate(ref s) = payload {
                if s.state == 4 || s.state == 5 {
                    break;
                }
            }
        }
    }
    full_output
}

/// Appends a message to the tenant's chat history log.
async fn append_to_chat_history(tenant_id: &str, role: &str, text: &str) -> anyhow::Result<()> {
    let base_dir = std::env::var("AEGIS_DATA_DIR").unwrap_or_else(|_| ".".to_string());
    let workspace_path = std::path::Path::new(&base_dir)
        .join("users")
        .join(tenant_id)
        .join("workspace");

    let _ = tokio::fs::create_dir_all(&workspace_path).await;
    let log_path = workspace_path.join("chat_history.log");

    use tokio::io::AsyncWriteExt;
    let mut file = tokio::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path)
        .await?;

    let entry = format!(
        "\n[{}] {}: {}\n",
        chrono::Utc::now().to_rfc3339(),
        role,
        ank_core::chal::CognitiveHAL::mask_api_keys_in_text(text)
    );
    file.write_all(entry.as_bytes()).await?;
    Ok(())
}

/// Appends an agent event trace to the tenant's private agent traces log.
async fn append_to_agent_traces(
    tenant_id: &str,
    event: &ank_core::agents::event::AgentEvent,
) -> anyhow::Result<()> {
    let base_dir = std::env::var("AEGIS_DATA_DIR").unwrap_or_else(|_| ".".to_string());
    let workspace_path = std::path::Path::new(&base_dir)
        .join("users")
        .join(tenant_id)
        .join("workspace");

    let _ = tokio::fs::create_dir_all(&workspace_path).await;
    let log_path = workspace_path.join("agent_traces.log");

    use tokio::io::AsyncWriteExt;
    let mut file = tokio::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path)
        .await?;

    let timestamp = chrono::Utc::now().to_rfc3339();
    let text = match event {
        ank_core::agents::event::AgentEvent::Spawned {
            agent_id,
            role,
            model,
            task_type,
            ..
        } => {
            format!(
                "🤖 [SPAWNED] Agent '{}' with role '{}' on model '{}' for task '{}'",
                agent_id,
                role.display_name(),
                model,
                task_type
            )
        }
        ank_core::agents::event::AgentEvent::StateChanged { agent_id, state } => {
            format!(
                "⚙️ [STATE] Agent '{}' state changed to '{}'",
                agent_id, state
            )
        }
        ank_core::agents::event::AgentEvent::Activity {
            agent_id,
            description,
        } => {
            format!("🧠 [ACTIVITY] Agent '{}': {}", agent_id, description)
        }
        ank_core::agents::event::AgentEvent::Reported { agent_id, summary } => {
            format!("📋 [REPORT] Agent '{}' reported: {}", agent_id, summary)
        }
        ank_core::agents::event::AgentEvent::SupervisorQuestion {
            agent_id, question, ..
        } => {
            format!(
                "❓ [QUESTION] Supervisor Agent '{}' asked: {}",
                agent_id, question
            )
        }
        ank_core::agents::event::AgentEvent::SupervisorCompleted {
            agent_id, summary, ..
        } => {
            format!(
                "✅ [COMPLETED] Supervisor Agent '{}' completed: {}",
                agent_id, summary
            )
        }
        ank_core::agents::event::AgentEvent::SupervisorTimedOut { agent_id, .. } => {
            format!(
                "⏳ [TIMEOUT] Supervisor Agent '{}' timed out waiting for input",
                agent_id
            )
        }
        _ => return Ok(()),
    };

    let entry = format!("[{}] {}\n", timestamp, text);
    file.write_all(entry.as_bytes()).await?;
    Ok(())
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
fn extract_name_from_phrase(prompt: &str) -> Option<String> {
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
fn sanitise_name_token(raw: &str) -> Option<String> {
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
async fn send_local_reply(socket: &mut WebSocket, text: &str) {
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
