use super::{sanitize_role_label, AgentOrchestrator};
use crate::agents::event::AgentEvent;
use crate::agents::message::{AgentContext, AgentMessage, AgentResult, ReportStatus};
use crate::agents::node::{AgentId, AgentRole, AgentState};
use crate::agents::tool_registry::{ProviderKind, ToolRegistry};
use crate::agents::tree::AgentTree;
use crate::pcb::{ModelPreference, TaskType};
use crate::router::CognitiveRouter;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::{mpsc, RwLock};
use tracing::{error, info, warn};

impl AgentOrchestrator {
    /// Lanza el run loop del agente. El caller debe haber insertado ya el `tx`
    /// del canal en `self.channels` y pasarnos el `rx` correspondiente.
    ///
    /// CORE-FIX: La versión anterior usaba `try_write` con fallback silencioso
    /// dentro de la función, lo que bajo contención perdía el insert y dejaba
    /// al agente sin canal. Ahora la responsabilidad de publicar el canal queda
    /// en el caller (que ya está en contexto async y puede usar `write().await`
    /// sin perder la inserción).
    pub(super) fn spawn_loop(
        &self,
        agent_id: AgentId,
        rx: mpsc::Receiver<AgentMessage>,
        parent_tx: Option<mpsc::Sender<AgentMessage>>,
        cancel_token: tokio_util::sync::CancellationToken,
    ) {
        let tree_ref = Arc::clone(&self.tree);
        let router_ref = Arc::clone(&self.router);
        let channels_ref = Arc::clone(&self.channels);
        let cancel_tokens_ref = Arc::clone(&self.cancel_tokens);
        let hal_ref = Arc::clone(&self.hal);
        let agy_runner_ref = Arc::clone(&self.agy_runner);

        tokio::spawn(async move {
            Self::run_agent_loop(
                agent_id,
                tree_ref,
                router_ref,
                channels_ref,
                rx,
                parent_tx,
                hal_ref,
                cancel_token,
                agy_runner_ref,
            )
            .await;
            // CORE-FIX (A1): limpiar el token cuando el loop termina, sea por
            // cancel, idle timeout, complete o channel close. Si no lo
            // hiciéramos, `cancel_tokens` crecería indefinidamente.
            cancel_tokens_ref.write().await.remove(&agent_id);
        });
    }

