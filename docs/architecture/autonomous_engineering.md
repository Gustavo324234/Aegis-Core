# Autonomous Engineering Architecture

Aegis OS implements an autonomous, self-verifying software engineering stack built directly into `ank-core`. Instead of running a single-shot chat completion that edits files blindly, Aegis separates discovery, execution, verification, adversarial review, and overnight governance across three distinct layers.

---

## 1. Three-Layer Architecture

```text
Layer 1: Proactive Discovery (`workspace/scout.rs`)
   │  Scans workspace health, lints, failing tests, and stale PRs
   ▼
Layer 2: Supervised Engineering Pipeline (`agents/orchestrator/engineering_pipeline.rs`)
   │  ProjectSupervisor -> Worker (CLI Harness / Antigravity SDK)
   │                    -> Deterministic Verifier
   │                    -> Cross-Model Adversarial Reviewer
   ▼
Layer 3: 24/7 Governance & Healing (`chronos/night_shift.rs` & `PrManager`)
      Idle/overnight scheduling, CI check polling, follow-up repair commits,
      and Morning Briefing generation
```

### Layer 1 — Proactive `ProjectScout` (`workspace/scout.rs`)
- Observes connected repositories in read-only mode to surface actionable engineering proposals without blocking the user conversation.
- **Deterministic pre-flight scan & zero-config binding:** On open project-discovery turns (detected via `ProjectScout::is_proactive_discovery_prompt`), CHAL runs `ProjectScout::scan` before the first LLM call, auto-binds `project_root` / `github_repo` if a local directory path appears in the prompt (`ProjectScout::extract_local_dir_from_prompt`), injects the fresh disk findings into the turn context, and queues `[AEGIS_PROJECT_OPTIONS:...]` / `[AEGIS_FOLLOWUPS:...]` UI markers deterministically so clickable cards render even if a fallback model skips tool calls.
- Feeds candidate items into `ProjectLedger.backlog` with `source: BacklogSource::ProjectScout` and `approved_by_user: false`.
- Keeps autonomous discovery separate from user-requested work so overnight execution policies can govern them differently.

### Layer 2 — Engineering Pipeline (`agents/orchestrator/engineering_pipeline.rs`)
`run_engineering_pipeline` executes a deterministic four-stage lifecycle and emits live `AgentEvent::MissionProgress` updates (`planning`, `executing`, `verifying`, `reviewing`, `publishing`, `completed`, `failed`):

1. **Planning (`build_engineering_plan`)** — Builds an `EngineeringPlan` containing a concise summary, `WorkSlice` targets (goal, `owned_files`, instructions), `verification_commands`, `branch_slug`, and `pr_title`, incorporating up to the 15 most recent `playbook_rules` from `ProjectLedger`.
2. **Isolated Worktree Acquisition (`WorktreeGuard`)** — Checks out a branch (`aegis/<slug>-<short_id>` or an existing `target_branch_override`) inside a reusable fixed worktree slot (`slot-0`, `slot-1`, ...), leaving the user's primary working tree untouched.
3. **Execute → Verify → Cross-Model Adversarial Review (up to `MAX_PIPELINE_ATTEMPTS = 3`)**:
   - **Worker Execution (3-tier cascade):** Dispatches the slice to the highest-priority enabled CLI harness (`ordered_enabled_harnesses_for_task(TaskType::Code)`) with a `600s` timeout (`CLI_CODE_TIMEOUT_SECS`), falling back to `AntigravityRunner` if enabled, and finally to a **headless native kernel ReAct worker** (`CognitiveHAL::execute_agent_loop` isolated to the worktree via `AgentWorkspaceOverrideGuard` in `chal/tools/mod.rs`, `420s` timeout) so 24/7 Docker/VPS deployments operate without interactive CLI logins. On attempt 3, harness order rotates (`rotate_left(1)`) so a different engine attempts the repair (**arena escalation**).
   - **Deterministic Verification Gate:** Runs resolved build/lint/test commands (`VERIFY_CMD_TIMEOUT_SECS = 420`). Failures are distilled into repair feedback and candidate playbook lessons.
   - **Cross-Model Adversarial Reviewer:** Runs `run_cross_model_review` using an independent model against the generated diff (capped at `16,000` chars) and returns a `ReviewVerdict` (`approved`, `critical_issues`, optional `playbook_lesson`).
   - When both verification and review pass after a retry (`attempt >= 2`), distilled lessons are persisted into `ProjectLedger.playbook_rules` so future runs avoid repeating the same mistake.
