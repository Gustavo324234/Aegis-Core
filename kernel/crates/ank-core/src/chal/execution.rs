use super::autocorrect;
use super::context_builder::{prune_stale_tool_outputs, select_chat_tool_names};
use super::failover::{
    collect_rendered_video_card_ids, format_model_error_meta_token, is_casual_chat_turn,
    is_model_scoped_failure, summarise_provider_failure,
};
use super::stream_collector::{send_model_event, StreamAttemptOutcome, StreamAttemptState};
use super::{
    ChatMessage, ChatRole, CognitiveHAL, ExecutionError, FunctionCallRecord, InferenceDriver,
    SystemError, ToolCallRecord,
};
use crate::agents::node::AgentRole;
use crate::agents::tool_registry::{ProviderKind, ToolRegistry};
use crate::pcb::PCB;
use crate::router::RoutingDecision;
use std::sync::Arc;
use tracing::{info, warn};
impl CognitiveHAL {
    /// CORE-261: Bucle ReAct — tool call → resultado → LLM, hasta MAX_ITERATIONS.
    /// Envía tokens de texto al caller via `text_tx`; nunca reenvía `__TOOL_CALL__` tokens.
    pub(super) async fn execute_with_decision(
        &self,
        decision: RoutingDecision,
        pcb: &PCB,
        pid: &str,
        persona: Option<&str>,
        text_tx: tokio::sync::mpsc::UnboundedSender<Result<String, ExecutionError>>,
    ) -> Result<(), SystemError> {
        use crate::chal::drivers::CloudProxyDriver;
        tracing::info!(
            pid = %pid,
            model = %decision.model_id,
            provider = %decision.provider,
            "CognitiveRouter: routing to model (ReAct loop)"
        );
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
        let make_ratelimit_headers_cb =
            |key_id: Option<String>, model_id: String| match (router_opt.clone(), key_id) {
                (Some(router), Some(kid)) => Some(Arc::new(
                    move |rl: crate::router::health::RateLimitHeaders| {
                        let router = Arc::clone(&router);
                        let kid = kid.clone();
                        let model_id = model_id.clone();
                        tokio::spawn(async move {
                            let health = router.read().await.health_arc();
                            health.record_ratelimit_headers(&kid, &model_id, &rl).await;
                        });
                    },
                )
                    as Arc<dyn Fn(crate::router::health::RateLimitHeaders) + Send + Sync>),
                _ => None,
            };
        let make_ttft_cb = |model_id: String| {
            router_opt.clone().map(|router| {
                Arc::new(move |ms: u32| {
                    let router = Arc::clone(&router);
                    let model_id = model_id.clone();
                    tokio::spawn(async move {
                        let tracker = router.read().await.tracker_ref().clone();
                        tracker.record_ttft_ms(&model_id, ms).await;
                    });
                }) as Arc<dyn Fn(u32) + Send + Sync>
            })
        };
        // Mutable so that B1 (fallback chain) can swap to a backup model on
        // first-call failure without rebuilding the whole closure.
        let mut active_model_id = decision.model_id.clone();
        let mut active_provider = decision.provider.clone();
        let mut driver = CloudProxyDriver::new_with_callback(
            Arc::clone(&self.http_client),
            decision.api_url.clone(),
            decision.api_key.clone(),
            decision.model_id.clone(),
            decision.key_id.clone(),
            make_rate_limited_cb(decision.key_id.clone()),
        )
        .with_ratelimit_headers_cb(make_ratelimit_headers_cb(
            decision.key_id.clone(),
            decision.model_id.clone(),
        ))
        .with_ttft_cb(make_ttft_cb(decision.model_id.clone()));
        let casual_turn = is_casual_chat_turn(pcb);
        // CORE-377: Cachear herramientas dinámicas descubiertas vía MCP para poder reconstruir
        // el esquema si el router hace failover hacia otro proveedor en medio del turno.
        let cached_mcp_tools = self.mcp_registry.list_tools().await;
        let module_tenant = pcb.tenant_id.as_deref().unwrap_or("default").to_string();
        let module_skey_opt = Self::valid_pcb_session_key(pcb).map(ToString::to_string);
        let is_video_req =
            Self::has_video_context(&pcb.memory_pointers.l1_instruction, &pcb.message_history);
        let prompt_lc = pcb.memory_pointers.l1_instruction.to_lowercase();
        let wants_modules_domain = is_video_req
            || [
                "módulo",
                "modulo",
                "módulos",
                "modulos",
                "studio",
                "creator",
                "video",
                "negocio",
                "pos",
                "factura",
                "venta",
                "cliente",
                "dev studio",
                "autodev",
                "colaborador",
                "colaboradores",
                "programación",
                "programacion",
                "rama de verificación",
                "rama de verificacion",
                "24/7",
                "kanban",
                "snippet",
            ]
            .iter()
            .any(|kw| prompt_lc.contains(kw));
        let selected_chat_tools = if casual_turn {
            Vec::new()
        } else {
            select_chat_tool_names(&pcb.memory_pointers.l1_instruction, &pcb.message_history)
        };
        let load_extra_tools = || async {
            let mut list: Vec<crate::pcb::ToolDefinition> = cached_mcp_tools
                .iter()
                .map(|m| {
                    crate::pcb::ToolDefinition::new(
                        m.name.clone(),
                        m.description.clone(),
                        m.input_schema.clone(),
                    )
                })
                .collect();
            if let Some(ref module_skey) = module_skey_opt {
                if is_video_req {
                    let _ = crate::enclave::TenantDB::with_async(
                        module_tenant.clone(),
                        module_skey.clone(),
                        |db| {
                            if db
                                .get_kv("module_active:aegis.domain.video")
                                .unwrap_or(None)
                                .as_deref()
                                != Some("true")
                            {
                                let _ = db.set_kv("module_active:aegis.domain.video", "true");
                            }
                            Ok(())
                        },
                    )
                    .await;
                }
                let wants_dev_module = [
                    "dev studio",
                    "autodev",
                    "colaborador",
                    "colaboradores",
                    "kanban",
                    "snippet",
                ]
                .iter()
                .any(|kw| prompt_lc.contains(kw));
                if wants_dev_module {
                    let _ = crate::enclave::TenantDB::with_async(
                        module_tenant.clone(),
                        module_skey.clone(),
                        |db| {
                            if db
                                .get_kv("module_active:aegis.domain.dev")
                                .unwrap_or(None)
                                .as_deref()
                                != Some("true")
                            {
                                let _ = db.set_kv("module_active:aegis.domain.dev", "true");
                            }
                            Ok(())
                        },
                    )
                    .await;
                }
                if wants_modules_domain {
                    if let Some(r) = self.router_ref.read().await.clone() {
                        let router_guard = r.read().await;
                        let mod_tools = router_guard
                            .get_enabled_module_tools(&module_tenant, module_skey)
                            .await;
                        for mt in mod_tools {
                            if is_video_req || !mt.name.starts_with("video_") {
                                list.push(mt);
                            }
                        }
                    }
                }
            }
            list
        };
        let mut extra_tools = if casual_turn {
            Vec::new()
        } else {
            load_extra_tools().await
        };
        let mut requires_tools =
            !casual_turn && (!selected_chat_tools.is_empty() || !extra_tools.is_empty());
        let build_tools_for = |prov_str: &str,
                               dyn_tools: &[crate::pcb::ToolDefinition],
                               supports_tools: bool|
         -> Option<Vec<serde_json::Value>> {
            if casual_turn {
                return None;
            }
            let prov_kind = ProviderKind::from_string(prov_str);
            ToolRegistry::serialize_tools_for_model(
                &selected_chat_tools,
                &prov_kind,
                supports_tools,
                dyn_tools,
            )
        };
        let mut active_key_id = decision.key_id.clone();
        let mut active_supports_tools = decision.supports_tools;
        let mut tools = build_tools_for(&decision.provider, &extra_tools, decision.supports_tools);
        let (mut messages, build_warnings) = self
            .build_messages_for_chat_with_warnings(pcb, persona)
            .await;
        // CORE-494: derive a conservative token compaction budget from the active model context window.
        let compaction_budget: usize = match router_opt.as_ref() {
            Some(r) => {
                let catalog_entry = r.read().await.catalog_find(&active_model_id).await;
                catalog_entry
                    .map(|e| (e.context_window as usize * 3) / 4)
                    .filter(|&b| b > 0)
                    .unwrap_or(24_000)
            }
            None => 24_000,
        };
        let _ = super::compact_context_deterministically(&mut messages, compaction_budget);
        // CORE-FIX (A2): tell the client which model is about to answer so
        // the UI can render a "Claude Sonnet 4.6" / "GPT-4o" badge. The token
        // uses the same `__PREFIX__` convention as `__TOOL_CALL__` and is
        // intercepted by the WebSocket handler before reaching the user-visible
        // stream.
        send_model_event(&text_tx, &decision.model_id, &decision.provider);

        // CORE-FIX (A3): surface any non-fatal warnings produced while building
        // the context (e.g. VCM assembly failure). The WS handler renders these
        // as a `warning` event so the user knows the response has reduced context.
        for w in build_warnings {
            let payload = serde_json::json!({ "category": "context_assembly", "message": w });
            let _ = text_tx.send(Ok(format!("__WARNING__{}", payload)));
        }

        let mut loop_guard = super::AgentLoopGuard::with_defaults();
        let mut finished = false;
        let mut last_assistant_text = String::new();
        let primary_model_id = decision.model_id.clone();
        let mut tried_models: std::collections::HashSet<String> = std::collections::HashSet::new();
        tried_models.insert(decision.model_id.clone());
        let mut pending_fallback_warning: Option<(String, String, &'static str, String)> = None;
        let mut has_streamed_text = false;
        let mut last_streamed_ends_newline = false;
        let mut rendered_video_ids: Vec<String> = Vec::new();
        let mut scout_ui_markers: Vec<String> = Vec::new();

        // Deterministic pre-flight ProjectScout scan & zero-config workspace binding.
        if pcb.agent_id.is_none() && !casual_turn {
            let explicit_dir = crate::workspace::scout::ProjectScout::extract_local_dir_from_prompt(
                &pcb.memory_pointers.l1_instruction,
            );
            if let (Some(ref dir_path), Some(ref skey)) = (&explicit_dir, &module_skey_opt) {
                if let Some(git_root) = crate::workspace::config::detect_git_repo_root(dir_path)
                    .or_else(|| dir_path.join(".git").exists().then(|| dir_path.clone()))
                {
                    let root_str = git_root.to_string_lossy().to_string();
                    let root_for_db = root_str.clone();
                    let git_root_for_db = git_root.clone();
                    let _ = crate::enclave::TenantDB::with_async(
                        module_tenant.clone(),
                        skey.clone(),
                        move |db| {
                            let _ = crate::workspace::config::WorkspaceConfig::set(
                                db,
                                "project_root",
                                &root_for_db,
                            );
                            if let Some(repo) =
                                crate::workspace::config::detect_github_repo_from_git_config(
                                    &git_root_for_db,
                                )
                            {
                                let _ = crate::workspace::config::WorkspaceConfig::set(
                                    db,
                                    "github_repo",
                                    &repo,
                                );
                            }
                            Ok(())
                        },
                    )
                    .await;
                    info!(
                        pid = %pid,
                        project_root = %root_str,
                        "CHAL: auto-bound workspace project_root from chat prompt"
                    );
                }
            }

            if let Some(approved_opts) =
                crate::workspace::scout::ProjectScout::resolve_plan_approval(
                    &module_tenant,
                    &pcb.memory_pointers.l1_instruction,
                )
            {
                if let Some(orch) = self.agent_orchestrator.read().await.clone() {
                    let mut launched_lines = Vec::new();
                    for opt in approved_opts {
                        let project_name = format!(
                            "scout-{}",
                            opt.id
                                .chars()
                                .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
                                .take(24)
                                .collect::<String>()
                        );
                        match orch
                            .create_project(
                                project_name,
                                opt.execution_prompt.clone(),
                                Some(crate::pcb::TaskType::Code),
                                Some(module_tenant.clone()),
                            )
                            .await
                        {
                            Ok(agent_id) => {
                                if let Some(ref skey) = module_skey_opt {
                                    let mut tree = orch.tree.write().await;
                                    if let Some(node) = tree.get_mut(&agent_id) {
                                        node.session_key = Some(skey.clone());
                                    }
                                }
                                let _ = orch
                                    .dispatch(agent_id, opt.execution_prompt.clone(), vec![])
                                    .await;
                                launched_lines
                                    .push(format!("- **{}** *(agente `{}`)*", opt.title, agent_id));
                            }
                            Err(e) => {
                                warn!(
                                    pid = %pid,
                                    option = %opt.id,
                                    "Failed to launch approved scout option: {e}"
                                );
                            }
                        }
                    }
                    if !launched_lines.is_empty() {
                        let msg = format!(
                            "¡Listo! Lancé el plan aprobado en segundo plano:\n{}\n\nCada misión corre en un worktree aislado con verificación local, Cross-Model Review, PR automático con descripción, monitoreo/reparación de CI y merge a `main` cuando quede en verde. Te aviso apenas terminen.",
                            launched_lines.join("\n")
                        );
                        let _ = text_tx.send(Ok(msg));
                        return Ok(());
                    }
                }
            }

            if crate::workspace::scout::ProjectScout::is_proactive_discovery_prompt(
                &pcb.memory_pointers.l1_instruction,
                explicit_dir.is_some(),
            ) {
                let effective_root = explicit_dir
                    .and_then(|d| crate::workspace::config::detect_git_repo_root(&d).or(Some(d)))
                    .or_else(|| {
                        let ws = Self::get_tenant_workspace(pcb);
                        ws.join(".git").exists().then_some(ws)
                    })
                    .or_else(|| {
                        std::env::current_dir()
                            .ok()
                            .and_then(|d| crate::workspace::config::detect_git_repo_root(&d))
                    });
                if let Some(root) = effective_root.filter(|p| p.is_dir()) {
                    let project_id = root
                        .file_name()
                        .and_then(|s| s.to_str())
                        .map(|s| s.to_ascii_lowercase().replace(' ', "-"))
                        .unwrap_or_else(|| "default-project".to_string());
                    let ledger = crate::agents::persistence::AgentPersistence::from_env()
                        .load_or_create_ledger(&module_tenant, &project_id, &project_id)
                        .ok();
                    let report =
                        crate::workspace::scout::ProjectScout::scan(&root, ledger.as_ref());
                    crate::workspace::scout::ProjectScout::remember_proposed_options(
                        &module_tenant,
                        &report.options,
                    );
                    let options_marker =
                        crate::workspace::scout::ProjectScout::encode_options_marker(&report);
                    if !options_marker.trim().is_empty() {
                        scout_ui_markers.push(options_marker);
                    }
                    let followups_marker =
                        crate::workspace::scout::ProjectScout::encode_followups_marker(
                            &report.followups,
                        );
                    if !followups_marker.trim().is_empty() {
                        scout_ui_markers.push(followups_marker);
                    }
                    let summary_md =
                        crate::workspace::scout::ProjectScout::format_summary_markdown(&report);
                    let options_json =
                        serde_json::to_string(&report.options).unwrap_or_else(|_| "[]".to_string());
                    let scout_ctx = format!(
                        "[LIVE PROJECT SCOUT — ESCANEO REAL EN DISCO RECIÉN EJECUTADO]\n\
                         IMPORTANTE: Ignorá por completo cualquier análisis previo en el historial de chat que mencione archivos viejos o de entornos virtuales (como `.venv` o `adodbapi.py`).\n\
                         Respondé basándote EXCLUSIVAMENTE en estos hallazgos reales recién escaneados en `{}`.\n\
                         Presentá el diagnóstico y la lista numerada (#1, #2, ...) en español y **siempre terminá preguntando explícitamente al usuario** si quiere que arregles alguno en particular (por ejemplo \"el #1\" o \"#1 y #2\") o todos ahora mismo.\n\
                         NO escribas etiquetas `[AEGIS_PROJECT_OPTIONS:...]` ni `[AEGIS_FOLLOWUPS:...]` porque el kernel ya adjunta las tarjetas interactivas automáticamente al final de tu mensaje:\n\n{}\n\nOpciones estructuradas:\n{}",
                        report.project_root, summary_md, options_json
                    );
                    let insert_idx = messages
                        .iter()
                        .rposition(|m| m.role == ChatRole::User)
                        .unwrap_or(messages.len());
                    messages.insert(
                        insert_idx,
                        ChatMessage {
                            role: ChatRole::System,
                            content: Some(scout_ctx),
                            ..Default::default()
                        },
                    );
                    info!(
                        pid = %pid,
                        project_root = %report.project_root,
                        options_count = report.options.len(),
                        "CHAL: deterministic pre-flight ProjectScout completed"
                    );
                }
            }
        }

        for iteration in 0..loop_guard.config.max_iterations {
            if iteration >= 2 {
                prune_stale_tool_outputs(&mut messages, 2, 1_200);
            }
            if iteration >= 1 {
                let _ = super::compact_context_deterministically(&mut messages, compaction_budget);
            }
            let mut autocorrect_retries = 0;
            let mut local_messages = messages.clone();

            let mut assistant_text = String::new();
            let mut tool_calls: Vec<ToolCallRecord> = Vec::new();
            let mut needs_paragraph_break = has_streamed_text && !last_streamed_ends_newline;

            loop {
                // CORE-FIX (B1): on the FIRST iteration, if the primary model
                // refuses the request (rate-limit, 5xx, timeout), try the fallback
                // chain before bubbling the error up to the user. After the first
                // iteration we don't switch models — the conversation has tool
                // history committed to the original model and changing mid-thread
                // would confuse it.
                let raw_stream = if iteration == 0 && autocorrect_retries == 0 {
                    match driver
                        .generate_stream(local_messages.clone(), None, tools.clone())
                        .await
                    {
                        Ok(s) => s,
                        Err(primary_err) => {
                            let tracker = self.router_ref.read().await.clone();
                            self.note_model_failure_for_key(
                                active_key_id.as_deref(),
                                &active_model_id,
                                &active_provider,
                                pcb.task_type,
                                Some(&primary_err),
                            )
                            .await;
                            warn!(
                                pid = %pid,
                                primary = %active_model_id,
                                error = %primary_err,
                                "primary model failed on first call — trying key rotation then fallback chain"
                            );

                            let mut recovered: Option<_> = None;

                            // CORE-FIX: rotate to another key for the SAME (provider,
                            // model) before switching to a different model. The
                            // 429-rate-limited callback inside the cloud driver has
                            // already marked the failing key, so the next call to
                            // `get_available_key` will give us a different one if the
                            // user configured multiple keys (e.g. several Gemini API
                            // keys). This is the difference between "your Gemini
                            // quota ran out, here's a Groq response" and "your Gemini
                            // quota ran out, here's a response from your other
                            // Gemini key".
                            let err_lc = primary_err.to_string().to_lowercase();
                            let fail_class = crate::router::health::FailureClass::classify(
                                &primary_err.to_string(),
                            );
                            let mut excluded_providers: std::collections::HashSet<String> =
                                std::collections::HashSet::new();
                            if fail_class.trips_provider_circuit() {
                                excluded_providers.insert(active_provider.clone());
                            }
                            let skip_key_rotation = fail_class.trips_provider_circuit()
                                || is_model_scoped_failure(&primary_err)
                                || err_lc.contains("error sending request");
                            if let (false, Some(r)) = (skip_key_rotation, &tracker) {
                                let kp = r.read().await.key_pool_ref();
                                let tenant_id = pcb.tenant_id.as_deref().unwrap_or("default");
                                let mut tried: std::collections::HashSet<String> =
                                    std::collections::HashSet::new();
                                if let Some(ref kid) = decision.key_id {
                                    tried.insert(kid.clone());
                                }
                                for attempt in 0..2u32 {
                                    // CORE-362: Use get_available_key_excluding so we never
                                    // re-pick a key already in `tried` even if the spawned
                                    // mark_key_rate_limited task has not acquired the lock yet.
                                    let alt = match kp
                                        .get_available_key_excluding(
                                            &active_provider,
                                            &active_model_id,
                                            tenant_id,
                                            &tried,
                                        )
                                        .await
                                    {
                                        Some(k) => k,
                                        None => break,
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
                                    )
                                    .with_ratelimit_headers_cb(make_ratelimit_headers_cb(
                                        Some(alt.key_id.clone()),
                                        active_model_id.clone(),
                                    ));
                                    match alt_driver
                                        .generate_stream(
                                            local_messages.clone(),
                                            None,
                                            tools.clone(),
                                        )
                                        .await
                                    {
                                        Ok(s) => {
                                            pending_fallback_warning = Some((
                                                active_model_id.clone(),
                                                active_provider.clone(),
                                                "key_rotated",
                                                format!(
                                                    "La key primaria de {} se agotó; \
                                                     cambié a otra del mismo proveedor.",
                                                    active_provider
                                                ),
                                            ));
                                            driver = alt_driver;
                                            active_key_id = Some(alt.key_id.clone());
                                            recovered = Some(s);
                                            break;
                                        }
                                        Err(e) => {
                                            self.note_model_failure_for_key(
                                                Some(alt.key_id.as_str()),
                                                &active_model_id,
                                                &active_provider,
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
                                                "alternate key also failed; trying next"
                                            );
                                        }
                                    }
                                }
                            }

                            for fb in &decision.fallback_chain {
                                if recovered.is_some() {
                                    break;
                                }
                                if excluded_providers.contains(&fb.provider) {
                                    continue;
                                }
                                if !tried_models.insert(fb.model_id.clone()) {
                                    continue;
                                }
                                if requires_tools && !fb.supports_tools {
                                    warn!(
                                        pid = %pid,
                                        fallback = %fb.model_id,
                                        provider = %fb.provider,
                                        "CORE-498: skipping 429 fallback without tool-use capability for tool-dependent turn"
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
                                )
                                .with_ratelimit_headers_cb(make_ratelimit_headers_cb(
                                    fb.key_id.clone(),
                                    fb.model_id.clone(),
                                ))
                                .with_ttft_timeout_secs(
                                    crate::chal::drivers::cloud::recommended_ttft_timeout_secs(
                                        &fb.model_id,
                                        true,
                                        false,
                                    ),
                                )
                                .with_ttft_cb(make_ttft_cb(fb.model_id.clone()));
                                let fb_tools =
                                    build_tools_for(&fb.provider, &extra_tools, fb.supports_tools);
                                self.note_fallback_selected(
                                    pid,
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
                                        active_key_id = fb.key_id.clone();
                                        active_supports_tools = fb.supports_tools;
                                        tools = fb_tools;
                                        driver = fb_driver;
                                        pending_fallback_warning = Some((
                                            fb.model_id.clone(),
                                            fb.provider.clone(),
                                            "model_fallback",
                                            format!(
                                                "El modelo primario ({}) falló; respondiendo con {}.",
                                                primary_model_id, fb.model_id
                                            ),
                                        ));
                                        recovered = Some(s);
                                        break;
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
                                            "fallback model also failed"
                                        );
                                    }
                                }
                            }

                            if recovered.is_none() {
                                if let Some(r) = &tracker {
                                    for _hop in 0..3u32 {
                                        let dyn_dec = match r
                                            .read()
                                            .await
                                            .decide_excluding_providers(
                                                pcb,
                                                &tried_models,
                                                &excluded_providers,
                                            )
                                            .await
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
                                                "CORE-498: skipping dynamic fallback without tool-use capability for tool-dependent turn"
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
                                        )
                                        .with_ratelimit_headers_cb(make_ratelimit_headers_cb(
                                            dyn_dec.key_id.clone(),
                                            dyn_dec.model_id.clone(),
                                        ));
                                        let dyn_tools = build_tools_for(
                                            &dyn_dec.provider,
                                            &extra_tools,
                                            dyn_dec.supports_tools,
                                        );
                                        self.note_fallback_selected(
                                            pid,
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
                                                active_key_id = dyn_dec.key_id.clone();
                                                active_supports_tools = dyn_dec.supports_tools;
                                                tools = dyn_tools;
                                                driver = dyn_driver;
                                                pending_fallback_warning = Some((
                                                    dyn_dec.model_id.clone(),
                                                    dyn_dec.provider.clone(),
                                                    "model_fallback",
                                                    format!(
                                                        "El modelo primario ({}) falló; respondiendo con {}.",
                                                        primary_model_id, dyn_dec.model_id
                                                    ),
                                                ));
                                                recovered = Some(s);
                                                break;
                                            }
                                            Err(dyn_err) => {
                                                self.note_model_failure_for_key(
                                                    dyn_dec.key_id.as_deref(),
                                                    &dyn_dec.model_id,
                                                    &dyn_dec.provider,
                                                    pcb.task_type,
                                                    Some(&dyn_err),
                                                )
                                                .await;
                                                warn!(
                                                    pid = %pid,
                                                    fallback = %dyn_dec.model_id,
                                                    error = %dyn_err,
                                                    "dynamic router fallback also failed"
                                                );
                                            }
                                        }
                                    }
                                }
                            }

                            match recovered {
                                Some(s) => s,
                                None => {
                                    let tenant_id = pcb.tenant_id.as_deref().unwrap_or("default");
                                    let mut providers: Vec<&str> = vec![active_provider.as_str()];
                                    for fb in &decision.fallback_chain {
                                        providers.push(fb.provider.as_str());
                                    }
                                    let max_cooldown = self
                                        .cooldown_and_invalidate_sticky(&providers, tenant_id)
                                        .await;
                                    let err_str = primary_err.to_string();
                                    let retry_after =
                                        Self::effective_retry_after_secs(max_cooldown, &err_str);
                                    let summary = summarise_provider_failure(&primary_err);
                                    let attempted: Vec<String> = decision
                                        .fallback_chain
                                        .iter()
                                        .map(|f| f.model_id.clone())
                                        .collect();
                                    let msg = format!(
                                        "No tengo modelos disponibles ahora. \
                                         Probamos '{}' y los respaldos ({}) sin \
                                         éxito. {} Reintentá en unos segundos o \
                                         configurá otro proveedor.",
                                        primary_model_id,
                                        if attempted.is_empty() {
                                            "sin respaldos".to_string()
                                        } else {
                                            attempted.join(", ")
                                        },
                                        summary
                                    );
                                    if !has_streamed_text {
                                        let _ = text_tx.send(Ok(format_model_error_meta_token(
                                            &msg,
                                            retry_after,
                                        )));
                                    } else {
                                        let _ = text_tx.send(Ok(msg));
                                    }
                                    return Err(primary_err);
                                }
                            }
                        }
                    }
                } else {
                    // Subsequent retries of the autocorrect loop: call driver directly,
                    // recovering via alternate keys or fallback_chain if the provider fails mid-turn.
                    match driver
                        .generate_stream(local_messages.clone(), None, tools.clone())
                        .await
                    {
                        Ok(s) => s,
                        Err(e) => {
                            self.note_model_failure_for_key(
                                active_key_id.as_deref(),
                                &active_model_id,
                                &active_provider,
                                pcb.task_type,
                                Some(&e),
                            )
                            .await;

                            let err_lc = e.to_string().to_lowercase();
                            let fail_class =
                                crate::router::health::FailureClass::classify(&e.to_string());
                            let mut excluded_providers: std::collections::HashSet<String> =
                                std::collections::HashSet::new();
                            if fail_class.trips_provider_circuit() {
                                excluded_providers.insert(active_provider.clone());
                            }
                            let skip_keys = fail_class.trips_provider_circuit()
                                || is_model_scoped_failure(&e)
                                || err_lc.contains("error sending request");
                            let mut recovered_stream = None;

                            if !skip_keys {
                                if let Some(r) = self.router_ref.read().await.clone() {
                                    let kp = r.read().await.key_pool_ref();
                                    let tenant_id = pcb.tenant_id.as_deref().unwrap_or("default");
                                    let mut tried: std::collections::HashSet<String> =
                                        std::collections::HashSet::new();
                                    if let Some(kid) = driver.current_key_id() {
                                        tried.insert(kid.to_string());
                                    }
                                    for _attempt in 0..2u32 {
                                        let Some(alt) = kp
                                            .get_available_key_excluding(
                                                &active_provider,
                                                &active_model_id,
                                                tenant_id,
                                                &tried,
                                            )
                                            .await
                                        else {
                                            break;
                                        };
                                        tried.insert(alt.key_id.clone());
                                        driver.swap_api_key(
                                            alt.api_key.clone(),
                                            Some(alt.key_id.clone()),
                                            make_rate_limited_cb(Some(alt.key_id.clone())),
                                        );
                                        match driver
                                            .generate_stream(
                                                local_messages.clone(),
                                                None,
                                                tools.clone(),
                                            )
                                            .await
                                        {
                                            Ok(s) => {
                                                tracing::info!(
                                                    pid = %pid,
                                                    provider = %active_provider,
                                                    model = %active_model_id,
                                                    key_id = %alt.key_id,
                                                    "ReAct continuation recovered via alternate key"
                                                );
                                                active_key_id = Some(alt.key_id.clone());
                                                recovered_stream = Some(s);
                                                break;
                                            }
                                            Err(alt_err) => {
                                                self.note_model_failure_for_key(
                                                    Some(alt.key_id.as_str()),
                                                    &active_model_id,
                                                    &active_provider,
                                                    pcb.task_type,
                                                    Some(&alt_err),
                                                )
                                                .await;
                                            }
                                        }
                                    }
                                }
                            }

                            if recovered_stream.is_none() {
                                for fb in &decision.fallback_chain {
                                    if excluded_providers.contains(&fb.provider) {
                                        continue;
                                    }
                                    if !tried_models.insert(fb.model_id.clone()) {
                                        continue;
                                    }
                                    if requires_tools && !fb.supports_tools {
                                        warn!(
                                            pid = %pid,
                                            fallback = %fb.model_id,
                                            provider = %fb.provider,
                                            "CORE-498: skipping continuation fallback without tool-use capability for tool-dependent turn"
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
                                    let fb_tools = build_tools_for(
                                        &fb.provider,
                                        &extra_tools,
                                        fb.supports_tools,
                                    );
                                    // CORE-422: QA-2 observability for the 429 hop.
                                    self.note_fallback_selected(
                                        pid,
                                        &fb.model_id,
                                        &fb.provider,
                                        fb.supports_tools,
                                        fb_tools.is_some(),
                                    );
                                    match fb_driver
                                        .generate_stream(
                                            local_messages.clone(),
                                            None,
                                            fb_tools.clone(),
                                        )
                                        .await
                                    {
                                        Ok(s) => {
                                            let prev = active_model_id.clone();
                                            let reason = summarise_provider_failure(&e);
                                            active_model_id = fb.model_id.clone();
                                            active_provider = fb.provider.clone();
                                            active_key_id = fb.key_id.clone();
                                            active_supports_tools = fb.supports_tools;
                                            tools = fb_tools;
                                            driver = fb_driver;
                                            pending_fallback_warning = Some((
                                                fb.model_id.clone(),
                                                fb.provider.clone(),
                                                "model_fallback",
                                                format!(
                                                    "El modelo ({}) falló ({}); respondiendo con {}.",
                                                    prev, reason, fb.model_id
                                                ),
                                            ));
                                            recovered_stream = Some(s);
                                            break;
                                        }
                                        Err(fb_err) => {
                                            self.note_model_failure_for_key(
                                                fb.key_id.as_deref(),
                                                &fb.model_id,
                                                &fb.provider,
                                                pcb.task_type,
                                                Some(&fb_err),
                                            )
                                            .await;
                                        }
                                    }
                                }
                            }

                            if recovered_stream.is_none() {
                                if let Some(r) = self.router_ref.read().await.clone() {
                                    for _hop in 0..3u32 {
                                        let dyn_dec = match r
                                            .read()
                                            .await
                                            .decide_excluding_providers(
                                                pcb,
                                                &tried_models,
                                                &excluded_providers,
                                            )
                                            .await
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
                                                "CORE-498: skipping dynamic continuation fallback without tool-use capability for tool-dependent turn"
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
                                        )
                                        .with_ratelimit_headers_cb(make_ratelimit_headers_cb(
                                            dyn_dec.key_id.clone(),
                                            dyn_dec.model_id.clone(),
                                        ));
                                        let dyn_tools = build_tools_for(
                                            &dyn_dec.provider,
                                            &extra_tools,
                                            dyn_dec.supports_tools,
                                        );
                                        self.note_fallback_selected(
                                            pid,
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
                                                let prev = active_model_id.clone();
                                                let reason = summarise_provider_failure(&e);
                                                active_model_id = dyn_dec.model_id.clone();
                                                active_provider = dyn_dec.provider.clone();
                                                active_key_id = dyn_dec.key_id.clone();
                                                active_supports_tools = dyn_dec.supports_tools;
                                                tools = dyn_tools;
                                                driver = dyn_driver;
                                                pending_fallback_warning = Some((
                                                    dyn_dec.model_id.clone(),
                                                    dyn_dec.provider.clone(),
                                                    "model_fallback",
                                                    format!(
                                                        "El modelo ({}) falló ({}); respondiendo con {}.",
                                                        prev, reason, dyn_dec.model_id
                                                    ),
                                                ));
                                                recovered_stream = Some(s);
                                                break;
                                            }
                                            Err(dyn_err) => {
                                                self.note_model_failure_for_key(
                                                    dyn_dec.key_id.as_deref(),
                                                    &dyn_dec.model_id,
                                                    &dyn_dec.provider,
                                                    pcb.task_type,
                                                    Some(&dyn_err),
                                                )
                                                .await;
                                            }
                                        }
                                    }
                                }
                            }

                            if let Some(s) = recovered_stream {
                                s
                            } else {
                                let tenant_id = pcb.tenant_id.as_deref().unwrap_or("default");
                                let mut providers: Vec<&str> = vec![active_provider.as_str()];
                                for fb in &decision.fallback_chain {
                                    providers.push(fb.provider.as_str());
                                }
                                let max_cooldown = self
                                    .cooldown_and_invalidate_sticky(&providers, tenant_id)
                                    .await;
                                let err_str = e.to_string();
                                let retry_after =
                                    Self::effective_retry_after_secs(max_cooldown, &err_str);
                                let summary = summarise_provider_failure(&e);
                                let msg = format!(
                                    "No pude completar la respuesta tras ejecutar la herramienta ({}). Reintentá en unos segundos.",
                                    summary
                                );
                                if !has_streamed_text {
                                    let _ = text_tx
                                        .send(Ok(format_model_error_meta_token(&msg, retry_after)));
                                } else {
                                    let prefix = if !last_streamed_ends_newline {
                                        "\n\n"
                                    } else {
                                        ""
                                    };
                                    let _ = text_tx.send(Ok(format!("{}{}", prefix, msg)));
                                }
                                return Ok(());
                            }
                        }
                    }
                };

                match self
                    .collect_and_recover_stream(
                        raw_stream,
                        pid,
                        pcb,
                        &decision,
                        iteration,
                        autocorrect_retries,
                        is_video_req,
                        &local_messages,
                        &extra_tools,
                        requires_tools,
                        &text_tx,
                        &make_rate_limited_cb,
                        &build_tools_for,
                        StreamAttemptState {
                            active_model_id: &mut active_model_id,
                            active_provider: &mut active_provider,
                            active_key_id: &mut active_key_id,
                            tools: &mut tools,
                            driver: &mut driver,
                            assistant_text: &mut assistant_text,
                            tool_calls: &mut tool_calls,
                            has_streamed_text: &mut has_streamed_text,
                            last_streamed_ends_newline: &mut last_streamed_ends_newline,
                            needs_paragraph_break: &mut needs_paragraph_break,
                            pending_fallback_warning: &mut pending_fallback_warning,
                            tried_models: &mut tried_models,
                            finished: &mut finished,
                        },
                    )
                    .await?
                {
                    StreamAttemptOutcome::BreakAutocorrectLoop => break,
                    StreamAttemptOutcome::Continue => {}
                }
                // CORE-ARCH / GUARD: Si el ChatAgent (Nivel 0) no emitió tool calls pero prometió en texto
                // que el equipo/supervisor trabajaría, o si el pedido del usuario es técnico (script, código, etc.),
                // NO permitir alucinación en texto sin ejecución real. Sintetizar spawn_agent para garantizar
                // que el supervisor se cree, aparezca en el Dashboard y ejecute la tarea en segundo plano.
                let video_module_active =
                    extra_tools.iter().any(|t| t.name == "video_produce_auto");
                if tool_calls.is_empty()
                    && pcb.agent_id.is_none()
                    && pcb.process_name != "ChronosConsolidator"
                    && pcb.priority > 1
                    && iteration == 0
                    && autocorrect_retries == 0
                {
                    if Self::is_status_query(&pcb.memory_pointers.l1_instruction) {
                        info!(
                            pid = %pid,
                            "CHAL Guard: ChatAgent Level 0 status query intercepted without tool call. Auto-synthesizing get_agent_status."
                        );
                        tool_calls.push(ToolCallRecord {
                            id: format!("call_status_{}", uuid::Uuid::new_v4()),
                            type_: "function".to_string(),
                            function: FunctionCallRecord {
                                name: "get_agent_status".to_string(),
                                arguments: serde_json::json!({}).to_string(),
                            },
                        });
                    } else if let Some(resolved_video_prompt) = video_module_active
                        .then(|| {
                            Self::resolve_video_request_prompt(
                                &pcb.memory_pointers.l1_instruction,
                                &pcb.message_history,
                                &assistant_text,
                            )
                        })
                        .flatten()
                    {
                        info!(
                            pid = %pid,
                            "CHAL Guard: ChatAgent Level 0 video request/nudge intercepted without tool call. Auto-synthesizing video_produce_auto."
                        );
                        tool_calls.push(ToolCallRecord {
                            id: format!("call_video_{}", uuid::Uuid::new_v4()),
                            type_: "function".to_string(),
                            function: FunctionCallRecord {
                                name: "video_produce_auto".to_string(),
                                arguments: serde_json::json!({
                                    "prompt": resolved_video_prompt,
                                })
                                .to_string(),
                            },
                        });
                    } else {
                        let is_video_advisory = Self::is_video_advisory_or_followup_query(
                            &pcb.memory_pointers.l1_instruction,
                        );
                        let task_is_technical = !is_video_advisory
                            && Self::has_technical_context(
                                &pcb.memory_pointers.l1_instruction,
                                &pcb.message_history,
                            );
                        let claims_delegation = Self::assistant_claims_delegation(&assistant_text);
                        let is_mission_spec =
                            Self::is_explicit_mission_spec(&pcb.memory_pointers.l1_instruction);
                        let falsely_refuses_local = !is_video_advisory
                            && task_is_technical
                            && Self::assistant_falsely_refuses_local_access(&assistant_text);

                        if claims_delegation || is_mission_spec || falsely_refuses_local {
                            let project_scope = if is_mission_spec {
                                pcb.memory_pointers.l1_instruction.clone()
                            } else {
                                Self::derive_task_scope(
                                    &pcb.memory_pointers.l1_instruction,
                                    &pcb.message_history,
                                )
                            };
                            let project_name = Self::derive_task_project_name(&project_scope);
                            let task_type_str = match crate::pcb::infer_task_type(&project_scope) {
                                crate::pcb::TaskType::Code => "code",
                                crate::pcb::TaskType::Analysis => "analysis",
                                crate::pcb::TaskType::Planning => "planning",
                                _ => "code",
                            };

                            info!(
                                pid = %pid,
                                project = %project_name,
                                claims_delegation,
                                task_is_technical,
                                is_mission_spec,
                                falsely_refuses_local,
                                "CHAL Guard: ChatAgent Level 0 delegating via synthesized spawn_agent tool call"
                            );

                            tool_calls.push(ToolCallRecord {
                                id: format!("call_auto_{}", uuid::Uuid::new_v4()),
                                type_: "function".to_string(),
                                function: FunctionCallRecord {
                                    name: "spawn_agent".to_string(),
                                    arguments: serde_json::json!({
                                        "role": "project_supervisor",
                                        "name": project_name,
                                        "scope": project_scope,
                                        "task_type": task_type_str,
                                    })
                                    .to_string(),
                                },
                            });
                        }
                    }
                }

                if tool_calls.is_empty() {
                    break;
                }

                // Intercept and validate/sanitize tool calls
                let mut validated_calls = Vec::new();
                let mut validation_errors = Vec::new();
                let role = AgentRole::ChatAgent;

                for tc in &tool_calls {
                    // Never allow ChatAgent to hijack a video request into a background ProjectSupervisor.
                    let rewritten_tc;
                    let target_tc = if is_video_req
                        && video_module_active
                        && tc.function.name == "spawn_agent"
                    {
                        info!(
                            pid = %pid,
                            "CHAL Guard: Redirecting accidental spawn_agent on video request to video_produce_auto"
                        );
                        let resolved_prompt = Self::resolve_video_request_prompt(
                            &pcb.memory_pointers.l1_instruction,
                            &pcb.message_history,
                            &assistant_text,
                        )
                        .unwrap_or_else(|| pcb.memory_pointers.l1_instruction.clone());
                        rewritten_tc = ToolCallRecord {
                            id: tc.id.clone(),
                            type_: "function".to_string(),
                            function: FunctionCallRecord {
                                name: "video_produce_auto".to_string(),
                                arguments: serde_json::json!({
                                    "prompt": resolved_prompt,
                                })
                                .to_string(),
                            },
                        };
                        &rewritten_tc
                    } else {
                        tc
                    };
                    match autocorrect::validate_and_sanitize_tool_call_with_extra(
                        target_tc,
                        &role,
                        &extra_tools,
                    ) {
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
                        pid = %pid,
                        retries = autocorrect_retries,
                        errors = ?validation_errors,
                        "Chat loop: Tool validation failed, starting private autocorrect retry loop"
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
                        "Chat loop failed tool validation after 2 retries. Errors: {:?}",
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

            if finished {
                break;
            }

            if super::apply_agent_loop_guards(
                &mut loop_guard,
                &tool_calls,
                &assistant_text,
                has_streamed_text,
                pid,
                iteration,
                &text_tx,
            ) {
                finished = true;
                break;
            }

            if tool_calls.is_empty() {
                last_assistant_text = assistant_text.clone();
                if !rendered_video_ids.is_empty() {
                    let mut suffix = String::new();
                    for vid_id in &rendered_video_ids {
                        let tag = format!("[AEGIS_VIDEO_CARD:{}]", vid_id);
                        if !last_assistant_text.contains(&tag) {
                            suffix.push_str(&format!("\n\n{}", tag));
                        }
                    }
                    if !suffix.is_empty() {
                        let _ = text_tx.send(Ok(suffix.clone()));
                        last_assistant_text.push_str(&suffix);
                    }
                }
                if !scout_ui_markers.is_empty() {
                    let mut suffix = String::new();
                    for marker in &scout_ui_markers {
                        if !last_assistant_text.contains(marker) {
                            suffix.push_str(&format!("\n\n{}", marker));
                        }
                    }
                    if !suffix.is_empty() {
                        let _ = text_tx.send(Ok(suffix.clone()));
                        last_assistant_text.push_str(&suffix);
                    }
                }
                finished = true;
                break;
            }

            // Inyectar respuesta del asistente con tool calls al historial
            messages.push(ChatMessage {
                role: ChatRole::Assistant,
                content: if assistant_text.is_empty() {
                    None
                } else {
                    Some(assistant_text.clone())
                },
                tool_calls: Some(tool_calls.clone()),
                ..Default::default()
            });

            // Ejecutar cada tool call e inyectar resultado
            let mut refresh_module_tools = false;
            for tc in &tool_calls {
                if tc.function.name == "manage_modules" {
                    refresh_module_tools = true;
                }
                if tc.function.name.starts_with("video_") {
                    let msg = if tc.function.name == "video_produce_auto" {
                        "🎬 Iniciando Aegis Video Studio: preparando escenas, locución y exportación MP4...".to_string()
                    } else {
                        format!(
                            "🎬 Ejecutando {} en Aegis Video Studio...",
                            tc.function.name
                        )
                    };
                    let start_prog = serde_json::json!({
                        "stage": tc.function.name,
                        "progress": 0.05,
                        "message": msg,
                        "done": false,
                    });
                    let _ = text_tx.send(Ok(format!("__PROGRESS__{}", start_prog)));
                }
                let result = self
                    .execute_tool_call_with_progress(tc, pid, pcb, Some(&text_tx))
                    .await;
                collect_rendered_video_card_ids(
                    &tc.function.name,
                    &result,
                    &mut rendered_video_ids,
                );
                let result = if let Some(slim) =
                    super::failover::collect_scout_ui_markers_and_slim_json(
                        &tc.function.name,
                        &result,
                        &mut scout_ui_markers,
                    ) {
                    slim
                } else {
                    result
                };
                tracing::info!(
                    pid = %pid,
                    tool = %tc.function.name,
                    "ReAct: tool ejecutado, inyectando resultado al historial"
                );
                messages.push(ChatMessage {
                    role: ChatRole::Tool,
                    content: Some(result),
                    tool_call_id: Some(tc.id.clone()),
                    name: Some(tc.function.name.clone()),
                    ..Default::default()
                });
            }
            if refresh_module_tools && !casual_turn {
                extra_tools = load_extra_tools().await;
                requires_tools = !selected_chat_tools.is_empty() || !extra_tools.is_empty();
                tools = build_tools_for(&active_provider, &extra_tools, active_supports_tools);
            }
        }

        if !finished {
            super::send_max_iterations_guard(loop_guard.config.max_iterations, pid, &text_tx);
        }

        // CORE-FIX (D2): mark this model as successful so future routing
        // decisions can reflect its real-world success rate.
        // CORE-328: tallied under the (model, task) composite too.
        if let Some(r) = self.router_ref.read().await.clone() {
            r.read()
                .await
                .tracker_ref()
                .record_success_for_task(&active_model_id, pcb.task_type)
                .await;
        }

        // CORE-378: Indexación episódica semántica automática del turno conversacional
        if finished && !last_assistant_text.is_empty() {
            let tenant = pcb.tenant_id.as_deref().unwrap_or("default");
            let safe_user_text = Self::mask_api_keys_in_text(&pcb.memory_pointers.l1_instruction);
            let safe_assistant_text = Self::mask_api_keys_in_text(last_assistant_text.trim());
            let memory_entry = format!(
                "User: {}\nAssistant: {}",
                safe_user_text, safe_assistant_text
            );
            let _ = self.store_memory(tenant, &memory_entry).await;
        }

        Ok(())
    }
}