    // CI clippy flags this at 8 args. The function is a long-lived tokio task
    // body that owns its dependencies (tree, router, channels, hal, rx, ...)
    // for the agent's whole lifetime — bundling them into a single struct
    // would add a layer of indirection without simplifying any caller, since
    // `spawn_loop` is the only caller and it constructs each Arc separately.
    // Tagged with a comment + targeted allow rather than #[allow] at module
    // level so future additions get re-questioned.
    #[allow(clippy::too_many_arguments)]
    async fn run_agent_loop(
        agent_id: AgentId,
        tree: Arc<RwLock<AgentTree>>,
        router: Arc<RwLock<CognitiveRouter>>,
        channels: Arc<RwLock<HashMap<AgentId, mpsc::Sender<AgentMessage>>>>,
        mut rx: mpsc::Receiver<AgentMessage>,
        parent_tx: Option<mpsc::Sender<AgentMessage>>,
        hal: Arc<crate::chal::CognitiveHAL>,
        cancel_token: tokio_util::sync::CancellationToken,
        agy_runner: Arc<crate::agents::antigravity_runner::AntigravityRunner>,
    ) {
        let (role_label, task_type, model_preference, node_tenant_id, node_session_key) = {
            let t = tree.read().await;
            if let Some(n) = t.get(&agent_id) {
                let label = sanitize_role_label(n.role.display_name(), 64);
                (
                    label,
                    n.task_type,
                    n.model_preference,
                    n.tenant_id.clone(),
                    n.session_key.clone(),
                )
            } else {
                (
                    "UNKNOWN".to_string(),
                    TaskType::Chat,
                    ModelPreference::HybridSmart,
                    String::new(),
                    None,
                )
            }
        };

        // Must exceed ask_user's 600s pause (chal::ask_user) so a supervisor
        // blocked waiting for the user isn't reaped mid-question. The WaitingUser
        // guard in the timeout arm below is the primary protection; this margin
        // is belt-and-suspenders.
        const AGENT_IDLE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(900);
        let mut synthesis_done = false; // CORE-288: flag anti-síntesis múltiple

        loop {
            let msg = tokio::select! {
                msg = rx.recv() => {
                    match msg {
                        Some(m) => m,
                        None => {
                            info!("[{}] Channel closed, loop exiting.", role_label);
                            break;
                        }
                    }
                }
                _ = tokio::time::sleep(AGENT_IDLE_TIMEOUT) => {
                    // Don't reap a supervisor that's blocked on ask_user waiting
                    // for the user's answer — that pause is legitimate and can
                    // outlast an idle window. ask_user has its own 600s timeout
                    // that moves the node back to Running, after which a truly
                    // idle agent gets reaped on the next pass.
                    let waiting_user = {
                        let t = tree.read().await;
                        t.get(&agent_id)
                            .map(|n| matches!(n.state, AgentState::WaitingUser))
                            .unwrap_or(false)
                    };
                    if waiting_user {
                        continue;
                    }
                    warn!(
                        agent = %agent_id,
                        "[{}] Idle timeout after {}s — self-terminating.",
                        role_label,
                        AGENT_IDLE_TIMEOUT.as_secs()
                    );
                    {
                        let mut t = tree.write().await;
                        if let Some(n) = t.get_mut(&agent_id) {
                            if matches!(n.state, AgentState::Idle | AgentState::Running | AgentState::WaitingReport) {
                                n.set_state(AgentState::Failed {
                                    reason: "Idle timeout — no activity".to_string(),
                                });
                            }
                        }
                    }
                    channels.write().await.remove(&agent_id);
                    break;
                }
                // CORE-FIX (A1): listen for the cancellation token. Wakes the
                // loop immediately when cancel_tenant_agents() (or cancel_agent)
                // fires, even mid-Dispatch — instead of waiting up to 5 minutes
                // for the idle timeout. Mark the node Failed{reason=Cancelled}
                // so the parent supervisor sees this child died deliberately.
                _ = cancel_token.cancelled() => {
                    warn!(
                        agent = %agent_id,
                        "[{}] Cancelled by orchestrator — exiting loop.",
                        role_label
                    );
                    {
                        let mut t = tree.write().await;
                        if let Some(n) = t.get_mut(&agent_id) {
                            if !matches!(n.state, AgentState::Complete | AgentState::Failed { .. }) {
                                n.set_state(AgentState::Failed {
                                    reason: "Cancelled".to_string(),
                                });
                            }
                        }
                    }
                    channels.write().await.remove(&agent_id);
                    break;
                }
            };

            match msg {
                AgentMessage::Dispatch {
                    task_description,
                    context,
                    ..
                } => {
                    // CORE-288: ignorar Dispatch tardío si ya completamos con síntesis
                    {
                        let state = tree.read().await.get(&agent_id).map(|n| n.state.clone());
                        if matches!(state, Some(AgentState::Complete)) && synthesis_done {
                            continue;
                        }
                    }
                    // CORE-FIX: cap at a char boundary (not byte) and append an
                    // ellipsis when truncated. The old `[..min(80)]` could panic
                    // on multi-byte UTF-8 and silently dropped the tail — an
                    // 80-char task that ended in a repo URL logged without it,
                    // which led to a misdiagnosis that the URL was being lost in
                    // dispatch (it wasn't — only the log was truncated).
                    let preview: String = task_description.chars().take(160).collect();
                    let suffix = if task_description.chars().count() > 160 {
                        "…"
                    } else {
                        ""
                    };
                    info!(
                        agent = %agent_id,
                        "[{}] Dispatch: {}{}",
                        role_label,
                        preview,
                        suffix
                    );

                    // Construir mensajes base del agente
                    let (system_prompt, project_id_for_agy) = {
                        let t = tree.read().await;
                        let base = t
                            .get(&agent_id)
                            .map(|n| n.system_prompt.clone())
                            .unwrap_or_default();
                        let pid = t
                            .get(&agent_id)
                            .map(|n| n.project_id.clone())
                            .unwrap_or_else(|| format!("agent-{}", agent_id));
                        // CORE-281: Inyectar header [PROJECT] para ProjectSupervisor
                        // para que nunca pregunte cuál es su proyecto.
                        let prompt = if let Some(n) = t.get(&agent_id) {
                            if let AgentRole::ProjectSupervisor { name: ps_name, .. } = &n.role {
                                format!(
                                    "[PROJECT]\nName: {}\nProject ID: {}\nYour role: ProjectSupervisor\n\
                                     You are responsible for this specific project. Do not ask the user \
                                     which project to work on — you already know it is '{}'.\n\n{}",
                                    ps_name, n.project_id, ps_name, base
                                )
                            } else {
                                base
                            }
                        } else {
                            base
                        };
                        (prompt, pid)
                    };

                    let child_reports_text = context
                        .child_reports
                        .iter()
                        .map(|r| format!("• {}: {}", r.role_description, r.summary))
                        .collect::<Vec<_>>()
                        .join("\n");

                    let workspace_settings = match (
                        (!node_tenant_id.is_empty()).then_some(node_tenant_id.as_str()),
                        node_session_key
                            .as_deref()
                            .map(str::trim)
                            .filter(|k| !k.is_empty() && *k != "default"),
                    ) {
                        (Some(tid), Some(sk)) => crate::enclave::TenantDB::open(tid, sk)
                            .and_then(|db| crate::workspace::config::WorkspaceConfig::load_all(&db))
                            .ok(),
                        _ => None,
                    }
                    .or_else(|| {
                        let root = std::env::current_dir()
                            .ok()
                            .and_then(|d| crate::workspace::config::detect_git_repo_root(&d))?;
                        let github_repo =
                            crate::workspace::config::detect_github_repo_from_git_config(&root);
                        let github_token =
                            crate::workspace::config::resolve_github_token_fallback();
                        Some(crate::workspace::config::WorkspaceSettings {
                            project_root: Some(root.to_string_lossy().to_string()),
                            github_repo,
                            github_token,
                            ..Default::default()
                        })
                    });
                    let workspace_dir = workspace_settings
                        .as_ref()
                        .and_then(|s| s.project_root.as_deref())
                        .map(str::trim)
                        .filter(|r| !r.is_empty())
                        .map(std::path::PathBuf::from)
                        .filter(|p| p.is_dir());

                    let system_prompt = if let Some(ref settings) = workspace_settings {
                        if settings.project_root.is_some() || settings.github_repo.is_some() {
                            let root_label = settings
                                .project_root
                                .as_deref()
                                .unwrap_or("(not configured)");
                            let repo_label = settings
                                .github_repo
                                .as_deref()
                                .unwrap_or("(not configured)");
                            let token_status = if settings.github_token.is_some() {
                                "configured"
                            } else {
                                "not configured"
                            };
                            format!(
                                "{system_prompt}\n\n[WORKSPACE & ENGINEERING WORKFLOW]\n\
                                 - Project root: {root_label}\n\
                                 - GitHub repo: {repo_label}\n\
                                 - GitHub PR token: {token_status}\n\
                                 - Read `docs/ARCHITECTURE_MAP.md` first if present.\n\
                                 - Never commit or push directly to `main`/`master`; create a feature branch first.\n\
                                 - Run relevant formatting, lint, and tests before finishing.\n\
                                 - Use English Conventional Commits and concise English PR title/body with verification results."
                            )
                        } else {
                            system_prompt
                        }
                    } else {
                        system_prompt
                    };

                    // QA-V3-12: Prefer user-enabled local CLI harnesses with specialization,
                    // least-in-flight balancing, and CLI-to-CLI failover before Antigravity SDK or CMR.
                    let mut agy_completed: Option<(String, String)> = None;
                    let effective_task = if child_reports_text.is_empty() {
                        task_description.clone()
                    } else {
                        format!(
                            "[REPORTES DE SUBAGENTES]\n{}\n\n[TAREA]\n{}",
                            child_reports_text, task_description
                        )
                    };
                    let candidate_harnesses =
                        crate::chal::drivers::cli_harness::ordered_enabled_harnesses_for_task(
                            task_type,
                        );
                    let is_code_or_pr_task = task_type == TaskType::Code
                        || task_requests_pr(&task_description)
                        || crate::pcb::infer_task_type(&task_description) == TaskType::Code;
                    info!(
                        "[{}] CLI dispatch: task_type={:?} is_code_or_pr={} workspace_dir={:?} harnesses={}",
                        role_label,
                        task_type,
                        is_code_or_pr_task,
                        workspace_dir,
                        candidate_harnesses.len()
                    );
                    let is_project_supervisor = matches!(
                        tree.read().await.get(&agent_id).map(|n| &n.role),
                        Some(AgentRole::ProjectSupervisor { .. })
                    );
                    let is_night_discovery = task_description.contains("[AEGIS_NIGHT_DISCOVERY]");
                    let (task_after_verify, verify_branch_override) =
                        extract_verify_branch_marker(&task_description);
                    let (clean_task_desc, ci_fix_pr) = extract_ci_fix_pr_marker(&task_after_verify);
                    let task_description = clean_task_desc;
                    if is_project_supervisor && is_code_or_pr_task {
                        if let Some(ref ws_dir) = workspace_dir {
                            let target_branch_override = ci_fix_pr
                                .as_ref()
                                .map(|(_, b)| b.clone())
                                .or_else(|| verify_branch_override.clone());
                            let push_verification_branch_only =
                                ci_fix_pr.is_none() && verify_branch_override.is_some();
                            let pipeline_req = super::engineering_pipeline::PipelineRequest {
                                agent_id,
                                project_id: project_id_for_agy.clone(),
                                role_label: role_label.clone(),
                                tenant_id: node_tenant_id.clone(),
                                session_key: node_session_key.clone(),
                                task_description: task_description.clone(),
                                base_system_prompt: system_prompt.clone(),
                                workspace_dir: ws_dir.clone(),
                                workspace_settings: workspace_settings.clone(),
                                target_branch_override,
                                push_verification_branch_only,
                                ci_fix_pr: ci_fix_pr.clone(),
                                night_unapproved_discovery: is_night_discovery,
                            };
                            if let Some(outcome) =
                                super::engineering_pipeline::run_engineering_pipeline(
                                    pipeline_req,
                                    &router,
                                    &hal,
                                    &agy_runner,
                                )
                                .await
                            {
                                agy_completed = Some((outcome.summary, outcome.engine_used));
                            }
                        }
                    }
                    let _worktree_guard = if agy_completed.is_none()
                        && !candidate_harnesses.is_empty()
                        && is_code_or_pr_task
                    {
                        match workspace_dir.as_ref() {
                            Some(dir) if dir.join(".git").exists() => {
                                let slug: String = task_description
                                    .to_ascii_lowercase()
                                    .chars()
                                    .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
                                    .collect::<String>()
                                    .split('-')
                                    .filter(|s| !s.is_empty())
                                    .take(4)
                                    .collect::<Vec<_>>()
                                    .join("-");
                                let slug = if slug.is_empty() {
                                    "task".to_string()
                                } else {
                                    slug
                                };
                                let short_id: String =
                                    agent_id.to_string().chars().take(8).collect();
                                let branch_name = format!("aegis/{slug}-{short_id}");
                                match crate::git::bridge::WorktreeGuard::create(
                                    dir,
                                    &branch_name,
                                    "main",
                                )
                                .await
                                {
                                    Ok(wt) => {
                                        info!(
                                            "[{}] Isolated git worktree ready at {:?} (branch {})",
                                            role_label,
                                            wt.path(),
                                            wt.branch()
                                        );
                                        Some(wt)
                                    }
                                    Err(e) => {
                                        warn!(
                                            "[{}] Could not create git worktree ({e}); falling back to primary workspace_dir.",
                                            role_label
                                        );
                                        None
                                    }
                                }
                            }
                            _ => None,
                        }
                    } else {
                        None
                    };
                    let effective_cli_dir: Option<std::path::PathBuf> = _worktree_guard
                        .as_ref()
                        .map(|wt| wt.path().to_path_buf())
                        .or_else(|| workspace_dir.clone());
                    let cli_system_prompt = {
                        let base_prompt = if let (Some(ref orig), Some(ref eff)) =
                            (&workspace_dir, &effective_cli_dir)
                        {
                            system_prompt.replace(
                                &format!("Project root: {}", orig.display()),
                                &format!("Project root: {}", eff.display()),
                            )
                        } else {
                            system_prompt.clone()
                        };
                        let wt_notice = match _worktree_guard.as_ref() {
                            Some(wt) => format!(
                                "\n\n[ISOLATED WORKTREE]\nYou are running inside an isolated Git worktree at `{}` on branch `{}`. Edit files ONLY inside this current working directory. Do NOT `cd` to another checkout and do NOT switch to `main`/`master`.",
                                wt.path().display(),
                                wt.branch()
                            ),
                            None => String::new(),
                        };
                        format!(
                            "{base_prompt}{wt_notice}\n\n[OUTPUT FORMAT]\nRespond directly with the final answer in the user's language using clean Markdown. Do not include English narration or preambles like 'I'll start by reading...'. Use inline code (e.g. `kernel/crates/.../file.rs`) instead of local filesystem Markdown links. For Rust workspaces, run targeted `cargo test -p <crate> --lib <filter>` and allow up to 5 minutes for compilation without aborting early. Always append `Co-Authored-By: Aegis OS <aegisos@orioncrea.com>` to every git commit message."
                        )
                    };
                    let cli_timeout_secs = if is_code_or_pr_task { 600u64 } else { 300u64 };
                    if agy_completed.is_none() {
                        for harness_spec in candidate_harnesses {
                            use crate::chal::InferenceDriver;
                            use futures_util::StreamExt;
                            let _flight_guard =
                                crate::chal::drivers::cli_harness::acquire_harness_flight(
                                    &harness_spec.id,
                                );
                            let driver = crate::chal::drivers::cli_harness::CliHarnessDriver::new(
                                harness_spec.clone(),
                            )
                            .with_working_dir(effective_cli_dir.clone())
                            .with_primary_workspace_dir(workspace_dir.clone());
                            let msgs = vec![
                                crate::chal::ChatMessage {
                                    role: crate::chal::ChatRole::System,
                                    content: Some(cli_system_prompt.clone()),
                                    ..Default::default()
                                },
                                crate::chal::ChatMessage {
                                    role: crate::chal::ChatRole::User,
                                    content: Some(effective_task.clone()),
                                    ..Default::default()
                                },
                            ];
                            let run_res = tokio::time::timeout(
                                std::time::Duration::from_secs(cli_timeout_secs),
                                async {
                                    let mut stream =
                                        driver.generate_stream(msgs, None, None).await?;
                                    let mut acc = String::new();
                                    while let Some(chunk) = stream.next().await {
                                        if let Ok(text) = chunk {
                                            acc.push_str(&text);
                                        }
                                    }
                                    Ok::<String, crate::chal::SystemError>(acc)
                                },
                            )
                            .await;
                            match run_res {
                                Ok(Ok(out)) if !out.trim().is_empty() => {
                                    info!(
                                        "[{}][QA-V3-12] Completado vía CLI Harness '{}' ({} chars)",
                                        role_label,
                                        harness_spec.id,
                                        out.len()
                                    );
                                    let mut final_out = out;
                                    if is_code_or_pr_task {
                                        if let (Some(ref settings), Some(ref dir)) =
                                            (&workspace_settings, &effective_cli_dir)
                                        {
                                            if let Some(note) =
                                                Self::maybe_publish_cli_changes_as_pr(
                                                    settings,
                                                    dir,
                                                    &task_description,
                                                    &final_out,
                                                    &node_tenant_id,
                                                    node_session_key.as_deref(),
                                                )
                                                .await
                                            {
                                                final_out.push_str(&note);
                                            }
                                        }
                                    }
                                    agy_completed = Some((
                                        final_out,
                                        format!("cli-harness:{}", harness_spec.id),
                                    ));
                                    break;
                                }
                                Ok(Ok(_)) => {
                                    warn!(
                                    "[{}][QA-V3-12] CLI Harness '{}' devolvió salida vacía, probando siguiente harness...",
                                    role_label, harness_spec.id
                                );
                                }
                                Ok(Err(e)) => {
                                    warn!(
                                    "[{}][QA-V3-12] CLI Harness '{}' falló ({}), probando siguiente harness...",
                                    role_label, harness_spec.id, e
                                );
                                }
                                Err(_) => {
                                    warn!(
                                    "[{}][QA-V3-12] CLI Harness '{}' superó el timeout ({cli_timeout_secs}s), probando siguiente harness...",
                                    role_label, harness_spec.id
                                );
                                }
                            }
                        }
                    }

                    // CORE-384: Si AntigravityRunner está activo y no resolvió un CLI harness, delegar al SDK
                    if agy_completed.is_none() && agy_runner.is_enabled() {
                        let orch_opt = hal.agent_orchestrator.read().await.clone();
                        let scoped_agy_session = if !node_tenant_id.trim().is_empty() {
                            format!("{}:{}", node_tenant_id.trim(), project_id_for_agy)
                        } else {
                            project_id_for_agy.clone()
                        };
                        match agy_runner
                            .dispatch_turn(
                                &scoped_agy_session,
                                &system_prompt,
                                &effective_task,
                                |desc| {
                                    if let Some(ref orch) = orch_opt {
                                        orch.emit_event(AgentEvent::Activity {
                                            agent_id,
                                            description: desc,
                                        });
                                    }
                                },
                            )
                            .await
                        {
                            Ok(agy_text) => {
                                info!(
                                    "[{}][CORE-384] Completado vía Google Antigravity SDK ({} chars)",
                                    role_label,
                                    agy_text.len()
                                );
                                agy_completed =
                                    Some((agy_text, "google-antigravity-sdk".to_string()));
                            }
                            Err(agy_err) => {
                                warn!(
                                    "[{}][CORE-384] Antigravity SDK falló ({}), intentando fallback CMR...",
                                    role_label, agy_err
                                );
                            }
                        }
                    }

                    let (response, model_id_for_meta) = if let Some(done) = agy_completed {
                        done
                    } else {
                        // CORE-208: CMR per-agent — usa task_type + model_preference del nodo
                        let routing_result = {
                            let r = router.read().await;
                            let mut mock_pcb = crate::pcb::PCB::new(
                                format!("agent_{}", agent_id),
                                5,
                                task_description.clone(),
                            );
                            mock_pcb.task_type = task_type;
                            mock_pcb.model_pref = model_preference;
                            mock_pcb.agent_id = Some(agent_id);
                            if !node_tenant_id.is_empty() {
                                mock_pcb.tenant_id = Some(node_tenant_id.clone());
                            }
                            r.decide(&mock_pcb).await
                        };

                        let decision = match routing_result {
                            Ok(d) => {
                                info!(
                                    "[{}][CORE-208] → modelo: {} (task: {:?}, pref: {:?})",
                                    role_label, d.model_id, task_type, model_preference
                                );
                                d
                            }
                            Err(e) => {
                                warn!("[{}] CMR routing failed: {}", role_label, e);
                                Self::fail_agent(agent_id, &e.to_string(), &tree, &parent_tx, &hal)
                                    .await;
                                return;
                            }
                        };

                        let mut messages = vec![crate::chal::ChatMessage {
                            role: crate::chal::ChatRole::System,
                            content: Some(system_prompt),
                            ..Default::default()
                        }];
                        if !child_reports_text.is_empty() {
                            messages.push(crate::chal::ChatMessage {
                                role: crate::chal::ChatRole::System,
                                content: Some(format!(
                                    "[REPORTES DE SUBAGENTES]\n{}",
                                    child_reports_text
                                )),
                                ..Default::default()
                            });
                        }
                        messages.push(crate::chal::ChatMessage {
                            role: crate::chal::ChatRole::User,
                            content: Some(task_description.clone()),
                            ..Default::default()
                        });

                        let tools = {
                            let t = tree.read().await;
                            t.get(&agent_id).and_then(|n| {
                                let provider = ProviderKind::from_string(&decision.provider);
                                let defs = ToolRegistry::tools_for(&n.role, &provider);
                                if defs.is_empty() {
                                    None
                                } else {
                                    Some(defs)
                                }
                            })
                        };

                        let (text_tx, mut text_rx) = tokio::sync::mpsc::unbounded_channel::<
                            Result<String, crate::chal::ExecutionError>,
                        >();
                        let hal_clone = Arc::clone(&hal);
                        let model_id = decision.model_id.clone();

                        let collect_task = tokio::spawn(async move {
                            let mut full = String::new();
                            while let Some(Ok(token)) = text_rx.recv().await {
                                if token.starts_with("__TOOL_CALL__")
                                    || token.starts_with("__WARNING__")
                                {
                                    continue;
                                }
                                full.push_str(&token);
                            }
                            full
                        });

                        if let Err(e) = hal_clone
                            .execute_agent_loop(decision, messages, tools, text_tx, agent_id)
                            .await
                        {
                            warn!("[{}] LLM execution failed: {}", role_label, e);
                            Self::fail_agent(agent_id, &e.to_string(), &tree, &parent_tx, &hal)
                                .await;
                            return;
                        }

                        (collect_task.await.unwrap_or_default(), model_id)
                    };

                    // CORE-FIX: Si el LLM llamó la tool `report` con status=error|blocked,
                    // el handler en chal::execute_tool_call_internal ya invocó
                    // orchestrator.handle_tool_call(Report{...}), que setea el state
                    // (Complete/Failed) y el last_report en el nodo. NO sobrescribir.
                    // Solo asumimos Complete en el happy path (LLM terminó sin tool report).
                    let sanitized_response = sanitize_agent_report(&response);
                    let (final_state, terminal_report) = {
                        let mut t = tree.write().await;
                        if let Some(n) = t.get_mut(&agent_id) {
                            let already_terminal =
                                matches!(n.state, AgentState::Complete | AgentState::Failed { .. });
                            if !already_terminal {
                                n.set_state(AgentState::Complete);
                            }
                            if n.last_report.is_none() && !sanitized_response.is_empty() {
                                n.set_last_report(sanitized_response.clone());
                            }
                            (
                                n.state.clone(),
                                n.last_report
                                    .as_deref()
                                    .map(sanitize_agent_report)
                                    .unwrap_or_default(),
                            )
                        } else {
                            (AgentState::Complete, sanitized_response.clone())
                        }
                    };

                    // CORE-268: emitir SupervisorCompleted para supervisores
                    {
                        let is_supervisor = matches!(
                            tree.read().await.get(&agent_id).map(|n| &n.role),
                            Some(
                                AgentRole::ProjectSupervisor { .. } | AgentRole::Supervisor { .. }
                            )
                        );
                        if is_supervisor {
                            let project_name = tree
                                .read()
                                .await
                                .get(&agent_id)
                                .map(|n| n.project_id.clone())
                                .unwrap_or_default();
                            let orch_opt = hal.agent_orchestrator.read().await.clone();
                            if let Some(orch) = orch_opt {
                                orch.emit_event(AgentEvent::SupervisorCompleted {
                                    agent_id,
                                    project_name,
                                    summary: terminal_report.clone(),
                                });
                            }
                        }
                    }

                    // Map AgentState → ReportStatus para que el padre se entere
                    // si el hijo falló (antes era siempre Success aunque la tool
                    // report dijera "blocked" o "error" — bug que ocultaba fallas).
                    let report_status = match &final_state {
                        AgentState::Failed { reason } => ReportStatus::Failure {
                            reason: reason.clone(),
                        },
                        _ => ReportStatus::Success,
                    };

                    if let Some(ref ptx) = parent_tx {
                        let report = AgentMessage::Report {
                            from: agent_id,
                            result: AgentResult {
                                agent_id,
                                role_description: role_label.clone(),
                                summary: terminal_report,
                                artifacts: Vec::new(),
                                metadata: serde_json::json!({ "model_used": model_id_for_meta }),
                            },
                            status: report_status,
                        };
                        if let Err(e) = ptx.send(report).await {
                            error!("[{}] Failed to report to parent: {}", role_label, e);
                        }
                    } else {
                        // CORE-288: ProjectSupervisor (sin padre) debe terminar su loop tras Complete
                        // para evitar loops de reportes huérfanos o síntesis recursivas redundantes.
                        // El ChatAgent lo reactivará o creará uno nuevo haciendo el restore correspondiente.
                        channels.write().await.remove(&agent_id);
                        break;
                    }
                }

                AgentMessage::Report {
                    from,
                    result,
                    status,
                } => {
                    info!("[{}] Report from child {}: {:?}", role_label, from, status);
                    {
                        let mut t = tree.write().await;
                        if let Some(n) = t.get_mut(&agent_id) {
                            n.set_last_report(result.summary.clone());
                        }
                    }

                    // Verificar si todos los hijos completaron
                    let all_done = {
                        let t = tree.read().await;
                        t.get(&agent_id)
                            .map(|n| {
                                n.children.iter().all(|cid| {
                                    t.get(cid)
                                        .map(|c| {
                                            matches!(
                                                c.state,
                                                AgentState::Complete | AgentState::Failed { .. }
                                            )
                                        })
                                        .unwrap_or(true)
                                })
                            })
                            .unwrap_or(false)
                    };

                    // CORE-288: solo sintetizar UNA vez — marcar antes de enviar
                    if all_done && !synthesis_done {
                        synthesis_done = true;

                        let child_results = {
                            let t = tree.read().await;
                            t.get(&agent_id)
                                .map(|n| {
                                    n.children
                                        .iter()
                                        .filter_map(|cid| t.get(cid))
                                        .map(|c| AgentResult {
                                            agent_id: c.agent_id,
                                            role_description: c.role.display_name().to_string(),
                                            summary: c.last_report.clone().unwrap_or_default(),
                                            artifacts: Vec::new(),
                                            metadata: serde_json::Value::Null,
                                        })
                                        .collect::<Vec<_>>()
                                })
                                .unwrap_or_else(|| vec![result])
                        };

                        let synth = AgentMessage::Dispatch {
                            task_description: "Synthesize all child reports.".to_string(),
                            context: AgentContext {
                                child_reports: child_results,
                                relevant_files: Vec::new(),
                                memory_snippets: Vec::new(),
                                token_budget: 4096,
                            },
                            reply_to: agent_id,
                            deadline_ms: None,
                        };
                        let self_tx = { channels.read().await.get(&agent_id).cloned() };
                        if let Some(stx) = self_tx {
                            let _ = stx.send(synth).await;
                        }
                    }
                    // Si all_done && synthesis_done → ignorar silenciosamente
                }

                // Query: responder con información sin generar trabajo (ADR-CAA-003)
                AgentMessage::Query {
                    question,
                    context_hint,
                    reply_to,
                    query_id,
                } => {
                    let q_preview: String = question.chars().take(60).collect();
                    info!("[{}] Query received: {}", role_label, q_preview);

                    // Si tiene hijos, delegar al hijo más adecuado según context_hint
                    let children = {
                        let t = tree.read().await;
                        t.children(&agent_id)
                            .iter()
                            .map(|n| (n.agent_id, n.role.display_name().to_string()))
                            .collect::<Vec<_>>()
                    };

                    if children.is_empty() {
                        // Nodo hoja: responder directamente con last_report o indicación
                        let answer = {
                            let t = tree.read().await;
                            t.get(&agent_id)
                                .and_then(|n| n.last_report.clone())
                                .unwrap_or_else(|| {
                                    format!("Sin información disponible sobre: {}", question)
                                })
                        };
                        let reply = AgentMessage::QueryReply {
                            answer,
                            query_id,
                            from: agent_id,
                        };
                        let reply_tx = { channels.read().await.get(&reply_to).cloned() };
                        if let Some(tx) = reply_tx {
                            let _ = tx.send(reply).await;
                        }
                    } else {
                        // Delegar al primer hijo relevante (o al que coincide con context_hint)
                        let target = context_hint
                            .as_deref()
                            .and_then(|hint| {
                                children
                                    .iter()
                                    .find(|(_, name)| {
                                        name.to_lowercase().contains(&hint.to_lowercase())
                                    })
                                    .map(|(id, _)| *id)
                            })
                            .unwrap_or(children[0].0);

                        let fwd = AgentMessage::Query {
                            question,
                            context_hint,
                            reply_to: agent_id, // las respuestas suben a este nodo
                            query_id,
                        };
                        let target_tx = { channels.read().await.get(&target).cloned() };
                        if let Some(tx) = target_tx {
                            let _ = tx.send(fwd).await;
                        }
                    }
                }

                // QueryReply: condensar y reenviar hacia arriba (ADR-CAA-011)
                AgentMessage::QueryReply {
                    answer,
                    query_id,
                    from: _,
                } => {
                    info!(
                        "[{}] QueryReply for query {}: condensing.",
                        role_label, query_id
                    );
                    // Condensar — en producción el LLM resumen; aquí pasamos tal cual hacia arriba
                    if let Some(ref ptx) = parent_tx {
                        let condensed = AgentMessage::QueryReply {
                            answer,
                            query_id,
                            from: agent_id,
                        };
                        let _ = ptx.send(condensed).await;
                    }
                }

                AgentMessage::Cancel { reason } => {
                    warn!("[{}] Cancelled: {}", role_label, reason);
                    {
                        let mut t = tree.write().await;
                        if let Some(n) = t.get_mut(&agent_id) {
                            n.set_state(AgentState::Failed { reason });
                        }
                    }
                    let mut ch = channels.write().await;
                    ch.remove(&agent_id);
                    return;
                }
            }
        }
    }

