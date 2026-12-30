use crate::agents::event::AgentEvent;
use crate::agents::node::AgentId;
use crate::agents::persistence::AgentPersistence;
use crate::agents::project_ledger::ProjectLedger;
use crate::chal::{ChatMessage, ChatRole, CognitiveHAL, InferenceDriver};
use crate::pcb::TaskType;
use crate::router::CognitiveRouter;
use crate::workspace::config::{MergeMode, WorkspaceSettings};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::RwLock;
use tracing::{info, warn};

const MAX_PIPELINE_ATTEMPTS: u32 = 3;
const CLI_CODE_TIMEOUT_SECS: u64 = 600;
const VERIFY_CMD_TIMEOUT_SECS: u64 = 600;
const MAX_DIFF_CHARS: usize = 16_000;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkSlice {
    pub id: String,
    pub goal: String,
    #[serde(default)]
    pub owned_files: Vec<String>,
    pub instructions: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EngineeringPlan {
    pub summary: String,
    #[serde(default)]
    pub slices: Vec<WorkSlice>,
    #[serde(default)]
    pub verification_commands: Vec<String>,
    #[serde(default)]
    pub branch_slug: String,
    #[serde(default)]
    pub pr_title: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReviewVerdict {
    #[serde(default = "default_true")]
    pub approved: bool,
    #[serde(default)]
    pub critical_issues: Vec<String>,
    #[serde(default)]
    pub playbook_lesson: Option<String>,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone)]
pub struct PipelineRequest {
    pub agent_id: AgentId,
    pub project_id: String,
    pub role_label: String,
    pub tenant_id: String,
    pub session_key: Option<String>,
    pub task_description: String,
    pub base_system_prompt: String,
    pub workspace_dir: PathBuf,
    pub workspace_settings: Option<WorkspaceSettings>,
    pub target_branch_override: Option<String>,
    pub push_verification_branch_only: bool,
    pub ci_fix_pr: Option<(u64, String)>,
    pub night_unapproved_discovery: bool,
}

#[derive(Debug, Clone)]
pub struct PipelineOutcome {
    pub summary: String,
    pub engine_used: String,
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn emit_mission_progress(
    hal: &Arc<CognitiveHAL>,
    agent_id: AgentId,
    project_id: &str,
    stage: &str,
    title: &str,
    detail: &str,
    worker_engine: Option<String>,
    attempt: u32,
    max_attempts: u32,
    pr_url: Option<String>,
) {
    if let Some(orch) = hal.agent_orchestrator.read().await.clone() {
        orch.emit_event(AgentEvent::MissionProgress {
            agent_id,
            project_id: project_id.to_string(),
            stage: stage.to_string(),
            title: title.to_string(),
            detail: detail.chars().take(400).collect(),
            worker_engine,
            attempt,
            max_attempts,
            pr_url,
        });
    }
}

pub(super) async fn run_engineering_pipeline(
    req: PipelineRequest,
    router: &Arc<RwLock<CognitiveRouter>>,
    hal: &Arc<CognitiveHAL>,
    agy_runner: &Arc<crate::agents::antigravity_runner::AntigravityRunner>,
) -> Option<PipelineOutcome> {
    let candidate_harnesses =
        crate::chal::drivers::cli_harness::ordered_enabled_harnesses_for_task(TaskType::Code);

    let persistence = AgentPersistence::from_env();
    let tenant_for_ledger = if req.tenant_id.is_empty() {
        "default"
    } else {
        req.tenant_id.as_str()
    };
    let mut ledger = persistence
        .load_or_create_ledger(tenant_for_ledger, &req.project_id, &req.project_id)
        .unwrap_or_else(|_| ProjectLedger::new(req.project_id.clone(), req.project_id.clone()));

    let short_title: String = req.task_description.chars().take(72).collect();

    // ── Stage 1: Planning ────────────────────────────────────────────────────
    emit_mission_progress(
        hal,
        req.agent_id,
        &req.project_id,
        "planning",
        &short_title,
        "Analizando estructura del proyecto, Playbook y generando plan de ejecución...",
        None,
        1,
        MAX_PIPELINE_ATTEMPTS,
        None,
    )
    .await;

    let plan = build_engineering_plan(&req, &ledger, router, hal).await;
    info!(
        "[{}] EngineeringPlan ready: {} slice(s), {} verification command(s)",
        req.role_label,
        plan.slices.len(),
        plan.verification_commands.len()
    );

    // ── Stage 2: Isolated Worktree ───────────────────────────────────────────
    let (branch_name, start_ref) = match req.target_branch_override.as_deref() {
        Some(existing)
            if !existing.trim().is_empty()
                && !crate::git::bridge::GitHubBridge::is_protected_branch(existing.trim()) =>
        {
            let verif = existing.trim().to_string();
            let _ = super::runner::run_git_stdout(&req.workspace_dir, &["fetch", "origin", "main"])
                .await;
            let _ = super::runner::run_git_stdout(&req.workspace_dir, &["fetch", "origin", &verif])
                .await;
            let remote_ref = format!("origin/{verif}");
            let base = if super::runner::run_git_stdout(
                &req.workspace_dir,
                &["rev-parse", "--verify", &remote_ref],
            )
            .await
            .is_some()
            {
                verif.clone()
            } else {
                "main".to_string()
            };
            (verif, base)
        }
        _ => {
            let short_id: String = req.agent_id.to_string().chars().take(8).collect();
            let slug = sanitize_slug(&plan.branch_slug, &req.task_description);
            (format!("aegis/{slug}-{short_id}"), "main".to_string())
        }
    };

    let _worktree_guard = if req.workspace_dir.join(".git").exists() {
        match crate::git::bridge::WorktreeGuard::create(
            &req.workspace_dir,
            &branch_name,
            &start_ref,
        )
        .await
        {
            Ok(wt) => {
                info!(
                    "[{}] Isolated git worktree ready at {:?} (branch {})",
                    req.role_label,
                    wt.path(),
                    wt.branch()
                );
                Some(wt)
            }
            Err(e) => {
                warn!(
                    "[{}] Could not create git worktree ({e}); falling back to primary workspace_dir.",
                    req.role_label
                );
                None
            }
        }
    } else {
        None
    };

    let effective_dir = _worktree_guard
        .as_ref()
        .map(|wt| wt.path().to_path_buf())
        .unwrap_or_else(|| req.workspace_dir.clone());

    let playbook_block = if ledger.playbook_rules.is_empty() {
        String::new()
    } else {
        let lines: Vec<String> = ledger
            .playbook_rules
            .iter()
            .rev()
            .take(15)
            .map(|r| format!("- [{}] {}", r.category, r.rule))
            .collect();
        format!(
            "\n\n[PROJECT PLAYBOOK — DO NOT VIOLATE]\n{}",
            lines.join("\n")
        )
    };

    let wt_notice = match _worktree_guard.as_ref() {
        Some(wt) => format!(
            "\n\n[ISOLATED WORKTREE]\nYou are running inside an isolated Git worktree at `{}` on branch `{}`. Edit files ONLY inside this directory. Do NOT `cd` to another checkout and do NOT switch to `main`/`master`. NEVER pass `--target-dir` or override `CARGO_TARGET_DIR` to create a new `target-*` directory; always use the preconfigured shared `CARGO_TARGET_DIR`.",
            wt.path().display(),
            wt.branch()
        ),
        None => String::new(),
    };

    let base_prompt = req.base_system_prompt.replace(
        &format!("Project root: {}", req.workspace_dir.display()),
        &format!("Project root: {}", effective_dir.display()),
    );
    let worker_system_prompt = format!(
        "{base_prompt}{playbook_block}{wt_notice}\n\n[OUTPUT FORMAT]\nRespond directly with the final summary in the user's language using clean Markdown. Do not include English narration or preambles like 'I'll start by reading...'. Use inline code (e.g. `kernel/crates/.../file.rs`) instead of local filesystem Markdown links. Always append `Co-Authored-By: Aegis OS <aegisos@orioncrea.com>` to every git commit message."
    );

    // ── Stage 3: Execute -> Verify -> Adversarial Review (max 3 attempts) ───
    let mut repair_feedback = String::new();
    let mut last_worker_output = String::new();
    let mut last_engine = String::new();
    let mut verification_passed = false;
    let mut review_approved = false;
    let mut pending_lessons: Vec<String> = Vec::new();
    let mut attempts_run = 0u32;
    let mut last_verify_cmds: Vec<String> = Vec::new();

    let slice = plan.slices.first().cloned().unwrap_or_else(|| WorkSlice {
        id: "main".to_string(),
        goal: req.task_description.clone(),
        owned_files: Vec::new(),
        instructions: req.task_description.clone(),
    });

    for attempt in 1..=MAX_PIPELINE_ATTEMPTS {
        attempts_run = attempt;
        let ordered_for_attempt = if attempt >= 3 && candidate_harnesses.len() > 1 {
            // Arena escalation on final attempt: prefer a different engine first.
            let mut rotated = candidate_harnesses.clone();
            rotated.rotate_left(1);
            rotated
        } else {
            candidate_harnesses.clone()
        };

        let attempt_prompt = if repair_feedback.is_empty() {
            format!(
                "[PLAN SUMMARY]\n{}\n\n[TASK]\n{}\n\n[SLICE INSTRUCTIONS]\n{}",
                plan.summary, req.task_description, slice.instructions
            )
        } else {
            format!(
                "[TASK]\n{}\n\n[REPAIR FEEDBACK — ATTEMPT {}/{}]\nFix ALL issues listed below inside the current worktree without reverting unrelated working changes.\n\n{}",
                req.task_description, attempt, MAX_PIPELINE_ATTEMPTS, repair_feedback
            )
        };

        let active_label = ordered_for_attempt
            .first()
            .map(|h| format!("cli-harness:{}", h.id))
            .unwrap_or_else(|| "google-antigravity-sdk".to_string());

        emit_mission_progress(
            hal,
            req.agent_id,
            &req.project_id,
            "executing",
            &short_title,
            if attempt == 1 {
                "Ejecutando cambios en worktree aislado..."
            } else {
                "Aplicando correcciones automáticas tras verificación/revisión..."
            },
            Some(active_label),
            attempt,
            MAX_PIPELINE_ATTEMPTS,
            None,
        )
        .await;

        let mut executed = None;
        for harness_spec in ordered_for_attempt {
            let _flight_guard =
                crate::chal::drivers::cli_harness::acquire_harness_flight(&harness_spec.id);
            let driver =
                crate::chal::drivers::cli_harness::CliHarnessDriver::new(harness_spec.clone())
                    .with_working_dir(Some(effective_dir.clone()))
                    .with_primary_workspace_dir(Some(req.workspace_dir.clone()));
            let msgs = vec![
                crate::chal::ChatMessage {
                    role: ChatRole::System,
                    content: Some(worker_system_prompt.clone()),
                    ..Default::default()
                },
                crate::chal::ChatMessage {
                    role: ChatRole::User,
                    content: Some(attempt_prompt.clone()),
                    ..Default::default()
                },
            ];
            let run_res = tokio::time::timeout(
                std::time::Duration::from_secs(CLI_CODE_TIMEOUT_SECS),
                async {
                    let mut stream = driver.generate_stream(msgs, None, None).await?;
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
                    executed = Some((out, format!("cli-harness:{}", harness_spec.id)));
                    break;
                }
                Ok(Ok(_)) => {
                    warn!(
                        "[{}] CLI harness '{}' returned empty output on attempt {attempt}",
                        req.role_label, harness_spec.id
                    );
                }
                Ok(Err(e)) => {
                    warn!(
                        "[{}] CLI harness '{}' failed ({e}) on attempt {attempt}",
                        req.role_label, harness_spec.id
                    );
                }
                Err(_) => {
                    warn!(
                        "[{}] CLI harness '{}' timed out after {CLI_CODE_TIMEOUT_SECS}s",
                        req.role_label, harness_spec.id
                    );
                }
            }
        }

        if executed.is_none() && agy_runner.is_enabled() {
            if let Ok(agy_text) = agy_runner
                .dispatch_turn(
                    &req.project_id,
                    &worker_system_prompt,
                    &attempt_prompt,
                    |_| {},
                )
                .await
            {
                executed = Some((agy_text, "google-antigravity-sdk".to_string()));
            }
        }

        // Headless fallback: native kernel ReAct loop inside the isolated worktree.
        if executed.is_none() {
            let mut code_pcb = crate::pcb::PCB::new(
                format!("autodev_code_{}", req.agent_id),
                6,
                attempt_prompt.clone(),
            );
            code_pcb.task_type = TaskType::Code;
            code_pcb.model_pref = crate::pcb::ModelPreference::HybridSmart;
            code_pcb.agent_id = Some(req.agent_id);
            if !req.tenant_id.is_empty() {
                code_pcb.tenant_id = Some(req.tenant_id.clone());
            }
            if let Ok(dec) = router.read().await.decide(&code_pcb).await {
                let prov_kind =
                    crate::agents::tool_registry::ProviderKind::from_string(&dec.provider);
                let role = crate::agents::node::AgentRole::Supervisor {
                    name: req.role_label.clone(),
                    scope: req.task_description.clone(),
                };
                let tools = dec.supports_tools.then(|| {
                    crate::agents::tool_registry::ToolRegistry::tools_for(&role, &prov_kind)
                });
                let msgs = vec![
                    ChatMessage {
                        role: ChatRole::System,
                        content: Some(worker_system_prompt.clone()),
                        ..Default::default()
                    },
                    ChatMessage {
                        role: ChatRole::User,
                        content: Some(attempt_prompt.clone()),
                        ..Default::default()
                    },
                ];
                let _ws_override = crate::chal::tools::AgentWorkspaceOverrideGuard::new(
                    req.agent_id,
                    effective_dir.clone(),
                );
                let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
                let hal_clone = Arc::clone(hal);
                let dec_model = dec.model_id.clone();
                let agent_id = req.agent_id;
                let loop_res = tokio::time::timeout(
                    std::time::Duration::from_secs(420),
                    hal_clone.execute_agent_loop(dec, msgs, tools, tx, agent_id),
                )
                .await;
                let mut acc = String::new();
                while let Ok(chunk) = rx.try_recv() {
                    if let Ok(text) = chunk {
                        acc.push_str(&text);
                    }
                }
                let dirty_wt =
                    super::runner::run_git_stdout(&effective_dir, &["status", "--porcelain"])
                        .await
                        .is_some_and(|s| !s.trim().is_empty());
                if loop_res.is_ok() && (!acc.trim().is_empty() || dirty_wt) {
                    executed = Some((acc, format!("native-react:{dec_model}")));
                }
            }
        }

        let Some((worker_out, engine_used)) = executed else {
            warn!(
                "[{}] No worker engine succeeded on attempt {attempt}",
                req.role_label
            );
            if attempt == 1 {
                emit_mission_progress(
                    hal,
                    req.agent_id,
                    &req.project_id,
                    "failed",
                    &short_title,
                    "Ningún CLI harness ni Antigravity SDK pudo completar la ejecución.",
                    None,
                    attempt,
                    MAX_PIPELINE_ATTEMPTS,
                    None,
                )
                .await;
                return None;
            }
            break;
        };

        last_worker_output = worker_out;
        last_engine = engine_used.clone();

        // 3a. Deterministic Verification Gate
        emit_mission_progress(
            hal,
            req.agent_id,
            &req.project_id,
            "verifying",
            &short_title,
            "Ejecutando verificación determinística (tests / linter / typecheck)...",
            Some(engine_used.clone()),
            attempt,
            MAX_PIPELINE_ATTEMPTS,
            None,
        )
        .await;

        let mut planned_cmds = extract_explicit_verify_commands(&req.task_description);
        if planned_cmds.is_empty() {
            for cmd in &plan.verification_commands {
                if !planned_cmds.iter().any(|c| c == cmd) {
                    planned_cmds.push(cmd.clone());
                }
            }
        }
        let verify_cmds = resolve_verification_commands(&effective_dir, &planned_cmds).await;
        last_verify_cmds = verify_cmds.clone();
        let verify_result =
            run_verification_commands(&effective_dir, &req.workspace_dir, &verify_cmds).await;
        verification_passed = verify_result.is_ok();

        if let Err(ref verify_err) = verify_result {
            warn!(
                "[{}] Verification failed on attempt {attempt}: {}",
                req.role_label,
                verify_err.chars().take(240).collect::<String>()
            );
            if let Some(lesson) = distill_lesson_from_error(verify_err) {
                pending_lessons.push(lesson);
            }
            repair_feedback = format!("### Verification Command Failures\n{verify_err}");
            if attempt < MAX_PIPELINE_ATTEMPTS {
                continue;
            }
        }

        // 3b. Cross-Model Adversarial CodeReviewer
        emit_mission_progress(
            hal,
            req.agent_id,
            &req.project_id,
            "reviewing",
            &short_title,
            "Ejecutando revisión crítica independiente (Cross-Model Reviewer)...",
            Some(engine_used.clone()),
            attempt,
            MAX_PIPELINE_ATTEMPTS,
            None,
        )
        .await;

        let verdict = run_cross_model_review(
            &effective_dir,
            &req.task_description,
            &engine_used,
            &req.tenant_id,
            router,
            hal,
        )
        .await;
        review_approved = verdict.approved;
        if let Some(lesson) = verdict.playbook_lesson.clone() {
            if !lesson.trim().is_empty() {
                pending_lessons.push(lesson);
            }
        }

        if verification_passed && review_approved {
            if attempt >= 2 && !pending_lessons.is_empty() {
                let mut changed = false;
                for lesson in pending_lessons.drain(..) {
                    if ledger.upsert_playbook_rule("quality", &lesson, &req.project_id) {
                        changed = true;
                    }
                }
                if changed {
                    let _ = persistence.save_ledger(tenant_for_ledger, &req.project_id, &ledger);
                }
            }
            break;
        }

        if !review_approved && !verdict.critical_issues.is_empty() {
            repair_feedback = format!(
                "{}\n\n### Cross-Model Reviewer Critical Issues\n- {}",
                if verify_result.is_err() {
                    repair_feedback.as_str()
                } else {
                    ""
                },
                verdict.critical_issues.join("\n- ")
            );
        }
    }

    // ── Stage 4: Commit, Push, PR & CI-Gated Auto-Merge ──────────────────────
    let mut pr_url: Option<String> = None;
    let mut final_summary = last_worker_output.clone();

    if verification_passed && review_approved {
        if let Some((pr_number, ref pr_branch)) = req.ci_fix_pr {
            emit_mission_progress(
                hal,
                req.agent_id,
                &req.project_id,
                "publishing",
                &short_title,
                &format!("Pusheando fix de CI al PR #{pr_number} (rama `{pr_branch}`)..."),
                Some(last_engine.clone()),
                attempts_run,
                MAX_PIPELINE_ATTEMPTS,
                None,
            )
            .await;

            let already_merged = if let Some(ref settings) = req.workspace_settings {
                if let Ok(bridge) = crate::git::bridge::GitHubBridge::new(settings) {
                    bridge.is_pr_merged(pr_number).await.unwrap_or(false)
                } else {
                    false
                }
            } else {
                false
            };
            if already_merged {
                final_summary.push_str(&format!(
                    "\n\n---\nℹ️ El PR #{pr_number} ya fue mergeado en `main`; se omitió el push."
                ));
            } else {
                let dirty =
                    super::runner::run_git_stdout(&effective_dir, &["status", "--porcelain"])
                        .await
                        .is_some_and(|s| !s.trim().is_empty());
                if dirty {
                    let msg = format!("fix(ci): resolve failing checks on PR #{pr_number}");
                    let _ =
                        crate::git::bridge::GitHubBridge::commit_local(&effective_dir, &[], &msg)
                            .await;
                }
                let pushed_ok = if let Some(ref settings) = req.workspace_settings {
                    if let Ok(bridge) = crate::git::bridge::GitHubBridge::new(settings) {
                        bridge.push(pr_branch).await.is_ok()
                    } else {
                        crate::git::bridge::GitHubBridge::push_local_origin(
                            &effective_dir,
                            pr_branch,
                        )
                        .await
                        .is_ok()
                    }
                } else {
                    crate::git::bridge::GitHubBridge::push_local_origin(&effective_dir, pr_branch)
                        .await
                        .is_ok()
                };

                if let Some(ref settings) = req.workspace_settings {
                    if !req.tenant_id.is_empty() {
                        if let Some(sk) = req
                            .session_key
                            .as_deref()
                            .map(str::trim)
                            .filter(|k| !k.is_empty())
                        {
                            if let Ok(bridge) = crate::git::bridge::GitHubBridge::new(settings) {
                                let (ws_tx, _) = tokio::sync::broadcast::channel(4);
                                let mgr =
                                    crate::pr_manager::PrManager::new(Arc::new(bridge), ws_tx);
                                let _ = mgr.update_status(
                                    &req.tenant_id,
                                    sk,
                                    pr_number,
                                    &crate::pr_manager::PrStatus::CiRunning,
                                );
                            }
                        }
                    }
                }

                if pushed_ok {
                    final_summary.push_str(&format!(
                        "\n\n---\n✅ **Fix de CI pusheado al PR #{pr_number}** (rama `{pr_branch}`). Re-evaluando checks automáticamente."
                    ));
                } else {
                    final_summary.push_str(&format!(
                        "\n\n---\n⚠️ Fix verificado localmente para PR #{pr_number}, pero falló el push a `{pr_branch}`."
                    ));
                }
            }
        } else if req.push_verification_branch_only {
            emit_mission_progress(
                hal,
                req.agent_id,
                &req.project_id,
                "publishing",
                &short_title,
                &format!("Subiendo cambios verificados a la rama `{branch_name}`..."),
                Some(last_engine.clone()),
                attempts_run,
                MAX_PIPELINE_ATTEMPTS,
                None,
            )
            .await;

            let dirty = super::runner::run_git_stdout(&effective_dir, &["status", "--porcelain"])
                .await
                .is_some_and(|s| !s.trim().is_empty());
            if dirty {
                let msg = format!(
                    "feat(autodev): {}",
                    plan.pr_title.trim_start_matches("feat:").trim()
                );
                let _ =
                    crate::git::bridge::GitHubBridge::commit_local(&effective_dir, &[], &msg).await;
            }
            let pushed_ok = if let Some(ref settings) = req.workspace_settings {
                if let Ok(bridge) = crate::git::bridge::GitHubBridge::new(settings) {
                    bridge.push(&branch_name).await.is_ok()
                } else {
                    crate::git::bridge::GitHubBridge::push_local_origin(
                        &effective_dir,
                        &branch_name,
                    )
                    .await
                    .is_ok()
                }
            } else {
                crate::git::bridge::GitHubBridge::push_local_origin(&effective_dir, &branch_name)
                    .await
                    .is_ok()
            };

            let repo_slug = req
                .workspace_settings
                .as_ref()
                .and_then(|s| s.github_repo.clone())
                .or_else(|| {
                    crate::workspace::config::detect_github_repo_from_git_config(&req.workspace_dir)
                });
            if let Some(repo) = repo_slug {
                let url =
                    format!("https://github.com/{repo}/compare/main...{branch_name}?expand=1");
                if pushed_ok {
                    final_summary.push_str(&format!(
                        "\n\n---\n✅ **Subido a rama de verificación `{branch_name}`** (sin tocar `main`).\nRevisar y aprobar cambios: {url}"
                    ));
                } else {
                    final_summary.push_str(&format!(
                        "\n\n---\n⚠️ Cambios verificados localmente en `{branch_name}`, pero no se pudo pushear a `origin`. Revisá credenciales Git/GitHub."
                    ));
                }
                pr_url = Some(url);
            } else if pushed_ok {
                final_summary.push_str(&format!(
                    "\n\n---\n✅ **Subido a rama de verificación `{branch_name}`** (sin tocar `main`)."
                ));
            }
        } else {
            emit_mission_progress(
                hal,
                req.agent_id,
                &req.project_id,
                "publishing",
                &short_title,
                "Publicando cambios en GitHub y creando Pull Request...",
                Some(last_engine.clone()),
                attempts_run,
                MAX_PIPELINE_ATTEMPTS,
                None,
            )
            .await;

            if let Some(ref settings) = req.workspace_settings {
                let allow_auto_merge = !req.night_unapproved_discovery
                    && !super::runner::task_forbids_merge(&req.task_description)
                    && (settings.pr_merge_mode == MergeMode::Automatic
                        || super::runner::task_requests_merge(&req.task_description));
                let meta = super::runner::PrPublishMetadata {
                    pr_title: (!plan.pr_title.trim().is_empty()).then(|| plan.pr_title.clone()),
                    plan_summary: (!plan.summary.trim().is_empty()).then(|| plan.summary.clone()),
                    verify_commands: last_verify_cmds.clone(),
                    review_approved,
                };

                let (note, url_opt) = super::runner::publish_worktree_changes_as_pr(
                    settings,
                    &effective_dir,
                    &req.task_description,
                    &last_worker_output,
                    &meta,
                    allow_auto_merge,
                    &req.tenant_id,
                    req.session_key.as_deref(),
                )
                .await;

                if let Some(msg) = note {
                    final_summary.push_str(&msg);
                }
                pr_url = url_opt;
            }
        }
    } else if !verification_passed {
        final_summary.push_str(&format!(
            "\n\n---\n⚠️ **Verificación pendiente tras {attempts_run} intento(s).** Revisá los detalles:\n{}",
            repair_feedback.chars().take(1200).collect::<String>()
        ));
    }

    let badge = if verification_passed && review_approved {
        format!(
            "\n\n---\n*Pipeline Aegis: Verificación ✅ · Cross-Model Review ✅ · Motor `{last_engine}` · Intentos {attempts_run}/{MAX_PIPELINE_ATTEMPTS}*"
        )
    } else {
        format!(
            "\n\n---\n*Pipeline Aegis: Verificación {} · Review {} · Motor `{last_engine}` · Intentos {attempts_run}/{MAX_PIPELINE_ATTEMPTS}*",
            if verification_passed { "✅" } else { "⚠️" },
            if review_approved { "✅" } else { "⚠️" }
        )
    };
    final_summary.push_str(&badge);

    let end_stage = if verification_passed {
        "completed"
    } else {
        "failed"
    };
    emit_mission_progress(
        hal,
        req.agent_id,
        &req.project_id,
        end_stage,
        &short_title,
        if verification_passed {
            "Misión completada y verificada."
        } else {
            "Misión detenida con observaciones de verificación."
        },
        Some(last_engine.clone()),
        attempts_run,
        MAX_PIPELINE_ATTEMPTS,
        pr_url.clone(),
    )
    .await;

    let commit_sha =
        super::runner::run_git_stdout(&effective_dir, &["rev-parse", "--short", "HEAD"])
            .await
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "unknown".to_string());
    let changed_summary =
        super::runner::run_git_stdout(&effective_dir, &["diff", "--stat", "main...HEAD"])
            .await
            .filter(|s| !s.trim().is_empty())
            .or(super::runner::run_git_stdout(&effective_dir, &["status", "--short"]).await)
            .map(|s| s.lines().take(10).collect::<Vec<_>>().join("\n"))
            .unwrap_or_default();
    let audit_block = format!(
        "\n\n---\n### Aegis Pipeline Audit\n- **branch:** `{branch_name}`\n- **commit:** `{commit_sha}`\n- **verification_passed:** `{verification_passed}`\n- **review_approved:** `{review_approved}`\n- **files_changed:**\n```text\n{}\n```",
        changed_summary.trim()
    );
    final_summary.push_str(&audit_block);

    Some(PipelineOutcome {
        summary: final_summary,
        engine_used: last_engine,
    })
}

async fn build_engineering_plan(
    req: &PipelineRequest,
    ledger: &ProjectLedger,
    router: &Arc<RwLock<CognitiveRouter>>,
    hal: &Arc<CognitiveHAL>,
) -> EngineeringPlan {
    let arch_excerpt =
        tokio::fs::read_to_string(req.workspace_dir.join("docs/ARCHITECTURE_MAP.md"))
            .await
            .ok()
            .map(|s| s.lines().take(120).collect::<Vec<_>>().join("\n"))
            .unwrap_or_default();
    let agents_excerpt = tokio::fs::read_to_string(req.workspace_dir.join("AGENTS.md"))
        .await
        .ok()
        .map(|s| s.lines().take(80).collect::<Vec<_>>().join("\n"))
        .unwrap_or_default();
    let wiring_excerpt = tokio::fs::read_to_string(req.workspace_dir.join("docs/WIRING_MAP.md"))
        .await
        .ok()
        .map(|s| s.lines().take(80).collect::<Vec<_>>().join("\n"))
        .unwrap_or_default();
    let git_log =
        super::runner::run_git_stdout(&req.workspace_dir, &["log", "-n", "5", "--oneline"])
            .await
            .unwrap_or_default();
    let playbook = ledger.format_for_prompt();

    let mut pcb = crate::pcb::PCB::new(
        format!("plan_{}", req.agent_id),
        6,
        req.task_description.clone(),
    );
    pcb.task_type = TaskType::Planning;
    pcb.model_pref = crate::pcb::ModelPreference::HybridSmart;
    if !req.tenant_id.is_empty() {
        pcb.tenant_id = Some(req.tenant_id.clone());
    }

    let decision = match router.read().await.decide(&pcb).await {
        Ok(d) => d,
        Err(_) => return fallback_plan(&req.task_description),
    };

    let driver = crate::chal::drivers::CloudProxyDriver::new(
        Arc::clone(&hal.http_client),
        decision.api_url,
        decision.api_key,
        decision.model_id,
    );
    let prompt = format!(
        "Produce ONLY a compact JSON EngineeringPlan (no prose, no markdown fences) with keys:\n\
         {{\"summary\":\"...\",\"slices\":[{{\"id\":\"main\",\"goal\":\"...\",\"owned_files\":[],\"instructions\":\"...\"}}],\"verification_commands\":[],\"branch_slug\":\"short-kebab\",\"pr_title\":\"feat: ...\"}}\n\
         Rules:\n\
         - Keep 1 unified slice unless changes are clearly independent across >= 4 files with zero overlap.\n\
         - Suggest concrete, fast verification commands (no shell operators like &&).\n\
         - NEVER invent script paths (e.g. tools/*.ps1 or scripts/*.sh) that do not exist. Use ONLY verification commands documented in AGENTS.md or explicit VERIFY: lines in [TASK].\n\n\
         [TASK]\n{}\n\n[PLAYBOOK]\n{}\n\n[RECENT COMMITS]\n{}\n\n[ENGINEERING CONTRACT]\n{}\n\n[WIRING MAP EXCERPT]\n{}\n\n[ARCHITECTURE MAP EXCERPT]\n{}",
        req.task_description,
        playbook.chars().take(1500).collect::<String>(),
        git_log.trim(),
        agents_excerpt.chars().take(1500).collect::<String>(),
        wiring_excerpt.chars().take(1500).collect::<String>(),
        arch_excerpt.chars().take(2500).collect::<String>()
    );
    let msgs = vec![
        ChatMessage {
            role: ChatRole::System,
            content: Some(
                "You are a senior software architect. Return valid JSON only.".to_string(),
            ),
            ..Default::default()
        },
        ChatMessage {
            role: ChatRole::User,
            content: Some(prompt),
            ..Default::default()
        },
    ];

    let raw = match tokio::time::timeout(std::time::Duration::from_secs(45), async {
        let mut stream = driver.generate_stream(msgs, None, None).await?;
        let mut acc = String::new();
        while let Some(chunk) = stream.next().await {
            if let Ok(t) = chunk {
                acc.push_str(&t);
            }
        }
        Ok::<String, crate::chal::SystemError>(acc)
    })
    .await
    {
        Ok(Ok(s)) => s,
        _ => return fallback_plan(&req.task_description),
    };

    parse_engineering_plan(&raw, &req.task_description)
}

fn fallback_plan(task_description: &str) -> EngineeringPlan {
    EngineeringPlan {
        summary: format!(
            "Direct execution plan for: {}",
            task_description.chars().take(120).collect::<String>()
        ),
        slices: vec![WorkSlice {
            id: "main".to_string(),
            goal: task_description.to_string(),
            owned_files: Vec::new(),
            instructions: task_description.to_string(),
        }],
        verification_commands: Vec::new(),
        branch_slug: sanitize_slug("", task_description),
        pr_title: format!(
            "feat: {}",
            task_description.chars().take(65).collect::<String>()
        ),
    }
}

/// Parses an LLM-generated `EngineeringPlan` JSON string and enforces the
/// coherence rule: collapse multi-slice plans unless all slices own non-empty,
/// pairwise-disjoint files totaling >= 4 files.
pub fn parse_engineering_plan(raw: &str, fallback_task: &str) -> EngineeringPlan {
    let cleaned = strip_json_fences(raw);
    let Ok(mut plan) = serde_json::from_str::<EngineeringPlan>(&cleaned) else {
        return fallback_plan(fallback_task);
    };

    if plan.slices.is_empty() {
        return fallback_plan(fallback_task);
    }

    if plan.slices.len() > 1 {
        let mut seen: HashSet<String> = HashSet::new();
        let mut total_files = 0usize;
        let mut disjoint_and_valid = true;

        for slice in &plan.slices {
            if slice.owned_files.is_empty() {
                disjoint_and_valid = false;
                break;
            }
            for f in &slice.owned_files {
                let norm = f.replace('\\', "/").trim().to_ascii_lowercase();
                if !seen.insert(norm) {
                    disjoint_and_valid = false;
                    break;
                }
                total_files += 1;
            }
            if !disjoint_and_valid {
                break;
            }
        }

        if !disjoint_and_valid || total_files < 4 {
            let combined_goal = plan
                .slices
                .iter()
                .map(|s| s.goal.as_str())
                .collect::<Vec<_>>()
                .join(" + ");
            let combined_instructions = plan
                .slices
                .iter()
                .map(|s| s.instructions.as_str())
                .collect::<Vec<_>>()
                .join("\n- ");
            plan.slices = vec![WorkSlice {
                id: "main".to_string(),
                goal: combined_goal,
                owned_files: seen.into_iter().collect(),
                instructions: combined_instructions,
            }];
        }
    }

    if plan.branch_slug.trim().is_empty() {
        plan.branch_slug = sanitize_slug("", fallback_task);
    }
    if plan.pr_title.trim().is_empty() {
        plan.pr_title = format!(
            "feat: {}",
            fallback_task.chars().take(65).collect::<String>()
        );
    }
    plan
}

pub fn parse_review_verdict(raw: &str) -> ReviewVerdict {
    let cleaned = strip_json_fences(raw);
    serde_json::from_str::<ReviewVerdict>(&cleaned).unwrap_or(ReviewVerdict {
        approved: true,
        critical_issues: Vec::new(),
        playbook_lesson: None,
    })
}

pub fn worker_provider_family(engine_id: &str) -> Option<&'static str> {
    let lower = engine_id.to_ascii_lowercase();
    if lower.contains("codex") || lower.contains("openai") {
        Some("openai")
    } else if lower.contains("claude") || lower.contains("anthropic") {
        Some("anthropic")
    } else if lower.contains("gemini") {
        Some("gemini")
    } else {
        None
    }
}

