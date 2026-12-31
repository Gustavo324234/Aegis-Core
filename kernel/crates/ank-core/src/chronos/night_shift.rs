use crate::agents::orchestrator::AgentOrchestrator;
use crate::agents::persistence::AgentPersistence;
use crate::agents::project_ledger::{
    BacklogPriority, BacklogSource, BacklogStatus, BacklogTask, MorningBriefing, NightShiftConfig,
    ProjectLedger,
};
use crate::pcb::TaskType;
use crate::proactive_outbox::ProactiveOutboxRouter;
use crate::workspace::scout::ProjectScout;
use chrono::{Local, Timelike, Utc};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tracing::{info, warn};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NightShiftCycleSummary {
    pub project_id: String,
    pub dispatched_task_title: Option<String>,
    pub source: Option<String>,
    pub approved_by_user: bool,
    pub skipped_reason: Option<String>,
}

/// Returns true if `hour` falls within the inclusive-start, exclusive-end
/// local window (`start_hour..end_hour`), correctly wrapping across midnight.
pub fn is_within_night_window(hour: u8, cfg: &NightShiftConfig) -> bool {
    let h = hour % 24;
    let s = cfg.start_hour_local % 24;
    let e = cfg.end_hour_local % 24;
    if s == e {
        return true;
    }
    if s < e {
        h >= s && h < e
    } else {
        h >= s || h < e
    }
}

static AUTODEV_RUNNING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

struct AutodevFlightGuard;

impl Drop for AutodevFlightGuard {
    fn drop(&mut self) {
        AUTODEV_RUNNING.store(false, std::sync::atomic::Ordering::Release);
    }
}

pub fn resolve_project_root_for_tenant(
    tenant_id: &str,
    session_key: &str,
    is_master: bool,
) -> Option<PathBuf> {
    if !is_master {
        let data_dir = std::env::var("AEGIS_DATA_DIR").unwrap_or_else(|_| ".".to_string());
        let isolated = PathBuf::from(data_dir)
            .join("users")
            .join(tenant_id)
            .join("workspace");
        return isolated.is_dir().then_some(isolated);
    }
    if let Ok(env_root) = std::env::var("AEGIS_AUTODEV_REPO_PATH") {
        let p = PathBuf::from(env_root.trim());
        if p.is_dir() {
            return Some(p);
        }
    }
    if !session_key.trim().is_empty() && session_key != "default" {
        if let Ok(db) = crate::enclave::TenantDB::open(tenant_id, session_key) {
            if let Ok(settings) =
                crate::workspace::config::WorkspaceConfig::load_all_for_tenant(&db, true)
            {
                if let Some(root) = settings.project_root.as_deref().map(str::trim) {
                    let p = PathBuf::from(root);
                    if p.is_dir() {
                        return Some(p);
                    }
                }
            }
        }
    }
    std::env::current_dir()
        .ok()
        .and_then(|d| crate::workspace::config::detect_git_repo_root(&d))
}

pub fn project_id_for_root(root: &Path) -> String {
    root.file_name()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase().replace(' ', "-"))
        .unwrap_or_else(|| "default-project".to_string())
}

/// Pre-warms `slot-0` for a Rust repository during idle periods so live
/// supervisor test runs compile against warm fingerprints instead of cold builds.
pub async fn maybe_prewarm_worktree(workspace_dir: &Path) -> bool {
    if crate::git::bridge::has_active_worktrees() {
        return false;
    }
    if !workspace_dir.join(".git").exists() {
        return false;
    }
    let has_cargo = workspace_dir.join("Cargo.toml").is_file()
        || workspace_dir.join("kernel/Cargo.toml").is_file();
    if !has_cargo {
        return false;
    }
    let branch = "aegis/prewarm-slot-0";
    let Ok(wt) = crate::git::bridge::WorktreeGuard::create(workspace_dir, branch, "main").await
    else {
        return false;
    };
    let wt_path = wt.path().to_path_buf();
    let target_dir = workspace_dir.join("target");
    let use_sccache = crate::chal::runtime_guards::has_sccache();

    let mut cmd = tokio::process::Command::new("cargo");
    cmd.args(["check", "-p", "ank-core", "--lib"])
        .current_dir(&wt_path);
    if target_dir.is_dir() {
        cmd.env("CARGO_TARGET_DIR", &target_dir);
    }
    if use_sccache {
        cmd.env("RUSTC_WRAPPER", "sccache");
    }

    let ok = tokio::time::timeout(std::time::Duration::from_secs(480), cmd.output())
        .await
        .ok()
        .and_then(Result::ok)
        .map(|o| o.status.success())
        .unwrap_or(false);
    info!(
        workspace = %workspace_dir.display(),
        worktree = %wt_path.display(),
        ok,
        "Chronos idle worktree pre-warm finished"
    );
    ok
}