    async fn maybe_publish_cli_changes_as_pr(
        settings: &crate::workspace::config::WorkspaceSettings,
        workspace_dir: &std::path::Path,
        task_description: &str,
        cli_summary: &str,
        tenant_id: &str,
        session_key: Option<&str>,
    ) -> Option<String> {
        let allow_auto_merge = !task_forbids_merge(task_description)
            && (settings.pr_merge_mode == crate::workspace::config::MergeMode::Automatic
                || task_requests_merge(task_description));
        let meta = PrPublishMetadata::default();
        let (msg, _url) = publish_worktree_changes_as_pr(
            settings,
            workspace_dir,
            task_description,
            cli_summary,
            &meta,
            allow_auto_merge,
            tenant_id,
            session_key,
        )
        .await;
        msg
    }
}

#[derive(Debug, Clone, Default)]
pub(super) struct PrPublishMetadata {
    pub pr_title: Option<String>,
    pub plan_summary: Option<String>,
    pub verify_commands: Vec<String>,
    pub review_approved: bool,
}

fn build_pr_title(meta: &PrPublishMetadata, task_description: &str) -> String {
    if let Some(ref raw) = meta.pr_title {
        let cleaned = raw
            .lines()
            .next()
            .unwrap_or("")
            .trim()
            .trim_start_matches('#')
            .trim();
        if !cleaned.is_empty() {
            return cleaned.chars().take(72).collect();
        }
    }
    let fallback = task_description
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with('#') && !line.starts_with("[AEGIS_"))
        .unwrap_or("automated update");
    let short: String = fallback.chars().take(66).collect();
    format!("feat: {short}")
}