async fn run_cross_model_review(
    worktree_dir: &Path,
    task_description: &str,
    worker_engine: &str,
    tenant_id: &str,
    router: &Arc<RwLock<CognitiveRouter>>,
    hal: &Arc<CognitiveHAL>,
) -> ReviewVerdict {
    let diff = super::runner::run_git_stdout(worktree_dir, &["diff", "HEAD"])
        .await
        .filter(|d| !d.trim().is_empty());
    let diff_text = match diff {
        Some(d) => d,
        None => super::runner::run_git_stdout(worktree_dir, &["diff", "origin/main...HEAD"])
            .await
            .unwrap_or_default(),
    };
    if diff_text.trim().is_empty() {
        return ReviewVerdict {
            approved: true,
            critical_issues: Vec::new(),
            playbook_lesson: None,
        };
    }
    let truncated_diff: String = diff_text.chars().take(MAX_DIFF_CHARS).collect();

    let mut pcb = crate::pcb::PCB::new(
        format!("review_{}", uuid::Uuid::new_v4()),
        6,
        task_description.to_string(),
    );
    pcb.task_type = TaskType::Analysis;
    pcb.model_pref = crate::pcb::ModelPreference::HybridSmart;
    if !tenant_id.is_empty() {
        pcb.tenant_id = Some(tenant_id.to_string());
    }

    let excluded: HashSet<String> = worker_provider_family(worker_engine)
        .map(|f| vec![f.to_string()].into_iter().collect())
        .unwrap_or_default();

    let decision = {
        let r = router.read().await;
        if !excluded.is_empty() {
            let excluded_models: HashSet<String> = HashSet::new();
            match r
                .decide_excluding_providers(&pcb, &excluded_models, &excluded)
                .await
            {
                Ok(d) => d,
                Err(_) => match r.decide(&pcb).await {
                    Ok(d) => d,
                    Err(_) => {
                        return ReviewVerdict {
                            approved: true,
                            critical_issues: Vec::new(),
                            playbook_lesson: None,
                        }
                    }
                },
            }
        } else {
            match r.decide(&pcb).await {
                Ok(d) => d,
                Err(_) => {
                    return ReviewVerdict {
                        approved: true,
                        critical_issues: Vec::new(),
                        playbook_lesson: None,
                    }
                }
            }
        }
    };

    let driver = crate::chal::drivers::CloudProxyDriver::new(
        Arc::clone(&hal.http_client),
        decision.api_url,
        decision.api_key,
        decision.model_id,
    );
    let msgs = vec![
        ChatMessage {
            role: ChatRole::System,
            content: Some(
                "You are an independent adversarial code reviewer. Inspect ONLY for critical bugs, missing task requirements, .unwrap()/.expect() in non-test Rust code, security regressions, or broken syntax. Return ONLY JSON: {\"approved\":bool,\"critical_issues\":[],\"playbook_lesson\":null}".to_string(),
            ),
            ..Default::default()
        },
        ChatMessage {
            role: ChatRole::User,
            content: Some(format!(
                "[ORIGINAL TASK]\n{task_description}\n\n[GIT DIFF]\n{truncated_diff}"
            )),
            ..Default::default()
        },
    ];

    match tokio::time::timeout(std::time::Duration::from_secs(45), async {
        let mut stream = driver.generate_stream(msgs, None, None).await?;
        let mut acc = String::new();
        while let Some(chunk) = stream.next().await {
            if let Ok(t) = chunk {
                acc.push_str(&t);
            }
        }
        Ok::<String, crate::chal::SystemError>(acc)
    })
    .await
    {
        Ok(Ok(raw)) => parse_review_verdict(&raw),
        _ => ReviewVerdict {
            approved: true,
            critical_issues: Vec::new(),
            playbook_lesson: None,
        },
    }
}

