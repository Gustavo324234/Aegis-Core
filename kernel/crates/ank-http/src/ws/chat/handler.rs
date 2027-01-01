use super::{history_traces, onboarding, streaming};
use crate::state::AppState;
use ank_core::{
    chal::{ChatMessage, ChatRole},
    pcb::{TaskType, PCB},
    scheduler::SchedulerEvent,
};
use axum::extract::ws::{Message, WebSocket};
use serde::Deserialize;
use serde_json::json;
use tokio::sync::broadcast;
use tracing::warn;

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
    #[serde(default)]
    client_msg_id: Option<String>,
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

pub(super) async fn handle_chat(
    mut socket: WebSocket,
    tenant_id: String,
    session_key_hash: String,
    is_master: bool,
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

    onboarding::maybe_start_onboarding(&mut socket, &tenant_id, &hash).await;

    // CORE-260 + CORE-421: Cache de historial de la sesión WebSocket.
    // Al conectar/reconectar precarga los últimos turnos reales desde chat_history.log
    // (omitiendo recordatorios automáticos) para no perder el hilo si hubo F5 o sleep.
    let history_window = *super::CHAT_HISTORY_LIMIT;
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
    let mut queued_redirect: Option<String> = None;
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

        let action: ChatAction = if let Some(redirect_prompt) = queued_redirect.take() {
            ChatAction {
                action: "submit".to_string(),
                prompt: Some(redirect_prompt),
                pid: None,
                model_override: None,
                ui_lang: None,
                images: Vec::new(),
                client_msg_id: None,
            }
        } else {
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
                                let _ = history_traces::append_to_agent_traces(&tenant_id, &event).await;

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

            match serde_json::from_str::<ChatAction>(&msg_text) {
                Ok(a) => a,
                Err(e) => {
                    let _ = socket
                        .send(Message::Text(super::error_event(
                            "invalid_payload",
                            "El mensaje no tiene el formato esperado. Reintentá.",
                            Some(&e.to_string()),
                        )))
                        .await;
                    continue;
                }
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
                streaming::stream_task_events(
                    &mut socket,
                    &pid,
                    &state,
                    &mut agent_event_rx,
                    &tenant_id,
                )
                .await;
            } else {
                let _ = socket
                    .send(Message::Text(super::error_event(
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
                        .send(Message::Text(super::error_event(
                            "empty_prompt",
                            "Mandaste un mensaje vacío.",
                            None,
                        )))
                        .await;
                    continue;
                }
            };

            if let Some(cid) = action
                .client_msg_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                let cid_owned = cid.to_string();
                let claimed = ank_core::enclave::TenantDB::with_async(
                    tenant_id.clone(),
                    hash.clone(),
                    move |db| db.claim_chat_idempotency_key(&cid_owned, 500),
                )
                .await
                .unwrap_or(true);
                if !claimed {
                    let _ = socket
                        .send(Message::Text(
                            json!({
                                "event": "kernel_event",
                                "data": {
                                    "deduplicated": true,
                                    "client_msg_id": cid,
                                    "status_update": { "state": "STATE_COMPLETED" }
                                }
                            })
                            .to_string(),
                        ))
                        .await;
                    continue;
                }
            }

            if onboarding::try_handle_onboarding_turn(&mut socket, &tenant_id, &hash, &prompt).await
            {
                continue;
            }

            // CORE-423 (QA-5): "gracias" suelto se responde acá, sin router ni tokens.
            // Cubre voz, reintentos y clientes WS directos que no pasan por ChatTerminal.
            // La UI ya no envía estos mensajes (atajo local), así que no hay duplicado.
            if super::is_pure_thanks(&prompt) {
                let reply = super::thanks_reply(action.ui_lang.as_deref());
                let user_text = ank_core::chal::CognitiveHAL::mask_api_keys_in_text(&prompt);
                let _ =
                    history_traces::append_to_chat_history(&tenant_id, "USER", &user_text).await;
                onboarding::send_local_reply(&mut socket, reply).await;
                let _ =
                    history_traces::append_to_chat_history(&tenant_id, "ASSISTANT", reply).await;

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
                    let _ = router.add_tenant_key(&tenant_id, entry).await;
                    let _ = ank_core::router::syncer::register_provider_models(
                        &inferred_prov,
                        &discovered_models,
                        &router.catalog_ref(),
                    )
                    .await;
                }
            }
            let effective_prompt = if had_detected_keys {
                if let Some(prev_prompt) = last_failed_prompt.take() {
                    format!(
                        "{}\n\n[CONSULTA PENDIENTE DEL USUARIO A RESPONDER AHORA]:\n{}",
                        user_message_text, prev_prompt
                    )
                } else {
                    user_message_text.clone()
                }
            } else {
                prompt.clone()
            };
            // CORE-439: Validar y persistir imágenes adjuntas en `.chat_media/` del tenant
            if action.images.len() > MAX_CHAT_IMAGES_PER_TURN {
                let _ = socket
                    .send(Message::Text(super::error_event(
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
                        .send(Message::Text(super::error_event(
                            "invalid_image",
                            reason,
                            None,
                        )))
                        .await;
                    continue;
                }
            }

            let mut pcb = PCB::new(tenant_id.clone(), 5, effective_prompt);
            pcb.is_master = is_master;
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
                        .send(Message::Text(super::error_event(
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
                        .send(Message::Text(super::error_event(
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
                ank_core::enclave::TenantDB::with_async(tenant_id.clone(), hash.clone(), |db| {
                    let items = db.list_queued_outbox(3)?;
                    Ok(items
                        .iter()
                        .filter_map(|v| v.get("id").and_then(|id| id.as_i64()))
                        .collect())
                })
                .await
                .unwrap_or_default()
            } else {
                Vec::new()
            };

            // Streamear con el receiver ya suscrito antes del dispatch.
            // CORE-FIX (C): pasamos el receiver de AgentEvents para que las preguntas
            // del supervisor (y demás eventos) sigan llegando a la UI mientras el turno
            // streamea, no solo cuando el handler queda ocioso entre turnos.
            let outcome = streaming::stream_with_receiver(
                &mut socket,
                &pid,
                &state.scheduler_tx,
                receiver,
                &mut agent_event_rx,
                &tenant_id,
                &state.agent_orchestrator,
            )
            .await;
            let full_response = outcome.full_output;
            if outcome.redirect_prompt.is_some() {
                queued_redirect = outcome.redirect_prompt;
            }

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
                let _ =
                    history_traces::append_to_chat_history(&tenant_id, "USER", &user_message_text)
                        .await;
                let _ =
                    history_traces::append_to_chat_history(&tenant_id, "ASSISTANT", &full_response)
                        .await;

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
            } else if !outcome.cancelled {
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
