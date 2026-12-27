use super::drivers::CloudProxyDriver;
use super::failover::{consume_recovery_stream, format_model_error_meta_token};
use super::sanitizer::{emit_stream_text_chunk, StreamTextSanitizer};
use super::{
    CognitiveHAL, DriverToolCallPayload, ExecutionError, FunctionCallRecord, InferenceDriver,
    SystemError, ToolCallRecord, LEGACY_SPAWN_RE,
};
use crate::pcb::PCB;
use crate::router::RoutingDecision;
use std::collections::HashSet;
use std::sync::Arc;
use tokio_stream::{Stream, StreamExt};
use tracing::warn;

pub(super) fn send_model_event(
    tx: &tokio::sync::mpsc::UnboundedSender<Result<String, ExecutionError>>,
    model_id: &str,
    provider_str: &str,
) {
    let payload = serde_json::json!({
        "model_id": model_id,
        "provider": provider_str,
    });
    let _ = tx.send(Ok(format!("__MODEL_SELECTED__{}", payload)));
}

pub(super) enum StreamAttemptOutcome {
    Continue,
    BreakAutocorrectLoop,
}

pub(super) struct StreamAttemptState<'a> {
    pub active_model_id: &'a mut String,
    pub active_provider: &'a mut String,
    pub active_key_id: &'a mut Option<String>,
    pub tools: &'a mut Option<Vec<serde_json::Value>>,
    pub driver: &'a mut CloudProxyDriver,
    pub assistant_text: &'a mut String,
    pub tool_calls: &'a mut Vec<ToolCallRecord>,
    pub has_streamed_text: &'a mut bool,
    pub last_streamed_ends_newline: &'a mut bool,
    pub needs_paragraph_break: &'a mut bool,
    pub pending_fallback_warning: &'a mut Option<(String, String, &'static str, String)>,
    pub tried_models: &'a mut HashSet<String>,
    pub finished: &'a mut bool,
}