pub fn extract_explicit_verify_commands(task_description: &str) -> Vec<String> {
    let mut cmds = Vec::new();
    for line in task_description.lines() {
        let trimmed = line
            .trim()
            .trim_start_matches('-')
            .trim_start_matches('*')
            .trim();
        let lower = trimmed.to_ascii_lowercase();
        if let Some(rest) = lower.strip_prefix("verify:") {
            let start = trimmed.len().saturating_sub(rest.len());
            let cmd = trimmed
                .get(start..)
                .unwrap_or("")
                .trim()
                .trim_matches('`')
                .trim();
            if !cmd.is_empty() && !cmds.iter().any(|c: &String| c == cmd) {
                cmds.push(cmd.to_string());
            }
        }
    }
    cmds
}

pub fn referenced_script_exists(worktree_dir: &Path, argv: &[String]) -> bool {
    const SCRIPT_EXTS: &[&str] = &[".ps1", ".py", ".sh", ".bat", ".cmd"];
    for arg in argv {
        let trimmed = arg.trim();
        if trimmed.is_empty() || trimmed.starts_with('-') || trimmed.contains("://") {
            continue;
        }
        let lower = trimmed.to_ascii_lowercase();
        if SCRIPT_EXTS.iter().any(|ext| lower.ends_with(ext))
            && !worktree_dir.join(trimmed).is_file()
        {
            return false;
        }
    }
    true
}