4. **Publish & Safe Auto-Merge** — Commits, pushes, opens or updates the Pull Request, and applies the Safe Hybrid Merge Policy (Section 4).

### Layer 3 — 24/7 `ChronosDaemon` Night Shift, Headless AutoDev & `PrManager` CI Self-Healing
- **`chronos/night_shift.rs` & `chronos/mod.rs`** schedule background engineering missions during the configured local night window (`01:00–07:00`) or continuously 24/7 (`continuous_24_7: true` / `AEGIS_AUTODEV_ENABLED=true`) on a decoupled 3-minute `run_server_tick` cadence that runs even when no chat messages arrive.
- **Verification Staging Branch (`aegis/autodev`):** When `push_to_verification_branch` is active (or `[AEGIS_VERIFY_BRANCH:<branch>]` is present), verified and cross-reviewed commits are pushed to `origin/aegis/autodev` (never directly to `main`/`master`) with a 1-click GitHub `/compare/main...aegis/autodev?expand=1` review URL.
- **Turnkey VPS Deployment Kit:** `installer/Dockerfile.autodev`, `installer/docker-compose.autodev.yml`, and `installer/deploy-autodev-vps.sh` package `ank-server` with Rust, Node, `git`, `gh`, and `sccache` for unattended 24/7 execution (`AEGIS_AUTODEV_ENABLED`, `AEGIS_AUTODEV_BRANCH`, `AEGIS_AUTODEV_REPO_PATH`).
- **`PrManager`** monitors check runs on agent-opened Pull Requests, detects CI failures, re-enters the engineering pipeline on the existing branch (`target_branch_override`), pushes a repair commit, and produces a `MorningBriefing` summarizing completed tasks, open PRs, blocked items, and new proposals.

### `Aegis Dev & Contributor Studio` (`aegis.domain.dev`)
- **`router/module_runtime/dev.rs` & `kernel/modules/aegis-dev/module.json`:** Enriches `dev_get_overview` with auto-registered repo metadata, live `ProjectScout` options, `playbook_rules`, `autodev_config`, `morning_briefings`, and the `compare/main...aegis/autodev` URL.
- **`dev_sync_scout_issues`:** Scans the active repo and creates structured Kanban tasks labeled `good_first_issue` (`effort == "S"`) or `medium` with verification commands so maintainers can copy GitHub Issue Markdown in 1 click or dispatch them directly to `aegis/autodev`.

---

## 2. Runtime Mechanical Guards (`chal/runtime_guards.rs`)

Because LLM tool calls fail in predictable ways, Aegis enforces deterministic, zero-LLM-cost guards before and during execution:

| Guard | Purpose | Behavior |
|---|---|---|
| `check_truncated_write` | Blocks accidental truncated full-file rewrites | For guarded source/config extensions (`.rs`, `.ts`, `.tsx`, `.js`, `.jsx`, `.mjs`, `.cjs`, `.py`, `.go`, `.json`, `.toml`, `.yaml`, `.yml`), refuses writes when an existing balanced file (`>= 30` lines) shrinks below `55%` of its line count and the candidate leaves delimiters unclosed. Uses `delimiters_balanced`, a fast lexical scanner that ignores string literals, comments, and Rust lifetimes. |
| `shell_mismatch_hint` | Guides models away from shell-only syntax in argv-only `execute_command` | Detects chained operators (`&&`, `\|\|`, `;`), pipes/redirections (`\|`, `>`, `<`), `cd`, search utilities (`grep`, `rg`, `find`, `dir`), mutating shell utilities (`rm`, `mv`, `cp`, `mkdir`, `touch`), and shell wrappers (`bash`, `sh`, `cmd`, `powershell`, `pwsh`), returning an exact tool-use correction hint. |
| `NoProgressDetector` | Stops stagnant agent loops | Tracks consecutive steps without state mutation or novel FNV-1a output signatures (`fnv1a_signature`). Resets to `0` on state mutation or new output; trips once `max_stagnant_steps` (minimum `2`) is reached. |
| `has_sccache` | Accelerates Rust verification builds | Cached `OnceLock<bool>` probe checking whether `sccache --version` succeeds on `PATH`. |

---

## 3. Evolutionary `ProjectLedger` v2 (`agents/project_ledger.rs`)

`ProjectLedger` persists per-project state at `users/{tenant}/projects/{project_id}/project.json` and extends the original `entries` and `user_exchanges` fields backwards-compatibly via `#[serde(default)]`:

| Field | Cap | Purpose |
|---|---|---|
| `backlog: Vec<BacklogTask>` | `100` (`MAX_BACKLOG_TASKS`) | Structured tasks with `priority` (`critical`, `high`, `medium`, `low`), `status` (`proposed`, `queued_for_night`, `in_progress`, `completed`, `blocked`, `needs_human_review`), `source` (`user_requested`, `project_scout`, `nightly_auditor`, `ci_auto_fix`), `approved_by_user`, `owned_files`, `done_check`, `attempts`, `pr_url`, and `last_error`. |
| `playbook_rules: Vec<PlaybookRule>` | `40` (`MAX_PLAYBOOK_RULES`) | Repository-specific rules learned from verification failures and adversarial review verdicts. The latest 15 rules are injected into worker prompts as `[PROJECT PLAYBOOK — DO NOT VIOLATE]`. |
| `night_shift_config: NightShiftConfig` | — | Per-project overnight & 24/7 AutoDev defaults: `enabled: true`, `start_hour_local: 1`, `end_hour_local: 7`, `max_missions_per_night: 3`, `idle_minutes_trigger: 30`, `auto_discover: true`, `continuous_24_7: false`, `cadence_minutes: 45`, `verification_branch: "aegis/autodev"`, `push_to_verification_branch: true`. |
| `morning_briefings: Vec<MorningBriefing>` | `30` (`MAX_MORNING_BRIEFINGS`) | Daily summaries containing `completed_tasks`, `opened_prs`, `blocked_tasks`, `discovered_proposals`, and `delivered`. |

---

## 4. Safe Hybrid Night Shift Merge Policy

Autonomous overnight execution strictly distinguishes between **user-approved** work and **self-discovered** work:

```text
allow_auto_merge =
    !req.night_unapproved_discovery
    && (settings.pr_merge_mode == MergeMode::Automatic
        || task_requests_merge(&req.task_description))
```

- **User-approved backlog items** (`approved_by_user == true`, `night_unapproved_discovery == false`): may auto-merge when `MergeMode::Automatic` is enabled (or merge was explicitly requested), **only after** deterministic verification passes, cross-model adversarial review approves, and CI checks succeed.
- **Autonomous discoveries** (`night_unapproved_discovery == true`, e.g., from `ProjectScout` or `NightlyAuditor`): never auto-merge. Aegis opens a verified Pull Request and surfaces it in the **Morning Briefing** for 1-click human approval.
- **Protected branches:** `WorktreeGuard::create` and `GitHubBridge::is_protected_branch` refuse direct worktree checkouts or unguarded writes to `main` and `master`.

---

## 5. Commit Attribution & Reusable Fixed Worktree Slots (`git/bridge.rs`)

### Official Commit Attribution
Every commit authored through Aegis Git tooling appends the canonical trailer (deduplicated if already present):

```text
Co-Authored-By: Aegis OS <aegisos@orioncrea.com>
```

### Reusable Fixed Git Worktree Slots (`slot-0`, `slot-1`, ...)
Rather than creating and deleting random temporary directories on every task, `WorktreeGuard` manages a per-repository pool of fixed worktree slots under:

```text
<temp_dir>/aegis-worktrees/<repo_slug>/slot-0
<temp_dir>/aegis-worktrees/<repo_slug>/slot-1
...
```

When a slot is acquired:
1. Best-effort `git fetch origin <base>` refreshes the start reference (falling back to `HEAD` offline).
2. If the slot already contains a `.git` entry, Aegis runs `git reset --hard`, `git clean -fd`, and `git checkout -B <branch> <start_ref>` in place.
3. Reusing fixed absolute paths keeps Cargo's source-path fingerprints and incremental build artifacts warm across runs while preventing concurrent coding agents from colliding with each other or with the user's primary working tree.

---

## 6. Verification Commands

Run the targeted checks covering the autonomous engineering modules:

```powershell
cargo fmt --all -- --check
cargo clippy -p ank-core -p ank-http -p ank-server -- -D warnings -D clippy::unwrap_used -D clippy::expect_used -A clippy::double-must-use -A clippy::result-large-err
cargo test -p ank-core --lib chal::runtime_guards::tests
cargo test -p ank-core --lib git::bridge::tests
cargo test -p ank-core --lib agents::project_ledger::tests
Set-Location shell/ui; npx tsc --noEmit; npm run lint
```