fn build_pr_body(
    branch: &str,
    meta: &PrPublishMetadata,
    diff_stat: &str,
    cli_summary: &str,
) -> String {
    let summary_text = meta
        .plan_summary
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Automated change generated by Aegis OS agent.");

    let changes_block = if diff_stat.trim().is_empty() {
        "See commit diff.".to_string()
    } else {
        format!("```text\n{}\n```", diff_stat.trim())
    };

    let mut verify_lines: Vec<String> = meta
        .verify_commands
        .iter()
        .map(|cmd| format!("- ✅ `{cmd}`"))
        .collect();
    if meta.review_approved {
        verify_lines.push("- ✅ Cross-Model Adversarial Review approved".to_string());
    }
    let verify_block = if verify_lines.is_empty() {
        "- Pending GitHub Actions CI checks".to_string()
    } else {
        verify_lines.join("\n")
    };

    let summary_excerpt: String = cli_summary.chars().take(1800).collect();
    format!(
        "## Summary\n{summary_text}\n\nBranch: `{branch}`\n\n## Changes\n{changes_block}\n\n## Verification\n{verify_block}\n\n## Agent Notes\n{summary_excerpt}\n"
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn publish_worktree_changes_as_pr(
    settings: &crate::workspace::config::WorkspaceSettings,
    workspace_dir: &std::path::Path,
    task_description: &str,
    cli_summary: &str,
    meta: &PrPublishMetadata,
    allow_auto_merge: bool,
    tenant_id: &str,
    session_key: Option<&str>,
) -> (Option<String>, Option<String>) {
    let status = run_git_stdout(workspace_dir, &["status", "--short"])
        .await
        .unwrap_or_default();
    let Some(branch_raw) =
        run_git_stdout(workspace_dir, &["rev-parse", "--abbrev-ref", "HEAD"]).await
    else {
        return (None, None);
    };
    let mut branch = branch_raw.trim().to_string();
    let is_dirty = !status.trim().is_empty();
    let ahead_count =
        match run_git_stdout(workspace_dir, &["rev-list", "--count", "origin/main..HEAD"]).await {
            Some(s) => s.trim().parse::<u64>().unwrap_or(0),
            None => run_git_stdout(workspace_dir, &["rev-list", "--count", "main..HEAD"])
                .await
                .and_then(|s| s.trim().parse::<u64>().ok())
                .unwrap_or(0),
        };
    let has_commits_ahead = ahead_count > 0;

    if !is_dirty
        && (!has_commits_ahead || crate::git::bridge::GitHubBridge::is_protected_branch(&branch))
    {
        return (None, None);
    }

    let short_ts = chrono::Utc::now().format("%Y%m%d%H%M%S");
    let slug: String = task_description
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .split('-')
        .filter(|s| !s.is_empty())
        .take(5)
        .collect::<Vec<_>>()
        .join("-");
    let slug = if slug.is_empty() {
        "agent-update".to_string()
    } else {
        slug
    };

    let commit_sha = if is_dirty {
        if crate::git::bridge::GitHubBridge::is_protected_branch(&branch) {
            let new_branch = format!("aegis/{slug}-{short_ts}");
            let checkout = tokio::process::Command::new("git")
                .args(["checkout", "-b", &new_branch])
                .current_dir(workspace_dir)
                .status()
                .await;
            if !checkout.is_ok_and(|s| s.success()) {
                return (
                    Some(
                        "\n\n---\n⚠️ Aegis detectó cambios locales en `main`, pero no pudo crear la rama para publicarlos."
                            .to_string(),
                    ),
                    None,
                );
            }
            branch = new_branch;
        }
        let msg = build_pr_title(meta, task_description);
        match crate::git::bridge::GitHubBridge::commit_local(workspace_dir, &[], &msg).await {
            Ok(sha) => sha,
            Err(e) => {
                warn!("Auto-commit after CLI harness failed: {e}");
                return (
                    Some(format!(
                        "\n\n---\n⚠️ Aegis no pudo commitear los cambios locales en `{branch}`: {e}"
                    )),
                    None,
                );
            }
        }
    } else {
        run_git_stdout(workspace_dir, &["rev-parse", "HEAD"])
            .await
            .unwrap_or_default()
            .trim()
            .to_string()
    };

    let bridge_opt = crate::git::bridge::GitHubBridge::new(settings).ok();
    let push_res = match bridge_opt.as_ref() {
        Some(bridge) => bridge.push(&branch).await,
        None => crate::git::bridge::GitHubBridge::push_local_origin(workspace_dir, &branch).await,
    };
    if let Err(e) = push_res {
        warn!("Auto-push after CLI harness failed: {e}");
        return (
            Some(format!(
                "\n\n---\n⚠️ Cambios commiteados en `{branch}` con `Co-Authored-By: Aegis OS`, pero falló el push a GitHub: {e}"
            )),
            None,
        );
    }

    let short_sha: String = commit_sha.chars().take(7).collect();
    let title = build_pr_title(meta, task_description);
    let diff_stat =
        match run_git_stdout(workspace_dir, &["diff", "--stat", "origin/main...HEAD"]).await {
            Some(s) if !s.trim().is_empty() => s,
            _ => run_git_stdout(workspace_dir, &["diff", "--stat", "main...HEAD"])
                .await
                .unwrap_or_default(),
        };
    let body = build_pr_body(&branch, meta, &diff_stat, cli_summary);

    if let Some(bridge) = bridge_opt {
        return match bridge.create_pr(&title, &body, &branch, "main").await {
            Ok(pr) => {
                let pr_url = pr.url.clone();
                if !tenant_id.is_empty() {
                    if let Some(sk) = session_key.map(str::trim).filter(|k| !k.is_empty()) {
                        if let Ok(reg_bridge) = crate::git::bridge::GitHubBridge::new(settings) {
                            let (ws_tx, _) = tokio::sync::broadcast::channel(4);
                            let mgr =
                                crate::pr_manager::PrManager::new(Arc::new(reg_bridge), ws_tx);
                            let mode = if allow_auto_merge {
                                crate::workspace::config::MergeMode::Automatic
                            } else {
                                crate::workspace::config::MergeMode::Manual
                            };
                            match mgr.register_pr(tenant_id, sk, &pr, mode, true) {
                                Ok(()) => {
                                    tracing::info!(
                                        tenant = %tenant_id,
                                        pr = pr.number,
                                        "Registered PR in PrManager for CI monitoring"
                                    );
                                }
                                Err(e) => {
                                    warn!(
                                        tenant = %tenant_id,
                                        pr = pr.number,
                                        "Failed to register PR in PrManager: {e}"
                                    );
                                }
                            }
                            if let Err(e) = mgr.update_status(
                                tenant_id,
                                sk,
                                pr.number,
                                &crate::pr_manager::PrStatus::CiRunning,
                            ) {
                                warn!(
                                    tenant = %tenant_id,
                                    pr = pr.number,
                                    "Failed to mark PR as CiRunning: {e}"
                                );
                            }
                        }
                    }
                }
                let mut msg = format!(
                    "\n\n---\n✅ **Pull Request creado por Aegis:** [#{}]({}) (rama `{branch}`, commit `{short_sha}`)",
                    pr.number, pr.url
                );
                if allow_auto_merge {
                    msg.push_str(
                        "\n🔄 **Monitoreo de CI activo:** si falla, Aegis lo repara automáticamente; cuando pase en verde, se mergeará a `main` (squash).",
                    );
                } else {
                    msg.push_str("\nℹ️ PR abierto en modo **merge manual**.");
                }
                (Some(msg), Some(pr_url))
            }
            Err(e) => {
                warn!("Auto-create PR via API failed: {e}");
                (
                    Some(format!(
                        "\n\n---\n⚠️ Rama `{branch}` pusheada a GitHub, pero falló la creación del PR: {e}"
                    )),
                    None,
                )
            }
        };
    }

    match crate::git::bridge::GitHubBridge::create_pr_via_gh(
        workspace_dir,
        &title,
        &body,
        &branch,
        "main",
    )
    .await
    {
        Ok(pr_url) => {
            let mut msg = format!(
                "\n\n---\n✅ **Pull Request creado por Aegis (gh):** {pr_url} (rama `{branch}`, commit `{short_sha}`)"
            );
            if allow_auto_merge {
                msg.push_str(
                    "\nℹ️ Para monitorear el CI y auto-mergear desde el daemon, configurá `github_token` o iniciá sesión con `gh auth login`.",
                );
            }
            (Some(msg), Some(pr_url))
        }
        Err(e) => {
            warn!("Auto-create PR via gh failed: {e}");
            let repo_label = settings.github_repo.as_deref().unwrap_or("");
            if !repo_label.is_empty() {
                let compare_url = crate::git::bridge::GitHubBridge::build_compare_pr_url(
                    repo_label, "main", &branch, &title, &body,
                );
                (
                    Some(format!(
                        "\n\n---\n✅ Rama `{branch}` (commit `{short_sha}`) pusheada con `Co-Authored-By: Aegis OS`.\nAbrí el PR con título y descripción pre-cargados en 1 clic: {compare_url}"
                    )),
                    Some(compare_url),
                )
            } else {
                (
                    Some(format!(
                        "\n\n---\n✅ Rama `{branch}` (commit `{short_sha}`) pusheada con `Co-Authored-By: Aegis OS`. No se pudo invocar `gh pr create`: {e}"
                    )),
                    None,
                )
            }
        }
    }
}

pub(super) fn extract_ci_fix_pr_marker(task: &str) -> (String, Option<(u64, String)>) {
    const PREFIX: &str = "[AEGIS_CI_FIX_PR:";
    let Some(start) = task.find(PREFIX) else {
        return (task.to_string(), None);
    };
    let after = &task[start + PREFIX.len()..];
    let Some(end_rel) = after.find(']') else {
        return (task.to_string(), None);
    };
    let raw_payload = after[..end_rel].trim();
    let cleaned = format!("{}{}", &task[..start], &after[end_rel + 1..])
        .trim()
        .to_string();
    let Some((num_raw, branch_raw)) = raw_payload.split_once(':') else {
        return (cleaned, None);
    };
    let Ok(pr_number) = num_raw.trim().parse::<u64>() else {
        return (cleaned, None);
    };
    let branch = branch_raw.trim();
    let safe_ref_chars = branch
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'/' | b'-'));
    let valid = pr_number > 0
        && !branch.is_empty()
        && !branch.starts_with('-')
        && !branch.contains("..")
        && safe_ref_chars
        && !crate::git::bridge::GitHubBridge::is_protected_branch(branch);
    (cleaned, valid.then(|| (pr_number, branch.to_string())))
}

