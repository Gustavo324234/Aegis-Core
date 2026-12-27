use super::autocorrect;
use super::context_builder::prune_stale_tool_outputs;
use super::sanitizer::StreamTextSanitizer;
use super::{
    ChatMessage, ChatRole, CognitiveHAL, DriverToolCallPayload, ExecutionError, FunctionCallRecord,
    InferenceDriver, SystemError, ToolCallRecord,
};
use crate::agents::node::AgentRole;
use crate::agents::tool_registry::{ProviderKind, ToolRegistry};
use std::sync::Arc;
use tokio_stream::StreamExt;
use tracing::warn;

impl CognitiveHAL {
    /// CORE-262: Bucle ReAct para agentes del árbol.
    /// Acepta mensajes ya construidos sin necesitar un PCB completo.
    pub async fn execute_agent_loop(
        self: Arc<Self>,
        decision: crate::router::RoutingDecision,
        messages: Vec<ChatMessage>,
        tools: Option<Vec<serde_json::Value>>,
        text_tx: tokio::sync::mpsc::UnboundedSender<Result<String, ExecutionError>>,
        agent_id: uuid::Uuid,
    ) -> Result<(), SystemError> {
        use crate::chal::drivers::CloudProxyDriver;

        let router_opt = self.router_ref.read().await.clone();
        let make_rate_limited_cb = |key_id: Option<String>| match (router_opt.clone(), key_id) {
            (Some(router), Some(kid)) => {
                Some(Arc::new(move |until: chrono::DateTime<chrono::Utc>| {
                    let router = Arc::clone(&router);
                    let kid = kid.clone();
                    tokio::spawn(async move {
                        router.read().await.mark_key_rate_limited(&kid, until).await;
                    });
                })
                    as Arc<dyn Fn(chrono::DateTime<chrono::Utc>) + Send + Sync>)
            }
            _ => None,
        };

        let mut active_model_id = decision.model_id.clone();
        let mut active_provider = decision.provider.clone();
        let mut driver = CloudProxyDriver::new_with_callback(
            Arc::clone(&self.http_client),
            decision.api_url.clone(),
            decision.api_key.clone(),
            decision.model_id.clone(),
            decision.key_id.clone(),
            make_rate_limited_cb(decision.key_id.clone()),
        );

        // CORE-FIX: resolve the agent's real tenant_id ONCE so the tool
        // executor's mock PCB points filesystem + execute_command at the
        // correct workspace (users/<tenant>/workspace). Without this the
        // mock PCB had no tenant_id and `get_tenant_workspace` fell back to
        // `users/default/workspace` — so a specialist's `git clone` and every
        // read_file/list_files ran against the wrong (shared "default")
        // workspace, breaking the clone-and-verify flow and tenant isolation.
        let (agent_tenant_id, agent_session_key): (Option<String>, Option<String>) = {
            let orch = self.agent_orchestrator.read().await.clone();
            match orch {
                Some(o) => o
                    .tree
                    .read()
                    .await
                    .get(&agent_id)
                    .map(|n| {
                        let tid = (!n.tenant_id.is_empty()).then(|| n.tenant_id.clone());
                        let sk = n
                            .session_key
                            .clone()
                            .filter(|s| !s.trim().is_empty() && s != "default");
                        (tid, sk)
                    })
                    .unwrap_or((None, None)),
                None => (None, None),
            }
        };

        let mut messages = messages;
        let mut loop_guard = super::AgentLoopGuard::with_defaults();
        // QA-BATCH-08: subagents running coding tasks need more headroom than interactive chat.
        loop_guard.config.max_iterations = std::env::var("AEGIS_SUBAGENT_MAX_ITERATIONS")
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
            .filter(|&v| v > 0)
            .unwrap_or_else(|| loop_guard.config.max_iterations.max(30));
        let mut finished = false;
        let mut guard_triggered = false;
        let mut no_progress_detector = super::runtime_guards::NoProgressDetector::new(10);

        let (agent_task_type, agent_role_meta, agent_model_pref) = {
            let orch = self.agent_orchestrator.read().await.clone();
            match orch {
                Some(o) => o
                    .tree
                    .read()
                    .await
                    .get(&agent_id)
                    .map(|n| (n.task_type, n.role.clone(), n.model_preference))
                    .unwrap_or((
                        crate::pcb::TaskType::Code,
                        AgentRole::Supervisor {
                            name: "Agent".to_string(),
                            scope: "generic".to_string(),
                        },
                        crate::scheduler::ModelPreference::HybridSmart,
                    )),
                None => (
                    crate::pcb::TaskType::Code,
                    AgentRole::Supervisor {
                        name: "Agent".to_string(),
                        scope: "generic".to_string(),
                    },
                    crate::scheduler::ModelPreference::HybridSmart,
                ),
            }
        };
        // CORE-498: agent turns are tool-dependent; never send tool schemas to
        // a model without effective tool-use capability.
        let mut tools = if decision.supports_tools { tools } else { None };
        let mut tried_models: std::collections::HashSet<String> = std::collections::HashSet::new();
        tried_models.insert(decision.model_id.clone());
        let build_agent_tools =
            |prov: &str, supports_tools: bool| -> Option<Vec<serde_json::Value>> {
                ToolRegistry::agent_tools_for_model(
                    &agent_role_meta,
                    &ProviderKind::from_string(prov),
                    supports_tools,
                )
            };

        for iteration in 0..loop_guard.config.max_iterations {
            if iteration >= 2 {
                prune_stale_tool_outputs(&mut messages, 2, 1_200);
            }
            if iteration >= 1 {
                let _ = super::compact_context_deterministically(&mut messages, 24_000);
            }
            let mut autocorrect_retries = 0;
            let mut empty_reply_fallbacks = 0u32;
            let mut local_messages = messages.clone();

            let mut assistant_text = String::new();
            let mut tool_calls: Vec<ToolCallRecord> = Vec::new();

            loop {
                let raw_stream = match driver
                    .generate_stream(local_messages.clone(), None, tools.clone())
                    .await
                {
                    Ok(s) => s,
                    Err(primary_err) if autocorrect_retries == 0 => {
                        self.note_model_failure(
                            &active_model_id,
                            &active_provider,
                            agent_task_type,
                            Some(&primary_err),
                        )
                        .await;
                        let mut recovered = None;
                        for fb in &decision.fallback_chain {
                            if !tried_models.insert(fb.model_id.clone()) {
                                continue;
                            }
                            if !fb.supports_tools {
                                warn!(
                                    agent_id = %agent_id,
                                    fallback = %fb.model_id,
                                    provider = %fb.provider,
                                    "CORE-498: skipping agent fallback without tool-use capability"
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
                            let fb_tools = build_agent_tools(&fb.provider, fb.supports_tools);
                            // CORE-422: agent fallbacks are tool-only too — keep
                            // the same capability/definition observability.
                            self.note_fallback_selected(
                                &agent_id.to_string(),
                                &fb.model_id,
                                &fb.provider,
                                fb.supports_tools,
                                fb_tools.is_some(),
                            );
                            match fb_driver
                                .generate_stream(local_messages.clone(), None, fb_tools.clone())
                                .await
                            {
                                Ok(s) => {
                                    active_model_id = fb.model_id.clone();
                                    active_provider = fb.provider.clone();
                                    tools = fb_tools;
                                    driver = fb_driver;
                                    recovered = Some(s);
                                    break;
                                }
                                Err(e) => {
                                    self.note_model_failure(
                                        &fb.model_id,
                                        &fb.provider,
                                        agent_task_type,
                                        Some(&e),
                                    )
                                    .await;
                                }
                            }
                        }
                        if recovered.is_none() {
                            if let Some(r) = self.router_ref.read().await.clone() {
                                let mut dyn_pcb = crate::pcb::PCB::new(
                                    format!("agent_fb_{}", agent_id),
                                    5,
                                    String::new(),
                                );
                                dyn_pcb.task_type = agent_task_type;
                                dyn_pcb.model_pref = agent_model_pref;
                                dyn_pcb.agent_id = Some(agent_id);
                                dyn_pcb.tenant_id = agent_tenant_id.clone();
                                for _hop in 0..3u32 {
                                    let dyn_dec = match r
                                        .read()
                                        .await
                                        .decide_excluding(&dyn_pcb, &tried_models)
                                        .await
                                    {
                                        Ok(d) => d,
                                        Err(_) => break,
                                    };
                                    if !tried_models.insert(dyn_dec.model_id.clone()) {
                                        break;
                                    }
                                    if !dyn_dec.supports_tools {
                                        warn!(
                                            agent_id = %agent_id,
                                            fallback = %dyn_dec.model_id,
                                            provider = %dyn_dec.provider,
                                            "CORE-498: skipping dynamic agent fallback without tool-use capability"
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
                                    let dyn_tools = build_agent_tools(
                                        &dyn_dec.provider,
                                        dyn_dec.supports_tools,
                                    );
                                    self.note_fallback_selected(
                                        &agent_id.to_string(),
                                        &dyn_dec.model_id,
                                        &dyn_dec.provider,
                                        dyn_dec.supports_tools,
                                        dyn_tools.is_some(),
                                    );
                                    match dyn_driver
                                        .generate_stream(
                                            local_messages.clone(),
                                            None,
                                            dyn_tools.clone(),
                                        )
                                        .await
                                    {
                                        Ok(s) => {
                                            active_model_id = dyn_dec.model_id.clone();
                                            active_provider = dyn_dec.provider.clone();
                                            tools = dyn_tools;
                                            driver = dyn_driver;
                                            recovered = Some(s);
                                            break;
                                        }
                                        Err(e) => {
                                            self.note_model_failure(
                                                &dyn_dec.model_id,
                                                &dyn_dec.provider,
                                                agent_task_type,
                                                Some(&e),
                                            )
                                            .await;
                                        }
                                    }
                                }
                            }
                        }
                        if recovered.is_none() {
                            // QA-BATCH-08: if all providers are momentarily rate-limited/503,
                            // wait through a short cooldown and retry with a fresh router selection.
                            let is_transient = matches!(
                                &primary_err,
                                SystemError::HardwareFailure(msg)
                                    if {
                                        let lc = msg.to_lowercase();
                                        lc.contains("429")
                                            || lc.contains("503")
                                            || lc.contains("rate_limit")
                                            || lc.contains("tpm")
                                            || lc.contains("límite")
                                            || lc.contains("temporar")
                                            || lc.contains("stream interrupted")
                                            || lc.contains("error decoding response body")
                                            || lc.contains("ttft headers timeout")
                                    }
                            );
                            if is_transient {
                                if let Some(r) = self.router_ref.read().await.clone() {
                                    let mut dyn_pcb = crate::pcb::PCB::new(
                                        format!("agent_cd_{}", agent_id),
                                        5,
                                        String::new(),
                                    );
                                    dyn_pcb.task_type = agent_task_type;
                                    dyn_pcb.model_pref = agent_model_pref;
                                    dyn_pcb.agent_id = Some(agent_id);
                                    dyn_pcb.tenant_id = agent_tenant_id.clone();
                                    for cooldown_round in 1..=2u32 {
                                        warn!(
                                            agent_id = %agent_id,
                                            round = cooldown_round,
                                            "QA-BATCH-08: transient rate-limit across fallbacks — waiting 12s before retry"
                                        );
                                        tokio::time::sleep(std::time::Duration::from_secs(12))
                                            .await;
                                        tried_models.clear();
                                        let dyn_dec = match r.read().await.decide(&dyn_pcb).await {
                                            Ok(d) => d,
                                            Err(_) => continue,
                                        };
                                        if !dyn_dec.supports_tools {
                                            continue;
                                        }
                                        tried_models.insert(dyn_dec.model_id.clone());
                                        let dyn_driver = CloudProxyDriver::new_with_callback(
                                            Arc::clone(&self.http_client),
                                            dyn_dec.api_url.clone(),
                                            dyn_dec.api_key.clone(),
                                            dyn_dec.model_id.clone(),
                                            dyn_dec.key_id.clone(),
                                            make_rate_limited_cb(dyn_dec.key_id.clone()),
                                        );
                                        let dyn_tools = build_agent_tools(
                                            &dyn_dec.provider,
                                            dyn_dec.supports_tools,
                                        );
                                        if let Ok(s) = dyn_driver
                                            .generate_stream(
                                                local_messages.clone(),
                                                None,
                                                dyn_tools.clone(),
                                            )
                                            .await
                                        {
                                            active_model_id = dyn_dec.model_id.clone();
                                            active_provider = dyn_dec.provider.clone();
                                            tools = dyn_tools;
                                            driver = dyn_driver;
                                            recovered = Some(s);
                                            break;
                                        }
                                    }
                                }
                            }
                        }
                        match recovered {
                            Some(s) => s,
                            None => return Err(primary_err),
                        }
                    }
                    Err(e) => {
                        self.note_model_failure(
                            &active_model_id,
                            &active_provider,
                            agent_task_type,
                            Some(&e),
                        )
                        .await;
                        return Err(e);
                    }
                };
                tokio::pin!(raw_stream);

                assistant_text = String::new();
                tool_calls = Vec::new();
                let mut agent_sanitizer = StreamTextSanitizer::default();

                while let Some(token_result) = raw_stream.next().await {
                    match token_result {
                        Ok(token) if token.starts_with("__TOOL_CALL__") => {
                            if autocorrect_retries == 0 {
                                let _ = text_tx.send(Ok(token.clone()));
                            }
                            let json_str = token.strip_prefix("__TOOL_CALL__").unwrap_or_default();
                            if let Ok(tc) = serde_json::from_str::<DriverToolCallPayload>(json_str)
                            {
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
                            let clean = agent_sanitizer.push(&text);
                            if !clean.is_empty() {
                                assistant_text.push_str(&clean);
                                if autocorrect_retries == 0 {
                                    let _ = text_tx.send(Ok(clean));
                                }
                            }
                        }
                        Err(e) => {
                            let sys_err = SystemError::HardwareFailure(format!("{}", e));
                            self.note_model_failure(
                                &active_model_id,
                                &active_provider,
                                agent_task_type,
                                Some(&sys_err),
                            )
                            .await;
                            if autocorrect_retries == 0 {
                                let _ = text_tx.send(Err(e.clone()));
                            }
                            return Err(sys_err);
                        }
                    }
                }
                let tail = agent_sanitizer.flush();
                if !tail.is_empty() {
                    assistant_text.push_str(&tail);
                    if autocorrect_retries == 0 {
                        let _ = text_tx.send(Ok(tail));
                    }
                }

                if tool_calls.is_empty()
                    && assistant_text.trim().is_empty()
                    && empty_reply_fallbacks < 2
                {
                    empty_reply_fallbacks += 1;
                    self.note_empty_response(&active_model_id, &active_provider, agent_task_type)
                        .await;
                    if let Some(r) = self.router_ref.read().await.clone() {
                        let mut dyn_pcb = crate::pcb::PCB::new(
                            format!("agent_empty_{}", agent_id),
                            5,
                            String::new(),
                        );
                        dyn_pcb.task_type = agent_task_type;
                        dyn_pcb.model_pref = agent_model_pref;
                        dyn_pcb.agent_id = Some(agent_id);
                        dyn_pcb.tenant_id = agent_tenant_id.clone();
                        if let Ok(dyn_dec) = r
                            .read()
                            .await
                            .decide_excluding(&dyn_pcb, &tried_models)
                            .await
                        {
                            if dyn_dec.supports_tools
                                && tried_models.insert(dyn_dec.model_id.clone())
                            {
                                let dyn_tools =
                                    build_agent_tools(&dyn_dec.provider, dyn_dec.supports_tools);
                                self.note_fallback_selected(
                                    &agent_id.to_string(),
                                    &dyn_dec.model_id,
                                    &dyn_dec.provider,
                                    dyn_dec.supports_tools,
                                    dyn_tools.is_some(),
                                );
                                driver = CloudProxyDriver::new_with_callback(
                                    Arc::clone(&self.http_client),
                                    dyn_dec.api_url.clone(),
                                    dyn_dec.api_key.clone(),
                                    dyn_dec.model_id.clone(),
                                    dyn_dec.key_id.clone(),
                                    make_rate_limited_cb(dyn_dec.key_id.clone()),
                                );
                                active_model_id = dyn_dec.model_id;
                                active_provider = dyn_dec.provider;
                                tools = dyn_tools;
                                continue;
                            }
                        }
                    }
                }

                if super::apply_agent_loop_guards(
                    &mut loop_guard,
                    &tool_calls,
                    &assistant_text,
                    false,
                    &agent_id.to_string(),
                    iteration,
                    &text_tx,
                ) {
                    guard_triggered = true;
                    break;
                }

                if tool_calls.is_empty() {
                    break;
                }

                // Intercept and validate/sanitize tool calls
                let mut validated_calls = Vec::new();
                let mut validation_errors = Vec::new();

                let agent_role = {
                    let orch = self.agent_orchestrator.read().await.clone();
                    match orch {
                        Some(o) => o
                            .tree
                            .read()
                            .await
                            .get(&agent_id)
                            .map(|n| n.role.clone())
                            .unwrap_or(AgentRole::Supervisor {
                                name: "Agent".to_string(),
                                scope: "generic".to_string(),
                            }),
                        None => AgentRole::Supervisor {
                            name: "Agent".to_string(),
                            scope: "generic".to_string(),
                        },
                    }
                };

                for tc in &tool_calls {
                    match autocorrect::validate_and_sanitize_tool_call(tc, &agent_role) {
                        Ok(sanitized) => validated_calls.push(sanitized),
                        Err(e) => validation_errors.push(e),
                    }
                }

                if validation_errors.is_empty() {
                    tool_calls = validated_calls;
                    messages = local_messages; // Commit the entire retry history!
                    break;
                }

                // Tool validation failed!
                if autocorrect_retries < 2 {
                    autocorrect_retries += 1;
                    warn!(
                        agent_id = %agent_id,
                        retries = autocorrect_retries,
                        errors = ?validation_errors,
                        "Agent loop: Tool validation failed, starting private autocorrect retry loop"
                    );

                    // Push the failing assistant response
                    local_messages.push(ChatMessage {
                        role: ChatRole::Assistant,
                        content: if assistant_text.is_empty() {
                            None
                        } else {
                            Some(assistant_text.clone())
                        },
                        tool_calls: Some(tool_calls.clone()),
                        ..Default::default()
                    });

                    // Push a Tool role message for each tool call
                    for tc in &tool_calls {
                        let error_for_this = validation_errors
                            .iter()
                            .find(|err| err.contains(&tc.function.name) || err.contains(&tc.id));
                        let err_msg = match error_for_this {
                            Some(msg) => msg.clone(),
                            None => format!(
                                "Error: La llamada a la herramienta '{}' no pasó la validación.",
                                tc.function.name
                            ),
                        };
                        local_messages.push(ChatMessage {
                            role: ChatRole::Tool,
                            content: Some(err_msg),
                            tool_call_id: Some(tc.id.clone()),
                            name: Some(tc.function.name.clone()),
                            ..Default::default()
                        });
                    }

                    // Continue loop to retry generation using local_messages
                    continue;
                } else {
                    let err_msg = format!(
                        "Agent loop failed tool validation after 2 retries. Errors: {:?}",
                        validation_errors
                    );
                    let _ = text_tx.send(Ok(format!(
                        "Lo siento, la llamada a la herramienta '{}' falló la validación y no se pudo corregir después de varios intentos internos. Detalle: {}",
                        tool_calls.first().map(|tc| &tc.function.name).unwrap_or(&"desconocida".to_string()),
                        validation_errors.join("; ")
                    )));
                    return Err(SystemError::HardwareFailure(err_msg));
                }
            }

            if tool_calls.is_empty() {
                finished = true;
                break;
            }

            messages.push(ChatMessage {
                role: ChatRole::Assistant,
                content: if assistant_text.is_empty() {
                    None
                } else {
                    Some(assistant_text)
                },
                tool_calls: Some(tool_calls.clone()),
                ..Default::default()
            });

            let mut mock_pcb =
                crate::pcb::PCB::new(format!("agent_{}", agent_id), 5, String::new());
            mock_pcb.agent_id = Some(agent_id);
            // CORE-FIX: carry the real tenant so workspace-scoped tools resolve
            // to users/<tenant>/workspace instead of users/default.
            mock_pcb.tenant_id = agent_tenant_id.clone();
            mock_pcb.session_key = agent_session_key.clone();

            let mut step_mutated = false;
            let mut sig_parts: Vec<String> = Vec::with_capacity(tool_calls.len() * 2);
            for tc in &tool_calls {
                let result = self
                    .execute_tool_call_internal(tc, &agent_id.to_string(), &mock_pcb)
                    .await;
                let is_mutation_tool = matches!(
                    tc.function.name.as_str(),
                    "write_file"
                        | "spawn_agent"
                        | "add_ledger_entry"
                        | "manage_git_pr"
                        | "manage_workspace"
                        | "report"
                );
                if is_mutation_tool && !result.contains("\"error\"") {
                    step_mutated = true;
                }
                sig_parts.push(tc.function.name.clone());
                sig_parts.push(result.chars().take(240).collect());
                messages.push(ChatMessage {
                    role: ChatRole::Tool,
                    content: Some(result),
                    tool_call_id: Some(tc.id.clone()),
                    name: Some(tc.function.name.clone()),
                    ..Default::default()
                });
            }
            let sig_refs: Vec<&str> = sig_parts.iter().map(String::as_str).collect();
            let sig_hash = super::runtime_guards::fnv1a_signature(&sig_refs);
            if no_progress_detector.observe_step(step_mutated, sig_hash) {
                warn!(
                    agent_id = %agent_id,
                    iteration,
                    "Agent loop stopped cleanly by NoProgressDetector after repeated stagnant steps"
                );
                let _ = text_tx.send(Ok(
                    "Detuve el bucle automáticamente porque no se registraron avances nuevos en los últimos pasos. Revisá el estado actual o ajustá el alcance."
                        .to_string(),
                ));
                guard_triggered = true;
                break;
            }
        }

        if !finished && !guard_triggered {
            super::send_max_iterations_guard(
                loop_guard.config.max_iterations,
                &agent_id.to_string(),
                &text_tx,
            );
        }

        if let Some(r) = self.router_ref.read().await.clone() {
            r.read()
                .await
                .tracker_ref()
                .record_success_for_task(&active_model_id, agent_task_type)
                .await;
        }

        // CORE-500: liberar los locks de archivos que tomó este agente al terminar.
        self.file_ownership.release_all(&agent_id.to_string());

        Ok(())
    }
}