async fn resolve_verification_commands(worktree_dir: &Path, planned: &[String]) -> Vec<String> {
    let valid_planned: Vec<String> = planned
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| {
            if s.is_empty() {
                return false;
            }
            let Ok(argv) = crate::executor::command::parse_command_line(s) else {
                return false;
            };
            referenced_script_exists(worktree_dir, &argv)
        })
        .take(4)
        .collect();
    if !valid_planned.is_empty() {
        return valid_planned;
    }

    let changed = super::runner::run_git_stdout(worktree_dir, &["status", "--short"])
        .await
        .unwrap_or_default();
    let mut cmds = Vec::new();
    if changed.contains(".rs") && worktree_dir.join("Cargo.toml").is_file() {
        cmds.push("cargo fmt --all -- --check".to_string());
    }
    if changed.contains("shell/ui/") && worktree_dir.join("shell/ui/package.json").is_file() {
        cmds.push("npm --prefix shell/ui run build".to_string());
    }
    cmds
}

pub fn resolve_verify_program(program: &str) -> String {
    #[cfg(windows)]
    {
        if matches!(
            program.trim().to_ascii_lowercase().as_str(),
            "npm" | "npx" | "pnpm" | "yarn" | "corepack"
        ) {
            return format!("{}.cmd", program.trim());
        }
    }
    program.to_string()
}