pub(super) fn task_forbids_merge(task_description: &str) -> bool {
    let lower = task_description.to_lowercase();
    [
        "sin mergear",
        "no mergear",
        "no merges",
        "no hagas merge",
        "do not merge",
        "don't merge",
        "no auto-merge",
        "solo pr",
        "solo abrir pr",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

pub(super) fn extract_verify_branch_marker(task: &str) -> (String, Option<String>) {
    const PREFIX: &str = "[AEGIS_VERIFY_BRANCH:";
    let Some(start) = task.find(PREFIX) else {
        return (task.to_string(), None);
    };
    let after = &task[start + PREFIX.len()..];
    let Some(end_rel) = after.find(']') else {
        return (task.to_string(), None);
    };
    let raw_branch = after[..end_rel].trim();
    let cleaned = format!("{}{}", &task[..start], &after[end_rel + 1..])
        .trim()
        .to_string();
    let safe_ref_chars = raw_branch
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'/' | b'-'));
    let valid_branch = (!raw_branch.is_empty()
        && !raw_branch.starts_with('-')
        && !raw_branch.contains("..")
        && safe_ref_chars
        && !crate::git::bridge::GitHubBridge::is_protected_branch(raw_branch))
    .then(|| raw_branch.to_string());
    (cleaned, valid_branch)
}