/// Runs one Night Shift engineering pass for a tenant:
/// - Respects `NightShiftConfig` hours and `max_missions_per_night` unless `force_run_now`.
/// - Prioritizes user-approved `QueuedForNight` tasks (eligible for auto-merge after gates).
/// - If capacity remains and `auto_discover` is enabled, picks 1 safe maintenance task from
///   `ProjectScout::scan` flagged with `[AEGIS_NIGHT_DISCOVERY]` (opens PR without blind merge).
pub async fn run_night_shift_for_tenant(
    tenant_id: &str,
    session_key: &str,
    orchestrator: &Arc<AgentOrchestrator>,
    outbox_router: Option<&Arc<ProactiveOutboxRouter>>,
    force_run_now: bool,
) -> NightShiftCycleSummary {
    if AUTODEV_RUNNING
        .compare_exchange(
            false,
            true,
            std::sync::atomic::Ordering::AcqRel,
            std::sync::atomic::Ordering::Acquire,
        )
        .is_err()
    {
        return NightShiftCycleSummary {
            project_id: "busy".to_string(),
            dispatched_task_title: None,
            source: None,
            approved_by_user: false,
            skipped_reason: Some("autodev_already_running".to_string()),
        };
    }
    let _flight_guard = AutodevFlightGuard;

    let autodev_host_mode = std::env::var("AEGIS_AUTODEV_ENABLED").as_deref() == Ok("1");
    let Some(project_root) =
        resolve_project_root_for_tenant(tenant_id, session_key, autodev_host_mode)
    else {
        return NightShiftCycleSummary {
            project_id: "unknown".to_string(),
            dispatched_task_title: None,
            source: None,
            approved_by_user: false,
            skipped_reason: Some("no_workspace_configured".to_string()),
        };
    };

    let env_autodev = std::env::var("AEGIS_AUTODEV_ENABLED")
        .ok()
        .is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"));
    let env_branch = std::env::var("AEGIS_AUTODEV_BRANCH")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && !crate::git::bridge::GitHubBridge::is_protected_branch(s));

    let project_id = project_id_for_root(&project_root);
    let persistence = AgentPersistence::from_env();
    let mut ledger = persistence
        .load_or_create_ledger(tenant_id, &project_id, &project_id)
        .unwrap_or_else(|_| ProjectLedger::new(project_id.clone(), project_id.clone()));

    let continuous_mode = ledger.night_shift_config.continuous_24_7 || env_autodev;
    let effective_verif_branch = env_branch
        .or_else(|| {
            let b = ledger.night_shift_config.verification_branch.trim();
            (!b.is_empty() && !crate::git::bridge::GitHubBridge::is_protected_branch(b))
                .then(|| b.to_string())
        })
        .unwrap_or_else(|| "aegis/autodev".to_string());

    let now_local = Local::now();
    if !force_run_now {
        if !ledger.night_shift_config.enabled && !env_autodev {
            return NightShiftCycleSummary {
                project_id,
                dispatched_task_title: None,
                source: None,
                approved_by_user: false,
                skipped_reason: Some("night_shift_disabled".to_string()),
            };
        }
        if continuous_mode {
            let min_cadence = i64::from(ledger.night_shift_config.cadence_minutes.max(10)) * 60;
            if !session_key.trim().is_empty() && session_key != "default" {
                let last_epoch = crate::enclave::TenantDB::open(tenant_id, session_key)
                    .ok()
                    .and_then(|db| db.get_kv("autodev_last_run_epoch").ok().flatten())
                    .and_then(|s| s.parse::<i64>().ok())
                    .unwrap_or(0);
                if last_epoch > 0 && (Utc::now().timestamp() - last_epoch) < min_cadence {
                    return NightShiftCycleSummary {
                        project_id,
                        dispatched_task_title: None,
                        source: None,
                        approved_by_user: false,
                        skipped_reason: Some("cadence_cooldown".to_string()),
                    };
                }
            }
        } else if !is_within_night_window(now_local.hour() as u8, &ledger.night_shift_config) {
            return NightShiftCycleSummary {
                project_id,
                dispatched_task_title: None,
                source: None,
                approved_by_user: false,
                skipped_reason: Some("outside_night_window".to_string()),
            };
        }
    }

    let today_key = format!("night_shift_runs:{}", now_local.format("%Y-%m-%d"));
    let runs_today: u32 = if !session_key.trim().is_empty() && session_key != "default" {
        crate::enclave::TenantDB::open(tenant_id, session_key)
            .ok()
            .and_then(|db| db.get_kv(&today_key).ok().flatten())
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(0)
    } else {
        0
    };

    let daily_cap = if continuous_mode {
        ledger.night_shift_config.max_missions_per_night.max(8)
    } else {
        ledger.night_shift_config.max_missions_per_night
    };
    if !force_run_now && runs_today >= daily_cap {
        return NightShiftCycleSummary {
            project_id,
            dispatched_task_title: None,
            source: None,
            approved_by_user: false,
            skipped_reason: Some("max_missions_reached".to_string()),
        };
    }

    // 1. User-approved queued backlog task takes top priority.
    let task_opt = ledger.next_night_shift_task().or_else(|| {
        if !ledger.night_shift_config.auto_discover && !force_run_now {
            return None;
        }
        let report = ProjectScout::scan(&project_root, Some(&ledger));
        let option = report.options.first()?;
        let task = BacklogTask::new(
            option.title.clone(),
            option.execution_prompt.clone(),
            option.category.clone(),
            if option.impact == "high" {
                BacklogPriority::High
            } else {
                BacklogPriority::Medium
            },
            BacklogStatus::InProgress,
            BacklogSource::NightlyAuditor,
            false,
        );
        let id = ledger.enqueue_backlog_task(task.clone());
        ledger
            .backlog
            .iter()
            .find(|t| t.id == id)
            .cloned()
            .or(Some(task))
    });

    let Some(task) = task_opt else {
        return NightShiftCycleSummary {
            project_id,
            dispatched_task_title: None,
            source: None,
            approved_by_user: false,
            skipped_reason: Some("no_tasks_available".to_string()),
        };
    };

    let marker = if task.approved_by_user {
        ""
    } else {
        "\n[AEGIS_NIGHT_DISCOVERY]"
    };
    let branch_marker = if ledger.night_shift_config.push_to_verification_branch || continuous_mode
    {
        format!("\n[AEGIS_VERIFY_BRANCH:{effective_verif_branch}]")
    } else {
        String::new()
    };
    let scope = format!("{}{marker}{branch_marker}", task.scope);
    let _ = persistence.save_ledger(tenant_id, &project_id, &ledger);

    let agent_res = orchestrator
        .create_project(
            format!("night-{project_id}"),
            scope.clone(),
            Some(TaskType::Code),
            Some(tenant_id.to_string()),
        )
        .await;

    match agent_res {
        Ok(agent_id) => {
            if !session_key.trim().is_empty() && session_key != "default" {
                let mut tree = orchestrator.tree.write().await;
                if let Some(node) = tree.get_mut(&agent_id) {
                    node.session_key = Some(session_key.to_string());
                }
            }
            if let Err(e) = orchestrator.dispatch(agent_id, scope, vec![]).await {
                warn!(tenant = %tenant_id, "Night Shift dispatch failed: {e}");
                ledger.fail_backlog_task(task.id, e.to_string(), 3);
                let _ = persistence.save_ledger(tenant_id, &project_id, &ledger);
                return NightShiftCycleSummary {
                    project_id,
                    dispatched_task_title: Some(task.title),
                    source: Some(format!("{:?}", task.source)),
                    approved_by_user: task.approved_by_user,
                    skipped_reason: Some(format!("dispatch_failed: {e}")),
                };
            }

            if !session_key.trim().is_empty() && session_key != "default" {
                if let Ok(db) = crate::enclave::TenantDB::open(tenant_id, session_key) {
                    let _ = db.set_kv(&today_key, &(runs_today + 1).to_string());
                    let _ = db.set_kv(
                        "autodev_last_run_epoch",
                        &Utc::now().timestamp().to_string(),
                    );
                }
            }

            let briefing = MorningBriefing {
                id: uuid::Uuid::new_v4(),
                date: now_local.format("%Y-%m-%d").to_string(),
                project_id: project_id.clone(),
                completed_tasks: Vec::new(),
                opened_prs: Vec::new(),
                blocked_tasks: Vec::new(),
                discovered_proposals: if task.approved_by_user {
                    Vec::new()
                } else {
                    vec![task.title.clone()]
                },
                delivered: false,
                created_at: Utc::now(),
            };
            ledger.record_morning_briefing(briefing);
            let _ = persistence.save_ledger(tenant_id, &project_id, &ledger);

            if let Some(outbox) = outbox_router {
                let mode_label = if task.approved_by_user {
                    "aprobada (auto-merge si pasan checks + Review)"
                } else {
                    "autónoma (abrirá PR para tu revisión)"
                };
                let msg = format!(
                    "🌙 **Turno nocturno iniciado en `{project_id}`**: {} ({mode_label}).",
                    task.title
                );
                let _ = outbox
                    .dispatch(tenant_id, session_key, None, &msg, "normal", None)
                    .await;
            }

            NightShiftCycleSummary {
                project_id,
                dispatched_task_title: Some(task.title),
                source: Some(format!("{:?}", task.source)),
                approved_by_user: task.approved_by_user,
                skipped_reason: None,
            }
        }
        Err(e) => {
            warn!(tenant = %tenant_id, "Night Shift failed to create supervisor: {e}");
            NightShiftCycleSummary {
                project_id,
                dispatched_task_title: Some(task.title),
                source: Some(format!("{:?}", task.source)),
                approved_by_user: task.approved_by_user,
                skipped_reason: Some(format!("spawn_failed: {e}")),
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn night_window_handles_standard_and_midnight_wrap() {
        let std_cfg = NightShiftConfig {
            start_hour_local: 1,
            end_hour_local: 7,
            ..Default::default()
        };
        assert!(is_within_night_window(2, &std_cfg));
        assert!(!is_within_night_window(8, &std_cfg));

        let wrap_cfg = NightShiftConfig {
            start_hour_local: 23,
            end_hour_local: 6,
            ..Default::default()
        };
        assert!(is_within_night_window(23, &wrap_cfg));
        assert!(is_within_night_window(3, &wrap_cfg));
        assert!(!is_within_night_window(12, &wrap_cfg));
    }
}