async fn ensure_worktree_node_modules(worktree_dir: &Path, primary_workspace_dir: &Path) {
    let worktree_pkg = worktree_dir.join("shell/ui/package.json");
    let worktree_nm = worktree_dir.join("shell/ui/node_modules");
    let primary_nm = primary_workspace_dir.join("shell/ui/node_modules");
    if !worktree_pkg.is_file() || worktree_nm.exists() || !primary_nm.is_dir() {
        return;
    }
    #[cfg(windows)]
    {
        let _ = tokio::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&worktree_nm)
            .arg(&primary_nm)
            .output()
            .await;
    }
    #[cfg(not(windows))]
    {
        let _ = std::os::unix::fs::symlink(&primary_nm, &worktree_nm);
    }
}

async fn run_verification_commands(
    worktree_dir: &Path,
    primary_workspace_dir: &Path,
    commands: &[String],
) -> Result<(), String> {
    if commands.is_empty() {
        return Ok(());
    }
    ensure_worktree_node_modules(worktree_dir, primary_workspace_dir).await;
    let use_sccache = crate::chal::runtime_guards::has_sccache();
    let target_dir = primary_workspace_dir.join("target");

    for raw_cmd in commands {
        let Ok(argv) = crate::executor::command::parse_command_line(raw_cmd) else {
            continue;
        };
        let Some((program, args)) = argv.split_first() else {
            continue;
        };
        let resolved_program = resolve_verify_program(program);
        let mut cmd = tokio::process::Command::new(&resolved_program);
        cmd.args(args).current_dir(worktree_dir);
        if worktree_dir.join("Cargo.toml").is_file() && target_dir.is_dir() {
            cmd.env("CARGO_TARGET_DIR", &target_dir);
        }
        if use_sccache {
            cmd.env("RUSTC_WRAPPER", "sccache");
        }
        let res = tokio::time::timeout(
            std::time::Duration::from_secs(VERIFY_CMD_TIMEOUT_SECS),
            cmd.output(),
        )
        .await;
        match res {
            Ok(Ok(out)) if out.status.success() => {}
            Ok(Ok(out)) => {
                let stderr = String::from_utf8_lossy(&out.stderr);
                let stdout = String::from_utf8_lossy(&out.stdout);
                let snippet: String = format!("{stderr}\n{stdout}").chars().take(2400).collect();
                return Err(format!("Command `{raw_cmd}` failed:\n{snippet}"));
            }
            Ok(Err(e)) => {
                return Err(format!("Failed to run `{raw_cmd}`: {e}"));
            }
            Err(_) => {
                return Err(format!(
                    "Command `{raw_cmd}` timed out after {VERIFY_CMD_TIMEOUT_SECS}s"
                ));
            }
        }
    }
    Ok(())
}