impl CognitiveHAL {
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn collect_and_recover_stream<S, F, B>(
        &self,
        raw_stream: S,
        pid: &str,
        pcb: &PCB,
        decision: &RoutingDecision,
        iteration: usize,
        autocorrect_retries: usize,
        is_video_req: bool,
        local_messages: &[super::ChatMessage],
        extra_tools: &[crate::pcb::ToolDefinition],
        requires_tools: bool,
        text_tx: &tokio::sync::mpsc::UnboundedSender<Result<String, ExecutionError>>,
        make_rate_limited_cb: &F,
        build_tools_for: &B,
        state: StreamAttemptState<'_>,
    ) -> Result<StreamAttemptOutcome, SystemError>
    where
        S: Stream<Item = Result<String, ExecutionError>>,
        F: Fn(Option<String>) -> Option<Arc<dyn Fn(chrono::DateTime<chrono::Utc>) + Send + Sync>>,
        B: Fn(&str, &[crate::pcb::ToolDefinition], bool) -> Option<Vec<serde_json::Value>>,
    {
        let StreamAttemptState {
            active_model_id,
            active_provider,
            active_key_id,
            tools,
            driver,
            assistant_text,
            tool_calls,
            has_streamed_text,
            last_streamed_ends_newline,
            needs_paragraph_break,
            pending_fallback_warning,
            tried_models,
            finished,
        } = state;
        tokio::pin!(raw_stream);

        *assistant_text = String::new();
        *tool_calls = Vec::new();
        let mut stream_sanitizer = StreamTextSanitizer::default();

        while let Some(token_result) = raw_stream.next().await {
            match token_result {
                Ok(token) if token.starts_with("__TOOL_CALL__") => {
                    if let Some((fb_model, fb_prov, cat, warn_msg)) =
                        pending_fallback_warning.take()
                    {
                        if cat == "model_fallback" {
                            send_model_event(text_tx, &fb_model, &fb_prov);
                        }
                        let wpayload = serde_json::json!({
                            "category": cat,
                            "provider": fb_prov,
                            "message": warn_msg,
                        });
                        let _ = text_tx.send(Ok(format!("__WARNING__{}", wpayload)));
                    }
                    if autocorrect_retries == 0 {
                        let _ = text_tx.send(Ok(token.clone()));
                    }
                    let json_str = token.strip_prefix("__TOOL_CALL__").unwrap_or_default();
                    if let Ok(tc) = serde_json::from_str::<DriverToolCallPayload>(json_str) {
                        tool_calls.push(ToolCallRecord {
                            id: tc.id,
                            type_: "function".to_string(),
                            function: FunctionCallRecord {
                                name: tc.name,
                                arguments: tc.arguments.to_string(),
                            },
                        });
                    }
                }
                Ok(text) => {
                    // CORE-282: Intercept legacy token for models without tool use
                    if let Some(caps) = LEGACY_SPAWN_RE.captures(&text) {
                        let args = serde_json::json!({
                            "name": &caps[2],
                            "scope": &caps[3]
                        });
                        tool_calls.push(ToolCallRecord {
                            id: uuid::Uuid::new_v4().to_string(),
                            type_: "function".to_string(),
                            function: FunctionCallRecord {
                                name: "spawn_agent".to_string(),
                                arguments: args.to_string(),
                            },
                        });
                        continue; // never emit legacy token to output
                    }
                    let clean_text = stream_sanitizer.push(&text);
                    if clean_text.is_empty() {
                        continue;
                    }
                    if let Some((fb_model, fb_prov, cat, warn_msg)) =
                        pending_fallback_warning.take()
                    {
                        if cat == "model_fallback" {
                            send_model_event(text_tx, &fb_model, &fb_prov);
                        }
                        let wpayload = serde_json::json!({
                            "category": cat,
                            "provider": fb_prov,
                            "message": warn_msg,
                        });
                        let _ = text_tx.send(Ok(format!("__WARNING__{}", wpayload)));
                    }
                    emit_stream_text_chunk(
                        text_tx,
                        clean_text,
                        autocorrect_retries == 0,
                        assistant_text,
                        has_streamed_text,
                        last_streamed_ends_newline,
                        needs_paragraph_break,
                    );
                }
                Err(e) => {
                    let sys_err = SystemError::HardwareFailure(format!("{}", e));
                    self.note_model_failure_for_key(
                        active_key_id.as_deref(),
                        active_model_id.as_str(),
                        active_provider.as_str(),
                        pcb.task_type,
                        Some(&sys_err),
                    )
                    .await;
                    if autocorrect_retries == 0
                        && assistant_text.is_empty()
                        && tool_calls.is_empty()
                        && !*has_streamed_text
                    {
                        warn!(
                            pid = %pid,
                            model = %active_model_id,
                            provider = %active_provider,
                            error = %e,
                            "CHAL: stream interrupted with 0 tokens emitted — triggering empty-stream failover"
                        );
                        break;
                    }
                    if iteration == 0
                        && autocorrect_retries == 0
                        && pcb.agent_id.is_none()
                        && is_video_req
                        && tool_calls.is_empty()
                    {
                        warn!(
                            pid = %pid,
                            model = %active_model_id,
                            provider = %active_provider,
                            error = %e,
                            "CHAL: stream interrupted mid-video-request before tool call — falling through to CHAL Guard video_produce_auto"
                        );
                        if *has_streamed_text && !*last_streamed_ends_newline {
                            *needs_paragraph_break = true;
                        }
                        break;
                    }
                    if autocorrect_retries == 0 {
                        let _ = text_tx.send(Err(e.clone()));
                    }
                    return Err(sys_err);
                }
            }
        }

        let sanitized_tail = stream_sanitizer.flush();
        if !sanitized_tail.is_empty() {
            emit_stream_text_chunk(
                text_tx,
                sanitized_tail,
                autocorrect_retries == 0,
                assistant_text,
                has_streamed_text,
                last_streamed_ends_newline,
                needs_paragraph_break,
            );
        }

        // CORE-FIX (A): recover when ANY turn (including post-tool ReAct
        // continuations on iteration > 0) returns 200 OK with zero tokens.
        let stream_was_empty =
            autocorrect_retries == 0 && assistant_text.is_empty() && tool_calls.is_empty();

        if stream_was_empty {
            // Discard any unconfirmed fallback notice since 0 tokens arrived.
            *pending_fallback_warning = None;
            self.note_empty_response(
                active_model_id.as_str(),
                active_provider.as_str(),
                pcb.task_type,
            )
            .await;
            warn!(
                pid = %pid,
                iteration = iteration,
                model = %active_model_id,
                "model returned 0 content tokens — trying key rotation then fallback chain"
            );

            let mut recovered = false;

            // 1. Try other keys of the SAME (provider, model).
            if let Some(r) = self.router_ref.read().await.clone() {
                let kp = r.read().await.key_pool_ref();
                let tenant_id = pcb.tenant_id.as_deref().unwrap_or("default");
                let mut tried: std::collections::HashSet<String> = std::collections::HashSet::new();
                if let Some(ref kid) = active_key_id {
                    tried.insert(kid.clone());
                }
                if let Some(kid) = driver.current_key_id() {
                    tried.insert(kid.to_string());
                }
                let max_alt_attempts = if decision.fallback_chain.is_empty() {
                    1u32
                } else {
                    0u32
                };
                for attempt in 0..max_alt_attempts {
                    let Some(alt) = kp
                        .get_available_key_excluding(
                            active_provider.as_str(),
                            active_model_id.as_str(),
                            tenant_id,
                            &tried,
                        )
                        .await
                    else {
                        break;
                    };
                    tried.insert(alt.key_id.clone());
                    let alt_url = alt
                        .api_url
                        .clone()
                        .unwrap_or_else(|| decision.api_url.clone());
                    let alt_driver = CloudProxyDriver::new_with_callback(
                        Arc::clone(&self.http_client),
                        alt_url,
                        alt.api_key.clone(),
                        active_model_id.clone(),
                        Some(alt.key_id.clone()),
                        make_rate_limited_cb(Some(alt.key_id.clone())),
                    );
                    match alt_driver
                        .generate_stream(local_messages.to_vec(), None, tools.clone())
                        .await
                    {
                        Ok(s) => {
                            let mut rec_sanitizer = StreamTextSanitizer::default();
                            let warn_msg = format!(
                                        "El modelo no respondió con la primera key; cambié a otra del mismo proveedor ({}).",
                                        active_provider
                                    );
                            let (alt_text, alt_tool_calls) = consume_recovery_stream(
                                s,
                                text_tx,
                                active_model_id.as_str(),
                                active_provider.as_str(),
                                "key_rotated",
                                warn_msg,
                                false,
                                &mut rec_sanitizer,
                                has_streamed_text,
                                last_streamed_ends_newline,
                                needs_paragraph_break,
                                pid,
                                "alternate key",
                            )
                            .await;
                            if !alt_text.is_empty() || !alt_tool_calls.is_empty() {
                                *driver = alt_driver;
                                *active_key_id = Some(alt.key_id.clone());
                                *assistant_text = alt_text;
                                *tool_calls = alt_tool_calls;
                                recovered = true;
                                break;
                            } else {
                                self.note_empty_response(
                                    active_model_id.as_str(),
                                    active_provider.as_str(),
                                    pcb.task_type,
                                )
                                .await;
                                warn!(
                                    pid = %pid,
                                    provider = %active_provider,
                                    key_id = %alt.key_id,
                                    attempt = attempt + 1,
                                    "alternate key also returned empty stream"
                                );
                            }
                        }
                        Err(e) => {
                            self.note_model_failure_for_key(
                                active_key_id.as_deref(),
                                active_model_id.as_str(),
                                active_provider.as_str(),
                                pcb.task_type,
                                Some(&e),
                            )
                            .await;
                            warn!(
                                pid = %pid,
                                provider = %active_provider,
                                key_id = %alt.key_id,
                                attempt = attempt + 1,
                                error = %e,
                                "alternate key failed with HTTP error"
                            );
                        }
                    }
                }
            }

            // 2. Try static fallback chain models.
            if !recovered {
                for fb in &decision.fallback_chain {
                    if !tried_models.insert(fb.model_id.clone()) {
                        continue;
                    }
                    if requires_tools && !fb.supports_tools {
                        warn!(
                            pid = %pid,
                            fallback = %fb.model_id,
                            provider = %fb.provider,
                            "CORE-498: skipping empty-reply fallback without tool-use capability for tool-dependent turn"
                        );
                        continue;
                    }
                    let fb_driver = CloudProxyDriver::new_with_callback(
                        Arc::clone(&self.http_client),
                        fb.api_url.clone(),
                        fb.api_key.clone(),
                        fb.model_id.clone(),
                        fb.key_id.clone(),
                        make_rate_limited_cb(fb.key_id.clone()),
                    );
                    let fb_tools = build_tools_for(&fb.provider, extra_tools, fb.supports_tools);
                    // CORE-422: QA-2 observability for the empty-reply hop.
                    self.note_fallback_selected(
                        pid,
                        &fb.model_id,
                        &fb.provider,
                        fb.supports_tools,
                        fb_tools.is_some(),
                    );
                    match fb_driver
                        .generate_stream(local_messages.to_vec(), None, fb_tools.clone())
                        .await
                    {
                        Ok(s) => {
                            let mut rec_sanitizer = StreamTextSanitizer::default();
                            let warn_msg = format!(
                                "El modelo ({}) no respondió; cambiamos a {}.",
                                active_model_id, fb.model_id
                            );
                            let (fb_text, fb_tool_calls) = consume_recovery_stream(
                                s,
                                text_tx,
                                &fb.model_id,
                                &fb.provider,
                                "model_fallback",
                                warn_msg,
                                true,
                                &mut rec_sanitizer,
                                has_streamed_text,
                                last_streamed_ends_newline,
                                needs_paragraph_break,
                                pid,
                                "fallback",
                            )
                            .await;
                            if !fb_text.is_empty() || !fb_tool_calls.is_empty() {
                                *active_model_id = fb.model_id.clone();
                                *active_provider = fb.provider.clone();
                                *active_key_id = fb.key_id.clone();
                                *tools = fb_tools;
                                *driver = fb_driver;
                                *assistant_text = fb_text;
                                *tool_calls = fb_tool_calls;
                                recovered = true;
                                break;
                            } else {
                                self.note_empty_response(&fb.model_id, &fb.provider, pcb.task_type)
                                    .await;
                                warn!(
                                    pid = %pid,
                                    fallback = %fb.model_id,
                                    "fallback also returned empty"
                                );
                            }
                        }
                        Err(e) => {
                            self.note_model_failure_for_key(
                                fb.key_id.as_deref(),
                                &fb.model_id,
                                &fb.provider,
                                pcb.task_type,
                                Some(&e),
                            )
                            .await;
                            warn!(
                                pid = %pid,
                                fallback = %fb.model_id,
                                error = %e,
                                "fallback model also failed (HTTP error)"
                            );
                        }
                    }
                }
            }

            // 3. Dynamic router failover across any remaining healthy providers/models.
            if !recovered {
                if let Some(r) = self.router_ref.read().await.clone() {
                    for _hop in 0..3u32 {
                        let dyn_dec = match r.read().await.decide_excluding(pcb, tried_models).await
                        {
                            Ok(d) => d,
                            Err(_) => break,
                        };
                        if !tried_models.insert(dyn_dec.model_id.clone()) {
                            break;
                        }
                        if requires_tools && !dyn_dec.supports_tools {
                            warn!(
                                pid = %pid,
                                fallback = %dyn_dec.model_id,
                                provider = %dyn_dec.provider,
                                "CORE-498: skipping dynamic empty-reply fallback without tool-use capability for tool-dependent turn"
                            );
                            continue;
                        }
                        let dyn_driver = CloudProxyDriver::new_with_callback(
                            Arc::clone(&self.http_client),
                            dyn_dec.api_url.clone(),
                            dyn_dec.api_key.clone(),
                            dyn_dec.model_id.clone(),
                            dyn_dec.key_id.clone(),
                            make_rate_limited_cb(dyn_dec.key_id.clone()),
                        );
                        let dyn_tools =
                            build_tools_for(&dyn_dec.provider, extra_tools, dyn_dec.supports_tools);
                        self.note_fallback_selected(
                            pid,
                            &dyn_dec.model_id,
                            &dyn_dec.provider,
                            dyn_dec.supports_tools,
                            dyn_tools.is_some(),
                        );
                        match dyn_driver
                            .generate_stream(local_messages.to_vec(), None, dyn_tools.clone())
                            .await
                        {
                            Ok(s) => {
                                let mut rec_sanitizer = StreamTextSanitizer::default();
                                let warn_msg = format!(
                                    "El modelo ({}) no respondió; cambiamos a {}.",
                                    active_model_id, dyn_dec.model_id
                                );
                                let (dyn_text, dyn_tool_calls) = consume_recovery_stream(
                                    s,
                                    text_tx,
                                    &dyn_dec.model_id,
                                    &dyn_dec.provider,
                                    "model_fallback",
                                    warn_msg,
                                    true,
                                    &mut rec_sanitizer,
                                    has_streamed_text,
                                    last_streamed_ends_newline,
                                    needs_paragraph_break,
                                    pid,
                                    "dynamic fallback",
                                )
                                .await;
                                if !dyn_text.is_empty() || !dyn_tool_calls.is_empty() {
                                    *active_model_id = dyn_dec.model_id.clone();
                                    *active_provider = dyn_dec.provider.clone();
                                    *active_key_id = dyn_dec.key_id.clone();
                                    *tools = dyn_tools;
                                    *driver = dyn_driver;
                                    *assistant_text = dyn_text;
                                    *tool_calls = dyn_tool_calls;
                                    recovered = true;
                                    break;
                                } else {
                                    self.note_empty_response(
                                        &dyn_dec.model_id,
                                        &dyn_dec.provider,
                                        pcb.task_type,
                                    )
                                    .await;
                                }
                            }
                            Err(e) => {
                                self.note_model_failure_for_key(
                                    dyn_dec.key_id.as_deref(),
                                    &dyn_dec.model_id,
                                    &dyn_dec.provider,
                                    pcb.task_type,
                                    Some(&e),
                                )
                                .await;
                            }
                        }
                    }
                }
            }

            if !recovered {
                let tenant_id = pcb.tenant_id.as_deref().unwrap_or("default");
                let mut providers: Vec<&str> = vec![active_provider.as_str()];
                for fb in &decision.fallback_chain {
                    providers.push(fb.provider.as_str());
                }
                let max_cooldown = self
                    .cooldown_and_invalidate_sticky(&providers, tenant_id)
                    .await;

                let msg = if max_cooldown > 0 {
                    format!(
                        "No tengo modelos disponibles ahora. Probaron \
                                 {} y todos los respaldos sin éxito. Reintentá \
                                 en ~{}s o configurá un proveedor distinto.",
                        active_model_id, max_cooldown
                    )
                } else if decision.fallback_chain.is_empty() {
                    format!(
                        "El modelo '{}' no devolvió respuesta y no hay \
                                 otros modelos disponibles ahora. Revisá tu \
                                 selección de proveedor o agregá una alternativa.",
                        active_model_id
                    )
                } else {
                    format!(
                        "No tengo modelos disponibles ahora. El modelo \
                                 '{}' y todos sus respaldos fallaron. Reintentá \
                                 en unos segundos.",
                        active_model_id
                    )
                };

                if !*has_streamed_text {
                    let _ = text_tx.send(Ok(format_model_error_meta_token(&msg, max_cooldown)));
                } else {
                    let prefix = if !*last_streamed_ends_newline {
                        "\n\n"
                    } else {
                        ""
                    };
                    let _ = text_tx.send(Ok(format!("{}{}", prefix, msg)));
                }
                tool_calls.clear();
                *finished = true;
                return Ok(StreamAttemptOutcome::BreakAutocorrectLoop);
            }
        }
        Ok(StreamAttemptOutcome::Continue)
    }
}