pub(super) fn task_requests_merge(task_description: &str) -> bool {
    let lower = task_description.to_lowercase();
    [
        "merge",
        "mergea",
        "mergeá",
        "mergie",
        "mergiá",
        "fusiona",
        "fusioná",
        "a main",
        "into main",
        "to main",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

pub(super) fn task_requests_pr(task_description: &str) -> bool {
    let lower = task_description.to_lowercase();
    lower.contains("pull request")
        || lower
            .split(|c: char| !c.is_alphanumeric())
            .any(|w| w == "pr")
}

pub(super) async fn run_git_stdout(
    workspace_dir: &std::path::Path,
    args: &[&str],
) -> Option<String> {
    let out = tokio::process::Command::new("git")
        .args(args)
        .current_dir(workspace_dir)
        .output()
        .await
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).to_string())
}

/// Strips internal protocol markers (`__TOOL_CALL__{...}`, `__WARNING__{...}`,
/// or underscore-less variants) including nested JSON objects before persisting
/// or showing an agent report to users.
pub(crate) fn sanitize_agent_report(raw: &str) -> String {
    const MARKERS: &[&str] = &["__TOOL_CALL__", "__WARNING__", "TOOL_CALL", "WARNING"];
    let mut out = String::with_capacity(raw.len());
    let mut idx = 0;

    while idx < raw.len() {
        let slice = &raw[idx..];
        let matched = MARKERS.iter().find_map(|marker| {
            let after_marker = slice.strip_prefix(marker)?;
            let trimmed_ws = after_marker.trim_start();
            if trimmed_ws.starts_with('{') {
                let ws_len = after_marker.len() - trimmed_ws.len();
                Some(marker.len() + ws_len)
            } else {
                None
            }
        });

        if let Some(brace_offset) = matched {
            let brace_start = idx + brace_offset;
            let bytes = raw.as_bytes();
            let mut depth = 0usize;
            let mut in_string = false;
            let mut escaped = false;
            let mut end = None;
            let mut pos = brace_start;
            while pos < bytes.len() {
                let b = bytes[pos];
                if in_string {
                    if escaped {
                        escaped = false;
                    } else if b == b'\\' {
                        escaped = true;
                    } else if b == b'"' {
                        in_string = false;
                    }
                } else if b == b'"' {
                    in_string = true;
                } else if b == b'{' {
                    depth += 1;
                } else if b == b'}' {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        end = Some(pos + 1);
                        break;
                    }
                }
                pos += 1;
            }
            match end {
                Some(next_idx) => {
                    idx = next_idx;
                    continue;
                }
                None => break,
            }
        }

        if let Some(ch) = slice.chars().next() {
            out.push(ch);
            idx += ch.len_utf8();
        } else {
            break;
        }
    }

    let mut collapsed = String::with_capacity(out.len());
    let mut prev_blank_lines = 0usize;
    for line in out.lines() {
        let line_clean = line
            .split([' ', '\t'])
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        if line_clean.is_empty() {
            prev_blank_lines += 1;
            if prev_blank_lines <= 1 && !collapsed.is_empty() {
                collapsed.push('\n');
            }
        } else {
            prev_blank_lines = 0;
            if !collapsed.is_empty() {
                collapsed.push('\n');
            }
            collapsed.push_str(&line_clean);
        }
    }
    collapsed.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::{
        build_pr_body, build_pr_title, extract_ci_fix_pr_marker, sanitize_agent_report,
        task_forbids_merge, task_requests_merge, PrPublishMetadata,
    };

    #[test]
    fn sanitize_agent_report_strips_nested_protocol_tokens_and_preserves_markdown() {
        let raw = concat!(
            "__TOOL_CALL__{\"arguments\":{\"path\":\"a/b.rs\",\"nested\":{\"k\":\"v}\"}},\"id\":\"1\",\"name\":\"read_file\"}",
            "TOOL_CALL{\"arguments\":{\"offset\":1},\"id\":\"2\",\"name\":\"list_files\"}",
            "## Resumen\n\nSe agregó el test unitario.\n",
            "__WARNING__{\"category\":\"agent_loop_guard\",\"reason\":\"empty_final_reply\"}",
            "No pude generar una respuesta final válida."
        );
        let cleaned = sanitize_agent_report(raw);
        assert!(!cleaned.contains("TOOL_CALL"));
        assert!(!cleaned.contains("WARNING"));
        assert!(!cleaned.contains("empty_final_reply"));
        assert!(cleaned.contains("## Resumen"));
        assert!(cleaned.contains("Se agregó el test unitario."));
        assert!(cleaned.contains("No pude generar una respuesta final válida."));
    }

    #[test]
    fn task_requests_merge_detects_spanish_and_english_merge_intents() {
        assert!(task_requests_merge("abrí el PR y mergealo a main"));
        assert!(task_requests_merge("open PR and merge into main"));
        assert!(task_requests_merge("publicá el PR y fusionalo"));
        assert!(!task_requests_merge("agregá un test unitario en bridge.rs"));
    }

    #[test]
    fn extract_ci_fix_pr_marker_validates_number_and_branch() {
        let (cleaned, parsed) =
            extract_ci_fix_pr_marker("[AEGIS_CI_FIX_PR:42:aegis/fix-ci-abc]\nFix clippy warning");
        assert_eq!(cleaned, "Fix clippy warning");
        assert_eq!(parsed, Some((42, "aegis/fix-ci-abc".to_string())));

        let (_, protected) = extract_ci_fix_pr_marker("[AEGIS_CI_FIX_PR:7:main]\nNope");
        assert_eq!(protected, None);

        let (_, invalid_num) = extract_ci_fix_pr_marker("[AEGIS_CI_FIX_PR:0:aegis/x]\nNope");
        assert_eq!(invalid_num, None);
    }

    #[test]
    fn task_forbids_merge_detects_opt_outs() {
        assert!(task_forbids_merge("abrí el PR sin mergear"));
        assert!(task_forbids_merge("open PR but do not merge"));
        assert!(task_forbids_merge("solo PR por ahora"));
        assert!(!task_forbids_merge("agregá un endpoint de salud"));
    }

    #[test]
    fn pr_title_and_body_include_metadata_and_verification() {
        let meta = PrPublishMetadata {
            pr_title: Some("# fix(ci): repair clippy warning\nsecond line".to_string()),
            plan_summary: Some("Resolves unused import warning in ank-core.".to_string()),
            verify_commands: vec!["cargo fmt --all -- --check".to_string()],
            review_approved: true,
        };
        assert_eq!(
            build_pr_title(&meta, "ignored"),
            "fix(ci): repair clippy warning"
        );
        let body = build_pr_body(
            "aegis/fix-ci",
            &meta,
            "file.rs | 2 +-",
            "Done fixing clippy.",
        );
        assert!(body.contains("## Summary"));
        assert!(body.contains("Resolves unused import warning"));
        assert!(body.contains("`cargo fmt --all -- --check`"));
        assert!(body.contains("Cross-Model Adversarial Review approved"));
        assert!(body.contains("file.rs | 2 +-"));
    }
}