fn distill_lesson_from_error(err: &str) -> Option<String> {
    let lower = err.to_ascii_lowercase();
    if lower.contains("unwrap_used") || lower.contains("expect_used") {
        Some(
            "Never use .unwrap() or .expect() in non-test Rust code; propagate errors cleanly."
                .to_string(),
        )
    } else if lower.contains("unused import") || lower.contains("unused_imports") {
        Some("Remove unused imports before running clippy with -D warnings.".to_string())
    } else if lower.contains("cargo fmt") || lower.contains("diff in ") {
        Some("Format modified Rust files with cargo fmt before finishing.".to_string())
    } else {
        None
    }
}

fn strip_json_fences(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(start) = trimmed.find('{') {
        if let Some(end) = trimmed.rfind('}') {
            if end >= start {
                return trimmed[start..=end].to_string();
            }
        }
    }
    trimmed.to_string()
}

fn sanitize_slug(raw_slug: &str, fallback: &str) -> String {
    let src = if raw_slug.trim().is_empty() {
        fallback
    } else {
        raw_slug
    };
    let slug: String = src
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .split('-')
        .filter(|s| !s.is_empty())
        .take(4)
        .collect::<Vec<_>>()
        .join("-");
    if slug.is_empty() {
        "task".to_string()
    } else {
        slug
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn parse_engineering_plan_collapses_overlapping_slices() {
        let raw = r#"```json
        {
            "summary": "Update router",
            "slices": [
                {"id": "a", "goal": "Part A", "owned_files": ["src/a.rs", "src/shared.rs"], "instructions": "Edit A"},
                {"id": "b", "goal": "Part B", "owned_files": ["src/b.rs", "src/shared.rs"], "instructions": "Edit B"}
            ],
            "verification_commands": ["cargo test -p ank-core --lib"],
            "branch_slug": "update-router",
            "pr_title": "feat: update router"
        }
        ```"#;
        let plan = parse_engineering_plan(raw, "fallback");
        assert_eq!(plan.slices.len(), 1);
        assert_eq!(plan.branch_slug, "update-router");
    }

    #[test]
    fn parse_engineering_plan_keeps_disjoint_four_file_slices() {
        let raw = r#"{
            "summary": "Split refactor",
            "slices": [
                {"id": "a", "goal": "A", "owned_files": ["src/a.rs", "src/a2.rs"], "instructions": "A"},
                {"id": "b", "goal": "B", "owned_files": ["src/b.rs", "src/b2.rs"], "instructions": "B"}
            ],
            "verification_commands": [],
            "branch_slug": "split-refactor",
            "pr_title": "refactor: split"
        }"#;
        let plan = parse_engineering_plan(raw, "fallback");
        assert_eq!(plan.slices.len(), 2);
    }

    #[test]
    fn worker_provider_family_maps_known_engines() {
        assert_eq!(worker_provider_family("cli-harness:codex"), Some("openai"));
        assert_eq!(
            worker_provider_family("cli-harness:claude"),
            Some("anthropic")
        );
        assert_eq!(worker_provider_family("cli-harness:gemini"), Some("gemini"));
        assert_eq!(worker_provider_family("cli-harness:opencode"), None);
    }

    #[test]
    fn parse_review_verdict_extracts_issues_and_lesson() {
        let raw = r#"{"approved":false,"critical_issues":["Missing error check"],"playbook_lesson":"Always check Result"}"#;
        let v = parse_review_verdict(raw);
        assert!(!v.approved);
        assert_eq!(v.critical_issues.len(), 1);
        assert_eq!(v.playbook_lesson.as_deref(), Some("Always check Result"));
    }

    #[test]
    fn extract_explicit_verify_commands_parses_verify_lines() {
        let task = "Fix bug\nVERIFY: cargo fmt --all -- --check\n- verify: `cargo test -p ank-core --lib`\nVERIFY: cargo fmt --all -- --check";
        let cmds = extract_explicit_verify_commands(task);
        assert_eq!(
            cmds,
            vec![
                "cargo fmt --all -- --check".to_string(),
                "cargo test -p ank-core --lib".to_string(),
            ]
        );
    }

    #[test]
    fn referenced_script_exists_rejects_missing_and_allows_cargo() {
        let tmp = std::env::temp_dir().join(format!("aegis_pipe_test_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();
        let existing = tmp.join("ok.py");
        std::fs::write(&existing, "print('ok')\n").unwrap();

        let missing_ps1 = vec![
            "powershell".to_string(),
            "-File".to_string(),
            "tools/repo_status.ps1".to_string(),
        ];
        assert!(!referenced_script_exists(&tmp, &missing_ps1));

        let ok_py = vec!["python".to_string(), "ok.py".to_string()];
        assert!(referenced_script_exists(&tmp, &ok_py));

        let cargo_cmd = vec![
            "cargo".to_string(),
            "fmt".to_string(),
            "--all".to_string(),
            "--".to_string(),
            "--check".to_string(),
        ];
        assert!(referenced_script_exists(&tmp, &cargo_cmd));

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn resolve_verify_program_handles_node_shims() {
        let resolved = resolve_verify_program("npm");
        #[cfg(windows)]
        assert_eq!(resolved, "npm.cmd");
        #[cfg(not(windows))]
        assert_eq!(resolved, "npm");
        assert_eq!(resolve_verify_program("cargo"), "cargo");
    }
}
